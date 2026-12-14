#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tempfile::tempdir;

use savor_domain::ids::{JobId, PlanId};
use savor_domain::job::FragmentStatus;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::progress::ProgressThrottleConfig;
use savor_domain::urls::MediaUrl;
use savor_download::hls::{FragmentStore, HlsDownloader, InMemoryFragmentStore};
use savor_download::{Downloader, TransferContext};
use savor_net::http_client::HttpResponse;
use savor_net::mock_client::MockHttpClient;

#[tokio::test]
async fn test_hls_live_stream_polling_and_finalization() {
    let mock_client = Arc::new(MockHttpClient::new());
    let manifest_url = "https://example.com/hls/live.m3u8";

    // 1º Polling: 2 segmentos, sem #EXT-X-ENDLIST (is_endlist = false)
    let manifest1 = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:2
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:2.0,
seg0.ts
#EXTINF:2.0,
seg1.ts
"#;

    // 2º Polling: 3 segmentos (adiciona seg2.ts), sem #EXT-X-ENDLIST
    let manifest2 = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:2
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:2.0,
seg0.ts
#EXTINF:2.0,
seg1.ts
#EXTINF:2.0,
seg2.ts
"#;

    // 3º Polling: 3 segmentos, com #EXT-X-ENDLIST (finalização)
    let manifest3 = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:2
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:2.0,
seg0.ts
#EXTINF:2.0,
seg1.ts
#EXTINF:2.0,
seg2.ts
#EXT-X-ENDLIST
"#;

    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest1.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg0.ts",
        b"LIVE0_".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg1.ts",
        b"LIVE1_".to_vec(),
    ));

    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest2.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg2.ts",
        b"LIVE2_END".to_vec(),
    ));

    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest3.as_bytes().to_vec(),
    ));

    let progress_bytes = Arc::new(AtomicU64::new(0));
    let progress_clone = Arc::clone(&progress_bytes);

    let downloader = HlsDownloader::new(mock_client)
        .with_live_poll_interval(Duration::from_millis(1))
        .with_max_live_polls(10)
        .with_throttle_config(ProgressThrottleConfig::new(Duration::from_millis(1)))
        .with_progress_callback(move |snap| {
            progress_clone.store(snap.bytes_downloaded, Ordering::SeqCst);
        });

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("hls", "ts", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "live_output.ts");
    let artifact_id = artifact.id;

    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();

    assert_eq!(report.artifact_id, artifact_id);
    assert_eq!(report.bytes_transferred, 21); // 6 + 6 + 9 = 21
    assert!(report.checksum_blake3.is_some());
    assert_eq!(progress_bytes.load(Ordering::SeqCst), 21);

    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let staging = ctx.staging_area(job_id);
    let staged_file = staging.staged_artifact_path(artifact_id);
    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, b"LIVE0_LIVE1_LIVE2_END");
}

#[tokio::test]
async fn test_hls_live_stream_resumption_with_checkpoints() {
    let mock_client = Arc::new(MockHttpClient::new());
    let manifest_url = "https://example.com/hls/live_resume.m3u8";

    let manifest = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:2
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:2.0,
seg0.ts
#EXTINF:2.0,
seg1.ts
#EXT-X-ENDLIST
"#;

    // Antes, o teste plantava `frag_0.tmp` com checkpoint pelo índice interno (0); a retomada
    // agora é pela sequência de mídia + URI (achado 11 da auditoria). O fragmento #0 vem de uma
    // execução anterior de verdade, que falhou no #1.
    // 1ª execução: manifest, seg0 OK, seg1 404.
    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg0.ts",
        b"PART1_".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        404,
        "https://example.com/hls/seg1.ts",
        Vec::new(),
    ));
    // 2ª execução: manifest e só o seg1.
    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg1.ts",
        b"PART2".to_vec(),
    ));

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let staging = ctx.staging_area(job_id);

    let store = Arc::new(InMemoryFragmentStore::new());
    let downloader = HlsDownloader::new(mock_client.clone())
        .with_fragment_store(store.clone())
        .with_live_poll_interval(Duration::from_millis(1));

    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("hls", "ts", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "resume_output.ts");
    let artifact_id = artifact.id;

    assert!(downloader
        .transfer(ctx.clone(), artifact.clone())
        .await
        .is_err());
    let completed = store.load_checkpoints(job_id).await.unwrap();
    assert!(completed
        .iter()
        .any(|c| c.status == FragmentStatus::Completed && c.downloaded_bytes == 6));

    mock_client.clear_requests();
    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();
    assert!(
        mock_client
            .recorded_requests()
            .iter()
            .all(|r| !r.url.ends_with("seg0.ts")),
        "seg0 já estava pronto e conferido"
    );

    assert_eq!(report.artifact_id, artifact_id);
    assert_eq!(report.bytes_transferred, 11);

    let staged_file = staging.staged_artifact_path(artifact_id);
    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, b"PART1_PART2");
}

#[tokio::test]
async fn test_hls_live_duration_limit_counts_recorded_media_not_wall_clock() {
    let mock_client = Arc::new(MockHttpClient::new());
    let manifest_url = "https://example.com/hls/live_limit.m3u8";

    // A janela inicial da live já traz 4 segmentos de 5 s (20 s de mídia), sem ENDLIST.
    let manifest = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:5
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:5.0,
seg0.ts
#EXTINF:5.0,
seg1.ts
#EXTINF:5.0,
seg2.ts
#EXTINF:5.0,
seg3.ts
"#;
    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    for i in 0..2 {
        mock_client.push_response(HttpResponse::new(
            200,
            format!("https://example.com/hls/seg{i}.ts"),
            format!("SEG{i}_").into_bytes(),
        ));
    }

    // Limite de 10 s: só os 2 primeiros segmentos (10 s de mídia) entram no arquivo,
    // mesmo que o relógio ainda não tenha chegado a 10 s.
    let downloader = HlsDownloader::new(mock_client)
        .with_live_poll_interval(Duration::from_millis(1))
        .with_max_live_duration(Duration::from_secs(10));

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("hls", "ts", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "live_limit.ts");
    let artifact_id = artifact.id;

    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();

    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let staged_file = ctx.staging_area(job_id).staged_artifact_path(artifact_id);
    assert_eq!(fs::read(&staged_file).unwrap(), b"SEG0_SEG1_");
    assert_eq!(report.bytes_transferred, 10);
}
