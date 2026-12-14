#![deny(unsafe_code)]

//! Extrator oficial soberano para o YouTube (VOD, Shorts, Lives, Playlists e YouTube Music).

use async_trait::async_trait;
use serde_json::Value;

use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{
    CollectionInfo, CreatorInfo, DrmInfo, DrmType, MediaKind, Protocol, ResourceAvailability,
    Subtitle, Thumbnail,
};
use savor_domain::resource::{ResolvedResource, ResourceIdentity};
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::{Bitrate, ByteCount, FrameRate, Resolution};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};

/// Tipo classificado de URL do YouTube.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YouTubeUrlType {
    Video(String),
    Shorts(String),
    Live(String),
    Embed(String),
    Music(String),
    Playlist(String),
    Channel(String),
}

/// Extrator soberano para YouTube.
#[derive(Debug, Clone)]
pub struct YouTubeExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for YouTubeExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl YouTubeExtractor {
    /// Cria uma nova instância do `YouTubeExtractor` validando identificadores e domínios.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("youtube")?;
        let supported_hosts = [
            "youtube.com",
            "www.youtube.com",
            "m.youtube.com",
            "music.youtube.com",
            "gaming.youtube.com",
            "youtu.be",
        ]
        .into_iter()
        .map(HostKey::parse)
        .collect::<SavorResult<Vec<_>>>()?;

        let descriptor =
            ExtractorDescriptor::new(extractor_id, "YouTube Extractor", "1.0.0", supported_hosts);

        Ok(Self { descriptor })
    }

    /// Cria uma nova instância do `YouTubeExtractor`.
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "YouTube Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Classifica e extrai a identidade canônica de uma URL do YouTube.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<YouTubeUrlType> {
        let url_str = url.as_str();
        let host = extract_host(url_str)?;
        if !is_youtube_host(host) {
            return None;
        }

        // 1. Links curtos: youtu.be/<id>
        if host.eq_ignore_ascii_case("youtu.be") {
            let without_scheme = url_str.split("://").nth(1).unwrap_or(url_str);
            let path = without_scheme.split('/').nth(1).unwrap_or("");
            let id = path
                .split(['?', '#'])
                .next()
                .unwrap_or(path)
                .trim_matches('/');
            if is_valid_youtube_id(id) {
                return Some(YouTubeUrlType::Video(id.to_string()));
            }
            return None;
        }

        let lower = url_str.to_lowercase();

        // 2. YouTube Music: music.youtube.com/watch?v=<id>
        if host.eq_ignore_ascii_case("music.youtube.com") && lower.contains("/watch") {
            if let Some(id) = extract_query_param(url_str, "v") {
                if is_valid_youtube_id(&id) {
                    return Some(YouTubeUrlType::Music(id));
                }
            }
        }

        // 3. Shorts: youtube.com/shorts/<id>
        if let Some(pos) = lower.find("/shorts/") {
            let after = &url_str[pos + 8..];
            let id = after
                .split(['?', '#'])
                .next()
                .unwrap_or(after)
                .trim_matches('/');
            if is_valid_youtube_id(id) {
                return Some(YouTubeUrlType::Shorts(id.to_string()));
            }
        }

        // 4. Live: youtube.com/live/<id>
        if let Some(pos) = lower.find("/live/") {
            let after = &url_str[pos + 6..];
            let id = after
                .split(['?', '#'])
                .next()
                .unwrap_or(after)
                .trim_matches('/');
            if is_valid_youtube_id(id) {
                return Some(YouTubeUrlType::Live(id.to_string()));
            }
        }

        // 5. Embed: youtube.com/embed/<id>
        if let Some(pos) = lower.find("/embed/") {
            let after = &url_str[pos + 7..];
            let id = after
                .split(['?', '#'])
                .next()
                .unwrap_or(after)
                .trim_matches('/');
            if is_valid_youtube_id(id) {
                return Some(YouTubeUrlType::Embed(id.to_string()));
            }
        }

        // 6. Playlists: youtube.com/playlist?list=<id>
        if lower.contains("/playlist") {
            if let Some(list_id) = extract_query_param(url_str, "list") {
                if !list_id.is_empty() {
                    return Some(YouTubeUrlType::Playlist(list_id));
                }
            }
        }

        // 7. Vídeo padrão: youtube.com/watch?v=<id>
        if lower.contains("/watch") {
            if let Some(id) = extract_query_param(url_str, "v") {
                if is_valid_youtube_id(&id) {
                    return Some(YouTubeUrlType::Video(id));
                }
            }
        }

        // 8. Canais: youtube.com/@handle ou /channel/UC... ou /c/... ou /user/...
        if lower.contains("/@")
            || lower.contains("/channel/")
            || lower.contains("/c/")
            || lower.contains("/user/")
        {
            let path = url_str.split('?').next().unwrap_or(url_str);
            let channel_part = path
                .split("youtube.com/")
                .nth(1)
                .unwrap_or("")
                .trim_matches('/');
            if !channel_part.is_empty() {
                return Some(YouTubeUrlType::Channel(channel_part.to_string()));
            }
        }

        None
    }

    /// Executa o parsing offline de um payload JSON de `/youtubei/v1/player` da API Innertube.
    pub fn parse_player_response(
        &self,
        json: &Value,
        canonical_url: &CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        // 1. Validar Playability Status
        let playability = json.get("playabilityStatus");
        let status = playability
            .and_then(|p| p.get("status"))
            .and_then(|s| s.as_str())
            .unwrap_or("OK");

        if status == "LOGIN_REQUIRED" {
            let reason = playability
                .and_then(|p| p.get("reason"))
                .and_then(|r| r.as_str())
                .unwrap_or("Autenticação necessária");

            let lower_reason = reason.to_lowercase();
            if lower_reason.contains("age") {
                return Err(ExtractError::AuthenticationRequired(format!(
                    "Restrição de idade (Age-Gate) detectada: {reason}"
                )));
            } else if lower_reason.contains("member") || lower_reason.contains("join") {
                return Err(ExtractError::AuthenticationRequired(format!(
                    "Conteúdo exclusivo para membros do canal: {reason}"
                )));
            } else {
                return Err(ExtractError::AuthenticationRequired(format!(
                    "Login necessário para acessar este conteúdo: {reason}"
                )));
            }
        }

        if status == "UNPLAYABLE" {
            let reason = playability
                .and_then(|p| p.get("reason"))
                .and_then(|r| r.as_str())
                .unwrap_or("Conteúdo não reproduzível");

            let lower_reason = reason.to_lowercase();
            if lower_reason.contains("bot") || lower_reason.contains("automated") {
                return Err(ExtractError::ExtractionFailed(format!(
                    "Rate limit / Desafio anti-bot do YouTube detectado: {reason}"
                )));
            } else if lower_reason.contains("country") || lower_reason.contains("region") {
                return Err(ExtractError::ExtractionFailed(format!(
                    "Bloqueio geográfico detectado no YouTube: {reason}"
                )));
            } else {
                return Err(ExtractError::ExtractionFailed(format!(
                    "Vídeo não reproduzível no YouTube: {reason}"
                )));
            }
        }

        if status == "ERROR" {
            let reason = playability
                .and_then(|p| p.get("reason"))
                .and_then(|r| r.as_str())
                .unwrap_or("Vídeo indisponível ou excluído");

            let lower_reason = reason.to_lowercase();
            if lower_reason.contains("exist")
                || lower_reason.contains("removed")
                || lower_reason.contains("deleted")
            {
                return Err(ExtractError::ExtractionFailed(format!(
                    "Vídeo não encontrado ou excluído no YouTube: {reason}"
                )));
            } else {
                return Err(ExtractError::ExtractionFailed(format!(
                    "Erro ao acessar vídeo do YouTube: {reason}"
                )));
            }
        }

        // 2. Extrair Detalhes do Vídeo (videoDetails)
        let video_details = json.get("videoDetails").ok_or_else(|| {
            ExtractError::ExtractionFailed("Falta o bloco videoDetails no JSON".to_string())
        })?;

        let video_id_raw = video_details
            .get("videoId")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                ExtractError::ExtractionFailed("Falta o videoId nos metadados".to_string())
            })?;

        let platform_id = PlatformId::parse("youtube")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let extractor_id = self.descriptor.id.clone();
        let content_id = ContentId::parse(video_id_raw)
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;

        let title = video_details
            .get("title")
            .and_then(|t| t.as_str())
            .unwrap_or("YouTube Video")
            .to_string();

        let is_live = video_details
            .get("isLiveContent")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            || video_details
                .get("isLive")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            || playability
                .and_then(|p| p.get("liveStreamability"))
                .is_some();

        let resource_kind = if is_live {
            MediaKind::LiveStream
        } else {
            MediaKind::Video
        };

        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id, extractor_id, content_id)
            .canonical_url(canonical_url.clone())
            .kind(resource_kind.clone())
            .title(title);

        // Criador / Autor
        if let Some(author_name) = video_details.get("author").and_then(|a| a.as_str()) {
            let channel_id = video_details
                .get("channelId")
                .and_then(|c| c.as_str())
                .unwrap_or("")
                .to_string();
            let channel_url_str = if channel_id.is_empty() {
                format!("https://www.youtube.com/@{author_name}")
            } else {
                format!("https://www.youtube.com/channel/{channel_id}")
            };

            let creator_url = CanonicalUrl::parse(&channel_url_str).ok();

            builder = builder.creator(CreatorInfo {
                id: if channel_id.is_empty() {
                    None
                } else {
                    Some(channel_id)
                },
                name: author_name.to_string(),
                url: creator_url,
            });
        }

        // Miniaturas (Thumbnails)
        if let Some(thumbs_array) = video_details
            .get("thumbnail")
            .and_then(|t| t.get("thumbnails"))
            .and_then(|t| t.as_array())
        {
            for thumb_obj in thumbs_array {
                if let Some(url_str) = thumb_obj.get("url").and_then(|u| u.as_str()) {
                    if let Ok(media_url) = MediaUrl::parse(url_str) {
                        let res = match (
                            thumb_obj.get("width").and_then(|w| w.as_u64()),
                            thumb_obj.get("height").and_then(|h| h.as_u64()),
                        ) {
                            (Some(w), Some(h)) => Some(Resolution {
                                width: w as u32,
                                height: h as u32,
                            }),
                            _ => None,
                        };

                        builder = builder.add_thumbnail(Thumbnail {
                            url: media_url,
                            resolution: res,
                            id: None,
                        });
                    }
                }
            }
        }

        // 3. Extrair Streams e Formatos (streamingData)
        let mut drm_info = DrmInfo::none();
        if let Some(streaming_data) = json.get("streamingData") {
            // Detecção de DRM
            if let Some(drm_families) = streaming_data.get("drmFamilies").and_then(|d| d.as_array())
            {
                if !drm_families.is_empty() {
                    drm_info = DrmInfo::protected(
                        DrmType::Widevine,
                        Some("Widevine DRM detectado".to_string()),
                    );
                }
            }

            // Manifestos HLS e DASH
            if let Some(hls_url) = streaming_data
                .get("hlsManifestUrl")
                .and_then(|h| h.as_str())
            {
                if let Ok(media_url) = MediaUrl::parse(hls_url) {
                    let mut format = MediaFormat::new(
                        "hls-manifest",
                        "m3u8",
                        resource_kind.clone(),
                        Protocol::Hls,
                    );
                    format.url = Some(media_url);
                    format.quality_label = Some("hls-auto".to_string());
                    format.quality_score = 500;
                    builder = builder.add_format(format);
                }
            }

            if let Some(dash_url) = streaming_data
                .get("dashManifestUrl")
                .and_then(|d| d.as_str())
            {
                if let Ok(media_url) = MediaUrl::parse(dash_url) {
                    let mut format = MediaFormat::new(
                        "dash-manifest",
                        "mpd",
                        resource_kind.clone(),
                        Protocol::Dash,
                    );
                    format.url = Some(media_url);
                    format.quality_label = Some("dash-auto".to_string());
                    format.quality_score = 500;
                    builder = builder.add_format(format);
                }
            }

            // Formatos Multiplexados (formats)
            if let Some(formats_array) = streaming_data.get("formats").and_then(|f| f.as_array()) {
                for fmt_obj in formats_array {
                    if let Some(format) = parse_single_format(fmt_obj) {
                        builder = builder.add_format(format);
                    }
                }
            }

            // Formatos Adaptativos (adaptiveFormats)
            if let Some(adapt_array) = streaming_data
                .get("adaptiveFormats")
                .and_then(|f| f.as_array())
            {
                for fmt_obj in adapt_array {
                    if let Some(format) = parse_single_format(fmt_obj) {
                        builder = builder.add_format(format);
                    }
                }
            }
        }

        let is_drm = drm_info.is_protected;
        builder = builder.drm(drm_info);

        // 4. Extrair Legendas (captions)
        if let Some(caption_tracks) = json
            .get("captions")
            .and_then(|c| c.get("playerCaptionsTracklistRenderer"))
            .and_then(|p| p.get("captionTracks"))
            .and_then(|c| c.as_array())
        {
            for track in caption_tracks {
                if let Some(base_url) = track.get("baseUrl").and_then(|u| u.as_str()) {
                    if let Ok(media_url) = MediaUrl::parse(base_url) {
                        let lang = track
                            .get("languageCode")
                            .and_then(|l| l.as_str())
                            .unwrap_or("und")
                            .to_string();
                        let is_asr = track
                            .get("kind")
                            .and_then(|k| k.as_str())
                            .map(|k| k == "asr")
                            .unwrap_or(false);

                        builder = builder.add_subtitle(Subtitle {
                            url: media_url,
                            language: lang,
                            ext: "vtt".to_string(),
                            is_auto_generated: is_asr,
                        });
                    }
                }
            }
        }

        // 5. Metadados extras
        let mut extra_map = serde_json::Map::new();
        if let Some(len_sec) = video_details.get("lengthSeconds").and_then(|l| l.as_str()) {
            if let Ok(sec) = len_sec.parse::<u64>() {
                extra_map.insert("duration_seconds".to_string(), serde_json::json!(sec));
            }
        }
        if let Some(view_count) = video_details.get("viewCount").and_then(|v| v.as_str()) {
            extra_map.insert("view_count".to_string(), serde_json::json!(view_count));
        }
        if let Some(micro) = json
            .get("microformat")
            .and_then(|m| m.get("playerMicroformatRenderer"))
        {
            if let Some(up_date) = micro.get("uploadDate").and_then(|u| u.as_str()) {
                extra_map.insert("upload_date".to_string(), serde_json::json!(up_date));
            }
            if let Some(cat) = micro.get("category").and_then(|c| c.as_str()) {
                extra_map.insert("category".to_string(), serde_json::json!(cat));
            }
        }

        builder = builder.extra_metadata(serde_json::Value::Object(extra_map));

        if is_drm {
            // Se tiver DRM identificado e nenhum formato decodificável, marca disponibilidade
            builder = builder.availability(ResourceAvailability::Unavailable(
                "Widevine DRM".to_string(),
            ));
        }

        builder.build()
    }

    /// Executa o parsing offline de um payload JSON de `/youtubei/v1/browse` para Playlists e Canais.
    pub fn parse_browse_response(
        &self,
        json: &Value,
        canonical_url: &CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let platform_id = PlatformId::parse("youtube")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let extractor_id = self.descriptor.id.clone();

        // 1. Extrair Header da Playlist
        let header = json
            .get("header")
            .and_then(|h| h.get("playlistHeaderRenderer"));
        let playlist_title = header
            .and_then(|h| h.get("title"))
            .and_then(|t| t.get("simpleText"))
            .and_then(|s| s.as_str())
            .or_else(|| {
                json.get("metadata")
                    .and_then(|m| m.get("playlistMetadataRenderer"))
                    .and_then(|p| p.get("title"))
                    .and_then(|t| t.as_str())
            })
            .unwrap_or("YouTube Playlist")
            .to_string();

        let url_list_id = extract_query_param(canonical_url.as_str(), "list");
        let playlist_id_str = header
            .and_then(|h| h.get("playlistId"))
            .and_then(|p| p.as_str())
            .or(url_list_id.as_deref())
            .unwrap_or("playlist_content");

        let content_id = ContentId::parse(playlist_id_str)
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;

        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id.clone(), extractor_id.clone(), content_id)
            .canonical_url(canonical_url.clone())
            .kind(MediaKind::Playlist)
            .title(playlist_title);

        if let Some(owner) = header
            .and_then(|h| h.get("ownerText"))
            .and_then(|o| o.get("runs"))
            .and_then(|r| r.as_array())
            .and_then(|arr| arr.first())
            .and_then(|item| item.get("text"))
            .and_then(|t| t.as_str())
        {
            let owner_url = CanonicalUrl::parse(&format!("https://www.youtube.com/@{owner}")).ok();
            builder = builder.creator(CreatorInfo {
                id: Some(owner.to_string()),
                name: owner.to_string(),
                url: owner_url,
            });
        }

        // 2. Extrair vídeos filhos (suporta tanto playlistVideoRenderer quanto lockupViewModel)
        let mut extracted_videos: Vec<(String, String)> = Vec::new();
        collect_playlist_videos(json, &mut extracted_videos);

        for (idx, (v_id, v_title)) in extracted_videos.into_iter().enumerate() {
            if let (Ok(child_cid), Ok(child_url)) = (
                ContentId::parse(&v_id),
                CanonicalUrl::parse(&format!("https://www.youtube.com/watch?v={v_id}")),
            ) {
                let child_res = ResolvedResource {
                    schema_version:
                        savor_domain::resource::DEFAULT_RESOLVED_RESOURCE_SCHEMA_VERSION,
                    identity: ResourceIdentity::new(
                        platform_id.clone(),
                        extractor_id.clone(),
                        child_cid,
                    ),
                    canonical_url: child_url,
                    kind: MediaKind::Video,
                    title: v_title,
                    creator: None,
                    collection: Some(CollectionInfo {
                        name: playlist_id_str.to_string(),
                        id: Some(playlist_id_str.to_string()),
                        index: Some((idx + 1) as u64),
                        total_items: None,
                    }),
                    formats: Vec::new(),
                    thumbnails: Vec::new(),
                    subtitles: Vec::new(),
                    chapters: Vec::new(),
                    children: Vec::new(),
                    availability: ResourceAvailability::Available,
                    drm: DrmInfo::none(),
                    extra_metadata: serde_json::json!({}),
                };
                builder = builder.add_child(child_res);
            }
        }

        builder.build()
    }
}

fn extract_continuation_token(value: &Value) -> Option<String> {
    match value {
        Value::Object(map) => {
            if let Some(token) = map
                .get("continuationCommand")
                .and_then(|c| c.get("token"))
                .and_then(|t| t.as_str())
                .filter(|t| !t.is_empty())
            {
                return Some(token.to_string());
            }
            for child in map.values() {
                if let Some(found) = extract_continuation_token(child) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(found) = extract_continuation_token(item) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn collect_playlist_videos(value: &Value, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) => {
            if let Some(video_renderer) = map.get("playlistVideoRenderer") {
                if let Some(v_id) = video_renderer.get("videoId").and_then(|v| v.as_str()) {
                    if is_valid_youtube_id(v_id) && !out.iter().any(|(id, _)| id == v_id) {
                        let v_title = video_renderer
                            .get("title")
                            .and_then(|t| t.get("runs"))
                            .and_then(|r| r.as_array())
                            .and_then(|arr| arr.first())
                            .and_then(|item| item.get("text"))
                            .and_then(|t| t.as_str())
                            .unwrap_or("Video")
                            .to_string();
                        out.push((v_id.to_string(), v_title));
                    }
                }
            }
            if let Some(lockup) = map.get("lockupViewModel") {
                if let Some(v_id) = lockup.get("contentId").and_then(|v| v.as_str()) {
                    if is_valid_youtube_id(v_id) && !out.iter().any(|(id, _)| id == v_id) {
                        let v_title = lockup
                            .get("metadata")
                            .and_then(|m| m.get("lockupMetadataViewModel"))
                            .and_then(|m| m.get("title"))
                            .and_then(|t| t.get("content"))
                            .and_then(|c| c.as_str())
                            .unwrap_or("Video")
                            .to_string();
                        out.push((v_id.to_string(), v_title));
                    }
                }
            }
            for child in map.values() {
                collect_playlist_videos(child, out);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_playlist_videos(item, out);
            }
        }
        _ => {}
    }
}

#[async_trait]
impl Extractor for YouTubeExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let url_str = url.as_str();
        let host = match extract_host(url_str) {
            Some(h) => h,
            None => return MatchScore::None,
        };

        if !is_youtube_host(host) {
            return MatchScore::None;
        }

        if host.eq_ignore_ascii_case("youtu.be") {
            return MatchScore::Exact(100);
        }

        if let Some(parsed) = Self::parse_url_type(url) {
            match parsed {
                YouTubeUrlType::Video(_)
                | YouTubeUrlType::Shorts(_)
                | YouTubeUrlType::Live(_)
                | YouTubeUrlType::Embed(_)
                | YouTubeUrlType::Music(_)
                | YouTubeUrlType::Playlist(_) => MatchScore::Exact(100),
                YouTubeUrlType::Channel(_) => MatchScore::High(90),
            }
        } else {
            MatchScore::High(80)
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let parsed_type = Self::parse_url_type(&url).ok_or_else(|| {
            ExtractError::UnsupportedUrl(format!(
                "URL não reconhecida pelo YouTubeExtractor: {}",
                url.as_str()
            ))
        })?;
        let video_id = match parsed_type {
            YouTubeUrlType::Video(id)
            | YouTubeUrlType::Shorts(id)
            | YouTubeUrlType::Live(id)
            | YouTubeUrlType::Embed(id)
            | YouTubeUrlType::Music(id) => id,
            YouTubeUrlType::Playlist(list_id) => {
                let first_page = fetch_innertube_browse_playlist(&ctx, &list_id).await?;
                let mut resource = self.parse_browse_response(&first_page, &url)?;
                let mut seen_tokens = std::collections::HashSet::new();
                let mut next_token = extract_continuation_token(&first_page);
                let mut pages_fetched = 1usize;
                const MAX_PLAYLIST_PAGES: usize = 50;
                let mut incomplete_reason: Option<String> = None;

                while let Some(token) = next_token {
                    if !seen_tokens.insert(token.clone()) {
                        break;
                    }
                    if pages_fetched >= MAX_PLAYLIST_PAGES {
                        incomplete_reason = Some(format!(
                            "limite de {MAX_PLAYLIST_PAGES} páginas atingido; há mais vídeos não lidos"
                        ));
                        break;
                    }
                    let next_page = match fetch_innertube_browse_continuation(&ctx, &token).await {
                        Ok(page) => page,
                        Err(err) => {
                            incomplete_reason = Some(format!(
                                "falha ao ler a página {} da playlist: {err}",
                                pages_fetched + 1
                            ));
                            break;
                        }
                    };
                    pages_fetched += 1;
                    let mut page_videos = Vec::new();
                    collect_playlist_videos(&next_page, &mut page_videos);
                    let mut added_any = false;
                    for (v_id, v_title) in page_videos {
                        if resource
                            .children
                            .iter()
                            .any(|c| c.identity.content_id.as_str() == v_id)
                        {
                            continue;
                        }
                        if let (Ok(child_cid), Ok(child_url)) = (
                            ContentId::parse(&v_id),
                            CanonicalUrl::parse(&format!("https://www.youtube.com/watch?v={v_id}")),
                        ) {
                            let idx = (resource.children.len() + 1) as u64;
                            resource.children.push(ResolvedResource {
                                schema_version:
                                    savor_domain::resource::DEFAULT_RESOLVED_RESOURCE_SCHEMA_VERSION,
                                identity: ResourceIdentity::new(
                                    resource.identity.platform_id.clone(),
                                    resource.identity.extractor_id.clone(),
                                    child_cid,
                                ),
                                canonical_url: child_url,
                                kind: MediaKind::Video,
                                title: v_title,
                                creator: None,
                                collection: Some(CollectionInfo {
                                    name: list_id.clone(),
                                    id: Some(list_id.clone()),
                                    index: Some(idx),
                                    total_items: None,
                                }),
                                formats: Vec::new(),
                                thumbnails: Vec::new(),
                                subtitles: Vec::new(),
                                chapters: Vec::new(),
                                children: Vec::new(),
                                availability: ResourceAvailability::Available,
                                drm: DrmInfo::none(),
                                extra_metadata: serde_json::json!({}),
                            });
                            added_any = true;
                        }
                    }
                    if !added_any {
                        break;
                    }
                    next_token = extract_continuation_token(&next_page);
                }

                if let Some(reason) = incomplete_reason {
                    mark_playlist_incomplete(&mut resource, reason);
                }
                return Ok(resource);
            }
            YouTubeUrlType::Channel(_) => {
                return Err(ExtractError::UnsupportedUrl(
                    "Online channel resolution is not connected yet".to_string(),
                ));
            }
        };
        let player_response = fetch_player_response(&ctx, &url, &video_id).await?;
        self.parse_player_response(&player_response, &url)
    }

    async fn refresh_media_url(
        &self,
        ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        let video_id = request.resource_identity.content_id.as_str();
        let page_url = CanonicalUrl::parse(&format!("https://www.youtube.com/watch?v={video_id}"))
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let player_response = fetch_player_response(&ctx, &page_url, video_id).await?;
        let resource = self.parse_player_response(&player_response, &page_url)?;
        let format = resource
            .formats
            .iter()
            .find(|format| format.format_id == request.format_id)
            .ok_or_else(|| {
                ExtractError::ExtractionFailed(
                    "The requested format is no longer available".to_string(),
                )
            })?;
        let media_url = format.url.clone().ok_or_else(|| {
            ExtractError::ExtractionFailed("The refreshed format has no media URL".to_string())
        })?;
        Ok(RefreshedMedia::new(media_url).with_header("Referer", "https://www.youtube.com/"))
    }
}

/// Chave em `extra_metadata` que avisa que a playlist foi lida só em parte.
pub const PLAYLIST_INCOMPLETE_KEY: &str = "playlist_incomplete";

/// Marca a playlist como incompleta, para quem consome avisar o usuário em vez de calar.
fn mark_playlist_incomplete(resource: &mut ResolvedResource, reason: String) {
    let value = serde_json::Value::String(reason);
    match resource.extra_metadata.as_object_mut() {
        Some(map) => {
            map.insert(PLAYLIST_INCOMPLETE_KEY.to_string(), value);
        }
        None => {
            resource.extra_metadata = serde_json::json!({ PLAYLIST_INCOMPLETE_KEY: value });
        }
    }
}

const INNERTUBE_PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const INNERTUBE_BROWSE_URL: &str = "https://www.youtube.com/youtubei/v1/browse?prettyPrint=false";

async fn fetch_innertube_browse_playlist(
    ctx: &ExtractContext<'_>,
    list_id: &str,
) -> Result<Value, ExtractError> {
    let browse_id = if list_id.starts_with("VL") {
        list_id.to_string()
    } else {
        format!("VL{list_id}")
    };
    let payload = serde_json::json!({
        "browseId": browse_id,
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20250312.01.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });
    post_innertube_browse(ctx, &payload).await
}

async fn fetch_innertube_browse_continuation(
    ctx: &ExtractContext<'_>,
    continuation: &str,
) -> Result<Value, ExtractError> {
    let payload = serde_json::json!({
        "continuation": continuation,
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20250312.01.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });
    post_innertube_browse(ctx, &payload).await
}

async fn post_innertube_browse(
    ctx: &ExtractContext<'_>,
    payload: &Value,
) -> Result<Value, ExtractError> {
    let body = serde_json::to_vec(payload)
        .map_err(|e| ExtractError::ExtractionFailed(format!("Innertube serialize error: {e}")))?;
    let mut request = ExtractorHttpRequest::post(INNERTUBE_BROWSE_URL, body)
        .with_header("content-type", "application/json")
        .with_header(
            "user-agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
        )
        .with_header("x-youtube-client-name", "1")
        .with_header("x-youtube-client-version", "2.20250312.01.00");
    if let Some(cookie_header) = ctx.cookies.cookie_header_for_url(INNERTUBE_BROWSE_URL) {
        if !cookie_header.is_empty() {
            request = request.with_header("cookie", cookie_header);
        }
    }
    if let Some(timeout) = ctx.timeout {
        request = request.with_timeout(timeout);
    }
    let response = ctx.http.post(request).await?;
    if response.status_code == 429 {
        return Err(ExtractError::Core(SavorError::rate_limit(
            "YOUTUBE_RATE_LIMITED",
            "YouTube rate limit atingido (HTTP 429)",
        )));
    }
    if response.status_code == 401 {
        return Err(ExtractError::AuthenticationRequired(
            "YouTube requires authentication for this playlist".to_string(),
        ));
    }
    if !response.is_success() {
        return Err(ExtractError::ExtractionFailed(format!(
            "YouTube Innertube browse responded HTTP {}",
            response.status_code
        )));
    }
    serde_json::from_slice(&response.body).map_err(|_| {
        ExtractError::ExtractionFailed("YouTube Innertube browse returned invalid JSON".to_string())
    })
}

struct InnertubeClientSpec {
    user_agent: &'static str,
    client_name_header: &'static str,
    client_version: &'static str,
    client_json: fn() -> Value,
}

/// Ordem de tentativa dos clientes Innertube.
///
/// O VISIONOS vem primeiro: em 25/11/2026 ele entrega URLs diretas até 4K sem PO Token e sem
/// desafio JS do player (é o cliente padrão "sem JS" do yt-dlp 2026.11.23). Exige a identidade
/// de visitante (`VISITOR_DATA` da página do vídeo); sem ela o YouTube responde LOGIN_REQUIRED.
/// Vídeos "made for kids" não saem por ele (UNPLAYABLE): para esses vem o IOS_PRODUCER, também
/// sem PO Token e sem JS (1080p provado em 25/11/2026). ANDROID/IOS e a página HTML seguem como
/// reserva (360p muxed).
fn innertube_clients() -> [InnertubeClientSpec; 4] {
    [
        InnertubeClientSpec {
            user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
            client_name_header: "101",
            client_version: "1.02",
            client_json: || {
                serde_json::json!({
                    "clientName": "VISIONOS",
                    "clientVersion": "1.02",
                    "deviceMake": "Apple",
                    "deviceModel": "RealityDevice17,1",
                    "osName": "visionOS",
                    "osVersion": "26.5.23O471",
                    "hl": "en",
                    "gl": "US"
                })
            },
        },
        InnertubeClientSpec {
            user_agent:
                "com.google.ios.youtubeproducer/0.147.945 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
            client_name_header: "92",
            client_version: "0.147.945",
            client_json: || {
                serde_json::json!({
                    "clientName": "IOS_PRODUCER",
                    "clientVersion": "0.147.945",
                    "deviceMake": "Apple",
                    "deviceModel": "iPhone16,2",
                    "osName": "iPhone",
                    "osVersion": "18.3.2.22D82",
                    "hl": "en",
                    "gl": "US"
                })
            },
        },
        InnertubeClientSpec {
            user_agent: "com.google.android.youtube/20.10.38 (Linux; U; Android 14) gzip",
            client_name_header: "3",
            client_version: "20.10.38",
            client_json: || {
                serde_json::json!({
                    "clientName": "ANDROID",
                    "clientVersion": "20.10.38",
                    "androidSdkVersion": 34,
                    "hl": "en",
                    "gl": "US"
                })
            },
        },
        InnertubeClientSpec {
            user_agent:
                "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
            client_name_header: "5",
            client_version: "20.10.4",
            client_json: || {
                serde_json::json!({
                    "clientName": "IOS",
                    "clientVersion": "20.10.4",
                    "deviceMake": "Apple",
                    "deviceModel": "iPhone16,2",
                    "osName": "iPhone",
                    "osVersion": "18.3.2.22D82",
                    "hl": "en",
                    "gl": "US"
                })
            },
        },
    ]
}

fn has_direct_media_or_manifest(json: &Value) -> bool {
    let Some(streaming) = json.get("streamingData") else {
        return false;
    };
    if streaming
        .get("hlsManifestUrl")
        .and_then(|v| v.as_str())
        .is_some()
        || streaming
            .get("dashManifestUrl")
            .and_then(|v| v.as_str())
            .is_some()
    {
        return true;
    }
    let has_url_in = |key: &str| {
        streaming
            .get(key)
            .and_then(|v| v.as_array())
            .is_some_and(|arr| {
                arr.iter()
                    .any(|item| item.get("url").and_then(|u| u.as_str()).is_some())
            })
    };
    has_url_in("formats") || has_url_in("adaptiveFormats")
}

async fn fetch_innertube_player(
    ctx: &ExtractContext<'_>,
    video_id: &str,
    spec: &InnertubeClientSpec,
    visitor_data: Option<&str>,
) -> Result<Value, ExtractError> {
    let mut client = (spec.client_json)();
    if let (Some(visitor), Some(obj)) = (visitor_data, client.as_object_mut()) {
        obj.insert(
            "visitorData".to_string(),
            Value::String(visitor.to_string()),
        );
    }
    let payload = serde_json::json!({
        "videoId": video_id,
        "context": {
            "client": client
        },
        "contentCheckOk": true,
        "racyCheckOk": true
    });
    let body = serde_json::to_vec(&payload)
        .map_err(|e| ExtractError::ExtractionFailed(format!("Innertube serialize error: {e}")))?;
    let mut request = ExtractorHttpRequest::post(INNERTUBE_PLAYER_URL, body)
        .with_header("content-type", "application/json")
        .with_header("user-agent", spec.user_agent)
        .with_header("x-youtube-client-name", spec.client_name_header)
        .with_header("x-youtube-client-version", spec.client_version);
    if let Some(visitor) = visitor_data {
        request = request.with_header("x-goog-visitor-id", visitor);
    }
    if let Some(cookie_header) = ctx.cookies.cookie_header_for_url(INNERTUBE_PLAYER_URL) {
        if !cookie_header.is_empty() {
            request = request.with_header("cookie", cookie_header);
        }
    }
    if let Some(timeout) = ctx.timeout {
        request = request.with_timeout(timeout);
    }
    let response = ctx.http.post(request).await?;
    if response.status_code == 429 {
        return Err(ExtractError::Core(SavorError::rate_limit(
            "YOUTUBE_RATE_LIMITED",
            "YouTube rate limit atingido (HTTP 429)",
        )));
    }
    if response.status_code == 401 {
        return Err(ExtractError::AuthenticationRequired(
            "YouTube requires authentication for this content".to_string(),
        ));
    }
    if !response.is_success() {
        return Err(ExtractError::ExtractionFailed(format!(
            "YouTube Innertube responded HTTP {}",
            response.status_code
        )));
    }
    serde_json::from_slice(&response.body).map_err(|_| {
        ExtractError::ExtractionFailed("YouTube Innertube returned invalid JSON".to_string())
    })
}

async fn fetch_player_response(
    ctx: &ExtractContext<'_>,
    url: &CanonicalUrl,
    video_id: &str,
) -> Result<Value, ExtractError> {
    // A página do vídeo é lida primeiro: dá a identidade de visitante que o VISIONOS exige e
    // serve de reserva (ytInitialPlayerResponse) se nenhum cliente Innertube entregar mídia.
    let page = fetch_watch_page(ctx, url).await;
    let visitor_data = page.as_deref().ok().and_then(extract_visitor_data);
    let page_player = || -> Result<Value, ExtractError> {
        match &page {
            Ok(html) => extract_json_object_after(html, "ytInitialPlayerResponse"),
            Err(err) => Err(clone_extract_error(err)),
        }
    };

    let mut last_innertube: Option<Value> = None;
    for spec in &innertube_clients() {
        match fetch_innertube_player(ctx, video_id, spec, visitor_data.as_deref()).await {
            Ok(json) => {
                if has_direct_media_or_manifest(&json) {
                    return Ok(json);
                }
                let status = json
                    .get("playabilityStatus")
                    .and_then(|p| p.get("status"))
                    .and_then(|s| s.as_str())
                    .unwrap_or("OK");
                if status == "ERROR" {
                    return Ok(json);
                }
                last_innertube = Some(json);
            }
            Err(ExtractError::Core(err)) if err.code.as_str() == "EXTRACT_HTTP_UNAVAILABLE" => {
                break;
            }
            Err(err @ ExtractError::AuthenticationRequired(_)) => return Err(err),
            Err(ExtractError::Core(err))
                if err.category == savor_domain::errors::ErrorCategory::RateLimit =>
            {
                return Err(ExtractError::Core(err));
            }
            Err(_) => {}
        }
    }

    // Fallback para a página HTML pública (ytInitialPlayerResponse)
    if let Ok(html_json) = page_player() {
        if has_direct_media_or_manifest(&html_json) || last_innertube.is_none() {
            return Ok(html_json);
        }
    }

    if let Some(json) = last_innertube {
        return Ok(json);
    }

    page_player()
}

/// Copia o erro da leitura da página para devolvê-lo mais de uma vez (o `ExtractError` não é `Clone`).
fn clone_extract_error(err: &ExtractError) -> ExtractError {
    match err {
        ExtractError::Core(core) => ExtractError::Core(core.clone()),
        ExtractError::AuthenticationRequired(msg) => {
            ExtractError::AuthenticationRequired(msg.clone())
        }
        ExtractError::ExtractionFailed(msg) => ExtractError::ExtractionFailed(msg.clone()),
        ExtractError::UnsupportedUrl(msg) => ExtractError::UnsupportedUrl(msg.clone()),
        ExtractError::DrmProtected(msg) => ExtractError::DrmProtected(msg.clone()),
        ExtractError::RegistryConflict(msg) => ExtractError::RegistryConflict(msg.clone()),
    }
}

/// Lê a identidade de visitante (`VISITOR_DATA`) do `ytcfg` da página do vídeo.
fn extract_visitor_data(html: &str) -> Option<String> {
    const MARKER: &str = "\"VISITOR_DATA\":\"";
    let start = html.find(MARKER)? + MARKER.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    let value = &rest[..end];
    let valid = !value.is_empty()
        && value.len() <= 1024
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'%' | b'-' | b'_' | b'=' | b'.'));
    valid.then(|| value.to_string())
}

async fn fetch_watch_page(
    ctx: &ExtractContext<'_>,
    url: &CanonicalUrl,
) -> Result<String, ExtractError> {
    let mut request = ExtractorHttpRequest::get(url.as_str())
        .with_header("accept", "text/html,application/xhtml+xml")
        .with_header("accept-language", "pt-BR,pt;q=0.9,en;q=0.8");
    if let Some(cookie_header) = ctx.cookies.cookie_header_for_url(url.as_str()) {
        if !cookie_header.is_empty() {
            request = request.with_header("cookie", cookie_header);
        }
    }
    if let Some(user_agent) = ctx.user_agent {
        request = request.with_header("user-agent", user_agent);
    }
    if let Some(timeout) = ctx.timeout {
        request = request.with_timeout(timeout);
    }
    let response = ctx.http.get(request).await?;
    if response.status_code == 429 {
        return Err(ExtractError::Core(SavorError::rate_limit(
            "YOUTUBE_RATE_LIMITED",
            "YouTube rate limit atingido (HTTP 429)",
        )));
    }
    if response.status_code == 401 {
        return Err(ExtractError::AuthenticationRequired(
            "YouTube requires authentication for this content".to_string(),
        ));
    }
    if !response.is_success() {
        return Err(ExtractError::ExtractionFailed(format!(
            "YouTube responded HTTP {}",
            response.status_code
        )));
    }
    String::from_utf8(response.body).map_err(|_| {
        ExtractError::ExtractionFailed("YouTube returned a non-UTF-8 player page".to_string())
    })
}

fn extract_json_object_after(html: &str, marker: &str) -> Result<Value, ExtractError> {
    let marker_index = html.find(marker).ok_or_else(|| {
        ExtractError::ExtractionFailed(
            "YouTube did not expose player data on the public page".to_string(),
        )
    })?;
    let after_marker = &html[marker_index + marker.len()..];
    let object_start = after_marker.find('{').ok_or_else(|| {
        ExtractError::ExtractionFailed("YouTube player data is malformed".to_string())
    })?;
    let json = &after_marker[object_start..];
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (index, byte) in json.bytes().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.checked_sub(1).ok_or_else(|| {
                    ExtractError::ExtractionFailed("YouTube player data is malformed".to_string())
                })?;
                if depth == 0 {
                    return serde_json::from_str(&json[..=index]).map_err(|_| {
                        ExtractError::ExtractionFailed(
                            "YouTube player data is not valid JSON".to_string(),
                        )
                    });
                }
            }
            _ => {}
        }
    }
    Err(ExtractError::ExtractionFailed(
        "YouTube player data ended before the JSON object closed".to_string(),
    ))
}

/// Helper para converter objeto individual de formato do Innertube para `MediaFormat`.
fn parse_single_format(fmt_obj: &Value) -> Option<MediaFormat> {
    let itag = fmt_obj.get("itag")?.as_u64()?.to_string();
    let url_str = fmt_obj.get("url")?.as_str()?;
    let media_url = MediaUrl::parse(url_str).ok()?;

    let mime_type = fmt_obj.get("mimeType")?.as_str()?;
    let is_audio = mime_type.starts_with("audio/");
    let ext = if is_audio {
        if mime_type.contains("opus") || mime_type.contains("webm") {
            "webm"
        } else {
            "m4a"
        }
    } else if mime_type.contains("webm") {
        "webm"
    } else {
        "mp4"
    };

    let media_kind = if is_audio {
        MediaKind::Audio
    } else {
        MediaKind::Video
    };

    let mut format = MediaFormat::new(&itag, ext, media_kind, Protocol::Direct);
    format.url = Some(media_url);

    if let (Some(w), Some(h)) = (
        fmt_obj.get("width").and_then(|v| v.as_u64()),
        fmt_obj.get("height").and_then(|v| v.as_u64()),
    ) {
        format.resolution = Some(Resolution {
            width: w as u32,
            height: h as u32,
        });
        format.quality_score = h as i32;
    }

    if let Some(bitrate_num) = fmt_obj.get("bitrate").and_then(|b| b.as_u64()) {
        format.bitrate = Some(Bitrate::from_bps(bitrate_num));
        if format.quality_score == 0 {
            format.quality_score = (bitrate_num / 1000) as i32;
        }
    }

    if let Some(fps) = fmt_obj.get("fps").and_then(|f| f.as_f64()) {
        format.frame_rate = Some(FrameRate::new(fps as f32));
    }

    if let Some(len_str) = fmt_obj.get("contentLength").and_then(|c| c.as_str()) {
        if let Ok(bytes) = len_str.parse::<u64>() {
            format.byte_count = Some(ByteCount::from_bytes(bytes));
        }
    }

    if let Some(q_label) = fmt_obj.get("qualityLabel").and_then(|q| q.as_str()) {
        format.quality_label = Some(q_label.to_string());
    }

    // Codecs
    if let Some(codecs_part) = mime_type.split("codecs=\"").nth(1) {
        let codecs = codecs_part.split('"').next().unwrap_or("");
        if is_audio {
            format.acodec = Some(codecs.to_string());
        } else if codecs.contains(',') {
            let mut parts = codecs.split(',');
            format.vcodec = parts.next().map(|s| s.trim().to_string());
            format.acodec = parts.next().map(|s| s.trim().to_string());
        } else {
            format.vcodec = Some(codecs.to_string());
        }
    }

    Some(format)
}

/// Helper para verificar se um ID do YouTube é válido (11 caracteres alfanuméricos/hífen/underscore).
fn is_valid_youtube_id(id: &str) -> bool {
    id.len() == 11
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Helper para extrair o host de uma URL.
fn extract_host(url_str: &str) -> Option<&str> {
    let without_scheme = if let Some(pos) = url_str.find("://") {
        &url_str[pos + 3..]
    } else {
        url_str
    };
    let host_and_port = without_scheme.split('/').next()?.split('?').next()?;
    let host = host_and_port.split(':').next()?;
    Some(host)
}

/// Helper para verificar se um hostname pertence aos domínios oficiais do YouTube.
fn is_youtube_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == "youtu.be" || h == "youtube.com" || h.ends_with(".youtube.com")
}

/// Helper para extrair parâmetro de query de uma URL.
fn extract_query_param(url: &str, param_name: &str) -> Option<String> {
    let without_fragment = url.split('#').next().unwrap_or(url);
    let query_string = without_fragment.split('?').nth(1)?;
    for pair in query_string.split('&') {
        let mut parts = pair.split('=');
        if let (Some(k), Some(v)) = (parts.next(), parts.next()) {
            if k == param_name {
                let clean_v = v.split('&').next().unwrap_or(v);
                return Some(clean_v.to_string());
            }
        }
    }
    None
}
