use std::{sync::Arc, time::Duration};

use crate::{
    archive::extract_static_site,
    target::SshGuestTargetResolver,
    transport::{SshTransport, remaining_time},
};
use async_trait::async_trait;
use sdkwork_vm_workload_service::{
    ArtifactDelegationPolicy, ArtifactReadDelegationVerifier, AuthorizedArtifactResolver,
    DelegatedArtifactResolver, ExecutionContext, GuestWorkloadExecutor, GuestWorkloadRequest,
    WorkloadArtifactAccess, WorkloadArtifactFormat, WorkloadError, WorkloadExecutionRecord,
    WorkloadHandle, WorkloadReconciliationOutcome,
};
use sha2::{Digest, Sha256};

/// Pinned-host SSH/SFTP executor for immutable static-site releases.
pub struct SshGuestWorkloadExecutor<T> {
    targets: Arc<T>,
    artifacts: WorkloadArtifactAccess,
}

impl<T> SshGuestWorkloadExecutor<T>
where
    T: SshGuestTargetResolver + 'static,
{
    /// Composes an authorized target resolver with a delegated artifact source.
    #[must_use]
    pub fn new(
        targets: Arc<T>,
        verifier: Arc<dyn ArtifactReadDelegationVerifier>,
        resolver: Arc<dyn DelegatedArtifactResolver>,
        policy: ArtifactDelegationPolicy,
    ) -> Self {
        Self {
            targets,
            artifacts: WorkloadArtifactAccess::delegated(verifier, resolver, policy),
        }
    }

    /// Composes a pre-delegation resolver for an explicitly selected legacy
    /// profile. Production profiles must use [`Self::new`].
    #[must_use]
    pub fn new_legacy<A>(targets: Arc<T>, artifacts: Arc<A>) -> Self
    where
        A: AuthorizedArtifactResolver + 'static,
    {
        let artifacts: Arc<dyn AuthorizedArtifactResolver> = artifacts;
        Self {
            targets,
            artifacts: WorkloadArtifactAccess::legacy(artifacts),
        }
    }

    fn connect(
        &self,
        context: &ExecutionContext,
        provider_instance_id: &str,
    ) -> Result<(SshTransport, crate::SshGuestTarget), WorkloadError> {
        let target = self
            .targets
            .resolve(context)
            .map_err(|_| WorkloadError::Unavailable)?;
        if target.provider_instance_id != provider_instance_id
            || target.compute_node_id != context.compute_node_id
        {
            return Err(WorkloadError::Rejected);
        }
        let transport = SshTransport::new(target.clone())?;
        Ok((transport, target))
    }

    fn connect_context(
        &self,
        context: &ExecutionContext,
        expected_provider_instance_hash: &str,
    ) -> Result<(SshTransport, crate::SshGuestTarget), WorkloadError> {
        let target = self
            .targets
            .resolve(context)
            .map_err(|_| WorkloadError::Unavailable)?;
        if target.compute_node_id != context.compute_node_id
            || !provider_identity_matches(
                &target.provider_instance_id,
                expected_provider_instance_hash,
            )
        {
            return Err(WorkloadError::Rejected);
        }
        let transport = SshTransport::new(target.clone())?;
        Ok((transport, target))
    }

    fn release_id(request: &GuestWorkloadRequest) -> String {
        let mut digest = Sha256::new();
        digest.update(b"sdkwork-vm-ssh-release:v1\0");
        digest.update(request.context.tenant_id.as_bytes());
        digest.update([0]);
        digest.update(request.context.compute_instance_id.as_bytes());
        digest.update([0]);
        digest.update(workload_scope_hash(
            request.context.tenant_id.as_str(),
            &request.artifact,
        ));
        digest.update([0]);
        digest.update(request.context.operation_id.as_bytes());
        digest.update([0]);
        digest.update(request.artifact.digest_sha256.as_bytes());
        hex::encode(digest.finalize())
    }

    async fn deadline(&self, context: &ExecutionContext) -> Result<Duration, WorkloadError> {
        remaining_time(context.deadline_unix_ms).await
    }

    fn verify_owned_target(
        &self,
        context: &ExecutionContext,
        provider_instance_id: &str,
    ) -> Result<(SshTransport, crate::SshGuestTarget), WorkloadError> {
        self.connect(context, provider_instance_id)
    }
}

#[async_trait]
impl<T> GuestWorkloadExecutor for SshGuestWorkloadExecutor<T>
where
    T: SshGuestTargetResolver + 'static,
{
    async fn install(
        &self,
        context: &ExecutionContext,
        request: &GuestWorkloadRequest,
    ) -> Result<WorkloadHandle, WorkloadError> {
        request.validate()?;
        if request.context != *context
            || context.provider_type != "libvirt"
            || request.artifact.format != WorkloadArtifactFormat::TarGz
        {
            return Err(WorkloadError::Unsupported);
        }

        let artifact = self
            .artifacts
            .resolve(
                context,
                &request.artifact,
                request.artifact_delegation.as_ref(),
            )
            .await?;
        let site = extract_static_site(&artifact.payload)?;
        let (transport, target) =
            self.verify_owned_target(context, &request.provider_instance_id)?;
        let release_id = Self::release_id(request);
        let paths = GuestReleasePaths::new(
            &target.deployment_root,
            &workload_scope_hash(&context.tenant_id, &request.artifact),
            &release_id,
            context.fencing_generation,
        )?;
        let deadline = self.deadline(context).await?;

        let prepare = fenced_command(
            &paths,
            context.fencing_generation,
            "set -eu; releases=$1; staging=$2; recovery=$3; stage=$4; release=$5; mkdir -p -- \"$releases\" \"$staging\" \"$recovery\"; if [ -L \"$release\" ]; then exit 76; elif [ -d \"$release\" ]; then exit 0; elif [ -e \"$release\" ]; then exit 76; fi; if [ -L \"$stage\" ]; then exit 76; elif [ ! -d \"$stage\" ]; then mkdir -m 700 -- \"$stage\"; fi",
            &[
                &paths.releases_root,
                &paths.staging_root,
                &paths.recovery_root,
                &paths.stage,
                &paths.release,
            ],
        );
        transport.run_ssh(&prepare?, deadline).await?;
        if transport
            .run_ssh(
                &format!(
                    "test -d {} && test ! -L {}",
                    shell_quote(&paths.release)?,
                    shell_quote(&paths.release)?
                ),
                deadline,
            )
            .await
            .is_err()
        {
            transport
                .upload_archive(&site, &paths.stage, deadline)
                .await?;
            let commit = fenced_command(
                &paths,
                context.fencing_generation,
                "set -eu; stage=$1; release=$2; if [ -L \"$stage\" ] || [ ! -d \"$stage\" ]; then exit 76; fi; if [ -L \"$release\" ]; then exit 76; elif [ -d \"$release\" ]; then exit 0; elif [ -e \"$release\" ]; then exit 76; fi; test -f \"$stage/index.html\"; if find \"$stage\" -type l -print -quit | grep -q .; then exit 76; fi; find \"$stage\" -type d -exec chmod 0755 {} +; find \"$stage\" -type f -exec chmod 0644 {} +; mv -- \"$stage\" \"$release\"",
                &[&paths.stage, &paths.release],
            );
            transport.run_ssh(&commit?, deadline).await?;
        }

        workload_handle(
            request,
            &target.provider_instance_id,
            &workload_scope_hash(&context.tenant_id, &request.artifact),
            &release_id,
        )
    }

    async fn start(
        &self,
        context: &ExecutionContext,
        handle: &WorkloadHandle,
    ) -> Result<(), WorkloadError> {
        context.validate()?;
        require_libvirt_profile(context)?;
        let (provider_instance_hash, scope_hash, release_id) =
            release_id_from_handle(context, handle)?;
        let (transport, target) = self.connect_context(context, provider_instance_hash)?;
        let paths = GuestReleasePaths::new(
            &target.deployment_root,
            scope_hash,
            release_id,
            context.fencing_generation,
        )?;
        let command = fenced_command(
            &paths,
            context.fencing_generation,
            "set -eu; release=$1; current=$2; backup=$3; releases=$4; next=$5; if [ -L \"$release\" ] || [ ! -d \"$release\" ]; then exit 76; fi; test -f \"$release/index.html\"; if [ -L \"$backup\" ] || { [ -e \"$backup\" ] && [ ! -f \"$backup\" ]; }; then exit 76; fi; if [ -L \"$current\" ] && [ \"$(readlink -- \"$current\")\" = \"$release\" ]; then exit 0; fi; if [ -e \"$current\" ] && [ ! -L \"$current\" ]; then exit 76; fi; if [ ! -e \"$backup\" ]; then if [ -L \"$current\" ]; then previous=$(readlink -- \"$current\"); case \"$previous\" in \"$releases\"/*) ;; *) exit 76;; esac; printf '%s\\n' \"$previous\" > \"$backup.tmp\"; else : > \"$backup.tmp\"; fi; mv -n -- \"$backup.tmp\" \"$backup\"; rm -f -- \"$backup.tmp\"; fi; if [ -e \"$next\" ] || [ -L \"$next\" ]; then if [ ! -L \"$next\" ] || [ \"$(readlink -- \"$next\")\" != \"$release\" ]; then exit 76; fi; else ln -s -- \"$release\" \"$next\"; fi; mv -Tf -- \"$next\" \"$current\"",
            &[
                &paths.release,
                &paths.current,
                &paths.previous_target,
                &paths.releases_root,
                &paths.next_current,
            ],
        );
        transport
            .run_ssh(&command?, self.deadline(context).await?)
            .await
    }

    async fn health(
        &self,
        context: &ExecutionContext,
        handle: &WorkloadHandle,
    ) -> Result<(), WorkloadError> {
        context.validate()?;
        require_libvirt_profile(context)?;
        let (provider_instance_hash, scope_hash, release_id) =
            release_id_from_handle(context, handle)?;
        let (transport, target) = self.connect_context(context, provider_instance_hash)?;
        let paths = GuestReleasePaths::new(
            &target.deployment_root,
            scope_hash,
            release_id,
            context.fencing_generation,
        )?;
        let command = format!(
            "test -L {} && test \"$(readlink {})\" = {} && test -d {} && test ! -L {} && test -s {}/index.html",
            shell_quote(&paths.current)?,
            shell_quote(&paths.current)?,
            shell_quote(&paths.release)?,
            shell_quote(&paths.release)?,
            shell_quote(&paths.release)?,
            shell_quote(&paths.current)?,
        );
        transport
            .run_ssh(&command, self.deadline(context).await?)
            .await
    }

    async fn rollback(
        &self,
        context: &ExecutionContext,
        handle: &WorkloadHandle,
    ) -> Result<(), WorkloadError> {
        context.validate()?;
        require_libvirt_profile(context)?;
        let (provider_instance_hash, scope_hash, release_id) =
            release_id_from_handle(context, handle)?;
        let (transport, target) = self.connect_context(context, provider_instance_hash)?;
        let paths = GuestReleasePaths::new(
            &target.deployment_root,
            scope_hash,
            release_id,
            context.fencing_generation,
        )?;
        let command = fenced_command(
            &paths,
            context.fencing_generation,
            "set -eu; current=$1; release=$2; backup=$3; releases=$4; next=$5; if [ -L \"$backup\" ] || { [ -e \"$backup\" ] && [ ! -f \"$backup\" ]; }; then exit 76; fi; if [ -L \"$current\" ] && [ \"$(readlink -- \"$current\")\" = \"$release\" ]; then previous=$(cat -- \"$backup\"); if [ -n \"$previous\" ]; then case \"$previous\" in \"$releases\"/*) ;; *) exit 76;; esac; test -d \"$previous\"; if [ -e \"$next\" ] || [ -L \"$next\" ]; then if [ ! -L \"$next\" ] || [ \"$(readlink -- \"$next\")\" != \"$previous\" ]; then exit 76; fi; else ln -s -- \"$previous\" \"$next\"; fi; mv -Tf -- \"$next\" \"$current\"; else rm -f -- \"$current\"; fi; fi",
            &[
                &paths.current,
                &paths.release,
                &paths.previous_target,
                &paths.releases_root,
                &paths.next_current,
            ],
        );
        transport
            .run_ssh(&command?, self.deadline(context).await?)
            .await
    }

    async fn reconcile(
        &self,
        context: &ExecutionContext,
        request: &GuestWorkloadRequest,
        expired_record: &WorkloadExecutionRecord,
    ) -> Result<WorkloadReconciliationOutcome, WorkloadError> {
        request.validate()?;
        if request.context != *context
            || request
                .validate_retry_against(&expired_record.request)
                .is_err()
            || request.provider_instance_id != expired_record.request.provider_instance_id
            || context.fencing_generation <= expired_record.request.context.fencing_generation
            || context.provider_type != "libvirt"
        {
            return Ok(WorkloadReconciliationOutcome::Unknown);
        }
        let (transport, target) =
            self.verify_owned_target(context, &request.provider_instance_id)?;
        let paths = GuestReleasePaths::new(
            &target.deployment_root,
            &workload_scope_hash(&context.tenant_id, &request.artifact),
            &Self::release_id(request),
            context.fencing_generation,
        )?;
        let command = fenced_command(
            &paths,
            context.fencing_generation,
            "set -eu; release=$1; stage=$2; current=$3; if [ -e \"$release\" ] || [ -L \"$release\" ] || [ -e \"$stage\" ] || [ -L \"$stage\" ]; then printf present; elif [ -L \"$current\" ] && [ \"$(readlink -- \"$current\")\" = \"$release\" ]; then printf present; else printf absent; fi",
            &[&paths.release, &paths.stage, &paths.current],
        );
        match transport
            .run_ssh_output(&command?, self.deadline(context).await?)
            .await
        {
            Ok(output) if output.trim() == "present" => {
                Ok(WorkloadReconciliationOutcome::WorkloadPresent)
            }
            Ok(output) if output.trim() == "absent" => {
                Ok(WorkloadReconciliationOutcome::SafeToRetry)
            }
            _ => Ok(WorkloadReconciliationOutcome::Unknown),
        }
    }
}

struct GuestReleasePaths {
    releases_root: String,
    staging_root: String,
    recovery_root: String,
    release: String,
    stage: String,
    previous_target: String,
    current: String,
    next_current: String,
    fence_state: String,
    lock_file: String,
}

impl GuestReleasePaths {
    fn new(
        root: &str,
        scope_hash: &str,
        release_id: &str,
        generation: i64,
    ) -> Result<Self, WorkloadError> {
        if !valid_release_id(release_id)
            || !valid_scope_hash(scope_hash)
            || !safe_absolute_root(root)
            || generation < 0
        {
            return Err(WorkloadError::InvalidRequest);
        }
        let workload_root = format!("{root}/workloads/{scope_hash}");
        let releases_root = format!("{workload_root}/releases");
        let staging_root = format!("{workload_root}/staging");
        let recovery_root = format!("{workload_root}/recovery");
        let fence_state = format!("{workload_root}/.sdkwork-vm-fencing-generation");
        let lock_file = format!("{workload_root}/.sdkwork-vm-fencing-lock");
        Ok(Self {
            release: format!("{releases_root}/{release_id}"),
            stage: format!("{staging_root}/{release_id}.{generation}"),
            previous_target: format!("{recovery_root}/{release_id}.previous"),
            current: format!("{workload_root}/current"),
            next_current: format!("{workload_root}/current.next.{release_id}.{generation}"),
            releases_root,
            staging_root,
            recovery_root,
            fence_state,
            lock_file,
        })
    }
}

const FENCE_WRAPPER: &str = "set -eu; generation=$1; state_file=$2; lock_file=$3; shift 3; lock_dir=$(dirname -- \"$lock_file\"); workload_parent=$(dirname -- \"$lock_dir\"); root_dir=$(dirname -- \"$workload_parent\"); test -d \"$root_dir\"; test ! -L \"$root_dir\"; test ! -L \"$workload_parent\"; mkdir -p -- \"$lock_dir\"; test ! -L \"$lock_dir\"; test ! -L \"$lock_file\"; test ! -L \"$state_file\"; exec 9>\"$lock_file\"; flock -x 9; current=0; if [ -e \"$state_file\" ] && [ ! -f \"$state_file\" ]; then exit 74; fi; if [ -f \"$state_file\" ]; then IFS= read -r current < \"$state_file\"; fi; case \"$current\" in ''|*[!0-9]*) exit 74;; esac; if [ \"$current\" -gt \"$generation\" ]; then exit 75; fi; if [ \"$generation\" -gt \"$current\" ]; then tmp=\"$state_file.tmp.$generation\"; test ! -L \"$tmp\"; printf '%s\\n' \"$generation\" > \"$tmp\"; mv -f -- \"$tmp\" \"$state_file\"; fi; exec \"$@\"";

fn fenced_command(
    paths: &GuestReleasePaths,
    generation: i64,
    action: &str,
    action_args: &[&str],
) -> Result<String, WorkloadError> {
    if generation < 0 {
        return Err(WorkloadError::InvalidRequest);
    }
    let mut command = format!(
        "sh -c {} sh {} {} {} sh -c {} sh",
        shell_quote(FENCE_WRAPPER)?,
        generation,
        shell_quote(&paths.fence_state)?,
        shell_quote(&paths.lock_file)?,
        shell_quote(action)?,
    );
    for argument in action_args {
        command.push(' ');
        command.push_str(&shell_quote(argument)?);
    }
    Ok(command)
}

fn workload_handle(
    request: &GuestWorkloadRequest,
    provider_instance_id: &str,
    scope_hash: &str,
    release_id: &str,
) -> Result<WorkloadHandle, WorkloadError> {
    if !valid_scope_hash(scope_hash)
        || !valid_release_id(release_id)
        || !valid_provider_instance_id(provider_instance_id)
    {
        return Err(WorkloadError::InvalidRequest);
    }
    WorkloadHandle::new(format!(
        "ssh-static-v2:{}:{scope_hash}:{}:{}:{release_id}",
        short_hash(provider_instance_id),
        short_hash(&request.context.compute_instance_id),
        short_hash(&request.context.operation_id),
    ))
}

fn release_id_from_handle<'a>(
    context: &ExecutionContext,
    handle: &'a WorkloadHandle,
) -> Result<(&'a str, &'a str, &'a str), WorkloadError> {
    let parts: Vec<&str> = handle.as_str().split(':').collect();
    if parts.len() != 6
        || parts[0] != "ssh-static-v2"
        || !valid_scope_hash(parts[1])
        || !valid_scope_hash(parts[2])
        || parts[3] != short_hash(&context.compute_instance_id)
        || parts[4] != short_hash(&context.operation_id)
        || !valid_release_id(parts[5])
    {
        return Err(WorkloadError::InvalidRequest);
    }
    Ok((parts[1], parts[2], parts[5]))
}

fn provider_identity_matches(provider_instance_id: &str, expected_hash: &str) -> bool {
    valid_provider_instance_id(provider_instance_id)
        && expected_hash.len() == 24
        && expected_hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        && short_hash(provider_instance_id) == expected_hash
}

fn valid_provider_instance_id(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 256
        && !value.bytes().any(|byte| byte.is_ascii_control())
}

fn short_hash(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))[..24].to_owned()
}

fn workload_scope_hash(
    tenant_id: &str,
    artifact: &sdkwork_vm_workload_service::WorkloadArtifact,
) -> String {
    let mut digest = Sha256::new();
    digest.update(b"sdkwork-vm-ssh-workload-scope:v1\0");
    digest.update(tenant_id.as_bytes());
    digest.update([0]);
    digest.update(artifact.app_id.as_bytes());
    digest.update([0]);
    digest.update(artifact.platform_target_id.as_bytes());
    hex::encode(digest.finalize())[..24].to_owned()
}

fn require_libvirt_profile(context: &ExecutionContext) -> Result<(), WorkloadError> {
    if context.provider_type == "libvirt" {
        Ok(())
    } else {
        Err(WorkloadError::Unsupported)
    }
}

fn valid_release_id(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_scope_hash(value: &str) -> bool {
    value.len() == 24 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn safe_absolute_root(value: &str) -> bool {
    value.starts_with('/')
        && value != "/"
        && value.len() <= 512
        && value.split('/').skip(1).all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        })
}

fn shell_quote(value: &str) -> Result<String, WorkloadError> {
    if value.is_empty() || value.bytes().any(|byte| byte.is_ascii_control()) {
        return Err(WorkloadError::InvalidRequest);
    }
    Ok(format!("'{}'", value.replace('\'', "'\\''")))
}

#[cfg(test)]
mod tests {
    use super::{
        GuestReleasePaths, fenced_command, provider_identity_matches, release_id_from_handle,
        safe_absolute_root, shell_quote, short_hash, workload_handle, workload_scope_hash,
    };
    use sdkwork_vm_workload_service::{WorkloadError, WorkloadHandle};

    #[test]
    fn release_paths_are_generated_under_an_absolute_managed_root() {
        let paths = GuestReleasePaths::new(
            "/var/lib/sdkwork/workloads",
            &"b".repeat(24),
            &"a".repeat(64),
            7,
        );
        assert!(paths.is_ok());
        assert!(
            GuestReleasePaths::new("/var/lib/../etc", &"b".repeat(24), &"a".repeat(64), 7).is_err()
        );
        assert!(
            GuestReleasePaths::new("relative/path", &"b".repeat(24), &"a".repeat(64), 7).is_err()
        );
        assert!(
            GuestReleasePaths::new(
                "/var/lib/sdkwork/workloads",
                &"b".repeat(24),
                &"a".repeat(64),
                -1
            )
            .is_err()
        );
    }

    #[test]
    fn shell_arguments_are_quoted_and_control_bytes_are_rejected() {
        assert_eq!(
            shell_quote("/srv/site/releases/a b"),
            Ok("'/srv/site/releases/a b'".to_owned())
        );
        assert_eq!(
            shell_quote("/srv/site\nevil"),
            Err(WorkloadError::InvalidRequest)
        );
        assert!(safe_absolute_root("/srv/guest"));
        assert!(!safe_absolute_root("/srv/../etc"));
    }

    #[test]
    fn generation_scopes_stage_paths_and_fenced_commands() {
        let release_id = "a".repeat(64);
        let old = GuestReleasePaths::new(
            "/var/lib/sdkwork/workloads",
            &"b".repeat(24),
            &release_id,
            7,
        );
        let new = GuestReleasePaths::new(
            "/var/lib/sdkwork/workloads",
            &"b".repeat(24),
            &release_id,
            8,
        );
        assert!(old.is_ok() && new.is_ok());
        let (Ok(old), Ok(new)) = (old, new) else {
            return;
        };
        assert_ne!(old.stage, new.stage);
        assert_eq!(old.release, new.release);
        let command = fenced_command(&new, 8, "true", &[]);
        assert!(command.is_ok());
        assert!(command.is_ok_and(|value| value.contains("flock -x 9") && value.contains('8')));
    }

    #[test]
    fn workload_handles_are_bound_to_the_compute_instance_and_operation() {
        let request = request();
        let handle = workload_handle(
            &request,
            &request.provider_instance_id,
            &"b".repeat(24),
            &"a".repeat(64),
        );
        assert!(handle.is_ok());
        let Ok(handle) = handle else { return };
        let binding = release_id_from_handle(&request.context, &handle);
        assert!(binding.is_ok());
        let provider_hash = short_hash(&request.provider_instance_id);
        assert_eq!(binding.map(|value| value.0), Ok(provider_hash.as_str()));
        assert!(provider_identity_matches(
            &request.provider_instance_id,
            provider_hash.as_str()
        ));
        assert!(!provider_identity_matches(
            "provider-instance-substituted",
            provider_hash.as_str()
        ));
        let mut other_context = request.context.clone();
        other_context.operation_id.push_str("-other");
        assert!(release_id_from_handle(&other_context, &handle).is_err());
        let old_format = WorkloadHandle::new(format!(
            "ssh-static-v1:{}:{}:{}:{}",
            "b".repeat(24),
            short_hash(&request.context.compute_instance_id),
            short_hash(&request.context.operation_id),
            "a".repeat(64)
        ));
        assert!(
            old_format.is_ok_and(|old| release_id_from_handle(&request.context, &old).is_err())
        );
    }

    #[test]
    fn workload_root_hash_isolated_by_tenant_app_and_platform_target() {
        let request = request();
        let tenant_scope = workload_scope_hash("tenant-2", &request.artifact);
        let app_scope = {
            let mut artifact = request.artifact.clone();
            artifact.app_id.push_str("-other");
            workload_scope_hash(&request.context.tenant_id, &artifact)
        };
        let target_scope = {
            let mut artifact = request.artifact.clone();
            artifact.platform_target_id.push_str("-other");
            workload_scope_hash(&request.context.tenant_id, &artifact)
        };
        let original_scope = workload_scope_hash(&request.context.tenant_id, &request.artifact);
        assert_ne!(tenant_scope, original_scope);
        assert_ne!(app_scope, original_scope);
        assert_ne!(target_scope, original_scope);
    }

    fn request() -> sdkwork_vm_workload_service::GuestWorkloadRequest {
        use sdkwork_vm_workload_service::{
            ExecutionContext, GuestWorkloadRequest, RollbackPolicy, WorkloadArtifact,
            WorkloadArtifactFormat,
        };
        GuestWorkloadRequest {
            context: ExecutionContext {
                tenant_id: "tenant-1".to_owned(),
                subject_id: "subject-1".to_owned(),
                project_id: Some("project-1".to_owned()),
                compute_instance_id: "instance-1".to_owned(),
                compute_node_id: "node-1".to_owned(),
                provider_type: "libvirt".to_owned(),
                compute_task_id: "task-1".to_owned(),
                compute_create_operation_id: None,
                operation_id: "operation-1".to_owned(),
                idempotency_key: "idem-1".to_owned(),
                fencing_generation: 1,
                correlation_id: "trace-1".to_owned(),
                deadline_unix_ms: 1_900_000_000_000,
            },
            artifact: WorkloadArtifact {
                app_id: "app-1".to_owned(),
                platform_target_id: "target-1".to_owned(),
                deployment_id: "deployment-1".to_owned(),
                release_id: "release-1".to_owned(),
                package_id: "package-1".to_owned(),
                drive_node_id: "drive-node-1".to_owned(),
                drive_node_version_id: Some("drive-version-1".to_owned()),
                format: WorkloadArtifactFormat::TarGz,
                digest_sha256: "a".repeat(64),
                manifest_sha256: None,
            },
            artifact_delegation: None,
            provider_instance_id: "provider-instance-1".to_owned(),
            rollback_policy: RollbackPolicy::OnFailure,
        }
    }
}
