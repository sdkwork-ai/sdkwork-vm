use thiserror::Error;

/// Sanitized failures returned by guest workload execution.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkloadError {
    /// The request did not satisfy the immutable package and identity contract.
    #[error("guest workload request is invalid")]
    InvalidRequest,
    /// The selected provider or guest does not implement the requested step.
    #[error("guest workload operation is unsupported")]
    Unsupported,
    /// The guest could not be reached before the execution deadline.
    #[error("guest workload guest is unavailable")]
    Unavailable,
    /// The package could not be read or its digest did not match.
    #[error("guest workload artifact is unavailable")]
    ArtifactUnavailable,
    /// Retrieved bytes do not match the Deployments digest evidence.
    #[error("guest workload artifact integrity check failed")]
    ArtifactIntegrityFailure,
    /// The guest rejected installation or startup.
    #[error("guest workload operation was rejected")]
    Rejected,
    /// The workload health probe did not become ready.
    #[error("guest workload did not become healthy")]
    Unhealthy,
    /// The provider may have applied a step and requires reconciliation.
    #[error("guest workload operation outcome is unknown")]
    OutcomeUnknown,
    /// A rollback was requested but did not complete.
    #[error("guest workload rollback failed")]
    RollbackFailed,
    /// A retry refers to an operation whose prior execution has different identity.
    #[error("guest workload operation identity conflicts with prior execution")]
    Conflict,
    /// Another worker currently owns this execution operation.
    #[error("guest workload operation is already in progress")]
    InProgress,
    /// The execution repository rejected a stale fencing claim.
    #[error("guest workload execution claim is stale")]
    StaleClaim,
    /// The VM evidence repository could not complete a database operation.
    #[error("guest workload evidence repository is unavailable")]
    RepositoryUnavailable,
}
