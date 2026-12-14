#![deny(unsafe_code)]

//! Extrator do Kwai (`www.kwai.com`, `m.kwai.com` e links curtos `kw.ai`, `s.kw.ai`,
//! `k.kwai.com`, `kwai-video.com`).
//!
//! O yt-dlp 2026.11.23 não tem extrator para o Kwai; o fluxo abaixo foi medido no site público em
//! 30/11/2026, sem conta, sem cookie e com `User-Agent: Savor/1.0`:
//!
//! - a página pública do vídeo (`https://www.kwai.com/@<usuário>/video/<id>` ou
//!   `https://www.kwai.com/video/<id>`) já traz os dados do vídeo no bloco
//!   `window.__NUXT__=(function(a,b,...){...}(valores))` (estado do Nuxt);
//! - em `photoList`, o item com `photo_id_str` igual ao id pedido traz
//!   `transcode_manifest_info.adaptationSet[].representation[]`: MP4 H.264 e MP4 HEVC no CDN
//!   `*.kwai.net`, com largura, altura, bitrate e tamanho; o CDN entrega sem cookie;
//! - o arquivo baixado não tem marca d'água visível (conferido em quadros do vídeo da prova).
//!
//! O bloco do Nuxt é JavaScript. O Savor NÃO executa esse código: [`parse_nuxt_state`] só lê
//! literais (texto, número, lista, objeto, `true`/`false`/`null`, `Array(n)` e nomes que apontam
//! para os valores passados à função) e recusa qualquer outra construção.
//!
//! Recusados com código 2 ("ainda não suportado"): perfil (`/@usuário`), live, post sem vídeo
//! (foto ou carrossel, nenhum achado ao vivo) e Kuaishou (o site chinês, outro serviço).
//!
//! **Cookies:** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido da página do vídeo em
//! `www.kwai.com`; nunca no link curto, no CDN nem em `MediaFormat.http_headers`. Se o Kwai recusar:
//! - recusa explícita (HTTP 401/403 ou ida para uma página de login): UMA nova tentativa SEM
//!   cookies; se abrir, o recurso sai com o aviso `cookies_expired_warning`; se não,
//!   `AuthenticationRequired` (código 4);
//! - recusa silenciosa (cookies de sessão enviados e a página diz `isLogin: false`): a página já é
//!   a anônima, então não há novo pedido; o recurso sai com o mesmo aviso.
//!
//! No máximo 2 pedidos à página, sem laço.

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
use savor_domain::value_objects::{Bitrate, ByteCount, FrameRate, Resolution};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};

/// Hosts do Kwai aceitos (todos medidos em 30/11/2026).
const SUPPORTED_HOSTS: [&str; 8] = [
    "kwai.com",
    "www.kwai.com",
    "m.kwai.com",
    "k.kwai.com",
    "kw.ai",
    "s.kw.ai",
    "kwai-video.com",
    "www.kwai-video.com",
];

/// Hosts de link curto (`/p/<código>` → 302 para a página do vídeo).
const SHORT_LINK_HOSTS: [&str; 5] = [
    "k.kwai.com",
    "kw.ai",
    "s.kw.ai",
    "kwai-video.com",
    "www.kwai-video.com",
];

/// Kuaishou: o serviço chinês da mesma empresa, outro site. Reconhecido só para recusar.
const KUAISHOU_HOSTS: [&str; 4] = [
    "kuaishou.com",
    "www.kuaishou.com",
    "v.kuaishou.com",
    "m.kuaishou.com",
];

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
const NUXT_MARKER: &str = "window.__NUXT__=";
/// Limite de representações lidas por vídeo (a página real tem 2).
const MAX_REPRESENTATIONS: usize = 32;
const MAX_TITLE_CHARS: usize = 200;

/// Cookies que o próprio Kwai grava para qualquer visitante (medidos em 30/11/2026, resposta
/// anônima). Qualquer outro cookie do arquivo é tratado como possível sessão de conta.
const ANONYMOUS_COOKIE_NAMES: [&str; 11] = [
    "kpn",
    "apptype",
    "sys",
    "client_type",
    "bucket",
    "client_key",
    "i18n_redirected",
    "countryInfo",
    "webDid",
    "did",
    "webDidWithTime",
];

/// Chave em `extra_metadata`: os cookies do Kwai foram recusados e o vídeo abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do Kwai foram recusados (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "o Kwai recusou os cookies (sessão vencida ou inválida) e o vídeo não abre sem login; exporte de novo o cookies.txt de uma conta do Kwai";

/// Rotas do Kwai reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KwaiUrlType {
    /// Vídeo por id numérico (`/@<usuário>/video/<id>`, `/video/<id>`, `m.kwai.com/photo/<uid>/<id>`).
    Video {
        /// Id numérico do vídeo (`photo_id_str`).
        id: String,
        /// Usuário do endereço (`@nome`, sem o `@`), quando houver.
        user: Option<String>,
    },
    /// Link curto `/p/<código>`.
    ShortLink {
        /// Host do link curto.
        host: String,
        /// Código do link.
        code: String,
    },
    /// Perfil (`/@<usuário>`) — recusado por enquanto.
    Profile(String),
    /// Live (`/@<usuário>/live`, `/live/...`) — recusada por enquanto.
    Live,
    /// Kuaishou (site chinês) — recusado.
    Kuaishou,
}

/// Extrator do Kwai.
#[derive(Debug, Clone)]
pub struct KwaiExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for KwaiExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl KwaiExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("kwai")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "Kwai Extractor", "1.0.0", supported_hosts);
        Ok(Self { descriptor })
    }

    /// Cria o extrator (descritor vazio se algo der errado, sem pânico).
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Kwai Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Diz se o host é do Kwai (site, `m.`, links curtos) ou do Kuaishou (só para recusar).
    pub fn is_supported_host(host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        SUPPORTED_HOSTS.contains(&host.as_str()) || KUAISHOU_HOSTS.contains(&host.as_str())
    }

    /// Classifica uma URL do Kwai.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<KwaiUrlType> {
        let parsed = url.as_url();
        if !matches!(parsed.scheme(), "http" | "https") {
            return None;
        }
        let host = parsed.host_str()?.to_ascii_lowercase();
        if KUAISHOU_HOSTS.contains(&host.as_str()) {
            return Some(KwaiUrlType::Kuaishou);
        }
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();
        let seg = |i: usize| segments.get(i).copied();

        if SHORT_LINK_HOSTS.contains(&host.as_str()) {
            return match (seg(0), seg(1), segments.len()) {
                (Some(p), Some(code), 2) if p.eq_ignore_ascii_case("p") && is_short_code(code) => {
                    Some(KwaiUrlType::ShortLink {
                        host,
                        code: code.to_string(),
                    })
                }
                _ => None,
            };
        }
        if !matches!(host.as_str(), "kwai.com" | "www.kwai.com" | "m.kwai.com") {
            return None;
        }

        let first = seg(0)?;
        if first.eq_ignore_ascii_case("live") {
            return Some(KwaiUrlType::Live);
        }
        // m.kwai.com/photo/<id do usuário>/<id do vídeo> (301 para www.kwai.com, medido).
        if first.eq_ignore_ascii_case("photo") {
            return match (seg(1), seg(2), segments.len()) {
                (Some(_), Some(id), 3) if is_photo_id(id) => Some(KwaiUrlType::Video {
                    id: id.to_string(),
                    user: None,
                }),
                _ => None,
            };
        }
        if first.eq_ignore_ascii_case("video") {
            return match (seg(1), segments.len()) {
                (Some(id), 2) if is_photo_id(id) => Some(KwaiUrlType::Video {
                    id: id.to_string(),
                    user: None,
                }),
                _ => None,
            };
        }
        let user = first.strip_prefix('@').filter(|u| is_username(u))?;
        match (seg(1), seg(2), segments.len()) {
            (None, None, 1) => Some(KwaiUrlType::Profile(user.to_string())),
            (Some(v), Some(id), 3) if v.eq_ignore_ascii_case("video") && is_photo_id(id) => {
                Some(KwaiUrlType::Video {
                    id: id.to_string(),
                    user: Some(user.to_string()),
                })
            }
            (Some(l), _, _) if l.eq_ignore_ascii_case("live") => Some(KwaiUrlType::Live),
            _ => None,
        }
    }

    /// Endereço público da página do vídeo (sempre `www.kwai.com`).
    pub fn video_page_url(id: &str, user: Option<&str>) -> String {
        match user {
            Some(u) => format!("https://www.kwai.com/@{u}/video/{id}"),
            None => format!("https://www.kwai.com/video/{id}"),
        }
    }

    /// Lê a página HTML do vídeo (já baixada) e monta o recurso. Não acessa a rede.
    pub fn parse_video_page(
        &self,
        html: &str,
        photo_id: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        let state = parse_nuxt_state(html).ok_or_else(page_without_data_error)?;
        let item = find_photo(&state, photo_id).ok_or_else(not_found_error)?;
        if contains_drm_marker(item, 0) {
            return Err(ExtractError::DrmProtected(
                "Vídeo do Kwai marcado como protegido por DRM".to_string(),
            ));
        }
        let formats = video_formats(item);
        if formats.is_empty() {
            return Err(ExtractError::UnsupportedUrl(
                "Este post do Kwai não tem vídeo (foto ou carrossel), ainda não suportado"
                    .to_string(),
            ));
        }
        let meta = PhotoMeta::from_item(item, photo_id)?;
        let platform_id =
            PlatformId::parse("kwai").map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(photo_id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(meta.canonical_url.clone())
            .kind(MediaKind::Video)
            .title(meta.title.clone())
            .extra_metadata(meta.extra.clone());
        if let Some(creator) = meta.creator {
            builder = builder.creator(creator);
        }
        if let Some(thumb) = meta.thumbnail {
            builder = builder.add_thumbnail(thumb);
        }
        for fmt in formats {
            builder = builder.add_format(fmt);
        }
        builder.build()
    }

    /// Segue o link curto e devolve (id, usuário) do vídeo de destino. Sem cookie.
    async fn resolve_short_link(
        &self,
        ctx: &ExtractContext<'_>,
        host: &str,
        code: &str,
    ) -> Result<(String, Option<String>), ExtractError> {
        let short_url = format!("https://{host}/p/{code}");
        let response = ctx.http.get(page_request(ctx, &short_url)).await?;
        match response.status_code {
            200..=299 => {}
            404 | 410 => return Err(short_link_not_found_error()),
            429 => return Err(rate_limited_error(response.header("retry-after"))),
            500..=599 => return Err(server_error(response.status_code)),
            other => {
                return Err(ExtractError::ExtractionFailed(format!(
                    "O Kwai respondeu HTTP {other} ao abrir o link curto"
                )))
            }
        }
        let final_url = CanonicalUrl::parse(&response.final_url).map_err(|_| {
            ExtractError::ExtractionFailed(
                "O link curto do Kwai levou a um endereço inválido".to_string(),
            )
        })?;
        match Self::parse_url_type(&final_url) {
            Some(KwaiUrlType::Video { id, user }) => Ok((id, user)),
            Some(KwaiUrlType::Profile(_) | KwaiUrlType::Live) => Err(ExtractError::UnsupportedUrl(
                "Este link curto do Kwai leva a um perfil ou live, ainda não suportado".to_string(),
            )),
            _ => {
                let final_host = final_url
                    .as_url()
                    .host_str()
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_default();
                if SUPPORTED_HOSTS.contains(&final_host.as_str()) {
                    Err(short_link_not_found_error())
                } else {
                    Err(ExtractError::UnsupportedUrl(format!(
                        "Este link curto do Kwai leva para fora do Kwai ({}). Baixe o endereço de destino",
                        sanitize_url_for_tracing(&response.final_url)
                    )))
                }
            }
        }
    }

    /// Um pedido à página do vídeo, com ou sem cookie.
    async fn fetch_page_once(
        &self,
        ctx: &ExtractContext<'_>,
        page_url: &str,
        cookie: Option<&str>,
    ) -> Result<String, PageFetchError> {
        let mut request = page_request(ctx, page_url);
        if let Some(c) = cookie {
            request = request.with_header("cookie", c);
        }
        let response = ctx.http.get(request).await.map_err(PageFetchError::Other)?;
        if is_login_url(&response.final_url) {
            return Err(PageFetchError::Refused);
        }
        match response.status_code {
            200..=299 => Ok(String::from_utf8_lossy(&response.body).into_owned()),
            401 | 403 => Err(PageFetchError::Refused),
            404 | 410 => Err(PageFetchError::Other(not_found_error())),
            429 => Err(PageFetchError::Other(rate_limited_error(
                response.header("retry-after"),
            ))),
            500..=599 => Err(PageFetchError::Other(server_error(response.status_code))),
            other => Err(PageFetchError::Other(ExtractError::ExtractionFailed(
                format!("O Kwai respondeu HTTP {other} ao pedir o vídeo"),
            ))),
        }
    }

    /// Baixa e lê a página do vídeo, tratando cookies recusados (ver doc do módulo).
    async fn resolve_video(
        &self,
        ctx: &ExtractContext<'_>,
        id: &str,
        user: Option<&str>,
    ) -> Result<ResolvedResource, ExtractError> {
        let page_url = Self::video_page_url(id, user);
        let cookie = ctx
            .cookies
            .cookie_header_for_url(&page_url)
            .filter(|c| !c.trim().is_empty());
        let session = cookie.as_deref().is_some_and(has_session_cookie);
        match self
            .fetch_page_once(ctx, &page_url, cookie.as_deref())
            .await
        {
            Ok(html) => {
                let silently_rejected = session && page_is_logged_in(&html) == Some(false);
                let mut resource = self.parse_video_page(&html, id)?;
                if silently_rejected {
                    mark_cookies_expired_warning(&mut resource);
                }
                Ok(resource)
            }
            Err(PageFetchError::Other(err)) => Err(err),
            Err(PageFetchError::Refused) if cookie.is_none() => Err(anonymous_refused_error()),
            Err(PageFetchError::Refused) => {
                match self.fetch_page_once(ctx, &page_url, None).await {
                    Ok(html) => {
                        let mut resource = self.parse_video_page(&html, id)?;
                        mark_cookies_expired_warning(&mut resource);
                        Ok(resource)
                    }
                    Err(PageFetchError::Refused) => Err(cookies_rejected_error()),
                    Err(PageFetchError::Other(err)) => Err(err),
                }
            }
        }
    }
}

/// Resultado de um pedido à página.
enum PageFetchError {
    /// O Kwai recusou (HTTP 401/403 ou ida para uma página de login).
    Refused,
    /// Qualquer outro erro, que encerra sem nova tentativa.
    Other(ExtractError),
}

#[async_trait]
impl Extractor for KwaiExtractor {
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
            Some(KwaiUrlType::Video { .. } | KwaiUrlType::ShortLink { .. }) => {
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
                "URL do Kwai ainda não suportada: {}",
                sanitize_url_for_tracing(url.as_str())
            ))
        })?;
        let (id, user) = match route {
            KwaiUrlType::Video { id, user } => (id, user),
            KwaiUrlType::ShortLink { host, code } => {
                self.resolve_short_link(&ctx, &host, &code).await?
            }
            KwaiUrlType::Profile(_) => {
                return Err(ExtractError::UnsupportedUrl(
                    "Perfil do Kwai ainda não suportado; use o endereço de um vídeo".to_string(),
                ))
            }
            KwaiUrlType::Live => {
                return Err(ExtractError::UnsupportedUrl(
                    "Live do Kwai ainda não suportada; use o endereço de um vídeo".to_string(),
                ))
            }
            KwaiUrlType::Kuaishou => {
                return Err(ExtractError::UnsupportedUrl(
                    "Kuaishou (o site chinês) ainda não suportado; o extrator cobre só o Kwai"
                        .to_string(),
                ))
            }
        };
        self.resolve_video(&ctx, &id, user.as_deref()).await
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        req: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Ok(RefreshedMedia::new(req.media_url))
    }
}

fn page_request(ctx: &ExtractContext<'_>, url: &str) -> ExtractorHttpRequest {
    let mut request = ExtractorHttpRequest::get(url)
        .with_header("user-agent", ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT))
        .with_header("accept", HTML_ACCEPT);
    if let Some(timeout) = ctx.timeout {
        request = request.with_timeout(timeout);
    }
    request
}

// ============================================================================
// Dados do vídeo
// ============================================================================

/// O item de `photoList` (ou de `state.videoList`) com `photo_id_str` igual ao id pedido.
fn find_photo<'a>(state: &'a Value, photo_id: &str) -> Option<&'a Value> {
    let from_data = state
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|d| d.get("photoList").and_then(Value::as_array))
        .flatten();
    let from_state = state
        .pointer("/state/videoList")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    from_data
        .chain(from_state)
        .find(|item| item.get("photo_id_str").and_then(Value::as_str) == Some(photo_id))
}

/// A página diz se a visita está logada (`state.isLogin`).
pub fn page_is_logged_in(html: &str) -> Option<bool> {
    parse_nuxt_state(html)?
        .pointer("/state/isLogin")
        .and_then(Value::as_bool)
}

struct PhotoMeta {
    title: String,
    canonical_url: CanonicalUrl,
    creator: Option<CreatorInfo>,
    thumbnail: Option<Thumbnail>,
    extra: Value,
}

impl PhotoMeta {
    fn from_item(item: &Value, photo_id: &str) -> Result<Self, ExtractError> {
        let str_field = |key: &str| {
            item.get(key)
                .and_then(Value::as_str)
                .map(clean_text)
                .filter(|s| !s.is_empty())
        };
        let kwai_id = item
            .get("kwai_id")
            .and_then(Value::as_str)
            .filter(|u| is_username(u));
        let user_name = str_field("user_name");
        let canonical_url = CanonicalUrl::parse(&KwaiExtractor::video_page_url(photo_id, kwai_id))
            .map_err(|e| ExtractError::ExtractionFailed(format!("URL do vídeo inválida: {e}")))?;
        // O Kwai põe "..." quando o vídeo não tem legenda (medido).
        let caption = str_field("caption").filter(|c| c != "...");
        let title = caption.clone().unwrap_or_else(|| match &user_name {
            Some(name) => format!("Vídeo de {name} no Kwai"),
            None => format!("Vídeo do Kwai {photo_id}"),
        });
        let creator = user_name
            .clone()
            .or_else(|| kwai_id.map(str::to_string))
            .map(|name| CreatorInfo {
                name,
                id: kwai_id.map(str::to_string),
                url: kwai_id
                    .and_then(|u| CanonicalUrl::parse(&format!("https://www.kwai.com/@{u}")).ok()),
            });
        let thumbnail = item
            .get("cover_thumbnail_urls")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|t| t.get("url").and_then(Value::as_str))
            .filter_map(|raw| MediaUrl::parse(raw).ok())
            .find(|u| is_kwai_cdn(u.as_str()))
            .map(|url| {
                let w = u32_field(item.pointer("/ext_params/w"));
                let h = u32_field(item.pointer("/ext_params/h"));
                Thumbnail {
                    url,
                    resolution: (w > 0 && h > 0).then(|| Resolution::new(w, h)),
                    id: Some("cover".to_string()),
                }
            });
        let duration = item
            .pointer("/transcode_manifest_info/adaptationSet/0/duration")
            .or_else(|| item.pointer("/ext_params/video"))
            .and_then(Value::as_f64)
            .filter(|ms| *ms > 0.0)
            .map(|ms| ms / 1000.0);
        let extra = serde_json::json!({
            "created_at": item.get("time").and_then(Value::as_str),
            "timestamp_ms": item.get("timestamp").and_then(Value::as_i64),
            "description": caption,
            "duration": duration,
            "view_count": item.get("view_count").and_then(Value::as_u64),
            "like_count": item.get("like_count").and_then(Value::as_u64),
        });
        Ok(Self {
            title,
            canonical_url,
            creator,
            thumbnail,
            extra,
        })
    }
}

fn u32_field(v: Option<&Value>) -> u32 {
    v.and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0)
}

/// Formatos do vídeo. Medido em 30/11/2026 (ffprobe): cada representação de
/// `transcode_manifest_info` é um MP4 completo (vídeo + AAC) no CDN `*.kwai.net`: uma H.264
/// (`videoCodec: "avc"`, a de maior bitrate) e uma HEVC (`"hevc"`), na mesma resolução. Se a
/// página não trouxer representações, usa o primeiro `main_mv_urls` (o mesmo arquivo da H.264).
fn video_formats(item: &Value) -> Vec<MediaFormat> {
    let mut formats = Vec::new();
    let mut seen = HashSet::new();
    let mut used_ids = HashSet::new();
    let reps = item
        .pointer("/transcode_manifest_info/adaptationSet")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|set| set.get("representation").and_then(Value::as_array))
        .flatten()
        .take(MAX_REPRESENTATIONS);
    for rep in reps {
        let Some(url) = rep
            .get("url")
            .and_then(Value::as_str)
            .and_then(|raw| MediaUrl::parse(raw).ok())
            .filter(|u| is_kwai_cdn(u.as_str()))
        else {
            continue;
        };
        if !seen.insert(strip_query(url.as_str()).to_string()) {
            continue;
        }
        let codec = rep
            .get("videoCodec")
            .and_then(Value::as_str)
            .map(normalize_codec)
            .unwrap_or_else(|| "h264".to_string());
        let width = u32_field(rep.get("width"));
        let height = u32_field(rep.get("height"));
        let mut fmt = MediaFormat::new(
            ensure_unique_format_id(format!("mp4-{codec}"), &mut used_ids),
            "mp4",
            MediaKind::Video,
            Protocol::Direct,
        );
        fmt.url = Some(url);
        fmt.vcodec = Some(codec.clone());
        fmt.acodec = Some("aac".to_string());
        fmt.resolution = (width > 0 && height > 0).then(|| Resolution::new(width, height));
        fmt.bitrate = rep
            .get("avgBitrate")
            .or_else(|| rep.get("maxBitrate"))
            .and_then(Value::as_u64)
            .filter(|k| *k > 0)
            .map(Bitrate::from_kbps);
        fmt.frame_rate = rep
            .get("frameRate")
            .and_then(Value::as_f64)
            .filter(|f| *f > 0.0)
            .map(|f| FrameRate::new(f as f32));
        fmt.byte_count = rep
            .get("fileSize")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .map(ByteCount::from_bytes);
        fmt.quality_label = Some(match (width, height) {
            (0, _) | (_, 0) => codec.to_ascii_uppercase(),
            (w, h) => format!("{w}x{h} {}", codec.to_ascii_uppercase()),
        });
        fmt.quality_score = if codec == "h264" { 20 } else { 10 };
        formats.push(fmt);
    }
    if formats.is_empty() {
        let main = item
            .get("main_mv_urls")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|m| m.get("url").and_then(Value::as_str))
            .filter_map(|raw| MediaUrl::parse(raw).ok())
            .find(|u| is_kwai_cdn(u.as_str()));
        if let Some(url) = main {
            let w = u32_field(item.pointer("/ext_params/w"));
            let h = u32_field(item.pointer("/ext_params/h"));
            let mut fmt = MediaFormat::new("mp4-main", "mp4", MediaKind::Video, Protocol::Direct);
            fmt.url = Some(url);
            fmt.vcodec = Some("h264".to_string());
            fmt.acodec = Some("aac".to_string());
            fmt.resolution = (w > 0 && h > 0).then(|| Resolution::new(w, h));
            fmt.quality_label = (h > 0).then(|| format!("{w}x{h}"));
            fmt.quality_score = 1;
            formats.push(fmt);
        }
    }
    formats
}

fn normalize_codec(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "avc" | "avc1" | "h264" | "h.264" => "h264".to_string(),
        "hevc" | "hev1" | "hvc1" | "h265" | "h.265" => "hevc".to_string(),
        other if !other.is_empty() && other.chars().all(|c| c.is_ascii_alphanumeric()) => {
            other.to_string()
        }
        _ => "desconhecido".to_string(),
    }
}

/// Procura marcas de DRM no item (o Kwai real não usa; defesa contra mudança do site).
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
                    | "isdrm"
                    | "is_drm"
                    | "drmtype"
                    | "drm_type"
                    | "isdrmprotected"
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
// Erros
// ============================================================================

fn page_without_data_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "A página do Kwai veio sem os dados do vídeo (o site pode ter mudado)".to_string(),
    )
}

fn not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Vídeo do Kwai não encontrado (apagado, privado ou endereço errado)".to_string(),
    )
}

fn anonymous_refused_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "O Kwai recusou o acesso sem login a este vídeo. Use --cookies com um arquivo Netscape de uma conta do Kwai"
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

/// O cabeçalho `Cookie` traz algum cookie além dos que o Kwai grava para qualquer visitante?
fn has_session_cookie(header: &str) -> bool {
    header.split(';').any(|pair| {
        let mut parts = pair.trim().splitn(2, '=');
        let name = parts.next().unwrap_or_default().trim();
        let value = parts.next().unwrap_or_default().trim();
        !name.is_empty() && !value.is_empty() && !ANONYMOUS_COOKIE_NAMES.contains(&name)
    })
}

/// Ida para uma página de login do Kwai.
fn is_login_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        let parsed = u.as_url();
        parsed
            .host_str()
            .is_some_and(|h| SUPPORTED_HOSTS.contains(&h.to_ascii_lowercase().as_str()))
            && parsed.path().to_ascii_lowercase().starts_with("/login")
    })
}

fn short_link_not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Link curto do Kwai inválido ou vencido (não leva a nenhum vídeo)".to_string(),
    )
}

fn server_error(status: u16) -> ExtractError {
    ExtractError::Core(SavorError::network(
        "KWAI_SERVER_ERROR",
        format!("O Kwai respondeu com erro de servidor (HTTP {status})"),
    ))
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let wait = retry_after.and_then(sanitize_retry_after);
    let message = match wait {
        Some(w) => format!("O Kwai limitou os pedidos (HTTP 429). Tente de novo depois de {w}"),
        None => "O Kwai limitou os pedidos (HTTP 429). Tente de novo mais tarde".to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("KWAI_RATE_LIMITED", message))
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

/// `https://<algo>.kwai.net/...` (CDN de vídeo e imagem do Kwai, medido).
fn is_kwai_cdn(url: &str) -> bool {
    CanonicalUrl::parse(url).is_ok_and(|u| {
        u.as_url().scheme() == "https"
            && u.as_url()
                .host_str()
                .is_some_and(|h| h.to_ascii_lowercase().ends_with(".kwai.net"))
    })
}

fn is_photo_id(s: &str) -> bool {
    (1..=25).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit())
}

fn is_short_code(s: &str) -> bool {
    (1..=32).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

fn is_username(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn strip_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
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

fn ensure_unique_format_id(base: String, used: &mut HashSet<String>) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|candidate| used.insert(candidate.clone()))
        .unwrap_or(base)
}

// ============================================================================
// Leitor do estado do Nuxt (só literais; nada é executado)
// ============================================================================

/// Limite do bloco `__NUXT__` lido (a página real tem ~25 KB).
const MAX_NUXT_BYTES: usize = 8 * 1024 * 1024;
/// Profundidade máxima de listas/objetos aninhados.
const MAX_NUXT_DEPTH: usize = 96;
/// Tamanho máximo de `Array(n)`.
const MAX_ARRAY_CTOR: usize = 100_000;
/// Limite de atribuições `X[n]=...` antes do `return`.
const MAX_ASSIGNMENTS: usize = 10_000;

/// Lê `window.__NUXT__=` da página e devolve o estado como JSON.
///
/// Aceita as duas formas do Nuxt 2: o objeto direto (`window.__NUXT__={...}`) e a função
/// imediatamente chamada (`window.__NUXT__=(function(a,b){X[0]={...};return {...}}(1,"x"));`).
/// Devolve `None` para qualquer construção fora desse subconjunto.
pub fn parse_nuxt_state(html: &str) -> Option<Value> {
    let start = html.find(NUXT_MARKER)? + NUXT_MARKER.len();
    let rest = html.get(start..)?;
    let end = rest.find("</script>").unwrap_or(rest.len());
    if end > MAX_NUXT_BYTES {
        return None;
    }
    let mut parser = NuxtParser {
        src: rest.get(..end)?,
        pos: 0,
        depth: 0,
    };
    parser.parse_program()
}

#[derive(Debug, Clone)]
enum Expr {
    Lit(Value),
    Ident(String),
    Array(Vec<Expr>),
    Object(Vec<(String, Expr)>),
}

#[derive(Debug, Clone)]
enum Target {
    Index(String, usize),
    Prop(String, String),
}

struct NuxtParser<'a> {
    src: &'a str,
    pos: usize,
    depth: usize,
}

impl NuxtParser<'_> {
    fn bytes(&self) -> &[u8] {
        self.src.as_bytes()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes().get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn eat(&mut self, byte: u8) -> Option<()> {
        self.skip_ws();
        (self.peek()? == byte).then(|| self.pos += 1)
    }

    fn eat_str(&mut self, text: &str) -> Option<()> {
        self.skip_ws();
        self.src
            .get(self.pos..)?
            .starts_with(text)
            .then(|| self.pos += text.len())
    }

    fn parse_program(&mut self) -> Option<Value> {
        self.skip_ws();
        if self.peek()? == b'{' {
            let expr = self.parse_expr()?;
            return Some(eval(&expr, &HashMap::new()));
        }
        self.eat(b'(')?;
        self.eat_str("function")?;
        self.eat(b'(')?;
        let mut params = Vec::new();
        self.skip_ws();
        if self.peek()? != b')' {
            loop {
                params.push(self.parse_ident()?);
                self.skip_ws();
                match self.peek()? {
                    b',' => self.pos += 1,
                    b')' => break,
                    _ => return None,
                }
            }
        }
        self.eat(b')')?;
        self.eat(b'{')?;
        let mut assignments = Vec::new();
        loop {
            self.skip_ws();
            if self.at_keyword("return") {
                self.pos += "return".len();
                break;
            }
            if assignments.len() >= MAX_ASSIGNMENTS {
                return None;
            }
            let name = self.parse_ident()?;
            self.skip_ws();
            let target = match self.peek()? {
                b'[' => {
                    self.pos += 1;
                    let idx = self.parse_index()?;
                    self.eat(b']')?;
                    Target::Index(name, idx)
                }
                b'.' => {
                    self.pos += 1;
                    Target::Prop(name, self.parse_ident()?)
                }
                _ => return None,
            };
            self.eat(b'=')?;
            let value = self.parse_expr()?;
            self.skip_ws();
            if self.peek() == Some(b';') {
                self.pos += 1;
            }
            assignments.push((target, value));
        }
        let body = self.parse_expr()?;
        self.skip_ws();
        if self.peek() == Some(b';') {
            self.pos += 1;
        }
        self.eat(b'}')?;
        self.eat(b'(')?;
        let mut args = Vec::new();
        self.skip_ws();
        if self.peek()? != b')' {
            loop {
                args.push(self.parse_expr()?);
                self.skip_ws();
                match self.peek()? {
                    b',' => self.pos += 1,
                    b')' => break,
                    _ => return None,
                }
            }
        }
        self.eat(b')')?;
        self.eat(b')')?;

        let empty = HashMap::new();
        let mut env: HashMap<String, Value> = HashMap::new();
        for (i, name) in params.iter().enumerate() {
            let value = args.get(i).map_or(Value::Null, |a| eval(a, &empty));
            env.insert(name.clone(), value);
        }
        // Duas passadas: uma atribuição pode citar uma variável preenchida mais adiante.
        for _ in 0..2 {
            for (target, expr) in &assignments {
                let value = eval(expr, &env);
                match target {
                    Target::Index(name, idx) => {
                        let slot = env.entry(name.clone()).or_insert(Value::Null);
                        if !slot.is_array() {
                            *slot = Value::Array(Vec::new());
                        }
                        if let Value::Array(items) = slot {
                            if *idx > MAX_ARRAY_CTOR {
                                return None;
                            }
                            if items.len() <= *idx {
                                items.resize(*idx + 1, Value::Null);
                            }
                            items[*idx] = value;
                        }
                    }
                    Target::Prop(name, prop) => {
                        let slot = env.entry(name.clone()).or_insert(Value::Null);
                        if !slot.is_object() {
                            *slot = Value::Object(serde_json::Map::new());
                        }
                        if let Value::Object(map) = slot {
                            map.insert(prop.clone(), value);
                        }
                    }
                }
            }
        }
        Some(eval(&body, &env))
    }

    fn at_keyword(&self, word: &str) -> bool {
        self.src.get(self.pos..).is_some_and(|rest| {
            rest.starts_with(word)
                && !rest
                    .as_bytes()
                    .get(word.len())
                    .is_some_and(|b| is_ident_byte(*b))
        })
    }

    fn parse_ident(&mut self) -> Option<String> {
        self.skip_ws();
        let start = self.pos;
        let first = self.peek()?;
        if !(first.is_ascii_alphabetic() || first == b'_' || first == b'$') {
            return None;
        }
        while self.peek().is_some_and(is_ident_byte) {
            self.pos += 1;
        }
        self.src.get(start..self.pos).map(str::to_string)
    }

    fn parse_index(&mut self) -> Option<usize> {
        self.skip_ws();
        let start = self.pos;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
        self.src.get(start..self.pos)?.parse().ok()
    }

    fn parse_expr(&mut self) -> Option<Expr> {
        self.depth += 1;
        if self.depth > MAX_NUXT_DEPTH {
            return None;
        }
        let result = self.parse_expr_inner();
        self.depth -= 1;
        result
    }

    fn parse_expr_inner(&mut self) -> Option<Expr> {
        self.skip_ws();
        match self.peek()? {
            b'"' | b'\'' => self.parse_string().map(|s| Expr::Lit(Value::String(s))),
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'-' | b'.' | b'0'..=b'9' => self.parse_number().map(Expr::Lit),
            _ => {
                let ident = self.parse_ident()?;
                match ident.as_str() {
                    "true" => Some(Expr::Lit(Value::Bool(true))),
                    "false" => Some(Expr::Lit(Value::Bool(false))),
                    "null" | "undefined" => Some(Expr::Lit(Value::Null)),
                    "void" => {
                        self.parse_expr()?;
                        Some(Expr::Lit(Value::Null))
                    }
                    "Array" => {
                        self.eat(b'(')?;
                        let n = self.parse_index()?;
                        self.eat(b')')?;
                        (n <= MAX_ARRAY_CTOR).then(|| Expr::Lit(Value::Array(vec![Value::Null; n])))
                    }
                    "new" | "function" | "this" => None,
                    _ => {
                        // Só nomes soltos: chamada, acesso a campo ou operador viram recusa.
                        self.skip_ws();
                        match self.peek() {
                            Some(b'(' | b'.' | b'[' | b'+' | b'*' | b'?' | b'=') => None,
                            _ => Some(Expr::Ident(ident)),
                        }
                    }
                }
            }
        }
    }

    fn parse_object(&mut self) -> Option<Expr> {
        self.eat(b'{')?;
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek()? == b'}' {
            self.pos += 1;
            return Some(Expr::Object(fields));
        }
        loop {
            self.skip_ws();
            let key = match self.peek()? {
                b'"' | b'\'' => self.parse_string()?,
                b'0'..=b'9' => self.parse_index()?.to_string(),
                _ => self.parse_ident()?,
            };
            self.eat(b':')?;
            let value = self.parse_expr()?;
            fields.push((key, value));
            self.skip_ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Some(Expr::Object(fields));
                }
                _ => return None,
            }
        }
    }

    fn parse_array(&mut self) -> Option<Expr> {
        self.eat(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek()? == b']' {
            self.pos += 1;
            return Some(Expr::Array(items));
        }
        loop {
            items.push(self.parse_expr()?);
            self.skip_ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    return Some(Expr::Array(items));
                }
                _ => return None,
            }
        }
    }

    fn parse_number(&mut self) -> Option<Value> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let mut integer = true;
        while let Some(b) = self.peek() {
            match b {
                b'0'..=b'9' => self.pos += 1,
                b'.' | b'e' | b'E' => {
                    integer = false;
                    self.pos += 1;
                }
                b'+' | b'-' if matches!(self.bytes().get(self.pos - 1), Some(b'e' | b'E')) => {
                    self.pos += 1;
                }
                _ => break,
            }
        }
        let text = self.src.get(start..self.pos)?;
        if integer {
            if let Ok(n) = text.parse::<i64>() {
                return Some(Value::Number(n.into()));
            }
        }
        let f = text.parse::<f64>().ok()?;
        serde_json::Number::from_f64(f).map(Value::Number)
    }

    fn parse_string(&mut self) -> Option<String> {
        let quote = self.peek()?;
        self.pos += 1;
        let mut out = String::new();
        let mut run_start = self.pos;
        loop {
            let b = self.peek()?;
            if b == quote {
                out.push_str(self.src.get(run_start..self.pos)?);
                self.pos += 1;
                return Some(out);
            }
            if b == b'\n' {
                return None;
            }
            if b != b'\\' {
                self.pos += 1;
                continue;
            }
            out.push_str(self.src.get(run_start..self.pos)?);
            self.pos += 1;
            let esc = self.peek()?;
            self.pos += 1;
            match esc {
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'b' => out.push('\u{8}'),
                b'f' => out.push('\u{c}'),
                b'v' => out.push('\u{b}'),
                b'0' => out.push('\0'),
                b'x' => {
                    let code = self.parse_hex(2)?;
                    out.push(char::from_u32(code)?);
                }
                b'u' => {
                    let mut code = self.parse_hex(4)?;
                    if (0xD800..0xDC00).contains(&code)
                        && self.src.get(self.pos..)?.starts_with("\\u")
                    {
                        let save = self.pos;
                        self.pos += 2;
                        let low = self.parse_hex(4)?;
                        if (0xDC00..0xE000).contains(&low) {
                            code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                        } else {
                            self.pos = save;
                        }
                    }
                    out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                }
                b'\n' => {}
                other if other.is_ascii() => out.push(other as char),
                _ => return None,
            }
            run_start = self.pos;
        }
    }

    fn parse_hex(&mut self, digits: usize) -> Option<u32> {
        let text = self.src.get(self.pos..self.pos + digits)?;
        let code = u32::from_str_radix(text, 16).ok()?;
        self.pos += digits;
        Some(code)
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn eval(expr: &Expr, env: &HashMap<String, Value>) -> Value {
    match expr {
        Expr::Lit(v) => v.clone(),
        Expr::Ident(name) => env.get(name).cloned().unwrap_or(Value::Null),
        Expr::Array(items) => Value::Array(items.iter().map(|e| eval(e, env)).collect()),
        Expr::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(k, e)| (k.clone(), eval(e, env)))
                .collect(),
        ),
    }
}
