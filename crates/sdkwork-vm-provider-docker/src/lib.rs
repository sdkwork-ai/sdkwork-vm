//! Docker Engine adapter for the SDKWORK VM runtime provider contract.

mod capabilities;
mod docker_provider;
mod workload_executor;

pub use docker_provider::DockerProvider;
pub use workload_executor::{
    DockerGuestWorkloadExecutor, OciArtifactResolver, ResolvedOciArtifact,
};
