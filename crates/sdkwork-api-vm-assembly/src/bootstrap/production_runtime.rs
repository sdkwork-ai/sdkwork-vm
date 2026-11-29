use std::{path::PathBuf, sync::Arc, time::Duration};

use async_trait::async_trait;
use sdkwork_database_id::SnowflakeIdGenerator;
use sdkwork_vm_provider_docker::DockerProvider;
use sdkwork_vm_provider_libvirt::{LibvirtConfig, LibvirtProvider};
use sdkwork_vm_service_host::{RuntimeProviderBinding, VmServiceHost};
use sdkwork_vm_workload_repository_sqlx::PgWorkloadExecutionRepository;
use sdkwork_vm_workload_service::{
    ExecutionContext, GuestWorkloadExecutor, GuestWorkloadRequest, WorkloadError,
    WorkloadExecutionRepository, WorkloadExecutionService, WorkloadHandle,
};
use sdkwork_web_bootstrap::{ReadinessCheck, ReadinessFuture};
use sqlx::{PgPool, postgres::PgPoolOptions};

use super::{ApiAssemblyContext, HttpComputeTaskAuthorizer};

/// Production Provider configuration bound to one authoritative Compute node.
pub enum RuntimeProviderConfig {
    /// Connects to the Docker endpoint selected by the process Docker configuration.
    Docker {
        /// Compute node represented by this Docker Engine.
        node_id: String,
    },
    /// Connects to a constrained libvirt/KVM host and digest-pinned image catalog.
    Libvirt {
        /// Compute node represented by this libvirt connection.
        node_id: String,
        /// Approved libvirt connection URI.
        connection_uri: String,
        /// Read-only digest-pinned qcow2 catalog.
        image_directory: PathBuf,
        /// Provider-owned disk overlay directory.
        disk_directory: PathBuf,
        /// Canonical QEMU system emulator executable.
        emulator_path: PathBuf,
    },
}

/// Validated process inputs for production VM runtime composition.
pub struct ProductionRuntimeConfig {
    /// VM-owned PostgreSQL connection URL. Never logged or serialized.
    pub workload_database_url: String,
    /// Bounded connection pool budget for VM workload evidence.
    pub workload_database_max_connections: u32,
    /// Unique Snowflake node ID assigned to this process instance.
    pub id_node_id: u16,
    /// Explicit Compute node-to-Provider bindings.
    pub providers: Vec<RuntimeProviderConfig>,
}

pub(super) async fn from_config(
    config: ProductionRuntimeConfig,
) -> Result<ApiAssemblyContext, String> {
    if config.workload_database_url.trim().is_empty()
        || !(1..=64).contains(&config.workload_database_max_connections)
        || config.providers.is_empty()
    {
        return Err("VM production runtime configuration is invalid".to_owned());
    }
    let id_generator = SnowflakeIdGenerator::new(config.id_node_id)
        .map_err(|_| "VM workload ID generator configuration is invalid".to_owned())?;
    let pool = PgPoolOptions::new()
        .max_connections(config.workload_database_max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&config.workload_database_url)
        .await
        .map_err(|_| "VM workload PostgreSQL connection failed".to_owned())?;
    validate_workload_schema(&pool).await?;

    let providers = connect_providers(config.providers).await?;
    let repository: Arc<dyn WorkloadExecutionRepository> = Arc::new(
        PgWorkloadExecutionRepository::new(pool.clone(), Arc::new(id_generator)),
    );
    let workload_service = WorkloadExecutionService::new(UnavailableGuestExecutor, repository);
    let authorizer = Arc::new(
        HttpComputeTaskAuthorizer::from_env()
            .map_err(|_| "Compute task authorization configuration is invalid".to_owned())?,
    );
    let service_host = Arc::new(
        VmServiceHost::new(authorizer, workload_service, providers)
            .map_err(|_| "VM runtime service composition is invalid".to_owned())?,
    );
    let mut context = ApiAssemblyContext::new(service_host);
    context.readiness_check = Arc::new(WorkloadPostgresReadinessCheck(pool));
    Ok(context)
}

async fn validate_workload_schema(pool: &PgPool) -> Result<(), String> {
    let table = sqlx::query_scalar::<_, Option<String>>(
        "SELECT to_regclass('vm_workload_execution')::text",
    )
    .fetch_one(pool)
    .await
    .map_err(|_| "VM workload PostgreSQL schema check failed".to_owned())?;
    if table.is_none() {
        return Err("VM workload PostgreSQL schema is not initialized".to_owned());
    }
    Ok(())
}

async fn connect_providers(
    configurations: Vec<RuntimeProviderConfig>,
) -> Result<Vec<RuntimeProviderBinding>, String> {
    let mut bindings = Vec::with_capacity(configurations.len());
    for configuration in configurations {
        let binding = match configuration {
            RuntimeProviderConfig::Docker { node_id } => {
                validate_node_id(&node_id)?;
                let provider = DockerProvider::connect_local()
                    .map_err(|_| "configured Docker Provider is unavailable".to_owned())?;
                provider
                    .health_check()
                    .await
                    .map_err(|_| "configured Docker Provider is unavailable".to_owned())?;
                RuntimeProviderBinding {
                    node_id,
                    provider: Arc::new(provider),
                }
            }
            RuntimeProviderConfig::Libvirt {
                node_id,
                connection_uri,
                image_directory,
                disk_directory,
                emulator_path,
            } => {
                validate_node_id(&node_id)?;
                let provider = LibvirtProvider::connect(LibvirtConfig {
                    connection_uri,
                    image_directory,
                    disk_directory,
                    emulator_path,
                })
                .await
                .map_err(|_| "configured libvirt Provider is unavailable".to_owned())?;
                RuntimeProviderBinding {
                    node_id,
                    provider: Arc::new(provider),
                }
            }
        };
        bindings.push(binding);
    }
    Ok(bindings)
}

fn validate_node_id(node_id: &str) -> Result<(), String> {
    if node_id.trim().is_empty()
        || node_id.len() > 256
        || node_id.bytes().any(|byte| byte.is_ascii_control())
    {
        return Err("configured Provider node ID is invalid".to_owned());
    }
    Ok(())
}

#[derive(Clone)]
struct WorkloadPostgresReadinessCheck(PgPool);

impl ReadinessCheck for WorkloadPostgresReadinessCheck {
    fn check(&self) -> ReadinessFuture<'_> {
        let pool = self.0.clone();
        Box::pin(async move {
            sqlx::query("SELECT 1")
                .execute(&pool)
                .await
                .map(|_| ())
                .map_err(|_| "VM workload PostgreSQL is unavailable".to_owned())
        })
    }
}

struct UnavailableGuestExecutor;

#[async_trait]
impl GuestWorkloadExecutor for UnavailableGuestExecutor {
    async fn install(
        &self,
        _: &ExecutionContext,
        _: &GuestWorkloadRequest,
    ) -> Result<WorkloadHandle, WorkloadError> {
        Err(WorkloadError::Unsupported)
    }

    async fn start(&self, _: &ExecutionContext, _: &WorkloadHandle) -> Result<(), WorkloadError> {
        Err(WorkloadError::Unsupported)
    }

    async fn health(&self, _: &ExecutionContext, _: &WorkloadHandle) -> Result<(), WorkloadError> {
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

#[cfg(test)]
mod tests {
    use super::{ProductionRuntimeConfig, RuntimeProviderConfig, from_config};

    #[tokio::test]
    async fn rejects_invalid_id_node_before_database_or_provider_access() {
        let result = from_config(ProductionRuntimeConfig {
            workload_database_url: "postgresql://localhost/unused".to_owned(),
            workload_database_max_connections: 10,
            id_node_id: 2048,
            providers: vec![RuntimeProviderConfig::Docker {
                node_id: "node-1".to_owned(),
            }],
        })
        .await;

        assert_eq!(
            result.err().as_deref(),
            Some("VM workload ID generator configuration is invalid")
        );
    }

    #[tokio::test]
    async fn rejects_empty_provider_configuration_before_database_access() {
        let result = from_config(ProductionRuntimeConfig {
            workload_database_url: "postgresql://localhost/unused".to_owned(),
            workload_database_max_connections: 10,
            id_node_id: 1,
            providers: Vec::new(),
        })
        .await;

        assert_eq!(
            result.err().as_deref(),
            Some("VM production runtime configuration is invalid")
        );
    }
}
