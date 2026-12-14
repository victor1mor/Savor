//! Convenções de erro, Result e taxonomia do Savor.

use std::fmt;

/// Taxonomia soberana de categorias de erro do Savor.
///
/// Conforme especificado no documento 25_OBSERVABILIDADE_E_ERROS.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCategory {
    Input,
    Config,
    Unsupported,
    Auth,
    Network,
    RateLimit,
    Extract,
    Format,
    Drm,
    Storage,
    Download,
    Integrity,
    Media,
    Plugin,
    Internal,
}

impl ErrorCategory {
    /// Retorna o nome textual da categoria em maiúsculas.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Input => "INPUT",
            Self::Config => "CONFIG",
            Self::Unsupported => "UNSUPPORTED",
            Self::Auth => "AUTH",
            Self::Network => "NETWORK",
            Self::RateLimit => "RATE_LIMIT",
            Self::Extract => "EXTRACT",
            Self::Format => "FORMAT",
            Self::Drm => "DRM",
            Self::Storage => "STORAGE",
            Self::Download => "DOWNLOAD",
            Self::Integrity => "INTEGRITY",
            Self::Media => "MEDIA",
            Self::Plugin => "PLUGIN",
            Self::Internal => "INTERNAL",
        }
    }
}

impl fmt::Display for ErrorCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Identificador único e estável para um código de erro.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ErrorCode(pub String);

impl ErrorCode {
    pub fn new(code: impl Into<String>) -> Self {
        Self(code.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Estrutura base para erros normativos do Savor.
#[derive(Debug, Clone)]
pub struct SavorError {
    pub code: ErrorCode,
    pub category: ErrorCategory,
    pub retryable: bool,
    pub user_message: String,
    pub technical_context: Option<String>,
    pub source: Option<String>,
}

impl fmt::Display for SavorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[{}] ({}) {}",
            self.code, self.category, self.user_message
        )
    }
}

impl std::error::Error for SavorError {}

impl SavorError {
    pub fn new(
        code: impl Into<String>,
        category: ErrorCategory,
        user_message: impl Into<String>,
    ) -> Self {
        Self {
            code: ErrorCode::new(code),
            category,
            retryable: false,
            user_message: user_message.into(),
            technical_context: None,
            source: None,
        }
    }

    pub fn with_retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    pub fn with_context(mut self, context: impl Into<String>) -> Self {
        self.technical_context = Some(context.into());
        self
    }

    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }

    // Construtores auxiliares por categoria soberana

    pub fn input(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Input, user_message)
    }

    pub fn config(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Config, user_message)
    }

    pub fn unsupported(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Unsupported, user_message)
    }

    pub fn auth(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Auth, user_message)
    }

    pub fn network(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Network, user_message).with_retryable(true)
    }

    pub fn rate_limit(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::RateLimit, user_message).with_retryable(true)
    }

    pub fn extract(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Extract, user_message)
    }

    pub fn format(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Format, user_message)
    }

    pub fn drm(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Drm, user_message)
    }

    pub fn storage(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Storage, user_message)
    }

    pub fn download(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Download, user_message)
    }

    pub fn integrity(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Integrity, user_message)
    }

    pub fn media(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Media, user_message)
    }

    pub fn plugin(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Plugin, user_message)
    }

    pub fn internal(code: impl Into<String>, user_message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Internal, user_message)
    }
}

/// Alias padrão de Result para o ecossistema Savor.
pub type SavorResult<T, E = SavorError> = std::result::Result<T, E>;

/// Erros específicos do ciclo de extração (Extractors).
#[derive(Debug, Clone, thiserror::Error)]
pub enum ExtractError {
    #[error("URL não suportada: {0}")]
    UnsupportedUrl(String),
    #[error("Falha na extração de mídia: {0}")]
    ExtractionFailed(String),
    #[error("Conteúdo protegido por DRM (não suportado): {0}")]
    DrmProtected(String),
    #[error("Erro de autenticação: {0}")]
    AuthenticationRequired(String),
    #[error("Conflito no registro de extratores: {0}")]
    RegistryConflict(String),
    #[error(transparent)]
    Core(#[from] SavorError),
}

impl ExtractError {
    pub fn to_savor_error(&self) -> SavorError {
        match self {
            Self::UnsupportedUrl(msg) => SavorError::unsupported("EXTRACT_UNSUPPORTED_URL", msg)
                .with_source("ExtractError::UnsupportedUrl"),
            Self::ExtractionFailed(msg) => SavorError::extract("EXTRACT_FAILED", msg)
                .with_source("ExtractError::ExtractionFailed"),
            Self::DrmProtected(msg) => SavorError::drm("EXTRACT_DRM_PROTECTED", msg)
                .with_source("ExtractError::DrmProtected"),
            Self::AuthenticationRequired(msg) => SavorError::auth("EXTRACT_AUTH_REQUIRED", msg)
                .with_source("ExtractError::AuthenticationRequired"),
            Self::RegistryConflict(msg) => SavorError::internal("EXTRACT_REGISTRY_CONFLICT", msg)
                .with_source("ExtractError::RegistryConflict"),
            Self::Core(err) => err.clone(),
        }
    }
}

impl From<ExtractError> for SavorError {
    fn from(err: ExtractError) -> Self {
        err.to_savor_error()
    }
}

/// Erros específicos do motor de download.
#[derive(Debug, Clone, thiserror::Error)]
pub enum DownloadError {
    #[error("Erro de rede ao efetuar download: {0}")]
    Network(String),
    #[error("Integridade corrompida: {0}")]
    IntegrityCheckFailed(String),
    #[error("Download interrompido: {0}")]
    Interrupted(String),
    #[error("Download pausado cooperativamente: {0}")]
    Paused(String),
    #[error("Download cancelado: {0}")]
    Cancelled(String),
    #[error(transparent)]
    Core(#[from] SavorError),
}

impl DownloadError {
    pub fn to_savor_error(&self) -> SavorError {
        match self {
            Self::Network(msg) => SavorError::network("DOWNLOAD_NETWORK_ERROR", msg)
                .with_source("DownloadError::Network"),
            Self::IntegrityCheckFailed(msg) => {
                SavorError::integrity("DOWNLOAD_INTEGRITY_FAILED", msg)
                    .with_source("DownloadError::IntegrityCheckFailed")
            }
            Self::Interrupted(msg) => SavorError::download("DOWNLOAD_INTERRUPTED", msg)
                .with_retryable(true)
                .with_source("DownloadError::Interrupted"),
            Self::Paused(msg) => SavorError::download("DOWNLOAD_PAUSED", msg)
                .with_retryable(true)
                .with_source("DownloadError::Paused"),
            Self::Cancelled(msg) => SavorError::download("DOWNLOAD_CANCELLED", msg)
                .with_retryable(false)
                .with_source("DownloadError::Cancelled"),
            Self::Core(err) => err.clone(),
        }
    }
}

impl From<DownloadError> for SavorError {
    fn from(err: DownloadError) -> Self {
        err.to_savor_error()
    }
}

/// Erros específicos do MediaBackend (FFmpeg/Probe).
#[derive(Debug, Clone, thiserror::Error)]
pub enum MediaError {
    #[error("Backend de mídia não encontrado: {0}")]
    BackendNotFound(String),
    #[error("Falha no processamento de mídia: {0}")]
    ProcessingFailed(String),
    #[error(transparent)]
    Core(#[from] SavorError),
}

impl MediaError {
    pub fn to_savor_error(&self) -> SavorError {
        match self {
            Self::BackendNotFound(msg) => SavorError::media("MEDIA_BACKEND_NOT_FOUND", msg)
                .with_source("MediaError::BackendNotFound"),
            Self::ProcessingFailed(msg) => SavorError::media("MEDIA_PROCESSING_FAILED", msg)
                .with_source("MediaError::ProcessingFailed"),
            Self::Core(err) => err.clone(),
        }
    }
}

impl From<MediaError> for SavorError {
    fn from(err: MediaError) -> Self {
        err.to_savor_error()
    }
}

/// Erros específicos de persistência e armazenamento (SQLite).
#[derive(Debug, Clone, thiserror::Error)]
pub enum StorageError {
    #[error("Erro no banco de dados SQLite: {0}")]
    Database(String),
    #[error("Registro não encontrado: {0}")]
    NotFound(String),
    #[error("Violação de concorrência ou lease expirado: {0}")]
    ConcurrencyConflict(String),
    #[error("Erro de validação de dados/estruturas no storage: {0}")]
    ValidationError(String),
    #[error(transparent)]
    Core(#[from] SavorError),
}

impl StorageError {
    pub fn to_savor_error(&self) -> SavorError {
        match self {
            Self::Database(msg) => SavorError::storage("STORAGE_DATABASE_ERROR", msg)
                .with_source("StorageError::Database"),
            Self::NotFound(msg) => {
                SavorError::storage("STORAGE_NOT_FOUND", msg).with_source("StorageError::NotFound")
            }
            Self::ConcurrencyConflict(msg) => {
                SavorError::storage("STORAGE_CONCURRENCY_CONFLICT", msg)
                    .with_retryable(true)
                    .with_source("StorageError::ConcurrencyConflict")
            }
            Self::ValidationError(msg) => {
                SavorError::new("STORAGE_VALIDATION_ERROR", ErrorCategory::Input, msg)
                    .with_source("StorageError::ValidationError")
            }
            Self::Core(err) => err.clone(),
        }
    }
}

impl From<StorageError> for SavorError {
    fn from(err: StorageError) -> Self {
        err.to_savor_error()
    }
}

/// Erros específicos do JavaScript Runtime (QuickJS sandbox).
#[derive(Debug, Clone, thiserror::Error)]
pub enum JsError {
    #[error("Limite de execução no JS Sandbox excedido: {0}")]
    ExecutionLimitExceeded(String),
    #[error("Erro de execução no script JS: {0}")]
    RuntimeError(String),
    #[error(transparent)]
    Core(#[from] SavorError),
}

impl JsError {
    pub fn to_savor_error(&self) -> SavorError {
        match self {
            Self::ExecutionLimitExceeded(msg) => {
                SavorError::plugin("JS_EXECUTION_LIMIT_EXCEEDED", msg)
                    .with_source("JsError::ExecutionLimitExceeded")
            }
            Self::RuntimeError(msg) => {
                SavorError::plugin("JS_RUNTIME_ERROR", msg).with_source("JsError::RuntimeError")
            }
            Self::Core(err) => err.clone(),
        }
    }
}

impl From<JsError> for SavorError {
    fn from(err: JsError) -> Self {
        err.to_savor_error()
    }
}

/// Erros específicos do subsistema de configuração.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ConfigError {
    #[error("Arquivo de configuração inválido: {0}")]
    InvalidConfiguration(String),
    #[error("Chave de configuração desconhecida: {0}")]
    UnknownKey(String),
    #[error(transparent)]
    Core(#[from] SavorError),
}

impl ConfigError {
    pub fn to_savor_error(&self) -> SavorError {
        match self {
            Self::InvalidConfiguration(msg) => SavorError::config("CONFIG_INVALID", msg)
                .with_source("ConfigError::InvalidConfiguration"),
            Self::UnknownKey(msg) => {
                SavorError::config("CONFIG_UNKNOWN_KEY", msg).with_source("ConfigError::UnknownKey")
            }
            Self::Core(err) => err.clone(),
        }
    }
}

impl From<ConfigError> for SavorError {
    fn from(err: ConfigError) -> Self {
        err.to_savor_error()
    }
}

/// Erros específicos de autenticação e cookies Netscape.
#[derive(Debug, Clone, thiserror::Error)]
pub enum AuthError {
    #[error("Parser de cookie Netscape inválido: {0}")]
    InvalidCookieFormat(String),
    #[error("Sessão ou credencial expirada: {0}")]
    SessionExpired(String),
    #[error(transparent)]
    Core(#[from] SavorError),
}

impl AuthError {
    pub fn to_savor_error(&self) -> SavorError {
        match self {
            Self::InvalidCookieFormat(msg) => SavorError::auth("AUTH_INVALID_COOKIE", msg)
                .with_source("AuthError::InvalidCookieFormat"),
            Self::SessionExpired(msg) => SavorError::auth("AUTH_SESSION_EXPIRED", msg)
                .with_source("AuthError::SessionExpired"),
            Self::Core(err) => err.clone(),
        }
    }
}

impl From<AuthError> for SavorError {
    fn from(err: AuthError) -> Self {
        err.to_savor_error()
    }
}

/// Erros específicos do subsistema de rede, proxies e SSRF.
#[derive(Debug, Clone, thiserror::Error)]
pub enum NetError {
    #[error("Violação de política SSRF: {0}")]
    SsrfBlocked(String),
    #[error("Rate limit atingido: {0}")]
    RateLimited(String),
    #[error(transparent)]
    Core(#[from] SavorError),
}

impl NetError {
    pub fn to_savor_error(&self) -> SavorError {
        match self {
            Self::SsrfBlocked(msg) => {
                SavorError::network("NET_SSRF_BLOCKED", msg).with_source("NetError::SsrfBlocked")
            }
            Self::RateLimited(msg) => {
                SavorError::rate_limit("NET_RATE_LIMITED", msg).with_source("NetError::RateLimited")
            }
            Self::Core(err) => err.clone(),
        }
    }
}

impl From<NetError> for SavorError {
    fn from(err: NetError) -> Self {
        err.to_savor_error()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_categories_as_str_and_display() {
        let categories = vec![
            (ErrorCategory::Input, "INPUT"),
            (ErrorCategory::Config, "CONFIG"),
            (ErrorCategory::Unsupported, "UNSUPPORTED"),
            (ErrorCategory::Auth, "AUTH"),
            (ErrorCategory::Network, "NETWORK"),
            (ErrorCategory::RateLimit, "RATE_LIMIT"),
            (ErrorCategory::Extract, "EXTRACT"),
            (ErrorCategory::Format, "FORMAT"),
            (ErrorCategory::Drm, "DRM"),
            (ErrorCategory::Storage, "STORAGE"),
            (ErrorCategory::Download, "DOWNLOAD"),
            (ErrorCategory::Integrity, "INTEGRITY"),
            (ErrorCategory::Media, "MEDIA"),
            (ErrorCategory::Plugin, "PLUGIN"),
            (ErrorCategory::Internal, "INTERNAL"),
        ];

        assert_eq!(categories.len(), 15);

        for (cat, expected_str) in categories {
            assert_eq!(cat.as_str(), expected_str);
            assert_eq!(format!("{cat}"), expected_str);
        }
    }

    #[test]
    fn test_error_code_creation_and_display() {
        let code = ErrorCode::new("ERR_TEST_01");
        assert_eq!(code.as_str(), "ERR_TEST_01");
        assert_eq!(format!("{code}"), "ERR_TEST_01");
    }

    #[test]
    fn test_savor_error_builder_and_display() {
        let err = SavorError::new("ERR_001", ErrorCategory::Input, "Entrada inválida")
            .with_retryable(true)
            .with_context("Parâmetro 'url' ausente")
            .with_source("tests::test_savor_error_builder");

        assert_eq!(err.code.as_str(), "ERR_001");
        assert_eq!(err.category, ErrorCategory::Input);
        assert!(err.retryable);
        assert_eq!(err.user_message, "Entrada inválida");
        assert_eq!(
            err.technical_context.as_deref(),
            Some("Parâmetro 'url' ausente")
        );
        assert_eq!(
            err.source.as_deref(),
            Some("tests::test_savor_error_builder")
        );
        assert_eq!(format!("{err}"), "[ERR_001] (INPUT) Entrada inválida");
    }

    #[test]
    fn test_category_helpers() {
        let err_input = SavorError::input("INP_01", "url inválida");
        assert_eq!(err_input.category, ErrorCategory::Input);
        assert!(!err_input.retryable);

        let err_network = SavorError::network("NET_01", "timeout na conexão");
        assert_eq!(err_network.category, ErrorCategory::Network);
        assert!(err_network.retryable);

        let err_rate = SavorError::rate_limit("RAT_01", "limite de requisições excedido");
        assert_eq!(err_rate.category, ErrorCategory::RateLimit);
        assert!(err_rate.retryable);

        let err_storage = SavorError::storage("STO_01", "banco bloqueado");
        assert_eq!(err_storage.category, ErrorCategory::Storage);
    }

    #[test]
    fn test_subsystem_error_conversions() {
        // ExtractError
        let ext_err = ExtractError::UnsupportedUrl("https://exemplo.com/invalido".into());
        let savor_err: SavorError = ext_err.into();
        assert_eq!(savor_err.category, ErrorCategory::Unsupported);
        assert_eq!(savor_err.code.as_str(), "EXTRACT_UNSUPPORTED_URL");
        assert_eq!(
            savor_err.source.as_deref(),
            Some("ExtractError::UnsupportedUrl")
        );

        // DownloadError
        let dl_err = DownloadError::Network("Conexão interrompida".into());
        let savor_err: SavorError = dl_err.into();
        assert_eq!(savor_err.category, ErrorCategory::Network);
        assert!(savor_err.retryable);

        // StorageError
        let st_err = StorageError::ConcurrencyConflict("CAS mismatch".into());
        let savor_err: SavorError = st_err.into();
        assert_eq!(savor_err.category, ErrorCategory::Storage);
        assert!(savor_err.retryable);

        // NetError
        let net_err = NetError::RateLimited("429 Too Many Requests".into());
        let savor_err: SavorError = net_err.into();
        assert_eq!(savor_err.category, ErrorCategory::RateLimit);
        assert!(savor_err.retryable);
    }
}
