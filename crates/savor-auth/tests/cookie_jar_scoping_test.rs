#![allow(clippy::unwrap_used, clippy::expect_used)]

use savor_auth::{AuthProvider, CookieJar, NetscapeCookie, NetscapeCookieAuth};
use savor_net::http_client::HttpRequest;
use savor_testkit::MockHttpServer;

fn make_cookie(
    domain: &str,
    include_subdomains: bool,
    path: &str,
    secure: bool,
    expires: i64,
    name: &str,
    value: &str,
) -> NetscapeCookie {
    NetscapeCookie {
        domain: domain.to_string(),
        include_subdomains,
        path: path.to_string(),
        secure,
        expires,
        name: name.to_string(),
        value: value.to_string(),
        http_only: false,
    }
}

#[test]
fn test_domain_scoping_rules() {
    let mut jar = CookieJar::new();

    // 1. Subdominio permitido (include_subdomains = true)
    jar.add_cookie(make_cookie(
        ".example.com",
        true,
        "/",
        false,
        0,
        "sub_ok",
        "1",
    ));

    // 2. Dominio exato apenas (include_subdomains = false)
    jar.add_cookie(make_cookie(
        "exact.com",
        false,
        "/",
        false,
        0,
        "exact_only",
        "2",
    ));

    let ref_time = 1700000000;

    // Matching em subdomínio
    let sub_matches = jar.matches_url("http://api.sub.example.com/v1", Some(ref_time));
    assert_eq!(sub_matches.len(), 1);
    assert_eq!(sub_matches[0].name, "sub_ok");

    // Matching em domínio raiz quando .example.com
    let root_matches = jar.matches_url("http://example.com/", Some(ref_time));
    assert_eq!(root_matches.len(), 1);
    assert_eq!(root_matches[0].name, "sub_ok");

    // Recusa em subdomínio quando include_subdomains = false
    let sub_exact_matches = jar.matches_url("http://sub.exact.com/", Some(ref_time));
    assert!(sub_exact_matches.is_empty());

    // Sucesso em exato quando include_subdomains = false
    let exact_matches = jar.matches_url("http://exact.com/", Some(ref_time));
    assert_eq!(exact_matches.len(), 1);
    assert_eq!(exact_matches[0].name, "exact_only");

    // Outro domínio totalmente diferente não coincide
    let other_matches = jar.matches_url("http://other.org/", Some(ref_time));
    assert!(other_matches.is_empty());
}

#[test]
fn test_path_scoping_rules() {
    let mut jar = CookieJar::new();

    jar.add_cookie(make_cookie(
        "example.com",
        false,
        "/video",
        false,
        0,
        "c_video",
        "val1",
    ));
    jar.add_cookie(make_cookie(
        "example.com",
        false,
        "/video/",
        false,
        0,
        "c_video_slash",
        "val2",
    ));
    jar.add_cookie(make_cookie(
        "example.com",
        false,
        "/",
        false,
        0,
        "c_root",
        "val3",
    ));

    let ref_time = 1700000000;

    // URL /video/stream deve casar /video, /video/ e /
    let stream_matches = jar.matches_url("http://example.com/video/stream", Some(ref_time));
    assert_eq!(stream_matches.len(), 3);

    // URL /video deve casar /video e / (mas NÃO /video/)
    let video_matches = jar.matches_url("http://example.com/video", Some(ref_time));
    let names: Vec<&str> = video_matches.iter().map(|c| c.name.as_str()).collect();
    assert!(names.contains(&"c_video"));
    assert!(names.contains(&"c_root"));
    assert!(!names.contains(&"c_video_slash"));

    // URL /videogame não deve casar /video nem /video/
    let game_matches = jar.matches_url("http://example.com/videogame", Some(ref_time));
    let game_names: Vec<&str> = game_matches.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(game_names, vec!["c_root"]);
}

#[test]
fn test_secure_flag_scoping_rules() {
    let mut jar = CookieJar::new();

    jar.add_cookie(make_cookie(
        "example.com",
        false,
        "/",
        true,
        0,
        "sec_cookie",
        "secret",
    ));
    jar.add_cookie(make_cookie(
        "example.com",
        false,
        "/",
        false,
        0,
        "plain_cookie",
        "public",
    ));

    let ref_time = 1700000000;

    // HTTP simples não envia cookie seguro
    let http_matches = jar.matches_url("http://example.com/", Some(ref_time));
    assert_eq!(http_matches.len(), 1);
    assert_eq!(http_matches[0].name, "plain_cookie");

    // HTTPS envia ambos os cookies
    let https_matches = jar.matches_url("https://example.com/", Some(ref_time));
    assert_eq!(https_matches.len(), 2);
}

#[test]
fn test_expiry_scoping_rules() {
    let mut jar = CookieJar::new();

    let ref_time = 1700000000;

    jar.add_cookie(make_cookie(
        "example.com",
        false,
        "/",
        false,
        1600000000,
        "expired",
        "old",
    ));
    jar.add_cookie(make_cookie(
        "example.com",
        false,
        "/",
        false,
        1800000000,
        "future",
        "new",
    ));
    jar.add_cookie(make_cookie(
        "example.com",
        false,
        "/",
        false,
        0,
        "session",
        "active",
    ));

    let matches = jar.matches_url("http://example.com/", Some(ref_time));
    let names: Vec<&str> = matches.iter().map(|c| c.name.as_str()).collect();

    assert_eq!(matches.len(), 2);
    assert!(names.contains(&"future"));
    assert!(names.contains(&"session"));
    assert!(!names.contains(&"expired"));
}

#[test]
fn test_netscape_auth_apply_and_mock_server_scoping() {
    let server = MockHttpServer::start().unwrap();

    let content = "# Netscape Cookie File\n127.0.0.1\tFALSE\t/\tFALSE\t2000000000\tvalid_server_cookie\ttoken123\n127.0.0.1\tFALSE\t/secret\tFALSE\t2000000000\tsecret_path_cookie\tsecret456\n127.0.0.1\tFALSE\t/\tTRUE\t2000000000\tsecure_server_cookie\thttps_only\n127.0.0.1\tFALSE\t/\tFALSE\t1000000000\texpired_server_cookie\told_token\notherhost.com\tFALSE\t/\tFALSE\t2000000000\tother_cookie\twrong_domain\n";

    let auth = NetscapeCookieAuth::from_content(content, Some(1700000000)).unwrap();

    assert_eq!(auth.name(), "netscape");
    assert!(!auth.is_anonymous());
    assert_eq!(auth.cookie_count(), 4); // 3 válidos para 127.0.0.1 + 1 para otherhost (1 expirado descartado no parser)

    // Teste 1: Requisição HTTP para raiz do mock server
    let mut req_root = HttpRequest::get(server.url());
    auth.apply_auth(&mut req_root).unwrap();

    let header_val = req_root
        .headers
        .get("Cookie")
        .expect("Header Cookie deve estar presente");
    assert!(header_val.contains("valid_server_cookie=token123"));
    assert!(!header_val.contains("secret_path_cookie"));
    assert!(!header_val.contains("secure_server_cookie"));
    assert!(!header_val.contains("other_cookie"));

    // Teste 2: Requisição HTTP para /secret do mock server
    let mut req_secret = HttpRequest::get(format!("{}/secret", server.url()));
    auth.apply_auth(&mut req_secret).unwrap();

    let secret_header = req_secret
        .headers
        .get("Cookie")
        .expect("Header Cookie deve estar presente");
    assert!(secret_header.contains("valid_server_cookie=token123"));
    assert!(secret_header.contains("secret_path_cookie=secret456"));
    assert!(!secret_header.contains("secure_server_cookie"));

    // Teste 3: URL com outro domínio não recebe cookies
    let mut req_other = HttpRequest::get("http://not-configured.com/");
    auth.apply_auth(&mut req_other).unwrap();
    assert!(req_other.headers.get("Cookie").is_none());
}
