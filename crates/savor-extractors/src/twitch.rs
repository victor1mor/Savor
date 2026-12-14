#![deny(unsafe_code)]

//! Extrator da Twitch (`twitch.tv`, `clips.twitch.tv`).
//!
//! Acessa o site de verdade, em três passos, como o tocador web da Twitch:
//!
//! 1. **Página pública** (`https://www.twitch.tv/...`): lê o `clientId` que o próprio site entrega
//!    a todo visitante. **Decisão do dono do projeto (30/11/2026, "Sim, ler da página"):** o Savor
//!    usa esse Client-ID do site web, lido a cada resolução (nada fixo no código). Isso é o Savor
//!    se apresentar como o cliente web da Twitch; sem isso o GraphQL responde HTTP 400.
//! 2. **GraphQL** (`https://gql.twitch.tv/gql`): metadados + "playback access token" (token de
//!    reprodução anônimo, curto) do VOD, do clipe ou do canal ao vivo.
//! 3. **Usher** (`https://usher.ttvnw.net`): manifesto HLS mestre do VOD ou do canal ao vivo,
//!    com as variantes reais (a "Source", grupo `chunked`, é a maior).
//!
//! Rotas: VOD (`/videos/<id>`), clipe (`clips.twitch.tv/<slug>`, `/<canal>/clip/<slug>`,
//! `/clip/<slug>`, `clips.twitch.tv/embed?clip=<slug>`) e canal ao vivo (`/<canal>`). Lista de
//! vídeos do canal e coleção são recusadas (código 2, "ainda não suportado").
//!
//! **Cookies (S0185):** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido da página
//! `www.twitch.tv`, e o valor do cookie `auth-token` (se existir) vira `Authorization: OAuth ...`
//! SOMENTE no pedido ao GraphQL, como faz o site. Nunca para o Usher, o CDN dos segmentos/clipes,
//! nem em `MediaFormat.http_headers`. Se o GraphQL recusar o token (HTTP 401), o Savor faz UMA
//! nova tentativa SEM ele; se abrir, o recurso sai com o aviso `cookies_expired_warning`.
//!
//! **Token na URL do clipe:** o MP4 do clipe só abre com `sig` e `token` na URL (o CDN responde
//! 401 sem eles; medido em 30/11/2026). Esse token é o de reprodução, curto e anônimo (sem login,
//! `user_id` vazio), não um cookie. Com login, ele pode carregar o id numérico da conta.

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
use savor_domain::value_objects::{Bitrate, FrameRate, Resolution};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore, RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};
use savor_media::hls::model::{HlsMasterPlaylist, HlsMediaType, HlsPlaylist};
use savor_media::hls::parser::parse_hls_playlist;

const SUPPORTED_HOSTS: [&str; 5] = [
    "twitch.tv",
    "www.twitch.tv",
    "m.twitch.tv",
    "go.twitch.tv",
    "clips.twitch.tv",
];

/// Endereço do GraphQL da Twitch.
pub const GQL_URL: &str = "https://gql.twitch.tv/gql";
const USHER_BASE: &str = "https://usher.ttvnw.net";
const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
const GQL_CONTENT_TYPE: &str = "text/plain;charset=UTF-8";
/// Codecs pedidos ao Usher. AV1 fica de fora: o Savor junta os segmentos HLS num arquivo só, e o
/// AV1 em MPEG-TS não é bem suportado (o próprio yt-dlp converte para MP4 nesse caso).
const SUPPORTED_CODECS: &str = "h265,h264";
const MAX_TITLE_CHARS: usize = 200;

/// Chave em `extra_metadata`: o token da conta (cookie `auth-token`) foi recusado e o recurso
/// abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "o login da Twitch (cookie auth-token) foi recusado (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";

/// Rotas da Twitch reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TwitchUrlType {
    /// VOD gravado (`/videos/<id>`, `/videos/v<id>`). Guarda o id numérico.
    Vod(String),
    /// Clipe. Guarda o slug.
    Clip(String),
    /// Canal (transmissão ao vivo), `/<canal>`. Guarda o login em minúsculas.
    Live(String),
    /// Lista de vídeos do canal, `/<canal>/videos` (recusada por enquanto).
    ChannelVideos(String),
    /// Coleção, `/collections/<id>` (recusada por enquanto).
    Collection(String),
    /// Outra página de canal (`/<canal>/about`, `/<canal>/schedule`...), recusada.
    OtherChannelPage(String),
}

/// Extrator da Twitch.
#[derive(Debug, Clone)]
pub struct TwitchExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for TwitchExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl TwitchExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("twitch")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "Twitch Extractor", "1.0.0", supported_hosts);
        Ok(Self { descriptor })
    }

    /// Cria o extrator (descritor vazio se algo der errado, sem pânico).
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Twitch Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Classifica uma URL da Twitch.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<TwitchUrlType> {
        let parsed = url.as_url();
        let host = parsed.host_str()?.to_ascii_lowercase();
        if !is_twitch_host(&host) {
            return None;
        }
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();

        if host == "clips.twitch.tv" {
            if segments
                .first()
                .is_some_and(|s| s.eq_ignore_ascii_case("embed"))
            {
                return parsed
                    .query_pairs()
                    .find(|(k, _)| k == "clip")
                    .and_then(|(_, v)| valid_slug(&v))
                    .map(TwitchUrlType::Clip);
            }
            // `clips.twitch.tv/<slug>` ou `clips.twitch.tv/<canal>/<slug>`.
            return segments
                .last()
                .and_then(|s| valid_slug(s))
                .map(TwitchUrlType::Clip);
        }

        let first = segments.first()?.to_ascii_lowercase();
        match first.as_str() {
            "videos" => segments
                .get(1)
                .and_then(|s| valid_vod_id(s))
                .map(TwitchUrlType::Vod),
            "clip" => segments
                .get(1)
                .and_then(|s| valid_slug(s))
                .map(TwitchUrlType::Clip),
            "collections" => segments
                .get(1)
                .and_then(|s| valid_slug(s))
                .map(TwitchUrlType::Collection),
            _ if is_reserved_system_route(&first) => None,
            _ => {
                let channel = valid_login(&first)?;
                match segments.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                    None => Some(TwitchUrlType::Live(channel)),
                    Some("clip") => segments
                        .get(2)
                        .and_then(|s| valid_slug(s))
                        .map(TwitchUrlType::Clip),
                    Some("v") => segments
                        .get(2)
                        .and_then(|s| valid_vod_id(s))
                        .map(TwitchUrlType::Vod),
                    Some("videos") => Some(TwitchUrlType::ChannelVideos(channel)),
                    Some(_) => Some(TwitchUrlType::OtherChannelPage(channel)),
                }
            }
        }
    }

    /// Página pública de onde o Client-ID é lido.
    pub fn page_url(route: &TwitchUrlType) -> Option<String> {
        match route {
            TwitchUrlType::Vod(id) => Some(format!("https://www.twitch.tv/videos/{id}")),
            TwitchUrlType::Clip(slug) => Some(format!("https://www.twitch.tv/clip/{slug}")),
            TwitchUrlType::Live(login) => Some(format!("https://www.twitch.tv/{login}")),
            _ => None,
        }
    }

    /// Lê o `clientId="..."` que o site web da Twitch embute na página.
    pub fn extract_client_id(html: &str) -> Option<String> {
        const MARKER: &str = "clientId=\"";
        let start = html.find(MARKER)? + MARKER.len();
        let rest = &html[start..];
        let end = rest.find('"')?;
        let id = &rest[..end];
        ((16..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric()))
            .then(|| id.to_string())
    }

    /// Corpo do pedido GraphQL de um VOD (metadados + token de reprodução).
    pub fn vod_gql_body(vod_id: &str) -> Vec<u8> {
        let query = "query SavorVod($id: ID!) { video(id: $id) { id title lengthSeconds broadcastType status createdAt previewThumbnailURL owner { id login displayName } game { displayName } } videoPlaybackAccessToken(id: $id, params: {platform: \"web\", playerBackend: \"mediaplayer\", playerType: \"site\"}) { value signature } }";
        gql_body(query, serde_json::json!({ "id": vod_id }))
    }

    /// Corpo do pedido GraphQL de um clipe (metadados, qualidades e token de reprodução).
    pub fn clip_gql_body(slug: &str) -> Vec<u8> {
        let query = "query SavorClip($slug: ID!) { clip(slug: $slug) { id slug title durationSeconds createdAt thumbnailURL broadcaster { id login displayName } curator { id login displayName } game { displayName } videoQualities { quality frameRate sourceURL } assets { aspectRatio type videoQualities { quality frameRate sourceURL } } playbackAccessToken(params: {platform: \"web\", playerBackend: \"mediaplayer\", playerType: \"site\"}) { value signature } } }";
        gql_body(query, serde_json::json!({ "slug": slug }))
    }

    /// Corpo do pedido GraphQL de um canal ao vivo (estado da transmissão + token).
    pub fn live_gql_body(login: &str) -> Vec<u8> {
        let query = "query SavorLive($login: String!) { user(login: $login) { id login displayName stream { id type title createdAt previewImageURL } } streamPlaybackAccessToken(channelName: $login, params: {platform: \"web\", playerBackend: \"mediaplayer\", playerType: \"site\"}) { value signature } }";
        gql_body(query, serde_json::json!({ "login": login }))
    }

    /// URL do manifesto mestre no Usher (`vod` ou `api/channel/hls`).
    pub fn usher_url(path: &str, id: &str, token: &str, signature: &str) -> String {
        format!(
            "{USHER_BASE}/{path}/{id}.m3u8?allow_source=true&allow_audio_only=true&platform=web&player=twitchweb&playlist_include_framerate=true&supported_codecs={}&sig={}&token={}",
            percent_encode(SUPPORTED_CODECS),
            percent_encode(signature),
            percent_encode(token)
        )
    }

    /// Token de reprodução (`value`, `signature`) de uma resposta do GraphQL.
    pub fn access_token(gql: &Value, field: &str) -> Result<(String, String), ExtractError> {
        token_from(gql.pointer(&format!("/data/{field}")))
    }
    /// Monta o recurso de um VOD a partir da resposta do GraphQL e do manifesto mestre (já
    /// baixados). Não acessa a rede.
    pub fn parse_vod(
        &self,
        gql: &Value,
        master_m3u8: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        check_gql_errors(gql)?;
        let video = gql
            .pointer("/data/video")
            .filter(|v| v.is_object())
            .ok_or_else(vod_not_found_error)?;
        let vod_id = video
            .get("id")
            .and_then(Value::as_str)
            .and_then(valid_vod_id)
            .ok_or_else(|| ExtractError::ExtractionFailed("VOD da Twitch sem id".to_string()))?;
        let canonical = canonical(&format!("https://www.twitch.tv/videos/{vod_id}"))?;
        let title = clean_title(video.get("title").and_then(Value::as_str))
            .unwrap_or_else(|| format!("VOD da Twitch {vod_id}"));
        let formats = hls_formats(master_m3u8, MediaKind::Video)?;
        let mut builder = self.base_builder(&vod_id, canonical, MediaKind::Video, title)?;
        if let Some(creator) = creator_of(video.get("owner")) {
            builder = builder.creator(creator);
        }
        if let Some(thumb) = video
            .get("previewThumbnailURL")
            .and_then(Value::as_str)
            .and_then(|u| thumbnail(&u.replace("{width}x{height}", "1280x720"), "preview"))
        {
            builder = builder.add_thumbnail(thumb);
        }
        builder = builder.extra_metadata(serde_json::json!({
            "duration": video.get("lengthSeconds").and_then(Value::as_u64),
            "broadcast_type": video.get("broadcastType").and_then(Value::as_str),
            "created_at": video.get("createdAt").and_then(Value::as_str),
            "game": video.pointer("/game/displayName").and_then(Value::as_str),
        }));
        for fmt in formats {
            builder = builder.add_format(fmt);
        }
        builder.build()
    }

    /// Monta o recurso de um clipe a partir da resposta do GraphQL. Não acessa a rede.
    pub fn parse_clip(&self, gql: &Value) -> Result<ResolvedResource, ExtractError> {
        check_gql_errors(gql)?;
        let clip = gql
            .pointer("/data/clip")
            .filter(|v| v.is_object())
            .ok_or_else(|| {
                ExtractError::ExtractionFailed(
                    "Clipe da Twitch não encontrado ou removido".to_string(),
                )
            })?;
        let slug = clip
            .get("slug")
            .and_then(Value::as_str)
            .and_then(valid_slug)
            .ok_or_else(|| {
                ExtractError::ExtractionFailed("Clipe da Twitch sem slug".to_string())
            })?;
        let content_id = clip
            .get("id")
            .and_then(Value::as_str)
            .and_then(valid_vod_id)
            .unwrap_or_else(|| slug.clone());
        let (token, signature) = token_from(clip.get("playbackAccessToken"))?;
        let query = format!(
            "sig={}&token={}",
            percent_encode(&signature),
            percent_encode(&token)
        );
        let formats = clip_formats(clip, &query);
        if formats.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "Clipe da Twitch sem arquivo de vídeo".to_string(),
            ));
        }
        let canonical = canonical(&format!("https://clips.twitch.tv/{slug}"))?;
        let title = clean_title(clip.get("title").and_then(Value::as_str))
            .unwrap_or_else(|| format!("Clipe da Twitch {slug}"));
        let mut builder = self.base_builder(&content_id, canonical, MediaKind::Video, title)?;
        if let Some(creator) = creator_of(clip.get("broadcaster")) {
            builder = builder.creator(creator);
        }
        if let Some(thumb) = clip
            .get("thumbnailURL")
            .and_then(Value::as_str)
            .and_then(|u| thumbnail(u, "default"))
        {
            builder = builder.add_thumbnail(thumb);
        }
        builder = builder.extra_metadata(serde_json::json!({
            "duration": clip.get("durationSeconds").and_then(Value::as_u64),
            "slug": slug,
            "created_at": clip.get("createdAt").and_then(Value::as_str),
            "curator": clip.pointer("/curator/displayName").and_then(Value::as_str),
            "game": clip.pointer("/game/displayName").and_then(Value::as_str),
        }));
        for fmt in formats {
            builder = builder.add_format(fmt);
        }
        builder.build()
    }

    /// Confere se o canal existe e está ao vivo (antes de pedir o manifesto).
    pub fn check_live(gql: &Value, login: &str) -> Result<(), ExtractError> {
        check_gql_errors(gql)?;
        let user = gql
            .pointer("/data/user")
            .filter(|v| v.is_object())
            .ok_or_else(|| {
                ExtractError::ExtractionFailed(format!("O canal {login} não existe na Twitch"))
            })?;
        if !user.get("stream").is_some_and(Value::is_object) {
            return Err(ExtractError::ExtractionFailed(format!(
                "O canal {login} não está ao vivo agora na Twitch"
            )));
        }
        Ok(())
    }

    /// Monta o recurso de uma transmissão ao vivo. Não acessa a rede.
    pub fn parse_live(
        &self,
        gql: &Value,
        login: &str,
        master_m3u8: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        Self::check_live(gql, login)?;
        let user = gql.pointer("/data/user").unwrap_or(&Value::Null);
        let stream = user.get("stream").unwrap_or(&Value::Null);
        let login = user
            .get("login")
            .and_then(Value::as_str)
            .and_then(valid_login)
            .unwrap_or_else(|| login.to_string());
        let stream_id = stream
            .get("id")
            .and_then(Value::as_str)
            .and_then(valid_vod_id)
            .unwrap_or_else(|| login.clone());
        let canonical = canonical(&format!("https://www.twitch.tv/{login}"))?;
        let display = user
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or(&login)
            .to_string();
        let title = clean_title(stream.get("title").and_then(Value::as_str))
            .map(|t| format!("{display} (ao vivo): {t}"))
            .unwrap_or_else(|| format!("{display} (ao vivo)"));
        let formats = hls_formats(master_m3u8, MediaKind::LiveStream)?;
        let mut builder = self.base_builder(&stream_id, canonical, MediaKind::LiveStream, title)?;
        if let Some(creator) = creator_of(Some(user)) {
            builder = builder.creator(creator);
        }
        if let Some(thumb) = stream
            .get("previewImageURL")
            .and_then(Value::as_str)
            .and_then(|u| thumbnail(u, "preview"))
        {
            builder = builder.add_thumbnail(thumb);
        }
        builder = builder.extra_metadata(serde_json::json!({
            "is_live": true,
            "stream_type": stream.get("type").and_then(Value::as_str),
            "started_at": stream.get("createdAt").and_then(Value::as_str),
        }));
        for fmt in formats {
            builder = builder.add_format(fmt);
        }
        builder.build()
    }

    fn base_builder(
        &self,
        content_id: &str,
        canonical_url: CanonicalUrl,
        kind: MediaKind,
        title: String,
    ) -> Result<ResolvedResourceBuilder, ExtractError> {
        let platform_id = PlatformId::parse("twitch")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(content_id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        Ok(ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical_url)
            .kind(kind)
            .title(title))
    }

    // ------------------------------------------------------------------------
    // Rede
    // ------------------------------------------------------------------------

    /// Baixa a página pública e lê o Client-ID do site web.
    async fn fetch_client_id(
        &self,
        ctx: &ExtractContext<'_>,
        page_url: &str,
    ) -> Result<String, ExtractError> {
        let mut request = ExtractorHttpRequest::get(page_url)
            .with_header("user-agent", ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT))
            .with_header("accept", HTML_ACCEPT);
        if let Some(cookie) = ctx
            .cookies
            .cookie_header_for_url(page_url)
            .filter(|c| !c.trim().is_empty())
        {
            request = request.with_header("cookie", cookie);
        }
        if let Some(timeout) = ctx.timeout {
            request = request.with_timeout(timeout);
        }
        let response = ctx.http.get(request).await?;
        if !response.is_success() {
            return Err(http_status_error(&response, "a página"));
        }
        let html = String::from_utf8_lossy(&response.body);
        Self::extract_client_id(&html).ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "Não achei o Client-ID na página da Twitch (o site pode ter mudado)".to_string(),
            )
        })
    }

    /// Pede ao GraphQL. Com o cookie `auth-token`, manda `Authorization: OAuth`; se a Twitch
    /// recusar (HTTP 401), UMA nova tentativa sem ele. Devolve também se o login foi recusado.
    async fn fetch_gql(
        &self,
        ctx: &ExtractContext<'_>,
        client_id: &str,
        body: &[u8],
    ) -> Result<(Value, bool), ExtractError> {
        let auth = ctx
            .cookies
            .cookie_header_for_url(GQL_URL)
            .and_then(|header| cookie_value(&header, "auth-token"));
        match self
            .gql_request(ctx, client_id, body, auth.as_deref())
            .await
        {
            Ok(json) => Ok((json, false)),
            Err(GqlError::Unauthorized) if auth.is_some() => {
                match self.gql_request(ctx, client_id, body, None).await {
                    Ok(json) => Ok((json, true)),
                    Err(GqlError::Unauthorized) => Err(client_id_refused_error()),
                    Err(GqlError::Other(err)) => Err(err),
                }
            }
            Err(GqlError::Unauthorized) => Err(client_id_refused_error()),
            Err(GqlError::Other(err)) => Err(err),
        }
    }

    async fn gql_request(
        &self,
        ctx: &ExtractContext<'_>,
        client_id: &str,
        body: &[u8],
        auth_token: Option<&str>,
    ) -> Result<Value, GqlError> {
        let mut request = ExtractorHttpRequest::post(GQL_URL, body.to_vec())
            .with_header("user-agent", ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT))
            .with_header("client-id", client_id)
            .with_header("content-type", GQL_CONTENT_TYPE);
        if let Some(token) = auth_token {
            request = request.with_header("authorization", format!("OAuth {token}"));
        }
        if let Some(timeout) = ctx.timeout {
            request = request.with_timeout(timeout);
        }
        let response = ctx.http.post(request).await.map_err(GqlError::Other)?;
        match response.status_code {
            200..=299 => serde_json::from_slice::<Value>(&response.body).map_err(|_| {
                GqlError::Other(ExtractError::ExtractionFailed(
                    "O GraphQL da Twitch devolveu uma resposta que não é JSON".to_string(),
                ))
            }),
            400 | 401 => Err(GqlError::Unauthorized),
            _ => Err(GqlError::Other(http_status_error(&response, "o GraphQL"))),
        }
    }

    /// Baixa o manifesto mestre do Usher (sem cookie, sem login).
    async fn fetch_master(
        &self,
        ctx: &ExtractContext<'_>,
        usher_url: &str,
        logged_in: bool,
        live: bool,
    ) -> Result<String, ExtractError> {
        let mut request = ExtractorHttpRequest::get(usher_url)
            .with_header("user-agent", ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT));
        if let Some(timeout) = ctx.timeout {
            request = request.with_timeout(timeout);
        }
        let response = ctx.http.get(request).await?;
        if response.is_success() {
            return Ok(String::from_utf8_lossy(&response.body).into_owned());
        }
        Err(usher_error(&response, logged_in, live))
    }
}

#[async_trait]
impl Extractor for TwitchExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let Some(host) = url.as_url().host_str() else {
            return MatchScore::None;
        };
        if !is_twitch_host(&host.to_ascii_lowercase()) {
            return MatchScore::None;
        }
        match Self::parse_url_type(url) {
            Some(TwitchUrlType::Vod(_) | TwitchUrlType::Clip(_) | TwitchUrlType::Live(_)) => {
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
                "URL da Twitch não suportada: {}",
                sanitize_url_for_tracing(url.as_str())
            ))
        })?;
        refuse_unsupported_route(&route)?;
        let page_url = Self::page_url(&route).ok_or_else(|| {
            ExtractError::UnsupportedUrl("Rota da Twitch ainda não suportada".to_string())
        })?;
        let client_id = self.fetch_client_id(&ctx, &page_url).await?;
        let (mut resource, auth_rejected) = match &route {
            TwitchUrlType::Vod(vod_id) => {
                let (gql, rejected) = self
                    .fetch_gql(&ctx, &client_id, &Self::vod_gql_body(vod_id))
                    .await?;
                check_gql_errors(&gql)?;
                if !gql.pointer("/data/video").is_some_and(Value::is_object) {
                    return Err(vod_not_found_error());
                }
                let (token, sig) = Self::access_token(&gql, "videoPlaybackAccessToken")?;
                let logged_in = has_auth(&ctx) && !rejected;
                let master = self
                    .fetch_master(
                        &ctx,
                        &Self::usher_url("vod", vod_id, &token, &sig),
                        logged_in,
                        false,
                    )
                    .await?;
                (self.parse_vod(&gql, &master)?, rejected)
            }
            TwitchUrlType::Clip(slug) => {
                let (gql, rejected) = self
                    .fetch_gql(&ctx, &client_id, &Self::clip_gql_body(slug))
                    .await?;
                (self.parse_clip(&gql)?, rejected)
            }
            TwitchUrlType::Live(login) => {
                let (gql, rejected) = self
                    .fetch_gql(&ctx, &client_id, &Self::live_gql_body(login))
                    .await?;
                Self::check_live(&gql, login)?;
                let (token, sig) = Self::access_token(&gql, "streamPlaybackAccessToken")?;
                let logged_in = has_auth(&ctx) && !rejected;
                let master = self
                    .fetch_master(
                        &ctx,
                        &Self::usher_url("api/channel/hls", login, &token, &sig),
                        logged_in,
                        true,
                    )
                    .await?;
                (self.parse_live(&gql, login, &master)?, rejected)
            }
            _ => {
                return Err(ExtractError::UnsupportedUrl(
                    "Rota da Twitch ainda não suportada".to_string(),
                ))
            }
        };
        if auth_rejected {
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

/// Variantes do manifesto mestre, da melhor para a pior (o plano pega a primeira HLS). A
/// "Source" (grupo `chunked`) vem primeiro; "Audio Only" por último.
fn hls_formats(master_m3u8: &str, video_kind: MediaKind) -> Result<Vec<MediaFormat>, ExtractError> {
    if has_drm_key(master_m3u8) {
        return Err(ExtractError::DrmProtected(
            "Vídeo da Twitch protegido por DRM (chave SAMPLE-AES/KEYFORMAT no manifesto HLS)"
                .to_string(),
        ));
    }
    let master = match parse_hls_playlist(master_m3u8) {
        Ok(HlsPlaylist::Master(m)) => m,
        _ => {
            return Err(ExtractError::ExtractionFailed(
                "O manifesto HLS da Twitch veio vazio ou inválido".to_string(),
            ))
        }
    };
    let mut ranked: Vec<((u8, u32, u32, u64), MediaFormat)> = Vec::new();
    let mut used_ids = HashSet::new();
    for variant in &master.variants {
        let Ok(url) = MediaUrl::parse(&variant.uri) else {
            continue;
        };
        let group = variant.video_group.clone().unwrap_or_default();
        let name = rendition_name(&master, &group).unwrap_or_else(|| group.clone());
        let codecs = variant.codecs.clone().unwrap_or_default();
        let (vcodec, acodec) = split_codecs(&codecs);
        let is_audio = group == "audio_only" || (variant.resolution.is_none() && vcodec.is_none());
        let is_source = group == "chunked";
        let base_id = format!(
            "hls-{}",
            sanitize_id(if is_source { "source" } else { &name })
        );
        let mut fmt = MediaFormat::new(
            ensure_unique_format_id(base_id, &mut used_ids),
            "m3u8",
            if is_audio {
                MediaKind::Audio
            } else {
                video_kind.clone()
            },
            Protocol::Hls,
        );
        fmt.url = Some(url);
        fmt.bitrate = (variant.bandwidth > 0).then(|| Bitrate::from_bps(variant.bandwidth));
        fmt.vcodec = if is_audio { None } else { vcodec };
        fmt.acodec = acodec;
        let (w, h) = variant
            .resolution
            .as_ref()
            .map_or((0, 0), |r| (r.width as u32, r.height as u32));
        fmt.resolution = (!is_audio && w > 0 && h > 0).then(|| Resolution::new(w, h));
        let fps = variant
            .frame_rate
            .filter(|f| f.is_finite() && *f > 0.0)
            .unwrap_or(0.0);
        fmt.frame_rate = (fps > 0.0).then(|| FrameRate::new(fps as f32));
        fmt.quality_label = Some(if is_source {
            format!("{name} (Source)")
        } else {
            name.clone()
        });
        let height_rank = if is_audio { 0 } else { h };
        fmt.quality_score = (height_rank as i32)
            .saturating_mul(1000)
            .saturating_add(fps.round() as i32)
            .saturating_add(if is_source { 500 } else { 0 });
        let key = (
            u8::from(!is_audio) * 2 + u8::from(is_source && !is_audio),
            height_rank,
            fps.round() as u32,
            variant.bandwidth,
        );
        ranked.push((key, fmt));
    }
    if ranked.is_empty() {
        return Err(ExtractError::ExtractionFailed(
            "O manifesto HLS da Twitch não tem variantes".to_string(),
        ));
    }
    ranked.sort_by_key(|(key, _)| std::cmp::Reverse(*key));
    Ok(ranked.into_iter().map(|(_, f)| f).collect())
}

fn rendition_name(master: &HlsMasterPlaylist, group: &str) -> Option<String> {
    master
        .renditions
        .iter()
        .find(|r| r.media_type == HlsMediaType::Video && r.group_id == group)
        .map(|r| r.name.clone())
        .filter(|n| !n.trim().is_empty())
}

fn split_codecs(codecs: &str) -> (Option<String>, Option<String>) {
    let mut vcodec = None;
    let mut acodec = None;
    for c in codecs.split(',').map(str::trim).filter(|c| !c.is_empty()) {
        let lower = c.to_ascii_lowercase();
        if lower.starts_with("mp4a") || lower.starts_with("opus") || lower.starts_with("ac-3") {
            acodec.get_or_insert_with(|| c.to_string());
        } else {
            vcodec.get_or_insert_with(|| c.to_string());
        }
    }
    (vcodec, acodec)
}

/// `#EXT-X-KEY`/`#EXT-X-SESSION-KEY` com SAMPLE-AES ou KEYFORMAT de DRM (Widevine, PlayReady,
/// FairPlay). AES-128 comum não é DRM.
fn has_drm_key(m3u8: &str) -> bool {
    m3u8.lines().map(str::trim).any(|line| {
        let upper = line.to_ascii_uppercase();
        (upper.starts_with("#EXT-X-KEY:") || upper.starts_with("#EXT-X-SESSION-KEY:"))
            && (upper.contains("METHOD=SAMPLE-AES")
                || (upper.contains("KEYFORMAT=") && !upper.contains("KEYFORMAT=\"IDENTITY\"")))
    })
}

/// MP4 diretos do clipe (paisagem primeiro; retrato com prioridade menor).
fn clip_formats(clip: &Value, token_query: &str) -> Vec<MediaFormat> {
    let mut formats = Vec::new();
    let mut seen = HashSet::new();
    let mut used_ids = HashSet::new();
    let assets = clip.get("assets").and_then(Value::as_array);
    let mut groups: Vec<(bool, &Value)> = Vec::new();
    match assets {
        Some(list) if !list.is_empty() => {
            for (idx, asset) in list.iter().enumerate() {
                let portrait = idx > 0
                    && asset
                        .get("aspectRatio")
                        .and_then(Value::as_f64)
                        .is_some_and(|r| r < 1.0);
                if let Some(q) = asset.get("videoQualities") {
                    groups.push((portrait, q));
                }
            }
        }
        _ => {}
    }
    if let Some(q) = clip.get("videoQualities") {
        groups.push((false, q));
    }
    for (portrait, qualities) in groups {
        for q in qualities.as_array().into_iter().flatten() {
            let Some(src) = q.get("sourceURL").and_then(Value::as_str) else {
                continue;
            };
            if !seen.insert(src.to_string()) {
                continue;
            }
            let sep = if src.contains('?') { '&' } else { '?' };
            let Ok(url) = MediaUrl::parse(&format!("{src}{sep}{token_query}")) else {
                continue;
            };
            let height = q
                .get("quality")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let fps = q
                .get("frameRate")
                .and_then(Value::as_f64)
                .filter(|f| f.is_finite() && *f > 0.0);
            let base = if portrait {
                format!("portrait-{height}")
            } else {
                format!("mp4-{height}")
            };
            let mut fmt = MediaFormat::new(
                ensure_unique_format_id(base, &mut used_ids),
                "mp4",
                MediaKind::Video,
                Protocol::Direct,
            );
            fmt.url = Some(url);
            fmt.vcodec = Some("h264".to_string());
            fmt.acodec = Some("aac".to_string());
            fmt.frame_rate = fps.map(|f| FrameRate::new(f as f32));
            fmt.quality_label = (height > 0).then(|| {
                if portrait {
                    format!("{height}p (retrato)")
                } else {
                    format!("{height}p")
                }
            });
            // Sem largura no GraphQL: a altura vai em `quality_score`; a resolução fica vazia
            // para não inventar a largura.
            fmt.quality_score = if portrait {
                height as i32
            } else {
                (height as i32).saturating_mul(1000)
            };
            formats.push(fmt);
        }
    }
    formats.sort_by_key(|f| std::cmp::Reverse(f.quality_score));
    formats
}

// ============================================================================
// Erros
// ============================================================================

enum GqlError {
    /// HTTP 400/401: o GraphQL recusou o Client-ID ou o token de login.
    Unauthorized,
    Other(ExtractError),
}

fn check_gql_errors(gql: &Value) -> Result<(), ExtractError> {
    if let Some(err) = gql
        .get("errors")
        .and_then(Value::as_array)
        .and_then(|e| e.first())
    {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("erro sem mensagem");
        let lower = msg.to_ascii_lowercase();
        if lower.contains("rate limit") || lower.contains("too many") {
            return Err(rate_limited_error(None));
        }
        if lower.contains("unauthorized") || lower.contains("authenticat") {
            return Err(ExtractError::AuthenticationRequired(
                "A Twitch pediu login para este conteúdo. Use --cookies com um arquivo Netscape de uma conta da Twitch"
                    .to_string(),
            ));
        }
        return Err(ExtractError::ExtractionFailed(format!(
            "O GraphQL da Twitch respondeu com erro: {}",
            clean_title(Some(msg)).unwrap_or_default()
        )));
    }
    Ok(())
}

/// `(value, signature)` de um objeto de token de reprodução.
fn token_from(token: Option<&Value>) -> Result<(String, String), ExtractError> {
    let missing = || {
        ExtractError::ExtractionFailed("A Twitch não devolveu o token de reprodução".to_string())
    };
    let token = token.filter(|t| t.is_object()).ok_or_else(missing)?;
    let value = token.get("value").and_then(Value::as_str);
    let signature = token.get("signature").and_then(Value::as_str);
    match (value, signature) {
        (Some(v), Some(s)) if !v.is_empty() && !s.is_empty() => {
            check_token_authorization(v)?;
            Ok((v.to_string(), s.to_string()))
        }
        _ => Err(missing()),
    }
}

/// `authorization.forbidden` dentro do token de reprodução (conteúdo restrito por região,
/// por idade ou só para inscritos).
fn check_token_authorization(token_value: &str) -> Result<(), ExtractError> {
    let Ok(json) = serde_json::from_str::<Value>(token_value) else {
        return Ok(());
    };
    if json
        .pointer("/authorization/forbidden")
        .and_then(Value::as_bool)
        == Some(true)
    {
        let reason = json
            .pointer("/authorization/reason")
            .and_then(Value::as_str)
            .map(|r| clean_title(Some(r)).unwrap_or_default())
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| "não informado".to_string());
        return Err(ExtractError::AuthenticationRequired(format!(
            "A Twitch negou a reprodução deste conteúdo (motivo: {reason})"
        )));
    }
    Ok(())
}

fn usher_error(response: &ExtractorHttpResponse, logged_in: bool, live: bool) -> ExtractError {
    let json = serde_json::from_slice::<Value>(&response.body).ok();
    let info = json
        .as_ref()
        .and_then(|j| j.get(0).or(Some(j)))
        .filter(|v| v.is_object());
    let code = info
        .and_then(|i| i.get("error_code"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if response.status_code == 403
        && matches!(
            code,
            "vod_manifest_restricted" | "unauthorized_entitlements"
        )
    {
        return ExtractError::AuthenticationRequired(if logged_in {
            "Sua conta da Twitch não tem acesso a este conteúdo só para inscritos".to_string()
        } else {
            "Conteúdo da Twitch só para inscritos: use --cookies com um arquivo Netscape de uma conta inscrita no canal"
                .to_string()
        });
    }
    match response.status_code {
        404 if live => ExtractError::ExtractionFailed(
            "O canal não está ao vivo agora na Twitch (o manifesto não existe)".to_string(),
        ),
        404 | 410 => vod_not_found_error(),
        403 if !code.is_empty() => ExtractError::ExtractionFailed(format!(
            "A Twitch recusou o manifesto do vídeo ({})",
            sanitize_id(code)
        )),
        _ => http_status_error(response, "o manifesto do vídeo"),
    }
}

fn http_status_error(response: &ExtractorHttpResponse, what: &str) -> ExtractError {
    match response.status_code {
        404 => {
            ExtractError::ExtractionFailed(format!("A Twitch respondeu HTTP 404 ao pedir {what}"))
        }
        429 => rate_limited_error(response.header("retry-after")),
        500..=599 => ExtractError::Core(SavorError::network(
            "TWITCH_SERVER_ERROR",
            format!(
                "A Twitch respondeu com erro de servidor (HTTP {}) ao pedir {what}",
                response.status_code
            ),
        )),
        other => ExtractError::ExtractionFailed(format!(
            "A Twitch respondeu HTTP {other} ao pedir {what}"
        )),
    }
}

fn client_id_refused_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "O GraphQL da Twitch recusou o Client-ID lido da página (HTTP 400/401); o site pode ter mudado"
            .to_string(),
    )
}

fn vod_not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed("VOD da Twitch não encontrado ou removido".to_string())
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let message = match retry_after.and_then(sanitize_retry_after) {
        Some(w) => format!("A Twitch limitou os pedidos (HTTP 429). Tente de novo depois de {w}"),
        None => "A Twitch limitou os pedidos (HTTP 429). Tente de novo mais tarde".to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("TWITCH_RATE_LIMITED", message))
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

fn refuse_unsupported_route(route: &TwitchUrlType) -> Result<(), ExtractError> {
    let msg = match route {
        TwitchUrlType::ChannelVideos(_) => {
            "Lista de vídeos de canal da Twitch ainda não suportada; use o endereço de um vídeo (/videos/<id>)"
        }
        TwitchUrlType::Collection(_) => {
            "Coleção da Twitch ainda não suportada; use o endereço de um vídeo (/videos/<id>)"
        }
        TwitchUrlType::OtherChannelPage(_) => {
            "Esta página de canal da Twitch ainda não é suportada; use um vídeo, um clipe ou o canal ao vivo"
        }
        _ => return Ok(()),
    };
    Err(ExtractError::UnsupportedUrl(msg.to_string()))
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

// ============================================================================
// Utilidades
// ============================================================================

fn has_auth(ctx: &ExtractContext<'_>) -> bool {
    ctx.cookies
        .cookie_header_for_url(GQL_URL)
        .and_then(|h| cookie_value(&h, "auth-token"))
        .is_some()
}

/// Valor de um cookie num cabeçalho `Cookie` (`a=1; b=2`), só se for texto seguro.
fn cookie_value(header: &str, name: &str) -> Option<String> {
    header.split(';').find_map(|pair| {
        let (k, v) = pair.trim().split_once('=')?;
        (k.trim() == name)
            .then(|| v.trim().to_string())
            .filter(|v| {
                !v.is_empty()
                    && v.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            })
    })
}

fn gql_body(query: &str, variables: Value) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "query": query, "variables": variables }))
        .unwrap_or_default()
}

fn canonical(raw: &str) -> Result<CanonicalUrl, ExtractError> {
    CanonicalUrl::parse(raw)
        .map_err(|e| ExtractError::ExtractionFailed(format!("URL canônica inválida: {e}")))
}

fn creator_of(user: Option<&Value>) -> Option<CreatorInfo> {
    let user = user?;
    let login = user
        .get("login")
        .and_then(Value::as_str)
        .and_then(valid_login)?;
    let name = user
        .get("displayName")
        .and_then(Value::as_str)
        .filter(|n| !n.trim().is_empty())
        .unwrap_or(&login)
        .to_string();
    Some(CreatorInfo {
        name,
        id: user.get("id").and_then(Value::as_str).map(str::to_string),
        url: CanonicalUrl::parse(&format!("https://www.twitch.tv/{login}")).ok(),
    })
}

fn thumbnail(url: &str, id: &str) -> Option<Thumbnail> {
    Some(Thumbnail {
        url: MediaUrl::parse(url).ok()?,
        resolution: None,
        id: Some(id.to_string()),
    })
}

fn is_twitch_host(host: &str) -> bool {
    SUPPORTED_HOSTS.contains(&host)
}

fn valid_vod_id(raw: &str) -> Option<String> {
    let id = raw.trim().trim_start_matches(['v', 'V']);
    ((1..=20).contains(&id.len()) && id.chars().all(|c| c.is_ascii_digit())).then(|| id.to_string())
}

fn valid_slug(raw: &str) -> Option<String> {
    let s = raw.trim();
    ((1..=128).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    .then(|| s.to_string())
}

fn valid_login(raw: &str) -> Option<String> {
    let s = raw.trim().to_ascii_lowercase();
    ((1..=25).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .then_some(s)
}

/// Rotas de sistema da Twitch que não são canais.
fn is_reserved_system_route(segment: &str) -> bool {
    matches!(
        segment,
        "directory"
            | "downloads"
            | "turbo"
            | "p"
            | "settings"
            | "wallet"
            | "inventory"
            | "subscriptions"
            | "drops"
            | "jobs"
            | "security"
            | "legal"
            | "creatorcamp"
            | "login"
            | "signup"
            | "search"
            | "prime"
            | "about"
            | "team"
            | "following"
            | "friends"
            | "messages"
            | "store"
            | "broadcast"
            | "moderator"
            | "popout"
            | "embed"
    )
}

fn clean_title(raw: Option<&str>) -> Option<String> {
    let collapsed = raw?
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() {
        return None;
    }
    Some(if collapsed.chars().count() <= MAX_TITLE_CHARS {
        collapsed
    } else {
        collapsed
            .chars()
            .take(MAX_TITLE_CHARS)
            .collect::<String>()
            .trim_end()
            .to_string()
    })
}

fn sanitize_id(raw: &str) -> String {
    let s: String = raw
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(40)
        .collect();
    if s.is_empty() {
        "x".to_string()
    } else {
        s
    }
}

/// Codifica para query string (tudo que não é `A-Z a-z 0-9 - _ . ~` vira `%XX`).
fn percent_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() * 3);
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn ensure_unique_format_id(base: String, used: &mut HashSet<String>) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|candidate| used.insert(candidate.clone()))
        .unwrap_or(base)
}
