use crate::{builder::SavorBuilder, handle::JobHandle};
use savor_config::Config;
use savor_core::{DownloadProcessor, ExtractorDescriptor, JobScheduler};
use savor_domain::{
    errors::{SavorError, SavorResult},
    ids::JobId,
    job::Job,
    plan::DownloadPlan,
    request::DownloadRequest,
};
use savor_storage::{sqlite::SqliteStorage, JobRepository, RequestRepository};
use std::sync::Arc;

/// Persistent engine. Keep the client alive while its workers execute jobs.
pub struct Savor {
    pub config: Arc<Config>,
    pub storage: Arc<SqliteStorage>,
    pub(crate) scheduler: JobScheduler<SqliteStorage, DownloadProcessor>,
}

impl Savor {
    pub fn builder() -> SavorBuilder {
        SavorBuilder::new()
    }

    pub async fn resolve(&self, url: impl Into<String>) -> SavorResult<DownloadPlan> {
        let request = DownloadRequest::builder().url_str(&url.into())?.build()?;
        self.plan(request).await
    }

    pub async fn plan(&self, request: DownloadRequest) -> SavorResult<DownloadPlan> {
        savor_core::prepare_download(&request, &self.config).await
    }

    /// Persists a single-URL request and plan before returning its stable job ID.
    pub async fn submit(&self, request: DownloadRequest) -> SavorResult<JobHandle> {
        let plan = self.plan(request.clone()).await?;
        self.submit_with_plan(request, plan).await
    }

    /// Persists a pre-resolved request and download plan before returning its stable job ID.
    pub async fn submit_with_plan(
        &self,
        request: DownloadRequest,
        mut plan: DownloadPlan,
    ) -> SavorResult<JobHandle> {
        if plan.resource_identity.extractor_id.as_str() == "bilibili" {
            for format in &mut plan.selected_formats {
                format.url = None;
            }
        }
        self.storage
            .save_request(&request)
            .await
            .map_err(storage_error)?;
        self.storage
            .create_plan(&plan)
            .await
            .map_err(storage_error)?;
        let job = self
            .storage
            .get_jobs_by_plan(&plan.id)
            .await
            .map_err(storage_error)?
            .into_iter()
            .next()
            .ok_or_else(|| SavorError::storage("JOB_NOT_FOUND", "Job was not persisted"))?;
        Ok(JobHandle::new(job.id, self.storage.clone()))
    }

    pub async fn pause(&self, id: &JobId) -> SavorResult<bool> {
        self.storage.pause_job(id).await.map_err(storage_error)
    }
    pub async fn resume(&self, id: &JobId) -> SavorResult<bool> {
        self.storage.resume_job(id).await.map_err(storage_error)
    }
    pub async fn cancel(&self, id: &JobId) -> SavorResult<bool> {
        self.storage.cancel_job(id).await.map_err(storage_error)
    }
    pub async fn retry(&self, id: &JobId) -> SavorResult<bool> {
        self.storage.retry_job(id).await.map_err(storage_error)
    }
    pub async fn get_job(&self, id: &JobId) -> SavorResult<Option<Job>> {
        self.storage.get_job(id).await.map_err(storage_error)
    }
    pub async fn list_jobs(&self, limit: u32, offset: u32) -> SavorResult<Vec<Job>> {
        self.storage
            .list_jobs(limit, offset)
            .await
            .map_err(storage_error)
    }

    pub async fn list_extractors(&self) -> SavorResult<Vec<ExtractorDescriptor>> {
        Ok(savor_core::execution::online_descriptors())
    }

    pub async fn health(&self) -> SavorResult<()> {
        if self.storage.integrity_check().map_err(storage_error)? {
            Ok(())
        } else {
            Err(SavorError::storage(
                "INTEGRITY_CHECK",
                "Database integrity check failed",
            ))
        }
    }

    pub async fn shutdown(self) {
        self.scheduler.shutdown().await;
    }
}

fn storage_error(error: impl std::fmt::Display) -> SavorError {
    SavorError::storage("STORAGE_ERROR", error.to_string())
}
