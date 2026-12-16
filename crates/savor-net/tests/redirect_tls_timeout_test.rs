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
    HttpMethod, HttpRequest, HttpResponse, MockHttpClient, RedirectPolicy, RequestDirector,
    RequestPolicy, TimeoutPolicy, TlsPolicy, TlsVersion,
};

#[test]
fn test_invalid_redirect_hides_location() {
    let err = savor_net::resolve_redirect_url(
        "https://origem.invalid/",
        "https://destino.invalid:porta/trecho.ts?ref=oculta",
    )
    .unwrap_err();
    assert_eq!(err.code.as_str(), "INVALID_REDIRECT_LOCATION");
    assert_eq!(err.category, ErrorCategory::Network);
    assert!(err
        .user_message
        .contains(savor_domain::REDACTED_PLACEHOLDER));
    assert!(err
        .user_message
        .ends_with(&url::ParseError::InvalidPort.to_string()));
    for part in ["origem.invalid", "destino.invalid", "trecho.ts", "oculta"] {
        assert!(!err.user_message.contains(part));
    }
}

#[tokio::test]
async fn test_redirect_following_successful() {
    let mock_client = MockHttpClient::new();

    // Resposta 1: 302 para /target
    let resp1 = HttpResponse::new(302, "https://example.com/source", vec![])
        .with_header("Location", "https://example.com/target");
    // Resposta 2: 200 OK
    let resp2 = HttpResponse::new(200, "https://example.com/target", b"sucesso".to_vec());

    mock_client.push_response(resp1);
    mock_client.push_response(resp2);

    let director = RequestDirector::new(mock_client.clone(), RequestPolicy::default());
    let req = HttpRequest::get("https://example.com/source");

    let result = director.execute(req).await;
    assert!(result.is_ok());

    let final_resp = result.expect("deve seguir redirecionamento");
    assert_eq!(final_resp.status_code, 200);
    assert_eq!(final_resp.body, b"sucesso");

    let recorded = mock_client.recorded_requests();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].url, "https://example.com/source");
    assert_eq!(recorded[1].url, "https://example.com/target");
}

#[tokio::test]
async fn test_redirect_max_limit_exceeded() {
    let mock_client = MockHttpClient::new();

    for i in 0..5 {
        let resp = HttpResponse::new(302, format!("https://example.com/step{i}"), vec![])
            .with_header("Location", format!("https://example.com/step{}", i + 1));
        mock_client.push_response(resp);
    }

    let policy = RequestPolicy::default()
        .with_redirect_policy(RedirectPolicy::default().with_max_redirects(2));
    let director = RequestDirector::new(mock_client, policy);

    let req = HttpRequest::get("https://example.com/step0");
    let result = director.execute(req).await;

    let err = result.expect_err("deve falhar por exceder limite de redirecionamentos");
    assert_eq!(err.category, ErrorCategory::Network);
    assert_eq!(err.code.as_str(), "MAX_REDIRECTS_EXCEEDED");
}

#[tokio::test]
async fn test_redirect_loop_detected() {
    let mock_client = MockHttpClient::new();

    let resp1 = HttpResponse::new(302, "https://example.com/pageA", vec![])
        .with_header("Location", "https://example.com/pageB");
    let resp2 = HttpResponse::new(302, "https://example.com/pageB", vec![])
        .with_header("Location", "https://example.com/pageA");

    mock_client.push_response(resp1);
    mock_client.push_response(resp2);

    let director = RequestDirector::new(mock_client, RequestPolicy::default());
    let req = HttpRequest::get("https://example.com/pageA");
    let result = director.execute(req).await;

    let err = result.expect_err("deve detectar laço de redirecionamento");
    assert_eq!(err.category, ErrorCategory::Network);
    assert_eq!(err.code.as_str(), "REDIRECT_LOOP");
    assert!(err
        .user_message
        .contains("Detectado laço de redirecionamento"));
}

#[tokio::test]
async fn test_redirect_cross_domain_strips_sensitive_headers() {
    let mock_client = MockHttpClient::new();

    let resp1 = HttpResponse::new(302, "https://auth.example.com/login", vec![])
        .with_header("Location", "https://cdn.external-domain.com/resource");
    let resp2 = HttpResponse::new(
        200,
        "https://cdn.external-domain.com/resource",
        b"ok".to_vec(),
    );

    mock_client.push_response(resp1);
    mock_client.push_response(resp2);

    let director = RequestDirector::new(mock_client.clone(), RequestPolicy::default());
    let req = HttpRequest::get("https://auth.example.com/login")
        .with_header("Authorization", "Bearer secret_token_123")
        .with_header("Cookie", "session=abc")
        .with_header("Custom-Header", "preserve-me");

    let result = director.execute(req).await;
    assert!(result.is_ok());

    let recorded = mock_client.recorded_requests();
    assert_eq!(recorded.len(), 2);
    // Primeira requisição possui todos os headers
    assert_eq!(
        recorded[0].headers.get("authorization"),
        Some("Bearer secret_token_123")
    );
    assert_eq!(recorded[0].headers.get("cookie"), Some("session=abc"));

    // Segunda requisição (cross-domain) teve Authorization e Cookie removidos
    assert_eq!(recorded[1].headers.get("authorization"), None);
    assert_eq!(recorded[1].headers.get("cookie"), None);
    // Header customizado mantido
    assert_eq!(
        recorded[1].headers.get("custom-header"),
        Some("preserve-me")
    );
}

#[tokio::test]
async fn test_redirect_same_domain_preserves_sensitive_headers() {
    let mock_client = MockHttpClient::new();

    let resp1 = HttpResponse::new(302, "https://example.com/login", vec![])
        .with_header("Location", "https://example.com/dashboard");
    let resp2 = HttpResponse::new(200, "https://example.com/dashboard", b"ok".to_vec());

    mock_client.push_response(resp1);
    mock_client.push_response(resp2);

    let director = RequestDirector::new(mock_client.clone(), RequestPolicy::default());
    let req = HttpRequest::get("https://example.com/login")
        .with_header("Authorization", "Bearer secret_token_123");

    let result = director.execute(req).await;
    assert!(result.is_ok());

    let recorded = mock_client.recorded_requests();
    assert_eq!(recorded.len(), 2);
    assert_eq!(
        recorded[1].headers.get("authorization"),
        Some("Bearer secret_token_123")
    );
}

#[tokio::test]
async fn test_redirect_301_302_303_converts_post_to_get() {
    let mock_client = MockHttpClient::new();

    let resp1 = HttpResponse::new(302, "https://example.com/submit", vec![])
        .with_header("Location", "https://example.com/success");
    let resp2 = HttpResponse::new(200, "https://example.com/success", b"ok".to_vec());

    mock_client.push_response(resp1);
    mock_client.push_response(resp2);

    let director = RequestDirector::new(mock_client.clone(), RequestPolicy::default());
    let req = HttpRequest::post("https://example.com/submit", b"data".to_vec());

    let result = director.execute(req).await;
    assert!(result.is_ok());

    let recorded = mock_client.recorded_requests();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].method, HttpMethod::Post);
    assert_eq!(recorded[0].body, Some(b"data".to_vec()));

    // Redirecionamento de 302 converte para GET e descarta o corpo
    assert_eq!(recorded[1].method, HttpMethod::Get);
    assert_eq!(recorded[1].body, None);
}

#[tokio::test]
async fn test_redirect_307_308_preserves_post_method_and_body() {
    let mock_client = MockHttpClient::new();

    let resp1 = HttpResponse::new(307, "https://example.com/v1/submit", vec![])
        .with_header("Location", "https://example.com/v2/submit");
    let resp2 = HttpResponse::new(200, "https://example.com/v2/submit", b"ok".to_vec());

    mock_client.push_response(resp1);
    mock_client.push_response(resp2);

    let director = RequestDirector::new(mock_client.clone(), RequestPolicy::default());
    let req = HttpRequest::post("https://example.com/v1/submit", b"payload".to_vec());

    let result = director.execute(req).await;
    assert!(result.is_ok());

    let recorded = mock_client.recorded_requests();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[1].method, HttpMethod::Post);
    assert_eq!(recorded[1].body, Some(b"payload".to_vec()));
}

#[tokio::test]
async fn test_missing_redirect_location_returns_error() {
    let mock_client = MockHttpClient::new();

    let resp1 = HttpResponse::new(302, "https://example.com/no-location", vec![]);
    mock_client.push_response(resp1);

    let director = RequestDirector::new(mock_client, RequestPolicy::default());
    let req = HttpRequest::get("https://example.com/no-location");

    let result = director.execute(req).await;
    let err = result.expect_err("deve falhar por ausência do cabeçalho Location");
    assert_eq!(err.category, ErrorCategory::Network);
    assert_eq!(err.code.as_str(), "MISSING_REDIRECT_LOCATION");
}

#[test]
fn test_tls_policy_configuration() {
    let default_policy = TlsPolicy::default();
    assert!(default_policy.verify_certificates);
    assert_eq!(default_policy.min_tls_version, TlsVersion::Tls12);
    assert!(default_policy.custom_ca_certs.is_empty());

    let insecure = TlsPolicy::insecure()
        .with_min_tls_version(TlsVersion::Tls13)
        .with_ca_cert(vec![1, 2, 3, 4]);

    assert!(!insecure.verify_certificates);
    assert_eq!(insecure.min_tls_version, TlsVersion::Tls13);
    assert_eq!(insecure.custom_ca_certs.len(), 1);
    assert_eq!(insecure.custom_ca_certs[0], vec![1, 2, 3, 4]);
}

#[test]
fn test_timeout_policy_configuration() {
    let default_timeout = TimeoutPolicy::default();
    assert_eq!(
        default_timeout.connect_timeout,
        Some(Duration::from_secs(10))
    );
    assert_eq!(default_timeout.read_timeout, Some(Duration::from_secs(30)));
    assert_eq!(default_timeout.total_timeout, Some(Duration::from_secs(60)));

    let custom = TimeoutPolicy::empty()
        .with_connect_timeout(Duration::from_secs(5))
        .with_read_timeout(Duration::from_secs(15));

    assert_eq!(custom.connect_timeout, Some(Duration::from_secs(5)));
    assert_eq!(custom.read_timeout, Some(Duration::from_secs(15)));
    assert_eq!(custom.total_timeout, None);
}
