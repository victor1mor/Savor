#![deny(unsafe_code)]

//! Modelos de requisição/resposta HTTP e a trait soberana `HttpClient`.

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use savor_domain::errors::SavorResult;

/// Métodos HTTP suportados pelo Savor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HttpMethod {
    /// Requisição GET.
    Get,
    /// Requisição POST.
    Post,
    /// Requisição PUT.
    Put,
    /// Requisição DELETE.
    Delete,
    /// Requisição HEAD.
    Head,
    /// Requisição OPTIONS.
    Options,
    /// Requisição PATCH.
    Patch,
}

impl fmt::Display for HttpMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Get => write!(f, "GET"),
            Self::Post => write!(f, "POST"),
            Self::Put => write!(f, "PUT"),
            Self::Delete => write!(f, "DELETE"),
            Self::Head => write!(f, "HEAD"),
            Self::Options => write!(f, "OPTIONS"),
            Self::Patch => write!(f, "PATCH"),
        }
    }
}

/// Coleção de cabeçalhos (headers) HTTP com busca case-insensitive.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpHeaders {
    inner: HashMap<String, String>,
}

impl HttpHeaders {
    /// Cria uma nova coleção de cabeçalhos vazia.
    pub fn new() -> Self {
        Self {
            inner: HashMap::new(),
        }
    }

    /// Insere ou atualiza um cabeçalho HTTP.
    pub fn insert(&mut self, name: impl Into<String>, value: impl Into<String>) {
        let name_str = name.into();
        self.inner
            .insert(name_str.to_ascii_lowercase(), value.into());
    }

    /// Obtém o valor de um cabeçalho pelo nome (case-insensitive).
    pub fn get(&self, name: &str) -> Option<&str> {
        self.inner
            .get(&name.to_ascii_lowercase())
            .map(|s| s.as_str())
    }

    /// Verifica se um cabeçalho existe (case-insensitive).
    pub fn contains_key(&self, name: &str) -> bool {
        self.inner.contains_key(&name.to_ascii_lowercase())
    }

    /// Remove um cabeçalho.
    pub fn remove(&mut self, name: &str) -> Option<String> {
        self.inner.remove(&name.to_ascii_lowercase())
    }

    /// Retorna um iterador sobre os pares (chave, valor) armazenados.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &String)> {
        self.inner.iter()
    }

    /// Quantidade de cabeçalhos armazenados.
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Retorna `true` se estiver vazio.
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
}

use crate::proxy::ProxyConfig;

/// Estrutura contendo a definição de uma requisição HTTP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpRequest {
    /// URL de destino da requisição.
    pub url: String,
    /// Método HTTP a ser utilizado.
    pub method: HttpMethod,
    /// Cabeçalhos da requisição.
    pub headers: HttpHeaders,
    /// Corpo da requisição em bytes (opcional).
    pub body: Option<Vec<u8>>,
    /// Timeout específico para esta requisição.
    pub timeout: Option<Duration>,
    /// Configuração de proxy específica para esta requisição (job level override).
    pub proxy: Option<ProxyConfig>,
}

impl HttpRequest {
    /// Cria uma nova requisição GET para a URL especificada.
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            method: HttpMethod::Get,
            headers: HttpHeaders::new(),
            body: None,
            timeout: None,
            proxy: None,
        }
    }

    /// Cria uma nova requisição POST para a URL especificada com corpo.
    pub fn post(url: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            url: url.into(),
            method: HttpMethod::Post,
            headers: HttpHeaders::new(),
            body: Some(body),
            timeout: None,
            proxy: None,
        }
    }

    /// Cria uma nova requisição HEAD para a URL especificada.
    pub fn head(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            method: HttpMethod::Head,
            headers: HttpHeaders::new(),
            body: None,
            timeout: None,
            proxy: None,
        }
    }

    /// Define o timeout para a requisição.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Define uma configuração de proxy específica para esta requisição.
    pub fn with_proxy(mut self, proxy: ProxyConfig) -> Self {
        self.proxy = Some(proxy);
        self
    }

    /// Adiciona um cabeçalho HTTP à requisição.
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.insert(name, value);
        self
    }
}

/// Resposta HTTP retornada pelo cliente de rede.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpResponse {
    /// Código de status HTTP (ex: 200, 404, 500).
    pub status_code: u16,
    /// Cabeçalhos de resposta.
    pub headers: HttpHeaders,
    /// Corpo da resposta em bytes.
    pub body: Vec<u8>,
    /// URL final (após eventuais redirecionamentos).
    pub final_url: String,
}

impl HttpResponse {
    /// Cria uma nova resposta HTTP.
    pub fn new(status_code: u16, final_url: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            status_code,
            headers: HttpHeaders::new(),
            body,
            final_url: final_url.into(),
        }
    }

    /// Verifica se a resposta foi bem-sucedida (status 2xx).
    pub fn is_success(&self) -> bool {
        (200..=299).contains(&self.status_code)
    }

    /// Adiciona um cabeçalho à resposta.
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.insert(name, value);
        self
    }
}

/// Contrato soberano do cliente HTTP do Savor.
#[async_trait]
pub trait HttpClient: Send + Sync {
    /// Executa uma requisição HTTP e retorna a resposta ou um erro do Savor.
    async fn send(&self, request: HttpRequest) -> SavorResult<HttpResponse>;

    /// Streaming transport. Existing test clients can keep implementing `send`.
    async fn send_stream(&self, request: HttpRequest) -> SavorResult<HttpStreamResponse> {
        let response = self.send(request).await?;
        Ok(HttpStreamResponse {
            status_code: response.status_code,
            headers: response.headers,
            body: Box::pin(futures_util::stream::once(async { Ok(response.body) })),
        })
    }
}

/// Headers and a bounded-memory stream, independent of the HTTP adapter.
pub struct HttpStreamResponse {
    pub status_code: u16,
    pub headers: HttpHeaders,
    pub body: std::pin::Pin<Box<dyn futures_util::Stream<Item = SavorResult<Vec<u8>>> + Send>>,
}

impl HttpStreamResponse {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status_code)
    }
}
