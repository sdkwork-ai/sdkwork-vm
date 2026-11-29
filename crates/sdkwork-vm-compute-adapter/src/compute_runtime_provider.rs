use std::{
    future::Future,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use sdkwork_compute_service::{
    RuntimeObservedState, RuntimeOperation, RuntimeOperationContext, RuntimeOperationKind,
    RuntimeOperationObservation, RuntimeOperationOutcome, RuntimeOperationProvider,
    RuntimeOperationRequest, RuntimeProviderError, validate_runtime_operation_observation,
};
use sdkwork_vm_provider_spi::{
    Capability, CreateInstanceRequest, ProviderError, RuntimeInstance, RuntimeInstanceId,
    RuntimeInstanceState, RuntimeProvider, RuntimeRequestContext,
};
use sha2::{Digest, Sha256};
use tokio::time::{Instant, timeout_at};
use tracing::instrument;

const COMPUTE_TENANT_LABEL: &str = "sdkwork.compute.tenant-id";
const COMPUTE_INSTANCE_LABEL: &str = "sdkwork.compute.instance-id";
const COMPUTE_NODE_LABEL: &str = "sdkwork.compute.node-id";
const PROVIDER_NAME_PREFIX: &str = "vm-";
const PROVIDER_NAME_HASH_BYTES: usize = 24;

#[derive(Clone, Copy)]
enum ProviderCallPhase {
    ReadOnly,
    Mutation,
    ReconcileAfterMutation,
}

/// Adapts one configured Compute node to one runtime provider implementation.
pub struct ComputeRuntimeProviderAdapter {
    node_id: String,
    provider: Arc<dyn RuntimeProvider>,
}

impl ComputeRuntimeProviderAdapter {
    /// Binds the adapter to the provider selected for one Compute node.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeProviderError::Rejected`] for an empty node identifier.
    pub fn new(
        node_id: impl Into<String>,
        provider: Arc<dyn RuntimeProvider>,
    ) -> Result<Self, RuntimeProviderError> {
        let node_id = node_id.into();
        if node_id.trim().is_empty() || node_id.len() > 128 {
            return Err(RuntimeProviderError::Rejected);
        }

        Ok(Self { node_id, provider })
    }
}

#[async_trait::async_trait]
impl RuntimeOperationProvider for ComputeRuntimeProviderAdapter {
    #[instrument(
        skip_all,
        fields(
            tenant_id = %request.context.tenant_id,
            subject_id = %request.context.subject_id,
            project_id = request.context.project_id.as_deref().unwrap_or(""),
            trace_id = %request.context.correlation_id,
            node_id = %request.node_id,
            provider = %request.provider_type,
            operation = ?request.operation.kind(),
            instance_id = %request.instance_id,
            task_id = %request.context.task_id,
            operation_id = %request.context.operation_id,
            fencing_generation = request.context.fencing_generation
        )
    )]
    async fn execute(
        &self,
        request: &RuntimeOperationRequest,
    ) -> Result<RuntimeOperationObservation, RuntimeProviderError> {
        let deadline = validate_request(request, &self.node_id, self.provider.provider_type())?;
        let operation = request.operation.kind();
        require_capability(self.provider.as_ref(), capability_for(operation), operation)?;
        require_capability(
            self.provider.as_ref(),
            Capability::Inspect,
            RuntimeOperationKind::Inspect,
        )?;

        let provider_context = provider_context(request);
        let observation = match &request.operation {
            RuntimeOperation::Create(spec) => {
                self.create(request, spec, &provider_context, deadline)
                    .await
            }
            RuntimeOperation::Start => {
                self.start_or_stop(
                    request,
                    &provider_context,
                    deadline,
                    RuntimeOperationKind::Start,
                )
                .await
            }
            RuntimeOperation::Stop => {
                self.start_or_stop(
                    request,
                    &provider_context,
                    deadline,
                    RuntimeOperationKind::Stop,
                )
                .await
            }
            RuntimeOperation::Restart => self.restart(request, &provider_context, deadline).await,
            RuntimeOperation::Delete => self.delete(request, &provider_context, deadline).await,
            RuntimeOperation::Inspect => self.inspect(request, &provider_context, deadline).await,
        }?;
        validate_runtime_operation_observation(request, &observation)?;
        Ok(observation)
    }
}

impl ComputeRuntimeProviderAdapter {
    async fn create(
        &self,
        request: &RuntimeOperationRequest,
        spec: &sdkwork_compute_service::RuntimeInstanceSpec,
        context: &RuntimeRequestContext,
        deadline: Instant,
    ) -> Result<RuntimeOperationObservation, RuntimeProviderError> {
        if spec.disk_bytes.is_some() {
            return Err(unsupported(RuntimeOperationKind::Create));
        }

        let name = provider_instance_name(&request.context.tenant_id, &request.instance_id);
        let mut labels = spec.labels.clone();
        if labels.contains_key(COMPUTE_TENANT_LABEL)
            || labels.contains_key(COMPUTE_INSTANCE_LABEL)
            || labels.contains_key(COMPUTE_NODE_LABEL)
        {
            return Err(RuntimeProviderError::Rejected);
        }
        labels.insert(
            COMPUTE_TENANT_LABEL.to_owned(),
            request.context.tenant_id.clone(),
        );
        labels.insert(
            COMPUTE_INSTANCE_LABEL.to_owned(),
            request.instance_id.clone(),
        );
        labels.insert(COMPUTE_NODE_LABEL.to_owned(), request.node_id.clone());

        let create_request = CreateInstanceRequest {
            name: name.clone(),
            image: spec.image.clone(),
            command: spec.command.clone(),
            cpu_millis: spec.cpu_millis,
            memory_bytes: spec.memory_bytes,
            disk_bytes: spec.disk_bytes,
            labels,
        };
        create_request
            .validate()
            .map_err(|error| map_provider_error(error, RuntimeOperationKind::Create, false))?;

        if let Some(provider_instance_id) = request.provider_instance_id.as_deref() {
            let instance_id = provider_id(provider_instance_id)?;
            let instance = self
                .inspect_provider(
                    context,
                    &instance_id,
                    deadline,
                    ProviderCallPhase::ReconcileAfterMutation,
                )
                .await?;
            verify_instance(&instance, request, Some(&name), Some(spec.image.as_str()))?;
            return Ok(observation(
                request,
                Some(instance.id.as_str()),
                RuntimeOperationOutcome::AlreadyApplied,
                instance.state,
            ));
        }

        let created_id = match provider_call(
            deadline,
            RuntimeOperationKind::Create,
            ProviderCallPhase::Mutation,
            self.provider.create(context, &create_request),
        )
        .await
        {
            Ok(instance_id) => instance_id,
            Err(RuntimeProviderError::Conflict) => {
                let deterministic_id = RuntimeInstanceId::new(name.clone()).map_err(|error| {
                    map_provider_error(error, RuntimeOperationKind::Inspect, false)
                })?;
                let existing = self
                    .inspect_provider(
                        context,
                        &deterministic_id,
                        deadline,
                        ProviderCallPhase::ReconcileAfterMutation,
                    )
                    .await?;
                verify_instance(&existing, request, Some(&name), Some(spec.image.as_str()))?;
                return Ok(observation(
                    request,
                    Some(existing.id.as_str()),
                    RuntimeOperationOutcome::AlreadyApplied,
                    existing.state,
                ));
            }
            Err(error) => return Err(error),
        };

        let instance = self
            .inspect_provider(
                context,
                &created_id,
                deadline,
                ProviderCallPhase::ReconcileAfterMutation,
            )
            .await?;
        verify_instance(&instance, request, Some(&name), Some(spec.image.as_str()))?;
        Ok(observation(
            request,
            Some(instance.id.as_str()),
            RuntimeOperationOutcome::Applied,
            instance.state,
        ))
    }

    async fn start_or_stop(
        &self,
        request: &RuntimeOperationRequest,
        context: &RuntimeRequestContext,
        deadline: Instant,
        operation: RuntimeOperationKind,
    ) -> Result<RuntimeOperationObservation, RuntimeProviderError> {
        let instance_id = operation_instance_id(request)?;
        let instance = self
            .inspect_provider(context, &instance_id, deadline, ProviderCallPhase::ReadOnly)
            .await?;
        verify_instance(&instance, request, None, None)?;

        if operation == RuntimeOperationKind::Start
            && instance.state == RuntimeInstanceState::Running
        {
            return Ok(observation(
                request,
                Some(instance.id.as_str()),
                RuntimeOperationOutcome::AlreadyApplied,
                instance.state,
            ));
        }
        if operation == RuntimeOperationKind::Stop && instance.state == RuntimeInstanceState::Exited
        {
            return Ok(observation(
                request,
                Some(instance.id.as_str()),
                RuntimeOperationOutcome::AlreadyApplied,
                instance.state,
            ));
        }

        let result = match operation {
            RuntimeOperationKind::Start => {
                provider_call(
                    deadline,
                    operation,
                    ProviderCallPhase::Mutation,
                    self.provider.start(context, &instance.id),
                )
                .await
            }
            RuntimeOperationKind::Stop => {
                provider_call(
                    deadline,
                    operation,
                    ProviderCallPhase::Mutation,
                    self.provider.stop(context, &instance.id),
                )
                .await
            }
            _ => return Err(unsupported(operation)),
        };
        result?;

        let observed = self
            .inspect_provider(
                context,
                &instance.id,
                deadline,
                ProviderCallPhase::ReconcileAfterMutation,
            )
            .await?;
        verify_instance(&observed, request, None, None)?;
        Ok(observation(
            request,
            Some(observed.id.as_str()),
            RuntimeOperationOutcome::Applied,
            observed.state,
        ))
    }

    async fn restart(
        &self,
        request: &RuntimeOperationRequest,
        context: &RuntimeRequestContext,
        deadline: Instant,
    ) -> Result<RuntimeOperationObservation, RuntimeProviderError> {
        let instance_id = operation_instance_id(request)?;
        let instance = self
            .inspect_provider(context, &instance_id, deadline, ProviderCallPhase::ReadOnly)
            .await?;
        verify_instance(&instance, request, None, None)?;
        provider_call(
            deadline,
            RuntimeOperationKind::Restart,
            ProviderCallPhase::Mutation,
            self.provider.restart(context, &instance.id),
        )
        .await?;

        let observed = self
            .inspect_provider(
                context,
                &instance.id,
                deadline,
                ProviderCallPhase::ReconcileAfterMutation,
            )
            .await?;
        verify_instance(&observed, request, None, None)?;
        Ok(observation(
            request,
            Some(observed.id.as_str()),
            RuntimeOperationOutcome::Applied,
            observed.state,
        ))
    }

    async fn delete(
        &self,
        request: &RuntimeOperationRequest,
        context: &RuntimeRequestContext,
        deadline: Instant,
    ) -> Result<RuntimeOperationObservation, RuntimeProviderError> {
        let is_stable_identity = request.provider_instance_id.is_none();
        let instance_id = operation_instance_id(request)?;
        let instance = match self
            .inspect_provider(context, &instance_id, deadline, ProviderCallPhase::ReadOnly)
            .await
        {
            Ok(instance) => instance,
            Err(RuntimeProviderError::NotFound) if is_stable_identity => {
                return Ok(observation(
                    request,
                    None,
                    RuntimeOperationOutcome::AlreadyApplied,
                    RuntimeInstanceState::Removing,
                ));
            }
            Err(error) => return Err(error),
        };
        verify_instance(&instance, request, None, None)?;
        provider_call(
            deadline,
            RuntimeOperationKind::Delete,
            ProviderCallPhase::Mutation,
            self.provider.delete(context, &instance.id),
        )
        .await?;

        Ok(observation(
            request,
            Some(instance.id.as_str()),
            RuntimeOperationOutcome::Applied,
            RuntimeInstanceState::Removing,
        ))
    }

    async fn inspect(
        &self,
        request: &RuntimeOperationRequest,
        context: &RuntimeRequestContext,
        deadline: Instant,
    ) -> Result<RuntimeOperationObservation, RuntimeProviderError> {
        let instance_id = operation_instance_id(request)?;
        let instance = self
            .inspect_provider(context, &instance_id, deadline, ProviderCallPhase::ReadOnly)
            .await?;
        verify_instance(&instance, request, None, None)?;
        Ok(observation(
            request,
            Some(instance.id.as_str()),
            RuntimeOperationOutcome::Observed,
            instance.state,
        ))
    }

    async fn inspect_provider(
        &self,
        context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
        deadline: Instant,
        phase: ProviderCallPhase,
    ) -> Result<RuntimeInstance, RuntimeProviderError> {
        provider_call(
            deadline,
            RuntimeOperationKind::Inspect,
            phase,
            self.provider.inspect(context, instance_id),
        )
        .await
    }
}

fn validate_request(
    request: &RuntimeOperationRequest,
    configured_node_id: &str,
    configured_provider_type: &str,
) -> Result<Instant, RuntimeProviderError> {
    if request.provider_type != configured_provider_type
        || request.node_id != configured_node_id
        || !has_value(&request.instance_id)
        || request.instance_id.len() > 128
        || !valid_context(&request.context)
        || request
            .provider_instance_id
            .as_deref()
            .is_some_and(|id| !has_value(id))
    {
        return Err(RuntimeProviderError::Rejected);
    }

    let now_unix_ms = unix_time_millis();
    if request.context.deadline_unix_ms <= now_unix_ms {
        return Err(RuntimeProviderError::DeadlineExceededBeforeExecution);
    }
    let remaining_ms = u64::try_from(request.context.deadline_unix_ms - now_unix_ms)
        .map_err(|_| RuntimeProviderError::Rejected)?;
    Instant::now()
        .checked_add(Duration::from_millis(remaining_ms))
        .ok_or(RuntimeProviderError::Rejected)
}

fn valid_context(context: &RuntimeOperationContext) -> bool {
    has_value(&context.tenant_id)
        && context.tenant_id.len() <= 128
        && has_value(&context.subject_id)
        && context.subject_id.len() <= 128
        && context
            .project_id
            .as_deref()
            .is_none_or(|project_id| has_value(project_id) && project_id.len() <= 128)
        && has_value(&context.correlation_id)
        && has_value(&context.task_id)
        && has_value(&context.operation_id)
        && has_value(&context.idempotency_key)
        && context.fencing_generation >= 0
}

fn require_capability(
    provider: &dyn RuntimeProvider,
    capability: Capability,
    operation: RuntimeOperationKind,
) -> Result<(), RuntimeProviderError> {
    if provider
        .capabilities()
        .get(capability)
        .is_some_and(|descriptor| descriptor.supported)
    {
        Ok(())
    } else {
        Err(unsupported(operation))
    }
}

fn capability_for(operation: RuntimeOperationKind) -> Capability {
    match operation {
        RuntimeOperationKind::Create => Capability::Create,
        RuntimeOperationKind::Start => Capability::Start,
        RuntimeOperationKind::Stop => Capability::Stop,
        RuntimeOperationKind::Restart => Capability::Restart,
        RuntimeOperationKind::Delete => Capability::Delete,
        RuntimeOperationKind::Inspect => Capability::Inspect,
    }
}

fn provider_context(request: &RuntimeOperationRequest) -> RuntimeRequestContext {
    let context = &request.context;
    RuntimeRequestContext {
        compute_instance_id: request.instance_id.clone(),
        compute_node_id: request.node_id.clone(),
        tenant_id: context.tenant_id.clone(),
        subject_id: context.subject_id.clone(),
        project_id: context.project_id.clone(),
        correlation_id: context.correlation_id.clone(),
        task_id: context.task_id.clone(),
        operation_id: context.operation_id.clone(),
        idempotency_key: context.idempotency_key.clone(),
        fencing_generation: context.fencing_generation,
        deadline_unix_ms: context.deadline_unix_ms,
    }
}

fn operation_instance_id(
    request: &RuntimeOperationRequest,
) -> Result<RuntimeInstanceId, RuntimeProviderError> {
    match request.provider_instance_id.as_deref() {
        Some(provider_instance_id) => provider_id(provider_instance_id),
        None => RuntimeInstanceId::new(provider_instance_name(
            &request.context.tenant_id,
            &request.instance_id,
        ))
        .map_err(|error| map_provider_error(error, RuntimeOperationKind::Inspect, false)),
    }
}

fn provider_id(value: &str) -> Result<RuntimeInstanceId, RuntimeProviderError> {
    RuntimeInstanceId::new(value.to_owned())
        .map_err(|error| map_provider_error(error, RuntimeOperationKind::Inspect, false))
}

fn provider_instance_name(tenant_id: &str, instance_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"sdkwork-vm-compute-instance:v1\0");
    hasher.update(tenant_id.as_bytes());
    hasher.update([0]);
    hasher.update(instance_id.as_bytes());
    let digest = hasher.finalize();
    let mut name = String::with_capacity(PROVIDER_NAME_PREFIX.len() + PROVIDER_NAME_HASH_BYTES * 2);
    name.push_str(PROVIDER_NAME_PREFIX);
    for byte in digest.iter().take(PROVIDER_NAME_HASH_BYTES) {
        use std::fmt::Write as _;
        let _ = write!(name, "{byte:02x}");
    }
    name
}

fn verify_instance(
    instance: &RuntimeInstance,
    request: &RuntimeOperationRequest,
    expected_name: Option<&str>,
    expected_image: Option<&str>,
) -> Result<(), RuntimeProviderError> {
    if expected_name.is_some_and(|name| instance.name != name)
        || expected_image.is_some_and(|image| instance.image != image)
        || instance
            .labels
            .get(COMPUTE_TENANT_LABEL)
            .map(String::as_str)
            != Some(request.context.tenant_id.as_str())
        || instance
            .labels
            .get(COMPUTE_INSTANCE_LABEL)
            .map(String::as_str)
            != Some(request.instance_id.as_str())
        || instance.labels.get(COMPUTE_NODE_LABEL).map(String::as_str)
            != Some(request.node_id.as_str())
    {
        return Err(RuntimeProviderError::Conflict);
    }
    Ok(())
}

async fn provider_call<T>(
    deadline: Instant,
    operation: RuntimeOperationKind,
    phase: ProviderCallPhase,
    future: impl Future<Output = Result<T, ProviderError>>,
) -> Result<T, RuntimeProviderError> {
    if Instant::now() >= deadline {
        return Err(match phase {
            ProviderCallPhase::ReconcileAfterMutation => RuntimeProviderError::OutcomeUnknown,
            ProviderCallPhase::ReadOnly | ProviderCallPhase::Mutation => {
                RuntimeProviderError::DeadlineExceededBeforeExecution
            }
        });
    }

    match timeout_at(deadline, future).await {
        Ok(result) => result.map_err(|error| {
            map_provider_error(
                error,
                operation,
                matches!(
                    phase,
                    ProviderCallPhase::Mutation | ProviderCallPhase::ReconcileAfterMutation
                ),
            )
        }),
        Err(_) if !matches!(phase, ProviderCallPhase::ReadOnly) => {
            Err(RuntimeProviderError::OutcomeUnknown)
        }
        Err(_) => Err(RuntimeProviderError::Unavailable),
    }
}

fn map_provider_error(
    error: ProviderError,
    operation: RuntimeOperationKind,
    may_have_applied: bool,
) -> RuntimeProviderError {
    match error {
        ProviderError::Unsupported => unsupported(operation),
        ProviderError::NotFound => RuntimeProviderError::NotFound,
        ProviderError::Conflict => RuntimeProviderError::Conflict,
        ProviderError::Rejected
        | ProviderError::InvalidName
        | ProviderError::InvalidImage
        | ProviderError::ImageUnavailable
        | ProviderError::InvalidCpuLimit
        | ProviderError::InvalidMemoryLimit
        | ProviderError::InvalidDiskLimit
        | ProviderError::InvalidCommand
        | ProviderError::InvalidLabels => RuntimeProviderError::Rejected,
        ProviderError::Unavailable | ProviderError::InvalidResponse if may_have_applied => {
            RuntimeProviderError::OutcomeUnknown
        }
        ProviderError::Unavailable => RuntimeProviderError::Unavailable,
        ProviderError::InvalidResponse => RuntimeProviderError::InvalidResponse,
    }
}

fn observation(
    request: &RuntimeOperationRequest,
    provider_instance_id: Option<&str>,
    outcome: RuntimeOperationOutcome,
    state: RuntimeInstanceState,
) -> RuntimeOperationObservation {
    RuntimeOperationObservation {
        operation_id: request.context.operation_id.clone(),
        instance_id: request.instance_id.clone(),
        fencing_generation: request.context.fencing_generation,
        provider_instance_id: provider_instance_id.map(str::to_owned),
        outcome,
        state: map_state(state),
        observed_at_unix_ms: unix_time_millis(),
        endpoints: Vec::new(),
        metrics: serde_json::json!({}),
    }
}

fn map_state(state: RuntimeInstanceState) -> RuntimeObservedState {
    match state {
        RuntimeInstanceState::Unknown => RuntimeObservedState::Unknown,
        RuntimeInstanceState::Created => RuntimeObservedState::Created,
        RuntimeInstanceState::Running => RuntimeObservedState::Running,
        RuntimeInstanceState::Paused => RuntimeObservedState::Paused,
        RuntimeInstanceState::Restarting => RuntimeObservedState::Restarting,
        RuntimeInstanceState::Removing => RuntimeObservedState::Removing,
        RuntimeInstanceState::Exited => RuntimeObservedState::Exited,
        RuntimeInstanceState::Dead => RuntimeObservedState::Dead,
    }
}

fn unsupported(operation: RuntimeOperationKind) -> RuntimeProviderError {
    RuntimeProviderError::Unsupported { operation }
}

fn has_value(value: &str) -> bool {
    !value.trim().is_empty()
}

fn unix_time_millis() -> i64 {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use sdkwork_compute_service::{RuntimeOperationKind, RuntimeProviderError};
    use sdkwork_vm_provider_spi::ProviderError;
    use tokio::time::Instant;

    use super::{ProviderCallPhase, provider_call, provider_instance_name};

    #[test]
    fn compute_runtime_names_are_stable_scoped_and_bounded() {
        let first = provider_instance_name("tenant-1", "instance-1");

        assert_eq!(first, provider_instance_name("tenant-1", "instance-1"));
        assert_ne!(first, provider_instance_name("tenant-2", "instance-1"));
        assert_ne!(first, provider_instance_name("tenant-1", "instance-2"));
        assert!(first.starts_with("vm-"));
        assert!(first.len() <= 63);
        assert!(
            first
                .bytes()
                .all(|byte| { byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' })
        );
    }

    #[tokio::test]
    async fn expired_mutation_deadline_prevents_dispatch() {
        let dispatched = AtomicBool::new(false);
        let future = async {
            dispatched.store(true, Ordering::SeqCst);
            Ok::<(), ProviderError>(())
        };

        let result = provider_call(
            Instant::now() - std::time::Duration::from_millis(1),
            RuntimeOperationKind::Start,
            ProviderCallPhase::Mutation,
            future,
        )
        .await;

        assert_eq!(
            result,
            Err(RuntimeProviderError::DeadlineExceededBeforeExecution)
        );
        assert!(!dispatched.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn expired_post_mutation_reconciliation_is_outcome_unknown() {
        let dispatched = AtomicBool::new(false);
        let future = async {
            dispatched.store(true, Ordering::SeqCst);
            Ok::<(), ProviderError>(())
        };

        let result = provider_call(
            Instant::now() - std::time::Duration::from_millis(1),
            RuntimeOperationKind::Inspect,
            ProviderCallPhase::ReconcileAfterMutation,
            future,
        )
        .await;

        assert_eq!(result, Err(RuntimeProviderError::OutcomeUnknown));
        assert!(!dispatched.load(Ordering::SeqCst));
    }
}
