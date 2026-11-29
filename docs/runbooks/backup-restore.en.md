# Backup And Restore Scope

SDKWORK VM has no running production service or production database yet. `vm_workload_execution` stores Guest execution evidence and does not contain authoritative Compute instances, allocations, tasks, or Deployments rollouts.

## Data Ownership

- `sdkwork-compute` owns backup procedures for instances, allocations, nodes, scheduling, and lifecycle tasks.
- `sdkwork-deployments` and Drive own backup procedures for Apps, artifacts, releases, and rollout state.
- A PostgreSQL backup procedure for VM workload execution evidence must ship with the production service. There is no production backup set to restore today.

Do not restore into an uninitialized VM schema. The standard `bin/backup.sh` targets Docker bundles. VM currently declares a host-package profile, so that tool is not a production VM data recovery procedure.

Define and test recovery drills, RPO/RTO, and retention only after the VM service, PostgreSQL HA design, and owner-system backup contracts are published.
