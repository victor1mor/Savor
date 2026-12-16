#![deny(unsafe_code)]
#![allow(clippy::unwrap_used)]

//! Respostas anônimas reais de 16/12/2026, só com os campos necessários.
//! Títulos, IDs, tempos absolutos e endereços foram substituídos. As variantes
//! de erro, a playlist extensa e os segmentos HLS são sintéticos.

use savor_core::execution::select_plan_for_resource;
use savor_domain::errors::ExtractError;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::policies::FormatPolicy;
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_domain::value_objects::Resolution;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorHttpClient, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore, RefreshRequest,
};
use savor_extractors::{youtube::PLAYLIST_INCOMPLETE_KEY, BilibiliExtractor};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::Mutex;

const VIDEO: &str = "https://www.bilibili.com/video/BV1Aa2Bb3Cc4/";
const PARTS: &str = "https://www.bilibili.com/video/BV1Xx2Yy3Zz4/";
const LIST: &str = "https://www.bilibili.com/list/ml123";
const SEASON: &str = "https://space.bilibili.com/42/lists/53?type=season";
const OLD_SEASON: &str = "https://space.bilibili.com/42/channel/collectiondetail?sid=53";
const LIVE: &str = "https://live.bilibili.com/6";
const HLS:&str="#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXT-X-MEDIA-SEQUENCE:22\n#EXTINF:2.976,\none.ts\n#EXTINF:2.978,\ntwo.ts\n";

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../fixtures/extractors/bilibili/public.json"
    ))
    .unwrap()
}
fn mp4_sample(width: u16, height: u16) -> Vec<u8> {
    fn atom(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
        [
            ((data.len() + 8) as u32).to_be_bytes().as_slice(),
            name,
            data,
        ]
        .concat()
    }
    fn track(kind: &[u8; 4], codec: &[u8; 4], desc: &[u8]) -> Vec<u8> {
        let handler = atom(b"hdlr", &[&[0u8; 8][..], kind].concat());
        let entry = atom(codec, desc);
        let stsd = atom(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1][..], &entry].concat());
        let minf = atom(b"minf", &atom(b"stbl", &stsd));
        atom(b"trak", &atom(b"mdia", &[handler, minf].concat()))
    }
    let mut sample = [0; 32];
    sample[24..26].copy_from_slice(&width.to_be_bytes());
    sample[26..28].copy_from_slice(&height.to_be_bytes());
    let tracks = [
        track(b"vide", b"avc1", &sample),
        track(b"soun", b"mp4a", &[0; 32]),
    ]
    .concat();
    let mut head = [atom(b"ftyp", b"isom"), atom(b"moov", &tracks)].concat();
    head.resize(8192, 0);
    head
}

struct Replies(Mutex<VecDeque<(String, u16, String)>>);
#[async_trait::async_trait]
impl ExtractorHttpClient for Replies {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        let (expected, status_code, body) = self.0.lock().unwrap().pop_front().unwrap();
        assert!(request.url.contains(&expected), "Requisição inesperada");
        assert_eq!(request.headers["user-agent"], "Savor/1.0");
        if status_code == 206 && request.url.ends_with("/sample.mp4") {
            assert_eq!(request.headers["referer"], "https://www.bilibili.com/");
            assert_eq!(request.headers["range"], "bytes=0-8191");
            let (width, height) = serde_json::from_str(&body).unwrap();
            return Ok(ExtractorHttpResponse {
                status_code,
                final_url: request.url,
                headers: [("content-range".into(), "bytes 0-8191/2541887".into())].into(),
                body: mp4_sample(width, height),
            });
        }
        assert_eq!(request.headers.len(), 1);
        Ok(ExtractorHttpResponse {
            status_code,
            final_url: request.url,
            body: body.into_bytes(),
            ..Default::default()
        })
    }
}
fn lower_progressive() -> (String, u16, String) {
    reply("fnval=1", &json!({"code":0,"data":{"quality":16}}))
}
fn reply(endpoint: &str, data: &Value) -> (String, u16, String) {
    (endpoint.into(), 200, data.to_string())
}
async fn resolve(
    raw: &str,
    entries: impl Into<VecDeque<(String, u16, String)>>,
) -> Result<ResolvedResource, ExtractError> {
    let http = Replies(Mutex::new(entries.into()));
    let result = BilibiliExtractor::new()
        .resolve(
            ExtractContext {
                http: &http,
                user_agent: Some("ignorado"),
                ..Default::default()
            },
            CanonicalUrl::parse(raw).unwrap(),
        )
        .await;
    assert!(http.0.into_inner().unwrap().is_empty());
    result
}

#[test]
fn bilibili_exact_routes_only() {
    let e = BilibiliExtractor::new();
    for url in [
        VIDEO,
        PARTS,
        LIST,
        SEASON,
        OLD_SEASON,
        LIVE,
        "https://www.bilibili.com/video/av1?p=2",
        "https://player.bilibili.com/player.html?aid=1&cid=11",
    ] {
        assert!(matches!(
            e.matches(&CanonicalUrl::parse(url).unwrap()),
            MatchScore::Exact(_)
        ));
    }
    for url in [
        "http://www.bilibili.com/video/av1",
        "https://www.bilibili.com.invalid/video/av1",
        "https://www.bilibili.com/video/av1?p=0",
        "https://www.bilibili.com/video/av1?p=2&p=1",
        "https://www.bilibili.com/video/BVshort",
        "https://live.bilibili.com/0",
        "https://www.bilibili.com/list/ml1/extra",
        "https://www.bilibili.com/list/42/?sid=53",
        "https://space.bilibili.com/42/lists/53?type=series",
        "https://space.bilibili.com/42/lists/53?type=season&type=series",
        "https://space.bilibili.com/42/lists/53",
        "https://space.bilibili.com/42/channel/collectiondetail?sid=53&sid=54",
        "https://space.bilibili.com/42/channel/collectiondetail?sid=0",
        "https://space.bilibili.com/42/channel/seriesdetail?sid=53",
        "https://space.bilibili.com/42/lists/53/other?type=season",
        "https://space.bilibili.com.invalid/42/lists/53?type=season",
        "https://player.bilibili.com/player.html?aid=1&episodeId=1",
    ] {
        assert_eq!(
            e.matches(&CanonicalUrl::parse(url).unwrap()),
            MatchScore::None
        );
    }
}

#[tokio::test]
async fn bilibili_progressive_beats_lower_dash_without_accepting_previews() {
    let mut f = fixture();
    f["play"]["data"]["quality"] = json!(64);
    for preview in [false, true] {
        f["progressive"]["data"]["is_preview"] = json!(preview);
        let mut replies = vec![
            reply("view?", &f["video"]),
            reply("fnval=4048", &f["play"]),
            reply("fnval=1&fourk=1", &f["progressive"]),
        ];
        if !preview {
            replies.push(("sample.mp4".into(), 206, "[1280,640]".into()));
        }
        let result = resolve(VIDEO, replies).await;
        if preview {
            assert!(result.is_err());
            continue;
        }
        let r = result.unwrap();
        let (best, steps) = select_plan_for_resource(&r, &FormatPolicy::BestQuality, true).unwrap();
        assert!(steps.is_empty() && best.len() == 1);
        assert_eq!(best[0].format_id, "mp4-64");
        assert_eq!(best[0].resolution, Some(Resolution::new(1280, 640)));
        assert!(best[0].acodec.is_some() && best[0].vcodec.is_some());
    }
}

#[tokio::test]
async fn bilibili_progressive_is_independent_of_the_dash_label() {
    let mut f = fixture();
    f["progressive"]["data"]["format"] = json!("hdmp4");
    // A melhor faixa DASH já corresponde ao código anunciado nessa resposta.
    // O outro pedido ainda pode oferecer maior taxa na mesma resolução.
    let r = resolve(
        VIDEO,
        [
            reply("view?", &f["video"]),
            reply("fnval=4048", &f["play"]),
            reply("fnval=1&fourk=1", &f["progressive"]),
            ("sample.mp4".into(), 206, "[852,480]".into()),
        ],
    )
    .await
    .unwrap();
    let (best, _) = select_plan_for_resource(&r, &FormatPolicy::BestQuality, true).unwrap();
    assert_eq!(best.len(), 1);
    assert_eq!(best[0].format_id, "mp4-64");
    assert_eq!(best[0].resolution, Some(Resolution::new(852, 480)));
    assert_eq!(r.extra_metadata["reported_quality"], 32);
    assert_eq!(r.extra_metadata["highest_video_id"], 64);
}

#[tokio::test]
async fn bilibili_higher_progressive_uses_the_returned_quality_and_orientation() {
    let mut f = fixture();
    f["play"]["data"]["quality"] = json!(80);
    for v in f["play"]["data"]["dash"]["video"].as_array_mut().unwrap() {
        v["width"] = json!(480);
        v["height"] = json!(852);
    }
    f["progressive"]["data"]["quality"] = json!(80);
    f["progressive"]["data"]["format"] = json!("mp41080");
    let r = resolve(
        VIDEO,
        [
            reply("view?", &f["video"]),
            reply("fnval=4048", &f["play"]),
            reply("fnval=1", &f["progressive"]),
            ("sample.mp4".into(), 206, "[1080,1920]".into()),
        ],
    )
    .await
    .unwrap();
    let (best, _) = select_plan_for_resource(&r, &FormatPolicy::BestQuality, true).unwrap();
    assert_eq!(best.len(), 1);
    assert_eq!(best[0].format_id, "mp4-80");
    assert_eq!(best[0].resolution, Some(Resolution::new(1080, 1920)));
    assert_eq!(r.extra_metadata["quality_below_reported"], false);
}

#[tokio::test]
async fn bilibili_best_requires_real_tracks_not_the_advertised_quality() {
    use savor_domain::{ids::PlanId, plan::PlannedArtifact};
    use savor_download::{Downloader, HttpDownloader, TransferContext};
    use savor_net::{http_client::HttpResponse, mock_client::MockHttpClient};
    use std::sync::Arc;

    let mut f = fixture();
    f["play"]["data"]["quality"] = json!(64);
    let original = "https://edge.bilivideo.com/v.m4s?x=a%2Bb&x=r%2Fs&z=1+2";
    f["play"]["data"]["dash"]["video"][1]["baseUrl"] = json!(original);
    let r = resolve(
        "https://www.bilibili.com/video/av1?tracking=drop",
        [
            reply("view?aid=1", &f["video"]),
            reply(
                "bvid=BV1Aa2Bb3Cc4&cid=11&qn=127&fnval=4048&fourk=1",
                &f["play"],
            ),
            lower_progressive(),
        ],
    )
    .await
    .unwrap();
    assert_eq!(r.identity.to_string(), "bilibili:bilibili:BV1Aa2Bb3Cc4_11");
    assert_eq!(r.canonical_url.as_str(), VIDEO);
    assert_eq!(r.formats.len(), 9);
    assert_eq!(r.extra_metadata["reported_quality"], 64);
    assert_eq!(r.extra_metadata["highest_video_id"], 32);
    assert_eq!(r.extra_metadata["quality_below_reported"], true);
    let (best, steps) = select_plan_for_resource(&r, &FormatPolicy::BestQuality, true).unwrap();
    assert_eq!((best.len(), steps.len()), (2, 1));
    assert!(best[0].is_video_only() && best[1].is_audio_only());
    assert_eq!(best[0].resolution, Some(Resolution::new(852, 480)));
    assert_eq!(best[0].bitrate.unwrap().as_bps(), 93787);
    assert_eq!(best[1].bitrate.unwrap().as_bps(), 148073);
    assert!(select_plan_for_resource(&r, &FormatPolicy::BestQuality, false).is_none());

    // O par anunciado ainda pode falhar na primeira faixa, antes de baixar o áudio.
    let url = best[0].url.clone().unwrap();
    let http = Arc::new(MockHttpClient::new());
    for _ in 0..2 {
        http.push_response(HttpResponse::new(403, url.as_str(), Vec::new()));
    }
    let tmp = tempfile::tempdir().unwrap();
    let ctx = TransferContext::new(tmp.path(), tmp.path());
    let video = PlannedArtifact::new(PlanId::new(), url.clone(), best[0].clone(), "video.mp4");
    let error = HttpDownloader::new(http.clone())
        .transfer(ctx, video)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("403"));
    let requests = http.recorded_requests();
    assert_eq!(requests.len(), 2);
    assert!(requests.iter().all(|r| r.url == original));
    assert!(requests
        .iter()
        .all(|r| r.headers.get("referer") == Some("https://www.bilibili.com/")));
    assert!(best.iter().all(
        |track| track.http_headers.as_ref().is_some_and(|headers| headers
            .get("referer")
            .is_some_and(|value| value == "https://www.bilibili.com/"))
    ));
    assert_eq!(requests[0].headers.get("range"), None);
    assert_eq!(requests[1].headers.get("range"), Some("bytes=0-5242879"));
}

#[tokio::test]
async fn bilibili_equal_rates_keep_the_same_pair_after_reordering() {
    let mut f = fixture();
    let mut selections = Vec::new();
    for _ in 0..2 {
        let tracks = f["play"]["data"]["dash"]["audio"].as_array_mut().unwrap();
        for track in tracks.iter_mut() {
            track["bandwidth"] = json!(29918);
        }
        tracks.reverse();
        let r = resolve(
            VIDEO,
            [
                reply("view?", &f["video"]),
                reply("playurl", &f["play"]),
                lower_progressive(),
            ],
        )
        .await
        .unwrap();
        let (pair, _) = select_plan_for_resource(&r, &FormatPolicy::BestQuality, true).unwrap();
        selections.push(pair);
    }
    assert_eq!(selections[0][1].format_id, selections[1][1].format_id);
}

#[tokio::test]
async fn bilibili_parts_have_distinct_identity_and_resolve_on_demand() {
    let f = fixture();
    let r = resolve(PARTS, [reply("view?bvid=BV1Xx2Yy3Zz4", &f["parts"])])
        .await
        .unwrap();
    assert_eq!(r.kind, MediaKind::Playlist);
    assert_eq!(r.children.len(), 2);
    assert_ne!(r.children[0].identity, r.children[1].identity);
    let expected = &r.children[1];
    assert_eq!(expected.canonical_url.as_str(), format!("{PARTS}?p=2"));
    let mut play = f["play"].clone();
    play["data"]["timelength"] = json!(596624);
    play["data"]["dash"]["duration"] = json!(597);
    for url in [
        expected.canonical_url.as_str(),
        "https://player.bilibili.com/player.html?aid=2&p=1&cid=22",
    ] {
        let r = resolve(
            url,
            [
                reply("/view?", &f["parts"]),
                reply("cid=22&", &play),
                lower_progressive(),
            ],
        )
        .await
        .unwrap();
        assert_eq!(r.identity, expected.identity);
        assert_eq!(r.canonical_url, expected.canonical_url);
    }
    assert!(
        resolve(&format!("{PARTS}?p=3"), [reply("/view?", &f["parts"])])
            .await
            .is_err()
    );
}

#[tokio::test]
async fn bilibili_collection_links_keep_order_and_expand_parts_on_demand() {
    let f = fixture();
    for url in [
        SEASON,
        OLD_SEASON,
        &format!("{OLD_SEASON}&spm_id_from=tracking"),
    ] {
        let list = resolve(
            url,
            [reply(
                "/x/space/fav/season/list?season_id=53&pn=1&ps=20",
                &f["season"],
            )],
        )
        .await
        .unwrap();
        assert_eq!(list.canonical_url.as_str(), SEASON);
        assert_eq!(list.kind, MediaKind::Playlist);
        assert_eq!(list.identity.content_id.as_str(), "season_53");
        assert!(list.extra_metadata[PLAYLIST_INCOMPLETE_KEY].is_null());
        assert_eq!(list.children.len(), 3);
        for (i, child) in list.children.iter().enumerate() {
            assert_eq!(
                child.identity.content_id.as_str(),
                f["season"]["data"]["medias"][i]["bvid"].as_str().unwrap()
            );
            let info = child.collection.as_ref().unwrap();
            assert_eq!(info.index, Some(i as u64 + 1));
            assert_eq!(info.total_items, Some(3));
            assert!(child.formats.is_empty());
        }
        let parts = resolve(
            list.children[1].canonical_url.as_str(),
            [reply("view?", &f["parts"])],
        )
        .await
        .unwrap();
        assert_eq!(parts.children.len(), 2);
        assert_eq!(
            parts.children[1].canonical_url.as_str(),
            format!("{PARTS}?p=2")
        );
    }
    let mut view = f["video"].clone();
    view["data"]["season_id"] = json!(53);
    let one = resolve(
        VIDEO,
        [
            reply("view?", &view),
            reply("playurl", &f["play"]),
            lower_progressive(),
        ],
    )
    .await
    .unwrap();
    assert_eq!(one.kind, MediaKind::Video);
    assert!(one.children.is_empty());
}

#[tokio::test]
async fn bilibili_collection_uses_the_count_with_or_without_pagination() {
    let mut f = fixture()["season"].take();
    f["data"]["info"]["media_count"] = json!(5001);
    f["data"]["medias"] = Value::Array(
        (1..=5001)
            .map(|i| json!({"bvid":format!("BV{i:010}")}))
            .collect(),
    );
    let whole = resolve(SEASON, [reply("pn=1&", &f)]).await.unwrap();
    let mut pages = VecDeque::new();
    for (index, chunk) in f["data"]["medias"]
        .as_array()
        .unwrap()
        .chunks(20)
        .enumerate()
    {
        let page = json!({"code":0, "data":{"info":f["data"]["info"],"medias":chunk}});
        pages.push_back(reply(&format!("pn={}&", index + 1), &page));
    }
    let paged = resolve(SEASON, pages).await.unwrap();
    assert_eq!(paged.children.len(), 5001);
    assert!(paged
        .children
        .iter()
        .zip(&whole.children)
        .all(|(a, b)| a.identity == b.identity));
    assert_eq!(whole.children.len(), 5001);
    assert!(paged.extra_metadata[PLAYLIST_INCOMPLETE_KEY].is_null());
}

#[tokio::test]
async fn bilibili_collection_warns_about_unavailable_and_missing_positions() {
    let mut f = fixture()["season"].take();
    f["data"]["medias"][1] = json!({"state":-4});
    f["data"]["info"]["media_count"] = json!(4);
    let mut empty = f.clone();
    empty["data"]["medias"] = json!([]);
    let list = resolve(SEASON, [reply("pn=1&", &f), reply("pn=2&", &empty)])
        .await
        .unwrap();
    assert_eq!(list.children.len(), 2);
    assert_eq!(list.children[1].collection.as_ref().unwrap().index, Some(3));
    let warning = list.extra_metadata[PLAYLIST_INCOMPLETE_KEY]
        .as_str()
        .unwrap();
    assert!(warning.contains("posição 2") && warning.contains("indisponível"));
    assert!(warning.contains("1 sem ID"));
}

#[tokio::test]
async fn bilibili_collection_rejects_wrong_identity_replays_and_restrictions() {
    let f = fixture()["season"].take();
    for (key, value) in [
        ("/data/info/upper/mid", json!(43)),
        ("/data/info/id", json!(54)),
        ("/data/info/season_type", json!(2)),
        ("/data/info/media_count", json!(2)),
        ("/data/medias/1/bvid", json!("BV1Aa2Bb3Cc4")),
    ] {
        let mut bad = f.clone();
        *bad.pointer_mut(key).unwrap() = value;
        assert!(resolve(SEASON, [reply("pn=1&", &bad)]).await.is_err());
    }
    let mut first = f.clone();
    first["data"]["info"]["media_count"] = json!(6);
    for second in [&first, &f] {
        assert!(
            resolve(SEASON, [reply("pn=1&", &first), reply("pn=2&", second)])
                .await
                .is_err()
        );
    }
    let mut paid = f.clone();
    paid["data"]["info"]["is_pay_season"] = json!(true);
    assert!(matches!(
        resolve(SEASON, [reply("pn=1&", &paid)]).await,
        Err(ExtractError::AuthenticationRequired(_))
    ));
    let blocked = resolve(SEASON, [reply("pn=1&", &json!({"code":-352}))])
        .await
        .unwrap_err();
    assert!(blocked.to_string().contains("-352"));
    assert!(!matches!(blocked, ExtractError::AuthenticationRequired(_)));
}

#[tokio::test]
async fn bilibili_list_distinguishes_omission_from_confirmed_unavailability() {
    let f = fixture();
    let r = resolve(
        LIST,
        [reply("pn=1", &f["lists"][0]), reply("pn=2", &f["lists"][1])],
    )
    .await
    .unwrap();
    assert_eq!(r.children.len(), 7);
    assert_eq!(r.children[1].kind, MediaKind::Playlist);
    assert_eq!(r.children[3].kind, MediaKind::Playlist);
    let last = r.children.last().unwrap();
    assert_eq!(last.identity.content_id.as_str(), "BV0000000008");
    assert_eq!(last.collection.as_ref().unwrap().index, Some(8));
    let warning = r.extra_metadata[PLAYLIST_INCOMPLETE_KEY].as_str().unwrap();
    assert!(warning.contains("9") && warning.contains("8") && warning.contains("1 sem ID"));
    assert!(warning.contains("BV0000000007") && warning.contains("posição 7"));
    assert!(r.children.iter().all(|c| c.formats.is_empty()));
}

fn page(n: u64, start: u64, size: u64, total: u64, more: bool) -> (String, u16, String) {
    let media: Vec<_> = (start..start + size)
        .map(|i| json!({"bvid":format!("BV{i:010}"),"type":2,"attr":0}))
        .collect();
    reply(
        &format!("pn={n}"),
        &json!({"code":0,"data":{"info":{"id":123,"media_count":total,"title":"Lista"},"medias":media,"has_more":more}}),
    )
}

#[tokio::test]
async fn bilibili_no_page_cap_and_empty_middle_page() {
    let mut pages = VecDeque::new();
    for i in 0..250 {
        pages.push_back(page(i + 1, 20 * i + 1, 20, 5001, true));
    }
    pages.push_back(page(251, 5001, 1, 5001, false));
    let r = resolve(LIST, pages).await.unwrap();
    assert_eq!(r.children.len(), 5001);
    assert_eq!(
        r.children[5000].identity.content_id.as_str(),
        "BV0000005001"
    );
    let r = resolve(
        LIST,
        [
            page(1, 1, 20, 41, true),
            page(2, 21, 0, 41, true),
            page(3, 41, 1, 41, false),
        ],
    )
    .await
    .unwrap();
    assert_eq!(r.children.len(), 21);
    assert_eq!(r.children[20].identity.content_id.as_str(), "BV0000000041");
}

#[tokio::test]
async fn bilibili_rejects_repeated_or_stalled_pages() {
    for end in [page(2, 1, 1, 40, false), page(2, 2, 0, 40, true)] {
        assert!(resolve(LIST, [page(1, 1, 1, 40, true), end]).await.is_err());
    }
    for bad in [json!({"id":321}), json!({"id":123,"media_count":0})] {
        let data = json!({"code":0,"data":{"info":bad,"medias":[],"has_more":false}});
        assert!(resolve(LIST, [reply("pn=1", &data)]).await.is_err());
    }
}

#[tokio::test]
async fn bilibili_live_uses_current_quality_and_validates_window() {
    let f = fixture();
    let r = resolve(
        LIVE,
        [
            reply("room_init?id=6", &f["room"]),
            reply("getRoomPlayInfo?room_id=12&", &f["live"]),
            (
                "https://edge0.bilivideo.com/sample/ts-avc.m3u8?quality=250&test=1".into(),
                200,
                HLS.into(),
            ),
        ],
    )
    .await
    .unwrap();
    assert_eq!(r.identity.content_id.as_str(), "live_12_100");
    assert_eq!(r.kind, MediaKind::LiveStream);
    assert_eq!(r.extra_metadata["current_qn"], 250);
    assert_eq!(r.extra_metadata["requested_qn"], 10000);
    assert!((r.extra_metadata["window_seconds"].as_f64().unwrap() - 5.954).abs() < 0.001);
    let (plan, _) = select_plan_for_resource(&r, &FormatPolicy::BestQuality, true).unwrap();
    assert_eq!(plan.len(), 1);
    assert_eq!(plan[0].protocol, Protocol::Hls);
    assert_eq!(plan[0].format_id, "hls-ts-avc-250");
    assert!(plan[0].http_headers.is_none());
    assert_eq!(
        plan[0].extra.as_ref().unwrap()["hls_start_at_live_edge"],
        true
    );
}

#[tokio::test]
async fn bilibili_live_twelve_seconds_across_sliding_windows() {
    use savor_domain::{
        ids::{JobId, PlanId},
        plan::PlannedArtifact,
    };
    use savor_download::{hls::HlsDownloader, Downloader, TransferContext};
    use savor_net::{http_client::HttpResponse, mock_client::MockHttpClient};
    use std::{fmt::Write, sync::Arc, time::Duration};

    // EXTINF reais em milissegundos. Cada byte de saída identifica um segmento.
    let ms = [2967_u32, 2986, 2967, 2987, 2987, 2967, 2987];
    let window = |start: usize| {
        let mut body = format!("#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXT-X-MEDIA-SEQUENCE:{start}\n");
        for (i, &duration) in ms.iter().enumerate().skip(start).take(3) {
            writeln!(body, "#EXTINF:{:.3},\n{i}.ts", f64::from(duration) / 1000.).unwrap();
        }
        body
    };
    let f = fixture();
    let r = resolve(
        LIVE,
        [
            reply("room_init", &f["room"]),
            reply("getRoomPlayInfo", &f["live"]),
            ("ts-avc.m3u8".into(), 200, window(0)),
        ],
    )
    .await
    .unwrap();
    assert!((r.extra_metadata["window_seconds"].as_f64().unwrap() - 8.920).abs() < 0.001);
    let format = r.formats.into_iter().next().unwrap();
    let url = format.url.clone().unwrap();
    let http = Arc::new(MockHttpClient::new());
    let mut next = 0;
    for start in [0, 1, 2, 4] {
        http.push_response(HttpResponse::new(
            200,
            url.as_str(),
            window(start).into_bytes(),
        ));
        for i in next..start + 3 {
            let part = url.as_url().join(&format!("{i}.ts")).unwrap();
            http.push_response(HttpResponse::new(
                200,
                part.as_str(),
                vec![u8::try_from(i).unwrap()],
            ));
        }
        next = start + 3;
    }
    let temp = tempfile::tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let plan = PlanId::new();
    let artifact = PlannedArtifact::new(plan, url, format, "live.ts");
    let path = ctx
        .staging_area(JobId::from_uuid(*plan.as_uuid()))
        .staged_artifact_path(artifact.id);
    HlsDownloader::new(http)
        .with_live_poll_interval(Duration::from_millis(1))
        .with_max_live_polls(4)
        .with_max_live_duration(Duration::from_secs(12))
        .transfer(ctx, artifact)
        .await
        .unwrap();
    let recorded = std::fs::read(path).unwrap();
    let actual_ms: u32 = recorded.iter().map(|&i| ms[usize::from(i)]).sum();
    assert_eq!(actual_ms, 11907);
    assert_eq!(recorded, [0, 1, 2, 3]);
}

#[tokio::test]
async fn bilibili_rejects_bad_live_state_and_unsafe_segments() {
    let f = fixture();
    for status in [0, 2] {
        let mut room = f["room"].clone();
        room["data"]["live_status"] = json!(status);
        assert!(resolve(LIVE, [reply("room_init", &room)]).await.is_err());
    }
    for (field, value) in [("live_status", 0), ("live_time", 101), ("room_id", 13)] {
        let mut changed = f["live"].clone();
        changed["data"][field] = json!(value);
        assert!(resolve(
            LIVE,
            [
                reply("room_init", &f["room"]),
                reply("getRoomPlayInfo", &changed)
            ]
        )
        .await
        .is_err());
    }
    for (manifest, drm) in [
        (format!("{HLS}#EXT-X-ENDLIST\n"), false),
        (
            HLS.replace("one.ts", "https://outside.invalid/segment.ts"),
            false,
        ),
        (
            HLS.replace("#EXT-X-MEDIA-SEQUENCE:22", "#EXT-X-KEY:METHOD=SAMPLE-AES"),
            true,
        ),
        ("#EXTM3U\n".to_owned(), false),
    ] {
        let err = resolve(
            LIVE,
            [
                reply("room_init", &f["room"]),
                reply("getRoomPlayInfo", &f["live"]),
                ("ts-avc.m3u8".into(), 200, manifest),
            ],
        )
        .await
        .unwrap_err();
        assert_eq!(matches!(err, ExtractError::DrmProtected(_)), drm);
    }
}
#[tokio::test]
async fn bilibili_http_errors_and_business_errors_are_distinct() {
    for (status, code, reason) in [
        (403, 0, "403"),
        (429, 0, "429"),
        (503, 0, "503"),
        (200, -352, "-352"),
        (200, -404, "-404"),
        (200, -400, "-400"),
        (200, 62002, "62002"),
        (200, 60004, "60004"),
    ] {
        let body = json!({"code":code,"message":"do-not-print","data":[]});
        let err = resolve(VIDEO, [("/view?".into(), status, body.to_string())])
            .await
            .unwrap_err();
        assert!(!matches!(err, ExtractError::AuthenticationRequired(_)));
        assert!(!err.to_string().contains("do-not-print"));
        assert!(err.to_string().contains(reason));
    }
    for (status, code) in [(401, 0), (200, -101)] {
        let err = resolve(
            VIDEO,
            [("/view?".into(), status, json!({"code":code}).to_string())],
        )
        .await
        .unwrap_err();
        assert!(matches!(err, ExtractError::AuthenticationRequired(_)));
    }
}

#[tokio::test]
async fn bilibili_no_preview_drm_wrong_id_or_incomplete_pair() {
    let f = fixture();
    for (pointer, val, tag) in [
        ("/data/is_preview", json!(1), "auth"),
        ("/data/is_drm", json!(true), "drm"),
        ("/data/dash/video/0/drm", json!(true), "drm"),
        ("/data/dash/audio", json!([]), "bad"),
        ("/data/dash/video", json!([]), "bad"),
        (
            "/data/dash/audio/0/baseUrl",
            json!("https://upos-hz-mirrorakam.akamaized.net.invalid/a.m4s"),
            "bad",
        ),
        (
            "/data/dash/video/0/baseUrl",
            json!("http://edge.bilivideo.com/video.m4s"),
            "bad",
        ),
        ("/data/timelength", json!(2000), "bad"),
        ("/data/cid", json!(43), "bad"),
    ] {
        let mut play = f["play"].clone();
        let (path, field) = pointer.rsplit_once('/').unwrap();
        play.pointer_mut(path).unwrap()[field] = val;
        let err = resolve(
            VIDEO,
            [reply("view?", &f["video"]), reply("playurl", &play)],
        )
        .await
        .unwrap_err();
        let got = match err {
            ExtractError::AuthenticationRequired(_) => "auth",
            ExtractError::DrmProtected(_) => "drm",
            ExtractError::ExtractionFailed(_) => "bad",
            _ => "unexpected",
        };
        assert_eq!(got, tag);
    }
}
#[tokio::test]
async fn bilibili_refresh_keeps_cid_codec_and_format() {
    let mut f = fixture();
    let r = resolve(
        VIDEO,
        [
            reply("view?", &f["video"]),
            reply("playurl", &f["play"]),
            lower_progressive(),
        ],
    )
    .await
    .unwrap();
    let first = r
        .formats
        .iter()
        .find(|t| t.format_id == "video-32-avc1.640033")
        .unwrap();
    let req = RefreshRequest::new(
        r.identity,
        first.url.clone().unwrap(),
        first.format_id.clone(),
    );
    let new = "https://edge.bilivideo.com/new.m4s";
    f["play"]["data"]["dash"]["video"][0]["baseUrl"] = json!(new);
    for same in [true, false] {
        if !same {
            f["play"]["data"]["dash"]["video"]
                .as_array_mut()
                .unwrap()
                .remove(0);
        }
        let http = Replies(Mutex::new(
            [
                reply("view?", &f["video"]),
                reply("cid=11", &f["play"]),
                lower_progressive(),
            ]
            .into(),
        ));
        let fresh = BilibiliExtractor::new()
            .refresh_media_url(
                ExtractContext {
                    http: &http,
                    ..Default::default()
                },
                req.clone(),
            )
            .await;
        if same {
            let fresh = fresh.unwrap();
            assert_eq!(fresh.media_url.as_str(), new);
            assert_eq!(fresh.headers["referer"], "https://www.bilibili.com/");
        } else {
            assert!(fresh.is_err());
        }
    }
}

struct Online(savor_net::NativeHttpClient);
#[async_trait::async_trait]
impl ExtractorHttpClient for Online {
    async fn get(&self, req: ExtractorHttpRequest) -> Result<ExtractorHttpResponse, ExtractError> {
        use savor_net::{HttpClient, HttpRequest};
        assert_eq!(req.headers["user-agent"], "Savor/1.0");
        let mut request = HttpRequest::get(req.url);
        if req.headers.contains_key("range") {
            assert_eq!(req.headers.len(), 3);
            assert_eq!(req.headers["referer"], "https://www.bilibili.com/");
        } else {
            assert_eq!(req.headers.len(), 1);
        }
        for (k, v) in req.headers {
            request = request.with_header(k, v);
        }
        let r = self
            .0
            .send(request)
            .await
            .map_err(|_| ExtractError::ExtractionFailed("Falha de transporte".into()))?;
        Ok(ExtractorHttpResponse {
            status_code: r.status_code,
            body: r.body,
            headers: r
                .headers
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
            final_url: r.final_url,
        })
    }
}

async fn online(url: &str) -> ResolvedResource {
    let client = Online(savor_net::NativeHttpClient::new(
        savor_net::SsrfPolicy::default(),
        std::time::Duration::from_secs(20),
    ));
    BilibiliExtractor::new()
        .resolve(
            ExtractContext {
                http: &client,
                ..Default::default()
            },
            CanonicalUrl::parse(url).ok().unwrap(),
        )
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requer BILIBILI_PUBLIC_COLLECTION com uma coleção pública completa"]
async fn bilibili_online_collection() {
    let url = std::env::var("BILIBILI_PUBLIC_COLLECTION").unwrap();
    let list = online(&url).await;
    assert_eq!(list.kind, MediaKind::Playlist);
    assert!(list.identity.content_id.as_str().starts_with("season_"));
    assert!(!list.children.is_empty());
    assert!(list.extra_metadata[PLAYLIST_INCOMPLETE_KEY].is_null());
    for (i, member) in list.children.iter().enumerate() {
        let pos = member.collection.as_ref().unwrap();
        assert_eq!(pos.index, Some(i as u64 + 1));
        assert_eq!(pos.total_items, Some(list.children.len() as u64));
        let video = online(member.canonical_url.as_str()).await;
        if video.kind == MediaKind::Playlist {
            assert!(!video.children.is_empty());
            for part in video.children {
                let item = online(part.canonical_url.as_str()).await;
                assert!(item.identity == part.identity);
                assert_public_720p(&item);
            }
        } else {
            assert_public_720p(&video);
        }
    }
}

fn assert_public_720p(item: &ResolvedResource) {
    let (best, steps) = select_plan_for_resource(item, &FormatPolicy::BestQuality, true).unwrap();
    assert_eq!(best.len(), 1);
    assert!(steps.is_empty());
    assert_eq!(best[0].format_id, "mp4-64");
    assert_eq!(best[0].resolution, Some(Resolution::new(1280, 720)));
    assert_eq!(best[0].vcodec.as_deref(), Some("avc1"));
    assert_eq!(best[0].acodec.as_deref(), Some("mp4a"));
}

#[tokio::test]
#[ignore = "requer as páginas públicas do Bilibili"]
async fn bilibili_online_video_and_parts() {
    let single = online("https://www.bilibili.com/video/BV1jc5x6zEuB/").await;
    let list = online("https://www.bilibili.com/video/BV1Zs411o7Ee/").await;
    assert_eq!(list.children.len(), 2);
    assert_public_720p(&single);
    for (i, child) in list.children.into_iter().enumerate() {
        let part = online(child.canonical_url.as_str()).await;
        assert!(part.identity == child.identity);
        if i == 0 {
            assert_public_720p(&part);
            continue;
        }
        // Na segunda parte o MP4 só oferece 360p. O par DASH chega a 480p.
        let (best, steps) =
            select_plan_for_resource(&part, &FormatPolicy::BestQuality, true).unwrap();
        assert_eq!((best.len(), steps.len()), (2, 1));
        assert!(best[0].is_video_only() && best[1].is_audio_only());
        assert_eq!(best[0].resolution, Some(Resolution::new(852, 480)));
        assert_eq!(
            best[0].bitrate,
            part.formats
                .iter()
                .filter(|f| f.resolution == best[0].resolution)
                .filter_map(|f| f.bitrate)
                .max()
        );
        assert_eq!(
            best[1].bitrate,
            part.formats
                .iter()
                .filter(|f| f.is_audio_only())
                .filter_map(|f| f.bitrate)
                .max()
        );
    }
}

#[tokio::test]
#[ignore = "requer a transmissão pública no ar"]
async fn bilibili_online_live() {
    let r = online(LIVE).await;
    assert_eq!(r.kind, MediaKind::LiveStream);
    assert!(r.extra_metadata["window_seconds"].as_f64().unwrap() > 0.);
    println!(
        "Qualidade recebida {} e janela de {} s",
        r.extra_metadata["current_qn"], r.extra_metadata["window_seconds"]
    );
}

#[tokio::test]
#[ignore = "requer BILIBILI_PUBLIC_LIST com URL pública de favoritos"]
async fn bilibili_online_favorites() {
    let url = std::env::var("BILIBILI_PUBLIC_LIST").unwrap();
    let r = online(&url).await;
    assert_eq!(r.kind, MediaKind::Playlist);
    assert!(!r.children.is_empty());
    println!(
        "Itens resolvíveis {} e aviso de lista incompleta {}",
        r.children.len(),
        r.extra_metadata[PLAYLIST_INCOMPLETE_KEY].is_string()
    );
    let mut pending: VecDeque<_> = r.children.into();
    let (mut count, mut below) = (0, 0);
    while let Some(entry) = pending.pop_front() {
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        let item = online(entry.canonical_url.as_str()).await;
        if item.kind == MediaKind::Playlist {
            assert!(!item.children.is_empty());
            pending.extend(item.children);
            continue;
        }
        let (best, _) = select_plan_for_resource(&item, &FormatPolicy::BestQuality, true).unwrap();
        let maximum = item
            .formats
            .iter()
            .filter(|t| t.vcodec.is_some())
            .map(|t| (t.resolution.unwrap().total_pixels(), t.bitrate))
            .max()
            .unwrap();
        assert_eq!(
            (best[0].resolution.unwrap().total_pixels(), best[0].bitrate),
            maximum
        );
        if best.len() == 1 {
            assert!(best[0].format_id.starts_with("mp4-"));
            assert_eq!(best[0].vcodec.as_deref(), Some("avc1"));
            assert_eq!(best[0].acodec.as_deref(), Some("mp4a"));
        } else {
            assert!(best.len() == 2 && best[0].is_video_only() && best[1].is_audio_only());
            assert_eq!(
                best[1].bitrate,
                item.formats
                    .iter()
                    .filter(|t| t.is_audio_only())
                    .filter_map(|t| t.bitrate)
                    .max()
            );
        }
        count += 1;
        if item.extra_metadata["quality_below_reported"] == true {
            below += 1;
        }
    }
    println!("{count} planos com áudio, {below} abaixo do código de qualidade informado");
}

#[tokio::test]
async fn bilibili_live_will_not_silently_drop_quality_or_change_broadcast() {
    let mut f = fixture();
    let mut higher = f["live"].clone();
    higher["data"]["playurl_info"]["playurl"]["stream"][0]["format"][0]["codec"][0]["current_qn"] =
        json!(400);
    let e = resolve(
        LIVE,
        [
            reply("room_init", &f["room"]),
            reply("getRoomPlayInfo", &higher),
        ],
    )
    .await
    .unwrap_err();
    assert!(e.to_string().contains("maior qualidade"));
    let manifest = || ("ts-avc.m3u8".into(), 200, HLS.into());
    let old = resolve(
        LIVE,
        [
            reply("room_init", &f["room"]),
            reply("getRoomPlayInfo", &f["live"]),
            manifest(),
        ],
    )
    .await
    .unwrap();
    let req = RefreshRequest::new(
        old.identity,
        old.formats[0].url.clone().unwrap(),
        old.formats[0].format_id.clone(),
    );
    for k in ["room", "live"] {
        f[k]["data"]["live_time"] = json!(200);
    }
    let http = Replies(Mutex::new(
        [
            reply("room_init?id=12", &f["room"]),
            reply("getRoomPlayInfo", &f["live"]),
            manifest(),
        ]
        .into(),
    ));
    let err = BilibiliExtractor::new()
        .refresh_media_url(
            ExtractContext {
                http: &http,
                ..Default::default()
            },
            req,
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("identidade"));
}

#[tokio::test]
#[ignore = "requer o CDN público e ffprobe. Valida as duas faixas completas do exemplo curto em memória"]
async fn bilibili_cdn_original() {
    use savor_net::{HttpClient, HttpRequest, NativeHttpClient, SsrfPolicy};
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut resource = online("https://www.bilibili.com/video/BV1jc5x6zEuB/").await;
    resource.formats.retain(|f| f.format_id != "mp4-64");
    let (tracks, _) =
        select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true).unwrap();
    assert_eq!(tracks.len(), 2);
    let client = NativeHttpClient::new(SsrfPolicy::default(), std::time::Duration::from_secs(20));
    for track in tracks {
        let uri = track.url.unwrap();
        let referer = &track.http_headers.as_ref().unwrap()["referer"];
        assert_eq!(referer, "https://www.bilibili.com/");
        // Mesmo intervalo inicial do motor HTTP. A amostra curta cabe em um bloco por faixa.
        let r = client
            .send(
                HttpRequest::get(uri.as_str())
                    .with_header("user-agent", "Savor/1.0")
                    .with_header("referer", referer)
                    .with_header("range", "bytes=0-5242879"),
            )
            .await
            .ok()
            .unwrap();
        assert!(matches!(r.status_code, 200 | 206), "HTTP {}", r.status_code);
        if r.status_code == 206 {
            let size = r.body.len();
            let full = format!("bytes 0-{}/{size}", size.saturating_sub(1));
            assert!(r.headers.get("content-range") == Some(full.as_str()));
        }
        assert!(r.final_url == uri.as_str());
        assert_eq!(r.body.get(4..8), Some(b"ftyp".as_slice()));
        let mut probe = Command::new("ffprobe")
            .args([
                "-v",
                "quiet",
                "-protocol_whitelist",
                "pipe",
                "-f",
                "mov",
                "-count_packets",
                "-show_entries",
                "stream=codec_type,width,height,channels,duration,nb_read_packets",
                "-of",
                "json",
                "pipe:0",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        probe.stdin.take().unwrap().write_all(&r.body).unwrap();
        let out = probe.wait_with_output().unwrap();
        assert!(out.status.success());
        let parsed: Value = serde_json::from_slice(&out.stdout).unwrap();
        let stream = &parsed["streams"][0];
        let duration = stream["duration"].as_str().unwrap().parse::<f64>().unwrap();
        assert!((duration - 63.251).abs() < 0.2);
        assert!(
            stream["nb_read_packets"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
                > 100
        );
        if let Some(size) = track.resolution {
            assert!(
                stream["codec_type"] == "video"
                    && stream["width"] == size.width
                    && stream["height"] == size.height
            );
        } else {
            assert!(stream["codec_type"] == "audio" && stream["channels"] == 2);
        }
        println!(
            "HTTP {}, {} bytes, {:.3} s",
            r.status_code,
            r.body.len(),
            duration
        );
    }
}
