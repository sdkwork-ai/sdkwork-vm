# Product PRD Directory

This directory owns the product Canon for the repository.

## Fixed Entry

- [PRD.md](PRD.md) — required entry document. Keep summary, status, and links here.
- [PRD-commercial-platform-and-provider-readiness.md](PRD-commercial-platform-and-provider-readiness.md) — Deployments/Compute/VM data ownership, multi-target application semantics, staged AWS EC2 and Alibaba Cloud ECS capabilities, and commercial release evidence.

## Splitting Rules

- Split large PRD content into sibling shards named `PRD-<kebab-topic>.md`.
- Every shard `MUST` be linked from `PRD.md`.
- Do not create competing product roots such as `docs/product/PRD.md`; that path is retired and redirect-only.

See `DOCUMENTATION_SPEC.md` section 2.2.
