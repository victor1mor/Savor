#![deny(unsafe_code)]

//! SDK e contratos estáveis para desenvolvimento de extractors do Savor.

pub mod builder;
pub mod cache;
pub mod context;
pub mod pagination;
pub mod registry;

use std::collections::HashMap;
use std::time::SystemTime;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use savor_domain::errors::ExtractError;
use savor_domain::identifiers::ExtractorId;
use savor_domain::resource::{ResolvedResource, ResourceIdentity};
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};

pub use builder::ResolvedResourceBuilder;
pub use cache::ExtractorCache;
pub use context::{
    ExtractContext, ExtractorClock, ExtractorCookieStore, ExtractorHttpClient,
    ExtractorHttpRequest, ExtractorHttpResponse, ExtractorJsSandbox,
};
pub use pagination::PageCursor;
pub use registry::ExtractorRegistry;

/// Pontuação de compatibilidade de uma URL com um Extractor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum MatchScore {
    /// A URL não corresponde a este extractor.
    None,
    /// Correspondência fraca (ex: regex genérica ou fallback).
    Low(u32),
    /// Correspondência forte (ex: host exato correspondente).
    High(u32),
    /// Correspondência exata/exclusiva (ex: URL canônica específica do site).
    Exact(u32),
}

impl MatchScore {
    /// Retorna `true` se a pontuação for maior que `None`.
    pub fn is_match(&self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Descritor com metadados e capacidades de um Extractor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractorDescriptor {
    /// Identificador único do extractor.
    pub id: ExtractorId,
    /// Nome legível do extractor.
    pub name: String,
    /// Versão semântica do extractor.
    pub version: String,
    /// Lista de HostKeys suportados por este extractor.
    pub supported_hosts: Vec<HostKey>,
}

impl ExtractorDescriptor {
    /// Cria um novo descritor de extractor.
    pub fn new(
        id: ExtractorId,
        name: impl Into<String>,
        version: impl Into<String>,
        supported_hosts: Vec<HostKey>,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            version: version.into(),
            supported_hosts,
        }
    }
}

/// Requisição de renovação de URL de mídia expirada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshRequest {
    /// Identidade do recurso associado.
    pub resource_identity: ResourceIdentity,
    /// URL de mídia expirada ou prestes a expirar.
    pub media_url: MediaUrl,
    /// Identificador do formato associado.
    pub format_id: String,
}

impl RefreshRequest {
    /// Cria uma nova requisição de renovação.
    pub fn new(
        resource_identity: ResourceIdentity,
        media_url: MediaUrl,
        format_id: impl Into<String>,
    ) -> Self {
        Self {
            resource_identity,
            media_url,
            format_id: format_id.into(),
        }
    }
}

/// Resultado de uma renovação bem-sucedida de URL de mídia.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshedMedia {
    /// Nova URL de mídia válida.
    pub media_url: MediaUrl,
    /// Instante em que a nova URL expirará, se conhecido.
    pub expires_at: Option<SystemTime>,
    /// Headers HTTP necessários para requisitar a nova URL.
    pub headers: HashMap<String, String>,
}

impl RefreshedMedia {
    /// Cria uma nova instância de `RefreshedMedia`.
    pub fn new(media_url: MediaUrl) -> Self {
        Self {
            media_url,
            expires_at: None,
            headers: HashMap::new(),
        }
    }

    /// Define a data de expiração da nova URL.
    pub fn with_expires_at(mut self, expires_at: SystemTime) -> Self {
        self.expires_at = Some(expires_at);
        self
    }

    /// Adiciona um header HTTP necessário para o download.
    pub fn with_header(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.insert(key.into(), value.into());
        self
    }
}

/// Contrato público soberano para extractors de mídia do Savor.
#[async_trait]
pub trait Extractor: Send + Sync {
    /// Retorna o descritor descritivo do extractor.
    fn descriptor(&self) -> &ExtractorDescriptor;

    /// Calcula a pontuação de compatibilidade com a URL fornecida.
    fn matches(&self, url: &CanonicalUrl) -> MatchScore;

    /// Resolve os metadados e formatos disponíveis para a URL informada.
    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError>;

    /// Renova uma URL de mídia que expirou ou requer nova autorização.
    async fn refresh_media_url(
        &self,
        ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError>;
}
