#![deny(unsafe_code)]

//! Orquestrador de requisições HTTP (`RequestDirector`) responsável por aplicar políticas centrais de rede.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use savor_domain::errors::{SavorError, SavorResult};

use crate::http_client::{HttpClient, HttpRequest, HttpResponse};
use crate::proxy::{ProxyConfig, ProxyPolicy};
use crate::rate_limit::{RateLimitPolicy, RateLimiter};
use crate::redirect::{
    is_redirect_status, prepare_redirect_request, resolve_redirect_url, RedirectPolicy,
};
use crate::retry::{is_transient_error, is_transient_status, parse_retry_after, RetryPolicy};
use crate::ssrf::SsrfPolicy;
use crate::timeout::TimeoutPolicy;
use crate::tls::TlsPolicy;

/// Contrato para dormência assíncrona, permitindo injeção de relógio falso em testes.
pub trait AsyncSleeper: Send + Sync + fmt::Debug {
    /// Dorme assincronamente pela duração especificada.
    fn sleep(
        &self,
        duration: Duration,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;
}

/// Implementação padrão do `AsyncSleeper` usando Tokio.
#[derive(Debug, Clone, Default)]
pub struct TokioSleeper;

impl AsyncSleeper for TokioSleeper {
    fn sleep(
        &self,
        duration: Duration,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
        Box::pin(tokio::time::sleep(duration))
    }
}

/// Política de requisição HTTP aplicada pelo `RequestDirector`.
#[derive(Debug, Clone, PartialEq)]
pub struct RequestPolicy {
    /// User-Agent padrão a ser injetado caso a requisição não especifique um.
    pub default_user_agent: Option<String>,
    /// Timeout padrão para requisições que não especificarem um.
    pub default_timeout: Option<Duration>,
    /// Limite máximo permitido para o tamanho do corpo da requisição em bytes.
    pub max_request_body_bytes: Option<usize>,
    /// Política de redirecionamento HTTP.
    pub redirect_policy: RedirectPolicy,
    /// Política de TLS.
    pub tls_policy: TlsPolicy,
    /// Política de timeouts.
    pub timeout_policy: TimeoutPolicy,
    /// Política de proxies.
    pub proxy_policy: ProxyPolicy,
    /// Política de retentativas (retry, backoff, jitter, Retry-After).
    pub retry_policy: RetryPolicy,
    /// Política de rate limiting (global, por host e por bytes).
    pub rate_limit_policy: RateLimitPolicy,
    /// Política de proteção contra SSRF (validação de URLs, esquemas e IPs).
    pub ssrf_policy: SsrfPolicy,
}

impl Default for RequestPolicy {
    fn default() -> Self {
        Self {
            default_user_agent: Some(
                concat!("SavorEngine/", env!("CARGO_PKG_VERSION")).to_string(),
            ),
            default_timeout: Some(Duration::from_secs(30)),
            max_request_body_bytes: Some(10 * 1024 * 1024), // 10 MB
            redirect_policy: RedirectPolicy::default(),
            tls_policy: TlsPolicy::default(),
            timeout_policy: TimeoutPolicy::default(),
            proxy_policy: ProxyPolicy::default(),
            retry_policy: RetryPolicy::default(),
            rate_limit_policy: RateLimitPolicy::default(),
            ssrf_policy: SsrfPolicy::default(),
        }
    }
}

impl RequestPolicy {
    /// Cria uma nova política vazia/neutra.
    pub fn empty() -> Self {
        Self {
            default_user_agent: None,
            default_timeout: None,
            max_request_body_bytes: None,
            redirect_policy: RedirectPolicy::disabled(),
            tls_policy: TlsPolicy::default(),
            timeout_policy: TimeoutPolicy::empty(),
            proxy_policy: ProxyPolicy::empty(),
            retry_policy: RetryPolicy::disabled(),
            rate_limit_policy: RateLimitPolicy::disabled(),
            ssrf_policy: SsrfPolicy::disabled(),
        }
    }

    /// Define o User-Agent padrão.
    pub fn with_user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.default_user_agent = Some(user_agent.into());
        self
    }

    /// Define o timeout padrão.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.default_timeout = Some(timeout);
        self
    }

    /// Define a política de redirecionamento.
    pub fn with_redirect_policy(mut self, redirect_policy: RedirectPolicy) -> Self {
        self.redirect_policy = redirect_policy;
        self
    }

    /// Define a política de TLS.
    pub fn with_tls_policy(mut self, tls_policy: TlsPolicy) -> Self {
        self.tls_policy = tls_policy;
        self
    }

    /// Define a política de timeouts.
    pub fn with_timeout_policy(mut self, timeout_policy: TimeoutPolicy) -> Self {
        self.timeout_policy = timeout_policy;
        self
    }

    /// Define a política de proxies.
    pub fn with_proxy_policy(mut self, proxy_policy: ProxyPolicy) -> Self {
        self.proxy_policy = proxy_policy;
        self
    }

    /// Define a política de retentativas.
    pub fn with_retry_policy(mut self, retry_policy: RetryPolicy) -> Self {
        self.retry_policy = retry_policy;
        self
    }

    /// Define a política de rate limit.
    pub fn with_rate_limit_policy(mut self, rate_limit_policy: RateLimitPolicy) -> Self {
        self.rate_limit_policy = rate_limit_policy;
        self
    }

    /// Define a política SSRF.
    pub fn with_ssrf_policy(mut self, ssrf_policy: SsrfPolicy) -> Self {
        self.ssrf_policy = ssrf_policy;
        self
    }

    /// Define um proxy global na política.
    pub fn with_global_proxy(mut self, proxy: ProxyConfig) -> Self {
        self.proxy_policy = self.proxy_policy.with_global_proxy(proxy);
        self
    }

    /// Define um proxy por host na política.
    pub fn with_host_proxy(mut self, host: impl Into<String>, proxy: ProxyConfig) -> Self {
        self.proxy_policy = self.proxy_policy.with_host_proxy(host, proxy);
        self
    }
}

/// Orquestrador soberano de requisições HTTP do Savor.
///
/// Garante que todas as requisições enviadas ao motor de rede passem por validações
/// e políticas uniformes (injetando User-Agent, configurando timeouts, TLS, proxies, retentativas, rate limit e seguindo redirecionamentos).
#[derive(Debug, Clone)]
pub struct RequestDirector<C: HttpClient> {
    client: C,
    policy: RequestPolicy,
    rate_limiter: Arc<RateLimiter>,
    sleeper: Arc<dyn AsyncSleeper>,
}

impl<C: HttpClient> RequestDirector<C> {
    /// Cria um novo `RequestDirector` combinando um `HttpClient` e uma `RequestPolicy`.
    pub fn new(client: C, policy: RequestPolicy) -> Self {
        let rate_limiter = Arc::new(RateLimiter::new(policy.rate_limit_policy.clone()));
        Self {
            client,
            policy,
            rate_limiter,
            sleeper: Arc::new(TokioSleeper),
        }
    }

    /// Define um `AsyncSleeper` personalizado (ex: relógio falso em testes).
    pub fn with_sleeper(mut self, sleeper: Arc<dyn AsyncSleeper>) -> Self {
        self.sleeper = sleeper;
        self
    }

    /// Retorna uma referência ao cliente HTTP interno.
    pub fn client(&self) -> &C {
        &self.client
    }

    /// Retorna uma referência à política de requisições ativa.
    pub fn policy(&self) -> &RequestPolicy {
        &self.policy
    }

    /// Retorna uma referência ao gerenciador de rate limit.
    pub fn rate_limiter(&self) -> &RateLimiter {
        &self.rate_limiter
    }

    /// Valida e enriquece a requisição HTTP conforme a política, executando retentativas automáticas e redirecionamentos.
    pub async fn execute(&self, mut request: HttpRequest) -> SavorResult<HttpResponse> {
        // Validação da URL
        if request.url.trim().is_empty() {
            return Err(SavorError::input(
                "INVALID_REQUEST_URL",
                "A URL da requisição HTTP não pode ser vazia",
            ));
        }

        // Validação SSRF da URL inicial
        self.policy.ssrf_policy.validate_url(&request.url)?;

        // Validação do tamanho do corpo da requisição
        if let (Some(body), Some(max_bytes)) = (&request.body, self.policy.max_request_body_bytes) {
            if body.len() > max_bytes {
                return Err(SavorError::input(
                    "REQUEST_BODY_TOO_LARGE",
                    format!(
                        "O corpo da requisição ({}) excede o limite máximo de {} bytes",
                        body.len(),
                        max_bytes
                    ),
                ));
            }
        }

        // Injeção de User-Agent padrão se ausente
        if !request.headers.contains_key("User-Agent") {
            if let Some(ref ua) = self.policy.default_user_agent {
                request.headers.insert("User-Agent", ua);
            }
        }

        // Configuração de timeout padrão se ausente
        if request.timeout.is_none() {
            request.timeout = self
                .policy
                .default_timeout
                .or(self.policy.timeout_policy.total_timeout);
        }

        let max_retries = self.policy.retry_policy.max_retries;
        let is_method_retryable = self.policy.retry_policy.is_method_retryable(request.method);

        let mut attempt = 0u32;

        loop {
            let result = self.execute_single_attempt(&request).await;

            match result {
                Ok(response) => {
                    if is_transient_status(response.status_code)
                        && attempt < max_retries
                        && is_method_retryable
                    {
                        attempt += 1;
                        let mut backoff = self.policy.retry_policy.calculate_delay(attempt, 0.5);

                        if self.policy.retry_policy.honor_retry_after {
                            if let Some(retry_after_hdr) = response.headers.get("Retry-After") {
                                if let Some(retry_after_dur) =
                                    parse_retry_after(retry_after_hdr, SystemTime::now())
                                {
                                    backoff = backoff.max(retry_after_dur);
                                }
                            }
                        }

                        tracing::warn!(
                            attempt = attempt,
                            status_code = response.status_code,
                            backoff_ms = backoff.as_millis(),
                            url = %savor_domain::redact_url(&request.url),
                            "Status HTTP transitório recebido; aguardando backoff antes de re-tentar"
                        );

                        self.sleeper.sleep(backoff).await;
                        continue;
                    }

                    return Ok(response);
                }
                Err(err) => {
                    if is_transient_error(&err) && attempt < max_retries && is_method_retryable {
                        attempt += 1;
                        let backoff = self.policy.retry_policy.calculate_delay(attempt, 0.5);

                        tracing::warn!(
                            attempt = attempt,
                            error = %err,
                            backoff_ms = backoff.as_millis(),
                            url = %savor_domain::redact_url(&request.url),
                            "Erro de rede transitório ocorrido; aguardando backoff antes de re-tentar"
                        );

                        self.sleeper.sleep(backoff).await;
                        continue;
                    }

                    return Err(err);
                }
            }
        }
    }

    /// Executa uma única tentativa de requisição HTTP (com suporte a redirecionamentos).
    async fn execute_single_attempt(
        &self,
        initial_request: &HttpRequest,
    ) -> SavorResult<HttpResponse> {
        let mut current_request = initial_request.clone();
        let mut redirect_count = 0usize;
        let mut visited_urls = vec![current_request.url.clone()];

        loop {
            // Resolver proxy para a URL atual se ainda não configurado ou se foi redirecionado
            let resolved_proxy = self
                .policy
                .proxy_policy
                .get_proxy_for_url(&current_request.url, current_request.proxy.as_ref());

            if current_request.proxy.is_none() {
                current_request.proxy = resolved_proxy.clone();
            }

            // Injetar cabeçalho Proxy-Authorization se o proxy resolvido tiver credenciais
            if let Some(ref active_proxy) = resolved_proxy {
                if let Some((h_name, h_val)) = active_proxy.proxy_authorization_header() {
                    if !current_request.headers.contains_key(&h_name) {
                        current_request.headers.insert(h_name, h_val);
                    }
                }
            }

            let redacted_proxy = current_request.proxy.as_ref().map(|p| p.redacted_url());

            tracing::debug!(
                method = %current_request.method,
                url = %savor_domain::redact_url(&current_request.url),
                proxy = ?redacted_proxy,
                redirect_count = redirect_count,
                "Executando requisição HTTP via RequestDirector"
            );

            let host = url::Url::parse(&current_request.url)
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_string()))
                .unwrap_or_else(|| "unknown".to_string());

            self.rate_limiter
                .acquire_request_permit(&host, self.sleeper.as_ref())
                .await;

            if let Some(ref body) = current_request.body {
                self.rate_limiter
                    .acquire_bytes_permit(body.len() as u64, &host, self.sleeper.as_ref())
                    .await;
            }

            let response = self.client.send(current_request.clone()).await?;

            self.rate_limiter
                .acquire_bytes_permit(response.body.len() as u64, &host, self.sleeper.as_ref())
                .await;

            if is_redirect_status(response.status_code)
                && self.policy.redirect_policy.follow_redirects
            {
                redirect_count += 1;
                if redirect_count > self.policy.redirect_policy.max_redirects {
                    return Err(SavorError::network(
                        "MAX_REDIRECTS_EXCEEDED",
                        format!(
                            "Limite máximo de {} redirecionamentos excedido para {}",
                            self.policy.redirect_policy.max_redirects,
                            savor_domain::redact_url(&current_request.url)
                        ),
                    )
                    .with_retryable(false));
                }

                let location = response.headers.get("location").ok_or_else(|| {
                    SavorError::network(
                        "MISSING_REDIRECT_LOCATION",
                        format!(
                            "Resposta de redirecionamento ({}) sem cabeçalho Location para {}",
                            response.status_code,
                            savor_domain::redact_url(&current_request.url)
                        ),
                    )
                    .with_retryable(false)
                })?;

                let target_url = resolve_redirect_url(&current_request.url, location)?;

                // Validação SSRF do destino de redirecionamento
                self.policy.ssrf_policy.validate_url(&target_url)?;

                if visited_urls.contains(&target_url) {
                    return Err(SavorError::network(
                        "REDIRECT_LOOP",
                        format!(
                            "Detectado laço de redirecionamento para a URL '{}'",
                            savor_domain::redact_url(&target_url)
                        ),
                    )
                    .with_retryable(false));
                }

                visited_urls.push(target_url.clone());
                current_request = prepare_redirect_request(
                    &current_request,
                    &target_url,
                    response.status_code,
                    &self.policy.redirect_policy,
                )?;
                // Reseta o proxy para permitir que a nova URL do redirecionamento resolva o proxy correspondente ao novo host
                current_request.proxy = None;
            } else {
                return Ok(response);
            }
        }
    }
}
