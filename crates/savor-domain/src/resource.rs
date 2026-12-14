//! Recursos resolvidos e sua identidade no domínio Savor.

use serde::{Deserialize, Serialize};
use std::fmt;

use crate::formats::MediaFormat;
use crate::identifiers::{ContentId, ExtractorId, PlatformId};
use crate::media::{
    Chapter, CollectionInfo, CreatorInfo, DrmInfo, MediaKind, ResourceAvailability, Subtitle,
    Thumbnail,
};
use crate::urls::CanonicalUrl;

/// Versão padrão do schema do ResolvedResource.
pub const DEFAULT_RESOLVED_RESOURCE_SCHEMA_VERSION: u32 = 1;

/// Identidade canônica de um recurso na plataforma/extrator.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ResourceIdentity {
    /// Identificador da plataforma de origem (ex: `youtube`).
    pub platform_id: PlatformId,
    /// Identificador do extrator responsável (ex: `youtube`).
    pub extractor_id: ExtractorId,
    /// Identificador do conteúdo na plataforma (ex: `dQw4w9WgXcQ`).
    pub content_id: ContentId,
}

impl ResourceIdentity {
    /// Cria uma nova identidade de recurso.
    pub const fn new(
        platform_id: PlatformId,
        extractor_id: ExtractorId,
        content_id: ContentId,
    ) -> Self {
        Self {
            platform_id,
            extractor_id,
            content_id,
        }
    }
}

impl fmt::Display for ResourceIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}",
            self.platform_id, self.extractor_id, self.content_id
        )
    }
}

/// Resultado completo da resolução efetuada por um extrator do Savor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedResource {
    /// Versão do schema de dados para compatibilidade e migração de modelos.
    pub schema_version: u32,
    /// Identidade única do recurso na plataforma.
    pub identity: ResourceIdentity,
    /// URL de referência estável/canônica.
    pub canonical_url: CanonicalUrl,
    /// Tipo de mídia do recurso.
    pub kind: MediaKind,
    /// Título do conteúdo.
    pub title: String,
    /// Informações sobre o autor/criador (se disponível).
    pub creator: Option<CreatorInfo>,
    /// Informações sobre a coleção/playlist pai (se aplicável).
    pub collection: Option<CollectionInfo>,
    /// Lista de formatos disponíveis para download.
    pub formats: Vec<MediaFormat>,
    /// Lista de miniaturas/thumbnails.
    pub thumbnails: Vec<Thumbnail>,
    /// Lista de legendas disponíveis.
    pub subtitles: Vec<Subtitle>,
    /// Marcadores de capítulos.
    pub chapters: Vec<Chapter>,
    /// Recursos filhos em caso de playlist, galeria ou série.
    pub children: Vec<ResolvedResource>,
    /// Estado de disponibilidade do recurso.
    pub availability: ResourceAvailability,
    /// Informações de proteção DRM.
    pub drm: DrmInfo,
    /// Metadados arbitrários preservados da fonte em JSON.
    pub extra_metadata: serde_json::Value,
}

impl ResolvedResource {
    /// Construtor de `ResolvedResource` com os campos obrigatórios mínimos.
    pub fn new(
        identity: ResourceIdentity,
        canonical_url: CanonicalUrl,
        kind: MediaKind,
        title: impl Into<String>,
    ) -> Self {
        Self {
            schema_version: DEFAULT_RESOLVED_RESOURCE_SCHEMA_VERSION,
            identity,
            canonical_url,
            kind,
            title: title.into(),
            creator: None,
            collection: None,
            formats: Vec::new(),
            thumbnails: Vec::new(),
            subtitles: Vec::new(),
            chapters: Vec::new(),
            children: Vec::new(),
            availability: ResourceAvailability::Available,
            drm: DrmInfo::none(),
            extra_metadata: serde_json::json!({}),
        }
    }
}
