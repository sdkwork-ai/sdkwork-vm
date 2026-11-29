# SDKWORK VM Workload Repository

This crate implements the VM-owned \`WorkloadExecutionRepository\` port on a
shared PostgreSQL pool. It stores only execution evidence and external
references to Deployments and Compute. It does not write App, rollout, Compute
instance, allocation, or Compute task records.

Claims lock the tenant/operation row, compare immutable request identity,
respect the PostgreSQL clock for finite claim expiry, and complete through a
claim-id plus fencing-generation compare-and-swap.

The repository requires an approved \`sdkwork-database-id\` Snowflake generator.
Passing a UUID generator or non-numeric ID fails before an insert.

## Verification

\`\`\`powershell
cargo check -p sdkwork-vm-workload-repository-sqlx
cargo clippy -p sdkwork-vm-workload-repository-sqlx --all-targets -- -D warnings
\`\`\`

The opt-in PostgreSQL concurrency and fencing test requires
`SDKWORK_VM_TEST_DATABASE_URL` to point to a dedicated test database where the
test role can create and drop schemas. The test creates a uniquely named schema,
applies the VM baseline inside it, and drops that schema after the run. It is
ignored by the default workspace test command.

```powershell
$env:SDKWORK_VM_TEST_DATABASE_URL = "<isolated PostgreSQL test database URL>"
cargo test -p sdkwork-vm-workload-repository-sqlx --test postgres -- --ignored
```
