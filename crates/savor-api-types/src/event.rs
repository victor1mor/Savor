//! DTOs do streaming de eventos (SSE) da API v1.

use serde::{Deserialize, Serialize};

/// Evento de domínio serializado de forma estável para o SSE.
///
/// Os campos espelham `SavorEvent` do domínio, porém sem dependência de crate:
/// identifiers viram strings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EventEnvelope {
    /// Identificador do evento (UUID v4 em texto).
    pub event_id: String,
    /// Job associado (opcional para eventos de request/plan).
    pub job_id: Option<String>,
    /// Sequência monotônica por job.
    pub sequence_number: u64,
    /// Timestamp ISO 8601.
    pub timestamp: String,
    /// Versão do schema de serialização.
    pub schema_version: u32,
    /// Tipo do payload (snake_case, ex: `job_state_changed`).
    #[serde(rename = "type")]
    pub event_type: String,
    /// Payload do evento (JSON opaco, estável por versão de schema).
    #[schema(value_type = Object)]
    pub payload: serde_json::Value,
}

/// Cursor global do log de eventos do daemon.
///
/// O `Last-Event-ID` do SSE usa `last_seq`: cada evento publicado recebe um
/// seq global monotônico persistido, permitindo replay sem perda na reconexão.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct LastEventCursor {
    /// Próximo evento a emitir (sequência global).
    pub last_seq: u64,
}

/// Mensagem de saudação inicial de `/v1/events`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EventStreamHello {
    pub api_version: String,
    pub last_seq: u64,
}
