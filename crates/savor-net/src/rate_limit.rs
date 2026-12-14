#![deny(unsafe_code)]

//! Módulo de limitação de taxa (Rate Limit) do Savor.
//!
//! Fornece controle de taxa por requisições por segundo e transferência de bytes por segundo,
//! implementando limites globais e por host utilizando o algoritmo Token Bucket com reservation.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use crate::director::AsyncSleeper;

/// Estrutura de controle de fluxo baseada no algoritmo Token Bucket.
#[derive(Debug, Clone)]
pub struct TokenBucket {
    capacity: f64,
    refill_rate: f64,
    tokens: f64,
    last_refill: SystemTime,
}

impl TokenBucket {
    /// Cria um novo `TokenBucket` com a capacidade máxima e taxa de reposição (tokens por segundo).
    pub fn new(capacity: f64, refill_rate: f64) -> Self {
        Self {
            capacity,
            refill_rate,
            tokens: capacity,
            last_refill: SystemTime::now(),
        }
    }

    /// Retorna a capacidade do bucket.
    pub fn capacity(&self) -> f64 {
        self.capacity
    }

    /// Retorna a taxa de reposição em tokens por segundo.
    pub fn refill_rate(&self) -> f64 {
        self.refill_rate
    }

    /// Retorna os tokens atuais no bucket.
    pub fn tokens(&self) -> f64 {
        self.tokens
    }

    /// Reserva `needed` tokens e calcula a duração necessária de espera.
    /// Se houver saldo suficiente imediatamente, retorna `Duration::ZERO`.
    /// Caso contrário, consome virtualmente (saldo negativo) e retorna o tempo de espera proporcional.
    pub fn reserve(&mut self, needed: f64, now: SystemTime) -> Duration {
        if self.refill_rate <= 0.0 || self.capacity <= 0.0 {
            return Duration::ZERO;
        }

        let elapsed = now
            .duration_since(self.last_refill)
            .unwrap_or(Duration::ZERO)
            .as_secs_f64();

        self.tokens = (self.tokens + elapsed * self.refill_rate).min(capacity_or(self.capacity));
        self.last_refill = now;

        if self.tokens >= needed {
            self.tokens -= needed;
            Duration::ZERO
        } else {
            self.tokens -= needed;
            let deficit = -self.tokens;
            Duration::from_secs_f64(deficit / self.refill_rate)
        }
    }
}

fn capacity_or(cap: f64) -> f64 {
    if cap <= 0.0 {
        f64::MAX
    } else {
        cap
    }
}

/// Política de limitação de taxa de rede.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RateLimitPolicy {
    /// Limite global máximo de requisições por segundo.
    pub global_max_requests_per_sec: Option<u32>,
    /// Limite padrão por host de requisições por segundo.
    pub default_host_max_requests_per_sec: Option<u32>,
    /// Limites específicos por host (domain/hostname -> req/s).
    pub host_max_requests_per_sec: HashMap<String, u32>,

    /// Limite global máximo de bytes por segundo.
    pub global_max_bytes_per_sec: Option<u64>,
    /// Limite padrão por host de bytes por segundo.
    pub default_host_max_bytes_per_sec: Option<u64>,
    /// Limites específicos por host (domain/hostname -> bytes/s).
    pub host_max_bytes_per_sec: HashMap<String, u64>,
}

impl RateLimitPolicy {
    /// Cria uma política de rate limit desativada (sem limites).
    pub fn disabled() -> Self {
        Self::default()
    }

    /// Define o limite global de requisições por segundo.
    pub fn with_global_max_requests_per_sec(mut self, limit: u32) -> Self {
        self.global_max_requests_per_sec = if limit > 0 { Some(limit) } else { None };
        self
    }

    /// Define o limite padrão por host de requisições por segundo.
    pub fn with_default_host_max_requests_per_sec(mut self, limit: u32) -> Self {
        self.default_host_max_requests_per_sec = if limit > 0 { Some(limit) } else { None };
        self
    }

    /// Define o limite específico de requisições por segundo para um host.
    pub fn with_host_max_requests_per_sec(mut self, host: impl Into<String>, limit: u32) -> Self {
        if limit > 0 {
            self.host_max_requests_per_sec
                .insert(host.into().to_lowercase(), limit);
        } else {
            self.host_max_requests_per_sec
                .remove(&host.into().to_lowercase());
        }
        self
    }

    /// Define o limite global de bytes por segundo.
    pub fn with_global_max_bytes_per_sec(mut self, limit: u64) -> Self {
        self.global_max_bytes_per_sec = if limit > 0 { Some(limit) } else { None };
        self
    }

    /// Define o limite padrão por host de bytes por segundo.
    pub fn with_default_host_max_bytes_per_sec(mut self, limit: u64) -> Self {
        self.default_host_max_bytes_per_sec = if limit > 0 { Some(limit) } else { None };
        self
    }

    /// Define o limite específico de bytes por segundo para um host.
    pub fn with_host_max_bytes_per_sec(mut self, host: impl Into<String>, limit: u64) -> Self {
        if limit > 0 {
            self.host_max_bytes_per_sec
                .insert(host.into().to_lowercase(), limit);
        } else {
            self.host_max_bytes_per_sec
                .remove(&host.into().to_lowercase());
        }
        self
    }

    /// Obtém o limite efetivo de requisições por segundo para um determinado host.
    /// Respeita o teto global do usuário (se configurado, o limite por host não pode excedê-lo).
    pub fn get_effective_host_requests_per_sec(&self, host: &str) -> Option<u32> {
        let host_key = host.to_lowercase();
        let host_limit = self
            .host_max_requests_per_sec
            .get(&host_key)
            .copied()
            .or(self.default_host_max_requests_per_sec);

        match (self.global_max_requests_per_sec, host_limit) {
            (Some(g), Some(h)) => Some(h.min(g)),
            (Some(g), None) => Some(g),
            (None, Some(h)) => Some(h),
            (None, None) => None,
        }
    }

    /// Obtém o limite efetivo de bytes por segundo para um determinado host.
    /// Respeita o teto global do usuário (se configurado, o limite por host não pode excedê-lo).
    pub fn get_effective_host_bytes_per_sec(&self, host: &str) -> Option<u64> {
        let host_key = host.to_lowercase();
        let host_limit = self
            .host_max_bytes_per_sec
            .get(&host_key)
            .copied()
            .or(self.default_host_max_bytes_per_sec);

        match (self.global_max_bytes_per_sec, host_limit) {
            (Some(g), Some(h)) => Some(h.min(g)),
            (Some(g), None) => Some(g),
            (None, Some(h)) => Some(h),
            (None, None) => None,
        }
    }
}

struct LimiterState {
    global_req_bucket: Option<TokenBucket>,
    host_req_buckets: HashMap<String, TokenBucket>,
    global_byte_bucket: Option<TokenBucket>,
    host_byte_buckets: HashMap<String, TokenBucket>,
}

/// Gerenciador thread-safe de rate limiting para o `RequestDirector`.
pub struct RateLimiter {
    policy: RateLimitPolicy,
    state: Mutex<LimiterState>,
}

impl fmt::Debug for RateLimiter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RateLimiter")
            .field("policy", &self.policy)
            .finish()
    }
}

impl RateLimiter {
    /// Cria um novo `RateLimiter` com a política fornecida.
    pub fn new(policy: RateLimitPolicy) -> Self {
        let global_req_bucket = policy
            .global_max_requests_per_sec
            .map(|limit| TokenBucket::new(limit as f64, limit as f64));

        let global_byte_bucket = policy
            .global_max_bytes_per_sec
            .map(|limit| TokenBucket::new(limit as f64, limit as f64));

        Self {
            policy,
            state: Mutex::new(LimiterState {
                global_req_bucket,
                host_req_buckets: HashMap::new(),
                global_byte_bucket,
                host_byte_buckets: HashMap::new(),
            }),
        }
    }

    /// Retorna a política de rate limit configurada.
    pub fn policy(&self) -> &RateLimitPolicy {
        &self.policy
    }

    /// Adquire uma permissão de requisição para o host especificado.
    /// Aguarda assincronamente através do `sleeper` se for necessário atrasar a requisição.
    pub async fn acquire_request_permit(&self, host: &str, sleeper: &dyn AsyncSleeper) {
        let host_key = host.to_lowercase();
        let now = SystemTime::now();

        let wait_duration = {
            let mut state = match self.state.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };

            let mut max_wait = Duration::ZERO;

            // 1. Verificar bucket global de requisições
            if let Some(ref mut g_bucket) = state.global_req_bucket {
                let wait = g_bucket.reserve(1.0, now);
                if wait > max_wait {
                    max_wait = wait;
                }
            }

            // 2. Verificar bucket do host
            if let Some(effective_host_limit) =
                self.policy.get_effective_host_requests_per_sec(&host_key)
            {
                let h_bucket = state
                    .host_req_buckets
                    .entry(host_key.clone())
                    .or_insert_with(|| {
                        TokenBucket::new(effective_host_limit as f64, effective_host_limit as f64)
                    });
                let wait = h_bucket.reserve(1.0, now);
                if wait > max_wait {
                    max_wait = wait;
                }
            }

            max_wait
        };

        if !wait_duration.is_zero() {
            tracing::debug!(
                host = %host,
                wait_ms = wait_duration.as_millis(),
                "Rate limit de requisição atingido; aguardando permissão"
            );
            sleeper.sleep(wait_duration).await;
        }
    }

    /// Adquire uma permissão de transferência de bytes para o host especificado.
    /// Aguarda assincronamente através do `sleeper` se a taxa de bytes for excedida.
    pub async fn acquire_bytes_permit(&self, bytes: u64, host: &str, sleeper: &dyn AsyncSleeper) {
        if bytes == 0 {
            return;
        }

        let host_key = host.to_lowercase();
        let now = SystemTime::now();

        let wait_duration = {
            let mut state = match self.state.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };

            let mut max_wait = Duration::ZERO;

            // 1. Verificar bucket global de bytes
            if let Some(ref mut g_bucket) = state.global_byte_bucket {
                let wait = g_bucket.reserve(bytes as f64, now);
                if wait > max_wait {
                    max_wait = wait;
                }
            }

            // 2. Verificar bucket de bytes do host
            if let Some(effective_host_limit) =
                self.policy.get_effective_host_bytes_per_sec(&host_key)
            {
                let h_bucket = state
                    .host_byte_buckets
                    .entry(host_key.clone())
                    .or_insert_with(|| {
                        TokenBucket::new(effective_host_limit as f64, effective_host_limit as f64)
                    });
                let wait = h_bucket.reserve(bytes as f64, now);
                if wait > max_wait {
                    max_wait = wait;
                }
            }

            max_wait
        };

        if !wait_duration.is_zero() {
            tracing::trace!(
                host = %host,
                bytes = bytes,
                wait_ms = wait_duration.as_millis(),
                "Rate limit de bytes atingido; aguardando liberação de taxa"
            );
            sleeper.sleep(wait_duration).await;
        }
    }
}
