#![allow(clippy::unwrap_used)]

use std::collections::VecDeque;
use std::sync::Mutex;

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
use savor_extractors::{youtube::PLAYLIST_INCOMPLETE_KEY, OdyseeExtractor};
use serde_json::{json, Value};

const VIDEO: &str = "https://odysee.com/filme:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DOWNLOAD: &str =
    "https://odysee.com/$/download/filme/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const URI: &str = "lbry://filme#aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const LIST: &str = "https://odysee.com/$/playlist/dddddddddddddddddddddddddddddddddddddddd";

fn fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/extractors/odysee")
        .join(format!("{name}.json"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

// Índice MP4 sintético. Os recortes JSON não contêm bytes de mídia.
fn atom(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    [
        ((data.len() + 8) as u32).to_be_bytes().as_slice(),
        name,
        data,
    ]
    .concat()
}
fn track(kind: &[u8; 4], codec: &[u8; 4]) -> Vec<u8> {
    let handler = atom(b"hdlr", &[&[0u8; 8][..], kind].concat());
    let entry = atom(codec, &[0; 32]);
    let stsd = atom(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1][..], &entry].concat());
    let minf = atom(b"minf", &atom(b"stbl", &stsd));
    atom(b"trak", &atom(b"mdia", &[handler, minf].concat()))
}
fn index() -> Vec<u8> {
    atom(
        b"moov",
        &[track(b"vide", b"avc1"), track(b"soun", b"mp4a")].concat(),
    )
}

#[derive(Default)]
struct Http {
    replies: Mutex<VecDeque<Value>>,
    requests: Mutex<Vec<Value>>,
    mp4: Vec<u8>,
    tail: bool,
    wrong_redirect: bool,
}
impl Http {
    fn new(responses: impl Into<VecDeque<Value>>) -> Self {
        Self {
            replies: Mutex::new(responses.into()),
            mp4: index(),
            ..Self::default()
        }
    }
    fn context(&self) -> ExtractContext<'_> {
        ExtractContext {
            http: self,
            user_agent: Some("ignorado"),
            ..Default::default()
        }
    }
    async fn resolve(&self, url: &str) -> Result<ResolvedResource, ExtractError> {
        let result = OdyseeExtractor::new()
            .resolve(self.context(), CanonicalUrl::parse(url).unwrap())
            .await;
        assert!(self.replies.lock().unwrap().is_empty());
        result
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for Http {
    async fn post(&self, r: ExtractorHttpRequest) -> Result<ExtractorHttpResponse, ExtractError> {
        assert_eq!(r.headers["user-agent"], "Savor/1.0");
        assert_eq!(r.headers["content-type"], "application/json");
        assert_eq!(r.headers.len(), 2);
        let body: Value = serde_json::from_slice(&r.body.unwrap()).unwrap();
        assert_eq!(
            r.url,
            format!(
                "https://api.na-backend.odysee.com/api/v1/proxy?m={}",
                body["method"].as_str().unwrap()
            )
        );
        assert_eq!(body["id"], 1);
        self.requests.lock().unwrap().push(body);
        let reply = self.replies.lock().unwrap().pop_front().unwrap();
        Ok(ExtractorHttpResponse {
            status_code: 200,
            final_url: r.url,
            body: reply.to_string().into_bytes(),
            ..Default::default()
        })
    }
    async fn get(&self, r: ExtractorHttpRequest) -> Result<ExtractorHttpResponse, ExtractError> {
        assert_eq!(r.headers["user-agent"], "Savor/1.0");
        if r.url == "https://odysee.com/" {
            assert_eq!(r.headers.len(), 1);
            return Ok(ExtractorHttpResponse {
                status_code: 200,
                final_url: r.url,
                ..Default::default()
            });
        }
        assert_eq!(r.headers.len(), 3);
        assert_eq!(r.headers["referer"], "https://odysee.com/");
        assert_eq!(r.url, DOWNLOAD);
        let target = fixture("get")["result"]["streaming_url"]
            .as_str()
            .unwrap()
            .to_owned();
        let final_url = if self.wrong_redirect {
            format!("{target}.other?download=true")
        } else {
            format!("{target}?download=true")
        };
        let mut prefix = atom(b"ftyp", b"isom");
        let offset = if self.tail {
            6182466 - self.mp4.len()
        } else {
            prefix.len()
        };
        if self.tail {
            prefix.extend_from_slice(&((offset - prefix.len()) as u32).to_be_bytes());
            prefix.extend_from_slice(b"mdat");
        } else {
            prefix.extend_from_slice(&self.mp4);
        }
        let (a, b) = r.headers["range"]
            .strip_prefix("bytes=")
            .unwrap()
            .split_once('-')
            .unwrap();
        let (start, end) = (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap());
        assert!(end < 6182466 && end - start < 8192);
        let body = if start == 0 {
            prefix.resize(8192, 0);
            prefix
        } else {
            self.mp4[start - offset..=end - offset].to_vec()
        };
        let content_range = format!("bytes {start}-{}/6182466", start + body.len() - 1);
        Ok(ExtractorHttpResponse {
            status_code: 206,
            body,
            headers: [
                ("content-range".into(), content_range),
                ("content-type".into(), "video/mp4".into()),
            ]
            .into(),
            final_url,
        })
    }
}

#[tokio::test]
async fn original_has_video_and_audio_with_index_at_either_end() {
    for tail in [false, true] {
        let http = Http {
            tail,
            ..Http::new([fixture("video"), fixture("get")])
        };
        let video = http.resolve(VIDEO).await.unwrap();
        assert_eq!(video.canonical_url.as_str(), VIDEO);
        assert_eq!(video.title, "Filme de exemplo");
        let (selected, _) =
            select_plan_for_resource(&video, &FormatPolicy::BestQuality, true).unwrap();
        assert_eq!(selected.len(), 1);
        let fmt = &selected[0];
        assert_eq!(fmt.protocol, Protocol::Direct);
        assert_eq!(fmt.url.as_ref().unwrap().as_str(), DOWNLOAD);
        assert_eq!(fmt.resolution, Some(Resolution::new(1280, 720)));
        assert_eq!(fmt.byte_count.unwrap().as_u64(), 6182466);
        assert_eq!(fmt.vcodec.as_deref(), Some("avc1"));
        assert_eq!(fmt.acodec.as_deref(), Some("mp4a"));
        let requests = http.requests.lock().unwrap();
        assert_eq!(requests[0]["params"], json!({"urls":[URI]}));
        assert_eq!(requests[1]["params"], json!({"uri":URI}));
    }
}

#[tokio::test]
async fn download_must_redirect_to_the_resolved_original() {
    let http = Http {
        wrong_redirect: true,
        ..Http::new([fixture("video"), fixture("get")])
    };
    assert!(http.resolve(VIDEO).await.is_err());
}

#[tokio::test]
async fn reads_only_missing_part_of_large_index() {
    let mp4 = atom(
        b"moov",
        &[
            atom(b"free", &[0; 9000]),
            track(b"vide", b"avc1"),
            track(b"soun", b"mp4a"),
        ]
        .concat(),
    );
    for tail in [false, true] {
        let http = Http {
            mp4: mp4.clone(),
            tail,
            ..Http::new([fixture("video"), fixture("get")])
        };
        assert!(http.resolve(VIDEO).await.is_ok());
    }
}

#[tokio::test]
async fn routes_bind_prefix_and_channel_and_reject_invalid_paths() {
    let ext = OdyseeExtractor::new();
    for path in [
        "/filme:aaaa",
        "/@canal:8/filme:a",
        "/$/embed/filme/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ] {
        let raw = format!("https://odysee.com{path}?lid=ignorado");
        assert_eq!(
            ext.matches(&CanonicalUrl::parse(&raw).unwrap()),
            MatchScore::Exact(100)
        );
        let uri = if path.contains("embed") {
            URI.into()
        } else {
            format!("lbry://{}", path[1..].replace(':', "#"))
        };
        let mut claim = fixture("video")["result"][URI].take();
        claim["signing_channel"] = json!({"name":"@canal","claim_id":"8".repeat(40)});
        let resolved = json!({"jsonrpc":"2.0","id":1,"result":{(uri.clone()):claim}});
        let http = Http::new([resolved.clone(), fixture("get")]);
        let item = http.resolve(&raw).await.unwrap();
        assert_eq!(item.canonical_url.as_str(), VIDEO);
        assert_eq!(http.requests.lock().unwrap()[0]["params"]["urls"][0], uri);
        let mut wrong = resolved;
        if path.contains("@canal") {
            wrong["result"][&uri]["signing_channel"]["claim_id"] = "9".repeat(40).into();
        } else {
            wrong["result"][&uri]["claim_id"] = "e".repeat(40).into();
        }
        assert!(Http::new([wrong]).resolve(&raw).await.is_err());
    }
    for bad in [
        "https://odysee.com.invalid/filme",
        "https://odysee.com:9443/filme",
        "http://odysee.com/filme",
        "https://odysee.com/@canal:1",
        "https://odysee.com/filme:zz",
        "https://odysee.com/filme%2fextra",
        "https://odysee.com/$/list/queue",
        "https://odysee.com/$/playlist/abc",
        "https://odysee.com/$/embed/filme/abc",
    ] {
        assert!(matches!(
            Http::default().resolve(bad).await,
            Err(ExtractError::UnsupportedUrl(_))
        ));
    }
    assert_eq!(
        ext.matches(&CanonicalUrl::parse("https://odysee.com.invalid/filme").unwrap()),
        MatchScore::None
    );
}

#[tokio::test]
async fn missing_restricted_or_source_less_claim_never_requests_media() {
    let missing = format!(
        "https://odysee.com/savor-teste-inexistente:{}",
        "0".repeat(40)
    );
    assert!(Http::new([fixture("unavailable")])
        .resolve(&missing)
        .await
        .is_err());
    assert!(
        Http::new([json!({"jsonrpc":"2.0","id":1,"error":{"code":-32603}})])
            .resolve(VIDEO)
            .await
            .is_err()
    );
    for (key, value) in [
        ("tags", json!(["c:members-only"])),
        ("tags", json!(["c:unlisted"])),
        ("fee", json!({"amount":"1"})),
        ("tags", json!(["c:purchase"])),
    ] {
        let mut response = fixture("video");
        response["result"][URI]["value"][key] = value;
        assert!(matches!(
            Http::new([response]).resolve(VIDEO).await,
            Err(ExtractError::AuthenticationRequired(_))
        ));
    }
    let mut live = fixture("video");
    live["result"][URI]["value"]["source"] = Value::Null;
    assert!(Http::new([live]).resolve(VIDEO).await.is_err());
    for url in [
        "https://player.odycdn.com.invalid/file.mp4",
        "https://player.odycdn.com/v6/streams/other/cccccc.mp4",
        "https://player.odycdn.com/preview.mp4",
    ] {
        let mut get = fixture("get");
        get["result"]["streaming_url"] = url.into();
        assert!(Http::new([fixture("video"), get])
            .resolve(VIDEO)
            .await
            .is_err());
    }
}

#[tokio::test]
async fn mp4_without_audio_with_invalid_size_or_protected_track_fails() {
    for mp4 in [
        atom(b"moov", &track(b"vide", b"avc1")),
        atom(b"moov", &track(b"soun", b"mp4a")),
        atom(b"moov", &[0; 8]),
        vec![255; 16],
    ] {
        let http = Http {
            mp4,
            ..Http::new([fixture("video"), fixture("get")])
        };
        assert!(http.resolve(VIDEO).await.is_err());
    }
    let http = Http {
        mp4: atom(b"moov", &track(b"soun", b"enca")),
        ..Http::new([fixture("video"), fixture("get")])
    };
    assert!(matches!(
        http.resolve(VIDEO).await,
        Err(ExtractError::DrmProtected(_))
    ));
}

#[tokio::test]
async fn playlist_restores_seven_positions_across_three_pages() {
    let http = Http::new(["playlist", "page_1", "page_2", "page_3"].map(fixture));
    let list = http
        .resolve(&LIST.replace("playlist", "list"))
        .await
        .unwrap();
    assert_eq!(list.kind, MediaKind::Playlist);
    assert_eq!(list.canonical_url.as_str(), LIST);
    assert_eq!(list.children.len(), 7);
    let source = fixture("playlist");
    let ids = &source["result"]["items"][0]["value"]["claims"];
    for (i, child) in list.children.iter().enumerate() {
        assert_eq!(child.identity.content_id.as_str(), ids[i]);
        assert_eq!(
            child.canonical_url.as_str(),
            format!(
                "https://odysee.com/filme-{}:{}",
                i + 1,
                child.identity.content_id
            )
        );
        let pos = child.collection.as_ref().unwrap();
        assert_eq!(pos.index, Some(i as u64 + 1));
        assert_eq!(pos.total_items, Some(7));
        assert!(child.formats.is_empty());
    }
    let requests = http.requests.lock().unwrap();
    for (i, r) in requests[1..].iter().enumerate() {
        assert_eq!(r["method"], "claim_search");
        assert_eq!(&r["params"]["claim_ids"], ids);
        assert_eq!(r["params"]["page"], i + 1);
    }
}

fn page(items: Vec<Value>) -> Value {
    let n = items.len();
    json!({"jsonrpc":"2.0","id":1,"result":{"page":1,"page_size":n,"total_pages":1,"total_items":n,"items":items}})
}

#[tokio::test]
async fn playlist_child_resolves_original_when_its_turn_arrives() {
    let mut info = fixture("playlist");
    let claim = fixture("video")["result"][URI].take();
    let id = &claim["claim_id"];
    info["result"]["items"][0]["value"]["claims"] = json!(["f".repeat(40), id]);
    let http = Http::new([info, page(vec![claim])]);
    let list = http.resolve(LIST).await.unwrap();
    assert_eq!(list.children.len(), 1);
    assert_eq!(list.children[0].collection.as_ref().unwrap().index, Some(2));
    assert!(list.extra_metadata[PLAYLIST_INCOMPLETE_KEY]
        .as_str()
        .unwrap()
        .contains('1'));
    let child = &list.children[0];
    let http = Http::new([fixture("video"), fixture("get")]);
    let video = http.resolve(child.canonical_url.as_str()).await.unwrap();
    assert_eq!(video.identity, child.identity);
    let (selected, _) =
        select_plan_for_resource(&video, &FormatPolicy::BestQuality, false).unwrap();
    assert_eq!(selected[0].resolution, Some(Resolution::new(1280, 720)));
    assert_eq!(selected[0].acodec.as_deref(), Some("mp4a"));
}

#[tokio::test]
async fn playlist_over_one_hundred_batches_reaches_last_item() {
    let ids: Vec<_> = (1..=5001).map(|n| format!("{n:040x}")).collect();
    let mut info = fixture("playlist");
    info["result"]["items"][0]["value"]["claims"] = json!(ids);
    let mut replies = vec![info];
    for batch in ids.chunks(50) {
        replies.push(page(batch.iter().rev().map(|id|json!({"claim_id":id,"name":"filme","value_type":"stream","value":{"stream_type":"video"}})).collect()));
    }
    let http = Http::new(replies);
    let list = http.resolve(LIST).await.unwrap();
    assert_eq!(list.children.len(), 5001);
    assert_eq!(http.requests.lock().unwrap().len(), 102);
    for (item, id) in list.children.iter().zip(ids) {
        assert_eq!(item.identity.content_id.as_str(), id);
    }
}

#[tokio::test]
async fn playlist_keeps_duplicates_and_positions_of_omitted_items() {
    let mut info = fixture("playlist");
    let ids = &mut info["result"]["items"][0]["value"]["claims"];
    let unique = json!([ids[0], ids[1], ids[2]]);
    *ids = json!([ids[0], ids[1], ids[0], ids[2]]);
    let mut last = fixture("page_2");
    let mut rows = last["result"]["items"].as_array_mut().unwrap().split_off(1);
    rows[0]["value"]["tags"] = json!(["c:private"]);
    rows.push(fixture("page_3")["result"]["items"][0].take());
    let http = Http::new([info, page(rows)]);
    let list = http.resolve(LIST).await.unwrap();
    assert_eq!(
        http.requests.lock().unwrap()[1]["params"]["claim_ids"],
        unique
    );
    assert_eq!(list.children.len(), 3);
    assert_eq!(list.children[0].identity.content_id.as_str(), unique[0]);
    assert_eq!(list.children[0].identity, list.children[1].identity);
    assert_eq!(list.children[1].collection.as_ref().unwrap().index, Some(3));
    assert_eq!(list.children[2].collection.as_ref().unwrap().index, Some(4));
    assert_eq!(list.children[2].identity.content_id.as_str(), unique[2]);
    assert_eq!(
        list.extra_metadata[PLAYLIST_INCOMPLETE_KEY],
        "Itens indisponíveis nas posições 2"
    );
}

#[tokio::test]
async fn playlist_rejects_private_collection_or_no_public_items() {
    let mut info = fixture("playlist");
    info["result"]["items"][0]["value"]["tags"] = json!(["c:private"]);
    assert!(matches!(
        Http::new([info]).resolve(LIST).await,
        Err(ExtractError::AuthenticationRequired(_))
    ));

    let mut item = fixture("page_3")["result"]["items"][0].take();
    item["value"]["tags"] = json!(["c:private"]);
    assert!(Http::new([fixture("playlist"), page(vec![item])])
        .resolve(LIST)
        .await
        .is_err());
}

#[tokio::test]
async fn playlist_rejects_stalled_repeated_or_unrelated_pages() {
    for key in [
        "page",
        "skipped",
        "items",
        "duplicate",
        "overlap",
        "unrelated",
        "total_pages",
    ] {
        let mut second = fixture("page_2");
        match key {
            "page" => second["result"]["page"] = 1.into(),
            "skipped" => second = fixture("page_3"),
            "items" => second["result"]["items"] = json!([]),
            "duplicate" => second["result"]["items"] = fixture("page_1")["result"]["items"].take(),
            "overlap" => {
                second["result"]["items"][0] = fixture("page_1")["result"]["items"][2].take()
            }
            "unrelated" => second["result"]["items"][0]["claim_id"] = "f".repeat(40).into(),
            _ => second["result"]["total_pages"] = 4.into(),
        }
        assert!(Http::new([fixture("playlist"), fixture("page_1"), second])
            .resolve(LIST)
            .await
            .is_err());
    }
}

#[tokio::test]
async fn playlist_rejects_incomplete_final_count() {
    let mut replies = ["playlist", "page_1", "page_2", "page_3"].map(fixture);
    replies[2]["result"]["items"]
        .as_array_mut()
        .unwrap()
        .truncate(2);
    assert!(Http::new(replies).resolve(LIST).await.is_err());
}

#[tokio::test]
async fn refresh_requires_same_claim_and_source_hash() {
    let item = Http::new([fixture("video"), fixture("get")])
        .resolve(VIDEO)
        .await
        .unwrap();
    let format = &item.formats[0];
    let request = RefreshRequest::new(
        item.identity,
        format.url.clone().unwrap(),
        format.format_id.clone(),
    );
    let mut claim = fixture("video")["result"][URI].take();
    let http = Http::new([page(vec![claim.clone()]), fixture("get")]);
    let ext = OdyseeExtractor::new();
    let fresh = ext
        .refresh_media_url(http.context(), request.clone())
        .await
        .unwrap();
    assert_eq!(fresh.media_url, request.media_url);
    claim["value"]["source"]["hash"] = "e".repeat(96).into();
    let http = Http::new([page(vec![claim])]);
    assert!(ext
        .refresh_media_url(http.context(), request)
        .await
        .is_err());
    assert!(http.replies.lock().unwrap().is_empty());
}

// Recortes sintéticos dos endpoints públicos, sem a URL de uma transmissão real.
struct Broadcast {
    status: u16,
    active: Value,
    audio: bool,
}
const HOME: &str = "https://odysee.com/";
const STREAM: &str = "https://cloud.odysee.live/content/8888888888888888888888888888888888888888/";

impl Default for Broadcast {
    fn default() -> Self {
        Self {
            status: 200,
            audio: true,
            active: json!({
                "success":true,"data":{"ChannelClaimID":"8".repeat(40),"Live":true,
                "ActiveClaim":{"ClaimID":"a".repeat(40),"Protected":false},
                "VideoURL":format!("{STREAM}master.m3u8")}
            }),
        }
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for Broadcast {
    async fn post(&self, r: ExtractorHttpRequest) -> Result<ExtractorHttpResponse, ExtractError> {
        assert_eq!(r.headers.len(), 2);
        assert_eq!(r.headers["user-agent"], "Savor/1.0");
        let mut claim = fixture("video");
        let row = &mut claim["result"][URI];
        row["signing_channel"] = json!({"claim_id":"8".repeat(40)});
        row["value"] = json!({"title":"Live de teste"});
        let body = if r.url.ends_with("?m=resolve") {
            claim
        } else {
            assert_eq!(r.url, "https://api.odysee.live/livestream/is_live");
            assert_eq!(
                r.headers["content-type"],
                "application/x-www-form-urlencoded"
            );
            assert_eq!(
                r.body.unwrap(),
                format!("channel_claim_id={}", "8".repeat(40)).into_bytes()
            );
            self.active.clone()
        };
        Ok(ExtractorHttpResponse {
            status_code: 200,
            final_url: r.url,
            body: body.to_string().into_bytes(),
            ..Default::default()
        })
    }
    async fn get(&self, r: ExtractorHttpRequest) -> Result<ExtractorHttpResponse, ExtractError> {
        assert_eq!(r.headers["user-agent"], "Savor/1.0");
        if r.url == HOME {
            assert_eq!(r.headers.len(), 1);
            return Ok(ExtractorHttpResponse {
                status_code: 200,
                final_url: r.url,
                ..Default::default()
            });
        }
        assert_eq!(r.headers["referer"], HOME);
        let path = r.url.strip_prefix(STREAM).unwrap();
        let body=match path{
            "master.m3u8"=>b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=854x480\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=6000000,RESOLUTION=1920x1080\nbest.m3u8\n".to_vec(),
            "best.m3u8"=>b"#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:1\n#EXT-X-TARGETDURATION:3\n#EXTINF:2,\nold.ts\n#EXTINF:2,\nnew.ts\n".to_vec(),
            _=>{
                assert_eq!(path,"new.ts");
                assert_eq!(r.headers["range"],"bytes=0-131071");
                let mut bytes=vec![0xff;376];
                let pat=[0x47,0x40,0,0x10,0,0,0xb0,13,0,1,0xc1,0,0,0,1,0xf0,1];
                let pmt=[0x47,0x50,1,0x10,0,2,0xb0,23,0,1,0xc1,0,0,0xe1,0,0xf0,0,0x1b,0xe1,0,0xf0,0,if self.audio{15}else{6},0xe1,1,0xf0,0];
                bytes[..pat.len()].copy_from_slice(&pat);
                bytes[188..188+pmt.len()].copy_from_slice(&pmt);
                bytes
            }
        };
        Ok(ExtractorHttpResponse {
            status_code: self.status,
            final_url: r.url,
            body,
            headers: [("retry-after".into(), "11".into())].into(),
        })
    }
}
async fn broadcast(http: &Broadcast) -> Result<ResolvedResource, ExtractError> {
    OdyseeExtractor::new()
        .resolve(
            ExtractContext {
                http,
                ..Default::default()
            },
            CanonicalUrl::parse(VIDEO).unwrap(),
        )
        .await
}

#[tokio::test]
async fn live_requires_active_public_claim_matching_channel_and_multiplexed_audio() {
    let live = broadcast(&Broadcast::default()).await.unwrap();
    assert_eq!(live.kind, MediaKind::LiveStream);
    let (selected, _) = select_plan_for_resource(&live, &FormatPolicy::BestQuality, true).unwrap();
    assert_eq!(selected.len(), 1);
    let best = &selected[0];
    assert_eq!(best.resolution, Some(Resolution::new(1920, 1080)));
    assert_eq!(best.protocol, Protocol::Hls);
    assert_eq!(best.http_headers.as_ref().unwrap()["referer"], HOME);
    assert_eq!(
        best.http_headers.as_ref().unwrap()["user-agent"],
        "Savor/1.0"
    );
    assert_eq!(best.extra.as_ref().unwrap()["hls_start_at_live_edge"], true);
    assert!(broadcast(&Broadcast {
        audio: false,
        ..Default::default()
    })
    .await
    .is_err());
    for (pointer, value) in [
        ("/data/Live", json!(false)),
        ("/data/ActiveClaim/ClaimID", json!("e".repeat(40))),
        ("/data/ChannelClaimID", json!("c".repeat(40))),
        ("/data/ActiveClaim/Protected", json!(true)),
        ("/data/VideoURL", json!("https://example.invalid/list.m3u8")),
    ] {
        let mut changed = Broadcast::default();
        *changed.active.pointer_mut(pointer).unwrap() = value;
        assert!(broadcast(&changed).await.is_err());
    }
}

#[tokio::test]
async fn statuses_distinguish_auth_unavailable_rate_limit_and_server_failure() {
    use savor_domain::errors::ErrorCategory::*;
    for (status, category) in [
        (401, Auth),
        (403, Extract),
        (404, Extract),
        (410, Extract),
        (429, RateLimit),
        (503, Network),
    ] {
        let error = broadcast(&Broadcast {
            status,
            ..Default::default()
        })
        .await
        .unwrap_err()
        .to_savor_error();
        assert_eq!(error.category, category);
        if status == 429 {
            assert!(error.user_message.contains("11 segundos"));
        }
    }
}
