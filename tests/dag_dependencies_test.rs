#![deny(unsafe_code)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use savor_core::scheduler::{JobProcessor, JobScheduler, WorkerConfig};
use savor_domain::errors::SavorResult;
use savor_domain::ids::{JobId, PlanId};
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::job::{AgingPolicy, Job, JobState, JobTransition};
use savor_domain::plan::DownloadPlan;
use savor_domain::request::DownloadRequest;
use savor_domain::resource::ResourceIdentity;
use savor_storage::{JobRepository, PlanRepository, RequestRepository, SqliteStorage};

struct DagJobProcessor {
    storage: Arc<SqliteStorage>,
    completed_order: Arc<tokio::sync::Mutex<Vec<JobId>>>,
    processed_count: Arc<AtomicUsize>,
}

#[async_trait]
impl JobProcessor for DagJobProcessor {
    async fn process_job(&self, job: &Job) -> SavorResult<()> {
        tokio::time::sleep(Duration::from_millis(30)).await;

        self.storage
            .transition(JobTransition::new(
                job.id,
                JobState::Downloading,
                JobState::Verifying,
            ))
            .await
            .unwrap();
        self.storage
            .transition(JobTransition::new(
                job.id,
                JobState::Verifying,
                JobState::Committing,
            ))
            .await
            .unwrap();
        self.storage
            .transition(JobTransition::new(
                job.id,
                JobState::Committing,
                JobState::Completed,
            ))
            .await
            .unwrap();

        let mut order = self.completed_order.lock().await;
        order.push(job.id);
        self.processed_count.fetch_add(1, Ordering::SeqCst);

        Ok(())
    }
}

use savor_domain::formats::MediaFormat;
use savor_domain::media::{MediaKind, Protocol};

#[tokio::test]
async fn test_workspace_dag_dependencies_execution_order() {
    let storage = Arc::new(SqliteStorage::open_in_memory().unwrap());
    storage.run_migrations().unwrap();

    let req = DownloadRequest::builder()
        .url_str("https://example.com/dag-integration")
        .unwrap()
        .build()
        .unwrap();
    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("generic").unwrap(),
        ExtractorId::parse("generic").unwrap(),
        ContentId::parse("dagtest123").unwrap(),
    );
    let fmt = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(fmt)
        .build()
        .unwrap();
    storage.save_plan(&plan).await.unwrap();

    let job_audio = Job::with_details(JobId::new(), plan.id, 5);
    let job_video = Job::with_details(JobId::new(), plan.id, 5);
    let job_merge = Job::with_details(JobId::new(), plan.id, 10); // maior prioridade, mas depende de áudio e vídeo

    storage.save_job(&job_audio).await.unwrap();
    storage.save_job(&job_video).await.unwrap();
    storage.save_job(&job_merge).await.unwrap();

    // Merge depende de Áudio e Vídeo
    storage
        .add_job_dependency(&job_merge.id, &job_audio.id)
        .await
        .unwrap();
    storage
        .add_job_dependency(&job_merge.id, &job_video.id)
        .await
        .unwrap();

    // Valida o DAG
    storage.validate_dag().await.unwrap();

    let completed_order = Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let processed_count = Arc::new(AtomicUsize::new(0));

    let processor = Arc::new(DagJobProcessor {
        storage: Arc::clone(&storage),
        completed_order: Arc::clone(&completed_order),
        processed_count: Arc::clone(&processed_count),
    });

    let config = WorkerConfig {
        num_workers: 2,
        lease_ttl: Duration::from_secs(5),
        renew_interval: Duration::from_millis(50),
        poll_interval: Duration::from_millis(10),
        aging_policy: AgingPolicy::disabled(),
    };

    let mut scheduler = JobScheduler::new(Arc::clone(&storage), processor, config);
    scheduler.start();

    // Aguarda conclusão de todos os 3 jobs
    let mut attempts = 0;
    while processed_count.load(Ordering::SeqCst) < 3 && attempts < 100 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        attempts += 1;
    }

    assert_eq!(
        processed_count.load(Ordering::SeqCst),
        3,
        "Todos os 3 jobs do DAG deveriam ter sido processados"
    );

    let order = completed_order.lock().await;
    assert_eq!(order.len(), 3);

    // O último job a ser concluído DEVE ser o job de Merge
    assert_eq!(
        order[2], job_merge.id,
        "O job de Merge deve ser obrigatoriamente o último a executar, após a conclusão de Áudio e Vídeo"
    );

    scheduler.shutdown().await;
}
