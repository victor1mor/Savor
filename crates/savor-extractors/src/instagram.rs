#![deny(unsafe_code)]

//! Extrator oficial soberano para o Instagram (Posts, Carrosséis, Reels, IGTV, Stories, Destaques e Perfis).

use std::collections::{BTreeMap, HashSet};

use async_trait::async_trait;
use serde_json::Value;

use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{CreatorInfo, MediaKind, Protocol, Thumbnail};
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

/// Alfabeto padrão Base64 URL-safe utilizado pelo Instagram para shortcodes.
const INSTAGRAM_SHORTCODE_ALPHABET: &[u8] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

const INSTAGRAM_HOME_URL: &str = "https://www.instagram.com/";
const INSTAGRAM_GRAPHQL_URL: &str = "https://www.instagram.com/api/graphql";
const INSTAGRAM_APP_ID: &str = "936619743392459";
const INSTAGRAM_ASBD_ID: &str = "359341";
const INSTAGRAM_LOGGED_OUT_DOC_ID: &str = "27130156389949648";
const INSTAGRAM_FRIENDLY_NAME: &str = "PolarisLoggedOutDesktopWWWPostRootContentQuery";

/// Chave em `extra_metadata` indicando que os cookies de sessão do Instagram venceram e o download seguiu sem login.
pub const COOKIES_EXPIRED_WARNING_KEY: &str = "cookies_expired_warning";
const COOKIES_EXPIRED_FALLBACK_WARNING: &str =
    "os cookies do Instagram não valem mais (sessão vencida); baixado sem login. Exporte os cookies de novo.";
const COOKIES_EXPIRED_ERROR_MSG: &str =
    "os cookies do Instagram não valem mais (sessão vencida); exporte de novo";

/// Converte um shortcode alfanumérico do Instagram para o respectivo ID numérico (Media ID de 64-bit).
pub fn shortcode_to_media_id(shortcode: &str) -> Option<u64> {
    let sc = if shortcode.len() > 28 {
        &shortcode[..shortcode.len() - 28]
    } else {
        shortcode
    };
    if sc.is_empty() {
        return None;
    }
    let mut media_id: u64 = 0;
    for &byte in sc.as_bytes() {
        let index = INSTAGRAM_SHORTCODE_ALPHABET
            .iter()
            .position(|&c| c == byte)?;
        media_id = media_id.checked_mul(64)?.checked_add(index as u64)?;
    }
    Some(media_id)
}

/// Converte um Media ID numérico do Instagram para o shortcode alfanumérico canônico.
pub fn media_id_to_shortcode(mut media_id: u64) -> String {
    if media_id == 0 {
        return "A".to_string();
    }
    let mut chars = Vec::new();
    while media_id > 0 {
        let remainder = (media_id % 64) as usize;
        chars.push(INSTAGRAM_SHORTCODE_ALPHABET[remainder]);
        media_id /= 64;
    }
    chars.reverse();
    String::from_utf8(chars).unwrap_or_default()
}

/// Tipo classificado de URL do Instagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstagramUrlType {
    /// Post de imagem ou vídeo único (`/p/<shortcode>`).
    Post(String),
    /// Reel do Instagram (`/reel/<shortcode>` ou `/reels/<shortcode>`).
    Reel(String),
    /// IGTV vídeo (`/tv/<shortcode>`).
    Igtv(String),
    /// Story individual de usuário (`/stories/<username>/<media_id>`).
    StoryItem(String, String),
    /// Feed de stories ativos de um usuário (`/stories/<username>`).
    UserStories(String),
    /// Destaques de stories (`/stories/highlights/<highlight_id>`).
    Highlights(String),
    /// Perfil público ou feed de criador (`/<username>`).
    Profile(String),
    /// Embed de post (`/p/<shortcode>/embed`).
    Embed(String),
}

/// Extrator soberano para Instagram.
#[derive(Debug, Clone)]
pub struct InstagramExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for InstagramExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl InstagramExtractor {
    /// Cria uma nova instância do `InstagramExtractor` validando identificadores e domínios.
    pub fn try_new() -> SavorResult<Self> {
        let extractor_id = ExtractorId::parse("instagram")?;
        let supported_hosts = [
            "instagram.com",
            "www.instagram.com",
            "m.instagram.com",
            "instagr.am",
            "ig.me",
        ]
        .into_iter()
        .map(HostKey::parse)
        .collect::<SavorResult<Vec<_>>>()?;

        let descriptor = ExtractorDescriptor::new(
            extractor_id,
            "Instagram Extractor",
            "1.0.0",
            supported_hosts,
        );

        Ok(Self { descriptor })
    }

    /// Cria uma nova instância do `InstagramExtractor`.
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Instagram Extractor",
                "1.0.0",
                Vec::new(),
            ),
        })
    }

    /// Classifica e extrai a rota e identidade canônica de uma URL do Instagram.
    pub fn parse_url_type(url: &CanonicalUrl) -> Option<InstagramUrlType> {
        let url_str = url.as_str();
        let host = extract_host(url_str)?;
        if !is_instagram_host(host) {
            return None;
        }

        // Links curtos ig.me
        if host.eq_ignore_ascii_case("ig.me") {
            let path = extract_path_segment(url_str, 1);
            if !path.is_empty() {
                return Some(InstagramUrlType::Post(path));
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

        // 1. Posts e Carrosséis: /p/<shortcode>
        if first.eq_ignore_ascii_case("p") {
            if let Some(&shortcode) = segments.get(1) {
                if segments
                    .get(2)
                    .is_some_and(|s| s.eq_ignore_ascii_case("embed"))
                {
                    return Some(InstagramUrlType::Embed(shortcode.to_string()));
                }
                return Some(InstagramUrlType::Post(shortcode.to_string()));
            }
        }

        // 2. Reels: /reel/<shortcode> ou /reels/<shortcode>
        if first.eq_ignore_ascii_case("reel") || first.eq_ignore_ascii_case("reels") {
            if let Some(&shortcode) = segments.get(1) {
                return Some(InstagramUrlType::Reel(shortcode.to_string()));
            }
        }

        // 3. IGTV: /tv/<shortcode>
        if first.eq_ignore_ascii_case("tv") {
            if let Some(&shortcode) = segments.get(1) {
                return Some(InstagramUrlType::Igtv(shortcode.to_string()));
            }
        }

        // 4. Stories e Destaques: /stories/...
        if first.eq_ignore_ascii_case("stories") {
            if let Some(&second) = segments.get(1) {
                if second.eq_ignore_ascii_case("highlights") {
                    if let Some(&highlight_id) = segments.get(2) {
                        return Some(InstagramUrlType::Highlights(highlight_id.to_string()));
                    }
                } else if let Some(&media_id) = segments.get(2) {
                    return Some(InstagramUrlType::StoryItem(
                        second.to_string(),
                        media_id.to_string(),
                    ));
                } else {
                    return Some(InstagramUrlType::UserStories(second.to_string()));
                }
            }
            return None;
        }

        // 5. Rotas com username antes de /p/, /reel/, /reels/ ou /tv/
        if let Some(&second) = segments.get(1) {
            if !is_reserved_route(first) && is_valid_username(first) {
                if second.eq_ignore_ascii_case("p") {
                    if let Some(&shortcode) = segments.get(2) {
                        return Some(InstagramUrlType::Post(shortcode.to_string()));
                    }
                } else if second.eq_ignore_ascii_case("reel")
                    || second.eq_ignore_ascii_case("reels")
                {
                    if let Some(&shortcode) = segments.get(2) {
                        return Some(InstagramUrlType::Reel(shortcode.to_string()));
                    }
                } else if second.eq_ignore_ascii_case("tv") {
                    if let Some(&shortcode) = segments.get(2) {
                        return Some(InstagramUrlType::Igtv(shortcode.to_string()));
                    }
                }
            }
        }

        // 6. Perfil de usuário: /<username> (excluindo rotas reservadas)
        if !is_reserved_route(first) && is_valid_username(first) {
            return Some(InstagramUrlType::Profile(first.to_string()));
        }

        None
    }

    /// Executa o parsing offline de uma resposta JSON de mídia (GraphQL Polaris, web_info ou REST item) do Instagram.
    pub fn parse_media_info_response(
        &self,
        json: &Value,
        canonical_url: &CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        // 1. Validação de status e bloqueios
        if let Some(status) = json.get("status").and_then(|s| s.as_str()) {
            if status == "fail" {
                let message = json
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("Erro retornado pelo Instagram");

                let lower_msg = message.to_lowercase();
                if lower_msg.contains("checkpoint") || lower_msg.contains("login") {
                    return Err(ExtractError::AuthenticationRequired(format!(
                        "Autenticação ou desafio de checkpoint do Instagram necessário: {message}"
                    )));
                } else if lower_msg.contains("rate") || lower_msg.contains("limit") {
                    return Err(rate_limited_error());
                } else {
                    return Err(ExtractError::ExtractionFailed(format!(
                        "Erro na resposta da API do Instagram: {message}"
                    )));
                }
            }
        }

        // 2. Localização do nó principal de mídia
        let media = if let Some(polaris) = json.get("data").and_then(|d| d.get("xig_polaris_media"))
        {
            if polaris.is_null() {
                return Err(ExtractError::ExtractionFailed(
                    "O Instagram não liberou este post sem login (pode ser restrito, privado ou removido)".to_string(),
                ));
            }
            let inner = polaris
                .get("if_not_gated_logged_out")
                .filter(|v| !v.is_null())
                .ok_or_else(|| {
                    ExtractError::AuthenticationRequired(
                        "Post privado ou restrito no Instagram exige login".to_string(),
                    )
                })?;
            inner
        } else {
            let media_node = json
                .get("data")
                .and_then(|d| d.get("xdt_api__v1__media__shortcode__web_info"))
                .filter(|v| !v.is_null())
                .or_else(|| {
                    json.get("data")
                        .and_then(|d| d.get("shortcode_media"))
                        .filter(|v| !v.is_null())
                })
                .or_else(|| {
                    json.get("graphql")
                        .and_then(|g| g.get("shortcode_media"))
                        .filter(|v| !v.is_null())
                })
                .or_else(|| {
                    json.get("items")
                        .and_then(|i| i.as_array())
                        .and_then(|arr| arr.first())
                        .filter(|v| !v.is_null())
                })
                .or_else(|| {
                    if json.get("shortcode").is_some()
                        || json.get("code").is_some()
                        || json.get("id").is_some()
                    {
                        Some(json)
                    } else {
                        None
                    }
                })
                .filter(|v| !v.is_null());

            media_node.ok_or_else(|| {
                ExtractError::ExtractionFailed(
                    "O Instagram não liberou este post sem login (pode ser restrito, privado ou removido)".to_string(),
                )
            })?
        };

        // 3. Verificação de privacidade
        if let Some(is_private) = media.get("is_private").and_then(|p| p.as_bool()) {
            let has_media_data = media.get("display_url").is_some()
                || media.get("display_uri").is_some()
                || media.get("display_resources").is_some()
                || media.get("image_versions2").is_some()
                || media.get("video_versions").is_some()
                || media.get("edge_sidecar_to_children").is_some()
                || media.get("carousel_media").is_some();

            if is_private && !has_media_data {
                return Err(ExtractError::AuthenticationRequired(
                    "Este perfil do Instagram é privado e exige autenticação com permissão de seguidor".to_string(),
                ));
            }
        }

        let shortcode = media
            .get("shortcode")
            .and_then(|s| s.as_str())
            .or_else(|| media.get("code").and_then(|c| c.as_str()))
            .filter(|s| !s.is_empty())
            .or_else(|| extract_shortcode_from_url(canonical_url))
            .ok_or_else(|| {
                ExtractError::ExtractionFailed(
                    "Resposta do Instagram sem shortcode nem identificador de conteúdo".to_string(),
                )
            })?;

        let platform_id = PlatformId::parse("instagram")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let extractor_id = self.descriptor.id.clone();
        let content_id = ContentId::parse(shortcode)
            .map_err(|e| ExtractError::ExtractionFailed(format!("ContentId inválido: {e}")))?;

        // 4. Extração de legenda/título
        let caption_text = extract_caption(media);
        let title = if !caption_text.is_empty() {
            caption_text
        } else {
            format!("Instagram Post {shortcode}")
        };

        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id.clone(), extractor_id.clone(), content_id)
            .canonical_url(canonical_url.clone())
            .title(title.clone());

        // 5. Extração de criador
        let mut creator_info: Option<CreatorInfo> = None;
        if let Some(owner) = media.get("owner").or_else(|| media.get("user")) {
            let owner_username = owner
                .get("username")
                .and_then(|u| u.as_str())
                .unwrap_or("instagram_user");
            let owner_id = extract_id_string(owner.get("id").or_else(|| owner.get("pk")));

            let owner_url =
                CanonicalUrl::parse(&format!("https://www.instagram.com/{owner_username}/")).ok();

            let c_info = CreatorInfo {
                name: owner_username.to_string(),
                id: owner_id,
                url: owner_url,
            };
            creator_info = Some(c_info.clone());
            builder = builder.creator(c_info);
        }

        // 6. Miniatura principal
        if let Some(thumb) = extract_primary_thumbnail(media) {
            builder = builder.add_thumbnail(thumb);
        }

        // 7. Detecção de Carrossel (Sidecar / Gallery)
        let sidecar_edges = media
            .get("edge_sidecar_to_children")
            .and_then(|s| s.get("edges"))
            .and_then(|e| e.as_array())
            .or_else(|| media.get("carousel_media").and_then(|c| c.as_array()));

        if let Some(children_edges) = sidecar_edges {
            if !children_edges.is_empty() {
                builder = builder.kind(MediaKind::Gallery);

                for (idx, child_entry) in children_edges.iter().enumerate() {
                    let child_node = child_entry.get("node").unwrap_or(child_entry);
                    let child_id = child_node
                        .get("shortcode")
                        .and_then(|s| s.as_str())
                        .or_else(|| child_node.get("code").and_then(|c| c.as_str()))
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or_else(|| {
                            extract_id_string(child_node.get("id").or_else(|| child_node.get("pk")))
                        });

                    let child_cid_str = match child_id {
                        Some(id) if !id.is_empty() => id,
                        _ => format!("{}_item_{}", shortcode, idx + 1),
                    };

                    let child_cid = ContentId::parse(&child_cid_str).map_err(|e| {
                        ExtractError::ExtractionFailed(format!(
                            "ContentId inválido para item {} do carrossel: {e}",
                            idx + 1
                        ))
                    })?;

                    let is_child_video = node_is_video(child_node);
                    let child_kind = if is_child_video {
                        MediaKind::Video
                    } else {
                        MediaKind::Image
                    };

                    let child_title = format!("{} [Item {}]", title, idx + 1);

                    let mut child_builder = ResolvedResourceBuilder::new()
                        .identity(platform_id.clone(), extractor_id.clone(), child_cid)
                        .canonical_url(canonical_url.clone())
                        .kind(child_kind)
                        .title(child_title);

                    if let Some(ref creator) = creator_info {
                        child_builder = child_builder.creator(creator.clone());
                    }

                    // Formatos do filho
                    let child_formats = if is_child_video {
                        extract_video_formats(child_node)?
                    } else {
                        extract_image_formats(child_node)
                    };
                    if child_formats.is_empty() {
                        return Err(ExtractError::ExtractionFailed(format!(
                            "Item {} do carrossel do Instagram não possui URL de mídia",
                            idx + 1
                        )));
                    }
                    for fmt in child_formats {
                        child_builder = child_builder.add_format(fmt);
                    }

                    // Thumbnail do filho
                    if let Some(thumb) = extract_primary_thumbnail(child_node) {
                        child_builder = child_builder.add_thumbnail(thumb);
                    }

                    builder = builder.add_child(child_builder.build()?);
                }

                return builder.build();
            }
        }

        // 8. Detecção de Vídeo Único ou Reel
        if node_is_video(media) {
            let formats = extract_video_formats(media)?;
            if formats.is_empty() {
                return Err(ExtractError::ExtractionFailed(
                    "Post de vídeo do Instagram não retornou URLs de vídeo".to_string(),
                ));
            }
            builder = builder.kind(MediaKind::Video);
            for fmt in formats {
                builder = builder.add_format(fmt);
            }
        } else {
            let formats = extract_image_formats(media);
            if formats.is_empty() {
                return Err(ExtractError::ExtractionFailed(
                    "Post de foto do Instagram não retornou URLs de imagem".to_string(),
                ));
            }
            builder = builder.kind(MediaKind::Image);
            for fmt in formats {
                builder = builder.add_format(fmt);
            }
        }

        builder.build()
    }

    /// Executa o parsing offline de um perfil e timeline de usuário do Instagram.
    pub fn parse_profile_response(
        &self,
        json: &Value,
        canonical_url: &CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let user = json
            .get("data")
            .and_then(|d| d.get("user"))
            .or_else(|| json.get("graphql").and_then(|g| g.get("user")))
            .or_else(|| json.get("user"))
            .ok_or_else(|| {
                ExtractError::ExtractionFailed("Usuário não encontrado no Instagram".to_string())
            })?;

        let username = user
            .get("username")
            .and_then(|u| u.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ExtractError::ExtractionFailed("Perfil do Instagram sem username".to_string())
            })?;

        let full_name = user
            .get("full_name")
            .and_then(|f| f.as_str())
            .unwrap_or(username);

        let platform_id = PlatformId::parse("instagram")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let extractor_id = self.descriptor.id.clone();
        let content_id = ContentId::parse(username)
            .map_err(|e| ExtractError::ExtractionFailed(format!("Username inválido: {e}")))?;

        let profile_canonical =
            CanonicalUrl::parse(&format!("https://www.instagram.com/{username}/"))
                .unwrap_or_else(|_| canonical_url.clone());

        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id.clone(), extractor_id.clone(), content_id)
            .canonical_url(profile_canonical.clone())
            .kind(MediaKind::Playlist)
            .title(format!("{full_name} (@{username}) - Instagram"))
            .creator(CreatorInfo {
                name: username.to_string(),
                id: extract_id_string(user.get("id")),
                url: Some(profile_canonical),
            });

        // Avatar
        if let Some(pic_url) = user.get("profile_pic_url").and_then(|p| p.as_str()) {
            if let Ok(m_url) = MediaUrl::parse(pic_url) {
                builder = builder.add_thumbnail(Thumbnail {
                    url: m_url,
                    resolution: None,
                    id: Some("avatar".to_string()),
                });
            }
        }

        // Timeline Posts
        if let Some(timeline_edges) = user
            .get("edge_owner_to_timeline_media")
            .and_then(|t| t.get("edges"))
            .and_then(|e| e.as_array())
        {
            for edge in timeline_edges {
                if let Some(node) = edge.get("node") {
                    if let Some(shortcode) = node.get("shortcode").and_then(|s| s.as_str()) {
                        if let (Ok(child_cid), Ok(child_url)) = (
                            ContentId::parse(shortcode),
                            CanonicalUrl::parse(&format!(
                                "https://www.instagram.com/p/{shortcode}/"
                            )),
                        ) {
                            let child_title = extract_caption(node);
                            let title = if !child_title.is_empty() {
                                child_title
                            } else {
                                format!("Post {shortcode}")
                            };

                            let is_child_video = node_is_video(node);
                            let child_kind = if is_child_video {
                                MediaKind::Video
                            } else {
                                MediaKind::Image
                            };

                            let mut child_builder = ResolvedResourceBuilder::new()
                                .identity(platform_id.clone(), extractor_id.clone(), child_cid)
                                .canonical_url(child_url)
                                .kind(child_kind)
                                .title(title);

                            if is_child_video {
                                for fmt in extract_video_formats(node)? {
                                    child_builder = child_builder.add_format(fmt);
                                }
                            } else {
                                for fmt in extract_image_formats(node) {
                                    child_builder = child_builder.add_format(fmt);
                                }
                            }

                            if let Some(thumb) = extract_primary_thumbnail(node) {
                                child_builder = child_builder.add_thumbnail(thumb);
                            }

                            builder = builder.add_child(child_builder.build()?);
                        }
                    }
                }
            }
        }

        builder.build()
    }

    /// Executa o parsing offline de stories de usuário ou destaques (Highlights).
    pub fn parse_stories_response(
        &self,
        json: &Value,
        canonical_url: &CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let reel = json
            .get("data")
            .and_then(|d| d.get("reels_media"))
            .and_then(|r| r.as_array())
            .and_then(|arr| arr.first())
            .or_else(|| json.get("data").and_then(|d| d.get("reel")))
            .or_else(|| json.get("reel"))
            .ok_or_else(|| {
                ExtractError::ExtractionFailed("Stories não encontrados ou expirados".to_string())
            })?;

        let user = reel.get("user");
        let username = user
            .and_then(|u| u.get("username"))
            .and_then(|un| un.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("stories");

        let platform_id = PlatformId::parse("instagram")
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let extractor_id = self.descriptor.id.clone();
        let content_id = ContentId::parse(username)
            .map_err(|e| ExtractError::ExtractionFailed(format!("Username inválido: {e}")))?;

        let mut builder = ResolvedResourceBuilder::new()
            .identity(platform_id.clone(), extractor_id.clone(), content_id)
            .canonical_url(canonical_url.clone())
            .kind(MediaKind::Playlist)
            .title(format!("Stories de @{username}"));

        if let Some(u) = user {
            builder = builder.creator(CreatorInfo {
                name: username.to_string(),
                id: extract_id_string(u.get("id")),
                url: CanonicalUrl::parse(&format!("https://www.instagram.com/{username}/")).ok(),
            });
        }

        if let Some(items) = reel.get("items").and_then(|i| i.as_array()) {
            for (idx, item) in items.iter().enumerate() {
                let item_id = extract_id_string(item.get("id").or_else(|| item.get("pk")));
                let item_cid_str = match item_id {
                    Some(id) if !id.is_empty() => id,
                    _ => format!("{}_story_{}", username, idx + 1),
                };

                let item_cid = ContentId::parse(&item_cid_str).map_err(|e| {
                    ExtractError::ExtractionFailed(format!(
                        "ContentId inválido para item {} do story: {e}",
                        idx + 1
                    ))
                })?;

                let is_video = node_is_video(item);
                let item_kind = if is_video {
                    MediaKind::Video
                } else {
                    MediaKind::Image
                };

                let mut item_builder = ResolvedResourceBuilder::new()
                    .identity(platform_id.clone(), extractor_id.clone(), item_cid)
                    .canonical_url(canonical_url.clone())
                    .kind(item_kind)
                    .title(format!("Story {} de @{}", idx + 1, username));

                if is_video {
                    for fmt in extract_video_formats(item)? {
                        item_builder = item_builder.add_format(fmt);
                    }
                } else {
                    for fmt in extract_image_formats(item) {
                        item_builder = item_builder.add_format(fmt);
                    }
                }

                if let Some(thumb) = extract_primary_thumbnail(item) {
                    item_builder = item_builder.add_thumbnail(thumb);
                }

                builder = builder.add_child(item_builder.build()?);
            }
        }

        builder.build()
    }
}

#[async_trait]
impl Extractor for InstagramExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        let url_str = url.as_str();
        let host = match extract_host(url_str) {
            Some(h) => h,
            None => return MatchScore::None,
        };

        if !is_instagram_host(host) {
            return MatchScore::None;
        }

        if host.eq_ignore_ascii_case("ig.me") || host.eq_ignore_ascii_case("instagr.am") {
            return MatchScore::Exact(100);
        }

        if let Some(parsed) = Self::parse_url_type(url) {
            match parsed {
                InstagramUrlType::Post(_)
                | InstagramUrlType::Reel(_)
                | InstagramUrlType::Igtv(_)
                | InstagramUrlType::StoryItem(_, _)
                | InstagramUrlType::UserStories(_)
                | InstagramUrlType::Highlights(_)
                | InstagramUrlType::Embed(_) => MatchScore::Exact(100),
                InstagramUrlType::Profile(_) => MatchScore::High(90),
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
                "URL não reconhecida pelo InstagramExtractor: {}",
                url.as_str()
            ))
        })?;

        let shortcode = match parsed_type {
            InstagramUrlType::Post(sc)
            | InstagramUrlType::Reel(sc)
            | InstagramUrlType::Igtv(sc)
            | InstagramUrlType::Embed(sc) => sc,
            InstagramUrlType::StoryItem(_, _)
            | InstagramUrlType::UserStories(_)
            | InstagramUrlType::Highlights(_)
            | InstagramUrlType::Profile(_) => {
                if user_has_session_cookie(&ctx, INSTAGRAM_HOME_URL) {
                    probe_home_session_validity(&ctx).await?;
                }
                return Err(ExtractError::AuthenticationRequired(
                    "Este conteúdo do Instagram (story, destaque ou perfil) exige login"
                        .to_string(),
                ));
            }
        };

        let media_id = shortcode_to_media_id(&shortcode).ok_or_else(|| {
            ExtractError::UnsupportedUrl(format!("Shortcode do Instagram inválido: {shortcode}"))
        })?;

        self.resolve_post_with_session_retry(&ctx, &url, &shortcode, media_id)
            .await
    }

    async fn refresh_media_url(
        &self,
        ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        let shortcode = request.resource_identity.content_id.as_str();
        let page_url = CanonicalUrl::parse(&format!("https://www.instagram.com/p/{shortcode}/"))
            .map_err(|e| ExtractError::ExtractionFailed(e.to_string()))?;
        let media_id = shortcode_to_media_id(shortcode).ok_or_else(|| {
            ExtractError::ExtractionFailed(format!(
                "Shortcode inválido para renovação de URL: {shortcode}"
            ))
        })?;
        let resource = self
            .resolve_post_with_session_retry(&ctx, &page_url, shortcode, media_id)
            .await?;

        let format = resource
            .formats
            .iter()
            .find(|f| f.format_id == request.format_id)
            .or_else(|| resource.formats.first())
            .ok_or_else(|| {
                ExtractError::ExtractionFailed(
                    "O formato solicitado não está mais disponível no Instagram".to_string(),
                )
            })?;
        let media_url = format.url.clone().ok_or_else(|| {
            ExtractError::ExtractionFailed("O formato renovado não possui URL de mídia".to_string())
        })?;

        let user_agent = ctx.user_agent.unwrap_or("Savor/1.0");
        Ok(RefreshedMedia::new(media_url)
            .with_header("User-Agent", user_agent)
            .with_header("Referer", "https://www.instagram.com/"))
    }
}

impl InstagramExtractor {
    async fn resolve_post_with_session_retry(
        &self,
        ctx: &ExtractContext<'_>,
        url: &CanonicalUrl,
        shortcode: &str,
        media_id: u64,
    ) -> Result<ResolvedResource, ExtractError> {
        match fetch_post_payload_once(ctx, url, shortcode, media_id, false).await {
            Ok(payload) => self.parse_media_info_response(&payload, url),
            Err(FetchAttemptError::Other(err)) => Err(err),
            Err(FetchAttemptError::SessionRejected) => {
                match fetch_post_payload_once(ctx, url, shortcode, media_id, true).await {
                    Ok(payload) => match self.parse_media_info_response(&payload, url) {
                        Ok(mut resource) => {
                            mark_cookies_expired_warning(&mut resource);
                            Ok(resource)
                        }
                        Err(err @ ExtractError::DrmProtected(_)) => Err(err),
                        Err(_) => Err(cookies_expired_auth_error()),
                    },
                    Err(FetchAttemptError::Other(err @ ExtractError::DrmProtected(_))) => Err(err),
                    Err(_) => Err(cookies_expired_auth_error()),
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Transporte online anônimo / com cookies (GraphQL Polaris + reserva HTML data-sjs)
// ---------------------------------------------------------------------------

enum FetchAttemptError {
    SessionRejected,
    Other(ExtractError),
}

impl From<ExtractError> for FetchAttemptError {
    fn from(err: ExtractError) -> Self {
        Self::Other(err)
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

async fn probe_home_session_validity(ctx: &ExtractContext<'_>) -> Result<(), ExtractError> {
    let user_agent = ctx.user_agent.unwrap_or("Savor/1.0");
    let mut home_req = ExtractorHttpRequest::get(INSTAGRAM_HOME_URL)
        .with_header("user-agent", user_agent)
        .with_header("accept", "text/html,application/xhtml+xml")
        .with_header("accept-language", "en-US,en;q=0.9");
    let home_cookies = merge_cookies_for_url(ctx, INSTAGRAM_HOME_URL, &BTreeMap::new(), false);
    if !home_cookies.is_empty() {
        home_req = home_req.with_header("cookie", format_cookie_header(&home_cookies));
    }
    if let Some(timeout) = ctx.timeout {
        home_req = home_req.with_timeout(timeout);
    }

    match ctx.http.get(home_req).await {
        Ok(resp) => {
            if is_login_redirect(&resp.final_url) {
                return Err(cookies_expired_auth_error());
            }
            Ok(())
        }
        Err(err) if is_redirect_limit_error(&err) => Err(cookies_expired_auth_error()),
        Err(_) => Ok(()),
    }
}

async fn fetch_post_payload_once(
    ctx: &ExtractContext<'_>,
    url: &CanonicalUrl,
    shortcode: &str,
    media_id: u64,
    strip_sessionid: bool,
) -> Result<Value, FetchAttemptError> {
    let user_agent = ctx.user_agent.unwrap_or("Savor/1.0");
    let mut page_cookies = BTreeMap::new();
    let mut lsd_token: Option<String> = None;
    let base_has_session = !strip_sessionid && user_has_session_cookie(ctx, INSTAGRAM_HOME_URL);

    // 1. GET https://www.instagram.com/ para obter cookies (csrftoken) e token LSD.
    let home_session_active =
        base_has_session || (!strip_sessionid && user_has_session_cookie(ctx, INSTAGRAM_HOME_URL));
    let mut home_req = ExtractorHttpRequest::get(INSTAGRAM_HOME_URL)
        .with_header("user-agent", user_agent)
        .with_header("accept", "text/html,application/xhtml+xml")
        .with_header("accept-language", "en-US,en;q=0.9");
    let home_cookies =
        merge_cookies_for_url(ctx, INSTAGRAM_HOME_URL, &page_cookies, strip_sessionid);
    if !home_cookies.is_empty() {
        home_req = home_req.with_header("cookie", format_cookie_header(&home_cookies));
    }
    if let Some(timeout) = ctx.timeout {
        home_req = home_req.with_timeout(timeout);
    }

    let home_resp = match ctx.http.get(home_req).await {
        Ok(resp) => resp,
        Err(err) => {
            if home_session_active && is_redirect_limit_error(&err) {
                return Err(FetchAttemptError::SessionRejected);
            }
            return Err(FetchAttemptError::Other(err));
        }
    };
    if home_resp.status_code == 429 {
        return Err(FetchAttemptError::Other(rate_limited_error()));
    }
    if is_challenge_redirect(&home_resp.final_url) {
        return Err(FetchAttemptError::Other(checkpoint_challenge_error()));
    }
    if is_login_redirect(&home_resp.final_url) {
        if home_session_active {
            return Err(FetchAttemptError::SessionRejected);
        }
        return Err(FetchAttemptError::Other(login_rate_limited_error()));
    }
    if home_resp.is_success() {
        if let Some(set_cookie) = home_resp.header("set-cookie") {
            collect_set_cookies(set_cookie, &mut page_cookies);
        }
        let html = String::from_utf8_lossy(&home_resp.body);
        lsd_token = extract_lsd_token(&html);
    }

    // 2. POST https://www.instagram.com/api/graphql
    let gql_session_active = base_has_session
        || (!strip_sessionid && user_has_session_cookie(ctx, INSTAGRAM_GRAPHQL_URL));
    let gql_cookies =
        merge_cookies_for_url(ctx, INSTAGRAM_GRAPHQL_URL, &page_cookies, strip_sessionid);
    let variables = format!("{{\"media_id\":\"{media_id}\"}}");
    let lsd_value = lsd_token.as_deref().unwrap_or("");
    let form_body = encode_form_urlencoded(&[
        ("lsd", lsd_value),
        ("fb_api_caller_class", "RelayModern"),
        ("fb_api_req_friendly_name", INSTAGRAM_FRIENDLY_NAME),
        ("server_timestamps", "true"),
        ("variables", &variables),
        ("doc_id", INSTAGRAM_LOGGED_OUT_DOC_ID),
    ]);

    let mut gql_req = ExtractorHttpRequest::post(INSTAGRAM_GRAPHQL_URL, form_body.into_bytes())
        .with_header("content-type", "application/x-www-form-urlencoded")
        .with_header("accept", "*/*")
        .with_header("user-agent", user_agent)
        .with_header("x-ig-app-id", INSTAGRAM_APP_ID)
        .with_header("x-asbd-id", INSTAGRAM_ASBD_ID)
        .with_header("x-ig-www-claim", "0")
        .with_header("origin", "https://www.instagram.com")
        .with_header("x-fb-friendly-name", INSTAGRAM_FRIENDLY_NAME)
        .with_header("x-requested-with", "XMLHttpRequest")
        .with_header("referer", url.as_str());

    if let Some(csrf) = gql_cookies.get("csrftoken") {
        gql_req = gql_req.with_header("x-csrftoken", csrf);
    }
    if !lsd_value.is_empty() {
        gql_req = gql_req.with_header("x-fb-lsd", lsd_value);
    }
    if !gql_cookies.is_empty() {
        gql_req = gql_req.with_header("cookie", format_cookie_header(&gql_cookies));
    }
    if let Some(timeout) = ctx.timeout {
        gql_req = gql_req.with_timeout(timeout);
    }

    let mut gql_explicit_null = false;
    match ctx.http.post(gql_req).await {
        Ok(gql_resp) => {
            if gql_resp.status_code == 429 {
                return Err(FetchAttemptError::Other(rate_limited_error()));
            }
            if is_challenge_redirect(&gql_resp.final_url) {
                return Err(FetchAttemptError::Other(checkpoint_challenge_error()));
            }
            if is_login_redirect(&gql_resp.final_url) {
                if gql_session_active {
                    return Err(FetchAttemptError::SessionRejected);
                }
                return Err(FetchAttemptError::Other(login_rate_limited_error()));
            }
            if gql_resp.is_success() {
                if let Ok(json) = serde_json::from_slice::<Value>(&gql_resp.body) {
                    if let Some(polaris) = json.get("data").and_then(|d| d.get("xig_polaris_media"))
                    {
                        if polaris.is_null() {
                            gql_explicit_null = true;
                        } else if polaris
                            .get("if_not_gated_logged_out")
                            .is_some_and(|v| !v.is_null())
                        {
                            return Ok(json);
                        }
                    }
                }
            }
        }
        Err(err) if gql_session_active && is_redirect_limit_error(&err) => {
            return Err(FetchAttemptError::SessionRejected);
        }
        Err(err @ ExtractError::Core(_)) => return Err(FetchAttemptError::Other(err)),
        Err(err @ ExtractError::AuthenticationRequired(_)) => {
            return Err(FetchAttemptError::Other(err));
        }
        Err(_) => {}
    }

    if gql_explicit_null {
        return Err(FetchAttemptError::Other(if shortcode.len() > 28 {
            ExtractError::AuthenticationRequired(
                "Post privado do Instagram exige login".to_string(),
            )
        } else {
            ExtractError::ExtractionFailed(
                "O Instagram não liberou este post sem login (pode ser restrito, privado ou removido)".to_string(),
            )
        }));
    }

    // 3. Reserva: GET https://www.instagram.com/p/<shortcode>/ e busca por <script ... data-sjs>
    let fallback_url = format!("https://www.instagram.com/p/{shortcode}/");
    let fallback_session_active =
        base_has_session || (!strip_sessionid && user_has_session_cookie(ctx, &fallback_url));
    let fallback_cookies =
        merge_cookies_for_url(ctx, &fallback_url, &page_cookies, strip_sessionid);
    let mut page_req = ExtractorHttpRequest::get(fallback_url)
        .with_header("user-agent", user_agent)
        .with_header("accept", "text/html,application/xhtml+xml")
        .with_header("accept-language", "en-US,en;q=0.9");
    if !fallback_cookies.is_empty() {
        page_req = page_req.with_header("cookie", format_cookie_header(&fallback_cookies));
    }
    if let Some(timeout) = ctx.timeout {
        page_req = page_req.with_timeout(timeout);
    }

    let page_resp = match ctx.http.get(page_req).await {
        Ok(resp) => resp,
        Err(err) => {
            if fallback_session_active && is_redirect_limit_error(&err) {
                return Err(FetchAttemptError::SessionRejected);
            }
            return Err(FetchAttemptError::Other(err));
        }
    };
    if page_resp.status_code == 429 {
        return Err(FetchAttemptError::Other(rate_limited_error()));
    }
    if is_challenge_redirect(&page_resp.final_url) {
        return Err(FetchAttemptError::Other(checkpoint_challenge_error()));
    }
    if is_login_redirect(&page_resp.final_url) {
        if fallback_session_active {
            return Err(FetchAttemptError::SessionRejected);
        }
        return Err(FetchAttemptError::Other(login_rate_limited_error()));
    }
    if page_resp.status_code == 404 {
        return Err(FetchAttemptError::Other(ExtractError::ExtractionFailed(
            "Post não encontrado ou removido no Instagram".to_string(),
        )));
    }
    if !page_resp.is_success() {
        return Err(FetchAttemptError::Other(ExtractError::ExtractionFailed(
            format!(
                "Instagram respondeu HTTP {} ao carregar o post",
                page_resp.status_code
            ),
        )));
    }

    let page_html = String::from_utf8_lossy(&page_resp.body);
    if let Some(polaris_media) = extract_polaris_media_from_html(&page_html) {
        if polaris_media
            .get("if_not_gated_logged_out")
            .is_some_and(|v| !v.is_null())
        {
            return Ok(serde_json::json!({
                "data": {
                    "xig_polaris_media": polaris_media
                }
            }));
        }
        return Err(FetchAttemptError::Other(
            ExtractError::AuthenticationRequired(
                "Post privado ou restrito do Instagram exige login".to_string(),
            ),
        ));
    }

    if shortcode.len() > 28 {
        return Err(FetchAttemptError::Other(
            ExtractError::AuthenticationRequired(
                "Post privado do Instagram exige login".to_string(),
            ),
        ));
    }

    Err(FetchAttemptError::Other(ExtractError::ExtractionFailed(
        "O Instagram não liberou este post sem login (pode ser restrito, privado ou removido)"
            .to_string(),
    )))
}

fn rate_limited_error() -> ExtractError {
    ExtractError::Core(SavorError::rate_limit(
        "INSTAGRAM_RATE_LIMITED",
        "Instagram rate limit atingido (HTTP 429)",
    ))
}

fn login_rate_limited_error() -> ExtractError {
    ExtractError::AuthenticationRequired(
        "Limite anônimo do Instagram atingido (redirecionado para login)".to_string(),
    )
}

fn checkpoint_challenge_error() -> ExtractError {
    ExtractError::Core(SavorError::auth(
        "INSTAGRAM_CHECKPOINT_REQUIRED",
        "Instagram exigiu verificação de segurança (checkpoint em /challenge/): conclua a verificação antes de tentar novamente",
    ))
}

fn extract_url_path(raw_url: &str) -> &str {
    let without_query = raw_url.split(['?', '#']).next().unwrap_or(raw_url);
    let after_scheme = without_query.split("://").nth(1).unwrap_or(without_query);
    match after_scheme.find('/') {
        Some(idx) => &after_scheme[idx..],
        None => "/",
    }
}

fn is_login_redirect(final_url: &str) -> bool {
    extract_url_path(final_url).starts_with("/accounts/login")
}

fn is_challenge_redirect(final_url: &str) -> bool {
    let path = extract_url_path(final_url).to_ascii_lowercase();
    path == "/challenge" || path.starts_with("/challenge/")
}

fn is_instagram_cookie_scope_url(url_str: &str) -> bool {
    let Some(host) = extract_host(url_str) else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    lower == "instagram.com" || lower.ends_with(".instagram.com")
}

fn user_has_session_cookie(ctx: &ExtractContext<'_>, target_url: &str) -> bool {
    if !is_instagram_cookie_scope_url(target_url) {
        return false;
    }
    let Some(header) = ctx.cookies.cookie_header_for_url(target_url) else {
        return false;
    };
    header.split(';').any(|raw_pair| {
        raw_pair.trim().split_once('=').is_some_and(|(name, val)| {
            name.trim().eq_ignore_ascii_case("sessionid") && !val.trim().is_empty()
        })
    })
}

fn merge_cookies_for_url(
    ctx: &ExtractContext<'_>,
    target_url: &str,
    page_cookies: &BTreeMap<String, String>,
    strip_sessionid: bool,
) -> BTreeMap<String, String> {
    let mut merged = page_cookies.clone();
    if strip_sessionid {
        merged.retain(|k, _| !k.eq_ignore_ascii_case("sessionid"));
    }
    if is_instagram_cookie_scope_url(target_url) {
        if let Some(user_cookie_header) = ctx.cookies.cookie_header_for_url(target_url) {
            parse_cookie_header_into(&user_cookie_header, &mut merged, strip_sessionid);
        }
    }
    merged
}

fn parse_cookie_header_into(
    header_value: &str,
    jar: &mut BTreeMap<String, String>,
    strip_sessionid: bool,
) {
    for raw_pair in header_value.split(';') {
        let pair = raw_pair.trim();
        if pair.is_empty() {
            continue;
        }
        if let Some((name, val)) = pair.split_once('=') {
            let name = name.trim();
            let val = val.trim();
            if strip_sessionid && name.eq_ignore_ascii_case("sessionid") {
                continue;
            }
            if !name.is_empty() && !val.is_empty() {
                jar.insert(name.to_string(), val.to_string());
            }
        }
    }
}

fn collect_set_cookies(header_value: &str, jar: &mut BTreeMap<String, String>) {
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
}

fn format_cookie_header(jar: &BTreeMap<String, String>) -> String {
    jar.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ")
}

fn extract_lsd_token(html: &str) -> Option<String> {
    // 1. <script ... id="__eqmc" ...>{"l":"..."}</script>
    for id_attr in ["id=\"__eqmc\"", "id='__eqmc'"] {
        if let Some(pos) = html.find(id_attr) {
            let after_attr = &html[pos + id_attr.len()..];
            if let Some(gt) = after_attr.find('>') {
                let body = &after_attr[gt + 1..];
                if let Some(end) = body.find("</script>") {
                    if let Ok(val) = serde_json::from_str::<Value>(body[..end].trim()) {
                        if let Some(token) = val
                            .get("l")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                        {
                            return Some(token.to_string());
                        }
                    }
                }
            }
        }
    }

    // 2. ["LSD",[],{"token":"..."}
    const LSD_MARKER: &str = "[\"LSD\",[],{\"token\":\"";
    if let Some(pos) = html.find(LSD_MARKER) {
        let rest = &html[pos + LSD_MARKER.len()..];
        if let Some(end) = rest.find('"') {
            let token = &rest[..end];
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
    }

    None
}

fn extract_polaris_media_from_html(html: &str) -> Option<Value> {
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
            let json_str = after_gt[..close].trim();
            if json_str.contains("RelayPrefetchedStreamCache")
                && json_str.contains("xig_polaris_media")
            {
                if let Ok(parsed) = serde_json::from_str::<Value>(json_str) {
                    if let Some(found) = find_key_recursive(&parsed, "xig_polaris_media") {
                        return Some(found.clone());
                    }
                }
            }
        }
        rest = &after_gt[close + 9..];
    }
    None
}

fn find_key_recursive<'a>(value: &'a Value, target: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => {
            if let Some(found) = map.get(target) {
                return Some(found);
            }
            for child in map.values() {
                if let Some(found) = find_key_recursive(child, target) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(found) = find_key_recursive(item, target) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn encode_form_urlencoded(pairs: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (idx, (key, val)) in pairs.iter().enumerate() {
        if idx > 0 {
            out.push('&');
        }
        push_urlencoded_component(&mut out, key);
        out.push('=');
        push_urlencoded_component(&mut out, val);
    }
    out
}

fn push_urlencoded_component(out: &mut String, input: &str) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            b => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0f) as usize] as char);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Funções Utilitárias de Extração
// ---------------------------------------------------------------------------

fn extract_id_string(val: Option<&Value>) -> Option<String> {
    let val = val?;
    if let Some(s) = val.as_str() {
        if !s.is_empty() {
            return Some(s.to_string());
        }
    }
    if let Some(n) = val.as_u64() {
        return Some(n.to_string());
    }
    val.as_i64().map(|n| n.to_string())
}

fn extract_shortcode_from_url(url: &CanonicalUrl) -> Option<&str> {
    let path = url
        .as_str()
        .split(['?', '#'])
        .next()
        .unwrap_or(url.as_str());
    let after_scheme = path.split("://").nth(1).unwrap_or(path);
    let segments: Vec<&str> = after_scheme
        .split('/')
        .skip(1)
        .filter(|s| !s.is_empty())
        .collect();
    for (i, seg) in segments.iter().enumerate() {
        if matches!(
            seg.to_ascii_lowercase().as_str(),
            "p" | "reel" | "reels" | "tv"
        ) {
            if let Some(&sc) = segments.get(i + 1) {
                if !sc.is_empty() {
                    return Some(sc);
                }
            }
        }
    }
    None
}

fn node_is_video(node: &Value) -> bool {
    if node.get("is_video").and_then(|v| v.as_bool()) == Some(true) {
        return true;
    }
    if node.get("media_type").and_then(|m| m.as_u64()) == Some(2) {
        return true;
    }
    if node
        .get("video_dash_manifest")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty())
    {
        return true;
    }
    if node
        .get("video_versions")
        .and_then(|v| v.as_array())
        .is_some_and(|arr| !arr.is_empty())
    {
        return true;
    }
    node.get("video_url")
        .and_then(|u| u.as_str())
        .is_some_and(|s| !s.is_empty())
}

fn extract_caption(node: &Value) -> String {
    if let Some(text) = node
        .get("edge_media_to_caption")
        .and_then(|e| e.get("edges"))
        .and_then(|arr| arr.as_array())
        .and_then(|arr| arr.first())
        .and_then(|edge| edge.get("node"))
        .and_then(|n| n.get("text"))
        .and_then(|t| t.as_str())
    {
        return text.trim().to_string();
    }

    if let Some(text) = node
        .get("caption")
        .and_then(|c| c.get("text"))
        .and_then(|t| t.as_str())
    {
        return text.trim().to_string();
    }

    String::new()
}

fn parse_dimensions(dim: &Value) -> Option<Resolution> {
    let width = dim.get("width").and_then(|w| w.as_u64())? as u32;
    let height = dim.get("height").and_then(|h| h.as_u64())? as u32;
    if width > 0 && height > 0 {
        Some(Resolution { width, height })
    } else {
        None
    }
}

fn node_original_resolution(node: &Value) -> Option<Resolution> {
    if let Some(res) = node.get("dimensions").and_then(parse_dimensions) {
        return Some(res);
    }
    let w = node.get("original_width").and_then(|v| v.as_u64())? as u32;
    let h = node.get("original_height").and_then(|v| v.as_u64())? as u32;
    if w > 0 && h > 0 {
        Some(Resolution {
            width: w,
            height: h,
        })
    } else {
        None
    }
}

fn extract_primary_thumbnail(node: &Value) -> Option<Thumbnail> {
    let url_str = node
        .get("display_url")
        .and_then(|u| u.as_str())
        .or_else(|| node.get("display_uri").and_then(|u| u.as_str()))
        .or_else(|| {
            node.get("image_versions2")
                .and_then(|i| i.get("candidates"))
                .and_then(|c| c.as_array())
                .and_then(|arr| arr.first())
                .and_then(|first| first.get("url").and_then(|u| u.as_str()))
        })?;
    let m_url = MediaUrl::parse(url_str).ok()?;
    let res = node_original_resolution(node);
    Some(Thumbnail {
        url: m_url,
        resolution: res,
        id: Some("display_url".to_string()),
    })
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

fn extract_image_formats(node: &Value) -> Vec<MediaFormat> {
    let mut formats = Vec::new();
    let mut seen_urls = HashSet::new();
    let mut used_ids = HashSet::new();
    let orig_res = node_original_resolution(node);

    if let Some(resources) = node
        .get("display_resources")
        .and_then(|d| d.as_array())
        .or_else(|| {
            node.get("image_versions2")
                .and_then(|i| i.get("candidates"))
                .and_then(|c| c.as_array())
        })
    {
        let any_has_dims = resources.iter().any(|r| {
            r.get("config_width")
                .or_else(|| r.get("width"))
                .and_then(|w| w.as_u64())
                .is_some_and(|w| w > 0)
        });

        let mut ordered = resources.clone();
        if any_has_dims {
            ordered.sort_by(|a, b| {
                let w_b = b
                    .get("config_width")
                    .or_else(|| b.get("width"))
                    .and_then(|w| w.as_u64())
                    .unwrap_or(0);
                let h_b = b
                    .get("config_height")
                    .or_else(|| b.get("height"))
                    .and_then(|h| h.as_u64())
                    .unwrap_or(0);
                let w_a = a
                    .get("config_width")
                    .or_else(|| a.get("width"))
                    .and_then(|w| w.as_u64())
                    .unwrap_or(0);
                let h_a = a
                    .get("config_height")
                    .or_else(|| a.get("height"))
                    .and_then(|h| h.as_u64())
                    .unwrap_or(0);
                (w_b * h_b).cmp(&(w_a * h_a))
            });
        }

        for (idx, res) in ordered.into_iter().enumerate() {
            let src = res
                .get("src")
                .or_else(|| res.get("url"))
                .and_then(|s| s.as_str());

            if let Some(src_str) = src {
                if !seen_urls.insert(src_str.to_string()) {
                    continue;
                }
                if let Ok(m_url) = MediaUrl::parse(src_str) {
                    let mut w = res
                        .get("config_width")
                        .or_else(|| res.get("width"))
                        .and_then(|w| w.as_u64())
                        .unwrap_or(0) as u32;
                    let mut h = res
                        .get("config_height")
                        .or_else(|| res.get("height"))
                        .and_then(|h| h.as_u64())
                        .unwrap_or(0) as u32;

                    // No endpoint PolarisLoggedOut, candidates pode vir sem width/height;
                    // o índice 0 corresponde à resolução original da mídia.
                    if w == 0 && h == 0 && idx == 0 {
                        if let Some(orig) = orig_res {
                            w = orig.width;
                            h = orig.height;
                        }
                    }

                    let base_id = if w > 0 && h > 0 {
                        format!("image-{w}x{h}")
                    } else {
                        format!("image-{}", idx + 1)
                    };
                    let format_id = ensure_unique_format_id(base_id, &mut used_ids);

                    let resolution = if w > 0 && h > 0 {
                        Some(Resolution {
                            width: w,
                            height: h,
                        })
                    } else {
                        None
                    };

                    let quality_score = if w > 0 {
                        w as i32
                    } else {
                        1000i32.saturating_sub(idx as i32)
                    };

                    let ext = infer_image_ext(src_str);
                    let mut format =
                        MediaFormat::new(format_id, ext, MediaKind::Image, Protocol::Direct);
                    format.url = Some(m_url);
                    format.resolution = resolution;
                    format.quality_label = if w > 0 && h > 0 {
                        Some(format!("{w}x{h}"))
                    } else {
                        Some("original".to_string())
                    };
                    format.quality_score = quality_score;

                    formats.push(format);
                }
            }
        }
    }

    if formats.is_empty() {
        if let Some(display_url) = node
            .get("display_url")
            .or_else(|| node.get("display_uri"))
            .and_then(|u| u.as_str())
        {
            if let Ok(m_url) = MediaUrl::parse(display_url) {
                let ext = infer_image_ext(display_url);
                let mut format =
                    MediaFormat::new("image-display", ext, MediaKind::Image, Protocol::Direct);
                format.url = Some(m_url);
                format.resolution = orig_res;
                format.quality_label = Some("display".to_string());
                format.quality_score = orig_res.map(|r| r.width as i32).unwrap_or(500);
                formats.push(format);
            }
        }
    }

    formats
}

fn unescape_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn extract_dash_formats(
    manifest_xml: &str,
    seen_urls: &mut HashSet<String>,
    used_ids: &mut HashSet<String>,
) -> Result<(Vec<MediaFormat>, bool), ExtractError> {
    if manifest_xml.trim().is_empty() {
        return Ok((Vec::new(), false));
    }

    let Ok(doc) = parse_mpd(manifest_xml) else {
        return Ok((Vec::new(), false));
    };

    for period in &doc.periods {
        for aset in &period.adaptation_sets {
            if aset
                .content_protections
                .iter()
                .any(|cp| cp.classification != DrmClassification::Clear)
            {
                return Err(ExtractError::DrmProtected(
                    "Conteúdo do Instagram protegido por DRM (ContentProtection no manifesto DASH)"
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
                        "Conteúdo do Instagram protegido por DRM (ContentProtection no manifesto DASH)".to_string(),
                    ));
                }
            }
        }
    }

    let mut formats = Vec::new();
    let mut has_dash_video = false;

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
                    let format_id = ensure_unique_format_id(base_id, used_ids);
                    let mut format =
                        MediaFormat::new(format_id, "m4a", MediaKind::Audio, Protocol::Direct);
                    format.url = Some(media_url);
                    format.bitrate = (rep.bandwidth > 0).then(|| Bitrate::from_bps(rep.bandwidth));
                    format.vcodec = None;
                    format.acodec = rep
                        .codecs
                        .clone()
                        .filter(|c| !c.is_empty())
                        .or_else(|| Some("mp4a.40.2".to_string()));
                    let kbps = rep.bandwidth / 1000;
                    format.quality_label = (kbps > 0)
                        .then(|| format!("{kbps}k"))
                        .or_else(|| Some("audio".to_string()));
                    format.quality_score = kbps.clamp(1, i32::MAX as u64) as i32;
                    formats.push(format);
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
                    let format_id = ensure_unique_format_id(base_id, used_ids);

                    let mut format =
                        MediaFormat::new(format_id, "mp4", MediaKind::Video, Protocol::Direct);
                    format.url = Some(media_url);
                    format.resolution = resolution;
                    format.bitrate = (rep.bandwidth > 0).then(|| Bitrate::from_bps(rep.bandwidth));
                    format.frame_rate = rep
                        .frame_rate
                        .filter(|&fps| fps > 0.0 && fps.is_finite())
                        .map(|fps| FrameRate::new(fps as f32));
                    format.vcodec = rep
                        .codecs
                        .clone()
                        .filter(|c| !c.is_empty())
                        .or_else(|| Some("h264".to_string()));
                    format.acodec = None;
                    format.quality_label = if w > 0 && h > 0 {
                        Some(format!("{w}x{h}"))
                    } else {
                        Some("dash-video".to_string())
                    };
                    let kbps = (rep.bandwidth / 1000).min(999) as i32;
                    format.quality_score = if h > 0 {
                        (h as i32).saturating_mul(1000).saturating_add(kbps)
                    } else {
                        kbps.max(1)
                    };
                    has_dash_video = true;
                    formats.push(format);
                }
            }
        }
    }

    Ok((formats, has_dash_video))
}

fn extract_video_formats(node: &Value) -> Result<Vec<MediaFormat>, ExtractError> {
    let mut formats = Vec::new();
    let mut seen_urls = HashSet::new();
    let mut used_ids = HashSet::new();
    let orig_res = node_original_resolution(node);
    let acodec = if node.get("has_audio").and_then(|v| v.as_bool()) == Some(false) {
        None
    } else {
        Some("aac".to_string())
    };

    let mut has_dash_video = false;
    if let Some(manifest_xml) = node.get("video_dash_manifest").and_then(|v| v.as_str()) {
        let (dash_formats, dash_has_video) =
            extract_dash_formats(manifest_xml, &mut seen_urls, &mut used_ids)?;
        has_dash_video = dash_has_video;
        formats.extend(dash_formats);
    }

    if let Some(video_versions) = node.get("video_versions").and_then(|v| v.as_array()) {
        let any_has_dims = video_versions.iter().any(|v| {
            v.get("width")
                .and_then(|w| w.as_u64())
                .is_some_and(|w| w > 0)
        });

        let mut ordered = video_versions.clone();
        if any_has_dims {
            ordered.sort_by(|a, b| {
                let w_b = b.get("width").and_then(|w| w.as_u64()).unwrap_or(0);
                let h_b = b.get("height").and_then(|h| h.as_u64()).unwrap_or(0);
                let w_a = a.get("width").and_then(|w| w.as_u64()).unwrap_or(0);
                let h_a = a.get("height").and_then(|h| h.as_u64()).unwrap_or(0);
                (w_b * h_b).cmp(&(w_a * h_a))
            });
        }

        for (idx, version) in ordered.into_iter().enumerate() {
            if let Some(url_str) = version.get("url").and_then(|u| u.as_str()) {
                if !seen_urls.insert(url_str.to_string()) {
                    continue;
                }
                if let Ok(m_url) = MediaUrl::parse(url_str) {
                    let mut w = version.get("width").and_then(|w| w.as_u64()).unwrap_or(0) as u32;
                    let mut h = version.get("height").and_then(|h| h.as_u64()).unwrap_or(0) as u32;

                    if w == 0 && h == 0 && idx == 0 && !has_dash_video {
                        if let Some(orig) = orig_res {
                            w = orig.width;
                            h = orig.height;
                        }
                    }

                    let v_type = version.get("type").and_then(|t| t.as_u64());
                    let base_id = if w > 0 && h > 0 {
                        format!("mp4-{w}x{h}")
                    } else if let Some(t) = v_type {
                        format!("mp4-type-{t}")
                    } else {
                        format!("mp4-video-{}", idx + 1)
                    };
                    let format_id = ensure_unique_format_id(base_id, &mut used_ids);

                    let resolution = if w > 0 && h > 0 {
                        Some(Resolution {
                            width: w,
                            height: h,
                        })
                    } else {
                        None
                    };

                    let quality_score = if h > 0 {
                        h as i32
                    } else {
                        1000i32.saturating_sub(idx as i32)
                    };

                    let mut format =
                        MediaFormat::new(format_id, "mp4", MediaKind::Video, Protocol::Direct);
                    format.url = Some(m_url);
                    format.resolution = resolution;
                    format.vcodec = Some("h264".to_string());
                    format.acodec = acodec.clone();
                    format.quality_label = if w > 0 && h > 0 {
                        Some(format!("{w}x{h}"))
                    } else if let Some(t) = v_type {
                        Some(format!("type-{t}"))
                    } else {
                        Some("video".to_string())
                    };
                    format.quality_score = quality_score;

                    formats.push(format);
                }
            }
        }
    }

    if formats.is_empty() {
        if let Some(video_url) = node.get("video_url").and_then(|u| u.as_str()) {
            if let Ok(m_url) = MediaUrl::parse(video_url) {
                let mut format =
                    MediaFormat::new("mp4-direct", "mp4", MediaKind::Video, Protocol::Direct);
                format.url = Some(m_url);
                format.resolution = orig_res;
                format.vcodec = Some("h264".to_string());
                format.acodec = acodec;
                format.quality_label = orig_res
                    .map(|r| format!("{}x{}", r.width, r.height))
                    .or_else(|| Some("video".to_string()));
                format.quality_score = orig_res.map(|r| r.height as i32).unwrap_or(720);

                formats.push(format);
            }
        }
    }

    Ok(formats)
}

fn ensure_unique_format_id(base: String, used: &mut HashSet<String>) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn extract_host(url_str: &str) -> Option<&str> {
    let without_scheme = url_str.split("://").nth(1).unwrap_or(url_str);
    let host_port = without_scheme.split('/').next()?;
    let host = host_port.split(':').next()?;
    Some(host)
}

fn extract_path_segment(url_str: &str, index: usize) -> String {
    let without_scheme = url_str.split("://").nth(1).unwrap_or(url_str);
    let path = without_scheme
        .split(['?', '#'])
        .next()
        .unwrap_or(without_scheme);
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    segments.get(index).copied().unwrap_or("").to_string()
}

fn is_instagram_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "instagram.com"
        || lower == "www.instagram.com"
        || lower == "m.instagram.com"
        || lower == "instagr.am"
        || lower == "ig.me"
}

fn is_reserved_route(route: &str) -> bool {
    let r = route.to_ascii_lowercase();
    matches!(
        r.as_str(),
        "p" | "reel"
            | "reels"
            | "tv"
            | "stories"
            | "highlights"
            | "explore"
            | "direct"
            | "accounts"
            | "developer"
            | "about"
            | "graphql"
            | "api"
            | "static"
            | "legal"
    )
}

fn is_valid_username(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 30
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
}
