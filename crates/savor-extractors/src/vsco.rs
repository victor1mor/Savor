#![deny(unsafe_code)]

//! Publicações individuais e públicas do VSCO.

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

const HOSTS: [&str; 2] = ["vsco.co", "www.vsco.co"];

#[derive(Debug, Clone)]
pub struct VscoExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for VscoExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl VscoExtractor {
    pub fn try_new() -> SavorResult<Self> {
        let hosts = HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<_>>()?;
        Ok(Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::parse("vsco")?,
                "VSCO",
                "0.2.0",
                hosts,
            ),
        })
    }

    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "VSCO",
                "0.2.0",
                Vec::new(),
            ),
        })
    }

    pub fn is_supported_host(host: &str) -> bool {
        HOSTS.iter().any(|h| host.eq_ignore_ascii_case(h))
    }
}

fn post(url: &CanonicalUrl) -> Option<(&str, &str)> {
    let url = url.as_url();
    if !VscoExtractor::is_supported_host(url.host_str()?)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let path = url.path().strip_prefix('/')?;
    let (profile, id) = path
        .strip_suffix('/')
        .unwrap_or(path)
        .split_once("/media/")?;
    (!profile.is_empty()
        && profile
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        && id.len() == 24
        && id.bytes().all(|c| c.is_ascii_hexdigit()))
    .then_some((profile, id))
}

fn missing() -> ExtractError {
    ExtractError::ExtractionFailed("Publicação do VSCO ausente ou sem mídia válida".into())
}

fn denied() -> ExtractError {
    ExtractError::AuthenticationRequired("O VSCO recusou o acesso público a esta publicação".into())
}

fn retry_after(value: &str) -> Option<String> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(format!("{seconds} segundos"));
    }
    // Só reproduza datas HTTP no formato padrão, nunca texto arbitrário do servidor.
    if value.len() != 29 || !value.is_ascii() {
        return None;
    }
    let weekdays = ["Mon,", "Tue,", "Wed,", "Thu,", "Fri,", "Sat,", "Sun,"];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let fields: Vec<_> = value.split(' ').collect();
    let [weekday, day, month, year, time, "GMT"] = fields[..] else {
        return None;
    };
    let number = |s: &str| s.len() == 2 && s.bytes().all(|c| c.is_ascii_digit());
    (weekdays.contains(&weekday)
        && months.contains(&month)
        && number(day)
        && ("01"..="31").contains(&day)
        && year.len() == 4
        && year.bytes().all(|c| c.is_ascii_digit())
        && time.len() == 8
        && time.split(':').all(number)
        && &time[..2] <= "23"
        && &time[3..5] <= "59"
        && &time[6..] <= "60")
        .then(|| value.to_string())
}

fn check_response(response: &ExtractorHttpResponse, id: &str) -> Result<(), ExtractError> {
    match response.status_code {
        200..=299 => {}
        401 | 403 => return Err(denied()),
        429 => {
            let when = response
                .header("retry-after")
                .and_then(retry_after)
                .map_or_else(|| "mais tarde".into(), |wait| format!("após {wait}"));
            return Err(SavorError::rate_limit(
                "VSCO_RATE_LIMITED",
                format!("O VSCO limitou os pedidos (HTTP 429). Tente {when}"),
            )
            .into());
        }
        status @ 500..=599 => {
            return Err(SavorError::network(
                "VSCO_SERVER_ERROR",
                format!("O VSCO respondeu com HTTP {status}"),
            )
            .into())
        }
        _ => return Err(missing()),
    }
    let target = CanonicalUrl::parse(&response.final_url).map_err(|_| missing())?;
    match target.as_url().path().trim_end_matches('/') {
        "/login" | "/user/login" | "/user/sign-in" | "/user/signin" => Err(denied()),
        _ if post(&target).is_some_and(|(_, target_id)| target_id.eq_ignore_ascii_case(id)) => {
            Ok(())
        }
        _ => Err(missing()),
    }
}

fn medias(html: &str) -> Option<Value> {
    // O script contém undefined fora de medias. Leia só o primeiro valor JSON desse campo.
    let state = html
        .split_once("window.__PRELOADED_STATE__")?
        .1
        .trim_start()
        .strip_prefix('=')?;
    let script = state.split_once("</script>")?.0;
    let data = script
        .split_once("\"medias\"")?
        .1
        .trim_start()
        .strip_prefix(':')?;
    serde_json::Deserializer::from_str(data)
        .into_iter::<Value>()
        .next()?
        .ok()
}

fn resolution(media: &Value) -> Option<Resolution> {
    let width = u32::try_from(media["width"].as_u64()?).ok()?;
    let height = u32::try_from(media["height"].as_u64()?).ok()?;
    (width > 0 && height > 0).then_some(Resolution::new(width, height))
}

fn media_format(media: &Value) -> Result<MediaFormat, ExtractError> {
    let (field, host, kind, format_id) = match media["isVideo"].as_bool() {
        Some(true) => ("videoUrl", "img.vsco.co", MediaKind::Video, "video-mp4"),
        Some(false) => (
            "responsiveUrl",
            "im.vsco.co",
            MediaKind::Image,
            "image-full",
        ),
        None => return Err(missing()),
    };
    let raw = media[field].as_str().ok_or_else(missing)?;
    let raw = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("//"))
        .unwrap_or(raw);
    let url = MediaUrl::parse(&format!("https://{raw}")).map_err(|_| missing())?;
    let parsed = url.as_url();
    if parsed.host_str() != Some(host)
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return Err(missing());
    }
    let ext = parsed
        .path()
        .rsplit_once('.')
        .ok_or_else(missing)?
        .1
        .to_ascii_lowercase();
    match (&kind, ext.as_str()) {
        (MediaKind::Image, "jpg" | "jpeg" | "png" | "webp") | (MediaKind::Video, "mp4") => {}
        _ => return Err(missing()),
    }
    let mut format = MediaFormat::new(format_id, ext, kind, Protocol::Direct);
    format.url = Some(url);
    format.resolution = resolution(media);
    Ok(format)
}

#[async_trait]
impl Extractor for VscoExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        if post(url).is_some() {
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
        let (profile, id) = post(&url).ok_or_else(|| {
            ExtractError::UnsupportedUrl("Use uma publicação individual do VSCO".into())
        })?;
        let id = id.to_ascii_lowercase();
        let canonical = CanonicalUrl::parse(&format!("https://vsco.co/{profile}/media/{id}"))?;
        let mut request =
            ExtractorHttpRequest::get(canonical.as_str()).with_header("user-agent", "Savor/1.0");
        request.timeout = ctx.timeout;
        let response = ctx.http.get(request).await?;
        check_response(&response, &id)?;
        let html = std::str::from_utf8(&response.body).map_err(|_| missing())?;
        let data = medias(html).ok_or_else(missing)?;
        let entry = &data["byId"][&id];
        let media = &entry["media"];
        if media["isPrivate"] == true || media["error"] == "auth_required" {
            return Err(denied());
        }
        if media["drm"] == true || media["error"] == "drm_protected" {
            return Err(ExtractError::DrmProtected(
                "Mídia do VSCO protegida por DRM".into(),
            ));
        }
        if entry["fetchError"] == true || media["isDeleted"] == true || media["id"] != id {
            return Err(missing());
        }
        let format = media_format(media)?;
        ResolvedResourceBuilder::new()
            .identity(
                PlatformId::parse("vsco")?,
                self.descriptor.id.clone(),
                ContentId::parse(&format!("vsco_{id}"))?,
            )
            .canonical_url(canonical)
            .kind(format.media_kind.clone())
            .title(format!("VSCO {id}"))
            .add_format(format)
            .build()
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Ok(RefreshedMedia::new(request.media_url))
    }
}
