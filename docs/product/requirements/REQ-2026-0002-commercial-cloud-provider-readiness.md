---
id: REQ-2026-0002
title: Deliver multi-target compute runtime with staged cloud-provider support
owner: sdkwork-vm
status: in-progress
source: platform
problem: SDKWORK App delivery, Compute scheduling, guest execution and external-provider integration need interoperable, verifiable boundaries that can evolve into a commercially supportable runtime product without duplicate resource or rollout authorities.
goals:
  - Consume Deployments-owned multi-platform App targets and immutable package/release artifacts through published contracts.
  - Execute compatible Linux and later Windows or sandbox workloads through Runtime Provider and Guest Access capabilities backed by real tests.
  - Execute Provider commands for Compute-owned resource pools, allocations, instances, scheduling and durable tasks without duplicating those records.
  - Define separately staged and objectively testable AWS EC2 and Alibaba Cloud ECS capability profiles whose release status never exceeds available evidence.
  - Demonstrate PostgreSQL-backed latency, throughput, tenant isolation, high availability, backup/recovery, observability and commercial-operation evidence before release.
non_goals:
  - Own App identities, platform-target catalogs, source/build/package/release/channel metadata, or application Deployment/rollout records.
  - Own Compute resource pools, scheduling, node/instance/allocation records, quotas, desired state or durable lifecycle-task master records.
  - Operate or claim complete client-side Web, Desktop, Android, iOS, Harmony, tablet or mini-program runtimes as VM workload providers.
  - Publish a Provider/runtime as commercially supported based on its name, API wrapper, mock, discovery call or undocumented customer configuration.
  - Replace platform IAM, Compute resource/SKU authorities, or accounting/order/billing ledgers.
users:
  - Application platform operator
  - SDKWORK Deployments and Compute service
  - Tenant infrastructure administrator
  - SDKWORK VM operator
acceptance_criteria:
  - The PRD extension and technical architecture assign App identity/platform target/application rollout to Deployments, schedulable compute resources/quota/scheduling/lifecycle tasks to Compute, and runtime provider/guest execution to VM.
  - VM workload execution consumes an authorized immutable package digest, preserves Deployments and Compute scope, returns correlation-linked step results/health/log references, and does not persist a competing App, rollout, Compute instance, allocation or durable task master record.
  - A reviewable platform-target x runtime-target matrix identifies lifecycle owner, current support stage, unsupported combinations and evidence.
  - AWS EC2 and Alibaba Cloud ECS have separate account, region, API/version, capability, permission, lifecycle, profile, usage and recovery contracts. Each operation has an independent staged exit criterion and real-provider test. Initially all cloud matrices are planned and no EC2/ECS operation is commercially supported.
  - Provider API version, credential policy, timeout, retry/rate-limit, idempotency, external IDs, native state, capability limits and secret-safe audit are reviewed and tested before release.
  - P0/P1 APIs meet their declared SDKWORK performance class. Targets are P0 p95 <=300 ms and P1 p95 <=500 ms; provider lifecycles that cannot complete inside an interactive budget use the standard asynchronous command path.
  - A production profile demonstrates the declared SDKWORK per-replica/peak load baseline with real PostgreSQL, bounded query/index plans, cross-tenant denial, worker/node failure, fencing/reconciliation and restore evidence.
  - Operator views identify provider readiness, tenant-scoped capacity/quota/task status and usage source/age from their owning authorities. Cost estimates are source-labeled and cannot masquerade as invoice/settlement authority.
  - Commercial support requires a released runtime/API/platform/version/region matrix, official API/SDK provenance, real-provider contract evidence, operator runbooks and alerts, release checksums/signature/SBOM/provenance, rollback/restore exercises and owner-approved supported-target list.
non_functional_requirements:
  security: Use official least-privilege IAM/RAM or runtime grants, platform IAM authorization, tenant-safe Compute/Deployments contracts, secret redaction, idempotency and audit correlation. Verify forbidden operations and cross-tenant access fail closed.
  privacy: Retain only required Provider account references, resource IDs, scoped observations and guest execution evidence with source, retention and deletion rules.
  performance: Meet PERFORMANCE_SPEC.md P0 <=300 ms and P1 <=800 ms bounds, with P1 <=500 ms as the product target. Prove PRD metadata and sync targets with real PostgreSQL and owner API data.
  reliability: Compute remains owner of durable tasks and scheduling. Use bounded workers, version/fencing/expiry, truthful inspect/reconcile, tested retries and fault recovery. Provider timeouts remain unknown until inspected.
affected_surfaces:
  - api
  - backend
  - pc
  - h5
trace:
  specs:
    - ../../../../sdkwork-specs/REQUIREMENTS_SPEC.md
    - ../../../../sdkwork-specs/INTEGRATION_SPEC.md
    - ../../../../sdkwork-specs/API_SPEC.md
    - ../../../../sdkwork-specs/DATABASE_SPEC.md
    - ../../../../sdkwork-specs/SECURITY_SPEC.md
    - ../../../../sdkwork-specs/PERFORMANCE_SPEC.md
    - ../../../../sdkwork-specs/OBSERVABILITY_SPEC.md
    - ../../../../sdkwork-specs/TEST_SPEC.md
    - ../../../../sdkwork-specs/QUALITY_GATE_SPEC.md
    - ../../../../sdkwork-specs/RELEASE_SPEC.md
    - ../../../../sdkwork-specs/SUPPLY_CHAIN_SECURITY_SPEC.md
  components:
    - specs/component.spec.json
verification:
  - Review the Provider and platform-target matrix against current official vendor API/SDK documentation. Record API versions, required permissions, unsupported capabilities and integration-test prerequisites.
  - node ../sdkwork-specs/tools/check-api-operation-patterns.mjs --workspace .
  - node ../sdkwork-specs/tools/check-api-response-envelope.mjs --workspace .
  - node ../sdkwork-specs/tools/check-route-path-collisions.mjs --workspace .
  - node ../sdkwork-specs/tools/check-tenant-isolation-sql.mjs --workspace ..
  - node ../sdkwork-specs/tools/check-rust-backend-composition.mjs --root .
  - node ../sdkwork-specs/tools/verify-repo.mjs --root .
  - Linux CI integration suites against every released Provider, supported OS/architecture/profile and API version.
  - PostgreSQL load/restore, HA failover, query-plan, tenant-isolation and operator-runbook evidence is attached to each commercial release.
---
