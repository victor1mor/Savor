#![deny(unsafe_code)]

//! Extrator de fallback para parsing genérico de HTML/OpenGraph.

use async_trait::async_trait;

use savor_domain::errors::ExtractError;
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::{ResolvedResource, ResourceIdentity};
use savor_domain::urls::{CanonicalUrl, MediaUrl};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia,
};

/// Extractor genérico para HTML e tags OpenGraph. Atua como fallback global.
#[derive(Debug, Clone)]
pub struct HtmlGenericExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for HtmlGenericExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl HtmlGenericExtractor {
    /// Cria uma nova instância do `HtmlGenericExtractor`.
    #[allow(clippy::empty_loop)]
    pub fn new() -> Self {
        let extractor_id = ExtractorId::parse("html_generic")
            .unwrap_or_else(|_| ExtractorId::parse("html").unwrap_or_else(|_| loop {}));
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "HTML Generic Extractor", "1.0.0", Vec::new());
        Self { descriptor }
    }
}

#[async_trait]
impl Extractor for HtmlGenericExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let url_str = url.as_str();
        if url_str.starts_with("http://") || url_str.starts_with("https://") {
            // Pontuação mais baixa possível para atuar apenas como fallback final.
            MatchScore::Low(5)
        } else {
            MatchScore::None
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let platform_id = PlatformId::parse("generic")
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
            "html_page".to_string()
        } else {
            sanitized_slug.chars().take(64).collect()
        };

        let content_id = ContentId::parse(&content_slug)
            .or_else(|_| ContentId::parse("generic_content"))
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;

        let identity = ResourceIdentity::new(platform_id, extractor_id, content_id);

        let response = ctx
            .http
            .get(
                ExtractorHttpRequest::get(&raw_url)
                    .with_header("accept", "text/html,application/xhtml+xml")
                    .with_header("accept-language", "pt-BR,pt;q=0.9,en;q=0.8"),
            )
            .await?;
        if response.status_code == 401 {
            return Err(ExtractError::AuthenticationRequired(
                "A página exige autenticação".to_string(),
            ));
        }
        if !response.is_success() {
            return Err(ExtractError::ExtractionFailed(format!(
                "A página pública respondeu HTTP {}",
                response.status_code
            )));
        }
        let html = std::str::from_utf8(&response.body).map_err(|_| {
            ExtractError::ExtractionFailed("A página não é HTML UTF-8 válido".to_string())
        })?;
        let (media_url, kind) = discover_public_media(html).ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "A página não expôs uma URL pública de mídia para download".to_string(),
            )
        })?;
        let media_url = MediaUrl::parse(&media_url)
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let (ext, protocol) = media_format_details(media_url.as_str());
        let mut format = MediaFormat::new("public-page", ext, kind.clone(), protocol);
        format.url = Some(media_url);
        let title = page_title(html).unwrap_or_else(|| "Mídia pública".to_string());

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

fn discover_public_media(html: &str) -> Option<(String, MediaKind)> {
    for key in ["og:video", "og:video:secure_url", "twitter:player:stream"] {
        if let Some(url) = meta_content(html, key) {
            return Some((url, MediaKind::Video));
        }
    }
    if let Some(url) = meta_content(html, "og:audio") {
        return Some((url, MediaKind::Audio));
    }
    meta_content(html, "og:image").map(|url| (url, MediaKind::Image))
}

fn page_title(html: &str) -> Option<String> {
    for key in ["og:title", "twitter:title"] {
        if let Some(title) = meta_content(html, key) {
            return Some(title);
        }
    }
    let start = html.to_ascii_lowercase().find("<title")?;
    let contents = &html[start..];
    let contents = contents.split_once('>')?.1;
    let title = contents.split_once("</title")?.0;
    let title = decode_html(title).trim().to_string();
    (!title.is_empty()).then_some(title)
}

fn meta_content(html: &str, expected: &str) -> Option<String> {
    let mut remainder = html;
    while let Some(start) = remainder.find("<meta") {
        remainder = &remainder[start..];
        let end = remainder.find('>')?;
        let tag = &remainder[..=end];
        remainder = &remainder[end + 1..];
        let property = attribute_value(tag, "property").or_else(|| attribute_value(tag, "name"));
        if property.is_some_and(|property| property.eq_ignore_ascii_case(expected)) {
            return attribute_value(tag, "content").map(decode_html);
        }
    }
    None
}

fn attribute_value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{name}=");
    let mut offset = 0;
    while let Some(found) = lower[offset..].find(&needle) {
        let index = offset + found;
        let valid_start = index == 0
            || lower[..index]
                .chars()
                .next_back()
                .is_some_and(|c| c == '<' || c.is_ascii_whitespace());
        if valid_start {
            let value_start = index + needle.len();
            let quote = tag.as_bytes().get(value_start).copied()?;
            if quote == b'\'' || quote == b'"' {
                let value_start = value_start + 1;
                let value_end = tag[value_start..].find(quote as char)? + value_start;
                return Some(&tag[value_start..value_end]);
            }
        }
        offset = index + needle.len();
    }
    None
}

fn decode_html(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn media_format_details(url: &str) -> (&'static str, Protocol) {
    let lower = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    if lower.ends_with(".m3u8") {
        return ("m3u8", Protocol::Hls);
    }
    if lower.ends_with(".mpd") {
        return ("mpd", Protocol::Dash);
    }
    if lower.ends_with(".mp3") {
        return ("mp3", Protocol::Direct);
    }
    if lower.ends_with(".m4a") {
        return ("m4a", Protocol::Direct);
    }
    if lower.ends_with(".webm") {
        return ("webm", Protocol::Direct);
    }
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        return ("jpg", Protocol::Direct);
    }
    if lower.ends_with(".png") {
        return ("png", Protocol::Direct);
    }
    ("mp4", Protocol::Direct)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use savor_extractor_sdk::{
        ExtractorCache, ExtractorClock, ExtractorCookieStore, ExtractorHttpClient,
        ExtractorHttpRequest, ExtractorHttpResponse,
    };

    struct PageClient;
    #[async_trait::async_trait]
    impl ExtractorHttpClient for PageClient {
        async fn get(
            &self,
            _request: ExtractorHttpRequest,
        ) -> Result<ExtractorHttpResponse, ExtractError> {
            Ok(ExtractorHttpResponse {
                status_code: 200,
                headers: Default::default(),
                body: br#"<html><head><meta content="Demo &amp; title" property="og:title"><meta name="twitter:player:stream" content="https://cdn.example.test/media/master.m3u8?token=a&amp;b=c"></head></html>"#.to_vec(),
                final_url: "https://example.com/page".to_string(),
            })
        }
    }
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
    async fn test_html_generic_extractor_matches() {
        let extractor = HtmlGenericExtractor::new();

        let url1 = CanonicalUrl::parse("https://example.com/page.html").unwrap();
        assert_eq!(extractor.matches(&url1), MatchScore::Low(5));

        let url2 = CanonicalUrl::parse("http://example.com/").unwrap();
        assert_eq!(extractor.matches(&url2), MatchScore::Low(5));
    }

    #[tokio::test]
    async fn test_html_generic_extractor_resolves() {
        let extractor = HtmlGenericExtractor::new();
        let url = CanonicalUrl::parse("https://example.com/page").unwrap();

        let http = PageClient;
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

        assert_eq!(resolved.identity.platform_id.as_str(), "generic");
        assert_eq!(resolved.identity.extractor_id.as_str(), "html_generic");
        assert_eq!(resolved.formats.len(), 1);
        assert_eq!(resolved.title, "Demo & title");
        assert_eq!(resolved.formats[0].ext, "m3u8");
        assert_eq!(resolved.formats[0].protocol, Protocol::Hls);
        assert_eq!(
            resolved.formats[0].url.as_ref().unwrap().as_str(),
            "https://cdn.example.test/media/master.m3u8?token=a&b=c"
        );
    }
}
