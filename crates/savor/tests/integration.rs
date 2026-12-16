#![allow(clippy::unwrap_used)]
use futures_util::StreamExt;
use savor::{DownloadRequest, Savor};
use savor_config::Config;
use savor_domain::{events::DomainEventPayload, job::JobState};
use savor_storage::JobRepository;
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::Duration,
};
use tokio::time::timeout;

fn origin(status: &str, mime: &str, body: &[u8], claimed_length: Option<usize>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let response = format!("HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", claimed_length.unwrap_or(body.len())).into_bytes();
    let body = body.to_vec();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = [0; 4096];
        let _ = stream.read(&mut request);
        stream.write_all(&response).unwrap();
        stream.write_all(&body).unwrap();
    });
    format!("http://{address}/media.bin")
}

fn config(dir: &tempfile::TempDir) -> Config {
    let mut config = Config::default();
    config.paths.base = dir.path().join("output").to_string_lossy().into();
    config.storage.url = dir.path().join("queue.db").to_string_lossy().into();
    config.network.ssrf_allow_private_ips = true;
    config
}

fn request(url: &str) -> DownloadRequest {
    DownloadRequest::builder()
        .url_str(url)
        .unwrap()
        .build()
        .unwrap()
}

#[tokio::test]
async fn real_transfer_persisted_and_late_events() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(&dir);
    let body: Vec<u8> = (0..200_000).map(|i| (i % 251) as u8).collect();
    let url = origin("200 OK", "application/octet-stream", &body, None);
    let client = Savor::builder()
        .config(config.clone())
        .build()
        .await
        .unwrap();
    let handle = client.submit(request(&url)).await.unwrap();
    let job = timeout(Duration::from_secs(10), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(checkpoint.bytes_downloaded, body.len() as u64);
    let data = checkpoint.data.unwrap();
    assert_eq!(std::fs::read(data["file"].as_str().unwrap()).unwrap(), body);
    assert_eq!(data["blake3"], blake3::hash(&body).to_hex().to_string());
    let events = timeout(Duration::from_secs(2), handle.events().collect::<Vec<_>>())
        .await
        .unwrap();
    assert!(events
        .iter()
        .any(|e| matches!(e.payload, DomainEventPayload::JobCompleted { .. })));
    assert!(
        !client.retry(&job.id).await.unwrap(),
        "completed job cannot be retried"
    );
    client.shutdown().await;
    let reader = Savor::builder()
        .config(config)
        .workers(false)
        .build()
        .await
        .unwrap();
    assert_eq!(
        reader.get_job(&job.id).await.unwrap().unwrap().state,
        JobState::Completed
    );
    reader.shutdown().await;
}

#[tokio::test]
async fn failures_never_publish_output() {
    for (status, mime, body, length) in [
        (
            "404 Not Found",
            "application/octet-stream",
            b"missing".as_slice(),
            None,
        ),
        (
            "200 OK",
            "text/html",
            b"<html>login</html>".as_slice(),
            None,
        ),
        (
            "200 OK",
            "application/octet-stream",
            b"<html>lie</html>".as_slice(),
            None,
        ),
        (
            "200 OK",
            "application/octet-stream",
            b"short".as_slice(),
            Some(100),
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut config = config(&dir);
        // O servidor de teste responde uma vez so. Sem repeticao, o corpo curto (leitura
        // incompleta, que agora e retomada) falha na hora; a repeticao tem testes proprios.
        config.download.retries = 0;
        let output = config.paths.base.clone();
        let url = origin(status, mime, body, length);
        let client = Savor::builder().config(config).build().await.unwrap();
        let handle = client.submit(request(&url)).await.unwrap();
        let job = timeout(Duration::from_secs(10), handle.wait())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(job.state, JobState::Failed);
        assert!(job.error_message.is_some());
        assert!(!std::path::Path::new(&output)
            .join(format!("{}.bin", job.id))
            .exists());
        let events = handle.events().collect::<Vec<_>>().await;
        assert!(!events
            .iter()
            .any(|e| matches!(e.payload, DomainEventPayload::JobCompleted { .. })));
        client.shutdown().await;
    }
}

#[tokio::test]
async fn ssrf_and_unsupported_options_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = config(&dir);
    config.network.ssrf_allow_private_ips = false;
    let client = Savor::builder().config(config).build().await.unwrap();
    // Endereço sem extrator é recusado já no envio. (Até 03/12/2026 o exemplo era um link
    // `.m3u8`, que não tinha extrator na CLI; agora tem.)
    assert!(client
        .submit(request("https://example.com/pagina.html"))
        .await
        .is_err());
    let handle = client
        .submit(request("http://127.0.0.1:9/video.bin"))
        .await
        .unwrap();
    assert_eq!(
        timeout(Duration::from_secs(3), handle.wait())
            .await
            .unwrap()
            .unwrap()
            .state,
        JobState::Failed
    );
    client.shutdown().await;
}

#[tokio::test]
async fn queue_inspection_does_not_run_jobs_and_cancelled_jobs_are_not_leased() {
    let dir = tempfile::tempdir().unwrap();
    let client = Savor::builder()
        .config(config(&dir))
        .workers(false)
        .build()
        .await
        .unwrap();
    let handle = client
        .submit(request("https://example.com/media.bin"))
        .await
        .unwrap();
    let jobs = client.list_jobs(100, 0).await.unwrap();
    assert_eq!(jobs[0].state, JobState::Queued);
    assert!(client.cancel(&jobs[0].id).await.unwrap());
    assert_eq!(handle.wait().await.unwrap().state, JobState::Cancelled);
    let leased = client
        .storage
        .lease_next(savor_domain::ids::WorkerId::new(), Duration::from_secs(1))
        .await
        .unwrap();
    assert!(leased.is_none());
    client.shutdown().await;
}
#[tokio::test]
async fn pause_resume_cancel_and_shutdown_release_ownership() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        assert!(socket.read(&mut request).unwrap() > 0);
        let _ = accepted_tx.send(());
        let _ = release_rx.recv_timeout(Duration::from_secs(10));
    });
    let client = Savor::builder().config(cfg.clone()).build().await.unwrap();
    let handle = client
        .submit(request(&format!("http://{address}/slow.bin")))
        .await
        .unwrap();
    timeout(Duration::from_secs(3), accepted_rx)
        .await
        .unwrap()
        .unwrap();
    assert!(client.pause(handle.id()).await.unwrap());
    // Immediate resume must not let two workers own this job simultaneously.
    assert!(client.resume(handle.id()).await.unwrap());
    assert!(client.cancel(handle.id()).await.unwrap());
    assert_eq!(handle.wait().await.unwrap().state, JobState::Cancelled);
    client.shutdown().await;
    let _ = release_tx.send(());
    server.join().unwrap();
    let reader = Savor::builder()
        .config(cfg)
        .workers(false)
        .build()
        .await
        .unwrap();
    assert!(reader
        .storage
        .lease_next(savor_domain::ids::WorkerId::new(), Duration::from_secs(1))
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn recovery_verifies_published_file_without_downloading_again() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let body = b"recover exactly these bytes";
    let client = Savor::builder().config(cfg.clone()).build().await.unwrap();
    let handle = client
        .submit(request(&origin(
            "200 OK",
            "application/octet-stream",
            body,
            None,
        )))
        .await
        .unwrap();
    let job = timeout(Duration::from_secs(5), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed);
    client.shutdown().await;
    let reader = Savor::builder()
        .config(cfg.clone())
        .workers(false)
        .build()
        .await
        .unwrap();
    // Simulate process death after publication but before the terminal DB transition.
    reader.storage.raw_connection_lock().unwrap().execute(
        "UPDATE jobs SET state = 'committing', lease_owner = 'dead-worker', lease_expires_at = '1' WHERE id = ?1",
        [job.id.to_string()]).unwrap();
    reader.shutdown().await;
    let restarted = Savor::builder().config(cfg).build().await.unwrap();
    let recovered = timeout(Duration::from_secs(5), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        recovered.state,
        JobState::Completed,
        "{:?}",
        recovered.error_message
    );
    restarted.shutdown().await;
}

#[tokio::test]
async fn expired_terminal_jobs_stay_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let client = Savor::builder()
        .config(config(&dir))
        .workers(false)
        .build()
        .await
        .unwrap();
    for state in ["completed", "cancelled", "failed", "paused"] {
        let handle = client
            .submit(request("https://example.com/file.bin"))
            .await
            .unwrap();
        client.storage.raw_connection_lock().unwrap().execute(
            "UPDATE jobs SET state = ?1, lease_owner = 'dead-worker', lease_expires_at = '1' WHERE id = ?2",
            [state, &handle.id().to_string()]).unwrap();
    }
    for aging in [
        savor_domain::job::AgingPolicy::default(),
        savor_domain::job::AgingPolicy::disabled(),
    ] {
        assert!(client
            .storage
            .lease_next_with_aging(
                savor_domain::ids::WorkerId::new(),
                Duration::from_secs(30),
                aging
            )
            .await
            .unwrap()
            .is_none());
    }
    client.shutdown().await;
}
#[tokio::test]
async fn resubmitting_request_does_not_delete_existing_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let client = Savor::builder()
        .config(config(&dir))
        .workers(false)
        .build()
        .await
        .unwrap();
    let request = request("https://example.com/file.bin");
    let first = client.submit(request.clone()).await.unwrap();
    let second = client.submit(request).await.unwrap();
    assert_ne!(first.id(), second.id());
    assert!(client.get_job(first.id()).await.unwrap().is_some());
    assert_eq!(client.list_jobs(10, 0).await.unwrap().len(), 2);
    client.shutdown().await;
}

/// Teste ao vivo contra o YouTube real (S0156).
/// Executável via: `cargo test -- --ignored youtube`
#[tokio::test]
#[ignore]
async fn youtube_live_download_proof() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::default();
    cfg.paths.base = dir.path().join("output").to_string_lossy().into();
    cfg.storage.url = dir.path().join("queue.db").to_string_lossy().into();
    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client
        .submit(request("https://www.youtube.com/watch?v=jNQXAC9IVRw"))
        .await
        .unwrap();
    let job = timeout(Duration::from_secs(60), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    assert!(
        checkpoint.bytes_downloaded > 100_000,
        "Arquivo baixado do YouTube muito pequeno: {} bytes",
        checkpoint.bytes_downloaded
    );
    let data = checkpoint.data.unwrap();
    let file_path = data["file"].as_str().unwrap();
    let bytes = std::fs::read(file_path).unwrap();
    assert_eq!(bytes.len() as u64, checkpoint.bytes_downloaded);
    assert!(
        bytes.len() >= 12 && &bytes[4..8] == b"ftyp",
        "Arquivo baixado não possui cabeçalho MP4 (ftyp)"
    );
    client.shutdown().await;
}

/// Teste ao vivo de qualidade alta (> 360p) com merge vídeo+áudio adaptativo (S0156).
/// Executável via: `cargo test -- --ignored youtube`
#[tokio::test]
#[ignore]
async fn youtube_live_hd_adaptive_merge_proof() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::default();
    cfg.paths.base = dir.path().join("output").to_string_lossy().into();
    cfg.storage.url = dir.path().join("queue.db").to_string_lossy().into();
    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client
        .submit(request("https://www.youtube.com/watch?v=EngW7tLk6R8"))
        .await
        .unwrap();
    let job = timeout(Duration::from_secs(90), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let data = checkpoint.data.unwrap();
    let file_path = data["file"].as_str().unwrap();
    let output = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,width,height",
            "-of",
            "json",
            file_path,
        ])
        .output()
        .expect("ffprobe deve estar disponível");
    assert!(output.status.success(), "ffprobe falhou");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let streams = json["streams"].as_array().unwrap();
    let max_height = streams
        .iter()
        .filter(|s| s["codec_type"] == "video")
        .filter_map(|s| s["height"].as_u64())
        .max()
        .unwrap_or(0);
    let has_audio = streams.iter().any(|s| s["codec_type"] == "audio");
    assert!(
        max_height > 360,
        "Esperado vídeo acima de 360p, obtido {max_height}p"
    );
    assert!(has_audio, "Arquivo final deve conter stream de áudio");
    client.shutdown().await;
}

/// Teste ao vivo de foto pública do Instagram (S0160).
/// Executável via: `cargo test --workspace --locked -- --ignored instagram`
#[tokio::test]
#[ignore = "acessa o Instagram real"]
async fn instagram_live_photo_download() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url =
        savor_domain::urls::CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Image);
    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(60), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    assert!(checkpoint.bytes_downloaded > 1_000);
    let data = checkpoint.data.unwrap();
    let bytes = std::fs::read(data["file"].as_str().unwrap()).unwrap();
    assert_eq!(bytes.len() as u64, checkpoint.bytes_downloaded);
    assert!(
        bytes.len() >= 3 && &bytes[..3] == b"\xff\xd8\xff",
        "Arquivo baixado não possui assinatura JPEG"
    );
    client.shutdown().await;
}

fn probe_media_streams(file_path: &str) -> (u64, bool) {
    let output = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name,width,height",
            "-of",
            "json",
            file_path,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "ffprobe não conseguiu ler a mídia");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let streams = json["streams"].as_array().unwrap();
    let max_height = streams
        .iter()
        .filter(|s| s["codec_type"] == "video")
        .filter_map(|s| s["height"].as_u64())
        .max()
        .unwrap_or(0);
    let has_audio = streams.iter().any(|s| s["codec_type"] == "audio");
    (max_height, has_audio)
}

async fn run_instagram_reel_live_check(reel_url: &str, require_audio: bool) {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url = savor_domain::urls::CanonicalUrl::parse(reel_url).unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Video);
    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(90), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    assert!(checkpoint.bytes_downloaded > 50_000);
    let data = checkpoint.data.unwrap();
    let file_path = data["file"].as_str().unwrap();
    let bytes = std::fs::read(file_path).unwrap();
    assert_eq!(bytes.len() as u64, checkpoint.bytes_downloaded);
    assert!(
        bytes.len() >= 12 && &bytes[4..8] == b"ftyp",
        "Reel baixado não possui cabeçalho MP4 (ftyp)"
    );
    let (max_height, has_audio) = probe_media_streams(file_path);
    assert!(
        max_height >= 720,
        "Esperada altura >= 720 para {reel_url}, obtido {max_height}"
    );
    if require_audio {
        assert!(
            has_audio,
            "Esperada faixa de áudio no reel {reel_url}, obtido sem áudio"
        );
    }
    client.shutdown().await;
}

/// Teste ao vivo de Reel recente do Instagram com merge vídeo HD + áudio (S0160).
/// Executável via: `cargo test --workspace --locked -- --ignored instagram`
#[tokio::test]
#[ignore = "acessa o Instagram real"]
async fn instagram_live_reel_download() {
    run_instagram_reel_live_check("https://www.instagram.com/reel/DgLBIFYxY4O/", true).await;
}

/// Teste ao vivo do Reel clássico CDUMkliABpa em 720p com áudio (S0160).
/// Executável via: `cargo test --workspace --locked -- --ignored instagram`
#[tokio::test]
#[ignore = "acessa o Instagram real"]
async fn instagram_live_reel_cdumkliabpa_download() {
    run_instagram_reel_live_check("https://www.instagram.com/reel/CDUMkliABpa/", true).await;
}

/// Teste ao vivo do Reel Chunk8-jurw em 720p via DASH (o próprio Instagram omite áudio neste shortcode) (S0160).
/// Executável via: `cargo test --workspace --locked -- --ignored instagram`
#[tokio::test]
#[ignore = "acessa o Instagram real"]
async fn instagram_live_reel_chunk8_jurw_hd_download() {
    run_instagram_reel_live_check("https://www.instagram.com/reel/Chunk8-jurw/", false).await;
}

/// Teste ao vivo de carrossel público do Instagram (S0160).
/// Executável via: `cargo test --workspace --locked -- --ignored instagram`
#[tokio::test]
#[ignore = "acessa o Instagram real"]
async fn instagram_live_carousel_download() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url = savor_domain::urls::CanonicalUrl::parse("https://www.instagram.com/p/BQ0eAlwhDrw/")
        .unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Gallery);
    assert!(
        resource.children.len() >= 2,
        "Carrossel deve ter pelo menos 2 itens"
    );

    let client = Savor::builder().config(cfg.clone()).build().await.unwrap();
    let mut handles = Vec::new();
    for child in &resource.children {
        let req = request(child.canonical_url.as_str());
        let plan = savor_core::prepare_plan_for_resource(&req, child, &cfg)
            .await
            .unwrap();
        handles.push(client.submit_with_plan(req, plan).await.unwrap());
    }

    for handle in handles {
        let job = timeout(Duration::from_secs(60), handle.wait())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
        let checkpoint = client
            .storage
            .get_checkpoint(&job.id)
            .await
            .unwrap()
            .unwrap();
        assert!(checkpoint.bytes_downloaded > 1_000);
        let data = checkpoint.data.unwrap();
        let bytes = std::fs::read(data["file"].as_str().unwrap()).unwrap();
        assert_eq!(bytes.len() as u64, checkpoint.bytes_downloaded);
        let is_mp4 = bytes.len() >= 12 && &bytes[4..8] == b"ftyp";
        let is_jpg = bytes.len() >= 3 && &bytes[..3] == b"\xff\xd8\xff";
        assert!(is_mp4 || is_jpg, "Item do carrossel com formato inesperado");
    }
    client.shutdown().await;
}

/// Teste ao vivo com cookie sessionid vencido/falso: avisa, descarta sessionid e baixa a foto sem login (S0161).
/// Executável via: `cargo test --workspace --locked -- --ignored instagram`
#[tokio::test]
#[ignore = "acessa o Instagram real"]
async fn instagram_live_expired_sessionid_fallback_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("instagram_expired_cookies.txt");
    let fake_session = "sessao_falsa_vencida_123";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .instagram.com\tTRUE\t/\tTRUE\t1893456000\tsessionid\t{fake_session}\n"
        ),
    )
    .unwrap();

    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());

    let url =
        savor_domain::urls::CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Image);
    let warning = resource
        .extra_metadata
        .get("cookies_expired_warning")
        .and_then(|v| v.as_str())
        .expect("Aviso de cookies vencidos deve existir em extra_metadata");
    assert_eq!(
        warning,
        "os cookies do Instagram não valem mais (sessão vencida); baixado sem login. Exporte os cookies de novo."
    );
    assert!(!warning.contains(fake_session));

    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(60), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    assert!(checkpoint.bytes_downloaded > 1_000);
    let data = checkpoint.data.unwrap();
    let bytes = std::fs::read(data["file"].as_str().unwrap()).unwrap();
    assert_eq!(bytes.len() as u64, checkpoint.bytes_downloaded);
    assert!(
        bytes.len() >= 3 && &bytes[..3] == b"\xff\xd8\xff",
        "Arquivo baixado não possui assinatura JPEG"
    );
    client.shutdown().await;
}

/// Teste ao vivo de vídeo público oficial do TikTok (S0164).
/// Executável via: `cargo test --workspace --locked -- --ignored tiktok`
#[tokio::test]
#[ignore = "acessa o TikTok real"]
async fn tiktok_live_video_download() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url = savor_domain::urls::CanonicalUrl::parse(
        "https://www.tiktok.com/@tiktok/video/7106594312292453675",
    )
    .unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Video);
    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    assert_ne!(
        plan.selected_formats[0].format_id, "video-watermarked",
        "Não deve selecionar formato com marca d'água"
    );

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(90), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    assert!(checkpoint.bytes_downloaded > 100_000);
    let data = checkpoint.data.unwrap();
    let file_path = data["file"].as_str().unwrap();
    let bytes = std::fs::read(file_path).unwrap();
    assert_eq!(bytes.len() as u64, checkpoint.bytes_downloaded);
    assert!(
        bytes.len() >= 12 && &bytes[4..8] == b"ftyp",
        "Vídeo do TikTok não possui cabeçalho MP4 (ftyp)"
    );
    let (max_height, has_audio) = probe_media_streams(file_path);
    assert!(
        max_height >= 1080,
        "Esperada altura >= 1080 para vídeo oficial do TikTok, obtido {max_height}"
    );
    assert!(
        has_audio,
        "Vídeo baixado do TikTok deve conter faixa de áudio"
    );
    client.shutdown().await;
}

/// Teste ao vivo de modo foto público do TikTok (imagens + música) (S0164).
/// Executável via: `cargo test --workspace --locked -- --ignored tiktok`
#[tokio::test]
#[ignore = "acessa o TikTok real"]
async fn tiktok_live_photo_mode_download() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url = savor_domain::urls::CanonicalUrl::parse(
        "https://www.tiktok.com/@addisonre/photo/7338943586698054958",
    )
    .unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Gallery);
    assert!(
        resource.children.len() >= 2,
        "Modo foto deve ter pelo menos 2 imagens"
    );
    assert!(
        resource
            .formats
            .iter()
            .any(|f| f.media_kind == savor_domain::media::MediaKind::Audio),
        "Modo foto deve incluir a trilha de áudio"
    );

    let client = Savor::builder().config(cfg.clone()).build().await.unwrap();
    let mut image_handles = Vec::new();
    for child in &resource.children {
        let req = request(child.canonical_url.as_str());
        let plan = savor_core::prepare_plan_for_resource(&req, child, &cfg)
            .await
            .unwrap();
        image_handles.push(client.submit_with_plan(req, plan).await.unwrap());
    }

    for handle in image_handles {
        let job = timeout(Duration::from_secs(60), handle.wait())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
        let checkpoint = client
            .storage
            .get_checkpoint(&job.id)
            .await
            .unwrap()
            .unwrap();
        let data = checkpoint.data.unwrap();
        let bytes = std::fs::read(data["file"].as_str().unwrap()).unwrap();
        assert_eq!(bytes.len() as u64, checkpoint.bytes_downloaded);
        let is_jpg = bytes.len() >= 3 && &bytes[..3] == b"\xff\xd8\xff";
        let is_webp = bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP";
        assert!(is_jpg || is_webp, "Slide deve ser JPEG ou WebP válido");
    }

    // Música de fundo do modo foto
    let mut audio_req = DownloadRequest::builder();
    audio_req.url_str(url.as_str()).unwrap();
    audio_req.format_policy(savor_domain::policies::FormatPolicy::AudioOnly);
    let audio_req = audio_req.build().unwrap();
    let audio_plan = savor_core::prepare_plan_for_resource(&audio_req, &resource, &cfg)
        .await
        .unwrap();
    let audio_handle = client
        .submit_with_plan(audio_req, audio_plan)
        .await
        .unwrap();
    let audio_job = timeout(Duration::from_secs(60), audio_handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        audio_job.state,
        JobState::Completed,
        "{:?}",
        audio_job.error_message
    );
    let audio_ck = client
        .storage
        .get_checkpoint(&audio_job.id)
        .await
        .unwrap()
        .unwrap();
    let audio_data = audio_ck.data.unwrap();
    let audio_path = audio_data["file"].as_str().unwrap();
    let (_, has_audio) = probe_media_streams(audio_path);
    assert!(has_audio, "Música do modo foto deve conter faixa de áudio");

    client.shutdown().await;
}

/// Teste ao vivo com arquivo Netscape temporário e sessionid falso no TikTok (S0165).
/// Executável via: `cargo test --workspace --locked -- --ignored tiktok`
#[tokio::test]
#[ignore = "acessa o TikTok real"]
async fn tiktok_live_fake_sessionid_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("tiktok_fake_cookies.txt");
    let fake_session = "sessao_falsa_s0165_nao_vazar_999";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .tiktok.com\tTRUE\t/\tTRUE\t1893456000\tsessionid\t{fake_session}\n"
        ),
    )
    .unwrap();

    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());

    let url = savor_domain::urls::CanonicalUrl::parse(
        "https://www.tiktok.com/@tiktok/video/7106594312292453675",
    )
    .unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Video);

    // Em vídeo público o TikTok ignora sessionid falso (HTTP 200); se houver aviso só pode vir de rejeição real, nunca vazando o cookie.
    if let Some(warning) = resource
        .extra_metadata
        .get("cookies_expired_warning")
        .and_then(|v| v.as_str())
    {
        assert!(!warning.contains(fake_session));
    }

    // Garante que o cookie do usuário NUNCA entrou em MediaFormat.http_headers.
    for fmt in &resource.formats {
        if let Some(hdrs) = &fmt.http_headers {
            for val in hdrs.values() {
                assert!(
                    !val.contains(fake_session),
                    "Cookie do usuário vazou em MediaFormat.http_headers!"
                );
            }
        }
    }

    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    assert!(
        !plan_json.contains(fake_session),
        "Cookie do usuário não pode ser salvo no DownloadPlan!"
    );

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(90), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    assert!(checkpoint.bytes_downloaded > 100_000);
    let data = checkpoint.data.unwrap();
    let file_path = data["file"].as_str().unwrap();
    let bytes = std::fs::read(file_path).unwrap();
    assert_eq!(bytes.len() as u64, checkpoint.bytes_downloaded);
    assert!(
        bytes.len() >= 12 && &bytes[4..8] == b"ftyp",
        "Vídeo do TikTok não possui cabeçalho MP4 (ftyp)"
    );
    let (max_height, has_audio) = probe_media_streams(file_path);
    assert!(max_height >= 1080);
    assert!(has_audio);
    client.shutdown().await;
}

/// Teste ao vivo de download de vídeo público do X/Twitter (S0168).
/// Executável via: `cargo test --workspace --locked -- --ignored x_twitter`
#[tokio::test]
#[ignore = "acessa o X/Twitter real"]
async fn x_twitter_live_video_download() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url = savor_domain::urls::CanonicalUrl::parse(
        "https://x.com/historyinmemes/status/1790637656616943991",
    )
    .unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Video);
    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    assert_eq!(plan.selected_formats.len(), 1);

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(90), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    assert!(checkpoint.bytes_downloaded > 1_000_000);
    let data = checkpoint.data.unwrap();
    let file_path = data["file"].as_str().unwrap();
    let bytes = std::fs::read(file_path).unwrap();
    assert_eq!(bytes.len() as u64, checkpoint.bytes_downloaded);
    assert!(
        bytes.len() >= 12 && &bytes[4..8] == b"ftyp",
        "Vídeo do X não possui cabeçalho MP4 (ftyp)"
    );
    let (max_height, has_audio) = probe_media_streams(file_path);
    assert_eq!(
        max_height, 720,
        "Esperada altura 720 para variante progressiva 728x720, obtido {max_height}"
    );
    assert!(has_audio, "Vídeo do X deve conter faixa de áudio");
    client.shutdown().await;
}

/// Teste ao vivo de download de foto original do X/Twitter (S0168).
/// Executável via: `cargo test --workspace --locked -- --ignored x_twitter`
#[tokio::test]
#[ignore = "acessa o X/Twitter real"]
async fn x_twitter_live_photo_download() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url = savor_domain::urls::CanonicalUrl::parse(
        "https://x.com/NASAWebb/status/1546621080298835970",
    )
    .unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Image);
    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    assert!(plan.selected_formats[0]
        .url
        .as_ref()
        .unwrap()
        .as_str()
        .contains("name=orig"));

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(60), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let data = checkpoint.data.unwrap();
    let file_path = data["file"].as_str().unwrap();
    let bytes = std::fs::read(file_path).unwrap();
    assert_eq!(bytes.len() as u64, checkpoint.bytes_downloaded);
    assert!(
        bytes.len() >= 3 && &bytes[..3] == b"\xff\xd8\xff",
        "Imagem do X deve ser JPEG válido"
    );
    let (height, _) = probe_media_streams(file_path);
    assert_eq!(height, 1415, "Esperada imagem original 1386x1415");
    client.shutdown().await;
}

/// Teste ao vivo de download de galeria multi-mídia do X/Twitter (S0168).
/// Executável via: `cargo test --workspace --locked -- --ignored x_twitter`
#[tokio::test]
#[ignore = "acessa o X/Twitter real"]
async fn x_twitter_live_gallery_download() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url =
        savor_domain::urls::CanonicalUrl::parse("https://x.com/SpaceX/status/1845977050592723312")
            .unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Gallery);
    assert_eq!(resource.children.len(), 2);

    let client = Savor::builder().config(cfg.clone()).build().await.unwrap();
    let mut handles = Vec::new();
    for child in &resource.children {
        let req = request(child.canonical_url.as_str());
        let plan = savor_core::prepare_plan_for_resource(&req, child, &cfg)
            .await
            .unwrap();
        handles.push(client.submit_with_plan(req, plan).await.unwrap());
    }

    for (idx, handle) in handles.into_iter().enumerate() {
        let job = timeout(Duration::from_secs(60), handle.wait())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
        let checkpoint = client
            .storage
            .get_checkpoint(&job.id)
            .await
            .unwrap()
            .unwrap();
        let data = checkpoint.data.unwrap();
        let file_path = data["file"].as_str().unwrap();
        let bytes = std::fs::read(file_path).unwrap();
        assert_eq!(bytes.len() as u64, checkpoint.bytes_downloaded);
        assert!(
            bytes.len() >= 3 && &bytes[..3] == b"\xff\xd8\xff",
            "Item {} da galeria deve ser JPEG válido",
            idx + 1
        );
        let (height, _) = probe_media_streams(file_path);
        let expected_h = if idx == 0 { 4096 } else { 2304 };
        assert_eq!(
            height,
            expected_h,
            "Resolução original esperada no item {}",
            idx + 1
        );
    }

    client.shutdown().await;
}

/// Teste ao vivo de download de GIF animado institucional do X/Twitter (S0169).
/// Executável via: `cargo test --workspace --locked -- --ignored x_twitter`
#[tokio::test]
#[ignore = "acessa o X/Twitter real"]
async fn x_twitter_live_gif_download() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url =
        savor_domain::urls::CanonicalUrl::parse("https://x.com/NASA/status/1383483430235557889")
            .unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Video);
    assert_eq!(resource.formats.len(), 1);
    assert_eq!(resource.formats[0].format_id, "gif-mp4");
    assert!(
        resource.formats[0].acodec.is_none(),
        "GIF animado do X não possui faixa de áudio"
    );

    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(60), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);

    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let data = checkpoint.data.unwrap();
    let file_path = data["file"].as_str().unwrap();
    let bytes = std::fs::read(file_path).unwrap();
    assert_eq!(bytes.len() as u64, checkpoint.bytes_downloaded);
    assert_eq!(bytes.len(), 195_719);
    assert_eq!(
        sha256_hex(&bytes),
        "4fbabf723b0e0cacb75ba5bb2ed3c19e05d4e908626e431e8d2dd80780a4e6a7"
    );
    assert!(
        bytes.len() >= 12 && &bytes[4..8] == b"ftyp",
        "GIF do X deve ser MP4 válido (ftyp)"
    );
    let (height, has_audio) = probe_media_streams(file_path);
    assert_eq!(
        height, 332,
        "Altura esperada 332 (600x332), obtido {height}"
    );
    assert!(
        !has_audio,
        "GIF animado do X não pode conter faixa de áudio"
    );
    client.shutdown().await;
}

fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0_u32; 64];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

/// Teste ao vivo com arquivo Netscape temporário contendo cookies inventados do X e de outro site (S0169).
/// Executável via: `cargo test --workspace --locked -- --ignored x_twitter`
#[tokio::test]
#[ignore = "acessa o X/Twitter real"]
async fn x_twitter_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("x_twitter_fake_cookies.txt");
    let fake_auth = "fake_x_auth_token_s0169_nao_vazar";
    let fake_ct0 = "fake_x_ct0_s0169_nao_vazar";
    let fake_other = "fake_other_site_cookie_s0169";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .x.com\tTRUE\t/\tTRUE\t1893456000\tauth_token\t{fake_auth}\n\
             .x.com\tTRUE\t/\tTRUE\t1893456000\tct0\t{fake_ct0}\n\
             .twitter.com\tTRUE\t/\tTRUE\t1893456000\tauth_token\t{fake_auth}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();

    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");

    let url = savor_domain::urls::CanonicalUrl::parse(
        "https://x.com/historyinmemes/status/1790637656616943991",
    )
    .unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Video);

    for fmt in &resource.formats {
        assert!(
            fmt.http_headers.is_none(),
            "Cookies do usuário nunca podem ir para MediaFormat.http_headers"
        );
    }

    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();
    for secret in [fake_auth, fake_ct0, fake_other] {
        assert!(!plan_json.contains(secret), "Vazou no DownloadPlan");
        assert!(
            !redacted_json.contains(secret),
            "Vazou no DownloadPlan::redacted"
        );
    }

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(90), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);

    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let data = checkpoint.data.unwrap();
    let file_path = data["file"].as_str().unwrap();
    let bytes = std::fs::read(file_path).unwrap();
    assert_eq!(bytes.len(), 1_404_023);
    assert_eq!(
        sha256_hex(&bytes),
        "a2caa263ef7a80576019b7d3f0914baddfe5aae27f66875c36b6cf4d4159803f"
    );
    let (max_height, has_audio) = probe_media_streams(file_path);
    assert_eq!(max_height, 720);
    assert!(has_audio);

    client.shutdown().await;

    // Verifica que nenhum dos cookies inventados foi gravado no SQLite (e -wal se existir).
    for suffix in ["", "-wal", "-shm"] {
        let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
        if candidate.exists() {
            let raw = std::fs::read(&candidate).unwrap();
            let text = String::from_utf8_lossy(&raw);
            for secret in [fake_auth, fake_ct0, fake_other] {
                assert!(
                    !text.contains(secret),
                    "Cookie inventado encontrado em {}",
                    candidate.display()
                );
            }
        }
    }
}

fn probe_facebook_streams(file_path: &str) -> (u64, u64, String, Option<String>) {
    let output = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name,width,height",
            "-of",
            "json",
            file_path,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "ffprobe não conseguiu ler a mídia");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let streams = json["streams"].as_array().unwrap();
    let video_stream = streams.iter().find(|s| s["codec_type"] == "video").unwrap();
    let width = video_stream["width"].as_u64().unwrap_or(0);
    let height = video_stream["height"].as_u64().unwrap_or(0);
    let vcodec = video_stream["codec_name"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let acodec = streams
        .iter()
        .find(|s| s["codec_type"] == "audio")
        .and_then(|s| s["codec_name"].as_str())
        .map(str::to_string);
    (width, height, vcodec, acodec)
}

async fn run_facebook_live_video_download(
    url_str: &str,
    dash: bool,
) -> (u64, u64, Option<String>, usize) {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Video);
    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();

    let expected_codec = if dash {
        let codec = plan
            .selected_formats
            .iter()
            .find(|fmt| fmt.format_id.starts_with("dash-") && fmt.vcodec.is_some())
            .and_then(|fmt| fmt.vcodec.as_deref());
        // O mesmo Reel já veio em VP9 e em AV1. O arquivo precisa corresponder ao plano.
        match codec.and_then(|c| c.split('.').next()) {
            Some("av01" | "av1") => Some("av1"),
            Some("vp09" | "vp9") => Some("vp9"),
            _ => None,
        }
    } else {
        Some("h264")
    };

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(120), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let data = checkpoint.data.unwrap();
    let file_path = data["file"].as_str().unwrap().to_string();
    let bytes = std::fs::read(&file_path).unwrap();
    assert!(
        bytes.len() >= 12 && &bytes[4..8] == b"ftyp",
        "Vídeo do Facebook não possui cabeçalho MP4 (ftyp)"
    );
    let (w, h, vcodec, acodec) = probe_facebook_streams(&file_path);
    client.shutdown().await;
    assert_eq!(
        Some(vcodec.as_str()),
        expected_codec,
        "O codec difere do plano selecionado"
    );
    (w, h, acodec, bytes.len())
}

/// Teste ao vivo de vídeo DASH 1080p + áudio AAC do Facebook (S0172).
/// Executável via: `cargo test --workspace --locked -- --ignored facebook`
#[tokio::test]
#[ignore = "acessa o Facebook real"]
async fn facebook_live_dash_1080p_video_download() {
    let (w, h, acodec, size) = run_facebook_live_video_download(
        "https://www.facebook.com/cnn/videos/10155529876156509/",
        true,
    )
    .await;
    assert_eq!((w, h), (1080, 1080), "Esperado 1080x1080, obtido {w}x{h}");
    assert_eq!(acodec.as_deref(), Some("aac"), "Esperado áudio aac");
    assert!(size > 5_000_000, "Arquivo muito pequeno: {size} bytes");
}

/// Teste ao vivo de Reel DASH do Facebook (S0172).
/// Executável via: `cargo test --workspace --locked -- --ignored facebook`
#[tokio::test]
#[ignore = "acessa o Facebook real"]
async fn facebook_live_reel_dash_download() {
    let (w, h, acodec, size) =
        run_facebook_live_video_download("https://www.facebook.com/reel/1195289147628387", true)
            .await;
    assert_eq!((w, h), (480, 848), "Esperado 480x848, obtido {w}x{h}");
    assert_eq!(acodec.as_deref(), Some("aac"), "Esperado áudio aac");
    assert!(size > 100_000, "Arquivo muito pequeno: {size} bytes");
}

/// Teste ao vivo de vídeo progressivo SD do Facebook (S0172).
/// Executável via: `cargo test --workspace --locked -- --ignored facebook`
#[tokio::test]
#[ignore = "acessa o Facebook real"]
async fn facebook_live_progressive_video_download() {
    let (w, h, acodec, size) = run_facebook_live_video_download(
        "https://www.facebook.com/video.php?v=274175099429670",
        false,
    )
    .await;
    assert!(w > 0 && h > 0, "Resolução inválida: {w}x{h}");
    assert!(
        acodec.is_some(),
        "Vídeo progressivo deve ter faixa de áudio"
    );
    assert!(size > 500_000, "Arquivo muito pequeno: {size} bytes");
}

/// Teste ao vivo com arquivo Netscape temporário contendo cookies inventados do Facebook e de outro site (S0173).
/// Executável via: `cargo test --workspace --locked -- --ignored facebook`
#[tokio::test]
#[ignore = "acessa o Facebook real"]
async fn facebook_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("facebook_fake_cookies.txt");
    let fake_c_user = "999000111222333";
    let fake_xs = "fake_fb_xs_s0173_nao_vazar";
    let fake_datr = "fake_fb_datr_s0173_nao_vazar";
    let fake_other = "fake_other_site_cookie_s0173";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .facebook.com\tTRUE\t/\tTRUE\t1893456000\tc_user\t{fake_c_user}\n\
             .facebook.com\tTRUE\t/\tTRUE\t1893456000\txs\t{fake_xs}\n\
             .facebook.com\tTRUE\t/\tTRUE\t1893456000\tdatr\t{fake_datr}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();

    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");

    let url = savor_domain::urls::CanonicalUrl::parse(
        "https://www.facebook.com/cnn/videos/10155529876156509/",
    )
    .unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Video);

    let expired_warning = resource
        .extra_metadata
        .get("cookies_expired_warning")
        .and_then(|v| v.as_str());
    eprintln!("[facebook_live_fake_cookies_download] cookies_expired_warning={expired_warning:?}");

    for fmt in &resource.formats {
        assert!(
            fmt.http_headers.is_none(),
            "Cookies do usuário nunca podem ir para MediaFormat.http_headers"
        );
    }

    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();
    for secret in [fake_c_user, fake_xs, fake_datr, fake_other] {
        assert!(!plan_json.contains(secret), "Vazou no DownloadPlan");
        assert!(
            !redacted_json.contains(secret),
            "Vazou no DownloadPlan::redacted"
        );
    }

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(120), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);

    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let data = checkpoint.data.unwrap();
    let file_path = data["file"].as_str().unwrap();
    let bytes = std::fs::read(file_path).unwrap();
    assert!(
        bytes.len() >= 12 && &bytes[4..8] == b"ftyp",
        "Vídeo do Facebook não possui cabeçalho MP4 (ftyp)"
    );
    let (w, h, vcodec, acodec) = probe_facebook_streams(file_path);
    assert_eq!((w, h), (1080, 1080), "Esperado 1080x1080, obtido {w}x{h}");
    assert_eq!(vcodec, "vp9", "Esperado codec vp9, obtido {vcodec}");
    assert_eq!(acodec.as_deref(), Some("aac"), "Esperado áudio aac");
    assert_eq!(bytes.len(), 7_725_292);
    assert_eq!(
        sha256_hex(&bytes),
        "3a357ed0bf2b8a776ac3616a678e7978acec365866768b85d23e227e888f2421"
    );

    client.shutdown().await;

    // Verifica que nenhum dos cookies inventados foi gravado no SQLite (e -wal/-shm se existirem).
    for suffix in ["", "-wal", "-shm"] {
        let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
        if candidate.exists() {
            let raw = std::fs::read(&candidate).unwrap();
            let text = String::from_utf8_lossy(&raw);
            for secret in [fake_c_user, fake_xs, fake_datr, fake_other] {
                assert!(
                    !text.contains(secret),
                    "Cookie inventado encontrado em {}",
                    candidate.display()
                );
            }
        }
    }
}

// ============================================================================
// Reddit (S0176) — testes ao vivo
// ============================================================================
//
// O Reddit recusa acesso anônimo desta rede (medido em 29/11/2026). Os testes leem o caminho de
// um cookies.txt (Netscape) de uma conta do Reddit na variável SAVOR_REDDIT_COOKIES. O arquivo
// fica FORA do repositório e nunca é copiado para fixture, log ou prova.
// Executável via: SAVOR_REDDIT_COOKIES=<caminho> cargo test --workspace --locked -- --ignored reddit

fn reddit_live_config(dir: &tempfile::TempDir) -> Config {
    let cookies = std::env::var("SAVOR_REDDIT_COOKIES").ok();
    assert!(
        cookies.is_some(),
        "defina SAVOR_REDDIT_COOKIES com o caminho de um cookies.txt do Reddit (fora do repositório)"
    );
    let cookies = cookies.unwrap();
    assert!(
        std::path::Path::new(&cookies).is_file(),
        "SAVOR_REDDIT_COOKIES não aponta para um arquivo"
    );
    let mut cfg = config(dir);
    cfg.network.cookies_file = Some(cookies);
    cfg
}

async fn reddit_live_resolve(
    url_str: &str,
    dir: &tempfile::TempDir,
) -> savor_domain::resource::ResolvedResource {
    let cfg = reddit_live_config(dir);
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, &cfg).await.unwrap()
}

async fn run_reddit_live_download(
    url_str: &str,
    expected_kind: savor_domain::media::MediaKind,
) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let cfg = reddit_live_config(&dir);
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, expected_kind);
    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(180), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let file_path = checkpoint.data.unwrap()["file"]
        .as_str()
        .unwrap()
        .to_string();
    let bytes = std::fs::read(&file_path).unwrap();
    client.shutdown().await;
    bytes
}

async fn run_reddit_live_video(url_str: &str) -> (u64, u64, String, Option<String>, usize) {
    let bytes = run_reddit_live_download(url_str, savor_domain::media::MediaKind::Video).await;
    assert!(
        bytes.len() >= 12 && &bytes[4..8] == b"ftyp",
        "Vídeo do Reddit não possui cabeçalho MP4 (ftyp)"
    );
    let dir = tempfile::tempdir().unwrap();
    let probe_copy = dir.path().join("reddit_probe.mp4");
    std::fs::write(&probe_copy, &bytes).unwrap();
    let (w, h, vcodec, acodec) = probe_facebook_streams(&probe_copy.to_string_lossy());
    (w, h, vcodec, acodec, bytes.len())
}

/// Vídeo do v.redd.it com áudio: o maior é o arquivo fallback (720x1042), fora do manifesto.
#[tokio::test]
#[ignore = "acessa o Reddit real (precisa de SAVOR_REDDIT_COOKIES)"]
async fn reddit_live_video_with_audio_download() {
    let (w, h, vcodec, acodec, size) =
        run_reddit_live_video("https://www.reddit.com/r/Unexpected/comments/1cl9h0u/").await;
    assert_eq!((w, h), (720, 1042), "Esperado 720x1042, obtido {w}x{h}");
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"), "Esperado áudio aac");
    assert!(size > 5_000_000, "Arquivo muito pequeno: {size} bytes");
}

/// Vídeo sem som (is_gif) em 608x1080.
#[tokio::test]
#[ignore = "acessa o Reddit real (precisa de SAVOR_REDDIT_COOKIES)"]
async fn reddit_live_gif_video_1080_download() {
    let (w, h, vcodec, acodec, size) =
        run_reddit_live_video("https://www.reddit.com/r/aww/comments/90bu6w/").await;
    assert_eq!((w, h), (608, 1080), "Esperado 608x1080, obtido {w}x{h}");
    assert_eq!(vcodec, "h264");
    assert!(acodec.is_none(), "is_gif não tem áudio");
    assert!(size > 5_000_000, "Arquivo muito pequeno: {size} bytes");
}

/// Crosspost: a mídia vem do post original.
#[tokio::test]
#[ignore = "acessa o Reddit real (precisa de SAVOR_REDDIT_COOKIES)"]
async fn reddit_live_crosspost_download() {
    let (w, h, _vcodec, acodec, size) =
        run_reddit_live_video("https://www.reddit.com/comments/zjjw82").await;
    assert_eq!((w, h), (360, 360), "Esperado 360x360, obtido {w}x{h}");
    assert_eq!(acodec.as_deref(), Some("aac"));
    assert!(size > 500_000, "Arquivo muito pequeno: {size} bytes");
}

/// Imagem única do i.redd.it no arquivo original.
#[tokio::test]
#[ignore = "acessa o Reddit real (precisa de SAVOR_REDDIT_COOKIES)"]
async fn reddit_live_image_original_download() {
    let bytes = run_reddit_live_download(
        "https://www.reddit.com/r/EarthPorn/comments/17y0k2y/",
        savor_domain::media::MediaKind::Image,
    )
    .await;
    assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "não é JPEG");
    assert!(
        bytes.len() > 4_000_000,
        "original esperado (~5 MB), veio {}",
        bytes.len()
    );
}

/// Galeria: 7 imagens na ordem do autor, com o original no i.redd.it.
#[tokio::test]
#[ignore = "acessa o Reddit real (precisa de SAVOR_REDDIT_COOKIES)"]
async fn reddit_live_gallery_resolve() {
    let dir = tempfile::tempdir().unwrap();
    let res = reddit_live_resolve("https://www.reddit.com/gallery/1wmc84j", &dir).await;
    assert_eq!(res.kind, savor_domain::media::MediaKind::Gallery);
    assert_eq!(res.children.len(), 7);
    assert_eq!(
        res.children[0].identity.content_id.as_str(),
        "we7cvor9gvqh1"
    );
    for child in &res.children {
        let best = child
            .formats
            .iter()
            .max_by_key(|f| f.quality_score)
            .unwrap();
        assert!(best
            .url
            .as_ref()
            .unwrap()
            .as_str()
            .starts_with("https://i.redd.it/"));
    }
}

/// Post de texto com dois vídeos e uma imagem embutidos.
#[tokio::test]
#[ignore = "acessa o Reddit real (precisa de SAVOR_REDDIT_COOKIES)"]
async fn reddit_live_selfpost_embedded_resolve() {
    let dir = tempfile::tempdir().unwrap();
    let res =
        reddit_live_resolve("https://www.reddit.com/r/KamenRider/comments/wzqkxp/", &dir).await;
    assert_eq!(res.kind, savor_domain::media::MediaKind::Gallery);
    let videos = res
        .children
        .iter()
        .filter(|c| c.kind == savor_domain::media::MediaKind::Video)
        .count();
    assert_eq!(videos, 2);
    assert_eq!(res.children.len(), 3);
}

/// Valores dos cookies do arquivo SAVOR_REDDIT_COOKIES (só os longos, para a busca não dar falso
/// positivo). Nunca são impressos.
fn reddit_cookie_values_for_leak_check() -> Vec<String> {
    let path = std::env::var("SAVOR_REDDIT_COOKIES").unwrap();
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split('\t').nth(6).map(|v| v.trim().to_string()))
        .filter(|v| v.len() >= 12)
        .collect()
}

/// S0177: com os cookies reais da conta, nenhum valor de cookie vai para o recurso, o plano,
/// o plano redigido ou o SQLite (e -wal/-shm); o download termina.
#[tokio::test]
#[ignore = "acessa o Reddit real (precisa de SAVOR_REDDIT_COOKIES)"]
async fn reddit_live_real_cookies_never_persisted() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = reddit_live_config(&dir);
    let secrets = reddit_cookie_values_for_leak_check();
    assert!(!secrets.is_empty(), "arquivo de cookies sem valores longos");
    let db_path = dir.path().join("queue.db");
    let url =
        savor_domain::urls::CanonicalUrl::parse("https://www.reddit.com/comments/zjjw82").unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert!(
        resource
            .extra_metadata
            .get("cookies_expired_warning")
            .is_none(),
        "cookies válidos não podem gerar aviso de vencido"
    );
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    let resource_json = serde_json::to_string(&resource).unwrap();

    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(120), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    client.shutdown().await;

    let mut leaks = 0usize;
    for secret in &secrets {
        leaks += usize::from(resource_json.contains(secret.as_str()));
        leaks += usize::from(plan_json.contains(secret.as_str()));
        leaks += usize::from(redacted_json.contains(secret.as_str()));
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                leaks += usize::from(String::from_utf8_lossy(&raw).contains(secret.as_str()));
            }
        }
    }
    assert_eq!(
        leaks, 0,
        "valor de cookie encontrado em recurso/plano/SQLite"
    );
}

/// S0177: cookie de sessão INVENTADO. O Reddit recusa a sessão; o Savor faz UMA rodada sem
/// cookies. Desta rede o anônimo também é recusado (código 4, sem vazar o valor); numa rede
/// que aceite anônimo, o post abre com o aviso `cookies_expired_warning`.
#[tokio::test]
#[ignore = "acessa o Reddit real"]
async fn reddit_live_fake_cookies_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("reddit_fake_cookies.txt");
    let fake_session = "inventado_reddit_session_s0177_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .reddit.com\tTRUE\t/\tTRUE\t1893456000\treddit_session\t{fake_session}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let url =
        savor_domain::urls::CanonicalUrl::parse("https://www.reddit.com/comments/zjjw82").unwrap();
    match savor_core::resolve_resource(&url, &cfg).await {
        Ok(resource) => {
            assert!(
                resource
                    .extra_metadata
                    .get("cookies_expired_warning")
                    .is_some(),
                "abriu sem login: precisa do aviso de cookie vencido"
            );
            assert!(!serde_json::to_string(&resource)
                .unwrap()
                .contains(fake_session));
        }
        Err(err) => {
            assert_eq!(
                err.category,
                savor_domain::errors::ErrorCategory::Auth,
                "{err}"
            );
            assert!(!err.to_string().contains(fake_session));
            assert!(err.to_string().contains("cookies"), "{err}");
        }
    }
}

// ============================================================================
// Vídeo HLS + áudio HLS separados (código comum, usado pelo Vimeo) — sem rede
// ============================================================================

/// Servidor local que entrega os arquivos de uma pasta (uma thread por conexão).
fn serve_dir(root: std::path::PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let root = root.clone();
            std::thread::spawn(move || {
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf).to_string();
                let path = head
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .split('?')
                    .next()
                    .unwrap_or("/")
                    .trim_start_matches('/')
                    .to_string();
                let file = root.join(&path);
                let (status, mime, body) = if !path.contains("..") && file.is_file() {
                    let mime = if path.ends_with(".m3u8") {
                        "application/vnd.apple.mpegurl"
                    } else {
                        "video/mp4"
                    };
                    ("200 OK", mime, std::fs::read(&file).unwrap())
                } else {
                    ("404 Not Found", "text/plain", b"nao existe".to_vec())
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
            });
        }
    });
    format!("http://{address}")
}

/// Roda o ffmpeg numa pasta nova (sem arquivo para sobrescrever).
fn ffmpeg_in(dir: &std::path::Path, args: &[&str]) {
    let status = std::process::Command::new("ffmpeg")
        .current_dir(dir)
        .args(["-hide_banner", "-loglevel", "error"])
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "ffmpeg falhou: {args:?}");
}

fn hls_format(
    id: &str,
    ext: &str,
    kind: savor_domain::media::MediaKind,
    url: &str,
) -> savor_domain::formats::MediaFormat {
    let mut fmt =
        savor_domain::formats::MediaFormat::new(id, ext, kind, savor_domain::media::Protocol::Hls);
    fmt.url = Some(savor_domain::urls::MediaUrl::parse(url).unwrap());
    fmt
}

/// Um recurso com vídeo e áudio em listas HLS de mídia separadas (fMP4, como o Vimeo) é baixado
/// em dois arquivos e juntado pelo ffmpeg num MP4 com vídeo e áudio.
#[tokio::test]
async fn separate_hls_video_and_audio_are_downloaded_and_merged() {
    use savor_domain::media::MediaKind;
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_err()
    {
        eprintln!("ffmpeg ausente: teste do par HLS não executado");
        return;
    }
    let media = tempfile::tempdir().unwrap();
    ffmpeg_in(
        media.path(),
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=320x240:rate=25:duration=4",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "25",
            "-an",
            "-f",
            "hls",
            "-hls_time",
            "1",
            "-hls_playlist_type",
            "vod",
            "-hls_segment_type",
            "fmp4",
            "-hls_fmp4_init_filename",
            "v_init.mp4",
            "-hls_segment_filename",
            "v_%d.m4s",
            "video.m3u8",
        ],
    );
    ffmpeg_in(
        media.path(),
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=4",
            "-c:a",
            "aac",
            "-vn",
            "-f",
            "hls",
            "-hls_time",
            "1",
            "-hls_playlist_type",
            "vod",
            "-hls_segment_type",
            "fmp4",
            "-hls_fmp4_init_filename",
            "a_init.mp4",
            "-hls_segment_filename",
            "a_%d.m4s",
            "audio.m3u8",
        ],
    );
    let base = serve_dir(media.path().to_path_buf());

    let mut video = hls_format(
        "hls-240",
        "mp4",
        MediaKind::Video,
        &format!("{base}/video.m3u8"),
    );
    video.vcodec = Some("avc1.64000d".to_string());
    video.acodec = None;
    video.resolution = Some(savor_domain::value_objects::Resolution::new(320, 240));
    let mut audio = hls_format(
        "hls-audio",
        "m4a",
        MediaKind::Audio,
        &format!("{base}/audio.m3u8"),
    );
    audio.vcodec = None;
    audio.acodec = Some("mp4a.40.2".to_string());
    let mut resource = savor_domain::resource::ResolvedResource::new(
        savor_domain::resource::ResourceIdentity::new(
            savor_domain::identifiers::PlatformId::parse("vimeo").unwrap(),
            savor_domain::identifiers::ExtractorId::parse("vimeo").unwrap(),
            savor_domain::identifiers::ContentId::parse("par-hls").unwrap(),
        ),
        savor_domain::urls::CanonicalUrl::parse(&format!("{base}/pagina")).unwrap(),
        MediaKind::Video,
        "par HLS",
    );
    resource.formats = vec![video, audio];

    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let req = request(&format!("{base}/pagina"));
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    assert_eq!(plan.selected_formats.len(), 2);
    assert_eq!(
        plan.post_processing_steps,
        vec![savor_domain::policies::PostProcessingStep::MergeVideoAudio]
    );
    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(60), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let file = checkpoint.data.unwrap()["file"]
        .as_str()
        .unwrap()
        .to_string();
    client.shutdown().await;
    assert!(file.ends_with(".mp4"), "{file}");
    let (w, h, vcodec, acodec) = probe_facebook_streams(&file);
    assert_eq!((w, h), (320, 240));
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"), "o áudio tem de estar junto");
}

// ============================================================================
// Vimeo (S0188) — testes ao vivo
// ============================================================================
//
// Acessam o Vimeo real sem cookie e sem conta (User-Agent Savor/1.0).
// Executável via: cargo test --workspace --locked -- --ignored vimeo

async fn vimeo_live_resolve(
    url_str: &str,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, &cfg).await
}

/// Baixa pela fila do Savor e devolve (largura, altura, vcodec, acodec, bytes).
async fn run_vimeo_live_download(url_str: &str) -> (u64, u64, String, Option<String>, u64) {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Video);
    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(300), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let file = checkpoint.data.unwrap()["file"]
        .as_str()
        .unwrap()
        .to_string();
    client.shutdown().await;
    let bytes = std::fs::metadata(&file).unwrap().len();
    let (w, h, vcodec, acodec) = probe_facebook_streams(&file);
    (w, h, vcodec, acodec, bytes)
}

/// Vídeo público (Staff Picks): maior qualidade 1920x1080 H.264 + áudio AAC de outra lista HLS,
/// juntados pelo ffmpeg.
#[tokio::test]
#[ignore = "acessa o Vimeo real"]
async fn vimeo_live_public_1080_with_audio_download() {
    let (w, h, vcodec, acodec, size) =
        run_vimeo_live_download("https://vimeo.com/1236237071").await;
    assert_eq!((w, h), (1920, 1080), "Esperado 1920x1080, obtido {w}x{h}");
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"), "o áudio tem de estar junto");
    assert!(size > 20_000_000, "Arquivo muito pequeno: {size} bytes");
}

/// Player embutido: o mesmo vídeo pelo endereço player.vimeo.com.
#[tokio::test]
#[ignore = "acessa o Vimeo real"]
async fn vimeo_live_player_embed_resolve() {
    let res = vimeo_live_resolve("https://player.vimeo.com/video/1236237071")
        .await
        .unwrap();
    assert_eq!(res.title, "Dancing on Osees");
    assert_eq!(res.canonical_url.as_str(), "https://vimeo.com/1236237071");
    let best = &res.formats[0];
    assert_eq!(best.resolution.unwrap().height, 1080);
    assert!(res
        .formats
        .iter()
        .any(|f| f.media_kind == savor_domain::media::MediaKind::Audio));
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
}

/// Não listado com código: 1920x1080 H.264; este vídeo não tem trilha de áudio.
#[tokio::test]
#[ignore = "acessa o Vimeo real"]
async fn vimeo_live_unlisted_download() {
    let (w, h, vcodec, acodec, size) =
        run_vimeo_live_download("https://vimeo.com/392479337/a52724358e").await;
    assert_eq!((w, h), (1920, 1080), "Esperado 1920x1080, obtido {w}x{h}");
    assert_eq!(vcodec, "h264");
    assert!(acodec.is_none(), "o vídeo original não tem áudio");
    assert!(size > 1_000_000, "Arquivo muito pequeno: {size} bytes");
}

/// DRM: o vídeo oficial do Vimeo vem cifrado (FairPlay). Recusa, sem contorno (código 5).
#[tokio::test]
#[ignore = "acessa o Vimeo real"]
async fn vimeo_live_drm_refused() {
    let err = vimeo_live_resolve("https://vimeo.com/76979871")
        .await
        .unwrap_err();
    assert_eq!(
        err.category,
        savor_domain::errors::ErrorCategory::Drm,
        "{err}"
    );
}

/// Senha: recusa com código 4, sem acessar o CDN.
#[tokio::test]
#[ignore = "acessa o Vimeo real"]
async fn vimeo_live_password_refused() {
    let err = vimeo_live_resolve("https://vimeo.com/68375962")
        .await
        .unwrap_err();
    assert_eq!(
        err.category,
        savor_domain::errors::ErrorCategory::Auth,
        "{err}"
    );
    assert!(err.to_string().contains("senha"), "{err}");
}

/// S0189: cookie de sessão INVENTADO. O Vimeo ignora a sessão (logged_in 0): o vídeo abre sem
/// login com o aviso `cookies_expired_warning`, o download termina e o valor inventado não vai
/// para o recurso, o plano, o plano redigido nem o SQLite (e -wal/-shm).
#[tokio::test]
#[ignore = "acessa o Vimeo real"]
async fn vimeo_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("vimeo_fake_cookies.txt");
    let fake_session = "inventado_vimeo_session_s0189_nao_vazar";
    let fake_vuid = "inventado_vuid_s0189_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .vimeo.com\tTRUE\t/\tTRUE\t1893456000\tvimeo\t{fake_session}\n\
             .vimeo.com\tTRUE\t/\tTRUE\t1893456000\tvuid\t{fake_vuid}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let url =
        savor_domain::urls::CanonicalUrl::parse("https://vimeo.com/392479337/a52724358e").unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert!(
        resource
            .extra_metadata
            .get("cookies_expired_warning")
            .is_some(),
        "sessão inventada: precisa do aviso de cookie não aceito"
    );
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    let resource_json = serde_json::to_string(&resource).unwrap();

    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(300), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    client.shutdown().await;

    for secret in [fake_session, fake_vuid] {
        assert!(!resource_json.contains(secret), "segredo no recurso");
        assert!(!plan_json.contains(secret), "segredo no plano");
        assert!(!redacted_json.contains(secret), "segredo no plano redigido");
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                assert!(
                    !String::from_utf8_lossy(&raw).contains(secret),
                    "segredo em {}",
                    candidate.display()
                );
            }
        }
    }
}

// ============================================================================
// Pinterest (S0180) — testes ao vivo
// ============================================================================
//
// Pins públicos, sem login e sem cookies. Executável via:
// cargo test --workspace --locked -- --ignored pinterest

async fn run_pinterest_live_download(
    resource: &savor_domain::resource::ResolvedResource,
    cfg: Config,
) -> Vec<u8> {
    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, resource, &cfg)
        .await
        .map_err(|e| e.code)
        .unwrap();
    let client = Savor::builder()
        .config(cfg)
        .build()
        .await
        .map_err(|e| e.code)
        .unwrap();
    let handle = client
        .submit_with_plan(req, plan)
        .await
        .map_err(|e| e.code)
        .unwrap();
    let job = timeout(Duration::from_secs(180), handle.wait())
        .await
        .unwrap()
        .map_err(|e| e.code)
        .unwrap();
    // Mensagens de falha do serviço podem conter dados do compartilhamento.
    assert_eq!(job.state, JobState::Completed);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .map_err(|_| "Falha ao consultar o checkpoint")
        .unwrap()
        .unwrap();
    let file_path = checkpoint.data.unwrap()["file"]
        .as_str()
        .unwrap()
        .to_string();
    let bytes = std::fs::read(&file_path).unwrap();
    client.shutdown().await;
    bytes
}

/// Resolve com até 3 tentativas SÓ quando o Pinterest põe o muro de login para visitante
/// (`PINTEREST_LOGIN_WALL`, medido em ~1 de cada 8 pedidos, sem padrão). O Savor em si não
/// repete: a repetição aqui é do teste, para ele provar o extrator e não a sorte do pedido.
async fn pinterest_live_try(
    url_str: &str,
    cfg: &Config,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    let mut last = None;
    for attempt in 1..=3 {
        match savor_core::resolve_resource(&url, cfg).await {
            Err(err) if err.code.as_str() == "PINTEREST_LOGIN_WALL" => {
                eprintln!("[pinterest] muro de login na tentativa {attempt} de {url_str}");
                last = Some(err);
            }
            other => return other,
        }
    }
    Err(last.unwrap())
}

async fn pinterest_live_resolve(
    url_str: &str,
    dir: &tempfile::TempDir,
) -> savor_domain::resource::ResolvedResource {
    pinterest_live_try(url_str, &config(dir)).await.unwrap()
}

fn probe_bytes(bytes: &[u8], name: &str) -> (u64, u64, String, Option<String>) {
    let dir = tempfile::tempdir().unwrap();
    let probe_copy = dir.path().join(name);
    std::fs::write(&probe_copy, bytes).unwrap();
    probe_facebook_streams(&probe_copy.to_string_lossy())
}

async fn odysee_public_sample(var: &str, cfg: &Config) -> savor_domain::resource::ResolvedResource {
    let raw = std::env::var(var).unwrap();
    let url = savor_domain::urls::CanonicalUrl::parse(&raw)
        .map_err(|e| e.code)
        .unwrap();
    let link = url.as_url();
    assert!(
        link.scheme() == "https"
            && link.host_str() == Some("odysee.com")
            && link.username().is_empty()
            && link.password().is_none()
            && link.port().is_none()
            && link.query().is_none()
            && link.fragment().is_none()
    );
    let resource = savor_core::resolve_resource(&url, cfg)
        .await
        .map_err(|e| e.code)
        .unwrap();
    assert_eq!(resource.identity.extractor_id.as_str(), "odysee");
    resource
}

#[tokio::test]
#[ignore = "usa SAVOR_ODYSEE_VIDEO_URL para o vídeo oficial de 8 segundos e requer ffprobe"]
async fn odysee_public_original_with_audio() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(&dir);
    cfg.network.ssrf_allow_private_ips = false;
    let item = odysee_public_sample("SAVOR_ODYSEE_VIDEO_URL", &cfg).await;
    assert_eq!(item.kind, savor_domain::media::MediaKind::Video);
    assert_eq!(
        item.identity.content_id.as_str(),
        "6850a56ae321dc768bf96e33a87fcf9111c37bb8"
    );
    let bytes = run_pinterest_live_download(&item, cfg).await;
    assert_eq!(bytes.len(), 6_182_466);
    assert_eq!(
        sha256_hex(&bytes),
        "4c05d6c1a4de89d389c4410b370ad005647d72c3367454471ca051c28f69f399"
    );
    let (w, h, codec, audio) = probe_bytes(&bytes, "odysee.mp4");
    assert_eq!(
        (w, h, codec.as_str(), audio.as_deref()),
        (1280, 720, "h264", Some("aac"))
    );
}

#[tokio::test]
#[ignore = "consulta a coleção pública de dois vídeos do Odysee e requer ffprobe"]
async fn odysee_public_playlist_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(&dir);
    cfg.network.ssrf_allow_private_ips = false;
    let id = "526dafd3c1717b2c0ce0f7d7c3b3af35f821380f";
    let url =
        savor_domain::urls::CanonicalUrl::parse(&format!("https://odysee.com/$/playlist/{id}"))
            .unwrap();
    let list = savor_core::resolve_resource(&url, &cfg)
        .await
        .map_err(|e| e.code)
        .unwrap();
    assert_eq!(list.kind, savor_domain::media::MediaKind::Playlist);
    let expected = [
        (
            2_382_283,
            1080,
            1080,
            "6d9ddb8293404924146971f356e6fdc4a82ac8073fb8fa97a2110c4a97a62048",
        ),
        (
            4_162_910,
            1920,
            1080,
            "719d8d4a8a14f8d470bea59ef100014fb24d01fb30be481af7dd9bbb712ebc0d",
        ),
    ];
    assert_eq!(list.children.len(), expected.len());
    for (index, (child, (size, width, height, digest))) in
        list.children.iter().zip(expected).enumerate()
    {
        assert_eq!(
            child.collection.as_ref().unwrap().index,
            Some(index as u64 + 1)
        );
        let video = savor_core::resolve_resource(&child.canonical_url, &cfg)
            .await
            .map_err(|e| e.code)
            .unwrap();
        assert!(video.identity == child.identity);
        let bytes = run_pinterest_live_download(&video, cfg.clone()).await;
        assert_eq!(bytes.len(), size);
        assert_eq!(sha256_hex(&bytes), digest);
        let (w, h, _, audio) = probe_bytes(&bytes, "odysee.mp4");
        assert_eq!((w, h), (width, height));
        assert_eq!(audio.as_deref(), Some("aac"));
    }
}

#[tokio::test]
#[ignore = "usa SAVOR_ODYSEE_LIVE_URL de uma live pública ativa e requer ffprobe"]
async fn odysee_public_live_best_with_audio() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(&dir);
    cfg.network.ssrf_allow_private_ips = false;
    cfg.download.live_duration_seconds = Some(12);
    let item = odysee_public_sample("SAVOR_ODYSEE_LIVE_URL", &cfg).await;
    assert_eq!(item.kind, savor_domain::media::MediaKind::LiveStream);
    let best = item.formats[0].resolution.unwrap();
    let bytes = run_pinterest_live_download(&item, cfg).await;
    let (w, h, codec, audio) = probe_bytes(&bytes, "odysee.ts");
    assert_eq!((w, h), (u64::from(best.width), u64::from(best.height)));
    assert_eq!((codec.as_str(), audio.as_deref()), ("h264", Some("aac")));
    let path = dir.path().join("live.ts");
    std::fs::write(&path, bytes).unwrap();
    let probe = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "packet=codec_type,pts_time,duration_time",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(probe.status.success());
    let parsed: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
    // A duração global do TS pode vir de um relógio incorreto. Confira os
    // pacotes de cada faixa, com tolerância de meio segmento de três segundos.
    let packets = parsed["packets"].as_array().unwrap();
    for kind in ["video", "audio"] {
        let mut start = f64::INFINITY;
        let mut end = f64::NEG_INFINITY;
        for packet in packets.iter().filter(|p| p["codec_type"] == kind) {
            let pts: f64 = packet["pts_time"].as_str().unwrap().parse().unwrap();
            let len: f64 = packet["duration_time"].as_str().unwrap().parse().unwrap();
            start = start.min(pts);
            end = end.max(pts + len);
        }
        let secs = end - start;
        assert!((10.5..=13.5).contains(&secs), "Duração de {kind} {secs} s");
    }
}

#[tokio::test]
#[ignore = "acessa um vídeo público do Dailymotion e requer ffprobe"]
async fn dailymotion_live_best_video_with_audio() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(&dir);
    cfg.network.ssrf_allow_private_ips = false;
    let url = savor_domain::urls::CanonicalUrl::parse("https://www.dailymotion.com/video/x84sh87")
        .unwrap();
    let res = savor_core::resolve_resource(&url, &cfg)
        .await
        .map_err(|e| e.code)
        .unwrap();
    assert_eq!(res.identity.extractor_id.as_str(), "dailymotion");
    let bytes = run_pinterest_live_download(&res, cfg).await;
    let (width, height, video, audio) = probe_bytes(&bytes, "dailymotion.ts");
    assert_eq!((width, height), (1920, 1080));
    assert_eq!(video, "h264");
    assert_eq!(audio.as_deref(), Some("aac"));
    assert_eq!(
        sha256_hex(&bytes),
        "d92df0273fbff18ca439c1f196ca7240350b71a7a66b03c1b420791f8268aaea"
    );
}

#[tokio::test]
#[ignore = "baixa dois vídeos públicos do Dailymotion e requer ffprobe"]
async fn dailymotion_live_public_playlist_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(&dir);
    cfg.network.ssrf_allow_private_ips = false;
    let url =
        savor_domain::urls::CanonicalUrl::parse("https://www.dailymotion.com/playlist/x30ugd")
            .unwrap();
    let list = savor_core::resolve_resource(&url, &cfg)
        .await
        .map_err(|e| e.code)
        .unwrap();
    assert_eq!(list.kind, savor_domain::media::MediaKind::Playlist);
    let originals = [
        (
            "x26yi83",
            "878f399e4d87f5f1ea05988f1faded8966d3edeb83fde86e9165b8bd117e42c1",
        ),
        (
            "x26xyup",
            "0a088fcddccc0d2f020b110e9be70be2a7794c733fd656f5ad956d75bf100f40",
        ),
    ];
    assert_eq!(list.children.len(), originals.len());
    for (child, (id, hash)) in list.children.iter().zip(originals) {
        assert_eq!(child.identity.content_id.as_str(), id);
        let video = savor_core::resolve_resource(&child.canonical_url, &cfg)
            .await
            .map_err(|e| e.code)
            .unwrap();
        let bytes = run_pinterest_live_download(&video, cfg.clone()).await;
        assert_eq!(sha256_hex(&bytes), hash);
        let (width, height, _, audio) = probe_bytes(&bytes, "dailymotion.ts");
        assert_eq!((width, height), (1280, 720));
        assert_eq!(audio.as_deref(), Some("aac"));
    }
}

#[tokio::test]
#[ignore = "grava uma live pública do Dailymotion e requer ffmpeg e ffprobe"]
async fn dailymotion_live_broadcast_with_audio() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(&dir);
    cfg.network.ssrf_allow_private_ips = false;
    cfg.download.live_duration_seconds = Some(15);
    let url = savor_domain::urls::CanonicalUrl::parse("https://www.dailymotion.com/video/x9rji6o")
        .unwrap();
    let live = savor_core::resolve_resource(&url, &cfg)
        .await
        .map_err(|e| e.code)
        .unwrap();
    assert_eq!(live.kind, savor_domain::media::MediaKind::LiveStream);
    let best = live.formats[0].resolution.unwrap();
    let bytes = run_pinterest_live_download(&live, cfg).await;
    let (width, height, _, audio) = probe_bytes(&bytes, "dailymotion.mp4");
    assert_eq!(
        (width, height),
        (u64::from(best.width), u64::from(best.height))
    );
    assert_eq!((width, height), (1920, 1080));
    assert!(audio.is_some());
}

/// Pin de imagem: baixa o arquivo original (960x960), não a prévia 736x.
#[tokio::test]
#[ignore = "acessa o Pinterest real"]
async fn pinterest_live_image_original_download() {
    let dir = tempfile::tempdir().unwrap();
    let res =
        pinterest_live_resolve("https://www.pinterest.com/pin/463237511682560904/", &dir).await;
    assert_eq!(res.kind, savor_domain::media::MediaKind::Image);
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "não é JPEG");
    let (w, h, _, _) = probe_bytes(&bytes, "pin.jpg");
    assert_eq!((w, h), (960, 960), "Esperado o original 960x960");
}

/// Pin de vídeo: o MP4 `v720P` sai em 1080x1920 com áudio AAC.
#[tokio::test]
#[ignore = "acessa o Pinterest real"]
async fn pinterest_live_video_1080_download() {
    let dir = tempfile::tempdir().unwrap();
    let res =
        pinterest_live_resolve("https://www.pinterest.com/pin/664281013778109217/", &dir).await;
    assert_eq!(res.kind, savor_domain::media::MediaKind::Video);
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.len() >= 12 && &bytes[4..8] == b"ftyp", "não é MP4");
    let (w, h, vcodec, acodec) = probe_bytes(&bytes, "pin.mp4");
    assert_eq!((w, h), (1080, 1920), "Esperado 1080x1920, obtido {w}x{h}");
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"), "Esperado áudio aac");
    assert!(bytes.len() > 10_000_000, "Arquivo pequeno: {}", bytes.len());
}

/// Story pin com 5 páginas de vídeo: galeria de 5 itens em 720x1280; o 1º item baixa.
#[tokio::test]
#[ignore = "acessa o Pinterest real"]
async fn pinterest_live_story_pages_download() {
    let dir = tempfile::tempdir().unwrap();
    let res =
        pinterest_live_resolve("https://www.pinterest.com/pin/299559812728280266/", &dir).await;
    assert_eq!(res.kind, savor_domain::media::MediaKind::Gallery);
    assert_eq!(res.children.len(), 5);
    let bytes = run_pinterest_live_download(&res.children[0], config(&dir)).await;
    let (w, h, vcodec, acodec) = probe_bytes(&bytes, "story1.mp4");
    assert_eq!((w, h), (720, 1280), "Esperado 720x1280, obtido {w}x{h}");
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"));
}

/// Link curto `pin.it`: segue até o pin 743797694707962926 (imagem PNG original 600x1200).
#[tokio::test]
#[ignore = "acessa o Pinterest real"]
async fn pinterest_live_short_link_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = pinterest_live_resolve("https://pin.it/5xT3Kd2", &dir).await;
    assert_eq!(res.identity.content_id.as_str(), "743797694707962926");
    assert_eq!(res.kind, savor_domain::media::MediaKind::Image);
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.starts_with(b"\x89PNG"), "não é PNG");
    let (w, h, _, _) = probe_bytes(&bytes, "short.png");
    assert_eq!((w, h), (600, 1200));
}

/// Recusas reais: pin que mostra vídeo do Vimeo, board e perfil (código 2, "ainda não suportado").
#[tokio::test]
#[ignore = "acessa o Pinterest real"]
async fn pinterest_live_refused_routes() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    for url_str in [
        "https://www.pinterest.ca/pin/441282463481903715/",
        "https://www.pinterest.ca/mashal0407/cool-diys/",
        "https://www.pinterest.com/nasa/",
    ] {
        let err = pinterest_live_try(url_str, &cfg).await.unwrap_err();
        assert_eq!(
            err.category,
            savor_domain::errors::ErrorCategory::Unsupported,
            "{url_str}: {err}"
        );
    }
    let err = pinterest_live_try("https://www.pinterest.com/pin/1/", &cfg)
        .await
        .unwrap_err();
    assert_eq!(err.category, savor_domain::errors::ErrorCategory::Extract);
    assert!(err.to_string().contains("não encontrado"), "{err}");
}

/// S0181: cookies INVENTADOS do Pinterest (e de outro site). Medido em 30/11/2026: o Pinterest
/// ignora a sessão falsa e entrega a página anônima (`is_authenticated: false`); o Savor avisa
/// (`cookies_expired_warning`) e baixa o mesmo original. Nenhum valor de cookie vai para o
/// recurso, o plano, o plano redigido ou o SQLite (e `-wal`/`-shm`).
#[tokio::test]
#[ignore = "acessa o Pinterest real"]
async fn pinterest_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("pinterest_fake_cookies.txt");
    let fake_sess = "inventado_pinterest_sess_s0181_nao_vazar";
    let fake_csrf = "inventado_csrftoken_s0181_nao_vazar";
    let fake_other = "inventado_outro_site_s0181_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .pinterest.com\tTRUE\t/\tTRUE\t1893456000\t_pinterest_sess\t{fake_sess}\n\
             .pinterest.com\tTRUE\t/\tTRUE\t1893456000\t_auth\t1\n\
             .pinterest.com\tTRUE\t/\tTRUE\t1893456000\tcsrftoken\t{fake_csrf}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let secrets = [fake_sess, fake_csrf, fake_other];

    let resource = pinterest_live_try("https://www.pinterest.com/pin/463237511682560904/", &cfg)
        .await
        .unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Image);
    assert!(
        resource
            .extra_metadata
            .get("cookies_expired_warning")
            .and_then(|v| v.as_str())
            .is_some(),
        "sessão inventada recusada: precisa do aviso de cookie vencido"
    );
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    let resource_json = serde_json::to_string(&resource).unwrap();

    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(120), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let file_path = checkpoint.data.unwrap()["file"]
        .as_str()
        .unwrap()
        .to_string();
    let bytes = std::fs::read(&file_path).unwrap();
    client.shutdown().await;
    assert_eq!(bytes.len(), 138_232, "o mesmo original 960x960 da prova");

    let mut leaks = 0usize;
    for secret in secrets {
        leaks += usize::from(resource_json.contains(secret));
        leaks += usize::from(plan_json.contains(secret));
        leaks += usize::from(redacted_json.contains(secret));
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                leaks += usize::from(String::from_utf8_lossy(&raw).contains(secret));
            }
        }
    }
    assert_eq!(
        leaks, 0,
        "valor de cookie encontrado em recurso/plano/SQLite"
    );
}

// ============================================================================
// Twitch (S0184) — testes ao vivo
// ============================================================================
//
// Acessam a Twitch real, sem conta e sem cookie. O Savor lê o Client-ID do site web na página
// pública (decisão do dono do projeto, 30/11/2026).
// Executável via: cargo test --workspace --locked -- --ignored twitch

async fn run_twitch_live_download(
    url_str: &str,
    cfg_edit: impl FnOnce(&mut Config),
) -> (savor_domain::resource::ResolvedResource, String, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(&dir);
    cfg_edit(&mut cfg);
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(300), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let file_path = checkpoint.data.unwrap()["file"]
        .as_str()
        .unwrap()
        .to_string();
    let bytes = std::fs::read(&file_path).unwrap();
    // Cópia fora da pasta do job, para o ffprobe.
    let probe_dir = tempfile::tempdir().unwrap();
    let probe_path = probe_dir.path().join("twitch_probe.bin");
    std::fs::write(&probe_path, &bytes).unwrap();
    let (w, h, vcodec, acodec) = probe_facebook_streams(&probe_path.to_string_lossy());
    client.shutdown().await;
    (
        resource,
        format!("{w}x{h} {vcodec} {}", acodec.unwrap_or_default()),
        bytes,
    )
}

/// VOD (destaque de 39 s): baixa a variante Source (720p60) pelo HLS.
#[tokio::test]
#[ignore = "acessa a Twitch real"]
async fn twitch_live_vod_source_download() {
    let (resource, probe, bytes) =
        run_twitch_live_download("https://www.twitch.tv/videos/5938473", |_| {}).await;
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Video);
    assert_eq!(resource.formats[0].format_id, "hls-source");
    assert_eq!(probe, "1280x720 h264 aac");
    assert_eq!(bytes[0], 0x47, "MPEG-TS começa com 0x47");
    assert!(bytes.len() > 10_000_000, "muito pequeno: {}", bytes.len());
}

/// Clipe 1080p: MP4 direto com o token de reprodução; idêntico ao do juiz (yt-dlp 2026.11.23).
#[tokio::test]
#[ignore = "acessa a Twitch real"]
async fn twitch_live_clip_download() {
    let (resource, probe, bytes) =
        run_twitch_live_download("https://clips.twitch.tv/FaintLightGullWholeWheat", |_| {}).await;
    assert_eq!(resource.identity.content_id.as_str(), "396245304");
    assert_eq!(probe, "1920x1080 h264 aac");
    assert_eq!(&bytes[4..8], b"ftyp");
    assert_eq!(bytes.len(), 16_299_328);
    assert_eq!(
        sha256_hex(&bytes),
        "9d3021eae0ac932a520b5ebedf995ec14901d882d97b27eeccbbb5b9440a4317"
    );
}

/// Recusas e erros reais: VOD inexistente (código 6), lista de vídeos (código 2) e canal fora
/// do ar (código 6).
#[tokio::test]
#[ignore = "acessa a Twitch real"]
async fn twitch_live_errors_are_typed() {
    use savor_domain::errors::ErrorCategory;
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    for (raw, category) in [
        ("https://www.twitch.tv/videos/1", ErrorCategory::Extract),
        (
            "https://clips.twitch.tv/NaoExisteSlugSavorXyz",
            ErrorCategory::Extract,
        ),
        (
            "https://www.twitch.tv/riotgames/videos",
            ErrorCategory::Unsupported,
        ),
    ] {
        let url = savor_domain::urls::CanonicalUrl::parse(raw).unwrap();
        let err = savor_core::resolve_resource(&url, &cfg).await.unwrap_err();
        assert_eq!(err.category, category, "{raw}: {err}");
    }
}

/// Canal ao vivo: grava 75 s. Precisa de um canal público no ar em SAVOR_TWITCH_LIVE_URL
/// (ex.: https://www.twitch.tv/pgl_cs2); sem a variável, o teste avisa e não roda.
#[tokio::test]
#[ignore = "acessa a Twitch real (precisa de SAVOR_TWITCH_LIVE_URL com um canal no ar)"]
async fn twitch_live_channel_live_download() {
    let Ok(live_url) = std::env::var("SAVOR_TWITCH_LIVE_URL") else {
        eprintln!("SAVOR_TWITCH_LIVE_URL não definida: teste do canal ao vivo não rodou");
        return;
    };
    let (resource, probe, bytes) = run_twitch_live_download(&live_url, |cfg| {
        cfg.download.live_duration_seconds = Some(75);
    })
    .await;
    assert_eq!(resource.kind, savor_domain::media::MediaKind::LiveStream);
    assert!(probe.contains(" h264 aac"), "{probe}");
    assert!(bytes.len() > 1_000_000, "muito pequeno: {}", bytes.len());
}

/// Cookies INVENTADOS (S0185): `auth-token` falso + cookie de outro site. O GraphQL recusa o token
/// (401), o Savor tenta UMA vez sem login, avisa (`cookies_expired_warning`) e baixa o mesmo arquivo;
/// nenhum valor inventado aparece no recurso, no plano, no plano redigido nem no SQLite.
#[tokio::test]
#[ignore = "acessa a Twitch real"]
async fn twitch_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("twitch_fake_cookies.txt");
    let fake_auth = "fakeauthtokens0185naovazar0123";
    let fake_persistent = "fake_persistent_s0185_nao_vazar";
    let fake_other = "fake_other_site_cookie_s0185";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .twitch.tv\tTRUE\t/\tTRUE\t1893456000\tauth-token\t{fake_auth}\n\
             .twitch.tv\tTRUE\t/\tTRUE\t1893456000\tpersistent\t{fake_persistent}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let secrets = [fake_auth, fake_persistent, fake_other];

    let url =
        savor_domain::urls::CanonicalUrl::parse("https://clips.twitch.tv/FaintLightGullWholeWheat")
            .unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert!(
        resource
            .extra_metadata
            .get("cookies_expired_warning")
            .and_then(|v| v.as_str())
            .is_some(),
        "auth-token inventado: precisa do aviso de login recusado"
    );
    let resource_json = serde_json::to_string(&resource).unwrap();
    for fmt in &resource.formats {
        assert!(fmt.http_headers.is_none());
    }
    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();
    for secret in secrets {
        assert!(!resource_json.contains(secret), "vazou no recurso");
        assert!(!plan_json.contains(secret), "vazou no DownloadPlan");
        assert!(!redacted_json.contains(secret), "vazou no plano redigido");
    }

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(180), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let file_path = checkpoint.data.unwrap()["file"]
        .as_str()
        .unwrap()
        .to_string();
    let bytes = std::fs::read(&file_path).unwrap();
    assert_eq!(bytes.len(), 16_299_328);
    assert_eq!(
        sha256_hex(&bytes),
        "9d3021eae0ac932a520b5ebedf995ec14901d882d97b27eeccbbb5b9440a4317",
        "mesmo arquivo que sem cookies"
    );
    client.shutdown().await;

    for suffix in ["", "-wal", "-shm"] {
        let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
        if candidate.exists() {
            let raw = std::fs::read(&candidate).unwrap();
            let text = String::from_utf8_lossy(&raw);
            for secret in secrets {
                assert!(
                    !text.contains(secret),
                    "cookie inventado em {}",
                    candidate.display()
                );
            }
        }
    }
}

// ============================================================================
// SoundCloud (S0192) — testes ao vivo
// ============================================================================
//
// Acessam o SoundCloud real sem cookie e sem conta (User-Agent Savor/1.0). O `client_id` do
// site web é lido da página a cada resolução (decisão do dono, 30/11/2026).
// Executável via: cargo test --workspace --locked -- --ignored soundcloud

async fn soundcloud_live_resolve(
    url_str: &str,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, &cfg).await
}

/// Áudio do arquivo: (codec, taxa de amostragem, canais, duração em segundos).
fn probe_soundcloud_audio(file_path: &str) -> (String, u64, u64, f64) {
    let output = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name,sample_rate,channels:format=duration",
            "-of",
            "json",
            file_path,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "ffprobe não conseguiu ler a mídia");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let streams = json["streams"].as_array().unwrap();
    assert!(
        streams.iter().all(|s| s["codec_type"] == "audio"),
        "só áudio: {streams:?}"
    );
    let audio = &streams[0];
    (
        audio["codec_name"].as_str().unwrap_or("").to_string(),
        audio["sample_rate"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        audio["channels"].as_u64().unwrap_or(0),
        json["format"]["duration"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0.0),
    )
}

/// Baixa pela fila do Savor e devolve (caminho, bytes).
async fn run_soundcloud_live_download(url_str: &str) -> (String, u64) {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Audio);
    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(300), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let file = checkpoint.data.unwrap()["file"]
        .as_str()
        .unwrap()
        .to_string();
    client.shutdown().await;
    // Copia para fora da pasta temporária do teste antes que ela seja apagada.
    let keep = std::env::temp_dir().join(format!(
        "savor_soundcloud_live_{}",
        std::path::Path::new(&file)
            .file_name()
            .unwrap()
            .to_string_lossy()
    ));
    std::fs::copy(&file, &keep).unwrap();
    let bytes = std::fs::metadata(&keep).unwrap().len();
    (keep.to_string_lossy().into_owned(), bytes)
}

/// Faixa pública: a melhor qualidade é o AAC 160k da lista HLS (fMP4).
#[tokio::test]
#[ignore = "acessa o SoundCloud real"]
async fn soundcloud_live_public_aac_160k_download() {
    let (file, size) =
        run_soundcloud_live_download("https://soundcloud.com/giovannisarani/mezzo-valzer").await;
    let (codec, rate, channels, duration) = probe_soundcloud_audio(&file);
    std::fs::remove_file(&file).ok();
    assert_eq!(codec, "aac");
    assert_eq!((rate, channels), (44100, 2));
    assert!((duration - 180.13).abs() < 1.0, "duração {duration}");
    assert!(size > 3_000_000, "Arquivo muito pequeno: {size} bytes");
}

/// Faixa privada com código `s-`: MP3 progressivo 128k, igual byte a byte ao do juiz
/// (yt-dlp 2026.11.23, formato `http_mp3_0_0`).
#[tokio::test]
#[ignore = "acessa o SoundCloud real"]
async fn soundcloud_live_private_link_mp3_download() {
    let (file, size) = run_soundcloud_live_download(
        "https://soundcloud.com/jaimemf/youtube-dl-test-video-a-y-baw/s-8Pjrp",
    )
    .await;
    let (codec, _, _, duration) = probe_soundcloud_audio(&file);
    let output = std::process::Command::new("certutil")
        .args(["-hashfile", &file, "SHA256"])
        .output();
    std::fs::remove_file(&file).ok();
    assert_eq!(codec, "mp3");
    assert!((duration - 9.87).abs() < 0.5, "duração {duration}");
    assert_eq!(size, 158_823);
    if let Ok(out) = output {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
            assert!(
                text.contains("376c501ee23efd9ae0b6fbe76ba8a247674d06a566409dd48824128380e48adb"),
                "SHA-256 diferente do juiz: {text}"
            );
        }
    }
}

/// Link curto `on.soundcloud.com`: segue o 302 até a faixa, sem os parâmetros de rastreio.
#[tokio::test]
#[ignore = "acessa o SoundCloud real"]
async fn soundcloud_live_short_link_resolve() {
    let res = soundcloud_live_resolve("https://on.soundcloud.com/ZCm4qxzd344ik8HxZT")
        .await
        .unwrap();
    assert_eq!(
        res.canonical_url.as_str(),
        "https://soundcloud.com/snowstrippers/already-dead"
    );
    assert_eq!(res.formats[0].format_id, "hls-aac_160k");
    assert!(res.formats.iter().all(|f| f.http_headers.is_none()));
}

/// Set público: uma filha por faixa baixável; as faixas Go+ ficam de fora com aviso.
#[tokio::test]
#[ignore = "acessa o SoundCloud real"]
async fn soundcloud_live_public_set_resolve() {
    let res = soundcloud_live_resolve(
        "https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep",
    )
    .await
    .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Playlist);
    assert!(!res.children.is_empty());
    assert!(res.children.iter().all(|c| c
        .canonical_url
        .as_str()
        .starts_with("https://soundcloud.com/the-concept-band/")));
    assert!(res.extra_metadata.get("playlist_incomplete").is_some());
}

/// Recusas sem contorno: Go+ (amostra de 30 s) código 4; perfil código 2, sem rede.
#[tokio::test]
#[ignore = "acessa o SoundCloud real"]
async fn soundcloud_live_refusals_are_typed() {
    let go_plus = soundcloud_live_resolve("https://soundcloud.com/billieeilish/bad-guy")
        .await
        .unwrap_err();
    assert_eq!(
        go_plus.category,
        savor_domain::errors::ErrorCategory::Auth,
        "{go_plus}"
    );
    let profile = soundcloud_live_resolve("https://soundcloud.com/giovannisarani")
        .await
        .unwrap_err();
    assert_eq!(
        profile.category,
        savor_domain::errors::ErrorCategory::Unsupported,
        "{profile}"
    );
}

/// S0193: cookies INVENTADOS (`oauth_token` e `sc_anonymous_id`). A API do SoundCloud recusa o
/// token (401): o Savor faz UMA nova rodada sem login, com o aviso `cookies_expired_warning`;
/// o download termina igual ao sem cookies e nenhum valor inventado vai para o recurso, o
/// plano, o plano redigido ou o SQLite (e -wal/-shm).
#[tokio::test]
#[ignore = "acessa o SoundCloud real"]
async fn soundcloud_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("soundcloud_fake_cookies.txt");
    let fake_token = "2-999999-123456789-inventadoS0193naoVazar";
    let fake_anon = "999999-inventado-anon-s0193-nao-vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .soundcloud.com\tTRUE\t/\tTRUE\t1893456000\toauth_token\t{fake_token}\n\
             .soundcloud.com\tTRUE\t/\tTRUE\t1893456000\tsc_anonymous_id\t{fake_anon}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let url = savor_domain::urls::CanonicalUrl::parse(
        "https://soundcloud.com/jaimemf/youtube-dl-test-video-a-y-baw/s-8Pjrp",
    )
    .unwrap();
    let resource = savor_core::resolve_resource(&url, &cfg).await.unwrap();
    assert!(
        resource
            .extra_metadata
            .get("cookies_expired_warning")
            .is_some(),
        "token inventado: precisa do aviso de cookie não aceito"
    );
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    let resource_json = serde_json::to_string(&resource).unwrap();

    let req = request(url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(300), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let file = checkpoint.data.unwrap()["file"]
        .as_str()
        .unwrap()
        .to_string();
    client.shutdown().await;
    assert_eq!(std::fs::metadata(&file).unwrap().len(), 158_823);

    for secret in [fake_token, fake_anon] {
        assert!(!resource_json.contains(secret), "segredo no recurso");
        assert!(!plan_json.contains(secret), "segredo no plano");
        assert!(!redacted_json.contains(secret), "segredo no plano redigido");
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                assert!(
                    !String::from_utf8_lossy(&raw).contains(secret),
                    "segredo em {}",
                    candidate.display()
                );
            }
        }
    }
}

// ============================================================================
// Steam (S0246) — testes ao vivo
// ============================================================================
//
// Acessam a Steam real sem conta, sem cookie e sem imitar navegador (User-Agent Savor/1.0).
// Executável via: cargo test --workspace --locked -- --ignored steam

const STEAM_SINGLE_TRAILER: &str = "https://store.steampowered.com/app/1817070/";
const STEAM_GALLERY: &str = "https://store.steampowered.com/app/105600/";

async fn steam_live_resolve(
    url_str: &str,
    cfg: &Config,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, cfg).await
}

/// Baixa um recurso (ou um filho de galeria) pela fila do Savor e devolve
/// (largura, altura, vcodec, acodec, bytes).
async fn run_steam_live_download(
    resource: &savor_domain::resource::ResolvedResource,
    cfg: Config,
) -> (u64, u64, String, Option<String>, u64) {
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Video);
    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, resource, &cfg)
        .await
        .unwrap();
    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(300), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    let checkpoint = client
        .storage
        .get_checkpoint(&job.id)
        .await
        .unwrap()
        .unwrap();
    let file = checkpoint.data.unwrap()["file"]
        .as_str()
        .unwrap()
        .to_string();
    client.shutdown().await;
    let bytes = std::fs::metadata(&file).unwrap().len();
    let (w, h, vcodec, acodec) = probe_facebook_streams(&file);
    (w, h, vcodec, acodec, bytes)
}

/// Jogo com UM trailer: maior qualidade 1920x1080 H.264 + áudio AAC de outra lista HLS, juntados
/// pelo ffmpeg.
#[tokio::test]
#[ignore = "acessa a Steam real"]
async fn steam_live_single_trailer_1080_with_audio_download() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let resource = steam_live_resolve(STEAM_SINGLE_TRAILER, &cfg)
        .await
        .unwrap();
    assert!(resource.children.is_empty());
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    let (w, h, vcodec, acodec, size) = run_steam_live_download(&resource, cfg).await;
    assert_eq!((w, h), (1920, 1080), "Esperado 1920x1080, obtido {w}x{h}");
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"), "o áudio tem de estar junto");
    assert!(size > 10_000_000, "Arquivo muito pequeno: {size} bytes");
}

/// Jogo com vários trailers: galeria com um filho por trailer, na ordem da página; o primeiro
/// filho baixa em 1920x1080 com áudio (o mesmo caminho da CLI para galerias).
#[tokio::test]
#[ignore = "acessa a Steam real"]
async fn steam_live_gallery_trailers_download() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let resource = steam_live_resolve(STEAM_GALLERY, &cfg).await.unwrap();
    assert_eq!(resource.kind, savor_domain::media::MediaKind::Gallery);
    assert_eq!(resource.title, "Terraria");
    assert!(
        resource.children.len() >= 5,
        "Terraria tem ao menos 5 trailers, veio {}",
        resource.children.len()
    );
    for child in &resource.children {
        assert!(child
            .formats
            .iter()
            .any(|f| f.media_kind == savor_domain::media::MediaKind::Audio));
    }
    let (w, h, vcodec, acodec, size) = run_steam_live_download(&resource.children[0], cfg).await;
    assert_eq!((w, h), (1920, 1080), "Esperado 1920x1080, obtido {w}x{h}");
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"));
    assert!(size > 10_000_000, "Arquivo muito pequeno: {size} bytes");
}

/// Jogo adulto: a Steam manda para a verificação de idade e de lá para o login. Sem conta, código 4
/// (o Savor não manda data de nascimento inventada).
#[tokio::test]
#[ignore = "acessa a Steam real"]
async fn steam_live_age_check_refused() {
    let dir = tempfile::tempdir().unwrap();
    let err = steam_live_resolve("https://store.steampowered.com/app/339800/", &config(&dir))
        .await
        .unwrap_err();
    assert_eq!(
        err.category,
        savor_domain::errors::ErrorCategory::Auth,
        "{err}"
    );
    assert!(err.to_string().contains("idade"), "{err}");
}

/// App inexistente: a loja manda para a página inicial; "não encontrado" (código 6).
#[tokio::test]
#[ignore = "acessa a Steam real"]
async fn steam_live_unknown_app_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let err = steam_live_resolve(
        "https://store.steampowered.com/app/9999999999/",
        &config(&dir),
    )
    .await
    .unwrap_err();
    assert_eq!(
        err.category,
        savor_domain::errors::ErrorCategory::Extract,
        "{err}"
    );
    assert!(err.to_string().contains("não encontrado"), "{err}");
}

/// Cookies INVENTADOS (`steamLoginSecure`, `sessionid`): a Steam ignora a sessão (página anônima,
/// `logged_in:false`), o recurso sai com o aviso `cookies_expired_warning`, o download termina e os
/// valores inventados não vão para o recurso, o plano, o plano redigido nem o SQLite (e -wal/-shm).
#[tokio::test]
#[ignore = "acessa a Steam real"]
async fn steam_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("steam_fake_cookies.txt");
    let fake_session = "76561197960287930%7C%7Cinventado_steam_s0246_nao_vazar";
    let fake_sessionid = "inventado_sessionid_s0246_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             store.steampowered.com\tFALSE\t/\tTRUE\t1893456000\tsteamLoginSecure\t{fake_session}\n\
             store.steampowered.com\tFALSE\t/\tTRUE\t1893456000\tsessionid\t{fake_sessionid}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let resource = steam_live_resolve(STEAM_SINGLE_TRAILER, &cfg)
        .await
        .unwrap();
    assert!(
        resource
            .extra_metadata
            .get("cookies_expired_warning")
            .is_some(),
        "sessão inventada: precisa do aviso de cookie não aceito"
    );
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    let resource_json = serde_json::to_string(&resource).unwrap();

    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let client = Savor::builder().config(cfg).build().await.unwrap();
    let handle = client.submit_with_plan(req, plan).await.unwrap();
    let job = timeout(Duration::from_secs(300), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.state, JobState::Completed, "{:?}", job.error_message);
    client.shutdown().await;

    for secret in ["inventado_steam_s0246_nao_vazar", fake_sessionid] {
        assert!(!resource_json.contains(secret), "segredo no recurso");
        assert!(!plan_json.contains(secret), "segredo no plano");
        assert!(!redacted_json.contains(secret), "segredo no plano redigido");
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                assert!(
                    !String::from_utf8_lossy(&raw).contains(secret),
                    "segredo em {}",
                    candidate.display()
                );
            }
        }
    }
}

// ============================================================================
// Kwai (S0261) — testes ao vivo
// ============================================================================
//
// Vídeos públicos do Kwai, sem login, sem cookie e com `User-Agent: Savor/1.0`.
// Executável via: cargo test --workspace --locked -- --ignored kwai

const KWAI_PROOF_URL: &str = "https://www.kwai.com/@_minevlog_/video/5257539725394987314";

async fn kwai_live_resolve(
    url_str: &str,
    cfg: &Config,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, cfg).await
}

/// Baixa o melhor formato e confere com o tamanho que a própria página informa.
async fn kwai_live_download_and_probe(
    res: &savor_domain::resource::ResolvedResource,
    cfg: Config,
) -> Vec<u8> {
    let best = res
        .formats
        .iter()
        .find(|f| f.format_id == "mp4-h264")
        .unwrap();
    let expected = best.byte_count.map(|b| b.as_u64());
    let bytes = run_pinterest_live_download(res, cfg).await;
    assert!(bytes.len() >= 12 && &bytes[4..8] == b"ftyp", "não é MP4");
    if let Some(size) = expected {
        assert_eq!(
            bytes.len() as u64,
            size,
            "o arquivo H.264 que a página informa"
        );
    }
    let (w, h, vcodec, acodec) = probe_bytes(&bytes, "kwai.mp4");
    assert_eq!((w, h), (720, 1280), "Esperado 720x1280, obtido {w}x{h}");
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"), "Esperado áudio aac");
    bytes
}

/// Vídeo público: o MP4 H.264 (maior bitrate), 720x1280 com AAC, igual ao da prova.
#[tokio::test]
#[ignore = "acessa o Kwai real"]
async fn kwai_live_video_h264_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = kwai_live_resolve(KWAI_PROOF_URL, &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), "5257539725394987314");
    assert_eq!(res.canonical_url.as_str(), KWAI_PROOF_URL);
    let bytes = kwai_live_download_and_probe(&res, config(&dir)).await;
    assert_eq!(
        sha256_hex(&bytes),
        "df344feb8c7199782b9e3d02881ebb0295f85d1f61d389ef2d7d73a7e29daf42",
        "o mesmo arquivo da prova"
    );
}

/// Link curto `kw.ai/p/<código>` (302 para a página do vídeo) e a forma `m.kwai.com/photo/...`.
#[tokio::test]
#[ignore = "acessa o Kwai real"]
async fn kwai_live_short_link_and_mobile_url_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = kwai_live_resolve("https://kw.ai/p/CCzy11ul", &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.identity.content_id.as_str(), "5230799599083390134");
    kwai_live_download_and_probe(&res, config(&dir)).await;

    let res = kwai_live_resolve(
        "https://m.kwai.com/photo/150001769031422/5257539725394987314",
        &config(&dir),
    )
    .await
    .unwrap();
    assert_eq!(res.canonical_url.as_str(), KWAI_PROOF_URL);
}

/// Recusas: perfil, live e Kuaishou (código 2, sem rede); id inexistente ("não encontrado").
#[tokio::test]
#[ignore = "acessa o Kwai real"]
async fn kwai_live_refused_routes_and_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    for url_str in [
        "https://www.kwai.com/@_minevlog_",
        "https://www.kwai.com/@_minevlog_/live",
        "https://www.kuaishou.com/short-video/3x123",
    ] {
        let err = kwai_live_resolve(url_str, &cfg).await.unwrap_err();
        assert_eq!(
            err.category,
            savor_domain::errors::ErrorCategory::Unsupported,
            "{url_str}: {err}"
        );
    }
    let err = kwai_live_resolve(
        "https://www.kwai.com/@_minevlog_/video/1111111111111111111",
        &cfg,
    )
    .await
    .unwrap_err();
    assert_eq!(err.category, savor_domain::errors::ErrorCategory::Extract);
    assert!(err.to_string().contains("não encontrado"), "{err}");
    let err = kwai_live_resolve("https://kw.ai/p/zzzzzzzz", &cfg)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Link curto"), "{err}");
}

/// Cookies INVENTADOS do Kwai (e de outro site). O Kwai abre a página anônima
/// (`isLogin: false`); o Savor avisa (`cookies_expired_warning`) e baixa o mesmo arquivo. Nenhum
/// valor de cookie vai para o recurso, o plano, o plano redigido ou o SQLite (e `-wal`/`-shm`).
#[tokio::test]
#[ignore = "acessa o Kwai real"]
async fn kwai_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("kwai_fake_cookies.txt");
    let fake_st = "inventado_kwai_web_st_s0261_nao_vazar";
    let fake_uid = "inventado_kwai_userid_s0261_nao_vazar";
    let fake_other = "inventado_outro_site_s0261_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .kwai.com\tTRUE\t/\tTRUE\t1893456000\tkuaishou.web.st\t{fake_st}\n\
             .kwai.com\tTRUE\t/\tTRUE\t1893456000\tuserId\t{fake_uid}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let secrets = [fake_st, fake_uid, fake_other];

    let resource = kwai_live_resolve(KWAI_PROOF_URL, &cfg).await.unwrap();
    assert!(
        resource
            .extra_metadata
            .get("cookies_expired_warning")
            .and_then(|v| v.as_str())
            .is_some(),
        "sessão inventada recusada: precisa do aviso de cookie vencido"
    );
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    let resource_json = serde_json::to_string(&resource).unwrap();
    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let bytes = kwai_live_download_and_probe(&resource, cfg).await;
    assert_eq!(bytes.len(), 32_895_306, "o mesmo arquivo da prova");

    let mut leaks = 0usize;
    for secret in secrets {
        leaks += usize::from(resource_json.contains(secret));
        leaks += usize::from(plan_json.contains(secret));
        leaks += usize::from(redacted_json.contains(secret));
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                leaks += usize::from(String::from_utf8_lossy(&raw).contains(secret));
            }
        }
    }
    assert_eq!(
        leaks, 0,
        "valor de cookie encontrado em recurso/plano/SQLite"
    );
}

// ============================================================================
// Flickr (S0291) — testes ao vivo
// ============================================================================
//
// Fotos e vídeos públicos do Flickr, sem login, sem cookie e com `User-Agent: Savor/1.0`.
// Executável via: cargo test --workspace --locked -- --ignored flickr

const FLICKR_PHOTO_URL: &str =
    "https://www.flickr.com/photos/forestwander-nature-pictures/10626286664/";
const FLICKR_VIDEO_URL: &str = "https://www.flickr.com/photos/ian_d/21445515233/";
/// SHA-256 dos arquivos da prova (`docs/provas/flickr.md`).
const FLICKR_PHOTO_SHA256: &str =
    "4f33ae6e652cdfb5e27f65f0015aad24e81147e81d5716afaf46c2d8dacad427";
const FLICKR_VIDEO_SHA256: &str =
    "c291978c93274e71b62f23f6e6cc2fe704079aa176dac5f464ec5f1a3ebd4ed7";

async fn flickr_live_resolve(
    url_str: &str,
    cfg: &Config,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, cfg).await
}

/// Foto com o original liberado pelo dono: baixa o original (JPEG 5616x3744), não o 2048.
#[tokio::test]
#[ignore = "acessa o Flickr real"]
async fn flickr_live_photo_original_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = flickr_live_resolve(FLICKR_PHOTO_URL, &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Image);
    assert_eq!(res.identity.content_id.as_str(), "10626286664");
    assert_eq!(res.canonical_url.as_str(), FLICKR_PHOTO_URL);
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "não é JPEG");
    let (w, h, _, _) = probe_bytes(&bytes, "flickr.jpg");
    assert_eq!((w, h), (5616, 3744), "Esperado o original 5616x3744");
    assert_eq!(
        sha256_hex(&bytes),
        FLICKR_PHOTO_SHA256,
        "o mesmo arquivo da prova"
    );
}

/// Foto sem o original liberado: baixa o maior tamanho que o dono permite (2048x1363).
#[tokio::test]
#[ignore = "acessa o Flickr real"]
async fn flickr_live_photo_without_original_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = flickr_live_resolve(
        "https://www.flickr.com/photos/davelawler/55676805777/",
        &config(&dir),
    )
    .await
    .unwrap();
    assert!(res.formats.iter().all(|f| f.format_id != "photo-o"));
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "não é JPEG");
    let (w, h, _, _) = probe_bytes(&bytes, "flickr_k.jpg");
    assert_eq!((w, h), (2048, 1363), "Esperado o maior liberado, 2048x1363");
}

/// Vídeo público: a versão 1080p (MP4 H.264 + AAC), pelo link do player público.
#[tokio::test]
#[ignore = "acessa o Flickr real"]
async fn flickr_live_video_1080p_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = flickr_live_resolve(FLICKR_VIDEO_URL, &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), "21445515233");
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.len() >= 12 && &bytes[4..8] == b"ftyp", "não é MP4");
    let (w, h, vcodec, acodec) = probe_bytes(&bytes, "flickr.mp4");
    assert_eq!((w, h), (1920, 1080), "Esperado 1920x1080, obtido {w}x{h}");
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"), "Esperado áudio aac");
    assert_eq!(
        sha256_hex(&bytes),
        FLICKR_VIDEO_SHA256,
        "o mesmo arquivo da prova"
    );
}

/// Link curto `flic.kr/p/...`, link curto inválido, foto privada (login, código 4), id inexistente
/// e recusas (álbum, perfil, grupo: código 2, sem rede).
#[tokio::test]
#[ignore = "acessa o Flickr real"]
async fn flickr_live_short_link_refused_routes_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let res = flickr_live_resolve("https://flic.kr/p/2sQ3ssg", &cfg)
        .await
        .unwrap();
    assert_eq!(res.identity.content_id.as_str(), "55677639531");
    assert_eq!(
        res.canonical_url.as_str(),
        "https://www.flickr.com/photos/andreasfery/55677639531/"
    );

    let err = flickr_live_resolve("https://flic.kr/p/zzzzzzzzzzzz", &cfg)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Link curto"), "{err}");

    let err = flickr_live_resolve("https://flic.kr/p/2rWXxwD", &cfg)
        .await
        .unwrap_err();
    assert_eq!(
        err.category,
        savor_domain::errors::ErrorCategory::Auth,
        "{err}"
    );

    let err = flickr_live_resolve(
        "https://www.flickr.com/photos/andreasfery/99999999999/",
        &cfg,
    )
    .await
    .unwrap_err();
    assert_eq!(err.category, savor_domain::errors::ErrorCategory::Extract);
    assert!(err.to_string().contains("não encontrada"), "{err}");

    for url_str in [
        "https://www.flickr.com/photos/andreasfery/albums",
        "https://flic.kr/s/aHsmP3x5Ux",
        "https://www.flickr.com/photos/andreasfery/",
        "https://www.flickr.com/groups/flickrfriday/",
    ] {
        let err = flickr_live_resolve(url_str, &cfg).await.unwrap_err();
        assert_eq!(
            err.category,
            savor_domain::errors::ErrorCategory::Unsupported,
            "{url_str}: {err}"
        );
    }
}

/// Cookies INVENTADOS do Flickr (e de outro site). O Flickr abre a página anônima
/// (`signedIn: false`); o Savor avisa (`cookies_expired_warning`) e baixa o mesmo arquivo. Nenhum
/// valor de cookie vai para o recurso, o plano, o plano redigido ou o SQLite (e `-wal`/`-shm`).
#[tokio::test]
#[ignore = "acessa o Flickr real"]
async fn flickr_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("flickr_fake_cookies.txt");
    let fake_session = "inventado_flickr_cookie_session_s0291_nao_vazar";
    let fake_acc = "inventado_flickr_cookie_accid_s0291_nao_vazar";
    let fake_other = "inventado_outro_site_s0291_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .flickr.com\tTRUE\t/\tTRUE\t1893456000\tcookie_session\t{fake_session}\n\
             .flickr.com\tTRUE\t/\tTRUE\t1893456000\tcookie_accid\t{fake_acc}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let secrets = [fake_session, fake_acc, fake_other];

    let resource = flickr_live_resolve(FLICKR_PHOTO_URL, &cfg).await.unwrap();
    assert!(
        resource
            .extra_metadata
            .get("cookies_expired_warning")
            .and_then(|v| v.as_str())
            .is_some(),
        "sessão inventada recusada: precisa do aviso de cookie vencido"
    );
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    let resource_json = serde_json::to_string(&resource).unwrap();
    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let bytes = run_pinterest_live_download(&resource, cfg).await;
    assert_eq!(
        sha256_hex(&bytes),
        FLICKR_PHOTO_SHA256,
        "o mesmo arquivo da prova"
    );

    let mut leaks = 0usize;
    for secret in secrets {
        leaks += usize::from(resource_json.contains(secret));
        leaks += usize::from(plan_json.contains(secret));
        leaks += usize::from(redacted_json.contains(secret));
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                leaks += usize::from(String::from_utf8_lossy(&raw).contains(secret));
            }
        }
    }
    assert_eq!(
        leaks, 0,
        "valor de cookie encontrado em recurso/plano/SQLite"
    );
}

// ============================================================================
// Imgur (S0294) — testes ao vivo
// ============================================================================
//
// Itens públicos do Imgur, sem login, sem cookie, sem Client-ID e com `User-Agent: Savor/1.0`
// (páginas públicas e o embed público do álbum). Executável via:
// cargo test --workspace --locked -- --ignored imgur

const IMGUR_PROOF_URL: &str = "https://imgur.com/A61SaA1";

async fn imgur_live_resolve(
    url_str: &str,
    cfg: &Config,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, cfg).await
}

/// Imagem: o arquivo original (JPEG 5120x2560), não o recorte de 600x315 do Facebook.
#[tokio::test]
#[ignore = "acessa o Imgur real"]
async fn imgur_live_image_original_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = imgur_live_resolve("https://imgur.com/2ixBxKK", &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Image);
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "não é JPEG");
    let (w, h, _, _) = probe_bytes(&bytes, "imgur.jpg");
    assert_eq!((w, h), (5120, 2560), "Esperado o original 5120x2560");
    assert_eq!(
        sha256_hex(&bytes),
        "edeca6a969747538f780dfcfe91544d272775c001831524b004d2f066ae68745",
        "o mesmo arquivo da prova"
    );
}

/// GIF: sai o MP4 H.264 916x390 que o Imgur serve para o GIF (sem som na origem).
#[tokio::test]
#[ignore = "acessa o Imgur real"]
async fn imgur_live_gif_as_mp4_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = imgur_live_resolve(IMGUR_PROOF_URL, &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), "A61SaA1");
    assert!(
        res.formats.iter().any(|f| f.ext == "gif"),
        "GIF original listado"
    );
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.len() >= 12 && &bytes[4..8] == b"ftyp", "não é MP4");
    let (w, h, vcodec, acodec) = probe_bytes(&bytes, "imgur.mp4");
    assert_eq!((w, h), (916, 390));
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec, None, "o GIF não tem som");
    assert_eq!(
        sha256_hex(&bytes),
        "d1d3c0b9be9ce95768a130b56bbef34f1864b1b02e3cb4ce9e10fb2fdb653f83",
        "o mesmo arquivo da prova"
    );
}

/// Post da galeria com 3 vídeos com som: galeria na ordem do autor; o 1º baixa em 854x854 + AAC.
#[tokio::test]
#[ignore = "acessa o Imgur real"]
async fn imgur_live_gallery_post_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = imgur_live_resolve("https://imgur.com/t/unmuted/6lAn9VQ", &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Gallery);
    let ids: Vec<&str> = res
        .children
        .iter()
        .map(|c| c.identity.content_id.as_str())
        .collect();
    assert_eq!(ids, vec!["3inf5ZW", "ejQsvLp", "3WRggtZ"], "ordem do autor");
    let bytes = run_pinterest_live_download(&res.children[0], config(&dir)).await;
    let (w, h, vcodec, acodec) = probe_bytes(&bytes, "imgur.mp4");
    assert_eq!((w, h), (854, 854));
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"));
    assert_eq!(
        sha256_hex(&bytes),
        "9eed4138e627bd181e3aa68cd0221966cfede25a3ce2e7c9063891cb7eda9668"
    );
}

/// Álbum pelo embed público: 2 GIFs viram MP4 (regra do próprio embed); 12 imagens na ordem.
#[tokio::test]
#[ignore = "acessa o Imgur real"]
async fn imgur_live_album_embed_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = imgur_live_resolve("https://imgur.com/a/iX265HX", &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Gallery);
    assert_eq!(res.title, "enen-no-shouboutai");
    let ids: Vec<&str> = res
        .children
        .iter()
        .map(|c| c.identity.content_id.as_str())
        .collect();
    assert_eq!(ids, vec!["Aa2IZ5m", "TO52EIJ"]);
    let bytes = run_pinterest_live_download(&res.children[0], config(&dir)).await;
    let (w, h, vcodec, _) = probe_bytes(&bytes, "imgur.mp4");
    assert_eq!((w, h, vcodec.as_str()), (640, 360, "h264"));
    assert_eq!(
        sha256_hex(&bytes),
        "5ce5ac38b578b94b4349bf461b66aeed0d98c6fface9997d420a03d655f06d94"
    );

    let res = imgur_live_resolve("https://imgur.com/a/j6Orj", &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.children.len(), 12);
    assert_eq!(res.children[0].identity.content_id.as_str(), "2ixBxKK");
    assert!(res
        .children
        .iter()
        .all(|c| c.kind == savor_domain::media::MediaKind::Image));
}

/// Recusas: perfil e tag (código 2, sem rede); item, álbum e galeria inexistentes ("não encontrado").
#[tokio::test]
#[ignore = "acessa o Imgur real"]
async fn imgur_live_refused_routes_and_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    for url_str in ["https://imgur.com/user/imgur", "https://imgur.com/t/funny"] {
        let err = imgur_live_resolve(url_str, &cfg).await.unwrap_err();
        assert_eq!(
            err.category,
            savor_domain::errors::ErrorCategory::Unsupported,
            "{url_str}: {err}"
        );
    }
    for url_str in [
        "https://imgur.com/zzzzzzz",
        "https://imgur.com/a/zzzzzzz",
        "https://imgur.com/gallery/zzzzzzz",
    ] {
        let err = imgur_live_resolve(url_str, &cfg).await.unwrap_err();
        assert_eq!(err.category, savor_domain::errors::ErrorCategory::Extract);
        assert!(
            err.to_string().contains("não encontrado"),
            "{url_str}: {err}"
        );
    }
}

/// Cookies INVENTADOS do Imgur (e de outro site). Medido: o Imgur devolve a mesma página
/// pública, sem recusa, então não há aviso. O arquivo é o mesmo, e nenhum valor de cookie vai
/// para o recurso, o plano, o plano redigido ou o SQLite (e `-wal`/`-shm`).
#[tokio::test]
#[ignore = "acessa o Imgur real"]
async fn imgur_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("imgur_fake_cookies.txt");
    let fake_token = "inventado_imgur_accesstoken_s0294_nao_vazar";
    let fake_session = "inventado_imgur_session_s0294_nao_vazar";
    let fake_other = "inventado_outro_site_s0294_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .imgur.com\tTRUE\t/\tTRUE\t1893456000\taccesstoken\t{fake_token}\n\
             .imgur.com\tTRUE\t/\tTRUE\t1893456000\tIMGURSESSION\t{fake_session}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let secrets = [fake_token, fake_session, fake_other];

    let resource = imgur_live_resolve(IMGUR_PROOF_URL, &cfg).await.unwrap();
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    let resource_json = serde_json::to_string(&resource).unwrap();
    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let bytes = run_pinterest_live_download(&resource, cfg).await;
    assert_eq!(
        sha256_hex(&bytes),
        "d1d3c0b9be9ce95768a130b56bbef34f1864b1b02e3cb4ce9e10fb2fdb653f83",
        "o mesmo arquivo da prova"
    );

    let mut leaks = 0usize;
    for secret in secrets {
        leaks += usize::from(resource_json.contains(secret));
        leaks += usize::from(plan_json.contains(secret));
        leaks += usize::from(redacted_json.contains(secret));
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                leaks += usize::from(String::from_utf8_lossy(&raw).contains(secret));
            }
        }
    }
    assert_eq!(
        leaks, 0,
        "valor de cookie encontrado em recurso/plano/SQLite"
    );
}

/// Links do CDN pelo `resolve_resource`: `i.imgur.com` vai para o extrator do Imgur (não para o
/// `direct_url`). Imagem que existe sai no original; `.gifv` (uma página HTML no CDN) sai como
/// MP4; imagem apagada (o CDN manda para `removed.png`) dá "não encontrado" (código 6).
#[tokio::test]
#[ignore = "acessa o Imgur real"]
async fn imgur_live_cdn_links_go_through_the_extractor() {
    let dir = tempfile::tempdir().unwrap();
    let res = imgur_live_resolve("https://i.imgur.com/2ixBxKK.jpg", &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.identity.extractor_id.as_str(), "imgur");
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert_eq!(
        sha256_hex(&bytes),
        "edeca6a969747538f780dfcfe91544d272775c001831524b004d2f066ae68745",
        "o original"
    );

    let res = imgur_live_resolve("https://i.imgur.com/A61SaA1.gifv", &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.identity.extractor_id.as_str(), "imgur");
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert_eq!(
        sha256_hex(&bytes),
        "d1d3c0b9be9ce95768a130b56bbef34f1864b1b02e3cb4ce9e10fb2fdb653f83",
        "o MP4, não a página HTML do .gifv"
    );

    let err = imgur_live_resolve("https://i.imgur.com/zzzzzzz.jpg", &config(&dir))
        .await
        .unwrap_err();
    assert_eq!(err.category, savor_domain::errors::ErrorCategory::Extract);
    assert!(err.to_string().contains("não encontrado"), "{err}");
}

// ============================================================================
// Giphy (S0318) — testes ao vivo
// ============================================================================
//
// Itens públicos do Giphy, sem login, sem cookie, sem api_key e com `User-Agent: Savor/1.0`
// (só a página pública do item). Executável via:
// cargo test --workspace --locked -- --ignored giphy

const GIPHY_PROOF_URL: &str =
    "https://giphy.com/gifs/tvland-tv-land-betty-white-hot-in-cleveland-zIopIEcaYlfRm";
/// SHA-256 do `source.gif` (490x245) baixado direto do CDN em 01/12/2026.
const GIPHY_PROOF_SHA256: &str = "4d6e35d24cb1479855aaf3c455117a9e5723636b8ef5c1844842303122b61808";

async fn giphy_live_resolve(
    url_str: &str,
    cfg: &Config,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, cfg).await
}

/// GIF: sai o arquivo enviado pelo autor (`source.gif` 490x245), não o `giphy.gif` 480x240.
#[tokio::test]
#[ignore = "acessa o Giphy real"]
async fn giphy_live_gif_source_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = giphy_live_resolve(GIPHY_PROOF_URL, &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.identity.extractor_id.as_str(), "giphy");
    assert_eq!(res.identity.content_id.as_str(), "zIopIEcaYlfRm");
    assert!(res.formats.iter().any(|f| f.format_id == "original-mp4"));
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.starts_with(b"GIF8"), "não é GIF");
    let (w, h, vcodec, _) = probe_bytes(&bytes, "giphy.gif");
    assert_eq!((w, h, vcodec.as_str()), (490, 245, "gif"));
    assert_eq!(bytes.len(), 991_169);
    assert_eq!(
        sha256_hex(&bytes),
        GIPHY_PROOF_SHA256,
        "o mesmo arquivo do CDN"
    );
}

/// Sticker: o `source.gif` 618x618 (GIF mantém a transparência que o MP4 perderia).
#[tokio::test]
#[ignore = "acessa o Giphy real"]
async fn giphy_live_sticker_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = giphy_live_resolve(
        "https://giphy.com/stickers/1kh0QjVwEX3KMvtwwP",
        &config(&dir),
    )
    .await
    .unwrap();
    assert_eq!(res.extra_metadata["giphy_type"], "sticker");
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    let (w, h, vcodec, _) = probe_bytes(&bytes, "sticker.gif");
    assert_eq!((w, h, vcodec.as_str()), (618, 618, "gif"));
    assert_eq!(
        sha256_hex(&bytes),
        "8eb7d8c5ee760e0217f47885847caafbc8f70de8bbaffc2f108cbfa70fd35534"
    );
}

/// Clipe ("GIF com som"): o `source.mp4` 1080x1080 H.264 + AAC enviado pelo autor.
#[tokio::test]
#[ignore = "acessa o Giphy real"]
async fn giphy_live_clip_with_sound_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = giphy_live_resolve(
        "https://giphy.com/clips/bobs-burgers-bob-bobs-burgers-belcher-QA7JVgKrT5x4NGl8z3",
        &config(&dir),
    )
    .await
    .unwrap();
    assert_eq!(res.extra_metadata["giphy_type"], "clip");
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.len() >= 12 && &bytes[4..8] == b"ftyp", "não é MP4");
    let (w, h, vcodec, acodec) = probe_bytes(&bytes, "clip.mp4");
    assert_eq!((w, h), (1080, 1080));
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"), "clipe com som");
    assert_eq!(
        sha256_hex(&bytes),
        "4ff8791bcbb8aad299b91488d26e41c5f2fdf4e689a5ab42baf841af96f0d4a5"
    );
}

/// Link curto `gph.is` e embed levam ao mesmo item.
#[tokio::test]
#[ignore = "acessa o Giphy real"]
async fn giphy_live_short_link_and_embed() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    for (url_str, id) in [
        ("http://gph.is/1MHIFSh", "zIopIEcaYlfRm"),
        ("https://gph.is/g/EBOwWQK", "QA7JVgKrT5x4NGl8z3"),
        ("https://giphy.com/embed/zIopIEcaYlfRm", "zIopIEcaYlfRm"),
        (
            "https://giphy.com/embed/QA7JVgKrT5x4NGl8z3/video",
            "QA7JVgKrT5x4NGl8z3",
        ),
    ] {
        let res = giphy_live_resolve(url_str, &cfg).await.unwrap();
        assert_eq!(res.identity.extractor_id.as_str(), "giphy", "{url_str}");
        assert_eq!(res.identity.content_id.as_str(), id, "{url_str}");
    }
}

/// Link direto do CDN com extensão: fica com o `direct_url` (medido: com `Accept: */*` o CDN
/// entrega o arquivo) e baixa exatamente a versão colada (`giphy.gif` 480x240).
#[tokio::test]
#[ignore = "acessa o Giphy real"]
async fn giphy_live_cdn_link_uses_direct_url() {
    let dir = tempfile::tempdir().unwrap();
    let res = giphy_live_resolve(
        "https://media.giphy.com/media/zIopIEcaYlfRm/giphy.gif",
        &config(&dir),
    )
    .await
    .unwrap();
    assert_eq!(res.identity.extractor_id.as_str(), "direct_url");
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.starts_with(b"GIF8"), "o arquivo, não uma página HTML");
    let (w, h, _, _) = probe_bytes(&bytes, "cdn.gif");
    assert_eq!((w, h), (480, 240));
    assert_eq!(
        sha256_hex(&bytes),
        "e308ceaa4277877d8a354db5025c18ce9da13568971f6aafd68845aa3245005c"
    );
}

/// Recusas: perfil, canal, busca, explorar (código 2, sem rede); item inexistente (404).
#[tokio::test]
#[ignore = "acessa o Giphy real"]
async fn giphy_live_refused_routes_and_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    for url_str in [
        "https://giphy.com/tvlandclassic",
        "https://giphy.com/channel/tvlandclassic",
        "https://giphy.com/search/cat",
        "https://giphy.com/explore/from-clips",
    ] {
        let err = giphy_live_resolve(url_str, &cfg).await.unwrap_err();
        assert_eq!(
            err.category,
            savor_domain::errors::ErrorCategory::Unsupported,
            "{url_str}: {err}"
        );
    }
    let err = giphy_live_resolve("https://giphy.com/gifs/ZZZZZZZZZZZZZZZZZZ", &cfg)
        .await
        .unwrap_err();
    assert_eq!(err.category, savor_domain::errors::ErrorCategory::Extract);
    assert!(err.to_string().contains("não encontrado"), "{err}");
}

/// Cookies INVENTADOS do Giphy (e de outro site). Medido: o Giphy devolve a mesma página
/// pública, sem recusa, então não há aviso. O arquivo é o mesmo, e nenhum valor de cookie vai
/// para o recurso, o plano, o plano redigido ou o SQLite (e `-wal`/`-shm`).
#[tokio::test]
#[ignore = "acessa o Giphy real"]
async fn giphy_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("giphy_fake_cookies.txt");
    let fake_session = "inventado_giphy_session_s0318_nao_vazar";
    let fake_token = "inventado_giphy_token_s0318_nao_vazar";
    let fake_other = "inventado_outro_site_s0318_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .giphy.com\tTRUE\t/\tTRUE\t1893456000\tgiphy_session\t{fake_session}\n\
             .giphy.com\tTRUE\t/\tTRUE\t1893456000\tauth_token\t{fake_token}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let secrets = [fake_session, fake_token, fake_other];

    let resource = giphy_live_resolve(GIPHY_PROOF_URL, &cfg).await.unwrap();
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    assert!(resource
        .extra_metadata
        .get("cookies_expired_warning")
        .is_none());
    let resource_json = serde_json::to_string(&resource).unwrap();
    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let bytes = run_pinterest_live_download(&resource, cfg).await;
    assert_eq!(
        sha256_hex(&bytes),
        GIPHY_PROOF_SHA256,
        "o mesmo arquivo da prova"
    );

    let mut leaks = 0usize;
    for secret in secrets {
        leaks += usize::from(resource_json.contains(secret));
        leaks += usize::from(plan_json.contains(secret));
        leaks += usize::from(redacted_json.contains(secret));
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                leaks += usize::from(String::from_utf8_lossy(&raw).contains(secret));
            }
        }
    }
    assert_eq!(
        leaks, 0,
        "valor de cookie encontrado em recurso/plano/SQLite"
    );
}

// ============================================================================
// Tumblr (S0324) — testes ao vivo
// ============================================================================
//
// Posts públicos do Tumblr, sem login, sem cookie, sem a API e sem chave, com
// `User-Agent: Savor/1.0` (só a página canônica `www.tumblr.com/<blog>/<id>`). Executável via:
// cargo test --workspace --locked -- --ignored tumblr

const TUMBLR_PROOF_URL: &str = "https://www.tumblr.com/maskofthedragon/626907179849564160";

async fn tumblr_live_resolve(
    url_str: &str,
    cfg: &Config,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, cfg).await
}

/// Vídeo pelo endereço do blog (`<blog>.tumblr.com/post/<id>`, que tem desafio anti-robô): o
/// Savor lê a página canônica em `www.tumblr.com` e baixa o MP4 H.264 1280x720 com AAC.
#[tokio::test]
#[ignore = "acessa o Tumblr real"]
async fn tumblr_live_video_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = tumblr_live_resolve(
        "https://maskofthedragon.tumblr.com/post/626907179849564160",
        &config(&dir),
    )
    .await
    .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Video);
    assert_eq!(res.canonical_url.as_str(), TUMBLR_PROOF_URL);
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.len() >= 12 && &bytes[4..8] == b"ftyp", "não é MP4");
    let (w, h, vcodec, acodec) = probe_bytes(&bytes, "tumblr.mp4");
    assert_eq!((w, h), (1280, 720));
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"), "com som");
    assert_eq!(
        sha256_hex(&bytes),
        "ae58a62d37c36c4129eb00e6186c098cbd174a4f9b6399510e89dba11b23ff75",
        "o mesmo arquivo do CDN"
    );
}

/// Imagem: a maior variante que a página lista (JPEG 2048x2048).
#[tokio::test]
#[ignore = "acessa o Tumblr real"]
async fn tumblr_live_image_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = tumblr_live_resolve(
        "https://www.tumblr.com/nasa/828471464226406400",
        &config(&dir),
    )
    .await
    .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Image);
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "não é JPEG");
    let (w, h, _, _) = probe_bytes(&bytes, "tumblr.jpg");
    assert_eq!((w, h), (2048, 2048));
    assert_eq!(
        sha256_hex(&bytes),
        "ad32a49a33513460274323351708fb35a9efe7999e663c571dc76dec550e2f0e"
    );
}

/// Post com vídeo, GIF e foto: galeria na ordem do post; o vídeo sai em 2200x720.
#[tokio::test]
#[ignore = "acessa o Tumblr real"]
async fn tumblr_live_mixed_gallery_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = tumblr_live_resolve(
        "https://www.tumblr.com/nasa/830641383076446208",
        &config(&dir),
    )
    .await
    .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Gallery);
    let kinds: Vec<savor_domain::media::MediaKind> =
        res.children.iter().map(|c| c.kind.clone()).collect();
    assert_eq!(
        kinds,
        vec![
            savor_domain::media::MediaKind::Video,
            savor_domain::media::MediaKind::Image,
            savor_domain::media::MediaKind::Image
        ]
    );
    let bytes = run_pinterest_live_download(&res.children[0], config(&dir)).await;
    let (w, h, vcodec, _) = probe_bytes(&bytes, "tumblr.mp4");
    assert_eq!((w, h, vcodec.as_str()), (2200, 720, "h264"));
    assert_eq!(
        sha256_hex(&bytes),
        "99105a492ac8623187b8262d3d3d6d5c2f499f50e261d79388567b414cce34e9"
    );
}

/// Reblog: as 4 imagens vêm do post original (`trail`), na ordem; `.pnj` sai como JPEG.
#[tokio::test]
#[ignore = "acessa o Tumblr real"]
async fn tumblr_live_reblog_gallery_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = tumblr_live_resolve(
        "https://www.tumblr.com/staff/818408523445731328",
        &config(&dir),
    )
    .await
    .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Gallery);
    assert_eq!(res.children.len(), 4);
    assert_eq!(res.extra_metadata["is_reblog"], true);
    let bytes = run_pinterest_live_download(&res.children[0], config(&dir)).await;
    assert!(
        bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        "o CDN entrega .pnj como JPEG"
    );
    let (w, h, _, _) = probe_bytes(&bytes, "tumblr.jpg");
    assert_eq!((w, h), (1030, 1506));
    assert_eq!(
        sha256_hex(&bytes),
        "66b35c964986fa4fa5083766d5e01da10154f322670c9dfc07c604e5ac8a3581"
    );
}

/// Recusas: blog, tag e busca (código 2, sem rede); vídeo só do YouTube (código 2, com o
/// endereço do YouTube); post inexistente e blog inexistente ("não encontrado"); blog só com
/// conta (código 4).
#[tokio::test]
#[ignore = "acessa o Tumblr real"]
async fn tumblr_live_refused_routes_and_not_found() {
    use savor_domain::errors::ErrorCategory;
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    for url_str in [
        "https://www.tumblr.com/nasa",
        "https://www.tumblr.com/tagged/space",
        "https://www.tumblr.com/search/space",
    ] {
        let err = tumblr_live_resolve(url_str, &cfg).await.unwrap_err();
        assert_eq!(err.category, ErrorCategory::Unsupported, "{url_str}: {err}");
    }
    let err = tumblr_live_resolve("https://www.tumblr.com/nasa/828110959105245184", &cfg)
        .await
        .unwrap_err();
    assert_eq!(err.category, ErrorCategory::Unsupported);
    assert!(err.to_string().contains("youtube.com"), "{err}");
    for url_str in [
        "https://www.tumblr.com/nasa/1",
        "https://www.tumblr.com/thisblogdoesnotexist-zz9q/828471464226406400",
    ] {
        let err = tumblr_live_resolve(url_str, &cfg).await.unwrap_err();
        assert_eq!(err.category, ErrorCategory::Extract, "{url_str}");
        assert!(
            err.to_string().contains("não encontrado"),
            "{url_str}: {err}"
        );
    }
    let err = tumblr_live_resolve("https://www.tumblr.com/bartlebyshop/180294460076", &cfg)
        .await
        .unwrap_err();
    assert_eq!(err.category, ErrorCategory::Auth, "{err}");
}

/// Cookies INVENTADOS do Tumblr (e de outro site). Medido: a página pública volta com
/// `isLoggedIn: false`, então o recurso sai com o aviso `cookies_expired_warning`. O arquivo é o
/// mesmo, e nenhum valor de cookie vai para o recurso, o plano, o plano redigido ou o SQLite.
#[tokio::test]
#[ignore = "acessa o Tumblr real"]
async fn tumblr_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("tumblr_fake_cookies.txt");
    let fake_sid = "inventado_tumblr_sid_s0324_nao_vazar";
    let fake_pfg = "inventado_tumblr_pfg_s0324_nao_vazar";
    let fake_other = "inventado_outro_site_s0324_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .tumblr.com\tTRUE\t/\tTRUE\t1893456000\tsid\t{fake_sid}\n\
             .tumblr.com\tTRUE\t/\tTRUE\t1893456000\tpfg\t{fake_pfg}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let secrets = [fake_sid, fake_pfg, fake_other];

    let resource = tumblr_live_resolve(TUMBLR_PROOF_URL, &cfg).await.unwrap();
    assert!(
        resource.extra_metadata["cookies_expired_warning"].is_string(),
        "sessão inventada → aviso"
    );
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    let resource_json = serde_json::to_string(&resource).unwrap();
    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let bytes = run_pinterest_live_download(&resource, cfg).await;
    assert_eq!(
        sha256_hex(&bytes),
        "ae58a62d37c36c4129eb00e6186c098cbd174a4f9b6399510e89dba11b23ff75",
        "o mesmo arquivo da prova"
    );

    let mut leaks = 0usize;
    for secret in secrets {
        leaks += usize::from(resource_json.contains(secret));
        leaks += usize::from(plan_json.contains(secret));
        leaks += usize::from(redacted_json.contains(secret));
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                leaks += usize::from(String::from_utf8_lossy(&raw).contains(secret));
            }
        }
    }
    assert_eq!(
        leaks, 0,
        "valor de cookie encontrado em recurso/plano/SQLite"
    );
}

// ============================================================================
// Dropbox-publico (S0465) — testes ao vivo
// ============================================================================
//
// Links públicos de arquivo que já estavam na internet (o vídeo é o de teste do próprio yt-dlp),
// sem login, sem cookie, sem API e com `User-Agent: Savor/1.0`. Executável via:
// cargo test --workspace --locked -- --ignored dropbox

const DROPBOX_PROOF_URL: &str = "https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/youtube-dl-test-video-BaW_jenozKc.mp4?rlkey=zae0yts5dh5e6hh4jduo25w7v&dl=0";
const DROPBOX_VIDEO_SHA256: &str =
    "3032fddf3508d3dd54309b4c17545adf9645e2c0a7f7f2c9d64a4e066f5244b4";

async fn dropbox_live_resolve(
    url_str: &str,
    cfg: &Config,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, cfg).await
}

/// Vídeo: o arquivo original byte a byte (MP4 H.264 1280x720 + AAC, 1.601.434 bytes), o mesmo
/// que o juiz `yt-dlp -f original` baixou.
#[tokio::test]
#[ignore = "acessa o Dropbox real"]
async fn dropbox_live_video_original_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = dropbox_live_resolve(DROPBOX_PROOF_URL, &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.identity.extractor_id.as_str(), "dropbox_publico");
    assert_eq!(res.kind, savor_domain::media::MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), "cttkzvl75vuqwn2o5ctx0");
    assert_eq!(
        res.formats[0].byte_count.map(u64::from),
        Some(1_601_434),
        "tamanho lido do Content-Range"
    );
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert_eq!(bytes.len(), 1_601_434);
    let (w, h, vcodec, acodec) = probe_bytes(&bytes, "dropbox.mp4");
    assert_eq!((w, h), (1280, 720));
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"));
    assert_eq!(
        sha256_hex(&bytes),
        DROPBOX_VIDEO_SHA256,
        "o mesmo arquivo da prova"
    );
}

/// Link antigo `/s/<id>/<nome>` (302 para o `/scl/fi/`) e link sem o nome do arquivo: o mesmo
/// arquivo.
#[tokio::test]
#[ignore = "acessa o Dropbox real"]
async fn dropbox_live_legacy_and_short_links_download() {
    for url_str in [
        "https://www.dropbox.com/s/nelirfsxnmcfbfh/youtube-dl%20test%20video%20%27%C3%A4%22BaW_jenozKc.mp4?dl=0",
        "https://www.dropbox.com/s/nelirfsxnmcfbfh",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let res = dropbox_live_resolve(url_str, &config(&dir)).await.unwrap();
        assert_eq!(res.identity.extractor_id.as_str(), "dropbox_publico");
        assert_eq!(res.identity.content_id.as_str(), "cttkzvl75vuqwn2o5ctx0");
        let bytes = run_pinterest_live_download(&res, config(&dir)).await;
        assert_eq!(sha256_hex(&bytes), DROPBOX_VIDEO_SHA256, "{url_str}");
    }
}

/// Áudio (MP3 64 kbps, 1.012.612 bytes) e imagem (JPEG 1200x164, 48.061 bytes, link com `st`).
#[tokio::test]
#[ignore = "acessa o Dropbox real"]
async fn dropbox_live_audio_and_image_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = dropbox_live_resolve(
        "https://www.dropbox.com/scl/fi/pq2ocwtkt950yxvgzbkxv/introduction.mp3?rlkey=6naw9lptsojpecigsmka33je2&dl=0",
        &config(&dir),
    )
    .await
    .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Audio);
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert_eq!(bytes.len(), 1_012_612);
    assert_eq!(
        sha256_hex(&bytes),
        "358a979419c8aca055d7221e5ef3b958003e8347d395c626ac9a1460e7683135"
    );

    let res = dropbox_live_resolve(
        "https://www.dropbox.com/scl/fi/fiv13iwlppctow3ocjppy/settings_GoProLabs.JPG?rlkey=76fbpjrr68iau1sbsm6czf334&st=4fuixxwq&dl=0",
        &config(&dir),
    )
    .await
    .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Image);
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "não é JPEG");
    let (w, h, _, _) = probe_bytes(&bytes, "dropbox.jpg");
    assert_eq!((w, h), (1200, 164));
    assert_eq!(
        sha256_hex(&bytes),
        "dad2a47c44da87ece2c28d9b2c571eb48f2f4da28fcd6246aea4404bd68e7d96"
    );
}

/// Erros reais: apagado, vencido e inválido (código 6), senha e link sem `rlkey` (código 4),
/// pasta (código 2, sem rede).
#[tokio::test]
#[ignore = "acessa o Dropbox real"]
async fn dropbox_live_errors_are_typed() {
    use savor_domain::errors::ErrorCategory;
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    for (url_str, category, needle) in [
        (
            "https://www.dropbox.com/scl/fi/t5wihrpqm7rntkbjic2z3/video_02.mp4?rlkey=phxn6l4bojpmlr3hjeqi87np4&dl=0",
            ErrorCategory::Extract,
            "apagou",
        ),
        (
            "https://www.dropbox.com/s/nzbjbn9dzeu3yp7/Dom%C3%ADnguez%20Delm%C3%A1s%20et%20al_Dendro%20and%20Palaeography%20coffins.mp4?dl=0",
            ErrorCategory::Extract,
            "venceu",
        ),
        (
            "https://www.dropbox.com/scl/fi/zzzzzzzzzzzzzzzzzzzzz/naoexiste.mp4?rlkey=zzzzzzzzzzzzzzzzzzzzzzzzz&dl=0",
            ErrorCategory::Extract,
            "inválido",
        ),
        (
            "https://www.dropbox.com/scl/fi/sdqpval8kwoj4w9m4w8wj/Lecture-1.mp4?rlkey=1qal1e8r7j7qpu16hyiyun69y&dl=0",
            ErrorCategory::Auth,
            "senha",
        ),
        (
            "https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/youtube-dl-test-video-BaW_jenozKc.mp4?dl=0",
            ErrorCategory::Auth,
            "pediu login",
        ),
        (
            "https://www.dropbox.com/scl/fo/zjfqse5txqfd7twa8iewj/AOfZzSYWUSKle2HD7XF7kzQ/A-BEAT%20C.mp4?rlkey=6tg3jkp4tv6a5vt58a6dag0mm&dl=0",
            ErrorCategory::Unsupported,
            "Pasta",
        ),
    ] {
        let err = dropbox_live_resolve(url_str, &cfg).await.unwrap_err();
        assert_eq!(err.category, category, "{url_str}: {err}");
        assert!(err.to_string().contains(needle), "{url_str}: {err}");
    }
}

/// Cookies INVENTADOS do Dropbox (e de outro site). Medido: o Dropbox devolve a mesma página
/// pública, sem recusa, então não há aviso. O arquivo é o mesmo, e nenhum valor de cookie vai
/// para o recurso, o plano, o plano redigido ou o SQLite (e `-wal`/`-shm`).
#[tokio::test]
#[ignore = "acessa o Dropbox real"]
async fn dropbox_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("dropbox_fake_cookies.txt");
    let fake_t = "inventado_dropbox_t_s0465_nao_vazar";
    let fake_jar = "inventado_dropbox_jar_s0465_nao_vazar";
    let fake_cdn = "inventado_dropbox_cdn_s0465_nao_vazar";
    let fake_other = "inventado_outro_site_s0465_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .dropbox.com\tTRUE\t/\tTRUE\t1893456000\tt\t{fake_t}\n\
             .dropbox.com\tTRUE\t/\tTRUE\t1893456000\tjar\t{fake_jar}\n\
             .dropboxusercontent.com\tTRUE\t/\tTRUE\t1893456000\tcdn\t{fake_cdn}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let secrets = [fake_t, fake_jar, fake_cdn, fake_other];

    let resource = dropbox_live_resolve(DROPBOX_PROOF_URL, &cfg).await.unwrap();
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    assert!(resource
        .extra_metadata
        .get("cookies_expired_warning")
        .is_none());
    let resource_json = serde_json::to_string(&resource).unwrap();
    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let bytes = run_pinterest_live_download(&resource, cfg).await;
    assert_eq!(
        sha256_hex(&bytes),
        DROPBOX_VIDEO_SHA256,
        "o mesmo arquivo da prova"
    );

    let mut leaks = 0usize;
    for secret in secrets {
        leaks += usize::from(resource_json.contains(secret));
        leaks += usize::from(plan_json.contains(secret));
        leaks += usize::from(redacted_json.contains(secret));
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                leaks += usize::from(String::from_utf8_lossy(&raw).contains(secret));
            }
        }
    }
    assert_eq!(
        leaks, 0,
        "valor de cookie encontrado em recurso/plano/SQLite"
    );
}

// ============================================================================
// Google-Drive-publico (S0462) — testes ao vivo
// ============================================================================
//
// Arquivos públicos que já estavam na internet (o vídeo é o de teste do próprio yt-dlp, o áudio
// é o exemplo da documentação da AssemblyAI, a imagem e o PDF são exemplos do pacote googledrive
// do R), sem login, sem cookie, sem API, sem chave e com `User-Agent: Savor/1.0`. Executável via:
// cargo test --workspace --locked -- --ignored google_drive

const GOOGLE_DRIVE_AUDIO_URL: &str =
    "https://drive.google.com/file/d/1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S/view";
const GOOGLE_DRIVE_AUDIO_SHA256: &str =
    "37d851f5525c4b54b3c565f46fa47105f5c9533deed15eb7e6874f31b340659b";

async fn google_drive_live_resolve(
    url_str: &str,
    cfg: &Config,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, cfg).await
}

/// Áudio: o arquivo original byte a byte (MP3 128 kbps, 2.353.876 bytes), o mesmo que o juiz
/// `yt-dlp -f source` baixou.
#[tokio::test]
#[ignore = "acessa o Google Drive real"]
async fn google_drive_live_audio_original_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = google_drive_live_resolve(GOOGLE_DRIVE_AUDIO_URL, &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.identity.extractor_id.as_str(), "google_drive_publico");
    assert_eq!(res.kind, savor_domain::media::MediaKind::Audio);
    assert_eq!(
        res.identity.content_id.as_str(),
        "1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S"
    );
    assert_eq!(res.formats[0].ext, "mp3");
    assert_eq!(res.formats[0].byte_count.map(u64::from), Some(2_353_876));
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert_eq!(bytes.len(), 2_353_876);
    assert_eq!(
        sha256_hex(&bytes),
        GOOGLE_DRIVE_AUDIO_SHA256,
        "o mesmo arquivo da prova"
    );
}

/// Vídeo grande (177 MB): passa pela página de aviso de vírus pelo formulário da própria página.
/// MP4 H.264 1920x1078 + AAC, igual byte a byte ao do juiz.
#[tokio::test]
#[ignore = "acessa o Google Drive real (baixa 177 MB)"]
async fn google_drive_live_large_video_virus_warning_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = google_drive_live_resolve(
        "https://drive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/edit?pli=1",
        &config(&dir),
    )
    .await
    .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Video);
    assert_eq!(res.title, "Big Buck Bunny");
    let url = res.formats[0].url.as_ref().unwrap().as_str().to_string();
    assert!(url.contains("confirm=t"), "endereço do formulário: {url}");
    assert_eq!(res.formats[0].byte_count.map(u64::from), Some(185_972_864));
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert_eq!(bytes.len(), 185_972_864);
    let (w, h, vcodec, acodec) = probe_bytes(&bytes, "google_drive.mp4");
    assert_eq!((w, h), (1920, 1078));
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"));
    assert_eq!(
        sha256_hex(&bytes),
        "d1202dc520e129b0d8ed0dd2094db95bf32be1019e6bb93f6fd2e1fb43ea2fa2"
    );
}

/// Imagem (JPEG 100x76, 15.985 bytes): igual ao arquivo baixado por fora (o juiz yt-dlp falha em
/// imagens: a API dele responde 400).
#[tokio::test]
#[ignore = "acessa o Google Drive real"]
async fn google_drive_live_image_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = google_drive_live_resolve(
        "https://drive.google.com/open?id=1J4v-iyydf1Cad3GjDkGRrynauV9JFOyW",
        &config(&dir),
    )
    .await
    .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Image);
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "não é JPEG");
    let (w, h, _, _) = probe_bytes(&bytes, "google_drive.jpg");
    assert_eq!((w, h), (100, 76));
    assert_eq!(
        sha256_hex(&bytes),
        "7749a641da19f8752a1b5a07586afd1ae03af874c990aa57ef066eab6e844f82"
    );
}

/// As outras formas de link (`open?id=`, `uc?id=`, `docs.google.com/uc`, o link de download do
/// servidor de arquivos) levam ao mesmo arquivo.
#[tokio::test]
#[ignore = "acessa o Google Drive real"]
async fn google_drive_live_link_forms_resolve() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    for url_str in [
        "https://drive.google.com/open?id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S",
        "https://drive.google.com/uc?id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S&export=download",
        "https://docs.google.com/uc?export=download&id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S",
        "https://drive.usercontent.google.com/download?id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S&export=download",
    ] {
        let res = google_drive_live_resolve(url_str, &cfg).await.unwrap();
        assert_eq!(res.identity.extractor_id.as_str(), "google_drive_publico");
        assert_eq!(
            res.identity.content_id.as_str(),
            "1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S",
            "{url_str}"
        );
        assert_eq!(res.formats[0].byte_count.map(u64::from), Some(2_353_876));
    }
}

/// Erros reais: apagado (404, código 6), privado (401, código 4), PDF (código 2 depois da
/// página), pasta e Docs (código 2, sem rede).
#[tokio::test]
#[ignore = "acessa o Google Drive real"]
async fn google_drive_live_errors_are_typed() {
    use savor_domain::errors::ErrorCategory;
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    for (url_str, category, needle) in [
        (
            // Arquivo de teste do yt-dlp que não existe mais.
            "https://drive.google.com/uc?id=1IP0o8dHcQrIHGgVyp0Ofvx2cGfLzyO1x",
            ErrorCategory::Extract,
            "não encontrado",
        ),
        (
            "https://drive.google.com/file/d/12Q4Vd-eN2-rNCBofm0dYQdozMhqTJg34/view",
            ErrorCategory::Auth,
            "pediu login",
        ),
        (
            "https://drive.google.com/file/d/13OQcAo8hkh0Ja5Wxlmi4a8aNvPK7pDkO/view",
            ErrorCategory::Unsupported,
            "não é vídeo, áudio nem imagem",
        ),
        (
            "https://drive.google.com/drive/folders/1dQ4sx0-__Nvg65rxTSgQrl7VyW_FZ9QI",
            ErrorCategory::Unsupported,
            "Pasta",
        ),
        (
            "https://docs.google.com/document/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit",
            ErrorCategory::Unsupported,
            "Documento do Google",
        ),
    ] {
        let err = google_drive_live_resolve(url_str, &cfg).await.unwrap_err();
        assert_eq!(err.category, category, "{url_str}: {err}");
        assert!(err.to_string().contains(needle), "{url_str}: {err}");
    }
}

/// Cookies INVENTADOS do Google (e de outro site). Medido: o Google devolve a mesma página
/// pública, sem recusa, então não há aviso. O arquivo é o mesmo, e nenhum valor de cookie vai
/// para o recurso, o plano, o plano redigido ou o SQLite (e `-wal`/`-shm`).
#[tokio::test]
#[ignore = "acessa o Google Drive real"]
async fn google_drive_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("google_fake_cookies.txt");
    let fake_sid = "inventado_google_sid_s0462_nao_vazar";
    let fake_psid = "inventado_google_psid_s0462_nao_vazar";
    let fake_content = "inventado_google_usercontent_s0462_nao_vazar";
    let fake_other = "inventado_outro_site_s0462_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .google.com\tTRUE\t/\tTRUE\t1893456000\tSID\t{fake_sid}\n\
             .google.com\tTRUE\t/\tTRUE\t1893456000\t__Secure-1PSID\t{fake_psid}\n\
             drive.usercontent.google.com\tFALSE\t/\tTRUE\t1893456000\tAUC\t{fake_content}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let secrets = [fake_sid, fake_psid, fake_content, fake_other];

    let resource = google_drive_live_resolve(GOOGLE_DRIVE_AUDIO_URL, &cfg)
        .await
        .unwrap();
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    assert!(resource
        .extra_metadata
        .get("cookies_expired_warning")
        .is_none());
    let resource_json = serde_json::to_string(&resource).unwrap();
    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let bytes = run_pinterest_live_download(&resource, cfg).await;
    assert_eq!(
        sha256_hex(&bytes),
        GOOGLE_DRIVE_AUDIO_SHA256,
        "o mesmo arquivo da prova"
    );

    let mut leaks = 0usize;
    for secret in secrets {
        leaks += usize::from(resource_json.contains(secret));
        leaks += usize::from(plan_json.contains(secret));
        leaks += usize::from(redacted_json.contains(secret));
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                leaks += usize::from(String::from_utf8_lossy(&raw).contains(secret));
            }
        }
    }
    assert_eq!(
        leaks, 0,
        "valor de cookie encontrado em recurso/plano/SQLite"
    );
}

// ============================================================================
// Telegram-publico (S0363) — testes ao vivo
// ============================================================================
//
// Posts públicos de canais públicos, pela página embed pública `t.me/<canal>/<id>?embed=1`, sem
// conta, sem bot, sem a API do Telegram e com `User-Agent: Savor/1.0`. Executável via:
// cargo test --workspace --locked -- --ignored telegram_publico

const TELEGRAM_PROOF_URL: &str = "https://t.me/europa_press/613";
/// O mesmo arquivo que o juiz `yt-dlp 2026.11.23` baixou (teste do próprio yt-dlp).
const TELEGRAM_VIDEO_SHA256: &str =
    "72fa238c563a61c14bea819a3b46f91bda5ee8216b3606ec63916b4e9afa8522";

async fn telegram_publico_live_resolve(
    url_str: &str,
    cfg: &Config,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, cfg).await
}

/// Vídeo: MP4 H.264 848x480 + AAC, 5.796.200 bytes, SHA-256 igual ao do juiz.
#[tokio::test]
#[ignore = "acessa o Telegram real"]
async fn telegram_publico_live_video_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = telegram_publico_live_resolve(TELEGRAM_PROOF_URL, &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.identity.extractor_id.as_str(), "telegram_publico");
    assert_eq!(res.kind, savor_domain::media::MediaKind::Video);
    assert_eq!(res.identity.content_id.as_str(), "europa_press_613");
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert_eq!(bytes.len(), 5_796_200);
    let (w, h, vcodec, acodec) = probe_bytes(&bytes, "telegram.mp4");
    assert_eq!((w, h), (848, 480));
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"));
    assert_eq!(sha256_hex(&bytes), TELEGRAM_VIDEO_SHA256);
}

/// Foto: o maior tamanho que a versão web oferece (600x800 e 800x800), igual ao CDN direto.
#[tokio::test]
#[ignore = "acessa o Telegram real"]
async fn telegram_publico_live_photo_download() {
    for (url_str, size, sha) in [
        (
            "https://t.me/durov/562",
            (600, 800),
            "c2a3a1ac4f030f06b37f4db9c3810e9878f95f09965be12e93dc7d7a82dde15a",
        ),
        (
            "https://t.me/telegram/452",
            (800, 800),
            "833ec3704da8d556087321a247ac2685799de02c07009d032f12142b4dcf5534",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let res = telegram_publico_live_resolve(url_str, &config(&dir))
            .await
            .unwrap();
        assert_eq!(res.kind, savor_domain::media::MediaKind::Image, "{url_str}");
        let bytes = run_pinterest_live_download(&res, config(&dir)).await;
        assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "não é JPEG");
        let (w, h, _, _) = probe_bytes(&bytes, "telegram.jpg");
        assert_eq!((w, h), size, "{url_str}");
        assert_eq!(sha256_hex(&bytes), sha, "{url_str}");
    }
}

/// Álbum de 10 fotos na ordem do post (`durov/284` a `durov/293`).
#[tokio::test]
#[ignore = "acessa o Telegram real"]
async fn telegram_publico_live_photo_album_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let res = telegram_publico_live_resolve("https://t.me/durov/284", &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Gallery);
    let ids: Vec<String> = res
        .children
        .iter()
        .map(|c| c.identity.content_id.as_str().to_string())
        .collect();
    let expected: Vec<String> = (284..=293).map(|n| format!("durov_{n}")).collect();
    assert_eq!(ids, expected);
    for (idx, sha) in [
        (
            0,
            "d8c2c5e3f898d55a49192493c61faa465ca8807825749110d3567c75f832dee1",
        ),
        (
            2,
            "d94a895ee28abb4a65306fa20ef03cf118d9b4646d7834847ad54aaf518b4e4a",
        ),
    ] {
        let bytes = run_pinterest_live_download(&res.children[idx], config(&dir)).await;
        let (w, h, _, _) = probe_bytes(&bytes, "album.jpg");
        assert_eq!((w, h), (600, 800));
        assert_eq!(sha256_hex(&bytes), sha, "item {}", idx + 1);
    }
}

/// Álbum de 9 vídeos: cada item, na ordem, é o mesmo arquivo que o juiz baixou para aquele id.
#[tokio::test]
#[ignore = "acessa o Telegram real"]
async fn telegram_publico_live_video_album_same_as_judge() {
    let judge = [
        "7604ee6c47ae894ab68208386527abea4435881f012c901fb2a0ec4e03bfa981",
        "6ac51a5e080846bec6618ffc4e26ae9e82b9f73457859e6531abc13e9cc01c59",
        "737790951bda99323216f632b763643712a03340c31899d720eaa2cf50d632dd",
        "6d16c82cf7331320338169692c863dcaffc719b5461cf7bdb3a0dc0810311eff",
        "612a32c98791bdffd3153a6c18f5b4a3bb8f36697d861c2a282bef02097b677c",
        "04d3dc85dc3474fe347a3359e9eab6046a855d3a90b60258d89285dbd2685086",
        "d18ed48c2311fb8d3c67e79d4cc0002e39533a1c84d3554f096970fa7cdf1536",
        "9a728553d9d37796aedc04fc634b2835cd15fb505428d07b5aff3e6a2a1ab95a",
        "9dbd6b22fd5b35b09bcd18f3ae066051eeeb355d8de25d1ec1cabd39c7f92f84",
    ];
    let dir = tempfile::tempdir().unwrap();
    let res = telegram_publico_live_resolve("https://t.me/durov/373", &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.children.len(), 9);
    for (idx, (child, sha)) in res.children.iter().zip(judge).enumerate() {
        assert_eq!(
            child.identity.content_id.as_str(),
            format!("durov_{}", 373 + idx)
        );
        let bytes = run_pinterest_live_download(child, config(&dir)).await;
        assert_eq!(sha256_hex(&bytes), sha, "item {}", idx + 1);
    }
}

/// `?single` traz só aquele item; `telegram.me` e `t.me/s/` vão para o mesmo post.
#[tokio::test]
#[ignore = "acessa o Telegram real"]
async fn telegram_publico_live_single_and_other_hosts() {
    let dir = tempfile::tempdir().unwrap();
    let res = telegram_publico_live_resolve("https://t.me/durov/286?single", &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.kind, savor_domain::media::MediaKind::Image);
    assert_eq!(res.identity.content_id.as_str(), "durov_286");
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert_eq!(
        sha256_hex(&bytes),
        "d94a895ee28abb4a65306fa20ef03cf118d9b4646d7834847ad54aaf518b4e4a"
    );
    for url_str in [
        "https://telegram.me/europa_press/613",
        "https://t.me/s/europa_press/613",
    ] {
        let res = telegram_publico_live_resolve(url_str, &config(&dir))
            .await
            .unwrap();
        assert_eq!(res.identity.content_id.as_str(), "europa_press_613");
    }
}

/// Limite da versão web, erros reais e recusas.
#[tokio::test]
#[ignore = "acessa o Telegram real"]
async fn telegram_publico_live_errors_are_typed() {
    use savor_domain::errors::ErrorCategory;
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    for (url_str, category, needle) in [
        (
            "https://t.me/durov/239",
            ErrorCategory::Extract,
            "Media is too big",
        ),
        (
            "https://t.me/durov/559",
            ErrorCategory::Extract,
            "Please open Telegram",
        ),
        (
            "https://t.me/durov/99999",
            ErrorCategory::Extract,
            "Post not found",
        ),
        (
            "https://t.me/naoexiste_canal_zz9/5",
            ErrorCategory::Extract,
            "not found",
        ),
        (
            "https://t.me/ru_python/2000000",
            ErrorCategory::Unsupported,
            "grupo",
        ),
        (
            "https://t.me/durov/131",
            ErrorCategory::Unsupported,
            "figurinha",
        ),
        (
            "https://t.me/c/1006503122/562",
            ErrorCategory::Auth,
            "privado",
        ),
        (
            "https://t.me/durov",
            ErrorCategory::Unsupported,
            "Canal inteiro",
        ),
        (
            "https://t.me/+AbCdEfGh123",
            ErrorCategory::Unsupported,
            "convite",
        ),
    ] {
        let err = telegram_publico_live_resolve(url_str, &cfg)
            .await
            .unwrap_err();
        assert_eq!(err.category, category, "{url_str}: {err}");
        assert!(err.to_string().contains(needle), "{url_str}: {err}");
    }
}

/// Cookies INVENTADOS do Telegram (e do CDN e de outro site). Medido: o `t.me` ignora em
/// silêncio, sem recusa, então não há aviso. O arquivo é o mesmo, e nenhum valor de cookie vai
/// para o recurso, o plano, o plano redigido ou o SQLite (e `-wal`/`-shm`).
#[tokio::test]
#[ignore = "acessa o Telegram real"]
async fn telegram_publico_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("telegram_fake_cookies.txt");
    let fake_ssid = "inventado_telegram_ssid_s0363_nao_vazar";
    let fake_token = "inventado_telegram_token_s0363_nao_vazar";
    let fake_cdn = "inventado_telegram_cdn_s0363_nao_vazar";
    let fake_other = "inventado_outro_site_s0363_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .t.me\tTRUE\t/\tTRUE\t1893456000\tstel_ssid\t{fake_ssid}\n\
             .t.me\tTRUE\t/\tTRUE\t1893456000\tstel_token\t{fake_token}\n\
             .telesco.pe\tTRUE\t/\tTRUE\t1893456000\tcdn\t{fake_cdn}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let secrets = [fake_ssid, fake_token, fake_cdn, fake_other];

    let resource = telegram_publico_live_resolve(TELEGRAM_PROOF_URL, &cfg)
        .await
        .unwrap();
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    assert!(resource
        .extra_metadata
        .get("cookies_expired_warning")
        .is_none());
    let resource_json = serde_json::to_string(&resource).unwrap();
    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let bytes = run_pinterest_live_download(&resource, cfg).await;
    assert_eq!(
        sha256_hex(&bytes),
        TELEGRAM_VIDEO_SHA256,
        "o mesmo arquivo da prova"
    );

    let mut leaks = 0usize;
    for secret in secrets {
        leaks += usize::from(resource_json.contains(secret));
        leaks += usize::from(plan_json.contains(secret));
        leaks += usize::from(redacted_json.contains(secret));
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                leaks += usize::from(String::from_utf8_lossy(&raw).contains(secret));
            }
        }
    }
    assert_eq!(
        leaks, 0,
        "valor de cookie encontrado em recurso/plano/SQLite"
    );
}

// ============================================================================
// Discord-midia-publica (S0366) — testes ao vivo
// ============================================================================
//
// Itens públicos do CDN do Discord que já estavam na internet (emoji, avatar e ícone de
// servidor), sem conta, sem cookie, sem token e com `User-Agent: Savor/1.0`. Anexo de mensagem só
// abre com o link assinado que uma conta gera (vale cerca de 24 h): o teste do anexo só baixa com
// `DISCORD_SIGNED_ATTACHMENT_URL` definido (link copiado do Discord por uma pessoa). Executável via:
// cargo test --workspace --locked -- --ignored discord_midia_publica

const DISCORD_EMOJI_GIF_URL: &str = "https://cdn.discordapp.com/emojis/1000632669622767686.gif";
const DISCORD_EMOJI_GIF_SHA256: &str =
    "51267d19b9cfdb452cd2d9db65ddb4fe88991282d031f2157eedcfa62a61fb56";

async fn discord_midia_publica_live_resolve(
    url_str: &str,
    cfg: &Config,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, cfg).await
}

/// Emoji animado: o GIF do CDN byte a byte (100x100, 232.511 bytes), igual ao `curl` e ao juiz
/// yt-dlp (genérico), nos dois hosts do CDN.
#[tokio::test]
#[ignore = "acessa o CDN real do Discord"]
async fn discord_midia_publica_live_emoji_gif_download() {
    for url_str in [
        DISCORD_EMOJI_GIF_URL,
        "https://media.discordapp.net/emojis/1000632669622767686.gif",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let res = discord_midia_publica_live_resolve(url_str, &config(&dir))
            .await
            .unwrap();
        assert_eq!(res.identity.extractor_id.as_str(), "discord_midia_publica");
        assert_eq!(res.kind, savor_domain::media::MediaKind::Image);
        assert_eq!(
            res.identity.content_id.as_str(),
            "emoji_1000632669622767686"
        );
        assert_eq!(
            res.formats[0].byte_count.map(|b| b.as_u64()),
            Some(232_511),
            "tamanho lido do Content-Range"
        );
        let bytes = run_pinterest_live_download(&res, config(&dir)).await;
        assert_eq!(bytes.len(), 232_511, "{url_str}");
        let (w, h, codec, _) = probe_bytes(&bytes, "emoji.gif");
        assert_eq!((w, h), (100, 100));
        assert_eq!(codec, "gif");
        assert_eq!(sha256_hex(&bytes), DISCORD_EMOJI_GIF_SHA256, "{url_str}");
    }
}

/// Emoji estático, avatar de usuário, ícone de servidor e avatar padrão: o arquivo do CDN.
#[tokio::test]
#[ignore = "acessa o CDN real do Discord"]
async fn discord_midia_publica_live_static_assets_download() {
    for (url_str, size, (w, h), codec, sha) in [
        (
            "https://cdn.discordapp.com/emojis/1000632669622767686.png",
            5614,
            (100, 100),
            "png",
            "324b7b6f7468fa0f447436340b1a46cafd175111e9117977a9ef36ed30da1936",
        ),
        (
            "https://cdn.discordapp.com/avatars/164445443680370688/c3903fec7b8194538f361f07f8158dc3.webp",
            3248,
            (128, 128),
            "webp",
            "7ce137e6812eecf07094def21d9f044da69be6886ef51651b9926ec8e07521c0",
        ),
        (
            "https://cdn.discordapp.com/icons/807245652072857610/dc1ae5f4eaa70301d97a4e530d3099e1.png",
            4610,
            (128, 128),
            "png",
            "5881d26ce657f5d905c506b8336be7106567b9adabe3b0412a8cadcdba55fdfe",
        ),
        (
            "https://cdn.discordapp.com/embed/avatars/0.png",
            1268,
            (256, 256),
            "png",
            "2b4a9c8f3fc1e08227a34e42518a289c6b1229bec46b32bd44e32a1038447d3b",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let res = discord_midia_publica_live_resolve(url_str, &config(&dir))
            .await
            .unwrap();
        assert_eq!(res.identity.extractor_id.as_str(), "discord_midia_publica");
        assert_eq!(res.kind, savor_domain::media::MediaKind::Image);
        let bytes = run_pinterest_live_download(&res, config(&dir)).await;
        assert_eq!(bytes.len(), size, "{url_str}");
        let name = format!("asset.{codec}");
        let (pw, ph, pcodec, _) = probe_bytes(&bytes, &name);
        assert_eq!((pw, ph), (w, h), "{url_str}");
        assert_eq!(pcodec, codec, "{url_str}");
        assert_eq!(sha256_hex(&bytes), sha, "{url_str}");
    }
}

/// Erros reais, tipados: anexo real sem assinatura e com assinatura vencida (código 4, sem rede),
/// assinatura inventada com validade futura (404 do CDN, código 6), emoji e ícone inexistentes
/// (404, código 6), extensão que o emoji não tem, figurinha e proxy `images-ext` (código 2).
#[tokio::test]
#[ignore = "acessa o CDN real do Discord"]
async fn discord_midia_publica_live_errors_are_typed() {
    use savor_domain::errors::ErrorCategory;
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let attachment =
        "https://cdn.discordapp.com/attachments/1006899385239617587/1050450764557979718/image.png";
    let fake_hm = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    for (url_str, expected) in [
        (attachment.to_string(), ErrorCategory::Auth),
        (
            format!("{attachment}?ex=66000000&is=65ff0000&hm={fake_hm}"),
            ErrorCategory::Auth,
        ),
        (
            format!("{attachment}?ex=ffffffff&is=69000000&hm={fake_hm}"),
            ErrorCategory::Extract,
        ),
        (
            "https://cdn.discordapp.com/emojis/1000632669622767687.gif".to_string(),
            ErrorCategory::Extract,
        ),
        (
            "https://cdn.discordapp.com/icons/807245652072857610/dc1ae5f4eaa70301d97a4e530d3099e0.png"
                .to_string(),
            ErrorCategory::Extract,
        ),
        (
            "https://cdn.discordapp.com/emojis/1000632669622767686.mp4".to_string(),
            ErrorCategory::Unsupported,
        ),
        (
            "https://cdn.discordapp.com/stickers/749054660769218631.png".to_string(),
            ErrorCategory::Unsupported,
        ),
        (
            "https://images-ext-1.discordapp.net/external/abc/https/example.com/a.png".to_string(),
            ErrorCategory::Unsupported,
        ),
    ] {
        let err = discord_midia_publica_live_resolve(&url_str, &cfg)
            .await
            .unwrap_err();
        assert_eq!(err.category, expected, "{url_str}: {err}");
        assert!(!err.to_string().contains(fake_hm), "{url_str}");
    }
}

/// Anexo assinado de verdade: só baixa com `DISCORD_SIGNED_ATTACHMENT_URL` (link copiado do
/// Discord por uma pessoa, com menos de 24 h). O Savor não gera nem renova assinatura.
#[tokio::test]
#[ignore = "acessa o CDN real do Discord"]
async fn discord_midia_publica_live_signed_attachment_download() {
    let Ok(url_str) = std::env::var("DISCORD_SIGNED_ATTACHMENT_URL") else {
        eprintln!("DISCORD_SIGNED_ATTACHMENT_URL não definido: anexo assinado não testado");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let res = discord_midia_publica_live_resolve(&url_str, &config(&dir))
        .await
        .unwrap();
    assert_eq!(res.identity.extractor_id.as_str(), "discord_midia_publica");
    assert!(res.identity.content_id.as_str().starts_with("attachment_"));
    let expected = res.formats[0].byte_count.map(|b| b.as_u64());
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert!(!bytes.is_empty());
    assert_eq!(
        Some(bytes.len() as u64),
        expected,
        "tamanho do Content-Range"
    );
    eprintln!(
        "anexo assinado: {} bytes, SHA-256 {}",
        bytes.len(),
        sha256_hex(&bytes)
    );
}

// ============================================================================
#[tokio::test]
#[ignore = "baixa uma foto pública do Bluesky e confere o SHA-256 do original"]
async fn bluesky_live_photo() -> Result<(), String> {
    check_bluesky_originals("PHOTO", savor_domain::media::MediaKind::Image).await
}

#[tokio::test]
#[ignore = "baixa todas as imagens de uma publicação do Bluesky em ordem"]
async fn bluesky_live_gallery() -> Result<(), String> {
    check_bluesky_originals("GALLERY", savor_domain::media::MediaKind::Gallery).await
}

#[tokio::test]
#[ignore = "baixa um vídeo público do Bluesky com áudio e requer ffprobe"]
async fn bluesky_live_video() -> Result<(), String> {
    check_bluesky_originals("VIDEO", savor_domain::media::MediaKind::Video).await
}

async fn check_bluesky_originals(
    sample: &str,
    kind: savor_domain::media::MediaKind,
) -> Result<(), String> {
    use savor_domain::media::MediaKind;

    let input = |name: &str| {
        let key = format!("SAVOR_BLUESKY_{sample}_{name}");
        std::env::var(&key).map_err(|_| format!("Defina {key} para a prova"))
    };
    let url =
        savor_domain::urls::CanonicalUrl::parse(&input("URL")?).map_err(|_| "Link inválido")?;
    if url.as_url().host_str() != Some("bsky.app") {
        return Err("Use uma publicação do Bluesky".into());
    }
    let hashes = input("SHA256")?;
    let expected: Vec<_> = hashes.split(',').map(str::trim).collect();
    let dir = tempfile::tempdir().map_err(|_| "Falha na pasta de teste")?;
    let mut cfg = config(&dir);
    cfg.network.ssrf_allow_private_ips = false;
    let res = savor_core::resolve_resource(&url, &cfg)
        .await
        .map_err(|e| e.code.to_string())?;
    assert_eq!(res.identity.extractor_id.as_str(), "bluesky");
    assert_eq!(res.kind, kind);
    let items = if kind == MediaKind::Gallery {
        assert!(res.children.len() > 1);
        res.children.as_slice()
    } else {
        std::slice::from_ref(&res)
    };
    assert_eq!(items.len(), expected.len());
    for (item, hash) in items.iter().zip(expected) {
        let bytes = run_pinterest_live_download(item, cfg.clone()).await;
        assert!(
            sha256_hex(&bytes).eq_ignore_ascii_case(hash),
            "SHA-256 divergente"
        );
        assert_eq!(
            item.formats[0].byte_count.unwrap().as_u64(),
            bytes.len() as u64
        );
        let (width, height, _, audio) = probe_bytes(&bytes, "bluesky");
        assert!(width > 0 && height > 0);
        if let Some(ratio) = item.formats[0].resolution {
            assert_eq!(
                width * u64::from(ratio.height),
                height * u64::from(ratio.width)
            );
        }
        if kind == MediaKind::Video {
            assert!(audio.is_some());
        } else {
            assert_eq!(item.kind, MediaKind::Image);
        }
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requer um link público de foto do OneDrive e o SHA-256 do arquivo original"]
async fn onedrive_publico_live_original() -> Result<(), String> {
    check_onedrive_original(
        "SAVOR_ONEDRIVE_PHOTO_URL",
        "SAVOR_ONEDRIVE_SHA256",
        "/i/c/",
        savor_domain::media::MediaKind::Image,
    )
    .await
}

#[tokio::test]
#[ignore = "requer um link público de vídeo do OneDrive e o SHA-256 do arquivo original"]
async fn onedrive_publico_live_video_original() -> Result<(), String> {
    check_onedrive_original(
        "SAVOR_ONEDRIVE_VIDEO_URL",
        "SAVOR_ONEDRIVE_VIDEO_SHA256",
        "/v/c/",
        savor_domain::media::MediaKind::Video,
    )
    .await
}

async fn check_onedrive_original(
    url_var: &str,
    hash_var: &str,
    route: &str,
    kind: savor_domain::media::MediaKind,
) -> Result<(), String> {
    use savor_domain::media::MediaKind;

    let input = std::env::var(url_var).map_err(|_| format!("Falta {url_var}"))?;
    let expected = std::env::var(hash_var).map_err(|_| format!("Falta {hash_var}"))?;
    let url = savor_domain::urls::CanonicalUrl::parse(&input).map_err(|_| "Link inválido")?;
    if url.as_url().host_str() != Some("1drv.ms") || !url.as_url().path().starts_with(route) {
        return Err("Use um link público do OneDrive para a mídia solicitada".into());
    }
    let dir = tempfile::tempdir().map_err(|_| "Falha na pasta de teste")?;
    let mut cfg = config(&dir);
    cfg.network.ssrf_allow_private_ips = false;
    let res = savor_core::resolve_resource(&url, &cfg)
        .await
        .map_err(|e| e.code.to_string())?;
    assert_eq!(res.identity.extractor_id.as_str(), "onedrive_publico");
    assert_eq!(res.kind, kind);
    assert_eq!(res.formats.len(), 1);
    let format = &res.formats[0];
    assert_eq!(format.media_kind, kind);
    let bytes = run_pinterest_live_download(&res, cfg).await;
    assert_eq!(bytes.len() as u64, format.byte_count.unwrap().as_u64());
    let valid = match (kind, format.ext.as_str()) {
        (MediaKind::Image, "jpg") => bytes.starts_with(b"\xff\xd8\xff"),
        (MediaKind::Image, "png") => bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"),
        (MediaKind::Video, "mp4") => bytes.get(4..8) == Some(b"ftyp".as_slice()),
        _ => false,
    };
    assert!(valid, "Assinatura incompatível com a mídia do OneDrive");
    assert!(
        sha256_hex(&bytes).eq_ignore_ascii_case(expected.trim()),
        "SHA-256 difere do original"
    );
    Ok(())
}

// VSCO — os endereços incluem o perfil. O canário recebe os links fora do repositório.
#[tokio::test]
#[ignore = "requer dois links públicos do VSCO e ffprobe"]
async fn vsco_live_public_originals() -> Result<(), String> {
    use savor_domain::media::MediaKind;

    for (var, kind, name) in [
        ("SAVOR_VSCO_PHOTO_URL", MediaKind::Image, "photo.jpg"),
        ("SAVOR_VSCO_VIDEO_URL", MediaKind::Video, "video.mp4"),
    ] {
        let input = std::env::var(var).map_err(|_| format!("Defina {var} para a prova"))?;
        let url = savor_domain::urls::CanonicalUrl::parse(&input).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let res = savor_core::resolve_resource(&url, &config(&dir))
            .await
            .unwrap();
        assert_eq!(res.identity.extractor_id.as_str(), "vsco");
        assert_eq!(res.kind, kind);
        let bytes = run_pinterest_live_download(&res, config(&dir)).await;
        if kind == MediaKind::Video {
            assert_eq!(bytes.get(4..8), Some(b"ftyp".as_slice()));
        } else {
            assert!(bytes.starts_with(&[0xff, 0xd8, 0xff]));
        }
        let (width, height, _, _) = probe_bytes(&bytes, name);
        let size = res.formats[0].resolution.unwrap();
        assert_eq!(
            (width, height),
            (u64::from(size.width), u64::from(size.height))
        );
        eprintln!("{name} {width}x{height} SHA-256 {}", sha256_hex(&bytes));
    }
    Ok(())
}

// ============================================================================
// Snapchat-stories-publicos (S0369) — testes ao vivo
// ============================================================================
//
// Vídeo do Spotlight e story ativa de perfil público, pelas páginas públicas de
// `www.snapchat.com`, sem conta, sem API, sem chave e com `User-Agent: Savor/1.0`. Executável via:
// cargo test --workspace --locked -- --ignored snapchat

/// Spotlight da NASA (público, sem prazo de validade como as stories).
const SNAPCHAT_SPOTLIGHT_URL: &str =
    "https://www.snapchat.com/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ";
/// O mesmo arquivo que o `contentUrl` da página entrega baixado direto do CDN (curl, 03/12/2026).
const SNAPCHAT_SPOTLIGHT_SHA256: &str =
    "ba90b86ff17af0970c2eb81763ce5d206dbeefd0f38673eeed9204d222ad2bc9";
/// Perfis oficiais que costumam ter story pública ativa (as stories somem em 24 horas).
const SNAPCHAT_STORY_ACCOUNTS: [&str; 5] =
    ["realmadrid", "nba", "nfl", "fcbarcelona", "kyliejenner"];

async fn snapchat_live_resolve(
    url_str: &str,
    cfg: &Config,
) -> savor_domain::errors::SavorResult<savor_domain::resource::ResolvedResource> {
    let url = savor_domain::urls::CanonicalUrl::parse(url_str).unwrap();
    savor_core::resolve_resource(&url, cfg).await
}

/// A primeira conta da lista com story ativa (galeria), ou `None` se nenhuma tiver agora.
async fn snapchat_live_story(
    cfg: &Config,
) -> Option<(String, savor_domain::resource::ResolvedResource)> {
    for user in SNAPCHAT_STORY_ACCOUNTS {
        match snapchat_live_resolve(&format!("https://www.snapchat.com/@{user}"), cfg).await {
            Ok(res) if res.kind == savor_domain::media::MediaKind::Gallery => {
                return Some((user.to_string(), res))
            }
            Ok(_) => {}
            Err(err) => eprintln!("[snapchat] @{user} sem story agora: {err}"),
        }
    }
    None
}

/// Spotlight: MP4 H.264 540x960 + AAC, 7.038.893 bytes, igual ao CDN direto.
#[tokio::test]
#[ignore = "acessa o Snapchat real"]
async fn snapchat_live_spotlight_download() {
    let dir = tempfile::tempdir().unwrap();
    let res = snapchat_live_resolve(SNAPCHAT_SPOTLIGHT_URL, &config(&dir))
        .await
        .unwrap();
    assert_eq!(
        res.identity.extractor_id.as_str(),
        "snapchat_stories_publicos"
    );
    assert_eq!(res.kind, savor_domain::media::MediaKind::Video);
    assert_eq!(
        res.identity.content_id.as_str(),
        "spotlight_W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ"
    );
    assert_eq!(res.creator.as_ref().unwrap().id.as_deref(), Some("nasa"));
    let bytes = run_pinterest_live_download(&res, config(&dir)).await;
    assert_eq!(bytes.len(), 7_038_893);
    let (w, h, vcodec, acodec) = probe_bytes(&bytes, "snapchat.mp4");
    assert_eq!((w, h), (540, 960));
    assert_eq!(vcodec, "h264");
    assert_eq!(acodec.as_deref(), Some("aac"));
    assert_eq!(sha256_hex(&bytes), SNAPCHAT_SPOTLIGHT_SHA256);
}

/// Story ativa: galeria na ordem; o primeiro e o último snap baixam como JPEG ou MP4; o mesmo
/// snap pelo endereço próprio, por `/add/` e por `story.snapchat.com/s/`.
#[tokio::test]
#[ignore = "acessa o Snapchat real"]
async fn snapchat_live_story_download_and_routes() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    let Some((user, res)) = snapchat_live_story(&cfg).await else {
        panic!("nenhuma das contas {SNAPCHAT_STORY_ACCOUNTS:?} tem story ativa agora");
    };
    assert!(!res.children.is_empty());
    assert_eq!(res.identity.content_id.as_str(), format!("story_{user}"));
    for child in [res.children.first().unwrap(), res.children.last().unwrap()] {
        let bytes = run_pinterest_live_download(child, config(&dir)).await;
        match child.kind {
            savor_domain::media::MediaKind::Image => {
                assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "não é JPEG");
                let (w, h, _, _) = probe_bytes(&bytes, "snap.jpg");
                assert!(w > 0 && h > w, "foto vertical: {w}x{h}");
            }
            savor_domain::media::MediaKind::Video => {
                let (w, h, vcodec, acodec) = probe_bytes(&bytes, "snap.mp4");
                assert!(w > 0 && h > w, "vídeo vertical: {w}x{h}");
                assert_eq!(vcodec, "h264");
                assert_eq!(acodec.as_deref(), Some("aac"));
            }
            ref other => panic!("tipo inesperado {other:?}"),
        }
    }
    let last = res.children.last().unwrap();
    let snap_id = last.extra_metadata["snap_id"].as_str().unwrap().to_string();
    let single =
        snapchat_live_resolve(&format!("https://www.snapchat.com/@{user}/{snap_id}"), &cfg)
            .await
            .unwrap();
    assert_eq!(single.identity.content_id, last.identity.content_id);
    assert!(single.children.is_empty());
    for url_str in [
        format!("https://snapchat.com/add/{user}"),
        format!("https://story.snapchat.com/s/{user}"),
    ] {
        let again = snapchat_live_resolve(&url_str, &cfg).await.unwrap();
        assert_eq!(again.identity.content_id.as_str(), format!("story_{user}"));
    }
}

/// Erros reais e recusas.
#[tokio::test]
#[ignore = "acessa o Snapchat real"]
async fn snapchat_live_errors_are_typed() {
    use savor_domain::errors::ErrorCategory;
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(&dir);
    for (url_str, category, needle) in [
        (
            "https://www.snapchat.com/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ",
            ErrorCategory::Extract,
            "HTTP 404",
        ),
        (
            "https://www.snapchat.com/@zz_savor_nao_existe_9x",
            ErrorCategory::Extract,
            "HTTP 404",
        ),
        (
            "https://www.snapchat.com/@espn",
            ErrorCategory::Auth,
            "perfil pessoal",
        ),
        (
            "https://t.snapchat.com/AbCdEf12",
            ErrorCategory::Unsupported,
            "Link curto",
        ),
        (
            "https://www.snapchat.com/@nasa/highlight/abc",
            ErrorCategory::Unsupported,
            "Destaque",
        ),
        (
            "https://www.snapchat.com/spotlight",
            ErrorCategory::Unsupported,
            "Feed",
        ),
    ] {
        let err = snapchat_live_resolve(url_str, &cfg).await.unwrap_err();
        assert_eq!(err.category, category, "{url_str}: {err}");
        assert!(err.to_string().contains(needle), "{url_str}: {err}");
    }
    // Snap que não está (mais) na story de um perfil com story ativa: código 6, "24 horas".
    let Some((user, _)) = snapchat_live_story(&cfg).await else {
        panic!("nenhuma das contas {SNAPCHAT_STORY_ACCOUNTS:?} tem story ativa agora");
    };
    let err = snapchat_live_resolve(
        &format!(
            "https://www.snapchat.com/@{user}/Mn89nPbXSLOFwFLfhC9a9wAAgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
        ),
        &cfg,
    )
    .await
    .unwrap_err();
    assert_eq!(err.category, ErrorCategory::Extract, "{err}");
    assert!(err.to_string().contains("24 horas"), "{err}");
}

/// Cookies INVENTADOS do Snapchat (e do CDN e de outro site). Medido: a página pública volta
/// igual, sem recusa, então não há aviso. O arquivo é o mesmo, e nenhum valor de cookie vai para
/// o recurso, o plano, o plano redigido ou o SQLite (e `-wal`/`-shm`).
#[tokio::test]
#[ignore = "acessa o Snapchat real"]
async fn snapchat_live_fake_cookies_download() {
    let dir = tempfile::tempdir().unwrap();
    let cookies_path = dir.path().join("snapchat_fake_cookies.txt");
    let fake_session = "inventado_snapchat_session_s0369_nao_vazar";
    let fake_auth = "inventado_snapchat_auth_s0369_nao_vazar";
    let fake_cdn = "inventado_snapchat_cdn_s0369_nao_vazar";
    let fake_other = "inventado_outro_site_s0369_nao_vazar";
    std::fs::write(
        &cookies_path,
        format!(
            "# Netscape HTTP Cookie File\n\
             .snapchat.com\tTRUE\t/\tTRUE\t1893456000\tsc-a-session\t{fake_session}\n\
             .snapchat.com\tTRUE\t/\tTRUE\t1893456000\t__Host-sc-a-auth-session\t{fake_auth}\n\
             .sc-cdn.net\tTRUE\t/\tTRUE\t1893456000\tcdn\t{fake_cdn}\n\
             .example.org\tTRUE\t/\tTRUE\t1893456000\tforeign_cookie\t{fake_other}\n"
        ),
    )
    .unwrap();
    let mut cfg = config(&dir);
    cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());
    let db_path = dir.path().join("queue.db");
    let secrets = [fake_session, fake_auth, fake_cdn, fake_other];

    let resource = snapchat_live_resolve(SNAPCHAT_SPOTLIGHT_URL, &cfg)
        .await
        .unwrap();
    assert!(resource.formats.iter().all(|f| f.http_headers.is_none()));
    assert!(resource
        .extra_metadata
        .get("cookies_expired_warning")
        .is_none());
    let resource_json = serde_json::to_string(&resource).unwrap();
    let req = request(resource.canonical_url.as_str());
    let plan = savor_core::prepare_plan_for_resource(&req, &resource, &cfg)
        .await
        .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    let redacted_json = serde_json::to_string(&plan.redacted()).unwrap();

    let bytes = run_pinterest_live_download(&resource, cfg).await;
    assert_eq!(
        sha256_hex(&bytes),
        SNAPCHAT_SPOTLIGHT_SHA256,
        "o mesmo arquivo da prova"
    );

    let mut leaks = 0usize;
    for secret in secrets {
        leaks += usize::from(resource_json.contains(secret));
        leaks += usize::from(plan_json.contains(secret));
        leaks += usize::from(redacted_json.contains(secret));
        for suffix in ["", "-wal", "-shm"] {
            let candidate = std::path::PathBuf::from(format!("{}{}", db_path.display(), suffix));
            if candidate.exists() {
                let raw = std::fs::read(&candidate).unwrap();
                leaks += usize::from(String::from_utf8_lossy(&raw).contains(secret));
            }
        }
    }
    assert_eq!(
        leaks, 0,
        "valor de cookie encontrado em recurso/plano/SQLite"
    );
}

/// Retomada entre tentativas do mesmo job: a 1ª cai no meio do corpo (sem repetição, o job
/// falha); `retry` do mesmo job pede só o resto com `Range` e o arquivo sai inteiro. Antes, a
/// execução apagava o parcial antes de cada tentativa e a 2ª baixava tudo de novo.
#[tokio::test]
async fn retry_of_same_job_resumes_direct_download_with_range() {
    use std::sync::{Arc, Mutex};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        let mut plain_gets = 0;
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = [0; 4096];
            let n = stream.read(&mut request).unwrap_or(0);
            let head = String::from_utf8_lossy(&request[..n]).to_ascii_lowercase();
            log.lock().unwrap().push(head.clone());
            let common = "Content-Type: application/octet-stream\r\nETag: \"v1\"\r\nAccept-Ranges: bytes\r\nConnection: close\r\n";
            let range = head
                .lines()
                .find_map(|l| l.strip_prefix("range: bytes="))
                .map(str::to_string);
            let reply: Vec<u8> = match (head.starts_with("head "), range) {
                (true, _) => {
                    format!("HTTP/1.1 200 OK\r\n{common}Content-Length: 10\r\n\r\n").into_bytes()
                }
                (false, Some(r)) => {
                    let start: usize = r.split('-').next().unwrap().trim().parse().unwrap();
                    let end: usize = r
                        .split('-')
                        .nth(1)
                        .and_then(|e| e.trim().parse().ok())
                        .unwrap_or(9)
                        .min(9);
                    let mut out = format!(
                        "HTTP/1.1 206 Partial Content\r\n{common}Content-Range: bytes {start}-{end}/10\r\nContent-Length: {}\r\n\r\n",
                        end + 1 - start
                    )
                    .into_bytes();
                    out.extend_from_slice(&b"0123456789"[start..=end]);
                    out
                }
                (false, None) => {
                    plain_gets += 1;
                    // Promete 10 bytes e entrega só 5 na primeira vez; depois, inteiro.
                    let body: &[u8] = if plain_gets == 1 {
                        b"01234"
                    } else {
                        b"0123456789"
                    };
                    let mut out = format!("HTTP/1.1 200 OK\r\n{common}Content-Length: 10\r\n\r\n")
                        .into_bytes();
                    out.extend_from_slice(body);
                    out
                }
            };
            let _ = stream.write_all(&reply);
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let mut config = config(&dir);
    config.download.retries = 0;
    let output = config.paths.base.clone();
    let client = Savor::builder().config(config).build().await.unwrap();
    let handle = client
        .submit(request(&format!("http://{address}/media.bin")))
        .await
        .unwrap();
    let first = timeout(Duration::from_secs(10), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.state, JobState::Failed, "a 1ª tentativa devia falhar");

    assert!(client.retry(&first.id).await.unwrap());
    let second = timeout(Duration::from_secs(10), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        second.state,
        JobState::Completed,
        "{:?}",
        second.error_message
    );
    assert_eq!(
        std::fs::read(std::path::Path::new(&output).join(format!("{}.bin", second.id))).unwrap(),
        b"0123456789"
    );
    let requests = seen.lock().unwrap().clone();
    assert!(
        requests.iter().any(|r| r.contains("range: bytes=5-")),
        "a 2ª tentativa devia retomar do byte 5: {requests:?}"
    );
    client.shutdown().await;
}
