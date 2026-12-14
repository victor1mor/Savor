#![deny(unsafe_code)]

//! Extrator do Flickr (`www.flickr.com`, `flickr.com`, `m.flickr.com` e links curtos `flic.kr`).
//!
//! Fluxo medido no site público em 30/11/2026, sem conta, sem cookie e com
//! `User-Agent: Savor/1.0` (sem imitar navegador, sem a API REST e sem a chave do site):
//!
//! - a página pública da foto (`https://www.flickr.com/photos/<dono>/<id>/`) traz os dados no bloco
//!   `modelExport: {...}` (JSON puro): título, dono, licença, tipo (`mediaType: "video"` nos
//!   vídeos) e a lista de tamanhos da imagem no CDN `live.staticflickr.com`. O tamanho original
//!   (`o`) só aparece quando o dono permite baixar; senão a lista para no maior tamanho liberado
//!   (2K, 4K, 6K...). O Savor escolhe o original quando existe, senão o maior;
//! - nos vídeos, a página aponta o player embutido público (`twitter:player`,
//!   `https://embedr.flickr.com/photos/<id>`). Esse player traz `var photoSizes = [...]` com as
//!   versões do vídeo como links do próprio site (`/photos/<dono>/<id>/play/<tipo>/<segredo>/`,
//!   ex.: `1080p`, `720p`, `360p`, `288p`, `appletv`, `700`, `iphone_wifi`), que respondem 302
//!   para o MP4 assinado no CDN. São as mesmas versões que a API (`video.getStreamInfo`) lista ao
//!   `yt-dlp 2026.11.23`. Cada versão medida é um MP4 H.264 + AAC;
//! - o yt-dlp 2026.11.23 usa a API REST com a chave (`site_key`) do site web e só baixa vídeo. O
//!   Savor não usa a API nem a chave: lê só as páginas públicas.
//!
//! Recusados com código 2 ("ainda não suportado"): álbum (`/albums/`, `/sets/`, `flic.kr/s/`),
//! galeria, perfil/fotostream, favoritos, grupo e qualquer outra página.
//!
//! **Cookies:** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE nos pedidos de página em
//! `www.flickr.com` (a página da foto) e `embedr.flickr.com` (o player do vídeo); nunca no link
//! curto `flic.kr`, no CDN, nos links `/play/` nem em `MediaFormat.http_headers`. Se o Flickr
//! recusar:
//! - recusa explícita (HTTP 401/403, ida para a página de login ou laço de redirecionamento por
//!   `/siteauth/`, medido com cookies inventados): UMA nova tentativa SEM
//!   cookies; se abrir, o recurso sai com o aviso `cookies_expired_warning`; se não,
//!   `AuthenticationRequired` (código 4);
//! - recusa silenciosa (cookies de sessão enviados e a página diz `root.auth = {"signedIn":false}`):
//!   a página já é a anônima, então não há novo pedido; o recurso sai com o mesmo aviso.
//!
//! No máximo 2 pedidos à página da foto e 1 ao player, sem laço.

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

/// Hosts do Flickr aceitos (medidos em 30/11/2026).
const SUPPORTED_HOSTS: [&str; 4] = ["flickr.com", "www.flickr.com", "m.flickr.com", "flic.kr"];

/// Host do link curto (`/p/<código>` → foto; `/s/<código>` → álbum).
const SHORT_LINK_HOST: &str = "flic.kr";
/// Host do player embutido público (só lido quando a página da foto aponta para ele).
const EMBED_HOST: &str = "embedr.flickr.com";
/// Host das páginas do site (os links `/play/` dos vídeos ficam aqui).
const SITE_HOST: &str = "www.flickr.com";

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
const MODEL_MARKER: &str = "modelExport:";
const SIZES_MARKER: &str = "var photoSizes = ";
const AUTH_MARKER: &str = "root.auth = ";
/// Limite de versões de vídeo lidas do player (o real tem até 5).
const MAX_VIDEO_STREAMS: usize = 32;
/// Limite de tamanhos de imagem lidos (o real tem até 17).
const MAX_IMAGE_SIZES: usize = 64;
const MAX_TITLE_CHARS: usize = 200;

/// Ordem de qualidade das versões de vídeo, da pior para a melhor (a mesma do yt-dlp 2026.11.23).
const VIDEO_QUALITY_ORDER: [&str; 10] = [
    "288p",
    "iphone_wifi",
    "100",
    "300",
    "700",
    "360p",
    "appletv",
    "720p",
    "1080p",
    "orig",
];

/// Cookies que o próprio Flickr grava para qualquer visitante (medidos em 30/11/2026, respostas
/// anônimas). Qualquer outro cookie do arquivo é tratado como possível sessão de conta.
const ANONYMOUS_COOKIE_NAMES: [&str; 11] = [
    "xb",
    "ccc",
    "localization",
    "flrb",
    "flrbp",
    "flrbgrp",
    "flrbgdrp",
    "flrbgmrp",
    "flrbrst",
    "flrbrp",
    "flrtags",
];

/// Chave em `extra_metadata`: os cookies do Flickr foram recusados e a foto abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do Flickr foram recusados (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "o Flickr recusou os cookies (sessão vencida ou inválida) e a foto não abre sem login; exporte de novo o cookies.txt de uma conta do Flickr";

/// Rotas do Flickr reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlickrUrlType {
    /// Foto ou vídeo por id (`/photos/<dono>/<id>[/...]` ou `/photo.gne?id=<id>`).
    Photo {
        /// Id numérico da foto.
        id: String,
        /// Dono do endereço (apelido ou NSID), quando houver.
        user: Option<String>,
    },
    /// Link curto `flic.kr/p/<código>`.
    ShortLink(String),
    /// Álbum (`/photos/<dono>/albums/...`, `/sets/...`, `flic.kr/s/...`) — recusado.
    Album,
    /// Galeria (`/photos/<dono>/galleries/...`) — recusada.
    Gallery,
    /// Perfil, fotostream, favoritos e afins (`/photos/<dono>/...`, `/people/<dono>`) — recusado.
    Profile(String),
    /// Grupo (`/groups/...`) — recusado.
    Group,
}

/// Extrator do Flickr.
#[derive(Debug, Clone)]
pub struct FlickrExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for FlickrExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl FlickrExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("flickr")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "Flickr Extractor", "1.0.0", supported_hosts);
        Ok(Self { descriptor })
    }

    /// Cria o extrator (descritor vazio se algo der errado, sem pânico).
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Flickr Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Diz se o host é do Flickr (site, `m.` ou link curto).
    pub fn is_supported_host(host: &str) -> bool {
        SUPPORTED_HOSTS.contains(&host.to_ascii_lowercase().as_str())
    }

    /// Classifica uma URL do Flickr.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<FlickrUrlType> {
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

        if host == SHORT_LINK_HOST {
            return match (seg(0), seg(1), segments.len()) {
                (Some(p), Some(code), 2) if p.eq_ignore_ascii_case("p") && is_short_code(code) => {
                    Some(FlickrUrlType::ShortLink(code.to_string()))
                }
                (Some(s), Some(code), 2) if s.eq_ignore_ascii_case("s") && is_short_code(code) => {
                    Some(FlickrUrlType::Album)
                }
                _ => None,
            };
        }

        let first = seg(0)?.to_ascii_lowercase();
        match first.as_str() {
            "photo.gne" => parsed
                .query_pairs()
                .find(|(k, _)| k == "id")
                .map(|(_, v)| v.into_owned())
                .filter(|id| is_photo_id(id))
                .map(|id| FlickrUrlType::Photo { id, user: None }),
            "groups" | "group" => Some(FlickrUrlType::Group),
            "people" => seg(1)
                .filter(|u| is_user(u))
                .map(|u| FlickrUrlType::Profile(u.to_string())),
            "photos" => {
                let user = seg(1).filter(|u| is_user(u))?;
                let Some(second) = seg(2) else {
                    return Some(FlickrUrlType::Profile(user.to_string()));
                };
                if is_photo_id(second) {
                    return Some(FlickrUrlType::Photo {
                        id: second.to_string(),
                        user: Some(user.to_string()),
                    });
                }
                match second.to_ascii_lowercase().as_str() {
                    "albums" | "sets" | "collections" => Some(FlickrUrlType::Album),
                    "galleries" => Some(FlickrUrlType::Gallery),
                    _ => Some(FlickrUrlType::Profile(user.to_string())),
                }
            }
            _ => None,
        }
    }

    /// Endereço público da página da foto (sempre `www.flickr.com`).
    pub fn photo_page_url(id: &str, user: Option<&str>) -> String {
        match user {
            Some(u) => format!("https://{SITE_HOST}/photos/{u}/{id}/"),
            None => format!("https://{SITE_HOST}/photo.gne?id={id}"),
        }
    }

    /// Lê a página HTML da foto (já baixada). Não acessa a rede.
    pub fn parse_photo_page(&self, html: &str, photo_id: &str) -> Result<PhotoPage, ExtractError> {
        let model = parse_model_export(html).ok_or_else(page_without_data_error)?;
        let photo = model
            .pointer("/main/photo-models")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|m| m.get("data"))
            .find(|d| d.get("id").and_then(Value::as_str) == Some(photo_id))
            .ok_or_else(not_found_error)?;
        if contains_drm_marker(photo, 0) {
            return Err(ExtractError::DrmProtected(
                "Mídia do Flickr marcada como protegida por DRM".to_string(),
            ));
        }
        let head = model
            .pointer("/main/photo-head-meta-models/0/data")
            .cloned()
            .unwrap_or(Value::Null);
        let is_public = model
            .pointer("/main/photo-privacy-models")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|m| m.get("data"))
            .find(|d| d.get("id").and_then(Value::as_str) == Some(photo_id))
            .and_then(|d| d.get("isPublic"))
            .and_then(Value::as_bool);
        Ok(PhotoPage {
            id: photo_id.to_string(),
            photo: photo.clone(),
            head,
            is_public,
        })
    }

    /// Monta o recurso de uma foto (imagem). Não acessa a rede.
    pub fn build_image_resource(&self, page: &PhotoPage) -> Result<ResolvedResource, ExtractError> {
        let sizes = image_sizes(&page.photo);
        let best = best_image_index(&sizes).ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "A página do Flickr veio sem nenhum tamanho de imagem (o site pode ter mudado)"
                    .to_string(),
            )
        })?;
        let best_height = sizes[best].height;
        let mut builder = self.base_builder(page, MediaKind::Image)?;
        for (i, size) in sizes.iter().enumerate() {
            // Proteção contra rotação: nenhum tamanho reduzido pode passar o escolhido na altura
            // (o Savor escolhe pela altura).
            if i != best && size.height > best_height {
                continue;
            }
            let mut fmt = MediaFormat::new(
                format!("photo-{}", size.key),
                size.ext.clone(),
                MediaKind::Image,
                Protocol::Direct,
            );
            fmt.url = Some(size.url.clone());
            fmt.resolution = (size.width > 0 && size.height > 0)
                .then(|| Resolution::new(size.width, size.height));
            fmt.quality_label = Some(if size.key == "o" {
                format!("Original {}x{}", size.width, size.height)
            } else {
                format!("{}x{}", size.width, size.height)
            });
            fmt.quality_score = if i == best { 1000 } else { 0 };
            builder = builder.add_format(fmt);
        }
        builder.build()
    }

    /// Lê o player embutido (já baixado) e monta o recurso do vídeo. Não acessa a rede.
    pub fn build_video_resource(
        &self,
        page: &PhotoPage,
        embed_html: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        let streams = video_streams(embed_html, &page.id).ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "O player do Flickr veio sem a lista de versões do vídeo (o site pode ter mudado)"
                    .to_string(),
            )
        })?;
        if streams.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "O player do Flickr não lista nenhuma versão pública deste vídeo".to_string(),
            ));
        }
        let mut builder = self.base_builder(page, MediaKind::Video)?;
        for stream in streams {
            builder = builder.add_format(stream);
        }
        builder.build()
    }

    fn base_builder(
        &self,
        page: &PhotoPage,
        kind: MediaKind,
    ) -> Result<ResolvedResourceBuilder, ExtractError> {
        let meta = PhotoMeta::from_page(page)?;
        let platform_id = PlatformId::parse("flickr")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(&page.id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(meta.canonical_url)
            .kind(kind)
            .title(meta.title)
            .extra_metadata(meta.extra);
        if let Some(creator) = meta.creator {
            builder = builder.creator(creator);
        }
        if let Some(thumb) = meta.thumbnail {
            builder = builder.add_thumbnail(thumb);
        }
        Ok(builder)
    }

    /// Segue o link curto e devolve (id, dono) da foto de destino. Sem cookie.
    async fn resolve_short_link(
        &self,
        ctx: &ExtractContext<'_>,
        code: &str,
    ) -> Result<(String, Option<String>), ExtractError> {
        let short_url = format!("https://{SHORT_LINK_HOST}/p/{code}");
        let response = ctx.http.get(page_request(ctx, &short_url)).await?;
        if is_login_url(&response.final_url) {
            return Err(ExtractError::AuthenticationRequired(
                "Este link curto do Flickr leva a uma foto privada ou que exige login. Com --cookies, use o endereço completo da foto (www.flickr.com/photos/...)"
                    .to_string(),
            ));
        }
        match response.status_code {
            200..=299 => {}
            404 | 410 => return Err(short_link_not_found_error()),
            429 => return Err(rate_limited_error(response.header("retry-after"))),
            500..=599 => return Err(server_error(response.status_code)),
            other => {
                return Err(ExtractError::ExtractionFailed(format!(
                    "O Flickr respondeu HTTP {other} ao abrir o link curto"
                )))
            }
        }
        let final_url =
            CanonicalUrl::parse(&response.final_url).map_err(|_| short_link_not_found_error())?;
        let final_host = final_url
            .as_url()
            .host_str()
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        // Álbum via link curto (medido: `short_urls.gne?photoset=...`).
        if final_url.as_url().path().ends_with("/short_urls.gne")
            && final_url
                .as_url()
                .query_pairs()
                .any(|(k, _)| k == "photoset")
        {
            return Err(album_unsupported_error());
        }
        match Self::parse_url_type(&final_url) {
            Some(FlickrUrlType::Photo { id, user }) => Ok((id, user)),
            Some(FlickrUrlType::Album) => Err(album_unsupported_error()),
            Some(FlickrUrlType::Gallery | FlickrUrlType::Profile(_) | FlickrUrlType::Group) => {
                Err(ExtractError::UnsupportedUrl(
                    "Este link curto do Flickr leva a uma galeria, perfil ou grupo, ainda não suportado"
                        .to_string(),
                ))
            }
            _ if final_host.ends_with("flickr.com") || final_host == SHORT_LINK_HOST => {
                // Medido: código inválido vai para `/photos///` (página de explorar).
                Err(short_link_not_found_error())
            }
            _ => Err(ExtractError::UnsupportedUrl(format!(
                "Este link curto do Flickr leva para fora do Flickr ({}). Baixe o endereço de destino",
                sanitize_url_for_tracing(&response.final_url)
            ))),
        }
    }

    /// Um pedido de página (foto ou player), com ou sem cookie.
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
        let response = ctx.http.get(request).await.map_err(|err| match err {
            // Medido (30/11/2026): com sessão inválida o Flickr manda para `/siteauth/` e de volta
            // para a foto, sem fim (o Savor não guarda cookies entre saltos). Com cookies, isso é
            // recusa dos cookies; sem cookies, é erro de rede comum.
            ExtractError::Core(ref e)
                if cookie.is_some() && e.code.as_str() == "REDIRECT_LIMIT" =>
            {
                PageFetchError::Refused
            }
            other => PageFetchError::Other(other),
        })?;
        if is_login_url(&response.final_url) {
            return Err(PageFetchError::Refused);
        }
        match response.status_code {
            200..=299 if is_empty_photo_url(&response.final_url) => {
                Err(PageFetchError::Other(not_found_error()))
            }
            200..=299 => Ok(String::from_utf8_lossy(&response.body).into_owned()),
            401 | 403 => Err(PageFetchError::Refused),
            404 | 410 => Err(PageFetchError::Other(not_found_error())),
            429 => Err(PageFetchError::Other(rate_limited_error(
                response.header("retry-after"),
            ))),
            500..=599 => Err(PageFetchError::Other(server_error(response.status_code))),
            other => Err(PageFetchError::Other(ExtractError::ExtractionFailed(
                format!("O Flickr respondeu HTTP {other} ao pedir a foto"),
            ))),
        }
    }

    /// Baixa e lê a página da foto, tratando cookies recusados (ver doc do módulo).
    async fn resolve_photo(
        &self,
        ctx: &ExtractContext<'_>,
        id: &str,
        user: Option<&str>,
    ) -> Result<ResolvedResource, ExtractError> {
        let page_url = Self::photo_page_url(id, user);
        let cookie = cookie_for(ctx, &page_url);
        let session = cookie.as_deref().is_some_and(has_session_cookie);
        let (html, used_cookie, warn) = match self
            .fetch_page_once(ctx, &page_url, cookie.as_deref())
            .await
        {
            Ok(html) => {
                let silently_rejected = session && page_signed_in(&html) == Some(false);
                (
                    html,
                    cookie.is_some() && !silently_rejected,
                    silently_rejected,
                )
            }
            Err(PageFetchError::Other(err)) => return Err(err),
            Err(PageFetchError::Refused) if cookie.is_none() => {
                return Err(anonymous_refused_error())
            }
            Err(PageFetchError::Refused) => {
                match self.fetch_page_once(ctx, &page_url, None).await {
                    Ok(html) => (html, false, true),
                    Err(PageFetchError::Refused) => return Err(cookies_rejected_error()),
                    Err(PageFetchError::Other(err)) => return Err(err),
                }
            }
        };
        let page = self.parse_photo_page(&html, id)?;
        let mut resource = if page.is_video() {
            let embed_url = page.embed_url().ok_or_else(|| {
                ExtractError::ExtractionFailed(
                    "A página do vídeo do Flickr não aponta o player público (o site pode ter mudado)"
                        .to_string(),
                )
            })?;
            // O player só leva cookie se a página da foto aceitou os cookies.
            let embed_cookie = if used_cookie {
                cookie_for(ctx, &embed_url)
            } else {
                None
            };
            let embed_html = match self
                .fetch_page_once(ctx, &embed_url, embed_cookie.as_deref())
                .await
            {
                Ok(html) => html,
                Err(PageFetchError::Refused) => return Err(anonymous_refused_error()),
                Err(PageFetchError::Other(err)) => return Err(err),
            };
            self.build_video_resource(&page, &embed_html)?
        } else {
            self.build_image_resource(&page)?
        };
        if warn {
            mark_cookies_expired_warning(&mut resource);
        }
        Ok(resource)
    }
}

/// Resultado de um pedido de página.
enum PageFetchError {
    /// O Flickr recusou (HTTP 401/403 ou ida para a página de login).
    Refused,
    /// Qualquer outro erro, que encerra sem nova tentativa.
    Other(ExtractError),
}

/// A página da foto já lida (`modelExport`).
#[derive(Debug, Clone)]
pub struct PhotoPage {
    id: String,
    photo: Value,
    head: Value,
    is_public: Option<bool>,
}

impl PhotoPage {
    /// A página é de um vídeo (`mediaType: "video"`).
    pub fn is_video(&self) -> bool {
        self.photo.get("mediaType").and_then(Value::as_str) == Some("video")
    }

    /// Endereço do player embutido público que a página aponta (`twitter:player`), validado.
    pub fn embed_url(&self) -> Option<String> {
        let raw = self.head.get("twitter:player").and_then(Value::as_str)?;
        let url = CanonicalUrl::parse(raw).ok()?;
        let parsed = url.as_url();
        let ok = parsed.scheme() == "https"
            && parsed.host_str().map(str::to_ascii_lowercase).as_deref() == Some(EMBED_HOST)
            && parsed.path().trim_end_matches('/') == format!("/photos/{}", self.id);
        ok.then(|| format!("https://{EMBED_HOST}/photos/{}", self.id))
    }
}

#[async_trait]
impl Extractor for FlickrExtractor {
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
            Some(FlickrUrlType::Photo { .. } | FlickrUrlType::ShortLink(_)) => {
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
                "URL do Flickr ainda não suportada: {}",
                sanitize_url_for_tracing(url.as_str())
            ))
        })?;
        let (id, user) =
            match route {
                FlickrUrlType::Photo { id, user } => (id, user),
                FlickrUrlType::ShortLink(code) => self.resolve_short_link(&ctx, &code).await?,
                FlickrUrlType::Album => return Err(album_unsupported_error()),
                FlickrUrlType::Gallery => return Err(ExtractError::UnsupportedUrl(
                    "Galeria do Flickr ainda não suportada; use o endereço de uma foto ou vídeo"
                        .to_string(),
                )),
                FlickrUrlType::Profile(_) => {
                    return Err(ExtractError::UnsupportedUrl(
                        "Perfil do Flickr ainda não suportado; use o endereço de uma foto ou vídeo"
                            .to_string(),
                    ))
                }
                FlickrUrlType::Group => {
                    return Err(ExtractError::UnsupportedUrl(
                        "Grupo do Flickr ainda não suportado; use o endereço de uma foto ou vídeo"
                            .to_string(),
                    ))
                }
            };
        self.resolve_photo(&ctx, &id, user.as_deref()).await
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

fn cookie_for(ctx: &ExtractContext<'_>, url: &str) -> Option<String> {
    ctx.cookies
        .cookie_header_for_url(url)
        .filter(|c| !c.trim().is_empty())
}

// ============================================================================
// Leitura das páginas
// ============================================================================

/// Lê o JSON de `modelExport: {...}` da página da foto.
pub fn parse_model_export(html: &str) -> Option<Value> {
    first_json_after(html, MODEL_MARKER).filter(Value::is_object)
}

/// A página diz se a visita está logada (`root.auth = {"signedIn":...}`).
pub fn page_signed_in(html: &str) -> Option<bool> {
    let start = html.find(AUTH_MARKER)? + AUTH_MARKER.len();
    let rest = html.get(start..)?;
    let end = rest.find('}')?;
    let block = rest.get(..end)?;
    let pos = block.find("\"signedIn\"")? + "\"signedIn\"".len();
    let value = block
        .get(pos..)?
        .trim_start()
        .strip_prefix(':')?
        .trim_start();
    if value.starts_with("true") {
        Some(true)
    } else if value.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

/// Primeiro valor JSON logo depois do marcador (o resto da linha é ignorado).
fn first_json_after(html: &str, marker: &str) -> Option<Value> {
    let start = html.find(marker)? + marker.len();
    let rest = html.get(start..)?.trim_start();
    serde_json::Deserializer::from_str(rest)
        .into_iter::<Value>()
        .next()?
        .ok()
}

/// Um tamanho de imagem da página.
#[derive(Debug, Clone)]
struct ImageSize {
    key: String,
    url: MediaUrl,
    ext: String,
    width: u32,
    height: u32,
}

/// Tamanhos de imagem de `photo-models[].data.sizes.data` no CDN do Flickr.
fn image_sizes(photo: &Value) -> Vec<ImageSize> {
    photo
        .pointer("/sizes/data")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .take(MAX_IMAGE_SIZES)
        .filter_map(|(key, entry)| {
            let data = entry.get("data").unwrap_or(entry);
            let raw = data
                .get("url")
                .or_else(|| data.get("displayUrl"))
                .and_then(Value::as_str)?;
            let absolute = if raw.starts_with("//") {
                format!("https:{raw}")
            } else {
                raw.to_string()
            };
            let url = MediaUrl::parse(&absolute)
                .ok()
                .filter(|u| is_flickr_cdn(u.as_str()))?;
            let ext = image_ext(url.as_str())?;
            Some(ImageSize {
                key: key.clone(),
                ext,
                url,
                width: u32_field(data.get("width")),
                height: u32_field(data.get("height")),
            })
        })
        .collect()
}

/// O original (`o`) quando existe; senão o maior em área.
fn best_image_index(sizes: &[ImageSize]) -> Option<usize> {
    sizes.iter().position(|s| s.key == "o").or_else(|| {
        sizes
            .iter()
            .enumerate()
            .max_by_key(|(_, s)| u64::from(s.width) * u64::from(s.height))
            .map(|(i, _)| i)
    })
}

/// Versões do vídeo listadas no player embutido (`var photoSizes = [[...]]`).
///
/// Devolve `None` se o player não trouxer a lista; uma lista vazia se ela não tiver vídeo.
fn video_streams(embed_html: &str, photo_id: &str) -> Option<Vec<MediaFormat>> {
    let list = first_json_after(embed_html, SIZES_MARKER)?;
    let entries = list.as_array()?;
    let flat = entries
        .iter()
        .flat_map(|e| match e {
            Value::Array(items) => items.iter().collect::<Vec<_>>(),
            other => vec![other],
        })
        .take(MAX_IMAGE_SIZES + MAX_VIDEO_STREAMS);
    let mut formats = Vec::new();
    let mut seen = HashSet::new();
    for entry in flat {
        let Some(source) = entry.get("source").and_then(Value::as_str) else {
            continue;
        };
        let Some(kind) = play_type(source, photo_id) else {
            continue;
        };
        let Ok(url) = MediaUrl::parse(source) else {
            continue;
        };
        if !seen.insert(kind.clone()) || formats.len() >= MAX_VIDEO_STREAMS {
            continue;
        }
        let width = u32_field(entry.get("width"));
        let height = u32_field(entry.get("height"));
        let rank = VIDEO_QUALITY_ORDER
            .iter()
            .position(|t| *t == kind)
            .map_or(0, |p| p + 1);
        let mut fmt = MediaFormat::new(
            format!("video-{kind}"),
            "mp4",
            MediaKind::Video,
            Protocol::Direct,
        );
        fmt.url = Some(url);
        // Medido (ffprobe, 30/11/2026): `1080p`, `720p`, `360p`, `288p`, `appletv`, `700` e
        // `iphone_wifi` são MP4 H.264 + AAC. `orig` (o arquivo enviado pelo dono) não apareceu em
        // nenhum vídeo medido: fica listado sem codec declarado.
        if kind != "orig" {
            fmt.vcodec = Some("h264".to_string());
            fmt.acodec = Some("aac".to_string());
        }
        fmt.resolution = (width > 0 && height > 0).then(|| Resolution::new(width, height));
        fmt.quality_label = Some(match (width, height) {
            (0, _) | (_, 0) => kind.clone(),
            (w, h) => format!("{kind} {w}x{h}"),
        });
        fmt.quality_score = i32::try_from(rank).unwrap_or(0);
        formats.push(fmt);
    }
    Some(formats)
}

/// `https://www.flickr.com/photos/<dono>/<id>/play/<tipo>/<segredo>/` → `<tipo>`.
fn play_type(source: &str, photo_id: &str) -> Option<String> {
    let url = CanonicalUrl::parse(source).ok()?;
    let parsed = url.as_url();
    if parsed.scheme() != "https"
        || parsed.host_str().map(str::to_ascii_lowercase).as_deref() != Some(SITE_HOST)
        || parsed.query().is_some()
    {
        return None;
    }
    let segs: Vec<&str> = parsed.path_segments()?.filter(|p| !p.is_empty()).collect();
    match segs.as_slice() {
        ["photos", user, id, "play", kind, secret]
            if is_user(user) && *id == photo_id && is_stream_type(kind) && is_secret(secret) =>
        {
            Some(kind.to_ascii_lowercase())
        }
        _ => None,
    }
}

struct PhotoMeta {
    title: String,
    canonical_url: CanonicalUrl,
    creator: Option<CreatorInfo>,
    thumbnail: Option<Thumbnail>,
    extra: Value,
}

impl PhotoMeta {
    fn from_page(page: &PhotoPage) -> Result<Self, ExtractError> {
        let photo = &page.photo;
        let owner = photo
            .pointer("/owner/data")
            .or_else(|| photo.get("owner"))
            .cloned()
            .unwrap_or(Value::Null);
        let owner_str = |key: &str| {
            owner
                .get(key)
                .and_then(Value::as_str)
                .map(clean_text)
                .filter(|s| !s.is_empty())
        };
        let nsid = owner_str("nsid")
            .or_else(|| owner_str("id"))
            .filter(|u| is_user(u));
        let path = owner_str("pathAlias")
            .filter(|u| is_user(u))
            .or_else(|| nsid.clone());
        let canonical_url =
            CanonicalUrl::parse(&FlickrExtractor::photo_page_url(&page.id, path.as_deref()))
                .map_err(|e| {
                    ExtractError::ExtractionFailed(format!("URL da foto inválida: {e}"))
                })?;
        let author = owner_str("realname").or_else(|| owner_str("username"));
        let title = photo
            .get("title")
            .and_then(Value::as_str)
            .map(clean_text)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| match &author {
                Some(name) => format!("Foto de {name} no Flickr"),
                None => format!("Foto do Flickr {}", page.id),
            });
        let creator = author
            .clone()
            .or_else(|| path.clone())
            .map(|name| CreatorInfo {
                name,
                id: nsid.clone(),
                url: path.as_deref().and_then(|p| {
                    CanonicalUrl::parse(&format!("https://{SITE_HOST}/photos/{p}/")).ok()
                }),
            });
        let sizes = image_sizes(photo);
        // Miniatura: o maior tamanho reduzido (nunca o original).
        let thumbnail = sizes
            .iter()
            .filter(|s| s.key != "o")
            .max_by_key(|s| u64::from(s.width) * u64::from(s.height))
            .map(|s| Thumbnail {
                url: s.url.clone(),
                resolution: (s.width > 0 && s.height > 0)
                    .then(|| Resolution::new(s.width, s.height)),
                id: Some(format!("size-{}", s.key)),
            });
        let license = photo.get("license").and_then(|v| {
            v.as_u64()
                .map(|n| n.to_string())
                .or_else(|| v.as_str().map(str::to_string))
        });
        let extra = serde_json::json!({
            "description": photo
                .get("description")
                .and_then(Value::as_str)
                .map(clean_text)
                .filter(|d| !d.is_empty()),
            "license": license.as_deref().map(license_name),
            "media_type": if page.is_video() { "video" } else { "photo" },
            "original_available": sizes.iter().any(|s| s.key == "o"),
            "original_width": photo.get("oWidth").and_then(Value::as_u64),
            "original_height": photo.get("oHeight").and_then(Value::as_u64),
            "is_public": page.is_public,
            "safety_level": photo.get("safetyLevel").and_then(Value::as_u64),
            "owner_nsid": nsid,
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

/// Nome da licença (tabela do Flickr, a mesma do yt-dlp 2026.11.23).
fn license_name(code: &str) -> String {
    match code {
        "0" => "All Rights Reserved",
        "1" => "Attribution-NonCommercial-ShareAlike",
        "2" => "Attribution-NonCommercial",
        "3" => "Attribution-NonCommercial-NoDerivs",
        "4" => "Attribution",
        "5" => "Attribution-ShareAlike",
        "6" => "Attribution-NoDerivs",
        "7" => "No known copyright restrictions",
        "8" => "United States government work",
        "9" => "Public Domain Dedication (CC0)",
        "10" => "Public Domain Work",
        other => return format!("desconhecida ({})", clean_text(other)),
    }
    .to_string()
}

fn u32_field(v: Option<&Value>) -> u32 {
    v.and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0)
}

/// Procura marcas de DRM na foto (o Flickr real não usa; defesa contra mudança do site).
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
        "A página do Flickr veio sem os dados da foto (o site pode ter mudado)".to_string(),
    )
}

fn not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Foto do Flickr não encontrada (apagada, privada ou endereço errado)".to_string(),
    )
}

fn album_unsupported_error() -> ExtractError {
    ExtractError::UnsupportedUrl(
        "Álbum do Flickr ainda não suportado; use o endereço de uma foto ou vídeo".to_string(),
    )
}

fn anonymous_refused_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "O Flickr exige login para esta foto (privada ou restrita). Use --cookies com um arquivo Netscape de uma conta do Flickr"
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

/// O cabeçalho `Cookie` traz algum cookie além dos que o Flickr grava para qualquer visitante?
fn has_session_cookie(header: &str) -> bool {
    header.split(';').any(|pair| {
        let mut parts = pair.trim().splitn(2, '=');
        let name = parts.next().unwrap_or_default().trim();
        let value = parts.next().unwrap_or_default().trim();
        !name.is_empty() && !value.is_empty() && !ANONYMOUS_COOKIE_NAMES.contains(&name)
    })
}

/// Ida para a página de login do Flickr (`identity.flickr.com/login`, `/signin`, `/login`).
fn is_login_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        let parsed = u.as_url();
        let host = parsed.host_str().map(str::to_ascii_lowercase);
        let path = parsed.path().to_ascii_lowercase();
        match host.as_deref() {
            Some("identity.flickr.com") | Some("login.yahoo.com") => true,
            Some(h) if h == "flickr.com" || h.ends_with(".flickr.com") => {
                path.starts_with("/signin") || path.starts_with("/login")
            }
            _ => false,
        }
    })
}

/// Medido: foto inexistente pedida por `photo.gne` acaba em `/photos///` (página de explorar).
fn is_empty_photo_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| u.as_url().path().starts_with("/photos//"))
}

fn short_link_not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "Link curto do Flickr inválido ou vencido (não leva a nenhuma foto)".to_string(),
    )
}

fn server_error(status: u16) -> ExtractError {
    ExtractError::Core(SavorError::network(
        "FLICKR_SERVER_ERROR",
        format!("O Flickr respondeu com erro de servidor (HTTP {status})"),
    ))
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let wait = retry_after.and_then(sanitize_retry_after);
    let message = match wait {
        Some(w) => format!("O Flickr limitou os pedidos (HTTP 429). Tente de novo depois de {w}"),
        None => "O Flickr limitou os pedidos (HTTP 429). Tente de novo mais tarde".to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("FLICKR_RATE_LIMITED", message))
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

/// `https://live.staticflickr.com/...` ou `https://farmN.staticflickr.com/...` (CDN de imagem).
fn is_flickr_cdn(url: &str) -> bool {
    CanonicalUrl::parse(url).is_ok_and(|u| {
        u.as_url().scheme() == "https"
            && u.as_url().host_str().is_some_and(|h| {
                let h = h.to_ascii_lowercase();
                h == "staticflickr.com" || h.ends_with(".staticflickr.com")
            })
    })
}

/// Extensão da imagem pelo caminho (`.jpg`, `.png`, `.gif`); `None` para o que não for imagem.
fn image_ext(url: &str) -> Option<String> {
    let path = CanonicalUrl::parse(url)
        .ok()?
        .as_url()
        .path()
        .to_ascii_lowercase();
    let ext = path.rsplit_once('.')?.1.to_string();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp").then_some(ext)
}

fn is_photo_id(s: &str) -> bool {
    (1..=20).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit())
}

fn is_short_code(s: &str) -> bool {
    (1..=16).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Apelido ou NSID do dono (`ian_d`, `10922353@N03`, `forestwander-nature-pictures`).
fn is_user(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '@'))
}

fn is_stream_type(s: &str) -> bool {
    (1..=24).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_secret(s: &str) -> bool {
    (1..=32).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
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
