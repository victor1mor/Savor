#![deny(unsafe_code)]

//! Extrator soberano para download de manifestos DASH puros.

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

/// Extractor soberano para DASH direto (.mpd).
#[derive(Debug, Clone)]
pub struct DashDirectExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for DashDirectExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl DashDirectExtractor {
    /// Cria uma nova instância do `DashDirectExtractor`.
    #[allow(clippy::empty_loop)]
    pub fn new() -> Self {
        let extractor_id = ExtractorId::parse("dash_direct")
            .unwrap_or_else(|_| ExtractorId::parse("dash").unwrap_or_else(|_| loop {}));
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "DASH Direct Extractor", "1.0.0", Vec::new());
        Self { descriptor }
    }
}

#[async_trait]
impl Extractor for DashDirectExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let url_str = url.as_str().to_lowercase();
        let path = url_str.split('?').next().unwrap_or(&url_str);

        // O caminho, ou o valor de um parâmetro (ex.: `?file=abc.mpd`), terminado em `.mpd`.
        // Antes casava qualquer URL com "mpd" em qualquer lugar (ex.: `/mpdhelp/page`).
        let without_fragment = url_str.split('#').next().unwrap_or(&url_str);
        let in_query = without_fragment
            .split_once('?')
            .map(|(_, query)| {
                query
                    .split('&')
                    .filter_map(|pair| pair.split_once('=').map(|(_, value)| value))
                    .any(|value| value.ends_with(".mpd"))
            })
            .unwrap_or(false);
        if path.split('#').next().unwrap_or(path).ends_with(".mpd") || in_query {
            MatchScore::Low(30)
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

        let label = crate::direct_url::direct_label(&url);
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
            "dash_file".to_string()
        } else {
            sanitized_slug.chars().take(64).collect()
        };

        let content_id = ContentId::parse(&content_slug)
            .or_else(|_| ContentId::parse("dash_content"))
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;

        let identity = ResourceIdentity::new(platform_id, extractor_id, content_id);

        let media_url =
            MediaUrl::parse(&raw_url).map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;

        let mut format = MediaFormat::new("direct-dash", "mp4", MediaKind::Video, Protocol::Dash);
        format.url = Some(media_url);

        let title = label
            .split('?')
            .next()
            .and_then(|path| path.rsplit('/').next())
            .filter(|name| !name.is_empty())
            .unwrap_or("dash_download")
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
    async fn test_dash_direct_extractor_matches() {
        let extractor = DashDirectExtractor::new();

        let url1 = CanonicalUrl::parse("https://example.com/playlist.mpd").unwrap();
        assert_eq!(extractor.matches(&url1), MatchScore::Low(30));

        let url2 = CanonicalUrl::parse("http://example.com/stream?file=abc.mpd&token=123").unwrap();
        assert_eq!(extractor.matches(&url2), MatchScore::Low(30));

        let url3 = CanonicalUrl::parse("https://example.com/video.mp4").unwrap();
        assert_eq!(extractor.matches(&url3), MatchScore::None);

        let url4 = CanonicalUrl::parse("https://example.com/mpdhelp/page").unwrap();
        assert_eq!(extractor.matches(&url4), MatchScore::None);
    }

    #[tokio::test]
    async fn test_dash_direct_extractor_resolves() {
        let extractor = DashDirectExtractor::new();
        let url = CanonicalUrl::parse("https://example.com/playlist.mpd").unwrap();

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
        assert_eq!(resolved.identity.extractor_id.as_str(), "dash_direct");
        assert_eq!(resolved.formats.len(), 1);
        assert_eq!(resolved.formats[0].ext, "mp4");
        assert_eq!(resolved.formats[0].protocol, Protocol::Dash);
    }
}
