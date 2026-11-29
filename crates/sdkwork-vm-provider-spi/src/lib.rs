//! Runtime-neutral provider contracts for SDKWORK VM.

mod capability;
mod error;
mod model;
mod provider;

pub use capability::{Capability, CapabilityDescriptor, CapabilityLevel, CapabilityMatrix};
pub use error::ProviderError;
pub use model::{
    CreateInstanceRequest, RuntimeInstance, RuntimeInstanceId, RuntimeInstanceState,
    RuntimeRequestContext,
};
pub use provider::RuntimeProvider;
