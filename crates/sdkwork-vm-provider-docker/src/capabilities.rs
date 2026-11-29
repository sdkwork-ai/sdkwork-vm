use std::collections::BTreeMap;

use sdkwork_vm_provider_spi::{
    Capability, CapabilityDescriptor, CapabilityLevel, CapabilityMatrix,
};

const PROVIDER_VERSION: &str = "1";
const DOCKER_API_VERSION: &str = "1.41 or newer";

pub(super) fn docker_capabilities() -> CapabilityMatrix {
    let operations = [
        (Capability::Create, "create"),
        (Capability::Inspect, "inspect"),
        (Capability::Start, "start"),
        (Capability::Stop, "stop"),
        (Capability::Restart, "restart"),
        (Capability::Delete, "delete"),
    ];

    let supported = operations
        .into_iter()
        .map(|(capability, operation)| (capability, supported(capability, operation)));

    let unavailable = [
        Capability::Import,
        Capability::Clone,
        Capability::Fork,
        Capability::Reset,
        Capability::Pause,
        Capability::Resume,
        Capability::Suspend,
        Capability::Wake,
        Capability::ResizeCpu,
        Capability::ResizeMemory,
        Capability::ResizeDisk,
        Capability::Reconfigure,
        Capability::SnapshotDisk,
        Capability::SnapshotMemory,
        Capability::RestoreSnapshot,
        Capability::Checkpoint,
        Capability::Rollback,
        Capability::LiveMigration,
        Capability::Console,
        Capability::Exec,
        Capability::FileTransfer,
        Capability::Metrics,
        Capability::NetworkPolicy,
        Capability::GpuPassthrough,
        Capability::GuestAgent,
    ]
    .into_iter()
    .map(|capability| (capability, unavailable()));

    CapabilityMatrix::new("docker", PROVIDER_VERSION, supported.chain(unavailable))
}

fn supported(capability: Capability, operation: &str) -> CapabilityDescriptor {
    let mut parameter_limits = BTreeMap::new();
    if operation == "create" {
        parameter_limits.insert("cpuMillis".to_owned(), "1..=256000".to_owned());
        parameter_limits.insert("memoryBytes".to_owned(), "4 MiB..=1 TiB".to_owned());
        parameter_limits.insert(
            "image".to_owned(),
            "sha256-pinned image reference".to_owned(),
        );
    }

    let applicable_conditions = if capability == Capability::Create {
        vec!["sha256-pinned image must exist in the local Docker Engine image store".to_owned()]
    } else {
        vec!["target instance must exist in the configured Docker Engine".to_owned()]
    };

    let limitations = if capability == Capability::Delete {
        vec![
            "Running containers are stopped gracefully before removal".to_owned(),
            "Attached volumes are preserved".to_owned(),
            "Provider calls act on Docker container IDs and do not own Compute records".to_owned(),
        ]
    } else {
        vec!["Provider calls act on Docker container IDs and do not own Compute records".to_owned()]
    };

    CapabilityDescriptor {
        supported: true,
        version: Some(PROVIDER_VERSION.to_owned()),
        level: CapabilityLevel::Constrained,
        parameter_limits,
        applicable_conditions,
        runtime_requirements: vec![format!("Docker Engine API {DOCKER_API_VERSION}")],
        limitations,
        failure_reasons: vec![
            "runtime unavailable, request rejected, or operation conflicts with container state"
                .to_owned(),
        ],
    }
}

fn unavailable() -> CapabilityDescriptor {
    CapabilityDescriptor {
        supported: false,
        version: None,
        level: CapabilityLevel::Unavailable,
        parameter_limits: BTreeMap::new(),
        applicable_conditions: Vec::new(),
        runtime_requirements: Vec::new(),
        limitations: vec!["The Docker provider does not implement this capability".to_owned()],
        failure_reasons: vec!["operation is not supported by this provider".to_owned()],
    }
}

#[cfg(test)]
mod tests {
    use sdkwork_vm_provider_spi::{Capability, CapabilityLevel};

    use super::docker_capabilities;

    #[test]
    fn docker_capabilities_report_supported_and_unavailable_operations() {
        let capabilities = docker_capabilities();
        assert!(capabilities.get(Capability::Create).is_some_and(|create| {
            create.supported
                && create.level == CapabilityLevel::Constrained
                && create.version.is_some()
                && !create.runtime_requirements.is_empty()
        }));
        assert!(
            capabilities
                .get(Capability::LiveMigration)
                .is_some_and(|migration| {
                    !migration.supported
                        && migration.level == CapabilityLevel::Unavailable
                        && !migration.failure_reasons.is_empty()
                })
        );
    }

    #[test]
    fn docker_capability_matrix_covers_each_known_operation() {
        assert_eq!(docker_capabilities().capabilities.len(), 31);
    }
}
