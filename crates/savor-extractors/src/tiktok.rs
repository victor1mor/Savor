#![deny(unsafe_code)]

//! Extrator oficial soberano para o TikTok (Vídeos públicos, Modo Foto/Carrossel e links curtos).

use std::collections::{BTreeMap, HashMap, HashSet};

use async_trait::async_trait;
use serde_json::Value;

use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{
    CreatorInfo, DrmInfo, DrmType, MediaKind, Protocol, ResourceAvailability, Subtitle, Thumbnail,
};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::{Bitrate, ByteCount, Resolution};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};

const DEFAULT_USER_AGENT: &str = "Savor/1.0";
/// Chave em `extra_metadata` quando cookies de sessão expiraram e o extrator recuou para modo anônimo.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do TikTok não valem mais (sessão vencida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "os cookies do TikTok não valem mais (sessão vencida); exporte de novo";
const TIKTOK_SESSION_COOKIE_NAMES: [&str; 3] = ["sessionid", "sessionid_ss", "sid_tt"];

/// Tipo classificado de URL do TikTok.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TikTokUrlType {
    /// Vídeo individual de usuário (`/@<username>/video/<video_id>`).
    Video(String, String),
    /// Post de fotos / modo slide (`/@<username>/photo/<photo_id>`).
    Photo(String, String),
    /// Link curto móvel (`vm.tiktok.com/<short_id>`, `vt.tiktok.com/<short_id>` ou `/t/<short_id>`).
    ShortLink(String),
    /// Link curto compartilhado (`t.tiktok.com/...`).
    ShareLink(String),
    /// Perfil público de usuário (`/@<username>`).
    Profile(String),
    /// Trilha de áudio ou som original (`/music/<slug>-<music_id>`).
    Music(String, String),
    /// Tag ou hashtag temática (`/tag/<tag_name>`).
    Tag(String),
    /// Coleção pública (`/@<username>/collection/<slug>-<id>`).
    Collection(String, String),
    /// Transmissão ao vivo aberta (`/@<username>/live` ou `/live/<room_id>`).
    Live(String),
    /// Embed player (`/embed/<video_id>` ou `/embed/v2/<video_id>`).
    Embed(String),
}

/// Extrator soberano para TikTok.
#[derive(Debug, Clone)]
pub struct TikTokExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for TikTokExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl TikTokExtractor {
    /// Cria uma nova instância do `TikTokExtractor` validando identificadores e domínios.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("tiktok")?;
        let supported_hosts = [
            "tiktok.com",
            "www.tiktok.com",
            "m.tiktok.com",
            "vm.tiktok.com",
            "vt.tiktok.com",
            "t.tiktok.com",
        ]
        .into_iter()
        .map(HostKey::parse)
        .collect::<SavorResult<Vec<_>>>()?;

        let descriptor =
            ExtractorDescriptor::new(extractor_id, "TikTok Extractor", "1.0.0", supported_hosts);

        Ok(Self { descriptor })
    }

    /// Cria uma nova instância do `TikTokExtractor`.
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "TikTok Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Classifica e extrai a rota e identidade canônica de uma URL do TikTok.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<TikTokUrlType> {
        let url_str = url.as_str();
        let host = extract_host(url_str)?;
        if !is_tiktok_host(host) {
            return None;
        }

        // 1. Links curtos vm.tiktok.com / vt.tiktok.com
        if host.eq_ignore_ascii_case("vm.tiktok.com") || host.eq_ignore_ascii_case("vt.tiktok.com")
        {
            let path = extract_path_segment(url_str, 1);
            let cleaned = path
                .split(['?', '#'])
                .next()
                .unwrap_or(&path)
                .trim_matches('/');
            if !cleaned.is_empty() {
                return Some(TikTokUrlType::ShortLink(cleaned.to_string()));
            }
            return None;
        }

        // 2. Links t.tiktok.com
        if host.eq_ignore_ascii_case("t.tiktok.com") {
            let path = extract_path_segment(url_str, 1);
            let cleaned = path
                .split(['?', '#'])
                .next()
                .unwrap_or(&path)
                .trim_matches('/');
            if !cleaned.is_empty() {
                return Some(TikTokUrlType::ShareLink(cleaned.to_string()));
            }
            return None;
        }

        let without_query = url_str.split(['?', '#']).next().unwrap_or(url_str);
        let path = without_query.split("://").nth(1).unwrap_or(without_query);
        let segments: Vec<&str> = path.split('/').skip(1).filter(|s| !s.is_empty()).collect();

        if segments.is_empty() {
            return None;
        }

        let first = segments[0];

        // 3. Links curtos www.tiktok.com/t/<short_id>
        if first.eq_ignore_ascii_case("t") {
            if let Some(&short_id) = segments.get(1) {
                let cleaned = short_id.trim_matches('/');
                if !cleaned.is_empty() {
                    return Some(TikTokUrlType::ShortLink(cleaned.to_string()));
                }
            }
        }

        // 4. Rotas com @username: /@username/video/<id>, /@username/photo/<id>, /@username/collection/<slug>-<id>, /@username/live, /@username
        if first.starts_with('@') {
            let raw_user = first.trim_start_matches('@');
            let username = if raw_user.is_empty() { "_" } else { raw_user }.to_string();

            if let Some(&second) = segments.get(1) {
                if second.eq_ignore_ascii_case("video") {
                    if let Some(&video_id) = segments.get(2) {
                        let vid = video_id.trim_matches('/');
                        if is_valid_tiktok_id(vid) {
                            return Some(TikTokUrlType::Video(username, vid.to_string()));
                        }
                    }
                } else if second.eq_ignore_ascii_case("photo") {
                    if let Some(&photo_id) = segments.get(2) {
                        let pid = photo_id.trim_matches('/');
                        if is_valid_tiktok_id(pid) {
                            return Some(TikTokUrlType::Photo(username, pid.to_string()));
                        }
                    }
                } else if second.eq_ignore_ascii_case("collection") && !raw_user.is_empty() {
                    if let Some(&slug_and_id) = segments.get(2) {
                        let trimmed = slug_and_id.trim_matches('/');
                        let cid = trimmed
                            .rfind('-')
                            .map(|idx| &trimmed[idx + 1..])
                            .unwrap_or(trimmed);
                        if !cid.is_empty() {
                            return Some(TikTokUrlType::Collection(username, cid.to_string()));
                        }
                    }
                } else if second.eq_ignore_ascii_case("live") && !raw_user.is_empty() {
                    return Some(TikTokUrlType::Live(username));
                }
            } else if !raw_user.is_empty() {
                return Some(TikTokUrlType::Profile(username));
            }
        }

        // 5. Embed: /embed/<id> ou /embed/v2/<id>
        if first.eq_ignore_ascii_case("embed") {
            if let Some(&second) = segments.get(1) {
                if second.eq_ignore_ascii_case("v2") {
                    if let Some(&video_id) = segments.get(2) {
                        let vid = video_id.trim_matches('/');
                        if is_valid_tiktok_id(vid) {
                            return Some(TikTokUrlType::Embed(vid.to_string()));
                        }
                    }
                } else {
                    let vid = second.trim_matches('/');
                    if is_valid_tiktok_id(vid) {
                        return Some(TikTokUrlType::Embed(vid.to_string()));
                    }
                }
            }
        }

        // 6. Música / Som: /music/<slug>-<id>
        if first.eq_ignore_ascii_case("music") {
            if let Some(&slug_and_id) = segments.get(1) {
                let trimmed = slug_and_id.trim_matches('/');
                if let Some(last_dash) = trimmed.rfind('-') {
                    let slug = &trimmed[..last_dash];
                    let music_id = &trimmed[last_dash + 1..];
                    if is_valid_tiktok_id(music_id) || !music_id.is_empty() {
                        return Some(TikTokUrlType::Music(slug.to_string(), music_id.to_string()));
                    }
                } else if is_valid_tiktok_id(trimmed) {
                    return Some(TikTokUrlType::Music(
                        "original-sound".to_string(),
                        trimmed.to_string(),
                    ));
                }
            }
        }

        // 7. Tag / Hashtag: /tag/<name>
        if first.eq_ignore_ascii_case("tag") {
            if let Some(&tag_name) = segments.get(1) {
                let cleaned = tag_name.trim_matches('/');
                if !cleaned.is_empty() {
                    return Some(TikTokUrlType::Tag(cleaned.to_string()));
                }
            }
        }

        // 8. Live direta por ID: /live/<room_id> ou /share/live/<room_id>
        if first.eq_ignore_ascii_case("live") {
            if let Some(&room_id) = segments.get(1) {
                let cleaned = room_id.trim_matches('/');
                if !cleaned.is_empty() {
                    return Some(TikTokUrlType::Live(cleaned.to_string()));
                }
            }
        } else if first.eq_ignore_ascii_case("share")
            && segments
                .get(1)
                .is_some_and(|s| s.eq_ignore_ascii_case("live"))
        {
            if let Some(&room_id) = segments.get(2) {
                let cleaned = room_id.trim_matches('/');
                if !cleaned.is_empty() {
                    return Some(TikTokUrlType::Live(cleaned.to_string()));
                }
            }
        }

        None
    }

    /// Executa o parsing offline de uma resposta JSON de item de mídia (SSR `__UNIVERSAL_DATA_FOR_REHYDRATION__` ou Web API) do TikTok.
    pub fn parse_item_detail_response(
        &self,
        json: &Value,
        canonical_url: &CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        self.parse_item_detail_with_headers(json, canonical_url, None)
    }

    fn parse_item_detail_with_headers(
        &self,
        json: &Value,
        canonical_url: &CanonicalUrl,
        media_headers: Option<&HashMap<String, String>>,
    ) -> Result<ResolvedResource, ExtractError> {
        let video_detail = json
            .get("__DEFAULT_SCOPE__")
            .and_then(|d| d.get("webapp.video-detail"));

        // 1. Verificação de statusCode (dentro de webapp.video-detail ou na raiz)
        let status_code = video_detail
            .and_then(|v| v.get("statusCode").and_then(|s| s.as_i64()))
            .or_else(|| json.get("statusCode").and_then(|s| s.as_i64()))
            .or_else(|| json.get("status_code").and_then(|s| s.as_i64()));

        if let Some(code) = status_code {
            if code != 0 {
                let msg = video_detail
                    .and_then(|v| v.get("statusMsg").and_then(|m| m.as_str()))
                    .or_else(|| json.get("statusMsg").and_then(|m| m.as_str()))
                    .or_else(|| json.get("status_msg").and_then(|m| m.as_str()))
                    .or_else(|| json.get("message").and_then(|m| m.as_str()))
                    .unwrap_or("Erro retornado pelo TikTok");

                return Err(classify_tiktok_status_error(code, msg));
            }
        }

        // 2. Localização do nó principal itemStruct
        let item_struct = video_detail
            .and_then(|v| v.get("itemInfo"))
            .and_then(|i| i.get("itemStruct"))
            .or_else(|| json.get("itemInfo").and_then(|i| i.get("itemStruct")))
            .or_else(|| json.get("itemStruct"))
            .or_else(|| {
                json.get("data")
                    .and_then(|d| d.get("itemInfo"))
                    .and_then(|i| i.get("itemStruct"))
            })
            .or_else(|| {
                json.get("ItemModule")
                    .and_then(|m| m.as_object())
                    .and_then(|obj| obj.values().next())
            })
            .or_else(|| {
                if json.get("id").is_some()
                    && (json.get("video").is_some() || json.get("imagePost").is_some())
                {
                    Some(json)
                } else {
                    None
                }
            });

        let item = item_struct.ok_or_else(|| {
            ExtractError::ExtractionFailed(
                "Estrutura do item não encontrada no payload do TikTok".to_string(),
            )
        })?;

        // 3. Verificação de privacidade / restrição de conteúdo
        let has_media_nodes = has_playable_media_nodes(item);

        if item
            .get("privateItem")
            .and_then(|p| p.as_bool())
            .unwrap_or(false)
            && !has_media_nodes
        {
            return Err(ExtractError::AuthenticationRequired(
                "Este vídeo do TikTok é privado e requer autenticação com permissão do autor"
                    .to_string(),
            ));
        }
        if item
            .get("isContentClassified")
            .and_then(|c| c.as_bool())
            .unwrap_or(false)
            && !has_playable_video_or_images(item)
        {
            return Err(ExtractError::AuthenticationRequired(
                "Este conteúdo do TikTok possui restrição de idade/classificação e exige login"
                    .to_string(),
            ));
        }

        let item_id = item
            .get("id")
            .and_then(|id| id.as_str())
            .or_else(|| item.get("itemId").and_then(|id| id.as_str()))
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                ExtractError::ExtractionFailed("Item do TikTok sem identificador".to_string())
            })?;

        let platform_id = PlatformId::parse("tiktok")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let extractor_id = self.descriptor.id.clone();
        let content_id = ContentId::parse(item_id)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;

        let image_post_node = item
            .get("imagePost")
            .filter(|v| v.is_object())
            .or_else(|| item.get("image_post_info").filter(|v| v.is_object()));

        let description = item
            .get("desc")
            .and_then(|d| d.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let image_post_title = image_post_node
            .and_then(|p| p.get("title"))
            .and_then(|t| t.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let share_meta_desc = video_detail
            .and_then(|v| v.get("shareMeta"))
            .and_then(|m| m.get("desc"))
            .and_then(|d| d.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let title = description
            .or(image_post_title)
            .or(share_meta_desc)
            .map(str::to_string)
            .unwrap_or_else(|| format!("TikTok {item_id}"));

        let is_image_post = image_post_node
            .and_then(|p| p.get("images"))
            .and_then(|i| i.as_array())
            .is_some_and(|arr| !arr.is_empty());

        let media_kind = if is_image_post {
            MediaKind::Gallery
        } else {
            MediaKind::Video
        };

        // Detecção de DRM (nunca contornada — ADR-0009)
        let mut drm_info = DrmInfo::none();
        if let Some(drm_val) = item
            .get("drm_type")
            .or_else(|| item.get("drmType"))
            .or_else(|| item.get("video").and_then(|v| v.get("drm_type")))
            .or_else(|| item.get("video").and_then(|v| v.get("drmType")))
            .and_then(|d| d.as_str())
        {
            let drm_type = match drm_val.to_lowercase().as_str() {
                "widevine" => DrmType::Widevine,
                "fairplay" => DrmType::FairPlay,
                "playready" => DrmType::PlayReady,
                "clearkey" => DrmType::Clearkey,
                _ => DrmType::Unknown(drm_val.to_string()),
            };
            drm_info =
                DrmInfo::protected(drm_type, Some(format!("TikTok {drm_val} DRM detectado")));
        }
        let is_drm = drm_info.is_protected;

        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id.clone(), extractor_id.clone(), content_id)
            .canonical_url(canonical_url.clone())
            .kind(media_kind)
            .drm(drm_info)
            .title(&title);

        // Autor / Criador
        let mut author_unique_id = String::new();
        let mut creator_info: Option<CreatorInfo> = None;
        if let Some(author) = item.get("author") {
            let unique_id = author
                .get("uniqueId")
                .and_then(|u| u.as_str())
                .or_else(|| author.get("unique_id").and_then(|u| u.as_str()))
                .unwrap_or("")
                .to_string();
            author_unique_id = unique_id.clone();

            let nickname = author
                .get("nickname")
                .and_then(|n| n.as_str())
                .unwrap_or(&unique_id)
                .to_string();

            let author_id = author
                .get("id")
                .and_then(|id| id.as_str())
                .map(|s| s.to_string());

            let creator_url = if !unique_id.is_empty() {
                CanonicalUrl::parse(&format!("https://www.tiktok.com/@{unique_id}")).ok()
            } else {
                None
            };

            let info = CreatorInfo {
                id: author_id,
                name: if !nickname.is_empty() {
                    nickname
                } else {
                    unique_id
                },
                url: creator_url,
            };
            creator_info = Some(info.clone());
            builder = builder.creator(info);
        }

        // Miniaturas do vídeo
        if let Some(video_obj) = item.get("video") {
            let cover_res = match (
                video_obj.get("width").and_then(|w| w.as_u64()),
                video_obj.get("height").and_then(|h| h.as_u64()),
            ) {
                (Some(w), Some(h)) if w > 0 && h > 0 => Some(Resolution::new(w as u32, h as u32)),
                _ => None,
            };
            for (field, thumb_id, res) in [
                ("cover", "cover", cover_res),
                ("originCover", "origin_cover", None),
                ("dynamicCover", "dynamic_cover", None),
            ] {
                if let Some(url_str) = video_obj
                    .get(field)
                    .and_then(|c| c.as_str())
                    .filter(|s| !s.is_empty())
                {
                    let normalized = normalize_proto_relative_url(url_str);
                    if let Ok(media_url) = MediaUrl::parse(&normalized) {
                        builder = builder.add_thumbnail(Thumbnail {
                            url: media_url,
                            resolution: res,
                            id: Some(thumb_id.to_string()),
                        });
                    }
                }
            }
        }

        // Legendas / Closed Captions (item.subtitles[] ou video.subtitleInfos[])
        for sub in extract_subtitles_from_item(item) {
            builder = builder.add_subtitle(sub);
        }

        // Modo Foto (Gallery) ou Vídeo
        if is_image_post {
            let images_arr = image_post_node
                .and_then(|p| p.get("images"))
                .and_then(|i| i.as_array())
                .ok_or_else(|| {
                    ExtractError::ExtractionFailed(
                        "Post de fotos do TikTok sem lista de imagens".to_string(),
                    )
                })?;

            let image_headers = media_headers.map(referer_and_ua_only);
            let owner_handle = if author_unique_id.is_empty() {
                "_"
            } else {
                author_unique_id.as_str()
            };

            for (idx, img_node) in images_arr.iter().enumerate() {
                let slide_idx = idx + 1;
                let child_id_str = format!("{item_id}_slide_{slide_idx:02}");
                let child_content_id = ContentId::parse(&child_id_str).map_err(|e| {
                    ExtractError::ExtractionFailed(format!(
                        "ContentId inválido para slide {slide_idx}: {e}"
                    ))
                })?;

                let child_url_str = format!(
                    "https://www.tiktok.com/@{owner_handle}/photo/{item_id}#slide_{slide_idx:02}"
                );
                let child_canonical_url =
                    CanonicalUrl::parse(&child_url_str).unwrap_or_else(|_| canonical_url.clone());

                let mut child_builder = ResolvedResourceBuilder::new()
                    .identity(platform_id.clone(), extractor_id.clone(), child_content_id)
                    .canonical_url(child_canonical_url)
                    .kind(MediaKind::Image)
                    .title(format!("{title} - Foto {slide_idx:02}"));

                if let Some(ref creator) = creator_info {
                    child_builder = child_builder.creator(creator.clone());
                }

                let width = img_node
                    .get("imageWidth")
                    .and_then(|w| w.as_u64())
                    .map(|w| w as u32);
                let height = img_node
                    .get("imageHeight")
                    .and_then(|h| h.as_u64())
                    .map(|h| h as u32);
                let res = match (width, height) {
                    (Some(w), Some(h)) if w > 0 && h > 0 => Some(Resolution::new(w, h)),
                    _ => None,
                };

                let mut slide_formats_count = 0usize;
                if let Some(url_list) = img_node
                    .get("imageURL")
                    .and_then(|u| u.get("urlList"))
                    .and_then(|l| l.as_array())
                {
                    for (u_idx, u_val) in url_list.iter().enumerate() {
                        if let Some(url_str) = u_val.as_str().filter(|s| !s.is_empty()) {
                            let normalized = normalize_proto_relative_url(url_str);
                            if is_broken_tiktok_page_media_url(&normalized) {
                                continue;
                            }
                            if let Ok(media_url) = MediaUrl::parse(&normalized) {
                                let ext = infer_image_ext(&normalized);
                                let mut format = MediaFormat::new(
                                    format!("slide-{slide_idx:02}-variant-{}", u_idx + 1),
                                    ext,
                                    MediaKind::Image,
                                    Protocol::Direct,
                                );
                                format.url = Some(media_url);
                                format.resolution = res;
                                format.quality_score = res.map(|r| r.height as i32).unwrap_or(1080);
                                format.quality_label =
                                    res.map(|r| format!("{}x{}", r.width, r.height));
                                format.http_headers = image_headers.clone();
                                child_builder = child_builder.add_format(format);
                                slide_formats_count += 1;
                            }
                        }
                    }
                }

                if slide_formats_count == 0 {
                    return Err(ExtractError::ExtractionFailed(format!(
                        "Slide {slide_idx} do modo foto do TikTok não possui URL de imagem válida"
                    )));
                }

                builder = builder.add_child(child_builder.build()?);
            }
        } else if let Some(video_obj) = item.get("video") {
            let video_formats = extract_video_formats(video_obj, media_headers);
            if video_formats.is_empty() && !is_drm {
                return Err(ExtractError::ExtractionFailed(
                    "Post de vídeo do TikTok não retornou URLs de vídeo reproduzíveis".to_string(),
                ));
            }
            for fmt in video_formats {
                builder = builder.add_format(fmt);
            }
        }

        // Trilha de Áudio / Música de Fundo (presente tanto em vídeos quanto no modo foto)
        if let Some(music_obj) = item.get("music") {
            if let Some(play_url_str) = music_obj
                .get("playUrl")
                .and_then(|p| p.as_str())
                .filter(|s| !s.is_empty())
            {
                let normalized = normalize_proto_relative_url(play_url_str);
                if !is_broken_tiktok_page_media_url(&normalized) {
                    if let Ok(media_url) = MediaUrl::parse(&normalized) {
                        let (ext, acodec) = infer_audio_ext_and_codec(&normalized);
                        let mut audio_format = MediaFormat::new(
                            "audio-music-track",
                            ext,
                            MediaKind::Audio,
                            Protocol::Direct,
                        );
                        audio_format.url = Some(media_url);
                        audio_format.acodec = Some(acodec.to_string());
                        audio_format.quality_score = 192;
                        audio_format.quality_label = Some("Audio Track".to_string());
                        audio_format.http_headers = media_headers.cloned();
                        builder = builder.add_format(audio_format);
                    }
                }
            }
        }

        if is_drm {
            builder = builder.availability(ResourceAvailability::Unavailable(
                "TikTok DRM detectado".to_string(),
            ));
        }

        builder.build()
    }
}

#[async_trait]
impl Extractor for TikTokExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let url_str = url.as_str();
        let host = match extract_host(url_str) {
            Some(h) => h,
            None => return MatchScore::None,
        };

        if !is_tiktok_host(host) {
            return MatchScore::None;
        }

        if host.eq_ignore_ascii_case("vm.tiktok.com")
            || host.eq_ignore_ascii_case("vt.tiktok.com")
            || host.eq_ignore_ascii_case("t.tiktok.com")
        {
            return MatchScore::Exact(100);
        }

        if let Some(parsed) = Self::parse_url_type(url) {
            match parsed {
                TikTokUrlType::Video(_, _)
                | TikTokUrlType::Photo(_, _)
                | TikTokUrlType::ShortLink(_)
                | TikTokUrlType::ShareLink(_)
                | TikTokUrlType::Music(_, _)
                | TikTokUrlType::Tag(_)
                | TikTokUrlType::Collection(_, _)
                | TikTokUrlType::Live(_)
                | TikTokUrlType::Embed(_) => MatchScore::Exact(100),
                TikTokUrlType::Profile(_) => MatchScore::High(90),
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
                "URL não reconhecida pelo TikTokExtractor: {}",
                url.as_str()
            ))
        })?;

        match parsed_type {
            TikTokUrlType::Profile(_) => Err(ExtractError::UnsupportedUrl(
                "Extração de perfil do TikTok ainda não suportado".to_string(),
            )),
            TikTokUrlType::Music(_, _) => Err(ExtractError::UnsupportedUrl(
                "Extração de página de música/som do TikTok ainda não suportado".to_string(),
            )),
            TikTokUrlType::Tag(_) => Err(ExtractError::UnsupportedUrl(
                "Extração de hashtag do TikTok ainda não suportado".to_string(),
            )),
            TikTokUrlType::Collection(_, _) => Err(ExtractError::UnsupportedUrl(
                "Extração de coleção do TikTok ainda não suportado".to_string(),
            )),
            TikTokUrlType::Live(_) => Err(ExtractError::UnsupportedUrl(
                "Extração de live do TikTok ainda não suportado".to_string(),
            )),
            TikTokUrlType::ShortLink(_) | TikTokUrlType::ShareLink(_) => {
                self.resolve_short_link(&ctx, &url).await
            }
            TikTokUrlType::Video(user, id) => {
                self.fetch_and_parse_video(&ctx, &url, &user, &id).await
            }
            TikTokUrlType::Photo(user, id) => {
                self.fetch_and_parse_video(&ctx, &url, &user, &id).await
            }
            TikTokUrlType::Embed(id) => self.fetch_and_parse_video(&ctx, &url, "_", &id).await,
        }
    }

    async fn refresh_media_url(
        &self,
        ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        let content_id = request.resource_identity.content_id.as_str();
        let page_url =
            CanonicalUrl::parse(&format!("https://www.tiktok.com/@_/video/{content_id}"))
                .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;

        let resource = self
            .fetch_and_parse_video(&ctx, &page_url, "_", content_id)
            .await?;

        let format = resource
            .formats
            .iter()
            .find(|f| f.format_id == request.format_id)
            .or_else(|| {
                resource.formats.iter().find(|f| {
                    f.media_kind == MediaKind::Video && f.format_id != "video-watermarked"
                })
            })
            .or_else(|| resource.formats.first())
            .ok_or_else(|| {
                ExtractError::ExtractionFailed(
                    "O formato solicitado não está mais disponível no TikTok".to_string(),
                )
            })?;

        let media_url = format.url.clone().ok_or_else(|| {
            ExtractError::ExtractionFailed("O formato renovado não possui URL de mídia".to_string())
        })?;

        let mut refreshed = RefreshedMedia::new(media_url);
        if let Some(ref headers) = format.http_headers {
            refreshed.headers = headers.clone();
        }
        Ok(refreshed)
    }
}

impl TikTokExtractor {
    async fn resolve_short_link(
        &self,
        ctx: &ExtractContext<'_>,
        short_url: &CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let empty_cookies = BTreeMap::new();
        let (resp, retried_without_session) =
            match fetch_tiktok_page_once(ctx, short_url.as_str(), &empty_cookies, false).await {
                Ok(resp) => (resp, false),
                Err(PageFetchError::Other(err)) => return Err(err),
                Err(PageFetchError::SessionRejected) => {
                    match fetch_tiktok_page_once(ctx, short_url.as_str(), &empty_cookies, true)
                        .await
                    {
                        Ok(resp) => (resp, true),
                        Err(PageFetchError::Other(err @ ExtractError::DrmProtected(_))) => {
                            return Err(err);
                        }
                        Err(_) => return Err(cookies_expired_auth_error()),
                    }
                }
            };

        let page_cookies = resp
            .header("set-cookie")
            .map(collect_set_cookies)
            .unwrap_or_default();

        let final_canonical = CanonicalUrl::parse(&resp.final_url).map_err(|e| {
            if retried_without_session {
                cookies_expired_auth_error()
            } else {
                ExtractError::ExtractionFailed(format!(
                    "URL final inválida após redirecionamento do TikTok: {e}"
                ))
            }
        })?;

        let Some(redirected_type) = Self::parse_url_type(&final_canonical) else {
            return Err(if retried_without_session {
                cookies_expired_auth_error()
            } else {
                ExtractError::ExtractionFailed(
                    "Link curto do TikTok não redirecionou para um vídeo ou post de fotos válido"
                        .to_string(),
                )
            });
        };

        match redirected_type {
            TikTokUrlType::Video(user, id) => {
                let html = String::from_utf8_lossy(&resp.body);
                if let Some(ud_json) = extract_universal_data_json(&html) {
                    if ud_json
                        .get("__DEFAULT_SCOPE__")
                        .and_then(|d| d.get("webapp.video-detail"))
                        .and_then(|v| v.get("itemInfo"))
                        .and_then(|i| i.get("itemStruct"))
                        .is_some()
                    {
                        let headers =
                            build_media_headers(ctx, &resp.final_url, resp.header("set-cookie"));
                        let canonical_video = CanonicalUrl::parse(&format!(
                            "https://www.tiktok.com/@{user}/video/{id}"
                        ))
                        .unwrap_or(final_canonical);
                        return finalize_parsed_resource(
                            self.parse_item_detail_with_headers(
                                &ud_json,
                                &canonical_video,
                                Some(&headers),
                            ),
                            retried_without_session,
                        );
                    }
                }
                let canonical_video =
                    CanonicalUrl::parse(&format!("https://www.tiktok.com/@{user}/video/{id}"))
                        .unwrap_or(final_canonical);
                self.fetch_and_parse_video_with_state(
                    ctx,
                    &canonical_video,
                    &user,
                    &id,
                    &page_cookies,
                    retried_without_session,
                )
                .await
            }
            TikTokUrlType::Photo(user, id) => {
                let canonical_photo =
                    CanonicalUrl::parse(&format!("https://www.tiktok.com/@{user}/photo/{id}"))
                        .unwrap_or(final_canonical);
                self.fetch_and_parse_video_with_state(
                    ctx,
                    &canonical_photo,
                    &user,
                    &id,
                    &page_cookies,
                    retried_without_session,
                )
                .await
            }
            TikTokUrlType::Embed(id) => {
                self.fetch_and_parse_video_with_state(
                    ctx,
                    &final_canonical,
                    "_",
                    &id,
                    &page_cookies,
                    retried_without_session,
                )
                .await
            }
            TikTokUrlType::Profile(_)
            | TikTokUrlType::Music(_, _)
            | TikTokUrlType::Tag(_)
            | TikTokUrlType::Collection(_, _)
            | TikTokUrlType::Live(_) => Err(ExtractError::UnsupportedUrl(
                "Link curto do TikTok redirecionou para um tipo de página ainda não suportado"
                    .to_string(),
            )),
            TikTokUrlType::ShortLink(_) | TikTokUrlType::ShareLink(_) => {
                Err(ExtractError::ExtractionFailed(
                    "Link curto do TikTok redirecionou novamente para outro link curto".to_string(),
                ))
            }
        }
    }

    async fn fetch_and_parse_video(
        &self,
        ctx: &ExtractContext<'_>,
        canonical_url: &CanonicalUrl,
        user: &str,
        id: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        let empty_cookies = BTreeMap::new();
        self.fetch_and_parse_video_with_state(ctx, canonical_url, user, id, &empty_cookies, false)
            .await
    }

    async fn fetch_and_parse_video_with_state(
        &self,
        ctx: &ExtractContext<'_>,
        canonical_url: &CanonicalUrl,
        user: &str,
        id: &str,
        seed_page_cookies: &BTreeMap<String, String>,
        already_retried_without_session: bool,
    ) -> Result<ResolvedResource, ExtractError> {
        let handle = if user.is_empty() { "_" } else { user };
        // TikTok só embute `webapp.video-detail` na rota `/video/<id>` (mesmo para posts `/photo/<id>`).
        let fetch_url = format!("https://www.tiktok.com/@{handle}/video/{id}");

        let (resp, retried_without_session) = match fetch_tiktok_page_once(
            ctx,
            &fetch_url,
            seed_page_cookies,
            already_retried_without_session,
        )
        .await
        {
            Ok(resp) => (resp, already_retried_without_session),
            Err(PageFetchError::Other(err)) => {
                return if already_retried_without_session
                    && !matches!(err, ExtractError::DrmProtected(_))
                {
                    Err(cookies_expired_auth_error())
                } else {
                    Err(err)
                };
            }
            Err(PageFetchError::SessionRejected) => {
                match fetch_tiktok_page_once(ctx, &fetch_url, seed_page_cookies, true).await {
                    Ok(resp) => (resp, true),
                    Err(PageFetchError::Other(err @ ExtractError::DrmProtected(_))) => {
                        return Err(err);
                    }
                    Err(_) => return Err(cookies_expired_auth_error()),
                }
            }
        };

        let html = String::from_utf8_lossy(&resp.body);
        let ud_json = match extract_universal_data_json(&html) {
            Some(json) => json,
            None => {
                return Err(if retried_without_session {
                    cookies_expired_auth_error()
                } else {
                    ExtractError::ExtractionFailed(
                        "Dados __UNIVERSAL_DATA_FOR_REHYDRATION__ não encontrados na página do TikTok"
                            .to_string(),
                    )
                });
            }
        };

        let mut merged_set_cookies = seed_page_cookies.clone();
        if let Some(raw_sc) = resp.header("set-cookie") {
            merged_set_cookies.extend(collect_set_cookies(raw_sc));
        }
        let headers = build_media_headers_from_map(ctx, &resp.final_url, &merged_set_cookies);
        finalize_parsed_resource(
            self.parse_item_detail_with_headers(&ud_json, canonical_url, Some(&headers)),
            retried_without_session,
        )
    }
}

// ---------------------------------------------------------------------------
// Transporte HTTP real, cookies Netscape escopados e detecção de bloqueios
// ---------------------------------------------------------------------------

enum PageFetchError {
    SessionRejected,
    Other(ExtractError),
}

impl From<ExtractError> for PageFetchError {
    fn from(err: ExtractError) -> Self {
        Self::Other(err)
    }
}

fn finalize_parsed_resource(
    parsed: Result<ResolvedResource, ExtractError>,
    retried_without_session: bool,
) -> Result<ResolvedResource, ExtractError> {
    match parsed {
        Ok(mut resource) => {
            if retried_without_session {
                mark_cookies_expired_warning(&mut resource);
            }
            Ok(resource)
        }
        Err(err @ ExtractError::DrmProtected(_)) => Err(err),
        Err(err) => {
            if retried_without_session {
                Err(cookies_expired_auth_error())
            } else {
                Err(err)
            }
        }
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

fn cookies_expired_auth_error() -> ExtractError {
    ExtractError::AuthenticationRequired(COOKIES_EXPIRED_ERROR_MSG.to_string())
}

fn is_redirect_limit_error(err: &ExtractError) -> bool {
    matches!(err, ExtractError::Core(core) if core.code.as_str() == "REDIRECT_LIMIT")
}

fn is_tiktok_cookie_scope_url(url: &str) -> bool {
    extract_host(url).is_some_and(is_tiktok_host)
}

fn is_session_cookie_name(name: &str) -> bool {
    TIKTOK_SESSION_COOKIE_NAMES
        .iter()
        .any(|target| name.eq_ignore_ascii_case(target))
}

fn parse_cookie_header_into(header: &str, out: &mut BTreeMap<String, String>) {
    for part in header.split(';') {
        let trimmed = part.trim();
        if let Some((name, val)) = trimmed.split_once('=') {
            let name = name.trim();
            let val = val.trim();
            if !name.is_empty() && !val.is_empty() {
                out.insert(name.to_string(), val.to_string());
            }
        }
    }
}

fn merge_cookies_for_url(
    ctx: &ExtractContext<'_>,
    url: &str,
    page_cookies: &BTreeMap<String, String>,
    strip_session: bool,
) -> BTreeMap<String, String> {
    let mut merged = page_cookies.clone();
    if is_tiktok_cookie_scope_url(url) {
        if let Some(user_header) = ctx.cookies.cookie_header_for_url(url) {
            parse_cookie_header_into(&user_header, &mut merged);
        }
    }
    if strip_session {
        merged.retain(|name, _| !is_session_cookie_name(name));
    }
    merged
}

fn user_has_session_cookie(ctx: &ExtractContext<'_>, url: &str) -> bool {
    if !is_tiktok_cookie_scope_url(url) {
        return false;
    }
    let Some(header) = ctx.cookies.cookie_header_for_url(url) else {
        return false;
    };
    let mut parsed = BTreeMap::new();
    parse_cookie_header_into(&header, &mut parsed);
    parsed.keys().any(|name| is_session_cookie_name(name))
}

fn format_cookie_header(cookies: &BTreeMap<String, String>) -> String {
    cookies
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ")
}

async fn fetch_tiktok_page_once(
    ctx: &ExtractContext<'_>,
    url: &str,
    page_cookies: &BTreeMap<String, String>,
    strip_session: bool,
) -> Result<savor_extractor_sdk::ExtractorHttpResponse, PageFetchError> {
    let user_agent = ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT);
    let session_active = !strip_session && user_has_session_cookie(ctx, url);

    let mut req = ExtractorHttpRequest::get(url)
        .with_header("user-agent", user_agent)
        .with_header("accept", "text/html,application/xhtml+xml")
        .with_header("accept-language", "en-US,en;q=0.9");
    let merged_cookies = merge_cookies_for_url(ctx, url, page_cookies, strip_session);
    if !merged_cookies.is_empty() {
        req = req.with_header("cookie", format_cookie_header(&merged_cookies));
    }
    if let Some(timeout) = ctx.timeout {
        req = req.with_timeout(timeout);
    }

    let resp = match ctx.http.get(req).await {
        Ok(resp) => resp,
        Err(err) => {
            if session_active && is_redirect_limit_error(&err) {
                return Err(PageFetchError::SessionRejected);
            }
            return Err(PageFetchError::Other(err));
        }
    };

    if resp.status_code == 429 {
        return Err(PageFetchError::Other(rate_limited_error(
            "TikTok rate limit atingido (HTTP 429)",
        )));
    }
    if is_login_redirect(&resp.final_url) {
        if session_active {
            return Err(PageFetchError::SessionRejected);
        }
        return Err(PageFetchError::Other(ExtractError::AuthenticationRequired(
            "TikTok exigiu login para acessar este conteúdo".to_string(),
        )));
    }
    if resp.status_code == 404 {
        return Err(PageFetchError::Other(ExtractError::ExtractionFailed(
            "Vídeo não encontrado ou removido no TikTok (HTTP 404)".to_string(),
        )));
    }
    if !resp.is_success() {
        return Err(PageFetchError::Other(ExtractError::ExtractionFailed(
            format!(
                "TikTok respondeu HTTP {} ao carregar a página",
                resp.status_code
            ),
        )));
    }

    let html = String::from_utf8_lossy(&resp.body);
    if is_antibot_challenge_html(&html) {
        return Err(PageFetchError::Other(antibot_challenge_error()));
    }

    Ok(resp)
}

fn has_playable_video_or_images(item: &Value) -> bool {
    let has_video = item.get("video").is_some_and(|v| {
        v.is_object()
            && (v
                .get("bitrateInfo")
                .or_else(|| v.get("bitrate"))
                .and_then(|b| b.as_array())
                .is_some_and(|arr| !arr.is_empty())
                || !extract_addr_urls(v.get("playAddr")).is_empty()
                || !extract_addr_urls(v.get("downloadAddr")).is_empty())
    });
    let has_images = item
        .get("imagePost")
        .or_else(|| item.get("image_post_info"))
        .and_then(|p| p.get("images"))
        .and_then(|i| i.as_array())
        .is_some_and(|arr| !arr.is_empty());
    has_video || has_images
}

fn has_playable_media_nodes(item: &Value) -> bool {
    item.get("video").is_some_and(|v| v.is_object())
        || item.get("imagePost").is_some_and(|p| p.is_object())
        || item.get("image_post_info").is_some_and(|p| p.is_object())
}

fn rate_limited_error(message: impl Into<String>) -> ExtractError {
    ExtractError::Core(SavorError::rate_limit("TIKTOK_RATE_LIMITED", message))
}

fn antibot_challenge_error() -> ExtractError {
    ExtractError::Core(SavorError::extract(
        "TIKTOK_ANTIBOT_CHALLENGE",
        "TikTok retornou desafio anti-robô (verificação WAF); o Savor não contorna desafios anti-robô",
    ))
}

fn ip_blocked_error() -> ExtractError {
    ExtractError::Core(SavorError::extract(
        "TIKTOK_IP_BLOCKED",
        "Acesso bloqueado pelo TikTok (IP bloqueado ou item indisponível, statusCode 10204)",
    ))
}

fn classify_tiktok_status_error(status_code: i64, msg: &str) -> ExtractError {
    let lower_msg = msg.to_ascii_lowercase();
    match status_code {
        10216 => ExtractError::AuthenticationRequired(format!(
            "Este post do TikTok é privado e exige login: {msg}"
        )),
        10222 => ExtractError::AuthenticationRequired(format!(
            "Esta conta do TikTok é privada e exige login: {msg}"
        )),
        10202 => ExtractError::AuthenticationRequired(format!(
            "Este item do TikTok é privado e exige login: {msg}"
        )),
        10201 => rate_limited_error(format!("Rate limit atingido no TikTok: {msg}")),
        10204 => {
            if lower_msg.contains("not exist") || lower_msg.contains("doesn't exist") {
                ExtractError::ExtractionFailed(format!("Item não encontrado no TikTok: {msg}"))
            } else {
                ip_blocked_error()
            }
        }
        _ => {
            if lower_msg.contains("verify") || lower_msg.contains("captcha") {
                antibot_challenge_error()
            } else if lower_msg.contains("private") {
                ExtractError::AuthenticationRequired(format!(
                    "Este item do TikTok é privado e exige login: {msg}"
                ))
            } else if lower_msg.contains("not exist")
                || lower_msg.contains("doesn't exist")
                || lower_msg.contains("removed")
                || lower_msg.contains("deleted")
            {
                ExtractError::ExtractionFailed(format!("Item não encontrado no TikTok: {msg}"))
            } else if lower_msg.contains("rate") || lower_msg.contains("limit") {
                rate_limited_error(format!("Rate limit atingido no TikTok: {msg}"))
            } else {
                ExtractError::ExtractionFailed(format!(
                    "Conteúdo indisponível no TikTok (código {status_code}): {msg}"
                ))
            }
        }
    }
}

fn is_login_redirect(final_url: &str) -> bool {
    let path = extract_url_path(final_url).to_ascii_lowercase();
    path == "/login" || path.starts_with("/login/")
}

fn is_antibot_challenge_html(html: &str) -> bool {
    if html.contains("__UNIVERSAL_DATA_FOR_REHYDRATION__") {
        return false;
    }
    html.contains("id=\"cs\"")
        || html.contains("id='cs'")
        || html.contains("_wafchallengeid")
        || html.contains("SlardarWAF")
        || html.contains("Please wait...")
}

fn extract_universal_data_json(html: &str) -> Option<Value> {
    let mut rest = html;
    while let Some(pos) = rest.find("<script") {
        let from_script = &rest[pos..];
        let gt = from_script.find('>')?;
        let open_tag = &from_script[..gt];
        let after_gt = &from_script[gt + 1..];
        let close = after_gt.find("</script>")?;
        if open_tag.contains("__UNIVERSAL_DATA_FOR_REHYDRATION__") {
            let json_str = after_gt[..close].trim();
            if let Ok(parsed) = serde_json::from_str::<Value>(json_str) {
                return Some(parsed);
            }
        }
        rest = &after_gt[close + 9..];
    }
    None
}

fn collect_set_cookies(header_value: &str) -> BTreeMap<String, String> {
    let mut jar = BTreeMap::new();
    for raw_line in header_value.split('\n') {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(pair) = line.split(';').next() {
            if let Some((name, val)) = pair.split_once('=') {
                let name = name.trim();
                let val = val.trim();
                if !name.is_empty() && !val.is_empty() {
                    jar.insert(name.to_string(), val.to_string());
                }
            }
        }
    }
    jar
}

fn build_media_headers(
    ctx: &ExtractContext<'_>,
    referer_url: &str,
    set_cookie_header: Option<&str>,
) -> HashMap<String, String> {
    let jar = set_cookie_header
        .map(collect_set_cookies)
        .unwrap_or_default();
    build_media_headers_from_map(ctx, referer_url, &jar)
}

fn build_media_headers_from_map(
    ctx: &ExtractContext<'_>,
    referer_url: &str,
    set_cookie_jar: &BTreeMap<String, String>,
) -> HashMap<String, String> {
    let mut headers = HashMap::new();
    headers.insert(
        "User-Agent".to_string(),
        ctx.user_agent.unwrap_or(DEFAULT_USER_AGENT).to_string(),
    );
    headers.insert("Referer".to_string(), referer_url.to_string());
    if !set_cookie_jar.is_empty() {
        let cookie_str = format_cookie_header(set_cookie_jar);
        headers.insert("Cookie".to_string(), cookie_str);
    }
    headers
}

fn referer_and_ua_only(headers: &HashMap<String, String>) -> HashMap<String, String> {
    headers
        .iter()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("cookie"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

// ---------------------------------------------------------------------------
// Extração de formatos, codecs, legendas e utilitários
// ---------------------------------------------------------------------------

fn normalize_vcodec(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("bytevc2") {
        "bytevc2".to_string()
    } else if lower.contains("bytevc1")
        || lower.contains("h265")
        || lower.contains("hvc1")
        || lower.contains("hevc")
    {
        "h265".to_string()
    } else if lower.is_empty() || lower.contains("h264") || lower.contains("avc1") {
        "h264".to_string()
    } else {
        lower
    }
}

fn parse_u64_flexible(val: Option<&Value>) -> Option<u64> {
    let val = val?;
    val.as_u64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

fn parse_url_key_codec_and_dim(url_key: &str) -> (Option<String>, Option<u32>) {
    // Formato típico: v12044gd0000..._bytevc1_1080p_1094429 ou ..._h264_540p_1071120
    let parts: Vec<&str> = url_key.split('_').collect();
    if parts.len() < 4 {
        return (None, None);
    }
    let res_part = parts[parts.len() - 2];
    let codec_part = parts[parts.len() - 3];
    let dim = res_part
        .strip_suffix('p')
        .and_then(|d| d.parse::<u32>().ok())
        .map(|d| if d == 540 { 576 } else { d });
    (Some(normalize_vcodec(codec_part)), dim)
}

fn normalize_proto_relative_url(raw: &str) -> String {
    if raw.starts_with("//") {
        format!("https:{raw}")
    } else {
        raw.to_string()
    }
}

fn is_broken_tiktok_page_media_url(url_str: &str) -> bool {
    extract_host(url_str).is_some_and(|h| h.eq_ignore_ascii_case("www.tiktok.com"))
}

fn infer_image_ext(url_str: &str) -> &'static str {
    let path = url_str.split(['?', '#']).next().unwrap_or(url_str);
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".webp") {
        "webp"
    } else if lower.ends_with(".png") {
        "png"
    } else {
        "jpg"
    }
}

fn infer_audio_ext_and_codec(url_str: &str) -> (&'static str, &'static str) {
    let lower = url_str.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or(&lower);
    if lower.contains("mime_type=audio_mp4") || path.ends_with(".m4a") {
        ("m4a", "aac")
    } else {
        ("mp3", "mp3")
    }
}

fn extract_video_formats(
    video_obj: &Value,
    media_headers: Option<&HashMap<String, String>>,
) -> Vec<MediaFormat> {
    let mut formats = Vec::new();
    let mut seen_urls = HashSet::new();
    let mut used_ids = HashSet::new();

    let base_w = parse_u64_flexible(video_obj.get("width")).map(|w| w as u32);
    let base_h = parse_u64_flexible(video_obj.get("height")).map(|h| h as u32);
    let base_res = match (base_w, base_h) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some(Resolution::new(w, h)),
        _ => None,
    };
    let ratio = match (base_w, base_h) {
        (Some(w), Some(h)) if w > 0 && h > 0 => f64::from(w) / f64::from(h),
        _ => 0.5625,
    };

    // 1. Variantes em bitrateInfo[] (web SSR) ou bitrate[] (legado)
    if let Some(bitrate_arr) = video_obj
        .get("bitrateInfo")
        .or_else(|| video_obj.get("bitrate"))
        .and_then(|b| b.as_array())
    {
        for entry in bitrate_arr {
            let gear_name = entry
                .get("GearName")
                .or_else(|| entry.get("gearName"))
                .and_then(|g| g.as_str())
                .unwrap_or("nowatermark");

            let bps = parse_u64_flexible(entry.get("Bitrate").or_else(|| entry.get("bitrate")));

            let play_addr = entry.get("PlayAddr").or_else(|| entry.get("playAddr"));
            let Some(play_obj) = play_addr else {
                continue;
            };

            let url_key = play_obj
                .get("UrlKey")
                .or_else(|| play_obj.get("urlKey"))
                .and_then(|k| k.as_str())
                .unwrap_or("");
            let (key_codec, key_dim) = parse_url_key_codec_and_dim(url_key);

            let raw_codec = entry
                .get("CodecType")
                .or_else(|| entry.get("codecType"))
                .and_then(|c| c.as_str())
                .unwrap_or("");
            let vcodec = if !raw_codec.is_empty() {
                normalize_vcodec(raw_codec)
            } else {
                key_codec.unwrap_or_else(|| "h264".to_string())
            };

            // ByteVC2 (H.266/VVC proprietário) é irreproduzível na maioria dos players
            if vcodec == "bytevc2" {
                continue;
            }

            let data_size = parse_u64_flexible(
                play_obj
                    .get("DataSize")
                    .or_else(|| play_obj.get("dataSize")),
            );

            let entry_w =
                parse_u64_flexible(play_obj.get("Width").or_else(|| play_obj.get("width")))
                    .map(|w| w as u32);
            let entry_h =
                parse_u64_flexible(play_obj.get("Height").or_else(|| play_obj.get("height")))
                    .map(|h| h as u32);

            let entry_res = match (entry_w, entry_h) {
                (Some(w), Some(h)) if w > 0 && h > 0 => Some(Resolution::new(w, h)),
                _ => match key_dim {
                    Some(dim) if ratio < 1.0 => {
                        let y = (f64::from(dim) / ratio) as u32;
                        Some(Resolution::new(dim, y - (y % 2)))
                    }
                    Some(dim) => {
                        let x = (f64::from(dim) * ratio) as u32;
                        Some(Resolution::new(x + (x % 2), dim))
                    }
                    None => base_res,
                },
            };

            let Some(url_list) = play_obj
                .get("UrlList")
                .or_else(|| play_obj.get("urlList"))
                .and_then(|l| l.as_array())
            else {
                continue;
            };

            let valid_url = url_list
                .iter()
                .filter_map(|u| u.as_str())
                .map(normalize_proto_relative_url)
                .find(|u| {
                    !u.is_empty()
                        && !is_broken_tiktok_page_media_url(u)
                        && MediaUrl::parse(u).is_ok()
                });

            let Some(chosen_url) = valid_url else {
                continue;
            };
            if !seen_urls.insert(chosen_url.clone()) {
                continue;
            }
            let Ok(media_url) = MediaUrl::parse(&chosen_url) else {
                continue;
            };

            let fmt_id = unique_format_id(&format!("video-{gear_name}"), &mut used_ids);
            let mut format = MediaFormat::new(fmt_id, "mp4", MediaKind::Video, Protocol::Direct);
            format.url = Some(media_url);
            format.vcodec = Some(vcodec);
            format.acodec = Some("aac".to_string());
            format.bitrate = bps.map(Bitrate::from_bps);
            format.byte_count = data_size.map(ByteCount::from_bytes);
            format.resolution = entry_res;
            format.quality_score = entry_res.map(|r| r.height as i32).unwrap_or(1080);
            format.quality_label = Some(gear_name.to_string());
            format.http_headers = media_headers.cloned();
            formats.push(format);
        }
    }

    // 2. Formato direto sem marca d'água (video.playAddr)
    let play_vcodec = video_obj
        .get("codecType")
        .and_then(|c| c.as_str())
        .map(normalize_vcodec)
        .unwrap_or_else(|| "h264".to_string());
    if play_vcodec != "bytevc2" {
        for raw_play in extract_addr_urls(video_obj.get("playAddr")) {
            let normalized = normalize_proto_relative_url(&raw_play);
            if is_broken_tiktok_page_media_url(&normalized) || !seen_urls.insert(normalized.clone())
            {
                continue;
            }
            if let Ok(media_url) = MediaUrl::parse(&normalized) {
                let fmt_id = unique_format_id("video-nowatermark-direct", &mut used_ids);
                let mut format =
                    MediaFormat::new(fmt_id, "mp4", MediaKind::Video, Protocol::Direct);
                format.url = Some(media_url);
                format.resolution = base_res;
                format.vcodec = Some(play_vcodec.clone());
                format.acodec = Some("aac".to_string());
                format.quality_score = base_res.map(|r| r.height as i32).unwrap_or(540);
                format.quality_label = Some("No Watermark Direct".to_string());
                format.http_headers = media_headers.cloned();
                formats.push(format);
                break;
            }
        }
    }

    // 3. Formato com marca d'água (video.downloadAddr) — mantido com prioridade mínima para nunca vencer dos sem marca d'água
    for raw_dl in extract_addr_urls(video_obj.get("downloadAddr")) {
        let normalized = normalize_proto_relative_url(&raw_dl);
        if is_broken_tiktok_page_media_url(&normalized) || !seen_urls.insert(normalized.clone()) {
            continue;
        }
        if let Ok(media_url) = MediaUrl::parse(&normalized) {
            let fmt_id = unique_format_id("video-watermarked", &mut used_ids);
            let mut format = MediaFormat::new(fmt_id, "mp4", MediaKind::Video, Protocol::Direct);
            format.url = Some(media_url);
            // Mantemos resolution = None e quality_score negativo para que select_best_direct_plan
            // sempre prefira qualquer variante sem marca d'água.
            format.vcodec = Some("h264".to_string());
            format.acodec = Some("aac".to_string());
            format.quality_score = -100;
            format.quality_label = Some("Watermarked".to_string());
            format.http_headers = media_headers.cloned();
            formats.push(format);
            break;
        }
    }

    formats
}

fn extract_addr_urls(val: Option<&Value>) -> Vec<String> {
    let Some(val) = val else {
        return Vec::new();
    };
    if let Some(s) = val.as_str() {
        return if s.is_empty() {
            Vec::new()
        } else {
            vec![s.to_string()]
        };
    }
    if let Some(arr) = val.as_array() {
        return arr
            .iter()
            .filter_map(|item| {
                item.as_str()
                    .or_else(|| item.get("src").and_then(|s| s.as_str()))
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
            .collect();
    }
    if let Some(list) = val
        .get("urlList")
        .or_else(|| val.get("UrlList"))
        .and_then(|l| l.as_array())
    {
        return list
            .iter()
            .filter_map(|u| u.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
    }
    Vec::new()
}

fn unique_format_id(base: &str, used: &mut HashSet<String>) -> String {
    if used.insert(base.to_string()) {
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}-{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

fn extract_subtitles_from_item(item: &Value) -> Vec<Subtitle> {
    let mut subtitles = Vec::new();

    if let Some(subtitles_arr) = item.get("subtitles").and_then(|s| s.as_array()) {
        for sub in subtitles_arr {
            if let Some(sub_url_str) = sub.get("url").and_then(|u| u.as_str()) {
                let normalized = normalize_proto_relative_url(sub_url_str);
                if let Ok(media_url) = MediaUrl::parse(&normalized) {
                    let lang = sub
                        .get("languageCode")
                        .and_then(|l| l.as_str())
                        .or_else(|| sub.get("language").and_then(|l| l.as_str()))
                        .unwrap_or("und")
                        .to_string();
                    let ext = sub
                        .get("format")
                        .and_then(|f| f.as_str())
                        .unwrap_or("vtt")
                        .to_string();
                    let is_auto = sub
                        .get("source")
                        .and_then(|s| s.as_str())
                        .is_some_and(|s| s.eq_ignore_ascii_case("ASR"));
                    subtitles.push(Subtitle {
                        url: media_url,
                        language: lang,
                        ext,
                        is_auto_generated: is_auto,
                    });
                }
            }
        }
    }

    if subtitles.is_empty() {
        if let Some(sub_infos) = item
            .get("video")
            .and_then(|v| v.get("subtitleInfos"))
            .and_then(|s| s.as_array())
        {
            for sub in sub_infos {
                if let Some(sub_url_str) = sub
                    .get("Url")
                    .or_else(|| sub.get("url"))
                    .and_then(|u| u.as_str())
                {
                    let normalized = normalize_proto_relative_url(sub_url_str);
                    if let Ok(media_url) = MediaUrl::parse(&normalized) {
                        let lang = sub
                            .get("LanguageCodeName")
                            .or_else(|| sub.get("languageCode"))
                            .and_then(|l| l.as_str())
                            .unwrap_or("und")
                            .to_string();
                        let raw_fmt = sub
                            .get("Format")
                            .or_else(|| sub.get("format"))
                            .and_then(|f| f.as_str())
                            .unwrap_or("webvtt");
                        let ext = match raw_fmt.to_ascii_lowercase().as_str() {
                            "webvtt" | "vtt" => "vtt".to_string(),
                            "srt" => "srt".to_string(),
                            other => other.to_string(),
                        };
                        let is_auto = sub
                            .get("Source")
                            .or_else(|| sub.get("source"))
                            .and_then(|s| s.as_str())
                            .is_some_and(|s| {
                                s.eq_ignore_ascii_case("ASR") || s.eq_ignore_ascii_case("MT")
                            });
                        subtitles.push(Subtitle {
                            url: media_url,
                            language: lang,
                            ext,
                            is_auto_generated: is_auto,
                        });
                    }
                }
            }
        }
    }

    subtitles
}

/// Extrai o host de uma URL de forma tolerante a maiúsculas/minúsculas.
fn extract_host(url_str: &str) -> Option<&str> {
    let without_scheme = url_str.split("://").nth(1)?;
    let authority = without_scheme.split('/').next()?;
    let host_only = authority.split(':').next()?;
    if host_only.is_empty() {
        None
    } else {
        Some(host_only)
    }
}

fn extract_url_path(raw_url: &str) -> &str {
    let without_query = raw_url.split(['?', '#']).next().unwrap_or(raw_url);
    let after_scheme = without_query.split("://").nth(1).unwrap_or(without_query);
    match after_scheme.find('/') {
        Some(idx) => &after_scheme[idx..],
        None => "/",
    }
}

/// Verifica se um host é um domínio oficial do TikTok.
fn is_tiktok_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("tiktok.com")
        || host.eq_ignore_ascii_case("www.tiktok.com")
        || host.eq_ignore_ascii_case("m.tiktok.com")
        || host.eq_ignore_ascii_case("vm.tiktok.com")
        || host.eq_ignore_ascii_case("vt.tiktok.com")
        || host.eq_ignore_ascii_case("t.tiktok.com")
        || host.ends_with(".tiktok.com")
}

/// Extrai um segmento de caminho específico (1-indexed após o host).
fn extract_path_segment(url_str: &str, index: usize) -> String {
    let without_scheme = url_str.split("://").nth(1).unwrap_or(url_str);
    let mut parts = without_scheme.split('/');
    parts.next();
    for (i, segment) in parts.enumerate() {
        if i + 1 == index {
            return segment.to_string();
        }
    }
    String::new()
}

/// Verifica se um identificador do TikTok é composto de 15 a 22 dígitos numéricos.
fn is_valid_tiktok_id(id: &str) -> bool {
    let len = id.len();
    (15..=22).contains(&len) && id.chars().all(|c| c.is_ascii_digit())
}
