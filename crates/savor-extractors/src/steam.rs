#![deny(unsafe_code)]

//! Extrator da Steam (`store.steampowered.com`, `steamcommunity.com`).
//!
//! **Loja (`/app/<id>`):** lê a página pública do jogo. O carrossel de mídia
//! (`<div class="gamehighlight_desktopcarousel" data-props="...">`) traz o nome do jogo e a lista
//! de trailers, cada um com uma master HLS (`hls_264_master.m3u8`) e dois manifestos DASH
//! (`dash_h264.mpd`, `dash_av1.mpd`) no CDN `video.fastly.steamstatic.com`.
//!
//! **Mídia (medido em 30/11/2026):** sem MP4/WebM direto. A master HLS aponta listas de mídia fMP4
//! de vídeo (até `1920x1080` H.264) e uma lista de áudio AAC separada. As listas HLS usam os
//! MESMOS pedaços do DASH H.264 (`dash_h264/chunk-stream*.m4s`), então o HLS dá o mesmo vídeo e o
//! mesmo áudio do DASH H.264. O DASH AV1 tem a mesma resolução e a mesma taxa; não é usado. O
//! extrator devolve cada lista de MÍDIA como um formato (vídeo sem áudio + áudio) e o Savor junta
//! com o ffmpeg (`MergeVideoAudio`, em `savor-core`).
//!
//! Página com um trailer vira um vídeo; com vários, uma galeria (`MediaKind::Gallery`) com um
//! filho por trailer, na ordem da página (como a playlist do yt-dlp).
//!
//! **Recusas (sem contorno):**
//! - Verificação de idade: medido em 30/11/2026, só jogo de conteúdo adulto pede, e a Steam manda
//!   para `/agecheck/app/<id>` e daí para o login. Não há caminho público sem conta. O Savor NÃO
//!   manda cookie de data de nascimento inventado (o yt-dlp manda) → `AuthenticationRequired`
//!   (código 4).
//! - DRM (lista HLS cifrada com `SAMPLE-AES`/FairPlay/Widevine) → `DrmProtected` (código 5).
//!   Nenhum trailer medido tem DRM.
//! - Transmissão ao vivo (`steamcommunity.com/broadcast/watch/<id>`): vídeo e áudio ao vivo vêm em
//!   listas separadas e o motor ainda não junta os dois ao vivo → `UnsupportedUrl` (código 2), sem
//!   acessar a rede.
//! - Item da comunidade/oficina (`/sharedfiles/filedetails/?id=<id>`): o vídeo, quando há, é do
//!   YouTube (medido). Recusado com código 2 SEM acessar a rede: em 30/11/2026 a comunidade
//!   respondia HTTP 429 a pedidos com `Accept-Encoding` (o cliente HTTP do Savor sempre manda
//!   `identity`) e 200 sem ele; contornar isso não é papel do extrator.
//! - Pacote, bundle, perfil, listas de vídeos/capturas da comunidade → código 2.
//!
//! **Cookies:** com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido da página da loja,
//! nunca para o CDN (`steamstatic.com`), nunca em `MediaFormat.http_headers`. Medido
//! em 30/11/2026: com um `steamLoginSecure` inventado, a loja responde 200 com a página anônima
//! (`data-userinfo` com `"logged_in":false`). Então:
//! - sessão `steamLoginSecure` enviada e `logged_in` diferente de `true` → abriu sem login; o
//!   recurso sai com o aviso `cookies_expired_warning`;
//! - página recusada com cookies (401/403, ida para o login ou para a verificação de idade) → UMA
//!   nova tentativa SEM cookies; se abrir, sai com o aviso; se não, `AuthenticationRequired`
//!   (código 4). No máximo 2 pedidos à página, sem laço.
//!
//! Um `cookies.txt` exportado do navegador de quem já passou pela verificação de idade traz os
//! cookies reais dessa pessoa; o Savor só repassa o que está no arquivo, nunca inventa.

use std::collections::HashSet;

use async_trait::async_trait;
use serde_json::Value;

use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{MediaKind, Protocol, Thumbnail};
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

use crate::facebook::decode_html_entities;

const SUPPORTED_HOSTS: [&str; 3] = [
    "store.steampowered.com",
    "steamcommunity.com",
    "www.steamcommunity.com",
];

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
const HTML_ACCEPT: &str = "text/html,application/xhtml+xml";
const MAX_TITLE_CHARS: usize = 200;
const CAROUSEL_CLASS: &str = "class=\"gamehighlight_desktopcarousel\"";
const SESSION_COOKIE: &str = "steamLoginSecure";

/// Chave em `extra_metadata`: os cookies da Steam não foram aceitos e a página abriu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies da Steam não foram aceitos (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_REJECTED_ERROR_MSG: &str =
    "a Steam pediu login ou verificação de idade mesmo com os cookies (sessão vencida, ou a conta ainda não confirmou a idade neste jogo) e também sem login; exporte de novo o cookies.txt de uma conta da Steam";
const AGE_CHECK_ERROR_MSG: &str =
    "este jogo da Steam tem verificação de idade, e a Steam só libera a página com uma conta conectada; o Savor não preenche data de nascimento inventada. Use --cookies com o cookies.txt de uma conta da Steam";

/// Rotas da Steam reconhecidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SteamUrlType {
    /// Página de um jogo/app na loja (`/app/<id>`, `/agecheck/app/<id>`).
    App(String),
    /// Item da comunidade/oficina (`/sharedfiles/filedetails/?id=<id>`).
    SharedFile(String),
    /// Transmissão ao vivo (`/broadcast/watch/<steamid>`), recusada por enquanto.
    Broadcast(String),
    /// Outra página reconhecida da Steam (pacote, bundle, perfil, listas), recusada por enquanto.
    Other(String),
}

/// Trailer lido do carrossel da página da loja.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamTrailer {
    /// Id do filme na Steam (do caminho do manifesto), ou a posição na página se não houver.
    pub movie_id: String,
    /// Master HLS do trailer (CDN).
    pub hls_master_url: String,
    /// Imagem de capa do trailer, se houver.
    pub poster_url: Option<String>,
}

/// Dados da página da loja usados pelo extrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamStorePage {
    /// Nome do jogo (`appName`).
    pub app_name: Option<String>,
    /// Trailers com master HLS, na ordem da página.
    pub trailers: Vec<SteamTrailer>,
    /// `data-userinfo` diz que há uma conta conectada.
    pub logged_in: bool,
}

/// Extrator da Steam.
#[derive(Debug, Clone)]
pub struct SteamExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for SteamExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl SteamExtractor {
    /// Cria o extrator, devolvendo erro se o descritor for inválido.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("steam")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;
        let descriptor =
            ExtractorDescriptor::new(extractor_id, "Steam Extractor", "1.0.0", supported_hosts);
        Ok(Self { descriptor })
    }

    /// Cria o extrator (descritor vazio se algo der errado, sem pânico).
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Steam Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Analisa se o host pertence à Steam.
    pub fn is_supported_host(host: &str) -> bool {
        SUPPORTED_HOSTS.contains(&host.to_ascii_lowercase().as_str())
    }

    /// Classifica uma URL da Steam.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<SteamUrlType> {
        let parsed = url.as_url();
        let host = parsed.host_str()?.to_ascii_lowercase();
        if !Self::is_supported_host(&host) {
            return None;
        }
        let segments: Vec<String> = parsed
            .path_segments()
            .map(|s| {
                s.filter(|p| !p.is_empty())
                    .map(|p| p.to_ascii_lowercase())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let seg = |i: usize| segments.get(i).map(String::as_str);

        if host == "store.steampowered.com" {
            return match (seg(0), seg(1), seg(2)) {
                (Some("app"), Some(id), _) => valid_numeric_id(id).map(SteamUrlType::App),
                (Some("agecheck"), Some("app"), Some(id)) => {
                    valid_numeric_id(id).map(SteamUrlType::App)
                }
                (
                    Some(
                        kind @ ("sub" | "bundle" | "dlc" | "curator" | "developer" | "publisher"
                        | "franchise"),
                    ),
                    _,
                    _,
                ) => Some(SteamUrlType::Other(kind.to_string())),
                _ => None,
            };
        }

        match (seg(0), seg(1), seg(2)) {
            (Some("sharedfiles" | "workshop"), Some("filedetails"), third) => {
                let from_query = parsed
                    .query_pairs()
                    .find(|(k, _)| k == "id")
                    .and_then(|(_, v)| valid_numeric_id(&v));
                from_query
                    .or_else(|| third.and_then(valid_numeric_id))
                    .map(SteamUrlType::SharedFile)
            }
            (Some("broadcast"), Some("watch"), Some(id)) => {
                valid_numeric_id(id).map(SteamUrlType::Broadcast)
            }
            (Some(kind @ ("app" | "id" | "profiles" | "groups" | "workshop" | "market")), _, _) => {
                Some(SteamUrlType::Other(kind.to_string()))
            }
            _ => None,
        }
    }

    /// Endereço da página da loja de um app.
    pub fn store_url(app_id: &str) -> String {
        format!("https://store.steampowered.com/app/{app_id}/")
    }

    /// Lê o carrossel de trailers e o `data-userinfo` da página da loja. `None` se a página não
    /// tiver o carrossel.
    pub fn parse_store_page(html: &str) -> Option<SteamStorePage> {
        let start = html.find(CAROUSEL_CLASS)?;
        let tag_end = html[start..].find('>').map(|i| start + i)?;
        let tag = &html[start..tag_end];
        let raw = attribute_value(tag, "data-props")?;
        let props: Value = serde_json::from_str(&decode_html_entities(raw)).ok()?;
        if !props.is_object() {
            return None;
        }
        let app_name = props
            .get("appName")
            .and_then(Value::as_str)
            .map(|name| clean_title(&decode_html_entities(name)))
            .filter(|name| !name.is_empty());
        let trailers = props
            .get("trailers")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .enumerate()
                    .filter_map(|(idx, item)| trailer_of(idx, item))
                    .collect()
            })
            .unwrap_or_default();
        Some(SteamStorePage {
            app_name,
            trailers,
            logged_in: page_logged_in(html),
        })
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

    /// Monta o recurso a partir da página da loja (já lida) e, para cada trailer, da master HLS e
    /// de uma lista de mídia de amostra (para DRM). `manifests[i]` corresponde a
    /// `page.trailers[i]`: `(texto da master, texto da amostra)`. Não acessa a rede.
    pub fn parse_store_resource(
        &self,
        app_id: &str,
        page: &SteamStorePage,
        manifests: &[(String, Option<String>)],
    ) -> Result<ResolvedResource, ExtractError> {
        let app_id = valid_numeric_id(app_id).ok_or_else(|| {
            ExtractError::ExtractionFailed("Id de app da Steam inválido".to_string())
        })?;
        if page.trailers.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "Este jogo não tem trailer na página da loja da Steam".to_string(),
            ));
        }
        if manifests.len() != page.trailers.len() {
            return Err(ExtractError::ExtractionFailed(
                "Faltou a lista HLS de algum trailer da Steam".to_string(),
            ));
        }
        let app_name = page
            .app_name
            .clone()
            .unwrap_or_else(|| format!("App da Steam {app_id}"));
        let canonical_url = CanonicalUrl::parse(&Self::store_url(&app_id))
            .map_err(|e| ExtractError::ExtractionFailed(format!("URL do app inválida: {e}")))?;

        let mut items = Vec::with_capacity(page.trailers.len());
        for (trailer, (master_text, sample)) in page.trailers.iter().zip(manifests) {
            if let Some(sample) = sample {
                check_hls_drm(sample)?;
            }
            check_hls_drm(master_text)?;
            let mut formats = hls_formats(&trailer.hls_master_url, master_text)?;
            if formats.is_empty() {
                return Err(ExtractError::ExtractionFailed(format!(
                    "O trailer {} da Steam não tem formato reproduzível",
                    trailer.movie_id
                )));
            }
            sort_best_first(&mut formats);
            items.push((trailer, formats));
        }

        let single = items.len() == 1;
        let mut children = Vec::new();
        for (idx, (trailer, formats)) in items.into_iter().enumerate() {
            let title = if single {
                app_name.clone()
            } else {
                format!("{app_name} [Trailer {}]", idx + 1)
            };
            let mut builder = self
                .base_builder(
                    &format!("{app_id}_{}", trailer.movie_id),
                    &canonical_url,
                    &title,
                    MediaKind::Video,
                )?
                .extra_metadata(serde_json::json!({
                    "app_id": app_id,
                    "app_name": app_name,
                    "movie_id": trailer.movie_id,
                }));
            if let Some(thumb) = trailer.poster_url.as_deref().and_then(thumbnail_of) {
                builder = builder.add_thumbnail(thumb);
            }
            for fmt in formats {
                builder = builder.add_format(fmt);
            }
            children.push(builder);
        }

        if single {
            return children.pop().map_or_else(
                || {
                    Err(ExtractError::ExtractionFailed(
                        "Trailer da Steam sumiu da lista".to_string(),
                    ))
                },
                ResolvedResourceBuilder::build,
            );
        }
        let mut gallery = self
            .base_builder(&app_id, &canonical_url, &app_name, MediaKind::Gallery)?
            .extra_metadata(serde_json::json!({
                "app_id": app_id,
                "app_name": app_name,
                "trailers": children.len(),
            }));
        for child in children {
            gallery = gallery.add_child(child.build()?);
        }
        gallery.build()
    }

    fn base_builder(
        &self,
        content_id: &str,
        canonical_url: &CanonicalUrl,
        title: &str,
        kind: MediaKind,
    ) -> Result<ResolvedResourceBuilder, ExtractError> {
        let platform_id = PlatformId::parse("steam")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let content_id = ContentId::parse(content_id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;
        Ok(ResolvedResourceBuilder::new()
            .identity(platform_id, self.descriptor.id.clone(), content_id)
            .canonical_url(canonical_url.clone())
            .kind(kind)
            .title(title.to_string()))
    }

    async fn get(
        &self,
        ctx: &ExtractContext<'_>,
        url: &str,
        accept: Option<&str>,
        cookie: Option<&str>,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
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

    /// Baixa a página da loja do app. Devolve o HTML e se os cookies não foram aceitos
    /// (aviso de cookie vencido). Ver "Cookies" no doc do módulo: no máximo 2 pedidos, sem laço.
    async fn fetch_page_with_cookies(
        &self,
        ctx: &ExtractContext<'_>,
        app_id: &str,
    ) -> Result<(String, bool), ExtractError> {
        let page_url = Self::store_url(app_id);
        let page_url = page_url.as_str();
        let cookie = ctx
            .cookies
            .cookie_header_for_url(page_url)
            .filter(|c| !c.trim().is_empty());
        match self
            .fetch_page(ctx, page_url, cookie.as_deref(), app_id)
            .await
        {
            Ok(html) => {
                let ignored =
                    cookie.as_deref().is_some_and(has_session_cookie) && !page_logged_in(&html);
                Ok((html, ignored))
            }
            Err(PageError::Other(err)) => Err(err),
            Err(PageError::Refused(err)) if cookie.is_none() => Err(err),
            Err(PageError::Refused(_)) => {
                match self.fetch_page(ctx, page_url, None, app_id).await {
                    Ok(html) => Ok((html, true)),
                    Err(PageError::Other(err)) => Err(err),
                    Err(PageError::Refused(_)) => Err(ExtractError::AuthenticationRequired(
                        COOKIES_REJECTED_ERROR_MSG.to_string(),
                    )),
                }
            }
        }
    }

    /// Um pedido à página, com ou sem cookie.
    async fn fetch_page(
        &self,
        ctx: &ExtractContext<'_>,
        page_url: &str,
        cookie: Option<&str>,
        app_id: &str,
    ) -> Result<String, PageError> {
        let response = self
            .get(ctx, page_url, Some(HTML_ACCEPT), cookie)
            .await
            .map_err(PageError::Other)?;
        match landing_of(&response.final_url) {
            Landing::Login | Landing::AgeCheck => {
                return Err(PageError::Refused(ExtractError::AuthenticationRequired(
                    AGE_CHECK_ERROR_MSG.to_string(),
                )))
            }
            Landing::Elsewhere if response.is_success() => {
                return Err(PageError::Other(not_found_error()));
            }
            Landing::App(found) if response.is_success() && found != app_id => {
                return Err(PageError::Other(not_found_error()));
            }
            _ => {}
        }
        let status = response.status_code;
        let result = match status {
            200..=299 => Ok(String::from_utf8_lossy(&response.body).into_owned()),
            401 | 403 => {
                return Err(PageError::Refused(ExtractError::AuthenticationRequired(
                    format!("A Steam recusou o acesso à página (HTTP {status})"),
                )))
            }
            404 | 410 => Err(not_found_error()),
            429 => Err(rate_limited_error(response.header("retry-after"))),
            500..=599 => Err(ExtractError::Core(SavorError::network(
                "STEAM_SERVER_ERROR",
                format!("A Steam respondeu com erro de servidor (HTTP {status})"),
            ))),
            other => Err(ExtractError::ExtractionFailed(format!(
                "A Steam respondeu HTTP {other} ao pedir a página"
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
                "STEAM_CDN_ERROR",
                format!(
                    "O CDN da Steam respondeu HTTP {} ao pedir a lista HLS do trailer",
                    response.status_code
                ),
            )));
        }
        Ok(String::from_utf8_lossy(&response.body).into_owned())
    }

    async fn resolve_app(
        &self,
        ctx: &ExtractContext<'_>,
        app_id: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        let (html, cookies_ignored) = self.fetch_page_with_cookies(ctx, app_id).await?;
        let page = Self::parse_store_page(&html).ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "A página da loja da Steam veio sem o carrossel de mídia".to_string(),
            )
        })?;
        if page.trailers.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "Este jogo não tem trailer na página da loja da Steam".to_string(),
            ));
        }
        let mut manifests = Vec::with_capacity(page.trailers.len());
        for trailer in &page.trailers {
            let master = self.fetch_cdn_text(ctx, &trailer.hls_master_url).await?;
            let sample = match Self::first_media_playlist_url(&trailer.hls_master_url, &master) {
                Some(url) if url != trailer.hls_master_url => {
                    Some(self.fetch_cdn_text(ctx, &url).await?)
                }
                _ => None,
            };
            manifests.push((master, sample));
        }
        let mut resource = self.parse_store_resource(app_id, &page, &manifests)?;
        if cookies_ignored {
            mark_cookies_expired_warning(&mut resource);
        }
        Ok(resource)
    }
}

#[async_trait]
impl Extractor for SteamExtractor {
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
            Some(SteamUrlType::App(_)) => MatchScore::Exact(100),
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
                "URL da Steam não suportada (ainda não suportado): {}",
                sanitize_url_for_tracing(url.as_str())
            ))
        })?;
        match route {
            SteamUrlType::App(app_id) => self.resolve_app(&ctx, &app_id).await,
            SteamUrlType::SharedFile(_) => Err(ExtractError::UnsupportedUrl(
                "Item da comunidade/oficina da Steam ainda não suportado. Quando tem vídeo, ele é do YouTube: abra a página e baixe o endereço do YouTube. Imagens, capturas de tela e arquivos não são baixados"
                    .to_string(),
            )),
            SteamUrlType::Broadcast(_) => Err(ExtractError::UnsupportedUrl(
                "Transmissão ao vivo da Steam ainda não suportada: o vídeo e o áudio ao vivo vêm em listas separadas e o Savor ainda não junta os dois durante a gravação"
                    .to_string(),
            )),
            SteamUrlType::Other(kind) => Err(ExtractError::UnsupportedUrl(format!(
                "Página da Steam do tipo '{kind}' ainda não suportada; use o endereço de um jogo na loja (store.steampowered.com/app/<id>)"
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
// Página
// ============================================================================

/// Para onde a Steam mandou o pedido no fim dos redirecionamentos.
#[derive(Debug, PartialEq, Eq)]
enum Landing {
    Login,
    AgeCheck,
    App(String),
    Elsewhere,
    Unknown,
}

fn landing_of(final_url: &str) -> Landing {
    let Ok(url) = CanonicalUrl::parse(final_url) else {
        return Landing::Unknown;
    };
    let parsed = url.as_url();
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return Landing::Unknown;
    };
    if !is_steam_page_host(&host) {
        return Landing::Elsewhere;
    }
    let path = parsed.path().to_ascii_lowercase();
    if path.starts_with("/login") {
        return Landing::Login;
    }
    if path.starts_with("/agecheck") {
        return Landing::AgeCheck;
    }
    if host == "store.steampowered.com" {
        let mut segs = path.split('/').filter(|s| !s.is_empty());
        return match (segs.next(), segs.next()) {
            (Some("app"), Some(id)) => Landing::App(id.to_string()),
            _ => Landing::Elsewhere,
        };
    }
    Landing::Unknown
}

/// Hosts das páginas da Steam (inclui o login).
fn is_steam_page_host(host: &str) -> bool {
    SUPPORTED_HOSTS.contains(&host) || host == "login.steampowered.com"
}

/// `data-userinfo` com `"logged_in":true`.
fn page_logged_in(html: &str) -> bool {
    let Some(pos) = html.find("data-userinfo=") else {
        return false;
    };
    let tag = &html[pos..];
    let end = tag.find('>').unwrap_or(tag.len());
    attribute_value(&tag[..end], "data-userinfo")
        .and_then(|raw| serde_json::from_str::<Value>(&decode_html_entities(raw)).ok())
        .and_then(|info| info.get("logged_in").and_then(Value::as_bool))
        .unwrap_or(false)
}

fn trailer_of(idx: usize, item: &Value) -> Option<SteamTrailer> {
    let hls = item
        .get("hlsManifest")
        .and_then(Value::as_str)
        .filter(|u| is_steam_cdn_url(u))?;
    let movie_id = movie_id_from_manifest(hls)
        .or_else(|| {
            item.get("statsURL")
                .and_then(Value::as_str)
                .and_then(|u| u.rsplit('/').next())
                .and_then(valid_numeric_id)
        })
        .unwrap_or_else(|| (idx + 1).to_string());
    let poster_url = ["poster", "thumbnail"]
        .iter()
        .find_map(|k| item.get(*k).and_then(Value::as_str))
        .filter(|u| is_steam_cdn_url(u))
        .map(str::to_string);
    Some(SteamTrailer {
        movie_id,
        hls_master_url: hls.to_string(),
        poster_url,
    })
}

/// `https://video.fastly.steamstatic.com/store_trailers/<app>/<filme>/...` → `<filme>`.
fn movie_id_from_manifest(url: &str) -> Option<String> {
    let parsed = CanonicalUrl::parse(url).ok()?;
    let mut segs = parsed.as_url().path_segments()?;
    if segs.next()? != "store_trailers" {
        return None;
    }
    segs.next()?;
    valid_numeric_id(segs.next()?)
}

/// Endereço `https` num CDN da Steam (`*.steamstatic.com`).
fn is_steam_cdn_url(raw: &str) -> bool {
    CanonicalUrl::parse(raw).is_ok_and(|u| {
        let parsed = u.as_url();
        parsed.scheme() == "https"
            && parsed
                .host_str()
                .is_some_and(|h| h == "steamstatic.com" || h.ends_with(".steamstatic.com"))
    })
}

/// Valor de um atributo HTML entre aspas duplas (sem decodificar entidades).
fn attribute_value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=\"");
    let mut rest = tag;
    while let Some(pos) = rest.find(&needle) {
        let preceded_ok = pos == 0
            || rest[..pos]
                .chars()
                .last()
                .is_some_and(|c| c.is_ascii_whitespace());
        let value_start = pos + needle.len();
        if preceded_ok {
            let value = &rest[value_start..];
            return value.find('"').map(|end| &value[..end]);
        }
        rest = &rest[value_start..];
    }
    None
}

// ============================================================================
// Formatos
// ============================================================================

/// Cada lista de mídia da master vira um formato: vídeo (sem áudio quando a variante aponta um
/// grupo de áudio separado) e áudio.
fn hls_formats(master_url: &str, master_text: &str) -> Result<Vec<MediaFormat>, ExtractError> {
    let master: HlsMasterPlaylist = match parse_hls_playlist(master_text) {
        Ok(HlsPlaylist::Master(m)) => m,
        Ok(HlsPlaylist::Media(_)) | Err(_) => {
            return Err(ExtractError::ExtractionFailed(
                "A lista HLS do trailer da Steam não é uma master válida".to_string(),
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
        let kbps = (bps / 1000).min(99_999) as i32;
        fmt.quality_score = (h as i32).saturating_mul(100_000).saturating_add(kbps);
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
        let safe_group: String = rendition
            .group_id
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        let mut fmt = MediaFormat::new(
            unique_id(format!("hls-audio-{safe_group}"), &mut used),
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
        fmt.quality_label = Some(rendition.name.clone());
        fmt.quality_score = 1;
        formats.push(fmt);
    }
    Ok(formats)
}

/// Vídeo do maior para o menor, depois o áudio.
fn sort_best_first(formats: &mut [MediaFormat]) {
    formats.sort_by_key(|f| {
        (
            u8::from(f.media_kind == MediaKind::Audio),
            std::cmp::Reverse(f.quality_score),
        )
    });
}

/// Recusa lista HLS com DRM (FairPlay/Widevine/PlayReady/`SAMPLE-AES`). AES-128 simples não é
/// DRM (a chave vem num endereço comum).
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
                "Trailer da Steam protegido por DRM (lista HLS cifrada com SAMPLE-AES/FairPlay/Widevine); o Savor não contorna DRM"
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

fn thumbnail_of(raw: &str) -> Option<Thumbnail> {
    if !is_steam_cdn_url(raw) {
        return None;
    }
    Some(Thumbnail {
        url: MediaUrl::parse(raw).ok()?,
        resolution: None,
        id: Some("poster".to_string()),
    })
}

// ============================================================================
// Erros
// ============================================================================

/// Resultado de um pedido à página.
enum PageError {
    /// Recusa que pode vir de cookie vencido (401/403, ida para o login ou para a verificação de
    /// idade).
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

/// O cabeçalho `Cookie` traz a sessão da Steam (`steamLoginSecure` com valor).
fn has_session_cookie(header: &str) -> bool {
    header
        .split(';')
        .filter_map(|pair| pair.split_once('='))
        .any(|(name, value)| name.trim() == SESSION_COOKIE && !value.trim().is_empty())
}

fn not_found_error() -> ExtractError {
    ExtractError::ExtractionFailed(
        "App da Steam não encontrado (a loja mandou para outra página)".to_string(),
    )
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let message = match retry_after.and_then(sanitize_retry_after) {
        Some(w) => format!("A Steam limitou os pedidos (HTTP 429). Tente de novo depois de {w}"),
        None => "A Steam limitou os pedidos (HTTP 429). Tente de novo mais tarde".to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("STEAM_RATE_LIMITED", message))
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

fn valid_numeric_id(raw: &str) -> Option<String> {
    let id = raw.trim();
    ((1..=20).contains(&id.len()) && id.chars().all(|c| c.is_ascii_digit())).then(|| id.to_string())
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
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|candidate| used.insert(candidate.clone()))
        .unwrap_or(base)
}
