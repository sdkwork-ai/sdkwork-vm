//! PostgreSQL persistence for VM-owned workload execution evidence.

use std::sync::Arc;

use async_trait::async_trait;
use sdkwork_database_id::IdGenerator;
use sdkwork_vm_workload_service::{
    ExecutionClaim, ExecutionClaimToken, GuestWorkloadRequest, WorkloadError,
    WorkloadExecutionRecord, WorkloadExecutionRepository,
};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};

/// SQLx-backed workload execution evidence repository.
#[derive(Clone)]
pub struct PgWorkloadExecutionRepository {
    pool: PgPool,
    id_generator: Arc<dyn IdGenerator>,
}

impl PgWorkloadExecutionRepository {
    /// Binds the repository to the shared PostgreSQL pool and approved ID generator.
    #[must_use]
    pub fn new(pool: PgPool, id_generator: Arc<dyn IdGenerator>) -> Self {
        Self { pool, id_generator }
    }

    fn id(&self) -> Result<i64, WorkloadError> {
        self.id_generator
            .next_id()
            .map_err(|_| WorkloadError::RepositoryUnavailable)?
            .parse::<i64>()
            .map_err(|_| WorkloadError::RepositoryUnavailable)
    }
}

#[async_trait]
#[allow(clippy::too_many_lines)] // SQL claim transaction keeps lock, replay and fencing checks together.
impl WorkloadExecutionRepository for PgWorkloadExecutionRepository {
    async fn claim(
        &self,
        request: &GuestWorkloadRequest,
        claim_expires_at_unix_ms: i64,
    ) -> Result<ExecutionClaim, WorkloadError> {
        request.validate()?;
        let tenant_id = request
            .context
            .tenant_id
            .parse::<i64>()
            .map_err(|_| WorkloadError::InvalidRequest)?;
        let subject_id = request
            .context
            .subject_id
            .parse::<i64>()
            .map_err(|_| WorkloadError::InvalidRequest)?;
        let project_id = request
            .context
            .project_id
            .as_deref()
            .map(str::parse::<i64>)
            .transpose()
            .map_err(|_| WorkloadError::InvalidRequest)?;
        let request_json =
            serde_json::to_value(request).map_err(|_| WorkloadError::InvalidRequest)?;
        let fingerprint = request_fingerprint(&request_json);
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| WorkloadError::RepositoryUnavailable)?;
        let existing = sqlx::query("SELECT request_json, result_json, state, fencing_generation, claim_id, (EXTRACT(EPOCH FROM claim_expires_at) * 1000)::BIGINT AS claim_expires_at_unix_ms FROM vm_workload_execution WHERE tenant_id = $1 AND operation_id = $2 FOR UPDATE")
        .bind(tenant_id)
        .bind(&request.context.operation_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| WorkloadError::RepositoryUnavailable)?;

        if let Some(row) = existing {
            let persisted_request: GuestWorkloadRequest = serde_json::from_value(
                row.try_get::<serde_json::Value, _>("request_json")
                    .map_err(|_| WorkloadError::RepositoryUnavailable)?,
            )
            .map_err(|_| WorkloadError::RepositoryUnavailable)?;
            persisted_request.validate()?;
            if request.validate_retry_against(&persisted_request).is_err() {
                return Err(WorkloadError::Conflict);
            }
            let state: String = row
                .try_get("state")
                .map_err(|_| WorkloadError::RepositoryUnavailable)?;
            if state == "in_progress" {
                let expires: Option<i64> = row
                    .try_get("claim_expires_at_unix_ms")
                    .map_err(|_| WorkloadError::RepositoryUnavailable)?;
                let now = sqlx::query_scalar::<_, i64>(
                    "SELECT (EXTRACT(EPOCH FROM clock_timestamp()) * 1000)::BIGINT",
                )
                .fetch_one(&mut *transaction)
                .await
                .map_err(|_| WorkloadError::RepositoryUnavailable)?;
                if expires.is_some_and(|value| value <= now) {
                    let record = row_to_record(&row)?;
                    transaction
                        .commit()
                        .await
                        .map_err(|_| WorkloadError::RepositoryUnavailable)?;
                    return Ok(ExecutionClaim::Expired(record));
                }
                return Err(WorkloadError::InProgress);
            }
            let record = row_to_record(&row)?;
            transaction
                .commit()
                .await
                .map_err(|_| WorkloadError::RepositoryUnavailable)?;
            return Ok(ExecutionClaim::Existing(record));
        }

        let id = self.id()?;
        let claim_id = format!("claim-{}-{}", request.context.operation_id, id);
        sqlx::query("INSERT INTO vm_workload_execution (id, tenant_id, subject_id, project_id, operation_id, idempotency_key, request_fingerprint, fencing_generation, provider_instance_id, app_id, platform_target_id, deployment_id, release_id, package_id, artifact_digest_sha256, request_json, state, claim_id, claim_expires_at, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, 'in_progress', $17, to_timestamp($18::DOUBLE PRECISION / 1000), clock_timestamp(), clock_timestamp())")
        .bind(id)
        .bind(tenant_id)
        .bind(subject_id)
        .bind(project_id)
        .bind(&request.context.operation_id)
        .bind(&request.context.idempotency_key)
        .bind(fingerprint)
        .bind(request.context.fencing_generation)
        .bind(&request.provider_instance_id)
        .bind(&request.artifact.app_id)
        .bind(&request.artifact.platform_target_id)
        .bind(&request.artifact.deployment_id)
        .bind(&request.artifact.release_id)
        .bind(&request.artifact.package_id)
        .bind(&request.artifact.digest_sha256)
        .bind(request_json)
        .bind(&claim_id)
        .bind(claim_expires_at_unix_ms)
        .execute(&mut *transaction)
        .await
        .map_err(|error| {
            if let sqlx::Error::Database(database) = error {
                if database.constraint() == Some("uk_vm_workload_execution_operation") {
                    return WorkloadError::InProgress;
                }
            }
            WorkloadError::RepositoryUnavailable
        })?;
        transaction
            .commit()
            .await
            .map_err(|_| WorkloadError::RepositoryUnavailable)?;
        Ok(ExecutionClaim::Claimed(ExecutionClaimToken {
            claim_id,
            fencing_generation: request.context.fencing_generation,
        }))
    }

    async fn complete(
        &self,
        token: &ExecutionClaimToken,
        mut record: WorkloadExecutionRecord,
    ) -> Result<(), WorkloadError> {
        record.validate()?;
        let result_json = serde_json::to_value(record.result.clone())
            .map_err(|_| WorkloadError::InvalidRequest)?;
        let updated = sqlx::query("UPDATE vm_workload_execution SET state = 'completed', result_json = $1, claim_id = NULL, claim_expires_at = NULL, updated_at = clock_timestamp() WHERE tenant_id = $2 AND operation_id = $3 AND state = 'in_progress' AND claim_id = $4 AND fencing_generation = $5 AND claim_expires_at > clock_timestamp()")
        .bind(result_json)
        .bind(record.context.tenant_id.parse::<i64>().map_err(|_| WorkloadError::InvalidRequest)?)
        .bind(&record.execution_id)
        .bind(&token.claim_id)
        .bind(token.fencing_generation)
        .execute(&self.pool)
        .await
        .map_err(|_| WorkloadError::RepositoryUnavailable)?;
        if updated.rows_affected() != 1 {
            return Err(WorkloadError::StaleClaim);
        }
        record.in_progress = false;
        Ok(())
    }

    async fn replace_expired_claim(
        &self,
        request: &GuestWorkloadRequest,
        expired_record: &WorkloadExecutionRecord,
        claim_expires_at_unix_ms: i64,
    ) -> Result<ExecutionClaimToken, WorkloadError> {
        request.validate()?;
        expired_record.validate()?;
        request.validate_retry_against(&expired_record.request)?;
        if !expired_record.in_progress
            || expired_record.claim_id.is_none()
            || expired_record
                .claim_expires_at_unix_ms
                .is_none_or(|expiry| expiry <= 0)
        {
            return Err(WorkloadError::Conflict);
        }
        let tenant_id = request
            .context
            .tenant_id
            .parse::<i64>()
            .map_err(|_| WorkloadError::InvalidRequest)?;
        let claim_id = format!("claim-{}-{}", request.context.operation_id, self.id()?);
        let old_claim_id = expired_record
            .claim_id
            .as_deref()
            .ok_or(WorkloadError::Conflict)?;
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| WorkloadError::RepositoryUnavailable)?;
        let updated = sqlx::query("UPDATE vm_workload_execution SET claim_id = $1, claim_expires_at = to_timestamp($2::DOUBLE PRECISION / 1000), fencing_generation = $3, updated_at = clock_timestamp() WHERE tenant_id = $4 AND operation_id = $5 AND state = 'in_progress' AND claim_id = $6 AND claim_expires_at <= clock_timestamp() AND fencing_generation <= $3")
            .bind(&claim_id)
            .bind(claim_expires_at_unix_ms)
            .bind(request.context.fencing_generation)
            .bind(tenant_id)
            .bind(&request.context.operation_id)
            .bind(old_claim_id)
            .execute(&mut *transaction)
            .await
            .map_err(|_| WorkloadError::RepositoryUnavailable)?;
        if updated.rows_affected() != 1 {
            return Err(WorkloadError::StaleClaim);
        }
        transaction
            .commit()
            .await
            .map_err(|_| WorkloadError::RepositoryUnavailable)?;
        Ok(ExecutionClaimToken {
            claim_id,
            fencing_generation: request.context.fencing_generation,
        })
    }
}

fn request_fingerprint(value: &serde_json::Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.to_string().as_bytes());
    hex::encode(hasher.finalize())
}

fn row_to_record(row: &sqlx::postgres::PgRow) -> Result<WorkloadExecutionRecord, WorkloadError> {
    let request: GuestWorkloadRequest = serde_json::from_value(
        row.try_get::<serde_json::Value, _>("request_json")
            .map_err(|_| WorkloadError::RepositoryUnavailable)?,
    )
    .map_err(|_| WorkloadError::RepositoryUnavailable)?;
    let result = row
        .try_get::<Option<serde_json::Value>, _>("result_json")
        .map_err(|_| WorkloadError::RepositoryUnavailable)?
        .map(|value| {
            serde_json::from_value(value).map_err(|_| WorkloadError::RepositoryUnavailable)
        })
        .transpose()?;
    let claim_id = row
        .try_get::<Option<String>, _>("claim_id")
        .map_err(|_| WorkloadError::RepositoryUnavailable)?;
    let expires = row
        .try_get::<Option<i64>, _>("claim_expires_at_unix_ms")
        .map_err(|_| WorkloadError::RepositoryUnavailable)?;
    let record = WorkloadExecutionRecord {
        execution_id: request.context.operation_id.clone(),
        context: request.context.clone(),
        artifact: request.artifact.clone(),
        request,
        in_progress: claim_id.is_some(),
        claim_id,
        claim_expires_at_unix_ms: expires,
        result,
    };
    record.validate()?;
    Ok(record)
}
