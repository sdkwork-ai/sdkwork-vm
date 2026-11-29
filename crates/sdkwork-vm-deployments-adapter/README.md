# SDKWORK VM Deployments Adapter

This crate maps resolved SDKWORK Deployments response records to typed VM deployment candidates. It consumes the official `sdkwork-deploy-contract` vocabularies and does not define or copy App, release, package, deployment, Compute instance, or allocation records.

The mapper accepts only an active API service with an active API target, a ready OCI image package, an active release, and a pending/submitting `CONTAINER_ROLLOUT` targeting `CONTAINER`. It also recognizes active web applications with a ready `DIST_DIR` or `TAR_GZ` package as static web candidates for `ARTIFACT_RELEASE` to `WEB_NODE`. Executable P0 mappings are narrower: OCI image deployment requires a digest-matching Docker Compute Create, while static Guest deployment requires a libvirt Create and currently supports only `TAR_GZ`.

Successful results are classification candidates only. They do not resolve package bytes, authorize Drive access, produce an immutable registry image reference, or schedule Compute work. The mapper carries Deployments' optional immutable `driveNodeVersionId` through the VM workload contract. Older package records without that field remain inspectable, but `resolve_and_verify` returns `ArtifactUnavailable` before calling a resolver, so mutable Drive node content cannot be installed. Missing Drive node references return `ArtifactNotResolved`.

`RuntimeDeploymentIntent::execute` is the composition step after Compute has
authorized and prepared the instance. It delegates install/start/health and
rollback evidence to `sdkwork-vm-workload-service`, while Deployments and
Compute remain responsible for committing their own rollout and task state.

Store, OTA, enterprise distribution, store submission, mini-program review, native mobile, desktop, Flutter, and mini-program client delivery return explicit `NotSupported` reasons. No candidate represents a runtime capability or a successful deployment.

## Verification

```powershell
cargo test -p sdkwork-vm-deployments-adapter
```
