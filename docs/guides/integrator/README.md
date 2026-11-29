# Integrator Guide

SDK consumption, API boundaries, and integration examples.

## Deployment handoff

Use the [Deployments, Compute And VM integration contract](../../architecture/integrations/DEPLOYMENTS_COMPUTE_VM_INTEGRATION.md) as the request-ordering reference.

1. Read the active App target, ready package, release digest, and dispatchable
   Deployment through the published Deployments contract.
2. Ask Compute to allocate and prepare the target instance. The Compute task
   response supplies the tenant, subject, project, instance, node, provider,
   provider instance, operation, idempotency, deadline, and fencing context.
3. Build the VM `GuestWorkloadRequest` with the immutable Deployments artifact
   reference and call the authenticated VM service-host execute route.
4. On `OutcomeUnknown`, call the VM recovery route only after the caller's
   Compute task policy permits reconciliation. A successful VM response is
   execution evidence. Deployments and Compute still commit their own state.

The service-host routes and composition contract are documented in the
[service host README](../../../crates/sdkwork-vm-service-host/README.md).

VM must not be called with a mutable package tag, an inferred tenant, a
provider instance belonging to another Compute instance, or a release that
has not passed Deployments validation.
