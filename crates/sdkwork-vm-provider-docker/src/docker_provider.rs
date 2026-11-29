use std::collections::HashMap;

use bollard::{
    Docker,
    errors::Error as DockerError,
    models::{ContainerCreateBody, ContainerStateStatusEnum, HostConfig},
    query_parameters::{
        CreateContainerOptionsBuilder, InspectContainerOptionsBuilder,
        RemoveContainerOptionsBuilder, RestartContainerOptionsBuilder,
        StartContainerOptionsBuilder, StopContainerOptionsBuilder,
    },
};
use sdkwork_vm_provider_spi::{
    CapabilityMatrix, CreateInstanceRequest, ProviderError, RuntimeInstance, RuntimeInstanceId,
    RuntimeInstanceState, RuntimeProvider, RuntimeRequestContext,
};

use crate::capabilities::docker_capabilities;

/// Executes runtime commands against one configured Docker Engine.
pub struct DockerProvider {
    client: Docker,
    capabilities: CapabilityMatrix,
}

impl DockerProvider {
    /// Connects to the configured Docker endpoint.
    ///
    /// Bollard resolves `DOCKER_HOST` when it is present and otherwise uses
    /// the platform-local endpoint. This keeps local development, Linux
    /// socket deployments, Windows named pipes, and explicitly configured
    /// service endpoints on the same provider path.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderError::Unavailable`] when the local Engine cannot be reached.
    pub fn connect_local() -> Result<Self, ProviderError> {
        let client = Docker::connect_with_defaults().map_err(|error| map_docker_error(&error))?;
        Ok(Self::from_client(client))
    }

    /// Uses a Bollard client configured with the approved endpoint and transport policy.
    #[must_use]
    pub fn from_client(client: Docker) -> Self {
        Self {
            client,
            capabilities: docker_capabilities(),
        }
    }

    /// Checks Docker Engine reachability without returning provider diagnostics.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderError::Unavailable`] when the Engine cannot be reached.
    pub async fn health_check(&self) -> Result<(), ProviderError> {
        self.client
            .ping()
            .await
            .map(|_| ())
            .map_err(|error| map_docker_error(&error))
    }
}

#[async_trait::async_trait]
impl RuntimeProvider for DockerProvider {
    fn provider_type(&self) -> &'static str {
        "docker"
    }

    fn capabilities(&self) -> &CapabilityMatrix {
        &self.capabilities
    }

    async fn create(
        &self,
        context: &RuntimeRequestContext,
        request: &CreateInstanceRequest,
    ) -> Result<RuntimeInstanceId, ProviderError> {
        request.validate()?;
        if request.disk_bytes.is_some() {
            return Err(ProviderError::Unsupported);
        }

        let cpu_nano_cores = i64::from(request.cpu_millis) * 1_000_000;
        let memory_bytes =
            i64::try_from(request.memory_bytes).map_err(|_| ProviderError::InvalidMemoryLimit)?;
        let mut labels = request.labels.clone();
        labels.insert(
            "io.sdkwork.vm.compute-instance".to_owned(),
            request.name.clone(),
        );
        labels.insert(
            "io.sdkwork.vm.operation-id".to_owned(),
            context.operation_id.clone(),
        );
        let response = self
            .client
            .create_container(
                Some(
                    CreateContainerOptionsBuilder::new()
                        .name(&request.name)
                        .build(),
                ),
                ContainerCreateBody {
                    image: Some(request.image.clone()),
                    cmd: (!request.command.is_empty()).then(|| request.command.clone()),
                    labels: Some(labels.into_iter().collect::<HashMap<_, _>>()),
                    host_config: Some(HostConfig {
                        nano_cpus: Some(cpu_nano_cores),
                        memory: Some(memory_bytes),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .await
            .map_err(|error| map_docker_create_error(&error))?;

        RuntimeInstanceId::new(response.id)
    }

    async fn inspect(
        &self,
        _context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<RuntimeInstance, ProviderError> {
        let container = self
            .client
            .inspect_container(
                instance_id.as_str(),
                Some(InspectContainerOptionsBuilder::new().build()),
            )
            .await
            .map_err(|error| map_docker_error(&error))?;
        let id = RuntimeInstanceId::new(
            container
                .id
                .unwrap_or_else(|| instance_id.as_str().to_owned()),
        )?;
        let name = container
            .name
            .map(|name| name.trim_start_matches('/').to_owned())
            .filter(|name| !name.is_empty())
            .ok_or(ProviderError::InvalidResponse)?;
        let config = container.config.ok_or(ProviderError::InvalidResponse)?;
        let image = config
            .image
            .filter(|image| !image.is_empty())
            .ok_or(ProviderError::InvalidResponse)?;
        let state = container
            .state
            .and_then(|state| state.status)
            .map_or(RuntimeInstanceState::Unknown, map_state);
        let labels = config.labels.unwrap_or_default().into_iter().collect();

        Ok(RuntimeInstance {
            id,
            name,
            image,
            state,
            labels,
        })
    }

    async fn start(
        &self,
        _context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError> {
        self.client
            .start_container(
                instance_id.as_str(),
                Some(StartContainerOptionsBuilder::new().build()),
            )
            .await
            .map_err(|error| map_docker_error(&error))
    }

    async fn stop(
        &self,
        _context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError> {
        self.client
            .stop_container(
                instance_id.as_str(),
                Some(StopContainerOptionsBuilder::new().t(10).build()),
            )
            .await
            .map_err(|error| map_docker_error(&error))
    }

    async fn restart(
        &self,
        _context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError> {
        self.client
            .restart_container(
                instance_id.as_str(),
                Some(RestartContainerOptionsBuilder::new().t(10).build()),
            )
            .await
            .map_err(|error| map_docker_error(&error))
    }

    async fn delete(
        &self,
        context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError> {
        let instance = self.inspect(context, instance_id).await?;
        if matches!(
            instance.state,
            RuntimeInstanceState::Running | RuntimeInstanceState::Restarting
        ) {
            self.stop(context, &instance.id).await?;
        }

        self.client
            .remove_container(
                instance.id.as_str(),
                Some(RemoveContainerOptionsBuilder::new().build()),
            )
            .await
            .map_err(|error| map_docker_error(&error))
    }
}

fn map_state(state: ContainerStateStatusEnum) -> RuntimeInstanceState {
    match state {
        ContainerStateStatusEnum::CREATED => RuntimeInstanceState::Created,
        ContainerStateStatusEnum::RUNNING => RuntimeInstanceState::Running,
        ContainerStateStatusEnum::PAUSED => RuntimeInstanceState::Paused,
        ContainerStateStatusEnum::RESTARTING => RuntimeInstanceState::Restarting,
        ContainerStateStatusEnum::REMOVING => RuntimeInstanceState::Removing,
        ContainerStateStatusEnum::EXITED => RuntimeInstanceState::Exited,
        ContainerStateStatusEnum::DEAD => RuntimeInstanceState::Dead,
        ContainerStateStatusEnum::EMPTY => RuntimeInstanceState::Unknown,
    }
}

pub(crate) fn map_docker_error(error: &DockerError) -> ProviderError {
    match error {
        DockerError::DockerResponseServerError { status_code, .. } => map_status(*status_code),
        _ => ProviderError::Unavailable,
    }
}

fn map_docker_create_error(error: &DockerError) -> ProviderError {
    match error {
        DockerError::DockerResponseServerError {
            status_code: 404, ..
        } => ProviderError::ImageUnavailable,
        _ => map_docker_error(error),
    }
}

fn map_status(status: u16) -> ProviderError {
    match status {
        400 | 422 => ProviderError::Rejected,
        404 => ProviderError::NotFound,
        409 => ProviderError::Conflict,
        _ => ProviderError::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use bollard::{errors::Error as DockerError, models::ContainerStateStatusEnum};
    use sdkwork_vm_provider_spi::{ProviderError, RuntimeInstanceState};

    use super::{map_docker_create_error, map_state, map_status};

    #[test]
    fn maps_docker_states_without_losing_unknown_values() {
        assert_eq!(
            map_state(ContainerStateStatusEnum::RUNNING),
            RuntimeInstanceState::Running
        );
        assert_eq!(
            map_state(ContainerStateStatusEnum::PAUSED),
            RuntimeInstanceState::Paused
        );
        assert_eq!(
            map_state(ContainerStateStatusEnum::RESTARTING),
            RuntimeInstanceState::Restarting
        );
        assert_eq!(
            map_state(ContainerStateStatusEnum::EMPTY),
            RuntimeInstanceState::Unknown
        );
    }

    #[test]
    fn maps_provider_statuses_to_sanitized_errors() {
        assert_eq!(map_status(404), ProviderError::NotFound);
        assert_eq!(map_status(409), ProviderError::Conflict);
        assert_eq!(map_status(422), ProviderError::Rejected);
        assert_eq!(map_status(500), ProviderError::Unavailable);
    }

    #[test]
    fn maps_missing_create_image_to_image_unavailable() {
        let error = DockerError::DockerResponseServerError {
            status_code: 404,
            message: "no such image".to_owned(),
        };

        assert_eq!(
            map_docker_create_error(&error),
            ProviderError::ImageUnavailable
        );
    }
}
