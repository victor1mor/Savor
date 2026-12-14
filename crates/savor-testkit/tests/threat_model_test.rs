#![deny(unsafe_code)]

use savor_auth::netscape::NetscapeCookie;
use savor_domain::paths::{sanitize_filename, sanitize_path};
use savor_domain::redaction::redact_sensitive_text;
use savor_domain::urls::{CanonicalUrl, MediaUrl};
use savor_net::ssrf::SsrfPolicy;

#[test]
fn test_threat_model_hostile_url_schemes_rejected() {
    // Apenas esquemas HTTP e HTTPS são aceitos em CanonicalUrl e MediaUrl
    assert!(CanonicalUrl::parse("file:///etc/passwd").is_err());
    assert!(CanonicalUrl::parse("javascript:alert(1)").is_err());
    assert!(CanonicalUrl::parse("gopher://evil.com/1").is_err());
    assert!(CanonicalUrl::parse("data:text/html,evil").is_err());
    assert!(CanonicalUrl::parse("ftp://example.com/file").is_err());

    assert!(MediaUrl::parse("file:///C:/Windows/System32").is_err());
    assert!(MediaUrl::parse("ssh://git@github.com").is_err());
}

#[test]
fn test_threat_model_path_traversal_and_reserved_names_sanitization() {
    // Prevenção de Path Traversal clássico e caracteres inválidos em nomes de arquivo
    assert_eq!(
        sanitize_filename("../../../etc/shadow"),
        ".._.._.._etc_shadow"
    );
    assert_eq!(sanitize_filename(".."), "_");
    assert_eq!(sanitize_filename("."), "_");
    assert_eq!(
        sanitize_filename("video\0nullbyte.mp4"),
        "video_nullbyte.mp4"
    );
    assert_eq!(
        sanitize_filename("video/with\\slashes.mp4"),
        "video_with_slashes.mp4"
    );

    // Nomes reservados no Windows (MS-DOS device names)
    assert_eq!(sanitize_filename("CON.mp4"), "_CON.mp4");
    assert_eq!(sanitize_filename("prn.txt"), "_prn.txt");
    assert_eq!(sanitize_filename("AUX"), "_AUX");
    assert_eq!(sanitize_filename("NUL"), "_NUL");
    assert_eq!(sanitize_filename("com1.mkv"), "_com1.mkv");
    assert_eq!(sanitize_filename("lpt9.tar"), "_lpt9.tar");

    // Sanitização de caminhos hierárquicos e resolução de ..
    assert_eq!(sanitize_path("/home/user/../../etc/passwd"), "etc/passwd");
    assert_eq!(
        sanitize_path("C:\\Windows\\System32\\calc.exe"),
        "C_/Windows/System32/calc.exe"
    );
}

#[test]
fn test_threat_model_ssrf_mitigations() {
    let policy = SsrfPolicy::default();

    // Bloqueio de IP loopback, privados e metadados de nuvem
    assert!(policy.validate_url("http://127.0.0.1:8080/admin").is_err());
    assert!(policy.validate_url("http://localhost/metrics").is_err());
    assert!(policy
        .validate_url("http://169.254.169.254/latest/meta-data/")
        .is_err());
    assert!(policy.validate_url("http://10.0.0.1/internal").is_err());
    assert!(policy.validate_url("http://192.168.1.254/status").is_err());
    assert!(policy.validate_url("http://172.16.0.5/api").is_err());

    // Bloqueio de portas perigosas (banco de dados, ssh, mail, etc.)
    assert!(policy.validate_url("https://example.com:22/").is_err());
    assert!(policy.validate_url("https://example.com:3306/").is_err());
    assert!(policy.validate_url("https://example.com:6379/").is_err());

    // URLs públicas legítimas continuam permitidas
    assert!(policy.validate_url("https://example.com/video.mp4").is_ok());
    assert!(policy.validate_url("https://93.184.216.34/media").is_ok());
}

#[test]
fn test_threat_model_credential_redaction() {
    // Redaction em formatação Debug de cookies
    let cookie = NetscapeCookie {
        domain: ".example.com".to_string(),
        include_subdomains: true,
        path: "/".to_string(),
        secure: true,
        expires: 0,
        name: "session_token".to_string(),
        value: "super_secret_token_12345".to_string(),
        http_only: true,
    };

    let debug_repr = format!("{cookie:?}");
    assert!(
        !debug_repr.contains("super_secret_token_12345"),
        "O valor secreto do cookie não pode aparecer no Debug"
    );
    assert!(debug_repr.contains("[REDIGIDO]"));

    // Redaction em strings de texto e URLs com credenciais
    let text_with_secret = "Request with Bearer abc123def456 and token=xyz789";
    let redacted = redact_sensitive_text(text_with_secret);
    assert!(!redacted.contains("abc123def456"));
    assert!(!redacted.contains("xyz789"));
}
