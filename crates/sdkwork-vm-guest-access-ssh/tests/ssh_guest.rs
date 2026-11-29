//! Opt-in install, activation, health and rollback test against a Linux Guest.

use std::{
    error::Error,
    io,
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use flate2::{Compression, write::GzEncoder};
use sdkwork_vm_guest_access_ssh::{
    SshGuestTarget, SshGuestTargetError, SshGuestTargetResolver, SshGuestWorkloadExecutor,
};
use sdkwork_vm_workload_service::{
    AuthorizedArtifactResolver, ExecutionContext, GuestWorkloadExecutor, GuestWorkloadRequest,
    ResolvedArtifact, RollbackPolicy, WorkloadArtifact, WorkloadArtifactFormat, WorkloadError,
};
use sha2::{Digest, Sha256};
use tar::{Builder, Header};

const HOST_ENV: &str = "SDKWORK_VM_SSH_TEST_HOST";
const PORT_ENV: &str = "SDKWORK_VM_SSH_TEST_PORT";
const USER_ENV: &str = "SDKWORK_VM_SSH_TEST_USER";
const IDENTITY_FILE_ENV: &str = "SDKWORK_VM_SSH_TEST_IDENTITY_FILE";
const HOST_KEY_TYPE_ENV: &str = "SDKWORK_VM_SSH_TEST_HOST_KEY_TYPE";
const HOST_KEY_BASE64_ENV: &str = "SDKWORK_VM_SSH_TEST_HOST_KEY_BASE64";
const NODE_ID_ENV: &str = "SDKWORK_VM_SSH_TEST_NODE_ID";
const PROVIDER_INSTANCE_ID_ENV: &str = "SDKWORK_VM_SSH_TEST_PROVIDER_INSTANCE_ID";
const DEPLOYMENT_ROOT_ENV: &str = "SDKWORK_VM_SSH_TEST_DEPLOYMENT_ROOT";

#[tokio::test]
#[ignore = "requires an explicitly provisioned Linux Guest with pinned SSH host identity"]
async fn installs_activates_checks_and_rolls_back_a_static_release() -> Result<(), Box<dyn Error>> {
    let target = target_from_environment()?;
    let artifact_bytes = static_site_archive()?;
    let suffix = unique_suffix()?;
    let context = execution_context(&target, &suffix)?;
    let request = workload_request(&context, &target.provider_instance_id, &artifact_bytes)?;
    let executor = SshGuestWorkloadExecutor::new_legacy(
        Arc::new(TestTargetResolver { target }),
        Arc::new(TestArtifactResolver {
            payload: artifact_bytes,
        }),
    );

    let handle = executor.install(&context, &request).await?;
    executor.start(&context, &handle).await?;
    executor.health(&context, &handle).await?;
    executor.rollback(&context, &handle).await?;

    assert_eq!(
        executor.health(&context, &handle).await,
        Err(WorkloadError::Rejected)
    );
    Ok(())
}

struct TestTargetResolver {
    target: SshGuestTarget,
}

impl SshGuestTargetResolver for TestTargetResolver {
    fn resolve(&self, context: &ExecutionContext) -> Result<SshGuestTarget, SshGuestTargetError> {
        if context.compute_node_id != self.target.compute_node_id {
            return Err(SshGuestTargetError);
        }
        Ok(self.target.clone())
    }
}

struct TestArtifactResolver {
    payload: Vec<u8>,
}

#[async_trait]
impl AuthorizedArtifactResolver for TestArtifactResolver {
    async fn resolve(
        &self,
        _context: &ExecutionContext,
        artifact: &WorkloadArtifact,
    ) -> Result<ResolvedArtifact, WorkloadError> {
        Ok(ResolvedArtifact {
            format: artifact.format,
            payload: self.payload.clone(),
            manifest: None,
        })
    }
}

fn target_from_environment() -> Result<SshGuestTarget, io::Error> {
    let port = required_environment(PORT_ENV)?
        .parse::<u16>()
        .map_err(|_| io::Error::other(format!("{PORT_ENV} must be a valid port")))?;
    Ok(SshGuestTarget {
        provider_instance_id: required_environment(PROVIDER_INSTANCE_ID_ENV)?,
        compute_node_id: required_environment(NODE_ID_ENV)?,
        host: required_environment(HOST_ENV)?,
        port,
        username: required_environment(USER_ENV)?,
        host_key_type: required_environment(HOST_KEY_TYPE_ENV)?,
        host_key_base64: required_environment(HOST_KEY_BASE64_ENV)?,
        identity_file: PathBuf::from(required_environment(IDENTITY_FILE_ENV)?),
        deployment_root: required_environment(DEPLOYMENT_ROOT_ENV)?,
    })
}

fn required_environment(name: &str) -> Result<String, io::Error> {
    std::env::var(name).map_err(|_| io::Error::other(format!("{name} is required")))
}

fn execution_context(target: &SshGuestTarget, suffix: &str) -> Result<ExecutionContext, io::Error> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_millis();
    let deadline = now
        .checked_add(120_000)
        .ok_or_else(|| io::Error::other("test deadline overflowed"))?;
    Ok(ExecutionContext {
        tenant_id: format!("ssh-it-tenant-{suffix}"),
        subject_id: format!("ssh-it-subject-{suffix}"),
        project_id: None,
        compute_instance_id: format!("ssh-it-instance-{suffix}"),
        compute_node_id: target.compute_node_id.clone(),
        provider_type: "libvirt".to_owned(),
        compute_task_id: format!("ssh-it-task-{suffix}"),
        compute_create_operation_id: None,
        operation_id: format!("ssh-it-operation-{suffix}"),
        idempotency_key: format!("ssh-it-idempotency-{suffix}"),
        fencing_generation: 1,
        correlation_id: format!("ssh-it-trace-{suffix}"),
        deadline_unix_ms: i64::try_from(deadline).map_err(io::Error::other)?,
    })
}

fn workload_request(
    context: &ExecutionContext,
    provider_instance_id: &str,
    payload: &[u8],
) -> Result<GuestWorkloadRequest, WorkloadError> {
    let artifact = WorkloadArtifact {
        app_id: format!("ssh-it-app-{}", context.operation_id),
        platform_target_id: format!("ssh-it-target-{}", context.operation_id),
        deployment_id: format!("ssh-it-deployment-{}", context.operation_id),
        release_id: format!("ssh-it-release-{}", context.operation_id),
        package_id: format!("ssh-it-package-{}", context.operation_id),
        drive_node_id: format!("ssh-it-drive-node-{}", context.operation_id),
        drive_node_version_id: Some(format!("ssh-it-drive-version-{}", context.operation_id)),
        format: WorkloadArtifactFormat::TarGz,
        digest_sha256: hex::encode(Sha256::digest(payload)),
        manifest_sha256: None,
    };
    let request = GuestWorkloadRequest {
        context: context.clone(),
        artifact,
        artifact_delegation: None,
        provider_instance_id: provider_instance_id.to_owned(),
        rollback_policy: RollbackPolicy::OnFailure,
    };
    request.validate()?;
    Ok(request)
}

fn static_site_archive() -> Result<Vec<u8>, io::Error> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut archive = Builder::new(encoder);
    let content = b"sdkwork vm ssh integration test\n";
    let mut header = Header::new_gnu();
    header.set_size(u64::try_from(content.len()).map_err(io::Error::other)?);
    header.set_mode(0o644);
    header.set_cksum();
    archive
        .append_data(&mut header, "index.html", content.as_slice())
        .map_err(io::Error::other)?;
    let encoder = archive.into_inner().map_err(io::Error::other)?;
    encoder.finish().map_err(io::Error::other)
}

fn unique_suffix() -> Result<String, io::Error> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    Ok(format!("{}-{nanos:x}", std::process::id()))
}
