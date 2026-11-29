use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::WorkloadError;

/// The immutable artifact format selected by Deployments.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkloadArtifactFormat {
    /// An OCI image pinned by manifest digest.
    OciImage,
    /// A static web directory archive pinned by content digest.
    TarGz,
    /// A materialized static web directory pinned by content digest.
    DistDirectory,
}

/// An immutable reference to a Deployments package and release.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkloadArtifact {
    /// Deployments application id. This is an external reference only.
    pub app_id: String,
    /// Deployments platform-target identity.
    pub platform_target_id: String,
    /// Deployments rollout identity. This remains an external owner reference.
    pub deployment_id: String,
    /// Deployments release id. This is an external reference only.
    pub release_id: String,
    /// Deployments package id. This is an external reference only.
    pub package_id: String,
    /// Drive-owned node identity used only by an authorized artifact resolver.
    pub drive_node_id: String,
    /// Immutable Drive node version published for this package, when available.
    /// Older Deployments rows may omit it and cannot be used for byte reads.
    #[serde(default)]
    pub drive_node_version_id: Option<String>,
    /// Package format validated by the Deployments contract.
    pub format: WorkloadArtifactFormat,
    /// Lowercase SHA-256 digest of package bytes or the OCI manifest.
    pub digest_sha256: String,
    /// Optional digest of a separate canonical manifest.
    pub manifest_sha256: Option<String>,
}

impl WorkloadArtifact {
    /// Validates external references and immutable digest fields.
    ///
    /// Returns a sanitized validation failure for malformed input.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` when a required identifier or digest is invalid.
    pub fn validate(&self) -> Result<(), WorkloadError> {
        if !valid_id(&self.app_id)
            || !valid_id(&self.platform_target_id)
            || !valid_id(&self.deployment_id)
            || !valid_id(&self.release_id)
            || !valid_id(&self.package_id)
            || !valid_id(&self.drive_node_id)
            || self
                .drive_node_version_id
                .as_deref()
                .is_some_and(|value| !valid_id(value))
            || !sha256(&self.digest_sha256)
            || self
                .manifest_sha256
                .as_deref()
                .is_some_and(|digest| !sha256(digest))
        {
            return Err(WorkloadError::InvalidRequest);
        }
        Ok(())
    }

    /// Returns a stable external reference for execution evidence.
    #[must_use]
    pub fn redacted_reference(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.app_id.as_bytes());
        hasher.update([0]);
        hasher.update(self.platform_target_id.as_bytes());
        hasher.update([0]);
        hasher.update(self.deployment_id.as_bytes());
        hasher.update([0]);
        hasher.update(self.release_id.as_bytes());
        hasher.update([0]);
        hasher.update(self.package_id.as_bytes());
        hasher.update([0]);
        hasher.update(self.drive_node_id.as_bytes());
        hasher.update([0]);
        if let Some(version_id) = &self.drive_node_version_id {
            hasher.update(version_id.as_bytes());
        }
        hasher.update([0]);
        hasher.update(self.digest_sha256.as_bytes());
        format!(
            "deployments-artifact:sha256:{}",
            hex::encode(hasher.finalize())
        )
    }
}

/// Compute authorization and correlation supplied to VM execution.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionContext {
    /// Tenant authorized to use the selected Compute instance.
    pub tenant_id: String,
    /// Authenticated subject authorized by Compute.
    pub subject_id: String,
    /// Optional authorized project scope.
    pub project_id: Option<String>,
    /// Compute-owned instance identity.
    pub compute_instance_id: String,
    /// Compute-owned node selected for runtime execution.
    pub compute_node_id: String,
    /// Runtime provider family selected by Compute for the node.
    pub provider_type: String,
    /// Compute-owned durable task identity.
    pub compute_task_id: String,
    /// Compute Create operation used to authorize the current instance target.
    /// Older stored requests omit this field and use `operation_id` for compatibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compute_create_operation_id: Option<String>,
    /// Workload execution identity supplied by the Deployments dispatch.
    pub operation_id: String,
    /// Workload idempotency key supplied by the Deployments dispatch.
    pub idempotency_key: String,
    /// Monotonically increasing Compute fencing generation.
    pub fencing_generation: i64,
    /// Trace correlation identity.
    pub correlation_id: String,
    /// Absolute deadline as Unix milliseconds.
    pub deadline_unix_ms: i64,
}

impl ExecutionContext {
    /// Validates caller and correlation fields without inferring identity.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` when required identity or deadline fields are invalid.
    pub fn validate(&self) -> Result<(), WorkloadError> {
        if !valid_id(&self.tenant_id)
            || !valid_id(&self.subject_id)
            || self
                .project_id
                .as_deref()
                .is_some_and(|value| !valid_id(value))
            || !valid_id(&self.compute_instance_id)
            || !valid_id(&self.compute_node_id)
            || !valid_id(&self.provider_type)
            || !valid_id(&self.compute_task_id)
            || self
                .compute_create_operation_id
                .as_deref()
                .is_some_and(|value| !valid_id(value))
            || !valid_id(&self.operation_id)
            || !valid_id(&self.idempotency_key)
            || self.fencing_generation < 0
            || !valid_id(&self.correlation_id)
            || self.deadline_unix_ms <= 0
        {
            return Err(WorkloadError::InvalidRequest);
        }
        Ok(())
    }

    /// Returns the Compute Create operation used for authoritative target authorization.
    #[must_use]
    pub fn compute_create_operation_id(&self) -> &str {
        self.compute_create_operation_id
            .as_deref()
            .unwrap_or(&self.operation_id)
    }
}

impl TryFrom<&sdkwork_compute_service::RuntimeOperationRequest> for ExecutionContext {
    type Error = WorkloadError;

    fn try_from(
        request: &sdkwork_compute_service::RuntimeOperationRequest,
    ) -> Result<Self, Self::Error> {
        let context = Self {
            tenant_id: request.context.tenant_id.clone(),
            subject_id: request.context.subject_id.clone(),
            project_id: request.context.project_id.clone(),
            compute_instance_id: request.instance_id.clone(),
            compute_node_id: request.node_id.clone(),
            provider_type: request.provider_type.clone(),
            compute_task_id: request.context.task_id.clone(),
            compute_create_operation_id: Some(request.context.operation_id.clone()),
            operation_id: request.context.operation_id.clone(),
            idempotency_key: request.context.idempotency_key.clone(),
            fencing_generation: request.context.fencing_generation,
            correlation_id: request.context.correlation_id.clone(),
            deadline_unix_ms: request.context.deadline_unix_ms,
        };
        context.validate()?;
        Ok(context)
    }
}

/// Dispatch-owned identity for one independently retryable Guest workload operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkloadExecutionIdentity {
    /// Stable operation identity for one workload release attempt.
    pub operation_id: String,
    /// Idempotency identity supplied by Deployments for that attempt.
    pub idempotency_key: String,
    /// Correlation identity supplied by the dispatching control plane.
    pub correlation_id: String,
    /// Absolute execution deadline in Unix milliseconds.
    pub deadline_unix_ms: i64,
}

/// Whether a failed execution should attempt guest cleanup.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RollbackPolicy {
    /// Leave the installed workload for operator reconciliation.
    Never,
    /// Roll back after install, start, or health failure.
    OnFailure,
}

/// An authorized workload execution request.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuestWorkloadRequest {
    /// Compute and tenant authorization context.
    pub context: ExecutionContext,
    /// Deployments release/package reference.
    pub artifact: WorkloadArtifact,
    /// Short-lived delegated read authorization supplied only to Guest
    /// execution. It is accepted on input but omitted from every serialized
    /// request, including durable repository JSON and structured log payloads.
    #[serde(skip_serializing, default)]
    pub artifact_delegation: Option<crate::ArtifactReadDelegation>,
    /// Provider-owned instance identity assigned by Compute's runtime adapter.
    pub provider_instance_id: String,
    /// Execution behavior selected by the release profile.
    pub rollback_policy: RollbackPolicy,
}

impl GuestWorkloadRequest {
    /// Validates all fields before guest operations are dispatched.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` when any context, association or digest is invalid.
    pub fn validate(&self) -> Result<(), WorkloadError> {
        self.context.validate()?;
        self.artifact.validate()?;
        if let Some(delegation) = &self.artifact_delegation {
            delegation.validate_for_structure_and_identity(&self.context, &self.artifact)?;
        }
        if !valid_id(&self.provider_instance_id) {
            return Err(WorkloadError::InvalidRequest);
        }
        Ok(())
    }

    /// Returns the finite maximum lease duration the repository may grant for
    /// this execution before requiring expiry recovery and provider reconcile.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` when the Compute deadline is invalid or implausibly far ahead.
    pub fn claim_lease_deadline_unix_ms(&self) -> Result<i64, WorkloadError> {
        self.validate()?;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| WorkloadError::InvalidRequest)?
            .as_millis();
        let deadline_ms = u128::try_from(self.context.deadline_unix_ms)
            .map_err(|_| WorkloadError::InvalidRequest)?;
        if deadline_ms <= now_ms {
            return Err(WorkloadError::Unavailable);
        }
        let maximum_lease_ms = 30_000_u128;
        let lease_expiry_ms = now_ms
            .checked_add(maximum_lease_ms)
            .ok_or(WorkloadError::InvalidRequest)?
            .min(deadline_ms);
        i64::try_from(lease_expiry_ms).map_err(|_| WorkloadError::InvalidRequest)
    }

    /// Validates a retry against the identities bound to its original Compute
    /// operation, allowing the current monotonic fencing generation to advance.
    ///
    /// # Errors
    ///
    /// Returns Conflict when a retry changes tenant, subject, project, Compute
    /// instance, node, task, operation, idempotency key, provider instance, or
    /// immutable Deployments artifact identity.
    pub fn validate_retry_against(&self, original: &Self) -> Result<(), WorkloadError> {
        self.validate()?;
        original.validate()?;
        if self.context.tenant_id != original.context.tenant_id
            || self.context.subject_id != original.context.subject_id
            || self.context.project_id != original.context.project_id
            || self.context.compute_instance_id != original.context.compute_instance_id
            || self.context.compute_node_id != original.context.compute_node_id
            || self.context.provider_type != original.context.provider_type
            || self.context.compute_task_id != original.context.compute_task_id
            || self.context.operation_id != original.context.operation_id
            || self.context.compute_create_operation_id()
                != original.context.compute_create_operation_id()
            || self.context.idempotency_key != original.context.idempotency_key
            || self.provider_instance_id != original.provider_instance_id
            || self.artifact != original.artifact
            || self.context.fencing_generation < original.context.fencing_generation
        {
            return Err(WorkloadError::Conflict);
        }
        Ok(())
    }

    /// Creates an execution request from an authorized Compute operation and a
    /// validated Deployments artifact reference.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` if either upstream context or package identity is invalid.
    pub fn from_compute_operation(
        operation: &sdkwork_compute_service::RuntimeOperationRequest,
        artifact: WorkloadArtifact,
        provider_instance_id: String,
        rollback_policy: RollbackPolicy,
    ) -> Result<Self, WorkloadError> {
        Self::from_compute_operation_with_delegation(
            operation,
            artifact,
            provider_instance_id,
            rollback_policy,
            None,
        )
    }

    /// Creates an execution request with transient artifact-read authorization.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` if the Compute context or package identity is
    /// invalid, or `ArtifactUnavailable` when the delegation does not bind to
    /// the operation and immutable package.
    pub fn from_compute_operation_with_delegation(
        operation: &sdkwork_compute_service::RuntimeOperationRequest,
        artifact: WorkloadArtifact,
        provider_instance_id: String,
        rollback_policy: RollbackPolicy,
        artifact_delegation: Option<crate::ArtifactReadDelegation>,
    ) -> Result<Self, WorkloadError> {
        let context = ExecutionContext::try_from(operation)?;
        Self::from_compute_operation_for_workload(
            operation,
            WorkloadExecutionIdentity {
                operation_id: context.operation_id,
                idempotency_key: context.idempotency_key,
                correlation_id: context.correlation_id,
                deadline_unix_ms: context.deadline_unix_ms,
            },
            artifact,
            provider_instance_id,
            rollback_policy,
            artifact_delegation,
        )
    }

    /// Creates a workload execution distinct from the Compute Create operation.
    ///
    /// Deployments supplies a unique operation and idempotency identity for each
    /// release attempt. The request retains the original Compute Create
    /// operation separately for current-instance authorization.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` for an invalid workload identity or package, or
    /// `ArtifactUnavailable` when delegation does not bind to the workload.
    pub fn from_compute_operation_for_workload(
        operation: &sdkwork_compute_service::RuntimeOperationRequest,
        workload_identity: WorkloadExecutionIdentity,
        artifact: WorkloadArtifact,
        provider_instance_id: String,
        rollback_policy: RollbackPolicy,
        artifact_delegation: Option<crate::ArtifactReadDelegation>,
    ) -> Result<Self, WorkloadError> {
        if !valid_id(&workload_identity.operation_id)
            || !valid_id(&workload_identity.idempotency_key)
            || !valid_id(&workload_identity.correlation_id)
            || workload_identity.deadline_unix_ms <= 0
        {
            return Err(WorkloadError::InvalidRequest);
        }
        let mut context = ExecutionContext::try_from(operation)?;
        context.operation_id = workload_identity.operation_id;
        context.idempotency_key = workload_identity.idempotency_key;
        context.correlation_id = workload_identity.correlation_id;
        context.deadline_unix_ms = workload_identity.deadline_unix_ms;
        let request = Self {
            context,
            artifact,
            artifact_delegation,
            provider_instance_id,
            rollback_policy,
        };
        request.validate()?;
        Ok(request)
    }
}

/// Opaque guest workload handle returned after installation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WorkloadHandle(String);

impl WorkloadHandle {
    /// Creates a bounded provider-owned handle.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` when the handle is empty, oversized or contains
    /// control bytes.
    pub fn new(value: impl Into<String>) -> Result<Self, WorkloadError> {
        let value = value.into();
        if !valid_id(&value) {
            return Err(WorkloadError::InvalidRequest);
        }
        Ok(Self(value))
    }

    /// Returns the opaque handle.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One correlated execution step.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionStep {
    /// Artifact was resolved and installed in the guest.
    Installed,
    /// Workload process was started.
    Started,
    /// Guest health check passed.
    Healthy,
    /// Installed workload was removed during rollback.
    RolledBack,
}

/// The phase associated with a failed or uncertain execution result.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkloadExecutionPhase {
    /// Package resolution or installation was in progress.
    Install,
    /// Workload process start was in progress.
    Start,
    /// Guest health check was in progress.
    Health,
    /// Guest rollback was in progress.
    Rollback,
    /// Execution evidence was being committed to the VM repository.
    Commit,
}

/// Terminal or recoverable state returned to upstream orchestration.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkloadExecutionState {
    /// All requested steps completed and health passed.
    Healthy,
    /// A step failed and no rollback was requested.
    Failed,
    /// A failure was handled by guest rollback.
    RolledBack,
    /// Provider state may have changed and must be reconciled.
    OutcomeUnknown,
}

/// Execution result containing VM-owned evidence and external owner references.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkloadExecutionResult {
    /// Compute instance and task context used for execution.
    pub context: ExecutionContext,
    /// Deployments artifact reference used for execution.
    pub artifact: WorkloadArtifact,
    /// Stable execution identity reused when the Compute task retries.
    pub execution_id: String,
    /// Provider-owned handle when installation reached the guest.
    pub handle: Option<WorkloadHandle>,
    /// Completed steps suitable for reporting to the upstream orchestrator.
    pub steps: Vec<ExecutionStep>,
    /// Final VM execution state.
    pub state: WorkloadExecutionState,
    /// Phase that failed or has an uncertain result.
    pub failure_phase: Option<WorkloadExecutionPhase>,
    /// Sanitized machine-readable failure code.
    pub failure: Option<WorkloadError>,
}

/// VM-local execution evidence keyed by a Compute operation identity.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkloadExecutionRecord {
    /// Stable execution identity.
    pub execution_id: String,
    /// Compute authorization and target identity bound to this operation.
    pub context: ExecutionContext,
    /// Deployments artifact identity bound to this operation.
    pub artifact: WorkloadArtifact,
    /// Immutable request bound to the original operation identity.
    pub request: GuestWorkloadRequest,
    /// Whether a worker currently owns execution.
    pub in_progress: bool,
    /// Repository claim identity currently allowed to finalize this record.
    pub claim_id: Option<String>,
    /// Lease expiry after which an abandoned worker may be recovered.
    pub claim_expires_at_unix_ms: Option<i64>,
    /// Result when execution reached an observable terminal state.
    pub result: Option<WorkloadExecutionResult>,
}

impl WorkloadExecutionRecord {
    /// Validates that the record and optional result share the same identities.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` when persisted evidence is inconsistent.
    pub fn validate(&self) -> Result<(), WorkloadError> {
        self.request.validate()?;
        if self.in_progress != self.claim_id.is_some()
            || self.in_progress != self.claim_expires_at_unix_ms.is_some()
            || self
                .claim_expires_at_unix_ms
                .is_some_and(|expiry| expiry <= 0)
        {
            return Err(WorkloadError::InvalidRequest);
        }
        if !valid_id(&self.execution_id)
            || self.execution_id != self.request.context.operation_id
            || self.context != self.request.context
            || self.artifact != self.request.artifact
            || self.result.as_ref().is_some_and(|result| {
                result.execution_id != self.execution_id
                    || result.context != self.context
                    || result.artifact != self.artifact
            })
        {
            return Err(WorkloadError::InvalidRequest);
        }
        Ok(())
    }
}

/// Fencing token returned when a repository atomically claims an operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExecutionClaimToken {
    /// Repository-generated opaque claim identity.
    pub claim_id: String,
    /// Compute generation bound to this claim.
    pub fencing_generation: i64,
}

/// Whether an execution request was claimed, active, or found during reconciliation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExecutionClaim {
    /// The caller atomically owns this operation and may execute it.
    Claimed(ExecutionClaimToken),
    /// The same operation and immutable identities have a prior record.
    Existing(WorkloadExecutionRecord),
    /// A worker still holds a valid repository lease.
    InProgress,
    /// The prior lease expired. Provider reconciliation is required before retry.
    Expired(WorkloadExecutionRecord),
}

/// Provider state observed while recovering an expired execution claim.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkloadReconciliationOutcome {
    /// The provider confirmed that no workload mutation remains. A new claim
    /// may safely retry installation.
    SafeToRetry,
    /// The provider still has a workload associated with the operation. The
    /// caller must retain the outcome for an operator or provider-specific
    /// reconciliation flow.
    WorkloadPresent,
    /// The provider could not establish whether a mutation remains.
    Unknown,
}

fn valid_id(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 256
        && !value.bytes().any(|byte| byte.is_ascii_control())
}

fn sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
