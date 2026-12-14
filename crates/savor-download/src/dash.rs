#![deny(unsafe_code)]

//! Motor de download para playlists de mídia DASH (MPD) com suporte a VOD, Live/Dynamic,
//! seleções multi-período, checkpoints de fragmento e commit atômico.
//!
//! Vídeo e áudio de um DASH vêm em faixas separadas (cada uma com o seu segmento de
//! inicialização). Cada faixa é gravada no seu próprio arquivo e, quando há as duas, o ffmpeg
//! junta sem reencodar (`MergeVideoAudio`), como na junção de vídeo e áudio HLS separados.

use std::collections::HashSet;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use async_trait::async_trait;
use futures_util::StreamExt;

use savor_domain::errors::{DownloadError, SavorError};
use savor_domain::ids::{ArtifactId, JobId};
use savor_domain::job::{FragmentCheckpoint, FragmentStatus};
use savor_domain::media::Protocol;
use savor_domain::plan::PlannedArtifact;
use savor_domain::progress::{ProgressSnapshot, ProgressThrottleConfig, ProgressThrottler};
use savor_media::dash::model::{DashSegment, MpdDocument, MpdType};
use savor_media::dash::parser::parse_mpd;
use savor_media::dash::selector::{
    generate_dash_multi_period_segments, select_dash_multi_period_representations,
    DashSelectionCriteria,
};
use savor_media::ffmpeg::FFmpegBackend;
use savor_media::{MediaBackend, MediaOperation};
use savor_net::http_client::{HttpClient, HttpRequest};
use savor_net::{AsyncSleeper, RetryPolicy};

use crate::cancellation::CancelMode;
use crate::hls::FragmentStore;
use crate::http::ProgressCallback;
use crate::retry::{seed_from, send_with_retry, FetchRetry};
use crate::{Downloader, TransferContext, TransferReport};

/// Motor de download DASH (VOD e Live).
#[derive(Clone)]
pub struct DashDownloader {
    client: Arc<dyn HttpClient>,
    progress_callback: Option<ProgressCallback>,
    throttle_config: ProgressThrottleConfig,
    concurrency: usize,
    fragment_store: Option<Arc<dyn FragmentStore>>,
    live_poll_interval: Duration,
    max_live_polls: Option<usize>,
    selection_criteria: DashSelectionCriteria,
    retry: FetchRetry,
    media_backend: Option<Arc<dyn MediaBackend>>,
}

impl fmt::Debug for DashDownloader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DashDownloader")
            .field("throttle_config", &self.throttle_config)
            .field("concurrency", &self.concurrency)
            .field("has_fragment_store", &self.fragment_store.is_some())
            .field("has_progress_callback", &self.progress_callback.is_some())
            .field("live_poll_interval", &self.live_poll_interval)
            .field("max_live_polls", &self.max_live_polls)
            .field("selection_criteria", &self.selection_criteria)
            .field("retry", &self.retry)
            .field("has_media_backend", &self.media_backend.is_some())
            .finish()
    }
}

impl DashDownloader {
    /// Cria uma nova instância de `DashDownloader`.
    pub fn new(client: Arc<dyn HttpClient>) -> Self {
        Self {
            client,
            progress_callback: None,
            throttle_config: ProgressThrottleConfig::default(),
            concurrency: 1,
            fragment_store: None,
            live_poll_interval: Duration::from_secs(1),
            max_live_polls: None,
            selection_criteria: DashSelectionCriteria::default(),
            retry: FetchRetry::default(),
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

    /// Configura a concorrência máxima de transferência de segmentos: até `concurrency` pedaços
    /// são pedidos ao mesmo tempo e gravados na ordem do manifesto.
    pub fn with_concurrency(mut self, concurrency: usize) -> Self {
        self.concurrency = concurrency.max(1);
        self
    }

    /// Configura o armazenador de pontos de controle (`FragmentStore`) para retomada.
    pub fn with_fragment_store(mut self, store: Arc<dyn FragmentStore>) -> Self {
        self.fragment_store = Some(store);
        self
    }

    /// Configura o intervalo de polling para playlists DASH live/dynamic.
    pub fn with_live_poll_interval(mut self, interval: Duration) -> Self {
        self.live_poll_interval = interval;
        self
    }

    /// Configura um limite máximo de ciclos de polling para DASH live.
    pub fn with_max_live_polls(mut self, max_polls: usize) -> Self {
        self.max_live_polls = Some(max_polls);
        self
    }

    /// Configura critérios de seleção de faixas DASH.
    pub fn with_selection_criteria(mut self, criteria: DashSelectionCriteria) -> Self {
        self.selection_criteria = criteria;
        self
    }

    /// Configura a repetição de pedidos com status HTTP transitório (408, 425, 429, 5xx) e erro
    /// de rede transitório. Padrão: até 8 repetições (o padrão de `download.retries`), espera de
    /// 0,5 s dobrando até 30 s, com variação. `RetryPolicy::disabled()` desliga.
    pub fn with_retry_policy(mut self, policy: RetryPolicy) -> Self {
        self.retry.policy = policy;
        self
    }

    /// Maior espera pedida por `Retry-After` que o baixador aceita (padrão 60 s).
    pub fn with_max_retry_after(mut self, limit: Duration) -> Self {
        self.retry.max_retry_after = limit;
        self
    }

    /// Troca o relógio de espera entre tentativas (testes usam um relógio falso).
    pub fn with_retry_sleeper(mut self, sleeper: Arc<dyn AsyncSleeper>) -> Self {
        self.retry.sleeper = sleeper;
        self
    }

    /// Troca o backend que junta vídeo e áudio. Padrão: o ffmpeg do PATH, procurado só na hora
    /// de juntar (testes usam um backend falso).
    pub fn with_media_backend(mut self, backend: Arc<dyn MediaBackend>) -> Self {
        self.media_backend = Some(backend);
        self
    }

    /// Política de repetição em uso.
    pub fn retry_policy(&self) -> &RetryPolicy {
        &self.retry.policy
    }

    /// Retorna o `HttpClient` interno.
    pub fn client(&self) -> &Arc<dyn HttpClient> {
        &self.client
    }

    /// Retorna a concorrência configurada.
    pub fn concurrency(&self) -> usize {
        self.concurrency
    }

    /// Baixa e faz parse de um manifesto XML MPD DASH a partir da URL especificada.
    pub async fn fetch_mpd(
        &self,
        manifest_url: &str,
        user_agent: Option<&str>,
    ) -> Result<MpdDocument, DownloadError> {
        self.fetch_mpd_with_format(manifest_url, user_agent, None)
            .await
    }

    async fn fetch_mpd_with_format(
        &self,
        manifest_url: &str,
        user_agent: Option<&str>,
        format: Option<&savor_domain::formats::MediaFormat>,
    ) -> Result<MpdDocument, DownloadError> {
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
                "Erro ao obter manifesto MPD na URL {}: {}",
                savor_domain::observability::sanitize_url_for_tracing(manifest_url),
                savor_domain::redaction::redact_sensitive_info(&err.to_string())
            ))
        })?;

        if !retried.response.is_success() {
            return Err(DownloadError::Core(SavorError::network(
                "DASH_MANIFEST_FETCH_FAILED",
                format!(
                    "Status HTTP {} ao obter manifesto MPD {} ({})",
                    retried.response.status_code,
                    manifest_url,
                    retried.failure_detail(self.retry.max_retry_after)
                ),
            )));
        }
        let resp = retried.response;

        let body_str = String::from_utf8(resp.body).map_err(|err| {
            DownloadError::Core(SavorError::format(
                "DASH_MANIFEST_UTF8_ERROR",
                format!("Manifesto MPD não é UTF-8 válido: {err}"),
            ))
        })?;

        parse_mpd(&body_str).map_err(|err| DownloadError::Core(err.to_savor_error()))
    }

    /// Baixa um stream DASH (VOD ou Live): cada faixa (vídeo, áudio) no seu arquivo de staging;
    /// com as duas, junta com o ffmpeg. Como o HLS, deixa o arquivo pronto em
    /// `staging.staged_artifact_path(artifact_id)` (pasta do `job_id`); quem publica no destino é
    /// quem chamou (na CLI, `savor-core::execution`, que grava o checkpoint e faz o commit).
    pub async fn download_mpd_stream(
        &self,
        ctx: &TransferContext<'_>,
        artifact_id: ArtifactId,
        job_id: JobId,
        artifact: &PlannedArtifact,
        manifest_url: &str,
    ) -> Result<TransferReport, DownloadError> {
        let start_time = Instant::now();
        let staging = ctx.staging_area(job_id);
        staging.create_dirs()?;

        // Carregar checkpoints existentes para retomada
        let mut completed_checkpoints: HashSet<u32> = HashSet::new();
        if let Some(ref store) = self.fragment_store {
            let existing = store.load_checkpoints(job_id).await?;
            for ck in existing {
                if ck.status == FragmentStatus::Completed {
                    completed_checkpoints.insert(ck.sequence);
                }
            }
        }

        // Uma faixa por arquivo. Só continua do fim (acréscimo) quando há checkpoint de pedaços já
        // gravados; sem checkpoint, tudo é baixado de novo e a faixa começa vazia (senão, uma
        // tentativa anterior interrompida deixaria bytes repetidos no começo).
        let resuming = !completed_checkpoints.is_empty();
        let video_path = staging
            .job_dir()
            .join(format!("art_{artifact_id}.video.tmp"));
        let audio_path = staging
            .job_dir()
            .join(format!("art_{artifact_id}.audio.tmp"));
        let mut video_file = open_track_file(&video_path, resuming)?;
        let mut audio_file = open_track_file(&audio_path, resuming)?;

        let mut downloaded_keys: HashSet<String> = HashSet::new();
        let mut sequence_counter: u32 = 0;
        let mut total_bytes_transferred: u64 = 0;

        let throttler = Arc::new(Mutex::new(ProgressThrottler::new(
            self.throttle_config.clone(),
        )));

        let mut poll_count = 0usize;
        let mut idle_poll_count = 0usize;

        loop {
            poll_count += 1;

            let mpd = self
                .fetch_mpd_with_format(manifest_url, ctx.user_agent, Some(&artifact.format))
                .await?;

            let multi_selection = select_dash_multi_period_representations(
                &mpd,
                &self.selection_criteria,
                Some(manifest_url),
            )
            .map_err(DownloadError::Core)?;

            // Gerar segmentos de vídeo e áudio se houver; cada um leva a sua faixa.
            let mut segments_to_download: Vec<(Track, DashSegment)> = Vec::new();

            let video_multi = generate_dash_multi_period_segments(
                &mpd,
                &multi_selection,
                true,
                Some(manifest_url),
            );
            segments_to_download.extend(
                video_multi
                    .segments
                    .into_iter()
                    .map(|segment| (Track::Video, segment)),
            );

            let audio_multi = generate_dash_multi_period_segments(
                &mpd,
                &multi_selection,
                false,
                Some(manifest_url),
            );
            segments_to_download.extend(
                audio_multi
                    .segments
                    .into_iter()
                    .map(|segment| (Track::Audio, segment)),
            );

            let mut new_segments_in_this_poll = 0usize;
            let mut pending: Vec<(u32, Track, DashSegment)> = Vec::new();

            for (track, segment) in segments_to_download {
                // O trecho (`Range`) entra na chave: numa `SegmentList` com `mediaRange`, vários
                // pedaços usam a mesma URL.
                let seg_key = format!(
                    "seg:{}:{}:{}:{:.3}:{}",
                    segment.period_index,
                    segment.is_init,
                    segment.url,
                    segment.start_secs,
                    segment
                        .byte_range
                        .as_ref()
                        .map(|range| range.to_range_header())
                        .unwrap_or_default()
                );

                if downloaded_keys.contains(&seg_key) {
                    continue;
                }
                downloaded_keys.insert(seg_key);
                new_segments_in_this_poll += 1;

                let seq = sequence_counter;
                sequence_counter += 1;

                // Se já estiver em completed_checkpoints, apenas pular o download HTTP
                if completed_checkpoints.contains(&seq) {
                    continue;
                }
                pending.push((seq, track, segment));
            }

            // Até `concurrency` pedaços são pedidos ao mesmo tempo; `buffered` devolve na ordem do
            // manifesto, então o arquivo é gravado na mesma ordem de antes. Sair do laço (erro,
            // pausa, cancelamento) solta o fluxo e cancela os pedidos que ainda estavam em curso.
            let mut fetches =
                futures_util::stream::iter(pending.into_iter().map(|(seq, track, segment)| {
                    let client = Arc::clone(&self.client);
                    let retry = self.retry.clone();
                    let mut req = HttpRequest::get(&segment.url);
                    req = crate::apply_format_headers(req, &segment.url, &artifact.format);
                    if let Some(ua) = ctx.user_agent {
                        if !req.headers.contains_key("user-agent") {
                            req = req.with_header("User-Agent", ua);
                        }
                    }
                    if let Some(ref br) = segment.byte_range {
                        req = req.with_header("Range", br.to_range_header());
                    }
                    async move {
                        let result =
                            fetch_dash_segment(client, req, retry, &segment.url, seq).await;
                        (seq, track, result)
                    }
                }))
                .buffered(self.concurrency);

            while let Some((seq, track, result)) = fetches.next().await {
                // Se a pausa tiver sido solicitada cooperativamente, interrompe e salva checkpoint
                if ctx.pause_token.as_ref().is_some_and(|t| t.is_paused()) {
                    return Err(DownloadError::Paused(format!(
                        "DASH download do job {job_id} pausado cooperativamente"
                    )));
                }

                if let Some(token) = ctx.cancellation_token.as_ref() {
                    if token.is_cancelled() {
                        if token.cancel_mode() == Some(CancelMode::Forced) {
                            let _ = std::fs::remove_dir_all(staging.job_dir());
                        }
                        return Err(DownloadError::Cancelled(format!(
                            "DASH download do job {} cancelado ({:?})",
                            job_id,
                            token.cancel_mode().unwrap_or(CancelMode::Graceful)
                        )));
                    }
                }

                let (body, attempts) = result?;
                let bytes_len = body.len() as u64;
                let output_file = match track {
                    Track::Video => &mut video_file,
                    Track::Audio => &mut audio_file,
                };
                output_file.write_all(&body).map_err(|err| {
                    DownloadError::Core(SavorError::storage(
                        "STAGING_WRITE_FAILED",
                        format!("Falha ao gravar segmento DASH no staging: {err}"),
                    ))
                })?;

                output_file.flush().map_err(|err| {
                    DownloadError::Core(SavorError::storage(
                        "STAGING_FLUSH_FAILED",
                        format!("Falha ao descarregar buffer no staging: {err}"),
                    ))
                })?;

                total_bytes_transferred += bytes_len;

                if let Some(ref store) = self.fragment_store {
                    let checkpoint = FragmentCheckpoint::new(
                        format!("{job_id}:seq-{seq}"),
                        job_id,
                        seq,
                        FragmentStatus::Completed,
                    )
                    .with_downloaded_bytes(bytes_len);
                    let _ = store.save_checkpoint(checkpoint).await;
                }

                if let Some(ref cb) = self.progress_callback {
                    let snapshot = ProgressSnapshot {
                        job_id,
                        bytes_downloaded: total_bytes_transferred,
                        total_bytes: artifact.expected_size_bytes,
                        speed_bps: None,
                        eta_seconds: None,
                        fragment_index: Some(seq),
                        total_fragments: None,
                        attempt: attempts,
                    };
                    let mut th = throttler.lock().map_err(|_| {
                        DownloadError::Core(SavorError::storage(
                            "MUTEX_POISONED",
                            "Throttler mutex envenenado",
                        ))
                    })?;
                    if th.process(&snapshot, SystemTime::now()) {
                        cb(&snapshot);
                    }
                }
            }
            drop(fetches);

            if mpd.mpd_type == MpdType::Dynamic {
                if new_segments_in_this_poll == 0 {
                    idle_poll_count += 1;
                } else {
                    idle_poll_count = 0;
                }

                if let Some(max_polls) = self.max_live_polls {
                    if poll_count >= max_polls {
                        break;
                    }
                }

                // Se não há novos segmentos após 3 atualizações consecutivas de live, considerar finalizado
                if idle_poll_count >= 3 {
                    break;
                }

                let poll_dur = mpd
                    .minimum_update_period_secs
                    .map(Duration::from_secs_f64)
                    .unwrap_or(self.live_poll_interval);

                tokio::time::sleep(poll_dur).await;
            } else {
                break;
            }
        }

        drop(video_file);
        drop(audio_file);
        let ready_path = self
            .finish_tracks(&staging, artifact_id, artifact, &video_path, &audio_path)
            .await?;

        // O arquivo pronto fica no lugar combinado com quem chamou (o mesmo do HLS).
        let staged_path = staging.staged_artifact_path(artifact_id);
        if ready_path != staged_path {
            let _ = fs::remove_file(&staged_path);
            fs::rename(&ready_path, &staged_path).map_err(|err| {
                DownloadError::Core(SavorError::storage(
                    "STAGING_RENAME_FAILED",
                    format!("Falha ao preparar o arquivo DASH no staging: {err}"),
                ))
            })?;
        }
        let (checksum, final_bytes) = hash_file(&staged_path)?;

        // Notificar final no callback de progresso se houver
        if let Some(ref cb) = self.progress_callback {
            let final_snapshot = ProgressSnapshot {
                job_id,
                bytes_downloaded: total_bytes_transferred,
                total_bytes: artifact.expected_size_bytes,
                speed_bps: None,
                eta_seconds: None,
                fragment_index: None,
                total_fragments: None,
                attempt: 1,
            };
            cb(&final_snapshot);
        }

        let elapsed = start_time.elapsed();
        Ok(TransferReport::new(artifact_id, final_bytes, elapsed).with_checksum(checksum))
    }

    /// Fecha as faixas: com vídeo e áudio, junta as duas num arquivo (ffmpeg, sem reencodar);
    /// com uma só, ela já é o arquivo. Devolve o caminho do arquivo pronto para o commit.
    async fn finish_tracks(
        &self,
        staging: &crate::StagingArea,
        artifact_id: ArtifactId,
        artifact: &PlannedArtifact,
        video_path: &Path,
        audio_path: &Path,
    ) -> Result<PathBuf, DownloadError> {
        let video_len = file_len(video_path);
        let audio_len = file_len(audio_path);
        if video_len == 0 && audio_len == 0 {
            let _ = fs::remove_file(video_path);
            let _ = fs::remove_file(audio_path);
            return Err(DownloadError::Core(SavorError::format(
                "DASH_NO_SEGMENTS",
                "O manifesto DASH não gerou nenhum pedaço de mídia para baixar",
            )));
        }
        if video_len == 0 || audio_len == 0 {
            let (keep, empty) = if audio_len > 0 {
                (audio_path, video_path)
            } else {
                (video_path, audio_path)
            };
            let _ = fs::remove_file(empty);
            return Ok(keep.to_path_buf());
        }

        let backend: Arc<dyn MediaBackend> = match &self.media_backend {
            Some(backend) => Arc::clone(backend),
            None => Arc::new(FFmpegBackend::discover().await.map_err(|err| {
                DownloadError::Core(SavorError::media(
                    "DASH_MERGE_UNAVAILABLE",
                    format!(
                        "Este DASH tem vídeo e áudio em faixas separadas; para juntar é preciso \
                         ffmpeg e ffprobe no PATH ({err})"
                    ),
                ))
            })?),
        };
        let merged_path = staging.job_dir().join(format!(
            "art_{artifact_id}.merged.{}",
            dash_container_ext(artifact)
        ));
        let _ = fs::remove_file(&merged_path);
        backend
            .execute(MediaOperation::MergeVideoAudio {
                video_path: video_path.to_path_buf(),
                audio_path: audio_path.to_path_buf(),
                output_path: merged_path.clone(),
            })
            .await
            .map_err(|err| {
                DownloadError::Core(SavorError::media(
                    "DASH_MERGE_FAILED",
                    format!(
                        "Falha ao juntar vídeo e áudio do DASH: {}",
                        savor_domain::redaction::redact_sensitive_info(&err.to_string())
                    ),
                ))
            })?;
        if file_len(&merged_path) == 0 {
            return Err(DownloadError::Core(SavorError::media(
                "DASH_MERGE_FAILED",
                "A junção de vídeo e áudio do DASH não gerou arquivo",
            )));
        }
        let _ = fs::remove_file(video_path);
        let _ = fs::remove_file(audio_path);
        Ok(merged_path)
    }
}

/// Faixa de um segmento DASH.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Track {
    Video,
    Audio,
}

fn open_track_file(path: &Path, append: bool) -> Result<File, DownloadError> {
    let mut options = OpenOptions::new();
    options.create(true);
    if append {
        options.append(true);
    } else {
        options.write(true).truncate(true);
    }
    options.open(path).map_err(|err| {
        DownloadError::Core(SavorError::storage(
            "STAGING_FILE_OPEN_FAILED",
            format!("Falha ao abrir arquivo temporário no staging {path:?}: {err}"),
        ))
    })
}

fn file_len(path: &Path) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// BLAKE3 e tamanho do arquivo pronto.
fn hash_file(path: &Path) -> Result<(String, u64), DownloadError> {
    let mut file = File::open(path).map_err(|err| {
        DownloadError::Core(SavorError::storage(
            "STAGING_FILE_READ_FAILED",
            format!("Falha ao ler o arquivo DASH no staging: {err}"),
        ))
    })?;
    let mut hasher = blake3::Hasher::new();
    let len = std::io::copy(&mut file, &mut hasher).map_err(|err| {
        DownloadError::Core(SavorError::storage(
            "STAGING_FILE_READ_FAILED",
            format!("Falha ao ler o arquivo DASH no staging: {err}"),
        ))
    })?;
    Ok((hasher.finalize().to_hex().to_string(), len))
}

/// Contêiner da junção: a extensão do arquivo final ou a do formato, se for de vídeo
/// conhecido; senão `mp4` (como a CLI faz com `.mpd`).
fn dash_container_ext(artifact: &PlannedArtifact) -> String {
    const KNOWN: &[&str] = &["mp4", "m4v", "mov", "mkv", "webm"];
    let from_name = Path::new(&artifact.destination_filename)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    let from_format = artifact.format.ext.to_ascii_lowercase();
    from_name
        .filter(|ext| KNOWN.contains(&ext.as_str()))
        .or_else(|| KNOWN.contains(&from_format.as_str()).then_some(from_format))
        .unwrap_or_else(|| "mp4".to_string())
}

/// Baixa um pedaço DASH com repetição; devolve o corpo e quantas tentativas foram feitas.
async fn fetch_dash_segment(
    client: Arc<dyn HttpClient>,
    req: HttpRequest,
    retry: FetchRetry,
    url: &str,
    seq: u32,
) -> Result<(Vec<u8>, u32), DownloadError> {
    let retried = send_with_retry(
        client.as_ref(),
        req,
        &retry,
        seed_from(url) ^ u64::from(seq),
    )
    .await
    .map_err(|err| {
        DownloadError::Network(format!(
            "Erro de rede ao baixar segmento DASH URL {}: {}",
            savor_domain::observability::sanitize_url_for_tracing(url),
            savor_domain::redaction::redact_sensitive_info(&err.to_string())
        ))
    })?;

    if !retried.response.is_success() && retried.response.status_code != 206 {
        return Err(DownloadError::Core(SavorError::network(
            "DASH_SEGMENT_FETCH_FAILED",
            format!(
                "Status HTTP {} ao baixar segmento DASH URL {} ({})",
                retried.response.status_code,
                url,
                retried.failure_detail(retry.max_retry_after)
            ),
        )));
    }
    Ok((retried.response.body, retried.attempts))
}

#[async_trait]
impl Downloader for DashDownloader {
    fn supports(&self, protocol: Protocol) -> bool {
        protocol == Protocol::Dash
    }

    async fn transfer(
        &self,
        ctx: TransferContext<'_>,
        artifact: PlannedArtifact,
    ) -> Result<TransferReport, DownloadError> {
        let manifest_str = artifact.media_url.as_str().to_string();
        // Mesma pasta de staging do HLS e da CLI: a do plano.
        let job_id = JobId::from_uuid(*artifact.plan_id.as_uuid());
        self.download_mpd_stream(&ctx, artifact.id, job_id, &artifact, &manifest_str)
            .await
    }
}
