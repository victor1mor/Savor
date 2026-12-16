#![deny(unsafe_code)]
#![allow(clippy::unwrap_used)]

use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_domain::value_objects::{ByteCount, Resolution};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse, MatchScore, RefreshRequest,
};
use savor_extractors::BlueskyExtractor;
use serde_json::{json, Value};

const PAGE: &str = "https://bsky.app/profile/exemplo.test/post/3kkkkkkkkkk22";
const DID: &str = "did:plc:aaaaaaaaaaaaaaaaaaaaaaaa";
const API: &str = concat!(
    "https://public.api.bsky.app/xrpc/app.bsky.feed.getPostThread?",
    "uri=at%3A%2F%2Fexemplo.test%2Fapp.bsky.feed.post%2F3kkkkkkkkkk22&depth=0&parentHeight=0"
);
const BLOB: &str = concat!(
    "https://bsky.social/xrpc/com.atproto.sync.getBlob?",
    "did=did%3Aplc%3Aaaaaaaaaaaaaaaaaaaaaaaaa&cid="
);
const PHOTO: &str = include_str!("../../../fixtures/extractors/bluesky/photo.json");
const PHOTOS: &str = include_str!("../../../fixtures/extractors/bluesky/photos.json");
const GALLERY: &str = include_str!("../../../fixtures/extractors/bluesky/gallery.json");
const VIDEO: &str = include_str!("../../../fixtures/extractors/bluesky/video.json");

struct Api {
    expected: String,
    response: ExtractorHttpResponse,
}

impl ExtractorCookieStore for Api {
    fn cookie_header_for_url(&self, _url: &str) -> Option<String> {
        Some("omitido".into())
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for Api {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        assert_eq!(request.url, self.expected);
        assert_eq!(request.headers.len(), 1);
        assert_eq!(request.headers["user-agent"], "Savor/1.0");
        assert!(request.body.is_none());
        Ok(self.response.clone())
    }
}

fn api(status_code: u16, body: &str) -> Api {
    Api {
        expected: API.into(),
        response: ExtractorHttpResponse {
            status_code,
            body: body.as_bytes().to_vec(),
            final_url: API.into(),
            ..Default::default()
        },
    }
}

async fn resolve(http: &Api, page: &str) -> Result<ResolvedResource, ExtractError> {
    BlueskyExtractor::new()
        .resolve(
            ExtractContext {
                http,
                cookies: http,
                user_agent: Some("ignorado"),
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(page).unwrap(),
        )
        .await
}

#[tokio::test]
async fn bluesky_originals_keep_size_dimensions_and_the_complete_mp4() {
    for (body, kind, ext, cid, bytes, width, height) in [
        (
            PHOTO,
            MediaKind::Image,
            "jpg",
            "bafkreiaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            1_843_720,
            3200,
            4000,
        ),
        (
            VIDEO,
            MediaKind::Video,
            "mp4",
            "bafkreiadambqgaydambqgaydambqgaydambqgaydambqgaydambqgaydam",
            69_432_886,
            1920,
            1080,
        ),
    ] {
        let resource = resolve(&api(200, body), PAGE).await.unwrap();
        assert_eq!(resource.kind, kind);
        assert_eq!(resource.formats.len(), 1);
        let format = &resource.formats[0];
        assert_eq!(format.media_kind, kind);
        assert_eq!(format.protocol, Protocol::Direct);
        assert_eq!(format.ext, ext);
        assert_eq!(
            format.url.as_ref().unwrap().as_str(),
            format!("{BLOB}{cid}")
        );
        assert_eq!(format.byte_count, Some(ByteCount::from_bytes(bytes)));
        assert_eq!(format.resolution, Some(Resolution::new(width, height)));
        assert!(!format.is_video_only());
        assert!(resource.creator.is_none());
        assert!(!resource.title.contains("exemplo.test"));
        let url = format.url.clone().unwrap();
        let refreshed = BlueskyExtractor::new()
            .refresh_media_url(
                ExtractContext::default(),
                RefreshRequest::new(resource.identity, url.clone(), &format.format_id),
            )
            .await
            .unwrap();
        assert_eq!(refreshed.media_url, url);
    }
}

#[tokio::test]
async fn bluesky_display_hides_the_profile_and_original_address() {
    let resource = resolve(&api(200, PHOTO), PAGE).await.unwrap();
    let displayed = savor_domain::redaction::redact_url(resource.canonical_url.as_str());
    assert!(!displayed.contains("/profile/"));
    assert!(resource.formats[0].redacted().url.is_none());
    let direct = "https://video.bsky.app/watch/example.invalid/sample.m3u8";
    assert!(!savor_domain::observability::sanitize_url_for_tracing(direct).contains("example"));
}

#[tokio::test]
async fn bluesky_gallery_preserves_every_original_in_order() {
    for (body, sizes) in [
        (PHOTOS, &[85_884, 89_703][..]),
        (
            GALLERY,
            &[
                1_274_124, 1_740_430, 1_781_744, 1_721_728, 1_946_164, 1_686_309, 1_794_852,
                1_813_577,
            ][..],
        ),
    ] {
        let gallery = resolve(&api(200, body), PAGE).await.unwrap();
        assert_eq!(gallery.kind, MediaKind::Gallery);
        assert!(gallery.formats.is_empty());
        assert_eq!(gallery.children.len(), sizes.len());
        let id = gallery.identity.content_id.as_str();
        for (index, child) in gallery.children.iter().enumerate() {
            assert_eq!(child.kind, MediaKind::Image);
            assert_eq!(child.formats.len(), 1);
            assert_eq!(
                child.identity.content_id.as_str(),
                format!("{id}_{}", index + 1)
            );
            let format = &child.formats[0];
            assert_eq!(format.byte_count, Some(ByteCount::from_bytes(sizes[index])));
            assert!(format.url.as_ref().unwrap().as_str().starts_with(BLOB));
        }
    }
}

#[tokio::test]
async fn bluesky_handle_and_did_resolve_the_same_post_without_share_data() {
    let extractor = BlueskyExtractor::try_new().unwrap();
    assert_eq!(extractor.descriptor().id.as_str(), "bluesky");
    let raw = "http://bsky.app/profile/Exemplo.Test/post/3kkkkkkkkkk22/?share=omitido#parte";
    let url = CanonicalUrl::parse(raw).unwrap();
    assert_eq!(extractor.matches(&url), MatchScore::Exact(100));
    let named = resolve(&api(200, PHOTO), raw).await.unwrap();
    assert_eq!(named.canonical_url.as_str(), PAGE);
    let mut http = api(200, PHOTO);
    http.expected = API.replace("exemplo.test", &DID.replace(':', "%3A"));
    http.response.final_url = http.expected.clone();
    let by_did = resolve(&http, &PAGE.replace("exemplo.test", DID))
        .await
        .unwrap();
    assert_eq!(named.identity, by_did.identity);
    let uri = format!("at://{DID}/app.bsky.feed.post/3kkkkkkkkkk22");
    let hash = blake3::hash(uri.as_bytes()).to_hex();
    assert_eq!(
        named.identity.content_id.as_str(),
        format!("bluesky_{}", &hash[..32])
    );
}

#[tokio::test]
async fn bluesky_declines_invalid_routes_locally() {
    let extractor = BlueskyExtractor::new();
    for raw in [
        "https://bsky.app/profile/exemplo.test",
        "https://bsky.app/profile/exemplo.test/feed/3kkkkkkkkkk22",
        "https://bsky.app/profile/exemplo.test/lists/3kkkkkkkkkk22",
        "https://bsky.app/profile/exemplo.test/post/3kkkkkkkkkk22/extra",
        "https://bsky.app/profile/exemplo.test/post/3kkkkkkkkkk20",
        "https://bsky.app/profile/exemplo.test/post/curto",
        "https://bsky.app/profile/exemplo.test/post/invalido.m3u8",
        "https://bsky.app/profile/exemplo..test/post/3kkkkkkkkkk22",
        "https://bsky.app/profile/did:plc:curto/post/3kkkkkkkkkk22",
        "https://bsky.app/profile/exemplo%2F.test/post/3kkkkkkkkkk22",
        "https://bsky.app.invalid/profile/exemplo.test/post/3kkkkkkkkkk22",
        "https://bsky.app:8443/profile/exemplo.test/post/3kkkkkkkkkk22",
    ] {
        let url = CanonicalUrl::parse(raw).unwrap();
        let err = extractor
            .resolve(ExtractContext::default(), url)
            .await
            .unwrap_err();
        assert!(matches!(err, ExtractError::UnsupportedUrl(_)));
    }
    let other = CanonicalUrl::parse(&PAGE.replace("bsky.app", "bsky.app.invalid")).unwrap();
    assert_eq!(extractor.matches(&other), MatchScore::None);
}

#[tokio::test]
async fn bluesky_http_status_wins_over_valid_media() {
    for (status, category) in [
        (401, ErrorCategory::Auth),
        (403, ErrorCategory::Auth),
        (404, ErrorCategory::Extract),
        (410, ErrorCategory::Extract),
        (500, ErrorCategory::Network),
        (503, ErrorCategory::Network),
    ] {
        let error = resolve(&api(status, PHOTO), PAGE)
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(error.category, category, "HTTP {status}");
        assert_eq!(error.retryable, status >= 500);
    }
    let mut login = api(200, VIDEO);
    login.response.final_url = "https://bsky.app/login?next=omitido".into();
    let err = resolve(&login, PAGE).await.unwrap_err();
    assert!(matches!(err, ExtractError::AuthenticationRequired(_)));
    assert!(!err.to_string().contains("omitido"));

    let date = "Wed, 02 Dec 2026 10:00:00 GMT";
    for (header, expected) in [
        (" 42 ", "42 segundos"),
        (date, date),
        ("omitido", "mais tarde"),
    ] {
        let mut http = api(429, VIDEO);
        http.response
            .headers
            .insert("retry-after".into(), header.into());
        let error = resolve(&http, PAGE).await.unwrap_err().to_savor_error();
        assert_eq!(error.category, ErrorCategory::RateLimit);
        assert!(error.retryable);
        assert!(error.user_message.contains(expected));
        assert!(!error.user_message.contains("omitido"));
    }
}

#[tokio::test]
async fn bluesky_rejects_removed_blocked_and_protected_posts() {
    for (status, body, expected) in [
        (400, r#"{"error":"NotFound"}"#, ErrorCategory::Extract),
        (400, r#"{"error":"AuthRequired"}"#, ErrorCategory::Auth),
        (
            200,
            r#"{"thread":{"$type":"app.bsky.feed.defs#blockedPost"}}"#,
            ErrorCategory::Auth,
        ),
        (
            200,
            r#"{"thread":{"$type":"app.bsky.feed.defs#notFoundPost"}}"#,
            ErrorCategory::Extract,
        ),
    ] {
        let error = resolve(&api(status, body), PAGE).await.unwrap_err();
        assert_eq!(error.to_savor_error().category, expected);
    }
    for (field, value, expected) in [
        ("/thread/post/isPrivate", json!(true), ErrorCategory::Auth),
        (
            "/thread/post/author/labels",
            json!([{"val":"!no-unauthenticated"}]),
            ErrorCategory::Auth,
        ),
        (
            "/thread/post/isDeleted",
            json!(true),
            ErrorCategory::Extract,
        ),
        ("/thread/post/embed/drm", json!(true), ErrorCategory::Drm),
        (
            "/thread/post/record/embed/video/drm",
            json!(true),
            ErrorCategory::Drm,
        ),
    ] {
        let mut data: Value = serde_json::from_str(VIDEO).unwrap();
        let (path, name) = field.rsplit_once('/').unwrap();
        data.pointer_mut(path).unwrap()[name] = value;
        let error = resolve(&api(200, &data.to_string()), PAGE)
            .await
            .unwrap_err();
        assert_eq!(error.to_savor_error().category, expected, "{field}");
    }
}

#[tokio::test]
async fn bluesky_rejects_mismatches_hidden_media_and_partial_galleries() {
    for body in [
        PHOTO.replace("3kkkkkkkkkk22", "3kkkkkkkkkk23"),
        PHOTO.replace("exemplo.test", "outro.test"),
        PHOTO.replacen(DID, "did:plc:bbbbbbbbbbbbbbbbbbbbbbbb", 1),
        PHOTO.replace("cdn.bsky.app", "cdn.bsky.app.invalid"),
        PHOTO.replace("feed_fullsize", "feed_thumbnail"),
        PHOTO.replace("bafkrei", "omitido&"),
        PHOTO.replace("image/jpeg", "text/html"),
        PHOTOS.replacen("89703", "0", 1),
        GALLERY.replacen("gallery#viewImage", "gallery#unknown", 1),
        VIDEO.replace("video.bsky.app", "video.bsky.app.invalid"),
        VIDEO.replace("playlist.m3u8", "thumbnail.jpg"),
        // O manifesto HLS continua válido, mas falta o original.
        VIDEO.replace(r#""video":"#, r#""missing":"#),
        VIDEO.replace("video/mp4", "image/jpeg"),
        VIDEO.replace("app.bsky.embed.video#view", "app.bsky.embed.external#view"),
        VIDEO.replacen("bafkreiad", "bafkreiaa", 1),
        "{}".into(),
    ] {
        let error = resolve(&api(200, &body), PAGE).await.unwrap_err();
        assert!(matches!(error, ExtractError::ExtractionFailed(_)));
        assert!(!error.to_string().contains("omitido"));
    }
}

#[tokio::test]
async fn bluesky_ignores_live_badges_and_does_not_follow_external_cards() {
    let mut data: Value = serde_json::from_str(VIDEO).unwrap();
    let external = json!({"uri": "https://stream.place/", "title": "LIVE", "description": ""});
    let view = json!({"$type": "app.bsky.embed.external#view", "external": external});
    data["thread"]["post"]["author"]["status"] = json!({
        "$type": "app.bsky.actor.defs#statusView",
        "uri": format!("at://{DID}/app.bsky.actor.status/self"),
        "status": "app.bsky.actor.status#live",
        "isActive": true,
        "embed": view
    });
    let video = resolve(&api(200, &data.to_string()), PAGE).await.unwrap();
    assert_eq!(video, resolve(&api(200, VIDEO), PAGE).await.unwrap());

    let post = &mut data["thread"]["post"];
    post["record"]["embed"] = json!({"$type": "app.bsky.embed.external", "external": external});
    post["embed"] = view;
    let err = resolve(&api(200, &data.to_string()), PAGE)
        .await
        .unwrap_err();
    assert!(matches!(err, ExtractError::ExtractionFailed(_)));
    assert!(!err.to_string().contains("stream.place"));
}

#[tokio::test]
async fn bluesky_only_resolves_the_posts_own_media_with_a_quote() {
    let mut data: Value = serde_json::from_str(PHOTO).unwrap();
    let quote: Value = serde_json::from_str(VIDEO).unwrap();
    let post = &mut data["thread"]["post"];
    for (node, suffix) in [("record", ""), ("embed", "#view")] {
        let media = if node == "record" {
            &mut post["record"]["embed"]
        } else {
            &mut post["embed"]
        };
        *media = json!({
            "$type": format!("app.bsky.embed.recordWithMedia{suffix}"),
            "record": quote["thread"]["post"],
            "media": media.take()
        });
    }
    let result = resolve(&api(200, &data.to_string()), PAGE).await.unwrap();
    assert_eq!(result.kind, MediaKind::Image);
    assert_eq!(result.formats[0].ext, "jpg");
}
