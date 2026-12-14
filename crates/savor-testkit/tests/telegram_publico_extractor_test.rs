#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator de posts públicos do Telegram (S0363).
//!
//! As fixtures `fixtures/extractors/telegram_publico/*.html` foram gravadas do site real em
//! 02/12/2026 (página embed `t.me/<canal>/<id>?embed=1`, sem cookie, `User-Agent: Savor/1.0`, a
//! partir do Brasil) e enxutas: ficou só o `<body>`, sem `<script>` (que traz o `api_hash` do
//! widget), sem `<svg>`, sem `data-view`/`data-peer`/`data-peer-hash`; o `token=` de cada endereço
//! do CDN virou `TOKEN_TEMPORARIO` e os nomes longos de arquivo viraram `ARQUIVO_<n>`. Na mensagem
//! de grupo, o nome, o usuário e o texto do membro foram trocados por exemplos. Casos sintéticos
//! (DRM, motivo "private", item grande dentro de álbum, CDN estranho) estão marcados.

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
use savor_extractors::telegram_publico::{TelegramUrlType, COOKIES_EXPIRED_WARNING_KEY};
use savor_extractors::TelegramPublicoExtractor;

const VIDEO_POST: &str = "https://t.me/europa_press/613";
const VIDEO_EMBED: &str = "https://t.me/europa_press/613?embed=1";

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
        .join("telegram_publico")
}

/// Lê a fixture com fim de linha normalizado (o Git do Windows pode entregar CRLF).
fn load_html(name: &str) -> String {
    fs::read_to_string(fixture_dir().join(format!("{name}.html")))
        .expect("ler fixture")
        .replace("\r\n", "\n")
}

fn extractor() -> TelegramPublicoExtractor {
    TelegramPublicoExtractor::new()
}

fn route(url: &str) -> Option<TelegramUrlType> {
    TelegramPublicoExtractor::parse_url_type(&CanonicalUrl::parse(url).unwrap())
}

fn parse(
    name: &str,
    channel: &str,
    id: &str,
    single: bool,
) -> Result<ResolvedResource, ExtractError> {
    extractor().parse_embed_page(&load_html(name), channel, id, single)
}

fn category(err: &ExtractError) -> ErrorCategory {
    err.to_savor_error().category
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_telegram_post_routes() {
    let cases = [
        (
            "https://t.me/europa_press/613",
            "europa_press",
            "613",
            false,
        ),
        ("http://t.me/europa_press/613", "europa_press", "613", false),
        ("https://www.t.me/durov/562", "durov", "562", false),
        ("https://telegram.me/durov/562", "durov", "562", false),
        ("https://www.telegram.me/durov/562/", "durov", "562", false),
        ("https://t.me/s/durov/562", "durov", "562", false),
        ("https://t.me/durov/286?single", "durov", "286", true),
        (
            "https://t.me/durov/286?single=1&embed=1",
            "durov",
            "286",
            true,
        ),
        ("https://t.me/durov/562?comment=10", "durov", "562", false),
    ];
    for (url, channel, id, single) in cases {
        assert_eq!(
            route(url),
            Some(TelegramUrlType::Post {
                channel: channel.to_string(),
                id: id.to_string(),
                single,
            }),
            "{url}"
        );
    }
}

#[test]
fn test_telegram_refused_routes_are_code_2_or_4() {
    let code_2 = [
        ("https://t.me/durov", "Canal inteiro"),
        ("https://t.me/s/durov", "Canal inteiro"),
        ("https://durov.t.me/", "canal, usuário ou bot"),
        ("https://t.me/+AbCdEfGh123", "convite"),
        ("https://t.me/joinchat/AbCdEfGh123", "convite"),
        ("https://t.me/rustlang_ru/12/345", "tópico"),
        ("https://t.me/addstickers/Animals", "Rota"),
        ("https://t.me/share/url?url=x", "Rota"),
        ("https://t.me/proxy?server=x", "Rota"),
        ("https://t.me/iv?url=x", "Rota"),
        ("https://t.me/", "Rota"),
        ("https://t.me/durov/abc", "Rota"),
        ("https://t.me/durov/0", "Rota"),
        ("https://t.me/a/1", "Rota"),
    ];
    for (url, text) in code_2 {
        let r = route(url);
        assert!(
            matches!(r, Some(TelegramUrlType::Unsupported(_))),
            "{url}: esperava rota recusada, veio {r:?}"
        );
        if let Some(TelegramUrlType::Unsupported(msg)) = r {
            assert!(msg.contains(text), "{url}: {msg}");
            assert!(msg.contains("ainda não suportad"), "{url}: {msg}");
        }
    }
    for url in [
        "https://t.me/c/1006503122/562",
        "https://t.me/c/1006503122/12/562",
    ] {
        assert!(
            matches!(route(url), Some(TelegramUrlType::Private(ref m)) if m.contains("privado")),
            "{url}"
        );
    }
}

#[test]
fn test_telegram_matches_and_descriptor() {
    let ext = extractor();
    let score = |u: &str| ext.matches(&CanonicalUrl::parse(u).unwrap());
    assert_eq!(score(VIDEO_POST), MatchScore::Exact(100));
    assert_eq!(score("https://t.me/s/durov/562"), MatchScore::Exact(100));
    assert_eq!(score("https://t.me/durov"), MatchScore::High(90));
    assert_eq!(score("https://t.me/c/1/2"), MatchScore::High(90));
    for negative in [
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://telegram.org/blog",
        "https://core.telegram.org/widgets",
        "https://cdn4.telesco.pe/file/bf596459d6.mp4",
        "https://example.com/durov/562",
    ] {
        assert_eq!(score(negative), MatchScore::None, "{negative}");
    }
    assert_eq!(ext.descriptor().id.as_str(), "telegram_publico");
    assert_eq!(
        TelegramPublicoExtractor::embed_url("durov", "286", true),
        "https://t.me/durov/286?embed=1&single=1"
    );
    assert_eq!(
        TelegramPublicoExtractor::embed_url("europa_press", "613", false),
        VIDEO_EMBED
    );
}

// ============================================================================
// Página embed (fixtures reais)
// ============================================================================

#[test]
fn test_telegram_single_video_reads_cdn_file_and_size() {
    let res = parse("video_single", "europa_press", "613", false).unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), "europa_press_613");
    assert_eq!(res.canonical_url.as_str(), VIDEO_POST);
    assert!(res
        .title
        .starts_with("Así de rápido fluye la lava en La Palma"));
    assert!(res.title.chars().count() <= 100);
    assert_eq!(res.creator.as_ref().unwrap().name, "Europa Press");
    assert_eq!(res.formats.len(), 1);
    let f = &res.formats[0];
    assert_eq!(f.protocol, Protocol::Direct);
    assert_eq!(f.ext, "mp4");
    let url = f.url.as_ref().unwrap().as_str();
    assert!(
        url.starts_with("https://cdn4.telesco.pe/file/bf596459d6.mp4?token="),
        "{url}"
    );
    let r = f.resolution.unwrap();
    assert_eq!((r.width, r.height), (848, 480), "igual ao ffprobe");
    assert!(f.http_headers.is_none());
    assert_eq!(res.thumbnails.len(), 1);
    assert_eq!(res.extra_metadata["duration_seconds"], 61);
    assert_eq!(
        res.extra_metadata["published_at"],
        "2021-10-30T22:00:03+00:00"
    );
    assert!(res.extra_metadata["description"]
        .as_str()
        .unwrap()
        .contains("\"importante\""));
}

#[test]
fn test_telegram_single_photo_even_with_open_telegram_notice() {
    // durov/562: foto + aviso "Please open Telegram" (o aviso vale para outra parte do post).
    let res = parse("photo_single", "durov", "562", false).unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    assert_eq!(res.identity.content_id.as_str(), "durov_562");
    let f = &res.formats[0];
    assert_eq!(f.ext, "jpg");
    let r = f.resolution.unwrap();
    assert_eq!((r.width, r.height), (600, 800), "igual ao arquivo do CDN");
    assert!(f
        .url
        .as_ref()
        .unwrap()
        .as_str()
        .contains(".telesco.pe/file/"));
    assert_eq!(res.creator.as_ref().unwrap().name, "Pavel Durov");
    assert!(res.title.starts_with("Noticed in the banya today"));
}

#[test]
fn test_telegram_photo_album_is_gallery_in_post_order() {
    let res = parse("album_photos", "durov", "284", false).unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert_eq!(res.identity.content_id.as_str(), "durov_284");
    assert_eq!(res.children.len(), 10);
    for (idx, child) in res.children.iter().enumerate() {
        let post = 284 + idx;
        assert_eq!(child.kind, MediaKind::Image);
        assert_eq!(child.identity.content_id.as_str(), format!("durov_{post}"));
        assert_eq!(
            child.canonical_url.as_str(),
            format!("https://t.me/durov/{post}?single")
        );
        assert_eq!(child.formats.len(), 1);
        assert!(
            child.formats[0].resolution.is_none(),
            "álbum não diz o tamanho"
        );
        assert!(child.title.ends_with(&format!("[Item {}]", idx + 1)));
    }
    assert!(res.title.contains("Kyrgyzstan"));
}

#[test]
fn test_telegram_video_album_keeps_order_and_durations() {
    let res = parse("album_videos", "durov", "373", false).unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert_eq!(res.children.len(), 9);
    let durations: Vec<u64> = res
        .children
        .iter()
        .map(|c| c.extra_metadata["duration_seconds"].as_u64().unwrap())
        .collect();
    assert_eq!(durations, [7, 9, 8, 9, 4, 14, 7, 14, 9]);
    let ids: Vec<&str> = res
        .children
        .iter()
        .map(|c| c.identity.content_id.as_str())
        .collect();
    assert_eq!(ids.first(), Some(&"durov_373"));
    assert_eq!(ids.last(), Some(&"durov_381"));
    assert!(res
        .children
        .iter()
        .all(|c| c.kind == MediaKind::Video && c.formats[0].ext == "mp4"));
}

#[test]
fn test_telegram_single_item_page_and_single_filter() {
    let res = parse("album_single_item", "durov", "286", true).unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    assert_eq!(res.identity.content_id.as_str(), "durov_286");
    assert_eq!(res.canonical_url.as_str(), "https://t.me/durov/286?single");
    let r = res.formats[0].resolution.unwrap();
    assert_eq!((r.width, r.height), (600, 800));
    // Se o Telegram devolver o álbum inteiro com `single`, fica só o item pedido.
    let only = parse("album_photos", "durov", "288", true).unwrap();
    assert_eq!(only.kind, MediaKind::Image);
    assert_eq!(only.identity.content_id.as_str(), "durov_288");
}

#[test]
fn test_telegram_web_limits_are_code_6_with_clear_message() {
    let big = parse("video_too_big", "durov", "239", false).unwrap_err();
    assert_eq!(category(&big), ErrorCategory::Extract);
    let msg = big.to_string();
    assert!(msg.contains("Media is too big"), "{msg}");
    assert!(msg.contains("não usa conta"), "{msg}");

    let text = parse("text_only", "durov", "559", false).unwrap_err();
    assert_eq!(category(&text), ErrorCategory::Extract);
    assert!(text.to_string().contains("Please open Telegram"));
}

#[test]
fn test_telegram_not_found_pages_are_code_6() {
    for (name, channel, id, text) in [
        ("post_not_found", "durov", "99999", "Post not found"),
        (
            "channel_not_found",
            "naoexiste_canal_zz9",
            "5",
            "@naoexiste_canal_zz9 not found",
        ),
    ] {
        let err = parse(name, channel, id, false).unwrap_err();
        assert_eq!(category(&err), ErrorCategory::Extract, "{name}");
        let msg = err.to_string();
        assert!(msg.contains("não encontrado"), "{msg}");
        assert!(msg.contains(text), "{msg}");
    }
}

#[test]
fn test_telegram_group_message_and_sticker_are_code_2() {
    let group = parse("group_message", "ru_python", "2000000", false).unwrap_err();
    assert_eq!(category(&group), ErrorCategory::Unsupported);
    assert!(group.to_string().contains("grupo"));
    assert!(!group.to_string().contains("membro_exemplo"));

    let sticker = parse("sticker_only", "durov", "131", false).unwrap_err();
    assert_eq!(category(&sticker), ErrorCategory::Unsupported);
    assert!(sticker.to_string().contains("figurinha"));
}

#[test]
fn test_telegram_synthetic_private_and_unknown_widget_errors() {
    let page = |text: &str| load_html("post_not_found").replace("Post not found", text);
    let private = extractor()
        .parse_embed_page(&page("This channel is private"), "durov", "1", false)
        .unwrap_err();
    assert_eq!(category(&private), ErrorCategory::Auth);
    let restricted = extractor()
        .parse_embed_page(
            &page("This channel can't be displayed"),
            "durov",
            "1",
            false,
        )
        .unwrap_err();
    assert_eq!(category(&restricted), ErrorCategory::Auth);
    let other = extractor()
        .parse_embed_page(&page("Something else"), "durov", "1", false)
        .unwrap_err();
    assert_eq!(category(&other), ErrorCategory::Extract);
    let changed = extractor()
        .parse_embed_page("<html><body>nada</body></html>", "durov", "1", false)
        .unwrap_err();
    assert!(changed.to_string().contains("mudado"));
}

#[test]
fn test_telegram_synthetic_drm_marker_is_code_5() {
    let html =
        load_html("video_single").replace("<video src=", "<video data-drm=\"widevine\" src=");
    let err = extractor()
        .parse_embed_page(&html, "europa_press", "613", false)
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)));
    assert_eq!(category(&err), ErrorCategory::Drm);
}

#[test]
fn test_telegram_synthetic_album_with_one_too_big_video_keeps_the_rest() {
    // Tira o `<video>` do primeiro item, como a página faz com vídeo grande.
    let html = load_html("album_videos");
    let start = html.find("<video src=").unwrap();
    let end = start + html[start..].find("</video>").unwrap() + "</video>".len();
    let html = format!(
        "{}{}",
        &html[..start],
        html[end..].replacen(
            "This media is not supported in your browser",
            "Media is too big",
            1
        )
    );
    let res = extractor()
        .parse_embed_page(&html, "durov", "373", false)
        .unwrap();
    assert_eq!(res.children.len(), 8);
    assert_eq!(res.children[0].identity.content_id.as_str(), "durov_374");
    assert_eq!(res.extra_metadata["skipped_items"][0]["post"], "373");
    assert_eq!(
        res.extra_metadata["skipped_items"][0]["reason"],
        "Media is too big"
    );
    assert!(res.extra_metadata["skipped_items_warning"].is_string());
}

#[test]
fn test_telegram_synthetic_media_outside_cdn_is_not_downloaded() {
    let html = load_html("video_single").replace(
        "https://cdn4.telesco.pe/file/bf596459d6.mp4",
        "https://example.com/file/bf596459d6.mp4",
    );
    let err = extractor()
        .parse_embed_page(&html, "europa_press", "613", false)
        .unwrap_err();
    assert!(err.to_string().contains("fora do CDN"), "{err}");
}

// ============================================================================
// Rede simulada
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

struct FakeTelegram {
    responses: Mutex<VecDeque<ExtractorHttpResponse>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeTelegram {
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
impl ExtractorHttpClient for FakeTelegram {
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
        // Simula um arquivo Netscape com `.t.me` e `.telesco.pe`: os dois casariam, e mesmo
        // assim o extrator só manda cookie na página.
        let host = url.split("://").nth(1)?.split('/').next()?;
        if host == "t.me" || host.ends_with("telesco.pe") {
            self.0.clone()
        } else {
            None
        }
    }
}

async fn resolve_with_cookies(
    url: &str,
    http: &FakeTelegram,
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

async fn resolve_with(url: &str, http: &FakeTelegram) -> Result<ResolvedResource, ExtractError> {
    resolve_with_cookies(url, http, &StaticCookies(None)).await
}

#[tokio::test]
async fn test_telegram_resolve_asks_only_the_embed_page() {
    let http = FakeTelegram::new(vec![response(200, VIDEO_EMBED, &page("video_single"), &[])]);
    let res = resolve_with(VIDEO_POST, &http).await.unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1, "um pedido só");
    assert_eq!(reqs[0].url, VIDEO_EMBED);
    assert_eq!(reqs[0].headers["user-agent"], "Savor/1.0");
    assert!(!reqs[0].headers.contains_key("cookie"));
}

#[tokio::test]
async fn test_telegram_other_hosts_and_single_use_the_t_me_embed() {
    for (url, embed, fixture) in [
        (
            "https://telegram.me/europa_press/613",
            VIDEO_EMBED,
            "video_single",
        ),
        (
            "https://t.me/s/europa_press/613",
            VIDEO_EMBED,
            "video_single",
        ),
        (
            "https://t.me/durov/286?single",
            "https://t.me/durov/286?embed=1&single=1",
            "album_single_item",
        ),
    ] {
        let http = FakeTelegram::new(vec![response(200, embed, &page(fixture), &[])]);
        resolve_with(url, &http).await.unwrap();
        assert_eq!(http.requests()[0].url, embed, "{url}");
    }
}

#[tokio::test]
async fn test_telegram_refused_routes_do_not_touch_network() {
    for (url, cat) in [
        ("https://t.me/durov", ErrorCategory::Unsupported),
        ("https://t.me/+AbCdEfGh123", ErrorCategory::Unsupported),
        (
            "https://t.me/joinchat/AbCdEfGh123",
            ErrorCategory::Unsupported,
        ),
        ("https://t.me/c/1006503122/562", ErrorCategory::Auth),
    ] {
        let http = FakeTelegram::new(Vec::new());
        let err = resolve_with(url, &http).await.unwrap_err();
        assert_eq!(category(&err), cat, "{url}");
        assert!(http.requests().is_empty(), "{url}: sem rede");
    }
}

#[tokio::test]
async fn test_telegram_page_http_error_matrix_without_retry() {
    let cases: Vec<(ExtractorHttpResponse, ErrorCategory, &str)> = vec![
        (
            response(404, VIDEO_EMBED, b"", &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            response(410, VIDEO_EMBED, b"", &[]),
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            response(429, VIDEO_EMBED, b"", &[("Retry-After", "30")]),
            ErrorCategory::RateLimit,
            "30 segundos",
        ),
        (
            response(429, VIDEO_EMBED, b"", &[("Retry-After", "<script>")]),
            ErrorCategory::RateLimit,
            "HTTP 429",
        ),
        (
            response(500, VIDEO_EMBED, b"", &[]),
            ErrorCategory::Network,
            "HTTP 500",
        ),
        (
            response(503, VIDEO_EMBED, b"", &[]),
            ErrorCategory::Network,
            "HTTP 503",
        ),
        (
            response(418, VIDEO_EMBED, b"", &[]),
            ErrorCategory::Extract,
            "HTTP 418",
        ),
        (
            response(403, VIDEO_EMBED, b"", &[]),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            response(401, VIDEO_EMBED, b"", &[]),
            ErrorCategory::Auth,
            "sem login",
        ),
        (
            response(200, "https://example.com/x?token=SEGREDO", b"", &[]),
            ErrorCategory::Extract,
            "outro endereço",
        ),
    ];
    for (resp, cat, text) in cases {
        let status = resp.status_code;
        let http = FakeTelegram::new(vec![resp]);
        let err = resolve_with(VIDEO_POST, &http).await.unwrap_err();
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

const SESSION: &str = "stel_ssid=SEGREDO_S0363_NAO_VAZAR; stel_token=SEGREDO_TOKEN_S0363";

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
async fn test_telegram_cookie_only_on_page_never_on_media() {
    for (url, fixture) in [
        (VIDEO_POST, "video_single"),
        ("https://t.me/durov/284", "album_photos"),
    ] {
        let http = FakeTelegram::new(vec![response(200, url, &page(fixture), &[])]);
        let cookies = StaticCookies(Some(SESSION.to_string()));
        let res = resolve_with_cookies(url, &http, &cookies).await.unwrap();
        let reqs = http.requests();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].headers["cookie"], SESSION, "página com cookie");
        // O `t.me` ignora cookies em silêncio (medido): sem aviso falso.
        assert!(res
            .extra_metadata
            .get(COOKIES_EXPIRED_WARNING_KEY)
            .is_none());
        assert_no_secret(&res);
    }
}

#[tokio::test]
async fn test_telegram_refused_cookies_retry_once_without_cookies_and_warn() {
    for status in [401, 403] {
        let http = FakeTelegram::new(vec![
            response(status, VIDEO_EMBED, b"", &[]),
            response(200, VIDEO_EMBED, &page("video_single"), &[]),
        ]);
        let cookies = StaticCookies(Some(SESSION.to_string()));
        let res = resolve_with_cookies(VIDEO_POST, &http, &cookies)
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
async fn test_telegram_refused_cookies_and_refused_anonymous_is_code_4_without_secret() {
    let http = FakeTelegram::new(vec![
        response(403, VIDEO_EMBED, b"", &[]),
        response(403, VIDEO_EMBED, b"", &[]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(VIDEO_POST, &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Auth);
    assert!(err.to_string().contains("recusou os cookies"));
    assert!(!format!("{err:?}").contains("SEGREDO"));
    assert_eq!(http.requests().len(), 2, "no máximo 2 pedidos, sem laço");
}

#[tokio::test]
async fn test_telegram_refused_cookies_then_other_error_keeps_that_error() {
    let http = FakeTelegram::new(vec![
        response(403, VIDEO_EMBED, b"", &[]),
        response(429, VIDEO_EMBED, b"", &[("Retry-After", "5")]),
    ]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies(VIDEO_POST, &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::RateLimit);
    assert_eq!(http.requests().len(), 2);
}

#[tokio::test]
async fn test_telegram_not_found_with_cookies_is_not_retried() {
    let http = FakeTelegram::new(vec![response(
        200,
        "https://t.me/durov/99999?embed=1",
        &page("post_not_found"),
        &[],
    )]);
    let cookies = StaticCookies(Some(SESSION.to_string()));
    let err = resolve_with_cookies("https://t.me/durov/99999", &http, &cookies)
        .await
        .unwrap_err();
    assert_eq!(category(&err), ErrorCategory::Extract);
    assert_eq!(http.requests().len(), 1);
}
