//! Contract tests for Deployments-to-VM intent classification.

use sdkwork_compute_service::{
    RuntimeInstanceSpec, RuntimeOperation, RuntimeOperationContext, RuntimeOperationRequest,
};
use sdkwork_deploy_contract::{
    AppDeploymentResponse, AppKind, AppReleaseResponse, AppResponse, DeploymentKind,
    DeploymentTarget, PackageFormat, PackageResponse, Platform, PlatformTargetResponse,
};
use sdkwork_vm_deployments_adapter::{
    NotSupported, RuntimeDeploymentIntent, map_deployment_intent,
};
use sdkwork_vm_workload_service::{RollbackPolicy, WorkloadArtifact, WorkloadArtifactFormat};
use std::collections::BTreeMap;

struct Fixture {
    app: AppResponse,
    target: PlatformTargetResponse,
    package: PackageResponse,
    release: AppReleaseResponse,
    deployment: AppDeploymentResponse,
}

type CorruptionCase = Box<dyn Fn(&mut Fixture)>;

impl Fixture {
    fn container() -> Self {
        Self {
            app: AppResponse {
                id: "app-1".to_owned(),
                app_kind: AppKind::ApiService.as_str().to_owned(),
                app_status: "ACTIVE".to_owned(),
                ..Default::default()
            },
            target: PlatformTargetResponse {
                id: "target-1".to_owned(),
                app_id: "app-1".to_owned(),
                platform: Platform::Api.as_str().to_owned(),
                target_status: "ACTIVE".to_owned(),
                ..Default::default()
            },
            package: PackageResponse {
                id: "package-1".to_owned(),
                app_id: "app-1".to_owned(),
                platform_target_id: "target-1".to_owned(),
                package_format: PackageFormat::OciImage.as_str().to_owned(),
                checksum_sha256: digest('a'),
                manifest_sha256: digest('b'),
                drive_node_id: Some("drive-node-1".to_owned()),
                drive_node_version_id: Some("drive-version-1".to_owned()),
                package_status: "READY".to_owned(),
                ..Default::default()
            },
            release: AppReleaseResponse {
                id: "release-1".to_owned(),
                app_id: "app-1".to_owned(),
                platform_target_id: "target-1".to_owned(),
                package_id: "package-1".to_owned(),
                release_status: "ACTIVE".to_owned(),
                ..Default::default()
            },
            deployment: AppDeploymentResponse {
                id: "deployment-1".to_owned(),
                app_id: "app-1".to_owned(),
                platform_target_id: Some("target-1".to_owned()),
                release_id: Some("release-1".to_owned()),
                deployment_kind: Some(DeploymentKind::ContainerRollout.as_str().to_owned()),
                deployment_target: Some(DeploymentTarget::Container.as_str().to_owned()),
                deployment_status: "PENDING".to_owned(),
                ..Default::default()
            },
        }
    }

    fn static_web(app_kind: AppKind, package_format: PackageFormat) -> Self {
        let mut fixture = Self::container();
        app_kind.as_str().clone_into(&mut fixture.app.app_kind);
        Platform::Web
            .as_str()
            .clone_into(&mut fixture.target.platform);
        package_format
            .as_str()
            .clone_into(&mut fixture.package.package_format);
        fixture.deployment.deployment_kind =
            Some(DeploymentKind::ArtifactRelease.as_str().to_owned());
        fixture.deployment.deployment_target = Some(DeploymentTarget::WebNode.as_str().to_owned());
        fixture
    }

    fn map(&self) -> Result<RuntimeDeploymentIntent, NotSupported> {
        map_deployment_intent(
            &self.app,
            &self.target,
            &self.package,
            &self.release,
            &self.deployment,
        )
    }
}

fn digest(byte: char) -> String {
    byte.to_string().repeat(64)
}

#[test]
fn maps_only_an_api_oci_container_rollout_to_a_candidate() {
    let fixture = Fixture::container();

    let result = fixture.map();

    assert!(matches!(
        &result,
        Ok(RuntimeDeploymentIntent::ContainerRolloutCandidate { .. })
    ));
    if let Ok(intent) = result {
        let artifact = intent.workload_artifact();
        assert_eq!(
            artifact.as_ref().map(|value| value.format),
            Ok(WorkloadArtifactFormat::OciImage)
        );
        assert_eq!(
            artifact.as_ref().map(WorkloadArtifact::validate),
            Ok(Ok(()))
        );
        assert_eq!(
            artifact.as_ref().map(|value| value.release_id.as_str()),
            Ok("release-1")
        );
        let compute_operation = RuntimeOperationRequest {
            provider_type: "docker".to_owned(),
            node_id: "node-1".to_owned(),
            context: RuntimeOperationContext {
                tenant_id: "tenant-1".to_owned(),
                subject_id: "subject-1".to_owned(),
                project_id: Some("project-1".to_owned()),
                correlation_id: "trace-1".to_owned(),
                task_id: "task-1".to_owned(),
                operation_id: "operation-1".to_owned(),
                idempotency_key: "idempotency-1".to_owned(),
                fencing_generation: 4,
                deadline_unix_ms: 1_888_000_000_000,
            },
            instance_id: "instance-1".to_owned(),
            provider_instance_id: Some("provider-instance-1".to_owned()),
            operation: RuntimeOperation::Create(RuntimeInstanceSpec {
                image: format!("registry.example/app@sha256:{}", digest('a')),
                command: Vec::new(),
                cpu_millis: 1000,
                memory_bytes: 64 * 1024 * 1024,
                disk_bytes: None,
                labels: BTreeMap::new(),
            }),
        };
        let workload_request = intent.workload_request(
            &compute_operation,
            "provider-instance-1".to_owned(),
            RollbackPolicy::OnFailure,
        );
        assert_eq!(
            workload_request.as_ref().map(|value| value.artifact.format),
            Ok(WorkloadArtifactFormat::OciImage)
        );
        assert_eq!(
            workload_request
                .as_ref()
                .map(|value| value.context.compute_instance_id.as_str()),
            Ok("instance-1")
        );
        assert_eq!(
            workload_request
                .as_ref()
                .map(|value| value.context.fencing_generation),
            Ok(4)
        );
        assert_eq!(
            workload_request
                .as_ref()
                .map(|value| value.provider_instance_id.as_str()),
            Ok("provider-instance-1")
        );
    }
}

#[test]
fn maps_each_web_endpoint_and_web_package_format_to_a_static_candidate() {
    for app_kind in [
        AppKind::StaticWeb,
        AppKind::SpaWeb,
        AppKind::H5Web,
        AppKind::PcWeb,
    ] {
        for package_format in [PackageFormat::DistDir, PackageFormat::TarGz] {
            let fixture = Fixture::static_web(app_kind, package_format);
            assert!(matches!(
                fixture.map(),
                Ok(RuntimeDeploymentIntent::StaticWebCandidate { .. })
            ));
        }
    }
}

#[test]
fn static_guest_workload_digest_is_independent_from_the_compute_image_digest() {
    let fixture = Fixture::static_web(AppKind::StaticWeb, PackageFormat::TarGz);
    let result = fixture.map();
    assert!(matches!(
        &result,
        Ok(RuntimeDeploymentIntent::StaticWebCandidate { .. })
    ));
    let Some(intent) = result.ok() else {
        return;
    };
    let operation = RuntimeOperationRequest {
        provider_type: "libvirt".to_owned(),
        node_id: "node-1".to_owned(),
        context: RuntimeOperationContext {
            tenant_id: "tenant-1".to_owned(),
            subject_id: "subject-1".to_owned(),
            project_id: Some("project-1".to_owned()),
            correlation_id: "trace-1".to_owned(),
            task_id: "task-1".to_owned(),
            operation_id: "operation-1".to_owned(),
            idempotency_key: "idempotency-1".to_owned(),
            fencing_generation: 4,
            deadline_unix_ms: 1_888_000_000_000,
        },
        instance_id: "instance-1".to_owned(),
        provider_instance_id: Some("provider-instance-1".to_owned()),
        operation: RuntimeOperation::Create(RuntimeInstanceSpec {
            image: format!("registry.example/linux-guest@sha256:{}", digest('c')),
            command: Vec::new(),
            cpu_millis: 1000,
            memory_bytes: 64 * 1024 * 1024,
            disk_bytes: None,
            labels: BTreeMap::new(),
        }),
    };

    let request = intent.workload_request(
        &operation,
        "provider-instance-1".to_owned(),
        RollbackPolicy::OnFailure,
    );
    assert!(request.is_ok());
    if let Ok(request) = request {
        assert_eq!(request.artifact.format, WorkloadArtifactFormat::TarGz);
        assert_eq!(request.artifact.digest_sha256, digest('a'));
        assert_eq!(
            request.artifact.drive_node_version_id.as_deref(),
            Some("drive-version-1")
        );
    }
}

#[test]
fn static_guest_mapping_rejects_docker_and_preserves_missing_legacy_locator() {
    let fixture = Fixture::static_web(AppKind::StaticWeb, PackageFormat::TarGz);
    let result = fixture.map();
    assert!(matches!(
        &result,
        Ok(RuntimeDeploymentIntent::StaticWebCandidate { .. })
    ));
    let Some(intent) = result.ok() else {
        return;
    };
    let mut operation = RuntimeOperationRequest {
        provider_type: "libvirt".to_owned(),
        node_id: "node-1".to_owned(),
        context: RuntimeOperationContext {
            tenant_id: "tenant-1".to_owned(),
            subject_id: "subject-1".to_owned(),
            project_id: None,
            correlation_id: "trace-1".to_owned(),
            task_id: "task-1".to_owned(),
            operation_id: "operation-1".to_owned(),
            idempotency_key: "idempotency-1".to_owned(),
            fencing_generation: 1,
            deadline_unix_ms: 1_888_000_000_000,
        },
        instance_id: "instance-1".to_owned(),
        provider_instance_id: Some("provider-instance-1".to_owned()),
        operation: RuntimeOperation::Create(RuntimeInstanceSpec {
            image: format!("registry.example/linux-guest@sha256:{}", digest('c')),
            command: Vec::new(),
            cpu_millis: 1000,
            memory_bytes: 64 * 1024 * 1024,
            disk_bytes: None,
            labels: BTreeMap::new(),
        }),
    };
    operation.provider_type = "docker".to_owned();
    assert!(
        intent
            .workload_request(
                &operation,
                "provider-instance-1".to_owned(),
                RollbackPolicy::OnFailure,
            )
            .is_err()
    );
    operation.provider_type = "libvirt".to_owned();

    let mut no_version = Fixture::static_web(AppKind::StaticWeb, PackageFormat::TarGz);
    no_version.package.drive_node_version_id = None;
    let legacy_result = no_version.map();
    assert!(matches!(
        &legacy_result,
        Ok(RuntimeDeploymentIntent::StaticWebCandidate { .. })
    ));
    if let Ok(legacy_intent) = legacy_result {
        let request = legacy_intent.workload_request(
            &operation,
            "provider-instance-1".to_owned(),
            RollbackPolicy::OnFailure,
        );
        assert!(request.is_ok());
        if let Ok(request) = request {
            assert_eq!(request.artifact.drive_node_version_id, None);
        }
    }
}

#[test]
fn rejects_compute_images_that_do_not_match_the_published_package() {
    let fixture = Fixture::container();
    let result = fixture.map();
    assert!(matches!(
        &result,
        Ok(RuntimeDeploymentIntent::ContainerRolloutCandidate { .. })
    ));
    let Some(intent) = result.ok() else {
        return;
    };
    for (provider_type, image) in [
        (
            "docker",
            format!("registry.example/app@sha256:{}", digest('c')),
        ),
        (
            "libvirt",
            format!("registry.example/app@sha256:{}", digest('a')),
        ),
        ("docker", "registry.example/app:latest".to_owned()),
    ] {
        let operation = RuntimeOperationRequest {
            provider_type: provider_type.to_owned(),
            node_id: "node-1".to_owned(),
            context: RuntimeOperationContext {
                tenant_id: "tenant-1".to_owned(),
                subject_id: "subject-1".to_owned(),
                project_id: None,
                correlation_id: "trace-1".to_owned(),
                task_id: "task-1".to_owned(),
                operation_id: "operation-1".to_owned(),
                idempotency_key: "idempotency-1".to_owned(),
                fencing_generation: 1,
                deadline_unix_ms: 1_888_000_000_000,
            },
            instance_id: "instance-1".to_owned(),
            provider_instance_id: Some("provider-instance-1".to_owned()),
            operation: RuntimeOperation::Create(RuntimeInstanceSpec {
                image,
                command: Vec::new(),
                cpu_millis: 1000,
                memory_bytes: 64 * 1024 * 1024,
                disk_bytes: None,
                labels: BTreeMap::new(),
            }),
        };
        assert!(
            intent
                .workload_request(
                    &operation,
                    "provider-instance-1".to_owned(),
                    RollbackPolicy::OnFailure,
                )
                .is_err()
        );
    }
}

#[test]
fn accepts_pending_and_submitting_deployment_states() {
    for deployment_status in ["PENDING", "SUBMITTING"] {
        let mut fixture = Fixture::container();
        fixture.deployment.deployment_status = deployment_status.to_owned();
        assert!(fixture.map().is_ok(), "{deployment_status}");
    }
}

#[test]
fn rejects_non_dispatchable_deployment_states() {
    for deployment_status in [
        "PENDING_REVIEW",
        "IN_REVIEW",
        "LIVE",
        "ACTIVE",
        "FAILED",
        "CANCELLED",
    ] {
        let mut fixture = Fixture::container();
        fixture.deployment.deployment_status = deployment_status.to_owned();
        assert_eq!(fixture.map(), Err(NotSupported::DeploymentNotDispatchable));
    }
}

#[test]
fn rejects_non_active_application_and_target_states() {
    for app_status in ["DRAFT", "READY", "PAUSED", "ARCHIVED", "FAILED"] {
        let mut fixture = Fixture::container();
        fixture.app.app_status = app_status.to_owned();
        assert_eq!(fixture.map(), Err(NotSupported::ApplicationNotActive));
    }

    for target_status in ["DRAFT", "PAUSED", "ARCHIVED"] {
        let mut fixture = Fixture::container();
        fixture.target.target_status = target_status.to_owned();
        assert_eq!(fixture.map(), Err(NotSupported::PlatformTargetNotActive));
    }
}

#[test]
fn rejects_unready_package_and_inactive_release_states() {
    for package_status in ["DRAFT", "VALIDATED", "SUPERSEDED", "RETIRED", "ARCHIVED"] {
        let mut fixture = Fixture::container();
        fixture.package.package_status = package_status.to_owned();
        assert_eq!(fixture.map(), Err(NotSupported::PackageNotReady));
    }

    for release_status in ["DRAFT", "SUPERSEDED", "DEPRECATED", "RETIRED", "ARCHIVED"] {
        let mut fixture = Fixture::container();
        fixture.release.release_status = release_status.to_owned();
        assert_eq!(fixture.map(), Err(NotSupported::ReleaseNotActive));
    }
}

#[test]
fn rejects_each_broken_resource_association() {
    let cases: [CorruptionCase; 9] = [
        Box::new(|fixture| fixture.target.app_id = "other-app".to_owned()),
        Box::new(|fixture| fixture.package.app_id = "other-app".to_owned()),
        Box::new(|fixture| fixture.package.platform_target_id = "other-target".to_owned()),
        Box::new(|fixture| fixture.release.app_id = "other-app".to_owned()),
        Box::new(|fixture| fixture.release.platform_target_id = "other-target".to_owned()),
        Box::new(|fixture| fixture.release.package_id = "other-package".to_owned()),
        Box::new(|fixture| fixture.deployment.app_id = "other-app".to_owned()),
        Box::new(|fixture| fixture.deployment.platform_target_id = Some("other-target".to_owned())),
        Box::new(|fixture| fixture.deployment.release_id = Some("other-release".to_owned())),
    ];

    for corrupt in cases {
        let mut fixture = Fixture::container();
        corrupt(&mut fixture);
        assert_eq!(fixture.map(), Err(NotSupported::InvalidAssociation));
    }
}

#[test]
fn requires_valid_package_and_manifest_digests() {
    for (checksum_sha256, manifest_sha256) in [
        ("invalid".to_owned(), digest('b')),
        (digest('A'), digest('b')),
        (digest('a'), "f".repeat(63)),
    ] {
        let mut fixture = Fixture::container();
        fixture.package.checksum_sha256 = checksum_sha256;
        fixture.package.manifest_sha256 = manifest_sha256;
        assert_eq!(fixture.map(), Err(NotSupported::InvalidPackageDigest));
    }
}

#[test]
fn requires_a_drive_node_reference_before_producing_a_candidate() {
    let mut fixture = Fixture::container();
    fixture.package.drive_node_id = None;
    assert_eq!(fixture.map(), Err(NotSupported::ArtifactNotResolved));

    let mut fixture = Fixture::static_web(AppKind::StaticWeb, PackageFormat::DistDir);
    fixture.package.drive_node_id = Some("  ".to_owned());
    assert_eq!(fixture.map(), Err(NotSupported::ArtifactNotResolved));
}

#[test]
fn rejects_store_review_ota_and_enterprise_distribution() {
    for (kind, target) in [
        (
            DeploymentKind::StoreSubmission,
            DeploymentTarget::AppStoreConnect,
        ),
        (
            DeploymentKind::StoreSubmission,
            DeploymentTarget::Testflight,
        ),
        (DeploymentKind::OtaDistribution, DeploymentTarget::Ota),
        (
            DeploymentKind::EnterpriseDistribution,
            DeploymentTarget::Enterprise,
        ),
        (
            DeploymentKind::MiniprogramReview,
            DeploymentTarget::WechatReview,
        ),
        (
            DeploymentKind::MiniprogramReview,
            DeploymentTarget::DouyinReview,
        ),
        (DeploymentKind::AppPublishConfig, DeploymentTarget::WebNode),
        (DeploymentKind::TlsConfig, DeploymentTarget::WebNode),
    ] {
        let mut fixture = Fixture::container();
        fixture.deployment.deployment_kind = Some(kind.as_str().to_owned());
        fixture.deployment.deployment_target = Some(target.as_str().to_owned());
        assert_eq!(fixture.map(), Err(NotSupported::NonRuntimeDistribution));
    }
}

#[test]
fn identifies_non_runtime_distribution_before_artifact_resolution() {
    let mut fixture = Fixture::container();
    fixture.deployment.deployment_kind = Some(DeploymentKind::StoreSubmission.as_str().to_owned());
    fixture.deployment.deployment_target =
        Some(DeploymentTarget::AppStoreConnect.as_str().to_owned());
    fixture.package.drive_node_id = None;

    assert_eq!(fixture.map(), Err(NotSupported::NonRuntimeDistribution));
}

#[test]
fn rejects_native_mobile_and_mini_program_distribution() {
    for app_kind in [
        AppKind::IosApp,
        AppKind::AndroidApp,
        AppKind::HarmonyosApp,
        AppKind::FlutterApp,
        AppKind::DesktopApp,
        AppKind::WechatMiniprogram,
        AppKind::DouyinMiniprogram,
    ] {
        let fixture = Fixture::static_web(app_kind, PackageFormat::Zip);
        assert_eq!(fixture.map(), Err(NotSupported::ClientDistribution));
    }
}

#[test]
fn rejects_near_miss_runtime_combinations() {
    let mut fixture = Fixture::container();
    fixture.package.package_format = PackageFormat::ProcessBundle.as_str().to_owned();
    assert_eq!(fixture.map(), Err(NotSupported::UnsupportedCombination));

    let mut fixture = Fixture::container();
    fixture.deployment.deployment_target = Some(DeploymentTarget::WebNode.as_str().to_owned());
    assert_eq!(fixture.map(), Err(NotSupported::UnsupportedCombination));

    let fixture = Fixture::static_web(AppKind::StaticWeb, PackageFormat::Zip);
    assert_eq!(fixture.map(), Err(NotSupported::UnsupportedCombination));

    let mut fixture = Fixture::container();
    fixture.target.platform = Platform::Web.as_str().to_owned();
    assert_eq!(fixture.map(), Err(NotSupported::UnsupportedCombination));
}

#[test]
fn rejects_unknown_or_missing_deployments_enum_values() {
    let mut fixture = Fixture::container();
    fixture.app.app_kind = "UNKNOWN_APP".to_owned();
    assert_eq!(
        fixture.map(),
        Err(NotSupported::InvalidDeploymentsVocabulary)
    );

    let mut fixture = Fixture::container();
    fixture.target.platform = "UNKNOWN_PLATFORM".to_owned();
    assert_eq!(
        fixture.map(),
        Err(NotSupported::InvalidDeploymentsVocabulary)
    );

    let mut fixture = Fixture::container();
    fixture.deployment.deployment_kind = None;
    assert_eq!(
        fixture.map(),
        Err(NotSupported::InvalidDeploymentsVocabulary)
    );

    let mut fixture = Fixture::container();
    fixture.deployment.deployment_target = Some("UNKNOWN_TARGET".to_owned());
    assert_eq!(
        fixture.map(),
        Err(NotSupported::InvalidDeploymentsVocabulary)
    );
}
