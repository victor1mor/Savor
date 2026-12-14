#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de Soak, Concorrência Sustentada e Release Candidate (S0197).
//!
//! Valida:
//! 1. Fila longa de jobs concorrentes processados por múltiplos workers.
//! 2. Concorrência atômica e ausência de contenção ou deadlocks no SQLite WAL.
//! 3. Recuperação transparente de leases expirados e falhas simuladas de workers.
//! 4. Integridade estrutural do banco de dados e arquivos após stress test.

use std::sync::Arc;
use std::time::Duration;

use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::ids::WorkerId;
use savor_domain::job::{Job, JobCheckpoint, JobState, JobTransition};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::DownloadPlan;
use savor_domain::request::DownloadRequest;
use savor_domain::resource::ResourceIdentity;
use savor_storage::sqlite::SqliteStorage;
use savor_storage::{JobRepository, PlanRepository, RequestRepository};
use tempfile::tempdir;
use tokio::task::JoinSet;

#[tokio::test]
async fn test_soak_long_queue_multi_worker_concurrency() {
    let tmp_dir = tempdir().expect("Criar diretório temporário");
    let db_path = tmp_dir.path().join("soak_test.db");

    let storage = Arc::new(SqliteStorage::open(&db_path).expect("Abrir SQLite"));
    storage.run_migrations().expect("Executar migrações");

    // 1. Enfileiramento de 60 requisições, planos e jobs com prioridades variadas
    let total_jobs = 60;
    for i in 0..total_jobs {
        let req = DownloadRequest::builder()
            .url_str(&format!("https://example.com/soak_media_{i}"))
            .expect("URL válida")
            .build()
            .expect("Request válido");
        storage.save_request(&req).await.expect("Salvar request");

        let identity = ResourceIdentity::new(
            PlatformId::parse("youtube").unwrap(),
            ExtractorId::parse("youtube").unwrap(),
            ContentId::parse(&format!("video_{i:04}")).unwrap(),
        );

        let fmt = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
        let plan = DownloadPlan::builder(req.id, identity)
            .add_selected_format(fmt)
            .build()
            .unwrap();
        storage.save_plan(&plan).await.expect("Salvar plan");

        let mut job = Job::new(plan.id);
        job.priority = i % 5; // Prioridades de 0 a 4
        storage.save_job(&job).await.expect("Salvar job");
    }

    // 2. Execução de 6 workers paralelos processando a fila longa
    let num_workers = 6;
    let mut tasks = JoinSet::new();

    for _ in 0..num_workers {
        let storage_clone = Arc::clone(&storage);
        let worker_id = WorkerId::new();

        tasks.spawn(async move {
            let mut processed_count = 0;
            loop {
                // Tenta fazer lease do próximo job disponível (job passa para Downloading)
                let leased_job = storage_clone
                    .lease_next(worker_id, Duration::from_secs(10))
                    .await
                    .expect("Lease do próximo job");

                match leased_job {
                    Some(job) => {
                        // Simula download e progresso com gravação de checkpoint
                        let checkpoint = JobCheckpoint::new(job.id, 1024 * 1024)
                            .with_total_bytes(1024 * 1024)
                            .with_etag("etag-soak-test");
                        storage_clone
                            .checkpoint(checkpoint)
                            .await
                            .expect("Salvar checkpoint");

                        // Transiciona Downloading -> Verifying -> Committing -> Completed
                        storage_clone
                            .transition(JobTransition::new(
                                job.id,
                                JobState::Downloading,
                                JobState::Verifying,
                            ))
                            .await
                            .expect("Downloading -> Verifying");

                        storage_clone
                            .transition(JobTransition::new(
                                job.id,
                                JobState::Verifying,
                                JobState::Committing,
                            ))
                            .await
                            .expect("Verifying -> Committing");

                        storage_clone
                            .transition(JobTransition::new(
                                job.id,
                                JobState::Committing,
                                JobState::Completed,
                            ))
                            .await
                            .expect("Committing -> Completed");

                        processed_count += 1;
                    }
                    None => {
                        // Não há mais jobs pendentes
                        break;
                    }
                }
            }
            processed_count
        });
    }

    let mut total_processed = 0;
    while let Some(res) = tasks.join_next().await {
        let count = res.expect("Worker executou com sucesso");
        total_processed += count;
    }

    assert_eq!(
        total_processed, total_jobs,
        "Todos os {total_jobs} jobs devem ter sido processados pelos workers"
    );

    // 3. Verificação de integridade total do banco de dados pós-soak
    let is_intact = storage.integrity_check().expect("Integrity check");
    assert!(is_intact, "SQLite deve estar 100% íntegro após o soak test");

    // Verifica que todos os jobs foram concluídos com sucesso
    let all_jobs = storage.list_jobs(200, 0).await.expect("Listar jobs");
    assert_eq!(all_jobs.len(), total_jobs as usize);
    for job in all_jobs {
        assert_eq!(
            job.state,
            JobState::Completed,
            "Job {} deve estar Completed",
            job.id
        );
    }
}

#[tokio::test]
async fn test_soak_lease_expiration_and_crash_recovery_under_load() {
    let tmp_dir = tempdir().expect("Criar diretório temporário");
    let db_path = tmp_dir.path().join("lease_crash.db");

    let storage = Arc::new(SqliteStorage::open(&db_path).expect("Abrir SQLite"));
    storage.run_migrations().expect("Executar migrações");

    // Cria requisição, plano e job válidos no banco
    let req = DownloadRequest::builder()
        .url_str("https://example.com/lease_crash_video")
        .expect("URL válida")
        .build()
        .expect("Request válido");
    storage.save_request(&req).await.expect("Salvar request");

    let identity = ResourceIdentity::new(
        PlatformId::parse("youtube").unwrap(),
        ExtractorId::parse("youtube").unwrap(),
        ContentId::parse("crash_recover_vid").unwrap(),
    );

    let fmt = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(fmt)
        .build()
        .unwrap();
    storage.save_plan(&plan).await.expect("Salvar plano");

    let job = Job::new(plan.id);
    storage.save_job(&job).await.expect("Salvar job");

    let worker_1 = WorkerId::new();
    let worker_2 = WorkerId::new();

    // Worker 1 adquire lease de 1s
    let leased_1 = storage
        .lease_next(worker_1, Duration::from_secs(1))
        .await
        .expect("Lease worker 1");
    assert!(leased_1.is_some());

    // Simula crash do worker 1: espera o lease expirar (2.1s)
    tokio::time::sleep(Duration::from_millis(2100)).await;

    // Recupera leases expirados (retorna o job para Queued)
    let reclaimed = storage
        .recover_expired_leases()
        .await
        .expect("Recover leases");
    assert_eq!(reclaimed, 1, "Lease expirado deve ser recuperado");

    // Worker 2 adquire o job recuperado (passa para Downloading)
    let leased_2 = storage
        .lease_next(worker_2, Duration::from_secs(5))
        .await
        .expect("Lease worker 2");
    assert!(leased_2.is_some());
    let job_2 = leased_2.unwrap();
    assert_eq!(job_2.id, job.id);

    // Transiciona Downloading -> Verifying -> Committing -> Completed
    storage
        .transition(JobTransition::new(
            job.id,
            JobState::Downloading,
            JobState::Verifying,
        ))
        .await
        .expect("Downloading -> Verifying");

    storage
        .transition(JobTransition::new(
            job.id,
            JobState::Verifying,
            JobState::Committing,
        ))
        .await
        .expect("Verifying -> Committing");

    storage
        .transition(JobTransition::new(
            job.id,
            JobState::Committing,
            JobState::Completed,
        ))
        .await
        .expect("Committing -> Completed");

    let final_job = storage.get_job(&job.id).await.expect("Get job").unwrap();
    assert_eq!(final_job.state, JobState::Completed);
}
