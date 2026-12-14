#![deny(unsafe_code)]

//! Infraestrutura de rede, HTTP, proxy, TLS, cookies e rate limit do Savor.

pub mod director;
pub mod http_client;
pub mod mock_client;
pub mod proxy;
pub mod rate_limit;
pub mod redirect;
pub mod retry;
pub mod ssrf;
pub mod timeout;
pub mod tls;

pub use director::{AsyncSleeper, RequestDirector, RequestPolicy, TokioSleeper};
pub use http_client::{HttpClient, HttpHeaders, HttpMethod, HttpRequest, HttpResponse};
pub use mock_client::MockHttpClient;
pub mod native_client;
pub use native_client::NativeHttpClient;
pub use proxy::{ProxyConfig, ProxyPolicy, ProxyScheme};
pub use rate_limit::{RateLimitPolicy, RateLimiter, TokenBucket};
pub use redirect::{
    is_cross_domain, is_redirect_status, prepare_redirect_request, resolve_redirect_url,
    RedirectPolicy, SENSITIVE_HEADERS,
};
pub use retry::{is_transient_error, is_transient_status, parse_retry_after, RetryPolicy};
pub use ssrf::SsrfPolicy;
pub use timeout::TimeoutPolicy;
pub use tls::{TlsPolicy, TlsVersion};
