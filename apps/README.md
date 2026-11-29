# Application Roots

This directory owns architecture-specific SDKWORK VM client roots.

| Application root | Purpose | Status |
| --- | --- | --- |
| `sdkwork-vm-pc` | PC browser and desktop-oriented VM console | Static operational surface implemented |
| `sdkwork-vm-h5` | Adaptive mobile web surface | Static operational surface implemented |

Both roots use the shared static console under `sdkwork-vm-console/`. The
console calls the authenticated Compute provisioning/runtime-task and VM
provider inventory/capability routes using an operator-provided bearer token.
It does not own App, Deployment, Compute Instance, Allocation, or durable task
records.

The current delivery is a dependency-free browser surface for operator and
integration validation. A production React app shell, generated SDK facade,
IAM login integration, and signed client package remain release work before
commercial publication.

Build and package PC or H5 static output through `bin/apps-build.sh` and
`bin/apps-package.sh`. Direct publication and rollout remain unavailable until
the Deployments artifact and observation contracts are implemented.

