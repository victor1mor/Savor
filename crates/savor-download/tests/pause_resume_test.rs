#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use tempfile::tempdir;

use savor_domain::errors::DownloadError;
use savor_domain::ids::{JobId, PlanId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::urls::MediaUrl;
use savor_download::{Downloader, HttpDownloader, PauseToken, TransferContext};
use savor_net::http_client::HttpResponse;
use savor_net::mock_client::MockHttpClient;

#[tokio::test]
async fn test_http_downloader_cooperative_pause_and_resumption() {
    let mock_client = Arc::new(MockHttpClient::new());
    let body = vec![0xABu8; 1000];
    let mock_resp = HttpResponse::new(200, "https://example.com/large_stream.bin", body)
        .with_header("Content-Length", "1000")
        .with_header("ETag", "\"etag-stream-v1\"");
    mock_client.push_response(mock_resp);

    let downloader = HttpDownloader::new(mock_client);

    let temp = tempdir().unwrap();
    let dest = tempdir().unwrap();

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse("https://example.com/large_stream.bin").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("http", "bin", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "large_stream.bin");
    let artifact_id = artifact.id;

    let pause_token = PauseToken::new();
    // Ativa a pausa cooperativa antes ou durante o processamento de chunks
    pause_token.pause();

    let mut ctx = TransferContext::new(temp.path(), dest.path()).with_pause_token(pause_token);
    ctx.buffer_size_bytes = Some(100); // 10 chunks de 100 bytes

    let result = downloader.transfer(ctx, artifact).await;

    assert!(result.is_err());
    match result.unwrap_err() {
        DownloadError::Paused(msg) => {
            assert!(msg.contains("pausado cooperativamente"));
        }
        other => panic!("Esperava DownloadError::Paused, mas obteve {other:?}"),
    }

    // Verifica que o arquivo de staging foi criado e preservado
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let staging = savor_download::StagingArea::new(temp.path(), job_id);
    let staged_path = staging.staged_artifact_path(artifact_id);
    assert!(staged_path.exists());
}
