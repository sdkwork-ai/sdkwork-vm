#![forbid(unsafe_code)]
//! SDKWORK VM internal runtime API surface.
//!
//! This crate owns the VM HTTP paths, executable handlers, response mapping,
//! and route inventory. Runtime policy and provider execution are delegated to
//! the host-neutral VM service port.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use sdkwork_compute_service::{
    RuntimeOperationObservation, RuntimeOperationRequest, RuntimeProviderError,
};
use sdkwork_vm_provider_spi::CapabilityMatrix;
use sdkwork_vm_service_host::{AuthenticatedCaller, CallerPrincipalType, HostError, VmServiceHost};
use sdkwork_vm_workload_service::{
    GuestWorkloadExecutor, GuestWorkloadRequest, WorkloadError, WorkloadExecutionResult,
};
use sdkwork_web_axum::RequirePrincipal;
use sdkwork_web_contract::{HttpMethod, HttpRoute};
use sdkwork_web_core::request_context::permission_scope_matches_any;
use sdkwork_web_core::{HttpRouteManifest, WebRequestPrincipal, WebSubjectType};
use serde::Serialize;

const PROVIDER_READ_PERMISSION: &str = "vm.provider.read";
const RUNTIME_EXECUTE_PERMISSION: &str = "vm.runtime.execute";
const WORKLOAD_EXECUTE_PERMISSION: &str = "vm.workload.execute";
const WORKLOAD_RECOVER_PERMISSION: &str = "vm.workload.recover";

const ROUTES: &[HttpRoute] = &[
    HttpRoute::ingress_token(
        HttpMethod::Get,
        "/internal/v3/api/vm/providers",
        "vm-runtime",
        "vmProviders.list",
    )
    .with_required_permission(PROVIDER_READ_PERMISSION),
    HttpRoute::ingress_token(
        HttpMethod::Get,
        "/internal/v3/api/vm/providers/{provider_type}/capabilities",
        "vm-runtime",
        "vmProviders.capabilities",
    )
    .with_required_permission(PROVIDER_READ_PERMISSION),
    HttpRoute::ingress_token(
        HttpMethod::Get,
        "/internal/v3/api/vm/nodes/{node_id}/providers/{provider_type}/capabilities",
        "vm-runtime",
        "vmNodes.providerCapabilities",
    )
    .with_required_permission(PROVIDER_READ_PERMISSION),
    HttpRoute::ingress_token(
        HttpMethod::Post,
        "/internal/v3/api/vm/workloads:execute",
        "vm-runtime",
        "vmWorkloads.execute",
    )
    .with_required_permission(WORKLOAD_EXECUTE_PERMISSION),
    HttpRoute::ingress_token(
        HttpMethod::Post,
        "/internal/v3/api/vm/workloads:recover",
        "vm-runtime",
        "vmWorkloads.recover",
    )
    .with_required_permission(WORKLOAD_RECOVER_PERMISSION),
    HttpRoute::ingress_token(
        HttpMethod::Post,
        "/internal/v3/api/vm/runtime/operations:execute",
        "vm-runtime",
        "vmRuntimeOperations.execute",
    )
    .with_required_permission(RUNTIME_EXECUTE_PERMISSION),
];

/// Mounts the VM internal API against an already composed runtime service.
pub fn gateway_mount<E>(host: Arc<VmServiceHost<E>>) -> Router
where
    E: GuestWorkloadExecutor + 'static,
{
    Router::new()
        .route(
            "/internal/v3/api/vm/providers",
            axum::routing::get(list_providers::<E>),
        )
        .route(
            "/internal/v3/api/vm/providers/{provider_type}/capabilities",
            axum::routing::get(provider_capabilities::<E>),
        )
        .route(
            "/internal/v3/api/vm/nodes/{node_id}/providers/{provider_type}/capabilities",
            axum::routing::get(node_provider_capabilities::<E>),
        )
        .route(
            "/internal/v3/api/vm/workloads:execute",
            post(execute_workload::<E>),
        )
        .route(
            "/internal/v3/api/vm/workloads:recover",
            post(recover_workload::<E>),
        )
        .route(
            "/internal/v3/api/vm/runtime/operations:execute",
            post(execute_runtime_operation::<E>),
        )
        .with_state(host)
}

/// Returns the complete inventory for the VM internal API.
#[must_use]
pub fn gateway_route_manifest() -> HttpRouteManifest {
    HttpRouteManifest::new(ROUTES)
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
            trace_id: "sdkwork-vm",
        }
    }
}

async fn list_providers<E: GuestWorkloadExecutor + 'static>(
    State(host): State<Arc<VmServiceHost<E>>>,
    RequirePrincipal(principal): RequirePrincipal,
) -> Result<Json<ApiResponse<Vec<sdkwork_vm_service_host::ProviderInventoryItem>>>, RouteError> {
    let caller = authenticated_caller(&principal, PROVIDER_READ_PERMISSION, false)?;
    host.list_providers(&caller)
        .map(|value| Json(ApiResponse::success(value)))
        .map_err(RouteError::Host)
}

async fn provider_capabilities<E: GuestWorkloadExecutor + 'static>(
    State(host): State<Arc<VmServiceHost<E>>>,
    Path(provider_type): Path<String>,
    RequirePrincipal(principal): RequirePrincipal,
) -> Result<Json<ApiResponse<CapabilityMatrix>>, RouteError> {
    let caller = authenticated_caller(&principal, PROVIDER_READ_PERMISSION, false)?;
    host.provider_capabilities(&caller, &provider_type)
        .map(|value| Json(ApiResponse::success(value)))
        .map_err(RouteError::Host)
}

async fn node_provider_capabilities<E: GuestWorkloadExecutor + 'static>(
    State(host): State<Arc<VmServiceHost<E>>>,
    Path((node_id, provider_type)): Path<(String, String)>,
    RequirePrincipal(principal): RequirePrincipal,
) -> Result<Json<ApiResponse<CapabilityMatrix>>, RouteError> {
    let caller = authenticated_caller(&principal, PROVIDER_READ_PERMISSION, false)?;
    host.node_provider_capabilities(&caller, &node_id, &provider_type)
        .map(|value| Json(ApiResponse::success(value)))
        .map_err(RouteError::Host)
}

async fn execute_workload<E: GuestWorkloadExecutor + 'static>(
    State(host): State<Arc<VmServiceHost<E>>>,
    RequirePrincipal(principal): RequirePrincipal,
    Json(request): Json<GuestWorkloadRequest>,
) -> Result<Json<ApiResponse<WorkloadExecutionResult>>, RouteError> {
    let caller = authenticated_caller(&principal, WORKLOAD_EXECUTE_PERMISSION, true)?;
    host.execute_workload(&caller, request)
        .await
        .map(|value| Json(ApiResponse::success(value)))
        .map_err(RouteError::Host)
}

async fn recover_workload<E: GuestWorkloadExecutor + 'static>(
    State(host): State<Arc<VmServiceHost<E>>>,
    RequirePrincipal(principal): RequirePrincipal,
    Json(request): Json<GuestWorkloadRequest>,
) -> Result<Json<ApiResponse<WorkloadExecutionResult>>, RouteError> {
    let caller = authenticated_caller(&principal, WORKLOAD_RECOVER_PERMISSION, true)?;
    host.recover_workload(&caller, request)
        .await
        .map(|value| Json(ApiResponse::success(value)))
        .map_err(RouteError::Host)
}

async fn execute_runtime_operation<E: GuestWorkloadExecutor + 'static>(
    State(host): State<Arc<VmServiceHost<E>>>,
    RequirePrincipal(principal): RequirePrincipal,
    Json(request): Json<RuntimeOperationRequest>,
) -> Result<Json<ApiResponse<RuntimeOperationObservation>>, RouteError> {
    let caller = authenticated_caller(&principal, RUNTIME_EXECUTE_PERMISSION, true)?;
    host.execute_runtime_operation(&caller, request)
        .await
        .map(|value| Json(ApiResponse::success(value)))
        .map_err(RouteError::Host)
}

fn authenticated_caller(
    principal: &WebRequestPrincipal,
    required_permission: &str,
    service_principal_required: bool,
) -> Result<AuthenticatedCaller, RouteError> {
    let machine_principal = matches!(
        &principal.subject.subject_type,
        WebSubjectType::ApiKey | WebSubjectType::Service | WebSubjectType::System
    );
    if service_principal_required && !machine_principal {
        return Err(RouteError::ServicePrincipalRequired);
    }
    if !permission_scope_matches_any(&principal.scopes.permission_scope, required_permission) {
        return Err(RouteError::PermissionDenied);
    }
    let caller = AuthenticatedCaller {
        tenant_id: principal.tenant_id().to_owned(),
        subject_id: principal.subject.user_id.clone(),
        principal_type: match &principal.subject.subject_type {
            WebSubjectType::User => CallerPrincipalType::User,
            WebSubjectType::Service => CallerPrincipalType::Service,
            WebSubjectType::System => CallerPrincipalType::System,
            WebSubjectType::ApiKey => CallerPrincipalType::ApiKey,
        },
        project_id: None,
    };
    caller.validate().map_err(RouteError::Host)?;
    Ok(caller)
}

enum RouteError {
    Host(HostError),
    PermissionDenied,
    ServicePrincipalRequired,
}

impl From<HostError> for RouteError {
    fn from(error: HostError) -> Self {
        Self::Host(error)
    }
}

impl IntoResponse for RouteError {
    fn into_response(self) -> Response {
        let (status, code, detail) = match self {
            RouteError::Host(HostError::InvalidConfiguration) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                50001,
                "VM service host configuration is invalid",
            ),
            RouteError::Host(HostError::TenantAccessDenied) => {
                (StatusCode::FORBIDDEN, 40303, "Tenant authorization failed")
            }
            RouteError::Host(HostError::ProviderNotFound) => {
                (StatusCode::NOT_FOUND, 40401, "Provider not found")
            }
            RouteError::Host(HostError::Workload(error)) => workload_error_response(error),
            RouteError::Host(HostError::Provider(error)) => runtime_error_response(error),
            RouteError::Host(HostError::ComputeAuthorization(error)) => match error {
                sdkwork_vm_service_host::ComputeAuthorizationError::Denied => (
                    StatusCode::FORBIDDEN,
                    40304,
                    "Compute task authorization denied",
                ),
                sdkwork_vm_service_host::ComputeAuthorizationError::Unavailable => (
                    StatusCode::SERVICE_UNAVAILABLE,
                    50302,
                    "Compute task authorization is unavailable",
                ),
            },
            RouteError::PermissionDenied => (
                StatusCode::FORBIDDEN,
                40305,
                "Required VM permission is missing",
            ),
            RouteError::ServicePrincipalRequired => (
                StatusCode::FORBIDDEN,
                40306,
                "A service principal is required for this operation",
            ),
        };
        let body = serde_json::json!({
            "type": format!("https://docs.sdkwork.com/problems/{code}"),
            "title": detail,
            "status": status.as_u16(),
            "detail": detail,
            "code": code,
            "traceId": "sdkwork-vm",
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

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use std::collections::BTreeMap;
    use std::sync::Arc;

    use async_trait::async_trait;
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use sdkwork_vm_provider_spi::{
        Capability, CapabilityDescriptor, CapabilityLevel, CapabilityMatrix, CreateInstanceRequest,
        ProviderError, RuntimeInstance, RuntimeInstanceId, RuntimeInstanceState, RuntimeProvider,
        RuntimeRequestContext,
    };
    use sdkwork_vm_service_host::{
        AuthenticatedCaller, ComputeAuthorizationError, ComputeOperationAuthorizer,
        RuntimeProviderBinding, VmServiceHost,
    };
    use sdkwork_vm_workload_service::{
        ExecutionClaim, ExecutionClaimToken, ExecutionContext, GuestWorkloadExecutor,
        GuestWorkloadRequest, WorkloadError, WorkloadExecutionRecord, WorkloadExecutionRepository,
        WorkloadExecutionService, WorkloadHandle,
    };
    use tower::ServiceExt;

    use sdkwork_web_core::{
        ServerRequestId, WebApiSurface, WebAuthLevel, WebAuthMode, WebDeploymentMode,
        WebEnvironment, WebLoginScope, WebRequestContext, WebRequestPrincipal, WebSubjectType,
        WebTransportFacts,
    };

    use super::{
        PROVIDER_READ_PERMISSION, RUNTIME_EXECUTE_PERMISSION, WORKLOAD_EXECUTE_PERMISSION,
        WORKLOAD_RECOVER_PERMISSION, gateway_mount, gateway_route_manifest,
    };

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
    struct FakeRepository;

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
            _: WorkloadExecutionRecord,
        ) -> Result<(), WorkloadError> {
            Ok(())
        }
    }

    struct AllowComputeOperations;

    #[async_trait]
    impl ComputeOperationAuthorizer for AllowComputeOperations {
        async fn authorize_runtime_operation(
            &self,
            _: &AuthenticatedCaller,
            _: &sdkwork_compute_service::RuntimeOperationRequest,
        ) -> Result<(), ComputeAuthorizationError> {
            Ok(())
        }

        async fn authorize_workload_execution(
            &self,
            _: &AuthenticatedCaller,
            _: &GuestWorkloadRequest,
        ) -> Result<(), ComputeAuthorizationError> {
            Ok(())
        }
    }

    fn host() -> Arc<VmServiceHost<FakeExecutor>> {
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
        let provider: Arc<dyn RuntimeProvider> = Arc::new(FakeProvider { capabilities });
        let workload_service =
            WorkloadExecutionService::new(FakeExecutor, Arc::new(FakeRepository));
        Arc::new(
            VmServiceHost::new(
                Arc::new(AllowComputeOperations),
                workload_service,
                [RuntimeProviderBinding {
                    node_id: "node-1".to_owned(),
                    provider,
                }],
            )
            .expect("test service configuration is valid"),
        )
    }

    fn principal(subject_type: WebSubjectType, permissions: &[&str]) -> WebRequestPrincipal {
        WebRequestPrincipal::builder()
            .tenant_id("tenant-1")
            .organization_id(Some("0".to_owned()))
            .login_scope(WebLoginScope::Tenant)
            .user_id("principal-1")
            .subject_type(subject_type)
            .app_id("sdkwork-vm")
            .environment(WebEnvironment::Test)
            .deployment_mode(WebDeploymentMode::Private)
            .auth_level(WebAuthLevel::ApiKey)
            .permission_scope(
                permissions
                    .iter()
                    .map(|permission| (*permission).to_owned())
                    .collect(),
            )
            .build()
    }

    fn request_with_context(
        uri: &str,
        method: &str,
        subject_type: WebSubjectType,
        permissions: &[&str],
        body: Body,
    ) -> Request<Body> {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .body(body)
            .expect("valid request");
        request.extensions_mut().insert(WebRequestContext {
            request_id: ServerRequestId("request-1".to_owned()),
            api_surface: WebApiSurface::InternalApi,
            auth_mode: WebAuthMode::IngressToken,
            transport: WebTransportFacts {
                path: uri.to_owned(),
                method: method.to_owned(),
                auth_token_present: false,
                access_token_present: true,
                api_key_present: false,
                ingress_token_present: true,
                oauth_bearer_present: false,
                agent_token_present: false,
            },
            principal: Some(principal(subject_type, permissions)),
            locale: None,
            client_kind: None,
            operation: None,
            trace_id: Some("trace-1".to_owned()),
            idempotency_key: None,
        });
        request
    }

    #[test]
    fn route_inventory_is_complete_and_internal() {
        let manifest = gateway_route_manifest();
        assert_eq!(manifest.routes().len(), 6);
        assert!(manifest.routes().iter().all(|route| {
            route.auth.is_ingress_token_credential_mode() && route.required_permission.is_some()
        }));
        assert_eq!(
            manifest
                .match_route("GET", "/internal/v3/api/vm/providers")
                .and_then(|route| route.required_permission),
            Some(PROVIDER_READ_PERMISSION)
        );
        assert_eq!(
            manifest
                .match_route("POST", "/internal/v3/api/vm/runtime/operations:execute")
                .and_then(|route| route.required_permission),
            Some(RUNTIME_EXECUTE_PERMISSION)
        );
        assert_eq!(WORKLOAD_EXECUTE_PERMISSION, "vm.workload.execute");
        assert_eq!(WORKLOAD_RECOVER_PERMISSION, "vm.workload.recover");
    }

    #[tokio::test]
    async fn capabilities_route_fails_closed_without_web_request_context() {
        let response = gateway_mount(host())
            .oneshot(
                Request::builder()
                    .uri("/internal/v3/api/vm/providers/fake/capabilities")
                    .body(Body::empty())
                    .expect("valid request"),
            )
            .await
            .expect("route response");
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);

        let response = gateway_mount(host())
            .oneshot(request_with_context(
                "/internal/v3/api/vm/providers/fake/capabilities",
                "GET",
                WebSubjectType::User,
                &[PROVIDER_READ_PERMISSION],
                Body::empty(),
            ))
            .await
            .expect("route response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("bounded response body");
        let body: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON response");
        assert_eq!(body["data"]["providerType"], "fake");
        assert_eq!(body["code"], 0);
    }

    #[tokio::test]
    async fn capabilities_route_rejects_unbound_node_provider_pair() {
        let response = gateway_mount(host())
            .oneshot(request_with_context(
                "/internal/v3/api/vm/nodes/node-other/providers/fake/capabilities",
                "GET",
                WebSubjectType::ApiKey,
                &[PROVIDER_READ_PERMISSION],
                Body::empty(),
            ))
            .await
            .expect("route response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn command_route_rejects_user_and_accepts_authorized_ingress_api_key() {
        let body = serde_json::json!({
            "providerType": "fake",
            "nodeId": "node-1",
            "context": {
                "tenantId": "tenant-1", "subjectId": "end-user-1", "projectId": "project-1",
                "correlationId": "trace-1", "taskId": "task-1", "operationId": "operation-1",
                "idempotencyKey": "idem-1", "fencingGeneration": 1,
                "deadlineUnixMs": 4_102_444_800_000_i64
            },
            "instanceId": "instance-1",
            "providerInstanceId": "fake-instance",
            "operation": {"type": "inspect"}
        });
        let user_response = gateway_mount(host())
            .oneshot(request_with_context(
                "/internal/v3/api/vm/runtime/operations:execute",
                "POST",
                WebSubjectType::User,
                &[RUNTIME_EXECUTE_PERMISSION],
                Body::from(body.to_string()),
            ))
            .await
            .expect("user command response");
        assert_eq!(user_response.status(), StatusCode::FORBIDDEN);

        let service_response = gateway_mount(host())
            .oneshot(request_with_context(
                "/internal/v3/api/vm/runtime/operations:execute",
                "POST",
                WebSubjectType::ApiKey,
                &[RUNTIME_EXECUTE_PERMISSION],
                Body::from(body.to_string()),
            ))
            .await
            .expect("ingress service command response");
        let service_status = service_response.status();
        let service_body = to_bytes(service_response.into_body(), 64 * 1024)
            .await
            .expect("bounded service response");
        assert_eq!(
            service_status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&service_body)
        );
    }

    #[tokio::test]
    async fn capability_read_rejects_a_user_without_permission_scope() {
        let response = gateway_mount(host())
            .oneshot(request_with_context(
                "/internal/v3/api/vm/providers/fake/capabilities",
                "GET",
                WebSubjectType::User,
                &[],
                Body::empty(),
            ))
            .await
            .expect("read response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
}
