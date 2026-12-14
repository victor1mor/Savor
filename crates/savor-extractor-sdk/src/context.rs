use std::collections::BTreeMap;
use std::time::Duration;

use savor_domain::errors::{ExtractError, SavorError};

/// Requisição HTTP limitada que um extractor pode emitir através do host.
///
/// Extractors não recebem um cliente de rede do sistema: o host continua sendo
/// responsável por TLS, SSRF, redirects e limites de resposta.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractorHttpRequest {
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<Vec<u8>>,
    pub timeout: Option<Duration>,
}

impl ExtractorHttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            headers: BTreeMap::new(),
            body: None,
            timeout: None,
        }
    }

    pub fn post(url: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            url: url.into(),
            headers: BTreeMap::new(),
            body: Some(body),
            timeout: None,
        }
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers
            .insert(name.into().to_ascii_lowercase(), value.into());
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

/// Resposta HTTP devolvida pelo host ao extractor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractorHttpResponse {
    pub status_code: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
    pub final_url: String,
}

impl ExtractorHttpResponse {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status_code)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

/// Interface para interagir com o cliente HTTP do Savor, sem acesso livre.
#[async_trait::async_trait]
pub trait ExtractorHttpClient: Send + Sync {
    /// Obtém uma página ou documento público pela rede controlada do host.
    async fn get(
        &self,
        _request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        Err(ExtractError::Core(SavorError::unsupported(
            "EXTRACT_HTTP_UNAVAILABLE",
            "This extractor execution has no HTTP capability",
        )))
    }

    /// Envia uma requisição POST pela rede controlada do host (ex: endpoints JSON de API).
    async fn post(
        &self,
        _request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        Err(ExtractError::Core(SavorError::unsupported(
            "EXTRACT_HTTP_UNAVAILABLE",
            "This extractor execution has no HTTP POST capability",
        )))
    }
}

/// Interface para interagir com o store de cookies isolado do Extractor.
pub trait ExtractorCookieStore: Send + Sync {
    /// Retorna o valor do cabeçalho HTTP `Cookie` (ex: `a=1; b=2`) apenas para os cookies
    /// escopados para a URL solicitada, ou `None` em modo anônimo / sem correspondência.
    fn cookie_header_for_url(&self, _url: &str) -> Option<String> {
        None
    }
}

/// Interface para obter o tempo (permitindo fakes em testes).
pub trait ExtractorClock: Send + Sync {
    fn now(&self) -> std::time::SystemTime;
}

/// Interface para o sandbox JS (QuickJS isolado).
pub trait ExtractorJsSandbox: Send + Sync {
    // eval_script, etc
}

/// Contexto que provê capacidades isoladas ao extrator (HTTP, Cache, Cookies, etc).
#[derive(Clone)]
pub struct ExtractContext<'a> {
    /// User-agent configurado para a requisição.
    pub user_agent: Option<&'a str>,
    /// Timeout opcional da requisição.
    pub timeout: Option<Duration>,
    /// Cliente HTTP isolado.
    pub http: &'a dyn ExtractorHttpClient,
    /// Armazenamento de cookies do extractor.
    pub cookies: &'a dyn ExtractorCookieStore,
    /// Acesso ao cache namespaced.
    pub cache: &'a dyn crate::ExtractorCache,
    /// Relógio (pode ser fakeado em testes).
    pub clock: &'a dyn ExtractorClock,
    /// Execução de código JS opcional.
    pub js: Option<&'a dyn ExtractorJsSandbox>,
}

struct DummyHttp;
impl ExtractorHttpClient for DummyHttp {}
static DUMMY_HTTP: DummyHttp = DummyHttp;

struct DummyCookie;
impl ExtractorCookieStore for DummyCookie {}
static DUMMY_COOKIE: DummyCookie = DummyCookie;

struct DummyCache;
#[async_trait::async_trait]
impl crate::ExtractorCache for DummyCache {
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
static DUMMY_CACHE: DummyCache = DummyCache;

struct DummyClock;
impl ExtractorClock for DummyClock {
    fn now(&self) -> std::time::SystemTime {
        std::time::SystemTime::UNIX_EPOCH
    }
}
static DUMMY_CLOCK: DummyClock = DummyClock;

impl Default for ExtractContext<'static> {
    fn default() -> Self {
        Self {
            user_agent: None,
            timeout: None,
            http: &DUMMY_HTTP,
            cookies: &DUMMY_COOKIE,
            cache: &DUMMY_CACHE,
            clock: &DUMMY_CLOCK,
            js: None,
        }
    }
}
