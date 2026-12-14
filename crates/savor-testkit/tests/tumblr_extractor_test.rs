#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator do Tumblr (S0324).
//!
//! As fixtures `fixtures/extractors/tumblr/*.html` foram gravadas do site real em 01/12/2026 (sem
//! cookie, `User-Agent: Savor/1.0`, a partir do Brasil) e enxutas: de cada página ficou só o
//! `<script id="___INITIAL_STATE___">` com os campos do post que o extrator lê (sem o
//! `API_TOKEN`, sem `csrfToken`, textos cortados). `blog_challenge_page.html` é o começo da
//! página de desafio anti-robô que `<blog>.tumblr.com/post/<id>` devolve. Casos sintéticos
//! (sensível, DRM, erros HTTP, sessão aberta) são montados no próprio teste e marcados.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::formats::MediaFormat;
use savor_domain::media::MediaKind;
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse, MatchScore,
};
use savor_extractors::tumblr::{
    page_is_logged_in, parse_initial_state, TumblrUrlType, COOKIES_EXPIRED_WARNING_KEY,
};
use savor_extractors::TumblrExtractor;

const VIDEO_PAGE: &str = "https://www.tumblr.com/maskofthedragon/626907179849564160";
const VIDEO_PAGE_FINAL: &str =
    "https://www.tumblr.com/maskofthedragon/626907179849564160/mona-talking-in-english";

fn fixture_dir() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("fixtures").exists() {
        if !current.pop() {
            break;
        }
    }
    current.join("fixtures").join("extractors").join("tumblr")
}

/// Lê a fixture com fim de linha normalizado (o Git do Windows pode entregar CRLF).
fn load_html(name: &str) -> String {
    fs::read_to_string(fixture_dir().join(format!("{name}.html")))
        .expect("ler fixture")
        .replace("\r\n", "\n")
}

fn extractor() -> TumblrExtractor {
    TumblrExtractor::new()
}

fn url_of(f: &MediaFormat) -> &str {
    f.url.as_ref().expect("formato com URL").as_str()
}

fn parse(name: &str, blog: &str, id: &str) -> Result<ResolvedResource, ExtractError> {
    extractor().parse_post_page(&load_html(name), blog, id)
}

/// Página sintética: o estado de uma fixture real, alterado por `edit` (casos que o site real
/// não mostrou sem login ou sem conteúdo adulto).
fn edited_page(name: &str, edit: impl FnOnce(&mut serde_json::Value)) -> String {
    let mut state = parse_initial_state(&load_html(name)).expect("estado da fixture");
    edit(&mut state);
    format!(
        "<html><head><title>x</title></head><body><script type=\"application/json\" id=\"___INITIAL_STATE___\">{}</script></body></html>",
        serde_json::to_string(&state).unwrap()
    )
}

fn first_post(state: &mut serde_json::Value) -> &mut serde_json::Value {
    state
        .pointer_mut("/PeeprRoute/initialTimeline/objects/0")
        .expect("post")
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_tumblr_url_routes() {
    let post = |blog: &str, id: &str| {
        Some(TumblrUrlType::Post {
            blog: blog.to_string(),
            id: id.to_string(),
        })
    };
    let cases: Vec<(&str, Option<TumblrUrlType>)> = vec![
        (
            "https://www.tumblr.com/maskofthedragon/626907179849564160",
            post("maskofthedragon", "626907179849564160"),
        ),
        (
            "https://www.tumblr.com/maskofthedragon/626907179849564160/mona-talking-in-english?source=share",
            post("maskofthedragon", "626907179849564160"),
        ),
        (
            "http://tumblr.com/nasa/828471464226406400",
            post("nasa", "828471464226406400"),
        ),
        (
            "https://www.tumblr.com/NASA/828471464226406400",
            post("nasa", "828471464226406400"),
        ),
        (
            "https://maskofthedragon.tumblr.com/post/626907179849564160",
            post("maskofthedragon", "626907179849564160"),
        ),
        (
            "https://staff.tumblr.com/post/818408523445731328/slug-qualquer",
            post("staff", "818408523445731328"),
        ),
        (
            "https://blog-com-hifen.tumblr.com/post/1",
            post("blog-com-hifen", "1"),
        ),
        // CDN e outros sites: não são do extrator.
        ("https://64.media.tumblr.com/a/b/s2048x3072/c.jpg", None),
        (
            "https://va.media.tumblr.com/tumblr_qfbsolGm3H1r8hd26_720.mp4",
            None,
        ),
        ("https://assets.tumblr.com/x.js", None),
        ("https://api.tumblr.com/v2/blog/nasa/posts", None),
        ("https://tumblr.com.example.org/nasa/1", None),
        ("https://www.youtube.com/watch?v=jNQXAC9IVRw", None),
    ];
    for (raw, expected) in cases {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(TumblrExtractor::parse_url_type(&url), expected, "{raw}");
    }
}

#[test]
fn test_tumblr_unsupported_routes_are_ours_and_refused() {
    for raw in [
        "https://www.tumblr.com/nasa",
        "https://www.tumblr.com/nasa/tagged/moon",
        "https://www.tumblr.com/tagged/space",
        "https://www.tumblr.com/search/space",
        "https://www.tumblr.com/dashboard",
        "https://www.tumblr.com/explore/trending",
        "https://www.tumblr.com/",
        "https://nasa.tumblr.com/",
        "https://nasa.tumblr.com/tagged/moon",
        "https://nasa.tumblr.com/page/2",
        "https://nasa.tumblr.com/post/nao-numero",
    ] {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert!(
            matches!(
                TumblrExtractor::parse_url_type(&url),
                Some(TumblrUrlType::Unsupported(ref m)) if m.contains("ainda não suportad")
            ),
            "{raw}"
        );
        assert_eq!(extractor().matches(&url), MatchScore::High(90), "{raw}");
    }
}

#[test]
fn test_tumblr_matches_and_descriptor() {
    let ext = extractor();
    let m = |raw: &str| ext.matches(&CanonicalUrl::parse(raw).unwrap());
    assert_eq!(m(VIDEO_PAGE), MatchScore::Exact(100));
    assert_eq!(
        m("https://maskofthedragon.tumblr.com/post/626907179849564160"),
        MatchScore::Exact(100)
    );
    assert_eq!(m("https://64.media.tumblr.com/a/b/c.pnj"), MatchScore::None);
    assert_eq!(m("https://example.com/unsupported"), MatchScore::None);
    let d = ext.descriptor();
    assert_eq!(d.id.as_str(), "tumblr");
    let hosts: Vec<&str> = d.supported_hosts.iter().map(|h| h.as_str()).collect();
    assert_eq!(hosts, vec!["tumblr.com", "www.tumblr.com"]);
    assert!(TumblrExtractor::is_supported_host("nasa.tumblr.com"));
    assert!(!TumblrExtractor::is_supported_host("va.media.tumblr.com"));
    assert!(!TumblrExtractor::is_supported_host("www.tumblr.com.evil"));
}

// ============================================================================
// Leitura das páginas reais
// ============================================================================

#[test]
fn test_tumblr_state_reader_and_logged_in_flag() {
    let state = parse_initial_state(&load_html("post_video")).unwrap();
    assert_eq!(state["routeName"], "peepr-blog-permalink");
    assert_eq!(page_is_logged_in(&load_html("post_video")), Some(false));
    assert!(parse_initial_state("<html>sem estado</html>").is_none());
    assert!(parse_initial_state(&load_html("blog_challenge_page")).is_none());
}

#[test]
fn test_tumblr_video_post_uses_media_url_with_real_resolution() {
    let res = parse("post_video", "maskofthedragon", "626907179849564160").unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), "626907179849564160");
    assert_eq!(res.canonical_url.as_str(), VIDEO_PAGE);
    assert_eq!(
        res.creator.as_ref().unwrap().name,
        "maskofthedragon",
        "autor"
    );
    assert_eq!(res.formats.len(), 1, "media.url e url do bloco são iguais");
    let f = &res.formats[0];
    assert_eq!(
        url_of(f),
        "https://va.media.tumblr.com/tumblr_qfbsolGm3H1r8hd26_720.mp4"
    );
    // O NPF diz 1920x1080 (o envio); o arquivo `_720` tem 1280x720 (medido com ffprobe).
    let r = f.resolution.unwrap();
    assert_eq!((r.width, r.height), (1280, 720));
    assert!(f.http_headers.is_none());
    assert_eq!(res.extra_metadata["is_reblog"], false);
    assert!(res.title.contains("talking"));
    assert!(res
        .thumbnails
        .iter()
        .any(|t| t.url.as_str().contains("64.media.tumblr.com")));
}

#[test]
fn test_tumblr_image_post_takes_largest_variant() {
    let res = parse("post_image", "nasa", "828471464226406400").unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    assert_eq!(res.formats.len(), 1);
    let f = &res.formats[0];
    assert!(url_of(f).contains("/s2048x3072/"), "{}", url_of(f));
    assert_eq!(f.ext, "jpg");
    let r = f.resolution.unwrap();
    assert_eq!((r.width, r.height), (2048, 2048));
}

#[test]
fn test_tumblr_mixed_post_is_gallery_in_post_order() {
    let res = parse("post_mixed_gallery", "nasa", "830641383076446208").unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    let kinds: Vec<MediaKind> = res.children.iter().map(|c| c.kind.clone()).collect();
    assert_eq!(
        kinds,
        vec![MediaKind::Video, MediaKind::Image, MediaKind::Image],
        "vídeo, GIF e foto, na ordem do post"
    );
    let ids: Vec<&str> = res
        .children
        .iter()
        .map(|c| c.identity.content_id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec![
            "830641383076446208_1",
            "830641383076446208_2",
            "830641383076446208_3"
        ]
    );
    // Vídeo: media.url (s720, medido 2200x720) primeiro; o url do bloco (medido 1466x480) depois.
    let video = &res.children[0];
    assert_eq!(video.formats.len(), 2);
    assert!(url_of(&video.formats[0]).contains("/s720/"));
    let r = video.formats[0].resolution.unwrap();
    assert_eq!((r.width, r.height), (2200, 720));
    assert!(video.formats[1].resolution.is_none());
    assert!(video.formats[0].quality_score > video.formats[1].quality_score);
    // GIF: `.gifv` que o CDN entrega como GIF.
    let gif = &res.children[1].formats[0];
    assert!(url_of(gif).ends_with(".gifv"));
    assert_eq!(gif.ext, "gif");
    let photo = &res.children[2].formats[0];
    assert!(url_of(photo).contains("/s2048x3072/"));
    let r = photo.resolution.unwrap();
    assert_eq!((r.width, r.height), (2048, 1367));
}

#[test]
fn test_tumblr_pnj_is_served_as_jpg() {
    let res = parse("post_gif_and_pnj", "nasa", "827389442508685312").unwrap();
    assert_eq!(res.children.len(), 5);
    assert_eq!(res.children[0].formats[0].ext, "gif");
    for child in &res.children[1..] {
        let f = &child.formats[0];
        assert!(url_of(f).ends_with(".pnj"));
        assert_eq!(f.ext, "jpg", "o CDN entrega .pnj como JPEG (medido)");
        let r = f.resolution.unwrap();
        assert_eq!((r.width, r.height), (1280, 853));
    }
}

#[test]
fn test_tumblr_reblog_takes_media_from_trail() {
    let res = parse("post_reblog_images", "staff", "818408523445731328").unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert_eq!(res.children.len(), 4);
    assert_eq!(res.extra_metadata["is_reblog"], true);
    assert_eq!(res.extra_metadata["trail_blogs"][0], "engineering");
    assert_eq!(res.creator.as_ref().unwrap().name, "staff");
    for child in &res.children {
        assert_eq!(child.kind, MediaKind::Image);
        assert_eq!(child.extra_metadata["author_blog"], "engineering");
        assert_eq!(child.creator.as_ref().unwrap().name, "engineering");
    }
    let first = &res.children[0].formats[0];
    assert!(url_of(first).contains("bde5fcc74d6cbed9f11ef7118606884423d43ac1"));
    let r = first.resolution.unwrap();
    assert_eq!((r.width, r.height), (1030, 1506));
}

#[test]
fn test_tumblr_external_video_only_is_code_2_with_original_address() {
    let err = parse("post_external_youtube", "nasa", "828110959105245184").unwrap_err();
    assert!(
        matches!(err, ExtractError::UnsupportedUrl(ref m)
            if m.contains("youtube") && m.contains("https://www.youtube.com/watch?v=H-ZGfW1EAXk")),
        "{err:?}"
    );
    assert_eq!(err.to_savor_error().category, ErrorCategory::Unsupported);
}

#[test]
fn test_tumblr_native_media_with_external_embed_lists_the_embed() {
    // Sintético: a foto do post real com um vídeo do YouTube acrescentado depois.
    let html = edited_page("post_image", |s| {
        let post = first_post(s);
        post["content"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "type": "video", "provider": "youtube",
                "url": "https://www.youtube.com/watch?v=H-ZGfW1EAXk"
            }));
    });
    let res = extractor()
        .parse_post_page(&html, "nasa", "828471464226406400")
        .unwrap();
    assert_eq!(res.kind, MediaKind::Image, "só a foto é baixada");
    assert_eq!(
        res.extra_metadata["external_embeds"][0]["provider"],
        "youtube"
    );
    assert!(res.extra_metadata["external_embeds_warning"]
        .as_str()
        .unwrap()
        .contains("outro site"));
}

#[test]
fn test_tumblr_layout_rows_define_order() {
    // Sintético: o layout real da galeria mista, com as linhas invertidas.
    let html = edited_page("post_mixed_gallery", |s| {
        let post = first_post(s);
        let n = post["content"].as_array().unwrap().len();
        let rows: Vec<serde_json::Value> = (0..n)
            .rev()
            .map(|i| serde_json::json!({ "blocks": [i] }))
            .collect();
        post["layout"] = serde_json::json!([{ "type": "rows", "display": rows }]);
    });
    let res = extractor()
        .parse_post_page(&html, "nasa", "830641383076446208")
        .unwrap();
    let kinds: Vec<MediaKind> = res.children.iter().map(|c| c.kind.clone()).collect();
    assert_eq!(
        kinds,
        vec![MediaKind::Image, MediaKind::Image, MediaKind::Video]
    );
}

#[test]
fn test_tumblr_missing_post_is_not_found() {
    let err = parse("post_missing", "nasa", "1").unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não encontrado")));
}

#[test]
fn test_tumblr_challenge_page_is_reported_not_solved() {
    let err = parse("blog_challenge_page", "nasa", "1").unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("anti-robô")));
}

#[test]
fn test_tumblr_page_with_other_post_fails() {
    let err = parse("post_video", "maskofthedragon", "123").unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("outro post")));
}

#[test]
fn test_tumblr_text_only_post_has_no_media() {
    // Sintético: o post real da foto sem o bloco da imagem.
    let html = edited_page("post_image", |s| {
        let post = first_post(s);
        post["content"]
            .as_array_mut()
            .unwrap()
            .retain(|b| b["type"] != "image");
    });
    let err = extractor()
        .parse_post_page(&html, "nasa", "828471464226406400")
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("nem vídeo")));
}

#[test]
fn test_tumblr_media_outside_cdn_is_ignored() {
    // Sintético: endereço da imagem trocado por um host de fora do CDN do Tumblr.
    let html = edited_page("post_image", |s| {
        let post = first_post(s);
        for block in post["content"].as_array_mut().unwrap() {
            if let Some(media) = block.get_mut("media").and_then(|m| m.as_array_mut()) {
                for m in media {
                    m["url"] = serde_json::json!("https://evil.example.org/x.jpg");
                }
            }
        }
    });
    let err = extractor()
        .parse_post_page(&html, "nasa", "828471464226406400")
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
}

/// Alteração sintética num post real.
type PostEdit = Box<dyn Fn(&mut serde_json::Value)>;

#[test]
fn test_tumblr_synthetic_sensitive_post_without_login_is_code_4() {
    let flags: Vec<(&str, PostEdit)> = vec![
        (
            "isNsfw",
            Box::new(|p| p["isNsfw"] = serde_json::json!(true)),
        ),
        (
            "communityLabels",
            Box::new(|p| p["communityLabels"]["hasCommunityLabel"] = serde_json::json!(true)),
        ),
        (
            "classification",
            Box::new(|p| p["classification"] = serde_json::json!("nsfw")),
        ),
        (
            "blog.isAdult",
            Box::new(|p| p["blog"]["isAdult"] = serde_json::json!(true)),
        ),
        (
            "blog.isPasswordProtected",
            Box::new(|p| p["blog"]["isPasswordProtected"] = serde_json::json!(true)),
        ),
    ];
    for (name, set) in flags {
        let html = edited_page("post_image", |s| set(first_post(s)));
        let err = extractor()
            .parse_post_page(&html, "nasa", "828471464226406400")
            .unwrap_err();
        assert_eq!(err.to_savor_error().category, ErrorCategory::Auth, "{name}");
        assert!(err.to_string().contains("sensível"), "{name}");

        // Com sessão aberta (conta do próprio usuário), o post sai.
        let html = edited_page("post_image", |s| {
            set(first_post(s));
            s["isLoggedIn"]["isLoggedIn"] = serde_json::json!(true);
        });
        assert!(
            extractor()
                .parse_post_page(&html, "nasa", "828471464226406400")
                .is_ok(),
            "{name} com sessão"
        );
    }
}

#[test]
fn test_tumblr_synthetic_drm_marker_is_refused_code_5() {
    let html = edited_page("post_video", |s| {
        first_post(s)["content"][0]["media"]["drm"] = serde_json::json!({"type": "widevine"});
    });
    let err = extractor()
        .parse_post_page(&html, "maskofthedragon", "626907179849564160")
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)));
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);
}

// ============================================================================
// Rede simulada
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

struct FakeTumblr {
    responses: Mutex<VecDeque<ExtractorHttpResponse>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeTumblr {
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
impl ExtractorHttpClient for FakeTumblr {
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
        // Simula o escopo do arquivo Netscape (.tumblr.com): o CDN *.media.tumblr.com também
        // casaria, e mesmo assim o extrator nunca pede nada a ele.
        let host = url.split("://").nth(1)?.split('/').next()?;
        if host == "tumblr.com" || host.ends_with(".tumblr.com") {
            self.0.clone()
        } else {
            None
        }
    }
}

async fn resolve_with_cookies(
    url: &str,
    http: &FakeTumblr,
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

async fn resolve_with(url: &str, http: &FakeTumblr) -> Result<ResolvedResource, ExtractError> {
    resolve_with_cookies(url, http, &StaticCookies(None)).await
}

fn page(name: &str) -> Vec<u8> {
    load_html(name).into_bytes()
}

#[tokio::test]
async fn test_tumblr_blog_subdomain_url_reads_the_canonical_www_page() {
    let http = FakeTumblr::new(vec![response(
        200,
        VIDEO_PAGE_FINAL,
        &page("post_video"),
        &[],
    )]);
    let res = resolve_with(
        "https://maskofthedragon.tumblr.com/post/626907179849564160/mona-talking-in-english?source=share",
        &http,
    )
    .await
    .unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, VIDEO_PAGE, "endereço canônico, sem rastreio");
    assert_eq!(reqs[0].headers["user-agent"], "Savor/1.0");
    assert!(reqs[0].headers["accept"].contains("text/html"));
    assert!(!reqs[0].headers.contains_key("cookie"));
    assert!(!reqs
        .iter()
        .any(|r| r.url.contains("maskofthedragon.tumblr.com")));
    assert!(!reqs.iter().any(|r| r.url.contains("/api/")));
    assert!(!reqs.iter().any(|r| r.url.contains("/login")));
}

#[tokio::test]
async fn test_tumblr_http_error_matrix() {
    // (resposta, categoria, trecho esperado na mensagem)
    let cases: Vec<(ExtractorHttpResponse, ErrorCategory, &str)> = vec![
        (
            response(404, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            response(410, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            response(200, VIDEO_PAGE, &page("post_missing"), &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            response(429, VIDEO_PAGE, b"", &[("Retry-After", "30")]),
            ErrorCategory::RateLimit,
            "30 segundos",
        ),
        (
            response(
                429,
                VIDEO_PAGE,
                b"",
                &[("Retry-After", "Wed, 02 Dec 2026 10:00:00 GMT")],
            ),
            ErrorCategory::RateLimit,
            "Wed, 02 Dec 2026 10:00:00 GMT",
        ),
        (
            response(
                429,
                VIDEO_PAGE,
                b"",
                &[("Retry-After", "<script>x</script>")],
            ),
            ErrorCategory::RateLimit,
            "mais tarde",
        ),
        (
            response(500, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Network,
            "HTTP 500",
        ),
        (
            response(503, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Network,
            "HTTP 503",
        ),
        (
            response(418, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "HTTP 418",
        ),
        (
            response(401, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Auth,
            "exige login",
        ),
        (
            response(403, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Auth,
            "exige login",
        ),
        (
            response(
                200,
                "https://www.tumblr.com/login_required/maskofthedragon",
                b"<html></html>",
                &[],
            ),
            ErrorCategory::Auth,
            "exige login",
        ),
        (
            response(
                200,
                "https://www.tumblr.com/safe-mode?url=x",
                b"<html></html>",
                &[],
            ),
            ErrorCategory::Auth,
            "exige login",
        ),
        (
            response(403, VIDEO_PAGE, &page("blog_challenge_page"), &[]),
            ErrorCategory::Extract,
            "anti-robô",
        ),
        (
            response(200, VIDEO_PAGE, b"<html><head></head></html>", &[]),
            ErrorCategory::Extract,
            "site pode ter mudado",
        ),
    ];
    for (resp, category, needle) in cases {
        let status = resp.status_code;
        let http = FakeTumblr::new(vec![resp]);
        let err = resolve_with(VIDEO_PAGE, &http).await.unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, category, "HTTP {status}: {err:?}");
        assert!(savor.to_string().contains(needle), "HTTP {status}: {savor}");
        assert!(!savor.to_string().contains("<script>"), "HTTP {status}");
        assert_eq!(http.requests().len(), 1, "sem repetição para HTTP {status}");
    }
}

#[tokio::test]
async fn test_tumblr_refused_routes_do_not_touch_network() {
    for url in [
        "https://www.tumblr.com/nasa",
        "https://www.tumblr.com/tagged/space",
        "https://www.tumblr.com/search/space",
        "https://www.tumblr.com/dashboard",
        "https://nasa.tumblr.com/",
        "https://www.tumblr.com/",
    ] {
        let http = FakeTumblr::new(Vec::new());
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

const SESSION: &str = "sid=SEGREDO_SID_S0324_NAO_VAZAR; pfg=SEGREDO_PFG_S0324";

fn assert_no_secret(res: &ResolvedResource) {
    let json = serde_json::to_string(res).unwrap();
    assert!(!json.contains("SEGREDO"), "cookie vazou no recurso");
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
    for child in &res.children {
        assert!(child.formats.iter().all(|f| f.http_headers.is_none()));
    }
}

fn logged_in_page(name: &str) -> Vec<u8> {
    edited_page(name, |s| {
        s["isLoggedIn"]["isLoggedIn"] = serde_json::json!(true);
    })
    .into_bytes()
}

#[tokio::test]
async fn test_tumblr_cookie_only_on_the_page_request_and_session_accepted() {
    // Sintético: a página real com `isLoggedIn: true` (sessão aceita) → sem aviso.
    let http = FakeTumblr::new(vec![response(
        200,
        VIDEO_PAGE_FINAL,
        &logged_in_page("post_mixed_gallery"),
        &[],
    )]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies(
        "https://www.tumblr.com/nasa/830641383076446208",
        &http,
        &cookies,
    )
    .await
    .unwrap();
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(
        reqs[0].url,
        "https://www.tumblr.com/nasa/830641383076446208"
    );
    assert_eq!(reqs[0].headers["cookie"], SESSION);
    assert!(!reqs.iter().any(|r| r.url.contains(".media.tumblr.com")));
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
    assert_no_secret(&res);
}

#[tokio::test]
async fn test_tumblr_ignored_cookies_give_a_warning() {
    // Medido com cookies inventados: a página pública volta igual, com `isLoggedIn: false`.
    let http = FakeTumblr::new(vec![response(
        200,
        VIDEO_PAGE_FINAL,
        &page("post_video"),
        &[],
    )]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies(VIDEO_PAGE, &http, &cookies)
        .await
        .unwrap();
    assert!(res.extra_metadata[COOKIES_EXPIRED_WARNING_KEY]
        .as_str()
        .unwrap()
        .contains("não abriram sessão"));
    assert_eq!(http.requests().len(), 1, "sem nova tentativa");
    assert_no_secret(&res);
}

#[tokio::test]
async fn test_tumblr_refused_cookies_retry_once_without_cookies_and_warn() {
    for refusal in [
        response(403, VIDEO_PAGE, b"", &[]),
        response(401, VIDEO_PAGE, b"", &[]),
        response(
            200,
            "https://www.tumblr.com/login?redirect_to=x",
            b"<html></html>",
            &[],
        ),
    ] {
        let status = refusal.status_code;
        let http = FakeTumblr::new(vec![
            refusal,
            response(200, VIDEO_PAGE_FINAL, &page("post_video"), &[]),
        ]);
        let cookies = StaticCookies(Some(SESSION.to_string()));
        let res = resolve_with_cookies(VIDEO_PAGE, &http, &cookies)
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
async fn test_tumblr_refused_cookies_and_refused_anonymous_is_code_4_without_secret() {
    let http = FakeTumblr::new(vec![
        response(403, VIDEO_PAGE, b"", &[]),
        response(
            200,
            "https://www.tumblr.com/login_required/maskofthedragon",
            b"",
            &[],
        ),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(VIDEO_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    let savor = err.to_savor_error();
    assert_eq!(savor.category, ErrorCategory::Auth);
    assert!(savor.to_string().contains("recusou os cookies"));
    assert!(!format!("{err:?}").contains("SEGREDO"));
    assert_eq!(http.requests().len(), 2, "no máximo 2 pedidos, sem laço");
}

#[tokio::test]
async fn test_tumblr_refused_cookies_then_other_error_keeps_that_error() {
    let http = FakeTumblr::new(vec![
        response(403, VIDEO_PAGE, b"", &[]),
        response(429, VIDEO_PAGE, b"", &[("Retry-After", "5")]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(VIDEO_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::RateLimit);
    assert_eq!(http.requests().len(), 2);
}

#[tokio::test]
async fn test_tumblr_challenge_with_cookies_is_not_retried() {
    let http = FakeTumblr::new(vec![response(
        403,
        VIDEO_PAGE,
        &page("blog_challenge_page"),
        &[],
    )]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(VIDEO_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("anti-robô"));
    assert_eq!(http.requests().len(), 1, "desafio não se repete");
}

#[tokio::test]
async fn test_tumblr_sensitive_post_with_ignored_cookies_is_code_4() {
    // Sintético: post sensível; cookies enviados, mas a página diz `isLoggedIn: false`.
    let html = edited_page("post_image", |s| {
        first_post(s)["isNsfw"] = serde_json::json!(true);
    });
    let http = FakeTumblr::new(vec![response(
        200,
        "https://www.tumblr.com/nasa/828471464226406400",
        html.as_bytes(),
        &[],
    )]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(
        "https://www.tumblr.com/nasa/828471464226406400",
        &http,
        &cookies,
    )
    .await
    .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Auth);
    assert!(!format!("{err:?}").contains("SEGREDO"));
}
