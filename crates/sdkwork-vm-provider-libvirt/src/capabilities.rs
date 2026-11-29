use std::collections::BTreeMap;

use sdkwork_vm_provider_spi::{
    Capability, CapabilityDescriptor, CapabilityLevel, CapabilityMatrix,
};

pub(super) fn libvirt_capabilities() -> CapabilityMatrix {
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

    CapabilityMatrix::new("libvirt", "1", supported.chain(unavailable))
}

fn supported(capability: Capability, operation: &str) -> CapabilityDescriptor {
    let mut parameter_limits = BTreeMap::new();
    if capability == Capability::Create {
        parameter_limits.insert("cpuMillis".to_owned(), "1000..=256000".to_owned());
        parameter_limits.insert("memoryBytes".to_owned(), "4 MiB..=1 TiB".to_owned());
        parameter_limits.insert("diskBytes".to_owned(), "64 MiB..=16 TiB".to_owned());
        parameter_limits.insert(
            "image".to_owned(),
            "configured image catalog name pinned to sha256".to_owned(),
        );
    }
    let limitations = if capability == Capability::Create {
        vec![
            "Guest images are resolved from the configured read-only image directory".to_owned(),
            "A per-instance qcow2 overlay is created under the configured disk directory".to_owned(),
            "Network, cloud-init, arbitrary kernel command line, and guest command injection are unsupported".to_owned(),
        ]
    } else {
        vec!["Provider calls act on libvirt domain UUIDs and do not own Compute records".to_owned()]
    };
    CapabilityDescriptor {
        supported: true,
        version: Some("1".to_owned()),
        level: CapabilityLevel::Constrained,
        parameter_limits,
        applicable_conditions: vec![format!(
            "domain must be managed by the configured libvirt connection ({operation})"
        )],
        runtime_requirements: vec!["libvirt QEMU driver and QEMU/KVM host".to_owned()],
        limitations,
        failure_reasons: vec![
            "runtime unavailable, request rejected, or operation conflicts with the domain state"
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
        limitations: vec![
            "The configured libvirt provider does not implement this operation".to_owned(),
        ],
        failure_reasons: vec!["operation is not supported by this provider".to_owned()],
    }
}

#[cfg(test)]
mod tests {
    use sdkwork_vm_provider_spi::{Capability, CapabilityLevel};

    use super::libvirt_capabilities;

    #[test]
    fn libvirt_capability_matrix_covers_every_known_operation() {
        let capabilities = libvirt_capabilities();
        assert_eq!(capabilities.provider_type, "libvirt");
        assert_eq!(capabilities.api_version, "1");
        assert_eq!(capabilities.capabilities.len(), 31);
    }

    #[test]
    fn libvirt_declares_constrained_lifecycle_and_unavailable_guest_operations() {
        let capabilities = libvirt_capabilities();
        assert!(capabilities.get(Capability::Create).is_some_and(|create| {
            create.supported
                && create.level == CapabilityLevel::Constrained
                && create.parameter_limits.contains_key("diskBytes")
                && create
                    .limitations
                    .iter()
                    .any(|item| item.contains("cloud-init"))
        }));

        assert!(
            capabilities
                .get(Capability::GuestAgent)
                .is_some_and(|guest_agent| {
                    !guest_agent.supported
                        && guest_agent.level == CapabilityLevel::Unavailable
                        && !guest_agent.failure_reasons.is_empty()
                })
        );
    }
}
