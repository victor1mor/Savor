//! Tipos de URL validados e normalizados do domínio Savor.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use url::Url;

use crate::errors::{ErrorCategory, SavorError, SavorResult};

/// Representa a chave de um host normalizada (lowercase, sem porta ou esquema).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HostKey(String);

impl HostKey {
    /// Tenta parsear e validar um HostKey a partir de uma string.
    pub fn parse(input: &str) -> SavorResult<Self> {
        input.parse()
    }

    /// Retorna a string do host normalizada.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for HostKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for HostKey {
    type Err = SavorError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err(SavorError::new(
                "INVALID_HOST_KEY",
                ErrorCategory::Input,
                "HostKey não pode ser vazio",
            ));
        }

        // Se o usuário passar algo com esquema, remove para validar o host puro
        let host_candidate = if let Some(idx) = trimmed.find("://") {
            &trimmed[idx + 3..]
        } else {
            trimmed
        };

        // Remove path, query ou port se houver
        let host_part = host_candidate
            .split('/')
            .next()
            .unwrap_or(host_candidate)
            .split(':')
            .next()
            .unwrap_or(host_candidate)
            .trim();

        if host_part.is_empty() || host_part.contains(' ') {
            return Err(SavorError::new(
                "INVALID_HOST_KEY",
                ErrorCategory::Input,
                format!("HostKey inválido: '{s}'"),
            ));
        }

        Ok(Self(host_part.to_lowercase()))
    }
}

impl TryFrom<&str> for HostKey {
    type Error = SavorError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        value.parse()
    }
}

/// URL canônica de um recurso de mídia.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CanonicalUrl(Url);

impl CanonicalUrl {
    /// Tenta parsear e validar uma URL canônica.
    pub fn parse(input: &str) -> SavorResult<Self> {
        input.parse()
    }

    /// Retorna a referência à `url::Url` interna.
    pub fn as_url(&self) -> &Url {
        &self.0
    }

    /// Retorna a representação em string.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Extrai o `HostKey` associado a esta URL.
    pub fn host_key(&self) -> HostKey {
        let host = self.0.host_str().unwrap_or("");
        HostKey(host.to_lowercase())
    }
}

impl fmt::Display for CanonicalUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for CanonicalUrl {
    type Err = SavorError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let parsed = Url::parse(s).map_err(|err| {
            SavorError::new(
                "INVALID_URL",
                ErrorCategory::Input,
                format!("URL canônica malformada ('{s}'): {err}"),
            )
        })?;

        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return Err(SavorError::new(
                "INVALID_URL_SCHEME",
                ErrorCategory::Input,
                format!(
                    "Esquema de URL '{}' não suportado em URL canônica (esperado http ou https)",
                    parsed.scheme()
                ),
            ));
        }

        if parsed.host_str().is_none() {
            return Err(SavorError::new(
                "INVALID_URL_HOST",
                ErrorCategory::Input,
                format!("URL canônica '{s}' não possui host"),
            ));
        }

        Ok(Self(parsed))
    }
}

impl TryFrom<&str> for CanonicalUrl {
    type Error = SavorError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        value.parse()
    }
}

/// URL direta ou de manifesto de mídia para download.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MediaUrl(Url);

impl MediaUrl {
    /// Tenta parsear e validar uma MediaUrl.
    pub fn parse(input: &str) -> SavorResult<Self> {
        input.parse()
    }

    /// Retorna a referência à `url::Url` interna.
    pub fn as_url(&self) -> &Url {
        &self.0
    }

    /// Retorna a representação em string.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Extrai o `HostKey` associado a esta URL de mídia.
    pub fn host_key(&self) -> HostKey {
        let host = self.0.host_str().unwrap_or("");
        HostKey(host.to_lowercase())
    }
}

impl fmt::Display for MediaUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for MediaUrl {
    type Err = SavorError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let parsed = Url::parse(s).map_err(|err| {
            SavorError::new(
                "INVALID_URL",
                ErrorCategory::Input,
                format!("Media URL malformada ('{s}'): {err}"),
            )
        })?;

        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return Err(SavorError::new(
                "INVALID_URL_SCHEME",
                ErrorCategory::Input,
                format!(
                    "Esquema de URL '{}' não suportado em Media URL (esperado http ou https)",
                    parsed.scheme()
                ),
            ));
        }

        if parsed.host_str().is_none() {
            return Err(SavorError::new(
                "INVALID_URL_HOST",
                ErrorCategory::Input,
                format!("Media URL '{s}' não possui host"),
            ));
        }

        Ok(Self(parsed))
    }
}

impl TryFrom<&str> for MediaUrl {
    type Error = SavorError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        value.parse()
    }
}
