#![deny(unsafe_code)]
#![allow(clippy::unwrap_used)]

use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorHttpClient, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore,
};
use savor_extractors::OneDrivePublicoExtractor;

const PHOTO: &str = "https://1drv.ms/i/c/0000000000000000/amostra-imagem";
const FILE: &str = "https://onedrive.live.com/download";
const CDN: &str = "https://example.files.1drv.com/original";
const AUTH: &str =
    include_str!("../../../fixtures/extractors/onedrive_publico/error_unauthenticated.json");
const MISSING: &str =
    include_str!("../../../fixtures/extractors/onedrive_publico/error_not_found.json");
const DRM: &str = include_str!("../../../fixtures/extractors/onedrive_publico/drm_protected.json");

struct Probe<'a> {
    expected: &'a str,
    response: ExtractorHttpResponse,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for Probe<'_> {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        assert_eq!(request.url, self.expected);
        assert_eq!(request.headers["user-agent"], "Savor/1.0");
        assert_eq!(request.headers["range"], "bytes=0-15");
        assert!(!request.headers.contains_key("authorization"));
        assert!(!request.headers.contains_key("cookie"));
        Ok(self.response.clone())
    }
}

fn original(url: &str, mime: &str) -> ExtractorHttpResponse {
    ExtractorHttpResponse {
        status_code: 206,
        headers: [
            ("content-type".into(), mime.into()),
            ("content-disposition".into(), "attachment".into()),
            ("content-range".into(), "bytes 0-15/12345".into()),
        ]
        .into(),
        body: match mime {
            "image/jpeg" => b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01".to_vec(),
            "image/png" => b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec(),
            _ => b"\0\0\0\x18ftypisom\0\0\0\0".to_vec(),
        },
        final_url: url.into(),
    }
}

async fn resolve(
    input: &str,
    expected: &str,
    response: ExtractorHttpResponse,
) -> Result<ResolvedResource, ExtractError> {
    let url = CanonicalUrl::parse(input).unwrap();
    let extractor = OneDrivePublicoExtractor::new();
    assert_eq!(extractor.matches(&url), MatchScore::Exact(100));
    let http = Probe { expected, response };
    extractor
        .resolve(
            ExtractContext {
                http: &http,
                user_agent: Some("ignorado"),
                ..ExtractContext::default()
            },
            url,
        )
        .await
}

async fn reject(response: ExtractorHttpResponse, expected: ErrorCategory) {
    let err = resolve(PHOTO, &format!("{PHOTO}?download=1"), response)
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.category, expected);
    assert!(!err.user_message.contains("amostra-imagem"));
    assert!(!err.user_message.contains("omitido"));
}

#[tokio::test]
async fn onedrive_originals_use_the_share_instead_of_temporary_links() {
    for (route, destination, mime, kind, ext) in [
        ("i", FILE, "image/jpeg", MediaKind::Image, "jpg"),
        ("i", FILE, "image/png", MediaKind::Image, "png"),
        ("v", CDN, "video/mp4", MediaKind::Video, "mp4"),
        ("u", CDN, "image/jpeg", MediaKind::Image, "jpg"),
    ] {
        let share = PHOTO.replace("/i/", &format!("/{route}/"));
        let input = format!("{share}?origem=exemplo&download=0#fragmento");
        let download = format!("{share}?origem=exemplo&download=1");
        let res = resolve(&input, &download, original(destination, mime))
            .await
            .unwrap();
        assert_eq!(res.kind, kind);
        assert!(!res.title.contains("amostra-imagem"));
        assert!(!res.identity.content_id.as_str().contains("amostra-imagem"));
        assert_eq!(res.formats.len(), 1);
        let format = &res.formats[0];
        assert_eq!(format.media_kind, kind);
        assert_eq!(format.protocol, Protocol::Direct);
        assert_eq!(format.ext, ext);
        assert_eq!(format.url.as_ref().unwrap().as_str(), download);
        assert_eq!(format.byte_count.unwrap().as_u64(), 12345);
        assert!(format.redacted().url.is_none());
        let public = savor_domain::redaction::redact_url(res.canonical_url.as_str());
        assert!(!public.contains("amostra-imagem") && !public.contains("origem"));
        assert!(format.resolution.is_none());
    }
}

#[tokio::test]
async fn onedrive_handles_http_and_access_errors() {
    for (status_code, body, category) in [
        (401, AUTH, ErrorCategory::Auth),
        (
            403,
            r#"{"error":{"code":"accessDenied"}}"#,
            ErrorCategory::Auth,
        ),
        (403, "", ErrorCategory::Extract),
        (404, MISSING, ErrorCategory::Extract),
        (410, "", ErrorCategory::Extract),
        (500, "", ErrorCategory::Network),
        (503, "", ErrorCategory::Network),
        (200, DRM, ErrorCategory::Drm),
    ] {
        reject(
            ExtractorHttpResponse {
                status_code,
                body: body.as_bytes().to_vec(),
                final_url: FILE.into(),
                headers: [("content-type".into(), "application/json".into())].into(),
            },
            category,
        )
        .await;
    }
    reject(
        ExtractorHttpResponse {
            status_code: 200,
            final_url: "https://login.live.com/omitido".into(),
            ..Default::default()
        },
        ErrorCategory::Auth,
    )
    .await;
}

#[tokio::test]
async fn onedrive_reports_safe_retry_after() {
    let date = "Wed, 02 Dec 2026 10:00:00 GMT";
    for (value, expected) in [("35", "35"), (date, date), ("omitido", "mais tarde")] {
        let mut resp = original(FILE, "image/jpeg");
        resp.status_code = 429;
        resp.headers.insert("retry-after".into(), value.into());
        let err = resolve(PHOTO, &format!("{PHOTO}?download=1"), resp)
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(err.category, ErrorCategory::RateLimit);
        assert!(err.retryable);
        assert!(err.user_message.contains(expected));
        assert!(!err.user_message.contains("omitido"));
    }
}

#[tokio::test]
async fn onedrive_rejects_html_previews_and_untrusted_downloads() {
    for mime in ["image/jpeg", "image/png", "video/mp4"] {
        let mut bad = original(FILE, mime);
        bad.body[1..].fill(0);
        let input = PHOTO.replace("/i/", "/u/");
        assert!(resolve(&input, &format!("{input}?download=1"), bad)
            .await
            .is_err());
    }
    let mut html = original(FILE, "text/html");
    html.status_code = 200;
    html.body = b"<html>erro</html>".to_vec();
    let mut preview = original(CDN, "image/jpeg");
    preview
        .headers
        .insert("content-disposition".into(), "inline".into());
    for resp in [
        html,
        preview,
        original("https://onedrive.live.com/preview", "image/jpeg"),
        original("https://files.1drv.com.invalid/omitido", "image/jpeg"),
        original("http://example.files.1drv.com/original", "image/jpeg"),
        original("https://example.files.1drv.com:9000/original", "image/jpeg"),
    ] {
        reject(resp, ErrorCategory::Extract).await;
    }
}

#[tokio::test]
async fn onedrive_refuses_unsupported_links_before_http() {
    let extractor = OneDrivePublicoExtractor::new();
    for raw in [
        PHOTO.replace("/i/", "/w/"),
        PHOTO.replace("/i/", "/f/"),
        PHOTO.replace("https:", "http:"),
        PHOTO.replace("1drv.ms", "1drv.ms.invalid"),
        PHOTO.replace("1drv.ms", "1drv.ms:9000"),
        PHOTO.replace("/c/", "/outro/"),
        format!("{PHOTO}/extra"),
    ] {
        let url = CanonicalUrl::parse(&raw).unwrap();
        let err = extractor
            .resolve(ExtractContext::default(), url)
            .await
            .unwrap_err();
        assert!(matches!(err, ExtractError::UnsupportedUrl(_)));
        assert!(!err.to_string().contains("amostra-imagem"));
    }
}
