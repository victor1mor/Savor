#![deny(unsafe_code)]

//! Extrator de posts públicos de canais públicos do Telegram (`telegram_publico`).
//!
//! **Sem conta, sem a API do Telegram (MTProto), sem bot e sem chave.** O yt-dlp 2026.11.23
//! (`yt_dlp/extractor/telegram.py`, `TelegramEmbedIE`) abre a página de prévia ("embed") que o
//! próprio Telegram serve a qualquer visitante, `https://t.me/<canal>/<id>?embed=1`, e lê o
//! `<video src>` de cada vídeo. O Savor faz o mesmo, com `User-Agent: Savor/1.0`, e também lê as
//! fotos. Medido em 02/12/2026, a partir do Brasil, sem cookie:
//!
//! - **Página embed:** sempre HTTP 200. O post fica em `<div class="tgme_widget_message ...
//!   data-post="<canal>/<id>">`; texto em `tgme_widget_message_text`; nome do canal em
//!   `tgme_widget_message_owner_name`; data em `<time datetime=...>`.
//! - **Vídeo:** `<a class="tgme_widget_message_video_player">` com `<video src="https://cdn4.
//!   telesco.pe/file/<nome>.mp4?token=...">` (MP4 H.264 + AAC, o mesmo arquivo do yt-dlp, SHA-256
//!   igual). Fora de álbum, o estilo `width:<L>px;padding-top:<P>%` dá a resolução do arquivo
//!   (medido: 848x480, 1920x1920 e 1920x1500 batem com o `ffprobe`).
//! - **Foto:** `<a class="tgme_widget_message_photo_wrap" style="...background-image:url('...jpg')">`.
//!   É o maior tamanho que a versão web oferece (medido: no máximo 800 px no lado maior; a mesma
//!   foto na prévia do canal `t.me/s/` tem o mesmo tamanho e o `og:image` é menor). O original do
//!   app não aparece em nenhuma página pública.
//! - **Álbum:** `tgme_widget_message_grouped_wrap` com cada item (`grouped_media_wrap`, foto ou
//!   vídeo) apontando para `t.me/<canal>/<id do item>?single`, na ordem do post. Qualquer id do
//!   álbum devolve o álbum inteiro; com `single=1` vem só aquele item (igual ao `?single` do
//!   yt-dlp).
//! - **Limite da versão web:** vídeo grande vem sem `<video src>` e com o aviso "Media is too big"
//!   (medido: `durov/239`, `europa_press/19376`). O Savor não contorna: o item fica de fora com
//!   aviso e, se nada sobrar, sai erro código 6. Post sem mídia que a web mostre ("Please open
//!   Telegram to view this post") também é código 6.
//! - **Erros** (todos com HTTP 200, o motivo em `tgme_widget_message_error`): "Post not found" e
//!   "Channel with username @x not found" → não encontrado, código 6. Texto com "private",
//!   "restricted" ou "can't be displayed" → código 4.
//!
//! Recusados com código 2 ("ainda não suportado"), sem acessar a rede: canal inteiro (`t.me/<canal>`,
//! `t.me/s/<canal>`), usuário e bot (mesma forma), link de convite (`t.me/+...`, `joinchat`),
//! mensagem de tópico (`t.me/<grupo>/<tópico>/<id>`) e as outras rotas do `t.me` (`addstickers`,
//! `share`, `proxy`...). Post de canal privado (`t.me/c/<id>/<msg>`) → código 4, sem rede.
//! Mensagem de grupo público (medido: o embed mostra `tgme_widget_message_author_name` "in" o
//! grupo) → código 2 depois de abrir a página. Figurinha, mensagem de voz, vídeo redondo,
//! documento, enquete e local → código 2 quando o post só tiver isso.
//!
//! **Cookies:** o `t.me` não tem login na página embed (medido: com cookies inventados a página
//! volta igual, sem nenhum sinal de sessão). Com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no
//! pedido da página em `t.me`; nunca para o CDN (`*.telesco.pe`), nunca em
//! `MediaFormat.http_headers`. Se o Telegram recusar (HTTP 401/403): UMA nova tentativa SEM
//! cookies; se abrir, o recurso sai com o aviso `cookies_expired_warning`; se não, código 4.
//!
//! O Telegram não usa DRM na versão web. Marca de DRM na mídia → `DrmProtected` (código 5).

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

use crate::facebook::decode_html_entities;

/// Hosts aceitos (`<nome>.t.me` também é reconhecido, para ser recusado).
const SUPPORTED_HOSTS: [&str; 4] = ["t.me", "www.t.me", "telegram.me", "www.telegram.me"];
const WEB_HOST: &str = "t.me";
/// Domínios do CDN de mídia (medido: `cdn1.telesco.pe`, `cdn4.telesco.pe`).
const CDN_DOMAINS: [&str; 2] = ["telesco.pe", "cdn-telegram.org"];

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
/// Um álbum do Telegram tem no máximo 10 itens; acima disto a página mudou.
const MAX_ITEMS: usize = 20;
const MAX_TITLE_CHARS: usize = 100;
const MAX_TEXT_CHARS: usize = 5000;

/// Primeiros segmentos do `t.me` que não são canal.
const RESERVED_ROUTES: [&str; 22] = [
    "addemoji",
    "addlist",
    "addstickers",
    "addtheme",
    "auth",
    "bg",
    "boost",
    "confirmphone",
    "contact",
    "giftcode",
    "invoice",
    "iv",
    "login",
    "m",
    "nft",
    "proxy",
    "setlanguage",
    "share",
    "socks",
    "stickers",
    "username",
    "web",
];

/// Classes de mídia que o Savor ainda não baixa do Telegram (código 2 quando o post só tem isso).
const UNSUPPORTED_MEDIA: [(&str, &str); 7] = [
    ("tgme_widget_message_sticker_wrap", "figurinha"),
    ("tgme_widget_message_voice_player", "mensagem de voz"),
    ("tgme_widget_message_roundvideo_player", "vídeo redondo"),
    ("tgme_widget_message_document_wrap", "documento"),
    ("tgme_widget_message_poll", "enquete"),
    ("tgme_widget_message_location_wrap", "local"),
    ("tgme_widget_message_audio_player", "áudio"),
];

/// Marcas de DRM (nunca medidas no Telegram; ver doc do módulo).
const DRM_MARKERS: [&str; 6] = [
    "data-drm",
    "drm_protected",
    "widevine",
    "fairplay",
    "playready",
    "encrypted-media",
];

/// Chave em `extra_metadata`: os cookies foram recusados e o post abriu sem eles.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "o Telegram recusou os cookies (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "o Telegram recusou os cookies (sessão vencida ou inválida) e o post não abre sem login";

/// Rotas do Telegram reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelegramUrlType {
    /// Post de canal: `t.me/<canal>/<id>` (ou `t.me/s/<canal>/<id>`, `telegram.me/...`).
    Post {
        /// Nome público do canal, como veio no endereço.
        channel: String,
        /// Número do post.
        id: String,
        /// `?single`: só aquele item do álbum.
        single: bool,
    },
    /// Rota recusada com código 2 ("ainda não suportado"), com a mensagem.
    Unsupported(String),
    /// Rota que só abre com conta (canal privado `t.me/c/...`), código 4.
    Private(String),
}

/// Extrator de posts públicos do Telegram.
#[derive(Debug, Clone)]
pub struct TelegramPublicoExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for TelegramPublicoExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl TelegramPublicoExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("telegram_publico")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor = ExtractorDescriptor::new(
            extractor_id,
            "Telegram-publico Extractor",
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
                "Telegram-publico Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Diz se o host é do Telegram (`t.me`, `telegram.me` ou `<nome>.t.me`).
    pub fn is_supported_host(host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        SUPPORTED_HOSTS.contains(&host.as_str()) || host.ends_with(".t.me")
    }

    /// Classifica uma URL do Telegram. Não acessa a rede.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<TelegramUrlType> {
        let parsed = url.as_url();
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        let host = parsed.host_str()?.to_ascii_lowercase();
        if !SUPPORTED_HOSTS.contains(&host.as_str()) {
            return host.ends_with(".t.me").then(|| {
                TelegramUrlType::Unsupported(
                    "Página de canal, usuário ou bot do Telegram ainda não suportada; use o link de um post (t.me/<canal>/<número>)"
                        .to_string(),
                )
            });
        }
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        let single = parsed.query_pairs().any(|(k, _)| k == "single");
        let first = segments
            .first()
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if first.starts_with('+') || first == "joinchat" {
            return Some(TelegramUrlType::Unsupported(
                "Link de convite do Telegram ainda não suportado (abre grupo ou canal, não um post público)"
                    .to_string(),
            ));
        }
        if first == "c" {
            return Some(TelegramUrlType::Private(
                "Este é um post de canal privado (t.me/c/...): só abre no app, com uma conta que participe do canal. O Savor não usa conta do Telegram"
                    .to_string(),
            ));
        }
        // `t.me/s/<canal>/...` é a prévia do canal: o mesmo post sem o `s`.
        let rest = if first == "s" {
            segments.get(1..).unwrap_or_default()
        } else {
            segments.as_slice()
        };
        match rest {
            [channel, id] if is_channel_name(channel) && is_post_id(id) => {
                Some(TelegramUrlType::Post {
                    channel: (*channel).to_string(),
                    id: (*id).to_string(),
                    single,
                })
            }
            [channel] if is_channel_name(channel) => Some(TelegramUrlType::Unsupported(
                "Canal inteiro, usuário ou bot do Telegram ainda não suportado; use o link de um post (t.me/<canal>/<número>)"
                    .to_string(),
            )),
            [channel, topic, id]
                if first != "s"
                    && is_channel_name(channel)
                    && is_post_id(topic)
                    && is_post_id(id) =>
            {
                Some(TelegramUrlType::Unsupported(
                    "Mensagem de tópico de grupo do Telegram ainda não suportada".to_string(),
                ))
            }
            _ => Some(unsupported_route()),
        }
    }

    /// Página embed pública de um post (o que o yt-dlp pede).
    pub fn embed_url(channel: &str, id: &str, single: bool) -> String {
        let mut url = format!("https://{WEB_HOST}/{channel}/{id}?embed=1");
        if single {
            url.push_str("&single=1");
        }
        url
    }

    /// Lê a página embed (já baixada) e monta o recurso. Não acessa a rede.
    pub fn parse_embed_page(
        &self,
        html: &str,
        channel: &str,
        id: &str,
        single: bool,
    ) -> Result<ResolvedResource, ExtractError> {
        if let Some(message) = widget_error(html) {
            return Err(error_from_widget(&message));
        }
        let Some(start) = html.find("<div class=\"tgme_widget_message ") else {
            return Err(ExtractError::ExtractionFailed(
                "A página do Telegram não trouxe o post (o site pode ter mudado)".to_string(),
            ));
        };
        let requested_id = id;
        let message = html.get(start..).unwrap_or_default();
        let region = message
            .find("tgme_widget_message_footer")
            .and_then(|end| message.get(..end))
            .unwrap_or(message);
        let open_tag = region.get(..region.find('>').unwrap_or(0)).unwrap_or("");
        let (channel, id) = attr_value(open_tag, "data-post")
            .and_then(|p| {
                let (c, i) = p.split_once('/')?;
                (is_channel_name(c) && is_post_id(i)).then(|| (c.to_string(), i.to_string()))
            })
            .unwrap_or_else(|| (channel.to_string(), id.to_string()));
        // Com `single`, vale o item pedido (o `data-post` pode ser o primeiro do álbum).
        let id = if single { requested_id.to_string() } else { id };

        if region.contains("class=\"tgme_widget_message_author_name\"") {
            return Err(ExtractError::UnsupportedUrl(
                "Mensagem de grupo do Telegram ainda não suportada (o Savor baixa posts de canais públicos)"
                    .to_string(),
            ));
        }

        let mut items = Vec::new();
        let mut skipped: Vec<Value> = Vec::new();
        for element in media_elements(region) {
            if DRM_MARKERS
                .iter()
                .any(|m| element.raw.to_ascii_lowercase().contains(m))
            {
                return Err(ExtractError::DrmProtected(
                    "A mídia deste post do Telegram tem proteção DRM; o Savor não contorna DRM"
                        .to_string(),
                ));
            }
            match read_item(&element) {
                Ok(item) => items.push(item),
                Err(reason) => skipped.push(serde_json::json!({
                    "post": element.href_id,
                    "reason": reason,
                })),
            }
        }
        if single && items.len() > 1 {
            let only: Vec<Item> = items
                .iter()
                .filter(|i| i.post_id.as_deref() == Some(requested_id))
                .cloned()
                .collect();
            if !only.is_empty() {
                items = only;
            }
        }
        if items.len() > MAX_ITEMS {
            return Err(ExtractError::ExtractionFailed(format!(
                "O post do Telegram tem {} itens, acima do limite de {MAX_ITEMS} (o site pode ter mudado)",
                items.len()
            )));
        }
        let unsupported: Vec<&str> = UNSUPPORTED_MEDIA
            .iter()
            .filter(|(class, _)| region.contains(&format!("class=\"{class}")))
            .map(|(_, name)| *name)
            .collect();
        if items.is_empty() {
            if let Some(first) = skipped.first() {
                return Err(ExtractError::ExtractionFailed(format!(
                    "O Telegram não entrega a mídia deste post na versão web pública ({}). Só o app, com conta, abre; o Savor não usa conta",
                    first["reason"].as_str().unwrap_or("indisponível")
                )));
            }
            if !unsupported.is_empty() {
                return Err(ExtractError::UnsupportedUrl(format!(
                    "Post do Telegram com {} ainda não suportado (o Savor baixa foto e vídeo)",
                    unsupported.join(", ")
                )));
            }
            if region.contains("Please open Telegram to view this post") {
                return Err(ExtractError::ExtractionFailed(
                    "Este post do Telegram não tem foto nem vídeo que a versão web mostre (a página diz: Please open Telegram to view this post)"
                        .to_string(),
                ));
            }
            return Err(ExtractError::ExtractionFailed(
                "Este post do Telegram não tem foto nem vídeo para baixar".to_string(),
            ));
        }

        let text = message_text(region);
        let owner = owner_name(region);
        let title = title_of(text.as_deref(), owner.as_deref(), &channel, &id);
        let mut extra = serde_json::json!({
            "telegram_channel": channel,
            "telegram_post_id": id,
            "channel_title": owner,
            "description": text,
            "published_at": published_at(message),
            "views": views(message),
            "items": items.len(),
            "source": "t.me embed",
        });
        if !skipped.is_empty() {
            extra["skipped_items_warning"] = Value::String(format!(
                "{} item(ns) deste post não vêm na versão web pública do Telegram (ex.: vídeo grande) e ficaram de fora",
                skipped.len()
            ));
            extra["skipped_items"] = Value::Array(skipped);
        }
        if !unsupported.is_empty() {
            extra["unsupported_media"] = serde_json::json!(unsupported);
        }

        let page_url = post_url(&channel, &id, single);
        let creator = CreatorInfo {
            name: owner.clone().unwrap_or_else(|| channel.clone()),
            id: Some(channel.clone()),
            url: CanonicalUrl::parse(&format!("https://{WEB_HOST}/{channel}")).ok(),
        };
        if items.len() == 1 {
            let item = items.remove(0);
            let content_id = format!("{channel}_{}", item.post_id.as_deref().unwrap_or(&id));
            return self
                .item_builder(&content_id, item, &canonical(&page_url)?, &title, &extra)?
                .creator(creator)
                .build();
        }
        let mut gallery = self
            .base_builder(
                &format!("{channel}_{id}"),
                &canonical(&page_url)?,
                &title,
                MediaKind::Gallery,
            )?
            .extra_metadata(extra.clone())
            .creator(creator.clone());
        for (idx, item) in items.into_iter().enumerate() {
            let child_post = item.post_id.clone();
            let content_id = match &child_post {
                Some(p) => format!("{channel}_{p}"),
                None => format!("{channel}_{id}_{}", idx + 1),
            };
            let child_url = match &child_post {
                Some(p) => post_url(&channel, p, true),
                None => page_url.clone(),
            };
            let child_title = format!("{title} [Item {}]", idx + 1);
            let child = self
                .item_builder(
                    &content_id,
                    item,
                    &canonical(&child_url)?,
                    &child_title,
                    &extra,
                )?
                .creator(creator.clone());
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
        let mut extra = post_extra.clone();
        if let Some(map) = extra.as_object_mut() {
            map.insert("item_post_id".to_string(), serde_json::json!(item.post_id));
            map.insert(
                "duration_seconds".to_string(),
                serde_json::json!(item.duration),
            );
        }
        let mut builder = self
            .base_builder(content_id, canonical_url, title, item.kind)?
            .extra_metadata(extra);
        if let Some(thumb) = item.thumbnail {
            builder = builder.add_thumbnail(thumb);
        }
        Ok(builder.add_format(item.format))
    }

    fn base_builder(
        &self,
        content_id: &str,
        canonical_url: &CanonicalUrl,
        title: &str,
        kind: MediaKind,
    ) -> Result<ResolvedResourceBuilder, ExtractError> {
        let platform_id = PlatformId::parse("telegram_publico")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(content_id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        Ok(ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical_url.clone())
            .kind(kind)
            .title(title.to_string()))
    }

    /// Um pedido à página embed, com ou sem cookie.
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
        if !is_web_url(&response.final_url) {
            return Err(PageFetchError::Other(ExtractError::ExtractionFailed(
                format!(
                    "O Telegram mandou o post para outro endereço ({}); o site pode ter mudado",
                    sanitize_url_for_tracing(&response.final_url)
                ),
            )));
        }
        match response.status_code {
            200..=299 => Ok(String::from_utf8_lossy(&response.body).into_owned()),
            401 | 403 => Err(PageFetchError::Refused),
            404 | 410 => Err(PageFetchError::Other(not_found_error(
                "a página do post não existe",
            ))),
            429 => Err(PageFetchError::Other(rate_limited_error(
                response.header("retry-after"),
            ))),
            500..=599 => Err(PageFetchError::Other(server_error(response.status_code))),
            other => Err(PageFetchError::Other(ExtractError::ExtractionFailed(
                format!("O Telegram respondeu HTTP {other} ao abrir o post"),
            ))),
        }
    }

    /// Baixa e lê o post, tratando cookies recusados (ver doc do módulo). No máximo 2 pedidos.
    async fn resolve_post(
        &self,
        ctx: &ExtractContext<'_>,
        channel: &str,
        id: &str,
        single: bool,
    ) -> Result<ResolvedResource, ExtractError> {
        let page_url = Self::embed_url(channel, id, single);
        let cookie = ctx
            .cookies
            .cookie_header_for_url(&page_url)
            .filter(|c| !c.trim().is_empty());
        let (html, rejected) = match self.fetch_once(ctx, &page_url, cookie.as_deref()).await {
            Ok(html) => (html, false),
            Err(PageFetchError::Other(err)) => return Err(err),
            Err(PageFetchError::Refused) if cookie.is_none() => return Err(login_required_error()),
            Err(PageFetchError::Refused) => match self.fetch_once(ctx, &page_url, None).await {
                Ok(html) => (html, true),
                Err(PageFetchError::Refused) => return Err(cookies_rejected_error()),
                Err(PageFetchError::Other(err)) => return Err(err),
            },
        };
        let mut resource = self.parse_embed_page(&html, channel, id, single)?;
        if rejected {
            mark_cookies_expired_warning(&mut resource);
        }
        Ok(resource)
    }
}

enum PageFetchError {
    /// O Telegram recusou (HTTP 401/403).
    Refused,
    /// Qualquer outro erro, que encerra sem nova tentativa.
    Other(ExtractError),
}

#[async_trait]
impl Extractor for TelegramPublicoExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        match Self::parse_url_type(url) {
            Some(TelegramUrlType::Post { .. }) => MatchScore::Exact(100),
            Some(_) => MatchScore::High(90),
            None => MatchScore::None,
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        match Self::parse_url_type(&url) {
            Some(TelegramUrlType::Post {
                channel,
                id,
                single,
            }) => self.resolve_post(&ctx, &channel, &id, single).await,
            Some(TelegramUrlType::Unsupported(msg)) => Err(ExtractError::UnsupportedUrl(msg)),
            Some(TelegramUrlType::Private(msg)) => Err(ExtractError::AuthenticationRequired(msg)),
            None => Err(ExtractError::UnsupportedUrl(format!(
                "URL do Telegram ainda não suportada: {}",
                sanitize_url_for_tracing(url.as_str())
            ))),
        }
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Ok(RefreshedMedia::new(request.media_url))
    }
}

// ============================================================================
// Leitura da página embed
// ============================================================================

#[derive(Debug, Clone)]
struct Item {
    /// Número do post do item (do `href`), quando a página diz.
    post_id: Option<String>,
    kind: MediaKind,
    format: MediaFormat,
    thumbnail: Option<Thumbnail>,
    duration: Option<u64>,
}

/// Um `<a class="tgme_widget_message_photo_wrap|video_player ...">...</a>` da página.
struct MediaElement<'a> {
    video: bool,
    open_tag: &'a str,
    body: &'a str,
    raw: &'a str,
    href_id: Option<String>,
}

/// Fotos e vídeos do post, na ordem da página.
fn media_elements(region: &str) -> Vec<MediaElement<'_>> {
    const PHOTO: &str = "<a class=\"tgme_widget_message_photo_wrap";
    const VIDEO: &str = "<a class=\"tgme_widget_message_video_player";
    let mut out = Vec::new();
    let mut offset = 0;
    while let Some(rest) = region.get(offset..) {
        let photo = rest.find(PHOTO);
        let video = rest.find(VIDEO);
        let (pos, is_video) = match (photo, video) {
            (Some(p), Some(v)) if v < p => (v, true),
            (Some(p), _) => (p, false),
            (None, Some(v)) => (v, true),
            (None, None) => break,
        };
        let Some(element) = rest.get(pos..) else {
            break;
        };
        let tag_end = element.find('>').unwrap_or(element.len());
        let close = element.find("</a>").unwrap_or(element.len());
        let open_tag = element.get(..tag_end).unwrap_or_default();
        let body = element.get(tag_end.min(close)..close).unwrap_or_default();
        let raw = element.get(..close).unwrap_or_default();
        out.push(MediaElement {
            video: is_video,
            open_tag,
            body,
            raw,
            href_id: attr_value(open_tag, "href").and_then(|h| href_post_id(&h)),
        });
        offset += pos + close.max(1);
    }
    out
}

/// Lê um elemento de mídia. `Err` traz o motivo para o item ficar de fora.
fn read_item(element: &MediaElement<'_>) -> Result<Item, String> {
    let grouped = element.open_tag.contains("grouped_media_wrap");
    if element.video {
        let src = attr_value(element.body, "src")
            .filter(|_| element.body.contains("<video"))
            .map(|s| decode_html_entities(&s));
        let Some(src) = src else {
            let label = not_supported_label(element.body)
                .unwrap_or_else(|| "vídeo sem arquivo na página".to_string());
            return Err(label);
        };
        let url = cdn_url(&src).ok_or("endereço do vídeo fora do CDN do Telegram")?;
        let ext = url_ext(&src).unwrap_or_else(|| "mp4".to_string());
        let resolution = if grouped {
            None
        } else {
            style_after(element.body, "tgme_widget_message_video_wrap").and_then(|s| size_of(&s))
        };
        let mut format = MediaFormat::new("mp4", &ext, MediaKind::Video, Protocol::Direct);
        format.url = Some(url);
        format.resolution = resolution;
        format.quality_label = Some(match resolution {
            Some(r) => format!("{}p", r.height.min(r.width)),
            None => "web".to_string(),
        });
        format.quality_score = 100;
        let thumbnail = style_after(element.body, "tgme_widget_message_video_thumb")
            .and_then(|s| background_url(&s))
            .and_then(|u| cdn_url(&u))
            .map(|url| Thumbnail {
                url,
                resolution: None,
                id: Some("thumb".to_string()),
            });
        return Ok(Item {
            post_id: element.href_id.clone(),
            kind: MediaKind::Video,
            format,
            thumbnail,
            duration: duration_of(element.body),
        });
    }
    let style = attr_value(element.open_tag, "style").unwrap_or_default();
    let src = background_url(&style).ok_or("foto sem endereço na página")?;
    let url = cdn_url(&src).ok_or("endereço da foto fora do CDN do Telegram")?;
    let ext = url_ext(&src).unwrap_or_else(|| "jpg".to_string());
    let resolution = if grouped {
        None
    } else {
        let width = px_of(&style, "width:");
        let ratio = style_after(element.body, "tgme_widget_message_photo")
            .and_then(|s| percent_of(&s, "padding-top:"));
        match (width, ratio) {
            (Some(w), Some(p)) => Some(Resolution {
                width: w,
                height: (f64::from(w) * p / 100.0).round() as u32,
            }),
            _ => None,
        }
    };
    let mut format = MediaFormat::new("photo", &ext, MediaKind::Image, Protocol::Direct);
    format.url = Some(url);
    format.resolution = resolution;
    format.quality_label = Some(match resolution {
        Some(r) => format!("{}x{}", r.width, r.height),
        None => "web".to_string(),
    });
    format.quality_score = 100;
    Ok(Item {
        post_id: element.href_id.clone(),
        kind: MediaKind::Image,
        format,
        thumbnail: None,
        duration: None,
    })
}

/// Texto de `tgme_widget_message_error`, quando a página é de erro.
fn widget_error(html: &str) -> Option<String> {
    let pos = html.find("class=\"tgme_widget_message_error\"")?;
    let rest = html.get(pos..)?;
    let start = rest.find('>')? + 1;
    let end = rest.find("</div>")?;
    Some(clean_text(&strip_tags(rest.get(start..end)?)))
}

fn error_from_widget(message: &str) -> ExtractError {
    let lower = message.to_ascii_lowercase();
    let shown: String = message.chars().take(200).collect();
    if lower.contains("private")
        || lower.contains("restricted")
        || lower.contains("can't be displayed")
        || lower.contains("cannot be displayed")
    {
        return ExtractError::AuthenticationRequired(format!(
            "O Telegram não mostra este post sem conta (a página diz: {shown}). O Savor não usa conta do Telegram"
        ));
    }
    if lower.contains("not found") {
        return not_found_error(&format!("a página diz: {shown}"));
    }
    ExtractError::ExtractionFailed(format!(
        "O Telegram não abriu o post (a página diz: {shown})"
    ))
}

/// Texto do post (`tgme_widget_message_text`), com `<br>` virando quebra de linha.
fn message_text(region: &str) -> Option<String> {
    let pos = region.find("class=\"tgme_widget_message_text")?;
    let rest = region.get(pos..)?;
    let start = rest.find('>')? + 1;
    let inner = rest.get(start..)?;
    // O texto pode ter `<div>` dentro (medido: álbum com o texto em dois `div` aninhados).
    let mut depth = 1usize;
    let mut idx = 0;
    while depth > 0 {
        let tail = inner.get(idx..)?;
        let open = tail.find("<div");
        let close = tail.find("</div>")?;
        match open {
            Some(o) if o < close => {
                depth += 1;
                idx += o + 4;
            }
            _ => {
                depth -= 1;
                idx += close + if depth == 0 { 0 } else { 6 };
            }
        }
    }
    let raw = inner
        .get(..idx)?
        .replace("<br/>", "\n")
        .replace("<br>", "\n");
    let text: String = strip_tags(&raw)
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .chars()
        .take(MAX_TEXT_CHARS)
        .collect();
    (!text.is_empty()).then_some(text)
}

fn owner_name(region: &str) -> Option<String> {
    let pos = region.find("class=\"tgme_widget_message_owner_name\"")?;
    let rest = region.get(pos..)?;
    let start = rest.find('>')? + 1;
    let end = rest.find("</a>")?;
    let name = clean_text(&strip_tags(rest.get(start..end)?));
    (!name.is_empty()).then_some(name)
}

fn published_at(region: &str) -> Option<String> {
    let pos = region.find("<time datetime=\"")?;
    let rest = region.get(pos + "<time datetime=\"".len()..)?;
    let value = rest.get(..rest.find('"')?)?;
    (value.len() <= 40
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ':' | '+' | '.')))
    .then(|| value.to_string())
}

fn views(region: &str) -> Option<String> {
    let pos = region.find("class=\"tgme_widget_message_views\">")?;
    let rest = region.get(pos + "class=\"tgme_widget_message_views\">".len()..)?;
    let value = rest.get(..rest.find('<')?)?.trim();
    (!value.is_empty() && value.len() <= 16).then(|| value.to_string())
}

fn title_of(text: Option<&str>, owner: Option<&str>, channel: &str, id: &str) -> String {
    if let Some(t) = text {
        let one_line = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if !one_line.is_empty() {
            return one_line
                .chars()
                .take(MAX_TITLE_CHARS)
                .collect::<String>()
                .trim_end()
                .to_string();
        }
    }
    format!("{} {id}", owner.unwrap_or(channel))
}

/// Texto do aviso `message_media_not_supported_label` (ex.: "Media is too big").
fn not_supported_label(body: &str) -> Option<String> {
    let pos = body.find("message_media_not_supported_label\">")?;
    let rest = body.get(pos + "message_media_not_supported_label\">".len()..)?;
    let text = clean_text(rest.get(..rest.find('<')?)?);
    (!text.is_empty()).then(|| text.chars().take(120).collect())
}

/// `style` do primeiro elemento com a classe dada.
fn style_after(body: &str, class: &str) -> Option<String> {
    let pos = body.find(&format!("class=\"{class}"))?;
    let rest = body.get(pos..)?;
    let tag = rest.get(..rest.find('>')?)?;
    attr_value(tag, "style")
}

/// `width:1920px;padding-top:56.25%` → 1920x1080.
fn size_of(style: &str) -> Option<Resolution> {
    let width = px_of(style, "width:")?;
    let ratio = percent_of(style, "padding-top:")?;
    Some(Resolution {
        width,
        height: (f64::from(width) * ratio / 100.0).round() as u32,
    })
}

fn px_of(style: &str, key: &str) -> Option<u32> {
    let pos = style.find(key)?;
    let rest = style.get(pos + key.len()..)?;
    let value = rest.get(..rest.find("px")?)?.trim();
    value
        .parse::<u32>()
        .ok()
        .filter(|w| (1..=10_000).contains(w))
}

fn percent_of(style: &str, key: &str) -> Option<f64> {
    let pos = style.find(key)?;
    let rest = style.get(pos + key.len()..)?;
    let value = rest.get(..rest.find('%')?)?.trim();
    value
        .parse::<f64>()
        .ok()
        .filter(|p| p.is_finite() && *p > 0.0 && *p <= 1000.0)
}

/// `background-image:url('...')`.
fn background_url(style: &str) -> Option<String> {
    let pos = style.find("background-image:url(")?;
    let rest = style.get(pos + "background-image:url(".len()..)?;
    let rest = rest.trim_start_matches(['\'', '"']);
    let end = rest.find(['\'', '"', ')'])?;
    Some(decode_html_entities(rest.get(..end)?))
}

/// `1:01` → 61 segundos; `1:02:03` → 3723.
fn duration_of(body: &str) -> Option<u64> {
    let pos = body.find("message_video_duration")?;
    let rest = body.get(pos..)?;
    let start = rest.find('>')? + 1;
    let raw = rest
        .get(start..start + rest.get(start..)?.find('<')?)?
        .trim();
    let parts: Vec<u64> = raw
        .split(':')
        .map(|p| p.parse::<u64>().ok())
        .collect::<Option<_>>()?;
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    Some(parts.iter().fold(0, |acc, p| acc * 60 + p))
}

/// Número do post num `href` do `t.me` (`https://t.me/durov/285?single` → `285`).
fn href_post_id(href: &str) -> Option<String> {
    let url = CanonicalUrl::parse(&decode_html_entities(href)).ok()?;
    match TelegramPublicoExtractor::parse_url_type(&url)? {
        TelegramUrlType::Post { id, .. } => Some(id),
        _ => None,
    }
}

/// Endereço HTTPS do CDN do Telegram.
fn cdn_url(raw: &str) -> Option<MediaUrl> {
    let url = CanonicalUrl::parse(raw).ok()?;
    let host = url.as_url().host_str()?.to_ascii_lowercase();
    let ok = url.as_url().scheme() == "https"
        && CDN_DOMAINS
            .iter()
            .any(|d| host == *d || host.ends_with(&format!(".{d}")));
    if !ok {
        return None;
    }
    MediaUrl::parse(raw).ok()
}

fn url_ext(raw: &str) -> Option<String> {
    let url = CanonicalUrl::parse(raw).ok()?;
    let last = url.as_url().path().rsplit('/').next()?.to_string();
    let (_, ext) = last.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    ((1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric())).then_some(ext)
}

fn is_web_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        u.as_url()
            .host_str()
            .is_some_and(|h| SUPPORTED_HOSTS.contains(&h.to_ascii_lowercase().as_str()))
    })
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
            if let Some(value) = after.strip_prefix("=\"") {
                let close = value.find('"')?;
                return value.get(..close).map(str::to_string);
            }
        }
        rest = after;
    }
    None
}

fn strip_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for c in raw.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode_html_entities(&out)
}

fn clean_text(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Nome público: começa com letra; letras, dígitos e `_`; 4 a 32 caracteres.
fn is_channel_name(s: &str) -> bool {
    (4..=32).contains(&s.len())
        && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !RESERVED_ROUTES.contains(&s.to_ascii_lowercase().as_str())
}

fn is_post_id(s: &str) -> bool {
    (1..=12).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit()) && s != "0"
}

fn post_url(channel: &str, id: &str, single: bool) -> String {
    if single {
        format!("https://{WEB_HOST}/{channel}/{id}?single")
    } else {
        format!("https://{WEB_HOST}/{channel}/{id}")
    }
}

fn canonical(raw: &str) -> Result<CanonicalUrl, ExtractError> {
    CanonicalUrl::parse(raw)
        .map_err(|e| ExtractError::ExtractionFailed(format!("URL do Telegram inválida: {e}")))
}

// ============================================================================
// Erros
// ============================================================================

fn unsupported_route() -> TelegramUrlType {
    TelegramUrlType::Unsupported(
        "Rota do Telegram ainda não suportada; use o link de um post de canal público (t.me/<canal>/<número>)"
            .to_string(),
    )
}

fn not_found_error(reason: &str) -> ExtractError {
    ExtractError::ExtractionFailed(format!(
        "Post do Telegram não encontrado (apagado ou inexistente): {reason}"
    ))
}

fn login_required_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "O Telegram recusou abrir este post sem login (HTTP 401/403). O Savor não usa conta do Telegram"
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
        "TELEGRAM_SERVER_ERROR",
        format!("O Telegram respondeu com erro de servidor (HTTP {status})"),
    ))
}

/// HTTP 429: sem nova tentativa (o motor não fica em laço).
fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let wait = retry_after
        .and_then(sanitize_retry_after)
        .map(|w| format!("; tente de novo depois de {w}"))
        .unwrap_or_default();
    ExtractError::Core(SavorError::rate_limit(
        "TELEGRAM_RATE_LIMITED",
        format!("O Telegram limitou os pedidos (HTTP 429){wait}"),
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
