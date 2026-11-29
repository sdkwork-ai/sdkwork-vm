//! Compute-owned durable task authorization over the published internal API.

use std::{
    collections::BTreeMap,
    fs,
    net::IpAddr,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use reqwest::{Client, Response, StatusCode, Url, redirect::Policy};
use sdkwork_compute_service::{
    RuntimeOperationRequest, RuntimeOperationTask, RuntimeOperationTaskState,
    RuntimeWorkloadAuthorizationRequest,
};
use serde::Deserialize;

use crate::{
    AuthenticatedCaller, CallerPrincipalType, ComputeAuthorizationError, ComputeOperationAuthorizer,
};
use sdkwork_vm_workload_service::GuestWorkloadRequest;

const COMPUTE_API_URL_ENV: &str = "SDKWORK_VM_COMPUTE_API_URL";
const COMPUTE_CREDENTIALS_FILE_ENV: &str = "SDKWORK_VM_COMPUTE_TENANT_CREDENTIALS_FILE";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const MAX_CREDENTIALS_FILE_BYTES: u64 = 1024 * 1024;

/// Tenant-bound IAM credentials used by VM to query Compute task authority.
///
/// The ingress API key and service-account access token are held in memory
/// only. The debug representation intentionally does not expose either token.
#[derive(Clone)]
pub struct ComputeServiceCredentials {
    ingress_token: String,
    service_access_token: String,
}

impl ComputeServiceCredentials {
    /// Creates a credential pair after validating its header-safe shape.
    ///
    /// # Errors
    ///
    /// Returns a sanitized configuration error for an empty, oversized, or
    /// header-unsafe credential.
    pub fn new(ingress_token: &str, service_access_token: &str) -> Result<Self, String> {
        Ok(Self {
            ingress_token: normalize_secret(ingress_token, "Compute ingress token")?,
            service_access_token: normalize_secret(
                service_access_token,
                "Compute service access token",
            )?,
        })
    }
}

impl std::fmt::Debug for ComputeServiceCredentials {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ComputeServiceCredentials")
            .field("ingress_token", &"[REDACTED]")
            .field("service_access_token", &"[REDACTED]")
            .finish()
    }
}

/// Authorizes runtime and Guest commands against Compute's durable task API.
///
/// The client never trusts tenant or task identity from a request on its own.
/// It obtains the persisted operation using a service principal credential and
/// compares the complete owner-issued request before permitting provider or
/// Guest execution.
pub struct HttpComputeTaskAuthorizer {
    client: Client,
    compute_origin: Url,
    credentials_by_tenant: BTreeMap<String, ComputeServiceCredentials>,
    timeout: Duration,
}

impl HttpComputeTaskAuthorizer {
    /// Loads the Compute authority and tenant credentials from process config.
    ///
    /// `SDKWORK_VM_COMPUTE_API_URL` must be an HTTPS origin, or loopback HTTP
    /// for local development. `SDKWORK_VM_COMPUTE_TENANT_CREDENTIALS_FILE`
    /// points to a mounted JSON secret with tenant-keyed credentials.
    ///
    /// # Errors
    ///
    /// Returns a sanitized error when configuration cannot be validated.
    pub fn from_env() -> Result<Self, String> {
        let compute_origin = std::env::var(COMPUTE_API_URL_ENV)
            .map_err(|_| format!("{COMPUTE_API_URL_ENV} is required"))?;
        let credentials_file = std::env::var(COMPUTE_CREDENTIALS_FILE_ENV)
            .map_err(|_| format!("{COMPUTE_CREDENTIALS_FILE_ENV} is required"))?;
        Self::from_config(&compute_origin, Path::new(&credentials_file))
    }

    /// Loads a VM-to-Compute credential map from an explicitly mounted file.
    ///
    /// # Errors
    ///
    /// Returns a sanitized error for an invalid origin, unreadable file, or
    /// malformed tenant credential map.
    pub fn from_config(compute_origin: &str, credentials_file: &Path) -> Result<Self, String> {
        let compute_origin = validate_compute_origin(compute_origin)?;
        let credentials_by_tenant = read_tenant_credentials(credentials_file)?;
        Self::new(compute_origin, credentials_by_tenant, REQUEST_TIMEOUT)
    }

    /// Constructs the client from a validated origin and credential inventory.
    ///
    /// # Errors
    ///
    /// Returns a sanitized configuration error for invalid input.
    pub fn new(
        compute_origin: Url,
        credentials_by_tenant: BTreeMap<String, ComputeServiceCredentials>,
        timeout: Duration,
    ) -> Result<Self, String> {
        validate_origin(&compute_origin)?;
        if credentials_by_tenant.is_empty()
            || credentials_by_tenant
                .keys()
                .any(|tenant_id| !valid_tenant_id(tenant_id))
            || timeout.is_zero()
        {
            return Err("Compute task authority configuration is invalid".to_owned());
        }
        let client = Client::builder()
            .redirect(Policy::none())
            .build()
            .map_err(|_| "Compute HTTP client could not be initialized".to_owned())?;
        Ok(Self {
            client,
            compute_origin,
            credentials_by_tenant,
            timeout,
        })
    }

    async fn load_task(
        &self,
        tenant_id: &str,
        task_id: &str,
        operation_id: &str,
        deadline_unix_ms: i64,
    ) -> Result<RuntimeOperationTask, ComputeAuthorizationError> {
        let credentials = self
            .credentials_by_tenant
            .get(tenant_id)
            .ok_or(ComputeAuthorizationError::Denied)?;
        let timeout = remaining_timeout(deadline_unix_ms, self.timeout)?;
        let url = task_lookup_url(&self.compute_origin, task_id, operation_id)?;
        let response = self
            .client
            .get(url)
            .header("X-SDKWork-Ingress-Token", &credentials.ingress_token)
            .header("Access-Token", &credentials.service_access_token)
            .timeout(timeout)
            .send()
            .await
            .map_err(|_| ComputeAuthorizationError::Unavailable)?;
        decode_task_response(response).await
    }

    async fn authorize_workload_target(
        &self,
        request: &GuestWorkloadRequest,
    ) -> Result<(), ComputeAuthorizationError> {
        let deadline_unix_ms = request.context.deadline_unix_ms;
        let credentials = self
            .credentials_by_tenant
            .get(&request.context.tenant_id)
            .ok_or(ComputeAuthorizationError::Denied)?;
        let timeout = remaining_timeout(deadline_unix_ms, self.timeout)?;
        let url = workload_authorization_url(
            &self.compute_origin,
            &request.context.compute_task_id,
            request.context.compute_create_operation_id(),
        )?;
        let body = RuntimeWorkloadAuthorizationRequest {
            subject_id: request.context.subject_id.clone(),
            project_id: request.context.project_id.clone(),
            instance_id: request.context.compute_instance_id.clone(),
            node_id: request.context.compute_node_id.clone(),
            provider_type: request.context.provider_type.clone(),
            provider_instance_id: request.provider_instance_id.clone(),
            fencing_generation: request.context.fencing_generation,
            deadline_unix_ms,
        };
        let response = self
            .client
            .post(url)
            .header("X-SDKWork-Ingress-Token", &credentials.ingress_token)
            .header("Access-Token", &credentials.service_access_token)
            .timeout(timeout)
            .json(&body)
            .send()
            .await
            .map_err(|_| ComputeAuthorizationError::Unavailable)?;
        decode_workload_authorization_response(response).await
    }
}

#[async_trait::async_trait]
impl ComputeOperationAuthorizer for HttpComputeTaskAuthorizer {
    async fn authorize_runtime_operation(
        &self,
        caller: &AuthenticatedCaller,
        request: &RuntimeOperationRequest,
    ) -> Result<(), ComputeAuthorizationError> {
        verify_machine_tenant(caller, &request.context.tenant_id)?;
        let task = self
            .load_task(
                &request.context.tenant_id,
                &request.context.task_id,
                &request.context.operation_id,
                request.context.deadline_unix_ms,
            )
            .await?;
        if task.tenant_id != request.context.tenant_id
            || task.task_id != request.context.task_id
            || task.operation_id != request.context.operation_id
            || task.request != *request
            || task.state != RuntimeOperationTaskState::Running
            || task.worker_id.as_deref().is_none_or(str::is_empty)
            || task.attempts <= 0
            || task
                .lease_expires_at_unix_ms
                .is_none_or(|expiry| expiry <= unix_time_millis())
        {
            return Err(ComputeAuthorizationError::Denied);
        }
        Ok(())
    }

    async fn authorize_workload_execution(
        &self,
        caller: &AuthenticatedCaller,
        request: &GuestWorkloadRequest,
    ) -> Result<(), ComputeAuthorizationError> {
        verify_machine_tenant(caller, &request.context.tenant_id)?;
        self.authorize_workload_target(request).await
    }
}

fn verify_machine_tenant(
    caller: &AuthenticatedCaller,
    request_tenant_id: &str,
) -> Result<(), ComputeAuthorizationError> {
    caller
        .validate()
        .map_err(|_| ComputeAuthorizationError::Denied)?;
    if caller.principal_type == CallerPrincipalType::User || caller.tenant_id != request_tenant_id {
        return Err(ComputeAuthorizationError::Denied);
    }
    Ok(())
}

fn task_lookup_url(
    origin: &Url,
    task_id: &str,
    operation_id: &str,
) -> Result<Url, ComputeAuthorizationError> {
    if !valid_id(task_id) || !valid_id(operation_id) {
        return Err(ComputeAuthorizationError::Denied);
    }
    let mut url = origin.clone();
    url.path_segments_mut()
        .map_err(|()| ComputeAuthorizationError::Unavailable)?
        .clear()
        .extend([
            "internal",
            "v3",
            "api",
            "compute",
            "runtime-tasks",
            task_id,
            "operations",
            operation_id,
        ]);
    Ok(url)
}

fn workload_authorization_url(
    origin: &Url,
    task_id: &str,
    operation_id: &str,
) -> Result<Url, ComputeAuthorizationError> {
    if !valid_id(task_id) || !valid_id(operation_id) {
        return Err(ComputeAuthorizationError::Denied);
    }
    let mut url = origin.clone();
    url.path_segments_mut()
        .map_err(|()| ComputeAuthorizationError::Unavailable)?
        .clear()
        .extend([
            "internal",
            "v3",
            "api",
            "compute",
            "runtime-tasks",
            task_id,
            "operations",
        ]);
    url.path_segments_mut()
        .map_err(|()| ComputeAuthorizationError::Unavailable)?
        .push(operation_id)
        .push("authorize-workload");
    Ok(url)
}

async fn decode_task_response(
    response: Response,
) -> Result<RuntimeOperationTask, ComputeAuthorizationError> {
    let status = response.status();
    if status == StatusCode::NOT_FOUND
        || status == StatusCode::UNAUTHORIZED
        || status == StatusCode::FORBIDDEN
    {
        return Err(ComputeAuthorizationError::Denied);
    }
    if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
        return Err(ComputeAuthorizationError::Unavailable);
    }
    if !status.is_success()
        || response
            .content_length()
            .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(ComputeAuthorizationError::Denied);
    }
    let mut response = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| ComputeAuthorizationError::Unavailable)?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            return Err(ComputeAuthorizationError::Unavailable);
        }
        bytes.extend_from_slice(&chunk);
    }
    let envelope: ComputeTaskEnvelope =
        serde_json::from_slice(&bytes).map_err(|_| ComputeAuthorizationError::Unavailable)?;
    if envelope.code != 0 {
        return Err(ComputeAuthorizationError::Unavailable);
    }
    Ok(envelope.data.item)
}

async fn decode_workload_authorization_response(
    response: Response,
) -> Result<(), ComputeAuthorizationError> {
    let status = response.status();
    if status == StatusCode::NOT_FOUND
        || status == StatusCode::UNAUTHORIZED
        || status == StatusCode::FORBIDDEN
    {
        return Err(ComputeAuthorizationError::Denied);
    }
    if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
        return Err(ComputeAuthorizationError::Unavailable);
    }
    if !status.is_success()
        || response
            .content_length()
            .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(ComputeAuthorizationError::Denied);
    }
    let mut response = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| ComputeAuthorizationError::Unavailable)?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            return Err(ComputeAuthorizationError::Unavailable);
        }
        bytes.extend_from_slice(&chunk);
    }
    let envelope: WorkloadAuthorizationEnvelope =
        serde_json::from_slice(&bytes).map_err(|_| ComputeAuthorizationError::Unavailable)?;
    if envelope.code != 0 || !envelope.data.accepted {
        return Err(ComputeAuthorizationError::Denied);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ComputeTaskEnvelope {
    code: i32,
    data: ComputeTaskData,
}

#[derive(Deserialize)]
struct ComputeTaskData {
    item: RuntimeOperationTask,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkloadAuthorizationEnvelope {
    code: i32,
    data: WorkloadAuthorizationData,
}

#[derive(Deserialize)]
struct WorkloadAuthorizationData {
    accepted: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TenantCredentialsFile {
    tenants: BTreeMap<String, TenantCredentialsEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TenantCredentialsEntry {
    ingress_token: String,
    service_access_token: String,
}

fn read_tenant_credentials(
    path: &Path,
) -> Result<BTreeMap<String, ComputeServiceCredentials>, String> {
    let metadata = fs::metadata(path)
        .map_err(|_| format!("{COMPUTE_CREDENTIALS_FILE_ENV} could not be read"))?;
    if metadata.len() > MAX_CREDENTIALS_FILE_BYTES {
        return Err(format!("{COMPUTE_CREDENTIALS_FILE_ENV} is too large"));
    }
    let content = fs::read_to_string(path)
        .map_err(|_| format!("{COMPUTE_CREDENTIALS_FILE_ENV} could not be read"))?;
    let document: TenantCredentialsFile = serde_json::from_str(&content)
        .map_err(|_| format!("{COMPUTE_CREDENTIALS_FILE_ENV} is invalid"))?;
    if document.tenants.is_empty() {
        return Err(format!(
            "{COMPUTE_CREDENTIALS_FILE_ENV} has no tenant entries"
        ));
    }
    document
        .tenants
        .into_iter()
        .map(|(tenant_id, entry)| {
            if !valid_tenant_id(&tenant_id) {
                return Err(format!(
                    "{COMPUTE_CREDENTIALS_FILE_ENV} contains an invalid tenant key"
                ));
            }
            Ok((
                tenant_id,
                ComputeServiceCredentials::new(&entry.ingress_token, &entry.service_access_token)?,
            ))
        })
        .collect()
}

fn validate_compute_origin(value: &str) -> Result<Url, String> {
    let origin = Url::parse(value.trim())
        .map_err(|_| format!("{COMPUTE_API_URL_ENV} must be a valid HTTP(S) origin"))?;
    validate_origin(&origin)?;
    Ok(origin)
}

fn validate_origin(origin: &Url) -> Result<(), String> {
    let secure = origin.scheme() == "https";
    let loopback_http = origin.scheme() == "http"
        && origin.host_str().is_some_and(|host| {
            host == "localhost"
                || host
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse::<IpAddr>()
                    .is_ok_and(|address| address.is_loopback())
        });
    if !(secure || loopback_http)
        || origin.host_str().is_none()
        || !origin.username().is_empty()
        || origin.password().is_some()
        || !matches!(origin.path(), "" | "/")
        || origin.query().is_some()
        || origin.fragment().is_some()
    {
        return Err(format!(
            "{COMPUTE_API_URL_ENV} must be HTTPS or loopback HTTP without path or credentials"
        ));
    }
    Ok(())
}

fn normalize_secret(secret: &str, label: &str) -> Result<String, String> {
    let secret = secret.trim();
    if secret.is_empty()
        || secret.len() > 8192
        || secret
            .bytes()
            .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
    {
        return Err(format!("{label} is invalid"));
    }
    Ok(secret.to_owned())
}

fn valid_tenant_id(value: &str) -> bool {
    valid_id(value) && value.len() <= 128
}

fn valid_id(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 256
        && !value.bytes().any(|byte| byte.is_ascii_control())
}

fn remaining_timeout(
    deadline_unix_ms: i64,
    maximum: Duration,
) -> Result<Duration, ComputeAuthorizationError> {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .ok_or(ComputeAuthorizationError::Unavailable)?;
    let remaining_ms = deadline_unix_ms
        .checked_sub(now_ms)
        .filter(|remaining| *remaining > 0)
        .ok_or(ComputeAuthorizationError::Denied)?;
    let remaining = Duration::from_millis(
        u64::try_from(remaining_ms).map_err(|_| ComputeAuthorizationError::Unavailable)?,
    );
    Ok(remaining.min(maximum))
}

fn unix_time_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::{
        ComputeServiceCredentials, HttpComputeTaskAuthorizer, task_lookup_url,
        validate_compute_origin, workload_authorization_url,
    };
    use crate::{AuthenticatedCaller, CallerPrincipalType, ComputeOperationAuthorizer};
    use axum::http::StatusCode;
    use reqwest::Url;
    use sdkwork_compute_service::{
        RuntimeInstanceSpec, RuntimeOperation, RuntimeOperationContext, RuntimeOperationRequest,
        RuntimeOperationTask, RuntimeOperationTaskState, RuntimeWorkloadAuthorizationRequest,
    };
    use sdkwork_vm_workload_service::{
        ExecutionContext, GuestWorkloadRequest, RollbackPolicy, WorkloadArtifact,
        WorkloadArtifactFormat,
    };
    use std::{collections::BTreeMap, time::Duration};

    #[test]
    fn compute_origin_requires_secure_or_loopback_http() {
        assert!(validate_compute_origin("https://compute.example").is_ok());
        assert!(validate_compute_origin("http://127.0.0.1:3910").is_ok());
        assert!(validate_compute_origin("http://compute.example").is_err());
        assert!(validate_compute_origin("https://compute.example/path").is_err());
    }

    #[test]
    fn task_url_encodes_owner_identities_as_path_segments() {
        let origin = Url::parse("https://compute.example/").expect("valid test origin");
        let url = task_lookup_url(&origin, "task one", "operation/one").expect("safe URL");
        assert_eq!(
            url.path(),
            "/internal/v3/api/compute/runtime-tasks/task%20one/operations/operation%2Fone"
        );
    }

    #[test]
    fn workload_authorization_url_encodes_task_and_operation_path_segments() {
        let origin = Url::parse("https://compute.example/").expect("valid test origin");
        let url =
            workload_authorization_url(&origin, "task one", "operation/one").expect("safe URL");
        assert_eq!(
            url.path(),
            "/internal/v3/api/compute/runtime-tasks/task%20one/operations/operation%2Fone/authorize-workload"
        );
    }

    fn caller(principal_type: CallerPrincipalType) -> AuthenticatedCaller {
        AuthenticatedCaller {
            tenant_id: "tenant-1".to_owned(),
            subject_id: "vm-service".to_owned(),
            principal_type,
            project_id: None,
        }
    }

    fn request() -> RuntimeOperationRequest {
        RuntimeOperationRequest {
            provider_type: "docker".to_owned(),
            node_id: "node-1".to_owned(),
            context: RuntimeOperationContext {
                tenant_id: "tenant-1".to_owned(),
                subject_id: "user-1".to_owned(),
                project_id: None,
                correlation_id: "trace-1".to_owned(),
                task_id: "task-1".to_owned(),
                operation_id: "operation-1".to_owned(),
                idempotency_key: "idem-1".to_owned(),
                fencing_generation: 4,
                deadline_unix_ms: super::unix_time_millis() + 10_000,
            },
            instance_id: "instance-1".to_owned(),
            provider_instance_id: None,
            operation: RuntimeOperation::Create(RuntimeInstanceSpec {
                image: format!("registry.test/app@sha256:{}", "a".repeat(64)),
                command: Vec::new(),
                cpu_millis: 1000,
                memory_bytes: 64 * 1024 * 1024,
                disk_bytes: None,
                labels: BTreeMap::new(),
            }),
        }
    }

    fn task(request: RuntimeOperationRequest) -> RuntimeOperationTask {
        RuntimeOperationTask {
            tenant_id: request.context.tenant_id.clone(),
            task_id: request.context.task_id.clone(),
            operation_id: request.context.operation_id.clone(),
            request,
            state: RuntimeOperationTaskState::Running,
            observation: None,
            failure: None,
            lease_generation: 1,
            attempts: 1,
            worker_id: Some("compute-worker".to_owned()),
            lease_expires_at_unix_ms: Some(super::unix_time_millis() + 5000),
        }
    }

    fn workload_request() -> GuestWorkloadRequest {
        GuestWorkloadRequest {
            context: ExecutionContext {
                tenant_id: "tenant-1".to_owned(),
                subject_id: "user-1".to_owned(),
                project_id: None,
                compute_instance_id: "instance-1".to_owned(),
                compute_node_id: "node-1".to_owned(),
                provider_type: "docker".to_owned(),
                compute_task_id: "task-1".to_owned(),
                compute_create_operation_id: Some("create-operation-1".to_owned()),
                operation_id: "operation-1".to_owned(),
                idempotency_key: "idem-1".to_owned(),
                fencing_generation: 4,
                correlation_id: "trace-1".to_owned(),
                deadline_unix_ms: super::unix_time_millis() + 10_000,
            },
            artifact: WorkloadArtifact {
                app_id: "app-1".to_owned(),
                platform_target_id: "target-1".to_owned(),
                deployment_id: "deployment-1".to_owned(),
                release_id: "release-1".to_owned(),
                package_id: "package-1".to_owned(),
                drive_node_id: "node-version-owner".to_owned(),
                drive_node_version_id: Some("node-version-1".to_owned()),
                format: WorkloadArtifactFormat::TarGz,
                digest_sha256: "a".repeat(64),
                manifest_sha256: None,
            },
            artifact_delegation: None,
            provider_instance_id: "provider-instance-1".to_owned(),
            rollback_policy: RollbackPolicy::OnFailure,
        }
    }

    #[tokio::test]
    async fn authorization_queries_compute_with_scoped_service_credentials() {
        use axum::{
            Json, Router, extract::Path, http::HeaderMap, response::IntoResponse, routing::get,
        };
        use serde::Serialize;

        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Envelope<T> {
            code: i32,
            data: Item<T>,
            trace_id: &'static str,
        }
        #[derive(Serialize)]
        struct Item<T> {
            item: T,
        }

        let request = request();
        let task = task(request.clone());
        let app =
            Router::new().route(
                "/internal/v3/api/compute/runtime-tasks/{task_id}/operations/{operation_id}",
                get(
                    |Path((_task_id, _operation_id)): Path<(String, String)>,
                     headers: HeaderMap| async move {
                        let ingress_token = headers
                            .get("x-sdkwork-ingress-token")
                            .and_then(|value| value.to_str().ok());
                        let access_token = headers
                            .get("access-token")
                            .and_then(|value| value.to_str().ok());
                        if ingress_token != Some("ingress-secret")
                            || access_token != Some("access-secret")
                        {
                            return StatusCode::UNAUTHORIZED.into_response();
                        }
                        Json(Envelope {
                            code: 0,
                            data: Item { item: task },
                            trace_id: "compute-test",
                        })
                        .into_response()
                    },
                ),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind local Compute test endpoint");
        let origin = format!("http://{}", listener.local_addr().expect("local address"));
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        let authorizer = HttpComputeTaskAuthorizer::new(
            Url::parse(&origin).expect("valid loopback origin"),
            BTreeMap::from([(
                "tenant-1".to_owned(),
                ComputeServiceCredentials::new("ingress-secret", "access-secret")
                    .expect("valid credentials"),
            )]),
            Duration::from_secs(2),
        )
        .expect("valid authorizer");
        assert!(
            authorizer
                .authorize_runtime_operation(&caller(CallerPrincipalType::ApiKey), &request)
                .await
                .is_ok()
        );
        let mut mismatched_request = request.clone();
        mismatched_request.context.subject_id = "another-user".to_owned();
        assert_eq!(
            authorizer
                .authorize_runtime_operation(
                    &caller(CallerPrincipalType::ApiKey),
                    &mismatched_request,
                )
                .await,
            Err(crate::ComputeAuthorizationError::Denied)
        );
        assert_eq!(
            authorizer
                .authorize_runtime_operation(&caller(CallerPrincipalType::User), &request)
                .await,
            Err(crate::ComputeAuthorizationError::Denied)
        );
        server.abort();
    }

    #[tokio::test]
    async fn workload_authorization_uses_compute_current_target_contract() {
        use axum::{
            Json, Router, extract::Path, http::HeaderMap, response::IntoResponse, routing::post,
        };
        use serde::Serialize;

        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Envelope {
            code: i32,
            data: Accepted,
            trace_id: &'static str,
        }
        #[derive(Serialize)]
        struct Accepted {
            accepted: bool,
        }

        let app = Router::new().route(
            "/internal/v3/api/compute/runtime-tasks/{task_id}/operations/{operation_id}/authorize-workload",
            post(
                |Path((task_id, operation_id)): Path<(String, String)>,
                 headers: HeaderMap,
                 Json(body): Json<RuntimeWorkloadAuthorizationRequest>| async move {
                    let ingress_token = headers
                        .get("x-sdkwork-ingress-token")
                        .and_then(|value| value.to_str().ok());
                    let access_token = headers
                        .get("access-token")
                        .and_then(|value| value.to_str().ok());
                    if ingress_token != Some("ingress-secret")
                        || access_token != Some("access-secret")
                        || task_id != "task-1"
                        || operation_id != "create-operation-1"
                    {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    if body.instance_id == "inactive-instance" {
                        return StatusCode::FORBIDDEN.into_response();
                    }
                    if body.provider_instance_id == "unavailable" {
                        return StatusCode::SERVICE_UNAVAILABLE.into_response();
                    }
                    assert_eq!(body.instance_id, "instance-1");
                    assert_eq!(body.node_id, "node-1");
                    assert_eq!(body.provider_type, "docker");
                    assert_eq!(body.provider_instance_id, "provider-instance-1");
                    assert_eq!(body.subject_id, "user-1");
                    assert_eq!(body.project_id, None);
                    assert_eq!(body.fencing_generation, 4);
                    Json(Envelope {
                        code: 0,
                        data: Accepted { accepted: true },
                        trace_id: "compute-test",
                    })
                    .into_response()
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind local Compute test endpoint");
        let origin = format!("http://{}", listener.local_addr().expect("local address"));
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        let authorizer = HttpComputeTaskAuthorizer::new(
            Url::parse(&origin).expect("valid loopback origin"),
            BTreeMap::from([(
                "tenant-1".to_owned(),
                ComputeServiceCredentials::new("ingress-secret", "access-secret")
                    .expect("valid credentials"),
            )]),
            Duration::from_secs(2),
        )
        .expect("valid authorizer");
        let caller = caller(CallerPrincipalType::Service);
        let request = workload_request();
        assert!(
            authorizer
                .authorize_workload_execution(&caller, &request)
                .await
                .is_ok()
        );

        let mut inactive_request = request.clone();
        inactive_request.context.compute_instance_id = "inactive-instance".to_owned();
        assert_eq!(
            authorizer
                .authorize_workload_execution(&caller, &inactive_request)
                .await,
            Err(crate::ComputeAuthorizationError::Denied)
        );

        let mut unavailable_request = request;
        unavailable_request.provider_instance_id = "unavailable".to_owned();
        assert_eq!(
            authorizer
                .authorize_workload_execution(&caller, &unavailable_request)
                .await,
            Err(crate::ComputeAuthorizationError::Unavailable)
        );
        server.abort();
    }
}
