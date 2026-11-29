//! Typed application-deployment intent mapping for SDKWORK VM.

mod deployment_intent;

pub use deployment_intent::{
    ArtifactReference, DeploymentIdentity, NotSupported, RuntimeDeploymentIntent,
    WorkloadRequestError, map_deployment_intent,
};
