#![deny(unsafe_code)]

//! Módulo de políticas de timeouts para operações de rede.

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Política de timeouts de conexão e leitura HTTP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeoutPolicy {
    /// Timeout máximo para estabelecer a conexão TCP/TLS.
    pub connect_timeout: Option<Duration>,
    /// Timeout de inatividade para leitura de dados de rede (read timeout).
    pub read_timeout: Option<Duration>,
    /// Timeout total para todo o ciclo de vida da requisição.
    pub total_timeout: Option<Duration>,
}

impl Default for TimeoutPolicy {
    fn default() -> Self {
        Self {
            connect_timeout: Some(Duration::from_secs(10)),
            read_timeout: Some(Duration::from_secs(30)),
            total_timeout: Some(Duration::from_secs(60)),
        }
    }
}

impl TimeoutPolicy {
    /// Cria uma política de timeouts neutra/desabilitada.
    pub fn empty() -> Self {
        Self {
            connect_timeout: None,
            read_timeout: None,
            total_timeout: None,
        }
    }

    /// Define o timeout de conexão.
    pub fn with_connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = Some(timeout);
        self
    }

    /// Define o timeout de leitura (read timeout).
    pub fn with_read_timeout(mut self, timeout: Duration) -> Self {
        self.read_timeout = Some(timeout);
        self
    }

    /// Define o timeout total da requisição.
    pub fn with_total_timeout(mut self, timeout: Duration) -> Self {
        self.total_timeout = Some(timeout);
        self
    }
}
