#![deny(unsafe_code)]

pub mod migrations;
pub mod sqlite;

pub use migrations::{Migration, CURRENT_DB_SCHEMA_VERSION};
pub use sqlite::{SqlitePragmasStatus, SqliteStorage};

use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;

use savor_domain::errors::StorageError;
use savor_domain::events::SavorEvent;
use savor_domain::ids::{JobId, PlanId, RequestId, WorkerId};
use savor_domain::job::{AgingPolicy, FragmentCheckpoint, Job, JobCheckpoint, JobTransition};
use savor_domain::plan::DownloadPlan;
use savor_domain::request::DownloadRequest;
use savor_domain::resource::ResolvedResource;

/// Contrato público soberano para o repositório persistente de Jobs do Savor.
#[async_trait]
pub trait JobRepository: Send + Sync {
    /// Persiste um novo Job no banco de dados.
    async fn save_job(&self, job: &Job) -> Result<(), StorageError>;

    /// Busca um Job por ID.
    async fn get_job(&self, id: &JobId) -> Result<Option<Job>, StorageError>;

    /// Busca todos os Jobs associados a um plano.
    async fn get_jobs_by_plan(&self, plan_id: &PlanId) -> Result<Vec<Job>, StorageError>;

    /// Lista os jobs de forma paginada (ordem de criação descendente).
    async fn list_jobs(&self, limit: u32, offset: u32) -> Result<Vec<Job>, StorageError>;

    /// Persiste um novo plano de download e cria seu Job inicial.
    async fn create_plan(&self, plan: &DownloadPlan) -> Result<(), StorageError>;

    /// Reserva (lease) o próximo job pendente da fila para um worker com tempo limite (ttl),
    /// considerando a política de aging para cálculo de prioridade efetiva.
    async fn lease_next_with_aging(
        &self,
        worker: WorkerId,
        ttl: Duration,
        aging_policy: AgingPolicy,
    ) -> Result<Option<Job>, StorageError>;

    /// Reserva (lease) o próximo job pendente da fila para um worker com tempo limite (ttl).
    async fn lease_next(
        &self,
        worker: WorkerId,
        ttl: Duration,
    ) -> Result<Option<Job>, StorageError> {
        self.lease_next_with_aging(worker, ttl, AgingPolicy::disabled())
            .await
    }

    /// Renova o lease de um job atribuído a um worker específico por um período adicional (ttl).
    async fn renew_lease(
        &self,
        job_id: &JobId,
        worker: WorkerId,
        ttl: Duration,
    ) -> Result<bool, StorageError>;

    /// Recupera os jobs cujos leases expiraram, desassociando o worker e restaurando o estado para a fila.
    async fn recover_expired_leases(&self) -> Result<usize, StorageError>;

    /// Libera voluntariamente o lease de um job atribuído a um worker.
    async fn release_lease(&self, job_id: &JobId, worker: WorkerId) -> Result<bool, StorageError>;

    /// Grava um ponto de controle (checkpoint) de progresso do job.
    async fn checkpoint(&self, checkpoint: JobCheckpoint) -> Result<(), StorageError>;

    /// Busca o ponto de controle (checkpoint) de progresso salvo para um job.
    async fn get_checkpoint(&self, job_id: &JobId) -> Result<Option<JobCheckpoint>, StorageError>;

    /// Grava ou atualiza de forma idempotente o ponto de controle de um fragmento individual de stream.
    async fn save_fragment_checkpoint(
        &self,
        fragment: &FragmentCheckpoint,
    ) -> Result<(), StorageError>;

    /// Busca todos os fragmentos salvos para um job, ordenados por sequência ascendente.
    async fn get_fragment_checkpoints(
        &self,
        job_id: &JobId,
    ) -> Result<Vec<FragmentCheckpoint>, StorageError>;

    /// Transiciona o estado do job com garantia de consistência CAS (Compare-And-Swap).
    async fn transition(&self, transition: JobTransition) -> Result<(), StorageError> {
        self.transition_with_event(transition, None).await
    }

    /// Transiciona o estado do job (CAS) e grava opcionalmente um evento de domínio no outbox na mesma transação atômica.
    async fn transition_with_event(
        &self,
        transition: JobTransition,
        event: Option<&SavorEvent>,
    ) -> Result<(), StorageError>;

    /// Adiciona uma dependência onde `job_id` depende de `depends_on_job_id`. Rejeita se detectar um ciclo.
    async fn add_job_dependency(
        &self,
        job_id: &JobId,
        depends_on_job_id: &JobId,
    ) -> Result<(), StorageError>;

    /// Retorna os IDs dos jobs dos quais `job_id` depende.
    async fn get_job_dependencies(&self, job_id: &JobId) -> Result<Vec<JobId>, StorageError>;

    /// Retorna os IDs dos jobs que dependem de `job_id`.
    async fn get_dependents_for_job(&self, job_id: &JobId) -> Result<Vec<JobId>, StorageError>;

    /// Valida se a estrutura global de dependências é um DAG acíclico.
    async fn validate_dag(&self) -> Result<(), StorageError>;

    /// Solicita a pausa cooperativa de um job ativo, transicionando-o para JobState::Paused.
    async fn pause_job(&self, job_id: &JobId) -> Result<bool, StorageError>;

    /// Retoma um job previamente pausado, transicionando-o para JobState::Waiting.
    async fn resume_job(&self, job_id: &JobId) -> Result<bool, StorageError>;

    /// Solicita o cancelamento de um job, transicionando-o para JobState::Cancelled.
    async fn cancel_job(&self, job_id: &JobId) -> Result<bool, StorageError>;

    /// Solicita o retry de um job falho ou bloqueado, incrementando a contagem de tentativas e transicionando-o para JobState::RetryWait.
    async fn retry_job(&self, job_id: &JobId) -> Result<bool, StorageError>;

    /// Solicita o re-resolve de um job, retornando-o para JobState::Resolving, forçando uma nova resolução de plano.
    async fn re_resolve_job(&self, job_id: &JobId) -> Result<bool, StorageError>;

    /// Solicita o restart completo de um job a partir de um estado terminal, retornando-o para JobState::Queued.
    async fn restart_job(
        &self,
        job_id: &JobId,
        clear_staging_confirmed: bool,
    ) -> Result<bool, StorageError>;
}

/// Registro de archive de mídia para histórico e deduplicação.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveRecord {
    pub id: String,
    pub platform: String,
    pub extractor_id: String,
    pub media_id: String,
    pub file_path: String,
    pub recorded_at: String,
}

/// Contrato público soberano para o repositório de Archive do Savor.
#[async_trait]
pub trait ArchiveRepository: Send + Sync {
    /// Grava um registro de archive para um job concluído com sucesso.
    /// Rejeita se o job estiver no estado `Cancelled` ou não estiver no estado `Completed`.
    async fn record_archive(
        &self,
        job_id: &JobId,
        record: &ArchiveRecord,
    ) -> Result<(), StorageError>;

    /// Consulta se uma mídia específica já foi arquivada anteriormente.
    async fn is_archived(&self, platform: &str, media_id: &str) -> Result<bool, StorageError>;
}

/// Contrato público soberano para o repositório de Outbox de Eventos do Savor.
#[async_trait]
pub trait OutboxRepository: Send + Sync {
    /// Persiste um evento no outbox.
    async fn save_outbox_event(&self, event: &SavorEvent) -> Result<(), StorageError>;

    /// Busca todos os eventos gravados no outbox para um Job.
    async fn get_outbox_events(&self, job_id: &JobId) -> Result<Vec<SavorEvent>, StorageError>;
}

/// Contrato do log de eventos do daemon (fonte do SSE com Last-Event-ID).
#[async_trait]
pub trait DaemonEventRepository: Send + Sync {
    /// Grava um evento no log do daemon e retorna a sequência global atribuída.
    async fn append_daemon_event(&self, event: &SavorEvent) -> Result<u64, StorageError>;

    /// Lê eventos com sequência `> seq` (ordem crescente, limitada).
    async fn get_daemon_events_after(
        &self,
        seq: u64,
        limit: u32,
    ) -> Result<Vec<(u64, SavorEvent)>, StorageError>;

    /// Retorna a maior sequência já gravada (0 se o log estiver vazio).
    async fn last_daemon_event_seq(&self) -> Result<u64, StorageError>;
}

/// Contrato público soberano para o repositório persistente de Requests do Savor.
#[async_trait]
pub trait RequestRepository: Send + Sync {
    /// Persiste um DownloadRequest no banco de dados.
    async fn save_request(&self, request: &DownloadRequest) -> Result<(), StorageError>;

    /// Busca um DownloadRequest por ID.
    async fn get_request(&self, id: &RequestId) -> Result<Option<DownloadRequest>, StorageError>;

    /// Remove um DownloadRequest por ID (com remoção em cascata).
    async fn delete_request(&self, id: &RequestId) -> Result<bool, StorageError>;
}

/// Contrato público soberano para o repositório persistente de Plans do Savor.
#[async_trait]
pub trait PlanRepository: Send + Sync {
    /// Persiste um DownloadPlan no banco de dados.
    async fn save_plan(&self, plan: &DownloadPlan) -> Result<(), StorageError>;

    /// Busca um DownloadPlan por ID.
    async fn get_plan(&self, id: &PlanId) -> Result<Option<DownloadPlan>, StorageError>;

    /// Busca todos os DownloadPlans associados a uma requisição.
    async fn get_plans_by_request(
        &self,
        request_id: &RequestId,
    ) -> Result<Vec<DownloadPlan>, StorageError>;

    /// Remove um DownloadPlan por ID (com remoção em cascata).
    async fn delete_plan(&self, id: &PlanId) -> Result<bool, StorageError>;
}

/// Contrato público soberano para o repositório persistente de Resources do Savor.
#[async_trait]
pub trait ResourceRepository: Send + Sync {
    /// Persiste um ResolvedResource associado a um plano.
    async fn save_resource(
        &self,
        plan_id: &PlanId,
        resource: &ResolvedResource,
    ) -> Result<(), StorageError>;

    /// Busca todos os ResolvedResources associados a um plano.
    async fn get_resources_by_plan(
        &self,
        plan_id: &PlanId,
    ) -> Result<Vec<ResolvedResource>, StorageError>;

    /// Remove um ResolvedResource por ID.
    async fn delete_resource(&self, id: &str) -> Result<bool, StorageError>;
}

/// Contrato público para manutenção e administração do banco de dados SQLite.
#[async_trait]
pub trait StorageMaintenance: Send + Sync {
    /// Realiza o backup consistente e quente do banco de dados para o caminho informado.
    async fn backup(&self, destination_path: &Path) -> Result<(), StorageError>;

    /// Executa verificação de integridade no banco de dados (PRAGMA integrity_check).
    async fn integrity_check(&self) -> Result<bool, StorageError>;

    /// Otimiza e desfragmenta o banco de dados executando VACUUM.
    async fn vacuum(&self) -> Result<(), StorageError>;
}

/// Contrato público para o repositório de hashes de conteúdo (Deduplicação).
#[async_trait]
pub trait HashRepository: Send + Sync {
    /// Salva um novo hash para um artefato.
    async fn save_content_hash(
        &self,
        hash_value: &str,
        algorithm: &str,
        artifact_id: &str,
    ) -> Result<(), StorageError>;

    /// Busca o artifact_id associado a um hash.
    async fn get_artifact_by_hash(
        &self,
        hash_value: &str,
        algorithm: &str,
    ) -> Result<Option<String>, StorageError>;
}
