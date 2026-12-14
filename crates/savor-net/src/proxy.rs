#![deny(unsafe_code)]

//! Módulo de configuração, políticas e utilitários para proxies HTTP/HTTPS.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use url::Url;

use savor_domain::errors::{SavorError, SavorResult};
use savor_domain::redact_url;

/// Esquemas de proxy suportados pelo Savor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyScheme {
    /// Proxy HTTP.
    Http,
    /// Proxy HTTPS.
    Https,
    /// Proxy SOCKS5.
    Socks5,
    /// Proxy SOCKS5 com resolução DNS remota no proxy.
    Socks5h,
}

impl ProxyScheme {
    /// Retorna `true` se for um esquema de proxy HTTP ou HTTPS.
    pub fn is_http(&self) -> bool {
        matches!(self, Self::Http | Self::Https)
    }

    /// Retorna `true` se for um esquema de proxy SOCKS5 ou SOCKS5h.
    pub fn is_socks(&self) -> bool {
        matches!(self, Self::Socks5 | Self::Socks5h)
    }
}

impl fmt::Display for ProxyScheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http => write!(f, "http"),
            Self::Https => write!(f, "https"),
            Self::Socks5 => write!(f, "socks5"),
            Self::Socks5h => write!(f, "socks5h"),
        }
    }
}

/// Configuração individual de um proxy HTTP/HTTPS/SOCKS5.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyConfig {
    /// URL completa do proxy.
    pub url: String,
    /// Esquema (http/https/socks5/socks5h).
    pub scheme: ProxyScheme,
    /// Host ou IP do proxy.
    pub host: String,
    /// Porta de conexão do proxy.
    pub port: u16,
    /// Nome de usuário para autenticação de proxy (opcional).
    pub username: Option<String>,
    /// Senha para autenticação de proxy (opcional).
    pub password: Option<String>,
}

impl ProxyConfig {
    /// Analisa e valida uma string de URL de proxy.
    pub fn parse(url_str: &str) -> SavorResult<Self> {
        let trimmed = url_str.trim();
        if trimmed.is_empty() {
            return Err(SavorError::input(
                "INVALID_PROXY_URL",
                "A URL de proxy não pode ser vazia",
            ));
        }

        let parsed = Url::parse(trimmed).map_err(|e| {
            SavorError::input(
                "INVALID_PROXY_URL",
                format!("URL de proxy inválida '{trimmed}': {e}"),
            )
        })?;

        let scheme = match parsed.scheme().to_lowercase().as_str() {
            "http" => ProxyScheme::Http,
            "https" => ProxyScheme::Https,
            "socks5" => {
                if !cfg!(feature = "socks5") {
                    return Err(SavorError::input(
                        "UNSUPPORTED_PROXY_SCHEME",
                        "Esquema de proxy 'socks5' exige a feature 'socks5' habilitada no savor-net",
                    ));
                }
                ProxyScheme::Socks5
            }
            "socks5h" => {
                if !cfg!(feature = "socks5") {
                    return Err(SavorError::input(
                        "UNSUPPORTED_PROXY_SCHEME",
                        "Esquema de proxy 'socks5h' exige a feature 'socks5' habilitada no savor-net",
                    ));
                }
                ProxyScheme::Socks5h
            }
            other => {
                return Err(SavorError::input(
                    "UNSUPPORTED_PROXY_SCHEME",
                    format!("Esquema de proxy '{other}' não é suportado. Use 'http', 'https', 'socks5' ou 'socks5h'"),
                ));
            }
        };

        let host = parsed
            .host_str()
            .ok_or_else(|| {
                SavorError::input(
                    "INVALID_PROXY_URL",
                    format!("Host ausente na URL de proxy '{trimmed}'"),
                )
            })?
            .to_string();

        let port = parsed.port().unwrap_or(match scheme {
            ProxyScheme::Http => 80,
            ProxyScheme::Https => 443,
            ProxyScheme::Socks5 | ProxyScheme::Socks5h => 1080,
        });

        let username = if parsed.username().is_empty() {
            None
        } else {
            Some(parsed.username().to_string())
        };

        let password = parsed.password().map(|p| p.to_string());

        Ok(Self {
            url: trimmed.to_string(),
            scheme,
            host,
            port,
            username,
            password,
        })
    }

    /// Retorna a URL do proxy com credenciais sensíveis mascaradas.
    pub fn redacted_url(&self) -> String {
        redact_url(&self.url)
    }

    /// Gera o cabeçalho HTTP `Proxy-Authorization` se houver credenciais configuradas e o proxy for HTTP/HTTPS.
    pub fn proxy_authorization_header(&self) -> Option<(String, String)> {
        if !self.scheme.is_http() {
            return None;
        }
        let user = self.username.as_deref()?;
        let pass = self.password.as_deref().unwrap_or("");
        let credentials = format!("{user}:{pass}");
        let encoded = base64_encode(credentials.as_bytes());
        Some((
            "Proxy-Authorization".to_string(),
            format!("Basic {encoded}"),
        ))
    }
}

impl fmt::Display for ProxyConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.redacted_url())
    }
}

impl fmt::Debug for ProxyConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyConfig")
            .field("url", &self.redacted_url())
            .field("scheme", &self.scheme)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username.as_ref().map(|_| "[REDIGIDO]"))
            .field("password", &self.password.as_ref().map(|_| "[REDIGIDO]"))
            .finish()
    }
}

/// Política de resolução de proxies HTTP/HTTPS.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyPolicy {
    /// Proxy HTTP/HTTPS global.
    pub global_proxy: Option<ProxyConfig>,
    /// Mapeamento de proxies por host/domínio.
    pub host_proxies: HashMap<String, ProxyConfig>,
}

impl ProxyPolicy {
    /// Cria uma nova política de proxy vazia.
    pub fn new() -> Self {
        Self::default()
    }

    /// Cria uma política de proxy vazia (alias para new/default).
    pub fn empty() -> Self {
        Self::default()
    }

    /// Define o proxy global padrão.
    pub fn with_global_proxy(mut self, proxy: ProxyConfig) -> Self {
        self.global_proxy = Some(proxy);
        self
    }

    /// Define um proxy para um host/domínio específico.
    pub fn with_host_proxy(mut self, host: impl Into<String>, proxy: ProxyConfig) -> Self {
        self.host_proxies.insert(host.into().to_lowercase(), proxy);
        self
    }

    /// Resolve o proxy a ser utilizado para uma URL de destino respeitando a ordem de precedência:
    /// 1. Proxy por job (`job_proxy` explícito)
    /// 2. Proxy por host/domínio (`host_proxies`)
    /// 3. Proxy global (`global_proxy`)
    pub fn get_proxy_for_url(
        &self,
        target_url: &str,
        job_proxy: Option<&ProxyConfig>,
    ) -> Option<ProxyConfig> {
        if let Some(jp) = job_proxy {
            return Some(jp.clone());
        }

        if let Ok(parsed) = Url::parse(target_url) {
            if let Some(host) = parsed.host_str() {
                let host_lower = host.to_lowercase();
                if let Some(hp) = self.host_proxies.get(&host_lower) {
                    return Some(hp.clone());
                }
            }
        }

        self.global_proxy.clone()
    }
}

/// Codificador Base64 interno para o cabeçalho `Proxy-Authorization`.
const STANDARD_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(input: &[u8]) -> String {
    let mut buf = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, remainder) = input.as_chunks::<3>();
    for chunk in chunks {
        let b = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        buf.push(STANDARD_ALPHABET[((b >> 18) & 0x3F) as usize] as char);
        buf.push(STANDARD_ALPHABET[((b >> 12) & 0x3F) as usize] as char);
        buf.push(STANDARD_ALPHABET[((b >> 6) & 0x3F) as usize] as char);
        buf.push(STANDARD_ALPHABET[(b & 0x3F) as usize] as char);
    }
    if remainder.len() == 1 {
        let b = (remainder[0] as u32) << 16;
        buf.push(STANDARD_ALPHABET[((b >> 18) & 0x3F) as usize] as char);
        buf.push(STANDARD_ALPHABET[((b >> 12) & 0x3F) as usize] as char);
        buf.push('=');
        buf.push('=');
    } else if remainder.len() == 2 {
        let b = ((remainder[0] as u32) << 16) | ((remainder[1] as u32) << 8);
        buf.push(STANDARD_ALPHABET[((b >> 18) & 0x3F) as usize] as char);
        buf.push(STANDARD_ALPHABET[((b >> 12) & 0x3F) as usize] as char);
        buf.push(STANDARD_ALPHABET[((b >> 6) & 0x3F) as usize] as char);
        buf.push('=');
    }
    buf
}
