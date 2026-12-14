#![deny(unsafe_code)]

//! Módulo de políticas de Segurança da Camada de Transporte (TLS).

use serde::{Deserialize, Serialize};
use std::fmt;

/// Versões do protocolo TLS suportadas pelo Savor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TlsVersion {
    /// TLS v1.2
    Tls12,
    /// TLS v1.3
    Tls13,
}

impl fmt::Display for TlsVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tls12 => write!(f, "TLSv1.2"),
            Self::Tls13 => write!(f, "TLSv1.3"),
        }
    }
}

/// Política de segurança e validação TLS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TlsPolicy {
    /// Indica se a validação de certificados x509 está ativa.
    pub verify_certificates: bool,
    /// Versão mínima do TLS aceita.
    pub min_tls_version: TlsVersion,
    /// Certificados de Autoridade Certificadora (CA) customizados (DER/PEM em bytes).
    pub custom_ca_certs: Vec<Vec<u8>>,
}

impl Default for TlsPolicy {
    fn default() -> Self {
        Self {
            verify_certificates: true,
            min_tls_version: TlsVersion::Tls12,
            custom_ca_certs: Vec::new(),
        }
    }
}

impl TlsPolicy {
    /// Cria uma política de TLS insegura (sem verificação de certificado).
    pub fn insecure() -> Self {
        Self {
            verify_certificates: false,
            min_tls_version: TlsVersion::Tls12,
            custom_ca_certs: Vec::new(),
        }
    }

    /// Define se a verificação de certificado está habilitada.
    pub fn with_verify_certificates(mut self, verify: bool) -> Self {
        self.verify_certificates = verify;
        self
    }

    /// Define a versão mínima do TLS.
    pub fn with_min_tls_version(mut self, version: TlsVersion) -> Self {
        self.min_tls_version = version;
        self
    }

    /// Adiciona um certificado CA customizado.
    pub fn with_ca_cert(mut self, cert_bytes: Vec<u8>) -> Self {
        self.custom_ca_certs.push(cert_bytes);
        self
    }
}
