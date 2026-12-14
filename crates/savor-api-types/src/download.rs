//! DTOs do recurso de downloads.

use serde::{Deserialize, Serialize};

/// Corpo de criação de um download via `POST /v1/downloads`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateDownloadRequest {
    /// Uma ou mais URLs a baixar. Pelo menos uma é obrigatória.
    pub urls: Vec<String>,
    /// Política de seleção de formato opcional (ex: `"best"`, `"worst"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Diretório de saída opcional; quando ausente, usa o base da configuração.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_dir: Option<String>,
    /// Concorrência de downloads solicitada (opcional).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concurrency: Option<u32>,
}

impl CreateDownloadRequest {
    /// Valida as invariantes do DTO, retornando o primeiro erro com mensagem estável.
    pub fn validate(&self) -> Result<(), String> {
        if self.urls.is_empty() {
            return Err("pelo menos uma URL é obrigatória".to_string());
        }
        if self.urls.len() > 64 {
            return Err("no máximo 64 URLs por requisição".to_string());
        }
        for url in &self.urls {
            let trimmed = url.trim();
            if trimmed.is_empty() {
                return Err("URL não pode ser vazia".to_string());
            }
            if !is_http_url(trimmed) {
                return Err(format!("URL inválida (esperado http/https): '{trimmed}'"));
            }
        }
        if let Some(format) = &self.format {
            if format.trim().is_empty() {
                return Err("format não pode ser vazio".to_string());
            }
        }
        Ok(())
    }

    /// Retorna o primeiro parâmetro com nome de URL para apresentação.
    pub fn primary_url(&self) -> &str {
        self.urls.first().map(String::as_str).unwrap_or_default()
    }
}

fn is_http_url(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Visão detalhada de um download (`GET /v1/downloads/{id}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub struct DownloadDetailView {
    /// Identificador do job (estável após criação).
    pub id: String,
    /// Identificador do request pai.
    pub request_id: String,
    /// Identificador do plano associado ao job.
    pub plan_id: String,
    /// Url primária do download.
    pub url: String,
    /// Estados de máquina de estados ex: `queued`, `downloading`, `completed`.
    pub status: String,
    /// Prioridade na fila.
    pub priority: i32,
    /// Contagem de tentativas já realizadas.
    pub retry_count: u32,
    /// Mensagem de erro/block, se houver.
    pub error_message: Option<String>,
    /// Timestamps ISO-8601.
    pub created_at: String,
    pub updated_at: String,
}

/// Resposta do `POST /v1/downloads` (202 Accepted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CreateDownloadResponse {
    /// Identificador do request aceito.
    pub request_id: String,
    /// Lista de jobs/estados aceitos (um por URL).
    pub downloads: Vec<DownloadView>,
}

/// Visão curta de um download criado (por URL).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DownloadView {
    pub id: String,
    pub url: String,
    pub status: String,
}

/// Lista de downloads paginada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DownloadListResponse {
    pub downloads: Vec<DownloadView>,
    pub total: u64,
    pub limit: u32,
    pub offset: u32,
}

/// Resultado de uma ação de controle (pause/resume/cancel/retry).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct JobActionResponse {
    pub id: String,
    pub ok: bool,
    /// Estado resultante (se aplicável).
    pub status: String,
}

/// Tipos de erro retornados pela API de downloads (stable codes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, utoipa::ToSchema)]
pub enum DownloadErrorKind {
    InvalidBody,
    InvalidUrl,
    OutputPathDenied,
    NotFound,
    Conflict,
    TooLarge,
}

impl DownloadErrorKind {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidBody => "INVALID_BODY",
            Self::InvalidUrl => "INVALID_URL",
            Self::OutputPathDenied => "OUTPUT_PATH_DENIED",
            Self::NotFound => "NOT_FOUND",
            Self::Conflict => "CONFLICT",
            Self::TooLarge => "PAYLOAD_TOO_LARGE",
        }
    }
}
