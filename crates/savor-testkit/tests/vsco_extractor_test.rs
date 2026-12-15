#![deny(unsafe_code)]
#![allow(clippy::unwrap_used)]

use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_domain::value_objects::Resolution;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse, MatchScore,
};
use savor_extractors::VscoExtractor;

const PAGE: &str = "https://vsco.co/exemplo/media/660000000000000000000000";
const PHOTO: &str = include_str!("../../../fixtures/extractors/vsco/photo.html");
const VIDEO: &str = include_str!("../../../fixtures/extractors/vsco/video.html");

struct Page(ExtractorHttpResponse);

impl ExtractorCookieStore for Page {
    fn cookie_header_for_url(&self, _url: &str) -> Option<String> {
        Some("teste=omitido".into())
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for Page {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        assert_eq!(request.url, PAGE);
        assert_eq!(request.headers["user-agent"], "Savor/1.0");
        assert!(!request.headers.contains_key("cookie"));
        assert!(!request.headers.contains_key("authorization"));
        Ok(self.0.clone())
    }
}

fn page(status_code: u16, html: &str) -> Page {
    Page(ExtractorHttpResponse {
        status_code,
        headers: Default::default(),
        body: html.as_bytes().to_vec(),
        final_url: PAGE.into(),
    })
}

async fn resolve(http: &Page) -> Result<ResolvedResource, ExtractError> {
    VscoExtractor::new()
        .resolve(
            ExtractContext {
                http,
                cookies: http,
                user_agent: Some("ignorado"),
                ..ExtractContext::default()
            },
            CanonicalUrl::parse(PAGE).unwrap(),
        )
        .await
}

#[tokio::test]
async fn vsco_photo_uses_full_image_instead_of_page_or_preview() {
    let resource = resolve(&page(200, PHOTO)).await.unwrap();
    assert_eq!(resource.formats.len(), 1);
    let format = &resource.formats[0];
    assert_eq!(
        format.url.as_ref().unwrap().as_str(),
        "https://im.vsco.co/foto/ab/42/660000000000000000000000/original.jpg"
    );
    assert_eq!(format.media_kind, MediaKind::Image);
    assert_eq!(format.ext, "jpg");
    assert_eq!(format.protocol, Protocol::Direct);
    assert_eq!(format.resolution, Some(Resolution::new(1537, 1537)));
    assert_eq!(resource.kind, MediaKind::Image);
    assert_eq!(resource.canonical_url.as_str(), PAGE);
    assert_eq!(
        resource.identity.content_id.as_str(),
        "vsco_660000000000000000000000"
    );
}

#[tokio::test]
async fn vsco_video_uses_mp4_instead_of_cover() {
    let resource = resolve(&page(200, VIDEO)).await.unwrap();
    assert_eq!(resource.kind, MediaKind::Video);
    assert_eq!(resource.formats.len(), 1);
    let format = &resource.formats[0];
    assert_eq!(
        format.url.as_ref().unwrap().as_str(),
        "https://img.vsco.co/7/42/660000000000000000000000/660000000000000000000000.mp4"
    );
    assert_eq!(format.media_kind, MediaKind::Video);
    assert_eq!(format.protocol, Protocol::Direct);
    assert_eq!(format.ext, "mp4");
    assert_eq!(format.resolution, Some(Resolution::new(360, 640)));
}

#[tokio::test]
async fn vsco_http_errors_take_precedence_over_media() {
    for (status, category) in [
        (401, ErrorCategory::Auth),
        (403, ErrorCategory::Auth),
        (404, ErrorCategory::Extract),
        (410, ErrorCategory::Extract),
        (500, ErrorCategory::Network),
        (503, ErrorCategory::Network),
    ] {
        let err = resolve(&page(status, PHOTO))
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(err.category, category, "HTTP {status}");
        assert_eq!(err.retryable, status >= 500);
    }
    let mut login = page(200, PHOTO);
    login.0.final_url = "https://vsco.co/user/login?next=omitido".into();
    let err = resolve(&login).await.unwrap_err();
    assert!(matches!(err, ExtractError::AuthenticationRequired(_)));
    assert!(!err.to_string().contains("omitido"));
}

#[tokio::test]
async fn vsco_429_only_reports_safe_retry_after() {
    let date = "Wed, 02 Dec 2026 10:00:00 GMT";
    for (header, expected) in [
        (" 35 ", "35 segundos"),
        (date, date),
        ("Wed, 02 Dec 2026 27:00:00 GMT", "mais tarde"),
        ("omitido", "mais tarde"),
        ("", "mais tarde"),
    ] {
        let mut response = page(429, PHOTO);
        response
            .0
            .headers
            .insert("retry-after".into(), header.into());
        let err = resolve(&response).await.unwrap_err().to_savor_error();
        assert_eq!(err.category, ErrorCategory::RateLimit);
        assert!(err.retryable);
        assert!(err.user_message.contains(expected));
        assert!(!err.user_message.contains("omitido"));
    }
}

#[tokio::test]
async fn vsco_private_deleted_and_drm_are_not_downloadable() {
    for (flag, expected) in [
        (r#""isPrivate":true"#, ErrorCategory::Auth),
        (r#""isDeleted":true"#, ErrorCategory::Extract),
        (r#""drm":true"#, ErrorCategory::Drm),
        (r#""error":"drm_protected""#, ErrorCategory::Drm),
    ] {
        let html = PHOTO.replace(r#""isVideo":false"#, &format!(r#"{flag},"isVideo":false"#));
        let error = resolve(&page(200, &html))
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(error.category, expected, "{flag}");
    }
}

#[tokio::test]
async fn vsco_rejects_wrong_item_cover_or_untrusted_media() {
    for html in [
        PHOTO.replacen(r#""byId":{"66"#, r#""byId":{"77"#, 1),
        PHOTO.replace(r#""id":"66"#, r#""id":"77"#),
        PHOTO.replace(r#""fetchError":false"#, r#""fetchError":true"#),
        PHOTO.replace("im.vsco.co", "im.vsco.co.invalid"),
        PHOTO.replace("im.vsco.co", "omitido@im.vsco.co"),
        PHOTO.replace("im.vsco.co", "im.vsco.co:9000"),
        PHOTO.replace("im.vsco.co", "http://im.vsco.co"),
        PHOTO.replace(".jpg", ".html"),
        PHOTO.replace("window.__PRELOADED_STATE__", "outro"),
        VIDEO.replace("videoUrl", "omitido"),
        VIDEO.replace(".mp4", ".jpg"),
        VIDEO.replace("img.vsco.co", "vsco.co"),
    ] {
        let err = resolve(&page(200, &html)).await.unwrap_err();
        assert!(matches!(err, ExtractError::ExtractionFailed(_)));
        assert!(!err.to_string().contains("omitido"));
    }
}

#[tokio::test]
async fn vsco_only_matches_individual_posts_and_canonicalizes() {
    let extractor = VscoExtractor::try_new().unwrap();
    assert_eq!(extractor.descriptor().id.as_str(), "vsco");
    let url = CanonicalUrl::parse(
        "http://www.vsco.co/exemplo/media/660000000000000000000000/?share=omitido#parte",
    )
    .unwrap();
    assert_eq!(extractor.matches(&url), MatchScore::Exact(100));
    let http = page(200, PHOTO);
    let resource = extractor
        .resolve(
            ExtractContext {
                http: &http,
                ..ExtractContext::default()
            },
            url,
        )
        .await
        .unwrap();
    assert_eq!(resource.canonical_url.as_str(), PAGE);

    for raw in [
        "https://vsco.co/exemplo",
        "https://vsco.co/exemplo/gallery",
        "https://vsco.co/exemplo/journal/artigo",
        "https://vsco.co/exemplo/media/123",
        "https://vsco.co/exemplo/media/66000000000000000000000z",
        "https://vsco.co/exemplo/media/660000000000000000000000/extra",
        "https://vsco.co/exem%2Fplo/media/660000000000000000000000",
        "https://vsco.co.invalid/exemplo/media/660000000000000000000000",
        "https://im.vsco.co/exemplo/media/660000000000000000000000",
        "https://omitido@vsco.co/exemplo/media/660000000000000000000000",
        "https://vsco.co:8443/exemplo/media/660000000000000000000000",
    ] {
        let url = CanonicalUrl::parse(raw).unwrap();
        assert_eq!(extractor.matches(&url), MatchScore::None);
        let err = extractor
            .resolve(ExtractContext::default(), url)
            .await
            .unwrap_err();
        assert!(matches!(err, ExtractError::UnsupportedUrl(_)));
        assert!(!err.to_string().contains("omitido"));
    }
}
