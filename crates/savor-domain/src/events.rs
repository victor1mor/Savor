//! Eventos públicos de domínio e rastreamento de sequência por Job.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt;

use crate::errors::{ErrorCategory, SavorError, SavorResult};
use crate::ids::{ArtifactId, EventId, JobId, PlanId, RequestId};
use crate::job::JobState;

/// Versão padrão do schema de eventos do Savor.
pub const DEFAULT_EVENT_SCHEMA_VERSION: u32 = 1;

/// Payload com os dados específicos de cada tipo de evento de domínio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DomainEventPayload {
    /// Solicitação de download aceita pelo sistema.
    RequestAccepted {
        request_id: RequestId,
        canonical_url: String,
    },
    /// Metadados e recursos resolvidos pelo extrator.
    ResourceResolved {
        request_id: RequestId,
        platform: String,
        content_id: String,
        title: Option<String>,
    },
    /// Plano de download estruturado para o request.
    PlanCreated {
        plan_id: PlanId,
        request_id: RequestId,
    },
    /// Transição de estado de um Job.
    JobStateChanged {
        job_id: JobId,
        previous_state: JobState,
        new_state: JobState,
    },
    /// Progresso da transferência de mídia/dados.
    TransferProgressed {
        job_id: JobId,
        bytes_downloaded: u64,
        total_bytes: Option<u64>,
        speed_bps: Option<u64>,
        eta_seconds: Option<u64>,
        fragment_index: Option<u32>,
        total_fragments: Option<u32>,
        attempt: u32,
    },
    /// Artefato verificado com sucesso (checksum/BLAKE3).
    ArtifactVerified {
        job_id: JobId,
        artifact_id: ArtifactId,
        blake3_digest: String,
    },
    /// Operação de pós-processamento iniciada.
    PostProcessStarted { job_id: JobId, operation: String },
    /// Operação de pós-processamento concluída.
    PostProcessFinished { job_id: JobId, operation: String },
    /// Job concluído com sucesso.
    JobCompleted {
        job_id: JobId,
        artifact_ids: Vec<ArtifactId>,
    },
    /// Job falhou durante o processamento.
    JobFailed {
        job_id: JobId,
        error_code: String,
        message: String,
    },
    /// Job foi bloqueado (DRM, auth, política, etc).
    JobBlocked { job_id: JobId, reason: String },
}

impl DomainEventPayload {
    /// Retorna o `JobId` associado ao payload, se houver.
    pub fn job_id(&self) -> Option<JobId> {
        match self {
            Self::JobStateChanged { job_id, .. }
            | Self::TransferProgressed { job_id, .. }
            | Self::ArtifactVerified { job_id, .. }
            | Self::PostProcessStarted { job_id, .. }
            | Self::PostProcessFinished { job_id, .. }
            | Self::JobCompleted { job_id, .. }
            | Self::JobFailed { job_id, .. }
            | Self::JobBlocked { job_id, .. } => Some(*job_id),
            Self::RequestAccepted { .. }
            | Self::ResourceResolved { .. }
            | Self::PlanCreated { .. } => None,
        }
    }

    /// Retorna o nome do tipo de evento em snake_case.
    pub fn event_type(&self) -> &'static str {
        match self {
            Self::RequestAccepted { .. } => "request_accepted",
            Self::ResourceResolved { .. } => "resource_resolved",
            Self::PlanCreated { .. } => "plan_created",
            Self::JobStateChanged { .. } => "job_state_changed",
            Self::TransferProgressed { .. } => "transfer_progressed",
            Self::ArtifactVerified { .. } => "artifact_verified",
            Self::PostProcessStarted { .. } => "post_process_started",
            Self::PostProcessFinished { .. } => "post_process_finished",
            Self::JobCompleted { .. } => "job_completed",
            Self::JobFailed { .. } => "job_failed",
            Self::JobBlocked { .. } => "job_blocked",
        }
    }
}

/// Evento público de domínio do Savor com metadados de ordenação e identificação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavorEvent {
    /// Identificador único do evento.
    pub event_id: EventId,
    /// Identificador do Job associado (opcional para eventos de nível de Request/Plan).
    pub job_id: Option<JobId>,
    /// Número de sequência estritamente monotônico por Job (iniciando em 1).
    pub sequence_number: u64,
    /// Timestamp ISO 8601 / RFC 3339 da ocorrência.
    pub timestamp: String,
    /// Versão do schema de serialização.
    pub schema_version: u32,
    /// Conteúdo/payload do evento.
    pub payload: DomainEventPayload,
}

impl SavorEvent {
    /// Cria uma nova instância de evento público de domínio.
    pub fn new(
        job_id: Option<JobId>,
        sequence_number: u64,
        timestamp: impl Into<String>,
        payload: DomainEventPayload,
    ) -> Self {
        Self {
            event_id: EventId::new(),
            job_id,
            sequence_number,
            timestamp: timestamp.into(),
            schema_version: DEFAULT_EVENT_SCHEMA_VERSION,
            payload,
        }
    }

    /// Cria um novo evento explicitamente associado a um Job.
    pub fn for_job(
        job_id: JobId,
        sequence_number: u64,
        timestamp: impl Into<String>,
        payload: DomainEventPayload,
    ) -> Self {
        Self::new(Some(job_id), sequence_number, timestamp, payload)
    }

    /// Valida as invariantes do evento (consistência de IDs, timestamp e sequência).
    pub fn validate(&self) -> SavorResult<()> {
        if self.timestamp.trim().is_empty() {
            return Err(SavorError::new(
                "INVALID_EVENT",
                ErrorCategory::Input,
                "Evento não pode conter timestamp vazio",
            ));
        }

        if self.schema_version == 0 {
            return Err(SavorError::new(
                "INVALID_EVENT",
                ErrorCategory::Input,
                "Versão de schema do evento deve ser superior a zero",
            ));
        }

        if let Some(payload_job_id) = self.payload.job_id() {
            if self.job_id != Some(payload_job_id) {
                return Err(SavorError::new(
                    "INVALID_EVENT",
                    ErrorCategory::Input,
                    format!(
                        "Inconsistência de JobId no evento: event.job_id={:?}, payload.job_id={:?}",
                        self.job_id, payload_job_id
                    ),
                ));
            }
        }

        if self.job_id.is_some() && self.sequence_number == 0 {
            return Err(SavorError::new(
                "INVALID_EVENT",
                ErrorCategory::Input,
                "Número de sequência para evento de Job deve ser maior que zero",
            ));
        }

        Ok(())
    }
}

impl PartialOrd for SavorEvent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SavorEvent {
    fn cmp(&self, other: &Self) -> Ordering {
        // Ordenação primária pelo número de sequência do job, secundária pelo timestamp
        self.sequence_number
            .cmp(&other.sequence_number)
            .then_with(|| self.timestamp.cmp(&other.timestamp))
            .then_with(|| self.event_id.cmp(&other.event_id))
    }
}

impl fmt::Display for SavorEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Event[{}] (Job: {:?}, Seq: {})",
            self.event_id, self.job_id, self.sequence_number
        )
    }
}

/// Gerenciador de sequência monotônica de eventos por Job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobEventSequencer {
    job_id: JobId,
    last_sequence: u64,
}

impl JobEventSequencer {
    /// Inicializa um novo sequenciador para um `JobId` a partir da sequência 0.
    pub fn new(job_id: JobId) -> Self {
        Self {
            job_id,
            last_sequence: 0,
        }
    }

    /// Inicializa o sequenciador com uma sequência pré-existente (ex: vinda do banco).
    pub fn from_last_sequence(job_id: JobId, last_sequence: u64) -> Self {
        Self {
            job_id,
            last_sequence,
        }
    }

    /// Retorna o `JobId` controlado.
    pub fn job_id(&self) -> JobId {
        self.job_id
    }

    /// Retorna o último número de sequência gerado.
    pub fn last_sequence(&self) -> u64 {
        self.last_sequence
    }

    /// Gera o próximo número de sequência e cria o `SavorEvent` validado.
    pub fn next_event(
        &mut self,
        timestamp: impl Into<String>,
        payload: DomainEventPayload,
    ) -> SavorResult<SavorEvent> {
        self.last_sequence += 1;
        let event = SavorEvent::for_job(self.job_id, self.last_sequence, timestamp, payload);
        event.validate()?;
        Ok(event)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn test_event_serialization_stability() {
        let job_id = JobId::new();
        let event = SavorEvent::for_job(
            job_id,
            1,
            "2026-07-21T21:00:00Z",
            DomainEventPayload::JobStateChanged {
                job_id,
                previous_state: JobState::Queued,
                new_state: JobState::Downloading,
            },
        );

        let json = serde_json::to_string_pretty(&event).expect("Falha ao serializar evento");
        assert!(json.contains("\"sequence_number\": 1"));
        assert!(json.contains("\"schema_version\": 1"));
        assert!(json.contains("\"type\": \"job_state_changed\""));

        let deserialized: SavorEvent =
            serde_json::from_str(&json).expect("Falha ao deserializar evento");
        assert_eq!(event, deserialized);
    }

    #[test]
    fn test_sequencer_monotonicity() {
        let job_id = JobId::new();
        let mut sequencer = JobEventSequencer::new(job_id);

        let e1 = sequencer
            .next_event(
                "2026-07-21T21:00:01Z",
                DomainEventPayload::JobStateChanged {
                    job_id,
                    previous_state: JobState::Queued,
                    new_state: JobState::Downloading,
                },
            )
            .unwrap();

        let e2 = sequencer
            .next_event(
                "2026-07-21T21:00:02Z",
                DomainEventPayload::TransferProgressed {
                    job_id,
                    bytes_downloaded: 1024,
                    total_bytes: Some(4096),
                    speed_bps: Some(512),
                    eta_seconds: Some(6),
                    fragment_index: None,
                    total_fragments: None,
                    attempt: 1,
                },
            )
            .unwrap();

        assert_eq!(e1.sequence_number, 1);
        assert_eq!(e2.sequence_number, 2);
        assert!(e1 < e2);
    }

    #[test]
    fn test_event_validation() {
        let job_id = JobId::new();
        let other_job_id = JobId::new();

        // Mismatch de JobId no payload vs struct
        let invalid_event = SavorEvent::new(
            Some(job_id),
            1,
            "2026-07-21T21:00:00Z",
            DomainEventPayload::JobStateChanged {
                job_id: other_job_id,
                previous_state: JobState::Queued,
                new_state: JobState::Downloading,
            },
        );
        assert!(invalid_event.validate().is_err());

        // Timestamp vazio
        let empty_time_event = SavorEvent::for_job(
            job_id,
            1,
            "",
            DomainEventPayload::JobStateChanged {
                job_id,
                previous_state: JobState::Queued,
                new_state: JobState::Downloading,
            },
        );
        assert!(empty_time_event.validate().is_err());
    }
}
