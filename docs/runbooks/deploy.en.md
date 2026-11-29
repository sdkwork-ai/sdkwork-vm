# SDKWORK VM Deployment Status

The current runnable surface is a PC/H5 static console preview. The authenticated service host has not been composed into a deployable production binary, and release publication remains disabled.

## Local Preview

```bash
pnpm install --frozen-lockfile
pnpm run dev:standalone
```

SDKWORK topology prints the PC console at `http://127.0.0.1:4173/apps/sdkwork-vm-pc/` and the H5 console at `http://127.0.0.1:4173/apps/sdkwork-vm-h5/`. Run `pnpm stop` when finished to stop processes owned by the development session.

Cloud development starts the same static preview and loads service URLs from `etc/topology/cloud.development.env`.

```bash
pnpm run dev:cloud
pnpm stop
```

## Production Deployment

There is no deployable VM service host or published client artifact yet. SDKWORK `bin/apps-package.sh server` and `bin/apps-deploy.sh server install` fail closed until the service binary and systemd unit are published. Do not install `sdkwork-vm-cli` diagnostics as the control plane.

Upgrade, version rollback, and production health checks remain unavailable until the service artifact, authentication composition, Compute worker process, and health probes pass release acceptance. `sdkwork-compute` owns Compute instance and task state.
