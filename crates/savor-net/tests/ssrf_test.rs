#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::clone_on_copy
)]
#![deny(unsafe_code)]

use savor_domain::errors::ErrorCategory;
use savor_net::{
    HttpRequest, HttpResponse, MockHttpClient, RequestDirector, RequestPolicy, SsrfPolicy,
};

#[test]
fn test_ssrf_policy_validates_scheme_and_ports() {
    let policy = SsrfPolicy::default();

    assert!(policy.validate_url("http://example.com/stream").is_ok());
    assert!(policy
        .validate_url("https://example.com:8443/stream")
        .is_ok());

    // Esquemas proibidos
    let file_err = policy.validate_url("file:///etc/passwd").unwrap_err();
    assert_eq!(file_err.code.as_str(), "SSRF_BLOCKED");

    let ftp_err = policy.validate_url("ftp://example.com/file").unwrap_err();
    assert_eq!(ftp_err.code.as_str(), "SSRF_BLOCKED");

    // Porta proibida
    let port_err = policy
        .validate_url("http://example.com:22/ssh")
        .unwrap_err();
    assert_eq!(port_err.code.as_str(), "SSRF_BLOCKED");
}

#[test]
fn test_ssrf_policy_blocks_private_and_loopback_ips() {
    let policy = SsrfPolicy::default();

    let loopback = policy.validate_url("http://127.0.0.1/admin").unwrap_err();
    assert_eq!(loopback.code.as_str(), "SSRF_BLOCKED");

    let private_10 = policy.validate_url("http://10.0.0.1/internal").unwrap_err();
    assert_eq!(private_10.code.as_str(), "SSRF_BLOCKED");

    let private_192 = policy
        .validate_url("http://192.168.1.1/router")
        .unwrap_err();
    assert_eq!(private_192.code.as_str(), "SSRF_BLOCKED");

    let metadata = policy
        .validate_url("http://169.254.169.254/latest/meta-data/")
        .unwrap_err();
    assert_eq!(metadata.code.as_str(), "SSRF_BLOCKED");

    let ipv6_loopback = policy.validate_url("http://[::1]/secret").unwrap_err();
    assert_eq!(ipv6_loopback.code.as_str(), "SSRF_BLOCKED");

    let localhost = policy
        .validate_url("http://localhost:8080/api")
        .unwrap_err();
    assert_eq!(localhost.code.as_str(), "SSRF_BLOCKED");
}

#[test]
fn test_ssrf_policy_custom_allowed_and_blocked_hosts() {
    let policy = SsrfPolicy::default()
        .with_blocked_host("forbidden.com")
        .with_allowed_host("127.0.0.1");

    let blocked_err = policy
        .validate_url("http://forbidden.com/resource")
        .unwrap_err();
    assert_eq!(blocked_err.code.as_str(), "SSRF_BLOCKED");

    // Explicitamente permitido se sobrepõe à regra padrão
    assert!(policy.validate_url("http://127.0.0.1/allowed").is_ok());
}

#[tokio::test]
async fn test_request_director_blocks_ssrf_requests() {
    let client = MockHttpClient::new();
    let director = RequestDirector::new(client, RequestPolicy::default());

    let req = HttpRequest::get("http://127.0.0.1/admin");
    let err = director.execute(req).await.unwrap_err();
    assert_eq!(err.category, ErrorCategory::Network);
    assert_eq!(err.code.as_str(), "SSRF_BLOCKED");
}

#[tokio::test]
async fn test_request_director_blocks_ssrf_redirect() {
    let client = MockHttpClient::new();
    let resp = HttpResponse::new(302, "https://example.com/login", vec![])
        .with_header("Location", "http://169.254.169.254/latest/meta-data/");

    client.push_response(resp);

    let director = RequestDirector::new(client, RequestPolicy::default());

    let req = HttpRequest::get("https://example.com/login");
    let err = director.execute(req).await.unwrap_err();
    assert_eq!(err.category, ErrorCategory::Network);
    assert_eq!(err.code.as_str(), "SSRF_BLOCKED");
}
