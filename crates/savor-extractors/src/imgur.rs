#![deny(unsafe_code)]

//! Extrator do Imgur (`imgur.com`, `www.imgur.com`, `m.imgur.com` e `i.imgur.com`).
//!
//! **Sem a API e sem Client-ID.** O yt-dlp 2026.11.23 usa a API `api.imgur.com/post/v1` com um
//! `client_id` fixo do Imgur (`_CLIENT_ID` no código dele), ou seja, se passa pelo cliente do
//! site. O Savor NÃO faz isso: lê só páginas públicas que o Imgur entrega a qualquer visitante,
//! com `User-Agent: Savor/1.0`, sem conta. Medido em 30/11/2026 (a partir do Brasil; o Imgur
//! bloqueia alguns países, como o Reino Unido, e aí nada disso abre):
//!
//! - **Item único** (`imgur.com/<id>`, `i.imgur.com/<id>.<ext>`, `.gifv`): a página pública traz
//!   as metatags `og:*`/`twitter:*`. Vídeo ou GIF animado: `twitter:player:stream` aponta o MP4 em
//!   `i.imgur.com`, com largura e altura (`twitter:player:width/height`); `og:video` aponta o GIF
//!   original quando o item é um GIF. Imagem: `og:image` aponta o arquivo original em
//!   `i.imgur.com` com `?fb` no fim; sem o `?fb`, o CDN entrega o original (mesmos bytes; o CDN
//!   ignora a extensão do endereço). As metatags `og:image:width/height` (600x315) são do recorte
//!   do Facebook e NÃO são usadas.
//! - **Post da galeria** (`imgur.com/gallery/<id>`, `/t/<tag>/<id>`, `/r/<sub>/<id>`): a página
//!   traz `window.postDataJSON="..."`, um texto JSON com o post inteiro (`media[]` na ordem do
//!   autor, cada item com `url` em `i.imgur.com`, tipo, tamanho, largura, altura e se tem som).
//! - **Álbum** (`imgur.com/a/<id>`): a página do álbum só traz o primeiro item. O embed público
//!   (`imgur.com/a/<id>/embed?pub=true`, o mesmo que o oEmbed oficial do Imgur manda incorporar)
//!   traz `var images = {"count":N,"images":[...]}` (JSON puro). Ele não traz o endereço de cada
//!   arquivo: o próprio JavaScript do embed monta `//i.imgur.com/<hash><ext>` para a imagem e
//!   `//i.imgur.com/<hash>.mp4` para o vídeo. O Savor usa essa mesma regra do site.
//!
//! Item ou álbum que não existe: a página `imgur.com/<id>` responde **200** com o esqueleto do
//! site, sem `og:url`, sem `canonical` e sem `<title>` (medido); o embed responde 404.
//!
//! O CDN `i.imgur.com` entrega o arquivo com `Accept: */*` e manda para a página
//! (`302 imgur.com/<id>`) quando o pedido aceita HTML; item apagado vira `302 removed.png`. O
//! extrator só devolve endereços de itens que a página confirmou.
//!
//! Recusados com código 2 ("ainda não suportado"), sem acessar a rede: perfil (`/user/<nome>`) e
//! listas de tag/tópico/subreddit (`/t/<tag>`, `/topic/<tag>`, `/r/<sub>`).
//!
//! **Cookies:** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE nos pedidos de página em
//! `imgur.com` (página do item, da galeria e do embed); nunca para `i.imgur.com` (o CDN) e nunca
//! em `MediaFormat.http_headers`. Medido em 30/11/2026: com cookies de sessão inventados, a
//! página da galeria volta idêntica, byte a byte (página pública em cache), então não há como
//! saber se o Imgur aceitou a sessão. Se o Imgur recusar explicitamente (HTTP 401/403 ou ida
//! para `/signin`): UMA nova tentativa SEM cookies; se abrir, o recurso sai com o aviso
//! `cookies_expired_warning`; se não, `AuthenticationRequired` (código 4).
//!
//! Conteúdo adulto que exige login (post `is_mature` sem mídia na página) → código 4, sem
//! contorno. O Imgur não usa DRM; marca de DRM nos dados → `DrmProtected` (código 5).

use std::collections::{HashMap, HashSet};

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

use crate::facebook::decode_html_entities;

/// Hosts do Imgur aceitos.
const SUPPORTED_HOSTS: [&str; 4] = ["imgur.com", "www.imgur.com", "m.imgur.com", "i.imgur.com"];
const CDN_HOST: &str = "i.imgur.com";

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
const POST_DATA_MARKER: &str = "window.postDataJSON=";
const ALBUM_IMAGES_MARKER: &str = "var images";
const ALBUM_TITLE_MARKER: &str = "var title";
/// Limite do texto JSON lido da página (a página real tem ~12 KB).
const MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
/// Limite de itens por álbum/post.
const MAX_ITEMS: usize = 1000;
const MAX_TITLE_CHARS: usize = 200;
/// Descrição genérica que o Imgur põe em toda página (não é a do post).
const GENERIC_DESCRIPTION: &str = "Discover the magic of the internet at Imgur";

/// Primeiro segmento do endereço que é página do site, não id de item.
const RESERVED_SEGMENTS: [&str; 34] = [
    "upload",
    "signin",
    "signup",
    "register",
    "login",
    "logout",
    "search",
    "random",
    "about",
    "rules",
    "apps",
    "privacy",
    "emerald",
    "account",
    "settings",
    "gallery",
    "removal",
    "vidgif",
    "memegen",
    "topic",
    "upgrade",
    "advertise",
    "blog",
    "store",
    "help",
    "terms",
    "inbox",
    "tags",
    "ccpa",
    "imgur",
    "hot",
    "new",
    "top",
    "user",
];

/// Extensões de arquivo aceitas em `i.imgur.com/<id>.<ext>`.
const CDN_EXTENSIONS: [&str; 9] = [
    "jpg", "jpeg", "png", "gif", "gifv", "mp4", "webm", "webp", "avif",
];

/// Chave em `extra_metadata`: os cookies do Imgur foram recusados e o item abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do Imgur foram recusados (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "o Imgur recusou os cookies (sessão vencida ou inválida) e o item não abre sem login; exporte de novo o cookies.txt de uma conta do Imgur";

/// Rotas do Imgur reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImgurUrlType {
    /// Item único (imagem, GIF ou vídeo): `imgur.com/<id>`, `i.imgur.com/<id>.<ext>`.
    Media(String),
    /// Álbum: `imgur.com/a/<id>`.
    Album(String),
    /// Post da galeria: `imgur.com/gallery/<id>`, `/t/<tag>/<id>`, `/r/<sub>/<id>`.
    Gallery(String),
    /// Perfil (`/user/<nome>`) — recusado por enquanto.
    Profile(String),
    /// Lista de uma tag, tópico ou subreddit — recusada por enquanto.
    Tag(String),
}

/// Extrator do Imgur.
#[derive(Debug, Clone)]
pub struct ImgurExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for ImgurExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl ImgurExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("imgur")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "Imgur Extractor", "1.0.0", supported_hosts);
        Ok(Self { descriptor })
    }

    /// Cria o extrator (descritor vazio se algo der errado, sem pânico).
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Imgur Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Diz se o host é do Imgur.
    pub fn is_supported_host(host: &str) -> bool {
        SUPPORTED_HOSTS.contains(&host.to_ascii_lowercase().as_str())
    }

    /// Classifica uma URL do Imgur.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<ImgurUrlType> {
        let parsed = url.as_url();
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        let host = parsed.host_str()?.to_ascii_lowercase();
        if !SUPPORTED_HOSTS.contains(&host.as_str()) {
            return None;
        }
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        let seg = |i: usize| segments.get(i).copied();

        if host == CDN_HOST {
            return match (seg(0), segments.len()) {
                (Some(file), 1) => cdn_file_id(file).map(ImgurUrlType::Media),
                _ => None,
            };
        }

        let first = seg(0)?;
        let first_lower = first.to_ascii_lowercase();
        match (first_lower.as_str(), segments.len()) {
            ("a", 2) => seg(1).and_then(id_from_slug).map(ImgurUrlType::Album),
            ("gallery", 2) => seg(1).and_then(id_from_slug).map(ImgurUrlType::Gallery),
            ("t" | "topic" | "r", 2) => seg(1)
                .filter(|t| is_tag(t))
                .map(|t| ImgurUrlType::Tag(t.to_string())),
            ("t" | "topic" | "r", 3) => seg(2).and_then(id_from_slug).map(ImgurUrlType::Gallery),
            ("user", n) if n >= 2 => seg(1)
                .filter(|u| is_tag(u))
                .map(|u| ImgurUrlType::Profile(u.to_string())),
            (_, 1) => {
                if RESERVED_SEGMENTS.contains(&first_lower.as_str()) {
                    return None;
                }
                // `imgur.com/<id>.mp4` também existe (302 para o CDN, medido).
                if let Some(id) = cdn_file_id(first) {
                    return Some(ImgurUrlType::Media(id));
                }
                id_from_slug(first).map(ImgurUrlType::Media)
            }
            _ => None,
        }
    }

    /// Página pública de um item único.
    pub fn media_page_url(id: &str) -> String {
        format!("https://imgur.com/{id}")
    }

    /// Página pública de um post da galeria.
    pub fn gallery_page_url(id: &str) -> String {
        format!("https://imgur.com/gallery/{id}")
    }

    /// Embed público de um álbum.
    pub fn album_embed_url(id: &str) -> String {
        format!("https://imgur.com/a/{id}/embed?pub=true")
    }

    /// Endereço canônico de um álbum.
    pub fn album_url(id: &str) -> String {
        format!("https://imgur.com/a/{id}")
    }

    /// Lê a página pública de um item único (já baixada). Não acessa a rede.
    pub fn parse_media_page(&self, html: &str, id: &str) -> Result<ResolvedResource, ExtractError> {
        let id = valid_id(id)?;
        let metas = collect_meta_tags(html);
        if !page_has_post(html, &metas) {
            return Err(not_found_error());
        }
        let meta = |key: &str| metas.get(key).map(String::as_str);
        let title = meta("og:title")
            .or_else(|| meta("twitter:title"))
            .map(clean_text)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("Imgur {id}"));
        let canonical_url = canonical(&Self::media_page_url(id))?;

        let video_url = [meta("twitter:player:stream"), meta("og:video")]
            .into_iter()
            .flatten()
            .filter_map(cdn_url)
            .find(|u| url_ext(u.as_str()).as_deref() == Some("mp4"));
        let gif_url = meta("og:video")
            .and_then(cdn_url)
            .filter(|u| url_ext(u.as_str()).as_deref() == Some("gif"));
        let width = meta("twitter:player:width")
            .or_else(|| meta("og:video:width"))
            .and_then(parse_u32);
        let height = meta("twitter:player:height")
            .or_else(|| meta("og:video:height"))
            .and_then(parse_u32);

        let mut formats = Vec::new();
        let kind = if let Some(url) = video_url {
            let resolution = resolution_of(width, height);
            formats.push(mp4_format(url, resolution, None, None));
            if let Some(gif) = gif_url {
                formats.push(gif_format(gif, resolution, None));
            }
            MediaKind::Video
        } else if let Some(url) = meta("og:image").and_then(cdn_url).map(strip_query_url) {
            let url = url?;
            // Sem largura/altura: as metatags de imagem são do recorte de 600x315 do Facebook.
            formats.push(image_format(url, None, None));
            MediaKind::Image
        } else {
            return Err(ExtractError::ExtractionFailed(
                "A página do Imgur não trouxe imagem nem vídeo deste item (o site pode ter mudado)"
                    .to_string(),
            ));
        };

        let mut builder = self
            .base_builder(id, &canonical_url, &title, kind)?
            .extra_metadata(serde_json::json!({ "imgur_id": id }));
        if let Some(thumb) = meta("twitter:image").and_then(thumbnail_of) {
            builder = builder.add_thumbnail(thumb);
        }
        for fmt in formats {
            builder = builder.add_format(fmt);
        }
        builder.build()
    }

    /// Lê a página de um post da galeria (já baixada). `Ok(None)` quando a página não traz o
    /// post (`window.postDataJSON` ausente). Não acessa a rede.
    pub fn parse_gallery_page(
        &self,
        html: &str,
        id: &str,
    ) -> Result<Option<ResolvedResource>, ExtractError> {
        let id = valid_id(id)?;
        let Some(post) = parse_post_data(html) else {
            return Ok(None);
        };
        if contains_drm_marker(&post, 0) {
            return Err(drm_error());
        }
        if post.get("id").and_then(Value::as_str) != Some(id) {
            return Err(ExtractError::ExtractionFailed(
                "A página do Imgur trouxe outro post (o site pode ter mudado)".to_string(),
            ));
        }
        let media = post
            .get("media")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let is_mature = post.get("is_mature").and_then(Value::as_bool) == Some(true);
        if media.is_empty() {
            return Err(if is_mature {
                mature_error()
            } else {
                no_media_error()
            });
        }
        if media.len() > MAX_ITEMS {
            return Err(too_many_items_error(media.len()));
        }
        let post_title = post
            .get("title")
            .and_then(Value::as_str)
            .map(clean_text)
            .filter(|t| !t.is_empty());
        let mut items = Vec::with_capacity(media.len());
        for m in media {
            items.push(item_from_post_media(m)?);
        }
        let creator = creator_of(&post);
        let extra = serde_json::json!({
            "imgur_id": id,
            "created_at": post.get("created_at").and_then(Value::as_str),
            "description": post
                .get("description")
                .and_then(Value::as_str)
                .and_then(real_description),
            "view_count": post.get("view_count").and_then(Value::as_u64),
            "upvote_count": post.get("upvote_count").and_then(Value::as_u64),
            "comment_count": post.get("comment_count").and_then(Value::as_u64),
            "is_mature": is_mature,
            "is_album": post.get("is_album").and_then(Value::as_bool),
            "items": items.len(),
        });
        let canonical_url = canonical(&Self::gallery_page_url(id))?;
        self.build_post(id, &canonical_url, post_title, creator, extra, items)
            .map(Some)
    }

    /// Lê o embed público de um álbum (já baixado). Não acessa a rede.
    pub fn parse_album_embed(
        &self,
        html: &str,
        id: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        let id = valid_id(id)?;
        let data = parse_album_images(html).ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "O embed do álbum do Imgur veio sem a lista de itens (o site pode ter mudado)"
                    .to_string(),
            )
        })?;
        if contains_drm_marker(&data, 0) {
            return Err(drm_error());
        }
        let images = data
            .get("images")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if images.is_empty() {
            return Err(no_media_error());
        }
        if images.len() > MAX_ITEMS {
            return Err(too_many_items_error(images.len()));
        }
        let mut items = Vec::with_capacity(images.len());
        for image in images {
            items.push(item_from_album_image(image)?);
        }
        let declared = data.get("count").and_then(Value::as_u64);
        let mut extra = serde_json::json!({
            "imgur_id": id,
            "items": items.len(),
            "album_count": declared,
        });
        if declared.is_some_and(|c| c > items.len() as u64) {
            extra["album_incomplete_warning"] = Value::String(format!(
                "o embed do Imgur listou {} de {} itens do álbum",
                items.len(),
                declared.unwrap_or_default()
            ));
        }
        let title = album_embed_title(html);
        let canonical_url = canonical(&Self::album_url(id))?;
        self.build_post(id, &canonical_url, title, None, extra, items)
    }

    /// Um item vira um recurso simples; vários viram galeria, na ordem do autor.
    fn build_post(
        &self,
        id: &str,
        canonical_url: &CanonicalUrl,
        title: Option<String>,
        creator: Option<CreatorInfo>,
        extra: Value,
        mut items: Vec<Item>,
    ) -> Result<ResolvedResource, ExtractError> {
        let post_title = title.unwrap_or_else(|| format!("Imgur {id}"));
        if items.len() == 1 {
            let item = items.remove(0);
            let title = item.title.clone().unwrap_or_else(|| post_title.clone());
            let mut builder = self.item_builder(item, canonical_url, &title, &extra)?;
            if let Some(c) = creator {
                builder = builder.creator(c);
            }
            return builder.build();
        }
        let mut gallery = self
            .base_builder(id, canonical_url, &post_title, MediaKind::Gallery)?
            .extra_metadata(extra.clone());
        if let Some(c) = creator.clone() {
            gallery = gallery.creator(c);
        }
        let mut seen = HashSet::new();
        for (idx, item) in items.into_iter().enumerate() {
            if !seen.insert(item.id.clone()) {
                continue;
            }
            let title = item
                .title
                .clone()
                .unwrap_or_else(|| format!("{post_title} [Item {}]", idx + 1));
            let child_url = canonical(&Self::media_page_url(&item.id))?;
            let mut child = self.item_builder(item, &child_url, &title, &extra)?;
            if let Some(c) = creator.clone() {
                child = child.creator(c);
            }
            gallery = gallery.add_child(child.build()?);
        }
        gallery.build()
    }

    fn item_builder(
        &self,
        item: Item,
        canonical_url: &CanonicalUrl,
        title: &str,
        post_extra: &Value,
    ) -> Result<ResolvedResourceBuilder, ExtractError> {
        let mut extra = serde_json::json!({
            "imgur_id": item.id,
            "description": item.description,
            "duration": item.duration,
            "has_sound": item.has_sound,
        });
        for key in ["created_at", "album_incomplete_warning"] {
            if let Some(value) = post_extra.get(key).filter(|v| !v.is_null()) {
                extra[key] = value.clone();
            }
        }
        let mut builder = self
            .base_builder(&item.id, canonical_url, title, item.kind)?
            .extra_metadata(extra);
        if let Some(thumb) = thumbnail_of(&format!("https://{CDN_HOST}/{}h.jpg", item.id)) {
            builder = builder.add_thumbnail(thumb);
        }
        for fmt in item.formats {
            builder = builder.add_format(fmt);
        }
        Ok(builder)
    }

    fn base_builder(
        &self,
        content_id: &str,
        canonical_url: &CanonicalUrl,
        title: &str,
        kind: MediaKind,
    ) -> Result<ResolvedResourceBuilder, ExtractError> {
        let platform_id = PlatformId::parse("imgur")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(content_id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        Ok(ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical_url.clone())
            .kind(kind)
            .title(title.to_string()))
    }

    /// Um pedido a uma página do Imgur, com ou sem cookie.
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
            200..=299 => Ok(Fetched::Page(
                String::from_utf8_lossy(&response.body).into_owned(),
            )),
            401 | 403 => Err(PageFetchError::Refused),
            404 | 410 => Ok(Fetched::Missing),
            429 => Err(PageFetchError::Other(rate_limited_error(
                response.header("retry-after"),
            ))),
            500..=599 => Err(PageFetchError::Other(server_error(response.status_code))),
            other => Err(PageFetchError::Other(ExtractError::ExtractionFailed(
                format!("O Imgur respondeu HTTP {other} ao abrir a página"),
            ))),
        }
    }

    /// Baixa uma página do Imgur com os cookies do arquivo (se houver). Recusa explícita com
    /// cookies → UMA nova tentativa sem cookies e `session.rejected = true` (os próximos pedidos
    /// já vão sem cookies). No máximo 2 pedidos por página, sem laço.
    async fn fetch(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
        session: &mut CookieSession,
    ) -> Result<Fetched, ExtractError> {
        let cookie = if session.rejected {
            None
        } else {
            ctx.cookies
                .cookie_header_for_url(url)
                .filter(|c| !c.trim().is_empty())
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

    async fn resolve_media(
        &self,
        ctx: &ExtractContext<'_>,
        id: &str,
        session: &mut CookieSession,
    ) -> Result<ResolvedResource, ExtractError> {
        match self.fetch(ctx, &Self::media_page_url(id), session).await? {
            Fetched::Page(html) => self.parse_media_page(&html, id),
            Fetched::Missing => Err(not_found_error()),
        }
    }

    async fn resolve_album(
        &self,
        ctx: &ExtractContext<'_>,
        id: &str,
        session: &mut CookieSession,
    ) -> Result<Option<ResolvedResource>, ExtractError> {
        match self.fetch(ctx, &Self::album_embed_url(id), session).await? {
            Fetched::Page(html) => self.parse_album_embed(&html, id).map(Some),
            Fetched::Missing => Ok(None),
        }
    }

    /// Post da galeria → se a página não trouxer o post, o embed do álbum → se não existir,
    /// a página do item. No máximo 3 páginas, sem laço.
    async fn resolve_gallery(
        &self,
        ctx: &ExtractContext<'_>,
        id: &str,
        session: &mut CookieSession,
    ) -> Result<ResolvedResource, ExtractError> {
        if let Fetched::Page(html) = self
            .fetch(ctx, &Self::gallery_page_url(id), session)
            .await?
        {
            if let Some(resource) = self.parse_gallery_page(&html, id)? {
                return Ok(resource);
            }
        }
        if let Some(resource) = self.resolve_album(ctx, id, session).await? {
            return Ok(resource);
        }
        self.resolve_media(ctx, id, session).await
    }
}

/// Resultado de um pedido de página.
enum Fetched {
    Page(String),
    /// HTTP 404/410.
    Missing,
}

enum PageFetchError {
    /// O Imgur recusou (HTTP 401/403 ou ida para `/signin`).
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
impl Extractor for ImgurExtractor {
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
            Some(ImgurUrlType::Media(_) | ImgurUrlType::Album(_) | ImgurUrlType::Gallery(_)) => {
                MatchScore::Exact(100)
            }
            Some(_) => MatchScore::High(90),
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
                "URL do Imgur ainda não suportada: {}",
                sanitize_url_for_tracing(url.as_str())
            ))
        })?;
        let mut session = CookieSession::default();
        let mut resource = match route {
            ImgurUrlType::Media(id) => self.resolve_media(&ctx, &id, &mut session).await?,
            ImgurUrlType::Gallery(id) => self.resolve_gallery(&ctx, &id, &mut session).await?,
            ImgurUrlType::Album(id) => self
                .resolve_album(&ctx, &id, &mut session)
                .await?
                .ok_or_else(not_found_error)?,
            ImgurUrlType::Profile(_) => {
                return Err(ExtractError::UnsupportedUrl(
                    "Perfil do Imgur ainda não suportado; use o endereço de um post, álbum ou imagem"
                        .to_string(),
                ))
            }
            ImgurUrlType::Tag(_) => {
                return Err(ExtractError::UnsupportedUrl(
                    "Lista de tag, tópico ou subreddit do Imgur ainda não suportada; use o endereço de um post"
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
// Itens
// ============================================================================

struct Item {
    id: String,
    kind: MediaKind,
    title: Option<String>,
    description: Option<String>,
    duration: Option<f64>,
    has_sound: Option<bool>,
    formats: Vec<MediaFormat>,
}

/// Item de `media[]` do `postDataJSON` (o endereço do arquivo vem pronto, em `url`).
fn item_from_post_media(m: &Value) -> Result<Item, ExtractError> {
    let id = m
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| is_media_id(id))
        .ok_or_else(invalid_item_error)?
        .to_string();
    let url = m
        .get("url")
        .and_then(Value::as_str)
        .and_then(cdn_url)
        .ok_or_else(invalid_item_error)?;
    let kind_raw = m.get("type").and_then(Value::as_str).unwrap_or_default();
    let mime = m
        .get("mime_type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let meta = m.get("metadata");
    let flag = |key: &str| meta.and_then(|x| x.get(key)).and_then(Value::as_bool);
    let has_sound = flag("has_sound");
    let animated = flag("is_animated") == Some(true);
    let resolution = resolution_of(u32_of(m.get("width")), u32_of(m.get("height")));
    let size = m.get("size").and_then(Value::as_u64).filter(|n| *n > 0);
    let ext = url_ext(url.as_str());

    let mut formats = Vec::new();
    let kind = if kind_raw == "video" || mime.starts_with("video/") {
        formats.push(mp4_format(url, resolution, size, has_sound));
        MediaKind::Video
    } else if animated && ext.as_deref() == Some("gif") {
        // GIF animado: o Imgur também serve o MP4 (`twitter:player:stream` e a regra do embed).
        let mp4 =
            cdn_url(&format!("https://{CDN_HOST}/{id}.mp4")).ok_or_else(invalid_item_error)?;
        formats.push(mp4_format(mp4, resolution, None, has_sound));
        formats.push(gif_format(url, resolution, size));
        MediaKind::Video
    } else {
        formats.push(image_format(url, resolution, size));
        MediaKind::Image
    };
    let text = |key: &str| {
        meta.and_then(|x| x.get(key))
            .and_then(Value::as_str)
            .map(clean_text)
            .filter(|t| !t.is_empty())
    };
    Ok(Item {
        id,
        kind,
        title: text("title"),
        description: text("description").and_then(|d| real_description(&d)),
        duration: meta
            .and_then(|x| x.get("duration"))
            .and_then(Value::as_f64)
            .filter(|d| *d > 0.0),
        has_sound,
        formats,
    })
}

/// Item de `images[]` do embed do álbum (sem endereço: a regra é a do JavaScript do embed).
fn item_from_album_image(image: &Value) -> Result<Item, ExtractError> {
    let id = image
        .get("hash")
        .and_then(Value::as_str)
        .filter(|id| is_media_id(id))
        .ok_or_else(invalid_item_error)?
        .to_string();
    let ext = image
        .get("ext")
        .and_then(Value::as_str)
        .and_then(|e| e.strip_prefix('.'))
        .map(str::to_ascii_lowercase)
        .filter(|e| (2..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .ok_or_else(invalid_item_error)?;
    let animated = image.get("animated").and_then(Value::as_bool) == Some(true);
    let has_sound = image.get("has_sound").and_then(Value::as_bool);
    let resolution = resolution_of(u32_of(image.get("width")), u32_of(image.get("height")));
    let size = image.get("size").and_then(Value::as_u64).filter(|n| *n > 0);
    let original =
        cdn_url(&format!("https://{CDN_HOST}/{id}.{ext}")).ok_or_else(invalid_item_error)?;

    let mut formats = Vec::new();
    let kind = if ext == "mp4" {
        formats.push(mp4_format(original, resolution, size, has_sound));
        MediaKind::Video
    } else if animated {
        let mp4 =
            cdn_url(&format!("https://{CDN_HOST}/{id}.mp4")).ok_or_else(invalid_item_error)?;
        formats.push(mp4_format(mp4, resolution, None, has_sound));
        if ext == "gif" {
            formats.push(gif_format(original, resolution, size));
        }
        MediaKind::Video
    } else {
        formats.push(image_format(original, resolution, size));
        MediaKind::Image
    };
    let text = |key: &str| {
        image
            .get(key)
            .and_then(Value::as_str)
            .map(|t| clean_text(&decode_html_entities(t)))
            .filter(|t| !t.is_empty())
    };
    Ok(Item {
        id,
        kind,
        title: text("title"),
        description: text("description"),
        duration: None,
        has_sound,
        formats,
    })
}

/// MP4 do Imgur: H.264 (medido com ffprobe nos arquivos da prova). Áudio: AAC quando o item
/// tem som, `none` quando não tem, desconhecido (`None`) quando a página não diz.
fn mp4_format(
    url: MediaUrl,
    resolution: Option<Resolution>,
    size: Option<u64>,
    has_sound: Option<bool>,
) -> MediaFormat {
    let mut fmt = MediaFormat::new("mp4", "mp4", MediaKind::Video, Protocol::Direct);
    fmt.url = Some(url);
    fmt.resolution = resolution;
    fmt.byte_count = size.map(ByteCount::from_bytes);
    fmt.vcodec = Some("h264".to_string());
    fmt.acodec = has_sound.map(|s| if s { "aac" } else { "none" }.to_string());
    fmt.quality_label = Some(label("MP4", resolution));
    fmt.quality_score = 20;
    fmt
}

/// GIF original (alternativa ao MP4, que o Imgur prefere mostrar).
fn gif_format(url: MediaUrl, resolution: Option<Resolution>, size: Option<u64>) -> MediaFormat {
    let mut fmt = MediaFormat::new("gif", "gif", MediaKind::Video, Protocol::Direct);
    fmt.url = Some(url);
    fmt.resolution = resolution;
    fmt.byte_count = size.map(ByteCount::from_bytes);
    fmt.vcodec = Some("gif".to_string());
    fmt.quality_label = Some(label("GIF original", resolution));
    fmt.quality_score = 10;
    fmt
}

/// Imagem original.
fn image_format(url: MediaUrl, resolution: Option<Resolution>, size: Option<u64>) -> MediaFormat {
    let ext = url_ext(url.as_str())
        .map(|e| if e == "jpeg" { "jpg".to_string() } else { e })
        .unwrap_or_else(|| "jpg".to_string());
    let mut fmt = MediaFormat::new("original", &ext, MediaKind::Image, Protocol::Direct);
    fmt.url = Some(url);
    fmt.resolution = resolution;
    fmt.byte_count = size.map(ByteCount::from_bytes);
    fmt.quality_label = Some(label("original", resolution));
    fmt.quality_score = 20;
    fmt
}

fn label(base: &str, resolution: Option<Resolution>) -> String {
    match resolution {
        Some(r) => format!("{base} {}x{}", r.width, r.height),
        None => base.to_string(),
    }
}

fn creator_of(post: &Value) -> Option<CreatorInfo> {
    let name = post
        .pointer("/account/username")
        .and_then(Value::as_str)
        .filter(|u| is_tag(u))?;
    Some(CreatorInfo {
        name: name.to_string(),
        id: post
            .get("account_id")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .map(|n| n.to_string()),
        url: CanonicalUrl::parse(&format!("https://imgur.com/user/{name}")).ok(),
    })
}

fn real_description(raw: &str) -> Option<String> {
    let text = clean_text(raw);
    (!text.is_empty() && !text.contains(GENERIC_DESCRIPTION)).then_some(text)
}

/// Procura marcas de DRM (o Imgur real não usa; defesa contra mudança do site).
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

/// `window.postDataJSON="..."`: um texto JSON (string JS no formato JSON) com o post.
pub fn parse_post_data(html: &str) -> Option<Value> {
    let start = html.find(POST_DATA_MARKER)? + POST_DATA_MARKER.len();
    let rest = html.get(start..)?;
    let rest = rest.get(..rest.len().min(MAX_JSON_BYTES + 2))?;
    let text: String = serde_json::Deserializer::from_str(rest)
        .into_iter::<String>()
        .next()?
        .ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value.is_object().then_some(value)
}

/// `var images = {...}` do embed do álbum (JSON puro).
pub fn parse_album_images(html: &str) -> Option<Value> {
    let start = html.find(ALBUM_IMAGES_MARKER)? + ALBUM_IMAGES_MARKER.len();
    let rest = html
        .get(start..)?
        .trim_start()
        .strip_prefix('=')?
        .trim_start();
    let rest = rest.get(..rest.len().min(MAX_JSON_BYTES))?;
    let value = serde_json::Deserializer::from_str(rest)
        .into_iter::<Value>()
        .next()?
        .ok()?;
    value.get("images")?.as_array()?;
    Some(value)
}

/// Título do álbum no embed: `var title = '...';` (texto JS com entidades HTML, medido).
fn album_embed_title(html: &str) -> Option<String> {
    let mut rest = html;
    while let Some(pos) = rest.find(ALBUM_TITLE_MARKER) {
        let after = rest.get(pos + ALBUM_TITLE_MARKER.len()..)?;
        if let Some(value) = after.trim_start().strip_prefix('=').map(str::trim_start) {
            if let Some(text) = js_single_quoted(value) {
                let title = clean_text(&decode_html_entities(&text));
                if !title.is_empty() {
                    return Some(title);
                }
            }
        }
        rest = after;
    }
    None
}

/// Lê `'texto'` (aspas simples, escapes `\'` e `\\`) no começo do texto.
fn js_single_quoted(src: &str) -> Option<String> {
    let mut chars = src.strip_prefix('\'')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\'' => return Some(out),
            '\n' => return None,
            '\\' => out.push(chars.next()?),
            other => out.push(other),
        }
        if out.len() > 4 * MAX_TITLE_CHARS {
            return None;
        }
    }
    None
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

/// A página é de um item de verdade (o esqueleto do site, para item inexistente, não tem
/// `og:url`, `canonical` nem `<title>`).
fn page_has_post(html: &str, metas: &HashMap<String, String>) -> bool {
    metas.contains_key("og:url") || metas.contains_key("og:title") || html.contains("<title>")
}

// ============================================================================
// Erros
// ============================================================================

fn no_media_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Este post do Imgur não tem imagem nem vídeo para baixar".to_string(),
    )
}

fn not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Item do Imgur não encontrado (apagado, privado ou endereço errado)".to_string(),
    )
}

fn invalid_item_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Um item do Imgur veio sem id ou endereço válido (o site pode ter mudado)".to_string(),
    )
}

fn too_many_items_error(n: usize) -> ExtractError {
    ExtractError::ExtractionFailed(format!(
        "O post do Imgur tem {n} itens, acima do limite de {MAX_ITEMS}"
    ))
}

fn drm_error() -> ExtractError {
    ExtractError::DrmProtected("Item do Imgur marcado como protegido por DRM".to_string())
}

fn mature_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "Este post do Imgur é conteúdo adulto e só abre com login. Use --cookies com um arquivo Netscape de uma conta do Imgur"
            .to_string(),
    )
}

fn anonymous_refused_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "O Imgur recusou o acesso sem login a este item. Use --cookies com um arquivo Netscape de uma conta do Imgur"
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

/// Ida para a página de entrada do Imgur.
fn is_login_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        let parsed = u.as_url();
        let path = parsed.path().to_ascii_lowercase();
        parsed
            .host_str()
            .is_some_and(|h| SUPPORTED_HOSTS.contains(&h.to_ascii_lowercase().as_str()))
            && (path.starts_with("/signin")
                || path.starts_with("/login")
                || path.starts_with("/register"))
    })
}

fn server_error(status: u16) -> ExtractError {
    ExtractError::Core(SavorError::network(
        "IMGUR_SERVER_ERROR",
        format!("O Imgur respondeu com erro de servidor (HTTP {status})"),
    ))
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let wait = retry_after.and_then(sanitize_retry_after);
    let message = match wait {
        Some(w) => format!("O Imgur limitou os pedidos (HTTP 429). Tente de novo depois de {w}"),
        None => "O Imgur limitou os pedidos (HTTP 429). Tente de novo mais tarde".to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("IMGUR_RATE_LIMITED", message))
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

/// Id de item/álbum do Imgur: 5 a 7 letras ou dígitos (medido: `j6Orj`, `A61SaA1`).
fn is_media_id(s: &str) -> bool {
    (5..=7).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

fn valid_id(id: &str) -> Result<&str, ExtractError> {
    if is_media_id(id) {
        Ok(id)
    } else {
        Err(ExtractError::UnsupportedUrl(
            "Id do Imgur inválido".to_string(),
        ))
    }
}

/// `titulo-do-post-<id>` → `<id>` (o Imgur aceita o título antes do id, medido).
fn id_from_slug(segment: &str) -> Option<String> {
    let id = segment.rsplit('-').next()?;
    is_media_id(id).then(|| id.to_string())
}

/// `<id>[sufixo].<ext>` → `<id>`. O sufixo de miniatura (`s`, `b`, `t`, `m`, `l`, `h`) só é
/// retirado de nomes com 8 caracteres (id de 7 + sufixo), para não cortar ids de 5 ou 6.
fn cdn_file_id(file: &str) -> Option<String> {
    let (stem, ext) = file.rsplit_once('.')?;
    if !CDN_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) {
        return None;
    }
    if stem.len() == 8 && stem.ends_with(['s', 'b', 't', 'm', 'l', 'h']) {
        let id = stem.get(..7)?;
        return is_media_id(id).then(|| id.to_string());
    }
    is_media_id(stem).then(|| stem.to_string())
}

fn is_tag(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// Endereço HTTPS no CDN `i.imgur.com` (o único aceito como mídia).
fn cdn_url(raw: &str) -> Option<MediaUrl> {
    let url = MediaUrl::parse(raw.trim()).ok()?;
    let parsed = CanonicalUrl::parse(url.as_str()).ok()?;
    (parsed.as_url().scheme() == "https"
        && parsed
            .as_url()
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case(CDN_HOST)))
    .then_some(url)
}

/// Tira `?fb`, `?fbplay` e afins do endereço do CDN.
fn strip_query_url(url: MediaUrl) -> Result<MediaUrl, ExtractError> {
    let raw = url.as_str();
    let bare = raw.split(['?', '#']).next().unwrap_or(raw);
    MediaUrl::parse(bare).map_err(|e| ExtractError::ExtractionFailed(e.to_string()))
}

/// Extensão do último segmento do caminho, em minúsculas.
fn url_ext(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last = path.rsplit('/').next()?;
    let (_, ext) = last.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    ((2..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric())).then_some(ext)
}

fn thumbnail_of(raw: &str) -> Option<Thumbnail> {
    cdn_url(raw).map(|url| Thumbnail {
        url,
        resolution: None,
        id: Some("thumbnail".to_string()),
    })
}

fn canonical(raw: &str) -> Result<CanonicalUrl, ExtractError> {
    CanonicalUrl::parse(raw)
        .map_err(|e| ExtractError::ExtractionFailed(format!("URL do Imgur inválida: {e}")))
}

fn parse_u32(raw: &str) -> Option<u32> {
    raw.trim().parse::<u32>().ok().filter(|n| *n > 0)
}

fn u32_of(v: Option<&Value>) -> Option<u32> {
    v.and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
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
