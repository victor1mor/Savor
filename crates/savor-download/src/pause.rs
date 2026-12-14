#![deny(unsafe_code)]

//! Sinalização cooperativa de pausa de transferência de arquivos/mídia.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Token de pausa cooperativo que pode ser compartilhado entre tasks assíncronas.
#[derive(Debug, Clone, Default)]
pub struct PauseToken {
    paused: Arc<AtomicBool>,
}

impl PauseToken {
    /// Cria um novo `PauseToken` no estado não pausado.
    pub fn new() -> Self {
        Self {
            paused: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Sinaliza a pausa cooperativa.
    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }

    /// Retorna `true` se a pausa cooperativa tiver sido sinalizada.
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }
}
