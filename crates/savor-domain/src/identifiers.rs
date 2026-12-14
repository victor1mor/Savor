//! Identificadores de plataforma, extrator e conteúdo do domínio Savor.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

use crate::errors::{ErrorCategory, SavorError, SavorResult};

fn validate_identifier(name: &str, input: &str, allow_colon: bool) -> SavorResult<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(SavorError::new(
            "INVALID_IDENTIFIER",
            ErrorCategory::Input,
            format!("{name} não pode ser vazio"),
        ));
    }

    for ch in trimmed.chars() {
        let is_valid_char = ch.is_alphanumeric()
            || ch == '-'
            || ch == '_'
            || ch == '.'
            || (allow_colon && ch == ':');
        if !is_valid_char {
            return Err(SavorError::new(
                "INVALID_IDENTIFIER",
                ErrorCategory::Input,
                format!("{name} ('{input}') contém caractere inválido '{ch}'"),
            ));
        }
    }

    Ok(trimmed.to_string())
}

/// Identificador de plataforma (ex: `youtube`, `instagram`, `tiktok`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlatformId(String);

impl PlatformId {
    /// Tenta parsear e validar um `PlatformId`.
    pub fn parse(input: &str) -> SavorResult<Self> {
        input.parse()
    }

    /// Retorna a string do identificador.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PlatformId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for PlatformId {
    type Err = SavorError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let val = validate_identifier("PlatformId", s, false)?;
        Ok(Self(val.to_lowercase()))
    }
}

impl TryFrom<&str> for PlatformId {
    type Error = SavorError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        value.parse()
    }
}

/// Identificador de extrator (ex: `youtube`, `youtube:playlist`, `instagram:reel`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExtractorId(String);

impl ExtractorId {
    /// Tenta parsear e validar um `ExtractorId`.
    pub fn parse(input: &str) -> SavorResult<Self> {
        input.parse()
    }

    /// Retorna a string do identificador.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for ExtractorId {
    fn default() -> Self {
        Self("unknown".to_string())
    }
}

impl fmt::Display for ExtractorId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for ExtractorId {
    type Err = SavorError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let val = validate_identifier("ExtractorId", s, true)?;
        Ok(Self(val.to_lowercase()))
    }
}

impl TryFrom<&str> for ExtractorId {
    type Error = SavorError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        value.parse()
    }
}

/// Identificador único de conteúdo na plataforma (ex: `dQw4w9WgXcQ`, `post_12345`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ContentId(String);

impl ContentId {
    /// Tenta parsear e validar um `ContentId`.
    pub fn parse(input: &str) -> SavorResult<Self> {
        input.parse()
    }

    /// Retorna a string do identificador.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ContentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for ContentId {
    type Err = SavorError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let val = validate_identifier("ContentId", s, true)?;
        Ok(Self(val))
    }
}

impl TryFrom<&str> for ContentId {
    type Error = SavorError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        value.parse()
    }
}
