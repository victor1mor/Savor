//! Entidade Job e máquina de estados de agendamento/execução.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::errors::{ErrorCategory, SavorError, SavorResult};
use crate::ids::{ArtifactId, JobId, PlanId};

/// Versão padrão do schema do Job.
pub const DEFAULT_JOB_SCHEMA_VERSION: u32 = 1;

/// Enumeração de todos os estados de um Job na máquina de estados do Savor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    /// Job criado e enfileirado aguardando execução.
    Queued,
    /// Resolução de metadados e formatos em andamento.
    Resolving,
    /// Plano de download estruturado para o job.
    Planned,
    /// Aguardando dependências (DAG), concorrência ou janela temporal.
    Waiting,
    /// Download/transferência em andamento.
    Downloading,
    /// Verificação de integridade (checksum/BLAKE3/MIME) em andamento.
    Verifying,
    /// Pós-processamento (remux/merge/extração) em andamento.
    PostProcessing,
    /// Commit atômico (renomeação/mover do staging para final) em andamento.
    Committing,
    /// Estado terminal de sucesso: Job concluído.
    Completed,
    /// Job pausado temporariamente pelo usuário ou sistema.
    Paused,
    /// Job em aguardo de retentativa após falha temporária (backoff).
    RetryWait,
    /// Estado terminal: Job cancelado pelo usuário ou sistema.
    Cancelled,
    /// Estado terminal: Job falhou permanentemente.
    Failed,
    /// Estado terminal: Job bloqueado por falta de autenticação, DRM ou política.
    Blocked,
}

impl JobState {
    /// Retorna `true` se o estado for considerado ativo (em andamento ou na fila).
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Queued
                | Self::Resolving
                | Self::Planned
                | Self::Waiting
                | Self::Downloading
                | Self::Verifying
                | Self::PostProcessing
                | Self::Committing
        )
    }

    /// Retorna `true` se o estado for um estado terminal.
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Cancelled | Self::Failed | Self::Blocked
        )
    }

    /// Retorna `true` se o estado for pausado.
    pub fn is_paused(&self) -> bool {
        matches!(self, Self::Paused)
    }

    /// Retorna `true` se o estado for aguardando retentativa.
    pub fn is_retry_wait(&self) -> bool {
        matches!(self, Self::RetryWait)
    }

    /// Avalia se a transição do estado atual para `next` é permitida pelas regras de domínio.
    pub fn can_transition_to(&self, next: JobState) -> bool {
        if *self == next {
            return false;
        }

        // Regra geral (05_MODELO_DE_DOMINIO.md):
        // Qualquer estado ativo pode ir para: paused | retry_wait | cancelled | failed | blocked
        if self.is_active()
            && matches!(
                next,
                Self::Paused | Self::RetryWait | Self::Cancelled | Self::Failed | Self::Blocked
            )
        {
            return true;
        }

        match self {
            Self::Queued => matches!(
                next,
                Self::Resolving | Self::Planned | Self::Waiting | Self::Downloading
            ),
            Self::Resolving => matches!(next, Self::Planned),
            Self::Planned => matches!(next, Self::Waiting | Self::Downloading),
            Self::Waiting => matches!(next, Self::Downloading),
            Self::Downloading => matches!(next, Self::Verifying),
            Self::Verifying => matches!(next, Self::PostProcessing | Self::Committing),
            Self::PostProcessing => matches!(next, Self::Committing),
            Self::Committing => matches!(next, Self::Completed),

            Self::Paused => matches!(
                next,
                Self::Queued
                    | Self::Resolving
                    | Self::Planned
                    | Self::Waiting
                    | Self::Downloading
                    | Self::Verifying
                    | Self::PostProcessing
                    | Self::Committing
                    | Self::Cancelled
                    | Self::Failed
            ),
            Self::RetryWait => matches!(
                next,
                Self::Queued
                    | Self::Resolving
                    | Self::Downloading
                    | Self::Cancelled
                    | Self::Failed
                    | Self::Blocked
            ),

            // Estados terminais (Completed, Cancelled, Failed, Blocked) só podem transitar para Queued via restart/re-queue.
            Self::Completed | Self::Cancelled | Self::Failed | Self::Blocked => {
                matches!(next, Self::Queued)
            }
        }
    }
}

impl fmt::Display for JobState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Queued => "queued",
            Self::Resolving => "resolving",
            Self::Planned => "planned",
            Self::Waiting => "waiting",
            Self::Downloading => "downloading",
            Self::Verifying => "verifying",
            Self::PostProcessing => "post_processing",
            Self::Committing => "committing",
            Self::Completed => "completed",
            Self::Paused => "paused",
            Self::RetryWait => "retry_wait",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
            Self::Blocked => "blocked",
        };
        write!(f, "{name}")
    }
}

/// Unidade agendada de trabalho no Savor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// Versão do schema de dados do Job.
    pub schema_version: u32,
    /// Identificador único do Job.
    pub id: JobId,
    /// Identificador do DownloadPlan pai associado.
    pub plan_id: PlanId,
    /// Estado atual do Job na máquina de estados.
    pub state: JobState,
    /// Prioridade agendada na fila.
    pub priority: i32,
    /// Quantidade de tentativas de retentativa já realizadas.
    pub retry_count: u32,
    /// Detalhe da mensagem de erro ou bloqueio, se houver.
    pub error_message: Option<String>,
}

impl Job {
    /// Cria um novo `Job` no estado inicial `Queued`.
    pub fn new(plan_id: PlanId) -> Self {
        Self {
            schema_version: DEFAULT_JOB_SCHEMA_VERSION,
            id: JobId::new(),
            plan_id,
            state: JobState::Queued,
            priority: 0,
            retry_count: 0,
            error_message: None,
        }
    }

    /// Cria um novo `Job` especificando ID e prioridade.
    pub fn with_details(id: JobId, plan_id: PlanId, priority: i32) -> Self {
        Self {
            schema_version: DEFAULT_JOB_SCHEMA_VERSION,
            id,
            plan_id,
            state: JobState::Queued,
            priority,
            retry_count: 0,
            error_message: None,
        }
    }

    /// Tenta realizar a transição de estado para `target`.
    pub fn transition_to(&mut self, target: JobState) -> SavorResult<()> {
        if !self.state.can_transition_to(target) {
            return Err(SavorError::new(
                "INVALID_JOB_STATE_TRANSITION",
                ErrorCategory::Internal,
                format!(
                    "Transição de estado inválida para o Job {}: de '{}' para '{}'",
                    self.id, self.state, target
                ),
            ));
        }

        self.state = target;
        Ok(())
    }
}

/// Ponto de controle (checkpoint) de progresso e estado parcial de um Job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobCheckpoint {
    /// Identificador do Job.
    pub job_id: JobId,
    /// Bytes baixados até o momento do checkpoint.
    pub bytes_downloaded: u64,
    /// Total de bytes esperados, se conhecido.
    pub total_bytes: Option<u64>,
    /// Identificador do último fragmento/artefato concluído.
    pub last_artifact_id: Option<ArtifactId>,
    /// ETag HTTP remoto para validação de identidade e retomada de download.
    pub etag: Option<String>,
    /// Header Last-Modified HTTP remoto para validação de identidade e retomada.
    pub last_modified: Option<String>,
    /// Payload de dados arbitrários de checkpoint em JSON.
    pub data: Option<serde_json::Value>,
}

impl JobCheckpoint {
    /// Cria um novo `JobCheckpoint`.
    pub fn new(job_id: JobId, bytes_downloaded: u64) -> Self {
        Self {
            job_id,
            bytes_downloaded,
            total_bytes: None,
            last_artifact_id: None,
            etag: None,
            last_modified: None,
            data: None,
        }
    }

    /// Define o total de bytes esperados.
    pub fn with_total_bytes(mut self, total_bytes: u64) -> Self {
        self.total_bytes = Some(total_bytes);
        self
    }

    /// Define o ETag HTTP do servidor remoto.
    pub fn with_etag(mut self, etag: impl Into<String>) -> Self {
        self.etag = Some(etag.into());
        self
    }

    /// Define o header Last-Modified HTTP do servidor remoto.
    pub fn with_last_modified(mut self, last_modified: impl Into<String>) -> Self {
        self.last_modified = Some(last_modified.into());
        self
    }
}

/// Estado de download de um fragmento de mídias segmentadas (HLS/DASH).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FragmentStatus {
    /// Fragmento pendente de download.
    Pending,
    /// Fragmento atualmente em processamento/download.
    Downloading,
    /// Fragmento concluído com sucesso.
    Completed,
    /// Fragmento falhou.
    Failed,
}

impl fmt::Display for FragmentStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pending => write!(f, "pending"),
            Self::Downloading => write!(f, "downloading"),
            Self::Completed => write!(f, "completed"),
            Self::Failed => write!(f, "failed"),
        }
    }
}

impl std::str::FromStr for FragmentStatus {
    type Err = SavorError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "pending" => Ok(Self::Pending),
            "downloading" => Ok(Self::Downloading),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            _ => Err(SavorError::new(
                "INVALID_FRAGMENT_STATUS",
                ErrorCategory::Format,
                format!("Status de fragmento inválido: '{s}'"),
            )),
        }
    }
}

/// Ponto de controle (checkpoint) de um fragmento individual de stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FragmentCheckpoint {
    /// Identificador único do fragmento (ex: "job-123:seq-0").
    pub id: String,
    /// Identificador do Job associado.
    pub job_id: JobId,
    /// Sequência monotônica do fragmento na playlist/manifest.
    pub sequence: u32,
    /// Estado atual do fragmento.
    pub status: FragmentStatus,
    /// Bytes baixados para este fragmento.
    pub downloaded_bytes: u64,
    /// Checksum opcional do fragmento baixado (ex: BLAKE3 ou MD5).
    pub checksum: Option<String>,
    /// Timestamp UTC de atualização em ISO-8601.
    pub updated_at: String,
}

impl FragmentCheckpoint {
    /// Cria um novo `FragmentCheckpoint`.
    pub fn new(
        id: impl Into<String>,
        job_id: JobId,
        sequence: u32,
        status: FragmentStatus,
    ) -> Self {
        Self {
            id: id.into(),
            job_id,
            sequence,
            status,
            downloaded_bytes: 0,
            checksum: None,
            updated_at: String::new(),
        }
    }

    /// Define a quantidade de bytes baixados.
    pub fn with_downloaded_bytes(mut self, bytes: u64) -> Self {
        self.downloaded_bytes = bytes;
        self
    }

    /// Define o checksum do fragmento.
    pub fn with_checksum(mut self, checksum: impl Into<String>) -> Self {
        self.checksum = Some(checksum.into());
        self
    }

    /// Define o timestamp de atualização.
    pub fn with_updated_at(mut self, updated_at: impl Into<String>) -> Self {
        self.updated_at = updated_at.into();
        self
    }
}

/// Registro de transição de estado efetuada em um Job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobTransition {
    /// Identificador do Job transicionado.
    pub job_id: JobId,
    /// Estado de origem.
    pub from_state: JobState,
    /// Estado de destino.
    pub to_state: JobState,
    /// Mensagem ou motivo associado à transição, se houver.
    pub reason: Option<String>,
}

impl JobTransition {
    /// Cria um novo `JobTransition`.
    pub fn new(job_id: JobId, from_state: JobState, to_state: JobState) -> Self {
        Self {
            job_id,
            from_state,
            to_state,
            reason: None,
        }
    }

    /// Anexa uma mensagem explicativa à transição.
    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }
}

/// Configuração de política de aging para ajuste de prioridade temporal na fila de jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgingPolicy {
    /// Quantidade de segundos de permanência na fila necessários para aumentar a prioridade efetiva em +1.
    /// Se `0`, a política de aging está desabilitada.
    pub seconds_per_priority_boost: u64,
    /// Teto máximo (limite superior) do bônus de prioridade acumulado via aging.
    pub max_priority_boost: i32,
}

impl Default for AgingPolicy {
    fn default() -> Self {
        Self {
            seconds_per_priority_boost: 60,
            max_priority_boost: 10,
        }
    }
}

impl AgingPolicy {
    /// Cria uma nova política de aging com os parâmetros informados.
    pub fn new(seconds_per_priority_boost: u64, max_priority_boost: i32) -> Self {
        Self {
            seconds_per_priority_boost,
            max_priority_boost: max_priority_boost.max(0),
        }
    }

    /// Cria uma política de aging desabilitada.
    pub fn disabled() -> Self {
        Self {
            seconds_per_priority_boost: 0,
            max_priority_boost: 0,
        }
    }

    /// Retorna `true` se o aging estiver ativo.
    pub fn is_enabled(&self) -> bool {
        self.seconds_per_priority_boost > 0 && self.max_priority_boost > 0
    }

    /// Calcula a prioridade efetiva de um job com base no seu tempo de criação e horário atual.
    pub fn calculate_effective_priority(
        &self,
        base_priority: i32,
        created_at_secs: u64,
        now_secs: u64,
    ) -> i32 {
        if !self.is_enabled() || now_secs <= created_at_secs {
            return base_priority;
        }

        let age_secs = now_secs - created_at_secs;
        let boost = (age_secs / self.seconds_per_priority_boost) as i32;
        let clamped_boost = boost.min(self.max_priority_boost);
        base_priority.saturating_add(clamped_boost)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const ALL_STATES: [JobState; 14] = [
        JobState::Queued,
        JobState::Resolving,
        JobState::Planned,
        JobState::Waiting,
        JobState::Downloading,
        JobState::Verifying,
        JobState::PostProcessing,
        JobState::Committing,
        JobState::Completed,
        JobState::Paused,
        JobState::RetryWait,
        JobState::Cancelled,
        JobState::Failed,
        JobState::Blocked,
    ];

    #[test]
    fn test_job_state_classification() {
        assert!(JobState::Queued.is_active());
        assert!(JobState::Downloading.is_active());
        assert!(JobState::Committing.is_active());
        assert!(!JobState::Completed.is_active());
        assert!(!JobState::Paused.is_active());

        assert!(JobState::Completed.is_terminal());
        assert!(JobState::Cancelled.is_terminal());
        assert!(JobState::Failed.is_terminal());
        assert!(JobState::Blocked.is_terminal());
        assert!(!JobState::Downloading.is_terminal());

        assert!(JobState::Paused.is_paused());
        assert!(JobState::RetryWait.is_retry_wait());
    }

    #[test]
    fn test_linear_happy_path_transitions() {
        let plan_id = PlanId::new();
        let mut job = Job::new(plan_id);

        assert_eq!(job.state, JobState::Queued);
        job.transition_to(JobState::Resolving).unwrap();
        assert_eq!(job.state, JobState::Resolving);
        job.transition_to(JobState::Planned).unwrap();
        assert_eq!(job.state, JobState::Planned);
        job.transition_to(JobState::Waiting).unwrap();
        assert_eq!(job.state, JobState::Waiting);
        job.transition_to(JobState::Downloading).unwrap();
        assert_eq!(job.state, JobState::Downloading);
        job.transition_to(JobState::Verifying).unwrap();
        assert_eq!(job.state, JobState::Verifying);
        job.transition_to(JobState::PostProcessing).unwrap();
        assert_eq!(job.state, JobState::PostProcessing);
        job.transition_to(JobState::Committing).unwrap();
        assert_eq!(job.state, JobState::Committing);
        job.transition_to(JobState::Completed).unwrap();
        assert_eq!(job.state, JobState::Completed);
    }

    #[test]
    fn test_active_states_can_interrupt() {
        let active_states = [
            JobState::Queued,
            JobState::Resolving,
            JobState::Planned,
            JobState::Waiting,
            JobState::Downloading,
            JobState::Verifying,
            JobState::PostProcessing,
            JobState::Committing,
        ];

        let interrupt_targets = [
            JobState::Paused,
            JobState::RetryWait,
            JobState::Cancelled,
            JobState::Failed,
            JobState::Blocked,
        ];

        for &from in &active_states {
            for &to in &interrupt_targets {
                assert!(
                    from.can_transition_to(to),
                    "Estado ativo '{from}' deveria poder transitar para '{to}'"
                );
            }
        }
    }

    #[test]
    fn test_full_state_transition_matrix_coverage() {
        let plan_id = PlanId::new();

        for &from in &ALL_STATES {
            for &to in &ALL_STATES {
                let mut job = Job::new(plan_id);
                job.state = from;

                let allowed = from.can_transition_to(to);
                let result = job.transition_to(to);

                if allowed {
                    assert!(
                        result.is_ok(),
                        "Transição de '{from}' para '{to}' deveria ser permitida"
                    );
                    assert_eq!(job.state, to);
                } else {
                    assert!(
                        result.is_err(),
                        "Transição de '{from}' para '{to}' deveria falhar"
                    );
                    assert_eq!(job.state, from);
                    assert_eq!(
                        result.unwrap_err().code.as_str(),
                        "INVALID_JOB_STATE_TRANSITION"
                    );
                }
            }
        }
    }

    #[test]
    fn test_job_serde_roundtrip() {
        let plan_id = PlanId::new();
        let job = Job::new(plan_id);

        let json = serde_json::to_string(&job).expect("Deve serializar Job");
        let deserialized: Job = serde_json::from_str(&json).expect("Deve deserializar Job");

        assert_eq!(job, deserialized);
    }

    #[test]
    fn test_aging_policy_effective_priority_calculation() {
        let policy = AgingPolicy::new(60, 5); // +1 prioridade a cada 60s, teto max 5

        let base_priority = 0;
        let created_at = 1000;

        // Sem tempo transcorrido
        assert_eq!(
            policy.calculate_effective_priority(base_priority, created_at, 1000),
            0
        );

        // 30s de esperas (menos de 60s) -> 0 boost
        assert_eq!(
            policy.calculate_effective_priority(base_priority, created_at, 1030),
            0
        );

        // 60s de espera -> +1 boost
        assert_eq!(
            policy.calculate_effective_priority(base_priority, created_at, 1060),
            1
        );

        // 180s de espera -> +3 boost
        assert_eq!(
            policy.calculate_effective_priority(base_priority, created_at, 1180),
            3
        );

        // 600s (10 min) -> boost limitado pelo teto max (5)
        assert_eq!(
            policy.calculate_effective_priority(base_priority, created_at, 1600),
            5
        );

        // Política desabilitada
        let disabled = AgingPolicy::disabled();
        assert_eq!(
            disabled.calculate_effective_priority(base_priority, created_at, 1600),
            0
        );
    }
}
