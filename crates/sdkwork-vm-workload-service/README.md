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
digest before guest installation, and implement Guest
access with the selected runtime's released capability profile. The
`AuthorizedArtifactResolver` port and `resolve_and_verify` helper define this
boundary. A resolver implementation must authorize the Compute caller against
the Deployments/Drive contract, bind reads to the supplied tenant, Drive node,
and immutable node version, and return transient bytes only. Missing node
versions are rejected before the resolver is called. It must not persist package bytes in VM
execution evidence or accept mutable tags as an artifact identity.

`ResolvedArtifact::verify_against` checks the package payload digest and, when
published, the canonical manifest digest. Authorization and upstream access
failures are intentionally represented by the sanitized `ArtifactUnavailable`
error. Digest mismatches return `ArtifactIntegrityFailure` and must prevent
guest installation.

The service requires a shared WorkloadExecutionRepository. Repository
implementations must atomically claim by tenant and operation identity, bind
the immutable release and Compute fencing generation, enforce a finite claim
expiry, reject stale completion tokens, and return terminal evidence on retry.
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
