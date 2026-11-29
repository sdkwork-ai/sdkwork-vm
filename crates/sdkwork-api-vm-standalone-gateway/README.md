# SDKWORK VM Standalone Gateway

This gateway library composes the VM API assembly through
`ApiModuleRegistry` and the SDKWORK Web Framework. The binary is currently
fail-closed and exits without binding a listener because the production runtime
composition is incomplete. It must not be advertised or deployed as a working
standalone VM API until the Compute authorizer, artifact delegation, Guest
target resolver, and provider configuration are wired through the assembly.

The route crate owns business HTTP handlers and route manifests. The service
host composes runtime services and does not expose an HTTP listener.
