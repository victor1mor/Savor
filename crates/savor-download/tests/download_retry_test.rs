#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Repetição no DASH e no download direto, e erro de rede transitório em todos os baixadores
//! (continuação da S0246b). Sem rede: cliente roteirizado por URL e relógio falso.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tempfile::tempdir;

use savor_domain::errors::{SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::ids::{ArtifactId, JobId, PlanId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::urls::MediaUrl;
use savor_download::dash::DashDownloader;
use savor_download::hls::HlsDownloader;
use savor_download::http::HttpDownloader;
use savor_download::{Downloader, TransferContext};
use savor_media::hls::model::HlsPlaylist;
use savor_media::hls::parser::parse_hls_playlist;
use savor_net::http_client::{
    HttpClient, HttpHeaders, HttpRequest, HttpResponse, HttpStreamResponse,
};
use savor_net::{AsyncSleeper, RetryPolicy};

// ---------------------------------------------------------------------------------------------
// Cliente roteirizado
// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
enum Step {
    /// Resposta com status, corpo e cabeçalhos.
    Status(u16, Vec<u8>, Vec<(&'static str, String)>),
    /// Erro do cliente (ex.: `HTTP_TRANSPORT` = conexão caída / tempo esgotado).
    NetErr(&'static str),
    /// Resposta em fluxo que entrega `Vec<u8>` e depois cai com erro de transporte.
    Cut(u16, Vec<u8>, Vec<(&'static str, String)>),
}

#[derive(Default)]
struct Scripted {
    steps: Mutex<HashMap<String, VecDeque<Step>>>,
    requests: Mutex<Vec<(String, Option<String>)>>,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    delay: Option<Duration>,
}

impl Scripted {
    fn with_delay(delay: Duration) -> Self {
        Self {
            delay: Some(delay),
            ..Self::default()
        }
    }

    fn script(&self, url: &str, steps: Vec<Step>) {
        self.steps
            .lock()
            .unwrap()
            .insert(url.to_string(), steps.into());
    }

    fn count(&self, url: &str) -> usize {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|(u, _)| u == url)
            .count()
    }

    fn ranges(&self, url: &str) -> Vec<Option<String>> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|(u, _)| u == url)
            .map(|(_, r)| r.clone())
            .collect()
    }

    async fn next(&self, request: &HttpRequest) -> Step {
        self.requests.lock().unwrap().push((
            request.url.clone(),
            request.headers.get("Range").map(str::to_string),
        ));
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_in_flight.fetch_max(now, Ordering::SeqCst);
        if let Some(delay) = self.delay {
            tokio::time::sleep(delay).await;
        }
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        let mut steps = self.steps.lock().unwrap();
        let queue = steps
            .get_mut(&request.url)
            .unwrap_or_else(|| panic!("sem roteiro para {}", request.url));
        if queue.len() > 1 {
            queue.pop_front().unwrap()
        } else {
            queue.front().cloned().expect("roteiro vazio")
        }
    }
}

fn headers(list: &[(&'static str, String)]) -> HttpHeaders {
    let mut h = HttpHeaders::new();
    for (k, v) in list {
        h.insert(*k, v.clone());
    }
    h
}

fn transport_error(code: &str) -> SavorError {
    SavorError::network(code, "connection reset by peer (simulado)")
}

#[async_trait]
impl HttpClient for Scripted {
    async fn send(&self, request: HttpRequest) -> SavorResult<HttpResponse> {
        match self.next(&request).await {
            Step::Status(code, body, hs) => {
                let mut r = HttpResponse::new(code, &request.url, body);
                r.headers = headers(&hs);
                Ok(r)
            }
            Step::NetErr(code) => Err(transport_error(code)),
            Step::Cut(..) => Err(transport_error("HTTP_TRANSPORT")),
        }
    }

    async fn send_stream(&self, request: HttpRequest) -> SavorResult<HttpStreamResponse> {
        match self.next(&request).await {
            Step::Status(code, body, hs) => Ok(HttpStreamResponse {
                status_code: code,
                headers: headers(&hs),
                body: Box::pin(futures_util::stream::once(async move { Ok(body) })),
            }),
            Step::NetErr(code) => Err(transport_error(code)),
            Step::Cut(code, part, hs) => {
                let items: Vec<SavorResult<Vec<u8>>> =
                    vec![Ok(part), Err(transport_error("HTTP_TRANSPORT"))];
                Ok(HttpStreamResponse {
                    status_code: code,
                    headers: headers(&hs),
                    body: Box::pin(futures_util::stream::iter(items)),
                })
            }
        }
    }
}

#[derive(Debug, Default)]
struct RecordingSleeper {
    waits: Mutex<Vec<Duration>>,
}

impl RecordingSleeper {
    fn waits(&self) -> Vec<Duration> {
        self.waits.lock().unwrap().clone()
    }
}

impl AsyncSleeper for RecordingSleeper {
    fn sleep(&self, duration: Duration) -> Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
        self.waits.lock().unwrap().push(duration);
        Box::pin(async {})
    }
}

fn ok(body: &[u8]) -> Step {
    Step::Status(200, body.to_vec(), Vec::new())
}

fn status(code: u16) -> Step {
    Step::Status(code, b"erro".to_vec(), Vec::new())
}

fn exact_policy(retries: u32) -> RetryPolicy {
    RetryPolicy::default()
        .with_max_retries(retries)
        .with_initial_backoff(Duration::from_millis(500))
        .with_max_backoff(Duration::from_secs(30))
        .with_backoff_factor(2.0)
        .with_jitter_factor(0.0)
}

// ---------------------------------------------------------------------------------------------
// DASH
// ---------------------------------------------------------------------------------------------

const MPD_URL: &str = "https://cdn.example.com/dash/vod.mpd";

fn mpd(segments: u32) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT{}S">
    <Period id="p0" start="PT0S">
        <AdaptationSet mimeType="video/mp4" contentType="video">
            <Representation id="video1" bandwidth="2000000" width="1920" height="1080">
                <SegmentTemplate initialization="init.mp4" media="seg_$Number$.m4s" duration="2" startNumber="1" />
            </Representation>
        </AdaptationSet>
    </Period>
</MPD>"#,
        segments * 2
    )
    .into_bytes()
}

/// Arquivo pronto que o baixador DASH deixa no staging (`art_<id>.tmp`); quem publica no destino
/// é quem chama (a CLI).
fn staged_output(dir: &std::path::Path) -> std::path::PathBuf {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, &mut files);
    let ready: Vec<_> = files
        .into_iter()
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            name.starts_with("art_") && name.ends_with(".tmp") && name.matches('.').count() == 1
        })
        .collect();
    assert_eq!(
        ready.len(),
        1,
        "esperava um arquivo pronto no staging: {ready:?}"
    );
    ready.into_iter().next().unwrap()
}

fn seg(n: u32) -> String {
    format!("https://cdn.example.com/dash/seg_{n}.m4s")
}

const INIT: &str = "https://cdn.example.com/dash/init.mp4";

fn dash_artifact() -> PlannedArtifact {
    let format = MediaFormat::new("video1", "mp4", MediaKind::Video, Protocol::Dash);
    PlannedArtifact::new(
        PlanId::new(),
        MediaUrl::parse(MPD_URL).unwrap(),
        format,
        "dash.mp4",
    )
}

/// DASH: 503 e queda de conexão num pedaço são repetidos; o arquivo sai inteiro e na ordem.
#[tokio::test]
async fn dash_segment_503_and_network_error_are_retried() {
    let client = Arc::new(Scripted::default());
    client.script(MPD_URL, vec![status(503), ok(&mpd(3))]);
    client.script(INIT, vec![ok(b"INIT_")]);
    client.script(&seg(1), vec![status(503), ok(b"S1_")]);
    client.script(&seg(2), vec![Step::NetErr("HTTP_TRANSPORT"), ok(b"S2_")]);
    client.script(&seg(3), vec![ok(b"S3")]);

    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = DashDownloader::new(client.clone())
        .with_concurrency(2)
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);

    let temp = tempdir().unwrap();
    let dest = tempdir().unwrap();
    let report = downloader
        .transfer(
            TransferContext::new(temp.path(), dest.path()),
            dash_artifact(),
        )
        .await
        .unwrap();

    assert_eq!(
        fs::read(staged_output(temp.path())).unwrap(),
        b"INIT_S1_S2_S3"
    );
    assert_eq!(report.bytes_transferred, 13);
    assert_eq!(client.count(MPD_URL), 2);
    assert_eq!(client.count(&seg(1)), 2);
    assert_eq!(client.count(&seg(2)), 2);
    assert_eq!(sleeper.waits().len(), 3);
}

/// DASH: 503 que nunca passa termina com erro claro depois do limite.
#[tokio::test]
async fn dash_segment_503_forever_fails_after_limit() {
    let client = Arc::new(Scripted::default());
    client.script(MPD_URL, vec![ok(&mpd(1))]);
    client.script(INIT, vec![ok(b"INIT_")]);
    client.script(&seg(1), vec![status(503)]);

    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = DashDownloader::new(client.clone())
        .with_retry_policy(exact_policy(3))
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);

    let temp = tempdir().unwrap();
    let err = downloader
        .transfer(
            TransferContext::new(temp.path(), temp.path()),
            dash_artifact(),
        )
        .await
        .unwrap_err();
    let text = format!("{err} {err:?}");
    assert!(text.contains("DASH_SEGMENT_FETCH_FAILED"), "{text}");
    assert!(text.contains("depois de 4 tentativas"), "{text}");
    assert_eq!(client.count(&seg(1)), 4);
    assert_eq!(
        sleeper.waits(),
        vec![
            Duration::from_millis(500),
            Duration::from_secs(1),
            Duration::from_secs(2)
        ]
    );
}

/// DASH: `Retry-After` respeitado.
#[tokio::test]
async fn dash_segment_retry_after_is_honored() {
    let client = Arc::new(Scripted::default());
    client.script(MPD_URL, vec![ok(&mpd(1))]);
    client.script(INIT, vec![ok(b"I")]);
    client.script(
        &seg(1),
        vec![
            Step::Status(429, Vec::new(), vec![("Retry-After", "9".to_string())]),
            ok(b"S"),
        ],
    );

    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = DashDownloader::new(client.clone())
        .with_retry_policy(exact_policy(3))
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);

    let temp = tempdir().unwrap();
    let dest = tempdir().unwrap();
    downloader
        .transfer(
            TransferContext::new(temp.path(), dest.path()),
            dash_artifact(),
        )
        .await
        .unwrap();
    assert_eq!(fs::read(staged_output(temp.path())).unwrap(), b"IS");
    assert_eq!(sleeper.waits(), vec![Duration::from_secs(9)]);
}

/// DASH: `with_concurrency(3)` pede 3 pedaços ao mesmo tempo e grava na ordem do manifesto.
/// Antes da mudança, o DASH ignorava a concorrência (máximo 1 em curso).
#[tokio::test]
async fn dash_fragment_concurrency_is_used_and_order_is_kept() {
    let client = Arc::new(Scripted::with_delay(Duration::from_millis(40)));
    client.script(MPD_URL, vec![ok(&mpd(6))]);
    client.script(INIT, vec![ok(b"I")]);
    for n in 1..=6 {
        client.script(&seg(n), vec![ok(format!("{n}").as_bytes())]);
    }

    let downloader = DashDownloader::new(client.clone()).with_concurrency(3);
    let temp = tempdir().unwrap();
    let dest = tempdir().unwrap();
    downloader
        .transfer(
            TransferContext::new(temp.path(), dest.path()),
            dash_artifact(),
        )
        .await
        .unwrap();

    assert_eq!(fs::read(staged_output(temp.path())).unwrap(), b"I123456");
    assert_eq!(client.max_in_flight.load(Ordering::SeqCst), 3);
}

/// DASH: concorrência 1 continua sequencial (padrão da biblioteca).
#[tokio::test]
async fn dash_default_concurrency_is_sequential() {
    let client = Arc::new(Scripted::with_delay(Duration::from_millis(10)));
    client.script(MPD_URL, vec![ok(&mpd(3))]);
    client.script(INIT, vec![ok(b"I")]);
    for n in 1..=3 {
        client.script(&seg(n), vec![ok(format!("{n}").as_bytes())]);
    }
    let downloader = DashDownloader::new(client.clone());
    let temp = tempdir().unwrap();
    let dest = tempdir().unwrap();
    downloader
        .transfer(
            TransferContext::new(temp.path(), dest.path()),
            dash_artifact(),
        )
        .await
        .unwrap();
    assert_eq!(fs::read(staged_output(temp.path())).unwrap(), b"I123");
    assert_eq!(client.max_in_flight.load(Ordering::SeqCst), 1);
}

// ---------------------------------------------------------------------------------------------
// Download direto
// ---------------------------------------------------------------------------------------------

const FILE_URL: &str = "https://files.example.com/video.mp4";

fn direct_artifact() -> PlannedArtifact {
    let format = MediaFormat::new("direct", "mp4", MediaKind::Video, Protocol::Direct);
    PlannedArtifact::new(
        PlanId::new(),
        MediaUrl::parse(FILE_URL).unwrap(),
        format,
        "video.mp4",
    )
}

fn staged(ctx: &TransferContext<'_>, artifact: &PlannedArtifact) -> Vec<u8> {
    let job = JobId::from_uuid(*artifact.plan_id.as_uuid());
    fs::read(ctx.staging_area(job).staged_artifact_path(artifact.id)).unwrap()
}

/// Direto: 503 e depois 200 baixa o arquivo inteiro.
#[tokio::test]
async fn direct_503_then_success() {
    let client = Arc::new(Scripted::default());
    client.script(
        FILE_URL,
        vec![
            status(503),
            Step::Status(
                200,
                b"0123456789".to_vec(),
                vec![("Content-Length", "10".to_string())],
            ),
        ],
    );
    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HttpDownloader::new(client.clone())
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let artifact = direct_artifact();
    let report = downloader
        .transfer(ctx.clone(), artifact.clone())
        .await
        .unwrap();
    assert_eq!(report.bytes_transferred, 10);
    assert_eq!(staged(&ctx, &artifact), b"0123456789");
    assert_eq!(client.count(FILE_URL), 2);
    assert_eq!(sleeper.waits().len(), 1);
}

/// Direto: conexão que não abre (erro de transporte) é repetida.
#[tokio::test]
async fn direct_network_error_before_response_is_retried() {
    let client = Arc::new(Scripted::default());
    client.script(
        FILE_URL,
        vec![
            Step::NetErr("HTTP_TRANSPORT"),
            Step::NetErr("DNS_TIMEOUT"),
            Step::Status(200, b"abc".to_vec(), Vec::new()),
        ],
    );
    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HttpDownloader::new(client.clone())
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let artifact = direct_artifact();
    downloader
        .transfer(ctx.clone(), artifact.clone())
        .await
        .unwrap();
    assert_eq!(staged(&ctx, &artifact), b"abc");
    assert_eq!(client.count(FILE_URL), 3);
    assert_eq!(sleeper.waits().len(), 2);
}

/// Direto: conexão que cai no meio do corpo é retomada do byte onde parou, com `Range`.
#[tokio::test]
async fn direct_connection_drop_mid_body_resumes_with_range() {
    let client = Arc::new(Scripted::default());
    client.script(
        FILE_URL,
        vec![
            Step::Cut(
                200,
                b"01234".to_vec(),
                vec![
                    ("Content-Length", "10".to_string()),
                    ("Accept-Ranges", "bytes".to_string()),
                    ("ETag", "\"v1\"".to_string()),
                ],
            ),
            Step::Status(
                206,
                b"56789".to_vec(),
                vec![
                    ("Content-Range", "bytes 5-9/10".to_string()),
                    ("Content-Length", "5".to_string()),
                    ("ETag", "\"v1\"".to_string()),
                ],
            ),
        ],
    );
    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HttpDownloader::new(client.clone())
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let artifact = direct_artifact();
    let report = downloader
        .transfer(ctx.clone(), artifact.clone())
        .await
        .unwrap();

    assert_eq!(staged(&ctx, &artifact), b"0123456789");
    assert_eq!(report.bytes_transferred, 10);
    assert_eq!(
        client.ranges(FILE_URL),
        vec![None, Some("bytes=5-".to_string())]
    );
    assert_eq!(sleeper.waits().len(), 1);
}

/// Direto em blocos (`Range`, caminho do googlevideo): queda no meio de um bloco retoma do byte
/// onde parou, sem baixar de novo o que ja foi gravado.
#[tokio::test]
async fn direct_chunked_range_drop_mid_chunk_resumes_from_offset() {
    let url = "https://rr1.googlevideo.com/videoplayback?id=1";
    let total: usize = 2_000_000;
    let data: Vec<u8> = (0..total).map(|i| (i % 251) as u8).collect();
    let half = 1_000_000;
    let client = Arc::new(Scripted::default());
    client.script(
        url,
        vec![
            Step::Cut(
                206,
                data[..half].to_vec(),
                vec![("Content-Range", format!("bytes 0-{}/{total}", total - 1))],
            ),
            Step::Status(
                206,
                data[half..].to_vec(),
                vec![(
                    "Content-Range",
                    format!("bytes {half}-{}/{total}", total - 1),
                )],
            ),
        ],
    );
    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HttpDownloader::new(client.clone())
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let format = MediaFormat::new("direct", "mp4", MediaKind::Video, Protocol::Direct);
    let mut artifact = PlannedArtifact::new(
        PlanId::new(),
        MediaUrl::parse(url).unwrap(),
        format,
        "v.mp4",
    );
    artifact.expected_size_bytes = Some(total as u64);
    let report = downloader
        .transfer(ctx.clone(), artifact.clone())
        .await
        .unwrap();
    assert_eq!(report.bytes_transferred, total as u64);
    assert_eq!(staged(&ctx, &artifact), data);
    assert_eq!(
        client.ranges(url),
        vec![
            Some(format!("bytes=0-{}", total - 1)),
            Some(format!("bytes={half}-{}", total - 1)),
        ]
    );
    assert_eq!(sleeper.waits().len(), 1);
}

/// Direto: queda que nunca passa termina com erro claro depois do limite.
#[tokio::test]
async fn direct_connection_drop_forever_fails_after_limit() {
    let client = Arc::new(Scripted::default());
    client.script(FILE_URL, vec![Step::NetErr("HTTP_TRANSPORT")]);
    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HttpDownloader::new(client.clone())
        .with_retry_policy(exact_policy(2))
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);
    let temp = tempdir().unwrap();
    let err = downloader
        .transfer(
            TransferContext::new(temp.path(), temp.path()),
            direct_artifact(),
        )
        .await
        .unwrap_err();
    let text = format!("{err}");
    assert!(text.contains("HTTP_TRANSPORT"), "{text}");
    assert!(text.contains("desistiu depois de 3 tentativas"), "{text}");
    assert_eq!(client.count(FILE_URL), 3);
    assert_eq!(
        sleeper.waits(),
        vec![Duration::from_millis(500), Duration::from_secs(1)]
    );
}

/// Direto: erro de rede que não é transitório (redirecionamento inseguro) não é repetido.
#[tokio::test]
async fn direct_permanent_network_error_is_not_retried() {
    let client = Arc::new(Scripted::default());
    client.script(FILE_URL, vec![Step::NetErr("INSECURE_REDIRECT")]);
    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HttpDownloader::new(client.clone())
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);
    let temp = tempdir().unwrap();
    let err = downloader
        .transfer(
            TransferContext::new(temp.path(), temp.path()),
            direct_artifact(),
        )
        .await
        .unwrap_err();
    assert!(format!("{err}").contains("INSECURE_REDIRECT"));
    assert_eq!(client.count(FILE_URL), 1);
    assert!(sleeper.waits().is_empty());
}

#[tokio::test]
async fn direct_terminal_rate_limit_uses_only_valid_retry_after() {
    for (enabled, status, wait, expected) in [
        (true, 429, Some("7200"), "7200 s"),
        (true, 429, Some("dado-privado"), "mais tarde"),
        (true, 429, None, "mais tarde"),
        (true, 503, None, ""),
        (false, 429, Some("7"), ""),
    ] {
        let client = Arc::new(Scripted::default());
        let headers = wait
            .map(|s| ("Retry-After", s.to_owned()))
            .into_iter()
            .collect();
        client.script(FILE_URL, vec![Step::Status(status, vec![], headers)]);
        let mut downloader = HttpDownloader::new(client.clone()).with_retry_policy(exact_policy(0));
        if enabled {
            downloader = downloader.with_rate_limit_code("TEST_RATE_LIMITED");
        }
        let temp = tempdir().unwrap();
        let error = downloader
            .transfer(
                TransferContext::new(temp.path(), temp.path()),
                direct_artifact(),
            )
            .await
            .unwrap_err()
            .to_savor_error();
        assert_eq!(client.count(FILE_URL), 1);
        if expected.is_empty() {
            assert_eq!(error.code.as_str(), "HTTP_DOWNLOAD_FAILED");
        } else {
            assert_eq!(error.code.as_str(), "TEST_RATE_LIMITED");
            assert!(error.user_message.contains(expected));
            assert!(
                !error.user_message.contains("privado") && !error.user_message.contains("https://")
            );
        }
    }
}

/// Direto: `Retry-After` respeitado e, acima do limite, desiste na hora.
#[tokio::test]
async fn direct_retry_after_honored_and_capped() {
    let client = Arc::new(Scripted::default());
    client.script(
        FILE_URL,
        vec![
            Step::Status(503, Vec::new(), vec![("Retry-After", "4".to_string())]),
            Step::Status(503, Vec::new(), vec![("Retry-After", "7200".to_string())]),
        ],
    );
    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HttpDownloader::new(client.clone())
        .with_retry_policy(exact_policy(5))
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);
    let temp = tempdir().unwrap();
    let err = downloader
        .transfer(
            TransferContext::new(temp.path(), temp.path()),
            direct_artifact(),
        )
        .await
        .unwrap_err();
    let text = format!("{err}");
    assert!(text.contains("esperar 7200 s"), "{text}");
    assert_eq!(client.count(FILE_URL), 2);
    assert_eq!(sleeper.waits(), vec![Duration::from_secs(4)]);
}

// ---------------------------------------------------------------------------------------------
// HLS: erro de rede (a S0246b só repetia status)
// ---------------------------------------------------------------------------------------------

/// HLS: queda de conexão num pedaço é repetida.
#[tokio::test]
async fn hls_segment_network_error_is_retried() {
    let client = Arc::new(Scripted::default());
    let seg_url = "https://cdn.example.com/hls/seg1.ts";
    client.script(seg_url, vec![Step::NetErr("HTTP_TRANSPORT"), ok(b"HLS")]);
    let playlist = match parse_hls_playlist(
        "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\nseg1.ts\n#EXT-X-ENDLIST\n",
    )
    .unwrap()
    {
        HlsPlaylist::Media(m) => m,
        HlsPlaylist::Master(_) => panic!("esperava mídia"),
    };
    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HlsDownloader::new(client.clone())
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let job = JobId::new();
    let artifact_id = ArtifactId::new();
    downloader
        .download_vod_playlist(
            &ctx,
            artifact_id,
            job,
            &playlist,
            "https://cdn.example.com/hls/v.m3u8",
        )
        .await
        .unwrap();
    assert_eq!(
        fs::read(ctx.staging_area(job).staged_artifact_path(artifact_id)).unwrap(),
        b"HLS"
    );
    assert_eq!(client.count(seg_url), 2);
    assert_eq!(sleeper.waits().len(), 1);
}
