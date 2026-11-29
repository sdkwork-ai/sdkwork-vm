---
id: REQ-2026-0001
title: Integrate compute resources with runtime providers
owner: sdkwork-vm
status: in-progress
source: platform
problem: SDKWORK Compute needs provider-specific execution without duplicating compute nodes, instances, or allocations in another data authority.
goals:
  - Execute supported runtime operations through truthful, versioned provider capabilities.
  - Preserve compute identifiers and caller tenant/project authorization at the integration boundary.
  - Make runtime failures, observed state, and task outcomes inspectable and auditable.
non_goals:
  - Own or duplicate compute node, compute instance, or allocation master records.
  - Claim provider support based only on interface or mock implementations.
users:
  - SDKWORK Compute service
  - Infrastructure operator
acceptance_criteria:
  - An accepted ADR identifies the resource owner and integration port.
  - VM contains no competing compute_node, compute_instance, or compute_allocation authority.
  - Docker and libvirt provider adapters pass tests against their corresponding real runtimes before production support is declared.
  - Unsupported lifecycle operations fail explicitly and are represented in capability results.
  - Production integration preserves caller identity, tenant/project scope, idempotency, and audit correlation.
  - The VM project can be built, tested, packaged, deployed, upgraded, monitored, and recovered using documented procedures.
non_functional_requirements:
  security: Provider credentials are managed as secrets and redacted. Cross-tenant access is denied and tested.
  privacy: Store the minimum Compute reference and provider data needed for runtime execution.
  performance: Measure provider command and inspect latency on supported runtimes before release.
  reliability: Provider failures do not become successful Compute state. Operations and retries are idempotent or explicitly non-retriable.
affected_surfaces:
  - api
  - backend
  - pc
  - h5
trace:
  specs:
    - ../../architecture/decisions/ADR-20261128-compute-runtime-ownership.md
    - ../../architecture/decisions/ADR-20261128-deployment-compute-vm-ownership.md
    - ../../../../sdkwork-specs/INTEGRATION_SPEC.md
    - ../../../../sdkwork-specs/SECURITY_SPEC.md
    - ../../../../sdkwork-specs/TEST_SPEC.md
  components:
    - specs/component.spec.json
verification:
  - cargo test --workspace
  - cargo clippy --workspace --all-targets -- -D warnings
  - node ../sdkwork-specs/tools/verify-repo.mjs --root .
  - Real Docker and libvirt provider contract suites in the supported Linux CI environment
---

SDKWORK VM will deliver the provider execution boundary independently while the Compute public service contract is prepared. Production lifecycle and console acceptance depends on end-to-end verification through that contract.

