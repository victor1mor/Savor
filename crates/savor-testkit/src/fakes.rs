#![deny(unsafe_code)]

//! Implementações fakes / mocks dos 5 traits públicos centrais do Savor para testes.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;

use savor_core::traits::{
    ArchiveRepository, Downloader, ExtractContext, Extractor, ExtractorDescriptor, HashRepository,
    JavaScriptRuntime, JobRepository, JsRequest, JsValue, MatchScore, MediaBackend, MediaOperation,
    MediaOutput, MediaProbe, OutboxRepository, RefreshRequest, RefreshedMedia, TransferContext,
    TransferReport,
};
use savor_domain::errors::{DownloadError, ExtractError, JsError, MediaError, StorageError};
use savor_domain::events::SavorEvent;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::ids::WorkerId;
use savor_domain::job::{FragmentCheckpoint, Job, JobCheckpoint, JobTransition};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::{DownloadPlan, PlannedArtifact};
use savor_domain::resource::{ResolvedResource, ResourceIdentity};
use savor_domain::urls::{CanonicalUrl, HostKey};

/// Adapter fake de Extractor para testes de integração.
#[derive(Debug)]
pub struct FakeExtractor {
    /// Descritor do fake extractor.
    pub descriptor: ExtractorDescriptor,
}

impl FakeExtractor {
    /// Cria uma nova instância de `FakeExtractor`.
    #[allow(clippy::empty_loop)]
    pub fn new(id: &str, host: &str) -> Self {
        let extractor_id = match ExtractorId::parse(id) {
            Ok(val) => val,
            Err(_) => match ExtractorId::parse("fake") {
                Ok(val) => val,
                Err(_) => match ExtractorId::parse("default") {
                    Ok(val) => val,
                    Err(_) => loop {},
                },
            },
        };

        let host_key = match HostKey::parse(host) {
            Ok(val) => val,
            Err(_) => match HostKey::parse("example.com") {
                Ok(val) => val,
                Err(_) => match HostKey::parse("default.com") {
                    Ok(val) => val,
                    Err(_) => loop {},
                },
            },
        };

        Self {
            descriptor: ExtractorDescriptor::new(
                extractor_id,
                format!("Fake Extractor {id}"),
                "1.0.0",
                vec![host_key],
            ),
        }
    }
}

#[async_trait]
impl Extractor for FakeExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        if self
            .descriptor
            .supported_hosts
            .iter()
            .any(|h| h == &url.host_key())
        {
            MatchScore::Exact(100)
        } else {
            MatchScore::None
        }
    }

    async fn resolve(
        &self,
        _ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let platform_id = PlatformId::parse("test_platform")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse("test_content")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;

        let identity = ResourceIdentity::new(platform_id, self.descriptor.id.clone(), content_id);
        let resource = ResolvedResource::new(identity, url, MediaKind::Video, "Test Title");
        Ok(resource)
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Ok(RefreshedMedia::new(request.media_url))
    }
}

/// Adapter fake de Downloader para testes.
#[derive(Debug, Default)]
pub struct FakeDownloader;

#[async_trait]
impl Downloader for FakeDownloader {
    fn supports(&self, _protocol: Protocol) -> bool {
        true
    }

    async fn transfer(
        &self,
        _ctx: TransferContext<'_>,
        artifact: PlannedArtifact,
    ) -> Result<TransferReport, DownloadError> {
        Ok(
            TransferReport::new(artifact.id, 1024, Duration::from_millis(100))
                .with_checksum("fake_blake3_hash"),
        )
    }
}

/// Adapter fake de MediaBackend para testes.
#[derive(Debug, Default)]
pub struct FakeMediaBackend;

#[async_trait]
impl MediaBackend for FakeMediaBackend {
    async fn probe(&self, input: &Path) -> Result<MediaProbe, MediaError> {
        let mut probe = MediaProbe::new("mp4", 2);
        probe.duration_secs = Some(120.0);
        probe.has_video = true;
        probe.has_audio = true;
        let _ = input;
        Ok(probe)
    }

    async fn execute(&self, operation: MediaOperation) -> Result<MediaOutput, MediaError> {
        let output_path = match operation {
            MediaOperation::Probe { input_path } => input_path,
            MediaOperation::MergeVideoAudio { output_path, .. } => output_path,
            MediaOperation::Remux { output_path, .. } => output_path,
            MediaOperation::ExtractAudio { output_path, .. } => output_path,
            _ => std::path::PathBuf::from("fake_output.ext"),
        };
        Ok(MediaOutput::new(output_path))
    }
}

/// Adapter fake de JobRepository para testes.
#[derive(Debug, Default)]
pub struct FakeJobRepository {
    /// Jobs criados no repositório fake.
    pub jobs: Mutex<Vec<Job>>,
    /// Planos criados no repositório fake.
    pub plans: Mutex<Vec<DownloadPlan>>,
    /// Checkpoints gravados no repositório fake.
    pub checkpoints: Mutex<Vec<JobCheckpoint>>,
    /// Fragment checkpoints gravados no repositório fake.
    pub fragment_checkpoints: Mutex<Vec<FragmentCheckpoint>>,
    /// Transições registradas no repositório fake.
    pub transitions: Mutex<Vec<JobTransition>>,
    /// Eventos de outbox salvos no repositório fake.
    pub outbox_events: Mutex<Vec<SavorEvent>>,
    /// Dependências (job_id, depends_on_job_id) registradas no repositório fake.
    pub dependencies: Mutex<Vec<(savor_domain::ids::JobId, savor_domain::ids::JobId)>>,
}

#[async_trait]
impl JobRepository for FakeJobRepository {
    async fn save_job(&self, job: &Job) -> Result<(), StorageError> {
        let mut guard = self
            .jobs
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        guard.retain(|j| j.id != job.id);
        guard.push(job.clone());
        Ok(())
    }

    async fn get_job(&self, id: &savor_domain::ids::JobId) -> Result<Option<Job>, StorageError> {
        let guard = self
            .jobs
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        Ok(guard.iter().find(|j| &j.id == id).cloned())
    }

    async fn get_jobs_by_plan(
        &self,
        plan_id: &savor_domain::ids::PlanId,
    ) -> Result<Vec<Job>, StorageError> {
        let guard = self
            .jobs
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        Ok(guard
            .iter()
            .filter(|j| &j.plan_id == plan_id)
            .cloned()
            .collect())
    }

    async fn list_jobs(&self, limit: u32, offset: u32) -> Result<Vec<Job>, StorageError> {
        let guard = self
            .jobs
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        let mut all: Vec<Job> = guard.clone();
        all.sort_by_key(|a| a.id);
        Ok(all
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect())
    }

    async fn create_plan(&self, plan: &DownloadPlan) -> Result<(), StorageError> {
        let mut plans_guard = self
            .plans
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        plans_guard.push(plan.clone());

        let mut jobs_guard = self
            .jobs
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        jobs_guard.push(Job::new(plan.id));

        Ok(())
    }

    async fn lease_next_with_aging(
        &self,
        worker: WorkerId,
        ttl: Duration,
        _aging_policy: savor_domain::job::AgingPolicy,
    ) -> Result<Option<Job>, StorageError> {
        self.lease_next(worker, ttl).await
    }

    async fn lease_next(
        &self,
        _worker: WorkerId,
        _ttl: Duration,
    ) -> Result<Option<Job>, StorageError> {
        let jobs_guard = self
            .jobs
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        let deps_guard = self
            .dependencies
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;

        for job in jobs_guard.iter() {
            // Um job é elegível se for ativo/esperando E todas as suas dependências estiverem concluídas (Completed)
            let is_eligible_state = matches!(
                job.state,
                savor_domain::job::JobState::Queued
                    | savor_domain::job::JobState::Waiting
                    | savor_domain::job::JobState::RetryWait
            );
            if !is_eligible_state {
                continue;
            }

            let required_deps: Vec<_> = deps_guard
                .iter()
                .filter(|(j_id, _)| j_id == &job.id)
                .map(|(_, dep_id)| dep_id)
                .collect();

            let all_deps_completed = required_deps.iter().all(|dep_id| {
                jobs_guard.iter().any(|dep_job| {
                    &dep_job.id == *dep_id
                        && dep_job.state == savor_domain::job::JobState::Completed
                })
            });

            if all_deps_completed {
                return Ok(Some(job.clone()));
            }
        }

        Ok(None)
    }

    async fn renew_lease(
        &self,
        _job_id: &savor_domain::ids::JobId,
        _worker: WorkerId,
        _ttl: Duration,
    ) -> Result<bool, StorageError> {
        Ok(true)
    }

    async fn recover_expired_leases(&self) -> Result<usize, StorageError> {
        Ok(0)
    }

    async fn release_lease(
        &self,
        _job_id: &savor_domain::ids::JobId,
        _worker: WorkerId,
    ) -> Result<bool, StorageError> {
        Ok(true)
    }

    async fn checkpoint(&self, checkpoint: JobCheckpoint) -> Result<(), StorageError> {
        let mut guard = self
            .checkpoints
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        guard.retain(|c| c.job_id != checkpoint.job_id);
        guard.push(checkpoint);
        Ok(())
    }

    async fn get_checkpoint(
        &self,
        job_id: &savor_domain::ids::JobId,
    ) -> Result<Option<JobCheckpoint>, StorageError> {
        let guard = self
            .checkpoints
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        Ok(guard.iter().find(|c| &c.job_id == job_id).cloned())
    }

    async fn save_fragment_checkpoint(
        &self,
        fragment: &FragmentCheckpoint,
    ) -> Result<(), StorageError> {
        let mut guard = self
            .fragment_checkpoints
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        guard.retain(|f| f.id != fragment.id);
        guard.push(fragment.clone());
        Ok(())
    }

    async fn get_fragment_checkpoints(
        &self,
        job_id: &savor_domain::ids::JobId,
    ) -> Result<Vec<FragmentCheckpoint>, StorageError> {
        let guard = self
            .fragment_checkpoints
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        let mut list: Vec<_> = guard
            .iter()
            .filter(|f| &f.job_id == job_id)
            .cloned()
            .collect();
        list.sort_by_key(|f| f.sequence);
        Ok(list)
    }

    async fn transition_with_event(
        &self,
        transition: JobTransition,
        event: Option<&SavorEvent>,
    ) -> Result<(), StorageError> {
        let mut guard = self
            .transitions
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        guard.push(transition);

        if let Some(evt) = event {
            let mut outbox_guard = self
                .outbox_events
                .lock()
                .map_err(|e| StorageError::Database(e.to_string()))?;
            outbox_guard.push(evt.clone());
        }
        Ok(())
    }

    async fn add_job_dependency(
        &self,
        job_id: &savor_domain::ids::JobId,
        depends_on_job_id: &savor_domain::ids::JobId,
    ) -> Result<(), StorageError> {
        if job_id == depends_on_job_id {
            return Err(StorageError::ValidationError(
                "Um job não pode depender de si mesmo.".into(),
            ));
        }

        let mut guard = self
            .dependencies
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;

        let mut visited = std::collections::HashSet::new();
        let mut queue = std::collections::VecDeque::new();
        queue.push_back(*depends_on_job_id);
        visited.insert(*depends_on_job_id);

        while let Some(current) = queue.pop_front() {
            if current == *job_id {
                return Err(StorageError::ValidationError(format!(
                    "Ciclo de dependências detectado entre jobs: {job_id} e {depends_on_job_id}"
                )));
            }
            for (j, dep) in guard.iter() {
                if j == &current && !visited.contains(dep) {
                    visited.insert(*dep);
                    queue.push_back(*dep);
                }
            }
        }

        if !guard.contains(&(*job_id, *depends_on_job_id)) {
            guard.push((*job_id, *depends_on_job_id));
        }

        Ok(())
    }

    async fn get_job_dependencies(
        &self,
        job_id: &savor_domain::ids::JobId,
    ) -> Result<Vec<savor_domain::ids::JobId>, StorageError> {
        let guard = self
            .dependencies
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        Ok(guard
            .iter()
            .filter(|(j, _)| j == job_id)
            .map(|(_, dep)| *dep)
            .collect())
    }

    async fn get_dependents_for_job(
        &self,
        job_id: &savor_domain::ids::JobId,
    ) -> Result<Vec<savor_domain::ids::JobId>, StorageError> {
        let guard = self
            .dependencies
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        Ok(guard
            .iter()
            .filter(|(_, dep)| dep == job_id)
            .map(|(j, _)| *j)
            .collect())
    }

    async fn validate_dag(&self) -> Result<(), StorageError> {
        let guard = self
            .dependencies
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;

        for &(j, dep) in guard.iter() {
            if j == dep {
                return Err(StorageError::ValidationError(format!(
                    "Ciclo de auto-dependência detectado para job: {j}"
                )));
            }
            let mut visited = std::collections::HashSet::new();
            let mut queue = std::collections::VecDeque::new();
            queue.push_back(dep);
            visited.insert(dep);

            while let Some(current) = queue.pop_front() {
                if current == j {
                    return Err(StorageError::ValidationError(format!(
                        "Ciclo de dependências detectado no DAG envolvendo job: {j}"
                    )));
                }
                for (from, to) in guard.iter() {
                    if from == &current && !visited.contains(to) {
                        visited.insert(*to);
                        queue.push_back(*to);
                    }
                }
            }
        }

        Ok(())
    }

    async fn pause_job(&self, job_id: &savor_domain::ids::JobId) -> Result<bool, StorageError> {
        let job = match self.get_job(job_id).await? {
            Some(j) => j,
            None => return Ok(false),
        };

        if !job.state.is_active()
            && !job
                .state
                .can_transition_to(savor_domain::job::JobState::Paused)
        {
            return Ok(false);
        }

        let transition = savor_domain::job::JobTransition::new(
            *job_id,
            job.state,
            savor_domain::job::JobState::Paused,
        );
        match self.transition(transition).await {
            Ok(()) => Ok(true),
            Err(_) => Ok(false),
        }
    }

    async fn resume_job(&self, job_id: &savor_domain::ids::JobId) -> Result<bool, StorageError> {
        let job = match self.get_job(job_id).await? {
            Some(j) => j,
            None => return Ok(false),
        };

        if job.state != savor_domain::job::JobState::Paused {
            return Ok(false);
        }

        let transition = savor_domain::job::JobTransition::new(
            *job_id,
            savor_domain::job::JobState::Paused,
            savor_domain::job::JobState::Waiting,
        );
        match self.transition(transition).await {
            Ok(()) => Ok(true),
            Err(_) => Ok(false),
        }
    }

    async fn cancel_job(&self, job_id: &savor_domain::ids::JobId) -> Result<bool, StorageError> {
        let job = match self.get_job(job_id).await? {
            Some(j) => j,
            None => return Ok(false),
        };

        if job.state.is_terminal() {
            return Ok(false);
        }

        let transition = savor_domain::job::JobTransition::new(
            *job_id,
            job.state,
            savor_domain::job::JobState::Cancelled,
        );
        match self.transition(transition).await {
            Ok(()) => Ok(true),
            Err(_) => Ok(false),
        }
    }

    async fn retry_job(&self, job_id: &savor_domain::ids::JobId) -> Result<bool, StorageError> {
        let job = match self.get_job(job_id).await? {
            Some(j) => j,
            None => return Ok(false),
        };

        let transition = savor_domain::job::JobTransition::new(
            *job_id,
            job.state,
            savor_domain::job::JobState::RetryWait,
        );
        match self.transition(transition).await {
            Ok(()) => Ok(true),
            Err(_) => Ok(false),
        }
    }

    async fn re_resolve_job(
        &self,
        job_id: &savor_domain::ids::JobId,
    ) -> Result<bool, StorageError> {
        let job = match self.get_job(job_id).await? {
            Some(j) => j,
            None => return Ok(false),
        };

        let transition = savor_domain::job::JobTransition::new(
            *job_id,
            job.state,
            savor_domain::job::JobState::Resolving,
        );
        match self.transition(transition).await {
            Ok(()) => Ok(true),
            Err(_) => Ok(false),
        }
    }

    async fn restart_job(
        &self,
        job_id: &savor_domain::ids::JobId,
        _clear_staging_confirmed: bool,
    ) -> Result<bool, StorageError> {
        let job = match self.get_job(job_id).await? {
            Some(j) => j,
            None => return Ok(false),
        };

        let transition = savor_domain::job::JobTransition::new(
            *job_id,
            job.state,
            savor_domain::job::JobState::Queued,
        );
        match self.transition(transition).await {
            Ok(()) => Ok(true),
            Err(_) => Ok(false),
        }
    }
}

#[async_trait]
impl OutboxRepository for FakeJobRepository {
    async fn save_outbox_event(&self, event: &SavorEvent) -> Result<(), StorageError> {
        let mut guard = self
            .outbox_events
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        guard.push(event.clone());
        Ok(())
    }

    async fn get_outbox_events(
        &self,
        job_id: &savor_domain::ids::JobId,
    ) -> Result<Vec<SavorEvent>, StorageError> {
        let guard = self
            .outbox_events
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        Ok(guard
            .iter()
            .filter(|e| e.job_id.as_ref() == Some(job_id))
            .cloned()
            .collect())
    }
}

/// Adapter fake de JavaScriptRuntime para testes.
#[derive(Debug, Default)]
pub struct FakeJavaScriptRuntime;

#[async_trait]
impl JavaScriptRuntime for FakeJavaScriptRuntime {
    async fn evaluate(&self, request: JsRequest) -> Result<JsValue, JsError> {
        let json_val = serde_json::json!({
            "status": "ok",
            "eval_script_len": request.script.len(),
        });
        Ok(JsValue::new(json_val))
    }
}

#[async_trait]
impl ArchiveRepository for FakeJobRepository {
    async fn record_archive(
        &self,
        _job_id: &savor_domain::ids::JobId,
        _record: &savor_storage::ArchiveRecord,
    ) -> Result<(), StorageError> {
        Ok(())
    }

    async fn is_archived(&self, _platform: &str, _media_id: &str) -> Result<bool, StorageError> {
        Ok(false)
    }
}

#[async_trait]
impl HashRepository for FakeJobRepository {
    async fn save_content_hash(
        &self,
        _hash_value: &str,
        _algorithm: &str,
        _artifact_id: &str,
    ) -> Result<(), StorageError> {
        Ok(())
    }

    async fn get_artifact_by_hash(
        &self,
        _hash_value: &str,
        _algorithm: &str,
    ) -> Result<Option<String>, StorageError> {
        Ok(None)
    }
}
