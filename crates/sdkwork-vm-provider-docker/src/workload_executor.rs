use std::{collections::BTreeMap, sync::Arc};

use async_trait::async_trait;
use bollard::{
    Docker,
    errors::Error as DockerError,
    models::{ContainerStateStatusEnum, HealthStatusEnum},
    query_parameters::InspectContainerOptionsBuilder,
};
use sdkwork_vm_workload_service::{
    ArtifactDelegationPolicy, ArtifactReadDelegation, ArtifactReadDelegationVerifier,
    DelegatedArtifactResolver, ExecutionContext, GuestWorkloadExecutor, GuestWorkloadRequest,
    WorkloadArtifact, WorkloadArtifactAccess, WorkloadArtifactFormat, WorkloadError,
    WorkloadExecutionRecord, WorkloadHandle, WorkloadReconciliationOutcome,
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
        artifact: &WorkloadArtifact,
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
pub struct DockerGuestWorkloadExecutor {
    client: Docker,
    artifacts: DockerArtifactAccess,
}

enum DockerArtifactAccess {
    Legacy(Arc<dyn OciArtifactResolver>),
    Delegated(WorkloadArtifactAccess),
}

impl DockerArtifactAccess {
    async fn resolve(
        &self,
        context: &ExecutionContext,
        artifact: &WorkloadArtifact,
        delegation: Option<&ArtifactReadDelegation>,
    ) -> Result<ResolvedOciArtifact, WorkloadError> {
        match self {
            Self::Legacy(resolver) if delegation.is_none() => {
                resolver.resolve(context, artifact).await
            }
            Self::Legacy(_) => Err(WorkloadError::ArtifactUnavailable),
            Self::Delegated(artifacts) => {
                let delegation = delegation.ok_or(WorkloadError::ArtifactUnavailable)?;
                artifacts
                    .resolve(context, artifact, Some(delegation))
                    .await?;
                let image_ref = delegation
                    .runtime_reference
                    .clone()
                    .ok_or(WorkloadError::ArtifactUnavailable)?;
                Ok(ResolvedOciArtifact {
                    image_ref,
                    digest_sha256: artifact.digest_sha256.clone(),
                })
            }
        }
    }
}

impl DockerGuestWorkloadExecutor {
    /// Connects to the local Docker Engine with delegated artifact access.
    ///
    /// # Errors
    ///
    /// Returns `Unavailable` when the Docker endpoint cannot be initialized.
    pub fn connect_local(
        verifier: Arc<dyn ArtifactReadDelegationVerifier>,
        resolver: Arc<dyn DelegatedArtifactResolver>,
        policy: ArtifactDelegationPolicy,
    ) -> Result<Self, WorkloadError> {
        let client = Docker::connect_with_local_defaults()
            .map_err(|error| map_provider_error_to_workload(&error))?;
        Ok(Self {
            client,
            artifacts: DockerArtifactAccess::Delegated(WorkloadArtifactAccess::delegated(
                verifier, resolver, policy,
            )),
        })
    }

    /// Constructs a delegated executor from an approved Docker client.
    #[must_use]
    pub fn from_client(
        client: Docker,
        verifier: Arc<dyn ArtifactReadDelegationVerifier>,
        resolver: Arc<dyn DelegatedArtifactResolver>,
        policy: ArtifactDelegationPolicy,
    ) -> Self {
        Self {
            client,
            artifacts: DockerArtifactAccess::Delegated(WorkloadArtifactAccess::delegated(
                verifier, resolver, policy,
            )),
        }
    }

    /// Connects through the pre-delegation OCI resolver for an explicitly
    /// selected legacy profile.
    ///
    /// Production profiles must use [`Self::connect_local`].
    ///
    /// # Errors
    ///
    /// Returns `Unavailable` when the Docker endpoint cannot be initialized.
    pub fn connect_local_legacy<R: OciArtifactResolver + 'static>(
        resolver: Arc<R>,
    ) -> Result<Self, WorkloadError> {
        let client = Docker::connect_with_local_defaults()
            .map_err(|error| map_provider_error_to_workload(&error))?;
        let resolver: Arc<dyn OciArtifactResolver> = resolver;
        Ok(Self {
            client,
            artifacts: DockerArtifactAccess::Legacy(resolver),
        })
    }

    /// Constructs a pre-delegation OCI executor for an explicitly selected
    /// legacy profile.
    #[must_use]
    pub fn from_client_legacy<R: OciArtifactResolver + 'static>(
        client: Docker,
        resolver: Arc<R>,
    ) -> Self {
        let resolver: Arc<dyn OciArtifactResolver> = resolver;
        Self {
            client,
            artifacts: DockerArtifactAccess::Legacy(resolver),
        }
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
impl GuestWorkloadExecutor for DockerGuestWorkloadExecutor {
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
        let resolved = self
            .artifacts
            .resolve(
                context,
                &request.artifact,
                request.artifact_delegation.as_ref(),
            )
            .await?;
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
    use std::sync::{Arc, Mutex};

    use super::{
        DockerArtifactAccess, OciArtifactResolver, ResolvedOciArtifact, handle_instance_id,
        image_digest,
    };
    use async_trait::async_trait;
    use sdkwork_vm_workload_service::{
        ArtifactReadDelegation, ArtifactReadDelegationVerifier, DelegatedArtifactResolver,
        ExecutionContext, ResolvedArtifact, WorkloadArtifact, WorkloadArtifactFormat,
        WorkloadError, WorkloadHandle,
    };

    fn context() -> ExecutionContext {
        ExecutionContext {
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
            fencing_generation: 1,
            correlation_id: "trace-1".to_owned(),
            deadline_unix_ms: 1_900_000_000_000,
        }
    }

    fn artifact() -> WorkloadArtifact {
        WorkloadArtifact {
            app_id: "app-1".to_owned(),
            platform_target_id: "target-1".to_owned(),
            deployment_id: "deployment-1".to_owned(),
            release_id: "release-1".to_owned(),
            package_id: "package-1".to_owned(),
            drive_node_id: "drive-node-1".to_owned(),
            drive_node_version_id: Some("drive-version-1".to_owned()),
            format: WorkloadArtifactFormat::OciImage,
            digest_sha256: "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881"
                .to_owned(),
            manifest_sha256: None,
        }
    }

    fn delegation(
        context: &ExecutionContext,
        artifact: &WorkloadArtifact,
    ) -> ArtifactReadDelegation {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| {
                i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
            });
        ArtifactReadDelegation {
            issuer: "deployments-issuer".to_owned(),
            tenant_id: context.tenant_id.clone(),
            subject_id: context.subject_id.clone(),
            project_id: context.project_id.clone(),
            app_id: artifact.app_id.clone(),
            platform_target_id: artifact.platform_target_id.clone(),
            deployment_id: artifact.deployment_id.clone(),
            release_id: artifact.release_id.clone(),
            package_id: artifact.package_id.clone(),
            drive_node_id: artifact.drive_node_id.clone(),
            drive_node_version_id: artifact.drive_node_version_id.clone().unwrap_or_default(),
            format: artifact.format,
            runtime_reference: Some(format!(
                "registry.invalid/app@sha256:{}",
                artifact.digest_sha256
            )),
            digest_sha256: artifact.digest_sha256.clone(),
            manifest_sha256: None,
            operation_id: context.operation_id.clone(),
            audience: "sdkwork-vm-workload".to_owned(),
            issued_at_unix_ms: now_ms.saturating_sub(1_000),
            expires_at_unix_ms: now_ms.saturating_add(30_000),
            replay_id: "replay-1".to_owned(),
            content_length_bytes: 1,
            signed_token: "signed-token".to_owned(),
        }
    }

    struct FakeVerifier(Arc<Mutex<Vec<&'static str>>>);

    #[async_trait]
    impl ArtifactReadDelegationVerifier for FakeVerifier {
        async fn verify_and_reserve(
            &self,
            _context: &ExecutionContext,
            _artifact: &WorkloadArtifact,
            delegation: &ArtifactReadDelegation,
        ) -> Result<(), WorkloadError> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push("verify");
            if delegation.signed_token == "signed-token" {
                Ok(())
            } else {
                Err(WorkloadError::ArtifactUnavailable)
            }
        }
    }

    struct FakeDelegatedResolver(Arc<Mutex<Vec<&'static str>>>);

    #[async_trait]
    impl DelegatedArtifactResolver for FakeDelegatedResolver {
        async fn resolve_delegated(
            &self,
            _context: &ExecutionContext,
            _artifact: &WorkloadArtifact,
            _delegation: &ArtifactReadDelegation,
        ) -> Result<ResolvedArtifact, WorkloadError> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push("resolve");
            Ok(ResolvedArtifact {
                format: WorkloadArtifactFormat::OciImage,
                payload: b"x".to_vec(),
                manifest: None,
            })
        }
    }

    struct FakeLegacyResolver;

    #[async_trait]
    impl OciArtifactResolver for FakeLegacyResolver {
        async fn resolve(
            &self,
            _context: &ExecutionContext,
            artifact: &WorkloadArtifact,
        ) -> Result<ResolvedOciArtifact, WorkloadError> {
            Ok(ResolvedOciArtifact {
                image_ref: format!("registry.invalid/app@sha256:{}", artifact.digest_sha256),
                digest_sha256: artifact.digest_sha256.clone(),
            })
        }
    }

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

    #[tokio::test]
    async fn delegated_oci_resolution_verifies_before_reading_immutable_bytes() {
        let context = context();
        let artifact = artifact();
        let delegation = delegation(&context, &artifact);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let access = DockerArtifactAccess::Delegated(
            sdkwork_vm_workload_service::WorkloadArtifactAccess::delegated(
                Arc::new(FakeVerifier(Arc::clone(&calls))),
                Arc::new(FakeDelegatedResolver(Arc::clone(&calls))),
                sdkwork_vm_workload_service::ArtifactDelegationPolicy {
                    expected_audience: "sdkwork-vm-workload".to_owned(),
                    max_clock_skew_ms: 1_000,
                    max_lifetime_ms: 60_000,
                    max_content_length_bytes: 1_024,
                },
            ),
        );

        let result = access.resolve(&context, &artifact, Some(&delegation)).await;
        assert_eq!(
            result,
            Ok(ResolvedOciArtifact {
                image_ref: format!("registry.invalid/app@sha256:{}", artifact.digest_sha256),
                digest_sha256: artifact.digest_sha256,
            })
        );
        assert_eq!(
            calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_slice(),
            &["verify", "resolve"]
        );
    }

    #[tokio::test]
    async fn legacy_oci_resolution_rejects_delegation() {
        let context = context();
        let artifact = artifact();
        let delegation = delegation(&context, &artifact);
        let access = DockerArtifactAccess::Legacy(Arc::new(FakeLegacyResolver));

        assert_eq!(
            access.resolve(&context, &artifact, Some(&delegation)).await,
            Err(WorkloadError::ArtifactUnavailable)
        );
    }
}
