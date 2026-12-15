#![deny(unsafe_code)]

//! Sondagem de arquivos individuais em links públicos do OneDrive pessoal.

use async_trait::async_trait;
use savor_domain::errors::{ExtractError, SavorError, SavorResult};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::resource::ResolvedResource;
use savor_domain::urls::{CanonicalUrl, HostKey, MediaUrl};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorDescriptor, ExtractorHttpRequest, ExtractorHttpResponse,
    MatchScore, RefreshRequest, RefreshedMedia, ResolvedResourceBuilder,
};

const ID: &str = "onedrive_publico";
const HOST: &str = "1drv.ms";

#[derive(Debug, Clone)]
pub struct OneDrivePublicoExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for OneDrivePublicoExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl OneDrivePublicoExtractor {
    pub fn try_new() -> SavorResult<Self> {
        Ok(Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::parse(ID)?,
                "OneDrive público",
                "0.3.0",
                vec![HostKey::parse(HOST)?],
            ),
        })
    }

    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "OneDrive público",
                "0.3.0",
                Vec::new(),
            ),
        })
    }

    pub fn is_supported_host(host: &str) -> bool {
        host.eq_ignore_ascii_case(HOST)
    }

    pub fn is_public_share(url: &CanonicalUrl) -> bool {
        browser_route(url).is_some()
    }

    /// O plano guarda o compartilhamento, nunca o destino temporário do botão.
    pub fn browser_resource(
        url: CanonicalUrl,
        mime: &str,
        size: u64,
    ) -> SavorResult<ResolvedResource> {
        let route = browser_route(&url).ok_or_else(unavailable)?;
        let mut format = media_format(route, mime, size, "original-browser")?;
        format.url = Some(MediaUrl::parse(url.as_str())?);
        Ok(resource(url, format)?)
    }

    pub fn validate_browser_file(
        format: &MediaFormat,
        prefix: &[u8],
        size: u64,
    ) -> SavorResult<()> {
        let mismatch = || {
            SavorError::integrity(
                "ONEDRIVE_ORIGINAL_MISMATCH",
                "O arquivo recebido não corresponde ao original do OneDrive",
            )
        };
        let url = format.url.as_ref().ok_or_else(mismatch)?;
        let share = CanonicalUrl::parse(url.as_str()).map_err(|_| mismatch())?;
        let route = browser_route(&share).ok_or_else(mismatch)?;
        let mime = signature_mime(prefix).ok_or_else(mismatch)?;
        let expected =
            media_format(route, mime, size, "original-browser").map_err(|_| mismatch())?;
        if format.format_id != expected.format_id
            || format.protocol != expected.protocol
            || format.media_kind != expected.media_kind
            || format.ext != expected.ext
            || format.byte_count != expected.byte_count
        {
            return Err(mismatch());
        }
        Ok(())
    }
}

fn browser_route(url: &CanonicalUrl) -> Option<&str> {
    if url.as_url().fragment().is_some() {
        return None;
    }
    share_route(url)
}

fn safe_https(url: &CanonicalUrl) -> bool {
    let url = url.as_url();
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
}

fn share_route(url: &CanonicalUrl) -> Option<&str> {
    let u = url.as_url();
    if !safe_https(url) || !OneDrivePublicoExtractor::is_supported_host(u.host_str()?) {
        return None;
    }
    let mut parts = u.path_segments()?;
    let route = parts.next()?;
    if !matches!(route, "i" | "v" | "u") || parts.next()? != "c" {
        return None;
    }
    let owner = parts.next()?;
    let item = parts.next()?;
    (parts.next().is_none()
        && owner.len() == 16
        && owner.bytes().all(|b| b.is_ascii_hexdigit())
        && !item.is_empty()
        && item
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)))
    .then_some(route)
}

fn unavailable() -> ExtractError {
    ExtractError::ExtractionFailed("O OneDrive não entregou o arquivo original".into())
}

fn denied() -> ExtractError {
    ExtractError::AuthenticationRequired("O OneDrive exige autorização para este arquivo".into())
}

fn blocked_viewer(response: &ExtractorHttpResponse) -> bool {
    let Ok(target) = CanonicalUrl::parse(&response.final_url) else {
        return false;
    };
    if !safe_https(&target)
        || target.as_url().host_str() != Some("onedrive.live.com")
        || target.as_url().path() != "/"
        || response
            .header("content-type")
            .is_some_and(|mime| mime.to_ascii_lowercase().contains("json"))
    {
        return false;
    }
    // O transporte preserva o status e os cabeçalhos quando o corpo é truncado.
    if response.body.is_empty() {
        return ["x-msedge-ref", "x-azure-ref"]
            .iter()
            .any(|h| response.header(h).is_some_and(|v| !v.trim().is_empty()));
    }
    String::from_utf8_lossy(&response.body).contains("The request is blocked")
}

fn check_access(response: &ExtractorHttpResponse) -> Result<(), ExtractError> {
    match response.status_code {
        401 => return Err(denied()),
        404 | 410 => {
            return Err(ExtractError::ExtractionFailed(
                "Arquivo do OneDrive indisponível ou removido".into(),
            ))
        }
        429 => {
            let wait = response
                .header("retry-after")
                .and_then(crate::retry_after)
                .map_or_else(|| "mais tarde".to_string(), |v| format!("após {v}"));
            return Err(SavorError::rate_limit(
                "ONEDRIVE_RATE_LIMITED",
                format!("Limite de solicitações do OneDrive (HTTP 429). Tente {wait}"),
            )
            .into());
        }
        status @ 500..=599 => {
            return Err(SavorError::network(
                "ONEDRIVE_SERVER_ERROR",
                format!("O OneDrive respondeu com HTTP {status}"),
            )
            .into())
        }
        200 | 206 | 403 => {}
        _ => return Err(unavailable()),
    }
    if let Ok(data) = serde_json::from_slice::<serde_json::Value>(&response.body) {
        if data["drm"] == true || data["error"] == "drm_protected" {
            return Err(ExtractError::DrmProtected(
                "Arquivo do OneDrive protegido por DRM".into(),
            ));
        }
        if matches!(
            data["error"]["code"].as_str(),
            Some("accessDenied" | "unauthenticated")
        ) {
            return Err(denied());
        }
    } else if response.status_code == 403 && blocked_viewer(response) {
        return Err(SavorError::extract(
            "ONEDRIVE_BROWSER_REQUIRED",
            "O visualizador do OneDrive requer um navegador (HTTP 403)",
        )
        .into());
    }
    if response.status_code == 403 {
        return Err(ExtractError::ExtractionFailed(
            "O OneDrive recusou a solicitação (HTTP 403)".into(),
        ));
    }
    let target = CanonicalUrl::parse(&response.final_url).map_err(|_| unavailable())?;
    if !safe_https(&target) {
        return Err(unavailable());
    }
    let u = target.as_url();
    match u.host_str() {
        Some("login.live.com" | "login.microsoftonline.com") => Err(denied()),
        Some("onedrive.live.com") if u.path() == "/download" => Ok(()),
        Some(host) if host.ends_with(".files.1drv.com") => Ok(()),
        _ => Err(unavailable()),
    }
}

fn original(response: &ExtractorHttpResponse, route: &str) -> Result<MediaFormat, ExtractError> {
    check_access(response)?;
    let attachment = response
        .header("content-disposition")
        .and_then(|h| h.split(';').next())
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("attachment"));
    if response.status_code != 206 || !attachment {
        return Err(unavailable());
    }
    let bytes = response
        .header("content-range")
        .and_then(|h| h.strip_prefix("bytes 0-15/"))
        .and_then(|n| n.parse::<u64>().ok())
        .ok_or_else(unavailable)?;
    let mime = response
        .header("content-type")
        .and_then(|h| h.split(';').next())
        .unwrap_or_default();
    let detected = signature_mime(&response.body).ok_or_else(unavailable)?;
    if !mime.trim().eq_ignore_ascii_case(detected) {
        return Err(unavailable());
    }
    media_format(route, detected, bytes, "original")
}

fn signature_mime(prefix: &[u8]) -> Option<&'static str> {
    if prefix.len() != 16 {
        return None;
    }
    if prefix.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if prefix.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        Some("image/png")
    } else if &prefix[4..8] == b"ftyp" && !matches!(&prefix[8..12], b"avif" | b"heic" | b"mif1") {
        Some("video/mp4")
    } else {
        None
    }
}

fn media_format(
    route: &str,
    mime: &str,
    bytes: u64,
    id: &str,
) -> Result<MediaFormat, ExtractError> {
    if bytes <= 16 {
        return Err(unavailable());
    }
    let (kind, ext) = match (route, mime) {
        ("i" | "u", "image/jpeg") => (MediaKind::Image, "jpg"),
        ("i" | "u", "image/png") => (MediaKind::Image, "png"),
        ("v" | "u", "video/mp4") => (MediaKind::Video, "mp4"),
        _ => return Err(unavailable()),
    };
    let mut format = MediaFormat::new(id, ext, kind, Protocol::Direct);
    format.byte_count = Some(bytes.into());
    Ok(format)
}

fn resource(url: CanonicalUrl, format: MediaFormat) -> Result<ResolvedResource, ExtractError> {
    let digest = blake3::hash(url.as_url().path().as_bytes()).to_hex();
    ResolvedResourceBuilder::new()
        .identity(
            PlatformId::parse(ID)?,
            ExtractorId::parse(ID)?,
            ContentId::parse(&format!("onedrive_{}", &digest[..32]))?,
        )
        .canonical_url(url)
        .kind(format.media_kind.clone())
        .title("OneDrive")
        .add_format(format)
        .build()
}

#[async_trait]
impl Extractor for OneDrivePublicoExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        if share_route(url).is_some() {
            MatchScore::Exact(100)
        } else if url.as_url().host_str() == Some(HOST) {
            // Uma extensão em rota inválida não transforma a página em manifesto.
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
        let route = share_route(&url).ok_or_else(|| {
            ExtractError::UnsupportedUrl(
                "Use o link de uma foto ou um vídeo individual do OneDrive".into(),
            )
        })?;
        let mut download = url.as_url().clone();
        download.set_fragment(None);
        download
            .query_pairs_mut()
            .clear()
            .extend_pairs(
                url.as_url()
                    .query_pairs()
                    .filter(|(k, _)| !k.eq_ignore_ascii_case("download")),
            )
            .append_pair("download", "1");
        let mut request = ExtractorHttpRequest::get(download.as_str())
            .with_header("user-agent", "Savor/1.0")
            .with_header("range", "bytes=0-15");
        request.timeout = ctx.timeout;
        let response = ctx.http.get(request).await?;
        let mut format = original(&response, route)?;
        // Guardar a rota de download reproduzível, sem persistir o destino temporário do CDN.
        format.url = Some(MediaUrl::parse(download.as_str())?);
        resource(url, format)
    }

    async fn refresh_media_url(
        &self,
        _ctx: ExtractContext<'_>,
        request: RefreshRequest,
    ) -> Result<RefreshedMedia, ExtractError> {
        Ok(RefreshedMedia::new(request.media_url))
    }
}
