#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de hardening, autenticação Netscape, scoping de cookies, resiliência e canaries do YouTube (S0157).

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use savor_auth::netscape::NetscapeCookieParser;
use savor_auth::CookieJar;
use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::media::{DrmType, ResourceAvailability};
use savor_domain::observability::sanitize_url_for_tracing;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse, MatchScore,
};
use savor_extractors::youtube::YouTubeUrlType;
use savor_extractors::YouTubeExtractor;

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

fn load_youtube_fixture(filename: &str) -> serde_json::Value {
    let root = get_workspace_root();
    let fixture_path = root
        .join("fixtures")
        .join("extractors")
        .join("youtube")
        .join(filename);
    assert!(
        fixture_path.exists(),
        "Fixture {filename} não encontrada em {fixture_path:?}"
    );
    let content = fs::read_to_string(&fixture_path).expect("Ler fixture");
    serde_json::from_str(&content).expect("Parse JSON da fixture")
}

#[test]
fn test_youtube_cookie_scoping_and_netscape_isolation() {
    let netscape_content = r#"# Netscape HTTP Cookie File
.youtube.com	TRUE	/	TRUE	1893456000	SID	youtube_sid_secret_value
.youtube.com	TRUE	/	TRUE	1893456000	HSID	youtube_hsid_secret_value
.youtube.com	TRUE	/	TRUE	1893456000	SSID	youtube_ssid_secret_value
.youtube.com	TRUE	/	TRUE	1893456000	LOGIN_INFO	youtube_login_info_token
.google.com	TRUE	/	TRUE	1893456000	__Secure-3PSID	google_3psid_value
.vimeo.com	TRUE	/	TRUE	1893456000	vimeo_token	vimeo_secret_value
.otherdomain.com	TRUE	/	TRUE	1893456000	foreign_cookie	foreign_value
"#;

    let parser = NetscapeCookieParser::new();
    let parse_res = parser
        .parse(netscape_content, Some(1723700000))
        .expect("Parse Netscape cookies");
    assert_eq!(parse_res.cookies.len(), 7);

    let jar = CookieJar::from_cookies(parse_res.cookies);

    // 1. Scoping para YouTube
    let yt_url = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
    let yt_cookies = jar.matches_url(yt_url, Some(1723700000));
    assert_eq!(
        yt_cookies.len(),
        4,
        "Apenas os 4 cookies do YouTube devem corresponder"
    );
    let yt_names: Vec<&str> = yt_cookies.iter().map(|c| c.name.as_str()).collect();
    assert!(yt_names.contains(&"SID"));
    assert!(yt_names.contains(&"HSID"));
    assert!(yt_names.contains(&"SSID"));
    assert!(yt_names.contains(&"LOGIN_INFO"));
    assert!(!yt_names.contains(&"vimeo_token"));
    assert!(!yt_names.contains(&"foreign_cookie"));

    // 2. Scoping para Google (endpoint Innertube /youtubei/)
    let google_url = "https://www.google.com/youtubei/v1/player";
    let google_cookies = jar.matches_url(google_url, Some(1723700000));
    assert_eq!(google_cookies.len(), 1);
    assert_eq!(google_cookies[0].name, "__Secure-3PSID");

    // 3. Isolamento contra domínios terceiros
    let vimeo_url = "https://vimeo.com/12345678";
    let vimeo_cookies = jar.matches_url(vimeo_url, Some(1723700000));
    assert_eq!(vimeo_cookies.len(), 1);
    assert_eq!(vimeo_cookies[0].name, "vimeo_token");
}

#[test]
fn test_youtube_url_and_credential_redaction_for_observability() {
    // URLs do YouTube com tokens sensíveis, expire e assinaturas
    let sensitive_url = "https://rr1---sn-4g5ednls.googlevideo.com/videoplayback?expire=1723737600&id=dQw4w9WgXcQ&itag=137&signature=SECRET_SIGNATURE_DATA&key=yt8#fragment1";
    let sanitized = sanitize_url_for_tracing(sensitive_url);

    assert_eq!(
        sanitized,
        "https://rr1---sn-4g5ednls.googlevideo.com/videoplayback"
    );
    assert!(!sanitized.contains("SECRET_SIGNATURE_DATA"));
    assert!(!sanitized.contains("1723737600"));
    assert!(!sanitized.contains("fragment1"));
}

#[test]
fn test_youtube_playability_error_matrix_hardening() {
    let extractor = YouTubeExtractor::new();
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=testvideo123").expect("URL canônica");

    // 1. Age-Gate
    let age_gate_json = serde_json::json!({
        "playabilityStatus": {
            "status": "LOGIN_REQUIRED",
            "reason": "Sign in to confirm your age"
        },
        "videoDetails": { "videoId": "testvideo123", "title": "Age Restricted Content" }
    });
    let err_age = extractor.parse_player_response(&age_gate_json, &canonical);
    match err_age {
        Err(ExtractError::AuthenticationRequired(msg)) => {
            assert!(msg.contains("Restrição de idade (Age-Gate)"));
        }
        _ => panic!("Deveria retornar ExtractError::AuthenticationRequired para Age-Gate"),
    }

    // 2. Members-Only
    let member_json = serde_json::json!({
        "playabilityStatus": {
            "status": "LOGIN_REQUIRED",
            "reason": "Join this channel to get access to members-only content"
        },
        "videoDetails": { "videoId": "testvideo123", "title": "Exclusive Video" }
    });
    let err_member = extractor.parse_player_response(&member_json, &canonical);
    match err_member {
        Err(ExtractError::AuthenticationRequired(msg)) => {
            assert!(msg.contains("membros do canal"));
        }
        _ => panic!("Deveria retornar ExtractError::AuthenticationRequired para Members-Only"),
    }

    // 3. Rate-Limit / Anti-Bot Challenge
    let bot_json = serde_json::json!({
        "playabilityStatus": {
            "status": "UNPLAYABLE",
            "reason": "Sign in to confirm you're not a bot"
        },
        "videoDetails": { "videoId": "testvideo123", "title": "Challenge" }
    });
    let err_bot = extractor.parse_player_response(&bot_json, &canonical);
    match err_bot {
        Err(ExtractError::ExtractionFailed(msg)) => {
            assert!(msg.contains("Rate limit / Desafio anti-bot"));
        }
        _ => panic!("Deveria retornar ExtractError::ExtractionFailed para Anti-Bot"),
    }

    // 4. Geo-Blocked
    let geo_json = serde_json::json!({
        "playabilityStatus": {
            "status": "UNPLAYABLE",
            "reason": "The uploader has not made this video available in your country"
        },
        "videoDetails": { "videoId": "testvideo123", "title": "Geo Blocked" }
    });
    let err_geo = extractor.parse_player_response(&geo_json, &canonical);
    match err_geo {
        Err(ExtractError::ExtractionFailed(msg)) => {
            assert!(msg.contains("Bloqueio geográfico"));
        }
        _ => panic!("Deveria retornar ExtractError::ExtractionFailed para Geo-Block"),
    }

    // 5. Video Deleted / Not Found
    let deleted_json = serde_json::json!({
        "playabilityStatus": {
            "status": "ERROR",
            "reason": "This video has been removed by the uploader"
        },
        "videoDetails": { "videoId": "testvideo123", "title": "Deleted" }
    });
    let err_del = extractor.parse_player_response(&deleted_json, &canonical);
    match err_del {
        Err(ExtractError::ExtractionFailed(msg)) => {
            assert!(msg.contains("Vídeo não encontrado ou excluído"));
        }
        _ => panic!("Deveria retornar ExtractError::ExtractionFailed para Vídeo Deletado"),
    }

    // 6. DRM Widevine
    let drm_json = load_youtube_fixture("player_drm_protected.json");
    let res_drm = extractor
        .parse_player_response(&drm_json, &canonical)
        .expect("Parsing de payload com DRM");
    assert!(res_drm.drm.is_protected);
    assert_eq!(res_drm.drm.drm_type, DrmType::Widevine);
    assert!(matches!(
        res_drm.availability,
        ResourceAvailability::Unavailable(_)
    ));
}

/// Teste Canary Online isolado (ignorado por padrão para não depender de rede em CI).
/// Executável sob demanda via: `cargo test --test youtube_hardening_test -- --ignored test_youtube_online_canary_smoke`
#[tokio::test]
#[ignore]
async fn test_youtube_online_canary_smoke() {
    let extractor = YouTubeExtractor::try_new().expect("Criar YouTubeExtractor");
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=jNQXAC9IVRw").expect("URL canônica");

    assert_eq!(extractor.matches(&canonical), MatchScore::Exact(100));

    let resource = savor_core::resolve_resource(&canonical, &savor_config::Config::default())
        .await
        .expect("Resolução de canary online do YouTube");

    assert_eq!(resource.identity.platform_id.as_str(), "youtube");
    assert_eq!(resource.identity.content_id.as_str(), "jNQXAC9IVRw");
    assert!(
        !resource.formats.is_empty(),
        "Formatos devem estar presentes"
    );
}

struct StatusHttp {
    status_code: u16,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for StatusHttp {
    async fn post(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        Ok(ExtractorHttpResponse {
            status_code: self.status_code,
            headers: Default::default(),
            body: Vec::new(),
            final_url: request.url,
        })
    }
}

struct RecordingCookieHttp {
    body: Vec<u8>,
    captured_cookie_headers: Mutex<Vec<Option<String>>>,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for RecordingCookieHttp {
    async fn post(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.captured_cookie_headers
            .lock()
            .unwrap()
            .push(request.headers.get("cookie").cloned());
        Ok(ExtractorHttpResponse {
            status_code: 200,
            headers: Default::default(),
            body: self.body.clone(),
            final_url: request.url,
        })
    }
}

struct JarCookieStore {
    jar: CookieJar,
    now: i64,
}

impl ExtractorCookieStore for JarCookieStore {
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

#[tokio::test]
async fn test_youtube_http_429_rate_limit_propagation() {
    let extractor = YouTubeExtractor::try_new().expect("Criar YouTubeExtractor");
    let http = StatusHttp { status_code: 429 };
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=jNQXAC9IVRw").expect("URL canônica");

    let err = extractor
        .resolve(ctx, canonical)
        .await
        .expect_err("HTTP 429 deve retornar erro de rate limit");

    match err {
        ExtractError::Core(core_err) => {
            assert_eq!(core_err.category, ErrorCategory::RateLimit);
            assert!(core_err.retryable, "RateLimit deve ser retryable");
            assert_eq!(core_err.code.as_str(), "YOUTUBE_RATE_LIMITED");
        }
        other => panic!("Esperado ExtractError::Core(RateLimit), obtido: {other:?}"),
    }
}

#[tokio::test]
async fn test_youtube_netscape_cookies_sent_only_for_scoped_domains() {
    let netscape_content = r#"# Netscape HTTP Cookie File
.youtube.com	TRUE	/	TRUE	1893456000	SID	yt_sid_token
.youtube.com	TRUE	/	TRUE	1893456000	LOGIN_INFO	yt_login_token
.vimeo.com	TRUE	/	TRUE	1893456000	vimeo_secret	must_not_leak
"#;
    let parsed = NetscapeCookieParser::new()
        .parse(netscape_content, Some(1723700000))
        .expect("Parse Netscape cookies");
    let cookie_store = JarCookieStore {
        jar: CookieJar::from_cookies(parsed.cookies),
        now: 1723700000,
    };

    let body = fs::read(
        get_workspace_root().join("fixtures/extractors/youtube/player_innertube_real.json"),
    )
    .expect("Ler fixture real Innertube");
    let http = RecordingCookieHttp {
        body: body.clone(),
        captured_cookie_headers: Mutex::new(Vec::new()),
    };
    let extractor = YouTubeExtractor::try_new().expect("Criar YouTubeExtractor");
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=jNQXAC9IVRw").expect("URL canônica");

    // 1. Com Netscape CookieJar: envia apenas cookies do domínio .youtube.com
    let ctx_auth = ExtractContext {
        http: &http,
        cookies: &cookie_store,
        ..ExtractContext::default()
    };
    extractor
        .resolve(ctx_auth, canonical.clone())
        .await
        .expect("Resolução com cookies");

    // 2. Em modo anônimo (default): não envia nenhum cabeçalho Cookie
    let ctx_anon = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };
    extractor
        .resolve(ctx_anon, canonical)
        .await
        .expect("Resolução anônima");

    let captured = http.captured_cookie_headers.lock().unwrap();
    assert_eq!(captured.len(), 2);
    let auth_header = captured[0]
        .as_deref()
        .expect("Cabeçalho Cookie deve estar presente no modo autenticado");
    assert!(auth_header.contains("SID=yt_sid_token"));
    assert!(auth_header.contains("LOGIN_INFO=yt_login_token"));
    assert!(
        !auth_header.contains("vimeo_secret") && !auth_header.contains("must_not_leak"),
        "Cookies de outros domínios jamais podem vazar para o YouTube"
    );
    assert!(
        captured[1].is_none(),
        "Modo anônimo não deve enviar cabeçalho Cookie"
    );
}

#[test]
fn test_youtube_url_fragment_sanitization() {
    let cases = [
        (
            "https://www.youtube.com/watch?v=jNQXAC9IVRw#t=10",
            YouTubeUrlType::Video("jNQXAC9IVRw".to_string()),
        ),
        (
            "https://youtu.be/jNQXAC9IVRw#t=5",
            YouTubeUrlType::Video("jNQXAC9IVRw".to_string()),
        ),
        (
            "https://www.youtube.com/shorts/jNQXAC9IVRw#share",
            YouTubeUrlType::Shorts("jNQXAC9IVRw".to_string()),
        ),
    ];
    for (url_str, expected) in cases {
        let canonical = CanonicalUrl::parse(url_str).expect("URL válida");
        assert_eq!(
            YouTubeExtractor::parse_url_type(&canonical),
            Some(expected),
            "Falha ao sanitizar fragmento em {url_str}"
        );
    }
}
