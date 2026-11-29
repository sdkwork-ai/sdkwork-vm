# SDKWORK VM Service Host

This crate is the process-composition boundary for the VM runtime API. It
provides an authenticated Axum router with the following routes.

- `GET /healthz` for process liveness.
- `GET /api/v1/vm/providers` for node-bound provider profiles and API versions.
- `GET /api/v1/vm/providers/{providerType}/capabilities` for the provider's
  truthful capability matrix.
- `GET /api/v1/vm/nodes/{nodeId}/providers/{providerType}/capabilities` for a
  node-bound matrix when configured runtime profiles differ.
- `POST /api/v1/vm/workloads:execute` for an authorized Deployments artifact
  execution inside a Compute-selected instance.
- `POST /api/v1/vm/workloads:recover` for provider reconciliation and safe
  retry after an expired execution claim.
- `POST /api/v1/vm/runtime/operations:execute` for a Compute-authorized
  provider lifecycle command bound to a configured node/provider pair.

The route router is exported by `VmServiceHost::router`. The host supports
multiple token scopes through an injected `CallerAuthenticator`, so one process
can serve multiple tenants when backed by the platform identity provider.

Provider inventory, runtime operation, and workload routes require an injected
`CallerAuthenticator`. Production composition should use the platform token
verifier or trusted gateway identity adapter. `IamSessionCallerAuthenticator`
uses the generated IAM App SDK and requires exactly one `Authorization: Bearer`
token and one `Access-Token`. It derives tenant and subject only from IAM's
current-session response and ignores caller scope headers. IAM does not return a
Compute project ID, so the Compute task authorizer must verify the persisted
project and complete operation context before any mutation. A project claim
from an authenticator, when present, must match. The bundled static bearer
authenticator is for local contract tests. Workload requests must match the
authenticated tenant and subject, then pass the injected
`ComputeOperationAuthorizer`, which verifies the active Compute task and
resource through Compute's authority. The host does not create App,
Deployment, Compute Instance, Allocation,
or Compute task records. It delegates workload idempotency and fencing to the
VM workload service and exposes provider/runtime evidence only.

The host takes a composed `WorkloadExecutionService` and a provider inventory,
so database pools, upstream Compute authorization, artifact resolvers, and
provider implementations remain explicit application wiring decisions.

## Verification

```powershell
cargo test --manifest-path crates/sdkwork-vm-service-host/Cargo.toml
cargo clippy --manifest-path crates/sdkwork-vm-service-host/Cargo.toml --all-targets -- -D warnings
```
