# SDKWORK VM Workload Service

This crate owns execution of an immutable Deployments package inside a
Compute-selected instance. It validates tenant and Compute correlation fields,
then runs install, start, health, and optional rollback steps through a Guest
executor.

Deployments remains authoritative for Apps, packages, releases, and rollout
state. Compute remains authoritative for instances, allocations, scheduling,
and durable tasks. Workload results contain references to those records and
VM-owned execution evidence. They do not create duplicate application rollout
or Compute task records.

The executor must resolve package bytes through an authorized artifact source,
use the immutable Deployments Drive node-version locator, verify the immutable
digest before guest installation, and implement Guest access with the selected
runtime's released capability profile. Production profiles compose
`ArtifactReadDelegationVerifier` and `DelegatedArtifactResolver` through
`WorkloadArtifactAccess::delegated`. The verifier receives the signed token and
must validate its configured issuer key and reserve replay state atomically.
The resolver receives the same short-lived grant and returns transient bytes.
Missing node versions or grants are rejected before source access.

`AuthorizedArtifactResolver`, `resolve_and_verify`, and
`WorkloadArtifactAccess::legacy` remain for explicitly selected compatibility
profiles. Provider executors expose separately named `*_legacy` constructors.
They reject requests that include a delegation so the grant cannot be silently
ignored.

`ResolvedArtifact::verify_against` checks the package payload digest and, when
published, the canonical manifest digest. Authorization and upstream access
failures are intentionally represented by the sanitized `ArtifactUnavailable`
error. Digest mismatches return `ArtifactIntegrityFailure` and must prevent
guest installation.

Production artifact transport must use the typed `ArtifactReadDelegation`,
`ArtifactReadDelegationVerifier`, and `DelegatedArtifactResolver` contracts.
The delegation binds tenant, subject, project, Deployments App/release/package,
immutable Drive node version, package and manifest digests, Compute operation,
exact audience, bounded lifetime, replay id, and content length. The verifier
must validate the trusted issuer and atomically reserve the replay id before a
resolver is called. `resolve_delegated_and_verify` then checks the returned
length and immutable digests before guest installation.

No production Drive delegation contract is currently published. Until the
upstream issuer and Drive audience-bound read endpoint are pinned, VM must
require the host to inject an approved verifier and resolver and return
`ArtifactUnavailable` when the grant or either port is unavailable. No
production verifier or Drive resolver is claimed. The signed grant is accepted
as transient request input but omitted from all serialized workload requests,
including SQL repository `request_json`. Its custom `Debug` output redacts the
opaque token. An ingress token, mutable node endpoint, or caller-supplied
tenant header is not an implementation of this contract.

The service requires a shared WorkloadExecutionRepository. Repository
implementations must atomically claim by tenant and operation identity, bind
the immutable release and Compute fencing generation, enforce a finite claim
expiry, reject stale completion tokens, and return terminal evidence on retry.
Each dispatch must use its own `WorkloadExecutionIdentity` for operation,
idempotency, correlation, and deadline. The context separately retains the
original Compute Create task and operation used to authorize the currently
active instance. This permits multiple immutable releases to be deployed to
one Compute instance without reusing the Create task's idempotency identity.
An expired claim returns `OutcomeUnknown` from the normal execution path. A
worker that owns the provider adapter can call `recover_expired`, which first
requires a provider reconciliation result of `SafeToRetry`, then atomically
replaces the expired claim before resuming execution. Reconciliation is
fail-closed when the provider adapter does not implement it, and stale workers
cannot finalize the replacement claim.

The PostgreSQL implementation lives in
`sdkwork-vm-workload-repository-sqlx`. Concrete Docker/libvirt Guest workload
executors remain provider-profile work and must be released only after real
runtime evidence is available.

## Verification

```powershell
cargo test -p sdkwork-vm-workload-service
```
