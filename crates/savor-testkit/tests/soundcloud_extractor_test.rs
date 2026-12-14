#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes sem rede do extrator do SoundCloud (S0192).
//!
//! As fixtures `fixtures/extractors/soundcloud/*` foram gravadas do site real em 30/11/2026 com
//! o User-Agent `Savor/1.0` e enxugadas: a página guarda só o `__sc_hydration` com os campos
//! usados (sem localização, sem identificador anônimo, sem `track_authorization`); o
//! `client_id` real foi trocado por `fixtureClientId0fixtureClientId0`; as assinaturas do CDN
//! (`Policy`, `Signature`, `Key-Pair-Id`) foram trocadas por `fixture`. Casos sintéticos são
//! montados no próprio teste e marcados assim.

use std::collections::BTreeMap;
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
use savor_extractors::soundcloud::{SoundCloudUrlType, StreamCandidate, PLAYLIST_INCOMPLETE_KEY};
use savor_extractors::SoundCloudExtractor;

const FAKE_CLIENT_ID: &str = "fixtureClientId0fixtureClientId0";
const PUBLIC_PAGE: &str = "https://soundcloud.com/giovannisarani/mezzo-valzer";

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
        .join("soundcloud")
}

/// Lê a fixture de texto já com `\n` (o Git do Windows pode deixar `\r\n`).
fn load(file: &str) -> String {
    fs::read_to_string(fixture_dir().join(file))
        .expect("ler fixture")
        .replace("\r\n", "\n")
}

fn hydrated(page: &str, kind: &str) -> serde_json::Value {
    let h = SoundCloudExtractor::hydration_from_html(&load(page)).expect("__sc_hydration");
    h.get(kind).cloned().unwrap_or(serde_json::Value::Null)
}

fn media_of(stream_file: &str) -> String {
    SoundCloudExtractor::media_url_from_stream_json(load(stream_file).as_bytes())
        .expect("url da mídia")
}

fn public_track() -> ResolvedResource {
    let sound = hydrated("track_public_page.html", "sound");
    let c = SoundCloudExtractor::stream_candidates(&sound).unwrap();
    SoundCloudExtractor::new()
        .parse_track(
            &sound,
            &[
                (
                    c[0].clone(),
                    media_of("track_public_stream_aac_160k_hls.json"),
                ),
                (
                    c[1].clone(),
                    media_of("track_public_stream_aac_96k_hls.json"),
                ),
            ],
        )
        .unwrap()
}

// ============================================================================
// Rotas
// ============================================================================

#[test]
fn test_soundcloud_url_routes() {
    let track = |u: &str, s: &str, t: Option<&str>| {
        Some(SoundCloudUrlType::Track {
            user: u.to_string(),
            slug: s.to_string(),
            secret_token: t.map(str::to_string),
        })
    };
    let set = |u: &str, s: &str, t: Option<&str>| {
        Some(SoundCloudUrlType::Playlist {
            user: u.to_string(),
            slug: s.to_string(),
            secret_token: t.map(str::to_string),
        })
    };
    let user = |u: &str| Some(SoundCloudUrlType::User(u.to_string()));
    let cases: Vec<(&str, Option<SoundCloudUrlType>)> = vec![
        (PUBLIC_PAGE, track("giovannisarani", "mezzo-valzer", None)),
        (
            "https://www.soundcloud.com/giovannisarani/mezzo-valzer/",
            track("giovannisarani", "mezzo-valzer", None),
        ),
        (
            "https://m.soundcloud.com/giovannisarani/mezzo-valzer?utm_source=clipboard&si=abc",
            track("giovannisarani", "mezzo-valzer", None),
        ),
        (
            "https://soundcloud.com/jaimemf/youtube-dl-test-video-a-y-baw/s-8Pjrp",
            track("jaimemf", "youtube-dl-test-video-a-y-baw", Some("s-8Pjrp")),
        ),
        (
            "https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep",
            set("the-concept-band", "the-royal-concept-ep", None),
        ),
        (
            "https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep/s-AbC12",
            set("the-concept-band", "the-royal-concept-ep", Some("s-AbC12")),
        ),
        (
            "https://soundcloud.com/giovannisarani",
            user("giovannisarani"),
        ),
        (
            "https://soundcloud.com/giovannisarani/tracks",
            user("giovannisarani"),
        ),
        (
            "https://soundcloud.com/giovannisarani/likes",
            user("giovannisarani"),
        ),
        (
            "https://soundcloud.com/giovannisarani/sets",
            user("giovannisarani"),
        ),
        (
            "https://on.soundcloud.com/ZCm4qxzd344ik8HxZT",
            Some(SoundCloudUrlType::Short("ZCm4qxzd344ik8HxZT".to_string())),
        ),
        (
            "https://soundcloud.com/giovannisarani/mezzo-valzer/comments",
            None,
        ),
        ("https://soundcloud.com/discover/sets/weekly", None),
        ("https://soundcloud.com/search?q=piano", None),
        ("https://soundcloud.com/", None),
        ("https://on.soundcloud.com/", None),
        ("https://api.soundcloud.com/tracks/123", None),
        ("https://example.com/giovannisarani/mezzo-valzer", None),
    ];
    for (raw, expected) in cases {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(
            SoundCloudExtractor::parse_url_type(&url),
            expected,
            "rota de {raw}"
        );
    }
    let private = SoundCloudExtractor::parse_url_type(
        &CanonicalUrl::parse(
            "https://m.soundcloud.com/jaimemf/youtube-dl-test-video-a-y-baw/s-8Pjrp",
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        SoundCloudExtractor::page_url(&private).unwrap(),
        "https://soundcloud.com/jaimemf/youtube-dl-test-video-a-y-baw/s-8Pjrp"
    );
}

#[test]
fn test_soundcloud_matches_and_descriptor() {
    let ext = SoundCloudExtractor::try_new().unwrap();
    assert_eq!(ext.descriptor().id.as_str(), "soundcloud");
    let track = CanonicalUrl::parse(PUBLIC_PAGE).unwrap();
    assert_eq!(ext.matches(&track), MatchScore::Exact(100));
    let short = CanonicalUrl::parse("https://on.soundcloud.com/ZCm4qxzd344ik8HxZT").unwrap();
    assert_eq!(ext.matches(&short), MatchScore::Exact(100));
    let profile = CanonicalUrl::parse("https://soundcloud.com/giovannisarani").unwrap();
    assert!(ext.matches(&profile).is_match());
    let other = CanonicalUrl::parse("https://www.youtube.com/watch?v=abc").unwrap();
    assert!(!ext.matches(&other).is_match());
}

// ============================================================================
// Parser com fixtures reais
// ============================================================================

#[test]
fn test_soundcloud_client_id_is_read_from_page() {
    let h = SoundCloudExtractor::hydration_from_html(&load("track_public_page.html")).unwrap();
    assert_eq!(
        SoundCloudExtractor::client_id(&h).as_deref(),
        Some(FAKE_CLIENT_ID)
    );
    // Página sem o bloco: sem client_id, sem pânico.
    assert!(SoundCloudExtractor::hydration_from_html("<html>nada</html>").is_none());
    let mut bad = h.clone();
    bad.insert(
        "apiClient".to_string(),
        serde_json::json!({"id": "curto\"<script>"}),
    );
    assert!(SoundCloudExtractor::client_id(&bad).is_none());
}

#[test]
fn test_soundcloud_public_track_best_is_aac_160k_hls() {
    let sound = hydrated("track_public_page.html", "sound");
    let candidates = SoundCloudExtractor::stream_candidates(&sound).unwrap();
    // Real: aac_160k, aac_96k e abr_sq; a abr_sq (404 no site) é pulada.
    let presets: Vec<_> = candidates.iter().map(|c| c.preset.as_str()).collect();
    assert_eq!(presets, ["aac_160k", "aac_96k"]);
    assert!(candidates.iter().all(|c| c.hls));

    let res = public_track();
    assert_eq!(res.kind, MediaKind::Audio);
    assert_eq!(res.identity.content_id.as_str(), "583011102");
    assert_eq!(res.title, "Mezzo Valzer");
    assert_eq!(res.canonical_url.as_str(), PUBLIC_PAGE);
    assert_eq!(res.creator.as_ref().unwrap().name, "Giovanni Sarani");
    assert_eq!(res.extra_metadata["duration"], 180.134);
    assert_eq!(res.extra_metadata["private"], false);
    assert!(res.thumbnails[0].url.as_str().ends_with("-t500x500.jpg"));

    assert_eq!(res.formats.len(), 2);
    let best = &res.formats[0];
    assert_eq!(best.format_id, "hls-aac_160k");
    assert_eq!(best.protocol, Protocol::Hls);
    assert_eq!(best.media_kind, MediaKind::Audio);
    assert_eq!(best.ext, "m4a");
    assert_eq!(best.acodec.as_deref(), Some("mp4a.40.2"));
    assert!(best.vcodec.is_none());
    assert_eq!(best.bitrate.unwrap().as_bps(), 160_000);
    assert!(best
        .url
        .as_ref()
        .unwrap()
        .as_str()
        .starts_with("https://playback.media-streaming.soundcloud.cloud/"));
    assert_eq!(res.formats[1].bitrate.unwrap().as_bps(), 96_000);
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
    assert!(!serde_json::to_string(&res)
        .unwrap()
        .contains(FAKE_CLIENT_ID));
}

#[test]
fn test_soundcloud_private_track_keeps_secret_token_and_has_progressive_mp3() {
    let sound = hydrated("track_private_page.html", "sound");
    let candidates = SoundCloudExtractor::stream_candidates(&sound).unwrap();
    assert_eq!(candidates.len(), 2);
    // O endereço da API já traz o secret_token: não é repetido; o client_id é acrescentado.
    for c in &candidates {
        let url = SoundCloudExtractor::stream_api_url(c, FAKE_CLIENT_ID, Some("s-8Pjrp")).unwrap();
        assert_eq!(url.matches("secret_token=s-8Pjrp").count(), 1, "{url}");
        assert!(url.contains(&format!("client_id={FAKE_CLIENT_ID}")));
    }
    let streams: Vec<(StreamCandidate, String)> = candidates
        .iter()
        .map(|c| {
            let file = if c.hls {
                "track_private_stream_mp3_0_0_hls.json"
            } else {
                "track_private_stream_mp3_0_0_progressive.json"
            };
            (c.clone(), media_of(file))
        })
        .collect();
    let res = SoundCloudExtractor::new()
        .parse_track(&sound, &streams)
        .unwrap();
    assert_eq!(res.identity.content_id.as_str(), "123998367");
    assert_eq!(
        res.canonical_url.as_str(),
        "https://soundcloud.com/jaimemf/youtube-dl-test-video-a-y-baw/s-8Pjrp"
    );
    assert_eq!(res.extra_metadata["private"], true);
    // Mesmo bitrate (128 kbps, lido do endereço `.128.mp3`): o arquivo direto vem primeiro.
    let best = &res.formats[0];
    assert_eq!(best.protocol, Protocol::Direct);
    assert_eq!(best.ext, "mp3");
    assert_eq!(best.acodec.as_deref(), Some("mp3"));
    assert_eq!(best.bitrate.unwrap().as_bps(), 128_000);
    assert!(best
        .url
        .as_ref()
        .unwrap()
        .as_str()
        .starts_with("https://cf-media.sndcdn.com/"));
    assert_eq!(res.formats[1].protocol, Protocol::Hls);
}

#[test]
fn test_soundcloud_go_plus_preview_is_refused() {
    // Real: faixa Go+ ("bad guy"), só amostra de 30 s (`snipped`, `/preview/`).
    let err = SoundCloudExtractor::stream_candidates(&hydrated("track_snip_page.html", "sound"))
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("Go+") && m.contains("amostra")),
        "{err:?}"
    );
    assert_eq!(err.to_savor_error().category, ErrorCategory::Auth);
}

#[test]
fn test_soundcloud_geo_blocked_is_refused() {
    // Real: `policy: BLOCK` e nenhum formato (medido do Brasil).
    let err = SoundCloudExtractor::stream_candidates(&hydrated("track_block_page.html", "sound"))
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.to_string(), "SOUNDCLOUD_GEO_BLOCKED");
}

#[test]
fn test_soundcloud_synthetic_drm_is_refused() {
    // Sintético: os formatos da faixa pública trocados por HLS cifrado com DRM (ctr/cbc).
    let mut sound = hydrated("track_public_page.html", "sound");
    for t in sound["media"]["transcodings"].as_array_mut().unwrap() {
        t["format"]["protocol"] = serde_json::json!("ctr-encrypted-hls");
    }
    let err = SoundCloudExtractor::stream_candidates(&sound).unwrap_err();
    assert!(matches!(err, ExtractError::DrmProtected(_)), "{err:?}");
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);

    // Sintético: um formato com DRM e outro livre → baixa o livre.
    let mut mixed = hydrated("track_public_page.html", "sound");
    mixed["media"]["transcodings"][1]["format"]["protocol"] =
        serde_json::json!("cbc-encrypted-hls");
    let ok = SoundCloudExtractor::stream_candidates(&mixed).unwrap();
    assert_eq!(ok.len(), 1);
    assert_eq!(ok[0].preset, "aac_160k");
}

#[test]
fn test_soundcloud_synthetic_better_hls_drops_progressive() {
    // Sintético: MP3 progressivo 128k + AAC HLS 160k. O motor escolhe arquivo direto antes de
    // HLS; o extrator tira o progressivo pior para o melhor ser baixado.
    let sound = hydrated("track_public_page.html", "sound");
    let mut c = SoundCloudExtractor::stream_candidates(&sound).unwrap();
    let mp3 = StreamCandidate {
        api_url: "https://api-v2.soundcloud.com/media/x/progressive".to_string(),
        preset: "mp3_1_0".to_string(),
        hls: false,
        mime_type: Some("audio/mpeg".to_string()),
        premium: false,
    };
    c.truncate(1);
    let res = SoundCloudExtractor::new()
        .parse_track(
            &sound,
            &[
                (
                    mp3,
                    media_of("track_private_stream_mp3_0_0_progressive.json"),
                ),
                (
                    c[0].clone(),
                    media_of("track_public_stream_aac_160k_hls.json"),
                ),
            ],
        )
        .unwrap();
    assert_eq!(res.formats.len(), 1);
    assert_eq!(res.formats[0].protocol, Protocol::Hls);
}

#[test]
fn test_soundcloud_stream_json_only_accepts_soundcloud_cdn() {
    assert!(SoundCloudExtractor::media_url_from_stream_json(
        br#"{"url":"https://evil.example.com/a.mp3"}"#
    )
    .is_none());
    assert!(SoundCloudExtractor::media_url_from_stream_json(
        br#"{"url":"http://cf-media.sndcdn.com/a.mp3"}"#
    )
    .is_none());
    assert!(SoundCloudExtractor::media_url_from_stream_json(b"nao e json").is_none());
}

#[test]
fn test_soundcloud_public_set_skips_go_plus_tracks() {
    // Real: EP com 6 faixas; 3 são Go+ (SNIP) e 1 veio só como id (completada pela API).
    let playlist = hydrated("set_public_page.html", "playlist");
    assert_eq!(
        SoundCloudExtractor::playlist_stub_ids(&playlist),
        vec![47127631]
    );
    let extra: Vec<serde_json::Value> =
        serde_json::from_str(&load("set_public_tracks_ids.json")).unwrap();
    let res = SoundCloudExtractor::new()
        .parse_playlist(&playlist, &extra)
        .unwrap();
    assert_eq!(res.kind, MediaKind::Playlist);
    assert_eq!(res.identity.content_id.as_str(), "set_2284613");
    assert_eq!(res.title, "The Royal Concept EP");
    assert_eq!(
        res.canonical_url.as_str(),
        "https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep"
    );
    let urls: Vec<_> = res
        .children
        .iter()
        .map(|c| c.canonical_url.as_str())
        .collect();
    assert_eq!(
        urls,
        [
            "https://soundcloud.com/the-concept-band/gimme-twice-mastered",
            "https://soundcloud.com/the-concept-band/the-concept-d-d-dance",
            "https://soundcloud.com/the-concept-band/knocked-up-mastered",
        ]
    );
    assert!(res
        .children
        .iter()
        .all(|c| c.kind == MediaKind::Audio && c.formats.is_empty()));
    assert_eq!(res.children[2].collection.as_ref().unwrap().index, Some(6));
    let note = res.extra_metadata[PLAYLIST_INCOMPLETE_KEY]
        .as_str()
        .unwrap();
    assert!(note.contains("3 faixa(s)"), "{note}");

    // Sem a resposta da API, a faixa só com id fica de fora e o aviso diz isso.
    let partial = SoundCloudExtractor::new()
        .parse_playlist(&playlist, &[])
        .unwrap();
    assert_eq!(partial.children.len(), 2);
    assert!(partial.extra_metadata[PLAYLIST_INCOMPLETE_KEY]
        .as_str()
        .unwrap()
        .contains("sem endereço"));
}

#[test]
fn test_soundcloud_synthetic_set_all_go_plus_is_auth_required() {
    // Sintético: todas as faixas do EP marcadas SNIP.
    let mut playlist = hydrated("set_public_page.html", "playlist");
    for t in playlist["tracks"].as_array_mut().unwrap() {
        t["policy"] = serde_json::json!("SNIP");
    }
    let err = SoundCloudExtractor::new()
        .parse_playlist(&playlist, &[])
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(_)),
        "{err:?}"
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

/// Responde pelo primeiro prefixo que casar; o que não estiver no mapa volta 404.
struct FakeSoundCloud {
    routes: Vec<(String, ExtractorHttpResponse)>,
    requests: Mutex<Vec<Recorded>>,
}

impl FakeSoundCloud {
    fn new(routes: Vec<(&str, ExtractorHttpResponse)>) -> Self {
        Self {
            routes: routes
                .into_iter()
                .map(|(p, r)| (p.to_string(), r))
                .collect(),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }

    /// Faixa pública: página + 2 respostas da API.
    fn public() -> Self {
        Self::new(vec![
            (PUBLIC_PAGE, ok_text("track_public_page.html")),
            (
                "https://api-v2.soundcloud.com/media/soundcloud:tracks:583011102/0befa87d",
                ok_text("track_public_stream_aac_160k_hls.json"),
            ),
            (
                "https://api-v2.soundcloud.com/media/soundcloud:tracks:583011102/",
                ok_text("track_public_stream_aac_96k_hls.json"),
            ),
        ])
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FakeSoundCloud {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        self.requests.lock().unwrap().push(Recorded {
            url: request.url.clone(),
            headers: request.headers.clone(),
        });
        let found = self
            .routes
            .iter()
            .find(|(prefix, _)| request.url.starts_with(prefix.as_str()))
            .map(|(_, r)| {
                let mut r = r.clone();
                if r.final_url.is_empty() {
                    r.final_url = request.url.clone();
                }
                r
            });
        Ok(found.unwrap_or_else(|| response(404, b"", &[])))
    }
}

struct NoCookies;

impl ExtractorCookieStore for NoCookies {
    fn cookie_header_for_url(&self, _url: &str) -> Option<String> {
        None
    }
}

fn response(status: u16, body: &[u8], headers: &[(&str, &str)]) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        status_code: status,
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
            .collect(),
        body: body.to_vec(),
        final_url: String::new(),
    }
}

fn ok_text(file: &str) -> ExtractorHttpResponse {
    response(200, load(file).as_bytes(), &[])
}

async fn resolve_url(
    http: &dyn ExtractorHttpClient,
    raw: &str,
) -> Result<ResolvedResource, ExtractError> {
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies: &NoCookies,
        ..ExtractContext::default()
    };
    SoundCloudExtractor::new()
        .resolve(ctx, CanonicalUrl::parse(raw).unwrap())
        .await
}

#[tokio::test]
async fn test_soundcloud_resolve_reads_page_then_api() {
    let http = FakeSoundCloud::public();
    let res = resolve_url(&http, PUBLIC_PAGE).await.unwrap();
    assert_eq!(res.formats[0].format_id, "hls-aac_160k");
    let requests = http.requests();
    assert_eq!(requests.len(), 3, "página + 2 formatos na API");
    assert_eq!(requests[0].url, PUBLIC_PAGE);
    for req in &requests[1..] {
        assert!(req
            .url
            .starts_with("https://api-v2.soundcloud.com/media/soundcloud:tracks:583011102/"));
        assert!(req.url.contains(&format!("client_id={FAKE_CLIENT_ID}")));
    }
    for req in &requests {
        assert_eq!(
            req.headers.get("user-agent").map(String::as_str),
            Some("Savor/1.0")
        );
        assert!(!req.headers.contains_key("cookie"));
        assert!(!req.headers.contains_key("authorization"));
    }
}

#[tokio::test]
async fn test_soundcloud_resolve_mobile_host_uses_main_page() {
    let http = FakeSoundCloud::public();
    resolve_url(
        &http,
        "https://m.soundcloud.com/giovannisarani/mezzo-valzer?si=abc&utm_source=clipboard",
    )
    .await
    .unwrap();
    assert_eq!(http.requests()[0].url, PUBLIC_PAGE);
}

#[tokio::test]
async fn test_soundcloud_resolve_short_link_follows_redirect() {
    // O link curto responde 302 para a faixa com parâmetros de rastreio (medido em 30/11/2026).
    let mut redirect = response(200, b"", &[]);
    redirect.final_url = format!("{PUBLIC_PAGE}?utm_source=clipboard&si=f3a4641d");
    let mut routes = FakeSoundCloud::public().routes;
    routes.insert(0, ("https://on.soundcloud.com/".to_string(), redirect));
    let http = FakeSoundCloud {
        routes,
        requests: Mutex::new(Vec::new()),
    };
    let res = resolve_url(&http, "https://on.soundcloud.com/ZCm4qxzd344ik8HxZT")
        .await
        .unwrap();
    assert_eq!(res.canonical_url.as_str(), PUBLIC_PAGE);
    let requests = http.requests();
    assert_eq!(
        requests[0].url,
        "https://on.soundcloud.com/ZCm4qxzd344ik8HxZT"
    );
    assert_eq!(
        requests[1].url, PUBLIC_PAGE,
        "sem os parâmetros de rastreio"
    );
}

#[tokio::test]
async fn test_soundcloud_short_link_outside_site_is_refused() {
    let mut redirect = response(200, b"", &[]);
    redirect.final_url = "https://example.com/golpe?token=segredo".to_string();
    let http = FakeSoundCloud::new(vec![("https://on.soundcloud.com/", redirect)]);
    let err = resolve_url(&http, "https://on.soundcloud.com/AbCdEf123")
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("fora do site") && !m.contains("segredo")),
        "{err:?}"
    );
    assert_eq!(http.requests().len(), 1);
}

#[tokio::test]
async fn test_soundcloud_refused_routes_make_no_request() {
    for raw in [
        "https://soundcloud.com/giovannisarani",
        "https://soundcloud.com/giovannisarani/likes",
        "https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep/s-AbC12",
    ] {
        let http = FakeSoundCloud::public();
        let err = resolve_url(&http, raw).await.unwrap_err();
        assert!(
            matches!(err, ExtractError::UnsupportedUrl(ref m) if m.contains("ainda não suportado")),
            "{raw}: {err:?}"
        );
        assert_eq!(err.to_savor_error().category, ErrorCategory::Unsupported);
        assert!(http.requests().is_empty(), "{raw}");
    }
}

#[tokio::test]
async fn test_soundcloud_resolve_public_set() {
    let http = FakeSoundCloud::new(vec![
        (
            "https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep",
            ok_text("set_public_page.html"),
        ),
        (
            "https://api-v2.soundcloud.com/tracks?ids=47127631&client_id=",
            ok_text("set_public_tracks_ids.json"),
        ),
    ]);
    let res = resolve_url(
        &http,
        "https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep",
    )
    .await
    .unwrap();
    assert_eq!(res.kind, MediaKind::Playlist);
    assert_eq!(res.children.len(), 3);
    assert_eq!(http.requests().len(), 2, "página + 1 pedido de ids");
}

#[tokio::test]
async fn test_soundcloud_go_plus_page_makes_no_api_request() {
    let http = FakeSoundCloud::new(vec![(
        "https://soundcloud.com/billieeilish/bad-guy",
        ok_text("track_snip_page.html"),
    )]);
    let err = resolve_url(&http, "https://soundcloud.com/billieeilish/bad-guy")
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::AuthenticationRequired(_)));
    assert_eq!(http.requests().len(), 1);
}

#[tokio::test]
async fn test_soundcloud_missing_track_page_is_not_found() {
    // Real: o SoundCloud responde 200 para faixa inexistente, sem `sound` no __sc_hydration.
    let http = FakeSoundCloud::new(vec![(
        "https://soundcloud.com/giovannisarani/nao-existe",
        ok_text("not_found_page.html"),
    )]);
    let err = resolve_url(&http, "https://soundcloud.com/giovannisarani/nao-existe")
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não encontrad")),
        "{err:?}"
    );
    assert_eq!(err.to_savor_error().category, ErrorCategory::Extract);
}

#[tokio::test]
async fn test_soundcloud_api_without_formats_fails() {
    // Página real, mas a API responde 404 para todos os formatos.
    let http = FakeSoundCloud::new(vec![(PUBLIC_PAGE, ok_text("track_public_page.html"))]);
    let err = resolve_url(&http, PUBLIC_PAGE).await.unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
    assert_eq!(http.requests().len(), 3);
}

// ============================================================================
// S0193 — cookies (escopo e nova tentativa sem login)
// ============================================================================
//
// Medido em 30/11/2026 com valores inventados: a página e a API ignoram o cookie; a API
// responde 401 ao `Authorization: OAuth` inventado. Os casos de recusa da página com cookie
// (403, ida para o login) são sintéticos.

const FAKE_TOKEN: &str = "2-999999-inventadoS0193naoVazar";
const FAKE_ANON: &str = "inventado_anon_s0193_nao_vazar";
/// Chave do aviso de cookie não aceito (a mesma que a CLI mostra).
const WARNING_KEY: &str = savor_extractors::soundcloud::COOKIES_EXPIRED_WARNING_KEY;

/// Cookie Netscape de `.soundcloud.com`: vale para a página e para a API (o extrator decide o
/// que vai em cada pedido). Fora do SoundCloud, nada.
struct SoundCloudCookies(String);

impl ExtractorCookieStore for SoundCloudCookies {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        let host = CanonicalUrl::parse(url)
            .ok()?
            .as_url()
            .host_str()?
            .to_string();
        (host == "soundcloud.com" || host.ends_with(".soundcloud.com")).then(|| self.0.clone())
    }
}

fn fake_cookies() -> SoundCloudCookies {
    SoundCloudCookies(format!(
        "oauth_token={FAKE_TOKEN}; sc_anonymous_id={FAKE_ANON}"
    ))
}

async fn resolve_with(
    http: &dyn ExtractorHttpClient,
    cookies: &dyn ExtractorCookieStore,
    raw: &str,
) -> Result<ResolvedResource, ExtractError> {
    let ctx = ExtractContext {
        user_agent: Some("Savor/1.0"),
        http,
        cookies,
        ..ExtractContext::default()
    };
    SoundCloudExtractor::new()
        .resolve(ctx, CanonicalUrl::parse(raw).unwrap())
        .await
}

/// Cliente que recusa conforme a credencial: a API com `authorization` (token recusado) e/ou a
/// página com `cookie` (sintético).
struct Refusing {
    inner: FakeSoundCloud,
    api_with_token: Option<u16>,
    page_with_cookie: Option<ExtractorHttpResponse>,
    page_always: Option<ExtractorHttpResponse>,
}

impl Refusing {
    fn new(inner: FakeSoundCloud) -> Self {
        Self {
            inner,
            api_with_token: None,
            page_with_cookie: None,
            page_always: None,
        }
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for Refusing {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        let is_api = request.url.starts_with("https://api-v2.soundcloud.com/");
        let is_page = request.url.starts_with("https://soundcloud.com/");
        let canned = if is_api && request.headers.contains_key("authorization") {
            self.api_with_token.map(|s| response(s, b"", &[]))
        } else if is_page && self.page_always.is_some() {
            self.page_always.clone()
        } else if is_page && request.headers.contains_key("cookie") {
            self.page_with_cookie.clone()
        } else {
            None
        };
        match canned {
            Some(mut r) => {
                self.inner.requests.lock().unwrap().push(Recorded {
                    url: request.url.clone(),
                    headers: request.headers.clone(),
                });
                if r.final_url.is_empty() {
                    r.final_url = request.url;
                }
                Ok(r)
            }
            None => self.inner.get(request).await,
        }
    }
}

fn assert_no_secret(res: &ResolvedResource) {
    let json = serde_json::to_string(res).unwrap();
    for secret in [FAKE_TOKEN, FAKE_ANON, FAKE_CLIENT_ID] {
        assert!(!json.contains(secret), "segredo no recurso: {secret}");
    }
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
}

#[tokio::test]
async fn test_soundcloud_cookie_only_on_page_and_token_only_on_api() {
    let http = FakeSoundCloud::public();
    let res = resolve_with(&http, &fake_cookies(), PUBLIC_PAGE)
        .await
        .unwrap();
    assert!(res.extra_metadata.get(WARNING_KEY).is_none());
    assert_no_secret(&res);
    let requests = http.requests();
    assert_eq!(requests.len(), 3);
    let page = &requests[0];
    assert_eq!(page.url, PUBLIC_PAGE);
    assert!(page.headers["cookie"].contains(FAKE_TOKEN));
    assert!(!page.headers.contains_key("authorization"));
    for api in &requests[1..] {
        assert_eq!(api.headers["authorization"], format!("OAuth {FAKE_TOKEN}"));
        assert!(
            !api.headers.contains_key("cookie"),
            "cookie nunca vai à API"
        );
        assert!(!api.url.contains(FAKE_TOKEN));
    }
}

#[test]
fn test_soundcloud_warning_key_is_the_one_the_cli_prints() {
    assert_eq!(WARNING_KEY, "cookies_expired_warning");
    assert_eq!(
        WARNING_KEY,
        savor_extractors::instagram::COOKIES_EXPIRED_WARNING_KEY
    );
}

#[tokio::test]
async fn test_soundcloud_rejected_token_retries_once_without_login() {
    // Medido: a API responde 401 ao token inventado.
    let mut http = Refusing::new(FakeSoundCloud::public());
    http.api_with_token = Some(401);
    let res = resolve_with(&http, &fake_cookies(), PUBLIC_PAGE)
        .await
        .unwrap();
    let warning = res.extra_metadata[WARNING_KEY].as_str().unwrap();
    assert!(warning.contains("sem login"), "{warning}");
    assert_eq!(res.formats[0].format_id, "hls-aac_160k");
    assert_no_secret(&res);
    let requests = http.inner.requests();
    // 1ª rodada: página (com cookie) + API recusada; 2ª: página + 2 formatos, sem credencial.
    assert_eq!(requests.len(), 5, "{requests:?}");
    assert_eq!(requests.iter().filter(|r| r.url == PUBLIC_PAGE).count(), 2);
    for r in &requests[2..] {
        assert!(!r.headers.contains_key("cookie"));
        assert!(!r.headers.contains_key("authorization"));
    }
}

#[tokio::test]
async fn test_soundcloud_rejected_token_on_set_retries_once() {
    let inner = FakeSoundCloud::new(vec![
        (
            "https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep",
            ok_text("set_public_page.html"),
        ),
        (
            "https://api-v2.soundcloud.com/tracks?ids=",
            ok_text("set_public_tracks_ids.json"),
        ),
    ]);
    let mut http = Refusing::new(inner);
    http.api_with_token = Some(403);
    let res = resolve_with(
        &http,
        &fake_cookies(),
        "https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep",
    )
    .await
    .unwrap();
    assert_eq!(res.children.len(), 3);
    assert!(res.extra_metadata.get(WARNING_KEY).is_some());
    assert_eq!(http.inner.requests().len(), 4);
}

#[tokio::test]
async fn test_soundcloud_page_refused_with_cookies_retries_once() {
    // Sintético: a página recusa (403) só quando leva o cookie.
    for refusal in [response(403, b"Forbidden", &[]), response(401, b"", &[]), {
        // Ida para a página de login.
        let mut r = response(200, b"<html>login</html>", &[]);
        r.final_url = "https://soundcloud.com/signin?redirect_url=%2Fgiovannisarani".to_string();
        r
    }] {
        let mut http = Refusing::new(FakeSoundCloud::public());
        http.page_with_cookie = Some(refusal);
        let res = resolve_with(&http, &fake_cookies(), PUBLIC_PAGE)
            .await
            .unwrap();
        assert!(res.extra_metadata.get(WARNING_KEY).is_some());
        let requests = http.inner.requests();
        assert_eq!(requests.iter().filter(|r| r.url == PUBLIC_PAGE).count(), 2);
        // A API só é chamada na 2ª rodada, sem token.
        assert!(requests
            .iter()
            .filter(|r| r.url.starts_with("https://api-v2"))
            .all(|r| !r.headers.contains_key("authorization")));
    }
}

#[tokio::test]
async fn test_soundcloud_refused_with_and_without_cookies_is_code_4() {
    let mut http = Refusing::new(FakeSoundCloud::public());
    http.page_always = Some(response(403, b"", &[]));
    let err = resolve_with(&http, &fake_cookies(), PUBLIC_PAGE)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("cookies.txt")),
        "{err:?}"
    );
    let text = format!("{err:?} {err}");
    assert!(!text.contains(FAKE_TOKEN) && !text.contains(FAKE_ANON));
    assert_eq!(err.to_savor_error().category, ErrorCategory::Auth);
    assert_eq!(
        http.inner.requests().len(),
        2,
        "no máximo 2 rodadas, sem laço"
    );
}

#[tokio::test]
async fn test_soundcloud_page_refused_without_cookies_has_no_retry() {
    let mut http = Refusing::new(FakeSoundCloud::public());
    http.page_always = Some(response(403, b"", &[]));
    let err = resolve_url(&http, PUBLIC_PAGE).await.unwrap_err();
    assert!(matches!(err, ExtractError::AuthenticationRequired(ref m) if m.contains("403")));
    assert_eq!(http.inner.requests().len(), 1);
}

#[tokio::test]
async fn test_soundcloud_short_link_never_gets_credentials() {
    let mut redirect = response(200, b"", &[]);
    redirect.final_url = PUBLIC_PAGE.to_string();
    let mut routes = FakeSoundCloud::public().routes;
    routes.insert(0, ("https://on.soundcloud.com/".to_string(), redirect));
    let http = FakeSoundCloud {
        routes,
        requests: Mutex::new(Vec::new()),
    };
    resolve_with(
        &http,
        &fake_cookies(),
        "https://on.soundcloud.com/ZCm4qxzd344ik8HxZT",
    )
    .await
    .unwrap();
    let short = &http.requests()[0];
    assert!(short.url.starts_with("https://on.soundcloud.com/"));
    assert!(!short.headers.contains_key("cookie"));
    assert!(!short.headers.contains_key("authorization"));
}

#[tokio::test]
async fn test_soundcloud_unsafe_oauth_token_is_not_sent() {
    for bad in [
        "oauth_token=curto",
        "oauth_token=tem espaco e mais texto",
        "oauth_token=abc12345\r\nX-Evil: 1",
    ] {
        let http = FakeSoundCloud::public();
        resolve_with(&http, &SoundCloudCookies(bad.to_string()), PUBLIC_PAGE)
            .await
            .unwrap();
        assert!(
            http.requests()
                .iter()
                .all(|r| !r.headers.contains_key("authorization")),
            "{bad:?}"
        );
    }
}

// ============================================================================
// S0193 — matriz de erros (sem rede)
// ============================================================================

fn page_only(page: ExtractorHttpResponse) -> FakeSoundCloud {
    FakeSoundCloud::new(vec![(PUBLIC_PAGE, page)])
}

#[tokio::test]
async fn test_soundcloud_page_error_matrix() {
    // 404 e outro 4xx
    let http = page_only(response(404, b"", &[]));
    let err = resolve_url(&http, PUBLIC_PAGE).await.unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("não encontrad")));
    let http = page_only(response(410, b"", &[]));
    let err = resolve_url(&http, PUBLIC_PAGE).await.unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("410")));

    // 5xx
    for status in [500, 502, 503] {
        let http = page_only(response(status, b"", &[]));
        let err = resolve_url(&http, PUBLIC_PAGE)
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(err.code.to_string(), "SOUNDCLOUD_SERVER_ERROR");
        assert_eq!(err.category, ErrorCategory::Network);
        assert_eq!(http.requests().len(), 1);
    }

    // Corpo vazio e bloco quebrado
    for body in [
        &b""[..],
        b"<script>window.__sc_hydration = [{\"hydratable\":</script>",
    ] {
        let http = page_only(response(200, body, &[]));
        let err = resolve_url(&http, PUBLIC_PAGE).await.unwrap_err();
        assert!(
            matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("__sc_hydration")),
            "{err:?}"
        );
    }

    // Página sem apiClient
    let http = page_only(response(
        200,
        br#"<script>window.__sc_hydration = [{"hydratable":"sound","data":{"id":1}}];</script>"#,
        &[],
    ));
    let err = resolve_url(&http, PUBLIC_PAGE).await.unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(ref m) if m.contains("apiClient")));
}

#[tokio::test]
async fn test_soundcloud_rate_limit_without_loop() {
    // Página 429: segundos, data HTTP e valor hostil (não repetido).
    for (value, expect) in [
        ("30", Some("30 segundos")),
        (
            "Wed, 02 Dec 2026 07:28:00 GMT",
            Some("Wed, 02 Dec 2026 07:28:00 GMT"),
        ),
        ("<script>alert(1)</script>", None),
    ] {
        let http = page_only(response(429, b"", &[("Retry-After", value)]));
        let err = resolve_url(&http, PUBLIC_PAGE)
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(err.code.to_string(), "SOUNDCLOUD_RATE_LIMITED");
        assert_eq!(err.category, ErrorCategory::RateLimit);
        match expect {
            Some(text) => assert!(err.user_message.contains(text), "{}", err.user_message),
            None => assert!(!err.user_message.contains("script")),
        }
        assert_eq!(http.requests().len(), 1, "sem nova tentativa");
    }

    // API 429: um pedido à página + um à API, e para.
    let http = FakeSoundCloud::new(vec![
        (PUBLIC_PAGE, ok_text("track_public_page.html")),
        (
            "https://api-v2.soundcloud.com/",
            response(429, b"", &[("Retry-After", "60")]),
        ),
    ]);
    let err = resolve_url(&http, PUBLIC_PAGE)
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.to_string(), "SOUNDCLOUD_RATE_LIMITED");
    assert!(err.user_message.contains("60 segundos"));
    assert_eq!(http.requests().len(), 2);

    // Link curto 429.
    let http = FakeSoundCloud::new(vec![(
        "https://on.soundcloud.com/",
        response(429, b"", &[]),
    )]);
    let err = resolve_url(&http, "https://on.soundcloud.com/AbCdEf123")
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.category, ErrorCategory::RateLimit);
}

#[tokio::test]
async fn test_soundcloud_api_error_matrix() {
    let api = |r: ExtractorHttpResponse| {
        FakeSoundCloud::new(vec![
            (PUBLIC_PAGE, ok_text("track_public_page.html")),
            ("https://api-v2.soundcloud.com/", r),
        ])
    };
    // 401/403 sem login: o client_id foi recusado; sem nova tentativa.
    for status in [401, 403] {
        let http = api(response(status, b"", &[]));
        let err = resolve_url(&http, PUBLIC_PAGE)
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(err.code.to_string(), "SOUNDCLOUD_API_REFUSED");
        assert_eq!(http.requests().len(), 2);
    }
    // 5xx
    let http = api(response(503, b"", &[]));
    let err = resolve_url(&http, PUBLIC_PAGE)
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.to_string(), "SOUNDCLOUD_SERVER_ERROR");
    // 200 que não é JSON, ou JSON com endereço fora do CDN: nenhum formato.
    for body in [&b"<html>"[..], br#"{"url":"https://example.com/a.mp3"}"#] {
        let http = api(response(200, body, &[]));
        let err = resolve_url(&http, PUBLIC_PAGE).await.unwrap_err();
        assert!(matches!(err, ExtractError::ExtractionFailed(_)), "{err:?}");
    }
    // Set: /tracks?ids com 500.
    let http = FakeSoundCloud::new(vec![
        (
            "https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep",
            ok_text("set_public_page.html"),
        ),
        (
            "https://api-v2.soundcloud.com/tracks",
            response(500, b"", &[]),
        ),
    ]);
    let err = resolve_url(
        &http,
        "https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep",
    )
    .await
    .unwrap_err()
    .to_savor_error();
    assert_eq!(err.code.to_string(), "SOUNDCLOUD_SERVER_ERROR");
}

#[tokio::test]
async fn test_soundcloud_drm_and_geo_block_through_resolve() {
    // DRM sintético (código 5) e bloqueio real (código 5), sem pedir a API.
    let mut sound_page = load("track_public_page.html");
    sound_page = sound_page.replace(r#""protocol":"hls""#, r#""protocol":"ctr-encrypted-hls""#);
    let http = page_only(response(200, sound_page.as_bytes(), &[]));
    let err = resolve_url(&http, PUBLIC_PAGE).await.unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);
    assert_eq!(http.requests().len(), 1);

    let http = FakeSoundCloud::new(vec![(
        "https://soundcloud.com/taylorswiftofficial/look-what-you-made-me-do",
        ok_text("track_block_page.html"),
    )]);
    let err = resolve_url(
        &http,
        "https://soundcloud.com/taylorswiftofficial/look-what-you-made-me-do",
    )
    .await
    .unwrap_err()
    .to_savor_error();
    assert_eq!(err.code.to_string(), "SOUNDCLOUD_GEO_BLOCKED");
    assert_eq!(http.requests().len(), 1);
}
