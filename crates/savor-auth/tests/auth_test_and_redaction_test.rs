#![allow(clippy::unwrap_used, clippy::expect_used)]

use async_trait::async_trait;
use savor_auth::{
    AnonymousAuth, AuthMode, AuthRedactionVerifier, AuthTester, CookieJar, NetscapeCookie,
    NetscapeCookieAuth, ProfileManager,
};
use savor_domain::errors::SavorResult;
use savor_net::http_client::{HttpClient, HttpRequest, HttpResponse};
use savor_testkit::TestTempDir;

#[derive(Debug, Clone)]
struct MockHttpClient {
    status_to_return: u16,
}

impl MockHttpClient {
    fn with_status(status: u16) -> Self {
        Self {
            status_to_return: status,
        }
    }
}

#[async_trait]
impl HttpClient for MockHttpClient {
    async fn send(&self, _request: HttpRequest) -> SavorResult<HttpResponse> {
        let mut response =
            HttpResponse::new(self.status_to_return, "https://example.com", b"OK".to_vec());
        response.body = b"OK".to_vec();
        Ok(response)
    }
}

#[tokio::test]
async fn test_auth_tester_success_with_cookies() {
    let cookie1 = NetscapeCookie {
        domain: ".example.com".to_string(),
        include_subdomains: true,
        path: "/".to_string(),
        secure: true,
        expires: 2000000000,
        name: "session_id".to_string(),
        value: "secret_session_val_9999".to_string(),
        http_only: true,
    };

    let cookie2 = NetscapeCookie {
        domain: "example.com".to_string(),
        include_subdomains: false,
        path: "/api".to_string(),
        secure: true,
        expires: 2000000000,
        name: "auth_token".to_string(),
        value: "secret_auth_token_8888".to_string(),
        http_only: false,
    };

    let jar = CookieJar::from_cookies(vec![cookie1, cookie2]);
    let auth = NetscapeCookieAuth::new(jar);

    let client = MockHttpClient::with_status(200);
    let tester = AuthTester::new();

    let result = tester
        .test_auth(
            &auth,
            "https://example.com/api/user",
            &client,
            Some("personal"),
        )
        .await
        .unwrap();

    assert_eq!(result.profile_name.as_deref(), Some("personal"));
    assert_eq!(result.status_code, 200);
    assert!(result.authenticated);
    assert_eq!(result.credentials_sent_count, 2);
    assert_eq!(
        result.credential_names,
        vec!["session_id".to_string(), "auth_token".to_string()]
    );
    assert!(!result.is_anonymous);

    // Validação de redação regressiva: nenhum valor de cookie deve constar em Debug ou Display
    let secrets = &["secret_session_val_9999", "secret_auth_token_8888"];
    let debug_str = format!("{result:?}");
    let display_str = format!("{result}");

    AuthRedactionVerifier::verify_no_secrets(&debug_str, secrets).unwrap();
    AuthRedactionVerifier::verify_no_secrets(&display_str, secrets).unwrap();
}

#[tokio::test]
async fn test_auth_tester_unauthorized_response() {
    let cookie = NetscapeCookie {
        domain: "example.com".to_string(),
        include_subdomains: false,
        path: "/".to_string(),
        secure: false,
        expires: 2000000000,
        name: "invalid_cookie".to_string(),
        value: "expired_or_invalid_secret_value".to_string(),
        http_only: false,
    };

    let jar = CookieJar::from_cookies(vec![cookie]);
    let auth = NetscapeCookieAuth::new(jar);
    let client = MockHttpClient::with_status(401);
    let tester = AuthTester::new();

    let result = tester
        .test_auth(&auth, "http://example.com/protected", &client, None)
        .await
        .unwrap();

    assert_eq!(result.status_code, 401);
    assert!(!result.authenticated);
    assert_eq!(result.credentials_sent_count, 1);
    assert_eq!(result.credential_names, vec!["invalid_cookie".to_string()]);

    let secrets = &["expired_or_invalid_secret_value"];
    AuthRedactionVerifier::verify_no_secrets(&format!("{result:?}"), secrets).unwrap();
    AuthRedactionVerifier::verify_no_secrets(&format!("{result}"), secrets).unwrap();
}

#[tokio::test]
async fn test_auth_tester_anonymous_mode() {
    let anonymous = AnonymousAuth::new();
    let auth_mode = AuthMode::Anonymous(anonymous);
    let client = MockHttpClient::with_status(200);
    let tester = AuthTester::new();

    let result = tester
        .test_auth_mode(&auth_mode, "https://example.com/public", &client, None)
        .await
        .unwrap();

    assert!(result.is_anonymous);
    assert!(result.authenticated);
    assert_eq!(result.status_code, 200);
    assert_eq!(result.credentials_sent_count, 0);
    assert!(result.credential_names.is_empty());
}

#[tokio::test]
async fn test_profile_manager_test_profile() {
    let temp_dir = TestTempDir::new().unwrap();

    // Cria arquivo de cookies de origem
    let source_cookies = r#"# Netscape Cookie File
.example.com	TRUE	/	TRUE	2000000000	profile_cookie_key	top_secret_cookie_value_777
"#;
    let source_path = temp_dir.path().join("source.cookies.txt");
    std::fs::write(&source_path, source_cookies).unwrap();

    let manager = ProfileManager::new(temp_dir.path().join("profiles"));
    let imported = manager.import_profile("work", &source_path).unwrap();
    assert_eq!(imported.name, "work");

    let client = MockHttpClient::with_status(200);
    let result = manager
        .test_profile("work", "https://example.com/dashboard", &client)
        .await
        .unwrap();

    assert_eq!(result.profile_name.as_deref(), Some("work"));
    assert!(result.authenticated);
    assert_eq!(result.credentials_sent_count, 1);
    assert_eq!(result.credential_names, vec!["profile_cookie_key"]);

    // Garante que o valor nunca aparece
    AuthRedactionVerifier::verify_no_secrets(
        &format!("{result:?}"),
        &["top_secret_cookie_value_777"],
    )
    .unwrap();
}

#[test]
fn test_netscape_cookie_debug_redaction_regressive() {
    let cookie = NetscapeCookie {
        domain: ".example.com".to_string(),
        include_subdomains: true,
        path: "/".to_string(),
        secure: true,
        expires: 2000000000,
        name: "my_secret_name".to_string(),
        value: "ultra_confidential_value_12345".to_string(),
        http_only: true,
    };

    let debug_output = format!("{cookie:?}");

    assert!(debug_output.contains("[REDIGIDO]"));
    assert!(!debug_output.contains("ultra_confidential_value_12345"));

    AuthRedactionVerifier::verify_no_secrets(&debug_output, &["ultra_confidential_value_12345"])
        .unwrap();
}

#[test]
fn test_cookie_jar_debug_redaction_regressive() {
    let cookie = NetscapeCookie {
        domain: ".example.com".to_string(),
        include_subdomains: true,
        path: "/".to_string(),
        secure: true,
        expires: 2000000000,
        name: "jar_secret_name".to_string(),
        value: "super_secret_jar_value_999".to_string(),
        http_only: true,
    };

    let jar = CookieJar::from_cookies(vec![cookie]);
    let debug_output = format!("{jar:?}");

    assert!(debug_output.contains("[REDIGIDO]"));
    assert!(!debug_output.contains("super_secret_jar_value_999"));

    AuthRedactionVerifier::verify_no_secrets(&debug_output, &["super_secret_jar_value_999"])
        .unwrap();
}

#[test]
fn test_redaction_verifier_detects_leaks() {
    let text_clean = "Resultado: HTTP 200, 1 cookie enviado: session_id";
    let secrets = &["my_secret_token_xyz"];

    assert!(AuthRedactionVerifier::verify_no_secrets(text_clean, secrets).is_ok());

    let text_leaking = "Resultado: HTTP 200, token=my_secret_token_xyz";
    let leak_result = AuthRedactionVerifier::verify_no_secrets(text_leaking, secrets);

    assert!(leak_result.is_err());
    let err = leak_result.unwrap_err();
    assert!(err.user_message.contains("Segredo ou valor confidencial"));
}
