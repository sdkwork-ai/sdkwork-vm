use std::{
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use tempfile::{NamedTempFile, TempDir};
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

use crate::{archive::StaticSiteArchive, target::SshGuestTarget};

use sdkwork_vm_workload_service::WorkloadError;

pub(crate) struct SshTransport {
    target: SshGuestTarget,
    known_hosts: NamedTempFile,
}

impl SshTransport {
    pub(crate) fn new(target: SshGuestTarget) -> Result<Self, WorkloadError> {
        validate_target(&target)?;
        if !identity_file_is_protected(&target.identity_file) {
            return Err(WorkloadError::Unavailable);
        }
        let mut known_hosts = NamedTempFile::new().map_err(|_| WorkloadError::Unavailable)?;
        let host_marker = if target.host.contains(':') {
            format!("[{}]:{}", target.host, target.port)
        } else if target.port == 22 {
            target.host.clone()
        } else {
            format!("[{}]:{}", target.host, target.port)
        };
        writeln!(
            known_hosts,
            "{host_marker} {} {}",
            target.host_key_type, target.host_key_base64
        )
        .map_err(|_| WorkloadError::Unavailable)?;
        known_hosts
            .flush()
            .map_err(|_| WorkloadError::Unavailable)?;
        Ok(Self {
            target,
            known_hosts,
        })
    }

    pub(crate) async fn run_ssh(
        &self,
        command: &str,
        timeout_duration: Duration,
    ) -> Result<(), WorkloadError> {
        let mut process = ssh_command(&self.target, self.known_hosts.path());
        process
            .arg(command)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        self.run_status(process, timeout_duration).await
    }

    pub(crate) async fn run_ssh_output(
        &self,
        command: &str,
        timeout_duration: Duration,
    ) -> Result<String, WorkloadError> {
        let mut process = ssh_command(&self.target, self.known_hosts.path());
        process
            .arg(command)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = process.spawn().map_err(|_| WorkloadError::Unavailable)?;
        let output = timeout(timeout_duration, async {
            let stdout = child.stdout.as_mut().ok_or(WorkloadError::Unavailable)?;
            let mut bytes = Vec::new();
            stdout
                .take(4097)
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| WorkloadError::Unavailable)?;
            if bytes.len() > 4096 {
                return Err(WorkloadError::Unavailable);
            }
            let status = child.wait().await.map_err(|_| WorkloadError::Unavailable)?;
            if !status.success() {
                return Err(WorkloadError::Rejected);
            }
            String::from_utf8(bytes).map_err(|_| WorkloadError::Unavailable)
        })
        .await
        .map_err(|_| WorkloadError::OutcomeUnknown)??;
        Ok(output.trim().to_owned())
    }

    pub(crate) async fn upload_archive(
        &self,
        archive: &StaticSiteArchive,
        remote_stage: &str,
        timeout_duration: Duration,
    ) -> Result<(), WorkloadError> {
        let temp = TempDir::new().map_err(|_| WorkloadError::Unavailable)?;
        let mut batch = String::new();
        for directory in &archive.directories {
            batch.push_str("-mkdir ");
            batch.push_str(&sftp_quote(&format!("{remote_stage}/{directory}"))?);
            batch.push('\n');
        }
        for (relative_path, bytes) in &archive.files {
            let local_path = write_local_file(temp.path(), relative_path, bytes)?;
            batch.push_str("put ");
            batch.push_str(&sftp_quote(&local_path.to_string_lossy())?);
            batch.push(' ');
            batch.push_str(&sftp_quote(&format!("{remote_stage}/{relative_path}"))?);
            batch.push('\n');
        }

        let mut batch_file = NamedTempFile::new().map_err(|_| WorkloadError::Unavailable)?;
        batch_file
            .write_all(batch.as_bytes())
            .map_err(|_| WorkloadError::Unavailable)?;
        batch_file.flush().map_err(|_| WorkloadError::Unavailable)?;

        let mut process = sftp_command(&self.target, self.known_hosts.path());
        process
            .arg("-b")
            .arg(batch_file.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        self.run_status(process, timeout_duration).await
    }

    async fn run_status(
        &self,
        mut process: Command,
        timeout_duration: Duration,
    ) -> Result<(), WorkloadError> {
        process.kill_on_drop(true);
        let result = timeout(timeout_duration, process.status())
            .await
            .map_err(|_| WorkloadError::OutcomeUnknown)?
            .map_err(|_| WorkloadError::Unavailable)?;
        if result.success() {
            Ok(())
        } else {
            Err(WorkloadError::Rejected)
        }
    }
}

pub(crate) async fn remaining_time(deadline_unix_ms: i64) -> Result<Duration, WorkloadError> {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| WorkloadError::Unavailable)?
        .as_millis();
    let deadline_ms =
        u128::try_from(deadline_unix_ms).map_err(|_| WorkloadError::InvalidRequest)?;
    let remaining_ms = deadline_ms
        .checked_sub(now_ms)
        .filter(|value| *value > 0)
        .ok_or(WorkloadError::Unavailable)?;
    Ok(Duration::from_millis(
        u64::try_from(remaining_ms).unwrap_or(u64::MAX),
    ))
}

pub(crate) fn validate_target(target: &SshGuestTarget) -> Result<(), WorkloadError> {
    let host_valid = !target.host.is_empty()
        && target.host.len() <= 253
        && target.host.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b':' | b'[' | b']' | b'%')
        });
    let username_valid = !target.username.is_empty()
        && target.username.len() <= 64
        && target
            .username
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte));
    let key_type_valid = matches!(
        target.host_key_type.as_str(),
        "ssh-ed25519"
            | "ssh-rsa"
            | "ecdsa-sha2-nistp256"
            | "ecdsa-sha2-nistp384"
            | "ecdsa-sha2-nistp521"
    );
    let key_blob_valid = target.host_key_base64.len() >= 32
        && target.host_key_base64.len() <= 16 * 1024
        && target
            .host_key_base64
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte));
    let root_valid = target.deployment_root.starts_with('/')
        && target.deployment_root.len() <= 512
        && target.deployment_root.split('/').skip(1).all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        });
    let node_valid = !target.compute_node_id.trim().is_empty()
        && target.compute_node_id.len() <= 128
        && !target
            .compute_node_id
            .bytes()
            .any(|byte| byte.is_ascii_control());
    if !host_valid
        || !username_valid
        || !key_type_valid
        || !key_blob_valid
        || !root_valid
        || !node_valid
        || target.port == 0
        || target.provider_instance_id.is_empty()
        || target.provider_instance_id.len() > 256
        || target
            .provider_instance_id
            .bytes()
            .any(|byte| byte.is_ascii_control())
    {
        return Err(WorkloadError::InvalidRequest);
    }
    Ok(())
}

fn ssh_command(target: &SshGuestTarget, known_hosts: &Path) -> Command {
    let mut process = Command::new("ssh");
    process
        .arg("-F")
        .arg("none")
        .arg("-o")
        .arg("BatchMode=yes")
        .arg("-o")
        .arg("IdentitiesOnly=yes")
        .arg("-o")
        .arg("StrictHostKeyChecking=yes")
        .arg("-o")
        .arg("UserKnownHostsFile")
        .arg(known_hosts)
        .arg("-o")
        .arg("GlobalKnownHostsFile=none")
        .arg("-o")
        .arg("UpdateHostKeys=no")
        .arg("-o")
        .arg("ClearAllForwardings=yes")
        .arg("-o")
        .arg("RequestTTY=no")
        .arg("-i")
        .arg(&target.identity_file)
        .arg("-p")
        .arg(target.port.to_string())
        .arg(format!("{}@{}", target.username, target.host));
    process
}

fn sftp_command(target: &SshGuestTarget, known_hosts: &Path) -> Command {
    let mut process = Command::new("sftp");
    process
        .arg("-F")
        .arg("none")
        .arg("-o")
        .arg("BatchMode=yes")
        .arg("-o")
        .arg("IdentitiesOnly=yes")
        .arg("-o")
        .arg("StrictHostKeyChecking=yes")
        .arg("-o")
        .arg("UserKnownHostsFile")
        .arg(known_hosts)
        .arg("-o")
        .arg("GlobalKnownHostsFile=none")
        .arg("-o")
        .arg("UpdateHostKeys=no")
        .arg("-o")
        .arg("ClearAllForwardings=yes")
        .arg("-i")
        .arg(&target.identity_file)
        .arg("-P")
        .arg(target.port.to_string())
        .arg(format!("{}@{}", target.username, target.host));
    process
}

fn sftp_quote(value: &str) -> Result<String, WorkloadError> {
    if value.is_empty()
        || value
            .bytes()
            .any(|byte| byte.is_ascii_control() || byte == b'\n' || byte == b'\r')
    {
        return Err(WorkloadError::InvalidRequest);
    }
    Ok(format!(
        "\"{}\"",
        value.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

fn write_local_file(
    root: &Path,
    relative_path: &str,
    bytes: &[u8],
) -> Result<PathBuf, WorkloadError> {
    let destination = root.join(relative_path);
    let parent = destination.parent().ok_or(WorkloadError::InvalidRequest)?;
    std::fs::create_dir_all(parent).map_err(|_| WorkloadError::Unavailable)?;
    std::fs::write(&destination, bytes).map_err(|_| WorkloadError::Unavailable)?;
    Ok(destination)
}

fn identity_file_is_protected(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        return metadata.is_file() && metadata.permissions().mode() & 0o077 == 0;
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::{sftp_quote, validate_target};
    use crate::target::SshGuestTarget;
    use std::path::PathBuf;

    fn target() -> SshGuestTarget {
        SshGuestTarget {
            provider_instance_id: "provider-instance-1".to_owned(),
            compute_node_id: "node-1".to_owned(),
            host: "guest.example.internal".to_owned(),
            port: 22,
            username: "sdkwork".to_owned(),
            host_key_type: "ssh-ed25519".to_owned(),
            host_key_base64: "A".repeat(64),
            identity_file: PathBuf::from("/run/secrets/sdkwork-guest"),
            deployment_root: "/var/lib/sdkwork/workloads".to_owned(),
        }
    }

    #[test]
    fn requires_a_pinned_host_key_and_absolute_managed_root() {
        assert!(validate_target(&target()).is_ok());
        let mut unpinned = target();
        unpinned.host_key_base64.clear();
        assert!(validate_target(&unpinned).is_err());
        let mut unsafe_root = target();
        unsafe_root.deployment_root = "/var/lib/sdkwork/../etc".to_owned();
        assert!(validate_target(&unsafe_root).is_err());
    }

    #[test]
    fn sftp_batch_quotes_paths_and_rejects_command_injection() {
        assert_eq!(
            sftp_quote("/safe/a b.html"),
            Ok("\"/safe/a b.html\"".to_owned())
        );
        assert!(sftp_quote("/safe/file\nevil").is_err());
    }
}
