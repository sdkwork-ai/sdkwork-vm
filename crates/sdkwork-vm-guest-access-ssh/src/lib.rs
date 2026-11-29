//! Linux SSH/SFTP access for a narrowly defined static guest workload profile.

mod archive;
mod executor;
mod target;
mod transport;

pub use executor::SshGuestWorkloadExecutor;
pub use target::{SshGuestTarget, SshGuestTargetError, SshGuestTargetResolver};
