# SDKWORK VM Compute Adapter

This crate implements the Compute-owned `RuntimeOperationProvider` port for one configured Compute node and one VM runtime provider. Compute remains authoritative for nodes, instances, allocations, tasks, and lifecycle state. The adapter validates target selection and provider capabilities, passes the authorized Compute context to the provider SPI, and maps observations and sanitized errors back to the Compute contract.

Container creation uses a stable tenant-scoped provider name and Compute identity labels. A retried create that conflicts on that name is inspected and accepted only when tenant, instance, node, and image identity match. Provider handles used by other operations are inspected and checked against the same Compute ownership labels before a mutation proceeds.

The Docker provider does not manage persistent disk size. Any Compute create request with `diskBytes` set returns `Unsupported`. The adapter enforces request deadlines for provider calls. A timeout or unavailable/invalid provider response after a mutation may have been dispatched returns `OutcomeUnknown` for Compute reconciliation.

This port implementation does not add durable lifecycle tasks, atomic idempotency storage, leases, fencing/CAS, desired-versus-observed persistence, or a public tenant lifecycle API. The Compute contract currently carries those values but does not itself provide those controls.

## Verification

```powershell
cargo test -p sdkwork-vm-compute-adapter
```
