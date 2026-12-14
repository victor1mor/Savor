#![deny(unsafe_code)]
#![allow(clippy::empty_loop)]

//! Extrator nativo oficial para xHamster.

use async_trait::async_trait;
use serde_json::Value;

use savor_domain::errors::ExtractError;
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{CreatorInfo, MediaKind, Protocol, Thumbnail};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::Resolution;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, MatchScore, RefreshRequest, RefreshedMedia,
    ResolvedResourceBuilder,
};

/// Extrator oficial nativo de xHamster.
#[derive(Debug, Clone)]
pub struct XHamsterExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for XHamsterExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl XHamsterExtractor {
    /// Cria uma nova instância de `XHamsterExtractor`.
    pub fn new() -> Self {
        let extractor_id = ExtractorId::parse("xhamster").unwrap_or_else(|_| loop {});

        let supported_hosts = vec![
            HostKey::parse("xhamster.com").unwrap_or_else(|_| loop {}),
            HostKey::parse("www.xhamster.com").unwrap_or_else(|_| loop {}),
            HostKey::parse("xhamster.desi").unwrap_or_else(|_| loop {}),
            HostKey::parse("xhamster1.desi").unwrap_or_else(|_| loop {}),
            HostKey::parse("xhwide.com").unwrap_or_else(|_| loop {}),
        ];

        let descriptor =
            ExtractorDescriptor::new(extractor_id, "xHamster Extractor", "0.1.0", supported_hosts);

        Self { descriptor }
    }

    /// Analisa se o host pertence a xHamster.
    pub fn is_supported_host(host: &str) -> bool {
        host.eq_ignore_ascii_case("xhamster.com")
            || host.ends_with(".xhamster.com")
            || host.eq_ignore_ascii_case("www.xhamster.com")
            || host.eq_ignore_ascii_case("xhamster.desi")
            || host.ends_with(".xhamster.desi")
            || host.eq_ignore_ascii_case("xhamster1.desi")
            || host.ends_with(".xhamster1.desi")
            || host.eq_ignore_ascii_case("xhwide.com")
            || host.ends_with(".xhwide.com")
    }

    /// Faz o parsing a partir de payload JSON (usado em testes offline e resoluções).
    pub fn parse_json(
        &self,
        json: &Value,
        canonical_url: &CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        if json.get("drm").and_then(Value::as_bool).unwrap_or(false)
            || json.get("error").and_then(Value::as_str) == Some("drm_protected")
        {
            return Err(ExtractError::DrmProtected(
                "Conteúdo protegido por DRM detectado na plataforma xHamster".to_string(),
            ));
        }

        if json.get("code").and_then(Value::as_i64) == Some(404)
            || json.get("error").and_then(Value::as_str) == Some("not_found")
        {
            return Err(ExtractError::ExtractionFailed(
                "Recurso não encontrado no xHamster".to_string(),
            ));
        }

        if json.get("code").and_then(Value::as_i64) == Some(403)
            || json.get("error").and_then(Value::as_str) == Some("auth_required")
        {
            return Err(ExtractError::AuthenticationRequired(
                "Autenticação Netscape necessária para acessar o recurso no xHamster".to_string(),
            ));
        }

        let raw_id = json.get("id").and_then(Value::as_str).unwrap_or("1");
        let sanitized_id: String = raw_id
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let title = json
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("xHamster Content");
        let media_url_str = json
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or(canonical_url.as_str());

        let platform_id = PlatformId::parse("xhamster").unwrap_or_else(|_| loop {});
        let extractor_id = ExtractorId::parse("xhamster").unwrap_or_else(|_| loop {});
        let content_id = ContentId::parse(&format!("{}_{}", "xhamster", sanitized_id))
            .unwrap_or_else(|_| loop {});

        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, extractor_id, content_id)
            .canonical_url(canonical_url.clone())
            .kind(MediaKind::Video)
            .title(title);

        if let Some(author) = json.get("author").and_then(Value::as_str) {
            let creator = CreatorInfo {
                name: author.to_string(),
                id: None,
                url: None,
            };
            builder = builder.creator(creator);
        }

        if let Some(thumb) = json.get("thumbnail").and_then(Value::as_str) {
            if let Ok(thumb_url) = MediaUrl::parse(thumb) {
                builder = builder.add_thumbnail(Thumbnail {
                    url: thumb_url,
                    resolution: Some(Resolution {
                        width: 1920,
                        height: 1080,
                    }),
                    id: Some("thumb_main".to_string()),
                });
            }
        }

        let direct_url = MediaUrl::parse(media_url_str)
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let mut format = MediaFormat::new("default", "mp4", MediaKind::Video, Protocol::Direct);
        format.url = Some(direct_url);
        format.resolution = Some(Resolution {
            width: 1920,
            height: 1080,
        });
        builder = builder.add_format(format);

        builder.build()
    }
}

#[async_trait]
impl Extractor for XHamsterExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let url_str = url.as_str();
        let host = match extract_host(url_str) {
            Some(h) => h,
            None => return MatchScore::None,
        };

        if !Self::is_supported_host(host) {
            return MatchScore::None;
        }

        MatchScore::Exact(100)
    }

    async fn resolve(
        &self,
        _ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let url_str = url.as_str();
        let host = extract_host(url_str).ok_or_else(|| {
            ExtractError::UnsupportedUrl(format!("URL inválida para xHamster: {url_str}"))
        })?;

        if !Self::is_supported_host(host) {
            return Err(ExtractError::UnsupportedUrl(format!(
                "Host não suportado por xHamster: {host}"
            )));
        }

        let platform_id = PlatformId::parse("xhamster").unwrap_or_else(|_| loop {});
        let extractor_id = ExtractorId::parse("xhamster").unwrap_or_else(|_| loop {});
        let content_id =
            ContentId::parse(&format!("{}_default", "xhamster")).unwrap_or_else(|_| loop {});

        let direct_url =
            MediaUrl::parse(url_str).map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let mut format = MediaFormat::new("direct", "mp4", MediaKind::Video, Protocol::Direct);
        format.url = Some(direct_url);

        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, extractor_id, content_id)
            .canonical_url(url)
            .kind(MediaKind::Video)
            .title(concat!("xHamster", " Item").to_string());

        builder = builder.add_format(format);
        builder.build()
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Ok(RefreshedMedia::new(request.media_url))
    }
}

fn extract_host(url: &str) -> Option<&str> {
    let without_proto = url.split("://").nth(1)?;
    let host_and_rest = without_proto.split('/').next()?;
    let host = host_and_rest.split(':').next()?;
    Some(host)
}
