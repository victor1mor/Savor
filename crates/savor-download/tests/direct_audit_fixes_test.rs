#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Defeitos da auditoria no download direto e no commit atômico. Sem rede: cliente roteirizado
//! em sequência e relógio falso.

use std::collections::VecDeque;
use std::fs;
use std::pin::Pin;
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
use savor_download::commit::{
    AtomicCommitter, CommitJournalEntry, CommitState, ReconciliationOutcome,
};
use savor_download::http::HttpDownloader;
use savor_download::identity::RemoteIdentity;
use savor_download::{Downloader, StagingArea, TransferContext};
use savor_net::http_client::{
    HttpClient, HttpHeaders, HttpRequest, HttpResponse, HttpStreamResponse,
};
use savor_net::{AsyncSleeper, RetryPolicy};

// ---------------------------------------------------------------------------------------------
// Cliente roteirizado em sequência
// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
enum Step {
    /// Resposta inteira com status, corpo e cabeçalhos.
    Status(u16, Vec<u8>, Vec<(&'static str, String)>),
    /// Resposta que entrega o corpo parcial e cai com erro de transporte.
    Cut(u16, Vec<u8>, Vec<(&'static str, String)>),
}

#[derive(Default)]
struct Scripted {
    steps: Mutex<VecDeque<Step>>,
    ranges: Mutex<Vec<Option<String>>>,
}

impl Scripted {
    fn new(steps: Vec<Step>) -> Arc<Self> {
        Arc::new(Self {
            steps: Mutex::new(steps.into()),
            ranges: Mutex::new(Vec::new()),
        })
    }

    fn ranges(&self) -> Vec<Option<String>> {
        self.ranges.lock().unwrap().clone()
    }

    fn next(&self, request: &HttpRequest) -> Step {
        self.ranges
            .lock()
            .unwrap()
            .push(request.headers.get("Range").map(str::to_string));
        let mut steps = self.steps.lock().unwrap();
        if steps.len() > 1 {
            steps.pop_front().unwrap()
        } else {
            steps.front().cloned().expect("roteiro vazio")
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

#[async_trait]
impl HttpClient for Scripted {
    async fn send(&self, request: HttpRequest) -> SavorResult<HttpResponse> {
        match self.next(&request) {
            Step::Status(code, body, hs) | Step::Cut(code, body, hs) => {
                let mut r = HttpResponse::new(code, &request.url, body);
                r.headers = headers(&hs);
                Ok(r)
            }
        }
    }

    async fn send_stream(&self, request: HttpRequest) -> SavorResult<HttpStreamResponse> {
        match self.next(&request) {
            Step::Status(code, body, hs) => Ok(HttpStreamResponse {
                status_code: code,
                headers: headers(&hs),
                body: Box::pin(futures_util::stream::once(async move { Ok(body) })),
            }),
            Step::Cut(code, part, hs) => {
                let items: Vec<SavorResult<Vec<u8>>> = vec![
                    Ok(part),
                    Err(SavorError::network(
                        "HTTP_TRANSPORT",
                        "connection reset by peer (simulado)",
                    )),
                ];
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
struct NoSleep;

impl AsyncSleeper for NoSleep {
    fn sleep(&self, _duration: Duration) -> Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
        Box::pin(async {})
    }
}

fn downloader(client: Arc<Scripted>, retries: u32) -> HttpDownloader {
    HttpDownloader::new(client as Arc<dyn HttpClient>)
        .with_retry_policy(RetryPolicy::default().with_max_retries(retries))
        .with_retry_sleeper(Arc::new(NoSleep) as Arc<dyn AsyncSleeper>)
}

const FILE_URL: &str = "https://files.example.com/video.mp4";
const GV_URL: &str = "https://rr1.googlevideo.com/videoplayback?id=audit";

fn artifact(url: &str, expected: Option<u64>) -> PlannedArtifact {
    let format = MediaFormat::new("direct", "mp4", MediaKind::Video, Protocol::Direct);
    let mut artifact = PlannedArtifact::new(
        PlanId::new(),
        MediaUrl::parse(url).unwrap(),
        format,
        "v.mp4",
    );
    artifact.expected_size_bytes = expected;
    artifact
}

fn staging_of(ctx: &TransferContext<'_>, artifact: &PlannedArtifact) -> StagingArea {
    ctx.staging_area(JobId::from_uuid(*artifact.plan_id.as_uuid()))
}

fn identity(etag: Option<&str>, len: Option<u64>) -> RemoteIdentity {
    RemoteIdentity {
        content_length: len,
        etag: etag.map(str::to_string),
        last_modified: None,
        accept_ranges: true,
    }
}

fn hex(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}

// ---------------------------------------------------------------------------------------------
// Achado 2: tamanho do plano é só estimativa, nunca limite de integridade
// ---------------------------------------------------------------------------------------------

/// Resposta 200 sem Content-Length (chunked/HTTP2) com corpo MENOR que o tamanho do plano: o
/// corpo que termina normalmente está completo.
#[tokio::test]
async fn body_without_content_length_shorter_than_plan_is_complete() {
    let client = Scripted::new(vec![Step::Status(200, b"0123456789".to_vec(), Vec::new())]);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(FILE_URL, Some(20));
    let report = downloader(client.clone(), 3)
        .transfer(ctx.clone(), art.clone())
        .await
        .unwrap();
    assert_eq!(report.bytes_transferred, 10);
    assert_eq!(client.ranges(), vec![None]);
    assert_eq!(
        fs::read(staging_of(&ctx, &art).staged_artifact_path(art.id)).unwrap(),
        b"0123456789"
    );
}

/// Resposta 200 sem Content-Length com corpo MAIOR que o tamanho do plano.
#[tokio::test]
async fn body_without_content_length_longer_than_plan_is_complete() {
    let client = Scripted::new(vec![Step::Status(200, b"0123456789".to_vec(), Vec::new())]);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(FILE_URL, Some(5));
    let report = downloader(client.clone(), 3)
        .transfer(ctx, art)
        .await
        .unwrap();
    assert_eq!(report.bytes_transferred, 10);
    assert_eq!(
        report.checksum_blake3.as_deref(),
        Some(hex(b"0123456789").as_str())
    );
}

/// Com Content-Length do servidor, corpo curto continua sendo queda a retomar.
#[tokio::test]
async fn body_shorter_than_server_content_length_still_resumes() {
    let client = Scripted::new(vec![
        Step::Status(
            200,
            b"01234".to_vec(),
            vec![
                ("Content-Length", "10".to_string()),
                ("ETag", "\"v1\"".to_string()),
            ],
        ),
        Step::Status(
            206,
            b"56789".to_vec(),
            vec![
                ("Content-Range", "bytes 5-9/10".to_string()),
                ("ETag", "\"v1\"".to_string()),
            ],
        ),
    ]);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(FILE_URL, None);
    let report = downloader(client.clone(), 3)
        .transfer(ctx, art)
        .await
        .unwrap();
    assert_eq!(report.bytes_transferred, 10);
    assert_eq!(client.ranges(), vec![None, Some("bytes=5-".to_string())]);
}

// ---------------------------------------------------------------------------------------------
// Retomada do staging sem ctx.previous_identity
// ---------------------------------------------------------------------------------------------

/// Arquivo parcial no staging sem identidade salva (nem no contexto): recomeça do zero, sem
/// `Range`, porque não há como saber se os bytes são do mesmo recurso.
#[tokio::test]
async fn staged_partial_without_saved_identity_restarts_from_zero() {
    let client = Scripted::new(vec![Step::Status(
        200,
        b"NOVO".to_vec(),
        vec![("Content-Length", "4".to_string())],
    )]);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(FILE_URL, None);
    let staging = staging_of(&ctx, &art);
    staging.create_dirs().unwrap();
    fs::write(staging.staged_artifact_path(art.id), b"LIXO_ANTIGO").unwrap();

    downloader(client.clone(), 0)
        .transfer(ctx, art.clone())
        .await
        .unwrap();
    assert_eq!(client.ranges(), vec![None]);
    assert_eq!(
        fs::read(staging.staged_artifact_path(art.id)).unwrap(),
        b"NOVO"
    );
}

// ---------------------------------------------------------------------------------------------
// Achado 3: 416 com o arquivo já completo
// ---------------------------------------------------------------------------------------------

/// 416 com `Content-Range: bytes */10` e staging com exatamente 10 bytes da mesma identidade:
/// o download já estava completo; não apaga nem baixa de novo.
#[tokio::test]
async fn range_416_with_complete_staged_file_is_treated_as_done() {
    let client = Scripted::new(vec![
        Step::Status(
            416,
            Vec::new(),
            vec![
                ("Content-Range", "bytes */10".to_string()),
                ("ETag", "\"v1\"".to_string()),
            ],
        ),
        Step::Status(
            200,
            b"XXXXXXXXXX".to_vec(),
            vec![("Content-Length", "10".to_string())],
        ),
    ]);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(FILE_URL, None);
    let staging = staging_of(&ctx, &art);
    staging.create_dirs().unwrap();
    fs::write(staging.staged_artifact_path(art.id), b"0123456789").unwrap();
    staging
        .save_remote_identity(art.id, &identity(Some("\"v1\""), Some(10)))
        .unwrap();

    let report = downloader(client.clone(), 0)
        .transfer(ctx, art.clone())
        .await
        .unwrap();
    assert_eq!(client.ranges(), vec![Some("bytes=10-".to_string())]);
    assert_eq!(report.bytes_transferred, 10);
    assert_eq!(
        report.checksum_blake3.as_deref(),
        Some(hex(b"0123456789").as_str())
    );
    assert_eq!(
        fs::read(staging.staged_artifact_path(art.id)).unwrap(),
        b"0123456789"
    );
}

/// 416 cujo total não bate com o staging: recomeça do zero, como antes.
#[tokio::test]
async fn range_416_with_different_total_restarts_from_zero() {
    let client = Scripted::new(vec![
        Step::Status(
            416,
            Vec::new(),
            vec![("Content-Range", "bytes */12".to_string())],
        ),
        Step::Status(
            200,
            b"ABCDEFGHIJKL".to_vec(),
            vec![("Content-Length", "12".to_string())],
        ),
    ]);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(FILE_URL, None);
    let staging = staging_of(&ctx, &art);
    staging.create_dirs().unwrap();
    fs::write(staging.staged_artifact_path(art.id), b"0123456789").unwrap();
    staging
        .save_remote_identity(art.id, &identity(Some("\"v1\""), Some(10)))
        .unwrap();

    let report = downloader(client.clone(), 0)
        .transfer(ctx, art.clone())
        .await
        .unwrap();
    assert_eq!(client.ranges(), vec![Some("bytes=10-".to_string()), None]);
    assert_eq!(report.bytes_transferred, 12);
    assert_eq!(
        fs::read(staging.staged_artifact_path(art.id)).unwrap(),
        b"ABCDEFGHIJKL"
    );
}

// ---------------------------------------------------------------------------------------------
// Achado 4: identidade salva no staging tem prioridade sobre ctx.previous_identity
// ---------------------------------------------------------------------------------------------

/// A 1ª tentativa vê a identidade B (diferente da A do contexto), recomeça do zero, salva B e cai
/// no meio. A 2ª tentativa tem de comparar com B (staging), retomar com `Range` e terminar.
#[tokio::test]
async fn staging_identity_wins_over_stale_context_identity() {
    let b = |extra: Vec<(&'static str, String)>| {
        let mut h = vec![("ETag", "\"B\"".to_string())];
        h.extend(extra);
        h
    };
    let client = Scripted::new(vec![
        // Tentativa 1, pedido com Range sobre o parcial da versão A: servidor já está em B.
        Step::Status(
            206,
            b"56789".to_vec(),
            b(vec![("Content-Range", "bytes 5-9/10".to_string())]),
        ),
        // Recomeço do zero em B, cai depois de 4 bytes.
        Step::Cut(
            200,
            b"0123".to_vec(),
            b(vec![("Content-Length", "10".to_string())]),
        ),
        // Tentativa 2: retoma de 4 em B.
        Step::Status(
            206,
            b"456789".to_vec(),
            b(vec![("Content-Range", "bytes 4-9/10".to_string())]),
        ),
        // Só seria usada se a 2ª tentativa recomeçasse do zero de novo.
        Step::Status(
            200,
            b"0123456789".to_vec(),
            b(vec![("Content-Length", "10".to_string())]),
        ),
    ]);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path())
        .with_previous_identity(identity(Some("\"A\""), Some(10)));
    let art = artifact(FILE_URL, None);
    let staging = staging_of(&ctx, &art);
    staging.create_dirs().unwrap();
    fs::write(staging.staged_artifact_path(art.id), b"aaaaa").unwrap();
    staging
        .save_remote_identity(art.id, &identity(Some("\"A\""), Some(10)))
        .unwrap();

    let report = downloader(client.clone(), 3)
        .transfer(ctx, art.clone())
        .await
        .unwrap();
    assert_eq!(
        client.ranges(),
        vec![
            Some("bytes=5-".to_string()),
            None,
            Some("bytes=4-".to_string())
        ]
    );
    assert_eq!(report.bytes_transferred, 10);
    assert_eq!(
        fs::read(staging.staged_artifact_path(art.id)).unwrap(),
        b"0123456789"
    );
}

/// Sem identidade no staging, a do contexto ainda vale: parcial compatível retoma.
#[tokio::test]
async fn context_identity_applies_when_staging_has_none() {
    let client = Scripted::new(vec![Step::Status(
        206,
        b"56789".to_vec(),
        vec![
            ("Content-Range", "bytes 5-9/10".to_string()),
            ("ETag", "\"A\"".to_string()),
        ],
    )]);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path())
        .with_previous_identity(identity(Some("\"A\""), Some(10)));
    let art = artifact(FILE_URL, None);
    let staging = staging_of(&ctx, &art);
    staging.create_dirs().unwrap();
    fs::write(staging.staged_artifact_path(art.id), b"01234").unwrap();

    let report = downloader(client.clone(), 0)
        .transfer(ctx, art.clone())
        .await
        .unwrap();
    assert_eq!(client.ranges(), vec![Some("bytes=5-".to_string())]);
    assert_eq!(report.bytes_transferred, 10);
}

// ---------------------------------------------------------------------------------------------
// Achado 6: modo em blocos do googlevideo
// ---------------------------------------------------------------------------------------------

const CHUNK: usize = 5 * 1024 * 1024;

fn pattern(len: usize, salt: u8) -> Vec<u8> {
    (0..len).map(|i| ((i % 251) as u8) ^ salt).collect()
}

/// O total do Content-Range muda entre blocos (o recurso mudou no meio): erro, nunca emendar
/// pedaços de duas versões.
#[tokio::test]
async fn chunked_total_change_between_chunks_is_an_error() {
    let old = pattern(6_000_000, 0);
    let new = pattern(6_291_456, 7);
    let client = Scripted::new(vec![
        Step::Status(
            206,
            old[..CHUNK].to_vec(),
            vec![("Content-Range", format!("bytes 0-{}/6000000", CHUNK - 1))],
        ),
        Step::Status(
            206,
            new[CHUNK..].to_vec(),
            vec![(
                "Content-Range",
                format!("bytes {CHUNK}-{}/{}", new.len() - 1, new.len()),
            )],
        ),
    ]);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(GV_URL, Some(6_000_000));
    let result = downloader(client, 0).transfer(ctx, art).await;
    let err = result.expect_err("recurso mudou no meio; não pode emendar");
    assert!(format!("{err}").contains("REMOTE_CHANGED"), "{err}");
}

/// Pausa no modo em blocos e nova chamada: com identidade salva compatível, retoma do byte onde
/// parou em vez de recomeçar do zero.
#[tokio::test]
async fn chunked_resumes_from_staged_file_with_matching_identity() {
    let total = 2_000_000usize;
    let data = pattern(total, 3);
    let half = 1_000_000usize;
    let client = Scripted::new(vec![Step::Status(
        206,
        data[half..].to_vec(),
        vec![(
            "Content-Range",
            format!("bytes {half}-{}/{total}", total - 1),
        )],
    )]);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(GV_URL, Some(total as u64));
    let staging = staging_of(&ctx, &art);
    staging.create_dirs().unwrap();
    fs::write(staging.staged_artifact_path(art.id), &data[..half]).unwrap();
    staging
        .save_remote_identity(art.id, &identity(None, Some(total as u64)))
        .unwrap();

    let report = downloader(client.clone(), 0)
        .transfer(ctx, art.clone())
        .await
        .unwrap();
    assert_eq!(
        client.ranges(),
        vec![Some(format!("bytes={half}-{}", total - 1))]
    );
    assert_eq!(report.bytes_transferred, total as u64);
    assert_eq!(report.checksum_blake3.as_deref(), Some(hex(&data).as_str()));
    assert_eq!(
        fs::read(staging.staged_artifact_path(art.id)).unwrap(),
        data
    );
}

/// Retomada no modo em blocos com identidade salva que não bate (total mudou): recomeça do zero.
#[tokio::test]
async fn chunked_resume_with_changed_identity_restarts_from_zero() {
    let total = 2_000_000usize;
    let new_total = 2_500_000usize;
    let data = pattern(new_total, 9);
    let half = 1_000_000usize;
    let client = Scripted::new(vec![
        Step::Status(
            206,
            data[half..].to_vec(),
            vec![(
                "Content-Range",
                format!("bytes {half}-{}/{new_total}", new_total - 1),
            )],
        ),
        Step::Status(
            206,
            data.clone(),
            vec![(
                "Content-Range",
                format!("bytes 0-{}/{new_total}", new_total - 1),
            )],
        ),
    ]);
    let temp = tempdir().unwrap();
    let ctx = TransferContext::new(temp.path(), temp.path());
    let art = artifact(GV_URL, Some(total as u64));
    let staging = staging_of(&ctx, &art);
    staging.create_dirs().unwrap();
    fs::write(staging.staged_artifact_path(art.id), pattern(half, 1)).unwrap();
    staging
        .save_remote_identity(art.id, &identity(None, Some(total as u64)))
        .unwrap();

    let report = downloader(client.clone(), 0)
        .transfer(ctx, art.clone())
        .await
        .unwrap();
    let ranges = client.ranges();
    assert_eq!(ranges.len(), 2, "{ranges:?}");
    assert_eq!(
        ranges[1].as_deref().map(|r| r.starts_with("bytes=0-")),
        Some(true)
    );
    assert_eq!(report.bytes_transferred, new_total as u64);
    assert_eq!(
        fs::read(staging.staged_artifact_path(art.id)).unwrap(),
        data
    );
}

// ---------------------------------------------------------------------------------------------
// Achado 5: janela de crash no commit
// ---------------------------------------------------------------------------------------------

/// O processo morreu depois do hard_link e antes de apagar o staging: o destino já tem o mesmo
/// conteúdo. A reconciliação trata como publicado, apaga o staging e limpa o diário.
#[test]
fn reconcile_after_crash_between_link_and_remove_is_committed() {
    let temp = tempdir().unwrap();
    let staging = StagingArea::new(temp.path().join("staging"), JobId::new());
    staging.create_dirs().unwrap();
    let artifact_id = ArtifactId::new();
    let staged = staging.staged_artifact_path(artifact_id);
    fs::write(&staged, b"CONTEUDO_PUBLICADO").unwrap();
    let dest_dir = temp.path().join("dest");
    fs::create_dir_all(&dest_dir).unwrap();
    let destination = dest_dir.join("video.mp4");
    fs::copy(&staged, &destination).unwrap();

    let entry = CommitJournalEntry::new(
        staging.job_id(),
        artifact_id,
        &staged,
        &destination,
        Some(hex(b"CONTEUDO_PUBLICADO")),
        18,
    );
    assert_eq!(entry.state, CommitState::Pending);
    AtomicCommitter::save_journal_entry(&staging, &entry).unwrap();

    let reports = AtomicCommitter::reconcile_staging(&staging).unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].outcome, ReconciliationOutcome::AlreadyMoved);
    assert!(!staged.exists());
    assert!(!staging.staged_commit_journal_path(artifact_id).exists());
    assert_eq!(fs::read(&destination).unwrap(), b"CONTEUDO_PUBLICADO");
}

/// Destino com conteúdo DIFERENTE continua intocado e a reconciliação falha (nunca sobrescreve).
#[test]
fn reconcile_with_different_destination_never_overwrites() {
    let temp = tempdir().unwrap();
    let staging = StagingArea::new(temp.path().join("staging"), JobId::new());
    staging.create_dirs().unwrap();
    let artifact_id = ArtifactId::new();
    let staged = staging.staged_artifact_path(artifact_id);
    fs::write(&staged, b"NOVO").unwrap();
    let destination = temp.path().join("video.mp4");
    fs::write(&destination, b"ORIGINAL_DO_USUARIO").unwrap();
    let entry = CommitJournalEntry::new(
        staging.job_id(),
        artifact_id,
        &staged,
        &destination,
        Some(hex(b"NOVO")),
        4,
    );
    AtomicCommitter::save_journal_entry(&staging, &entry).unwrap();

    assert!(AtomicCommitter::reconcile_staging(&staging).is_err());
    assert_eq!(fs::read(&destination).unwrap(), b"ORIGINAL_DO_USUARIO");
    assert_eq!(fs::read(&staged).unwrap(), b"NOVO");
}

/// Commit repetido depois de uma publicação anterior que não conseguiu apagar o staging: o
/// destino já tem o mesmo conteúdo, então o commit é sucesso.
#[test]
fn commit_with_identical_destination_already_published_succeeds() {
    let temp = tempdir().unwrap();
    let staging = StagingArea::new(temp.path().join("staging"), JobId::new());
    staging.create_dirs().unwrap();
    let artifact_id = ArtifactId::new();
    let staged = staging.staged_artifact_path(artifact_id);
    fs::write(&staged, b"MESMO_CONTEUDO").unwrap();
    let destination = temp.path().join("video.mp4");
    fs::write(&destination, b"MESMO_CONTEUDO").unwrap();

    let published = AtomicCommitter::commit(
        &staging,
        artifact_id,
        &staged,
        &destination,
        Some(hex(b"MESMO_CONTEUDO")),
        14,
    )
    .unwrap();
    assert_eq!(published, destination);
    assert!(!staged.exists());
    assert!(!staging.staged_commit_journal_path(artifact_id).exists());
}
