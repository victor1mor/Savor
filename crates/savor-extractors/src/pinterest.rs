#![deny(unsafe_code)]

//! Extrator do Pinterest (`pinterest.com` e domínios regionais, `pin.it`).
//!
//! Lê a página pública do pin (`https://www.pinterest.com/pin/<id>/`), que já traz os dados do pin
//! em blocos `window.__PWS_RELAY_REGISTER_COMPLETED_REQUEST__("<consulta>", {json})`, e devolve a
//! mídia real hospedada no próprio Pinterest:
//!
//! - pin de imagem: o arquivo original (`i.pinimg.com/originals/...`);
//! - pin de vídeo: o MP4 `v720P` (medido em 30/11/2026: até 1080x1920, H.264 + AAC, já com som),
//!   as variantes MP4 menores e o manifesto HLS;
//! - story pin / idea pin: cada página com vídeo ou imagem vira um item (`MediaKind::Gallery`
//!   quando há mais de um);
//! - link curto `pin.it/<código>`: segue o redirecionamento até o pin.
//!
//! Não usa a API `resource/PinResource/get` (ela exige o cabeçalho interno
//! `X-Pinterest-PWS-Handler` do site), nem User-Agent de navegador: só `Savor/1.0`.
//!
//! Recusados com mensagem clara (código 2): board, perfil, link direto do CDN, pin que mostra
//! vídeo de outro site (Vimeo, YouTube...) e carrossel (ainda não visto ao vivo).
//!
//! **Cookies (S0181):** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido da página do pin
//! em `www.pinterest.com`; nunca no `pin.it`, no CDN (`pinimg.com`) nem em
//! `MediaFormat.http_headers`. Se o Pinterest recusar a sessão:
//! - recusa explícita (HTTP 401/403 ou ida para `/login`): UMA nova tentativa SEM cookies; se abrir,
//!   o recurso sai com o aviso `cookies_expired_warning`; se não, `AuthenticationRequired` (código 4);
//! - recusa silenciosa (medida em 30/11/2026 com `_pinterest_sess` inventado: HTTP 200 e a página
//!   anônima, `is_authenticated: false`): a página já é a anônima, então não há novo pedido; o
//!   recurso sai com o mesmo aviso, ou, se o pin pedir login, código 4 pedindo cookies novos.
//!
//! No máximo 2 pedidos à página, sem laço.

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

/// Hosts do descritor (os mais comuns). O casamento real aceita todos os domínios regionais
/// listados em `PINTEREST_TLDS`, com ou sem subdomínio.
const SUPPORTED_HOSTS: [&str; 19] = [
    "pinterest.com",
    "www.pinterest.com",
    "pin.it",
    "i.pinimg.com",
    "v.pinimg.com",
    "br.pinterest.com",
    "fr.pinterest.com",
    "de.pinterest.com",
    "es.pinterest.com",
    "it.pinterest.com",
    "uk.pinterest.com",
    "ca.pinterest.com",
    "jp.pinterest.com",
    "in.pinterest.com",
    "mx.pinterest.com",
    "au.pinterest.com",
    "co.pinterest.com",
    "pinterest.co.uk",
    "pinterest.ca",
];

/// Domínios do Pinterest (mesma lista do yt-dlp 2026.11.23).
const PINTEREST_TLDS: [&str; 44] = [
    "com", "fr", "de", "ch", "jp", "cl", "ca", "it", "co.uk", "nz", "ru", "com.au", "at", "pt",
    "co.kr", "es", "com.mx", "dk", "ph", "th", "com.uy", "co", "nl", "info", "kr", "ie", "vn",
    "com.vn", "ec", "mx", "in", "pe", "co.at", "hu", "co.in", "co.nz", "id", "com.ec", "com.py",
    "tw", "be", "uk", "com.bo", "com.pe",
];

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
const RELAY_MARKER: &str = "__PWS_RELAY_REGISTER_COMPLETED_REQUEST__(";
/// Limite de blocos lidos por página (a página real tem 2 ou 3 do pin).
const MAX_RELAY_BLOCKS: usize = 64;
/// Limite de itens de um story pin.
const MAX_STORY_ITEMS: usize = 50;
const MAX_TITLE_CHARS: usize = 200;
/// Cookies que indicam uma sessão de conta do Pinterest.
const SESSION_COOKIE_NAMES: [&str; 2] = ["_pinterest_sess", "_auth"];

/// Chave em `extra_metadata`: os cookies do Pinterest foram recusados e o pin abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do Pinterest foram recusados (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "o Pinterest recusou os cookies (sessão vencida ou inválida) e o pin não abre sem login; exporte de novo o cookies.txt de uma conta do Pinterest";

/// Rotas do Pinterest reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinterestUrlType {
    /// Pin por id numérico (`/pin/<id>/` ou `/pin/<slug>--<id>/`).
    Pin(String),
    /// Link curto `pin.it/<código>`.
    ShortLink(String),
    /// Board (`/<usuário>/<board>/`) — recusado por enquanto.
    Board { user: String, board: String },
    /// Perfil (`/<usuário>/`, `/<usuário>/_created/`...) — recusado por enquanto.
    UserProfile {
        username: String,
        tab: Option<String>,
    },
    /// Link direto do CDN de imagem `i.pinimg.com` — recusado (use o endereço do pin).
    DirectImage(String),
    /// Link direto do CDN de vídeo `v.pinimg.com` — recusado (use o endereço do pin).
    DirectVideo(String),
}

/// Extrator do Pinterest.
#[derive(Debug, Clone)]
pub struct PinterestExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for PinterestExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl PinterestExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("pinterest")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor = ExtractorDescriptor::new(
            extractor_id,
            "Pinterest Extractor",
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
                "Pinterest Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Classifica uma URL do Pinterest.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<PinterestUrlType> {
        let parsed = url.as_url();
        let host = parsed.host_str()?.to_ascii_lowercase();
        let segments: Vec<String> = parsed
            .path_segments()
            .map(|s| {
                s.filter(|p| !p.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let seg = |i: usize| segments.get(i).map(String::as_str);

        match host.as_str() {
            "pin.it" => {
                return seg(0)
                    .filter(|c| {
                        (1..=32).contains(&c.len())
                            && c.chars().all(|ch| ch.is_ascii_alphanumeric())
                    })
                    .map(|c| PinterestUrlType::ShortLink(c.to_string()));
            }
            "i.pinimg.com" => {
                return (!segments.is_empty())
                    .then(|| PinterestUrlType::DirectImage(segments.join("/")));
            }
            "v.pinimg.com" | "v1.pinimg.com" => {
                return (!segments.is_empty())
                    .then(|| PinterestUrlType::DirectVideo(segments.join("/")));
            }
            _ => {}
        }
        if !is_pinterest_site_host(&host) {
            return None;
        }

        let first = seg(0)?;
        if first.eq_ignore_ascii_case("pin") {
            return seg(1)
                .and_then(pin_id_from_segment)
                .map(PinterestUrlType::Pin);
        }
        if is_reserved_system_route(first) {
            return None;
        }
        match seg(1) {
            Some(second) if second.starts_with('_') || second.eq_ignore_ascii_case("pins") => {
                Some(PinterestUrlType::UserProfile {
                    username: first.to_string(),
                    tab: Some(second.to_string()),
                })
            }
            Some(second) if !is_reserved_system_route(second) => Some(PinterestUrlType::Board {
                user: first.to_string(),
                board: second.to_string(),
            }),
            Some(_) => None,
            None => Some(PinterestUrlType::UserProfile {
                username: first.to_string(),
                tab: None,
            }),
        }
    }

    /// Endereço público da página do pin (sempre `www.pinterest.com`).
    pub fn pin_page_url(pin_id: &str) -> String {
        format!("https://www.pinterest.com/pin/{pin_id}/")
    }

    /// Lê a página HTML do pin (já baixada) e monta o recurso. Não acessa a rede.
    pub fn parse_pin_page(
        &self,
        html: &str,
        pin_id: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        let pin = pin_data_from_page(html, pin_id)?;
        if contains_drm_marker(&pin, 0) {
            return Err(ExtractError::DrmProtected(
                "Pin do Pinterest marcado como protegido por DRM".to_string(),
            ));
        }
        let meta = PinMeta::from_pin(&pin, pin_id)?;

        // Pin que só mostra um vídeo de outro site (Vimeo, YouTube...).
        if let Some(src) = pin.pointer("/embed/src").and_then(Value::as_str) {
            let uploaded = pin
                .get("domain")
                .and_then(Value::as_str)
                .is_some_and(|d| d.eq_ignore_ascii_case("uploaded by user"));
            if !uploaded && !src.trim().is_empty() {
                return Err(ExtractError::UnsupportedUrl(format!(
                    "Este pin do Pinterest mostra um vídeo de outro site ainda não suportado aqui; baixe o endereço original: {}",
                    sanitize_url_for_tracing(src)
                )));
            }
        }

        if let Some(list) = pin.pointer("/videos/videoList") {
            let formats = video_formats(&[list]);
            if !formats.is_empty() {
                return self.build_single(
                    &meta,
                    &meta.pin_id,
                    &meta.title,
                    MediaKind::Video,
                    formats,
                    video_duration(&[list]),
                );
            }
        }

        let mut story_items = story_items(&pin);
        let single_story_image = story_items.len() == 1
            && story_items
                .first()
                .is_some_and(|item| item.kind == MediaKind::Image);
        if story_items.len() > 1 {
            return self.build_gallery(&meta, story_items);
        }
        if story_items.len() == 1 && !single_story_image {
            let item = story_items.remove(0);
            return self.build_single(
                &meta,
                &meta.pin_id,
                &meta.title,
                item.kind,
                item.formats,
                item.duration,
            );
        }

        if has_carousel(&pin) {
            return Err(ExtractError::UnsupportedUrl(
                "Carrossel do Pinterest ainda não suportado".to_string(),
            ));
        }

        // Imagem: o pin traz o original (`images_orig`). Para story pin de uma página só de
        // imagem, o original do pin é a própria página (o bloco da página só traz 736x).
        let mut formats = pin_image_formats(&pin);
        if formats.is_empty() && single_story_image {
            formats = story_items
                .into_iter()
                .next()
                .map(|item| item.formats)
                .unwrap_or_default();
        }
        if !formats.is_empty() {
            return self.build_single(
                &meta,
                &meta.pin_id,
                &meta.title,
                MediaKind::Image,
                formats,
                None,
            );
        }
        Err(ExtractError::ExtractionFailed(
            "Este pin do Pinterest não tem vídeo nem imagem".to_string(),
        ))
    }

    fn build_single(
        &self,
        meta: &PinMeta,
        content_id: &str,
        title: &str,
        kind: MediaKind,
        formats: Vec<MediaFormat>,
        duration: Option<f64>,
    ) -> Result<ResolvedResource, ExtractError> {
        if formats.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "Nenhum formato baixável encontrado neste pin do Pinterest".to_string(),
            ));
        }
        let mut builder = self.base_builder(meta, content_id, title, kind)?;
        builder = builder.extra_metadata(meta.extra(duration));
        for fmt in formats {
            builder = builder.add_format(fmt);
        }
        builder.build()
    }

    fn build_gallery(
        &self,
        meta: &PinMeta,
        items: Vec<StoryItem>,
    ) -> Result<ResolvedResource, ExtractError> {
        let mut builder = self.base_builder(meta, &meta.pin_id, &meta.title, MediaKind::Gallery)?;
        for (idx, item) in items.into_iter().enumerate() {
            let n = idx + 1;
            let child_id = format!("{}_{n}", meta.pin_id);
            let child_title = format!("{} [Item {n}]", meta.title);
            let mut child = self
                .base_builder(meta, &child_id, &child_title, item.kind)?
                .extra_metadata(meta.extra(item.duration));
            for fmt in item.formats {
                child = child.add_format(fmt);
            }
            builder = builder.add_child(child.build()?);
        }
        builder.build()
    }

    fn base_builder(
        &self,
        meta: &PinMeta,
        content_id: &str,
        title: &str,
        kind: MediaKind,
    ) -> Result<ResolvedResourceBuilder, ExtractError> {
        let platform_id = PlatformId::parse("pinterest")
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

    /// Segue o link curto `pin.it/<código>` e devolve o id do pin de destino. Sem cookie.
    async fn resolve_short_link(
        &self,
        ctx: &ExtractContext<'_>,
        code: &str,
    ) -> Result<String, ExtractError> {
        let short_url = format!("https://pin.it/{code}");
        let response = ctx.http.get(page_request(ctx, &short_url)).await?;
        match response.status_code {
            200..=299 => {}
            404 | 410 => return Err(short_link_not_found_error()),
            429 => return Err(rate_limited_error(response.header("retry-after"))),
            500..=599 => return Err(server_error(response.status_code)),
            other => {
                return Err(ExtractError::ExtractionFailed(format!(
                    "O Pinterest respondeu HTTP {other} ao abrir o link curto"
                )))
            }
        }
        let final_url = CanonicalUrl::parse(&response.final_url).map_err(|_| {
            ExtractError::ExtractionFailed(
                "O link curto do Pinterest levou a um endereço inválido".to_string(),
            )
        })?;
        match Self::parse_url_type(&final_url) {
            Some(PinterestUrlType::Pin(id)) => Ok(id),
            Some(_) => Err(ExtractError::UnsupportedUrl(
                "Este link curto do Pinterest leva a um board ou perfil, ainda não suportado"
                    .to_string(),
            )),
            None => {
                let host = final_url
                    .as_url()
                    .host_str()
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_default();
                if is_pinterest_site_host(&host) {
                    Err(short_link_not_found_error())
                } else {
                    Err(ExtractError::UnsupportedUrl(format!(
                        "Este link curto do Pinterest leva para fora do Pinterest ({}). Baixe o endereço de destino",
                        sanitize_url_for_tracing(&response.final_url)
                    )))
                }
            }
        }
    }

    /// Um pedido à página do pin, com ou sem cookie.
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
                format!("O Pinterest respondeu HTTP {other} ao pedir o pin"),
            ))),
        }
    }

    /// Baixa e lê a página do pin, tratando cookies recusados (ver doc do módulo).
    async fn resolve_pin(
        &self,
        ctx: &ExtractContext<'_>,
        pin_id: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        let page_url = Self::pin_page_url(pin_id);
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
                let silently_rejected = session && page_is_authenticated(&html) == Some(false);
                match self.parse_pin_page(&html, pin_id) {
                    Ok(mut resource) => {
                        if silently_rejected {
                            mark_cookies_expired_warning(&mut resource);
                        }
                        Ok(resource)
                    }
                    Err(err) if silently_rejected && is_auth_error(&err) => {
                        Err(cookies_rejected_error())
                    }
                    Err(err) => Err(err),
                }
            }
            Err(PageFetchError::Other(err)) => Err(err),
            Err(PageFetchError::Refused) if cookie.is_none() => Err(anonymous_refused_error()),
            Err(PageFetchError::Refused) => {
                match self.fetch_page_once(ctx, &page_url, None).await {
                    Ok(html) => {
                        let mut resource = self.parse_pin_page(&html, pin_id).map_err(|err| {
                            if is_auth_error(&err) {
                                cookies_rejected_error()
                            } else {
                                err
                            }
                        })?;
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
    /// O Pinterest recusou (HTTP 401/403 ou ida para `/login`).
    Refused,
    /// Qualquer outro erro, que encerra sem nova tentativa.
    Other(ExtractError),
}

#[async_trait]
impl Extractor for PinterestExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let Some(host) = url.as_url().host_str() else {
            return MatchScore::None;
        };
        let host = host.to_ascii_lowercase();
        if !is_pinterest_site_host(&host)
            && !matches!(
                host.as_str(),
                "pin.it" | "i.pinimg.com" | "v.pinimg.com" | "v1.pinimg.com"
            )
        {
            return MatchScore::None;
        }
        match Self::parse_url_type(url) {
            Some(PinterestUrlType::Pin(_) | PinterestUrlType::ShortLink(_)) => {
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
                "URL do Pinterest ainda não suportada: {}",
                sanitize_url_for_tracing(url.as_str())
            ))
        })?;
        let pin_id = match route {
            PinterestUrlType::Pin(id) => id,
            PinterestUrlType::ShortLink(code) => self.resolve_short_link(&ctx, &code).await?,
            PinterestUrlType::Board { .. } => {
                return Err(ExtractError::UnsupportedUrl(
                    "Board do Pinterest ainda não suportado; use o endereço de um pin".to_string(),
                ))
            }
            PinterestUrlType::UserProfile { .. } => {
                return Err(ExtractError::UnsupportedUrl(
                    "Perfil do Pinterest ainda não suportado; use o endereço de um pin"
                        .to_string(),
                ))
            }
            PinterestUrlType::DirectImage(_) | PinterestUrlType::DirectVideo(_) => {
                return Err(ExtractError::UnsupportedUrl(
                    "Link direto do CDN do Pinterest ainda não suportado aqui; use o endereço do pin"
                        .to_string(),
                ))
            }
        };
        self.resolve_pin(&ctx, &pin_id).await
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
// Leitura da página
// ============================================================================

/// Os objetos JSON passados a `__PWS_RELAY_REGISTER_COMPLETED_REQUEST__(...)` na página.
pub fn relay_payloads(html: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(pos) = rest.find(RELAY_MARKER) {
        rest = &rest[pos + RELAY_MARKER.len()..];
        if out.len() >= MAX_RELAY_BLOCKS {
            break;
        }
        // 1º argumento: a consulta (texto JSON); 2º: o resultado.
        let mut first = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        let Some(Ok(Value::String(_))) = first.next() else {
            continue;
        };
        let after_query = rest.get(first.byte_offset()..).unwrap_or_default();
        let Some(payload_src) = after_query.trim_start().strip_prefix(',') else {
            continue;
        };
        let mut second = serde_json::Deserializer::from_str(payload_src).into_iter::<Value>();
        if let Some(Ok(payload)) = second.next() {
            out.push(payload);
        }
    }
    out
}

/// Junta os blocos da página que falam do pin `pin_id` num só objeto (cada bloco traz uma parte
/// dos campos). Pin inexistente (`PinNotFound`) vira erro de "não encontrado".
fn pin_data_from_page(html: &str, pin_id: &str) -> Result<Value, ExtractError> {
    let payloads = relay_payloads(html);
    let mut merged: Option<Value> = None;
    let mut not_found = false;
    let mut site_error = false;
    for payload in &payloads {
        let Some(query) = payload
            .pointer("/data/v3GetPinQueryv2")
            .filter(|q| !q.is_null())
        else {
            // Medido em 30/11/2026 (1 em 180 pedidos): `{"data":{"v3GetPinQueryv2":null},
            // "errors":[{"message":"INTERNAL GRAPHQL ERROR"...}]}`.
            site_error |= payload
                .get("errors")
                .and_then(Value::as_array)
                .is_some_and(|e| !e.is_empty());
            continue;
        };
        match query.get("__typename").and_then(Value::as_str) {
            Some("PinNotFound") => {
                not_found = true;
                continue;
            }
            // Muro de login para visitante anônimo (medido em 30/11/2026: ~1 em 8 pedidos do
            // Savor, sem padrão). Não se repete o pedido para driblar (decisão do dono pendente).
            Some("AuthGateBlocked") => return Err(login_wall_error()),
            _ => {}
        }
        let Some(data) = query.get("data").filter(|d| d.is_object()) else {
            continue;
        };
        let same_pin = data
            .get("entityId")
            .and_then(Value::as_str)
            .is_none_or(|id| id == pin_id);
        if !same_pin {
            continue;
        }
        match merged.as_mut() {
            Some(target) => deep_merge(target, data),
            None => merged = Some(data.clone()),
        }
    }
    if let Some(pin) = merged {
        return Ok(pin);
    }
    if not_found {
        return Err(not_found_error());
    }
    if site_error {
        return Err(site_internal_error());
    }
    // Segunda forma da página (medida em 30/11/2026, ~1 em 10 pedidos): os dados vêm no estado
    // inicial (`__PWS_INITIAL_PROPS__.initialReduxState.pins.<id>`), em `snake_case`, no mesmo
    // formato da API `PinResource`.
    match redux_state(html) {
        Some(state) => {
            if let Some(pin) = state
                .pointer("/initialReduxState/pins")
                .and_then(|pins| pins.get(pin_id))
                .filter(|p| p.is_object())
            {
                return Ok(normalize_api_pin(pin));
            }
            match redux_pin_error_status(&state) {
                Some(404) => Err(not_found_error()),
                // Medido em 30/11/2026: erro 403 (código interno 6427) ao montar a página de um
                // pin público que abre normalmente no pedido seguinte.
                Some(_) => Err(site_internal_error()),
                None => Err(page_without_data_error()),
            }
        }
        None => Err(page_without_data_error()),
    }
}

fn page_without_data_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "A página do Pinterest veio sem os dados do pin (o site pode ter mudado)".to_string(),
    )
}

/// JSON de `<script id="__PWS_INITIAL_PROPS__" type="application/json">`.
fn redux_state(html: &str) -> Option<Value> {
    script_json(html, "__PWS_INITIAL_PROPS__")
}

/// A página diz se a visita está logada: `__PWS_DATA__.context.is_authenticated` (forma
/// principal) ou `initialReduxState.session.isAuthenticated` (forma "redux").
pub fn page_is_authenticated(html: &str) -> Option<bool> {
    script_json(html, "__PWS_DATA__")
        .and_then(|d| {
            d.pointer("/context/is_authenticated")
                .and_then(Value::as_bool)
        })
        .or_else(|| {
            redux_state(html).and_then(|s| {
                s.pointer("/initialReduxState/session/isAuthenticated")
                    .and_then(Value::as_bool)
            })
        })
}

/// JSON de `<script id="<id>" ...>`.
fn script_json(html: &str, id: &str) -> Option<Value> {
    let marker = format!("id=\"{id}\"");
    let start = html.find(&marker)?;
    let after_tag = &html[start..];
    let body_start = after_tag.find('>')? + 1;
    let body = &after_tag[body_start..];
    let body_end = body.find("</script>")?;
    serde_json::from_str(&body[..body_end]).ok()
}

/// Status HTTP do erro que o servidor do Pinterest registrou ao montar a página
/// (`initialReduxState.resources.PinResource.*.error.httpStatus`).
fn redux_pin_error_status(state: &Value) -> Option<u64> {
    state
        .pointer("/initialReduxState/resources/PinResource")?
        .as_object()?
        .values()
        .find_map(|entry| entry.pointer("/error/httpStatus").and_then(Value::as_u64))
}

/// Converte um pin no formato da API (`snake_case`) para os nomes que o parser usa (os da
/// página principal). Só os campos lidos pelo parser.
fn normalize_api_pin(pin: &Value) -> Value {
    let mut out = serde_json::Map::new();
    let mut copy = |from: &str, to: &str| {
        if let Some(v) = pin.get(from).filter(|v| !v.is_null()) {
            out.insert(to.to_string(), v.clone());
        }
    };
    copy("id", "entityId");
    copy("title", "title");
    copy("grid_title", "gridTitle");
    copy("closeup_unified_title", "closeupUnifiedTitle");
    copy("closeup_unified_description", "closeupUnifiedDescription");
    copy("description", "description");
    copy("created_at", "createdAt");
    copy("domain", "domain");
    copy("embed", "embed");
    copy("carousel_data", "carouselData");
    for (from, to) in [("orig", "images_orig"), ("736x", "images_736x")] {
        if let Some(v) = pin.pointer(&format!("/images/{from}")) {
            out.insert(to.to_string(), v.clone());
        }
    }
    if let Some(list) = pin.pointer("/videos/video_list") {
        out.insert(
            "videos".to_string(),
            serde_json::json!({ "videoList": list }),
        );
    }
    for (from, to) in [
        ("closeup_attribution", "closeupAttribution"),
        ("pinner", "pinner"),
    ] {
        if let Some(person) = pin.get(from).filter(|v| v.is_object()) {
            out.insert(
                to.to_string(),
                serde_json::json!({
                    "fullName": person.get("full_name"),
                    "username": person.get("username"),
                    "entityId": person.get("id"),
                }),
            );
        }
    }
    if let Some(pages) = pin
        .pointer("/story_pin_data/pages")
        .and_then(Value::as_array)
    {
        let pages: Vec<Value> = pages
            .iter()
            .map(|page| {
                let blocks: Vec<Value> = page
                    .get("blocks")
                    .and_then(Value::as_array)
                    .map(|blocks| blocks.iter().map(normalize_api_block).collect())
                    .unwrap_or_default();
                serde_json::json!({ "blocks": blocks })
            })
            .collect();
        out.insert(
            "storyPinData".to_string(),
            serde_json::json!({ "pages": pages }),
        );
    }
    // Marcas de DRM continuam visíveis para `contains_drm_marker`.
    if contains_drm_marker(pin, 0) {
        out.insert("drm".to_string(), Value::Bool(true));
    }
    Value::Object(out)
}

/// Bloco de story pin da API: `block_type` 3 = vídeo (`video.video_list`), 2 = imagem
/// (`image.images.<tamanho>`).
fn normalize_api_block(block: &Value) -> Value {
    let block_type = block.get("block_type").and_then(Value::as_u64);
    let video_list = block.pointer("/video/video_list");
    if block_type == Some(3) || video_list.is_some() {
        return serde_json::json!({
            "__typename": "StoryPinVideoBlock",
            "videoDataV2": { "videoList": video_list.cloned().unwrap_or(Value::Null) },
        });
    }
    let images = block.pointer("/image/images");
    if block_type == Some(2) || images.is_some() {
        let pick = |key: &str| images.and_then(|i| i.get(key)).cloned();
        return serde_json::json!({
            "__typename": "StoryPinImageBlock",
            "images_orig": pick("originals"),
            "images_1200x": pick("1200x"),
            "images_750x": pick("736x"),
        });
    }
    Value::Null
}

/// Junta `src` em `target`: objetos campo a campo, listas item a item; valor já presente e não
/// nulo é mantido.
fn deep_merge(target: &mut Value, src: &Value) {
    match (target, src) {
        (Value::Object(t), Value::Object(s)) => {
            for (key, value) in s {
                match t.get_mut(key) {
                    Some(existing) if !existing.is_null() => deep_merge(existing, value),
                    _ => {
                        t.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (Value::Array(t), Value::Array(s)) => {
            for (idx, value) in s.iter().enumerate() {
                match t.get_mut(idx) {
                    Some(existing) if !existing.is_null() => deep_merge(existing, value),
                    Some(existing) => *existing = value.clone(),
                    None => t.push(value.clone()),
                }
            }
        }
        _ => {}
    }
}

/// Procura marcas de DRM no pin (o Pinterest real não usa; defesa contra mudança do site).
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

fn has_carousel(pin: &Value) -> bool {
    pin.get("carouselData").is_some_and(|c| {
        c.as_object().is_some_and(|map| {
            map.values()
                .any(|v| v.as_array().is_some_and(|slots| slots.len() > 1))
        })
    })
}

// ============================================================================
// Dados do pin
// ============================================================================

struct PinMeta {
    pin_id: String,
    title: String,
    canonical_url: CanonicalUrl,
    creator: Option<CreatorInfo>,
    thumbnail: Option<Thumbnail>,
    created_at: Option<String>,
    description: Option<String>,
}

impl PinMeta {
    fn from_pin(pin: &Value, pin_id: &str) -> Result<Self, ExtractError> {
        let canonical_url = CanonicalUrl::parse(&PinterestExtractor::pin_page_url(pin_id))
            .map_err(|e| ExtractError::ExtractionFailed(format!("URL do pin inválida: {e}")))?;
        let title = ["title", "gridTitle", "closeupUnifiedTitle"]
            .iter()
            .filter_map(|k| pin.get(*k).and_then(Value::as_str))
            .map(clean_text)
            .find(|t| !t.is_empty())
            .unwrap_or_else(|| format!("Pin do Pinterest {pin_id}"));
        let creator = ["closeupAttribution", "pinner"]
            .iter()
            .filter_map(|k| pin.get(*k).filter(|v| v.is_object()))
            .find_map(|person| {
                let username = person
                    .get("username")
                    .and_then(Value::as_str)
                    .filter(|u| !u.is_empty());
                let name = person
                    .get("fullName")
                    .and_then(Value::as_str)
                    .map(clean_text)
                    .filter(|n| !n.is_empty())
                    .or_else(|| username.map(str::to_string))?;
                Some(CreatorInfo {
                    name,
                    id: person
                        .get("entityId")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    url: username.and_then(|u| {
                        u.chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_')
                            .then(|| {
                                CanonicalUrl::parse(&format!("https://www.pinterest.com/{u}/")).ok()
                            })
                            .flatten()
                    }),
                })
            });
        let thumbnail = image_detail(pin, "images_736x").map(|(url, w, h)| Thumbnail {
            url,
            resolution: (w > 0 && h > 0).then(|| Resolution::new(w, h)),
            id: Some("736x".to_string()),
        });
        let description = ["closeupUnifiedDescription", "description"]
            .iter()
            .filter_map(|k| pin.get(*k).and_then(Value::as_str))
            .map(clean_text)
            .find(|t| !t.is_empty());
        Ok(Self {
            pin_id: pin_id.to_string(),
            title,
            canonical_url,
            creator,
            thumbnail,
            created_at: pin
                .get("createdAt")
                .and_then(Value::as_str)
                .map(str::to_string),
            description,
        })
    }

    fn extra(&self, duration: Option<f64>) -> Value {
        let mut extra = serde_json::json!({
            "created_at": self.created_at,
            "description": self.description,
        });
        if let (Some(secs), Some(obj)) = (duration, extra.as_object_mut()) {
            obj.insert("duration".to_string(), serde_json::json!(secs));
        }
        extra
    }
}

// ============================================================================
// Formatos
// ============================================================================

struct StoryItem {
    kind: MediaKind,
    formats: Vec<MediaFormat>,
    duration: Option<f64>,
}

/// Itens de um story pin, na ordem das páginas: um por bloco de vídeo ou de imagem.
fn story_items(pin: &Value) -> Vec<StoryItem> {
    let Some(pages) = pin.pointer("/storyPinData/pages").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for page in pages {
        let Some(blocks) = page.get("blocks").and_then(Value::as_array) else {
            continue;
        };
        for block in blocks {
            if items.len() >= MAX_STORY_ITEMS {
                return items;
            }
            match block.get("__typename").and_then(Value::as_str) {
                Some("StoryPinVideoBlock") => {
                    let lists = story_video_lists(block);
                    let formats = video_formats(&lists);
                    if !formats.is_empty() {
                        items.push(StoryItem {
                            kind: MediaKind::Video,
                            formats,
                            duration: video_duration(&lists),
                        });
                    }
                }
                Some("StoryPinImageBlock") => {
                    let formats = story_image_formats(block);
                    if !formats.is_empty() {
                        items.push(StoryItem {
                            kind: MediaKind::Image,
                            formats,
                            duration: None,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    items
}

/// Listas de vídeo de um bloco de story pin: cada campo de `videoDataV2` (`videoList`,
/// `videoList720P`, `videoListEXP3`...) é um mapa `chave → {url, width, height, duration}`.
fn story_video_lists(block: &Value) -> Vec<&Value> {
    let mut lists = Vec::new();
    for holder in ["videoDataV2", "video"] {
        if let Some(map) = block.get(holder).and_then(Value::as_object) {
            for value in map.values().filter(|v| v.is_object()) {
                lists.push(value);
            }
        }
    }
    lists
}

/// Todas as entradas `{chave, detalhe}` com `url` das listas de vídeo.
fn video_entries<'a>(lists: &[&'a Value]) -> Vec<(&'a str, &'a Value)> {
    let mut entries = Vec::new();
    for list in lists {
        let Some(map) = list.as_object() else {
            continue;
        };
        for (key, detail) in map {
            if detail
                .get("url")
                .and_then(Value::as_str)
                .is_some_and(|u| !u.is_empty())
            {
                entries.push((key.as_str(), detail));
            }
        }
    }
    entries
}

fn video_duration(lists: &[&Value]) -> Option<f64> {
    video_entries(lists)
        .iter()
        .filter_map(|(_, d)| d.get("duration").and_then(Value::as_f64))
        .find(|ms| *ms > 0.0)
        .map(|ms| ms / 1000.0)
}

/// Formatos de vídeo. Medido em 30/11/2026 (ffprobe):
/// - `v720P` (`/mc/720p/`): MP4 H.264 + AAC na MAIOR resolução do pin (até 1080x1920), com a
///   resolução certa no JSON;
/// - `vEXPn` (`/mc/expMp4/..._t<k>.mp4`): MP4 H.264 + AAC MENORES do que o JSON diz (o JSON
///   repete a resolução do original), então a resolução fica em branco e o número `k` ordena;
/// - `vHLSV3MOBILE`, `vHLSV4` (`.m3u8`): manifesto HLS (até 720p), usado só se faltar MP4.
fn video_formats(lists: &[&Value]) -> Vec<MediaFormat> {
    let mut formats = Vec::new();
    let mut seen_urls = HashSet::new();
    let mut used_ids = HashSet::new();
    let mut entries = video_entries(lists);
    // O `v720P` primeiro: quando o mesmo arquivo aparece com outra chave (`vEXP7`), fica o dele.
    entries.sort_by_key(|(key, _)| u8::from(!key.to_ascii_lowercase().contains("720p")));
    for (key, detail) in entries {
        let Some(raw) = detail.get("url").and_then(Value::as_str) else {
            continue;
        };
        let Ok(media_url) = MediaUrl::parse(raw) else {
            continue;
        };
        if !is_pinimg_host(media_url.as_str()) || !seen_urls.insert(strip_query(raw).to_string()) {
            continue;
        }
        let key_lower = key.to_ascii_lowercase();
        let path = strip_query(raw).to_ascii_lowercase();
        let width = detail.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
        let height = detail.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
        if path.ends_with(".m3u8") {
            let mut fmt = MediaFormat::new(
                ensure_unique_format_id(format!("hls-{key_lower}"), &mut used_ids),
                "m3u8",
                MediaKind::Video,
                Protocol::Hls,
            );
            fmt.url = Some(media_url);
            fmt.vcodec = Some("h264".to_string());
            fmt.acodec = Some("aac".to_string());
            fmt.quality_label = Some("HLS".to_string());
            fmt.quality_score = 1;
            formats.push(fmt);
            continue;
        }
        if !path.ends_with(".mp4") {
            continue;
        }
        let trusted = key_lower.contains("720p") || path.contains("/mc/720p/");
        let mut fmt = MediaFormat::new(
            ensure_unique_format_id(
                if trusted {
                    "mp4-original".to_string()
                } else {
                    format!("mp4-{key_lower}")
                },
                &mut used_ids,
            ),
            "mp4",
            MediaKind::Video,
            Protocol::Direct,
        );
        fmt.url = Some(media_url);
        fmt.vcodec = Some("h264".to_string());
        fmt.acodec = Some("aac".to_string());
        if trusted {
            fmt.resolution = (width > 0 && height > 0).then(|| Resolution::new(width, height));
            fmt.quality_label = (height > 0).then(|| format!("{width}x{height}"));
            fmt.quality_score = 1_000_000_i32.saturating_add(height as i32);
        } else {
            fmt.quality_label = Some(key.to_string());
            fmt.quality_score = 10_i32.saturating_add(exp_tier(&path));
        }
        formats.push(fmt);
    }
    formats
}

/// `..._t3.mp4` → 3 (variantes menores do `expMp4`).
fn exp_tier(path: &str) -> i32 {
    path.rsplit('/')
        .next()
        .and_then(|name| name.strip_suffix(".mp4"))
        .and_then(|stem| stem.rsplit_once("_t"))
        .and_then(|(_, n)| n.parse::<i32>().ok())
        .unwrap_or(0)
}

/// Imagem do pin: o original (`images_orig`) e, como alternativa, a 736x.
fn pin_image_formats(pin: &Value) -> Vec<MediaFormat> {
    let mut formats = Vec::new();
    let mut used_ids = HashSet::new();
    if let Some((url, w, h)) = image_detail(pin, "images_orig") {
        formats.push(image_format(url, "image-original", w, h, 3, &mut used_ids));
    }
    if let Some((url, _, _)) = image_detail(pin, "images_736x") {
        if !formats.iter().any(|f| f.url.as_ref() == Some(&url)) {
            // Sem resolução de propósito: o original tem de ganhar na escolha.
            formats.push(image_format(url, "image-736x", 0, 0, 1, &mut used_ids));
        }
    }
    formats
}

/// Imagem de uma página de story pin: o maior tamanho que a página informa.
fn story_image_formats(block: &Value) -> Vec<MediaFormat> {
    let mut used_ids = HashSet::new();
    for (key, id, score) in [
        ("images_orig", "image-original", 3),
        ("images_1200x", "image-1200x", 2),
        ("images_750x", "image-750x", 1),
    ] {
        if let Some((url, w, h)) = image_detail(block, key) {
            return vec![image_format(url, id, w, h, score, &mut used_ids)];
        }
    }
    Vec::new()
}

fn image_detail(holder: &Value, key: &str) -> Option<(MediaUrl, u32, u32)> {
    let detail = holder.get(key)?;
    let raw = detail.get("url").and_then(Value::as_str)?;
    let url = MediaUrl::parse(raw).ok()?;
    if !is_pinimg_host(url.as_str()) {
        return None;
    }
    let w = detail.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
    let h = detail.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
    Some((url, w, h))
}

fn image_format(
    url: MediaUrl,
    base_id: &str,
    width: u32,
    height: u32,
    quality_score: i32,
    used_ids: &mut HashSet<String>,
) -> MediaFormat {
    let ext = ext_from_url(url.as_str()).unwrap_or("jpg");
    let mut fmt = MediaFormat::new(
        ensure_unique_format_id(base_id.to_string(), used_ids),
        ext,
        MediaKind::Image,
        Protocol::Direct,
    );
    fmt.url = Some(url);
    fmt.resolution = (width > 0 && height > 0).then(|| Resolution::new(width, height));
    fmt.quality_label = (height > 0).then(|| format!("{width}x{height}"));
    fmt.quality_score = quality_score;
    fmt
}

// ============================================================================
// Erros
// ============================================================================

fn not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Pin do Pinterest não encontrado (apagado, privado ou endereço errado)".to_string(),
    )
}

fn site_internal_error() -> ExtractError {
    ExtractError::Core(
        SavorError::network(
            "PINTEREST_SITE_ERROR",
            "O Pinterest teve um erro interno ao montar a página do pin. Tente de novo mais tarde",
        )
        .with_retryable(true),
    )
}

/// Código do erro de muro de login (`AuthGateBlocked`).
pub const LOGIN_WALL_CODE: &str = "PINTEREST_LOGIN_WALL";

fn login_wall_error() -> ExtractError {
    ExtractError::Core(SavorError::auth(
        LOGIN_WALL_CODE,
        "O Pinterest pediu login para mostrar este pin (muro de login para visitante). Tente de novo mais tarde ou use --cookies com um arquivo Netscape de uma conta do Pinterest",
    ))
}

fn anonymous_refused_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "O Pinterest recusou o acesso sem login a este pin. Use --cookies com um arquivo Netscape de uma conta do Pinterest"
            .to_string(),
    )
}

fn cookies_rejected_error() -> ExtractError {
    ExtractError::AuthenticationRequired(COOKIES_EXPIRED_ERROR_MSG.to_string())
}

fn is_auth_error(err: &ExtractError) -> bool {
    match err {
        ExtractError::AuthenticationRequired(_) => true,
        ExtractError::Core(core) => core.category == savor_domain::errors::ErrorCategory::Auth,
        _ => false,
    }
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

/// O cabeçalho `Cookie` traz uma sessão (`_pinterest_sess`, ou `_auth` diferente de `0`)?
fn has_session_cookie(header: &str) -> bool {
    header.split(';').any(|pair| {
        let mut parts = pair.trim().splitn(2, '=');
        let name = parts.next().unwrap_or_default().trim();
        let value = parts.next().unwrap_or_default().trim();
        SESSION_COOKIE_NAMES.contains(&name) && !value.is_empty() && value != "0"
    })
}

/// Ida para a página de login do Pinterest.
fn is_login_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        let parsed = u.as_url();
        parsed
            .host_str()
            .is_some_and(|h| is_pinterest_site_host(&h.to_ascii_lowercase()))
            && parsed.path().to_ascii_lowercase().starts_with("/login")
    })
}

fn short_link_not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Link curto do Pinterest inválido ou vencido (não leva a nenhum pin)".to_string(),
    )
}

fn server_error(status: u16) -> ExtractError {
    ExtractError::Core(SavorError::network(
        "PINTEREST_SERVER_ERROR",
        format!("O Pinterest respondeu com erro de servidor (HTTP {status})"),
    ))
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let wait = retry_after.and_then(sanitize_retry_after);
    let message = match wait {
        Some(w) => {
            format!("O Pinterest limitou os pedidos (HTTP 429). Tente de novo depois de {w}")
        }
        None => "O Pinterest limitou os pedidos (HTTP 429). Tente de novo mais tarde".to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("PINTEREST_RATE_LIMITED", message))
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

/// `pinterest.<tld>` ou `<sub>.pinterest.<tld>` para os domínios conhecidos.
fn is_pinterest_site_host(host: &str) -> bool {
    PINTEREST_TLDS.iter().any(|tld| {
        let bare = format!("pinterest.{tld}");
        host == bare
            || host
                .strip_suffix(&bare)
                .and_then(|prefix| prefix.strip_suffix('.'))
                .is_some_and(|sub| {
                    !sub.is_empty()
                        && !sub.contains('.')
                        && sub.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                })
    })
}

fn is_pinimg_host(url: &str) -> bool {
    CanonicalUrl::parse(url).is_ok_and(|u| {
        u.as_url().scheme() == "https"
            && u.as_url()
                .host_str()
                .is_some_and(|h| h.eq_ignore_ascii_case("pinimg.com") || h.ends_with(".pinimg.com"))
    })
}

/// Id numérico de `/pin/<id>` ou `/pin/<slug>--<id>`.
fn pin_id_from_segment(segment: &str) -> Option<String> {
    let candidate = segment.rsplit("--").next().unwrap_or(segment);
    ((1..=25).contains(&candidate.len()) && candidate.chars().all(|c| c.is_ascii_digit()))
        .then(|| candidate.to_string())
}

fn is_reserved_system_route(segment: &str) -> bool {
    matches!(
        segment.to_ascii_lowercase().as_str(),
        "login"
            | "signup"
            | "register"
            | "settings"
            | "ideas"
            | "today"
            | "business"
            | "about"
            | "press"
            | "careers"
            | "terms"
            | "privacy"
            | "resource"
            | "search"
            | "shopping"
            | "help"
            | "explore"
            | "topics"
            | "categories"
            | "notifications"
            | "messages"
            | "edit"
            | "pin"
            | "password"
            | "logout"
            | "_"
    )
}

fn strip_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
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
