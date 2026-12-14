#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator do Flickr (S0291).
//!
//! As fixtures `fixtures/extractors/flickr/*.html` foram gravadas das páginas públicas reais em
//! 30/11/2026 (sem cookie, User-Agent `Savor/1.0`) e enxutas: só `root.auth` e o bloco
//! `modelExport` (foto, privacidade e metatags; sem curtidas, anúncios, nem a chave do site), e do
//! player embutido só `photoSizes`/`photoIds`. Casos sintéticos (DRM, erros HTTP, cookies) são
//! montados no próprio teste e marcados.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use savor_domain::errors::{ErrorCategory, ExtractError, SavorError};
use savor_domain::formats::MediaFormat;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse, MatchScore,
};
use savor_extractors::flickr::{
    page_signed_in, parse_model_export, FlickrUrlType, COOKIES_EXPIRED_WARNING_KEY,
};
use savor_extractors::FlickrExtractor;

const PHOTO_ID: &str = "10626286664";
const PHOTO_PAGE: &str = "https://www.flickr.com/photos/forestwander-nature-pictures/10626286664/";
const NO_ORIG_ID: &str = "55676805777";
const NO_ORIG_PAGE: &str = "https://www.flickr.com/photos/davelawler/55676805777/";
const VIDEO_ID: &str = "21445515233";
const VIDEO_PAGE: &str = "https://www.flickr.com/photos/ian_d/21445515233/";
const VIDEO_EMBED: &str = "https://embedr.flickr.com/photos/21445515233";

fn fixture_dir() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("fixtures").exists() {
        if !current.pop() {
            break;
        }
    }
    current.join("fixtures").join("extractors").join("flickr")
}

/// Lê a fixture com fim de linha normalizado (o Git do Windows pode entregar CRLF).
fn load_html(name: &str) -> String {
    fs::read_to_string(fixture_dir().join(format!("{name}.html")))
        .expect("ler fixture")
        .replace("\r\n", "\n")
}

/// Formato que o Savor escolheria (mesma ordem do `select_best_direct_plan`: muxado primeiro,
/// depois altura, bitrate e `quality_score`).
fn best_direct(resource: &ResolvedResource) -> &MediaFormat {
    let key = |f: &&MediaFormat| {
        (
            f.resolution.map_or(0, |r| r.height),
            f.bitrate.map_or(0, |b| b.as_bps()),
            f.quality_score,
        )
    };
    let direct = || {
        resource
            .formats
            .iter()
            .filter(|f| f.protocol == Protocol::Direct && f.url.is_some())
    };
    direct()
        .filter(|f| f.vcodec.is_some() && f.acodec.is_some())
        .max_by_key(key)
        .or_else(|| direct().max_by_key(key))
        .expect("formato direto")
}

fn image_resource(name: &str, id: &str) -> Result<ResolvedResource, ExtractError> {
    let ext = FlickrExtractor::new();
    let page = ext.parse_photo_page(&load_html(name), id)?;
    ext.build_image_resource(&page)
}

fn video_resource() -> ResolvedResource {
    let ext = FlickrExtractor::new();
    let page = ext
        .parse_photo_page(&load_html("video_page"), VIDEO_ID)
        .unwrap();
    ext.build_video_resource(&page, &load_html("video_embed"))
        .unwrap()
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_flickr_url_routes() {
    let photo = |id: &str, user: Option<&str>| {
        Some(FlickrUrlType::Photo {
            id: id.to_string(),
            user: user.map(str::to_string),
        })
    };
    let profile = |u: &str| Some(FlickrUrlType::Profile(u.to_string()));
    let cases: Vec<(&str, Option<FlickrUrlType>)> = vec![
        (
            PHOTO_PAGE,
            photo(PHOTO_ID, Some("forestwander-nature-pictures")),
        ),
        (
            "http://flickr.com/photos/andreasfery/55677639531/in/explore-2026-11-29/",
            photo("55677639531", Some("andreasfery")),
        ),
        (
            "https://m.flickr.com/photos/10922353@N03/5645318632",
            photo("5645318632", Some("10922353@N03")),
        ),
        (
            "https://www.flickr.com/photos/andreasfery/55677639531/sizes/o/",
            photo("55677639531", Some("andreasfery")),
        ),
        (
            "https://www.flickr.com/photo.gne?id=55677639531",
            photo("55677639531", None),
        ),
        (
            "https://flic.kr/p/2sQ3ssg",
            Some(FlickrUrlType::ShortLink("2sQ3ssg".to_string())),
        ),
        ("https://flic.kr/s/aHsmP3x5Ux", Some(FlickrUrlType::Album)),
        (
            "https://www.flickr.com/photos/andreasfery/albums/72157700000000000",
            Some(FlickrUrlType::Album),
        ),
        (
            "https://www.flickr.com/photos/andreasfery/sets/72157700000000000/",
            Some(FlickrUrlType::Album),
        ),
        (
            "https://www.flickr.com/photos/andreasfery/galleries/72157700000000000/",
            Some(FlickrUrlType::Gallery),
        ),
        (
            "https://www.flickr.com/photos/andreasfery/",
            profile("andreasfery"),
        ),
        (
            "https://www.flickr.com/photos/andreasfery/favorites",
            profile("andreasfery"),
        ),
        (
            "https://www.flickr.com/people/andreasfery/",
            profile("andreasfery"),
        ),
        (
            "https://www.flickr.com/groups/flickrfriday/",
            Some(FlickrUrlType::Group),
        ),
        ("https://www.flickr.com/", None),
        ("https://www.flickr.com/explore", None),
        ("https://www.flickr.com/photo.gne?id=abc", None),
        ("https://flic.kr/p/", None),
        ("https://flic.kr/p/co-de", None),
        ("https://flic.kr/abc", None),
        ("https://embedr.flickr.com/photos/21445515233", None),
        ("https://live.staticflickr.com/65535/1_a_o.jpg", None),
        ("https://evil.com/photos/u/123", None),
        ("https://flickr.com.evil.com/photos/u/123", None),
    ];
    for (raw, expected) in cases {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(FlickrExtractor::parse_url_type(&url), expected, "{raw}");
    }
}

#[test]
fn test_flickr_matches_and_descriptor() {
    let ext = FlickrExtractor::new();
    let score = |raw: &str| ext.matches(&CanonicalUrl::parse(raw).unwrap());
    assert_eq!(score(PHOTO_PAGE), MatchScore::Exact(100));
    assert_eq!(score("https://flic.kr/p/2sQ3ssg"), MatchScore::Exact(100));
    assert_eq!(
        score("https://www.flickr.com/photos/andreasfery/albums/1"),
        MatchScore::High(90)
    );
    assert_eq!(score("https://www.flickr.com/explore"), MatchScore::Low(20));
    assert_eq!(score("https://www.youtube.com/watch?v=x"), MatchScore::None);
    assert_eq!(
        score("https://flickr.com.evil.com/photos/u/1"),
        MatchScore::None
    );
    let desc = ext.descriptor();
    assert_eq!(desc.id.as_str(), "flickr");
    let hosts: Vec<&str> = desc.supported_hosts.iter().map(|h| h.as_str()).collect();
    for host in ["www.flickr.com", "flickr.com", "m.flickr.com", "flic.kr"] {
        assert!(hosts.contains(&host), "{host}");
    }
    assert!(!hosts.iter().any(|h| h.contains("staticflickr")));
}

// ============================================================================
// Leitura das páginas reais
// ============================================================================

#[test]
fn test_flickr_model_export_and_auth_reader() {
    let model = parse_model_export(&load_html("photo_original")).expect("modelExport");
    assert_eq!(
        model["main"]["photo-models"][0]["data"]["id"], PHOTO_ID,
        "a foto certa"
    );
    assert_eq!(page_signed_in(&load_html("photo_original")), Some(false));
    assert_eq!(
        page_signed_in("<script>root.auth = {\"signedIn\":true,\"x\":1};</script>"),
        Some(true)
    );
    assert_eq!(page_signed_in("<html></html>"), None);
    assert!(parse_model_export("<script>modelExport: [1,2]</script>").is_none());
    assert!(parse_model_export("<script>modelExport: {quebrado</script>").is_none());
}

#[test]
fn test_flickr_photo_with_original_picks_original() {
    let res = image_resource("photo_original", PHOTO_ID).unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    assert_eq!(res.identity.content_id.as_str(), PHOTO_ID);
    assert_eq!(res.canonical_url.as_str(), PHOTO_PAGE);
    assert_eq!(res.title, "Fall Country Cabin");
    let creator = res.creator.as_ref().unwrap();
    assert_eq!(creator.name, "Forest Wander");
    assert_eq!(creator.id.as_deref(), Some("10922353@N03"));
    let best = best_direct(&res);
    assert_eq!(best.format_id, "photo-o");
    assert_eq!(best.ext, "jpg");
    let r = best.resolution.unwrap();
    assert_eq!((r.width, r.height), (5616, 3744));
    assert_eq!(
        best.url.as_ref().unwrap().as_str(),
        "https://live.staticflickr.com/7291/10626286664_5a05727a3b_o.jpg"
    );
    assert_eq!(res.extra_metadata["original_available"], true);
    assert_eq!(res.extra_metadata["license"], "Attribution-ShareAlike");
    assert_eq!(res.extra_metadata["media_type"], "photo");
    assert_eq!(res.extra_metadata["is_public"], true);
    // A miniatura nunca é o original.
    assert!(res
        .thumbnails
        .iter()
        .all(|t| !t.url.as_str().ends_with("_o.jpg")));
    // Todos os formatos no CDN de imagem, sem cabeçalho extra.
    for f in &res.formats {
        let url = f.url.as_ref().unwrap().as_str();
        assert!(url.starts_with("https://live.staticflickr.com/"), "{url}");
        assert!(f.http_headers.is_none());
    }
}

#[test]
fn test_flickr_photo_without_original_picks_largest_allowed() {
    let res = image_resource("photo_no_original", NO_ORIG_ID).unwrap();
    assert_eq!(res.canonical_url.as_str(), NO_ORIG_PAGE);
    assert!(res.formats.iter().all(|f| f.format_id != "photo-o"));
    let best = best_direct(&res);
    assert_eq!(best.format_id, "photo-k");
    let r = best.resolution.unwrap();
    assert_eq!((r.width, r.height), (2048, 1363));
    assert_eq!(res.extra_metadata["original_available"], false);
    assert_eq!(res.extra_metadata["license"], "All Rights Reserved");
}

#[test]
fn test_flickr_video_picks_1080p_from_public_player() {
    let res = video_resource();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), VIDEO_ID);
    assert_eq!(res.canonical_url.as_str(), VIDEO_PAGE);
    assert_eq!(res.title, "Clyde Timelapse");
    let ids: Vec<&str> = res.formats.iter().map(|f| f.format_id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["video-1080p", "video-720p", "video-360p", "video-288p"]
    );
    let best = best_direct(&res);
    assert_eq!(best.format_id, "video-1080p");
    assert_eq!(best.ext, "mp4");
    assert_eq!(best.vcodec.as_deref(), Some("h264"));
    assert_eq!(best.acodec.as_deref(), Some("aac"));
    let r = best.resolution.unwrap();
    assert_eq!((r.width, r.height), (1920, 1080));
    // O link é o do próprio site (302 para o CDN assinado), lido do player, sem cookie.
    assert_eq!(
        best.url.as_ref().unwrap().as_str(),
        "https://www.flickr.com/photos/ian_d/21445515233/play/1080p/865c64b496/"
    );
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
    assert_eq!(res.extra_metadata["media_type"], "video");
    assert_eq!(res.extra_metadata["license"], "Attribution");
}

#[test]
fn test_flickr_video_page_points_to_embed_player() {
    let ext = FlickrExtractor::new();
    let page = ext
        .parse_photo_page(&load_html("video_page"), VIDEO_ID)
        .unwrap();
    assert!(page.is_video());
    assert_eq!(page.embed_url().as_deref(), Some(VIDEO_EMBED));
    let photo = ext
        .parse_photo_page(&load_html("photo_original"), PHOTO_ID)
        .unwrap();
    assert!(!photo.is_video());
}

#[test]
fn test_flickr_embed_ignores_foreign_and_malformed_play_links() {
    // Sintético: links de outro host, de outro id, com consulta e com tipo estranho são ignorados.
    let ext = FlickrExtractor::new();
    let page = ext
        .parse_photo_page(&load_html("video_page"), VIDEO_ID)
        .unwrap();
    let embed = r#"<script>var photoSizes = [[
        {"label":"x","width":1,"height":1,"source":"https:\/\/evil.com\/photos\/ian_d\/21445515233\/play\/1080p\/865c64b496\/"},
        {"label":"x","width":1,"height":1,"source":"https:\/\/www.flickr.com\/photos\/ian_d\/999\/play\/1080p\/865c64b496\/"},
        {"label":"x","width":1,"height":1,"source":"https:\/\/www.flickr.com\/photos\/ian_d\/21445515233\/play\/1080p\/865c64b496\/?x=1"},
        {"label":"x","width":1,"height":1,"source":"http:\/\/www.flickr.com\/photos\/ian_d\/21445515233\/play\/1080p\/865c64b496\/"},
        {"label":"x","width":1,"height":1,"source":"https:\/\/www.flickr.com\/photos\/ian_d\/21445515233\/play\/a.b\/865c64b496\/"},
        {"label":"720p","width":1280,"height":720,"source":"https:\/\/www.flickr.com\/photos\/ian_d\/21445515233\/play\/720p\/865c64b496\/"}
    ]];</script>"#;
    let res = ext.build_video_resource(&page, embed).unwrap();
    let ids: Vec<&str> = res.formats.iter().map(|f| f.format_id.as_str()).collect();
    assert_eq!(ids, vec!["video-720p"]);

    let err = ext
        .build_video_resource(&page, "<script>var photoSizes = [[]];</script>")
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("nenhuma versão")));
    let err = ext
        .build_video_resource(&page, "<html></html>")
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("lista de versões")));
}

#[test]
fn test_flickr_old_video_types_without_size_rank_by_quality() {
    // Sintético, com os tipos reais do vídeo 5645318632 (2011), que vêm sem largura/altura.
    let ext = FlickrExtractor::new();
    let page = ext
        .parse_photo_page(&load_html("video_page"), VIDEO_ID)
        .unwrap();
    let embed = r#"<script>var photoSizes = [[
        {"label":"appletv","width":null,"height":null,"source":"https:\/\/www.flickr.com\/photos\/ian_d\/21445515233\/play\/appletv\/865c64b496\/"},
        {"label":700,"width":null,"height":null,"source":"https:\/\/www.flickr.com\/photos\/ian_d\/21445515233\/play\/700\/865c64b496\/"},
        {"label":"iphone_wifi","width":null,"height":null,"source":"https:\/\/www.flickr.com\/photos\/ian_d\/21445515233\/play\/iphone_wifi\/865c64b496\/"}
    ]];</script>"#;
    let res = ext.build_video_resource(&page, embed).unwrap();
    assert_eq!(best_direct(&res).format_id, "video-appletv");
}

#[test]
fn test_flickr_other_id_and_page_without_data() {
    let ext = FlickrExtractor::new();
    let err = ext
        .parse_photo_page(&load_html("photo_original"), "1")
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não encontrada")));
    let err = ext.parse_photo_page("<html></html>", PHOTO_ID).unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("sem os dados")));
}

#[test]
fn test_flickr_synthetic_drm_marker_is_refused_code_5() {
    // Sintético: o Flickr real não usa DRM; a marca entra na foto real da fixture.
    let html = load_html("photo_original");
    let needle = "\"mediaType\"";
    let marked = if html.contains(needle) {
        html.replacen(needle, "\"drm\":true,\"mediaType\"", 1)
    } else {
        html.replacen("\"title\":", "\"drm\":true,\"title\":", 1)
    };
    assert_ne!(marked, html, "a fixture mudou");
    let err = FlickrExtractor::new()
        .parse_photo_page(&marked, PHOTO_ID)
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)));
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);
}

#[test]
fn test_flickr_media_outside_flickr_cdn_is_ignored() {
    let html = load_html("photo_original").replace(
        "\\/\\/live.staticflickr.com\\/7291\\/10626286664_5a05727a3b_o.jpg",
        "https:\\/\\/evil.example\\/o.jpg",
    );
    let ext = FlickrExtractor::new();
    let page = ext.parse_photo_page(&html, PHOTO_ID).unwrap();
    let res = ext.build_image_resource(&page).unwrap();
    assert!(res.formats.iter().all(|f| f
        .url
        .as_ref()
        .unwrap()
        .as_str()
        .contains("staticflickr.com")));
    assert_ne!(best_direct(&res).format_id, "photo-o");
}

// ============================================================================
// Resolução com HTTP falso (sem rede)
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

struct FakeFlickr {
    responses: Mutex<VecDeque<Result<ExtractorHttpResponse, ExtractError>>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeFlickr {
    fn new(responses: Vec<ExtractorHttpResponse>) -> Self {
        Self::with_results(responses.into_iter().map(Ok).collect())
    }

    fn with_results(results: Vec<Result<ExtractorHttpResponse, ExtractError>>) -> Self {
        Self {
            responses: Mutex::new(results.into()),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FakeFlickr {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(Recorded {
            url: request.url.clone(),
            headers: request.headers.clone(),
        });
        self.responses
            .lock()
            .unwrap()
            .pop_front()
            .expect("pedido além do esperado")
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

struct StaticCookies(Option<String>);

impl ExtractorCookieStore for StaticCookies {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        // Simula o escopo do arquivo Netscape: só domínios .flickr.com (nunca flic.kr).
        let host = url.split("://").nth(1)?.split('/').next()?;
        if host == "flickr.com" || host.ends_with(".flickr.com") {
            self.0.clone()
        } else {
            None
        }
    }
}

async fn resolve_with_cookies(
    url: &str,
    http: &FakeFlickr,
    cookies: &StaticCookies,
) -> Result<ResolvedResource, ExtractError> {
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies,
        ..ExtractContext::default()
    };
    FlickrExtractor::new()
        .resolve(ctx, CanonicalUrl::parse(url).unwrap())
        .await
}

async fn resolve_with(url: &str, http: &FakeFlickr) -> Result<ResolvedResource, ExtractError> {
    resolve_with_cookies(url, http, &StaticCookies(None)).await
}

fn body(name: &str) -> Vec<u8> {
    load_html(name).into_bytes()
}

#[tokio::test]
async fn test_flickr_resolve_photo_fetches_page_with_savor_agent() {
    let http = FakeFlickr::new(vec![response(
        200,
        PHOTO_PAGE,
        &body("photo_original"),
        &[],
    )]);
    let res = resolve_with(
        "https://flickr.com/photos/forestwander-nature-pictures/10626286664/in/photostream/",
        &http,
    )
    .await
    .unwrap();
    assert_eq!(best_direct(&res).format_id, "photo-o");
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1, "foto: um só pedido");
    assert_eq!(reqs[0].url, PHOTO_PAGE, "sem /in/photostream/");
    assert_eq!(reqs[0].headers["user-agent"], "Savor/1.0");
    assert!(!reqs[0].headers.contains_key("cookie"));
}

#[tokio::test]
async fn test_flickr_resolve_video_reads_page_then_player() {
    let http = FakeFlickr::new(vec![
        response(200, VIDEO_PAGE, &body("video_page"), &[]),
        response(200, VIDEO_EMBED, &body("video_embed"), &[]),
    ]);
    let res = resolve_with(VIDEO_PAGE, &http).await.unwrap();
    assert_eq!(best_direct(&res).format_id, "video-1080p");
    let reqs = http.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].url, VIDEO_PAGE);
    assert_eq!(reqs[1].url, VIDEO_EMBED);
    assert_eq!(reqs[1].headers["user-agent"], "Savor/1.0");
}

#[tokio::test]
async fn test_flickr_video_player_errors() {
    // Player 404 → não encontrado; player 429 → limite, sem repetição.
    let http = FakeFlickr::new(vec![
        response(200, VIDEO_PAGE, &body("video_page"), &[]),
        response(404, VIDEO_EMBED, b"", &[]),
    ]);
    let err = resolve_with(VIDEO_PAGE, &http).await.unwrap_err();
    assert!(err.to_savor_error().to_string().contains("não encontrada"));
    let http = FakeFlickr::new(vec![
        response(200, VIDEO_PAGE, &body("video_page"), &[]),
        response(429, VIDEO_EMBED, b"", &[("Retry-After", "9")]),
    ]);
    let err = resolve_with(VIDEO_PAGE, &http).await.unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::RateLimit);
    assert_eq!(http.requests().len(), 2);
    // Página de vídeo sem o `twitter:player` (sintético): falha clara, sem inventar o endereço.
    let html = load_html("video_page").replace("twitter:player\"", "twitter:outro\"");
    let http = FakeFlickr::new(vec![response(200, VIDEO_PAGE, html.as_bytes(), &[])]);
    let err = resolve_with(VIDEO_PAGE, &http).await.unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("player público")));
    assert_eq!(http.requests().len(), 1);
}

#[tokio::test]
async fn test_flickr_short_link_follows_redirect_to_photo() {
    let http = FakeFlickr::new(vec![
        // flic.kr/p/<código> → photo.gne?short= → photo.gne?rb=1&short= → página da foto.
        response(200, PHOTO_PAGE, b"<html></html>", &[]),
        response(200, PHOTO_PAGE, &body("photo_original"), &[]),
    ]);
    let res = resolve_with("https://flic.kr/p/2sQ3ssg", &http)
        .await
        .unwrap();
    assert_eq!(res.identity.content_id.as_str(), PHOTO_ID);
    let reqs = http.requests();
    assert_eq!(reqs[0].url, "https://flic.kr/p/2sQ3ssg");
    assert_eq!(reqs[1].url, PHOTO_PAGE);
}

#[tokio::test]
async fn test_flickr_short_link_errors() {
    // Código inválido (medido): vai para `/photos///`.
    let http = FakeFlickr::new(vec![response(
        200,
        "https://www.flickr.com/photos///",
        b"x",
        &[],
    )]);
    let err = resolve_with("https://flic.kr/p/zzzzzzzzzzzz", &http)
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("Link curto")));

    // Foto privada (medido): vai para a página de login → código 4.
    let http = FakeFlickr::new(vec![response(
        200,
        "https://identity.flickr.com/login?redir=https%3A%2F%2Fwww.flickr.com%2Fphoto.gne%3Frb%3D1%26short%3D2rWXxwD",
        b"",
        &[],
    )]);
    let err = resolve_with("https://flic.kr/p/2rWXxwD", &http)
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Auth);

    // Álbum por link curto de foto (medido para `flic.kr/s/`: `short_urls.gne?photoset=`).
    let http = FakeFlickr::new(vec![response(
        200,
        "https://www.flickr.com/short_urls.gne?photoset=aHsmP3x5Ux",
        b"",
        &[],
    )]);
    let err = resolve_with("https://flic.kr/p/aHsmP3x5Ux", &http)
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::UnsupportedUrl(_)));

    // Destino fora do Flickr: recusado, com o endereço sem segredo.
    let http = FakeFlickr::new(vec![response(
        200,
        "https://example.com/promo?token=SEGREDO123",
        b"",
        &[],
    )]);
    let err = resolve_with("https://flic.kr/p/abc", &http)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("fora do Flickr") && !m.contains("SEGREDO123")),
        "{err:?}"
    );

    // 404 e 429 no link curto, sem repetição.
    let http = FakeFlickr::new(vec![response(404, "https://flic.kr/p/abc", b"", &[])]);
    let err = resolve_with("https://flic.kr/p/abc", &http)
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("Link curto")));
    let http = FakeFlickr::new(vec![response(
        429,
        "https://flic.kr/p/abc",
        b"",
        &[("Retry-After", "7")],
    )]);
    let err = resolve_with("https://flic.kr/p/abc", &http)
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::RateLimit);
    assert_eq!(http.requests().len(), 1);
}

#[tokio::test]
async fn test_flickr_http_error_matrix() {
    // (resposta, categoria, trecho esperado na mensagem)
    let cases: Vec<(ExtractorHttpResponse, ErrorCategory, &str)> = vec![
        (
            response(404, PHOTO_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "não encontrada",
        ),
        (
            response(410, PHOTO_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "não encontrada",
        ),
        (
            response(
                200,
                "https://www.flickr.com/photos///",
                b"<html></html>",
                &[],
            ),
            ErrorCategory::Extract,
            "não encontrada",
        ),
        (
            response(429, PHOTO_PAGE, b"", &[("Retry-After", "30")]),
            ErrorCategory::RateLimit,
            "30 segundos",
        ),
        (
            response(
                429,
                PHOTO_PAGE,
                b"",
                &[("Retry-After", "Wed, 02 Dec 2026 10:00:00 GMT")],
            ),
            ErrorCategory::RateLimit,
            "Wed, 02 Dec 2026 10:00:00 GMT",
        ),
        (
            response(
                429,
                PHOTO_PAGE,
                b"",
                &[("Retry-After", "<script>x</script>")],
            ),
            ErrorCategory::RateLimit,
            "mais tarde",
        ),
        (
            response(500, PHOTO_PAGE, b"", &[]),
            ErrorCategory::Network,
            "HTTP 500",
        ),
        (
            response(502, PHOTO_PAGE, b"", &[]),
            ErrorCategory::Network,
            "HTTP 502",
        ),
        (
            response(503, PHOTO_PAGE, b"", &[]),
            ErrorCategory::Network,
            "HTTP 503",
        ),
        (
            response(418, PHOTO_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "HTTP 418",
        ),
        (
            response(401, PHOTO_PAGE, b"", &[]),
            ErrorCategory::Auth,
            "exige login",
        ),
        (
            response(403, PHOTO_PAGE, b"", &[]),
            ErrorCategory::Auth,
            "exige login",
        ),
        (
            response(
                200,
                "https://identity.flickr.com/login?redir=https%3A%2F%2Fwww.flickr.com%2F",
                b"",
                &[],
            ),
            ErrorCategory::Auth,
            "exige login",
        ),
        (
            response(200, "https://www.flickr.com/signin/", b"", &[]),
            ErrorCategory::Auth,
            "exige login",
        ),
        (
            response(200, PHOTO_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "sem os dados",
        ),
        (
            response(
                200,
                PHOTO_PAGE,
                b"<script>modelExport: {\"main\":{\"photo-models\":[]}}</script>",
                &[],
            ),
            ErrorCategory::Extract,
            "não encontrada",
        ),
    ];
    for (resp, category, needle) in cases {
        let status = resp.status_code;
        let http = FakeFlickr::new(vec![resp]);
        let err = resolve_with(PHOTO_PAGE, &http).await.unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, category, "HTTP {status}: {err:?}");
        assert!(savor.to_string().contains(needle), "HTTP {status}: {savor}");
        assert!(!savor.to_string().contains("<script>"), "HTTP {status}");
        assert_eq!(http.requests().len(), 1, "sem repetição para HTTP {status}");
    }
}

#[tokio::test]
async fn test_flickr_refused_routes_do_not_touch_network() {
    for url in [
        "https://www.flickr.com/photos/andreasfery/albums/72157700000000000",
        "https://www.flickr.com/photos/andreasfery/sets/72157700000000000",
        "https://flic.kr/s/aHsmP3x5Ux",
        "https://www.flickr.com/photos/andreasfery/galleries/72157700000000000/",
        "https://www.flickr.com/photos/andreasfery/",
        "https://www.flickr.com/people/andreasfery/",
        "https://www.flickr.com/groups/flickrfriday/",
        "https://www.flickr.com/explore",
    ] {
        let http = FakeFlickr::new(Vec::new());
        let err = resolve_with(url, &http).await.unwrap_err();
        assert!(
            matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("ainda não suportad")),
            "{url}: {err:?}"
        );
        assert_eq!(err.to_savor_error().category, ErrorCategory::Unsupported);
        assert!(http.requests().is_empty(), "{url}");
    }
}

// ============================================================================
// Cookies
// ============================================================================

const SESSION: &str =
    "cookie_session=SEGREDO_SESSAO_S0291_NAO_VAZAR; cookie_accid=SEGREDO_ACC_S0291; xb=123";

fn page_signed_in_body(name: &str, signed_in: bool) -> Vec<u8> {
    let html = load_html(name);
    assert!(html.contains("\"signedIn\":false"), "a fixture mudou");
    html.replace("\"signedIn\":false", &format!("\"signedIn\":{signed_in}"))
        .into_bytes()
}

fn assert_no_secret(res: &ResolvedResource) {
    let json = serde_json::to_string(res).unwrap();
    assert!(!json.contains("SEGREDO"), "cookie vazou no recurso");
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
}

#[tokio::test]
async fn test_flickr_cookie_only_on_page_requests() {
    let http = FakeFlickr::new(vec![
        response(200, VIDEO_PAGE, b"<html></html>", &[]),
        response(
            200,
            VIDEO_PAGE,
            &page_signed_in_body("video_page", true),
            &[],
        ),
        response(200, VIDEO_EMBED, &body("video_embed"), &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    // O link curto `flic.kr` não é `.flickr.com`: vai sem cookie. A primeira resposta (o link
    // curto) leva à página do vídeo.
    let res = resolve_with_cookies("https://flic.kr/p/2abc", &http, &cookies)
        .await
        .unwrap();
    let reqs = http.requests();
    assert_eq!(reqs.len(), 3);
    assert!(
        !reqs[0].headers.contains_key("cookie"),
        "link curto sem cookie"
    );
    assert_eq!(reqs[1].headers["cookie"], SESSION, "página com cookie");
    assert_eq!(reqs[2].headers["cookie"], SESSION, "player com cookie");
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
    // Os links de vídeo (/play/ e CDN) não levam cookie: nada de http_headers.
    assert_no_secret(&res);
}

#[tokio::test]
async fn test_flickr_silently_rejected_session_sets_warning_without_new_request() {
    let http = FakeFlickr::new(vec![response(
        200,
        PHOTO_PAGE,
        &body("photo_original"),
        &[],
    )]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies(PHOTO_PAGE, &http, &cookies)
        .await
        .unwrap();
    assert!(res.extra_metadata[COOKIES_EXPIRED_WARNING_KEY]
        .as_str()
        .unwrap()
        .contains("recusados"));
    assert_eq!(http.requests().len(), 1);
    assert_no_secret(&res);
}

#[tokio::test]
async fn test_flickr_silently_rejected_session_does_not_send_cookie_to_player() {
    let http = FakeFlickr::new(vec![
        response(200, VIDEO_PAGE, &body("video_page"), &[]),
        response(200, VIDEO_EMBED, &body("video_embed"), &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies(VIDEO_PAGE, &http, &cookies)
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_some());
    let reqs = http.requests();
    assert!(reqs[0].headers.contains_key("cookie"));
    assert!(
        !reqs[1].headers.contains_key("cookie"),
        "sessão recusada: player sem cookie"
    );
}

#[tokio::test]
async fn test_flickr_anonymous_site_cookies_never_warn() {
    // Só os cookies que o Flickr grava para qualquer visitante: a página anônima é o esperado.
    let http = FakeFlickr::new(vec![response(
        200,
        PHOTO_PAGE,
        &body("photo_original"),
        &[],
    )]);
    let cookies = StaticCookies(Some(
        "xb=123; ccc=abc; localization=pt-br; flrbp=1; flrb=2".to_string(),
    ));
    let res = resolve_with_cookies(PHOTO_PAGE, &http, &cookies)
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
}

#[tokio::test]
async fn test_flickr_refused_cookies_retry_once_without_cookies_and_warn() {
    for refusal in [
        response(403, PHOTO_PAGE, b"", &[]),
        response(401, PHOTO_PAGE, b"", &[]),
        response(
            200,
            "https://identity.flickr.com/login?redir=x",
            b"<html></html>",
            &[],
        ),
    ] {
        let status = refusal.status_code;
        let http = FakeFlickr::new(vec![
            refusal,
            response(200, PHOTO_PAGE, &body("photo_original"), &[]),
        ]);
        let cookies = StaticCookies(Some(SESSION.to_string()));
        let res = resolve_with_cookies(PHOTO_PAGE, &http, &cookies)
            .await
            .unwrap();
        assert!(
            res.extra_metadata
                .get(COOKIES_EXPIRED_WARNING_KEY)
                .is_some(),
            "HTTP {status}"
        );
        let reqs = http.requests();
        assert_eq!(reqs.len(), 2, "HTTP {status}: UMA nova tentativa");
        assert!(reqs[0].headers.contains_key("cookie"));
        assert!(
            !reqs[1].headers.contains_key("cookie"),
            "2ª tentativa sem cookies"
        );
        assert_no_secret(&res);
    }
}

#[tokio::test]
async fn test_flickr_refused_cookies_and_refused_anonymous_is_code_4_without_secret() {
    let http = FakeFlickr::new(vec![
        response(403, PHOTO_PAGE, b"", &[]),
        response(403, PHOTO_PAGE, b"", &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(PHOTO_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    let savor = err.to_savor_error();
    assert_eq!(savor.category, ErrorCategory::Auth);
    assert!(savor.to_string().contains("recusou os cookies"));
    assert!(!format!("{err:?}").contains("SEGREDO"));
    assert_eq!(http.requests().len(), 2, "no máximo 2 pedidos, sem laço");
}

#[tokio::test]
async fn test_flickr_refused_cookies_then_other_error_keeps_that_error() {
    let http = FakeFlickr::new(vec![
        response(403, PHOTO_PAGE, b"", &[]),
        response(429, PHOTO_PAGE, b"", &[("Retry-After", "5")]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(PHOTO_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::RateLimit);
    assert_eq!(http.requests().len(), 2);
}

fn redirect_loop() -> Result<ExtractorHttpResponse, ExtractError> {
    // O que o savor-net devolve no laço /siteauth/ ⇄ foto (medido com cookies inventados).
    Err(ExtractError::Core(SavorError::network(
        "REDIRECT_LIMIT",
        "Too many redirects",
    )))
}

#[tokio::test]
async fn test_flickr_siteauth_redirect_loop_with_cookies_retries_once_without_cookies() {
    let http = FakeFlickr::with_results(vec![
        redirect_loop(),
        Ok(response(200, PHOTO_PAGE, &body("photo_original"), &[])),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies(PHOTO_PAGE, &http, &cookies)
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_some());
    let reqs = http.requests();
    assert_eq!(reqs.len(), 2, "UMA nova tentativa");
    assert!(reqs[0].headers.contains_key("cookie"));
    assert!(!reqs[1].headers.contains_key("cookie"));
    assert_no_secret(&res);

    // Laço também sem cookies: erro de rede (código 6), no máximo 2 pedidos.
    let http = FakeFlickr::with_results(vec![redirect_loop(), redirect_loop()]);
    let err = resolve_with_cookies(PHOTO_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Network);
    assert_eq!(http.requests().len(), 2);
}

#[tokio::test]
async fn test_flickr_redirect_loop_without_cookies_is_network_error_without_retry() {
    let http = FakeFlickr::with_results(vec![redirect_loop()]);
    let err = resolve_with(PHOTO_PAGE, &http).await.unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Network);
    assert_eq!(http.requests().len(), 1);
}
