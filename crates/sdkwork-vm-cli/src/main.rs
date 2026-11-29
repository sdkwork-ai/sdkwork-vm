//! Provider diagnostics command-line entrypoint for SDKWORK VM.

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
};

use sdkwork_vm_provider_docker::DockerProvider;
use sdkwork_vm_provider_libvirt::{LibvirtConfig, LibvirtProvider};
use sdkwork_vm_provider_spi::RuntimeProvider;

const HELP: &str = "SDKWORK VM provider diagnostics\n\n\
Usage:\n\
  sdkwork-vm provider list\n\
  sdkwork-vm provider capabilities docker\n\
  sdkwork-vm provider capabilities libvirt\n\
  sdkwork-vm provider health docker\n\
  sdkwork-vm provider health libvirt\n\
  sdkwork-vm --help\n";

#[tokio::main]
async fn main() -> ExitCode {
    let arguments = env::args().skip(1).collect::<Vec<_>>();

    match execute(&arguments).await {
        Ok(output) => write_stdout(&output),
        Err(error) => write_stderr(&error),
    }
}

async fn execute(arguments: &[String]) -> Result<String, String> {
    match arguments {
        [] => Ok(HELP.to_owned()),
        [command] if command == "--help" || command == "help" => Ok(HELP.to_owned()),
        [command, action] if command == "provider" && action == "list" => {
            Ok("docker\nlibvirt\n".to_owned())
        }
        [command, action, provider]
            if command == "provider" && action == "capabilities" && provider == "docker" =>
        {
            let provider = DockerProvider::connect_local().map_err(|error| error.to_string())?;
            serde_json::to_string_pretty(provider.capabilities())
                .map(|json| format!("{json}\n"))
                .map_err(|_| "failed to encode provider capabilities".to_owned())
        }
        [command, action, provider]
            if command == "provider" && action == "capabilities" && provider == "libvirt" =>
        {
            let provider = connect_libvirt().await?;
            serde_json::to_string_pretty(provider.capabilities())
                .map(|json| format!("{json}\n"))
                .map_err(|_| "failed to encode provider capabilities".to_owned())
        }
        [command, action, provider]
            if command == "provider" && action == "health" && provider == "docker" =>
        {
            let provider = DockerProvider::connect_local().map_err(|error| error.to_string())?;
            provider
                .health_check()
                .await
                .map_err(|error| error.to_string())?;
            Ok("docker: healthy\n".to_owned())
        }
        [command, action, provider]
            if command == "provider" && action == "health" && provider == "libvirt" =>
        {
            let _ = connect_libvirt().await?;
            Ok("libvirt: healthy\n".to_owned())
        }
        _ => Err(format!("unknown command\n\n{HELP}")),
    }
}

async fn connect_libvirt() -> Result<LibvirtProvider, String> {
    let image_directory = env::var("SDKWORK_VM_LIBVIRT_IMAGE_DIR")
        .map_err(|_| "SDKWORK_VM_LIBVIRT_IMAGE_DIR is required".to_owned())?;
    let disk_directory = env::var("SDKWORK_VM_LIBVIRT_DISK_DIR")
        .map_err(|_| "SDKWORK_VM_LIBVIRT_DISK_DIR is required".to_owned())?;
    let emulator_path = env::var("SDKWORK_VM_LIBVIRT_EMULATOR")
        .unwrap_or_else(|_| "/usr/bin/qemu-system-x86_64".to_owned());
    let connection_uri =
        env::var("SDKWORK_VM_LIBVIRT_CONNECTION").unwrap_or_else(|_| "qemu:///system".to_owned());
    LibvirtProvider::connect(LibvirtConfig {
        connection_uri,
        image_directory: image_directory.into(),
        disk_directory: disk_directory.into(),
        emulator_path: emulator_path.into(),
    })
    .await
    .map_err(|error| error.to_string())
}

fn write_stdout(message: &str) -> ExitCode {
    write_message(io::stdout(), message, ExitCode::SUCCESS)
}

fn write_stderr(message: &str) -> ExitCode {
    write_message(io::stderr(), message, ExitCode::FAILURE)
}

fn write_message(mut output: impl Write, message: &str, exit_code: ExitCode) -> ExitCode {
    if output.write_all(message.as_bytes()).is_err() {
        return ExitCode::FAILURE;
    }
    exit_code
}

#[cfg(test)]
mod tests {
    use super::{HELP, execute};

    #[tokio::test]
    async fn help_is_available_without_a_runtime() {
        assert_eq!(execute(&[]).await, Ok(HELP.to_owned()));
    }

    #[tokio::test]
    async fn provider_inventory_does_not_connect_to_docker() {
        assert_eq!(
            execute(&["provider".to_owned(), "list".to_owned()]).await,
            Ok("docker\nlibvirt\n".to_owned())
        );
    }

    #[tokio::test]
    async fn unknown_commands_fail_closed() {
        assert!(
            execute(&["instance".to_owned(), "create".to_owned()])
                .await
                .is_err()
        );
    }
}
