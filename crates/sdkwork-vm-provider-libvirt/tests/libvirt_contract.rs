//! Compile-time contract tests for the libvirt runtime adapter.

use sdkwork_vm_provider_libvirt::LibvirtProvider;
use sdkwork_vm_provider_spi::RuntimeProvider;

#[test]
fn libvirt_provider_implements_the_runtime_provider_contract() {
    fn assert_provider_trait<T: RuntimeProvider>() {}

    assert_provider_trait::<LibvirtProvider>();
}
