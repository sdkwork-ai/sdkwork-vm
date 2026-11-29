# SDKWORK VM

repository-kind: application

SDKWORK VM implements runtime provider integrations for SDKWORK Compute. The product requirements are tracked in the project PRD. Compute remains the authority for compute nodes, instances, and allocations. VM owns runtime provider adapters and execution capabilities.

## Canonical documentation

- [Documentation index](docs/README.md)
- [Product requirements](docs/product/prd/PRD.md)
- [Technical architecture](docs/architecture/tech/TECH_ARCHITECTURE.md)
- [Active engineering requirements](docs/product/requirements/)
- [Architecture decisions](docs/architecture/decisions/)

## Repository layout

- `apis/`: authored API authority and generation inputs.
- `apps/`: application surfaces such as the PC and H5 consoles.
- `crates/`: Rust provider, service, route, persistence, and host components.
- `database/`: VM-owned provider integration metadata only. Compute node, instance, and allocation records remain in SDKWORK Compute.
- `deployments/`, `etc/`, `examples/`, `jobs/`, `sdks/`, `tests/`, and `tools/`: deployable profiles, usage examples, asynchronous jobs, generated SDK families, verification, and repository tooling when introduced.

## Development

`pnpm dev` starts the provider diagnostics CLI. Rust build, test, check, and verification commands are declared in `package.json`. Local PostgreSQL, Linux virtualization, and container runtimes are needed for their corresponding integration suites.

The internal VM service host is composed from
`sdkwork-vm-service-host`. It exposes authenticated provider capability,
workload execute, and expired-claim recovery routes. The host delegates
Compute authorization and durable task ownership to `sdkwork-compute` and
does not create duplicate Compute or Deployments records.

