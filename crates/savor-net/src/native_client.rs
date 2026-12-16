//! Real HTTP transport: streaming, validated DNS and explicit redirects.
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use savor_domain::errors::{SavorError, SavorResult};

use crate::http_client::{HttpClient, HttpHeaders, HttpRequest, HttpResponse, HttpStreamResponse};
use crate::ssrf::SsrfPolicy;

/// Limite de clientes guardados no pool; ao passar dele, o pool é esvaziado e recomeça.
const MAX_POOLED_CLIENTS: usize = 64;

/// Chave do pool: o cliente só é reaproveitado para o mesmo host, com o MESMO conjunto de
/// endereços já validados pela política SSRF e o mesmo timeout. Se o DNS mudar, a chave muda
/// e um cliente novo (fixado nos endereços novos, de novo validados) é criado.
#[derive(Clone, PartialEq, Eq, Hash)]
struct PooledClientKey {
    host: String,
    addresses: Vec<SocketAddr>,
    timeout: Duration,
}

#[derive(Clone)]
pub struct NativeHttpClient {
    policy: SsrfPolicy,
    timeout: Duration,
    clients: Arc<Mutex<HashMap<PooledClientKey, reqwest::Client>>>,
}

impl NativeHttpClient {
    pub fn new(policy: SsrfPolicy, timeout: Duration) -> Self {
        Self {
            policy,
            timeout,
            clients: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Devolve um cliente fixado nos endereços validados, reaproveitando conexões (keep-alive)
    /// entre pedidos ao mesmo host. Alguns sites (ex.: o JSON do Reddit) recusam o primeiro
    /// pedido de cada conexão nova; sem reaproveitamento, todo pedido seria o primeiro.
    fn client_for(
        &self,
        host: &str,
        addresses: &[SocketAddr],
        timeout: Duration,
    ) -> SavorResult<reqwest::Client> {
        let mut pinned = addresses.to_vec();
        pinned.sort();
        pinned.dedup();
        let key = PooledClientKey {
            host: host.to_ascii_lowercase(),
            addresses: pinned,
            timeout,
        };
        if let Ok(pool) = self.clients.lock() {
            if let Some(client) = pool.get(&key) {
                return Ok(client.clone());
            }
        }
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(timeout)
            .read_timeout(timeout)
            .resolve_to_addrs(host, addresses);
        // O Tumblr encerra a conexão antes da resposta HTTP com a negociação padrão.
        if key.host == "www.tumblr.com" {
            builder = builder.min_tls_version(reqwest::tls::Version::TLS_1_3);
        }
        let client = builder.build().map_err(network_error)?;
        if let Ok(mut pool) = self.clients.lock() {
            if pool.len() >= MAX_POOLED_CLIENTS {
                pool.clear();
            }
            pool.insert(key, client.clone());
        }
        Ok(client)
    }

    async fn response(&self, request: HttpRequest) -> SavorResult<reqwest::Response> {
        if request.proxy.is_some() {
            return Err(SavorError::unsupported(
                "PROXY_UNSUPPORTED",
                "Proxy transport is not available",
            ));
        }
        let mut url = url::Url::parse(&request.url)
            .map_err(|_| SavorError::input("INVALID_URL", "Invalid HTTP URL"))?;
        let mut headers = request.headers;
        let mut method = reqwest::Method::from_bytes(request.method.to_string().as_bytes())
            .map_err(|_| SavorError::input("INVALID_METHOD", "Invalid HTTP method"))?;
        let mut body = request.body;
        let timeout = request.timeout.unwrap_or(self.timeout);
        for hop in 0..=10 {
            if !matches!(url.scheme(), "http" | "https")
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err(SavorError::input(
                    "INVALID_URL",
                    "Use HTTP(S) without embedded credentials",
                ));
            }
            self.policy.validate_url(url.as_str())?;
            let host = url
                .host_str()
                .ok_or_else(|| SavorError::input("INVALID_HOST", "Missing host"))?;
            // Confira também cada redirecionamento antes de enviar a origem do Bilibili.
            if headers.get("referer") == Some("https://www.bilibili.com/")
                && (url.scheme() != "https"
                    || url.port().is_some()
                    || !savor_domain::redaction::is_bilibili_cdn(host))
            {
                headers.remove("referer");
            }
            let host = host.trim_matches(['[', ']']);
            let port = url.port_or_known_default().unwrap_or(443);
            let addresses: Vec<SocketAddr> =
                tokio::time::timeout(timeout, tokio::net::lookup_host((host, port)))
                    .await
                    .map_err(|_| SavorError::network("DNS_TIMEOUT", "DNS resolution timed out"))?
                    .map_err(|_| SavorError::network("DNS_FAILED", "DNS resolution failed"))?
                    .collect();
            if addresses.is_empty() {
                return Err(SavorError::network(
                    "DNS_FAILED",
                    "DNS returned no addresses",
                ));
            }
            for address in &addresses {
                self.policy.validate_ip(address.ip())?;
            }
            // Cada salto valida DNS e IPs; o cliente fica fixado nesses endereços e é
            // reaproveitado (pool) enquanto host + endereços + timeout forem os mesmos.
            let client = self.client_for(host, &addresses, timeout)?;
            let mut builder = client.request(method.clone(), url.clone());
            if !headers.contains_key("user-agent") {
                builder = builder.header("User-Agent", "Savor/1.0");
            }
            if !headers.contains_key("accept-encoding") {
                builder = builder.header("Accept-Encoding", "identity");
            }
            for (key, value) in headers.iter() {
                builder = builder.header(key, value);
            }
            if let Some(bytes) = &body {
                builder = builder.body(bytes.clone());
            }
            let response = builder.send().await.map_err(network_error)?;
            let status = response.status().as_u16();
            if !matches!(status, 301 | 302 | 303 | 307 | 308) {
                return Ok(response);
            }
            if hop == 10 {
                return Err(SavorError::network("REDIRECT_LIMIT", "Too many redirects"));
            }
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| {
                    SavorError::network("INVALID_REDIRECT", "Missing redirect location")
                })?;
            let next = url.join(location).map_err(|_| {
                SavorError::network("INVALID_REDIRECT", "Invalid redirect location")
            })?;
            if url.scheme() == "https" && next.scheme() != "https" {
                return Err(SavorError::network(
                    "INSECURE_REDIRECT",
                    "HTTPS downgrade refused",
                ));
            }
            if url.origin() != next.origin() {
                headers.remove("authorization");
                headers.remove("cookie");
                headers.remove("host");
            }
            if status == 303 && method != reqwest::Method::HEAD
                || matches!(status, 301 | 302) && method == reqwest::Method::POST
            {
                method = reqwest::Method::GET;
                body = None;
                headers.remove("content-length");
                headers.remove("content-type");
            }
            url = next;
        }
        Err(SavorError::network("REDIRECT_LIMIT", "Too many redirects"))
    }
}

/// Converte o erro do `reqwest`. Erro de montagem do pedido (cabeçalho com caractere proibido,
/// endereço que não vira URI, cliente que não monta) não é erro de rede: repetir dá o mesmo
/// resultado. Vira `HTTP_REQUEST_INVALID`, da categoria de entrada, como `INVALID_URL` acima, e
/// não é repetido. O resto (conexão, tempo esgotado, corpo cortado) continua `HTTP_TRANSPORT`.
fn network_error(error: reqwest::Error) -> SavorError {
    if error.is_builder() {
        return SavorError::input(
            "HTTP_REQUEST_INVALID",
            format!(
                "O pedido HTTP não pôde ser montado: {}",
                error.without_url()
            ),
        );
    }
    SavorError::network("HTTP_TRANSPORT", error.without_url().to_string())
}

#[async_trait]
impl HttpClient for NativeHttpClient {
    async fn send(&self, request: HttpRequest) -> SavorResult<HttpResponse> {
        let response = self.response(request).await?;
        let final_url = response.url().to_string();
        let mut headers = HttpHeaders::new();
        for (name, value) in response.headers() {
            if let Ok(value) = value.to_str() {
                if name.as_str().eq_ignore_ascii_case("set-cookie") {
                    if let Some(existing) = headers.get("set-cookie").map(str::to_string) {
                        headers.insert("set-cookie", format!("{existing}\n{value}"));
                    } else {
                        headers.insert("set-cookie", value);
                    }
                } else {
                    headers.insert(name.as_str(), value);
                }
            }
        }
        let status = response.status().as_u16();
        let mut stream = response.bytes_stream();
        let mut body = Vec::new();
        // ponytail: buffered callers are capped at 16 MiB; media downloads use send_stream.
        while let Some(chunk) = stream.next().await {
            let chunk = match chunk {
                Ok(bytes) => bytes,
                // O status e Retry-After ainda valem, mas a página de erro ficou incompleta.
                Err(_) if (400..600).contains(&status) => {
                    body.clear();
                    break;
                }
                Err(error) => return Err(network_error(error)),
            };
            if body.len() + chunk.len() > 16 * 1024 * 1024 {
                return Err(SavorError::network(
                    "BODY_LIMIT",
                    "Buffered HTTP response exceeds 16 MiB",
                ));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(HttpResponse {
            status_code: status,
            headers,
            body,
            final_url,
        })
    }

    async fn send_stream(&self, request: HttpRequest) -> SavorResult<HttpStreamResponse> {
        let response = self.response(request).await?;
        let mut headers = HttpHeaders::new();
        for (name, value) in response.headers() {
            if let Ok(value) = value.to_str() {
                if name.as_str().eq_ignore_ascii_case("set-cookie") {
                    if let Some(existing) = headers.get("set-cookie").map(str::to_string) {
                        headers.insert("set-cookie", format!("{existing}\n{value}"));
                    } else {
                        headers.insert("set-cookie", value);
                    }
                } else {
                    headers.insert(name.as_str(), value);
                }
            }
        }
        Ok(HttpStreamResponse {
            status_code: response.status().as_u16(),
            headers,
            body: Box::pin(
                response
                    .bytes_stream()
                    .map(|chunk| chunk.map(|b| b.to_vec()).map_err(network_error)),
            ),
        })
    }
}

#[cfg(test)]
mod network_error_tests {
    use super::network_error;
    use savor_domain::errors::ErrorCategory;

    #[test]
    fn builder_error_is_not_a_retryable_network_error() {
        // Cabeçalho com quebra de linha: o reqwest recusa ao montar, sem tocar a rede.
        let error = reqwest::Client::new()
            .get("http://example.invalid/")
            .header("X-Teste", "a\nb")
            .build()
            .map(|_| ())
            .map_err(network_error)
            .expect_err("o reqwest aceitou um cabeçalho inválido");
        assert_eq!(error.code.as_str(), "HTTP_REQUEST_INVALID");
        assert!(matches!(error.category, ErrorCategory::Input));
        assert!(!error.retryable);
        assert!(!error.user_message.contains("example.invalid"));
    }
}
