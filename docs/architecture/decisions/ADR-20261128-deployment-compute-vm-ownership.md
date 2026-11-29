# ADR-20261128: Deployments, Compute, And VM Runtime Ownership

Status: accepted
Requirement: REQ-2026-0002
Owner: sdkwork-vm project owner with the Deployments and Compute contract owners
Date: 2026-11-28
Specs: REQUIREMENTS_SPEC.md, ARCHITECTURE_DECISION_SPEC.md, APPLICATION_SPEC.md, API_SPEC.md, INTEGRATION_SPEC.md, DATABASE_SPEC.md, SECURITY_SPEC.md

## Context

The SDKWORK VM PRD describes unified Compute instance lifecycle and workload deployment. The platform has separate authoritative subsystems: `sdkwork-deployments` for App delivery and rollout, `sdkwork-compute` for resource placement and lifecycle, and `sdkwork-vm` for Provider and Guest execution. The product also targets multi-platform Apps, scheduling, resource pools, commercial operations, high availability, performance and cloud runtimes. Duplicate `Deployment`, node or instance records would divide identity, authorization, retry, audit and support evidence.

The VM PRD terms “Deployment”, “Compute Instance”, “node” and “Scheduler” distinguish user-visible product intent from host execution. This ADR governs the VM application contract. It does not authorize edits or migrations in other repositories.

## Decision

| Authority | Owns records and business decisions | SDKWORK VM contract |
| --- | --- | --- |
| `sdkwork-deployments` | App identity; platform App targets; source/build/package/release/channel; application Deployment intent and rollout state | VM consumes authorized target definitions and immutable package/release digests and returns target-specific execution observations through a published contract |
| `sdkwork-compute` | Resource pools; offers/quotas; nodes; Compute Instance and Allocation IDs and records; scheduling/placement; desired/observed resource state; durable lifecycle tasks and retry/reconciliation decisions | Compute calls VM’s released provider-execution contract with caller, tenant/project scope, durable task ID, fencing generation and idempotency context. VM returns truthful capabilities, native observations and execution results |
| `sdkwork-vm` | Runtime Provider contracts/adapters; runtime versions; actual supported operation profiles; Node/Guest Agent execution and access; provider/native state and health; runtime execution-step evidence within approved retention | VM can validate and execute an authorized workload package in a Compute-selected runtime. It does not create another App/rollout master, `compute_instance`, `compute_node`, `compute_allocation`, scheduler, quota or durable Compute task. Workload step outcomes reference the Deployments release digest and Compute task/instance IDs |
| Platform IAM and authorized financial/order authorities | Tenant identity/session/permissions and signed commercial/financial/settlement records | VM does not fork IAM or create account-specific billing ledgers, product-price, invoice, payment or settlement authority. It emits scoped technical operations, capacity observations and source-labeled usage facts |

“Application Deployment/rollout” means a Deployments-owned product publish intent and its target-level accepted/rejected outcome. “Guest Workload deployment” means execution inside a Compute-selected runtime, consuming an approved immutable package digest and returning step results, health and evidence. The latter is execution work, not a duplicate application rollout record or Compute task. VM temporary buffers and explicitly authorized result references cannot be an independently authoritative workflow state machine.

Compute uses provider capability and node observations to evaluate placement constraints. Final eligible pools/nodes, tenant quota, scheduling and reservations remain Compute-owned. App target selection and rollout progression remain Deployments-owned. Operator screens show upstream owners and data freshness and cannot synthesize upstream state.

Cloud providers must use their currently supported, versioned official API or SDK. A unified capability is released only when each mapped vendor operation preserves native authorization, state, failure, idempotency, asynchronous timing and recovery semantics. AWS EC2 and Alibaba Cloud ECS start as planned Provider targets. No capability is commercially supported solely because an adapter interface or mocked test exists.

## Alternatives

- Create unified resource/App/rollout records inside VM. Rejected because this creates competing master IDs and authorization, retry and audit conditions with the designated owners.
- Keep orchestration solely in VM. Rejected because it bypasses the Compute scheduler/durable task authority and Deployments release/rollout authority.
- Expose identical cloud feature flags without per-Provider/profile evidence. Rejected because it hides quota, region, storage/network and lifecycle semantic differences.
- Treat an SDK version or simulator as production acceptance. Rejected because neither proves real permissions, eventual state, rate limits, outages or recovery.

## Consequences

- VM is a provider/runtime execution building block in the end-to-end VM product. Commercial use depends on authenticated public Compute/Deployments contracts, generated consumer SDK integration and IAM permissions.
- Provider commands and guest observations need correlation to their external App release, Compute instance/allocation and task, with redaction/retention policy.
- Quota, placement, invoice and release/rollout views compose data from their authority. Inability to reach an owner API must surface stale/degraded evidence and cannot lead to successful mutation.
- Additional Provider and App-target combinations require an evidenced release matrix. The Provider names listed in the baseline PRD express targets, not implementation status.
- Server persistence requires real PostgreSQL isolation, transaction, concurrency, migration and recovery evidence. Slow/uncertain Provider operations use Compute's asynchronous task contract.

## Verification

- Review VM API, schema, SQL, SDK and frontend changes against this ownership table.
- Require positive and negative cross-system contract tests for caller/tenant/project preservation and operation grants.
- Assert that VM creates no App/rollout or Compute node/instance/allocation/task master route or duplicate table.
- Verify consumers use published Deployments/Compute contracts and generated clients, not private SQL, local DTO forks or handwritten auth headers.
- Verify capability responses and test unsupported/forbidden, retry/timeout, unknown-outcome and reconcile paths against each declared real Provider.
- Verify scheduling/runtime/capacity observations match owner API values with source/age, and source failures render stale/degraded rather than synthetic success.
- Require real Provider/runtime, tenant-isolation, PostgreSQL, performance/HA, backup/restore, observability, signature/SBOM/provenance, runbook and owner-approval evidence for the corresponding release profile.

## Supersedes / Superseded By

This ADR clarifies and supersedes the application-boundary wording in [ADR-20261128-compute-runtime-ownership.md](ADR-20261128-compute-runtime-ownership.md). The Compute ownership in that decision remains in force, with the App, rollout and runtime-execution distinctions defined here.
