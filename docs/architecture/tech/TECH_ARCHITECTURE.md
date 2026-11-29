# sdkwork-vm Technical Architecture

Status: draft
Owner: sdkwork-vm
Updated: 2026-11-28
Specs: ARCHITECTURE_DECISION_SPEC.md, DOCUMENTATION_SPEC.md

## Document Map

- Add `TECH-<topic>.md` shards in this directory when the architecture grows beyond one reviewable screen.
- Product target, commercial gate and AWS/Alibaba capability status: [commercial-readiness PRD extension](../../product/prd/PRD-commercial-platform-and-provider-readiness.md) and [Provider expansion roadmap](../../product/roadmap/ROADMAP-2026-0001-commercial-provider-expansion.md).
- Cross-repository request flow and ownership contract: [Deployments, Compute And VM Integration](../integrations/DEPLOYMENTS_COMPUTE_VM_INTEGRATION.md).

## 1. Architecture Overview

SDKWORK VM is the runtime-provider and guest-execution layer between application delivery and Compute scheduling. `sdkwork-deployments` owns App identity, multi-platform targets, source/build/package/release/channel records, and application Deployment intent and rollout state. `sdkwork-compute` owns pools, resource quotas/offers, nodes, Compute Instance and Allocation records, placement, and durable lifecycle tasks. VM owns provider adapters, Node/Guest execution, truthful capability declarations, runtime observations, and correlated workload execution-step evidence. The shared boundary is recorded in [ADR-20261128-compute-runtime-ownership.md](../decisions/ADR-20261128-compute-runtime-ownership.md) and [ADR-20261128-deployment-compute-vm-ownership.md](../decisions/ADR-20261128-deployment-compute-vm-ownership.md). The platform-target/runtime relationship is maintained in the [product PRD](../../product/prd/PRD.md).

The initial runtime adapter is Docker, with QEMU/libvirt required for first-release VM acceptance. Providers are reached only through Compute's authenticated lifecycle execution contract. Application packages and target metadata are consumed from the Deployments authority through its generated API SDK.

The `sdkwork-vm-service-host` crate composes authentication, Compute task
authorization, node-bound provider implementations, and workload execution as
a runtime service. The `sdkwork-routes-vm-internal-api` crate owns the
authenticated HTTP paths, handlers, route manifest, response mapping, and
delegation to that service. The `sdkwork-api-vm-assembly` crate mounts the
route router and builds the complete route/OpenAPI/readiness contribution.
The `sdkwork-api-vm-standalone-gateway` crate applies the SDKWORK Web
Framework and owns the listener lifecycle. The standalone binary currently
fails closed and starts no listener until production Compute authorization,
artifact delegation, Guest target/secret resolution, and provider composition
are available.

The host's `CallerAuthenticator` port returns tenant/subject/project scope
after IAM authorizes the caller. The required `ComputeOperationAuthorizer`
resolves the active task and target against Compute before a runtime or
workload mutation is dispatched. The host does not infer scope from request
body fields or provider labels, and it does not persist upstream resource or
rollout records.

Compute lifecycle execution enters through
`POST /api/v1/vm/runtime/operations:execute`. Each service-host binding fixes
one Compute node to one Provider implementation and constructs the
`ComputeRuntimeProviderAdapter` for that pair. The route checks authenticated
tenant, subject, and project scope before invoking the adapter. The adapter
validates the Compute deadline, fencing/correlation fields, capability, and
Provider ownership labels, then returns the Compute observation contract.

## 2. Technology Choices

Rust is the implementation language for provider contracts, lifecycle adapters, Node/Guest agents, and the VM-owned workload execution service. Provider-specific calls remain behind authored Rust ports. PostgreSQL integration data must not duplicate Deployments App/deployment records or Compute pools, nodes, instances, allocations, and tasks.

## 3. System Boundaries And Modules

Deployments supplies the tenant-scoped App, platform target, immutable package/release, and application rollout intent. Compute validates authorized resource requirements against quotas and pool capacity, selects a node, stores the authoritative instance/allocation/task, and drives desired-versus-observed Compute lifecycle state. VM supplies typed runtime-specific operations, Node/Guest access, and immutable workload execution, then returns correlated step observations through published APIs. The sdkwork-vm-workload-service validates the Compute authorization context and release digest, runs install/start/health steps through a Guest executor, and records an optional rollback step. Guest Workload execution is not an application Deployment/rollout master record. Provider credentials use secret references and never appear in Compute resource labels, application records, or logs. Cloud support is capability-specific per released Provider/profile; see the [AWS/Alibaba capability matrix](../../product/prd/PRD-commercial-platform-and-provider-readiness.md).

## 4. Directory And Package Layout

Runtime provider SPI and adapters, Node/Guest agents, and workload execution components are Rust crates under `crates/`. API authorities belong under `apis/`; generated SDKs belong under `sdks/`; UI surfaces belong under architecture-qualified `apps/` roots. VM persistence is restricted to provider configuration/secret references and execution-local evidence explicitly assigned to VM, with references to Compute tasks and Deployments releases rather than replicated master records.

The workload service is an in-process service boundary. It requires an atomic
shared WorkloadExecutionRepository that binds tenant, operation, immutable
Deployments artifact and Compute fencing generation. The SQLx repository now
implements this port against the VM-owned PostgreSQL evidence table, using the
shared approved ID generator and fencing CAS. Its real PostgreSQL concurrency
and recovery evidence remains a release prerequisite. The workload service also
publishes an `AuthorizedArtifactResolver` port and a digest-verification helper.
The resolver implementation must authorize the Compute caller against the
Deployments/Drive contract, bind reads to the tenant and Drive node, and return
transient package bytes. The Docker provider now includes a pre-provisioned
immutable-OCI Guest executor with ownership labels, digest verification,
healthcheck enforcement, and fail-closed claim recovery. A production
Deployments/Drive transport and libvirt Guest access remain release
prerequisites. Artifact reads, Guest access, and health probes remain
provider-host responsibilities. Expired claims return OutcomeUnknown and
require provider reconciliation before retry.

Artifact reads use the typed `ArtifactReadDelegation` contract. Its verifier
port binds tenant, subject, project, Deployments identities, immutable Drive
node version, package and manifest digests, Compute operation, exact audience,
bounded expiry, replay id, and content length. A delegated resolver receives
the verified claim and must stream only the pinned node version. VM rejects
length or digest mismatches before Guest installation and keeps the package
bytes transient. No Drive HTTP adapter is enabled until the upstream
audience-bound delegation and replay contract is published and pinned.

## 5. API, SDK, And Data Ownership

SDKWORK Compute owns the canonical compute node, compute instance, and allocation API and data records. SDKWORK VM must not publish a second master CRUD API or database table for those records. Cross-repository execution must use the public Compute contract and preserve tenant, project, caller identity, idempotency, and audit context. The Compute provider integration contract and complete end-to-end flow remain release prerequisites.

## 6. Security, Privacy, And Observability

Provider access is privileged host access. Implementations use least-privilege credentials, redact secrets and sensitive provider errors, reject unsupported operations explicitly, and preserve request correlation for Compute audit and observability.

## 7. Deployment And Runtime Topology

Provider adapters are launched by a supported SDKWORK VM host and require access only to their configured runtime endpoints. Production Docker and KVM/libvirt support is validated on supported Linux environments. The Windows development host does not supply Docker, KVM, or libvirt integration evidence.

## 8. Architecture Decision Index

- [ADR-20261128-compute-runtime-ownership.md](../decisions/ADR-20261128-compute-runtime-ownership.md): compute resource master-data and VM provider execution boundaries.

## 9. Verification

Provider capability and failure behavior are unit-tested. Cross-repository command and event contracts are verified against their owner OpenAPI/RPC authorities. Performance and HA tests cover declared task throughput, bounded p95 API budgets, concurrent scheduling, provider timeouts, fencing, node failure, reconciliation, and PostgreSQL recovery. Each runtime declared as supported in a release matrix must pass real-provider tests before release.
