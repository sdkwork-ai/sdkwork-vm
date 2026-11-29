use async_trait::async_trait;
use tokio::time::{Instant, timeout_at};

use crate::{
    ExecutionClaim, ExecutionClaimToken, ExecutionContext, ExecutionStep, GuestWorkloadRequest,
    RollbackPolicy, WorkloadError, WorkloadExecutionPhase, WorkloadExecutionRecord,
    WorkloadExecutionResult, WorkloadExecutionState, WorkloadHandle, WorkloadReconciliationOutcome,
};

/// Provider and Guest implementation used by the VM workload service.
#[async_trait]
pub trait GuestWorkloadExecutor: Send + Sync {
    /// Installs and verifies the immutable artifact in the selected guest.
    ///
    /// If installation partially mutates a guest and cannot return a handle,
    /// the executor must clean up those changes or return `OutcomeUnknown` so
    /// the caller reconciles before retrying.
    async fn install(
        &self,
        context: &ExecutionContext,
        request: &GuestWorkloadRequest,
    ) -> Result<WorkloadHandle, WorkloadError>;
    /// Starts the installed workload.
    async fn start(
        &self,
        context: &ExecutionContext,
        handle: &WorkloadHandle,
    ) -> Result<(), WorkloadError>;
    /// Checks readiness and health of the started workload.
    async fn health(
        &self,
        context: &ExecutionContext,
        handle: &WorkloadHandle,
    ) -> Result<(), WorkloadError>;
    /// Removes a partially installed workload during rollback.
    async fn rollback(
        &self,
        context: &ExecutionContext,
        handle: &WorkloadHandle,
    ) -> Result<(), WorkloadError>;

    /// Reconciles provider state after an execution claim lease expired.
    ///
    /// Providers must inspect their authoritative runtime state using the
    /// operation and provider instance identities. The default is fail-closed
    /// because retrying without reconciliation can duplicate a workload.
    async fn reconcile(
        &self,
        _context: &ExecutionContext,
        _request: &GuestWorkloadRequest,
        _expired_record: &WorkloadExecutionRecord,
    ) -> Result<WorkloadReconciliationOutcome, WorkloadError> {
        Err(WorkloadError::Unsupported)
    }
}

/// Persistence port that enforces operation idempotency and tenant isolation.
#[async_trait]
pub trait WorkloadExecutionRepository: Send + Sync {
    /// Atomically claims an operation or returns its existing evidence.
    ///
    /// A claim must be protected by a finite lease. Once its lease expires,
    /// another worker can recover the operation only after fencing the prior
    /// claim and reconciling provider state. Implementations must bind the claim
    /// to tenant, operation, idempotency key, immutable artifact and fencing generation.
    async fn claim(
        &self,
        request: &GuestWorkloadRequest,
        claim_expires_at_unix_ms: i64,
    ) -> Result<ExecutionClaim, WorkloadError>;

    /// Stores a terminal result for the claimed operation.
    async fn complete(
        &self,
        token: &ExecutionClaimToken,
        record: WorkloadExecutionRecord,
    ) -> Result<(), WorkloadError>;

    /// Replaces an expired claim after provider reconciliation.
    ///
    /// Implementations must atomically verify the old claim is expired, bind
    /// the replacement to the request identities, and return a new claim
    /// token. A stale worker holding the old token must fail completion.
    async fn replace_expired_claim(
        &self,
        _request: &GuestWorkloadRequest,
        _expired_record: &WorkloadExecutionRecord,
        _claim_expires_at_unix_ms: i64,
    ) -> Result<ExecutionClaimToken, WorkloadError> {
        Err(WorkloadError::Unsupported)
    }
}

/// Orchestrates install, start, health, and optional rollback as one VM execution.
pub struct WorkloadExecutionService<E> {
    executor: E,
    repository: std::sync::Arc<dyn WorkloadExecutionRepository>,
}

impl<E: GuestWorkloadExecutor> WorkloadExecutionService<E> {
    /// Creates a service around one configured guest executor.
    #[must_use]
    pub fn new(executor: E, repository: std::sync::Arc<dyn WorkloadExecutionRepository>) -> Self {
        Self {
            executor,
            repository,
        }
    }

    /// Executes one request with its absolute deadline.
    ///
    /// # Errors
    ///
    /// Returns a validation error, an expired-deadline error, or
    /// `RollbackFailed` when the requested cleanup could not be confirmed.
    pub async fn execute(
        &self,
        request: GuestWorkloadRequest,
    ) -> Result<WorkloadExecutionResult, WorkloadError> {
        request.validate()?;
        deadline(request.context.deadline_unix_ms)?;
        let claim_expires_at_unix_ms = request.claim_lease_deadline_unix_ms()?;
        let token = match self
            .repository
            .claim(&request, claim_expires_at_unix_ms)
            .await?
        {
            ExecutionClaim::Claimed(token) => token,
            ExecutionClaim::Existing(record) => {
                record.validate()?;
                request.validate_retry_against(&record.request)?;
                if record.in_progress {
                    return Err(WorkloadError::InProgress);
                }
                return record.result.ok_or(WorkloadError::OutcomeUnknown);
            }
            ExecutionClaim::InProgress => return Err(WorkloadError::InProgress),
            ExecutionClaim::Expired(record) => {
                record.validate()?;
                request.validate_retry_against(&record.request)?;
                return Err(WorkloadError::OutcomeUnknown);
            }
        };
        self.execute_claimed_with_token(request, token).await
    }

    /// Reconciles an expired execution claim and resumes execution.
    ///
    /// This method only retries after the provider has confirmed that no
    /// workload mutation remains. It never retries an uncertain or still-
    /// present workload.
    ///
    /// # Errors
    ///
    /// Returns `OutcomeUnknown` when provider reconciliation cannot prove that
    /// the workload is absent, `InProgress` when another claim is active,
    /// `Conflict` when the retry changes an immutable operation identity, or a
    /// repository/provider error when the claim cannot be safely replaced.
    pub async fn recover_expired(
        &self,
        request: GuestWorkloadRequest,
    ) -> Result<WorkloadExecutionResult, WorkloadError> {
        request.validate()?;
        let deadline = deadline(request.context.deadline_unix_ms)?;
        let claim_expires_at_unix_ms = request.claim_lease_deadline_unix_ms()?;
        let expired = match self
            .repository
            .claim(&request, claim_expires_at_unix_ms)
            .await?
        {
            ExecutionClaim::Expired(record) => record,
            ExecutionClaim::InProgress => return Err(WorkloadError::InProgress),
            ExecutionClaim::Claimed(_) | ExecutionClaim::Existing(_) => {
                return Err(WorkloadError::Conflict);
            }
        };
        request.validate_retry_against(&expired.request)?;
        let outcome = timeout_at(
            deadline,
            self.executor
                .reconcile(&request.context, &request, &expired),
        )
        .await
        .map_err(|_| WorkloadError::OutcomeUnknown)??;
        match outcome {
            WorkloadReconciliationOutcome::SafeToRetry => {
                let token = self
                    .repository
                    .replace_expired_claim(&request, &expired, claim_expires_at_unix_ms)
                    .await?;
                self.execute_claimed_with_token(request, token).await
            }
            WorkloadReconciliationOutcome::WorkloadPresent
            | WorkloadReconciliationOutcome::Unknown => Err(WorkloadError::OutcomeUnknown),
        }
    }

    async fn execute_claimed(
        &self,
        request: GuestWorkloadRequest,
    ) -> Result<WorkloadExecutionResult, WorkloadError> {
        let context = request.context.clone();
        let deadline = deadline(context.deadline_unix_ms)?;
        let mut steps = Vec::new();
        let handle = match timeout_at(deadline, self.executor.install(&context, &request)).await {
            Ok(Ok(handle)) => handle,
            Ok(Err(error)) => {
                return Ok(result(
                    &request,
                    None,
                    steps,
                    classify_failure(error),
                    Some(WorkloadExecutionPhase::Install),
                    Some(error),
                ));
            }
            Err(_) => {
                return Ok(result(
                    &request,
                    None,
                    steps,
                    WorkloadExecutionState::OutcomeUnknown,
                    Some(WorkloadExecutionPhase::Install),
                    Some(WorkloadError::OutcomeUnknown),
                ));
            }
        };
        steps.push(ExecutionStep::Installed);

        let start = timeout_at(deadline, self.executor.start(&context, &handle))
            .await
            .map_err(|_| WorkloadError::OutcomeUnknown)
            .and_then(|result| result);
        if let Err(error) = start {
            return self
                .failure(
                    &request,
                    handle,
                    steps,
                    error,
                    WorkloadExecutionPhase::Start,
                )
                .await;
        }
        steps.push(ExecutionStep::Started);

        let health = timeout_at(deadline, self.executor.health(&context, &handle))
            .await
            .map_err(|_| WorkloadError::OutcomeUnknown)
            .and_then(|result| result);
        if let Err(error) = health {
            return self
                .failure(
                    &request,
                    handle,
                    steps,
                    error,
                    WorkloadExecutionPhase::Health,
                )
                .await;
        }
        steps.push(ExecutionStep::Healthy);
        Ok(result(
            &request,
            Some(handle),
            steps,
            WorkloadExecutionState::Healthy,
            None,
            None,
        ))
    }

    async fn execute_claimed_with_token(
        &self,
        request: GuestWorkloadRequest,
        token: ExecutionClaimToken,
    ) -> Result<WorkloadExecutionResult, WorkloadError> {
        if token.fencing_generation != request.context.fencing_generation {
            return Err(WorkloadError::Conflict);
        }
        let mut result = self.execute_claimed(request.clone()).await?;
        let record = WorkloadExecutionRecord {
            execution_id: result.execution_id.clone(),
            context: result.context.clone(),
            artifact: result.artifact.clone(),
            request,
            in_progress: false,
            claim_id: None,
            claim_expires_at_unix_ms: None,
            result: Some(result.clone()),
        };
        match self.repository.complete(&token, record).await {
            Ok(()) => Ok(result),
            Err(WorkloadError::StaleClaim) => Err(WorkloadError::StaleClaim),
            Err(_) => {
                result.state = WorkloadExecutionState::OutcomeUnknown;
                result.failure_phase = Some(WorkloadExecutionPhase::Commit);
                result.failure = Some(WorkloadError::OutcomeUnknown);
                Ok(result)
            }
        }
    }

    async fn failure(
        &self,
        request: &GuestWorkloadRequest,
        handle: WorkloadHandle,
        mut steps: Vec<ExecutionStep>,
        error: WorkloadError,
        phase: WorkloadExecutionPhase,
    ) -> Result<WorkloadExecutionResult, WorkloadError> {
        if error == WorkloadError::OutcomeUnknown {
            return Ok(result(
                request,
                Some(handle),
                steps,
                WorkloadExecutionState::OutcomeUnknown,
                Some(phase),
                Some(error),
            ));
        }
        if request.rollback_policy == RollbackPolicy::Never {
            return Ok(result(
                request,
                Some(handle),
                steps,
                WorkloadExecutionState::Failed,
                Some(phase),
                Some(error),
            ));
        }

        let deadline = deadline(request.context.deadline_unix_ms)?;
        match timeout_at(deadline, self.executor.rollback(&request.context, &handle)).await {
            Ok(Ok(())) => {
                steps.push(ExecutionStep::RolledBack);
                Ok(result(
                    request,
                    None,
                    steps,
                    WorkloadExecutionState::RolledBack,
                    Some(phase),
                    Some(error),
                ))
            }
            Ok(Err(_)) | Err(_) => Ok(result(
                request,
                Some(handle),
                steps,
                WorkloadExecutionState::OutcomeUnknown,
                Some(WorkloadExecutionPhase::Rollback),
                Some(WorkloadError::RollbackFailed),
            )),
        }
    }
}

fn deadline(deadline_unix_ms: i64) -> Result<Instant, WorkloadError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| WorkloadError::InvalidRequest)?
        .as_millis();
    let deadline = u128::try_from(deadline_unix_ms).map_err(|_| WorkloadError::InvalidRequest)?;
    let remaining_ms = deadline
        .checked_sub(now)
        .filter(|remaining| *remaining > 0)
        .ok_or(WorkloadError::Unavailable)?;
    let duration = std::time::Duration::from_millis(
        u64::try_from(remaining_ms).map_err(|_| WorkloadError::InvalidRequest)?,
    );
    Instant::now()
        .checked_add(duration)
        .ok_or(WorkloadError::InvalidRequest)
}

fn classify_failure(error: WorkloadError) -> WorkloadExecutionState {
    if error == WorkloadError::OutcomeUnknown {
        WorkloadExecutionState::OutcomeUnknown
    } else {
        WorkloadExecutionState::Failed
    }
}

fn result(
    request: &GuestWorkloadRequest,
    handle: Option<WorkloadHandle>,
    steps: Vec<ExecutionStep>,
    state: WorkloadExecutionState,
    failure_phase: Option<WorkloadExecutionPhase>,
    failure: Option<WorkloadError>,
) -> WorkloadExecutionResult {
    WorkloadExecutionResult {
        context: request.context.clone(),
        artifact: request.artifact.clone(),
        execution_id: request.context.operation_id.clone(),
        handle,
        steps,
        state,
        failure_phase,
        failure,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::{
        ArtifactReadDelegation, ExecutionClaimToken, WorkloadArtifact, WorkloadArtifactFormat,
    };
    use sdkwork_compute_service::{
        RuntimeInstanceSpec, RuntimeOperation, RuntimeOperationContext, RuntimeOperationRequest,
    };
    use std::collections::{BTreeMap, HashMap};

    fn event_log<'a>(
        events: &'a Mutex<Vec<&'static str>>,
    ) -> std::sync::MutexGuard<'a, Vec<&'static str>> {
        events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[derive(Default)]
    struct InMemoryExecutionRepository {
        records: Mutex<HashMap<String, WorkloadExecutionRecord>>,
        next_claim: Mutex<u64>,
    }

    #[async_trait]
    impl WorkloadExecutionRepository for InMemoryExecutionRepository {
        async fn claim(
            &self,
            request: &GuestWorkloadRequest,
            claim_expires_at_unix_ms: i64,
        ) -> Result<ExecutionClaim, WorkloadError> {
            if claim_expires_at_unix_ms <= 0
                || claim_expires_at_unix_ms > request.context.deadline_unix_ms
            {
                return Err(WorkloadError::InvalidRequest);
            }
            let mut records = self
                .records
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(record) = records.get(&request.context.operation_id) {
                if record.in_progress {
                    let expires_at = record.claim_expires_at_unix_ms.unwrap_or_default();
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis();
                    if u128::try_from(expires_at).unwrap_or_default() <= now_ms {
                        return Ok(ExecutionClaim::Expired(record.clone()));
                    }
                    return Err(WorkloadError::InProgress);
                }
                return Ok(ExecutionClaim::Existing(record.clone()));
            }
            let mut next_claim = self
                .next_claim
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *next_claim += 1;
            records.insert(
                request.context.operation_id.clone(),
                WorkloadExecutionRecord {
                    execution_id: request.context.operation_id.clone(),
                    context: request.context.clone(),
                    artifact: request.artifact.clone(),
                    request: request.clone(),
                    in_progress: true,
                    claim_id: Some(next_claim.to_string()),
                    claim_expires_at_unix_ms: Some(claim_expires_at_unix_ms),
                    result: None,
                },
            );
            Ok(ExecutionClaim::Claimed(ExecutionClaimToken {
                claim_id: next_claim.to_string(),
                fencing_generation: request.context.fencing_generation,
            }))
        }

        async fn complete(
            &self,
            token: &ExecutionClaimToken,
            mut record: WorkloadExecutionRecord,
        ) -> Result<(), WorkloadError> {
            record.validate()?;
            let mut records = self
                .records
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let existing = records
                .get_mut(&record.execution_id)
                .ok_or(WorkloadError::StaleClaim)?;
            if existing.context.fencing_generation != token.fencing_generation
                || record.context.fencing_generation != token.fencing_generation
                || !existing.in_progress
                || existing.claim_id.as_deref() != Some(token.claim_id.as_str())
            {
                return Err(WorkloadError::StaleClaim);
            }
            record.in_progress = false;
            record.claim_id = None;
            record.claim_expires_at_unix_ms = None;
            records.insert(record.execution_id.clone(), record);
            Ok(())
        }

        async fn replace_expired_claim(
            &self,
            request: &GuestWorkloadRequest,
            expired_record: &WorkloadExecutionRecord,
            claim_expires_at_unix_ms: i64,
        ) -> Result<ExecutionClaimToken, WorkloadError> {
            request.validate_retry_against(&expired_record.request)?;
            let mut records = self
                .records
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let record = records
                .get_mut(&request.context.operation_id)
                .ok_or(WorkloadError::StaleClaim)?;
            if !record.in_progress
                || record.claim_expires_at_unix_ms.unwrap_or_default()
                    > std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis()
                        .try_into()
                        .unwrap_or(i64::MAX)
            {
                return Err(WorkloadError::StaleClaim);
            }
            let mut next_claim = self
                .next_claim
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *next_claim += 1;
            let claim_id = next_claim.to_string();
            record.request = request.clone();
            record.context = request.context.clone();
            record.artifact = request.artifact.clone();
            record.claim_id = Some(claim_id.clone());
            record.claim_expires_at_unix_ms = Some(claim_expires_at_unix_ms);
            Ok(ExecutionClaimToken {
                claim_id,
                fencing_generation: request.context.fencing_generation,
            })
        }
    }

    #[derive(Clone)]
    struct FakeExecutor {
        events: Arc<Mutex<Vec<&'static str>>>,
        fail_health: bool,
        fail_rollback: bool,
    }

    #[async_trait]
    impl GuestWorkloadExecutor for FakeExecutor {
        async fn install(
            &self,
            _: &ExecutionContext,
            _: &GuestWorkloadRequest,
        ) -> Result<WorkloadHandle, WorkloadError> {
            event_log(&self.events).push("install");
            WorkloadHandle::new("guest-workload-1")
        }
        async fn start(
            &self,
            _: &ExecutionContext,
            _: &WorkloadHandle,
        ) -> Result<(), WorkloadError> {
            event_log(&self.events).push("start");
            Ok(())
        }
        async fn health(
            &self,
            _: &ExecutionContext,
            _: &WorkloadHandle,
        ) -> Result<(), WorkloadError> {
            event_log(&self.events).push("health");
            if self.fail_health {
                Err(WorkloadError::Unhealthy)
            } else {
                Ok(())
            }
        }
        async fn rollback(
            &self,
            _: &ExecutionContext,
            _: &WorkloadHandle,
        ) -> Result<(), WorkloadError> {
            event_log(&self.events).push("rollback");
            if self.fail_rollback {
                Err(WorkloadError::Unavailable)
            } else {
                Ok(())
            }
        }

        async fn reconcile(
            &self,
            _: &ExecutionContext,
            _: &GuestWorkloadRequest,
            _: &WorkloadExecutionRecord,
        ) -> Result<WorkloadReconciliationOutcome, WorkloadError> {
            event_log(&self.events).push("reconcile");
            Ok(WorkloadReconciliationOutcome::SafeToRetry)
        }
    }

    fn test_service(executor: FakeExecutor) -> WorkloadExecutionService<FakeExecutor> {
        WorkloadExecutionService::new(executor, Arc::new(InMemoryExecutionRepository::default()))
    }

    fn request(policy: RollbackPolicy) -> GuestWorkloadRequest {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        GuestWorkloadRequest {
            context: ExecutionContext {
                tenant_id: "tenant-1".to_owned(),
                subject_id: "subject-1".to_owned(),
                project_id: Some("project-1".to_owned()),
                compute_instance_id: "instance-1".to_owned(),
                compute_node_id: "node-1".to_owned(),
                provider_type: "docker".to_owned(),
                compute_task_id: "task-1".to_owned(),
                compute_create_operation_id: None,
                operation_id: "operation-1".to_owned(),
                idempotency_key: "idempotency-1".to_owned(),
                fencing_generation: 2,
                correlation_id: "trace-1".to_owned(),
                deadline_unix_ms: i64::try_from(now_ms + 10_000).unwrap_or(i64::MAX),
            },
            artifact: WorkloadArtifact {
                app_id: "app-1".to_owned(),
                platform_target_id: "target-1".to_owned(),
                deployment_id: "deployment-1".to_owned(),
                release_id: "release-1".to_owned(),
                package_id: "package-1".to_owned(),
                drive_node_id: "drive-node-1".to_owned(),
                drive_node_version_id: Some("drive-version-1".to_owned()),
                format: WorkloadArtifactFormat::OciImage,
                digest_sha256: "a".repeat(64),
                manifest_sha256: None,
            },
            artifact_delegation: None,
            provider_instance_id: "provider-instance-1".to_owned(),
            rollback_policy: policy,
        }
    }

    #[test]
    fn transient_delegation_is_accepted_but_never_serialized_or_debugged() {
        let mut workload = request(RollbackPolicy::Never);
        let delegation = ArtifactReadDelegation {
            issuer: "deployments-issuer".to_owned(),
            tenant_id: workload.context.tenant_id.clone(),
            subject_id: workload.context.subject_id.clone(),
            project_id: workload.context.project_id.clone(),
            app_id: workload.artifact.app_id.clone(),
            platform_target_id: workload.artifact.platform_target_id.clone(),
            deployment_id: workload.artifact.deployment_id.clone(),
            release_id: workload.artifact.release_id.clone(),
            package_id: workload.artifact.package_id.clone(),
            drive_node_id: workload.artifact.drive_node_id.clone(),
            drive_node_version_id: workload
                .artifact
                .drive_node_version_id
                .clone()
                .unwrap_or_default(),
            format: workload.artifact.format,
            runtime_reference: Some(format!(
                "registry.invalid/app@sha256:{}",
                workload.artifact.digest_sha256
            )),
            digest_sha256: workload.artifact.digest_sha256.clone(),
            manifest_sha256: workload.artifact.manifest_sha256.clone(),
            operation_id: workload.context.operation_id.clone(),
            audience: "sdkwork-drive-artifact".to_owned(),
            issued_at_unix_ms: 1_000,
            expires_at_unix_ms: 2_000,
            replay_id: "replay-1".to_owned(),
            content_length_bytes: 10,
            signed_token: "secret-signed-token-for-tests".to_owned(),
        };
        workload.artifact_delegation = Some(delegation.clone());
        assert!(workload.validate().is_ok());

        let debug = format!("{workload:?}");
        assert!(!debug.contains("secret-signed-token-for-tests"));
        assert!(debug.contains("[REDACTED]"));

        let serialized = serde_json::to_value(&workload);
        assert!(serialized.is_ok());
        let Ok(serialized) = serialized else { return };
        assert!(serialized.get("artifactDelegation").is_none());
        assert!(
            !serialized
                .to_string()
                .contains("secret-signed-token-for-tests")
        );

        let mut incoming = serialized;
        let serialized_delegation = serde_json::to_value(&delegation);
        assert!(serialized_delegation.is_ok());
        let Ok(mut serialized_delegation) = serialized_delegation else {
            return;
        };
        assert!(
            !serialized_delegation
                .to_string()
                .contains("secret-signed-token-for-tests")
        );
        serialized_delegation["signedToken"] =
            serde_json::Value::String("secret-signed-token-for-tests".to_owned());
        incoming["artifactDelegation"] = serialized_delegation;
        let decoded = serde_json::from_value::<GuestWorkloadRequest>(incoming);
        assert!(decoded.is_ok_and(|value| {
            value
                .artifact_delegation
                .is_some_and(|grant| grant.signed_token == "secret-signed-token-for-tests")
        }));
    }

    #[test]
    fn carries_compute_authorization_and_fencing_into_workload_context() {
        let operation = RuntimeOperationRequest {
            provider_type: "docker".to_owned(),
            node_id: "node-1".to_owned(),
            context: RuntimeOperationContext {
                tenant_id: "tenant-1".to_owned(),
                subject_id: "subject-1".to_owned(),
                project_id: Some("project-1".to_owned()),
                correlation_id: "trace-1".to_owned(),
                task_id: "task-1".to_owned(),
                operation_id: "operation-1".to_owned(),
                idempotency_key: "idempotency-1".to_owned(),
                fencing_generation: 8,
                deadline_unix_ms: 1_888_000_000_000,
            },
            instance_id: "instance-1".to_owned(),
            provider_instance_id: Some("provider-instance-1".to_owned()),
            operation: RuntimeOperation::Create(RuntimeInstanceSpec {
                image: "registry.invalid/app@sha256:immutable".to_owned(),
                command: Vec::new(),
                cpu_millis: 1000,
                memory_bytes: 64 * 1024 * 1024,
                disk_bytes: None,
                labels: BTreeMap::new(),
            }),
        };
        let context = ExecutionContext::try_from(&operation);
        assert_eq!(
            context.as_ref().map(|value| value.tenant_id.as_str()),
            Ok("tenant-1")
        );
        assert_eq!(
            context.as_ref().map(|value| value.compute_node_id.as_str()),
            Ok("node-1")
        );
        assert_eq!(
            context.as_ref().map(|value| value.provider_type.as_str()),
            Ok("docker")
        );
        assert_eq!(
            context.as_ref().map(|value| value.subject_id.as_str()),
            Ok("subject-1")
        );
        assert_eq!(
            context.as_ref().map(|value| value.project_id.as_deref()),
            Ok(Some("project-1"))
        );
        assert_eq!(
            context.as_ref().map(|value| value.idempotency_key.as_str()),
            Ok("idempotency-1")
        );
        assert_eq!(
            context.as_ref().map(|value| value.fencing_generation),
            Ok(8)
        );
    }

    #[tokio::test]
    async fn executes_install_start_and_health() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let service = test_service(FakeExecutor {
            events: Arc::clone(&events),
            fail_health: false,
            fail_rollback: false,
        });
        let response = service.execute(request(RollbackPolicy::OnFailure)).await;
        assert_eq!(
            response.as_ref().map(|item| item.state),
            Ok(WorkloadExecutionState::Healthy)
        );
        assert_eq!(
            response.as_ref().map(|item| item.steps.as_slice()),
            Ok(&[
                ExecutionStep::Installed,
                ExecutionStep::Started,
                ExecutionStep::Healthy
            ][..])
        );
        assert_eq!(
            event_log(&events).as_slice(),
            &["install", "start", "health"]
        );
    }

    #[tokio::test]
    async fn replays_completed_operation_without_repeating_guest_mutations() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let service = test_service(FakeExecutor {
            events: Arc::clone(&events),
            fail_health: false,
            fail_rollback: false,
        });
        let request = request(RollbackPolicy::OnFailure);
        let first = service.execute(request.clone()).await;
        let replay = service.execute(request).await;
        assert_eq!(
            first.as_ref().map(|result| result.state),
            Ok(WorkloadExecutionState::Healthy)
        );
        assert_eq!(replay, first);
        assert_eq!(
            event_log(&events).as_slice(),
            &["install", "start", "health"]
        );
    }

    #[tokio::test]
    async fn rejects_retry_with_a_different_artifact_identity() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let service = test_service(FakeExecutor {
            events: Arc::clone(&events),
            fail_health: false,
            fail_rollback: false,
        });
        let request = request(RollbackPolicy::OnFailure);
        let _ = service.execute(request.clone()).await;
        let mut retry = request;
        retry.artifact.release_id = "release-other".to_owned();
        assert_eq!(service.execute(retry).await, Err(WorkloadError::Conflict));
        assert_eq!(
            event_log(&events).as_slice(),
            &["install", "start", "health"]
        );
    }

    #[tokio::test]
    async fn expired_claim_requires_provider_reconciliation_before_retry() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let repository = Arc::new(InMemoryExecutionRepository::default());
        let repository_port: Arc<dyn WorkloadExecutionRepository> = repository.clone();
        let service = WorkloadExecutionService::new(
            FakeExecutor {
                events: Arc::clone(&events),
                fail_health: false,
                fail_rollback: false,
            },
            repository_port,
        );
        let request = request(RollbackPolicy::OnFailure);
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let expired_at = i64::try_from(now_ms.saturating_sub(1)).unwrap_or(0);
        let mut expired_request = request.clone();
        expired_request.context.deadline_unix_ms = i64::MAX;
        {
            let mut records = repository
                .records
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            records.insert(
                request.context.operation_id.clone(),
                WorkloadExecutionRecord {
                    execution_id: request.context.operation_id.clone(),
                    context: expired_request.context.clone(),
                    artifact: request.artifact.clone(),
                    request: expired_request,
                    in_progress: true,
                    claim_id: Some("expired-claim".to_owned()),
                    claim_expires_at_unix_ms: Some(expired_at),
                    result: None,
                },
            );
        }
        let result = service.execute(request).await;
        assert_eq!(result, Err(WorkloadError::OutcomeUnknown));
        assert!(event_log(&events).is_empty());
    }

    #[tokio::test]
    async fn reconciles_expired_claim_before_resuming_execution() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let repository = Arc::new(InMemoryExecutionRepository::default());
        let service = WorkloadExecutionService::new(
            FakeExecutor {
                events: Arc::clone(&events),
                fail_health: false,
                fail_rollback: false,
            },
            repository.clone(),
        );
        let request = request(RollbackPolicy::OnFailure);
        let expired_at = 1_i64;
        {
            let mut records = repository
                .records
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            records.insert(
                request.context.operation_id.clone(),
                WorkloadExecutionRecord {
                    execution_id: request.context.operation_id.clone(),
                    context: request.context.clone(),
                    artifact: request.artifact.clone(),
                    request: request.clone(),
                    in_progress: true,
                    claim_id: Some("expired-claim".to_owned()),
                    claim_expires_at_unix_ms: Some(expired_at),
                    result: None,
                },
            );
        }
        let result = service.recover_expired(request).await;
        assert_eq!(
            result.as_ref().map(|value| value.state),
            Ok(WorkloadExecutionState::Healthy)
        );
        assert_eq!(
            event_log(&events).as_slice(),
            &["reconcile", "install", "start", "health"]
        );
    }

    #[tokio::test]
    async fn rolls_back_when_health_fails() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let service = test_service(FakeExecutor {
            events: Arc::clone(&events),
            fail_health: true,
            fail_rollback: false,
        });
        let response = service.execute(request(RollbackPolicy::OnFailure)).await;
        assert_eq!(
            response.as_ref().map(|item| item.state),
            Ok(WorkloadExecutionState::RolledBack)
        );
        assert_eq!(
            response.as_ref().map(|item| item.steps.as_slice()),
            Ok(&[
                ExecutionStep::Installed,
                ExecutionStep::Started,
                ExecutionStep::RolledBack
            ][..])
        );
        assert_eq!(
            event_log(&events).as_slice(),
            &["install", "start", "health", "rollback"]
        );
    }

    #[tokio::test]
    async fn leaves_failed_workload_when_rollback_is_disabled() {
        let service = test_service(FakeExecutor {
            events: Arc::new(Mutex::new(Vec::new())),
            fail_health: true,
            fail_rollback: false,
        });
        assert_eq!(
            service
                .execute(request(RollbackPolicy::Never))
                .await
                .map(|item| item.state),
            Ok(WorkloadExecutionState::Failed)
        );
    }

    #[tokio::test]
    async fn rejects_an_expired_deadline_before_dispatch() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let service = test_service(FakeExecutor {
            events: Arc::clone(&events),
            fail_health: false,
            fail_rollback: false,
        });
        let mut request = request(RollbackPolicy::OnFailure);
        request.context.deadline_unix_ms = 1;
        assert_eq!(
            service.execute(request).await,
            Err(WorkloadError::Unavailable)
        );
        assert!(event_log(&events).is_empty());
    }

    #[test]
    fn builds_workload_request_from_compute_authorized_operation() {
        let operation = RuntimeOperationRequest {
            provider_type: "docker".to_owned(),
            node_id: "node-1".to_owned(),
            context: RuntimeOperationContext {
                tenant_id: "tenant-1".to_owned(),
                subject_id: "subject-1".to_owned(),
                project_id: Some("project-1".to_owned()),
                correlation_id: "trace-1".to_owned(),
                task_id: "task-1".to_owned(),
                operation_id: "operation-1".to_owned(),
                idempotency_key: "idempotency-1".to_owned(),
                fencing_generation: 8,
                deadline_unix_ms: 1_888_000_000_000,
            },
            instance_id: "instance-1".to_owned(),
            provider_instance_id: Some("provider-instance-1".to_owned()),
            operation: RuntimeOperation::Create(RuntimeInstanceSpec {
                image: "registry.invalid/app@sha256:immutable".to_owned(),
                command: Vec::new(),
                cpu_millis: 1000,
                memory_bytes: 64 * 1024 * 1024,
                disk_bytes: None,
                labels: BTreeMap::new(),
            }),
        };
        let request = GuestWorkloadRequest::from_compute_operation_for_workload(
            &operation,
            crate::WorkloadExecutionIdentity {
                operation_id: "deployment-operation-1".to_owned(),
                idempotency_key: "deployment-idempotency-1".to_owned(),
                correlation_id: "deployment-correlation-1".to_owned(),
                deadline_unix_ms: operation.context.deadline_unix_ms,
            },
            WorkloadArtifact {
                app_id: "app-1".to_owned(),
                platform_target_id: "target-1".to_owned(),
                deployment_id: "deployment-1".to_owned(),
                release_id: "release-1".to_owned(),
                package_id: "package-1".to_owned(),
                drive_node_id: "drive-node-1".to_owned(),
                drive_node_version_id: Some("drive-version-1".to_owned()),
                format: WorkloadArtifactFormat::OciImage,
                digest_sha256: "a".repeat(64),
                manifest_sha256: Some("b".repeat(64)),
            },
            "provider-instance-1".to_owned(),
            RollbackPolicy::OnFailure,
            None,
        );
        assert_eq!(
            request
                .as_ref()
                .map(|value| value.context.compute_task_id.as_str()),
            Ok("task-1")
        );
        assert_eq!(
            request
                .as_ref()
                .map(|value| value.context.fencing_generation),
            Ok(8)
        );
        assert_eq!(
            request
                .as_ref()
                .map(|value| value.context.compute_create_operation_id()),
            Ok("operation-1")
        );
        assert_eq!(
            request
                .as_ref()
                .map(|value| value.context.operation_id.as_str()),
            Ok("deployment-operation-1")
        );
        assert_eq!(
            request
                .as_ref()
                .map(|value| value.artifact.release_id.as_str()),
            Ok("release-1")
        );
    }

    #[tokio::test]
    async fn returns_an_error_when_requested_rollback_fails() {
        let service = test_service(FakeExecutor {
            events: Arc::new(Mutex::new(Vec::new())),
            fail_health: true,
            fail_rollback: true,
        });
        let result = service.execute(request(RollbackPolicy::OnFailure)).await;
        assert_eq!(
            result.as_ref().map(|item| item.state),
            Ok(WorkloadExecutionState::OutcomeUnknown)
        );
        assert_eq!(
            result.as_ref().map(|item| item.failure_phase),
            Ok(Some(WorkloadExecutionPhase::Rollback))
        );
        assert_eq!(
            result.as_ref().map(|item| item.failure),
            Ok(Some(WorkloadError::RollbackFailed))
        );
    }
}
