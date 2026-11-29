//! PostgreSQL concurrency and fencing evidence for VM workload claims.

use std::{error::Error, io, sync::Arc, time::UNIX_EPOCH};

use sdkwork_database_id::SnowflakeIdGenerator;
use sdkwork_vm_workload_repository_sqlx::PgWorkloadExecutionRepository;
use sdkwork_vm_workload_service::{
    ExecutionClaim, ExecutionClaimToken, ExecutionContext, ExecutionStep, GuestWorkloadRequest,
    RollbackPolicy, WorkloadArtifact, WorkloadArtifactFormat, WorkloadError,
    WorkloadExecutionPhase, WorkloadExecutionRecord, WorkloadExecutionRepository,
    WorkloadExecutionResult, WorkloadExecutionState, WorkloadHandle,
};
use sqlx::{PgPool, postgres::PgPoolOptions};

const TEST_DATABASE_URL: &str = "SDKWORK_VM_TEST_DATABASE_URL";
const TENANT_ID: &str = "9000000000001";
const SUBJECT_ID: &str = "9000000000002";

#[tokio::test]
#[ignore = "requires an explicitly provisioned PostgreSQL database via SDKWORK_VM_TEST_DATABASE_URL"]
async fn enforces_concurrent_claims_and_expired_claim_fencing() -> Result<(), Box<dyn Error>> {
    let database_url = std::env::var(TEST_DATABASE_URL).map_err(|_| {
        io::Error::other(format!(
            "set {TEST_DATABASE_URL} to an isolated PostgreSQL test database"
        ))
    })?;
    let (pool, schema) = test_pool(&database_url).await?;
    let repository = Arc::new(PgWorkloadExecutionRepository::new(
        pool.clone(),
        Arc::new(
            SnowflakeIdGenerator::new(11).map_err(|error| io::Error::other(error.to_string()))?,
        ),
    ));

    let scenario = run_claim_scenarios(&pool, &repository).await;
    remove_schema(&database_url, pool, &schema).await?;
    scenario
}

async fn run_claim_scenarios(
    pool: &PgPool,
    repository: &Arc<PgWorkloadExecutionRepository>,
) -> Result<(), Box<dyn Error>> {
    let suffix = unique_suffix()?;
    let concurrent_request = request(&format!("concurrent-{suffix}"), 7)?;
    let claim_expiry = unix_time_millis()? + 60_000;
    let first_repository = Arc::clone(repository);
    let second_repository = Arc::clone(repository);
    let first_request = concurrent_request.clone();
    let second_request = concurrent_request.clone();
    let (first, second) = tokio::join!(
        first_repository.claim(&first_request, claim_expiry),
        second_repository.claim(&second_request, claim_expiry),
    );

    let mut claims = Vec::new();
    let mut in_progress_count = 0;
    for result in [first, second] {
        match result {
            Ok(ExecutionClaim::Claimed(token)) => claims.push(token),
            Err(WorkloadError::InProgress) => in_progress_count += 1,
            other => {
                return Err(io::Error::other(format!(
                    "concurrent claim returned unexpected result: {other:?}"
                ))
                .into());
            }
        }
    }
    if claims.len() != 1 || in_progress_count != 1 {
        return Err(io::Error::other(
            "concurrent retries must produce one claim and one in-progress result",
        )
        .into());
    }

    let expired_completion_request = request(&format!("expired-complete-{suffix}"), 10)?;
    let expired_completion_token = claim(repository, &expired_completion_request).await?;
    expire_claim(pool, &expired_completion_request).await?;
    let expired_record = execution_record(
        &expired_completion_request,
        &expired_completion_token,
        unix_time_millis()?,
    )?;
    let mut failures = Vec::new();
    if repository
        .complete(&expired_completion_token, expired_record)
        .await
        != Err(WorkloadError::StaleClaim)
    {
        failures.push("expired claim completed before replacement".to_owned());
    }

    let recovery_request = request(&format!("expired-recovery-{suffix}"), 20)?;
    let old_token = claim(repository, &recovery_request).await?;
    expire_claim(pool, &recovery_request).await?;
    let expired_record = match repository
        .claim(&recovery_request, unix_time_millis()? + 60_000)
        .await?
    {
        ExecutionClaim::Expired(record) => record,
        other => {
            return Err(io::Error::other(format!(
                "expired lease did not enter recovery: {other:?}"
            ))
            .into());
        }
    };
    let mut replacement_request = recovery_request.clone();
    replacement_request.context.fencing_generation += 1;
    let replacement_expiry = unix_time_millis()? + 60_000;
    let replacement_token = repository
        .replace_expired_claim(&replacement_request, &expired_record, replacement_expiry)
        .await?;

    let stale_record = execution_record(
        &recovery_request,
        &old_token,
        expired_record
            .claim_expires_at_unix_ms
            .ok_or_else(|| io::Error::other("expired workload record has no lease expiry"))?,
    )?;
    if repository.complete(&old_token, stale_record).await != Err(WorkloadError::StaleClaim) {
        failures.push("replaced claim was allowed to complete".to_owned());
    }

    let current_record =
        execution_record(&replacement_request, &replacement_token, replacement_expiry)?;
    repository
        .complete(&replacement_token, current_record)
        .await?;

    if failures.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(failures.join("; ")).into())
    }
}

async fn claim(
    repository: &PgWorkloadExecutionRepository,
    request: &GuestWorkloadRequest,
) -> Result<ExecutionClaimToken, Box<dyn Error>> {
    match repository
        .claim(request, unix_time_millis()? + 60_000)
        .await?
    {
        ExecutionClaim::Claimed(token) => Ok(token),
        other => Err(io::Error::other(format!("initial claim failed: {other:?}")).into()),
    }
}

async fn expire_claim(pool: &PgPool, request: &GuestWorkloadRequest) -> Result<(), Box<dyn Error>> {
    let tenant_id = request.context.tenant_id.parse::<i64>()?;
    let updated = sqlx::query("UPDATE vm_workload_execution SET claim_expires_at = clock_timestamp() - interval '1 second' WHERE tenant_id = $1 AND operation_id = $2 AND state = 'in_progress'")
        .bind(tenant_id)
        .bind(&request.context.operation_id)
        .execute(pool)
        .await?;
    if updated.rows_affected() != 1 {
        return Err(io::Error::other("test lease expiry did not update one row").into());
    }
    Ok(())
}

fn request(
    operation_id: &str,
    fencing_generation: i64,
) -> Result<GuestWorkloadRequest, Box<dyn Error>> {
    let deadline = unix_time_millis()? + 120_000;
    let request = GuestWorkloadRequest {
        context: ExecutionContext {
            tenant_id: TENANT_ID.to_owned(),
            subject_id: SUBJECT_ID.to_owned(),
            project_id: None,
            compute_instance_id: "compute-instance-1".to_owned(),
            compute_node_id: "compute-node-1".to_owned(),
            provider_type: "libvirt".to_owned(),
            compute_task_id: format!("task-{operation_id}"),
            compute_create_operation_id: None,
            operation_id: operation_id.to_owned(),
            idempotency_key: format!("idempotency-{operation_id}"),
            fencing_generation,
            correlation_id: format!("trace-{operation_id}"),
            deadline_unix_ms: deadline,
        },
        artifact: WorkloadArtifact {
            app_id: "app-1".to_owned(),
            platform_target_id: "target-1".to_owned(),
            deployment_id: "deployment-1".to_owned(),
            release_id: "release-1".to_owned(),
            package_id: "package-1".to_owned(),
            drive_node_id: "drive-node-1".to_owned(),
            drive_node_version_id: Some("drive-version-1".to_owned()),
            format: WorkloadArtifactFormat::TarGz,
            digest_sha256: "a".repeat(64),
            manifest_sha256: Some("b".repeat(64)),
        },
        artifact_delegation: None,
        provider_instance_id: "provider-instance-1".to_owned(),
        rollback_policy: RollbackPolicy::OnFailure,
    };
    request.validate()?;
    Ok(request)
}

fn execution_record(
    request: &GuestWorkloadRequest,
    token: &ExecutionClaimToken,
    claim_expires_at_unix_ms: i64,
) -> Result<WorkloadExecutionRecord, Box<dyn Error>> {
    let result = WorkloadExecutionResult {
        context: request.context.clone(),
        artifact: request.artifact.clone(),
        execution_id: request.context.operation_id.clone(),
        handle: Some(WorkloadHandle::new("guest-workload-1")?),
        steps: vec![
            ExecutionStep::Installed,
            ExecutionStep::Started,
            ExecutionStep::Healthy,
        ],
        state: WorkloadExecutionState::Healthy,
        failure_phase: None::<WorkloadExecutionPhase>,
        failure: None,
    };
    let record = WorkloadExecutionRecord {
        execution_id: request.context.operation_id.clone(),
        context: request.context.clone(),
        artifact: request.artifact.clone(),
        request: request.clone(),
        in_progress: true,
        claim_id: Some(token.claim_id.clone()),
        claim_expires_at_unix_ms: Some(claim_expires_at_unix_ms),
        result: Some(result),
    };
    record.validate()?;
    Ok(record)
}

async fn test_pool(database_url: &str) -> Result<(PgPool, String), Box<dyn Error>> {
    let suffix = unique_suffix()?;
    let schema = format!("vm_workload_test_{}_{}", std::process::id(), suffix);
    let admin = PgPool::connect(database_url).await?;
    sqlx::query(&format!("CREATE SCHEMA \"{schema}\""))
        .execute(&admin)
        .await?;
    let isolated_schema = schema.clone();
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .after_connect(move |connection, _metadata| {
            let schema = isolated_schema.clone();
            Box::pin(async move {
                sqlx::query(&format!("SET search_path TO \"{schema}\", public"))
                    .execute(connection)
                    .await?;
                Ok(())
            })
        })
        .connect(database_url)
        .await?;
    sqlx::raw_sql(include_str!(
        "../../../database/ddl/baseline/postgres/0001_vm_baseline.sql"
    ))
    .execute(&pool)
    .await?;
    admin.close().await;
    Ok((pool, schema))
}

async fn remove_schema(
    database_url: &str,
    pool: PgPool,
    schema: &str,
) -> Result<(), Box<dyn Error>> {
    pool.close().await;
    let admin = PgPool::connect(database_url).await?;
    sqlx::query(&format!("DROP SCHEMA IF EXISTS \"{schema}\" CASCADE"))
        .execute(&admin)
        .await?;
    admin.close().await;
    Ok(())
}

fn unix_time_millis() -> Result<i64, io::Error> {
    let millis = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_millis();
    i64::try_from(millis).map_err(io::Error::other)
}

fn unique_suffix() -> Result<String, io::Error> {
    let nanos = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    Ok(format!("{}_{nanos}", std::process::id()))
}
