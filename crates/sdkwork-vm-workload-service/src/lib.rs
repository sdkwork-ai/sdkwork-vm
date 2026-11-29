//! VM-owned execution of an immutable Deployments release inside a Compute instance.

mod artifact;
mod error;
mod model;
mod service;

pub use artifact::{
    ArtifactDelegationPolicy, ArtifactReadDelegation, ArtifactReadDelegationVerifier,
    AuthorizedArtifactResolver, DelegatedArtifactResolver, ResolvedArtifact,
    WorkloadArtifactAccess, resolve_and_verify, resolve_delegated_and_verify,
    verify_artifact_read_delegation,
};
pub use error::WorkloadError;
pub use model::{
    ExecutionClaim, ExecutionClaimToken, ExecutionContext, ExecutionStep, GuestWorkloadRequest,
    RollbackPolicy, WorkloadArtifact, WorkloadArtifactFormat, WorkloadExecutionIdentity,
    WorkloadExecutionPhase, WorkloadExecutionRecord, WorkloadExecutionResult,
    WorkloadExecutionState, WorkloadHandle, WorkloadReconciliationOutcome,
};
pub use service::{GuestWorkloadExecutor, WorkloadExecutionRepository, WorkloadExecutionService};
