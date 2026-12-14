#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use savor_domain::redaction::{
    redact_cookie_header, redact_headers, redact_sensitive_info, redact_sensitive_text, redact_url,
    REDACTED_PLACEHOLDER,
};

#[test]
fn test_query_secrets_redaction() {
    let url_str = "https://example.com/stream?token=secret123&access_token=xyz&api_key=456&sig=abc789&user=john";
    let redacted = redact_url(url_str);

    assert!(!redacted.contains("secret123"));
    assert!(!redacted.contains("xyz"));
    assert!(!redacted.contains("456"));
    assert!(!redacted.contains("abc789"));
    assert!(redacted.contains("user=john"));
    assert!(redacted.contains(REDACTED_PLACEHOLDER));
}

#[test]
fn test_proxy_auth_redaction() {
    let proxy_url = "http://proxy_user:proxy_secret_pass@10.0.0.1:8080/proxy";
    let redacted = redact_url(proxy_url);

    assert!(!redacted.contains("proxy_secret_pass"));
    assert!(redacted.contains(REDACTED_PLACEHOLDER));
}

#[test]
fn test_cookie_redaction() {
    let raw_cookies =
        "sess_id=secret_sess_123; user_pref=dark_mode; authtoken=bearer_abc_xyz; id=999";
    let redacted = redact_cookie_header(raw_cookies);

    assert!(!redacted.contains("secret_sess_123"));
    assert!(!redacted.contains("bearer_abc_xyz"));
    assert!(redacted.contains("sess_id=[REDIGIDO]"));
    assert!(redacted.contains("user_pref=dark_mode"));
    assert!(redacted.contains("authtoken=[REDIGIDO]"));
    assert!(redacted.contains("id=999"));
}

#[test]
fn test_headers_redaction() {
    let headers = vec![
        ("Host", "example.com"),
        ("Authorization", "Bearer my_secret_bearer_token_123"),
        ("Proxy-Authorization", "Basic secret_proxy_credentials"),
        ("Cookie", "session=secret_session_token_xyz"),
        ("X-Api-Key", "secret_key_777"),
    ];

    let redacted = redact_headers(&headers);

    assert_eq!(redacted[0], ("Host".to_string(), "example.com".to_string()));
    assert_eq!(
        redacted[1],
        ("Authorization".to_string(), "Bearer [REDIGIDO]".to_string())
    );
    assert_eq!(
        redacted[2],
        (
            "Proxy-Authorization".to_string(),
            "Basic [REDIGIDO]".to_string()
        )
    );
    assert_eq!(
        redacted[3],
        ("Cookie".to_string(), "session=[REDIGIDO]".to_string())
    );
    assert_eq!(
        redacted[4],
        ("X-Api-Key".to_string(), "[REDIGIDO]".to_string())
    );
}

#[test]
fn test_text_redaction_general() {
    let text = "Configuração com proxy = http://usr:pass123@proxy:3128, secret_token: abc12345 e cookie=session_987";
    let redacted = redact_sensitive_text(text);

    assert!(!redacted.contains("pass123"));
    assert!(!redacted.contains("abc12345"));
    assert!(!redacted.contains("session_987"));
    assert!(redacted.contains(REDACTED_PLACEHOLDER));
}

#[test]
fn test_alias_redact_sensitive_info() {
    let info = "password = super_secret_123";
    let redacted = redact_sensitive_info(info);

    assert!(!redacted.contains("super_secret_123"));
    assert!(redacted.contains("[REDIGIDO]"));
}
