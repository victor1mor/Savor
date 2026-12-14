# Contratos Públicos do Core

Os nomes são normativos conceitualmente; ajustes sintáticos exigem ADR.

```rust
#[async_trait]
pub trait Extractor: Send + Sync {
    fn descriptor(&self) -> &ExtractorDescriptor;
    fn matches(&self, url: &CanonicalUrl) -> MatchScore;
    async fn resolve(&self, ctx: ExtractContext<'_>, url: CanonicalUrl)
        -> Result<ResolvedResource, ExtractError>;
    async fn refresh_media_url(&self, ctx: ExtractContext<'_>, request: RefreshRequest)
        -> Result<RefreshedMedia, ExtractError>;
}

#[async_trait]
pub trait Downloader: Send + Sync {
    fn supports(&self, protocol: Protocol) -> bool;
    async fn transfer(&self, ctx: TransferContext<'_>, artifact: PlannedArtifact)
        -> Result<TransferReport, DownloadError>;
}

#[async_trait]
pub trait MediaBackend: Send + Sync {
    async fn probe(&self, input: &Path) -> Result<MediaProbe, MediaError>;
    async fn execute(&self, operation: MediaOperation) -> Result<MediaOutput, MediaError>;
}

#[async_trait]
pub trait JobRepository: Send + Sync {
    async fn create_plan(&self, plan: &DownloadPlan) -> Result<(), StorageError>;
    async fn lease_next(&self, worker: WorkerId, ttl: Duration) -> Result<Option<Job>, StorageError>;
    async fn checkpoint(&self, checkpoint: JobCheckpoint) -> Result<(), StorageError>;
    async fn transition(&self, transition: JobTransition) -> Result<(), StorageError>;
}

#[async_trait]
pub trait JavaScriptRuntime: Send + Sync {
    async fn evaluate(&self, request: JsRequest) -> Result<JsValue, JsError>;
}
```

## Contextos por capacidade

Extractors não recebem objetos globais. `ExtractContext` expõe interfaces limitadas: HTTP, cookies autorizados, relógio, cache namespaced e JS sandbox. Nenhuma capacidade de filesystem ou processo é entregue por padrão.

## Compatibilidade

Tipos públicos serializáveis incluem `schema_version`. Campos novos são opcionais durante a série 1.x. Remoções exigem major version.
