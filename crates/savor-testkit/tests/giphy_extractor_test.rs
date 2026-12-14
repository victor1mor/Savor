#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator do Giphy (S0318).
//!
//! As fixtures `fixtures/extractors/giphy/*.html` foram gravadas do site real em 01/12/2026 (sem
//! cookie, `User-Agent: Savor/1.0`, a partir do Brasil) e enxutas: de cada página
//! `giphy.com/gifs/<id>` ficou só o objeto do item, dentro de dois blocos
//! `self.__next_f.push([1,"..."])` como no site (o objeto fica dividido entre os dois), sem os
//! campos de analytics, sem as versões pequenas/WebP e com o usuário resumido. A da página 404
//! guarda só o texto do Next.js para "não encontrado". Casos sintéticos (DRM, erros HTTP, login)
//! são montados no próprio teste e marcados.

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
use savor_extractors::giphy::{
    find_item_object, next_flight_text, GiphyUrlType, COOKIES_EXPIRED_WARNING_KEY,
};
use savor_extractors::GiphyExtractor;

const GIF_ID: &str = "zIopIEcaYlfRm";
const GIF_PAGE: &str = "https://giphy.com/gifs/zIopIEcaYlfRm";
const CLIP_ID: &str = "QA7JVgKrT5x4NGl8z3";
const CLIP_PAGE: &str = "https://giphy.com/gifs/QA7JVgKrT5x4NGl8z3";
const CDN_GIF: &str = "https://media3.giphy.com/media/v1.Y2lkPTc5MGI3NjExZGw0bDE1ejZxN3ZqcjB0amdtc3Bub3h3YXYydTJsbTFlaXh4eGxhaCZlcD12MV9pbnRlcm5hbF9naWZfYnlfaWQmY3Q9Zw/zIopIEcaYlfRm";

fn fixture_dir() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("fixtures").exists() {
        if !current.pop() {
            break;
        }
    }
    current.join("fixtures").join("extractors").join("giphy")
}

/// Lê a fixture com fim de linha normalizado (o Git do Windows pode entregar CRLF).
fn load_html(name: &str) -> String {
    fs::read_to_string(fixture_dir().join(format!("{name}.html")))
        .expect("ler fixture")
        .replace("\r\n", "\n")
}

fn extractor() -> GiphyExtractor {
    GiphyExtractor::new()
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

fn parse_fixture(name: &str, id: &str) -> Result<ResolvedResource, ExtractError> {
    extractor().parse_item_page(&load_html(name), id)
}

/// Página sintética com o objeto dado, no mesmo formato do site.
fn synthetic_page(item: &serde_json::Value) -> String {
    let body = format!(
        "14:[\"$\",\"$L5f\",null,{{\"gif\":{}}}]\n",
        serde_json::to_string(item).unwrap()
    );
    format!(
        "<html><body><script>self.__next_f.push([1,{}])</script></body></html>",
        serde_json::to_string(&body).unwrap()
    )
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_giphy_url_routes() {
    let item = |id: &str| Some(GiphyUrlType::Item(id.to_string()));
    let short = |p: &str| Some(GiphyUrlType::ShortLink(p.to_string()));
    let listing = Some(GiphyUrlType::Listing);
    let cdn_source = format!("{CDN_GIF}/source.gif");
    let cases: Vec<(&str, Option<GiphyUrlType>)> = vec![
        (
            "https://giphy.com/gifs/tvland-tv-land-betty-white-hot-in-cleveland-zIopIEcaYlfRm",
            item(GIF_ID),
        ),
        ("https://giphy.com/gifs/zIopIEcaYlfRm", item(GIF_ID)),
        (
            "http://www.giphy.com/gifs/zIopIEcaYlfRm?utm=x",
            item(GIF_ID),
        ),
        ("https://giphy.com/gifs/zIopIEcaYlfRm/html5", item(GIF_ID)),
        (
            "https://giphy.com/stickers/1kh0QjVwEX3KMvtwwP",
            item("1kh0QjVwEX3KMvtwwP"),
        ),
        (
            "https://giphy.com/clips/bobs-burgers-bob-bobs-burgers-belcher-QA7JVgKrT5x4NGl8z3",
            item(CLIP_ID),
        ),
        ("https://giphy.com/embed/zIopIEcaYlfRm", item(GIF_ID)),
        (
            "https://giphy.com/embed/QA7JVgKrT5x4NGl8z3/video",
            item(CLIP_ID),
        ),
        (
            "https://giphy.com/embed/zIopIEcaYlfRm/twitter/iframe",
            item(GIF_ID),
        ),
        (
            "https://media.giphy.com/media/zIopIEcaYlfRm/giphy.gif",
            item(GIF_ID),
        ),
        (cdn_source.as_str(), item(GIF_ID)),
        ("https://media3.giphy.com/media/zIopIEcaYlfRm", item(GIF_ID)),
        ("https://i.giphy.com/zIopIEcaYlfRm.gif", item(GIF_ID)),
        ("https://i.giphy.com/zIopIEcaYlfRm", item(GIF_ID)),
        ("http://gph.is/1MHIFSh", short("1MHIFSh")),
        ("https://gph.is/g/EBOwWQK", short("g/EBOwWQK")),
        ("https://giphy.com/tvlandclassic", listing.clone()),
        ("https://giphy.com/channel/tvlandclassic", listing.clone()),
        ("https://giphy.com/search/cat", listing.clone()),
        ("https://giphy.com/explore/from-clips", listing.clone()),
        ("https://giphy.com/stickers", listing.clone()),
        ("https://giphy.com/clips", listing.clone()),
        ("https://giphy.com/gifs/funny", listing.clone()),
        ("https://giphy.com/", listing),
        ("https://giphy.com/embed/zIopIEcaYlfRm/x/y", None),
        ("https://gph.is/a/b/c", None),
        ("https://media.giphy.com/avatars/x/y.jpg", None),
        ("https://giphy.com.evil.example/gifs/zIopIEcaYlfRm", None),
    ];
    for (raw, expected) in cases {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(GiphyExtractor::parse_url_type(&url), expected, "{raw}");
    }
}

#[test]
fn test_giphy_matches_and_descriptor() {
    let ext = extractor();
    assert_eq!(ext.descriptor().id.as_str(), "giphy");
    for host in ["giphy.com", "media2.giphy.com", "i.giphy.com", "gph.is"] {
        assert!(
            ext.descriptor()
                .supported_hosts
                .iter()
                .any(|h| h.as_str() == host),
            "{host}"
        );
    }
    let score = |raw: &str| ext.matches(&CanonicalUrl::parse(raw).unwrap());
    assert_eq!(score(GIF_PAGE), MatchScore::Exact(100));
    assert_eq!(score("https://gph.is/g/EBOwWQK"), MatchScore::Exact(100));
    assert_eq!(score("https://giphy.com/search/cat"), MatchScore::High(90));
    assert_eq!(
        score("https://www.youtube.com/watch?v=jNQXAC9IVRw"),
        MatchScore::None
    );
    assert_eq!(score("https://notgiphy.com/gifs/x"), MatchScore::None);
}

// ============================================================================
// Leitura das páginas reais
// ============================================================================

#[test]
fn test_giphy_flight_text_joins_split_object() {
    let rsc = next_flight_text(&load_html("gif_page"));
    let item = find_item_object(&rsc, GIF_ID).expect("objeto do item");
    assert_eq!(item["type"], "gif");
    assert!(item["images"]["source"]["url"]
        .as_str()
        .unwrap()
        .ends_with("/zIopIEcaYlfRm/source.gif"));
    assert!(find_item_object(&rsc, "outroIdQualquer1").is_none());
}

#[test]
fn test_giphy_gif_prefers_uploaded_source_and_lists_others() {
    let res = parse_fixture("gif_page", GIF_ID).unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), GIF_ID);
    assert_eq!(res.title, "Betty White GIF by TV Land Classic");
    assert_eq!(
        res.canonical_url.as_str(),
        "https://giphy.com/gifs/tvland-tv-land-betty-white-hot-in-cleveland-zIopIEcaYlfRm"
    );
    let best = best_direct(&res);
    assert_eq!(best.format_id, "source");
    assert_eq!(best.ext, "gif");
    assert!(url_of(best).ends_with("/zIopIEcaYlfRm/source.gif"));
    assert_eq!(best.resolution.unwrap().width, 490);
    assert_eq!(best.resolution.unwrap().height, 245);
    assert_eq!(best.byte_count.unwrap().as_u64(), 991_169);
    let ids: Vec<&str> = res.formats.iter().map(|f| f.format_id.as_str()).collect();
    assert_eq!(ids, vec!["source", "original-mp4", "original-gif"]);
    let mp4 = &res.formats[1];
    assert_eq!(mp4.vcodec.as_deref(), Some("h264"));
    assert!(mp4.acodec.is_none(), "GIF não tem som");
    assert!(url_of(mp4).ends_with("/giphy.mp4"));
    assert!(res
        .formats
        .iter()
        .all(|f| url_of(f).starts_with("https://media")));
    assert_eq!(res.creator.as_ref().unwrap().name, "TV Land Classic");
    assert_eq!(res.extra_metadata["giphy_type"], "gif");
    assert_eq!(res.extra_metadata["rating"], "g");
    assert_eq!(res.thumbnails.len(), 1);
}

#[test]
fn test_giphy_gif_with_source_mp4_and_hd() {
    let res = parse_fixture("gif_source_mp4_page", "8RGjrot0ymGeMZJ9pM").unwrap();
    let best = best_direct(&res);
    assert_eq!(best.format_id, "source");
    assert_eq!(best.ext, "mp4");
    assert_eq!(best.resolution.unwrap().height, 1080);
    assert!(
        best.vcodec.is_none(),
        "codec do arquivo enviado não é medido"
    );
    let hd = res.formats.iter().find(|f| f.format_id == "hd").unwrap();
    assert_eq!(hd.resolution.unwrap().height, 1080);
    assert!(url_of(hd).ends_with("/giphy-hd.mp4"));
    assert!(hd.quality_score < best.quality_score);
}

#[test]
fn test_giphy_sticker_keeps_gif_before_mp4_for_transparency() {
    let res = parse_fixture("sticker_page", "1kh0QjVwEX3KMvtwwP").unwrap();
    assert_eq!(res.extra_metadata["giphy_type"], "sticker");
    let best = best_direct(&res);
    assert_eq!(best.format_id, "source");
    assert_eq!(best.ext, "gif");
    assert_eq!(best.resolution.unwrap().width, 618);
    let gif = res
        .formats
        .iter()
        .find(|f| f.format_id == "original-gif")
        .unwrap();
    let mp4 = res
        .formats
        .iter()
        .find(|f| f.format_id == "original-mp4")
        .unwrap();
    assert!(gif.quality_score > mp4.quality_score);
}

#[test]
fn test_giphy_clip_uses_video_assets_with_sound() {
    let res = parse_fixture("clip_page", CLIP_ID).unwrap();
    assert_eq!(res.extra_metadata["giphy_type"], "clip");
    assert_eq!(res.extra_metadata["has_sound"], true);
    assert_eq!(res.extra_metadata["duration"], 26.6);
    assert_eq!(res.title, "Bob Sings to Popcorn | BOB'S BURGERS");
    assert!(res
        .canonical_url
        .as_str()
        .starts_with("https://giphy.com/clips/"));
    let best = best_direct(&res);
    assert_eq!(best.format_id, "clip-source");
    assert_eq!(best.vcodec.as_deref(), Some("h264"));
    assert_eq!(best.acodec.as_deref(), Some("aac"));
    assert_eq!(best.resolution.unwrap().height, 1080);
    assert!(url_of(best).contains("/QA7JVgKrT5x4NGl8z3/source.mp4"));
    assert_eq!(res.formats.len(), 5, "source + 4 versões com som");
    assert!(res
        .formats
        .iter()
        .all(|f| f.acodec.as_deref() == Some("aac")));
    assert!(
        !res.formats
            .iter()
            .any(|f| url_of(f).ends_with("/giphy.mp4")),
        "versões mudas de images não entram no clipe"
    );
}

#[test]
fn test_giphy_not_found_page_and_page_without_item() {
    let err = parse_fixture("not_found_page", "ZZZZZZZZZZZZZZZZZZ").unwrap_err();
    assert!(err.to_string().contains("não encontrado"), "{err}");
    assert_eq!(err.to_savor_error().category, ErrorCategory::Extract);

    let err = extractor()
        .parse_item_page("<html><body>nada</body></html>", GIF_ID)
        .unwrap_err();
    assert!(err.to_string().contains("o site pode ter mudado"), "{err}");

    // Página real de OUTRO item: o objeto pedido não está lá.
    let err = parse_fixture("gif_page", CLIP_ID).unwrap_err();
    assert!(err.to_string().contains("o site pode ter mudado"), "{err}");
}

#[test]
fn test_giphy_synthetic_removed_drm_and_foreign_media() {
    let rsc = next_flight_text(&load_html("gif_page"));
    let base = find_item_object(&rsc, GIF_ID).unwrap();

    // Sintético: item marcado como removido → não encontrado (código 6).
    let mut removed = base.clone();
    removed["is_removed"] = serde_json::json!(true);
    let err = extractor()
        .parse_item_page(&synthetic_page(&removed), GIF_ID)
        .unwrap_err();
    assert!(err.to_string().contains("não encontrado"));

    // Sintético: marca de DRM → DrmProtected (código 5).
    let mut drm = base.clone();
    drm["images"]["source"]["drm"] = serde_json::json!("widevine");
    let err = extractor()
        .parse_item_page(&synthetic_page(&drm), GIF_ID)
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);

    // Sintético: arquivo fora do CDN do Giphy é ignorado; sem nenhum do CDN, falha clara.
    let mut foreign = base;
    for key in ["source", "original", "original_mp4", "hd"] {
        if let Some(r) = foreign["images"].get_mut(key) {
            r["url"] = serde_json::json!("https://evil.example/x.gif");
            r["mp4"] = serde_json::json!("http://media.giphy.com/media/x/giphy.mp4");
        }
    }
    let err = extractor()
        .parse_item_page(&synthetic_page(&foreign), GIF_ID)
        .unwrap_err();
    assert!(err.to_string().contains("nenhum arquivo"), "{err}");
}

// ============================================================================
// Rede simulada
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

struct FakeGiphy {
    responses: Mutex<VecDeque<ExtractorHttpResponse>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeGiphy {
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
impl ExtractorHttpClient for FakeGiphy {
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

/// Simula o escopo do arquivo Netscape: cookies para `.giphy.com` (que também casaria com o CDN)
/// e para `gph.is`. O extrator só deve mandar o de `giphy.com`, e só na página.
struct StaticCookies(Option<String>);

impl ExtractorCookieStore for StaticCookies {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        let host = url.split("://").nth(1)?.split('/').next()?;
        if host == "giphy.com" || host.ends_with(".giphy.com") || host == "gph.is" {
            self.0.clone()
        } else {
            None
        }
    }
}

async fn resolve_with_cookies(
    url: &str,
    http: &FakeGiphy,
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

async fn resolve_with(url: &str, http: &FakeGiphy) -> Result<ResolvedResource, ExtractError> {
    resolve_with_cookies(url, http, &StaticCookies(None)).await
}

fn page(name: &str) -> Vec<u8> {
    load_html(name).into_bytes()
}

#[tokio::test]
async fn test_giphy_resolve_fetches_public_page_with_savor_agent() {
    for raw in [
        "https://giphy.com/gifs/tvland-tv-land-betty-white-hot-in-cleveland-zIopIEcaYlfRm?utm_source=x",
        "https://giphy.com/embed/zIopIEcaYlfRm",
        "https://media.giphy.com/media/zIopIEcaYlfRm/giphy.gif",
        "https://i.giphy.com/zIopIEcaYlfRm",
    ] {
        let http = FakeGiphy::new(vec![response(200, GIF_PAGE, &page("gif_page"), &[])]);
        let res = resolve_with(raw, &http).await.unwrap();
        assert_eq!(best_direct(&res).format_id, "source", "{raw}");
        let reqs = http.requests();
        assert_eq!(reqs.len(), 1, "{raw}");
        assert_eq!(reqs[0].url, GIF_PAGE, "{raw}: sem título e sem rastreio");
        assert_eq!(reqs[0].headers["user-agent"], "Savor/1.0");
        assert!(reqs[0].headers["accept"].contains("text/html"));
        assert!(!reqs[0].headers.contains_key("cookie"));
        assert!(!reqs.iter().any(|r| r.url.contains("api.giphy.com")));
        assert!(!reqs.iter().any(|r| r.url.contains("api_key")));
    }
}

#[tokio::test]
async fn test_giphy_resolve_clip_through_gifs_page() {
    let http = FakeGiphy::new(vec![response(200, CLIP_PAGE, &page("clip_page"), &[])]);
    let res = resolve_with(
        "https://giphy.com/clips/bobs-burgers-bob-bobs-burgers-belcher-QA7JVgKrT5x4NGl8z3",
        &http,
    )
    .await
    .unwrap();
    assert_eq!(best_direct(&res).acodec.as_deref(), Some("aac"));
    assert_eq!(http.requests()[0].url, CLIP_PAGE);
}

#[tokio::test]
async fn test_giphy_short_link_follows_redirect_without_cookies() {
    // Medido: gph.is responde 301 para a página do item; o cliente segue e devolve a página.
    let target = "https://giphy.com/gifs/bobs-burgers-bob-bobs-burgers-belcher-QA7JVgKrT5x4NGl8z3";
    let http = FakeGiphy::new(vec![response(200, target, &page("clip_page"), &[])]);
    let res = resolve_with("https://gph.is/g/EBOwWQK", &http)
        .await
        .unwrap();
    assert_eq!(res.identity.content_id.as_str(), CLIP_ID);
    let reqs = http.requests();
    assert_eq!(
        reqs.len(),
        1,
        "sem cookies: a página do redirecionamento basta"
    );
    assert_eq!(reqs[0].url, "https://gph.is/g/EBOwWQK");

    // Com cookies: nada no gph.is; a página do item é pedida de novo, com eles.
    let http = FakeGiphy::new(vec![
        response(200, target, &page("clip_page"), &[]),
        response(200, CLIP_PAGE, &page("clip_page"), &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    resolve_with_cookies("http://gph.is/g/EBOwWQK", &http, &cookies)
        .await
        .unwrap();
    let reqs = http.requests();
    assert_eq!(reqs.len(), 2);
    assert!(!reqs[0].headers.contains_key("cookie"), "nunca no gph.is");
    assert_eq!(reqs[1].url, CLIP_PAGE);
    assert_eq!(reqs[1].headers["cookie"], SESSION);

    // Link curto que leva a outro lugar ou não existe: código 6.
    for resp in [
        response(200, "https://giphy.com/search/cat", b"<html></html>", &[]),
        response(200, "https://example.com/", b"<html></html>", &[]),
        response(404, "https://gph.is/zzzzzz", b"", &[]),
    ] {
        let http = FakeGiphy::new(vec![resp]);
        let err = resolve_with("https://gph.is/zzzzzz", &http)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Link curto"), "{err}");
        assert_eq!(err.to_savor_error().category, ErrorCategory::Extract);
        assert_eq!(http.requests().len(), 1);
    }
}

#[tokio::test]
async fn test_giphy_http_error_matrix() {
    // (resposta, categoria, trecho esperado na mensagem)
    let cases: Vec<(ExtractorHttpResponse, ErrorCategory, &str)> = vec![
        (
            response(404, GIF_PAGE, &page("not_found_page"), &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            response(410, GIF_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            response(429, GIF_PAGE, b"", &[("Retry-After", "30")]),
            ErrorCategory::RateLimit,
            "30 segundos",
        ),
        (
            response(
                429,
                GIF_PAGE,
                b"",
                &[("Retry-After", "Wed, 02 Dec 2026 10:00:00 GMT")],
            ),
            ErrorCategory::RateLimit,
            "Wed, 02 Dec 2026 10:00:00 GMT",
        ),
        (
            response(429, GIF_PAGE, b"", &[("Retry-After", "<script>x</script>")]),
            ErrorCategory::RateLimit,
            "mais tarde",
        ),
        (
            response(500, GIF_PAGE, b"", &[]),
            ErrorCategory::Network,
            "HTTP 500",
        ),
        (
            response(503, GIF_PAGE, b"", &[]),
            ErrorCategory::Network,
            "HTTP 503",
        ),
        (
            response(418, GIF_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "HTTP 418",
        ),
        (
            response(401, GIF_PAGE, b"", &[]),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            response(403, GIF_PAGE, b"", &[]),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            response(
                200,
                "https://giphy.com/login?next=%2Fgifs%2FzIopIEcaYlfRm",
                b"",
                &[],
            ),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            response(200, GIF_PAGE, b"<html></html>", &[]),
            ErrorCategory::Extract,
            "o site pode ter mudado",
        ),
    ];
    for (resp, category, needle) in cases {
        let status = resp.status_code;
        let http = FakeGiphy::new(vec![resp]);
        let err = resolve_with(GIF_PAGE, &http).await.unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, category, "HTTP {status}: {err:?}");
        assert!(savor.to_string().contains(needle), "HTTP {status}: {savor}");
        assert!(!savor.to_string().contains("<script>"), "HTTP {status}");
        assert_eq!(http.requests().len(), 1, "sem repetição para HTTP {status}");
    }
}

#[tokio::test]
async fn test_giphy_refused_routes_do_not_touch_network() {
    for url in [
        "https://giphy.com/tvlandclassic",
        "https://giphy.com/channel/tvlandclassic",
        "https://giphy.com/search/cat",
        "https://giphy.com/explore/cat",
        "https://giphy.com/tvlandclassic/minha-colecao",
        "https://giphy.com/",
    ] {
        let http = FakeGiphy::new(Vec::new());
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

const SESSION: &str = "giphy_session=SEGREDO_GS_S0318_NAO_VAZAR; auth=SEGREDO_AUTH_S0318";

fn assert_no_secret(res: &ResolvedResource) {
    let json = serde_json::to_string(res).unwrap();
    assert!(!json.contains("SEGREDO"), "cookie vazou no recurso");
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
}

#[tokio::test]
async fn test_giphy_cookie_only_on_page_request_never_cdn() {
    let http = FakeGiphy::new(vec![response(200, GIF_PAGE, &page("gif_page"), &[])]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies(
        "https://media.giphy.com/media/zIopIEcaYlfRm/giphy.gif",
        &http,
        &cookies,
    )
    .await
    .unwrap();
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, GIF_PAGE);
    assert_eq!(reqs[0].headers["cookie"], SESSION);
    assert!(!reqs.iter().any(|r| r.url.contains("media.giphy.com")));
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
    assert_no_secret(&res);
}

#[tokio::test]
async fn test_giphy_refused_cookies_retry_once_without_cookies_and_warn() {
    for refusal in [
        response(403, GIF_PAGE, b"", &[]),
        response(401, GIF_PAGE, b"", &[]),
        response(200, "https://giphy.com/login", b"<html></html>", &[]),
    ] {
        let status = refusal.status_code;
        let http = FakeGiphy::new(vec![
            refusal,
            response(200, GIF_PAGE, &page("gif_page"), &[]),
        ]);
        let cookies = StaticCookies(Some(SESSION.to_string()));
        let res = resolve_with_cookies(GIF_PAGE, &http, &cookies)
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
async fn test_giphy_refused_cookies_and_refused_anonymous_is_code_4_without_secret() {
    let http = FakeGiphy::new(vec![
        response(403, GIF_PAGE, b"", &[]),
        response(403, GIF_PAGE, b"", &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(GIF_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    let savor = err.to_savor_error();
    assert_eq!(savor.category, ErrorCategory::Auth);
    assert!(savor.to_string().contains("recusou os cookies"));
    assert!(!format!("{err:?}").contains("SEGREDO"));
    assert_eq!(http.requests().len(), 2, "no máximo 2 pedidos, sem laço");
}

#[tokio::test]
async fn test_giphy_refused_cookies_then_other_error_keeps_that_error() {
    let http = FakeGiphy::new(vec![
        response(403, GIF_PAGE, b"", &[]),
        response(429, GIF_PAGE, b"", &[("Retry-After", "5")]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(GIF_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::RateLimit);
    assert_eq!(http.requests().len(), 2);
}
