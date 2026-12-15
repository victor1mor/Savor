#![deny(unsafe_code)]
#![allow(clippy::unwrap_used)]

//! public.json preserva os metadados públicos consultados com Savor/1.0.
//! master.m3u8 mantém a ordem, as resoluções e as taxas de bits medidas.
//! O ID, o título e as URLs do manifesto e das variantes foram substituídos
//! por dados fictícios. A lista de segmentos e os MP4 são sintéticos.
//! live.json e os testes de paginação usam a estrutura pública com dados
//! fictícios. O manifesto com áudio separado é sintético.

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
    MatchScore,
};
use savor_extractors::youtube::PLAYLIST_INCOMPLETE_KEY;
use savor_extractors::DailymotionExtractor;

const VIDEO: &str = "https://www.dailymotion.com/video/x123abc";
const SHORT: &str = "https://dai.ly/x123abc";
const EMBED: &str = "https://www.dailymotion.com/embed/video/x123abc";
const PLAYER: &str = "https://www.dailymotion.com/player/metadata/video/x123abc";
const LOGIN: &str = "https://www.dailymotion.com/login?next=omitido";
const MASTER: &str = "https://example.dmcdn.net/video/master.m3u8";
const BEST: &str = "https://example.dmcdn.net/video/1080.m3u8";
const AUDIO: &str = "https://example.dmcdn.net/video/audio.m3u8";
const ACTIVE: &str =
    "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:6,\npart.m4s\n";
const PUBLIC: &str = include_str!("../../../fixtures/extractors/dailymotion/public.json");
const LIVE: &str = include_str!("../../../fixtures/extractors/dailymotion/live.json");
const VARIANTS: &str = include_str!("../../../fixtures/extractors/dailymotion/master.m3u8");
const MEDIA: &str = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nvideo.ts\n#EXT-X-ENDLIST\n";
const PLAYLIST: &str = "https://www.dailymotion.com/playlist/xlist1";
const INFO: &str =
    "https://api.dailymotion.com/playlist/xlist1?fields=id,name,private,videos_total";
const PAGE1: &str =
    "https://api.dailymotion.com/playlist/xlist1/videos?fields=id,title&limit=100&page=1";
const PAGE2: &str =
    "https://api.dailymotion.com/playlist/xlist1/videos?fields=id,title&limit=100&page=2";
const REDIRECT: &str = "https://example.dmcdn.net/videos";
const LIST: &str = r#"{"id":"xlist1","name":"Exemplos","private":false,"videos_total":3}"#;
const FIRST: &str = r#"{"page":1,"limit":2,"total":3,"has_more":true,
    "list":[{"id":"xz","title":"Início"},{"id":"xa","title":"Meio"}]}"#;
const LAST: &str = r#"{"page":2,"limit":2,"total":3,"has_more":false,
    "list":[{"id":"xc","title":"Fim"}]}"#;

struct Replies(Mutex<VecDeque<ExtractorHttpResponse>>);

#[async_trait::async_trait]
impl ExtractorHttpClient for Replies {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        let response = self.0.lock().unwrap().pop_front().unwrap();
        let expected = match response.final_url.as_str() {
            LOGIN => PLAYER,
            REDIRECT => PAGE2,
            url => url,
        };
        assert_eq!(request.url, expected);
        assert_eq!(request.headers["user-agent"], "Savor/1.0");
        assert!(!request.headers.contains_key("cookie"));
        assert!(!request.headers.contains_key("authorization"));
        if response.status_code == 0 {
            return Err(savor_domain::errors::SavorError::network(
                "HTTP_TRANSPORT",
                "interrompido",
            )
            .into());
        }
        Ok(response)
    }
}

fn response(url: &str, status_code: u16, body: &str) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        status_code,
        final_url: url.into(),
        body: body.as_bytes().to_vec(),
        ..Default::default()
    }
}

async fn resolve(
    raw: &str,
    replies: impl Into<VecDeque<ExtractorHttpResponse>>,
) -> Result<ResolvedResource, ExtractError> {
    let http = Replies(Mutex::new(replies.into()));
    let result = DailymotionExtractor::new()
        .resolve(
            ExtractContext {
                http: &http,
                user_agent: Some("ignorado"),
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(raw).unwrap(),
        )
        .await;
    assert!(http.0.into_inner().unwrap().is_empty());
    result
}

#[tokio::test]
async fn dailymotion_matches_videos_and_playlists() {
    let extractor = DailymotionExtractor::new();
    assert_eq!(extractor.descriptor().id.as_str(), "dailymotion");
    for raw in [VIDEO, SHORT, EMBED, PLAYLIST] {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(extractor.matches(&url), MatchScore::Exact(100), "{raw}");
    }
    for raw in [
        "https://www.dailymotion.com.example.org/video/x123abc",
        "https://dai.ly.example.org/x123abc",
    ] {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(extractor.matches(&url), MatchScore::None, "{raw}");
    }
    for raw in [
        "https://www.dailymotion.com/playlist/",
        "https://www.dailymotion.com/playlist/x123abc/extra",
        "https://www.dailymotion.com/playlist/x123abc%2Fextra",
        "https://www.dailymotion.com/playlist/not-an-id",
        "https://www.dailymotion.com/channel/x123abc",
        "https://dai.ly/playlist/x123abc",
        "https://www.dailymotion.com/video/",
        "https://www.dailymotion.com/video/x123abc/extra",
        "https://www.dailymotion.com:8443/video/x123abc",
        "https://dai.ly/x123abc/extra",
        "https://dai.ly/x123abc%2Fextra",
    ] {
        let error = resolve(raw, []).await.unwrap_err();
        assert!(matches!(error, ExtractError::UnsupportedUrl(_)), "{raw}");
    }
}

#[tokio::test]
async fn dailymotion_playlist_preserves_order_across_pages() {
    let list = resolve(
        "https://dailymotion.com/playlist/xlist1/?share=1",
        [
            response(INFO, 200, LIST),
            response(PAGE1, 200, FIRST),
            response(PAGE2, 200, LAST),
        ],
    )
    .await
    .unwrap();
    assert_eq!(list.kind, MediaKind::Playlist);
    assert_eq!(list.canonical_url.as_str(), PLAYLIST);
    assert_eq!(list.title, "Exemplos");
    assert_eq!(list.children.len(), 3);
    for (index, id) in ["xz", "xa", "xc"].iter().enumerate() {
        let child = &list.children[index];
        assert_eq!(child.identity.content_id.as_str(), *id);
        assert_eq!(child.kind, MediaKind::Video);
        assert_eq!(
            child.canonical_url.as_str(),
            format!("https://www.dailymotion.com/video/{id}")
        );
        let collection = child.collection.as_ref().unwrap();
        assert_eq!(collection.index, Some(index as u64 + 1));
        assert_eq!(collection.total_items, Some(3));
    }
    assert_eq!(list.children[2].title, "Fim");
}

#[tokio::test]
async fn dailymotion_playlist_follows_has_more_and_reports_omitted_ids() {
    for (announced, returned, with_total) in [
        (249u64, 246u64, true),
        (223, 222, false),
        (222, 220, true),
        (176, 176, false),
        (5001, 5001, false),
    ] {
        let mut info: serde_json::Value = serde_json::from_str(LIST).unwrap();
        info["videos_total"] = announced.into();
        let mut replies = vec![response(INFO, 200, &info.to_string())];
        for page in 1..=returned.div_ceil(100) {
            let end = (page * 100).min(returned);
            let ids: Vec<_> = ((page - 1) * 100..end)
                .map(|n| serde_json::json!({"id": format!("x{n}")}))
                .collect();
            let mut data = serde_json::json!({
                "page": page, "limit": 100, "has_more": end < returned, "list": ids
            });
            if with_total {
                data["total"] = returned.into();
            }
            let url = format!("{}{page}", PAGE1.trim_end_matches('1'));
            replies.push(response(&url, 200, &data.to_string()));
        }
        let list = resolve(PLAYLIST, replies).await.unwrap();
        assert_eq!(list.children.len() as u64, returned);
        for (n, video) in list.children.iter().enumerate() {
            assert_eq!(video.identity.content_id.as_str(), format!("x{n}"));
        }
        let warning = list.extra_metadata.get(PLAYLIST_INCOMPLETE_KEY);
        if announced > returned {
            let message = warning.unwrap().as_str().unwrap();
            assert!(message.contains(&announced.to_string()));
            assert!(message.contains(&returned.to_string()));
            assert!(message.contains("omitiu"));
            assert!(message.contains("ID"));
            assert!(message.contains(&format!("{} sem ID", announced - returned)));
            assert!(!message.contains("posição"));
            assert!(!message.contains("x0"));
        } else {
            assert!(warning.is_none());
        }
    }
}

#[tokio::test]
async fn dailymotion_playlist_continues_past_a_short_page_and_a_stale_total() {
    let info = LIST.replace(":3", ":2");
    let first = FIRST
        .replace(r#""total":3"#, r#""total":2"#)
        .replace(r#""limit":2"#, r#""limit":100"#);
    let last = LAST.replace(r#""limit":2"#, r#""limit":100"#);
    let list = resolve(
        PLAYLIST,
        [
            response(INFO, 200, &info),
            response(PAGE1, 200, &first),
            response(PAGE2, 200, &last),
        ],
    )
    .await
    .unwrap();
    assert_eq!(list.children.len(), 3);
    assert!(list.extra_metadata.get(PLAYLIST_INCOMPLETE_KEY).is_none());
}

#[tokio::test]
async fn dailymotion_playlist_keeps_available_items_without_totals() {
    let info = LIST.replace(r#","videos_total":3"#, "");
    let first = FIRST
        .replace(r#""total":3,"#, "")
        .replace(r#""id":"xa""#, r#""id":"xa","available":false"#);
    let last = LAST.replace(r#""total":3,"#, "");
    let list = resolve(
        PLAYLIST,
        [
            response(INFO, 200, &info),
            response(PAGE1, 200, &first),
            response(PAGE2, 200, &last),
        ],
    )
    .await
    .unwrap();
    assert_eq!(list.children.len(), 2);
    assert_eq!(list.children[0].identity.content_id.as_str(), "xz");
    assert_eq!(list.children[1].identity.content_id.as_str(), "xc");
    assert_eq!(list.children[1].collection.as_ref().unwrap().index, Some(3));
    let warning = list.extra_metadata[PLAYLIST_INCOMPLETE_KEY]
        .as_str()
        .unwrap();
    assert!(warning.contains("indispon"));
    assert!(warning.contains("xa (posição 2)"));
    assert!(!warning.contains("xz"));
    assert!(!warning.contains("xc"));
    assert!(!warning.contains("omitiu"));
}

#[tokio::test]
async fn dailymotion_playlist_recovers_one_interrupted_page() {
    for status in [200, 0] {
        let result = resolve(
            PLAYLIST,
            [
                response(INFO, 200, LIST),
                response(PAGE1, 200, FIRST),
                response(PAGE2, 0, ""),
                response(PAGE2, status, LAST),
            ],
        )
        .await;
        if status == 200 {
            assert_eq!(result.unwrap().children.len(), 3);
        } else {
            assert_eq!(
                result.unwrap_err().to_savor_error().code.as_str(),
                "HTTP_TRANSPORT"
            );
        }
    }
}

#[tokio::test]
async fn dailymotion_playlist_reports_ids_even_when_none_are_available() {
    let first = FIRST.replace(r#""id":"#, r#""deleted":true,"id":"#);
    let last = LAST.replace(r#""id":"#, r#""private":true,"id":"#);
    let error = resolve(
        PLAYLIST,
        [
            response(INFO, 200, LIST),
            response(PAGE1, 200, &first),
            response(PAGE2, 200, &last),
        ],
    )
    .await
    .unwrap_err()
    .to_string();
    for item in ["xz (posição 1)", "xa (posição 2)", "xc (posição 3)"] {
        assert!(error.contains(item));
    }
}

#[tokio::test]
async fn dailymotion_playlist_rejects_invalid_or_stalled_pages() {
    for last in [
        LAST.replace("xc", "xa"),
        LAST.replace("xc", "xc/extra"),
        LAST.replace(r#""page":2"#, r#""page":1"#),
        LAST.replace(r#""total":3"#, r#""total":"bad""#),
        LAST.replace("false", "null"),
        LAST.replace("has_more", "missing"),
        LAST.replace(r#"{"id":"xc","title":"Fim"}"#, "")
            .replace("false", "true"),
        FIRST.replace(r#""page":1"#, r#""page":2"#),
        r#"{"error":{"code":404}}"#.into(),
    ] {
        let error = resolve(
            PLAYLIST,
            [
                response(INFO, 200, LIST),
                response(PAGE1, 200, FIRST),
                response(PAGE2, 200, &last),
            ],
        )
        .await
        .unwrap_err();
        assert!(matches!(error, ExtractError::ExtractionFailed(_)));
    }
    let redirected = resolve(
        PLAYLIST,
        [
            response(INFO, 200, LIST),
            response(PAGE1, 200, FIRST),
            response(REDIRECT, 200, LAST),
        ],
    )
    .await
    .unwrap_err();
    assert!(matches!(redirected, ExtractError::ExtractionFailed(_)));
    let error = resolve(
        PLAYLIST,
        [
            response(INFO, 200, LIST),
            response(PAGE1, 200, FIRST),
            response(PAGE2, 503, ""),
        ],
    )
    .await
    .unwrap_err()
    .to_savor_error();
    assert_eq!(error.category, ErrorCategory::Network);
    assert!(error.retryable);
}

#[tokio::test]
async fn dailymotion_playlist_checks_access_and_identity_before_paging() {
    for (body, expected) in [
        (LIST.replace("false", "true"), ErrorCategory::Auth),
        (LIST.replace("xlist1", "xlist2"), ErrorCategory::Extract),
        (LIST.replace(":3", ":-1"), ErrorCategory::Extract),
    ] {
        let error = resolve(PLAYLIST, [response(INFO, 200, &body)])
            .await
            .unwrap_err();
        assert_eq!(error.to_savor_error().category, expected);
    }
}

fn live_master() -> String {
    VARIANTS
        .replace(
            "#EXTM3U",
            "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aac\",NAME=\"Audio\",DEFAULT=YES,URI=\"audio.m3u8\"",
        )
        .replace("1920x1080", "1920x1080,AUDIO=\"aac\"")
}

#[tokio::test]
async fn dailymotion_live_selects_highest_hls_and_its_audio_without_endlist() {
    let mut data: serde_json::Value = serde_json::from_str(LIVE).unwrap();
    data["qualities"]["2160"] = serde_json::json!([
        {"type": "video/mp4", "url": "https://example.dmcdn.net/preview.mp4"}
    ]);
    let resource = resolve(
        VIDEO,
        [
            response(PLAYER, 200, &data.to_string()),
            response(MASTER, 200, &live_master()),
            response(BEST, 200, ACTIVE),
            response(AUDIO, 200, ACTIVE),
        ],
    )
    .await
    .unwrap();
    assert_eq!(resource.kind, MediaKind::LiveStream);
    assert_eq!(resource.extra_metadata["is_live"], true);
    let (selected, _) =
        select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true).unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].media_kind, MediaKind::LiveStream);
    assert_eq!(selected[0].protocol, Protocol::Hls);
    assert_eq!(selected[0].resolution, Some(Resolution::new(1920, 1080)));
    assert_eq!(selected[0].url.as_ref().unwrap().as_str(), MASTER);
    data["qualities"]["auto"] = serde_json::json!([]);
    let preview = resolve(VIDEO, [response(PLAYER, 200, &data.to_string())])
        .await
        .unwrap_err();
    assert!(matches!(preview, ExtractError::ExtractionFailed(_)));
}

#[tokio::test]
async fn dailymotion_checks_live_audio_group_protection_and_initialization() {
    let missing_audio = live_master().replace("AUDIO=\"aac\"", "AUDIO=\"absent\"");
    let error = resolve(
        VIDEO,
        [
            response(PLAYER, 200, LIVE),
            response(MASTER, 200, &missing_audio),
        ],
    )
    .await
    .unwrap_err();
    assert!(matches!(error, ExtractError::ExtractionFailed(_)));
    for (audio, expected) in [
        (
            ACTIVE.replace(
                "#EXTM3U",
                "#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"key\"",
            ),
            ErrorCategory::Drm,
        ),
        (
            ACTIVE.replace("init.mp4", "https://media.example.org/init.mp4"),
            ErrorCategory::Extract,
        ),
        (MEDIA.to_owned(), ErrorCategory::Extract),
    ] {
        let error = resolve(
            VIDEO,
            [
                response(PLAYER, 200, LIVE),
                response(MASTER, 200, &live_master()),
                response(BEST, 200, ACTIVE),
                response(AUDIO, 200, &audio),
            ],
        )
        .await
        .unwrap_err();
        assert_eq!(error.to_savor_error().category, expected);
    }
}

#[tokio::test]
async fn dailymotion_rejects_unfinished_recordings_and_empty_or_ended_lives() {
    let offline = LIVE.replace("on_air", "off_air");
    let error = resolve(VIDEO, [response(PLAYER, 200, &offline)])
        .await
        .unwrap_err();
    assert!(matches!(error, ExtractError::ExtractionFailed(_)));
    for (data, media) in [
        (PUBLIC, ACTIVE),
        (LIVE, MEDIA),
        (LIVE, "#EXTM3U\n#EXT-X-TARGETDURATION:6\n"),
    ] {
        let error = resolve(
            VIDEO,
            [
                response(PLAYER, 200, data),
                response(MASTER, 200, VARIANTS),
                response(BEST, 200, media),
            ],
        )
        .await
        .unwrap_err();
        assert!(matches!(error, ExtractError::ExtractionFailed(_)));
    }
}

#[tokio::test]
async fn dailymotion_aliases_select_highest_hls_variant() {
    let mut mixed: serde_json::Value = serde_json::from_str(PUBLIC).unwrap();
    mixed["qualities"]["720"] = serde_json::json!([
        {"type": "video/mp4", "url": "https://example.dmcdn.net/720.mp4"}
    ]);
    let mixed = mixed.to_string();
    for (raw, body) in [
        (VIDEO, PUBLIC),
        (SHORT, PUBLIC),
        (EMBED, PUBLIC),
        ("https://dai.ly/x123abc?share=1#parte", mixed.as_str()),
    ] {
        let resource = resolve(
            raw,
            [
                response(PLAYER, 200, body),
                response(MASTER, 200, VARIANTS),
                response(BEST, 200, MEDIA),
            ],
        )
        .await
        .unwrap();
        assert_eq!(resource.kind, MediaKind::Video);
        assert_eq!(resource.title, "Vídeo de exemplo");
        assert_eq!(resource.canonical_url.as_str(), VIDEO);
        assert_eq!(resource.identity.content_id.as_str(), "x123abc");
        let (selected, _) =
            select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true).unwrap();
        assert_eq!(selected.len(), 1);
        let best = &selected[0];
        assert_eq!(best.media_kind, MediaKind::Video);
        assert_eq!(best.protocol, Protocol::Hls);
        assert_eq!(best.resolution, Some(Resolution::new(1920, 1080)));
        assert_eq!(best.bitrate.unwrap().as_bps(), 6_221_600);
        // O extrator conferiu a variante de 1080p e o motor recebe a lista principal.
        assert_eq!(best.url.as_ref().unwrap().as_str(), MASTER);
    }
}

#[tokio::test]
async fn dailymotion_selects_higher_resolution_across_mp4_and_hls() {
    for (height, width, protocol, expected_height) in [
        ("360", 640, Protocol::Hls, 1080),
        ("2160", 3840, Protocol::Direct, 2160),
    ] {
        let mut metadata: serde_json::Value = serde_json::from_str(PUBLIC).unwrap();
        let mp4 = format!("https://example.dmcdn.net/{height}.mp4");
        metadata["qualities"][height] = serde_json::json!([
            {"type": "video/mp4", "width": width, "url": mp4}
        ]);
        let resource = resolve(
            VIDEO,
            [
                response(PLAYER, 200, &metadata.to_string()),
                response(MASTER, 200, VARIANTS),
                response(BEST, 200, MEDIA),
            ],
        )
        .await
        .unwrap();
        let (selected, _) =
            select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true).unwrap();
        assert_eq!(selected.len(), 1);
        let best = &selected[0];
        assert_eq!(best.protocol, protocol, "MP4 {height}p");
        assert_eq!(best.resolution.unwrap().height, expected_height);
        let expected = if protocol == Protocol::Hls {
            MASTER
        } else {
            mp4.as_str()
        };
        assert_eq!(best.url.as_ref().unwrap().as_str(), expected);
    }
}

#[tokio::test]
async fn dailymotion_selects_best_direct_mp4() {
    let mut metadata: serde_json::Value = serde_json::from_str(PUBLIC).unwrap();
    metadata["qualities"] = serde_json::json!({
        "360": [{"type": "video/mp4", "width": 640, "url": "https://example.dmcdn.net/360.mp4"}],
        "1080": [{"type": "video/mp4", "width": 1920, "url": "https://example.dmcdn.net/1080.mp4"}],
        "720": [{"type": "video/mp4", "width": 1280, "url": "https://example.dmcdn.net/720.mp4"}]
    });
    let resource = resolve(VIDEO, [response(PLAYER, 200, &metadata.to_string())])
        .await
        .unwrap();
    let (selected, _) =
        select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true).unwrap();
    assert_eq!(selected.len(), 1);
    let best = &selected[0];
    assert_eq!(best.media_kind, MediaKind::Video);
    assert_eq!(best.protocol, Protocol::Direct);
    assert_eq!(best.resolution, Some(Resolution::new(1920, 1080)));
    assert_eq!(best.ext, "mp4");
    assert_eq!(
        best.url.as_ref().unwrap().as_str(),
        "https://example.dmcdn.net/1080.mp4"
    );
}

#[tokio::test]
async fn dailymotion_http_errors_take_precedence_over_media() {
    for (status, expected) in [
        (401, ErrorCategory::Auth),
        (403, ErrorCategory::Auth),
        (404, ErrorCategory::Extract),
        (410, ErrorCategory::Extract),
        (500, ErrorCategory::Network),
        (503, ErrorCategory::Network),
    ] {
        let error = resolve(VIDEO, [response(PLAYER, status, PUBLIC)])
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(error.category, expected, "HTTP {status}");
        assert_eq!(error.retryable, status >= 500, "HTTP {status}");
    }
}

#[tokio::test]
async fn dailymotion_login_redirect_requires_auth_without_exposing_query() {
    let error = resolve(VIDEO, [response(LOGIN, 200, PUBLIC)])
        .await
        .unwrap_err();
    assert!(matches!(error, ExtractError::AuthenticationRequired(_)));
    assert!(!error.to_string().contains("omitido"));
}

#[tokio::test]
async fn dailymotion_429_reports_safe_retry_after_without_retrying() {
    let date = "Wed, 02 Dec 2026 10:00:00 GMT";
    for (header, expected) in [
        ("35", "35 segundos"),
        (date, date),
        ("omitido", "mais tarde"),
    ] {
        let mut limited = response(PLAYER, 429, PUBLIC);
        limited.headers.insert("retry-after".into(), header.into());
        let error = resolve(VIDEO, [limited])
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(error.category, ErrorCategory::RateLimit);
        assert!(error.retryable);
        assert!(error.user_message.contains(expected));
        assert!(!error.user_message.contains("omitido"));
    }
}

#[tokio::test]
async fn dailymotion_rejected_metadata_never_requests_media() {
    for (field, value, expected) in [
        ("private", serde_json::json!(true), ErrorCategory::Auth),
        (
            "requires_login",
            serde_json::json!(true),
            ErrorCategory::Auth,
        ),
        ("deleted", serde_json::json!(true), ErrorCategory::Extract),
        ("id", serde_json::json!("x456def"), ErrorCategory::Extract),
        (
            "mode",
            serde_json::json!("live"),
            ErrorCategory::Unsupported,
        ),
        (
            "stream_type",
            serde_json::json!("live"),
            ErrorCategory::Unsupported,
        ),
        (
            "error",
            serde_json::json!({"code": 404}),
            ErrorCategory::Extract,
        ),
        ("drm", serde_json::json!(true), ErrorCategory::Drm),
    ] {
        let mut metadata: serde_json::Value = serde_json::from_str(PUBLIC).unwrap();
        metadata[field] = value;
        let error = resolve(VIDEO, [response(PLAYER, 200, &metadata.to_string())])
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(error.category, expected, "{field}");
    }
}

#[tokio::test]
async fn dailymotion_rejects_drm_in_selected_hls_playlist() {
    let protected = MEDIA.replace(
        "#EXTINF:",
        "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"key\",\
         KEYFORMAT=\"com.apple.streamingkeydelivery\"\n#EXTINF:",
    );
    let error = resolve(
        VIDEO,
        [
            response(PLAYER, 200, PUBLIC),
            response(MASTER, 200, VARIANTS),
            response(BEST, 200, &protected),
        ],
    )
    .await
    .unwrap_err();
    assert!(matches!(error, ExtractError::DrmProtected(_)));
}

#[tokio::test]
async fn dailymotion_rejects_external_segment_in_selected_hls_playlist() {
    let external = MEDIA.replace(
        "#EXT-X-ENDLIST",
        "#EXTINF:6,\nhttps://media.example.org/video.ts\n#EXT-X-ENDLIST",
    );
    let error = resolve(
        VIDEO,
        [
            response(PLAYER, 200, PUBLIC),
            response(MASTER, 200, VARIANTS),
            response(BEST, 200, &external),
        ],
    )
    .await
    .unwrap_err();
    assert!(matches!(error, ExtractError::ExtractionFailed(_)));
}

#[tokio::test]
async fn dailymotion_refuses_external_media_before_fetching_it() {
    let mut metadata: serde_json::Value = serde_json::from_str(PUBLIC).unwrap();
    metadata["qualities"]["auto"][0]["url"] = "https://media.example.org/master.m3u8".into();
    let error = resolve(VIDEO, [response(PLAYER, 200, &metadata.to_string())])
        .await
        .unwrap_err();
    assert!(matches!(error, ExtractError::ExtractionFailed(_)));
}
