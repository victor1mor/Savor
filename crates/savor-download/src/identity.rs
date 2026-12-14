#![deny(unsafe_code)]

//! Modelo e utilitários para identidade remota de recursos HTTP.

use serde::{Deserialize, Serialize};

use savor_domain::ids::JobId;
use savor_domain::job::JobCheckpoint;
use savor_net::http_client::HttpHeaders;

/// Identidade remota de um recurso HTTP (obtida via HEAD ou GET headers).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RemoteIdentity {
    /// Tamanho do conteúdo retornado no cabeçalho Content-Length, se presente.
    pub content_length: Option<u64>,
    /// Tag de entidade (ETag) HTTP enviada pelo servidor.
    pub etag: Option<String>,
    /// Timestamp/String de última modificação HTTP (Last-Modified).
    pub last_modified: Option<String>,
    /// Indica se o servidor aceita requisições por intervalo de bytes (Accept-Ranges: bytes).
    pub accept_ranges: bool,
}

impl RemoteIdentity {
    /// Cria uma nova instância vazia de `RemoteIdentity`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Extrai a identidade remota dos cabeçalhos HTTP de resposta.
    pub fn from_headers(headers: &HttpHeaders) -> Self {
        let content_length = Self::parse_content_range_total(headers).or_else(|| {
            headers
                .get("content-length")
                .and_then(|val| val.trim().parse::<u64>().ok())
        });

        let etag = headers
            .get("etag")
            .map(|val| val.trim().to_string())
            .filter(|s| !s.is_empty());

        let last_modified = headers
            .get("last-modified")
            .map(|val| val.trim().to_string())
            .filter(|s| !s.is_empty());

        let accept_ranges = headers
            .get("accept-ranges")
            .map(|val| val.to_ascii_lowercase().contains("bytes"))
            .unwrap_or(false);

        Self {
            content_length,
            etag,
            last_modified,
            accept_ranges,
        }
    }

    /// Extrai o tamanho total do recurso a partir do cabeçalho `Content-Range` (ex: `bytes 0-499/1000`).
    pub fn parse_content_range_total(headers: &HttpHeaders) -> Option<u64> {
        let val = headers.get("content-range")?;
        let slash_pos = val.find('/')?;
        let total_str = val[slash_pos + 1..].trim();
        total_str.parse::<u64>().ok()
    }

    /// Retorna `true` se pelo menos algum atributo de identidade (ETag, Last-Modified ou Content-Length) estiver presente.
    pub fn has_identity(&self) -> bool {
        self.etag.is_some() || self.last_modified.is_some() || self.content_length.is_some()
    }

    /// Verifica se esta identidade remota é compatível com outra obtida anteriormente.
    /// Retorna `false` se houver incompatibilidade explícita de `etag`, `last_modified` ou `content_length`.
    pub fn is_compatible_with(&self, other: &RemoteIdentity) -> bool {
        if let (Some(ref e1), Some(ref e2)) = (&self.etag, &other.etag) {
            if e1 != e2 {
                return false;
            }
        }
        if let (Some(ref lm1), Some(ref lm2)) = (&self.last_modified, &other.last_modified) {
            if lm1 != lm2 {
                return false;
            }
        }
        if let (Some(len1), Some(len2)) = (self.content_length, other.content_length) {
            if len1 != len2 {
                return false;
            }
        }
        true
    }

    /// Converte a identidade remota em um `JobCheckpoint` para o job especificado.
    pub fn to_job_checkpoint(&self, job_id: JobId, bytes_downloaded: u64) -> JobCheckpoint {
        let mut cp = JobCheckpoint::new(job_id, bytes_downloaded);

        if let Some(total) = self.content_length {
            cp = cp.with_total_bytes(total);
        }
        if let Some(ref e) = self.etag {
            cp = cp.with_etag(e);
        }
        if let Some(ref lm) = self.last_modified {
            cp = cp.with_last_modified(lm);
        }

        cp
    }
}
