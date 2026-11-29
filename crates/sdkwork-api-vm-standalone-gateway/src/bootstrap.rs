use std::{env, net::SocketAddr, path::PathBuf};

use crate::config::GatewayConfig;
use axum::Router;
use sdkwork_api_vm_assembly::RuntimeProviderConfig;
use tokio::net::TcpListener;

const DOCKER_NODE_ENV: &str = "SDKWORK_VM_DOCKER_NODE_ID";
const LIBVIRT_NODE_ENV: &str = "SDKWORK_VM_LIBVIRT_NODE_ID";
const LIBVIRT_CONNECTION_ENV: &str = "SDKWORK_VM_LIBVIRT_CONNECTION_URI";
const LIBVIRT_IMAGE_DIR_ENV: &str = "SDKWORK_VM_LIBVIRT_IMAGE_DIR";
const LIBVIRT_DISK_DIR_ENV: &str = "SDKWORK_VM_LIBVIRT_DISK_DIR";
const LIBVIRT_EMULATOR_ENV: &str = "SDKWORK_VM_LIBVIRT_EMULATOR_PATH";

/// Installs the process TLS provider before constructing HTTP clients.
///
/// # Errors
///
/// Returns a sanitized startup reason if the cryptographic provider cannot be installed.
pub fn install_crypto_provider() -> Result<(), &'static str> {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .map_err(|_| "TLS cryptographic provider initialization failed")
}

/// Composes configured production dependencies and starts the standalone listener.
///
/// # Errors
///
/// Returns a static, sanitized reason on configuration, dependency, or listener failure.
pub async fn run_from_env() -> Result<(), &'static str> {
    install_crypto_provider()?;
    let config = GatewayConfig::from_env()?;
    let providers = provider_configurations()?;
    let context = sdkwork_api_vm_assembly::ApiAssemblyContext::from_production_runtime(
        sdkwork_api_vm_assembly::ProductionRuntimeConfig {
            workload_database_url: config.database_url,
            workload_database_max_connections: config.database_max_connections,
            id_node_id: config.id_node_id,
            providers,
        },
    )
    .await
    .map_err(|_| "VM production runtime composition failed")?;
    let router = crate::build_router(context)
        .await
        .map_err(|_| "SDKWORK VM API assembly configuration is invalid")?;
    serve(router, config.bind).await
}

fn env_value(name: &'static str) -> Result<Option<String>, &'static str> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => Err("runtime configuration contains invalid text"),
    }
}

fn provider_configurations() -> Result<Vec<RuntimeProviderConfig>, &'static str> {
    let mut providers = Vec::new();
    if let Some(node_id) = optional_node_id(DOCKER_NODE_ENV)? {
        providers.push(RuntimeProviderConfig::Docker { node_id });
    }
    if let Some(node_id) = optional_node_id(LIBVIRT_NODE_ENV)? {
        let image_directory = required_path(LIBVIRT_IMAGE_DIR_ENV)?;
        let disk_directory = required_path(LIBVIRT_DISK_DIR_ENV)?;
        let emulator_path = required_path(LIBVIRT_EMULATOR_ENV)?;
        let connection_uri = env_value(LIBVIRT_CONNECTION_ENV)?
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "qemu:///system".to_owned());
        providers.push(RuntimeProviderConfig::Libvirt {
            node_id,
            connection_uri,
            image_directory,
            disk_directory,
            emulator_path,
        });
    }
    if providers.is_empty() {
        return Err("at least one Compute node-bound provider must be configured");
    }
    Ok(providers)
}

fn optional_node_id(name: &'static str) -> Result<Option<String>, &'static str> {
    env_value(name)?
        .map(|value| {
            let node_id = value.trim();
            if node_id.is_empty()
                || node_id.len() > 256
                || node_id.bytes().any(|byte| byte.is_ascii_control())
            {
                return Err("configured provider node ID is invalid");
            }
            Ok(node_id.to_owned())
        })
        .transpose()
}

fn required_path(name: &'static str) -> Result<PathBuf, &'static str> {
    env_value(name)?
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
        .ok_or("configured libvirt path is required")
}

async fn serve(router: Router, bind: SocketAddr) -> Result<(), &'static str> {
    let listener = TcpListener::bind(bind)
        .await
        .map_err(|_| "SDKWORK VM listener could not bind")?;
    tracing::info!(%bind, "SDKWORK VM standalone gateway listening");
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|_| "SDKWORK VM listener stopped unexpectedly")
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}

#[cfg(test)]
mod tests {
    use super::install_crypto_provider;

    #[test]
    fn startup_installs_the_process_crypto_provider() {
        assert!(install_crypto_provider().is_ok());
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    }
}
