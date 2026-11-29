# Cross-Repository Pinning

SDKWORK VM consumes the public Compute and Deployments contracts through Rust crates that are currently maintained in sibling repositories. The Cargo workspace keeps these dependencies as local paths because the Deployments contract itself uses shared SDKWORK utility crates. Release and CI builds therefore create the expected sibling layout and verify the exact source commits before compiling.

The pin manifest is [etc/sdkwork.cross-repository-pins.json](../../etc/sdkwork.cross-repository-pins.json). `pnpm verify` runs `scripts/verify-cross-repo-pins.mjs` before Rust tests and lint. The check validates the repository path, current `HEAD`, and expected Git remote. A dirty checkout is permitted for local development, but the pinned commit must be checked out. CI uses the same manifest values with detached checkout refs.

Updating a cross-repository contract requires an owner-reviewed commit in the source repository, a manifest update, a matching CI checkout ref, and a fresh full verification. The release artifact must record the three resolved commit IDs alongside its checksum and SBOM provenance.
