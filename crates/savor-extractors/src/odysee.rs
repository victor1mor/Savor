//! Vídeo original, transmissão ao vivo e coleção pública do Odysee.
use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{CollectionInfo, MediaKind, Protocol};
use savor_domain::resource::{ResolvedResource, ResourceIdentity};
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::{Bitrate, ByteCount, Resolution};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore, RefreshRequest, RefreshedMedia,
};
use savor_media::hls::model::HlsPlaylist;
use savor_media::hls::parser::parse_hls_playlist;
use savor_media::hls::selector::{select_hls_variant, HlsSelectionCriteria};
use serde_json::{json, Value};

const HOST: &str = "odysee.com";
const HOME: &str = "https://odysee.com/";
const LIVE_STATUS: &str = "https://api.odysee.live/livestream/is_live";
const API: &str = "https://api.na-backend.odysee.com/api/v1/proxy";

#[derive(Debug, Clone)]
pub struct OdyseeExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for OdyseeExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl OdyseeExtractor {
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Odysee",
                env!("CARGO_PKG_VERSION"),
                vec![],
            ),
        })
    }

    pub fn try_new() -> SavorResult<Self> {
        Ok(Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::parse("odysee")?,
                "Odysee",
                env!("CARGO_PKG_VERSION"),
                vec![HostKey::parse(HOST)?],
            ),
        })
    }

    pub fn is_supported_host(host: &str) -> bool {
        host.eq_ignore_ascii_case(HOST)
    }
}

fn missing() -> ExtractError {
    ExtractError::ExtractionFailed("Publicação ou mídia do Odysee ausente ou inválida".into())
}

fn denied() -> ExtractError {
    ExtractError::AuthenticationRequired("O Odysee restringiu o acesso à publicação".into())
}

fn hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn name_ok(s: &str) -> bool {
    !matches!(s, "" | "." | "..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn part(s: &str) -> Option<(&str, &str)> {
    let (name, prefix) = match s.split_once(':') {
        Some((n, p)) if (1..=40).contains(&p.len()) && hex(p, p.len()) => (n, p),
        Some(_) => return None,
        None => (s, ""),
    };
    name_ok(name).then_some((name, prefix))
}

enum Route<'a> {
    Collection(&'a str),
    Claim {
        uri: String,
        name: &'a str,
        prefix: &'a str,
        channel: Option<(&'a str, &'a str)>,
    },
}

fn route(url: &CanonicalUrl) -> Option<Route<'_>> {
    let url = url.as_url();
    if url.scheme() != "https"
        || url.host_str()? != HOST
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let path = url
        .path()
        .strip_suffix('/')
        .unwrap_or(url.path())
        .strip_prefix('/')?;
    let pieces: Vec<_> = path.splitn(5, '/').collect();
    let ((name, prefix), channel) = match pieces.as_slice() {
        ["$", "list" | "playlist", id] if hex(id, 40) => return Some(Route::Collection(id)),
        ["$", "embed", name, id] if name_ok(name) && hex(id, 40) => {
            return Some(Route::Claim {
                uri: format!("lbry://{name}#{id}"),
                name,
                prefix: id,
                channel: None,
            })
        }
        [channel, claim] => (part(claim)?, Some(part(channel.strip_prefix('@')?)?)),
        [claim] => (part(claim)?, None),
        _ => return None,
    };
    Some(Route::Claim {
        uri: format!("lbry://{}", path.replace(':', "#")),
        name,
        prefix,
        channel,
    })
}

fn check_response(
    response: &ExtractorHttpResponse,
    url: &str,
    expected: u16,
) -> Result<(), ExtractError> {
    if response.final_url != url {
        return Err(missing());
    }
    match response.status_code {
        s if s == expected => Ok(()),
        401 => Err(denied()),
        429 => {
            let wait = response
                .header("retry-after")
                .and_then(crate::retry_after)
                .map_or_else(|| "mais tarde".into(), |s| format!("após {s}"));
            Err(SavorError::rate_limit(
                "ODYSEE_RATE_LIMITED",
                format!("Limite de pedidos do Odysee. Tente {wait}"),
            )
            .into())
        }
        s @ 500..=599 => Err(SavorError::network(
            "ODYSEE_SERVER_ERROR",
            format!("Odysee respondeu com HTTP {s}"),
        )
        .into()),
        _ => Err(missing()),
    }
}

async fn rpc(ctx: &ExtractContext<'_>, method: &str, params: Value) -> Result<Value, ExtractError> {
    let url = format!("{API}?m={method}");
    let body = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
    let mut request = ExtractorHttpRequest::post(&url, body.to_string().into_bytes())
        .with_header("user-agent", "Savor/1.0")
        .with_header("content-type", "application/json");
    request.timeout = ctx.timeout;
    let response = ctx.http.post(request).await?;
    check_response(&response, &url, 200)?;
    let mut obj: Value = serde_json::from_slice(&response.body).map_err(|_| missing())?;
    if obj["jsonrpc"] != "2.0"
        || obj["id"] != 1
        || !obj["error"].is_null()
        || !obj["result"].is_object()
    {
        return Err(missing());
    }
    Ok(obj["result"].take())
}

fn public(claim: &Value) -> Result<(), ExtractError> {
    let v = &claim["value"];
    if !claim["error"].is_null() || !v.is_object() {
        return Err(missing());
    }
    if !v["fee"].is_null() && v["fee"]["amount"] != "0" && v["fee"]["amount"] != 0 {
        return Err(denied());
    }
    if let Some(tags) = v.get("tags") {
        for tag in tags.as_array().ok_or_else(missing)? {
            let t = tag.as_str().ok_or_else(missing)?;
            if matches!(
                t,
                "c:purchase" | "c:rental" | "c:private" | "c:members-only" | "c:unlisted"
            ) || t.starts_with("purchase:")
                || t.starts_with("rental:")
            {
                return Err(denied());
            }
        }
    }
    Ok(())
}

fn claim_id(claim: &Value) -> Result<&str, ExtractError> {
    claim["claim_id"]
        .as_str()
        .filter(|id| hex(id, 40))
        .ok_or_else(missing)
}

// Um lote pode vir em várias páginas e em ordem diferente da coleção.
async fn search(ctx: &ExtractContext<'_>, ids: &[&str]) -> Result<Vec<Value>, ExtractError> {
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    let mut counts = None;
    for page in 1u64.. {
        let mut data = rpc(
            ctx,
            "claim_search",
            json!({"claim_ids":ids,"page":page,"page_size":ids.len()}),
        )
        .await?;
        let total = data["total_items"].as_u64().ok_or_else(missing)?;
        let pages = data["total_pages"].as_u64().ok_or_else(missing)?;
        let size = data["page_size"]
            .as_u64()
            .filter(|n| *n > 0 && *n <= ids.len() as u64)
            .ok_or_else(missing)?;
        let items = data["items"].as_array_mut().ok_or_else(missing)?;
        if total > ids.len() as u64
            || pages != total.div_ceil(size)
            || items.len() as u64 > size
            || counts
                .replace((pages, total, size))
                .is_some_and(|prev| prev != (pages, total, size))
            || (items.is_empty() && total != 0)
        {
            return Err(missing());
        }
        for item in items.drain(..) {
            let id = claim_id(&item)?;
            if !ids.contains(&id) || !seen.insert(id.to_owned()) {
                return Err(missing());
            }
            rows.push(item);
        }
        if data["page"] != page {
            return Err(missing());
        }
        if page >= pages {
            return if rows.len() as u64 == total {
                Ok(rows)
            } else {
                Err(missing())
            };
        }
    }
    Err(missing())
}

fn resource(claim: &Value, kind: MediaKind) -> Result<ResolvedResource, ExtractError> {
    public(claim)?;
    let id = claim_id(claim)?;
    let (content, canonical) = if kind == MediaKind::Playlist {
        if claim["value_type"] != "collection" {
            return Err(missing());
        }
        (
            format!("playlist_{id}"),
            format!("https://{HOST}/$/playlist/{id}"),
        )
    } else {
        if claim["value_type"] != "stream"
            || (kind == MediaKind::Video && claim["value"]["stream_type"] != "video")
        {
            return Err(missing());
        }
        let name = claim["name"]
            .as_str()
            .filter(|s| name_ok(s))
            .ok_or_else(missing)?;
        (id.to_owned(), format!("https://{HOST}/{name}:{id}"))
    };
    Ok(ResolvedResource::new(
        ResourceIdentity::new(
            PlatformId::parse("odysee")?,
            ExtractorId::parse("odysee")?,
            ContentId::parse(&content)?,
        ),
        CanonicalUrl::parse(&canonical)?,
        kind,
        claim["value"]["title"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or(id),
    ))
}

async fn playlist(
    ctx: &ExtractContext<'_>,
    claim: &Value,
) -> Result<ResolvedResource, ExtractError> {
    let mut list = resource(claim, MediaKind::Playlist)?;
    let ids = claim["value"]["claims"].as_array().ok_or_else(missing)?;
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for value in ids {
        let id = value
            .as_str()
            .filter(|id| hex(id, 40))
            .ok_or_else(missing)?;
        if seen.insert(id) {
            unique.push(id);
        }
    }
    let mut by_id = HashMap::new();
    for batch in unique.chunks(50) {
        for item in search(ctx, batch).await? {
            if let Ok(video) = resource(&item, MediaKind::Video) {
                by_id.insert(claim_id(&item)?.to_owned(), video);
            }
        }
    }
    let mut unavailable = Vec::new();
    for (i, value) in ids.iter().enumerate() {
        let id = value.as_str().ok_or_else(missing)?;
        let Some(mut video) = by_id.get(id).cloned() else {
            unavailable.push((i + 1).to_string());
            continue;
        };
        video.collection = Some(CollectionInfo {
            id: Some(claim_id(claim)?.into()),
            name: list.title.clone(),
            index: Some(i as u64 + 1),
            total_items: Some(ids.len() as u64),
        });
        list.children.push(video);
    }
    if list.children.is_empty() {
        return Err(missing());
    }
    if !unavailable.is_empty() {
        list.extra_metadata[crate::youtube::PLAYLIST_INCOMPLETE_KEY] = format!(
            "Itens indisponíveis nas posições {}",
            unavailable.join(", ")
        )
        .into();
    }
    Ok(list)
}

async fn range(
    ctx: &ExtractContext<'_>,
    url: &str,
    original: &str,
    size: u64,
    start: u64,
    len: u64,
) -> Result<Vec<u8>, ExtractError> {
    let end = start + len.min(size - start) - 1;
    let mut req = ExtractorHttpRequest::get(url)
        .with_header("user-agent", "Savor/1.0")
        .with_header("referer", HOME)
        .with_header("range", format!("bytes={start}-{end}"));
    req.timeout = ctx.timeout;
    let mut res = ctx.http.get(req).await?;
    // O endereço público redireciona para o original. O plano guarda apenas
    // o link permanente, sem os parâmetros temporários do destino.
    if let Some(query) = res.final_url.find('?') {
        res.final_url.truncate(query);
    }
    let expected = if res.status_code != 206 && res.final_url == url {
        url
    } else {
        original
    };
    check_response(&res, expected, 206)?;
    if res.header("content-type").and_then(|s| s.split(';').next()) != Some("video/mp4")
        || res.header("content-range") != Some(format!("bytes {start}-{end}/{size}").as_str())
        || res.body.len() as u64 != end - start + 1
    {
        return Err(missing());
    }
    Ok(res.body)
}

fn header(b: &[u8]) -> Result<(u64, usize, &[u8]), ExtractError> {
    let size = u32::from_be_bytes(*b.first_chunk().ok_or_else(missing)?);
    let kind = b.get(4..8).ok_or_else(missing)?;
    match size {
        1 => {
            let large = u64::from_be_bytes(*b[8..].first_chunk().ok_or_else(missing)?);
            if large < 16 {
                return Err(missing());
            }
            Ok((large, 16, kind))
        }
        8.. => Ok((size.into(), 8, kind)),
        _ => Err(missing()),
    }
}

fn atom<'a>(data: &mut &'a [u8]) -> Result<(&'a [u8], &'a [u8]), ExtractError> {
    let (len, start, kind) = header(data)?;
    let (full, rest) = data
        .split_at_checked(usize::try_from(len).map_err(|_| missing())?)
        .ok_or_else(missing)?;
    *data = rest;
    Ok((kind, &full[start..]))
}

fn child<'a>(mut data: &'a [u8], name: &[u8]) -> Result<&'a [u8], ExtractError> {
    while !data.is_empty() {
        let (kind, body) = atom(&mut data)?;
        if kind == name {
            return Ok(body);
        }
    }
    Err(missing())
}

fn tracks(mut moov: &[u8]) -> Result<(), ExtractError> {
    let (mut video, mut audio) = (false, false);
    while !moov.is_empty() {
        let (kind, track) = atom(&mut moov)?;
        if kind == b"pssh" {
            return Err(ExtractError::DrmProtected("MP4 protegido".into()));
        }
        if kind != b"trak" {
            continue;
        }
        let mdia = child(track, b"mdia")?;
        let handler = child(mdia, b"hdlr")?.get(8..12).ok_or_else(missing)?;
        if handler != b"vide" && handler != b"soun" {
            continue;
        }
        let stsd = child(child(child(mdia, b"minf")?, b"stbl")?, b"stsd")?;
        if stsd.get(4..8) != Some(&1u32.to_be_bytes()) {
            return Err(missing());
        }
        let mut entries = stsd.get(8..).ok_or_else(missing)?;
        let (codec, sample) = atom(&mut entries)?;
        if !entries.is_empty() || sample.len() < 8 {
            return Err(missing());
        }
        match (handler, codec) {
            (_, b"encv" | b"enca") => {
                return Err(ExtractError::DrmProtected("Faixa MP4 protegida".into()))
            }
            (b"vide", b"avc1") => video = true,
            (b"soun", b"mp4a") => audio = true,
            _ => {}
        }
    }
    if video && audio {
        Ok(())
    } else {
        Err(missing())
    }
}

// O índice pode vir depois do mdat. Pular os dados da mídia pelo tamanho da caixa.
async fn check_mp4(
    ctx: &ExtractContext<'_>,
    url: &str,
    original: &str,
    size: u64,
) -> Result<(), ExtractError> {
    let mut start = 0;
    let mut bytes = range(ctx, url, original, size, 0, 8192).await?;
    let mut data = bytes.as_slice();
    let mut jumped = false;
    while start < size {
        if data.len() < 16 {
            // ponytail: uma segunda janela cobre o índice após mdat. Layouts fragmentados ficam de fora.
            if jumped || start == 0 {
                return Err(missing());
            }
            jumped = true;
            bytes = range(ctx, url, original, size, start, 8192).await?;
            data = &bytes;
        }
        let (len, offset, kind) = header(data)?;
        if len > size - start || (start == 0 && kind != b"ftyp") {
            return Err(missing());
        }
        match kind {
            b"moov" => {
                // ponytail: o host limita respostas em memória a 16 MiB. Índices maiores exigem leitura por faixa.
                if len > 16 * 1024 * 1024 {
                    return Err(missing());
                }
                if len <= data.len() as u64 {
                    return tracks(&data[offset..len as usize]);
                }
                let mut index = data[offset..].to_vec();
                let read = data.len() as u64;
                index.extend(range(ctx, url, original, size, start + read, len - read).await?);
                return tracks(&index);
            }
            b"ftyp" | b"free" | b"wide" | b"mdat" | b"skip" => {}
            b"pssh" => return Err(ExtractError::DrmProtected("MP4 protegido".into())),
            _ => return Err(missing()),
        }
        start += len;
        data = data
            .get(usize::try_from(len).unwrap_or(usize::MAX)..)
            .unwrap_or_default();
    }
    Err(missing())
}

async fn video(ctx: &ExtractContext<'_>, claim: &Value) -> Result<ResolvedResource, ExtractError> {
    let mut out = resource(claim, MediaKind::Video)?;
    let id = claim_id(claim)?;
    let value = &claim["value"];
    let source = &value["source"];
    let uri = claim["permanent_url"].as_str().ok_or_else(missing)?;
    if uri
        != format!(
            "lbry://{}#{id}",
            claim["name"].as_str().ok_or_else(missing)?
        )
        || source["media_type"] != "video/mp4"
    {
        return Err(missing());
    }
    let hash = source["hash"]
        .as_str()
        .filter(|s| hex(s, 96))
        .ok_or_else(missing)?;
    let sd = source["sd_hash"]
        .as_str()
        .filter(|s| hex(s, 96))
        .ok_or_else(missing)?;
    let size = source["size"]
        .as_str()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|n| *n > 0)
        .ok_or_else(missing)?;
    let dimension = |key: &str| {
        value["video"][key]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(missing)
    };
    let (w, h) = (dimension("width")?, dimension("height")?);
    let result = rpc(ctx, "get", json!({"uri":uri})).await?;
    let url = result["streaming_url"].as_str().ok_or_else(missing)?;
    if url != format!("https://player.odycdn.com/v6/streams/{id}/{}.mp4", &sd[..6]) {
        return Err(missing());
    }
    media_get(ctx, HOME, false).await?;
    let name = claim["name"].as_str().ok_or_else(missing)?;
    let download = format!("{HOME}$/download/{name}/{id}");
    check_mp4(ctx, &download, url, size).await?;
    let mut format = MediaFormat::new(
        format!("original-{hash}"),
        "mp4",
        MediaKind::Video,
        Protocol::Direct,
    );
    format.url = Some(MediaUrl::parse(&download)?);
    format.http_headers = Some(media_headers());
    format.byte_count = Some(ByteCount::from_bytes(size));
    format.resolution = Some(Resolution::new(w.into(), h.into()));
    format.quality_score = h.into();
    format.quality_label = Some(format!("{h}p"));
    format.vcodec = Some("avc1".into());
    format.acodec = Some("mp4a".into());
    out.formats.push(format);
    Ok(out)
}

fn live_url(base: &MediaUrl, relative: &str) -> Result<MediaUrl, ExtractError> {
    let u = base.as_url().join(relative).map_err(|_| missing())?;
    if u.scheme() != "https"
        || u.host_str() != Some("cloud.odysee.live")
        || u.port().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return Err(missing());
    }
    MediaUrl::parse(u.as_str()).map_err(|_| missing())
}

fn media_headers() -> HashMap<String, String> {
    [
        ("referer".into(), HOME.into()),
        ("user-agent".into(), "Savor/1.0".into()),
    ]
    .into()
}

async fn media_get(
    ctx: &ExtractContext<'_>,
    url: &str,
    segment: bool,
) -> Result<Vec<u8>, ExtractError> {
    let mut req = ExtractorHttpRequest::get(url).with_header("user-agent", "Savor/1.0");
    if url != HOME {
        req = req.with_header("referer", HOME);
    }
    if segment {
        req = req.with_header("range", "bytes=0-131071");
    }
    req.timeout = ctx.timeout;
    let response = ctx.http.get(req).await?;
    let status = if segment && response.status_code == 206 {
        206
    } else {
        200
    };
    check_response(&response, url, status)?;
    Ok(response.body)
}

async fn hls(ctx: &ExtractContext<'_>, url: &MediaUrl) -> Result<HlsPlaylist, ExtractError> {
    let body = media_get(ctx, url.as_str(), false).await?;
    let text = std::str::from_utf8(&body).map_err(|_| missing())?;
    if text
        .lines()
        .map(str::trim)
        .any(|l| l.starts_with("#EXT-X-KEY:") || l.starts_with("#EXT-X-SESSION-KEY:"))
    {
        return Err(ExtractError::DrmProtected("HLS protegido".into()));
    }
    parse_hls_playlist(text).map_err(|_| missing())
}

// ponytail: PAT e PMT de um único pacote por tabela nas amostras. Para tabelas
// fragmentadas será preciso remontar as seções antes de ler os tipos das faixas.
fn table(data: &[u8], pid: u16, table_id: u8) -> Option<&[u8]> {
    for packet in data.as_chunks::<188>().0 {
        if packet[0] != 0x47
            || packet[1] & 0xc0 != 0x40
            || packet[3] & 0xd0 != 0x10
            || u16::from_be_bytes([packet[1], packet[2]]) & 0x1fff != pid
        {
            continue;
        }
        let start = if packet[3] & 0x20 != 0 {
            5 + packet[4] as usize
        } else {
            4
        };
        let s = packet.get(start + 1 + *packet.get(start)? as usize..)?;
        if *s.first()? != table_id {
            continue;
        }
        let len = u16::from_be_bytes([*s.get(1)?, *s.get(2)?]) & 0xfff;
        return s.get(..(len as usize).checked_sub(1)?);
    }
    None
}

fn ts_tracks(data: &[u8]) -> Option<()> {
    let pat = table(data, 0, 0)?;
    let program = pat
        .get(8..)?
        .as_chunks::<4>()
        .0
        .iter()
        .find(|e| e[0] != 0 || e[1] != 0)?;
    let pmt = table(
        data,
        u16::from_be_bytes([program[2], program[3]]) & 0x1fff,
        2,
    )?;
    let desc_len = |s: &[u8]| (u16::from_be_bytes([s[0], s[1]]) & 0xfff) as usize;
    let mut entries = pmt.get(12 + desc_len(pmt.get(10..12)?)..)?;
    let (mut video, mut audio) = (false, false);
    while !entries.is_empty() {
        let entry = entries.get(..5)?;
        video |= entry[0] == 0x1b;
        audio |= entry[0] == 0x0f;
        entries = entries.get(5 + desc_len(&entry[3..])..)?;
    }
    (video && audio).then_some(())
}

async fn live(ctx: &ExtractContext<'_>, claim: &Value) -> Result<ResolvedResource, ExtractError> {
    let mut out = resource(claim, MediaKind::LiveStream)?;
    let channel = claim_id(&claim["signing_channel"])?;
    let mut request = ExtractorHttpRequest::post(
        LIVE_STATUS,
        format!("channel_claim_id={channel}").into_bytes(),
    )
    .with_header("user-agent", "Savor/1.0")
    .with_header("content-type", "application/x-www-form-urlencoded");
    request.timeout = ctx.timeout;
    let response = ctx.http.post(request).await?;
    check_response(&response, LIVE_STATUS, 200)?;
    let status: Value = serde_json::from_slice(&response.body).map_err(|_| missing())?;
    let data = &status["data"];
    let active = &data["ActiveClaim"];
    if status["success"] != true
        || data["Live"] != true
        || data["ChannelClaimID"] != channel
        || active["ClaimID"] != claim_id(claim)?
    {
        return Err(ExtractError::ExtractionFailed(
            "Transmissão do Odysee fora do ar ou diferente da solicitada".into(),
        ));
    }
    if active["Protected"] != false {
        return Err(denied());
    }
    let url = data["VideoURL"].as_str().ok_or_else(missing)?;
    if url != format!("https://cloud.odysee.live/content/{channel}/master.m3u8") {
        return Err(missing());
    }
    let master_url = MediaUrl::parse(url)?;
    media_get(ctx, HOME, false).await?;
    let list = hls(ctx, &master_url).await?;
    let HlsPlaylist::Master(master) = &list else {
        return Err(missing());
    };
    for v in &master.variants {
        live_url(&master_url, &v.uri)?;
        if v.resolution
            .is_none_or(|r| r.width == 0 || r.height == 0 || r.width > 65535 || r.height > 65535)
            || v.audio_group.is_some()
            || v.video_group.is_some()
        {
            return Err(missing());
        }
    }
    if !master.renditions.is_empty() {
        return Err(missing());
    }
    let variant = select_hls_variant(&list, &HlsSelectionCriteria::default())
        .map_err(|_| missing())?
        .variant
        .ok_or_else(missing)?;
    let resolution = variant.resolution.ok_or_else(missing)?;
    let media_url = live_url(&master_url, &variant.uri)?;
    let HlsPlaylist::Media(media) = hls(ctx, &media_url).await? else {
        return Err(missing());
    };
    if media.is_endlist || media.init_segment.is_some() {
        return Err(missing());
    }
    for s in &media.segments {
        live_url(&media_url, &s.uri)?;
        if s.key.is_some() || s.init_segment.is_some() || s.byte_range.is_some() {
            return Err(missing());
        }
    }
    let segment = media.segments.last().ok_or_else(missing)?;
    let sample = live_url(&media_url, &segment.uri)?;
    ts_tracks(&media_get(ctx, sample.as_str(), true).await?).ok_or_else(missing)?;
    let mut format = MediaFormat::new("hls", "m3u8", MediaKind::LiveStream, Protocol::Hls);
    format.url = Some(master_url);
    format.quality_score = resolution.height as i32;
    format.resolution = Some(Resolution::new(
        resolution.width as u32,
        resolution.height as u32,
    ));
    format.bitrate = Some(Bitrate::from_bps(variant.bandwidth));
    format.vcodec = Some("avc1".into());
    format.acodec = Some("mp4a".into());
    format.http_headers = Some(media_headers());
    format.extra = Some(json!({"hls_start_at_live_edge":true}));
    out.extra_metadata = json!({"is_live":true,"stream_type":"live"});
    out.formats.push(format);
    Ok(out)
}

#[async_trait]
impl Extractor for OdyseeExtractor {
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
        let route = route(&url).ok_or_else(|| {
            ExtractError::UnsupportedUrl(
                "Use um vídeo, uma live ou uma playlist pública do Odysee".into(),
            )
        })?;
        match route {
            Route::Collection(id) => {
                let claim = search(&ctx, &[id]).await?.pop().ok_or_else(missing)?;
                playlist(&ctx, &claim).await
            }
            Route::Claim {
                uri,
                name,
                prefix,
                channel,
            } => {
                let obj = rpc(&ctx, "resolve", json!({"urls":[uri]})).await?;
                let claim = &obj[&uri];
                if !claim_id(claim)?.starts_with(prefix) || claim["name"] != name {
                    return Err(missing());
                }
                if let Some((channel, prefix)) = channel {
                    let signer = &claim["signing_channel"];
                    if signer["name"] != format!("@{channel}")
                        || !claim_id(signer)?.starts_with(prefix)
                    {
                        return Err(missing());
                    }
                }
                if claim["value_type"] == "collection" {
                    return playlist(&ctx, claim).await;
                }
                if claim["value"]["source"].is_null() && claim["value"]["stream_type"].is_null() {
                    return live(&ctx, claim).await;
                }
                video(&ctx, claim).await
            }
        }
    }

    async fn refresh_media_url(
        &self,
        ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        let identity = &request.resource_identity;
        let id = identity.content_id.as_str();
        if identity.extractor_id != self.descriptor.id
            || identity.platform_id.as_str() != "odysee"
            || !hex(id, 40)
        {
            return Err(missing());
        }
        let claim = search(&ctx, &[id]).await?.pop().ok_or_else(missing)?;
        if claim["value"]["source"]["hash"].as_str() != request.format_id.strip_prefix("original-")
        {
            return Err(missing());
        }
        video(&ctx, &claim)
            .await?
            .formats
            .into_iter()
            .next()
            .and_then(|f| f.url)
            .map(|url| {
                RefreshedMedia::new(url)
                    .with_header("referer", HOME)
                    .with_header("user-agent", "Savor/1.0")
            })
            .ok_or_else(missing)
    }
}
