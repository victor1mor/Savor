#![deny(unsafe_code)]
#![allow(clippy::unwrap_used)]

use std::process::Command;

use serde_json::Value;

const VIDEO: &str = "https://rumble.com/embed/v6zqf9a/";
const LIVE: &str = "https://rumble.com/embed/v1essrt/";

fn workspace() -> tempfile::TempDir {
    tempfile::tempdir_in(std::env::current_exe().unwrap().parent().unwrap()).unwrap()
}

fn cli(dir: &tempfile::TempDir, args: &[&str], expected: i32) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_savor-cli"));
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("SAVOR_") {
            cmd.env_remove(key);
        }
    }
    let output = cmd
        .current_dir(dir.path())
        .env("APPDATA", dir.path())
        .env("LOCALAPPDATA", dir.path())
        .env("XDG_CONFIG_HOME", dir.path())
        .env("HOME", dir.path())
        .env("SAVOR_STORAGE_URL", "sqlite::memory:")
        .env("SAVOR_DOWNLOAD_RETRIES", "0")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(expected));
    for stream in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(stream);
        for marker in [
            "rumble.cloud",
            "embedJS/",
            "tracking-example",
            "Users",
            "out-private",
            dir.path().to_string_lossy().as_ref(),
        ] {
            assert!(!text.contains(marker));
        }
        if !args.contains(&"show") {
            assert!(!text.contains("://"));
        }
    }
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn rumble_registration_and_refusals() {
    let dir = workspace();
    let list = cli(&dir, &["extractor", "list", "--json"], 0);
    assert_eq!(list.matches("\"rumble\"").count(), 1);
    let desc = cli(&dir, &["extractor", "show", "rumble"], 0);
    let desc: Value = serde_json::from_str(&desc).unwrap();
    assert_eq!(desc["id"], "rumble");
    assert_eq!(desc["state"], "stable");
    assert_eq!(desc["supported_hosts"][0], "rumble.com");
    assert!(desc["canary_url"] == VIDEO);
    for path in [
        "playlists/Example",
        "v123-test.html/extra",
        "shorts/v123/extra",
        "c/example.mp4",
        "embed/v1/extra.m3u8",
        "embed/v1.mpd",
    ] {
        let url = format!("https://rumble.com/{path}?name=tracking-example");
        cli(&dir, &["inspect", &url], 2);
        cli(&dir, &["formats", &url, "--json"], 2);
    }
    cli(
        &dir,
        &[
            "download",
            "https://example.rumble.cloud/tracking-example.mp4",
            "--dry-run",
            "--json",
        ],
        2,
    );
    for url in [
        "https://rumble.com/example/master.m3u8",
        "https://example.rumble.cloud/example/part.ts",
    ] {
        assert_eq!(savor_domain::redaction::redact_url(url), "[REDIGIDO]");
    }
}

#[tokio::test]
async fn rumble_redacted_plan_cannot_download_or_leak_queue_details() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::plan::DownloadPlan;
    use savor_domain::resource::ResourceIdentity;
    use savor_domain::urls::MediaUrl;

    let dir = workspace();
    let client = savor::Savor::builder()
        .storage_url("sqlite::memory:")
        .build()
        .await
        .unwrap();
    for platform in ["rumble", "example"] {
        let rumble = platform == "rumble";
        let input = if rumble {
            "https://rumble.com/embed/vabc1/"
        } else {
            "https://example.org/video"
        };
        let request = savor::DownloadRequest::builder()
            .url_str(input)
            .unwrap()
            .build()
            .unwrap();
        let identity = ResourceIdentity::new(
            PlatformId::parse(platform).unwrap(),
            ExtractorId::parse(platform).unwrap(),
            ContentId::parse("vabc1").unwrap(),
        );
        let mut format = MediaFormat::new("original", "mp4", MediaKind::Video, Protocol::Direct);
        let source = if rumble {
            "https://example.rumble.cloud/tracking-example.mp4"
        } else {
            "https://rumble.cloud.example.org/tracking-example.mp4"
        };
        format.url = Some(MediaUrl::parse(source).unwrap());
        let mut plan = DownloadPlan::builder(request.id, identity)
            .add_selected_format(format)
            .output_dir("out-private")
            .output_template("tracking-example")
            .build()
            .unwrap()
            .redacted();
        let printed = serde_json::to_string(&plan).unwrap();
        assert_eq!(printed.contains("tracking-example"), !rumble);
        assert_eq!(printed.contains("out-private"), !rumble);
        assert_eq!(plan.selected_formats[0].url.is_none(), rumble);
        if !rumble {
            assert!(savor_domain::redaction::redact_url(source) == source);
            plan.selected_formats[0].url = None;
        }
        plan.output_dir = dir.path().to_string_lossy().into_owned();
        let handle = client.submit_with_plan(request, plan).await.unwrap();
        let job = tokio::time::timeout(std::time::Duration::from_secs(10), handle.wait())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(job.state, savor_domain::job::JobState::Failed);
        let expected = if rumble {
            "UNRESOLVED_PLAN: Falha ao baixar a mídia do Rumble"
        } else {
            "UNRESOLVED_PLAN: Plan has no resolved media URL"
        };
        assert!(job.error_message.as_deref() == Some(expected));
    }
    client.shutdown().await;
}

#[tokio::test]
async fn rumble_hls_refresh_and_expiry() {
    use savor_domain::formats::MediaFormat;
    use savor_domain::ids::{JobId, PlanId};
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::plan::PlannedArtifact;
    use savor_domain::urls::MediaUrl;
    use savor_download::{hls::HlsDownloader, Downloader, TransferContext};
    use savor_net::{http_client::HttpResponse, mock_client::MockHttpClient};
    use std::sync::Arc;
    let first = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:41\n#EXTINF:2,\na.ts\n";
    let next = format!("{first}#EXTINF:2,\nb.ts\n#EXT-X-ENDLIST\n");
    let base = "https://example.rumble.cloud/";
    let list = format!("{base}live.m3u8");
    for (refresh, segment) in [(200, 200), (200, 404), (200, 410), (410, 200)] {
        let mock = Arc::new(MockHttpClient::new());
        mock.push_response(HttpResponse::new(200, &list, first.as_bytes().to_vec()));
        mock.push_response(HttpResponse::new(200, format!("{base}a.ts"), vec![1]));
        mock.push_response(HttpResponse::new(refresh, &list, next.as_bytes().to_vec()));
        mock.push_response(HttpResponse::new(segment, format!("{base}b.ts"), vec![2]));
        let dir = workspace();
        let mut ctx = TransferContext::new(dir.path(), dir.path());
        ctx.user_agent = Some("Savor/1.0");
        let id = PlanId::new();
        let format = MediaFormat::new("live", "m3u8", MediaKind::LiveStream, Protocol::Hls);
        let artifact = PlannedArtifact::new(id, MediaUrl::parse(&list).unwrap(), format, "live.ts");
        let staged = ctx
            .staging_area(JobId::from_uuid(*id.as_uuid()))
            .staged_artifact_path(artifact.id);
        let result = HlsDownloader::new(mock.clone())
            .with_live_poll_interval(std::time::Duration::from_millis(1))
            .with_max_live_polls(3)
            .transfer(ctx, artifact)
            .await;
        assert_eq!(
            mock.recorded_requests().len(),
            if refresh == 200 { 4 } else { 3 }
        );
        if segment != 200 {
            let error = result.unwrap_err().to_savor_error();
            assert_eq!(error.code.as_str(), "HLS_SEGMENT_FETCH_FAILED");
            assert!(error.technical_context == Some(segment.to_string()));
            assert!(!error.user_message.contains(base));
            assert!(!staged.exists());
        } else {
            result.unwrap();
            let bytes = std::fs::read(staged).unwrap();
            assert_eq!(bytes, if refresh == 200 { vec![1, 2] } else { vec![1] });
        }
    }
}

#[test]
#[ignore = "Rumble público, MP4 de 4,7 MB, ffprobe e FFmpeg"]
fn rumble_public_mp4() {
    let dir = workspace();
    let info = cli(&dir, &["inspect", VIDEO, "--json"], 0);
    let info: Value = serde_json::from_str(&info).unwrap();
    assert!(info["title"] == "Rumble" && info["url"] == "[REDIGIDO]");
    let plan = cli(
        &dir,
        &[
            "download",
            VIDEO,
            "--dry-run",
            "--json",
            "-o",
            "out-private",
        ],
        0,
    );
    let plan: Value = serde_json::from_str(&plan).unwrap();
    let format = &plan["plan"]["selected_formats"][0];
    assert!(format["url"].is_null() && format["byte_count"] == 4675693);
    cli(
        &dir,
        &[
            "download",
            VIDEO,
            "--format",
            "best",
            "-o",
            "out-private",
            "--json",
        ],
        0,
    );
    let file = check_recording(&dir, 480, 854, 37.376);
    let hash = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-f", "data", "-i"])
        .arg(file)
        .args([
            "-map", "0", "-c", "copy", "-f", "hash", "-hash", "sha256", "-",
        ])
        .output()
        .unwrap();
    assert!(hash.status.success());
    // SHA-256 do arquivo direto completo, sem remultiplexar.
    assert_eq!(
        String::from_utf8(hash.stdout).unwrap().trim(),
        "SHA256=eaf0a3efc7a3dc4e38baaa59e22b0b2e8271ce29640bba42e06af02ea36b1554"
    );
}

#[test]
#[ignore = "Rumble ao vivo, 18 segundos de HLS, ffprobe e FFmpeg"]
fn rumble_public_live() {
    let dir = workspace();
    let formats = cli(&dir, &["formats", LIVE, "--json"], 0);
    let formats: Value = serde_json::from_str(&formats).unwrap();
    assert!(formats[0]["url"].is_null() && formats[0]["bitrate"] == 9011200);
    cli(
        &dir,
        &[
            "download",
            LIVE,
            "--format",
            "best",
            "--live-duration",
            "18",
            "-o",
            "out-private",
        ],
        0,
    );
    check_recording(&dir, 1920, 1080, 18.0);
}

fn check_recording(
    dir: &tempfile::TempDir,
    width: u32,
    height: u32,
    seconds: f64,
) -> std::path::PathBuf {
    let mut files = std::fs::read_dir(dir.path().join("out-private"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file());
    let file = files.next().unwrap();
    assert!(files.next().is_none());
    let entries = concat!(
        "stream=codec_name,width,height,channels,duration:",
        "packet=stream_index,dts_time,duration_time,flags:format=duration"
    );
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-show_entries",
            entries,
            "-of",
            "json",
        ])
        .arg(&file)
        .output()
        .unwrap();
    assert!(probe.status.success() && probe.stderr.is_empty());
    let data: Value = serde_json::from_slice(&probe.stdout).unwrap();
    let duration = data["format"]["duration"]
        .as_str()
        .unwrap()
        .parse::<f64>()
        .unwrap();
    assert!((duration - seconds).abs() < 0.25);
    let streams = data["streams"].as_array().unwrap();
    assert!(streams
        .iter()
        .any(|s| s["codec_name"] == "h264" && s["width"] == width && s["height"] == height));
    assert!(streams
        .iter()
        .any(|s| s["codec_name"] == "aac" && s["channels"] == 2));
    for (i, stream) in streams.iter().enumerate() {
        let mut expected: Option<f64> = None;
        for packet in data["packets"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["stream_index"] == i)
        {
            assert!(!packet["flags"].as_str().unwrap().contains('C'));
            let dts = packet["dts_time"].as_str().unwrap().parse::<f64>().unwrap();
            if let Some(next) = expected {
                assert!((dts - next).abs() <= 0.001);
            }
            expected = Some(
                dts + packet["duration_time"]
                    .as_str()
                    .unwrap()
                    .parse::<f64>()
                    .unwrap(),
            );
        }
        assert!(
            expected.is_some()
                && (stream["duration"].as_str().unwrap().parse::<f64>().unwrap() - seconds).abs()
                    < 0.25
        );
    }
    let decode = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-protocol_whitelist",
            "file,pipe",
            "-i",
        ])
        .arg(&file)
        .args(["-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-"])
        .output()
        .unwrap();
    assert!(decode.status.success() && decode.stderr.is_empty());
    file
}
