//! Provider contract tests using a stateful in-memory runtime fake.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use sdkwork_compute_service::{
    RuntimeInstanceSpec, RuntimeObservedState, RuntimeOperation, RuntimeOperationContext,
    RuntimeOperationKind, RuntimeOperationOutcome, RuntimeOperationProvider,
    RuntimeOperationRequest, RuntimeProviderError,
};
use sdkwork_vm_compute_adapter::ComputeRuntimeProviderAdapter;
use sdkwork_vm_provider_spi::{
    Capability, CapabilityDescriptor, CapabilityLevel, CapabilityMatrix, CreateInstanceRequest,
    ProviderError, RuntimeInstance, RuntimeInstanceId, RuntimeInstanceState, RuntimeProvider,
    RuntimeRequestContext,
};

#[derive(Clone)]
struct FakeProvider {
    capabilities: CapabilityMatrix,
    instances: Arc<Mutex<BTreeMap<String, RuntimeInstance>>>,
    calls: Arc<Mutex<Vec<ProviderCall>>>,
    next_error: Arc<Mutex<Option<(ProviderCallKind, ProviderError)>>>,
    start_delay: Arc<Mutex<Option<Duration>>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProviderCallKind {
    Create,
    Inspect,
    Start,
    Stop,
    Restart,
    Delete,
}

#[derive(Clone, Debug)]
enum ProviderCall {
    Create(Box<RuntimeRequestContext>, Box<CreateInstanceRequest>),
    Inspect,
    Start,
    Stop,
    Restart,
    Delete,
}

impl ProviderCall {
    fn create_data(&self) -> Option<(&RuntimeRequestContext, &CreateInstanceRequest)> {
        match self {
            Self::Create(context, request) => Some((context, request)),
            Self::Inspect | Self::Start | Self::Stop | Self::Restart | Self::Delete => None,
        }
    }

    fn kind(&self) -> ProviderCallKind {
        match self {
            Self::Create(_, _) => ProviderCallKind::Create,
            Self::Inspect => ProviderCallKind::Inspect,
            Self::Start => ProviderCallKind::Start,
            Self::Stop => ProviderCallKind::Stop,
            Self::Restart => ProviderCallKind::Restart,
            Self::Delete => ProviderCallKind::Delete,
        }
    }
}

impl FakeProvider {
    fn new() -> Self {
        Self::with_capabilities([
            Capability::Create,
            Capability::Inspect,
            Capability::Start,
            Capability::Stop,
            Capability::Restart,
            Capability::Delete,
        ])
    }

    fn with_capabilities(capabilities: impl IntoIterator<Item = Capability>) -> Self {
        let descriptors = capabilities.into_iter().map(|capability| {
            (
                capability,
                CapabilityDescriptor {
                    supported: true,
                    version: Some("fake-1".to_owned()),
                    level: CapabilityLevel::Standard,
                    parameter_limits: BTreeMap::new(),
                    applicable_conditions: Vec::new(),
                    runtime_requirements: Vec::new(),
                    limitations: Vec::new(),
                    failure_reasons: Vec::new(),
                },
            )
        });

        Self {
            capabilities: CapabilityMatrix::new("docker", "fake-1", descriptors),
            instances: Arc::default(),
            calls: Arc::default(),
            next_error: Arc::default(),
            start_delay: Arc::default(),
        }
    }

    fn calls(&self) -> Vec<ProviderCall> {
        self.calls.lock().expect("calls mutex is available").clone()
    }

    fn fail_next(&self, kind: ProviderCallKind, error: ProviderError) {
        *self.next_error.lock().expect("error mutex is available") = Some((kind, error));
    }

    fn set_start_delay(&self, delay: Duration) {
        *self.start_delay.lock().expect("delay mutex is available") = Some(delay);
    }

    fn alter_instance(
        &self,
        provider_instance_id: &str,
        change: impl FnOnce(&mut RuntimeInstance),
    ) {
        let mut instances = self.instances.lock().expect("instances mutex is available");
        let instance = instances
            .values_mut()
            .find(|instance| instance.id.as_str() == provider_instance_id)
            .expect("provider instance exists");
        change(instance);
    }

    fn push_call(&self, call: &ProviderCall) -> Result<(), ProviderError> {
        self.calls
            .lock()
            .expect("calls mutex is available")
            .push(call.clone());
        let mut next_error = self.next_error.lock().expect("error mutex is available");
        if next_error
            .as_ref()
            .is_some_and(|(kind, _)| *kind == call.kind())
        {
            let (_, error) = next_error.take().expect("matching error exists");
            Err(error)
        } else {
            Ok(())
        }
    }
}

#[async_trait]
impl RuntimeProvider for FakeProvider {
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
        self.push_call(&ProviderCall::Create(
            Box::new(context.clone()),
            Box::new(request.clone()),
        ))?;
        request.validate()?;
        let mut instances = self.instances.lock().expect("instances mutex is available");
        if instances.contains_key(&request.name) {
            return Err(ProviderError::Conflict);
        }
        let mut labels = request.labels.clone();
        labels.insert(
            "io.sdkwork.vm.compute-instance".to_owned(),
            request.name.clone(),
        );
        labels.insert(
            "io.sdkwork.vm.operation-id".to_owned(),
            context.operation_id.clone(),
        );
        let instance = RuntimeInstance {
            id: RuntimeInstanceId::new(request.name.clone())?,
            name: request.name.clone(),
            image: request.image.clone(),
            state: RuntimeInstanceState::Created,
            labels,
        };
        let id = instance.id.clone();
        instances.insert(request.name.clone(), instance);
        Ok(id)
    }

    async fn inspect(
        &self,
        _context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<RuntimeInstance, ProviderError> {
        self.push_call(&ProviderCall::Inspect)?;
        self.instances
            .lock()
            .expect("instances mutex is available")
            .values()
            .find(|instance| instance.id == *instance_id || instance.name == instance_id.as_str())
            .cloned()
            .ok_or(ProviderError::NotFound)
    }

    async fn start(
        &self,
        _context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError> {
        self.push_call(&ProviderCall::Start)?;
        let delay = self
            .start_delay
            .lock()
            .expect("delay mutex is available")
            .take();
        if let Some(delay) = delay {
            tokio::time::sleep(delay).await;
        }
        self.update_state(instance_id, RuntimeInstanceState::Running)
    }

    async fn stop(
        &self,
        _context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError> {
        self.push_call(&ProviderCall::Stop)?;
        self.update_state(instance_id, RuntimeInstanceState::Exited)
    }

    async fn restart(
        &self,
        _context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError> {
        self.push_call(&ProviderCall::Restart)?;
        self.update_state(instance_id, RuntimeInstanceState::Running)
    }

    async fn delete(
        &self,
        _context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError> {
        self.push_call(&ProviderCall::Delete)?;
        let mut instances = self.instances.lock().expect("instances mutex is available");
        let name = instances
            .iter()
            .find_map(|(name, instance)| (instance.id == *instance_id).then(|| name.clone()))
            .ok_or(ProviderError::NotFound)?;
        instances.remove(&name);
        Ok(())
    }
}

impl FakeProvider {
    fn update_state(
        &self,
        instance_id: &RuntimeInstanceId,
        state: RuntimeInstanceState,
    ) -> Result<(), ProviderError> {
        let mut instances = self.instances.lock().expect("instances mutex is available");
        let instance = instances
            .values_mut()
            .find(|instance| instance.id == *instance_id)
            .ok_or(ProviderError::NotFound)?;
        instance.state = state;
        Ok(())
    }
}

fn adapter(provider: &FakeProvider) -> ComputeRuntimeProviderAdapter {
    ComputeRuntimeProviderAdapter::new("node-1", Arc::new(provider.clone()))
        .expect("node configuration is valid")
}

fn context() -> RuntimeOperationContext {
    RuntimeOperationContext {
        tenant_id: "tenant-1".to_owned(),
        subject_id: "subject-1".to_owned(),
        project_id: Some("project-1".to_owned()),
        correlation_id: "trace-1".to_owned(),
        task_id: "task-1".to_owned(),
        operation_id: "operation-1".to_owned(),
        idempotency_key: "stable-retry-token".to_owned(),
        fencing_generation: 8,
        deadline_unix_ms: unix_time_millis() + 60_000,
    }
}

fn create_request() -> RuntimeOperationRequest {
    RuntimeOperationRequest {
        provider_type: "docker".to_owned(),
        node_id: "node-1".to_owned(),
        context: context(),
        instance_id: "compute-instance-1".to_owned(),
        provider_instance_id: None,
        operation: RuntimeOperation::Create(RuntimeInstanceSpec {
            image: format!("registry.example/worker@sha256:{}", "a".repeat(64)),
            command: vec!["worker".to_owned()],
            cpu_millis: 1000,
            memory_bytes: 64 * 1024 * 1024,
            disk_bytes: None,
            labels: BTreeMap::new(),
        }),
    }
}

fn unix_time_millis() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("wall clock is after the Unix epoch")
            .as_millis(),
    )
    .expect("current Unix time fits in i64")
}

#[tokio::test]
async fn creates_a_compute_owned_instance_and_preserves_operation_context() {
    let provider = FakeProvider::new();
    let request = create_request();

    let result = adapter(&provider)
        .execute(&request)
        .await
        .expect("valid create succeeds");

    assert_eq!(result.operation_id, request.context.operation_id);
    assert_eq!(result.instance_id, request.instance_id);
    assert_eq!(result.fencing_generation, 8);
    assert_eq!(result.outcome, RuntimeOperationOutcome::Applied);
    assert_eq!(result.state, RuntimeObservedState::Created);
    assert!(result.provider_instance_id.is_some());
    let calls = provider.calls();
    let (provider_context, create_request) = calls
        .first()
        .and_then(ProviderCall::create_data)
        .expect("first provider call is create");
    assert_eq!(provider_context.tenant_id, "tenant-1");
    assert_eq!(provider_context.subject_id, "subject-1");
    assert_eq!(provider_context.project_id.as_deref(), Some("project-1"));
    assert_eq!(provider_context.correlation_id, "trace-1");
    assert_eq!(provider_context.task_id, "task-1");
    assert_eq!(provider_context.operation_id, "operation-1");
    assert_eq!(provider_context.idempotency_key, "stable-retry-token");
    assert_eq!(provider_context.fencing_generation, 8);
    assert_eq!(
        provider_context.deadline_unix_ms,
        request.context.deadline_unix_ms
    );
    assert_eq!(
        create_request.labels["sdkwork.compute.tenant-id"],
        "tenant-1"
    );
    assert_eq!(
        create_request.labels["sdkwork.compute.instance-id"],
        "compute-instance-1"
    );
    assert_eq!(create_request.labels["sdkwork.compute.node-id"], "node-1");
}

#[tokio::test]
async fn retries_create_by_deterministic_identity_and_verifies_ownership() {
    let provider = FakeProvider::new();
    let request = create_request();
    let adapter = adapter(&provider);

    let created = adapter
        .execute(&request)
        .await
        .expect("first create succeeds");
    let retried = adapter
        .execute(&request)
        .await
        .expect("matching existing instance is idempotent");

    assert_eq!(retried.outcome, RuntimeOperationOutcome::AlreadyApplied);
    assert_eq!(retried.provider_instance_id, created.provider_instance_id);
    assert_eq!(
        provider
            .calls()
            .iter()
            .filter(|call| call.kind() == ProviderCallKind::Create)
            .count(),
        2
    );
}

#[tokio::test]
async fn create_conflict_with_another_compute_owner_is_rejected() {
    let provider = FakeProvider::new();
    let adapter = adapter(&provider);
    let request = create_request();
    let created = adapter
        .execute(&request)
        .await
        .expect("seed create succeeds");
    let provider_instance_id = created
        .provider_instance_id
        .as_deref()
        .expect("create returns a provider handle");
    provider.alter_instance(provider_instance_id, |instance| {
        instance.labels.insert(
            "sdkwork.compute.tenant-id".to_owned(),
            "tenant-other".to_owned(),
        );
    });

    assert_eq!(
        adapter.execute(&request).await,
        Err(RuntimeProviderError::Conflict)
    );
}

#[tokio::test]
async fn refuses_a_foreign_provider_handle_before_mutation() {
    let provider = FakeProvider::new();
    let adapter = adapter(&provider);
    let created = adapter
        .execute(&create_request())
        .await
        .expect("seed create succeeds");
    let provider_instance_id = created
        .provider_instance_id
        .expect("provider handle exists");
    provider.alter_instance(&provider_instance_id, |instance| {
        instance.labels.insert(
            "sdkwork.compute.instance-id".to_owned(),
            "other-instance".to_owned(),
        );
    });
    let mut request = create_request();
    request.operation = RuntimeOperation::Stop;
    request.provider_instance_id = Some(provider_instance_id);

    assert_eq!(
        adapter.execute(&request).await,
        Err(RuntimeProviderError::Conflict)
    );
    assert_eq!(
        provider
            .calls()
            .iter()
            .filter(|call| call.kind() == ProviderCallKind::Stop)
            .count(),
        0
    );
}

#[tokio::test]
async fn reports_disk_resize_as_unsupported_without_provider_execution() {
    let provider = FakeProvider::new();
    let mut request = create_request();
    let RuntimeOperation::Create(spec) = &mut request.operation else {
        unreachable!();
    };
    spec.disk_bytes = Some(20 * 1024 * 1024 * 1024);

    assert_eq!(
        adapter(&provider).execute(&request).await,
        Err(RuntimeProviderError::Unsupported {
            operation: RuntimeOperationKind::Create,
        })
    );
    assert!(provider.calls().is_empty());
}

#[tokio::test]
async fn delete_by_stable_compute_identity_is_idempotent_when_already_absent() {
    let provider = FakeProvider::new();
    let mut request = create_request();
    request.operation = RuntimeOperation::Delete;

    let observation = adapter(&provider)
        .execute(&request)
        .await
        .expect("ensuring absence is an idempotent delete");

    assert_eq!(observation.outcome, RuntimeOperationOutcome::AlreadyApplied);
    assert_eq!(observation.state, RuntimeObservedState::Removing);
    assert!(observation.provider_instance_id.is_none());
    assert_eq!(
        provider
            .calls()
            .iter()
            .filter(|call| call.kind() == ProviderCallKind::Delete)
            .count(),
        0
    );
}

#[tokio::test]
async fn rejects_mismatched_target_and_missing_operation_capability() {
    let provider = FakeProvider::new();
    let configured_adapter = adapter(&provider);
    let mut wrong_node = create_request();
    wrong_node.node_id = "node-2".to_owned();
    assert_eq!(
        configured_adapter.execute(&wrong_node).await,
        Err(RuntimeProviderError::Rejected)
    );

    let no_restart = FakeProvider::with_capabilities([
        Capability::Create,
        Capability::Inspect,
        Capability::Start,
        Capability::Stop,
        Capability::Delete,
    ]);
    let mut unsupported = create_request();
    unsupported.operation = RuntimeOperation::Restart;
    assert_eq!(
        adapter(&no_restart).execute(&unsupported).await,
        Err(RuntimeProviderError::Unsupported {
            operation: RuntimeOperationKind::Restart,
        })
    );
    assert!(no_restart.calls().is_empty());
}

#[tokio::test]
async fn expired_deadline_and_invalid_context_are_rejected_before_dispatch() {
    let provider = FakeProvider::new();
    let adapter = adapter(&provider);
    let mut expired = create_request();
    expired.context.deadline_unix_ms = unix_time_millis() - 1;
    assert_eq!(
        adapter.execute(&expired).await,
        Err(RuntimeProviderError::DeadlineExceededBeforeExecution)
    );

    let mut invalid_fence = create_request();
    invalid_fence.context.fencing_generation = -1;
    assert_eq!(
        adapter.execute(&invalid_fence).await,
        Err(RuntimeProviderError::Rejected)
    );
    assert!(provider.calls().is_empty());
}

#[tokio::test]
async fn mutation_timeout_returns_outcome_unknown_for_compute_reconciliation() {
    let provider = FakeProvider::new();
    let adapter = adapter(&provider);
    let created = adapter
        .execute(&create_request())
        .await
        .expect("seed create succeeds");
    provider.set_start_delay(Duration::from_millis(100));
    let mut request = create_request();
    request.provider_instance_id = created.provider_instance_id;
    request.operation = RuntimeOperation::Start;
    request.context.deadline_unix_ms = unix_time_millis() + 20;

    assert_eq!(
        adapter.execute(&request).await,
        Err(RuntimeProviderError::OutcomeUnknown)
    );
}

#[tokio::test]
async fn maps_provider_failures_by_operation_ambiguity() {
    let provider = FakeProvider::new();
    provider.fail_next(ProviderCallKind::Create, ProviderError::Unavailable);
    assert_eq!(
        adapter(&provider).execute(&create_request()).await,
        Err(RuntimeProviderError::OutcomeUnknown)
    );

    let provider = FakeProvider::new();
    provider.fail_next(ProviderCallKind::Create, ProviderError::Rejected);
    assert_eq!(
        adapter(&provider).execute(&create_request()).await,
        Err(RuntimeProviderError::Rejected)
    );

    let provider = FakeProvider::new();
    provider.fail_next(ProviderCallKind::Inspect, ProviderError::NotFound);
    assert_eq!(
        adapter(&provider).execute(&create_request()).await,
        Err(RuntimeProviderError::NotFound)
    );
}

#[tokio::test]
async fn maps_mutations_to_truthful_normalized_observations() {
    let provider = FakeProvider::new();
    let adapter = adapter(&provider);
    let created = adapter
        .execute(&create_request())
        .await
        .expect("create succeeds");
    let provider_instance_id = created.provider_instance_id.clone();

    let mut start = create_request();
    start.operation = RuntimeOperation::Start;
    start.provider_instance_id = provider_instance_id.clone();
    let started = adapter.execute(&start).await.expect("start succeeds");
    assert_eq!(started.state, RuntimeObservedState::Running);
    assert_eq!(started.outcome, RuntimeOperationOutcome::Applied);

    let mut repeated_start = start.clone();
    repeated_start.context.operation_id = "operation-2".to_owned();
    let already_started = adapter
        .execute(&repeated_start)
        .await
        .expect("running start is idempotent");
    assert_eq!(
        already_started.outcome,
        RuntimeOperationOutcome::AlreadyApplied
    );

    let mut stop = start;
    stop.context.operation_id = "operation-3".to_owned();
    stop.operation = RuntimeOperation::Stop;
    let stopped = adapter.execute(&stop).await.expect("stop succeeds");
    assert_eq!(stopped.state, RuntimeObservedState::Exited);

    let mut delete = stop;
    delete.context.operation_id = "operation-4".to_owned();
    delete.operation = RuntimeOperation::Delete;
    let deleted = adapter.execute(&delete).await.expect("delete succeeds");
    assert_eq!(deleted.state, RuntimeObservedState::Removing);
    assert_eq!(deleted.outcome, RuntimeOperationOutcome::Applied);
}
