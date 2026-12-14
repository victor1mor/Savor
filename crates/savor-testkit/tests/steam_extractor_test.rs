#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator da Steam (S0246).
//!
//! As fixtures `fixtures/extractors/steam/*` foram gravadas do site real em 30/11/2026 com o
//! User-Agent `Savor/1.0`, sem cookie, e enxugadas sem trocar valores: a página da loja guarda só
//! o título, o `data-userinfo` e o carrossel de trailers; as listas de mídia HLS guardam só os 3
//! primeiros segmentos. Não há token, cookie nem assinatura nelas. Casos sintéticos são montados no próprio
//! teste e marcados assim.

use std::collections::{BTreeMap, VecDeque};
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
use savor_extractors::steam::{SteamUrlType, COOKIES_EXPIRED_WARNING_KEY};
use savor_extractors::SteamExtractor;

const TERRARIA: &str = "https://store.steampowered.com/app/105600/";
const SPIDER_MAN: &str = "https://store.steampowered.com/app/1817070/";

fn fixture_dir() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("fixtures").exists() {
        if !current.pop() {
            break;
        }
    }
    current.join("fixtures").join("extractors").join("steam")
}

/// Lê a fixture com fim de linha normalizado (o Git do Windows pode deixar CRLF).
fn load(file: &str) -> String {
    fs::read_to_string(fixture_dir().join(file))
        .expect("ler fixture")
        .replace("\r\n", "\n")
}

/// Parser offline: página da loja gravada + a mesma master/lista de mídia para cada trailer.
fn parse_fixture(page_file: &str, app_id: &str) -> Result<ResolvedResource, ExtractError> {
    let page = SteamExtractor::parse_store_page(&load(page_file)).expect("carrossel na fixture");
    let manifests: Vec<(String, Option<String>)> = page
        .trailers
        .iter()
        .map(|_| (load("hls_master.m3u8"), Some(load("hls_video.m3u8"))))
        .collect();
    SteamExtractor::new().parse_store_resource(app_id, &page, &manifests)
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
fn test_steam_url_routes() {
    let app = |id: &str| Some(SteamUrlType::App(id.to_string()));
    let shared = |id: &str| Some(SteamUrlType::SharedFile(id.to_string()));
    let other = |k: &str| Some(SteamUrlType::Other(k.to_string()));
    let cases: Vec<(&str, Option<SteamUrlType>)> = vec![
        ("https://store.steampowered.com/app/105600", app("105600")),
        ("https://store.steampowered.com/app/105600/", app("105600")),
        (
            "https://store.steampowered.com/app/271590/Grand_Theft_Auto_V/",
            app("271590"),
        ),
        (
            "https://store.steampowered.com/agecheck/app/339800/",
            app("339800"),
        ),
        (
            "https://steamcommunity.com/sharedfiles/filedetails/?id=2717708756",
            shared("2717708756"),
        ),
        (
            "https://steamcommunity.com/sharedfiles/filedetails/2717708756",
            shared("2717708756"),
        ),
        (
            "https://www.steamcommunity.com/workshop/filedetails/?id=3840920871",
            shared("3840920871"),
        ),
        (
            "https://steamcommunity.com/broadcast/watch/76561199073851486",
            Some(SteamUrlType::Broadcast("76561199073851486".to_string())),
        ),
        ("https://store.steampowered.com/sub/54029/", other("sub")),
        (
            "https://store.steampowered.com/bundle/232/",
            other("bundle"),
        ),
        (
            "https://steamcommunity.com/app/105600/videos/",
            other("app"),
        ),
        ("https://steamcommunity.com/id/gabelogannewell", other("id")),
        (
            "https://steamcommunity.com/profiles/76561197960287930/screenshots/",
            other("profiles"),
        ),
        ("https://store.steampowered.com/", None),
        ("https://store.steampowered.com/app/abc/", None),
        ("https://steamcommunity.com/sharedfiles/filedetails/", None),
        ("https://steamcommunity.com/", None),
        ("https://example.com/app/105600", None),
    ];
    for (raw, expected) in cases {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(
            SteamExtractor::parse_url_type(&url),
            expected,
            "rota de {raw}"
        );
    }
    assert_eq!(SteamExtractor::store_url("105600"), TERRARIA);
}

#[test]
fn test_steam_matches_and_descriptor() {
    let ext = SteamExtractor::try_new().unwrap();
    assert_eq!(ext.descriptor().id.as_str(), "steam");
    let hosts: Vec<&str> = ext
        .descriptor()
        .supported_hosts
        .iter()
        .map(|h| h.as_str())
        .collect();
    assert!(hosts.contains(&"store.steampowered.com"));
    assert!(hosts.contains(&"steamcommunity.com"));
    let app = CanonicalUrl::parse(TERRARIA).unwrap();
    assert_eq!(ext.matches(&app), MatchScore::Exact(100));
    let shared =
        CanonicalUrl::parse("https://steamcommunity.com/sharedfiles/filedetails/?id=1").unwrap();
    assert_eq!(ext.matches(&shared), MatchScore::High(90));
    let broadcast = CanonicalUrl::parse("https://steamcommunity.com/broadcast/watch/1").unwrap();
    assert!(ext.matches(&broadcast).is_match());
    for raw in [
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://video.fastly.steamstatic.com/store_trailers/105600/x.m3u8",
        "https://example.com/unsupported",
    ] {
        let other = CanonicalUrl::parse(raw).unwrap();
        assert!(!ext.matches(&other).is_match(), "{raw}");
    }
}

// ============================================================================
// Parser com fixtures reais
// ============================================================================

#[test]
fn test_steam_store_page_reads_trailers_from_carousel() {
    let page = SteamExtractor::parse_store_page(&load("store_terraria_page.html")).unwrap();
    assert_eq!(page.app_name.as_deref(), Some("Terraria"));
    assert!(!page.logged_in);
    let ids: Vec<&str> = page.trailers.iter().map(|t| t.movie_id.as_str()).collect();
    assert_eq!(ids.len(), 5);
    assert_eq!(ids[0], "1114648825");
    assert_eq!(ids[1], "284912");
    let first = &page.trailers[0];
    assert!(first
        .hls_master_url
        .starts_with("https://video.fastly.steamstatic.com/store_trailers/105600/1114648825/"));
    assert!(first.hls_master_url.contains("/hls_264_master.m3u8"));
    assert!(first
        .poster_url
        .as_deref()
        .is_some_and(|p| p.starts_with("https://shared.fastly.steamstatic.com/")));
}

#[test]
fn test_steam_app_with_trailers_is_gallery_with_separate_hls_video_and_audio() {
    let res = parse_fixture("store_terraria_page.html", "105600").unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert_eq!(res.title, "Terraria");
    assert_eq!(res.identity.content_id.as_str(), "105600");
    assert_eq!(res.canonical_url.as_str(), TERRARIA);
    assert!(res.formats.is_empty());
    assert_eq!(res.children.len(), 5);
    assert_eq!(res.extra_metadata["trailers"], 5);

    let child = &res.children[0];
    assert_eq!(child.kind, MediaKind::Video);
    assert_eq!(child.title, "Terraria [Trailer 1]");
    assert_eq!(child.identity.content_id.as_str(), "105600_1114648825");
    assert_eq!(res.children[4].title, "Terraria [Trailer 5]");
    assert_eq!(child.thumbnails.len(), 1);

    // Maior qualidade primeiro: 1920x1080 H.264, só vídeo (o áudio vem numa lista separada).
    let videos = video_formats(child);
    assert_eq!(videos.len(), 4);
    let best = videos[0];
    let r = best.resolution.unwrap();
    assert_eq!((r.width, r.height), (1920, 1080));
    assert_eq!(best.protocol, Protocol::Hls);
    assert!(best.acodec.is_none(), "vídeo sem áudio embutido");
    assert!(best.vcodec.as_deref().unwrap().starts_with("avc1"));
    assert_eq!(
        best.url.as_ref().unwrap().as_str(),
        "https://video.fastly.steamstatic.com/store_trailers/105600/1114648825/03d62ed8c2a353ea17f36caf492d053746655032/1769541214/hls_264_0_video.m3u8"
    );
    assert_eq!(videos[3].resolution.unwrap().height, 360);

    let audio: Vec<_> = child
        .formats
        .iter()
        .filter(|f| f.media_kind == MediaKind::Audio)
        .collect();
    assert_eq!(audio.len(), 1);
    assert_eq!(audio[0].acodec.as_deref(), Some("mp4a.40.2"));
    assert!(audio[0]
        .url
        .as_ref()
        .unwrap()
        .as_str()
        .ends_with("/hls_264_4_audio.m3u8"));
    assert!(child.formats.iter().all(|f| f.http_headers.is_none()));
}

#[test]
fn test_steam_app_with_one_trailer_is_video() {
    let res = parse_fixture("store_single_trailer_page.html", "1817070").unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.title, "Marvel\u{2019}s Spider-Man Remastered");
    assert!(res.children.is_empty());
    assert!(res.identity.content_id.as_str().starts_with("1817070_"));
    assert_eq!(res.canonical_url.as_str(), SPIDER_MAN);
    assert_eq!(video_formats(&res)[0].resolution.unwrap().height, 1080);
}

#[test]
fn test_steam_synthetic_drm_is_refused() {
    let page = SteamExtractor::parse_store_page(&load("store_single_trailer_page.html")).unwrap();
    // Sintético: lista de mídia real com uma chave FairPlay (SAMPLE-AES) acrescentada.
    let media = load("hls_video.m3u8").replace(
        "#EXT-X-MAP:",
        "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://chave\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n#EXT-X-MAP:",
    );
    let err = SteamExtractor::new()
        .parse_store_resource("1817070", &page, &[(load("hls_master.m3u8"), Some(media))])
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);

    // Sintético: master real com chave de sessão Widevine.
    let master = load("hls_master.m3u8").replace(
        "#EXT-X-INDEPENDENT-SEGMENTS",
        "#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES-CTR,KEYFORMAT=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\"",
    );
    let err = SteamExtractor::new()
        .parse_store_resource("1817070", &page, &[(master, None)])
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
}

#[test]
fn test_steam_aes128_is_not_drm() {
    let page = SteamExtractor::parse_store_page(&load("store_single_trailer_page.html")).unwrap();
    // Sintético: AES-128 com chave num endereço comum não é DRM.
    let media = load("hls_video.m3u8").replace(
        "#EXT-X-MAP:",
        "#EXT-X-KEY:METHOD=AES-128,URI=\"https://video.fastly.steamstatic.com/k.key\"\n#EXT-X-MAP:",
    );
    let res = SteamExtractor::new()
        .parse_store_resource("1817070", &page, &[(load("hls_master.m3u8"), Some(media))])
        .unwrap();
    assert_eq!(res.kind, MediaKind::Video);
}

#[test]
fn test_steam_page_without_trailers_or_carousel_fails() {
    // Sintético: carrossel real com a lista de trailers vazia.
    let html = load("store_single_trailer_page.html");
    let start = html.find("&quot;trailers&quot;:[").unwrap();
    let end = html[start..].find("],&quot;screenshots&quot;").unwrap() + start;
    let empty = format!("{}&quot;trailers&quot;:[{}", &html[..start], &html[end..]);
    let page = SteamExtractor::parse_store_page(&empty).unwrap();
    assert!(page.trailers.is_empty());
    let err = SteamExtractor::new()
        .parse_store_resource("1817070", &page, &[])
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("trailer")),
        "{err:?}"
    );

    assert!(SteamExtractor::parse_store_page("<html>sem carrossel</html>").is_none());
}

// ============================================================================
// Rede (cliente HTTP falso)
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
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

fn is_page(url: &str) -> bool {
    url.starts_with("https://store.steampowered.com/")
        || url.starts_with("https://steamcommunity.com/")
}

/// Páginas em sequência (uma por pedido de página); CDN com as fixtures reais.
struct FakeSteam {
    pages: Mutex<VecDeque<ExtractorHttpResponse>>,
    master: ExtractorHttpResponse,
    media: ExtractorHttpResponse,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeSteam {
    fn new(pages: Vec<ExtractorHttpResponse>) -> Self {
        Self {
            pages: Mutex::new(pages.into()),
            master: response(200, load("hls_master.m3u8").as_bytes(), &[]),
            media: response(200, load("hls_video.m3u8").as_bytes(), &[]),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }

    fn page_requests(&self) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|r| is_page(&r.url))
            .collect()
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FakeSteam {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(Recorded {
            url: request.url.clone(),
            headers: request.headers.clone(),
        });
        let mut r = if is_page(&request.url) {
            self.pages
                .lock()
                .unwrap()
                .pop_front()
                .expect("pedido à página além do esperado")
        } else if request.url.contains("/hls_264_master.m3u8") {
            self.master.clone()
        } else if request.url.contains("_video.m3u8") {
            self.media.clone()
        } else {
            response(404, b"", &[])
        };
        if r.final_url.is_empty() {
            r.final_url = request.url;
        }
        Ok(r)
    }
}

struct NoCookies;

impl ExtractorCookieStore for NoCookies {
    fn cookie_header_for_url(&self, _url: &str) -> Option<String> {
        None
    }
}

/// Simula o escopo do arquivo Netscape: só a loja e a comunidade (o CDN é `steamstatic.com`).
struct SteamCookies(String);

impl ExtractorCookieStore for SteamCookies {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        let host = url.split("://").nth(1)?.split(['/', '?']).next()?;
        (host == "store.steampowered.com" || host == "steamcommunity.com").then(|| self.0.clone())
    }
}

async fn resolve_with(
    http: &dyn ExtractorHttpClient,
    cookies: &dyn ExtractorCookieStore,
    raw: &str,
) -> Result<ResolvedResource, ExtractError> {
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies,
        ..ExtractContext::default()
    };
    SteamExtractor::new()
        .resolve(ctx, CanonicalUrl::parse(raw).unwrap())
        .await
}

async fn resolve_url(
    http: &dyn ExtractorHttpClient,
    raw: &str,
) -> Result<ResolvedResource, ExtractError> {
    resolve_with(http, &NoCookies, raw).await
}

fn page(file: &str) -> ExtractorHttpResponse {
    response(200, load(file).as_bytes(), &[])
}

fn redirected(final_url: &str, body: &[u8]) -> ExtractorHttpResponse {
    let mut r = response(200, body, &[]);
    r.final_url = final_url.to_string();
    r
}

#[tokio::test]
async fn test_steam_resolve_reads_store_page_then_cdn() {
    let http = FakeSteam::new(vec![page("store_terraria_page.html")]);
    let res = resolve_url(&http, "https://store.steampowered.com/app/105600/Terraria/")
        .await
        .unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert_eq!(res.children.len(), 5);
    let requests = http.requests();
    assert_eq!(
        requests.len(),
        11,
        "página + (master + 1 lista) por trailer"
    );
    assert_eq!(requests[0].url, TERRARIA);
    assert!(requests[1].url.contains("/hls_264_master.m3u8"));
    assert!(requests[2].url.ends_with("/hls_264_0_video.m3u8"));
    for req in &requests {
        assert_eq!(
            req.headers.get("user-agent").map(String::as_str),
            Some("Savor/1.0")
        );
        assert!(!req.headers.contains_key("cookie"));
    }
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
}

#[tokio::test]
async fn test_steam_resolve_single_trailer_is_video() {
    let http = FakeSteam::new(vec![page("store_single_trailer_page.html")]);
    let res = resolve_url(&http, SPIDER_MAN).await.unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(video_formats(&res)[0].resolution.unwrap().height, 1080);
    assert_eq!(http.requests().len(), 3);
}

#[tokio::test]
async fn test_steam_resolve_drm_from_media_playlist() {
    let mut http = FakeSteam::new(vec![page("store_single_trailer_page.html")]);
    // Sintético: lista de mídia real com chave FairPlay.
    http.media = response(
        200,
        load("hls_video.m3u8")
            .replace(
                "#EXT-X-MAP:",
                "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://x\"\n#EXT-X-MAP:",
            )
            .as_bytes(),
        &[],
    );
    let err = resolve_url(&http, SPIDER_MAN).await.unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
}

#[tokio::test]
async fn test_steam_age_check_is_auth_required_without_touching_cdn() {
    // Medido: /app/339800 → /agecheck/app/339800/ → /login/?redir=... (jogo adulto, sem conta).
    let http = FakeSteam::new(vec![redirected(
        "https://store.steampowered.com/login/?redir=https%3A%2F%2Fstore.steampowered.com%2Fagecheck%2Fapp%2F339800%2F",
        b"<html>login</html>",
    )]);
    let err = resolve_url(&http, "https://store.steampowered.com/app/339800/")
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("idade")),
        "{err:?}"
    );
    assert_eq!(err.to_savor_error().category, ErrorCategory::Auth);
    assert_eq!(http.requests().len(), 1, "sem CDN e sem nova tentativa");

    // Página de verificação de idade (sintético: o caminho, sem o formulário).
    let http = FakeSteam::new(vec![redirected(
        "https://store.steampowered.com/agecheck/app/339800/",
        b"<html></html>",
    )]);
    let err = resolve_url(&http, "https://store.steampowered.com/app/339800/")
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::AuthenticationRequired(_)));
}

#[tokio::test]
async fn test_steam_unknown_app_redirected_home_is_not_found() {
    // Medido: /app/9999999999/ → 302 para https://store.steampowered.com/
    let http = FakeSteam::new(vec![redirected(
        "https://store.steampowered.com/",
        b"<html>home</html>",
    )]);
    let err = resolve_url(&http, "https://store.steampowered.com/app/9999999999/")
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não encontrado")),
        "{err:?}"
    );
    assert_eq!(err.to_savor_error().category, ErrorCategory::Extract);

    // Outro app no fim do redirecionamento também não é o pedido.
    let http = FakeSteam::new(vec![redirected(
        "https://store.steampowered.com/app/730/",
        load("store_terraria_page.html").as_bytes(),
    )]);
    let err = resolve_url(&http, TERRARIA).await.unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
}

#[tokio::test]
async fn test_steam_http_error_matrix() {
    for status in [404, 410] {
        let http = FakeSteam::new(vec![response(status, b"", &[])]);
        let err = resolve_url(&http, TERRARIA).await.unwrap_err();
        assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
    }

    // 429 com Retry-After: UM pedido, sem repetição
    let http = FakeSteam::new(vec![response(429, b"", &[("Retry-After", "30")])]);
    let err = resolve_url(&http, TERRARIA)
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.to_string(), "STEAM_RATE_LIMITED");
    assert_eq!(err.category, ErrorCategory::RateLimit);
    assert!(err.user_message.contains("30 segundos"));
    assert_eq!(http.requests().len(), 1);

    // 429 com data HTTP e com valor hostil
    let http = FakeSteam::new(vec![response(
        429,
        b"",
        &[("Retry-After", "Wed, 21 Oct 2026 07:28:00 GMT")],
    )]);
    let err = resolve_url(&http, TERRARIA)
        .await
        .unwrap_err()
        .to_savor_error();
    assert!(err.user_message.contains("Wed, 21 Oct 2026 07:28:00 GMT"));
    let http = FakeSteam::new(vec![response(429, b"", &[("Retry-After", "<script>")])]);
    let err = resolve_url(&http, TERRARIA)
        .await
        .unwrap_err()
        .to_savor_error();
    assert!(!err.user_message.contains("<script>"));
    assert_eq!(http.requests().len(), 1);

    // 5xx
    for status in [500, 503] {
        let http = FakeSteam::new(vec![response(status, b"", &[])]);
        let err = resolve_url(&http, TERRARIA)
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(err.code.to_string(), "STEAM_SERVER_ERROR");
        assert_eq!(err.category, ErrorCategory::Network);
        assert_eq!(http.requests().len(), 1);
    }

    // 401/403 sem cookies: código 4, sem nova tentativa
    for status in [401, 403] {
        let http = FakeSteam::new(vec![response(status, b"<html></html>", &[])]);
        let err = resolve_url(&http, TERRARIA).await.unwrap_err();
        assert!(
            matches!(err, ExtractError::AuthenticationRequired(_)),
            "{err:?}"
        );
        assert_eq!(http.requests().len(), 1);
    }

    // outro 4xx
    let http = FakeSteam::new(vec![response(400, b"<html></html>", &[])]);
    let err = resolve_url(&http, TERRARIA).await.unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");

    // 200 sem carrossel
    let http = FakeSteam::new(vec![response(200, b"<html>oi</html>", &[])]);
    let err = resolve_url(&http, TERRARIA).await.unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("carrossel")),
        "{err:?}"
    );

    // CDN recusa a master
    let mut http = FakeSteam::new(vec![page("store_single_trailer_page.html")]);
    http.master = response(403, b"", &[]);
    let err = resolve_url(&http, SPIDER_MAN)
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.to_string(), "STEAM_CDN_ERROR");

    // Master que não é master
    let mut http = FakeSteam::new(vec![page("store_single_trailer_page.html")]);
    http.master = response(200, b"oi", &[]);
    let err = resolve_url(&http, SPIDER_MAN).await.unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
}

#[tokio::test]
async fn test_steam_shared_file_is_refused_without_network() {
    // Medido: a comunidade responde HTTP 429 ao cliente do Savor (que sempre manda
    // `Accept-Encoding`); o item é recusado com código 2 sem acessar a rede.
    for raw in [
        "https://steamcommunity.com/sharedfiles/filedetails/?id=2717708756",
        "https://steamcommunity.com/sharedfiles/filedetails/3544291945",
        "https://www.steamcommunity.com/workshop/filedetails/?id=3840920871",
    ] {
        let http = FakeSteam::new(Vec::new());
        let err = resolve_url(&http, raw).await.unwrap_err();
        assert!(
            matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("ainda não suportado") && m.contains("YouTube")),
            "{raw}: {err:?}"
        );
        assert_eq!(err.to_savor_error().category, ErrorCategory::Unsupported);
        assert!(http.requests().is_empty(), "{raw} não deve acessar a rede");
    }
}

#[tokio::test]
async fn test_steam_refused_routes_do_not_touch_network() {
    for raw in [
        "https://steamcommunity.com/broadcast/watch/76561199073851486",
        "https://store.steampowered.com/sub/54029/",
        "https://store.steampowered.com/bundle/232/",
        "https://steamcommunity.com/app/105600/videos/",
        "https://steamcommunity.com/id/gabelogannewell",
        "https://store.steampowered.com/",
    ] {
        let http = FakeSteam::new(Vec::new());
        let err = resolve_url(&http, raw).await.unwrap_err();
        assert!(
            matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("ainda não suportad")),
            "{raw}: {err:?}"
        );
        assert_eq!(err.to_savor_error().category, ErrorCategory::Unsupported);
        assert!(http.requests().is_empty(), "{raw} não deve acessar a rede");
    }
}

// ============================================================================
// Cookies
// ============================================================================

/// Página real da loja com `logged_in` trocado (sintético: simula sessão aceita).
fn logged_in_page() -> ExtractorHttpResponse {
    let html = load("store_single_trailer_page.html")
        .replace("&quot;logged_in&quot;:false", "&quot;logged_in&quot;:true");
    response(200, html.as_bytes(), &[])
}

async fn resolve_with_cookies(
    http: &dyn ExtractorHttpClient,
    cookie: &str,
) -> Result<ResolvedResource, ExtractError> {
    resolve_with(http, &SteamCookies(cookie.to_string()), SPIDER_MAN).await
}

#[tokio::test]
async fn test_steam_cookie_only_on_store_page() {
    let secret = "segredo_steam_s0246";
    let http = FakeSteam::new(vec![logged_in_page()]);
    let res = resolve_with_cookies(
        &http,
        &format!("steamLoginSecure={secret}; sessionid=abc0246"),
    )
    .await
    .unwrap();
    let requests = http.requests();
    assert_eq!(requests.len(), 3, "página + master + 1 lista de mídia");
    for req in &requests {
        let cookie = req.headers.get("cookie");
        if is_page(&req.url) {
            assert!(
                cookie.is_some_and(|c| c.contains(secret)),
                "página leva o cookie"
            );
        } else {
            assert!(cookie.is_none(), "cookie vazou para {}", req.url);
        }
    }
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
    let json = serde_json::to_string(&res).unwrap();
    assert!(!json.contains(secret));
    assert!(!json.contains("abc0246"));
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
}

#[tokio::test]
async fn test_steam_ignored_session_cookie_sets_warning_without_retry() {
    // Medido ao vivo: com `steamLoginSecure` inventado a loja responde 200 e `logged_in:false`.
    let http = FakeSteam::new(vec![page("store_single_trailer_page.html")]);
    let res = resolve_with_cookies(&http, "steamLoginSecure=inventado_s0246")
        .await
        .unwrap();
    assert!(res.extra_metadata[COOKIES_EXPIRED_WARNING_KEY]
        .as_str()
        .is_some_and(|w| w.contains("Exporte")));
    assert_eq!(http.page_requests().len(), 1, "sem nova tentativa");
}

#[tokio::test]
async fn test_steam_gallery_warning_goes_on_parent() {
    let http = FakeSteam::new(vec![page("store_terraria_page.html")]);
    let res = resolve_with(
        &http,
        &SteamCookies("steamLoginSecure=inventado_s0246".to_string()),
        TERRARIA,
    )
    .await
    .unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_some());
}

#[tokio::test]
async fn test_steam_cookies_without_session_have_no_warning() {
    // Só cookies que não são a sessão (`birthtime`, `browserid`): nada a avisar.
    let http = FakeSteam::new(vec![page("store_single_trailer_page.html")]);
    let res = resolve_with_cookies(&http, "browserid=123; birthtime=946652401")
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
}

#[tokio::test]
async fn test_steam_refused_with_cookies_retries_once_without_cookies() {
    let http = FakeSteam::new(vec![
        response(403, b"<html>Forbidden</html>", &[]),
        page("store_single_trailer_page.html"),
    ]);
    let res = resolve_with_cookies(&http, "steamLoginSecure=segredo_vencido_s0246")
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
        .contains("segredo_vencido_s0246"));
}

#[tokio::test]
async fn test_steam_login_with_cookies_retries_once_then_auth_required() {
    let login = || {
        redirected(
            "https://store.steampowered.com/login/?redir=agecheck",
            b"<html>login</html>",
        )
    };
    let http = FakeSteam::new(vec![login(), login()]);
    let err = resolve_with_cookies(&http, "steamLoginSecure=segredo_s0246_nao_vazar")
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("cookies")),
        "{err:?}"
    );
    let savor = err.to_savor_error();
    assert_eq!(savor.category, ErrorCategory::Auth);
    assert!(!savor.to_string().contains("segredo_s0246_nao_vazar"));
    let pages = http.page_requests();
    assert_eq!(pages.len(), 2, "no máximo 2 pedidos, sem laço");
    assert!(!pages[1].headers.contains_key("cookie"));
    assert_eq!(http.requests().len(), 2, "sem CDN");
}

#[tokio::test]
async fn test_steam_errors_with_cookies_are_not_retried() {
    for first in [
        response(404, b"", &[]),
        response(429, b"", &[("Retry-After", "5")]),
        response(503, b"", &[]),
        redirected("https://store.steampowered.com/", b"<html>home</html>"),
    ] {
        let http = FakeSteam::new(vec![first]);
        let err = resolve_with_cookies(&http, "steamLoginSecure=segredo_s0246")
            .await
            .unwrap_err();
        assert_ne!(err.to_savor_error().category, ErrorCategory::Auth);
        assert_eq!(http.page_requests().len(), 1, "{err:?}");
    }
}
