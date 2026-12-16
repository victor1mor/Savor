#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tempfile::tempdir;

use savor_domain::ids::{JobId, PlanId};
use savor_domain::job::FragmentStatus;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::progress::ProgressThrottleConfig;
use savor_domain::urls::MediaUrl;
use savor_download::hls::{FragmentStore, HlsDownloader, InMemoryFragmentStore};
use savor_download::{Downloader, TransferContext};
use savor_net::http_client::HttpResponse;
use savor_net::mock_client::MockHttpClient;

#[tokio::test]
async fn live_ts_empty_first_window_keeps_fragments_on_interruption_or_track_loss() {
    use savor_domain::errors::{DownloadError, MediaError};
    use savor_download::{CancelMode, CancellationToken, PauseToken};
    use savor_media::{MediaBackend, MediaOperation, MediaOutput, MediaProbe};

    struct Remux {
        pause: Option<PauseToken>,
        stop: Option<CancellationToken>,
    }

    #[async_trait::async_trait]
    impl MediaBackend for Remux {
        async fn probe(&self, path: &std::path::Path) -> Result<MediaProbe, MediaError> {
            let extra_audio =
                self.pause.is_none() && self.stop.is_none() && path.ends_with("period_0.ts");
            let mut probe = MediaProbe::new("mpegts", if extra_audio { 3 } else { 2 });
            probe.has_video = true;
            probe.has_audio = true;
            probe.duration_secs = Some(4.0);
            Ok(probe)
        }

        async fn execute(&self, operation: MediaOperation) -> Result<MediaOutput, MediaError> {
            let MediaOperation::Remux { output_path, .. } = operation else {
                panic!("esperada remultiplexação");
            };
            fs::write(&output_path, [0x47; 376]).unwrap();
            if let Some(token) = &self.pause {
                token.pause();
            }
            if let Some(token) = &self.stop {
                token.cancel(CancelMode::Graceful);
            }
            Ok(MediaOutput::new(output_path))
        }
    }

    for (pause, stop) in [
        (None, None),
        (Some(PauseToken::new()), None),
        (None, Some(CancellationToken::new())),
    ] {
        let temp = tempdir().unwrap();
        let client = Arc::new(MockHttpClient::new());
        let url = "https://example.rumble.cloud/live.m3u8";
        let empty = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:41\n";
        client.push_response(HttpResponse::new(200, url, empty.as_bytes().to_vec()));
        for (seq, period) in [(41, 7), (42, 8)] {
            let list = format!(
                "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:{seq}\n\
                 #EXT-X-DISCONTINUITY-SEQUENCE:{period}\n#EXTINF:2,\n{seq}.ts\n"
            );
            client.push_response(HttpResponse::new(200, url, list.into_bytes()));
            client.push_response(HttpResponse::new(
                200,
                format!("https://example.rumble.cloud/{seq}.ts"),
                vec![0x47; 188],
            ));
        }
        client.push_response(HttpResponse::new(410, url, Vec::new()));
        let mut ctx = TransferContext::new(temp.path(), temp.path());
        ctx.user_agent = Some("Savor/1.0");
        ctx.pause_token = pause.clone();
        ctx.cancellation_token = stop.clone();
        let id = PlanId::new();
        let format = savor_domain::formats::MediaFormat::new(
            "live",
            "m3u8",
            MediaKind::LiveStream,
            Protocol::Hls,
        );
        let artifact = PlannedArtifact::new(id, MediaUrl::parse(url).unwrap(), format, "live.ts");
        let stage = ctx.staging_area(JobId::from_uuid(*id.as_uuid()));
        let output = stage.staged_artifact_path(artifact.id);
        let result = HlsDownloader::new(client)
            .with_media_backend(Arc::new(Remux {
                pause: pause.clone(),
                stop: stop.clone(),
            }))
            .with_live_poll_interval(Duration::from_millis(1))
            .transfer(ctx, artifact)
            .await;
        if stop.is_some() {
            assert_eq!(result.unwrap().bytes_transferred, 376);
        } else if pause.is_some() {
            assert!(matches!(result, Err(DownloadError::Paused(_))));
        } else {
            assert_eq!(
                result.unwrap_err().to_savor_error().code.as_str(),
                "HLS_DISCONTINUITY_FAILED"
            );
        }
        assert_eq!(output.exists(), stop.is_some());
        let saved = fs::read_dir(stage.job_dir())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_string_lossy().starts_with("frag_"))
            .count();
        assert_eq!(saved, 2);
    }
}

#[tokio::test]
#[ignore = "gera MPEG-TS local com FFmpeg e confere os pacotes com ffprobe"]
async fn live_ts_restarts_dts_after_manifest_refresh() {
    check_ts_restart(None, None).await;
    check_ts_restart(Some("-vn"), Some(404)).await;
    check_ts_restart(Some("-an"), Some(410)).await;
}

async fn check_ts_restart(disable: Option<&str>, last_status: Option<u16>) {
    use std::process::Command;
    let temp = tempdir().unwrap();
    let client = Arc::new(MockHttpClient::new());
    let url = "https://example.rumble.cloud/live.m3u8";
    let first = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:41\n#EXTINF:2,\na.ts\n";
    let mut next = format!("{first}#EXT-X-DISCONTINUITY\n#EXTINF:2,\nb.ts\n");
    if last_status.is_none() {
        next.push_str("#EXT-X-ENDLIST\n");
    }
    let probe = |path: &std::path::Path| {
        let out = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_packets",
                "-show_data_hash",
                "sha256",
                "-show_entries",
                "packet=stream_index,dts_time,data_hash:format=duration",
                "-of",
                "json",
            ])
            .arg(path)
            .output()
            .unwrap();
        assert!(out.status.success());
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let mut expected = [Vec::new(), Vec::new()];
    for (name, manifest, hz) in [("a.ts", first, 440), ("b.ts", next.as_str(), 880)] {
        let segment = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error"])
            .args(["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24"])
            .args(["-f", "lavfi", "-i"])
            .arg(format!("sine=frequency={hz}:sample_rate=44100"))
            .args(["-t", "2", "-c:v", "libx264", "-g", "48", "-threads", "2"])
            .args(["-preset", "ultrafast", "-c:a", "aac", "-ac", "2"])
            .args(disable)
            .args(["-muxdelay", "0", "-f", "mpegts", "pipe:1"])
            .output()
            .unwrap();
        assert!(segment.status.success());
        let input = temp.path().join(name);
        fs::write(&input, &segment.stdout).unwrap();
        for p in probe(&input)["packets"].as_array().unwrap() {
            assert!(p["data_hash"].is_string());
            expected[p["stream_index"].as_u64().unwrap() as usize].push(p["data_hash"].clone());
        }
        client.push_response(HttpResponse::new(200, url, manifest.as_bytes().to_vec()));
        client.push_response(HttpResponse::new(
            200,
            format!("https://example.rumble.cloud/{name}"),
            segment.stdout,
        ));
    }
    if let Some(status) = last_status {
        client.push_response(HttpResponse::new(status, url, Vec::new()));
    }
    let id = PlanId::new();
    let mut ctx = TransferContext::new(temp.path(), temp.path());
    ctx.user_agent = Some("Savor/1.0");
    let format = savor_domain::formats::MediaFormat::new(
        "live",
        "m3u8",
        MediaKind::LiveStream,
        Protocol::Hls,
    );
    let artifact = PlannedArtifact::new(id, MediaUrl::parse(url).unwrap(), format, "capture.ts");
    let output = ctx
        .staging_area(JobId::from_uuid(*id.as_uuid()))
        .staged_artifact_path(artifact.id);
    let report = HlsDownloader::new(client)
        .with_live_poll_interval(Duration::from_millis(1))
        .transfer(ctx, artifact)
        .await
        .unwrap();
    let data = probe(&output);
    let duration = data["format"]["duration"]
        .as_str()
        .unwrap()
        .parse::<f64>()
        .unwrap();
    assert!((duration - 4.0).abs() < 0.15, "duração {duration}");
    assert!(!expected[0].is_empty());
    assert_eq!(expected[1].is_empty(), disable.is_some());
    for (i, reference) in expected.iter().enumerate() {
        let mut previous = f64::NEG_INFINITY;
        let mut hashes = Vec::new();
        for p in data["packets"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["stream_index"] == i)
        {
            let dts = p["dts_time"].as_str().unwrap().parse::<f64>().unwrap();
            assert!(dts > previous);
            previous = dts;
            hashes.push(p["data_hash"].clone());
        }
        assert!(&hashes == reference);
    }
    let bytes = fs::read(&output).unwrap();
    assert_eq!(report.bytes_transferred, bytes.len() as u64);
    assert_eq!(
        report.checksum_blake3,
        Some(blake3::hash(&bytes).to_hex().to_string())
    );
}

#[tokio::test]
async fn test_hls_live_stream_polling_and_finalization() {
    let mock_client = Arc::new(MockHttpClient::new());
    let manifest_url = "https://example.com/hls/live.m3u8";

    // 1º Polling: 2 segmentos, sem #EXT-X-ENDLIST (is_endlist = false)
    let manifest1 = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:2
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:2.0,
seg0.ts
#EXTINF:2.0,
seg1.ts
"#;

    // 2º Polling: 3 segmentos (adiciona seg2.ts), sem #EXT-X-ENDLIST
    let manifest2 = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:2
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:2.0,
seg0.ts
#EXTINF:2.0,
seg1.ts
#EXTINF:2.0,
seg2.ts
"#;

    // 3º Polling: 3 segmentos, com #EXT-X-ENDLIST (finalização)
    let manifest3 = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:2
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:2.0,
seg0.ts
#EXTINF:2.0,
seg1.ts
#EXTINF:2.0,
seg2.ts
#EXT-X-ENDLIST
"#;

    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest1.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg0.ts",
        b"LIVE0_".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg1.ts",
        b"LIVE1_".to_vec(),
    ));

    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest2.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg2.ts",
        b"LIVE2_END".to_vec(),
    ));

    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest3.as_bytes().to_vec(),
    ));

    let progress_bytes = Arc::new(AtomicU64::new(0));
    let progress_clone = Arc::clone(&progress_bytes);

    let downloader = HlsDownloader::new(mock_client)
        .with_live_poll_interval(Duration::from_millis(1))
        .with_max_live_polls(10)
        .with_throttle_config(ProgressThrottleConfig::new(Duration::from_millis(1)))
        .with_progress_callback(move |snap| {
            progress_clone.store(snap.bytes_downloaded, Ordering::SeqCst);
        });

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("hls", "ts", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "live_output.ts");
    let artifact_id = artifact.id;

    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();

    assert_eq!(report.artifact_id, artifact_id);
    assert_eq!(report.bytes_transferred, 21); // 6 + 6 + 9 = 21
    assert!(report.checksum_blake3.is_some());
    assert_eq!(progress_bytes.load(Ordering::SeqCst), 21);

    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let staging = ctx.staging_area(job_id);
    let staged_file = staging.staged_artifact_path(artifact_id);
    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, b"LIVE0_LIVE1_LIVE2_END");
}

#[tokio::test]
async fn test_hls_live_stream_resumption_with_checkpoints() {
    let mock_client = Arc::new(MockHttpClient::new());
    let manifest_url = "https://example.com/hls/live_resume.m3u8";

    let manifest = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:2
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:2.0,
seg0.ts
#EXTINF:2.0,
seg1.ts
#EXT-X-ENDLIST
"#;

    // Antes, o teste plantava `frag_0.tmp` com checkpoint pelo índice interno (0); a retomada
    // agora é pela sequência de mídia + URI (achado 11 da auditoria). O fragmento #0 vem de uma
    // execução anterior de verdade, que falhou no #1.
    // 1ª execução: manifest, seg0 OK, seg1 404.
    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg0.ts",
        b"PART1_".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        404,
        "https://example.com/hls/seg1.ts",
        Vec::new(),
    ));
    // 2ª execução: manifest e só o seg1.
    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/hls/seg1.ts",
        b"PART2".to_vec(),
    ));

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());

    let plan_id = PlanId::new();
    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let staging = ctx.staging_area(job_id);

    let store = Arc::new(InMemoryFragmentStore::new());
    let downloader = HlsDownloader::new(mock_client.clone())
        .with_fragment_store(store.clone())
        .with_live_poll_interval(Duration::from_millis(1));

    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("hls", "ts", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "resume_output.ts");
    let artifact_id = artifact.id;

    assert!(downloader
        .transfer(ctx.clone(), artifact.clone())
        .await
        .is_err());
    let completed = store.load_checkpoints(job_id).await.unwrap();
    assert!(completed
        .iter()
        .any(|c| c.status == FragmentStatus::Completed && c.downloaded_bytes == 6));

    mock_client.clear_requests();
    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();
    assert!(
        mock_client
            .recorded_requests()
            .iter()
            .all(|r| !r.url.ends_with("seg0.ts")),
        "seg0 já estava pronto e conferido"
    );

    assert_eq!(report.artifact_id, artifact_id);
    assert_eq!(report.bytes_transferred, 11);

    let staged_file = staging.staged_artifact_path(artifact_id);
    let content = fs::read(&staged_file).unwrap();
    assert_eq!(content, b"PART1_PART2");
}

#[tokio::test]
async fn test_hls_live_duration_limit_counts_recorded_media_not_wall_clock() {
    let mock_client = Arc::new(MockHttpClient::new());
    let manifest_url = "https://example.com/hls/live_limit.m3u8";

    // A janela inicial da live já traz 4 segmentos de 5 s (20 s de mídia), sem ENDLIST.
    let manifest = r#"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:5
#EXT-X-MEDIA-SEQUENCE:0
#EXTINF:5.0,
seg0.ts
#EXTINF:5.0,
seg1.ts
#EXTINF:5.0,
seg2.ts
#EXTINF:5.0,
seg3.ts
"#;
    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url,
        manifest.as_bytes().to_vec(),
    ));
    for i in 0..2 {
        mock_client.push_response(HttpResponse::new(
            200,
            format!("https://example.com/hls/seg{i}.ts"),
            format!("SEG{i}_").into_bytes(),
        ));
    }

    // Limite de 10 s: só os 2 primeiros segmentos (10 s de mídia) entram no arquivo,
    // mesmo que o relógio ainda não tenha chegado a 10 s.
    let downloader = HlsDownloader::new(mock_client)
        .with_live_poll_interval(Duration::from_millis(1))
        .with_max_live_duration(Duration::from_secs(10));

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse(manifest_url).unwrap();
    let format =
        savor_domain::formats::MediaFormat::new("hls", "ts", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "live_limit.ts");
    let artifact_id = artifact.id;

    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();

    let job_id = JobId::from_uuid(*plan_id.as_uuid());
    let staged_file = ctx.staging_area(job_id).staged_artifact_path(artifact_id);
    assert_eq!(fs::read(&staged_file).unwrap(), b"SEG0_SEG1_");
    assert_eq!(report.bytes_transferred, 10);
}
