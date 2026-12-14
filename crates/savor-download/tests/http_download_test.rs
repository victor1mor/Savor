#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tempfile::tempdir;

use savor_domain::ids::PlanId;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::progress::ProgressThrottleConfig;
use savor_domain::urls::MediaUrl;
use savor_download::http::HttpDownloader;
use savor_download::{Downloader, TransferContext};
use savor_net::http_client::HttpResponse;
use savor_net::mock_client::MockHttpClient;

#[tokio::test]
async fn test_http_download_success() {
    let mock_client = Arc::new(MockHttpClient::new());
    let body = b"Conteudo de teste para download em streaming no Savor";
    let mock_resp = HttpResponse::new(200, "https://example.com/file.mp4", body.to_vec())
        .with_header("Content-Length", body.len().to_string());
    mock_client.push_response(mock_resp);

    let progress_bytes = Arc::new(AtomicU64::new(0));
    let progress_bytes_clone = Arc::clone(&progress_bytes);

    let downloader = HttpDownloader::new(mock_client)
        .with_throttle_config(ProgressThrottleConfig::new(Duration::from_millis(1)))
        .with_progress_callback(move |snap| {
            progress_bytes_clone.store(snap.bytes_downloaded, Ordering::SeqCst);
        });

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse("https://example.com/file.mp4").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("http", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "file.mp4");
    let artifact_id = artifact.id;

    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();

    assert_eq!(report.artifact_id, artifact_id);
    assert_eq!(report.bytes_transferred, body.len() as u64);
    assert!(report.checksum_blake3.is_some());
    assert_eq!(progress_bytes.load(Ordering::SeqCst), body.len() as u64);

    let staging = ctx.staging_area(savor_domain::ids::JobId::from_uuid(*plan_id.as_uuid()));
    let staged_file = staging.staged_artifact_path(artifact_id);
    assert!(staged_file.exists());

    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, body);
}

#[tokio::test]
async fn test_http_download_error_status() {
    let mock_client = Arc::new(MockHttpClient::new());
    let mock_resp = HttpResponse::new(
        404,
        "https://example.com/notfound.mp4",
        b"Not Found".to_vec(),
    );
    mock_client.push_response(mock_resp);

    let downloader = HttpDownloader::new(mock_client);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse("https://example.com/notfound.mp4").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("http", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "notfound.mp4");

    let result = downloader.transfer(ctx, artifact).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn test_http_download_unsupported_protocol() {
    let mock_client = Arc::new(MockHttpClient::new());
    let downloader = HttpDownloader::new(mock_client);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse("https://example.com/stream.m3u8").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("hls", "m3u8", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "stream.m3u8");

    let result = downloader.transfer(ctx, artifact).await;
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(
        err.to_string().contains("UNSUPPORTED_PROTOCOL") || err.to_string().contains("suportado")
    );
}

#[tokio::test]
async fn test_http_download_custom_user_agent() {
    let mock_client = Arc::new(MockHttpClient::new());
    let mock_resp = HttpResponse::new(200, "https://example.com/ua.mp4", b"UA Test".to_vec());
    mock_client.push_response(mock_resp);

    let downloader = HttpDownloader::new(Arc::clone(&mock_client) as _);
    let temp = tempdir().unwrap();
    let mut ctx = TransferContext::new(temp.path(), temp.path());
    ctx.user_agent = Some("SavorBot/2.0");

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse("https://example.com/ua.mp4").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("http", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "ua.mp4");

    downloader.transfer(ctx, artifact).await.unwrap();

    let reqs = mock_client.recorded_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].headers.get("user-agent"), Some("SavorBot/2.0"));
}
