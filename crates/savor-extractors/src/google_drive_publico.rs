#![deny(unsafe_code)]

//! Extrator de links públicos de arquivo do Google Drive (`google_drive_publico`).
//!
//! **Sem API, sem chave, sem conta.** O yt-dlp 2026.11.23 (`yt_dlp/extractor/googledrive.py`)
//! chama uma API do Google (`content-workspacevideo-pa.googleapis.com`) com uma chave fixa do app
//! web para listar as versões convertidas do vídeo, e pega o arquivo original ("source") em
//! `drive.usercontent.google.com/download`, passando pelo formulário da página de aviso de vírus
//! quando o arquivo é grande. O Savor entrega só o arquivo ORIGINAL, byte a byte, e por isso não
//! precisa da API nem da chave: lê só páginas públicas, com `User-Agent: Savor/1.0`.
//!
//! Medido em 02/12/2026 (a partir do Brasil, sem cookie):
//!
//! - **Página do arquivo** (`drive.google.com/file/d/<id>/view`): HTTP 200 com `og:title` (nome)
//!   e um objeto `itemJson: [...]` (JSON) com nome (posição 1), tipo MIME (11), link de download
//!   (18, `https://drive.usercontent.google.com/uc?id=<id>&export=download`) e tamanho
//!   (25 → `[null,null,"<bytes>"]`). `open?id=` responde 307 para `/file/d/<id>/view`.
//! - **Download** (o link da página): 303 para `drive.usercontent.google.com/download?id=<id>&
//!   export=download`, que entrega o arquivo original (`Content-Disposition: attachment`, aceita
//!   `Range`). O extrator confere com UM pedido `Range: bytes=0-0` (1 byte) e lê o tamanho.
//! - **Arquivo grande** (ex.: 177 MB): em vez do arquivo vem a página "Google Drive - Virus scan
//!   warning" (HTTP 200, HTML) com o formulário `download-form` (GET para
//!   `https://drive.usercontent.google.com/download`, campos `id`, `export`, `confirm`, `uuid`). O
//!   Savor monta o endereço SÓ com o que o formulário traz e confere de novo com 1 byte (no máximo
//!   2 pedidos ao download). Medido: o endereço confirmado serve de novo, minutos depois.
//! - **Erros:** arquivo apagado ou que nunca existiu → página HTTP 404 (o Google não diz qual dos
//!   dois) → não encontrado, código 6. Arquivo privado/sem permissão → página HTTP 401 ("Você
//!   precisa fazer login") e, no download, 302 para `accounts.google.com/ServiceLogin` → código 4,
//!   sem contornar. Cota de download excedida ("too many users have viewed or downloaded") vem como
//!   página `uc-error` no download → `GOOGLE_DRIVE_QUOTA_EXCEEDED`, código 6, sem nova tentativa
//!   (texto da página documentado pelo yt-dlp; não havia arquivo com cota excedida para medir).
//!   Desafio anti-robô do Google (`www.google.com/sorry/`) → código 6, o Savor não resolve.
//!
//! Recusados com código 2 ("ainda não suportado"), sem acessar a rede: pasta
//! (`/drive/folders/...`), Google Docs/Planilhas/Apresentações/Formulários/Desenhos
//! (`docs.google.com/document|spreadsheets|presentation|forms|drawings/...`). Depois de abrir a
//! página: arquivo nativo do Google (`application/vnd.google-apps.*`) e arquivo que não é vídeo,
//! áudio nem imagem (ex.: PDF, CSV).
//!
//! **Cookies:** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido da página em
//! `drive.google.com`; nunca no download (`drive.usercontent.google.com`), nunca em
//! `MediaFormat.http_headers`. Medido: com cookies de sessão inventados a página de um arquivo
//! público volta igual. Se o Google recusar (HTTP 401/403 ou ida para `accounts.google.com`): UMA
//! nova tentativa SEM cookies; se abrir, o recurso sai com o aviso `cookies_expired_warning`; se
//! não, `AuthenticationRequired` (código 4). Arquivo que só abre com login não é baixado: o
//! download não leva cookie.
//!
//! O Google Drive entrega o arquivo do dono sem DRM. Formato que só existe com DRM (`.m4p` do
//! iTunes, `.aa`/`.aax` do Audible) → `DrmProtected` (código 5), sem contorno.

use async_trait::async_trait;
use serde_json::Value;

use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::observability::sanitize_url_for_tracing;
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::ByteCount;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};

use crate::facebook::decode_html_entities;

/// Hosts do Google Drive aceitos como endereço de arquivo.
const SUPPORTED_HOSTS: [&str; 3] = [
    "drive.google.com",
    "docs.google.com",
    "drive.usercontent.google.com",
];
const SITE_HOST: &str = "drive.google.com";
/// Servidor de arquivos: é o único host aceito para o download.
const CONTENT_HOST: &str = "drive.usercontent.google.com";
const LOGIN_HOST: &str = "accounts.google.com";

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
const MAX_NAME_CHARS: usize = 255;
/// Maior página HTML que o extrator lê na conferência do download (a de aviso tem ~2,5 KB).
const MAX_WARNING_PAGE_BYTES: usize = 256 * 1024;

/// Posições medidas em `itemJson` (02/12/2026).
const ITEM_NAME: usize = 1;
const ITEM_MIME: usize = 11;
const ITEM_DOWNLOAD: usize = 18;
const ITEM_SIZE: usize = 25;

const VIDEO_EXTENSIONS: [&str; 17] = [
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "3gp", "3g2", "mts", "m2ts", "ts",
    "mpg", "mpeg", "ogv", "vob",
];
const AUDIO_EXTENSIONS: [&str; 13] = [
    "mp3", "m4a", "aac", "wav", "flac", "ogg", "oga", "opus", "wma", "aiff", "aif", "amr", "mka",
];
const IMAGE_EXTENSIONS: [&str; 13] = [
    "jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "bmp", "tif", "tiff", "avif", "jfif",
    "svg",
];
/// Formatos que só existem com DRM: iTunes protegido e audiolivros do Audible.
const DRM_ONLY_EXTENSIONS: [&str; 3] = ["m4p", "aa", "aax"];
/// Rotas de `docs.google.com` que são documentos nativos do Google.
const GOOGLE_EDITORS: [&str; 5] = [
    "document",
    "spreadsheets",
    "presentation",
    "forms",
    "drawings",
];

/// Chave em `extra_metadata`: os cookies do Google foram recusados e o arquivo abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do Google foram recusados (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "o Google recusou os cookies (sessão vencida ou inválida) e o arquivo não abre sem login; exporte de novo o cookies.txt de uma conta com acesso";

/// Um arquivo do Google Drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveFile {
    /// Id do arquivo.
    pub id: String,
    /// `resourcekey` (arquivos antigos compartilhados por link podem exigir).
    pub resource_key: Option<String>,
}

impl DriveFile {
    /// Página pública do arquivo.
    pub fn page_url(&self) -> String {
        match &self.resource_key {
            Some(key) => format!(
                "https://{SITE_HOST}/file/d/{}/view?resourcekey={key}",
                self.id
            ),
            None => format!("https://{SITE_HOST}/file/d/{}/view", self.id),
        }
    }
}

/// Rotas do Google Drive reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoogleDriveUrlType {
    /// Arquivo (`/file/d/<id>`, `open?id=`, `uc?id=`, `download?id=`).
    File(DriveFile),
    /// Pasta (`/drive/folders/<id>`) — recusada por enquanto.
    Folder,
    /// Documento nativo (Docs, Planilhas, Apresentações...) — recusado.
    GoogleDocument,
}

/// O que a página do arquivo disse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrivePage {
    /// Id do arquivo.
    pub id: String,
    /// Nome do arquivo.
    pub name: String,
    /// Tipo MIME declarado pela página.
    pub mime: Option<String>,
    /// Link de download que a página traz.
    pub download_url: String,
    /// Tamanho declarado pela página.
    pub size: Option<u64>,
}

/// O que a conferência do download disse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadProbe {
    /// O servidor de arquivos entregou o arquivo.
    File {
        /// Tamanho (do `Content-Range`).
        size: Option<u64>,
    },
    /// Veio a página de aviso de vírus; o formulário leva a este endereço.
    Confirm(String),
}

/// Extrator de links públicos de arquivo do Google Drive.
#[derive(Debug, Clone)]
pub struct GoogleDrivePublicoExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for GoogleDrivePublicoExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl GoogleDrivePublicoExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("google_drive_publico")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor = ExtractorDescriptor::new(
            extractor_id,
            "Google-Drive-publico Extractor",
            "1.0.0",
            supported_hosts,
        );
        Ok(Self { descriptor })
    }

    /// Cria o extrator (descritor vazio se algo der errado, sem pânico).
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Google-Drive-publico Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Diz se o host é do Google Drive.
    pub fn is_supported_host(host: &str) -> bool {
        SUPPORTED_HOSTS.contains(&host.to_ascii_lowercase().as_str())
    }

    /// Classifica uma URL do Google Drive. Não acessa a rede.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<GoogleDriveUrlType> {
        let parsed = url.as_url();
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        let host = parsed.host_str()?.to_ascii_lowercase();
        if !Self::is_supported_host(&host) {
            return None;
        }
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        let query = |key: &str| {
            parsed
                .query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        let resource_key = query("resourcekey").filter(|k| is_resource_key(k));
        let file = |id: &str| {
            is_file_id(id).then(|| {
                GoogleDriveUrlType::File(DriveFile {
                    id: id.to_string(),
                    resource_key: resource_key.clone(),
                })
            })
        };
        // `/u/<n>/...` é a mesma rota para quem tem várias contas.
        let segments: Vec<&str> = match segments.as_slice() {
            ["u", n, rest @ ..] if n.chars().all(|c| c.is_ascii_digit()) => rest.to_vec(),
            _ => segments,
        };
        if host == "docs.google.com" {
            if let Some(first) = segments.first() {
                if GOOGLE_EDITORS.contains(first) {
                    return Some(GoogleDriveUrlType::GoogleDocument);
                }
            }
        }
        match segments.as_slice() {
            ["file", "d", id, ..] => file(id),
            ["open"] | ["uc"] | ["download"] => file(&query("id")?),
            ["drive", rest @ ..] => {
                let rest: Vec<&str> = match rest {
                    ["u", n, tail @ ..] if n.chars().all(|c| c.is_ascii_digit()) => tail.to_vec(),
                    _ => rest.to_vec(),
                };
                match rest.as_slice() {
                    ["folders", ..] => Some(GoogleDriveUrlType::Folder),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Lê a página de um arquivo (já baixada). Não acessa a rede.
    pub fn parse_file_page(
        &self,
        html: &str,
        expected_id: &str,
    ) -> Result<DrivePage, ExtractError> {
        let item = item_json(html).ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "A página do Google Drive não trouxe os dados do arquivo (o site pode ter mudado)"
                    .to_string(),
            )
        })?;
        let text = |i: usize| item.get(i).and_then(Value::as_str).map(str::trim);
        let name = text(ITEM_NAME)
            .map(clean_text)
            .filter(|n| !n.is_empty())
            .ok_or_else(|| {
                ExtractError::ExtractionFailed(
                    "A página do Google Drive não trouxe o nome do arquivo".to_string(),
                )
            })?;
        let mime = text(ITEM_MIME)
            .filter(|m| is_mime(m))
            .map(str::to_ascii_lowercase);
        let download_url = text(ITEM_DOWNLOAD)
            .and_then(|u| validated_download_url(u, expected_id))
            .or_else(|| {
                // Se a posição mudar, aceita qualquer link de download do mesmo arquivo.
                item.iter()
                    .filter_map(Value::as_str)
                    .find_map(|u| validated_download_url(u, expected_id))
            })
            .ok_or_else(|| {
                ExtractError::ExtractionFailed(
                    "A página do Google Drive não trouxe o link de download do arquivo (o dono pode ter bloqueado o download)"
                        .to_string(),
                )
            })?;
        let size = item
            .get(ITEM_SIZE)
            .and_then(Value::as_array)
            .and_then(|a| a.get(2))
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<u64>().ok());
        Ok(DrivePage {
            id: expected_id.to_string(),
            name,
            mime,
            download_url,
            size,
        })
    }

    /// Monta o recurso. `download_url` é o endereço conferido; `size`, o tamanho medido.
    /// Não acessa a rede.
    pub fn build_resource(
        &self,
        page: &DrivePage,
        download_url: &str,
        size: Option<u64>,
    ) -> Result<ResolvedResource, ExtractError> {
        let (kind, ext) = media_kind_of(&page.name, page.mime.as_deref())?;
        let download = MediaUrl::parse(download_url).map_err(|e| {
            ExtractError::ExtractionFailed(format!("URL do Google Drive inválida: {e}"))
        })?;
        let canonical_url =
            CanonicalUrl::parse(&format!("https://{SITE_HOST}/file/d/{}/view", page.id)).map_err(
                |e| ExtractError::ExtractionFailed(format!("URL do Google Drive inválida: {e}")),
            )?;
        let size = size.or(page.size);

        let mut format = MediaFormat::new("original", &ext, kind.clone(), Protocol::Direct);
        format.url = Some(download);
        format.byte_count = size.map(ByteCount::from_bytes);
        format.quality_label = Some("original".to_string());
        format.quality_score = 100;

        let platform_id = PlatformId::parse("google_drive_publico")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(&page.id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical_url)
            .kind(kind)
            .title(title_from_name(&page.name))
            .extra_metadata(serde_json::json!({
                "google_drive_id": page.id,
                "file_name": page.name,
                "mime_type": page.mime,
                "byte_count": size,
            }))
            .add_format(format)
            .build()
    }

    /// Um pedido à página do arquivo, com ou sem cookie.
    async fn fetch_page_once(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
        cookie: Option<&str>,
    ) -> Result<(String, String), PageFetchError> {
        let mut request = ExtractorHttpRequest::get(url)
            .with_header("user-agent", ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT))
            .with_header("accept", HTML_ACCEPT);
        if let Some(c) = cookie {
            request = request.with_header("cookie", c);
        }
        if let Some(timeout) = ctx.timeout {
            request = request.with_timeout(timeout);
        }
        let response = ctx.http.get(request).await.map_err(PageFetchError::Other)?;
        if is_antibot_url(&response.final_url) {
            return Err(PageFetchError::Other(antibot_error()));
        }
        if host_of(&response.final_url).as_deref() == Some(LOGIN_HOST) {
            return Err(PageFetchError::Refused);
        }
        match response.status_code {
            200..=299 => Ok((
                String::from_utf8_lossy(&response.body).into_owned(),
                response.final_url,
            )),
            401 | 403 => Err(PageFetchError::Refused),
            404 | 410 => Err(PageFetchError::Other(not_found_error())),
            429 => Err(PageFetchError::Other(rate_limit_error(
                response.header("retry-after"),
            ))),
            500..=599 => Err(PageFetchError::Other(server_error(response.status_code))),
            other => Err(PageFetchError::Other(ExtractError::ExtractionFailed(
                format!("O Google Drive respondeu HTTP {other} ao abrir o arquivo"),
            ))),
        }
    }

    /// Baixa a página do arquivo com os cookies do arquivo Netscape (se houver). Recusa com
    /// cookies → UMA nova tentativa sem cookies. No máximo 2 pedidos, sem laço.
    async fn fetch_page(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
        rejected: &mut bool,
    ) -> Result<(String, String), ExtractError> {
        let cookie = ctx
            .cookies
            .cookie_header_for_url(url)
            .filter(|c| !c.trim().is_empty());
        match self.fetch_page_once(ctx, url, cookie.as_deref()).await {
            Ok(page) => Ok(page),
            Err(PageFetchError::Other(err)) => Err(err),
            Err(PageFetchError::Refused) if cookie.is_none() => Err(login_required_error()),
            Err(PageFetchError::Refused) => {
                *rejected = true;
                match self.fetch_page_once(ctx, url, None).await {
                    Ok(page) => Ok(page),
                    Err(PageFetchError::Refused) => Err(cookies_rejected_error()),
                    Err(PageFetchError::Other(err)) => Err(err),
                }
            }
        }
    }

    /// Confere o download com UM pedido de 1 byte, SEM cookies.
    async fn probe_download(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
    ) -> Result<DownloadProbe, ExtractError> {
        let mut request = ExtractorHttpRequest::get(url)
            .with_header("user-agent", ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT))
            .with_header("accept", "*/*")
            .with_header("range", "bytes=0-0");
        if let Some(timeout) = ctx.timeout {
            request = request.with_timeout(timeout);
        }
        let response = ctx.http.get(request).await?;
        let body = response
            .body
            .get(..response.body.len().min(MAX_WARNING_PAGE_BYTES))
            .unwrap_or_default();
        Self::read_probe(
            response.status_code,
            &response.final_url,
            response.header("content-type"),
            response.header("content-range"),
            response.header("content-length"),
            response.header("retry-after"),
            &String::from_utf8_lossy(body),
        )
    }

    /// Lê a resposta da conferência do download. Não acessa a rede.
    pub fn read_probe(
        status: u16,
        final_url: &str,
        content_type: Option<&str>,
        content_range: Option<&str>,
        content_length: Option<&str>,
        retry_after: Option<&str>,
        body: &str,
    ) -> Result<DownloadProbe, ExtractError> {
        if is_antibot_url(final_url) {
            return Err(antibot_error());
        }
        if host_of(final_url).as_deref() == Some(LOGIN_HOST) {
            return Err(download_login_error());
        }
        let is_html = content_type
            .is_some_and(|t| t.trim().to_ascii_lowercase().starts_with("text/html"))
            || body.trim_start().starts_with("<!DOCTYPE html")
            || body.trim_start().starts_with("<html");
        if is_html {
            if let Some(err) = uc_error(body) {
                return Err(err);
            }
        }
        match status {
            200 | 206 if is_content_server(final_url) && !is_html => Ok(DownloadProbe::File {
                size: content_range
                    .and_then(total_from_content_range)
                    .or_else(|| {
                        if status == 200 {
                            content_length.and_then(|l| l.trim().parse::<u64>().ok())
                        } else {
                            None
                        }
                    }),
            }),
            200..=299 => match confirm_url(body) {
                Some(url) => Ok(DownloadProbe::Confirm(url)),
                None => Err(ExtractError::ExtractionFailed(
                    "O Google Drive abriu o arquivo, mas não entregou o download (o site pode ter mudado)"
                        .to_string(),
                )),
            },
            401 | 403 => Err(download_login_error()),
            404 | 410 => Err(not_found_error()),
            429 => Err(rate_limit_error(retry_after)),
            500..=599 => Err(server_error(status)),
            other => Err(ExtractError::ExtractionFailed(format!(
                "O Google Drive respondeu HTTP {other} ao conferir o download"
            ))),
        }
    }
}

enum PageFetchError {
    /// O Google recusou (HTTP 401/403 ou ida para `accounts.google.com`).
    Refused,
    /// Qualquer outro erro, que encerra sem nova tentativa.
    Other(ExtractError),
}

#[async_trait]
impl Extractor for GoogleDrivePublicoExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let Some(host) = url.as_url().host_str() else {
            return MatchScore::None;
        };
        if !Self::is_supported_host(host) {
            return MatchScore::None;
        }
        match Self::parse_url_type(url) {
            Some(GoogleDriveUrlType::File(_)) => MatchScore::Exact(100),
            Some(_) => MatchScore::High(90),
            None => MatchScore::Low(20),
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let file = match Self::parse_url_type(&url) {
            Some(GoogleDriveUrlType::File(file)) => file,
            Some(GoogleDriveUrlType::Folder) => return Err(folder_error()),
            Some(GoogleDriveUrlType::GoogleDocument) => return Err(google_document_error()),
            None => {
                return Err(ExtractError::UnsupportedUrl(format!(
                    "URL do Google Drive ainda não suportada: {}",
                    sanitize_url_for_tracing(url.as_str())
                )))
            }
        };
        let mut rejected = false;
        let (html, final_url) = self
            .fetch_page(&ctx, &file.page_url(), &mut rejected)
            .await?;
        match CanonicalUrl::parse(&final_url)
            .ok()
            .and_then(|u| Self::parse_url_type(&u))
        {
            Some(GoogleDriveUrlType::Folder) => return Err(folder_error()),
            Some(GoogleDriveUrlType::GoogleDocument) => return Err(google_document_error()),
            _ => {}
        }
        let page = self.parse_file_page(&html, &file.id)?;
        // Tipo e DRM antes de conferir o download: arquivo recusado não gasta pedido.
        media_kind_of(&page.name, page.mime.as_deref())?;
        let (download_url, size) = match self.probe_download(&ctx, &page.download_url).await? {
            DownloadProbe::File { size } => (page.download_url.clone(), size),
            DownloadProbe::Confirm(confirmed) => {
                match self.probe_download(&ctx, &confirmed).await? {
                    DownloadProbe::File { size } => (confirmed, size),
                    DownloadProbe::Confirm(_) => {
                        return Err(ExtractError::ExtractionFailed(
                            "O Google Drive pediu a confirmação do download duas vezes; o Savor não insiste (o site pode ter mudado)"
                                .to_string(),
                        ))
                    }
                }
            }
        };
        let mut resource = self.build_resource(&page, &download_url, size)?;
        if rejected {
            mark_cookies_expired_warning(&mut resource);
        }
        Ok(resource)
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        // O formato já é o link estável do servidor de arquivos.
        Ok(RefreshedMedia::new(request.media_url))
    }
}

// ============================================================================
// Leitura
// ============================================================================

/// O array `itemJson: [...]` da página do arquivo (JSON válido, com `=` e `&`).
fn item_json(html: &str) -> Option<Vec<Value>> {
    let start = html.find("itemJson:")? + "itemJson:".len();
    let rest = html.get(start..)?.trim_start();
    let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
    match stream.next()?.ok()? {
        Value::Array(items) => Some(items),
        _ => None,
    }
}

/// Aceita só `https://drive.usercontent.google.com/{uc,download}?id=<o mesmo id>...`.
fn validated_download_url(raw: &str, expected_id: &str) -> Option<String> {
    let url = CanonicalUrl::parse(raw).ok()?;
    let parsed = url.as_url();
    let path_ok = matches!(parsed.path(), "/uc" | "/download");
    let id_ok = parsed
        .query_pairs()
        .any(|(k, v)| k == "id" && v == expected_id);
    (parsed.scheme() == "https"
        && parsed.host_str() == Some(CONTENT_HOST)
        && path_ok
        && id_ok
        && parsed.username().is_empty())
    .then(|| raw.to_string())
}

/// Endereço do formulário `download-form` da página de aviso de vírus, montado SÓ com o que o
/// formulário traz (ação GET em `drive.usercontent.google.com` + campos escondidos).
fn confirm_url(html: &str) -> Option<String> {
    let start = html.find("id=\"download-form\"")?;
    let form_open = html.get(..start)?.rfind("<form")?;
    let form = html.get(form_open..)?;
    let form = form.get(..form.find("</form>").unwrap_or(form.len()))?;
    let tag_end = form.find('>')?;
    let tag = form.get(..tag_end)?;
    let method = attr_value(tag, "method").unwrap_or_else(|| "get".to_string());
    if !method.eq_ignore_ascii_case("get") {
        return None;
    }
    let action = CanonicalUrl::parse(&decode_html_entities(&attr_value(tag, "action")?)).ok()?;
    let action = action.as_url();
    if action.scheme() != "https"
        || action.host_str() != Some(CONTENT_HOST)
        || !action.username().is_empty()
        || action.port().is_some()
        || action.path() != "/download"
    {
        return None;
    }
    let mut fields = Vec::new();
    let mut rest = form.get(tag_end..)?;
    while let Some(pos) = rest.find("<input") {
        let after = rest.get(pos + "<input".len()..)?;
        let end = after.find('>').unwrap_or(after.len());
        let input = after.get(..end)?;
        if attr_value(input, "type").is_some_and(|t| t.eq_ignore_ascii_case("hidden")) {
            if let (Some(name), Some(value)) =
                (attr_value(input, "name"), attr_value(input, "value"))
            {
                let (name, value) = (decode_html_entities(&name), decode_html_entities(&value));
                if name.len() <= 32 && value.len() <= 256 {
                    fields.push((name, value));
                }
            }
        }
        rest = after.get(end..)?;
    }
    if !fields.iter().any(|(k, _)| k == "id") || fields.len() > 16 {
        return None;
    }
    let query = fields
        .iter()
        .map(|(k, v)| format!("{}={}", form_encode(k), form_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    Some(format!("https://{CONTENT_HOST}/download?{query}"))
}

/// Codifica um campo de formulário para a URL (tudo que não é letra, dígito, `-`, `_`, `.` ou
/// `~` vira `%XX`).
fn form_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Página de erro do download (`uc-error-caption`/`uc-error-subcaption`).
fn uc_error(html: &str) -> Option<ExtractError> {
    // Só o elemento conta: a página de aviso de vírus cita `uc-error` no CSS.
    let parts = ["uc-error-subcaption", "uc-error-caption"]
        .iter()
        .filter_map(|class| element_text_by_class(html, class))
        .collect::<Vec<_>>();
    if parts.is_empty() {
        return None;
    }
    let text = parts.join(" ");
    let lower = text.to_lowercase();
    if lower.contains("too many users")
        || lower.contains("quota")
        || lower.contains("muitos usuários")
        || lower.contains("cota")
    {
        return Some(ExtractError::Core(SavorError::rate_limit(
            "GOOGLE_DRIVE_QUOTA_EXCEEDED",
            "O Google Drive bloqueou o download deste arquivo por agora: a cota foi excedida (muita gente baixou o arquivo recentemente). O bloqueio é do arquivo, não do Savor; tente de novo daqui a 24 horas",
        )));
    }
    let shown: String = text.chars().take(160).collect();
    Some(ExtractError::ExtractionFailed(format!(
        "O Google Drive recusou o download deste arquivo: {}",
        shown.trim()
    )))
}

/// Texto (sem tags) do primeiro elemento com a classe.
fn element_text_by_class(html: &str, class: &str) -> Option<String> {
    let marker = format!("class=\"{class}\"");
    let start = html.find(&marker)?;
    let after = html.get(start..)?;
    let open_end = after.find('>')?;
    let content = after.get(open_end + 1..)?;
    let end = content.find("</p>").or_else(|| content.find("</div>"))?;
    let raw = content.get(..end)?;
    let mut out = String::new();
    let mut in_tag = false;
    for c in raw.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let text = clean_text(&decode_html_entities(&out));
    (!text.is_empty()).then_some(text)
}

/// Tipo de mídia e extensão pelo nome e pelo tipo MIME da página.
fn media_kind_of(name: &str, mime: Option<&str>) -> Result<(MediaKind, String), ExtractError> {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()));
    if let Some(e) = ext.as_deref() {
        if DRM_ONLY_EXTENSIONS.contains(&e) {
            return Err(ExtractError::DrmProtected(format!(
                "O arquivo do Google Drive é .{e}, um formato protegido por DRM; o Savor não contorna DRM"
            )));
        }
    }
    if let Some(m) = mime {
        if m.starts_with("application/vnd.google-apps.") {
            return Err(google_document_error());
        }
    }
    let by_ext = ext.as_deref().and_then(|e| {
        if VIDEO_EXTENSIONS.contains(&e) {
            Some(MediaKind::Video)
        } else if AUDIO_EXTENSIONS.contains(&e) {
            Some(MediaKind::Audio)
        } else if IMAGE_EXTENSIONS.contains(&e) {
            Some(MediaKind::Image)
        } else {
            None
        }
    });
    let by_mime = mime.and_then(|m| match m.split('/').next() {
        Some("video") => Some(MediaKind::Video),
        Some("audio") => Some(MediaKind::Audio),
        Some("image") => Some(MediaKind::Image),
        _ => None,
    });
    // O tipo MIME da página manda; a extensão só decide quando a página não diz.
    let kind = match (by_mime, by_ext, mime) {
        (Some(kind), _, _) => kind,
        (None, Some(kind), None) => kind,
        _ => return Err(not_media_error(name)),
    };
    let ext = ext
        .filter(|e| {
            (kind == MediaKind::Video && VIDEO_EXTENSIONS.contains(&e.as_str()))
                || (kind == MediaKind::Audio && AUDIO_EXTENSIONS.contains(&e.as_str()))
                || (kind == MediaKind::Image && IMAGE_EXTENSIONS.contains(&e.as_str()))
        })
        .or_else(|| mime.and_then(ext_from_mime))
        .unwrap_or_else(|| "bin".to_string());
    Ok((kind, ext))
}

/// Extensão a partir do tipo MIME, para arquivo sem extensão no nome.
fn ext_from_mime(mime: &str) -> Option<String> {
    let ext = match mime {
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "video/x-msvideo" => "avi",
        "audio/mpeg" => "mp3",
        "audio/mp4" | "audio/x-m4a" => "m4a",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/ogg" => "ogg",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/heic" => "heic",
        _ => return None,
    };
    Some(ext.to_string())
}

/// Título = nome do arquivo sem a extensão.
fn title_from_name(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.trim().is_empty() => stem.trim().to_string(),
        _ => name.to_string(),
    }
}

/// `bytes 0-0/185972864` → `185972864`.
fn total_from_content_range(raw: &str) -> Option<u64> {
    raw.rsplit_once('/')?.1.trim().parse::<u64>().ok()
}

fn host_of(raw: &str) -> Option<String> {
    CanonicalUrl::parse(raw)
        .ok()
        .and_then(|u| u.as_url().host_str().map(str::to_ascii_lowercase))
}

/// Servidor de arquivos do Google Drive, em HTTPS.
fn is_content_server(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        u.as_url().scheme() == "https" && u.as_url().host_str() == Some(CONTENT_HOST)
    })
}

/// Desafio anti-robô do Google (`www.google.com/sorry/...`).
fn is_antibot_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        matches!(u.as_url().host_str(), Some("www.google.com" | "google.com"))
            && u.as_url().path().starts_with("/sorry")
    })
}

/// Valor de um atributo dentro de uma tag (entre aspas duplas, simples ou sem aspas).
fn attr_value(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    while let Some(pos) = rest.find(name) {
        let before_ok = pos == 0
            || rest
                .as_bytes()
                .get(pos - 1)
                .is_some_and(u8::is_ascii_whitespace);
        let after = rest.get(pos + name.len()..)?;
        if before_ok {
            if let Some(value) = after.trim_start().strip_prefix('=') {
                let value = value.trim_start();
                if let Some(v) = value.strip_prefix('"') {
                    return v.get(..v.find('"')?).map(str::to_string);
                }
                if let Some(v) = value.strip_prefix('\'') {
                    return v.get(..v.find('\'')?).map(str::to_string);
                }
                let end = value
                    .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                    .unwrap_or(value.len());
                return value.get(..end).map(str::to_string);
            }
        }
        rest = after;
    }
    None
}

/// Id de arquivo do Drive: letras, dígitos, `-` e `_` (medido: 28 a 44 caracteres).
fn is_file_id(s: &str) -> bool {
    (20..=128).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// `resourcekey`: `0-` seguido de letras, dígitos, `-` e `_`.
fn is_resource_key(s: &str) -> bool {
    (3..=64).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn is_mime(s: &str) -> bool {
    s.len() <= 128
        && s.split_once('/').is_some_and(|(a, b)| {
            !a.is_empty()
                && !b.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '+' | '-'))
        })
}

fn clean_text(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= MAX_NAME_CHARS {
        return collapsed;
    }
    collapsed
        .chars()
        .take(MAX_NAME_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}

// ============================================================================
// Erros
// ============================================================================

fn not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Arquivo do Google Drive não encontrado: o arquivo foi apagado ou o link está errado (o Google responde 404 e não diz qual dos dois)"
            .to_string(),
    )
}

fn not_media_error(name: &str) -> ExtractError {
    let shown: String = name.chars().take(80).collect();
    ExtractError::UnsupportedUrl(format!(
        "Arquivo do Google Drive ainda não suportado: \"{shown}\" não é vídeo, áudio nem imagem"
    ))
}

fn folder_error() -> ExtractError {
    ExtractError::UnsupportedUrl(
        "Pasta do Google Drive ainda não suportada; use o link de um arquivo".to_string(),
    )
}

fn google_document_error() -> ExtractError {
    ExtractError::UnsupportedUrl(
        "Documento do Google (Docs, Planilhas, Apresentações, Formulários ou Desenhos) ainda não suportado; o Savor baixa arquivos de vídeo, áudio e imagem do Google Drive"
            .to_string(),
    )
}

fn login_required_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "O Google Drive pediu login para abrir este arquivo (ele não está compartilhado com \"qualquer pessoa com o link\"). O Savor não contorna; peça ao dono para liberar o link"
            .to_string(),
    )
}

fn download_login_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "O Google Drive pediu login para baixar este arquivo; o Savor só baixa arquivos liberados para \"qualquer pessoa com o link\" (o download não leva cookies)"
            .to_string(),
    )
}

fn cookies_rejected_error() -> ExtractError {
    ExtractError::AuthenticationRequired(COOKIES_EXPIRED_ERROR_MSG.to_string())
}

fn mark_cookies_expired_warning(resource: &mut ResolvedResource) {
    let value = Value::String(COOKIES_EXPIRED_FALLBACK_WARNING.to_string());
    match resource.extra_metadata.as_object_mut() {
        Some(map) => {
            map.insert(COOKIES_EXPIRED_WARNING_KEY.to_string(), value);
        }
        None => {
            resource.extra_metadata = serde_json::json!({ COOKIES_EXPIRED_WARNING_KEY: value });
        }
    }
}

fn server_error(status: u16) -> ExtractError {
    ExtractError::Core(SavorError::network(
        "GOOGLE_DRIVE_SERVER_ERROR",
        format!("O Google Drive respondeu com erro de servidor (HTTP {status})"),
    ))
}

fn antibot_error() -> ExtractError {
    ExtractError::Core(SavorError::rate_limit(
        "GOOGLE_DRIVE_ANTIBOT_CHALLENGE",
        "O Google pediu um desafio anti-robô (\"tráfego incomum\"); o Savor não resolve desafios. Tente de novo mais tarde",
    ))
}

/// HTTP 429. Sem nova tentativa: o Savor só repete o tempo de espera, se for texto seguro.
fn rate_limit_error(retry_after: Option<&str>) -> ExtractError {
    let wait = retry_after
        .and_then(sanitize_retry_after)
        .unwrap_or_else(|| "alguns minutos".to_string());
    ExtractError::Core(SavorError::rate_limit(
        "GOOGLE_DRIVE_RATE_LIMITED",
        format!("O Google Drive limitou os pedidos (HTTP 429); tente de novo depois de {wait}"),
    ))
}

/// `Retry-After` em segundos vira "N segundos"; em data HTTP, é repetido só se for texto seguro.
fn sanitize_retry_after(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(format!("{secs} segundos"));
    }
    trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | ',' | ':' | '-'))
        .then(|| trimmed.to_string())
}
