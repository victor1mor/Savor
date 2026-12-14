#![deny(unsafe_code)]

//! Identifica endereços do catálogo do Deezer para recusar downloads protegidos.

use async_trait::async_trait;
use savor_domain::errors::{ExtractError, SavorResult};
use savor_domain::identifiers::ExtractorId;
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia,
};

const PAGE_HOSTS: [&str; 2] = ["deezer.com", "www.deezer.com"];
const SHORT_HOSTS: [&str; 3] = ["deezer.page.link", "dzr.page.link", "link.deezer.com"];

/// Recusa DRM para o catálogo do Deezer, inclusive em links curtos.
#[derive(Debug, Clone)]
pub struct DeezerExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for DeezerExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl DeezerExtractor {
    pub fn try_new() -> SavorResult<Self> {
        let hosts = PAGE_HOSTS
            .into_iter()
            .chain(SHORT_HOSTS)
            .map(HostKey::parse)
            .collect::<SavorResult<_>>()?;
        Ok(Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::parse("deezer")?,
                "Deezer Extractor",
                "0.1.0",
                hosts,
            ),
        })
    }

    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Deezer Extractor",
                "0.1.0",
                Vec::new(),
            ),
        })
    }

    pub fn is_supported_host(host: &str) -> bool {
        PAGE_HOSTS
            .iter()
            .chain(&SHORT_HOSTS)
            .any(|known| host.eq_ignore_ascii_case(known))
    }
}

#[async_trait]
impl Extractor for DeezerExtractor {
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
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let unsupported = || {
            ExtractError::UnsupportedUrl(
                "Endereço ainda não suportado pelo extrator do Deezer".into(),
            )
        };
        let mut url = url;
        if url
            .as_url()
            .host_str()
            .is_some_and(|h| SHORT_HOSTS.contains(&h))
        {
            if !matches!(url.as_url().scheme(), "http" | "https")
                || !url.as_url().username().is_empty()
                || url.as_url().password().is_some()
                || url.as_url().path() == "/"
            {
                return Err(unsupported());
            }
            // O cliente do host segue os saltos com a política SSRF. Só a URL final é usada.
            let request = ExtractorHttpRequest::get(url.as_str())
                .with_header("User-Agent", ctx.user_agent.unwrap_or("Savor/1.0"))
                .with_header("Range", "bytes=0-0");
            let response = ctx.http.get(request).await?;
            if response.status_code == 429 || response.status_code >= 500 {
                return Err(ExtractError::ExtractionFailed(format!(
                    "Temporariamente indisponível ao abrir o link curto do Deezer (HTTP {})",
                    response.status_code
                )));
            }
            if !response.is_success() {
                return Err(unsupported());
            }
            url = CanonicalUrl::parse(&response.final_url).map_err(|_| unsupported())?;
        }

        let parsed = url.as_url();
        if !parsed.host_str().is_some_and(|h| PAGE_HOSTS.contains(&h)) {
            return Err(unsupported());
        }
        let path = parsed.path().trim_matches('/');
        let path = match path.split_once('/') {
            Some((locale, rest))
                if locale.len() == 2 && locale.bytes().all(|b| b.is_ascii_alphabetic()) =>
            {
                rest
            }
            _ => path,
        };
        if let Some(("track" | "album" | "playlist" | "artist", id)) = path.split_once('/') {
            if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(ExtractError::DrmProtected(
                    "O Deezer protege o catálogo com DRM. O Savor recusa o download e não contorna DRM.".into(),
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
            "Atualização de mídia ainda não suportada pelo extrator do Deezer".into(),
        ))
    }
}
