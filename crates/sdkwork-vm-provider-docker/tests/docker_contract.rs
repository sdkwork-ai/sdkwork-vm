//! Compile-time contract tests for the Docker runtime adapter.

use sdkwork_vm_provider_docker::DockerProvider;
use sdkwork_vm_provider_spi::RuntimeProvider;

#[test]
fn docker_provider_exposes_its_contract_without_connecting_to_a_daemon() {
    fn assert_provider_trait<T: RuntimeProvider>() {}
    assert_provider_trait::<DockerProvider>();
}
