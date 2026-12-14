#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de integração do fluxo de download e cabeçalhos por formato do TikTok (S0164).

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use savor_core::execution::select_plan_for_resource;
use savor_core::format_selection::{rank_audios, rank_images, rank_videos};
use savor_core::traits::{
    Downloader, ExtractContext, Extractor, JobRepository, RefreshRequest, TransferContext,
};
use savor_domain::formats::MediaFormat;
use savor_domain::ids::RequestId;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::{DownloadPlan, PlannedArtifact};
use savor_domain::policies::FormatPolicy;
use savor_domain::urls::{CanonicalUrl, MediaUrl};
use savor_download::HttpDownloader;
use savor_extractors::TikTokExtractor;
use savor_net::{HttpClient, NativeHttpClient, SsrfPolicy};
use savor_testkit::fakes::{FakeDownloader, FakeJobRepository};
use savor_testkit::temp_dir::TestTempDir;

fn get_workspace_root() -> PathBuf {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let mut current = PathBuf::from(manifest_dir);
    while !current.join("Cargo.toml").exists() || !current.join("crates").exists() {
        if let Some(parent) = current.parent() {
            current = parent.to_path_buf();
        } else {
            break;
        }
    }
    current
}

fn load_tiktok_fixture(filename: &str) -> serde_json::Value {
    let fixture_path = get_workspace_root()
        .join("fixtures")
        .join("extractors")
        .join("tiktok")
        .join(filename);
    let content = fs::read_to_string(&fixture_path).expect("Ler fixture");
    serde_json::from_str(&content).expect("Parse JSON da fixture")
}

#[tokio::test]
async fn test_tiktok_standard_video_download_flow_nowatermark() {
    let extractor = TikTokExtractor::new();
    let json = load_tiktok_fixture("video_standard_ssr.json");
    let canonical = CanonicalUrl::parse("https://www.tiktok.com/@tiktok/video/7106594312292453675")
        .expect("URL canônica");

    let resource = extractor
        .parse_item_detail_response(&json, &canonical)
        .expect("Parsing de vídeo padrão");

    assert_eq!(resource.identity.content_id.as_str(), "7106594312292453675");
    assert_eq!(resource.kind, MediaKind::Video);

    let (selected, steps) = select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true)
        .expect("Plano deve selecionar o melhor formato sem marca d'água");
    assert!(steps.is_empty(), "TikTok vídeo é muxed (sem merge)");
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].format_id, "video-adapt_lowest_1080_1");
    assert_eq!(selected[0].vcodec.as_deref(), Some("h265"));
    assert_eq!(selected[0].resolution.map(|r| r.height), Some(1920));

    let ranked = rank_videos(&resource.formats, &[]);
    assert_eq!(ranked[0].format_id, "video-adapt_lowest_1080_1");

    let request_id = RequestId::new();
    let mut plan_builder = DownloadPlan::builder(request_id, resource.identity.clone());
    plan_builder
        .effective_format_policy(FormatPolicy::BestQuality)
        .add_selected_format(selected[0].clone());
    let plan = plan_builder.build().expect("Plano válido");

    let temp_dir = TestTempDir::new().expect("Temp dir");
    let art = PlannedArtifact::new(
        plan.id,
        selected[0].url.clone().unwrap(),
        selected[0].clone(),
        "7106594312292453675_1080p.mp4",
    );
    let report = FakeDownloader
        .transfer(TransferContext::new(temp_dir.path(), temp_dir.path()), art)
        .await
        .expect("Download simulado");
    assert_eq!(report.bytes_transferred, 1024);
}

#[tokio::test]
async fn test_tiktok_watermarked_never_beats_nowatermark_even_with_higher_guess() {
    let extractor = TikTokExtractor::new();
    let json = load_tiktok_fixture("video_standard_ssr.json");
    let canonical =
        CanonicalUrl::parse("https://www.tiktok.com/@tiktok/video/7106594312292453675").unwrap();
    let resource = extractor
        .parse_item_detail_response(&json, &canonical)
        .unwrap();

    let (selected, _) =
        select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true).unwrap();
    assert_ne!(selected[0].format_id, "video-watermarked");
}

#[tokio::test]
async fn test_tiktok_photo_mode_carousel_gallery_expansion_and_jobs() {
    let extractor = TikTokExtractor::new();
    let json = load_tiktok_fixture("photo_mode_carousel.json");
    let canonical =
        CanonicalUrl::parse("https://www.tiktok.com/@addisonre/photo/7338943586698054958")
            .expect("URL Modo Foto");

    let resource = extractor
        .parse_item_detail_response(&json, &canonical)
        .expect("Parsing de post em modo foto");

    assert_eq!(resource.kind, MediaKind::Gallery);
    assert_eq!(resource.children.len(), 2);

    let fake_storage = FakeJobRepository::default();
    let temp_dir = TestTempDir::new().expect("Temp dir");

    for (idx, child_slide) in resource.children.iter().enumerate() {
        assert_eq!(child_slide.kind, MediaKind::Image);
        let best_img = rank_images(&child_slide.formats)
            .into_iter()
            .next()
            .cloned()
            .expect("Melhor imagem do slide");
        assert_eq!(best_img.ext, "jpg");
        assert_eq!(best_img.protocol, Protocol::Direct);

        let mut plan_builder =
            DownloadPlan::builder(RequestId::new(), child_slide.identity.clone());
        plan_builder.add_selected_format(best_img.clone());
        let plan = plan_builder.build().unwrap();
        fake_storage.create_plan(&plan).await.unwrap();

        let art = PlannedArtifact::new(
            plan.id,
            best_img.url.clone().unwrap(),
            best_img,
            format!("slide_{:02}.jpg", idx + 1),
        );
        let report = FakeDownloader
            .transfer(TransferContext::new(temp_dir.path(), temp_dir.path()), art)
            .await
            .unwrap();
        assert_eq!(report.bytes_transferred, 1024);
    }

    let background_audio = rank_audios(&resource.formats, &[])
        .into_iter()
        .next()
        .cloned()
        .expect("Trilha de áudio de fundo");
    assert_eq!(background_audio.ext, "mp3");

    let mut audio_plan_builder = DownloadPlan::builder(RequestId::new(), resource.identity.clone());
    audio_plan_builder.add_selected_format(background_audio.clone());
    let audio_plan = audio_plan_builder.build().unwrap();
    fake_storage.create_plan(&audio_plan).await.unwrap();

    let jobs = fake_storage.jobs.lock().unwrap();
    assert_eq!(jobs.len(), 3, "2 slides + 1 áudio de fundo");
}

#[tokio::test]
async fn test_http_downloader_applies_format_headers_and_scopes_cookie_to_host() {
    // 1. Servidor A recebe Referer + Cookie porque o formato pertence ao mesmo host
    let listener_same = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr_same = listener_same.local_addr().unwrap();
    let captured_same = Arc::new(std::sync::Mutex::new(String::new()));
    let captured_same_srv = Arc::clone(&captured_same);
    let body = b"\x00\x00\x00\x1cftypisom\x00\x00\x02\x00isomiso2";
    let srv1 = std::thread::spawn(move || {
        let (mut socket, _) = listener_same.accept().unwrap();
        let mut buf = [0u8; 4096];
        let n = socket.read(&mut buf).unwrap();
        *captured_same_srv.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        socket.write_all(body).unwrap();
    });

    let client: Arc<dyn HttpClient> = Arc::new(NativeHttpClient::new(
        SsrfPolicy {
            allow_private_ips: true,
            ..SsrfPolicy::default()
        },
        Duration::from_secs(5),
    ));
    // Este teste e sobre cabecalhos; a repeticao tem testes proprios (hls_retry_test,
    // download_retry_test). Sem ela, o 500 do caso 2 falha na hora, como o teste espera.
    let downloader = HttpDownloader::new(Arc::clone(&client))
        .with_retry_policy(savor_net::RetryPolicy::disabled());
    let dir = TestTempDir::new().unwrap();

    let mut headers = HashMap::new();
    headers.insert(
        "Referer".to_string(),
        "https://www.tiktok.com/@tiktok/video/7106594312292453675".to_string(),
    );
    headers.insert(
        "Cookie".to_string(),
        "tt_chain_token=SECRET_COOKIE_XYZ".to_string(),
    );

    let url_same = MediaUrl::parse(&format!("http://{addr_same}/video.mp4")).unwrap();
    let mut fmt_same = MediaFormat::new("vid", "mp4", MediaKind::Video, Protocol::Direct);
    fmt_same.url = Some(url_same.clone());
    fmt_same.http_headers = Some(headers.clone());

    let plan_id = savor_domain::ids::PlanId::new();
    let art_same = PlannedArtifact::new(plan_id, url_same, fmt_same, "vid.mp4");
    let report = downloader
        .transfer(TransferContext::new(dir.path(), dir.path()), art_same)
        .await
        .expect("Download com http_headers deve completar");
    assert_eq!(report.bytes_transferred, body.len() as u64);
    srv1.join().unwrap();

    let raw_req_same = captured_same.lock().unwrap().to_ascii_lowercase();
    assert!(
        raw_req_same.contains("referer: https://www.tiktok.com/@tiktok/video/7106594312292453675")
    );
    assert!(raw_req_same.contains("cookie: tt_chain_token=secret_cookie_xyz"));

    // 2. Host diferente do format.url NÃO pode receber o Cookie (mas recebe Referer), e erro 500 não vaza Cookie
    let listener_other = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr_other = listener_other.local_addr().unwrap();
    let captured_other = Arc::new(std::sync::Mutex::new(String::new()));
    let captured_other_srv = Arc::clone(&captured_other);
    let srv2 = std::thread::spawn(move || {
        let (mut socket, _) = listener_other.accept().unwrap();
        let mut buf = [0u8; 4096];
        let n = socket.read(&mut buf).unwrap();
        *captured_other_srv.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
        write!(
            socket,
            "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 3\r\nConnection: close\r\n\r\nerr"
        )
        .unwrap();
    });

    let mut fmt_other = MediaFormat::new("vid", "mp4", MediaKind::Video, Protocol::Direct);
    fmt_other.url = Some(MediaUrl::parse("https://cdn-original.example.com/video.mp4").unwrap());
    fmt_other.http_headers = Some(headers);
    let url_other = MediaUrl::parse(&format!("http://{addr_other}/video.mp4")).unwrap();
    let art_other = PlannedArtifact::new(
        savor_domain::ids::PlanId::new(),
        url_other,
        fmt_other,
        "o.mp4",
    );
    let err = downloader
        .transfer(TransferContext::new(dir.path(), dir.path()), art_other)
        .await
        .expect_err("HTTP 500 deve falhar");
    srv2.join().unwrap();

    let raw_req_other = captured_other.lock().unwrap().to_ascii_lowercase();
    assert!(
        !raw_req_other.contains("secret_cookie_xyz"),
        "Cookie não pode ir para outro host"
    );
    assert!(
        !raw_req_other.contains("cookie:"),
        "Header Cookie não pode ser enviado a outro host"
    );
    assert!(
        !err.to_string().contains("SECRET_COOKIE_XYZ"),
        "Cookie não pode vazar em erro"
    );

    // 3. Sem http_headers, pedido continua idêntico ao atual (zero Referer/Cookie)
    let listener_plain = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr_plain = listener_plain.local_addr().unwrap();
    let captured_plain = Arc::new(std::sync::Mutex::new(String::new()));
    let captured_plain_srv = Arc::clone(&captured_plain);
    let srv3 = std::thread::spawn(move || {
        let (mut socket, _) = listener_plain.accept().unwrap();
        let mut buf = [0u8; 4096];
        let n = socket.read(&mut buf).unwrap();
        *captured_plain_srv.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        socket.write_all(body).unwrap();
    });
    let url_plain = MediaUrl::parse(&format!("http://{addr_plain}/plain.mp4")).unwrap();
    let mut fmt_plain = MediaFormat::new("plain", "mp4", MediaKind::Video, Protocol::Direct);
    fmt_plain.url = Some(url_plain.clone());
    let art_plain = PlannedArtifact::new(
        savor_domain::ids::PlanId::new(),
        url_plain,
        fmt_plain,
        "p.mp4",
    );
    downloader
        .transfer(TransferContext::new(dir.path(), dir.path()), art_plain)
        .await
        .unwrap();
    srv3.join().unwrap();
    let raw_plain = captured_plain.lock().unwrap().to_ascii_lowercase();
    assert!(!raw_plain.contains("referer:"));
    assert!(!raw_plain.contains("cookie:"));

    // 4. Redirect cross-origin (servidor A 302 -> servidor B): Cookie chega em A e NÃO vai para B
    let listener_b = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr_b = listener_b.local_addr().unwrap();
    let captured_b = Arc::new(std::sync::Mutex::new(String::new()));
    let captured_b_srv = Arc::clone(&captured_b);
    let srv_b = std::thread::spawn(move || {
        let (mut socket, _) = listener_b.accept().unwrap();
        let mut buf = [0u8; 4096];
        let n = socket.read(&mut buf).unwrap();
        *captured_b_srv.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        socket.write_all(body).unwrap();
    });

    let listener_a = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr_a = listener_a.local_addr().unwrap();
    let captured_a = Arc::new(std::sync::Mutex::new(String::new()));
    let captured_a_srv = Arc::clone(&captured_a);
    let redirect_target = format!("http://{addr_b}/video.mp4");
    let srv_a = std::thread::spawn(move || {
        let (mut socket, _) = listener_a.accept().unwrap();
        let mut buf = [0u8; 4096];
        let n = socket.read(&mut buf).unwrap();
        *captured_a_srv.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
        write!(
            socket,
            "HTTP/1.1 302 Found\r\nLocation: {redirect_target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
    });

    let mut redir_headers = HashMap::new();
    redir_headers.insert(
        "Cookie".to_string(),
        "tt_chain_token=REDIR_SECRET_COOKIE".to_string(),
    );
    redir_headers.insert(
        "Referer".to_string(),
        "https://www.tiktok.com/@tiktok/video/7106594312292453675".to_string(),
    );
    let url_a = MediaUrl::parse(&format!("http://{addr_a}/video.mp4")).unwrap();
    let mut fmt_a = MediaFormat::new("redir", "mp4", MediaKind::Video, Protocol::Direct);
    fmt_a.url = Some(url_a.clone());
    fmt_a.http_headers = Some(redir_headers);
    let art_a = PlannedArtifact::new(savor_domain::ids::PlanId::new(), url_a, fmt_a, "redir.mp4");
    let report_redir = downloader
        .transfer(TransferContext::new(dir.path(), dir.path()), art_a)
        .await
        .expect("Download com redirect cross-origin deve completar");
    assert_eq!(report_redir.bytes_transferred, body.len() as u64);
    srv_a.join().unwrap();
    srv_b.join().unwrap();

    let raw_a = captured_a.lock().unwrap().to_ascii_lowercase();
    let raw_b = captured_b.lock().unwrap().to_ascii_lowercase();
    assert!(raw_a.contains("cookie: tt_chain_token=redir_secret_cookie"));
    assert!(!raw_b.contains("redir_secret_cookie"));
    assert!(!raw_b.contains("cookie:"));
}

#[test]
fn test_download_plan_redacted_masks_cookie_and_auth() {
    let identity = savor_domain::resource::ResourceIdentity::new(
        savor_domain::identifiers::PlatformId::parse("tiktok").unwrap(),
        savor_domain::identifiers::ExtractorId::parse("tiktok").unwrap(),
        savor_domain::identifiers::ContentId::parse("7106594312292453675").unwrap(),
    );
    let mut fmt = MediaFormat::new("v", "mp4", MediaKind::Video, Protocol::Direct);
    let mut headers = HashMap::new();
    headers.insert(
        "Cookie".to_string(),
        "tt_chain_token=SUPER_SECRET_123".to_string(),
    );
    headers.insert(
        "Authorization".to_string(),
        "Bearer SECRET_BEARER_456".to_string(),
    );
    headers.insert(
        "Referer".to_string(),
        "https://www.tiktok.com/@tiktok/video/7106594312292453675".to_string(),
    );
    fmt.http_headers = Some(headers);

    let plan = DownloadPlan::builder(RequestId::new(), identity)
        .add_selected_format(fmt)
        .build()
        .unwrap();
    let serialized = serde_json::to_string(&plan.redacted()).unwrap();
    assert!(!serialized.contains("SUPER_SECRET_123"));
    assert!(!serialized.contains("SECRET_BEARER_456"));
    assert!(serialized.contains("[REDIGIDO]"));
    assert!(serialized.contains("https://www.tiktok.com/@tiktok/video/7106594312292453675"));
}

#[tokio::test]
async fn test_tiktok_refresh_media_url_via_mock_http() {
    struct SinglePageHttp(String, Vec<u8>);
    #[async_trait::async_trait]
    impl savor_extractor_sdk::ExtractorHttpClient for SinglePageHttp {
        async fn get(
            &self,
            request: savor_extractor_sdk::ExtractorHttpRequest,
        ) -> Result<savor_extractor_sdk::ExtractorHttpResponse, savor_domain::errors::ExtractError>
        {
            assert_eq!(request.url, self.0);
            Ok(savor_extractor_sdk::ExtractorHttpResponse {
                status_code: 200,
                headers: BTreeMap::new(),
                body: self.1.clone(),
                final_url: self.0.clone(),
            })
        }
    }

    let raw_json = fs::read_to_string(
        get_workspace_root()
            .join("fixtures")
            .join("extractors")
            .join("tiktok")
            .join("video_standard_ssr.json"),
    )
    .unwrap();
    let html = format!(
        "<html><script id=\"__UNIVERSAL_DATA_FOR_REHYDRATION__\">{raw_json}</script></html>"
    );
    let http = SinglePageHttp(
        "https://www.tiktok.com/@_/video/7106594312292453675".to_string(),
        html.into_bytes(),
    );
    let extractor = TikTokExtractor::new();
    let identity = savor_domain::resource::ResourceIdentity::new(
        savor_domain::identifiers::PlatformId::parse("tiktok").unwrap(),
        savor_domain::identifiers::ExtractorId::parse("tiktok").unwrap(),
        savor_domain::identifiers::ContentId::parse("7106594312292453675").unwrap(),
    );
    let req = RefreshRequest::new(
        identity,
        MediaUrl::parse("https://v16-webapp-prime.tiktok.com/video/old.mp4").unwrap(),
        "video-adapt_lowest_1080_1",
    );
    let refreshed = extractor
        .refresh_media_url(
            ExtractContext {
                http: &http,
                ..ExtractContext::default()
            },
            req,
        )
        .await
        .unwrap();
    assert!(refreshed
        .media_url
        .as_str()
        .contains("v16-webapp-prime.tiktok.com"));
}
