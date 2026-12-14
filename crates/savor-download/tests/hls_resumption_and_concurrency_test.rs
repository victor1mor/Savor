#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::sync::Arc;

use tempfile::tempdir;

use savor_domain::ids::{JobId, PlanId};
use savor_domain::job::FragmentStatus;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::urls::MediaUrl;
use savor_download::hls::{FragmentStore, HlsDownloader, InMemoryFragmentStore};
use savor_download::{Downloader, TransferContext};
use savor_net::http_client::HttpResponse;
use savor_net::mock_client::MockHttpClient;

#[tokio::test]
async fn test_hls_resumption_skips_completed_fragments() {
    let mock_client = Arc::new(MockHttpClient::new());

    let manifest = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:10
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:10.0,
seg0.ts
#EXTINF:10.0,
seg1.ts
#EXTINF:10.0,
seg2.ts
#EXT-X-ENDLIST
"#;

    let manifest_url = "https://example.com/hls/stream.m3u8";
    // Manifest fetch response
    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    // 1ª execução: seg0 pronto, seg1 falha (404). Antes, o teste plantava `frag_0.tmp` com
    // checkpoint pelo índice interno; a retomada agora é pela sequência de mídia + URI, com
    // tamanho e checksum conferidos (achado 11 da auditoria).
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg0.ts",
        b"PART0_".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        404,
        "https://example.com/hls/seg1.ts",
        Vec::new(),
    ));
    // 2ª execução: manifest e SÓ seg1 e seg2, porque o seg0 já está pronto.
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

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("hls", "ts", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "resumed.ts");

    let store = Arc::new(InMemoryFragmentStore::new());
    let staging = ctx.staging_area(job_id);

    // Concorrência 1 na 1ª execução: o seg1 só começa depois do seg0 (fila FIFO do mock).
    let first = HlsDownloader::new(mock_client.clone()).with_fragment_store(store.clone());
    assert!(first.transfer(ctx.clone(), artifact.clone()).await.is_err());

    let downloader = HlsDownloader::new(mock_client.clone())
        .with_concurrency(2)
        .with_fragment_store(store.clone());

    mock_client.clear_requests();
    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();
    assert!(mock_client
        .recorded_requests()
        .iter()
        .all(|r| !r.url.ends_with("seg0.ts")));

    assert_eq!(report.bytes_transferred, 17); // PART0_(6) + PART1_(6) + PART2(5) = 17

    // Verificar arquivo final concatenado
    let staged_file = staging.staged_artifact_path(report.artifact_id);
    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, b"PART0_PART1_PART2");

    // Verificar checkpoints finais no store
    let checkpoints = store.load_checkpoints(job_id).await.unwrap();
    assert_eq!(checkpoints.len(), 3);
    assert!(checkpoints
        .iter()
        .all(|c| c.status == FragmentStatus::Completed));
}

#[tokio::test]
async fn test_hls_concurrent_download_order_integrity() {
    let mock_client = Arc::new(MockHttpClient::new());

    let manifest = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:5
#EXTINF:5.0,
chunk0.ts
#EXTINF:5.0,
chunk1.ts
#EXTINF:5.0,
chunk2.ts
#EXTINF:5.0,
chunk3.ts
#EXT-X-ENDLIST
"#;

    let manifest_url = "https://cdn.example.com/live/playlist.m3u8";
    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://cdn.example.com/live/chunk0.ts",
        b"[C0]".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://cdn.example.com/live/chunk1.ts",
        b"[C1]".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://cdn.example.com/live/chunk2.ts",
        b"[C2]".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://cdn.example.com/live/chunk3.ts",
        b"[C3]".to_vec(),
    ));

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("hls", "ts", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "concat.ts");

    let store = Arc::new(InMemoryFragmentStore::new());

    let downloader = HlsDownloader::new(mock_client)
        .with_concurrency(4)
        .with_fragment_store(store.clone());

    assert_eq!(downloader.concurrency(), 4);

    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();

    assert_eq!(report.bytes_transferred, 16);

    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let staging = ctx.staging_area(job_id);
    let content = fs::read(staging.staged_artifact_path(report.artifact_id)).unwrap();
    assert_eq!(content, b"[C0][C1][C2][C3]");
}
