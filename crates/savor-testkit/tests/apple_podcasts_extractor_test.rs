#![allow(clippy::expect_used)]

use std::sync::atomic::{AtomicUsize, Ordering};

use savor_core::execution::NetscapeExtractorCookieStore;
use savor_domain::{
    errors::{ErrorCategory, ExtractError, SavorError},
    media::{MediaKind, Protocol},
    urls::CanonicalUrl,
};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorHttpClient, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore,
};
use savor_extractors::ApplePodcastsExtractor;

const PUBLIC: &str = "https://podcasts.apple.com/us/podcast/lawyer-up/id394775318?i=1000803664923";
const PAID: &str = "https://podcasts.apple.com/us/podcast/100-objects-27-desert-storm-trading-cards/id394775318?i=1000803834537";
const MISSING: &str =
    "https://podcasts.apple.com/us/podcast/99-invisible/id394775318?i=1000000000000";
const PUBLIC_HTML: &str =
    include_str!("../../../fixtures/extractors/apple_podcasts/public_episode.html");
const PAID_HTML: &str =
    include_str!("../../../fixtures/extractors/apple_podcasts/subscriber_episode.html");
const MISSING_HTML: &str =
    include_str!("../../../fixtures/extractors/apple_podcasts/missing_episode.html");

struct Page<'a> {
    url: &'a str,
    status: u16,
    body: &'a str,
    retry_after: Option<&'a str>,
    apple_cookie: Option<&'a str>,
    calls: AtomicUsize,
}

impl<'a> Page<'a> {
    fn new(url: &'a str, status: u16, body: &'a str) -> Self {
        Self {
            url,
            status,
            body,
            retry_after: None,
            apple_cookie: None,
            calls: AtomicUsize::new(0),
        }
    }
}

#[async_trait::async_trait]
impl ExtractorHttpClient for Page<'_> {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        assert_eq!(self.calls.fetch_add(1, Ordering::Relaxed), 0, "sem replay");
        assert_eq!(request.url, self.url);
        assert_eq!(
            request.headers.get("user-agent").map(String::as_str),
            Some("Savor/1.0")
        );
        assert_eq!(
            request.headers.get("cookie").map(String::as_str),
            self.apple_cookie
        );
        let mut response = ExtractorHttpResponse {
            status_code: self.status,
            body: self.body.replace("\r\n", "\n").into_bytes(),
            final_url: self.url.into(),
            ..Default::default()
        };
        if let Some(value) = self.retry_after {
            response.headers.insert("retry-after".into(), value.into());
        }
        Ok(response)
    }
}

#[tokio::test]
async fn apple_podcasts_publico_usa_enclosure_e_cookie_so_na_pagina() {
    let temp = tempfile::tempdir().expect("diretório temporário");
    let file = temp.path().join("cookies.txt");
    std::fs::write(&file, "# Netscape HTTP Cookie File\npodcasts.apple.com\tFALSE\t/\tTRUE\t0\tapple_session\tINVENTADO-APPLE\nmgln.ai\tFALSE\t/\tTRUE\t0\tpublisher_session\tINVENTADO-CDN\n")
        .expect("cookies inventados");
    let cookies = NetscapeExtractorCookieStore::from_file(&file).expect("cookies Netscape");
    let http = Page {
        apple_cookie: Some("apple_session=INVENTADO-APPLE"),
        ..Page::new(PUBLIC, 200, PUBLIC_HTML)
    };
    let ctx = ExtractContext {
        http: &http,
        cookies: &cookies,
        ..Default::default()
    };
    let input = PUBLIC.replace("podcasts.apple.com", "itunes.apple.com") + "&utm=test#fragment";
    let url = CanonicalUrl::parse(&input).expect("URL de teste");
    let extractor = ApplePodcastsExtractor::new();
    assert_eq!(extractor.matches(&url), MatchScore::Exact(100));
    let resource = extractor.resolve(ctx, url).await.expect("episódio público");
    assert_eq!(resource.canonical_url.as_str(), PUBLIC);
    assert_eq!(resource.identity.content_id.as_str(), "1000803664923");
    assert_eq!(resource.title, "Lawyer Up");
    assert_eq!(resource.kind, MediaKind::Audio);
    assert_eq!(resource.formats.len(), 1);
    let format = &resource.formats[0];
    assert_eq!(format.ext, "mp3");
    assert_eq!(format.protocol, Protocol::Direct);
    assert_eq!(
        format.url.as_ref().expect("enclosure").as_str(),
        "https://mgln.ai/e/2/dts.podtrac.com/redirect.mp3/stitcher.simplecastaudio.com/3bb687b0-04af-4257-90f1-39eef4e631b6/episodes/b7a207cb-91f6-45dd-845f-7355bf152a0c/audio/128/default.mp3?aid=rss_feed&awCollectionId=3bb687b0-04af-4257-90f1-39eef4e631b6&awEpisodeId=b7a207cb-91f6-45dd-845f-7355bf152a0c&feed=BqbsxVfO",
    );
    assert!(format.http_headers.is_none());
    assert!(!serde_json::to_string(&resource)
        .expect("recurso JSON")
        .contains("INVENTADO"));
    assert_eq!(http.calls.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn apple_podcasts_recusa_assinatura_programa_inteiro_e_apple_music() {
    let extractor = ApplePodcastsExtractor::new();
    let http = Page::new(PAID, 200, PAID_HTML);
    let ctx = ExtractContext {
        http: &http,
        ..Default::default()
    };
    let error = extractor
        .resolve(ctx, CanonicalUrl::parse(PAID).expect("URL"))
        .await
        .expect_err("assinatura");
    assert!(
        matches!(error, ExtractError::AuthenticationRequired(msg) if msg.contains("exclusivo para assinantes"))
    );
    assert_eq!(http.calls.load(Ordering::Relaxed), 1);

    for (raw, category, message) in [
        (
            "https://podcasts.apple.com/us/podcast/99-invisible/id394775318",
            ErrorCategory::Unsupported,
            "Programa inteiro ainda não suportado",
        ),
        (
            "https://music.apple.com/us/album/1989/1440935467",
            ErrorCategory::Drm,
            "O Apple Music protege",
        ),
        (
            "https://itunes.apple.com/us/album/1989/id1440935467",
            ErrorCategory::Drm,
            "O Apple Music protege",
        ),
        (
            "https://podcasts.apple.com.example.org/us/podcast/id394775318?i=10",
            ErrorCategory::Unsupported,
            "ainda não suportado",
        ),
        (
            "https://podcasts.apple.com/us/podcast/id394775318?i=1&i=2",
            ErrorCategory::Unsupported,
            "Identificador de episódio",
        ),
    ] {
        let error: SavorError = extractor
            .resolve(
                ExtractContext::default(),
                CanonicalUrl::parse(raw).expect("URL"),
            )
            .await
            .expect_err("recusa antes da rede")
            .into();
        assert_eq!(error.category, category, "{raw}: {error}");
        assert!(error.to_string().contains(message), "{raw}: {error}");
    }
}

#[tokio::test]
async fn apple_podcasts_erros_http_e_episodio_ausente_sem_retry() {
    let extractor = ApplePodcastsExtractor::new();
    for (status, body, retry, category, message) in [
        (
            200,
            MISSING_HTML,
            None,
            ErrorCategory::Extract,
            "Episódio não encontrado",
        ),
        (
            404,
            "",
            None,
            ErrorCategory::Extract,
            "Episódio não encontrado",
        ),
        (
            410,
            "",
            None,
            ErrorCategory::Extract,
            "Episódio não encontrado",
        ),
        (429, "", Some("27"), ErrorCategory::RateLimit, "27 segundos"),
        (
            429,
            "",
            Some("Wed, 02 Dec 2026 17:00:00 GMT"),
            ErrorCategory::RateLimit,
            "02 Dec 2026 17:00:00 GMT",
        ),
        (503, "", None, ErrorCategory::Network, "HTTP 503"),
        (400, "", None, ErrorCategory::Network, "HTTP 400"),
        (403, "", None, ErrorCategory::Auth, "recusou o acesso"),
    ] {
        let http = Page {
            retry_after: retry,
            ..Page::new(MISSING, status, body)
        };
        let ctx = ExtractContext {
            http: &http,
            ..Default::default()
        };
        let error: SavorError = extractor
            .resolve(ctx, CanonicalUrl::parse(MISSING).expect("URL"))
            .await
            .expect_err("falha ao abrir episódio")
            .into();
        assert_eq!(error.category, category, "HTTP {status}: {error}");
        assert!(
            error.to_string().contains(message),
            "HTTP {status}: {error}"
        );
        assert_eq!(http.calls.load(Ordering::Relaxed), 1);
    }
}
