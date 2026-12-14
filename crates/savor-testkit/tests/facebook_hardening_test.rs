#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de redação, isolamento de cookies, retry sem sessão e matriz completa de erros do Facebook (S0173).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use savor_auth::netscape::NetscapeCookieParser;
use savor_auth::CookieJar;
use savor_config::Config;
use savor_core::execution::load_cookie_store;
use savor_domain::errors::{ErrorCategory, ExtractError, SavorError};
use savor_domain::observability::sanitize_url_for_tracing;
use savor_domain::request::DownloadRequest;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse,
};
use savor_extractors::facebook::{COOKIES_EXPIRED_WARNING_KEY, FACEBOOK_PAGE_USER_AGENT};
use savor_extractors::FacebookExtractor;

fn get_workspace_root() -> PathBuf {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let mut current = PathBuf::from(manifest_dir);
    while !current.join("Cargo.toml").exists() || !current.join("crates").exists() {
        if let Some(parent) = current.parent() {
            current = parent.to_path_buf();
        } else {
            break;
        }
    }
    current
}

fn load_fixture(filename: &str) -> serde_json::Value {
    let fixture_path = get_workspace_root()
        .join("fixtures")
        .join("extractors")
        .join("facebook")
        .join(filename);
    assert!(
        fixture_path.exists(),
        "Fixture {filename} não encontrada em {fixture_path:?}"
    );
    let content = fs::read_to_string(&fixture_path).expect("Ler fixture");
    serde_json::from_str(&content).expect("Parse JSON da fixture")
}

fn envelope_to_html(json: &serde_json::Value) -> String {
    if let Some(html) = json.get("html").and_then(|v| v.as_str()) {
        return html.to_string();
    }
    let mut out = String::from("<!DOCTYPE html><html><head>");
    if let Some(og) = json.get("og_title").and_then(|v| v.as_str()) {
        out.push_str(&format!("<meta property=\"og:title\" content=\"{og}\" />"));
    }
    out.push_str("</head><body>");
    if let Some(blocks) = json.get("blocks").and_then(|v| v.as_array()) {
        for block in blocks {
            let body = serde_json::to_string(block).expect("Serializar bloco data-sjs");
            out.push_str(&format!(
                "<script type=\"application/json\" data-sjs>{body}</script>"
            ));
        }
    }
    out.push_str("</body></html>");
    out
}

struct ScopedJarStore {
    jar: CookieJar,
    now: i64,
}

impl ExtractorCookieStore for ScopedJarStore {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        let matched = self.jar.matches_url(url, Some(self.now));
        if matched.is_empty() {
            None
        } else {
            Some(
                matched
                    .iter()
                    .map(|c| format!("{}={}", c.name, c.value))
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        }
    }
}

struct RecordingMockHttp {
    responses: Mutex<Vec<Result<ExtractorHttpResponse, ExtractError>>>,
    requests: Arc<Mutex<Vec<ExtractorHttpRequest>>>,
}

impl RecordingMockHttp {
    fn new(responses: Vec<ExtractorHttpResponse>) -> Self {
        Self {
            responses: Mutex::new(responses.into_iter().map(Ok).collect()),
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn take_requests(&self) -> Vec<ExtractorHttpRequest> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for RecordingMockHttp {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(request.clone());
        let mut queue = self.responses.lock().unwrap();
        if queue.is_empty() {
            return Err(ExtractError::ExtractionFailed(format!(
                "Resposta não mockada para {}",
                sanitize_url_for_tracing(&request.url)
            )));
        }
        queue.remove(0)
    }
}

fn mock_http_resp(
    status_code: u16,
    final_url: &str,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        status_code,
        headers,
        body,
        final_url: final_url.to_string(),
    }
}

fn header_value<'a>(req: &'a ExtractorHttpRequest, name: &str) -> Option<&'a str> {
    req.headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

#[test]
fn test_facebook_cookie_scoping_and_netscape_isolation() {
    let netscape_content = r#"# Netscape HTTP Cookie File
.facebook.com	TRUE	/	TRUE	1893456000	c_user	100012345678901
.facebook.com	TRUE	/	TRUE	1893456000	xs	fb_secret_xs_session_token_123
.facebook.com	TRUE	/	TRUE	1893456000	fr	fb_encrypted_fr_token_456
.facebook.com	TRUE	/	TRUE	1893456000	datr	fb_datr_browser_guid_789
.facebook.com	TRUE	/	TRUE	1893456000	sb	fb_sb_token_abc
.fb.com	TRUE	/	TRUE	1893456000	c_user	100012345678901
.fb.com	TRUE	/	TRUE	1893456000	xs	fb_secret_xs_session_token_123
.otherdomain.com	TRUE	/	TRUE	1893456000	foreign_cookie	foreign_value
"#;

    let parser = NetscapeCookieParser::new();
    let parse_res = parser
        .parse(netscape_content, Some(1723700000))
        .expect("Parse Netscape cookies");
    assert_eq!(parse_res.cookies.len(), 8);

    let jar = CookieJar::from_cookies(parse_res.cookies);

    let fb_web_cookies = jar.matches_url(
        "https://www.facebook.com/cnn/videos/10155529876156509/",
        Some(1723700000),
    );
    assert_eq!(fb_web_cookies.len(), 5);

    let cdn_cookies = jar.matches_url(
        "https://video.xx.fbcdn.net/v/t42.17977-2/sample.mp4",
        Some(1723700000),
    );
    assert!(cdn_cookies.is_empty());

    let foreign_cookies = jar.matches_url("https://otherdomain.com/feed", Some(1723700000));
    assert_eq!(foreign_cookies.len(), 1);
    assert_eq!(foreign_cookies[0].name, "foreign_cookie");
}

#[test]
fn test_facebook_url_and_credential_redaction_for_observability() {
    let tracking_url = "https://www.facebook.com/cnn/videos/10155529876156509/?fbclid=SECRET_CLICK_ID_12345&mibextid=XYZ789&ref=sharing#t=12";
    let sanitized_tracking = sanitize_url_for_tracing(tracking_url);

    assert_eq!(
        sanitized_tracking,
        "https://www.facebook.com/cnn/videos/10155529876156509/"
    );
    assert!(!sanitized_tracking.contains("SECRET_CLICK_ID_12345"));

    let cdn_url =
        "https://video.xx.fbcdn.net/v/t42.17977-2/sample.mp4?oh=SECRET_OH_TOKEN&oe=66C7E123#seg0";
    let sanitized_cdn = sanitize_url_for_tracing(cdn_url);
    assert_eq!(
        sanitized_cdn,
        "https://video.xx.fbcdn.net/v/t42.17977-2/sample.mp4"
    );
    assert!(!sanitized_cdn.contains("SECRET_OH_TOKEN"));
}

#[test]
fn test_facebook_missing_and_malformed_cookies_file_returns_auth_without_secret_leak() {
    let missing_cfg = Config {
        network: savor_config::NetworkConfig {
            cookies_file: Some("caminho_inexistente_facebook_s0173.txt".to_string()),
            ..savor_config::NetworkConfig::default()
        },
        ..Config::default()
    };
    let err_missing = load_cookie_store(&missing_cfg).unwrap_err();
    assert_eq!(err_missing.category, ErrorCategory::Auth);
    assert_eq!(err_missing.code.as_str(), "COOKIES_FILE_UNREADABLE");

    let temp = tempfile::tempdir().unwrap();
    let bad_path = temp.path().join("malformed_fb_cookies.txt");
    let secret = "SECRET_FB_XS_LEAK_GUARD_S0173";
    fs::write(
        &bad_path,
        format!(".facebook.com\tTRUE\t/\tnot_a_bool\t{secret}\n"),
    )
    .unwrap();

    let bad_cfg = Config {
        network: savor_config::NetworkConfig {
            cookies_file: Some(bad_path.to_string_lossy().into_owned()),
            ..savor_config::NetworkConfig::default()
        },
        ..Config::default()
    };
    let err_bad = load_cookie_store(&bad_cfg).unwrap_err();
    assert_eq!(err_bad.category, ErrorCategory::Auth);
    assert_eq!(err_bad.code.as_str(), "COOKIES_FILE_INVALID");
    assert!(!err_bad.to_string().contains(secret));
}

#[tokio::test]
async fn test_facebook_cookies_scoped_to_page_never_in_cdn_formats_or_plan() {
    let fake_c_user = "999000111222333";
    let fake_xs = "fake_fb_xs_secret_s0173_999";
    let fake_datr = "fake_fb_datr_s0173_888";
    let fake_foreign = "foreign_cookie_secret_s0173";

    let netscape = format!(
        "# Netscape HTTP Cookie File\n\
         .facebook.com\tTRUE\t/\tTRUE\t1893456000\tc_user\t{fake_c_user}\n\
         .facebook.com\tTRUE\t/\tTRUE\t1893456000\txs\t{fake_xs}\n\
         .facebook.com\tTRUE\t/\tTRUE\t1893456000\tdatr\t{fake_datr}\n\
         .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_foreign}\n"
    );
    let parsed = NetscapeCookieParser::new()
        .parse(&netscape, Some(1723700000))
        .expect("Parse cookies Netscape");
    let store = ScopedJarStore {
        jar: CookieJar::from_cookies(parsed.cookies),
        now: 1723700000,
    };

    let page_url = "https://www.facebook.com/cnn/videos/10155529876156509/";
    let html = envelope_to_html(&load_fixture("video_dash_1080p.json"));
    let http = RecordingMockHttp::new(vec![mock_http_resp(
        200,
        page_url,
        BTreeMap::new(),
        html.into_bytes(),
    )]);

    let extractor = FacebookExtractor::try_new().unwrap();
    let canonical = CanonicalUrl::parse(page_url).unwrap();
    let resource = extractor
        .resolve(
            ExtractContext {
                http: &http,
                cookies: &store,
                user_agent: Some("Savor/1.0"),
                ..ExtractContext::default()
            },
            canonical.clone(),
        )
        .await
        .expect("Resolução com cookies escopados");

    let reqs = http.take_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(
        header_value(&reqs[0], "user-agent"),
        Some(FACEBOOK_PAGE_USER_AGENT)
    );
    let sent_cookie = header_value(&reqs[0], "cookie").expect("Cabeçalho Cookie esperado");
    assert!(sent_cookie.contains(fake_c_user));
    assert!(sent_cookie.contains(fake_xs));
    assert!(sent_cookie.contains(fake_datr));
    assert!(
        !sent_cookie.contains(fake_foreign),
        "Cookie de domínio estrangeiro não pode sair no pedido do Facebook"
    );

    // Formatos de mídia (fbcdn.net) jamais carregam cookies
    for fmt in &resource.formats {
        assert!(
            fmt.http_headers.is_none(),
            "MediaFormat.http_headers do Facebook deve permanecer vazio"
        );
    }

    let dl_req = DownloadRequest::builder()
        .url_str(canonical.as_str())
        .unwrap()
        .build()
        .unwrap();
    let plan = savor_core::prepare_plan_for_resource(&dl_req, &resource, &Config::default())
        .await
        .expect("Plano válido");
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();
    for secret in [fake_c_user, fake_xs, fake_datr, fake_foreign] {
        assert!(!plan_json.contains(secret));
        assert!(!redacted_json.contains(secret));
    }
}

#[tokio::test]
async fn test_facebook_expired_session_cookies_retry_once_without_cookies() {
    let fake_c_user = "1000999888777";
    let fake_xs = "expired_fb_xs_s0173";
    let netscape = format!(
        "# Netscape HTTP Cookie File\n\
         .facebook.com\tTRUE\t/\tTRUE\t1893456000\tc_user\t{fake_c_user}\n\
         .facebook.com\tTRUE\t/\tTRUE\t1893456000\txs\t{fake_xs}\n"
    );
    let parsed = NetscapeCookieParser::new()
        .parse(&netscape, Some(1723700000))
        .unwrap();
    let store = ScopedJarStore {
        jar: CookieJar::from_cookies(parsed.cookies),
        now: 1723700000,
    };

    let extractor = FacebookExtractor::try_new().unwrap();
    let page_url = "https://www.facebook.com/cnn/videos/10155529876156509/";
    let canonical = CanonicalUrl::parse(page_url).unwrap();
    let ok_html = envelope_to_html(&load_fixture("video_dash_1080p.json"));

    // 1. Rejeição via /login, /checkpoint e muro de login -> 2º pedido SEM cookies funciona com aviso
    for rejected_resp in [
        mock_http_resp(
            200,
            "https://www.facebook.com/login/?next=abc",
            BTreeMap::new(),
            b"<html>login</html>".to_vec(),
        ),
        mock_http_resp(
            200,
            "https://www.facebook.com/checkpoint/?next=abc",
            BTreeMap::new(),
            b"<html>checkpoint</html>".to_vec(),
        ),
        mock_http_resp(
            200,
            page_url,
            BTreeMap::new(),
            b"<form id=\"login_form\"><div>You must log in to continue</div></form>".to_vec(),
        ),
    ] {
        let http = RecordingMockHttp::new(vec![
            rejected_resp,
            mock_http_resp(200, page_url, BTreeMap::new(), ok_html.clone().into_bytes()),
        ]);
        let res = extractor
            .resolve(
                ExtractContext {
                    http: &http,
                    cookies: &store,
                    ..ExtractContext::default()
                },
                canonical.clone(),
            )
            .await
            .expect("Fallback sem cookies deve resolver vídeo público");

        let reqs = http.take_requests();
        assert_eq!(
            reqs.len(),
            2,
            "Deve fazer exatamente 2 pedidos no fallback sem cookies"
        );
        assert!(header_value(&reqs[0], "cookie").is_some());
        assert!(
            header_value(&reqs[1], "cookie").is_none(),
            "Segunda tentativa não pode enviar nenhum cookie"
        );
        assert!(
            res.extra_metadata
                .get(COOKIES_EXPIRED_WARNING_KEY)
                .and_then(|v| v.as_str())
                .is_some(),
            "Deve registrar aviso de cookie vencido em extra_metadata"
        );
    }

    // 2. Quando a segunda tentativa sem cookies também falha -> AuthenticationRequired (código 4), max 2 pedidos
    let http_double_fail = RecordingMockHttp::new(vec![
        mock_http_resp(
            200,
            "https://www.facebook.com/checkpoint/?next=abc",
            BTreeMap::new(),
            Vec::new(),
        ),
        mock_http_resp(
            200,
            "https://www.facebook.com/login/?next=abc",
            BTreeMap::new(),
            Vec::new(),
        ),
    ]);
    let err = extractor
        .resolve(
            ExtractContext {
                http: &http_double_fail,
                cookies: &store,
                ..ExtractContext::default()
            },
            canonical.clone(),
        )
        .await
        .unwrap_err();
    let reqs = http_double_fail.take_requests();
    assert_eq!(reqs.len(), 2, "Nada de laço: máximo 2 pedidos");
    assert!(header_value(&reqs[0], "cookie").is_some());
    assert!(header_value(&reqs[1], "cookie").is_none());
    match &err {
        ExtractError::AuthenticationRequired(msg) => {
            assert!(!msg.contains(fake_xs));
            assert!(!msg.contains(fake_c_user));
        }
        other => panic!("Esperava AuthenticationRequired, obteve {other:?}"),
    }
    assert_eq!(SavorError::from(err).category, ErrorCategory::Auth);

    // 3. Apenas cookie não-sessão (datr, sem c_user/xs) caindo em /login -> 1 pedido só (sem retry)
    let non_session_netscape = "# Netscape HTTP Cookie File\n\
         .facebook.com\tTRUE\t/\tTRUE\t1893456000\tdatr\tonly_datr_cookie\n";
    let non_session_parsed = NetscapeCookieParser::new()
        .parse(non_session_netscape, Some(1723700000))
        .unwrap();
    let non_session_store = ScopedJarStore {
        jar: CookieJar::from_cookies(non_session_parsed.cookies),
        now: 1723700000,
    };
    let http_single = RecordingMockHttp::new(vec![mock_http_resp(
        200,
        "https://www.facebook.com/login/?next=abc",
        BTreeMap::new(),
        Vec::new(),
    )]);
    let err_single = extractor
        .resolve(
            ExtractContext {
                http: &http_single,
                cookies: &non_session_store,
                ..ExtractContext::default()
            },
            canonical,
        )
        .await
        .unwrap_err();
    assert_eq!(http_single.take_requests().len(), 1);
    assert!(matches!(
        err_single,
        ExtractError::AuthenticationRequired(_)
    ));
}

#[tokio::test]
async fn test_facebook_error_matrix_complete_offline() {
    let extractor = FacebookExtractor::try_new().unwrap();
    let watch_url = "https://www.facebook.com/watch/?v=999000111222333";
    let canonical = CanonicalUrl::parse(watch_url).unwrap();

    // 1. HTTP 404 -> ExtractionFailed (código CLI 6)
    let http_404 = RecordingMockHttp::new(vec![mock_http_resp(
        404,
        watch_url,
        BTreeMap::new(),
        b"not found".to_vec(),
    )]);
    let err_404 = extractor
        .resolve(
            ExtractContext {
                http: &http_404,
                ..ExtractContext::default()
            },
            canonical.clone(),
        )
        .await
        .unwrap_err();
    assert!(matches!(err_404, ExtractError::ExtractionFailed(_)));
    assert_eq!(SavorError::from(err_404).category, ErrorCategory::Extract);

    // 2. HTTP 429 sem Retry-After, com segundos e com data HTTP -> FACEBOOK_RATE_LIMITED (6), 1 pedido só
    let cases_429: Vec<(Option<&str>, Option<&str>)> = vec![
        (None, None),
        (Some("60"), Some("aguarde 60s")),
        (
            Some("Wed, 21 Oct 2026 07:28:00 GMT"),
            Some("aguarde até Wed, 21 Oct 2026 07:28:00 GMT"),
        ),
    ];
    for (retry_after, expected_fragment) in cases_429 {
        let mut headers = BTreeMap::new();
        if let Some(ra) = retry_after {
            headers.insert("retry-after".to_string(), ra.to_string());
        }
        let http_429 =
            RecordingMockHttp::new(vec![mock_http_resp(429, watch_url, headers, Vec::new())]);
        let err_429 = extractor
            .resolve(
                ExtractContext {
                    http: &http_429,
                    ..ExtractContext::default()
                },
                canonical.clone(),
            )
            .await
            .unwrap_err();
        assert_eq!(
            http_429.take_requests().len(),
            1,
            "429 não pode repetir em laço"
        );
        match err_429 {
            ExtractError::Core(core) => {
                assert_eq!(core.code.as_str(), "FACEBOOK_RATE_LIMITED");
                assert_eq!(core.category, ErrorCategory::RateLimit);
                assert!(core.retryable);
                if let Some(frag) = expected_fragment {
                    assert!(core.user_message.contains(frag), "{}", core.user_message);
                }
            }
            other => panic!("Esperava FACEBOOK_RATE_LIMITED, obteve {other:?}"),
        }
    }

    // 3. HTTP 500/502/503 -> network FACEBOOK_SERVER_ERROR (código CLI 6)
    for status in [500_u16, 502_u16, 503_u16] {
        let http_5xx = RecordingMockHttp::new(vec![mock_http_resp(
            status,
            watch_url,
            BTreeMap::new(),
            b"server error".to_vec(),
        )]);
        let err_5xx = extractor
            .resolve(
                ExtractContext {
                    http: &http_5xx,
                    ..ExtractContext::default()
                },
                canonical.clone(),
            )
            .await
            .unwrap_err();
        match err_5xx {
            ExtractError::Core(core) => {
                assert_eq!(core.code.as_str(), "FACEBOOK_SERVER_ERROR");
                assert_eq!(core.category, ErrorCategory::Network);
                assert!(core.retryable);
                assert!(core.user_message.contains(&format!("HTTP {status}")));
            }
            other => panic!("Esperava FACEBOOK_SERVER_ERROR para {status}, obteve {other:?}"),
        }
    }

    // 4. Outro HTTP 4xx (ex.: 400 do fb.watch inexistente) -> ExtractionFailed (código CLI 6)
    let fb_watch_400 = "https://fb.watch/inexistente400/";
    let http_400 = RecordingMockHttp::new(vec![mock_http_resp(
        400,
        fb_watch_400,
        BTreeMap::new(),
        b"bad request".to_vec(),
    )]);
    let err_400 = extractor
        .resolve(
            ExtractContext {
                http: &http_400,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(fb_watch_400).unwrap(),
        )
        .await
        .unwrap_err();
    assert!(matches!(err_400, ExtractError::ExtractionFailed(_)));
    assert_eq!(SavorError::from(err_400).category, ErrorCategory::Extract);

    // 5. Redirecionamento para /login ou /checkpoint -> AuthenticationRequired (código CLI 4)
    for (status, headers, final_url) in [
        (
            200_u16,
            BTreeMap::new(),
            "https://www.facebook.com/login/?next=abc",
        ),
        (
            200_u16,
            BTreeMap::new(),
            "https://www.facebook.com/checkpoint/?next=abc",
        ),
        (
            302_u16,
            BTreeMap::from([(
                "location".to_string(),
                "https://www.facebook.com/checkpoint/1501092823525282/".to_string(),
            )]),
            watch_url,
        ),
    ] {
        let http_auth =
            RecordingMockHttp::new(vec![mock_http_resp(status, final_url, headers, Vec::new())]);
        let err_auth = extractor
            .resolve(
                ExtractContext {
                    http: &http_auth,
                    ..ExtractContext::default()
                },
                canonical.clone(),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err_auth, ExtractError::AuthenticationRequired(_)),
            "Esperava AuthenticationRequired para {final_url}, obteve {err_auth:?}"
        );
        assert_eq!(SavorError::from(err_auth).category, ErrorCategory::Auth);
    }

    // 6. Muro de login na página sem vídeo -> AuthenticationRequired (código CLI 4)
    for wall_html in [
        "<div>You must log in to continue</div>",
        "<form id=\"login_form\"></form>",
        "<button id=\"loginbutton\"></button>",
    ] {
        let http_wall = RecordingMockHttp::new(vec![mock_http_resp(
            200,
            watch_url,
            BTreeMap::new(),
            wall_html.as_bytes().to_vec(),
        )]);
        let err_wall = extractor
            .resolve(
                ExtractContext {
                    http: &http_wall,
                    ..ExtractContext::default()
                },
                canonical.clone(),
            )
            .await
            .unwrap_err();
        assert!(matches!(err_wall, ExtractError::AuthenticationRequired(_)));
        assert_eq!(SavorError::from(err_wall).category, ErrorCategory::Auth);
    }

    // 7. "is_age_gated": true -> AuthenticationRequired (código CLI 4)
    let age_html = envelope_to_html(&load_fixture("synthetic_age_gated.json"));
    let http_age = RecordingMockHttp::new(vec![mock_http_resp(
        200,
        watch_url,
        BTreeMap::new(),
        age_html.into_bytes(),
    )]);
    let err_age = extractor
        .resolve(
            ExtractContext {
                http: &http_age,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse("https://www.facebook.com/watch/?v=999000444555666").unwrap(),
        )
        .await
        .unwrap_err();
    assert!(matches!(err_age, ExtractError::AuthenticationRequired(_)));
    assert_eq!(SavorError::from(err_age).category, ErrorCategory::Auth);

    // 8. "uiInterstitialContent" -> ExtractionFailed com a frase do Facebook (código CLI 6)
    let inter_html = envelope_to_html(&load_fixture("synthetic_interstitial_error.json"));
    let http_inter = RecordingMockHttp::new(vec![mock_http_resp(
        200,
        watch_url,
        BTreeMap::new(),
        inter_html.into_bytes(),
    )]);
    let err_inter = extractor
        .resolve(
            ExtractContext {
                http: &http_inter,
                ..ExtractContext::default()
            },
            canonical.clone(),
        )
        .await
        .unwrap_err();
    match &err_inter {
        ExtractError::ExtractionFailed(msg) => {
            assert!(
                msg.contains("This content isn't available right now & may have been removed."),
                "{msg}"
            );
        }
        other => panic!("Esperava ExtractionFailed com intersticial, obteve {other:?}"),
    }
    assert_eq!(SavorError::from(err_inter).category, ErrorCategory::Extract);

    // 9. Página sem vídeo, corpo vazio e blocos data-sjs com JSON inválido -> ExtractionFailed (6), sem pânico
    for bad_body in [
        b"".as_slice(),
        b"   \n\t ".as_slice(),
        b"<html><body>Sem video</body></html>".as_slice(),
        br#"<html><script type="application/json" data-sjs>{"require":[["ScheduledServerJS", TRUNCATED</script></html>"#
            .as_slice(),
        br#"<html><script type="application/json" data-sjs>{"require":[["ScheduledServerJS",null]]}</script></html>"#
            .as_slice(),
    ] {
        let http_bad = RecordingMockHttp::new(vec![mock_http_resp(
            200,
            watch_url,
            BTreeMap::new(),
            bad_body.to_vec(),
        )]);
        let err_bad = extractor
            .resolve(
                ExtractContext {
                    http: &http_bad,
                    ..ExtractContext::default()
                },
                canonical.clone(),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err_bad, ExtractError::ExtractionFailed(_)),
            "Corpo inválido deve falhar com ExtractionFailed sem pânico: {err_bad:?}"
        );
        assert_eq!(SavorError::from(err_bad).category, ErrorCategory::Extract);
    }

    // 10. DRM -> DrmProtected (código CLI 5), sem contornar
    let drm_html = envelope_to_html(&load_fixture("synthetic_drm_protected.json"));
    let http_drm = RecordingMockHttp::new(vec![mock_http_resp(
        200,
        watch_url,
        BTreeMap::new(),
        drm_html.into_bytes(),
    )]);
    let err_drm = extractor
        .resolve(
            ExtractContext {
                http: &http_drm,
                ..ExtractContext::default()
            },
            canonical,
        )
        .await
        .unwrap_err();
    assert!(matches!(err_drm, ExtractError::DrmProtected(_)));
    assert_eq!(SavorError::from(err_drm).category, ErrorCategory::Drm);

    // 11. Link curto para fora do Facebook -> UnsupportedUrl (2) com URL sanitizada (sem query)
    let short_url = "https://fb.watch/extRedirect99/";
    let http_ext = RecordingMockHttp::new(vec![mock_http_resp(
        200,
        "https://example.org/landing?token=SECRET_FB_QUERY&fbclid=TRACK123#frag",
        BTreeMap::new(),
        Vec::new(),
    )]);
    let err_ext = extractor
        .resolve(
            ExtractContext {
                http: &http_ext,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(short_url).unwrap(),
        )
        .await
        .unwrap_err();
    match &err_ext {
        ExtractError::UnsupportedUrl(msg) => {
            assert!(msg.contains("https://example.org/landing"), "{msg}");
            assert!(!msg.contains("SECRET_FB_QUERY"));
            assert!(!msg.contains("TRACK123"));
        }
        other => panic!("Esperava UnsupportedUrl, obteve {other:?}"),
    }
    assert_eq!(
        SavorError::from(err_ext).category,
        ErrorCategory::Unsupported
    );

    // 12. Perfil, grupo, evento, watchparty, anúncios, ao vivo, foto -> UnsupportedUrl "ainda não suportado" (2)
    for unsupported in [
        "https://www.facebook.com/meta",
        "https://www.facebook.com/groups/rustlang",
        "https://www.facebook.com/events/1234567890",
        "https://www.facebook.com/watchparty/987654321",
        "https://www.facebook.com/ads/library/?id=555666",
        "https://www.facebook.com/watch/live/?v=10158888999911122",
        "https://www.facebook.com/photo.php?fbid=987654321098765",
    ] {
        let err_unsup = extractor
            .resolve(
                ExtractContext::default(),
                CanonicalUrl::parse(unsupported).unwrap(),
            )
            .await
            .unwrap_err();
        match &err_unsup {
            ExtractError::UnsupportedUrl(msg) => {
                assert!(msg.contains("ainda não suportado"), "{unsupported}: {msg}");
            }
            other => panic!("Esperava UnsupportedUrl para {unsupported}, obteve {other:?}"),
        }
        assert_eq!(
            SavorError::from(err_unsup).category,
            ErrorCategory::Unsupported
        );
    }
}

fn session_store(c_user: &str, xs: &str) -> ScopedJarStore {
    let netscape = format!(
        "# Netscape HTTP Cookie File\n\
         .facebook.com\tTRUE\t/\tTRUE\t1893456000\tc_user\t{c_user}\n\
         .facebook.com\tTRUE\t/\tTRUE\t1893456000\txs\t{xs}\n"
    );
    let parsed = NetscapeCookieParser::new()
        .parse(&netscape, Some(1723700000))
        .unwrap();
    ScopedJarStore {
        jar: CookieJar::from_cookies(parsed.cookies),
        now: 1723700000,
    }
}

/// Link curto que cai em `/reel/<id>` com cookies vencidos: a nova tentativa sem cookies
/// refaz o salto `/watch/?v=<id>&_rdr` e baixa sem login (auditoria da S0173).
#[tokio::test]
async fn test_facebook_short_link_reel_expired_cookies_retry_keeps_reel_hop() {
    let fake_xs = "expired_fb_xs_short_reel";
    let store = session_store("1000999888111", fake_xs);
    let extractor = FacebookExtractor::try_new().unwrap();
    let reel_page = "https://www.facebook.com/reel/1195289147628387";
    let rdr_url = "https://www.facebook.com/watch/?v=1195289147628387&_rdr";
    let reel_html = envelope_to_html(&load_fixture("reel_dash.json"));
    let empty_reel = || mock_http_resp(200, reel_page, BTreeMap::new(), b"<html></html>".to_vec());
    let login = || {
        mock_http_resp(
            200,
            "https://www.facebook.com/login/?next=abc",
            BTreeMap::new(),
            Vec::new(),
        )
    };
    let ok_rdr = || {
        mock_http_resp(
            200,
            rdr_url,
            BTreeMap::new(),
            reel_html.clone().into_bytes(),
        )
    };

    // 1. fb.watch: o link curto não leva cookie (escopo .facebook.com); o salto leva e é recusado.
    //    Esperado: fb.watch -> salto (com cookie, recusado) -> fb.watch -> salto (sem cookie, ok).
    let fb_watch = "https://fb.watch/curtoReel1/";
    let http = RecordingMockHttp::new(vec![empty_reel(), login(), empty_reel(), ok_rdr()]);
    let res = extractor
        .resolve(
            ExtractContext {
                http: &http,
                cookies: &store,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(fb_watch).unwrap(),
        )
        .await
        .expect("Reel do link curto deve baixar sem login após cookie recusado");
    let reqs = http.take_requests();
    assert_eq!(reqs.len(), 4, "Duas tentativas de 2 pedidos cada, sem laço");
    assert!(header_value(&reqs[0], "cookie").is_none());
    assert!(reqs[1].url.contains("_rdr"));
    assert!(header_value(&reqs[1], "cookie").is_some());
    assert!(header_value(&reqs[2], "cookie").is_none());
    assert!(reqs[3].url.contains("_rdr"));
    assert!(
        header_value(&reqs[3], "cookie").is_none(),
        "O salto da nova tentativa não pode levar cookie"
    );
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .and_then(|v| v.as_str())
        .is_some());
    assert!(!res.formats.is_empty());

    // 2. /share/r/: recusa já no primeiro pedido -> nova tentativa sem cookie faz o salto (3 pedidos).
    let share_r = "https://www.facebook.com/share/r/curtoReel2/";
    let http = RecordingMockHttp::new(vec![login(), empty_reel(), ok_rdr()]);
    let res = extractor
        .resolve(
            ExtractContext {
                http: &http,
                cookies: &store,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(share_r).unwrap(),
        )
        .await
        .expect("Reel de /share/r/ deve baixar sem login após cookie recusado");
    let reqs = http.take_requests();
    assert_eq!(reqs.len(), 3);
    assert!(header_value(&reqs[0], "cookie").is_some());
    assert!(header_value(&reqs[1], "cookie").is_none());
    assert!(reqs[2].url.contains("_rdr"));
    assert!(header_value(&reqs[2], "cookie").is_none());
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_some());

    // 3. Recusa também sem cookies -> código 4, sem vazar o cookie, no máximo 4 pedidos.
    let http = RecordingMockHttp::new(vec![empty_reel(), login(), empty_reel(), login()]);
    let err = extractor
        .resolve(
            ExtractContext {
                http: &http,
                cookies: &store,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(fb_watch).unwrap(),
        )
        .await
        .unwrap_err();
    assert_eq!(http.take_requests().len(), 4);
    match &err {
        ExtractError::AuthenticationRequired(msg) => assert!(!msg.contains(fake_xs)),
        other => panic!("Esperava AuthenticationRequired, obteve {other:?}"),
    }
}

/// Redirecionamentos demais (`REDIRECT_LIMIT`) com cookies de sessão contam como sessão recusada;
/// sem cookies de sessão, o erro de rede segue direto (auditoria da S0173).
#[tokio::test]
async fn test_facebook_redirect_limit_with_session_cookies_retries_once_without_cookies() {
    let store = session_store("1000999888222", "expired_fb_xs_redirect_limit");
    let extractor = FacebookExtractor::try_new().unwrap();
    let page_url = "https://www.facebook.com/cnn/videos/10155529876156509/";
    let ok_html = envelope_to_html(&load_fixture("video_dash_1080p.json"));
    let redirect_limit = || {
        Err(ExtractError::Core(SavorError::network(
            "REDIRECT_LIMIT",
            "Too many redirects",
        )))
    };

    let http = RecordingMockHttp {
        responses: Mutex::new(vec![
            redirect_limit(),
            Ok(mock_http_resp(
                200,
                page_url,
                BTreeMap::new(),
                ok_html.into_bytes(),
            )),
        ]),
        requests: Arc::new(Mutex::new(Vec::new())),
    };
    let res = extractor
        .resolve(
            ExtractContext {
                http: &http,
                cookies: &store,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(page_url).unwrap(),
        )
        .await
        .expect("REDIRECT_LIMIT com sessão deve cair na nova tentativa sem cookies");
    let reqs = http.take_requests();
    assert_eq!(reqs.len(), 2);
    assert!(header_value(&reqs[0], "cookie").is_some());
    assert!(header_value(&reqs[1], "cookie").is_none());
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_some());

    // Sem cookies de sessão: REDIRECT_LIMIT é erro de rede (código 6), um pedido só.
    let http = RecordingMockHttp {
        responses: Mutex::new(vec![redirect_limit()]),
        requests: Arc::new(Mutex::new(Vec::new())),
    };
    let err = extractor
        .resolve(
            ExtractContext {
                http: &http,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(page_url).unwrap(),
        )
        .await
        .unwrap_err();
    assert_eq!(http.take_requests().len(), 1);
    assert_eq!(SavorError::from(err).category, ErrorCategory::Network);
}
