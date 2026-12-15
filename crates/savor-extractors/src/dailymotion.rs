//! Vídeos, transmissões ao vivo e playlists públicas do Dailymotion.
#![deny(unsafe_code)]

use std::collections::HashSet;

use crate::youtube::PLAYLIST_INCOMPLETE_KEY;
use async_trait::async_trait;
use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{CollectionInfo, MediaKind, Protocol};
use savor_domain::resource::{ResolvedResource, ResourceIdentity};
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::{Bitrate, Resolution};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore, RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};
use savor_media::hls::model::HlsPlaylist;
use savor_media::hls::parser::parse_hls_playlist;
use savor_media::hls::selector::{select_hls_variant, HlsSelectionCriteria};
use serde_json::Value;

const HOSTS: [&str; 3] = ["dailymotion.com", "www.dailymotion.com", "dai.ly"];

#[derive(Debug, Clone)]
pub struct DailymotionExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for DailymotionExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl DailymotionExtractor {
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Dailymotion",
                "0.4.0",
                Vec::new(),
            ),
        })
    }

    pub fn try_new() -> SavorResult<Self> {
        let hosts = HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<_>>()?;
        Ok(Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::parse("dailymotion")?,
                "Dailymotion",
                "0.4.0",
                hosts,
            ),
        })
    }

    pub fn is_supported_host(host: &str) -> bool {
        HOSTS.iter().any(|h| host.eq_ignore_ascii_case(h))
    }
}

enum Route<'a> {
    Video(&'a str),
    Playlist(&'a str),
}

fn valid_id(id: &str) -> bool {
    id.starts_with('x') && id.len() > 1 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn route(url: &CanonicalUrl) -> Option<Route<'_>> {
    let url = url.as_url();
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let path = url.path().strip_suffix('/').unwrap_or(url.path());
    let id = match url.host_str()? {
        "dai.ly" => path.strip_prefix('/')?,
        "dailymotion.com" | "www.dailymotion.com" => {
            if let Some(id) = path.strip_prefix("/playlist/") {
                return valid_id(id).then_some(Route::Playlist(id));
            }
            path.strip_prefix("/video/")
                .or_else(|| path.strip_prefix("/embed/video/"))?
        }
        _ => return None,
    };
    valid_id(id).then_some(Route::Video(id))
}

fn missing() -> ExtractError {
    ExtractError::ExtractionFailed("Conteúdo do Dailymotion ausente ou sem mídia válida".into())
}

fn denied() -> ExtractError {
    ExtractError::AuthenticationRequired("O Dailymotion restringiu o acesso a este conteúdo".into())
}

fn protected() -> ExtractError {
    ExtractError::DrmProtected("Vídeo protegido do Dailymotion".into())
}

fn media_url(raw: &str) -> Result<MediaUrl, ExtractError> {
    let url = MediaUrl::parse(raw).map_err(|_| missing())?;
    let parsed = url.as_url();
    let host = parsed.host_str().ok_or_else(missing)?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || !(host.ends_with(".dmcdn.net") || host.ends_with(".dailymotion.com"))
    {
        return Err(missing());
    }
    Ok(url)
}

async fn get(ctx: &ExtractContext<'_>, url: &str) -> Result<ExtractorHttpResponse, ExtractError> {
    let mut request = ExtractorHttpRequest::get(url).with_header("user-agent", "Savor/1.0");
    request.timeout = ctx.timeout;
    let response = match ctx.http.get(request.clone()).await {
        Err(ExtractError::Core(e))
            if matches!(e.code.as_str(), "HTTP_TRANSPORT" | "DNS_TIMEOUT") =>
        {
            ctx.http.get(request).await?
        }
        result => result?,
    };
    match response.status_code {
        200..=299 => {
            let target = media_url(&response.final_url)?;
            if matches!(
                target.as_url().path().trim_end_matches('/'),
                "/login" | "/signin"
            ) {
                return Err(denied());
            }
            Ok(response)
        }
        401 | 403 => Err(denied()),
        429 => {
            let when = response
                .header("retry-after")
                .and_then(crate::retry_after)
                .map_or_else(|| "mais tarde".into(), |wait| format!("após {wait}"));
            Err(SavorError::rate_limit(
                "DAILYMOTION_RATE_LIMITED",
                format!("O Dailymotion limitou os pedidos (HTTP 429). Tente {when}"),
            )
            .into())
        }
        status @ 500..=599 => Err(SavorError::network(
            "DAILYMOTION_SERVER_ERROR",
            format!("O Dailymotion respondeu com HTTP {status}"),
        )
        .into()),
        _ => Err(missing()),
    }
}

async fn metadata(ctx: &ExtractContext<'_>, url: &str) -> Result<Value, ExtractError> {
    let response = get(ctx, url).await?;
    if response.final_url != url {
        return Err(missing());
    }
    let data: Value = serde_json::from_slice(&response.body).map_err(|_| missing())?;
    let error = &data["error"];
    let code = &error["code"];
    if data["private"] == true
        || data["is_password_protected"] == true
        || data["requires_login"] == true
        || code == 401
        || code == 403
        || matches!(code.as_str(), Some("401" | "403"))
    {
        return Err(denied());
    }
    if data["drm"] == true || data["drm"].is_object() || code == "DRM" {
        return Err(protected());
    }
    if !error.is_null() || data["deleted"] == true {
        return Err(missing());
    }
    Ok(data)
}

fn child_url(base: &MediaUrl, uri: &str) -> Result<MediaUrl, ExtractError> {
    let target = base.as_url().join(uri).map_err(|_| missing())?;
    media_url(target.as_str())
}

async fn playlist(
    ctx: &ExtractContext<'_>,
    url: &MediaUrl,
    live: bool,
) -> Result<(MediaUrl, HlsPlaylist), ExtractError> {
    let response = get(ctx, url.as_str()).await?;
    let body = std::str::from_utf8(&response.body).map_err(|_| missing())?;
    for line in body.lines().map(str::trim) {
        if let Some(attributes) = line
            .strip_prefix("#EXT-X-KEY:")
            .or_else(|| line.strip_prefix("#EXT-X-SESSION-KEY:"))
        {
            if savor_media::hls::parse_attributes(attributes)
                .get("METHOD")
                .map(String::as_str)
                != Some("NONE")
            {
                return Err(protected());
            }
        }
    }
    let list = parse_hls_playlist(body).map_err(|_| missing())?;
    let base = media_url(&response.final_url)?;
    match &list {
        HlsPlaylist::Media(media) => {
            if media.segments.is_empty() || media.is_endlist == live {
                return Err(missing());
            }
            for segment in &media.segments {
                if let Some(init) = &segment.init_segment {
                    child_url(&base, &init.uri)?;
                }
                child_url(&base, &segment.uri)?;
            }
        }
        HlsPlaylist::Master(master) => {
            for variant in &master.variants {
                if variant
                    .resolution
                    .is_some_and(|r| r.width > u64::from(u32::MAX) || r.height > i32::MAX as u64)
                {
                    return Err(missing());
                }
                child_url(&base, &variant.uri)?;
            }
            for uri in master.renditions.iter().filter_map(|r| r.uri.as_deref()) {
                child_url(&base, uri)?;
            }
        }
    }
    Ok((base, list))
}

async fn hls_format(
    ctx: &ExtractContext<'_>,
    url: MediaUrl,
    live: bool,
) -> Result<MediaFormat, ExtractError> {
    let (base, list) = playlist(ctx, &url, live).await?;
    let selection =
        select_hls_variant(&list, &HlsSelectionCriteria::default()).map_err(|_| missing())?;
    let kind = if live {
        MediaKind::LiveStream
    } else {
        MediaKind::Video
    };
    let mut format = MediaFormat::new("hls", "m3u8", kind, Protocol::Hls);
    if let Some(variant) = selection.variant {
        if variant.audio_group.is_some() && selection.audio_rendition.is_none() {
            return Err(missing());
        }
        let audio = selection.audio_rendition.and_then(|r| r.uri);
        for uri in std::iter::once(&variant.uri).chain(audio.as_ref()) {
            let target = child_url(&base, uri)?;
            let (_, selected) = playlist(ctx, &target, live).await?;
            if !matches!(selected, HlsPlaylist::Media(_)) {
                return Err(missing());
            }
        }
        format.resolution = variant
            .resolution
            .map(|r| Resolution::new(r.width as u32, r.height as u32));
        format.quality_score = format.resolution.map_or(0, |r| r.height as i32);
        format.bitrate = Some(Bitrate::from_bps(
            variant.average_bandwidth.unwrap_or(variant.bandwidth),
        ));
    }
    // A transferência usa a lista principal para manter o áudio e respeitar --format.
    format.url = Some(url);
    Ok(format)
}

async fn formats(
    ctx: &ExtractContext<'_>,
    data: &Value,
    live: bool,
) -> Result<Vec<MediaFormat>, ExtractError> {
    let qualities = data["qualities"].as_object().ok_or_else(missing)?;
    let mut direct = Vec::new();
    let mut hls = Vec::new();
    for (quality, sources) in qualities {
        for source in sources.as_array().into_iter().flatten() {
            let Some(raw) = source["url"].as_str() else {
                continue;
            };
            let Ok(url) = media_url(raw) else {
                continue;
            };
            if source["drm"] == true || source["drm"].is_object() {
                return Err(protected());
            }
            let mime = source["type"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase();
            match mime.as_str() {
                "video/mp4" if !live => {
                    let height = source["height"]
                        .as_u64()
                        .and_then(|v| u16::try_from(v).ok())
                        .or_else(|| quality.trim_end_matches('p').parse().ok())
                        .unwrap_or_default();
                    let mut format = MediaFormat::new(
                        format!("mp4-{height}"),
                        "mp4",
                        MediaKind::Video,
                        Protocol::Direct,
                    );
                    format.url = Some(url);
                    format.quality_score = i32::from(height);
                    if height > 0 {
                        format.quality_label = Some(format!("{height}p"));
                        format.resolution = source["width"]
                            .as_u64()
                            .and_then(|v| u32::try_from(v).ok())
                            .filter(|&w| w > 0)
                            .map(|w| Resolution::new(w, u32::from(height)));
                    }
                    format.bitrate = source["bitrate"].as_u64().map(Bitrate::from_bps);
                    direct.push(format);
                }
                "application/x-mpegurl" | "application/vnd.apple.mpegurl"
                    if !hls.contains(&url) =>
                {
                    hls.push(url);
                }
                _ => {}
            }
        }
    }
    // O motor prioriza MP4 direto. Evite esconder um HLS de qualidade superior.
    let rank = |f: &MediaFormat| (f.quality_score, f.bitrate);
    let mut best_hls = None;
    for url in hls {
        let format = hls_format(ctx, url, live).await?;
        if best_hls
            .as_ref()
            .is_none_or(|best| rank(&format) > rank(best))
        {
            best_hls = Some(format);
        }
    }
    if let Some(format) = best_hls {
        if direct.iter().all(|other| rank(other) < rank(&format)) {
            return Ok(vec![format]);
        }
    }
    if direct.is_empty() {
        return Err(missing());
    }
    Ok(direct)
}

fn incomplete() -> ExtractError {
    ExtractError::ExtractionFailed("Playlist do Dailymotion vazia, inválida ou incompleta".into())
}

impl DailymotionExtractor {
    async fn resolve_playlist(
        &self,
        ctx: &ExtractContext<'_>,
        id: &str,
    ) -> Result<ResolvedResource, ExtractError> {
        let api = format!("https://api.dailymotion.com/playlist/{id}");
        let info = metadata(ctx, &format!("{api}?fields=id,name,private,videos_total")).await?;
        if info["id"] != id || info["private"] != false {
            return Err(incomplete());
        }
        let count = |value: &Value| match value {
            Value::Null => Ok(0),
            _ => value.as_u64().ok_or_else(incomplete),
        };
        let mut announced = count(&info["videos_total"])?;
        let title = info["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Playlist do Dailymotion");
        let platform = PlatformId::parse("dailymotion")?;
        let mut list = ResolvedResourceBuilder::new()
            .identity(
                platform.clone(),
                self.descriptor.id.clone(),
                ContentId::parse(&format!("playlist_{id}"))?,
            )
            .canonical_url(CanonicalUrl::parse(&format!(
                "https://www.dailymotion.com/playlist/{id}"
            ))?)
            .kind(MediaKind::Playlist)
            .title(title);
        let mut seen = HashSet::new();
        let mut unavailable = Vec::new();
        // O total anunciado também pode contar vídeos omitidos pela API pública.
        let mut page = 1u64;
        loop {
            let url = format!("{api}/videos?fields=id,title&limit=100&page={page}");
            let data = metadata(ctx, &url).await?;
            let items = data["list"].as_array().ok_or_else(incomplete)?;
            let limit = data["limit"]
                .as_u64()
                .filter(|n| (1..=100).contains(n))
                .ok_or_else(incomplete)?;
            let more = data["has_more"].as_bool().ok_or_else(incomplete)?;
            if data["page"] != page || items.len() as u64 > limit || (items.is_empty() && more) {
                return Err(incomplete());
            }
            announced = announced.max(count(&data["total"])?);
            for item in items {
                let video = item["id"]
                    .as_str()
                    .filter(|s| valid_id(s))
                    .ok_or_else(incomplete)?;
                if !seen.insert(video.to_owned()) {
                    return Err(incomplete());
                }
                if item["available"] == false
                    || item["unavailable"] == true
                    || item["private"] == true
                    || item["deleted"] == true
                    || matches!(
                        item["status"].as_str(),
                        Some("unavailable" | "private" | "deleted")
                    )
                {
                    unavailable.push(format!("{video} (posição {})", seen.len()));
                    continue;
                }
                let mut child = ResolvedResource::new(
                    ResourceIdentity::new(
                        platform.clone(),
                        self.descriptor.id.clone(),
                        ContentId::parse(video)?,
                    ),
                    CanonicalUrl::parse(&format!("https://www.dailymotion.com/video/{video}"))?,
                    MediaKind::Video,
                    item["title"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(video),
                );
                child.collection = Some(CollectionInfo {
                    id: Some(id.to_owned()),
                    name: title.to_owned(),
                    index: Some(seen.len() as u64),
                    total_items: None,
                });
                list = list.add_child(child);
            }
            if !more {
                break;
            }
            page = page.checked_add(1).ok_or_else(incomplete)?;
        }
        let received = seen.len() as u64;
        let mut warnings = Vec::new();
        if announced > received {
            let missing = announced - received;
            warnings.push(format!(
                "O site omitiu IDs. O Dailymotion anunciou {announced} vídeos, retornou {received} e deixou {missing} sem ID."
            ));
        }
        if !unavailable.is_empty() {
            warnings.push(format!(
                "O site informou indisponibilidade de {} vídeo(s), {}.",
                unavailable.len(),
                unavailable.join(", ")
            ));
        }
        if seen.len() == unavailable.len() {
            return Err(if warnings.is_empty() {
                incomplete()
            } else {
                ExtractError::ExtractionFailed(warnings.join(" "))
            });
        }
        let mut resource = list.build()?;
        for child in &mut resource.children {
            if let Some(collection) = &mut child.collection {
                collection.total_items = Some(received);
            }
        }
        if !warnings.is_empty() {
            resource.extra_metadata[PLAYLIST_INCOMPLETE_KEY] = warnings.join(" ").into();
        }
        Ok(resource)
    }
}

#[async_trait]
impl Extractor for DailymotionExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        if route(url).is_some() {
            MatchScore::Exact(100)
        } else if url.as_url().host_str().is_some_and(Self::is_supported_host) {
            MatchScore::High(90)
        } else {
            MatchScore::None
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let id = match route(&url) {
            Some(Route::Playlist(id)) => return self.resolve_playlist(&ctx, id).await,
            Some(Route::Video(id)) => id,
            None => {
                return Err(ExtractError::UnsupportedUrl(
                    "Use um vídeo, uma live ou uma playlist do Dailymotion".into(),
                ))
            }
        };
        let endpoint = format!("https://www.dailymotion.com/player/metadata/video/{id}");
        let data = metadata(&ctx, &endpoint).await?;
        if data["id"] != id {
            return Err(missing());
        }
        let live = match (data["mode"].as_str(), data["stream_type"].as_str()) {
            (Some("live"), Some("live") | None) | (None, Some("live")) => true,
            (Some("vod") | None, Some("recorded") | None) => false,
            _ => {
                return Err(ExtractError::UnsupportedUrl(
                    "Tipo de transmissão do Dailymotion incompatível".into(),
                ))
            }
        };
        if live
            && data
                .get("live_public_status")
                .is_some_and(|status| status != "on_air")
        {
            return Err(ExtractError::ExtractionFailed(
                "Esta transmissão do Dailymotion não está no ar".into(),
            ));
        }
        let title = data["title"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("Dailymotion {id}"), str::to_owned);
        let mut resource = ResolvedResourceBuilder::new()
            .identity(
                PlatformId::parse("dailymotion")?,
                self.descriptor.id.clone(),
                ContentId::parse(id)?,
            )
            .canonical_url(CanonicalUrl::parse(&format!(
                "https://www.dailymotion.com/video/{id}"
            ))?)
            .kind(if live {
                MediaKind::LiveStream
            } else {
                MediaKind::Video
            })
            .title(title);
        if live {
            resource = resource
                .extra_metadata(serde_json::json!({"is_live": true, "stream_type": "live"}));
        }
        for format in formats(&ctx, &data, live).await? {
            resource = resource.add_format(format);
        }
        resource.build()
    }

    async fn refresh_media_url(
        &self,
        ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        let id = request.resource_identity.content_id.as_str();
        let url = CanonicalUrl::parse(&format!("https://www.dailymotion.com/video/{id}"))?;
        self.resolve(ctx, url)
            .await?
            .formats
            .into_iter()
            .find(|f| f.format_id == request.format_id)
            .and_then(|f| f.url)
            .map(RefreshedMedia::new)
            .ok_or_else(missing)
    }
}
