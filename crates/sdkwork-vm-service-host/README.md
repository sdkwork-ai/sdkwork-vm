# SDKWORK VM Runtime Service Host

This crate composes caller authentication, Compute operation authorization,
node-bound VM providers, and guest workload execution. It exposes a
transport-independent operation service to sdkwork-routes-vm-internal-api.

HTTP paths, route manifests, handlers, routers, response envelopes, and HTTP
error mapping belong to sdkwork-routes-vm-internal-api. The SDKWORK Web
Framework supplies process health, readiness, and metrics endpoints through
the standalone gateway.

Production runtime operations require an injected ComputeOperationAuthorizer
that verifies the active Compute task, resource, and fencing context before a
provider or Guest mutation. The host does not create App, Deployment, Compute
Instance, Allocation, or Compute task records. Artifact authorization and
Guest target/secret resolution remain explicit workload composition inputs.

## Verification

```powershell
cargo test --manifest-path crates/sdkwork-vm-service-host/Cargo.toml
cargo clippy --manifest-path crates/sdkwork-vm-service-host/Cargo.toml --all-targets -- -D warnings
```
