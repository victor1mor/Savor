#![deny(unsafe_code)]

//! Extrator do Tumblr: posts públicos (`www.tumblr.com/<blog>/<id>` e
//! `<blog>.tumblr.com/post/<id>`).
//!
//! **Sem a API, sem chave e sem conta.** O yt-dlp 2026.11.23 (`yt_dlp/extractor/tumblr.py`) pede
//! `http://<blog>.tumblr.com/post/<id>` com o `User-Agent` do WhatsApp e, quando consegue, lê o
//! `API_TOKEN` do app web na página de login para chamar a API (`/api/v2/blog/.../permalink`), ou
//! seja, se passa pelo cliente do site. O Savor NÃO faz isso. Medido em 01/12/2026, a partir do
//! Brasil, com `User-Agent: Savor/1.0` e sem cookie:
//!
//! - `<blog>.tumblr.com/post/<id>` responde **403** com um desafio anti-robô ("Checking your
//!   browser", prova de trabalho em JavaScript). O Savor não resolve o desafio e não pede essa
//!   página: lê o mesmo post no endereço canônico que o próprio Tumblr declara
//!   (`canonicalUrl`/`og:url`): `https://www.tumblr.com/<blog>/<id>`. O juiz `yt-dlp 2026.11.23`
//!   falha hoje no Tumblr exatamente por isso (HTTP 403).
//! - `www.tumblr.com/<blog>/<id>` responde **200** (às vezes `301` para o endereço com o título),
//!   com o estado da página em `<script type="application/json" id="___INITIAL_STATE___">`: o post
//!   no formato NPF em `PeeprRoute.initialTimeline.objects[0]` (`content`, `trail`, `layout`), e
//!   `isLoggedIn`. Post inexistente: **200** com `PeeprRoute.postPermalinkIsMissing = true`. Blog
//!   inexistente: **404**. Blog só para quem tem conta: `302` para `/login_required/<blog>`.
//!
//! Mídia lida do NPF, na ordem em que o post é mostrado (primeiro o `trail` — o post original e os
//! reblogs anteriores —, depois o conteúdo do próprio post; dentro de cada parte, a ordem do
//! `layout` `rows` quando houver):
//!
//! - **imagem:** a maior variante listada em `media[]` (maior área; empate → a marcada com
//!   `hasOriginalDimensions`). O CDN entrega `.pnj` como JPEG e `.gifv` como GIF quando o pedido
//!   aceita `*/*` (medido); a extensão do formato segue o que o CDN entrega.
//! - **vídeo do próprio Tumblr** (`provider` `tumblr`): `media.url` (a melhor que a página
//!   oferece; ex.: `_720.mp4`, `s720/...mov`). O `url` do bloco também é listado, abaixo. A largura
//!   e a altura do NPF são as do envio, não as do arquivo (medido: NPF `1920x1080` para um arquivo
//!   `1280x720`); a altura sai do nome (`_720.mp4`, `/s720/`) e a largura é proporcional.
//! - **vídeo de outro site** (YouTube etc.): NÃO é baixado por aqui; fica listado em
//!   `extra_metadata.external_embeds`. Se o post só tiver isso, sai erro código 2 com o endereço
//!   do outro site, para ser baixado pelo extrator certo.
//!
//! Recusados com código 2 ("ainda não suportado"), sem acessar a rede: blog inteiro, tag, busca,
//! painel, explorar e qualquer outra rota que não seja um post.
//!
//! **Conteúdo sensível/adulto e login:** post marcado como sensível (`isNsfw`, rótulo da comunidade,
//! `classification` diferente de `clean`, blog adulto ou com senha) sem sessão aberta → código 4,
//! sem contorno. Ida para `/login`, `/login_required` ou `/safe-mode` → código 4.
//!
//! **Cookies:** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido da página em
//! `www.tumblr.com`; nunca para o CDN (`*.media.tumblr.com`) e nunca em `MediaFormat.http_headers`.
//! Medido: com cookies inventados a página pública volta igual e diz `isLoggedIn: false`; nesse
//! caso o recurso sai com o aviso `cookies_expired_warning`. Recusa explícita (401/403 ou ida
//! para o login) com cookies → UMA nova tentativa sem cookies (aviso se abrir, código 4 se não).
//!
//! O Tumblr não usa DRM; marca de DRM nos dados → `DrmProtected` (código 5).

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
use savor_domain::value_objects::Resolution;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};

/// Hosts do site (os blogs `<nome>.tumblr.com` também são aceitos, ver `blog_from_host`).
const SUPPORTED_HOSTS: [&str; 2] = ["tumblr.com", "www.tumblr.com"];
const WEB_HOST: &str = "www.tumblr.com";
/// Sufixo dos hosts do CDN de mídia (`64.media.tumblr.com`, `va.media.tumblr.com`...).
const MEDIA_HOST_SUFFIX: &str = ".media.tumblr.com";

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
const STATE_MARKER: &str = "id=\"___INITIAL_STATE___\"";
/// Marca do desafio anti-robô do Tumblr (medido na página `<blog>.tumblr.com/post/<id>`).
const CHALLENGE_MARKER: &str = "/__challenge/";
/// Limite do JSON de estado (a página real tem ~120 KB; a de um blog, ~1,7 MB).
const MAX_STATE_BYTES: usize = 8 * 1024 * 1024;
/// Limite de itens por post.
const MAX_ITEMS: usize = 500;
const MAX_TITLE_CHARS: usize = 200;

/// Subdomínios de `tumblr.com` que não são blogs.
const NON_BLOG_SUBDOMAINS: [&str; 14] = [
    "www", "api", "assets", "embed", "help", "media", "static", "secure", "safe", "a", "vt", "vtt",
    "ve", "px",
];

/// Primeiro segmento em `www.tumblr.com/<x>` que é página do site, não nome de blog.
const RESERVED_SEGMENTS: [&str; 30] = [
    "tagged",
    "search",
    "dashboard",
    "explore",
    "likes",
    "following",
    "followers",
    "inbox",
    "messages",
    "settings",
    "login",
    "login_required",
    "register",
    "logout",
    "blog",
    "communities",
    "new",
    "activity",
    "tags",
    "timeline",
    "recommended",
    "safe-mode",
    "privacy",
    "policy",
    "about",
    "help",
    "apps",
    "video",
    "oembed",
    "reblog",
];

/// Chave em `extra_metadata`: os cookies do Tumblr não abriram sessão e o post abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do Tumblr foram recusados ou não abriram sessão (vencidos ou inválidos); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "o Tumblr recusou os cookies (sessão vencida ou inválida) e o post não abre sem login; exporte de novo o cookies.txt de uma conta do Tumblr";

/// Rotas do Tumblr reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TumblrUrlType {
    /// Post: `www.tumblr.com/<blog>/<id>` ou `<blog>.tumblr.com/post/<id>`.
    Post {
        /// Nome do blog, em minúsculas.
        blog: String,
        /// Id numérico do post.
        id: String,
    },
    /// Blog inteiro, tag, busca, painel ou outra lista — recusada por enquanto.
    Unsupported(String),
}

/// Extrator do Tumblr.
#[derive(Debug, Clone)]
pub struct TumblrExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for TumblrExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl TumblrExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("tumblr")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "Tumblr Extractor", "1.0.0", supported_hosts);
        Ok(Self { descriptor })
    }

    /// Cria o extrator (descritor vazio se algo der errado, sem pânico).
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Tumblr Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Diz se o host é uma página do Tumblr (site ou blog). O CDN de mídia não conta.
    pub fn is_supported_host(host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        SUPPORTED_HOSTS.contains(&host.as_str()) || blog_from_host(&host).is_some()
    }

    /// Classifica uma URL do Tumblr.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<TumblrUrlType> {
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

        if let Some(blog) = blog_from_host(&host) {
            return Some(match (seg(0), seg(1)) {
                (Some("post"), Some(id)) if is_post_id(id) => TumblrUrlType::Post {
                    blog,
                    id: id.to_string(),
                },
                _ => unsupported_list(),
            });
        }
        if !SUPPORTED_HOSTS.contains(&host.as_str()) {
            return None;
        }
        let Some(first) = seg(0) else {
            return Some(unsupported_list());
        };
        let first = first.to_ascii_lowercase();
        if RESERVED_SEGMENTS.contains(&first.as_str()) || !is_blog_name(&first) {
            return Some(unsupported_list());
        }
        Some(match seg(1) {
            Some(id) if is_post_id(id) => TumblrUrlType::Post {
                blog: first,
                id: id.to_string(),
            },
            _ => unsupported_list(),
        })
    }

    /// Página pública do post (o endereço canônico que o Tumblr declara).
    pub fn post_page_url(blog: &str, id: &str) -> String {
        format!("https://{WEB_HOST}/{blog}/{id}")
    }

    /// Lê a página pública de um post (já baixada). Não acessa a rede.
    pub fn parse_post_page(
        &self,
        html: &str,
        blog: &str,
        id: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        if !is_blog_name(blog) || !is_post_id(id) {
            return Err(ExtractError::UnsupportedUrl(
                "Endereço de post do Tumblr inválido".to_string(),
            ));
        }
        if is_challenge_page(html) {
            return Err(challenge_error());
        }
        let state = parse_initial_state(html).ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "A página do Tumblr veio sem os dados do post (o site pode ter mudado)".to_string(),
            )
        })?;
        let route = state.get("PeeprRoute").unwrap_or(&Value::Null);
        if route.get("postPermalinkIsMissing").and_then(Value::as_bool) == Some(true) {
            return Err(not_found_error());
        }
        let objects = route
            .pointer("/initialTimeline/objects")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if objects.is_empty() {
            return Err(not_found_error());
        }
        let post = objects
            .iter()
            .find(|o| {
                o.get("objectType").and_then(Value::as_str) == Some("post")
                    && post_id_of(o).as_deref() == Some(id)
            })
            .ok_or_else(|| {
                ExtractError::ExtractionFailed(
                    "A página do Tumblr trouxe outro post (o site pode ter mudado)".to_string(),
                )
            })?;
        if contains_drm_marker(post, 0) {
            return Err(drm_error());
        }
        let logged_in = state_logged_in(&state) == Some(true);
        if !logged_in && is_sensitive(post) {
            return Err(sensitive_error());
        }

        let post_blog = post
            .get("blogName")
            .and_then(Value::as_str)
            .filter(|b| is_blog_name(b))
            .unwrap_or(blog)
            .to_string();
        let mut items = Vec::new();
        let mut external = Vec::new();
        let mut skipped = Vec::new();
        let trail = post
            .get("trail")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        for entry in trail {
            let author = entry
                .pointer("/blog/name")
                .and_then(Value::as_str)
                .filter(|b| is_blog_name(b))
                .map(str::to_string);
            collect_blocks(
                entry,
                author.as_deref(),
                &mut items,
                &mut external,
                &mut skipped,
            )?;
        }
        collect_blocks(
            post,
            Some(&post_blog),
            &mut items,
            &mut external,
            &mut skipped,
        )?;
        if items.len() > MAX_ITEMS {
            return Err(too_many_items_error(items.len()));
        }
        let mut seen = HashSet::new();
        items.retain(|item| seen.insert(item.key.clone()));

        if items.is_empty() {
            return Err(match external.first() {
                Some(embed) => external_only_error(embed),
                None => no_media_error(),
            });
        }

        let title = post
            .get("summary")
            .and_then(Value::as_str)
            .map(clean_text)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("Tumblr {id}"));
        let tags: Vec<&str> = post
            .get("tags")
            .and_then(Value::as_array)
            .map(|t| t.iter().filter_map(Value::as_str).take(100).collect())
            .unwrap_or_default();
        let trail_blogs: Vec<&str> = trail
            .iter()
            .filter_map(|e| e.pointer("/blog/name").and_then(Value::as_str))
            .filter(|b| is_blog_name(b))
            .collect();
        let mut extra = serde_json::json!({
            "tumblr_id": id,
            "blog": post_blog,
            "timestamp": post.get("timestamp").and_then(Value::as_i64),
            "tags": tags,
            "note_count": post.get("noteCount").and_then(Value::as_u64),
            "like_count": post.get("likeCount").and_then(Value::as_u64),
            "reblog_count": post.get("reblogCount").and_then(Value::as_u64),
            "is_reblog": !trail.is_empty(),
            "trail_blogs": trail_blogs,
            "items": items.len(),
        });
        if !external.is_empty() {
            extra["external_embeds"] = Value::Array(
                external
                    .iter()
                    .map(|e| serde_json::json!({ "provider": e.provider, "url": e.url }))
                    .collect(),
            );
            extra["external_embeds_warning"] = Value::String(format!(
                "{} vídeo(s) deste post estão em outro site e não foram baixados pelo Tumblr; use o endereço de cada um",
                external.len()
            ));
        }
        if !skipped.is_empty() {
            extra["skipped_blocks"] = serde_json::json!(skipped);
        }

        let canonical_url = canonical(&Self::post_page_url(&post_blog, id))?;
        let creator = creator(&post_blog);
        if items.len() == 1 {
            let item = items.remove(0);
            let mut builder = self.item_builder(id, item, &canonical_url, &title, &extra)?;
            builder = builder.creator(creator);
            return builder.build();
        }
        let mut gallery = self
            .base_builder(id, &canonical_url, &title, MediaKind::Gallery)?
            .extra_metadata(extra.clone())
            .creator(creator);
        for (idx, item) in items.into_iter().enumerate() {
            let child_id = format!("{id}_{}", idx + 1);
            let child_title = format!("{title} [Item {}]", idx + 1);
            let child = self.item_builder(&child_id, item, &canonical_url, &child_title, &extra)?;
            gallery = gallery.add_child(child.build()?);
        }
        gallery.build()
    }

    fn item_builder(
        &self,
        content_id: &str,
        item: Item,
        canonical_url: &CanonicalUrl,
        title: &str,
        post_extra: &Value,
    ) -> Result<ResolvedResourceBuilder, ExtractError> {
        let mut extra = serde_json::json!({
            "tumblr_id": post_extra.get("tumblr_id"),
            "blog": post_extra.get("blog"),
            "timestamp": post_extra.get("timestamp"),
            "author_blog": item.author,
        });
        for key in [
            "tags",
            "note_count",
            "like_count",
            "reblog_count",
            "is_reblog",
            "trail_blogs",
            "external_embeds",
            "external_embeds_warning",
            "skipped_blocks",
        ] {
            if let Some(value) = post_extra.get(key) {
                extra[key] = value.clone();
            }
        }
        let mut builder = self
            .base_builder(content_id, canonical_url, title, item.kind)?
            .extra_metadata(extra);
        if let Some(name) = item.author.as_deref() {
            builder = builder.creator(creator(name));
        }
        if let Some(thumb) = item.thumbnail {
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
        let platform_id = PlatformId::parse("tumblr")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(content_id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        Ok(ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical_url.clone())
            .kind(kind)
            .title(title.to_string()))
    }

    /// Um pedido à página do post, com ou sem cookie.
    async fn fetch_once(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
        cookie: Option<&str>,
    ) -> Result<String, PageFetchError> {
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
        let body = String::from_utf8_lossy(&response.body).into_owned();
        if is_challenge_page(&body) {
            return Err(PageFetchError::Other(challenge_error()));
        }
        match response.status_code {
            200..=299 => Ok(body),
            401 | 403 => Err(PageFetchError::Refused),
            404 | 410 => Err(PageFetchError::Other(not_found_error())),
            429 => Err(PageFetchError::Other(rate_limited_error(
                response.header("retry-after"),
            ))),
            500..=599 => Err(PageFetchError::Other(server_error(response.status_code))),
            other => Err(PageFetchError::Other(ExtractError::ExtractionFailed(
                format!("O Tumblr respondeu HTTP {other} ao abrir o post"),
            ))),
        }
    }

    /// Baixa e lê o post, tratando cookies recusados (ver doc do módulo). No máximo 2 pedidos.
    async fn resolve_post(
        &self,
        ctx: &ExtractContext<'_>,
        blog: &str,
        id: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        let page_url = Self::post_page_url(blog, id);
        let cookie = ctx
            .cookies
            .cookie_header_for_url(&page_url)
            .filter(|c| !c.trim().is_empty());
        match self.fetch_once(ctx, &page_url, cookie.as_deref()).await {
            Ok(html) => {
                let ignored = cookie.is_some() && page_is_logged_in(&html) == Some(false);
                let mut resource = self.parse_post_page(&html, blog, id)?;
                if ignored {
                    mark_cookies_expired_warning(&mut resource);
                }
                Ok(resource)
            }
            Err(PageFetchError::Other(err)) => Err(err),
            Err(PageFetchError::Refused) if cookie.is_none() => Err(login_required_error()),
            Err(PageFetchError::Refused) => match self.fetch_once(ctx, &page_url, None).await {
                Ok(html) => {
                    let mut resource = self.parse_post_page(&html, blog, id)?;
                    mark_cookies_expired_warning(&mut resource);
                    Ok(resource)
                }
                Err(PageFetchError::Refused) => Err(cookies_rejected_error()),
                Err(PageFetchError::Other(err)) => Err(err),
            },
        }
    }
}

enum PageFetchError {
    /// O Tumblr recusou (HTTP 401/403 ou ida para o login).
    Refused,
    /// Qualquer outro erro, que encerra sem nova tentativa.
    Other(ExtractError),
}

#[async_trait]
impl Extractor for TumblrExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        match Self::parse_url_type(url) {
            Some(TumblrUrlType::Post { .. }) => MatchScore::Exact(100),
            Some(TumblrUrlType::Unsupported(_)) => MatchScore::High(90),
            None => MatchScore::None,
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        match Self::parse_url_type(&url) {
            Some(TumblrUrlType::Post { blog, id }) => self.resolve_post(&ctx, &blog, &id).await,
            Some(TumblrUrlType::Unsupported(msg)) => Err(ExtractError::UnsupportedUrl(msg)),
            None => Err(ExtractError::UnsupportedUrl(format!(
                "URL do Tumblr ainda não suportada: {}",
                sanitize_url_for_tracing(url.as_str())
            ))),
        }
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
// Blocos do post (NPF)
// ============================================================================

struct Item {
    /// Chave para tirar repetidos (o endereço do melhor formato).
    key: String,
    kind: MediaKind,
    author: Option<String>,
    thumbnail: Option<Thumbnail>,
    formats: Vec<MediaFormat>,
}

struct ExternalEmbed {
    provider: String,
    url: Option<String>,
}

/// Lê os blocos de uma parte do post (`content` + `layout`), na ordem em que são mostrados.
fn collect_blocks(
    part: &Value,
    author: Option<&str>,
    items: &mut Vec<Item>,
    external: &mut Vec<ExternalEmbed>,
    skipped: &mut Vec<String>,
) -> Result<(), ExtractError> {
    let blocks = part
        .get("content")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for idx in display_order(part.get("layout"), blocks.len()) {
        let Some(block) = blocks.get(idx) else {
            continue;
        };
        if items.len() > MAX_ITEMS {
            return Err(too_many_items_error(items.len()));
        }
        match block.get("type").and_then(Value::as_str) {
            Some("image") => {
                if let Some(item) = image_item(block, author) {
                    items.push(item);
                } else {
                    skipped.push("image".to_string());
                }
            }
            Some("video") => {
                let provider = block
                    .get("provider")
                    .and_then(Value::as_str)
                    .unwrap_or("tumblr");
                if provider == "tumblr" {
                    if let Some(item) = tumblr_video_item(block, author) {
                        items.push(item);
                    } else {
                        skipped.push("video".to_string());
                    }
                } else {
                    external.push(ExternalEmbed {
                        provider: clean_provider(provider),
                        url: block
                            .get("url")
                            .and_then(Value::as_str)
                            .and_then(public_https_url),
                    });
                }
            }
            Some("audio") => skipped.push("audio".to_string()),
            _ => {}
        }
    }
    Ok(())
}

/// Ordem de exibição: as linhas do `layout` `rows`; blocos que nenhuma linha cita vêm depois, na
/// ordem do `content`. Sem `layout`, a ordem do `content`.
fn display_order(layout: Option<&Value>, len: usize) -> Vec<usize> {
    let mut order = Vec::with_capacity(len);
    let mut used = HashSet::new();
    let rows = layout
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|l| l.get("type").and_then(Value::as_str) == Some("rows"))
        .filter_map(|l| l.get("display").and_then(Value::as_array))
        .flatten();
    for row in rows {
        let blocks = row
            .get("blocks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        for b in blocks {
            if let Some(i) = b.as_u64().and_then(|n| usize::try_from(n).ok()) {
                if i < len && used.insert(i) {
                    order.push(i);
                }
            }
        }
    }
    order.extend((0..len).filter(|i| !used.contains(i)));
    order
}

/// Imagem: a maior variante de `media[]` no CDN do Tumblr.
fn image_item(block: &Value, author: Option<&str>) -> Option<Item> {
    let media = block.get("media").and_then(Value::as_array)?;
    let best = media
        .iter()
        .filter_map(|m| {
            let url = m.get("url").and_then(Value::as_str).and_then(cdn_url)?;
            let w = u32_of(m.get("width"))?;
            let h = u32_of(m.get("height"))?;
            let original = m.get("hasOriginalDimensions").and_then(Value::as_bool) == Some(true);
            Some((url, w, h, original, m))
        })
        .max_by_key(|(_, w, h, original, _)| (u64::from(*w) * u64::from(*h), *original))?;
    let (url, w, h, _, raw) = best;
    let declared = raw.get("type").and_then(Value::as_str).unwrap_or_default();
    let ext = image_ext(url.as_str(), declared);
    let resolution = Some(Resolution::new(w, h));
    let mut fmt = MediaFormat::new("original", &ext, MediaKind::Image, Protocol::Direct);
    fmt.url = Some(url.clone());
    fmt.resolution = resolution;
    fmt.quality_label = Some(label(
        if ext == "gif" { "GIF" } else { "imagem" },
        resolution,
    ));
    fmt.quality_score = 20;
    Some(Item {
        key: url.as_str().to_string(),
        kind: MediaKind::Image,
        author: author.map(str::to_string),
        thumbnail: None,
        formats: vec![fmt],
    })
}

/// Vídeo hospedado no próprio Tumblr: `media.url` (a melhor) e o `url` do bloco (se diferente).
fn tumblr_video_item(block: &Value, author: Option<&str>) -> Option<Item> {
    let media = block.get("media");
    let main = media
        .and_then(|m| m.get("url"))
        .and_then(Value::as_str)
        .and_then(cdn_url);
    let alt = block.get("url").and_then(Value::as_str).and_then(cdn_url);
    let declared_w = u32_of(media.and_then(|m| m.get("width")));
    let declared_h = u32_of(media.and_then(|m| m.get("height")));
    let mut formats = Vec::new();
    let mut key = None;
    for (idx, url) in [main, alt].into_iter().flatten().enumerate() {
        if formats
            .iter()
            .any(|f: &MediaFormat| f.url.as_ref() == Some(&url))
        {
            continue;
        }
        key.get_or_insert_with(|| url.as_str().to_string());
        let resolution = video_resolution(url.as_str(), declared_w, declared_h, idx == 0);
        let format_id = if idx == 0 { "mp4" } else { "mp4-alt" };
        let mut fmt = MediaFormat::new(format_id, "mp4", MediaKind::Video, Protocol::Direct);
        fmt.url = Some(url);
        fmt.resolution = resolution;
        fmt.quality_label = Some(label("MP4", resolution));
        fmt.quality_score = if idx == 0 { 20 } else { 10 };
        formats.push(fmt);
    }
    let thumbnail = block
        .get("poster")
        .and_then(Value::as_array)
        .and_then(|p| {
            p.iter()
                .filter_map(|x| {
                    let url = x.get("url").and_then(Value::as_str).and_then(cdn_url)?;
                    let area = u64::from(u32_of(x.get("width")).unwrap_or(0))
                        * u64::from(u32_of(x.get("height")).unwrap_or(0));
                    Some((url, area))
                })
                .max_by_key(|(_, area)| *area)
        })
        .map(|(url, _)| Thumbnail {
            url,
            resolution: None,
            id: Some("poster".to_string()),
        });
    Some(Item {
        key: key?,
        kind: MediaKind::Video,
        author: author.map(str::to_string),
        thumbnail,
        formats,
    })
}

/// Resolução real do vídeo: a altura vem do nome (`_720.mp4`, `/s720/`), a largura é
/// proporcional à do envio. Sem altura no nome, só o formato principal usa as medidas do NPF.
fn video_resolution(
    url: &str,
    declared_w: Option<u32>,
    declared_h: Option<u32>,
    main: bool,
) -> Option<Resolution> {
    match (height_from_name(url), declared_w, declared_h) {
        (Some(h), Some(w0), Some(h0)) if h0 > 0 => {
            let w = (u64::from(w0) * u64::from(h)).div_ceil(u64::from(h0));
            let w = u32::try_from(w).ok()?;
            Some(Resolution::new(w + (w % 2), h))
        }
        (None, Some(w), Some(h)) if main => Some(Resolution::new(w, h)),
        _ => None,
    }
}

/// `..._720.mp4` → 720; `/s720/` → 720.
fn height_from_name(url: &str) -> Option<u32> {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last = path.rsplit('/').next()?;
    let stem = last.rsplit_once('.').map_or(last, |(s, _)| s);
    if let Some((_, h)) = stem.rsplit_once('_') {
        if let Some(n) = parse_height(h) {
            return Some(n);
        }
    }
    path.split('/')
        .filter_map(|s| s.strip_prefix('s'))
        .find_map(parse_height)
}

fn parse_height(s: &str) -> Option<u32> {
    (s.len() <= 4 && !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .then(|| s.parse::<u32>().ok())
        .flatten()
        .filter(|n| (144..=4320).contains(n))
}

/// Extensão do arquivo que o CDN entrega (medido: `.pnj` → JPEG, `.gifv` → GIF).
fn image_ext(url: &str, declared: &str) -> String {
    match url_ext(url).as_deref() {
        Some("pnj") | Some("jpeg") => "jpg".to_string(),
        Some("gifv") => "gif".to_string(),
        Some(ext) => ext.to_string(),
        None => match declared {
            "image/png" => "png".to_string(),
            "image/gif" => "gif".to_string(),
            _ => "jpg".to_string(),
        },
    }
}

fn label(base: &str, resolution: Option<Resolution>) -> String {
    match resolution {
        Some(r) => format!("{base} {}x{}", r.width, r.height),
        None => base.to_string(),
    }
}

fn creator(blog: &str) -> CreatorInfo {
    CreatorInfo {
        name: blog.to_string(),
        id: None,
        url: CanonicalUrl::parse(&format!("https://{WEB_HOST}/{blog}")).ok(),
    }
}

fn post_id_of(post: &Value) -> Option<String> {
    post.get("idString")
        .and_then(Value::as_str)
        .or_else(|| post.get("id").and_then(Value::as_str))
        .map(str::to_string)
        .or_else(|| {
            post.get("id")
                .and_then(Value::as_u64)
                .map(|n| n.to_string())
        })
}

/// Post marcado como sensível/adulto (medido: posts comuns têm `classification: "clean"`,
/// `isNsfw: false` e `communityLabels.hasCommunityLabel: false`).
fn is_sensitive(post: &Value) -> bool {
    let flag = |v: Option<&Value>| v.and_then(Value::as_bool) == Some(true);
    let classified = post
        .get("classification")
        .and_then(Value::as_str)
        .is_some_and(|c| !c.is_empty() && !c.eq_ignore_ascii_case("clean"));
    let blog_flagged = |blog: Option<&Value>| {
        flag(blog.and_then(|b| b.get("isAdult")))
            || flag(blog.and_then(|b| b.get("isPasswordProtected")))
    };
    let trail_flagged = post
        .get("trail")
        .and_then(Value::as_array)
        .is_some_and(|t| t.iter().any(|e| blog_flagged(e.get("blog"))));
    flag(post.get("isNsfw"))
        || flag(post.pointer("/communityLabels/hasCommunityLabel"))
        || classified
        || blog_flagged(post.get("blog"))
        || trail_flagged
}

/// Procura marcas de DRM (o Tumblr real não usa; defesa contra mudança do site).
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

/// `<script type="application/json" id="___INITIAL_STATE___">{...}</script>`.
pub fn parse_initial_state(html: &str) -> Option<Value> {
    let marker = html.find(STATE_MARKER)?;
    let after = html.get(marker..)?;
    let start = after.find('>')? + 1;
    let rest = after.get(start..)?;
    let end = rest.find("</script>")?;
    if end > MAX_STATE_BYTES {
        return None;
    }
    let value: Value = serde_json::from_str(rest.get(..end)?.trim()).ok()?;
    value.is_object().then_some(value)
}

fn state_logged_in(state: &Value) -> Option<bool> {
    match state.get("isLoggedIn") {
        Some(Value::Bool(b)) => Some(*b),
        Some(obj) => obj.get("isLoggedIn").and_then(Value::as_bool),
        None => None,
    }
}

/// A página diz se há sessão aberta (`isLoggedIn`); `None` se não disser.
pub fn page_is_logged_in(html: &str) -> Option<bool> {
    parse_initial_state(html).and_then(|s| state_logged_in(&s))
}

fn is_challenge_page(html: &str) -> bool {
    let head = html.get(..html.len().min(4096)).unwrap_or(html);
    head.contains(CHALLENGE_MARKER)
}

// ============================================================================
// Erros
// ============================================================================

fn unsupported_list() -> TumblrUrlType {
    TumblrUrlType::Unsupported(
        "Blog inteiro, tag, busca e painel do Tumblr ainda não suportados; use o endereço de um post (www.tumblr.com/<blog>/<id>)"
            .to_string(),
    )
}

fn no_media_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Este post do Tumblr não tem imagem nem vídeo para baixar".to_string(),
    )
}

fn external_only_error(embed: &ExternalEmbed) -> ExtractError {
    let target = embed
        .url
        .as_deref()
        .map(|u| format!(": {u}"))
        .unwrap_or_default();
    ExtractError::UnsupportedUrl(format!(
        "O vídeo deste post do Tumblr está em outro site ({}) e ainda não é baixado pelo Tumblr; use o endereço original{target}",
        embed.provider
    ))
}

fn not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Post do Tumblr não encontrado (apagado, blog inexistente ou endereço errado)".to_string(),
    )
}

fn too_many_items_error(n: usize) -> ExtractError {
    ExtractError::ExtractionFailed(format!(
        "O post do Tumblr tem {n} itens, acima do limite de {MAX_ITEMS}"
    ))
}

fn drm_error() -> ExtractError {
    ExtractError::DrmProtected("Post do Tumblr marcado como protegido por DRM".to_string())
}

fn sensitive_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "Este post do Tumblr está marcado como sensível/adulto e só abre com login. Use --cookies com um arquivo Netscape de uma conta do Tumblr"
            .to_string(),
    )
}

fn login_required_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "O Tumblr exige login para abrir este post (blog só para quem tem conta). Use --cookies com um arquivo Netscape de uma conta do Tumblr"
            .to_string(),
    )
}

fn cookies_rejected_error() -> ExtractError {
    ExtractError::AuthenticationRequired(COOKIES_EXPIRED_ERROR_MSG.to_string())
}

fn challenge_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "O Tumblr respondeu com um desafio anti-robô; o Savor não resolve desafios. Tente mais tarde"
            .to_string(),
    )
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

/// Ida para o login, o "só com conta" ou o modo seguro do Tumblr.
fn is_login_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        let parsed = u.as_url();
        let path = parsed.path().to_ascii_lowercase();
        parsed
            .host_str()
            .is_some_and(|h| SUPPORTED_HOSTS.contains(&h.to_ascii_lowercase().as_str()))
            && (path.starts_with("/login")
                || path.starts_with("/register")
                || path.starts_with("/safe-mode"))
    })
}

fn server_error(status: u16) -> ExtractError {
    ExtractError::Core(SavorError::network(
        "TUMBLR_SERVER_ERROR",
        format!("O Tumblr respondeu com erro de servidor (HTTP {status})"),
    ))
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let wait = retry_after.and_then(sanitize_retry_after);
    let message = match wait {
        Some(w) => format!("O Tumblr limitou os pedidos (HTTP 429). Tente de novo depois de {w}"),
        None => "O Tumblr limitou os pedidos (HTTP 429). Tente de novo mais tarde".to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("TUMBLR_RATE_LIMITED", message))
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

/// `<nome>.tumblr.com` → `<nome>` (só um rótulo antes de `tumblr.com`, e não um host do site).
fn blog_from_host(host: &str) -> Option<String> {
    let name = host.strip_suffix(".tumblr.com")?;
    (!name.contains('.') && !NON_BLOG_SUBDOMAINS.contains(&name) && is_blog_name(name))
        .then(|| name.to_string())
}

/// Nome de blog: 1 a 32 letras minúsculas, dígitos ou hífen.
fn is_blog_name(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

/// Id de post: só dígitos, até 20.
fn is_post_id(s: &str) -> bool {
    (1..=20).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit())
}

/// Endereço HTTPS no CDN de mídia do Tumblr (`*.media.tumblr.com`), o único aceito como mídia.
fn cdn_url(raw: &str) -> Option<MediaUrl> {
    let url = MediaUrl::parse(raw.trim()).ok()?;
    let parsed = CanonicalUrl::parse(url.as_str()).ok()?;
    (parsed.as_url().scheme() == "https"
        && parsed.as_url().host_str().is_some_and(|h| {
            let h = h.to_ascii_lowercase();
            h.ends_with(MEDIA_HOST_SUFFIX) && h.len() > MEDIA_HOST_SUFFIX.len()
        }))
    .then_some(url)
}

/// Endereço público de outro site (só HTTPS, sem credenciais), para a mensagem ao usuário.
fn public_https_url(raw: &str) -> Option<String> {
    let parsed = CanonicalUrl::parse(raw.trim()).ok()?;
    let u = parsed.as_url();
    (u.scheme() == "https" && u.username().is_empty() && u.password().is_none() && raw.len() <= 300)
        .then(|| parsed.as_str().to_string())
}

fn clean_provider(raw: &str) -> String {
    let p: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(40)
        .collect();
    if p.is_empty() {
        "outro site".to_string()
    } else {
        p
    }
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
        .map_err(|e| ExtractError::ExtractionFailed(format!("URL do Tumblr inválida: {e}")))
}

fn u32_of(v: Option<&Value>) -> Option<u32> {
    v.and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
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
