#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator de Spotlight e stories públicas do Snapchat (S0369).
//!
//! As fixtures `fixtures/extractors/snapchat_stories_publicos/*.html` foram gravadas do site real
//! em 03/12/2026 (sem cookie, `User-Agent: Savor/1.0`, a partir do Brasil) e enxutas:
//!
//! - `spotlight_video.html`: página do Spotlight da NASA; ficaram só os dois
//!   `<script type="application/ld+json">` (`BreadcrumbList` e `VideoObject`), como vieram.
//! - `spotlight_not_found.html`: página 404 de um id inventado; ficou só um trecho de dados com um
//!   vídeo sugerido de outro autor (o endereço do CDN é real, o id virou
//!   `SUGESTAO_DE_OUTRO_AUTOR`).
//! - `profile_story_mixed.html`: perfil do Real Madrid; o `__NEXT_DATA__` ficou só com o perfil
//!   (5 campos), a story (os 6 primeiros snaps: 4 fotos e 2 vídeos, como vieram) e
//!   `showSnapExpiredToast`.
//! - `profile_no_story.html`: perfil da NASA sem story ativa, enxuto do mesmo jeito.
//! - `profile_private.html`: perfil pessoal (`$case: userInfo`); o nome de usuário e o nome
//!   exibido foram trocados por exemplos.
//!
//! Os três `.json` antigos da pasta (inventados) foram apagados em 03/12/2026.
//! Casos sintéticos (DRM, CDN estranho, tipo de snap desconhecido) estão marcados.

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
use savor_extractors::snapchat_stories_publicos::{SnapchatUrlType, COOKIES_EXPIRED_WARNING_KEY};
use savor_extractors::SnapchatStoriesPublicosExtractor;

const SPOTLIGHT_ID: &str = "W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ";
const SPOTLIGHT_URL: &str =
    "https://www.snapchat.com/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ";
const SPOTLIGHT_FINAL: &str = "https://www.snapchat.com/@nasa/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ";
const PROFILE_URL: &str = "https://www.snapchat.com/@realmadrid";
const VIDEO_SNAP: &str = "Mn89nPbXSLOFwFLfhC9a9wAAgZWJneXJudG9zAaIdhUWlAaIdhVjAAAAAAA";
const PHOTO_SNAP: &str = "Mn89nPbXSLOFwFLfhC9a9wAAgeGxkaGVjeWN5AaIc2jhNAaIc2jd6AAAAAA";

fn fixture_dir() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("fixtures").exists() {
        if !current.pop() {
            break;
        }
    }
    current
        .join("fixtures")
        .join("extractors")
        .join("snapchat_stories_publicos")
}

/// Lê a fixture com fim de linha normalizado (o Git do Windows pode entregar CRLF).
fn load_html(name: &str) -> String {
    fs::read_to_string(fixture_dir().join(format!("{name}.html")))
        .expect("ler fixture")
        .replace("\r\n", "\n")
}

fn extractor() -> SnapchatStoriesPublicosExtractor {
    SnapchatStoriesPublicosExtractor::new()
}

fn route(url: &str) -> Option<SnapchatUrlType> {
    SnapchatStoriesPublicosExtractor::parse_url_type(&CanonicalUrl::parse(url).unwrap())
}

fn category(err: &ExtractError) -> ErrorCategory {
    err.to_savor_error().category
}

fn host_of(url: &str) -> String {
    CanonicalUrl::parse(url)
        .unwrap()
        .as_url()
        .host_str()
        .unwrap()
        .to_string()
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_snapchat_spotlight_routes() {
    for url in [
        SPOTLIGHT_URL,
        "https://snapchat.com/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ",
        "https://www.snapchat.com/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ/embed",
        SPOTLIGHT_FINAL,
        "https://www.snapchat.com/@nasa/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ?share_id=x&locale=pt-BR",
    ] {
        assert_eq!(
            route(url),
            Some(SnapchatUrlType::Spotlight {
                id: SPOTLIGHT_ID.to_string()
            }),
            "{url}"
        );
    }
}

#[test]
fn test_snapchat_story_routes() {
    let cases = [
        ("https://www.snapchat.com/@realmadrid", "realmadrid", None),
        ("https://www.snapchat.com/@RealMadrid/", "realmadrid", None),
        ("https://snapchat.com/add/realmadrid", "realmadrid", None),
        (
            "https://www.snapchat.com/add/realmadrid?share_id=x",
            "realmadrid",
            None,
        ),
        ("https://story.snapchat.com/s/realmadrid", "realmadrid", None),
        ("https://story.snapchat.com/@realmadrid", "realmadrid", None),
        ("https://www.snapchat.com/%40real.madrid-x_1", "real.madrid-x_1", None),
        (
            "https://www.snapchat.com/@realmadrid/Mn89nPbXSLOFwFLfhC9a9wAAgZWJneXJudG9zAaIdhUWlAaIdhVjAAAAAAA",
            "realmadrid",
            Some(VIDEO_SNAP),
        ),
    ];
    for (url, user, snap) in cases {
        assert_eq!(
            route(url),
            Some(SnapchatUrlType::Story {
                username: user.to_string(),
                snap_id: snap.map(str::to_string),
            }),
            "{url}"
        );
    }
}

#[test]
fn test_snapchat_refused_routes_are_code_2() {
    let cases = [
        ("https://t.snapchat.com/AbCdEf12", "Link curto"),
        ("https://www.snapchat.com/t/AbCdEf12", "Link curto"),
        ("https://www.snapchat.com/spotlight", "Feed do Spotlight"),
        (
            "https://www.snapchat.com/spotlight/curto",
            "Feed do Spotlight",
        ),
        ("https://www.snapchat.com/@nasa/highlight/abc", "Destaque"),
        ("https://www.snapchat.com/discover", "Rota"),
        ("https://www.snapchat.com/lens/abc", "Rota"),
        ("https://www.snapchat.com/", "Rota"),
        ("https://www.snapchat.com/@1abc", "Rota"),
        ("https://www.snapchat.com/@nasa/curto", "Rota"),
        ("https://story.snapchat.com/", "Rota"),
        ("https://accounts.snapchat.com/accounts/login", "Rota"),
    ];
    for (url, text) in cases {
        let r = route(url);
        match r {
            Some(SnapchatUrlType::Unsupported(msg)) => {
                assert!(msg.contains(text), "{url}: {msg}");
                assert!(msg.contains("ainda não suportad"), "{url}: {msg}");
            }
            other => panic!("{url}: esperava rota recusada, veio {other:?}"),
        }
    }
    assert_eq!(route("https://www.youtube.com/watch?v=x"), None);
    assert_eq!(route("https://notsnapchat.com/@nasa"), None);
}

#[test]
fn test_snapchat_matches_and_descriptor() {
    let ext = extractor();
    assert_eq!(ext.descriptor().id.as_str(), "snapchat_stories_publicos");
    for host in [
        "snapchat.com",
        "www.snapchat.com",
        "story.snapchat.com",
        "t.snapchat.com",
    ] {
        assert!(
            ext.descriptor()
                .supported_hosts
                .iter()
                .any(|h| h.as_str() == host),
            "{host}"
        );
    }
    let m = |u: &str| ext.matches(&CanonicalUrl::parse(u).unwrap());
    assert_eq!(m(SPOTLIGHT_URL), MatchScore::Exact(100));
    assert_eq!(m(PROFILE_URL), MatchScore::Exact(100));
    assert_eq!(m("https://t.snapchat.com/x"), MatchScore::High(90));
    assert_eq!(m("https://www.youtube.com/watch?v=x"), MatchScore::None);
}

// ============================================================================
// Spotlight
// ============================================================================

#[test]
fn test_snapchat_spotlight_reads_video_object() {
    let res = extractor()
        .parse_spotlight_page(&load_html("spotlight_video"), SPOTLIGHT_ID)
        .unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.canonical_url.as_str(), SPOTLIGHT_FINAL);
    assert_eq!(
        res.identity.content_id.as_str(),
        format!("spotlight_{SPOTLIGHT_ID}")
    );
    assert!(res.title.contains("NASA"), "{}", res.title);
    let creator = res.creator.as_ref().unwrap();
    assert_eq!(creator.id.as_deref(), Some("nasa"));
    assert_eq!(creator.name, "NASA");
    assert_eq!(res.formats.len(), 1);
    let f = &res.formats[0];
    assert_eq!(f.ext, "mp4");
    assert_eq!(f.protocol, Protocol::Direct);
    let r = f.resolution.unwrap();
    assert_eq!((r.width, r.height), (540, 960));
    assert_eq!(f.quality_label.as_deref(), Some("540p"));
    assert_eq!(
        host_of(f.url.as_ref().unwrap().as_str()),
        "cf-st.sc-cdn.net"
    );
    assert!(f.http_headers.is_none());
    assert_eq!(res.extra_metadata["duration_seconds"], 87);
    assert_eq!(res.extra_metadata["snapchat_username"], "nasa");
    assert!(!res.thumbnails.is_empty());
}

#[test]
fn test_snapchat_spotlight_other_id_or_error_page_is_code_6() {
    let other = "W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAA";
    let err = extractor()
        .parse_spotlight_page(&load_html("spotlight_video"), other)
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Extract);
    assert!(err.to_string().contains("não encontrado"), "{err}");
    // A página 404 traz vídeo sugerido de outro autor: nunca é baixado.
    let err = extractor()
        .parse_spotlight_page(&load_html("spotlight_not_found"), SPOTLIGHT_ID)
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Extract);
}

#[test]
fn test_snapchat_synthetic_spotlight_outside_cdn_and_drm() {
    // Sintético: `contentUrl` fora do CDN do Snapchat.
    let html = load_html("spotlight_video")
        .replace("https://cf-st.sc-cdn.net/d/", "https://example.com/d/");
    let err = extractor()
        .parse_spotlight_page(&html, SPOTLIGHT_ID)
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Extract);
    assert!(err.to_string().contains("fora do CDN"), "{err}");
    // Sintético: marca de DRM.
    let html = load_html("spotlight_video").replace(
        "\"encodingFormat\":\"video/mp4\"",
        "\"encodingFormat\":\"video/mp4\",\"license\":\"widevine\"",
    );
    let err = extractor()
        .parse_spotlight_page(&html, SPOTLIGHT_ID)
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Drm);
}

// ============================================================================
// Story
// ============================================================================

#[test]
fn test_snapchat_story_in_split_flight_blocks() {
    // Página pública de 14/12/2026, reduzida a dois snaps e anonimizada.
    let html = load_html("profile_story_flight");
    let res = extractor()
        .parse_profile_page(&html, "example", None)
        .unwrap();
    assert_eq!(res.title, "Example - story");
    assert_eq!(res.children.len(), 2);
    assert_eq!(res.children[0].kind, MediaKind::Image);
    assert_eq!(res.children[1].kind, MediaKind::Video);
    let single = extractor()
        .parse_profile_page(&html, "example", Some("example_public_snap_2"))
        .unwrap();
    assert_eq!(
        single.identity.content_id,
        res.children[1].identity.content_id
    );
    assert_eq!(
        single.formats[0].url.as_ref().unwrap().as_str(),
        "https://cf-st.sc-cdn.net/example/2"
    );
    let other = html.replace(
        "profilePath\\\":\\\"/@example",
        "profilePath\\\":\\\"/@another",
    );
    assert!(extractor()
        .parse_profile_page(&other, "example", None)
        .is_err());
}

#[test]
fn test_snapchat_story_is_gallery_in_order_with_photos_and_videos() {
    let res = extractor()
        .parse_profile_page(&load_html("profile_story_mixed"), "realmadrid", None)
        .unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert_eq!(res.identity.content_id.as_str(), "story_realmadrid");
    assert_eq!(res.canonical_url.as_str(), PROFILE_URL);
    assert_eq!(res.title, "Real Madrid - story");
    assert_eq!(res.children.len(), 6);
    let kinds: Vec<MediaKind> = res.children.iter().map(|c| c.kind.clone()).collect();
    assert_eq!(
        kinds,
        [
            MediaKind::Image,
            MediaKind::Image,
            MediaKind::Image,
            MediaKind::Image,
            MediaKind::Video,
            MediaKind::Video
        ]
    );
    for (i, child) in res.children.iter().enumerate() {
        let f = &child.formats[0];
        let ext = if child.kind == MediaKind::Video {
            "mp4"
        } else {
            "jpg"
        };
        assert_eq!(f.ext, ext, "snap {i}");
        assert_eq!(
            host_of(f.url.as_ref().unwrap().as_str()),
            "cf-st.sc-cdn.net"
        );
        assert!(f.http_headers.is_none());
        assert_eq!(child.title, format!("Real Madrid - story [Snap {}]", i + 1));
        assert_eq!(
            child.creator.as_ref().unwrap().id.as_deref(),
            Some("realmadrid")
        );
    }
    assert_eq!(
        res.children[0].identity.content_id.as_str(),
        format!("story_realmadrid_{PHOTO_SNAP}")
    );
    assert_eq!(
        res.children[0].canonical_url.as_str(),
        format!("https://www.snapchat.com/@realmadrid/{PHOTO_SNAP}")
    );
}

#[test]
fn test_snapchat_single_snap_and_expired_snap() {
    let res = extractor()
        .parse_profile_page(
            &load_html("profile_story_mixed"),
            "realmadrid",
            Some(VIDEO_SNAP),
        )
        .unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert!(res.children.is_empty());
    assert_eq!(res.extra_metadata["snap_id"], VIDEO_SNAP);
    assert!(res.extra_metadata["published_at_unix"].as_u64().is_some());

    let expired = "Mn89nPbXSLOFwFLfhC9a9wAAgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let err = extractor()
        .parse_profile_page(
            &load_html("profile_story_mixed"),
            "realmadrid",
            Some(expired),
        )
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Extract);
    assert!(err.to_string().contains("24 horas"), "{err}");
}

#[test]
fn test_snapchat_profile_without_story_is_code_6_and_private_is_code_4() {
    let err = extractor()
        .parse_profile_page(&load_html("profile_no_story"), "nasa", None)
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Extract);
    assert!(err.to_string().contains("story pública ativa"), "{err}");

    let err = extractor()
        .parse_profile_page(
            &load_html("profile_private"),
            "perfil_pessoal_exemplo",
            None,
        )
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Auth);
    assert!(err.to_string().contains("perfil pessoal"), "{err}");

    let err = extractor()
        .parse_profile_page("<html>sem dados</html>", "nasa", None)
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Extract);
}

#[test]
fn test_snapchat_synthetic_unknown_snap_type_and_outside_cdn_are_skipped() {
    // Sintético: o 1º snap com tipo desconhecido e o último fora do CDN ficam de fora com aviso.
    let html =
        load_html("profile_story_mixed").replacen("\"snapMediaType\":0", "\"snapMediaType\":7", 1);
    const LAST_MEDIA: &str = "\"mediaUrl\":\"https://cf-st.sc-cdn.net/";
    let pos = html.rfind(LAST_MEDIA).unwrap();
    let html = format!(
        "{}\"mediaUrl\":\"https://example.com/{}",
        &html[..pos],
        &html[pos + LAST_MEDIA.len()..]
    );
    let res = extractor()
        .parse_profile_page(&html, "realmadrid", None)
        .unwrap();
    assert_eq!(res.children.len(), 4, "dois snaps de fora");
    assert!(res.extra_metadata["skipped_items_warning"]
        .as_str()
        .unwrap()
        .contains("2 snap"));
    // Sintético: nenhum snap baixável → código 2.
    let html = load_html("profile_story_mixed")
        .replace("\"snapMediaType\":0", "\"snapMediaType\":7")
        .replace("\"snapMediaType\":1", "\"snapMediaType\":7");
    let err = extractor()
        .parse_profile_page(&html, "realmadrid", None)
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Unsupported);
}

#[test]
fn test_snapchat_synthetic_drm_marker_in_story_is_code_5() {
    let html = load_html("profile_story_mixed").replacen(
        "\"overlayUrl\":null",
        "\"overlayUrl\":null,\"drm\":\"fairplay\"",
        1,
    );
    let err = extractor()
        .parse_profile_page(&html, "realmadrid", None)
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Drm);
}

// ============================================================================
// Rede simulada
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

struct FakeSnapchat {
    responses: Mutex<VecDeque<ExtractorHttpResponse>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeSnapchat {
    fn new(responses: Vec<ExtractorHttpResponse>) -> Self {
        Self {
            responses: Mutex::new(responses.into()),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FakeSnapchat {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(Recorded {
            url: request.url.clone(),
            headers: request.headers.clone(),
        });
        Ok(self
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .expect("pedido além do esperado"))
    }
}

fn response(
    status: u16,
    final_url: &str,
    body: &[u8],
    headers: &[(&str, &str)],
) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        status_code: status,
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
            .collect(),
        body: body.to_vec(),
        final_url: final_url.to_string(),
    }
}

fn page(name: &str) -> Vec<u8> {
    load_html(name).into_bytes()
}

struct StaticCookies(Option<String>);

impl ExtractorCookieStore for StaticCookies {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        // Simula um arquivo Netscape com `.snapchat.com` e `.sc-cdn.net`: os dois casariam, e
        // mesmo assim o extrator só manda cookie na página.
        let host = url.split("://").nth(1)?.split('/').next()?;
        if host.ends_with("snapchat.com") || host.ends_with("sc-cdn.net") {
            self.0.clone()
        } else {
            None
        }
    }
}

async fn resolve_with_cookies(
    url: &str,
    http: &FakeSnapchat,
    cookies: &StaticCookies,
) -> Result<ResolvedResource, ExtractError> {
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies,
        ..ExtractContext::default()
    };
    extractor()
        .resolve(ctx, CanonicalUrl::parse(url).unwrap())
        .await
}

async fn resolve_with(url: &str, http: &FakeSnapchat) -> Result<ResolvedResource, ExtractError> {
    resolve_with_cookies(url, http, &StaticCookies(None)).await
}

#[tokio::test]
async fn test_snapchat_resolve_spotlight_asks_only_the_page() {
    let http = FakeSnapchat::new(vec![response(
        200,
        SPOTLIGHT_FINAL,
        &page("spotlight_video"),
        &[],
    )]);
    let res = resolve_with(SPOTLIGHT_FINAL, &http).await.unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1, "um pedido só");
    assert_eq!(reqs[0].url, SPOTLIGHT_URL);
    assert_eq!(reqs[0].headers["user-agent"], "Savor/1.0");
    assert!(!reqs[0].headers.contains_key("cookie"));
}

#[tokio::test]
async fn test_snapchat_resolve_story_routes_use_the_profile_page() {
    for url in [
        PROFILE_URL,
        "https://snapchat.com/add/realmadrid",
        "https://story.snapchat.com/s/realmadrid",
        "https://www.snapchat.com/@realmadrid/Mn89nPbXSLOFwFLfhC9a9wAAgZWJneXJudG9zAaIdhUWlAaIdhVjAAAAAAA",
    ] {
        let http = FakeSnapchat::new(vec![response(
            200,
            PROFILE_URL,
            &page("profile_story_mixed"),
            &[],
        )]);
        resolve_with(url, &http).await.unwrap();
        let reqs = http.requests();
        assert_eq!(reqs.len(), 1, "{url}");
        assert_eq!(reqs[0].url, PROFILE_URL, "{url}");
    }
}

#[tokio::test]
async fn test_snapchat_refused_routes_do_not_touch_network() {
    for url in [
        "https://t.snapchat.com/AbCdEf12",
        "https://www.snapchat.com/spotlight",
        "https://www.snapchat.com/@nasa/highlight/abc",
        "https://www.snapchat.com/discover",
    ] {
        let http = FakeSnapchat::new(Vec::new());
        let err = resolve_with(url, &http).await.unwrap_err();
        assert_eq!(category(&err), ErrorCategory::Unsupported, "{url}");
        assert!(http.requests().is_empty(), "{url}: sem rede");
    }
}

#[tokio::test]
async fn test_snapchat_page_http_error_matrix_without_retry() {
    let cases: Vec<(&str, ExtractorHttpResponse, ErrorCategory, &str)> = vec![
        (
            SPOTLIGHT_URL,
            response(404, SPOTLIGHT_FINAL, &page("spotlight_not_found"), &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            PROFILE_URL,
            response(404, PROFILE_URL, b"", &[]),
            ErrorCategory::Extract,
            "perfil do Snapchat não existe",
        ),
        (
            PROFILE_URL,
            response(410, PROFILE_URL, b"", &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            PROFILE_URL,
            response(429, PROFILE_URL, b"", &[("Retry-After", "30")]),
            ErrorCategory::RateLimit,
            "30 segundos",
        ),
        (
            SPOTLIGHT_URL,
            response(429, SPOTLIGHT_URL, b"", &[("Retry-After", "<script>")]),
            ErrorCategory::RateLimit,
            "HTTP 429",
        ),
        (
            PROFILE_URL,
            response(500, PROFILE_URL, b"", &[]),
            ErrorCategory::Network,
            "HTTP 500",
        ),
        (
            SPOTLIGHT_URL,
            response(503, SPOTLIGHT_URL, b"", &[]),
            ErrorCategory::Network,
            "HTTP 503",
        ),
        (
            PROFILE_URL,
            response(418, PROFILE_URL, b"", &[]),
            ErrorCategory::Extract,
            "HTTP 418",
        ),
        (
            PROFILE_URL,
            response(403, PROFILE_URL, b"", &[]),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            SPOTLIGHT_URL,
            response(401, SPOTLIGHT_URL, b"", &[]),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            PROFILE_URL,
            response(200, "https://example.com/x?token=SEGREDO", b"", &[]),
            ErrorCategory::Extract,
            "outro endereço",
        ),
        (
            PROFILE_URL,
            response(200, "https://accounts.snapchat.com/login", b"", &[]),
            ErrorCategory::Extract,
            "outro endereço",
        ),
    ];
    for (url, resp, cat, text) in cases {
        let status = resp.status_code;
        let http = FakeSnapchat::new(vec![resp]);
        let err = resolve_with(url, &http).await.unwrap_err();
        assert_eq!(category(&err), cat, "HTTP {status}");
        let msg = err.to_string();
        assert!(msg.contains(text), "HTTP {status}: {msg}");
        assert!(
            !msg.contains("<script>") && !msg.contains("SEGREDO"),
            "{msg}"
        );
        assert_eq!(
            http.requests().len(),
            1,
            "HTTP {status}: sem nova tentativa"
        );
    }
}

#[tokio::test]
async fn test_snapchat_private_and_expired_through_resolve() {
    let http = FakeSnapchat::new(vec![response(
        200,
        "https://www.snapchat.com/@perfil_pessoal_exemplo",
        &page("profile_private"),
        &[],
    )]);
    let err = resolve_with("https://www.snapchat.com/add/perfil_pessoal_exemplo", &http)
        .await
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Auth);
    assert_eq!(http.requests().len(), 1);

    let http = FakeSnapchat::new(vec![response(
        200,
        PROFILE_URL,
        &page("profile_story_mixed"),
        &[],
    )]);
    let err = resolve_with(
        "https://www.snapchat.com/@realmadrid/Mn89nPbXSLOFwFLfhC9a9wAAgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        &http,
    )
    .await
    .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Extract);
    assert!(err.to_string().contains("24 horas"));
}

const SESSION: &str = "sc-a-session=SEGREDO_S0369_NAO_VAZAR; sc-a-nonce=SEGREDO_NONCE_S0369";

fn assert_no_secret(res: &ResolvedResource) {
    let json = serde_json::to_string(res).unwrap();
    assert!(!json.contains("SEGREDO"), "cookie vazou no recurso");
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
    assert!(res
        .children
        .iter()
        .all(|c| c.formats.iter().all(|f| f.http_headers.is_none())));
}

#[tokio::test]
async fn test_snapchat_cookie_only_on_page_never_on_media() {
    for (url, final_url, fixture) in [
        (SPOTLIGHT_URL, SPOTLIGHT_FINAL, "spotlight_video"),
        (PROFILE_URL, PROFILE_URL, "profile_story_mixed"),
    ] {
        let http = FakeSnapchat::new(vec![response(200, final_url, &page(fixture), &[])]);
        let cookies = StaticCookies(Some(SESSION.to_string()));
        let res = resolve_with_cookies(url, &http, &cookies).await.unwrap();
        let reqs = http.requests();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].headers["cookie"], SESSION, "página com cookie");
        // A página pública não muda com cookies (medido): sem aviso falso.
        assert!(res
            .extra_metadata
            .get(COOKIES_EXPIRED_WARNING_KEY)
            .is_none());
        assert_no_secret(&res);
    }
}

#[tokio::test]
async fn test_snapchat_refused_cookies_retry_once_without_cookies_and_warn() {
    for status in [401, 403] {
        let http = FakeSnapchat::new(vec![
            response(status, SPOTLIGHT_URL, b"", &[]),
            response(200, SPOTLIGHT_FINAL, &page("spotlight_video"), &[]),
        ]);
        let cookies = StaticCookies(Some(SESSION.to_string()));
        let res = resolve_with_cookies(SPOTLIGHT_URL, &http, &cookies)
            .await
            .unwrap();
        assert!(
            res.extra_metadata[COOKIES_EXPIRED_WARNING_KEY]
                .as_str()
                .unwrap()
                .contains("recusou os cookies"),
            "HTTP {status}"
        );
        let reqs = http.requests();
        assert_eq!(reqs.len(), 2, "HTTP {status}: UMA nova tentativa");
        assert!(reqs[0].headers.contains_key("cookie"));
        assert!(!reqs[1].headers.contains_key("cookie"), "2ª sem cookies");
        assert_no_secret(&res);
    }
}

#[tokio::test]
async fn test_snapchat_refused_cookies_and_refused_anonymous_is_code_4_without_secret() {
    let http = FakeSnapchat::new(vec![
        response(403, PROFILE_URL, b"", &[]),
        response(403, PROFILE_URL, b"", &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(PROFILE_URL, &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Auth);
    assert!(err.to_string().contains("recusou os cookies"));
    assert!(!format!("{err:?}").contains("SEGREDO"));
    assert_eq!(http.requests().len(), 2, "no máximo 2 pedidos, sem laço");
}

#[tokio::test]
async fn test_snapchat_refused_cookies_then_other_error_keeps_that_error() {
    let http = FakeSnapchat::new(vec![
        response(403, PROFILE_URL, b"", &[]),
        response(429, PROFILE_URL, b"", &[("Retry-After", "5")]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(PROFILE_URL, &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::RateLimit);
    assert_eq!(http.requests().len(), 2);
}
