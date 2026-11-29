use async_trait::async_trait;
use sha2::{Digest, Sha256};

use crate::{ExecutionContext, WorkloadArtifact, WorkloadArtifactFormat, WorkloadError};

/// Bytes resolved from an authorized Deployments artifact source.
///
/// The payload is the exact immutable content represented by
/// [`WorkloadArtifact::digest_sha256`]. For an OCI package, this should be the
/// canonical manifest bytes or another package representation whose digest is
/// the one published by Deployments. When Deployments publishes a separate
/// canonical manifest digest, `manifest` must contain those canonical bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedArtifact {
    /// Artifact format returned by the source.
    pub format: WorkloadArtifactFormat,
    /// Immutable package or manifest bytes.
    pub payload: Vec<u8>,
    /// Optional canonical manifest bytes published alongside the package.
    pub manifest: Option<Vec<u8>>,
}

impl ResolvedArtifact {
    /// Verifies the resolved content against the immutable Deployments record.
    ///
    /// This method performs no authorization. Authorization belongs to the
    /// [`AuthorizedArtifactResolver`] implementation, which must bind the
    /// request to the tenant, subject, project and Drive node before returning
    /// bytes.
    ///
    /// # Errors
    ///
    /// Returns a sanitized workload error when the format, package digest or
    /// canonical manifest digest does not match the published artifact.
    pub fn verify_against(&self, expected: &WorkloadArtifact) -> Result<(), WorkloadError> {
        expected.validate()?;
        if self.format != expected.format {
            return Err(WorkloadError::InvalidRequest);
        }

        if sha256_bytes(&self.payload) != expected.digest_sha256 {
            return Err(WorkloadError::ArtifactIntegrityFailure);
        }

        match (&expected.manifest_sha256, &self.manifest) {
            (Some(expected_digest), Some(manifest))
                if sha256_bytes(manifest) == *expected_digest =>
            {
                Ok(())
            }
            (Some(_), Some(_)) => Err(WorkloadError::ArtifactIntegrityFailure),
            (Some(_), None) => Err(WorkloadError::ArtifactUnavailable),
            (None, _) => Ok(()),
        }
    }
}

/// Resolves Deployments-owned package bytes for a Compute-authorized workload.
///
/// Implementations are responsible for authenticating the caller against the
/// upstream Deployments/Drive contract and for enforcing tenant and project
/// isolation. A resolver must return only the package identified by the
/// supplied immutable IDs and Drive node. It must not accept a mutable tag or
/// infer a different package from a caller-provided path.
#[async_trait]
pub trait AuthorizedArtifactResolver: Send + Sync {
    /// Reads and returns the immutable artifact content.
    ///
    /// The service calls [`ResolvedArtifact::verify_against`] after this method
    /// returns. Implementations should map authorization failures, missing
    /// Drive nodes and unavailable upstream APIs to `ArtifactUnavailable`
    /// without exposing provider credentials or raw upstream responses.
    async fn resolve(
        &self,
        context: &ExecutionContext,
        artifact: &WorkloadArtifact,
    ) -> Result<ResolvedArtifact, WorkloadError>;
}

/// Resolves an artifact and verifies its immutable package evidence.
///
/// This helper is intended to be called immediately before guest installation.
/// The returned bytes are transient execution input and must not be persisted
/// in VM evidence records.
///
/// # Errors
///
/// Returns a sanitized resolver or integrity error.
pub async fn resolve_and_verify<R: AuthorizedArtifactResolver + ?Sized>(
    resolver: &R,
    context: &ExecutionContext,
    artifact: &WorkloadArtifact,
) -> Result<ResolvedArtifact, WorkloadError> {
    context.validate()?;
    artifact.validate()?;
    if artifact.drive_node_version_id.is_none() {
        return Err(WorkloadError::ArtifactUnavailable);
    }
    let resolved_artifact = resolver.resolve(context, artifact).await?;
    resolved_artifact.verify_against(artifact)?;
    Ok(resolved_artifact)
}

fn sha256_bytes(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    fn artifact(
        format: WorkloadArtifactFormat,
        payload: &[u8],
        manifest: Option<&[u8]>,
    ) -> WorkloadArtifact {
        WorkloadArtifact {
            app_id: "app-1".to_owned(),
            platform_target_id: "target-1".to_owned(),
            deployment_id: "deployment-1".to_owned(),
            release_id: "release-1".to_owned(),
            package_id: "package-1".to_owned(),
            drive_node_id: "drive-node-1".to_owned(),
            drive_node_version_id: Some("drive-version-1".to_owned()),
            format,
            digest_sha256: sha256_bytes(payload),
            manifest_sha256: manifest.map(sha256_bytes),
        }
    }

    fn context() -> ExecutionContext {
        ExecutionContext {
            tenant_id: "tenant-1".to_owned(),
            subject_id: "subject-1".to_owned(),
            project_id: Some("project-1".to_owned()),
            compute_instance_id: "instance-1".to_owned(),
            compute_node_id: "node-1".to_owned(),
            provider_type: "docker".to_owned(),
            compute_task_id: "task-1".to_owned(),
            operation_id: "operation-1".to_owned(),
            idempotency_key: "idempotency-1".to_owned(),
            fencing_generation: 1,
            correlation_id: "trace-1".to_owned(),
            deadline_unix_ms: 1_900_000_000_000,
        }
    }

    struct FakeResolver {
        calls: Arc<Mutex<Vec<(ExecutionContext, WorkloadArtifact)>>>,
        result: Result<ResolvedArtifact, WorkloadError>,
    }

    #[async_trait]
    impl AuthorizedArtifactResolver for FakeResolver {
        async fn resolve(
            &self,
            context: &ExecutionContext,
            artifact: &WorkloadArtifact,
        ) -> Result<ResolvedArtifact, WorkloadError> {
            self.calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push((context.clone(), artifact.clone()));
            self.result.clone()
        }
    }

    #[test]
    fn verifies_payload_and_manifest_digests() {
        let payload = b"oci-manifest";
        let manifest = b"canonical-manifest";
        let expected = artifact(WorkloadArtifactFormat::OciImage, payload, Some(manifest));
        let resolved = ResolvedArtifact {
            format: WorkloadArtifactFormat::OciImage,
            payload: payload.to_vec(),
            manifest: Some(manifest.to_vec()),
        };

        assert_eq!(resolved.verify_against(&expected), Ok(()));
    }

    #[test]
    fn rejects_payload_digest_mismatch() {
        let expected = artifact(WorkloadArtifactFormat::TarGz, b"published", None);
        let resolved = ResolvedArtifact {
            format: WorkloadArtifactFormat::TarGz,
            payload: b"tampered".to_vec(),
            manifest: None,
        };

        assert_eq!(
            resolved.verify_against(&expected),
            Err(WorkloadError::ArtifactIntegrityFailure)
        );
    }

    #[test]
    fn rejects_manifest_digest_mismatch() {
        let expected = artifact(
            WorkloadArtifactFormat::OciImage,
            b"published",
            Some(b"published-manifest"),
        );
        let resolved = ResolvedArtifact {
            format: WorkloadArtifactFormat::OciImage,
            payload: b"published".to_vec(),
            manifest: Some(b"different-manifest".to_vec()),
        };

        assert_eq!(
            resolved.verify_against(&expected),
            Err(WorkloadError::ArtifactIntegrityFailure)
        );
    }

    #[test]
    fn rejects_artifact_format_mismatch() {
        let expected = artifact(WorkloadArtifactFormat::TarGz, b"published", None);
        let resolved = ResolvedArtifact {
            format: WorkloadArtifactFormat::OciImage,
            payload: b"published".to_vec(),
            manifest: None,
        };

        assert_eq!(
            resolved.verify_against(&expected),
            Err(WorkloadError::InvalidRequest)
        );
    }

    #[test]
    fn rejects_missing_required_manifest() {
        let expected = artifact(
            WorkloadArtifactFormat::DistDirectory,
            b"directory-archive",
            Some(b"manifest"),
        );
        let resolved = ResolvedArtifact {
            format: WorkloadArtifactFormat::DistDirectory,
            payload: b"directory-archive".to_vec(),
            manifest: None,
        };

        assert_eq!(
            resolved.verify_against(&expected),
            Err(WorkloadError::ArtifactUnavailable)
        );
    }

    #[tokio::test]
    async fn resolver_is_called_with_authorized_context_and_verified() {
        let payload = b"published";
        let expected = artifact(WorkloadArtifactFormat::OciImage, payload, None);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let resolver = FakeResolver {
            calls: Arc::clone(&calls),
            result: Ok(ResolvedArtifact {
                format: WorkloadArtifactFormat::OciImage,
                payload: payload.to_vec(),
                manifest: None,
            }),
        };

        let resolved_artifact = resolve_and_verify(&resolver, &context(), &expected).await;
        assert!(resolved_artifact.is_ok());
        let expected_call = (context(), expected);
        assert_eq!(
            calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_slice(),
            &[expected_call]
        );
    }

    #[tokio::test]
    async fn missing_drive_version_is_rejected_before_artifact_access() {
        let payload = b"published";
        let mut expected = artifact(WorkloadArtifactFormat::TarGz, payload, None);
        expected.drive_node_version_id = None;
        let calls = Arc::new(Mutex::new(Vec::new()));
        let resolver = FakeResolver {
            calls: Arc::clone(&calls),
            result: Ok(ResolvedArtifact {
                format: WorkloadArtifactFormat::TarGz,
                payload: payload.to_vec(),
                manifest: None,
            }),
        };

        assert_eq!(
            resolve_and_verify(&resolver, &context(), &expected).await,
            Err(WorkloadError::ArtifactUnavailable)
        );
        assert!(
            calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty()
        );
    }

    #[tokio::test]
    async fn invalid_compute_identity_is_rejected_before_artifact_access() {
        let payload = b"published";
        let expected = artifact(WorkloadArtifactFormat::OciImage, payload, None);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let resolver = FakeResolver {
            calls: Arc::clone(&calls),
            result: Ok(ResolvedArtifact {
                format: WorkloadArtifactFormat::OciImage,
                payload: payload.to_vec(),
                manifest: None,
            }),
        };
        let mut invalid_context = context();
        invalid_context.tenant_id.clear();

        assert_eq!(
            resolve_and_verify(&resolver, &invalid_context, &expected).await,
            Err(WorkloadError::InvalidRequest)
        );
        assert!(
            calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty()
        );
    }

    #[tokio::test]
    async fn resolver_failure_does_not_expose_upstream_details() {
        let payload = b"published";
        let expected = artifact(WorkloadArtifactFormat::OciImage, payload, None);
        let resolver = FakeResolver {
            calls: Arc::new(Mutex::new(Vec::new())),
            result: Err(WorkloadError::ArtifactUnavailable),
        };

        assert_eq!(
            resolve_and_verify(&resolver, &context(), &expected).await,
            Err(WorkloadError::ArtifactUnavailable)
        );
    }
}
