# SDKWORK VM Database

The VM database owns provider configuration references and workload execution
evidence only. It does not own Apps, Deployments rollouts, Compute nodes,
instances, allocations, or Compute lifecycle tasks.

PostgreSQL is authoritative and uses the shared workspace database. The
vm_workload_execution table stores tenant-scoped operation idempotency,
immutable release references, provider identity, claim leases, fencing
generations, and sanitized execution results.

## Initialization

`database/ddl/baseline/postgres/0001_vm_baseline.sql` is the greenfield
PostgreSQL baseline. Post-baseline changes belong in
`database/migrations/postgres/` and must be applied by the release database
workflow because `autoMigrate` is disabled. The module has no reference seed
rows. Run `pnpm db:validate` and `pnpm db:drift:check` before release review.

The repository receives a shared PostgreSQL pool and an approved SDKWORK
Snowflake ID provider. It must not allocate IDs from PostgreSQL sequences,
process-local counters, UUIDs, or system time. Compute and Deployments IDs are
external references and remain owned by their respective services.
