#![deny(unsafe_code)]

//! Módulo de políticas de retry, exponential backoff, jitter e tratamento de Retry-After.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use savor_domain::errors::{ErrorCategory, SavorError};
use serde::{Deserialize, Serialize};

use crate::http_client::HttpMethod;

/// Política de retentativas HTTP, backoff exponencial, jitter e teto de tempo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetryPolicy {
    /// Número máximo de retentativas extras (ex: 3 significa 1 tentativa original + até 3 retentativas = 4 no total).
    pub max_retries: u32,
    /// Tempo de espera inicial para a primeira retentativa.
    pub initial_backoff: Duration,
    /// Teto máximo para o tempo de espera entre retentativas.
    pub max_backoff: Duration,
    /// Multiplicador exponencial (ex: 2.0 para dobrar a cada retentativa).
    pub backoff_factor: f64,
    /// Fator de variação aleatória (jitter) entre 0.0 (sem jitter) e 1.0 (até 100% de variação).
    pub jitter_factor: f64,
    /// Se `true`, respeita o cabeçalho `Retry-After` retornado em respostas HTTP re-tentáveis.
    pub honor_retry_after: bool,
    /// Se `true`, permite retentativas para métodos HTTP não-idempotentes (POST, PUT, DELETE, PATCH).
    pub allow_non_idempotent_retry: bool,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 3,
            initial_backoff: Duration::from_millis(500),
            max_backoff: Duration::from_secs(30),
            backoff_factor: 2.0,
            jitter_factor: 0.25,
            honor_retry_after: true,
            allow_non_idempotent_retry: false,
        }
    }
}

impl RetryPolicy {
    /// Cria uma política de retry desabilitada (0 retentativas).
    pub fn disabled() -> Self {
        Self {
            max_retries: 0,
            initial_backoff: Duration::from_millis(0),
            max_backoff: Duration::from_millis(0),
            backoff_factor: 1.0,
            jitter_factor: 0.0,
            honor_retry_after: false,
            allow_non_idempotent_retry: false,
        }
    }

    /// Define o número máximo de retentativas.
    pub fn with_max_retries(mut self, max_retries: u32) -> Self {
        self.max_retries = max_retries;
        self
    }

    /// Define a espera inicial.
    pub fn with_initial_backoff(mut self, initial_backoff: Duration) -> Self {
        self.initial_backoff = initial_backoff;
        self
    }

    /// Define o teto máximo de espera.
    pub fn with_max_backoff(mut self, max_backoff: Duration) -> Self {
        self.max_backoff = max_backoff;
        self
    }

    /// Define o fator de multiplicador exponencial.
    pub fn with_backoff_factor(mut self, factor: f64) -> Self {
        self.backoff_factor = factor;
        self
    }

    /// Define o fator de jitter.
    pub fn with_jitter_factor(mut self, jitter: f64) -> Self {
        self.jitter_factor = jitter.clamp(0.0, 1.0);
        self
    }

    /// Configura se deve respeitar o cabeçalho Retry-After.
    pub fn with_honor_retry_after(mut self, honor: bool) -> Self {
        self.honor_retry_after = honor;
        self
    }

    /// Configura se permite retentativas para métodos não-idempotentes.
    pub fn with_allow_non_idempotent_retry(mut self, allow: bool) -> Self {
        self.allow_non_idempotent_retry = allow;
        self
    }

    /// Verifica se o método HTTP é elegível para retry com esta política.
    pub fn is_method_retryable(&self, method: HttpMethod) -> bool {
        match method {
            HttpMethod::Get | HttpMethod::Head | HttpMethod::Options => true,
            _ => self.allow_non_idempotent_retry,
        }
    }

    /// Calcula o atraso para a retentativa de índice `attempt` (1-based, ex: attempt 1 = 1ª retentativa).
    /// `seed_jitter` é um número no intervalo `[0.0, 1.0]` para variação determinística ou pseudo-aleatória.
    pub fn calculate_delay(&self, attempt: u32, seed_jitter: f64) -> Duration {
        if attempt == 0 || self.max_retries == 0 {
            return Duration::ZERO;
        }

        let base_secs =
            self.initial_backoff.as_secs_f64() * self.backoff_factor.powi((attempt - 1) as i32);
        let max_secs = self.max_backoff.as_secs_f64();
        let capped_secs = base_secs.min(max_secs);

        if self.jitter_factor > 0.0 {
            let clamped_seed = seed_jitter.clamp(0.0, 1.0);
            // Jitter no intervalo [-jitter_factor/2, +jitter_factor/2] centrado no valor base, com teto max_backoff
            let variation = (clamped_seed - 0.5) * self.jitter_factor;
            let jittered_secs = (capped_secs * (1.0 + variation)).max(0.0).min(max_secs);
            Duration::from_secs_f64(jittered_secs)
        } else {
            Duration::from_secs_f64(capped_secs)
        }
    }
}

/// Verifica se um código de status HTTP representa um erro transitório re-tentável conforme a especificação do Savor.
/// (408 Request Timeout, 425 Too Early, 429 Too Many Requests, 500 Internal Server Error, 502 Bad Gateway, 503 Service Unavailable, 504 Gateway Timeout).
pub fn is_transient_status(status_code: u16) -> bool {
    matches!(status_code, 408 | 425 | 429 | 500 | 502 | 503 | 504)
}

/// Verifica se um `SavorError` representa uma falha de rede ou taxa de limite transitória re-tentável.
pub fn is_transient_error(error: &SavorError) -> bool {
    if !error.retryable {
        return false;
    }
    matches!(
        error.category,
        ErrorCategory::Network | ErrorCategory::RateLimit
    )
}

/// Realiza o parse do valor do cabeçalho `Retry-After`.
/// Suporta números inteiros em segundos (ex: "120") ou datas HTTP no formato RFC 7231 / RFC 2822 (ex: "Wed, 21 Oct 2015 07:28:00 GMT").
pub fn parse_retry_after(header_value: &str, current_time: SystemTime) -> Option<Duration> {
    let trimmed = header_value.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Parse em segundos inteiros
    if let Ok(seconds) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }

    // 2. Parse em data HTTP (RFC 7231 / IMF-fixdate)
    if let Some(target_time) = parse_http_date(trimmed) {
        if let Ok(duration) = target_time.duration_since(current_time) {
            return Some(duration);
        } else {
            // Se a data do Retry-After já está no passado, retentativa pode ser imediata (0s)
            return Some(Duration::ZERO);
        }
    }

    None
}

/// Auxiliar interno para parse de datas HTTP em UTC sem dependências externas de data/hora.
fn parse_http_date(s: &str) -> Option<SystemTime> {
    // Exemplo esperado: "Wed, 21 Oct 2015 07:28:00 GMT"
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() < 4 {
        return None;
    }

    // Remover vírgula do dia da semana se houver ("Wed,")
    let day_str = if parts[0].ends_with(',') {
        parts[1]
    } else {
        parts[0]
    };

    let (day, month_str, year_str, time_str) = if parts.len() >= 5 && parts[0].ends_with(',') {
        (parts[1], parts[2], parts[3], parts[4])
    } else if parts.len() >= 4 {
        (day_str, parts[1], parts[2], parts[3])
    } else {
        return None;
    };

    let day: u64 = day.parse().ok()?;
    let year: u64 = year_str.parse().ok()?;
    let time_parts: Vec<&str> = time_str.split(':').collect();
    if time_parts.len() != 3 {
        return None;
    }

    let hour: u64 = time_parts[0].parse().ok()?;
    let min: u64 = time_parts[1].parse().ok()?;
    let sec: u64 = time_parts[2].parse().ok()?;

    let month = match month_str.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };

    let total_secs = utc_components_to_epoch_secs(year, month, day, hour, min, sec)?;
    Some(UNIX_EPOCH + Duration::from_secs(total_secs))
}

fn utc_components_to_epoch_secs(
    year: u64,
    month: u64,
    day: u64,
    hour: u64,
    min: u64,
    sec: u64,
) -> Option<u64> {
    if year < 1970
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || min > 59
        || sec > 59
    {
        return None;
    }

    let days_before_month = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];

    fn is_leap_year(y: u64) -> bool {
        (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400)
    }

    let mut leap_years = 0;
    for y in 1970..year {
        if is_leap_year(y) {
            leap_years += 1;
        }
    }

    let days_in_year_before_month = days_before_month[(month - 1) as usize]
        + if month > 2 && is_leap_year(year) {
            1
        } else {
            0
        };

    let total_days = (year - 1970) * 365 + leap_years + days_in_year_before_month + (day - 1);
    let total_secs = total_days * 86400 + hour * 3600 + min * 60 + sec;

    Some(total_secs)
}
