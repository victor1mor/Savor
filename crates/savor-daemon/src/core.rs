#![deny(unsafe_code)]

//! Núcleo do daemon: estado compartilhado e operações de negócio expostas
//! pela API v1.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use savor_api_types::download::{
    CreateDownloadRequest, CreateDownloadResponse, DownloadDetailView, DownloadListResponse,
    DownloadView, JobActionResponse,
};
use savor_api_types::meta::ExtractorView;
use savor_core::storage::SqliteStorage;
use savor_core::traits::{JobRepository, PlanRepository, RequestRepository};
use savor_domain::errors::StorageError;
use savor_domain::events::{DomainEventPayload, SavorEvent};
use savor_domain::ids::JobId;
use savor_domain::job::{Job, JobState};
use savor_domain::plan::DownloadPlan;
use savor_domain::policies::{ConcurrencyPolicy, FormatPolicy, RequestSource};
use savor_domain::request::DownloadRequest;
use savor_domain::urls::CanonicalUrl;

use crate::events::ApiEventBus;
use crate::options::ResolvedDaemon;

/// Erros de domínio do daemon mapeáveis para respostas HTTP estáveis da API v1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DaemonError {
    /// Configuração insegura recusada na inicialização (ex.: bind sem token).
    ConfigInsecure(String),
    /// Corpo inválido ou regra de validação violada.
    InvalidBody(String),
    /// URL inválida.
    InvalidUrl(String),
    /// Diretório de saída fora das raízes permitidas.
    OutputPathDenied(String),
    /// Recurso não encontrado.
    NotFound(String),
    /// Transição de estado não permitida.
    Conflict(String),
    /// Corpo excede o limite definido.
    PayloadTooLarge(String),
    /// Falha interna (storage, serialização, etc).
    Internal(String),
}

impl DaemonError {
    /// Código estável do erro para a API.
    pub fn code(&self) -> &'static str {
        match self {
            Self::ConfigInsecure(_) => "CONFIG_INSECURE",
            Self::InvalidBody(_) => "INVALID_BODY",
            Self::InvalidUrl(_) => "INVALID_URL",
            Self::OutputPathDenied(_) => "OUTPUT_PATH_DENIED",
            Self::NotFound(_) => "NOT_FOUND",
            Self::Conflict(_) => "CONFLICT",
            Self::PayloadTooLarge(_) => "PAYLOAD_TOO_LARGE",
            Self::Internal(_) => "INTERNAL",
        }
    }

    /// Mensagem pública e redigida.
    pub fn message(&self) -> &str {
        match self {
            Self::ConfigInsecure(m)
            | Self::InvalidBody(m)
            | Self::InvalidUrl(m)
            | Self::OutputPathDenied(m)
            | Self::NotFound(m)
            | Self::Conflict(m)
            | Self::PayloadTooLarge(m)
            | Self::Internal(m) => m,
        }
    }

    /// Status HTTP correspondente.
    pub fn http_status(&self) -> axum::http::StatusCode {
        match self {
            Self::ConfigInsecure(_) | Self::Internal(_) => {
                axum::http::StatusCode::INTERNAL_SERVER_ERROR
            }
            Self::InvalidBody(_) | Self::InvalidUrl(_) | Self::OutputPathDenied(_) => {
                axum::http::StatusCode::BAD_REQUEST
            }
            Self::NotFound(_) => axum::http::StatusCode::NOT_FOUND,
            Self::Conflict(_) => axum::http::StatusCode::CONFLICT,
            Self::PayloadTooLarge(_) => axum::http::StatusCode::PAYLOAD_TOO_LARGE,
        }
    }
}

impl std::fmt::Display for DaemonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl std::error::Error for DaemonError {}

/// Conversão de erros de storage para o formato estável do daemon.
fn storage_err(e: StorageError) -> DaemonError {
    DaemonError::Internal(format!("falha no banco: {e}"))
}

/// Ações de controle de job expostas pela API (`pause`, `resume`, `cancel`, `retry`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiJobAction {
    Pause,
    Resume,
    Cancel,
    Retry,
}

impl ApiJobAction {
    /// Converte a string stável do path (`/v1/downloads/{id}/pause`).
    pub fn parse_route(segment: &str) -> Option<Self> {
        match segment {
            "pause" => Some(Self::Pause),
            "resume" => Some(Self::Resume),
            "cancel" => Some(Self::Cancel),
            "retry" => Some(Self::Retry),
            _ => None,
        }
    }

    fn as_str(&self) -> &'static str {
        match self {
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::Cancel => "cancel",
            Self::Retry => "retry",
        }
    }
}

/// Estado compartilhado do daemon: storage, bus de eventos e opções resolvidas.
#[derive(Clone)]
pub struct DaemonCore {
    storage: Arc<SqliteStorage>,
    pub bus: Arc<ApiEventBus>,
    opts: Arc<ResolvedDaemon>,
}

impl DaemonCore {
    /// Abre o storage (com migrações) e o bus de eventos do daemon.
    pub async fn open(opts: ResolvedDaemon) -> Result<Self, DaemonError> {
        let db_path = opts
            .config
            .storage
            .sqlite_path()
            .map_err(|e| DaemonError::Internal(format!("caminho do banco: {e}")))?;
        if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| DaemonError::Internal(format!("diretório do banco: {e}")))?;
        }
        let storage = Arc::new(
            SqliteStorage::open(db_path)
                .map_err(|e| DaemonError::Internal(format!("abrir banco: {e}")))?,
        );
        storage
            .run_migrations()
            .map_err(|e| DaemonError::Internal(format!("migrações: {e}")))?;
        let bus = Arc::new(ApiEventBus::new(storage.clone()).await);
        Ok(Self {
            storage,
            bus,
            opts: Arc::new(opts),
        })
    }

    /// Secura a storage para o poller de outbox e outras tarefas.
    pub fn storage(&self) -> Arc<SqliteStorage> {
        self.storage.clone()
    }

    /// Número máximo de bytes do corpo aceito pela API.
    pub fn max_body_bytes(&self) -> usize {
        u64::min(self.opts.config.daemon.max_body_bytes, u32::MAX as u64) as usize
    }

    /// Bearer token exigido pela API (None = sem token, só aceito em loopback).
    pub fn token(&self) -> Option<&str> {
        self.opts.token.as_deref()
    }

    /// Limite de requisições por minuto (0 = ilimitado).
    pub fn rate_limit_per_minute(&self) -> u64 {
        self.opts.config.daemon.rate_limit_per_minute
    }

    /// Decorator de versão do daemon.
    pub fn version_summary(&self) -> (String, String) {
        (
            env!("CARGO_PKG_VERSION").to_string(),
            self.opts.revision.clone(),
        )
    }

    // ------------------------------------------------------------------
    // POST /v1/downloads
    // ------------------------------------------------------------------

    /// Valida, persiste e enfileira um pedido de download (um job por URL).
    pub async fn create_downloads(
        &self,
        req: &CreateDownloadRequest,
    ) -> Result<CreateDownloadResponse, DaemonError> {
        req.validate().map_err(|msg| {
            if msg.starts_with("URL inválida") {
                DaemonError::InvalidUrl(msg)
            } else {
                DaemonError::InvalidBody(msg)
            }
        })?;

        // Resolve o diretório de saída e valida contra as raízes permitidas.
        let output_dir_resolved = self.resolve_output_dir(req)?;

        let mut builder = DownloadRequest::builder();
        for url in &req.urls {
            let canonical = CanonicalUrl::parse(url.trim())
                .map_err(|_| DaemonError::InvalidUrl(format!("URL inválida: '{url}'")))?;
            builder.url(canonical);
        }
        builder
            .request_source(RequestSource::DaemonApi)
            .format_policy(map_format_policy(req.format.as_deref()))
            .output_dir(&output_dir_resolved);

        let request = builder
            .build()
            .map_err(|e| DaemonError::InvalidBody(e.user_message.clone()))?;

        let mut plans = Vec::with_capacity(request.urls.len());
        for url in &request.urls {
            let mut single = request.clone();
            single.urls = vec![url.clone()];
            single.concurrency_policy = self.concurrency_policy(req);
            plans.push(
                savor_core::prepare_download(&single, &self.opts.config)
                    .await
                    .map_err(|e| DaemonError::InvalidBody(e.user_message))?,
            );
        }
        self.storage
            .save_request(&request)
            .await
            .map_err(storage_err)?;
        let mut downloads = Vec::with_capacity(plans.len());
        for (i, (url, plan)) in request.urls.iter().zip(plans).enumerate() {
            self.storage.create_plan(&plan).await.map_err(storage_err)?;

            let job = self
                .storage
                .get_jobs_by_plan(&plan.id)
                .await
                .map_err(storage_err)?
                .into_iter()
                .next()
                .ok_or_else(|| DaemonError::Internal("job não criado para o plano".to_string()))?;

            // Eventos de aceitação e plano no log do daemon (SSE replay).
            self.bus
                .publish(&SavorEvent::new(
                    None,
                    (i as u64) + 1,
                    chrono::Utc::now().to_rfc3339(),
                    DomainEventPayload::RequestAccepted {
                        request_id: request.id,
                        canonical_url: url.as_str().to_string(),
                    },
                ))
                .await;
            self.bus
                .publish(&SavorEvent::new(
                    None,
                    (i as u64) + 1,
                    chrono::Utc::now().to_rfc3339(),
                    DomainEventPayload::PlanCreated {
                        plan_id: plan.id,
                        request_id: request.id,
                    },
                ))
                .await;
            self.bus
                .publish(&SavorEvent::for_job(
                    job.id,
                    1,
                    chrono::Utc::now().to_rfc3339(),
                    DomainEventPayload::JobStateChanged {
                        job_id: job.id,
                        previous_state: JobState::Queued,
                        new_state: JobState::Queued,
                    },
                ))
                .await;

            downloads.push(DownloadView {
                id: job.id.to_string(),
                url: url.as_str().to_string(),
                status: job.state.to_string(),
            });
        }

        Ok(CreateDownloadResponse {
            request_id: request.id.to_string(),
            downloads,
        })
    }

    // ------------------------------------------------------------------
    // GET /v1/downloads
    // ------------------------------------------------------------------

    /// Lista os downloads com paginação (padrão: limit 50, offset 0).
    pub async fn list_downloads(
        &self,
        limit: u32,
        offset: u32,
    ) -> Result<DownloadListResponse, DaemonError> {
        let safe_limit = (if limit == 0 { 50 } else { limit }).clamp(1, 200);
        let total = self.job_count().map_err(storage_err)?;
        let jobs = self
            .storage
            .list_jobs(safe_limit, offset)
            .await
            .map_err(storage_err)?;

        let mut views = Vec::with_capacity(jobs.len());
        for job in jobs {
            let url = self.job_url_for_job(&job).await.unwrap_or_default();
            views.push(DownloadView {
                id: job.id.to_string(),
                url,
                status: job.state.to_string(),
            });
        }

        Ok(DownloadListResponse {
            downloads: views,
            total,
            limit: safe_limit,
            offset,
        })
    }

    // ------------------------------------------------------------------
    // GET /v1/downloads/{id}
    // ------------------------------------------------------------------

    /// Retorna o detalhe de um download por id, ou `None` se não existir.
    pub async fn get_download(&self, id: &str) -> Result<Option<DownloadDetailView>, DaemonError> {
        let job_id = JobId::parse(id)
            .map_err(|_| DaemonError::InvalidUrl(format!("id de job inválido: '{id}'")))?;
        let job = self.storage.get_job(&job_id).await.map_err(storage_err)?;
        let Some(job) = job else {
            return Ok(None);
        };

        let plan = self
            .storage
            .get_plan(&job.plan_id)
            .await
            .map_err(storage_err)?;

        let (created_at, updated_at) = self
            .job_timestamps(&job.id)
            .map_err(storage_err)?
            .unwrap_or_default();

        let url = self.job_url_for(plan.as_ref()).await.unwrap_or_default();

        Ok(Some(DownloadDetailView {
            id: job.id.to_string(),
            request_id: plan
                .as_ref()
                .map(|p| p.request_id.to_string())
                .unwrap_or_default(),
            plan_id: job.plan_id.to_string(),
            url,
            status: job.state.to_string(),
            priority: job.priority,
            retry_count: job.retry_count,
            error_message: job.error_message.clone(),
            created_at,
            updated_at,
        }))
    }

    // ------------------------------------------------------------------
    // POST /v1/downloads/{id}/{action}
    // ------------------------------------------------------------------

    /// Aplica ação de controle ao job e publica o evento de transição.
    pub async fn job_action(
        &self,
        id: &str,
        action: ApiJobAction,
    ) -> Result<JobActionResponse, DaemonError> {
        let job_id = JobId::parse(id)
            .map_err(|_| DaemonError::InvalidUrl(format!("id de job inválido: '{id}'")))?;
        let before = self
            .storage
            .get_job(&job_id)
            .await
            .map_err(storage_err)?
            .ok_or_else(|| DaemonError::NotFound(format!("job não encontrado: '{id}'")))?;

        let applied = match action {
            ApiJobAction::Pause => self.storage.pause_job(&job_id).await,
            ApiJobAction::Resume => self.storage.resume_job(&job_id).await,
            ApiJobAction::Cancel => self.storage.cancel_job(&job_id).await,
            ApiJobAction::Retry => self.storage.retry_job(&job_id).await,
        }
        .map_err(storage_err)?;

        if !applied {
            return Err(DaemonError::Conflict(format!(
                "ação '{}' não é permitida no estado atual '{}'",
                action.as_str(),
                before.state
            )));
        }

        let after = self
            .storage
            .get_job(&job_id)
            .await
            .map_err(storage_err)?
            .ok_or_else(|| DaemonError::NotFound("job sumiu durante ação".to_string()))?;

        self.bus
            .publish(&SavorEvent::for_job(
                job_id,
                1,
                chrono::Utc::now().to_rfc3339(),
                DomainEventPayload::JobStateChanged {
                    job_id,
                    previous_state: before.state,
                    new_state: after.state,
                },
            ))
            .await;

        Ok(JobActionResponse {
            id: job_id.to_string(),
            ok: true,
            status: after.state.to_string(),
        })
    }

    // ------------------------------------------------------------------
    // GET /v1/extractors
    // ------------------------------------------------------------------

    /// Registro público de extractores embarcados (lista estável).
    pub fn extractors(&self) -> Vec<ExtractorView> {
        vec![ExtractorView {
            id: "direct_url".into(),
            name: "URL direta".into(),
            platform: "generic".into(),
            description: Some(
                "Anonymous direct HTTP(S) media only; site resolvers are not connected.".into(),
            ),
        }]
    }

    // ------------------------------------------------------------------
    // Helpers
    // ------------------------------------------------------------------

    fn resolve_output_dir(&self, req: &CreateDownloadRequest) -> Result<String, DaemonError> {
        let roots = &self.opts.config.daemon.output_roots;
        let requested = req.output_dir.clone();

        if let Some(dir) = requested {
            let path = PathBuf::from(&dir);
            if roots.is_empty() {
                return Ok(dir);
            }
            for root in roots {
                if root_starts_with(&path, Path::new(root)) {
                    return Ok(dir);
                }
            }
            return Err(DaemonError::OutputPathDenied(format!(
                "diretório '{dir}' fora das raízes de saída permitidas"
            )));
        }

        // Sem output_dir explícito: usa a primeira raiz configurada, senão um default local.
        if let Some(first) = roots.first() {
            return Ok(first.clone());
        }
        Ok("downloads".to_string())
    }

    fn concurrency_policy(&self, req: &CreateDownloadRequest) -> ConcurrencyPolicy {
        let mut policy = ConcurrencyPolicy::default();
        if let Some(c) = req.concurrency {
            policy.max_parallel_downloads = c.clamp(1, 64);
        }
        policy
    }

    /// Conta os jobs existentes.
    fn job_count(&self) -> Result<u64, StorageError> {
        let conn = self.storage.raw_connection_lock()?;
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM jobs", [], |row| row.get(0))
            .map_err(|e| StorageError::Database(format!("contagem de jobs: {e}")))?;
        Ok(count.max(0) as u64)
    }

    /// Busca created_at/updated_at da tabela `jobs`.
    fn job_timestamps(&self, job_id: &JobId) -> Result<Option<(String, String)>, StorageError> {
        let conn = self.storage.raw_connection_lock()?;
        let mut stmt = conn
            .prepare("SELECT created_at, updated_at FROM jobs WHERE id = ?1")
            .map_err(|e| StorageError::Database(format!("stmt de job timestamps: {e}")))?;
        let mut rows = stmt
            .query([job_id.to_string()])
            .map_err(|e| StorageError::Database(format!("query de job timestamps: {e}")))?;
        if let Some(row) = rows
            .next()
            .map_err(|e| StorageError::Database(format!("linha de job timestamps: {e}")))?
        {
            let created: String = row
                .get(0)
                .map_err(|e| StorageError::Database(format!("cell created: {e}")))?;
            let updated: String = row
                .get(1)
                .map_err(|e| StorageError::Database(format!("cell updated: {e}")))?;
            return Ok(Some((created, updated)));
        }
        Ok(None)
    }

    /// URL primária associada ao plano do job.
    async fn job_url_for(&self, plan: Option<&DownloadPlan>) -> Option<String> {
        let plan = plan?;
        plan.selected_formats
            .first()?
            .url
            .as_ref()
            .map(|u| u.as_str().to_string())
    }

    async fn job_url_for_job(&self, job: &Job) -> Option<String> {
        let plan = self.storage.get_plan(&job.plan_id).await.ok().flatten()?;
        self.job_url_for(Some(&plan)).await
    }
}

/// Se o caminho `candidate` está dentro da raiz `root` (resolve `..`).
fn root_starts_with(candidate: &Path, root: &Path) -> bool {
    match (root_abs(candidate), root_abs(root)) {
        (Some(candidate), Some(root)) => candidate.starts_with(root),
        _ => false,
    }
}

// Resolve existing ancestors (including symlinks); reject traversal before appending missing parts.
fn root_abs(path: &Path) -> Option<PathBuf> {
    if path
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return None;
    }
    let mut existing = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    let mut missing = Vec::new();
    while !existing.exists() {
        missing.push(existing.file_name()?.to_os_string());
        if !existing.pop() {
            return None;
        }
    }
    let mut resolved = existing.canonicalize().ok()?;
    for part in missing.into_iter().rev() {
        resolved.push(part);
    }
    Some(resolved)
}

fn map_format_policy(label: Option<&str>) -> FormatPolicy {
    match label {
        Some("best") | None => FormatPolicy::BestQuality,
        Some("audio") | Some("audio_only") => FormatPolicy::AudioOnly,
        Some("video") | Some("video_only") => FormatPolicy::VideoOnly,
        Some("video_and_audio") => FormatPolicy::VideoAndAudio,
        Some(other) => FormatPolicy::CustomSelector(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    //! Sempre rodar os testes com `--all-features`? Não há features
    //! aqui; os testes de comportamento HTTP ficam em `http.rs` e no
    //! crate `savor-testkit`.
}
