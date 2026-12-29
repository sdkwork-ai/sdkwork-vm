//! VM runtime dependency composition and operation service boundary.
//!
//! HTTP paths, routers, handlers, and response mapping belong to
//! sdkwork-routes-vm-internal-api. This crate binds Compute authorization,
//! VM providers, and guest workload execution behind transport-neutral methods.

mod compute_http_authorizer;

pub use compute_http_authorizer::{ComputeServiceCredentials, HttpComputeTaskAuthorizer};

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
use std::{collections::BTreeMap, sync::Arc};

/// One authenticated caller scope returned by the configured IAM adapter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticatedCaller {
    /// Tenant identity bound to the credential.
    pub tenant_id: String,
    /// Subject identity bound to the credential.
    pub subject_id: String,
    /// Subject kind from the authenticated Web Framework context.
    pub principal_type: CallerPrincipalType,
    /// Optional project scope bound to the credential.
    pub project_id: Option<String>,
}

/// Authenticated principal categories used by cross-repository authorization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CallerPrincipalType {
    /// Human operator identity.
    User,
    /// Application or workload service identity.
    Service,
    /// Platform system identity.
    System,
    /// API key identity.
    ApiKey,
}

impl AuthenticatedCaller {
    /// Validates an authenticated principal identity.
    ///
    /// # Errors
    ///
    /// Returns `InvalidConfiguration` when an identity is empty, oversized, or contains control bytes.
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

/// Verifies an authenticated caller against authoritative Compute task state.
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
        let target = sdkwork_compute_service::RuntimeWorkloadAuthorizationRequest {
            subject_id: request.context.subject_id.clone(),
            project_id: request.context.project_id.clone(),
            instance_id: request.context.compute_instance_id.clone(),
            node_id: request.context.compute_node_id.clone(),
            provider_type: request.context.provider_type.clone(),
            provider_instance_id: request.provider_instance_id.clone(),
            fencing_generation: request.context.fencing_generation,
            deadline_unix_ms: request.context.deadline_unix_ms,
        };
        if self
            .compute
            .authorize_runtime_workload(
                &caller.tenant_id,
                &request.context.compute_task_id,
                request.context.compute_create_operation_id(),
                &target,
            )
            .await
            .map_err(|_| ComputeAuthorizationError::Unavailable)?
        {
            Ok(())
        } else {
            Err(ComputeAuthorizationError::Denied)
        }
    }
}

fn verify_caller_scope(
    caller: &AuthenticatedCaller,
    tenant_id: &str,
    subject_id: &str,
    project_id: Option<&String>,
) -> Result<(), ComputeAuthorizationError> {
    if caller.tenant_id != tenant_id
        || (caller.principal_type == CallerPrincipalType::User && caller.subject_id != subject_id)
        || caller
            .project_id
            .as_ref()
            .is_some_and(|caller_project| Some(caller_project) != project_id)
    {
        return Err(ComputeAuthorizationError::Denied);
    }
    Ok(())
}

fn unix_time_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(i64::MAX)
}

/// Binds a runtime provider implementation to one Compute-owned node.
pub struct RuntimeProviderBinding {
    /// Compute node whose provider endpoint this process is authorized to use.
    pub node_id: String,
    /// Provider implementation configured for the node.
    pub provider: Arc<dyn RuntimeProvider>,
}

/// Provider identity and capabilities exposed by the runtime service.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInventoryItem {
    /// Provider type bound to the node.
    pub provider_type: String,
    /// Compute node bound to the provider configuration.
    pub node_id: String,
    /// Provider API version.
    pub api_version: String,
}

/// Runtime service boundary assembled by the process host.
pub struct VmServiceHost<E> {
    compute_authorizer: Arc<dyn ComputeOperationAuthorizer>,
    workload_service: Arc<WorkloadExecutionService<E>>,
    providers: Arc<BTreeMap<String, Arc<dyn RuntimeProvider>>>,
    providers_by_node: Arc<BTreeMap<(String, String), Arc<dyn RuntimeProvider>>>,
    runtime_operations: Arc<BTreeMap<(String, String), Arc<dyn RuntimeOperationProvider>>>,
}

impl<E: GuestWorkloadExecutor + 'static> VmServiceHost<E> {
    /// Creates the runtime service around Compute authorization, workload, and providers.
    ///
    /// # Errors
    ///
    /// Returns `InvalidConfiguration` when a provider binding is invalid or duplicated.
    pub fn new(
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
            compute_authorizer,
            workload_service: Arc::new(workload_service),
            providers: Arc::new(provider_map),
            providers_by_node: Arc::new(providers_by_node),
            runtime_operations: Arc::new(runtime_operations),
        })
    }

    /// Lists configured provider bindings after caller validation.
    ///
    /// # Errors
    ///
    /// Returns `InvalidConfiguration` for an invalid identity.
    pub fn list_providers(
        &self,
        caller: &AuthenticatedCaller,
    ) -> Result<Vec<ProviderInventoryItem>, HostError> {
        caller.validate()?;
        Ok(self
            .providers_by_node
            .iter()
            .map(
                |((provider_type, node_id), provider)| ProviderInventoryItem {
                    provider_type: provider_type.clone(),
                    node_id: node_id.clone(),
                    api_version: provider.capabilities().api_version.clone(),
                },
            )
            .collect())
    }

    /// Returns capabilities for a configured provider type.
    ///
    /// # Errors
    ///
    /// Returns `ProviderNotFound` when the provider type is not configured.
    pub fn provider_capabilities(
        &self,
        caller: &AuthenticatedCaller,
        provider_type: &str,
    ) -> Result<CapabilityMatrix, HostError> {
        caller.validate()?;
        let provider_type = provider_type.trim().to_ascii_lowercase();
        self.providers
            .get(&provider_type)
            .map(|provider| provider.capabilities().clone())
            .ok_or(HostError::ProviderNotFound)
    }

    /// Returns capabilities for a provider bound to one Compute node.
    ///
    /// # Errors
    ///
    /// Returns `ProviderNotFound` when the node/provider pair is not configured.
    pub fn node_provider_capabilities(
        &self,
        caller: &AuthenticatedCaller,
        node_id: &str,
        provider_type: &str,
    ) -> Result<CapabilityMatrix, HostError> {
        caller.validate()?;
        let provider_type = provider_type.trim().to_ascii_lowercase();
        self.providers_by_node
            .get(&(provider_type, node_id.to_owned()))
            .map(|provider| provider.capabilities().clone())
            .ok_or(HostError::ProviderNotFound)
    }

    /// Executes a Guest workload after caller and Compute task authorization.
    ///
    /// # Errors
    ///
    /// Returns a sanitized authorization or workload execution failure.
    pub async fn execute_workload(
        &self,
        caller: &AuthenticatedCaller,
        request: GuestWorkloadRequest,
    ) -> Result<WorkloadExecutionResult, HostError> {
        verify_workload_caller(caller, &request)?;
        self.compute_authorizer
            .authorize_workload_execution(caller, &request)
            .await
            .map_err(HostError::ComputeAuthorization)?;
        self.workload_service
            .execute(request)
            .await
            .map_err(HostError::Workload)
    }

    /// Reconciles an expired workload claim after Compute task authorization.
    ///
    /// # Errors
    ///
    /// Returns a sanitized authorization or workload execution failure.
    pub async fn recover_workload(
        &self,
        caller: &AuthenticatedCaller,
        request: GuestWorkloadRequest,
    ) -> Result<WorkloadExecutionResult, HostError> {
        verify_workload_caller(caller, &request)?;
        self.compute_authorizer
            .authorize_workload_execution(caller, &request)
            .await
            .map_err(HostError::ComputeAuthorization)?;
        self.workload_service
            .recover_expired(request)
            .await
            .map_err(HostError::Workload)
    }

    /// Executes an authorized operation on the provider bound to its Compute node.
    ///
    /// # Errors
    ///
    /// Returns a sanitized authorization or provider failure.
    pub async fn execute_runtime_operation(
        &self,
        caller: &AuthenticatedCaller,
        request: RuntimeOperationRequest,
    ) -> Result<RuntimeOperationObservation, HostError> {
        verify_runtime_caller(caller, &request)?;
        self.compute_authorizer
            .authorize_runtime_operation(caller, &request)
            .await
            .map_err(HostError::ComputeAuthorization)?;
        let provider_type = request.provider_type.trim().to_ascii_lowercase();
        let provider = self
            .runtime_operations
            .get(&(provider_type, request.node_id.clone()))
            .ok_or(HostError::ProviderNotFound)?;
        provider
            .execute(&request)
            .await
            .map_err(HostError::Provider)
    }
}

fn verify_workload_caller(
    caller: &AuthenticatedCaller,
    request: &GuestWorkloadRequest,
) -> Result<(), HostError> {
    caller.validate()?;
    if request.context.tenant_id != caller.tenant_id
        || (caller.principal_type == CallerPrincipalType::User
            && request.context.subject_id != caller.subject_id)
        || caller.project_id.as_ref().is_some_and(|caller_project| {
            Some(caller_project) != request.context.project_id.as_ref()
        })
    {
        return Err(HostError::TenantAccessDenied);
    }
    Ok(())
}

fn verify_runtime_caller(
    caller: &AuthenticatedCaller,
    request: &RuntimeOperationRequest,
) -> Result<(), HostError> {
    caller.validate()?;
    if request.context.tenant_id != caller.tenant_id
        || (caller.principal_type == CallerPrincipalType::User
            && request.context.subject_id != caller.subject_id)
        || caller.project_id.as_ref().is_some_and(|caller_project| {
            Some(caller_project) != request.context.project_id.as_ref()
        })
    {
        return Err(HostError::TenantAccessDenied);
    }
    Ok(())
}

/// Sanitized service failures mapped to HTTP response semantics by the route crate.
#[derive(Clone, Copy, Debug, Eq, thiserror::Error, PartialEq)]
pub enum HostError {
    /// Provider configuration or authenticated caller identity is invalid.
    #[error("service host configuration is invalid")]
    InvalidConfiguration,
    /// The request attempts to cross its configured tenant or subject scope.
    #[error("tenant authorization failed")]
    TenantAccessDenied,
    /// The requested provider is not configured.
    #[error("provider is not configured")]
    ProviderNotFound,
    /// VM workload operation failed with a sanitized workload code.
    #[error("workload operation failed")]
    Workload(WorkloadError),
    /// Compute runtime operation failed with a sanitized provider code.
    #[error("runtime provider operation failed")]
    Provider(RuntimeProviderError),
    /// Compute task authorization was denied or unavailable.
    #[error("Compute task authorization failed")]
    ComputeAuthorization(ComputeAuthorizationError),
}

fn valid_id(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 256
        && !value.bytes().any(|byte| byte.is_ascii_control())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use std::collections::BTreeMap;

    use sdkwork_compute_service::{
        ComputeRepository, ComputeService, InMemoryComputeRepository, RuntimeInstanceSpec,
        RuntimeObservedState, RuntimeOperation, RuntimeOperationContext,
        RuntimeOperationObservation, RuntimeOperationOutcome, RuntimeOperationRequest,
    };
    use sdkwork_vm_workload_service::{
        GuestWorkloadRequest, RollbackPolicy, WorkloadArtifact, WorkloadArtifactFormat,
    };

    use super::{
        AuthenticatedCaller, ComputeAuthorizationError, ComputeOperationAuthorizer,
        ComputeTaskAuthorizer,
    };

    fn operation_request() -> RuntimeOperationRequest {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| {
                i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
            });
        RuntimeOperationRequest {
            provider_type: "docker".to_owned(),
            node_id: "node-1".to_owned(),
            context: RuntimeOperationContext {
                tenant_id: "tenant-1".to_owned(),
                subject_id: "subject-1".to_owned(),
                project_id: Some("project-1".to_owned()),
                correlation_id: "trace-1".to_owned(),
                task_id: "task-1".to_owned(),
                operation_id: "operation-1".to_owned(),
                idempotency_key: "idem-1".to_owned(),
                fencing_generation: 7,
                deadline_unix_ms: now.saturating_add(60_000),
            },
            instance_id: "instance-1".to_owned(),
            provider_instance_id: None,
            operation: RuntimeOperation::Create(RuntimeInstanceSpec {
                image: format!("registry.test/worker@sha256:{}", "a".repeat(64)),
                command: Vec::new(),
                cpu_millis: 1000,
                memory_bytes: 64 * 1024 * 1024,
                disk_bytes: None,
                labels: BTreeMap::new(),
            }),
        }
    }

    async fn store_provisioning_instance(
        repository: &InMemoryComputeRepository,
        request: &RuntimeOperationRequest,
    ) {
        repository
            .upsert_instance(sdkwork_compute_service::ComputeInstance {
                tenant_id: request.context.tenant_id.clone(),
                instance_id: request.instance_id.clone(),
                owned_by: request.context.subject_id.clone(),
                purpose: "test".to_owned(),
                offering_id: None,
                node_id: Some(request.node_id.clone()),
                project_id: request.context.project_id.clone(),
                availability_zone: None,
                architecture: "x86_64".to_owned(),
                image_id: None,
                provider_instance_id: None,
                provider_type: "docker".to_owned(),
                vcpu: 1,
                memory_mb: 64,
                disk_mb: 0,
                gpu_count: 0,
                gpu_type: None,
                assurance_level: "test".to_owned(),
                state: "pending".to_owned(),
                state_reason: None,
                termination_protection: false,
                tags: serde_json::json!({}),
                expires_at: None,
                renewed_until: None,
                launched_at: None,
                stopped_at: None,
                terminated_at: None,
                endpoints: Vec::new(),
                metrics: serde_json::Value::Null,
                workspace_ref: None,
                last_failure: None,
                version: 1,
                created_at: "2026-11-29T00:00:00Z".to_owned(),
                updated_at: "2026-11-29T00:00:00Z".to_owned(),
                deleted_at: None,
            })
            .await
            .expect("Compute test instance is stored");
    }

    #[tokio::test]
    async fn task_authorizer_requires_current_compute_lease_and_successful_create() {
        let repository = std::sync::Arc::new(InMemoryComputeRepository::new());
        let repository_port: std::sync::Arc<dyn ComputeRepository> = repository.clone();
        let compute = std::sync::Arc::new(ComputeService::new(repository_port));
        let request = operation_request();
        store_provisioning_instance(&repository, &request).await;
        compute
            .enqueue_runtime_operation(request.clone())
            .await
            .expect("valid operation is persisted");
        let claim = repository
            .claim_next_runtime_operation("worker-1")
            .await
            .expect("repository claims task")
            .expect("queued task is available");
        let authorizer = ComputeTaskAuthorizer::new(compute);
        let caller = AuthenticatedCaller {
            tenant_id: request.context.tenant_id.clone(),
            subject_id: request.context.subject_id.clone(),
            principal_type: super::CallerPrincipalType::User,
            project_id: request.context.project_id.clone(),
        };

        assert_eq!(
            authorizer
                .authorize_runtime_operation(&caller, &request)
                .await,
            Ok(())
        );
        let other_caller = AuthenticatedCaller {
            tenant_id: "tenant-other".to_owned(),
            ..caller.clone()
        };
        assert_eq!(
            authorizer
                .authorize_runtime_operation(&other_caller, &request)
                .await,
            Err(ComputeAuthorizationError::Denied)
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
        let workload = GuestWorkloadRequest::from_compute_operation_for_workload(
            &request,
            sdkwork_vm_workload_service::WorkloadExecutionIdentity {
                operation_id: "deployment-operation-1".to_owned(),
                idempotency_key: "deployment-idempotency-1".to_owned(),
                correlation_id: "deployment-trace-1".to_owned(),
                deadline_unix_ms: request.context.deadline_unix_ms,
            },
            artifact,
            "provider-1".to_owned(),
            RollbackPolicy::Never,
            None,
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
                .authorize_workload_execution(&other_caller, &workload)
                .await,
            Err(ComputeAuthorizationError::Denied)
        );
    }
}
