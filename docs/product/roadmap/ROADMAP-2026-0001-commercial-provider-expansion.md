# ROADMAP-2026-0001: Commercial Provider Expansion

Status: in progress
Owner: sdkwork-vm
Requirement: [REQ-2026-0002](../requirements/REQ-2026-0002-commercial-cloud-provider-readiness.md)
Product Canon: [SDKWORK VM PRD](../prd/PRD.md)
Scope extension: [Multi-target and provider-readiness PRD](../prd/PRD-commercial-platform-and-provider-readiness.md)
Ownership decision: [ADR-20261128-deployment-compute-vm-ownership.md](../../architecture/decisions/ADR-20261128-deployment-compute-vm-ownership.md)

## Stage Gates

| Stage | Goal | Upstream owner dependency | Exit evidence |
| --- | --- | --- | --- |
| P0 first release | Complete baseline PRD flow: Docker and QEMU/libvirt Linux runtime, Guest access, authenticated instance actions and immutable workload install/health/rollback | Authenticated public Compute runtime/task contract; Deployments App target and immutable package/release contract | Baseline PRD section 19 acceptance and end-to-end flow pass on supported Linux/KVM, Docker and PostgreSQL runtime environments |
| P1 scale/runtime | Compute-selected multi-node placement, durable retries/reconciliation, Windows Guest foundation and individually supported runtime adapters | Compute resource pool/scheduling/task/fencing contract | Real multi-node load/fault and supported Guest/Runtime tests; declared capacity and recovery evidence |
| P2-A cloud inventory | AWS EC2 and Alibaba Cloud ECS regional credential profiles and read-only inventory | Public provider-account secret and tenant-authorization contracts | Independent real test accounts, official API versions, minimum IAM/RAM policies, pagination/rate-limit/error/revocation/privacy suites; no create/write claim |
| P2-B cloud lifecycle | Explicit per-Provider start, stop, reboot, inspect and approval-bound destructive operations | Compute asynchronous-task/idempotency/fencing contract | Each operation separately passes real state-transition, forbidden-action, timeout recovery, concurrency and audit tests |
| P2-C cloud provisioning | Approved per-provider architecture/region/image/instance-size/storage/network launch profiles | Compute capacity/quota/placement and Deployments immutable artifact contracts | Real create→access→workload→health→rollback for each profile; isolation, cleanup and target matrix |
| P2-D commercial operation | Provider usage/cost observations, support conditions, HA, DR and operator/on-call readiness | Compute usage-cost owner and formally authorized billing/order consumer | Usage source/unit/time/region/currency and stale evidence; financial reconciliation contract; p95/capacity, backup/restore, failover, signed/SBOM/provenance release, alerts and runbooks |
| P3 advanced targets | Firecracker/Sandbox, WASM, Browser/Desktop and additional private-cloud targets | Per-profile Compute scheduling and provider isolation contracts | Per-profile isolation, teardown/data custody, operations, pricing/quota, security and customer-support gate |

## Initial Cloud Support Status

AWS EC2 and Alibaba Cloud ECS operations are `planned / not commercially supported` in the current release baseline. This applies to inventory, lifecycle, create/resize, network/storage, snapshot/restore, usage/cost and SLA operations. A stage completion advances only the matching provider + region + runtime/API version + architecture/profile with attached real-test evidence. No Provider name, simulator or discovery API call advances another matrix cell. See the AWS/Alibaba Cloud capability matrix in the linked PRD extension.

## Shared Release Gate

1. Validate OpenAPI operation patterns, success/error envelopes, route ownership, authorization and generated SDK integration.
2. Execute Provider contract suites against every declared real Provider/version/region/profile; keep mock results as a separate evidence layer.
3. Run PostgreSQL schema/tenant-isolation/query-plan/load/recovery verification and Compute ownership checks.
4. Verify Compute task leases/fencing/idempotency, VM runtime capability/Agent compatibility, Deployments rollout correlations and stale/degraded operator views.
5. Publish immutable checksum, signature, SBOM, build provenance, release/rollback and migration readiness, runbooks, SLO alerts and owner-approved support matrix.

No cloud target may advance while authorization/safety, recovery, real-provider, ownership or customer-support evidence for that target remains unverified.
