#![allow(clippy::expect_used)]

use savor_domain::{errors::ExtractError, urls::CanonicalUrl};
use savor_extractor_sdk::{ExtractContext, Extractor, MatchScore};
use savor_extractors::SpotifyExtractor;

#[tokio::test]
async fn spotify_rotas_conhecidas_recusam_drm_sem_rede() {
    let extractor = SpotifyExtractor::new();
    for route in [
        "track",
        "album",
        "playlist",
        "artist",
        "episode",
        "show",
        "intl-pt/track",
        "embed/episode",
    ] {
        let url = CanonicalUrl::parse(&format!(
            "https://open.spotify.com/{route}/4cOdK2wGLETKBW3PvgPWqT?si=abc"
        ))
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
async fn spotify_rotas_desconhecidas_e_host_externo() {
    let extractor = SpotifyExtractor::new();
    for (raw, expected) in [
        (
            "https://open.spotify.com/search/rock",
            MatchScore::Exact(100),
        ),
        (
            "https://open.spotify.com/track/abc/depois",
            MatchScore::Exact(100),
        ),
        ("https://open.spotify.com/track/", MatchScore::Exact(100)),
        ("https://spotify.link/abc", MatchScore::Exact(100)),
        (
            "https://open.spotify.com.example.org/track/abc",
            MatchScore::None,
        ),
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
