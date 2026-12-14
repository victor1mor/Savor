use async_trait::async_trait;
use std::time::Duration;

/// Interface de cache namespaced por extractor.
/// Cada extractor enxerga apenas suas próprias chaves (prefixadas internamente por extractor_id).
#[async_trait]
pub trait ExtractorCache: Send + Sync {
    /// Salva um valor no cache.
    async fn set(
        &self,
        key: &str,
        value: &[u8],
        ttl: Duration,
    ) -> Result<(), savor_domain::errors::SavorError>;

    /// Recupera um valor do cache, se existir e não estiver expirado.
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, savor_domain::errors::SavorError>;

    /// Deleta um valor do cache.
    async fn delete(&self, key: &str) -> Result<(), savor_domain::errors::SavorError>;
}
