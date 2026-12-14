#![deny(unsafe_code)]

//! Gerenciamento e scoping de repositório de cookies (`CookieJar`).

use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

use crate::netscape::NetscapeCookie;

/// Repositório central de cookies (`CookieJar`) responsável por armazenar
/// e aplicar regras de scoping (domínio, caminho, secure e expiração).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CookieJar {
    cookies: Vec<NetscapeCookie>,
}

impl CookieJar {
    /// Cria um `CookieJar` vazio.
    pub fn new() -> Self {
        Self {
            cookies: Vec::new(),
        }
    }

    /// Cria um `CookieJar` inicializado com a lista de cookies fornecida.
    pub fn from_cookies(cookies: Vec<NetscapeCookie>) -> Self {
        Self { cookies }
    }

    /// Adiciona um único cookie ao repositório.
    pub fn add_cookie(&mut self, cookie: NetscapeCookie) {
        self.cookies.push(cookie);
    }

    /// Adiciona múltiplos cookies ao repositório.
    pub fn add_cookies(&mut self, cookies: impl IntoIterator<Item = NetscapeCookie>) {
        self.cookies.extend(cookies);
    }

    /// Quantidade de cookies armazenados no jar.
    pub fn len(&self) -> usize {
        self.cookies.len()
    }

    /// Retorna `true` se o jar estiver vazio.
    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }

    /// Retorna todos os cookies armazenados sem aplicar filtros.
    pub fn all_cookies(&self) -> &[NetscapeCookie] {
        &self.cookies
    }

    /// Retorna os cookies que correspondem à URL especificada no timestamp de referência fornecido.
    ///
    /// Se `reference_time` for `None`, utiliza o timestamp atual do sistema.
    pub fn matches_url(&self, url_str: &str, reference_time: Option<i64>) -> Vec<&NetscapeCookie> {
        let parsed_url = match Url::parse(url_str) {
            Ok(u) => u,
            Err(_) => return Vec::new(),
        };

        let now = reference_time.unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64
        });

        let scheme = parsed_url.scheme().to_ascii_lowercase();
        let is_secure_scheme = scheme == "https";
        let host = match parsed_url.host_str() {
            Some(h) => h.to_ascii_lowercase(),
            None => return Vec::new(),
        };

        let path = parsed_url.path();
        let request_path = if path.is_empty() { "/" } else { path };

        self.cookies
            .iter()
            .filter(|c| {
                // 1. Expiração
                if c.is_expired(now) {
                    return false;
                }

                // 2. Conexão segura (HTTPS)
                if c.secure && !is_secure_scheme {
                    return false;
                }

                // 3. Validação de Domínio
                let cookie_domain = c.domain.to_ascii_lowercase();
                let clean_cookie_domain = cookie_domain.trim_start_matches('.');

                let domain_matches = if c.include_subdomains || cookie_domain.starts_with('.') {
                    host == clean_cookie_domain
                        || host.ends_with(&format!(".{clean_cookie_domain}"))
                } else {
                    host == clean_cookie_domain
                };

                if !domain_matches {
                    return false;
                }

                // 4. Validação de Path (Prefix matching conforme RFC 6265)
                let c_path = if c.path.is_empty() { "/" } else { &c.path };
                if request_path == c_path {
                    true
                } else if let Some(stripped) = request_path.strip_prefix(c_path) {
                    c_path.ends_with('/') || stripped.starts_with('/')
                } else {
                    false
                }
            })
            .collect()
    }

    /// Gera a string do cabeçalho `Cookie` (ex: "key1=val1; key2=val2") para a URL especificada.
    pub fn cookie_header_for_url(
        &self,
        url_str: &str,
        reference_time: Option<i64>,
    ) -> Option<String> {
        let matching = self.matches_url(url_str, reference_time);
        if matching.is_empty() {
            None
        } else {
            let header_val = matching
                .iter()
                .map(|c| format!("{}={}", c.name, c.value))
                .collect::<Vec<_>>()
                .join("; ");
            Some(header_val)
        }
    }
}
