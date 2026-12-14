use savor_domain::urls::CanonicalUrl;
use savor_extractor_sdk::{Extractor, MatchScore};

/// Harness unificado para testar extractors contra baterias de testes padronizadas.
pub struct ExtractorHarness {
    extractor: Box<dyn Extractor>,
}

impl ExtractorHarness {
    /// Inicia o harness para um dado extractor
    pub fn new(extractor: Box<dyn Extractor>) -> Self {
        Self { extractor }
    }

    /// Testa se uma URL dá match com o score esperado
    #[allow(clippy::panic)] // Test harness: assertion failure is its explicit contract.
    pub fn assert_match(&self, url_str: &str, expected_score: MatchScore) {
        let url = CanonicalUrl::parse(url_str)
            .unwrap_or_else(|_| panic!("URL inválida para teste: {url_str}"));

        let score = self.extractor.matches(&url);
        assert_eq!(
            score, expected_score,
            "Match falhou para {url_str}. Esperado: {expected_score:?}, Atual: {score:?}"
        );
    }

    /// Testa se uma URL é explicitamente ignorada (MatchScore::None)
    pub fn assert_no_match(&self, url_str: &str) {
        self.assert_match(url_str, MatchScore::None);
    }

    // Futuras expansões:
    // pub async fn assert_resolution_offline(fixture: &str, expected_title: &str)
}
