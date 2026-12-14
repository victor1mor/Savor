#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::clone_on_copy
)]
#![deny(unsafe_code)]

use savor_domain::errors::ErrorCategory;
use savor_net::{
    HttpRequest, HttpResponse, MockHttpClient, ProxyConfig, ProxyPolicy, ProxyScheme,
    RequestDirector, RequestPolicy,
};

#[test]
fn test_proxy_config_parse_valid_http_and_https() {
    let http_proxy = ProxyConfig::parse("http://proxy.internal.com:8080").unwrap();
    assert_eq!(http_proxy.scheme, ProxyScheme::Http);
    assert_eq!(http_proxy.host, "proxy.internal.com");
    assert_eq!(http_proxy.port, 8080);
    assert_eq!(http_proxy.username, None);
    assert_eq!(http_proxy.password, None);

    let https_proxy = ProxyConfig::parse("https://secure-proxy.com:8443").unwrap();
    assert_eq!(https_proxy.scheme, ProxyScheme::Https);
    assert_eq!(https_proxy.host, "secure-proxy.com");
    assert_eq!(https_proxy.port, 8443);

    // Portas padrão
    let default_http = ProxyConfig::parse("http://proxy.com").unwrap();
    assert_eq!(default_http.port, 80);

    let default_https = ProxyConfig::parse("https://proxy.com").unwrap();
    assert_eq!(default_https.port, 443);
}

#[test]
fn test_proxy_config_parse_with_credentials() {
    let proxy = ProxyConfig::parse("http://admin_user:super_secret_pass@127.0.0.1:3128").unwrap();
    assert_eq!(proxy.username.as_deref(), Some("admin_user"));
    assert_eq!(proxy.password.as_deref(), Some("super_secret_pass"));
    assert_eq!(proxy.host, "127.0.0.1");
    assert_eq!(proxy.port, 3128);

    // Validação de geração do cabeçalho Proxy-Authorization
    let (h_name, h_val) = proxy.proxy_authorization_header().unwrap();
    assert_eq!(h_name, "Proxy-Authorization");
    assert!(h_val.starts_with("Basic "));
    // admin_user:super_secret_pass em base64
    assert!(h_val.contains("YWRtaW5fdXNlcjpzdXBlcl9zZWNyZXRfcGFzcw=="));
}

#[test]
fn test_proxy_config_redaction() {
    let proxy = ProxyConfig::parse("http://secret_user:top_secret@proxy.com:8080").unwrap();

    let redacted = proxy.redacted_url();
    assert!(!redacted.contains("top_secret"));
    assert!(redacted.contains("[REDIGIDO]"));

    let display_str = format!("{proxy}");
    assert!(!display_str.contains("top_secret"));
    assert!(display_str.contains("[REDIGIDO]"));

    let debug_str = format!("{proxy:?}");
    assert!(!debug_str.contains("top_secret"));
    assert!(debug_str.contains("[REDIGIDO]"));
}

#[test]
fn test_proxy_config_parse_invalid_schemes_and_empty() {
    let err_empty = ProxyConfig::parse("   ").unwrap_err();
    assert_eq!(err_empty.category, ErrorCategory::Input);
    assert_eq!(err_empty.code.as_str(), "INVALID_PROXY_URL");

    let err_scheme = ProxyConfig::parse("ftp://proxy.com:21").unwrap_err();
    assert_eq!(err_scheme.category, ErrorCategory::Input);
    assert_eq!(err_scheme.code.as_str(), "UNSUPPORTED_PROXY_SCHEME");
    assert!(err_scheme.user_message.contains("não é suportado"));
}

#[test]
fn test_proxy_policy_resolution_precedence() {
    let global_proxy = ProxyConfig::parse("http://global.proxy:8080").unwrap();
    let host_proxy = ProxyConfig::parse("http://host.proxy:8080").unwrap();
    let job_proxy = ProxyConfig::parse("http://job.proxy:8080").unwrap();

    let policy = ProxyPolicy::new()
        .with_global_proxy(global_proxy.clone())
        .with_host_proxy("special.domain.com", host_proxy.clone());

    // 1. Job proxy substitui host e global
    let res_job = policy.get_proxy_for_url("https://special.domain.com/video", Some(&job_proxy));
    assert_eq!(res_job, Some(job_proxy));

    // 2. Host proxy substitui global proxy para host correspondente
    let res_host = policy.get_proxy_for_url("https://special.domain.com/video", None);
    assert_eq!(res_host, Some(host_proxy));

    // 3. Global proxy é utilizado para hosts sem proxy específico
    let res_global = policy.get_proxy_for_url("https://other.domain.com/video", None);
    assert_eq!(res_global, Some(global_proxy));
}

#[tokio::test]
async fn test_director_injects_proxy_auth_header_and_resolves_proxy() {
    let mock_client = MockHttpClient::new();
    mock_client.set_default_response(HttpResponse::new(
        200,
        "https://example.com/api",
        b"ok".to_vec(),
    ));

    let proxy = ProxyConfig::parse("http://proxy_user:proxy_pass@proxy.example.com:8080").unwrap();
    let policy = RequestPolicy::default().with_global_proxy(proxy.clone());

    let director = RequestDirector::new(mock_client.clone(), policy);
    let req = HttpRequest::get("https://example.com/api");

    let result = director.execute(req).await;
    assert!(result.is_ok());

    let recorded = mock_client.recorded_requests();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].proxy, Some(proxy));

    let auth_header = recorded[0].headers.get("proxy-authorization");
    assert!(auth_header.is_some());
    assert!(auth_header.unwrap().starts_with("Basic "));
}

#[test]
fn test_socks5_proxy_support() {
    if cfg!(feature = "socks5") {
        let socks5_proxy = ProxyConfig::parse("socks5://user:pass@127.0.0.1:1080").unwrap();
        assert_eq!(socks5_proxy.scheme, ProxyScheme::Socks5);
        assert!(socks5_proxy.scheme.is_socks());
        assert!(!socks5_proxy.scheme.is_http());
        assert_eq!(socks5_proxy.host, "127.0.0.1");
        assert_eq!(socks5_proxy.port, 1080);
        // SOCKS5 não injeta cabeçalho Proxy-Authorization HTTP
        assert_eq!(socks5_proxy.proxy_authorization_header(), None);

        let socks5h_proxy = ProxyConfig::parse("socks5h://remote-dns.proxy.com").unwrap();
        assert_eq!(socks5h_proxy.scheme, ProxyScheme::Socks5h);
        assert!(socks5h_proxy.scheme.is_socks());
        assert_eq!(socks5h_proxy.port, 1080);
    } else {
        let err_socks5 = ProxyConfig::parse("socks5://127.0.0.1:1080").unwrap_err();
        assert_eq!(err_socks5.category, ErrorCategory::Input);
        assert_eq!(err_socks5.code.as_str(), "UNSUPPORTED_PROXY_SCHEME");
        assert!(err_socks5.user_message.contains("socks5"));
    }
}
