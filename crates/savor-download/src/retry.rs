#![deny(unsafe_code)]

//! Repetição limitada dos pedidos dos baixadores (HLS, DASH e download direto).
//!
//! Regra de `12_REDE_PROXY_RETRY_RATE_LIMIT.md`: repete status HTTP transitório (408, 425, 429,
//! 500, 502, 503, 504) e erro de rede transitório (conexão caída, tempo esgotado, leitura cortada),
//! com espera exponencial, variação e teto; respeita `Retry-After`; número máximo de tentativas,
//! nunca laço infinito. Se o servidor pedir para esperar mais que o limite configurado, desiste na
//! hora com erro claro em vez de travar o download.

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use savor_domain::errors::{ErrorCategory, SavorError, SavorResult};
use savor_net::http_client::{HttpClient, HttpRequest, HttpResponse, HttpStreamResponse};
use savor_net::{is_transient_status, parse_retry_after, AsyncSleeper, RetryPolicy, TokioSleeper};

/// Repetições padrão: o mesmo número do padrão de `download.retries` da configuração.
pub(crate) const DEFAULT_MAX_RETRIES: u32 = 8;

/// Códigos de erro de rede do `savor-net` que são transitórios: falha de transporte do cliente
/// HTTP (conexão recusada ou caída, tempo esgotado, corpo interrompido) e DNS que demorou demais.
/// Ficam de fora, de propósito: redirecionamento inseguro ou em excesso, corpo acima do limite,
/// DNS sem endereço e qualquer erro de URL/SSRF (repetir não muda o resultado).
const TRANSIENT_NETWORK_CODES: &[&str] = &["HTTP_TRANSPORT", "DNS_TIMEOUT"];

/// Configuração de repetição usada pelos baixadores.
#[derive(Clone)]
pub(crate) struct FetchRetry {
    pub(crate) policy: RetryPolicy,
    pub(crate) max_retry_after: Duration,
    pub(crate) sleeper: Arc<dyn AsyncSleeper>,
}

impl fmt::Debug for FetchRetry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FetchRetry")
            .field("policy", &self.policy)
            .field("max_retry_after", &self.max_retry_after)
            .finish()
    }
}

impl Default for FetchRetry {
    /// Padrão: até 8 repetições (9 tentativas), espera de 0,5 s dobrando até 30 s, variação de
    /// ±25% para os pedidos não voltarem todos juntos, e `Retry-After` aceito até 60 s.
    fn default() -> Self {
        Self {
            policy: default_policy(DEFAULT_MAX_RETRIES),
            max_retry_after: Duration::from_secs(60),
            sleeper: Arc::new(TokioSleeper),
        }
    }
}

/// Política padrão dos baixadores com `max_retries` repetições (0 desliga a repetição).
pub fn default_policy(max_retries: u32) -> RetryPolicy {
    RetryPolicy::default()
        .with_max_retries(max_retries)
        .with_initial_backoff(Duration::from_millis(500))
        .with_max_backoff(Duration::from_secs(30))
        .with_backoff_factor(2.0)
        .with_jitter_factor(0.5)
        .with_honor_retry_after(true)
}

impl FetchRetry {
    /// Espera antes da repetição de número `attempt` (1 = primeira repetição).
    pub(crate) fn backoff(&self, attempt: u32, seed: u64) -> Duration {
        self.policy
            .calculate_delay(attempt, jitter_seed(seed, attempt))
    }
}

/// Erro de rede que vale repetir (ver `TRANSIENT_NETWORK_CODES`).
pub(crate) fn is_retryable_network_error(error: &SavorError) -> bool {
    error.retryable
        && matches!(error.category, ErrorCategory::Network)
        && TRANSIENT_NETWORK_CODES.contains(&error.code.as_str())
}

/// Resposta com status e cabeçalhos, buferizada ou em fluxo.
pub(crate) trait StatusResponse {
    fn status(&self) -> u16;
    fn header(&self, name: &str) -> Option<&str>;
}

impl StatusResponse for HttpResponse {
    fn status(&self) -> u16 {
        self.status_code
    }
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)
    }
}

impl StatusResponse for HttpStreamResponse {
    fn status(&self) -> u16 {
        self.status_code
    }
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)
    }
}

/// Resultado de um pedido com repetição: a última resposta e quantas tentativas foram feitas.
pub(crate) struct Retried<R> {
    pub(crate) response: R,
    pub(crate) attempts: u32,
    /// Preenchido quando o servidor pediu (`Retry-After`) uma espera acima do limite.
    pub(crate) retry_after_too_long: Option<Duration>,
}

/// Resposta buferizada com repetição.
pub(crate) type RetriedResponse = Retried<HttpResponse>;

impl<R: StatusResponse> Retried<R> {
    /// Texto curto para juntar à mensagem de erro quando a resposta final não serviu.
    pub(crate) fn failure_detail(&self, max_retry_after: Duration) -> String {
        if let Some(wait) = self.retry_after_too_long {
            format!(
                "o servidor pediu para esperar {} s (Retry-After), acima do limite de {} s; tentativas: {}",
                wait.as_secs(),
                max_retry_after.as_secs(),
                self.attempts
            )
        } else if is_transient_status(self.response.status()) && self.attempts > 1 {
            format!(
                "o servidor continuou recusando depois de {} tentativas",
                self.attempts
            )
        } else {
            format!("tentativas: {}", self.attempts)
        }
    }
}

/// Erro do cliente que sobrou depois das repetições.
#[derive(Debug)]
pub(crate) struct RetryError {
    pub(crate) error: SavorError,
    pub(crate) attempts: u32,
}

impl fmt::Display for RetryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.attempts > 1 {
            write!(
                f,
                "{} (erro de rede repetido; desistiu depois de {} tentativas)",
                self.error, self.attempts
            )
        } else {
            write!(f, "{}", self.error)
        }
    }
}

/// Envia `request` (resposta inteira na memória) com repetição.
pub(crate) async fn send_with_retry(
    client: &dyn HttpClient,
    request: HttpRequest,
    retry: &FetchRetry,
    seed: u64,
) -> Result<RetriedResponse, RetryError> {
    let url = request.url.clone();
    retry_loop(retry, &url, seed, || client.send(request.clone())).await
}

/// Envia `request` (resposta em fluxo) com repetição. Só o pedido e o status são repetidos aqui;
/// queda no meio do corpo é tratada pelo baixador direto, que retoma do byte onde parou.
pub(crate) async fn send_stream_with_retry(
    client: &dyn HttpClient,
    request: HttpRequest,
    retry: &FetchRetry,
    seed: u64,
) -> Result<Retried<HttpStreamResponse>, RetryError> {
    let url = request.url.clone();
    retry_loop(retry, &url, seed, || client.send_stream(request.clone())).await
}

/// Laço comum: repete enquanto a resposta for transitória ou o erro de rede for transitório,
/// até o limite da política. `seed` varia a espera entre pedidos diferentes.
async fn retry_loop<R, F, Fut>(
    retry: &FetchRetry,
    url: &str,
    seed: u64,
    mut send: F,
) -> Result<Retried<R>, RetryError>
where
    R: StatusResponse,
    F: FnMut() -> Fut,
    Fut: Future<Output = SavorResult<R>>,
{
    let max_retries = retry.policy.max_retries;
    let mut attempts = 0u32;
    loop {
        attempts += 1;
        let response = match send().await {
            Ok(response) => response,
            Err(error) => {
                if attempts > max_retries || !is_retryable_network_error(&error) {
                    return Err(RetryError { error, attempts });
                }
                let wait = retry.backoff(attempts, seed);
                tracing::warn!(
                    attempt = attempts,
                    error_code = %error.code,
                    wait_ms = wait.as_millis(),
                    url = %savor_domain::redact_url(url),
                    "Erro de rede transitorio; esperando antes de repetir"
                );
                retry.sleeper.sleep(wait).await;
                continue;
            }
        };
        if !is_transient_status(response.status()) || attempts > max_retries {
            return Ok(Retried {
                response,
                attempts,
                retry_after_too_long: None,
            });
        }

        let mut wait = retry.backoff(attempts, seed);
        if retry.policy.honor_retry_after {
            if let Some(asked) = response
                .header("Retry-After")
                .and_then(|raw| parse_retry_after(raw, SystemTime::now()))
            {
                if asked > retry.max_retry_after {
                    return Ok(Retried {
                        response,
                        attempts,
                        retry_after_too_long: Some(asked),
                    });
                }
                wait = wait.max(asked);
            }
        }

        tracing::warn!(
            attempt = attempts,
            status_code = response.status(),
            wait_ms = wait.as_millis(),
            url = %savor_domain::redact_url(url),
            "Status HTTP transitorio; esperando antes de repetir"
        );
        retry.sleeper.sleep(wait).await;
    }
}

/// Número em `[0, 1]` derivado de `seed` e da tentativa (FNV-1a), para a variação da espera.
fn jitter_seed(seed: u64, attempt: u32) -> f64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in seed.to_le_bytes().into_iter().chain(attempt.to_le_bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (hash % 10_001) as f64 / 10_000.0
}

/// Semente estável a partir de um texto (ex.: URL do pedaço).
pub(crate) fn seed_from(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_seed_stays_in_unit_interval() {
        for seed in 0..200u64 {
            for attempt in 1..10 {
                let value = jitter_seed(seed, attempt);
                assert!((0.0..=1.0).contains(&value));
            }
        }
    }

    #[test]
    fn only_transport_and_dns_timeout_are_retryable_network_errors() {
        assert!(is_retryable_network_error(&SavorError::network(
            "HTTP_TRANSPORT",
            "operation timed out"
        )));
        assert!(is_retryable_network_error(&SavorError::network(
            "DNS_TIMEOUT",
            "DNS resolution timed out"
        )));
        for code in [
            "INSECURE_REDIRECT",
            "REDIRECT_LIMIT",
            "BODY_LIMIT",
            "DNS_FAILED",
            "MOCK_NO_RESPONSE",
        ] {
            assert!(!is_retryable_network_error(&SavorError::network(code, "x")));
        }
        assert!(!is_retryable_network_error(&SavorError::input(
            "HTTP_TRANSPORT",
            "x"
        )));
    }
}
