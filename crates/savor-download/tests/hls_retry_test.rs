#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Repetição de pedaço HLS com status HTTP transitório (S0246b, HTTP 503 do CDN da Steam).
//! Sem rede: cliente falso e relógio falso que só anota as esperas.

use std::fs;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tempfile::tempdir;

use savor_domain::ids::{ArtifactId, JobId};
use savor_download::hls::HlsDownloader;
use savor_download::TransferContext;
use savor_media::hls::model::HlsPlaylist;
use savor_media::hls::parser::parse_hls_playlist;
use savor_net::http_client::HttpResponse;
use savor_net::mock_client::MockHttpClient;
use savor_net::{AsyncSleeper, RetryPolicy};

const MANIFEST_URL: &str = "https://cdn.example.com/trailer/video.m3u8";
const SEG1: &str = "https://cdn.example.com/trailer/seg1.m4s";
const SEG2: &str = "https://cdn.example.com/trailer/seg2.m4s";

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

fn playlist() -> savor_media::hls::model::HlsMediaPlaylist {
    let manifest = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:6\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXTINF:6.0,\nseg1.m4s\n#EXTINF:6.0,\nseg2.m4s\n#EXT-X-ENDLIST\n";
    match parse_hls_playlist(manifest).unwrap() {
        HlsPlaylist::Media(media) => media,
        HlsPlaylist::Master(_) => panic!("esperava playlist de mídia"),
    }
}

/// Um pedaço só: as contagens e as esperas anotadas ficam deterministas.
fn single_segment_playlist() -> savor_media::hls::model::HlsMediaPlaylist {
    let manifest = "#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:6
#EXT-X-PLAYLIST-TYPE:VOD
#EXTINF:6.0,
seg1.m4s
#EXT-X-ENDLIST
";
    match parse_hls_playlist(manifest).unwrap() {
        HlsPlaylist::Media(media) => media,
        HlsPlaylist::Master(_) => panic!("esperava playlist de mídia"),
    }
}

fn status(code: u16, url: &str) -> HttpResponse {
    HttpResponse::new(code, url, b"Service Unavailable".to_vec())
}

fn segment_requests(client: &MockHttpClient, url: &str) -> usize {
    client
        .recorded_requests()
        .iter()
        .filter(|req| req.url == url)
        .count()
}

/// 503 seguido de sucesso: o pedaço é repetido e o arquivo sai inteiro, com o padrão de produção.
#[tokio::test]
async fn hls_segment_503_then_success_downloads_whole_file() {
    let client = Arc::new(MockHttpClient::new());
    client.push_response(status(503, SEG1));
    client.push_response(HttpResponse::new(200, SEG1, b"PART1_".to_vec()));
    client.push_response(status(503, SEG2));
    client.push_response(status(503, SEG2));
    client.push_response(HttpResponse::new(200, SEG2, b"PART2".to_vec()));

    let sleeper = Arc::new(RecordingSleeper::default());
    // Sem `with_retry_policy`: vale o padrão de produção (o mesmo da CLI).
    let downloader = HlsDownloader::new(client.clone())
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let job_id = JobId::new();
    let artifact_id = ArtifactId::new();
    let report = downloader
        .download_vod_playlist(&ctx, artifact_id, job_id, &playlist(), MANIFEST_URL)
        .await
        .unwrap();

    assert_eq!(report.bytes_transferred, 11);
    let staged = ctx.staging_area(job_id).staged_artifact_path(artifact_id);
    assert_eq!(fs::read(staged).unwrap(), b"PART1_PART2");
    assert_eq!(segment_requests(&client, SEG1), 2);
    assert_eq!(segment_requests(&client, SEG2), 3);

    // Espera crescente: 1ª repetição ~0,5 s, 2ª ~1 s (variação de ±25% no padrão).
    let waits = sleeper.waits();
    assert_eq!(waits.len(), 3);
    for wait in &waits {
        assert!(*wait >= Duration::from_millis(375) && *wait <= Duration::from_millis(1250));
    }
    let seg2_waits = &waits[1..];
    assert!(
        seg2_waits[1] > seg2_waits[0],
        "espera deve crescer: {seg2_waits:?}"
    );
}

/// 503 que nunca passa: termina com erro claro depois do limite, sem laço infinito.
#[tokio::test]
async fn hls_segment_503_forever_fails_after_limit_with_clear_error() {
    let client = Arc::new(MockHttpClient::new());
    client.set_default_response(status(503, SEG1));

    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HlsDownloader::new(client.clone())
        .with_retry_policy(
            RetryPolicy::default()
                .with_max_retries(5)
                .with_initial_backoff(Duration::from_millis(500))
                .with_max_backoff(Duration::from_secs(30))
                .with_backoff_factor(2.0)
                .with_jitter_factor(0.0),
        )
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let err = downloader
        .download_vod_playlist(
            &ctx,
            ArtifactId::new(),
            JobId::new(),
            &single_segment_playlist(),
            MANIFEST_URL,
        )
        .await
        .unwrap_err();

    let text = format!("{err} {err:?}");
    assert!(text.contains("HLS_SEGMENT_FETCH_FAILED"), "{text}");
    assert!(text.contains("Status HTTP 503"), "{text}");
    assert!(text.contains("depois de 6 tentativas"), "{text}");

    // 1 tentativa + 5 repetições, e para. A espera dobra: 0,5 + 1 + 2 + 4 + 8 s.
    assert_eq!(segment_requests(&client, SEG1), 6);
    assert_eq!(
        sleeper.waits(),
        vec![
            Duration::from_millis(500),
            Duration::from_secs(1),
            Duration::from_secs(2),
            Duration::from_secs(4),
            Duration::from_secs(8),
        ]
    );
}

/// `Retry-After` é respeitado: a espera é a que o servidor pediu, quando maior que a própria.
#[tokio::test]
async fn hls_segment_retry_after_is_honored() {
    let client = Arc::new(MockHttpClient::new());
    client.push_response(status(503, SEG1).with_header("Retry-After", "7"));
    client.push_response(HttpResponse::new(200, SEG1, b"A".to_vec()));
    client.push_response(status(429, SEG2).with_header("Retry-After", "2"));
    client.push_response(HttpResponse::new(200, SEG2, b"B".to_vec()));

    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HlsDownloader::new(client.clone())
        .with_retry_policy(RetryPolicy::default().with_jitter_factor(0.0))
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let job_id = JobId::new();
    let artifact_id = ArtifactId::new();
    downloader
        .download_vod_playlist(&ctx, artifact_id, job_id, &playlist(), MANIFEST_URL)
        .await
        .unwrap();

    let staged = ctx.staging_area(job_id).staged_artifact_path(artifact_id);
    assert_eq!(fs::read(staged).unwrap(), b"AB");
    assert_eq!(
        sleeper.waits(),
        vec![Duration::from_secs(7), Duration::from_secs(2)]
    );
}

/// `Retry-After` acima do limite: desiste na hora com erro claro, sem esperar uma hora.
#[tokio::test]
async fn hls_segment_retry_after_above_limit_fails_without_waiting() {
    let client = Arc::new(MockHttpClient::new());
    client.set_default_response(status(503, SEG1).with_header("Retry-After", "3600"));

    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HlsDownloader::new(client.clone())
        .with_max_retry_after(Duration::from_secs(60))
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let err = downloader
        .download_vod_playlist(
            &ctx,
            ArtifactId::new(),
            JobId::new(),
            &single_segment_playlist(),
            MANIFEST_URL,
        )
        .await
        .unwrap_err();

    let text = format!("{err} {err:?}");
    assert!(text.contains("esperar 3600 s"), "{text}");
    assert!(text.contains("limite de 60 s"), "{text}");
    assert_eq!(segment_requests(&client, SEG1), 1);
    assert!(sleeper.waits().is_empty());
}

/// Status que não é transitório (404) não é repetido: falha na primeira, como antes.
#[tokio::test]
async fn hls_segment_404_is_not_retried() {
    let client = Arc::new(MockHttpClient::new());
    client.set_default_response(status(404, SEG1));

    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HlsDownloader::new(client.clone())
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let err = downloader
        .download_vod_playlist(
            &ctx,
            ArtifactId::new(),
            JobId::new(),
            &single_segment_playlist(),
            MANIFEST_URL,
        )
        .await
        .unwrap_err();

    let text = format!("{err} {err:?}");
    assert!(text.contains("Status HTTP 404"), "{text}");
    assert_eq!(segment_requests(&client, SEG1), 1);
    assert!(sleeper.waits().is_empty());
}

/// O manifest também é repetido: 503 na lista HLS não derruba o trailer.
#[tokio::test]
async fn hls_manifest_503_then_success_is_retried() {
    let client = Arc::new(MockHttpClient::new());
    client.push_response(status(503, MANIFEST_URL));
    client.push_response(HttpResponse::new(
        200,
        MANIFEST_URL,
        b"#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\nseg1.m4s\n#EXT-X-ENDLIST\n".to_vec(),
    ));

    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HlsDownloader::new(client.clone())
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);

    let media = downloader
        .fetch_media_playlist(MANIFEST_URL, None)
        .await
        .unwrap();
    assert_eq!(media.segments.len(), 1);
    assert_eq!(sleeper.waits().len(), 1);
}

/// `RetryPolicy::disabled()` volta ao comportamento antigo: uma tentativa só.
#[tokio::test]
async fn hls_retry_can_be_disabled() {
    let client = Arc::new(MockHttpClient::new());
    client.set_default_response(status(503, SEG1));

    let sleeper = Arc::new(RecordingSleeper::default());
    let downloader = HlsDownloader::new(client.clone())
        .with_retry_policy(RetryPolicy::disabled())
        .with_retry_sleeper(sleeper.clone() as Arc<dyn AsyncSleeper>);

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let result = downloader
        .download_vod_playlist(
            &ctx,
            ArtifactId::new(),
            JobId::new(),
            &single_segment_playlist(),
            MANIFEST_URL,
        )
        .await;

    assert!(result.is_err());
    assert_eq!(segment_requests(&client, SEG1), 1);
    assert!(sleeper.waits().is_empty());
}
