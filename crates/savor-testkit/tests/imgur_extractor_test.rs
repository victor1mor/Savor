#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator do Imgur (S0294).
//!
//! As fixtures `fixtures/extractors/imgur/*.html` foram gravadas do site real em 30/11/2026 (sem
//! cookie, `User-Agent: Savor/1.0`) e enxutas: das páginas ficou só o `<head>` sem scripts (mais
//! o `window.postDataJSON` das páginas de galeria); do embed do álbum ficaram só as linhas
//! `var images = {...}` e `var title = '...'`. Casos sintéticos (DRM, adulto, erros HTTP) são
//! montados no próprio teste e marcados.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::formats::MediaFormat;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse, MatchScore,
};
use savor_extractors::imgur::{
    parse_album_images, parse_post_data, ImgurUrlType, COOKIES_EXPIRED_WARNING_KEY,
};
use savor_extractors::ImgurExtractor;

const MEDIA_PAGE: &str = "https://imgur.com/A61SaA1";
const GALLERY_PAGE: &str = "https://imgur.com/gallery/6lAn9VQ";
const ALBUM_EMBED: &str = "https://imgur.com/a/iX265HX/embed?pub=true";

fn fixture_dir() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("fixtures").exists() {
        if !current.pop() {
            break;
        }
    }
    current.join("fixtures").join("extractors").join("imgur")
}

/// Lê a fixture com fim de linha normalizado (o Git do Windows pode entregar CRLF).
fn load_html(name: &str) -> String {
    fs::read_to_string(fixture_dir().join(format!("{name}.html")))
        .expect("ler fixture")
        .replace("\r\n", "\n")
}

fn extractor() -> ImgurExtractor {
    ImgurExtractor::new()
}

fn url_of(f: &MediaFormat) -> &str {
    f.url.as_ref().expect("formato com URL").as_str()
}

/// Formato que o Savor escolheria (mesma ordem do `select_best_direct_plan` sem junção:
/// muxed primeiro, senão altura, bitrate e `quality_score`).
fn best_direct(resource: &ResolvedResource) -> &MediaFormat {
    let direct: Vec<&MediaFormat> = resource
        .formats
        .iter()
        .filter(|f| f.protocol == Protocol::Direct && f.url.is_some())
        .collect();
    let key = |f: &&MediaFormat| {
        (
            f.resolution.map_or(0, |r| r.height),
            f.bitrate.map_or(0, |b| b.as_bps()),
            f.quality_score,
        )
    };
    direct
        .iter()
        .copied()
        .filter(|f| f.vcodec.is_some() && f.acodec.is_some())
        .max_by_key(key)
        .or_else(|| direct.iter().copied().max_by_key(key))
        .expect("formato direto")
}

/// Página de galeria sintética com o post dado (para casos que o site real não mostrou).
fn synthetic_gallery_page(post: &serde_json::Value) -> String {
    let inner = serde_json::to_string(post).unwrap();
    let literal = serde_json::to_string(&inner).unwrap();
    format!(
        "<html><head><title>x</title><script>window.postDataJSON={literal}</script></head></html>"
    )
}

fn synthetic_post(id: &str, media: serde_json::Value, is_mature: bool) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "title": "Post sintético",
        "is_album": true,
        "is_mature": is_mature,
        "media": media,
    })
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_imgur_url_routes() {
    let media = |id: &str| Some(ImgurUrlType::Media(id.to_string()));
    let album = |id: &str| Some(ImgurUrlType::Album(id.to_string()));
    let gallery = |id: &str| Some(ImgurUrlType::Gallery(id.to_string()));
    let cases: Vec<(&str, Option<ImgurUrlType>)> = vec![
        ("https://imgur.com/A61SaA1", media("A61SaA1")),
        ("http://www.imgur.com/A61SaA1?utm=x", media("A61SaA1")),
        ("https://m.imgur.com/A61SaA1", media("A61SaA1")),
        (
            "https://imgur.com/mrw-gifv-is-up-running-without-any-bugs-A61SaA1",
            media("A61SaA1"),
        ),
        ("https://i.imgur.com/A61SaA1.gifv", media("A61SaA1")),
        ("https://i.imgur.com/crGpqCV.mp4", media("crGpqCV")),
        ("https://i.imgur.com/2ixBxKK.jpg", media("2ixBxKK")),
        ("https://i.imgur.com/2ixBxKKh.jpg", media("2ixBxKK")),
        ("https://i.imgur.com/j6Orj.png", media("j6Orj")),
        ("https://imgur.com/A61SaA1.mp4", media("A61SaA1")),
        ("https://imgur.com/a/iX265HX", album("iX265HX")),
        ("https://imgur.com/a/enen-no-shouboutai-iX265HX", album("iX265HX")),
        ("https://imgur.com/a/j6Orj", album("j6Orj")),
        ("https://imgur.com/gallery/YcAQlkx", gallery("YcAQlkx")),
        (
            "https://imgur.com/gallery/classic-steve-carell-gif-cracks-me-up-everytime-repost-downvotes-YcAQlkx",
            gallery("YcAQlkx"),
        ),
        ("https://imgur.com/t/unmuted/6lAn9VQ", gallery("6lAn9VQ")),
        (
            "https://imgur.com/t/unmuted/penguins-penguins-6lAn9VQ",
            gallery("6lAn9VQ"),
        ),
        ("http://imgur.com/topic/Aww/ll5Vk", gallery("ll5Vk")),
        ("http://imgur.com/r/aww/VQcQPhM", gallery("VQcQPhM")),
        (
            "https://imgur.com/user/imgur",
            Some(ImgurUrlType::Profile("imgur".to_string())),
        ),
        (
            "https://imgur.com/user/imgur/posts",
            Some(ImgurUrlType::Profile("imgur".to_string())),
        ),
        (
            "https://imgur.com/t/funny",
            Some(ImgurUrlType::Tag("funny".to_string())),
        ),
        (
            "https://imgur.com/r/aww",
            Some(ImgurUrlType::Tag("aww".to_string())),
        ),
        ("https://imgur.com/", None),
        ("https://imgur.com/upload", None),
        ("https://imgur.com/search", None),
        ("https://imgur.com/random", None),
        ("https://imgur.com/abcd", None),
        ("https://imgur.com/abcdefgh", None),
        ("https://imgur.com/a/", None),
        ("https://imgur.com/a/abc/extra", None),
        ("https://imgur.com/A61SaA1/embed", None),
        ("https://i.imgur.com/A61SaA1", None),
        ("https://i.imgur.com/A61SaA1.exe", None),
        ("https://i.imgur.com/a/b.jpg", None),
        ("https://i.stack.imgur.com/A61SaA1.png", None),
        ("https://evil.com/A61SaA1", None),
        ("https://imgur.com.evil.com/A61SaA1", None),
    ];
    for (raw, expected) in cases {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(ImgurExtractor::parse_url_type(&url), expected, "{raw}");
    }
}

#[test]
fn test_imgur_matches_and_descriptor() {
    let ext = extractor();
    assert_eq!(ext.descriptor().id.as_str(), "imgur");
    let hosts: Vec<&str> = ext
        .descriptor()
        .supported_hosts
        .iter()
        .map(|h| h.as_str())
        .collect();
    assert_eq!(
        hosts,
        vec!["imgur.com", "www.imgur.com", "m.imgur.com", "i.imgur.com"]
    );
    let score = |raw: &str| ext.matches(&CanonicalUrl::parse(raw).unwrap());
    assert_eq!(score(MEDIA_PAGE), MatchScore::Exact(100));
    assert_eq!(score("https://imgur.com/a/iX265HX"), MatchScore::Exact(100));
    assert_eq!(score(GALLERY_PAGE), MatchScore::Exact(100));
    assert_eq!(
        score("https://i.imgur.com/A61SaA1.gifv"),
        MatchScore::Exact(100)
    );
    assert_eq!(score("https://imgur.com/user/imgur"), MatchScore::High(90));
    assert_eq!(score("https://imgur.com/upload"), MatchScore::Low(20));
    assert_eq!(score("https://example.com/A61SaA1"), MatchScore::None);
    assert_eq!(score("https://i.stack.imgur.com/x.png"), MatchScore::None);
}

// ============================================================================
// Item único (página pública, metatags)
// ============================================================================

#[test]
fn test_imgur_media_page_gif_gives_mp4_and_original_gif() {
    let res = extractor()
        .parse_media_page(&load_html("media_video_page"), "A61SaA1")
        .unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.title, "MRW gifv is up and running without any bugs");
    assert_eq!(res.identity.content_id.as_str(), "A61SaA1");
    assert_eq!(res.canonical_url.as_str(), MEDIA_PAGE);
    let best = best_direct(&res);
    assert_eq!(url_of(best), "https://i.imgur.com/A61SaA1.mp4");
    assert_eq!(best.ext, "mp4");
    let r = best.resolution.unwrap();
    assert_eq!((r.width, r.height), (916, 390));
    let gif = res.formats.iter().find(|f| f.ext == "gif").unwrap();
    assert_eq!(url_of(gif), "https://i.imgur.com/A61SaA1.gif");
    assert_eq!(
        res.thumbnails[0].url.as_str(),
        "https://i.imgur.com/A61SaA1h.jpg"
    );
}

#[test]
fn test_imgur_media_page_mp4_upload() {
    let res = extractor()
        .parse_media_page(&load_html("media_mp4_page"), "zV03bd5")
        .unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.title, "Ive - Liz");
    assert_eq!(res.formats.len(), 1, "sem GIF: o original já é MP4");
    let best = best_direct(&res);
    assert_eq!(url_of(best), "https://i.imgur.com/zV03bd5.mp4");
    let r = best.resolution.unwrap();
    assert_eq!((r.width, r.height), (480, 854));
}

#[test]
fn test_imgur_media_page_image_original_without_fb_crop() {
    let res = extractor()
        .parse_media_page(&load_html("media_image_page"), "2ixBxKK")
        .unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    assert_eq!(res.title, "Ye be warned!");
    assert_eq!(res.formats.len(), 1);
    let fmt = &res.formats[0];
    assert_eq!(
        url_of(fmt),
        "https://i.imgur.com/2ixBxKK.jpeg",
        "sem o ?fb do Facebook"
    );
    assert_eq!(fmt.ext, "jpg");
    assert_eq!(fmt.media_kind, MediaKind::Image);
    assert!(
        fmt.resolution.is_none(),
        "600x315 é o recorte do Facebook, não a imagem"
    );
}

#[test]
fn test_imgur_not_found_page_is_skeleton_without_title() {
    let err = extractor()
        .parse_media_page(&load_html("not_found_page"), "zzzzzzz")
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não encontrado")),
        "{err:?}"
    );
}

#[test]
fn test_imgur_media_page_ignores_media_outside_cdn() {
    let html = "<html><head><title>x</title>\
        <meta property=\"og:title\" content=\"x\">\
        <meta name=\"twitter:player:stream\" content=\"https://evil.example/x.mp4\">\
        <meta property=\"og:image\" content=\"http://i.imgur.com/abcdefg.jpg?fb\">\
        </head></html>";
    let err = extractor().parse_media_page(html, "abcdefg").unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("nem vídeo")),
        "{err:?}"
    );
}

// ============================================================================
// Post da galeria (window.postDataJSON)
// ============================================================================

#[test]
fn test_imgur_post_data_reader() {
    let post = parse_post_data(&load_html("gallery_album_page")).unwrap();
    assert_eq!(post["id"], "6lAn9VQ");
    assert_eq!(post["media"].as_array().unwrap().len(), 3);
    assert_eq!(
        post["account"]["avatar_url"],
        "https://i.imgur.com/zVgMS11_d.png?maxwidth=290&fidelity=grand"
    );
    assert!(parse_post_data("<script>window.postDataJSON=\"{quebrado\"</script>").is_none());
    assert!(parse_post_data("<script>window.postDataJSON=\"[1,2]\"</script>").is_none());
    assert!(parse_post_data("<html></html>").is_none());
}

#[test]
fn test_imgur_gallery_album_keeps_author_order() {
    let res = extractor()
        .parse_gallery_page(&load_html("gallery_album_page"), "6lAn9VQ")
        .unwrap()
        .unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert_eq!(res.title, "Penguins !");
    assert_eq!(res.canonical_url.as_str(), GALLERY_PAGE);
    assert_eq!(res.creator.as_ref().unwrap().name, "Death2Pixels");
    let ids: Vec<&str> = res
        .children
        .iter()
        .map(|c| c.identity.content_id.as_str())
        .collect();
    assert_eq!(ids, vec!["3inf5ZW", "ejQsvLp", "3WRggtZ"]);
    for child in &res.children {
        assert_eq!(child.kind, MediaKind::Video);
        let best = best_direct(child);
        assert_eq!(
            url_of(best),
            format!("https://i.imgur.com/{}.mp4", child.identity.content_id)
        );
        assert_eq!(best.acodec.as_deref(), Some("aac"), "has_sound: true");
        let r = best.resolution.unwrap();
        assert_eq!((r.width, r.height), (854, 854));
    }
    assert_eq!(
        res.children[0].formats[0].byte_count.unwrap().as_u64(),
        5_975_387
    );
    assert_eq!(res.children[0].title, "Penguins ! [Item 1]");
    assert_eq!(res.children[2].extra_metadata["duration"], 14.04);
}

#[test]
fn test_imgur_gallery_single_gif_prefers_mp4_and_keeps_gif() {
    let res = extractor()
        .parse_gallery_page(&load_html("gallery_gif_page"), "YcAQlkx")
        .unwrap()
        .unwrap();
    assert_eq!(res.kind, MediaKind::Video, "um item só: sem galeria");
    assert_eq!(res.identity.content_id.as_str(), "YcAQlkx");
    assert_eq!(res.creator.as_ref().unwrap().name, "wittyusernamehere");
    let best = best_direct(&res);
    assert_eq!(url_of(best), "https://i.imgur.com/YcAQlkx.mp4");
    assert_eq!(best.acodec.as_deref(), Some("none"), "has_sound: false");
    let gif = res.formats.iter().find(|f| f.ext == "gif").unwrap();
    assert_eq!(url_of(gif), "https://i.imgur.com/YcAQlkx.gif");
    assert_eq!(gif.byte_count.unwrap().as_u64(), 1_836_061);
}

#[test]
fn test_imgur_gallery_page_without_post_data_is_none() {
    let res = extractor()
        .parse_gallery_page(&load_html("not_found_page"), "zzzzzzz")
        .unwrap();
    assert!(res.is_none());
}

#[test]
fn test_imgur_gallery_page_with_other_post_fails() {
    let err = extractor()
        .parse_gallery_page(&load_html("gallery_gif_page"), "6lAn9VQ")
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("outro post")));
}

#[test]
fn test_imgur_synthetic_drm_marker_is_refused_code_5() {
    // Sintético: o Imgur real não usa DRM.
    let post = synthetic_post(
        "abcdefg",
        serde_json::json!([{"id": "abcdefg", "type": "video", "url": "https://i.imgur.com/abcdefg.mp4", "drm": {"widevine": true}}]),
        false,
    );
    let err = extractor()
        .parse_gallery_page(&synthetic_gallery_page(&post), "abcdefg")
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);
}

#[test]
fn test_imgur_synthetic_mature_without_media_is_code_4() {
    // Sintético: nenhum post adulto foi medido ao vivo.
    let post = synthetic_post("abcdefg", serde_json::json!([]), true);
    let err = extractor()
        .parse_gallery_page(&synthetic_gallery_page(&post), "abcdefg")
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Auth);
    assert!(err.to_string().contains("adulto"));

    let post = synthetic_post("abcdefg", serde_json::json!([]), false);
    let err = extractor()
        .parse_gallery_page(&synthetic_gallery_page(&post), "abcdefg")
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não tem imagem")));
}

#[test]
fn test_imgur_synthetic_media_outside_cdn_is_refused() {
    let post = synthetic_post(
        "abcdefg",
        serde_json::json!([{"id": "abcdefg", "type": "image", "url": "https://evil.example/abcdefg.jpg"}]),
        false,
    );
    let err = extractor()
        .parse_gallery_page(&synthetic_gallery_page(&post), "abcdefg")
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("endereço válido")));
}

#[test]
fn test_imgur_synthetic_static_image_in_post() {
    let post = synthetic_post(
        "abcdefg",
        serde_json::json!([{"id": "abcdefg", "type": "image", "mime_type": "image/png", "url": "https://i.imgur.com/abcdefg.png", "width": 800, "height": 600, "size": 1234, "metadata": {"title": "Foto", "is_animated": false}}]),
        false,
    );
    let res = extractor()
        .parse_gallery_page(&synthetic_gallery_page(&post), "abcdefg")
        .unwrap()
        .unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    assert_eq!(res.title, "Foto");
    assert_eq!(url_of(&res.formats[0]), "https://i.imgur.com/abcdefg.png");
    assert_eq!(res.formats[0].ext, "png");
}

// ============================================================================
// Álbum (embed público)
// ============================================================================

#[test]
fn test_imgur_album_images_reader() {
    let data = parse_album_images(&load_html("album_embed_gifs")).unwrap();
    assert_eq!(data["count"], 2);
    assert!(parse_album_images("<script>var images = {\"count\":1}</script>").is_none());
    assert!(parse_album_images("<script>var images = quebrado</script>").is_none());
}

#[test]
fn test_imgur_album_of_gifs_uses_embed_rule_for_mp4() {
    let res = extractor()
        .parse_album_embed(&load_html("album_embed_gifs"), "iX265HX")
        .unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert_eq!(res.title, "enen-no-shouboutai");
    assert_eq!(res.canonical_url.as_str(), "https://imgur.com/a/iX265HX");
    let ids: Vec<&str> = res
        .children
        .iter()
        .map(|c| c.identity.content_id.as_str())
        .collect();
    assert_eq!(ids, vec!["Aa2IZ5m", "TO52EIJ"]);
    let first = &res.children[0];
    assert_eq!(first.kind, MediaKind::Video);
    assert_eq!(
        url_of(best_direct(first)),
        "https://i.imgur.com/Aa2IZ5m.mp4"
    );
    let gif = first.formats.iter().find(|f| f.ext == "gif").unwrap();
    assert_eq!(url_of(gif), "https://i.imgur.com/Aa2IZ5m.gif");
    assert_eq!(gif.byte_count.unwrap().as_u64(), 7_282_047);
    assert_eq!(first.extra_metadata["description"], "Suppress fire");
}

#[test]
fn test_imgur_album_of_images_keeps_order_and_original() {
    let res = extractor()
        .parse_album_embed(&load_html("album_embed_images"), "j6Orj")
        .unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert_eq!(
        res.title,
        "A Literary Analysis of \"Star Wars: The Force Awakens\""
    );
    assert_eq!(res.children.len(), 12);
    assert_eq!(res.extra_metadata["album_count"], 12);
    assert!(res.extra_metadata.get("album_incomplete_warning").is_none());
    let first = &res.children[0];
    assert_eq!(first.kind, MediaKind::Image);
    assert_eq!(first.identity.content_id.as_str(), "2ixBxKK");
    assert_eq!(first.title, "Ye be warned!");
    assert_eq!(url_of(&first.formats[0]), "https://i.imgur.com/2ixBxKK.jpg");
    let r = first.formats[0].resolution.unwrap();
    assert_eq!((r.width, r.height), (5120, 2560));
    assert_eq!(first.formats[0].byte_count.unwrap().as_u64(), 505_832);
    assert_eq!(res.children[1].identity.content_id.as_str(), "cdqarj9");
    assert_eq!(
        res.children[2].title,
        "\"This will begin to make things right.\""
    );
}

#[test]
fn test_imgur_album_title_ignores_other_title_assignments() {
    let html = "<script>url = 'https://www.reddit.com/submit?title=' + encodeURIComponent(title) + '&url=';\n\
        var images = {\"count\":3,\"images\":[{\"hash\":\"abcdefg\",\"ext\":\".jpg\",\"animated\":false,\"width\":10,\"height\":10}]},\n\
        var title = 'It\\'s &amp; ok';</script>";
    let res = extractor().parse_album_embed(html, "abcde").unwrap();
    assert_eq!(res.title, "It's & ok");
    assert_eq!(res.kind, MediaKind::Image, "um item só: sem galeria");
    assert!(res.extra_metadata["album_incomplete_warning"]
        .as_str()
        .unwrap()
        .contains("1 de 3"));
}

#[test]
fn test_imgur_album_embed_without_images_fails_clearly() {
    let err = extractor()
        .parse_album_embed("<html></html>", "abcde")
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("sem a lista")));
    let err = extractor()
        .parse_album_embed(
            "<script>var images = {\"count\":0,\"images\":[]}</script>",
            "abcde",
        )
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não tem imagem")));
    let err = extractor()
        .parse_album_embed(
            "<script>var images = {\"images\":[{\"hash\":\"../x\",\"ext\":\".jpg\"}]}</script>",
            "abcde",
        )
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("endereço válido")));
}

// ============================================================================
// Rede simulada
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

struct FakeImgur {
    responses: Mutex<VecDeque<ExtractorHttpResponse>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeImgur {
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
impl ExtractorHttpClient for FakeImgur {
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

struct StaticCookies(Option<String>);

impl ExtractorCookieStore for StaticCookies {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        // Simula o escopo do arquivo Netscape (.imgur.com): o CDN i.imgur.com também casaria,
        // e mesmo assim o extrator nunca pede nada a ele.
        let host = url.split("://").nth(1)?.split('/').next()?;
        if host == "imgur.com" || host.ends_with(".imgur.com") {
            self.0.clone()
        } else {
            None
        }
    }
}

async fn resolve_with_cookies(
    url: &str,
    http: &FakeImgur,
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

async fn resolve_with(url: &str, http: &FakeImgur) -> Result<ResolvedResource, ExtractError> {
    resolve_with_cookies(url, http, &StaticCookies(None)).await
}

fn page(name: &str) -> Vec<u8> {
    load_html(name).into_bytes()
}

#[tokio::test]
async fn test_imgur_resolve_media_fetches_public_page_with_savor_agent() {
    let http = FakeImgur::new(vec![response(
        200,
        MEDIA_PAGE,
        &page("media_video_page"),
        &[],
    )]);
    let res = resolve_with(
        "https://imgur.com/mrw-gifv-is-up-running-without-any-bugs-A61SaA1?utm_source=x",
        &http,
    )
    .await
    .unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, MEDIA_PAGE, "sem título e sem rastreio");
    assert_eq!(reqs[0].headers["user-agent"], "Savor/1.0");
    assert!(reqs[0].headers["accept"].contains("text/html"));
    assert!(!reqs[0].headers.contains_key("cookie"));
    assert!(!reqs.iter().any(|r| r.url.contains("api.imgur.com")));
    assert!(!reqs.iter().any(|r| r.url.contains("client_id")));
}

#[tokio::test]
async fn test_imgur_cdn_link_and_gifv_resolve_through_the_page() {
    for raw in [
        "https://i.imgur.com/A61SaA1.gifv",
        "https://i.imgur.com/A61SaA1h.jpg",
    ] {
        let http = FakeImgur::new(vec![response(
            200,
            MEDIA_PAGE,
            &page("media_video_page"),
            &[],
        )]);
        let res = resolve_with(raw, &http).await.unwrap();
        assert_eq!(url_of(best_direct(&res)), "https://i.imgur.com/A61SaA1.mp4");
        assert_eq!(http.requests()[0].url, MEDIA_PAGE, "{raw}");
    }
}

#[tokio::test]
async fn test_imgur_cdn_image_link_keeps_original_and_deleted_is_code_6() {
    // Imagem que existe: sai o arquivo original do i.imgur.com.
    let http = FakeImgur::new(vec![response(
        200,
        "https://imgur.com/2ixBxKK",
        &page("media_image_page"),
        &[],
    )]);
    let res = resolve_with("https://i.imgur.com/2ixBxKK.jpg", &http)
        .await
        .unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    assert_eq!(url_of(&res.formats[0]), "https://i.imgur.com/2ixBxKK.jpeg");
    assert_eq!(http.requests()[0].url, "https://imgur.com/2ixBxKK");

    // Apagada (medido: o CDN manda para removed.png e a página vem como esqueleto):
    // "não encontrado", código 6, sem baixar a imagem de "removido".
    let http = FakeImgur::new(vec![response(
        200,
        "https://imgur.com/zzzzzzz",
        &page("not_found_page"),
        &[],
    )]);
    let err = resolve_with("https://i.imgur.com/zzzzzzz.jpg", &http)
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Extract);
    assert!(err.to_string().contains("não encontrado"), "{err}");
    assert!(!http
        .requests()
        .iter()
        .any(|r| r.url.contains("i.imgur.com")));
}

#[tokio::test]
async fn test_imgur_resolve_gallery_uses_post_data() {
    let http = FakeImgur::new(vec![response(
        200,
        GALLERY_PAGE,
        &page("gallery_album_page"),
        &[],
    )]);
    let res = resolve_with(
        "https://imgur.com/t/unmuted/penguins-penguins-6lAn9VQ",
        &http,
    )
    .await
    .unwrap();
    assert_eq!(res.children.len(), 3);
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, GALLERY_PAGE);
}

#[tokio::test]
async fn test_imgur_gallery_without_post_falls_back_to_album_then_media() {
    // Medido: /gallery/<id> de item que não está na galeria responde 200 com o esqueleto.
    let http = FakeImgur::new(vec![
        response(200, GALLERY_PAGE, &page("not_found_page"), &[]),
        response(200, ALBUM_EMBED, &page("album_embed_gifs"), &[]),
    ]);
    let res = resolve_with("https://imgur.com/gallery/iX265HX", &http)
        .await
        .unwrap();
    assert_eq!(res.children.len(), 2);
    assert_eq!(http.requests()[1].url, ALBUM_EMBED);

    let http = FakeImgur::new(vec![
        response(
            200,
            "https://imgur.com/gallery/A61SaA1",
            &page("not_found_page"),
            &[],
        ),
        response(404, "https://imgur.com/a/A61SaA1/embed?pub=true", b"", &[]),
        response(200, MEDIA_PAGE, &page("media_video_page"), &[]),
    ]);
    let res = resolve_with("https://imgur.com/gallery/A61SaA1", &http)
        .await
        .unwrap();
    assert_eq!(res.identity.content_id.as_str(), "A61SaA1");
    let urls: Vec<String> = http.requests().into_iter().map(|r| r.url).collect();
    assert_eq!(
        urls,
        vec![
            "https://imgur.com/gallery/A61SaA1",
            "https://imgur.com/a/A61SaA1/embed?pub=true",
            MEDIA_PAGE
        ]
    );

    let http = FakeImgur::new(vec![
        response(
            200,
            "https://imgur.com/gallery/zzzzzzz",
            &page("not_found_page"),
            &[],
        ),
        response(404, "https://imgur.com/a/zzzzzzz/embed?pub=true", b"", &[]),
        response(
            200,
            "https://imgur.com/zzzzzzz",
            &page("not_found_page"),
            &[],
        ),
    ]);
    let err = resolve_with("https://imgur.com/gallery/zzzzzzz", &http)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("não encontrado"));
    assert_eq!(http.requests().len(), 3, "no máximo 3 páginas, sem laço");
}

#[tokio::test]
async fn test_imgur_resolve_album_uses_public_embed() {
    let http = FakeImgur::new(vec![response(
        200,
        ALBUM_EMBED,
        &page("album_embed_gifs"),
        &[],
    )]);
    let res = resolve_with("https://imgur.com/a/enen-no-shouboutai-iX265HX", &http)
        .await
        .unwrap();
    assert_eq!(res.children.len(), 2);
    assert_eq!(http.requests()[0].url, ALBUM_EMBED);

    let http = FakeImgur::new(vec![response(404, ALBUM_EMBED, b"", &[])]);
    let err = resolve_with("https://imgur.com/a/iX265HX", &http)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("não encontrado"));
    assert_eq!(err.to_savor_error().category, ErrorCategory::Extract);
}

#[tokio::test]
async fn test_imgur_http_error_matrix() {
    // (resposta, categoria, trecho esperado na mensagem)
    let cases: Vec<(ExtractorHttpResponse, ErrorCategory, &str)> = vec![
        (
            response(404, MEDIA_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            response(410, MEDIA_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            response(200, MEDIA_PAGE, &page("not_found_page"), &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            response(429, MEDIA_PAGE, b"", &[("Retry-After", "30")]),
            ErrorCategory::RateLimit,
            "30 segundos",
        ),
        (
            response(
                429,
                MEDIA_PAGE,
                b"",
                &[("Retry-After", "Wed, 02 Dec 2026 10:00:00 GMT")],
            ),
            ErrorCategory::RateLimit,
            "Wed, 02 Dec 2026 10:00:00 GMT",
        ),
        (
            response(
                429,
                MEDIA_PAGE,
                b"",
                &[("Retry-After", "<script>x</script>")],
            ),
            ErrorCategory::RateLimit,
            "mais tarde",
        ),
        (
            response(500, MEDIA_PAGE, b"", &[]),
            ErrorCategory::Network,
            "HTTP 500",
        ),
        (
            response(503, MEDIA_PAGE, b"", &[]),
            ErrorCategory::Network,
            "HTTP 503",
        ),
        (
            response(418, MEDIA_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "HTTP 418",
        ),
        (
            response(401, MEDIA_PAGE, b"", &[]),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            response(403, MEDIA_PAGE, b"", &[]),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            response(
                200,
                "https://imgur.com/signin?redirect=%2FA61SaA1",
                b"",
                &[],
            ),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            response(
                200,
                MEDIA_PAGE,
                b"<html><head><title>x</title></head></html>",
                &[],
            ),
            ErrorCategory::Extract,
            "nem vídeo",
        ),
    ];
    for (resp, category, needle) in cases {
        let status = resp.status_code;
        let http = FakeImgur::new(vec![resp]);
        let err = resolve_with(MEDIA_PAGE, &http).await.unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, category, "HTTP {status}: {err:?}");
        assert!(savor.to_string().contains(needle), "HTTP {status}: {savor}");
        assert!(!savor.to_string().contains("<script>"), "HTTP {status}");
        assert_eq!(http.requests().len(), 1, "sem repetição para HTTP {status}");
    }
}

#[tokio::test]
async fn test_imgur_gallery_rate_limit_stops_without_fallback() {
    let http = FakeImgur::new(vec![response(
        429,
        GALLERY_PAGE,
        b"",
        &[("Retry-After", "5")],
    )]);
    let err = resolve_with(GALLERY_PAGE, &http).await.unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::RateLimit);
    assert_eq!(http.requests().len(), 1);
}

#[tokio::test]
async fn test_imgur_refused_routes_do_not_touch_network() {
    for url in [
        "https://imgur.com/user/imgur",
        "https://imgur.com/user/imgur/posts",
        "https://imgur.com/t/funny",
        "https://imgur.com/r/aww",
        "https://imgur.com/upload",
        "https://imgur.com/",
    ] {
        let http = FakeImgur::new(Vec::new());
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

const SESSION: &str = "accesstoken=SEGREDO_AT_S0294_NAO_VAZAR; IMGURSESSION=SEGREDO_SESS_S0294";

fn assert_no_secret(res: &ResolvedResource) {
    let json = serde_json::to_string(res).unwrap();
    assert!(!json.contains("SEGREDO"), "cookie vazou no recurso");
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
    for child in &res.children {
        assert!(child.formats.iter().all(|f| f.http_headers.is_none()));
    }
}

#[tokio::test]
async fn test_imgur_cookie_only_on_page_requests_never_cdn() {
    let http = FakeImgur::new(vec![
        response(200, GALLERY_PAGE, &page("not_found_page"), &[]),
        response(200, ALBUM_EMBED, &page("album_embed_gifs"), &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies("https://imgur.com/gallery/iX265HX", &http, &cookies)
        .await
        .unwrap();
    let reqs = http.requests();
    assert_eq!(reqs.len(), 2);
    for r in &reqs {
        assert!(r.url.starts_with("https://imgur.com/"), "{}", r.url);
        assert_eq!(r.headers["cookie"], SESSION);
    }
    assert!(!reqs.iter().any(|r| r.url.contains("i.imgur.com")));
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
    assert_no_secret(&res);
}

#[tokio::test]
async fn test_imgur_refused_cookies_retry_once_without_cookies_and_warn() {
    for refusal in [
        response(403, MEDIA_PAGE, b"", &[]),
        response(401, MEDIA_PAGE, b"", &[]),
        response(200, "https://imgur.com/signin", b"<html></html>", &[]),
    ] {
        let status = refusal.status_code;
        let http = FakeImgur::new(vec![
            refusal,
            response(200, MEDIA_PAGE, &page("media_video_page"), &[]),
        ]);
        let cookies = StaticCookies(Some(SESSION.to_string()));
        let res = resolve_with_cookies(MEDIA_PAGE, &http, &cookies)
            .await
            .unwrap();
        assert!(
            res.extra_metadata[COOKIES_EXPIRED_WARNING_KEY]
                .as_str()
                .unwrap()
                .contains("recusados"),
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
async fn test_imgur_refused_cookies_are_not_sent_again_in_the_fallback_chain() {
    let http = FakeImgur::new(vec![
        response(403, GALLERY_PAGE, b"", &[]),
        response(200, GALLERY_PAGE, &page("not_found_page"), &[]),
        response(200, ALBUM_EMBED, &page("album_embed_gifs"), &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies("https://imgur.com/gallery/iX265HX", &http, &cookies)
        .await
        .unwrap();
    let reqs = http.requests();
    assert_eq!(reqs.len(), 3);
    assert!(reqs[0].headers.contains_key("cookie"));
    assert!(!reqs[1].headers.contains_key("cookie"));
    assert!(
        !reqs[2].headers.contains_key("cookie"),
        "embed sem os cookies recusados"
    );
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_some());
}

#[tokio::test]
async fn test_imgur_refused_cookies_and_refused_anonymous_is_code_4_without_secret() {
    let http = FakeImgur::new(vec![
        response(403, MEDIA_PAGE, b"", &[]),
        response(403, MEDIA_PAGE, b"", &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(MEDIA_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    let savor = err.to_savor_error();
    assert_eq!(savor.category, ErrorCategory::Auth);
    assert!(savor.to_string().contains("recusou os cookies"));
    assert!(!format!("{err:?}").contains("SEGREDO"));
    assert_eq!(http.requests().len(), 2, "no máximo 2 pedidos, sem laço");
}

#[tokio::test]
async fn test_imgur_refused_cookies_then_other_error_keeps_that_error() {
    let http = FakeImgur::new(vec![
        response(403, MEDIA_PAGE, b"", &[]),
        response(429, MEDIA_PAGE, b"", &[("Retry-After", "5")]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(MEDIA_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::RateLimit);
    assert_eq!(http.requests().len(), 2);
}

#[tokio::test]
async fn test_imgur_accepted_cookies_give_no_warning() {
    // Medido: com cookies inventados a página pública volta idêntica; sem recusa, sem aviso.
    let http = FakeImgur::new(vec![response(
        200,
        GALLERY_PAGE,
        &page("gallery_album_page"),
        &[],
    )]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies(GALLERY_PAGE, &http, &cookies)
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
    assert_no_secret(&res);
}
