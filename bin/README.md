# bin/ — standardized entrypoints (`sdkwork-specs/MODULE_BIN_SPEC.md`)

`sdkwork-vm` ships the standard nine `bin/` entrypoints. Shared behavior
lives in `sdkwork-specs/bin/lib/sdkwork-common.sh`; this directory only
carries identity (`bin/lib/module.sh`) and thin dispatches.

| Script | Purpose |
| --- | --- |
| `docker-image.sh` | build / push / save / load / update / inspect `registry.sdkwork.com/apps/sdkwork-vm-standalone:<version>` |
| `docker-deploy.sh` | install / upgrade / rollback / status / logs / down / start / stop / restart the Docker bundle on `wsl` or `ssh://[user@]host` |
| `apps-build.sh` | validate/build declared `pc`, `h5`, and `server` surfaces |
| `apps-package.sh` | package PC/H5 static clients into `target/bin-packages/` (+ sidecar `.sha256`) |
| `apps-deploy.sh` | route client publication through Deployments; standalone server deployment is disabled until a service binary exists |
| `apps-pkg-installer.sh` | package native OS installers (`windows|linux|macos|android|ios`) into `target/bin-installers/` |
| `config.sh` / `doctor.sh` / `backup.sh` | operations lifecycle (`OPERATIONS_SPEC.md` §3–§5) |

Declared app types: `pc`, `h5`, `server`. Default image tag comes from
`agent.app.config.json` → `release.currentVersion`.

Flags: `--environment development|test|staging|demo|production` ·
`--profile standalone|cloud` · `--host wsl|ssh://[user@]host[:port]` ·
`--yes` · `--dry-run`. Each run appends its command, flags, and exit status
to `target/bin-evidence/evidence.log`. Run `bin/<script>.sh doctor` for the
environment self-check.

> Hooks marked "no canonical command wired yet" in `bin/lib/module.sh`
> fail fast with guidance; wire them to the repository's canonical
> build/package/deploy commands as they land (MODULE_BIN_SPEC.md §3).
