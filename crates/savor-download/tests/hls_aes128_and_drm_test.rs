#![deny(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::useless_format
)]

//! Testes de integração para descriptografia HLS AES-128 e bloqueio de DRM não suportado.

use std::fs;
use std::sync::Arc;
use tempfile::tempdir;

use savor_domain::formats::MediaFormat;
use savor_domain::ids::{JobId, PlanId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::urls::MediaUrl;
use savor_download::aes128::encrypt_aes_128_cbc;
use savor_download::hls::HlsDownloader;
use savor_download::{Downloader, TransferContext};
use savor_net::http_client::HttpResponse;
use savor_net::mock_client::MockHttpClient;

#[tokio::test]
async fn test_hls_aes128_explicit_iv_success() {
    let mock_client = Arc::new(MockHttpClient::new());
    let key = *b"1234567890123456";
    let iv_hex = "0x000102030405060708090a0b0c0d0e0f";
    let iv_bytes = [
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e,
        0x0f,
    ];

    let seg1_plain = b"Segment 1 Encrypted Content!";
    let seg1_encrypted = encrypt_aes_128_cbc(&key, &iv_bytes, seg1_plain);

    let manifest_url = "https://example.com/hls/playlist.m3u8";
    let key_url = "https://example.com/hls/key.bin";
    let seg_url = "https://example.com/hls/seg1.ts";

    let manifest = format!(
        "#EXTM3U\n\
         #EXT-X-VERSION:3\n\
         #EXT-X-TARGETDURATION:10\n\
         #EXT-X-MEDIA-SEQUENCE:0\n\
         #EXT-X-KEY:METHOD=AES-128,URI=\"{key_url}\",IV={iv_hex}\n\
         #EXTINF:10.0,\n\
         {seg_url}\n\
         #EXT-X-ENDLIST\n"
    );

    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(200, key_url, key.to_vec()));
    mock_client.push_response(HttpResponse::new(200, seg_url, seg1_encrypted));

    let temp = tempdir().expect("Criar tempdir");
    let staging_dir = temp.path().join("staging");
    let dest_dir = temp.path().join("dest");

    let downloader = HlsDownloader::new(mock_client);

    let ctx = TransferContext::new(&staging_dir, &dest_dir);
    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format = MediaFormat::new("hls", "ts", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "output.ts");
    let artifact_id = artifact.id;

    let report = downloader
        .transfer(ctx.clone(), artifact)
        .await
        .expect("Transferência AES-128 explícita deve ser bem sucedida");

    assert_eq!(report.bytes_transferred, seg1_plain.len() as u64);

    let staged_file = ctx.staging_area(job_id).staged_artifact_path(artifact_id);
    let content = fs::read(&staged_file).expect("Ler arquivo staged");
    assert_eq!(content, seg1_plain);
}

#[tokio::test]
async fn test_hls_aes128_implicit_sequence_iv_success() {
    let mock_client = Arc::new(MockHttpClient::new());
    let key = *b"abcdefghijklmnop";
    // IV implícito para o primeiro segmento (seq 0) é 0u128
    let iv_bytes_seq0 = [0u8; 16];

    let seg0_plain = b"Implicit Sequence IV AES-128 Decryption!";
    let seg0_encrypted = encrypt_aes_128_cbc(&key, &iv_bytes_seq0, seg0_plain);

    let manifest_url = "https://example.com/hls/playlist_implicit.m3u8";
    let key_url = "https://example.com/hls/key.bin";
    let seg_url = "https://example.com/hls/seg0.ts";

    let manifest = format!(
        "#EXTM3U\n\
         #EXT-X-VERSION:3\n\
         #EXT-X-TARGETDURATION:10\n\
         #EXT-X-MEDIA-SEQUENCE:0\n\
         #EXT-X-KEY:METHOD=AES-128,URI=\"{key_url}\"\n\
         #EXTINF:10.0,\n\
         {seg_url}\n\
         #EXT-X-ENDLIST\n"
    );

    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(200, key_url, key.to_vec()));
    mock_client.push_response(HttpResponse::new(200, seg_url, seg0_encrypted));

    let temp = tempdir().expect("Criar tempdir");
    let staging_dir = temp.path().join("staging");
    let dest_dir = temp.path().join("dest");

    let downloader = HlsDownloader::new(mock_client);

    let ctx = TransferContext::new(&staging_dir, &dest_dir);
    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format = MediaFormat::new("hls", "ts", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "output_implicit.ts");
    let artifact_id = artifact.id;

    let report = downloader
        .transfer(ctx.clone(), artifact)
        .await
        .expect("Transferência AES-128 sequencial deve ser bem sucedida");

    assert_eq!(report.bytes_transferred, seg0_plain.len() as u64);

    let staged_file = ctx.staging_area(job_id).staged_artifact_path(artifact_id);
    let content = fs::read(&staged_file).expect("Ler arquivo staged");
    assert_eq!(content, seg0_plain);
}

#[tokio::test]
async fn test_hls_unsupported_drm_blocked() {
    let mock_client = Arc::new(MockHttpClient::new());

    let manifest_url = "https://example.com/hls/drm.m3u8";
    let manifest = format!(
        "#EXTM3U\n\
         #EXT-X-VERSION:3\n\
         #EXT-X-TARGETDURATION:10\n\
         #EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"https://example.com/hls/key.bin\"\n\
         #EXTINF:10.0,\n\
         https://example.com/hls/seg0.ts\n\
         #EXT-X-ENDLIST\n"
    );

    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));

    let temp = tempdir().expect("Criar tempdir");
    let staging_dir = temp.path().join("staging");
    let dest_dir = temp.path().join("dest");

    let downloader = HlsDownloader::new(mock_client);

    let ctx = TransferContext::new(&staging_dir, &dest_dir);
    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format = MediaFormat::new("hls", "ts", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "output_drm.ts");

    let err = downloader
        .transfer(ctx, artifact)
        .await
        .expect_err("Transferência com SAMPLE-AES DRM deve ser bloqueada");

    let err_str = err.to_string();
    assert!(
        err_str.contains("HLS_DRM_UNSUPPORTED") || err_str.contains("não é suportado"),
        "Erro de DRM bloqueado não encontrado: {err_str}"
    );
}
