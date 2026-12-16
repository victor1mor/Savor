//! Vídeos em partes, coleções, favoritos públicos e lives HLS do Bilibili sem sessão.
#![deny(unsafe_code)]

use crate::youtube::PLAYLIST_INCOMPLETE_KEY;
use async_trait::async_trait;
use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{CollectionInfo, MediaKind, Protocol};
use savor_domain::resource::{ResolvedResource, ResourceIdentity};
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::{Bitrate, ByteCount, FrameRate, Resolution};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, MatchScore,
    RefreshRequest, RefreshedMedia,
};
use savor_media::hls::{model::HlsPlaylist, parser::parse_hls_playlist};
use serde_json::{json, Value};
use std::collections::HashSet;

const HOSTS: [&str; 4] = [
    "www.bilibili.com",
    "player.bilibili.com",
    "live.bilibili.com",
    "space.bilibili.com",
];
const API: &str = "https://api.bilibili.com/x";
const LIVE: &str = "https://api.live.bilibili.com";

#[derive(Debug, Clone)]
pub struct BilibiliExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for BilibiliExtractor {
    fn default() -> Self {
        Self::new()
    }
}
impl BilibiliExtractor {
    pub fn is_supported_host(host: &str) -> bool {
        HOSTS.contains(&host)
    }

    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Bilibili",
                env!("CARGO_PKG_VERSION"),
                vec![],
            ),
        })
    }
    pub fn try_new() -> SavorResult<Self> {
        Ok(Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::parse("bilibili")?,
                "Bilibili",
                env!("CARGO_PKG_VERSION"),
                HOSTS
                    .into_iter()
                    .map(HostKey::parse)
                    .collect::<SavorResult<_>>()?,
            ),
        })
    }
}

enum Route {
    Video {
        id: String,
        part: Option<u64>,
        cid: Option<u64>,
    },
    List(u64),
    Collection {
        owner: u64,
        season: u64,
    },
    Live(u64),
}
fn positive(s: &str) -> Option<u64> {
    if s.starts_with('0') || !s.bytes().all(|x| x.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}
fn bv(s: &str) -> bool {
    s.len() == 12 && s.starts_with("BV") && s.bytes().all(|x| x.is_ascii_alphanumeric())
}
fn route(url: &CanonicalUrl) -> Option<Route> {
    let u = url.as_url();
    if u.scheme() != "https"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
    {
        return None;
    }
    let path = u.path().strip_suffix('/').unwrap_or(u.path());
    let mut id = None;
    let embed = match u.host_str()? {
        "live.bilibili.com" => return Some(Route::Live(positive(path.strip_prefix('/')?)?)),
        "space.bilibili.com" => {
            let (profile, detail) = path.strip_prefix('/')?.split_once('/')?;
            let owner = positive(profile)?;
            let mut sid = None;
            let mut season_type = false;
            for (key, value) in u.query_pairs() {
                match key.as_ref() {
                    "sid" if sid.is_none() => sid = Some(positive(&value)?),
                    "type" if !season_type && value == "season" => season_type = true,
                    "type" | "sid" | "season_id" | "series_id" | "bvid" | "aid" | "cid" | "p" => {
                        return None
                    }
                    _ => (),
                }
            }
            let season = match detail {
                "channel/collectiondetail" => sid?,
                _ if season_type && sid.is_none() => positive(detail.strip_prefix("lists/")?)?,
                _ => return None,
            };
            return Some(Route::Collection { owner, season });
        }
        "www.bilibili.com" => {
            if let Some(raw) = path.strip_prefix("/list/ml") {
                return Some(Route::List(positive(raw)?));
            }
            id = Some(path.strip_prefix("/video/")?.to_owned());
            false
        }
        "player.bilibili.com" if path == "/player.html" => true,
        _ => return None,
    };
    let (mut part, mut cid) = (None, None);
    for (key, v) in u.query_pairs() {
        match key.as_ref() {
            "p" if part.is_none() => part = Some(positive(&v)?),
            "cid" if embed && cid.is_none() => cid = Some(positive(&v)?),
            "bvid" if embed && id.is_none() && bv(&v) => id = Some(v.into_owned()),
            "aid" if embed && id.is_none() => id = Some(format!("av{}", positive(&v)?)),
            "aid" | "bvid" | "cid" | "p" | "episodeId" | "ep_id" => return None,
            _ => (),
        }
    }
    let id = id?;
    if !bv(&id) {
        positive(id.strip_prefix("av")?)?;
    }
    Some(Route::Video { id, part, cid })
}

fn failed(reason: &str) -> ExtractError {
    ExtractError::ExtractionFailed(format!("Bilibili: {reason}"))
}
fn invalid() -> ExtractError {
    failed("resposta inválida ou incompleta")
}
fn restricted() -> ExtractError {
    ExtractError::AuthenticationRequired("O Bilibili exige acesso autorizado".into())
}
fn protected() -> ExtractError {
    ExtractError::DrmProtected("Mídia protegida do Bilibili".into())
}
fn flag(v: &Value) -> bool {
    v == true || v.as_u64().is_some_and(|n| n > 0)
}
fn number(v: &Value) -> Result<u64, ExtractError> {
    v.as_u64().filter(|n| *n > 0).ok_or_else(invalid)
}
fn label<'a>(v: &'a Value, fallback: &'a str) -> &'a str {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
}
fn check_access(d: &Value) -> Result<(), ExtractError> {
    if flag(&d["is_drm"])
        || flag(&d["drm"])
        || d["drm"].is_object()
        || flag(&d["drm_tech_type"])
        || d.get("ContentProtection").is_some_and(|v| !v.is_null())
    {
        return Err(protected());
    }
    if [
        "need_login",
        "need_vip",
        "is_preview",
        "is_locked",
        "encrypted",
        "private",
    ]
    .iter()
    .any(|k| flag(&d[*k]))
        || ["pay", "arc_pay", "ugc_pay"]
            .iter()
            .any(|k| flag(&d["rights"][*k]))
    {
        return Err(restricted());
    }
    Ok(())
}
fn media(raw: &str) -> Result<MediaUrl, ExtractError> {
    let m = MediaUrl::parse(raw).map_err(|_| invalid())?;
    let u = m.as_url();
    let host = u.host_str().ok_or_else(invalid)?;
    if u.scheme() != "https"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
        || u.fragment().is_some()
        || u.path() == "/"
        || !savor_domain::redaction::is_bilibili_cdn(host)
    {
        return Err(failed("endereço de mídia não permitido"));
    }
    Ok(m)
}
async fn get(ctx: &ExtractContext<'_>, url: &str) -> Result<Vec<u8>, ExtractError> {
    Ok(fetch(ctx, ExtractorHttpRequest::get(url)).await?.body)
}
async fn fetch(
    ctx: &ExtractContext<'_>,
    request: ExtractorHttpRequest,
) -> Result<savor_extractor_sdk::ExtractorHttpResponse, ExtractError> {
    let mut req = request.with_header("user-agent", "Savor/1.0");
    req.timeout = ctx.timeout;
    let url = req.url.clone();
    let r = ctx.http.get(req).await?;
    match r.status_code {
        200..=299 if r.final_url == url => Ok(r),
        401 => Err(restricted()),
        403 | 412 => Err(failed(&format!("acesso recusado (HTTP {})", r.status_code))),
        429 => {
            let wait = r
                .header("retry-after")
                .and_then(crate::retry_after)
                .map(|s| format!(" após {s}"))
                .unwrap_or_default();
            Err(SavorError::rate_limit(
                "BILIBILI_RATE_LIMITED",
                format!("Bilibili HTTP 429. Tente novamente{wait}"),
            )
            .into())
        }
        status @ 500..=599 => Err(SavorError::network(
            "BILIBILI_SERVER_ERROR",
            format!("Bilibili HTTP {status}"),
        )
        .into()),
        404 | 410 => Err(failed("recurso não encontrado")),
        _ => Err(invalid()),
    }
}
async fn data(ctx: &ExtractContext<'_>, url: &str) -> Result<Value, ExtractError> {
    let mut r: Value = serde_json::from_slice(&get(ctx, url).await?).map_err(|_| invalid())?;
    match r["code"].as_i64() {
        Some(0) if r["data"].is_object() => {
            check_access(&r["data"])?;
            Ok(r["data"].take())
        }
        Some(-101) => Err(restricted()),
        Some(-352) => Err(failed("consulta bloqueada (-352)")),
        Some(-404) => Err(failed("vídeo ausente (-404)")),
        Some(62002) => Err(failed("publicação não visível (62002)")),
        Some(60004) => Err(failed("sala inválida (60004)")),
        Some(n) if n != 0 => Err(failed(&format!("consulta recusada ({n})"))),
        _ => Err(invalid()),
    }
}
fn resource(
    id: &str,
    url: &str,
    kind: MediaKind,
    title: &str,
) -> Result<ResolvedResource, ExtractError> {
    Ok(ResolvedResource::new(
        ResourceIdentity::new(
            PlatformId::parse("bilibili")?,
            ExtractorId::parse("bilibili")?,
            ContentId::parse(id)?,
        ),
        CanonicalUrl::parse(url)?,
        kind,
        title,
    ))
}
fn add_child(
    parent: &mut ResolvedResource,
    mut child: ResolvedResource,
    index: u64,
    total: Option<u64>,
) {
    child.collection = Some(CollectionInfo {
        id: Some(parent.identity.content_id.as_str().to_owned()),
        name: parent.title.clone(),
        index: Some(index),
        total_items: total,
    });
    parent.children.push(child);
}

async fn playlist(
    ctx: &ExtractContext<'_>,
    id: u64,
    owner: Option<u64>,
) -> Result<ResolvedResource, ExtractError> {
    const SIZE: u64 = 20;
    let mut list = match owner {
        Some(profile) => resource(
            &format!("season_{id}"),
            &format!("https://space.bilibili.com/{profile}/lists/{id}?type=season"),
            MediaKind::Playlist,
            "Coleção do Bilibili",
        )?,
        None => resource(
            &format!("ml_{id}"),
            &format!("https://www.bilibili.com/list/ml{id}"),
            MediaKind::Playlist,
            "Favoritos do Bilibili",
        )?,
    };
    let mut seen = HashSet::new();
    let mut warnings = Vec::new();
    let mut announced = 0;
    let mut received = 0u64;
    let mut pn = 1u64;
    loop {
        let endpoint = if owner.is_some() {
            format!("{API}/space/fav/season/list?season_id={id}&pn={pn}&ps={SIZE}")
        } else {
            format!("{API}/v3/fav/resource/list?media_id={id}&ps={SIZE}&order=mtime&pn={pn}")
        };
        let page = data(ctx, &endpoint).await?;
        let info = &page["info"];
        if info["id"] != id || page.get("pn").is_some_and(|n| n != pn) {
            return Err(invalid());
        }
        if info["attr"].as_u64().is_some_and(|n| n & 1 != 0) {
            return Err(restricted());
        }
        if let Some(profile) = owner {
            check_access(info)?;
            if info["upper"]["mid"] != profile || info["season_type"] != 1 {
                return Err(failed("coleção incompatível com o link informado"));
            }
            if flag(&info["is_pay_season"]) {
                return Err(restricted());
            }
        }
        let count = info["media_count"].as_u64().ok_or_else(invalid)?;
        if pn == 1 {
            if owner.is_none() {
                list.title = label(&info["title"], "Favoritos do Bilibili").to_owned();
            }
            announced = count;
        } else if owner.is_some() && announced != count {
            return Err(failed("total da coleção mudou durante a leitura"));
        }
        let items = page["medias"].as_array().ok_or_else(invalid)?;
        // A coleção pode ignorar ps e devolver todos os vídeos sem has_more.
        let end = received
            .checked_add(items.len() as u64)
            .ok_or_else(invalid)?;
        if owner.is_some() && end > announced {
            return Err(failed("coleção maior que o total anunciado"));
        }
        let more = match page.get("has_more") {
            None if owner.is_some() => !items.is_empty() && end < announced,
            Some(v) => v.as_bool().ok_or_else(invalid)?,
            None => return Err(invalid()),
        };
        // Uma página inteira pode ser omitida. Só avançar no vazio se ainda houver posições anunciadas.
        if (owner.is_none() && items.len() > SIZE as usize)
            || (items.is_empty() && more && pn.saturating_mul(SIZE) >= announced)
        {
            return Err(failed("paginação sem progresso"));
        }
        for item in items {
            received += 1;
            let pos = received;
            let unavailable = item["attr"] == 9
                || item["title"] == "已失效视频"
                || item["unavailable"] == true
                || (owner.is_some() && item["state"].as_i64().is_some_and(|s| s != 0));
            if owner.is_some() && unavailable {
                warnings.push(format!("Vídeo na posição {pos} indisponível."));
                continue;
            }
            let bv_id = item["bvid"]
                .as_str()
                .filter(|s| bv(s))
                .ok_or_else(invalid)?;
            if !seen.insert(bv_id.to_owned()) {
                return Err(failed("ID repetido na playlist"));
            }
            let reason = if unavailable {
                Some("indisponível")
            } else if owner.is_none() && item["type"] != 2 {
                Some("tipo não suportado")
            } else {
                None
            };
            if let Some(reason) = reason {
                warnings.push(format!("{bv_id} (posição {pos}) {reason}."));
                continue;
            }
            let multiple = item["page"].as_u64().is_some_and(|n| n > 1);
            let child_id = if multiple {
                format!("parts_{bv_id}")
            } else {
                bv_id.to_owned()
            };
            let child = resource(
                &child_id,
                &format!("https://www.bilibili.com/video/{bv_id}/"),
                if multiple {
                    MediaKind::Playlist
                } else {
                    MediaKind::Video
                },
                label(&item["title"], bv_id),
            )?;
            add_child(&mut list, child, pos, None);
        }
        if !more {
            break;
        }
        pn = pn.checked_add(1).ok_or_else(invalid)?;
    }
    if announced > received {
        warnings.push(format!(
            "O Bilibili anunciou {announced}, retornou {received} e deixou {} sem ID.",
            announced - received
        ));
    }
    if list.children.is_empty() {
        return Err(failed(&format!(
            "playlist sem vídeos disponíveis. {}",
            warnings.join(" ")
        )));
    }
    for child in &mut list.children {
        if let Some(c) = &mut child.collection {
            c.total_items = Some(received);
        }
    }
    if !warnings.is_empty() {
        list.extra_metadata[PLAYLIST_INCOMPLETE_KEY] = warnings.join(" ").into();
    }
    Ok(list)
}

fn dash_formats(play: &Value, r: &mut ResolvedResource) -> Result<(), ExtractError> {
    let dash = &play["dash"];
    check_access(dash)?;
    // Somente a origem pública da página canônica, sem BV, parte ou parâmetros.
    let referer = r.canonical_url.as_url().join("/").map_err(|_| invalid())?;
    let mut highest = 0;
    for (name, ext, kind) in [
        ("video", "mp4", MediaKind::Video),
        ("audio", "m4a", MediaKind::Audio),
    ] {
        let tracks = dash[name]
            .as_array()
            .filter(|a| !a.is_empty())
            .ok_or_else(|| failed(&format!("DASH sem faixa de {name}")))?;
        let start = r.formats.len();
        for t in tracks {
            check_access(t)?;
            let id = number(&t["id"])?;
            let codec = t["codecs"]
                .as_str()
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 64
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
                })
                .ok_or_else(invalid)?;
            let uri = t["baseUrl"]
                .as_str()
                .or_else(|| t["base_url"].as_str())
                .ok_or_else(invalid)?;
            let mut f = MediaFormat::new(
                format!("{name}-{id}-{codec}"),
                ext,
                kind.clone(),
                Protocol::Direct,
            );
            f.url = Some(media(uri)?);
            f.http_headers = Some([("referer".into(), referer.to_string())].into());
            f.bitrate = Some(Bitrate::from_bps(number(&t["bandwidth"])?));
            if kind == MediaKind::Video {
                highest = highest.max(id);
                let size = |k: &str| u32::try_from(number(&t[k])?).map_err(|_| invalid());
                f.resolution = Some(Resolution::new(size("width")?, size("height")?));
                f.frame_rate = t["frameRate"]
                    .as_str()
                    .and_then(|s| s.parse::<f32>().ok())
                    .filter(|fps| fps.is_finite() && *fps > 0.)
                    .map(FrameRate::new);
                f.vcodec = Some(codec.to_owned());
            } else {
                f.acodec = Some(codec.to_owned());
            }
            r.formats.push(f);
        }
        // A API alterna a ordem de faixas empatadas entre o plano e a transferência.
        r.formats[start..].sort_unstable_by(|a, b| a.format_id.cmp(&b.format_id));
    }
    let reported = play["quality"].as_u64();
    r.extra_metadata = json!({
        "duration_ms": number(&play["timelength"])?,
        "reported_quality": reported,
        "highest_video_id": highest,
        "quality_below_reported": reported.is_some_and(|q| highest < q)
    });
    Ok(())
}
async fn mp4_range(
    ctx: &ExtractContext<'_>,
    url: &MediaUrl,
    referer: &str,
    size: u64,
    start: u64,
    len: u64,
) -> Result<Vec<u8>, ExtractError> {
    let end = start + len.min(size - start) - 1;
    let request = ExtractorHttpRequest::get(url.as_str())
        .with_header("referer", referer)
        .with_header("range", format!("bytes={start}-{end}"));
    let r = fetch(ctx, request).await?;
    if r.status_code != 206
        || r.header("content-range") != Some(format!("bytes {start}-{end}/{size}").as_str())
        || r.body.len() as u64 != end - start + 1
    {
        return Err(failed("intervalo inválido no MP4"));
    }
    Ok(r.body)
}

async fn video(
    ctx: &ExtractContext<'_>,
    id: &str,
    part: Option<u64>,
    cid: Option<u64>,
) -> Result<ResolvedResource, ExtractError> {
    let param = if bv(id) {
        format!("bvid={id}")
    } else {
        format!(
            "aid={}",
            id.strip_prefix("av")
                .and_then(positive)
                .ok_or_else(invalid)?
        )
    };
    let d = data(ctx, &format!("{API}/web-interface/view?{param}")).await?;
    let bvid = d["bvid"].as_str().filter(|s| bv(s)).ok_or_else(invalid)?;
    if (bvid != id && id != format!("av{}", number(&d["aid"])?))
        || d["state"] != 0
        || !label(&d["redirect_url"], "").is_empty()
        || flag(&d["rights"]["is_stein_gate"])
    {
        return Err(failed("publicação incompatível ou indisponível"));
    }
    let pages = d["pages"]
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or_else(invalid)?;
    let total = pages.len() as u64;
    if d.get("videos").is_some_and(|v| v != total) {
        return Err(failed("lista de partes incompleta"));
    }
    let title = label(&d["title"], bvid);
    let base = format!("https://www.bilibili.com/video/{bvid}/");
    let all = total > 1 && part.is_none() && cid.is_none();
    let mut list = resource(&format!("parts_{bvid}"), &base, MediaKind::Playlist, title)?;
    let mut found = None;
    let mut seen = HashSet::new();
    for (index, p) in pages.iter().enumerate() {
        let pos = index as u64 + 1;
        let key = number(&p["cid"])?;
        if p["page"] != pos || !seen.insert(key) {
            return Err(invalid());
        }
        if !all && !cid.map_or(pos == part.unwrap_or(1), |wanted| key == wanted) {
            continue;
        }
        let mut entry = resource(&format!("{bvid}_{key}"), &base, MediaKind::Video, title)?;
        if total > 1 {
            entry.canonical_url = CanonicalUrl::parse(&format!("{base}?p={pos}"))?;
            entry.title = format!("{title} ({pos}) {}", label(&p["part"], ""));
        }
        if all {
            add_child(&mut list, entry, pos, Some(total));
        } else {
            found = Some((entry, key, p["duration"].as_u64()));
        }
    }
    if all {
        return Ok(list);
    }
    let (mut entry, key, duration) = found.ok_or_else(|| failed("parte inexistente"))?;
    let play = data(
        ctx,
        &format!("{API}/player/playurl?bvid={bvid}&cid={key}&qn=127&fnval=4048&fourk=1"),
    )
    .await?;
    if play.get("cid").is_some_and(|c| c != key) || play.get("bvid").is_some_and(|v| v != bvid) {
        return Err(invalid());
    }
    let ms = number(&play["timelength"])?;
    if duration.is_some_and(|s| s > 0 && ms.saturating_add(2000) < s.saturating_mul(1000)) {
        return Err(failed("duração inferior à da parte publicada"));
    }
    dash_formats(&play, &mut entry)?;
    // O código anunciado pelo DASH não limita as ofertas do pedido progressivo.
    let mp4 = data(
        ctx,
        &format!("{API}/player/playurl?bvid={bvid}&cid={key}&qn=127&fnval=1&fourk=1"),
    )
    .await?;
    let quality = number(&mp4["quality"])?;
    if quality >= number(&entry.extra_metadata["highest_video_id"])? {
        if mp4.get("cid").is_some_and(|c| c != key)
            || mp4.get("bvid").is_some_and(|v| v != bvid)
            || mp4["video_codecid"] != 7
            || !mp4["format"]
                .as_str()
                .is_some_and(|name| name == "hdmp4" || name.starts_with("mp4"))
            || number(&mp4["timelength"])?.abs_diff(ms) > 2000
        {
            return Err(invalid());
        }
        let [file] = mp4["durl"].as_array().ok_or_else(invalid)?.as_slice() else {
            return Err(failed("MP4 progressivo fragmentado"));
        };
        check_access(file)?;
        if file["order"] != 1 || number(&file["length"])?.abs_diff(ms) > 2000 {
            return Err(invalid());
        }
        let url = media(file["url"].as_str().ok_or_else(invalid)?)?;
        let bytes = number(&file["size"])?;
        let headers = entry.formats[0].http_headers.as_ref().ok_or_else(invalid)?;
        let referer = headers.get("referer").ok_or_else(invalid)?;
        // O código de qualidade não informa as dimensões reais da faixa.
        let size = crate::mp4::check_mp4(bytes, |start, len| {
            mp4_range(ctx, &url, referer, bytes, start, len)
        })
        .await?
        .ok_or_else(invalid)?;
        let mut f = MediaFormat::new(
            format!("mp4-{quality}"),
            "mp4",
            MediaKind::Video,
            Protocol::Direct,
        );
        f.url = Some(url);
        f.http_headers = Some(headers.clone());
        f.byte_count = Some(ByteCount::from_bytes(bytes));
        f.bitrate = Some(Bitrate::from_bps(bytes.saturating_mul(8000) / ms));
        f.vcodec = Some("avc1".into());
        f.acodec = Some("mp4a".into());
        f.resolution = Some(size);
        f.quality_label = Some(format!("{} × {}", size.width, size.height));
        entry.formats.push(f);
        entry.extra_metadata["highest_video_id"] = json!(quality);
        entry.extra_metadata["quality_below_reported"] =
            json!(play["quality"].as_u64().is_some_and(|q| q > quality));
    }
    Ok(entry)
}

async fn live(ctx: &ExtractContext<'_>, input: u64) -> Result<ResolvedResource, ExtractError> {
    let init = data(ctx, &format!("{LIVE}/room/v1/Room/room_init?id={input}")).await?;
    if init["live_status"] != 1 || flag(&init["is_hidden"]) {
        return Err(failed("transmissão fora do ar ou oculta"));
    }
    let room = number(&init["room_id"])?;
    let start = number(&init["live_time"])?;
    if room != input && init["short_id"] != input {
        return Err(invalid());
    }
    let endpoint = format!(
        "{LIVE}/xlive/web-room/v2/index/getRoomPlayInfo?room_id={room}\
         &protocol=0,1&format=0,1,2&codec=0,1,2&qn=10000&platform=web"
    );
    let play = data(ctx, &endpoint).await?;
    if play["room_id"] != room || play["live_status"] != 1 || play["live_time"] != start {
        return Err(failed("a transmissão mudou ou terminou"));
    }
    let streams = play["playurl_info"]["playurl"]["stream"]
        .as_array()
        .ok_or_else(invalid)?;
    // ponytail: só a oferta HLS MPEG-TS foi confirmada com áudio. Não prometer FLV ou fMP4.
    let mut best = None;
    let mut offered = 0;
    for stream in streams {
        for f in stream["format"].as_array().into_iter().flatten() {
            for c in f["codec"].as_array().into_iter().flatten() {
                let qn = number(&c["current_qn"])?;
                offered = offered.max(qn);
                if stream["protocol_name"] != "http_hls"
                    || f["format_name"] != "ts"
                    || c["codec_name"] != "avc"
                {
                    continue;
                }
                check_access(c)?;
                if best.is_none_or(|(q, _)| qn > q) {
                    best = Some((qn, c));
                }
            }
        }
    }
    let (qn, c) = best.ok_or_else(|| failed("nenhuma live HLS AVC disponível"))?;
    if qn < offered {
        return Err(failed("a maior qualidade da live exige outro formato"));
    }
    let base = c["base_url"]
        .as_str()
        .filter(|s| s.starts_with('/') && !s.starts_with("//"))
        .ok_or_else(invalid)?;
    let u = &c["url_info"][0];
    let host = u["host"].as_str().ok_or_else(invalid)?;
    let extra = u["extra"].as_str().ok_or_else(invalid)?;
    let url = media(&format!("{host}{base}{extra}"))?;
    let body = get(ctx, url.as_str()).await?;
    let text = std::str::from_utf8(&body).map_err(|_| invalid())?;
    for line in text.lines().map(str::trim) {
        if let Some(attrs) = line
            .strip_prefix("#EXT-X-KEY:")
            .or_else(|| line.strip_prefix("#EXT-X-SESSION-KEY:"))
        {
            if savor_media::hls::parse_attributes(attrs)
                .get("METHOD")
                .map(String::as_str)
                != Some("NONE")
            {
                return Err(protected());
            }
        }
    }
    let HlsPlaylist::Media(list) = parse_hls_playlist(text).map_err(|_| invalid())? else {
        return Err(invalid());
    };
    if list.is_endlist || list.segments.is_empty() {
        return Err(failed("live encerrada ou sem segmentos"));
    }
    let mut duration = 0.;
    for seg in list.segments {
        if seg.init_segment.is_some() || !seg.duration.is_finite() || seg.duration <= 0. {
            return Err(invalid());
        }
        media(url.as_url().join(&seg.uri).map_err(|_| invalid())?.as_str())?;
        duration += seg.duration;
    }
    let mut r = resource(
        &format!("live_{room}_{start}"),
        &format!("https://live.bilibili.com/{room}"),
        MediaKind::LiveStream,
        &format!("Bilibili {room}"),
    )?;
    let mut f = MediaFormat::new(
        format!("hls-ts-avc-{qn}"),
        "m3u8",
        MediaKind::LiveStream,
        Protocol::Hls,
    );
    f.url = Some(url);
    if list.playlist_type.is_none() {
        f.extra = Some(json!({ "hls_start_at_live_edge": true }));
    }
    r.formats.push(f);
    r.extra_metadata = json!({
        "is_live": true,
        "stream_type": "live",
        "requested_qn": 10000,
        "current_qn": qn,
        "window_seconds": duration
    });
    Ok(r)
}
#[async_trait]
impl Extractor for BilibiliExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }
    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        if route(url).is_some() {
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
        match route(&url) {
            Some(Route::Video { id, part, cid }) => video(&ctx, &id, part, cid).await,
            Some(Route::List(id)) => playlist(&ctx, id, None).await,
            Some(Route::Collection { owner, season }) => playlist(&ctx, season, Some(owner)).await,
            Some(Route::Live(id)) => live(&ctx, id).await,
            None => Err(ExtractError::UnsupportedUrl(
                "URL do Bilibili inválida ou incompatível".into(),
            )),
        }
    }
    async fn refresh_media_url(
        &self,
        ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        let id = request.resource_identity.content_id.as_str();
        let (prefix, suffix) = id.rsplit_once('_').ok_or_else(invalid)?;
        let result = if let Some(room) = prefix.strip_prefix("live_").and_then(positive) {
            live(&ctx, room).await?
        } else if bv(prefix) {
            video(
                &ctx,
                prefix,
                None,
                Some(positive(suffix).ok_or_else(invalid)?),
            )
            .await?
        } else {
            return Err(invalid());
        };
        if result.identity != request.resource_identity {
            return Err(failed("identidade alterada na renovação"));
        }
        result
            .formats
            .into_iter()
            .find(|f| f.format_id == request.format_id)
            .and_then(|f| {
                Some(RefreshedMedia {
                    media_url: f.url?,
                    headers: f.http_headers.unwrap_or_default(),
                    expires_at: None,
                })
            })
            .ok_or_else(|| failed("formato original indisponível"))
    }
}
