#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de hardening, matriz de erros HTTP/API, cookies Netscape escopados,
//! retry de sessão rejeitada, título no modo foto e DRM do TikTok (S0164 + S0165).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use savor_auth::netscape::NetscapeCookieParser;
use savor_auth::CookieJar;
use savor_config::Config;
use savor_domain::errors::{ErrorCategory, ExtractError, SavorError};
use savor_domain::media::{DrmType, MediaKind, ResourceAvailability};
use savor_domain::observability::sanitize_url_for_tracing;
use savor_domain::request::DownloadRequest;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse,
};
use savor_extractors::TikTokExtractor;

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

fn load_tiktok_fixture(filename: &str) -> serde_json::Value {
    let fixture_path = get_workspace_root()
        .join("fixtures")
        .join("extractors")
        .join("tiktok")
        .join(filename);
    let content = fs::read_to_string(&fixture_path).expect("Ler fixture");
    serde_json::from_str(&content).expect("Parse JSON da fixture")
}

#[test]
fn test_tiktok_cookie_scoping_and_netscape_isolation() {
    let netscape_content = r#"# Netscape HTTP Cookie File
.tiktok.com	TRUE	/	TRUE	1893456000	sessionid	tt_secret_session_token_123
.tiktok.com	TRUE	/	TRUE	1893456000	ttwid	ttwid_device_tracker_token
.otherdomain.com	TRUE	/	TRUE	1893456000	foreign_cookie	foreign_value
"#;
    let parse_res = NetscapeCookieParser::new()
        .parse(netscape_content, Some(1723700000))
        .expect("Parse Netscape cookies");
    let jar = CookieJar::from_cookies(parse_res.cookies);
    let tt_cookies = jar.matches_url(
        "https://www.tiktok.com/@sampleuser/video/7289123456789012345",
        Some(1723700000),
    );
    let names: Vec<&str> = tt_cookies.iter().map(|c| c.name.as_str()).collect();
    assert!(names.contains(&"sessionid"));
    assert!(names.contains(&"ttwid"));
    assert!(!names.contains(&"foreign_cookie"));
}

#[test]
fn test_tiktok_url_and_credential_redaction_for_observability() {
    let tracking_url = "https://www.tiktok.com/@sampleuser/video/7289123456789012345?_t=8eABC123&msToken=SECRET_MS_TOKEN_ABC#comment";
    let sanitized = sanitize_url_for_tracing(tracking_url);
    assert_eq!(
        sanitized,
        "https://www.tiktok.com/@sampleuser/video/7289123456789012345"
    );
    assert!(!sanitized.contains("SECRET_MS_TOKEN_ABC"));
}

#[test]
fn test_tiktok_playability_and_checkpoint_error_matrix() {
    let extractor = TikTokExtractor::new();
    let canonical =
        CanonicalUrl::parse("https://www.tiktok.com/@sampleuser/video/7289123456789012345")
            .unwrap();

    // 1. Post privado (10216) -> AuthenticationRequired
    let private_json = load_tiktok_fixture("error_private_video.json");
    assert!(matches!(
        extractor.parse_item_detail_response(&private_json, &canonical),
        Err(ExtractError::AuthenticationRequired(_))
    ));

    // 2. Conta privada (10222) -> AuthenticationRequired
    let private_acc_json = serde_json::json!({
        "__DEFAULT_SCOPE__": {
            "webapp.video-detail": {
                "statusCode": 10222,
                "statusMsg": "private account"
            }
        }
    });
    assert!(matches!(
        extractor.parse_item_detail_response(&private_acc_json, &canonical),
        Err(ExtractError::AuthenticationRequired(_))
    ));

    // 3. IP bloqueado (10204 com status_self_see) -> TIKTOK_IP_BLOCKED
    let ip_blocked_json = serde_json::json!({
        "__DEFAULT_SCOPE__": {
            "webapp.video-detail": {
                "statusCode": 10204,
                "statusMsg": "status_self_see"
            }
        }
    });
    match extractor.parse_item_detail_response(&ip_blocked_json, &canonical) {
        Err(ExtractError::Core(err)) => assert_eq!(err.code.as_str(), "TIKTOK_IP_BLOCKED"),
        other => panic!("Esperava TIKTOK_IP_BLOCKED, obteve {other:?}"),
    }

    // 4. Item não encontrado (10204 com "item doesn't exist")
    let not_found_json = load_tiktok_fixture("error_not_found.json");
    assert!(matches!(
        extractor.parse_item_detail_response(&not_found_json, &canonical),
        Err(ExtractError::ExtractionFailed(_))
    ));
}

#[tokio::test]
async fn test_tiktok_http_errors_429_login_redirect_and_404() {
    struct StaticRespHttp(ExtractorHttpResponse);
    #[async_trait::async_trait]
    impl ExtractorHttpClient for StaticRespHttp {
        async fn get(
            &self,
            _: ExtractorHttpRequest,
        ) -> Result<ExtractorHttpResponse, ExtractError> {
            Ok(self.0.clone())
        }
    }

    let extractor = TikTokExtractor::new();
    let url =
        CanonicalUrl::parse("https://www.tiktok.com/@tiktok/video/7106594312292453675").unwrap();

    // HTTP 429 -> TIKTOK_RATE_LIMITED
    let http_429 = StaticRespHttp(ExtractorHttpResponse {
        status_code: 429,
        headers: BTreeMap::new(),
        body: Vec::new(),
        final_url: url.to_string(),
    });
    match extractor
        .resolve(
            ExtractContext {
                http: &http_429,
                ..ExtractContext::default()
            },
            url.clone(),
        )
        .await
    {
        Err(ExtractError::Core(err)) => assert_eq!(err.code.as_str(), "TIKTOK_RATE_LIMITED"),
        other => panic!("Esperava TIKTOK_RATE_LIMITED, obteve {other:?}"),
    }

    // Redirect /login -> AuthenticationRequired
    let http_login = StaticRespHttp(ExtractorHttpResponse {
        status_code: 200,
        headers: BTreeMap::new(),
        body: b"<html></html>".to_vec(),
        final_url: "https://www.tiktok.com/login?redirect_url=...".to_string(),
    });
    assert!(matches!(
        extractor
            .resolve(
                ExtractContext {
                    http: &http_login,
                    ..ExtractContext::default()
                },
                url.clone(),
            )
            .await,
        Err(ExtractError::AuthenticationRequired(_))
    ));

    // HTTP 404 -> ExtractionFailed
    let http_404 = StaticRespHttp(ExtractorHttpResponse {
        status_code: 404,
        headers: BTreeMap::new(),
        body: Vec::new(),
        final_url: url.to_string(),
    });
    assert!(matches!(
        extractor
            .resolve(
                ExtractContext {
                    http: &http_404,
                    ..ExtractContext::default()
                },
                url,
            )
            .await,
        Err(ExtractError::ExtractionFailed(_))
    ));
}

#[test]
fn test_tiktok_drm_rejection_hardening() {
    let extractor = TikTokExtractor::new();
    let canonical =
        CanonicalUrl::parse("https://www.tiktok.com/@sampleuser/video/7289123456789012345")
            .unwrap();

    let drm_json = serde_json::json!({
        "itemInfo": {
            "itemStruct": {
                "id": "7289123456789012345",
                "desc": "Vídeo Protegido por DRM",
                "author": { "uniqueId": "sampleuser" },
                "video": {
                    "drm_type": "FairPlay",
                    "playAddr": ""
                }
            }
        }
    });

    let resource = extractor
        .parse_item_detail_response(&drm_json, &canonical)
        .unwrap();
    assert!(resource.drm.is_protected);
    assert_eq!(resource.drm.drm_type, DrmType::FairPlay);
    assert!(matches!(
        resource.availability,
        ResourceAvailability::Unavailable(_)
    ));
}

fn load_tiktok_fixture_text(filename: &str) -> String {
    let fixture_path = get_workspace_root()
        .join("fixtures")
        .join("extractors")
        .join("tiktok")
        .join(filename);
    fs::read_to_string(&fixture_path).expect("Ler fixture")
}

fn wrap_universal_data_html(json_str: &str) -> Vec<u8> {
    format!(
        "<!DOCTYPE html><html><head><title>TikTok</title></head><body>\
         <script id=\"__UNIVERSAL_DATA_FOR_REHYDRATION__\" type=\"application/json\">{json_str}</script>\
         </body></html>"
    )
    .into_bytes()
}

fn mock_resp(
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

fn build_scoped_store(netscape: &str) -> ScopedJarStore {
    let parsed = NetscapeCookieParser::new()
        .parse(netscape, Some(1723700000))
        .expect("Parse Netscape cookies");
    ScopedJarStore {
        jar: CookieJar::from_cookies(parsed.cookies),
        now: 1723700000,
    }
}

struct HardeningMockHttp {
    get_responses: Mutex<Vec<Result<ExtractorHttpResponse, ExtractError>>>,
    recorded_gets: Mutex<Vec<ExtractorHttpRequest>>,
}

impl HardeningMockHttp {
    fn new() -> Self {
        Self {
            get_responses: Mutex::new(Vec::new()),
            recorded_gets: Mutex::new(Vec::new()),
        }
    }

    fn push_get(&self, resp: ExtractorHttpResponse) {
        self.get_responses.lock().unwrap().push(Ok(resp));
    }

    fn push_get_err(&self, err: ExtractError) {
        self.get_responses.lock().unwrap().push(Err(err));
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for HardeningMockHttp {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.recorded_gets.lock().unwrap().push(request.clone());
        let mut q = self.get_responses.lock().unwrap();
        if q.is_empty() {
            return Err(ExtractError::ExtractionFailed(format!(
                "GET inesperado para {}",
                request.url
            )));
        }
        q.remove(0)
    }
}

#[tokio::test]
async fn test_tiktok_user_cookies_scoped_precedence_and_never_in_media_formats_or_plan() {
    let user_session = "USER_SESSION_SECRET_DO_NOT_LEAK";
    let user_ms_token = "USER_MS_TOKEN_WINS";
    let user_foreign = "FOREIGN_INSTAGRAM_SECRET";
    let page_chain_token = "page_chain_cookie_ok";

    let netscape = format!(
        "# Netscape HTTP Cookie File\n\
         .tiktok.com\tTRUE\t/\tTRUE\t1893456000\tsessionid\t{user_session}\n\
         .tiktok.com\tTRUE\t/\tTRUE\t1893456000\tmsToken\t{user_ms_token}\n\
         .instagram.com\tTRUE\t/\tTRUE\t1893456000\tsessionid\t{user_foreign}\n\
         .otherdomain.com\tTRUE\t/\tTRUE\t1893456000\tother\tother_secret\n"
    );
    let store = build_scoped_store(&netscape);
    let extractor = TikTokExtractor::try_new().unwrap();
    let video_json = load_tiktok_fixture_text("video_standard_ssr.json");

    // Link curto retorna Set-Cookie colidindo em msToken + cookie novo ttwid; página do vídeo retorna tt_chain_token.
    let mut short_headers = BTreeMap::new();
    short_headers.insert(
        "set-cookie".to_string(),
        "msToken=page_ms_should_lose; Path=/\nttwid=page_ttwid_ok; Path=/".to_string(),
    );
    let mut video_headers = BTreeMap::new();
    video_headers.insert(
        "set-cookie".to_string(),
        format!("tt_chain_token={page_chain_token}; Path=/; HttpOnly"),
    );

    let http = HardeningMockHttp::new();
    http.push_get(mock_resp(
        200,
        "https://www.tiktok.com/@tiktok/photo/7106594312292453675?_r=1",
        short_headers,
        b"<html></html>".to_vec(),
    ));
    http.push_get(mock_resp(
        200,
        "https://www.tiktok.com/@tiktok/video/7106594312292453675",
        video_headers,
        wrap_universal_data_html(&video_json),
    ));

    let short_url = CanonicalUrl::parse("https://vt.tiktok.com/ZS5BPSg49/").unwrap();
    let resource = extractor
        .resolve(
            ExtractContext {
                http: &http,
                cookies: &store,
                ..ExtractContext::default()
            },
            short_url.clone(),
        )
        .await
        .expect("Resolução via link curto com cookies deve funcionar");

    // Não deve inventar aviso quando o TikTok responde 200 normal
    assert!(resource
        .extra_metadata
        .get(savor_extractors::tiktok::COOKIES_EXPIRED_WARNING_KEY)
        .is_none());

    // 1. Verificar requests enviados ao site:
    {
        let gets = http.recorded_gets.lock().unwrap();
        assert_eq!(gets.len(), 2);

        let short_cookie = gets[0]
            .headers
            .get("cookie")
            .expect("GET link curto deve enviar cookies .tiktok.com");
        assert!(short_cookie.contains(&format!("sessionid={user_session}")));
        assert!(short_cookie.contains(&format!("msToken={user_ms_token}")));
        assert!(!short_cookie.contains(user_foreign));
        assert!(!short_cookie.contains("other_secret"));

        let page_cookie = gets[1]
            .headers
            .get("cookie")
            .expect("GET da página deve enviar cookies mesclados");
        assert!(page_cookie.contains(&format!("sessionid={user_session}")));
        assert!(
            page_cookie.contains(&format!("msToken={user_ms_token}")),
            "Cookie do usuário deve vencer em colisão com Set-Cookie da página: {page_cookie}"
        );
        assert!(!page_cookie.contains("page_ms_should_lose"));
        assert!(page_cookie.contains("ttwid=page_ttwid_ok"));
        assert!(!page_cookie.contains(user_foreign));
    }

    // 2. REGRA CRÍTICA: cookies do usuário NUNCA entram em MediaFormat.http_headers nem no DownloadPlan!
    assert!(!resource.formats.is_empty());
    for fmt in &resource.formats {
        let hdrs = fmt
            .http_headers
            .as_ref()
            .expect("Formatos de mídia devem ter http_headers com Referer/Cookie da página");
        let cookie_hdr = hdrs
            .get("Cookie")
            .expect("Cookie da página deve estar em MediaFormat.http_headers");
        assert!(cookie_hdr.contains(&format!("tt_chain_token={page_chain_token}")));
        assert!(!cookie_hdr.contains(user_session));
        assert!(!cookie_hdr.contains(user_ms_token));
        assert!(!cookie_hdr.contains("sessionid="));
    }

    let req = DownloadRequest::builder()
        .url_str(short_url.as_str())
        .unwrap()
        .build()
        .unwrap();
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &Config::default())
        .await
        .expect("Seleção de plano");
    let plan_json = serde_json::to_string(&plan).unwrap();
    assert!(!plan_json.contains(user_session));
    assert!(!plan_json.contains(user_ms_token));
    assert!(!plan_json.contains("sessionid="));

    let redacted_plan_json = serde_json::to_string(&plan.redacted()).unwrap();
    assert!(!redacted_plan_json.contains(page_chain_token));
    assert!(!redacted_plan_json.contains(user_session));

    // 3. Sem arquivo de cookies, comportamento idêntico à S0164 (sem header cookie enviado)
    let http_anon = HardeningMockHttp::new();
    http_anon.push_get(mock_resp(
        200,
        "https://www.tiktok.com/@tiktok/video/7106594312292453675",
        BTreeMap::new(),
        wrap_universal_data_html(&video_json),
    ));
    let video_url =
        CanonicalUrl::parse("https://www.tiktok.com/@tiktok/video/7106594312292453675").unwrap();
    extractor
        .resolve(
            ExtractContext {
                http: &http_anon,
                ..ExtractContext::default()
            },
            video_url,
        )
        .await
        .expect("Anônimo sem cookies deve funcionar");
    let anon_gets = http_anon.recorded_gets.lock().unwrap();
    assert!(!anon_gets[0].headers.contains_key("cookie"));
}

#[tokio::test]
async fn test_tiktok_user_cookies_never_enter_photo_mode_slide_or_audio_headers() {
    let user_session = "PHOTO_SESSION_SECRET_777";
    let netscape = format!(
        "# Netscape HTTP Cookie File\n\
         .tiktok.com\tTRUE\t/\tTRUE\t1893456000\tsessionid\t{user_session}\n"
    );
    let store = build_scoped_store(&netscape);
    let extractor = TikTokExtractor::try_new().unwrap();
    let photo_json = load_tiktok_fixture_text("photo_mode_carousel.json");

    let mut page_headers = BTreeMap::new();
    page_headers.insert(
        "set-cookie".to_string(),
        "tt_chain_token=photo_page_chain; Path=/".to_string(),
    );

    let http = HardeningMockHttp::new();
    http.push_get(mock_resp(
        200,
        "https://www.tiktok.com/@addisonre/video/7338943586698054958",
        page_headers,
        wrap_universal_data_html(&photo_json),
    ));

    let url =
        CanonicalUrl::parse("https://www.tiktok.com/@addisonre/photo/7338943586698054958").unwrap();
    let resource = extractor
        .resolve(
            ExtractContext {
                http: &http,
                cookies: &store,
                ..ExtractContext::default()
            },
            url,
        )
        .await
        .unwrap();

    assert_eq!(resource.kind, MediaKind::Gallery);
    let resource_json = serde_json::to_string(&resource).unwrap();
    assert!(!resource_json.contains(user_session));
    for child in &resource.children {
        for fmt in &child.formats {
            assert!(!fmt.http_headers.as_ref().unwrap().contains_key("Cookie"));
        }
    }
    for fmt in &resource.formats {
        let cookie_val = fmt.http_headers.as_ref().unwrap().get("Cookie").unwrap();
        assert_eq!(cookie_val, "tt_chain_token=photo_page_chain");
        assert!(!cookie_val.contains(user_session));
    }
}

#[tokio::test]
async fn test_tiktok_rejected_sessionid_retries_once_without_session_and_warns() {
    let secret_session = "sessao_rejeitada_vencida_456";
    let netscape = format!(
        "# Netscape HTTP Cookie File\n\
         .tiktok.com\tTRUE\t/\tTRUE\t1893456000\tsessionid\t{secret_session}\n\
         .tiktok.com\tTRUE\t/\tTRUE\t1893456000\ttt_webid_v2\tkept_device_cookie\n"
    );
    let store = build_scoped_store(&netscape);
    let extractor = TikTokExtractor::try_new().unwrap();
    let video_json = load_tiktok_fixture_text("video_standard_ssr.json");
    let url =
        CanonicalUrl::parse("https://www.tiktok.com/@tiktok/video/7106594312292453675").unwrap();

    // Cenário 1: redirect para /login -> retry sem sessionid (mantendo tt_webid_v2) -> sucesso + aviso
    let http_login = HardeningMockHttp::new();
    http_login.push_get(mock_resp(
        200,
        "https://www.tiktok.com/login?redirect_url=...",
        BTreeMap::new(),
        b"<html>login</html>".to_vec(),
    ));
    http_login.push_get(mock_resp(
        200,
        "https://www.tiktok.com/@tiktok/video/7106594312292453675",
        BTreeMap::new(),
        wrap_universal_data_html(&video_json),
    ));

    let res_login = extractor
        .resolve(
            ExtractContext {
                http: &http_login,
                cookies: &store,
                ..ExtractContext::default()
            },
            url.clone(),
        )
        .await
        .expect("Deve recuperar após /login descartando sessionid");
    assert_eq!(
        res_login
            .extra_metadata
            .get(savor_extractors::tiktok::COOKIES_EXPIRED_WARNING_KEY)
            .and_then(|v| v.as_str()),
        Some("os cookies do TikTok não valem mais (sessão vencida); baixado sem login. Exporte os cookies de novo.")
    );
    assert!(!res_login
        .extra_metadata
        .to_string()
        .contains(secret_session));
    {
        let gets = http_login.recorded_gets.lock().unwrap();
        assert_eq!(gets.len(), 2);
        assert!(gets[0]
            .headers
            .get("cookie")
            .unwrap()
            .contains(secret_session));
        let retry_cookie = gets[1].headers.get("cookie").unwrap();
        assert!(!retry_cookie.contains(secret_session));
        assert!(!retry_cookie.contains("sessionid="));
        assert!(retry_cookie.contains("tt_webid_v2=kept_device_cookie"));
    }

    // Cenário 2: REDIRECT_LIMIT -> retry sem sessionid -> sucesso + aviso
    let http_loop = HardeningMockHttp::new();
    http_loop.push_get_err(ExtractError::Core(SavorError::network(
        "REDIRECT_LIMIT",
        "Too many redirects",
    )));
    http_loop.push_get(mock_resp(
        200,
        "https://www.tiktok.com/@tiktok/video/7106594312292453675",
        BTreeMap::new(),
        wrap_universal_data_html(&video_json),
    ));
    let res_loop = extractor
        .resolve(
            ExtractContext {
                http: &http_loop,
                cookies: &store,
                ..ExtractContext::default()
            },
            url.clone(),
        )
        .await
        .expect("Deve recuperar após REDIRECT_LIMIT descartando sessionid");
    assert!(res_loop
        .extra_metadata
        .get(savor_extractors::tiktok::COOKIES_EXPIRED_WARNING_KEY)
        .is_some());

    // Cenário 3: rejeitado e sem login também falha -> Auth código 4, mensagem exata, sem vazamento
    let http_both_fail = HardeningMockHttp::new();
    http_both_fail.push_get(mock_resp(
        200,
        "https://www.tiktok.com/login",
        BTreeMap::new(),
        b"<html>login</html>".to_vec(),
    ));
    http_both_fail.push_get(mock_resp(
        200,
        "https://www.tiktok.com/@tiktok/video/7106594312292453675",
        BTreeMap::new(),
        wrap_universal_data_html(&load_tiktok_fixture_text("error_private_video.json")),
    ));
    let err = extractor
        .resolve(
            ExtractContext {
                http: &http_both_fail,
                cookies: &store,
                ..ExtractContext::default()
            },
            url,
        )
        .await
        .expect_err("Falha dupla deve retornar Auth de cookies vencidos");
    match &err {
        ExtractError::AuthenticationRequired(msg) => {
            assert_eq!(
                msg,
                "os cookies do TikTok não valem mais (sessão vencida); exporte de novo"
            );
        }
        other => panic!("Esperado AuthenticationRequired, obtido {other:?}"),
    }
    let err_str = err.to_string();
    assert!(!err_str.contains(secret_session));
    let savor_err = SavorError::from(err);
    assert_eq!(savor_err.category, ErrorCategory::Auth);
}

#[tokio::test]
async fn test_tiktok_error_matrix_complete_offline() {
    let extractor = TikTokExtractor::try_new().unwrap();
    let video_url =
        CanonicalUrl::parse("https://www.tiktok.com/@tiktok/video/7106594312292453675").unwrap();

    // 1. Desafio anti-robô -> TIKTOK_ANTIBOT_CHALLENGE
    let challenge_html = load_tiktok_fixture_text("challenge_waf.html");
    let http_chal = HardeningMockHttp::new();
    http_chal.push_get(mock_resp(
        200,
        video_url.as_str(),
        BTreeMap::new(),
        challenge_html.into_bytes(),
    ));
    let err_chal = extractor
        .resolve(
            ExtractContext {
                http: &http_chal,
                ..ExtractContext::default()
            },
            video_url.clone(),
        )
        .await
        .expect_err("challenge");
    let savor_chal = SavorError::from(err_chal);
    assert_eq!(savor_chal.code.as_str(), "TIKTOK_ANTIBOT_CHALLENGE");

    // 2. Conteúdo restrito por idade (isContentClassified sem vídeo ou com video: {}) -> AuthenticationRequired (código 4)
    for age_payload in [
        serde_json::json!({
            "__DEFAULT_SCOPE__": {
                "webapp.video-detail": {
                    "statusCode": 0,
                    "itemInfo": {
                        "itemStruct": {
                            "id": "7106594312292453675",
                            "isContentClassified": true
                        }
                    }
                }
            }
        }),
        serde_json::json!({
            "__DEFAULT_SCOPE__": {
                "webapp.video-detail": {
                    "statusCode": 0,
                    "itemInfo": {
                        "itemStruct": {
                            "id": "7106594312292453675",
                            "isContentClassified": true,
                            "video": {
                                "id": "7106594312292453675",
                                "playAddr": ""
                            }
                        }
                    }
                }
            }
        }),
    ] {
        let err_age = extractor
            .parse_item_detail_response(&age_payload, &video_url)
            .expect_err("isContentClassified sem vídeo");
        assert!(matches!(err_age, ExtractError::AuthenticationRequired(_)));
        assert_eq!(SavorError::from(err_age).category, ErrorCategory::Auth);
    }

    // 3. Rotas não suportadas -> UnsupportedUrl (código 2)
    for unsupported in [
        "https://www.tiktok.com/@tiktok",
        "https://www.tiktok.com/music/original-sound-7289123456789012345",
        "https://www.tiktok.com/tag/rustlang",
        "https://www.tiktok.com/@tiktok/collection/test-7371330159376370462",
        "https://www.tiktok.com/@tiktok/live",
    ] {
        let u = CanonicalUrl::parse(unsupported).unwrap();
        let err = extractor
            .resolve(ExtractContext::default(), u)
            .await
            .expect_err("rota não suportada");
        assert!(matches!(err, ExtractError::UnsupportedUrl(_)));
        assert_eq!(SavorError::from(err).category, ErrorCategory::Unsupported);
    }
}

#[test]
fn test_tiktok_photo_mode_title_uses_desc_before_fallbacks() {
    let extractor = TikTokExtractor::new();
    let canonical =
        CanonicalUrl::parse("https://www.tiktok.com/@addisonre/photo/7338943586698054958").unwrap();

    // 1. Com desc preenchido na legenda do post em modo foto -> usa desc no pai e nos filhos
    let mut with_desc = load_tiktok_fixture("photo_mode_carousel.json");
    with_desc["__DEFAULT_SCOPE__"]["webapp.video-detail"]["itemInfo"]["itemStruct"]["desc"] =
        serde_json::json!("Legenda real do modo foto #tiktok");
    let resolved_desc = extractor
        .parse_item_detail_response(&with_desc, &canonical)
        .unwrap();
    assert_eq!(resolved_desc.title, "Legenda real do modo foto #tiktok");
    assert_eq!(
        resolved_desc.children[0].title,
        "Legenda real do modo foto #tiktok - Foto 01"
    );

    // 2. Sem desc, com imagePost.title preenchido -> usa imagePost.title
    let mut with_img_title = load_tiktok_fixture("photo_mode_carousel.json");
    with_img_title["__DEFAULT_SCOPE__"]["webapp.video-detail"]["itemInfo"]["itemStruct"]["desc"] =
        serde_json::json!("");
    with_img_title["__DEFAULT_SCOPE__"]["webapp.video-detail"]["itemInfo"]["itemStruct"]
        ["imagePost"]["title"] = serde_json::json!("Título do carrossel de fotos");
    let resolved_img_title = extractor
        .parse_item_detail_response(&with_img_title, &canonical)
        .unwrap();
    assert_eq!(resolved_img_title.title, "Título do carrossel de fotos");

    // 3. Fixture real (@addisonre: desc="" e imagePost.title="") -> usa shareMeta.desc em vez de "TikTok <id>"
    let real_fixture = load_tiktok_fixture("photo_mode_carousel.json");
    let resolved_real = extractor
        .parse_item_detail_response(&real_fixture, &canonical)
        .unwrap();
    assert_eq!(
        resolved_real.title,
        "Addison Rae's short video with ♬ Von dutch"
    );
    assert_eq!(
        resolved_real.children[0].title,
        "Addison Rae's short video with ♬ Von dutch - Foto 01"
    );
}
