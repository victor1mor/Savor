#![deny(unsafe_code)]

//! Extrator do áudio original de episódios públicos do Apple Podcasts.

use async_trait::async_trait;
use serde_json::Value;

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

const PAGE_HOST: &str = "podcasts.apple.com";
const HOSTS: [&str; 3] = [PAGE_HOST, "itunes.apple.com", "music.apple.com"];

/// Extrator do Apple Podcasts.
#[derive(Debug, Clone)]
pub struct ApplePodcastsExtractor {
    descriptor: ExtractorDescriptor,
}

impl Default for ApplePodcastsExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl ApplePodcastsExtractor {
    pub fn try_new() -> SavorResult<Self> {
        let hosts = HOSTS
            .into_iter()
            .map(HostKey::parse)
            .collect::<SavorResult<_>>()?;
        Ok(Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::parse("apple_podcasts")?,
                "Apple Podcasts Extractor",
                "0.1.0",
                hosts,
            ),
        })
    }

    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|_| Self {
            descriptor: ExtractorDescriptor::new(
                ExtractorId::default(),
                "Apple Podcasts Extractor",
                "0.1.0",
                Vec::new(),
            ),
        })
    }

    pub fn is_supported_host(host: &str) -> bool {
        HOSTS.iter().any(|known| host.eq_ignore_ascii_case(known))
    }
}

#[async_trait]
impl Extractor for ApplePodcastsExtractor {
    fn descriptor(&self) -> &ExtractorDescriptor {
        &self.descriptor
    }

    fn matches(&self, url: &CanonicalUrl) -> MatchScore {
        if Self::is_supported_host(url.host_key().as_str()) {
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
        let parsed = url.as_url();
        let Some(host) = parsed.host_str().filter(|host| HOSTS.contains(host)) else {
            return Err(unsupported("Endereço"));
        };
        let segments: Vec<_> = parsed.path().trim_matches('/').split('/').collect();
        let route = match segments.as_slice() {
            [locale, rest @ ..]
                if locale.len() == 2 && locale.bytes().all(|b| b.is_ascii_alphabetic()) =>
            {
                rest
            }
            path => path,
        };

        if host == "music.apple.com"
            || (host == "itunes.apple.com"
                && matches!(
                    route,
                    ["album" | "song" | "artist" | "playlist" | "music-video", ..]
                ))
        {
            return Err(ExtractError::DrmProtected(
                "O Apple Music protege o catálogo com DRM. O Savor recusa o download e não contorna DRM.".into(),
            ));
        }

        let show = match route {
            ["podcast", id] | ["podcast", _, id] => {
                id.strip_prefix("id").filter(|id| numeric_id(id))
            }
            _ => None,
        }
        .ok_or_else(|| unsupported("Endereço"))?;
        let mut episode_ids = parsed
            .query_pairs()
            .filter_map(|(key, value)| (key == "i").then_some(value));
        let episode = episode_ids
            .next()
            .ok_or_else(|| unsupported("Programa inteiro"))?;
        if !numeric_id(&episode) || episode_ids.next().is_some() {
            return Err(unsupported("Identificador de episódio"));
        }

        let page =
            CanonicalUrl::parse(&format!("https://{PAGE_HOST}{}?i={episode}", parsed.path()))?;
        let mut request = ExtractorHttpRequest::get(page.as_str())
            .with_header("User-Agent", ctx.user_agent.unwrap_or("Savor/1.0"));
        if let Some(timeout) = ctx.timeout {
            request = request.with_timeout(timeout);
        }
        if let Some(cookie) = ctx
            .cookies
            .cookie_header_for_url(page.as_str())
            .filter(|value| !value.is_empty())
        {
            request = request.with_header("Cookie", cookie);
        }
        // O cliente do host remove Cookie em redirecionamentos para outra origem.
        let response = ctx.http.get(request).await?;
        check_status(&response)?;
        if !CanonicalUrl::parse(&response.final_url)
            .is_ok_and(|target| target.as_url().host_str() == Some(PAGE_HOST))
        {
            return Err(unsupported("Redirecionamento fora do Apple Podcasts"));
        }
        let html = std::str::from_utf8(&response.body).map_err(|_| {
            extract_failed("Página de episódio do Apple Podcasts com codificação inválida")
        })?;

        let (title, media) = public_episode(html, show, &episode)?;
        let extension = media
            .as_url()
            .path()
            .rsplit('/')
            .next()
            .and_then(|file| file.rsplit_once('.'))
            .map(|(_, ext)| ext.to_ascii_lowercase());
        let ext = match extension.as_deref() {
            Some(ext @ ("mp3" | "m4a" | "aac" | "mp4")) => ext,
            Some("m3u8" | "mpd" | "m4p") => {
                return Err(unsupported("Áudio sem arquivo público direto"))
            }
            // ponytail: o estado da página não informa MIME. Para URLs opacas, preserva os bytes
            // com extensão bin. Se o motor expuser o MIME final, poderá nomear pelo Content-Type.
            _ => "bin",
        };
        let mut format = MediaFormat::new("original", ext, MediaKind::Audio, Protocol::Direct);
        format.url = Some(media);
        ResolvedResourceBuilder::new()
            .identity(
                PlatformId::parse("apple_podcasts")?,
                self.descriptor.id.clone(),
                ContentId::parse(&episode)?,
            )
            .canonical_url(page)
            .kind(MediaKind::Audio)
            .title(title)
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

fn numeric_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
}

fn unsupported(subject: &str) -> ExtractError {
    ExtractError::UnsupportedUrl(format!(
        "{subject} ainda não suportado pelo extrator do Apple Podcasts"
    ))
}

fn extract_failed(message: &str) -> ExtractError {
    ExtractError::ExtractionFailed(message.into())
}

fn not_found() -> ExtractError {
    extract_failed("Episódio não encontrado no Apple Podcasts")
}

fn check_status(response: &ExtractorHttpResponse) -> Result<(), ExtractError> {
    let status = response.status_code;
    Err(match status {
        200..=299 => return Ok(()),
        401 | 403 => ExtractError::AuthenticationRequired(
            "O Apple Podcasts recusou o acesso ao episódio".into(),
        ),
        404 | 410 => not_found(),
        429 => {
            let hint = match response.header("Retry-After").map(str::trim) {
                Some(value) if value.parse::<u64>().is_ok() => {
                    format!(" Tente novamente em {value} segundos.")
                }
                Some(value)
                    if value.len() <= 64
                        && value.ends_with(" GMT")
                        && value
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b" ,:-".contains(&b)) =>
                {
                    format!(" Tente novamente após {value}.")
                }
                _ => String::new(),
            };
            ExtractError::Core(SavorError::rate_limit(
                "APPLE_PODCASTS_RATE_LIMITED",
                format!("O Apple Podcasts limitou os pedidos (HTTP 429).{hint}"),
            ))
        }
        _ => ExtractError::Core(SavorError::network(
            if status >= 500 {
                "APPLE_PODCASTS_SERVER_ERROR"
            } else {
                "APPLE_PODCASTS_HTTP_ERROR"
            },
            format!("Falha ao abrir a página do Apple Podcasts (HTTP {status})"),
        )),
    })
}

fn public_episode(
    html: &str,
    show: &str,
    episode: &str,
) -> Result<(String, MediaUrl), ExtractError> {
    let json = html
        .split("<script")
        .skip(1)
        .find_map(|script| {
            let (tag, body) = script.split_once('>')?;
            if tag.split_ascii_whitespace().any(|attr| {
                matches!(
                    attr,
                    "id=\"serialized-server-data\"" | "id='serialized-server-data'"
                )
            }) {
                body.split_once("</script>").map(|(json, _)| json)
            } else {
                None
            }
        })
        .ok_or_else(|| {
            extract_failed("Estado da página do episódio não encontrado no Apple Podcasts")
        })?;
    let state: Value = serde_json::from_str(json)
        .map_err(|_| extract_failed("Estado da página do episódio inválido no Apple Podcasts"))?;
    let pages = state["data"]
        .as_array()
        .ok_or_else(|| extract_failed("Dados de página inválidos no Apple Podcasts"))?;
    let page = pages
        .iter()
        .find(|entry| {
            let intent = &entry["intent"];
            intent["$kind"].as_str() == Some("EpisodePageIntent")
                && intent["adamId"].as_str() == Some(episode)
                && intent["showAdamId"].as_str() == Some(show)
        })
        .ok_or_else(not_found)?;
    let header = page["data"]["shelves"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|shelf| shelf["items"].as_array())
        .flatten()
        .find(|item| {
            item["$kind"].as_str() == Some("EpisodeHeader")
                && item["adamId"].as_str() == Some(episode)
        })
        .ok_or_else(|| extract_failed("Cabeçalho do episódio não encontrado no Apple Podcasts"))?;
    let enclosures = header["mediaEnclosures"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let audio = enclosures.iter().find(|enclosure| {
        enclosure["priceType"].as_str() == Some("STDQ")
            && enclosure["mediaKinds"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("audio")))
    });
    let Some(audio) = audio else {
        if enclosures
            .iter()
            .any(|enclosure| enclosure["priceType"].as_str() == Some("PSUB"))
            || header["entitlementState"].as_str() == Some("unentitled")
        {
            return Err(ExtractError::AuthenticationRequired(
                "Este episódio do Apple Podcasts é exclusivo para assinantes".into(),
            ));
        }
        return Err(unsupported("Episódio sem áudio público"));
    };
    let media = audio["streamUrl"]
        .as_str()
        .and_then(|url| MediaUrl::parse(url).ok())
        .filter(|url| {
            matches!(url.as_url().scheme(), "http" | "https")
                && url.as_url().username().is_empty()
                && url.as_url().password().is_none()
        })
        .ok_or_else(|| extract_failed("Endereço do áudio público inválido no Apple Podcasts"))?;
    let title = header["title"]
        .as_str()
        .filter(|title| !title.trim().is_empty())
        .ok_or_else(|| extract_failed("Título do episódio ausente no Apple Podcasts"))?;
    Ok((title.to_string(), media))
}
