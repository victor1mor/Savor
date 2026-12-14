#![allow(clippy::unwrap_used, clippy::expect_used)]

use savor_auth::NetscapeCookieParser;

#[test]
fn test_parse_valid_netscape_cookies() {
    let content = r#"# Netscape HTTP Cookie File
# http://curl.haxx.se/rfc/cookie_spec.html
# This is a comment line

.example.com	TRUE	/	FALSE	2000000000	session_id	xyz123val=456
example.org	FALSE	/video	TRUE	0	auth_token	secret_token_value
"#;

    let parser = NetscapeCookieParser::new();
    let result = parser.parse(content, Some(1700000000)).unwrap();

    assert_eq!(result.cookies.len(), 2);
    assert_eq!(result.summary.parsed_count, 2);
    assert_eq!(result.summary.expired_count, 0);
    assert_eq!(result.summary.comment_count, 4);

    let cookie1 = &result.cookies[0];
    assert_eq!(cookie1.domain, ".example.com");
    assert!(cookie1.include_subdomains);
    assert_eq!(cookie1.path, "/");
    assert!(!cookie1.secure);
    assert_eq!(cookie1.expires, 2000000000);
    assert_eq!(cookie1.name, "session_id");
    assert_eq!(cookie1.value, "xyz123val=456");
    assert!(!cookie1.http_only);

    let cookie2 = &result.cookies[1];
    assert_eq!(cookie2.domain, "example.org");
    assert!(!cookie2.include_subdomains);
    assert_eq!(cookie2.path, "/video");
    assert!(cookie2.secure);
    assert_eq!(cookie2.expires, 0);
    assert_eq!(cookie2.name, "auth_token");
    assert_eq!(cookie2.value, "secret_token_value");
    assert!(!cookie2.http_only);
}

#[test]
fn test_parse_httponly_cookies() {
    let content = "#HttpOnly_.example.com\tTRUE\t/\tTRUE\t2000000000\tsecure_cookie\tsecret_val\n";

    let parser = NetscapeCookieParser::new();
    let result = parser.parse(content, Some(1700000000)).unwrap();

    assert_eq!(result.cookies.len(), 1);
    let cookie = &result.cookies[0];
    assert_eq!(cookie.domain, ".example.com");
    assert!(cookie.http_only);
    assert_eq!(cookie.name, "secure_cookie");
    assert_eq!(cookie.value, "secret_val");
}

#[test]
fn test_parse_expired_cookies_ignored_and_summarized() {
    let content = r#"# Netscape Cookie File
.example.com	TRUE	/	FALSE	1600000000	expired_cookie	expired_value
.example.com	TRUE	/	FALSE	2000000000	valid_cookie	valid_value
"#;

    let parser = NetscapeCookieParser::new();
    let reference_time = 1700000000; // 1700000000 > 1600000000 (expirado)
    let result = parser.parse(content, Some(reference_time)).unwrap();

    assert_eq!(result.cookies.len(), 1);
    assert_eq!(result.summary.parsed_count, 1);
    assert_eq!(result.summary.expired_count, 1);
    assert_eq!(result.cookies[0].name, "valid_cookie");
    assert_eq!(result.cookies[0].value, "valid_value");
}

#[test]
fn test_parse_invalid_lines_reports_line_number() {
    let parser = NetscapeCookieParser::new();

    // 1. Número incorreto de colunas (linha 3)
    let invalid_cols =
        "# Comment\n# Another comment\n.example.com\tTRUE\t/\tFALSE\t2000000000\tname_only\n";
    let err1 = parser.parse(invalid_cols, Some(1700000000)).unwrap_err();
    assert!(err1.user_message.contains("Linha 3"));
    assert!(err1.user_message.contains("Esperados 7 campos"));

    // 2. include_subdomains inválido (linha 2)
    let invalid_subdomains =
        "# Comment\n.example.com\tINVALID_BOOL\t/\tFALSE\t2000000000\tname\tval\n";
    let err2 = parser
        .parse(invalid_subdomains, Some(1700000000))
        .unwrap_err();
    assert!(err2.user_message.contains("Linha 2"));
    assert!(err2.user_message.contains("include_subdomains"));

    // 3. secure inválido (linha 1)
    let invalid_secure = ".example.com\tTRUE\t/\tNOT_A_BOOL\t2000000000\tname\tval\n";
    let err3 = parser.parse(invalid_secure, Some(1700000000)).unwrap_err();
    assert!(err3.user_message.contains("Linha 1"));
    assert!(err3.user_message.contains("secure"));

    // 4. timestamp inválido (linha 1)
    let invalid_expires = ".example.com\tTRUE\t/\tFALSE\tnot_an_int\tname\tval\n";
    let err4 = parser.parse(invalid_expires, Some(1700000000)).unwrap_err();
    assert!(err4.user_message.contains("Linha 1"));
    assert!(err4.user_message.contains("expires"));

    // 5. nome de cookie vazio (linha 1)
    let invalid_name = ".example.com\tTRUE\t/\tFALSE\t2000000000\t\tval\n";
    let err5 = parser.parse(invalid_name, Some(1700000000)).unwrap_err();
    assert!(err5.user_message.contains("Linha 1"));
    assert!(err5.user_message.contains("name"));
}

#[test]
fn test_preserve_cookie_value_non_destructively() {
    let parser = NetscapeCookieParser::new();
    let content =
        ".example.com\tTRUE\t/\tFALSE\t0\tcomplex_cookie\t  header=val; option=\"123\"  \n";

    let result = parser.parse(content, Some(1700000000)).unwrap();
    assert_eq!(result.cookies.len(), 1);
    assert_eq!(result.cookies[0].value, "  header=val; option=\"123\"  ");
}
