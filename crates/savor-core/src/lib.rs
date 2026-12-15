#![deny(unsafe_code)]

//! Casos de uso, orquestração e fachada pública do Savor.

pub use savor_domain::errors;
pub use savor_domain::errors::{SavorError, SavorResult};

/// Contratos públicos soberanos do core (Ports).
pub mod traits {
    pub use savor_download::{Downloader, TransferContext, TransferReport};
    pub use savor_extractor_sdk::{
        ExtractContext, Extractor, ExtractorDescriptor, MatchScore, RefreshRequest, RefreshedMedia,
    };
    pub use savor_js::{JavaScriptRuntime, JsRequest, JsValue};
    pub use savor_media::{MediaBackend, MediaOperation, MediaOutput, MediaProbe};
    pub use savor_storage::{
        ArchiveRepository, HashRepository, JobRepository, OutboxRepository, PlanRepository,
        RequestRepository, ResourceRepository,
    };
}

pub use traits::*;

/// Adaptadores de armazenamento reexportados pela fachada.
///
/// CLI e daemon acessam o SQLite **somente** através do core, mantendo a
/// regra de arquitetura "boundaries nunca dependem de savor-storage direto".
pub mod storage {
    pub use savor_storage::{DaemonEventRepository, OutboxRepository, SqliteStorage};
}

/// Utilitários de observabilidade e tracing correlacionado.
pub mod observability {
    pub use savor_domain::observability::*;
}

/// Módulo de diagnóstico (`savor doctor`) e geração de bundles sanitizados.
pub mod doctor;
mod onedrive;

/// Pipeline orquestrador de download direto.
pub mod pipeline;
pub use pipeline::DirectDownloadPipeline;
pub mod execution;
pub use execution::{
    prepare_download, prepare_plan_for_resource, resolve_resource, DownloadProcessor,
};

pub mod cleanup;
pub mod format_selection;
pub mod metadata;
/// Agendador e trabalhadores internos (workers).
pub mod scheduler;
pub use cleanup::*;
pub use format_selection::*;
pub use metadata::*;
pub use scheduler::*;
