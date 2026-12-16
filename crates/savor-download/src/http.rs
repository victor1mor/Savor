#![deny(unsafe_code)]

//! Motor de download HTTP/HTTPS direto com streaming, gravação em staging e métricas de progresso.

use std::fmt;
use std::fs::File;
use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use async_trait::async_trait;
use futures_util::StreamExt;

use savor_domain::errors::{DownloadError, SavorError};
use savor_domain::ids::JobId;
use savor_domain::media::Protocol;
use savor_domain::plan::PlannedArtifact;
use savor_domain::progress::{ProgressSnapshot, ProgressThrottleConfig, ProgressThrottler};
use savor_net::http_client::{HttpClient, HttpRequest, HttpStreamResponse};
use savor_net::{parse_retry_after, AsyncSleeper, RetryPolicy};

use crate::retry::{
    is_retryable_network_error, seed_from, send_stream_with_retry, send_with_retry, FetchRetry,
};
use crate::{
    cancellation::CancelMode, identity::RemoteIdentity, Downloader, TransferContext, TransferReport,
};

/// Falha de uma tentativa do download em fluxo: `Resumable` é queda de rede no meio do corpo
/// (ou corpo mais curto que o anunciado), que a próxima tentativa retoma do byte onde parou.
enum AttemptError {
    Resumable(DownloadError),
    Final(DownloadError),
}

impl From<DownloadError> for AttemptError {
    fn from(error: DownloadError) -> Self {
        AttemptError::Final(error)
    }
}

fn is_resumable_body_error(error: &SavorError) -> bool {
    is_retryable_network_error(error) || error.code.as_str() == "TRUNCATED_BODY"
}

// A resposta final ainda pode trazer um prazo, mesmo sem repetições configuradas.
fn check_rate_limit(
    code: Option<&'static str>,
    response: &HttpStreamResponse,
) -> Result<(), DownloadError> {
    let Some(code) = code.filter(|_| response.status_code == 429) else {
        return Ok(());
    };
    let wait = response
        .headers
        .get("retry-after")
        .and_then(|raw| parse_retry_after(raw, SystemTime::now()))
        .map_or_else(
            || "mais tarde".to_string(),
            |d| {
                format!(
                    "após {} s (Retry-After)",
                    d.as_nanos().div_ceil(1_000_000_000)
                )
            },
        );
    Err(
        SavorError::rate_limit(code, format!("HTTP 429 ao baixar a mídia. Tente {wait}"))
            .with_context("429")
            .into(),
    )
}

/// Type alias para um callback de progresso opcional.
pub type ProgressCallback = Arc<dyn Fn(&ProgressSnapshot) + Send + Sync>;

/// Motor de download HTTP/HTTPS direto.
#[derive(Clone)]
pub struct HttpDownloader {
    client: Arc<dyn HttpClient>,
    rate_limit_code: Option<&'static str>,
    progress_callback: Option<ProgressCallback>,
    throttle_config: ProgressThrottleConfig,
    retry: FetchRetry,
}

impl fmt::Debug for HttpDownloader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpDownloader")
            .field("throttle_config", &self.throttle_config)
            .field("has_progress_callback", &self.progress_callback.is_some())
            .field("retry", &self.retry)
            .finish()
    }
}

/// Tamanho padrão de chunk para transferências por `Range` (5 MiB).
const RANGE_CHUNK_SIZE_BYTES: u64 = 5 * 1024 * 1024;
/// Limite mínimo para ativar chunks `Range` em URLs do `googlevideo.com` (1 MiB).
const GOOGLEVIDEO_CHUNK_THRESHOLD_BYTES: u64 = 1024 * 1024;

fn should_prefer_chunked_range(url: &str, expected_size_bytes: Option<u64>) -> bool {
    url.contains("googlevideo.com/")
        && expected_size_bytes.is_some_and(|size| size > GOOGLEVIDEO_CHUNK_THRESHOLD_BYTES)
}

fn parse_content_range(header: &str) -> Option<(u64, u64, u64)> {
    let rest = header.strip_prefix("bytes ")?;
    let (range, total) = rest.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    Some((
        start.parse::<u64>().ok()?,
        end.parse::<u64>().ok()?,
        total.parse::<u64>().ok()?,
    ))
}

/// Total de `Content-Range: bytes */TOTAL` (resposta 416).
fn parse_unsatisfied_range_total(header: &str) -> Option<u64> {
    header
        .trim()
        .strip_prefix("bytes")?
        .trim_start()
        .strip_prefix("*/")?
        .trim()
        .parse::<u64>()
        .ok()
}

/// Identidade de referência para retomar do staging. A salva no staging (escrita pela tentativa
/// mais recente) tem prioridade; `ctx.previous_identity` só vale quando o staging não tem nenhuma.
/// Identidade sem nenhum atributo conta como ausente.
fn reference_identity(
    staging: &crate::StagingArea,
    artifact: &PlannedArtifact,
    from_context: Option<&RemoteIdentity>,
) -> Option<RemoteIdentity> {
    staging
        .load_remote_identity(artifact.id)
        .filter(RemoteIdentity::has_identity)
        .or_else(|| {
            from_context
                .filter(|identity| identity.has_identity())
                .cloned()
        })
}

/// Confirmação positiva de que é o mesmo recurso: compatível e com pelo menos um atributo
/// (tamanho, ETag ou Last-Modified) presente nos dois lados e igual.
fn identity_confirms(previous: &RemoteIdentity, remote: &RemoteIdentity) -> bool {
    fn same<T: PartialEq>(a: &Option<T>, b: &Option<T>) -> bool {
        matches!((a, b), (Some(a), Some(b)) if a == b)
    }
    previous.is_compatible_with(remote)
        && (same(&previous.content_length, &remote.content_length)
            || same(&previous.etag, &remote.etag)
            || same(&previous.last_modified, &remote.last_modified))
}

fn staged_len(path: &std::path::Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn create_staged_file(path: &std::path::Path) -> Result<File, DownloadError> {
    File::create(path).map_err(|err| {
        DownloadError::Core(SavorError::storage(
            "STAGING_FILE_CREATE_FAILED",
            format!(
                "Falha ao criar arquivo de staging '{}': {}",
                path.display(),
                err
            ),
        ))
    })
}

fn open_staged_append(path: &std::path::Path) -> Result<File, DownloadError> {
    std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "STAGING_FILE_OPEN_FAILED",
                format!(
                    "Falha ao abrir arquivo de staging em append '{}': {}",
                    path.display(),
                    err
                ),
            ))
        })
}

/// BLAKE3 dos primeiros `len` bytes do staging (para continuar o hash de uma retomada).
fn hash_staged_prefix(path: &std::path::Path, len: u64) -> Result<blake3::Hasher, DownloadError> {
    let mut hasher = blake3::Hasher::new();
    let file = File::open(path).map_err(|err| {
        DownloadError::Core(SavorError::storage(
            "STAGING_FILE_OPEN_FAILED",
            format!("Falha ao reabrir staging para hash BLAKE3: {err}"),
        ))
    })?;
    let copied =
        std::io::copy(&mut std::io::Read::take(file, len), &mut hasher).map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "STAGING_FILE_READ_FAILED",
                format!("Falha ao ler staging para retomar hash BLAKE3: {err}"),
            ))
        })?;
    if copied != len {
        return Err(DownloadError::Core(SavorError::storage(
            "STAGING_FILE_READ_FAILED",
            format!("Staging tem {copied} bytes, mas eram esperados {len}"),
        )));
    }
    Ok(hasher)
}

fn remote_changed_error(offset: u64, detail: &str) -> DownloadError {
    DownloadError::Core(SavorError::network(
        "REMOTE_CHANGED_DURING_DOWNLOAD",
        format!(
            "O recurso remoto mudou no meio do download em blocos (byte {offset}: {detail}); \
             o arquivo não será emendado com pedaços de duas versões"
        ),
    ))
}

/// Estado do download em blocos (`Range`), reiniciável do zero.
struct ChunkedState {
    file: File,
    offset: u64,
    hasher: blake3::Hasher,
    /// Identidade contra a qual cada bloco é conferido: a salva (retomada) ou a do 1º bloco.
    known_identity: Option<RemoteIdentity>,
    /// Total informado pelo servidor (Content-Range / Content-Length). Único usado na
    /// integridade; o tamanho do plano é só estimativa.
    server_total: Option<u64>,
    /// Retomada do staging ainda não confirmada pelo servidor.
    resuming: bool,
}

impl ChunkedState {
    /// Descarta o staging e recomeça do byte 0 (identidade desconhecida até o próximo bloco).
    fn restart(&mut self, path: &std::path::Path) -> Result<(), DownloadError> {
        self.file = create_staged_file(path)?;
        self.offset = 0;
        self.hasher = blake3::Hasher::new();
        self.known_identity = None;
        self.server_total = None;
        self.resuming = false;
        Ok(())
    }
}

impl HttpDownloader {
    /// Cria uma nova instância de `HttpDownloader` utilizando o `HttpClient` fornecido.
    pub fn new(client: Arc<dyn HttpClient>) -> Self {
        Self {
            client,
            rate_limit_code: None,
            progress_callback: None,
            throttle_config: ProgressThrottleConfig::default(),
            retry: FetchRetry::default(),
        }
    }

    /// Identifica um HTTP 429 definitivo para filas que suspendem novos itens.
    pub fn with_rate_limit_code(mut self, code: &'static str) -> Self {
        self.rate_limit_code = Some(code);
        self
    }

    /// Configura a repetição: pedido com status HTTP transitório (408, 425, 429, 5xx) ou erro de
    /// rede transitório é repetido, e queda no meio do corpo é retomada do byte onde parou.
    /// Padrão: até 8 repetições (o padrão de `download.retries`), espera de 0,5 s dobrando até
    /// 30 s, com variação. `RetryPolicy::disabled()` desliga.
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

    /// Configura um callback para receber atualizações de progresso throttled.
    pub fn with_progress_callback(
        mut self,
        callback: impl Fn(&ProgressSnapshot) + Send + Sync + 'static,
    ) -> Self {
        self.progress_callback = Some(Arc::new(callback));
        self
    }

    /// Configura os parâmetros de throttling de progresso.
    pub fn with_throttle_config(mut self, config: ProgressThrottleConfig) -> Self {
        self.throttle_config = config;
        self
    }

    /// Política de repetição em uso.
    pub fn retry_policy(&self) -> &RetryPolicy {
        &self.retry.policy
    }

    /// Retorna uma referência ao `HttpClient` interno.
    pub fn client(&self) -> &Arc<dyn HttpClient> {
        &self.client
    }

    /// Baixa o recurso em chunks consecutivos usando `Range: bytes=start-end` (HTTP 206).
    /// Necessário para CDNs que recusam GET sem Range (403) ou aplicam throttling severo em streams contínuos.
    ///
    /// Com `resume_identity` (identidade salva de uma tentativa anterior) e um arquivo parcial no
    /// staging, retoma do byte onde parou; se o servidor mostrar outro recurso, recomeça do zero.
    /// Se o recurso mudar no meio (total do `Content-Range`, ETag ou Last-Modified diferentes
    /// entre blocos), falha em vez de emendar pedaços de duas versões.
    async fn transfer_chunked_range(
        &self,
        ctx: &TransferContext<'_>,
        artifact: &PlannedArtifact,
        staging: &crate::StagingArea,
        staged_path: &std::path::Path,
        start_time: Instant,
        resume_identity: Option<RemoteIdentity>,
    ) -> Result<TransferReport, DownloadError> {
        let job_id = JobId::from_uuid(*artifact.plan_id.as_uuid());
        let existing_len = staged_len(staged_path);
        let resume = resume_identity.filter(|_| existing_len > 0);
        let mut st = match resume {
            Some(identity) => ChunkedState {
                file: open_staged_append(staged_path)?,
                offset: existing_len,
                hasher: hash_staged_prefix(staged_path, existing_len)?,
                server_total: identity.content_length,
                known_identity: Some(identity),
                resuming: true,
            },
            None => ChunkedState {
                file: create_staged_file(staged_path)?,
                offset: 0,
                hasher: blake3::Hasher::new(),
                known_identity: None,
                server_total: None,
                resuming: false,
            },
        };

        let mut throttler = ProgressThrottler::new(self.throttle_config.clone());
        let seed = seed_from(artifact.media_url.as_str());
        // Quedas seguidas no meio de um chunk; zera quando um chunk termina inteiro.
        let mut body_failures = 0u32;

        'chunks: loop {
            // Só o total do servidor encerra; o tamanho do plano apenas dimensiona o 1º pedido.
            if let Some(total) = st.server_total {
                if st.offset >= total {
                    break;
                }
            }
            let offset = st.offset;
            let end = match st.server_total.or(artifact.expected_size_bytes) {
                Some(total) if total > offset => {
                    (offset + RANGE_CHUNK_SIZE_BYTES - 1).min(total - 1)
                }
                _ => offset + RANGE_CHUNK_SIZE_BYTES - 1,
            };

            let mut req = HttpRequest::get(artifact.media_url.as_str());
            req = crate::apply_format_headers(req, artifact.media_url.as_str(), &artifact.format);
            req = req.with_header("Range", format!("bytes={offset}-{end}"));
            if let Some(ua) = ctx.user_agent {
                if !req.headers.contains_key("user-agent") {
                    req = req.with_header("User-Agent", ua);
                }
            }

            let retried = send_stream_with_retry(self.client.as_ref(), req, &self.retry, seed)
                .await
                .map_err(|err| {
                    DownloadError::Network(format!(
                        "Erro de rede no chunk bytes={offset}-{end} de {}: {}",
                        savor_domain::observability::sanitize_url_for_tracing(
                            artifact.media_url.as_str()
                        ),
                        savor_domain::redaction::redact_sensitive_info(&err.to_string())
                    ))
                })?;
            let detail = retried.failure_detail(self.retry.max_retry_after);
            let mut response = retried.response;

            if response.status_code == 416 && offset > 0 {
                // Nada a partir de `offset`. Se o servidor disser o total (`bytes */TOTAL`), ele
                // tem de ser o mesmo já conhecido; a conferência final compara com `offset`.
                if let Some(total) = response
                    .headers
                    .get("content-range")
                    .and_then(parse_unsatisfied_range_total)
                {
                    let identity_416 = RemoteIdentity::from_headers(&response.headers);
                    let changed = st.server_total.is_some_and(|known| known != total)
                        || st
                            .known_identity
                            .as_ref()
                            .is_some_and(|known| !known.is_compatible_with(&identity_416));
                    if changed {
                        if st.resuming {
                            tracing::warn!(
                                artifact_id = %artifact.id,
                                "Recurso remoto mudou desde a tentativa anterior; recomeçando do byte 0"
                            );
                            st.restart(staged_path)?;
                            continue 'chunks;
                        }
                        return Err(remote_changed_error(
                            offset,
                            &format!("total {total} difere do conhecido {:?}", st.server_total),
                        ));
                    }
                    st.server_total = Some(total);
                }
                break;
            }
            check_rate_limit(self.rate_limit_code, &response)?;
            if !response.is_success() {
                return Err(DownloadError::Core(SavorError::network(
                    "HTTP_DOWNLOAD_FAILED",
                    format!(
                        "Status HTTP de erro {} no chunk bytes={offset}-{end} ao baixar de {} ({detail})",
                        response.status_code,
                        savor_domain::observability::sanitize_url_for_tracing(
                            artifact.media_url.as_str()
                        )
                    ),
                )));
            }
            // Depois do primeiro chunk, o servidor tem de responder 206: um 200 aqui traria o
            // arquivo desde o byte 0 e seria gravado no meio do arquivo.
            if offset > 0 && response.status_code != 206 {
                if st.resuming {
                    tracing::warn!(
                        artifact_id = %artifact.id,
                        status = response.status_code,
                        "Servidor ignorou o Range da retomada; recomeçando do byte 0"
                    );
                    st.restart(staged_path)?;
                    continue 'chunks;
                }
                return Err(DownloadError::Core(SavorError::network(
                    "INVALID_CONTENT_RANGE",
                    format!(
                        "O servidor respondeu {} em vez de 206 ao chunk bytes={offset}-{end}",
                        response.status_code
                    ),
                )));
            }

            let response_identity = RemoteIdentity::from_headers(&response.headers);
            let mut changed = st
                .known_identity
                .as_ref()
                .is_some_and(|known| !known.is_compatible_with(&response_identity));
            let mut response_total = response_identity.content_length;
            if response.status_code == 206 {
                let Some((start, _range_end, total)) = response
                    .headers
                    .get("content-range")
                    .and_then(parse_content_range)
                else {
                    return Err(DownloadError::Core(SavorError::network(
                        "INVALID_CONTENT_RANGE",
                        format!(
                            "Resposta 206 sem Content-Range válido ao chunk bytes={offset}-{end}"
                        ),
                    )));
                };
                if start != offset {
                    return Err(DownloadError::Core(SavorError::network(
                        "INVALID_CONTENT_RANGE",
                        format!("Content-Range iniciou em {start}, mas era esperado {offset}"),
                    )));
                }
                if st.server_total.is_some_and(|known| known != total) {
                    changed = true;
                }
                response_total = Some(total);
            }
            if changed {
                if st.resuming {
                    tracing::warn!(
                        artifact_id = %artifact.id,
                        "Recurso remoto mudou desde a tentativa anterior; recomeçando do byte 0"
                    );
                    st.restart(staged_path)?;
                    continue 'chunks;
                }
                return Err(remote_changed_error(
                    offset,
                    &format!(
                        "total {:?} e identidade {:?} diferem dos conhecidos {:?}",
                        response_total, response_identity, st.known_identity
                    ),
                ));
            }
            // Em 200 (1º pedido), o corpo é o arquivo inteiro e o total é o Content-Length.
            st.server_total = response_total;
            if st.known_identity.is_none() {
                let _ = staging.save_remote_identity(artifact.id, &response_identity);
                st.known_identity = Some(response_identity);
            }
            st.resuming = false;

            let mut chunk_bytes_read = 0u64;
            while let Some(chunk) = response.body.next().await {
                let chunk = match chunk {
                    Ok(chunk) => chunk,
                    Err(err)
                        if is_retryable_network_error(&err)
                            && body_failures < self.retry.policy.max_retries =>
                    {
                        // Queda no meio do chunk: o próximo pedido começa no byte `offset`, que
                        // já conta o que foi gravado deste chunk.
                        body_failures += 1;
                        let wait = self.retry.backoff(body_failures, seed);
                        tracing::warn!(
                            attempt = body_failures,
                            offset = st.offset,
                            wait_ms = wait.as_millis(),
                            "Queda de rede no meio do chunk; retomando do byte onde parou"
                        );
                        self.retry.sleeper.sleep(wait).await;
                        continue 'chunks;
                    }
                    Err(err) => return Err(DownloadError::Core(err)),
                };
                for piece in chunk.chunks(ctx.buffer_size_bytes.unwrap_or(64 * 1024).max(1)) {
                    if ctx.pause_token.as_ref().is_some_and(|t| t.is_paused()) {
                        let _ = st.file.flush();
                        return Err(DownloadError::Paused(format!(
                            "Download do job {job_id} pausado cooperativamente no byte {}",
                            st.offset
                        )));
                    }
                    if let Some(token) = ctx.cancellation_token.as_ref() {
                        if token.is_cancelled() {
                            let _ = st.file.flush();
                            if token.cancel_mode() == Some(CancelMode::Forced) {
                                let _ = std::fs::remove_file(staged_path);
                            }
                            return Err(DownloadError::Cancelled(format!(
                                "Download do job {} cancelado ({:?}) no byte {}",
                                job_id,
                                token.cancel_mode().unwrap_or(CancelMode::Graceful),
                                st.offset
                            )));
                        }
                    }

                    st.file.write_all(piece).map_err(|err| {
                        DownloadError::Core(SavorError::storage(
                            "FILE_WRITE_FAILED",
                            format!("Falha de E/S ao gravar chunk no staging: {err}"),
                        ))
                    })?;
                    st.hasher.update(piece);
                    st.offset += piece.len() as u64;
                    chunk_bytes_read += piece.len() as u64;

                    if let Some(ref callback) = self.progress_callback {
                        let snapshot = ProgressSnapshot {
                            job_id,
                            bytes_downloaded: st.offset,
                            total_bytes: st.server_total.or(artifact.expected_size_bytes),
                            speed_bps: None,
                            eta_seconds: None,
                            fragment_index: None,
                            total_fragments: None,
                            attempt: 1,
                        };
                        if throttler.process(&snapshot, SystemTime::now()) {
                            callback(&snapshot);
                        }
                    }
                }
            }

            body_failures = 0;
            if response.status_code == 200 || chunk_bytes_read == 0 {
                break;
            }
        }

        let offset = st.offset;
        if st.server_total.is_some_and(|expected| expected != offset) {
            return Err(DownloadError::Core(SavorError::network(
                "TRUNCATED_BODY",
                format!(
                    "Tamanho baixado ({offset} bytes) difere do informado pelo servidor ({:?} bytes)",
                    st.server_total
                ),
            )));
        }

        st.file.flush().map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "FILE_FLUSH_FAILED",
                format!("Falha ao descarregar buffer de arquivo no staging: {err}"),
            ))
        })?;

        let elapsed = start_time.elapsed();
        let checksum = st.hasher.finalize().to_hex().to_string();
        Ok(TransferReport::new(artifact.id, offset, elapsed)
            .with_checksum(checksum)
            .with_remote_identity(st.known_identity.unwrap_or_default()))
    }

    /// Executa uma requisição HEAD para descobrir a identidade remota (tamanho, ETag, Last-Modified, Accept-Ranges).
    pub async fn probe_identity(
        &self,
        url: &str,
        user_agent: Option<&str>,
    ) -> Result<RemoteIdentity, DownloadError> {
        let mut request = HttpRequest::head(url);
        if let Some(ua) = user_agent {
            request = request.with_header("User-Agent", ua);
        }

        let retried = send_with_retry(self.client.as_ref(), request, &self.retry, seed_from(url))
            .await
            .map_err(|err| {
                DownloadError::Network(format!(
                    "Erro de rede ao sondar identidade com HEAD na URL {url}: {err}"
                ))
            })?;

        if !retried.response.is_success() && retried.response.status_code != 304 {
            return Err(DownloadError::Core(SavorError::network(
                "HEAD_PROBE_FAILED",
                format!(
                    "Status HTTP de erro {} ao realizar HEAD na URL {} ({})",
                    retried.response.status_code,
                    url,
                    retried.failure_detail(self.retry.max_retry_after)
                ),
            )));
        }
        let response = retried.response;

        Ok(RemoteIdentity::from_headers(&response.headers))
    }
}

#[async_trait]
impl Downloader for HttpDownloader {
    fn supports(&self, protocol: Protocol) -> bool {
        match protocol {
            Protocol::Direct => true,
            Protocol::Custom(ref s) => {
                s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https")
            }
            _ => false,
        }
    }

    async fn transfer(
        &self,
        ctx: TransferContext<'_>,
        artifact: PlannedArtifact,
    ) -> Result<TransferReport, DownloadError> {
        // Queda de rede no meio do corpo (ou corpo mais curto que o anunciado) vira nova tentativa,
        // que encontra o arquivo parcial no staging e pede só o resto com `Range`. Se o servidor
        // não aceitar `Range`, a tentativa recomeça do byte 0, como já fazia.
        let seed = seed_from(artifact.media_url.as_str());
        let mut body_failures = 0u32;
        loop {
            match self.transfer_attempt(&ctx, &artifact).await {
                Ok(report) => return Ok(report),
                Err(AttemptError::Final(err)) => return Err(err),
                Err(AttemptError::Resumable(err)) => {
                    if body_failures >= self.retry.policy.max_retries {
                        return Err(match err {
                            DownloadError::Core(mut core) => {
                                core.user_message = format!(
                                    "{} (desistiu depois de {} tentativas)",
                                    core.user_message,
                                    body_failures + 1
                                );
                                DownloadError::Core(core)
                            }
                            other => other,
                        });
                    }
                    body_failures += 1;
                    let wait = self.retry.backoff(body_failures, seed);
                    tracing::warn!(
                        attempt = body_failures,
                        wait_ms = wait.as_millis(),
                        error = %err,
                        "Download direto interrompido no meio; retomando do byte onde parou"
                    );
                    self.retry.sleeper.sleep(wait).await;
                }
            }
        }
    }
}

impl HttpDownloader {
    /// Uma tentativa do download direto (com retomada do staging, se houver).
    async fn transfer_attempt(
        &self,
        ctx: &TransferContext<'_>,
        artifact: &PlannedArtifact,
    ) -> Result<TransferReport, AttemptError> {
        let ctx = ctx.clone();
        let artifact = artifact.clone();
        if !self.supports(artifact.format.protocol.clone()) {
            return Err(AttemptError::Final(DownloadError::Core(
                SavorError::unsupported(
                    "UNSUPPORTED_PROTOCOL",
                    format!(
                        "Protocolo {:?} não é suportado pelo HttpDownloader",
                        artifact.format.protocol
                    ),
                ),
            )));
        }

        let start_time = Instant::now();
        let job_id = JobId::from_uuid(*artifact.plan_id.as_uuid());
        let staging = ctx.staging_area(job_id);
        staging.create_dirs()?;

        let staged_path = staging.staged_artifact_path(artifact.id);

        // Identidade remota de referência para retomar o staging: a salva no staging (tentativa
        // mais recente) tem prioridade; a do contexto só vale quando o staging não tem nenhuma.
        let previous_identity =
            reference_identity(&staging, &artifact, ctx.previous_identity.as_ref());

        // Para URLs do googlevideo.com acima de 5 MiB, baixa em chunks Range (evita 403 e throttling).
        if should_prefer_chunked_range(artifact.media_url.as_str(), artifact.expected_size_bytes) {
            return Ok(self
                .transfer_chunked_range(
                    &ctx,
                    &artifact,
                    &staging,
                    &staged_path,
                    start_time,
                    previous_identity,
                )
                .await?);
        }

        // Arquivo parcial no staging só é retomado com identidade de referência: sem ela não há
        // como saber se os bytes são do mesmo recurso, então recomeça do byte 0.
        let mut existing_len = staged_len(&staged_path);
        if existing_len > 0 && previous_identity.is_none() {
            tracing::warn!(
                artifact_id = %artifact.id,
                existing_len,
                "Arquivo parcial no staging sem identidade remota salva; recomeçando do byte 0"
            );
            let _ = std::fs::remove_file(&staged_path);
            existing_len = 0;
        }

        // 1. Prepara a requisição HTTP GET (com Range se houver arquivo parcial)
        let build_request = |range_offset: u64| {
            let mut req = HttpRequest::get(artifact.media_url.as_str());
            req = crate::apply_format_headers(req, artifact.media_url.as_str(), &artifact.format);
            if let Some(ua) = ctx.user_agent {
                if !req.headers.contains_key("user-agent") {
                    req = req.with_header("User-Agent", ua);
                }
            }
            if range_offset > 0 {
                req = req.with_header("Range", format!("bytes={range_offset}-"));
            }
            req
        };

        let seed = seed_from(artifact.media_url.as_str());
        let mut current_offset = existing_len;
        let retried = send_stream_with_retry(
            self.client.as_ref(),
            build_request(current_offset),
            &self.retry,
            seed,
        )
        .await
        .map_err(|err| {
            DownloadError::Network(format!(
                "Erro de rede ao requisitar URL {}: {}",
                savor_domain::observability::sanitize_url_for_tracing(artifact.media_url.as_str()),
                savor_domain::redaction::redact_sensitive_info(&err.to_string())
            ))
        })?;
        let mut detail = retried.failure_detail(self.retry.max_retry_after);
        let mut response = retried.response;

        // Trata resposta 416 (Range Not Satisfiable). Se o servidor disser que o recurso tem
        // exatamente o tamanho do staging (`Content-Range: bytes */TOTAL`) e a identidade bater, o
        // download já estava completo. Senão, reseta o staging e tenta sem Range.
        if response.status_code == 416 && current_offset > 0 {
            let total_416 = response
                .headers
                .get("content-range")
                .and_then(parse_unsatisfied_range_total);
            let identity_416 = RemoteIdentity::from_headers(&response.headers);
            if total_416 == Some(current_offset)
                && previous_identity
                    .as_ref()
                    .is_some_and(|prev| identity_confirms(prev, &identity_416))
            {
                tracing::info!(
                    artifact_id = %artifact.id,
                    bytes = current_offset,
                    "Servidor respondeu 416 e o staging já tem o recurso inteiro; download completo"
                );
                let hasher = hash_staged_prefix(&staged_path, current_offset)?;
                let mut identity = previous_identity.clone().unwrap_or_default();
                identity.content_length = Some(current_offset);
                if let Some(ref callback) = self.progress_callback {
                    callback(&ProgressSnapshot {
                        job_id,
                        bytes_downloaded: current_offset,
                        total_bytes: Some(current_offset),
                        speed_bps: None,
                        eta_seconds: None,
                        fragment_index: None,
                        total_fragments: None,
                        attempt: 1,
                    });
                }
                return Ok(
                    TransferReport::new(artifact.id, current_offset, start_time.elapsed())
                        .with_checksum(hasher.finalize().to_hex().to_string())
                        .with_remote_identity(identity),
                );
            }
            current_offset = 0;
            let _ = std::fs::remove_file(&staged_path);
            let retried =
                send_stream_with_retry(self.client.as_ref(), build_request(0), &self.retry, seed)
                    .await
                    .map_err(|err| {
                        DownloadError::Network(format!(
                            "Erro de rede ao requisitar URL {} (recuperação 416): {}",
                            savor_domain::observability::sanitize_url_for_tracing(
                                artifact.media_url.as_str()
                            ),
                            savor_domain::redaction::redact_sensitive_info(&err.to_string())
                        ))
                    })?;
            detail = retried.failure_detail(self.retry.max_retry_after);
            response = retried.response;
        }

        // Trata resposta 403 sem Range: algumas CDNs (ex: googlevideo.com) exigem Range em chunks
        if response.status_code == 403 && current_offset == 0 {
            return Ok(self
                .transfer_chunked_range(&ctx, &artifact, &staging, &staged_path, start_time, None)
                .await?);
        }

        // Valida o status da resposta HTTP
        check_rate_limit(self.rate_limit_code, &response)?;
        if !response.is_success() {
            return Err(DownloadError::Core(SavorError::network(
                "HTTP_DOWNLOAD_FAILED",
                format!(
                    "Status HTTP de erro {} ao baixar de {} ({detail})",
                    response.status_code,
                    savor_domain::observability::sanitize_url_for_tracing(
                        artifact.media_url.as_str()
                    )
                ),
            ))
            .into());
        }

        // Extrai a identidade remota dos cabeçalhos da resposta
        let mut remote_identity = RemoteIdentity::from_headers(&response.headers);

        // Se houver staging prévio e a identidade remota tiver mudado, força restart do byte 0
        if current_offset > 0 {
            if let Some(ref prev) = previous_identity {
                if prev.has_identity()
                    && remote_identity.has_identity()
                    && !prev.is_compatible_with(&remote_identity)
                {
                    tracing::warn!(
                        artifact_id = %artifact.id,
                        prev_etag = ?prev.etag,
                        new_etag = ?remote_identity.etag,
                        prev_len = ?prev.content_length,
                        new_len = ?remote_identity.content_length,
                        "Identidade remota do recurso foi alterada. Resetando staging e reiniciando download do byte 0."
                    );

                    current_offset = 0;
                    let _ = std::fs::remove_file(&staged_path);
                    response = send_stream_with_retry(
                        self.client.as_ref(),
                        build_request(0),
                        &self.retry,
                        seed,
                    )
                    .await
                    .map(|retried| retried.response)
                    .map_err(|err| {
                            DownloadError::Network(format!(
                                "Erro de rede ao requisitar URL {} (recuperação por mudança de identidade): {}",
                                savor_domain::observability::sanitize_url_for_tracing(
                                    artifact.media_url.as_str()
                                ),
                                savor_domain::redaction::redact_sensitive_info(&err.to_string())
                            ))
                        })?;

                    check_rate_limit(self.rate_limit_code, &response)?;
                    if !response.is_success() {
                        return Err(AttemptError::Final(DownloadError::Core(
                            SavorError::network(
                                "HTTP_DOWNLOAD_FAILED",
                                format!(
                                    "Status HTTP de erro {} ao baixar de {}",
                                    response.status_code,
                                    savor_domain::observability::sanitize_url_for_tracing(
                                        artifact.media_url.as_str()
                                    )
                                ),
                            ),
                        )));
                    }

                    remote_identity = RemoteIdentity::from_headers(&response.headers);
                }
            }
        }

        // Persiste a identidade remota atualizada na staging area
        let _ = staging.save_remote_identity(artifact.id, &remote_identity);

        let is_partial = response.status_code == 206;
        if let Some(content_type) = response.headers.get("content-type") {
            let mime = content_type
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if matches!(
                mime.as_str(),
                "text/html"
                    | "application/json"
                    | "application/xml"
                    | "text/xml"
                    | "application/vnd.apple.mpegurl"
                    | "application/x-mpegurl"
                    | "application/dash+xml"
            ) {
                return Err(AttemptError::Final(DownloadError::Core(
                    SavorError::unsupported(
                        "NOT_DIRECT_MEDIA",
                        "URL returned a page or manifest instead of direct media",
                    ),
                )));
            }
        }
        if is_partial {
            let range = response
                .headers
                .get("content-range")
                .and_then(|value| value.strip_prefix("bytes "))
                .and_then(|value| value.split_once('/'))
                .and_then(|(range, total)| {
                    let (start, end) = range.split_once('-')?;
                    Some((
                        start.parse::<u64>().ok()?,
                        end.parse::<u64>().ok()?,
                        total.parse::<u64>().ok()?,
                    ))
                });
            if !matches!(range, Some((start, end, total)) if start == current_offset && end >= start && end.checked_add(1) == Some(total))
            {
                return Err(AttemptError::Final(DownloadError::Core(
                    SavorError::network(
                        "INVALID_CONTENT_RANGE",
                        "Partial response does not cover the requested remainder",
                    ),
                )));
            }
        }
        if !is_partial {
            current_offset = 0;
        }

        // Abre o arquivo de staging (append se 206 + offset > 0, senão create/overwrite)
        let (mut file, initial_bytes_downloaded) = if is_partial && current_offset > 0 {
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&staged_path)
                .map_err(|err| {
                    DownloadError::Core(SavorError::storage(
                        "STAGING_FILE_OPEN_FAILED",
                        format!(
                            "Falha ao abrir arquivo de staging em append '{}': {}",
                            staged_path.display(),
                            err
                        ),
                    ))
                })?;
            (file, current_offset)
        } else {
            let file = File::create(&staged_path).map_err(|err| {
                DownloadError::Core(SavorError::storage(
                    "STAGING_FILE_CREATE_FAILED",
                    format!(
                        "Falha ao criar arquivo de staging '{}': {}",
                        staged_path.display(),
                        err
                    ),
                ))
            })?;
            (file, 0u64)
        };

        // Tamanho de integridade: só o que o servidor informou (Content-Length ou o total do
        // Content-Range). O tamanho do plano (`expected_size_bytes`) é só estimativa para o
        // progresso; sem tamanho do servidor, o corpo que termina normalmente está completo.
        let server_total = remote_identity.content_length;
        let progress_total = server_total.or(artifact.expected_size_bytes);

        // Escreve o conteúdo recebido em chunks, notificando o progresso
        let mut bytes_downloaded = initial_bytes_downloaded;
        let mut throttler = ProgressThrottler::new(self.throttle_config.clone());

        let mut hasher = blake3::Hasher::new();
        if current_offset > 0 {
            let mut f = File::open(&staged_path).map_err(|err| {
                DownloadError::Core(SavorError::storage(
                    "STAGING_FILE_OPEN_FAILED",
                    format!("Falha ao reabrir staging para hash BLAKE3: {err}"),
                ))
            })?;
            let mut handle = std::io::Read::take(&mut f, current_offset);
            std::io::copy(&mut handle, &mut hasher).map_err(|err| {
                DownloadError::Core(SavorError::storage(
                    "STAGING_FILE_READ_FAILED",
                    format!("Falha ao ler staging para retomar hash BLAKE3: {err}"),
                ))
            })?;
        }

        while let Some(chunk) = response.body.next().await {
            let chunk = match chunk {
                Ok(chunk) => chunk,
                Err(err) if is_resumable_body_error(&err) => {
                    let _ = file.flush();
                    return Err(AttemptError::Resumable(DownloadError::Core(err)));
                }
                Err(err) => return Err(DownloadError::Core(err).into()),
            };
            for chunk in chunk.chunks(ctx.buffer_size_bytes.unwrap_or(64 * 1024).max(1)) {
                if ctx.pause_token.as_ref().is_some_and(|t| t.is_paused()) {
                    let _ = file.flush();
                    return Err(AttemptError::Final(DownloadError::Paused(format!(
                        "Download do job {job_id} pausado cooperativamente no byte {bytes_downloaded}"
                    ))));
                }

                if let Some(token) = ctx.cancellation_token.as_ref() {
                    if token.is_cancelled() {
                        let _ = file.flush();
                        if token.cancel_mode() == Some(CancelMode::Forced) {
                            let _ = std::fs::remove_file(&staged_path);
                        }
                        return Err(AttemptError::Final(DownloadError::Cancelled(format!(
                            "Download do job {} cancelado ({:?}) no byte {}",
                            job_id,
                            token.cancel_mode().unwrap_or(CancelMode::Graceful),
                            bytes_downloaded
                        ))));
                    }
                }

                file.write_all(chunk).map_err(|err| {
                    DownloadError::Core(SavorError::storage(
                        "FILE_WRITE_FAILED",
                        format!("Falha de E/S ao gravar chunk no staging: {err}"),
                    ))
                })?;
                hasher.update(chunk);

                bytes_downloaded += chunk.len() as u64;

                if let Some(ref callback) = self.progress_callback {
                    let snapshot = ProgressSnapshot {
                        job_id,
                        bytes_downloaded,
                        total_bytes: progress_total,
                        speed_bps: None,
                        eta_seconds: None,
                        fragment_index: None,
                        total_fragments: None,
                        attempt: 1,
                    };
                    if throttler.process(&snapshot, SystemTime::now()) {
                        callback(&snapshot);
                    }
                }
            }
        }

        if server_total.is_some_and(|expected| expected > bytes_downloaded) {
            // Corpo mais curto que o anunciado: leitura incompleta, a próxima tentativa retoma.
            let _ = file.flush();
            return Err(AttemptError::Resumable(DownloadError::Core(
                SavorError::network(
                    "TRUNCATED_BODY",
                    "Downloaded length differs from the expected length",
                ),
            )));
        }
        if server_total.is_some_and(|expected| expected != bytes_downloaded) {
            return Err(DownloadError::Core(SavorError::network(
                "TRUNCATED_BODY",
                "Downloaded length differs from the expected length",
            ))
            .into());
        }

        file.flush().map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "FILE_FLUSH_FAILED",
                format!("Falha ao descarregar buffer de arquivo no staging: {err}"),
            ))
        })?;

        // Emite o instantâneo final se callback configurado
        if let Some(ref callback) = self.progress_callback {
            let final_snapshot = ProgressSnapshot {
                job_id,
                bytes_downloaded,
                total_bytes: server_total.or(Some(bytes_downloaded)),
                speed_bps: None,
                eta_seconds: None,
                fragment_index: None,
                total_fragments: None,
                attempt: 1,
            };
            if throttler.process(&final_snapshot, SystemTime::now()) {
                callback(&final_snapshot);
            }
        }

        let elapsed = start_time.elapsed();
        let checksum = hasher.finalize().to_hex().to_string();

        Ok(TransferReport::new(artifact.id, bytes_downloaded, elapsed)
            .with_checksum(checksum)
            .with_remote_identity(remote_identity))
    }
}
