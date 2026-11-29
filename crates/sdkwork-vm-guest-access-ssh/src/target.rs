use std::{fmt, path::PathBuf};

use sdkwork_vm_workload_service::ExecutionContext;

/// SSH/SFTP connection resolved for one already authorized Compute instance.
///
/// `identity_file` is a protected node-local secret reference materialized by
/// the host secret manager. This value never contains private key contents.
#[derive(Clone)]
pub struct SshGuestTarget {
    /// Guest/provider instance identity expected from the upstream Compute mapping.
    pub provider_instance_id: String,
    /// Compute node selected for this target.
    pub compute_node_id: String,
    /// DNS name or IP address authorized by the node profile.
    pub host: String,
    /// SSH service port.
    pub port: u16,
    /// Guest account with least-privilege deployment access.
    pub username: String,
    /// SSH host public-key algorithm such as `ssh-ed25519`.
    pub host_key_type: String,
    /// Base64-encoded SSH host public-key blob pinned by the node profile.
    pub host_key_base64: String,
    /// Protected identity file path supplied by the host secret manager.
    pub identity_file: PathBuf,
    /// Guest-local root dedicated to SDKWORK-managed static releases.
    pub deployment_root: String,
}

impl fmt::Debug for SshGuestTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SshGuestTarget")
            .field("provider_instance_id", &self.provider_instance_id)
            .field("compute_node_id", &self.compute_node_id)
            .field("host", &"<redacted>")
            .field("port", &self.port)
            .field("username", &self.username)
            .field("host_key_type", &self.host_key_type)
            .field("host_key_base64", &"<redacted>")
            .field("identity_file", &"<secret-reference>")
            .field("deployment_root", &self.deployment_root)
            .finish()
    }
}

/// Resolves an explicitly configured SSH target for the Compute-selected instance.
pub trait SshGuestTargetResolver: Send + Sync {
    /// Resolves the provider identity and protected SSH profile for this operation.
    ///
    /// # Errors
    ///
    /// Returns `SshGuestTargetError` when the Compute node has no approved SSH
    /// profile or its protected key reference cannot be resolved.
    fn resolve(&self, context: &ExecutionContext) -> Result<SshGuestTarget, SshGuestTargetError>;
}

/// Sanitized failure resolving a node-scoped Guest access profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SshGuestTargetError;
