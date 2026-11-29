# SDKWORK VM Standalone Gateway

The standalone binary composes the VM API assembly through `ApiModuleRegistry`
and the SDKWORK Web Framework. It validates and binds the configured Docker
and/or libvirt providers to explicit Compute node IDs, loads the production
Compute authorizer, checks the VM workload PostgreSQL schema, and exposes
readiness through the framework. IAM token resolution is audience-bound to
`sdkwork-vm`.

The binary does not migrate databases. Apply the VM database migrations before
startup. A configured non-loopback listener must sit behind a trusted TLS
ingress and requires `SDKWORK_VM_SERVICE_TRUSTED_TLS_INGRESS=true`. The default
listener is `127.0.0.1:4810`.

Guest workload routes remain fail-closed. Until the authorized Deployments and
Drive artifact resolver and supported Linux Guest target are composed, the
executor returns `Unsupported` and cannot report a successful deployment.

## Runtime Configuration

Required values are `SDKWORK_VM_WORKLOAD_DATABASE_URL`,
`SDKWORK_VM_COMPUTE_API_URL`, and
`SDKWORK_VM_COMPUTE_TENANT_CREDENTIALS_FILE`. The credentials file contains
tenant-keyed Compute ingress and service-account credentials and must be
mounted from a secret manager. IAM uses the standard `SDKWORK_DATABASE_URL`
profile. Production also requires a unique `SDKWORK_VM_ID_NODE_ID` for the
Snowflake ID generator.

Configure at least one explicit node binding with `SDKWORK_VM_DOCKER_NODE_ID`
or `SDKWORK_VM_LIBVIRT_NODE_ID`. Docker uses the process Docker endpoint. A
libvirt binding also requires `SDKWORK_VM_LIBVIRT_IMAGE_DIR`,
`SDKWORK_VM_LIBVIRT_DISK_DIR`, and `SDKWORK_VM_LIBVIRT_EMULATOR_PATH`. Its
connection defaults to `qemu:///system` and can be set with
`SDKWORK_VM_LIBVIRT_CONNECTION_URI`.

Optional listener and pool settings are `SDKWORK_VM_SERVICE_BIND`,
`SDKWORK_VM_SERVICE_TRUSTED_TLS_INGRESS`, and
`SDKWORK_VM_DATABASE_MAX_CONNECTIONS`. `SDKWORK_DEPLOYMENT_PROFILE`, when set,
must be `standalone` or `cloud`. Cloud profiles bind to a non-loopback
interface only with `SDKWORK_VM_SERVICE_TRUSTED_TLS_INGRESS=true` and a
deployment path that terminates TLS before forwarding traffic to the process.
Secrets and environment-specific URLs must not be stored in source-controlled
configuration.

The route crate owns HTTP handlers and route manifests. The service host
composes runtime services and does not expose an HTTP listener.
