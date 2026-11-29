# Operator Guide

Deployment, monitoring, and incident response entrypoints.

## Current support profile

- Docker lifecycle operations and pre-provisioned immutable OCI workload mode
  are implemented behind the VM Provider contract.
- QEMU/libvirt lifecycle operations are implemented and require supported Linux
  KVM/libvirt evidence. A real define/inspect/delete lifecycle test passed with
  a digest-pinned qcow2 image. Guest boot and access are not yet released.
- PostgreSQL workload evidence has passed real concurrency and fencing tests.
  Production HA, restore drills, and workload retention remain release gates.
- The PC/H5 console is a static integration preview. Production IAM login,
  generated App SDKs, and Deployments-driven release are not enabled.
- AWS EC2, Alibaba Cloud ECS, Windows Guest, and additional hypervisors remain
  planned and are not commercially supported.

Before enabling a profile, verify the matching Provider capability matrix,
runtime version, OS/architecture, credentials, health alerts, backup/restore
runbook, and real-provider test evidence.
