#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use savor_net::director::AsyncSleeper;
use savor_net::{
    HttpResponse, MockHttpClient, RateLimitPolicy, RateLimiter, RequestDirector, RequestPolicy,
    TokenBucket,
};

#[derive(Debug, Clone, Default)]
struct TestSleeper {
    total_slept: Arc<Mutex<Duration>>,
    sleep_calls: Arc<Mutex<Vec<Duration>>>,
}

impl AsyncSleeper for TestSleeper {
    fn sleep(
        &self,
        duration: Duration,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
        let total = self.total_slept.clone();
        let calls = self.sleep_calls.clone();
        Box::pin(async move {
            let mut t = total.lock().unwrap();
            *t += duration;
            let mut c = calls.lock().unwrap();
            c.push(duration);
        })
    }
}

#[tokio::test]
async fn test_token_bucket_basic_reserve() {
    let mut bucket = TokenBucket::new(2.0, 2.0);
    let start = SystemTime::now();

    // Consome 2 tokens (capacidade total)
    assert_eq!(bucket.reserve(1.0, start), Duration::ZERO);
    assert_eq!(bucket.reserve(1.0, start), Duration::ZERO);

    // Consome 1 token adicional -> saldo negativo (-1.0 token), aguarda 0.5s
    let wait = bucket.reserve(1.0, start);
    assert_eq!(wait.as_millis(), 500); // 1 token / 2.0 req/s = 500ms

    // O tempo passa 0.5s para pagar o débito do 3º token
    let at_paid = start + Duration::from_millis(500);
    // No tempo 1.0s (mais 0.5s), 1 token adicional é acumulado
    let at_next = at_paid + Duration::from_millis(500);
    let wait_next = bucket.reserve(1.0, at_next);
    assert_eq!(wait_next, Duration::ZERO);
}

#[test]
fn test_rate_limit_policy_effective_caps() {
    let policy = RateLimitPolicy::disabled()
        .with_global_max_requests_per_sec(10)
        .with_host_max_requests_per_sec("api.example.com", 20) // Teto global de 10 reduz para 10
        .with_host_max_requests_per_sec("slow.example.com", 2)
        .with_global_max_bytes_per_sec(1024 * 1024) // 1 MB/s
        .with_host_max_bytes_per_sec("fast.example.com", 10 * 1024 * 1024); // Reduz para 1 MB/s

    assert_eq!(
        policy.get_effective_host_requests_per_sec("api.example.com"),
        Some(10)
    );
    assert_eq!(
        policy.get_effective_host_requests_per_sec("slow.example.com"),
        Some(2)
    );
    assert_eq!(
        policy.get_effective_host_requests_per_sec("other.example.com"),
        Some(10)
    );

    assert_eq!(
        policy.get_effective_host_bytes_per_sec("fast.example.com"),
        Some(1024 * 1024)
    );
}

#[tokio::test]
async fn test_rate_limiter_requests_throttling() {
    let policy = RateLimitPolicy::disabled().with_global_max_requests_per_sec(2); // 2 req/s
    let limiter = RateLimiter::new(policy);
    let sleeper = TestSleeper::default();

    // Primeira e segunda requisições imediatas
    limiter
        .acquire_request_permit("example.com", &sleeper)
        .await;
    limiter
        .acquire_request_permit("example.com", &sleeper)
        .await;
    assert_eq!(*sleeper.total_slept.lock().unwrap(), Duration::ZERO);

    // Terceira requisição deve forçar o sleep
    limiter
        .acquire_request_permit("example.com", &sleeper)
        .await;
    let slept = *sleeper.total_slept.lock().unwrap();
    assert!(slept > Duration::ZERO);
    assert!((490..=510).contains(&slept.as_millis()));
}

#[tokio::test]
async fn test_rate_limiter_bytes_throttling() {
    let policy = RateLimitPolicy::disabled().with_global_max_bytes_per_sec(1000); // 1000 bytes/s
    let limiter = RateLimiter::new(policy);
    let sleeper = TestSleeper::default();

    // Consome 1000 bytes (toda a capacidade)
    limiter
        .acquire_bytes_permit(1000, "example.com", &sleeper)
        .await;
    assert_eq!(*sleeper.total_slept.lock().unwrap(), Duration::ZERO);

    // Tenta consumir +500 bytes -> deve dormir por ~0.5s (500 / 1000)
    limiter
        .acquire_bytes_permit(500, "example.com", &sleeper)
        .await;
    let slept = *sleeper.total_slept.lock().unwrap();
    assert!((490..=510).contains(&slept.as_millis()));
}

#[tokio::test]
async fn test_rate_limiter_fairness_between_hosts() {
    let policy = RateLimitPolicy::disabled()
        .with_global_max_requests_per_sec(100) // limite global alto
        .with_host_max_requests_per_sec("hostA.com", 1); // Host A limitado a 1 req/s

    let limiter = RateLimiter::new(policy);
    let sleeper = TestSleeper::default();

    // Host A consome seu limite
    limiter.acquire_request_permit("hostA.com", &sleeper).await;

    // Host B faz requisição e NÃO deve ser afetado pelo limite do Host A
    limiter.acquire_request_permit("hostB.com", &sleeper).await;
    assert_eq!(*sleeper.total_slept.lock().unwrap(), Duration::ZERO);

    // Segunda requisição ao Host A deve dormir
    limiter.acquire_request_permit("hostA.com", &sleeper).await;
    assert!(*sleeper.total_slept.lock().unwrap() > Duration::ZERO);
}

#[tokio::test]
async fn test_request_director_applies_rate_limits() {
    let mock_client = MockHttpClient::new();
    mock_client.set_default_response(HttpResponse::new(200, "https://example.com", Vec::new()));
    let rate_policy = RateLimitPolicy::disabled().with_global_max_requests_per_sec(1); // 1 req/s
    let policy = RequestPolicy::empty().with_rate_limit_policy(rate_policy);

    let sleeper = Arc::new(TestSleeper::default());
    let director = RequestDirector::new(mock_client, policy).with_sleeper(sleeper.clone());

    // Requisição 1 passa sem atraso
    let res1 = director
        .execute(savor_net::HttpRequest::get("https://example.com/api1"))
        .await;
    assert!(res1.is_ok());
    assert_eq!(*sleeper.total_slept.lock().unwrap(), Duration::ZERO);

    // Requisição 2 atinge o limite e dorme
    let res2 = director
        .execute(savor_net::HttpRequest::get("https://example.com/api2"))
        .await;
    assert!(res2.is_ok());
    assert!(*sleeper.total_slept.lock().unwrap() > Duration::ZERO);
}
