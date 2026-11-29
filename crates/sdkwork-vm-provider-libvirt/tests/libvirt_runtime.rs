//! Opt-in lifecycle contract against a real libvirt system connection.

use std::{
    collections::BTreeMap,
    env, io,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use sdkwork_vm_provider_libvirt::{LibvirtConfig, LibvirtProvider};
use sdkwork_vm_provider_spi::{
    CreateInstanceRequest, RuntimeInstanceState, RuntimeProvider, RuntimeRequestContext,
};

const CONNECTION_ENV: &str = "SDKWORK_VM_LIBVIRT_CONNECTION";
const IMAGE_DIR_ENV: &str = "SDKWORK_VM_LIBVIRT_IMAGE_DIR";
const DISK_DIR_ENV: &str = "SDKWORK_VM_LIBVIRT_DISK_DIR";
const IMAGE_DIGEST_ENV: &str = "SDKWORK_VM_LIBVIRT_IMAGE_DIGEST";
const EMULATOR_ENV: &str = "SDKWORK_VM_LIBVIRT_EMULATOR";

#[tokio::test]
#[ignore = "requires an explicit Linux libvirt system connection and prepared qcow2 image"]
async fn defines_inspects_and_deletes_a_real_libvirt_domain() -> Result<(), String> {
    let connection_uri = env::var(CONNECTION_ENV).unwrap_or_else(|_| "qemu:///system".to_owned());
    let image_directory = env::var(IMAGE_DIR_ENV).map_err(|error| error.to_string())?;
    let disk_directory = env::var(DISK_DIR_ENV).map_err(|error| error.to_string())?;
    let digest = env::var(IMAGE_DIGEST_ENV).map_err(|error| error.to_string())?;
    let emulator_path =
        env::var(EMULATOR_ENV).unwrap_or_else(|_| "/usr/bin/qemu-system-x86_64".to_owned());
    let provider = LibvirtProvider::connect(LibvirtConfig {
        connection_uri,
        image_directory: PathBuf::from(image_directory),
        disk_directory: PathBuf::from(disk_directory),
        emulator_path: PathBuf::from(emulator_path),
    })
    .await
    .map_err(|error| error.to_string())?;

    let unique_id = unique_id().map_err(|error| error.to_string())?;
    let context = request_context(&unique_id).map_err(|error| error.to_string())?;
    let request = CreateInstanceRequest {
        name: format!("sdkwork-vm-it-{unique_id}"),
        image: format!("local/libvirt@sha256:{digest}"),
        command: Vec::new(),
        cpu_millis: 1000,
        memory_bytes: 64 * 1024 * 1024,
        disk_bytes: Some(512 * 1024 * 1024),
        labels: BTreeMap::new(),
    };

    let instance_id = provider
        .create(&context, &request)
        .await
        .map_err(|error| error.to_string())?;
    let result: Result<(), String> = async {
        let observed = provider
            .inspect(&context, &instance_id)
            .await
            .map_err(|error| error.to_string())?;
        if observed.state != RuntimeInstanceState::Exited {
            return Err(format!(
                "expected a defined shut-off domain, got {:?}",
                observed.state
            ));
        }
        provider
            .delete(&context, &instance_id)
            .await
            .map_err(|error| error.to_string())?;
        Ok(())
    }
    .await;

    let cleanup = provider.delete(&context, &instance_id).await;
    match (result, cleanup) {
        (Err(error), _) => Err(error),
        (Ok(()), Ok(()) | Err(sdkwork_vm_provider_spi::ProviderError::NotFound)) => Ok(()),
        (Ok(()), Err(error)) => Err(error.to_string()),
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
    Ok(RuntimeRequestContext {
        compute_instance_id: format!("instance-{unique_id}"),
        compute_node_id: "libvirt-integration-node".to_owned(),
        tenant_id: "libvirt-integration-test".to_owned(),
        subject_id: "libvirt-integration-test-runner".to_owned(),
        project_id: Some("libvirt-integration-test".to_owned()),
        correlation_id: format!("libvirt-it-correlation-{unique_id}"),
        task_id: format!("libvirt-it-task-{unique_id}"),
        operation_id: format!("libvirt-it-operation-{unique_id}"),
        idempotency_key: format!("libvirt-it-idempotency-{unique_id}"),
        fencing_generation: 1,
        deadline_unix_ms,
    })
}
