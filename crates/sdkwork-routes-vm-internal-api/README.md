# SDKWORK VM Internal API Routes

This crate owns executable VM internal routes, request-context authorization,
HTTP response mapping, and the route manifest. Authentication and credential
verification run in the SDKWORK Web Framework. Handlers consume
`RequirePrincipal` and `WebRequestContext` and do not parse credential headers.

Provider inventory and capability reads require `vm.provider.read` and allow a
framework-authorized user or machine principal. Runtime operations require
`vm.runtime.execute`, workload execution requires `vm.workload.execute`, and
workload recovery requires `vm.workload.recover`. Mutation routes accept
API-key, Service, or System principals. Compute independently authorizes each
persisted task and target before provider or Guest mutation.
