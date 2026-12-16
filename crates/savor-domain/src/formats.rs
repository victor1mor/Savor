//! Representação detalhada de formatos de mídia resolvidos.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::media::{MediaKind, Protocol};
use crate::urls::MediaUrl;
use crate::value_objects::{Bitrate, ByteCount, FrameRate, Resolution};

/// Representa um formato de mídia resolvido por um extrator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaFormat {
    /// Identificador do formato na plataforma (ex: `137`, `hls-1080p`, `audio-only`).
    pub format_id: String,
    /// Extensão recomendada de arquivo ou contêiner (ex: `mp4`, `webm`, `m4a`, `jpg`).
    pub ext: String,
    /// Tipo de mídia contida neste formato.
    pub media_kind: MediaKind,
    /// URL para acesso ao fluxo ou download (opcional caso exija manifestos dinâmicos).
    pub url: Option<MediaUrl>,
    /// Resolução de vídeo ou imagem (se aplicável).
    pub resolution: Option<Resolution>,
    /// Bitrate estimado ou exato.
    pub bitrate: Option<Bitrate>,
    /// Taxa de quadros de vídeo (se aplicável).
    pub frame_rate: Option<FrameRate>,
    /// Tamanho exato ou estimado em bytes.
    pub byte_count: Option<ByteCount>,
    /// Codec de vídeo (ex: `avc1.640028`, `vp9`, `av01.0.08M.08`).
    pub vcodec: Option<String>,
    /// Codec de áudio (ex: `mp4a.40.2`, `opus`).
    pub acodec: Option<String>,
    /// Protocolo de fluxo/download.
    pub protocol: Protocol,
    /// Rótulo humano de qualidade (ex: `1080p60`, `High Quality Audio`).
    pub quality_label: Option<String>,
    /// Pontuação interna para algoritmo de ordenação de formatos.
    pub quality_score: i32,
    /// Cabeçalhos HTTP específicos exigidos para requisição deste formato (ex: Referer, User-Agent).
    pub http_headers: Option<HashMap<String, String>>,
    /// Metadados arbitrários estendidos do formato em formato JSON.
    pub extra: Option<serde_json::Value>,
}

impl MediaFormat {
    /// Construtor conveniente para formatos simples.
    pub fn new(
        format_id: impl Into<String>,
        ext: impl Into<String>,
        media_kind: MediaKind,
        protocol: Protocol,
    ) -> Self {
        Self {
            format_id: format_id.into(),
            ext: ext.into(),
            media_kind,
            url: None,
            resolution: None,
            bitrate: None,
            frame_rate: None,
            byte_count: None,
            vcodec: None,
            acodec: None,
            protocol,
            quality_label: None,
            quality_score: 0,
            http_headers: None,
            extra: None,
        }
    }

    /// Retorna uma cópia do formato com cabeçalhos sensíveis (`Cookie`, `Authorization`, etc.) redigidos.
    pub fn redacted(&self) -> Self {
        let mut cloned = self.clone();
        if cloned
            .url
            .as_ref()
            .and_then(|u| u.as_url().host_str())
            .is_some_and(crate::redaction::hide_address)
        {
            cloned.url = None;
        }
        if let Some(ref mut headers) = cloned.http_headers {
            for (k, v) in headers.iter_mut() {
                let lower = k.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "cookie" | "set-cookie" | "authorization" | "proxy-authorization"
                ) {
                    *v = crate::redaction::REDACTED_PLACEHOLDER.to_string();
                } else if matches!(lower.as_str(), "referer" | "origin") {
                    *v = crate::redaction::redact_url(v);
                } else {
                    *v = crate::redaction::Redactor::redact_header_value(k, v);
                }
            }
        }
        cloned
    }

    /// Retorna `true` se o formato contém apenas vídeo (sem áudio).
    pub fn is_video_only(&self) -> bool {
        self.media_kind == MediaKind::Video
            && self
                .vcodec
                .as_ref()
                .is_some_and(|v| v != "none" && !v.is_empty())
            && self
                .acodec
                .as_ref()
                .is_none_or(|a| a == "none" || a.is_empty())
    }

    /// Retorna `true` se o formato contém apenas áudio (sem vídeo).
    pub fn is_audio_only(&self) -> bool {
        self.media_kind == MediaKind::Audio
            || (self
                .vcodec
                .as_ref()
                .is_none_or(|v| v == "none" || v.is_empty())
                && self
                    .acodec
                    .as_ref()
                    .is_some_and(|a| a != "none" && !a.is_empty()))
    }
}
