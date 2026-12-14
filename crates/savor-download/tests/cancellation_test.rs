use std::sync::Arc;
use tempfile::tempdir;

use savor_domain::formats::MediaFormat;
use savor_domain::ids::{JobId, PlanId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::urls::MediaUrl;
use savor_download::{CancelMode, CancellationToken, Downloader, HttpDownloader, TransferContext};
use savor_net::http_client::HttpResponse;
use savor_net::mock_client::MockHttpClient;

#[tokio::test]
async fn test_cancellation_token_state() {
    let token = CancellationToken::new();
    assert!(!token.is_cancelled());
    assert_eq!(token.cancel_mode(), None);

    token.cancel(CancelMode::Graceful);
    assert!(token.is_cancelled());
    assert_eq!(token.cancel_mode(), Some(CancelMode::Graceful));

    // Upgrade para Forced
    token.cancel(CancelMode::Forced);
    assert!(token.is_cancelled());
    assert_eq!(token.cancel_mode(), Some(CancelMode::Forced));
}

#[tokio::test]
async fn test_http_downloader_graceful_cancellation() {
    let temp_dir = tempdir().unwrap();
    let dest_dir = tempdir().unwrap();

    let mock_client = MockHttpClient::new();
    let payload = vec![0u8; 64 * 1024];
    mock_client.push_response(HttpResponse::new(
        200,
        "http://example.com/video.mp4",
        payload,
    ));

    let downloader = HttpDownloader::new(Arc::new(mock_client));

    let cancel_token = CancellationToken::new();
    cancel_token.cancel(CancelMode::Graceful);

    let mut ctx = TransferContext::new(temp_dir.path(), dest_dir.path());
    ctx.buffer_size_bytes = Some(1024);
    ctx = ctx.with_cancellation_token(cancel_token);

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse("http://example.com/video.mp4").unwrap();
    let format = MediaFormat::new("http", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "video.mp4");

    let result = downloader.transfer(ctx, artifact).await;
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(err.to_string().contains("cancelado"));
}

#[tokio::test]
async fn test_http_downloader_forced_cancellation_cleans_staging() {
    let temp_dir = tempdir().unwrap();
    let dest_dir = tempdir().unwrap();

    let mock_client = MockHttpClient::new();
    let payload = vec![0u8; 64 * 1024];
    mock_client.push_response(HttpResponse::new(
        200,
        "http://example.com/video.mp4",
        payload,
    ));

    let downloader = HttpDownloader::new(Arc::new(mock_client));

    let cancel_token = CancellationToken::new();
    cancel_token.cancel(CancelMode::Forced);

    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let mut ctx = TransferContext::new(temp_dir.path(), dest_dir.path());
    ctx.buffer_size_bytes = Some(1024);
    ctx = ctx.with_cancellation_token(cancel_token);

    let media_url = MediaUrl::parse("http://example.com/video.mp4").unwrap();
    let format = MediaFormat::new("http", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "video.mp4");

    let staged_path = ctx.staging_area(job_id).staged_artifact_path(artifact.id);

    let result = downloader.transfer(ctx, artifact).await;
    assert!(result.is_err());
    // No modo Forced, o arquivo de staging é limpo imediatamente
    assert!(!staged_path.exists());
}
