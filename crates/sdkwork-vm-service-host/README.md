# SDKWORK VM Runtime Service Host

This crate composes caller authentication, Compute operation authorization,
node-bound VM providers, and guest workload execution. It exposes a
transport-independent operation service to sdkwork-routes-vm-internal-api.

HTTP paths, route manifests, handlers, routers, response envelopes, and HTTP
error mapping belong to sdkwork-routes-vm-internal-api. The SDKWORK Web
Framework supplies process health, readiness, and metrics endpoints through
the standalone gateway.

Production runtime operations use `HttpComputeTaskAuthorizer` to query
`GET /internal/v3/api/compute/runtime-tasks/{taskId}/operations/{operationId}`
with a tenant-scoped IAM ingress API key and service-account access token. The
authorizer compares the full persisted request, task state, worker lease, and
lease expiry before provider mutation. Guest workload authorization uses
`POST /internal/v3/api/compute/runtime-tasks/{taskId}/operations/{operationId}/authorize-workload`
and checks the original caller scope, successful Create observation, current
active instance, provider identity, fencing generation, and deadline. It never
connects to Compute's database or forwards the end-user credential. Configure
`SDKWORK_VM_COMPUTE_API_URL` and mount
`SDKWORK_VM_COMPUTE_TENANT_CREDENTIALS_FILE` with tenant-keyed service
credentials. The direct in-process `ComputeTaskAuthorizer` is retained for
same-process tests and development composition.

The host does not create App, Deployment, Compute Instance, Allocation, or
Compute task records. Artifact signature/replay verification and Guest
target/secret resolution remain explicit composition inputs. Workload
delegations are transient inputs and are not written into execution evidence.

## Verification

```powershell
cargo test --manifest-path crates/sdkwork-vm-service-host/Cargo.toml
cargo clippy --manifest-path crates/sdkwork-vm-service-host/Cargo.toml --all-targets -- -D warnings
```
