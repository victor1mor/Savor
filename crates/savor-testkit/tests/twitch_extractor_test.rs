#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator da Twitch (S0184 e S0185).
//!
//! As fixtures `fixtures/extractors/twitch/*` foram gravadas do site real em 30/11/2026 e
//! enxugadas: sem assinatura nem token de reprodução (trocados por texto fixo), sem IP do
//! usuário no manifesto, sem cookie. Casos sintéticos (DRM) são montados no próprio teste e
//! marcados como sintéticos.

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
use savor_extractors::twitch::{TwitchUrlType, COOKIES_EXPIRED_WARNING_KEY, GQL_URL};
use savor_extractors::TwitchExtractor;

fn fixture_dir() -> PathBuf {
    let mut current = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !current.join("fixtures").exists() {
        if !current.pop() {
            break;
        }
    }
    current.join("fixtures").join("extractors").join("twitch")
}

fn load_text(file: &str) -> String {
    fs::read_to_string(fixture_dir().join(file)).expect("ler fixture")
}

fn load_json(file: &str) -> serde_json::Value {
    serde_json::from_str(&load_text(file)).expect("JSON da fixture")
}

fn url(raw: &str) -> CanonicalUrl {
    CanonicalUrl::parse(raw).unwrap()
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_twitch_url_routes() {
    let vod = |id: &str| Some(TwitchUrlType::Vod(id.to_string()));
    let clip = |s: &str| Some(TwitchUrlType::Clip(s.to_string()));
    let cases: Vec<(&str, Option<TwitchUrlType>)> = vec![
        ("https://www.twitch.tv/videos/5938473", vod("5938473")),
        (
            "https://www.twitch.tv/videos/v5938473?t=10s",
            vod("5938473"),
        ),
        ("https://m.twitch.tv/videos/635475444", vod("635475444")),
        ("https://go.twitch.tv/videos/6528877", vod("6528877")),
        ("https://www.twitch.tv/riotgames/v/5938473", vod("5938473")),
        (
            "https://clips.twitch.tv/FaintLightGullWholeWheat",
            clip("FaintLightGullWholeWheat"),
        ),
        (
            "https://clips.twitch.tv/rflegendary/UninterestedBeeDAESuppy",
            clip("UninterestedBeeDAESuppy"),
        ),
        (
            "https://clips.twitch.tv/embed?clip=InquisitiveBreakableYogurtJebaited&parent=x",
            clip("InquisitiveBreakableYogurtJebaited"),
        ),
        (
            "https://www.twitch.tv/xqc/clip/CulturedAmazingKuduDatSheffy-TiZ_-ixAGYR3y2Uy",
            clip("CulturedAmazingKuduDatSheffy-TiZ_-ixAGYR3y2Uy"),
        ),
        (
            "https://m.twitch.tv/clip/FaintLightGullWholeWheat",
            clip("FaintLightGullWholeWheat"),
        ),
        (
            "https://www.twitch.tv/PGL_CS2",
            Some(TwitchUrlType::Live("pgl_cs2".to_string())),
        ),
        (
            "https://www.twitch.tv/riotgames/videos?filter=highlights",
            Some(TwitchUrlType::ChannelVideos("riotgames".to_string())),
        ),
        (
            "https://www.twitch.tv/collections/o9zZer3IQBhTJw",
            Some(TwitchUrlType::Collection("o9zZer3IQBhTJw".to_string())),
        ),
        (
            "https://www.twitch.tv/riotgames/schedule",
            Some(TwitchUrlType::OtherChannelPage("riotgames".to_string())),
        ),
        ("https://www.twitch.tv/", None),
        ("https://www.twitch.tv/directory", None),
        ("https://www.twitch.tv/settings/profile", None),
        ("https://www.twitch.tv/videos/abc", None),
        ("https://example.com/videos/5938473", None),
        ("https://gql.twitch.tv/gql", None),
    ];
    for (raw, expected) in cases {
        assert_eq!(
            TwitchExtractor::parse_url_type(&url(raw)),
            expected,
            "{raw}"
        );
    }
}

#[test]
fn test_twitch_matches_and_descriptor() {
    let ext = TwitchExtractor::new();
    assert_eq!(ext.descriptor().id.as_str(), "twitch");
    let hosts: Vec<&str> = ext
        .descriptor()
        .supported_hosts
        .iter()
        .map(|h| h.as_str())
        .collect();
    assert!(hosts.contains(&"www.twitch.tv") && hosts.contains(&"clips.twitch.tv"));
    assert!(
        !hosts.contains(&"usher.ttvnw.net") && !hosts.contains(&"gql.twitch.tv"),
        "API e CDN não são páginas: {hosts:?}"
    );
    assert_eq!(
        ext.matches(&url("https://www.twitch.tv/videos/5938473")),
        MatchScore::Exact(100)
    );
    assert_eq!(
        ext.matches(&url("https://www.twitch.tv/riotgames/videos")),
        MatchScore::High(90)
    );
    assert_eq!(
        ext.matches(&url("https://www.twitch.tv/directory")),
        MatchScore::Low(20)
    );
    assert_eq!(
        ext.matches(&url("https://www.youtube.com/watch?v=x")),
        MatchScore::None
    );
}

#[test]
fn test_twitch_client_id_read_from_real_page() {
    let html = load_text("page_vod_5938473_snippet.html");
    assert_eq!(
        TwitchExtractor::extract_client_id(&html).as_deref(),
        Some("kimne78kx3ncx6brgo4mv6wki5h1ko")
    );
    assert_eq!(TwitchExtractor::extract_client_id("<html></html>"), None);
    assert_eq!(
        TwitchExtractor::extract_client_id(r#"clientId="curto""#),
        None,
        "id curto demais não é aceito"
    );
    assert_eq!(
        TwitchExtractor::extract_client_id(r#"clientId="abc<script>defghijklmnopq""#),
        None,
        "só letras e números"
    );
}

// ============================================================================
// Parsers (fixtures reais)
// ============================================================================

fn parse_real_vod() -> ResolvedResource {
    TwitchExtractor::new()
        .parse_vod(
            &load_json("vod_5938473_gql.json"),
            &load_text("vod_5938473_master.m3u8"),
        )
        .unwrap()
}

#[test]
fn test_twitch_vod_source_first_and_audio_last() {
    let res = parse_real_vod();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), "5938473");
    assert_eq!(res.title, "Hauntzer Ryzes to the occasion!");
    assert_eq!(
        res.canonical_url.as_str(),
        "https://www.twitch.tv/videos/5938473"
    );
    assert_eq!(res.creator.as_ref().unwrap().name, "Riot Games");
    assert_eq!(res.extra_metadata["duration"], 39);

    let first = &res.formats[0];
    assert_eq!(first.format_id, "hls-source");
    assert_eq!(first.protocol, Protocol::Hls);
    assert_eq!(first.resolution.unwrap().height, 720);
    assert_eq!(first.quality_label.as_deref(), Some("720p60 (Source)"));
    assert!(first
        .url
        .as_ref()
        .unwrap()
        .as_str()
        .ends_with("/chunked/highlight-5938473.m3u8"));
    assert_eq!(first.acodec.as_deref(), Some("mp4a.40.2"));

    let ids: Vec<&str> = res.formats.iter().map(|f| f.format_id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "hls-source",
            "hls-720p",
            "hls-480p",
            "hls-360p",
            "hls-226p",
            "hls-audio_only"
        ]
    );
    let audio = res.formats.last().unwrap();
    assert_eq!(audio.media_kind, MediaKind::Audio);
    assert!(audio.vcodec.is_none() && audio.resolution.is_none());
    for f in &res.formats {
        assert!(f.http_headers.is_none(), "nada de cabeçalho no formato");
    }
}

#[test]
fn test_twitch_vod_plan_picks_source() {
    let res = parse_real_vod();
    let (selected, steps) = savor_core::execution::select_plan_for_resource(
        &res,
        &savor_domain::policies::FormatPolicy::BestQuality,
        true,
    )
    .unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].format_id, "hls-source");
    assert!(steps.is_empty());
}

#[test]
fn test_twitch_clip_mp4_carries_playback_token() {
    let res = TwitchExtractor::new()
        .parse_clip(&load_json("clip_FaintLightGullWholeWheat_gql.json"))
        .unwrap();
    assert_eq!(res.kind, MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), "396245304");
    assert_eq!(res.title, "EA Play 2016 Live from the Novo Theatre");
    assert_eq!(
        res.canonical_url.as_str(),
        "https://clips.twitch.tv/FaintLightGullWholeWheat"
    );
    assert_eq!(res.creator.as_ref().unwrap().name, "EA");
    assert_eq!(
        res.formats.len(),
        1,
        "assets e videoQualities repetem o mesmo arquivo"
    );
    let fmt = &res.formats[0];
    assert_eq!(fmt.protocol, Protocol::Direct);
    assert_eq!(fmt.format_id, "mp4-1080");
    let u = fmt.url.as_ref().unwrap().as_str();
    assert!(u.starts_with("https://d1ndex63qxojbr.cloudfront.net/nauth/"));
    assert!(u.contains("/landscape/avc/1080/index.mp4?sig=assinatura-removida-da-fixture&token="));
    assert!(
        fmt.vcodec.is_some() && fmt.acodec.is_some(),
        "MP4 com vídeo e áudio"
    );
}

#[test]
fn test_twitch_live_variants_and_kind() {
    let res = TwitchExtractor::new()
        .parse_live(
            &load_json("live_pgl_cs2_gql.json"),
            "pgl_cs2",
            &load_text("live_pgl_cs2_master.m3u8"),
        )
        .unwrap();
    assert_eq!(res.kind, MediaKind::LiveStream);
    assert_eq!(res.identity.content_id.as_str(), "316415191530");
    assert_eq!(res.canonical_url.as_str(), "https://www.twitch.tv/pgl_cs2");
    assert!(res.title.starts_with("PGL_CS2 (ao vivo): "));
    let first = &res.formats[0];
    assert_eq!(first.media_kind, MediaKind::LiveStream);
    assert_eq!(first.resolution.unwrap().height, 1080);
    assert_eq!(first.format_id, "hls-1080p60");
    let heights: Vec<u32> = res
        .formats
        .iter()
        .filter_map(|f| f.resolution.map(|r| r.height))
        .collect();
    let mut sorted = heights.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(heights, sorted, "da maior para a menor");
}

#[test]
fn test_twitch_not_found_and_offline() {
    let ext = TwitchExtractor::new();
    let err = ext
        .parse_vod(
            &load_json("vod_not_found_gql.json"),
            &load_text("vod_5938473_master.m3u8"),
        )
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não encontrado")),
        "{err:?}"
    );
    let err = ext
        .parse_clip(&load_json("clip_not_found_gql.json"))
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("Clipe")),
        "{err:?}"
    );
    let err =
        TwitchExtractor::check_live(&load_json("live_offline_monstercat_gql.json"), "monstercat")
            .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não está ao vivo")),
        "{err:?}"
    );
}

#[test]
fn test_twitch_synthetic_drm_master_is_refused() {
    // Sintético: a Twitch não usa DRM; o manifesto real ganha uma chave SAMPLE-AES.
    // Normaliza o fim de linha: com core.autocrlf=true o Git do Windows entrega a fixture em CRLF.
    let master = load_text("vod_5938473_master.m3u8")
        .replace("\r\n", "\n")
        .replacen(
        "#EXTM3U\n",
        "#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES,URI=\"skd://x\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n",
        1,
    );
    let err = TwitchExtractor::new()
        .parse_vod(&load_json("vod_5938473_gql.json"), &master)
        .unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);
}

#[test]
fn test_twitch_usher_url_encodes_token() {
    let u = TwitchExtractor::usher_url("vod", "5938473", r#"{"a":"b c"}"#, "abc123");
    assert!(u.starts_with("https://usher.ttvnw.net/vod/5938473.m3u8?"));
    assert!(u.contains("sig=abc123"));
    assert!(u.contains("token=%7B%22a%22%3A%22b%20c%22%7D"));
    assert!(u.contains("supported_codecs=h265%2Ch264"));
}

// ============================================================================
// Fluxo completo com HTTP falso (página → GraphQL → Usher)
// ============================================================================

#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: &'static str,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<Vec<u8>>,
}

/// Site falso: filas de respostas por destino (página, GraphQL, Usher, outro).
pub struct FakeTwitch {
    page: Mutex<VecDeque<ExtractorHttpResponse>>,
    gql: Mutex<VecDeque<ExtractorHttpResponse>>,
    usher: Mutex<VecDeque<ExtractorHttpResponse>>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeTwitch {
    pub fn new(
        page: Vec<ExtractorHttpResponse>,
        gql: Vec<ExtractorHttpResponse>,
        usher: Vec<ExtractorHttpResponse>,
    ) -> Self {
        Self {
            page: Mutex::new(page.into()),
            gql: Mutex::new(gql.into()),
            usher: Mutex::new(usher.into()),
            requests: Mutex::new(Vec::new()),
        }
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }

    pub fn count(&self, prefix: &str) -> usize {
        self.requests()
            .iter()
            .filter(|r| r.url.starts_with(prefix))
            .count()
    }

    fn next(&self, method: &'static str, request: ExtractorHttpRequest) -> ExtractorHttpResponse {
        self.requests.lock().unwrap().push(Recorded {
            method,
            url: request.url.clone(),
            headers: request.headers.clone(),
            body: request.body.clone(),
        });
        let queue = if request.url.starts_with("https://www.twitch.tv/") {
            Some(&self.page)
        } else if request.url == GQL_URL {
            Some(&self.gql)
        } else if request.url.starts_with("https://usher.ttvnw.net/") {
            Some(&self.usher)
        } else {
            None
        };
        queue
            .expect("pedido para um destino inesperado")
            .lock()
            .unwrap()
            .pop_front()
            .expect("pedido além do esperado")
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FakeTwitch {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        Ok(self.next("GET", request))
    }

    async fn post(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        Ok(self.next("POST", request))
    }
}

/// Simula o escopo do arquivo Netscape: só domínios `.twitch.tv`.
pub struct StaticCookies(pub Option<String>);

impl ExtractorCookieStore for StaticCookies {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        let host = url.split("://").nth(1)?.split('/').next()?;
        if host == "twitch.tv" || host.ends_with(".twitch.tv") {
            self.0.clone()
        } else {
            None
        }
    }
}

pub fn response(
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

pub fn page_ok() -> ExtractorHttpResponse {
    response(
        200,
        "https://www.twitch.tv/videos/5938473",
        load_text("page_vod_5938473_snippet.html").as_bytes(),
        &[("content-type", "text/html")],
    )
}

pub fn gql_ok(file: &str) -> ExtractorHttpResponse {
    response(200, GQL_URL, load_text(file).as_bytes(), &[])
}

pub fn usher_ok(file: &str) -> ExtractorHttpResponse {
    response(
        200,
        "https://usher.ttvnw.net/x.m3u8",
        load_text(file).as_bytes(),
        &[("content-type", "application/vnd.apple.mpegurl")],
    )
}

pub async fn resolve_with(
    http: &FakeTwitch,
    raw_url: &str,
    cookies: Option<&str>,
) -> Result<ResolvedResource, ExtractError> {
    let store = StaticCookies(cookies.map(str::to_string));
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies: &store,
        ..ExtractContext::default()
    };
    TwitchExtractor::new().resolve(ctx, url(raw_url)).await
}

#[tokio::test]
async fn test_twitch_vod_flow_page_gql_usher() {
    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![gql_ok("vod_5938473_gql.json")],
        vec![usher_ok("vod_5938473_master.m3u8")],
    );
    let res = resolve_with(&http, "https://www.twitch.tv/videos/5938473", None)
        .await
        .unwrap();
    assert_eq!(res.formats[0].format_id, "hls-source");

    let reqs = http.requests();
    assert_eq!(reqs.len(), 3, "página + GraphQL + Usher");
    assert_eq!(reqs[0].method, "GET");
    assert_eq!(reqs[0].url, "https://www.twitch.tv/videos/5938473");
    assert_eq!(reqs[1].method, "POST");
    assert_eq!(
        reqs[1].headers.get("client-id").map(String::as_str),
        Some("kimne78kx3ncx6brgo4mv6wki5h1ko"),
        "Client-ID lido da página, não fixo"
    );
    let body: serde_json::Value = serde_json::from_slice(reqs[1].body.as_ref().unwrap()).unwrap();
    assert_eq!(body["variables"]["id"], "5938473");
    assert!(body["query"]
        .as_str()
        .unwrap()
        .contains("videoPlaybackAccessToken"));
    assert!(reqs[2]
        .url
        .starts_with("https://usher.ttvnw.net/vod/5938473.m3u8?"));
    assert!(reqs[2].url.contains("sig=assinatura-removida-da-fixture"));
    for r in &reqs {
        assert_eq!(
            r.headers.get("user-agent").map(String::as_str),
            Some("Savor/1.0")
        );
        assert!(
            !r.headers.contains_key("cookie"),
            "sem --cookies, nenhum Cookie"
        );
        assert!(!r.headers.contains_key("authorization"));
    }
}

#[tokio::test]
async fn test_twitch_clip_flow_uses_www_page() {
    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![gql_ok("clip_FaintLightGullWholeWheat_gql.json")],
        vec![],
    );
    let res = resolve_with(
        &http,
        "https://clips.twitch.tv/FaintLightGullWholeWheat",
        None,
    )
    .await
    .unwrap();
    assert_eq!(res.formats[0].format_id, "mp4-1080");
    let reqs = http.requests();
    assert_eq!(reqs.len(), 2, "clipe não usa o Usher");
    assert_eq!(
        reqs[0].url, "https://www.twitch.tv/clip/FaintLightGullWholeWheat",
        "clips.twitch.tv não traz o Client-ID; a página www traz"
    );
}

#[tokio::test]
async fn test_twitch_live_flow_and_offline() {
    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![gql_ok("live_pgl_cs2_gql.json")],
        vec![usher_ok("live_pgl_cs2_master.m3u8")],
    );
    let res = resolve_with(&http, "https://www.twitch.tv/pgl_cs2", None)
        .await
        .unwrap();
    assert_eq!(res.kind, MediaKind::LiveStream);
    assert!(http.requests()[2]
        .url
        .starts_with("https://usher.ttvnw.net/api/channel/hls/pgl_cs2.m3u8?"));

    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![gql_ok("live_offline_monstercat_gql.json")],
        vec![],
    );
    let err = resolve_with(&http, "https://www.twitch.tv/monstercat", None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não está ao vivo")),
        "{err:?}"
    );
    assert_eq!(
        http.count("https://usher.ttvnw.net/"),
        0,
        "offline: sem Usher"
    );
}

#[tokio::test]
async fn test_twitch_vod_not_found_stops_before_usher() {
    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![gql_ok("vod_not_found_gql.json")],
        vec![],
    );
    let err = resolve_with(&http, "https://www.twitch.tv/videos/1", None)
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
    assert_eq!(err.to_savor_error().category, ErrorCategory::Extract);
    assert_eq!(http.count("https://usher.ttvnw.net/"), 0);
}

#[tokio::test]
async fn test_twitch_page_without_client_id_fails_clearly() {
    let http = FakeTwitch::new(
        vec![response(
            200,
            "https://www.twitch.tv/videos/5938473",
            b"<html></html>",
            &[],
        )],
        vec![],
        vec![],
    );
    let err = resolve_with(&http, "https://www.twitch.tv/videos/5938473", None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("Client-ID")),
        "{err:?}"
    );
    assert_eq!(http.count(GQL_URL), 0);
}

#[tokio::test]
async fn test_twitch_refused_routes_do_not_touch_network() {
    for raw in [
        "https://www.twitch.tv/riotgames/videos",
        "https://www.twitch.tv/collections/o9zZer3IQBhTJw",
        "https://www.twitch.tv/riotgames/about",
        "https://www.twitch.tv/directory",
    ] {
        let http = FakeTwitch::new(vec![], vec![], vec![]);
        let err = resolve_with(&http, raw, None).await.unwrap_err();
        assert!(
            matches!(err, ExtractError::UnsupportedUrl(_)),
            "{raw}: {err:?}"
        );
        assert_eq!(
            err.to_savor_error().category,
            ErrorCategory::Unsupported,
            "código 2"
        );
        assert!(http.requests().is_empty(), "{raw} acessou a rede");
    }
}

// ============================================================================
// S0185 — cookies escopados, token recusado e matriz de erros
// ============================================================================

const FAKE_AUTH: &str = "tokinventados0185naovazar";

fn gql_unauthorized() -> ExtractorHttpResponse {
    // Corpo real do GraphQL com `Authorization` inventado (medido em 30/11/2026).
    response(
        401,
        GQL_URL,
        br#"{"error":"Unauthorized","status":401,"message":"The \"Authorization\" token is invalid."}"#,
        &[("content-type", "application/json")],
    )
}

fn assert_no_secret(res: &ResolvedResource, secret: &str) {
    assert!(!serde_json::to_string(res).unwrap().contains(secret));
    for f in &res.formats {
        assert!(f.http_headers.is_none());
    }
}

#[tokio::test]
async fn test_twitch_cookie_only_on_page_and_auth_token_only_on_gql() {
    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![gql_ok("vod_5938473_gql.json")],
        vec![usher_ok("vod_5938473_master.m3u8")],
    );
    let cookies = format!("auth-token={FAKE_AUTH}; persistent=outro_valor_s0185");
    let res = resolve_with(
        &http,
        "https://www.twitch.tv/videos/5938473",
        Some(&cookies),
    )
    .await
    .unwrap();
    assert!(res.extra_metadata.get("cookies_expired_warning").is_none());
    let reqs = http.requests();
    assert_eq!(reqs.len(), 3);
    // Página: o Cookie inteiro; nada de Authorization.
    assert_eq!(reqs[0].headers.get("cookie"), Some(&cookies));
    assert!(!reqs[0].headers.contains_key("authorization"));
    // GraphQL: só o auth-token, como Authorization OAuth; nada de Cookie.
    assert_eq!(
        reqs[1].headers.get("authorization").map(String::as_str),
        Some(format!("OAuth {FAKE_AUTH}").as_str())
    );
    assert!(!reqs[1].headers.contains_key("cookie"));
    // Usher: nem cookie nem token de login.
    assert!(!reqs[2].headers.contains_key("cookie"));
    assert!(!reqs[2].headers.contains_key("authorization"));
    assert!(!reqs[2].url.contains(FAKE_AUTH));
    assert_no_secret(&res, FAKE_AUTH);
    assert_no_secret(&res, "outro_valor_s0185");
}

#[tokio::test]
async fn test_twitch_cookie_without_auth_token_sends_no_authorization() {
    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![gql_ok("clip_FaintLightGullWholeWheat_gql.json")],
        vec![],
    );
    resolve_with(
        &http,
        "https://clips.twitch.tv/FaintLightGullWholeWheat",
        Some("persistent=sem_login_s0185; unique_id=abc"),
    )
    .await
    .unwrap();
    let reqs = http.requests();
    assert!(reqs[0].headers.contains_key("cookie"));
    assert!(!reqs[1].headers.contains_key("authorization"));
    assert!(!reqs[1].headers.contains_key("cookie"));
}

#[tokio::test]
async fn test_twitch_auth_token_with_unsafe_chars_is_not_forwarded() {
    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![gql_ok("clip_FaintLightGullWholeWheat_gql.json")],
        vec![],
    );
    resolve_with(
        &http,
        "https://clips.twitch.tv/FaintLightGullWholeWheat",
        Some("auth-token=abc\r\nX-Injetado: 1"),
    )
    .await
    .unwrap();
    assert!(!http.requests()[1].headers.contains_key("authorization"));
}

#[tokio::test]
async fn test_twitch_rejected_auth_token_retries_once_without_it_and_warns() {
    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![
            gql_unauthorized(),
            gql_ok("clip_FaintLightGullWholeWheat_gql.json"),
        ],
        vec![],
    );
    let res = resolve_with(
        &http,
        "https://clips.twitch.tv/FaintLightGullWholeWheat",
        Some(&format!("auth-token={FAKE_AUTH}")),
    )
    .await
    .unwrap();
    assert!(res.extra_metadata[COOKIES_EXPIRED_WARNING_KEY]
        .as_str()
        .is_some_and(|w| w.contains("Exporte")));
    assert_eq!(
        http.count(GQL_URL),
        2,
        "um pedido com login + UMA nova tentativa"
    );
    let gql: Vec<Recorded> = http
        .requests()
        .into_iter()
        .filter(|r| r.url == GQL_URL)
        .collect();
    assert!(gql[0].headers.contains_key("authorization"));
    assert!(!gql[1].headers.contains_key("authorization"));
    assert_no_secret(&res, FAKE_AUTH);
}

#[tokio::test]
async fn test_twitch_rejected_twice_stops_without_loop_and_without_secret() {
    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![gql_unauthorized(), gql_unauthorized()],
        vec![],
    );
    let err = resolve_with(
        &http,
        "https://www.twitch.tv/videos/5938473",
        Some(&format!("auth-token={FAKE_AUTH}")),
    )
    .await
    .unwrap_err();
    assert_eq!(http.count(GQL_URL), 2);
    assert_eq!(http.count("https://usher.ttvnw.net/"), 0);
    let savor = err.to_savor_error();
    assert_eq!(savor.category, ErrorCategory::Extract);
    assert!(!savor.to_string().contains(FAKE_AUTH));
}

#[tokio::test]
async fn test_twitch_sub_only_vod_anonymous_and_logged_in() {
    let restricted = || {
        response(
            403,
            "https://usher.ttvnw.net/vod/5938473.m3u8",
            br#"[{"url":"https://usher.ttvnw.net/vod/5938473.m3u8","error":"Manifest is restricted","error_code":"vod_manifest_restricted","type":"error"}]"#,
            &[("content-type", "application/json")],
        )
    };
    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![gql_ok("vod_5938473_gql.json")],
        vec![restricted()],
    );
    let err = resolve_with(&http, "https://www.twitch.tv/videos/5938473", None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("--cookies")),
        "{err:?}"
    );
    assert_eq!(
        err.to_savor_error().category,
        ErrorCategory::Auth,
        "código 4"
    );

    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![gql_ok("vod_5938473_gql.json")],
        vec![restricted()],
    );
    let err = resolve_with(
        &http,
        "https://www.twitch.tv/videos/5938473",
        Some(&format!("auth-token={FAKE_AUTH}")),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("Sua conta")),
        "{err:?}"
    );
    assert!(!err.to_savor_error().to_string().contains(FAKE_AUTH));
}

#[tokio::test]
async fn test_twitch_forbidden_playback_token_is_auth_required() {
    // Sintético: o token real, com `authorization.forbidden` ligado.
    let body = load_text("vod_5938473_gql.json").replace(
        r#"\"forbidden\":false,\"reason\":\"\""#,
        r#"\"forbidden\":true,\"reason\":\"geoblocked\""#,
    );
    assert!(body.contains("geoblocked"));
    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![response(200, GQL_URL, body.as_bytes(), &[])],
        vec![],
    );
    let err = resolve_with(&http, "https://www.twitch.tv/videos/5938473", None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("geoblocked")),
        "{err:?}"
    );
    assert_eq!(http.count("https://usher.ttvnw.net/"), 0);
}

#[tokio::test]
async fn test_twitch_http_error_matrix() {
    let page_url = "https://www.twitch.tv/videos/5938473";
    let usher_url = "https://usher.ttvnw.net/vod/5938473.m3u8";
    struct Case {
        name: &'static str,
        page: Vec<ExtractorHttpResponse>,
        gql: Vec<ExtractorHttpResponse>,
        usher: Vec<ExtractorHttpResponse>,
        category: ErrorCategory,
        message: &'static str,
    }
    let vod_gql = || gql_ok("vod_5938473_gql.json");
    let cases = vec![
        Case {
            name: "página 429 com Retry-After em segundos",
            page: vec![response(429, page_url, b"", &[("retry-after", "30")])],
            gql: vec![],
            usher: vec![],
            category: ErrorCategory::RateLimit,
            message: "30 segundos",
        },
        Case {
            name: "página 429 com Retry-After em data",
            page: vec![response(
                429,
                page_url,
                b"",
                &[("retry-after", "Mon, 30 Nov 2026 15:00:00 GMT")],
            )],
            gql: vec![],
            usher: vec![],
            category: ErrorCategory::RateLimit,
            message: "Mon, 30 Nov 2026 15:00:00 GMT",
        },
        Case {
            name: "página 429 com Retry-After hostil",
            page: vec![response(
                429,
                page_url,
                b"",
                &[("retry-after", "<script>alert(1)</script>")],
            )],
            gql: vec![],
            usher: vec![],
            category: ErrorCategory::RateLimit,
            message: "mais tarde",
        },
        Case {
            name: "página 503",
            page: vec![response(503, page_url, b"", &[])],
            gql: vec![],
            usher: vec![],
            category: ErrorCategory::Network,
            message: "HTTP 503",
        },
        Case {
            name: "página 404",
            page: vec![response(404, page_url, b"", &[])],
            gql: vec![],
            usher: vec![],
            category: ErrorCategory::Extract,
            message: "HTTP 404",
        },
        Case {
            name: "página 403",
            page: vec![response(403, page_url, b"", &[])],
            gql: vec![],
            usher: vec![],
            category: ErrorCategory::Extract,
            message: "HTTP 403",
        },
        Case {
            name: "GraphQL 400 sem login (Client-ID recusado)",
            page: vec![page_ok()],
            gql: vec![response(
                400,
                GQL_URL,
                br#"{"error":"Bad Request","status":400,"message":"The \"Client-ID\" header is missing from the request."}"#,
                &[],
            )],
            usher: vec![],
            category: ErrorCategory::Extract,
            message: "Client-ID",
        },
        Case {
            name: "GraphQL 429",
            page: vec![page_ok()],
            gql: vec![response(429, GQL_URL, b"", &[("retry-after", "5")])],
            usher: vec![],
            category: ErrorCategory::RateLimit,
            message: "5 segundos",
        },
        Case {
            name: "GraphQL 502",
            page: vec![page_ok()],
            gql: vec![response(502, GQL_URL, b"", &[])],
            usher: vec![],
            category: ErrorCategory::Network,
            message: "HTTP 502",
        },
        Case {
            name: "GraphQL 200 que não é JSON",
            page: vec![page_ok()],
            gql: vec![response(200, GQL_URL, b"<html>", &[])],
            usher: vec![],
            category: ErrorCategory::Extract,
            message: "não é JSON",
        },
        Case {
            name: "GraphQL com errors",
            page: vec![page_ok()],
            gql: vec![response(
                200,
                GQL_URL,
                br#"{"errors":[{"message":"service timeout","path":["video"]}],"data":{"video":null}}"#,
                &[],
            )],
            usher: vec![],
            category: ErrorCategory::Extract,
            message: "service timeout",
        },
        Case {
            name: "GraphQL com errors de limite",
            page: vec![page_ok()],
            gql: vec![response(
                200,
                GQL_URL,
                br#"{"errors":[{"message":"rate limit exceeded"}]}"#,
                &[],
            )],
            usher: vec![],
            category: ErrorCategory::RateLimit,
            message: "HTTP 429",
        },
        Case {
            name: "GraphQL sem token",
            page: vec![page_ok()],
            gql: vec![response(
                200,
                GQL_URL,
                load_text("vod_5938473_gql.json")
                    .replace("\"videoPlaybackAccessToken\": {", "\"videoPlaybackAccessToken\": null, \"x\": {")
                    .as_bytes(),
                &[],
            )],
            usher: vec![],
            category: ErrorCategory::Extract,
            message: "token de reprodução",
        },
        Case {
            name: "Usher 404 (VOD removido)",
            page: vec![page_ok()],
            gql: vec![vod_gql()],
            usher: vec![response(404, usher_url, b"", &[])],
            category: ErrorCategory::Extract,
            message: "removido",
        },
        Case {
            name: "Usher 410",
            page: vec![page_ok()],
            gql: vec![vod_gql()],
            usher: vec![response(410, usher_url, b"", &[])],
            category: ErrorCategory::Extract,
            message: "removido",
        },
        Case {
            name: "Usher 403 com outro código",
            page: vec![page_ok()],
            gql: vec![vod_gql()],
            usher: vec![response(
                403,
                usher_url,
                br#"[{"error":"x","error_code":"content_geoblocked"}]"#,
                &[],
            )],
            category: ErrorCategory::Extract,
            message: "content_geoblocked",
        },
        Case {
            name: "Usher 429",
            page: vec![page_ok()],
            gql: vec![vod_gql()],
            usher: vec![response(429, usher_url, b"", &[])],
            category: ErrorCategory::RateLimit,
            message: "mais tarde",
        },
        Case {
            name: "Usher 500",
            page: vec![page_ok()],
            gql: vec![vod_gql()],
            usher: vec![response(500, usher_url, b"", &[])],
            category: ErrorCategory::Network,
            message: "HTTP 500",
        },
        Case {
            name: "Usher 200 vazio",
            page: vec![page_ok()],
            gql: vec![vod_gql()],
            usher: vec![response(200, usher_url, b"", &[])],
            category: ErrorCategory::Extract,
            message: "inválido",
        },
    ];
    for case in cases {
        let page_n = case.page.len();
        let gql_n = case.gql.len();
        let usher_n = case.usher.len();
        let http = FakeTwitch::new(case.page, case.gql, case.usher);
        let err = resolve_with(&http, "https://www.twitch.tv/videos/5938473", None)
            .await
            .unwrap_err();
        let savor = err.to_savor_error();
        assert_eq!(savor.category, case.category, "{}: {savor}", case.name);
        assert!(
            savor.to_string().contains(case.message),
            "{}: {savor}",
            case.name
        );
        assert!(!savor.to_string().contains("<script>"), "{}", case.name);
        // Sem laço: cada destino recebeu no máximo o que estava na fila (nada repetido).
        assert_eq!(
            http.count("https://www.twitch.tv/"),
            page_n,
            "{}",
            case.name
        );
        assert_eq!(http.count(GQL_URL), gql_n, "{}", case.name);
        assert_eq!(
            http.count("https://usher.ttvnw.net/"),
            usher_n,
            "{}",
            case.name
        );
    }
}

#[tokio::test]
async fn test_twitch_live_usher_404_means_offline() {
    let http = FakeTwitch::new(
        vec![page_ok()],
        vec![gql_ok("live_pgl_cs2_gql.json")],
        vec![response(
            404,
            "https://usher.ttvnw.net/api/channel/hls/pgl_cs2.m3u8",
            b"",
            &[],
        )],
    );
    let err = resolve_with(&http, "https://www.twitch.tv/pgl_cs2", None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não está ao vivo")),
        "{err:?}"
    );
}

#[test]
fn test_twitch_aes128_is_not_drm() {
    // Sintético: AES-128 comum (não é DRM) não pode ser recusado.
    // Normaliza o fim de linha: com core.autocrlf=true o Git do Windows entrega a fixture em CRLF.
    let master = load_text("vod_5938473_master.m3u8")
        .replace("\r\n", "\n")
        .replacen(
            "#EXTM3U\n",
            "#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=AES-128,URI=\"https://example.com/k\"\n",
            1,
        );
    assert!(TwitchExtractor::new()
        .parse_vod(&load_json("vod_5938473_gql.json"), &master)
        .is_ok());
}
