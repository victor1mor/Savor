#![deny(unsafe_code)]

//! Extrator nativo para o Facebook (`facebook.com`, `fb.watch`, `fb.com`).
//!
//! Suporta vídeos públicos do Facebook Watch, `/<página>/videos/<id>`, `video.php?v=<id>`,
//! Reels (`/reel/<id>` via `watch/?v=<id>&_rdr`), posts públicos com vídeo único ou
//! múltiplos vídeos (`MediaKind::Gallery` com filhos) e links curtos (`fb.watch`,
//! `/share/v/`, `/share/r/`).
//!
//! Aceita cookies Netscape escopados (`ctx.cookies`) exclusivamente no pedido da página do
//! Facebook (nunca no CDN `fbcdn.net`, em `MediaFormat.http_headers`, no `DownloadPlan` ou
//! no SQLite). Se cookies de sessão (`c_user`/`xs`) forem recusados (`/login`, `/checkpoint`
//! ou muro de login), realiza uma única nova tentativa sem cookies e sinaliza
//! `COOKIES_EXPIRED_WARNING_KEY` quando o conteúdo abrir anonimamente.
//!
//! Extrai metadados e fluxos a partir dos blocos `<script ... data-sjs>` (`ScheduledServerJS`
//! / `RelayPrefetchedStreamCache`) presentes no HTML, com suporte a DASH (MPD via
//! `savor_media::dash::parser::parse_mpd`, inclusive VP9 1080p + AAC para merge automático
//! com FFmpeg) e variantes progressivas SD/HD.
//!
//! Perfis/páginas, grupos, eventos, watchparty, anúncios (`ads/library`), transmissões ao
//! vivo, stories e fotos recusam explicitamente com `ExtractError::UnsupportedUrl`.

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

/// User-Agent de navegador usado **exclusivamente** na requisição da página HTML do Facebook.
///
/// Decisão explícita do dono do projeto: com `"Savor/1.0"` na página, o Facebook entrega no
/// máximo 720p; com este User-Agent de Chrome 157, entrega o manifesto DASH em 1080p (VP9).
/// O download direto dos segmentos de mídia (`fbcdn.net`) continua usando `"Savor/1.0"`.
pub const FACEBOOK_PAGE_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36";

const PAGE_ACCEPT_HEADER: &str = "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8";
const PAGE_ACCEPT_LANGUAGE: &str = "en-US,en;q=0.5";
const MAX_TITLE_CHARS: usize = 200;

/// Chave em `extra_metadata` indicando que os cookies de sessão do Facebook venceram e o download seguiu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do Facebook não valem mais (sessão vencida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "os cookies do Facebook não valem mais (sessão vencida); exporte de novo";

const SUPPORTED_HOSTS: [&str; 7] = [
    "facebook.com",
    "www.facebook.com",
    "m.facebook.com",
    "mbasic.facebook.com",
    "web.facebook.com",
    "fb.watch",
    "fb.com",
];

/// Classificação dos tipos de URL reconhecidos pela plataforma Facebook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FacebookUrlType {
    /// Facebook Watch (ex: `/watch/?v=10155529876156509`).
    Watch(String),
    /// Vídeo em rota de usuário/página ou legado `video.php` (ex: `/cnn/videos/10155529876156509/`).
    Video(Option<String>, String),
    /// Facebook Reel (ex: `/reel/1195289147628387`).
    Reel(String),
    /// Publicação / Post (ex: `/meta/posts/123456789` ou `/permalink.php?story_fbid=...`).
    Post(Option<String>, String),
    /// Link curto (`fb.watch/<id>`, `/share/v/<id>`, `/share/r/<id>`).
    ShortLink(String),
    /// Foto individual (`/photo.php?fbid=...` ou `/<user>/photos/...`).
    Photo(Option<String>, String),
    /// Transmissão ao vivo (`/watch/live/?v=...` ou `/live/...`).
    Live(String),
    /// Story (`/stories/<user>/<id>`).
    Story(String, String),
    /// Grupo (`/groups/...`).
    Group(String),
    /// Evento (`/events/...`).
    Event(String),
    /// Watch Party (`/watchparty/...`).
    WatchParty(String),
    /// Biblioteca de anúncios (`/ads/library/...`).
    AdsLibrary(String),
    /// Página de criador ou perfil público (`/<username>`).
    PageProfile(String),
}

/// Extrator nativo do Facebook.
#[derive(Debug, Clone)]
pub struct FacebookExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for FacebookExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl FacebookExtractor {
    /// Cria uma nova instância do `FacebookExtractor` validando identificadores e hosts.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("facebook")?;
        let supported_hosts = SUPPORTED_HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<Vec<_>>>()?;

        let descriptor =
            ExtractorDescriptor::new(extractor_id, "Facebook Extractor", "1.0.0", supported_hosts);

        Ok(Self { descriptor })
    }

    /// Cria uma nova instância do `FacebookExtractor`.
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Facebook Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Classifica uma URL do Facebook em sua rota correspondente.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<FacebookUrlType> {
        let url_str = url.as_str();
        let host = extract_host(url_str)?;
        if !is_facebook_host(host) {
            return None;
        }

        let without_fragment = url_str.split('#').next().unwrap_or(url_str);
        let (without_query, query_str) = match without_fragment.split_once('?') {
            Some((p, q)) => (p, q),
            None => (without_fragment, ""),
        };
        let after_scheme = without_query.split("://").nth(1).unwrap_or(without_query);
        let segments: Vec<&str> = after_scheme
            .split('/')
            .skip(1)
            .filter(|s| !s.is_empty())
            .collect();

        // 1. Link curto fb.watch/<id>
        if host.eq_ignore_ascii_case("fb.watch") {
            let code = segments.first().copied()?.trim_matches('/');
            if !code.is_empty() {
                return Some(FacebookUrlType::ShortLink(code.to_string()));
            }
            return None;
        }

        if segments.is_empty() {
            return None;
        }

        let first = segments[0];

        // 2. Rotas .php legadas
        if first.eq_ignore_ascii_case("video.php") {
            if let Some(vid) = extract_query_param(query_str, "v") {
                if is_valid_numeric_id(&vid) {
                    return Some(FacebookUrlType::Video(None, vid));
                }
            }
            if let Some(pid) = extract_query_param(query_str, "story_fbid") {
                if is_valid_post_id(&pid) {
                    let uid = extract_query_param(query_str, "id");
                    return Some(FacebookUrlType::Post(uid, pid));
                }
            }
            return None;
        }

        if first.eq_ignore_ascii_case("photo.php") || first.eq_ignore_ascii_case("photo") {
            if let Some(fbid) = extract_query_param(query_str, "fbid") {
                if is_valid_numeric_id(&fbid) {
                    return Some(FacebookUrlType::Photo(None, fbid));
                }
            }
            return Some(FacebookUrlType::Photo(None, "unknown".to_string()));
        }

        if first.eq_ignore_ascii_case("permalink.php") {
            if let Some(pid) = extract_query_param(query_str, "story_fbid") {
                if is_valid_post_id(&pid) {
                    let uid = extract_query_param(query_str, "id");
                    return Some(FacebookUrlType::Post(uid, pid));
                }
            }
            return None;
        }

        // 3. /watch/?v=... ou /watch/live/?v=...
        if first.eq_ignore_ascii_case("watch") {
            if let Some(&sub) = segments.get(1) {
                if sub.eq_ignore_ascii_case("live") {
                    let vid = extract_query_param(query_str, "v").unwrap_or_default();
                    return Some(FacebookUrlType::Live(vid));
                }
            }
            if let Some(vid) = extract_query_param(query_str, "v") {
                if is_valid_numeric_id(&vid) {
                    return Some(FacebookUrlType::Watch(vid));
                }
            }
            return None;
        }

        // 4. /reel/<id> ou /reels/<id>
        if first.eq_ignore_ascii_case("reel") || first.eq_ignore_ascii_case("reels") {
            if let Some(&rid) = segments.get(1) {
                let cleaned = rid.trim_matches('/');
                if is_valid_numeric_id(cleaned) {
                    return Some(FacebookUrlType::Reel(cleaned.to_string()));
                }
            }
            return None;
        }

        // 5. /share/v/<id>, /share/r/<id>, /share/p/<id>, /share/<id>
        if first.eq_ignore_ascii_case("share") {
            if let Some(&second) = segments.get(1) {
                if (second.eq_ignore_ascii_case("v")
                    || second.eq_ignore_ascii_case("r")
                    || second.eq_ignore_ascii_case("p"))
                    && segments.get(2).is_some()
                {
                    let sid = segments[2].trim_matches('/');
                    if !sid.is_empty() {
                        return Some(FacebookUrlType::ShortLink(sid.to_string()));
                    }
                } else if segments.len() == 2 {
                    let sid = second.trim_matches('/');
                    if !sid.is_empty() {
                        return Some(FacebookUrlType::ShortLink(sid.to_string()));
                    }
                }
            }
            return None;
        }

        // 6. /live/<id>
        if first.eq_ignore_ascii_case("live") {
            let lid = segments.get(1).copied().unwrap_or("").trim_matches('/');
            return Some(FacebookUrlType::Live(lid.to_string()));
        }

        // 7. /stories/<user>/<story_id>
        if first.eq_ignore_ascii_case("stories") {
            let uid = segments.get(1).copied().unwrap_or("unknown");
            let sid = segments.get(2).copied().unwrap_or("unknown");
            return Some(FacebookUrlType::Story(uid.to_string(), sid.to_string()));
        }

        // 8. Rotas explicitamente recusadas: /groups, /events, /watchparty, /ads/library
        if first.eq_ignore_ascii_case("groups") {
            let gid = segments.get(1).copied().unwrap_or("").to_string();
            return Some(FacebookUrlType::Group(gid));
        }
        if first.eq_ignore_ascii_case("events") {
            let eid = segments.get(1).copied().unwrap_or("").to_string();
            return Some(FacebookUrlType::Event(eid));
        }
        if first.eq_ignore_ascii_case("watchparty") {
            let wid = segments.get(1).copied().unwrap_or("").to_string();
            return Some(FacebookUrlType::WatchParty(wid));
        }
        if first.eq_ignore_ascii_case("ads")
            && segments
                .get(1)
                .is_some_and(|s| s.eq_ignore_ascii_case("library"))
        {
            let aid = extract_query_param(query_str, "id").unwrap_or_default();
            return Some(FacebookUrlType::AdsLibrary(aid));
        }

        // 9. Rotas de usuário/página: /<page>/videos/..., /<page>/posts/..., /<page>/photos/...
        if !is_reserved_system_route(first) {
            if segments.len() >= 3 {
                let sub = segments[1];
                if sub.eq_ignore_ascii_case("videos") {
                    if segments[2].eq_ignore_ascii_case("live") {
                        let lid = segments.get(3).copied().unwrap_or("").to_string();
                        return Some(FacebookUrlType::Live(lid));
                    }
                    // Suporta /<page>/videos/<id> e /<page>/videos/<slug>/<id>
                    let vid = if segments.len() >= 4 && is_valid_numeric_id(segments[3]) {
                        segments[3]
                    } else {
                        segments[2]
                    };
                    if is_valid_numeric_id(vid) {
                        return Some(FacebookUrlType::Video(
                            Some(first.to_string()),
                            vid.to_string(),
                        ));
                    }
                }
                if sub.eq_ignore_ascii_case("posts") {
                    let pid = if segments.len() >= 4 && is_valid_post_id(segments[3]) {
                        segments[3]
                    } else {
                        segments[2]
                    };
                    if is_valid_post_id(pid) {
                        return Some(FacebookUrlType::Post(
                            Some(first.to_string()),
                            pid.to_string(),
                        ));
                    }
                }
                if sub.eq_ignore_ascii_case("photos") {
                    let fid = segments
                        .iter()
                        .rev()
                        .find(|s| is_valid_numeric_id(s))
                        .copied()
                        .unwrap_or("unknown");
                    return Some(FacebookUrlType::Photo(
                        Some(first.to_string()),
                        fid.to_string(),
                    ));
                }
            }

            if segments.len() == 1 {
                return Some(FacebookUrlType::PageProfile(first.to_string()));
            }
        }

        None
    }

    /// Interpreta uma fixture JSON capturada do Facebook (envelope `{ "og_title": ..., "blocks": [...] }`
    /// ou objeto JSON único com payload `RelayPrefetchedStreamCache` / HTML sintético).
    pub fn parse_fixture_envelope(
        &self,
        json: &Value,
        canonical_url: &CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        if let Some(html) = json.get("html").and_then(|v| v.as_str()) {
            return self.parse_page_html(html, canonical_url, None);
        }

        let og_title = json.get("og_title").and_then(|v| v.as_str());
        let blocks: Vec<Value> = if let Some(arr) = json.get("blocks").and_then(|v| v.as_array()) {
            arr.clone()
        } else {
            vec![json.clone()]
        };

        let target_video_id = target_video_id_for_url(canonical_url);
        let is_post_route = matches!(
            Self::parse_url_type(canonical_url),
            Some(FacebookUrlType::Post(_, _))
        );

        self.parse_sjs_values(
            &blocks,
            canonical_url,
            og_title,
            target_video_id.as_deref(),
            is_post_route,
        )
    }

    /// Interpreta uma página HTML real do Facebook, extraindo os blocos `<script ... data-sjs>`
    /// e verificando erros de login, restrição de idade, intersticiais e DRM.
    pub fn parse_page_html(
        &self,
        html: &str,
        canonical_url: &CanonicalUrl,
        target_video_id: Option<&str>,
    ) -> Result<ResolvedResource, ExtractError> {
        self.parse_page_html_internal(html, canonical_url, target_video_id)
            .map_err(|failure| match failure {
                PageParseFailure::LoginWall => ExtractError::AuthenticationRequired(
                    "Este conteúdo do Facebook exige login para visualização".to_string(),
                ),
                PageParseFailure::Other(err) => err,
            })
    }

    fn parse_page_html_internal(
        &self,
        html: &str,
        canonical_url: &CanonicalUrl,
        target_video_id: Option<&str>,
    ) -> Result<ResolvedResource, PageParseFailure> {
        // 1. Intersticial explícito do Facebook (conteúdo indisponível/removido/bloqueado)
        if let Some(interstitial) = extract_interstitial_content(html) {
            return Err(PageParseFailure::Other(ExtractError::ExtractionFailed(
                format!("Facebook informou indisponibilidade: {interstitial}"),
            )));
        }

        let og_title = extract_og_title(html);
        let target_id = target_video_id
            .map(str::to_string)
            .or_else(|| target_video_id_for_url(canonical_url));
        let is_post_route = matches!(
            Self::parse_url_type(canonical_url),
            Some(FacebookUrlType::Post(_, _))
        );

        let sjs_blocks = extract_sjs_json_blocks(html);
        if !sjs_blocks.is_empty() {
            match self.parse_sjs_values(
                &sjs_blocks,
                canonical_url,
                og_title.as_deref(),
                target_id.as_deref(),
                is_post_route,
            ) {
                Ok(res) => return Ok(res),
                Err(err @ ExtractError::AuthenticationRequired(_))
                | Err(err @ ExtractError::DrmProtected(_))
                | Err(err @ ExtractError::UnsupportedUrl(_)) => {
                    return Err(PageParseFailure::Other(err));
                }
                Err(err) => {
                    if has_login_wall_markers(html) {
                        return Err(PageParseFailure::LoginWall);
                    }
                    return Err(PageParseFailure::Other(err));
                }
            }
        }

        if has_login_wall_markers(html) {
            return Err(PageParseFailure::LoginWall);
        }

        Err(PageParseFailure::Other(ExtractError::ExtractionFailed(
            "Nenhum vídeo encontrado nesta página do Facebook".to_string(),
        )))
    }

    fn parse_sjs_values(
        &self,
        blocks: &[Value],
        canonical_url: &CanonicalUrl,
        og_title: Option<&str>,
        target_video_id: Option<&str>,
        is_post_route: bool,
    ) -> Result<ResolvedResource, ExtractError> {
        let mut data_nodes = Vec::new();
        for block in blocks {
            collect_relay_data_nodes(block, false, &mut data_nodes);
        }
        if data_nodes.is_empty() {
            for block in blocks {
                collect_any_bbox_data_nodes(block, &mut data_nodes);
            }
        }

        let mut merged_videos: BTreeMap<String, ExtractedVideo> = BTreeMap::new();
        let mut video_order: Vec<String> = Vec::new();
        let mut age_gated_detected = false;
        let mut live_detected = false;

        for data in data_nodes {
            if data.get("is_age_gated").and_then(|v| v.as_bool()) == Some(true) {
                age_gated_detected = true;
            }
            let candidates = collect_video_candidates_from_data(data);
            for cand in candidates {
                if cand.is_age_gated {
                    age_gated_detected = true;
                }
                if cand.is_live {
                    live_detected = true;
                }
                let key = cand.id.clone();
                if let Some(existing) = merged_videos.get_mut(&key) {
                    existing.merge_from(cand);
                } else {
                    video_order.push(key.clone());
                    merged_videos.insert(key, cand);
                }
            }
        }

        // Caso haja um ID alvo na URL, selecionamos exclusivamente ele
        if let Some(target_id) = target_video_id {
            if let Some(target) = merged_videos.remove(target_id) {
                return self.build_video_resource(target, canonical_url, og_title);
            }
        }

        if age_gated_detected && merged_videos.is_empty() {
            return Err(ExtractError::AuthenticationRequired(
                "Este vídeo do Facebook possui restrição de idade e exige login".to_string(),
            ));
        }

        let mut playable_videos: Vec<ExtractedVideo> = Vec::new();
        let mut first_drm_error: Option<ExtractError> = None;
        let mut any_age_gated = age_gated_detected;
        let mut any_live = live_detected;

        for key in video_order {
            if let Some(video) = merged_videos.remove(&key) {
                if video.is_age_gated {
                    any_age_gated = true;
                }
                if video.is_live {
                    any_live = true;
                }
                if video.has_media_fields() {
                    match self.build_video_resource(video, canonical_url, og_title) {
                        Ok(res) => playable_videos.push(ExtractedVideo::from_resolved(res)),
                        Err(err @ ExtractError::DrmProtected(_)) => {
                            if first_drm_error.is_none() {
                                first_drm_error = Some(err);
                            }
                        }
                        Err(err @ ExtractError::AuthenticationRequired(_)) => return Err(err),
                        Err(err @ ExtractError::UnsupportedUrl(_)) => return Err(err),
                        Err(_) => {}
                    }
                }
            }
        }

        if let Some(drm_err) = first_drm_error {
            if playable_videos.is_empty() {
                return Err(drm_err);
            }
        }

        if playable_videos.is_empty() {
            if any_age_gated {
                return Err(ExtractError::AuthenticationRequired(
                    "Este vídeo do Facebook possui restrição de idade e exige login".to_string(),
                ));
            }
            if any_live {
                return Err(ExtractError::UnsupportedUrl(
                    "Extração de transmissão ao vivo do Facebook ainda não suportado".to_string(),
                ));
            }
            return Err(ExtractError::ExtractionFailed(
                "Nenhum vídeo encontrado nesta página do Facebook".to_string(),
            ));
        }

        if playable_videos.len() == 1 || !is_post_route {
            // Para URLs não-post sem target_id exato, devolve o primeiro vídeo principal
            let chosen = playable_videos
                .into_iter()
                .next()
                .and_then(|v| v.resolved)
                .ok_or_else(|| {
                    ExtractError::ExtractionFailed(
                        "Nenhum vídeo encontrado nesta página do Facebook".to_string(),
                    )
                })?;
            return Ok(chosen);
        }

        // Post com múltiplos vídeos -> MediaKind::Gallery (padrão do carrossel do Instagram)
        self.build_multi_video_gallery(playable_videos, canonical_url, og_title)
    }

    fn build_video_resource(
        &self,
        video: ExtractedVideo,
        canonical_url: &CanonicalUrl,
        og_title: Option<&str>,
    ) -> Result<ResolvedResource, ExtractError> {
        if video.is_age_gated {
            return Err(ExtractError::AuthenticationRequired(
                "Este vídeo do Facebook possui restrição de idade e exige login".to_string(),
            ));
        }
        if video.is_live {
            return Err(ExtractError::UnsupportedUrl(
                "Extração de transmissão ao vivo do Facebook ainda não suportado".to_string(),
            ));
        }
        if video.is_drm_protected {
            return Err(ExtractError::DrmProtected(
                "Vídeo do Facebook protegido por DRM. Bypass não suportado.".to_string(),
            ));
        }

        let formats = extract_all_video_formats(&video)?;
        if formats.is_empty() {
            return Err(ExtractError::ExtractionFailed(
                "Nenhum formato reproduzível encontrado para este vídeo do Facebook".to_string(),
            ));
        }

        let platform_id = PlatformId::parse("facebook")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let extractor_id = self.descriptor.id.clone();
        let content_id = ContentId::parse(&video.id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;

        let title = resolve_clean_title(
            video.title.as_deref(),
            video.name.as_deref(),
            video.message.as_deref(),
            og_title,
            &video.id,
        );

        let item_canonical = if canonical_url.as_str().contains(&video.id) {
            canonical_url.clone()
        } else {
            CanonicalUrl::parse(&format!("https://www.facebook.com/watch/?v={}", video.id))
                .unwrap_or_else(|_| canonical_url.clone())
        };

        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, extractor_id, content_id)
            .canonical_url(item_canonical)
            .kind(MediaKind::Video)
            .title(title);

        if let Some(duration_ms) = video.playable_duration_in_ms {
            let secs = (duration_ms as f64) / 1000.0;
            builder = builder.extra_metadata(serde_json::json!({ "duration": secs }));
        }

        if let Some(owner_name) = video.owner_name.as_deref().filter(|s| !s.is_empty()) {
            let creator_url = video
                .owner_url
                .as_deref()
                .and_then(|u| CanonicalUrl::parse(u).ok());
            builder = builder.creator(CreatorInfo {
                name: decode_html_entities(owner_name),
                id: video.owner_id.clone(),
                url: creator_url,
            });
        }

        if let Some(thumb_url) = video.thumbnail_url.as_deref() {
            if let Ok(m_url) = MediaUrl::parse(thumb_url) {
                builder = builder.add_thumbnail(Thumbnail {
                    url: m_url,
                    resolution: video.thumbnail_res,
                    id: Some("thumbnail".to_string()),
                });
            }
        }

        for fmt in formats {
            builder = builder.add_format(fmt);
        }

        builder.build()
    }

    fn build_multi_video_gallery(
        &self,
        items: Vec<ExtractedVideo>,
        canonical_url: &CanonicalUrl,
        og_title: Option<&str>,
    ) -> Result<ResolvedResource, ExtractError> {
        let platform_id = PlatformId::parse("facebook")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let extractor_id = self.descriptor.id.clone();

        let post_id = match Self::parse_url_type(canonical_url) {
            Some(FacebookUrlType::Post(_, pid)) => pid,
            _ => items
                .first()
                .and_then(|i| i.resolved.as_ref())
                .map(|r| r.identity.content_id.as_str().to_string())
                .unwrap_or_else(|| "post".to_string()),
        };

        let content_id = ContentId::parse(&post_id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;

        let title = resolve_clean_title(None, None, None, og_title, &post_id);

        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, extractor_id, content_id)
            .canonical_url(canonical_url.clone())
            .kind(MediaKind::Gallery)
            .title(title);

        for item in items {
            if let Some(child) = item.resolved {
                if let Some(first_thumb) = child.thumbnails.first() {
                    builder = builder.add_thumbnail(first_thumb.clone());
                }
                builder = builder.add_child(child);
            }
        }

        builder.build()
    }

    async fn fetch_and_resolve(
        &self,
        ctx: &ExtractContext<'_>,
        fetch_url: &str,
        canonical_url: &CanonicalUrl,
        target_video_id: Option<&str>,
        allow_short_redirect_hop: bool,
    ) -> Result<ResolvedResource, ExtractError> {
        let attempt = move |send_cookies: bool| {
            self.fetch_with_reel_hop(
                ctx,
                fetch_url,
                canonical_url,
                target_video_id,
                allow_short_redirect_hop,
                send_cookies,
            )
        };
        match attempt(true).await {
            Ok(res) => Ok(res),
            Err(FetchAttemptError::Other(err)) => Err(err),
            // Sessão recusada (na página ou no salto do reel): UMA nova tentativa sem cookies,
            // refazendo o mesmo caminho (inclusive o salto `/watch/?v=<id>&_rdr` do link curto).
            // Sem laço: no máximo 2 pedidos de página por tentativa, 4 no total.
            Err(FetchAttemptError::SessionRejected) => match attempt(false).await {
                Ok(mut res) => {
                    mark_cookies_expired_warning(&mut res);
                    Ok(res)
                }
                Err(FetchAttemptError::Other(err @ ExtractError::DrmProtected(_))) => Err(err),
                Err(_) => Err(cookies_expired_auth_error()),
            },
        }
    }

    /// Busca a página e, se um link curto cair em `/reel/<id>` sem o vídeo, faz o salto único
    /// para `/watch/?v=<id>&_rdr`. Os dois pedidos usam a mesma decisão sobre cookies.
    async fn fetch_with_reel_hop(
        &self,
        ctx: &ExtractContext<'_>,
        fetch_url: &str,
        canonical_url: &CanonicalUrl,
        target_video_id: Option<&str>,
        allow_short_redirect_hop: bool,
        send_cookies: bool,
    ) -> Result<ResolvedResource, FetchAttemptError> {
        let first = self
            .fetch_page_once(
                ctx,
                fetch_url,
                canonical_url,
                target_video_id,
                allow_short_redirect_hop,
                send_cookies,
            )
            .await?;
        let (rdr_url, final_canonical, rid) = match first {
            FetchPageOutcome::Resolved(res) => return Ok(*res),
            FetchPageOutcome::NeedsReelHop {
                rdr_url,
                final_canonical,
                rid,
            } => (rdr_url, final_canonical, rid),
        };
        match self
            .fetch_page_once(
                ctx,
                &rdr_url,
                &final_canonical,
                Some(&rid),
                false,
                send_cookies,
            )
            .await?
        {
            FetchPageOutcome::Resolved(res) => Ok(*res),
            FetchPageOutcome::NeedsReelHop { .. } => {
                Err(FetchAttemptError::Other(ExtractError::ExtractionFailed(
                    "Nenhum vídeo encontrado nesta página do Facebook".to_string(),
                )))
            }
        }
    }

    async fn fetch_page_once(
        &self,
        ctx: &ExtractContext<'_>,
        fetch_url: &str,
        canonical_url: &CanonicalUrl,
        target_video_id: Option<&str>,
        allow_short_redirect_hop: bool,
        send_cookies: bool,
    ) -> Result<FetchPageOutcome, FetchAttemptError> {
        let mut req = ExtractorHttpRequest::get(fetch_url)
            .with_header("user-agent", FACEBOOK_PAGE_USER_AGENT)
            .with_header("accept", PAGE_ACCEPT_HEADER)
            .with_header("accept-language", PAGE_ACCEPT_LANGUAGE);

        let mut sent_session_cookies = false;
        if send_cookies && is_facebook_page_cookie_scope_url(fetch_url) {
            if let Some(cookie_header) = ctx.cookies.cookie_header_for_url(fetch_url) {
                let trimmed = cookie_header.trim();
                if !trimmed.is_empty() {
                    sent_session_cookies = has_facebook_session_cookie(trimmed);
                    req = req.with_header("cookie", trimmed);
                }
            }
        }
        if let Some(timeout) = ctx.timeout {
            req = req.with_timeout(timeout);
        }

        let resp = match ctx.http.get(req).await {
            Ok(resp) => resp,
            Err(err) => {
                if sent_session_cookies && is_redirect_limit_error(&err) {
                    return Err(FetchAttemptError::SessionRejected);
                }
                return Err(FetchAttemptError::Other(err));
            }
        };

        if resp.status_code == 429 {
            return Err(FetchAttemptError::Other(rate_limited_error(
                resp.header("retry-after"),
            )));
        }
        if resp.status_code == 404 {
            return Err(FetchAttemptError::Other(ExtractError::ExtractionFailed(
                "Vídeo ou publicação não encontrado no Facebook (HTTP 404)".to_string(),
            )));
        }
        if (500..=599).contains(&resp.status_code) {
            return Err(FetchAttemptError::Other(ExtractError::Core(
                SavorError::network(
                    "FACEBOOK_SERVER_ERROR",
                    format!(
                        "Erro no servidor do Facebook (HTTP {}) ao consultar página",
                        resp.status_code
                    ),
                ),
            )));
        }

        let final_url = if (300..400).contains(&resp.status_code) {
            resp.header("location")
                .map(str::to_string)
                .unwrap_or_else(|| resp.final_url.clone())
        } else {
            resp.final_url.clone()
        };

        if is_login_url(&final_url) {
            if sent_session_cookies {
                return Err(FetchAttemptError::SessionRejected);
            }
            let detail = if is_checkpoint_url(&final_url) {
                "Este conteúdo do Facebook exige login ou verificação (redirecionado para /checkpoint)"
            } else {
                "Este conteúdo do Facebook exige login (redirecionado para /login)"
            };
            return Err(FetchAttemptError::Other(
                ExtractError::AuthenticationRequired(detail.to_string()),
            ));
        }

        if let Some(final_host) = extract_host(&final_url) {
            if !is_facebook_host(final_host) {
                let sanitized = sanitize_url_for_tracing(&final_url);
                return Err(FetchAttemptError::Other(ExtractError::UnsupportedUrl(
                    format!(
                        "Link curto do Facebook redirecionou para destino externo não suportado: {sanitized}"
                    ),
                )));
            }
        }

        if !resp.is_success() && !(300..400).contains(&resp.status_code) {
            return Err(FetchAttemptError::Other(ExtractError::ExtractionFailed(
                format!(
                    "Facebook respondeu HTTP {} ao acessar a página",
                    resp.status_code
                ),
            )));
        }

        let final_canonical =
            CanonicalUrl::parse(&final_url).unwrap_or_else(|_| canonical_url.clone());

        if let Some(route) = Self::parse_url_type(&final_canonical) {
            if let Some(unsupported_msg) = unsupported_route_message(&route) {
                return Err(FetchAttemptError::Other(ExtractError::UnsupportedUrl(
                    unsupported_msg,
                )));
            }
            if allow_short_redirect_hop {
                if let FacebookUrlType::Reel(rid) = route {
                    // Se o link curto caiu em /reel/<id> e o body atual ainda não trouxe
                    // ou veio de 3xx, buscamos via /watch/?v=<id>&_rdr.
                    if (300..400).contains(&resp.status_code)
                        || resp.body.is_empty()
                        || !String::from_utf8_lossy(&resp.body).contains(&rid)
                    {
                        let rdr_url = format!("https://www.facebook.com/watch/?v={rid}&_rdr");
                        return Ok(FetchPageOutcome::NeedsReelHop {
                            rdr_url,
                            final_canonical,
                            rid,
                        });
                    }
                }
            }
        }

        let html = String::from_utf8_lossy(&resp.body);
        let derived_target = target_video_id
            .map(str::to_string)
            .or_else(|| target_video_id_for_url(&final_canonical));

        match self.parse_page_html_internal(&html, &final_canonical, derived_target.as_deref()) {
            Ok(res) => Ok(FetchPageOutcome::Resolved(Box::new(res))),
            Err(PageParseFailure::LoginWall) => {
                if sent_session_cookies {
                    Err(FetchAttemptError::SessionRejected)
                } else {
                    Err(FetchAttemptError::Other(
                        ExtractError::AuthenticationRequired(
                            "Este conteúdo do Facebook exige login para visualização".to_string(),
                        ),
                    ))
                }
            }
            Err(PageParseFailure::Other(err)) => Err(FetchAttemptError::Other(err)),
        }
    }
}

enum PageParseFailure {
    LoginWall,
    Other(ExtractError),
}

enum FetchPageOutcome {
    Resolved(Box<ResolvedResource>),
    NeedsReelHop {
        rdr_url: String,
        final_canonical: CanonicalUrl,
        rid: String,
    },
}

enum FetchAttemptError {
    SessionRejected,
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

fn cookies_expired_auth_error() -> ExtractError {
    ExtractError::AuthenticationRequired(COOKIES_EXPIRED_ERROR_MSG.to_string())
}

fn is_redirect_limit_error(err: &ExtractError) -> bool {
    matches!(err, ExtractError::Core(core) if core.code.as_str() == "REDIRECT_LIMIT")
}

fn is_facebook_page_cookie_scope_url(url_str: &str) -> bool {
    extract_host(url_str).is_some_and(is_facebook_host)
}

fn has_facebook_session_cookie(cookie_header: &str) -> bool {
    cookie_header.split(';').any(|raw_pair| {
        raw_pair.trim().split_once('=').is_some_and(|(name, val)| {
            let trimmed_name = name.trim();
            (trimmed_name.eq_ignore_ascii_case("c_user") || trimmed_name.eq_ignore_ascii_case("xs"))
                && !val.trim().is_empty()
        })
    })
}

#[async_trait]
impl Extractor for FacebookExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let Some(host) = extract_host(url.as_str()) else {
            return MatchScore::None;
        };
        if !is_facebook_host(host) {
            return MatchScore::None;
        }

        match Self::parse_url_type(url) {
            Some(FacebookUrlType::PageProfile(_)) => MatchScore::High(90),
            Some(_) => MatchScore::Exact(100),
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
                "URL do Facebook não suportada: {}",
                sanitize_url_for_tracing(url.as_str())
            ))
        })?;

        if let Some(unsupported_msg) = unsupported_route_message(&route) {
            return Err(ExtractError::UnsupportedUrl(unsupported_msg));
        }

        let (fetch_url, target_id, is_short) = build_fetch_target(&url, &route);
        self.fetch_and_resolve(&ctx, &fetch_url, &url, target_id.as_deref(), is_short)
            .await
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
// Normalização de URLs e Rotas Recusadas
// ============================================================================

fn unsupported_route_message(route: &FacebookUrlType) -> Option<String> {
    match route {
        FacebookUrlType::PageProfile(_) => {
            Some("Extração de perfil ou página do Facebook ainda não suportado".to_string())
        }
        FacebookUrlType::Group(_) => {
            Some("Extração de grupo do Facebook ainda não suportado".to_string())
        }
        FacebookUrlType::Event(_) => {
            Some("Extração de evento do Facebook ainda não suportado".to_string())
        }
        FacebookUrlType::WatchParty(_) => {
            Some("Extração de watchparty do Facebook ainda não suportado".to_string())
        }
        FacebookUrlType::AdsLibrary(_) => {
            Some("Extração de anúncios (ads/library) do Facebook ainda não suportado".to_string())
        }
        FacebookUrlType::Live(_) => {
            Some("Extração de transmissão ao vivo do Facebook ainda não suportado".to_string())
        }
        FacebookUrlType::Photo(_, _) => {
            Some("Extração de foto do Facebook ainda não suportado".to_string())
        }
        FacebookUrlType::Story(_, _) => {
            Some("Extração de story do Facebook ainda não suportado".to_string())
        }
        FacebookUrlType::Watch(_)
        | FacebookUrlType::Video(_, _)
        | FacebookUrlType::Reel(_)
        | FacebookUrlType::Post(_, _)
        | FacebookUrlType::ShortLink(_) => None,
    }
}

fn normalize_facebook_host_to_www(raw_url: &str) -> String {
    let Some((scheme, rest)) = raw_url.split_once("://") else {
        return raw_url.to_string();
    };
    let (host_port, tail) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    let host = host_port.split(':').next().unwrap_or(host_port);
    if host.eq_ignore_ascii_case("fb.watch") {
        return format!("https://fb.watch{tail}");
    }
    if is_facebook_host(host) && !host.eq_ignore_ascii_case("www.facebook.com") {
        let port_suffix = host_port
            .split_once(':')
            .map(|(_, p)| format!(":{p}"))
            .unwrap_or_default();
        return format!("{scheme}://www.facebook.com{port_suffix}{tail}");
    }
    raw_url.to_string()
}

fn build_fetch_target(
    url: &CanonicalUrl,
    route: &FacebookUrlType,
) -> (String, Option<String>, bool) {
    match route {
        FacebookUrlType::Reel(rid) => (
            format!("https://www.facebook.com/watch/?v={rid}&_rdr"),
            Some(rid.clone()),
            false,
        ),
        FacebookUrlType::Watch(vid) => (
            format!("https://www.facebook.com/watch/?v={vid}"),
            Some(vid.clone()),
            false,
        ),
        FacebookUrlType::Video(Some(page), vid) => (
            format!("https://www.facebook.com/{page}/videos/{vid}/"),
            Some(vid.clone()),
            false,
        ),
        FacebookUrlType::Video(None, vid) => (
            format!("https://www.facebook.com/video.php?v={vid}"),
            Some(vid.clone()),
            false,
        ),
        FacebookUrlType::Post(_, _) => (normalize_facebook_host_to_www(url.as_str()), None, false),
        FacebookUrlType::ShortLink(_) => (normalize_facebook_host_to_www(url.as_str()), None, true),
        _ => (normalize_facebook_host_to_www(url.as_str()), None, false),
    }
}

fn target_video_id_for_url(url: &CanonicalUrl) -> Option<String> {
    match FacebookExtractor::parse_url_type(url) {
        Some(FacebookUrlType::Watch(vid))
        | Some(FacebookUrlType::Video(_, vid))
        | Some(FacebookUrlType::Reel(vid)) => Some(vid),
        _ => None,
    }
}

// ============================================================================
// Extração de Blocos <script data-sjs> e Candidatos de Vídeo
// ============================================================================

fn extract_sjs_json_blocks(html: &str) -> Vec<Value> {
    let mut blocks = Vec::new();
    let mut rest = html;
    while let Some(pos) = rest.find("<script") {
        let from_script = &rest[pos..];
        let Some(gt) = from_script.find('>') else {
            break;
        };
        let open_tag = &from_script[..gt];
        let after_gt = &from_script[gt + 1..];
        let Some(close) = after_gt.find("</script>") else {
            break;
        };
        if open_tag.contains("data-sjs") {
            let body = after_gt[..close].trim();
            if body.starts_with('{') && body.contains("ScheduledServerJS") {
                if let Ok(parsed) = serde_json::from_str::<Value>(body) {
                    blocks.push(parsed);
                }
            }
        }
        rest = &after_gt[close + 9..];
    }
    blocks
}

fn collect_relay_data_nodes<'a>(val: &'a Value, in_relay_cache: bool, out: &mut Vec<&'a Value>) {
    match val {
        Value::Object(map) => {
            if in_relay_cache {
                if let Some(data) = map
                    .get("__bbox")
                    .and_then(|b| b.get("result"))
                    .and_then(|r| r.get("data"))
                {
                    out.push(data);
                }
            }
            for (k, child) in map {
                if k == "require" || k == "__bbox" {
                    collect_relay_data_nodes(child, in_relay_cache, out);
                }
            }
        }
        Value::Array(arr) => {
            let is_relay_entry = arr
                .first()
                .and_then(|v| v.as_str())
                .is_some_and(|name| name == "RelayPrefetchedStreamCache");
            let next_flag = in_relay_cache || is_relay_entry;
            for item in arr {
                collect_relay_data_nodes(item, next_flag, out);
            }
        }
        _ => {}
    }
}

fn collect_any_bbox_data_nodes<'a>(val: &'a Value, out: &mut Vec<&'a Value>) {
    match val {
        Value::Object(map) => {
            if let Some(data) = map
                .get("__bbox")
                .and_then(|b| b.get("result"))
                .and_then(|r| r.get("data"))
            {
                out.push(data);
            }
            for child in map.values() {
                collect_any_bbox_data_nodes(child, out);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_any_bbox_data_nodes(item, out);
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone)]
struct ExtractedVideo {
    id: String,
    title: Option<String>,
    name: Option<String>,
    message: Option<String>,
    owner_name: Option<String>,
    owner_id: Option<String>,
    owner_url: Option<String>,
    playable_duration_in_ms: Option<u64>,
    thumbnail_url: Option<String>,
    thumbnail_res: Option<Resolution>,
    is_age_gated: bool,
    is_live: bool,
    is_drm_protected: bool,
    dash_xmls: Vec<String>,
    dash_manifest_urls: Vec<String>,
    progressive_hd_urls: Vec<String>,
    progressive_sd_urls: Vec<String>,
    hls_urls: Vec<String>,
    resolved: Option<ResolvedResource>,
}

impl ExtractedVideo {
    fn from_resolved(resolved: ResolvedResource) -> Self {
        Self {
            id: resolved.identity.content_id.as_str().to_string(),
            title: Some(resolved.title.clone()),
            name: None,
            message: None,
            owner_name: resolved.creator.as_ref().map(|c| c.name.clone()),
            owner_id: resolved.creator.as_ref().and_then(|c| c.id.clone()),
            owner_url: resolved
                .creator
                .as_ref()
                .and_then(|c| c.url.as_ref().map(|u| u.as_str().to_string())),
            playable_duration_in_ms: None,
            thumbnail_url: None,
            thumbnail_res: None,
            is_age_gated: false,
            is_live: false,
            is_drm_protected: false,
            dash_xmls: Vec::new(),
            dash_manifest_urls: Vec::new(),
            progressive_hd_urls: Vec::new(),
            progressive_sd_urls: Vec::new(),
            hls_urls: Vec::new(),
            resolved: Some(resolved),
        }
    }

    fn has_media_fields(&self) -> bool {
        !self.dash_xmls.is_empty()
            || !self.dash_manifest_urls.is_empty()
            || !self.progressive_hd_urls.is_empty()
            || !self.progressive_sd_urls.is_empty()
            || !self.hls_urls.is_empty()
            || self.is_drm_protected
            || self.is_age_gated
            || self.is_live
    }

    fn merge_from(&mut self, other: ExtractedVideo) {
        if self.title.as_deref().is_none_or(str::is_empty) {
            self.title = other.title;
        }
        if self.name.as_deref().is_none_or(str::is_empty) {
            self.name = other.name;
        }
        if self.message.as_deref().is_none_or(str::is_empty) {
            self.message = other.message;
        }
        if self.owner_name.as_deref().is_none_or(str::is_empty) {
            self.owner_name = other.owner_name;
        }
        if self.owner_id.as_deref().is_none_or(str::is_empty) {
            self.owner_id = other.owner_id;
        }
        if self.owner_url.as_deref().is_none_or(str::is_empty) {
            self.owner_url = other.owner_url;
        }
        if self.playable_duration_in_ms.is_none() {
            self.playable_duration_in_ms = other.playable_duration_in_ms;
        }
        if self.thumbnail_url.is_none() {
            self.thumbnail_url = other.thumbnail_url;
            self.thumbnail_res = other.thumbnail_res;
        }
        self.is_age_gated |= other.is_age_gated;
        self.is_live |= other.is_live;
        self.is_drm_protected |= other.is_drm_protected;
        extend_unique(&mut self.dash_xmls, other.dash_xmls);
        extend_unique(&mut self.dash_manifest_urls, other.dash_manifest_urls);
        extend_unique(&mut self.progressive_hd_urls, other.progressive_hd_urls);
        extend_unique(&mut self.progressive_sd_urls, other.progressive_sd_urls);
        extend_unique(&mut self.hls_urls, other.hls_urls);
    }
}

fn extend_unique(target: &mut Vec<String>, items: Vec<String>) {
    for item in items {
        if !item.is_empty() && !target.contains(&item) {
            target.push(item);
        }
    }
}

fn collect_video_candidates_from_data(data: &Value) -> Vec<ExtractedVideo> {
    let mut out = Vec::new();
    let Some(map) = data.as_object() else {
        return out;
    };

    // Ignorar seções de relacionados / recomendações que o Facebook injeta na mesma página
    if map.contains_key("video_home_www_related_reels_section")
        || map.contains_key("related_videos")
        || (map.contains_key("feedback")
            && !map.contains_key("id")
            && !map.contains_key("video")
            && !map.contains_key("attachments"))
    {
        return out;
    }

    // 0. Raiz `data` quando traz metadados do vídeo (ex: id + title + owner + creation_story)
    if let Some(v) = parse_video_object(data, None) {
        out.push(v);
    }

    // 1. Reels: creation_story.short_form_video_context.playback_video (ou direto)
    if let Some(playback_video) = data
        .pointer("/creation_story/short_form_video_context/playback_video")
        .or_else(|| data.pointer("/short_form_video_context/playback_video"))
        .or_else(|| data.pointer("/video/creation_story/short_form_video_context/playback_video"))
    {
        if let Some(v) = parse_video_object(playback_video, None) {
            out.push(v);
        }
    }

    // 2. data.video (pode ser o próprio vídeo e/ou conter story.attachments)
    if let Some(video_node) = data.get("video") {
        if let Some(v) = parse_video_object(video_node, None) {
            out.push(v);
        }
        if let Some(story) = video_node.get("story") {
            collect_videos_from_story(story, &mut out);
        }
    }

    // 3. data.attachments diretamente (bloco de metadados de título/owner)
    if let Some(attachments) = data.get("attachments").and_then(|v| v.as_array()) {
        collect_videos_from_attachments(attachments, None, &mut out);
    }

    // 4. Posts Comet: node.comet_sections.content.story ou comet_sections.content.story
    if let Some(story) = data
        .pointer("/node/comet_sections/content/story")
        .or_else(|| data.pointer("/comet_sections/content/story"))
    {
        collect_videos_from_story(story, &mut out);
    }

    // 5. data.node diretamente quando for __typename == "Video" (excluindo feed_unit de recomendados)
    if let Some(node) = data.get("node") {
        if node.get("feed_unit").is_none() {
            if let Some(v) = parse_video_object(node, None) {
                out.push(v);
            }
            if let Some(attachments) = node.get("attachments").and_then(|v| v.as_array()) {
                collect_videos_from_attachments(attachments, None, &mut out);
            }
        }
    }

    out
}

fn collect_videos_from_story(story: &Value, out: &mut Vec<ExtractedVideo>) {
    let story_msg = story
        .pointer("/message/text")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let story_actor = story.pointer("/actors/0").and_then(extract_owner_tuple);
    let ctx = StoryContext {
        message: story_msg,
        owner: story_actor,
    };

    if let Some(attachments) = story.get("attachments").and_then(|v| v.as_array()) {
        collect_videos_from_attachments(attachments, Some(&ctx), out);
    }
}

struct StoryContext {
    message: Option<String>,
    owner: Option<(Option<String>, Option<String>, Option<String>)>,
}

fn collect_videos_from_attachments(
    attachments: &[Value],
    story_ctx: Option<&StoryContext>,
    out: &mut Vec<ExtractedVideo>,
) {
    for att in attachments {
        if let Some(media) = att.get("media") {
            if let Some(v) = parse_video_object(media, story_ctx) {
                out.push(v);
            }
        }
        if let Some(media) = att.pointer("/styles/attachment/media") {
            if let Some(v) = parse_video_object(media, story_ctx) {
                out.push(v);
            }
        }
        if let Some(nodes) = att
            .pointer("/styles/attachment/all_subattachments/nodes")
            .or_else(|| att.pointer("/all_subattachments/nodes"))
            .and_then(|v| v.as_array())
        {
            for sub in nodes {
                if let Some(media) = sub.get("media").or(Some(sub)) {
                    if let Some(v) = parse_video_object(media, story_ctx) {
                        out.push(v);
                    }
                }
            }
        }
    }
}

fn parse_video_object(obj: &Value, story_ctx: Option<&StoryContext>) -> Option<ExtractedVideo> {
    let map = obj.as_object()?;
    let typename = map.get("__typename").and_then(|v| v.as_str()).unwrap_or("");
    let has_video_markers = typename == "Video"
        || map.contains_key("videoDeliveryResponseFragment")
        || map.contains_key("videoDeliveryLegacyFields")
        || map.contains_key("playable_url")
        || map.contains_key("playable_url_quality_hd")
        || map.contains_key("browser_native_sd_url")
        || map.contains_key("browser_native_hd_url")
        || map.contains_key("dash_manifest")
        || map.contains_key("dash_manifest_xml_string")
        || map.contains_key("is_age_gated");

    let has_metadata_markers = map
        .get("id")
        .and_then(|v| v.as_str())
        .is_some_and(is_valid_numeric_id)
        && (map.contains_key("title")
            || map.contains_key("owner")
            || map.contains_key("creation_story"));

    if !has_video_markers && !has_metadata_markers {
        return None;
    }

    let id = map
        .get("id")
        .and_then(|v| v.as_str())
        .or_else(|| {
            map.get("videoDeliveryLegacyFields")
                .and_then(|v| v.get("id"))
                .and_then(|v| v.as_str())
        })
        .filter(|s| !s.is_empty())?
        .to_string();

    let title = extract_text_field(map.get("title"));
    let name = extract_text_field(map.get("name"));
    let message = extract_text_field(
        obj.pointer("/creation_story/comet_sections/message/story/message")
            .or_else(|| obj.pointer("/creation_story/message")),
    )
    .or_else(|| story_ctx.and_then(|c| c.message.clone()));

    let (owner_id, owner_name, owner_url) = map
        .get("owner")
        .and_then(extract_owner_tuple)
        .or_else(|| story_ctx.and_then(|c| c.owner.clone()))
        .unwrap_or((None, None, None));

    let playable_duration_in_ms = map
        .get("playable_duration_in_ms")
        .and_then(|v| v.as_u64())
        .or_else(|| {
            map.get("length_in_second")
                .and_then(|v| v.as_f64())
                .filter(|&s| s > 0.0)
                .map(|s| (s * 1000.0) as u64)
        });

    let thumb_node = map
        .get("preferred_thumbnail")
        .and_then(|p| p.get("image"))
        .or_else(|| map.get("thumbnailImage"));
    let thumbnail_url = thumb_node
        .and_then(|i| i.get("uri"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let thumbnail_res = thumb_node.and_then(|i| {
        let w = i.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let h = i.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        (w > 0 && h > 0).then(|| Resolution::new(w, h))
    });

    let is_age_gated = map
        .get("is_age_gated")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let is_live = map
        .get("is_live_streaming")
        .or_else(|| map.get("is_live_stream"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let is_drm_protected = map
        .get("is_drm_protected")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let mut dash_xmls = Vec::new();
    let mut dash_manifest_urls = Vec::new();
    let mut progressive_hd_urls = Vec::new();
    let mut progressive_sd_urls = Vec::new();
    let mut hls_urls = Vec::new();

    // A. Novo formato: videoDeliveryResponseFragment.videoDeliveryResponseResult
    if let Some(result) = obj.pointer("/videoDeliveryResponseFragment/videoDeliveryResponseResult")
    {
        if let Some(arr) = result.get("dash_manifests").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(xml) = item.get("manifest_xml").and_then(|v| v.as_str()) {
                    push_unique(&mut dash_xmls, xml);
                }
            }
        }
        if let Some(arr) = result.get("dash_manifest_urls").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(u) = item.get("manifest_url").and_then(|v| v.as_str()) {
                    push_unique(&mut dash_manifest_urls, u);
                }
            }
        }
        if let Some(arr) = result.get("progressive_urls").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(u) = item.get("progressive_url").and_then(|v| v.as_str()) {
                    let quality = item
                        .pointer("/metadata/quality")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if quality.eq_ignore_ascii_case("hd") {
                        push_unique(&mut progressive_hd_urls, u);
                    } else {
                        push_unique(&mut progressive_sd_urls, u);
                    }
                }
            }
        }
        if let Some(arr) = result.get("hls_playlist_urls").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(u) = item.get("hls_playlist_url").and_then(|v| v.as_str()) {
                    push_unique(&mut hls_urls, u);
                }
            }
        }
    }

    // B. Legado: videoDeliveryLegacyFields ou direto no objeto de vídeo
    let mut legacy_sources = vec![obj];
    if let Some(legacy) = map.get("videoDeliveryLegacyFields") {
        legacy_sources.push(legacy);
    }
    for src in legacy_sources {
        for key in ["dash_manifest_xml_string", "dash_manifest"] {
            if let Some(xml) = src.get(key).and_then(|v| v.as_str()) {
                push_unique(&mut dash_xmls, xml);
            }
        }
        if let Some(u) = src.get("dash_manifest_url").and_then(|v| v.as_str()) {
            push_unique(&mut dash_manifest_urls, u);
        }
        for key in ["playable_url_quality_hd", "browser_native_hd_url"] {
            if let Some(u) = src.get(key).and_then(|v| v.as_str()) {
                push_unique(&mut progressive_hd_urls, u);
            }
        }
        for key in ["playable_url", "browser_native_sd_url"] {
            if let Some(u) = src.get(key).and_then(|v| v.as_str()) {
                push_unique(&mut progressive_sd_urls, u);
            }
        }
    }

    Some(ExtractedVideo {
        id,
        title,
        name,
        message,
        owner_name,
        owner_id,
        owner_url,
        playable_duration_in_ms,
        thumbnail_url,
        thumbnail_res,
        is_age_gated,
        is_live,
        is_drm_protected,
        dash_xmls,
        dash_manifest_urls,
        progressive_hd_urls,
        progressive_sd_urls,
        hls_urls,
        resolved: None,
    })
}

fn push_unique(target: &mut Vec<String>, val: &str) {
    let trimmed = val.trim();
    if !trimmed.is_empty() && !target.iter().any(|existing| existing == trimmed) {
        target.push(trimmed.to_string());
    }
}

fn extract_text_field(val: Option<&Value>) -> Option<String> {
    let val = val?;
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    val.get("text")
        .and_then(|t| t.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn extract_owner_tuple(owner: &Value) -> Option<(Option<String>, Option<String>, Option<String>)> {
    let obj = owner.as_object()?;
    let id = obj
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .or_else(|| {
            owner
                .pointer("/owner_as_page/name")
                .and_then(|v| v.as_str())
        })
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let url = obj
        .get("url")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Some((id, name, url))
}

// ============================================================================
// Extração de Formatos (DASH MPD + Progressivo + HLS)
// ============================================================================

fn extract_all_video_formats(video: &ExtractedVideo) -> Result<Vec<MediaFormat>, ExtractError> {
    let mut formats = Vec::new();
    let mut seen_urls = HashSet::new();
    let mut used_ids = HashSet::new();
    let mut has_dash_streams = false;

    for raw_xml in &video.dash_xmls {
        let xml = maybe_percent_decode_xml(raw_xml);
        let dash_formats = extract_dash_formats(&xml, &mut seen_urls, &mut used_ids)?;
        if !dash_formats.is_empty() {
            has_dash_streams = true;
            formats.extend(dash_formats);
        }
    }

    for hd_url in &video.progressive_hd_urls {
        if let Some(fmt) = build_progressive_format(hd_url, "hd", 2, &mut seen_urls, &mut used_ids)
        {
            formats.push(fmt);
        }
    }

    for sd_url in &video.progressive_sd_urls {
        if let Some(fmt) = build_progressive_format(sd_url, "sd", 1, &mut seen_urls, &mut used_ids)
        {
            formats.push(fmt);
        }
    }

    if !has_dash_streams {
        for mpd_url in &video.dash_manifest_urls {
            if seen_urls.insert(mpd_url.clone()) {
                if let Ok(m_url) = MediaUrl::parse(mpd_url) {
                    let fid = ensure_unique_format_id("dash-manifest".to_string(), &mut used_ids);
                    let mut fmt = MediaFormat::new(fid, "mpd", MediaKind::Video, Protocol::Dash);
                    fmt.url = Some(m_url);
                    fmt.quality_score = 1;
                    fmt.quality_label = Some("DASH".to_string());
                    formats.push(fmt);
                }
            }
        }
    }

    for hls_url in &video.hls_urls {
        if seen_urls.insert(hls_url.clone()) {
            if let Ok(m_url) = MediaUrl::parse(hls_url) {
                let fid = ensure_unique_format_id("hls-playlist".to_string(), &mut used_ids);
                let mut fmt = MediaFormat::new(fid, "m3u8", MediaKind::Video, Protocol::Hls);
                fmt.url = Some(m_url);
                fmt.quality_score = 0;
                fmt.quality_label = Some("HLS".to_string());
                formats.push(fmt);
            }
        }
    }

    Ok(formats)
}

fn build_progressive_format(
    url_str: &str,
    quality_tag: &str,
    quality_score: i32,
    seen_urls: &mut HashSet<String>,
    used_ids: &mut HashSet<String>,
) -> Option<MediaFormat> {
    if !seen_urls.insert(url_str.to_string()) {
        return None;
    }
    let m_url = MediaUrl::parse(url_str).ok()?;
    let fid = ensure_unique_format_id(quality_tag.to_string(), used_ids);

    // Mantemos `resolution: None` nos fluxos progressivos (Facebook não informa altura exata
    // nesses campos), garantindo que qualquer DASH com resolução conhecida (ex.: 1080x1080 ou
    // 480x848) vença na seleção `BestQuality` com `MergeVideoAudio`.
    let mut fmt = MediaFormat::new(fid, "mp4", MediaKind::Video, Protocol::Direct);
    fmt.url = Some(m_url);
    fmt.vcodec = Some("h264".to_string());
    fmt.acodec = Some("aac".to_string());
    fmt.quality_score = quality_score;
    fmt.quality_label = Some(quality_tag.to_ascii_uppercase());
    Some(fmt)
}

fn extract_dash_formats(
    manifest_xml: &str,
    seen_urls: &mut HashSet<String>,
    used_ids: &mut HashSet<String>,
) -> Result<Vec<MediaFormat>, ExtractError> {
    if manifest_xml.trim().is_empty() {
        return Ok(Vec::new());
    }

    let Ok(doc) = parse_mpd(manifest_xml) else {
        return Ok(Vec::new());
    };

    for period in &doc.periods {
        for aset in &period.adaptation_sets {
            if aset
                .content_protections
                .iter()
                .any(|cp| cp.classification != DrmClassification::Clear)
            {
                return Err(ExtractError::DrmProtected(
                    "Vídeo do Facebook protegido por DRM (ContentProtection no manifesto DASH)"
                        .to_string(),
                ));
            }
            for rep in &aset.representations {
                if rep
                    .content_protections
                    .iter()
                    .any(|cp| cp.classification != DrmClassification::Clear)
                {
                    return Err(ExtractError::DrmProtected(
                        "Vídeo do Facebook protegido por DRM (ContentProtection no manifesto DASH)"
                            .to_string(),
                    ));
                }
            }
        }
    }

    let mut formats = Vec::new();
    for period in &doc.periods {
        for aset in &period.adaptation_sets {
            for rep in &aset.representations {
                let Some(raw_base_url) = rep.base_url.as_deref() else {
                    continue;
                };
                let unescaped_url = unescape_xml_entities(raw_base_url);
                let Ok(media_url) = MediaUrl::parse(&unescaped_url) else {
                    continue;
                };
                if !seen_urls.insert(unescaped_url) {
                    continue;
                }

                let mime_lower = rep
                    .mime_type
                    .as_deref()
                    .or(aset.mime_type.as_deref())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let codecs_lower = rep.codecs.as_deref().unwrap_or("").to_ascii_lowercase();

                let is_audio = matches!(aset.content_type, Some(DashContentType::Audio))
                    || mime_lower.starts_with("audio/")
                    || (!mime_lower.starts_with("video/")
                        && !matches!(aset.content_type, Some(DashContentType::Video))
                        && (codecs_lower.starts_with("mp4a") || codecs_lower.contains("opus")));

                if is_audio {
                    let base_id = format!("dash-audio-{}", rep.id);
                    let fid = ensure_unique_format_id(base_id, used_ids);
                    let mut fmt = MediaFormat::new(fid, "m4a", MediaKind::Audio, Protocol::Direct);
                    fmt.url = Some(media_url);
                    fmt.bitrate = (rep.bandwidth > 0).then(|| Bitrate::from_bps(rep.bandwidth));
                    fmt.vcodec = None;
                    fmt.acodec = rep
                        .codecs
                        .clone()
                        .filter(|c| !c.is_empty())
                        .or_else(|| Some("mp4a.40.2".to_string()));
                    let kbps = rep.bandwidth / 1000;
                    fmt.quality_label = (kbps > 0)
                        .then(|| format!("{kbps}k"))
                        .or_else(|| Some("audio".to_string()));
                    fmt.quality_score = kbps.clamp(1, i32::MAX as u64) as i32;
                    formats.push(fmt);
                    continue;
                }

                let is_video = matches!(aset.content_type, Some(DashContentType::Video))
                    || mime_lower.starts_with("video/")
                    || (rep.width.is_some() && rep.height.is_some())
                    || !codecs_lower.is_empty();

                if is_video {
                    let w = rep.width.unwrap_or(0) as u32;
                    let h = rep.height.unwrap_or(0) as u32;
                    let resolution = if w > 0 && h > 0 {
                        Some(Resolution::new(w, h))
                    } else {
                        None
                    };
                    let base_id = if w > 0 && h > 0 {
                        format!("dash-{w}x{h}-{}", rep.id)
                    } else {
                        format!("dash-video-{}", rep.id)
                    };
                    let fid = ensure_unique_format_id(base_id, used_ids);

                    let mut fmt = MediaFormat::new(fid, "mp4", MediaKind::Video, Protocol::Direct);
                    fmt.url = Some(media_url);
                    fmt.resolution = resolution;
                    fmt.bitrate = (rep.bandwidth > 0).then(|| Bitrate::from_bps(rep.bandwidth));
                    fmt.frame_rate = rep
                        .frame_rate
                        .filter(|&fps| fps > 0.0 && fps.is_finite())
                        .map(|fps| FrameRate::new(fps as f32));
                    fmt.vcodec = rep
                        .codecs
                        .clone()
                        .filter(|c| !c.is_empty())
                        .or_else(|| Some("h264".to_string()));
                    fmt.acodec = None;
                    fmt.quality_label = if w > 0 && h > 0 {
                        Some(format!("{w}x{h}"))
                    } else {
                        Some("dash-video".to_string())
                    };
                    let kbps = (rep.bandwidth / 1000).min(999) as i32;
                    fmt.quality_score = if h > 0 {
                        (h as i32).saturating_mul(1000).saturating_add(kbps)
                    } else {
                        kbps.max(1)
                    };
                    formats.push(fmt);
                }
            }
        }
    }

    Ok(formats)
}

fn maybe_percent_decode_xml(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('<') {
        return trimmed.to_string();
    }
    if !trimmed.contains("%3C") && !trimmed.contains("%3c") {
        return trimmed.to_string();
    }
    let bytes = trimmed.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn unescape_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn ensure_unique_format_id(base: String, used: &mut HashSet<String>) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    for suffix in 2..usize::MAX {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    base
}

// ============================================================================
// Título, Entidades HTML e Detecção de Erros
// ============================================================================

fn resolve_clean_title(
    title_field: Option<&str>,
    name_field: Option<&str>,
    message_field: Option<&str>,
    og_title: Option<&str>,
    video_id: &str,
) -> String {
    let primary = title_field
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| name_field.map(str::trim).filter(|s| !s.is_empty()))
        .map(decode_html_entities);

    if let Some(clean) = primary.filter(|s| !s.is_empty()) {
        return truncate_clean(clean, MAX_TITLE_CHARS);
    }

    if let Some(og) = og_title.map(str::trim).filter(|s| !s.is_empty()) {
        let decoded = decode_html_entities(og);
        let stripped = strip_facebook_title_suffix(&decoded);
        let collapsed = collapse_whitespace(stripped);
        if !collapsed.is_empty() && !collapsed.eq_ignore_ascii_case("facebook") {
            return truncate_clean(collapsed, MAX_TITLE_CHARS);
        }
    }

    if let Some(msg) = message_field
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(decode_html_entities)
    {
        let collapsed = collapse_whitespace(&msg);
        if !collapsed.is_empty() {
            return truncate_clean(collapsed, MAX_TITLE_CHARS);
        }
    }

    format!("Vídeo do Facebook {video_id}")
}

fn strip_facebook_title_suffix(s: &str) -> &str {
    let trimmed = s.trim();
    for suffix in [" | Facebook", " - Facebook", " – Facebook", " — Facebook"] {
        if let Some(head) = trimmed.strip_suffix(suffix) {
            return head.trim();
        }
    }
    trimmed
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_clean(s: String, max_chars: usize) -> String {
    let collapsed = collapse_whitespace(&s);
    if collapsed.chars().count() <= max_chars {
        collapsed
    } else {
        let mut out: String = collapsed.chars().take(max_chars).collect();
        out.push_str("...");
        out
    }
}

/// Decodifica entidades HTML nomeadas e numéricas (`&#...;` e `&#x...;`) em passagem única.
pub fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after_amp = &rest[amp_idx + 1..];
        if let Some(semi_idx) = after_amp.find(';') {
            if semi_idx > 0 && semi_idx <= 16 {
                let entity = &after_amp[..semi_idx];
                if let Some(decoded_char) = decode_single_entity(entity) {
                    out.push(decoded_char);
                    rest = &after_amp[semi_idx + 1..];
                    continue;
                }
            }
        }
        out.push('&');
        rest = after_amp;
    }
    out.push_str(rest);
    out
}

fn decode_single_entity(entity: &str) -> Option<char> {
    if let Some(hex_raw) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        let code = u32::from_str_radix(hex_raw, 16).ok()?;
        return char::from_u32(code);
    }
    if let Some(dec_raw) = entity.strip_prefix('#') {
        let code = dec_raw.parse::<u32>().ok()?;
        return char::from_u32(code);
    }
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        "middot" => Some('\u{00B7}'),
        "ndash" => Some('\u{2013}'),
        "mdash" => Some('\u{2014}'),
        "lsquo" => Some('\u{2018}'),
        "rsquo" => Some('\u{2019}'),
        "ldquo" => Some('\u{201C}'),
        "rdquo" => Some('\u{201D}'),
        "hellip" => Some('\u{2026}'),
        "copy" => Some('\u{00A9}'),
        _ => None,
    }
}

fn extract_og_title(html: &str) -> Option<String> {
    let mut rest = html;
    while let Some(pos) = rest.find("<meta") {
        let from_meta = &rest[pos..];
        let Some(gt) = from_meta.find('>') else {
            break;
        };
        let tag = &from_meta[..=gt];
        if tag.contains("og:title") {
            if let Some(content) = extract_html_attr(tag, "content") {
                return Some(content);
            }
        }
        rest = &from_meta[gt + 1..];
    }
    None
}

fn extract_html_attr(tag: &str, attr_name: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let pattern = format!("{attr_name}={quote}");
        if let Some(start) = tag.find(&pattern) {
            let val_start = start + pattern.len();
            if let Some(end) = tag[val_start..].find(quote) {
                return Some(tag[val_start..val_start + end].to_string());
            }
        }
    }
    None
}

fn extract_interstitial_content(html: &str) -> Option<String> {
    let marker_pos = html.find("uiInterstitialContent")?;
    let after_marker = &html[marker_pos..];
    let gt = after_marker.find('>')?;
    let body = &after_marker[gt + 1..];
    let end = body
        .find("</div>")
        .or_else(|| body.find("</section>"))
        .unwrap_or_else(|| body.len().min(600));
    let raw_slice = &body[..end];
    let stripped = strip_html_tags(raw_slice);
    let cleaned = collapse_whitespace(&decode_html_entities(&stripped));
    if cleaned.is_empty() {
        Some("Conteúdo indisponível no Facebook".to_string())
    } else {
        Some(cleaned)
    }
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn has_login_wall_markers(html: &str) -> bool {
    html.contains(">You must log in to continue")
        || html.contains("id=\"login_form\"")
        || html.contains("id='login_form'")
        || html.contains("id=\"loginbutton\"")
        || html.contains("id='loginbutton'")
}

fn is_login_url(raw_url: &str) -> bool {
    let path = extract_url_path_lowercase(raw_url);
    path == "/login"
        || path.starts_with("/login/")
        || path.starts_with("/login.php")
        || path.starts_with("/checkpoint")
}

fn is_checkpoint_url(raw_url: &str) -> bool {
    extract_url_path_lowercase(raw_url).starts_with("/checkpoint")
}

fn extract_url_path_lowercase(raw_url: &str) -> String {
    let without_query = raw_url.split(['?', '#']).next().unwrap_or(raw_url);
    let after_scheme = without_query.split("://").nth(1).unwrap_or(without_query);
    let path = after_scheme
        .find('/')
        .map(|i| &after_scheme[i..])
        .unwrap_or("/");
    path.to_ascii_lowercase()
}

fn sanitize_retry_after(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '=' && c != ';')
        .take(64)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn rate_limited_error(retry_after: Option<&str>) -> ExtractError {
    let base = "Rate limit atingido no Facebook (HTTP 429)";
    let msg = match retry_after.and_then(sanitize_retry_after) {
        Some(val) => {
            if let Ok(secs) = val.parse::<u64>() {
                format!("{base}; aguarde {secs}s antes de tentar novamente")
            } else {
                format!("{base}; aguarde até {val} antes de tentar novamente")
            }
        }
        None => base.to_string(),
    };
    ExtractError::Core(SavorError::rate_limit("FACEBOOK_RATE_LIMITED", msg))
}

// ============================================================================
// Utilitários de URL
// ============================================================================

fn extract_host(url_str: &str) -> Option<&str> {
    let after_scheme = url_str.split("://").nth(1).unwrap_or(url_str);
    let host_and_port = after_scheme.split('/').next()?;
    let host = host_and_port.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

fn extract_query_param(query: &str, param: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k.eq_ignore_ascii_case(param) && !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn is_facebook_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    SUPPORTED_HOSTS.iter().any(|allowed| *allowed == h) || h.ends_with(".facebook.com")
}

fn is_valid_numeric_id(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) && s.len() <= 25
}

fn is_valid_post_id(s: &str) -> bool {
    is_valid_numeric_id(s)
        || (s.starts_with("pfbid") && s.len() > 8 && s.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn is_reserved_system_route(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "home.php"
            | "login"
            | "login.php"
            | "checkpoint"
            | "policies"
            | "settings"
            | "messages"
            | "groups"
            | "events"
            | "watchparty"
            | "marketplace"
            | "gaming"
            | "bookmarks"
            | "notifications"
            | "recover"
            | "ads"
            | "business"
            | "help"
            | "privacy"
            | "terms"
            | "watch"
            | "reel"
            | "reels"
            | "share"
            | "stories"
            | "photo"
            | "photo.php"
            | "video.php"
            | "permalink.php"
            | "live"
    )
}
