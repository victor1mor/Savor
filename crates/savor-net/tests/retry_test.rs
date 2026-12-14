#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(unsafe_code)]

use std::sync::{Arc, Mutex};

use std::time::{Duration, UNIX_EPOCH};

use async_trait::async_trait;
use savor_domain::errors::{SavorError, SavorResult};
use savor_net::{
    is_transient_error, is_transient_status, parse_retry_after, AsyncSleeper, HttpClient,
    HttpRequest, HttpResponse, RequestDirector, RequestPolicy, RetryPolicy,
};
use savor_testkit::FakeClock;

#[derive(Debug, Clone)]
struct FakeTestSleeper {
    clock: FakeClock,
    total_slept: Arc<Mutex<Duration>>,
    sleep_calls: Arc<Mutex<Vec<Duration>>>,
}

impl FakeTestSleeper {
    fn new(clock: FakeClock) -> Self {
        Self {
            clock,
            total_slept: Arc::new(Mutex::new(Duration::ZERO)),
            sleep_calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn total_slept(&self) -> Duration {
        *self.total_slept.lock().unwrap()
    }

    fn calls(&self) -> Vec<Duration> {
        self.sleep_calls.lock().unwrap().clone()
    }
}

impl AsyncSleeper for FakeTestSleeper {
    fn sleep(
        &self,
        duration: Duration,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
        self.clock.advance(duration);
        if let Ok(mut total) = self.total_slept.lock() {
            *total += duration;
        }
        if let Ok(mut calls) = self.sleep_calls.lock() {
            calls.push(duration);
        }
        Box::pin(async {})
    }
}

#[derive(Debug, Clone)]
struct SequencedMockClient {
    responses: Arc<Mutex<Vec<SavorResult<HttpResponse>>>>,
    calls: Arc<Mutex<usize>>,
}

impl SequencedMockClient {
    fn new(responses: Vec<SavorResult<HttpResponse>>) -> Self {
        Self {
            responses: Arc::new(Mutex::new(responses)),
            calls: Arc::new(Mutex::new(0)),
        }
    }

    fn call_count(&self) -> usize {
        *self.calls.lock().unwrap()
    }
}

#[async_trait]
impl HttpClient for SequencedMockClient {
    async fn send(&self, _request: HttpRequest) -> SavorResult<HttpResponse> {
        let mut calls = self.calls.lock().unwrap();
        let index = *calls;
        *calls += 1;

        let responses = self.responses.lock().unwrap();
        if index < responses.len() {
            responses[index].clone()
        } else {
            responses
                .last()
                .cloned()
                .unwrap_or_else(|| Ok(HttpResponse::new(200, "https://example.com", Vec::new())))
        }
    }
}

#[tokio::test]
async fn test_transient_status_codes_and_error_classification() {
    assert!(is_transient_status(408));
    assert!(is_transient_status(425));
    assert!(is_transient_status(429));
    assert!(is_transient_status(500));
    assert!(is_transient_status(502));
    assert!(is_transient_status(503));
    assert!(is_transient_status(504));

    assert!(!is_transient_status(200));
    assert!(!is_transient_status(400));
    assert!(!is_transient_status(401));
    assert!(!is_transient_status(403));
    assert!(!is_transient_status(404));

    let net_err = SavorError::network("ERR_NET", "conexão caiu");
    assert!(is_transient_error(&net_err));

    let input_err = SavorError::input("ERR_INP", "url invalida");
    assert!(!is_transient_error(&input_err));
}

#[tokio::test]
async fn test_parse_retry_after_header() {
    let now = UNIX_EPOCH + Duration::from_secs(1_000_000);

    // Parse segundos inteiros
    assert_eq!(
        parse_retry_after("120", now),
        Some(Duration::from_secs(120))
    );

    // Parse data HTTP no futuro
    let date_str = "Wed, 21 Oct 2015 07:28:00 GMT";
    let base_now = UNIX_EPOCH + Duration::from_secs(1_445_412_400); // 80s antes
    assert_eq!(
        parse_retry_after(date_str, base_now),
        Some(Duration::from_secs(80))
    );

    // Parse data HTTP no passado
    let past_now = UNIX_EPOCH + Duration::from_secs(1_445_412_500); // 20s depois
    assert_eq!(parse_retry_after(date_str, past_now), Some(Duration::ZERO));
}

#[tokio::test]
async fn test_exponential_backoff_calculation_and_cap() {
    let policy = RetryPolicy::default()
        .with_initial_backoff(Duration::from_millis(100))
        .with_max_backoff(Duration::from_millis(500))
        .with_backoff_factor(2.0)
        .with_jitter_factor(0.0); // Sem jitter para teste exato

    // attempt 1: 100ms
    assert_eq!(policy.calculate_delay(1, 0.5), Duration::from_millis(100));
    // attempt 2: 200ms
    assert_eq!(policy.calculate_delay(2, 0.5), Duration::from_millis(200));
    // attempt 3: 400ms
    assert_eq!(policy.calculate_delay(3, 0.5), Duration::from_millis(400));
    // attempt 4: capped em 500ms
    assert_eq!(policy.calculate_delay(4, 0.5), Duration::from_millis(500));
}

#[tokio::test]
async fn test_retry_on_503_service_unavailable_with_fake_clock() {
    let clock = FakeClock::epoch();
    let sleeper = FakeTestSleeper::new(clock);

    let client = SequencedMockClient::new(vec![
        Ok(HttpResponse::new(503, "https://example.com", Vec::new())),
        Ok(HttpResponse::new(503, "https://example.com", Vec::new())),
        Ok(HttpResponse::new(
            200,
            "https://example.com",
            Vec::from("sucesso"),
        )),
    ]);

    let retry_policy = RetryPolicy::default()
        .with_max_retries(3)
        .with_initial_backoff(Duration::from_millis(100))
        .with_jitter_factor(0.0);

    let request_policy = RequestPolicy::default().with_retry_policy(retry_policy);

    let director = RequestDirector::new(client.clone(), request_policy)
        .with_sleeper(Arc::new(sleeper.clone()));

    let res = director
        .execute(HttpRequest::get("https://example.com"))
        .await
        .unwrap();

    assert_eq!(res.status_code, 200);
    assert_eq!(res.body, Vec::from("sucesso"));
    assert_eq!(client.call_count(), 3);
    assert_eq!(sleeper.calls().len(), 2);
    assert_eq!(sleeper.total_slept(), Duration::from_millis(300)); // 100ms + 200ms
}

#[tokio::test]
async fn test_honor_retry_after_header() {
    let clock = FakeClock::epoch();
    let sleeper = FakeTestSleeper::new(clock);

    let mut response_429 = HttpResponse::new(429, "https://example.com", Vec::new());
    response_429.headers.insert("Retry-After", "5"); // 5 segundos

    let client = SequencedMockClient::new(vec![
        Ok(response_429),
        Ok(HttpResponse::new(
            200,
            "https://example.com",
            Vec::from("ok"),
        )),
    ]);

    let retry_policy = RetryPolicy::default()
        .with_max_retries(2)
        .with_initial_backoff(Duration::from_millis(100))
        .with_honor_retry_after(true);

    let request_policy = RequestPolicy::default().with_retry_policy(retry_policy);

    let director = RequestDirector::new(client.clone(), request_policy)
        .with_sleeper(Arc::new(sleeper.clone()));

    let res = director
        .execute(HttpRequest::get("https://example.com"))
        .await
        .unwrap();

    assert_eq!(res.status_code, 200);
    assert_eq!(client.call_count(), 2);
    assert_eq!(sleeper.calls().len(), 1);
    assert_eq!(sleeper.total_slept(), Duration::from_secs(5)); // Respeitou 5s do Retry-After
}

#[tokio::test]
async fn test_non_idempotent_retry_disabled_by_default() {
    let clock = FakeClock::epoch();
    let sleeper = FakeTestSleeper::new(clock);

    let client = SequencedMockClient::new(vec![
        Ok(HttpResponse::new(500, "https://example.com", Vec::new())),
        Ok(HttpResponse::new(200, "https://example.com", Vec::new())),
    ]);

    let retry_policy = RetryPolicy::default()
        .with_max_retries(3)
        .with_allow_non_idempotent_retry(false); // Padrão

    let request_policy = RequestPolicy::default().with_retry_policy(retry_policy);

    let director = RequestDirector::new(client.clone(), request_policy)
        .with_sleeper(Arc::new(sleeper.clone()));

    let res = director
        .execute(HttpRequest::post("https://example.com", Vec::new()))
        .await
        .unwrap();

    // Retornou o 500 sem re-tentar porque POST não é idempotente por padrão
    assert_eq!(res.status_code, 500);
    assert_eq!(client.call_count(), 1);
    assert_eq!(sleeper.calls().len(), 0);
}
