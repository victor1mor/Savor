#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use savor_core::execution::select_plan_for_resource;
use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::policies::{FormatPolicy, PostProcessingStep};
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse, MatchScore,
};
use savor_extractors::facebook::{decode_html_entities, FacebookUrlType, FACEBOOK_PAGE_USER_AGENT};
use savor_extractors::FacebookExtractor;

fn get_workspace_root() -> PathBuf {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let mut current = PathBuf::from(manifest_dir);
    while !current.join("Cargo.toml").exists() || !current.join("crates").exists() {
        if let Some(parent) = current.parent() {
            current = parent.to_path_buf();
        } else {
            break;
        }
    }
    current
}

fn load_fixture(filename: &str) -> serde_json::Value {
    let fixture_path = get_workspace_root()
        .join("fixtures")
        .join("extractors")
        .join("facebook")
        .join(filename);
    assert!(
        fixture_path.exists(),
        "Fixture {filename} não encontrada em {fixture_path:?}"
    );
    let content = fs::read_to_string(&fixture_path).expect("Ler fixture");
    serde_json::from_str(&content).expect("Parse JSON da fixture")
}

/// Constrói um HTML mínimo contendo os blocos `<script data-sjs>` e `<meta property="og:title">`
/// a partir de uma fixture capturada.
fn envelope_to_html(json: &serde_json::Value) -> String {
    if let Some(html) = json.get("html").and_then(|v| v.as_str()) {
        return html.to_string();
    }
    let mut out = String::from("<!DOCTYPE html><html><head>");
    if let Some(og) = json.get("og_title").and_then(|v| v.as_str()) {
        out.push_str(&format!("<meta property=\"og:title\" content=\"{og}\" />"));
    }
    out.push_str("</head><body>");
    if let Some(blocks) = json.get("blocks").and_then(|v| v.as_array()) {
        for block in blocks {
            let body = serde_json::to_string(block).expect("Serializar bloco data-sjs");
            out.push_str(&format!(
                "<script type=\"application/json\" data-sjs>{body}</script>"
            ));
        }
    }
    out.push_str("</body></html>");
    out
}

struct MockRouteHttp {
    routes: BTreeMap<String, ExtractorHttpResponse>,
    requests: Arc<Mutex<Vec<ExtractorHttpRequest>>>,
}

fn ok_response(body: Vec<u8>, final_url: &str) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        status_code: 200,
        headers: BTreeMap::new(),
        body,
        final_url: final_url.to_string(),
    }
}

fn status_response(
    status_code: u16,
    headers: BTreeMap<String, String>,
    final_url: &str,
) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        status_code,
        headers,
        body: Vec::new(),
        final_url: final_url.to_string(),
    }
}

impl MockRouteHttp {
    fn new(routes: BTreeMap<String, ExtractorHttpResponse>) -> Self {
        Self {
            routes,
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn requests(&self) -> Vec<ExtractorHttpRequest> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for MockRouteHttp {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(request.clone());
        self.routes.get(&request.url).cloned().ok_or_else(|| {
            ExtractError::ExtractionFailed(format!("Rota não mockada: {}", request.url))
        })
    }
}

struct FakeCookieStore;

impl ExtractorCookieStore for FakeCookieStore {
    fn cookie_header_for_url(&self, _url: &str) -> Option<String> {
        Some("c_user=1000001; xs=secret_xs_token".to_string())
    }
}

#[test]
fn test_facebook_try_new_and_supported_hosts() {
    let extractor = FacebookExtractor::try_new().expect("FacebookExtractor::try_new");
    let hosts: Vec<&str> = extractor
        .descriptor()
        .supported_hosts
        .iter()
        .map(|h| h.as_str())
        .collect();
    assert_eq!(
        hosts,
        vec![
            "facebook.com",
            "www.facebook.com",
            "m.facebook.com",
            "mbasic.facebook.com",
            "web.facebook.com",
            "fb.watch",
            "fb.com",
        ]
    );
}

#[test]
fn test_facebook_matching_positives_and_negatives() {
    let extractor = FacebookExtractor::new();

    let positives = [
        (
            "https://www.facebook.com/cnn/videos/10155529876156509/",
            MatchScore::Exact(100),
        ),
        (
            "https://m.facebook.com/watch/?v=10155529876156509",
            MatchScore::Exact(100),
        ),
        (
            "https://www.facebook.com/video.php?v=274175099429670",
            MatchScore::Exact(100),
        ),
        (
            "https://www.facebook.com/reel/1195289147628387",
            MatchScore::Exact(100),
        ),
        ("https://fb.watch/mXz8kL9q0r/", MatchScore::Exact(100)),
        (
            "https://www.facebook.com/share/v/mXz8kL9q0r/",
            MatchScore::Exact(100),
        ),
        (
            "https://www.facebook.com/share/r/mXz8kL9q0r/",
            MatchScore::Exact(100),
        ),
        (
            "https://www.facebook.com/meta/posts/11223344556677889",
            MatchScore::Exact(100),
        ),
        (
            "https://www.facebook.com/groups/rustlang",
            MatchScore::Exact(100),
        ),
        (
            "https://www.facebook.com/events/1234567890",
            MatchScore::Exact(100),
        ),
        (
            "https://www.facebook.com/ads/library/?id=123456",
            MatchScore::Exact(100),
        ),
        ("https://www.facebook.com/meta", MatchScore::High(90)),
    ];

    for (url_str, expected_score) in positives {
        let canonical = CanonicalUrl::parse(url_str).expect("URL canônica válida");
        let score = extractor.matches(&canonical);
        assert_eq!(score, expected_score, "Score inesperado para {url_str}");
    }

    for neg in [
        "https://fakefacebook.com/watch/?v=10155529876156509",
        "https://youtube.com/watch?v=dQw4w9WgXcQ",
        "https://instagram.com/p/mf0PAYtPrg/",
        "https://x.com/NASA/status/1383483430235557889",
    ] {
        let canonical = CanonicalUrl::parse(neg).expect("URL canônica válida");
        assert_eq!(extractor.matches(&canonical), MatchScore::None);
    }
}

#[test]
fn test_facebook_parse_url_type_classification() {
    let cases = [
        (
            "https://www.facebook.com/watch/?v=10155529876156509&ref=sharing",
            Some(FacebookUrlType::Watch("10155529876156509".to_string())),
        ),
        (
            "https://www.facebook.com/cnn/videos/10155529876156509/",
            Some(FacebookUrlType::Video(
                Some("cnn".to_string()),
                "10155529876156509".to_string(),
            )),
        ),
        (
            "https://www.facebook.com/video.php?v=274175099429670",
            Some(FacebookUrlType::Video(None, "274175099429670".to_string())),
        ),
        (
            "https://www.facebook.com/reel/1195289147628387",
            Some(FacebookUrlType::Reel("1195289147628387".to_string())),
        ),
        (
            "https://fb.watch/mXz8kL9q0r/",
            Some(FacebookUrlType::ShortLink("mXz8kL9q0r".to_string())),
        ),
        (
            "https://www.facebook.com/share/v/mXz8kL9q0r/",
            Some(FacebookUrlType::ShortLink("mXz8kL9q0r".to_string())),
        ),
        (
            "https://www.facebook.com/share/r/mXz8kL9q0r/",
            Some(FacebookUrlType::ShortLink("mXz8kL9q0r".to_string())),
        ),
        (
            "https://www.facebook.com/photo.php?fbid=987654321098765",
            Some(FacebookUrlType::Photo(None, "987654321098765".to_string())),
        ),
        (
            "https://www.facebook.com/watch/live/?v=10158888999911122",
            Some(FacebookUrlType::Live("10158888999911122".to_string())),
        ),
        (
            "https://www.facebook.com/groups/rustlang",
            Some(FacebookUrlType::Group("rustlang".to_string())),
        ),
        (
            "https://www.facebook.com/events/1234567890",
            Some(FacebookUrlType::Event("1234567890".to_string())),
        ),
        (
            "https://www.facebook.com/watchparty/987654321",
            Some(FacebookUrlType::WatchParty("987654321".to_string())),
        ),
        (
            "https://www.facebook.com/ads/library/?id=555666",
            Some(FacebookUrlType::AdsLibrary("555666".to_string())),
        ),
        (
            "https://www.facebook.com/meta",
            Some(FacebookUrlType::PageProfile("meta".to_string())),
        ),
    ];

    for (url_str, expected) in cases {
        let canonical = CanonicalUrl::parse(url_str).expect("URL canônica");
        assert_eq!(
            FacebookExtractor::parse_url_type(&canonical),
            expected,
            "Falha ao classificar {url_str}"
        );
    }
}

#[test]
fn test_facebook_real_fixture_dash_1080p_vp9_wins_over_progressive() {
    let extractor = FacebookExtractor::new();
    let json = load_fixture("video_dash_1080p.json");
    let canonical =
        CanonicalUrl::parse("https://www.facebook.com/cnn/videos/10155529876156509/").unwrap();

    let resource = extractor
        .parse_fixture_envelope(&json, &canonical)
        .expect("Parsing fixture real 1080p");

    assert_eq!(resource.identity.platform_id.as_str(), "facebook");
    assert_eq!(resource.identity.content_id.as_str(), "10155529876156509");
    assert_eq!(resource.kind, MediaKind::Video);
    assert_eq!(resource.title, "Holocaust survivor becomes US citizen");
    assert_eq!(
        resource.creator.as_ref().map(|c| c.name.as_str()),
        Some("CNN")
    );

    // Conferir presença do formato 1080x1080 VP9 e faixa de áudio AAC + progressivos sem resolução
    let dash_1080 = resource
        .formats
        .iter()
        .find(|f| {
            f.resolution
                .is_some_and(|r| r.width == 1080 && r.height == 1080)
        })
        .expect("Formato DASH 1080x1080");
    assert!(
        dash_1080
            .vcodec
            .as_deref()
            .is_some_and(|c| c.starts_with("vp09")),
        "Esperado codec VP9 em 1080x1080, obtido {:?}",
        dash_1080.vcodec
    );
    assert!(dash_1080.acodec.is_none());
    assert!(dash_1080.http_headers.is_none());

    // A seleção de melhor qualidade com FFmpeg deve escolher 1080x1080 VP9 + áudio AAC com MergeVideoAudio
    let (selected, steps) = select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true)
        .expect("Plano selecionado");
    assert_eq!(steps, vec![PostProcessingStep::MergeVideoAudio]);
    assert_eq!(selected.len(), 2);
    assert_eq!(
        selected[0].resolution.map(|r| (r.width, r.height)),
        Some((1080, 1080))
    );
    assert_eq!(selected[1].media_kind, MediaKind::Audio);
    assert_eq!(selected[1].ext, "m4a");
}

#[test]
fn test_facebook_real_fixture_reel_dash_and_clean_title() {
    let extractor = FacebookExtractor::new();
    let json = load_fixture("reel_dash.json");
    let canonical = CanonicalUrl::parse("https://www.facebook.com/reel/1195289147628387").unwrap();

    let resource = extractor
        .parse_fixture_envelope(&json, &canonical)
        .expect("Parsing fixture real Reel");

    assert_eq!(resource.identity.content_id.as_str(), "1195289147628387");
    assert_eq!(resource.kind, MediaKind::Video);
    // O título real vem do og:title com entidades decodificadas (&#xb7;, &#x201c;, &#x201d;, &#x1f44a;, &#x1f44b;)
    assert!(!resource.title.contains("&#"));
    assert!(!resource.title.contains("&amp;"));
    assert!(resource.title.contains("Slapathon"));
    assert!(resource.title.contains('\u{00B7}'));

    let (selected, steps) = select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true)
        .expect("Plano selecionado para Reel");
    assert_eq!(steps, vec![PostProcessingStep::MergeVideoAudio]);
    assert_eq!(
        selected[0].resolution.map(|r| (r.width, r.height)),
        Some((480, 848))
    );
    assert_eq!(selected[1].media_kind, MediaKind::Audio);
}

#[test]
fn test_facebook_real_fixture_progressive_sd_only() {
    let extractor = FacebookExtractor::new();
    let json = load_fixture("video_progressive_sd.json");
    let canonical =
        CanonicalUrl::parse("https://www.facebook.com/video.php?v=274175099429670").unwrap();

    let resource = extractor
        .parse_fixture_envelope(&json, &canonical)
        .expect("Parsing fixture real progressivo");

    assert_eq!(resource.identity.content_id.as_str(), "274175099429670");
    assert_eq!(resource.kind, MediaKind::Video);
    assert!(!resource.title.contains("&#"));
    assert!(resource.title.contains("Asif Nawab Butt"));

    let (selected, steps) = select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true)
        .expect("Plano selecionado para progressivo");
    assert!(steps.is_empty(), "Progressivo muxed não precisa de merge");
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].format_id, "sd");
    assert_eq!(selected[0].vcodec.as_deref(), Some("h264"));
    assert_eq!(selected[0].acodec.as_deref(), Some("aac"));
}

#[test]
fn test_facebook_html_entity_decoding_and_title_fallbacks() {
    assert_eq!(
        decode_html_entities("A &amp; B &#xb7; &#039;C&#039; &#x2014; &amp;lt;tag&amp;gt;"),
        "A & B \u{00B7} 'C' \u{2014} &lt;tag&gt;"
    );

    let extractor = FacebookExtractor::new();
    // Quando nem o JSON nem og:title têm título, cai no fallback "Vídeo do Facebook <id>"
    let minimal_html = r#"<!DOCTYPE html><html><head><meta property="og:title" content="Facebook" /></head><body>
    <script type="application/json" data-sjs>{"require":[["ScheduledServerJS","handle",null,[{"__bbox":{"require":[["RelayPrefetchedStreamCache","next",[],["q",{"__bbox":{"result":{"data":{"video":{"__typename":"Video","id":"1234567890","browser_native_sd_url":"https://video.xx.fbcdn.net/test.mp4"}}}}}]]]}}]]]}</script>
    </body></html>"#;

    let canonical = CanonicalUrl::parse("https://www.facebook.com/watch/?v=1234567890").unwrap();
    let res = extractor
        .parse_page_html(minimal_html, &canonical, Some("1234567890"))
        .expect("Parsing mínimo");
    assert_eq!(res.title, "Vídeo do Facebook 1234567890");
}

#[test]
fn test_facebook_synthetic_multi_video_post_and_target_id_selection() {
    // Fixture sintética (ver seção 5.7): testa comet_sections + all_subattachments.nodes
    let extractor = FacebookExtractor::new();
    let json = load_fixture("synthetic_multi_video_post.json");

    // 1. URL do post sem ID específico -> retorna MediaKind::Gallery com 2 filhos
    let post_url =
        CanonicalUrl::parse("https://www.facebook.com/metaopensource/posts/777888999000111")
            .unwrap();
    let gallery = extractor
        .parse_fixture_envelope(&json, &post_url)
        .expect("Post com múltiplos vídeos");
    assert_eq!(gallery.kind, MediaKind::Gallery);
    assert_eq!(gallery.title, "Post com dois videos \u{00B7} Meta");
    assert_eq!(gallery.children.len(), 2);
    assert_eq!(
        gallery.children[0].identity.content_id.as_str(),
        "111222333444551"
    );
    assert_eq!(gallery.children[0].title, "Clip One 'Alpha'");
    assert_eq!(
        gallery.children[1].identity.content_id.as_str(),
        "111222333444552"
    );
    assert_eq!(gallery.children[1].title, "Clip Two \u{2014} Beta");

    // 2. URL apontando para um dos IDs -> seleciona somente aquele vídeo
    let specific_url =
        CanonicalUrl::parse("https://www.facebook.com/watch/?v=111222333444552").unwrap();
    let single = extractor
        .parse_fixture_envelope(&json, &specific_url)
        .expect("Seleção por ID específico");
    assert_eq!(single.kind, MediaKind::Video);
    assert_eq!(single.identity.content_id.as_str(), "111222333444552");
}

#[test]
fn test_facebook_synthetic_video_delivery_response_v2() {
    // Fixture sintética (ver seção 5.7): testa videoDeliveryResponseFragment -> videoDeliveryResponseResult
    let extractor = FacebookExtractor::new();
    let json = load_fixture("synthetic_video_delivery_response_v2.json");
    let canonical = CanonicalUrl::parse("https://www.facebook.com/reel/888777666555444").unwrap();

    let res = extractor
        .parse_fixture_envelope(&json, &canonical)
        .expect("Parsing v2 delivery response");
    assert_eq!(res.identity.content_id.as_str(), "888777666555444");
    assert_eq!(res.title, "Reel v2 Delivery & Audio");
    assert_eq!(res.kind, MediaKind::Video);

    let (selected, steps) =
        select_plan_for_resource(&res, &FormatPolicy::BestQuality, true).expect("Plano v2");
    assert_eq!(steps, vec![PostProcessingStep::MergeVideoAudio]);
    assert_eq!(
        selected[0].resolution.map(|r| (r.width, r.height)),
        Some((1080, 1920))
    );
    assert_eq!(selected[1].media_kind, MediaKind::Audio);
    assert!(res.formats.iter().any(|f| f.protocol == Protocol::Hls));
}

#[test]
fn test_facebook_synthetic_error_payloads_drm_age_gate_interstitial() {
    let extractor = FacebookExtractor::new();
    let canonical =
        CanonicalUrl::parse("https://www.facebook.com/watch/?v=999000111222333").unwrap();

    // 1. DRM Widevine (fixture sintética)
    let drm_json = load_fixture("synthetic_drm_protected.json");
    let drm_res = extractor.parse_fixture_envelope(&drm_json, &canonical);
    assert!(matches!(drm_res, Err(ExtractError::DrmProtected(_))));

    // 2. Age-gated (fixture sintética)
    let age_json = load_fixture("synthetic_age_gated.json");
    let age_url = CanonicalUrl::parse("https://www.facebook.com/watch/?v=999000444555666").unwrap();
    let age_res = extractor.parse_fixture_envelope(&age_json, &age_url);
    assert!(matches!(
        age_res,
        Err(ExtractError::AuthenticationRequired(_))
    ));

    // 3. uiInterstitialContent (fixture sintética)
    let inter_json = load_fixture("synthetic_interstitial_error.json");
    let inter_res = extractor.parse_fixture_envelope(&inter_json, &canonical);
    match inter_res {
        Err(ExtractError::ExtractionFailed(msg)) => {
            assert!(
                msg.contains("This content isn't available right now & may have been removed."),
                "Esperado texto decodificado do intersticial, obtido: {msg}"
            );
        }
        other => panic!("Esperava ExtractionFailed com intersticial, obteve {other:?}"),
    }
}

#[tokio::test]
async fn test_facebook_page_request_uses_chrome_ua_normalizes_host_and_scopes_cookies() {
    let extractor = FacebookExtractor::new();
    let html = envelope_to_html(&load_fixture("reel_dash.json"));
    let expected_url = "https://www.facebook.com/watch/?v=1195289147628387&_rdr";

    let mut routes = BTreeMap::new();
    routes.insert(
        expected_url.to_string(),
        ok_response(html.into_bytes(), expected_url),
    );
    let mock_http = MockRouteHttp::new(routes);
    let cookies = FakeCookieStore;
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http: &mock_http,
        cookies: &cookies,
        ..ExtractContext::default()
    };

    // URL com m.facebook.com/reel/<id> deve normalizar para www.facebook.com/watch/?v=<id>&_rdr
    let input_url = CanonicalUrl::parse("https://m.facebook.com/reel/1195289147628387").unwrap();
    let res = extractor
        .resolve(ctx, input_url)
        .await
        .expect("Resolução via mock HTTP");
    assert_eq!(res.identity.content_id.as_str(), "1195289147628387");
    for fmt in &res.formats {
        assert!(
            fmt.http_headers.is_none(),
            "MediaFormat.http_headers do Facebook deve permanecer vazio"
        );
    }

    let reqs = mock_http.requests();
    assert_eq!(reqs.len(), 1);
    let req = &reqs[0];
    assert_eq!(req.url, expected_url);
    let ua = req
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("user-agent"))
        .map(|(_, v)| v.as_str());
    assert_eq!(ua, Some(FACEBOOK_PAGE_USER_AGENT));

    let cookie_header = req
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        .map(|(_, v)| v.as_str());
    assert_eq!(
        cookie_header,
        Some("c_user=1000001; xs=secret_xs_token"),
        "S0173 deve enviar ctx.cookies no pedido da página do Facebook"
    );
}

#[tokio::test]
async fn test_facebook_http_and_html_error_matrix() {
    let extractor = FacebookExtractor::new();
    let target_url = "https://www.facebook.com/watch/?v=10155529876156509";
    let canonical = CanonicalUrl::parse(target_url).unwrap();

    // 1. HTTP 404 -> ExtractionFailed (código 6)
    let mut routes = BTreeMap::new();
    routes.insert(
        target_url.to_string(),
        status_response(404, BTreeMap::new(), target_url),
    );
    let http_404 = MockRouteHttp::new(routes);
    let err_404 = extractor
        .resolve(
            ExtractContext {
                http: &http_404,
                ..ExtractContext::default()
            },
            canonical.clone(),
        )
        .await
        .unwrap_err();
    assert!(matches!(err_404, ExtractError::ExtractionFailed(_)));

    // 2. HTTP 429 -> SavorError RateLimit sem repetir em laço
    let mut routes = BTreeMap::new();
    let mut rl_headers = BTreeMap::new();
    rl_headers.insert("retry-after".to_string(), "30".to_string());
    routes.insert(
        target_url.to_string(),
        status_response(429, rl_headers, target_url),
    );
    let http_429 = MockRouteHttp::new(routes);
    let err_429 = extractor
        .resolve(
            ExtractContext {
                http: &http_429,
                ..ExtractContext::default()
            },
            canonical.clone(),
        )
        .await
        .unwrap_err();
    assert_eq!(http_429.requests().len(), 1, "Não pode repetir 429 em laço");
    match err_429 {
        ExtractError::Core(e) => {
            assert_eq!(e.category, ErrorCategory::RateLimit);
            assert_eq!(e.code.as_str(), "FACEBOOK_RATE_LIMITED");
        }
        other => panic!("Esperava Core(RateLimit), obteve {other:?}"),
    }

    // 3. HTTP 503 -> SavorError Network FACEBOOK_SERVER_ERROR
    let mut routes = BTreeMap::new();
    routes.insert(
        target_url.to_string(),
        status_response(503, BTreeMap::new(), target_url),
    );
    let http_503 = MockRouteHttp::new(routes);
    let err_503 = extractor
        .resolve(
            ExtractContext {
                http: &http_503,
                ..ExtractContext::default()
            },
            canonical.clone(),
        )
        .await
        .unwrap_err();
    match err_503 {
        ExtractError::Core(e) => {
            assert_eq!(e.category, ErrorCategory::Network);
            assert_eq!(e.code.as_str(), "FACEBOOK_SERVER_ERROR");
        }
        other => panic!("Esperava Core(Network), obteve {other:?}"),
    }

    // 4. Login markers (>You must log in to continue, id="login_form", id="loginbutton") e /login
    for (body, final_u) in [
        ("<div>You must log in to continue</div>", target_url),
        ("<form id=\"login_form\"></form>", target_url),
        ("<button id=\"loginbutton\"></button>", target_url),
        ("<html></html>", "https://www.facebook.com/login/?next=abc"),
    ] {
        let mut routes = BTreeMap::new();
        routes.insert(
            target_url.to_string(),
            ok_response(body.as_bytes().to_vec(), final_u),
        );
        let http = MockRouteHttp::new(routes);
        let err = extractor
            .resolve(
                ExtractContext {
                    http: &http,
                    ..ExtractContext::default()
                },
                canonical.clone(),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, ExtractError::AuthenticationRequired(_)),
            "Esperava AuthenticationRequired para {final_u} / {body}, obteve {err:?}"
        );
    }

    // 5. Página sem nenhum vídeo -> ExtractionFailed
    let mut routes = BTreeMap::new();
    routes.insert(
        target_url.to_string(),
        ok_response(b"<html><body>Empty</body></html>".to_vec(), target_url),
    );
    let http_empty = MockRouteHttp::new(routes);
    let err_empty = extractor
        .resolve(
            ExtractContext {
                http: &http_empty,
                ..ExtractContext::default()
            },
            canonical,
        )
        .await
        .unwrap_err();
    assert!(matches!(err_empty, ExtractError::ExtractionFailed(_)));
}

#[tokio::test]
async fn test_facebook_short_links_and_unsupported_routes() {
    let extractor = FacebookExtractor::new();

    // 1. Todas as rotas recusadas -> UnsupportedUrl com "ainda não suportado"
    for url_str in [
        "https://www.facebook.com/meta",
        "https://www.facebook.com/groups/rustlang",
        "https://www.facebook.com/events/1234567890",
        "https://www.facebook.com/watchparty/987654321",
        "https://www.facebook.com/ads/library/?id=555666",
        "https://www.facebook.com/watch/live/?v=10158888999911122",
        "https://www.facebook.com/photo.php?fbid=987654321098765",
        "https://www.facebook.com/stories/1234567890/9876543210",
    ] {
        let canonical = CanonicalUrl::parse(url_str).unwrap();
        let err = extractor
            .resolve(ExtractContext::default(), canonical)
            .await
            .unwrap_err();
        match err {
            ExtractError::UnsupportedUrl(msg) => {
                assert!(
                    msg.contains("ainda não suportado"),
                    "Mensagem deve conter 'ainda não suportado' para {url_str}: {msg}"
                );
            }
            other => panic!("Esperava UnsupportedUrl para {url_str}, obteve {other:?}"),
        }
    }

    // 2. Link curto fb.watch redirecionando para fora do Facebook -> UnsupportedUrl
    let short_url = "https://fb.watch/abc123/";
    let mut routes = BTreeMap::new();
    routes.insert(
        short_url.to_string(),
        ok_response(
            b"<html></html>".to_vec(),
            "https://example.org/external?token=secret",
        ),
    );
    let http_ext = MockRouteHttp::new(routes);
    let err_ext = extractor
        .resolve(
            ExtractContext {
                http: &http_ext,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(short_url).unwrap(),
        )
        .await
        .unwrap_err();
    match err_ext {
        ExtractError::UnsupportedUrl(msg) => {
            assert!(!msg.contains("secret"));
        }
        other => panic!("Esperava UnsupportedUrl para redirect externo, obteve {other:?}"),
    }

    // 3. Link curto /share/r/ redirecionando para /login -> AuthenticationRequired
    let share_r = "https://www.facebook.com/share/r/xyz789/";
    let mut routes = BTreeMap::new();
    routes.insert(
        share_r.to_string(),
        ok_response(
            b"<html></html>".to_vec(),
            "https://www.facebook.com/login/?next=xyz",
        ),
    );
    let http_login = MockRouteHttp::new(routes);
    let err_login = extractor
        .resolve(
            ExtractContext {
                http: &http_login,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(share_r).unwrap(),
        )
        .await
        .unwrap_err();
    assert!(matches!(err_login, ExtractError::AuthenticationRequired(_)));

    // 4. Link curto /share/v/ redirecionando para vídeo real -> sucesso
    let share_v = "https://www.facebook.com/share/v/cnnclip/";
    let html = envelope_to_html(&load_fixture("video_dash_1080p.json"));
    let mut routes = BTreeMap::new();
    routes.insert(
        share_v.to_string(),
        ok_response(
            html.into_bytes(),
            "https://www.facebook.com/cnn/videos/10155529876156509/",
        ),
    );
    let http_ok = MockRouteHttp::new(routes);
    let res_ok = extractor
        .resolve(
            ExtractContext {
                http: &http_ok,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(share_v).unwrap(),
        )
        .await
        .expect("Link curto para vídeo");
    assert_eq!(res_ok.identity.content_id.as_str(), "10155529876156509");
}
