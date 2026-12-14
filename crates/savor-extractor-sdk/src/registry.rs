use savor_domain::errors::ExtractError;
use savor_domain::urls::CanonicalUrl;

use crate::{Extractor, MatchScore};

/// Registro que gerencia e roteia instâncias de extractors.
#[derive(Default)]
pub struct ExtractorRegistry {
    extractors: Vec<Box<dyn Extractor>>,
}

impl ExtractorRegistry {
    /// Cria um novo registro vazio.
    pub fn new() -> Self {
        Self {
            extractors: Vec::new(),
        }
    }

    /// Registra um novo extractor.
    pub fn register(&mut self, extractor: Box<dyn Extractor>) {
        self.extractors.push(extractor);
    }

    /// Resolve qual extractor deve ser utilizado para a URL dada.
    /// Retorna erro se nenhum extractor suportar a URL, ou se houver um empate no maior MatchScore.
    pub fn resolve_extractor(&self, url: &CanonicalUrl) -> Result<&dyn Extractor, ExtractError> {
        let mut best_score = MatchScore::None;
        let mut candidates: Vec<&dyn Extractor> = Vec::new();

        for extractor in &self.extractors {
            let score = extractor.matches(url);
            if score.is_match() {
                match score.cmp(&best_score) {
                    std::cmp::Ordering::Greater => {
                        best_score = score;
                        candidates.clear();
                        candidates.push(extractor.as_ref());
                    }
                    std::cmp::Ordering::Equal => candidates.push(extractor.as_ref()),
                    std::cmp::Ordering::Less => {}
                }
            }
        }

        if candidates.is_empty() {
            return Err(ExtractError::UnsupportedUrl(format!(
                "Nenhum extractor suporta a URL: {}",
                url.as_str()
            )));
        }

        if candidates.len() > 1 {
            let ids: Vec<String> = candidates
                .iter()
                .map(|e| e.descriptor().id.as_str().to_string())
                .collect();
            return Err(ExtractError::RegistryConflict(format!(
                "Empate detectado para a URL {}. Extractors conflitantes: {}",
                url.as_str(),
                ids.join(", ")
            )));
        }

        Ok(candidates[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ExtractContext, ExtractorDescriptor, RefreshRequest, RefreshedMedia};
    use async_trait::async_trait;
    use savor_domain::identifiers::ExtractorId;
    use savor_domain::resource::ResolvedResource;

    struct FakeExtractor {
        descriptor: ExtractorDescriptor,
        score_to_return: MatchScore,
    }

    impl FakeExtractor {
        fn new(id: &str, score: MatchScore) -> Self {
            Self {
                descriptor: ExtractorDescriptor::new(
                    ExtractorId::parse(id).unwrap(),
                    id,
                    "1.0",
                    vec![],
                ),
                score_to_return: score,
            }
        }
    }

    #[async_trait]
    impl Extractor for FakeExtractor {
        fn descriptor(&self) -> &ExtractorDescriptor {
            &self.descriptor
        }

        fn matches(&self, _url: &CanonicalUrl) -> MatchScore {
            self.score_to_return
        }

        async fn resolve(
            &self,
            _ctx: ExtractContext<'_>,
            _url: CanonicalUrl,
        ) -> Result<ResolvedResource, ExtractError> {
            unimplemented!()
        }

        async fn refresh_media_url(
            &self,
            _ctx: ExtractContext<'_>,
            _request: RefreshRequest,
        ) -> Result<RefreshedMedia, ExtractError> {
            unimplemented!()
        }
    }

    #[test]
    fn test_resolve_extractor_success() {
        let mut registry = ExtractorRegistry::new();
        registry.register(Box::new(FakeExtractor::new("gen", MatchScore::Low(10))));
        registry.register(Box::new(FakeExtractor::new("spec", MatchScore::High(50))));
        registry.register(Box::new(FakeExtractor::new("none", MatchScore::None)));

        let url = CanonicalUrl::parse("https://example.com").unwrap();
        let ext = registry
            .resolve_extractor(&url)
            .map_err(|e| format!("{e:?}"))
            .unwrap();

        assert_eq!(ext.descriptor().id.as_str(), "spec");
    }

    #[test]
    fn test_resolve_extractor_unsupported() {
        let mut registry = ExtractorRegistry::new();
        registry.register(Box::new(FakeExtractor::new("none1", MatchScore::None)));
        registry.register(Box::new(FakeExtractor::new("none2", MatchScore::None)));

        let url = CanonicalUrl::parse("https://example.com").unwrap();
        let result = registry.resolve_extractor(&url);
        let err = match result {
            Err(e) => e,
            Ok(_) => panic!("Expected error, got Ok"),
        };

        match err {
            ExtractError::UnsupportedUrl(_) => {}
            _ => panic!("Expected UnsupportedUrl"),
        }
    }

    #[test]
    fn test_resolve_extractor_conflict() {
        let mut registry = ExtractorRegistry::new();
        registry.register(Box::new(FakeExtractor::new("ext1", MatchScore::High(100))));
        registry.register(Box::new(FakeExtractor::new("ext2", MatchScore::High(100))));
        registry.register(Box::new(FakeExtractor::new("ext3", MatchScore::Low(50))));

        let url = CanonicalUrl::parse("https://example.com").unwrap();
        let result = registry.resolve_extractor(&url);
        let err = match result {
            Err(e) => e,
            Ok(_) => panic!("Expected error, got Ok"),
        };

        match err {
            ExtractError::RegistryConflict(msg) => {
                assert!(msg.contains("ext1"));
                assert!(msg.contains("ext2"));
            }
            _ => panic!("Expected RegistryConflict"),
        }
    }
}
