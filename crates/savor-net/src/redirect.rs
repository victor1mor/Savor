#![deny(unsafe_code)]

//! Módulo de políticas e manipuladores de redirecionamento HTTP.

use serde::{Deserialize, Serialize};
use url::Url;

use savor_domain::errors::{SavorError, SavorResult};

use crate::http_client::{HttpMethod, HttpRequest};

/// Cabeçalhos sensíveis que devem ser removidos ao mudar de domínio durante redirecionamento.
pub const SENSITIVE_HEADERS: &[&str] = &["authorization", "cookie", "proxy-authorization"];

/// Política de redirecionamento HTTP configurável.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedirectPolicy {
    /// Número máximo de redirecionamentos permitidos.
    pub max_redirects: usize,
    /// Se `true`, o motor deve seguir redirecionamentos automaticamente.
    pub follow_redirects: bool,
    /// Se `true`, cabeçalhos sensíveis (ex: Authorization, Cookie) serão removidos em redirecionamentos cross-domain.
    pub strip_sensitive_headers_on_cross_domain: bool,
}

impl Default for RedirectPolicy {
    fn default() -> Self {
        Self {
            max_redirects: 10,
            follow_redirects: true,
            strip_sensitive_headers_on_cross_domain: true,
        }
    }
}

impl RedirectPolicy {
    /// Cria uma política de redirecionamento desabilitada.
    pub fn disabled() -> Self {
        Self {
            max_redirects: 0,
            follow_redirects: false,
            strip_sensitive_headers_on_cross_domain: true,
        }
    }

    /// Define o limite máximo de redirecionamentos.
    pub fn with_max_redirects(mut self, max_redirects: usize) -> Self {
        self.max_redirects = max_redirects;
        self
    }

    /// Define se redirecionamentos devem ser seguidos automaticamente.
    pub fn with_follow_redirects(mut self, follow: bool) -> Self {
        self.follow_redirects = follow;
        self
    }

    /// Define se cabeçalhos sensíveis devem ser despojados em redirecionamentos cross-domain.
    pub fn with_strip_sensitive_headers(mut self, strip: bool) -> Self {
        self.strip_sensitive_headers_on_cross_domain = strip;
        self
    }
}

/// Verifica se um código de status HTTP indica redirecionamento.
pub fn is_redirect_status(status_code: u16) -> bool {
    matches!(status_code, 301 | 302 | 303 | 307 | 308)
}

/// Resolve uma URL de destino dada uma URL base e o cabeçalho Location.
pub fn resolve_redirect_url(base_url: &str, location: &str) -> SavorResult<String> {
    let base = Url::parse(base_url).map_err(|e| {
        SavorError::network(
            "INVALID_BASE_URL",
            format!("URL base inválida ao resolver redirecionamento: {e}"),
        )
    })?;

    let joined = base.join(location).map_err(|e| {
        SavorError::network(
            "INVALID_REDIRECT_LOCATION",
            format!(
                "Location do redirecionamento inválido '{}': {e}",
                savor_domain::REDACTED_PLACEHOLDER
            ),
        )
    })?;

    Ok(joined.to_string())
}

/// Retorna `true` se o destino for de um domínio/origem diferente do original.
pub fn is_cross_domain(from_url: &str, to_url: &str) -> bool {
    let from_parsed = Url::parse(from_url);
    let to_parsed = Url::parse(to_url);

    match (from_parsed, to_parsed) {
        (Ok(f), Ok(t)) => {
            f.scheme() != t.scheme() || f.host_str() != t.host_str() || f.port() != t.port()
        }
        _ => true,
    }
}

/// Prepara a próxima requisição a ser enviada no redirecionamento.
pub fn prepare_redirect_request(
    original_req: &HttpRequest,
    target_url: &str,
    status_code: u16,
    policy: &RedirectPolicy,
) -> SavorResult<HttpRequest> {
    let mut next_req = original_req.clone();
    next_req.url = target_url.to_string();

    // Ajuste de método HTTP conforme RFC 9110:
    // 301, 302, 303 -> Converte POST/PUT/PATCH para GET e descarta o corpo
    // 307, 308 -> Preserva método e corpo originais
    if (301..=303).contains(&status_code)
        && matches!(
            original_req.method,
            HttpMethod::Post | HttpMethod::Put | HttpMethod::Patch | HttpMethod::Delete
        )
    {
        next_req.method = HttpMethod::Get;
        next_req.body = None;
    }

    // Remover cabeçalhos sensíveis em redirecionamento cross-domain se configurado
    if policy.strip_sensitive_headers_on_cross_domain
        && is_cross_domain(&original_req.url, target_url)
    {
        for header_name in SENSITIVE_HEADERS {
            next_req.headers.remove(header_name);
        }
    }

    Ok(next_req)
}
