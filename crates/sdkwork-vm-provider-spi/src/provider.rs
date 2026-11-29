use async_trait::async_trait;

use crate::{
    CapabilityMatrix, CreateInstanceRequest, ProviderError, RuntimeInstance, RuntimeInstanceId,
    RuntimeRequestContext,
};

/// Executes runtime operations without owning Compute resource master records.
#[async_trait]
pub trait RuntimeProvider: Send + Sync {
    /// Returns the stable provider identifier.
    fn provider_type(&self) -> &'static str;

    /// Returns the current runtime capability declaration.
    fn capabilities(&self) -> &CapabilityMatrix;

    /// Creates a provider instance from a validated Compute request.
    ///
    /// # Errors
    ///
    /// Returns a sanitized validation or runtime provider error.
    async fn create(
        &self,
        context: &RuntimeRequestContext,
        request: &CreateInstanceRequest,
    ) -> Result<RuntimeInstanceId, ProviderError>;

    /// Inspects the current provider-observed state of an instance.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderError::NotFound`] or a sanitized provider failure.
    async fn inspect(
        &self,
        context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<RuntimeInstance, ProviderError>;

    /// Starts a stopped provider instance.
    ///
    /// # Errors
    ///
    /// Returns a sanitized provider failure when start cannot be applied.
    async fn start(
        &self,
        context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError>;

    /// Gracefully stops a running provider instance.
    ///
    /// # Errors
    ///
    /// Returns a sanitized provider failure when stop cannot be applied.
    async fn stop(
        &self,
        context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError>;

    /// Restarts a provider instance.
    ///
    /// # Errors
    ///
    /// Returns a sanitized provider failure when restart cannot be applied.
    async fn restart(
        &self,
        context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError>;

    /// Deletes an instance without deleting its attached data volumes.
    ///
    /// # Errors
    ///
    /// Returns a sanitized provider failure when deletion cannot be applied.
    async fn delete(
        &self,
        context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError>;
}
