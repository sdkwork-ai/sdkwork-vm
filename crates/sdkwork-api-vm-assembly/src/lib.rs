//! Host-neutral SDKWORK VM API assembly.

mod bootstrap;
mod generated;

pub use bootstrap::{
    ApiAssembly, ApiAssemblyContext, ProductionRuntimeConfig, RuntimeProviderConfig,
    assemble_api_router, web_module,
};

/// Number of routes published by the generated assembly inventory.
#[must_use]
pub fn assembly_route_count() -> usize {
    generated::ROUTE_CRATE_COUNT
}

#[cfg(test)]
mod tests {
    use super::assembly_route_count;

    #[test]
    fn assembly_publishes_runtime_routes() {
        assert_eq!(assembly_route_count(), 1);
    }
}
