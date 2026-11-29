# ADR-20261128: Compute And Runtime Provider Ownership

- Status: accepted
- Date: 2026-11-28
- Requirement: REQ-2026-0001
- Owner: SDKWORK VM project owner
- Specs: REQUIREMENTS_SPEC.md, ARCHITECTURE_DECISION_SPEC.md, APPLICATION_SPEC.md, DATABASE_SPEC.md

## Context

The SDKWORK VM product requirements define a unified compute instance and runtime lifecycle. The existing `sdkwork-compute` module declares compute nodes, compute instances, and allocations as its owned records. Maintaining duplicate instance or node authorities would split identity, authorization, state transitions, and audit evidence across two systems.

## Decision

`sdkwork-compute` remains the authority for compute node, compute instance, and allocation identity and records. SDKWORK VM owns runtime provider interfaces and adapters, provider-specific execution, truthful capability declarations, and runtime observations that are returned through an approved Compute integration contract.

SDKWORK VM must not create competing `compute_node`, `compute_instance`, or `compute_allocation` tables. VM-owned metadata may refer to Compute resource identifiers and tenant context only where needed for the provider integration, with authorization enforced at the public Compute boundary.

## Alternatives

- Make SDKWORK VM the second compute resource authority. Rejected because `sdkwork-compute` already owns these identifiers and records.
- Move the existing Compute records into SDKWORK VM. Rejected because the confirmed boundary keeps SDKWORK Compute as owner.

## Consequences

- Provider implementations stay independently testable behind Rust ports.
- Lifecycle requests need a published SDKWORK Compute service or SDK contract before VM can expose them as a complete product workflow.
- Runtime operations must propagate the caller identity and tenant/project scope from Compute.
- The Compute public integration contract and multi-repository end-to-end workflow remain release prerequisites.
- Existing SDKWORK Compute database and source files are not changed by this decision.

## Verification

- Review each VM schema and API change against the Compute ownership declaration.
- Verify provider tests cover supported capabilities, unsupported capabilities, and normalized failures.
- Verify cross-repository operations using the published Compute contract before release.

## Supersedes / Superseded By

None.

