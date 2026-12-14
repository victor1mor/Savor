#![allow(clippy::expect_used)]

use savor_domain::{errors::ExtractError, urls::CanonicalUrl};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorHttpClient, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore,
};
use savor_extractors::DeezerExtractor;

#[tokio::test]
async fn deezer_catalogo_recusa_drm_sem_rede() {
    let extractor = DeezerExtractor::new();
    for route in ["track", "album", "playlist", "artist", "br/track"] {
        let url = CanonicalUrl::parse(&format!("https://www.deezer.com/{route}/3135556"))
            .expect("URL de teste");
        assert_eq!(extractor.matches(&url), MatchScore::Exact(100));
        let result = extractor.resolve(ExtractContext::default(), url).await;
        assert!(
            matches!(result, Err(ExtractError::DrmProtected(_))),
            "{route}: {result:?}"
        );
    }
}

#[tokio::test]
async fn deezer_rotas_desconhecidas_e_host_externo() {
    let extractor = DeezerExtractor::new();
    for (raw, expected) in [
        (
            "https://www.deezer.com/en/search/rock",
            MatchScore::Exact(100),
        ),
        ("https://www.deezer.com/track/abc", MatchScore::Exact(100)),
        (
            "https://www.deezer.com/album/123/depois",
            MatchScore::Exact(100),
        ),
        ("https://deezer.com.example.org/track/1", MatchScore::None),
    ] {
        let url = CanonicalUrl::parse(raw).expect("URL de teste");
        assert_eq!(extractor.matches(&url), expected);
        let result = extractor.resolve(ExtractContext::default(), url).await;
        assert!(
            matches!(result, Err(ExtractError::UnsupportedUrl(message)) if message.contains("ainda não suportado")),
            "{raw}"
        );
    }
}

struct Redirect<'a> {
    input: &'a str,
    target: &'a str,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for Redirect<'_> {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        assert_eq!(request.url, self.input);
        assert_eq!(
            request.headers.get("range").map(String::as_str),
            Some("bytes=0-0")
        );
        assert!(!request.headers.contains_key("cookie"));
        Ok(ExtractorHttpResponse {
            status_code: 200,
            final_url: self.target.to_string(),
            ..Default::default()
        })
    }
}

#[tokio::test]
async fn deezer_link_curto_classifica_apenas_destino_do_deezer() {
    let extractor = DeezerExtractor::new();
    for (input, target, drm) in [
        (
            "https://deezer.page.link/teste",
            "https://www.deezer.com/br/album/123",
            true,
        ),
        (
            "https://dzr.page.link/teste",
            "https://www.deezer.com/artist/12",
            true,
        ),
        (
            "https://link.deezer.com/s/teste",
            "https://example.org/en/track/1",
            false,
        ),
        (
            "https://link.deezer.com/s/teste",
            "https://www.deezer.com/404",
            false,
        ),
    ] {
        let http = Redirect { input, target };
        let ctx = ExtractContext {
            http: &http,
            ..Default::default()
        };
        let url = CanonicalUrl::parse(input).expect("URL de teste");
        assert_eq!(extractor.matches(&url), MatchScore::Exact(100));
        let error = extractor
            .resolve(ctx, url)
            .await
            .expect_err("link curto recusado");
        if drm {
            assert!(
                matches!(error, ExtractError::DrmProtected(_)),
                "{target}: {error:?}"
            );
        } else {
            assert!(
                matches!(error, ExtractError::UnsupportedUrl(_)),
                "{target}: {error:?}"
            );
        }
    }
}
