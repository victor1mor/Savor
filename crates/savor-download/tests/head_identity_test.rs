#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use tempfile::tempdir;

use savor_domain::ids::{JobId, PlanId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::urls::MediaUrl;
use savor_download::http::HttpDownloader;
use savor_download::identity::RemoteIdentity;
use savor_download::{Downloader, TransferContext};
use savor_net::http_client::{HttpHeaders, HttpResponse};
use savor_net::mock_client::MockHttpClient;

#[tokio::test]
async fn test_probe_identity_head_success() {
    let mock_client = Arc::new(MockHttpClient::new());
    let mock_resp = HttpResponse::new(200, "https://example.com/video.mp4", Vec::new())
        .with_header("Content-Length", "10485760")
        .with_header("ETag", "\"v1-etag-abcd\"")
        .with_header("Last-Modified", "Wed, 21 Oct 2025 07:28:00 GMT")
        .with_header("Accept-Ranges", "bytes");

    mock_client.push_response(mock_resp);

    let downloader = HttpDownloader::new(mock_client.clone());
    let identity = downloader
        .probe_identity("https://example.com/video.mp4", Some("Savor/1.0"))
        .await
        .unwrap();

    assert_eq!(identity.content_length, Some(10_485_760));
    assert_eq!(identity.etag.as_deref(), Some("\"v1-etag-abcd\""));
    assert_eq!(
        identity.last_modified.as_deref(),
        Some("Wed, 21 Oct 2025 07:28:00 GMT")
    );
    assert!(identity.accept_ranges);
    assert!(identity.has_identity());

    // Valida conversão para JobCheckpoint
    let job_id = JobId::new();
    let checkpoint = identity.to_job_checkpoint(job_id, 0);

    assert_eq!(checkpoint.job_id, job_id);
    assert_eq!(checkpoint.total_bytes, Some(10_485_760));
    assert_eq!(checkpoint.etag.as_deref(), Some("\"v1-etag-abcd\""));
    assert_eq!(
        checkpoint.last_modified.as_deref(),
        Some("Wed, 21 Oct 2025 07:28:00 GMT")
    );
}

#[tokio::test]
async fn test_probe_identity_head_failure_status() {
    let mock_client = Arc::new(MockHttpClient::new());
    let mock_resp = HttpResponse::new(405, "https://example.com/video.mp4", Vec::new());
    mock_client.push_response(mock_resp);

    let downloader = HttpDownloader::new(mock_client);
    let result = downloader
        .probe_identity("https://example.com/video.mp4", None)
        .await;

    assert!(result.is_err());
}

#[test]
fn test_remote_identity_from_headers() {
    let mut headers = HttpHeaders::new();
    headers.insert("Content-Length", "2048");
    headers.insert("ETag", "  \"xyz789\" ");
    headers.insert("Last-Modified", "Sun, 01 Jan 2026 00:00:00 GMT ");
    headers.insert("Accept-Ranges", "bytes");

    let identity = RemoteIdentity::from_headers(&headers);

    assert_eq!(identity.content_length, Some(2048));
    assert_eq!(identity.etag.as_deref(), Some("\"xyz789\""));
    assert_eq!(
        identity.last_modified.as_deref(),
        Some("Sun, 01 Jan 2026 00:00:00 GMT")
    );
    assert!(identity.accept_ranges);
}

#[tokio::test]
async fn test_transfer_populates_remote_identity() {
    let mock_client = Arc::new(MockHttpClient::new());
    let body = b"Conteudo de mfd para transfer com remote identity";
    let mock_resp = HttpResponse::new(200, "https://example.com/stream.mp4", body.to_vec())
        .with_header("Content-Length", body.len().to_string())
        .with_header("ETag", "\"etag-12345\"")
        .with_header("Accept-Ranges", "bytes");

    mock_client.push_response(mock_resp);

    let downloader = HttpDownloader::new(mock_client);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse("https://example.com/stream.mp4").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("http", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "stream.mp4");

    let report = downloader.transfer(ctx, artifact).await.unwrap();

    assert_eq!(report.bytes_transferred, body.len() as u64);
    assert!(report.remote_identity.is_some());

    let identity = report.remote_identity.unwrap();
    assert_eq!(identity.content_length, Some(body.len() as u64));
    assert_eq!(identity.etag.as_deref(), Some("\"etag-12345\""));
    assert!(identity.accept_ranges);
}
