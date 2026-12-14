#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator do Pinterest (S0180).
//!
//! As fixtures `fixtures/extractors/pinterest/*.html` foram gravadas da página pública real de
//! cada pin em 30/11/2026 (sem cookie, User-Agent `Savor/1.0`) e enxutas: só os blocos
//! `__PWS_RELAY_REGISTER_COMPLETED_REQUEST__` do pin, só os campos que o parser usa, e do
//! `__PWS_DATA__` só `context.is_authenticated` (sem IP, região ou id de visitante).
//! Casos sintéticos (DRM, carrossel, erros HTTP) são montados no próprio teste e marcados.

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
use savor_extractors::pinterest::{
    page_is_authenticated, relay_payloads, PinterestUrlType, COOKIES_EXPIRED_WARNING_KEY,
    LOGIN_WALL_CODE,
};
use savor_extractors::PinterestExtractor;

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
        .join("pinterest")
}

fn load_html(name: &str) -> String {
    fs::read_to_string(fixture_dir().join(format!("{name}.html"))).expect("ler fixture")
}

fn parse_fixture(name: &str, pin_id: &str) -> Result<ResolvedResource, ExtractError> {
    PinterestExtractor::new().parse_pin_page(&load_html(name), pin_id)
}

/// Formato que o Savor escolheria (mesma ordem do `select_best_direct_plan`: altura, bitrate e
/// `quality_score`), entre os diretos com URL.
fn best_direct(resource: &ResolvedResource) -> &savor_domain::formats::MediaFormat {
    resource
        .formats
        .iter()
        .filter(|f| f.protocol == Protocol::Direct && f.url.is_some())
        .max_by_key(|f| {
            (
                f.resolution.map_or(0, |r| r.height),
                f.bitrate.map_or(0, |b| b.as_bps()),
                f.quality_score,
            )
        })
        .expect("formato direto")
}

fn url_of(fmt: &savor_domain::formats::MediaFormat) -> String {
    fmt.url.as_ref().unwrap().as_str().to_string()
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_pinterest_url_routes() {
    let pin = |id: &str| Some(PinterestUrlType::Pin(id.to_string()));
    let cases: Vec<(&str, Option<PinterestUrlType>)> = vec![
        (
            "https://www.pinterest.com/pin/463237511682560904/",
            pin("463237511682560904"),
        ),
        (
            "https://br.pinterest.com/pin/463237511682560904/",
            pin("463237511682560904"),
        ),
        (
            "https://www.pinterest.com/pin/spiral-galaxy-astronomy-picture-of-the-day--463237511682560904/",
            pin("463237511682560904"),
        ),
        (
            "https://pinterest.com/pin/2885187256207927",
            pin("2885187256207927"),
        ),
        (
            "https://www.pinterest.ca/pin/441282463481903715/",
            pin("441282463481903715"),
        ),
        (
            "https://www.pinterest.co.uk/pin/664281013778109217/",
            pin("664281013778109217"),
        ),
        (
            "https://www.pinterest.com/pin/743797694707962926/sent/?invite_code=x&sfo=1",
            pin("743797694707962926"),
        ),
        (
            "https://pin.it/5xT3Kd2",
            Some(PinterestUrlType::ShortLink("5xT3Kd2".to_string())),
        ),
        (
            "https://www.pinterest.ca/mashal0407/cool-diys/",
            Some(PinterestUrlType::Board {
                user: "mashal0407".to_string(),
                board: "cool-diys".to_string(),
            }),
        ),
        (
            "https://www.pinterest.com/nasa/",
            Some(PinterestUrlType::UserProfile {
                username: "nasa".to_string(),
                tab: None,
            }),
        ),
        (
            "https://www.pinterest.com/nasa/_created/",
            Some(PinterestUrlType::UserProfile {
                username: "nasa".to_string(),
                tab: Some("_created".to_string()),
            }),
        ),
        (
            "https://i.pinimg.com/originals/fa/00/9a/fa009a6fad694134025e6cacfdd6d944.jpg",
            Some(PinterestUrlType::DirectImage(
                "originals/fa/00/9a/fa009a6fad694134025e6cacfdd6d944.jpg".to_string(),
            )),
        ),
        ("https://www.pinterest.com/pin/abc/", None),
        ("https://www.pinterest.com/ideas/nasa/123/", None),
        ("https://www.pinterest.com/", None),
        ("https://notpinterest.com/pin/123/", None),
        ("https://pinterest.evil.com/pin/123/", None),
    ];
    for (raw, expected) in cases {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(
            PinterestExtractor::parse_url_type(&url),
            expected,
            "rota de {raw}"
        );
    }
}

#[test]
fn test_pinterest_matches_and_descriptor() {
    let ext = PinterestExtractor::try_new().unwrap();
    assert_eq!(ext.descriptor().id.as_str(), "pinterest");
    let pin = CanonicalUrl::parse("https://www.pinterest.com/pin/463237511682560904/").unwrap();
    assert_eq!(ext.matches(&pin), MatchScore::Exact(100));
    let short = CanonicalUrl::parse("https://pin.it/5xT3Kd2").unwrap();
    assert_eq!(ext.matches(&short), MatchScore::Exact(100));
    let board = CanonicalUrl::parse("https://www.pinterest.com/nasa/space/").unwrap();
    assert!(ext.matches(&board).is_match());
    for other in [
        "https://www.youtube.com/watch?v=abc",
        "https://pinterest.evil.com/pin/1/",
        "https://instagram.com/p/123",
    ] {
        let url = CanonicalUrl::parse(other).unwrap();
        assert!(!ext.matches(&url).is_match(), "{other}");
    }
}

// ============================================================================
// Parser com fixtures reais
// ============================================================================

#[test]
fn test_pinterest_relay_payloads_reads_every_block() {
    assert_eq!(relay_payloads(&load_html("story_image_single")).len(), 3);
    assert_eq!(relay_payloads(&load_html("video_mp4")).len(), 2);
    assert!(relay_payloads("<html>sem dados</html>").is_empty());
    // Bloco quebrado não derruba a leitura dos outros.
    let broken = format!(
        "window.__PWS_RELAY_REGISTER_COMPLETED_REQUEST__(\"x\", {{quebrado);\n{}",
        load_html("video_mp4")
    );
    assert_eq!(relay_payloads(&broken).len(), 2);
}

#[test]
fn test_pinterest_image_pin_original_wins() {
    let res = parse_fixture("image_single", "463237511682560904").unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    assert_eq!(res.identity.content_id.as_str(), "463237511682560904");
    assert_eq!(
        res.canonical_url.as_str(),
        "https://www.pinterest.com/pin/463237511682560904/"
    );
    let best = best_direct(&res);
    assert_eq!(
        url_of(best),
        "https://i.pinimg.com/originals/fa/00/9a/fa009a6fad694134025e6cacfdd6d944.jpg"
    );
    assert_eq!(best.ext, "jpg");
    let r = best.resolution.unwrap();
    assert_eq!((r.width, r.height), (960, 960));
    assert!(res
        .formats
        .iter()
        .any(|f| url_of(f).contains("/736x/") && f.resolution.is_none()));
    assert_eq!(res.title, "Pin do Pinterest 463237511682560904");
    assert_eq!(res.creator.as_ref().unwrap().name, "Jeff Mitchell");
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
}

#[test]
fn test_pinterest_video_pin_prefers_720p_mp4_at_1080() {
    let res = parse_fixture("video_mp4", "664281013778109217").unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.title, "Origami");
    let best = best_direct(&res);
    assert_eq!(
        url_of(best),
        "https://v1.pinimg.com/videos/mc/720p/12/83/f0/1283f06c1c8fa040011cd7231f33f069.mp4"
    );
    let r = best.resolution.unwrap();
    assert_eq!((r.width, r.height), (1080, 1920));
    assert_eq!(best.acodec.as_deref(), Some("aac"), "MP4 já tem som");
    assert!(res
        .formats
        .iter()
        .any(|f| f.protocol == Protocol::Hls && url_of(f).ends_with(".m3u8")));
    assert_eq!(res.extra_metadata["duration"], 57.7);
}

#[test]
fn test_pinterest_story_pin_single_video_page() {
    let res = parse_fixture("story_video_single", "1084663891475263837").unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    let best = best_direct(&res);
    assert_eq!(
        url_of(best),
        "https://v1.pinimg.com/videos/mc/720p/c8/67/44/c86744113f242e233ac4470b394eddf4.mp4"
    );
    let r = best.resolution.unwrap();
    assert_eq!((r.width, r.height), (640, 1138));
    // As variantes expMp4 (_t1.._t4) não herdam a resolução do JSON (medido: são menores).
    let exp: Vec<_> = res
        .formats
        .iter()
        .filter(|f| url_of(f).contains("/expMp4/"))
        .collect();
    assert_eq!(exp.len(), 4);
    assert!(exp.iter().all(|f| f.resolution.is_none()));
    assert_eq!(res.extra_metadata["duration"], 14.9);
}

#[test]
fn test_pinterest_story_pin_pages_become_gallery_in_order() {
    let res = parse_fixture("story_video_pages", "299559812728280266").unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert_eq!(res.children.len(), 5);
    let expected = [
        "da/f8/70/daf870f8b7b1d4cc6871a4a0216a6ec8",
        "97/04/57/970457fb28c2503f8e7c50e6250b7496",
        "d0/0a/92/d00a92eb8aefd80a598a1c7845cb781d",
        "6c/bd/33/6cbd335c7411372306b17a1ee4facaea",
        "09/0a/42/090a42a74d6e1cadcaf41e6193f522d2",
    ];
    for (idx, (child, sig)) in res.children.iter().zip(expected).enumerate() {
        assert_eq!(child.kind, MediaKind::Video);
        assert_eq!(
            child.identity.content_id.as_str(),
            format!("299559812728280266_{}", idx + 1)
        );
        assert!(child.title.ends_with(&format!("[Item {}]", idx + 1)));
        let best = best_direct(child);
        assert_eq!(
            url_of(best),
            format!("https://v1.pinimg.com/videos/mc/720p/{sig}.mp4")
        );
        let r = best.resolution.unwrap();
        assert_eq!((r.width, r.height), (720, 1280));
    }
}

#[test]
fn test_pinterest_story_pin_single_image_uses_pin_original() {
    let res = parse_fixture("story_image_single", "1078189967040621445").unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    let best = best_direct(&res);
    assert_eq!(
        url_of(best),
        "https://i.pinimg.com/originals/c3/de/a5/c3dea5abb5814d7e2f471351ae20e048.jpg"
    );
}

#[test]
fn test_pinterest_embedded_external_video_is_refused_code_2() {
    let err = parse_fixture("embed_vimeo", "441282463481903715").unwrap_err();
    assert!(
        matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("outro site") && m.contains("player.vimeo.com")),
        "{err:?}"
    );
    assert_eq!(err.to_savor_error().category, ErrorCategory::Unsupported);
}

#[test]
fn test_pinterest_not_found_page() {
    let err = parse_fixture("not_found", "1").unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não encontrado")),
        "{err:?}"
    );
}

#[test]
fn test_pinterest_redux_form_gives_same_media_as_relay_form() {
    // Segunda forma real da página (~1 em 10 pedidos): dados em `__PWS_INITIAL_PROPS__`.
    let relay = parse_fixture("image_single", "463237511682560904").unwrap();
    let redux = parse_fixture("redux_image_single", "463237511682560904").unwrap();
    assert_eq!(redux.kind, MediaKind::Image);
    assert_eq!(url_of(best_direct(&redux)), url_of(best_direct(&relay)));
    assert_eq!(
        best_direct(&redux).resolution,
        best_direct(&relay).resolution
    );
    assert_eq!(redux.creator.as_ref().unwrap().name, "Jeff Mitchell");

    let relay = parse_fixture("video_mp4", "664281013778109217").unwrap();
    let redux = parse_fixture("redux_video_mp4", "664281013778109217").unwrap();
    assert_eq!(redux.kind, MediaKind::Video);
    assert_eq!(redux.title, "Origami");
    assert_eq!(url_of(best_direct(&redux)), url_of(best_direct(&relay)));
    let r = best_direct(&redux).resolution.unwrap();
    assert_eq!((r.width, r.height), (1080, 1920));
    assert_eq!(redux.extra_metadata["duration"], 57.7);
}

#[test]
fn test_pinterest_site_internal_errors_are_network_code_6() {
    // Formas reais (30/11/2026) em que o próprio servidor do Pinterest falhou ao montar a página:
    // `PinResource` com erro 403 (código interno 6427) e `INTERNAL GRAPHQL ERROR`.
    for (name, pin_id) in [
        ("redux_page_error", "441282463481903715"),
        ("graphql_error", "664281013778109217"),
    ] {
        let err = parse_fixture(name, pin_id).unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, ErrorCategory::Network, "{name}: {err:?}");
        assert_eq!(savor.code.as_str(), "PINTEREST_SITE_ERROR", "{name}");
        assert!(savor.retryable, "{name}");
    }
}

#[test]
fn test_pinterest_login_wall_is_auth_error_code_4() {
    // Página real (30/11/2026) em que o Pinterest pôs o muro de login para o visitante anônimo.
    let err = parse_fixture("login_wall", "463237511682560904").unwrap_err();
    let savor = err.to_savor_error();
    assert_eq!(savor.category, ErrorCategory::Auth, "{err:?}");
    assert_eq!(savor.code.as_str(), LOGIN_WALL_CODE);
    assert!(savor.to_string().contains("muro de login"));
}

#[test]
fn test_pinterest_page_without_data_fails_clearly() {
    let err = PinterestExtractor::new()
        .parse_pin_page("<html><body>nada</body></html>", "1")
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("sem os dados")));
}

#[test]
fn test_pinterest_other_pin_blocks_are_ignored() {
    // A página do pin A não serve para o pin B (bloco de pin relacionado não é misturado).
    let err = parse_fixture("image_single", "1084663891475263837").unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
}

/// Troca o bloco do pin por um objeto `data` sintético, mantendo o formato da página real.
fn synthetic_page(pin_id: &str, data: serde_json::Value) -> String {
    let mut data = data;
    data["entityId"] = serde_json::json!(pin_id);
    let payload = serde_json::json!({"data": {"v3GetPinQueryv2": {"__typename": "PinResponse", "data": data}}});
    format!("<script>window.__PWS_RELAY_REGISTER_COMPLETED_REQUEST__(\"q\", {payload});</script>")
}

#[test]
fn test_pinterest_synthetic_drm_marker_is_refused() {
    // Sintético: o Pinterest real não usa DRM; a marca é conferida por defesa.
    let html = synthetic_page(
        "123",
        serde_json::json!({
            "videos": {"videoList": {"v720P": {
                "url": "https://v1.pinimg.com/videos/mc/720p/aa/bb/cc/x.mp4",
                "width": 720, "height": 1280, "drmType": "widevine"
            }}}
        }),
    );
    let err = PinterestExtractor::new()
        .parse_pin_page(&html, "123")
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);
}

#[test]
fn test_pinterest_synthetic_carousel_is_refused_code_2() {
    // Sintético: carrossel não foi visto ao vivo; recusa clara em vez de baixar só a capa.
    let html = synthetic_page(
        "123",
        serde_json::json!({
            "images_orig": {"url": "https://i.pinimg.com/originals/aa/bb/cc/x.jpg"},
            "carouselData": {"carouselSlots": [{"id": "1"}, {"id": "2"}]}
        }),
    );
    let err = PinterestExtractor::new()
        .parse_pin_page(&html, "123")
        .unwrap_err();
    assert!(matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("Carrossel")));
}

#[test]
fn test_pinterest_media_outside_pinimg_is_ignored() {
    // Sintético: URL de mídia fora do CDN do Pinterest nunca vira formato.
    let html = synthetic_page(
        "123",
        serde_json::json!({
            "videos": {"videoList": {"v720P": {"url": "https://evil.example/x.mp4", "width": 1, "height": 1}}},
            "images_orig": {"url": "http://i.pinimg.com/originals/aa/bb/cc/x.jpg"}
        }),
    );
    let err = PinterestExtractor::new()
        .parse_pin_page(&html, "123")
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
}

// ============================================================================
// Rede (cliente HTTP falso)
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

struct FakePinterest {
    responses: Mutex<VecDeque<ExtractorHttpResponse>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakePinterest {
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
impl ExtractorHttpClient for FakePinterest {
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

async fn resolve_with(url: &str, http: &FakePinterest) -> Result<ResolvedResource, ExtractError> {
    resolve_with_cookies(url, http, &StaticCookies(None)).await
}

struct StaticCookies(Option<String>);

impl ExtractorCookieStore for StaticCookies {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        // Simula o escopo do arquivo Netscape: só domínios .pinterest.com.
        let host = url.split("://").nth(1)?.split('/').next()?;
        if host == "pinterest.com" || host.ends_with(".pinterest.com") {
            self.0.clone()
        } else {
            None
        }
    }
}

async fn resolve_with_cookies(
    url: &str,
    http: &FakePinterest,
    cookies: &StaticCookies,
) -> Result<ResolvedResource, ExtractError> {
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies,
        ..ExtractContext::default()
    };
    PinterestExtractor::new()
        .resolve(ctx, CanonicalUrl::parse(url).unwrap())
        .await
}

const IMAGE_PAGE: &str = "https://www.pinterest.com/pin/463237511682560904/";

#[tokio::test]
async fn test_pinterest_resolve_fetches_canonical_page_with_savor_agent() {
    let http = FakePinterest::new(vec![response(
        200,
        IMAGE_PAGE,
        load_html("image_single").as_bytes(),
        &[],
    )]);
    let res = resolve_with(
        "https://br.pinterest.com/pin/spiral--463237511682560904/?utm_source=x",
        &http,
    )
    .await
    .unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, IMAGE_PAGE);
    assert_eq!(reqs[0].headers["user-agent"], "Savor/1.0");
    assert!(!reqs[0].headers.contains_key("x-pinterest-pws-handler"));
    assert!(!reqs[0].headers.contains_key("cookie"));
}

#[tokio::test]
async fn test_pinterest_short_link_follows_redirect_to_pin() {
    let http = FakePinterest::new(vec![
        // pin.it → api.pinterest.com/url_shortener → www.pinterest.com/pin/<id>/sent/?invite_code=...
        response(
            200,
            "https://www.pinterest.com/pin/463237511682560904/sent/?invite_code=abc&sfo=1",
            b"<html></html>",
            &[],
        ),
        response(200, IMAGE_PAGE, load_html("image_single").as_bytes(), &[]),
    ]);
    let res = resolve_with("https://pin.it/5xT3Kd2", &http).await.unwrap();
    assert_eq!(res.identity.content_id.as_str(), "463237511682560904");
    let reqs = http.requests();
    assert_eq!(reqs[0].url, "https://pin.it/5xT3Kd2");
    assert_eq!(reqs[1].url, IMAGE_PAGE, "sem invite_code na página pedida");
}

#[tokio::test]
async fn test_pinterest_short_link_errors() {
    // Código inválido: o Pinterest manda para a página inicial.
    let http = FakePinterest::new(vec![response(
        200,
        "https://www.pinterest.com/",
        b"<html></html>",
        &[],
    )]);
    let err = resolve_with("https://pin.it/abc1234", &http)
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("Link curto")));

    // Destino fora do Pinterest: recusado, com o endereço sem segredo.
    let http = FakePinterest::new(vec![response(
        200,
        "https://example.com/produto?token=SEGREDO123",
        b"",
        &[],
    )]);
    let err = resolve_with("https://pin.it/abc1234", &http)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("fora do Pinterest") && !m.contains("SEGREDO123")),
        "{err:?}"
    );

    // Destino é um board: recusado com código 2.
    let http = FakePinterest::new(vec![response(
        200,
        "https://www.pinterest.com/nasa/space/",
        b"",
        &[],
    )]);
    let err = resolve_with("https://pin.it/abc1234", &http)
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::UnsupportedUrl(_)));
}

#[tokio::test]
async fn test_pinterest_http_error_matrix() {
    // (resposta, categoria, trecho esperado na mensagem)
    let cases: Vec<(ExtractorHttpResponse, ErrorCategory, &str)> = vec![
        (response(404, IMAGE_PAGE, b"", &[]), ErrorCategory::Extract, "não encontrado"),
        (response(410, IMAGE_PAGE, b"", &[]), ErrorCategory::Extract, "não encontrado"),
        (
            response(429, IMAGE_PAGE, b"", &[("Retry-After", "30")]),
            ErrorCategory::RateLimit,
            "30 segundos",
        ),
        (
            response(429, IMAGE_PAGE, b"", &[("Retry-After", "Wed, 02 Dec 2026 10:00:00 GMT")]),
            ErrorCategory::RateLimit,
            "Wed, 02 Dec 2026 10:00:00 GMT",
        ),
        (
            response(429, IMAGE_PAGE, b"", &[("Retry-After", "<script>x</script>")]),
            ErrorCategory::RateLimit,
            "mais tarde",
        ),
        (response(500, IMAGE_PAGE, b"", &[]), ErrorCategory::Network, "HTTP 500"),
        (response(502, IMAGE_PAGE, b"", &[]), ErrorCategory::Network, "HTTP 502"),
        (response(503, IMAGE_PAGE, b"", &[]), ErrorCategory::Network, "HTTP 503"),
        (response(418, IMAGE_PAGE, b"", &[]), ErrorCategory::Extract, "HTTP 418"),
        (response(401, IMAGE_PAGE, b"", &[]), ErrorCategory::Auth, "sem login"),
        (response(403, IMAGE_PAGE, b"", &[]), ErrorCategory::Auth, "sem login"),
        (
            response(
                200,
                "https://www.pinterest.com/login/?next=%2Fpin%2F463237511682560904%2F",
                b"<html></html>",
                &[],
            ),
            ErrorCategory::Auth,
            "sem login",
        ),
        (response(200, IMAGE_PAGE, b"", &[]), ErrorCategory::Extract, "sem os dados"),
        (
            response(
                200,
                IMAGE_PAGE,
                b"<script>window.__PWS_RELAY_REGISTER_COMPLETED_REQUEST__(\"q\", {quebrado);</script>",
                &[],
            ),
            ErrorCategory::Extract,
            "sem os dados",
        ),
    ];
    for (resp, category, needle) in cases {
        let status = resp.status_code;
        let http = FakePinterest::new(vec![resp]);
        let err = resolve_with(IMAGE_PAGE, &http).await.unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, category, "HTTP {status}: {err:?}");
        assert!(savor.to_string().contains(needle), "HTTP {status}: {savor}");
        assert!(!savor.to_string().contains("<script>"), "HTTP {status}");
        assert_eq!(http.requests().len(), 1, "sem repetição para HTTP {status}");
    }
}

// ============================================================================
// Cookies (S0181)
// ============================================================================

const SESSION: &str =
    "_pinterest_sess=SEGREDO_SESS_S0181_NAO_VAZAR; _auth=1; csrftoken=SEGREDO_CSRF_S0181";

fn image_page_with_auth(authenticated: bool) -> Vec<u8> {
    load_html("image_single")
        .replace(
            "\"is_authenticated\": false",
            &format!("\"is_authenticated\": {authenticated}"),
        )
        .into_bytes()
}

fn assert_no_secret(res: &ResolvedResource) {
    let json = serde_json::to_string(res).unwrap();
    assert!(!json.contains("SEGREDO"), "cookie vazou no recurso");
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
}

#[test]
fn test_pinterest_page_is_authenticated_reads_both_forms() {
    assert_eq!(
        page_is_authenticated(&load_html("image_single")),
        Some(false)
    );
    assert_eq!(
        page_is_authenticated(&load_html("redux_image_single")),
        Some(false)
    );
    assert_eq!(page_is_authenticated("<html></html>"), None);
}

#[tokio::test]
async fn test_pinterest_cookie_only_on_page_request() {
    let http = FakePinterest::new(vec![
        response(
            200,
            "https://www.pinterest.com/pin/463237511682560904/sent/?invite_code=abc",
            b"<html></html>",
            &[],
        ),
        response(200, IMAGE_PAGE, &image_page_with_auth(true), &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies("https://pin.it/5xT3Kd2", &http, &cookies)
        .await
        .unwrap();
    let reqs = http.requests();
    assert_eq!(reqs.len(), 2);
    assert!(!reqs[0].headers.contains_key("cookie"), "pin.it sem cookie");
    assert_eq!(reqs[1].headers["cookie"], SESSION, "página com cookie");
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
    assert_no_secret(&res);
}

#[tokio::test]
async fn test_pinterest_valid_session_has_no_warning() {
    let http = FakePinterest::new(vec![response(
        200,
        IMAGE_PAGE,
        &image_page_with_auth(true),
        &[],
    )]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies(IMAGE_PAGE, &http, &cookies)
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
    assert_eq!(http.requests().len(), 1);
}

#[tokio::test]
async fn test_pinterest_silently_rejected_session_sets_warning_without_new_request() {
    // Medido em 30/11/2026: `_pinterest_sess` inventado -> HTTP 200 com a página anônima.
    let http = FakePinterest::new(vec![response(
        200,
        IMAGE_PAGE,
        load_html("image_single").as_bytes(),
        &[],
    )]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies(IMAGE_PAGE, &http, &cookies)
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
async fn test_pinterest_non_session_cookies_never_warn() {
    // Sem `_pinterest_sess` e com `_auth=0`, a página anônima é o esperado: sem aviso.
    let http = FakePinterest::new(vec![response(
        200,
        IMAGE_PAGE,
        load_html("image_single").as_bytes(),
        &[],
    )]);
    let cookies = StaticCookies(Some("csrftoken=abc; _auth=0".to_string()));
    let res = resolve_with_cookies(IMAGE_PAGE, &http, &cookies)
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
}

#[tokio::test]
async fn test_pinterest_silently_rejected_session_and_login_wall_is_code_4() {
    let http = FakePinterest::new(vec![response(
        200,
        IMAGE_PAGE,
        load_html("login_wall").as_bytes(),
        &[],
    )]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(IMAGE_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    let savor = err.to_savor_error();
    assert_eq!(savor.category, ErrorCategory::Auth);
    assert!(savor.to_string().contains("recusou os cookies"), "{savor}");
    assert!(!savor.to_string().contains("SEGREDO"));
    assert_eq!(http.requests().len(), 1);
}

#[tokio::test]
async fn test_pinterest_refused_cookies_retry_once_without_cookies_and_warn() {
    for refusal in [
        response(403, IMAGE_PAGE, b"", &[]),
        response(401, IMAGE_PAGE, b"", &[]),
        response(
            200,
            "https://www.pinterest.com/login/?next=%2Fpin%2F",
            b"<html></html>",
            &[],
        ),
    ] {
        let status = refusal.status_code;
        let http = FakePinterest::new(vec![
            refusal,
            response(200, IMAGE_PAGE, load_html("image_single").as_bytes(), &[]),
        ]);
        let cookies = StaticCookies(Some(SESSION.to_string()));
        let res = resolve_with_cookies(IMAGE_PAGE, &http, &cookies)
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
async fn test_pinterest_refused_cookies_and_refused_anonymous_is_code_4_without_secret() {
    let http = FakePinterest::new(vec![
        response(403, IMAGE_PAGE, b"", &[]),
        response(403, IMAGE_PAGE, b"", &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(IMAGE_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    let savor = err.to_savor_error();
    assert_eq!(savor.category, ErrorCategory::Auth);
    assert!(savor.to_string().contains("recusou os cookies"));
    assert!(!format!("{err:?}").contains("SEGREDO"));
    assert_eq!(http.requests().len(), 2, "no máximo 2 pedidos, sem laço");
}

#[tokio::test]
async fn test_pinterest_refused_cookies_then_login_wall_is_code_4() {
    let http = FakePinterest::new(vec![
        response(403, IMAGE_PAGE, b"", &[]),
        response(200, IMAGE_PAGE, load_html("login_wall").as_bytes(), &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(IMAGE_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Auth);
    assert!(err.to_string().contains("recusou os cookies"), "{err}");
}

#[tokio::test]
async fn test_pinterest_refused_cookies_then_other_error_keeps_that_error() {
    let http = FakePinterest::new(vec![
        response(403, IMAGE_PAGE, b"", &[]),
        response(429, IMAGE_PAGE, b"", &[("Retry-After", "5")]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(IMAGE_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::RateLimit);
    assert_eq!(http.requests().len(), 2);
}

#[tokio::test]
async fn test_pinterest_refused_routes_do_not_touch_network() {
    for url in [
        "https://www.pinterest.com/nasa/space/",
        "https://www.pinterest.com/nasa/",
        "https://www.pinterest.com/nasa/_saved/",
        "https://v1.pinimg.com/videos/mc/hls/12/83/f0/x.m3u8",
    ] {
        let http = FakePinterest::new(Vec::new());
        let err = resolve_with(url, &http).await.unwrap_err();
        assert!(
            matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("ainda não suportado")),
            "{url}: {err:?}"
        );
        assert!(http.requests().is_empty(), "{url}");
    }
}
