use std::{collections::BTreeMap, sync::Arc};

use async_trait::async_trait;
use bollard::{
    Docker,
    errors::Error as DockerError,
    models::{ContainerStateStatusEnum, HealthStatusEnum},
    query_parameters::InspectContainerOptionsBuilder,
};
use sdkwork_vm_workload_service::{
    ExecutionContext, GuestWorkloadExecutor, GuestWorkloadRequest, WorkloadArtifactFormat,
    WorkloadError, WorkloadExecutionRecord, WorkloadHandle, WorkloadReconciliationOutcome,
};

use crate::docker_provider::map_docker_error;

/// An immutable OCI artifact resolved by an authorized Deployments source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedOciArtifact {
    /// Fully qualified image reference pinned by the manifest digest.
    pub image_ref: String,
    /// Lowercase SHA-256 digest returned by the authoritative source.
    pub digest_sha256: String,
}

/// Resolves a Deployments artifact without granting the provider access to
/// untrusted URLs or credentials.
#[async_trait]
pub trait OciArtifactResolver: Send + Sync {
    /// Resolves and authorizes one immutable Deployments artifact.
    async fn resolve(
        &self,
        context: &ExecutionContext,
        artifact: &sdkwork_vm_workload_service::WorkloadArtifact,
    ) -> Result<ResolvedOciArtifact, WorkloadError>;
}

/// Executes the immutable-image workload mode on a Docker Engine.
///
/// Compute creates the Docker container as the authoritative instance. The
/// executor verifies that the selected container is owned by the Compute
/// context and already references the authorized OCI digest. It then starts
/// the container and requires a Docker healthcheck to report `healthy`.
/// Installation does not pull arbitrary image references or replace a
/// Compute-owned container. Rollback is therefore an ownership-preserving
/// reconciliation no-op rather than a container deletion.
pub struct DockerGuestWorkloadExecutor<R> {
    client: Docker,
    resolver: Arc<R>,
}

impl<R> DockerGuestWorkloadExecutor<R>
where
    R: OciArtifactResolver + 'static,
{
    /// Connects to the local Docker Engine.
    ///
    /// # Errors
    ///
    /// Returns `Unavailable` when the Docker endpoint cannot be initialized.
    pub fn connect_local(resolver: Arc<R>) -> Result<Self, WorkloadError> {
        let client = Docker::connect_with_local_defaults()
            .map_err(|error| map_provider_error_to_workload(&error))?;
        Ok(Self { client, resolver })
    }

    /// Constructs an executor from an approved Docker client.
    #[must_use]
    pub fn from_client(client: Docker, resolver: Arc<R>) -> Self {
        Self { client, resolver }
    }

    async fn inspect_owned(
        &self,
        context: &ExecutionContext,
        provider_instance_id: &str,
    ) -> Result<ContainerInspection, WorkloadError> {
        if !valid_id(provider_instance_id) {
            return Err(WorkloadError::InvalidRequest);
        }
        let container = self
            .client
            .inspect_container(
                provider_instance_id,
                Some(InspectContainerOptionsBuilder::new().build()),
            )
            .await
            .map_err(|error| map_provider_error_to_workload(&error))?;
        let config = container.config.ok_or(WorkloadError::Unavailable)?;
        let labels = config.labels.unwrap_or_default().into_iter().collect();
        verify_owner(&labels, context)?;
        let image = config.image.ok_or(WorkloadError::Unavailable)?;
        let state = container.state.ok_or(WorkloadError::Unavailable)?;
        Ok(ContainerInspection {
            image,
            state: state.status,
            health: state.health.and_then(|health| health.status),
        })
    }
}

#[async_trait]
impl<R> GuestWorkloadExecutor for DockerGuestWorkloadExecutor<R>
where
    R: OciArtifactResolver + 'static,
{
    async fn install(
        &self,
        context: &ExecutionContext,
        request: &GuestWorkloadRequest,
    ) -> Result<WorkloadHandle, WorkloadError> {
        request.validate()?;
        if request.context != *context
            || context.provider_type != "docker"
            || request.artifact.format != WorkloadArtifactFormat::OciImage
        {
            return Err(WorkloadError::Unsupported);
        }
        let resolved = self.resolver.resolve(context, &request.artifact).await?;
        verify_resolved_artifact(request, &resolved)?;
        let inspection = self
            .inspect_owned(context, &request.provider_instance_id)
            .await?;
        if image_digest(&inspection.image).as_deref()
            != Some(request.artifact.digest_sha256.as_str())
        {
            return Err(WorkloadError::ArtifactIntegrityFailure);
        }
        WorkloadHandle::new(format!("docker-instance:{}", request.provider_instance_id))
    }

    async fn start(
        &self,
        context: &ExecutionContext,
        handle: &WorkloadHandle,
    ) -> Result<(), WorkloadError> {
        let instance_id = handle_instance_id(handle)?;
        let inspection = self.inspect_owned(context, instance_id).await?;
        if matches!(inspection.state, Some(ContainerStateStatusEnum::RUNNING)) {
            return Ok(());
        }
        self.client
            .start_container(
                instance_id,
                Some(bollard::query_parameters::StartContainerOptionsBuilder::new().build()),
            )
            .await
            .map_err(|error| map_provider_error_to_workload(&error))
    }

    async fn health(
        &self,
        context: &ExecutionContext,
        handle: &WorkloadHandle,
    ) -> Result<(), WorkloadError> {
        let instance_id = handle_instance_id(handle)?;
        let inspection = self.inspect_owned(context, instance_id).await?;
        if !matches!(inspection.state, Some(ContainerStateStatusEnum::RUNNING)) {
            return Err(WorkloadError::Unhealthy);
        }
        if !matches!(inspection.health, Some(HealthStatusEnum::HEALTHY)) {
            return Err(WorkloadError::Unhealthy);
        }
        Ok(())
    }

    async fn rollback(
        &self,
        context: &ExecutionContext,
        handle: &WorkloadHandle,
    ) -> Result<(), WorkloadError> {
        let instance_id = handle_instance_id(handle)?;
        self.inspect_owned(context, instance_id).await?;
        Ok(())
    }

    async fn reconcile(
        &self,
        context: &ExecutionContext,
        request: &GuestWorkloadRequest,
        expired_record: &WorkloadExecutionRecord,
    ) -> Result<WorkloadReconciliationOutcome, WorkloadError> {
        request.validate()?;
        if request.context != *context
            || context.provider_type != "docker"
            || request.artifact.format != WorkloadArtifactFormat::OciImage
        {
            return Ok(WorkloadReconciliationOutcome::Unknown);
        }
        if request
            .validate_retry_against(&expired_record.request)
            .is_err()
        {
            return Ok(WorkloadReconciliationOutcome::Unknown);
        }

        let container = match self
            .client
            .inspect_container(
                &request.provider_instance_id,
                Some(InspectContainerOptionsBuilder::new().build()),
            )
            .await
        {
            Ok(container) => container,
            Err(DockerError::DockerResponseServerError {
                status_code: 404, ..
            }) => return Ok(WorkloadReconciliationOutcome::SafeToRetry),
            Err(_) => return Ok(WorkloadReconciliationOutcome::Unknown),
        };

        let Some(config) = container.config else {
            return Ok(WorkloadReconciliationOutcome::Unknown);
        };
        let labels = config.labels.unwrap_or_default().into_iter().collect();
        if verify_owner(&labels, context).is_err() {
            return Ok(WorkloadReconciliationOutcome::Unknown);
        }
        if config.image.as_deref().and_then(image_digest).as_deref()
            != Some(request.artifact.digest_sha256.as_str())
        {
            return Err(WorkloadError::ArtifactIntegrityFailure);
        }
        Ok(WorkloadReconciliationOutcome::WorkloadPresent)
    }
}

#[derive(Debug)]
struct ContainerInspection {
    image: String,
    state: Option<ContainerStateStatusEnum>,
    health: Option<HealthStatusEnum>,
}

fn verify_resolved_artifact(
    request: &GuestWorkloadRequest,
    resolved: &ResolvedOciArtifact,
) -> Result<(), WorkloadError> {
    if resolved.digest_sha256 != request.artifact.digest_sha256
        || image_digest(&resolved.image_ref).as_deref()
            != Some(request.artifact.digest_sha256.as_str())
    {
        return Err(WorkloadError::ArtifactIntegrityFailure);
    }
    Ok(())
}

fn verify_owner(
    labels: &BTreeMap<String, String>,
    context: &ExecutionContext,
) -> Result<(), WorkloadError> {
    if labels.get("sdkwork.compute.tenant-id") != Some(&context.tenant_id)
        || labels.get("sdkwork.compute.instance-id") != Some(&context.compute_instance_id)
        || labels.get("sdkwork.compute.node-id") != Some(&context.compute_node_id)
    {
        return Err(WorkloadError::Rejected);
    }
    Ok(())
}

fn handle_instance_id(handle: &WorkloadHandle) -> Result<&str, WorkloadError> {
    handle
        .as_str()
        .strip_prefix("docker-instance/")
        .or_else(|| handle.as_str().strip_prefix("docker-instance:"))
        .filter(|value| valid_id(value))
        .ok_or(WorkloadError::InvalidRequest)
}

fn image_digest(image: &str) -> Option<String> {
    let (_, digest) = image.rsplit_once("@sha256:")?;
    (digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| digest.to_ascii_lowercase())
}

fn valid_id(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 256
        && !value.bytes().any(|byte| byte.is_ascii_control())
}

fn map_provider_error_to_workload(error: &DockerError) -> WorkloadError {
    match map_docker_error(error) {
        sdkwork_vm_provider_spi::ProviderError::Conflict
        | sdkwork_vm_provider_spi::ProviderError::Rejected => WorkloadError::Rejected,
        _ => WorkloadError::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::{handle_instance_id, image_digest};
    use sdkwork_vm_workload_service::WorkloadHandle;

    #[test]
    fn extracts_only_explicit_docker_handles() {
        assert_eq!(
            WorkloadHandle::new("docker-instance:abc")
                .and_then(|handle| handle_instance_id(&handle).map(str::to_owned)),
            Ok("abc".to_owned())
        );
        assert!(
            WorkloadHandle::new("container:abc")
                .and_then(|handle| handle_instance_id(&handle).map(str::to_owned))
                .is_err()
        );
    }

    #[test]
    fn accepts_only_sha256_image_digests() {
        assert_eq!(image_digest("registry/app@sha256:ABCDEF"), None);
        assert_eq!(
            image_digest(&format!("registry/app@sha256:{}", "a".repeat(64))),
            Some("a".repeat(64))
        );
    }
}
