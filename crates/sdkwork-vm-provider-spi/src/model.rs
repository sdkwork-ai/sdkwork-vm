use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ProviderError;

/// Authorized Compute operation metadata passed to a runtime adapter.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeRequestContext {
    /// Compute-owned instance identity selected for this operation.
    pub compute_instance_id: String,
    /// Compute-owned node identity selected for this operation.
    pub compute_node_id: String,
    /// Tenant owning the Compute instance.
    pub tenant_id: String,
    /// Authenticated caller that authorized the operation.
    pub subject_id: String,
    /// Optional project scope selected by Compute authorization.
    pub project_id: Option<String>,
    /// End-to-end trace correlation identifier.
    pub correlation_id: String,
    /// Durable task identifier assigned by Compute.
    pub task_id: String,
    /// Stable operation identifier reused for retries.
    pub operation_id: String,
    /// Opaque idempotency token reused for retries.
    pub idempotency_key: String,
    /// Monotonically increasing Compute fencing generation.
    pub fencing_generation: i64,
    /// Absolute operation deadline as Unix milliseconds.
    pub deadline_unix_ms: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// Validated inputs required to create a runtime instance.
pub struct CreateInstanceRequest {
    /// Provider-visible runtime name.
    pub name: String,
    /// Immutable image reference pinned to a sha256 digest.
    pub image: String,
    /// Arguments passed to the image's configured entrypoint.
    pub command: Vec<String>,
    /// Requested CPU capacity in millicores.
    pub cpu_millis: u32,
    /// Requested memory capacity in bytes.
    pub memory_bytes: u64,
    /// Optional root disk capacity in bytes.
    #[serde(default)]
    pub disk_bytes: Option<u64>,
    /// Non-sensitive labels outside the reserved SDKWORK namespace.
    pub labels: BTreeMap<String, String>,
}

impl CreateInstanceRequest {
    /// Validates resource bounds and fields before a request reaches a provider.
    ///
    /// # Errors
    ///
    /// Returns a sanitized validation error when an input exceeds supported bounds.
    pub fn validate(&self) -> Result<(), ProviderError> {
        if !valid_name(&self.name) {
            return Err(ProviderError::InvalidName);
        }

        if !immutable_image_reference(&self.image) {
            return Err(ProviderError::InvalidImage);
        }

        if !(1..=256_000).contains(&self.cpu_millis) {
            return Err(ProviderError::InvalidCpuLimit);
        }

        if !(4 * 1024 * 1024..=1_u64 << 40).contains(&self.memory_bytes) {
            return Err(ProviderError::InvalidMemoryLimit);
        }

        if self
            .disk_bytes
            .is_some_and(|bytes| !(64 * 1024 * 1024..=16_u64 << 40).contains(&bytes))
        {
            return Err(ProviderError::InvalidDiskLimit);
        }

        let command_size = self.command.iter().try_fold(0_usize, |size, item| {
            if item.contains('\0') || item.len() > 4096 {
                return None;
            }

            size.checked_add(item.len())
        });

        if self.command.len() > 128 || !matches!(command_size, Some(size) if size <= 32768) {
            return Err(ProviderError::InvalidCommand);
        }

        if self.labels.len() > 32
            || self.labels.iter().any(|(key, value)| {
                key.is_empty()
                    || key.len() > 128
                    || value.len() > 1024
                    || key.contains('\0')
                    || value.contains('\0')
                    || key.starts_with("io.sdkwork.vm.")
            })
        {
            return Err(ProviderError::InvalidLabels);
        }

        Ok(())
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
/// An opaque identifier assigned by a runtime provider.
pub struct RuntimeInstanceId(String);

impl RuntimeInstanceId {
    /// Constructs an identifier returned by a runtime provider.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderError::InvalidResponse`] when the identifier is empty or too long.
    pub fn new(value: impl Into<String>) -> Result<Self, ProviderError> {
        let value = value.into();
        if value.trim().is_empty() || value.len() > 256 {
            return Err(ProviderError::InvalidResponse);
        }
        Ok(Self(value))
    }

    /// Returns the identifier without interpreting its contents.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
/// A normalized observation of a provider instance's current state.
pub enum RuntimeInstanceState {
    /// Created but not yet started.
    Created,
    /// Executing in the runtime provider.
    Running,
    /// Paused while retaining runtime memory.
    Paused,
    /// Restarting inside the runtime provider.
    Restarting,
    /// Being removed by the runtime provider.
    Removing,
    /// Stopped after process exit.
    Exited,
    /// In an unrecoverable runtime error state.
    Dead,
    /// Provider state could not be normalized.
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// Provider-observed identity and state without Compute master-record fields.
pub struct RuntimeInstance {
    /// Opaque provider identifier.
    pub id: RuntimeInstanceId,
    /// Provider-visible runtime name.
    pub name: String,
    /// Image reference reported by the provider.
    pub image: String,
    /// Normalized observed state.
    pub state: RuntimeInstanceState,
    /// Runtime labels returned by the provider for ownership verification.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
}

fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 63
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.'))
}

fn immutable_image_reference(image: &str) -> bool {
    let Some((repository, digest)) = image.rsplit_once("@sha256:") else {
        return false;
    };

    !repository.is_empty()
        && repository
            .bytes()
            .all(|byte| !byte.is_ascii_whitespace() && !byte.is_ascii_control())
        && digest.len() == 64
        && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::CreateInstanceRequest;
    use crate::ProviderError;

    fn valid_request() -> CreateInstanceRequest {
        CreateInstanceRequest {
            name: "worker-01".to_owned(),
            image: format!("registry.example/worker@sha256:{}", "a".repeat(64)),
            command: vec!["worker".to_owned()],
            cpu_millis: 1000,
            memory_bytes: 64 * 1024 * 1024,
            disk_bytes: None,
            labels: BTreeMap::new(),
        }
    }

    #[test]
    fn accepts_valid_immutable_runtime_request() {
        assert_eq!(valid_request().validate(), Ok(()));
    }

    #[test]
    fn rejects_mutable_image_tags() {
        let mut request = valid_request();
        request.image = "registry.example/worker:latest".to_owned();

        assert_eq!(request.validate(), Err(ProviderError::InvalidImage));
    }

    #[test]
    fn rejects_reserved_provider_labels() {
        let mut request = valid_request();
        request
            .labels
            .insert("io.sdkwork.vm.owner".to_owned(), "caller".to_owned());

        assert_eq!(request.validate(), Err(ProviderError::InvalidLabels));
    }

    #[test]
    fn rejects_non_positive_resource_limits() {
        let mut request = valid_request();
        request.cpu_millis = 0;
        assert_eq!(request.validate(), Err(ProviderError::InvalidCpuLimit));

        let mut request = valid_request();
        request.memory_bytes = 0;
        assert_eq!(request.validate(), Err(ProviderError::InvalidMemoryLimit));
    }
}
