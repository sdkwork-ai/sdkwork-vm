//! Standalone gateway process entrypoint.
//!
//! A VM provider/workload host is deployment-specific and must be composed by
//! the runtime launcher before this gateway can serve requests.  Starting this
//! binary without that composition fails closed instead of exposing an empty
//! or unauthenticated API surface.

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    tracing::error!(
        "sdkwork-api-vm-standalone-gateway requires a composed VM service host; no listener was started"
    );
    ExitCode::FAILURE
}
