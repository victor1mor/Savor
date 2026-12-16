#![deny(unsafe_code)]
#![allow(clippy::unwrap_used)]

//! Metadados e lista principal sanitizados. Faixas MP4 e janelas HLS sintéticas.
use std::collections::VecDeque;
use std::sync::Mutex;

use savor_core::execution::select_plan_for_resource;
use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::policies::FormatPolicy;
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_domain::value_objects::Resolution;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorHttpClient, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore, RefreshRequest,
};
use savor_extractors::RumbleExtractor;

const EMBED: &str = "https://rumble.com/embed/vabc1/";
const PLAYER: &str = "https://rumble.com/embedJS/u3/?request=video&ver=2&v=vabc1";
const UHD: &str = include_str!("../../../fixtures/extractors/rumble/2160p.json");
const UHD_MP4: &str = "https://example.rumble.cloud/uhd/2160.mp4";

struct Replies(Mutex<VecDeque<ExtractorHttpResponse>>);

#[async_trait::async_trait]
impl ExtractorHttpClient for Replies {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        let reply = self.0.lock().unwrap().pop_front().unwrap();
        assert_eq!(request.url, reply.final_url);
        assert_eq!(request.headers["user-agent"], "Savor/1.0");
        assert!(!request.headers.contains_key("cookie"));
        assert!(!request.headers.contains_key("authorization"));
        if let Some(range) = reply.header("content-range") {
            assert_eq!(
                request.headers["range"],
                range.split('/').next().unwrap().replace(' ', "=")
            );
        }
        Ok(reply)
    }
}

fn response(url: &str, body: impl Into<Vec<u8>>) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        final_url: url.into(),
        status_code: 200,
        body: body.into(),
        ..Default::default()
    }
}

async fn resolve(
    replies: impl Into<VecDeque<ExtractorHttpResponse>>,
) -> Result<ResolvedResource, ExtractError> {
    resolve_url(&format!("{EMBED}?tracking=example"), replies).await
}

async fn resolve_url(
    url: &str,
    replies: impl Into<VecDeque<ExtractorHttpResponse>>,
) -> Result<ResolvedResource, ExtractError> {
    let http = Replies(Mutex::new(replies.into()));
    let result = RumbleExtractor::new()
        .resolve(
            ExtractContext {
                http: &http,
                user_agent: Some("ignorado"),
                ..Default::default()
            },
            CanonicalUrl::parse(url).unwrap(),
        )
        .await;
    assert!(http.0.into_inner().unwrap().is_empty());
    result
}

fn oembed_page(path: &str) -> (ExtractorHttpResponse, serde_json::Value) {
    let mut data: serde_json::Value = serde_json::from_str(UHD).unwrap();
    data["vid"] = u64::from_str_radix("abc1", 36).unwrap().into();
    data["a"]["pause_ads_params"]["url"] = format!("https://rumble.com/{path}").into();
    let endpoint = format!(
        "https://rumble.com/api/Media/oembed.json?url=https%3A%2F%2Frumble.com%2F{}",
        path.replace('/', "%2F")
    );
    let reply = serde_json::json!({
        "version":"1.0", "type":"video", "provider_name":"Rumble.com",
        "provider_url":"https://rumble.com/", "title":data["title"], "duration":116,
        "html":format!(r#"<iframe src="{EMBED}" width="3840" height="2160" frameborder="0" title="Exemplo" allowfullscreen></iframe>"#)
    });
    (response(&endpoint, reply.to_string()), data)
}

#[tokio::test]
async fn oembed_resolves_original_page_and_short_to_the_verified_player() {
    for path in ["v123abc-exemplo.html", "shorts/v123abc"] {
        let url = format!("https://rumble.com/{path}?tracking=example#ignored");
        let (page, video) = oembed_page(path);
        let [head, moov] = movie(UHD_MP4, 121190942, true);
        let result = resolve_url(
            &url,
            [page, response(PLAYER, video.to_string()), head, moov],
        )
        .await
        .unwrap();
        assert_eq!(result.canonical_url.as_str(), EMBED);
        assert_eq!(result.identity.content_id.as_str(), "vabc1");
        assert_eq!(
            result.formats[0].resolution,
            Some(Resolution::new(3840, 2160))
        );
    }
}

#[tokio::test]
async fn oembed_accepts_src_in_the_quoted_title() {
    let path = "v123abc-exemplo.html";
    let (mut page, mut data) = oembed_page(path);
    let mut doc: serde_json::Value = serde_json::from_slice(&page.body).unwrap();
    doc["title"] = "Exemplo de src no título".into();
    data["title"] = doc["title"].clone();
    doc["html"] =
        format!(r#"<iframe src="{EMBED}" title="Exemplo de src no título"></iframe>"#).into();
    page.body = serde_json::to_vec(&doc).unwrap();
    let [head, moov] = movie(UHD_MP4, 121190942, true);
    let result = resolve_url(
        &format!("https://rumble.com/{path}"),
        [page, response(PLAYER, data.to_string()), head, moov],
    )
    .await
    .unwrap();
    assert_eq!(result.identity.content_id.as_str(), "vabc1");
}

#[tokio::test]
async fn oembed_live_accepts_changing_duration_with_the_same_identity() {
    let path = "v123abc-live.html";
    let (mut page, source) = oembed_page(path);
    let mut live: serde_json::Value = serde_json::from_str(LIVE).unwrap();
    live["vid"] = source["vid"].clone();
    live["a"] = source["a"].clone();
    let mut doc: serde_json::Value = serde_json::from_slice(&page.body).unwrap();
    doc["title"] = live["title"].clone();
    doc["duration"] = 19.into();
    page.body = serde_json::to_vec(&doc).unwrap();
    let result = resolve_url(
        &format!("https://rumble.com/{path}"),
        [
            page,
            response(PLAYER, live.to_string()),
            response(MAIN_URL, MASTER),
            response(HIGH, MEDIA),
            segment(true),
        ],
    )
    .await
    .unwrap();
    assert_eq!(result.kind, MediaKind::LiveStream);
    assert_eq!(result.formats[0].bitrate.unwrap().as_bps(), 9011200);
}

#[tokio::test]
async fn oembed_rejects_untrusted_iframes_or_another_video_before_media() {
    let path = "v123abc-exemplo.html";
    let url = format!("https://rumble.com/{path}");
    let (page, video) = oembed_page(path);
    let doc: serde_json::Value = serde_json::from_slice(&page.body).unwrap();
    for bad in [
        r#"<iframe src="https://example.org/embed/vabc1/"></iframe>"#,
        r#"<iframe src="https://rumble.com/embed/vabc1/../vother/"></iframe>"#,
        r#"<iframe src="https://rumble.com/embed/vabc1/" src="other"></iframe>"#,
        r#"<iframe src="https://rumble.com/embed/vabc1/"></iframe><iframe></iframe>"#,
    ] {
        let mut changed = doc.clone();
        changed["html"] = bad.into();
        assert!(
            resolve_url(&url, [response(&page.final_url, changed.to_string())])
                .await
                .is_err()
        );
    }
    for field in ["/a/pause_ads_params/url", "/vid", "/duration", "/title"] {
        let mut other = video.clone();
        *other.pointer_mut(field).unwrap() = match field {
            "/vid" | "/duration" => 123.into(),
            "/title" => "Outro vídeo".into(),
            _ => "https://rumble.com/vabc1-outro.html".into(),
        };
        let err = resolve_url(&url, [page.clone(), response(PLAYER, other.to_string())])
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(err.code.as_str(), "RUMBLE_MEDIA_MISMATCH");
        assert!(!err.retryable);
    }
}

#[tokio::test]
async fn oembed_stops_at_challenge_without_falling_back_to_html() {
    let path = "shorts/v123abc";
    let (mut page, _) = oembed_page(path);
    page.status_code = 403;
    page.headers
        .insert("cf-mitigated".into(), "challenge".into());
    let err = resolve_url(&format!("https://rumble.com/{path}"), [page])
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.as_str(), "RUMBLE_ACCESS_CHALLENGE");
    assert!(!err.retryable);
}

#[tokio::test]
async fn best_mp4_keeps_2160p() {
    // Mesmo deslocamento e tamanho do moov do MP4 público. Dados de faixa sintéticos.
    let [_, tracks] = movie(UHD_MP4, 121190942, true);
    let mut moov = tracks.body;
    moov[..4].copy_from_slice(&128220u32.to_be_bytes());
    moov.extend(atom(b"free", &vec![0; 128220 - moov.len() - 8]));
    let mut head = atom(b"ftyp", &[0; 24]);
    head.extend(&moov[..4096 - 32]);
    let head = partial(UHD_MP4, 0, 121190942, head);
    let moov = partial(UHD_MP4, 32, 121190942, moov);
    let resource = resolve([response(PLAYER, UHD), head, moov]).await.unwrap();
    assert_eq!(resource.canonical_url.as_str(), EMBED);
    assert_eq!(resource.identity.content_id.as_str(), "vabc1");
    assert_eq!(resource.kind, MediaKind::Video);
    let (formats, steps) =
        select_plan_for_resource(&resource, &FormatPolicy::BestQuality, false).unwrap();
    assert!(steps.is_empty());
    assert_eq!(formats.len(), 1);
    let f = &formats[0];
    assert_eq!(f.protocol, Protocol::Direct);
    assert_eq!(f.resolution, Some(Resolution::new(3840, 2160)));
    assert_eq!(f.bitrate.unwrap().as_bps(), 8356000);
    assert_eq!(f.frame_rate.unwrap().as_f32(), 29.97);
    assert_eq!(f.byte_count.unwrap().as_u64(), 121190942);
    assert_eq!(f.url.as_ref().unwrap().as_str(), UHD_MP4);
    assert!(f.redacted().url.is_none());
}

fn partial(url: &str, start: u64, size: u64, body: Vec<u8>) -> ExtractorHttpResponse {
    let mut r = response(url, body);
    r.status_code = 206;
    r.headers.insert(
        "content-range".into(),
        format!("bytes {start}-{}/{size}", start + r.body.len() as u64 - 1),
    );
    r
}

// Estrutura sintética das caixas necessárias à identificação das faixas.
fn atom(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    [
        ((data.len() + 8) as u32).to_be_bytes().as_slice(),
        name,
        data,
    ]
    .concat()
}

fn movie(url: &str, size: u64, audio: bool) -> [ExtractorHttpResponse; 2] {
    let track = |handler: &[u8]| {
        atom(
            b"trak",
            &atom(b"mdia", &atom(b"hdlr", &[&[0; 8][..], handler].concat())),
        )
    };
    let mut tracks = track(b"vide");
    if audio {
        tracks.extend(track(b"soun"));
    }
    let moov = atom(b"moov", &tracks);
    let start = size - moov.len() as u64;
    let mut head = atom(b"ftyp", b"isom");
    head.extend(((start - head.len() as u64) as u32).to_be_bytes());
    head.extend(b"mdat");
    head.resize(4096, 0);
    [partial(url, 0, size, head), partial(url, start, size, moov)]
}

#[tokio::test]
async fn rejects_silent_mp4_without_falling_back() {
    let [head, moov] = movie(UHD_MP4, 121190942, false);
    let err = resolve([response(PLAYER, UHD), head, moov])
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Format);
}

#[tokio::test]
async fn explicit_restrictions_stop_before_media() {
    for (field, category) in [
        ("private", ErrorCategory::Auth),
        ("requires_login", ErrorCategory::Auth),
        ("drm", ErrorCategory::Drm),
        ("deleted", ErrorCategory::Extract),
    ] {
        let mut data: serde_json::Value = serde_json::from_str(UHD).unwrap();
        data[field] = true.into();
        let err = resolve([response(PLAYER, data.to_string())])
            .await
            .unwrap_err();
        assert_eq!(err.to_savor_error().category, category);
    }
}

const LIVE: &str = include_str!("../../../fixtures/extractors/rumble/live.json");
const MASTER: &str = include_str!("../../../fixtures/extractors/rumble/master.m3u8");
const MAIN_URL: &str = "https://rumble.com/example/live/master.m3u8";
const HIGH: &str = "https://example.rumble.cloud/live/1080-high.m3u8";
const MEDIA: &str =
    "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:41\n#EXTINF:2,\npart.ts\n";

#[tokio::test]
async fn live_uses_highest_manifest_bandwidth_even_when_last() {
    let mut pairs: Vec<_> = MASTER
        .lines()
        .skip(2)
        .collect::<Vec<_>>()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| p.join("\n"))
        .collect();
    pairs.reverse();
    let reversed = format!("#EXTM3U\n#EXT-X-VERSION:3\n{}\n", pairs.join("\n"));
    for master in [MASTER, &reversed] {
        let resource = resolve([
            response(PLAYER, LIVE),
            response(MAIN_URL, master),
            response(HIGH, MEDIA),
            segment(true),
        ])
        .await
        .unwrap();
        assert_eq!(resource.kind, MediaKind::LiveStream);
        let (formats, steps) =
            select_plan_for_resource(&resource, &FormatPolicy::BestQuality, false).unwrap();
        assert!(steps.is_empty());
        assert_eq!(formats.len(), 1);
        let f = &formats[0];
        assert_eq!(f.protocol, Protocol::Hls);
        assert_eq!(f.resolution, Some(Resolution::new(1920, 1080)));
        assert_eq!(f.bitrate.unwrap().as_bps(), 9011200);
        assert!(f.frame_rate.is_none());
        assert_eq!(f.url.as_ref().unwrap().as_str(), HIGH);
        assert!(f.redacted().url.is_none());
        assert_eq!(f.acodec.as_deref(), Some("aac"));
        assert_eq!(f.vcodec.as_deref(), Some("h264"));
    }
}

#[tokio::test]
async fn http_failure_does_not_disclose_endpoint() {
    struct Failure;
    #[async_trait::async_trait]
    impl ExtractorHttpClient for Failure {
        async fn get(
            &self,
            request: ExtractorHttpRequest,
        ) -> Result<ExtractorHttpResponse, ExtractError> {
            Err(savor_domain::errors::SavorError::network("HTTP_TRANSPORT", request.url).into())
        }
    }
    let error = RumbleExtractor::new()
        .resolve(
            ExtractContext {
                http: &Failure,
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(EMBED).unwrap(),
        )
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(error.category, ErrorCategory::Network);
    assert!(!error.to_string().contains("rumble.com"));
}

// PMTs de dois fluxos curtos gerados localmente com FFmpeg, com e sem AAC.
fn segment(audio: bool) -> ExtractorHttpResponse {
    let mut ts = vec![0xff; 1880];
    for p in ts.as_chunks_mut::<188>().0 {
        p[..4].copy_from_slice(&[0x47, 0x1f, 0xff, 0x10]);
    }
    let pmt: &[u8] = if audio {
        b"\x47\x50\x00\x10\x00\x02\xb0\x17\x00\x01\xc1\x00\x00\xe1\x00\xf0\x00\x1b\xe1\x00\xf0\x00\x0f\xe1\x01\xf0\x00\x2f\x44\xb9\x9b"
    } else {
        b"\x47\x50\x00\x10\x00\x02\xb0\x12\x00\x01\xc1\x00\x00\xe1\x00\xf0\x00\x1b\xe1\x00\xf0\x00\x15\xbd\x4d\x56"
    };
    ts[376..376 + pmt.len()].copy_from_slice(pmt);
    partial("https://example.rumble.cloud/live/part.ts", 0, 1234567, ts)
}

#[tokio::test]
async fn muxed_live_needs_a_declared_audio_track() {
    let err = resolve([
        response(PLAYER, LIVE),
        response(MAIN_URL, MASTER),
        response(HIGH, MEDIA),
        segment(false),
    ])
    .await
    .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Format);
}

#[tokio::test]
async fn refresh_requires_same_video_and_quality() {
    let original = include_str!("../../../fixtures/extractors/rumble/public.json");
    let best = "https://example.rumble.cloud/video/720.mp4";
    let [head, moov] = movie(best, 57283801, true);
    let resource = resolve([response(PLAYER, original), head, moov])
        .await
        .unwrap();
    let f = &resource.formats[0];
    assert_eq!(f.url.as_ref().unwrap().as_str(), best);
    let request = RefreshRequest::new(
        resource.identity.clone(),
        f.url.clone().unwrap(),
        f.format_id.clone(),
    );
    let next = "https://example.rumble.cloud/video/new.mp4";
    for changed in ["none", "bitrate", "vid"] {
        let mut json: serde_json::Value = serde_json::from_str(original).unwrap();
        json["ua"]["mp4"]["720"]["url"] = next.into();
        if changed == "vid" {
            json["vid"] = 123.into();
        } else if changed == "bitrate" {
            json["ua"]["mp4"]["720"]["meta"]["bitrate"] = 1500.into();
        }
        let [head, moov] = movie(next, 57283801, true);
        let http = Replies(Mutex::new(
            [response(PLAYER, json.to_string()), head, moov].into(),
        ));
        let ctx = ExtractContext {
            http: &http,
            ..Default::default()
        };
        let result = RumbleExtractor::new()
            .refresh_media_url(ctx, request.clone())
            .await;
        if changed != "none" {
            assert!(result.is_err());
        } else {
            assert_eq!(result.unwrap().media_url.as_str(), next);
        }
    }
}

#[tokio::test]
async fn verification_challenge_stops_before_parsing_or_retrying() {
    for status in [403, 200] {
        let mut reply = response(PLAYER, UHD);
        reply.status_code = status;
        reply
            .headers
            .insert("cf-mitigated".into(), "challenge".into());
        let err = resolve([reply]).await.unwrap_err().to_savor_error();
        assert_eq!(err.code.as_str(), "RUMBLE_ACCESS_CHALLENGE");
        assert_eq!(err.category, ErrorCategory::Extract);
        assert!(!err.retryable);
    }
}

#[tokio::test]
async fn public_access_errors_are_distinct_and_do_not_retry() {
    for (status, category) in [
        (200, ErrorCategory::Extract),
        (401, ErrorCategory::Auth),
        (403, ErrorCategory::Extract),
        (404, ErrorCategory::Extract),
        (410, ErrorCategory::Extract),
        (429, ErrorCategory::RateLimit),
        (503, ErrorCategory::Network),
    ] {
        let mut r = response(PLAYER, "<html>challenge</html>");
        r.status_code = status;
        r.headers.insert("retry-after".into(), "30".into());
        let error = resolve([r]).await.unwrap_err().to_savor_error();
        assert_eq!(error.category, category);
        assert_eq!(error.retryable, matches!(status, 429 | 503));
        if status == 429 {
            assert!(error.user_message.contains("30 segundos"));
        }
    }
}

#[tokio::test]
async fn refuses_unsafe_or_incomplete_media() {
    for raw in [
        UHD.replace("example.rumble.cloud", "rumble.cloud.invalid"),
        UHD.replace("2160.mp4", "2160.mp4?other"),
        UHD.replace("https://", "http://"),
        UHD.replace("8356", "18446744073709551615"),
        LIVE.replace("\"live\": 2", "\"live\": 1"),
        LIVE.replace("\"live\": true", "\"live\": false"),
    ] {
        assert!(resolve([response(PLAYER, raw)]).await.is_err());
    }
    let [mut head, _] = movie(UHD_MP4, 121190942, true);
    head.body.pop();
    assert!(resolve([response(PLAYER, UHD), head]).await.is_err());
    let [head, mut moov] = movie(UHD_MP4, 121190942, true);
    moov.body[..4].fill(0);
    assert!(resolve([response(PLAYER, UHD), head, moov]).await.is_err());
}

#[tokio::test]
async fn live_stops_at_ended_external_or_protected_manifests() {
    for (media, category) in [
        (format!("{MEDIA}#EXT-X-ENDLIST\n"), ErrorCategory::Extract),
        (
            MEDIA.replace("part.ts", "https://invalid.example/part.ts"),
            ErrorCategory::Extract,
        ),
        (
            MEDIA.replace("#EXTINF:", "#EXT-X-KEY:METHOD=SAMPLE-AES\n#EXTINF:"),
            ErrorCategory::Drm,
        ),
    ] {
        let err = resolve([
            response(PLAYER, LIVE),
            response(MAIN_URL, MASTER),
            response(HIGH, media),
        ])
        .await
        .unwrap_err();
        assert_eq!(err.to_savor_error().category, category);
    }
    for main in [
        MASTER.replace("https://example.rumble.cloud", "https://invalid.example"),
        MASTER.replace("1920x1080", "18446744073709551615x1080"),
        MASTER.replace("BANDWIDTH=9011200", "AUDIO=\"missing\",BANDWIDTH=9011200"),
    ] {
        assert!(resolve([response(PLAYER, LIVE), response(MAIN_URL, main)])
            .await
            .is_err());
    }
}

#[tokio::test]
async fn only_public_video_short_and_player_routes_are_resolvable() {
    let extractor = RumbleExtractor::new();
    assert_eq!(extractor.descriptor().id.as_str(), "rumble");
    assert_eq!(
        extractor.matches(&CanonicalUrl::parse(EMBED).unwrap()),
        MatchScore::Exact(100)
    );
    for raw in [
        "https://rumble.com/playlists/Abc1_xy-Z89",
        "https://rumble.com/v123abc-exemplo.html/extra",
        "https://rumble.com/v123abc-%2Fvideo.html",
        "https://rumble.com/shorts/",
        "https://rumble.com/shorts/vabc1/extra",
        "https://rumble.com/shorts/vabc1.mp4",
        "https://rumble.com/c/exemplo",
        "https://rumble.com/embed/v",
        "https://rumble.com/embed/vabc1/extra",
        "https://rumble.com/embed/vabc1%2Fextra",
        "https://rumble.com:8443/embed/vabc1/",
        "http://rumble.com/embed/vabc1/",
        "https://rumble.com.invalid/embed/vabc1/",
    ] {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(extractor.matches(&url), MatchScore::None);
        let err = extractor
            .resolve(ExtractContext::default(), url)
            .await
            .unwrap_err();
        assert!(matches!(err, ExtractError::UnsupportedUrl(_)));
    }
}

#[tokio::test]
async fn malformed_transport_and_blocked_master_stop_before_download() {
    let mut raw: serde_json::Value = serde_json::from_str(LIVE).unwrap();
    raw["ua"]["hls"]["auto"]["meta"]["drm"] = true.into();
    let err = resolve([response(PLAYER, raw.to_string())])
        .await
        .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Drm);
    let mut broken = segment(true);
    broken.body[380] = 0xff;
    let err = resolve([
        response(PLAYER, LIVE),
        response(MAIN_URL, MASTER),
        response(HIGH, MEDIA),
        broken,
    ])
    .await
    .unwrap_err();
    assert_eq!(err.to_savor_error().category, ErrorCategory::Format);
}

#[tokio::test]
async fn reads_front_moov_and_rejects_mismatched_object_size() {
    let [mut head, moov] = movie(UHD_MP4, 121190942, true);
    head.body[12..12 + moov.body.len()].copy_from_slice(&moov.body);
    let resource = resolve([response(PLAYER, UHD), head.clone()])
        .await
        .unwrap();
    assert_eq!(resource.kind, MediaKind::Video);
    head.headers
        .insert("content-range".into(), "bytes 0-4095/121190941".into());
    assert!(resolve([response(PLAYER, UHD), head]).await.is_err());
}
