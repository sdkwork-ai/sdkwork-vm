//! Contract tests for IAM-backed VM caller authentication.
#![allow(clippy::expect_used)]

use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue};
use serde_json::json;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
    time::timeout,
};

pub use sdkwork_vm_service_host::{
    AuthenticatedCaller, CallerAuthenticator, HostError, IamSessionCallerAuthenticator,
};

#[path = "../src/iam.rs"]
mod iam;

use iam::{IamAuthenticationError, IamSessionAuthenticator};

async fn mock_iam(status: u16, body: String) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock IAM listener");
    let address = listener.local_addr().expect("mock IAM address");
    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("accept IAM request");
        let mut request = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            let read = stream.read(&mut buffer).await.expect("read IAM request");
            if read == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..read]);
            if request.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let request_text = String::from_utf8_lossy(&request).into_owned();
        let reason = if status == 200 { "OK" } else { "Error" };
        let response = format!(
            "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        stream
            .write_all(response.as_bytes())
            .await
            .expect("write IAM response");
        request_text
    });
    (format!("http://{address}"), task)
}

fn credentials() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        "authorization",
        HeaderValue::from_static("Bearer signed-auth-token"),
    );
    headers.insert(
        "access-token",
        HeaderValue::from_static("signed-access-token"),
    );
    headers
}

fn response_session(tenant_id: &str, user_id: &str) -> String {
    json!({
        "code": 0,
        "data": {
            "context": {"tenantId": tenant_id, "userId": user_id},
            "tenantId": "ignored-top-level-tenant",
            "userId": "ignored-top-level-user"
        },
        "traceId": "trace-iam-test"
    })
    .to_string()
}

#[tokio::test]
async fn current_session_maps_only_authoritative_tenant_and_user() {
    let (origin, server) = mock_iam(200, response_session("tenant-12", "user-34")).await;
    let authenticator = IamSessionAuthenticator::new(origin).expect("IAM config");
    let mut headers = credentials();
    headers.insert("x-tenant-id", HeaderValue::from_static("forged-tenant"));
    headers.insert("x-user-id", HeaderValue::from_static("forged-user"));
    headers.insert("x-project-id", HeaderValue::from_static("forged-project"));

    let caller = authenticator
        .authenticate(&headers)
        .await
        .expect("valid IAM session");
    let request = server.await.expect("IAM server completes");

    assert_eq!(
        caller,
        AuthenticatedCaller {
            tenant_id: "tenant-12".to_owned(),
            subject_id: "user-34".to_owned(),
            project_id: None,
        }
    );
    assert!(request.starts_with("GET /app/v3/api/auth/sessions/current HTTP/1.1"));
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: bearer signed-auth-token")
    );
    assert!(
        request
            .to_ascii_lowercase()
            .contains("access-token: signed-access-token")
    );
    assert!(!request.contains("forged-tenant"));
    assert!(!request.contains("forged-user"));
    assert!(!request.contains("forged-project"));
}

#[tokio::test]
async fn rejects_missing_dual_token_without_calling_iam() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock IAM listener");
    let origin = format!("http://{}", listener.local_addr().expect("local address"));
    let server =
        tokio::spawn(async move { timeout(Duration::from_millis(80), listener.accept()).await });
    let authenticator = IamSessionAuthenticator::new(origin).expect("IAM config");
    let mut headers = HeaderMap::new();
    headers.insert("x-tenant-id", HeaderValue::from_static("forged"));

    assert_eq!(
        authenticator.authenticate(&headers).await,
        Err(IamAuthenticationError::Unauthorized)
    );
    let mut duplicate_credentials = credentials();
    duplicate_credentials.append(
        "authorization",
        HeaderValue::from_static("Bearer alternate-auth-token"),
    );
    assert_eq!(
        authenticator.authenticate(&duplicate_credentials).await,
        Err(IamAuthenticationError::Unauthorized)
    );
    assert!(server.await.expect("server task").is_err());
}

#[tokio::test]
async fn rejects_revoked_session_and_sanitizes_authority_response() {
    let (origin, server) =
        mock_iam(401, "{\"detail\":\"revoked secret payload\"}".to_owned()).await;
    let authenticator = IamSessionAuthenticator::new(origin).expect("IAM config");

    assert_eq!(
        authenticator.authenticate(&credentials()).await,
        Err(IamAuthenticationError::Unauthorized)
    );
    let _request = server.await.expect("IAM server completes");
    assert_eq!(
        IamAuthenticationError::Unauthorized.to_string(),
        "IAM session authentication was denied"
    );
}

#[tokio::test]
async fn rejects_incomplete_or_malformed_successful_session() {
    for body in [
        "{\"code\":0,\"data\":{\"context\":{\"tenantId\":\"1\"}}}".to_owned(),
        "not-json".to_owned(),
    ] {
        let (origin, server) = mock_iam(200, body).await;
        let authenticator = IamSessionAuthenticator::new(origin).expect("IAM config");
        assert_eq!(
            authenticator.authenticate(&credentials()).await,
            Err(IamAuthenticationError::InvalidResponse)
        );
        let _request = server.await.expect("IAM server completes");
    }
}

#[tokio::test]
async fn classifies_iam_unavailability_without_exposing_upstream_body() {
    let (origin, server) = mock_iam(503, "provider secret detail".to_owned()).await;
    let authenticator = IamSessionAuthenticator::new(origin).expect("IAM config");

    assert_eq!(
        authenticator.authenticate(&credentials()).await,
        Err(IamAuthenticationError::Unavailable)
    );
    let _request = server.await.expect("IAM server completes");
    assert_eq!(
        IamAuthenticationError::Unavailable.to_string(),
        "IAM session authority is unavailable"
    );
}

#[tokio::test]
async fn caller_authenticator_maps_iam_outage_to_service_unavailable() {
    let (origin, server) = mock_iam(503, "provider secret detail".to_owned()).await;
    let authenticator = IamSessionCallerAuthenticator::new(origin).expect("IAM config");

    assert_eq!(
        authenticator.authenticate(&credentials()).await,
        Err(HostError::IamUnavailable)
    );
    let _request = server.await.expect("IAM server completes");
}

#[test]
fn rejects_non_origin_and_insecure_credential_url_configuration() {
    for origin in [
        "file:///tmp/iam",
        "http://example.test",
        "https://user:password@example.test",
        "https://example.test/path",
        "https://example.test?token=secret",
    ] {
        assert_eq!(
            IamSessionAuthenticator::new(origin),
            Err(IamAuthenticationError::InvalidConfiguration)
        );
    }
}
