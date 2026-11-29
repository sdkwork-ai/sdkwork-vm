use std::{env, net::SocketAddr, str::FromStr};

const BIND_ENV: &str = "SDKWORK_VM_SERVICE_BIND";
const ENVIRONMENT_ENV: &str = "SDKWORK_ENVIRONMENT";
const DEPLOYMENT_PROFILE_ENV: &str = "SDKWORK_DEPLOYMENT_PROFILE";
const DATABASE_URL_ENV: &str = "SDKWORK_VM_WORKLOAD_DATABASE_URL";
const DATABASE_POOL_SIZE_ENV: &str = "SDKWORK_VM_DATABASE_MAX_CONNECTIONS";
const ID_NODE_ENV: &str = "SDKWORK_VM_ID_NODE_ID";
const TRUSTED_INGRESS_ENV: &str = "SDKWORK_VM_SERVICE_TRUSTED_TLS_INGRESS";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Environment {
    Development,
    Test,
    Staging,
    Demo,
    Production,
}

pub(super) struct GatewayConfig {
    pub(super) bind: SocketAddr,
    pub(super) database_url: String,
    pub(super) database_max_connections: u32,
    pub(super) id_node_id: u16,
}

impl GatewayConfig {
    pub(super) fn from_env() -> Result<Self, &'static str> {
        let environment = parse_environment(env_value(ENVIRONMENT_ENV)?.as_deref())?;
        let deployment_profile = env_value(DEPLOYMENT_PROFILE_ENV)?;
        parse_deployment_profile(deployment_profile.as_deref())?;

        let trusted_ingress = parse_bool(env_value(TRUSTED_INGRESS_ENV)?.as_deref())?;
        let bind = parse_bind(env_value(BIND_ENV)?.as_deref(), trusted_ingress)?;
        let database_url = env_value(DATABASE_URL_ENV)?
            .filter(|value| !value.trim().is_empty())
            .ok_or("SDKWORK_VM_WORKLOAD_DATABASE_URL is required")?;
        let database_max_connections =
            parse_pool_size(env_value(DATABASE_POOL_SIZE_ENV)?.as_deref())?;
        let id_node_id = parse_id_node(
            env_value(ID_NODE_ENV)?.as_deref(),
            environment == Environment::Production,
        )?;
        Ok(Self {
            bind,
            database_url,
            database_max_connections,
            id_node_id,
        })
    }
}

fn env_value(name: &'static str) -> Result<Option<String>, &'static str> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => Err("runtime configuration contains invalid text"),
    }
}

fn parse_environment(value: Option<&str>) -> Result<Environment, &'static str> {
    match value
        .unwrap_or("development")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "development" | "dev" => Ok(Environment::Development),
        "test" => Ok(Environment::Test),
        "staging" => Ok(Environment::Staging),
        "demo" => Ok(Environment::Demo),
        "production" | "prod" => Ok(Environment::Production),
        _ => Err("SDKWORK_ENVIRONMENT is invalid"),
    }
}

fn parse_deployment_profile(value: Option<&str>) -> Result<(), &'static str> {
    if value.is_some_and(|profile| {
        !profile.eq_ignore_ascii_case("standalone") && !profile.eq_ignore_ascii_case("cloud")
    }) {
        return Err("SDKWORK_DEPLOYMENT_PROFILE must be standalone or cloud");
    }
    Ok(())
}

fn parse_bool(value: Option<&str>) -> Result<bool, &'static str> {
    match value.map(str::trim) {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        _ => Err("SDKWORK_VM_SERVICE_TRUSTED_TLS_INGRESS must be true or false"),
    }
}

fn parse_bind(value: Option<&str>, trusted_ingress: bool) -> Result<SocketAddr, &'static str> {
    let bind = value.unwrap_or("127.0.0.1:4810").trim();
    let address = SocketAddr::from_str(bind).map_err(|_| "SDKWORK_VM_SERVICE_BIND is invalid")?;
    if address.port() == 0 {
        return Err("SDKWORK_VM_SERVICE_BIND port must be between 1 and 65535");
    }
    if !address.ip().is_loopback() && !trusted_ingress {
        return Err("non-loopback bind requires a trusted TLS ingress declaration");
    }
    Ok(address)
}

fn parse_pool_size(value: Option<&str>) -> Result<u32, &'static str> {
    let max_connections = value
        .map(str::trim)
        .map(str::parse::<u32>)
        .transpose()
        .map_err(|_| "SDKWORK_VM_DATABASE_MAX_CONNECTIONS is invalid")?
        .unwrap_or(10);
    if !(1..=64).contains(&max_connections) {
        return Err("SDKWORK_VM_DATABASE_MAX_CONNECTIONS must be between 1 and 64");
    }
    Ok(max_connections)
}

fn parse_id_node(value: Option<&str>, production: bool) -> Result<u16, &'static str> {
    let raw = match value.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => value,
        None if production => return Err("SDKWORK_VM_ID_NODE_ID is required in production"),
        None => "1",
    };
    let node_id = raw
        .parse::<u16>()
        .map_err(|_| "SDKWORK_VM_ID_NODE_ID is invalid")?;
    Ok(node_id)
}

#[cfg(test)]
mod tests {
    use super::{parse_bind, parse_deployment_profile, parse_id_node};

    #[test]
    fn deployment_profile_accepts_only_declared_application_profiles() {
        assert_eq!(parse_deployment_profile(None), Ok(()));
        assert_eq!(parse_deployment_profile(Some("standalone")), Ok(()));
        assert_eq!(parse_deployment_profile(Some("cloud")), Ok(()));
        assert!(parse_deployment_profile(Some("serverless")).is_err());
    }

    #[test]
    fn listener_defaults_to_loopback_and_requires_trusted_ingress_for_public_bind() {
        assert_eq!(
            parse_bind(None, false).map(|value| value.to_string()),
            Ok("127.0.0.1:4810".to_owned())
        );
        assert!(parse_bind(Some("0.0.0.0:4810"), false).is_err());
        assert_eq!(
            parse_bind(Some("0.0.0.0:4810"), true).map(|value| value.port()),
            Ok(4810)
        );
        assert!(parse_bind(Some("127.0.0.1:0"), false).is_err());
    }

    #[test]
    fn production_requires_a_valid_snowflake_node_id() {
        assert!(parse_id_node(None, true).is_err());
        assert!(parse_id_node(Some("65536"), false).is_err());
        assert_eq!(parse_id_node(None, false), Ok(1));
        assert_eq!(parse_id_node(Some("17"), true), Ok(17));
    }
}
