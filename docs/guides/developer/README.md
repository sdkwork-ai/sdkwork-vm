# Developer Guide

Local setup, verification, and contribution workflow.

Install locked workspace dependencies with `pnpm install --frozen-lockfile`.
Run the PC/H5 preview through the SDKWORK lifecycle facade with
`pnpm run dev:standalone`, then stop only this repository's processes with
`pnpm stop`. `pnpm run dev:cloud` starts the same preview using the cloud
development topology profile.

Build and package a static console with `bin/apps-build.sh pc development` and
`bin/apps-package.sh pc development`. Use `h5` for the mobile-browser bundle.
Publishing those bundles through Deployments remains disabled until immutable
artifact delegation and rollout observation are available.

Rust checks and tests run through `pnpm build`, `pnpm test`, and `pnpm check`.
The standalone Rust CLI remains a provider diagnostics utility. The
authenticated service-host is a library and is not yet a production daemon.
