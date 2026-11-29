# Troubleshooting

## Console Does Not Open

```bash
pnpm exec sdkwork-app topology:validate
pnpm run dev:standalone
```

Check that the terminal reports `SDKWORK VM console preview listening` and that port `4173` is available. Run `pnpm stop` to stop the current development session.

## Provider Or Compute Requests Fail

The console exposes configurable VM and Compute service URLs. Verify those URLs and the tenant scope, then check authentication, authorization, network reachability, and service health. `401` means credentials are missing or invalid, `403` means the caller scope does not match the request, and `503` means the authorization authority or upstream service is unavailable. The console does not bypass server-side authorization.

The VM service host is not yet published as a production process. Compute owns its data. Do not create replacement instance or task records in the VM database.

## Package Or Deployment Command Is Rejected

`bin/apps-package.sh server` and `bin/apps-deploy.sh server install` fail closed until a production service binary is published. The diagnostic CLI is not a service package.
