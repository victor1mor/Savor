#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use savor_auth::{AnonymousAuth, AuthMode, AuthProvider};

use savor_net::http_client::{HttpRequest, HttpResponse};

#[test]
fn test_anonymous_auth_properties() {
    let auth = AnonymousAuth::new();
    assert_eq!(auth.name(), "anonymous");
    assert!(auth.is_anonymous());
    assert_eq!(auth.cookie_count(), 0);
    assert!(auth.cookies_for_url("https://example.com").is_empty());
}

#[test]
fn test_anonymous_auth_strips_existing_cookies() {
    let auth = AnonymousAuth::new();
    let mut req = HttpRequest::get("https://example.com/api")
        .with_header("Cookie", "session_id=secret123")
        .with_header("Cookie2", "version=2")
        .with_header("User-Agent", "TestAgent");

    assert!(req.headers.contains_key("Cookie"));
    assert!(req.headers.contains_key("Cookie2"));

    auth.apply_auth(&mut req).unwrap();

    assert!(!req.headers.contains_key("Cookie"));
    assert!(!req.headers.contains_key("Cookie2"));
    assert_eq!(req.headers.get("User-Agent"), Some("TestAgent"));
}

#[test]
fn test_anonymous_auth_ignores_set_cookie_response() {
    let auth = AnonymousAuth::new();
    let resp = HttpResponse::new(200, "https://example.com", vec![])
        .with_header("Set-Cookie", "auth_token=abc; Secure; HttpOnly");

    auth.process_response(&resp).unwrap();

    assert_eq!(auth.cookie_count(), 0);
    assert!(auth.cookies_for_url("https://example.com").is_empty());
}

#[test]
fn test_auth_mode_default_delegates_to_anonymous() {
    let mode = AuthMode::default();
    assert!(mode.is_anonymous());
    assert_eq!(mode.name(), "anonymous");
    assert_eq!(mode.cookie_count(), 0);
    assert!(mode.cookies_for_url("https://domain.org").is_empty());

    let mut req = HttpRequest::get("https://domain.org").with_header("Cookie", "bad_cookie=1");
    mode.apply_auth(&mut req).unwrap();
    assert!(!req.headers.contains_key("Cookie"));

    let resp = HttpResponse::new(200, "https://domain.org", vec![])
        .with_header("Set-Cookie", "bad_cookie=2");
    mode.process_response(&resp).unwrap();
    assert_eq!(mode.cookie_count(), 0);
}
