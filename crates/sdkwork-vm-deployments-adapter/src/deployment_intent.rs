use sdkwork_deploy_contract::{
    AppDeploymentResponse, AppKind, AppReleaseResponse, AppResponse, DeploymentKind,
    DeploymentTarget, PackageFormat, PackageResponse, Platform, PlatformTargetResponse,
};
use sdkwork_vm_workload_service::{
    GuestWorkloadExecutor, GuestWorkloadRequest, RollbackPolicy, WorkloadArtifact,
    WorkloadArtifactFormat, WorkloadError, WorkloadExecutionResult, WorkloadExecutionService,
};

/// A Deployments package identity that still requires authorized artifact resolution.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArtifactReference {
    /// Deployments package identifier.
    pub package_id: String,
    /// Drive node identifier associated with the package.
    pub drive_node_id: String,
    /// Immutable Drive node-version identifier, when published by Deployments.
    pub drive_node_version_id: Option<String>,
    /// Package byte or image digest recorded by Deployments.
    pub checksum_sha256: String,
    /// Canonical package manifest digest recorded by Deployments.
    pub manifest_sha256: String,
    /// Validated package format from the Deployments contract.
    pub package_format: PackageFormat,
}

/// Deployments identities and typed vocabulary associated with a candidate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeploymentIdentity {
    /// Deployments application identifier.
    pub app_id: String,
    /// Deployments platform target identifier.
    pub platform_target_id: String,
    /// Deployments release identifier.
    pub release_id: String,
    /// Deployments deployment identifier.
    pub deployment_id: String,
    /// Application endpoint kind from Deployments.
    pub app_kind: AppKind,
    /// Platform from the Deployments target.
    pub platform: Platform,
    /// Deployment operation kind from Deployments.
    pub deployment_kind: DeploymentKind,
    /// Deployment destination from Deployments.
    pub deployment_target: DeploymentTarget,
}

/// A validated deployment classification that is not executable by itself.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuntimeDeploymentIntent {
    /// An OCI image deployment candidate for an API service.
    ContainerRolloutCandidate {
        /// Deployments identities and vocabulary.
        deployment: DeploymentIdentity,
        /// Unresolved Deployments package reference.
        artifact: ArtifactReference,
    },
    /// A static web artifact deployment candidate.
    StaticWebCandidate {
        /// Deployments identities and vocabulary.
        deployment: DeploymentIdentity,
        /// Unresolved Deployments package reference.
        artifact: ArtifactReference,
    },
}

impl RuntimeDeploymentIntent {
    /// Converts a validated Deployments candidate into the VM workload artifact
    /// contract while retaining Deployments identifiers as external references.
    ///
    /// # Errors
    ///
    /// Returns `UnsupportedCombination` when a malformed candidate uses an
    /// unsupported package format.
    pub fn workload_artifact(&self) -> Result<WorkloadArtifact, NotSupported> {
        let (deployment, artifact, format) = match self {
            Self::ContainerRolloutCandidate {
                deployment,
                artifact,
            } if artifact.package_format == PackageFormat::OciImage => {
                (deployment, artifact, WorkloadArtifactFormat::OciImage)
            }
            Self::StaticWebCandidate {
                deployment,
                artifact,
            } if artifact.package_format == PackageFormat::TarGz => {
                (deployment, artifact, WorkloadArtifactFormat::TarGz)
            }
            Self::StaticWebCandidate {
                deployment,
                artifact,
            } if artifact.package_format == PackageFormat::DistDir => {
                (deployment, artifact, WorkloadArtifactFormat::DistDirectory)
            }
            _ => return Err(NotSupported::UnsupportedCombination),
        };
        Ok(WorkloadArtifact {
            app_id: deployment.app_id.clone(),
            platform_target_id: deployment.platform_target_id.clone(),
            deployment_id: deployment.deployment_id.clone(),
            release_id: deployment.release_id.clone(),
            package_id: artifact.package_id.clone(),
            drive_node_id: artifact.drive_node_id.clone(),
            drive_node_version_id: artifact.drive_node_version_id.clone(),
            format,
            digest_sha256: artifact.checksum_sha256.clone(),
            manifest_sha256: Some(artifact.manifest_sha256.clone()),
        })
    }

    /// Builds the VM execution request from this validated Deployments intent
    /// and the authorized Compute operation selected for its target instance.
    ///
    /// # Errors
    ///
    /// Returns `UnsupportedCombination` if this candidate has no supported
    /// artifact mapping, or a workload error when Compute context is invalid.
    pub fn workload_request(
        &self,
        compute_operation: &sdkwork_compute_service::RuntimeOperationRequest,
        provider_instance_id: String,
        rollback_policy: RollbackPolicy,
    ) -> Result<GuestWorkloadRequest, WorkloadRequestError> {
        let artifact = self
            .workload_artifact()
            .map_err(WorkloadRequestError::NotSupported)?;
        let sdkwork_compute_service::RuntimeOperation::Create(spec) = &compute_operation.operation
        else {
            return Err(WorkloadRequestError::NotSupported(
                NotSupported::UnsupportedCombination,
            ));
        };
        match self {
            Self::ContainerRolloutCandidate { .. } => {
                let image_digest = spec
                    .image
                    .rsplit_once("@sha256:")
                    .map(|(_, digest)| digest.to_ascii_lowercase())
                    .ok_or(WorkloadRequestError::NotSupported(
                        NotSupported::InvalidPackageDigest,
                    ))?;
                if artifact.format != WorkloadArtifactFormat::OciImage
                    || image_digest != artifact.digest_sha256
                    || !compute_operation
                        .provider_type
                        .eq_ignore_ascii_case("docker")
                {
                    return Err(WorkloadRequestError::NotSupported(
                        NotSupported::UnsupportedCombination,
                    ));
                }
            }
            Self::StaticWebCandidate { .. }
                if artifact.format != WorkloadArtifactFormat::TarGz
                    || !compute_operation
                        .provider_type
                        .eq_ignore_ascii_case("libvirt") =>
            {
                return Err(WorkloadRequestError::NotSupported(
                    NotSupported::UnsupportedCombination,
                ));
            }
            Self::StaticWebCandidate { .. } => {}
        }
        GuestWorkloadRequest::from_compute_operation(
            compute_operation,
            artifact,
            provider_instance_id,
            rollback_policy,
        )
        .map_err(WorkloadRequestError::InvalidContext)
    }

    /// Executes this validated Deployments intent through the VM workload
    /// service using an already authorized Compute operation.
    ///
    /// This method composes the cross-repository flow without creating an App,
    /// rollout, Compute Instance, Allocation, or Compute task record. The
    /// caller remains responsible for committing the upstream owner state.
    ///
    /// # Errors
    ///
    /// Returns a mapping error before guest dispatch, or a sanitized workload
    /// execution failure from the VM service.
    pub async fn execute<E: GuestWorkloadExecutor>(
        &self,
        compute_operation: &sdkwork_compute_service::RuntimeOperationRequest,
        provider_instance_id: String,
        rollback_policy: RollbackPolicy,
        service: &WorkloadExecutionService<E>,
    ) -> Result<WorkloadExecutionResult, WorkloadRequestError> {
        let request =
            self.workload_request(compute_operation, provider_instance_id, rollback_policy)?;
        service
            .execute(request)
            .await
            .map_err(WorkloadRequestError::Execution)
    }
}

/// Failure to construct a guest execution request from upstream authorities.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkloadRequestError {
    /// The Deployments candidate cannot be mapped to a VM artifact profile.
    NotSupported(NotSupported),
    /// The authorized Compute execution context is invalid.
    InvalidContext(WorkloadError),
    /// The VM workload service rejected or could not complete execution.
    Execution(WorkloadError),
}

/// A stable reason why a Deployments intent cannot become a VM candidate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotSupported {
    /// A required Deployments field or enum value is absent or unknown.
    InvalidDeploymentsVocabulary,
    /// The app, target, package, release, or deployment references disagree.
    InvalidAssociation,
    /// The application is not active.
    ApplicationNotActive,
    /// The platform target is not active.
    PlatformTargetNotActive,
    /// The package has not passed Deployments validation and release readiness.
    PackageNotReady,
    /// The release is not active.
    ReleaseNotActive,
    /// The deployment is not awaiting or undergoing submission.
    DeploymentNotDispatchable,
    /// Package or manifest digest is not a lowercase SHA-256 digest.
    InvalidPackageDigest,
    /// The package has no Drive node reference for later authorized resolution.
    ArtifactNotResolved,
    /// Deployments owns this non-runtime distribution or review workflow.
    NonRuntimeDistribution,
    /// The application is a native, desktop, mini-program, or store-delivered client.
    ClientDistribution,
    /// The fields form no explicitly supported VM deployment combination.
    UnsupportedCombination,
}

/// Validates and classifies a resolved set of Deployments response records.
///
/// Success creates only a candidate intent. It does not resolve package bytes,
/// produce an OCI reference, authorize a Drive read, schedule Compute work, or
/// execute a runtime operation.
///
/// # Errors
///
/// Returns [`NotSupported`] when the records are incomplete, stale, unrelated,
/// or describe a target that has no explicitly supported VM mapping.
pub fn map_deployment_intent(
    app: &AppResponse,
    platform_target: &PlatformTargetResponse,
    package: &PackageResponse,
    release: &AppReleaseResponse,
    deployment: &AppDeploymentResponse,
) -> Result<RuntimeDeploymentIntent, NotSupported> {
    let resolved = resolve_intent_inputs(app, platform_target, package, release, deployment)?;
    let ResolvedIntentInputs {
        app_kind,
        platform,
        package_format,
        deployment_kind,
        deployment_target,
        drive_node_id,
    } = resolved;

    let deployment_identity = DeploymentIdentity {
        app_id: app.id.clone(),
        platform_target_id: platform_target.id.clone(),
        release_id: release.id.clone(),
        deployment_id: deployment.id.clone(),
        app_kind,
        platform,
        deployment_kind,
        deployment_target,
    };
    let artifact = ArtifactReference {
        package_id: package.id.clone(),
        drive_node_id,
        drive_node_version_id: package.drive_node_version_id.clone(),
        checksum_sha256: package.checksum_sha256.clone(),
        manifest_sha256: package.manifest_sha256.clone(),
        package_format,
    };

    if app_kind == AppKind::ApiService
        && platform == Platform::Api
        && deployment_kind == DeploymentKind::ContainerRollout
        && deployment_target == DeploymentTarget::Container
        && package_format == PackageFormat::OciImage
    {
        return Ok(RuntimeDeploymentIntent::ContainerRolloutCandidate {
            deployment: deployment_identity,
            artifact,
        });
    }

    if app_kind.is_web()
        && platform == Platform::Web
        && deployment_kind == DeploymentKind::ArtifactRelease
        && deployment_target == DeploymentTarget::WebNode
        && matches!(
            package_format,
            PackageFormat::DistDir | PackageFormat::TarGz
        )
    {
        return Ok(RuntimeDeploymentIntent::StaticWebCandidate {
            deployment: deployment_identity,
            artifact,
        });
    }

    Err(NotSupported::UnsupportedCombination)
}

struct ResolvedIntentInputs {
    app_kind: AppKind,
    platform: Platform,
    package_format: PackageFormat,
    deployment_kind: DeploymentKind,
    deployment_target: DeploymentTarget,
    drive_node_id: String,
}

fn resolve_intent_inputs(
    app: &AppResponse,
    platform_target: &PlatformTargetResponse,
    package: &PackageResponse,
    release: &AppReleaseResponse,
    deployment: &AppDeploymentResponse,
) -> Result<ResolvedIntentInputs, NotSupported> {
    let app_kind =
        AppKind::parse(&app.app_kind).ok_or(NotSupported::InvalidDeploymentsVocabulary)?;
    let platform = parse_platform(&platform_target.platform)?;
    let package_format = PackageFormat::parse(&package.package_format)
        .ok_or(NotSupported::InvalidDeploymentsVocabulary)?;
    let deployment_kind = parse_deployment_kind(deployment.deployment_kind.as_deref())?;
    let deployment_target = parse_deployment_target(deployment.deployment_target.as_deref())?;

    validate_associations(app, platform_target, package, release, deployment)?;
    validate_statuses(app, platform_target, package, release, deployment)?;
    if is_non_runtime_distribution(deployment_kind, deployment_target) {
        return Err(NotSupported::NonRuntimeDistribution);
    }
    if !matches!(app_kind, AppKind::ApiService) && !app_kind.is_web() {
        return Err(NotSupported::ClientDistribution);
    }
    if !is_sha256(&package.checksum_sha256) || !is_sha256(&package.manifest_sha256) {
        return Err(NotSupported::InvalidPackageDigest);
    }
    let drive_node_id = package
        .drive_node_id
        .as_deref()
        .filter(|node_id| !node_id.trim().is_empty())
        .ok_or(NotSupported::ArtifactNotResolved)?
        .to_owned();

    Ok(ResolvedIntentInputs {
        app_kind,
        platform,
        package_format,
        deployment_kind,
        deployment_target,
        drive_node_id,
    })
}

fn validate_associations(
    app: &AppResponse,
    platform_target: &PlatformTargetResponse,
    package: &PackageResponse,
    release: &AppReleaseResponse,
    deployment: &AppDeploymentResponse,
) -> Result<(), NotSupported> {
    if !has_value(&app.id)
        || !has_value(&platform_target.id)
        || !has_value(&package.id)
        || !has_value(&release.id)
        || !has_value(&deployment.id)
        || platform_target.app_id != app.id
        || package.app_id != app.id
        || package.platform_target_id != platform_target.id
        || release.app_id != app.id
        || release.platform_target_id != platform_target.id
        || release.package_id != package.id
        || deployment.app_id != app.id
        || deployment.platform_target_id.as_deref() != Some(platform_target.id.as_str())
        || deployment.release_id.as_deref() != Some(release.id.as_str())
    {
        return Err(NotSupported::InvalidAssociation);
    }
    Ok(())
}

fn validate_statuses(
    app: &AppResponse,
    platform_target: &PlatformTargetResponse,
    package: &PackageResponse,
    release: &AppReleaseResponse,
    deployment: &AppDeploymentResponse,
) -> Result<(), NotSupported> {
    if app.app_status != "ACTIVE" {
        return Err(NotSupported::ApplicationNotActive);
    }
    if platform_target.target_status != "ACTIVE" {
        return Err(NotSupported::PlatformTargetNotActive);
    }
    if package.package_status != "READY" {
        return Err(NotSupported::PackageNotReady);
    }
    if release.release_status != "ACTIVE" {
        return Err(NotSupported::ReleaseNotActive);
    }
    if !matches!(
        deployment.deployment_status.as_str(),
        "PENDING" | "SUBMITTING"
    ) {
        return Err(NotSupported::DeploymentNotDispatchable);
    }
    Ok(())
}

fn parse_platform(value: &str) -> Result<Platform, NotSupported> {
    match value {
        "WEB" => Ok(Platform::Web),
        "API" => Ok(Platform::Api),
        "WECHAT" => Ok(Platform::Wechat),
        "DOUYIN" => Ok(Platform::Douyin),
        "IOS" => Ok(Platform::Ios),
        "ANDROID" => Ok(Platform::Android),
        "HARMONYOS" => Ok(Platform::Harmonyos),
        "WINDOWS" => Ok(Platform::Windows),
        "MACOS" => Ok(Platform::Macos),
        "LINUX" => Ok(Platform::Linux),
        _ => Err(NotSupported::InvalidDeploymentsVocabulary),
    }
}

fn parse_deployment_kind(value: Option<&str>) -> Result<DeploymentKind, NotSupported> {
    match value {
        Some("ARTIFACT_RELEASE") => Ok(DeploymentKind::ArtifactRelease),
        Some("SITE_CONFIG") => Ok(DeploymentKind::AppPublishConfig),
        Some("TLS_CONFIG") => Ok(DeploymentKind::TlsConfig),
        Some("MINIPROGRAM_REVIEW") => Ok(DeploymentKind::MiniprogramReview),
        Some("STORE_SUBMISSION") => Ok(DeploymentKind::StoreSubmission),
        Some("OTA_DISTRIBUTION") => Ok(DeploymentKind::OtaDistribution),
        Some("ENTERPRISE_DISTRIBUTION") => Ok(DeploymentKind::EnterpriseDistribution),
        Some("CONTAINER_ROLLOUT") => Ok(DeploymentKind::ContainerRollout),
        _ => Err(NotSupported::InvalidDeploymentsVocabulary),
    }
}

fn parse_deployment_target(value: Option<&str>) -> Result<DeploymentTarget, NotSupported> {
    match value {
        Some("WEB_NODE") => Ok(DeploymentTarget::WebNode),
        Some("CONTAINER") => Ok(DeploymentTarget::Container),
        Some("WECHAT_REVIEW") => Ok(DeploymentTarget::WechatReview),
        Some("DOUYIN_REVIEW") => Ok(DeploymentTarget::DouyinReview),
        Some("APP_STORE_CONNECT") => Ok(DeploymentTarget::AppStoreConnect),
        Some("TESTFLIGHT") => Ok(DeploymentTarget::Testflight),
        Some("OTA") => Ok(DeploymentTarget::Ota),
        Some("ENTERPRISE") => Ok(DeploymentTarget::Enterprise),
        Some("HARMONYOS_STORE") => Ok(DeploymentTarget::HarmonyosStore),
        Some("MICROSOFT_STORE") => Ok(DeploymentTarget::MicrosoftStore),
        Some("MAC_APP_STORE") => Ok(DeploymentTarget::MacAppStore),
        _ => Err(NotSupported::InvalidDeploymentsVocabulary),
    }
}

fn is_non_runtime_distribution(kind: DeploymentKind, target: DeploymentTarget) -> bool {
    matches!(
        kind,
        DeploymentKind::AppPublishConfig
            | DeploymentKind::TlsConfig
            | DeploymentKind::MiniprogramReview
            | DeploymentKind::StoreSubmission
            | DeploymentKind::OtaDistribution
            | DeploymentKind::EnterpriseDistribution
    ) || matches!(
        target,
        DeploymentTarget::WechatReview
            | DeploymentTarget::DouyinReview
            | DeploymentTarget::AppStoreConnect
            | DeploymentTarget::Testflight
            | DeploymentTarget::Ota
            | DeploymentTarget::Enterprise
            | DeploymentTarget::HarmonyosStore
            | DeploymentTarget::MicrosoftStore
            | DeploymentTarget::MacAppStore
    )
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn has_value(value: &str) -> bool {
    !value.trim().is_empty()
}
