#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::sync::Arc;

use tempfile::tempdir;

use savor_domain::ids::{JobId, PlanId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::urls::MediaUrl;
use savor_download::http::HttpDownloader;
use savor_download::identity::RemoteIdentity;
use savor_download::{Downloader, TransferContext};
use savor_net::http_client::HttpResponse;
use savor_net::mock_client::MockHttpClient;

#[tokio::test]
async fn test_staging_remote_identity_roundtrip() {
    let temp = tempdir().unwrap();
    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());

    let ctx = TransferContext::new(temp.path(), temp.path());
    let staging = ctx.staging_area(job_id);
    staging.create_dirs().unwrap();

    let media_url = MediaUrl::parse("https://example.com/file.bin").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("http", "bin", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "file.bin");

    assert!(staging.load_remote_identity(artifact.id).is_none());

    let mut identity = RemoteIdentity::new();
    identity.etag = Some("\"v1-etag\"".to_string());
    identity.last_modified = Some("Wed, 21 Oct 2025 07:28:00 GMT".to_string());
    identity.content_length = Some(1024);
    identity.accept_ranges = true;

    staging
        .save_remote_identity(artifact.id, &identity)
        .unwrap();

    let loaded = staging.load_remote_identity(artifact.id).unwrap();
    assert_eq!(loaded, identity);
}

#[tokio::test]
async fn test_etag_change_triggers_explicit_restart() {
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let media_url = MediaUrl::parse("https://example.com/video.mp4").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("http", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "video.mp4");

    let staging = ctx.staging_area(job_id);
    staging.create_dirs().unwrap();
    let staged_file = staging.staged_artifact_path(artifact.id);
    fs::write(&staged_file, b"STALE_PARTIAL_BYTES_").unwrap();

    // Salva identidade prévia v1 no staging
    let mut prev_identity = RemoteIdentity::new();
    prev_identity.etag = Some("\"v1-etag\"".to_string());
    prev_identity.content_length = Some(100);
    staging
        .save_remote_identity(artifact.id, &prev_identity)
        .unwrap();

    let mock_client = Arc::new(MockHttpClient::new());
    // 1ª resposta para a requisição Range: bytes=20- com ETag v2 (alterada!)
    let mock_resp1 = HttpResponse::new(206, "https://example.com/video.mp4", b"RESTO".to_vec())
        .with_header("ETag", "\"v2-etag\"")
        .with_header("Content-Length", "200");
    // 2ª resposta para a requisição completa a partir de offset 0 (restart)
    let mock_resp2 = HttpResponse::new(
        200,
        "https://example.com/video.mp4",
        b"FULL_FRESH_CONTENT_V2".to_vec(),
    )
    .with_header("ETag", "\"v2-etag\"")
    .with_header("Content-Length", "21");

    mock_client.push_response(mock_resp1);
    mock_client.push_response(mock_resp2);

    let downloader = HttpDownloader::new(Arc::clone(&mock_client) as _);
    let report = downloader.transfer(ctx, artifact.clone()).await.unwrap();

    // Verifica que 2 requisições foram registradas: 1 Range descartada e 1 GET do offset 0
    let reqs = mock_client.recorded_requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].headers.get("range"), Some("bytes=20-"));
    assert_eq!(reqs[1].headers.get("range"), None);

    // O arquivo em staging deve conter estritamente a nova resposta completa de offset 0
    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, b"FULL_FRESH_CONTENT_V2");
    assert_eq!(report.bytes_transferred, 21);

    // Identidade remota salva no staging deve estar atualizada para v2
    let updated_identity = staging.load_remote_identity(artifact.id).unwrap();
    assert_eq!(updated_identity.etag.as_deref(), Some("\"v2-etag\""));
}

#[tokio::test]
async fn test_content_length_change_triggers_explicit_restart() {
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let media_url = MediaUrl::parse("https://example.com/video.mp4").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("http", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "video.mp4");

    let staging = ctx.staging_area(job_id);
    staging.create_dirs().unwrap();
    let staged_file = staging.staged_artifact_path(artifact.id);
    fs::write(&staged_file, b"OLD_BYTES_").unwrap();

    let mut prev_identity = RemoteIdentity::new();
    prev_identity.etag = Some("\"same-etag\"".to_string());
    prev_identity.content_length = Some(100);
    staging
        .save_remote_identity(artifact.id, &prev_identity)
        .unwrap();

    let mock_client = Arc::new(MockHttpClient::new());
    // Resposta Range retorna Content-Length total modificado (200 bytes ao invés de 100)
    let mock_resp1 = HttpResponse::new(206, "https://example.com/video.mp4", b"PART".to_vec())
        .with_header("ETag", "\"same-etag\"")
        .with_header("Content-Range", "bytes 10-19/200");
    let mock_resp2 = HttpResponse::new(
        200,
        "https://example.com/video.mp4",
        b"NEW_RESIZED_FILE_PAYLOAD".to_vec(),
    )
    .with_header("ETag", "\"same-etag\"")
    .with_header("Content-Length", "24");

    mock_client.push_response(mock_resp1);
    mock_client.push_response(mock_resp2);

    let downloader = HttpDownloader::new(Arc::clone(&mock_client) as _);
    let report = downloader.transfer(ctx, artifact.clone()).await.unwrap();

    let reqs = mock_client.recorded_requests();
    assert_eq!(reqs.len(), 2);
    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, b"NEW_RESIZED_FILE_PAYLOAD");
    assert_eq!(report.bytes_transferred, 24);
}

#[tokio::test]
async fn test_compatible_identity_allows_resumption() {
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let media_url = MediaUrl::parse("https://example.com/video.mp4").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("http", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "video.mp4");

    let staging = ctx.staging_area(job_id);
    staging.create_dirs().unwrap();
    let staged_file = staging.staged_artifact_path(artifact.id);
    fs::write(&staged_file, b"FIRST_HALF_").unwrap();

    let mut prev_identity = RemoteIdentity::new();
    prev_identity.etag = Some("\"stable-etag\"".to_string());
    prev_identity.content_length = Some(22);
    staging
        .save_remote_identity(artifact.id, &prev_identity)
        .unwrap();

    let mock_client = Arc::new(MockHttpClient::new());
    let mock_resp = HttpResponse::new(
        206,
        "https://example.com/video.mp4",
        b"SECOND_HALF".to_vec(),
    )
    .with_header("ETag", "\"stable-etag\"")
    .with_header("Content-Range", "bytes 11-21/22");
    mock_client.push_response(mock_resp);

    let downloader = HttpDownloader::new(Arc::clone(&mock_client) as _);
    let report = downloader.transfer(ctx, artifact.clone()).await.unwrap();

    let reqs = mock_client.recorded_requests();
    assert_eq!(reqs.len(), 1);

    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, b"FIRST_HALF_SECOND_HALF");
    assert_eq!(report.bytes_transferred, 22);
}
