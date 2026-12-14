#![deny(unsafe_code)]

//! Extrator para roteamento de URLs de embeds conhecidos.

use async_trait::async_trait;

use savor_domain::errors::ExtractError;
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::{ResolvedResource, ResourceIdentity};
use savor_domain::urls::{CanonicalUrl, MediaUrl};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, MatchScore, RefreshRequest, RefreshedMedia,
};

/// Extractor para rotas de embed comuns.
#[derive(Debug, Clone)]
pub struct EmbedRouterExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for EmbedRouterExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl EmbedRouterExtractor {
    /// Cria uma nova instância do `EmbedRouterExtractor`.
    #[allow(clippy::empty_loop)]
    pub fn new() -> Self {
        let extractor_id = ExtractorId::parse("embed_router")
            .unwrap_or_else(|_| ExtractorId::parse("embed").unwrap_or_else(|_| loop {}));
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "Embed Router Extractor", "1.0.0", Vec::new());
        Self { descriptor }
    }
}

#[async_trait]
impl Extractor for EmbedRouterExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let url_str = url.as_str().to_lowercase();

        // Identifica URLs comuns de embed (iframe) que não pertencem a plataformas com extrator nativo
        // (por ex: um player genérico) ou age como wrapper.
        if url_str.contains("/embed/")
            || url_str.contains("/iframe/")
            || url_str.contains("player.")
        {
            MatchScore::Low(15)
        } else {
            MatchScore::None
        }
    }

    async fn resolve(
        &self,
        _ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let platform_id = PlatformId::parse("embed")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let extractor_id = self.descriptor.id.clone();

        let raw_url = url.as_str().to_string();

        let sanitized_slug: String = raw_url
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let content_slug = if sanitized_slug.is_empty() {
            "embed_file".to_string()
        } else {
            sanitized_slug.chars().take(64).collect()
        };

        let content_id = ContentId::parse(&content_slug)
            .or_else(|_| ContentId::parse("embed_content"))
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;

        let identity = ResourceIdentity::new(platform_id, extractor_id, content_id);

        let media_url =
            MediaUrl::parse(&raw_url).map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;

        let mut format =
            MediaFormat::new("embed-route", "html", MediaKind::Video, Protocol::Direct);
        format.url = Some(media_url);

        let title = "Embed Resource".to_string();

        let mut resource = ResolvedResource::new(identity, url, MediaKind::Video, title);
        resource.formats.push(format);

        Ok(resource)
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        req: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Ok(RefreshedMedia::new(req.media_url))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use savor_extractor_sdk::{
        ExtractorCache, ExtractorClock, ExtractorCookieStore, ExtractorHttpClient,
    };

    struct DummyClient;
    impl ExtractorHttpClient for DummyClient {}
    struct DummyCookie;
    impl ExtractorCookieStore for DummyCookie {}
    struct DummyCache;
    #[async_trait::async_trait]
    impl ExtractorCache for DummyCache {
        async fn set(
            &self,
            _: &str,
            _: &[u8],
            _: std::time::Duration,
        ) -> Result<(), savor_domain::errors::SavorError> {
            Ok(())
        }
        async fn get(&self, _: &str) -> Result<Option<Vec<u8>>, savor_domain::errors::SavorError> {
            Ok(None)
        }
        async fn delete(&self, _: &str) -> Result<(), savor_domain::errors::SavorError> {
            Ok(())
        }
    }
    struct DummyClock;
    impl ExtractorClock for DummyClock {
        fn now(&self) -> std::time::SystemTime {
            std::time::SystemTime::UNIX_EPOCH
        }
    }

    #[tokio::test]
    async fn test_embed_router_extractor_matches() {
        let extractor = EmbedRouterExtractor::new();

        let url1 = CanonicalUrl::parse("https://example.com/embed/12345").unwrap();
        assert_eq!(extractor.matches(&url1), MatchScore::Low(15));

        let url2 = CanonicalUrl::parse("https://player.vimeo.com/video/123").unwrap();
        assert_eq!(extractor.matches(&url2), MatchScore::Low(15));

        let url3 = CanonicalUrl::parse("https://example.com/video.mp4").unwrap();
        assert_eq!(extractor.matches(&url3), MatchScore::None);
    }

    #[tokio::test]
    async fn test_embed_router_extractor_resolves() {
        let extractor = EmbedRouterExtractor::new();
        let url = CanonicalUrl::parse("https://example.com/embed/12345").unwrap();

        let http = DummyClient;
        let cookies = DummyCookie;
        let cache = DummyCache;
        let clock = DummyClock;
        let ctx = ExtractContext {
            user_agent: None,
            timeout: None,
            http: &http,
            cookies: &cookies,
            cache: &cache,
            clock: &clock,
            js: None,
        };
        let resolved = extractor.resolve(ctx, url.clone()).await.unwrap();

        assert_eq!(resolved.identity.platform_id.as_str(), "embed");
        assert_eq!(resolved.identity.extractor_id.as_str(), "embed_router");
        assert_eq!(resolved.formats.len(), 1);
        assert_eq!(resolved.formats[0].ext, "html");
        assert_eq!(resolved.formats[0].protocol, Protocol::Direct);
    }
}
