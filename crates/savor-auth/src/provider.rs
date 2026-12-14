#![deny(unsafe_code)]

//! Abstrações e contratos de provedores de autenticação do Savor.

use savor_domain::errors::SavorResult;
use savor_net::http_client::{HttpRequest, HttpResponse};
use std::fmt;

use crate::anonymous::AnonymousAuth;
use crate::netscape::NetscapeCookieAuth;

/// Trait soberano para provedores de autenticação do Savor.
pub trait AuthProvider: fmt::Debug + Send + Sync {
    /// Retorna o nome identificador do provedor de autenticação (ex: "anonymous", "netscape").
    fn name(&self) -> &str;

    /// Aplica a política de autenticação a uma requisição HTTP de saída.
    fn apply_auth(&self, request: &mut HttpRequest) -> SavorResult<()>;

    /// Processa a resposta HTTP recebida, atualizando o estado se aplicável.
    fn process_response(&self, response: &HttpResponse) -> SavorResult<()>;

    /// Retorna os cookies formatados para uma determinada URL.
    fn cookies_for_url(&self, url: &str) -> Vec<String>;

    /// Quantidade de cookies armazenados por este provedor.
    fn cookie_count(&self) -> usize;

    /// Retorna `true` se este provedor for anônimo (sem cookies ou credenciais).
    fn is_anonymous(&self) -> bool;
}

/// Modos de autenticação suportados pelo Savor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthMode {
    /// Autenticação anônima (nenhum cookie é enviado ou persistido).
    Anonymous(AnonymousAuth),
    /// Autenticação via cookies no formato Netscape.
    Netscape(NetscapeCookieAuth),
}

impl Default for AuthMode {
    fn default() -> Self {
        Self::Anonymous(AnonymousAuth::new())
    }
}

impl AuthProvider for AuthMode {
    fn name(&self) -> &str {
        match self {
            Self::Anonymous(auth) => auth.name(),
            Self::Netscape(auth) => auth.name(),
        }
    }

    fn apply_auth(&self, request: &mut HttpRequest) -> SavorResult<()> {
        match self {
            Self::Anonymous(auth) => auth.apply_auth(request),
            Self::Netscape(auth) => auth.apply_auth(request),
        }
    }

    fn process_response(&self, response: &HttpResponse) -> SavorResult<()> {
        match self {
            Self::Anonymous(auth) => auth.process_response(response),
            Self::Netscape(auth) => auth.process_response(response),
        }
    }

    fn cookies_for_url(&self, url: &str) -> Vec<String> {
        match self {
            Self::Anonymous(auth) => auth.cookies_for_url(url),
            Self::Netscape(auth) => auth.cookies_for_url(url),
        }
    }

    fn cookie_count(&self) -> usize {
        match self {
            Self::Anonymous(auth) => auth.cookie_count(),
            Self::Netscape(auth) => auth.cookie_count(),
        }
    }

    fn is_anonymous(&self) -> bool {
        match self {
            Self::Anonymous(auth) => auth.is_anonymous(),
            Self::Netscape(auth) => auth.is_anonymous(),
        }
    }
}
