#![deny(unsafe_code)]

//! Motores de download (HTTP, HLS, DASH) e controle de retomada.

use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use savor_domain::errors::DownloadError;
use savor_domain::formats::MediaFormat;
use savor_domain::ids::ArtifactId;
use savor_domain::media::Protocol;
use savor_domain::plan::PlannedArtifact;
use savor_net::http_client::HttpRequest;

pub mod aes128;
pub mod cancellation;
pub mod commit;
pub mod dash;
pub mod hls;
pub mod http;
pub mod identity;
pub mod pause;
mod retry;
pub mod staging;

pub use cancellation::{CancelMode, CancellationToken};
pub use commit::{
    AtomicCommitter, CommitJournalEntry, CommitState, ReconciliationOutcome, ReconciliationReport,
};
pub use dash::DashDownloader;
pub use hls::{FragmentStore, HlsDownloader, InMemoryFragmentStore};
pub use http::HttpDownloader;
pub use identity::RemoteIdentity;
pub use pause::PauseToken;
pub use retry::default_policy as default_retry_policy;
pub use staging::StagingArea;

use savor_domain::ids::JobId;

/// Contexto de execução e transferência de um artefato.
#[derive(Debug, Clone)]
pub struct TransferContext<'a> {
    /// Diretório temporário de staging onde os fragmentos/download serão salvos.
    pub temp_dir: PathBuf,
    /// Diretório final de destino.
    pub destination_dir: PathBuf,
    /// User-Agent customizado para requisições HTTP.
    pub user_agent: Option<&'a str>,
    /// Tamanho do buffer de leitura/escrita em bytes.
    pub buffer_size_bytes: Option<usize>,
    /// Identidade remota obtida previamente (se houver tentativa anterior).
    pub previous_identity: Option<RemoteIdentity>,
    /// Token de pausa cooperativa opcional.
    pub pause_token: Option<PauseToken>,
    /// Token de cancelamento cooperativo opcional.
    pub cancellation_token: Option<CancellationToken>,
}

impl TransferContext<'_> {
    /// Cria um novo `TransferContext`.
    pub fn new(temp_dir: impl Into<PathBuf>, destination_dir: impl Into<PathBuf>) -> Self {
        Self {
            temp_dir: temp_dir.into(),
            destination_dir: destination_dir.into(),
            user_agent: None,
            buffer_size_bytes: None,
            previous_identity: None,
            pause_token: None,
            cancellation_token: None,
        }
    }

    /// Configura a identidade remota de uma execução anterior para verificação de compatibilidade.
    pub fn with_previous_identity(mut self, identity: RemoteIdentity) -> Self {
        self.previous_identity = Some(identity);
        self
    }

    /// Configura um token de pausa cooperativo.
    pub fn with_pause_token(mut self, pause_token: PauseToken) -> Self {
        self.pause_token = Some(pause_token);
        self
    }

    /// Configura um token de cancelamento cooperativo.
    pub fn with_cancellation_token(mut self, cancellation_token: CancellationToken) -> Self {
        self.cancellation_token = Some(cancellation_token);
        self
    }

    /// Retorna a `StagingArea` isolada do job especificado no diretório `temp_dir`.
    pub fn staging_area(&self, job_id: JobId) -> StagingArea {
        StagingArea::new(&self.temp_dir, job_id)
    }
}

/// Relatório com resultado detalhado da transferência de um artefato.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferReport {
    /// Identificador do artefato transferido.
    pub artifact_id: ArtifactId,
    /// Total de bytes efetivamente baixados e gravados.
    pub bytes_transferred: u64,
    /// Tempo total decorrido na transferência.
    pub elapsed: Duration,
    /// Hash BLAKE3 opcional calculado durante o streaming do download.
    pub checksum_blake3: Option<String>,
    /// Identidade remota do recurso obtida via HTTP.
    pub remote_identity: Option<RemoteIdentity>,
}

impl TransferReport {
    /// Cria um novo `TransferReport`.
    pub fn new(artifact_id: ArtifactId, bytes_transferred: u64, elapsed: Duration) -> Self {
        Self {
            artifact_id,
            bytes_transferred,
            elapsed,
            checksum_blake3: None,
            remote_identity: None,
        }
    }

    /// Adiciona o hash BLAKE3 do artefato finalizado.
    pub fn with_checksum(mut self, checksum: impl Into<String>) -> Self {
        self.checksum_blake3 = Some(checksum.into());
        self
    }

    /// Adiciona a identidade remota do recurso ao relatório.
    pub fn with_remote_identity(mut self, identity: RemoteIdentity) -> Self {
        self.remote_identity = Some(identity);
        self
    }
}

/// Contrato público soberano para motores de download do Savor.
#[async_trait]
pub trait Downloader: Send + Sync {
    /// Indica se este motor suporta o protocolo especificado.
    fn supports(&self, protocol: Protocol) -> bool;

    /// Realiza a transferência streaming do artefato planejado.
    async fn transfer(
        &self,
        ctx: TransferContext<'_>,
        artifact: PlannedArtifact,
    ) -> Result<TransferReport, DownloadError>;
}

/// Aplica `MediaFormat.http_headers` a uma requisição HTTP, restringindo `Cookie` e `Authorization`
/// estritamente ao mesmo host do formato original. Quando `http_headers` for `None` ou vazio,
/// devolve a requisição intacta.
pub(crate) fn apply_format_headers(
    mut req: HttpRequest,
    target_url: &str,
    format: &MediaFormat,
) -> HttpRequest {
    let Some(headers) = format.http_headers.as_ref().filter(|h| !h.is_empty()) else {
        return req;
    };

    let target_host = url::Url::parse(target_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()));
    let format_host = format
        .url
        .as_ref()
        .and_then(|u| url::Url::parse(u.as_str()).ok())
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()));
    let same_host = matches!((target_host, format_host), (Some(a), Some(b)) if a == b);

    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        if lower == "range" || lower == "host" {
            continue;
        }
        if matches!(
            lower.as_str(),
            "cookie" | "authorization" | "proxy-authorization"
        ) && !same_host
        {
            continue;
        }
        req = req.with_header(name.clone(), value.clone());
    }

    req
}
