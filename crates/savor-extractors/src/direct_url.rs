#![deny(unsafe_code)]

//! Extrator soberano para download de URLs HTTP/HTTPS diretas.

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

/// Em links com identificadores de conta ou de compartilhamento, o título e o ID usam o hash da URL.
pub(crate) fn direct_label(url: &CanonicalUrl) -> std::borrow::Cow<'_, str> {
    if url
        .as_url()
        .host_str()
        .is_some_and(savor_domain::redaction::hide_address)
    {
        blake3::hash(url.as_str().as_bytes())
            .to_hex()
            .to_string()
            .into()
    } else {
        url.as_str().into()
    }
}

/// Extractor soberano para URLs diretas HTTP/HTTPS.
#[derive(Debug, Clone)]
pub struct DirectUrlExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for DirectUrlExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectUrlExtractor {
    /// Cria uma nova instância do `DirectUrlExtractor`.
    #[allow(clippy::empty_loop)]
    pub fn new() -> Self {
        let extractor_id = ExtractorId::parse("direct_url")
            .unwrap_or_else(|_| ExtractorId::parse("direct").unwrap_or_else(|_| loop {}));
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "Direct URL Extractor", "1.0.0", Vec::new());
        Self { descriptor }
    }
}

#[async_trait]
impl Extractor for DirectUrlExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let url_str = url.as_str();
        if url_str.starts_with("http://") || url_str.starts_with("https://") {
            let lower = url_str.to_lowercase();
            let path = lower.split('?').next().unwrap_or(&lower);
            if path.ends_with(".mp4")
                || path.ends_with(".webm")
                || path.ends_with(".ts")
                || path.ends_with(".mp3")
                || path.ends_with(".m4a")
                || path.ends_with(".wav")
                || path.ends_with(".flac")
                || path.ends_with(".ogg")
                || path.ends_with(".mkv")
                || path.ends_with(".avi")
            {
                MatchScore::Low(20)
            } else {
                MatchScore::Low(10)
            }
        } else {
            MatchScore::None
        }
    }

    async fn resolve(
        &self,
        _ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let platform_id = PlatformId::parse("direct")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let extractor_id = self.descriptor.id.clone();

        let raw_url = url.as_str().to_string();

        // Deriva um ContentId válido a partir da URL
        let label = direct_label(&url);
        let sanitized_slug: String = label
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
            "direct_file".to_string()
        } else {
            sanitized_slug.chars().take(64).collect()
        };

        let content_id = ContentId::parse(&content_slug)
            .or_else(|_| ContentId::parse("direct_content"))
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;

        let identity = ResourceIdentity::new(platform_id, extractor_id, content_id);

        let media_url =
            MediaUrl::parse(&raw_url).map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;

        let ext = raw_url
            .split('?')
            .next()
            .and_then(|path| path.rsplit('.').next())
            .filter(|e| !e.contains('/') && !e.is_empty() && e.len() <= 5)
            .unwrap_or("bin");

        let mut format = MediaFormat::new("direct-http", ext, MediaKind::Video, Protocol::Direct);
        format.url = Some(media_url);

        let title = label
            .split('?')
            .next()
            .and_then(|path| path.rsplit('/').next())
            .filter(|name| !name.is_empty())
            .unwrap_or("direct_download")
            .to_string();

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
    async fn test_direct_url_extractor_matches_and_resolves() {
        let extractor = DirectUrlExtractor::new();
        let url = CanonicalUrl::parse("https://example.com/files/sample.mp4").unwrap();

        assert_eq!(extractor.matches(&url), MatchScore::Low(20));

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

        assert_eq!(resolved.identity.platform_id.as_str(), "direct");
        assert_eq!(resolved.identity.extractor_id.as_str(), "direct_url");
        assert_eq!(resolved.formats.len(), 1);
        assert_eq!(resolved.formats[0].ext, "mp4");
        assert_eq!(resolved.formats[0].protocol, Protocol::Direct);
    }
}
