# PLAN-2026-0001: SDKWORK VM Commercial Readiness

Status: in progress. Requirements: `REQ-2026-0001`, `REQ-2026-0002`.

## Workstreams

1. Establish the repository, application identity, baseline and extension PRDs, ownership decisions, requirements, staged roadmap, and verification scripts.
2. Define provider capability, error, health, identity, and command ports as SDKWORK component contracts.
3. Implement Docker and libvirt adapters and execute provider contract tests against real Linux runtimes.
4. Integrate runtime execution with authenticated public Compute and Deployments contracts, including App targets, immutable release digests, caller authorization, task idempotency, audit correlation, Compute scheduling, and observed state.
5. Deliver only VM-owned runtime/Guest execution and execution-step evidence. Compute and Deployments remain the authorities for resources, task history, Apps, releases, and application rollouts.
6. Complete P0 real Docker/libvirt Linux instance access, immutable workload package validation, health, rollback, Console, REST API, and CLI acceptance.
7. Expand Provider profiles only through the linked staged roadmap; keep AWS EC2 and Alibaba Cloud ECS planned until each capability gate passes independently.
8. Complete security, performance, HA/failover, backup and restore, release, installation, operations, monitoring, customer support, and recovery evidence.

## Exit evidence

The P0 release gate is the complete baseline PRD section 19 checklist and end-to-end flow, verified in supported Linux/KVM, Docker, PostgreSQL, and both upstream public service contracts. Later commercial releases also require the matching PRD provider/profile matrix row and evidence. No planned Provider counts as supported.

## Current status

The VM workspace provides a Rust Provider SPI, Docker Engine and libvirt adapters, capability reporting, a provider-diagnostics CLI, a typed Compute runtime adapter, a Deployments intent mapper, a workload orchestration service, an owner-scoped SQLx evidence repository, and an authenticated internal Axum service-host library. The SSH Guest crate now supports a narrow Linux static-site profile using pinned host keys, digest-verified `tar.gz` artifacts, bounded archive extraction, per-tenant/App/target release paths, fenced activation, health checks, and rollback. It has no production target resolver or secret-manager integration.

The sibling `sdkwork-compute` repository now has authenticated provisioning and task lookup routes, a runnable standalone gateway and runtime worker, atomic capacity-aware placement, durable task persistence, lease/fencing workers, transactional instance/allocation lifecycle convergence, tenant/project aggregate quotas, service-authorized Guest target checks against the current active instance and original subject/project scope, and a federated IAM module manifest for its route permissions. The VM currently pins Compute commit `99952f7665f5de504cef1f9396aade3422ec4c4b`. The quota migration, backfill, concurrent reservation, and idempotent replay cases passed against PostgreSQL 18.3. Compute does not yet provide an independent resource-pool entity or pool-specific quota. Deployments contract commit `1be5172c9a9c890c6802aff52219e11201d85fb6` adds optional immutable `driveNodeVersionId` and is pinned by VM. The VM workload contract carries this locator and refuses to read package bytes when it is absent. Drive still lacks audience-bound artifact-read authorization, and Deployments still lacks a dispatch-target and authenticated rollout-observation contract required for production package transfer and rollout closure. `sdkwork-specs` pins the `compute_` and `vm_` database ownership registrations at commit `40b8ac132254eedf0020429dad54780a620e6b2a`.

Verification evidence on 2026-11-29 includes VM and Compute workspace tests, formatting, strict Clippy, repository and database standards, deployment profile validation, and operations conformance. Docker Engine 29.1.3 passed create, inspect, start, stop, restart, and delete against a digest-pinned BusyBox image in Ubuntu 22.04 WSL. The VM workload SQLx repository passed real PostgreSQL 18.3 concurrent claim and expired-claim fencing tests. The Compute SQLx repository passed real PostgreSQL 18.3 runtime task idempotency/fencing, atomic provisioning no-oversell, quota concurrency, tenant/project quota, and `workspace_ref` to `project_id` migration tests. The libvirt Provider passed a real `qemu:///system` define/inspect/delete test with `/dev/kvm` available and a temporary digest-pinned qcow2 image. None of these tests booted or validated a guest operating system. The PC/H5 static console was served through SDKWORK topology, packaged into separate dual-profile archives, and both SHA-256 sidecars verified. The SSH/SFTP Guest lifecycle test remains unrun. Production service composition and upstream Deployments artifact contracts remain open.

The repository now provides a runnable standalone control-plane binary with production IAM audience resolution, the HTTP Compute task authorizer, explicit Docker/libvirt node bindings, a PostgreSQL workload evidence pool/readiness check, and graceful listener shutdown. The binary's Guest executor still returns `Unsupported` until an authorized Deployments/Drive artifact resolver and supported Linux Guest target are composed. It also lacks generated consumer SDKs or an end-to-end Compute-to-Guest-to-Deployments rollout. The PC/H5 console is a static integration surface. It has no production IAM login, composed App SDK, release package, or complete upstream dispatch path. The current CLI is limited to local Provider diagnostics. AWS EC2, Alibaba ECS, Windows Guest, additional hypervisors, microVMs, WASM, and client-device execution runtimes remain unsupported until their separate release evidence gates pass.

Commercial release remains blocked until the Deployments/Drive artifact and rollout contracts are published and pinned, production identity and service composition are implemented, immutable packages can be delegated to VM safely, and a real supported Linux Guest path passes install/health/rollback tests. The public API, CLI, PC/H5 clients, and end-to-end workload workflow still need to use generated SDKs and production identity. PostgreSQL recovery, tenant isolation and audit tests, performance, multi-replica failover, backup/restore drills, signed release provenance, installation, and customer support evidence are also required. No current test establishes a commercial SLA.

## Environment gaps

The authoring host is Windows. The Ubuntu 22.04 WSL verification environment has Docker Engine 29.1.3, QEMU 6.2.0, libvirt 8.0.0, and `/dev/kvm` access as root. The Docker daemon was started explicitly for lifecycle verification. Production-support evidence still needs to run in supported Linux CI/deployment profiles, and no booted or networked Guest test is recorded.

