//! Standalone SDKWORK VM gateway process entrypoint.

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    match sdkwork_api_vm_standalone_gateway::run_from_env().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            tracing::error!(reason, "SDKWORK VM standalone gateway stopped");
            ExitCode::FAILURE
        }
    }
}
