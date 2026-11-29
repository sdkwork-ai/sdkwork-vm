# Deployments, Compute And VM Integration Contract

Status: accepted integration baseline

Owner: sdkwork-vm

Updated: 2026-11-29

This document fixes the runtime relationship between `sdkwork-deployments`,
`sdkwork-compute`, and `sdkwork-vm`. It is read together with the product PRD,
the ownership ADRs, and the public contracts published by the two upstream
services.

## 1. Ownership

| Concern | Authoritative owner | VM interaction |
| --- | --- | --- |
| App identity, app kind, platform targets, source/build/package/release/channel | `sdkwork-deployments` | Read through an authenticated public contract. Keep immutable external IDs and digests in execution evidence. |
| Application Deployment and rollout intent/status | `sdkwork-deployments` | Consume a dispatchable release target and report correlated execution evidence. Never create a rollout record. |
| Resource pools, offers, quotas, nodes, Compute Instance, Allocation, placement | `sdkwork-compute` | Accept an already authorized instance and node selected by Compute. Never create a competing resource record. |
| Compute desired/observed state, durable lifecycle task, retry, lease and fencing | `sdkwork-compute` | Execute the provider operation under the task context and return an observation or an unknown outcome. |
| Runtime provider, Node/Guest access, capability matrix, provider observation | `sdkwork-vm` | Execute the selected runtime operation and enforce provider ownership labels and capability limits. |
| Guest workload execution steps and transient artifact verification evidence | `sdkwork-vm` | Resolve the authorized immutable package, install/start/health/rollback, and return sanitized step evidence. |

The VM database may contain provider configuration references, foreign IDs,
operation fingerprints, execution steps, health evidence, and redacted
diagnostic references. It must not contain App, rollout, Compute Instance,
Allocation, scheduler, quota, or durable Compute task master records.

## 2. Deployment flow

1. Deployments publishes an active App target, ready immutable package,
   release digest, and dispatchable Deployment intent.
2. The caller preserves tenant, subject, project, request/trace, permission
   decision, and idempotency context while asking Compute to allocate an
   instance.
3. Compute validates quota and placement, selects a node and runtime profile,
   creates or reuses its durable lifecycle task, and issues a provider
   operation containing `instance_id`, `node_id`, `provider_type`,
   `provider_instance_id` when known, `task_id`, `operation_id`,
   `idempotency_key`, fencing generation, and an absolute deadline.
4. VM authenticates Compute's internal ingress identity, queries the exact
   persisted task through Compute's service-authorized task API, and checks
   task ID, operation ID, full immutable request, running state and lease
   expiry before executing the requested provider operation. Create operations
   return a provider instance identity. Mutating operations inspect after
   provider calls and return `OutcomeUnknown` when a timeout may have crossed
   the provider boundary.
5. Compute commits the observation with its task lease and fencing CAS, then
   reconciles desired and observed state. Deployments updates rollout status
   from its own task/event contract.
6. After the Compute instance is ready, the caller maps the Deployments target
   to a VM workload artifact. VM resolves the package through an authorized
   Deployments/Drive source and verifies the package and manifest digests
   before guest execution.
7. VM records install, start, health, and optional rollback evidence under the
   Compute operation identity. It returns the result to the caller. It does
   not mark the application rollout or Compute task directly.

Compute invokes runtime operations through the authenticated internal route
`POST /internal/v3/api/vm/runtime/operations:execute`. The process composition
binds each Provider adapter to an explicit Compute `node_id` and
`provider_type`. A service caller is matched to the persisted end-user request
by Compute task identity. VM does not compare the service-account subject with
the original end-user subject.

IAM ingress authentication is not resource-level Compute authorization. The
service host requires a `ComputeOperationAuthorizer` for both runtime and Guest
workload commands. Compute now publishes the service-authorized lookup
`GET /internal/v3/api/compute/runtime-tasks/{taskId}/operations/{operationId}`.
It requires an ingress API key with `compute.runtime.authorize`, an IAM service
account `Access-Token`, and a tenant match. It returns the exact persisted
`RuntimeOperationTask`; mismatched task and operation identities return 404.
VM's `HttpComputeTaskAuthorizer` calls this contract over HTTP and verifies the
persisted request, task state, lease expiry, and target before dispatch. Guest
commands additionally call the service-authorized Compute contract
`POST /internal/v3/api/compute/runtime-tasks/{taskId}/operations/{operationId}/authorize-workload`
with `compute.workload.authorize`. Compute verifies the successful Create
observation, provider identity, fencing generation, current active instance,
node binding, and deadline before returning `accepted`. This target check does
not authorize package bytes. The immutable package still requires an
audience-bound Deployments/Drive delegation. The standalone gateway now
composes IAM audience validation, the Compute authorizer, configured
node-bound Providers, and PostgreSQL workload evidence. Its Guest executor
fails closed as unsupported until a production artifact resolver and Guest
profile are configured. Compute's internal ingress does not trust
`X-Tenant-Id`.

## 2.1 Compute provisioning and lifecycle state contract

The end-to-end provisioning contract is owned by Compute. VM receives a
selected target after Compute has made the resource decision. The following
sequence defines the state and identity handoff for a production integration.

| Step | Authoritative owner | Durable records and required context | Result passed downstream |
| --- | --- | --- | --- |
| 1. Accept deployment intent | Deployments | `deployment_id`, `app_id`, `platform_target_id`, `release_id`, `package_id`, immutable package digest, tenant and project scope | A dispatchable runtime target or an explicit unsupported/rejected result |
| 2. Reserve Compute capacity | Compute | Tenant/project quota decision, resource shape, assurance/profile constraints, selected `node_id`, `instance_id`, `allocation_id`, placement version and reservation idempotency key | A Compute-owned instance/allocation in `requested` or `provisioning` state |
| 3. Enqueue provider Create | Compute | Durable task `task_id`, `operation_id`, unchanged caller scope, `idempotency_key`, provider type, node, instance, deadline and fencing generation | An immutable Runtime Create request consumed by the VM provider adapter |
| 4. Execute provider operation | VM | Provider binding fixed by Compute node and provider type, provider instance identity when known, correlation and fencing context | A normalized observation, definitive failure, or `OutcomeUnknown` |
| 5. Commit Compute observation | Compute | Worker lease plus lease generation, provider observation, desired/observed state transition, instance/allocation version CAS | Compute instance/allocation becomes `active`, `failed`, `terminating`, or reconciliation-required according to the owner state machine |
| 6. Execute Guest workload | VM | Authorized release/package identity, Compute instance/node/task/operation, artifact delegation, workload claim and fencing generation | Install/start/health/rollback step evidence correlated to the Compute task and Deployments release |
| 7. Commit rollout state | Deployments | Deployment/rollout contract, release target, correlated execution evidence and source freshness | Deployments-owned rollout status and operator-visible target result |

The resource reservation and provider Create task are one Compute-owned
idempotent workflow. A retry with the same tenant, operation and idempotency
identity returns the existing task or its terminal result. Reusing an operation
or idempotency identity with a different resource shape, provider, node,
instance, release or caller scope is an idempotency conflict. VM must never
create an instance or allocation to compensate for a missing Compute record.

Every state-changing request carries these owner-bound fields unchanged:

- Deployments fields: `deployment_id`, `app_id`, `platform_target_id`,
  `release_id`, `package_id` and immutable package/manifest digests.
- Compute fields: `tenant_id`, `subject_id`, optional `project_id`,
  `task_id`, `operation_id`, `idempotency_key`, `node_id`, `instance_id`,
  `allocation_id` when allocated, provider type, deadline and fencing
  generation.
- VM fields: provider instance identity, provider/runtime version, operation
  capability, observed state, provider correlation, evidence source and
  observation timestamp. VM fields describe execution evidence and do not
  become Compute or Deployments master identity.

The Compute state machine must fail closed on a stale or missing reservation.
The expected transitions are `requested -> provisioning -> active` for a
successful provider Create, `requested/provisioning -> failed` for a
definitive pre-mutation failure, and `provisioning -> outcome_unknown` or a
Compute-defined reconciliation state when the provider boundary may have been
crossed. An `OutcomeUnknown` result is not a failed allocation and is not
automatically retried. Compute must Inspect/Reconcile the provider identity,
then either commit the observed state or issue a new fenced operation. Guest
health failure may transition the workload to rollback while the Compute
instance remains active, or may trigger a Compute termination policy. That
policy belongs to Deployments/Compute and cannot be inferred by VM.

The VM workspace currently pins Compute at
`99952f7665f5de504cef1f9396aade3422ec4c4b`. This revision includes the
authenticated provisioning, service-authorized task lookup, durable runtime
worker, atomic placement, aggregate quotas, lease/fencing workers, and
service-authorized active Guest target authorization delivered by the current
Compute history. The pinned revision adds
service-authorized active Guest target authorization. Together, these changes publish
authenticated provisioning, service-authorized task lookup, a durable VM
runtime worker, atomic node placement, tenant/project aggregate quotas, task
records, lease/fencing workers, and service-authorized active Guest target
authorization bound to the original subject and project scope. The standalone Compute runtime worker validates its tenant credentials
through IAM before claiming tasks, calls the canonical VM internal route, and
commits results using Compute's task lease CAS. Timeouts and unknown outcomes
are not blindly retried. The PostgreSQL repository locks eligible nodes and
serializes quota policy changes with provisioning. The runnable Compute
standalone gateway composes its Web Framework and PostgreSQL service. The
legacy `X-Tenant-Id` router remains diagnostic-only. The quota migration,
backfill, concurrent reservation, and idempotent quota replay suite passed
against PostgreSQL 18.3 in Ubuntu 22.04 WSL. The VM workload evidence repository
also passed its PostgreSQL 18.3 claim/fencing suite, and the Docker Engine
29.1.3 lifecycle suite passed against a digest-pinned BusyBox image. VM's
`HttpComputeTaskAuthorizer` calls the service-authorized task API before
provider execution and the active-target authorization API before Guest
execution. The IAM permission `compute.workload.authorize` must be granted to
the VM service identity in deployment configuration. Compute publishes the
permission in its federated IAM module manifest. IAM must materialize that
permission in its module catalog, grant it to the VM service-account role, and
include it in the tenant application's `accessPermissions`; the effective
Access-Token scope is the intersection and there is no VM-side permission
bypass.
Full commercial scheduling support is not established.

Compute currently owns tenant/project limits for instance count, vCPU, memory,
and disk. It does not yet publish an independent resource-pool entity, pool
membership contract, or pool-specific quota. Node eligibility and aggregate
capacity reservation do not constitute the complete resource-pool management
capability described by the product roadmap.

Deployments currently exposes deployment creation and retrieval, but no
published service-to-service callback or observation event that lets Compute or
VM commit provider/task evidence back to the authoritative rollout. The
existing deployment state mutation is an internal service/repository concern.
That callback or event must bind deployment, release, package, Compute task and
operation identities, preserve tenant/project scope, carry source freshness,
and reject stale fencing generations before VM can claim a complete rollout
loop.

## 3. Identity and retry rules

- `tenant_id` is mandatory on every cross-service call. VM never infers it
  from provider configuration or a missing header.
- `subject_id`, optional `project_id`, `correlation_id`, `task_id`,
  Compute Create `operation_id`, and Compute `idempotency_key` remain bound to
  the original allocation task. Each Deployments workload dispatch supplies a
  distinct workload `operation_id`, `idempotency_key`, `correlation_id`, and
  deadline. Compute task authorization uses the original Create operation and
  checks the original subject/project plus the current active instance. The
  artifact delegation and VM execution evidence use the per-dispatch workload
  operation identity.
- Retries of one workload dispatch reuse its operation and idempotency
  identities. A new release creates a new workload operation while retaining
  the Compute Create identities. A retry may advance the Compute fencing
  generation, but may not change the tenant, subject/project, target
  instance/node, provider instance, or immutable release/package identity.
- VM evidence repositories use tenant plus operation uniqueness and atomic
  claim leases. A stale completion token fails the fencing compare-and-swap.
- An expired claim is never retried blindly. The provider/Guest is reconciled
  first. Only an explicit `SafeToRetry` result may replace the claim.

## 4. App target mapping

The current runtime mapping is deliberately narrow and evidence-driven.

| Deployments target | Package | VM execution profile |
| --- | --- | --- |
| API service + container rollout | OCI image with immutable digest | Docker provider pre-provisioned container mode |
| Web app + web-node artifact release | `tar.gz` or materialized dist directory | Authorized artifact resolver plus a released Linux Guest executor |
| Native mobile, desktop, mini-program, store review, OTA, enterprise distribution | Store or client artifact | Deployments-owned distribution flow, no VM Guest deployment |

Adding a mapping requires a published Deployments vocabulary, an artifact
resolver, a Guest access contract, capability evidence, and a real-provider
test. A provider name or mock adapter alone does not advance support status.

## 5. Immutable Artifact Transport Contract

The current published contracts do not provide enough information or delegated
authority for VM to read a Deployments package safely over HTTP. The VM
workload-service exposes an `AuthorizedArtifactResolver` port and verifies
returned package and manifest SHA-256 digests, but no production HTTP resolver
is configured.

The remaining gap is specific to the current contracts:

- `sdkwork-deploy-contract::PackageResponse` publishes `id`, `appId`,
  `platformTargetId`, `packageFormat`, `packageSizeBytes`, `checksumSha256`,
  `manifestSha256`, `driveNodeId`, and the optional `driveNodeVersionId` field
  introduced by Deployments contract commit
  `1be5172c9a9c890c6802aff52219e11201d85fb6`. Older package rows may omit the
  version, so VM must reject them for immutable execution. `packageSizeBytes`
  is already required and supplies the expected package length. The response
  still omits `driveSpaceId` and the Drive scope UUID/path needed by the
  current internal content API, and it has no audience-bound artifact-read
  delegation. Drive's returned stream length must be checked against
  `packageSizeBytes`. The version field identifies content but does not
  authorize access to it.
- Drive App API `GET /app/v3/api/drive/nodes/{nodeId}/content` requires the
  end user's `Authorization` and `Access-Token`, reads the active node content,
  and bounds a response to 5,592,405 bytes per request. The VM Compute operation
  context contains caller identity fields, but it does not carry delegated Drive
  credentials. Compute subject IDs cannot be converted into Drive credentials.
- Drive Internal API
  `GET /internal/v3/api/drive/node_versions/{nodeVersionId}/content` streams
  immutable bytes, but it requires `nodeVersionId`, `scopeType`, `scopeUuid`,
  and `relativePath` (and accepts `pinnedGeneration`). Its current scope types
  are `WEBSITE_ROOT` and `ROOT_SCOPE_SUBSCRIPTION`. It authenticates with an
  application ingress token and does not define subject-scoped artifact
  delegation for Compute workload execution.

A production artifact-read contract still needs both of the following upstream
capabilities before VM can implement an HTTP adapter:

1. Deployments must bind the dispatchable release/package to a complete
   immutable locator and integrity record: `appId`, `platformTargetId`,
   `deploymentId`, `releaseId`, `packageId`, `packageFormat`, `driveSpaceId`,
   `driveNodeId`, `driveNodeVersionId`, `packageSizeBytes`, `checksumSha256`,
   and `manifestSha256`. `packageSizeBytes` is already required by the package
   contract. Deployments now publishes the package's optional immutable
   `driveNodeVersionId`, but dispatchable targets must guarantee it is present
   and must publish the remaining Drive scope locator fields. The Drive
   response `contentLength` must equal `packageSizeBytes`. The package version
   and checksum must remain immutable for the lifetime of that release.
2. Deployments or Compute must provide an audience-bound, short-lived artifact
   read delegation that Drive can validate. Its claims must bind `tenantId`,
   `subjectId`, optional `projectId`, `packageId`, `releaseId`, `driveSpaceId`,
   `driveNodeId`, `driveNodeVersionId`, `checksumSha256`, `operationId`,
   `expiresAt`, and a unique replay identifier. Drive must authorize the
   delegation against tenant ownership and package read policy, then stream the
   exact pinned node version without returning storage coordinates or a
   presigned provider URL.

The Drive response must identify the served `driveNodeVersionId`,
`contentLength`, `contentType`, `checksumSha256`, and a digest-derived `ETag`,
with a streaming body and bounded byte-range support for large packages. VM
must reject a locator, authorization claim, length, or digest mismatch before
guest installation. The delegation must be passed through a trusted
authenticated service contract; plain tenant/subject headers and application
ingress credentials do not establish caller authorization. Until those
upstream contracts are published and pinned, VM returns `ArtifactUnavailable`
and does not attempt package deployment. The Deployments-owned rollout
observation callback is a separate missing contract. It must be exposed as an
authenticated internal RPC, invoked by Compute only after Compute commits its
task result using its lease and fencing compare-and-set.

### VM delegation contract

The VM workload-service accepts a typed `ArtifactReadDelegation` containing
issuer identity, the signed opaque token, and its claims. A delegation binds tenant,
subject, optional project, App/platform target/deployment/release/package,
Drive node and immutable node version, package format and digests, Compute
operation id, exact audience, issued/expiry timestamps, unique replay id,
content length, and the digest-pinned OCI reference when applicable.
`ArtifactDelegationPolicy` enforces the configured audience,
clock-skew and lifetime bounds, and maximum content length. Local validation
checks the exact Compute and Deployments identities before the verifier is
called.

The verifier is responsible for resolving the issuer to configured signing
material, verifying the signed token against all claims, and atomically
reserving its replay id. A `DelegatedArtifactResolver` receives the verified
delegation and must stream only the pinned node version under the delegated
length bound. `resolve_delegated_and_verify` rejects length, package digest, or
manifest digest mismatches before Guest installation. All upstream access and
authorization failures map to sanitized `ArtifactUnavailable` evidence.

The token and delegation are transient request input. Serialization omits the
entire delegation field, so SQL execution `request_json` and serialized
structured logs do not persist it. Custom Debug output redacts the opaque
token. SSH and Docker standard executor constructors require the delegated
verifier and resolver. Pre-delegation resolver constructors are explicitly
named `new_legacy` or `from_client_legacy` and reject requests that include a
delegation.

This is a VM-side port and does not claim a Drive implementation. No HTTP
resolver is enabled until Deployments and Drive publish the issuer, audience,
scope, replay, and immutable content-read contracts described above. Current
Drive ingress credentials and mutable-node content routes cannot satisfy this
boundary.

## 6. Failure and recovery

| Failure | VM result | Upstream action |
| --- | --- | --- |
| Authorization, identity, digest, or ownership mismatch | Sanitized rejection | Mark the Compute task or Deployments target failed with the correlated code. |
| Provider rejects before mutation | Sanitized failure | Apply Compute retry policy if the operation is retryable. |
| Timeout or transport failure after dispatch | `OutcomeUnknown` | Inspect/reconcile provider state before retry. |
| Guest health failure | Failed or rolled back result | Update rollout according to Deployments policy and preserve step evidence. |
| Claim lease expiry | `OutcomeUnknown` until reconcile | Reconcile Guest state, then fence and replace the claim only when safe. |
| Evidence commit failure | Result is unknown to the caller | Re-read evidence and provider state. Never report success from an uncommitted result. |

## 7. Commercial release requirements

A release profile is commercially supported only when the matching
Deployments/Compute contract version, runtime/provider version, OS and
architecture, region/profile, API permissions, real-provider tests,
PostgreSQL isolation/recovery evidence, observability, runbooks, signed
artifacts, SBOM and rollback exercise are attached to the release matrix.
AWS EC2, Alibaba Cloud ECS, additional VM hypervisors, Windows Guest access,
and advanced sandbox targets remain planned until their individual evidence
gates pass.
