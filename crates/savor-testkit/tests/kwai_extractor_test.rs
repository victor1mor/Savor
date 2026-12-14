#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator do Kwai (S0261).
//!
//! As fixtures `fixtures/extractors/kwai/*.html` foram gravadas da página pública real em
//! 30/11/2026 (sem cookie, User-Agent `Savor/1.0`) e enxutas: só o bloco `window.__NUXT__`, sem os
//! vídeos recomendados e sem as metatags; o parâmetro `tag=` das URLs do CDN virou `REMOVIDO`.
//! Casos sintéticos (DRM, post sem vídeo, erros HTTP) são montados no próprio teste e marcados.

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
use savor_extractors::kwai::{
    page_is_logged_in, parse_nuxt_state, KwaiUrlType, COOKIES_EXPIRED_WARNING_KEY,
};
use savor_extractors::KwaiExtractor;

const VIDEO_ID: &str = "5257539725394987314";
const VIDEO_PAGE: &str = "https://www.kwai.com/@_minevlog_/video/5257539725394987314";

fn fixture_dir() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("fixtures").exists() {
        if !current.pop() {
            break;
        }
    }
    current.join("fixtures").join("extractors").join("kwai")
}

/// Lê a fixture com fim de linha normalizado (o Git do Windows pode entregar CRLF).
fn load_html(name: &str) -> String {
    fs::read_to_string(fixture_dir().join(format!("{name}.html")))
        .expect("ler fixture")
        .replace("\r\n", "\n")
}

fn parse_fixture(name: &str, id: &str) -> Result<ResolvedResource, ExtractError> {
    KwaiExtractor::new().parse_video_page(&load_html(name), id)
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

/// Página sintética com um só item em `photoList` (para casos que a página real não mostra).
fn synthetic_page(item: serde_json::Value, is_login: bool) -> String {
    format!(
        "<script>window.__NUXT__={{layout:\"default\",data:[{{photoList:[{item}]}}],state:{{isLogin:{is_login}}}}};</script>"
    )
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_kwai_url_routes() {
    let video = |id: &str, user: Option<&str>| {
        Some(KwaiUrlType::Video {
            id: id.to_string(),
            user: user.map(str::to_string),
        })
    };
    let short = |host: &str, code: &str| {
        Some(KwaiUrlType::ShortLink {
            host: host.to_string(),
            code: code.to_string(),
        })
    };
    let cases: Vec<(&str, Option<KwaiUrlType>)> = vec![
        (VIDEO_PAGE, video(VIDEO_ID, Some("_minevlog_"))),
        (
            "https://kwai.com/@_minevlog_/video/5257539725394987314?userId=1&cc=COPY_LINK",
            video(VIDEO_ID, Some("_minevlog_")),
        ),
        (
            "https://www.kwai.com/video/5257539725394987314",
            video(VIDEO_ID, None),
        ),
        (
            "https://m.kwai.com/photo/150001769031422/5257539725394987314",
            video(VIDEO_ID, None),
        ),
        ("https://kw.ai/p/CCzy11ul", short("kw.ai", "CCzy11ul")),
        ("https://s.kw.ai/p/CCzy11ul", short("s.kw.ai", "CCzy11ul")),
        (
            "https://k.kwai.com/p/CCzy11ul",
            short("k.kwai.com", "CCzy11ul"),
        ),
        (
            "https://kwai-video.com/p/CCzy11ul",
            short("kwai-video.com", "CCzy11ul"),
        ),
        (
            "https://www.kwai.com/@_minevlog_",
            Some(KwaiUrlType::Profile("_minevlog_".to_string())),
        ),
        (
            "https://www.kwai.com/@_minevlog_/live",
            Some(KwaiUrlType::Live),
        ),
        ("https://www.kwai.com/live/123", Some(KwaiUrlType::Live)),
        (
            "https://www.kuaishou.com/short-video/3x123",
            Some(KwaiUrlType::Kuaishou),
        ),
        ("https://v.kuaishou.com/abc", Some(KwaiUrlType::Kuaishou)),
        ("https://www.kwai.com/", None),
        ("https://www.kwai.com/foryou", None),
        ("https://www.kwai.com/@user/video/abc", None),
        ("https://www.kwai.com/@user/video/123/extra", None),
        ("https://kw.ai/p/", None),
        ("https://kw.ai/p/co-de", None),
        ("https://kw.ai/abc", None),
        ("https://evil.com/@user/video/123", None),
        ("https://kwai.com.evil.com/@user/video/123", None),
    ];
    for (raw, expected) in cases {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(KwaiExtractor::parse_url_type(&url), expected, "{raw}");
    }
}

#[test]
fn test_kwai_matches_and_descriptor() {
    let ext = KwaiExtractor::new();
    let score = |raw: &str| ext.matches(&CanonicalUrl::parse(raw).unwrap());
    assert_eq!(score(VIDEO_PAGE), MatchScore::Exact(100));
    assert_eq!(score("https://kw.ai/p/CCzy11ul"), MatchScore::Exact(100));
    assert_eq!(
        score("https://www.kwai.com/@_minevlog_"),
        MatchScore::High(90)
    );
    assert_eq!(score("https://www.kwai.com/foryou"), MatchScore::Low(20));
    assert_eq!(score("https://www.tiktok.com/@a/video/1"), MatchScore::None);
    assert_eq!(
        score("https://kwai.com.evil.com/@a/video/1"),
        MatchScore::None
    );
    let desc = ext.descriptor();
    assert_eq!(desc.id.as_str(), "kwai");
    let hosts: Vec<&str> = desc.supported_hosts.iter().map(|h| h.as_str()).collect();
    for host in [
        "www.kwai.com",
        "m.kwai.com",
        "kw.ai",
        "s.kw.ai",
        "k.kwai.com",
        "kwai-video.com",
    ] {
        assert!(hosts.contains(&host), "{host}");
    }
    assert!(!hosts.iter().any(|h| h.contains("kuaishou")));
}

// ============================================================================
// Leitor do estado do Nuxt
// ============================================================================

#[test]
fn test_kwai_nuxt_reader_resolves_function_parameters() {
    let state = parse_nuxt_state(&load_html("video_page")).expect("estado do Nuxt");
    assert_eq!(state["layout"], "default");
    assert_eq!(state["state"]["isLogin"], false);
    assert_eq!(state["state"]["startup"]["country_Code"], "BR");
    let item = &state["data"][0]["photoList"][0];
    assert_eq!(item["photo_id_str"], VIDEO_ID);
    assert_eq!(item["kwai_id"], "_minevlog_");
    assert_eq!(item["ext_params"]["w"], 720);
    assert_eq!(item["ext_params"]["h"], 1280);
    // Os recomendados foram tirados da fixture: os outros lugares de `Array(3)` ficam nulos.
    assert!(state["data"][0]["photoList"][1].is_null());
    let reps = &item["transcode_manifest_info"]["adaptationSet"][0]["representation"];
    assert_eq!(reps[0]["videoCodec"], "hevc");
    assert_eq!(reps[1]["videoCodec"], "avc");
    assert_eq!(reps[1]["fileSize"], 32_895_306);
    // `\u002F` vira `/`.
    assert!(reps[1]["url"]
        .as_str()
        .unwrap()
        .starts_with("https://aws-br-cdn.kwai.net/upic/2026/10/30/10/"));
    // Número com ponto inicial (`.706...`) e negativo.
    let mos = item["transcode_manifest_info"]["videoFeature"]["mosScore"]
        .as_f64()
        .unwrap();
    assert!(mos > 0.7 && mos < 0.71, "{mos}");
    assert_eq!(reps[0]["realLoudness"], -20.801);
}

#[test]
fn test_kwai_nuxt_reader_accepts_plain_object_and_escapes() {
    let html = r#"<script>window.__NUXT__={a:"x\u002Fy\"z",'b':[1,-2.5,.5,2e3,true,null,void 0],"c-d":{},e:Array(2),f:"\ud83d\ude00"};</script>"#;
    let v = parse_nuxt_state(html).unwrap();
    assert_eq!(v["a"], "x/y\"z");
    assert_eq!(
        v["b"],
        serde_json::json!([1, -2.5, 0.5, 2000.0, true, null, null])
    );
    assert_eq!(v["c-d"], serde_json::json!({}));
    assert_eq!(v["e"], serde_json::json!([null, null]));
    assert_eq!(v["f"], "😀");
}

#[test]
fn test_kwai_nuxt_reader_refuses_code() {
    for html in [
        "<script>window.__NUXT__=(function(a){fetch(\"x\");return {}}(1));</script>",
        "<script>window.__NUXT__={a:alert(1)};</script>",
        "<script>window.__NUXT__={a:new Date(1)};</script>",
        "<script>window.__NUXT__={a:b.c};</script>",
        "<script>window.__NUXT__={a:1+1};</script>",
        "<script>window.__NUXT__={a:\"sem fim</script>",
        "<script>window.__NUXT__=(function(a){return {x:a}}(1);</script>",
        "<script>nada aqui</script>",
    ] {
        assert!(parse_nuxt_state(html).is_none(), "{html}");
    }
    // Aninhamento exagerado é recusado sem estourar a pilha.
    let deep = format!(
        "<script>window.__NUXT__={}{}</script>",
        "[".repeat(10_000),
        "]".repeat(10_000)
    );
    assert!(parse_nuxt_state(&deep).is_none());
}

// ============================================================================
// Página do vídeo
// ============================================================================

#[test]
fn test_kwai_video_page_prefers_h264_with_highest_bitrate() {
    let res = parse_fixture("video_page", VIDEO_ID).unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.identity.platform_id.as_str(), "kwai");
    assert_eq!(res.identity.content_id.as_str(), VIDEO_ID);
    assert_eq!(res.canonical_url.as_str(), VIDEO_PAGE);
    assert_eq!(
        res.title, "Vídeo de VLOG•BLOG💖 no Kwai",
        "legenda \"...\" vira título padrão"
    );
    let creator = res.creator.as_ref().unwrap();
    assert_eq!(creator.id.as_deref(), Some("_minevlog_"));
    assert_eq!(
        creator.url.as_ref().unwrap().as_str(),
        "https://www.kwai.com/@_minevlog_"
    );
    assert_eq!(res.formats.len(), 2);
    let best = best_direct(&res);
    assert_eq!(best.format_id, "mp4-h264");
    assert_eq!(best.vcodec.as_deref(), Some("h264"));
    assert_eq!(best.acodec.as_deref(), Some("aac"));
    assert_eq!(best.resolution.unwrap().height, 1280);
    assert_eq!(best.resolution.unwrap().width, 720);
    assert_eq!(best.bitrate.unwrap().as_kbps(), 3018);
    assert_eq!(best.byte_count.unwrap().as_u64(), 32_895_306);
    let url = best.url.as_ref().unwrap().as_str();
    assert!(url.starts_with("https://aws-br-cdn.kwai.net/"), "{url}");
    assert!(
        url.contains("_b_B2fd557a71930d28c9f55f263c6a2d8d8.mp4"),
        "{url}"
    );
    let hevc = res
        .formats
        .iter()
        .find(|f| f.format_id == "mp4-hevc")
        .unwrap();
    assert_eq!(hevc.byte_count.unwrap().as_u64(), 21_821_714);
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
    assert_eq!(res.extra_metadata["duration"], 87.192);
    assert_eq!(res.extra_metadata["created_at"], "2026-10-30 10:51:29");
    assert!(res.extra_metadata["description"].is_null());
    let thumb = &res.thumbnails[0];
    assert!(thumb
        .url
        .as_str()
        .starts_with("https://aws-br-pic.kwai.net/"));
}

#[test]
fn test_kwai_video_page_other_id_is_not_found() {
    let err = parse_fixture("video_page", "5193081956476177854").unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não encontrado")),
        "{err:?}"
    );
}

#[test]
fn test_kwai_not_found_page() {
    let err = parse_fixture("not_found", "1111111111111111111").unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não encontrado")),
        "{err:?}"
    );
}

#[test]
fn test_kwai_page_without_data_fails_clearly() {
    let err = KwaiExtractor::new()
        .parse_video_page("<html></html>", VIDEO_ID)
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("sem os dados")),
        "{err:?}"
    );
}

#[test]
fn test_kwai_synthetic_drm_marker_is_refused_code_5() {
    // Sintético: o Kwai real não marca DRM; defesa contra mudança do site.
    let page = synthetic_page(
        serde_json::json!({
            "photo_id_str": "1",
            "transcode_manifest_info": {"adaptationSet": [{"representation": [{
                "url": "https://aws-br-cdn.kwai.net/x.mp4", "videoCodec": "avc",
                "drmType": "widevine"
            }]}]}
        }),
        false,
    );
    let err = KwaiExtractor::new()
        .parse_video_page(&page, "1")
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);
}

#[test]
fn test_kwai_synthetic_post_without_video_is_refused_code_2() {
    // Sintético: post sem vídeo (foto ou carrossel; nenhum achado ao vivo).
    let page = synthetic_page(
        serde_json::json!({"photo_id_str": "1", "caption": "foto", "ext_params": {"mtype": 2}}),
        false,
    );
    let err = KwaiExtractor::new()
        .parse_video_page(&page, "1")
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("ainda não suportado")),
        "{err:?}"
    );
}

#[test]
fn test_kwai_media_outside_kwai_cdn_is_ignored() {
    // Sintético: URL fora de `*.kwai.net` (ou sem HTTPS) nunca vira formato.
    let page = synthetic_page(
        serde_json::json!({
            "photo_id_str": "1",
            "transcode_manifest_info": {"adaptationSet": [{"representation": [
                {"url": "https://evil.example/x.mp4", "videoCodec": "avc"},
                {"url": "http://aws-br-cdn.kwai.net/x.mp4", "videoCodec": "avc"},
                {"url": "https://kwai.net.evil.com/x.mp4", "videoCodec": "avc"}
            ]}]},
            "main_mv_urls": [{"url": "https://evil.example/y.mp4"}]
        }),
        false,
    );
    let err = KwaiExtractor::new()
        .parse_video_page(&page, "1")
        .unwrap_err();
    assert!(matches!(err, ExtractError::UnsupportedUrl(_)), "{err:?}");
}

#[test]
fn test_kwai_main_mv_url_fallback_and_caption_title() {
    // Sintético: sem `transcode_manifest_info`, usa o `main_mv_urls` (mesmo arquivo da H.264).
    let page = synthetic_page(
        serde_json::json!({
            "photo_id_str": "1",
            "caption": "  Meu   vídeo  ",
            "kwai_id": "fulano",
            "user_name": "Fulano",
            "ext_params": {"w": 720, "h": 1280},
            "main_mv_urls": [{"url": "https://ak-br-cdn.kwai.net/a_b_x.mp4?tag=1"}]
        }),
        false,
    );
    let res = KwaiExtractor::new().parse_video_page(&page, "1").unwrap();
    assert_eq!(res.title, "Meu vídeo");
    assert_eq!(res.formats.len(), 1);
    assert_eq!(res.formats[0].format_id, "mp4-main");
    assert_eq!(res.formats[0].resolution.unwrap().height, 1280);
    assert_eq!(
        res.canonical_url.as_str(),
        "https://www.kwai.com/@fulano/video/1"
    );
}

// ============================================================================
// Rede (cliente HTTP falso)
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

struct FakeKwai {
    responses: Mutex<VecDeque<ExtractorHttpResponse>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeKwai {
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
impl ExtractorHttpClient for FakeKwai {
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
        // Simula o escopo do arquivo Netscape: só domínios .kwai.com.
        let host = url.split("://").nth(1)?.split('/').next()?;
        if host == "kwai.com" || host.ends_with(".kwai.com") {
            self.0.clone()
        } else {
            None
        }
    }
}

async fn resolve_with_cookies(
    url: &str,
    http: &FakeKwai,
    cookies: &StaticCookies,
) -> Result<ResolvedResource, ExtractError> {
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies,
        ..ExtractContext::default()
    };
    KwaiExtractor::new()
        .resolve(ctx, CanonicalUrl::parse(url).unwrap())
        .await
}

async fn resolve_with(url: &str, http: &FakeKwai) -> Result<ResolvedResource, ExtractError> {
    resolve_with_cookies(url, http, &StaticCookies(None)).await
}

fn video_body() -> Vec<u8> {
    load_html("video_page").into_bytes()
}

#[tokio::test]
async fn test_kwai_resolve_fetches_canonical_page_with_savor_agent() {
    let http = FakeKwai::new(vec![response(200, VIDEO_PAGE, &video_body(), &[])]);
    let res = resolve_with(
        "https://kwai.com/@_minevlog_/video/5257539725394987314?cc=COPY_LINK&share_id=x",
        &http,
    )
    .await
    .unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, VIDEO_PAGE, "sem parâmetros de rastreio");
    assert_eq!(reqs[0].headers["user-agent"], "Savor/1.0");
    assert!(!reqs[0].headers.contains_key("cookie"));
}

#[tokio::test]
async fn test_kwai_mobile_photo_url_uses_video_page() {
    let http = FakeKwai::new(vec![response(
        200,
        "https://www.kwai.com/video/5257539725394987314",
        &video_body(),
        &[],
    )]);
    let res = resolve_with(
        "https://m.kwai.com/photo/150001769031422/5257539725394987314",
        &http,
    )
    .await
    .unwrap();
    assert_eq!(res.identity.content_id.as_str(), VIDEO_ID);
    assert_eq!(res.canonical_url.as_str(), VIDEO_PAGE);
    assert_eq!(
        http.requests()[0].url,
        "https://www.kwai.com/video/5257539725394987314"
    );
}

#[tokio::test]
async fn test_kwai_short_link_follows_redirect_to_video() {
    let http = FakeKwai::new(vec![
        // kw.ai/p/<código> → 302 → www.kwai.com/@.../video/<id>?userId=...&share_device_id=...
        response(
            200,
            "https://www.kwai.com/@_minevlog_/video/5257539725394987314?cc=COPY_LINK&share_device_id=ANDROID_x",
            b"<html></html>",
            &[],
        ),
        response(200, VIDEO_PAGE, &video_body(), &[]),
    ]);
    let res = resolve_with("https://kw.ai/p/CCzy11ul", &http)
        .await
        .unwrap();
    assert_eq!(res.identity.content_id.as_str(), VIDEO_ID);
    let reqs = http.requests();
    assert_eq!(reqs[0].url, "https://kw.ai/p/CCzy11ul");
    assert_eq!(
        reqs[1].url, VIDEO_PAGE,
        "sem share_device_id na página pedida"
    );
}

#[tokio::test]
async fn test_kwai_short_link_errors() {
    // Código inválido (medido): o kw.ai responde 200 nele mesmo.
    let http = FakeKwai::new(vec![response(200, "https://kw.ai/p/zzzzzzzz", b"x", &[])]);
    let err = resolve_with("https://kw.ai/p/zzzzzzzz", &http)
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("Link curto")));

    // Código vazio/vencido levando à página inicial (medido: 302 para www.kwai.com).
    let http = FakeKwai::new(vec![response(200, "https://www.kwai.com/", b"", &[])]);
    let err = resolve_with("https://k.kwai.com/p/abc", &http)
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("Link curto")));

    // Destino fora do Kwai: recusado, com o endereço sem segredo.
    let http = FakeKwai::new(vec![response(
        200,
        "https://example.com/promo?token=SEGREDO123",
        b"",
        &[],
    )]);
    let err = resolve_with("https://kw.ai/p/abc", &http)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("fora do Kwai") && !m.contains("SEGREDO123")),
        "{err:?}"
    );

    // Destino é um perfil: código 2.
    let http = FakeKwai::new(vec![response(
        200,
        "https://www.kwai.com/@fulano",
        b"",
        &[],
    )]);
    let err = resolve_with("https://kw.ai/p/abc", &http)
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::UnsupportedUrl(_)));

    // 404 e 429 no link curto, sem repetição.
    let http = FakeKwai::new(vec![response(404, "https://kw.ai/p/abc", b"", &[])]);
    let err = resolve_with("https://kw.ai/p/abc", &http)
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("Link curto")));
    let http = FakeKwai::new(vec![response(
        429,
        "https://kw.ai/p/abc",
        b"",
        &[("Retry-After", "7")],
    )]);
    let err = resolve_with("https://kw.ai/p/abc", &http)
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::RateLimit);
    assert_eq!(http.requests().len(), 1);
}

#[tokio::test]
async fn test_kwai_http_error_matrix() {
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
            response(502, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Network,
            "HTTP 502",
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
            "sem login",
        ),
        (
            response(403, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            response(
                200,
                "https://www.kwai.com/login?redirect=%2Fvideo",
                b"",
                &[],
            ),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            response(200, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Extract,
            "sem os dados",
        ),
        (
            response(
                200,
                VIDEO_PAGE,
                b"<script>window.__NUXT__=(function(a){return {quebrado</script>",
                &[],
            ),
            ErrorCategory::Extract,
            "sem os dados",
        ),
        (
            response(200, VIDEO_PAGE, load_html("not_found").as_bytes(), &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
    ];
    for (resp, category, needle) in cases {
        let status = resp.status_code;
        let http = FakeKwai::new(vec![resp]);
        let err = resolve_with(VIDEO_PAGE, &http).await.unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, category, "HTTP {status}: {err:?}");
        assert!(savor.to_string().contains(needle), "HTTP {status}: {savor}");
        assert!(!savor.to_string().contains("<script>"), "HTTP {status}");
        assert_eq!(http.requests().len(), 1, "sem repetição para HTTP {status}");
    }
}

#[tokio::test]
async fn test_kwai_refused_routes_do_not_touch_network() {
    for url in [
        "https://www.kwai.com/@_minevlog_",
        "https://www.kwai.com/@_minevlog_/live",
        "https://www.kwai.com/live/123",
        "https://www.kuaishou.com/short-video/3x123",
        "https://www.kwai.com/foryou",
    ] {
        let http = FakeKwai::new(Vec::new());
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
    "kuaishou.web.st=SEGREDO_ST_S0261_NAO_VAZAR; userId=SEGREDO_UID_S0261; did=web_x";

fn video_body_logged_in(logged_in: bool) -> Vec<u8> {
    let html = load_html("video_page");
    assert!(html.contains("isLogin:a,"), "a fixture mudou");
    html.replace("isLogin:a,", &format!("isLogin:{logged_in},"))
        .into_bytes()
}

fn assert_no_secret(res: &ResolvedResource) {
    let json = serde_json::to_string(res).unwrap();
    assert!(!json.contains("SEGREDO"), "cookie vazou no recurso");
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
}

#[test]
fn test_kwai_page_is_logged_in() {
    assert_eq!(page_is_logged_in(&load_html("video_page")), Some(false));
    assert_eq!(
        page_is_logged_in(&String::from_utf8(video_body_logged_in(true)).unwrap()),
        Some(true)
    );
    assert_eq!(page_is_logged_in("<html></html>"), None);
}

#[tokio::test]
async fn test_kwai_cookie_only_on_page_request() {
    let http = FakeKwai::new(vec![
        response(200, VIDEO_PAGE, b"<html></html>", &[]),
        response(200, VIDEO_PAGE, &video_body_logged_in(true), &[]),
    ]);
    // O link curto `k.kwai.com` também é `.kwai.com`: mesmo assim vai sem cookie.
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies("https://k.kwai.com/p/CCzy11ul", &http, &cookies)
        .await
        .unwrap();
    let reqs = http.requests();
    assert_eq!(reqs.len(), 2);
    assert!(
        !reqs[0].headers.contains_key("cookie"),
        "link curto sem cookie"
    );
    assert_eq!(reqs[1].headers["cookie"], SESSION, "página com cookie");
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
    assert_no_secret(&res);
}

#[tokio::test]
async fn test_kwai_silently_rejected_session_sets_warning_without_new_request() {
    let http = FakeKwai::new(vec![response(200, VIDEO_PAGE, &video_body(), &[])]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies(VIDEO_PAGE, &http, &cookies)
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
async fn test_kwai_anonymous_site_cookies_never_warn() {
    // Só os cookies que o Kwai grava para qualquer visitante: a página anônima é o esperado.
    let http = FakeKwai::new(vec![response(200, VIDEO_PAGE, &video_body(), &[])]);
    let cookies = StaticCookies(Some(
        "kpn=KWAI; bucket=br; did=web_x; countryInfo=BRA".to_string(),
    ));
    let res = resolve_with_cookies(VIDEO_PAGE, &http, &cookies)
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
}

#[tokio::test]
async fn test_kwai_refused_cookies_retry_once_without_cookies_and_warn() {
    for refusal in [
        response(403, VIDEO_PAGE, b"", &[]),
        response(401, VIDEO_PAGE, b"", &[]),
        response(200, "https://www.kwai.com/login", b"<html></html>", &[]),
    ] {
        let status = refusal.status_code;
        let http = FakeKwai::new(vec![refusal, response(200, VIDEO_PAGE, &video_body(), &[])]);
        let cookies = StaticCookies(Some(SESSION.to_string()));
        let res = resolve_with_cookies(VIDEO_PAGE, &http, &cookies)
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
async fn test_kwai_refused_cookies_and_refused_anonymous_is_code_4_without_secret() {
    let http = FakeKwai::new(vec![
        response(403, VIDEO_PAGE, b"", &[]),
        response(403, VIDEO_PAGE, b"", &[]),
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
async fn test_kwai_refused_cookies_then_other_error_keeps_that_error() {
    let http = FakeKwai::new(vec![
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
