#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Correções da auditoria do baixador HLS (achados 1 a 15). Sem rede: cliente que responde por
//! URL (com fila por URL e gancho por pedido), backend de junção falso e captura de avisos.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tempfile::tempdir;

use savor_domain::errors::{DownloadError, MediaError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::ids::{ArtifactId, JobId, PlanId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::policies::FormatPolicy;
use savor_domain::urls::MediaUrl;
use savor_download::aes128::encrypt_aes_128_cbc;
use savor_download::hls::{HlsDownloader, InMemoryFragmentStore};
use savor_download::{CancelMode, CancellationToken, Downloader, PauseToken, TransferContext};
use savor_media::hls::model::{HlsMediaPlaylist, HlsPlaylist};
use savor_media::hls::parser::parse_hls_playlist;
use savor_media::hls::selector::HlsSelectionCriteria;
use savor_media::{MediaBackend, MediaOperation, MediaOutput, MediaProbe};
use savor_net::http_client::{HttpClient, HttpRequest, HttpResponse};
use savor_net::RetryPolicy;

// ─── Cliente que responde por URL ────────────────────────────────────────────────────────────────

type Hook = Box<dyn Fn(&HttpRequest) + Send + Sync>;

/// Cada URL tem uma fila de respostas; a última se repete. URL sem resposta dá 404.
#[derive(Default)]
struct Script {
    routes: Mutex<HashMap<String, VecDeque<HttpResponse>>>,
    hooks: Mutex<HashMap<String, Hook>>,
    requests: Mutex<Vec<HttpRequest>>,
}

impl Script {
    fn ok(&self, url: &str, body: impl AsRef<[u8]>) {
        self.push(url, HttpResponse::new(200, url, body.as_ref().to_vec()));
    }

    fn push(&self, url: &str, resp: HttpResponse) {
        self.routes
            .lock()
            .unwrap()
            .entry(url.to_string())
            .or_default()
            .push_back(resp);
    }

    fn on(&self, url: &str, hook: impl Fn(&HttpRequest) + Send + Sync + 'static) {
        self.hooks
            .lock()
            .unwrap()
            .insert(url.to_string(), Box::new(hook));
    }

    fn count(&self, url: &str) -> usize {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.url == url)
            .count()
    }

    fn ranges(&self, url: &str) -> Vec<Option<String>> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.url == url)
            .map(|r| r.headers.get("Range").map(str::to_string))
            .collect()
    }
}

#[async_trait]
impl HttpClient for Script {
    async fn send(&self, request: HttpRequest) -> SavorResult<HttpResponse> {
        self.requests.lock().unwrap().push(request.clone());
        if let Some(hook) = self.hooks.lock().unwrap().get(&request.url) {
            hook(&request);
        }
        let mut routes = self.routes.lock().unwrap();
        Ok(match routes.get_mut(&request.url) {
            Some(queue) if queue.len() > 1 => queue.pop_front().unwrap(),
            Some(queue) if !queue.is_empty() => queue[0].clone(),
            _ => HttpResponse::new(404, &request.url, Vec::new()),
        })
    }
}

// ─── Captura de avisos (tracing::warn!) ──────────────────────────────────────────────────────────

#[derive(Clone, Default)]
struct WarnCapture {
    messages: Arc<Mutex<Vec<String>>>,
}

struct Collect(String);

impl tracing::field::Visit for Collect {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let _ = write!(self.0, "{}={:?} ", field.name(), value);
    }
}

impl tracing::Subscriber for WarnCapture {
    fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        if *event.metadata().level() == tracing::Level::WARN {
            let mut collect = Collect(String::new());
            event.record(&mut collect);
            self.messages.lock().unwrap().push(collect.0);
        }
    }
    fn enter(&self, _span: &tracing::span::Id) {}
    fn exit(&self, _span: &tracing::span::Id) {}
}

// ─── Auxiliares ──────────────────────────────────────────────────────────────────────────────────

fn media(text: &str) -> HlsMediaPlaylist {
    match parse_hls_playlist(text).unwrap() {
        HlsPlaylist::Media(m) => m,
        HlsPlaylist::Master(_) => panic!("esperava playlist de mídia"),
    }
}

fn downloader(client: &Arc<Script>) -> HlsDownloader {
    HlsDownloader::new(client.clone() as Arc<dyn HttpClient>)
        .with_retry_policy(RetryPolicy::disabled())
        .with_live_poll_interval(Duration::from_millis(1))
}

fn artifact(url: &str) -> PlannedArtifact {
    let format = MediaFormat::new("hls", "mp4", MediaKind::Video, Protocol::Hls);
    PlannedArtifact::new(
        PlanId::new(),
        MediaUrl::parse(url).unwrap(),
        format,
        "saida.mp4",
    )
}

fn staged(ctx: &TransferContext<'_>, artifact: &PlannedArtifact) -> PathBuf {
    ctx.staging_area(JobId::from_uuid(*artifact.plan_id.as_uuid()))
        .staged_artifact_path(artifact.id)
}

fn job_dir(ctx: &TransferContext<'_>, artifact: &PlannedArtifact) -> PathBuf {
    ctx.staging_area(JobId::from_uuid(*artifact.plan_id.as_uuid()))
        .job_dir()
        .to_path_buf()
}

fn frag_files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .map(|n| n.to_string_lossy().starts_with("frag_"))
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn code_of(err: &DownloadError) -> String {
    match err {
        DownloadError::Core(e) => e.code.as_str().to_string(),
        other => format!("{other:?}"),
    }
}

const B: &str = "https://cdn.example.com/h/";

fn u(name: &str) -> String {
    format!("{B}{name}")
}

#[tokio::test]
async fn live_edge_skips_expired_history_and_keeps_new_segments() {
    let client = Arc::new(Script::default());
    let url = u("live.m3u8");
    let mut manifest = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nexpired.ts\n".to_string();
    for i in 1..=5 {
        manifest.push_str(&format!("#EXTINF:1.99,\ns{i}.ts\n"));
        client.ok(&u(&format!("s{i}.ts")), [i]);
        if i == 3 || i == 5 {
            client.ok(&url, &manifest);
        }
    }
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let mut art = artifact(&url);
    art.format.extra = Some(serde_json::json!({"hls_start_at_live_edge": true}));
    art.format.http_headers = Some(HashMap::from([("Referer".into(), B.into())]));
    downloader(&client)
        .with_max_live_polls(2)
        .with_max_live_duration(Duration::from_secs(8))
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    assert_eq!(std::fs::read(staged(&ctx, &art)).unwrap(), [1, 2, 3, 4]);
    assert_eq!(client.count(&u("expired.ts")), 0);
    assert!(client
        .requests
        .lock()
        .unwrap()
        .iter()
        .all(|r| r.headers.get("Referer") == Some(B)));
}

// ─── Achado 2: erro ao atualizar a playlist live não joga fora o que já foi baixado ─────────────

#[tokio::test]
async fn f2_live_refresh_error_keeps_downloaded_segments() {
    let client = Arc::new(Script::default());
    let live = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:2,\ns0.ts\n#EXTINF:2,\ns1.ts\n";
    client.ok(&u("live.m3u8"), live);
    client.push(
        &u("live.m3u8"),
        HttpResponse::new(410, u("live.m3u8"), Vec::new()),
    );
    client.ok(&u("s0.ts"), "S0_");
    client.ok(&u("s1.ts"), "S1_");

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(&u("live.m3u8"));
    let report = downloader(&client)
        .with_max_live_polls(5)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    assert_eq!(std::fs::read(staged(&ctx, &art)).unwrap(), b"S0_S1_");
    assert_eq!(report.bytes_transferred, 6);
}

#[tokio::test]
async fn hls_missing_segment_reports_status_without_temporary_address() {
    let client = Arc::new(Script::default());
    let manifest = u("vod.m3u8");
    let segment = "https://media.dmcdn.net/temporary/video.ts";
    client.ok(
        &manifest,
        format!("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\n{segment}\n#EXT-X-ENDLIST\n"),
    );
    client.push(segment, HttpResponse::new(404, segment, Vec::new()));
    let temp = tempdir().unwrap();
    let err = downloader(&client)
        .transfer(
            TransferContext::new(temp.path(), temp.path()),
            artifact(&manifest),
        )
        .await
        .unwrap_err()
        .to_savor_error();
    assert_eq!(err.code.as_str(), "HLS_SEGMENT_FETCH_FAILED");
    assert_eq!(err.technical_context.as_deref(), Some("404"));
    assert!(!err.user_message.contains("temporary"));
}

#[tokio::test]
async fn f2_live_refresh_error_with_nothing_downloaded_is_still_error() {
    let client = Arc::new(Script::default());
    // Janela inicial vazia, depois a playlist some.
    client.ok(
        &u("live.m3u8"),
        "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n",
    );
    client.push(
        &u("live.m3u8"),
        HttpResponse::new(404, u("live.m3u8"), Vec::new()),
    );
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let err = downloader(&client)
        .with_max_live_polls(5)
        .transfer(ctx, artifact(&u("live.m3u8")))
        .await
        .unwrap_err();
    assert_eq!(code_of(&err), "HLS_MANIFEST_FETCH_FAILED");
}

// ─── Achado 3: parada graciosa durante a atualização não pede fragmento que não foi baixado ──────

#[tokio::test]
async fn f3_graceful_stop_during_refresh_finishes_with_downloaded() {
    let client = Arc::new(Script::default());
    let w1 = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:2,\ns0.ts\n";
    let w2 = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:2,\ns0.ts\n#EXTINF:2,\ns1.ts\n";
    client.ok(&u("live.m3u8"), w1);
    client.ok(&u("live.m3u8"), w1);
    client.ok(&u("live.m3u8"), w2);
    client.ok(&u("s0.ts"), "S0_");
    client.ok(&u("s1.ts"), "S1_");

    let token = CancellationToken::new();
    let calls = Arc::new(Mutex::new(0usize));
    {
        let token = token.clone();
        let calls = calls.clone();
        // 1º pedido: transfer(); 2º: primeira atualização; 3º: atualização com s1 → Ctrl-C.
        client.on(&u("live.m3u8"), move |_| {
            let mut n = calls.lock().unwrap();
            *n += 1;
            if *n == 3 {
                token.cancel(CancelMode::Graceful);
            }
        });
    }

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path()).with_cancellation_token(token);
    let art = artifact(&u("live.m3u8"));
    let report = downloader(&client)
        .with_max_live_polls(10)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    assert_eq!(std::fs::read(staged(&ctx, &art)).unwrap(), b"S0_");
    assert_eq!(report.bytes_transferred, 3);
    assert_eq!(client.count(&u("s1.ts")), 0);
}

// ─── Achado 4: EXT-X-MAP regravado ao voltar para um init já visto (A → B → A) ────────────────────

#[tokio::test]
async fn f4_init_rewritten_when_switching_back_to_seen_map() {
    let client = Arc::new(Script::default());
    let pl = media(
        "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:2\n\
         #EXT-X-MAP:URI=\"a.mp4\"\n#EXTINF:2,\ns1.m4s\n\
         #EXT-X-DISCONTINUITY\n#EXT-X-MAP:URI=\"b.mp4\"\n#EXTINF:2,\ns2.m4s\n\
         #EXT-X-DISCONTINUITY\n#EXT-X-MAP:URI=\"a.mp4\"\n#EXTINF:2,\ns3.m4s\n#EXT-X-ENDLIST\n",
    );
    client.ok(&u("a.mp4"), "IA_");
    client.ok(&u("b.mp4"), "IB_");
    client.ok(&u("s1.m4s"), "S1_");
    client.ok(&u("s2.m4s"), "S2_");
    client.ok(&u("s3.m4s"), "S3_");

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let (job, art) = (JobId::new(), ArtifactId::new());
    downloader(&client)
        .download_vod_playlist(&ctx, art, job, &pl, &u("v.m3u8"))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(ctx.staging_area(job).staged_artifact_path(art)).unwrap(),
        b"IA_S1_IB_S2_IA_S3_"
    );
}

// ─── Achado 5: URL relativa resolvida contra a URL final depois do redirecionamento ─────────────

#[tokio::test]
async fn f5_relative_uris_resolve_against_final_url_after_redirect() {
    let client = Arc::new(Script::default());
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000,RESOLUTION=640x360\nv/media.m3u8\n";
    let pl = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\ns0.ts\n#EXT-X-ENDLIST\n";
    // master: a.example/m/master.m3u8 → redireciona para cdn1.example/h/master.m3u8
    client.push(
        "https://a.example/m/master.m3u8",
        HttpResponse::new(
            200,
            "https://cdn1.example/h/master.m3u8",
            master.as_bytes().to_vec(),
        ),
    );
    // variante relativa à URL final da master; ela própria redireciona para cdn2.
    client.push(
        "https://cdn1.example/h/v/media.m3u8",
        HttpResponse::new(
            200,
            "https://cdn2.example/z/media.m3u8",
            pl.as_bytes().to_vec(),
        ),
    );
    client.ok("https://cdn2.example/z/s0.ts", "S0_");

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact("https://a.example/m/master.m3u8");
    downloader(&client)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    assert_eq!(std::fs::read(staged(&ctx, &art)).unwrap(), b"S0_");
}

#[tokio::test]
async fn f5_live_refresh_uses_final_url_of_the_refresh() {
    let client = Arc::new(Script::default());
    let w1 = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:2,\ns0.ts\n";
    let w2 = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:2,\ns0.ts\n#EXTINF:2,\ns1.ts\n#EXT-X-ENDLIST\n";
    client.ok(&u("live.m3u8"), w1);
    client.push(
        &u("live.m3u8"),
        HttpResponse::new(
            200,
            "https://edge.example/x/live.m3u8",
            w2.as_bytes().to_vec(),
        ),
    );
    client.ok(&u("s0.ts"), "S0_");
    client.ok("https://edge.example/x/s1.ts", "S1_");

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(&u("live.m3u8"));
    downloader(&client)
        .with_max_live_polls(5)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    assert_eq!(std::fs::read(staged(&ctx, &art)).unwrap(), b"S0_S1_");
}

// ─── Achado 6: servidor que ignora Range ─────────────────────────────────────────────────────────

fn byterange_playlist() -> HlsMediaPlaylist {
    media(
        "#EXTM3U\n#EXT-X-VERSION:4\n#EXT-X-TARGETDURATION:2\n\
         #EXT-X-BYTERANGE:4@2\n#EXTINF:2,\nfile.ts\n#EXT-X-ENDLIST\n",
    )
}

#[tokio::test]
async fn f6_full_body_200_for_range_is_sliced() {
    let client = Arc::new(Script::default());
    client.ok(&u("file.ts"), "0123456789");
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let (job, art) = (JobId::new(), ArtifactId::new());
    downloader(&client)
        .download_vod_playlist(&ctx, art, job, &byterange_playlist(), &u("v.m3u8"))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(ctx.staging_area(job).staged_artifact_path(art)).unwrap(),
        b"2345"
    );
}

#[tokio::test]
async fn f6_short_200_for_range_is_error() {
    let client = Arc::new(Script::default());
    client.ok(&u("file.ts"), "0123");
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let err = downloader(&client)
        .download_vod_playlist(
            &ctx,
            ArtifactId::new(),
            JobId::new(),
            &byterange_playlist(),
            &u("v.m3u8"),
        )
        .await
        .unwrap_err();
    assert_eq!(code_of(&err), "HLS_SEGMENT_RANGE_MISMATCH");
}

#[tokio::test]
async fn f6_206_with_wrong_length_is_error() {
    let client = Arc::new(Script::default());
    client.push(
        &u("file.ts"),
        HttpResponse::new(206, u("file.ts"), b"23".to_vec()),
    );
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let err = downloader(&client)
        .download_vod_playlist(
            &ctx,
            ArtifactId::new(),
            JobId::new(),
            &byterange_playlist(),
            &u("v.m3u8"),
        )
        .await
        .unwrap_err();
    assert_eq!(code_of(&err), "HLS_SEGMENT_RANGE_MISMATCH");
}

// ─── Achado 7: buraco na live avisa; MEDIA-SEQUENCE reiniciada não pula pedaços novos ───────────

#[tokio::test]
async fn f7_live_gap_is_warned_with_lost_count() {
    let capture = WarnCapture::default();
    let _guard = tracing::subscriber::set_default(capture.clone());

    let client = Arc::new(Script::default());
    let w1 = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:2,\ns0.ts\n#EXTINF:2,\ns1.ts\n";
    let w2 = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:5\n#EXTINF:2,\ns5.ts\n#EXTINF:2,\ns6.ts\n#EXT-X-ENDLIST\n";
    client.ok(&u("live.m3u8"), w1);
    client.ok(&u("live.m3u8"), w2);
    for i in [0, 1, 5, 6] {
        client.ok(&u(&format!("s{i}.ts")), format!("S{i}_"));
    }
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(&u("live.m3u8"));
    downloader(&client)
        .with_max_live_polls(5)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    assert_eq!(std::fs::read(staged(&ctx, &art)).unwrap(), b"S0_S1_S5_S6_");
    let warns = capture.messages.lock().unwrap().clone();
    assert!(
        warns.iter().any(|w| w.contains("lost=3")),
        "esperava aviso de 3 pedaços perdidos: {warns:?}"
    );
}

#[tokio::test]
async fn f7_media_sequence_reset_with_reused_uris_downloads_new_segments() {
    let client = Arc::new(Script::default());
    let w1 = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:2,\nseg0.ts\n#EXTINF:2,\nseg1.ts\n";
    let w2 = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:2\n#EXTINF:2,\nseg2.ts\n#EXTINF:2,\nseg3.ts\n";
    // Codificador reiniciado: MEDIA-SEQUENCE volta a 0 e os nomes se repetem com conteúdo novo.
    let w3 = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:2,\nseg0.ts\n#EXTINF:2,\nseg1.ts\n#EXT-X-ENDLIST\n";
    client.ok(&u("live.m3u8"), w1);
    client.ok(&u("live.m3u8"), w2);
    client.ok(&u("live.m3u8"), w3);
    client.ok(&u("seg0.ts"), "S0_");
    client.ok(&u("seg0.ts"), "N0_");
    client.ok(&u("seg1.ts"), "S1_");
    client.ok(&u("seg1.ts"), "N1_");
    client.ok(&u("seg2.ts"), "S2_");
    client.ok(&u("seg3.ts"), "S3_");
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(&u("live.m3u8"));
    downloader(&client)
        .with_max_live_polls(10)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(staged(&ctx, &art)).unwrap(),
        b"S0_S1_S2_S3_N0_N1_"
    );
}

// ─── Achados 8 e 9: init cifrado e IV de 128 bits ────────────────────────────────────────────────

const KEY: [u8; 16] = *b"0123456789abcdef";
const IV_HEX: &str = "0x000102030405060708090A0B0C0D0E0F";
const IV: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

#[tokio::test]
async fn f8_init_encrypted_with_key_in_effect_is_decrypted() {
    let client = Arc::new(Script::default());
    // A chave aparece antes do EXT-X-MAP: o init também é cifrado (RFC 8216 4.3.2.5).
    let pl = media(&format!(
        "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:2\n\
         #EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\",IV={IV_HEX}\n\
         #EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2,\ns0.m4s\n#EXT-X-ENDLIST\n"
    ));
    client.ok(&u("k.bin"), KEY);
    client.ok(
        &u("init.mp4"),
        encrypt_aes_128_cbc(&KEY, &IV, b"INIT_SECTION_PLAIN"),
    );
    client.ok(
        &u("s0.m4s"),
        encrypt_aes_128_cbc(&KEY, &IV, b"SEGMENT_ZERO"),
    );
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let (job, art) = (JobId::new(), ArtifactId::new());
    downloader(&client)
        .download_vod_playlist(&ctx, art, job, &pl, &u("v.m3u8"))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(ctx.staging_area(job).staged_artifact_path(art)).unwrap(),
        b"INIT_SECTION_PLAINSEGMENT_ZERO"
    );
}

#[tokio::test]
async fn f8_map_before_key_stays_plain() {
    let client = Arc::new(Script::default());
    let pl = media(&format!(
        "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:2\n\
         #EXT-X-MAP:URI=\"init.mp4\"\n\
         #EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\",IV={IV_HEX}\n\
         #EXTINF:2,\ns0.m4s\n#EXT-X-ENDLIST\n"
    ));
    client.ok(&u("k.bin"), KEY);
    client.ok(&u("init.mp4"), "PLAIN_INIT");
    client.ok(
        &u("s0.m4s"),
        encrypt_aes_128_cbc(&KEY, &IV, b"SEGMENT_ZERO"),
    );
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let (job, art) = (JobId::new(), ArtifactId::new());
    downloader(&client)
        .download_vod_playlist(&ctx, art, job, &pl, &u("v.m3u8"))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(ctx.staging_area(job).staged_artifact_path(art)).unwrap(),
        b"PLAIN_INITSEGMENT_ZERO"
    );
}

#[tokio::test]
async fn f8_encrypted_init_without_iv_is_clear_error() {
    let client = Arc::new(Script::default());
    let pl = media(
        "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:2\n\
         #EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\"\n\
         #EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2,\ns0.m4s\n#EXT-X-ENDLIST\n",
    );
    client.ok(&u("k.bin"), KEY);
    client.ok(&u("init.mp4"), encrypt_aes_128_cbc(&KEY, &IV, b"INIT"));
    client.ok(&u("s0.m4s"), encrypt_aes_128_cbc(&KEY, &IV, b"SEG"));
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let err = downloader(&client)
        .download_vod_playlist(&ctx, ArtifactId::new(), JobId::new(), &pl, &u("v.m3u8"))
        .await
        .unwrap_err();
    assert_eq!(code_of(&err), "HLS_INIT_KEY_IV_MISSING");
}

#[tokio::test]
async fn f9_iv_uses_full_64_bit_media_sequence() {
    let msn: u64 = (1u64 << 32) + 5;
    let client = Arc::new(Script::default());
    let pl = media(&format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:{msn}\n\
         #EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\"\n#EXTINF:2,\ns.ts\n#EXT-X-ENDLIST\n"
    ));
    let iv = u128::from(msn).to_be_bytes();
    client.ok(&u("k.bin"), KEY);
    client.ok(
        &u("s.ts"),
        encrypt_aes_128_cbc(&KEY, &iv, b"FIRST_BLOCK_16B_SECOND_BLOCK"),
    );
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let (job, art) = (JobId::new(), ArtifactId::new());
    downloader(&client)
        .download_vod_playlist(&ctx, art, job, &pl, &u("v.m3u8"))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(ctx.staging_area(job).staged_artifact_path(art)).unwrap(),
        b"FIRST_BLOCK_16B_SECOND_BLOCK"
    );
}

// ─── Achado 10: init órfão no fim quando o limite de duração da live é atingido ─────────────────

#[tokio::test]
async fn f10_no_orphan_init_when_live_limit_is_hit() {
    let client = Arc::new(Script::default());
    let live = "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:5\n#EXT-X-MEDIA-SEQUENCE:0\n\
                #EXT-X-MAP:URI=\"a.mp4\"\n#EXTINF:5,\ns0.m4s\n#EXTINF:5,\ns1.m4s\n\
                #EXT-X-DISCONTINUITY\n#EXT-X-MAP:URI=\"b.mp4\"\n#EXTINF:5,\ns2.m4s\n";
    client.ok(&u("live.m3u8"), live);
    client.ok(&u("a.mp4"), "IA_");
    client.ok(&u("b.mp4"), "IB_");
    client.ok(&u("s0.m4s"), "S0_");
    client.ok(&u("s1.m4s"), "S1_");
    client.ok(&u("s2.m4s"), "S2_");
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(&u("live.m3u8"));
    downloader(&client)
        .with_max_live_duration(Duration::from_secs(10))
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    assert_eq!(std::fs::read(staged(&ctx, &art)).unwrap(), b"IA_S0_S1_");
    assert_eq!(client.count(&u("b.mp4")), 0);
}

// ─── Achado 11: retomada por sequência de mídia + URI, conferindo tamanho e checksum ────────────

#[tokio::test]
async fn f11_live_resume_after_window_moved_does_not_mix_segments() {
    let client = Arc::new(Script::default());
    let store = Arc::new(InMemoryFragmentStore::new());
    let w1 = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:2,\ns0.ts\n#EXTINF:2,\ns1.ts\n";
    let w2 = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:1\n#EXTINF:2,\ns1.ts\n#EXTINF:2,\ns2.ts\n#EXT-X-ENDLIST\n";
    client.ok(&u("live.m3u8"), w1);
    client.ok(&u("live.m3u8"), w2);
    client.ok(&u("s0.ts"), "S0_");
    // 1ª execução: s1 falha (404) depois de s0 gravado.
    client.push(&u("s1.ts"), HttpResponse::new(404, u("s1.ts"), Vec::new()));
    client.ok(&u("s1.ts"), "S1_");
    client.ok(&u("s2.ts"), "S2_");

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(&u("live.m3u8"));
    let first = downloader(&client)
        .with_fragment_store(store.clone())
        .with_max_live_polls(5)
        .transfer(ctx.clone(), art.clone())
        .await;
    assert!(first.is_err());

    // 2ª execução (mesmo job): a janela andou; s0 não pode aparecer no lugar de s1.
    downloader(&client)
        .with_fragment_store(store.clone())
        .with_max_live_polls(5)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    assert_eq!(std::fs::read(staged(&ctx, &art)).unwrap(), b"S1_S2_");
}

fn three_segment_vod() -> HlsMediaPlaylist {
    media(
        "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n\
         #EXTINF:2,\ns0.ts\n#EXTINF:2,\ns1.ts\n#EXTINF:2,\ns2.ts\n#EXT-X-ENDLIST\n",
    )
}

#[tokio::test]
async fn f11_resume_reuses_verified_fragments_and_redownloads_tampered() {
    let client = Arc::new(Script::default());
    let store = Arc::new(InMemoryFragmentStore::new());
    client.ok(&u("s0.ts"), "S0_");
    client.ok(&u("s1.ts"), "S1_");
    client.push(&u("s2.ts"), HttpResponse::new(404, u("s2.ts"), Vec::new()));
    client.ok(&u("s2.ts"), "S2_");

    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let (job, art) = (JobId::new(), ArtifactId::new());
    let dl = downloader(&client).with_fragment_store(store.clone());
    assert!(dl
        .download_vod_playlist(&ctx, art, job, &three_segment_vod(), &u("v.m3u8"))
        .await
        .is_err());

    // Adultera um fragmento já gravado (mesmo tamanho, conteúdo diferente).
    let frags = frag_files(ctx.staging_area(job).job_dir());
    assert_eq!(frags.len(), 2, "esperava 2 fragmentos gravados: {frags:?}");
    let tampered = frags
        .iter()
        .find(|p| std::fs::read(p).unwrap() == b"S0_")
        .unwrap()
        .clone();
    std::fs::write(&tampered, b"XX_").unwrap();

    dl.download_vod_playlist(&ctx, art, job, &three_segment_vod(), &u("v.m3u8"))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(ctx.staging_area(job).staged_artifact_path(art)).unwrap(),
        b"S0_S1_S2_"
    );
    assert_eq!(
        client.count(&u("s0.ts")),
        2,
        "s0 adulterado é baixado de novo"
    );
    assert_eq!(client.count(&u("s1.ts")), 1, "s1 conferido é reaproveitado");
}

// ─── Achado 12: offset implícito de BYTERANGE entre atualizações da live ────────────────────────

#[tokio::test]
async fn f12_implicit_byterange_offset_carries_across_refreshes() {
    let client = Arc::new(Script::default());
    let w1 = "#EXTM3U\n#EXT-X-VERSION:4\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n\
              #EXT-X-BYTERANGE:3@0\n#EXTINF:2,\nall.ts\n#EXT-X-BYTERANGE:3\n#EXTINF:2,\nall.ts\n";
    let w2 = "#EXTM3U\n#EXT-X-VERSION:4\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:0\n\
              #EXT-X-BYTERANGE:3@0\n#EXTINF:2,\nall.ts\n#EXT-X-BYTERANGE:3\n#EXTINF:2,\nall.ts\n\
              #EXT-X-BYTERANGE:3\n#EXTINF:2,\nall.ts\n#EXT-X-ENDLIST\n";
    client.ok(&u("live.m3u8"), w1);
    client.ok(&u("live.m3u8"), w2);
    client.push(
        &u("all.ts"),
        HttpResponse::new(206, u("all.ts"), b"AAA".to_vec()),
    );
    client.push(
        &u("all.ts"),
        HttpResponse::new(206, u("all.ts"), b"BBB".to_vec()),
    );
    client.push(
        &u("all.ts"),
        HttpResponse::new(206, u("all.ts"), b"CCC".to_vec()),
    );
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(&u("live.m3u8"));
    downloader(&client)
        .with_max_live_polls(5)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    assert_eq!(
        client.ranges(&u("all.ts")),
        vec![
            Some("bytes=0-2".to_string()),
            Some("bytes=3-5".to_string()),
            Some("bytes=6-8".to_string())
        ]
    );
    assert_eq!(std::fs::read(staged(&ctx, &art)).unwrap(), b"AAABBBCCC");
}

#[tokio::test]
async fn live_edge_only_trims_the_initial_sliding_window_and_keeps_implicit_offsets() {
    for (flag, tag, seconds, expected) in [
        (Some(true), "", 15, 2..9), // 14 ou 16 s: empate fica no limite anterior.
        (Some(true), "", 1, 2..3),  // Nunca descartar o primeiro segmento por arredondamento.
        (None, "", 15, 0..8),
        (Some(false), "", 15, 0..8),
        (Some(true), "#EXT-X-PLAYLIST-TYPE:EVENT\n", 15, 0..8),
        (Some(true), "#EXT-X-ENDLIST\n", 1, 0..5),
    ] {
        let client = Arc::new(Script::default());
        for start in [0, 5] {
            let mut window = format!(
                "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:{start}\n\
                 #EXT-X-BYTERANGE:3@{}\n#EXTINF:2,\nall.ts\n",
                start * 3
            );
            window.push_str(&"#EXT-X-BYTERANGE:3\n#EXTINF:2,\nall.ts\n".repeat(4));
            window.push_str(tag);
            client.ok(&u("live.m3u8"), window);
        }
        client.push(
            &u("all.ts"),
            HttpResponse::new(206, u("all.ts"), vec![0; 3]),
        );
        let temp = tempdir().unwrap();
        let mut art = artifact(&u("live.m3u8"));
        art.format.extra =
            flag.map(|enabled| serde_json::json!({"hls_start_at_live_edge": enabled}));
        downloader(&client)
            .with_max_live_polls(2)
            .with_max_live_duration(Duration::from_secs(seconds))
            .transfer(TransferContext::new(temp.path(), temp.path()), art)
            .await
            .unwrap();
        let ranges: Vec<_> = expected
            .map(|i| Some(format!("bytes={}-{}", i * 3, i * 3 + 2)))
            .collect();
        assert_eq!(client.ranges(&u("all.ts")), ranges);
    }
}

// ─── Achado 13: pausa e cancelamento valem no meio de um VOD ────────────────────────────────────

#[tokio::test]
async fn f13_vod_cancel_mid_download_returns_cancelled() {
    let client = Arc::new(Script::default());
    client.ok(&u("s0.ts"), "S0_");
    client.ok(&u("s1.ts"), "S1_");
    client.ok(&u("s2.ts"), "S2_");
    let token = CancellationToken::new();
    {
        let token = token.clone();
        client.on(&u("s1.ts"), move |_| token.cancel(CancelMode::Graceful));
    }
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path()).with_cancellation_token(token);
    let err = downloader(&client)
        .download_vod_playlist(
            &ctx,
            ArtifactId::new(),
            JobId::new(),
            &three_segment_vod(),
            &u("v.m3u8"),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, DownloadError::Cancelled(_)), "{err:?}");
    assert_eq!(client.count(&u("s2.ts")), 0);
}

#[tokio::test]
async fn f13_vod_pause_mid_download_returns_paused() {
    let client = Arc::new(Script::default());
    client.ok(&u("s0.ts"), "S0_");
    client.ok(&u("s1.ts"), "S1_");
    client.ok(&u("s2.ts"), "S2_");
    let pause = PauseToken::new();
    {
        let pause = pause.clone();
        client.on(&u("s1.ts"), move |_| pause.pause());
    }
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path()).with_pause_token(pause);
    let err = downloader(&client)
        .download_vod_playlist(
            &ctx,
            ArtifactId::new(),
            JobId::new(),
            &three_segment_vod(),
            &u("v.m3u8"),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, DownloadError::Paused(_)), "{err:?}");
    assert_eq!(client.count(&u("s2.ts")), 0);
}

// ─── Achado 14: fragmentos apagados depois de juntados ──────────────────────────────────────────

#[tokio::test]
async fn f14_fragment_files_are_removed_after_success() {
    let client = Arc::new(Script::default());
    client.ok(&u("s0.ts"), "S0_");
    client.ok(&u("s1.ts"), "S1_");
    client.ok(&u("s2.ts"), "S2_");
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let (job, art) = (JobId::new(), ArtifactId::new());
    downloader(&client)
        .download_vod_playlist(&ctx, art, job, &three_segment_vod(), &u("v.m3u8"))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(ctx.staging_area(job).staged_artifact_path(art)).unwrap(),
        b"S0_S1_S2_"
    );
    let left = frag_files(ctx.staging_area(job).job_dir());
    assert!(left.is_empty(), "sobraram fragmentos: {left:?}");
}

// ─── Achado 1: vídeo e áudio separados vão para arquivos próprios e o ffmpeg junta ────────────

/// O que a junção recebeu: bytes do vídeo, bytes do áudio e o caminho de saída.
type SeenMerge = (Vec<u8>, Vec<u8>, PathBuf);

/// Backend falso: guarda o que recebeu para juntar e grava `output` (ou falha).
struct FakeMerge {
    seen: Mutex<Option<SeenMerge>>,
    output: Result<Vec<u8>, String>,
}

impl FakeMerge {
    fn writing(output: &[u8]) -> Self {
        Self {
            seen: Mutex::new(None),
            output: Ok(output.to_vec()),
        }
    }

    fn failing(message: &str) -> Self {
        Self {
            seen: Mutex::new(None),
            output: Err(message.to_string()),
        }
    }
}

#[async_trait]
impl MediaBackend for FakeMerge {
    async fn probe(&self, _input: &Path) -> Result<MediaProbe, MediaError> {
        Err(MediaError::ProcessingFailed("não usado".into()))
    }

    async fn execute(&self, operation: MediaOperation) -> Result<MediaOutput, MediaError> {
        let MediaOperation::MergeVideoAudio {
            video_path,
            audio_path,
            output_path,
        } = operation
        else {
            panic!("o HLS só pede MergeVideoAudio");
        };
        *self.seen.lock().unwrap() = Some((
            std::fs::read(&video_path).unwrap(),
            std::fs::read(&audio_path).unwrap(),
            output_path.clone(),
        ));
        match &self.output {
            Ok(bytes) => {
                std::fs::write(&output_path, bytes).unwrap();
                Ok(MediaOutput::new(output_path))
            }
            Err(message) => Err(MediaError::ProcessingFailed(message.clone())),
        }
    }
}

const MASTER_WITH_AUDIO: &str = "#EXTM3U\n\
    #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"en\",DEFAULT=YES,AUTOSELECT=YES,URI=\"a.m3u8\"\n\
    #EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1280x720,AUDIO=\"aud\"\nv.m3u8\n";

fn served_master_with_audio(client: &Script) {
    client.ok(&u("master.m3u8"), MASTER_WITH_AUDIO);
    client.ok(
        &u("v.m3u8"),
        "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:2\n#EXT-X-MAP:URI=\"vi.mp4\"\n\
         #EXTINF:2,\nv0.m4s\n#EXTINF:2,\nv1.m4s\n#EXT-X-ENDLIST\n",
    );
    client.ok(
        &u("a.m3u8"),
        "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:2\n#EXT-X-MAP:URI=\"ai.mp4\"\n\
         #EXTINF:2,\na0.m4s\n#EXTINF:2,\na1.m4s\n#EXT-X-ENDLIST\n",
    );
    client.ok(&u("vi.mp4"), "VI_");
    client.ok(&u("v0.m4s"), "V0_");
    client.ok(&u("v1.m4s"), "V1_");
    client.ok(&u("ai.mp4"), "AI_");
    client.ok(&u("a0.m4s"), "A0_");
    client.ok(&u("a1.m4s"), "A1_");
}

#[tokio::test]
async fn live_audio_rounding_does_not_append_an_extra_segment() {
    let client = Arc::new(Script::default());
    client.ok(&u("master.m3u8"), MASTER_WITH_AUDIO);
    for (track, duration) in [("v", "3"), ("a", "2.995374")] {
        let mut body = String::from("#EXTM3U\n#EXT-X-TARGETDURATION:3\n");
        for i in 0..4 {
            let file = format!("{track}{i}.ts");
            body.push_str(&format!("#EXTINF:{duration},\n{file}\n"));
            client.ok(&u(&file), track);
        }
        client.ok(&u(&format!("{track}.m3u8")), &body);
    }
    let merge = Arc::new(FakeMerge::writing(b"MERGED"));
    let temp = tempdir().unwrap();
    downloader(&client)
        .with_max_live_duration(Duration::from_secs(6))
        .with_media_backend(merge.clone())
        .transfer(
            TransferContext::new(temp.path(), temp.path()),
            artifact(&u("master.m3u8")),
        )
        .await
        .unwrap();
    let (video, audio, _) = merge.seen.lock().unwrap().clone().unwrap();
    assert_eq!(video, b"vv");
    assert_eq!(audio, b"aa");
}

#[tokio::test]
async fn f1_separate_audio_is_downloaded_apart_and_merged() {
    let client = Arc::new(Script::default());
    served_master_with_audio(&client);
    let merge = Arc::new(FakeMerge::writing(b"MERGED_MP4"));
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(&u("master.m3u8"));
    let report = downloader(&client)
        .with_media_backend(merge.clone() as Arc<dyn MediaBackend>)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();

    let (video, audio, output) = merge.seen.lock().unwrap().clone().unwrap();
    assert_eq!(video, b"VI_V0_V1_", "o arquivo de vídeo só tem vídeo");
    assert_eq!(audio, b"AI_A0_A1_", "o arquivo de áudio só tem áudio");
    assert_eq!(output.extension().unwrap(), "mp4", "fMP4 junta em mp4");

    let staged_path = staged(&ctx, &art);
    assert_eq!(std::fs::read(&staged_path).unwrap(), b"MERGED_MP4");
    assert_eq!(report.bytes_transferred, 10);
    assert_eq!(
        report.checksum_blake3.as_deref(),
        Some(blake3::hash(b"MERGED_MP4").to_hex().as_str())
    );
    let left = frag_files(&job_dir(&ctx, &art));
    assert!(left.is_empty(), "sobraram fragmentos: {left:?}");
}

#[tokio::test]
async fn f1_ts_variant_merges_into_mpegts() {
    let client = Arc::new(Script::default());
    client.ok(&u("master.m3u8"), MASTER_WITH_AUDIO);
    client.ok(
        &u("v.m3u8"),
        "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nv0.ts\n#EXT-X-ENDLIST\n",
    );
    client.ok(
        &u("a.m3u8"),
        "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\na0.aac\n#EXT-X-ENDLIST\n",
    );
    client.ok(&u("v0.ts"), "VIDEO");
    client.ok(&u("a0.aac"), "AUDIO");
    let merge = Arc::new(FakeMerge::writing(b"MERGED_TS"));
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(&u("master.m3u8"));
    downloader(&client)
        .with_media_backend(merge.clone() as Arc<dyn MediaBackend>)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    let (video, audio, output) = merge.seen.lock().unwrap().clone().unwrap();
    assert_eq!(video, b"VIDEO");
    assert_eq!(audio, b"AUDIO");
    assert_eq!(output.extension().unwrap(), "ts");
    assert_eq!(std::fs::read(staged(&ctx, &art)).unwrap(), b"MERGED_TS");
}

#[tokio::test]
async fn f1_merge_failure_is_clear_error_and_leaves_no_final_file() {
    let client = Arc::new(Script::default());
    served_master_with_audio(&client);
    let merge = Arc::new(FakeMerge::failing("ffmpeg saiu com código 1"));
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(&u("master.m3u8"));
    let err = downloader(&client)
        .with_media_backend(merge as Arc<dyn MediaBackend>)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap_err();
    assert_eq!(code_of(&err), "HLS_MERGE_FAILED");
    assert!(!staged(&ctx, &art).exists(), "nada pode ficar como final");
}

// ─── Item 15: critérios de seleção configuráveis; AudioOnly baixa só a rendition de áudio ───────

#[tokio::test]
async fn f15_audio_only_downloads_only_the_audio_rendition() {
    let client = Arc::new(Script::default());
    served_master_with_audio(&client);
    let merge = Arc::new(FakeMerge::writing(b"NUNCA"));
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(&u("master.m3u8"));
    let criteria = HlsSelectionCriteria {
        format_policy: FormatPolicy::AudioOnly,
        ..HlsSelectionCriteria::default()
    };
    let report = downloader(&client)
        .with_selection_criteria(criteria)
        .with_media_backend(merge.clone() as Arc<dyn MediaBackend>)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    assert_eq!(std::fs::read(staged(&ctx, &art)).unwrap(), b"AI_A0_A1_");
    assert_eq!(report.bytes_transferred, 9);
    assert!(merge.seen.lock().unwrap().is_none(), "só áudio não junta");
    assert_eq!(
        client.count(&u("v.m3u8")),
        0,
        "a variante de vídeo nem é pedida"
    );
    assert_eq!(client.count(&u("v0.m4s")), 0);
}

#[tokio::test]
async fn f15_default_criteria_keep_best_quality_video() {
    let client = Arc::new(Script::default());
    client.ok(
        &u("master.m3u8"),
        "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=500000,RESOLUTION=640x360\nlow.m3u8\n\
         #EXT-X-STREAM-INF:BANDWIDTH=3000000,RESOLUTION=1920x1080\nhigh.m3u8\n",
    );
    client.ok(
        &u("high.m3u8"),
        "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nh0.ts\n#EXT-X-ENDLIST\n",
    );
    client.ok(&u("h0.ts"), "HIGH");
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(&u("master.m3u8"));
    let dl = downloader(&client);
    assert_eq!(dl.selection_criteria(), &HlsSelectionCriteria::default());
    dl.transfer(ctx.clone(), art.clone()).await.unwrap();
    assert_eq!(std::fs::read(staged(&ctx, &art)).unwrap(), b"HIGH");
    assert_eq!(client.count(&u("low.m3u8")), 0);
}
