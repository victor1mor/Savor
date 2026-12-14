//! Fixture de relógio manipulável para simular tempo em testes.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Relógio falso que permite controlar deterministicamente a passagem de tempo.
#[derive(Debug, Clone)]
pub struct FakeClock {
    now: Arc<Mutex<SystemTime>>,
}

impl FakeClock {
    /// Cria um novo relógio falso com um tempo inicial específico.
    pub fn new(initial_time: SystemTime) -> Self {
        Self {
            now: Arc::new(Mutex::new(initial_time)),
        }
    }

    /// Cria um relógio falso inicializado em UNIX_EPOCH.
    pub fn epoch() -> Self {
        Self::new(UNIX_EPOCH)
    }

    /// Retorna o tempo atual configurado no relógio falso.
    pub fn now(&self) -> SystemTime {
        match self.now.lock() {
            Ok(guard) => *guard,
            Err(poisoned) => *poisoned.into_inner(),
        }
    }

    /// Avança o tempo em uma determinada duração.
    pub fn advance(&self, duration: Duration) {
        if let Ok(mut guard) = self.now.lock() {
            *guard += duration;
        } else if let Ok(mut guard) = self.now.lock().map_err(|p| p.into_inner()) {
            *guard += duration;
        }
    }

    /// Define diretamente o tempo atual.
    pub fn set_now(&self, time: SystemTime) {
        if let Ok(mut guard) = self.now.lock() {
            *guard = time;
        } else if let Ok(mut guard) = self.now.lock().map_err(|p| p.into_inner()) {
            *guard = time;
        }
    }
}

impl Default for FakeClock {
    fn default() -> Self {
        Self::epoch()
    }
}
