//! Authenticated caller identity validation contract tests.

use sdkwork_vm_service_host::{AuthenticatedCaller, CallerPrincipalType};

#[test]
fn accepts_framework_projected_api_key_principal() {
    let caller = AuthenticatedCaller {
        tenant_id: "tenant-1".to_owned(),
        subject_id: "compute-ingress-key".to_owned(),
        principal_type: CallerPrincipalType::ApiKey,
        project_id: None,
    };

    assert_eq!(caller.validate(), Ok(()));
}

#[test]
fn rejects_empty_framework_projected_identity() {
    let caller = AuthenticatedCaller {
        tenant_id: " ".to_owned(),
        subject_id: "compute-ingress-key".to_owned(),
        principal_type: CallerPrincipalType::ApiKey,
        project_id: None,
    };

    assert_eq!(
        caller.validate(),
        Err(sdkwork_vm_service_host::HostError::InvalidConfiguration)
    );
}

#[test]
fn distinguishes_human_and_machine_principals() {
    let user = AuthenticatedCaller {
        tenant_id: "tenant-1".to_owned(),
        subject_id: "user-1".to_owned(),
        principal_type: CallerPrincipalType::User,
        project_id: Some("project-1".to_owned()),
    };
    let service = AuthenticatedCaller {
        tenant_id: "tenant-1".to_owned(),
        subject_id: "compute-ingress-key".to_owned(),
        principal_type: CallerPrincipalType::ApiKey,
        project_id: None,
    };

    assert_ne!(user.principal_type, service.principal_type);
}
