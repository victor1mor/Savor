#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator do Vimeo (S0188).
//!
//! As fixtures `fixtures/extractors/vimeo/*` foram gravadas do site real em 30/11/2026 com o
//! User-Agent `Savor/1.0` e enxugadas: a página do player guarda só o `playerConfig` com os
//! campos usados; sem IP, sem token, sem cookie; as assinaturas dos endereços do CDN
//! (`hmac`, `pathsig`, `psid`) foram trocadas por `fixture`. As listas de mídia guardam só os
//! 3 primeiros segmentos. Casos sintéticos são montados no próprio teste e marcados assim.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse, MatchScore,
};
use savor_extractors::vimeo::{VimeoUrlType, COOKIES_EXPIRED_WARNING_KEY};
use savor_extractors::VimeoExtractor;

fn fixture_dir() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("fixtures").exists() {
        if !current.pop() {
            break;
        }
    }
    current.join("fixtures").join("extractors").join("vimeo")
}

fn load(file: &str) -> String {
    fs::read_to_string(fixture_dir().join(file)).expect("ler fixture")
}

fn config_of(name: &str) -> serde_json::Value {
    VimeoExtractor::player_config_from_html(&load(&format!("{name}_page.html")))
        .expect("playerConfig na fixture")
}

/// Parser offline com a página, a master e a lista de mídia gravadas.
fn parse_fixture(name: &str, hash: Option<&str>) -> Result<ResolvedResource, ExtractError> {
    let config = config_of(name);
    let master_url = VimeoExtractor::hls_master_url(&config).expect("master na config");
    let master = load(&format!("{name}_master.m3u8"));
    let media = load(&format!("{name}_media.m3u8"));
    VimeoExtractor::new().parse_player_config(
        &config,
        hash,
        Some((&master_url, &master)),
        Some(&media),
    )
}

fn video_formats(res: &ResolvedResource) -> Vec<&savor_domain::formats::MediaFormat> {
    res.formats
        .iter()
        .filter(|f| f.media_kind == MediaKind::Video)
        .collect()
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_vimeo_url_routes() {
    let video = |id: &str, hash: Option<&str>| {
        Some(VimeoUrlType::Video {
            id: id.to_string(),
            hash: hash.map(str::to_string),
        })
    };
    let cases: Vec<(&str, Option<VimeoUrlType>)> = vec![
        ("https://vimeo.com/1236237071", video("1236237071", None)),
        (
            "https://www.vimeo.com/1236237071/",
            video("1236237071", None),
        ),
        (
            "https://vimeo.com/392479337/a52724358e",
            video("392479337", Some("a52724358e")),
        ),
        (
            "https://player.vimeo.com/video/392479337?h=a52724358e",
            video("392479337", Some("a52724358e")),
        ),
        (
            "https://player.vimeo.com/video/1236237071",
            video("1236237071", None),
        ),
        (
            "https://vimeo.com/channels/staffpicks/1236237071",
            video("1236237071", None),
        ),
        (
            "https://vimeo.com/groups/travelhd/videos/22439234",
            video("22439234", None),
        ),
        (
            "https://vimeo.com/showcase/3253534/video/119195465",
            video("119195465", None),
        ),
        (
            "https://vimeo.com/album/2632481/video/79010983",
            video("79010983", None),
        ),
        (
            "https://vimeo.com/channels/staffpicks",
            Some(VimeoUrlType::Channel("staffpicks".to_string())),
        ),
        (
            "https://vimeo.com/showcase/3253534",
            Some(VimeoUrlType::Showcase("3253534".to_string())),
        ),
        (
            "https://vimeo.com/groups/travelhd",
            Some(VimeoUrlType::Group("travelhd".to_string())),
        ),
        (
            "https://vimeo.com/event/123456",
            Some(VimeoUrlType::Live("123456".to_string())),
        ),
        (
            "https://vimeo.com/ondemand/filme",
            Some(VimeoUrlType::OnDemand("filme".to_string())),
        ),
        (
            "https://vimeo.com/user15094485",
            Some(VimeoUrlType::User("user15094485".to_string())),
        ),
        ("https://vimeo.com/", None),
        ("https://vimeo.com/settings", None),
        ("https://player.vimeo.com/", None),
        ("https://example.com/1236237071", None),
    ];
    for (raw, expected) in cases {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(
            VimeoExtractor::parse_url_type(&url),
            expected,
            "rota de {raw}"
        );
    }
    assert_eq!(
        VimeoExtractor::player_url("392479337", Some("a52724358e")),
        "https://player.vimeo.com/video/392479337?h=a52724358e"
    );
}

#[test]
fn test_vimeo_matches_and_descriptor() {
    let ext = VimeoExtractor::try_new().unwrap();
    assert_eq!(ext.descriptor().id.as_str(), "vimeo");
    let video = CanonicalUrl::parse("https://vimeo.com/1236237071").unwrap();
    assert_eq!(ext.matches(&video), MatchScore::Exact(100));
    let channel = CanonicalUrl::parse("https://vimeo.com/channels/staffpicks").unwrap();
    assert!(ext.matches(&channel).is_match());
    let other = CanonicalUrl::parse("https://www.youtube.com/watch?v=abc").unwrap();
    assert!(!ext.matches(&other).is_match());
}

// ============================================================================
// Parser com fixtures reais
// ============================================================================

#[test]
fn test_vimeo_public_video_has_separate_hls_video_and_audio() {
    let res = parse_fixture("public", None).unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), "1236237071");
    assert_eq!(res.title, "Dancing on Osees");
    assert_eq!(res.canonical_url.as_str(), "https://vimeo.com/1236237071");
    assert_eq!(res.creator.as_ref().unwrap().name, "Catherine Lepage");
    assert_eq!(res.extra_metadata["duration"], 90.0);
    assert_eq!(res.extra_metadata["unlisted"], false);

    // Maior qualidade primeiro: 1920x1080, só vídeo (o áudio vem numa lista separada).
    let videos = video_formats(&res);
    assert_eq!(videos.len(), 4);
    let best = videos[0];
    let r = best.resolution.unwrap();
    assert_eq!((r.width, r.height), (1920, 1080));
    assert_eq!(best.protocol, Protocol::Hls);
    assert!(best.acodec.is_none(), "vídeo sem áudio embutido");
    assert!(best.vcodec.as_deref().unwrap().starts_with("avc1"));
    assert!(best
        .url
        .as_ref()
        .unwrap()
        .as_str()
        .starts_with("https://vod-adaptive-ak.vimeocdn.com/"));
    assert!(best.url.as_ref().unwrap().as_str().contains("/media.m3u8"));

    let audios: Vec<_> = res
        .formats
        .iter()
        .filter(|f| f.media_kind == MediaKind::Audio)
        .collect();
    assert_eq!(audios.len(), 1);
    assert_eq!(audios[0].protocol, Protocol::Hls);
    assert_eq!(audios[0].ext, "m4a");
    assert!(audios[0]
        .url
        .as_ref()
        .unwrap()
        .as_str()
        .contains("st=audio"));
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
}

#[test]
fn test_vimeo_unlisted_video_with_hash() {
    let res = parse_fixture("unlisted", Some("a52724358e")).unwrap();
    assert_eq!(res.identity.content_id.as_str(), "392479337");
    assert_eq!(
        res.canonical_url.as_str(),
        "https://vimeo.com/392479337/a52724358e"
    );
    assert_eq!(res.extra_metadata["privacy"], "unlisted");
    assert_eq!(res.extra_metadata["unlisted"], true);
    // Este vídeo não tem trilha de áudio (a master só lista vídeo): o melhor vem primeiro.
    let best = video_formats(&res)[0];
    assert_eq!(best.resolution.unwrap().height, 1080);
    assert!(res.formats.iter().all(|f| f.media_kind == MediaKind::Video));
}

#[test]
fn test_vimeo_drm_video_is_refused() {
    // Real: vídeo oficial do Vimeo (76979871), lista de mídia com SAMPLE-AES / FairPlay.
    let err = parse_fixture("drm", None).unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);
}

#[test]
fn test_vimeo_synthetic_session_key_drm_is_refused() {
    // Sintético: DRM declarado na própria master (EXT-X-SESSION-KEY com Widevine).
    let config = config_of("public");
    let master_url = VimeoExtractor::hls_master_url(&config).unwrap();
    let master = format!(
        "#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES,URI=\"data:x\",KEYFORMAT=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\"\n{}",
        load("public_master.m3u8").trim_start_matches("#EXTM3U\n")
    );
    let err = VimeoExtractor::new()
        .parse_player_config(&config, None, Some((&master_url, &master)), None)
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
}

#[test]
fn test_vimeo_aes128_is_not_drm() {
    // Sintético: AES-128 comum (o baixador HLS do Savor decifra) não é DRM.
    let config = config_of("public");
    let master_url = VimeoExtractor::hls_master_url(&config).unwrap();
    let media =
        "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXTINF:6,\nseg.ts\n#EXT-X-ENDLIST\n";
    let res = VimeoExtractor::new()
        .parse_player_config(
            &config,
            None,
            Some((&master_url, &load("public_master.m3u8"))),
            Some(media),
        )
        .unwrap();
    assert!(!res.formats.is_empty());
}

#[test]
fn test_vimeo_password_video_is_auth_required() {
    let err = VimeoExtractor::new()
        .parse_player_config(&config_of("password"), None, None, None)
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("senha")),
        "{err:?}"
    );
    assert_eq!(err.to_savor_error().category, ErrorCategory::Auth);
}

#[test]
fn test_vimeo_synthetic_live_event_is_refused() {
    let mut config = config_of("public");
    config["video"]["live_event"] = serde_json::json!({"status": "started"});
    let err = VimeoExtractor::new()
        .parse_player_config(&config, None, None, None)
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("ao vivo")),
        "{err:?}"
    );
}

#[test]
fn test_vimeo_config_without_media_fails() {
    let mut config = config_of("public");
    config["request"] = serde_json::json!({"files": {"progressive": []}});
    let err = VimeoExtractor::new()
        .parse_player_config(&config, None, None, None)
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
    assert!(VimeoExtractor::player_config_from_html("<html>nada</html>").is_none());
}

// ============================================================================
// Rede (cliente HTTP falso)
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

/// Responde por prefixo de endereço; o que não estiver no mapa volta 404.
struct FakeVimeo {
    routes: Vec<(String, ExtractorHttpResponse)>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeVimeo {
    fn new(routes: Vec<(&str, ExtractorHttpResponse)>) -> Self {
        Self {
            routes: routes
                .into_iter()
                .map(|(p, r)| (p.to_string(), r))
                .collect(),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FakeVimeo {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(Recorded {
            url: request.url.clone(),
            headers: request.headers.clone(),
        });
        let found = self
            .routes
            .iter()
            .find(|(prefix, _)| request.url.starts_with(prefix.as_str()))
            .map(|(_, r)| {
                let mut r = r.clone();
                r.final_url = request.url.clone();
                r
            });
        Ok(found.unwrap_or_else(|| response(404, b"", &[])))
    }
}

struct NoCookies;

impl ExtractorCookieStore for NoCookies {
    fn cookie_header_for_url(&self, _url: &str) -> Option<String> {
        None
    }
}

fn response(status: u16, body: &[u8], headers: &[(&str, &str)]) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        status_code: status,
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
            .collect(),
        body: body.to_vec(),
        final_url: String::new(),
    }
}

const PLAYER: &str = "https://player.vimeo.com/video/1236237071";

/// Cliente falso que separa master e lista de mídia pelo nome do arquivo.
struct FakeVimeoCdn {
    page: ExtractorHttpResponse,
    master: ExtractorHttpResponse,
    media: ExtractorHttpResponse,
    requests: Mutex<Vec<Recorded>>,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FakeVimeoCdn {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(Recorded {
            url: request.url.clone(),
            headers: request.headers.clone(),
        });
        let mut r = if request.url.starts_with("https://player.vimeo.com/") {
            self.page.clone()
        } else if request.url.contains("/playlist.m3u8") {
            self.master.clone()
        } else if request.url.contains("/media.m3u8") {
            self.media.clone()
        } else {
            response(404, b"", &[])
        };
        r.final_url = request.url;
        Ok(r)
    }
}

fn fake_cdn(page: ExtractorHttpResponse) -> FakeVimeoCdn {
    FakeVimeoCdn {
        page,
        master: response(200, load("public_master.m3u8").as_bytes(), &[]),
        media: response(200, load("public_media.m3u8").as_bytes(), &[]),
        requests: Mutex::new(Vec::new()),
    }
}

async fn resolve_url(
    http: &dyn ExtractorHttpClient,
    raw: &str,
) -> Result<ResolvedResource, ExtractError> {
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies: &NoCookies,
        ..ExtractContext::default()
    };
    VimeoExtractor::new()
        .resolve(ctx, CanonicalUrl::parse(raw).unwrap())
        .await
}

#[tokio::test]
async fn test_vimeo_resolve_uses_player_page_then_cdn() {
    let http = fake_cdn(response(200, load("public_page.html").as_bytes(), &[]));
    // vimeo.com/<id> nunca é pedido: o Savor vai direto ao player.
    let res = resolve_url(&http, "https://vimeo.com/1236237071")
        .await
        .unwrap();
    assert_eq!(video_formats(&res)[0].resolution.unwrap().height, 1080);
    let requests = http.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 3, "player + master + 1 lista de mídia");
    assert_eq!(requests[0].url, PLAYER);
    assert!(requests[1].url.contains("/playlist.m3u8"));
    assert!(requests[2].url.contains("/media.m3u8"));
    for req in &requests {
        assert!(!req.url.starts_with("https://vimeo.com/"));
        assert_eq!(
            req.headers.get("user-agent").map(String::as_str),
            Some("Savor/1.0")
        );
        assert!(!req.headers.contains_key("cookie"));
    }
}

#[tokio::test]
async fn test_vimeo_resolve_unlisted_sends_hash_to_player() {
    let http = FakeVimeoCdn {
        page: response(200, load("unlisted_page.html").as_bytes(), &[]),
        master: response(200, load("unlisted_master.m3u8").as_bytes(), &[]),
        media: response(200, load("unlisted_media.m3u8").as_bytes(), &[]),
        requests: Mutex::new(Vec::new()),
    };
    let res = resolve_url(&http, "https://vimeo.com/392479337/a52724358e")
        .await
        .unwrap();
    assert_eq!(res.extra_metadata["unlisted"], true);
    assert_eq!(
        http.requests.lock().unwrap()[0].url,
        "https://player.vimeo.com/video/392479337?h=a52724358e"
    );
}

#[tokio::test]
async fn test_vimeo_resolve_drm_from_real_media_playlist() {
    let http = FakeVimeoCdn {
        page: response(200, load("drm_page.html").as_bytes(), &[]),
        master: response(200, load("drm_master.m3u8").as_bytes(), &[]),
        media: response(200, load("drm_media.m3u8").as_bytes(), &[]),
        requests: Mutex::new(Vec::new()),
    };
    let err = resolve_url(&http, "https://vimeo.com/76979871")
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
}

#[tokio::test]
async fn test_vimeo_password_page_does_not_touch_cdn() {
    let http = fake_cdn(response(200, load("password_page.html").as_bytes(), &[]));
    let err = resolve_url(&http, "https://vimeo.com/68375962")
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::AuthenticationRequired(_)));
    assert_eq!(http.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn test_vimeo_http_error_matrix() {
    // 404 real ("This video does not exist.")
    let http = fake_cdn(response(404, load("not_found_page.html").as_bytes(), &[]));
    let err = resolve_url(&http, "https://vimeo.com/1").await.unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("404")),
        "{err:?}"
    );

    // 403 real: só toca no site que incorpora
    let http = fake_cdn(response(
        403,
        load("embed_restricted_page.html").as_bytes(),
        &[],
    ));
    let err = resolve_url(&http, "https://vimeo.com/581039021/9603038895")
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("ainda não suportado")),
        "{err:?}"
    );

    // 401 real: verificação de conexão que exige navegador (o Savor não contorna)
    let http = fake_cdn(response(
        401,
        load("connection_check_page.html").as_bytes(),
        &[],
    ));
    let err = resolve_url(&http, "https://vimeo.com/859028877")
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.to_string(), "VIMEO_CONNECTION_CHECK");
    assert!(err.user_message.contains("não se passa por navegador"));
    assert_eq!(http.requests.lock().unwrap().len(), 1, "sem nova tentativa");

    // 429 com Retry-After: UM pedido, sem repetição
    let http = fake_cdn(response(429, b"", &[("Retry-After", "30")]));
    let err = resolve_url(&http, "https://vimeo.com/1236237071")
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.to_string(), "VIMEO_RATE_LIMITED");
    assert_eq!(err.category, ErrorCategory::RateLimit);
    assert!(err.user_message.contains("30 segundos"));
    assert_eq!(http.requests.lock().unwrap().len(), 1);

    // 429 com Retry-After estranho: não repete o texto
    let http = fake_cdn(response(429, b"", &[("Retry-After", "<script>")]));
    let err = resolve_url(&http, "https://vimeo.com/1236237071")
        .await
        .unwrap_err()
        .to_savor_error();
    assert!(!err.user_message.contains("<script>"));

    // 5xx
    for status in [500, 503] {
        let http = fake_cdn(response(status, b"", &[]));
        let err = resolve_url(&http, "https://vimeo.com/1236237071")
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(err.code.to_string(), "VIMEO_SERVER_ERROR");
        assert_eq!(err.category, ErrorCategory::Network);
    }

    // outro 4xx e 403 sem texto conhecido
    for status in [400, 403] {
        let http = fake_cdn(response(status, b"<html></html>", &[]));
        let err = resolve_url(&http, "https://vimeo.com/1236237071")
            .await
            .unwrap_err();
        assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
    }

    // 200 sem playerConfig
    let http = fake_cdn(response(200, b"<html>oi</html>", &[]));
    let err = resolve_url(&http, "https://vimeo.com/1236237071")
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");

    // CDN recusa a master
    let mut http = fake_cdn(response(200, load("public_page.html").as_bytes(), &[]));
    http.master = response(403, b"", &[]);
    let err = resolve_url(&http, "https://vimeo.com/1236237071")
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.to_string(), "VIMEO_CDN_ERROR");
}

#[tokio::test]
async fn test_vimeo_refused_routes_do_not_touch_network() {
    for raw in [
        "https://vimeo.com/channels/staffpicks",
        "https://vimeo.com/showcase/3253534",
        "https://vimeo.com/groups/travelhd",
        "https://vimeo.com/event/123456",
        "https://vimeo.com/user15094485",
        "https://vimeo.com/ondemand/filme",
    ] {
        let http = FakeVimeo::new(Vec::new());
        let err = resolve_url(&http, raw).await.unwrap_err();
        assert!(
            matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("ainda não suportado")),
            "{raw}: {err:?}"
        );
        assert_eq!(err.to_savor_error().category, ErrorCategory::Unsupported);
        assert!(http.requests().is_empty(), "{raw} não deve acessar a rede");
    }
}

// ============================================================================
// Cookies (S0189)
// ============================================================================

/// Simula o escopo do arquivo Netscape: só domínios `.vimeo.com` (o CDN é `vimeocdn.com`).
struct VimeoCookies(String);

impl ExtractorCookieStore for VimeoCookies {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        let host = url.split("://").nth(1)?.split(['/', '?']).next()?;
        (host == "vimeo.com" || host.ends_with(".vimeo.com")).then(|| self.0.clone())
    }
}

/// Páginas do player em sequência (uma por pedido); CDN com as fixtures públicas.
struct FakeVimeoSeq {
    pages: Mutex<std::collections::VecDeque<ExtractorHttpResponse>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeVimeoSeq {
    fn new(pages: Vec<ExtractorHttpResponse>) -> Self {
        Self {
            pages: Mutex::new(pages.into()),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn page_requests(&self) -> Vec<Recorded> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.url.starts_with("https://player.vimeo.com/"))
            .cloned()
            .collect()
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FakeVimeoSeq {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(Recorded {
            url: request.url.clone(),
            headers: request.headers.clone(),
        });
        let mut r = if request.url.starts_with("https://player.vimeo.com/") {
            self.pages
                .lock()
                .unwrap()
                .pop_front()
                .expect("pedido à página além do esperado")
        } else if request.url.contains("/playlist.m3u8") {
            response(200, load("public_master.m3u8").as_bytes(), &[])
        } else if request.url.contains("/media.m3u8") {
            response(200, load("public_media.m3u8").as_bytes(), &[])
        } else {
            response(404, b"", &[])
        };
        if r.final_url.is_empty() {
            r.final_url = request.url;
        }
        Ok(r)
    }
}

async fn resolve_with_cookies(
    http: &dyn ExtractorHttpClient,
    cookie: &str,
) -> Result<ResolvedResource, ExtractError> {
    let store = VimeoCookies(cookie.to_string());
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies: &store,
        ..ExtractContext::default()
    };
    VimeoExtractor::new()
        .resolve(
            ctx,
            CanonicalUrl::parse("https://vimeo.com/1236237071").unwrap(),
        )
        .await
}

fn public_page() -> ExtractorHttpResponse {
    response(200, load("public_page.html").as_bytes(), &[])
}

/// Página pública real com `user.logged_in` trocado (sintético: simula sessão aceita).
fn logged_in_page() -> ExtractorHttpResponse {
    let html = load("public_page.html").replace(
        "window.playerConfig = {",
        "window.playerConfig = {\"user\":{\"logged_in\":1},",
    );
    response(200, html.as_bytes(), &[])
}

#[tokio::test]
async fn test_vimeo_cookie_only_on_player_page() {
    let secret = "segredo_vimeo_s0189";
    let http = FakeVimeoSeq::new(vec![logged_in_page()]);
    let res = resolve_with_cookies(&http, &format!("vimeo={secret}; vuid=pl1.2"))
        .await
        .unwrap();
    let requests = http.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 3, "página + master + 1 lista de mídia");
    for req in &requests {
        let cookie = req.headers.get("cookie");
        if req.url.starts_with("https://player.vimeo.com/") {
            assert!(
                cookie.is_some_and(|c| c.contains(secret)),
                "página leva o cookie"
            );
        } else {
            assert!(cookie.is_none(), "cookie vazou para {}", req.url);
        }
    }
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
    assert!(!serde_json::to_string(&res).unwrap().contains(secret));
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
}

#[tokio::test]
async fn test_vimeo_ignored_session_cookie_sets_warning_without_retry() {
    // Medido ao vivo: com sessão inventada o player responde 200 e `logged_in: 0`.
    let http = FakeVimeoSeq::new(vec![public_page()]);
    let res = resolve_with_cookies(&http, "vimeo=inventado_s0189")
        .await
        .unwrap();
    assert!(res.extra_metadata[COOKIES_EXPIRED_WARNING_KEY]
        .as_str()
        .is_some_and(|w| w.contains("Exporte")));
    assert_eq!(http.page_requests().len(), 1, "sem nova tentativa");
}

#[tokio::test]
async fn test_vimeo_cookies_without_session_have_no_warning() {
    // Só cookies que não são a sessão (`vuid`): nada a avisar.
    let http = FakeVimeoSeq::new(vec![public_page()]);
    let res = resolve_with_cookies(&http, "vuid=pl1.2; player=abc")
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
}

#[tokio::test]
async fn test_vimeo_refused_with_cookies_retries_once_without_cookies() {
    let refused = response(403, b"<html>Forbidden</html>", &[]);
    let http = FakeVimeoSeq::new(vec![refused, public_page()]);
    let res = resolve_with_cookies(&http, "vimeo=segredo_vencido_s0189")
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_some());
    let pages = http.page_requests();
    assert_eq!(pages.len(), 2);
    assert!(pages[0].headers.contains_key("cookie"));
    assert!(!pages[1].headers.contains_key("cookie"));
    assert!(!serde_json::to_string(&res)
        .unwrap()
        .contains("segredo_vencido_s0189"));
}

#[tokio::test]
async fn test_vimeo_login_redirect_with_cookies_retries_once() {
    let mut login = response(200, b"<html>login</html>", &[]);
    login.final_url = "https://vimeo.com/log_in?redirect=x".to_string();
    let http = FakeVimeoSeq::new(vec![login, public_page()]);
    let res = resolve_with_cookies(&http, "vimeo=segredo_s0189")
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_some());
    assert_eq!(http.page_requests().len(), 2);
}

#[tokio::test]
async fn test_vimeo_refused_twice_is_auth_required_without_secret() {
    let http = FakeVimeoSeq::new(vec![
        response(401, b"<html></html>", &[]),
        response(401, b"<html></html>", &[]),
    ]);
    let err = resolve_with_cookies(&http, "vimeo=segredo_s0189_nao_vazar")
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("cookies")),
        "{err:?}"
    );
    let savor = err.to_savor_error();
    assert_eq!(savor.category, ErrorCategory::Auth);
    assert!(!savor.to_string().contains("segredo_s0189_nao_vazar"));
    assert_eq!(
        http.page_requests().len(),
        2,
        "no máximo 2 pedidos, sem laço"
    );
}

#[tokio::test]
async fn test_vimeo_connection_check_with_cookies_is_not_retried() {
    // A verificação de conexão não depende de cookie: recusa direto.
    let http = FakeVimeoSeq::new(vec![response(
        401,
        load("connection_check_page.html").as_bytes(),
        &[],
    )]);
    let err = resolve_with_cookies(&http, "vimeo=segredo_s0189")
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.to_string(), "VIMEO_CONNECTION_CHECK");
    assert_eq!(http.page_requests().len(), 1);
}

#[tokio::test]
async fn test_vimeo_not_found_with_cookies_is_not_retried() {
    let http = FakeVimeoSeq::new(vec![response(
        404,
        load("not_found_page.html").as_bytes(),
        &[],
    )]);
    let err = resolve_with_cookies(&http, "vimeo=segredo_s0189")
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("404")));
    assert_eq!(http.page_requests().len(), 1);
}
