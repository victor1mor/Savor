#![deny(unsafe_code)]

use std::fs;
use std::sync::Arc;
use std::time::Duration;

use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::ids::{ArtifactId, JobId, WorkerId};
use savor_domain::job::{FragmentCheckpoint, FragmentStatus, Job};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::DownloadPlan;
use savor_domain::request::DownloadRequest;
use savor_domain::resource::ResourceIdentity;
use savor_download::commit::{AtomicCommitter, CommitJournalEntry, ReconciliationOutcome};
use savor_download::staging::StagingArea;
use savor_storage::sqlite::SqliteStorage;
use savor_storage::{JobRepository, PlanRepository, RequestRepository};
use tempfile::tempdir;

#[tokio::test]
async fn test_crash_recovery_during_planning_phase() {
    let tmp_dir = tempdir().expect("Criar diretório temporário");
    let db_path = tmp_dir.path().join("crash_test.db");

    // 1. Fase 1: Grava requisição e plano parcial, e simula crash do processo fechando o banco
    {
        let storage = SqliteStorage::open(&db_path).expect("Abrir banco");
        storage.run_migrations().expect("Migrações");

        let req = DownloadRequest::builder()
            .url_str("https://example.com/crash_recovery_plan")
            .expect("URL válida")
            .build()
            .expect("Request válido");
        storage.save_request(&req).await.expect("Salvar request");

        let identity = ResourceIdentity::new(
            PlatformId::parse("generic").unwrap(),
            ExtractorId::parse("generic").unwrap(),
            ContentId::parse("plan_crash_123").unwrap(),
        );
        let fmt = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
        let plan = DownloadPlan::builder(req.id, identity)
            .add_selected_format(fmt)
            .build()
            .unwrap();
        storage.save_plan(&plan).await.expect("Salvar plano");
        // Crash simulado aqui (drop da conexão)
    }

    // 2. Fase 2: Reabertura após crash / reinicialização
    {
        let storage = SqliteStorage::open(&db_path).expect("Reabrir banco após crash");
        let integrity = storage.integrity_check().expect("Integridade SQLite");
        assert!(integrity, "Banco SQLite deve estar íntegro após crash");

        let all_tables = storage.list_tables().expect("Tabelas SQLite");
        assert!(
            all_tables.contains(&"plans".to_string()),
            "Tabela plans deve persistir intacta"
        );
    }
}

#[tokio::test]
async fn test_crash_recovery_during_staging_and_fragment_checkpoints() {
    let tmp_dir = tempdir().expect("Criar diretório temporário");
    let staging_root = tmp_dir.path().join("staging");
    let db_path = tmp_dir.path().join("fragments.db");

    let storage = SqliteStorage::open(&db_path).expect("Abrir banco");
    storage.run_migrations().expect("Migrações");

    let req = DownloadRequest::builder()
        .url_str("https://example.com/fragment_crash")
        .unwrap()
        .build()
        .unwrap();
    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("generic").unwrap(),
        ExtractorId::parse("generic").unwrap(),
        ContentId::parse("frag_content_123").unwrap(),
    );
    let fmt = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(fmt)
        .build()
        .unwrap();
    storage.save_plan(&plan).await.unwrap();

    let job_id = JobId::new();
    let job = Job::with_details(job_id, plan.id, 5);
    storage.save_job(&job).await.unwrap();

    let staging = StagingArea::new(&staging_root, job_id);
    staging.create_dirs().expect("Criar diretórios de staging");

    // 1. Simula escrita de fragmento 0 e gravação de checkpoint
    let part0 = staging.job_dir().join("part_0.ts");
    fs::write(&part0, b"FRAGMENT_0_DATA").expect("Escrever parte 0");

    let checkpoint0 = FragmentCheckpoint::new("f0", job_id, 0, FragmentStatus::Completed)
        .with_downloaded_bytes(15)
        .with_checksum("sample_checksum");

    storage
        .save_fragment_checkpoint(&checkpoint0)
        .await
        .expect("Salvar checkpoint");

    // 2. Simula crash durante escrita do fragmento 1 (arquivo corrompido/incompleto sem checkpoint confirmado)
    let part1 = staging.job_dir().join("part_1.ts");
    fs::write(&part1, b"PARTIAL_").expect("Escrever fragmento incompleto");

    // 3. Recuperação: reabertura do banco e reconciliação dos checkpoints
    let recovered_storage = SqliteStorage::open(&db_path).expect("Reabrir banco");
    let checkpoints = recovered_storage
        .get_fragment_checkpoints(&job_id)
        .await
        .expect("Carregar checkpoints");

    assert_eq!(checkpoints.len(), 1);
    assert_eq!(checkpoints[0].sequence, 0);
    assert_eq!(checkpoints[0].status, FragmentStatus::Completed);

    // O fragmento 0 permanece intacto
    let read_part0 = fs::read_to_string(&part0).expect("Ler parte 0");
    assert_eq!(read_part0, "FRAGMENT_0_DATA");
}

#[tokio::test]
async fn test_crash_recovery_atomic_commit_journal_reconciliation() {
    let tmp_dir = tempdir().expect("Criar diretório temporário");
    let staging_root = tmp_dir.path().join("staging");
    let job_id = JobId::new();
    let staging = StagingArea::new(&staging_root, job_id);
    staging.create_dirs().expect("Criar staging");

    let artifact_id = ArtifactId::new();
    let staging_file = staging.job_dir().join("staged_video.mp4");
    let dest_file = tmp_dir.path().join("final_dest_video.mp4");

    fs::write(&staging_file, b"FINAL_VIDEO_CONTENT").expect("Criar staging file");

    // Caso: Crash com estado Pending (staging existe, destino não existe ainda)
    let entry = CommitJournalEntry::new(
        job_id,
        artifact_id,
        &staging_file,
        &dest_file,
        Some("dummy_blake3".to_string()),
        19,
    );

    AtomicCommitter::save_journal_entry(&staging, &entry).expect("Gravar journal entry");

    // Reconciliação pós-crash
    let reports = AtomicCommitter::reconcile_staging(&staging).expect("Reconciliar journal");
    assert_eq!(reports.len(), 1);
    assert_eq!(
        reports[0].outcome,
        ReconciliationOutcome::ReconciledFromPending
    );
    assert!(
        dest_file.exists(),
        "Arquivo deve ter sido movido com sucesso para destino"
    );
    assert!(
        !staging_file.exists(),
        "Arquivo de staging deve ter sido limpo"
    );
}

#[tokio::test]
async fn test_crash_recovery_expired_worker_leases() {
    let tmp_dir = tempdir().expect("Criar diretório temporário");
    let db_path = tmp_dir.path().join("worker_crash.db");

    let storage = Arc::new(SqliteStorage::open(&db_path).expect("Abrir banco"));
    storage.run_migrations().expect("Migrações");

    let req = DownloadRequest::builder()
        .url_str("https://example.com/worker_lease_crash")
        .unwrap()
        .build()
        .unwrap();
    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("generic").unwrap(),
        ExtractorId::parse("generic").unwrap(),
        ContentId::parse("lease_crash_test").unwrap(),
    );
    let fmt = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(fmt)
        .build()
        .unwrap();
    storage.save_plan(&plan).await.unwrap();

    let job = Job::with_details(JobId::new(), plan.id, 10);
    storage.save_job(&job).await.unwrap();

    // Simula aquisição de lease por um worker que subsequentemente sofreu crash (SIGKILL)
    let dead_worker = WorkerId::new();
    let leased_job = storage
        .lease_next(dead_worker, Duration::from_secs(1))
        .await
        .unwrap();
    assert!(
        leased_job.is_some(),
        "Worker deve ter adquirido lease inicial"
    );

    // Aguarda expiração do TTL da lease no banco (timestamp Unix em segundos)
    tokio::time::sleep(Duration::from_millis(2100)).await;

    // Recuperação pós-crash: liberação de leases expiradas
    let recovered_count = storage.recover_expired_leases().await.unwrap();
    assert_eq!(
        recovered_count, 1,
        "Exatamente um lease expirado deve ser recuperado"
    );

    // Um novo worker agora pode adquirir o job sem bloqueio
    let new_worker = WorkerId::new();
    let new_leased = storage
        .lease_next(new_worker, Duration::from_secs(5))
        .await
        .unwrap();
    assert!(
        new_leased.is_some(),
        "Novo worker deve conseguir adquirir o job após recuperação"
    );
}
