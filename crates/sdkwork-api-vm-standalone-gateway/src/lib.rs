#![forbid(unsafe_code)]
//! Standalone HTTP gateway for the SDKWORK VM API assembly.
//!
//! The gateway owns framework composition and listener lifecycle.  Provider,
//! Compute, and workload construction remains behind the VM API assembly.

mod bootstrap;
mod config;

use axum::Router;
use sdkwork_api_vm_assembly::ApiAssemblyContext;
use sdkwork_iam_web_adapter::{
    build_web_framework_builder, iam_web_request_context_resolver_from_env_for_audiences,
};
use sdkwork_web_bootstrap::{ApiModuleRegistry, infra_public_path_prefixes};

/// Builds the complete VM API contribution and composes it with one Web
/// Framework pipeline.  The caller supplies only the VM-owned router and
/// context inputs, while the assembly retains route inventory and `OpenAPI`
/// authority.
///
/// # Errors
///
/// Returns the assembly validation error when the VM API contribution is
/// invalid.
pub async fn build_router(context: ApiAssemblyContext) -> Result<Router, String> {
    let assembly = sdkwork_api_vm_assembly::assemble_api_router(context).await?;
    let resolver = iam_web_request_context_resolver_from_env_for_audiences(&["sdkwork-vm"]).await?;
    let framework = build_web_framework_builder(
        resolver,
        assembly.route_manifest.clone(),
        infra_public_path_prefixes(),
    );
    let mut registry = ApiModuleRegistry::new();
    registry.add_module(assembly);
    Ok(registry
        .try_compose("SDKWORK VM API")?
        .into_hosted(framework)
        .router)
}

pub use bootstrap::{install_crypto_provider, run_from_env};
