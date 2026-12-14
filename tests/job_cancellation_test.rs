use savor_domain::formats::MediaFormat;
use savor_domain::ids::{JobId, PlanId, RequestId};
use savor_domain::job::{Job, JobState};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::{DownloadPlan, PlannedArtifact};
use savor_domain::request::DownloadRequest;
use savor_domain::urls::MediaUrl;
use savor_storage::{ArchiveRecord, ArchiveRepository, JobRepository, SqliteStorage};
use tempfile::tempdir;

#[tokio::test]
async fn test_job_cancellation_and_archive_rejection() {
    let temp_dir = tempdir().unwrap();
    let db_path = temp_dir.path().join("savor_cancel_test.db");
    let storage = SqliteStorage::connect(&db_path).await.unwrap();

    let request_id = RequestId::new();
    let plan_id = PlanId::new();
    let job_id = JobId::new();

    let request = DownloadRequest::new(request_id, "https://example.com/video");
    let media_url = MediaUrl::parse("https://example.com/stream.mp4").unwrap();
    let format = MediaFormat::new("http", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "output.mp4");

    let plan = DownloadPlan::new(plan_id, request_id, vec![artifact]);
    let mut job = Job::new(job_id, plan_id, request_id, 1);

    storage.save_request(&request).await.unwrap();
    storage.create_plan(&plan).await.unwrap();
    storage.save_job(&job).await.unwrap();

    // 1. Transita para Running e depois cancela
    job.transition_to(JobState::Running).unwrap();
    storage
        .transition(savor_domain::job::JobTransition::new(
            job_id,
            JobState::Queued,
            JobState::Running,
        ))
        .await
        .unwrap();

    let cancelled = storage.cancel_job(&job_id).await.unwrap();
    assert!(cancelled);

    let retrieved_job = storage.get_job(&job_id).await.unwrap().unwrap();
    assert_eq!(retrieved_job.state, JobState::Cancelled);

    // 2. Tenta gravar archive para o job cancelado - DEVE SER REJEITADO
    let archive_record = ArchiveRecord {
        id: format!("arch-{}", job_id),
        platform: "youtube".into(),
        extractor_id: "youtube".into(),
        media_id: "vid123".into(),
        file_path: "/downloads/output.mp4".into(),
        recorded_at: "2026-07-24T12:00:00Z".into(),
    };

    let record_result = storage.record_archive(&job_id, &archive_record).await;
    assert!(record_result.is_err(), "Archive não deve ser gravado em job cancelado");

    let is_archived = storage.is_archived("youtube", "vid123").await.unwrap();
    assert!(!is_archived, "Nenhum archive deve ter sido persistido");
}
