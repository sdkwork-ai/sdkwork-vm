use async_trait::async_trait;
use sha2::{Digest, Sha256};
use std::{fmt, sync::Arc, time::SystemTime};

use crate::{ExecutionContext, WorkloadArtifact, WorkloadArtifactFormat, WorkloadError};

/// Policy enforced for a short-lived artifact-read delegation.
///
/// The policy is supplied by the service host so the accepted audience and
/// transport limits are explicit deployment configuration. A policy with an
/// invalid value is rejected before a verifier or resolver is called.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArtifactDelegationPolicy {
    /// Exact service audience that issued the delegation.
    pub expected_audience: String,
    /// Maximum clock skew accepted for issued and expiry timestamps.
    pub max_clock_skew_ms: i64,
    /// Maximum lifetime from issued-at to expiry.
    pub max_lifetime_ms: i64,
    /// Maximum package content length accepted by this service profile.
    pub max_content_length_bytes: u64,
}

impl ArtifactDelegationPolicy {
    /// Validates the policy before it is used for authorization.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` when the audience or any configured bound is
    /// empty, negative, or zero.
    pub fn validate(&self) -> Result<(), WorkloadError> {
        if !valid_id(&self.expected_audience)
            || self.max_clock_skew_ms < 0
            || self.max_lifetime_ms <= 0
            || self.max_content_length_bytes == 0
        {
            return Err(WorkloadError::InvalidRequest);
        }
        Ok(())
    }
}

/// Audience-bound, immutable artifact-read authorization issued by an
/// upstream authority.
///
/// This is a typed contract only. Signature verification and replay
/// reservation belong to [`ArtifactReadDelegationVerifier`]. The immutable
/// Drive node version is mandatory, so a mutable node reference cannot be
/// used as a package source.
#[derive(Clone, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactReadDelegation {
    /// Trusted upstream issuer identity. The verifier must resolve this to a
    /// configured signing key, never to caller-selected key material.
    pub issuer: String,
    /// Tenant bound by the upstream authorization decision.
    pub tenant_id: String,
    /// Authenticated subject bound by the upstream authorization decision.
    pub subject_id: String,
    /// Optional project scope bound by the upstream authorization decision.
    pub project_id: Option<String>,
    /// Deployments application identity.
    pub app_id: String,
    /// Deployments platform-target identity.
    pub platform_target_id: String,
    /// Deployments application deployment identity.
    pub deployment_id: String,
    /// Deployments immutable release identity.
    pub release_id: String,
    /// Deployments immutable package identity.
    pub package_id: String,
    /// Drive node identity.
    pub drive_node_id: String,
    /// Immutable Drive node-version identity.
    pub drive_node_version_id: String,
    /// Deployments package format bound by the signed authorization.
    pub format: WorkloadArtifactFormat,
    /// Immutable OCI registry reference, when the authorized package is an
    /// OCI image. Its digest must equal `digest_sha256`.
    pub runtime_reference: Option<String>,
    /// Package content digest bound by the delegation.
    pub digest_sha256: String,
    /// Optional canonical manifest digest bound by the delegation.
    pub manifest_sha256: Option<String>,
    /// Compute operation that is authorized to read the package.
    pub operation_id: String,
    /// Exact service audience that may consume this delegation.
    pub audience: String,
    /// Issuance timestamp as Unix milliseconds.
    pub issued_at_unix_ms: i64,
    /// Expiry timestamp as Unix milliseconds.
    pub expires_at_unix_ms: i64,
    /// Unique replay identifier. The verifier must reserve it atomically.
    pub replay_id: String,
    /// Expected immutable package content length.
    pub content_length_bytes: u64,
    /// Signed compact or opaque bearer representation issued by `issuer`.
    /// This is accepted only by the verifier and is never serialized from a
    /// workload request or shown in Debug output.
    #[serde(skip_serializing, default)]
    pub signed_token: String,
}

impl fmt::Debug for ArtifactReadDelegation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArtifactReadDelegation")
            .field("issuer", &self.issuer)
            .field("tenant_id", &self.tenant_id)
            .field("subject_id", &self.subject_id)
            .field("project_id", &self.project_id)
            .field("app_id", &self.app_id)
            .field("platform_target_id", &self.platform_target_id)
            .field("deployment_id", &self.deployment_id)
            .field("release_id", &self.release_id)
            .field("package_id", &self.package_id)
            .field("drive_node_id", &self.drive_node_id)
            .field("drive_node_version_id", &self.drive_node_version_id)
            .field("format", &self.format)
            .field("runtime_reference", &self.runtime_reference)
            .field("digest_sha256", &self.digest_sha256)
            .field("manifest_sha256", &self.manifest_sha256)
            .field("operation_id", &self.operation_id)
            .field("audience", &self.audience)
            .field("issued_at_unix_ms", &self.issued_at_unix_ms)
            .field("expires_at_unix_ms", &self.expires_at_unix_ms)
            .field("replay_id", &self.replay_id)
            .field("content_length_bytes", &self.content_length_bytes)
            .field("signed_token", &"[REDACTED]")
            .finish()
    }
}

impl ArtifactReadDelegation {
    /// Validates the self-contained shape of a delegation.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` when an identity, digest, timestamp, replay
    /// id, or content length is malformed.
    pub fn validate(&self) -> Result<(), WorkloadError> {
        if !valid_id(&self.issuer)
            || self.signed_token.trim().is_empty()
            || self.signed_token.len() > 16_384
            || self
                .signed_token
                .bytes()
                .any(|byte| byte.is_ascii_control())
            || !valid_id(&self.tenant_id)
            || !valid_id(&self.subject_id)
            || self
                .project_id
                .as_deref()
                .is_some_and(|value| !valid_id(value))
            || !valid_id(&self.app_id)
            || !valid_id(&self.platform_target_id)
            || !valid_id(&self.deployment_id)
            || !valid_id(&self.release_id)
            || !valid_id(&self.package_id)
            || !valid_id(&self.drive_node_id)
            || !valid_id(&self.drive_node_version_id)
            || !sha256(&self.digest_sha256)
            || self
                .manifest_sha256
                .as_deref()
                .is_some_and(|digest| !sha256(digest))
            || !valid_id(&self.operation_id)
            || !valid_id(&self.audience)
            || self.issued_at_unix_ms <= 0
            || self.expires_at_unix_ms <= self.issued_at_unix_ms
            || !valid_id(&self.replay_id)
            || self.content_length_bytes == 0
            || match (self.format, self.runtime_reference.as_deref()) {
                (WorkloadArtifactFormat::OciImage, Some(reference)) => {
                    !image_reference_matches_digest(reference, &self.digest_sha256)
                }
                (WorkloadArtifactFormat::OciImage, None) | (_, Some(_)) => true,
                (_, None) => false,
            }
        {
            return Err(WorkloadError::InvalidRequest);
        }
        Ok(())
    }

    /// Validates identity bindings without making a time or issuer decision.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` for malformed claims and
    /// `ArtifactUnavailable` when the claim does not match the Compute
    /// operation or immutable Deployments package.
    pub fn validate_for_structure_and_identity(
        &self,
        context: &ExecutionContext,
        artifact: &WorkloadArtifact,
    ) -> Result<(), WorkloadError> {
        context.validate()?;
        artifact.validate()?;
        self.validate()?;
        let version_id = artifact
            .drive_node_version_id
            .as_deref()
            .ok_or(WorkloadError::ArtifactUnavailable)?;
        if self.tenant_id != context.tenant_id
            || self.subject_id != context.subject_id
            || self.project_id != context.project_id
            || self.app_id != artifact.app_id
            || self.platform_target_id != artifact.platform_target_id
            || self.deployment_id != artifact.deployment_id
            || self.release_id != artifact.release_id
            || self.package_id != artifact.package_id
            || self.drive_node_id != artifact.drive_node_id
            || self.drive_node_version_id != version_id
            || self.format != artifact.format
            || self.digest_sha256 != artifact.digest_sha256
            || self.manifest_sha256 != artifact.manifest_sha256
            || self.operation_id != context.operation_id
        {
            return Err(WorkloadError::ArtifactUnavailable);
        }
        Ok(())
    }

    /// Validates time, audience, and exact identity binding for one request.
    ///
    /// # Errors
    ///
    /// Returns `InvalidRequest` for malformed request data. Returns
    /// `ArtifactUnavailable` when the delegation is expired, exceeds policy,
    /// has the wrong audience, or does not bind to the request identities.
    pub fn validate_for(
        &self,
        context: &ExecutionContext,
        artifact: &WorkloadArtifact,
        policy: &ArtifactDelegationPolicy,
        now_unix_ms: i64,
    ) -> Result<(), WorkloadError> {
        context.validate()?;
        artifact.validate()?;
        policy.validate()?;
        self.validate()?;
        if now_unix_ms <= 0
            || self.audience != policy.expected_audience
            || self.issued_at_unix_ms > now_unix_ms.saturating_add(policy.max_clock_skew_ms)
            || self.expires_at_unix_ms <= now_unix_ms.saturating_sub(policy.max_clock_skew_ms)
            || self
                .expires_at_unix_ms
                .saturating_sub(self.issued_at_unix_ms)
                > policy.max_lifetime_ms
            || self.content_length_bytes > policy.max_content_length_bytes
            || self.format != artifact.format
        {
            return Err(WorkloadError::ArtifactUnavailable);
        }

        self.validate_for_structure_and_identity(context, artifact)
    }

    /// Checks the returned bytes against the delegated content length.
    ///
    /// # Errors
    ///
    /// Returns `ArtifactIntegrityFailure` when the returned length differs
    /// from the delegated immutable content length.
    pub fn verify_payload_length(&self, payload: &[u8]) -> Result<(), WorkloadError> {
        let actual_length =
            u64::try_from(payload.len()).map_err(|_| WorkloadError::ArtifactIntegrityFailure)?;
        if actual_length != self.content_length_bytes {
            return Err(WorkloadError::ArtifactIntegrityFailure);
        }
        Ok(())
    }
}

/// Verifies the signed opaque token against the parsed claims and atomically
/// reserves a delegation's replay identifier.
///
/// Implementations must resolve `issuer` only through configured trust
/// metadata, verify the signature over claims including the exact audience,
/// tenant ownership, package identity, operation id, expiry, and replay id,
/// then atomically reserve that replay id. Caller-supplied claims must not be
/// trusted solely because their `signed_token` field is present. Implementers
/// return sanitized [`WorkloadError`] values and do not expose credentials or
/// raw upstream responses.
#[async_trait]
pub trait ArtifactReadDelegationVerifier: Send + Sync {
    /// Verifies and reserves one delegation for this execution request.
    async fn verify_and_reserve(
        &self,
        context: &ExecutionContext,
        artifact: &WorkloadArtifact,
        delegation: &ArtifactReadDelegation,
    ) -> Result<(), WorkloadError>;
}

/// Resolves package bytes using the already verified audience-bound
/// delegation.
///
/// A production implementation must use the immutable node-version locator,
/// enforce the delegated content-length bound while streaming, and map
/// upstream authorization or transport failures to `ArtifactUnavailable`.
#[async_trait]
pub trait DelegatedArtifactResolver: Send + Sync {
    /// Reads the exact package represented by the delegation.
    async fn resolve_delegated(
        &self,
        context: &ExecutionContext,
        artifact: &WorkloadArtifact,
        delegation: &ArtifactReadDelegation,
    ) -> Result<ResolvedArtifact, WorkloadError>;
}

/// Performs local delegation checks and invokes the trusted verifier.
///
/// # Errors
///
/// Returns `InvalidRequest` for malformed identities or policy. Returns
/// `ArtifactUnavailable` for expired, mismatched, or rejected delegations.
pub async fn verify_artifact_read_delegation<V: ArtifactReadDelegationVerifier + ?Sized>(
    verifier: &V,
    context: &ExecutionContext,
    artifact: &WorkloadArtifact,
    delegation: &ArtifactReadDelegation,
    policy: &ArtifactDelegationPolicy,
    now_unix_ms: i64,
) -> Result<(), WorkloadError> {
    delegation.validate_for(context, artifact, policy, now_unix_ms)?;
    verifier
        .verify_and_reserve(context, artifact, delegation)
        .await
}

/// Verifies a delegation, resolves the immutable package, and checks its
/// length and digest before returning transient execution bytes.
///
/// # Errors
///
/// Returns the sanitized verifier or resolver failure. It returns
/// `ArtifactIntegrityFailure` when the returned payload length or digest does
/// not match the immutable delegation and artifact record.
pub async fn resolve_delegated_and_verify<
    V: ArtifactReadDelegationVerifier + ?Sized,
    R: DelegatedArtifactResolver + ?Sized,
>(
    verifier: &V,
    resolver: &R,
    context: &ExecutionContext,
    artifact: &WorkloadArtifact,
    delegation: &ArtifactReadDelegation,
    policy: &ArtifactDelegationPolicy,
    now_unix_ms: i64,
) -> Result<ResolvedArtifact, WorkloadError> {
    verify_artifact_read_delegation(verifier, context, artifact, delegation, policy, now_unix_ms)
        .await?;
    let resolved_artifact = resolver
        .resolve_delegated(context, artifact, delegation)
        .await?;
    delegation.verify_payload_length(&resolved_artifact.payload)?;
    resolved_artifact.verify_against(artifact)?;
    Ok(resolved_artifact)
}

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

/// Artifact access composition used by Guest executors.
///
/// Legacy access is available only through the explicitly named constructor.
/// Production profiles should compose a delegation verifier and delegated
/// resolver.
#[derive(Clone)]
pub enum WorkloadArtifactAccess {
    /// Explicit compatibility path for profiles that predate delegation.
    Legacy(Arc<dyn AuthorizedArtifactResolver>),
    /// Audience-bound production access.
    Delegated {
        /// Trusted signature and replay verifier.
        verifier: Arc<dyn ArtifactReadDelegationVerifier>,
        /// Immutable package resolver.
        resolver: Arc<dyn DelegatedArtifactResolver>,
        /// Audience, lifetime, skew, and content-size bounds.
        policy: ArtifactDelegationPolicy,
    },
}

impl fmt::Debug for WorkloadArtifactAccess {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Legacy(_) => formatter.write_str("WorkloadArtifactAccess::Legacy([resolver])"),
            Self::Delegated { policy, .. } => formatter
                .debug_struct("WorkloadArtifactAccess::Delegated")
                .field("policy", policy)
                .field("verifier", &"[configured]")
                .field("resolver", &"[configured]")
                .finish(),
        }
    }
}

impl WorkloadArtifactAccess {
    /// Constructs the explicit legacy resolver composition.
    #[must_use]
    pub fn legacy(resolver: Arc<dyn AuthorizedArtifactResolver>) -> Self {
        Self::Legacy(resolver)
    }

    /// Constructs an audience-bound resolver composition.
    #[must_use]
    pub fn delegated(
        verifier: Arc<dyn ArtifactReadDelegationVerifier>,
        resolver: Arc<dyn DelegatedArtifactResolver>,
        policy: ArtifactDelegationPolicy,
    ) -> Self {
        Self::Delegated {
            verifier,
            resolver,
            policy,
        }
    }

    /// Resolves a request using the configured access mode.
    ///
    /// # Errors
    ///
    /// Returns `ArtifactUnavailable` when a delegated profile lacks a claim
    /// or a legacy profile receives one. Propagates sanitized authorization,
    /// source, size, and integrity failures.
    pub async fn resolve(
        &self,
        context: &ExecutionContext,
        artifact: &WorkloadArtifact,
        delegation: Option<&ArtifactReadDelegation>,
    ) -> Result<ResolvedArtifact, WorkloadError> {
        match self {
            Self::Legacy(resolver) if delegation.is_none() => {
                resolve_and_verify(resolver.as_ref(), context, artifact).await
            }
            Self::Legacy(_) => Err(WorkloadError::ArtifactUnavailable),
            Self::Delegated {
                verifier,
                resolver,
                policy,
            } => {
                let delegation = delegation.ok_or(WorkloadError::ArtifactUnavailable)?;
                let now_unix_ms = SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|_| WorkloadError::Unavailable)?
                    .as_millis();
                let now_unix_ms =
                    i64::try_from(now_unix_ms).map_err(|_| WorkloadError::Unavailable)?;
                resolve_delegated_and_verify(
                    verifier.as_ref(),
                    resolver.as_ref(),
                    context,
                    artifact,
                    delegation,
                    policy,
                    now_unix_ms,
                )
                .await
            }
        }
    }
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

fn valid_id(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 256
        && !value.bytes().any(|byte| byte.is_ascii_control())
}

fn sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn image_reference_matches_digest(reference: &str, expected_digest: &str) -> bool {
    let Some((name, digest)) = reference.rsplit_once("@sha256:") else {
        return false;
    };
    !name.is_empty()
        && name.len() <= 2_048
        && !name.contains('@')
        && !name.contains("://")
        && !name
            .bytes()
            .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
        && digest == expected_digest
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
            compute_create_operation_id: None,
            operation_id: "operation-1".to_owned(),
            idempotency_key: "idempotency-1".to_owned(),
            fencing_generation: 1,
            correlation_id: "trace-1".to_owned(),
            deadline_unix_ms: 1_900_000_000_000,
        }
    }

    fn delegation(
        context: &ExecutionContext,
        artifact: &WorkloadArtifact,
        content_length_bytes: u64,
    ) -> ArtifactReadDelegation {
        ArtifactReadDelegation {
            issuer: "deployments-test-issuer".to_owned(),
            tenant_id: context.tenant_id.clone(),
            subject_id: context.subject_id.clone(),
            project_id: context.project_id.clone(),
            app_id: artifact.app_id.clone(),
            platform_target_id: artifact.platform_target_id.clone(),
            deployment_id: artifact.deployment_id.clone(),
            release_id: artifact.release_id.clone(),
            package_id: artifact.package_id.clone(),
            drive_node_id: artifact.drive_node_id.clone(),
            drive_node_version_id: artifact.drive_node_version_id.clone().unwrap_or_default(),
            format: artifact.format,
            runtime_reference: (artifact.format == WorkloadArtifactFormat::OciImage)
                .then(|| format!("registry.invalid/app@sha256:{}", artifact.digest_sha256)),
            digest_sha256: artifact.digest_sha256.clone(),
            manifest_sha256: artifact.manifest_sha256.clone(),
            operation_id: context.operation_id.clone(),
            audience: "sdkwork-drive-artifact".to_owned(),
            issued_at_unix_ms: 999_500,
            expires_at_unix_ms: 1_005_000,
            replay_id: "replay-1".to_owned(),
            content_length_bytes,
            signed_token: "signed-token-for-tests".to_owned(),
        }
    }

    fn delegation_policy() -> ArtifactDelegationPolicy {
        ArtifactDelegationPolicy {
            expected_audience: "sdkwork-drive-artifact".to_owned(),
            max_clock_skew_ms: 1_000,
            max_lifetime_ms: 10_000,
            max_content_length_bytes: 1_024,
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

    struct FakeDelegationVerifier {
        calls: Arc<Mutex<Vec<String>>>,
        result: Result<(), WorkloadError>,
    }

    #[async_trait]
    impl ArtifactReadDelegationVerifier for FakeDelegationVerifier {
        async fn verify_and_reserve(
            &self,
            _context: &ExecutionContext,
            _artifact: &WorkloadArtifact,
            delegation: &ArtifactReadDelegation,
        ) -> Result<(), WorkloadError> {
            self.calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(delegation.replay_id.clone());
            if delegation.issuer != "deployments-test-issuer"
                || delegation.signed_token != "signed-token-for-tests"
            {
                return Err(WorkloadError::ArtifactUnavailable);
            }
            self.result
        }
    }

    struct FakeDelegatedResolver {
        calls: Arc<Mutex<Vec<String>>>,
        result: Result<ResolvedArtifact, WorkloadError>,
    }

    #[async_trait]
    impl DelegatedArtifactResolver for FakeDelegatedResolver {
        async fn resolve_delegated(
            &self,
            _context: &ExecutionContext,
            _artifact: &WorkloadArtifact,
            delegation: &ArtifactReadDelegation,
        ) -> Result<ResolvedArtifact, WorkloadError> {
            self.calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(delegation.drive_node_version_id.clone());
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

    #[tokio::test]
    async fn delegation_binds_identity_and_reserves_replay_id() {
        let payload = b"published";
        let expected = artifact(WorkloadArtifactFormat::TarGz, payload, None);
        let context = context();
        let read_delegation = delegation(&context, &expected, payload.len() as u64);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let verifier = FakeDelegationVerifier {
            calls: Arc::clone(&calls),
            result: Ok(()),
        };

        assert_eq!(
            verify_artifact_read_delegation(
                &verifier,
                &context,
                &expected,
                &read_delegation,
                &delegation_policy(),
                1_000_000,
            )
            .await,
            Ok(())
        );
        assert_eq!(
            calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_slice(),
            &["replay-1".to_owned()]
        );
    }

    #[tokio::test]
    async fn delegation_rejects_audience_and_identity_mismatch_before_verifier() {
        let payload = b"published";
        let expected = artifact(WorkloadArtifactFormat::TarGz, payload, None);
        let context = context();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let verifier = FakeDelegationVerifier {
            calls: Arc::clone(&calls),
            result: Ok(()),
        };
        let mut wrong_audience = delegation(&context, &expected, payload.len() as u64);
        wrong_audience.audience = "other-service".to_owned();

        assert_eq!(
            verify_artifact_read_delegation(
                &verifier,
                &context,
                &expected,
                &wrong_audience,
                &delegation_policy(),
                1_000_000,
            )
            .await,
            Err(WorkloadError::ArtifactUnavailable)
        );

        let mut wrong_operation = delegation(&context, &expected, payload.len() as u64);
        wrong_operation.operation_id = "operation-other".to_owned();
        assert_eq!(
            verify_artifact_read_delegation(
                &verifier,
                &context,
                &expected,
                &wrong_operation,
                &delegation_policy(),
                1_000_000,
            )
            .await,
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
    async fn delegation_expiry_and_length_policy_are_fail_closed() {
        let payload = b"published";
        let expected = artifact(WorkloadArtifactFormat::TarGz, payload, None);
        let context = context();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let verifier = FakeDelegationVerifier {
            calls: Arc::clone(&calls),
            result: Ok(()),
        };
        let mut expired = delegation(&context, &expected, payload.len() as u64);
        expired.issued_at_unix_ms = 998_000;
        expired.expires_at_unix_ms = 999_000;
        assert_eq!(
            verify_artifact_read_delegation(
                &verifier,
                &context,
                &expected,
                &expired,
                &delegation_policy(),
                1_000_000,
            )
            .await,
            Err(WorkloadError::ArtifactUnavailable)
        );

        let oversized = delegation(&context, &expected, 2_048);
        assert_eq!(
            verify_artifact_read_delegation(
                &verifier,
                &context,
                &expected,
                &oversized,
                &delegation_policy(),
                1_000_000,
            )
            .await,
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
    async fn delegated_resolution_checks_payload_length_and_digest() {
        let payload = b"published";
        let expected = artifact(WorkloadArtifactFormat::TarGz, payload, None);
        let context = context();
        let read_delegation = delegation(&context, &expected, payload.len() as u64);
        let verifier = FakeDelegationVerifier {
            calls: Arc::new(Mutex::new(Vec::new())),
            result: Ok(()),
        };
        let resolver = FakeDelegatedResolver {
            calls: Arc::new(Mutex::new(Vec::new())),
            result: Ok(ResolvedArtifact {
                format: WorkloadArtifactFormat::TarGz,
                payload: payload.to_vec(),
                manifest: None,
            }),
        };

        assert!(
            resolve_delegated_and_verify(
                &verifier,
                &resolver,
                &context,
                &expected,
                &read_delegation,
                &delegation_policy(),
                1_000_000,
            )
            .await
            .is_ok()
        );

        let wrong_length = delegation(&context, &expected, payload.len() as u64 + 1);
        let resolver = FakeDelegatedResolver {
            calls: Arc::new(Mutex::new(Vec::new())),
            result: Ok(ResolvedArtifact {
                format: WorkloadArtifactFormat::TarGz,
                payload: payload.to_vec(),
                manifest: None,
            }),
        };
        assert_eq!(
            resolve_delegated_and_verify(
                &verifier,
                &resolver,
                &context,
                &expected,
                &wrong_length,
                &delegation_policy(),
                1_000_000,
            )
            .await,
            Err(WorkloadError::ArtifactIntegrityFailure)
        );
    }

    #[tokio::test]
    async fn delegated_resolution_maps_verifier_failure_without_resolving() {
        let payload = b"published";
        let expected = artifact(WorkloadArtifactFormat::TarGz, payload, None);
        let context = context();
        let delegation = delegation(&context, &expected, payload.len() as u64);
        let verifier = FakeDelegationVerifier {
            calls: Arc::new(Mutex::new(Vec::new())),
            result: Err(WorkloadError::ArtifactUnavailable),
        };
        let calls = Arc::new(Mutex::new(Vec::new()));
        let resolver = FakeDelegatedResolver {
            calls: Arc::clone(&calls),
            result: Ok(ResolvedArtifact {
                format: WorkloadArtifactFormat::TarGz,
                payload: payload.to_vec(),
                manifest: None,
            }),
        };

        assert_eq!(
            resolve_delegated_and_verify(
                &verifier,
                &resolver,
                &context,
                &expected,
                &delegation,
                &delegation_policy(),
                1_000_000,
            )
            .await,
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
    async fn signed_token_is_verified_before_delegated_content_is_resolved() {
        let payload = b"published";
        let expected = artifact(WorkloadArtifactFormat::TarGz, payload, None);
        let context = context();
        let mut delegation = delegation(&context, &expected, payload.len() as u64);
        delegation.signed_token = "invalid-signature".to_owned();
        let verifier = FakeDelegationVerifier {
            calls: Arc::new(Mutex::new(Vec::new())),
            result: Ok(()),
        };
        let calls = Arc::new(Mutex::new(Vec::new()));
        let resolver = FakeDelegatedResolver {
            calls: Arc::clone(&calls),
            result: Ok(ResolvedArtifact {
                format: WorkloadArtifactFormat::TarGz,
                payload: payload.to_vec(),
                manifest: None,
            }),
        };

        assert_eq!(
            resolve_delegated_and_verify(
                &verifier,
                &resolver,
                &context,
                &expected,
                &delegation,
                &delegation_policy(),
                1_000_000,
            )
            .await,
            Err(WorkloadError::ArtifactUnavailable)
        );
        assert!(
            calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty()
        );
    }

    #[test]
    fn delegation_debug_never_exposes_signed_token() {
        let expected = artifact(WorkloadArtifactFormat::TarGz, b"payload", None);
        let delegation = delegation(&context(), &expected, 7);

        let debug = format!("{delegation:?}");
        assert!(!debug.contains("signed-token-for-tests"));
        assert!(debug.contains("[REDACTED]"));
    }
}
