#![deny(unsafe_code)]

//! Originais de publicações individuais e públicas do Bluesky.

use async_trait::async_trait;
use serde_json::Value;

use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_domain::value_objects::Resolution;
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore, RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};

const ID: &str = "bluesky";
const HOST: &str = "bsky.app";
const THREAD: &str = "https://public.api.bsky.app/xrpc/app.bsky.feed.getPostThread";
const BLOB: &str = "https://bsky.social/xrpc/com.atproto.sync.getBlob";

#[derive(Debug, Clone)]
pub struct BlueskyExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for BlueskyExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl BlueskyExtractor {
    pub fn try_new() -> SavorResult<Self> {
        Ok(Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::parse(ID)?,
                "Bluesky",
                "0.5.0",
                vec![HostKey::parse(HOST)?],
            ),
        })
    }

    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Bluesky",
                "0.5.0",
                Vec::new(),
            ),
        })
    }

    pub fn is_supported_host(host: &str) -> bool {
        host.eq_ignore_ascii_case(HOST)
    }
}

fn domain(name: &str) -> bool {
    name.len() <= 253
        && name
            .rsplit_once('.')
            .is_some_and(|(_, tld)| tld.starts_with(|c: char| c.is_ascii_alphabetic()))
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

fn base32(value: &str) -> bool {
    value
        .bytes()
        .all(|c| c.is_ascii_lowercase() || matches!(c, b'2'..=b'7'))
}

fn valid_did(actor: &str) -> bool {
    actor
        .strip_prefix("did:plc:")
        .is_some_and(|key| key.len() == 24 && base32(key))
        || actor.strip_prefix("did:web:").is_some_and(domain)
}

fn post_route(url: &CanonicalUrl) -> Option<(&str, &str)> {
    let url = url.as_url();
    if url.host_str()? != HOST
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let path = url.path().strip_prefix("/profile/")?;
    let (actor, tid) = path
        .strip_suffix('/')
        .unwrap_or(path)
        .split_once("/post/")?;
    ((domain(actor) || valid_did(actor))
        && tid.len() == 13
        && base32(tid)
        && tid.as_bytes()[0] <= b'j')
        .then_some((actor, tid))
}

fn missing() -> ExtractError {
    ExtractError::ExtractionFailed("Publicação do Bluesky ausente ou sem mídia válida".into())
}

fn denied() -> ExtractError {
    ExtractError::AuthenticationRequired("O Bluesky recusou o acesso público à publicação".into())
}

fn check_access(node: &Value) -> Result<(), ExtractError> {
    if node["isPrivate"] == true
        || node["blocked"] == true
        || node["$type"] == "app.bsky.feed.defs#blockedPost"
        || matches!(
            node["error"].as_str(),
            Some("AuthRequired" | "AuthenticationRequired" | "BlockedActor" | "BlockedByActor")
        )
        || node["labels"].as_array().is_some_and(|labels| {
            labels
                .iter()
                .any(|label| matches!(label["val"].as_str(), Some("!no-unauthenticated" | "!hide")))
        })
    {
        return Err(denied());
    }
    if node["drm"] == true || node["error"] == "DrmProtected" {
        return Err(ExtractError::DrmProtected(
            "Mídia do Bluesky protegida por DRM".into(),
        ));
    }
    if node["isDeleted"] == true || node["notFound"] == true || node["error"] == "NotFound" {
        return Err(missing());
    }
    Ok(())
}

fn response_json(response: &ExtractorHttpResponse, api: &str) -> Result<Value, ExtractError> {
    match response.status_code {
        200 | 400 => {}
        401 | 403 => return Err(denied()),
        429 => {
            let when = response
                .header("retry-after")
                .and_then(crate::retry_after)
                .map_or_else(|| "mais tarde".into(), |wait| format!("após {wait}"));
            return Err(SavorError::rate_limit(
                "BLUESKY_RATE_LIMITED",
                format!("O Bluesky limitou os pedidos (HTTP 429). Tente {when}"),
            )
            .into());
        }
        status @ 500..=599 => {
            return Err(SavorError::network(
                "BLUESKY_SERVER_ERROR",
                format!("O Bluesky respondeu com HTTP {status}"),
            )
            .into())
        }
        _ => return Err(missing()),
    }
    if response.final_url != api {
        let target = CanonicalUrl::parse(&response.final_url).map_err(|_| missing())?;
        return Err(match target.as_url().path().trim_end_matches('/') {
            "/login" | "/signin" => denied(),
            _ => missing(),
        });
    }
    let data: Value = serde_json::from_slice(&response.body).map_err(|_| missing())?;
    check_access(&data)?;
    let thread = &data["thread"];
    check_access(thread)?;
    if !response.is_success() || thread["$type"] != "app.bsky.feed.defs#threadViewPost" {
        return Err(missing());
    }
    Ok(data)
}

fn resolution(item: &Value) -> Option<Resolution> {
    let aspect = &item["aspectRatio"];
    let width = u32::try_from(aspect["width"].as_u64()?).ok()?;
    let height = u32::try_from(aspect["height"].as_u64()?).ok()?;
    (width > 0 && height > 0).then_some(Resolution::new(width, height))
}

fn original(
    did: &str,
    item: &Value,
    view: &Value,
    video: bool,
) -> Result<MediaFormat, ExtractError> {
    let blob = &item[if video { "video" } else { "image" }];
    check_access(item)?;
    check_access(view)?;
    check_access(blob)?;
    let cid = blob["ref"]["$link"].as_str().ok_or_else(missing)?;
    let bytes = blob["size"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(missing)?;
    if blob["$type"] != "blob" || cid.len() != 59 || !cid.starts_with("bafkrei") || !base32(cid) {
        return Err(missing());
    }
    let (kind, ext) = match (video, blob["mimeType"].as_str()) {
        (true, Some("video/mp4")) => (MediaKind::Video, "mp4"),
        (false, Some("image/jpeg")) => (MediaKind::Image, "jpg"),
        (false, Some("image/png")) => (MediaKind::Image, "png"),
        (false, Some("image/webp")) => (MediaKind::Image, "webp"),
        _ => return Err(missing()),
    };

    // Só use o original se o mesmo arquivo estiver visível na resposta pública.
    let encoded = did.replace(':', "%3A");
    if video {
        let playlist = format!("https://video.bsky.app/watch/{encoded}/{cid}/playlist.m3u8");
        if view["cid"] != cid || view["playlist"] != playlist {
            return Err(missing());
        }
    } else {
        let full = view["fullsize"].as_str().ok_or_else(missing)?;
        if full.strip_suffix("@jpeg").unwrap_or(full)
            != format!("https://cdn.bsky.app/img/feed_fullsize/plain/{did}/{cid}")
        {
            return Err(missing());
        }
    }
    let mut format = MediaFormat::new("original", ext, kind, Protocol::Direct);
    format.url = Some(MediaUrl::parse(&format!("{BLOB}?did={encoded}&cid={cid}"))?);
    format.byte_count = Some(bytes.into());
    format.resolution = resolution(item);
    Ok(format)
}

fn formats(post: &Value, did: &str) -> Result<Vec<MediaFormat>, ExtractError> {
    let mut embed = &post["record"]["embed"];
    let mut view = &post["embed"];
    if embed["$type"] == "app.bsky.embed.recordWithMedia" {
        check_access(embed)?;
        check_access(view)?;
        if view["$type"] != "app.bsky.embed.recordWithMedia#view" {
            return Err(missing());
        }
        embed = &embed["media"];
        view = &view["media"];
    }
    check_access(embed)?;
    check_access(view)?;
    let kind = embed["$type"].as_str().ok_or_else(missing)?;
    if view["$type"] != format!("{kind}#view") {
        return Err(missing());
    }
    let (field, limit) = match kind {
        "app.bsky.embed.video" => return Ok(vec![original(did, embed, view, true)?]),
        "app.bsky.embed.images" => ("images", 4),
        "app.bsky.embed.gallery" => ("items", 20),
        _ => return Err(missing()),
    };
    let items = embed[field].as_array().ok_or_else(missing)?;
    let views = view[field].as_array().ok_or_else(missing)?;
    if items.is_empty() || items.len() > limit || items.len() != views.len() {
        return Err(missing());
    }
    items
        .iter()
        .zip(views)
        .map(|(item, public)| {
            if field == "items"
                && (item["$type"] != "app.bsky.embed.gallery#image"
                    || public["$type"] != "app.bsky.embed.gallery#viewImage")
            {
                return Err(missing());
            }
            original(did, item, public, false)
        })
        .collect()
}

#[async_trait]
impl Extractor for BlueskyExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        if post_route(url).is_some() {
            MatchScore::Exact(100)
        } else if url.as_url().host_str() == Some(HOST) {
            // Uma rota inválida do site também deve ser recusada se terminar em .m3u8 ou .mpd.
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
        let (actor, tid) = post_route(&url).ok_or_else(|| {
            ExtractError::UnsupportedUrl("Use uma publicação individual do Bluesky".into())
        })?;
        let actor = actor.to_ascii_lowercase();
        let canonical = CanonicalUrl::parse(&format!("https://{HOST}/profile/{actor}/post/{tid}"))?;
        let mut api = CanonicalUrl::parse(THREAD)?.as_url().clone();
        api.query_pairs_mut()
            .append_pair("uri", &format!("at://{actor}/app.bsky.feed.post/{tid}"))
            .append_pair("depth", "0")
            .append_pair("parentHeight", "0");
        let mut request =
            ExtractorHttpRequest::get(api.as_str()).with_header("user-agent", "Savor/1.0");
        request.timeout = ctx.timeout;
        let response = ctx.http.get(request).await?;
        let data = response_json(&response, api.as_str())?;
        let post = &data["thread"]["post"];
        let author = &post["author"];
        check_access(post)?;
        check_access(author)?;
        check_access(&post["record"])?;
        let did = author["did"]
            .as_str()
            .filter(|s| valid_did(s))
            .ok_or_else(missing)?;
        let uri = post["uri"].as_str().ok_or_else(missing)?;
        let same_actor = if actor.starts_with("did:") {
            actor == did
        } else {
            author["handle"] == actor
        };
        if !same_actor
            || uri != format!("at://{did}/app.bsky.feed.post/{tid}")
            || post["record"]["$type"] != "app.bsky.feed.post"
        {
            return Err(missing());
        }

        let digest = blake3::hash(uri.as_bytes()).to_hex();
        let builder = |suffix: &str, kind| -> SavorResult<ResolvedResourceBuilder> {
            let key = format!("{}{}", &digest[..32], suffix);
            Ok(ResolvedResourceBuilder::new()
                .identity(
                    PlatformId::parse(ID)?,
                    self.descriptor.id.clone(),
                    ContentId::parse(&format!("bluesky_{key}"))?,
                )
                .canonical_url(canonical.clone())
                .title(format!("Bluesky {key}"))
                .kind(kind))
        };
        let mut media = formats(post, did)?;
        if media.len() == 1 {
            let format = media.remove(0);
            return builder("", format.media_kind.clone())?
                .add_format(format)
                .build();
        }
        let mut gallery = builder("", MediaKind::Gallery)?;
        for (index, format) in media.into_iter().enumerate() {
            let child = builder(&format!("_{}", index + 1), format.media_kind.clone())?
                .add_format(format)
                .build()?;
            gallery = gallery.add_child(child);
        }
        gallery.build()
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Ok(RefreshedMedia::new(request.media_url))
    }
}
