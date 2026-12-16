#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tempfile::tempdir;

use savor_domain::ids::{JobId, PlanId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::progress::ProgressThrottleConfig;
use savor_domain::urls::MediaUrl;
use savor_download::hls::{resolve_relative_url, HlsDownloader};
use savor_download::{Downloader, TransferContext};
use savor_net::http_client::HttpResponse;
use savor_net::mock_client::MockHttpClient;
use url::Url;

#[test]
fn test_resolve_relative_url() {
    let base = Url::parse("https://example.com/hls/master/media.m3u8").unwrap();

    let res1 = resolve_relative_url(&base, "seg1.ts").unwrap();
    assert_eq!(res1, "https://example.com/hls/master/seg1.ts");

    let res2 = resolve_relative_url(&base, "/root_seg.ts").unwrap();
    assert_eq!(res2, "https://example.com/root_seg.ts");

    let res3 = resolve_relative_url(&base, "https://other.com/abs.ts").unwrap();
    assert_eq!(res3, "https://other.com/abs.ts");
}

#[test]
fn test_invalid_hls_reference_hides_base_and_segment() {
    let base = Url::parse("https://origem.invalid/lista.m3u8?ref=oculta").unwrap();
    let err = resolve_relative_url(&base, "//destino.invalid:porta/trecho.ts?ref=oculta")
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.as_str(), "RELATIVE_URL_RESOLVE_FAILED");
    assert_eq!(err.category, savor_domain::errors::ErrorCategory::Input);
    assert!(err
        .user_message
        .contains(savor_domain::REDACTED_PLACEHOLDER));
    assert!(err
        .user_message
        .ends_with(&url::ParseError::InvalidPort.to_string()));
    for part in [
        "origem.invalid",
        "lista.m3u8",
        "destino.invalid",
        "trecho.ts",
        "oculta",
    ] {
        assert!(!err.user_message.contains(part));
    }
}

#[tokio::test]
async fn test_hls_vod_download_simple() {
    let mock_client = Arc::new(MockHttpClient::new());

    let manifest = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:10
#EXT-X-MEDIA-SEQUENCE:0
#EXT-X-PLAYLIST-TYPE:VOD
#EXTINF:10.0,
seg1.ts
#EXTINF:10.0,
seg2.ts
#EXT-X-ENDLIST
"#;

    let manifest_url = "https://example.com/hls/stream.m3u8";
    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg1.ts",
        b"PART1_".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg2.ts",
        b"PART2".to_vec(),
    ));

    let progress_bytes = Arc::new(AtomicU64::new(0));
    let progress_clone = Arc::clone(&progress_bytes);

    let downloader = HlsDownloader::new(mock_client)
        .with_throttle_config(ProgressThrottleConfig::new(Duration::from_millis(1)))
        .with_progress_callback(move |snap| {
            progress_clone.store(snap.bytes_downloaded, Ordering::SeqCst);
        });

    assert!(downloader.supports(Protocol::Hls));
    assert!(!downloader.supports(Protocol::Direct));

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("hls", "ts", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "output.ts");
    let artifact_id = artifact.id;

    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();

    assert_eq!(report.artifact_id, artifact_id);
    assert_eq!(report.bytes_transferred, 11);
    assert!(report.checksum_blake3.is_some());
    assert_eq!(progress_bytes.load(Ordering::SeqCst), 11);

    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let staging = ctx.staging_area(job_id);
    let staged_file = staging.staged_artifact_path(artifact_id);
    assert!(staged_file.exists());

    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, b"PART1_PART2");
}

#[tokio::test]
async fn test_hls_vod_download_with_init_segment() {
    let mock_client = Arc::new(MockHttpClient::new());

    let manifest = r#"#EXTM3U
#EXT-X-VERSION:6
#EXT-X-TARGETDURATION:6
#EXT-X-MAP:URI="init.mp4"
#EXTINF:6.0,
segment0.m4s
#EXTINF:6.0,
segment1.m4s
#EXT-X-ENDLIST
"#;

    let manifest_url = "https://cdn.example.com/vod/playlist.m3u8";
    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://cdn.example.com/vod/init.mp4",
        b"HEADER_DATA_".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://cdn.example.com/vod/segment0.m4s",
        b"SEG0_".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://cdn.example.com/vod/segment1.m4s",
        b"SEG1".to_vec(),
    ));

    let downloader = HlsDownloader::new(mock_client);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("hls", "mp4", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "video.mp4");
    let artifact_id = artifact.id;

    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();

    assert_eq!(report.bytes_transferred, 21); // 12 + 5 + 4 = 21

    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let staging = ctx.staging_area(job_id);
    let content = fs::read(staging.staged_artifact_path(artifact_id)).unwrap();
    assert_eq!(content, b"HEADER_DATA_SEG0_SEG1");
}

#[tokio::test]
async fn test_hls_vod_download_with_byteranges() {
    let mock_client = Arc::new(MockHttpClient::new());

    let manifest = r#"#EXTM3U
#EXT-X-VERSION:4
#EXT-X-TARGETDURATION:5
#EXTINF:5.0,
#EXT-X-BYTERANGE:5@0
big_file.bin
#EXTINF:5.0,
#EXT-X-BYTERANGE:4
big_file.bin
#EXT-X-ENDLIST
"#;

    let manifest_url = "https://example.com/stream/index.m3u8";
    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    // Segment 1 (5 bytes at offset 0 -> Range: bytes=0-4)
    mock_client.push_response(HttpResponse::new(
        206,
        "https://example.com/stream/big_file.bin",
        b"CHUNK".to_vec(),
    ));
    // Segment 2 (4 bytes implicit offset 5 -> Range: bytes=5-8)
    mock_client.push_response(HttpResponse::new(
        206,
        "https://example.com/stream/big_file.bin",
        b"1234".to_vec(),
    ));

    let downloader = HlsDownloader::new(mock_client);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("hls", "bin", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "output.bin");
    let artifact_id = artifact.id;

    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();

    assert_eq!(report.bytes_transferred, 9);

    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let staging = ctx.staging_area(job_id);
    let content = fs::read(staging.staged_artifact_path(artifact_id)).unwrap();
    assert_eq!(content, b"CHUNK1234");
}
