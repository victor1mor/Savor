//! Tipos de mídia, protocolos, metadados anexos e disponibilidade.

use serde::{Deserialize, Serialize};
use std::fmt;

use crate::urls::{CanonicalUrl, MediaUrl};
use crate::value_objects::Resolution;

/// Tipo fundamental da mídia.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    /// Mídia contendo vídeo (com ou sem áudio).
    Video,
    /// Mídia contendo apenas áudio.
    Audio,
    /// Imagem estática ou vetorial.
    Image,
    /// Sequência ordenada de itens de mídia.
    Playlist,
    /// Coleção de imagens/fotos.
    Gallery,
    /// Transmissão em tempo real / ao vivo.
    LiveStream,
    /// Documento ou arquivo geral.
    Document,
    /// Tipo customizado/outros.
    Other(String),
}

impl fmt::Display for MediaKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Video => write!(f, "video"),
            Self::Audio => write!(f, "audio"),
            Self::Image => write!(f, "image"),
            Self::Playlist => write!(f, "playlist"),
            Self::Gallery => write!(f, "gallery"),
            Self::LiveStream => write!(f, "live_stream"),
            Self::Document => write!(f, "document"),
            Self::Other(other) => write!(f, "other({other})"),
        }
    }
}

/// Protocolo de transferência do fluxo de mídia.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    /// Download HTTP/HTTPS direto de arquivo único.
    Direct,
    /// HTTP Live Streaming (HLS - M3U8).
    Hls,
    /// Dynamic Adaptive Streaming over HTTP (DASH - MPD).
    Dash,
    /// Outro protocolo suportado.
    Custom(String),
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Direct => write!(f, "direct"),
            Self::Hls => write!(f, "hls"),
            Self::Dash => write!(f, "dash"),
            Self::Custom(c) => write!(f, "custom({c})"),
        }
    }
}

/// Estado de disponibilidade do recurso na origem.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum ResourceAvailability {
    /// Disponível para resolução e download sem restrições ativas.
    #[default]
    Available,
    /// Requer autenticação prévia / cookies / sessão ativa.
    RequiresAuth,
    /// Bloqueado geograficamente para a região do cliente.
    GeoBlocked,
    /// Conteúdo privado ou restrito a amigos/membros.
    Private,
    /// Conteúdo removido pelo autor ou plataforma.
    Deleted,
    /// Indisponível por outro motivo informado.
    Unavailable(String),
}

/// Tipo de esquema DRM detectado no recurso.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrmType {
    /// Sem DRM / conteúdo não criptografado.
    None,
    /// CENC (Common Encryption).
    Cenc,
    /// Google Widevine.
    Widevine,
    /// Apple FairPlay.
    FairPlay,
    /// Microsoft PlayReady.
    PlayReady,
    /// Marlin ou Clearkey.
    Clearkey,
    /// Outro sistema DRM não especificado.
    Unknown(String),
}

/// Informações sobre proteção DRM do recurso.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DrmInfo {
    /// Tipo de DRM identificado.
    pub drm_type: DrmType,
    /// Indica se a proteção DRM está ativa.
    pub is_protected: bool,
    /// Detalhes adicionais legíveis.
    pub details: Option<String>,
}

impl DrmInfo {
    /// Cria uma instância indicando recurso sem DRM.
    pub const fn none() -> Self {
        Self {
            drm_type: DrmType::None,
            is_protected: false,
            details: None,
        }
    }

    /// Cria uma instância indicando DRM ativo com tipo específico.
    pub fn protected(drm_type: DrmType, details: Option<String>) -> Self {
        Self {
            drm_type,
            is_protected: true,
            details,
        }
    }
}

impl Default for DrmInfo {
    fn default() -> Self {
        Self::none()
    }
}

/// Metadado de miniatura (thumbnail) de um recurso.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Thumbnail {
    /// URL para obtenção da miniatura.
    pub url: MediaUrl,
    /// Resolução opcional da imagem.
    pub resolution: Option<Resolution>,
    /// Identificador opcional (ex: `default`, `hq`, `maxres`).
    pub id: Option<String>,
}

/// Metadado de legenda/subtítulo.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Subtitle {
    /// URL do arquivo de legenda (vtt, srt, ttml, etc).
    pub url: MediaUrl,
    /// Código do idioma (ex: `pt-BR`, `en`, `ja`).
    pub language: String,
    /// Extensão/formato da legenda (ex: `vtt`, `srt`).
    pub ext: String,
    /// Indica se a legenda foi gerada automaticamente por IA/ASR.
    pub is_auto_generated: bool,
}

/// Marcador de capítulo em uma mídia temporal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    /// Título do capítulo.
    pub title: String,
    /// Tempo de início em segundos.
    pub start_time_secs: f64,
    /// Tempo de fim em segundos.
    pub end_time_secs: f64,
}

/// Informações sobre o criador / canal / autor do recurso.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CreatorInfo {
    /// Nome exibido do criador/canal.
    pub name: String,
    /// ID ou handle do criador na plataforma (ex: `@canal`).
    pub id: Option<String>,
    /// URL do perfil ou canal do criador.
    pub url: Option<CanonicalUrl>,
}

/// Informações sobre a coleção / playlist de origem.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CollectionInfo {
    /// Nome da coleção ou playlist.
    pub name: String,
    /// ID da coleção na plataforma.
    pub id: Option<String>,
    /// Índice do item dentro da coleção (1-based ou 0-based conforme informado).
    pub index: Option<u64>,
    /// Total estimado de itens na coleção.
    pub total_items: Option<u64>,
}
