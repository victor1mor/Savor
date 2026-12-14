#![deny(unsafe_code)]

//! Extrator do Giphy (`giphy.com`, `www.giphy.com`, o CDN `media*.giphy.com`/`i.giphy.com` e os
//! links curtos `gph.is`).
//!
//! **Sem a API e sem `api_key`.** O yt-dlp 2026.11.23 não tem extrator do Giphy. A API pública do
//! Giphy (`api.giphy.com`) exige `api_key`; o Savor NÃO a usa. Lê só a página pública que o Giphy
//! entrega a qualquer visitante, com `User-Agent: Savor/1.0`, sem conta. Medido em 01/12/2026, a
//! partir do Brasil:
//!
//! - **Página do item** (`giphy.com/gifs/<id>`, que serve GIF, sticker e clipe; o título antes do
//!   id é opcional): é uma página Next.js que traz, nos blocos `self.__next_f.push([1,"..."])`, o
//!   objeto do item (`{"type":"gif"|"sticker"|"video","id":"<id>",...}`) com `images` (as versões
//!   do arquivo) e, no clipe, `video.assets`. É o mesmo objeto que a API devolve.
//! - **Melhor arquivo:** `images.source` é o arquivo que o autor enviou (GIF ou MP4), sempre o de
//!   maior resolução nos itens medidos (ex.: 490x245 contra 480x240 do `original`; 1080x1080
//!   contra 480x480). Depois vêm `hd`/`4k` (MP4 H.264), o MP4 do `original` e o GIF `original`.
//!   O MP4 do Giphy não tem canal alfa, então no sticker o GIF vem antes do MP4 do mesmo tamanho.
//! - **Clipe** (`type: video`, "GIF com som"): `video.assets` traz o `source` (MP4 H.264 + AAC
//!   enviado pelo autor, 1080x1080 no clipe medido) e as versões `1080p`/`720p`/`480p`/`360p`
//!   (H.264 + AAC + legenda). As versões de `images` do clipe são mudas e não são usadas.
//! - Item que não existe: a página responde **404**.
//!
//! O CDN (`media*.giphy.com/media/.../<arquivo>`, `i.giphy.com/<id>.<ext>`) entrega o arquivo com
//! `Accept: */*` (o que o download do Savor manda) e uma página HTML quando o pedido aceita só
//! HTML; arquivo inexistente responde 404. Por isso o link direto com extensão fica com o
//! extrator `direct_url` (baixa exatamente a versão que o usuário colou). Este extrator trata o
//! endereço do CDN sem extensão e, se chamado direto, resolve o item pela página.
//!
//! Recusados com código 2 ("ainda não suportado"), sem acessar a rede: perfil, canal, busca,
//! explorar, coleção e listas (`giphy.com/<usuário>`, `/channel/...`, `/search/...`, ...).
//!
//! **Cookies:** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido da página em
//! `giphy.com`; nunca no link curto `gph.is`, no CDN nem em `MediaFormat.http_headers`. Medido em
//! 01/12/2026: com cookies inventados a página volta igual (o Giphy não exige login para nada
//! público). Se o Giphy recusar explicitamente (HTTP 401/403 ou ida para `/login`): UMA nova
//! tentativa SEM cookies; se abrir, o recurso sai com o aviso `cookies_expired_warning`; se não,
//! `AuthenticationRequired` (código 4).
//!
//! O Giphy não usa DRM; marca de DRM nos dados → `DrmProtected` (código 5).

use std::collections::HashSet;

use async_trait::async_trait;
use serde_json::Value;

use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{CreatorInfo, MediaKind, Protocol, Thumbnail};
use savor_domain::observability::sanitize_url_for_tracing;
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::{ByteCount, Resolution};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};

/// Hosts do Giphy declarados no descritor.
const SUPPORTED_HOSTS: [&str; 10] = [
    "giphy.com",
    "www.giphy.com",
    "media.giphy.com",
    "media0.giphy.com",
    "media1.giphy.com",
    "media2.giphy.com",
    "media3.giphy.com",
    "media4.giphy.com",
    "i.giphy.com",
    "gph.is",
];
const PAGE_HOSTS: [&str; 2] = ["giphy.com", "www.giphy.com"];
const SHORT_LINK_HOST: &str = "gph.is";

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
const RSC_PUSH_MARKER: &str = "self.__next_f.push([1,";
/// Limite do texto do Next.js lido da página (a página real tem ~200 KB).
const MAX_RSC_BYTES: usize = 16 * 1024 * 1024;
const MAX_TITLE_CHARS: usize = 200;
/// Até onde procurar, antes do `"id"`, o começo do objeto do item (e quantos `{` tentar).
const MAX_OBJECT_LOOKBACK: usize = 64 * 1024;
const MAX_OBJECT_CANDIDATES: usize = 64;

/// Rotas de item na página do Giphy (`/<rota>/<título>-<id>`).
const ITEM_ROUTES: [&str; 3] = ["gifs", "stickers", "clips"];
/// Terceiro segmento aceito depois do item (`/gifs/<id>/html5` etc.).
const ITEM_SUFFIXES: [&str; 5] = ["html5", "fullscreen", "media", "tile", "links"];

/// Chave em `extra_metadata`: os cookies do Giphy foram recusados e o item abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do Giphy foram recusados (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "o Giphy recusou os cookies (sessão vencida ou inválida) e o item não abre sem login; exporte de novo o cookies.txt de uma conta do Giphy";

/// Rotas do Giphy reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GiphyUrlType {
    /// GIF, sticker ou clipe: página, embed ou endereço do CDN.
    Item(String),
    /// Link curto `gph.is/<código>` ou `gph.is/g/<código>` (caminho guardado sem a barra inicial).
    ShortLink(String),
    /// Perfil, canal, busca, explorar, coleção ou lista — recusado por enquanto.
    Listing,
}

/// Extrator do Giphy.
#[derive(Debug, Clone)]
pub struct GiphyExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for GiphyExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl GiphyExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("giphy")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "Giphy Extractor", "1.0.0", supported_hosts);
        Ok(Self { descriptor })
    }

    /// Cria o extrator (descritor vazio se algo der errado, sem pânico).
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Giphy Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Diz se o host é do Giphy (páginas, CDN `media`, `media0`..`media9`, `i` e `gph.is`).
    pub fn is_supported_host(host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        PAGE_HOSTS.contains(&host.as_str()) || host == SHORT_LINK_HOST || is_cdn_host(&host)
    }

    /// Classifica uma URL do Giphy.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<GiphyUrlType> {
        let parsed = url.as_url();
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        let host = parsed.host_str()?.to_ascii_lowercase();
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        let seg = |i: usize| segments.get(i).copied();
        let lower = |i: usize| seg(i).map(str::to_ascii_lowercase);

        if PAGE_HOSTS.contains(&host.as_str()) {
            let first = lower(0).unwrap_or_default();
            if ITEM_ROUTES.contains(&first.as_str()) {
                let ok_len = segments.len() == 2
                    || (segments.len() == 3
                        && lower(2).is_some_and(|s| ITEM_SUFFIXES.contains(&s.as_str())));
                if ok_len {
                    if let Some(id) = seg(1).and_then(id_from_slug) {
                        return Some(GiphyUrlType::Item(id));
                    }
                }
                return Some(GiphyUrlType::Listing);
            }
            if first == "embed" {
                let ok_len = segments.len() == 2
                    || (segments.len() == 3 && lower(2).as_deref() == Some("video"))
                    || (segments.len() == 4
                        && lower(2).as_deref() == Some("twitter")
                        && lower(3).as_deref() == Some("iframe"));
                return match seg(1).filter(|_| ok_len) {
                    Some(id) if is_giphy_id(id) => Some(GiphyUrlType::Item(id.to_string())),
                    _ => None,
                };
            }
            return Some(GiphyUrlType::Listing);
        }

        if host == SHORT_LINK_HOST {
            return match (lower(0).as_deref(), segments.len()) {
                (Some(_), 1) => seg(0)
                    .filter(|c| is_short_code(c))
                    .map(|c| GiphyUrlType::ShortLink(c.to_string())),
                (Some("g"), 2) => seg(1)
                    .filter(|c| is_short_code(c))
                    .map(|c| GiphyUrlType::ShortLink(format!("g/{c}"))),
                _ => None,
            };
        }

        if is_cdn_host(&host) {
            return cdn_item_id(&segments).map(GiphyUrlType::Item);
        }
        None
    }

    /// Página pública de um item (serve GIF, sticker e clipe, medido).
    pub fn item_page_url(id: &str) -> String {
        format!("https://giphy.com/gifs/{id}")
    }

    /// Lê a página pública de um item (já baixada). Não acessa a rede.
    pub fn parse_item_page(&self, html: &str, id: &str) -> Result<ResolvedResource, ExtractError> {
        let id = valid_id(id)?;
        let rsc = next_flight_text(html);
        let item = find_item_object(&rsc, id).ok_or_else(|| {
            if rsc.contains("This page could not be found") {
                not_found_error()
            } else {
                ExtractError::ExtractionFailed(
                    "A página do Giphy não trouxe os dados deste item (o site pode ter mudado)"
                        .to_string(),
                )
            }
        })?;
        self.parse_item(&item, id)
    }

    /// Lê o objeto do item (o mesmo formato da página e da API). Não acessa a rede.
    pub fn parse_item(&self, item: &Value, id: &str) -> Result<ResolvedResource, ExtractError> {
        let id = valid_id(id)?;
        if contains_drm_marker(item, 0) {
            return Err(drm_error());
        }
        if item.get("id").and_then(Value::as_str) != Some(id) {
            return Err(ExtractError::ExtractionFailed(
                "A página do Giphy trouxe outro item (o site pode ter mudado)".to_string(),
            ));
        }
        if item.get("is_removed").and_then(Value::as_bool) == Some(true) {
            return Err(not_found_error());
        }
        let item_type = item.get("type").and_then(Value::as_str).unwrap_or_default();
        let is_sticker =
            item_type == "sticker" || item.get("is_sticker").and_then(Value::as_bool) == Some(true);
        let images = item.get("images").filter(|v| v.is_object());

        let mut formats = if item_type == "video" {
            clip_formats(item.pointer("/video/assets"))
        } else {
            Vec::new()
        };
        let is_clip = !formats.is_empty();
        if formats.is_empty() {
            formats = gif_formats(images, is_sticker);
        }
        if formats.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "O item do Giphy não trouxe nenhum arquivo para baixar (o site pode ter mudado)"
                    .to_string(),
            ));
        }

        let title = item
            .get("title")
            .and_then(Value::as_str)
            .map(clean_text)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("Giphy {id}"));
        let canonical_url = item
            .get("url")
            .and_then(Value::as_str)
            .and_then(|u| CanonicalUrl::parse(u).ok())
            .filter(|u| {
                matches!(Self::parse_url_type(u), Some(GiphyUrlType::Item(ref x)) if x == id)
                    && u.as_url().scheme() == "https"
            })
            .map_or_else(|| canonical(&Self::item_page_url(id)), Ok)?;
        let giphy_type = match (is_clip, is_sticker) {
            (true, _) => "clip",
            (false, true) => "sticker",
            (false, false) => "gif",
        };
        let extra = serde_json::json!({
            "giphy_id": id,
            "giphy_type": giphy_type,
            "rating": item.get("rating").and_then(Value::as_str),
            "created_at": item
                .get("create_datetime")
                .or_else(|| item.get("import_datetime"))
                .and_then(Value::as_str),
            "duration": item
                .pointer("/video/duration")
                .and_then(Value::as_f64)
                .filter(|d| *d > 0.0),
            "has_sound": is_clip.then_some(true),
        });

        let platform_id = PlatformId::parse("giphy")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical_url)
            .kind(MediaKind::Video)
            .title(title)
            .extra_metadata(extra);
        if let Some(creator) = creator_of(item) {
            builder = builder.creator(creator);
        }
        if let Some(thumb) = images
            .and_then(|i| i.pointer("/original_still/url"))
            .and_then(Value::as_str)
            .and_then(cdn_url)
        {
            builder = builder.add_thumbnail(Thumbnail {
                url: thumb,
                resolution: None,
                id: Some("original_still".to_string()),
            });
        }
        for fmt in formats {
            builder = builder.add_format(fmt);
        }
        builder.build()
    }

    /// Um pedido a uma página do Giphy, com ou sem cookie.
    async fn fetch_once(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
        cookie: Option<&str>,
    ) -> Result<Fetched, PageFetchError> {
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
        if is_login_url(&response.final_url) {
            return Err(PageFetchError::Refused);
        }
        match response.status_code {
            200..=299 => Ok(Fetched::Page {
                html: String::from_utf8_lossy(&response.body).into_owned(),
                final_url: response.final_url,
            }),
            401 | 403 => Err(PageFetchError::Refused),
            404 | 410 => Ok(Fetched::Missing),
            429 => Err(PageFetchError::Other(rate_limited_error(
                response.header("retry-after"),
            ))),
            500..=599 => Err(PageFetchError::Other(server_error(response.status_code))),
            other => Err(PageFetchError::Other(ExtractError::ExtractionFailed(
                format!("O Giphy respondeu HTTP {other} ao abrir a página"),
            ))),
        }
    }

    /// Baixa a página do item com os cookies do arquivo (se houver). Recusa explícita com
    /// cookies → UMA nova tentativa sem cookies (`session.rejected = true`). No máximo 2 pedidos.
    async fn fetch_page(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
        session: &mut CookieSession,
    ) -> Result<Fetched, ExtractError> {
        let cookie = if session.rejected {
            None
        } else {
            page_cookie(ctx, url)
        };
        match self.fetch_once(ctx, url, cookie.as_deref()).await {
            Ok(page) => Ok(page),
            Err(PageFetchError::Other(err)) => Err(err),
            Err(PageFetchError::Refused) if cookie.is_none() => Err(anonymous_refused_error()),
            Err(PageFetchError::Refused) => {
                session.rejected = true;
                match self.fetch_once(ctx, url, None).await {
                    Ok(page) => Ok(page),
                    Err(PageFetchError::Refused) => Err(cookies_rejected_error()),
                    Err(PageFetchError::Other(err)) => Err(err),
                }
            }
        }
    }

    async fn resolve_item(
        &self,
        ctx: &ExtractContext<'_>,
        id: &str,
        session: &mut CookieSession,
    ) -> Result<ResolvedResource, ExtractError> {
        match self
            .fetch_page(ctx, &Self::item_page_url(id), session)
            .await?
        {
            Fetched::Page { html, .. } => self.parse_item_page(&html, id),
            Fetched::Missing => Err(not_found_error()),
        }
    }

    /// Link curto: pedido SEM cookies ao `gph.is`, que redireciona (301, medido) para a página do
    /// item em `giphy.com`. Se houver cookies para `giphy.com`, a página é pedida de novo com eles.
    async fn resolve_short_link(
        &self,
        ctx: &ExtractContext<'_>,
        path: &str,
        session: &mut CookieSession,
    ) -> Result<ResolvedResource, ExtractError> {
        let short_url = format!("https://{SHORT_LINK_HOST}/{path}");
        let (html, final_url) = match self.fetch_once(ctx, &short_url, None).await {
            Ok(Fetched::Page { html, final_url }) => (html, final_url),
            Ok(Fetched::Missing) => return Err(short_link_not_found_error()),
            Err(PageFetchError::Refused) => return Err(anonymous_refused_error()),
            Err(PageFetchError::Other(err)) => return Err(err),
        };
        let target = CanonicalUrl::parse(&final_url).map_err(|_| short_link_not_found_error())?;
        let on_page_host = target
            .as_url()
            .host_str()
            .is_some_and(|h| PAGE_HOSTS.contains(&h.to_ascii_lowercase().as_str()));
        let id = match Self::parse_url_type(&target) {
            Some(GiphyUrlType::Item(id)) if on_page_host => id,
            _ => return Err(short_link_not_found_error()),
        };
        if page_cookie(ctx, &Self::item_page_url(&id)).is_some() {
            return self.resolve_item(ctx, &id, session).await;
        }
        self.parse_item_page(&html, &id)
    }
}

/// Resultado de um pedido de página.
enum Fetched {
    Page {
        html: String,
        final_url: String,
    },
    /// HTTP 404/410.
    Missing,
}

enum PageFetchError {
    /// O Giphy recusou (HTTP 401/403 ou ida para `/login`).
    Refused,
    /// Qualquer outro erro, que encerra sem nova tentativa.
    Other(ExtractError),
}

#[derive(Default)]
struct CookieSession {
    /// Os cookies já foram recusados uma vez nesta resolução.
    rejected: bool,
}

#[async_trait]
impl Extractor for GiphyExtractor {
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
            Some(GiphyUrlType::Item(_) | GiphyUrlType::ShortLink(_)) => MatchScore::Exact(100),
            Some(GiphyUrlType::Listing) => MatchScore::High(90),
            None => MatchScore::Low(20),
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let route = Self::parse_url_type(&url).ok_or_else(|| {
            ExtractError::UnsupportedUrl(format!(
                "URL do Giphy ainda não suportada: {}",
                sanitize_url_for_tracing(url.as_str())
            ))
        })?;
        let mut session = CookieSession::default();
        let mut resource = match route {
            GiphyUrlType::Item(id) => self.resolve_item(&ctx, &id, &mut session).await?,
            GiphyUrlType::ShortLink(path) => {
                self.resolve_short_link(&ctx, &path, &mut session).await?
            }
            GiphyUrlType::Listing => {
                return Err(ExtractError::UnsupportedUrl(
                    "Perfil, canal, busca, coleção ou lista do Giphy ainda não suportado; use o endereço de um GIF, sticker ou clipe"
                        .to_string(),
                ))
            }
        };
        if session.rejected {
            mark_cookies_expired_warning(&mut resource);
        }
        Ok(resource)
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        req: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Ok(RefreshedMedia::new(req.media_url))
    }
}

// ============================================================================
// Formatos
// ============================================================================

/// Versões de um GIF ou sticker, da melhor para a pior. O `source` (arquivo enviado pelo autor)
/// vence: é o de maior resolução nos itens medidos e, no empate, tem o maior `quality_score`.
fn gif_formats(images: Option<&Value>, is_sticker: bool) -> Vec<MediaFormat> {
    let Some(images) = images else {
        return Vec::new();
    };
    let rendition = |key: &str| images.get(key).filter(|v| v.is_object());
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |fmt: Option<MediaFormat>| {
        if let Some(fmt) = fmt {
            if fmt
                .url
                .as_ref()
                .is_some_and(|u| seen.insert(u.as_str().to_string()))
            {
                out.push(fmt);
            }
        }
    };
    if let Some(src) = rendition("source") {
        push(file_format(
            src,
            "url",
            "size",
            "source",
            "arquivo enviado",
            40,
        ));
    }
    if let Some(r) = rendition("4k") {
        push(file_format(r, "mp4", "mp4_size", "4k", "MP4 4K", 35));
    }
    if let Some(r) = rendition("hd") {
        push(file_format(r, "mp4", "mp4_size", "hd", "MP4 HD", 30));
    }
    // Sticker: o GIF tem transparência e o MP4 não; no mesmo tamanho, o GIF vem primeiro.
    let (gif_score, mp4_score) = if is_sticker { (25, 20) } else { (10, 20) };
    if let Some(r) = rendition("original_mp4").or_else(|| rendition("original")) {
        push(file_format(
            r,
            "mp4",
            "mp4_size",
            "original-mp4",
            "MP4",
            mp4_score,
        ));
    }
    if let Some(r) = rendition("original") {
        push(file_format(
            r,
            "url",
            "size",
            "original-gif",
            "GIF original",
            gif_score,
        ));
    }
    out
}

/// Versões de um clipe (todas com som). O `source` vence no empate de altura.
fn clip_formats(assets: Option<&Value>) -> Vec<MediaFormat> {
    let Some(map) = assets.and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (name, asset) in map {
        if !is_rendition_name(name) {
            continue;
        }
        let is_source = name == "source";
        let label = if is_source { "arquivo enviado" } else { "MP4" };
        let Some(mut fmt) = file_format(
            asset,
            "url",
            "size",
            &format!("clip-{name}"),
            label,
            if is_source { 40 } else { 30 },
        ) else {
            continue;
        };
        if fmt.ext != "mp4" || !seen.insert(fmt.url.as_ref().map(|u| u.as_str().to_string())) {
            continue;
        }
        // Medido com ffprobe (source e 1080p): H.264 + AAC.
        fmt.vcodec = Some("h264".to_string());
        fmt.acodec = Some("aac".to_string());
        out.push(fmt);
    }
    out
}

/// Um arquivo do CDN do Giphy. `url_key` é `url` (o arquivo) ou `mp4` (o MP4 da versão).
fn file_format(
    rendition: &Value,
    url_key: &str,
    size_key: &str,
    format_id: &str,
    label: &str,
    score: i32,
) -> Option<MediaFormat> {
    let url = rendition
        .get(url_key)
        .and_then(Value::as_str)
        .and_then(cdn_url)?;
    let ext = url_ext(url.as_str())?;
    if !matches!(ext.as_str(), "gif" | "mp4" | "webp") {
        return None;
    }
    let resolution = resolution_of(
        u32_of(rendition.get("width")),
        u32_of(rendition.get("height")),
    );
    let mut fmt = MediaFormat::new(format_id, &ext, MediaKind::Video, Protocol::Direct);
    fmt.url = Some(url);
    fmt.resolution = resolution;
    fmt.byte_count = u64_of(rendition.get(size_key)).map(ByteCount::from_bytes);
    fmt.vcodec = match ext.as_str() {
        "gif" => Some("gif".to_string()),
        "webp" => Some("webp".to_string()),
        // MP4 de versão do Giphy: H.264 (medido); o MP4 enviado pelo autor pode ser outro codec.
        _ if format_id == "source" => None,
        _ => Some("h264".to_string()),
    };
    fmt.quality_label = Some(match resolution {
        Some(r) => format!("{label} {}x{}", r.width, r.height),
        None => label.to_string(),
    });
    fmt.quality_score = score;
    Some(fmt)
}

fn is_rendition_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn creator_of(item: &Value) -> Option<CreatorInfo> {
    let user = item.get("user");
    let username = user
        .and_then(|u| u.get("username"))
        .or_else(|| item.get("username"))
        .and_then(Value::as_str)
        .filter(|u| is_username(u))?;
    let name = user
        .and_then(|u| u.get("display_name"))
        .and_then(Value::as_str)
        .map(clean_text)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| username.to_string());
    Some(CreatorInfo {
        name,
        id: user
            .and_then(|u| u.get("id"))
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .map(|n| n.to_string()),
        url: CanonicalUrl::parse(&format!("https://giphy.com/{username}/")).ok(),
    })
}

/// Procura marcas de DRM (o Giphy real não usa; defesa contra mudança do site).
fn contains_drm_marker(value: &Value, depth: usize) -> bool {
    if depth > 12 {
        return false;
    }
    match value {
        Value::Object(map) => map.iter().any(|(key, v)| {
            let k = key.to_ascii_lowercase();
            let flagged = matches!(
                k.as_str(),
                "drm"
                    | "is_drm"
                    | "isdrm"
                    | "drm_type"
                    | "drmtype"
                    | "drm_protected"
                    | "drmprotected"
                    | "widevine"
                    | "fairplay"
                    | "playready"
            ) && match v {
                Value::Bool(b) => *b,
                Value::String(s) => !s.trim().is_empty() && !s.eq_ignore_ascii_case("none"),
                Value::Null => false,
                Value::Number(n) => n.as_u64() != Some(0),
                _ => true,
            };
            flagged || contains_drm_marker(v, depth + 1)
        }),
        Value::Array(items) => items.iter().any(|v| contains_drm_marker(v, depth + 1)),
        _ => false,
    }
}

// ============================================================================
// Leitura da página
// ============================================================================

/// Junta os textos dos blocos `self.__next_f.push([1,"..."])` da página (um objeto pode estar
/// dividido entre dois blocos).
pub fn next_flight_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(pos) = rest.find(RSC_PUSH_MARKER) {
        let Some(after) = rest.get(pos + RSC_PUSH_MARKER.len()..) else {
            break;
        };
        let mut stream = serde_json::Deserializer::from_str(after).into_iter::<String>();
        if let Some(Ok(chunk)) = stream.next() {
            if out.len() + chunk.len() > MAX_RSC_BYTES {
                break;
            }
            out.push_str(&chunk);
            rest = after.get(stream.byte_offset()..).unwrap_or_default();
        } else {
            rest = after;
        }
    }
    out
}

/// O objeto do item (`{"type":"...","id":"<id>",...}`) dentro do texto do Next.js.
pub fn find_item_object(rsc: &str, id: &str) -> Option<Value> {
    let needle = format!("\"id\":\"{id}\"");
    let mut from = 0;
    while let Some(rel) = rsc.get(from..).and_then(|s| s.find(&needle)) {
        let pos = from + rel;
        from = pos + needle.len();
        // O objeto começa num `{` antes do `"id"` (no site, logo antes: `{"type":"gif","id":...`).
        // Tenta os `{` mais próximos, de trás para a frente, sem depender da ordem dos campos.
        let window_start = pos.saturating_sub(MAX_OBJECT_LOOKBACK);
        let mut end = pos;
        for _ in 0..MAX_OBJECT_CANDIDATES {
            let Some(start) = rsc
                .get(window_start..end)
                .and_then(|s| s.rfind('{'))
                .map(|i| window_start + i)
            else {
                break;
            };
            end = start;
            if let Some(value) = rsc.get(start..).and_then(parse_first_value) {
                if value.get("id").and_then(Value::as_str) == Some(id)
                    && value.get("type").and_then(Value::as_str).is_some()
                {
                    return Some(value);
                }
            }
        }
    }
    None
}

fn parse_first_value(src: &str) -> Option<Value> {
    serde_json::Deserializer::from_str(src)
        .into_iter::<Value>()
        .next()
        .and_then(Result::ok)
}

// ============================================================================
// Erros
// ============================================================================

fn not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Item do Giphy não encontrado (apagado, removido ou endereço errado)".to_string(),
    )
}

fn short_link_not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Link curto do Giphy não encontrado ou não leva a um GIF, sticker ou clipe".to_string(),
    )
}

fn drm_error() -> ExtractError {
    ExtractError::DrmProtected("Item do Giphy marcado como protegido por DRM".to_string())
}

fn anonymous_refused_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "O Giphy recusou o acesso sem login a este item. Use --cookies com um arquivo Netscape de uma conta do Giphy"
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

/// Ida para a página de entrada do Giphy.
fn is_login_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        let parsed = u.as_url();
        let path = parsed.path().to_ascii_lowercase();
        parsed
            .host_str()
            .is_some_and(|h| PAGE_HOSTS.contains(&h.to_ascii_lowercase().as_str()))
            && (path.starts_with("/login")
                || path.starts_with("/signin")
                || path.starts_with("/join"))
    })
}

fn server_error(status: u16) -> ExtractError {
    ExtractError::Core(SavorError::network(
        "GIPHY_SERVER_ERROR",
        format!("O Giphy respondeu com erro de servidor (HTTP {status})"),
    ))
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let wait = retry_after.and_then(sanitize_retry_after);
    let message = match wait {
        Some(w) => format!("O Giphy limitou os pedidos (HTTP 429). Tente de novo depois de {w}"),
        None => "O Giphy limitou os pedidos (HTTP 429). Tente de novo mais tarde".to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("GIPHY_RATE_LIMITED", message))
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

// ============================================================================
// Utilidades
// ============================================================================

/// Cookie do arquivo Netscape para a página (só `giphy.com`/`www.giphy.com`).
fn page_cookie(ctx: &ExtractContext<'_>, url: &str) -> Option<String> {
    let on_page_host = CanonicalUrl::parse(url).is_ok_and(|u| {
        u.as_url()
            .host_str()
            .is_some_and(|h| PAGE_HOSTS.contains(&h.to_ascii_lowercase().as_str()))
    });
    if !on_page_host {
        return None;
    }
    ctx.cookies
        .cookie_header_for_url(url)
        .filter(|c| !c.trim().is_empty())
}

/// Id de item do Giphy: letras e dígitos (medido: 13 a 18; aceito de 6 a 40).
fn is_giphy_id(s: &str) -> bool {
    (6..=40).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

fn valid_id(id: &str) -> Result<&str, ExtractError> {
    if is_giphy_id(id) {
        Ok(id)
    } else {
        Err(ExtractError::UnsupportedUrl(
            "Id do Giphy inválido".to_string(),
        ))
    }
}

/// `titulo-do-gif-<id>` → `<id>` (o Giphy aceita a página só com o id, medido).
fn id_from_slug(segment: &str) -> Option<String> {
    let id = segment.rsplit('-').next()?;
    is_giphy_id(id).then(|| id.to_string())
}

fn is_short_code(s: &str) -> bool {
    (4..=16).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

fn is_username(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// `media.giphy.com`, `media0`..`media9.giphy.com` e `i.giphy.com`.
fn is_cdn_host(host: &str) -> bool {
    let Some(sub) = host.strip_suffix(".giphy.com") else {
        return false;
    };
    sub == "i"
        || sub
            .strip_prefix("media")
            .is_some_and(|n| n.is_empty() || (n.len() == 1 && n.as_bytes()[0].is_ascii_digit()))
}

/// Id do item num endereço do CDN: `/media/[v1.<rastreio>/]<id>/<arquivo>`, `/<id>.<ext>`,
/// `/<id>`.
fn cdn_item_id(segments: &[&str]) -> Option<String> {
    let first = *segments.first()?;
    let id = if first.eq_ignore_ascii_case("media") {
        let mut rest = segments.get(1..)?.iter().copied();
        let mut candidate = rest.next()?;
        if candidate.starts_with("v1.") {
            candidate = rest.next()?;
        }
        if rest.count() > 1 {
            return None;
        }
        candidate
    } else if segments.len() == 1 {
        first.split_once('.').map_or(first, |(stem, _)| stem)
    } else {
        return None;
    };
    is_giphy_id(id).then(|| id.to_string())
}

/// Endereço HTTPS no CDN do Giphy (o único aceito como mídia).
fn cdn_url(raw: &str) -> Option<MediaUrl> {
    let url = MediaUrl::parse(raw.trim()).ok()?;
    let parsed = CanonicalUrl::parse(url.as_str()).ok()?;
    (parsed.as_url().scheme() == "https"
        && parsed
            .as_url()
            .host_str()
            .is_some_and(|h| is_cdn_host(&h.to_ascii_lowercase())))
    .then_some(url)
}

/// Extensão do último segmento do caminho, em minúsculas.
fn url_ext(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last = path.rsplit('/').next()?;
    let (_, ext) = last.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    ((2..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric())).then_some(ext)
}

fn canonical(raw: &str) -> Result<CanonicalUrl, ExtractError> {
    CanonicalUrl::parse(raw)
        .map_err(|e| ExtractError::ExtractionFailed(format!("URL do Giphy inválida: {e}")))
}

/// Número que o Giphy manda como número ou como texto (`"480"`); `"$NaN"` e afins viram `None`.
fn u64_of(v: Option<&Value>) -> Option<u64> {
    match v? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
    .filter(|n| *n > 0)
}

fn u32_of(v: Option<&Value>) -> Option<u32> {
    u64_of(v).and_then(|n| u32::try_from(n).ok())
}

fn resolution_of(width: Option<u32>, height: Option<u32>) -> Option<Resolution> {
    match (width, height) {
        (Some(w), Some(h)) => Some(Resolution::new(w, h)),
        _ => None,
    }
}

fn clean_text(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= MAX_TITLE_CHARS {
        return collapsed;
    }
    collapsed
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}
