#![deny(unsafe_code)]

//! DTOs e tipos públicos de API para integração CLI, Daemon e bindings.
//!
//! Os DTOs são independentes do domínio interno: usam somente tipos simples
//! serializáveis e possuem validação própria, permitindo contrato estável v1.

pub mod download;
pub mod error;
pub mod event;
pub mod meta;

pub use download::{
    CreateDownloadRequest, CreateDownloadResponse, DownloadDetailView, DownloadListResponse,
    DownloadView,
};
pub use error::{ApiErrorBody, ErrorDetail};
pub use event::{EventEnvelope, EventStreamHello, LastEventCursor};
pub use meta::{ExtractorView, HealthResponse, VersionResponse};

/// Versão do schema da API pública (prefixo `/v1`).
pub const API_VERSION: &str = "1";

/// Versão da API para respostas.
pub const API_VERSION_STRING: &str = "v1";

/// Versão do formato das saídas `--json` da CLI.
///
/// Primeiro congelamento: 02/12/2026 (S0195). Vai no campo `schema_version`
/// de toda saída `--json` que é um objeto. As saídas que são uma lista crua
/// (`queue list`, `extractor list`, `formats`, `auth list`) não têm versão
/// em v1; envolvê-las em `{schema_version, data}` seria a v2 (quebra quem lê).
pub const CLI_JSON_SCHEMA_VERSION: u32 = 1;

/// Corpo máximo padrão de requisição aceito pela API (16 MiB).
pub const DEFAULT_MAX_BODY_BYTES: u64 = 16 * 1024 * 1024;

/// Porta padrão do daemon HTTP.
pub const DEFAULT_DAEMON_PORT: u16 = 7290;
