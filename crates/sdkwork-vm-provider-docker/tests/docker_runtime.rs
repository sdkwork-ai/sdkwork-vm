//! Opt-in lifecycle contract against a real Docker Engine.

use std::{
    collections::BTreeMap,
    env,
    error::Error,
    io,
    time::{SystemTime, UNIX_EPOCH},
};

use sdkwork_vm_provider_docker::DockerProvider;
use sdkwork_vm_provider_spi::{
    CreateInstanceRequest, ProviderError, RuntimeInstanceId, RuntimeInstanceState, RuntimeProvider,
    RuntimeRequestContext,
};

const IMAGE_ENV: &str = "SDKWORK_VM_DOCKER_TEST_IMAGE";

#[tokio::test]
#[ignore = "requires explicit Docker daemon access and a shell-capable sha256-pinned image"]
async fn exercises_docker_instance_lifecycle_against_the_real_engine() -> Result<(), Box<dyn Error>>
{
    let image = env::var(IMAGE_ENV).map_err(|_| {
        io::Error::other(format!(
            "set {IMAGE_ENV} to a shell-capable image@sha256:<digest>"
        ))
    })?;
    let provider = DockerProvider::connect_local()?;
    let unique_id = unique_id()?;
    let context = request_context(&unique_id)?;
    let request = CreateInstanceRequest {
        name: format!("sdkwork-vm-it-{unique_id}"),
        image,
        command: vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "sleep 120".to_owned(),
        ],
        cpu_millis: 100,
        memory_bytes: 64 * 1024 * 1024,
        disk_bytes: None,
        labels: BTreeMap::new(),
    };

    request.validate().map_err(|error| {
        io::Error::other(format!(
            "{IMAGE_ENV} must contain an immutable image digest: {error}"
        ))
    })?;

    let (instance_id, operation_result) = exercise_lifecycle(&provider, &context, &request).await;
    let cleanup_result = cleanup_instance(&provider, &context, instance_id.as_ref()).await;

    cleanup_result.map_err(|error| {
        io::Error::other(format!(
            "remove the integration-test container during cleanup: {error}"
        ))
    })?;
    operation_result
        .map_err(|error| io::Error::other(format!("Docker lifecycle contract failed: {error}")))?;

    Ok(())
}

async fn exercise_lifecycle(
    provider: &DockerProvider,
    context: &RuntimeRequestContext,
    request: &CreateInstanceRequest,
) -> (Option<RuntimeInstanceId>, Result<(), String>) {
    let instance_id = match provider.create(context, request).await {
        Ok(instance_id) => instance_id,
        Err(error) => return (None, Err(format!("create: {error}"))),
    };

    let result = async {
        expect_state(
            provider,
            context,
            &instance_id,
            RuntimeInstanceState::Created,
        )
        .await?;

        provider
            .start(context, &instance_id)
            .await
            .map_err(|error| format!("start: {error}"))?;
        expect_state(
            provider,
            context,
            &instance_id,
            RuntimeInstanceState::Running,
        )
        .await?;

        provider
            .stop(context, &instance_id)
            .await
            .map_err(|error| format!("stop: {error}"))?;
        expect_state(
            provider,
            context,
            &instance_id,
            RuntimeInstanceState::Exited,
        )
        .await?;

        provider
            .restart(context, &instance_id)
            .await
            .map_err(|error| format!("restart: {error}"))?;
        expect_state(
            provider,
            context,
            &instance_id,
            RuntimeInstanceState::Running,
        )
        .await?;

        provider
            .delete(context, &instance_id)
            .await
            .map_err(|error| format!("delete: {error}"))?;

        match provider.inspect(context, &instance_id).await {
            Err(ProviderError::NotFound) => Ok(()),
            Err(error) => Err(format!(
                "inspect after delete: expected NotFound, got {error}"
            )),
            Ok(_) => Err("inspect after delete: Docker instance still exists".to_owned()),
        }
    }
    .await;

    (Some(instance_id), result)
}

async fn expect_state(
    provider: &DockerProvider,
    context: &RuntimeRequestContext,
    instance_id: &RuntimeInstanceId,
    expected: RuntimeInstanceState,
) -> Result<(), String> {
    let observed = provider
        .inspect(context, instance_id)
        .await
        .map_err(|error| format!("inspect expecting {expected:?}: {error}"))?;

    if observed.state != expected {
        return Err(format!(
            "inspect: expected state {expected:?}, got {:?}",
            observed.state
        ));
    }

    Ok(())
}

async fn cleanup_instance(
    provider: &DockerProvider,
    context: &RuntimeRequestContext,
    instance_id: Option<&RuntimeInstanceId>,
) -> Result<(), String> {
    let Some(instance_id) = instance_id else {
        return Ok(());
    };

    let _ = provider.stop(context, instance_id).await;

    match provider.delete(context, instance_id).await {
        Ok(()) | Err(ProviderError::NotFound) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

fn unique_id() -> Result<String, io::Error> {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_millis();

    Ok(format!("{}-{timestamp}", std::process::id()))
}

fn request_context(unique_id: &str) -> Result<RuntimeRequestContext, io::Error> {
    let deadline_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_millis();
    let deadline_unix_ms = i64::try_from(deadline_unix_ms)
        .map_err(io::Error::other)?
        .saturating_add(120_000);
    let operation_id = format!("docker-it-operation-{unique_id}");

    Ok(RuntimeRequestContext {
        compute_instance_id: format!("instance-{unique_id}"),
        compute_node_id: "docker-integration-node".to_owned(),
        tenant_id: "docker-integration-test".to_owned(),
        subject_id: "docker-integration-test-runner".to_owned(),
        project_id: Some("docker-integration-test".to_owned()),
        correlation_id: format!("docker-it-correlation-{unique_id}"),
        task_id: format!("docker-it-task-{unique_id}"),
        idempotency_key: format!("docker-it-idempotency-{unique_id}"),
        operation_id,
        fencing_generation: 1,
        deadline_unix_ms,
    })
}
