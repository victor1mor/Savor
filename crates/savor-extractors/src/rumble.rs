//! Players públicos do Rumble, sem autenticação.

use async_trait::async_trait;
use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::{Bitrate, ByteCount, FrameRate, Resolution};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore, RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};
use savor_media::hls::{
    model::HlsPlaylist,
    parser::parse_hls_playlist,
    selector::{select_hls_variant, HlsSelectionCriteria},
};
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct RumbleExtractor {
    descriptor: ExtractorDescriptor,
}

impl RumbleExtractor {
    pub fn is_supported_url(url: &CanonicalUrl) -> bool {
        player(url).is_some() || page_path(url).is_some()
    }

    pub fn try_new() -> SavorResult<Self> {
        Ok(Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::parse("rumble")?,
                "Rumble",
                env!("CARGO_PKG_VERSION"),
                vec![HostKey::parse("rumble.com")?],
            ),
        })
    }

    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Rumble",
                env!("CARGO_PKG_VERSION"),
                Vec::new(),
            ),
        })
    }
}

impl Default for RumbleExtractor {
    fn default() -> Self {
        Self::new()
    }
}

fn public_path(url: &CanonicalUrl) -> Option<&str> {
    let u = url.as_url();
    if u.scheme() != "https"
        || u.host_str()? != "rumble.com"
        || u.port().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return None;
    }
    Some(u.path())
}

fn valid_id(id: &str) -> bool {
    id.starts_with('v')
        && id.len() > 1
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

fn player(url: &CanonicalUrl) -> Option<&str> {
    let path = public_path(url)?.strip_prefix("/embed/")?;
    let id = path.strip_suffix('/').unwrap_or(path);
    valid_id(id).then_some(id)
}

fn page_path(url: &CanonicalUrl) -> Option<&str> {
    let path = public_path(url)?;
    if let Some(id) = path.strip_prefix("/shorts/") {
        return valid_id(id).then_some(path);
    }
    let (id, slug) = path
        .strip_prefix('/')?
        .strip_suffix(".html")?
        .split_once('-')?;
    (valid_id(id)
        && !slug.trim_matches('-').is_empty()
        && slug
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'))
    .then_some(path)
}

// ponytail: aceite somente o iframe único observado no oEmbed oficial. Se o
// provedor mudar a marcação, valide a nova forma antes de ampliar a gramática.
fn oembed_player(doc: &Value) -> Option<&str> {
    if doc["type"] != "video"
        || doc["version"] != "1.0"
        || doc["provider_name"] != "Rumble.com"
        || doc["provider_url"] != "https://rumble.com/"
    {
        return None;
    }
    let (id, attrs) = doc["html"]
        .as_str()?
        .trim()
        .strip_prefix("<iframe src=\"https://rumble.com/embed/")?
        .strip_suffix("></iframe>")?
        .split_once("/\"")?;
    // Ignore os valores entre aspas, inclusive títulos que mencionem src.
    let mut parts = attrs.split('"');
    loop {
        if parts.next()?.to_ascii_lowercase().contains("src") {
            return None;
        }
        if parts.next().is_none() {
            break;
        }
    }
    (valid_id(id) && !attrs.contains(['<', '>'])).then_some(id)
}

fn missing() -> ExtractError {
    ExtractError::ExtractionFailed("Player do Rumble indisponível ou inválido".into())
}

fn no_media() -> ExtractError {
    SavorError::format(
        "RUMBLE_NO_MEDIA",
        "O Rumble não ofereceu vídeo com áudio verificável",
    )
    .into()
}

fn media_url(raw: &str) -> Result<MediaUrl, ExtractError> {
    let url = MediaUrl::parse(raw).map_err(|_| missing())?;
    let u = url.as_url();
    let host = u.host_str().ok_or_else(missing)?;
    if u.scheme() != "https"
        || u.port().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
        || !(host == "rumble.com" || host.ends_with(".rumble.cloud"))
    {
        return Err(missing());
    }
    Ok(url)
}

async fn get(
    ctx: &ExtractContext<'_>,
    mut request: ExtractorHttpRequest,
) -> Result<ExtractorHttpResponse, ExtractError> {
    let url = request.url.clone();
    request = request.with_header("user-agent", "Savor/1.0");
    let is_range = request.headers.contains_key("range");
    request.timeout = ctx.timeout;
    let response = ctx.http.get(request).await.map_err(|error| {
        let e = error.to_savor_error();
        SavorError::new(
            "RUMBLE_REQUEST_FAILED",
            e.category,
            "Falha na consulta pública ao Rumble",
        )
        .with_retryable(e.retryable)
    })?;
    if response.header("cf-mitigated") == Some("challenge") {
        return Err(SavorError::extract(
            "RUMBLE_ACCESS_CHALLENGE",
            "O Rumble apresentou uma verificação de acesso",
        )
        .into());
    }
    match response.status_code {
        200 | 206 if response.final_url == url && is_range == (response.status_code == 206) => {
            Ok(response)
        }
        401 => Err(denied()),
        403 => Err(SavorError::extract(
            "RUMBLE_ACCESS_DENIED",
            "O Rumble recusou o acesso público (HTTP 403)",
        )
        .into()),
        429 => {
            let when = response
                .header("retry-after")
                .and_then(crate::retry_after)
                .map_or_else(|| "mais tarde".into(), |value| format!("após {value}"));
            Err(SavorError::rate_limit(
                "RUMBLE_RATE_LIMITED",
                format!("O Rumble limitou os pedidos. Tente {when}"),
            )
            .into())
        }
        500..=599 => {
            Err(SavorError::network("RUMBLE_SERVER_ERROR", "Falha do servidor do Rumble").into())
        }
        _ => Err(missing()),
    }
}

fn denied() -> ExtractError {
    ExtractError::AuthenticationRequired("O Rumble exige acesso autenticado".into())
}

fn check_access(data: &Value) -> Result<(), ExtractError> {
    if data["private"] == true || data["requires_login"] == true || data["error"]["code"] == 401 {
        return Err(denied());
    }
    if !data["drm"].is_null() && data["drm"] != false {
        return Err(protected());
    }
    if data["deleted"] == true
        || !data["error"].is_null()
        || data["sys"]["msg"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty())
    {
        return Err(missing());
    }
    Ok(())
}

fn protected() -> ExtractError {
    ExtractError::DrmProtected("Mídia protegida do Rumble".into())
}

async fn sample(
    ctx: &ExtractContext<'_>,
    url: &MediaUrl,
    start: u64,
    len: u64,
    total: Option<u64>,
) -> Result<Vec<u8>, ExtractError> {
    let end = start
        .checked_add(len)
        .and_then(|n| n.checked_sub(1))
        .ok_or_else(no_media)?;
    let request = ExtractorHttpRequest::get(url.as_str())
        .with_header("range", format!("bytes={start}-{end}"));
    let r = get(ctx, request).await?;
    let size = r
        .header("content-range")
        .and_then(|s| s.strip_prefix(&format!("bytes {start}-{end}/")))
        .and_then(|s| s.parse::<u64>().ok())
        .ok_or_else(no_media)?;
    if size <= end || total.is_some_and(|n| n != size) || r.body.len() as u64 != len {
        return Err(no_media());
    }
    Ok(r.body)
}

// ponytail: só lemos o início e um moov de até 2 MiB. Para caixas maiores,
// ampliar a leitura por intervalos, sem buscar o conteúdo do mdat.
async fn check_mp4(ctx: &ExtractContext<'_>, f: &MediaFormat) -> Result<(), ExtractError> {
    if f.ext != "mp4" {
        return Err(no_media());
    }
    let url = f.url.as_ref().ok_or_else(no_media)?;
    if url.as_url().host_str() == Some("rumble.com") {
        return Err(missing());
    }
    let size = f.byte_count.ok_or_else(no_media)?.as_u64();
    let head = sample(ctx, url, 0, size.min(4096), Some(size)).await?;
    let mut start = 0u64;
    let bytes = loop {
        let Some(data) = usize::try_from(start)
            .ok()
            .and_then(|pos| head.get(pos..))
            .filter(|data| data.len() >= 8)
        else {
            break size - start;
        };
        let (len, kind, _) = box_header(data).ok_or_else(no_media)?;
        if len > size - start {
            return Err(no_media());
        }
        if kind == b"moov" {
            break len;
        }
        start += len;
    };
    if !(8..=2 * 1024 * 1024).contains(&bytes) {
        return Err(no_media());
    }
    let extra;
    let moov = if start + bytes <= head.len() as u64 {
        &head[start as usize..(start + bytes) as usize]
    } else {
        extra = sample(ctx, url, start, bytes, Some(size)).await?;
        &extra
    };
    let (len, kind, offset) = box_header(moov).ok_or_else(no_media)?;
    if kind != b"moov" || len != bytes {
        return Err(no_media());
    }
    if moov
        .windows(4)
        .any(|s| matches!(s, b"pssh" | b"encv" | b"enca"))
    {
        return Err(protected());
    }
    let mut video = false;
    let mut audio = false;
    for track in boxes(&moov[offset..], b"trak") {
        for mdia in boxes(track, b"mdia") {
            for handler in boxes(mdia, b"hdlr") {
                match handler.get(8..12) {
                    Some(b"vide") => video = true,
                    Some(b"soun") => audio = true,
                    _ => {}
                }
            }
        }
    }
    (video && audio).then_some(()).ok_or_else(no_media)
}

fn box_header(data: &[u8]) -> Option<(u64, &[u8], usize)> {
    let size = u32::from_be_bytes(data.get(..4)?.try_into().ok()?);
    let kind = data.get(4..8)?;
    let (length, offset) = if size == 1 {
        (u64::from_be_bytes(data.get(8..16)?.try_into().ok()?), 16)
    } else {
        (u64::from(size), 8)
    };
    (length >= offset as u64).then_some((length, kind, offset))
}

fn boxes<'a>(mut data: &'a [u8], wanted: &'static [u8; 4]) -> impl Iterator<Item = &'a [u8]> {
    std::iter::from_fn(move || {
        while !data.is_empty() {
            let (len, kind, offset) = box_header(data)?;
            let (current, rest) = data.split_at_checked(usize::try_from(len).ok()?)?;
            data = rest;
            if kind == wanted {
                return Some(&current[offset..]);
            }
        }
        None
    })
}

fn best_video(ua: &Value) -> Result<MediaFormat, ExtractError> {
    let mut best = None;
    for ext in ["mp4", "webm"] {
        let Some(sources) = ua[ext].as_object() else {
            continue;
        };
        for source in sources.values() {
            check_access(source)?;
            let meta = &source["meta"];
            check_access(meta)?;
            let number = |k: &str| meta[k].as_u64().filter(|&n| n > 0).ok_or_else(no_media);
            let width = u32::try_from(number("w")?).map_err(|_| no_media())?;
            let height = u32::try_from(number("h")?).map_err(|_| no_media())?;
            let rate = number("bitrate")?.checked_mul(1000).ok_or_else(no_media)?;
            let rank = (u64::from(width) * u64::from(height), rate);
            if best.as_ref().is_some_and(|(score, _)| *score >= rank) {
                continue;
            }
            let url = media_url(source["url"].as_str().ok_or_else(no_media)?)?;
            let mut f = MediaFormat::new(
                format!("{ext}-{width}x{height}-{rate}"),
                ext,
                MediaKind::Video,
                Protocol::Direct,
            );
            f.resolution = Some(Resolution::new(width, height));
            f.bitrate = Some(Bitrate::from_bps(rate));
            f.byte_count = Some(ByteCount::from_bytes(number("size")?));
            f.url = Some(url);
            best = Some((rank, f));
        }
    }
    best.map(|(_, f)| f).ok_or_else(no_media)
}

fn child_url(base: &MediaUrl, path: &str) -> Result<MediaUrl, ExtractError> {
    let target = base.as_url().join(path).map_err(|_| missing())?;
    media_url(target.as_str())
}

async fn playlist(ctx: &ExtractContext<'_>, url: &MediaUrl) -> Result<HlsPlaylist, ExtractError> {
    let response = get(ctx, ExtractorHttpRequest::get(url.as_str())).await?;
    let text = std::str::from_utf8(&response.body).map_err(|_| missing())?;
    for line in text.lines().map(str::trim) {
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
        if let Some(raw) = line
            .strip_prefix("#EXT-X-MEDIA-SEQUENCE:")
            .or_else(|| line.strip_prefix("#EXT-X-DISCONTINUITY-SEQUENCE:"))
        {
            if raw.trim().parse::<u64>().map_err(|_| missing())? > u64::MAX - text.len() as u64 {
                return Err(missing());
            }
        }
    }
    parse_hls_playlist(text).map_err(|_| missing())
}

// ponytail: a live provada traz H.264 e AAC juntos. Aceitar só uma PMT
// completa em um pacote inicial. Outros encapsulamentos exigem nova prova.
fn muxed_program(packet: &[u8]) -> Option<bool> {
    if packet[1] & 0xc0 != 0x40 || packet[3] & 0x10 == 0 {
        return None;
    }
    let offset = if packet[3] & 0x20 != 0 {
        5 + usize::from(packet[4])
    } else {
        4
    };
    let pmt = packet.get(offset + 1 + usize::from(*packet.get(offset)?)..)?;
    if pmt.len() < 12 || pmt[0] != 2 || pmt[1] & 0xf0 != 0xb0 || pmt[5] & 1 == 0 {
        return None;
    }
    let length = |hi: u8, lo: u8| usize::from(u16::from_be_bytes([hi & 0x0f, lo]));
    // section_length exclui os três bytes iniciais e inclui o CRC de quatro bytes.
    let end = (3 + length(pmt[1], pmt[2])).checked_sub(4)?;
    let mut entries = pmt.get(12 + length(pmt[10], pmt[11])..end)?;
    let (mut video, mut audio) = (false, false);
    while !entries.is_empty() {
        let header = entries.get(..5)?;
        video |= header[0] == 0x1b;
        audio |= header[0] == 0x0f;
        entries = entries.get(5 + length(header[3], header[4])..)?;
    }
    Some(audio && video)
}

async fn live(ctx: &ExtractContext<'_>, ua: &Value) -> Result<MediaFormat, ExtractError> {
    let master = ua["hls"]
        .as_object()
        .ok_or_else(no_media)?
        .values()
        .find(|entry| entry["meta"]["live"] == true)
        .ok_or_else(no_media)?;
    check_access(master)?;
    check_access(&master["meta"])?;
    let url = media_url(master["url"].as_str().ok_or_else(no_media)?)?;
    let list = playlist(ctx, &url).await?;
    let HlsPlaylist::Master(ref master) = list else {
        return Err(no_media());
    };
    for v in &master.variants {
        let r = v.resolution.ok_or_else(no_media)?;
        if r.width == 0
            || r.height == 0
            || r.width > u64::from(u32::MAX)
            || r.height > u64::from(u32::MAX)
            || v.bandwidth == 0
        {
            return Err(no_media());
        }
    }
    let chosen = select_hls_variant(&list, &HlsSelectionCriteria::default())
        .map_err(|_| no_media())?
        .variant
        .ok_or_else(no_media)?;
    if chosen.audio_group.is_some() {
        return Err(no_media());
    }
    let res = chosen.resolution.ok_or_else(no_media)?;
    let media = child_url(&url, &chosen.uri)?;
    let HlsPlaylist::Media(window) = playlist(ctx, &media).await? else {
        return Err(missing());
    };
    if window.is_endlist || window.segments.is_empty() {
        return Err(missing());
    }
    for part in &window.segments {
        if part.key.is_some() {
            return Err(protected());
        }
        if part.init_segment.is_some()
            || part.byte_range.is_some()
            || part.duration <= 0.0
            || !part.duration.is_finite()
        {
            return Err(no_media());
        }
        child_url(&media, &part.uri)?;
    }
    let segment = &window.segments[window.segments.len().saturating_sub(3)];
    let sample = sample(ctx, &child_url(&media, &segment.uri)?, 0, 1880, None).await?;
    if sample
        .as_chunks::<188>()
        .0
        .iter()
        .any(|p| p[0] != 0x47 || p[3] & 0xc0 != 0)
        || !sample
            .as_chunks::<188>()
            .0
            .iter()
            .any(|p| muxed_program(p) == Some(true))
    {
        return Err(no_media());
    }
    let mut format = MediaFormat::new(
        format!("hls-{}x{}-{}", res.width, res.height, chosen.bandwidth),
        "m3u8",
        MediaKind::LiveStream,
        Protocol::Hls,
    );
    format.resolution = Some(Resolution::new(res.width as u32, res.height as u32));
    format.bitrate = Some(Bitrate::from_bps(chosen.bandwidth));
    format.vcodec = Some("h264".into());
    format.acodec = Some("aac".into());
    format.url = Some(media);
    Ok(format)
}

#[async_trait]
impl Extractor for RumbleExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        if Self::is_supported_url(url) {
            MatchScore::Exact(100)
        } else {
            MatchScore::None
        }
    }

    async fn resolve(
        &self,
        ctx: ExtractContext<'_>,
        url: CanonicalUrl,
    ) -> Result<ResolvedResource, ExtractError> {
        let page = if let Some(path) = page_path(&url) {
            let original = format!("https://rumble.com{path}");
            let mut endpoint = url.as_url().clone();
            endpoint.set_path("/api/Media/oembed.json");
            endpoint.set_fragment(None);
            endpoint
                .query_pairs_mut()
                .clear()
                .append_pair("url", &original);
            let reply = get(&ctx, ExtractorHttpRequest::get(endpoint.as_str())).await?;
            let doc: Value = serde_json::from_slice(&reply.body).map_err(|_| missing())?;
            check_access(&doc)?;
            Some((original, doc))
        } else {
            None
        };
        let id = match &page {
            Some((_, doc)) => oembed_player(doc).ok_or_else(missing)?,
            None => player(&url).ok_or_else(|| {
                ExtractError::UnsupportedUrl(
                    "Use um vídeo, Short ou player público do Rumble".into(),
                )
            })?,
        };
        let endpoint = format!("https://rumble.com/embedJS/u3/?request=video&ver=2&v={id}");
        let response = get(&ctx, ExtractorHttpRequest::get(endpoint)).await?;
        let data: Value = serde_json::from_slice(&response.body).map_err(|_| missing())?;
        check_access(&data)?;
        let vid = data["vid"]
            .as_u64()
            .filter(|&n| n > 0)
            .ok_or_else(missing)?;
        if let Some((original, doc)) = &page {
            // O ID da página difere do ID do player. Apenas compare o endereço
            // declarado pelo player com a entrada, sem seguir links da resposta.
            if data["a"]["pause_ads_params"]["url"].as_str() != Some(original.as_str())
                || u64::from_str_radix(&id[1..], 36).ok() != Some(vid)
                || doc["title"] != data["title"]
                || (data["live"] == 0
                    && (doc["duration"].as_u64().is_none() || doc["duration"] != data["duration"]))
            {
                return Err(SavorError::extract(
                    "RUMBLE_MEDIA_MISMATCH",
                    "O player não confirmou o vídeo solicitado",
                )
                .into());
            }
        }
        let title = data["title"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(missing)?;
        let mut format = match data["live"].as_u64() {
            Some(0) => {
                let video = best_video(&data["ua"])?;
                check_mp4(&ctx, &video).await?;
                video
            }
            Some(2) => live(&ctx, &data["ua"]).await?,
            _ => return Err(missing()),
        };
        format.format_id = format!("{vid}-{}", format.format_id);
        // O player anuncia 30 fps até em janelas de live com 24 fps medidos.
        if format.media_kind == MediaKind::Video {
            format.frame_rate = data["fps"]
                .as_f64()
                .map(|fps| fps as f32)
                .filter(|fps| fps.is_finite() && *fps > 0.0)
                .map(FrameRate::from);
        }
        let mut resource = ResolvedResourceBuilder::new()
            .identity(
                PlatformId::parse("rumble")?,
                self.descriptor.id.clone(),
                ContentId::parse(id)?,
            )
            .canonical_url(CanonicalUrl::parse(&format!(
                "https://rumble.com/embed/{id}/"
            ))?)
            .kind(format.media_kind.clone())
            .title(title)
            .add_format(format);
        if data["live"] == 2 {
            resource =
                resource.extra_metadata(serde_json::json!({"is_live":true,"stream_type":"live"}));
        }
        resource.build()
    }

    async fn refresh_media_url(
        &self,
        ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        let identity = &request.resource_identity;
        if identity.extractor_id != self.descriptor.id
            || identity.platform_id.as_str() != "rumble"
            || !valid_id(identity.content_id.as_str())
        {
            return Err(missing());
        }
        let url = CanonicalUrl::parse(&format!(
            "https://rumble.com/embed/{}/",
            identity.content_id
        ))?;
        let resolved = self.resolve(ctx, url).await?;
        if resolved.identity != *identity {
            return Err(missing());
        }
        resolved
            .formats
            .into_iter()
            .find(|f| f.format_id == request.format_id)
            .and_then(|f| f.url)
            .map(RefreshedMedia::new)
            .ok_or_else(no_media)
    }
}
