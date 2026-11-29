use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
/// An operation that a runtime provider may advertise.
pub enum Capability {
    /// Create a runtime instance.
    Create,
    /// Import an existing runtime instance.
    Import,
    /// Create an independent copy of an instance.
    Clone,
    /// Create a snapshot-backed branch of an instance.
    Fork,
    /// Read an instance's provider-observed state.
    Inspect,
    /// Start a stopped instance.
    Start,
    /// Gracefully stop a running instance.
    Stop,
    /// Restart an instance.
    Restart,
    /// Force-reset an instance.
    Reset,
    /// Delete an instance from its runtime provider.
    Delete,
    /// Pause an instance while preserving its memory.
    Pause,
    /// Resume a paused instance.
    Resume,
    /// Suspend an instance to persistent storage.
    Suspend,
    /// Wake a suspended instance.
    Wake,
    /// Change an instance's CPU allocation.
    ResizeCpu,
    /// Change an instance's memory allocation.
    ResizeMemory,
    /// Change an instance's disk allocation.
    ResizeDisk,
    /// Reconfigure provider-specific settings.
    Reconfigure,
    /// Capture a disk-only snapshot.
    SnapshotDisk,
    /// Capture a memory-and-disk snapshot.
    SnapshotMemory,
    /// Restore a snapshot to an instance.
    RestoreSnapshot,
    /// Save an instance's execution checkpoint.
    Checkpoint,
    /// Restore an execution checkpoint.
    Rollback,
    /// Migrate a live instance between hosts.
    LiveMigration,
    /// Open the provider's instance console.
    Console,
    /// Execute a process inside an instance.
    Exec,
    /// Transfer files to or from an instance.
    FileTransfer,
    /// Read provider-level runtime metrics.
    Metrics,
    /// Apply a network policy to an instance.
    NetworkPolicy,
    /// Attach a physical GPU to an instance.
    GpuPassthrough,
    /// Communicate with an in-instance guest agent.
    GuestAgent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
/// Describes the provider's implementation level for a capability.
pub enum CapabilityLevel {
    /// Implements the declared operation within its documented limits.
    Standard,
    /// Implements the operation with documented restrictions.
    Constrained,
    /// Does not implement the operation.
    Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// Runtime conditions and limitations for one provider operation.
pub struct CapabilityDescriptor {
    /// Whether the provider implements this operation.
    pub supported: bool,
    /// Version of the provider contract that implements this operation.
    pub version: Option<String>,
    /// Completeness level reported to API and scheduling consumers.
    pub level: CapabilityLevel,
    /// Provider parameter names and supported value ranges.
    pub parameter_limits: BTreeMap<String, String>,
    /// Conditions that must hold before invoking this operation.
    pub applicable_conditions: Vec<String>,
    /// Runtime features or versions required by this operation.
    pub runtime_requirements: Vec<String>,
    /// Known semantic limits of this operation.
    pub limitations: Vec<String>,
    /// Reasons the provider may reject this operation.
    pub failure_reasons: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// Versioned capabilities advertised by one runtime provider.
pub struct CapabilityMatrix {
    /// Stable runtime provider identifier.
    pub provider_type: String,
    /// Runtime API version against which the provider was implemented.
    pub api_version: String,
    /// Descriptors indexed by operation.
    pub capabilities: BTreeMap<Capability, CapabilityDescriptor>,
}

impl CapabilityMatrix {
    /// Builds a capability matrix from authored provider descriptors.
    #[must_use]
    pub fn new(
        provider_type: impl Into<String>,
        api_version: impl Into<String>,
        capabilities: impl IntoIterator<Item = (Capability, CapabilityDescriptor)>,
    ) -> Self {
        Self {
            provider_type: provider_type.into(),
            api_version: api_version.into(),
            capabilities: capabilities.into_iter().collect(),
        }
    }

    /// Returns the descriptor for one operation when it was reported.
    #[must_use]
    pub fn get(&self, capability: Capability) -> Option<&CapabilityDescriptor> {
        self.capabilities.get(&capability)
    }
}
