# SDKWORK VM SSH Guest Access

This crate provides pinned-host SSH/SFTP access for one explicitly configured
Linux guest profile. It installs immutable static-site `tar.gz` artifacts into
an SDKWORK-managed release directory, switches an atomic `current` symlink,
checks the active release, and restores the previous symlink during rollback.

Compute remains authoritative for the instance, node, task, and fencing
generation. Opaque `ssh-static-v2` handles bind the Compute instance and
operation plus a hash of the provider instance identity. Every Guest access
re-resolves and verifies that identity and the Compute node. Earlier
`ssh-static-v1` handles are rejected because they do not bind a provider
instance and cannot prove which Guest they refer to. `SshGuestTargetResolver`
must bind `provider_instance_id` and `compute_node_id` to a protected
least-privilege account profile. Private key
material is resolved to a node-local secret file and never enters this crate's
configuration or logs. SSH host keys are pinned through a temporary known-hosts
file. Unknown host keys and host-key changes fail closed.

The standard `SshGuestWorkloadExecutor::new` composition requires the
audience-bound delegation verifier, a delegated immutable artifact resolver,
and policy bounds. The package digest is verified before archive parsing or
guest mutation. The explicitly named `new_legacy` composition remains for
compatibility profiles and rejects a request carrying a delegation. The
archive parser rejects traversal, links, special files,
duplicates, non-regular entries, oversized input, and packages without a root
`index.html`. OCI images, API services, shell scripts, package installation,
Windows Guests, and non-SSH profiles are unsupported by this crate.

The default test suite covers the archive, quoting, path, identity and fencing
contracts. An opt-in integration test exercises package install, activation,
health and rollback against a real Linux Guest over OpenSSH/SFTP. It does not
provision infrastructure or delete immutable release data. Production support
also requires host-key rotation, permission and cross-tenant negative tests,
lease/fencing recovery, and an operator credential-rotation runbook.

## Linux profile prerequisites

The first supported workload shape is a static web target whose Deployments
package is a digest-verified `tar.gz` with a root `index.html`. The VM service
host must inject a `SshGuestTargetResolver` that maps the Compute tenant,
subject, project, instance and node to one approved Linux guest. The resolved
provider instance and Compute node must match the request context. The resolver
must obtain a least-privilege SSH identity from the host secret manager and
provide a pinned SSH host public key. Linux identity files must have no group
or other permission bits.

The node profile must pre-create the configured deployment root as a real,
non-symlink directory writable by the deployment account. Workloads are
isolated below a tenant/App/platform-target hash, so each target has its own
`current` symlink and fencing state. The profile must
provide OpenSSH `ssh` and `sftp`, POSIX `sh`, `flock`, GNU-compatible `find`,
`grep`, `readlink`, and same-filesystem atomic `mv -T`. The guest's web server
must serve `<deployment-root>/current`. Remote ownership and ACLs must prevent
other tenants or untrusted processes from changing the release root, fencing
state, lock file, or active symlink. The static page health probe verifies the
active symlink and readable `index.html`, not an application-specific network
readiness endpoint.

No production target resolver or secret-manager adapter is wired into the
service host yet. No Linux SSH/SFTP runtime integration test has been run from
this Windows authoring host. Shell-script packages, package installation,
OCI workloads, custom readiness checks, SSH host-key rotation workflows, and
other hypervisors remain unsupported until their immutable package/profile
contracts and real guest evidence are published.

## Opt-in Linux Guest integration test

The ignored `ssh_guest` integration test requires an isolated Linux Guest that
already has OpenSSH `sshd`, OpenSSH `sftp-server`, POSIX `sh`, `flock`, GNU
`find`, `grep`, `readlink`, and same-filesystem `mv -T`. The SSH account must
have a protected private-key file on the test host and write access to a
pre-created, non-symlink deployment root. The test pins the supplied host key
and uses a unique tenant, app, target, operation and immutable release path.
It leaves the release directory in place after rolling back the active
`current` symlink.

Set these environment variables before running the test:

| Variable | Value |
| --- | --- |
| `SDKWORK_VM_SSH_TEST_HOST` | Guest DNS name or IP address |
| `SDKWORK_VM_SSH_TEST_PORT` | SSH port |
| `SDKWORK_VM_SSH_TEST_USER` | Least-privilege deployment account |
| `SDKWORK_VM_SSH_TEST_IDENTITY_FILE` | Host-side private key file with no group/other permission bits on Unix |
| `SDKWORK_VM_SSH_TEST_HOST_KEY_TYPE` | Pinned host-key algorithm, such as `ssh-ed25519` |
| `SDKWORK_VM_SSH_TEST_HOST_KEY_BASE64` | Pinned base64 host-key blob |
| `SDKWORK_VM_SSH_TEST_NODE_ID` | Compute node identity bound to this Guest |
| `SDKWORK_VM_SSH_TEST_PROVIDER_INSTANCE_ID` | Provider instance identity bound to this Guest |
| `SDKWORK_VM_SSH_TEST_DEPLOYMENT_ROOT` | Pre-created guest directory dedicated to SDKWORK releases |

Run it explicitly with:

```powershell
cargo test -p sdkwork-vm-guest-access-ssh --test ssh_guest -- --ignored
```

Missing or malformed configuration fails before an SSH or SFTP process is
started. The test has not been run from the Windows authoring host.

## Verification

```powershell
cargo test -p sdkwork-vm-guest-access-ssh
cargo clippy -p sdkwork-vm-guest-access-ssh --all-targets -- -D warnings
```
