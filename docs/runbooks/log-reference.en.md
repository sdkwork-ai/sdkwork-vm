# Log Reference

## Local Console Preview

```bash
pnpm run dev:standalone
```

The Node static preview server writes its startup message to the current terminal. A healthy start prints `SDKWORK VM console preview listening on http://127.0.0.1:4173`. Static file requests do not have a separate access log.

## Request Errors

- `401`: check whether the Bearer token is missing or expired.
- `403`: verify that tenant, subject, and project scope match the Compute authorization context.
- `409`: inspect the idempotency key, resource capacity, and current task state.
- `503`: check the authentication authority and upstream service availability.

The server Problem Detail `traceId` should correlate calls across services. The current service-host library still uses a static trace id and needs request-scoped correlation middleware before production. Never include access tokens, private keys, or artifact delegation credentials in tickets.

The production VM service is not composed as a process, so there is no systemd or production container log stream yet.
