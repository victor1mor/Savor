#![deny(unsafe_code)]

//! Recusa downloads do catálogo e de podcasts pelo player do Spotify.

use async_trait::async_trait;
use savor_domain::errors::{ExtractError, SavorResult};
use savor_domain::identifiers::ExtractorId;
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, MatchScore, RefreshRequest, RefreshedMedia,
};

const HOSTS: [&str; 5] = [
    "open.spotify.com",
    "spotify.com",
    "www.spotify.com",
    "spotify.link",
    "spoti.fi",
];

/// Classifica endereços do Spotify para recusar reprodução protegida.
#[derive(Debug, Clone)]
pub struct SpotifyExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for SpotifyExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl SpotifyExtractor {
    pub fn try_new() -> SavorResult<Self> {
        let hosts = HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<_>>()?;
        Ok(Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::parse("spotify")?,
                "Spotify Extractor",
                "0.1.0",
                hosts,
            ),
        })
    }

    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Spotify Extractor",
                "0.1.0",
                Vec::new(),
            ),
        })
    }

    pub fn is_supported_host(host: &str) -> bool {
        HOSTS.iter().any(|known| host.eq_ignore_ascii_case(known))
    }
}

#[async_trait]
impl Extractor for SpotifyExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        if Self::is_supported_host(url.host_key().as_str()) {
            MatchScore::Exact(100)
        } else {
            MatchScore::None
        }
    }

    async fn resolve(
        &self,
        _ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let unsupported = || {
            ExtractError::UnsupportedUrl(
                "Endereço ainda não suportado pelo extrator do Spotify".into(),
            )
        };
        let parsed = url.as_url();
        let Some("open.spotify.com" | "spotify.com" | "www.spotify.com") = parsed.host_str() else {
            return Err(unsupported());
        };
        let path = parsed.path().trim_matches('/');
        let path = path.strip_prefix("embed/").unwrap_or(path);
        let path = if path.starts_with("intl-") {
            path.split_once('/').map_or("", |(_, rest)| rest)
        } else {
            path
        };
        if let Some(("track" | "album" | "playlist" | "artist" | "episode" | "show", id)) =
            path.split_once('/')
        {
            if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
                return Err(ExtractError::DrmProtected(
                    "O player do Spotify usa DRM. O Savor recusa downloads pelo Spotify e não contorna DRM.".into(),
                ));
            }
        }
        Err(unsupported())
    }
    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        _request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Err(ExtractError::UnsupportedUrl(
            "Atualização de mídia ainda não suportada pelo extrator do Spotify".into(),
        ))
    }
}
