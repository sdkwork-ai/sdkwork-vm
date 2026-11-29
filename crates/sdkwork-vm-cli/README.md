# SDKWORK VM CLI

The current CLI provides local provider diagnostics. `sdkwork-vm provider list` lists compiled provider adapters, `sdkwork-vm provider capabilities docker` emits Docker's declared capability matrix, and `sdkwork-vm provider health docker` checks the configured local Docker Engine.

Compute resource lifecycle commands are not exposed until the authenticated SDKWORK Compute integration contract is available.

Provider diagnostics list Docker and libvirt. Docker supports capability
inspection and local Engine health checks. libvirt supports capability
inspection and connection health checks when the configured image and disk
directories are set. Optional connection and emulator settings use the
SDKWORK_VM_LIBVIRT_CONNECTION and SDKWORK_VM_LIBVIRT_EMULATOR environment
variables.

