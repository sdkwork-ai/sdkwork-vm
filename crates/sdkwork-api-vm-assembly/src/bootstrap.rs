#![forbid(unsafe_code)]
//! Host-neutral SDKWORK VM API assembly bootstrap.

use std::sync::Arc;

use axum::Router;
use sdkwork_vm_service_host::{HttpComputeTaskAuthorizer, RuntimeProviderBinding, VmServiceHost};
use sdkwork_vm_workload_service::{GuestWorkloadExecutor, WorkloadExecutionService};
use sdkwork_web_bootstrap::{AlwaysReady, ApiAssemblyContribution, ReadinessCheck, WebModule};
use sdkwork_web_core::DomainContextInjector;

mod production_runtime;
pub use production_runtime::{ProductionRuntimeConfig, RuntimeProviderConfig};

/// The indivisible host-neutral contribution exported by this assembly.
pub type ApiAssembly = ApiAssemblyContribution;

/// Host-neutral process inputs needed to construct the VM API contribution.
pub struct ApiAssemblyContext {
    runtime_mount: Box<dyn RuntimeRouterMount>,
    /// Domain request-context injectors supplied by the composing host.
    pub domain_context_injectors: Vec<Arc<dyn DomainContextInjector>>,
    /// Readiness check owned by the VM runtime composition.
    pub readiness_check: Arc<dyn ReadinessCheck>,
}

trait RuntimeRouterMount: Send {
    fn mount(self: Box<Self>) -> Router;
}

impl<E: GuestWorkloadExecutor + 'static> RuntimeRouterMount for Arc<VmServiceHost<E>> {
    fn mount(self: Box<Self>) -> Router {
        sdkwork_routes_vm_internal_api::gateway_mount(*self)
    }
}

impl ApiAssemblyContext {
    /// Creates an assembly context with the default always-ready probe.
    #[must_use]
    pub fn new<E: GuestWorkloadExecutor + 'static>(service_host: Arc<VmServiceHost<E>>) -> Self {
        Self {
            runtime_mount: Box::new(service_host),
            domain_context_injectors: Vec::new(),
            readiness_check: Arc::new(AlwaysReady),
        }
    }

    /// Creates a production context from configured Compute HTTP authority.
    ///
    /// # Errors
    ///
    /// Returns a sanitized error when the remote Compute authority cannot be
    /// configured from environment and mounted tenant credentials.
    pub fn from_production_compute_authority<E: GuestWorkloadExecutor + 'static>(
        workload_service: WorkloadExecutionService<E>,
        providers: impl IntoIterator<Item = RuntimeProviderBinding>,
    ) -> Result<Self, String> {
        let compute_authorizer = Arc::new(HttpComputeTaskAuthorizer::from_env()?);
        let service_host = Arc::new(
            VmServiceHost::new(compute_authorizer, workload_service, providers)
                .map_err(|_| "VM runtime service composition is invalid".to_owned())?,
        );
        Ok(Self::new(service_host))
    }

    /// Builds the production runtime, including Providers and VM-owned persistence.
    ///
    /// # Errors
    ///
    /// Returns a sanitized reason when database, Provider, Compute authorization,
    /// or service-host configuration is unavailable.
    pub async fn from_production_runtime(config: ProductionRuntimeConfig) -> Result<Self, String> {
        production_runtime::from_config(config).await
    }
}

/// Builds the complete VM API contribution from the runtime service host.
///
/// The assembly obtains its executable router and route inventory from the
/// same owner route crate entrypoint.
///
/// # Errors
///
/// Returns the contribution validation error when the router inventory,
/// `OpenAPI` document, or route manifest is invalid.
pub async fn assemble_api_router(context: ApiAssemblyContext) -> Result<ApiAssembly, String> {
    let router = context.runtime_mount.mount();
    ApiAssemblyContribution::from_manifest(
        "sdkwork-vm",
        "SDKWORK VM API",
        router,
        sdkwork_routes_vm_internal_api::gateway_route_manifest(),
        context.domain_context_injectors,
        context.readiness_check,
    )
}

/// Installs the VM contribution as one Web Module.
///
/// # Errors
///
/// Returns the contribution validation error when its API contract is invalid.
pub async fn web_module(context: ApiAssemblyContext) -> Result<WebModule, String> {
    Ok(WebModule::from_contribution(
        assemble_api_router(context).await?,
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use std::sync::Arc;

    use async_trait::async_trait;
    use sdkwork_vm_service_host::{
        AuthenticatedCaller, ComputeAuthorizationError, ComputeOperationAuthorizer,
        RuntimeProviderBinding, VmServiceHost,
    };
    use sdkwork_vm_workload_service::{
        ExecutionClaim, ExecutionClaimToken, ExecutionContext, GuestWorkloadExecutor,
        GuestWorkloadRequest, WorkloadError, WorkloadExecutionRecord, WorkloadExecutionRepository,
        WorkloadExecutionService, WorkloadHandle,
    };

    use super::{ApiAssemblyContext, assemble_api_router};

    struct TestExecutor;

    #[async_trait]
    impl GuestWorkloadExecutor for TestExecutor {
        async fn install(
            &self,
            _: &ExecutionContext,
            _: &GuestWorkloadRequest,
        ) -> Result<WorkloadHandle, WorkloadError> {
            Err(WorkloadError::Unsupported)
        }

        async fn start(
            &self,
            _: &ExecutionContext,
            _: &WorkloadHandle,
        ) -> Result<(), WorkloadError> {
            Err(WorkloadError::Unsupported)
        }

        async fn health(
            &self,
            _: &ExecutionContext,
            _: &WorkloadHandle,
        ) -> Result<(), WorkloadError> {
            Err(WorkloadError::Unsupported)
        }

        async fn rollback(
            &self,
            _: &ExecutionContext,
            _: &WorkloadHandle,
        ) -> Result<(), WorkloadError> {
            Err(WorkloadError::Unsupported)
        }
    }

    struct TestRepository;

    #[async_trait]
    impl WorkloadExecutionRepository for TestRepository {
        async fn claim(
            &self,
            _: &GuestWorkloadRequest,
            _: i64,
        ) -> Result<ExecutionClaim, WorkloadError> {
            Err(WorkloadError::Unsupported)
        }

        async fn complete(
            &self,
            _: &ExecutionClaimToken,
            _: WorkloadExecutionRecord,
        ) -> Result<(), WorkloadError> {
            Err(WorkloadError::Unsupported)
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

    #[tokio::test]
    async fn assembly_uses_route_mount_and_matching_manifest() {
        let host = Arc::new(
            VmServiceHost::new(
                Arc::new(AllowComputeOperations),
                WorkloadExecutionService::new(TestExecutor, Arc::new(TestRepository)),
                Vec::<RuntimeProviderBinding>::new(),
            )
            .expect("runtime service host is valid"),
        );

        let assembly = assemble_api_router(ApiAssemblyContext::new(host))
            .await
            .expect("route crate mount and manifest form a valid contribution");

        assert_eq!(assembly.owner, "sdkwork-vm");
        assert_eq!(assembly.route_manifest.routes().len(), 6);
        assert_eq!(
            assembly.openapi["paths"]
                .as_object()
                .expect("OpenAPI paths")
                .len(),
            6
        );
    }
}
