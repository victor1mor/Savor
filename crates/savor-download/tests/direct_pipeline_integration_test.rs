#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::sync::Arc;
use tempfile::tempdir;

use savor_core::DirectDownloadPipeline;
use savor_domain::events::DomainEventPayload;
use savor_domain::job::JobState;
use savor_download::HttpDownloader;
use savor_net::{HttpResponse, MockHttpClient};
use savor_storage::OutboxRepository;
use savor_testkit::FakeJobRepository;

#[tokio::test]
async fn test_direct_pipeline_end_to_end_download() {
    let target_url = "https://example.com/media/sample_file.mp4";
    let payload = vec![0xA5u8; 64 * 1024]; // 64 KB de dados de teste

    let output_dir = tempdir().expect("Deve criar output_dir");
    let staging = output_dir.path().join(".savor-staging");

    let storage = FakeJobRepository::default();

    let client = Arc::new(MockHttpClient::new());
    client.set_default_response(HttpResponse::new(200, target_url, payload.clone()));

    let downloader = HttpDownloader::new(client);

    let pipeline = DirectDownloadPipeline::new(downloader, &storage);

    let (job, final_file_path, report) = pipeline
        .execute(
            target_url,
            output_dir.path(),
            &staging,
            savor_domain::policies::FormatPolicy::default(),
        )
        .await
        .expect("O pipeline de download direto deve ser concluído com sucesso");

    assert_eq!(job.state, JobState::Completed);
    assert!(!staging.exists());
    assert_eq!(report.bytes_transferred, payload.len() as u64);
    assert!(report.checksum_blake3.is_some());
    assert!(final_file_path.exists());

    let downloaded_bytes =
        fs::read(&final_file_path).expect("O arquivo final no destino deve ser legível");
    assert_eq!(downloaded_bytes, payload);

    let outbox_events = storage
        .get_outbox_events(&job.id)
        .await
        .expect("A busca de eventos do Outbox deve ser bem sucedida");

    let has_completed_event = outbox_events.iter().any(|ev| match &ev.payload {
        DomainEventPayload::JobCompleted { job_id, .. } => *job_id == job.id,
        _ => false,
    });

    assert!(
        has_completed_event,
        "O evento JobCompleted deve ser gravado no Outbox ao finalizar"
    );
}
