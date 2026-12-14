#![deny(unsafe_code)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use savor_core::scheduler::{JobProcessor, JobScheduler, WorkerConfig};
use savor_domain::errors::SavorResult;
use savor_domain::ids::{JobId, PlanId};
use savor_domain::job::{AgingPolicy, Job};
use savor_storage::{JobRepository, SqliteStorage};

struct MockProcessor {
    processed_count: Arc<AtomicUsize>,
}

#[async_trait]
impl JobProcessor for MockProcessor {
    async fn process_job(&self, _job: &Job) -> SavorResult<()> {
        self.processed_count.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(20)).await;
        Ok(())
    }
}

#[tokio::test]
async fn test_job_scheduler_worker_pool_and_execution() {
    let storage = Arc::new(SqliteStorage::open_in_memory().unwrap());
    storage.run_migrations().unwrap();

    let plan_id = PlanId::new();
    let job1 = Job::new(plan_id);
    let job2 = Job::new(plan_id);
    let job3 = Job::new(plan_id);

    storage.save_job(&job1).await.unwrap();
    storage.save_job(&job2).await.unwrap();
    storage.save_job(&job3).await.unwrap();

    let processed_count = Arc::new(AtomicUsize::new(0));
    let processor = Arc::new(MockProcessor {
        processed_count: Arc::clone(&processed_count),
    });

    let config = WorkerConfig {
        num_workers: 2,
        lease_ttl: Duration::from_secs(5),
        renew_interval: Duration::from_millis(50),
        poll_interval: Duration::from_millis(10),
        aging_policy: AgingPolicy::default(),
    };

    let mut scheduler = JobScheduler::new(storage, processor, config);
    scheduler.start();

    // Aguarda os workers processarem os jobs enfileirados
    let mut attempts = 0;
    while processed_count.load(Ordering::SeqCst) < 3 && attempts < 50 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        attempts += 1;
    }

    assert_eq!(
        processed_count.load(Ordering::SeqCst),
        3,
        "Todos os 3 jobs deveriam ter sido processados pelos workers"
    );

    scheduler.shutdown().await;
}
