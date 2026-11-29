//! Authenticated VM service-host composition and HTTP routes.
//!
//! This crate exposes only VM-owned provider observations and workload
//! execution evidence. Compute and Deployments identities remain external
//! references carried by the request contract.

pub mod iam;

use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use sdkwork_compute_service::{
    RuntimeOperationObservation, RuntimeOperationProvider, RuntimeOperationRequest,
    RuntimeProviderError,
};
use sdkwork_vm_compute_adapter::ComputeRuntimeProviderAdapter;
use sdkwork_vm_provider_spi::{CapabilityMatrix, RuntimeProvider};
use sdkwork_vm_workload_service::{
    GuestWorkloadExecutor, GuestWorkloadRequest, WorkloadError, WorkloadExecutionResult,
    WorkloadExecutionService,
};
use serde::Serialize;

/// One authenticated caller scope returned by the platform IAM adapter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticatedCaller {
    /// Tenant identity bound to the credential.
    pub tenant_id: String,
    /// Subject identity bound to the credential.
    pub subject_id: String,
    /// Optional project scope bound to the credential.
    pub project_id: Option<String>,
}

impl AuthenticatedCaller {
    /// Validates a caller identity returned by the authenticator.
    ///
    /// # Errors
    ///
    /// Returns [`HostError::InvalidConfiguration`] when a bound identity is
    /// empty, oversized, or contains control bytes.
    pub fn validate(&self) -> Result<(), HostError> {
        if !valid_id(&self.tenant_id)
            || !valid_id(&self.subject_id)
            || self
                .project_id
                .as_deref()
                .is_some_and(|project| !valid_id(project))
        {
            return Err(HostError::InvalidConfiguration);
        }
        Ok(())
    }
}

/// Authenticates a request and returns its IAM-authorized scope.
///
/// Production composition should use the IAM session adapter or a trusted
/// gateway identity adapter. The VM host compares this scope to the Compute
/// operation carried by workload requests.
#[async_trait::async_trait]
pub trait CallerAuthenticator: Send + Sync {
    /// Validates the credential and resolves tenant, subject, and project.
    async fn authenticate(&self, headers: &HeaderMap) -> Result<AuthenticatedCaller, HostError>;
}

/// Verifies an authenticated caller against the authoritative Compute task
/// and resource state before a runtime or Guest mutation is dispatched.
#[async_trait::async_trait]
pub trait ComputeOperationAuthorizer: Send + Sync {
    /// Authorizes a persisted Compute runtime operation.
    async fn authorize_runtime_operation(
        &self,
        caller: &AuthenticatedCaller,
        request: &RuntimeOperationRequest,
    ) -> Result<(), ComputeAuthorizationError>;

    /// Authorizes Guest workload execution for a Compute-selected instance.
    async fn authorize_workload_execution(
        &self,
        caller: &AuthenticatedCaller,
        request: &GuestWorkloadRequest,
    ) -> Result<(), ComputeAuthorizationError>;
}

/// Sanitized failures from the Compute authorization boundary.
#[derive(Clone, Copy, Debug, Eq, thiserror::Error, PartialEq)]
pub enum ComputeAuthorizationError {
    /// Compute confirmed the task, target, or caller is not authorized.
    #[error("Compute task authorization was denied")]
    Denied,
    /// Compute could not establish current task or resource state.
    #[error("Compute task authorization is unavailable")]
    Unavailable,
}

/// Compute authorization adapter backed by the authoritative task service.
#[derive(Clone)]
pub struct ComputeTaskAuthorizer {
    compute: Arc<sdkwork_compute_service::ComputeService>,
}

impl ComputeTaskAuthorizer {
    /// Binds task authorization to the configured Compute service/repository.
    #[must_use]
    pub fn new(compute: Arc<sdkwork_compute_service::ComputeService>) -> Self {
        Self { compute }
    }
}

#[async_trait::async_trait]
impl ComputeOperationAuthorizer for ComputeTaskAuthorizer {
    async fn authorize_runtime_operation(
        &self,
        caller: &AuthenticatedCaller,
        request: &RuntimeOperationRequest,
    ) -> Result<(), ComputeAuthorizationError> {
        verify_caller_scope(
            caller,
            &request.context.tenant_id,
            &request.context.subject_id,
            request.context.project_id.as_ref(),
        )?;
        let task = self
            .compute
            .get_runtime_operation(&caller.tenant_id, &request.context.operation_id)
            .await
            .map_err(|_| ComputeAuthorizationError::Unavailable)?
            .ok_or(ComputeAuthorizationError::Denied)?;
        if task.state != sdkwork_compute_service::RuntimeOperationTaskState::Running
            || task
                .lease_expires_at_unix_ms
                .is_none_or(|expiry| expiry <= unix_time_millis())
            || task.request != *request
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
        verify_caller_scope(
            caller,
            &request.context.tenant_id,
            &request.context.subject_id,
            request.context.project_id.as_ref(),
        )?;
        let task = self
            .compute
            .get_runtime_operation(&caller.tenant_id, &request.context.operation_id)
            .await
            .map_err(|_| ComputeAuthorizationError::Unavailable)?
            .ok_or(ComputeAuthorizationError::Denied)?;
        let observation = task.observation.as_ref();
        let sdkwork_compute_service::RuntimeOperation::Create(_) = &task.request.operation else {
            return Err(ComputeAuthorizationError::Denied);
        };
        if task.state != sdkwork_compute_service::RuntimeOperationTaskState::Succeeded
            || task.request.context != compute_context(&request.context)
            || task.request.instance_id != request.context.compute_instance_id
            || task.request.node_id != request.context.compute_node_id
            || task.request.provider_type != request.context.provider_type
            || observation.is_none_or(|value| {
                value.provider_instance_id.as_deref() != Some(request.provider_instance_id.as_str())
                    || value.fencing_generation != request.context.fencing_generation
            })
        {
            return Err(ComputeAuthorizationError::Denied);
        }
        Ok(())
    }
}

fn verify_caller_scope(
    caller: &AuthenticatedCaller,
    tenant_id: &str,
    subject_id: &str,
    project_id: Option<&String>,
) -> Result<(), ComputeAuthorizationError> {
    if caller.tenant_id != tenant_id
        || caller.subject_id != subject_id
        || caller
            .project_id
            .as_ref()
            .is_some_and(|caller_project| Some(caller_project) != project_id)
    {
        return Err(ComputeAuthorizationError::Denied);
    }
    // Identity providers may omit Compute project scope. The persisted task
    // request remains authoritative when the caller has no project claim.
    Ok(())
}

fn compute_context(
    context: &sdkwork_vm_workload_service::ExecutionContext,
) -> sdkwork_compute_service::RuntimeOperationContext {
    sdkwork_compute_service::RuntimeOperationContext {
        tenant_id: context.tenant_id.clone(),
        subject_id: context.subject_id.clone(),
        project_id: context.project_id.clone(),
        correlation_id: context.correlation_id.clone(),
        task_id: context.compute_task_id.clone(),
        operation_id: context.operation_id.clone(),
        idempotency_key: context.idempotency_key.clone(),
        fencing_generation: context.fencing_generation,
        deadline_unix_ms: context.deadline_unix_ms,
    }
}

fn unix_time_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(i64::MAX)
}

/// Static bearer-token authenticator for local deployment and contract tests.
pub struct StaticBearerAuthenticator {
    callers: BTreeMap<String, AuthenticatedCaller>,
}

/// Binds a runtime provider implementation to one Compute-owned node.
pub struct RuntimeProviderBinding {
    /// Compute node whose provider endpoint this process is authorized to use.
    pub node_id: String,
    /// Provider implementation configured for the node.
    pub provider: Arc<dyn RuntimeProvider>,
}

impl StaticBearerAuthenticator {
    /// Creates an authenticator with one or more opaque token-to-scope bindings.
    ///
    /// # Errors
    ///
    /// Returns [`HostError::InvalidConfiguration`] for an invalid token,
    /// identity, or duplicate token.
    pub fn new(
        callers: impl IntoIterator<Item = (String, AuthenticatedCaller)>,
    ) -> Result<Self, HostError> {
        let mut bindings = BTreeMap::new();
        for (token, caller) in callers {
            caller.validate()?;
            if token.trim().is_empty()
                || token.len() > 4096
                || token.bytes().any(|byte| byte.is_ascii_control())
                || bindings.insert(token, caller).is_some()
            {
                return Err(HostError::InvalidConfiguration);
            }
        }
        if bindings.is_empty() {
            return Err(HostError::InvalidConfiguration);
        }
        Ok(Self { callers: bindings })
    }
}

#[async_trait::async_trait]
impl CallerAuthenticator for StaticBearerAuthenticator {
    async fn authenticate(&self, headers: &HeaderMap) -> Result<AuthenticatedCaller, HostError> {
        let token = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .filter(|token| !token.is_empty())
            .ok_or(HostError::AuthenticationRequired)?;
        self.callers
            .get(token)
            .cloned()
            .ok_or(HostError::AuthenticationRequired)
    }
}

/// Caller authenticator backed by IAM's dual-token current-session operation.
#[derive(Clone)]
pub struct IamSessionCallerAuthenticator {
    authenticator: iam::IamSessionAuthenticator,
}

impl IamSessionCallerAuthenticator {
    /// Creates an IAM-backed authenticator for one HTTPS authority origin.
    ///
    /// # Errors
    ///
    /// Returns [`HostError::InvalidConfiguration`] when the configured IAM
    /// origin is invalid.
    pub fn new(api_origin: impl Into<String>) -> Result<Self, HostError> {
        let authenticator = iam::IamSessionAuthenticator::new(api_origin)
            .map_err(|_| HostError::InvalidConfiguration)?;
        Ok(Self { authenticator })
    }
}

#[async_trait::async_trait]
impl CallerAuthenticator for IamSessionCallerAuthenticator {
    async fn authenticate(&self, headers: &HeaderMap) -> Result<AuthenticatedCaller, HostError> {
        match self.authenticator.authenticate(headers).await {
            Ok(caller) => Ok(caller),
            Err(iam::IamAuthenticationError::Unauthorized) => {
                Err(HostError::AuthenticationRequired)
            }
            Err(iam::IamAuthenticationError::InvalidConfiguration) => {
                Err(HostError::InvalidConfiguration)
            }
            Err(iam::IamAuthenticationError::InvalidResponse) => Err(HostError::IamResponseInvalid),
            Err(iam::IamAuthenticationError::Unavailable) => Err(HostError::IamUnavailable),
        }
    }
}

/// A provider and workload service host.
pub struct VmServiceHost<E> {
    authenticator: Arc<dyn CallerAuthenticator>,
    compute_authorizer: Arc<dyn ComputeOperationAuthorizer>,
    workload_service: Arc<WorkloadExecutionService<E>>,
    providers: Arc<BTreeMap<String, Arc<dyn RuntimeProvider>>>,
    providers_by_node: Arc<BTreeMap<(String, String), Arc<dyn RuntimeProvider>>>,
    runtime_operations: Arc<BTreeMap<(String, String), Arc<dyn RuntimeOperationProvider>>>,
}

impl<E: GuestWorkloadExecutor + 'static> VmServiceHost<E> {
    /// Creates a host around an already-composed workload service.
    ///
    /// # Errors
    ///
    /// Returns [`HostError::InvalidConfiguration`] when the provider inventory
    /// is invalid or contains duplicate provider types.
    pub fn new(
        authenticator: Arc<dyn CallerAuthenticator>,
        compute_authorizer: Arc<dyn ComputeOperationAuthorizer>,
        workload_service: WorkloadExecutionService<E>,
        providers: impl IntoIterator<Item = RuntimeProviderBinding>,
    ) -> Result<Self, HostError> {
        let mut provider_map = BTreeMap::new();
        let mut providers_by_node = BTreeMap::new();
        let mut runtime_operations = BTreeMap::new();
        for binding in providers {
            if !valid_id(&binding.node_id) {
                return Err(HostError::InvalidConfiguration);
            }
            let provider = binding.provider;
            let provider_type = provider.provider_type().trim().to_ascii_lowercase();
            if !valid_id(&provider_type) {
                return Err(HostError::InvalidConfiguration);
            }
            let adapter =
                ComputeRuntimeProviderAdapter::new(binding.node_id.clone(), Arc::clone(&provider))
                    .map_err(|_| HostError::InvalidConfiguration)?;
            let route_key = (provider_type.clone(), binding.node_id);
            if providers_by_node
                .insert(route_key.clone(), Arc::clone(&provider))
                .is_some()
            {
                return Err(HostError::InvalidConfiguration);
            }
            let runtime_adapter: Arc<dyn RuntimeOperationProvider> = Arc::new(adapter);
            if runtime_operations
                .insert(route_key, runtime_adapter)
                .is_some()
            {
                return Err(HostError::InvalidConfiguration);
            }
            provider_map.entry(provider_type).or_insert(provider);
        }
        Ok(Self {
            authenticator,
            compute_authorizer,
            workload_service: Arc::new(workload_service),
            providers: Arc::new(provider_map),
            providers_by_node: Arc::new(providers_by_node),
            runtime_operations: Arc::new(runtime_operations),
        })
    }

    /// Returns an Axum router with authenticated VM routes.
    pub fn router(self: Arc<Self>) -> Router {
        Router::new()
            .route("/healthz", get(health))
            .route("/api/v1/vm/providers", get(list_providers::<E>))
            .route(
                "/api/v1/vm/providers/{provider_type}/capabilities",
                get(provider_capabilities::<E>),
            )
            .route(
                "/api/v1/vm/nodes/{node_id}/providers/{provider_type}/capabilities",
                get(node_provider_capabilities::<E>),
            )
            .route("/api/v1/vm/workloads:execute", post(execute_workload::<E>))
            .route("/api/v1/vm/workloads:recover", post(recover_workload::<E>))
            .route(
                "/api/v1/vm/runtime/operations:execute",
                post(execute_runtime_operation::<E>),
            )
            .with_state(self)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProviderInventoryItem {
    provider_type: String,
    node_id: String,
    api_version: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
}

/// Sanitized service-host failures.
#[derive(Clone, Copy, Debug, Eq, thiserror::Error, PartialEq)]
pub enum HostError {
    /// Host authentication or provider configuration is invalid.
    #[error("service host configuration is invalid")]
    InvalidConfiguration,
    /// Authorization is missing or does not match the configured caller.
    #[error("authentication is required")]
    AuthenticationRequired,
    /// IAM returned an invalid response while resolving the session.
    #[error("IAM session response is invalid")]
    IamResponseInvalid,
    /// The IAM session authority could not be reached.
    #[error("IAM session authority is unavailable")]
    IamUnavailable,
    /// The request attempts to cross its configured tenant or subject scope.
    #[error("tenant authorization failed")]
    TenantAccessDenied,
    /// The requested provider is not configured.
    #[error("provider is not configured")]
    ProviderNotFound,
    /// The VM workload operation failed with a sanitized workload code.
    #[error("workload operation failed")]
    Workload(WorkloadError),
    /// The Compute runtime operation failed with a sanitized provider code.
    #[error("runtime provider operation failed")]
    Provider(RuntimeProviderError),
    /// Compute task authorization was denied or unavailable.
    #[error("Compute task authorization failed")]
    ComputeAuthorization(ComputeAuthorizationError),
}

impl IntoResponse for HostError {
    fn into_response(self) -> Response {
        let (status, code, detail) = match self {
            Self::InvalidConfiguration => (
                StatusCode::INTERNAL_SERVER_ERROR,
                50001,
                "VM service host configuration is invalid",
            ),
            Self::AuthenticationRequired => {
                (StatusCode::UNAUTHORIZED, 40101, "Authentication required")
            }
            Self::IamResponseInvalid => (
                StatusCode::BAD_GATEWAY,
                50202,
                "IAM session response is invalid",
            ),
            Self::IamUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                50303,
                "IAM session authority is unavailable",
            ),
            Self::TenantAccessDenied => {
                (StatusCode::FORBIDDEN, 40303, "Tenant authorization failed")
            }
            Self::ProviderNotFound => (StatusCode::NOT_FOUND, 40401, "Provider not found"),
            Self::Workload(error) => workload_error_response(error),
            Self::Provider(error) => runtime_error_response(error),
            Self::ComputeAuthorization(error) => match error {
                ComputeAuthorizationError::Denied => (
                    StatusCode::FORBIDDEN,
                    40304,
                    "Compute task authorization denied",
                ),
                ComputeAuthorizationError::Unavailable => (
                    StatusCode::SERVICE_UNAVAILABLE,
                    50302,
                    "Compute task authorization is unavailable",
                ),
            },
        };
        let body = serde_json::json!({
            "type": format!("https://docs.sdkwork.com/problems/{code}"),
            "title": detail,
            "status": status.as_u16(),
            "detail": detail,
            "code": code,
            "traceId": "vm-service-host",
        });
        (
            status,
            [(header::CONTENT_TYPE, "application/problem+json")],
            Json(body),
        )
            .into_response()
    }
}

fn workload_error_response(error: WorkloadError) -> (StatusCode, i32, &'static str) {
    match error {
        WorkloadError::InvalidRequest => {
            (StatusCode::BAD_REQUEST, 40001, "Invalid workload request")
        }
        WorkloadError::Conflict => (
            StatusCode::CONFLICT,
            40901,
            "Workload operation conflicts with prior evidence",
        ),
        WorkloadError::InProgress => (
            StatusCode::LOCKED,
            42301,
            "Workload operation is already in progress",
        ),
        WorkloadError::Unsupported => (
            StatusCode::UNPROCESSABLE_ENTITY,
            42201,
            "Workload operation is unsupported",
        ),
        WorkloadError::Unavailable | WorkloadError::RepositoryUnavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            50301,
            "VM workload service is unavailable",
        ),
        WorkloadError::OutcomeUnknown | WorkloadError::StaleClaim => (
            StatusCode::CONFLICT,
            40901,
            "Workload operation requires reconciliation",
        ),
        WorkloadError::ArtifactUnavailable
        | WorkloadError::ArtifactIntegrityFailure
        | WorkloadError::Rejected
        | WorkloadError::Unhealthy
        | WorkloadError::RollbackFailed => (
            StatusCode::BAD_GATEWAY,
            50201,
            "Provider workload operation failed",
        ),
    }
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: "sdkwork-vm",
    })
}

async fn list_providers<E: GuestWorkloadExecutor + 'static>(
    State(host): State<Arc<VmServiceHost<E>>>,
    headers: HeaderMap,
) -> Result<Json<ApiResponse<Vec<ProviderInventoryItem>>>, HostError> {
    let caller = host.authenticator.authenticate(&headers).await?;
    caller.validate()?;
    let providers = host
        .providers_by_node
        .iter()
        .map(|((_, node_id), provider)| ProviderInventoryItem {
            provider_type: provider.provider_type().to_owned(),
            node_id: node_id.clone(),
            api_version: provider.capabilities().api_version.clone(),
        })
        .collect();
    Ok(Json(ApiResponse::success(providers)))
}

async fn provider_capabilities<E: GuestWorkloadExecutor + 'static>(
    State(host): State<Arc<VmServiceHost<E>>>,
    Path(provider_type): Path<String>,
    headers: HeaderMap,
) -> Result<Json<ApiResponse<CapabilityMatrix>>, HostError> {
    let caller = host.authenticator.authenticate(&headers).await?;
    caller.validate()?;
    let provider_type = provider_type.trim().to_ascii_lowercase();
    let provider = host
        .providers
        .get(&provider_type)
        .ok_or(HostError::ProviderNotFound)?;
    Ok(Json(ApiResponse::success(provider.capabilities().clone())))
}

async fn node_provider_capabilities<E: GuestWorkloadExecutor + 'static>(
    State(host): State<Arc<VmServiceHost<E>>>,
    Path((node_id, provider_type)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<ApiResponse<CapabilityMatrix>>, HostError> {
    let caller = host.authenticator.authenticate(&headers).await?;
    caller.validate()?;
    let provider_type = provider_type.trim().to_ascii_lowercase();
    let provider = host
        .providers_by_node
        .get(&(provider_type, node_id))
        .ok_or(HostError::ProviderNotFound)?;
    Ok(Json(ApiResponse::success(provider.capabilities().clone())))
}

async fn execute_workload<E: GuestWorkloadExecutor + 'static>(
    State(host): State<Arc<VmServiceHost<E>>>,
    headers: HeaderMap,
    Json(request): Json<GuestWorkloadRequest>,
) -> Result<Json<ApiResponse<WorkloadExecutionResult>>, HostError> {
    let caller = authenticate_request(host.authenticator.as_ref(), &headers, &request).await?;
    host.compute_authorizer
        .authorize_workload_execution(&caller, &request)
        .await
        .map_err(HostError::ComputeAuthorization)?;
    host.workload_service
        .execute(request)
        .await
        .map(|result| Json(ApiResponse::success(result)))
        .map_err(HostError::Workload)
}

async fn recover_workload<E: GuestWorkloadExecutor + 'static>(
    State(host): State<Arc<VmServiceHost<E>>>,
    headers: HeaderMap,
    Json(request): Json<GuestWorkloadRequest>,
) -> Result<Json<ApiResponse<WorkloadExecutionResult>>, HostError> {
    let caller = authenticate_request(host.authenticator.as_ref(), &headers, &request).await?;
    host.compute_authorizer
        .authorize_workload_execution(&caller, &request)
        .await
        .map_err(HostError::ComputeAuthorization)?;
    host.workload_service
        .recover_expired(request)
        .await
        .map(|result| Json(ApiResponse::success(result)))
        .map_err(HostError::Workload)
}

async fn execute_runtime_operation<E: GuestWorkloadExecutor + 'static>(
    State(host): State<Arc<VmServiceHost<E>>>,
    headers: HeaderMap,
    Json(request): Json<RuntimeOperationRequest>,
) -> Result<Json<ApiResponse<RuntimeOperationObservation>>, HostError> {
    let caller = host.authenticator.authenticate(&headers).await?;
    caller.validate()?;
    if request.context.tenant_id != caller.tenant_id
        || request.context.subject_id != caller.subject_id
        || caller.project_id.as_ref().is_some_and(|caller_project| {
            Some(caller_project) != request.context.project_id.as_ref()
        })
    {
        return Err(HostError::TenantAccessDenied);
    }
    host.compute_authorizer
        .authorize_runtime_operation(&caller, &request)
        .await
        .map_err(HostError::ComputeAuthorization)?;
    let provider_type = request.provider_type.trim().to_ascii_lowercase();
    let route_key = (provider_type, request.node_id.clone());
    let provider = host
        .runtime_operations
        .get(&route_key)
        .ok_or(HostError::ProviderNotFound)?;
    provider
        .execute(&request)
        .await
        .map(|observation| Json(ApiResponse::success(observation)))
        .map_err(HostError::Provider)
}

fn runtime_error_response(error: RuntimeProviderError) -> (StatusCode, i32, &'static str) {
    match error {
        RuntimeProviderError::Unsupported { .. } => (
            StatusCode::UNPROCESSABLE_ENTITY,
            42201,
            "Runtime operation is unsupported",
        ),
        RuntimeProviderError::DeadlineExceededBeforeExecution => (
            StatusCode::REQUEST_TIMEOUT,
            40801,
            "Runtime operation deadline elapsed",
        ),
        RuntimeProviderError::Conflict => (
            StatusCode::CONFLICT,
            40901,
            "Runtime operation conflicts with provider state",
        ),
        RuntimeProviderError::NotFound => {
            (StatusCode::NOT_FOUND, 40402, "Runtime instance not found")
        }
        RuntimeProviderError::Rejected => (
            StatusCode::UNPROCESSABLE_ENTITY,
            42202,
            "Runtime provider rejected the operation",
        ),
        RuntimeProviderError::Unavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            50301,
            "Runtime provider is unavailable",
        ),
        RuntimeProviderError::OutcomeUnknown => (
            StatusCode::CONFLICT,
            40902,
            "Runtime operation requires reconciliation",
        ),
        RuntimeProviderError::InvalidResponse => (
            StatusCode::BAD_GATEWAY,
            50201,
            "Runtime provider returned an invalid response",
        ),
    }
}

async fn authenticate_request(
    authenticator: &dyn CallerAuthenticator,
    headers: &HeaderMap,
    request: &GuestWorkloadRequest,
) -> Result<AuthenticatedCaller, HostError> {
    let caller = authenticator.authenticate(headers).await?;
    caller.validate()?;
    if request.context.tenant_id != caller.tenant_id
        || request.context.subject_id != caller.subject_id
        || caller.project_id.as_ref().is_some_and(|caller_project| {
            Some(caller_project) != request.context.project_id.as_ref()
        })
    {
        return Err(HostError::TenantAccessDenied);
    }
    Ok(caller)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiResponse<T> {
    code: i32,
    data: T,
    trace_id: &'static str,
}

impl<T> ApiResponse<T> {
    fn success(data: T) -> Self {
        Self {
            code: 0,
            data,
            trace_id: "vm-service-host",
        }
    }
}

fn valid_id(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 256
        && !value.bytes().any(|byte| byte.is_ascii_control())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]
    use std::sync::Mutex;

    use async_trait::async_trait;
    use axum::{body::Body, http::Request};
    use sdkwork_vm_provider_spi::{
        Capability, CapabilityDescriptor, CapabilityLevel, CreateInstanceRequest, ProviderError,
        RuntimeInstance, RuntimeInstanceId, RuntimeInstanceState, RuntimeRequestContext,
    };
    use sdkwork_vm_workload_service::{
        ExecutionClaim, ExecutionClaimToken, ExecutionContext, WorkloadArtifact,
        WorkloadArtifactFormat, WorkloadExecutionRecord, WorkloadExecutionRepository,
        WorkloadHandle,
    };
    use tower::ServiceExt;

    use super::*;

    fn operation_request() -> RuntimeOperationRequest {
        let now = i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock is after epoch")
                .as_millis(),
        )
        .expect("current Unix milliseconds fit i64");
        let deadline = now + 60_000;
        RuntimeOperationRequest {
            provider_type: "docker".to_owned(),
            node_id: "node-1".to_owned(),
            context: sdkwork_compute_service::RuntimeOperationContext {
                tenant_id: "1".to_owned(),
                subject_id: "2".to_owned(),
                project_id: Some("3".to_owned()),
                correlation_id: "trace-1".to_owned(),
                task_id: "4".to_owned(),
                operation_id: "operation-1".to_owned(),
                idempotency_key: "idem-1".to_owned(),
                fencing_generation: 7,
                deadline_unix_ms: deadline,
            },
            instance_id: "5".to_owned(),
            provider_instance_id: None,
            operation: sdkwork_compute_service::RuntimeOperation::Create(
                sdkwork_compute_service::RuntimeInstanceSpec {
                    image: format!("registry.test/worker@sha256:{}", "a".repeat(64)),
                    command: Vec::new(),
                    cpu_millis: 1000,
                    memory_bytes: 64 * 1024 * 1024,
                    disk_bytes: None,
                    labels: BTreeMap::new(),
                },
            ),
        }
    }

    struct FakeProvider {
        capabilities: CapabilityMatrix,
    }

    #[async_trait]
    impl RuntimeProvider for FakeProvider {
        fn provider_type(&self) -> &'static str {
            "fake"
        }
        fn capabilities(&self) -> &CapabilityMatrix {
            &self.capabilities
        }
        async fn create(
            &self,
            _: &RuntimeRequestContext,
            _: &CreateInstanceRequest,
        ) -> Result<RuntimeInstanceId, ProviderError> {
            RuntimeInstanceId::new("fake-instance")
        }
        async fn inspect(
            &self,
            context: &RuntimeRequestContext,
            instance_id: &RuntimeInstanceId,
        ) -> Result<RuntimeInstance, ProviderError> {
            Ok(RuntimeInstance {
                id: instance_id.clone(),
                name: "worker".to_owned(),
                image: format!("registry.test/worker@sha256:{}", "a".repeat(64)),
                state: RuntimeInstanceState::Created,
                labels: BTreeMap::from([
                    (
                        "sdkwork.compute.tenant-id".to_owned(),
                        context.tenant_id.clone(),
                    ),
                    (
                        "sdkwork.compute.instance-id".to_owned(),
                        context.compute_instance_id.clone(),
                    ),
                    (
                        "sdkwork.compute.node-id".to_owned(),
                        context.compute_node_id.clone(),
                    ),
                ]),
            })
        }
        async fn start(
            &self,
            _: &RuntimeRequestContext,
            _: &RuntimeInstanceId,
        ) -> Result<(), ProviderError> {
            Ok(())
        }
        async fn stop(
            &self,
            _: &RuntimeRequestContext,
            _: &RuntimeInstanceId,
        ) -> Result<(), ProviderError> {
            Ok(())
        }
        async fn restart(
            &self,
            _: &RuntimeRequestContext,
            _: &RuntimeInstanceId,
        ) -> Result<(), ProviderError> {
            Ok(())
        }
        async fn delete(
            &self,
            _: &RuntimeRequestContext,
            _: &RuntimeInstanceId,
        ) -> Result<(), ProviderError> {
            Ok(())
        }
    }

    struct FakeExecutor;

    struct FakeComputeAuthorizer {
        denied: bool,
    }

    #[async_trait::async_trait]
    impl ComputeOperationAuthorizer for FakeComputeAuthorizer {
        async fn authorize_runtime_operation(
            &self,
            _: &AuthenticatedCaller,
            _: &RuntimeOperationRequest,
        ) -> Result<(), ComputeAuthorizationError> {
            if self.denied {
                Err(ComputeAuthorizationError::Denied)
            } else {
                Ok(())
            }
        }

        async fn authorize_workload_execution(
            &self,
            _: &AuthenticatedCaller,
            _: &GuestWorkloadRequest,
        ) -> Result<(), ComputeAuthorizationError> {
            if self.denied {
                Err(ComputeAuthorizationError::Denied)
            } else {
                Ok(())
            }
        }
    }

    #[async_trait]
    impl GuestWorkloadExecutor for FakeExecutor {
        async fn install(
            &self,
            _: &ExecutionContext,
            _: &GuestWorkloadRequest,
        ) -> Result<WorkloadHandle, WorkloadError> {
            WorkloadHandle::new("fake-handle")
        }
        async fn start(
            &self,
            _: &ExecutionContext,
            _: &WorkloadHandle,
        ) -> Result<(), WorkloadError> {
            Ok(())
        }
        async fn health(
            &self,
            _: &ExecutionContext,
            _: &WorkloadHandle,
        ) -> Result<(), WorkloadError> {
            Ok(())
        }
        async fn rollback(
            &self,
            _: &ExecutionContext,
            _: &WorkloadHandle,
        ) -> Result<(), WorkloadError> {
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeRepository {
        records: Mutex<Vec<WorkloadExecutionRecord>>,
    }

    #[async_trait]
    impl WorkloadExecutionRepository for FakeRepository {
        async fn claim(
            &self,
            request: &GuestWorkloadRequest,
            _: i64,
        ) -> Result<ExecutionClaim, WorkloadError> {
            Ok(ExecutionClaim::Claimed(ExecutionClaimToken {
                claim_id: request.context.operation_id.clone(),
                fencing_generation: request.context.fencing_generation,
            }))
        }
        async fn complete(
            &self,
            _: &ExecutionClaimToken,
            record: WorkloadExecutionRecord,
        ) -> Result<(), WorkloadError> {
            self.records
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(record);
            Ok(())
        }
    }

    fn host() -> Arc<VmServiceHost<FakeExecutor>> {
        host_with_compute_authorizer(false)
    }

    fn host_with_compute_authorizer(denied: bool) -> Arc<VmServiceHost<FakeExecutor>> {
        let capabilities = CapabilityMatrix::new(
            "fake",
            "1",
            [(
                Capability::Inspect,
                CapabilityDescriptor {
                    supported: true,
                    version: Some("1".to_owned()),
                    level: CapabilityLevel::Standard,
                    parameter_limits: BTreeMap::new(),
                    applicable_conditions: Vec::new(),
                    runtime_requirements: Vec::new(),
                    limitations: Vec::new(),
                    failure_reasons: Vec::new(),
                },
            )],
        );
        let service =
            WorkloadExecutionService::new(FakeExecutor, Arc::new(FakeRepository::default()));
        let provider: Arc<dyn RuntimeProvider> = Arc::new(FakeProvider { capabilities });
        let caller = AuthenticatedCaller {
            tenant_id: "tenant-1".to_owned(),
            subject_id: "subject-1".to_owned(),
            project_id: Some("project-1".to_owned()),
        };
        let authenticator: Arc<dyn CallerAuthenticator> = Arc::new(
            StaticBearerAuthenticator::new([("test-token".to_owned(), caller)])
                .expect("test authenticator configuration is valid"),
        );
        Arc::new(
            VmServiceHost::new(
                authenticator,
                Arc::new(FakeComputeAuthorizer { denied }),
                service,
                [RuntimeProviderBinding {
                    node_id: "node-1".to_owned(),
                    provider,
                }],
            )
            .expect("test host configuration is valid"),
        )
    }

    #[tokio::test]
    async fn capabilities_require_bearer_authentication() {
        let response = host()
            .router()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/vm/providers/fake/capabilities")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn capabilities_are_tenant_authenticated_and_exposed() {
        let response = host()
            .router()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/vm/providers/fake/capabilities")
                    .header("Authorization", "Bearer test-token")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("body");
        let body = String::from_utf8(bytes.to_vec()).expect("utf8");
        assert!(body.contains("\"providerType\":\"fake\""));
        assert!(body.contains("\"code\":0"));
    }

    #[tokio::test]
    async fn runtime_operations_route_to_the_bound_node_provider() {
        let body = serde_json::json!({
            "providerType": "fake",
            "nodeId": "node-1",
            "context": {
                "tenantId": "tenant-1", "subjectId": "subject-1", "projectId": "project-1",
                "correlationId": "trace-1", "taskId": "task-1", "operationId": "operation-1",
                "idempotencyKey": "idempotency-1", "fencingGeneration": 1,
                "deadlineUnixMs": 4_102_444_800_000_i64
            },
            "instanceId": "instance-1",
            "providerInstanceId": "fake-instance",
            "operation": {"type": "inspect"}
        });
        let response = host()
            .router()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/vm/runtime/operations:execute")
                    .header("Authorization", "Bearer test-token")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("body");
        let body: serde_json::Value = serde_json::from_slice(&bytes).expect("json response");
        assert_eq!(body["data"]["providerInstanceId"], "fake-instance");
        assert_eq!(body["data"]["state"], "created");
    }

    #[tokio::test]
    async fn runtime_operations_cannot_select_an_unbound_node() {
        let body = serde_json::json!({
            "providerType": "fake",
            "nodeId": "node-other",
            "context": {
                "tenantId": "tenant-1", "subjectId": "subject-1", "projectId": "project-1",
                "correlationId": "trace-1", "taskId": "task-1", "operationId": "operation-1",
                "idempotencyKey": "idempotency-1", "fencingGeneration": 1,
                "deadlineUnixMs": 4_102_444_800_000_i64
            },
            "instanceId": "instance-1",
            "providerInstanceId": "fake-instance",
            "operation": {"type": "inspect"}
        });
        let response = host()
            .router()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/vm/runtime/operations:execute")
                    .header("Authorization", "Bearer test-token")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn runtime_operation_requires_compute_task_authorization() {
        let body = serde_json::json!({
            "providerType": "fake",
            "nodeId": "node-1",
            "context": {
                "tenantId": "tenant-1", "subjectId": "subject-1", "projectId": "project-1",
                "correlationId": "trace-1", "taskId": "task-1", "operationId": "operation-1",
                "idempotencyKey": "idempotency-1", "fencingGeneration": 1,
                "deadlineUnixMs": 4_102_444_800_000_i64
            },
            "instanceId": "instance-1",
            "providerInstanceId": "fake-instance",
            "operation": {"type": "inspect"}
        });
        let response = host_with_compute_authorizer(true)
            .router()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/vm/runtime/operations:execute")
                    .header("Authorization", "Bearer test-token")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn compute_task_authorizer_checks_running_lease_and_successful_create_observation() {
        use sdkwork_compute_service::{
            ComputeRepository, ComputeService, InMemoryComputeRepository, RuntimeObservedState,
            RuntimeOperationObservation, RuntimeOperationOutcome,
        };

        let repository = Arc::new(InMemoryComputeRepository::new());
        let repository_port: Arc<dyn ComputeRepository> = repository.clone();
        let compute = Arc::new(ComputeService::new(repository_port));
        let request = operation_request();
        compute
            .enqueue_runtime_operation(request.clone())
            .await
            .expect("valid operation is persisted");
        let claim = repository
            .claim_next_runtime_operation("worker-1")
            .await
            .expect("repository claims task")
            .expect("queued task is available");
        let authorizer = ComputeTaskAuthorizer::new(Arc::clone(&compute));
        let caller = AuthenticatedCaller {
            tenant_id: request.context.tenant_id.clone(),
            subject_id: request.context.subject_id.clone(),
            project_id: request.context.project_id.clone(),
        };

        assert_eq!(
            authorizer
                .authorize_runtime_operation(&caller, &request)
                .await,
            Ok(())
        );
        let iam_caller = AuthenticatedCaller {
            tenant_id: caller.tenant_id.clone(),
            subject_id: caller.subject_id.clone(),
            project_id: None,
        };
        assert_eq!(
            authorizer
                .authorize_runtime_operation(&iam_caller, &request)
                .await,
            Ok(())
        );

        let observation = RuntimeOperationObservation {
            operation_id: request.context.operation_id.clone(),
            instance_id: request.instance_id.clone(),
            fencing_generation: request.context.fencing_generation,
            provider_instance_id: Some("provider-1".to_owned()),
            outcome: RuntimeOperationOutcome::Applied,
            state: RuntimeObservedState::Created,
            observed_at_unix_ms: request.context.deadline_unix_ms - 59_000,
            endpoints: Vec::new(),
            metrics: serde_json::Value::Null,
        };
        assert!(
            repository
                .complete_runtime_operation(&claim, observation)
                .await
                .expect("task completion is stored")
        );

        let artifact = WorkloadArtifact {
            app_id: "app-1".to_owned(),
            platform_target_id: "target-1".to_owned(),
            deployment_id: "deployment-1".to_owned(),
            release_id: "release-1".to_owned(),
            package_id: "package-1".to_owned(),
            drive_node_id: "drive-1".to_owned(),
            drive_node_version_id: Some("drive-version-1".to_owned()),
            format: WorkloadArtifactFormat::OciImage,
            digest_sha256: "b".repeat(64),
            manifest_sha256: None,
        };
        let workload = GuestWorkloadRequest::from_compute_operation(
            &request,
            artifact,
            "provider-1".to_owned(),
            sdkwork_vm_workload_service::RollbackPolicy::Never,
        )
        .expect("workload request preserves Compute context");
        assert_eq!(
            authorizer
                .authorize_workload_execution(&caller, &workload)
                .await,
            Ok(())
        );
        assert_eq!(
            authorizer
                .authorize_workload_execution(&iam_caller, &workload)
                .await,
            Ok(())
        );

        let mut other_caller = caller;
        other_caller.tenant_id = "other-tenant".to_owned();
        assert_eq!(
            authorizer
                .authorize_workload_execution(&other_caller, &workload)
                .await,
            Err(ComputeAuthorizationError::Denied)
        );
    }

    #[tokio::test]
    async fn workload_execution_rejects_cross_tenant_request() {
        let body = serde_json::json!({
            "context": {
                "tenantId": "tenant-other", "subjectId": "subject-1", "projectId": "project-1",
                "computeInstanceId": "instance-1", "computeNodeId": "node-1", "providerType": "fake",
                "computeTaskId": "task-1", "operationId": "operation-1", "idempotencyKey": "idempotency-1",
                "fencingGeneration": 1, "correlationId": "trace-1", "deadlineUnixMs": 4_102_444_800_000_i64
            },
            "artifact": {
                "appId": "app-1", "platformTargetId": "target-1", "deploymentId": "deployment-1", "releaseId": "release-1", "packageId": "package-1", "driveNodeId": "drive-1", "format": "oci_image", "digestSha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            },
            "providerInstanceId": "provider-1", "rollbackPolicy": "on_failure"
        });
        let response = host()
            .router()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/vm/workloads:execute")
                    .header("Authorization", "Bearer test-token")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
}
