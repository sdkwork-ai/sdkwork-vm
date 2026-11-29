//! Contract tests for capability declarations exposed to runtime consumers.

use std::collections::BTreeMap;

use sdkwork_vm_provider_spi::{
    Capability, CapabilityDescriptor, CapabilityLevel, CapabilityMatrix,
};

#[test]
fn capability_matrix_exposes_supported_and_unsupported_operations() {
    let matrix = CapabilityMatrix::new(
        "docker",
        "1",
        [
            (
                Capability::Start,
                CapabilityDescriptor {
                    supported: true,
                    version: Some("1".to_owned()),
                    level: CapabilityLevel::Standard,
                    parameter_limits: BTreeMap::new(),
                    applicable_conditions: vec!["instance must exist".to_owned()],
                    runtime_requirements: vec!["Docker Engine API 1.41 or newer".to_owned()],
                    limitations: Vec::new(),
                    failure_reasons: Vec::new(),
                },
            ),
            (
                Capability::LiveMigration,
                CapabilityDescriptor {
                    supported: false,
                    version: None,
                    level: CapabilityLevel::Unavailable,
                    parameter_limits: BTreeMap::new(),
                    applicable_conditions: Vec::new(),
                    runtime_requirements: Vec::new(),
                    limitations: vec!["Docker containers do not support VM migration".to_owned()],
                    failure_reasons: vec!["operation is not available for Docker".to_owned()],
                },
            ),
        ],
    );

    assert!(
        matrix
            .get(Capability::Start)
            .is_some_and(|item| item.supported)
    );
    assert!(
        matrix
            .get(Capability::LiveMigration)
            .is_some_and(|item| !item.supported)
    );
}
