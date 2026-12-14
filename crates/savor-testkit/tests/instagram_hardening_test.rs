#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de hardening, autenticação Netscape, scoping de cookies, resiliência e canaries do Instagram (S0161).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use savor_auth::netscape::NetscapeCookieParser;
use savor_auth::CookieJar;
use savor_domain::errors::{ErrorCategory, ExtractError, SavorError};
use savor_domain::observability::sanitize_url_for_tracing;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse,
};
use savor_extractors::InstagramExtractor;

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

fn load_instagram_fixture(filename: &str) -> serde_json::Value {
    let root = get_workspace_root();
    let fixture_path = root
        .join("fixtures")
        .join("extractors")
        .join("instagram")
        .join(filename);
    assert!(
        fixture_path.exists(),
        "Fixture {filename} não encontrada em {fixture_path:?}"
    );
    let content = fs::read_to_string(&fixture_path).expect("Ler fixture");
    serde_json::from_str(&content).expect("Parse JSON da fixture")
}

#[test]
fn test_instagram_cookie_scoping_and_netscape_isolation() {
    let netscape_content = r#"# Netscape HTTP Cookie File
.instagram.com	TRUE	/	TRUE	1893456000	sessionid	ig_secret_session_token_123
.instagram.com	TRUE	/	TRUE	1893456000	ds_user_id	123456789
.instagram.com	TRUE	/	TRUE	1893456000	csrftoken	ig_csrf_token_value_abc
.instagram.com	TRUE	/	TRUE	1893456000	mid	ig_mid_machine_identifier
.instagram.com	TRUE	/	TRUE	1893456000	ig_did	ig_did_device_identifier
i.instagram.com	FALSE	/	TRUE	1893456000	rur	"PRN\054123456789"
.facebook.com	TRUE	/	TRUE	1893456000	c_user	987654321
.vimeo.com	TRUE	/	TRUE	1893456000	vimeo_token	vimeo_secret_value
.otherdomain.com	TRUE	/	TRUE	1893456000	foreign_cookie	foreign_value
"#;

    let parser = NetscapeCookieParser::new();
    let parse_res = parser
        .parse(netscape_content, Some(1723700000))
        .expect("Parse Netscape cookies");
    assert_eq!(parse_res.cookies.len(), 9);

    let jar = CookieJar::from_cookies(parse_res.cookies);

    // 1. Scoping para Instagram Web (instagram.com)
    let ig_web_url = "https://www.instagram.com/stories/sampleuser/";
    let ig_web_cookies = jar.matches_url(ig_web_url, Some(1723700000));
    assert_eq!(
        ig_web_cookies.len(),
        5,
        "Apenas os 5 cookies do domínio raiz .instagram.com devem corresponder"
    );
    let ig_names: Vec<&str> = ig_web_cookies.iter().map(|c| c.name.as_str()).collect();
    assert!(ig_names.contains(&"sessionid"));
    assert!(ig_names.contains(&"ds_user_id"));
    assert!(ig_names.contains(&"csrftoken"));
    assert!(ig_names.contains(&"mid"));
    assert!(ig_names.contains(&"ig_did"));
    assert!(!ig_names.contains(&"c_user"));
    assert!(!ig_names.contains(&"vimeo_token"));
    assert!(!ig_names.contains(&"foreign_cookie"));

    // 2. Scoping para API do Instagram (i.instagram.com)
    let ig_api_url = "https://i.instagram.com/api/v1/users/web_profile_info/?username=sampleuser";
    let ig_api_cookies = jar.matches_url(ig_api_url, Some(1723700000));
    assert_eq!(
        ig_api_cookies.len(),
        6,
        "Deve incluir os 5 cookies de .instagram.com + o cookie específico rur de i.instagram.com"
    );
    let api_names: Vec<&str> = ig_api_cookies.iter().map(|c| c.name.as_str()).collect();
    assert!(api_names.contains(&"rur"));
    assert!(api_names.contains(&"sessionid"));

    // 3. Isolamento contra domínios terceiros
    let vimeo_url = "https://vimeo.com/12345678";
    let vimeo_cookies = jar.matches_url(vimeo_url, Some(1723700000));
    assert_eq!(vimeo_cookies.len(), 1);
    assert_eq!(vimeo_cookies[0].name, "vimeo_token");

    let foreign_url = "https://otherdomain.com/feed";
    let foreign_cookies = jar.matches_url(foreign_url, Some(1723700000));
    assert_eq!(foreign_cookies.len(), 1);
    assert_eq!(foreign_cookies[0].name, "foreign_cookie");
}

#[test]
fn test_instagram_url_and_credential_redaction_for_observability() {
    // 1. URLs do Instagram com parâmetros sensíveis de rastreamento e telemetria
    let tracking_url = "https://www.instagram.com/p/C1a2B3c4D5E/?igsh=SECRET_IGSH_TOKEN&utm_source=ig_web_copy_link&igshid=SECRET_IGSHID&fbclid=SECRET_FBCLID#fragment1";
    let sanitized_tracking = sanitize_url_for_tracing(tracking_url);

    assert_eq!(
        sanitized_tracking,
        "https://www.instagram.com/p/C1a2B3c4D5E/"
    );
    assert!(!sanitized_tracking.contains("SECRET_IGSH_TOKEN"));
    assert!(!sanitized_tracking.contains("SECRET_IGSHID"));
    assert!(!sanitized_tracking.contains("SECRET_FBCLID"));
    assert!(!sanitized_tracking.contains("fragment1"));

    // 2. URLs de CDN com tokens de assinatura e expiração
    let cdn_url = "https://scontent.cdninstagram.com/v/t51.2885-15/420123456_1080.jpg?_nc_ht=scontent.cdninstagram.com&oe=1723737600&oh=00_AYB_SECRET_SIG#part1";
    let sanitized_cdn = sanitize_url_for_tracing(cdn_url);

    assert_eq!(
        sanitized_cdn,
        "https://scontent.cdninstagram.com/v/t51.2885-15/420123456_1080.jpg"
    );
    assert!(!sanitized_cdn.contains("00_AYB_SECRET_SIG"));
    assert!(!sanitized_cdn.contains("1723737600"));
    assert!(!sanitized_cdn.contains("part1"));
}

#[test]
fn test_instagram_playability_and_checkpoint_error_matrix() {
    let extractor = InstagramExtractor::new();
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/p/C1a2B3c4D5E/").expect("URL canônica");

    // 1. Checkpoint Required / Desafio de segurança
    let checkpoint_fixture = load_instagram_fixture("error_login_required.json");
    let err_checkpoint = extractor.parse_media_info_response(&checkpoint_fixture, &canonical);
    match err_checkpoint {
        Err(ExtractError::AuthenticationRequired(msg)) => {
            assert!(
                msg.contains("checkpoint") || msg.contains("Autenticação"),
                "Mensagem deve referenciar checkpoint/autenticação: {msg}"
            );
        }
        _ => panic!("Deveria retornar ExtractError::AuthenticationRequired para checkpoint"),
    }

    // 2. Login Required explícito
    let login_json = serde_json::json!({
        "status": "fail",
        "message": "login_required"
    });
    let err_login = extractor.parse_media_info_response(&login_json, &canonical);
    match err_login {
        Err(ExtractError::AuthenticationRequired(msg)) => {
            assert!(msg.contains("Autenticação ou desafio"));
        }
        _ => panic!("Deveria retornar ExtractError::AuthenticationRequired para login_required"),
    }

    // 3. Rate Limit / Throttling
    let rate_json = serde_json::json!({
        "status": "fail",
        "message": "rate limit exceeded, please slow down"
    });
    let err_rate = extractor.parse_media_info_response(&rate_json, &canonical);
    match err_rate {
        Err(ExtractError::Core(core_err)) => {
            assert_eq!(core_err.category, ErrorCategory::RateLimit);
            assert_eq!(core_err.code.as_str(), "INSTAGRAM_RATE_LIMITED");
            assert!(core_err.retryable);
        }
        other => panic!("Deveria retornar RateLimit tipado para rate limit, obtido {other:?}"),
    }

    // 4. Perfil / Post Privado sem autorização de seguidor
    let private_json = serde_json::json!({
        "data": {
            "xdt_api__v1__media__shortcode__web_info": {
                "id": "12345",
                "shortcode": "C1a2B3c4D5E",
                "is_private": true
            }
        },
        "status": "ok"
    });
    let err_private = extractor.parse_media_info_response(&private_json, &canonical);
    match err_private {
        Err(ExtractError::AuthenticationRequired(msg)) => {
            assert!(msg.contains("privado e exige autenticação"));
        }
        _ => panic!("Deveria retornar ExtractError::AuthenticationRequired para post privado"),
    }

    // 5. Post não liberado sem login (pode ser restrito, privado ou removido)
    let not_found_json = serde_json::json!({
        "data": {
            "xdt_api__v1__media__shortcode__web_info": null
        },
        "status": "ok"
    });
    let err_not_found = extractor.parse_media_info_response(&not_found_json, &canonical);
    match err_not_found {
        Err(ExtractError::ExtractionFailed(msg)) => {
            assert!(msg.contains("não liberou este post sem login"));
        }
        _ => panic!("Deveria retornar ExtractError::ExtractionFailed para post não liberado"),
    }

    // 6. Falha Genérica de API
    let generic_error_json = serde_json::json!({
        "status": "fail",
        "message": "temporary internal server error"
    });
    let err_generic = extractor.parse_media_info_response(&generic_error_json, &canonical);
    match err_generic {
        Err(ExtractError::ExtractionFailed(msg)) => {
            assert!(msg.contains("Erro na resposta da API do Instagram"));
        }
        _ => panic!("Deveria retornar ExtractError::ExtractionFailed para erro genérico"),
    }
}

struct HardeningMockHttp {
    get_responses: Mutex<Vec<Result<ExtractorHttpResponse, ExtractError>>>,
    post_responses: Mutex<Vec<Result<ExtractorHttpResponse, ExtractError>>>,
    recorded_gets: Mutex<Vec<ExtractorHttpRequest>>,
    recorded_posts: Mutex<Vec<ExtractorHttpRequest>>,
}

impl HardeningMockHttp {
    fn new() -> Self {
        Self {
            get_responses: Mutex::new(Vec::new()),
            post_responses: Mutex::new(Vec::new()),
            recorded_gets: Mutex::new(Vec::new()),
            recorded_posts: Mutex::new(Vec::new()),
        }
    }

    fn push_get(&self, resp: ExtractorHttpResponse) {
        self.get_responses.lock().unwrap().push(Ok(resp));
    }

    fn push_get_err(&self, err: ExtractError) {
        self.get_responses.lock().unwrap().push(Err(err));
    }

    fn push_post(&self, resp: ExtractorHttpResponse) {
        self.post_responses.lock().unwrap().push(Ok(resp));
    }

    fn push_post_err(&self, err: ExtractError) {
        self.post_responses.lock().unwrap().push(Err(err));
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

    async fn post(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.recorded_posts.lock().unwrap().push(request.clone());
        let mut q = self.post_responses.lock().unwrap();
        if q.is_empty() {
            return Err(ExtractError::ExtractionFailed(format!(
                "POST inesperado para {}",
                request.url
            )));
        }
        q.remove(0)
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
            return None;
        }
        Some(
            matched
                .into_iter()
                .map(|c| format!("{}={}", c.name, c.value))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }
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

#[tokio::test]
async fn test_instagram_user_cookies_merged_override_page_and_scoped() {
    let netscape = r#"# Netscape HTTP Cookie File
.instagram.com	TRUE	/	TRUE	1893456000	sessionid	user_session_secret_001
.instagram.com	TRUE	/	TRUE	1893456000	csrftoken	user_csrf_override_999
.instagram.com	TRUE	/	TRUE	1893456000	mid	user_mid_888
.vimeo.com	TRUE	/	TRUE	1893456000	vimeo_secret	must_not_leak_vimeo
.otherdomain.com	TRUE	/	TRUE	1893456000	foreign_secret	must_not_leak_other
"#;
    let parsed = NetscapeCookieParser::new()
        .parse(netscape, Some(1723700000))
        .expect("Parse cookies");
    let store = ScopedJarStore {
        jar: CookieJar::from_cookies(parsed.cookies),
        now: 1723700000,
    };

    let extractor = InstagramExtractor::try_new().unwrap();
    let url = CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").unwrap();
    let image_fixture =
        fs::read(get_workspace_root().join("fixtures/extractors/instagram/post_single_image.json"))
            .unwrap();

    // 1. Fluxo GraphQL normal: cookies enviados em GET / e POST /api/graphql; usuário vence página inicial.
    let http = HardeningMockHttp::new();
    let mut home_headers = BTreeMap::new();
    home_headers.insert(
        "set-cookie".to_string(),
        "csrftoken=page_csrf_stale; Path=/\nig_did=page_did_kept; Path=/".to_string(),
    );
    http.push_get(mock_resp(
        200,
        "https://www.instagram.com/",
        home_headers.clone(),
        br#"<html><script id="__eqmc">{"l":"lsd_ok"}</script></html>"#.to_vec(),
    ));
    http.push_post(mock_resp(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        image_fixture.clone(),
    ));

    let res = extractor
        .resolve(
            ExtractContext {
                http: &http,
                cookies: &store,
                ..ExtractContext::default()
            },
            url.clone(),
        )
        .await
        .expect("Resolve com cookies do usuário");
    assert_eq!(res.identity.content_id.as_str(), "mf0PAYtPrg");

    {
        let gets = http.recorded_gets.lock().unwrap();
        assert_eq!(gets.len(), 1);
        let home_cookie = gets[0]
            .headers
            .get("cookie")
            .expect("GET / deve levar cookies");
        assert!(home_cookie.contains("sessionid=user_session_secret_001"));
        assert!(home_cookie.contains("csrftoken=user_csrf_override_999"));
        assert!(!home_cookie.contains("must_not_leak_vimeo"));
        assert!(!home_cookie.contains("must_not_leak_other"));

        let posts = http.recorded_posts.lock().unwrap();
        assert_eq!(posts.len(), 1);
        let post_cookie = posts[0]
            .headers
            .get("cookie")
            .expect("POST GraphQL deve levar cookies mesclados");
        assert!(post_cookie.contains("sessionid=user_session_secret_001"));
        assert!(post_cookie.contains("csrftoken=user_csrf_override_999"));
        assert!(!post_cookie.contains("page_csrf_stale"));
        assert!(post_cookie.contains("ig_did=page_did_kept"));
        assert!(!post_cookie.contains("must_not_leak_vimeo"));
        assert!(!post_cookie.contains("must_not_leak_other"));
        assert_eq!(
            posts[0].headers.get("x-csrftoken").map(String::as_str),
            Some("user_csrf_override_999"),
            "Header x-csrftoken deve usar o valor do usuário quando sobreposto"
        );
    }

    // 2. Fallback GET /p/<shortcode>/ também recebe cookies mesclados com precedência do usuário.
    let http_fb = HardeningMockHttp::new();
    http_fb.push_get(mock_resp(
        200,
        "https://www.instagram.com/",
        home_headers,
        b"<html></html>".to_vec(),
    ));
    http_fb.push_post(mock_resp(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        b"<html>not json</html>".to_vec(),
    ));
    let image_val: serde_json::Value = serde_json::from_slice(&image_fixture).unwrap();
    let sjs_payload = serde_json::json!({
        "require": [["ScheduledServerJS", "handle", null, [{
            "__bbox": {
                "require": [["RelayPrefetchedStreamCache", "next", [], ["q", { "__bbox": { "result": image_val } }]]]
            }
        }]]]
    });
    http_fb.push_get(mock_resp(
        200,
        "https://www.instagram.com/p/mf0PAYtPrg/",
        BTreeMap::new(),
        format!(r#"<html><script type="application/json" data-sjs>{sjs_payload}</script></html>"#)
            .into_bytes(),
    ));
    extractor
        .resolve(
            ExtractContext {
                http: &http_fb,
                cookies: &store,
                ..ExtractContext::default()
            },
            url,
        )
        .await
        .expect("Fallback com cookies do usuário");

    let fb_gets = http_fb.recorded_gets.lock().unwrap();
    assert_eq!(fb_gets.len(), 2);
    let fallback_cookie = fb_gets[1]
        .headers
        .get("cookie")
        .expect("Fallback GET deve receber cookies");
    assert!(fallback_cookie.contains("sessionid=user_session_secret_001"));
    assert!(fallback_cookie.contains("csrftoken=user_csrf_override_999"));
    assert!(!fallback_cookie.contains("page_csrf_stale"));
    assert!(fallback_cookie.contains("ig_did=page_did_kept"));
    assert!(!fallback_cookie.contains("must_not_leak_vimeo"));
}

#[tokio::test]
async fn test_instagram_anonymous_without_cookies_unchanged() {
    let extractor = InstagramExtractor::try_new().unwrap();
    let url = CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").unwrap();
    let image_fixture =
        fs::read(get_workspace_root().join("fixtures/extractors/instagram/post_single_image.json"))
            .unwrap();

    let http = HardeningMockHttp::new();
    let mut home_headers = BTreeMap::new();
    home_headers.insert(
        "set-cookie".to_string(),
        "csrftoken=anon_page_csrf; Path=/".to_string(),
    );
    http.push_get(mock_resp(
        200,
        "https://www.instagram.com/",
        home_headers,
        br#"<html><script id="__eqmc">{"l":"anon_lsd"}</script></html>"#.to_vec(),
    ));
    http.push_post(mock_resp(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        image_fixture,
    ));

    extractor
        .resolve(
            ExtractContext {
                http: &http,
                ..ExtractContext::default()
            },
            url,
        )
        .await
        .expect("Modo anônimo sem cookies deve funcionar");

    let gets = http.recorded_gets.lock().unwrap();
    assert!(
        !gets[0].headers.contains_key("cookie"),
        "Sem arquivo de cookies, GET / não deve enviar header cookie"
    );
    let posts = http.recorded_posts.lock().unwrap();
    assert_eq!(
        posts[0].headers.get("cookie").map(String::as_str),
        Some("csrftoken=anon_page_csrf")
    );
    assert_eq!(
        posts[0].headers.get("x-csrftoken").map(String::as_str),
        Some("anon_page_csrf")
    );
}

#[tokio::test]
async fn test_instagram_cookies_never_leak_in_errors() {
    let netscape = r#"# Netscape HTTP Cookie File
.instagram.com	TRUE	/	TRUE	1893456000	sessionid	SUPER_SECRET_SESSION_COOKIE_ABC
.instagram.com	TRUE	/	TRUE	1893456000	csrftoken	SUPER_SECRET_CSRF_XYZ
"#;
    let parsed = NetscapeCookieParser::new()
        .parse(netscape, Some(1723700000))
        .unwrap();
    let store = ScopedJarStore {
        jar: CookieJar::from_cookies(parsed.cookies),
        now: 1723700000,
    };
    let extractor = InstagramExtractor::try_new().unwrap();
    let url = CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").unwrap();

    for (status, final_url, body) in [
        (429u16, "https://www.instagram.com/api/graphql", Vec::new()),
        (
            200u16,
            "https://www.instagram.com/accounts/login/?next=%2Fp%2Fmf0PAYtPrg%2F",
            b"<html></html>".to_vec(),
        ),
        (
            200u16,
            "https://www.instagram.com/challenge/?next=%2Fp%2Fmf0PAYtPrg%2F",
            b"<html></html>".to_vec(),
        ),
        (
            200u16,
            "https://www.instagram.com/api/graphql",
            br#"{"data":{"xig_polaris_media":null}}"#.to_vec(),
        ),
    ] {
        let http = HardeningMockHttp::new();
        http.push_get(mock_resp(
            200,
            "https://www.instagram.com/",
            BTreeMap::new(),
            b"<html></html>".to_vec(),
        ));
        http.push_post(mock_resp(status, final_url, BTreeMap::new(), body));
        let err = extractor
            .resolve(
                ExtractContext {
                    http: &http,
                    cookies: &store,
                    ..ExtractContext::default()
                },
                url.clone(),
            )
            .await
            .expect_err("Deve retornar erro");
        let err_msg = err.to_string();
        let savor_msg = SavorError::from(err).to_string();
        assert!(!err_msg.contains("SUPER_SECRET_SESSION_COOKIE_ABC"));
        assert!(!err_msg.contains("SUPER_SECRET_CSRF_XYZ"));
        assert!(!savor_msg.contains("SUPER_SECRET_SESSION_COOKIE_ABC"));
        assert!(!savor_msg.contains("SUPER_SECRET_CSRF_XYZ"));
    }
}

#[tokio::test]
async fn test_instagram_full_error_matrix_and_challenge_redirect() {
    let extractor = InstagramExtractor::try_new().unwrap();
    let post_url = CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").unwrap();

    // 1. 429 -> rate limit tipado
    let http_429 = HardeningMockHttp::new();
    http_429.push_get(mock_resp(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    http_429.push_post(mock_resp(
        429,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        Vec::new(),
    ));
    let err_429 = extractor
        .resolve(
            ExtractContext {
                http: &http_429,
                ..ExtractContext::default()
            },
            post_url.clone(),
        )
        .await
        .expect_err("429");
    match err_429 {
        ExtractError::Core(e) => {
            assert_eq!(e.category, ErrorCategory::RateLimit);
            assert_eq!(e.code.as_str(), "INSTAGRAM_RATE_LIMITED");
            assert!(e.retryable);
        }
        other => panic!("Esperado RateLimit, obtido {other:?}"),
    }

    // 2. Redirecionamento para /accounts/login -> exige login (limite anônimo)
    let http_login = HardeningMockHttp::new();
    http_login.push_get(mock_resp(
        200,
        "https://www.instagram.com/accounts/login/?next=%2F",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    let err_login = extractor
        .resolve(
            ExtractContext {
                http: &http_login,
                ..ExtractContext::default()
            },
            post_url.clone(),
        )
        .await
        .expect_err("redirect login");
    assert!(matches!(err_login, ExtractError::AuthenticationRequired(_)));
    assert_eq!(SavorError::from(err_login).category, ErrorCategory::Auth);

    // 3. Redirecionamento para /challenge/ (checkpoint) -> erro tipado próprio com mensagem clara
    for challenge_stage in ["home", "graphql", "fallback"] {
        let http_chal = HardeningMockHttp::new();
        if challenge_stage == "home" {
            http_chal.push_get(mock_resp(
                200,
                "https://www.instagram.com/challenge/?next=%2F",
                BTreeMap::new(),
                b"<html></html>".to_vec(),
            ));
        } else {
            http_chal.push_get(mock_resp(
                200,
                "https://www.instagram.com/",
                BTreeMap::new(),
                b"<html></html>".to_vec(),
            ));
            if challenge_stage == "graphql" {
                http_chal.push_post(mock_resp(
                    200,
                    "https://www.instagram.com/challenge/12345/",
                    BTreeMap::new(),
                    b"<html></html>".to_vec(),
                ));
            } else {
                http_chal.push_post(mock_resp(
                    200,
                    "https://www.instagram.com/api/graphql",
                    BTreeMap::new(),
                    b"<html></html>".to_vec(),
                ));
                http_chal.push_get(mock_resp(
                    200,
                    "https://www.instagram.com/challenge/?next=%2Fp%2Fmf0PAYtPrg%2F",
                    BTreeMap::new(),
                    b"<html></html>".to_vec(),
                ));
            }
        }
        let err_chal = extractor
            .resolve(
                ExtractContext {
                    http: &http_chal,
                    ..ExtractContext::default()
                },
                post_url.clone(),
            )
            .await
            .expect_err("redirect /challenge/");
        match err_chal {
            ExtractError::Core(e) => {
                assert_eq!(e.category, ErrorCategory::Auth);
                assert_eq!(e.code.as_str(), "INSTAGRAM_CHECKPOINT_REQUIRED");
                assert!(e.user_message.contains("checkpoint"));
                assert!(e.user_message.contains("/challenge/"));
            }
            other => panic!("Esperado Core(INSTAGRAM_CHECKPOINT_REQUIRED) em {challenge_stage}, obtido {other:?}"),
        }
    }

    // 4. Acesso anônimo negado sem 404 -> "não liberou este post sem login"
    let http_denied = HardeningMockHttp::new();
    http_denied.push_get(mock_resp(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    http_denied.push_post(mock_resp(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        br#"{"data":{"xig_polaris_media":null}}"#.to_vec(),
    ));
    let err_denied = extractor
        .resolve(
            ExtractContext {
                http: &http_denied,
                ..ExtractContext::default()
            },
            post_url.clone(),
        )
        .await
        .expect_err("acesso anônimo negado");
    match err_denied {
        ExtractError::ExtractionFailed(msg) => {
            assert!(msg.contains("não liberou este post sem login"));
        }
        other => panic!("Esperado ExtractionFailed, obtido {other:?}"),
    }

    // 5. 404 -> removido
    let http_404 = HardeningMockHttp::new();
    http_404.push_get(mock_resp(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    http_404.push_post(mock_resp(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    http_404.push_get(mock_resp(
        404,
        post_url.as_str(),
        BTreeMap::new(),
        b"Not Found".to_vec(),
    ));
    let err_404 = extractor
        .resolve(
            ExtractContext {
                http: &http_404,
                ..ExtractContext::default()
            },
            post_url,
        )
        .await
        .expect_err("404 removido");
    match err_404 {
        ExtractError::ExtractionFailed(msg) => assert!(msg.contains("removido")),
        other => panic!("Esperado ExtractionFailed (removido), obtido {other:?}"),
    }

    // 6. DRM no MPD -> DrmProtected
    let drm_payload = serde_json::json!({
        "data": {
            "xig_polaris_media": {
                "if_not_gated_logged_out": {
                    "code": "DgLBIFYxY4O",
                    "media_type": 2,
                    "has_audio": false,
                    "video_dash_manifest": r#"<?xml version="1.0"?><MPD type="static"><Period id="0"><AdaptationSet id="0" contentType="video"><ContentProtection schemeIdUri="urn:uuid:edef8ba7-79a6-4ace-a3c8-27dcd51d21ed"/><Representation id="v1" bandwidth="1500000" mimeType="video/mp4" width="720" height="1280"><BaseURL>https://cdn.example.com/v.mp4</BaseURL></Representation></AdaptationSet></Period></MPD>"#
                }
            }
        }
    });
    let reel_url = CanonicalUrl::parse("https://www.instagram.com/reel/DgLBIFYxY4O/").unwrap();
    let err_drm = extractor
        .parse_media_info_response(&drm_payload, &reel_url)
        .expect_err("DRM no MPD");
    assert!(matches!(err_drm, ExtractError::DrmProtected(_)));
    assert_eq!(SavorError::from(err_drm).category, ErrorCategory::Drm);

    // 7. Story / destaque / perfil -> exige login
    for raw in [
        "https://www.instagram.com/stories/instagram/",
        "https://www.instagram.com/stories/highlights/17923456789012345/",
        "https://www.instagram.com/instagram/",
    ] {
        let u = CanonicalUrl::parse(raw).unwrap();
        let err = extractor
            .resolve(ExtractContext::default(), u)
            .await
            .expect_err("story/destaque/perfil");
        assert!(matches!(err, ExtractError::AuthenticationRequired(_)));
        assert_eq!(SavorError::from(err).category, ErrorCategory::Auth);
    }
}

fn build_scoped_store(netscape: &str) -> ScopedJarStore {
    let parsed = NetscapeCookieParser::new()
        .parse(netscape, Some(1723700000))
        .expect("Parse cookies");
    ScopedJarStore {
        jar: CookieJar::from_cookies(parsed.cookies),
        now: 1723700000,
    }
}

#[tokio::test]
async fn test_instagram_expired_sessionid_redirect_limit_retries_without_sessionid_and_warns() {
    let secret_session = "sessao_falsa_vencida_123";
    let netscape = format!(
        "# Netscape HTTP Cookie File\n\
         .instagram.com\tTRUE\t/\tTRUE\t1893456000\tsessionid\t{secret_session}\n\
         .instagram.com\tTRUE\t/\tTRUE\t1893456000\tcsrftoken\tuser_csrf_kept\n\
         .instagram.com\tTRUE\t/\tTRUE\t1893456000\tmid\tuser_mid_kept\n\
         .instagram.com\tTRUE\t/\tTRUE\t1893456000\tds_user_id\t123456789\n"
    );
    let store = build_scoped_store(&netscape);
    let extractor = InstagramExtractor::try_new().unwrap();
    let url = CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").unwrap();
    let image_fixture =
        fs::read(get_workspace_root().join("fixtures/extractors/instagram/post_single_image.json"))
            .unwrap();

    // Cenário 1: REDIRECT_LIMIT na home -> 2º pedido SEM sessionid (mantendo demais cookies) -> sucesso com aviso.
    let http = HardeningMockHttp::new();
    http.push_get_err(ExtractError::Core(SavorError::network(
        "REDIRECT_LIMIT",
        "Too many redirects",
    )));
    http.push_get(mock_resp(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        br#"<html><script id="__eqmc">{"l":"lsd_anon"}</script></html>"#.to_vec(),
    ));
    http.push_post(mock_resp(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        image_fixture.clone(),
    ));

    let resource = extractor
        .resolve(
            ExtractContext {
                http: &http,
                cookies: &store,
                ..ExtractContext::default()
            },
            url.clone(),
        )
        .await
        .expect("Deve recuperar sem login após REDIRECT_LIMIT");

    assert_eq!(resource.identity.content_id.as_str(), "mf0PAYtPrg");
    assert_eq!(
        resource
            .extra_metadata
            .get(savor_extractors::instagram::COOKIES_EXPIRED_WARNING_KEY)
            .and_then(|v| v.as_str()),
        Some("os cookies do Instagram não valem mais (sessão vencida); baixado sem login. Exporte os cookies de novo.")
    );
    assert!(!resource.extra_metadata.to_string().contains(secret_session));

    {
        let gets = http.recorded_gets.lock().unwrap();
        assert_eq!(gets.len(), 2);
        assert!(gets[0]
            .headers
            .get("cookie")
            .unwrap()
            .contains(&format!("sessionid={secret_session}")));
        let retry_get_cookie = gets[1]
            .headers
            .get("cookie")
            .expect("2º GET deve manter demais cookies do usuário");
        assert!(!retry_get_cookie.contains("sessionid="));
        assert!(!retry_get_cookie.contains(secret_session));
        assert!(retry_get_cookie.contains("csrftoken=user_csrf_kept"));
        assert!(retry_get_cookie.contains("mid=user_mid_kept"));
        assert!(retry_get_cookie.contains("ds_user_id=123456789"));

        let posts = http.recorded_posts.lock().unwrap();
        assert_eq!(posts.len(), 1);
        let retry_post_cookie = posts[0]
            .headers
            .get("cookie")
            .expect("POST retry deve manter demais cookies do usuário");
        assert!(!retry_post_cookie.contains("sessionid="));
        assert!(!retry_post_cookie.contains(secret_session));
        assert!(retry_post_cookie.contains("csrftoken=user_csrf_kept"));
        assert!(retry_post_cookie.contains("mid=user_mid_kept"));
        assert!(retry_post_cookie.contains("ds_user_id=123456789"));
        assert_eq!(
            posts[0].headers.get("x-csrftoken").map(String::as_str),
            Some("user_csrf_kept")
        );
    }

    // Cenário 2: redirecionamento para /accounts/login com sessionid -> retry sem sessionid -> sucesso com aviso.
    let http_login = HardeningMockHttp::new();
    http_login.push_get(mock_resp(
        200,
        "https://www.instagram.com/accounts/login/?next=%2F",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    http_login.push_get(mock_resp(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        br#"<html><script id="__eqmc">{"l":"lsd_anon"}</script></html>"#.to_vec(),
    ));
    http_login.push_post(mock_resp(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        image_fixture,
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
        .expect("Deve recuperar sem login após redirect para /accounts/login");
    assert_eq!(
        res_login
            .extra_metadata
            .get(savor_extractors::instagram::COOKIES_EXPIRED_WARNING_KEY)
            .and_then(|v| v.as_str()),
        Some("os cookies do Instagram não valem mais (sessão vencida); baixado sem login. Exporte os cookies de novo.")
    );
    {
        let gets_login = http_login.recorded_gets.lock().unwrap();
        assert_eq!(gets_login.len(), 2);
        assert!(!gets_login[1]
            .headers
            .get("cookie")
            .unwrap()
            .contains("sessionid="));
    }

    // Cenário 3: REDIRECT_LIMIT no POST /api/graphql -> retry sem sessionid -> sucesso com aviso.
    let http_gql_loop = HardeningMockHttp::new();
    http_gql_loop.push_get(mock_resp(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        br#"<html><script id="__eqmc">{"l":"lsd_1"}</script></html>"#.to_vec(),
    ));
    http_gql_loop.push_post_err(ExtractError::Core(SavorError::network(
        "REDIRECT_LIMIT",
        "Too many redirects",
    )));
    http_gql_loop.push_get(mock_resp(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        br#"<html><script id="__eqmc">{"l":"lsd_2"}</script></html>"#.to_vec(),
    ));
    http_gql_loop.push_post(mock_resp(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        fs::read(get_workspace_root().join("fixtures/extractors/instagram/post_single_image.json"))
            .unwrap(),
    ));
    let res_gql_loop = extractor
        .resolve(
            ExtractContext {
                http: &http_gql_loop,
                cookies: &store,
                ..ExtractContext::default()
            },
            url,
        )
        .await
        .expect("Deve recuperar sem login após REDIRECT_LIMIT no GraphQL");
    assert_eq!(
        res_gql_loop
            .extra_metadata
            .get(savor_extractors::instagram::COOKIES_EXPIRED_WARNING_KEY)
            .and_then(|v| v.as_str()),
        Some("os cookies do Instagram não valem mais (sessão vencida); baixado sem login. Exporte os cookies de novo.")
    );
}

#[tokio::test]
async fn test_instagram_expired_sessionid_fails_with_auth_code_4_when_anon_also_fails_and_no_leak()
{
    let secret_session = "SESSAO_SECRETA_UNICA_NAO_VAZAR_777";
    let netscape = format!(
        "# Netscape HTTP Cookie File\n\
         .instagram.com\tTRUE\t/\tTRUE\t1893456000\tsessionid\t{secret_session}\n\
         .instagram.com\tTRUE\t/\tTRUE\t1893456000\tcsrftoken\tcsrf_nao_vazar_999\n"
    );
    let store = build_scoped_store(&netscape);
    let extractor = InstagramExtractor::try_new().unwrap();
    let expected_msg = "os cookies do Instagram não valem mais (sessão vencida); exporte de novo";

    // 1. Post restrito: 1ª tentativa dá REDIRECT_LIMIT; 2ª sem login dá xig_polaris_media: null -> Auth (código 4).
    let post_url = CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").unwrap();
    let http_post = HardeningMockHttp::new();
    http_post.push_get_err(ExtractError::Core(SavorError::network(
        "REDIRECT_LIMIT",
        "Too many redirects",
    )));
    http_post.push_get(mock_resp(
        200,
        "https://www.instagram.com/",
        BTreeMap::new(),
        b"<html></html>".to_vec(),
    ));
    http_post.push_post(mock_resp(
        200,
        "https://www.instagram.com/api/graphql",
        BTreeMap::new(),
        br#"{"data":{"xig_polaris_media":null}}"#.to_vec(),
    ));

    let err_post = extractor
        .resolve(
            ExtractContext {
                http: &http_post,
                cookies: &store,
                ..ExtractContext::default()
            },
            post_url,
        )
        .await
        .expect_err("Deve falhar com AuthenticationRequired quando anônimo também falha");
    match &err_post {
        ExtractError::AuthenticationRequired(msg) => assert_eq!(msg, expected_msg),
        other => panic!("Esperado AuthenticationRequired, obtido {other:?}"),
    }
    let err_post_text = err_post.to_string();
    let savor_post = SavorError::from(err_post);
    assert_eq!(savor_post.category, ErrorCategory::Auth);
    assert!(savor_post.to_string().contains(expected_msg));
    assert!(!err_post_text.contains(secret_session));
    assert!(!savor_post.to_string().contains(secret_session));

    // 2. Story e perfil com sessionid vencido -> Auth (código 4) com mensagem de cookies vencidos e sem vazamento.
    for raw in [
        "https://www.instagram.com/stories/instagram/",
        "https://www.instagram.com/instagram/",
    ] {
        let http_restricted = HardeningMockHttp::new();
        http_restricted.push_get_err(ExtractError::Core(SavorError::network(
            "REDIRECT_LIMIT",
            "Too many redirects",
        )));
        let u = CanonicalUrl::parse(raw).unwrap();
        let err = extractor
            .resolve(
                ExtractContext {
                    http: &http_restricted,
                    cookies: &store,
                    ..ExtractContext::default()
                },
                u,
            )
            .await
            .expect_err("Story/perfil com sessionid vencido deve recusar");
        match &err {
            ExtractError::AuthenticationRequired(msg) => assert_eq!(msg, expected_msg),
            other => panic!("Esperado AuthenticationRequired para {raw}, obtido {other:?}"),
        }
        let savor_err = SavorError::from(err);
        assert_eq!(savor_err.category, ErrorCategory::Auth);
        assert!(savor_err.to_string().contains(expected_msg));
        assert!(!savor_err.to_string().contains(secret_session));
    }
}
