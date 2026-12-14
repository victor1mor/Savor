#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator de links públicos do Dropbox (S0465).
//!
//! As fixtures `fixtures/extractors/dropbox_publico/*.html` foram gravadas do site real em
//! 01/12/2026 (sem cookie, `User-Agent: Savor/1.0`, a partir do Brasil) e enxutas: de cada página
//! ficou só o `<title>` e as metatags `og:*`/`twitter:*` (sem scripts, sem tokens). Os links são
//! públicos e já estavam na internet (o de vídeo é o vídeo de teste do próprio yt-dlp). As
//! respostas do pedido `dl=1` (cabeçalhos `Content-Range`, `Content-Type`, endereço final) são as
//! medidas no mesmo dia e vêm montadas no teste. Casos sintéticos estão marcados.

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
use savor_extractors::dropbox_publico::{
    DownloadProbe, DropboxShare, DropboxUrlType, SharePage, COOKIES_EXPIRED_WARNING_KEY,
};
use savor_extractors::DropboxPublicoExtractor;

/// Vídeo de teste do yt-dlp (link antigo `/s/` que o Dropbox manda para este `/scl/fi/`).
const VIDEO_PAGE: &str = "https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/youtube-dl-test-video-BaW_jenozKc.mp4?rlkey=zae0yts5dh5e6hh4jduo25w7v&dl=0";
const VIDEO_DOWNLOAD: &str = "https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/youtube-dl-test-video-BaW_jenozKc.mp4?rlkey=zae0yts5dh5e6hh4jduo25w7v&dl=1";
const VIDEO_LEGACY: &str = "https://www.dropbox.com/s/nelirfsxnmcfbfh/youtube-dl%20test%20video%20%27%C3%A4%22BaW_jenozKc.mp4?dl=0";
const AUDIO_PAGE: &str = "https://www.dropbox.com/scl/fi/pq2ocwtkt950yxvgzbkxv/introduction.mp3?rlkey=6naw9lptsojpecigsmka33je2&dl=0";
const IMAGE_PAGE: &str = "https://www.dropbox.com/scl/fi/fiv13iwlppctow3ocjppy/settings_GoProLabs.JPG?rlkey=76fbpjrr68iau1sbsm6czf334&st=4fuixxwq&dl=0";
/// Endereço final do `dl=1` medido (o token do CDN é temporário; aqui é só a forma).
const CDN_FINAL: &str = "https://uc27b85db5caebee34ffe08b3d39.dl.dropboxusercontent.com/cd/0/get/TOKEN_TEMPORARIO/file?dl=1";
const PASSWORD_FINAL: &str = "https://www.dropbox.com/sm/password?cont=%2Fscl%2Ffi%2Fsdqpval8kwoj4w9m4w8wj%2FLecture-1.mp4%3Fdl%3D0%26intercept_page%3Dpassword%26rlkey%3D1qal1e8r7j7qpu16hyiyun69y&content_id=Ai2i-AJnE5Bpk_ZzdGohKQ6rkbh5PZD7wzM";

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
        .join("dropbox_publico")
}

/// Lê a fixture com fim de linha normalizado (o Git do Windows pode entregar CRLF).
fn load_html(name: &str) -> String {
    fs::read_to_string(fixture_dir().join(format!("{name}.html")))
        .expect("ler fixture")
        .replace("\r\n", "\n")
}

fn extractor() -> DropboxPublicoExtractor {
    DropboxPublicoExtractor::new()
}

fn route(url: &str) -> Option<DropboxUrlType> {
    DropboxPublicoExtractor::parse_url_type(&CanonicalUrl::parse(url).unwrap())
}

fn share_of(url: &str) -> DropboxShare {
    route(url)
        .and_then(|r| match r {
            DropboxUrlType::File(share) => Some(share),
            _ => None,
        })
        .expect("deveria ser link de arquivo")
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_dropbox_file_routes_keep_only_rlkey_and_st() {
    let cases = [
        (VIDEO_PAGE, VIDEO_PAGE),
        (
            // `&amp;` não, mas `raw=1`, `preview`, `dl=1` e rastreio saem; `st` fica.
            "https://www.dropbox.com/scl/fi/fiv13iwlppctow3ocjppy/settings_GoProLabs.JPG?raw=1&st=4fuixxwq&utm_source=x&rlkey=76fbpjrr68iau1sbsm6czf334&preview=a.jpg",
            IMAGE_PAGE,
        ),
        (
            "http://dropbox.com/scl/fi/pq2ocwtkt950yxvgzbkxv/introduction.mp3?rlkey=6naw9lptsojpecigsmka33je2&dl=1",
            AUDIO_PAGE,
        ),
        (
            "https://dl.dropbox.com/scl/fi/pq2ocwtkt950yxvgzbkxv/introduction.mp3?rlkey=6naw9lptsojpecigsmka33je2",
            AUDIO_PAGE,
        ),
        (
            "https://www.dropbox.com/e/scl/fi/pq2ocwtkt950yxvgzbkxv/introduction.mp3?rlkey=6naw9lptsojpecigsmka33je2",
            AUDIO_PAGE,
        ),
        (
            "https://dl.dropboxusercontent.com/scl/fi/pq2ocwtkt950yxvgzbkxv/introduction?rlkey=6naw9lptsojpecigsmka33je2",
            "https://www.dropbox.com/scl/fi/pq2ocwtkt950yxvgzbkxv/introduction?rlkey=6naw9lptsojpecigsmka33je2&dl=0",
        ),
        (VIDEO_LEGACY, VIDEO_LEGACY),
        (
            "https://www.dropbox.com/s/nelirfsxnmcfbfh",
            "https://www.dropbox.com/s/nelirfsxnmcfbfh?dl=0",
        ),
        (
            "https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0?rlkey=zae0yts5dh5e6hh4jduo25w7v",
            "https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0?rlkey=zae0yts5dh5e6hh4jduo25w7v&dl=0",
        ),
    ];
    for (input, page) in cases {
        let share = share_of(input);
        assert_eq!(share.page_url(), page, "{input}");
        assert_eq!(
            share.download_url(),
            page.replace("dl=0", "dl=1"),
            "{input}"
        );
    }
    let legacy = share_of(VIDEO_LEGACY);
    assert!(legacy.legacy);
    assert_eq!(legacy.id, "nelirfsxnmcfbfh");
    assert_eq!(legacy.rlkey, None);
    let image = share_of(IMAGE_PAGE);
    assert!(!image.legacy);
    assert_eq!(image.id, "fiv13iwlppctow3ocjppy");
    assert_eq!(image.st.as_deref(), Some("4fuixxwq"));
}

#[test]
fn test_dropbox_rlkey_with_strange_characters_is_dropped() {
    let share =
        share_of("https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/a.mp4?rlkey=a%26b%3Dc");
    assert_eq!(share.rlkey, None);
    assert!(!share.page_url().contains("rlkey"));
}

#[test]
fn test_dropbox_folder_temporary_and_unknown_routes() {
    for folder in [
        "https://www.dropbox.com/scl/fo/zjfqse5txqfd7twa8iewj/AOfZzSYWUSKle2HD7XF7kzQ/A-BEAT%20C.mp4?rlkey=6tg3jkp4tv6a5vt58a6dag0mm&dl=0",
        "https://www.dropbox.com/sh/2mgpiuq7kv8nqdf/AABy-fW4dkydT4GmWi2mdOUDa?dl=0&preview=Drone+Shot.mp4",
    ] {
        assert_eq!(route(folder), Some(DropboxUrlType::Folder), "{folder}");
    }
    for temp in [
        CDN_FINAL,
        "https://ucf2ab7cc042605517163686520d.previews.dropboxusercontent.com/p/hls_master_playlist/X/p.m3u8",
    ] {
        assert_eq!(route(temp), Some(DropboxUrlType::TemporaryLink), "{temp}");
    }
    for none in [
        "https://www.dropbox.com/",
        "https://www.dropbox.com/home",
        "https://www.dropbox.com/login",
        "https://www.dropbox.com/scl/fi",
        "https://www.dropbox.com/scl/fi/abc!def/x.mp4",
        "https://www.dropbox.com/s/abc/x.mp4",
        "https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/a/b.mp4",
        "https://dropbox.com.example.com/s/nelirfsxnmcfbfh/x.mp4",
    ] {
        assert_eq!(route(none), None, "{none}");
    }
}

#[test]
fn test_dropbox_matches_and_descriptor() {
    let ex = extractor();
    assert_eq!(ex.descriptor().id.as_str(), "dropbox_publico");
    let score = |u: &str| ex.matches(&CanonicalUrl::parse(u).unwrap());
    assert_eq!(score(VIDEO_PAGE), MatchScore::Exact(100));
    assert_eq!(score(VIDEO_LEGACY), MatchScore::Exact(100));
    assert_eq!(
        score("https://www.dropbox.com/sh/2mgpiuq7kv8nqdf/AABy-fW4dkydT4GmWi2mdOUDa"),
        MatchScore::High(90)
    );
    assert_eq!(score(CDN_FINAL), MatchScore::High(90));
    assert_eq!(score("https://www.dropbox.com/home"), MatchScore::Low(20));
    for other in [
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://example.com/s/nelirfsxnmcfbfh/x.mp4",
        "https://dropbox.com.example.com/s/nelirfsxnmcfbfh/x.mp4",
        "https://notdropbox.com/s/nelirfsxnmcfbfh/x.mp4",
    ] {
        assert_eq!(score(other), MatchScore::None, "{other}");
    }
}

// ============================================================================
// Página do link
// ============================================================================

#[test]
fn test_dropbox_share_page_video_reads_name_and_link() {
    let page = extractor()
        .parse_share_page(&load_html("file_video_page"), VIDEO_PAGE)
        .unwrap();
    assert_eq!(page.name, "youtube-dl test video 'ä\"BaW_jenozKc.mp4");
    assert_eq!(page.share.id, "cttkzvl75vuqwn2o5ctx0");
    assert_eq!(page.share.download_url(), VIDEO_DOWNLOAD);
}

#[test]
fn test_dropbox_share_page_image_keeps_st() {
    let page = extractor()
        .parse_share_page(&load_html("file_image_page"), IMAGE_PAGE)
        .unwrap();
    assert_eq!(page.name, "settings_GoProLabs.JPG");
    assert_eq!(
        page.share.download_url(),
        "https://www.dropbox.com/scl/fi/fiv13iwlppctow3ocjppy/settings_GoProLabs.JPG?rlkey=76fbpjrr68iau1sbsm6czf334&st=4fuixxwq&dl=1"
    );
}

#[test]
fn test_dropbox_error_pages_are_not_found_code_6() {
    for (fixture, reason) in [
        ("deleted_page", "apagou"),
        ("expired_page", "venceu"),
        ("invalid_page", "inválido"),
        ("error_page", "não existe mais"),
    ] {
        let err = extractor()
            .parse_share_page(&load_html(fixture), VIDEO_PAGE)
            .unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, ErrorCategory::Extract, "{fixture}");
        assert!(
            savor.to_string().contains("não encontrado"),
            "{fixture}: {savor}"
        );
        assert!(savor.to_string().contains(reason), "{fixture}: {savor}");
    }
}

#[test]
fn test_dropbox_synthetic_traffic_and_unknown_pages() {
    // Sintético: título da página de suspensão por tráfego (a ajuda do Dropbox diz
    // "Link temporarily disabled"; não havia link suspenso para gravar).
    let html = "<html><head><title>Dropbox - Link temporarily disabled</title></head></html>";
    let err = extractor().parse_share_page(html, VIDEO_PAGE).unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::RateLimit);
    assert_eq!(
        err.to_savor_error().code.as_str(),
        "DROPBOX_LINK_TRAFFIC_LIMIT"
    );

    // Página sem arquivo e com título desconhecido (ex.: outro idioma): genérico, código 6.
    let html = "<html><head><title>Dropbox - Arquivo excluído</title></head></html>";
    let err = extractor().parse_share_page(html, VIDEO_PAGE).unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Extract);
    assert!(err.to_string().contains("não trouxe nenhum arquivo"));
}

#[test]
fn test_dropbox_page_pointing_to_folder_or_elsewhere_is_refused() {
    let folder = "<meta content=\"a.mp4\" property=\"og:title\" /><meta content=\"https://www.dropbox.com/scl/fo/zjfqse5txqfd7twa8iewj/AOfZzSYWUSKle2HD7XF7kzQ?dl=0\" property=\"og:url\" />";
    let err = extractor()
        .parse_share_page(folder, VIDEO_PAGE)
        .unwrap_err();
    assert!(matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("Pasta")));

    let elsewhere = "<meta content=\"a.mp4\" property=\"og:title\" /><meta content=\"https://evil.example/s/nelirfsxnmcfbfh/a.mp4\" property=\"og:url\" />";
    let err = extractor()
        .parse_share_page(elsewhere, VIDEO_PAGE)
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não é link de arquivo"))
    );
}

// ============================================================================
// Recurso
// ============================================================================

fn page_named(name: &str) -> SharePage {
    SharePage {
        name: name.to_string(),
        share: share_of(VIDEO_PAGE),
    }
}

#[test]
fn test_dropbox_resource_kinds_by_extension() {
    let probe = DownloadProbe {
        size: Some(1_601_434),
    };
    for (name, kind, ext, title) in [
        (
            "youtube-dl test video 'ä\"BaW_jenozKc.mp4",
            MediaKind::Video,
            "mp4",
            "youtube-dl test video 'ä\"BaW_jenozKc",
        ),
        ("DJI_0003.MOV", MediaKind::Video, "mov", "DJI_0003"),
        ("introduction.mp3", MediaKind::Audio, "mp3", "introduction"),
        ("aula.flac", MediaKind::Audio, "flac", "aula"),
        (
            "settings_GoProLabs.JPG",
            MediaKind::Image,
            "jpg",
            "settings_GoProLabs",
        ),
        ("Markers.png", MediaKind::Image, "png", "Markers"),
    ] {
        let res = extractor()
            .build_resource(&page_named(name), &probe)
            .unwrap();
        assert_eq!(res.kind, kind, "{name}");
        assert_eq!(res.title, title, "{name}");
        assert_eq!(res.formats.len(), 1);
        let f = &res.formats[0];
        assert_eq!(f.ext, ext, "{name}");
        assert_eq!(f.media_kind, kind);
        assert_eq!(f.protocol, Protocol::Direct);
        assert_eq!(f.url.as_ref().unwrap().as_str(), VIDEO_DOWNLOAD);
        assert_eq!(f.byte_count.map(u64::from), Some(1_601_434));
        assert!(f.http_headers.is_none());
        assert_eq!(res.canonical_url.as_str(), VIDEO_PAGE);
        assert_eq!(res.identity.content_id.as_str(), "cttkzvl75vuqwn2o5ctx0");
        assert_eq!(res.extra_metadata["file_name"], name);
    }
}

#[test]
fn test_dropbox_non_media_is_code_2_and_drm_only_formats_are_code_5() {
    for name in ["dataset.zip", "artigo.pdf", "sem-extensao", "estranho.x!y"] {
        let err = extractor()
            .build_resource(&page_named(name), &DownloadProbe::default())
            .unwrap_err();
        assert_eq!(
            err.to_savor_error().category,
            ErrorCategory::Unsupported,
            "{name}"
        );
        assert!(err.to_string().contains("ainda não suportado"), "{name}");
    }
    for name in ["musica.m4p", "livro.aax", "livro.AA"] {
        let err = extractor()
            .build_resource(&page_named(name), &DownloadProbe::default())
            .unwrap_err();
        assert!(matches!(err, ExtractError::DrmProtected(_)), "{name}");
        assert_eq!(err.to_savor_error().category, ErrorCategory::Drm, "{name}");
    }
}

// ============================================================================
// Conferência do download (dl=1, 1 byte)
// ============================================================================

fn probe(
    status: u16,
    final_url: &str,
    content_type: Option<&str>,
    content_range: Option<&str>,
    retry_after: Option<&str>,
) -> Result<DownloadProbe, ExtractError> {
    DropboxPublicoExtractor::read_probe(
        status,
        final_url,
        content_type,
        content_range,
        None,
        retry_after,
    )
}

#[test]
fn test_dropbox_probe_reads_size_from_cdn() {
    // Medido: 206, `application/binary`, `bytes 0-0/1601434`.
    let p = probe(
        206,
        CDN_FINAL,
        Some("application/binary"),
        Some("bytes 0-0/1601434"),
        None,
    )
    .unwrap();
    assert_eq!(p.size, Some(1_601_434));
    // Link direto antigo, sem subdomínio (medido: 206 `video/mp4`).
    let p = probe(
        206,
        "https://dl.dropboxusercontent.com/s/nelirfsxnmcfbfh/x.mp4",
        Some("video/mp4"),
        Some("bytes 0-0/1601434"),
        None,
    )
    .unwrap();
    assert_eq!(p.size, Some(1_601_434));
    // Servidor que ignorasse o Range: 200 com Content-Length.
    let p = DropboxPublicoExtractor::read_probe(
        200,
        CDN_FINAL,
        Some("video/mp4"),
        None,
        Some("48061"),
        None,
    )
    .unwrap();
    assert_eq!(p.size, Some(48_061));
}

#[test]
fn test_dropbox_probe_error_matrix() {
    let cases: Vec<(Result<DownloadProbe, ExtractError>, ErrorCategory, &str)> = vec![
        (
            probe(
                200,
                VIDEO_DOWNLOAD,
                Some("text/html; charset=utf-8"),
                None,
                None,
            ),
            ErrorCategory::Extract,
            "desativado o download",
        ),
        (
            probe(206, CDN_FINAL, Some("text/html"), None, None),
            ErrorCategory::Extract,
            "desativado o download",
        ),
        (
            probe(
                206,
                "https://cdn.example.com/file",
                Some("video/mp4"),
                None,
                None,
            ),
            ErrorCategory::Extract,
            "desativado o download",
        ),
        (
            probe(200, PASSWORD_FINAL, Some("text/html"), None, None),
            ErrorCategory::Auth,
            "senha",
        ),
        (
            probe(403, CDN_FINAL, None, None, None),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            probe(404, CDN_FINAL, None, None, None),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            probe(429, VIDEO_DOWNLOAD, None, None, Some("120")),
            ErrorCategory::RateLimit,
            "120 segundos",
        ),
        (
            probe(429, VIDEO_DOWNLOAD, None, None, Some("<b>x</b>")),
            ErrorCategory::RateLimit,
            "24 horas",
        ),
        (
            probe(509, VIDEO_DOWNLOAD, None, None, None),
            ErrorCategory::RateLimit,
            "excesso de tráfego",
        ),
        (
            probe(502, CDN_FINAL, None, None, None),
            ErrorCategory::Network,
            "HTTP 502",
        ),
        (
            probe(416, CDN_FINAL, None, None, None),
            ErrorCategory::Extract,
            "HTTP 416",
        ),
    ];
    for (result, category, needle) in cases {
        let err = result.unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, category, "{err:?}");
        assert!(savor.to_string().contains(needle), "{savor}");
        assert!(!savor.to_string().contains("<b>"));
    }
}

// ============================================================================
// Rede simulada
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

struct FakeDropbox {
    responses: Mutex<VecDeque<ExtractorHttpResponse>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeDropbox {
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
impl ExtractorHttpClient for FakeDropbox {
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

/// Resposta medida do `dl=1` com `Range: bytes=0-0`.
fn cdn_ok(total: u64) -> ExtractorHttpResponse {
    response(
        206,
        CDN_FINAL,
        b"\0",
        &[
            ("Content-Type", "application/binary"),
            ("Content-Range", &format!("bytes 0-0/{total}")),
        ],
    )
}

struct StaticCookies(Option<String>);

impl ExtractorCookieStore for StaticCookies {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        // Simula o escopo de um arquivo Netscape com `.dropbox.com` e `.dropboxusercontent.com`:
        // os dois casariam, e mesmo assim o extrator só manda cookie na página.
        let host = url.split("://").nth(1)?.split('/').next()?;
        if host.ends_with("dropbox.com") || host.ends_with("dropboxusercontent.com") {
            self.0.clone()
        } else {
            None
        }
    }
}

async fn resolve_with_cookies(
    url: &str,
    http: &FakeDropbox,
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

async fn resolve_with(url: &str, http: &FakeDropbox) -> Result<ResolvedResource, ExtractError> {
    resolve_with_cookies(url, http, &StaticCookies(None)).await
}

#[tokio::test]
async fn test_dropbox_resolve_video_reads_page_then_checks_one_byte() {
    let http = FakeDropbox::new(vec![
        response(200, VIDEO_PAGE, &page("file_video_page"), &[]),
        cdn_ok(1_601_434),
    ]);
    let res = resolve_with(
        "https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/youtube-dl-test-video-BaW_jenozKc.mp4?rlkey=zae0yts5dh5e6hh4jduo25w7v&dl=0&utm_source=x",
        &http,
    )
    .await
    .unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.title, "youtube-dl test video 'ä\"BaW_jenozKc");
    assert_eq!(
        res.formats[0].url.as_ref().unwrap().as_str(),
        VIDEO_DOWNLOAD
    );
    assert_eq!(res.formats[0].byte_count.map(u64::from), Some(1_601_434));
    let reqs = http.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].url, VIDEO_PAGE, "página sem rastreio");
    assert_eq!(reqs[0].headers["user-agent"], "Savor/1.0");
    assert!(reqs[0].headers["accept"].contains("text/html"));
    assert!(!reqs[0].headers.contains_key("range"));
    assert_eq!(reqs[1].url, VIDEO_DOWNLOAD);
    assert_eq!(reqs[1].headers["range"], "bytes=0-0", "só 1 byte");
    assert_eq!(reqs[1].headers["user-agent"], "Savor/1.0");
    for r in &reqs {
        assert!(!r.headers.contains_key("cookie"));
        assert!(!r.url.contains("api.dropbox"), "sem API");
    }
}

#[tokio::test]
async fn test_dropbox_resolve_legacy_link_follows_to_scl_and_keeps_rlkey() {
    // Medido: `/s/<id>/<nome>` responde 302 para o `/scl/fi/` com `rlkey`.
    let http = FakeDropbox::new(vec![
        response(200, VIDEO_PAGE, &page("file_video_page"), &[]),
        cdn_ok(1_601_434),
    ]);
    let res = resolve_with(VIDEO_LEGACY, &http).await.unwrap();
    let reqs = http.requests();
    assert_eq!(reqs[0].url, VIDEO_LEGACY);
    assert_eq!(reqs[1].url, VIDEO_DOWNLOAD);
    assert_eq!(res.identity.content_id.as_str(), "cttkzvl75vuqwn2o5ctx0");
    assert_eq!(res.extra_metadata["link_format"], "scl/fi");
}

#[tokio::test]
async fn test_dropbox_resolve_audio_and_image() {
    let http = FakeDropbox::new(vec![
        response(200, AUDIO_PAGE, &page("file_audio_page"), &[]),
        cdn_ok(1_012_612),
    ]);
    let res = resolve_with(AUDIO_PAGE, &http).await.unwrap();
    assert_eq!(res.kind, MediaKind::Audio);
    assert_eq!(res.formats[0].ext, "mp3");
    assert_eq!(res.formats[0].byte_count.map(u64::from), Some(1_012_612));

    let http = FakeDropbox::new(vec![
        response(200, IMAGE_PAGE, &page("file_image_page"), &[]),
        cdn_ok(48_061),
    ]);
    let res = resolve_with(IMAGE_PAGE, &http).await.unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    assert_eq!(res.formats[0].ext, "jpg");
    assert!(http.requests()[1].url.contains("st=4fuixxwq&dl=1"));
}

#[tokio::test]
async fn test_dropbox_page_http_error_matrix_without_retry() {
    let cases: Vec<(ExtractorHttpResponse, ErrorCategory, &str)> = vec![
        (
            response(200, VIDEO_PAGE, &page("deleted_page"), &[]),
            ErrorCategory::Extract,
            "apagou",
        ),
        (
            response(200, VIDEO_PAGE, &page("expired_page"), &[]),
            ErrorCategory::Extract,
            "venceu",
        ),
        (
            response(200, PASSWORD_FINAL, &page("password_page"), &[]),
            ErrorCategory::Auth,
            "senha",
        ),
        (
            response(200, VIDEO_PAGE, &page("login_page"), &[]),
            ErrorCategory::Auth,
            "pediu login",
        ),
        (
            response(200, "https://www.dropbox.com/login?cont=x", b"", &[]),
            ErrorCategory::Auth,
            "pediu login",
        ),
        (
            response(401, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Auth,
            "pediu login",
        ),
        (
            response(403, VIDEO_PAGE, b"", &[]),
            ErrorCategory::Auth,
            "pediu login",
        ),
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
            "24 horas",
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
    ];
    for (resp, category, needle) in cases {
        let status = resp.status_code;
        let http = FakeDropbox::new(vec![resp]);
        let err = resolve_with(VIDEO_PAGE, &http).await.unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, category, "HTTP {status}: {err:?}");
        assert!(savor.to_string().contains(needle), "HTTP {status}: {savor}");
        assert!(!savor.to_string().contains("<script>"));
        assert_eq!(http.requests().len(), 1, "sem repetição para HTTP {status}");
    }
}

#[tokio::test]
async fn test_dropbox_probe_errors_stop_after_two_requests() {
    for (probe_resp, category) in [
        (
            response(429, VIDEO_DOWNLOAD, b"", &[("Retry-After", "60")]),
            ErrorCategory::RateLimit,
        ),
        (
            response(
                200,
                VIDEO_DOWNLOAD,
                b"<html></html>",
                &[("Content-Type", "text/html; charset=utf-8")],
            ),
            ErrorCategory::Extract,
        ),
    ] {
        let http = FakeDropbox::new(vec![
            response(200, VIDEO_PAGE, &page("file_video_page"), &[]),
            probe_resp,
        ]);
        let err = resolve_with(VIDEO_PAGE, &http).await.unwrap_err();
        assert_eq!(err.to_savor_error().category, category);
        assert_eq!(http.requests().len(), 2, "sem laço");
    }
}

#[tokio::test]
async fn test_dropbox_refused_routes_do_not_touch_network() {
    for url in [
        "https://www.dropbox.com/scl/fo/zjfqse5txqfd7twa8iewj/AOfZzSYWUSKle2HD7XF7kzQ?rlkey=6tg3jkp4tv6a5vt58a6dag0mm&dl=0",
        "https://www.dropbox.com/sh/2mgpiuq7kv8nqdf/AABy-fW4dkydT4GmWi2mdOUDa?dl=0",
        CDN_FINAL,
        "https://www.dropbox.com/home",
    ] {
        let http = FakeDropbox::new(Vec::new());
        let err = resolve_with(url, &http).await.unwrap_err();
        assert!(
            matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("ainda não suportad")),
            "{url}: {err:?}"
        );
        assert_eq!(err.to_savor_error().category, ErrorCategory::Unsupported);
        assert!(http.requests().is_empty(), "{url}");
    }
}

#[tokio::test]
async fn test_dropbox_non_media_and_drm_stop_before_download_check() {
    for (name, category) in [
        ("dados.zip", ErrorCategory::Unsupported),
        ("musica.m4p", ErrorCategory::Drm),
    ] {
        let html = format!(
            "<meta content=\"{name}\" property=\"og:title\" /><meta content=\"https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/{name}?dl=0&amp;rlkey=zae0yts5dh5e6hh4jduo25w7v\" property=\"og:url\" />"
        );
        let http = FakeDropbox::new(vec![response(200, VIDEO_PAGE, html.as_bytes(), &[])]);
        let err = resolve_with(VIDEO_PAGE, &http).await.unwrap_err();
        assert_eq!(err.to_savor_error().category, category, "{name}");
        assert_eq!(http.requests().len(), 1, "{name}: sem pedir o arquivo");
    }
}

#[tokio::test]
async fn test_dropbox_redirect_to_folder_is_refused() {
    // O formato antigo `/sh/` vira `/scl/fo/` (medido); se um link levar a uma pasta, código 2.
    let http = FakeDropbox::new(vec![response(
        200,
        "https://www.dropbox.com/scl/fo/ekhsvhqu2gb4q2zqx8e15/AB064iyJJcW2xnO5dKE5q6g?rlkey=jw3wvtrff2cc6htr2skdgk7uh&dl=0",
        b"<html></html>",
        &[],
    )]);
    let err = resolve_with(VIDEO_LEGACY, &http).await.unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Unsupported);
    assert_eq!(http.requests().len(), 1);
}

// ============================================================================
// Cookies
// ============================================================================

const SESSION: &str = "t=SEGREDO_T_S0465_NAO_VAZAR; jar=SEGREDO_JAR_S0465";

fn assert_no_secret(res: &ResolvedResource) {
    let json = serde_json::to_string(res).unwrap();
    assert!(!json.contains("SEGREDO"), "cookie vazou no recurso");
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
}

#[tokio::test]
async fn test_dropbox_cookie_only_on_page_never_on_download() {
    let http = FakeDropbox::new(vec![
        response(200, VIDEO_PAGE, &page("file_video_page"), &[]),
        cdn_ok(1_601_434),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let res = resolve_with_cookies(VIDEO_PAGE, &http, &cookies)
        .await
        .unwrap();
    let reqs = http.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].headers["cookie"], SESSION, "página com cookie");
    assert!(
        !reqs[1].headers.contains_key("cookie"),
        "dl=1 (e o CDN) sem cookie"
    );
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
    assert_no_secret(&res);
}

#[tokio::test]
async fn test_dropbox_refused_cookies_retry_once_without_cookies_and_warn() {
    for refusal in [
        response(403, VIDEO_PAGE, b"", &[]),
        response(401, VIDEO_PAGE, b"", &[]),
        response(200, VIDEO_PAGE, &page("login_page"), &[]),
        response(200, "https://www.dropbox.com/login", b"<html></html>", &[]),
    ] {
        let status = refusal.status_code;
        let http = FakeDropbox::new(vec![
            refusal,
            response(200, VIDEO_PAGE, &page("file_video_page"), &[]),
            cdn_ok(1_601_434),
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
        assert_eq!(reqs.len(), 3, "HTTP {status}: UMA nova tentativa + 1 byte");
        assert!(reqs[0].headers.contains_key("cookie"));
        assert!(
            !reqs[1].headers.contains_key("cookie"),
            "2ª tentativa sem cookies"
        );
        assert!(!reqs[2].headers.contains_key("cookie"));
        assert_no_secret(&res);
    }
}

#[tokio::test]
async fn test_dropbox_refused_cookies_and_refused_anonymous_is_code_4_without_secret() {
    let http = FakeDropbox::new(vec![
        response(403, VIDEO_PAGE, b"", &[]),
        response(200, VIDEO_PAGE, &page("login_page"), &[]),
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
async fn test_dropbox_refused_cookies_then_other_error_keeps_that_error() {
    let http = FakeDropbox::new(vec![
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
async fn test_dropbox_password_with_cookies_is_not_retried() {
    let http = FakeDropbox::new(vec![response(
        200,
        PASSWORD_FINAL,
        &page("password_page"),
        &[],
    )]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(VIDEO_PAGE, &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Auth);
    assert!(err.to_string().contains("senha"));
    assert_eq!(http.requests().len(), 1);
}
