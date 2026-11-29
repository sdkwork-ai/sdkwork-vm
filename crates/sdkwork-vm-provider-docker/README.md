# SDKWORK VM Docker Provider

This crate executes create, inspect, start, stop, restart, and delete operations through Docker Engine. It does not own SDKWORK Compute records.

Creation requires a SHA-256-pinned image already available to the Docker Engine. Pulling images, injecting credentials, managing host secrets, and exposing a Docker socket are outside this adapter's trust boundary. Access to a Docker Engine is privileged host access.

`DockerProvider::connect_local` connects to the local Docker endpoint. Production hosts should construct a Bollard client with their approved endpoint and transport policy, then inject it through `DockerProvider::from_client`.

## Guest workload mode

`DockerGuestWorkloadExecutor` implements the immutable-image workload mode used
by `sdkwork-vm-workload-service`. Its standard constructors require an
`ArtifactReadDelegationVerifier`, a `DelegatedArtifactResolver`, and an explicit
audience/lifetime/size policy. The signed delegation binds the digest-pinned
OCI reference. The executor verifies the signature/replay grant and package
bytes before inspecting the Compute-owned container, then verifies the
container's tenant, instance and node labels and image digest before starting
it. Health succeeds only when the image exposes a Docker healthcheck whose
status is `healthy`.

The pre-delegation `OciArtifactResolver` is available only through
`from_client_legacy` and `connect_local_legacy`. Those constructors reject a
request carrying a delegation. No production verifier or delegated resolver
is currently composed by the service host.

This mode does not pull images, replace containers or delete Compute-owned
instances. Its rollback operation re-inspects the owned container and records a
successful reconciliation because installation is verification of the already
provisioned immutable image. A future Guest Agent or Linux access provider is
required for installing files or packages inside an existing VM guest.

