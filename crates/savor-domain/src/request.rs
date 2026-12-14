//! DownloadRequest: Entrada imutável do pipeline de download do Savor.

use serde::{Deserialize, Serialize};

use crate::errors::{ErrorCategory, SavorError, SavorResult};
use crate::ids::RequestId;
use crate::policies::{ConcurrencyPolicy, FormatPolicy, RequestSource, RetryPolicy};
use crate::urls::CanonicalUrl;

/// Versão padrão do schema do DownloadRequest.
pub const DEFAULT_DOWNLOAD_REQUEST_SCHEMA_VERSION: u32 = 1;

/// Entrada imutável contendo URLs, políticas, autenticação, destino e origem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DownloadRequest {
    /// Versão do schema de dados para compatibilidade.
    pub schema_version: u32,
    /// Identificador único da solicitação.
    pub id: RequestId,
    /// Lista de URLs canônicas a serem processadas/baixadas (deve conter ao menos 1 URL).
    pub urls: Vec<CanonicalUrl>,
    /// Diretório de destino customizado (se não especificado, usa a configuração padrão).
    pub output_dir: Option<String>,
    /// Template de nome de arquivo (ex: `%(title)s [%(id)s].%(ext)s`).
    pub output_template: Option<String>,
    /// Política de formato/qualidade desejada.
    pub format_policy: FormatPolicy,
    /// Política de retentativas.
    pub retry_policy: RetryPolicy,
    /// Política de concorrência e limites.
    pub concurrency_policy: ConcurrencyPolicy,
    /// Nome do perfil de autenticação Netscape/cookies (se aplicável).
    pub auth_profile: Option<String>,
    /// Origem do pedido de download.
    pub request_source: RequestSource,
    /// Opções extras arbitrárias passadas no pedido.
    pub extra_options: serde_json::Value,
}

impl DownloadRequest {
    /// Inicia a construção de um `DownloadRequest` via Builder.
    pub fn builder() -> DownloadRequestBuilder {
        DownloadRequestBuilder::default()
    }
}

/// Builder com validação de invariantes para `DownloadRequest`.
#[derive(Debug, Clone, Default)]
pub struct DownloadRequestBuilder {
    id: Option<RequestId>,
    urls: Vec<CanonicalUrl>,
    output_dir: Option<String>,
    output_template: Option<String>,
    format_policy: Option<FormatPolicy>,
    retry_policy: Option<RetryPolicy>,
    concurrency_policy: Option<ConcurrencyPolicy>,
    auth_profile: Option<String>,
    request_source: Option<RequestSource>,
    extra_options: Option<serde_json::Value>,
}

impl DownloadRequestBuilder {
    /// Cria um novo builder vazio.
    pub fn new() -> Self {
        Self::default()
    }

    /// Define o identificador único da requisição.
    pub fn id(&mut self, id: RequestId) -> &mut Self {
        self.id = Some(id);
        self
    }

    /// Adiciona uma URL canônica à requisição.
    pub fn url(&mut self, url: CanonicalUrl) -> &mut Self {
        self.urls.push(url);
        self
    }

    /// Adiciona uma URL canônica via conversão de string.
    pub fn url_str(&mut self, url: &str) -> SavorResult<&mut Self> {
        let canonical = CanonicalUrl::parse(url)?;
        self.urls.push(canonical);
        Ok(self)
    }

    /// Define a lista de URLs canônicas.
    pub fn urls(&mut self, urls: Vec<CanonicalUrl>) -> &mut Self {
        self.urls = urls;
        self
    }

    /// Define o diretório de saída.
    pub fn output_dir(&mut self, dir: impl Into<String>) -> &mut Self {
        self.output_dir = Some(dir.into());
        self
    }

    /// Define o template do nome do arquivo de saída.
    pub fn output_template(&mut self, template: impl Into<String>) -> &mut Self {
        self.output_template = Some(template.into());
        self
    }

    /// Define a política de seleção de formato.
    pub fn format_policy(&mut self, policy: FormatPolicy) -> &mut Self {
        self.format_policy = Some(policy);
        self
    }

    /// Define a política de retentativas.
    pub fn retry_policy(&mut self, policy: RetryPolicy) -> &mut Self {
        self.retry_policy = Some(policy);
        self
    }

    /// Define a política de concorrência.
    pub fn concurrency_policy(&mut self, policy: ConcurrencyPolicy) -> &mut Self {
        self.concurrency_policy = Some(policy);
        self
    }

    /// Define o perfil de autenticação a ser utilizado.
    pub fn auth_profile(&mut self, profile: impl Into<String>) -> &mut Self {
        self.auth_profile = Some(profile.into());
        self
    }

    /// Define a origem da solicitação.
    pub fn request_source(&mut self, source: RequestSource) -> &mut Self {
        self.request_source = Some(source);
        self
    }

    /// Define opções extras em formato JSON.
    pub fn extra_options(&mut self, options: serde_json::Value) -> &mut Self {
        self.extra_options = Some(options);
        self
    }

    /// Valida invariantes e constrói a instância de `DownloadRequest`.
    pub fn build(&mut self) -> SavorResult<DownloadRequest> {
        if self.urls.is_empty() {
            return Err(SavorError::new(
                "EMPTY_URLS",
                ErrorCategory::Input,
                "O DownloadRequest deve conter ao menos uma URL válida",
            ));
        }

        if let Some(ref dir) = self.output_dir {
            if dir.trim().is_empty() {
                return Err(SavorError::new(
                    "INVALID_OUTPUT_DIR",
                    ErrorCategory::Input,
                    "O diretório de saída não pode ser uma string vazia",
                ));
            }
        }

        Ok(DownloadRequest {
            schema_version: DEFAULT_DOWNLOAD_REQUEST_SCHEMA_VERSION,
            id: self.id.unwrap_or_default(),
            urls: self.urls.clone(),
            output_dir: self.output_dir.clone(),
            output_template: self.output_template.clone(),
            format_policy: self.format_policy.clone().unwrap_or_default(),
            retry_policy: self.retry_policy.clone().unwrap_or_default(),
            concurrency_policy: self.concurrency_policy.clone().unwrap_or_default(),
            auth_profile: self.auth_profile.clone(),
            request_source: self.request_source.clone().unwrap_or_default(),
            extra_options: self
                .extra_options
                .clone()
                .unwrap_or_else(|| serde_json::json!({})),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn test_valid_download_request_builder() {
        let mut builder = DownloadRequest::builder();
        let request = builder
            .url_str("https://example.com/watch?v=123")
            .unwrap()
            .output_dir("/downloads")
            .format_policy(FormatPolicy::AudioOnly)
            .request_source(RequestSource::Cli)
            .build()
            .expect("Deve construir request válido");

        assert_eq!(request.urls.len(), 1);
        assert_eq!(request.output_dir.as_deref(), Some("/downloads"));
        assert_eq!(request.format_policy, FormatPolicy::AudioOnly);
        assert_eq!(request.request_source, RequestSource::Cli);
        assert_eq!(request.schema_version, 1);
    }

    #[test]
    fn test_download_request_requires_at_least_one_url() {
        let res = DownloadRequest::builder().build();
        assert!(res.is_err());
        let err = res.unwrap_err();
        assert_eq!(err.code.as_str(), "EMPTY_URLS");
    }

    #[test]
    fn test_download_request_empty_output_dir_fails() {
        let mut builder = DownloadRequest::builder();
        let res = builder
            .url_str("https://example.com/video")
            .unwrap()
            .output_dir("   ")
            .build();

        assert!(res.is_err());
        assert_eq!(res.unwrap_err().code.as_str(), "INVALID_OUTPUT_DIR");
    }

    #[test]
    fn test_download_request_serde_roundtrip() {
        let mut builder = DownloadRequest::builder();
        let req = builder
            .url_str("https://example.com/video")
            .unwrap()
            .auth_profile("my_cookies")
            .build()
            .unwrap();

        let json = serde_json::to_string(&req).expect("Deve serializar para JSON");
        let deserialized: DownloadRequest =
            serde_json::from_str(&json).expect("Deve deserializar de JSON");

        assert_eq!(req, deserialized);
    }
}
