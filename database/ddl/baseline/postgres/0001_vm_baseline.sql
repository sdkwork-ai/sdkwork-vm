-- SDKWork VM workload execution evidence baseline.

CREATE TABLE IF NOT EXISTS vm_workload_execution (
    id BIGINT NOT NULL PRIMARY KEY,
    tenant_id BIGINT NOT NULL,
    subject_id BIGINT NOT NULL,
    project_id BIGINT,
    operation_id TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    request_fingerprint TEXT NOT NULL,
    fencing_generation BIGINT NOT NULL,
    provider_instance_id TEXT NOT NULL,
    app_id TEXT NOT NULL,
    platform_target_id TEXT NOT NULL,
    deployment_id TEXT NOT NULL,
    release_id TEXT NOT NULL,
    package_id TEXT NOT NULL,
    artifact_digest_sha256 TEXT NOT NULL,
    request_json JSONB NOT NULL,
    state TEXT NOT NULL,
    result_json JSONB,
    claim_id TEXT,
    claim_expires_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT uk_vm_workload_execution_operation UNIQUE (tenant_id, operation_id),
    CONSTRAINT ck_vm_workload_execution_tenant CHECK (tenant_id > 0),
    CONSTRAINT ck_vm_workload_execution_subject CHECK (subject_id > 0),
    CONSTRAINT ck_vm_workload_execution_project CHECK (project_id IS NULL OR project_id > 0),
    CONSTRAINT ck_vm_workload_execution_operation CHECK (char_length(operation_id) BETWEEN 1 AND 256),
    CONSTRAINT ck_vm_workload_execution_idempotency CHECK (char_length(idempotency_key) BETWEEN 1 AND 256),
    CONSTRAINT ck_vm_workload_execution_fingerprint CHECK (char_length(request_fingerprint) = 64),
    CONSTRAINT ck_vm_workload_execution_provider_instance CHECK (char_length(provider_instance_id) BETWEEN 1 AND 256),
    CONSTRAINT ck_vm_workload_execution_artifact_digest CHECK (char_length(artifact_digest_sha256) = 64),
    CONSTRAINT ck_vm_workload_execution_fencing CHECK (fencing_generation >= 0),
    CONSTRAINT ck_vm_workload_execution_state CHECK (state IN ('in_progress', 'completed', 'reconcile_required')),
    CONSTRAINT ck_vm_workload_execution_claim CHECK (
        (state = 'in_progress' AND claim_id IS NOT NULL AND claim_expires_at IS NOT NULL)
        OR (state IN ('completed', 'reconcile_required') AND claim_id IS NULL AND claim_expires_at IS NULL)
    )
);

CREATE INDEX IF NOT EXISTS idx_vm_workload_execution_reconcile
    ON vm_workload_execution (tenant_id, state, claim_expires_at, updated_at)
    WHERE state IN ('in_progress', 'reconcile_required');

CREATE INDEX IF NOT EXISTS idx_vm_workload_execution_artifact
    ON vm_workload_execution (tenant_id, provider_instance_id, updated_at DESC);
