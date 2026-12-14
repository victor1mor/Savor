#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator do Reddit (S0176).
//!
//! As fixtures `fixtures/extractors/reddit/*.json` e `*.mpd` foram gravadas do site real em
//! 29/11/2026 e enxugadas (só os campos que o parser usa; sem `modhash`, sem cookie).
//! Casos sintéticos (DRM, quarentena) são montados no próprio teste e marcados como sintéticos.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::media::MediaKind;
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse, MatchScore,
};
use savor_extractors::reddit::{RedditUrlType, COOKIES_EXPIRED_WARNING_KEY};
use savor_extractors::RedditExtractor;

fn fixture_dir() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("fixtures").exists() {
        if !current.pop() {
            break;
        }
    }
    current.join("fixtures").join("extractors").join("reddit")
}

fn load_json(name: &str) -> serde_json::Value {
    let path = fixture_dir().join(format!("{name}.json"));
    serde_json::from_str(&fs::read_to_string(&path).expect("ler fixture")).expect("JSON da fixture")
}

fn load_text(file: &str) -> String {
    fs::read_to_string(fixture_dir().join(file)).expect("ler fixture")
}

/// Mapa URL do manifesto → conteúdo, usando os `.mpd` gravados com a fixture `name`.
fn manifests_for(name: &str, json: &serde_json::Value) -> BTreeMap<String, String> {
    RedditExtractor::manifest_urls(json)
        .into_iter()
        .map(|url| {
            let file = match url
                .split("/asset/")
                .nth(1)
                .and_then(|r| r.split('/').next())
            {
                Some(media_id) => format!("{name}_{media_id}.mpd"),
                None => format!("{name}.mpd"),
            };
            (url, load_text(&file))
        })
        .collect()
}

fn parse_fixture(name: &str) -> Result<ResolvedResource, ExtractError> {
    let json = load_json(name);
    let manifests = manifests_for(name, &json);
    RedditExtractor::new().parse_post_listing(&json, &manifests)
}

fn best_video(resource: &ResolvedResource) -> (u32, u32, String) {
    let fmt = resource
        .formats
        .iter()
        .filter(|f| f.media_kind == MediaKind::Video)
        .max_by_key(|f| (f.resolution.map_or(0, |r| r.height), f.quality_score))
        .expect("formato de vídeo");
    let r = fmt.resolution.expect("resolução");
    (
        r.width,
        r.height,
        fmt.url.as_ref().unwrap().as_str().to_string(),
    )
}

fn has_audio_track(resource: &ResolvedResource) -> bool {
    resource
        .formats
        .iter()
        .any(|f| f.media_kind == MediaKind::Audio)
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_reddit_url_routes() {
    let post = |id: &str| Some(RedditUrlType::Post(id.to_string()));
    let cases: Vec<(&str, Option<RedditUrlType>)> = vec![
        (
            "https://www.reddit.com/r/Unexpected/comments/1cl9h0u/the_insurance/",
            post("1cl9h0u"),
        ),
        (
            "https://old.reddit.com/r/aww/comments/90bu6w/heat/",
            post("90bu6w"),
        ),
        ("https://reddit.com/comments/124pp33", post("124pp33")),
        ("https://www.reddit.com/gallery/1wmc84j", post("1wmc84j")),
        (
            "https://www.reddit.com/user/someone/comments/nip71r/x/",
            post("nip71r"),
        ),
        ("https://redd.it/6rrwyj", post("6rrwyj")),
        (
            "https://m.reddit.com/r/videos/comments/6rrwyj",
            post("6rrwyj"),
        ),
        (
            "https://www.reddit.com/r/pics/s/AbCdEf123",
            Some(RedditUrlType::ShareLink),
        ),
        (
            "https://www.reddit.com/r/rust/",
            Some(RedditUrlType::Subreddit("rust".to_string())),
        ),
        (
            "https://www.reddit.com/r/rust/top/",
            Some(RedditUrlType::Subreddit("rust".to_string())),
        ),
        (
            "https://www.reddit.com/user/spez/",
            Some(RedditUrlType::UserProfile("spez".to_string())),
        ),
        (
            "https://v.redd.it/zv89llsvexdz",
            Some(RedditUrlType::DirectVideo("zv89llsvexdz".to_string())),
        ),
        ("https://www.reddit.com/", None),
        ("https://www.reddit.com/settings/", None),
        ("https://example.com/r/rust/comments/abc/", None),
    ];
    for (raw, expected) in cases {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(
            RedditExtractor::parse_url_type(&url),
            expected,
            "rota de {raw}"
        );
    }
}

#[test]
fn test_reddit_matches_and_descriptor() {
    let ext = RedditExtractor::try_new().unwrap();
    assert_eq!(ext.descriptor().id.as_str(), "reddit");
    let post = CanonicalUrl::parse("https://www.reddit.com/r/aww/comments/90bu6w/").unwrap();
    assert_eq!(ext.matches(&post), MatchScore::Exact(100));
    let feed = CanonicalUrl::parse("https://www.reddit.com/r/aww/").unwrap();
    assert!(ext.matches(&feed).is_match());
    let other = CanonicalUrl::parse("https://www.youtube.com/watch?v=abc").unwrap();
    assert!(!ext.matches(&other).is_match());
}

// ============================================================================
// Parser com fixtures reais
// ============================================================================

#[test]
fn test_reddit_hosted_video_prefers_fallback_above_manifest_and_has_audio() {
    let res = parse_fixture("video_hosted_audio").unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), "1cl9h0u");
    // O manifesto vai só até 480x694; o fallback (720x1042) é o maior e tem de estar na lista.
    let (w, h, url) = best_video(&res);
    assert_eq!((w, h), (720, 1042));
    assert!(url.starts_with("https://v.redd.it/a2mdj5d57qyc1/DASH_720.mp4"));
    assert!(has_audio_track(&res), "áudio DASH separado");
    assert!(res
        .formats
        .iter()
        .any(|f| f.resolution.is_some_and(|r| r.height == 694)));
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
    assert_eq!(
        res.canonical_url.as_str(),
        "https://www.reddit.com/r/Unexpected/comments/1cl9h0u/the_insurance_claim_will_be_interesting/"
    );
    assert_eq!(res.extra_metadata["subreddit"], "Unexpected");
    assert_eq!(res.extra_metadata["duration"], 53.0);
}

#[test]
fn test_reddit_gif_video_has_no_audio_and_reaches_1080() {
    let res = parse_fixture("video_gif_1080").unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    let (w, h, _) = best_video(&res);
    assert_eq!((w, h), (608, 1080));
    assert!(!has_audio_track(&res), "is_gif: sem faixa de áudio");
}

#[test]
fn test_reddit_crosspost_uses_parent_media_and_own_title() {
    let res = parse_fixture("crosspost_video").unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), "zjjw82");
    assert_eq!(res.title, "Cringe");
    let (w, h, url) = best_video(&res);
    assert_eq!((w, h), (360, 360));
    assert!(url.starts_with("https://v.redd.it/a1oneun6pa5a1/"));
    assert!(has_audio_track(&res));
}

#[test]
fn test_reddit_selfpost_embedded_media_becomes_gallery() {
    let res = parse_fixture("selfpost_embedded_videos").unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    let kinds: Vec<MediaKind> = res.children.iter().map(|c| c.kind.clone()).collect();
    assert_eq!(
        kinds,
        vec![MediaKind::Video, MediaKind::Image, MediaKind::Video],
        "ordem alfabética dos ids: cpvjun0zyhk91, hyt8lnsrjhk91, ln81tq2lyhk91"
    );
    for child in res.children.iter().filter(|c| c.kind == MediaKind::Video) {
        let (w, h, url) = best_video(child);
        assert_eq!((w, h), (1280, 720));
        assert!(url.starts_with("https://v.redd.it/link/wzqkxp/asset/"));
        assert!(has_audio_track(child));
    }
    assert!(res.children[1].title.ends_with("[Item 2]"));
}

#[test]
fn test_reddit_single_image_original_wins() {
    let res = parse_fixture("image_single").unwrap();
    assert_eq!(res.kind, MediaKind::Image);
    let best = res.formats.iter().max_by_key(|f| f.quality_score).unwrap();
    assert_eq!(
        best.url.as_ref().unwrap().as_str(),
        "https://i.redd.it/dn4ox5cny11c1.jpg"
    );
    assert_eq!(best.ext, "jpg");
    let r = best.resolution.unwrap();
    assert_eq!((r.width, r.height), (6048, 4024));
}

#[test]
fn test_reddit_gallery_keeps_author_order_and_original_files() {
    let res = parse_fixture("gallery_images").unwrap();
    assert_eq!(res.kind, MediaKind::Gallery);
    assert_eq!(res.children.len(), 7);
    assert_eq!(
        res.children[0].identity.content_id.as_str(),
        "we7cvor9gvqh1"
    );
    assert_eq!(
        res.children[1].identity.content_id.as_str(),
        "uj7bdscagvqh1"
    );
    for child in &res.children {
        assert_eq!(child.kind, MediaKind::Image);
        let best = child
            .formats
            .iter()
            .max_by_key(|f| f.quality_score)
            .unwrap();
        let url = best.url.as_ref().unwrap().as_str().to_string();
        assert!(
            url.starts_with("https://i.redd.it/") && url.ends_with(".png"),
            "{url}"
        );
        assert!(child.formats.iter().any(|f| f
            .url
            .as_ref()
            .unwrap()
            .as_str()
            .starts_with("https://preview.redd.it/")));
    }
}

#[test]
fn test_reddit_external_link_is_refused_with_sanitized_url() {
    let err = parse_fixture("external_link_youtube").unwrap_err();
    match err {
        ExtractError::UnsupportedUrl(msg) => {
            assert!(msg.contains("link externo"), "{msg}");
            assert!(msg.contains("youtu.be"), "{msg}");
        }
        other => panic!("esperado UnsupportedUrl, veio {other:?}"),
    }
}

#[test]
fn test_reddit_not_found_listing() {
    let json = load_json("not_found");
    let err = RedditExtractor::new()
        .parse_post_listing(&json, &BTreeMap::new())
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("404")),
        "{err:?}"
    );
}

#[test]
fn test_reddit_missing_manifest_falls_back_to_video_only_file() {
    let json = load_json("video_hosted_audio");
    let res = RedditExtractor::new()
        .parse_post_listing(&json, &BTreeMap::new())
        .unwrap();
    assert_eq!(res.formats.len(), 1);
    assert_eq!(res.formats[0].format_id, "fallback");
    assert!(res.formats[0].acodec.is_none());
}

#[test]
fn test_reddit_synthetic_drm_manifest_is_refused() {
    // Sintético: o Reddit não usa DRM; o teste garante a recusa se um manifesto vier protegido.
    let json = load_json("video_hosted_audio");
    let url = RedditExtractor::manifest_urls(&json).remove(0);
    let drm_mpd = r#"<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT10S"><Period><AdaptationSet contentType="video" mimeType="video/mp4"><ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/><Representation id="v" bandwidth="1000" width="640" height="360" codecs="avc1.4D401E"><BaseURL>DASH_360.mp4</BaseURL></Representation></AdaptationSet></Period></MPD>"#;
    let manifests = BTreeMap::from([(url, drm_mpd.to_string())]);
    let err = RedditExtractor::new()
        .parse_post_listing(&json, &manifests)
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
}

#[test]
fn test_reddit_synthetic_listing_errors() {
    let ext = RedditExtractor::new();
    for (reason, needle) in [
        ("quarantined", "quarentena"),
        ("private", "privado"),
        ("gated", "aviso"),
    ] {
        // Sintético, no formato que o yt-dlp 2026.11.23 confere ({"reason", "error": 403}).
        let json = serde_json::json!({"reason": reason, "message": "Forbidden", "error": 403});
        let err = ext.parse_post_listing(&json, &BTreeMap::new()).unwrap_err();
        assert!(
            matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains(needle)),
            "{reason}: {err:?}"
        );
    }
    let empty = serde_json::json!([]);
    assert!(matches!(
        ext.parse_post_listing(&empty, &BTreeMap::new()),
        Err(ExtractError::ExtractionFailed(_))
    ));
}

// ============================================================================
// Rede (cliente HTTP falso)
// ============================================================================

#[derive(Debug, Clone)]
struct Recorded {
    url: String,
    headers: BTreeMap<String, String>,
}

struct FakeReddit {
    json_responses: Mutex<VecDeque<ExtractorHttpResponse>>,
    manifests: BTreeMap<String, String>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeReddit {
    fn new(
        json_responses: Vec<ExtractorHttpResponse>,
        manifests: BTreeMap<String, String>,
    ) -> Self {
        Self {
            json_responses: Mutex::new(json_responses.into()),
            manifests,
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }

    fn json_requests(&self) -> usize {
        self.requests()
            .iter()
            .filter(|r| r.url.starts_with("https://www.reddit.com/"))
            .count()
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FakeReddit {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(Recorded {
            url: request.url.clone(),
            headers: request.headers.clone(),
        });
        if request.url.starts_with("https://www.reddit.com/") {
            return Ok(self
                .json_responses
                .lock()
                .unwrap()
                .pop_front()
                .expect("pedido ao JSON além do esperado"));
        }
        match self.manifests.get(&request.url) {
            Some(body) => Ok(response(200, &request.url, body.as_bytes(), &[])),
            None => Ok(response(404, &request.url, b"", &[])),
        }
    }
}

struct StaticCookies(Option<String>);

impl ExtractorCookieStore for StaticCookies {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        // Simula o escopo do arquivo Netscape: só domínios .reddit.com.
        let host = url.split("://").nth(1)?.split('/').next()?;
        if host == "reddit.com" || host.ends_with(".reddit.com") {
            self.0.clone()
        } else {
            None
        }
    }
}

fn response(
    status: u16,
    url: &str,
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
        final_url: url.to_string(),
    }
}

const JSON_URL: &str = "https://www.reddit.com/comments/1cl9h0u/.json?raw_json=1";
const BLOCKED_HTML: &[u8] =
    b"<!DOCTYPE html><html><body>You've been blocked by network security.</body></html>";

fn ok_json() -> ExtractorHttpResponse {
    response(
        200,
        JSON_URL,
        load_text("video_hosted_audio.json").as_bytes(),
        &[],
    )
}

fn blocked() -> ExtractorHttpResponse {
    response(
        403,
        JSON_URL,
        BLOCKED_HTML,
        &[("content-type", "text/html")],
    )
}

async fn resolve_with(
    http: &FakeReddit,
    cookies: Option<&str>,
) -> Result<ResolvedResource, ExtractError> {
    let store = StaticCookies(cookies.map(str::to_string));
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies: &store,
        ..ExtractContext::default()
    };
    let url =
        CanonicalUrl::parse("https://www.reddit.com/r/Unexpected/comments/1cl9h0u/x/").unwrap();
    RedditExtractor::new().resolve(ctx, url).await
}

fn real_manifests() -> BTreeMap<String, String> {
    manifests_for("video_hosted_audio", &load_json("video_hosted_audio"))
}

#[tokio::test]
async fn test_reddit_first_blocked_request_is_repeated_once() {
    let http = FakeReddit::new(vec![blocked(), ok_json()], real_manifests());
    let res = resolve_with(&http, Some("reddit_session=fake_s0176; loid=fake_loid"))
        .await
        .unwrap();
    assert_eq!(best_video(&res).1, 1042);
    assert_eq!(http.json_requests(), 2, "um pedido normal + UMA repetição");
}

#[tokio::test]
async fn test_reddit_blocked_twice_without_cookies_is_auth_required() {
    let http = FakeReddit::new(vec![blocked(), blocked()], BTreeMap::new());
    let err = resolve_with(&http, None).await.unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("--cookies")),
        "{err:?}"
    );
    assert_eq!(http.json_requests(), 2);
}

#[tokio::test]
async fn test_reddit_rejected_cookies_and_blocked_anonymous_is_auth_without_secret() {
    // Cookie vencido: 2 pedidos com cookie recusados + 2 sem cookie recusados = 4, sem laço.
    let http = FakeReddit::new(
        vec![blocked(), blocked(), blocked(), blocked()],
        BTreeMap::new(),
    );
    let err = resolve_with(&http, Some("reddit_session=segredo_s0177"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("cookies")),
        "{err:?}"
    );
    let savor = err.to_savor_error();
    assert_eq!(savor.category, ErrorCategory::Auth);
    assert!(!savor.to_string().contains("segredo_s0177"));
    assert_eq!(http.json_requests(), 4);
    let requests = http.requests();
    assert!(requests[0].headers.contains_key("cookie"));
    assert!(requests[1].headers.contains_key("cookie"));
    assert!(!requests[2].headers.contains_key("cookie"));
    assert!(!requests[3].headers.contains_key("cookie"));
}

#[tokio::test]
async fn test_reddit_rejected_cookies_then_anonymous_ok_sets_warning() {
    let http = FakeReddit::new(vec![blocked(), blocked(), ok_json()], real_manifests());
    let res = resolve_with(&http, Some("reddit_session=segredo_vencido_s0177"))
        .await
        .unwrap();
    assert_eq!(best_video(&res).1, 1042);
    assert!(res.extra_metadata[COOKIES_EXPIRED_WARNING_KEY]
        .as_str()
        .is_some_and(|w| w.contains("Exporte")));
    assert_eq!(http.json_requests(), 3);
    let json_requests: Vec<Recorded> = http
        .requests()
        .into_iter()
        .filter(|r| r.url.starts_with("https://www.reddit.com/"))
        .collect();
    assert!(!json_requests[2].headers.contains_key("cookie"));
    assert!(!serde_json::to_string(&res)
        .unwrap()
        .contains("segredo_vencido_s0177"));
}

#[tokio::test]
async fn test_reddit_login_redirect_with_cookies_retries_without_cookies() {
    let login = || {
        response(
            200,
            "https://www.reddit.com/login/?dest=x",
            b"<html></html>",
            &[],
        )
    };
    let http = FakeReddit::new(vec![login(), ok_json()], real_manifests());
    let res = resolve_with(&http, Some("reddit_session=segredo_s0177"))
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_some());
    assert_eq!(http.json_requests(), 2);
}

#[tokio::test]
async fn test_reddit_valid_cookies_have_no_warning() {
    let http = FakeReddit::new(vec![blocked(), ok_json()], real_manifests());
    let res = resolve_with(&http, Some("reddit_session=valido_s0177"))
        .await
        .unwrap();
    assert!(res
        .extra_metadata
        .get(COOKIES_EXPIRED_WARNING_KEY)
        .is_none());
}

#[tokio::test]
async fn test_reddit_more_http_errors() {
    // 429 com Retry-After em data HTTP
    let http = FakeReddit::new(
        vec![response(
            429,
            JSON_URL,
            b"",
            &[("Retry-After", "Wed, 21 Oct 2026 07:28:00 GMT")],
        )],
        BTreeMap::new(),
    );
    let err = resolve_with(&http, None)
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.to_string(), "REDDIT_RATE_LIMITED");
    assert!(err.user_message.contains("Wed, 21 Oct 2026 07:28:00 GMT"));
    assert_eq!(http.json_requests(), 1);

    // 429 com Retry-After estranho: não repete o texto
    let http = FakeReddit::new(
        vec![response(429, JSON_URL, b"", &[("Retry-After", "<script>")])],
        BTreeMap::new(),
    );
    let err = resolve_with(&http, None)
        .await
        .unwrap_err()
        .to_savor_error();
    assert!(!err.user_message.contains("<script>"));

    // 500 e 502
    for status in [500, 502] {
        let http = FakeReddit::new(vec![response(status, JSON_URL, b"", &[])], BTreeMap::new());
        let err = resolve_with(&http, None)
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(err.code.to_string(), "REDDIT_SERVER_ERROR");
    }

    // outro 4xx
    let http = FakeReddit::new(vec![response(400, JSON_URL, b"", &[])], BTreeMap::new());
    let err = resolve_with(&http, None).await.unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");

    // 200 com corpo vazio e com JSON sem post
    for body in [
        &b""[..],
        &br#"[{"kind":"Listing","data":{"children":[]}}]"#[..],
    ] {
        let http = FakeReddit::new(vec![response(200, JSON_URL, body, &[])], BTreeMap::new());
        let err = resolve_with(&http, None).await.unwrap_err();
        assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
    }

    // 403 JSON privado com cookies: erro de conta direto, sem rodada sem cookie
    let http = FakeReddit::new(
        vec![response(
            403,
            JSON_URL,
            br#"{"reason":"private","message":"Forbidden","error":403}"#,
            &[],
        )],
        BTreeMap::new(),
    );
    let err = resolve_with(&http, Some("reddit_session=x_s0177"))
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("privado")));
    assert_eq!(http.json_requests(), 1);
}

#[tokio::test]
async fn test_reddit_cookie_only_on_json_request() {
    let secret = "segredo_reddit_session_s0176";
    let http = FakeReddit::new(vec![ok_json()], real_manifests());
    let res = resolve_with(&http, Some(&format!("reddit_session={secret}")))
        .await
        .unwrap();
    let requests = http.requests();
    assert!(requests.len() >= 2, "JSON + manifesto");
    for req in &requests {
        let cookie = req.headers.get("cookie");
        if req.url.starts_with("https://www.reddit.com/") {
            assert!(
                cookie.is_some_and(|c| c.contains(secret)),
                "JSON leva o cookie"
            );
            assert_eq!(
                req.headers.get("accept").map(String::as_str),
                Some("application/json")
            );
        } else {
            assert!(cookie.is_none(), "cookie vazou para {}", req.url);
        }
        assert_eq!(
            req.headers.get("user-agent").map(String::as_str),
            Some("Savor/1.0")
        );
    }
    let serialized = serde_json::to_string(&res.formats).unwrap();
    assert!(!serialized.contains(secret));
}

#[tokio::test]
async fn test_reddit_http_error_matrix() {
    // 404
    let http = FakeReddit::new(
        vec![response(
            404,
            JSON_URL,
            br#"{"message":"Not Found","error":404}"#,
            &[],
        )],
        BTreeMap::new(),
    );
    let err = resolve_with(&http, None).await.unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("404")),
        "{err:?}"
    );

    // 429 com Retry-After em segundos: UM pedido, sem repetição
    let http = FakeReddit::new(
        vec![response(429, JSON_URL, b"", &[("Retry-After", "30")])],
        BTreeMap::new(),
    );
    let err = resolve_with(&http, None)
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.to_string(), "REDDIT_RATE_LIMITED");
    assert_eq!(err.category, ErrorCategory::RateLimit);
    assert!(err.user_message.contains("30 segundos"));
    assert_eq!(http.json_requests(), 1);

    // 503
    let http = FakeReddit::new(vec![response(503, JSON_URL, b"", &[])], BTreeMap::new());
    let err = resolve_with(&http, None)
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.to_string(), "REDDIT_SERVER_ERROR");
    assert_eq!(err.category, ErrorCategory::Network);

    // 403 em JSON (quarentena): erro de conta, sem repetição
    let http = FakeReddit::new(
        vec![response(
            403,
            JSON_URL,
            br#"{"reason":"quarantined","message":"Forbidden","error":403}"#,
            &[],
        )],
        BTreeMap::new(),
    );
    let err = resolve_with(&http, None).await.unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(_)),
        "{err:?}"
    );
    assert_eq!(http.json_requests(), 1);

    // Redirecionado para o login
    let http = FakeReddit::new(
        vec![response(
            200,
            "https://www.reddit.com/login/?dest=x",
            b"<html></html>",
            &[],
        )],
        BTreeMap::new(),
    );
    let err = resolve_with(&http, None).await.unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(_)),
        "{err:?}"
    );

    // 200 que não é JSON
    let http = FakeReddit::new(
        vec![response(200, JSON_URL, b"<html>oi</html>", &[])],
        BTreeMap::new(),
    );
    let err = resolve_with(&http, None).await.unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
}

#[tokio::test]
async fn test_reddit_refused_routes_do_not_touch_network() {
    for raw in [
        "https://www.reddit.com/r/rust/",
        "https://www.reddit.com/user/spez/",
        "https://www.reddit.com/r/pics/s/AbCdEf123",
        "https://v.redd.it/zv89llsvexdz",
    ] {
        let http = FakeReddit::new(Vec::new(), BTreeMap::new());
        let store = StaticCookies(None);
        let ctx = ExtractContext {
            http: &http,
            cookies: &store,
            ..ExtractContext::default()
        };
        let err = RedditExtractor::new()
            .resolve(ctx, CanonicalUrl::parse(raw).unwrap())
            .await
            .unwrap_err();
        assert!(
            matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("ainda não suportado")),
            "{raw}: {err:?}"
        );
        assert!(http.requests().is_empty(), "{raw} não deve acessar a rede");
    }
}
