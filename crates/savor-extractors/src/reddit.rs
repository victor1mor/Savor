#![deny(unsafe_code)]

//! Extrator do Reddit (`reddit.com`, `redd.it`).
//!
//! Lê o JSON público do post (`https://www.reddit.com/comments/<id>/.json?raw_json=1`) e devolve a
//! mídia real que o próprio Reddit hospeda:
//!
//! - vídeo do `v.redd.it` (manifesto DASH + arquivo `fallback_url`, que às vezes é a maior
//!   resolução e não está no manifesto; o áudio vem separado e o Savor junta);
//! - post que repassa outro post (crosspost): a mídia vem do post original;
//! - imagem do `i.redd.it`;
//! - galeria (`gallery_data` + `media_metadata`), na ordem do autor;
//! - post de texto com vídeos/imagens embutidos (`media_metadata`).
//!
//! Link externo (YouTube, Imgur...), feed de subreddit, perfil, link de compartilhamento `/s/` e
//! `v.redd.it/<id>` solto são recusados com mensagem clara (código 2).
//!
//! **Cookies:** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido do JSON em
//! `www.reddit.com`, nunca para `v.redd.it`, `i.redd.it` ou `preview.redd.it`, nunca em
//! `MediaFormat.http_headers`.
//!
//! **Pedido repetido (decisão do dono do projeto, 29/11/2026):** a rede do Reddit recusa com HTTP
//! 403 (página HTML "blocked") o primeiro pedido de cada conexão nova vinda de clientes como o
//! Savor; o pedido seguinte na mesma conexão passa. O Savor faz no máximo 2 pedidos ao JSON: se o
//! primeiro voltar 403 em HTML, repete uma vez (o cliente HTTP do host reaproveita a conexão).
//! Isso contorna uma proteção do site, pode parar de funcionar sem aviso e foi aprovado pelo dono
//! só para o Reddit. Sem cookies, o bloqueio que sobra vira `AuthenticationRequired` (código 4).
//!
//! **Cookie vencido (S0177):** se o Reddit recusar mesmo com cookies (403 em HTML nas duas
//! tentativas, ou ida para `/login`), o Savor faz UMA nova rodada SEM cookies. Se abrir, o recurso
//! sai com o aviso `cookies_expired_warning`; se não abrir, `AuthenticationRequired` (código 4)
//! pedindo um `cookies.txt` novo. No máximo 4 pedidos ao JSON, sem laço. Medido em 30/11/2026:
//! com `reddit_session` inventado, o Reddit devolve 403 HTML ("blocked due to a network policy").

use std::collections::{BTreeMap, HashSet};

use async_trait::async_trait;
use serde_json::Value;

use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{CreatorInfo, MediaKind, Protocol, Thumbnail};
use savor_domain::observability::sanitize_url_for_tracing;
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::{Bitrate, FrameRate, Resolution};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};
use savor_media::dash::{
    model::{DashContentType, DrmClassification},
    parser::parse_mpd,
};

const SUPPORTED_HOSTS: [&str; 11] = [
    "reddit.com",
    "www.reddit.com",
    "old.reddit.com",
    "new.reddit.com",
    "np.reddit.com",
    "m.reddit.com",
    "sh.reddit.com",
    "nm.reddit.com",
    "amp.reddit.com",
    "redd.it",
    "v.redd.it",
];

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const JSON_ACCEPT: &str = "application/json";
/// Máximo de pedidos ao JSON do post: o normal e UMA repetição (ver doc do módulo).
const MAX_JSON_ATTEMPTS: usize = 2;
/// Máximo de manifestos DASH baixados por post (galeria de vídeos embutidos).
const MAX_MANIFESTS: usize = 20;
const MAX_TITLE_CHARS: usize = 200;

/// Chave em `extra_metadata`: os cookies do Reddit foram recusados e o post abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do Reddit foram recusados (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "o Reddit recusou os cookies (sessão vencida ou inválida) e também o acesso sem login; exporte de novo o cookies.txt de uma conta do Reddit";

/// Rotas do Reddit reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedditUrlType {
    /// Post (`/r/<sub>/comments/<id>`, `/comments/<id>`, `/user/<u>/comments/<id>`,
    /// `/gallery/<id>`, `redd.it/<id>`). Guarda o id base36 do post.
    Post(String),
    /// Link de compartilhamento `/r/<sub>/s/<código>` (recusado por enquanto).
    ShareLink,
    /// Feed de subreddit (recusado por enquanto).
    Subreddit(String),
    /// Perfil de usuário (recusado por enquanto).
    UserProfile(String),
    /// `v.redd.it/<id>` solto, sem o post (recusado por enquanto).
    DirectVideo(String),
}

/// Extrator do Reddit.
#[derive(Debug, Clone)]
pub struct RedditExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for RedditExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl RedditExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("reddit")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "Reddit Extractor", "1.0.0", supported_hosts);
        Ok(Self { descriptor })
    }

    /// Cria o extrator (descritor vazio se algo der errado, sem pânico).
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Reddit Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Classifica uma URL do Reddit.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<RedditUrlType> {
        let host = url.as_url().host_str()?.to_ascii_lowercase();
        if !is_reddit_host(&host) {
            return None;
        }
        let segments: Vec<String> = url
            .as_url()
            .path_segments()
            .map(|s| {
                s.filter(|p| !p.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let seg = |i: usize| segments.get(i).map(String::as_str);

        if host == "redd.it" {
            return seg(0).and_then(valid_post_id).map(RedditUrlType::Post);
        }
        if host == "v.redd.it" {
            return seg(0)
                .filter(|s| s.chars().all(|c| c.is_ascii_alphanumeric()))
                .map(|s| RedditUrlType::DirectVideo(s.to_string()));
        }

        let first = seg(0)?.to_ascii_lowercase();
        match first.as_str() {
            "comments" | "gallery" => seg(1).and_then(valid_post_id).map(RedditUrlType::Post),
            "r" => {
                let sub = seg(1)?;
                match seg(2).map(str::to_ascii_lowercase).as_deref() {
                    Some("comments") => seg(3).and_then(valid_post_id).map(RedditUrlType::Post),
                    Some("s") => Some(RedditUrlType::ShareLink),
                    _ => Some(RedditUrlType::Subreddit(sub.to_string())),
                }
            }
            "user" | "u" => {
                let user = seg(1)?;
                match seg(2).map(str::to_ascii_lowercase).as_deref() {
                    Some("comments") => seg(3).and_then(valid_post_id).map(RedditUrlType::Post),
                    Some("s") => Some(RedditUrlType::ShareLink),
                    _ => Some(RedditUrlType::UserProfile(user.to_string())),
                }
            }
            _ => None,
        }
    }

    /// Endereço do JSON público de um post.
    pub fn post_json_url(post_id: &str) -> String {
        format!("https://www.reddit.com/comments/{post_id}/.json?raw_json=1")
    }

    /// Manifestos DASH que o parser vai precisar para este JSON (na ordem em que são usados).
    pub fn manifest_urls(json: &Value) -> Vec<String> {
        let Some(post) = post_data(json) else {
            return Vec::new();
        };
        let media_post = media_source_post(post);
        let mut urls = Vec::new();
        if let Some(rv) = reddit_video_of(media_post) {
            if let Some(u) = rv.get("dash_url").and_then(Value::as_str) {
                push_unique(&mut urls, u);
            }
        }
        for (_, entry) in ordered_media_entries(media_post) {
            if entry.get("e").and_then(Value::as_str) == Some("RedditVideo") {
                if let Some(u) = entry.get("dashUrl").and_then(Value::as_str) {
                    push_unique(&mut urls, u);
                }
            }
        }
        urls.truncate(MAX_MANIFESTS);
        urls
    }

    /// Lê o JSON de um post (já baixado) e os manifestos DASH (já baixados, pela URL exata de
    /// `manifest_urls`) e monta o recurso. Não acessa a rede.
    pub fn parse_post_listing(
        &self,
        json: &Value,
        manifests: &BTreeMap<String, String>,
    ) -> Result<ResolvedResource, ExtractError> {
        if let Some(err) = listing_error(json) {
            return Err(err);
        }
        let post = post_data(json).ok_or_else(|| {
            ExtractError::ExtractionFailed("Resposta do Reddit sem dados do post".to_string())
        })?;
        let meta = PostMeta::from_post(post)?;
        let media_post = media_source_post(post);

        if let Some(rv) = reddit_video_of(media_post) {
            let formats = video_formats(
                rv.get("dash_url").and_then(Value::as_str),
                rv.get("fallback_url").and_then(Value::as_str),
                rv.get("width").and_then(Value::as_u64),
                rv.get("height").and_then(Value::as_u64),
                rv.get("bitrate_kbps").and_then(Value::as_u64),
                manifests,
            )?;
            let duration = rv.get("duration").and_then(Value::as_f64);
            return self.build_single(
                &meta,
                &meta.post_id,
                &meta.title,
                MediaKind::Video,
                formats,
                duration,
            );
        }

        let entries = ordered_media_entries(media_post);
        if !entries.is_empty() {
            let mut children = Vec::new();
            for (media_id, entry) in &entries {
                if let Some((kind, formats)) = media_entry_formats(entry, manifests)? {
                    children.push((media_id.clone(), kind, formats));
                }
            }
            if children.is_empty() {
                return Err(ExtractError::ExtractionFailed(
                    "Nenhuma mídia válida encontrada neste post do Reddit".to_string(),
                ));
            }
            if children.len() == 1 {
                if let Some((media_id, kind, formats)) = children.pop() {
                    return self.build_single(&meta, &media_id, &meta.title, kind, formats, None);
                }
            }
            return self.build_gallery(&meta, children);
        }

        let url = media_post
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let host = host_of(url).unwrap_or_default();
        if host == "i.redd.it" {
            let formats = single_image_formats(url, media_post);
            if formats.is_empty() {
                return Err(ExtractError::ExtractionFailed(
                    "Imagem do Reddit sem endereço válido".to_string(),
                ));
            }
            return self.build_single(
                &meta,
                &meta.post_id,
                &meta.title,
                MediaKind::Image,
                formats,
                None,
            );
        }
        if host == "v.redd.it" {
            return Err(ExtractError::ExtractionFailed(
                "O vídeo deste post do Reddit ainda está sendo processado pelo site".to_string(),
            ));
        }
        let is_self = post.get("is_self").and_then(Value::as_bool) == Some(true);
        if !is_self && !host.is_empty() && !is_reddit_host(&host) && !host.ends_with(".redd.it") {
            return Err(ExtractError::UnsupportedUrl(format!(
                "Este post do Reddit aponta para um link externo ({}). Baixe o endereço original",
                sanitize_url_for_tracing(url)
            )));
        }
        Err(ExtractError::ExtractionFailed(
            "Este post do Reddit não tem vídeo nem imagem".to_string(),
        ))
    }

    fn build_single(
        &self,
        meta: &PostMeta,
        content_id: &str,
        title: &str,
        kind: MediaKind,
        formats: Vec<MediaFormat>,
        duration: Option<f64>,
    ) -> Result<ResolvedResource, ExtractError> {
        if formats.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "Nenhum formato reproduzível encontrado neste post do Reddit".to_string(),
            ));
        }
        let mut builder = self.base_builder(meta, content_id, title, kind)?;
        if let Some(secs) = duration {
            builder = builder.extra_metadata(meta.extra(Some(secs)));
        }
        for fmt in formats {
            builder = builder.add_format(fmt);
        }
        builder.build()
    }

    fn build_gallery(
        &self,
        meta: &PostMeta,
        children: Vec<(String, MediaKind, Vec<MediaFormat>)>,
    ) -> Result<ResolvedResource, ExtractError> {
        let mut builder =
            self.base_builder(meta, &meta.post_id, &meta.title, MediaKind::Gallery)?;
        for (idx, (media_id, kind, formats)) in children.into_iter().enumerate() {
            let child_title = format!("{} [Item {}]", meta.title, idx + 1);
            let mut child = self.base_builder(meta, &media_id, &child_title, kind)?;
            for fmt in formats {
                child = child.add_format(fmt);
            }
            builder = builder.add_child(child.build()?);
        }
        builder.build()
    }

    fn base_builder(
        &self,
        meta: &PostMeta,
        content_id: &str,
        title: &str,
        kind: MediaKind,
    ) -> Result<ResolvedResourceBuilder, ExtractError> {
        let platform_id = PlatformId::parse("reddit")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(content_id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(meta.canonical_url.clone())
            .kind(kind)
            .title(title.to_string())
            .extra_metadata(meta.extra(None));
        if let Some(creator) = meta.creator.clone() {
            builder = builder.creator(creator);
        }
        if let Some(thumb) = meta.thumbnail.clone() {
            builder = builder.add_thumbnail(thumb);
        }
        Ok(builder)
    }

    /// Baixa o JSON do post. Devolve também se os cookies foram recusados e o JSON só veio
    /// sem eles (aviso de cookie vencido).
    ///
    /// Com cookies: até 2 pedidos com cookie (ver "Pedido repetido" no doc do módulo). Se o
    /// Reddit ainda recusar (403 em HTML ou ida para `/login`), UMA nova rodada SEM cookies
    /// (até 2 pedidos). No máximo 4 pedidos ao JSON, sem laço.
    async fn fetch_post_json(
        &self,
        ctx: &ExtractContext<'_>,
        json_url: &str,
    ) -> Result<(Value, bool), ExtractError> {
        let cookie = ctx
            .cookies
            .cookie_header_for_url(json_url)
            .filter(|c| !c.trim().is_empty());
        match self
            .fetch_json_round(ctx, json_url, cookie.as_deref())
            .await
        {
            Ok(json) => Ok((json, false)),
            Err(JsonFetchError::Other(err)) => Err(err),
            Err(JsonFetchError::Refused) if cookie.is_none() => Err(anonymous_refused_error()),
            Err(JsonFetchError::Refused) => {
                match self.fetch_json_round(ctx, json_url, None).await {
                    Ok(json) => Ok((json, true)),
                    Err(JsonFetchError::Other(err)) => Err(err),
                    Err(JsonFetchError::Refused) => Err(cookies_rejected_error()),
                }
            }
        }
    }

    /// Uma rodada de até `MAX_JSON_ATTEMPTS` pedidos ao JSON, com ou sem cookie.
    async fn fetch_json_round(
        &self,
        ctx: &ExtractContext<'_>,
        json_url: &str,
        cookie: Option<&str>,
    ) -> Result<Value, JsonFetchError> {
        let user_agent = ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT);
        for attempt in 1..=MAX_JSON_ATTEMPTS {
            let mut request = ExtractorHttpRequest::get(json_url)
                .with_header("user-agent", user_agent)
                .with_header("accept", JSON_ACCEPT);
            if let Some(c) = cookie {
                request = request.with_header("cookie", c);
            }
            if let Some(timeout) = ctx.timeout {
                request = request.with_timeout(timeout);
            }
            let response = ctx.http.get(request).await.map_err(JsonFetchError::Other)?;
            if is_login_url(&response.final_url) {
                return Err(JsonFetchError::Refused);
            }
            let json_body = serde_json::from_slice::<Value>(&response.body).ok();
            let failure = match response.status_code {
                200..=299 => {
                    return json_body.ok_or_else(|| {
                        JsonFetchError::Other(ExtractError::ExtractionFailed(
                            "O Reddit devolveu uma resposta que não é JSON".to_string(),
                        ))
                    });
                }
                403 => {
                    if let Some(err) = json_body.as_ref().and_then(listing_error) {
                        return Err(JsonFetchError::Other(err));
                    }
                    if attempt < MAX_JSON_ATTEMPTS {
                        continue;
                    }
                    JsonFetchError::Refused
                }
                404 => JsonFetchError::Other(not_found_error()),
                429 => JsonFetchError::Other(rate_limited_error(response.header("retry-after"))),
                500..=599 => JsonFetchError::Other(ExtractError::Core(SavorError::network(
                    "REDDIT_SERVER_ERROR",
                    format!(
                        "O Reddit respondeu com erro de servidor (HTTP {})",
                        response.status_code
                    ),
                ))),
                other => JsonFetchError::Other(ExtractError::ExtractionFailed(format!(
                    "O Reddit respondeu HTTP {other} ao pedir o post"
                ))),
            };
            return Err(failure);
        }
        Err(JsonFetchError::Refused)
    }

    async fn fetch_manifests(
        &self,
        ctx: &ExtractContext<'_>,
        urls: &[String],
    ) -> BTreeMap<String, String> {
        let user_agent = ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT);
        let mut manifests = BTreeMap::new();
        for url in urls {
            // Manifesto do CDN v.redd.it: sem cookie.
            let mut request =
                ExtractorHttpRequest::get(url.as_str()).with_header("user-agent", user_agent);
            if let Some(timeout) = ctx.timeout {
                request = request.with_timeout(timeout);
            }
            if let Ok(response) = ctx.http.get(request).await {
                if response.is_success() && !response.body.is_empty() {
                    manifests.insert(
                        url.clone(),
                        String::from_utf8_lossy(&response.body).into_owned(),
                    );
                }
            }
        }
        manifests
    }
}

#[async_trait]
impl Extractor for RedditExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let Some(host) = url.as_url().host_str() else {
            return MatchScore::None;
        };
        if !is_reddit_host(&host.to_ascii_lowercase()) {
            return MatchScore::None;
        }
        match Self::parse_url_type(url) {
            Some(RedditUrlType::Post(_)) => MatchScore::Exact(100),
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
                "URL do Reddit não suportada: {}",
                sanitize_url_for_tracing(url.as_str())
            ))
        })?;
        let post_id = match route {
            RedditUrlType::Post(id) => id,
            RedditUrlType::ShareLink => {
                return Err(ExtractError::UnsupportedUrl(
                    "Link de compartilhamento do Reddit (/s/) ainda não suportado; abra o link e use o endereço do post"
                        .to_string(),
                ))
            }
            RedditUrlType::Subreddit(_) => {
                return Err(ExtractError::UnsupportedUrl(
                    "Feed de subreddit do Reddit ainda não suportado; use o endereço de um post"
                        .to_string(),
                ))
            }
            RedditUrlType::UserProfile(_) => {
                return Err(ExtractError::UnsupportedUrl(
                    "Perfil de usuário do Reddit ainda não suportado; use o endereço de um post"
                        .to_string(),
                ))
            }
            RedditUrlType::DirectVideo(_) => {
                return Err(ExtractError::UnsupportedUrl(
                    "Endereço v.redd.it solto ainda não suportado; use o endereço do post do Reddit"
                        .to_string(),
                ))
            }
        };
        let (json, cookies_rejected) = self
            .fetch_post_json(&ctx, &Self::post_json_url(&post_id))
            .await?;
        let manifest_urls = Self::manifest_urls(&json);
        let manifests = self.fetch_manifests(&ctx, &manifest_urls).await;
        let mut resource = self.parse_post_listing(&json, &manifests)?;
        if cookies_rejected {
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
// Dados do post
// ============================================================================

struct PostMeta {
    post_id: String,
    title: String,
    canonical_url: CanonicalUrl,
    creator: Option<CreatorInfo>,
    thumbnail: Option<Thumbnail>,
    subreddit: Option<String>,
    created_utc: Option<f64>,
    over_18: bool,
}

impl PostMeta {
    fn from_post(post: &Value) -> Result<Self, ExtractError> {
        let post_id = post
            .get("id")
            .and_then(Value::as_str)
            .and_then(valid_post_id)
            .ok_or_else(|| {
                ExtractError::ExtractionFailed("Post do Reddit sem id válido".to_string())
            })?;
        let permalink = post
            .get("permalink")
            .and_then(Value::as_str)
            .filter(|p| p.starts_with('/'))
            .map(|p| format!("https://www.reddit.com{p}"))
            .unwrap_or_else(|| format!("https://www.reddit.com/comments/{post_id}/"));
        let canonical_url = CanonicalUrl::parse(&permalink)
            .or_else(|_| {
                CanonicalUrl::parse(&format!("https://www.reddit.com/comments/{post_id}/"))
            })
            .map_err(|e| ExtractError::ExtractionFailed(format!("URL do post inválida: {e}")))?;
        let title = post
            .get("title")
            .and_then(Value::as_str)
            .map(clean_title)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("Post do Reddit {post_id}"));
        let creator = post
            .get("author")
            .and_then(Value::as_str)
            .filter(|a| !a.is_empty() && *a != "[deleted]")
            .map(|author| CreatorInfo {
                name: author.to_string(),
                id: post
                    .get("author_fullname")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                url: CanonicalUrl::parse(&format!("https://www.reddit.com/user/{author}/")).ok(),
            });
        let thumbnail = post.pointer("/preview/images/0/source").and_then(|src| {
            let url = MediaUrl::parse(src.get("url")?.as_str()?).ok()?;
            let resolution = match (
                src.get("width").and_then(Value::as_u64),
                src.get("height").and_then(Value::as_u64),
            ) {
                (Some(w), Some(h)) if w > 0 && h > 0 => Some(Resolution::new(w as u32, h as u32)),
                _ => None,
            };
            Some(Thumbnail {
                url,
                resolution,
                id: Some("preview".to_string()),
            })
        });
        Ok(Self {
            post_id,
            title,
            canonical_url,
            creator,
            thumbnail,
            subreddit: post
                .get("subreddit")
                .and_then(Value::as_str)
                .map(str::to_string),
            created_utc: post.get("created_utc").and_then(Value::as_f64),
            over_18: post.get("over_18").and_then(Value::as_bool) == Some(true),
        })
    }

    fn extra(&self, duration: Option<f64>) -> Value {
        let mut extra = serde_json::json!({
            "subreddit": self.subreddit,
            "timestamp": self.created_utc,
            "over_18": self.over_18,
        });
        if let (Some(secs), Some(obj)) = (duration, extra.as_object_mut()) {
            obj.insert("duration".to_string(), serde_json::json!(secs));
        }
        extra
    }
}

/// `[0].data.children[0].data` de um JSON de post (só `kind == "t3"`).
fn post_data(json: &Value) -> Option<&Value> {
    let child = json.get(0)?.pointer("/data/children/0")?;
    if child.get("kind").and_then(Value::as_str) != Some("t3") {
        return None;
    }
    child.get("data")
}

/// Post que tem a mídia: o próprio, ou o original de um crosspost quando o próprio não tem.
fn media_source_post(post: &Value) -> &Value {
    if has_own_media(post) {
        return post;
    }
    post.pointer("/crosspost_parent_list/0")
        .filter(|parent| has_own_media(parent))
        .unwrap_or(post)
}

fn has_own_media(post: &Value) -> bool {
    reddit_video_of(post).is_some()
        || post
            .get("media_metadata")
            .and_then(Value::as_object)
            .is_some_and(|m| !m.is_empty())
        || post
            .get("url")
            .and_then(Value::as_str)
            .and_then(host_of)
            .is_some_and(|h| h == "i.redd.it")
}

fn reddit_video_of(post: &Value) -> Option<&Value> {
    ["secure_media", "media"]
        .iter()
        .find_map(|k| post.get(*k)?.get("reddit_video"))
        .filter(|rv| rv.is_object())
}

/// Itens de `media_metadata` em ordem: a da galeria (`gallery_data.items`) quando existe;
/// senão, ordem alfabética do id (determinística).
fn ordered_media_entries(post: &Value) -> Vec<(String, &Value)> {
    let Some(metadata) = post.get("media_metadata").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut order: Vec<String> = post
        .pointer("/gallery_data/items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|it| it.get("is_deleted").and_then(Value::as_bool) != Some(true))
                .filter_map(|it| {
                    it.get("media_id")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    if order.is_empty() {
        order = metadata.keys().cloned().collect();
        order.sort();
    }
    order
        .into_iter()
        .filter_map(|id| {
            let entry = metadata.get(&id)?;
            (entry.get("status").and_then(Value::as_str) == Some("valid")).then_some((id, entry))
        })
        .collect()
}

fn listing_error(json: &Value) -> Option<ExtractError> {
    let code = json.get("error").and_then(Value::as_u64)?;
    let reason = json
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Some(match (code, reason) {
        (403, "quarantined") => ExtractError::AuthenticationRequired(
            "Subreddit em quarentena: precisa de uma conta do Reddit que tenha aceitado ver esse subreddit".to_string(),
        ),
        (403, "private") => ExtractError::AuthenticationRequired(
            "Subreddit privado: precisa de uma conta do Reddit aprovada nele".to_string(),
        ),
        (403, "gated") => ExtractError::AuthenticationRequired(
            "Subreddit com aviso de conteúdo: precisa de uma conta do Reddit que tenha aceitado o aviso".to_string(),
        ),
        (403, other) => ExtractError::AuthenticationRequired(format!(
            "O Reddit recusou o acesso a este post (motivo: {})",
            if other.is_empty() { "não informado" } else { other }
        )),
        (404, _) => not_found_error(),
        (429, _) => rate_limited_error(None),
        (other, _) => ExtractError::ExtractionFailed(format!("O Reddit respondeu com erro {other}")),
    })
}

// ============================================================================
// Formatos
// ============================================================================

fn video_formats(
    dash_url: Option<&str>,
    fallback_url: Option<&str>,
    width: Option<u64>,
    height: Option<u64>,
    bitrate_kbps: Option<u64>,
    manifests: &BTreeMap<String, String>,
) -> Result<Vec<MediaFormat>, ExtractError> {
    let mut used_ids = HashSet::new();
    let mut seen_paths = HashSet::new();
    let mut formats = match dash_url.and_then(|u| manifests.get(u).map(|xml| (u, xml))) {
        Some((url, xml)) => dash_formats(xml, url, &mut seen_paths, &mut used_ids)?,
        None => Vec::new(),
    };
    // O arquivo `fallback_url` às vezes é a MAIOR resolução e não aparece no manifesto
    // (medido em 29/11/2026: manifesto até 480x694, fallback 720x1042). É só vídeo, sem áudio.
    if let Some(raw) = fallback_url {
        if let Ok(media_url) = MediaUrl::parse(raw) {
            if seen_paths.insert(strip_query(raw).to_string()) {
                let mut fmt = MediaFormat::new(
                    ensure_unique_format_id("fallback".to_string(), &mut used_ids),
                    "mp4",
                    MediaKind::Video,
                    Protocol::Direct,
                );
                fmt.url = Some(media_url);
                fmt.vcodec = Some("h264".to_string());
                fmt.acodec = None;
                let (w, h) = (width.unwrap_or(0) as u32, height.unwrap_or(0) as u32);
                fmt.resolution = (w > 0 && h > 0).then(|| Resolution::new(w, h));
                fmt.bitrate = bitrate_kbps
                    .filter(|k| *k > 0)
                    .map(|k| Bitrate::from_bps(k * 1000));
                fmt.quality_label = (h > 0).then(|| format!("{w}x{h}"));
                fmt.quality_score = (h as i32).saturating_mul(1000);
                formats.push(fmt);
            }
        }
    }
    Ok(formats)
}

fn dash_formats(
    manifest_xml: &str,
    manifest_url: &str,
    seen_paths: &mut HashSet<String>,
    used_ids: &mut HashSet<String>,
) -> Result<Vec<MediaFormat>, ExtractError> {
    let Ok(doc) = parse_mpd(manifest_xml) else {
        return Ok(Vec::new());
    };
    let protected = doc
        .periods
        .iter()
        .flat_map(|p| &p.adaptation_sets)
        .any(|aset| {
            aset.content_protections
                .iter()
                .chain(
                    aset.representations
                        .iter()
                        .flat_map(|r| &r.content_protections),
                )
                .any(|cp| cp.classification != DrmClassification::Clear)
        });
    if protected {
        return Err(ExtractError::DrmProtected(
            "Vídeo do Reddit protegido por DRM (ContentProtection no manifesto DASH)".to_string(),
        ));
    }
    let base = manifest_base(manifest_url);
    let mut formats = Vec::new();
    for aset in doc.periods.iter().flat_map(|p| &p.adaptation_sets) {
        for rep in &aset.representations {
            let Some(raw_base) = rep
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|b| !b.is_empty())
            else {
                continue;
            };
            let absolute = if raw_base.starts_with("https://") {
                raw_base.to_string()
            } else {
                format!("{base}{raw_base}")
            };
            let Ok(media_url) = MediaUrl::parse(&absolute) else {
                continue;
            };
            if !seen_paths.insert(strip_query(&absolute).to_string()) {
                continue;
            }
            let mime = rep
                .mime_type
                .as_deref()
                .or(aset.mime_type.as_deref())
                .unwrap_or("")
                .to_ascii_lowercase();
            let codecs = rep.codecs.clone().filter(|c| !c.is_empty());
            let is_audio = matches!(aset.content_type, Some(DashContentType::Audio))
                || mime.starts_with("audio/");
            if is_audio {
                let fid = ensure_unique_format_id(format!("dash-audio-{}", rep.id), used_ids);
                let mut fmt = MediaFormat::new(fid, "m4a", MediaKind::Audio, Protocol::Direct);
                fmt.url = Some(media_url);
                fmt.bitrate = (rep.bandwidth > 0).then(|| Bitrate::from_bps(rep.bandwidth));
                fmt.vcodec = None;
                fmt.acodec = codecs.or_else(|| Some("mp4a.40.2".to_string()));
                let kbps = rep.bandwidth / 1000;
                fmt.quality_label = Some(format!("{kbps}k"));
                fmt.quality_score = kbps.clamp(1, i32::MAX as u64) as i32;
                formats.push(fmt);
                continue;
            }
            let w = rep.width.unwrap_or(0) as u32;
            let h = rep.height.unwrap_or(0) as u32;
            let fid = ensure_unique_format_id(
                if h > 0 {
                    format!("dash-{w}x{h}")
                } else {
                    format!("dash-video-{}", rep.id)
                },
                used_ids,
            );
            let mut fmt = MediaFormat::new(fid, "mp4", MediaKind::Video, Protocol::Direct);
            fmt.url = Some(media_url);
            fmt.resolution = (w > 0 && h > 0).then(|| Resolution::new(w, h));
            fmt.bitrate = (rep.bandwidth > 0).then(|| Bitrate::from_bps(rep.bandwidth));
            fmt.frame_rate = rep
                .frame_rate
                .filter(|fps| *fps > 0.0 && fps.is_finite())
                .map(|fps| FrameRate::new(fps as f32));
            fmt.vcodec = codecs.or_else(|| Some("h264".to_string()));
            fmt.acodec = None;
            fmt.quality_label = (h > 0).then(|| format!("{w}x{h}"));
            let kbps = (rep.bandwidth / 1000).min(999) as i32;
            fmt.quality_score = (h as i32).saturating_mul(1000).saturating_add(kbps);
            formats.push(fmt);
        }
    }
    Ok(formats)
}

/// Formatos de um item de `media_metadata` (galeria ou post de texto).
fn media_entry_formats(
    entry: &Value,
    manifests: &BTreeMap<String, String>,
) -> Result<Option<(MediaKind, Vec<MediaFormat>)>, ExtractError> {
    let kind = entry.get("e").and_then(Value::as_str).unwrap_or_default();
    let source = entry.get("s");
    let dims = |v: Option<&Value>| -> (u32, u32) {
        let x = v
            .and_then(|s| s.get("x"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let y = v
            .and_then(|s| s.get("y"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        (x, y)
    };
    match kind {
        "RedditVideo" => {
            let (w, h) = dims(Some(entry));
            let formats = video_formats(
                entry.get("dashUrl").and_then(Value::as_str),
                None,
                Some(u64::from(w)),
                Some(u64::from(h)),
                None,
                manifests,
            )?;
            Ok((!formats.is_empty()).then_some((MediaKind::Video, formats)))
        }
        "Image" => {
            let (w, h) = dims(source);
            let mut formats = Vec::new();
            let mut used_ids = HashSet::new();
            let media_id = entry.get("id").and_then(Value::as_str);
            let ext = entry
                .get("m")
                .and_then(Value::as_str)
                .and_then(image_ext_from_mime);
            // Original no i.redd.it: `<id>.<ext>` a partir do id e do tipo que o próprio JSON
            // informa (conferido ao vivo em 29/11/2026: 200, maior que a prévia).
            if let (Some(id), Some(ext)) = (media_id, ext) {
                if id.chars().all(|c| c.is_ascii_alphanumeric()) {
                    if let Some(fmt) = image_format(
                        &format!("https://i.redd.it/{id}.{ext}"),
                        ext,
                        "image-original",
                        w,
                        h,
                        2,
                        &mut used_ids,
                    ) {
                        formats.push(fmt);
                    }
                }
            }
            if let Some(preview) = source.and_then(|s| s.get("u")).and_then(Value::as_str) {
                let pext = ext.unwrap_or_else(|| ext_from_url(preview).unwrap_or("jpg"));
                if let Some(fmt) =
                    image_format(preview, pext, "image-preview", w, h, 1, &mut used_ids)
                {
                    formats.push(fmt);
                }
            }
            Ok((!formats.is_empty()).then_some((MediaKind::Image, formats)))
        }
        "AnimatedImage" => {
            let (w, h) = dims(source);
            let mut used_ids = HashSet::new();
            if let Some(mp4) = source.and_then(|s| s.get("mp4")).and_then(Value::as_str) {
                if let Ok(url) = MediaUrl::parse(mp4) {
                    let mut fmt = MediaFormat::new(
                        ensure_unique_format_id("animated-mp4".to_string(), &mut used_ids),
                        "mp4",
                        MediaKind::Video,
                        Protocol::Direct,
                    );
                    fmt.url = Some(url);
                    fmt.vcodec = Some("h264".to_string());
                    fmt.resolution = (w > 0 && h > 0).then(|| Resolution::new(w, h));
                    fmt.quality_score = 2;
                    return Ok(Some((MediaKind::Video, vec![fmt])));
                }
            }
            if let Some(gif) = source.and_then(|s| s.get("gif")).and_then(Value::as_str) {
                if let Some(fmt) = image_format(gif, "gif", "animated-gif", w, h, 1, &mut used_ids)
                {
                    return Ok(Some((MediaKind::Image, vec![fmt])));
                }
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

fn single_image_formats(url: &str, post: &Value) -> Vec<MediaFormat> {
    let source = post.pointer("/preview/images/0/source");
    let w = source
        .and_then(|s| s.get("width"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let h = source
        .and_then(|s| s.get("height"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let mut used_ids = HashSet::new();
    let ext = ext_from_url(url).unwrap_or("jpg");
    let mut formats = Vec::new();
    if let Some(fmt) = image_format(url, ext, "image-original", w, h, 2, &mut used_ids) {
        formats.push(fmt);
    }
    if let Some(preview) = source.and_then(|s| s.get("url")).and_then(Value::as_str) {
        let pext = ext_from_url(preview).unwrap_or(ext);
        if let Some(fmt) = image_format(preview, pext, "image-preview", w, h, 1, &mut used_ids) {
            formats.push(fmt);
        }
    }
    formats
}

fn image_format(
    url: &str,
    ext: &str,
    base_id: &str,
    width: u32,
    height: u32,
    quality_score: i32,
    used_ids: &mut HashSet<String>,
) -> Option<MediaFormat> {
    let media_url = MediaUrl::parse(url).ok()?;
    let mut fmt = MediaFormat::new(
        ensure_unique_format_id(base_id.to_string(), used_ids),
        ext,
        MediaKind::Image,
        Protocol::Direct,
    );
    fmt.url = Some(media_url);
    fmt.resolution = (width > 0 && height > 0).then(|| Resolution::new(width, height));
    fmt.quality_label = (height > 0).then(|| format!("{width}x{height}"));
    fmt.quality_score = quality_score;
    Some(fmt)
}

// ============================================================================
// Erros
// ============================================================================

/// Resultado de uma rodada de pedidos ao JSON.
enum JsonFetchError {
    /// O Reddit recusou (403 em HTML nas duas tentativas, ou ida para `/login`).
    Refused,
    /// Qualquer outro erro, que encerra sem nova rodada.
    Other(ExtractError),
}

fn anonymous_refused_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "O Reddit recusou o acesso anônimo a este post. Use --cookies com um arquivo Netscape de uma conta do Reddit"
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

fn not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed("Post do Reddit não encontrado (HTTP 404)".to_string())
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let wait = retry_after.and_then(sanitize_retry_after);
    let message = match wait {
        Some(w) => format!("O Reddit limitou os pedidos (HTTP 429). Tente de novo depois de {w}"),
        None => "O Reddit limitou os pedidos (HTTP 429). Tente de novo mais tarde".to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("REDDIT_RATE_LIMITED", message))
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

fn is_reddit_host(host: &str) -> bool {
    SUPPORTED_HOSTS.contains(&host)
}

fn host_of(url: &str) -> Option<String> {
    let parsed = CanonicalUrl::parse(url).ok()?;
    parsed.as_url().host_str().map(str::to_ascii_lowercase)
}

fn is_login_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        let parsed = u.as_url();
        parsed.host_str().is_some_and(|h| h.ends_with("reddit.com"))
            && (parsed.path().starts_with("/login") || parsed.path().starts_with("/account/login"))
    })
}

fn valid_post_id(raw: &str) -> Option<String> {
    let id = raw.trim().to_ascii_lowercase();
    ((1..=13).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric())).then_some(id)
}

fn strip_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

/// Pasta do manifesto, para resolver `BaseURL` relativos (`DASH_720.mp4`).
fn manifest_base(manifest_url: &str) -> String {
    let path = strip_query(manifest_url);
    match path.rfind('/') {
        Some(idx) => path[..=idx].to_string(),
        None => format!("{path}/"),
    }
}

fn image_ext_from_mime(mime: &str) -> Option<&'static str> {
    match mime.to_ascii_lowercase().as_str() {
        "image/jpg" | "image/jpeg" => Some("jpg"),
        "image/png" => Some("png"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

fn ext_from_url(url: &str) -> Option<&'static str> {
    let path = strip_query(url).to_ascii_lowercase();
    let ext = path.rsplit('/').next()?.rsplit_once('.')?.1.to_string();
    match ext.as_str() {
        "jpg" | "jpeg" => Some("jpg"),
        "png" => Some("png"),
        "gif" => Some("gif"),
        "webp" => Some("webp"),
        _ => None,
    }
}

fn clean_title(raw: &str) -> String {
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

fn push_unique(target: &mut Vec<String>, value: &str) {
    if !target.iter().any(|v| v == value) {
        target.push(value.to_string());
    }
}

fn ensure_unique_format_id(base: String, used: &mut HashSet<String>) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    let mut n = 2;
    loop {
        let candidate = format!("{base}-{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}
