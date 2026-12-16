#![deny(unsafe_code)]

//! Motor de download para playlists HLS (VOD e live) com suporte a segmentos, EXT-X-MAP,
//! EXT-X-BYTERANGE, AES-128, checkpoints de fragmento e transferência concorrente configurável.
//!
//! Master playlist com áudio em rendition separada (`EXT-X-MEDIA TYPE=AUDIO` com URI): vídeo e
//! áudio são baixados cada um para o seu arquivo e o ffmpeg junta os dois sem reencodar
//! (`MergeVideoAudio`), como no DASH.
//!
//! Identidade de um pedaço (para não baixar duas vezes na live e para retomar): sequência de
//! mídia + URI + intervalo de bytes, dentro de uma "época". A época muda quando a
//! `EXT-X-MEDIA-SEQUENCE` volta para trás (codificador reiniciado); aí um pedaço é novo se o par
//! URI + intervalo não estava na janela anterior, mesmo que o nome se repita.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use async_trait::async_trait;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use url::Url;

use savor_domain::errors::{DownloadError, SavorError};
use savor_domain::formats::MediaFormat;
use savor_domain::ids::{ArtifactId, JobId};
use savor_domain::job::{FragmentCheckpoint, FragmentStatus};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::policies::FormatPolicy;
use savor_domain::progress::{ProgressSnapshot, ProgressThrottleConfig, ProgressThrottler};
use savor_media::ffmpeg::FFmpegBackend;
use savor_media::hls::model::{HlsKey, HlsMap, HlsMasterPlaylist, HlsMediaPlaylist, HlsPlaylist};
use savor_media::hls::parser::parse_hls_playlist;
use savor_media::hls::selector::{select_hls_variant, HlsSelectionCriteria};
use savor_media::{MediaBackend, MediaOperation};
use savor_net::http_client::{HttpClient, HttpRequest};
use savor_net::{AsyncSleeper, RetryPolicy};

use crate::cancellation::{CancelMode, CancellationToken};
use crate::http::ProgressCallback;
use crate::pause::PauseToken;
use crate::retry::{seed_from, send_with_retry, FetchRetry};
use crate::{Downloader, StagingArea, TransferContext, TransferReport};

/// Interface abstrata para armazenamento e consulta de pontos de controle de fragmentos.
#[async_trait]
pub trait FragmentStore: Send + Sync {
    /// Busca todos os pontos de controle de fragmentos salvos para um job.
    async fn load_checkpoints(
        &self,
        job_id: JobId,
    ) -> Result<Vec<FragmentCheckpoint>, DownloadError>;

    /// Salva ou atualiza um ponto de controle de fragmento de forma idempotente.
    async fn save_checkpoint(&self, checkpoint: FragmentCheckpoint) -> Result<(), DownloadError>;
}

/// Implementação em memória thread-safe de `FragmentStore` para testes e execuções locais.
///
/// O ponto de controle é identificado pelo `id` (no HLS ele carrega faixa, sequência de mídia e
/// URI do pedaço; no DASH, o número do pedaço).
#[derive(Debug, Default)]
pub struct InMemoryFragmentStore {
    checkpoints: Mutex<HashMap<JobId, Vec<FragmentCheckpoint>>>,
}

impl InMemoryFragmentStore {
    /// Cria uma nova instância de `InMemoryFragmentStore`.
    pub fn new() -> Self {
        Self {
            checkpoints: Mutex::new(HashMap::new()),
        }
    }
}

#[async_trait]
impl FragmentStore for InMemoryFragmentStore {
    async fn load_checkpoints(
        &self,
        job_id: JobId,
    ) -> Result<Vec<FragmentCheckpoint>, DownloadError> {
        let guard = self.checkpoints.lock().map_err(|_| {
            DownloadError::Core(SavorError::storage(
                "MUTEX_POISONED",
                "Mutex de fragment checkpoints envenenado ao ler",
            ))
        })?;
        Ok(guard.get(&job_id).cloned().unwrap_or_default())
    }

    async fn save_checkpoint(&self, checkpoint: FragmentCheckpoint) -> Result<(), DownloadError> {
        let mut guard = self.checkpoints.lock().map_err(|_| {
            DownloadError::Core(SavorError::storage(
                "MUTEX_POISONED",
                "Mutex de fragment checkpoints envenenado ao gravar",
            ))
        })?;
        let vec = guard.entry(checkpoint.job_id).or_default();
        if let Some(existing) = vec.iter_mut().find(|c| c.id == checkpoint.id) {
            *existing = checkpoint;
        } else {
            vec.push(checkpoint);
        }
        Ok(())
    }
}

fn parse_hex_iv(hex_str: &str) -> Result<[u8; 16], DownloadError> {
    let clean = hex_str
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    if clean.len() != 32 {
        return Err(DownloadError::Core(SavorError::format(
            "HLS_KEY_IV_INVALID",
            format!(
                "IV em hex no HLS deve possuir 32 caracteres hexadecimais, obtido: '{hex_str}'"
            ),
        )));
    }
    let mut bytes = [0u8; 16];
    for i in 0..16 {
        bytes[i] = u8::from_str_radix(&clean[i * 2..i * 2 + 2], 16).map_err(|_| {
            DownloadError::Core(SavorError::format(
                "HLS_KEY_IV_INVALID",
                format!("Caractere hexadecimal inválido no IV: '{hex_str}'"),
            ))
        })?;
    }
    Ok(bytes)
}

/// IV implícito do AES-128 (RFC 8216 5.2): o número de sequência de mídia inteiro (64 bits)
/// como inteiro de 128 bits big-endian.
fn sequence_iv(seq: u64) -> [u8; 16] {
    u128::from(seq).to_be_bytes()
}

#[derive(Debug, Clone)]
struct ResolvedKeyInfo {
    key: [u8; 16],
    iv: [u8; 16],
}

/// Rótulos de faixa usados nos nomes de arquivo temporário e nos checkpoints.
const MAIN_TRACK: &str = "main";
const VIDEO_TRACK: &str = "video";
const AUDIO_TRACK: &str = "audio";

/// De quanto em quanto tempo a espera por um pedaço confere pausa e cancelamento.
const INTERRUPT_POLL: Duration = Duration::from_millis(100);

/// Um pedaço (init ou mídia) a baixar para o seu arquivo temporário.
#[derive(Debug, Clone)]
struct FragmentTask {
    /// Posição do pedaço na saída desta execução (vai para `FragmentCheckpoint::sequence`).
    order: u32,
    /// Identidade estável do pedaço (época + sequência de mídia + URI + intervalo).
    id: String,
    /// Nome para mensagens de erro.
    label: String,
    url: String,
    /// Intervalo pedido (início, fim inclusivo).
    range: Option<(u64, u64)>,
    key_info: Option<ResolvedKeyInfo>,
    path: PathBuf,
    is_init: bool,
}

/// Progresso somado entre as faixas de um mesmo download.
#[derive(Clone)]
struct SharedProgress {
    job_id: JobId,
    bytes: Arc<AtomicU64>,
    completed: Arc<AtomicU32>,
    throttler: Arc<Mutex<ProgressThrottler>>,
    callback: Option<ProgressCallback>,
}

impl SharedProgress {
    fn new(
        job_id: JobId,
        config: ProgressThrottleConfig,
        callback: Option<ProgressCallback>,
    ) -> Self {
        Self {
            job_id,
            bytes: Arc::new(AtomicU64::new(0)),
            completed: Arc::new(AtomicU32::new(0)),
            throttler: Arc::new(Mutex::new(ProgressThrottler::new(config))),
            callback,
        }
    }

    fn add_reused(&self, bytes: u64) {
        self.bytes.fetch_add(bytes, Ordering::SeqCst);
        self.completed.fetch_add(1, Ordering::SeqCst);
    }

    fn add_fragment(&self, bytes: u64, attempt: u32) {
        let cur_bytes = self.bytes.fetch_add(bytes, Ordering::SeqCst) + bytes;
        let cur_completed = self.completed.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(ref cb) = self.callback {
            let snap = ProgressSnapshot {
                job_id: self.job_id,
                bytes_downloaded: cur_bytes,
                total_bytes: None,
                speed_bps: None,
                eta_seconds: None,
                fragment_index: Some(cur_completed),
                total_fragments: None,
                attempt,
            };
            let emit = self
                .throttler
                .lock()
                .map(|mut t| t.process(&snap, SystemTime::now()))
                .unwrap_or(false);
            if emit {
                cb(&snap);
            }
        }
    }

    fn finish(&self, bytes: u64, fragments: u32) {
        if let Some(ref cb) = self.callback {
            cb(&ProgressSnapshot {
                job_id: self.job_id,
                bytes_downloaded: bytes,
                total_bytes: Some(bytes),
                speed_bps: None,
                eta_seconds: None,
                fragment_index: Some(fragments),
                total_fragments: Some(fragments),
                attempt: 1,
            });
        }
    }
}

/// O que uma faixa deve baixar e onde gravar o resultado.
struct TrackRequest<'a> {
    track: &'static str,
    playlist: &'a HlsMediaPlaylist,
    /// URL pedida de novo a cada atualização da live.
    request_url: &'a str,
    /// URL final (depois de redirecionamentos) da playlist atual: base das URIs relativas.
    base_url: &'a str,
    output: PathBuf,
}

/// Resultado de uma faixa já juntada no seu arquivo.
struct TrackOutcome {
    bytes: u64,
    checksum: String,
    fragments: u32,
}

/// O último segmento é baixado de novo para confirmar a sobreposição. Nenhuma URL é persistida.
#[derive(serde::Serialize, serde::Deserialize)]
struct LivePrefix {
    identity: String,
    checksum: String,
    tail_checksum: String,
    seconds_before_tail: f64,
    sequence: u64,
}

fn resume_mismatch() -> DownloadError {
    DownloadError::IntegrityCheckFailed(
        "Não foi possível confirmar a continuidade da live HLS. Parcial preservado.".into(),
    )
}

fn live_identity(
    request: &TrackRequest<'_>,
    format: &MediaFormat,
    job: JobId,
    fragment: &Path,
    time: (u64, f64, u64),
) -> Result<String, DownloadError> {
    let signature = serde_json::to_vec(&(
        job,
        request.request_url,
        request.base_url,
        &format.url,
        &format.format_id,
        &format.resolution,
        &format.bitrate,
        &format.vcodec,
        &format.acodec,
        fragment.file_name(),
        time,
    ))
    .map_err(|_| resume_mismatch())?;
    Ok(blake3::hash(&signature).to_hex().to_string())
}

/// Estado de uma faixa entre as atualizações da live.
struct TrackState {
    job_id: JobId,
    track: &'static str,
    job_dir: PathBuf,
    key_cache: HashMap<String, [u8; 16]>,
    /// Maior sequência de mídia já enfileirada na época atual.
    last_msn: Option<u64>,
    start_at_live_edge: bool,
    prev_media_sequence: Option<u64>,
    /// URI + intervalo de todos os pedaços da janela anterior.
    prev_window: HashSet<String>,
    /// Conta os reinícios da `EXT-X-MEDIA-SEQUENCE`.
    epoch: u32,
    /// EXT-X-MAP em vigor no último pedaço enfileirado.
    last_map: Option<String>,
    /// Pedaços prontos na ordem de saída (caminho, é init?).
    recorded: Vec<(PathBuf, bool)>,
    /// Período, duração e sequência de mídia de cada segmento de uma live TS simples.
    ts_timeline: Option<Vec<(u64, f64, u64)>>,
    queued_media_secs: f64,
    order: u32,
}

/// Como uma rodada de pedaços terminou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RoundEnd {
    Complete,
    /// Parada graciosa da live: fica com o que já foi baixado.
    Stopped,
}

/// O que fazer diante de pausa ou cancelamento.
enum Interrupt {
    /// Live com parada graciosa e algo já baixado: termina com o que tem.
    Finish,
    Fail(DownloadError),
}

/// Resultado de um pedaço baixado em segundo plano.
enum FragOutcome {
    Written,
    /// Pausa ou cancelamento chegou antes de o pedaço começar.
    Skipped,
}

enum Waited {
    Done(Result<FragOutcome, DownloadError>),
    Interrupted,
}

/// Tarefas de uma rodada; as que sobrarem são abortadas quando a rodada sai (erro, pausa,
/// cancelamento), para não continuarem pedindo ao CDN em segundo plano.
struct RoundHandles(Vec<Option<JoinHandle<Result<FragOutcome, DownloadError>>>>);

impl Drop for RoundHandles {
    fn drop(&mut self) {
        for handle in self.0.iter().flatten() {
            handle.abort();
        }
    }
}

/// Tudo o que a tarefa de um pedaço leva consigo.
struct FragmentJob {
    client: Arc<dyn HttpClient>,
    task: FragmentTask,
    user_agent: Option<String>,
    format: Option<MediaFormat>,
    store: Option<Arc<dyn FragmentStore>>,
    retry: FetchRetry,
    progress: SharedProgress,
    semaphore: Arc<Semaphore>,
    pause: Option<PauseToken>,
    cancel: Option<CancellationToken>,
    job_id: JobId,
    /// Marcado pelo primeiro pedaço que falha: os que ainda esperam vaga desistem.
    failed: Arc<AtomicBool>,
}

/// Motor de download HLS (VOD e Live).
#[derive(Clone)]
pub struct HlsDownloader {
    client: Arc<dyn HttpClient>,
    progress_callback: Option<ProgressCallback>,
    throttle_config: ProgressThrottleConfig,
    concurrency: usize,
    fragment_store: Option<Arc<dyn FragmentStore>>,
    live_poll_interval: Duration,
    max_live_polls: Option<usize>,
    max_live_duration: Option<Duration>,
    retry: FetchRetry,
    selection_criteria: HlsSelectionCriteria,
    media_backend: Option<Arc<dyn MediaBackend>>,
}

impl fmt::Debug for HlsDownloader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HlsDownloader")
            .field("throttle_config", &self.throttle_config)
            .field("concurrency", &self.concurrency)
            .field("has_fragment_store", &self.fragment_store.is_some())
            .field("has_progress_callback", &self.progress_callback.is_some())
            .field("live_poll_interval", &self.live_poll_interval)
            .field("max_live_polls", &self.max_live_polls)
            .field("max_live_duration", &self.max_live_duration)
            .field("retry", &self.retry)
            .field("selection_criteria", &self.selection_criteria)
            .field("has_media_backend", &self.media_backend.is_some())
            .finish()
    }
}

impl HlsDownloader {
    /// Cria uma nova instância de `HlsDownloader`.
    pub fn new(client: Arc<dyn HttpClient>) -> Self {
        Self {
            client,
            progress_callback: None,
            throttle_config: ProgressThrottleConfig::default(),
            concurrency: 1,
            fragment_store: None,
            live_poll_interval: Duration::from_secs(1),
            max_live_polls: None,
            max_live_duration: None,
            retry: FetchRetry::default(),
            selection_criteria: HlsSelectionCriteria::default(),
            media_backend: None,
        }
    }

    /// Configura callback de progresso.
    pub fn with_progress_callback(
        mut self,
        callback: impl Fn(&ProgressSnapshot) + Send + Sync + 'static,
    ) -> Self {
        self.progress_callback = Some(Arc::new(callback));
        self
    }

    /// Configura throttling de progresso.
    pub fn with_throttle_config(mut self, config: ProgressThrottleConfig) -> Self {
        self.throttle_config = config;
        self
    }

    /// Configura a concorrência máxima de transferência de segmentos.
    pub fn with_concurrency(mut self, concurrency: usize) -> Self {
        self.concurrency = concurrency.max(1);
        self
    }

    /// Configura o armazenador de pontos de controle (`FragmentStore`) para retomada.
    pub fn with_fragment_store(mut self, store: Arc<dyn FragmentStore>) -> Self {
        self.fragment_store = Some(store);
        self
    }

    /// Configura o intervalo de polling para playlists HLS live.
    pub fn with_live_poll_interval(mut self, interval: Duration) -> Self {
        self.live_poll_interval = interval;
        self
    }

    /// Configura um limite máximo de ciclos de polling para HLS live.
    pub fn with_max_live_polls(mut self, max_polls: usize) -> Self {
        self.max_live_polls = Some(max_polls);
        self
    }

    /// Configura uma duração máxima de gravação para HLS live (em tempo real ou duração de mídia acumulada).
    pub fn with_max_live_duration(mut self, duration: Duration) -> Self {
        self.max_live_duration = Some(duration);
        self
    }

    /// Configura a repetição de pedidos com status HTTP transitório (408, 425, 429, 5xx).
    /// Padrão: até 8 repetições (o padrão de `download.retries`), espera de 0,5 s dobrando até
    /// 30 s, com variação.
    /// `RetryPolicy::disabled()` volta ao comportamento antigo (uma tentativa só).
    pub fn with_retry_policy(mut self, policy: RetryPolicy) -> Self {
        self.retry.policy = policy;
        self
    }

    /// Maior espera pedida por `Retry-After` que o baixador aceita (padrão 60 s).
    /// Acima disso, desiste na hora com erro claro em vez de travar o download.
    pub fn with_max_retry_after(mut self, limit: Duration) -> Self {
        self.retry.max_retry_after = limit;
        self
    }

    /// Troca o relógio de espera entre tentativas (testes usam um relógio falso).
    pub fn with_retry_sleeper(mut self, sleeper: Arc<dyn AsyncSleeper>) -> Self {
        self.retry.sleeper = sleeper;
        self
    }

    /// Configura os critérios de escolha da variante e das renditions numa master playlist
    /// (padrão: `HlsSelectionCriteria::default()`, melhor qualidade). Com
    /// `FormatPolicy::AudioOnly`, só a rendition de áudio é baixada (sem vídeo, sem junção);
    /// com `FormatPolicy::VideoOnly`, só a variante.
    pub fn with_selection_criteria(mut self, criteria: HlsSelectionCriteria) -> Self {
        self.selection_criteria = criteria;
        self
    }

    /// Troca o backend que junta vídeo e áudio separados. Padrão: o ffmpeg do PATH, procurado só
    /// na hora de juntar (testes usam um backend falso).
    pub fn with_media_backend(mut self, backend: Arc<dyn MediaBackend>) -> Self {
        self.media_backend = Some(backend);
        self
    }

    /// Política de repetição em uso.
    pub fn retry_policy(&self) -> &RetryPolicy {
        &self.retry.policy
    }

    /// Critérios de seleção de variante em uso.
    pub fn selection_criteria(&self) -> &HlsSelectionCriteria {
        &self.selection_criteria
    }

    /// Retorna o `HttpClient` interno.
    pub fn client(&self) -> &Arc<dyn HttpClient> {
        &self.client
    }

    /// Retorna a concorrência configurada.
    pub fn concurrency(&self) -> usize {
        self.concurrency
    }

    /// Baixa e faz parse de qualquer playlist HLS (Master ou Media) a partir da URL especificada.
    pub async fn fetch_playlist(
        &self,
        manifest_url: &str,
        user_agent: Option<&str>,
    ) -> Result<HlsPlaylist, DownloadError> {
        self.fetch_playlist_resolved(manifest_url, user_agent, None)
            .await
            .map(|(playlist, _)| playlist)
    }

    /// Baixa e faz parse de uma playlist; devolve também a URL final depois de redirecionamentos
    /// (base das URIs relativas). Sem URL final válida, vale a URL pedida.
    async fn fetch_playlist_resolved(
        &self,
        manifest_url: &str,
        user_agent: Option<&str>,
        format: Option<&MediaFormat>,
    ) -> Result<(HlsPlaylist, String), DownloadError> {
        let mut req = HttpRequest::get(manifest_url);
        if let Some(fmt) = format {
            req = crate::apply_format_headers(req, manifest_url, fmt);
        }
        if let Some(ua) = user_agent {
            if !req.headers.contains_key("user-agent") {
                req = req.with_header("User-Agent", ua);
            }
        }

        let retried = send_with_retry(
            self.client.as_ref(),
            req,
            &self.retry,
            seed_from(manifest_url),
        )
        .await
        .map_err(|err| {
            DownloadError::Network(format!(
                "Erro ao obter manifest HLS na URL {}: {}",
                savor_domain::observability::sanitize_url_for_tracing(manifest_url),
                savor_domain::redaction::redact_sensitive_info(&err.to_string())
            ))
        })?;

        if !retried.response.is_success() {
            return Err(DownloadError::Core(
                SavorError::network(
                    "HLS_MANIFEST_FETCH_FAILED",
                    format!(
                        "Status HTTP {} ao obter manifest HLS {} ({})",
                        retried.response.status_code,
                        savor_domain::redaction::redact_url(manifest_url),
                        retried.failure_detail(self.retry.max_retry_after)
                    ),
                )
                .with_context(retried.response.status_code.to_string()),
            ));
        }
        let resp = retried.response;
        let final_url = if Url::parse(&resp.final_url).is_ok() {
            resp.final_url
        } else {
            manifest_url.to_string()
        };

        let body_str = String::from_utf8(resp.body).map_err(|err| {
            DownloadError::Core(SavorError::format(
                "HLS_MANIFEST_INVALID_UTF8",
                format!("Manifest HLS não é UTF-8 válido: {err}"),
            ))
        })?;

        let playlist = parse_hls_playlist(&body_str).map_err(|err| {
            DownloadError::Core(SavorError::format("HLS_PARSE_FAILED", err.to_string()))
        })?;
        Ok((playlist, final_url))
    }

    /// Baixa e faz parse de uma playlist de mídia HLS a partir da URL especificada.
    pub async fn fetch_media_playlist(
        &self,
        manifest_url: &str,
        user_agent: Option<&str>,
    ) -> Result<HlsMediaPlaylist, DownloadError> {
        self.fetch_media_resolved(manifest_url, user_agent, None)
            .await
            .map(|(playlist, _)| playlist)
    }

    async fn fetch_media_resolved(
        &self,
        manifest_url: &str,
        user_agent: Option<&str>,
        format: Option<&MediaFormat>,
    ) -> Result<(HlsMediaPlaylist, String), DownloadError> {
        match self
            .fetch_playlist_resolved(manifest_url, user_agent, format)
            .await?
        {
            (HlsPlaylist::Media(m), final_url) => Ok((m, final_url)),
            (HlsPlaylist::Master(_), _) => Err(DownloadError::Core(SavorError::format(
                "HLS_MASTER_PLAYLIST_UNEXPECTED",
                "Esperada playlist de mídia HLS VOD, mas recebida Master Playlist. Utilize a seleção de variante primeiro.",
            ))),
        }
    }

    /// Baixa uma master playlist HLS selecionando variante e renditions alternativas de áudio/mídia.
    pub async fn download_master_playlist(
        &self,
        ctx: &TransferContext<'_>,
        artifact_id: ArtifactId,
        job_id: JobId,
        master: &HlsMasterPlaylist,
        manifest_url: &str,
    ) -> Result<TransferReport, DownloadError> {
        self.download_master_inner(ctx, artifact_id, job_id, master, manifest_url, None)
            .await
    }

    async fn download_master_inner(
        &self,
        ctx: &TransferContext<'_>,
        artifact_id: ArtifactId,
        job_id: JobId,
        master: &HlsMasterPlaylist,
        base_url: &str,
        format: Option<&MediaFormat>,
    ) -> Result<TransferReport, DownloadError> {
        let base = parse_manifest_url(base_url)?;
        let selection = select_hls_variant(
            &HlsPlaylist::Master(master.clone()),
            &self.selection_criteria,
        )?;

        let policy = &self.selection_criteria.format_policy;
        let audio_url = match selection
            .audio_rendition
            .as_ref()
            .and_then(|r| r.uri.as_ref())
        {
            Some(uri) => Some(resolve_relative_url(&base, uri)?),
            None => None,
        };

        // Só áudio: a rendition de áudio separada, sozinha (sem vídeo e sem junção).
        if matches!(policy, FormatPolicy::AudioOnly) {
            if let Some(audio_url) = audio_url {
                let (audio_pl, audio_base) = self
                    .fetch_media_resolved(&audio_url, ctx.user_agent, format)
                    .await?;
                return self
                    .download_single(
                        ctx,
                        artifact_id,
                        job_id,
                        &audio_pl,
                        (&audio_url, &audio_base),
                        format,
                    )
                    .await;
            }
        }

        let variant = selection.variant.ok_or_else(|| {
            DownloadError::Core(SavorError::format(
                "HLS_NO_VARIANT_SELECTED",
                "Nenhuma variante de vídeo selecionada na master playlist",
            ))
        })?;
        let variant_url = resolve_relative_url(&base, &variant.uri)?;
        let (video_pl, video_base) = self
            .fetch_media_resolved(&variant_url, ctx.user_agent, format)
            .await?;

        let separate_audio = if matches!(policy, FormatPolicy::VideoOnly | FormatPolicy::AudioOnly)
        {
            None
        } else {
            audio_url.filter(|a| *a != variant_url)
        };
        let Some(audio_url) = separate_audio else {
            return self
                .download_single(
                    ctx,
                    artifact_id,
                    job_id,
                    &video_pl,
                    (&variant_url, &video_base),
                    format,
                )
                .await;
        };

        let (audio_pl, audio_base) = self
            .fetch_media_resolved(&audio_url, ctx.user_agent, format)
            .await?;

        let start = Instant::now();
        let staging = ctx.staging_area(job_id);
        staging.create_dirs()?;
        let staged_path = staging.staged_artifact_path(artifact_id);
        if staged_path.with_extension("live.json").exists()
            || (staged_path.exists() && !video_pl.is_endlist)
        {
            return Err(resume_mismatch());
        }
        let _ = fs::remove_file(&staged_path);
        let video_path = staging
            .job_dir()
            .join(format!("art_{artifact_id}.video.tmp"));
        let audio_path = staging
            .job_dir()
            .join(format!("art_{artifact_id}.audio.tmp"));

        let progress = self.new_progress(job_id);
        let video_req = TrackRequest {
            track: VIDEO_TRACK,
            playlist: &video_pl,
            request_url: &variant_url,
            base_url: &video_base,
            output: video_path.clone(),
        };
        let audio_req = TrackRequest {
            track: AUDIO_TRACK,
            playlist: &audio_pl,
            request_url: &audio_url,
            base_url: &audio_base,
            output: audio_path.clone(),
        };
        // VOD: uma faixa depois da outra. Live: as duas ao mesmo tempo, senão o áudio começaria
        // quando o vídeo já tivesse parado.
        let (video, audio) = if video_pl.is_endlist && audio_pl.is_endlist {
            let video = self
                .download_track(ctx, job_id, video_req, format, &progress)
                .await?;
            let audio = self
                .download_track(ctx, job_id, audio_req, format, &progress)
                .await?;
            (video, audio)
        } else {
            futures_util::future::try_join(
                self.download_track(ctx, job_id, video_req, format, &progress),
                self.download_track(ctx, job_id, audio_req, format, &progress),
            )
            .await?
        };

        self.finish_tracks(
            artifact_id,
            &staging,
            (&video_path, video.bytes),
            (&audio_path, audio.bytes),
            merge_container(&video_pl),
        )
        .await?;
        let (checksum, final_bytes) = hash_file(&staged_path)?;
        progress.finish(final_bytes, video.fragments + audio.fragments);
        Ok(TransferReport::new(artifact_id, final_bytes, start.elapsed()).with_checksum(checksum))
    }

    /// Junta vídeo e áudio no arquivo final do staging (`staged_artifact_path`). Com uma faixa
    /// vazia (live parada cedo), a outra já é o arquivo. Em falha, nada fica como final.
    async fn finish_tracks(
        &self,
        artifact_id: ArtifactId,
        staging: &StagingArea,
        video: (&Path, u64),
        audio: (&Path, u64),
        container: &str,
    ) -> Result<(), DownloadError> {
        let staged_path = staging.staged_artifact_path(artifact_id);
        let (video_path, video_len) = video;
        let (audio_path, audio_len) = audio;
        if video_len == 0 || audio_len == 0 {
            let (keep, empty) = if video_len == 0 {
                (audio_path, video_path)
            } else {
                (video_path, audio_path)
            };
            let _ = fs::remove_file(empty);
            return rename_into(keep, &staged_path);
        }

        let backend = self.media_backend().await?;
        let merged_path = staging
            .job_dir()
            .join(format!("art_{artifact_id}.merged.{container}"));
        let _ = fs::remove_file(&merged_path);
        let merge_result = backend
            .execute(MediaOperation::MergeVideoAudio {
                video_path: video_path.to_path_buf(),
                audio_path: audio_path.to_path_buf(),
                output_path: merged_path.clone(),
            })
            .await;
        if let Err(err) = merge_result {
            let _ = fs::remove_file(&merged_path);
            return Err(DownloadError::Core(SavorError::media(
                "HLS_MERGE_FAILED",
                format!(
                    "Falha ao juntar vídeo e áudio do HLS: {}",
                    savor_domain::redaction::redact_sensitive_info(&err.to_string())
                ),
            )));
        }
        if file_len(&merged_path) == 0 {
            let _ = fs::remove_file(&merged_path);
            return Err(DownloadError::Core(SavorError::media(
                "HLS_MERGE_FAILED",
                "A junção de vídeo e áudio do HLS não gerou arquivo",
            )));
        }
        rename_into(&merged_path, &staged_path)?;
        let _ = fs::remove_file(video_path);
        let _ = fs::remove_file(audio_path);
        Ok(())
    }

    async fn media_backend(&self) -> Result<Arc<dyn MediaBackend>, DownloadError> {
        if let Some(backend) = &self.media_backend {
            return Ok(Arc::clone(backend));
        }
        Ok(Arc::new(FFmpegBackend::discover().await.map_err(|_| {
            DownloadError::Core(SavorError::media(
                "HLS_MERGE_UNAVAILABLE",
                "A junção deste HLS exige ffmpeg e ffprobe no PATH",
            ))
        })?))
    }

    async fn join_ts_periods(
        &self,
        ctx: &TransferContext<'_>,
        state: &TrackState,
        timeline: &[(u64, f64, u64)],
        output: &Path,
    ) -> Result<(u64, String), DownloadError> {
        let failed = || {
            DownloadError::Core(SavorError::media(
                "HLS_DISCONTINUITY_FAILED",
                "Não foi possível preservar as faixas e a duração da live HLS",
            ))
        };
        let backend = self.media_backend().await?;
        let list = output.with_extension("ffconcat");
        let joined = output.with_extension("joined.ts");
        let mut manifest = String::from("ffconcat version 1.0\n");
        let mut offset = 0;
        let mut periods = Vec::new();
        // Só nomes locais gerados pelo Savor. O FFmpeg calcula o início de cada
        // período pela duração real, inclusive o último quadro AAC do anterior.
        for (i, period) in timeline.chunk_by(|a, b| a.0 == b.0).enumerate() {
            let name = format!("period_{i}.ts");
            let path = state.job_dir.join(&name);
            let mut file = File::create(&path).map_err(|_| failed())?;
            for (fragment, _) in &state.recorded[offset..offset + period.len()] {
                let data = fs::read(fragment).map_err(|_| failed())?;
                if !is_transport_stream(&data) {
                    return Err(failed());
                }
                file.write_all(&data).map_err(|_| failed())?;
            }
            offset += period.len();
            manifest.push_str(&format!("file {name}\n"));
            periods.push(path);
        }
        fs::write(&list, manifest).map_err(|_| failed())?;
        backend
            .execute(MediaOperation::Remux {
                input_path: list.clone(),
                output_path: joined.clone(),
                target_container: "ts".into(),
            })
            .await
            .map_err(|_| failed())?;
        let probe = backend.probe(&joined).await.map_err(|_| failed())?;
        let expected = timeline.iter().map(|t| t.1).sum::<f64>();
        // O FFmpeg pode selecionar apenas uma das faixas de áudio. Não descarte
        // os originais se a quantidade ou o tipo de faixas mudou entre períodos.
        for path in &periods {
            let source = backend.probe(path).await.map_err(|_| failed())?;
            if source.streams_count != probe.streams_count
                || source.has_video != probe.has_video
                || source.has_audio != probe.has_audio
            {
                return Err(failed());
            }
        }
        if !(probe.has_video || probe.has_audio)
            || !probe
                .duration_secs
                .is_some_and(|d| (d - expected).abs() <= 0.25)
        {
            return Err(failed());
        }
        let (hash, bytes) = hash_file(&joined)?;
        // A pausa pode chegar durante o FFmpeg. Preserve os fragmentos verificados.
        if let Some(Interrupt::Fail(err)) =
            check_interrupt(ctx, &ctx.staging_area(state.job_id), true, true)
        {
            return Err(err);
        }
        rename_into(&joined, output)?;
        for path in periods.iter().chain([&list]) {
            let _ = fs::remove_file(path);
        }
        // O worker também usa parada graciosa quando o job saiu de Downloading.
        // Nesse caso só a confirmação final do worker pode descartar os originais.
        if !graceful_stop(ctx) {
            for (path, _) in &state.recorded {
                let _ = fs::remove_file(path);
            }
        }
        Ok((bytes, hash))
    }

    /// Baixa uma playlist de mídia HLS (VOD ou Live) gravando em um arquivo concatenado no staging.
    pub async fn download_vod_playlist(
        &self,
        ctx: &TransferContext<'_>,
        artifact_id: ArtifactId,
        job_id: JobId,
        playlist: &HlsMediaPlaylist,
        manifest_url: &str,
    ) -> Result<TransferReport, DownloadError> {
        self.download_single(
            ctx,
            artifact_id,
            job_id,
            playlist,
            (manifest_url, manifest_url),
            None,
        )
        .await
    }

    /// Uma faixa só, direto no arquivo final do staging. `urls` = (URL pedida, URL final).
    async fn download_single(
        &self,
        ctx: &TransferContext<'_>,
        artifact_id: ArtifactId,
        job_id: JobId,
        playlist: &HlsMediaPlaylist,
        urls: (&str, &str),
        format: Option<&MediaFormat>,
    ) -> Result<TransferReport, DownloadError> {
        let start = Instant::now();
        let progress = self.new_progress(job_id);
        let output = ctx.staging_area(job_id).staged_artifact_path(artifact_id);
        let request = TrackRequest {
            track: MAIN_TRACK,
            playlist,
            request_url: urls.0,
            base_url: urls.1,
            output,
        };
        let outcome = self
            .download_track(ctx, job_id, request, format, &progress)
            .await?;
        progress.finish(outcome.bytes, outcome.fragments);
        Ok(
            TransferReport::new(artifact_id, outcome.bytes, start.elapsed())
                .with_checksum(outcome.checksum),
        )
    }

    fn new_progress(&self, job_id: JobId) -> SharedProgress {
        SharedProgress::new(
            job_id,
            self.throttle_config.clone(),
            self.progress_callback.clone(),
        )
    }

    /// Baixa uma faixa (VOD ou live, com atualizações) e junta os pedaços em `request.output`.
    async fn download_track(
        &self,
        ctx: &TransferContext<'_>,
        job_id: JobId,
        request: TrackRequest<'_>,
        format: Option<&MediaFormat>,
        progress: &SharedProgress,
    ) -> Result<TrackOutcome, DownloadError> {
        let start_time = Instant::now();
        let staging = ctx.staging_area(job_id);
        staging.create_dirs()?;

        // Checkpoints de execuções anteriores, pela identidade do pedaço.
        let mut completed: HashMap<String, FragmentCheckpoint> = HashMap::new();
        if let Some(ref store) = self.fragment_store {
            for ck in store.load_checkpoints(job_id).await? {
                if ck.status == FragmentStatus::Completed {
                    completed.insert(ck.id.clone(), ck);
                }
            }
        }

        let mut state = TrackState {
            job_id,
            track: request.track,
            job_dir: staging.job_dir().to_path_buf(),
            key_cache: HashMap::new(),
            last_msn: None,
            start_at_live_edge: request.track == MAIN_TRACK
                && !request.playlist.is_endlist
                && request.playlist.playlist_type.is_none()
                && format.is_some_and(|f| {
                    !f.is_audio_only()
                        && !f.is_video_only()
                        && f.extra
                            .as_ref()
                            .is_some_and(|e| e["hls_start_at_live_edge"] == true)
                }),
            prev_media_sequence: None,
            prev_window: HashSet::new(),
            epoch: 0,
            last_map: None,
            recorded: Vec::new(),
            ts_timeline: (request.track == MAIN_TRACK && !request.playlist.is_endlist)
                .then(Vec::new),
            queued_media_secs: 0.0,
            order: 0,
        };
        let mut playlist = request.playlist.clone();
        let mut base = parse_manifest_url(request.base_url)?;
        let mut poll_count = 0usize;
        let receipt = request.output.with_extension("live.json");
        let live_format = format.filter(|f| {
            request.track == MAIN_TRACK
                && (!playlist.is_endlist
                    || f.media_kind == MediaKind::LiveStream
                    || receipt.exists())
        });
        let prefix = if live_format.is_some() && (request.output.exists() || receipt.exists()) {
            let saved: LivePrefix =
                serde_json::from_slice(&fs::read(&receipt).map_err(|_| resume_mismatch())?)
                    .map_err(|_| resume_mismatch())?;
            if !request.output.is_file() || playlist.is_endlist || saved.seconds_before_tail < 0.0 {
                return Err(resume_mismatch());
            }
            // Inclua novamente o último segmento no limite de duração, uma única vez.
            let overlap = playlist
                .segments
                .iter()
                .position(|s| s.sequence_number == saved.sequence)
                .ok_or_else(resume_mismatch)?;
            playlist.segments.drain(..overlap);
            // Na retomada, comece no trecho de sobreposição, mesmo em lives com DVR.
            state.prev_media_sequence = Some(playlist.media_sequence);
            state.queued_media_secs = saved.seconds_before_tail;
            Some(saved)
        } else {
            None
        };
        let mut resumable = live_format.is_some() && !playlist.is_endlist;

        loop {
            poll_count += 1;
            let live = !playlist.is_endlist;

            // Antes de resolver qualquer recurso auxiliar de uma janela incompatível.
            if resumable {
                resumable = playlist.init_segment.is_none()
                    && playlist.segments.iter().all(|s| {
                        s.init_segment.is_none()
                            && s.key.is_none()
                            && s.byte_range.is_none()
                            && s.uri
                                .split(['?', '#'])
                                .next()
                                .is_some_and(|p| p.ends_with(".ts"))
                    });
            }
            if prefix.is_some() && !resumable {
                return Err(resume_mismatch());
            }
            let (tasks, media_limit_reached) = self
                .plan_round(ctx, format, &mut state, &playlist, &base)
                .await?;

            resumable &= state.epoch == 0;
            if let Some(saved) = &prefix {
                if !resumable {
                    return Err(resume_mismatch());
                }
                if poll_count == 1 {
                    let time = state
                        .ts_timeline
                        .as_ref()
                        .and_then(|v| v.first())
                        .ok_or_else(resume_mismatch)?;
                    let first = tasks.first().ok_or_else(resume_mismatch)?;
                    let fmt = live_format.ok_or_else(resume_mismatch)?;
                    if live_identity(&request, fmt, job_id, &first.path, *time)? != saved.identity {
                        return Err(resume_mismatch());
                    }
                }
            }

            match check_interrupt(ctx, &staging, live, !state.recorded.is_empty()) {
                Some(Interrupt::Finish) => break,
                Some(Interrupt::Fail(err)) => return Err(err),
                None => {}
            }

            let end = self
                .run_round(ctx, format, &mut state, tasks, &completed, progress, live)
                .await?;
            if let Some(saved) = &prefix {
                if poll_count == 1 {
                    let (first, _) = state.recorded.first().ok_or_else(resume_mismatch)?;
                    if hash_file(first)?.0 != saved.tail_checksum {
                        return Err(resume_mismatch());
                    }
                }
            }
            if end == RoundEnd::Stopped || !live || media_limit_reached {
                break;
            }

            if let Some(max_polls) = self.max_live_polls {
                if poll_count >= max_polls {
                    break;
                }
            }
            if self.live_duration_over(start_time) || graceful_stop(ctx) {
                break;
            }

            let mut slept = Duration::ZERO;
            let step = Duration::from_millis(200);
            while slept < self.live_poll_interval {
                if ctx
                    .cancellation_token
                    .as_ref()
                    .is_some_and(|t| t.is_cancelled())
                    || self.live_duration_over(start_time)
                {
                    break;
                }
                let remaining = self.live_poll_interval.saturating_sub(slept);
                let nap = remaining.min(step);
                tokio::time::sleep(nap).await;
                slept += nap;
            }

            if graceful_stop(ctx) || self.live_duration_over(start_time) {
                break;
            }

            match self
                .fetch_media_resolved(request.request_url, ctx.user_agent, format)
                .await
            {
                Ok((new_playlist, final_url)) => {
                    playlist = new_playlist;
                    base = parse_manifest_url(&final_url)?;
                }
                // Playlist que some (404/410 no fim da live) ou erro de rede persistente: fica
                // com o que já foi baixado. Sem nada baixado, é erro.
                Err(err) if !state.recorded.is_empty() => {
                    tracing::warn!(
                        track = request.track,
                        fragments = state.recorded.len(),
                        error = %savor_domain::redaction::redact_sensitive_info(&err.to_string()),
                        "Falha ao atualizar a playlist HLS live; finalizando com o que já foi baixado"
                    );
                    break;
                }
                Err(err) => return Err(err),
            }
        }

        // Uma parada graciosa pode ter gravado só um prefixo da última janela.
        let timeline = state
            .ts_timeline
            .as_deref()
            .and_then(|times| times.get(..state.recorded.len()));
        resumable &= timeline.is_some_and(|times| {
            !times.is_empty()
                && times.windows(2).all(|pair| {
                    pair[0].0 == pair[1].0 && pair[0].2.checked_add(1) == Some(pair[1].2)
                })
        });
        if prefix.is_some() && !resumable {
            return Err(resume_mismatch());
        }
        let mut paused = None;
        if resumable && graceful_stop(ctx) {
            let times = timeline.ok_or_else(resume_mismatch)?;
            let (last, previous) = times.split_last().ok_or_else(resume_mismatch)?;
            let (tail, _) = state.recorded.last().ok_or_else(resume_mismatch)?;
            paused = Some(LivePrefix {
                identity: live_identity(
                    &request,
                    live_format.ok_or_else(resume_mismatch)?,
                    job_id,
                    tail,
                    *last,
                )?,
                checksum: String::new(),
                tail_checksum: hash_file(tail)?.0,
                seconds_before_tail: prefix.as_ref().map_or(0.0, |p| p.seconds_before_tail)
                    + previous.iter().map(|t| t.1).sum::<f64>(),
                sequence: last.2,
            });
        }
        let (bytes, checksum) = if let Some(times) =
            timeline.filter(|times| times.windows(2).any(|pair| pair[0].0 != pair[1].0))
        {
            self.join_ts_periods(ctx, &state, times, &request.output)
                .await?
        } else {
            concatenate_fragments(&state.recorded, &request.output, prefix.as_ref())?
        };
        if let Some(mut saved) = paused {
            saved.checksum.clone_from(&checksum);
            fs::write(
                receipt,
                serde_json::to_vec(&saved).map_err(|_| resume_mismatch())?,
            )
            .map_err(|_| resume_mismatch())?;
        }
        Ok(TrackOutcome {
            bytes,
            checksum,
            fragments: u32::try_from(state.recorded.len()).unwrap_or(u32::MAX),
        })
    }

    fn live_duration_over(&self, start: Instant) -> bool {
        self.max_live_duration
            .is_some_and(|max| start.elapsed() >= max)
    }

    /// Monta os pedaços novos desta versão da playlist (inits só quando o mapa muda e sempre
    /// seguidos de um pedaço de mídia). Devolve também se o limite de duração da live foi atingido.
    async fn plan_round(
        &self,
        ctx: &TransferContext<'_>,
        format: Option<&MediaFormat>,
        state: &mut TrackState,
        playlist: &HlsMediaPlaylist,
        base: &Url,
    ) -> Result<(Vec<FragmentTask>, bool), DownloadError> {
        // A última atualização de uma live pode trazer ENDLIST e novos segmentos.
        let live = !playlist.is_endlist || state.start_at_live_edge;
        let reset = state
            .prev_media_sequence
            .is_some_and(|prev| playlist.media_sequence < prev);
        if reset {
            state.epoch += 1;
            tracing::warn!(
                track = state.track,
                previous = state.prev_media_sequence.unwrap_or_default(),
                current = playlist.media_sequence,
                "EXT-X-MEDIA-SEQUENCE da live HLS voltou para trás; tratando como reinício do fluxo"
            );
        }

        let mut tasks = Vec::new();
        let mut window = HashSet::new();
        let mut limit_reached = false;
        let mut gap_checked = false;
        // Offset implícito do EXT-X-BYTERANGE: calculado para todos os pedaços da playlist,
        // novos ou já baixados (o primeiro pedaço da janela tem offset explícito, RFC 8216 4.3.2.2).
        let mut range_uri: Option<&str> = None;
        let mut next_offset = 0u64;

        let skip = if state.start_at_live_edge && state.prev_media_sequence.is_none() {
            playlist.segments.len().saturating_sub(3)
        } else {
            0
        };
        for (index, segment) in playlist.segments.iter().enumerate() {
            let range = match segment.byte_range {
                Some(ref br) => {
                    let start = match br.offset {
                        Some(offset) => offset,
                        None if range_uri == Some(segment.uri.as_str()) => next_offset,
                        None => 0,
                    };
                    let span = byte_span(start, br.length)?;
                    next_offset = span.1.saturating_add(1);
                    range_uri = Some(segment.uri.as_str());
                    Some(span)
                }
                None => {
                    range_uri = None;
                    next_offset = 0;
                    None
                }
            };

            let ident = format!("{}|{range:?}", segment.uri);
            window.insert(ident.clone());
            let is_new = if reset {
                !state.prev_window.contains(&ident)
            } else {
                state
                    .last_msn
                    .is_none_or(|last| segment.sequence_number > last)
            };
            if index < skip || !is_new {
                continue;
            }

            if !reset && !gap_checked {
                gap_checked = true;
                if let Some(last) = state.last_msn {
                    let expected = last.saturating_add(1);
                    if segment.sequence_number > expected {
                        tracing::warn!(
                            track = state.track,
                            lost = segment.sequence_number - expected,
                            last_downloaded = last,
                            next = segment.sequence_number,
                            "Buraco na live HLS: pedaços saíram da janela antes de serem baixados"
                        );
                    }
                }
            }

            if live {
                if let Some(max_dur) = self.max_live_duration {
                    let tolerance = if state.start_at_live_edge && state.queued_media_secs > 0.0 {
                        // Os tempos EXTINF podem arredondar para baixo. Escolha o
                        // limite de segmento inteiro mais próximo da duração pedida.
                        segment.duration * 0.5
                    } else if state.track == AUDIO_TRACK {
                        // ponytail: aceite até um quadro AAC a 44,1 kHz de diferença.
                        1024.0 / 44_100.0
                    } else {
                        0.0
                    };
                    if state.queued_media_secs + tolerance >= max_dur.as_secs_f64() {
                        limit_reached = true;
                        break;
                    }
                }
            }

            // EXT-X-MAP: gravado sempre que o mapa em vigor muda em relação ao pedaço anterior
            // (inclusive A → B → A), e só aqui, logo antes de um pedaço de mídia.
            let map = segment
                .init_segment
                .as_ref()
                .or(playlist.init_segment.as_ref());
            if map.is_some() {
                state.ts_timeline = None;
            } else if let Some(timeline) = &mut state.ts_timeline {
                // A primeira janela pode estar vazia. Decida no primeiro segmento novo.
                if timeline.is_empty()
                    && !segment
                        .uri
                        .split(['?', '#'])
                        .next()
                        .and_then(|p| p.rsplit_once('.'))
                        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("ts"))
                {
                    state.ts_timeline = None;
                } else {
                    timeline.push((
                        segment.discontinuity_sequence,
                        segment.duration,
                        segment.sequence_number,
                    ));
                }
            }
            let map_ident = match map {
                Some(m) => Some(format!(
                    "{}|{:?}",
                    resolve_relative_url(base, &m.uri)?,
                    m.byte_range
                )),
                None => None,
            };
            if map_ident != state.last_map {
                if let Some(m) = map {
                    let task = self
                        .init_task(ctx, format, state, m, base, segment.sequence_number)
                        .await?;
                    tasks.push(task);
                }
                state.last_map = map_ident;
            }

            let key_info = self
                .resolve_key(
                    ctx,
                    format,
                    base,
                    segment.key.as_ref(),
                    Some(segment.sequence_number),
                    &mut state.key_cache,
                )
                .await?;
            let url = resolve_relative_url(base, &segment.uri)?;
            let (id, path) = fragment_identity(state, "seg", segment.sequence_number, &url, range);
            state.queued_media_secs += segment.duration.max(0.0);
            tasks.push(FragmentTask {
                order: next_order(state),
                id,
                label: format!("pedaço de sequência {}", segment.sequence_number),
                url,
                range,
                key_info,
                path,
                is_init: false,
            });
        }

        if !limit_reached {
            if let Some(last) = playlist.segments.last() {
                state.last_msn = Some(match state.last_msn {
                    Some(prev) if !reset => prev.max(last.sequence_number),
                    _ => last.sequence_number,
                });
            }
            state.prev_window = window;
            state.prev_media_sequence = Some(playlist.media_sequence);
        }
        Ok((tasks, limit_reached))
    }

    /// Pedaço de inicialização (EXT-X-MAP) que precede o pedaço de mídia `next_msn`.
    async fn init_task(
        &self,
        ctx: &TransferContext<'_>,
        format: Option<&MediaFormat>,
        state: &mut TrackState,
        map: &HlsMap,
        base: &Url,
        next_msn: u64,
    ) -> Result<FragmentTask, DownloadError> {
        let url = resolve_relative_url(base, &map.uri)?;
        let range = match map.byte_range {
            Some(ref br) => Some(byte_span(br.offset.unwrap_or(0), br.length)?),
            None => None,
        };
        // RFC 8216 4.3.2.5: o init é cifrado com a chave em vigor quando o EXT-X-MAP aparece, e
        // o IV é obrigatório (não há sequência de mídia para o IV implícito).
        let key_info = self
            .resolve_key(
                ctx,
                format,
                base,
                map.key.as_ref(),
                None,
                &mut state.key_cache,
            )
            .await?;
        let (id, path) = fragment_identity(state, "init", next_msn, &url, range);
        Ok(FragmentTask {
            order: next_order(state),
            id,
            label: format!("init antes do pedaço de sequência {next_msn}"),
            url,
            range,
            key_info,
            path,
            is_init: true,
        })
    }

    /// Resolve a chave AES-128 de um pedaço. `implicit_iv_msn` = sequência de mídia para o IV
    /// implícito; `None` (init) exige IV explícito.
    async fn resolve_key(
        &self,
        ctx: &TransferContext<'_>,
        format: Option<&MediaFormat>,
        base: &Url,
        key: Option<&HlsKey>,
        implicit_iv_msn: Option<u64>,
        key_cache: &mut HashMap<String, [u8; 16]>,
    ) -> Result<Option<ResolvedKeyInfo>, DownloadError> {
        let Some(k) = key else {
            return Ok(None);
        };
        let method_upper = k.method.trim().to_uppercase();
        if method_upper == "NONE" || method_upper.is_empty() {
            return Ok(None);
        }
        if method_upper != "AES-128" {
            return Err(DownloadError::Core(SavorError::download(
                "HLS_DRM_UNSUPPORTED",
                format!(
                    "Método de proteção/DRM '{}' em manifest HLS não é suportado pelo Savor. Apenas AES-128 legítimo é permitido.",
                    k.method
                ),
            )));
        }

        let key_uri_str = k.uri.as_ref().ok_or_else(|| {
            DownloadError::Core(SavorError::format(
                "HLS_KEY_URI_MISSING",
                "URI da chave AES-128 ausente no manifest",
            ))
        })?;
        let iv = match (&k.iv, implicit_iv_msn) {
            (Some(iv_str), _) => parse_hex_iv(iv_str)?,
            (None, Some(msn)) => sequence_iv(msn),
            (None, None) => {
                return Err(DownloadError::Core(SavorError::format(
                    "HLS_INIT_KEY_IV_MISSING",
                    "O segmento de inicialização (EXT-X-MAP) está cifrado com AES-128, mas a \
                     EXT-X-KEY não traz IV; a RFC 8216 exige IV explícito nesse caso",
                )));
            }
        };

        let key_url = resolve_relative_url(base, key_uri_str)?;
        let key_bytes = if let Some(cached) = key_cache.get(&key_url) {
            *cached
        } else {
            let mut req = HttpRequest::get(&key_url);
            if let Some(fmt) = format {
                req = crate::apply_format_headers(req, &key_url, fmt);
            }
            if let Some(ua) = ctx.user_agent {
                if !req.headers.contains_key("user-agent") {
                    req = req.with_header("User-Agent", ua);
                }
            }
            let retried =
                send_with_retry(self.client.as_ref(), req, &self.retry, seed_from(&key_url))
                    .await
                    .map_err(|err| {
                        DownloadError::Network(format!(
                            "Erro ao obter chave AES-128 HLS na URL {key_url}: {err}"
                        ))
                    })?;

            if !retried.response.is_success() {
                return Err(DownloadError::Core(SavorError::network(
                    "HLS_KEY_FETCH_FAILED",
                    format!(
                        "Status HTTP {} ao obter chave AES-128 na URL {} ({})",
                        retried.response.status_code,
                        key_url,
                        retried.failure_detail(self.retry.max_retry_after)
                    ),
                )));
            }
            let resp = retried.response;
            if resp.body.len() != 16 {
                return Err(DownloadError::Core(SavorError::format(
                    "HLS_KEY_INVALID",
                    format!(
                        "Chave AES-128 deve conter exatamente 16 bytes, recebido {}",
                        resp.body.len()
                    ),
                )));
            }
            let mut arr = [0u8; 16];
            arr.copy_from_slice(&resp.body);
            key_cache.insert(key_url.clone(), arr);
            arr
        };

        Ok(Some(ResolvedKeyInfo { key: key_bytes, iv }))
    }

    /// Baixa os pedaços de uma rodada (até `concurrency` ao mesmo tempo) e registra, na ordem, os
    /// que ficaram prontos. Pausa e cancelamento valem no meio da rodada.
    #[allow(clippy::too_many_arguments)]
    async fn run_round(
        &self,
        ctx: &TransferContext<'_>,
        format: Option<&MediaFormat>,
        state: &mut TrackState,
        tasks: Vec<FragmentTask>,
        completed: &HashMap<String, FragmentCheckpoint>,
        progress: &SharedProgress,
        live: bool,
    ) -> Result<RoundEnd, DownloadError> {
        let semaphore = Arc::new(Semaphore::new(self.concurrency));
        let failed = Arc::new(AtomicBool::new(false));
        let mut handles = RoundHandles(Vec::with_capacity(tasks.len()));

        for task in &tasks {
            // Retomada: só reaproveita o arquivo se tamanho e checksum batem com o checkpoint.
            if let Some(ck) = completed.get(&task.id) {
                if fragment_matches(&task.path, ck) {
                    progress.add_reused(ck.downloaded_bytes);
                    handles.0.push(None);
                    continue;
                }
            }
            if let Some(ref store) = self.fragment_store {
                store
                    .save_checkpoint(FragmentCheckpoint::new(
                        task.id.clone(),
                        state.job_id,
                        task.order,
                        FragmentStatus::Downloading,
                    ))
                    .await?;
            }
            let job = FragmentJob {
                client: Arc::clone(&self.client),
                task: task.clone(),
                user_agent: ctx.user_agent.map(str::to_string),
                format: format.cloned(),
                store: self.fragment_store.clone(),
                retry: self.retry.clone(),
                progress: progress.clone(),
                semaphore: Arc::clone(&semaphore),
                pause: ctx.pause_token.clone(),
                cancel: ctx.cancellation_token.clone(),
                job_id: state.job_id,
                failed: Arc::clone(&failed),
            };
            handles.0.push(Some(tokio::spawn(fetch_fragment(job))));
        }

        let staging = ctx.staging_area(state.job_id);
        let round_start = state.recorded.len();
        for (index, task) in tasks.iter().enumerate() {
            let taken = handles.0.get_mut(index).and_then(Option::take);
            let written = match taken {
                None => true,
                Some(mut handle) => match wait_fragment(&mut handle, ctx, live).await {
                    Waited::Done(Ok(FragOutcome::Written)) => true,
                    Waited::Done(Ok(FragOutcome::Skipped)) | Waited::Interrupted => false,
                    Waited::Done(Err(err)) => return Err(err),
                },
            };
            if written {
                state.recorded.push((task.path.clone(), task.is_init));
                continue;
            }

            match check_interrupt(ctx, &staging, live, !state.recorded.is_empty()) {
                Some(Interrupt::Fail(err)) => return Err(err),
                None => {
                    // Desistiu porque outro pedaço da rodada falhou: devolve esse erro.
                    for handle in handles.0.iter_mut() {
                        if let Some(handle) = handle.take() {
                            if let Ok(Err(err)) = handle.await {
                                return Err(err);
                            }
                        }
                    }
                    return Err(DownloadError::Interrupted(format!(
                        "Pedaço HLS ({}) interrompido sem pausa nem cancelamento",
                        task.label
                    )));
                }
                Some(Interrupt::Finish) => {
                    // Parada graciosa da live: espera as tarefas restantes saírem e fica com o
                    // trecho contínuo já pronto, sem init solto no fim.
                    for handle in handles.0.iter_mut() {
                        if let Some(handle) = handle.take() {
                            handle.abort();
                            let _ = handle.await;
                        }
                    }
                    while state.recorded.len() > round_start
                        && state.recorded.last().is_some_and(|(_, is_init)| *is_init)
                    {
                        state.recorded.pop();
                    }
                    let kept: HashSet<&PathBuf> =
                        state.recorded.iter().map(|(path, _)| path).collect();
                    for leftover in &tasks {
                        if !kept.contains(&leftover.path) {
                            let _ = fs::remove_file(&leftover.path);
                        }
                    }
                    if state.recorded.is_empty() {
                        return Err(cancelled_error(ctx, state.job_id));
                    }
                    return Ok(RoundEnd::Stopped);
                }
            }
        }
        Ok(RoundEnd::Complete)
    }
}

/// Baixa um pedaço, confere o intervalo, decifra, grava no seu arquivo e marca o checkpoint.
async fn fetch_fragment(job: FragmentJob) -> Result<FragOutcome, DownloadError> {
    let semaphore = Arc::clone(&job.semaphore);
    let failed = Arc::clone(&job.failed);

    // O pedaço segura a vaga do semáforo durante a espera: repetir não aumenta o número de
    // conexões abertas contra um CDN que já está recusando.
    let _permit = semaphore.acquire().await.map_err(|_| {
        DownloadError::Core(SavorError::download(
            "SEMAPHORE_CLOSED",
            "Semaphore de concorrência fechado",
        ))
    })?;
    // Pausa, cancelamento ou pedaço anterior com erro: não começa (vale também para as tarefas
    // que ainda estavam na fila quando o job parou).
    if failed.load(Ordering::SeqCst)
        || job.pause.as_ref().is_some_and(PauseToken::is_paused)
        || job
            .cancel
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
    {
        return Ok(FragOutcome::Skipped);
    }
    let result = download_fragment(job).await;
    if result.is_err() {
        failed.store(true, Ordering::SeqCst);
    }
    result
}

async fn download_fragment(job: FragmentJob) -> Result<FragOutcome, DownloadError> {
    let FragmentJob {
        client,
        task,
        user_agent,
        format,
        store,
        retry,
        progress,
        job_id,
        ..
    } = job;

    let mut req = HttpRequest::get(&task.url);
    if let Some(ref fmt) = format {
        req = crate::apply_format_headers(req, &task.url, fmt);
    }
    if let Some(ref ua) = user_agent {
        if !req.headers.contains_key("user-agent") {
            req = req.with_header("User-Agent", ua);
        }
    }
    if let Some((start, end)) = task.range {
        req = req.with_header("Range", format!("bytes={start}-{end}"));
    }

    let retried = send_with_retry(
        client.as_ref(),
        req,
        &retry,
        seed_from(&task.url) ^ u64::from(task.order),
    )
    .await
    .map_err(|err| {
        DownloadError::Network(format!(
            "Erro de rede ao baixar fragmento HLS ({}): {}",
            task.label,
            savor_domain::redaction::redact_sensitive_info(&err.to_string())
        ))
    })?;

    if !retried.response.is_success() {
        return Err(DownloadError::Core(
            SavorError::network(
                "HLS_SEGMENT_FETCH_FAILED",
                format!(
                    "Status HTTP {} ao baixar fragmento HLS ({}) na URL {} ({})",
                    retried.response.status_code,
                    task.label,
                    savor_domain::redaction::redact_url(&task.url),
                    retried.failure_detail(retry.max_retry_after)
                ),
            )
            .with_context(retried.response.status_code.to_string()),
        ));
    }
    let attempts = retried.attempts;
    let status = retried.response.status_code;
    let body = match task.range {
        Some(range) => take_range(status, retried.response.body, range, &task)?,
        None => retried.response.body,
    };

    let body = match task.key_info {
        Some(ref key_info) => {
            crate::aes128::decrypt_aes_128_cbc(&key_info.key, &key_info.iv, &body)?
        }
        None => body,
    };

    fs::write(&task.path, &body).map_err(|err| {
        DownloadError::Core(SavorError::storage(
            "STAGING_WRITE_FAILED",
            format!(
                "Erro ao gravar fragmento HLS ({}) no staging {:?}: {}",
                task.label, task.path, err
            ),
        ))
    })?;

    let len = body.len() as u64;
    if let Some(ref s) = store {
        let checksum = blake3::hash(&body).to_hex().to_string();
        s.save_checkpoint(
            FragmentCheckpoint::new(task.id, job_id, task.order, FragmentStatus::Completed)
                .with_downloaded_bytes(len)
                .with_checksum(checksum),
        )
        .await?;
    }
    progress.add_fragment(len, attempts);
    Ok(FragOutcome::Written)
}

/// Confere a resposta a um pedido com `Range`: 206 precisa trazer exatamente o tamanho pedido;
/// 200 (servidor que ignora `Range`) só serve se trouxer o recurso inteiro, e aí o intervalo é
/// recortado dele.
fn take_range(
    status: u16,
    body: Vec<u8>,
    (start, end): (u64, u64),
    task: &FragmentTask,
) -> Result<Vec<u8>, DownloadError> {
    let wanted = end - start + 1;
    let mismatch = |detail: String| {
        DownloadError::Core(SavorError::network(
            "HLS_SEGMENT_RANGE_MISMATCH",
            format!(
                "Intervalo bytes={start}-{end} do fragmento HLS ({}) na URL {}: {detail}",
                task.label, task.url
            ),
        ))
    };
    if status == 206 {
        if body.len() as u64 != wanted {
            return Err(mismatch(format!(
                "resposta 206 com {} bytes, esperados {wanted}",
                body.len()
            )));
        }
        return Ok(body);
    }
    if (body.len() as u64) <= end {
        return Err(mismatch(format!(
            "o servidor ignorou o Range (status {status}) e mandou só {} bytes",
            body.len()
        )));
    }
    let (from, to) = match (usize::try_from(start), usize::try_from(end)) {
        (Ok(from), Ok(to)) => (from, to),
        _ => return Err(mismatch("intervalo fora do alcance desta máquina".into())),
    };
    Ok(body[from..=to].to_vec())
}

/// Espera um pedaço; pausa, cancelamento forçado ou cancelamento de VOD interrompem na hora.
/// Na parada graciosa da live, o pedaço em curso termina (os que não começaram desistem).
async fn wait_fragment(
    handle: &mut JoinHandle<Result<FragOutcome, DownloadError>>,
    ctx: &TransferContext<'_>,
    live: bool,
) -> Waited {
    loop {
        match tokio::time::timeout(INTERRUPT_POLL, &mut *handle).await {
            Ok(Ok(result)) => return Waited::Done(result),
            Ok(Err(err)) => {
                return Waited::Done(Err(DownloadError::Core(SavorError::download(
                    "HLS_TASK_JOIN_ERROR",
                    format!("Erro de join na task de download de fragmento HLS: {err}"),
                ))))
            }
            Err(_) => {
                let paused = ctx.pause_token.as_ref().is_some_and(PauseToken::is_paused);
                let cancel_now = ctx.cancellation_token.as_ref().is_some_and(|t| {
                    t.is_cancelled() && (!live || t.cancel_mode() == Some(CancelMode::Forced))
                });
                if paused || cancel_now {
                    handle.abort();
                    return Waited::Interrupted;
                }
            }
        }
    }
}

/// Pausa e cancelamento: VOD devolve `Paused`/`Cancelled`; live com parada graciosa e algo já
/// baixado termina com o que tem (Ctrl-C de quem grava a live).
fn check_interrupt(
    ctx: &TransferContext<'_>,
    staging: &StagingArea,
    live: bool,
    have_some: bool,
) -> Option<Interrupt> {
    if ctx.pause_token.as_ref().is_some_and(PauseToken::is_paused) {
        return Some(Interrupt::Fail(DownloadError::Paused(format!(
            "HLS download do job {} pausado cooperativamente",
            staging.job_id()
        ))));
    }
    let token = ctx.cancellation_token.as_ref()?;
    if !token.is_cancelled() {
        return None;
    }
    let mode = token.cancel_mode().unwrap_or(CancelMode::Graceful);
    if live && have_some && mode == CancelMode::Graceful {
        return Some(Interrupt::Finish);
    }
    if mode == CancelMode::Forced {
        let _ = fs::remove_dir_all(staging.job_dir());
    }
    Some(Interrupt::Fail(cancelled_error(ctx, staging.job_id())))
}

fn cancelled_error(ctx: &TransferContext<'_>, job_id: JobId) -> DownloadError {
    let mode = ctx
        .cancellation_token
        .as_ref()
        .and_then(CancellationToken::cancel_mode)
        .unwrap_or(CancelMode::Graceful);
    DownloadError::Cancelled(format!("HLS download do job {job_id} cancelado ({mode:?})"))
}

fn graceful_stop(ctx: &TransferContext<'_>) -> bool {
    ctx.cancellation_token
        .as_ref()
        .is_some_and(|t| t.is_cancelled() && t.cancel_mode() == Some(CancelMode::Graceful))
}

fn next_order(state: &mut TrackState) -> u32 {
    let order = state.order;
    state.order = state.order.saturating_add(1);
    order
}

/// Identidade estável de um pedaço (id do checkpoint e arquivo temporário): faixa, época,
/// tipo, sequência de mídia, URL e intervalo. Igual entre execuções enquanto o pedaço for o mesmo.
fn fragment_identity(
    state: &TrackState,
    kind: &str,
    msn: u64,
    url: &str,
    range: Option<(u64, u64)>,
) -> (String, PathBuf) {
    let digest = blake3::hash(format!("{url}|{range:?}").as_bytes()).to_hex();
    let short = &digest.as_str()[..16];
    let track = state.track;
    let epoch = state.epoch;
    let id = format!("{}:{track}:e{epoch}:{kind}-{msn}-{short}", state.job_id);
    let path = state
        .job_dir
        .join(format!("frag_{track}_e{epoch}_{kind}{msn}_{short}.tmp"));
    (id, path)
}

/// O arquivo do pedaço continua igual ao que o checkpoint registrou (tamanho e, se houver, BLAKE3)?
fn fragment_matches(path: &Path, ck: &FragmentCheckpoint) -> bool {
    let Ok(data) = fs::read(path) else {
        return false;
    };
    if data.len() as u64 != ck.downloaded_bytes {
        return false;
    }
    match ck.checksum {
        Some(ref sum) => blake3::hash(&data).to_hex().as_str() == sum,
        None => true,
    }
}

fn is_transport_stream(data: &[u8]) -> bool {
    !data.is_empty()
        && data.len().is_multiple_of(188)
        && data.as_chunks::<188>().0.iter().all(|p| p[0] == 0x47)
}

/// Junta os pedaços na ordem em `output`, apagando cada pedaço depois de acrescentado.
fn concatenate_fragments(
    fragments: &[(PathBuf, bool)],
    output: &Path,
    prefix: Option<&LivePrefix>,
) -> Result<(u64, String), DownloadError> {
    // A cópia de trabalho só substitui o parcial depois de conferir a integridade.
    let resumed = output.with_extension("resuming");
    let mut out_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(if prefix.is_some() { &resumed } else { output })
        .map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "STAGING_FILE_OPEN_FAILED",
                format!("Erro ao criar/abrir arquivo de staging {output:?}: {err}"),
            ))
        })?;

    let mut total: u64 = 0;
    let mut hasher = blake3::Hasher::new();
    if let Some(saved) = prefix {
        use std::io::Read;
        let mut input = File::open(output).map_err(|_| resume_mismatch())?;
        let mut left = input.metadata().map_err(|_| resume_mismatch())?.len();
        let mut buffer = vec![0; 188 * 512];
        while left > 0 {
            let n = left.min(buffer.len() as u64) as usize;
            input
                .read_exact(&mut buffer[..n])
                .map_err(|_| resume_mismatch())?;
            if !is_transport_stream(&buffer[..n]) {
                return Err(resume_mismatch());
            }
            left -= n as u64;
            hasher.update(&buffer[..n]);
            out_file
                .write_all(&buffer[..n])
                .map_err(|_| resume_mismatch())?;
            total += n as u64;
        }
        if total == 0 || hasher.finalize().to_hex().as_str() != saved.checksum {
            return Err(resume_mismatch());
        }
    }
    for (index, (path, _)) in fragments
        .iter()
        .enumerate()
        .skip(usize::from(prefix.is_some()))
    {
        let buf = fs::read(path).map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "STAGING_FRAGMENT_MISSING",
                format!("Fragmento #{index} não encontrado em {path:?}: {err}"),
            ))
        })?;
        if prefix.is_some() && !is_transport_stream(&buf) {
            return Err(resume_mismatch());
        }
        out_file.write_all(&buf).map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "STAGING_WRITE_FAILED",
                format!("Erro ao concatenar fragmento #{index}: {err}"),
            ))
        })?;
        total += buf.len() as u64;
        hasher.update(&buf);
        // Já está no arquivo final: o pedaço solto só dobraria o uso de disco.
        let _ = fs::remove_file(path);
    }

    out_file.flush().map_err(|err| {
        DownloadError::Core(SavorError::storage(
            "STAGING_FLUSH_FAILED",
            format!("Erro ao dar flush no arquivo de staging: {err}"),
        ))
    })?;
    if prefix.is_some() {
        drop(out_file);
        fs::rename(&resumed, output).map_err(|_| resume_mismatch())?;
        let _ = fs::remove_file(&fragments[0].0);
    }
    Ok((total, hasher.finalize().to_hex().to_string()))
}

/// Início e fim (inclusivo) de um intervalo de bytes; tamanho zero ou estouro é erro de formato.
fn byte_span(start: u64, length: u64) -> Result<(u64, u64), DownloadError> {
    length
        .checked_sub(1)
        .and_then(|len| start.checked_add(len))
        .map(|end| (start, end))
        .ok_or_else(|| {
            DownloadError::Core(SavorError::format(
                "HLS_BYTERANGE_INVALID",
                format!("EXT-X-BYTERANGE inválido: {length}@{start}"),
            ))
        })
}

/// Contêiner da junção: mp4 se a variante usa fMP4 (EXT-X-MAP); senão MPEG-TS.
fn merge_container(video: &HlsMediaPlaylist) -> &'static str {
    let fmp4 =
        video.init_segment.is_some() || video.segments.iter().any(|s| s.init_segment.is_some());
    if fmp4 {
        "mp4"
    } else {
        "ts"
    }
}

fn file_len(path: &Path) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn rename_into(from: &Path, to: &Path) -> Result<(), DownloadError> {
    let _ = fs::remove_file(to);
    fs::rename(from, to).map_err(|err| {
        DownloadError::Core(SavorError::storage(
            "STAGING_RENAME_FAILED",
            format!("Falha ao mover {from:?} para {to:?} no staging: {err}"),
        ))
    })
}

/// BLAKE3 e tamanho do arquivo pronto.
fn hash_file(path: &Path) -> Result<(String, u64), DownloadError> {
    let mut file = File::open(path).map_err(|err| {
        DownloadError::Core(SavorError::storage(
            "STAGING_FILE_READ_FAILED",
            format!("Falha ao ler o arquivo HLS no staging: {err}"),
        ))
    })?;
    let mut hasher = blake3::Hasher::new();
    let len = std::io::copy(&mut file, &mut hasher).map_err(|err| {
        DownloadError::Core(SavorError::storage(
            "STAGING_FILE_READ_FAILED",
            format!("Falha ao ler o arquivo HLS no staging: {err}"),
        ))
    })?;
    Ok((hasher.finalize().to_hex().to_string(), len))
}

fn parse_manifest_url(url: &str) -> Result<Url, DownloadError> {
    Url::parse(url).map_err(|err| {
        DownloadError::Core(SavorError::input(
            "INVALID_MANIFEST_URL",
            format!("URL de manifest HLS inválida {url}: {err}"),
        ))
    })
}

#[async_trait]
impl Downloader for HlsDownloader {
    fn supports(&self, protocol: Protocol) -> bool {
        matches!(protocol, Protocol::Hls)
    }

    async fn transfer(
        &self,
        ctx: TransferContext<'_>,
        artifact: PlannedArtifact,
    ) -> Result<TransferReport, DownloadError> {
        let manifest_url = artifact
            .format
            .url
            .as_ref()
            .map(|u| u.as_str())
            .unwrap_or_else(|| artifact.media_url.as_str());

        let job_id = JobId::from_uuid(*artifact.plan_id.as_uuid());
        // URIs relativas valem contra a URL final (depois de redirecionamentos); as
        // atualizações da live pedem de novo a URL original.
        let (playlist, final_url) = self
            .fetch_playlist_resolved(manifest_url, ctx.user_agent, Some(&artifact.format))
            .await?;
        match playlist {
            HlsPlaylist::Master(master) => {
                self.download_master_inner(
                    &ctx,
                    artifact.id,
                    job_id,
                    &master,
                    &final_url,
                    Some(&artifact.format),
                )
                .await
            }
            HlsPlaylist::Media(playlist) => {
                self.download_single(
                    &ctx,
                    artifact.id,
                    job_id,
                    &playlist,
                    (manifest_url, &final_url),
                    Some(&artifact.format),
                )
                .await
            }
        }
    }
}

/// Auxiliar para resolver uma URL relativa em relação à URL base do manifest HLS.
pub fn resolve_relative_url(base_url: &Url, relative_path: &str) -> Result<String, DownloadError> {
    if relative_path.starts_with("http://") || relative_path.starts_with("https://") {
        return Ok(relative_path.to_string());
    }

    base_url
        .join(relative_path)
        .map(|u| u.to_string())
        .map_err(|err| {
            DownloadError::Core(SavorError::input(
                "RELATIVE_URL_RESOLVE_FAILED",
                format!(
                    "Erro ao resolver URL relativa do HLS '{}': {err}",
                    savor_domain::REDACTED_PLACEHOLDER
                ),
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_iv_keeps_all_64_bits() {
        let msn = (1u64 << 40) + 7;
        let iv = sequence_iv(msn);
        assert_eq!(&iv[..8], &[0u8; 8]);
        assert_eq!(&iv[8..], &msn.to_be_bytes());
    }

    #[test]
    fn byte_span_rejects_zero_length_and_overflow() {
        assert!(byte_span(0, 0).is_err());
        assert!(byte_span(u64::MAX, 2).is_err());
        assert!(matches!(byte_span(6, 3), Ok((6, 8))));
    }
}
