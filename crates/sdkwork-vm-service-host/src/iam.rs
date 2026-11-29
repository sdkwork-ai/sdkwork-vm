//! IAM session authentication through the generated `SDKWork` IAM App SDK.

use std::time::Duration;

use axum::http::{HeaderMap, header};
use sdkwork_iam_app_sdk::{SdkworkAppClient, SdkworkConfig};
use serde_json::Value;
use url::{Host, Url};

use crate::AuthenticatedCaller;

const IAM_SESSION_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CREDENTIAL_LENGTH: usize = 16 * 1024;
const MAX_IAM_RESPONSE_BYTES: usize = 256 * 1024;

/// Sanitized outcomes from validating an IAM session against the IAM authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum IamAuthenticationError {
    /// Either required credential is missing or IAM rejected the session.
    #[error("IAM session authentication was denied")]
    Unauthorized,
    /// IAM returned a successful response without a valid tenant/user context.
    #[error("IAM returned an invalid session context")]
    InvalidResponse,
    /// The IAM authority could not be reached or returned a server failure.
    #[error("IAM session authority is unavailable")]
    Unavailable,
    /// The configured IAM API origin is invalid.
    #[error("IAM API origin configuration is invalid")]
    InvalidConfiguration,
}

/// Validates caller tokens through IAM's signed current-session operation.
///
/// The API origin is the authority root, such as `https://api.sdkwork.com`.
/// The generated SDK owns the `/app/v3/api/auth/sessions/current` path and
/// response-envelope handling.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IamSessionAuthenticator {
    api_origin: String,
    timeout: Duration,
}

impl IamSessionAuthenticator {
    /// Creates an authenticator with the bounded default IAM timeout.
    ///
    /// # Errors
    ///
    /// Returns [`IamAuthenticationError::InvalidConfiguration`] unless the
    /// origin is HTTPS or loopback HTTP, without credentials, path, query, or
    /// fragment.
    pub fn new(api_origin: impl Into<String>) -> Result<Self, IamAuthenticationError> {
        Self::with_timeout(api_origin, IAM_SESSION_TIMEOUT)
    }

    /// Creates an authenticator with an explicit positive request timeout.
    ///
    /// # Errors
    ///
    /// Returns [`IamAuthenticationError::InvalidConfiguration`] when the
    /// origin or timeout is invalid.
    pub fn with_timeout(
        api_origin: impl Into<String>,
        timeout: Duration,
    ) -> Result<Self, IamAuthenticationError> {
        let api_origin = api_origin.into();
        let parsed =
            Url::parse(&api_origin).map_err(|_| IamAuthenticationError::InvalidConfiguration)?;
        let secure_transport = parsed.scheme() == "https";
        let loopback_http = parsed.scheme() == "http"
            && match parsed.host() {
                Some(Host::Domain("localhost")) => true,
                Some(Host::Ipv4(address)) => address.is_loopback(),
                Some(Host::Ipv6(address)) => address.is_loopback(),
                _ => false,
            };
        if !(secure_transport || loopback_http)
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.path() != "/"
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || timeout.is_zero()
        {
            return Err(IamAuthenticationError::InvalidConfiguration);
        }
        Ok(Self {
            api_origin,
            timeout,
        })
    }

    /// Resolves an authenticated caller from IAM's current-session response.
    ///
    /// Caller-supplied tenant, subject, project, and organization headers are
    /// ignored. IAM remains authoritative for tenant and subject identity.
    ///
    /// # Errors
    ///
    /// Returns `Unauthorized` for missing, duplicate, or rejected credentials,
    /// `InvalidResponse` for malformed IAM session data, `Unavailable` when
    /// the IAM authority cannot be reached, or `InvalidConfiguration` when
    /// the configured client cannot be constructed.
    pub async fn authenticate(
        &self,
        headers: &HeaderMap,
    ) -> Result<AuthenticatedCaller, IamAuthenticationError> {
        let (auth_token, access_token) = required_credentials(headers)?;
        let mut config = SdkworkConfig::new(self.api_origin.clone());
        config.timeout_ms = u64::try_from(self.timeout.as_millis())
            .map_err(|_| IamAuthenticationError::InvalidConfiguration)?
            .max(1);
        config.max_response_body_bytes = MAX_IAM_RESPONSE_BYTES;
        let client = SdkworkAppClient::new(config)
            .map_err(|_| IamAuthenticationError::InvalidConfiguration)?;
        client.set_auth_token(auth_token);
        client.set_access_token(access_token);

        let session = client
            .auth()
            .sessions_current_retrieve()
            .await
            .map_err(|error| classify_sdk_error(&error))?;
        let context = session
            .get("context")
            .and_then(Value::as_object)
            .ok_or(IamAuthenticationError::InvalidResponse)?;
        let tenant_id = context
            .get("tenantId")
            .and_then(Value::as_str)
            .filter(|value| valid_identity(value))
            .ok_or(IamAuthenticationError::InvalidResponse)?;
        let subject_id = context
            .get("userId")
            .and_then(Value::as_str)
            .filter(|value| valid_identity(value))
            .ok_or(IamAuthenticationError::InvalidResponse)?;

        Ok(AuthenticatedCaller {
            tenant_id: tenant_id.to_owned(),
            subject_id: subject_id.to_owned(),
            project_id: None,
        })
    }
}

fn required_credentials(headers: &HeaderMap) -> Result<(&str, &str), IamAuthenticationError> {
    let authorization = single_header(headers, header::AUTHORIZATION.as_str())?;
    let access_token = single_header(headers, "Access-Token")?;
    let auth_token = authorization
        .split_once(' ')
        .and_then(|(scheme, token)| scheme.eq_ignore_ascii_case("Bearer").then_some(token))
        .filter(|token| valid_credential(token))
        .ok_or(IamAuthenticationError::Unauthorized)?;
    if !valid_credential(access_token) {
        return Err(IamAuthenticationError::Unauthorized);
    }
    Ok((auth_token, access_token))
}

fn single_header<'a>(
    headers: &'a HeaderMap,
    name: &str,
) -> Result<&'a str, IamAuthenticationError> {
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .and_then(|value| value.to_str().ok())
        .ok_or(IamAuthenticationError::Unauthorized)?;
    if values.next().is_some() {
        return Err(IamAuthenticationError::Unauthorized);
    }
    Ok(value)
}

fn valid_credential(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_CREDENTIAL_LENGTH
        && value.trim() == value
        && !value
            .bytes()
            .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
}

fn valid_identity(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 128
        && !value.bytes().any(|byte| byte.is_ascii_control())
}

fn classify_sdk_error(error: &sdkwork_iam_app_sdk::SdkworkError) -> IamAuthenticationError {
    use sdkwork_iam_app_sdk::SdkworkError;

    match error {
        SdkworkError::HttpStatus {
            status: 401 | 403, ..
        }
        | SdkworkError::MissingAccessToken => IamAuthenticationError::Unauthorized,
        SdkworkError::ApiStatus { code, .. } if (40_000..50_000).contains(code) => {
            IamAuthenticationError::Unauthorized
        }
        SdkworkError::Serialization(_)
        | SdkworkError::ResponseBodyTooLarge { .. }
        | SdkworkError::InvalidHeaderName(_)
        | SdkworkError::InvalidHeaderValue(_) => IamAuthenticationError::InvalidResponse,
        SdkworkError::HttpStatus { .. }
        | SdkworkError::Http(_)
        | SdkworkError::ApiStatus { .. }
        | SdkworkError::InvalidHttpMethod(_) => IamAuthenticationError::Unavailable,
    }
}
