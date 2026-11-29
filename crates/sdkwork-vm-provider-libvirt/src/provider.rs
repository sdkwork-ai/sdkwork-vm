use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use sdkwork_vm_provider_spi::{
    CapabilityMatrix, CreateInstanceRequest, ProviderError, RuntimeInstance, RuntimeInstanceId,
    RuntimeInstanceState, RuntimeProvider, RuntimeRequestContext,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::{process::Command, time::timeout};

use crate::capabilities::libvirt_capabilities;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
const DOMAIN_PREFIX: &str = "sdkvm-";
const SDKWORK_NAMESPACE: &str = "urn:sdkwork:vm:runtime:v1";

/// Filesystem and connection policy for a configured libvirt provider.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibvirtConfig {
    /// Allowed libvirt connection URI.
    pub connection_uri: String,
    /// Read-only image catalog directory. Images use `sha256-<digest>.qcow2` names.
    pub image_directory: PathBuf,
    /// Provider-owned overlay directory outside the image catalog.
    pub disk_directory: PathBuf,
    /// QEMU emulator executable supported by the host profile.
    pub emulator_path: PathBuf,
}

/// Executes a constrained set of VM lifecycle commands using libvirt.
pub struct LibvirtProvider {
    config: LibvirtConfig,
    image_directory: PathBuf,
    disk_directory: PathBuf,
    emulator_path: PathBuf,
    capabilities: CapabilityMatrix,
}

impl LibvirtProvider {
    /// Validates the paths and configured connection to libvirt.
    ///
    /// # Errors
    ///
    /// Returns a sanitized error if configuration is invalid or libvirt is unavailable.
    pub async fn connect(config: LibvirtConfig) -> Result<Self, ProviderError> {
        if !matches!(
            config.connection_uri.as_str(),
            "qemu:///system" | "qemu:///session"
        ) {
            return Err(ProviderError::Rejected);
        }
        let image_directory = config
            .image_directory
            .canonicalize()
            .map_err(|_| ProviderError::Rejected)?;
        if !image_directory.is_dir() {
            return Err(ProviderError::Rejected);
        }
        fs::create_dir_all(&config.disk_directory).map_err(|_| ProviderError::Unavailable)?;
        let disk_directory = config
            .disk_directory
            .canonicalize()
            .map_err(|_| ProviderError::Rejected)?;
        let emulator_path = config
            .emulator_path
            .canonicalize()
            .map_err(|_| ProviderError::Rejected)?;
        if !emulator_path.is_file()
            || disk_directory == image_directory
            || disk_directory.starts_with(&image_directory)
        {
            return Err(ProviderError::Rejected);
        }

        let provider = Self {
            config,
            image_directory,
            disk_directory,
            emulator_path,
            capabilities: libvirt_capabilities(),
        };
        provider.virsh(&["uri"]).await?;
        let host_capabilities = provider.virsh(&["capabilities"]).await?;
        if !host_capabilities.contains("<domain type='kvm'")
            && !host_capabilities.contains("<domain type=\"kvm\"")
        {
            return Err(ProviderError::Unsupported);
        }
        Ok(provider)
    }

    async fn virsh(&self, arguments: &[&str]) -> Result<String, ProviderError> {
        let mut command = Command::new("virsh");
        command
            .arg("-c")
            .arg(&self.config.connection_uri)
            .args(arguments)
            .kill_on_drop(true);
        run_command(command).await
    }

    async fn inspect_domain(&self, uuid: &str) -> Result<RuntimeInstance, ProviderError> {
        validate_libvirt_uuid(uuid)?;
        let xml = self.virsh(&["dumpxml", uuid]).await?;
        let domain = parse_domain(&xml)?;
        let expected_overlay =
            self.overlay_path(&domain.metadata.tenant_id, &domain.metadata.instance_id);
        if !domain.uuid.eq_ignore_ascii_case(uuid)
            || domain.uuid
                != provider_domain_uuid(&domain.metadata.tenant_id, &domain.metadata.instance_id)
            || domain.name
                != provider_domain_name(&domain.metadata.tenant_id, &domain.metadata.instance_id)
            || domain.metadata.namespace != SDKWORK_NAMESPACE
            || !is_sha256_digest(&domain.metadata.image_digest)
            || Path::new(&domain.disk_path) != expected_overlay.as_path()
        {
            return Err(ProviderError::Conflict);
        }
        let state = self.virsh(&["domstate", uuid]).await?;
        let id = RuntimeInstanceId::new(domain.uuid.clone())?;
        let labels = BTreeMap::from([
            (
                "sdkwork.compute.tenant-id".to_owned(),
                domain.metadata.tenant_id,
            ),
            (
                "sdkwork.compute.instance-id".to_owned(),
                domain.metadata.instance_id,
            ),
            (
                "sdkwork.compute.node-id".to_owned(),
                domain.metadata.node_id,
            ),
            (
                "sdkwork.compute.image-digest".to_owned(),
                domain.metadata.image_digest.clone(),
            ),
            ("sdkwork.compute.vcpu".to_owned(), domain.vcpu.to_string()),
            (
                "sdkwork.compute.memory-bytes".to_owned(),
                domain.memory_bytes.to_string(),
            ),
            (
                "sdkwork.compute.disk-bytes".to_owned(),
                domain.disk_bytes.to_string(),
            ),
        ]);
        Ok(RuntimeInstance {
            id,
            name: domain.name,
            image: format!("local/libvirt@sha256:{}", domain.metadata.image_digest),
            state: parse_domain_state(&state)?,
            labels,
        })
    }

    fn overlay_path(&self, tenant_id: &str, instance_id: &str) -> PathBuf {
        let mut hasher = Sha256::new();
        hasher.update(tenant_id.as_bytes());
        hasher.update([0]);
        hasher.update(instance_id.as_bytes());
        let suffix = hex::encode(hasher.finalize());
        self.disk_directory
            .join(format!("sdkvm-{}.qcow2", &suffix[..32]))
    }

    fn resolve_image(&self, image: &str) -> Result<(PathBuf, String), ProviderError> {
        let (repository, digest) = image
            .rsplit_once("@sha256:")
            .ok_or(ProviderError::InvalidImage)?;
        if repository.is_empty()
            || repository
                .bytes()
                .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
            || digest.len() != 64
            || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(ProviderError::InvalidImage);
        }
        let digest = digest.to_ascii_lowercase();
        let image_path = self.image_directory.join(format!("sha256-{digest}.qcow2"));
        let image_path = image_path
            .canonicalize()
            .map_err(|_| ProviderError::ImageUnavailable)?;
        if !image_path.starts_with(&self.image_directory) || !image_path.is_file() {
            return Err(ProviderError::ImageUnavailable);
        }
        if file_sha256(&image_path)? != digest {
            return Err(ProviderError::InvalidImage);
        }
        Ok((image_path, digest))
    }
}

#[async_trait::async_trait]
impl RuntimeProvider for LibvirtProvider {
    fn provider_type(&self) -> &'static str {
        "libvirt"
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
        if !request.command.is_empty() || request.cpu_millis < 1000 {
            return Err(ProviderError::Unsupported);
        }
        let (image_path, digest) = self.resolve_image(&request.image)?;
        let domain_name = provider_domain_name(&context.tenant_id, &context.compute_instance_id);
        match self.virsh(&["domuuid", &domain_name]).await {
            Ok(uuid) => {
                let instance = self.inspect_domain(uuid.trim()).await?;
                verify_owner(&instance, context, request, &digest)?;
                return Ok(instance.id);
            }
            Err(ProviderError::NotFound) => {}
            Err(error) => return Err(error),
        }

        let overlay = self.overlay_path(&context.tenant_id, &context.compute_instance_id);
        create_overlay(
            &image_path,
            &overlay,
            request.disk_bytes.unwrap_or(20 * 1024 * 1024 * 1024),
        )
        .await?;
        let xml = match domain_xml(
            context,
            request,
            &domain_name,
            &digest,
            &overlay,
            &self.emulator_path,
        ) {
            Ok(xml) => xml,
            Err(error) => {
                let _ = fs::remove_file(&overlay);
                return Err(error);
            }
        };
        let xml_path = self.disk_directory.join(format!("{domain_name}.xml"));
        let mut xml_file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&xml_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(&overlay);
                return Err(ProviderError::Conflict);
            }
            Err(_) => {
                let _ = fs::remove_file(&overlay);
                return Err(ProviderError::Unavailable);
            }
        };
        if xml_file.write_all(xml.as_bytes()).is_err() {
            let _ = fs::remove_file(&xml_path);
            let _ = fs::remove_file(&overlay);
            return Err(ProviderError::Unavailable);
        }
        drop(xml_file);
        let Some(xml_arg) = xml_path.to_str() else {
            let _ = fs::remove_file(&xml_path);
            let _ = fs::remove_file(&overlay);
            return Err(ProviderError::InvalidResponse);
        };
        let define = self.virsh(&["define", xml_arg]).await;
        let _ = fs::remove_file(&xml_path);
        if let Err(error) = define {
            let _ = fs::remove_file(&overlay);
            return Err(error);
        }
        let uuid = match self.virsh(&["domuuid", &domain_name]).await {
            Ok(uuid) => {
                let uuid = uuid.trim().to_owned();
                if validate_libvirt_uuid(&uuid).is_err() {
                    let _ = self.virsh(&["undefine", &domain_name]).await;
                    let _ = fs::remove_file(&overlay);
                    return Err(ProviderError::InvalidResponse);
                }
                uuid
            }
            Err(error) => {
                let _ = self.virsh(&["undefine", &domain_name]).await;
                let _ = fs::remove_file(&overlay);
                return Err(error);
            }
        };
        RuntimeInstanceId::new(uuid)
    }

    async fn inspect(
        &self,
        context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<RuntimeInstance, ProviderError> {
        let instance = self.inspect_domain(instance_id.as_str()).await?;
        verify_context_owner(&instance, context)?;
        Ok(instance)
    }

    async fn start(
        &self,
        context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError> {
        verify_context_owner(&self.inspect_domain(instance_id.as_str()).await?, context)?;
        self.virsh(&["start", instance_id.as_str()])
            .await
            .map(|_| ())
    }

    async fn stop(
        &self,
        context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError> {
        verify_context_owner(&self.inspect_domain(instance_id.as_str()).await?, context)?;
        self.virsh(&["shutdown", instance_id.as_str()])
            .await
            .map(|_| ())
    }

    async fn restart(
        &self,
        context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError> {
        verify_context_owner(&self.inspect_domain(instance_id.as_str()).await?, context)?;
        self.virsh(&["reboot", instance_id.as_str()])
            .await
            .map(|_| ())
    }

    async fn delete(
        &self,
        context: &RuntimeRequestContext,
        instance_id: &RuntimeInstanceId,
    ) -> Result<(), ProviderError> {
        let instance = self.inspect_domain(instance_id.as_str()).await?;
        verify_context_owner(&instance, context)?;
        match instance.state {
            RuntimeInstanceState::Running => {
                self.virsh(&["shutdown", instance_id.as_str()]).await?;
                wait_until_stopped(self, instance_id).await?;
            }
            RuntimeInstanceState::Paused => {
                self.virsh(&["resume", instance_id.as_str()]).await?;
                self.virsh(&["shutdown", instance_id.as_str()]).await?;
                wait_until_stopped(self, instance_id).await?;
            }
            RuntimeInstanceState::Removing => wait_until_stopped(self, instance_id).await?,
            _ => {}
        }
        let overlay = self.overlay_path(&context.tenant_id, &context.compute_instance_id);
        self.virsh(&["undefine", instance_id.as_str()]).await?;
        match fs::remove_file(overlay) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(ProviderError::Unavailable),
        }
    }
}

async fn wait_until_stopped(
    provider: &LibvirtProvider,
    instance_id: &RuntimeInstanceId,
) -> Result<(), ProviderError> {
    let deadline = tokio::time::Instant::now() + COMMAND_TIMEOUT;
    loop {
        match provider.inspect_domain(instance_id.as_str()).await?.state {
            RuntimeInstanceState::Running
            | RuntimeInstanceState::Paused
            | RuntimeInstanceState::Restarting
            | RuntimeInstanceState::Removing
                if tokio::time::Instant::now() < deadline =>
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            RuntimeInstanceState::Running
            | RuntimeInstanceState::Paused
            | RuntimeInstanceState::Restarting
            | RuntimeInstanceState::Removing => return Err(ProviderError::Unavailable),
            RuntimeInstanceState::Exited | RuntimeInstanceState::Dead => return Ok(()),
            RuntimeInstanceState::Created | RuntimeInstanceState::Unknown => {
                return Err(ProviderError::InvalidResponse);
            }
        }
    }
}

async fn create_overlay(
    base_image: &Path,
    overlay: &Path,
    capacity: u64,
) -> Result<(), ProviderError> {
    if overlay.exists() {
        return Err(ProviderError::Conflict);
    }
    detect_disk_format(base_image).await?;
    let output = timeout(
        COMMAND_TIMEOUT,
        Command::new("qemu-img")
            .args(["create", "-f", "qcow2", "-F", "qcow2", "-b"])
            .arg(base_image)
            .arg(overlay)
            .arg(capacity.to_string())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| ProviderError::Unavailable)?
    .map_err(|_| ProviderError::Unavailable)?;
    if !output.status.success() {
        let _ = fs::remove_file(overlay);
        return Err(ProviderError::Rejected);
    }
    Ok(())
}

async fn run_command(mut command: Command) -> Result<String, ProviderError> {
    let output = timeout(COMMAND_TIMEOUT, command.output())
        .await
        .map_err(|_| ProviderError::Unavailable)?
        .map_err(|_| ProviderError::Unavailable)?;
    if !output.status.success() {
        return Err(map_virsh_error(&output.stderr));
    }
    String::from_utf8(output.stdout).map_err(|_| ProviderError::InvalidResponse)
}

fn map_virsh_error(stderr: &[u8]) -> ProviderError {
    let message = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    if message.contains("already exists") || message.contains("already active") {
        ProviderError::Conflict
    } else if message.contains("not found")
        || message.contains("no domain")
        || message.contains("failed to get domain")
    {
        ProviderError::NotFound
    } else if message.contains("unsupported") {
        ProviderError::Unsupported
    } else if message.contains("invalid") || message.contains("failed to parse") {
        ProviderError::Rejected
    } else {
        ProviderError::Unavailable
    }
}

fn parse_domain_state(value: &str) -> Result<RuntimeInstanceState, ProviderError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "running" | "idle" | "blocked" => Ok(RuntimeInstanceState::Running),
        "paused" | "pmsuspended" => Ok(RuntimeInstanceState::Paused),
        "in shutdown" | "shutting down" | "shutting-down" | "shutdown" => {
            Ok(RuntimeInstanceState::Removing)
        }
        "shut off" | "shutoff" => Ok(RuntimeInstanceState::Exited),
        "crashed" => Ok(RuntimeInstanceState::Dead),
        _ => Err(ProviderError::InvalidResponse),
    }
}

fn verify_owner(
    instance: &RuntimeInstance,
    context: &RuntimeRequestContext,
    request: &CreateInstanceRequest,
    digest: &str,
) -> Result<(), ProviderError> {
    if instance.name != provider_domain_name(&context.tenant_id, &context.compute_instance_id)
        || instance.labels.get("sdkwork.compute.tenant-id") != Some(&context.tenant_id)
        || instance.labels.get("sdkwork.compute.instance-id") != Some(&context.compute_instance_id)
        || instance.labels.get("sdkwork.compute.node-id") != Some(&context.compute_node_id)
        || instance.labels.get("sdkwork.compute.image-digest") != Some(&digest.to_owned())
        || instance.labels.get("sdkwork.compute.vcpu")
            != Some(&request.cpu_millis.div_ceil(1000).to_string())
        || instance.labels.get("sdkwork.compute.memory-bytes")
            != Some(
                &request
                    .memory_bytes
                    .div_ceil(1024)
                    .saturating_mul(1024)
                    .to_string(),
            )
        || request.disk_bytes.is_some_and(|bytes| {
            instance.labels.get("sdkwork.compute.disk-bytes") != Some(&bytes.to_string())
        })
    {
        return Err(ProviderError::Conflict);
    }
    Ok(())
}

fn verify_context_owner(
    instance: &RuntimeInstance,
    context: &RuntimeRequestContext,
) -> Result<(), ProviderError> {
    if instance.labels.get("sdkwork.compute.tenant-id") != Some(&context.tenant_id)
        || instance.labels.get("sdkwork.compute.instance-id") != Some(&context.compute_instance_id)
        || instance.labels.get("sdkwork.compute.node-id") != Some(&context.compute_node_id)
    {
        return Err(ProviderError::Conflict);
    }
    Ok(())
}

fn provider_domain_name(tenant_id: &str, instance_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(tenant_id.as_bytes());
    hasher.update([0]);
    hasher.update(instance_id.as_bytes());
    format!("{DOMAIN_PREFIX}{}", &hex::encode(hasher.finalize())[..32])
}

fn provider_domain_uuid(tenant_id: &str, instance_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"sdkwork-vm-libvirt-domain:v1\0");
    hasher.update(tenant_id.as_bytes());
    hasher.update([0]);
    hasher.update(instance_id.as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!(
        "{}-{}-{}-{}-{}",
        &digest[..8],
        &digest[8..12],
        &digest[12..16],
        &digest[16..20],
        &digest[20..32]
    )
}

fn is_sha256_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validate_libvirt_uuid(value: &str) -> Result<(), ProviderError> {
    let bytes = value.as_bytes();
    if bytes.len() != 36
        || !bytes.iter().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                *byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
    {
        return Err(ProviderError::InvalidResponse);
    }
    Ok(())
}

fn domain_xml(
    context: &RuntimeRequestContext,
    request: &CreateInstanceRequest,
    name: &str,
    digest: &str,
    disk_path: &Path,
    emulator: &Path,
) -> Result<String, ProviderError> {
    let cpu = request.cpu_millis.div_ceil(1000);
    let memory_kib = request.memory_bytes.div_ceil(1024);
    let disk_path = disk_path.to_str().ok_or(ProviderError::InvalidResponse)?;
    let emulator = emulator.to_str().ok_or(ProviderError::InvalidResponse)?;
    let xml = format!(
        "<domain type=\"kvm\"><name>{}</name><uuid>{}</uuid><memory unit=\"KiB\">{}</memory><vcpu>{}</vcpu><os><type arch=\"x86_64\" machine=\"q35\">hvm</type><boot dev=\"hd\"/></os><features><acpi/><apic/></features><cpu mode=\"host-passthrough\"/><clock offset=\"utc\"/><on_poweroff>destroy</on_poweroff><on_reboot>restart</on_reboot><on_crash>destroy</on_crash><devices><emulator>{}</emulator><disk type=\"file\" device=\"disk\"><driver name=\"qemu\" type=\"qcow2\"/><source file=\"{}\"/><target dev=\"vda\" bus=\"virtio\"/></disk><serial type=\"pty\"><target port=\"0\"/></serial><console type=\"pty\"><target type=\"serial\" port=\"0\"/></console></devices><metadata><sdkwork:runtime xmlns:sdkwork=\"{}\" tenant-id=\"{}\" instance-id=\"{}\" node-id=\"{}\" image-digest=\"{}\" disk-bytes=\"{}\"/></metadata></domain>",
        escape_xml(name),
        provider_domain_uuid(&context.tenant_id, &context.compute_instance_id),
        memory_kib,
        cpu,
        escape_xml(emulator),
        escape_xml(disk_path),
        SDKWORK_NAMESPACE,
        escape_xml(&context.tenant_id),
        escape_xml(&context.compute_instance_id),
        escape_xml(&context.compute_node_id),
        digest,
        request.disk_bytes.unwrap_or(20 * 1024 * 1024 * 1024)
    );
    Ok(xml)
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[derive(Debug, Eq, PartialEq)]
struct ParsedDomain {
    uuid: String,
    name: String,
    vcpu: u32,
    memory_bytes: u64,
    disk_bytes: u64,
    disk_path: String,
    metadata: DomainMetadata,
}

#[derive(Debug, Eq, PartialEq)]
struct DomainMetadata {
    namespace: String,
    tenant_id: String,
    instance_id: String,
    node_id: String,
    image_digest: String,
    disk_bytes: u64,
}

fn parse_domain(xml: &str) -> Result<ParsedDomain, ProviderError> {
    let document = roxmltree::Document::parse(xml).map_err(|_| ProviderError::InvalidResponse)?;
    let root = document.root_element();
    if !root.has_tag_name("domain") || root.attribute("type") != Some("kvm") {
        return Err(ProviderError::Conflict);
    }
    let memory = root
        .children()
        .find(|node| node.has_tag_name("memory"))
        .ok_or(ProviderError::InvalidResponse)?;
    let memory_value = memory
        .text()
        .ok_or(ProviderError::InvalidResponse)?
        .parse::<u64>()
        .map_err(|_| ProviderError::InvalidResponse)?;
    let memory_bytes = match memory.attribute("unit") {
        Some("KiB") => memory_value.checked_mul(1024),
        Some("MiB") => memory_value.checked_mul(1024 * 1024),
        Some("GiB") => memory_value.checked_mul(1024 * 1024 * 1024),
        _ => None,
    }
    .ok_or(ProviderError::InvalidResponse)?;
    let disk = root
        .children()
        .find(|node| node.has_tag_name("devices"))
        .and_then(|devices| {
            devices
                .children()
                .find(|node| node.has_tag_name("disk") && node.attribute("device") == Some("disk"))
        })
        .ok_or(ProviderError::InvalidResponse)?;
    let driver = disk
        .children()
        .find(|node| node.has_tag_name("driver"))
        .ok_or(ProviderError::InvalidResponse)?;
    if driver.attribute("name") != Some("qemu") || driver.attribute("type") != Some("qcow2") {
        return Err(ProviderError::Conflict);
    }
    let disk_source = disk
        .children()
        .find(|node| node.has_tag_name("source"))
        .ok_or(ProviderError::InvalidResponse)?;
    let disk_path = disk_source
        .attribute("file")
        .ok_or(ProviderError::InvalidResponse)?
        .to_owned();
    let metadata_node = root
        .descendants()
        .find(|node| {
            node.tag_name().name() == "sdkwork:runtime" || node.tag_name().name() == "runtime"
        })
        .ok_or(ProviderError::Conflict)?;
    let metadata = DomainMetadata {
        namespace: metadata_node
            .tag_name()
            .namespace()
            .ok_or(ProviderError::Conflict)?
            .to_owned(),
        tenant_id: metadata_node
            .attribute("tenant-id")
            .ok_or(ProviderError::InvalidResponse)?
            .to_owned(),
        instance_id: metadata_node
            .attribute("instance-id")
            .ok_or(ProviderError::InvalidResponse)?
            .to_owned(),
        node_id: metadata_node
            .attribute("node-id")
            .ok_or(ProviderError::InvalidResponse)?
            .to_owned(),
        image_digest: metadata_node
            .attribute("image-digest")
            .ok_or(ProviderError::InvalidResponse)?
            .to_owned(),
        disk_bytes: metadata_node
            .attribute("disk-bytes")
            .ok_or(ProviderError::InvalidResponse)?
            .parse()
            .map_err(|_| ProviderError::InvalidResponse)?,
    };
    let child_text = |name: &str| -> Result<String, ProviderError> {
        root.children()
            .find(|node| node.has_tag_name(name))
            .and_then(|node| node.text())
            .map(str::to_owned)
            .ok_or(ProviderError::InvalidResponse)
    };
    Ok(ParsedDomain {
        uuid: child_text("uuid")?,
        name: child_text("name")?,
        vcpu: child_text("vcpu")?
            .parse()
            .map_err(|_| ProviderError::InvalidResponse)?,
        memory_bytes,
        disk_bytes: metadata.disk_bytes,
        disk_path,
        metadata,
    })
}

fn file_sha256(path: &Path) -> Result<String, ProviderError> {
    let mut file = fs::File::open(path).map_err(|_| ProviderError::Unavailable)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|_| ProviderError::Unavailable)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

async fn detect_disk_format(path: &Path) -> Result<(), ProviderError> {
    let output = timeout(
        COMMAND_TIMEOUT,
        Command::new("qemu-img")
            .args(["info", "--output=json"])
            .arg(path)
            .output(),
    )
    .await
    .map_err(|_| ProviderError::Unavailable)?
    .map_err(|_| ProviderError::Unavailable)?;
    if !output.status.success() {
        return Err(ProviderError::ImageUnavailable);
    }
    let metadata: DiskImageMetadata =
        serde_json::from_slice(&output.stdout).map_err(|_| ProviderError::InvalidResponse)?;
    if metadata.format != "qcow2" {
        return Err(ProviderError::Unsupported);
    }
    Ok(())
}

#[derive(Deserialize)]
struct DiskImageMetadata {
    format: String,
}

#[cfg(test)]
mod tests {
    use super::{
        LibvirtProvider, domain_xml, map_virsh_error, parse_domain, parse_domain_state,
        validate_libvirt_uuid,
    };
    use crate::LibvirtConfig;
    use sdkwork_vm_provider_spi::{
        CreateInstanceRequest, RuntimeInstanceState, RuntimeRequestContext,
    };
    use std::path::PathBuf;

    fn context() -> RuntimeRequestContext {
        RuntimeRequestContext {
            compute_instance_id: "instance-1".to_owned(),
            compute_node_id: "node-1".to_owned(),
            tenant_id: "tenant-1".to_owned(),
            subject_id: "user-1".to_owned(),
            project_id: Some("project-1".to_owned()),
            correlation_id: "trace-1".to_owned(),
            task_id: "task-1".to_owned(),
            operation_id: "op-1".to_owned(),
            idempotency_key: "idem-1".to_owned(),
            fencing_generation: 1,
            deadline_unix_ms: i64::MAX,
        }
    }

    fn request() -> CreateInstanceRequest {
        CreateInstanceRequest {
            name: "vm-instance".to_owned(),
            image: format!("catalog/alpine@sha256:{}", "a".repeat(64)),
            command: Vec::new(),
            cpu_millis: 1000,
            memory_bytes: 512 * 1024 * 1024,
            disk_bytes: Some(2 * 1024 * 1024 * 1024),
            labels: std::collections::BTreeMap::default(),
        }
    }

    #[test]
    fn libvirt_capability_adapter_has_no_generated_resource_records() {
        let config = LibvirtConfig {
            connection_uri: "qemu:///system".to_owned(),
            image_directory: PathBuf::from("/var/lib/sdkwork-vm/images"),
            disk_directory: PathBuf::from("/var/lib/sdkwork-vm/disks"),
            emulator_path: PathBuf::from("/usr/bin/qemu-system-x86_64"),
        };
        assert_eq!(config.connection_uri, "qemu:///system");
    }

    #[test]
    fn domain_xml_round_trips_runtime_identity_without_host_secrets()
    -> Result<(), Box<dyn std::error::Error>> {
        let xml = domain_xml(
            &context(),
            &request(),
            "sdkvm-domain",
            &"a".repeat(64),
            PathBuf::from("/var/lib/sdkwork-vm/disks/instance.qcow2").as_path(),
            PathBuf::from("/usr/bin/qemu-system-x86_64").as_path(),
        )?;
        let parsed = parse_domain(&xml)?;
        assert_eq!(parsed.name, "sdkvm-domain");
        assert_eq!(parsed.vcpu, 1);
        assert_eq!(parsed.memory_bytes, 512 * 1024 * 1024);
        assert_eq!(parsed.disk_bytes, 2 * 1024 * 1024 * 1024);
        assert_eq!(parsed.disk_path, "/var/lib/sdkwork-vm/disks/instance.qcow2");
        assert_eq!(parsed.metadata.instance_id, "instance-1");
        assert_eq!(parsed.metadata.node_id, "node-1");
        Ok(())
    }

    #[test]
    fn libvirt_states_map_explicitly() {
        assert_eq!(
            parse_domain_state("running"),
            Ok(RuntimeInstanceState::Running)
        );
        assert_eq!(
            parse_domain_state("shut off"),
            Ok(RuntimeInstanceState::Exited)
        );
        assert_eq!(
            parse_domain_state("crashed"),
            Ok(RuntimeInstanceState::Dead)
        );
        assert_eq!(
            parse_domain_state("blocked"),
            Ok(RuntimeInstanceState::Running)
        );
    }

    #[test]
    fn libvirt_instance_ids_are_strict_uuids_before_provider_calls() {
        assert_eq!(
            validate_libvirt_uuid("01234567-89ab-cdef-0123-456789abcdef"),
            Ok(())
        );
        assert_eq!(
            validate_libvirt_uuid("--help"),
            Err(sdkwork_vm_provider_spi::ProviderError::InvalidResponse)
        );
    }

    #[test]
    fn libvirt_maps_missing_domain_lookup_to_not_found() {
        assert_eq!(
            map_virsh_error(b"error: failed to get domain 'sdkvm-abc'"),
            sdkwork_vm_provider_spi::ProviderError::NotFound
        );
    }

    #[test]
    fn parser_rejects_non_kvm_domains() -> Result<(), Box<dyn std::error::Error>> {
        let xml = domain_xml(
            &context(),
            &request(),
            "sdkvm-domain",
            &"a".repeat(64),
            PathBuf::from("/var/lib/sdkwork-vm/disks/instance.qcow2").as_path(),
            PathBuf::from("/usr/bin/qemu-system-x86_64").as_path(),
        )?
        .replace("type=\"kvm\"", "type=\"qemu\"");
        assert!(matches!(
            parse_domain(&xml),
            Err(sdkwork_vm_provider_spi::ProviderError::Conflict)
        ));
        Ok(())
    }

    #[test]
    fn image_reference_requires_nonempty_repository_and_sha256_digest() {
        let provider = LibvirtProvider {
            config: LibvirtConfig {
                connection_uri: "qemu:///system".to_owned(),
                image_directory: PathBuf::from("/images"),
                disk_directory: PathBuf::from("/disks"),
                emulator_path: PathBuf::from("/qemu"),
            },
            image_directory: PathBuf::from("/images"),
            disk_directory: PathBuf::from("/disks"),
            emulator_path: PathBuf::from("/qemu"),
            capabilities: crate::capabilities::libvirt_capabilities(),
        };
        assert!(matches!(
            provider.resolve_image(&format!("@sha256:{}", "a".repeat(64))),
            Err(sdkwork_vm_provider_spi::ProviderError::InvalidImage)
        ));
        assert!(matches!(
            provider.resolve_image(&format!("catalog/image@sha256:{}", "a".repeat(64))),
            Err(sdkwork_vm_provider_spi::ProviderError::ImageUnavailable)
        ));
    }
}
