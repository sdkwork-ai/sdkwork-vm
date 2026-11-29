# SDKWORK VM libvirt Provider

This crate executes a constrained libvirt/QEMU-KVM lifecycle through the
runtime Provider SPI. It accepts only `qemu:///system` or `qemu:///session`,
requires KVM host capability, reads qcow2 base images from a digest-named
read-only catalog, and creates tenant-scoped overlays in a separate provider
directory.

The current profile supports define, inspect, start, graceful stop, restart,
and delete for Linux KVM domains. Guest access, cloud-init, networking,
arbitrary command injection, snapshots, migration, and live resize remain
unsupported until their capability-specific contracts and real-provider tests
are delivered.

## Verification

```powershell
cargo test -p sdkwork-vm-provider-libvirt
cargo test -p sdkwork-vm-provider-libvirt --test libvirt_runtime -- --ignored
```

The ignored test requires explicit Linux libvirt access and a prepared
digest-named qcow2 image. It verifies domain definition, inspect, and cleanup.
