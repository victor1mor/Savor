#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::clone_on_copy
)]

use std::time::Duration;

use savor_domain::errors::StorageError;
use savor_domain::ids::{JobId, WorkerId};
use savor_domain::job::{Job, JobState, JobTransition};
use savor_domain::plan::DownloadPlan;
use savor_domain::request::DownloadRequest;
use savor_storage::sqlite::SqliteStorage;
use savor_storage::{JobRepository, PlanRepository, RequestRepository};
use tempfile::tempdir;

#[test]
fn test_in_memory_pragmas_and_migrations() {
    let storage = SqliteStorage::open_in_memory().expect("Erro ao abrir banco em memória");
    let pragmas = storage
        .validate_pragmas()
        .expect("Erro ao validar pragmas em memória");

    assert!(pragmas.foreign_keys);
    assert_eq!(pragmas.busy_timeout_ms, 5000);

    let applied_first = storage
        .run_migrations()
        .expect("Erro ao executar migrações iniciais");
    assert_eq!(applied_first, 3);

    let applied_second = storage
        .run_migrations()
        .expect("Erro ao executar migrações subsequentes (idempotência)");
    assert_eq!(applied_second, 0);

    let versions = storage
        .applied_migrations()
        .expect("Erro ao listar versões de migrações");
    assert_eq!(versions, vec![1, 2, 3]);

    let tables = storage
        .list_tables()
        .expect("Erro ao listar tabelas do banco");
    let expected_tables = vec![
        "archives",
        "artifacts",
        "content_hashes",
        "daemon_event_log",
        "extractor_cache",
        "extractor_health",
        "formats",
        "fragment_checkpoints",
        "job_dependencies",
        "jobs",
        "outbox_events",
        "plans",
        "requests",
        "resources",
        "schema_migrations",
        "transfer_checkpoints",
    ];
    assert_eq!(tables, expected_tables);
}

#[test]
fn test_file_based_storage_and_wal() {
    let dir = tempdir().expect("Erro ao criar tempdir");
    let db_path = dir.path().join("savor_test.db");

    {
        let storage = SqliteStorage::open(&db_path).expect("Erro ao abrir arquivo SQLite");
        let pragmas = storage
            .validate_pragmas()
            .expect("Erro ao validar pragmas do arquivo");

        assert!(pragmas.foreign_keys);
        assert_eq!(pragmas.journal_mode, "wal");
        assert_eq!(pragmas.busy_timeout_ms, 5000);

        let count = storage
            .run_migrations()
            .expect("Erro ao executar migrações em arquivo");
        assert_eq!(count, 3);
    }

    // Reabrir o banco e verificar que o estado e migrações são persistidos
    {
        let storage = SqliteStorage::open(&db_path).expect("Erro ao reabrir arquivo SQLite");
        let versions = storage
            .applied_migrations()
            .expect("Erro ao consultar migrações do banco existente");
        assert_eq!(versions, vec![1, 2, 3]);

        let tables = storage
            .list_tables()
            .expect("Erro ao consultar tabelas persistidas");
        assert_eq!(tables.len(), 16);
    }
}

#[test]
fn test_custom_migration_versioning() {
    let storage = SqliteStorage::open_in_memory().expect("Erro ao abrir banco");
    storage.run_migrations().expect("Erro nas migrações base");

    let custom_migration = savor_storage::Migration {
        version: 4,
        name: "0004_add_test_index",
        sql: "CREATE INDEX idx_requests_url ON requests(url);",
    };

    let applied = storage
        .run_custom_migrations(&[custom_migration])
        .expect("Erro ao rodar migração customizada");
    assert_eq!(applied, 1);

    let versions = storage
        .applied_migrations()
        .expect("Erro ao listar versões");
    assert_eq!(versions, vec![1, 2, 3, 4]);
}

#[tokio::test]
async fn test_request_repository_crud() {
    use savor_domain::request::DownloadRequest;
    use savor_storage::RequestRepository;

    let storage = SqliteStorage::open_in_memory().expect("Erro ao abrir banco em memória");
    storage
        .run_migrations()
        .expect("Erro ao executar migrações");

    let req = DownloadRequest::builder()
        .url_str("https://example.com/watch?v=123")
        .unwrap()
        .output_dir("/tmp/downloads")
        .auth_profile("my_cookies")
        .build()
        .expect("Deve criar DownloadRequest válido");

    storage
        .save_request(&req)
        .await
        .expect("Erro ao salvar request");

    let retrieved = storage
        .get_request(&req.id)
        .await
        .expect("Erro ao buscar request")
        .expect("Request deve existir");
    assert_eq!(retrieved, req);

    let deleted = storage
        .delete_request(&req.id)
        .await
        .expect("Erro ao deletar request");
    assert!(deleted);

    let after_del = storage
        .get_request(&req.id)
        .await
        .expect("Erro ao buscar após deleção");
    assert!(after_del.is_none());
}

#[tokio::test]
async fn test_plan_and_resource_repository_crud() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::plan::DownloadPlan;
    use savor_domain::request::DownloadRequest;
    use savor_domain::resource::{ResolvedResource, ResourceIdentity};
    use savor_domain::urls::CanonicalUrl;
    use savor_storage::{PlanRepository, RequestRepository, ResourceRepository};

    let storage = SqliteStorage::open_in_memory().expect("Erro ao abrir banco em memória");
    storage
        .run_migrations()
        .expect("Erro ao executar migrações");

    let req = DownloadRequest::builder()
        .url_str("https://example.com/video")
        .unwrap()
        .build()
        .unwrap();

    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("youtube").unwrap(),
        ExtractorId::parse("youtube").unwrap(),
        ContentId::parse("abc1234").unwrap(),
    );

    let format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity.clone())
        .add_selected_format(format.clone())
        .output_dir("/downloads")
        .build()
        .unwrap();

    storage.save_plan(&plan).await.expect("Erro ao salvar plan");

    let retrieved_plan = storage
        .get_plan(&plan.id)
        .await
        .expect("Erro ao buscar plan")
        .expect("Plan deve existir");
    assert_eq!(retrieved_plan, plan);

    let plans_by_req = storage
        .get_plans_by_request(&req.id)
        .await
        .expect("Erro ao buscar plans por request");
    assert_eq!(plans_by_req, vec![plan.clone()]);

    let url = CanonicalUrl::parse("https://example.com/video").unwrap();
    let mut resource = ResolvedResource::new(identity, url, MediaKind::Video, "Video de Teste");
    resource.formats.push(format);

    storage
        .save_resource(&plan.id, &resource)
        .await
        .expect("Erro ao salvar resource");

    let resources_by_plan = storage
        .get_resources_by_plan(&plan.id)
        .await
        .expect("Erro ao buscar resources por plan");
    assert_eq!(resources_by_plan, vec![resource.clone()]);

    let res_id = format!(
        "{}:{}:{}",
        resource.identity.platform_id, resource.identity.extractor_id, resource.identity.content_id
    );
    let del_res = storage
        .delete_resource(&res_id)
        .await
        .expect("Erro ao deletar resource");
    assert!(del_res);

    let res_after = storage.get_resources_by_plan(&plan.id).await.unwrap();
    assert!(res_after.is_empty());
}

#[tokio::test]
async fn test_transactional_save_and_cascade_delete() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::plan::DownloadPlan;
    use savor_domain::request::DownloadRequest;
    use savor_domain::resource::{ResolvedResource, ResourceIdentity};
    use savor_domain::urls::CanonicalUrl;
    use savor_storage::{PlanRepository, RequestRepository, ResourceRepository};

    let storage = SqliteStorage::open_in_memory().expect("Erro ao abrir banco em memória");
    storage
        .run_migrations()
        .expect("Erro ao executar migrações");

    let req = DownloadRequest::builder()
        .url_str("https://example.com/tx_test")
        .unwrap()
        .build()
        .unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("vimeo").unwrap(),
        ExtractorId::parse("vimeo").unwrap(),
        ContentId::parse("99999").unwrap(),
    );

    let format = MediaFormat::new("720p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity.clone())
        .add_selected_format(format.clone())
        .build()
        .unwrap();

    let url = CanonicalUrl::parse("https://example.com/tx_test").unwrap();
    let mut resource = ResolvedResource::new(identity, url, MediaKind::Video, "TX Video");
    resource.formats.push(format);

    storage
        .save_request_plan_and_resources_tx(&req, &plan, &[resource.clone()])
        .expect("Erro ao salvar transação de request, plan e recursos");

    assert!(storage.get_request(&req.id).await.unwrap().is_some());
    assert!(storage.get_plan(&plan.id).await.unwrap().is_some());
    assert_eq!(
        storage.get_resources_by_plan(&plan.id).await.unwrap().len(),
        1
    );

    let deleted = storage.delete_request(&req.id).await.unwrap();
    assert!(deleted);

    assert!(storage.get_request(&req.id).await.unwrap().is_none());
    assert!(storage.get_plan(&plan.id).await.unwrap().is_none());
    assert!(storage
        .get_resources_by_plan(&plan.id)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn test_job_repository_crud_lease_and_checkpoint() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::ids::WorkerId;
    use savor_domain::job::{JobCheckpoint, JobState};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::plan::DownloadPlan;
    use savor_domain::request::DownloadRequest;
    use savor_domain::resource::ResourceIdentity;
    use savor_storage::{JobRepository, RequestRepository};
    use std::time::Duration;

    let storage = SqliteStorage::open_in_memory().expect("Erro ao abrir banco em memória");
    storage
        .run_migrations()
        .expect("Erro ao executar migrações");

    let req = DownloadRequest::builder()
        .url_str("https://example.com/video")
        .unwrap()
        .build()
        .unwrap();

    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("youtube").unwrap(),
        ExtractorId::parse("youtube").unwrap(),
        ContentId::parse("video123").unwrap(),
    );
    let format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(format)
        .build()
        .unwrap();

    storage
        .create_plan(&plan)
        .await
        .expect("Erro ao criar plano e job inicial");

    let jobs = storage.get_jobs_by_plan(&plan.id).await.unwrap();
    assert_eq!(jobs.len(), 1);
    let job = &jobs[0];
    assert_eq!(job.state, JobState::Queued);

    let retrieved = storage
        .get_job(&job.id)
        .await
        .unwrap()
        .expect("Job deve existir");
    assert_eq!(retrieved.id, job.id);

    let worker = WorkerId::new();
    let leased = storage
        .lease_next(worker, Duration::from_secs(60))
        .await
        .unwrap()
        .expect("Deve reservar job pendente");
    assert_eq!(leased.id, job.id);
    assert_eq!(leased.state, JobState::Downloading);

    let checkpoint = JobCheckpoint::new(job.id, 1024);
    storage
        .checkpoint(checkpoint)
        .await
        .expect("Erro ao gravar checkpoint");
}

#[tokio::test]
async fn test_job_repository_cas_transitions() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::job::{Job, JobState, JobTransition};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::plan::DownloadPlan;
    use savor_domain::request::DownloadRequest;
    use savor_domain::resource::ResourceIdentity;
    use savor_storage::{JobRepository, PlanRepository, RequestRepository};

    let storage = SqliteStorage::open_in_memory().expect("Erro ao abrir banco em memória");
    storage
        .run_migrations()
        .expect("Erro ao executar migrações");

    let req = DownloadRequest::builder()
        .url_str("https://example.com/test")
        .unwrap()
        .build()
        .unwrap();
    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("youtube").unwrap(),
        ExtractorId::parse("youtube").unwrap(),
        ContentId::parse("c123").unwrap(),
    );
    let format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(format)
        .build()
        .unwrap();
    storage.save_plan(&plan).await.unwrap();

    let job = Job::new(plan.id);
    storage.save_job(&job).await.expect("Erro ao salvar job");

    // Transição válida: Queued -> Resolving
    let t1 = JobTransition::new(job.id, JobState::Queued, JobState::Resolving);
    storage
        .transition(t1)
        .await
        .expect("Transição Queued -> Resolving deve passar");

    let updated = storage.get_job(&job.id).await.unwrap().unwrap();
    assert_eq!(updated.state, JobState::Resolving);

    // CAS Mismatch: tentar transitar de Queued quando o banco está em Resolving
    let t_mismatch = JobTransition::new(job.id, JobState::Queued, JobState::Planned);
    let err_mismatch = storage.transition(t_mismatch).await.unwrap_err();
    assert!(
        err_mismatch.to_string().contains("CAS_STATE_MISMATCH"),
        "Erro retornado: {err_mismatch}"
    );

    // Transição inválida segundo regras do domínio: Resolving -> Downloading (deve ir para Planned)
    let t_invalid_domain = JobTransition::new(job.id, JobState::Resolving, JobState::Downloading);
    let err_domain = storage.transition(t_invalid_domain).await.unwrap_err();
    assert!(
        err_domain
            .to_string()
            .contains("INVALID_JOB_STATE_TRANSITION"),
        "Erro retornado: {err_domain}"
    );
}

#[tokio::test]
async fn test_job_repository_concurrent_cas_transitions() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::job::{Job, JobState, JobTransition};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::plan::DownloadPlan;
    use savor_domain::request::DownloadRequest;
    use savor_domain::resource::ResourceIdentity;
    use savor_storage::{JobRepository, PlanRepository, RequestRepository};
    use std::sync::Arc;

    let storage =
        Arc::new(SqliteStorage::open_in_memory().expect("Erro ao abrir banco em memória"));
    storage
        .run_migrations()
        .expect("Erro ao executar migrações");

    let req = DownloadRequest::builder()
        .url_str("https://example.com/conc")
        .unwrap()
        .build()
        .unwrap();
    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("youtube").unwrap(),
        ExtractorId::parse("youtube").unwrap(),
        ContentId::parse("c999").unwrap(),
    );
    let format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(format)
        .build()
        .unwrap();
    storage.save_plan(&plan).await.unwrap();

    let job = Job::new(plan.id);
    storage.save_job(&job).await.expect("Erro ao salvar job");

    let mut tasks = Vec::new();
    for _ in 0..10 {
        let storage_clone = Arc::clone(&storage);
        let job_id = job.id;
        tasks.push(tokio::spawn(async move {
            let t = JobTransition::new(job_id, JobState::Queued, JobState::Downloading);
            storage_clone.transition(t).await
        }));
    }

    let mut success_count = 0;
    let mut mismatch_count = 0;

    for task in tasks {
        let res = task.await.unwrap();
        match res {
            Ok(()) => success_count += 1,
            Err(e) if e.to_string().contains("CAS_STATE_MISMATCH") => mismatch_count += 1,
            Err(e) => panic!("Erro inesperado: {e}"),
        }
    }

    assert_eq!(
        success_count, 1,
        "Exatamente UMA transição CAS deve ter sucesso"
    );
    assert_eq!(
        mismatch_count, 9,
        "As outras 9 transições concorrentes devem ser rejeitadas por CAS mismatch"
    );

    let final_job = storage.get_job(&job.id).await.unwrap().unwrap();
    assert_eq!(final_job.state, JobState::Downloading);
}

#[tokio::test]
async fn test_job_leases_renewal_and_expired_recovery() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::ids::WorkerId;
    use savor_domain::job::{Job, JobState};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::plan::DownloadPlan;
    use savor_domain::request::DownloadRequest;
    use savor_domain::resource::ResourceIdentity;
    use savor_storage::{JobRepository, PlanRepository, RequestRepository};
    use std::time::Duration;

    let storage = SqliteStorage::open_in_memory().expect("Erro ao abrir banco em memória");
    storage
        .run_migrations()
        .expect("Erro ao executar migrações");

    let req = DownloadRequest::builder()
        .url_str("https://example.com/lease")
        .unwrap()
        .build()
        .unwrap();
    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("youtube").unwrap(),
        ExtractorId::parse("youtube").unwrap(),
        ContentId::parse("lease123").unwrap(),
    );
    let format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(format)
        .build()
        .unwrap();
    storage.save_plan(&plan).await.unwrap();

    let job = Job::new(plan.id);
    storage.save_job(&job).await.expect("Erro ao salvar job");

    let worker1 = WorkerId::new();
    let worker2 = WorkerId::new();

    // 1. Worker 1 obtém lease
    let leased1 = storage
        .lease_next(worker1, Duration::from_secs(60))
        .await
        .unwrap()
        .expect("Worker 1 deve obter o lease");
    assert_eq!(leased1.id, job.id);
    assert_eq!(leased1.state, JobState::Downloading);

    // 2. Worker 2 tenta obter lease para o mesmo job enquanto ativo -> Deve ser None
    let leased2 = storage
        .lease_next(worker2, Duration::from_secs(60))
        .await
        .unwrap();
    assert!(
        leased2.is_none(),
        "Dois workers NÃO podem processar o mesmo job simultaneamente"
    );

    // 3. Renovação de lease pelo Worker 1
    let renewed = storage
        .renew_lease(&job.id, worker1, Duration::from_secs(120))
        .await
        .unwrap();
    assert!(renewed, "Worker 1 deve conseguir renovar o lease");

    // Tentar renovar com worker errado
    let renewed_fake = storage
        .renew_lease(&job.id, worker2, Duration::from_secs(120))
        .await
        .unwrap();
    assert!(
        !renewed_fake,
        "Worker 2 NÃO deve conseguir renovar lease do Worker 1"
    );

    // 4. Liberação voluntária (release) pelo Worker 1
    let released = storage.release_lease(&job.id, worker1).await.unwrap();
    assert!(released, "Worker 1 deve liberar o lease com sucesso");

    let after_release = storage.get_job(&job.id).await.unwrap().unwrap();
    assert_eq!(after_release.state, JobState::Queued);

    // 6. Worker 2 pega o job após release
    let leased2_new = storage
        .lease_next(worker2, Duration::from_secs(1))
        .await
        .unwrap()
        .expect("Worker 2 deve pegar o job após release");
    assert_eq!(leased2_new.id, job.id);

    // 7. Simular expiração de lease sem release voluntário
    tokio::time::sleep(Duration::from_millis(2100)).await;

    let recovered_count = storage.recover_expired_leases().await.unwrap();
    assert_eq!(
        recovered_count, 1,
        "Lease expirado do Worker 2 deve ser recuperado"
    );

    let job_after_recovery = storage.get_job(&job.id).await.unwrap().unwrap();
    assert_eq!(job_after_recovery.state, JobState::Queued);

    // 8. Worker 1 retoma o job após recuperação
    let leased_after_rec = storage
        .lease_next(worker1, Duration::from_secs(60))
        .await
        .unwrap()
        .expect("Worker 1 deve conseguir o lease após recuperação");
    assert_eq!(leased_after_rec.id, job.id);
}

#[tokio::test]
async fn test_transfer_checkpoint_persistence_and_restart() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::job::{Job, JobCheckpoint};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::plan::DownloadPlan;
    use savor_domain::request::DownloadRequest;
    use savor_domain::resource::ResourceIdentity;
    use savor_storage::{JobRepository, PlanRepository, RequestRepository};

    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("test_checkpoints.db");
    let job_id;

    // 1. Abrir banco e gravar dados iniciais
    {
        let storage = SqliteStorage::open(&db_path).expect("Erro ao abrir banco");
        storage
            .run_migrations()
            .expect("Erro ao executar migrações");

        let req = DownloadRequest::builder()
            .url_str("https://example.com/checkpoint")
            .unwrap()
            .build()
            .unwrap();
        storage.save_request(&req).await.unwrap();

        let identity = ResourceIdentity::new(
            PlatformId::parse("youtube").unwrap(),
            ExtractorId::parse("youtube").unwrap(),
            ContentId::parse("cp123").unwrap(),
        );
        let format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
        let plan = DownloadPlan::builder(req.id, identity)
            .add_selected_format(format)
            .build()
            .unwrap();
        storage.save_plan(&plan).await.unwrap();

        let job = Job::new(plan.id);
        job_id = job.id;
        storage.save_job(&job).await.expect("Erro ao salvar job");

        // Gravando checkpoint inicial
        let cp = JobCheckpoint::new(job.id, 1024)
            .with_total_bytes(4096)
            .with_etag("\"etag-v1\"")
            .with_last_modified("Wed, 21 Oct 2025 07:28:00 GMT");

        storage
            .checkpoint(cp)
            .await
            .expect("Erro ao gravar checkpoint");

        let saved = storage
            .get_checkpoint(&job.id)
            .await
            .unwrap()
            .expect("Checkpoint deve ser encontrado");
        assert_eq!(saved.bytes_downloaded, 1024);
        assert_eq!(saved.total_bytes, Some(4096));
        assert_eq!(saved.etag.as_deref(), Some("\"etag-v1\""));
        assert_eq!(
            saved.last_modified.as_deref(),
            Some("Wed, 21 Oct 2025 07:28:00 GMT")
        );

        // Atualização idempotente do mesmo job_id
        let cp2 = JobCheckpoint::new(job.id, 2048)
            .with_total_bytes(4096)
            .with_etag("\"etag-v2\"");

        storage
            .checkpoint(cp2)
            .await
            .expect("Erro ao atualizar checkpoint");
    }

    // 2. Reabrir banco de dados e verificar se o estado atualizado persiste
    {
        let storage = SqliteStorage::open(&db_path).expect("Erro ao reabrir banco");
        storage
            .run_migrations()
            .expect("Erro ao re-executar migrações");

        let reqs = storage
            .get_checkpoint(&savor_domain::ids::JobId::new())
            .await
            .unwrap();
        assert!(reqs.is_none(), "Job inexistente retorna None");

        let restored = storage
            .get_checkpoint(&job_id)
            .await
            .unwrap()
            .expect("Checkpoint retoma após reabrir banco");
        assert_eq!(restored.bytes_downloaded, 2048);
        assert_eq!(restored.total_bytes, Some(4096));
        assert_eq!(restored.etag.as_deref(), Some("\"etag-v2\""));
    }
}

#[tokio::test]
async fn test_fragment_checkpoint_persistence_and_restart() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::job::{FragmentCheckpoint, FragmentStatus, Job};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::plan::DownloadPlan;
    use savor_domain::request::DownloadRequest;
    use savor_domain::resource::ResourceIdentity;
    use savor_storage::{JobRepository, PlanRepository, RequestRepository};
    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("test_fragments.db");

    let job_id;

    // 1. Criar banco e fragmentos
    {
        let storage = SqliteStorage::open(&db_path).expect("Erro ao abrir banco");
        storage
            .run_migrations()
            .expect("Erro ao executar migrações");

        let req = DownloadRequest::builder()
            .url_str("https://example.com/hls")
            .unwrap()
            .build()
            .unwrap();
        storage.save_request(&req).await.unwrap();

        let identity = ResourceIdentity::new(
            PlatformId::parse("youtube").unwrap(),
            ExtractorId::parse("youtube").unwrap(),
            ContentId::parse("hls123").unwrap(),
        );
        let format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Hls);
        let plan = DownloadPlan::builder(req.id, identity)
            .add_selected_format(format)
            .build()
            .unwrap();
        storage.save_plan(&plan).await.unwrap();

        let job = Job::new(plan.id);
        job_id = job.id;
        storage.save_job(&job).await.expect("Erro ao salvar job");

        let frag0 = FragmentCheckpoint::new(
            format!("{job_id}:seq-0"),
            job_id,
            0,
            FragmentStatus::Completed,
        )
        .with_downloaded_bytes(512)
        .with_checksum("blake3:hash0");
        let frag1 = FragmentCheckpoint::new(
            format!("{job_id}:seq-1"),
            job_id,
            1,
            FragmentStatus::Downloading,
        )
        .with_downloaded_bytes(256);
        let frag2 = FragmentCheckpoint::new(
            format!("{job_id}:seq-2"),
            job_id,
            2,
            FragmentStatus::Pending,
        );

        storage.save_fragment_checkpoint(&frag0).await.unwrap();
        storage.save_fragment_checkpoint(&frag1).await.unwrap();
        storage.save_fragment_checkpoint(&frag2).await.unwrap();

        let frags = storage.get_fragment_checkpoints(&job_id).await.unwrap();
        assert_eq!(frags.len(), 3);
        assert_eq!(frags[0].sequence, 0);
        assert_eq!(frags[0].status, FragmentStatus::Completed);
        assert_eq!(frags[0].checksum.as_deref(), Some("blake3:hash0"));
        assert_eq!(frags[1].sequence, 1);
        assert_eq!(frags[1].status, FragmentStatus::Downloading);
        assert_eq!(frags[2].sequence, 2);
        assert_eq!(frags[2].status, FragmentStatus::Pending);

        // Atualização de fragmento
        let frag1_updated = FragmentCheckpoint::new(
            format!("{job_id}:seq-1"),
            job_id,
            1,
            FragmentStatus::Completed,
        )
        .with_downloaded_bytes(512)
        .with_checksum("blake3:hash1");
        storage
            .save_fragment_checkpoint(&frag1_updated)
            .await
            .unwrap();
    }

    // 2. Reabrir banco de dados e verificar retomada de fragmentos
    {
        let storage = SqliteStorage::open(&db_path).expect("Erro ao reabrir banco");
        storage
            .run_migrations()
            .expect("Erro ao re-executar migrações");

        let frags = storage.get_fragment_checkpoints(&job_id).await.unwrap();
        assert_eq!(frags.len(), 3);
        assert_eq!(frags[1].sequence, 1);
        assert_eq!(frags[1].status, FragmentStatus::Completed);
        assert_eq!(frags[1].downloaded_bytes, 512);
        assert_eq!(frags[1].checksum.as_deref(), Some("blake3:hash1"));
    }
}

#[tokio::test]
async fn test_job_pause_and_resume_transitions() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::job::{JobCheckpoint, JobState, JobTransition};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::plan::DownloadPlan;
    use savor_domain::request::DownloadRequest;
    use savor_domain::resource::ResourceIdentity;

    let temp_dir = tempfile::tempdir().expect("Erro ao criar tempdir");
    let db_path = temp_dir.path().join("pause_resume_test.db");

    let storage = SqliteStorage::open(&db_path).expect("Erro ao abrir banco");
    storage.run_migrations().expect("Erro ao rodar migrações");

    let req = DownloadRequest::builder()
        .url_str("https://example.com/video")
        .unwrap()
        .build()
        .unwrap();

    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("youtube").unwrap(),
        ExtractorId::parse("youtube").unwrap(),
        ContentId::parse("video123").unwrap(),
    );
    let format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(format)
        .build()
        .unwrap();

    storage
        .create_plan(&plan)
        .await
        .expect("Erro ao criar plano");

    let jobs = storage.get_jobs_by_plan(&plan.id).await.unwrap();
    let job_id = jobs[0].id;

    // Transiciona para Downloading
    storage
        .transition(JobTransition::new(
            job_id,
            JobState::Queued,
            JobState::Downloading,
        ))
        .await
        .unwrap();

    // Grava um checkpoint de progresso antes da pausa
    let cp = JobCheckpoint::new(job_id, 2048)
        .with_total_bytes(4096)
        .with_etag("pause-etag-v1");
    storage.checkpoint(cp).await.unwrap();

    // Executa pausa cooperativa
    let paused = storage.pause_job(&job_id).await.unwrap();
    assert!(paused);

    let job_after_pause = storage.get_job(&job_id).await.unwrap().unwrap();
    assert_eq!(job_after_pause.state, JobState::Paused);

    // Garante que o checkpoint foi totalmente preservado no banco durante a pausa
    let saved_cp = storage.get_checkpoint(&job_id).await.unwrap().unwrap();
    assert_eq!(saved_cp.bytes_downloaded, 2048);
    assert_eq!(saved_cp.total_bytes, Some(4096));
    assert_eq!(saved_cp.etag.as_deref(), Some("pause-etag-v1"));

    // Tentar pausar job já pausado retorna false
    let double_pause = storage.pause_job(&job_id).await.unwrap();
    assert!(!double_pause);

    // Retoma o job pausado
    let resumed = storage.resume_job(&job_id).await.unwrap();
    assert!(resumed);

    let job_after_resume = storage.get_job(&job_id).await.unwrap().unwrap();
    assert_eq!(job_after_resume.state, JobState::Waiting);

    // Tentar retomar job não pausado retorna false
    let double_resume = storage.resume_job(&job_id).await.unwrap();
    assert!(!double_resume);
}

#[tokio::test]
async fn test_outbox_events_atomic_transaction_and_rollback() {
    use savor_domain::events::{DomainEventPayload, SavorEvent};
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::job::{Job, JobState, JobTransition};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::plan::DownloadPlan;
    use savor_domain::request::DownloadRequest;
    use savor_domain::resource::ResourceIdentity;
    use savor_storage::{JobRepository, OutboxRepository, PlanRepository, RequestRepository};

    let temp_dir = tempfile::tempdir().unwrap();
    let db_path = temp_dir.path().join("test_outbox.db");
    let storage = SqliteStorage::open(&db_path).expect("Erro ao abrir banco");
    storage
        .run_migrations()
        .expect("Erro ao executar migrações");

    let req = DownloadRequest::builder()
        .url_str("https://example.com/video")
        .unwrap()
        .build()
        .unwrap();
    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("youtube").unwrap(),
        ExtractorId::parse("youtube").unwrap(),
        ContentId::parse("outbox123").unwrap(),
    );
    let format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(format)
        .build()
        .unwrap();
    storage.save_plan(&plan).await.unwrap();

    let job = Job::new(plan.id);
    let job_id = job.id;
    storage.save_job(&job).await.expect("Erro ao salvar job");

    // 1. Transição bem-sucedida gravando evento de outbox na mesma transação atômica
    let event1 = SavorEvent::for_job(
        job_id,
        1,
        "2026-07-22T12:00:00Z",
        DomainEventPayload::JobStateChanged {
            job_id,
            previous_state: JobState::Queued,
            new_state: JobState::Downloading,
        },
    );

    let transition1 = JobTransition::new(job_id, JobState::Queued, JobState::Downloading);
    storage
        .transition_with_event(transition1, Some(&event1))
        .await
        .expect("Transição com evento deve ter sucesso");

    // Verificar que o Job mudou de estado
    let updated_job = storage.get_job(&job_id).await.unwrap().unwrap();
    assert_eq!(updated_job.state, JobState::Downloading);

    // Verificar que o evento foi persistido no outbox
    let events = storage.get_outbox_events(&job_id).await.unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_id, event1.event_id);
    assert_eq!(events[0].sequence_number, 1);
    assert_eq!(
        events[0].payload,
        DomainEventPayload::JobStateChanged {
            job_id,
            previous_state: JobState::Queued,
            new_state: JobState::Downloading,
        }
    );

    // 2. Transição com CAS Mismatch (deve falhar e fazer rollback do evento)
    let event_rollback = SavorEvent::for_job(
        job_id,
        2,
        "2026-07-22T12:01:00Z",
        DomainEventPayload::JobStateChanged {
            job_id,
            previous_state: JobState::Queued, // Incorreto! O estado atual é Downloading
            new_state: JobState::Completed,
        },
    );

    let transition_invalid = JobTransition::new(job_id, JobState::Queued, JobState::Completed);
    let result = storage
        .transition_with_event(transition_invalid, Some(&event_rollback))
        .await;

    assert!(result.is_err());

    // Garantir que o estado do Job permanece Downloading e que NENHUM evento novo foi gravado
    let job_after_fail = storage.get_job(&job_id).await.unwrap().unwrap();
    assert_eq!(job_after_fail.state, JobState::Downloading);

    let events_after_fail = storage.get_outbox_events(&job_id).await.unwrap();
    assert_eq!(events_after_fail.len(), 1);
    assert_eq!(events_after_fail[0].event_id, event1.event_id);
}

#[tokio::test]
async fn test_storage_maintenance_backup_integrity_and_vacuum() {
    use savor_domain::ids::RequestId;
    use savor_domain::request::DownloadRequest;
    use savor_domain::urls::CanonicalUrl;
    use savor_storage::{RequestRepository, StorageMaintenance};

    let dir = tempdir().expect("Erro ao criar tempdir");
    let primary_db_path = dir.path().join("primary.db");
    let backup_db_path = dir.path().join("backup.db");

    let storage = SqliteStorage::open(&primary_db_path).expect("Erro ao abrir banco primário");
    storage.run_migrations().expect("Erro nas migrações");

    // 1. Validar integrity_check e vacuum em banco recém-criado
    let is_ok = storage
        .integrity_check()
        .expect("Erro ao rodar integrity_check");
    assert!(is_ok);

    let is_ok_trait = StorageMaintenance::integrity_check(&storage)
        .await
        .expect("Erro ao rodar integrity_check via trait");
    assert!(is_ok_trait);

    storage.vacuum().expect("Erro no vacuum");
    StorageMaintenance::vacuum(&storage)
        .await
        .expect("Erro no vacuum via trait");

    // 2. Inserir dados de teste no banco primário
    let req_id = RequestId::new();
    let request = DownloadRequest::builder()
        .id(req_id.clone())
        .url(CanonicalUrl::parse("https://example.com/video").unwrap())
        .build()
        .unwrap();
    storage.save_request(&request).await.unwrap();

    // 3. Executar backup
    storage
        .backup(&backup_db_path)
        .expect("Erro ao executar backup");
    assert!(backup_db_path.exists());

    // 4. Reabrir banco de backup e validar integridade e presença dos dados
    {
        let backup_storage =
            SqliteStorage::open(&backup_db_path).expect("Erro ao abrir banco de backup");
        let backup_integrity = backup_storage
            .integrity_check()
            .expect("Integridade do backup falhou");
        assert!(backup_integrity);

        let recovered_request = backup_storage.get_request(&req_id).await.unwrap();
        assert!(recovered_request.is_some());
        assert_eq!(recovered_request.unwrap().id, req_id);
    }

    // 5. Executar sobrescrita de backup via trait async
    StorageMaintenance::backup(&storage, &backup_db_path)
        .await
        .expect("Erro ao sobrescrever backup via trait");
    assert!(backup_db_path.exists());
}

#[test]
fn test_integrity_check_detects_corrupted_file() {
    let dir = tempdir().expect("Erro ao criar tempdir");
    let corrupt_db_path = dir.path().join("corrupt.db");

    std::fs::write(
        &corrupt_db_path,
        b"THIS_IS_NOT_A_VALID_SQLITE_DATABASE_HEADER_1234567890",
    )
    .unwrap();

    let storage_res = SqliteStorage::open(&corrupt_db_path);
    if let Ok(storage) = storage_res {
        let is_ok = storage.integrity_check();
        assert!(is_ok.is_err() || !is_ok.unwrap());
    }
}

#[tokio::test]
async fn test_job_lease_with_aging_policy() {
    use savor_domain::ids::{PlanId, WorkerId};
    use savor_domain::job::{AgingPolicy, Job};
    use savor_storage::JobRepository;
    use std::time::Duration;

    let dir = tempfile::tempdir().expect("Erro ao criar tempdir");
    let db_path = dir.path().join("aging_test.db");

    let storage = SqliteStorage::open(&db_path).expect("Erro ao abrir banco");
    storage.run_migrations().expect("Erro ao rodar migrações");

    let plan_id = PlanId::new();
    let worker_id = WorkerId::new();
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();

    // Job A: prioridade base 1, criado há 600 segundos (10 min)
    let mut job_a = Job::new(plan_id);
    job_a.priority = 1;

    // Job B: prioridade base 5, criado recentemente
    let mut job_b = Job::new(plan_id);
    job_b.priority = 5;

    let old_created_at = format!("{}", now_secs - 600);
    let recent_created_at = format!("{}", now_secs - 5);

    {
        let conn = storage.raw_connection_lock().unwrap();

        // Inserir Request e Plan pai para satisfazer foreign keys
        conn.execute(
            "INSERT INTO requests (id, url, options_json, created_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params!["req-aging-1", "https://example.com", "{}", old_created_at],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO plans (id, request_id, kind, created_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![plan_id.to_string(), "req-aging-1", "{}", old_created_at],
        )
        .unwrap();

        // Inserir Job A no DB com created_at antigo
        conn.execute(
            "INSERT INTO jobs (id, plan_id, kind, state, priority, attempt, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                job_a.id.to_string(),
                job_a.plan_id.to_string(),
                "job",
                "queued",
                job_a.priority,
                job_a.retry_count,
                old_created_at,
                old_created_at
            ],
        ).unwrap();

        // Inserir Job B no DB com created_at recente
        conn.execute(
            "INSERT INTO jobs (id, plan_id, kind, state, priority, attempt, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                job_b.id.to_string(),
                job_b.plan_id.to_string(),
                "job",
                "queued",
                job_b.priority,
                job_b.retry_count,
                recent_created_at,
                recent_created_at
            ],
        ).unwrap();
    }

    // Com aging desabilitado: Job B (prioridade 5) deve ser selecionado antes de Job A (prioridade 1)
    let leased_disabled = storage
        .lease_next_with_aging(worker_id, Duration::from_secs(30), AgingPolicy::disabled())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(leased_disabled.id, job_b.id);

    // Reseta o estado do Job B para 'queued'
    {
        let conn = storage.raw_connection_lock().unwrap();
        conn.execute(
            "UPDATE jobs SET state = 'queued', lease_owner = NULL, lease_expires_at = NULL WHERE id = ?1",
            [job_b.id.to_string()],
        ).unwrap();
    }

    // Com aging ativado (+1 prioridade por 60s na fila, teto max 10):
    // Job A (criado há 600s) ganha +10 boost -> prioridade efetiva = 1 + 10 = 11.
    // Job B (criado há 5s) ganha 0 boost -> prioridade efetiva = 5 + 0 = 5.
    // Job A deve ser selecionado primeiro!
    let aging = AgingPolicy::new(60, 10);
    let leased_aging = storage
        .lease_next_with_aging(worker_id, Duration::from_secs(30), aging)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(leased_aging.id, job_a.id);
}

#[tokio::test]
async fn test_job_dag_dependencies_and_cycles() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::resource::ResourceIdentity;

    let storage = SqliteStorage::open_in_memory().unwrap();
    storage.run_migrations().unwrap();

    let req = DownloadRequest::builder()
        .url_str("https://example.com/dag")
        .unwrap()
        .build()
        .unwrap();
    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("generic").unwrap(),
        ExtractorId::parse("generic").unwrap(),
        ContentId::parse("dag123").unwrap(),
    );
    let fmt = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(fmt)
        .build()
        .unwrap();
    storage.save_plan(&plan).await.unwrap();

    let job_a = Job::new(plan.id);
    let job_b = Job::new(plan.id);
    let job_c = Job::new(plan.id);

    storage.save_job(&job_a).await.unwrap();
    storage.save_job(&job_b).await.unwrap();
    storage.save_job(&job_c).await.unwrap();

    // 1. Adiciona dependência válida: B depende de A (B -> A)
    storage
        .add_job_dependency(&job_b.id, &job_a.id)
        .await
        .expect("Dependência válida B -> A deve ser adicionada");

    // 2. Adiciona dependência válida: C depende de B (C -> B)
    storage
        .add_job_dependency(&job_c.id, &job_b.id)
        .await
        .expect("Dependência válida C -> B deve ser adicionada");

    // 3. Consulta de dependências e dependentes
    let deps_of_b = storage.get_job_dependencies(&job_b.id).await.unwrap();
    assert_eq!(deps_of_b, vec![job_a.id]);

    let dependents_of_a = storage.get_dependents_for_job(&job_a.id).await.unwrap();
    assert_eq!(dependents_of_a, vec![job_b.id]);

    // 4. Validação do DAG acíclico
    storage
        .validate_dag()
        .await
        .expect("DAG válido deve passar na validação");

    // 5. Tentativa de auto-dependência (A -> A) deve falhar
    let self_dep_err = storage
        .add_job_dependency(&job_a.id, &job_a.id)
        .await
        .unwrap_err();
    assert!(
        matches!(self_dep_err, StorageError::ValidationError(_)),
        "Auto-dependência deve retornar erro de validação"
    );

    // 6. Tentativa de ciclo indireto: A depende de C (A -> C -> B -> A) deve ser rejeitada
    let cycle_err = storage
        .add_job_dependency(&job_a.id, &job_c.id)
        .await
        .unwrap_err();
    assert!(
        matches!(cycle_err, StorageError::ValidationError(_)),
        "Ciclo A -> C -> B -> A deve ser rejeitado"
    );
}

#[tokio::test]
async fn test_job_dag_lease_waiting_dependencies() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::resource::ResourceIdentity;

    let storage = SqliteStorage::open_in_memory().unwrap();
    storage.run_migrations().unwrap();

    let req = DownloadRequest::builder()
        .url_str("https://example.com/merge")
        .unwrap()
        .build()
        .unwrap();
    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("generic").unwrap(),
        ExtractorId::parse("generic").unwrap(),
        ContentId::parse("merge123").unwrap(),
    );
    let fmt = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(fmt)
        .build()
        .unwrap();
    storage.save_plan(&plan).await.unwrap();

    let job_audio = Job::with_details(JobId::new(), plan.id, 10);
    let job_video = Job::with_details(JobId::new(), plan.id, 10);
    let job_merge = Job::with_details(JobId::new(), plan.id, 20); // prioridade maior

    storage.save_job(&job_audio).await.unwrap();
    storage.save_job(&job_video).await.unwrap();
    storage.save_job(&job_merge).await.unwrap();

    // Job Merge depende de Áudio e Vídeo
    storage
        .add_job_dependency(&job_merge.id, &job_audio.id)
        .await
        .unwrap();
    storage
        .add_job_dependency(&job_merge.id, &job_video.id)
        .await
        .unwrap();

    let worker = WorkerId::new();

    // 1. Mesmo com prioridade 20, Job Merge NÃO pode ser leased enquanto Áudio e Vídeo não estiverem Completed
    let first_leased = storage
        .lease_next(worker, Duration::from_secs(30))
        .await
        .unwrap()
        .expect("Um dos jobs independentes deve ser leased");
    assert!(
        first_leased.id == job_audio.id || first_leased.id == job_video.id,
        "Apenas Áudio ou Vídeo podem ser leased neste momento"
    );

    let second_leased = storage
        .lease_next(worker, Duration::from_secs(30))
        .await
        .unwrap()
        .expect("O outro job independente deve ser leased");
    assert!(
        second_leased.id == job_audio.id || second_leased.id == job_video.id,
        "Apenas o segundo job independente pode ser leased"
    );

    // Tentativa de lease agora deve retornar None (Merge ainda aguarda conclusão de Áudio e Vídeo)
    let third_leased = storage
        .lease_next(worker, Duration::from_secs(30))
        .await
        .unwrap();
    assert!(
        third_leased.is_none(),
        "Merge não pode ser leased enquanto dependências estiverem incompletas"
    );

    // 2. Conclui apenas o job de Áudio (Downloading -> Verifying -> Committing -> Completed)
    storage
        .transition(JobTransition::new(
            job_audio.id,
            JobState::Downloading,
            JobState::Verifying,
        ))
        .await
        .unwrap();
    storage
        .transition(JobTransition::new(
            job_audio.id,
            JobState::Verifying,
            JobState::Committing,
        ))
        .await
        .unwrap();
    storage
        .transition(JobTransition::new(
            job_audio.id,
            JobState::Committing,
            JobState::Completed,
        ))
        .await
        .unwrap();

    // Merge ainda deve aguardar Vídeo
    let fourth_leased = storage
        .lease_next(worker, Duration::from_secs(30))
        .await
        .unwrap();
    assert!(
        fourth_leased.is_none(),
        "Merge não pode ser leased enquanto Vídeo estiver incompleto"
    );

    // 3. Conclui o job de Vídeo
    storage
        .transition(JobTransition::new(
            job_video.id,
            JobState::Downloading,
            JobState::Verifying,
        ))
        .await
        .unwrap();
    storage
        .transition(JobTransition::new(
            job_video.id,
            JobState::Verifying,
            JobState::Committing,
        ))
        .await
        .unwrap();
    storage
        .transition(JobTransition::new(
            job_video.id,
            JobState::Committing,
            JobState::Completed,
        ))
        .await
        .unwrap();

    // Agora que Áudio e Vídeo estão Completed, Merge DEVE ser leased!
    let merge_leased = storage
        .lease_next(worker, Duration::from_secs(30))
        .await
        .unwrap()
        .expect("Merge deve ser leased agora que todas as dependências foram concluídas");
    assert_eq!(merge_leased.id, job_merge.id);
}

#[tokio::test]
async fn test_job_retry_re_resolve_restart() {
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::job::{Job, JobState, JobTransition};
    use savor_domain::plan::DownloadPlan;
    use savor_domain::request::DownloadRequest;
    use savor_domain::resource::ResourceIdentity;
    use savor_storage::JobRepository;

    let storage = SqliteStorage::open_in_memory().unwrap();
    storage.run_migrations().unwrap();

    let req = DownloadRequest::builder()
        .url_str("https://example.com/retry")
        .unwrap()
        .build()
        .unwrap();
    storage.save_request(&req).await.unwrap();

    use savor_domain::formats::MediaFormat;
    use savor_domain::media::{MediaKind, Protocol};
    let identity = ResourceIdentity::new(
        PlatformId::parse("generic").unwrap(),
        ExtractorId::parse("generic").unwrap(),
        ContentId::parse("retry123").unwrap(),
    );
    let format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(format)
        .build()
        .unwrap();
    storage.save_plan(&plan).await.unwrap();

    let mut job = Job::with_details(JobId::new(), plan.id, 10);
    storage.save_job(&job).await.unwrap();

    job.transition_to(JobState::Failed).unwrap();
    storage
        .transition(JobTransition::new(
            job.id,
            JobState::Queued,
            JobState::Failed,
        ))
        .await
        .unwrap();

    let retried = storage.retry_job(&job.id).await.unwrap();
    assert!(retried, "Deve permitir retry a partir de Failed");
    let job_db = storage.get_job(&job.id).await.unwrap().unwrap();
    assert_eq!(job_db.state, JobState::Queued);
    assert_eq!(job_db.retry_count, 1);

    let re_resolved = storage.re_resolve_job(&job.id).await.unwrap();
    assert!(re_resolved, "Deve permitir re-resolve");
    let job_db2 = storage.get_job(&job.id).await.unwrap().unwrap();
    assert_eq!(job_db2.state, JobState::Queued);
    assert_eq!(job_db2.retry_count, 0);

    storage
        .transition(JobTransition::new(
            job.id,
            JobState::Queued,
            JobState::Cancelled,
        ))
        .await
        .unwrap();

    let restarted_false = storage.restart_job(&job.id, false).await.unwrap();
    assert!(!restarted_false, "Não deve restartar sem confirmação");

    let restarted = storage.restart_job(&job.id, true).await.unwrap();
    assert!(restarted, "Deve permitir restart com confirmação");
    let job_db3 = storage.get_job(&job.id).await.unwrap().unwrap();
    assert_eq!(job_db3.state, JobState::Queued);
    assert_eq!(job_db3.retry_count, 0);
}
