//! Constrained libvirt/QEMU-KVM adapter for SDKWORK Compute runtime operations.

mod capabilities;
mod provider;

pub use provider::{LibvirtConfig, LibvirtProvider};
