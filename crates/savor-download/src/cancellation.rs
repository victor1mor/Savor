#![deny(unsafe_code)]

//! Sinalização cooperativa de cancelamento (gracioso e forçado) de download.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// Modo de cancelamento de um Job ou transferência.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CancelMode {
    /// Cancelamento gracioso: conclui a iteração/segmento atual ou para no próximo checkpoint seguro.
    Graceful,
    /// Cancelamento forçado: interrompe imediatamente e limpa temporários.
    Forced,
}

/// Token de cancelamento cooperativo thread-safe compartilhado entre tasks assíncronas.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
    mode: Arc<RwLock<Option<CancelMode>>>,
}

impl CancellationToken {
    /// Cria um novo `CancellationToken` no estado ativo (não cancelado).
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            mode: Arc::new(RwLock::new(None)),
        }
    }

    /// Solicita o cancelamento no modo especificado.
    pub fn cancel(&self, mode: CancelMode) {
        if let Ok(mut guard) = self.mode.write() {
            if guard.is_none()
                || (*guard == Some(CancelMode::Graceful) && mode == CancelMode::Forced)
            {
                *guard = Some(mode);
            }
        }
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Retorna `true` se o cancelamento foi solicitado.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Retorna o modo de cancelamento atual, se houver.
    pub fn cancel_mode(&self) -> Option<CancelMode> {
        self.mode.read().ok().and_then(|guard| *guard)
    }
}
