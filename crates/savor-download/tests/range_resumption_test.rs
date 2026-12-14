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
use savor_net::http_client::{HttpHeaders, HttpResponse};
use savor_net::mock_client::MockHttpClient;

#[tokio::test]
async fn test_range_resumption_partial_content_206() {
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let media_url = MediaUrl::parse("https://example.com/video.mp4").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("http", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "video.mp4");

    // Pré-cria arquivo parcial no staging ("PARTE1_")
    let staging = ctx.staging_area(job_id);
    staging.create_dirs().unwrap();
    let staged_file = staging.staged_artifact_path(artifact.id);
    fs::write(&staged_file, b"PARTE1_").unwrap();
    // Retomada só com identidade salva no staging (sem ela, o parcial recomeça do zero).
    let mut saved = RemoteIdentity::new();
    saved.etag = Some("\"v1-hash\"".to_string());
    saved.content_length = Some(19);
    staging.save_remote_identity(artifact.id, &saved).unwrap();

    // Mock responde com 206 Partial Content para a segunda metade ("PARTE2_FINAL")
    let mock_client = Arc::new(MockHttpClient::new());
    let mock_resp = HttpResponse::new(
        206,
        "https://example.com/video.mp4",
        b"PARTE2_FINAL".to_vec(),
    )
    .with_header("Content-Range", "bytes 7-18/19")
    .with_header("ETag", "\"v1-hash\"");
    mock_client.push_response(mock_resp);

    let downloader = HttpDownloader::new(Arc::clone(&mock_client) as _);
    let report = downloader.transfer(ctx, artifact).await.unwrap();

    // Valida requisição enviada com cabeçalho Range
    let reqs = mock_client.recorded_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].headers.get("range"), Some("bytes=7-"));

    // Valida relatório e arquivo final concatenado
    assert_eq!(report.bytes_transferred, 19);
    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, b"PARTE1_PARTE2_FINAL");
}

#[tokio::test]
async fn test_range_resumption_fallback_200_ok() {
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let media_url = MediaUrl::parse("https://example.com/stream.mp4").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("http", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "stream.mp4");

    // Pré-cria arquivo com conteúdo legado no staging
    let staging = ctx.staging_area(job_id);
    staging.create_dirs().unwrap();
    let staged_file = staging.staged_artifact_path(artifact.id);
    fs::write(&staged_file, b"LIXO_DE_DOWNLOAD_ANTERIOR").unwrap();

    // Servidor ignora Range e responde 200 OK com o arquivo completo
    let mock_client = Arc::new(MockHttpClient::new());
    let mock_resp = HttpResponse::new(
        200,
        "https://example.com/stream.mp4",
        b"NOVO_CONTEUDO_INTEIRO".to_vec(),
    )
    .with_header("Content-Length", "21");
    mock_client.push_response(mock_resp);

    let downloader = HttpDownloader::new(Arc::clone(&mock_client) as _);
    let report = downloader.transfer(ctx, artifact).await.unwrap();

    // Valida sobrescrita total sem corrupção
    assert_eq!(report.bytes_transferred, 21);
    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, b"NOVO_CONTEUDO_INTEIRO");
}

#[tokio::test]
async fn test_range_resumption_recovery_416() {
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let media_url = MediaUrl::parse("https://example.com/file.bin").unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("http", "bin", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "file.bin");

    // Pré-cria arquivo no staging com tamanho incorreto
    let staging = ctx.staging_area(job_id);
    staging.create_dirs().unwrap();
    let staged_file = staging.staged_artifact_path(artifact.id);
    fs::write(&staged_file, b"CONTEUDO_CORROMPIDO_OU_EXPIRADO").unwrap();
    // Identidade salva: sem ela o parcial nem chegaria a pedir Range.
    let mut saved = RemoteIdentity::new();
    saved.etag = Some("\"v0\"".to_string());
    staging.save_remote_identity(artifact.id, &saved).unwrap();

    let mock_client = Arc::new(MockHttpClient::new());
    // Resposta 1: 416 Range Not Satisfiable
    let mock_416 = HttpResponse::new(416, "https://example.com/file.bin", b"Range Error".to_vec());
    // Resposta 2: 200 OK com download completo
    let mock_200 = HttpResponse::new(
        200,
        "https://example.com/file.bin",
        b"RECURSO_COMPLETO_RECUPEADO".to_vec(),
    );
    mock_client.push_response(mock_416);
    mock_client.push_response(mock_200);

    let downloader = HttpDownloader::new(Arc::clone(&mock_client) as _);
    let report = downloader.transfer(ctx, artifact).await.unwrap();

    let reqs = mock_client.recorded_requests();
    assert_eq!(reqs.len(), 2);
    // Requisição 1 usou Range
    assert!(reqs[0].headers.get("range").is_some());
    // Requisição 2 de recuperação não usou Range
    assert!(reqs[1].headers.get("range").is_none());

    assert_eq!(
        report.bytes_transferred,
        b"RECURSO_COMPLETO_RECUPEADO".len() as u64
    );
    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, b"RECURSO_COMPLETO_RECUPEADO");
}

#[test]
fn test_remote_identity_range_parsing_and_compatibility() {
    let mut headers = HttpHeaders::new();
    headers.insert("Content-Range", "bytes 500-999/2000");
    headers.insert("ETag", "\"abc12345\"");
    headers.insert("Last-Modified", "Wed, 21 Oct 2025 07:28:00 GMT");

    let identity = RemoteIdentity::from_headers(&headers);
    assert_eq!(identity.content_length, Some(2000));
    assert_eq!(identity.etag, Some("\"abc12345\"".to_string()));
    assert_eq!(
        identity.last_modified,
        Some("Wed, 21 Oct 2025 07:28:00 GMT".to_string())
    );

    let mut same_headers = HttpHeaders::new();
    same_headers.insert("ETag", "\"abc12345\"");
    let identity2 = RemoteIdentity::from_headers(&same_headers);

    let mut diff_headers = HttpHeaders::new();
    diff_headers.insert("ETag", "\"xyz98765\"");
    let identity3 = RemoteIdentity::from_headers(&diff_headers);

    assert!(identity.is_compatible_with(&identity2));
    assert!(!identity.is_compatible_with(&identity3));
}
