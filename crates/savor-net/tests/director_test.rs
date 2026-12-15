#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::clone_on_copy
)]
#![deny(unsafe_code)]

use std::time::Duration;

use savor_domain::errors::ErrorCategory;
use savor_net::{
    HttpHeaders, HttpMethod, HttpRequest, HttpResponse, MockHttpClient, RequestDirector,
    RequestPolicy,
};

#[tokio::test]
async fn test_director_executes_request_with_default_policy() {
    let mock_client = MockHttpClient::new();
    let response = HttpResponse::new(200, "https://example.com/api", b"ok".to_vec())
        .with_header("Content-Type", "text/plain");
    mock_client.push_response(response);

    let director = RequestDirector::new(mock_client.clone(), RequestPolicy::default());
    let req = HttpRequest::get("https://example.com/api");

    let result = director.execute(req).await;
    assert!(result.is_ok());

    let resp = result.expect("deve retornar resposta válida");
    assert_eq!(resp.status_code, 200);
    assert_eq!(resp.body, b"ok");
    assert_eq!(resp.headers.get("content-type"), Some("text/plain"));

    let recorded = mock_client.recorded_requests();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].url, "https://example.com/api");
    assert_eq!(recorded[0].method, HttpMethod::Get);
    assert_eq!(
        recorded[0].headers.get("user-agent"),
        Some(concat!("SavorEngine/", env!("CARGO_PKG_VERSION")))
    );
    assert_eq!(recorded[0].timeout, Some(Duration::from_secs(30)));
}

#[tokio::test]
async fn test_director_preserves_custom_user_agent_and_timeout() {
    let mock_client = MockHttpClient::new();
    mock_client.set_default_response(HttpResponse::new(200, "https://example.com", vec![]));

    let director = RequestDirector::new(mock_client.clone(), RequestPolicy::default());
    let req = HttpRequest::get("https://example.com")
        .with_header("User-Agent", "CustomApp/1.0")
        .with_timeout(Duration::from_secs(5));

    let result = director.execute(req).await;
    assert!(result.is_ok());

    let recorded = mock_client.recorded_requests();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].headers.get("user-agent"), Some("CustomApp/1.0"));
    assert_eq!(recorded[0].timeout, Some(Duration::from_secs(5)));
}

#[tokio::test]
async fn test_director_rejects_empty_url() {
    let mock_client = MockHttpClient::new();
    let director = RequestDirector::new(mock_client, RequestPolicy::default());

    let req = HttpRequest::get("   ");
    let result = director.execute(req).await;

    let err = result.expect_err("esperava erro ao enviar URL vazia");
    assert_eq!(err.category, ErrorCategory::Input);
    assert_eq!(err.code.as_str(), "INVALID_REQUEST_URL");
    assert!(err.user_message.contains("não pode ser vazia"));
}

#[tokio::test]
async fn test_director_rejects_oversized_body() {
    let mock_client = MockHttpClient::new();
    let policy = RequestPolicy {
        max_request_body_bytes: Some(10),
        ..RequestPolicy::empty()
    };
    let director = RequestDirector::new(mock_client, policy);

    let large_body = vec![0u8; 100];
    let req = HttpRequest::post("https://example.com/upload", large_body);
    let result = director.execute(req).await;

    let err = result.expect_err("esperava erro devido ao tamanho do corpo");
    assert_eq!(err.category, ErrorCategory::Input);
    assert_eq!(err.code.as_str(), "REQUEST_BODY_TOO_LARGE");
    assert!(err.user_message.contains("excede o limite máximo"));
}

#[test]
fn test_http_headers_case_insensitivity() {
    let mut headers = HttpHeaders::new();
    headers.insert("Content-Type", "application/json");
    headers.insert("AUTHORIZATION", "Bearer token123");

    assert_eq!(headers.get("content-type"), Some("application/json"));
    assert_eq!(headers.get("Content-Type"), Some("application/json"));
    assert_eq!(headers.get("authorization"), Some("Bearer token123"));
    assert!(headers.contains_key("Authorization"));
}
