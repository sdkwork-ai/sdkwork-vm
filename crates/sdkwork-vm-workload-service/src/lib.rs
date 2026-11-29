//! VM-owned execution of an immutable Deployments release inside a Compute instance.

mod artifact;
mod error;
mod model;
mod service;

pub use artifact::{AuthorizedArtifactResolver, ResolvedArtifact, resolve_and_verify};
pub use error::WorkloadError;
pub use model::{
    ExecutionClaim, ExecutionClaimToken, ExecutionContext, ExecutionStep, GuestWorkloadRequest,
    RollbackPolicy, WorkloadArtifact, WorkloadArtifactFormat, WorkloadExecutionPhase,
    WorkloadExecutionRecord, WorkloadExecutionResult, WorkloadExecutionState, WorkloadHandle,
    WorkloadReconciliationOutcome,
};
pub use service::{GuestWorkloadExecutor, WorkloadExecutionRepository, WorkloadExecutionService};
