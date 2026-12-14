#![deny(unsafe_code)]

//! Extrator do Vimeo (`vimeo.com`, `player.vimeo.com`).
//!
//! Lê a página do player (`https://player.vimeo.com/video/<id>`, com `?h=<código>` no vídeo não
//! listado). Ela traz `window.playerConfig = {...}` com o título, o dono e os endereços da mídia.
//! A página `vimeo.com/<id>` NÃO é usada: em 30/11/2026 ela devolvia um desafio do Cloudflare
//! ("confirme que é humano") para o Savor.
//!
//! **Mídia (medido em 30/11/2026):** sem arquivo progressivo (`request.files.progressive` vazio);
//! o vídeo vem em HLS fMP4 (`EXT-X-MAP`) com o áudio numa lista HLS separada. O extrator lê a
//! master HLS e devolve cada lista de MÍDIA como um formato: vídeo sem áudio + áudio. O Savor
//! baixa os dois e junta com o ffmpeg (`MergeVideoAudio`, em `savor-core`). Arquivo progressivo,
//! se o Vimeo voltar a mandar, vira formato direto.
//!
//! **Recusas (sem contorno):**
//! - DRM (lista HLS com `EXT-X-KEY` `SAMPLE-AES`/FairPlay/Widevine) → `DrmProtected` (código 5).
//!   Ex.: o vídeo oficial `76979871`, que o próprio yt-dlp 2026.11.23 também não baixa.
//! - 401 "We couldn't verify the security of your connection": o Vimeo exige um cliente que se
//!   pareça com um navegador. O Savor não se passa por navegador → `VIMEO_CONNECTION_CHECK`
//!   (código 5).
//! - Vídeo com senha (`view == 4`) → `AuthenticationRequired` (código 4).
//! - Vídeo que só toca no site que o incorpora (403 "privacy settings") → `UnsupportedUrl`.
//! - Canal, showcase/álbum, grupo, perfil, evento ao vivo, On Demand → `UnsupportedUrl`
//!   (código 2, "ainda não suportado").
//!
//! **Cookies (S0189):** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido da página do
//! player (`player.vimeo.com`), nunca para o CDN (`vimeocdn.com`), nunca em
//! `MediaFormat.http_headers`. Medido em 30/11/2026: com um cookie de sessão `vimeo` inventado, o
//! player responde 200 normalmente e marca `user.logged_in: 0` (ignora a sessão). Então:
//! - sessão `vimeo` enviada e `logged_in` diferente de 1 → o vídeo abriu sem login; o recurso sai
//!   com o aviso `cookies_expired_warning`;
//! - página recusada com cookies (401/403 sem texto conhecido, ou ida para o login) → UMA nova
//!   tentativa SEM cookies; se abrir, sai com o aviso; se não, `AuthenticationRequired` (código 4)
//!   pedindo um `cookies.txt` novo. No máximo 2 pedidos à página, sem laço.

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
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};
use savor_media::hls::model::{HlsMasterPlaylist, HlsMediaType, HlsPlaylist};
use savor_media::hls::parser::parse_hls_playlist;

const SUPPORTED_HOSTS: [&str; 4] = [
    "vimeo.com",
    "www.vimeo.com",
    "player.vimeo.com",
    "m.vimeo.com",
];

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
const MAX_TITLE_CHARS: usize = 200;
const CONNECTION_CHECK_TEXT: &str = "verify the security of your connection";
const PRIVACY_EMBED_TEXT: &str = "cannot be played here";

/// Chave em `extra_metadata`: os cookies do Vimeo não foram aceitos e o vídeo abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do Vimeo não foram aceitos (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_REJECTED_ERROR_MSG: &str =
    "o Vimeo recusou o vídeo com os cookies (sessão vencida ou inválida) e também sem login; exporte de novo o cookies.txt de uma conta do Vimeo";

/// Rotas do Vimeo reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VimeoUrlType {
    /// Vídeo (`/<id>`, `/<id>/<código>`, `player.vimeo.com/video/<id>?h=<código>`, vídeo dentro
    /// de canal, grupo, showcase ou álbum). `hash` é o código do vídeo não listado.
    Video { id: String, hash: Option<String> },
    /// Canal (`/channels/<nome>`), recusado por enquanto.
    Channel(String),
    /// Showcase ou álbum (`/showcase/<id>`, `/album/<id>`), recusado por enquanto.
    Showcase(String),
    /// Grupo (`/groups/<nome>`), recusado por enquanto.
    Group(String),
    /// Evento ao vivo (`/event/<id>`), recusado por enquanto.
    Live(String),
    /// Perfil (`/<usuário>`), recusado por enquanto.
    User(String),
    /// Vimeo On Demand (`/ondemand/<nome>`), recusado por enquanto.
    OnDemand(String),
}

/// Extrator do Vimeo.
#[derive(Debug, Clone)]
pub struct VimeoExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for VimeoExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl VimeoExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("vimeo")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "Vimeo Extractor", "1.0.0", supported_hosts);
        Ok(Self { descriptor })
    }

    /// Cria o extrator (descritor vazio se algo der errado, sem pânico).
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Vimeo Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Classifica uma URL do Vimeo.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<VimeoUrlType> {
        let parsed = url.as_url();
        let host = parsed.host_str()?.to_ascii_lowercase();
        if !is_vimeo_host(&host) {
            return None;
        }
        let segments: Vec<String> = parsed
            .path_segments()
            .map(|s| {
                s.filter(|p| !p.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let seg = |i: usize| segments.get(i).map(String::as_str);
        let query_hash = parsed
            .query_pairs()
            .find(|(k, _)| k == "h")
            .and_then(|(_, v)| valid_hash(&v));
        let video = |id: &str, hash: Option<String>| {
            valid_video_id(id).map(|id| VimeoUrlType::Video {
                id,
                hash: hash.or_else(|| query_hash.clone()),
            })
        };

        if host == "player.vimeo.com" {
            return match (seg(0), seg(1)) {
                (Some("video"), Some(id)) => video(id, None),
                _ => None,
            };
        }

        let first = seg(0)?.to_ascii_lowercase();
        match first.as_str() {
            "channels" => match seg(2) {
                Some(id) if valid_video_id(id).is_some() => video(id, None),
                _ => seg(1).map(|c| VimeoUrlType::Channel(c.to_string())),
            },
            "groups" => match (seg(2), seg(3)) {
                (Some(v), Some(id)) if v.eq_ignore_ascii_case("videos") => video(id, None),
                _ => seg(1).map(|g| VimeoUrlType::Group(g.to_string())),
            },
            "showcase" | "album" => match (seg(2), seg(3)) {
                (Some(v), Some(id)) if v.eq_ignore_ascii_case("video") => video(id, None),
                _ => seg(1).map(|s| VimeoUrlType::Showcase(s.to_string())),
            },
            "event" => seg(1).map(|e| VimeoUrlType::Live(e.to_string())),
            "ondemand" => seg(1).map(|o| VimeoUrlType::OnDemand(o.to_string())),
            _ if valid_video_id(&first).is_some() => video(&first, seg(1).and_then(valid_hash)),
            _ if is_reserved_route(&first) => None,
            _ => Some(VimeoUrlType::User(seg(0)?.to_string())),
        }
    }

    /// Endereço da página do player para um vídeo.
    pub fn player_url(id: &str, hash: Option<&str>) -> String {
        match hash {
            Some(h) => format!("https://player.vimeo.com/video/{id}?h={h}"),
            None => format!("https://player.vimeo.com/video/{id}"),
        }
    }

    /// Lê o `window.playerConfig` de uma página do player. `None` se não houver.
    pub fn player_config_from_html(html: &str) -> Option<Value> {
        let start = html.find("playerConfig")?;
        let rest = &html[start + "playerConfig".len()..];
        let rest = rest.trim_start().strip_prefix('=')?.trim_start();
        serde_json::Deserializer::from_str(rest)
            .into_iter::<Value>()
            .next()?
            .ok()
            .filter(Value::is_object)
    }

    /// Master HLS indicada pela configuração (CDN padrão; `avc_url`, que fica só com H.264,
    /// antes de `url`).
    pub fn hls_master_url(config: &Value) -> Option<String> {
        let hls = config.pointer("/request/files/hls")?;
        let cdns = hls.get("cdns")?.as_object()?;
        let cdn = hls
            .get("default_cdn")
            .and_then(Value::as_str)
            .and_then(|name| cdns.get(name))
            .or_else(|| cdns.values().next())?;
        ["avc_url", "url"]
            .iter()
            .find_map(|k| cdn.get(*k).and_then(Value::as_str))
            .filter(|u| u.starts_with("https://"))
            .map(str::to_string)
    }

    /// Primeira lista de mídia de vídeo da master (para conferir DRM sem baixar a mídia).
    pub fn first_media_playlist_url(master_url: &str, master_text: &str) -> Option<String> {
        match parse_hls_playlist(master_text).ok()? {
            HlsPlaylist::Master(master) => {
                let uri = &master.variants.first()?.uri;
                absolute_url(master_url, uri)
            }
            HlsPlaylist::Media(_) => Some(master_url.to_string()),
        }
    }

    /// Monta o recurso a partir da configuração do player (já baixada), da master HLS e de uma
    /// lista de mídia de amostra (para DRM). Não acessa a rede.
    pub fn parse_player_config(
        &self,
        config: &Value,
        requested_hash: Option<&str>,
        master: Option<(&str, &str)>,
        media_sample: Option<&str>,
    ) -> Result<ResolvedResource, ExtractError> {
        if config.get("view").and_then(Value::as_u64) == Some(4) {
            return Err(ExtractError::AuthenticationRequired(
                "Este vídeo do Vimeo é protegido por senha; o Savor ainda não envia senha de vídeo"
                    .to_string(),
            ));
        }
        let video = config
            .get("video")
            .filter(|v| v.is_object())
            .ok_or_else(|| {
                ExtractError::ExtractionFailed(
                    "Configuração do player do Vimeo sem dados do vídeo".to_string(),
                )
            })?;
        let id = video
            .get("id")
            .and_then(id_string)
            .and_then(|s| valid_video_id(&s))
            .ok_or_else(|| {
                ExtractError::ExtractionFailed("Vídeo do Vimeo sem id válido".to_string())
            })?;
        if let Some(status) = video.pointer("/live_event/status").and_then(Value::as_str) {
            if matches!(status, "pending" | "active" | "started") {
                return Err(ExtractError::UnsupportedUrl(
                    "Transmissão ao vivo do Vimeo ainda não suportada".to_string(),
                ));
            }
        }
        if let Some(sample) = media_sample {
            check_hls_drm(sample)?;
        }
        if let Some((_, master_text)) = master {
            check_hls_drm(master_text)?;
        }

        let mut formats = progressive_formats(config);
        if let Some((master_url, master_text)) = master {
            formats.extend(hls_formats(master_url, master_text)?);
        }
        if formats.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "Nenhum formato reproduzível encontrado neste vídeo do Vimeo".to_string(),
            ));
        }
        sort_best_first(&mut formats);

        let hash = video
            .get("unlisted_hash")
            .and_then(Value::as_str)
            .and_then(valid_hash)
            .or_else(|| requested_hash.and_then(valid_hash));
        let canonical = match &hash {
            Some(h) => format!("https://vimeo.com/{id}/{h}"),
            None => format!("https://vimeo.com/{id}"),
        };
        let canonical_url = CanonicalUrl::parse(&canonical)
            .map_err(|e| ExtractError::ExtractionFailed(format!("URL do vídeo inválida: {e}")))?;
        let title = video
            .get("title")
            .and_then(Value::as_str)
            .map(clean_title)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("Vídeo do Vimeo {id}"));
        let platform_id = PlatformId::parse("vimeo")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(&id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;

        let mut extra = serde_json::json!({
            "duration": video.get("duration").and_then(Value::as_f64),
            "privacy": video.get("privacy").and_then(Value::as_str),
            "unlisted": hash.is_some(),
        });
        if let (Some(obj), Some(fps)) = (
            extra.as_object_mut(),
            video.get("fps").and_then(Value::as_f64),
        ) {
            obj.insert("fps".to_string(), serde_json::json!(fps));
        }
        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical_url)
            .kind(MediaKind::Video)
            .title(title)
            .extra_metadata(extra);
        if let Some(creator) = creator_of(video) {
            builder = builder.creator(creator);
        }
        if let Some(thumb) = thumbnail_of(video) {
            builder = builder.add_thumbnail(thumb);
        }
        for fmt in formats {
            builder = builder.add_format(fmt);
        }
        builder.build()
    }

    async fn get(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
        accept: Option<&str>,
        cookie: Option<&str>,
    ) -> Result<savor_extractor_sdk::ExtractorHttpResponse, ExtractError> {
        let mut request = ExtractorHttpRequest::get(url)
            .with_header("user-agent", ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT));
        if let Some(a) = accept {
            request = request.with_header("accept", a);
        }
        if let Some(c) = cookie {
            request = request.with_header("cookie", c);
        }
        if let Some(timeout) = ctx.timeout {
            request = request.with_timeout(timeout);
        }
        ctx.http.get(request).await
    }

    /// Baixa a configuração do player. Devolve também se os cookies não foram aceitos (aviso de
    /// cookie vencido). Ver "Cookies" no doc do módulo: no máximo 2 pedidos, sem laço.
    async fn fetch_player_config(
        &self,
        ctx: &ExtractContext<'_>,
        player_url: &str,
    ) -> Result<(Value, bool), ExtractError> {
        let cookie = ctx
            .cookies
            .cookie_header_for_url(player_url)
            .filter(|c| !c.trim().is_empty());
        match self.fetch_page(ctx, player_url, cookie.as_deref()).await {
            Ok(config) => {
                let ignored = cookie.as_deref().is_some_and(has_session_cookie)
                    && config.pointer("/user/logged_in").and_then(Value::as_u64) != Some(1);
                Ok((config, ignored))
            }
            Err(PageError::Other(err)) => Err(err),
            Err(PageError::Refused(err)) if cookie.is_none() => Err(err),
            Err(PageError::Refused(_)) => match self.fetch_page(ctx, player_url, None).await {
                Ok(config) => Ok((config, true)),
                Err(PageError::Other(err)) => Err(err),
                Err(PageError::Refused(_)) => Err(ExtractError::AuthenticationRequired(
                    COOKIES_REJECTED_ERROR_MSG.to_string(),
                )),
            },
        }
    }

    /// Um pedido à página do player, com ou sem cookie.
    async fn fetch_page(
        &self,
        ctx: &ExtractContext<'_>,
        player_url: &str,
        cookie: Option<&str>,
    ) -> Result<Value, PageError> {
        let response = self
            .get(ctx, player_url, Some(HTML_ACCEPT), cookie)
            .await
            .map_err(PageError::Other)?;
        if is_login_url(&response.final_url) {
            return Err(PageError::Refused(ExtractError::AuthenticationRequired(
                "O Vimeo pediu login para este vídeo".to_string(),
            )));
        }
        let body = String::from_utf8_lossy(&response.body);
        let result = match response.status_code {
            200..=299 => Self::player_config_from_html(&body).ok_or_else(|| {
                ExtractError::ExtractionFailed(
                    "A página do player do Vimeo veio sem a configuração do vídeo".to_string(),
                )
            }),
            401 | 403 if body.contains(CONNECTION_CHECK_TEXT) => Err(connection_check_error()),
            403 if body.contains(PRIVACY_EMBED_TEXT) => Err(ExtractError::UnsupportedUrl(
                "Este vídeo do Vimeo só toca no site que o incorpora (restrição do dono); ainda não suportado"
                    .to_string(),
            )),
            404 => Err(not_found_error()),
            403 => {
                return Err(PageError::Refused(ExtractError::ExtractionFailed(
                    "O Vimeo informou que este vídeo não está disponível (HTTP 403)".to_string(),
                )))
            }
            401 => {
                return Err(PageError::Refused(ExtractError::AuthenticationRequired(
                    "O Vimeo exige login para este vídeo (HTTP 401)".to_string(),
                )))
            }
            429 => Err(rate_limited_error(response.header("retry-after"))),
            500..=599 => Err(ExtractError::Core(SavorError::network(
                "VIMEO_SERVER_ERROR",
                format!(
                    "O Vimeo respondeu com erro de servidor (HTTP {})",
                    response.status_code
                ),
            ))),
            other => Err(ExtractError::ExtractionFailed(format!(
                "O Vimeo respondeu HTTP {other} ao pedir o player"
            ))),
        };
        result.map_err(PageError::Other)
    }

    /// Baixa um texto do CDN de mídia (master ou lista de mídia HLS), sem cookie.
    async fn fetch_cdn_text(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
    ) -> Result<String, ExtractError> {
        // CDN de mídia: nunca leva cookie.
        let response = self.get(ctx, url, None, None).await?;
        if !response.is_success() {
            return Err(ExtractError::Core(SavorError::network(
                "VIMEO_CDN_ERROR",
                format!(
                    "O CDN do Vimeo respondeu HTTP {} ao pedir a lista HLS",
                    response.status_code
                ),
            )));
        }
        Ok(String::from_utf8_lossy(&response.body).into_owned())
    }
}

#[async_trait]
impl Extractor for VimeoExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let Some(host) = url.as_url().host_str() else {
            return MatchScore::None;
        };
        if !is_vimeo_host(&host.to_ascii_lowercase()) {
            return MatchScore::None;
        }
        match Self::parse_url_type(url) {
            Some(VimeoUrlType::Video { .. }) => MatchScore::Exact(100),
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
                "URL do Vimeo não suportada: {}",
                sanitize_url_for_tracing(url.as_str())
            ))
        })?;
        let (id, hash) = match route {
            VimeoUrlType::Video { id, hash } => (id, hash),
            VimeoUrlType::Channel(_) => return Err(refused_route("Canal")),
            VimeoUrlType::Showcase(_) => return Err(refused_route("Showcase ou álbum")),
            VimeoUrlType::Group(_) => return Err(refused_route("Grupo")),
            VimeoUrlType::Live(_) => return Err(refused_route("Evento ao vivo")),
            VimeoUrlType::User(_) => return Err(refused_route("Perfil")),
            VimeoUrlType::OnDemand(_) => return Err(refused_route("Vimeo On Demand")),
        };
        let (config, cookies_ignored) = self
            .fetch_player_config(&ctx, &Self::player_url(&id, hash.as_deref()))
            .await?;
        // Senha e transmissão ao vivo são recusadas antes de qualquer pedido ao CDN.
        if config.get("view").and_then(Value::as_u64) == Some(4) {
            return self.parse_player_config(&config, hash.as_deref(), None, None);
        }
        let master_url = Self::hls_master_url(&config);
        let (master_text, sample) = match &master_url {
            Some(murl) => {
                let text = self.fetch_cdn_text(&ctx, murl).await?;
                let sample = match Self::first_media_playlist_url(murl, &text) {
                    Some(surl) if surl != *murl => Some(self.fetch_cdn_text(&ctx, &surl).await?),
                    _ => None,
                };
                (Some(text), sample)
            }
            None => (None, None),
        };
        let master = master_url.as_deref().zip(master_text.as_deref());
        let mut resource =
            self.parse_player_config(&config, hash.as_deref(), master, sample.as_deref())?;
        if cookies_ignored {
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

/// Arquivos MP4 progressivos (com áudio), se o Vimeo mandar.
fn progressive_formats(config: &Value) -> Vec<MediaFormat> {
    let Some(list) = config
        .pointer("/request/files/progressive")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut used = HashSet::new();
    list.iter()
        .filter_map(|item| {
            let url = MediaUrl::parse(item.get("url")?.as_str()?).ok()?;
            let w = item.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
            let h = item.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
            let quality = item
                .get("quality")
                .and_then(Value::as_str)
                .filter(|q| q.chars().all(|c| c.is_ascii_alphanumeric()))
                .map(str::to_string)
                .unwrap_or_else(|| format!("{h}p"));
            let mut fmt = MediaFormat::new(
                unique_id(format!("http-{quality}"), &mut used),
                "mp4",
                MediaKind::Video,
                Protocol::Direct,
            );
            fmt.url = Some(url);
            fmt.vcodec = Some("h264".to_string());
            fmt.acodec = Some("aac".to_string());
            fmt.resolution = (w > 0 && h > 0).then(|| Resolution::new(w, h));
            fmt.frame_rate = item
                .get("fps")
                .and_then(Value::as_f64)
                .filter(|f| *f > 0.0 && f.is_finite())
                .map(|f| FrameRate::new(f as f32));
            fmt.quality_label = (h > 0).then(|| format!("{h}p"));
            fmt.quality_score = (h as i32).saturating_mul(1000);
            Some(fmt)
        })
        .collect()
}

/// Cada lista de mídia da master vira um formato: vídeo (sem áudio quando a variante aponta um
/// grupo de áudio separado) e áudio.
fn hls_formats(master_url: &str, master_text: &str) -> Result<Vec<MediaFormat>, ExtractError> {
    let master: HlsMasterPlaylist = match parse_hls_playlist(master_text) {
        Ok(HlsPlaylist::Master(m)) => m,
        Ok(HlsPlaylist::Media(_)) | Err(_) => {
            return Err(ExtractError::ExtractionFailed(
                "A lista HLS do Vimeo não é uma master válida".to_string(),
            ))
        }
    };
    let audio_groups: HashSet<&str> = master
        .renditions
        .iter()
        .filter(|r| r.media_type == HlsMediaType::Audio && r.uri.is_some())
        .map(|r| r.group_id.as_str())
        .collect();
    let mut used = HashSet::new();
    let mut seen = HashSet::new();
    let mut formats = Vec::new();

    for variant in &master.variants {
        let Some(url) = absolute_url(master_url, &variant.uri) else {
            continue;
        };
        if !seen.insert(url.clone()) {
            continue;
        }
        let Ok(media_url) = MediaUrl::parse(&url) else {
            continue;
        };
        let (vcodec, acodec) = split_codecs(variant.codecs.as_deref());
        let separate_audio = variant
            .audio_group
            .as_deref()
            .is_some_and(|g| audio_groups.contains(g));
        let (w, h) = variant
            .resolution
            .map_or((0, 0), |r| (r.width as u32, r.height as u32));
        let bps = variant.average_bandwidth.unwrap_or(variant.bandwidth);
        let mut fmt = MediaFormat::new(
            unique_id(
                if h > 0 {
                    format!("hls-{h}p")
                } else {
                    format!("hls-{}", bps / 1000)
                },
                &mut used,
            ),
            "mp4",
            MediaKind::Video,
            Protocol::Hls,
        );
        fmt.url = Some(media_url);
        fmt.vcodec = vcodec.or_else(|| Some("h264".to_string()));
        fmt.acodec = if separate_audio { None } else { acodec };
        fmt.resolution = (w > 0 && h > 0).then(|| Resolution::new(w, h));
        fmt.bitrate = (bps > 0).then(|| Bitrate::from_bps(bps));
        fmt.frame_rate = variant
            .frame_rate
            .filter(|f| *f > 0.0 && f.is_finite())
            .map(|f| FrameRate::new(f as f32));
        fmt.quality_label = (h > 0).then(|| format!("{w}x{h}"));
        let kbps = (bps / 1000).min(999) as i32;
        fmt.quality_score = (h as i32).saturating_mul(1000).saturating_add(kbps);
        formats.push(fmt);
    }

    for rendition in master
        .renditions
        .iter()
        .filter(|r| r.media_type == HlsMediaType::Audio)
    {
        let Some(url) = rendition
            .uri
            .as_deref()
            .and_then(|u| absolute_url(master_url, u))
        else {
            continue;
        };
        if !seen.insert(url.clone()) {
            continue;
        }
        let Ok(media_url) = MediaUrl::parse(&url) else {
            continue;
        };
        let acodec = master
            .variants
            .iter()
            .filter(|v| v.audio_group.as_deref() == Some(rendition.group_id.as_str()))
            .find_map(|v| split_codecs(v.codecs.as_deref()).1)
            .unwrap_or_else(|| "mp4a.40.2".to_string());
        let group = rendition.group_id.to_ascii_lowercase();
        let score = if group.contains("high") {
            3
        } else if group.contains("medium") {
            2
        } else {
            1
        };
        let safe_group: String = group
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        let mut fmt = MediaFormat::new(
            unique_id(format!("hls-{safe_group}"), &mut used),
            "m4a",
            MediaKind::Audio,
            Protocol::Hls,
        );
        fmt.url = Some(media_url);
        fmt.vcodec = None;
        fmt.acodec = Some(acodec);
        fmt.extra = rendition
            .language
            .as_ref()
            .map(|lang| serde_json::json!({ "language": lang }));
        fmt.quality_label = Some(rendition.group_id.clone());
        fmt.quality_score = score;
        formats.push(fmt);
    }
    Ok(formats)
}

/// Vídeo do maior para o menor, depois o áudio. O plano de lista única (vídeo sem áudio
/// separado) usa o primeiro formato HLS.
fn sort_best_first(formats: &mut [MediaFormat]) {
    formats.sort_by_key(|f| {
        (
            u8::from(f.media_kind == MediaKind::Audio),
            std::cmp::Reverse(f.quality_score),
        )
    });
}

/// Recusa lista HLS com DRM (FairPlay/Widevine/PlayReady/`SAMPLE-AES`).
fn check_hls_drm(text: &str) -> Result<(), ExtractError> {
    for line in text.lines() {
        let line = line.trim();
        if !(line.starts_with("#EXT-X-KEY:") || line.starts_with("#EXT-X-SESSION-KEY:")) {
            continue;
        }
        let upper = line.to_ascii_uppercase();
        if upper.contains("METHOD=NONE") {
            continue;
        }
        let drm = upper.contains("SAMPLE-AES")
            || upper.contains("SKD://")
            || upper.contains("STREAMINGKEYDELIVERY")
            || upper.contains("EDEF8BA9-79D6-4ACE-A3C8-27DCD51D21ED")
            || upper.contains("9A04F079-9840-4286-AB92-E65BE0885F95");
        if drm || !upper.contains("METHOD=AES-128") {
            return Err(ExtractError::DrmProtected(
                "Vídeo do Vimeo protegido por DRM (lista HLS cifrada com SAMPLE-AES/FairPlay); o Savor não contorna DRM"
                    .to_string(),
            ));
        }
    }
    Ok(())
}

fn split_codecs(codecs: Option<&str>) -> (Option<String>, Option<String>) {
    let mut vcodec = None;
    let mut acodec = None;
    for c in codecs.unwrap_or_default().split(',').map(str::trim) {
        let lower = c.to_ascii_lowercase();
        if ["avc1", "avc3", "hvc1", "hev1", "av01", "vp09", "dvh1"]
            .iter()
            .any(|p| lower.starts_with(p))
        {
            vcodec.get_or_insert_with(|| c.to_string());
        } else if ["mp4a", "ac-3", "ec-3", "opus", "flac"]
            .iter()
            .any(|p| lower.starts_with(p))
        {
            acodec.get_or_insert_with(|| c.to_string());
        }
    }
    (vcodec, acodec)
}

// ============================================================================
// Metadados
// ============================================================================

fn creator_of(video: &Value) -> Option<CreatorInfo> {
    let owner = video.get("owner")?;
    let name = owner.get("name")?.as_str()?.trim();
    if name.is_empty() {
        return None;
    }
    Some(CreatorInfo {
        name: name.to_string(),
        id: owner.get("id").and_then(id_string),
        url: owner
            .get("url")
            .and_then(Value::as_str)
            .filter(|u| u.starts_with("https://vimeo.com/"))
            .and_then(|u| CanonicalUrl::parse(u).ok()),
    })
}

fn thumbnail_of(video: &Value) -> Option<Thumbnail> {
    let raw = video.get("thumbnail_url")?.as_str()?;
    if !raw.starts_with("https://i.vimeocdn.com/") {
        return None;
    }
    Some(Thumbnail {
        url: MediaUrl::parse(raw).ok()?,
        resolution: None,
        id: Some("thumbnail".to_string()),
    })
}

// ============================================================================
// Erros
// ============================================================================

/// Resultado de um pedido à página do player.
enum PageError {
    /// Recusa que pode vir de cookie vencido (401/403 sem texto conhecido, ida para o login).
    Refused(ExtractError),
    /// Qualquer outro erro, que encerra sem nova tentativa.
    Other(ExtractError),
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

/// O cabeçalho `Cookie` traz a sessão do Vimeo (cookie `vimeo` com valor).
fn has_session_cookie(header: &str) -> bool {
    header
        .split(';')
        .filter_map(|pair| pair.split_once('='))
        .any(|(name, value)| name.trim() == "vimeo" && !value.trim().is_empty())
}

fn is_login_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        let parsed = u.as_url();
        parsed.host_str().is_some_and(|h| h.ends_with("vimeo.com"))
            && (parsed.path().starts_with("/log_in") || parsed.path().starts_with("/login"))
    })
}

fn refused_route(what: &str) -> ExtractError {
    ExtractError::UnsupportedUrl(format!(
        "{what} do Vimeo ainda não suportado; use o endereço de um vídeo"
    ))
}

fn connection_check_error() -> ExtractError {
    ExtractError::Core(SavorError::extract(
        "VIMEO_CONNECTION_CHECK",
        "O Vimeo recusou a conexão (verificação de segurança que exige um navegador); o Savor não se passa por navegador. Se o vídeo for não listado, use o link completo com o código depois do número",
    ))
}

fn not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed("Vídeo do Vimeo não encontrado (HTTP 404)".to_string())
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let message = match retry_after.and_then(sanitize_retry_after) {
        Some(w) => format!("O Vimeo limitou os pedidos (HTTP 429). Tente de novo depois de {w}"),
        None => "O Vimeo limitou os pedidos (HTTP 429). Tente de novo mais tarde".to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("VIMEO_RATE_LIMITED", message))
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

fn is_vimeo_host(host: &str) -> bool {
    SUPPORTED_HOSTS.contains(&host)
}

fn valid_video_id(raw: &str) -> Option<String> {
    let id = raw.trim();
    ((1..=12).contains(&id.len()) && id.chars().all(|c| c.is_ascii_digit())).then(|| id.to_string())
}

/// Código do vídeo não listado: letras e números (o Vimeo usa 10 hexadecimais).
fn valid_hash(raw: &str) -> Option<String> {
    let h = raw.trim();
    ((6..=32).contains(&h.len()) && h.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| h.to_ascii_lowercase())
}

fn id_string(v: &Value) -> Option<String> {
    v.as_u64()
        .map(|n| n.to_string())
        .or_else(|| v.as_str().map(str::to_string))
}

/// Rotas do portal que não são perfil nem vídeo.
fn is_reserved_route(first: &str) -> bool {
    matches!(
        first,
        "upgrade"
            | "pricing"
            | "features"
            | "watch"
            | "upload"
            | "manage"
            | "settings"
            | "log_in"
            | "join"
            | "about"
            | "blog"
            | "help"
            | "terms"
            | "privacy"
            | "search"
            | "categories"
            | "home"
            | "explore"
            | "solutions"
            | "enterprise"
            | "create"
            | "live"
            | "stock"
            | "_next"
            | "api"
    )
}

fn absolute_url(base: &str, relative: &str) -> Option<String> {
    let joined = CanonicalUrl::parse(base)
        .ok()?
        .as_url()
        .join(relative)
        .ok()?;
    (joined.scheme() == "https").then(|| joined.to_string())
}

fn clean_title(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn unique_id(base: String, used: &mut HashSet<String>) -> String {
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
