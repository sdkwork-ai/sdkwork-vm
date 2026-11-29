# sdkwork-vm Documentation

## Audience Routing

| I am… | Read first | Then read |
| --- | --- | --- |
| Product or business | [product/prd/PRD.md](product/prd/PRD.md) | [commercial-readiness PRD extension](product/prd/PRD-commercial-platform-and-provider-readiness.md) and [product/requirements/](product/requirements/) |
| Architect | [architecture/tech/TECH_ARCHITECTURE.md](architecture/tech/TECH_ARCHITECTURE.md) | [architecture/decisions/](architecture/decisions/) |
| Cross-repository integrator | [Deployments, Compute And VM integration](architecture/integrations/DEPLOYMENTS_COMPUTE_VM_INTEGRATION.md) | [architecture/decisions/](architecture/decisions/) |
| Developer | [guides/developer/README.md](guides/developer/README.md) | [engineering/plans/](engineering/plans/) |
| Operator | [guides/operator/README.md](guides/operator/README.md) | [runbooks/](runbooks/) |
| Integrator | [guides/integrator/README.md](guides/integrator/README.md) | repository `apis/` and `sdks/` |
| Runtime host operator | [service host README](../crates/sdkwork-vm-service-host/README.md) | [operator guides](guides/operator/README.md) |
| Agent | [../AGENTS.md](../AGENTS.md) | [INDEX.yaml](INDEX.yaml) |

## Canon Documents

| Document | Path |
| --- | --- |
| Product PRD | [product/prd/PRD.md](product/prd/PRD.md) |
| Technical architecture | [architecture/tech/TECH_ARCHITECTURE.md](architecture/tech/TECH_ARCHITECTURE.md) |
| Commercial support matrix | [product/prd/PRD-commercial-platform-and-provider-readiness.md](product/prd/PRD-commercial-platform-and-provider-readiness.md) |
| Integration contract | [architecture/integrations/DEPLOYMENTS_COMPUTE_VM_INTEGRATION.md](architecture/integrations/DEPLOYMENTS_COMPUTE_VM_INTEGRATION.md) |

## Related Specs

- `DOCUMENTATION_SPEC.md`
- `SDKWORK_WORKSPACE_SPEC.md`
- `REQUIREMENTS_SPEC.md`
- `ARCHITECTURE_DECISION_SPEC.md`

## Verification

```bash
node ../sdkwork-specs/tools/check-repository-docs-standard.mjs --root .
```
