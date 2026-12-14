#![deny(unsafe_code)]

//! Extrator de links públicos de arquivo do Dropbox (`dropbox_publico`).
//!
//! **Sem API, sem chave, sem conta.** O yt-dlp 2026.11.23 (`yt_dlp/extractor/dropbox.py`) abre a
//! página do link e, quando o download anônimo está liberado, usa o próprio link com `dl=1` como
//! formato "original". O Savor faz o mesmo, só com páginas públicas e `User-Agent: Savor/1.0`.
//! Medido em 01/12/2026 (a partir do Brasil):
//!
//! - **Página do link** (`www.dropbox.com/scl/fi/<id>/<nome>?rlkey=<chave>[&st=<x>]&dl=0`): HTTP
//!   200 com `og:title` (nome do arquivo) e `og:url` (o link). O formato antigo `/s/<id>/<nome>`
//!   responde 302 para o `/scl/fi/` equivalente.
//! - **Download** (o mesmo link com `dl=1`): 302 para `uc<hex>.dl.dropboxusercontent.com/cd/0/get/
//!   <token>/file?dl=1`, que entrega o arquivo original byte a byte (aceita `Range`,
//!   `Content-Disposition` com o nome). O endereço do CDN é temporário; por isso o formato guarda o
//!   link `dl=1`, que o motor segue na hora de baixar. O extrator confere antes, com UM pedido
//!   `Range: bytes=0-0` (1 byte), que o link entrega mesmo um arquivo do CDN, e lê o tamanho.
//! - **Erros** (todos com HTTP 200 e sem `og:title`/`og:url`; o `<title>` diz o motivo, em inglês
//!   porque o Savor não manda `Accept-Language`): `File Deleted`, `Link Expired`, `Invalid Link`,
//!   `Error` (link antigo removido) → não encontrado, código 6. Sem o `rlkey` (ou link restrito a
//!   pessoas/equipes): `Log in to Dropbox` → código 4. Link com senha: 302 para
//!   `/sm/password?...` (`Password Required`) → código 4; o Savor não envia senha. Link suspenso por
//!   excesso de tráfego: HTTP 429 ("Link temporarily disabled", ajuda oficial do Dropbox) →
//!   `DROPBOX_LINK_TRAFFIC_LIMIT`, código 6, sem nova tentativa.
//!
//! Recusados com código 2 ("ainda não suportado"), sem acessar a rede: pasta compartilhada
//! (`/scl/fo/`, `/sh/`), link temporário do CDN (`uc<hex>.dl.dropboxusercontent.com`) e arquivo que
//! não é vídeo, áudio nem imagem (pela extensão do nome, depois de abrir a página).
//!
//! Links com extensão de arquivo em `dl.dropbox.com` (302 para o arquivo) e
//! `dl.dropboxusercontent.com` são tratados pelo extrator de link direto (medido: entregam o
//! arquivo e respondem 404 quando não existe). Os de `www.dropbox.com`/`dropbox.com` vêm para cá
//! (`is_dropbox_share_url` em `savor-core`).
//!
//! **Cookies:** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido da página em
//! `www.dropbox.com`; nunca no pedido `dl=1`, nunca no CDN, nunca em `MediaFormat.http_headers`.
//! Medido: com cookies de sessão inventados a página volta igual (link público). Se o Dropbox
//! recusar (HTTP 401/403, ida para `/login` ou página de login): UMA nova tentativa SEM cookies; se
//! abrir, o recurso sai com o aviso `cookies_expired_warning`; se não, `AuthenticationRequired`.
//!
//! O Dropbox entrega o arquivo do dono sem DRM. Formato que só existe com DRM (`.m4p` do iTunes,
//! `.aa`/`.aax` do Audible) → `DrmProtected` (código 5), sem contorno.

use std::collections::HashMap;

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

/// Hosts do Dropbox aceitos como endereço de link de compartilhamento.
const SUPPORTED_HOSTS: [&str; 4] = [
    "dropbox.com",
    "www.dropbox.com",
    "dl.dropbox.com",
    "dl.dropboxusercontent.com",
];
const SITE_HOST: &str = "www.dropbox.com";
const CDN_HOST: &str = "dl.dropboxusercontent.com";
/// Domínio dos servidores de arquivo (`uc<hex>.dl.dropboxusercontent.com`) e de prévia.
const CONTENT_DOMAIN: &str = ".dropboxusercontent.com";

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
const MAX_NAME_CHARS: usize = 255;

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

/// Chave em `extra_metadata`: os cookies do Dropbox foram recusados e o link abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do Dropbox foram recusados (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "o Dropbox recusou os cookies (sessão vencida ou inválida) e o link não abre sem login; exporte de novo o cookies.txt de uma conta do Dropbox";

/// Um link de compartilhamento de arquivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropboxShare {
    /// Formato antigo `/s/<id>` (o atual é `/scl/fi/<id>`).
    pub legacy: bool,
    /// Id do link.
    pub id: String,
    /// Nome do arquivo no caminho, como veio (codificado para URL).
    pub name: Option<String>,
    /// `rlkey`, a chave que o link `/scl/fi/` exige.
    pub rlkey: Option<String>,
    /// `st`, parâmetro que os links novos trazem.
    pub st: Option<String>,
}

impl DropboxShare {
    fn url_with_dl(&self, dl: char) -> String {
        let kind = if self.legacy { "s" } else { "scl/fi" };
        let mut url = format!("https://{SITE_HOST}/{kind}/{}", self.id);
        if let Some(name) = &self.name {
            url.push('/');
            url.push_str(name);
        }
        url.push('?');
        if let Some(rlkey) = &self.rlkey {
            url.push_str("rlkey=");
            url.push_str(rlkey);
            url.push('&');
        }
        if let Some(st) = &self.st {
            url.push_str("st=");
            url.push_str(st);
            url.push('&');
        }
        url.push_str("dl=");
        url.push(dl);
        url
    }

    /// Página pública do link (`dl=0`), sem outros parâmetros.
    pub fn page_url(&self) -> String {
        self.url_with_dl('0')
    }

    /// Download do arquivo original (`dl=1`).
    pub fn download_url(&self) -> String {
        self.url_with_dl('1')
    }
}

/// Rotas do Dropbox reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropboxUrlType {
    /// Link de compartilhamento de arquivo.
    File(DropboxShare),
    /// Pasta compartilhada (`/scl/fo/`, `/sh/`) — recusada por enquanto.
    Folder,
    /// Link temporário do CDN (`uc<hex>.dl.dropboxusercontent.com/cd/...`) — recusado.
    TemporaryLink,
}

/// Extrator de links públicos de arquivo do Dropbox.
#[derive(Debug, Clone)]
pub struct DropboxPublicoExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for DropboxPublicoExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl DropboxPublicoExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("dropbox_publico")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor = ExtractorDescriptor::new(
            extractor_id,
            "Dropbox-publico Extractor",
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
                "Dropbox-publico Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Diz se o host é do Dropbox (site, link curto ou servidores de arquivo).
    pub fn is_supported_host(host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        SUPPORTED_HOSTS.contains(&host.as_str()) || host.ends_with(CONTENT_DOMAIN)
    }

    /// Classifica uma URL do Dropbox. Não acessa a rede.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<DropboxUrlType> {
        let parsed = url.as_url();
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        let host = parsed.host_str()?.to_ascii_lowercase();
        if !SUPPORTED_HOSTS.contains(&host.as_str()) {
            return host
                .ends_with(CONTENT_DOMAIN)
                .then_some(DropboxUrlType::TemporaryLink);
        }
        let mut segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        // `/e/scl/fi/...` é o mesmo link no modo incorporado.
        if segments.first() == Some(&"e") && segments.get(1) == Some(&"scl") {
            segments.remove(0);
        }
        let query = |key: &str| {
            parsed
                .query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
                .filter(|v| is_token(v))
        };
        let (legacy, id, name) = match segments.as_slice() {
            ["scl", "fo", ..] | ["sh", ..] => return Some(DropboxUrlType::Folder),
            ["scl", "fi", id] => (false, *id, None),
            ["scl", "fi", id, name] => (false, *id, Some(*name)),
            ["s", id] => (true, *id, None),
            ["s", id, name] => (true, *id, Some(*name)),
            _ => return None,
        };
        if !is_share_id(id) {
            return None;
        }
        Some(DropboxUrlType::File(DropboxShare {
            legacy,
            id: id.to_string(),
            name: name
                .filter(|n| n.len() <= 3 * MAX_NAME_CHARS)
                .map(str::to_string),
            rlkey: if legacy { None } else { query("rlkey") },
            st: if legacy { None } else { query("st") },
        }))
    }

    /// Lê a página de um link (já baixada) e devolve o nome do arquivo e o link final. Não acessa
    /// a rede. `final_url` é o endereço depois dos redirecionamentos.
    pub fn parse_share_page(&self, html: &str, final_url: &str) -> Result<SharePage, ExtractError> {
        let metas = collect_meta_tags(html);
        let og_url = metas.get("og:url").map(String::as_str);
        let og_title = metas.get("og:title").map(|t| clean_text(t));
        let (Some(og_url), Some(name)) = (og_url, og_title.filter(|t| !t.is_empty())) else {
            return Err(error_page(&page_title(html)));
        };
        let route = CanonicalUrl::parse(og_url)
            .ok()
            .and_then(|u| Self::parse_url_type(&u));
        let share = match route {
            Some(DropboxUrlType::File(share)) => share,
            Some(DropboxUrlType::Folder) => return Err(folder_error()),
            _ => {
                return Err(ExtractError::ExtractionFailed(
                    "A página do Dropbox apontou para um endereço que não é link de arquivo (o site pode ter mudado)"
                        .to_string(),
                ))
            }
        };
        // O link final (depois do 302 do formato antigo) traz `rlkey` e `st`; o `og:url` também.
        let final_share =
            CanonicalUrl::parse(final_url)
                .ok()
                .and_then(|u| match Self::parse_url_type(&u) {
                    Some(DropboxUrlType::File(s)) if s.id == share.id => Some(s),
                    _ => None,
                });
        Ok(SharePage {
            name,
            share: merge_share(share, final_share),
        })
    }

    /// Monta o recurso a partir da página lida e da conferência do download. Não acessa a rede.
    pub fn build_resource(
        &self,
        page: &SharePage,
        probe: &DownloadProbe,
    ) -> Result<ResolvedResource, ExtractError> {
        let (kind, ext) = media_kind_of(&page.name)?;
        let download = MediaUrl::parse(&page.share.download_url())
            .map_err(|e| ExtractError::ExtractionFailed(format!("URL do Dropbox inválida: {e}")))?;
        let canonical_url = CanonicalUrl::parse(&page.share.page_url())
            .map_err(|e| ExtractError::ExtractionFailed(format!("URL do Dropbox inválida: {e}")))?;
        let title = title_from_name(&page.name);

        let mut format = MediaFormat::new("original", &ext, kind.clone(), Protocol::Direct);
        format.url = Some(download);
        format.byte_count = probe.size.map(ByteCount::from_bytes);
        format.quality_label = Some("original".to_string());
        format.quality_score = 100;

        let platform_id = PlatformId::parse("dropbox_publico")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(&page.share.id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical_url)
            .kind(kind)
            .title(title)
            .extra_metadata(serde_json::json!({
                "dropbox_id": page.share.id,
                "file_name": page.name,
                "link_format": if page.share.legacy { "s" } else { "scl/fi" },
                "byte_count": probe.size,
            }))
            .add_format(format)
            .build()
    }

    /// Um pedido à página do link, com ou sem cookie.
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
        let final_path = site_path(&response.final_url);
        if final_path.starts_with("/sm/password") {
            return Err(PageFetchError::Other(password_error()));
        }
        if final_path.starts_with("/login") {
            return Err(PageFetchError::Refused);
        }
        match response.status_code {
            200..=299 => {
                let html = String::from_utf8_lossy(&response.body).into_owned();
                if is_login_page(&html) {
                    Err(PageFetchError::Refused)
                } else {
                    Ok((html, response.final_url))
                }
            }
            401 | 403 => Err(PageFetchError::Refused),
            404 | 410 => Err(PageFetchError::Other(not_found_error(
                "o link não existe mais",
            ))),
            429 | 509 => Err(PageFetchError::Other(traffic_error(
                response.header("retry-after"),
            ))),
            500..=599 => Err(PageFetchError::Other(server_error(response.status_code))),
            other => Err(PageFetchError::Other(ExtractError::ExtractionFailed(
                format!("O Dropbox respondeu HTTP {other} ao abrir o link"),
            ))),
        }
    }

    /// Baixa a página do link com os cookies do arquivo (se houver). Recusa com cookies → UMA nova
    /// tentativa sem cookies. No máximo 2 pedidos, sem laço.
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

    /// Confere o download com UM pedido de 1 byte, SEM cookies: o link `dl=1` tem de terminar num
    /// servidor de arquivo do Dropbox entregando algo que não é página HTML.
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
        Self::read_probe(
            response.status_code,
            &response.final_url,
            response.header("content-type"),
            response.header("content-range"),
            response.header("content-length"),
            response.header("retry-after"),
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
    ) -> Result<DownloadProbe, ExtractError> {
        let is_html =
            content_type.is_some_and(|t| t.trim().to_ascii_lowercase().starts_with("text/html"));
        match status {
            200 | 206 if is_file_server(final_url) && !is_html => Ok(DownloadProbe {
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
            200..=299 => {
                if site_path(final_url).starts_with("/sm/password") {
                    Err(password_error())
                } else {
                    Err(ExtractionBlocked::DownloadDisabled.into())
                }
            }
            401 | 403 => Err(ExtractionBlocked::DownloadRefused.into()),
            404 | 410 => Err(not_found_error("o arquivo não existe mais")),
            429 | 509 => Err(traffic_error(retry_after)),
            500..=599 => Err(server_error(status)),
            other => Err(ExtractError::ExtractionFailed(format!(
                "O Dropbox respondeu HTTP {other} ao conferir o download"
            ))),
        }
    }
}

/// O que a página do link disse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharePage {
    /// Nome do arquivo (do `og:title`).
    pub name: String,
    /// O link, já com `rlkey`/`st` do endereço final.
    pub share: DropboxShare,
}

/// O que a conferência do download disse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DownloadProbe {
    /// Tamanho do arquivo (do `Content-Range`).
    pub size: Option<u64>,
}

enum PageFetchError {
    /// O Dropbox recusou (HTTP 401/403, ida para `/login` ou página de login).
    Refused,
    /// Qualquer outro erro, que encerra sem nova tentativa.
    Other(ExtractError),
}

enum ExtractionBlocked {
    DownloadDisabled,
    DownloadRefused,
}

impl From<ExtractionBlocked> for ExtractError {
    fn from(value: ExtractionBlocked) -> Self {
        match value {
            ExtractionBlocked::DownloadDisabled => ExtractError::ExtractionFailed(
                "O Dropbox abriu a página do link, mas não entregou o arquivo (o dono pode ter desativado o download)"
                    .to_string(),
            ),
            ExtractionBlocked::DownloadRefused => ExtractError::AuthenticationRequired(
                "O Dropbox recusou o download deste link sem login".to_string(),
            ),
        }
    }
}

#[async_trait]
impl Extractor for DropboxPublicoExtractor {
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
            Some(DropboxUrlType::File(_)) => MatchScore::Exact(100),
            Some(_) => MatchScore::High(90),
            None => MatchScore::Low(20),
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let share = match Self::parse_url_type(&url) {
            Some(DropboxUrlType::File(share)) => share,
            Some(DropboxUrlType::Folder) => return Err(folder_error()),
            Some(DropboxUrlType::TemporaryLink) => {
                return Err(ExtractError::UnsupportedUrl(
                    "Link temporário do servidor de arquivos do Dropbox ainda não suportado (ele vence em poucas horas); use o link de compartilhamento www.dropbox.com/scl/fi/..."
                        .to_string(),
                ))
            }
            None => {
                return Err(ExtractError::UnsupportedUrl(format!(
                    "URL do Dropbox ainda não suportada: {}",
                    sanitize_url_for_tracing(url.as_str())
                )))
            }
        };
        let mut rejected = false;
        let (html, final_url) = self
            .fetch_page(&ctx, &share.page_url(), &mut rejected)
            .await?;
        if matches!(
            CanonicalUrl::parse(&final_url)
                .ok()
                .and_then(|u| Self::parse_url_type(&u)),
            Some(DropboxUrlType::Folder)
        ) {
            return Err(folder_error());
        }
        let page = self.parse_share_page(&html, &final_url)?;
        // Tipo e DRM antes de conferir o download: arquivo recusado não gasta pedido.
        media_kind_of(&page.name)?;
        let probe = self
            .probe_download(&ctx, &page.share.download_url())
            .await?;
        let mut resource = self.build_resource(&page, &probe)?;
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
        // O formato já é o link estável `dl=1`; o endereço do CDN é gerado a cada download.
        Ok(RefreshedMedia::new(request.media_url))
    }
}

// ============================================================================
// Leitura
// ============================================================================

/// Junta o `rlkey`/`st` do endereço final (quando é o mesmo link) ao link do `og:url`.
fn merge_share(mut share: DropboxShare, final_share: Option<DropboxShare>) -> DropboxShare {
    if let Some(f) = final_share {
        if share.legacy && !f.legacy {
            return f;
        }
        share.rlkey = share.rlkey.or(f.rlkey);
        share.st = share.st.or(f.st);
        share.name = share.name.or(f.name);
    }
    share
}

/// Tipo de mídia e extensão pelo nome do arquivo.
fn media_kind_of(name: &str) -> Result<(MediaKind, String), ExtractError> {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()));
    let Some(ext) = ext else {
        return Err(not_media_error(name));
    };
    let e = ext.as_str();
    if DRM_ONLY_EXTENSIONS.contains(&e) {
        return Err(ExtractError::DrmProtected(format!(
            "O arquivo do Dropbox é .{ext}, um formato protegido por DRM; o Savor não contorna DRM"
        )));
    }
    let kind = if VIDEO_EXTENSIONS.contains(&e) {
        MediaKind::Video
    } else if AUDIO_EXTENSIONS.contains(&e) {
        MediaKind::Audio
    } else if IMAGE_EXTENSIONS.contains(&e) {
        MediaKind::Image
    } else {
        return Err(not_media_error(name));
    };
    Ok((kind, ext))
}

/// Título = nome do arquivo sem a extensão (como o yt-dlp).
fn title_from_name(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.trim().is_empty() => stem.trim().to_string(),
        _ => name.to_string(),
    }
}

/// `bytes 0-0/1601434` → `1601434`.
fn total_from_content_range(raw: &str) -> Option<u64> {
    raw.rsplit_once('/')?.1.trim().parse::<u64>().ok()
}

/// Servidor de arquivo do Dropbox: `dl.dropboxusercontent.com` ou `<x>.dl.dropboxusercontent.com`.
fn is_file_server(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        u.as_url().scheme() == "https"
            && u.as_url().host_str().is_some_and(|h| {
                let h = h.to_ascii_lowercase();
                h == CDN_HOST || h.ends_with(&format!(".{CDN_HOST}"))
            })
    })
}

/// Caminho (em minúsculas) de um endereço no site do Dropbox; vazio se for outro host.
fn site_path(raw: &str) -> String {
    CanonicalUrl::parse(raw)
        .ok()
        .filter(|u| {
            u.as_url()
                .host_str()
                .is_some_and(|h| SUPPORTED_HOSTS.contains(&h.to_ascii_lowercase().as_str()))
        })
        .map(|u| u.as_url().path().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Texto do `<title>` da página.
fn page_title(html: &str) -> String {
    let Some(start) = html.find("<title>") else {
        return String::new();
    };
    let rest = html.get(start + "<title>".len()..).unwrap_or_default();
    let end = rest.find("</title>").unwrap_or(rest.len().min(512));
    clean_text(&decode_html_entities(rest.get(..end).unwrap_or_default()))
}

/// Página de login do Dropbox (medido: `<title>Log in to Dropbox</title>`, HTTP 200).
fn is_login_page(html: &str) -> bool {
    let title = page_title(html).to_ascii_lowercase();
    (title.starts_with("log in") || title.starts_with("sign in")) && title.contains("dropbox")
}

/// Metatags `<meta property|name="..." content="...">` (a primeira de cada nome vale).
fn collect_meta_tags(html: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut rest = html;
    while let Some(pos) = rest.find("<meta") {
        let Some(after) = rest.get(pos + "<meta".len()..) else {
            break;
        };
        let end = after.find('>').unwrap_or(after.len());
        let tag = after.get(..end).unwrap_or_default();
        let key = attr_value(tag, "property").or_else(|| attr_value(tag, "name"));
        if let (Some(key), Some(content)) = (key, attr_value(tag, "content")) {
            out.entry(key.to_ascii_lowercase())
                .or_insert_with(|| decode_html_entities(&content));
        }
        rest = after.get(end..).unwrap_or_default();
    }
    out
}

/// Valor de um atributo entre aspas duplas dentro de uma tag.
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
                let value = value.trim_start().strip_prefix('"')?;
                let close = value.find('"')?;
                return value.get(..close).map(str::to_string);
            }
        }
        rest = after;
    }
    None
}

/// Id do link: letras e dígitos (medido: 21 no `/scl/fi/`, 15 no `/s/`).
fn is_share_id(s: &str) -> bool {
    (5..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Valor de `rlkey`/`st`: letras, dígitos, `-` e `_` (nada que precise de codificação).
fn is_token(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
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

/// Página sem arquivo: o `<title>` diz o motivo (em inglês, sem `Accept-Language`).
fn error_page(title: &str) -> ExtractError {
    let t = title.to_ascii_lowercase();
    if t.contains("temporarily disabled")
        || t.contains("too much traffic")
        || t.contains("too many requests")
        || t.contains("429")
    {
        return traffic_error(None);
    }
    let reason = if t.contains("deleted") {
        "o dono apagou o arquivo"
    } else if t.contains("expired") {
        "o link venceu"
    } else if t.contains("invalid link") {
        "link inválido (endereço ou rlkey errado)"
    } else if t.contains("disabled") || t.contains("banned") {
        "o link foi desativado"
    } else if t.contains("error") || t.contains("404") {
        "o link não existe mais"
    } else {
        "a página do link não trouxe nenhum arquivo (apagado, vencido, desativado ou o site mudou)"
    };
    not_found_error(reason)
}

fn not_found_error(reason: &str) -> ExtractError {
    ExtractError::ExtractionFailed(format!("Arquivo do Dropbox não encontrado: {reason}"))
}

fn not_media_error(name: &str) -> ExtractError {
    let shown: String = name.chars().take(80).collect();
    ExtractError::UnsupportedUrl(format!(
        "Arquivo do Dropbox ainda não suportado: \"{shown}\" não é vídeo, áudio nem imagem"
    ))
}

fn folder_error() -> ExtractError {
    ExtractError::UnsupportedUrl(
        "Pasta compartilhada do Dropbox ainda não suportada; use o link de um arquivo".to_string(),
    )
}

fn password_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "Este link do Dropbox é protegido por senha; o Savor não envia senhas. Peça ao dono um link sem senha"
            .to_string(),
    )
}

fn login_required_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "O Dropbox pediu login para abrir este link (link restrito a pessoas ou equipes, ou incompleto: links /scl/fi/ precisam do rlkey). Use --cookies com um arquivo Netscape de uma conta com acesso"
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
        "DROPBOX_SERVER_ERROR",
        format!("O Dropbox respondeu com erro de servidor (HTTP {status})"),
    ))
}

/// Link suspenso por excesso de tráfego (HTTP 429). A suspensão é do link, não do Savor: o
/// Dropbox orienta esperar 24 horas. Sem nova tentativa.
fn traffic_error(retry_after: Option<&str>) -> ExtractError {
    let wait = retry_after
        .and_then(sanitize_retry_after)
        .unwrap_or_else(|| "24 horas".to_string());
    ExtractError::Core(SavorError::rate_limit(
        "DROPBOX_LINK_TRAFFIC_LIMIT",
        format!(
            "O Dropbox suspendeu este link por excesso de tráfego (HTTP 429). Isso vale para o link, não para o Savor; tente de novo depois de {wait}"
        ),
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
