//! Shared persistent execution for the Rust facade, CLI and daemon.
use std::{path::PathBuf, sync::Arc, time::Duration};

use async_trait::async_trait;
use savor_auth::{CookieJar, NetscapeCookieParser};
use savor_config::Config;
use savor_domain::{
    errors::{SavorError, SavorResult},
    events::{DomainEventPayload, SavorEvent},
    formats::MediaFormat,
    ids::{ArtifactId, JobId},
    job::{Job, JobCheckpoint, JobState, JobTransition},
    media::{MediaKind, Protocol},
    plan::{DownloadPlan, PlannedArtifact},
    policies::{FormatPolicy, PostProcessingStep},
    request::DownloadRequest,
    resource::ResolvedResource,
    urls::CanonicalUrl,
};
use savor_download::{
    cancellation::{CancelMode, CancellationToken},
    AtomicCommitter, DashDownloader, Downloader, HlsDownloader, HttpDownloader, StagingArea,
    TransferContext,
};
use savor_extractor_sdk::{
    ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient, ExtractorHttpRequest,
    ExtractorHttpResponse,
};
use savor_extractors::{
    ApplePodcastsExtractor, BilibiliExtractor, BlueskyExtractor, DailymotionExtractor,
    DashDirectExtractor, DeezerExtractor, DirectUrlExtractor, DiscordMidiaPublicaExtractor,
    DropboxPublicoExtractor, FacebookExtractor, FlickrExtractor, GiphyExtractor,
    GoogleDrivePublicoExtractor, HlsDirectExtractor, ImgurExtractor, InstagramExtractor,
    KwaiExtractor, OdyseeExtractor, OneDrivePublicoExtractor, PinterestExtractor, RedditExtractor,
    RumbleExtractor, SnapchatStoriesPublicosExtractor, SoundCloudExtractor, SpotifyExtractor,
    SteamExtractor, TelegramPublicoExtractor, TikTokExtractor, TumblrExtractor, TwitchExtractor,
    VimeoExtractor, VscoExtractor, XTwitterExtractor, YouTubeExtractor,
};
use savor_media::dash::selector::DashSelectionCriteria;
use savor_media::hls::selector::HlsSelectionCriteria;
use savor_media::{ffmpeg::FFmpegBackend, MediaBackend, MediaOperation};
use savor_net::{HttpClient, HttpRequest, NativeHttpClient, SsrfPolicy};
use savor_storage::{
    JobRepository, OutboxRepository, PlanRepository, RequestRepository, SqliteStorage,
};

use crate::format_selection::{audio_quality, visual_quality};
use crate::JobProcessor;

pub fn direct_descriptor() -> savor_extractor_sdk::ExtractorDescriptor {
    DirectUrlExtractor::new().descriptor().clone()
}

pub fn online_descriptors() -> Vec<savor_extractor_sdk::ExtractorDescriptor> {
    vec![
        direct_descriptor(),
        YouTubeExtractor::new().descriptor().clone(),
        InstagramExtractor::new().descriptor().clone(),
        TikTokExtractor::new().descriptor().clone(),
        XTwitterExtractor::new().descriptor().clone(),
        FacebookExtractor::new().descriptor().clone(),
        RedditExtractor::new().descriptor().clone(),
        VimeoExtractor::new().descriptor().clone(),
        PinterestExtractor::new().descriptor().clone(),
        TwitchExtractor::new().descriptor().clone(),
        SoundCloudExtractor::new().descriptor().clone(),
        SteamExtractor::new().descriptor().clone(),
        KwaiExtractor::new().descriptor().clone(),
        FlickrExtractor::new().descriptor().clone(),
        ImgurExtractor::new().descriptor().clone(),
        GiphyExtractor::new().descriptor().clone(),
        TumblrExtractor::new().descriptor().clone(),
        DropboxPublicoExtractor::new().descriptor().clone(),
        GoogleDrivePublicoExtractor::new().descriptor().clone(),
        TelegramPublicoExtractor::new().descriptor().clone(),
        SpotifyExtractor::new().descriptor().clone(),
        DeezerExtractor::new().descriptor().clone(),
        ApplePodcastsExtractor::new().descriptor().clone(),
        BilibiliExtractor::new().descriptor().clone(),
        DiscordMidiaPublicaExtractor::new().descriptor().clone(),
        SnapchatStoriesPublicosExtractor::new().descriptor().clone(),
        BlueskyExtractor::new().descriptor().clone(),
        DailymotionExtractor::new().descriptor().clone(),
        OdyseeExtractor::new().descriptor().clone(),
        RumbleExtractor::new().descriptor().clone(),
        VscoExtractor::new().descriptor().clone(),
        OneDrivePublicoExtractor::new().descriptor().clone(),
        HlsDirectExtractor::new().descriptor().clone(),
        DashDirectExtractor::new().descriptor().clone(),
    ]
}

/// Implementação real de `ExtractorCookieStore` respaldada por `savor_auth::CookieJar` (Netscape).
#[derive(Debug, Clone, Default)]
pub struct NetscapeExtractorCookieStore {
    jar: CookieJar,
}

impl NetscapeExtractorCookieStore {
    pub fn empty() -> Self {
        Self {
            jar: CookieJar::new(),
        }
    }

    pub fn from_file(path: &std::path::Path) -> SavorResult<Self> {
        let content = std::fs::read_to_string(path).map_err(|e| {
            SavorError::auth(
                "COOKIES_FILE_UNREADABLE",
                format!("Falha ao ler arquivo de cookies Netscape: {e}"),
            )
        })?;
        let parsed = NetscapeCookieParser::new()
            .parse(&content, None)
            .map_err(|e| {
                SavorError::auth(
                    "COOKIES_FILE_INVALID",
                    savor_config::redact_sensitive_info(&format!(
                        "Arquivo de cookies Netscape inválido: {e}"
                    )),
                )
            })?;
        Ok(Self {
            jar: CookieJar::from_cookies(parsed.cookies),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.jar.is_empty()
    }
}

impl ExtractorCookieStore for NetscapeExtractorCookieStore {
    fn cookie_header_for_url(&self, url: &str) -> Option<String> {
        let matched = self.jar.matches_url(url, None);
        if matched.is_empty() {
            return None;
        }
        Some(
            matched
                .into_iter()
                .map(|c| format!("{}={}", c.name, c.value))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }
}

/// Carrega o `NetscapeExtractorCookieStore` a partir da configuração (`network.cookies_file`).
pub fn load_cookie_store(config: &Config) -> SavorResult<NetscapeExtractorCookieStore> {
    match config
        .network
        .cookies_file
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(path) => NetscapeExtractorCookieStore::from_file(std::path::Path::new(path)),
        None => Ok(NetscapeExtractorCookieStore::empty()),
    }
}

struct HostExtractorHttp<'a> {
    client: &'a dyn HttpClient,
}

#[async_trait]
impl ExtractorHttpClient for HostExtractorHttp<'_> {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, savor_domain::errors::ExtractError> {
        let mut host_request = HttpRequest::get(request.url);
        if let Some(timeout) = request.timeout {
            host_request = host_request.with_timeout(timeout);
        }
        for (name, value) in request.headers {
            host_request = host_request.with_header(name, value);
        }
        let response = self
            .client
            .send(host_request)
            .await
            .map_err(savor_domain::errors::ExtractError::Core)?;
        Ok(ExtractorHttpResponse {
            status_code: response.status_code,
            headers: response
                .headers
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
            body: response.body,
            final_url: response.final_url,
        })
    }

    async fn post(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, savor_domain::errors::ExtractError> {
        let mut host_request = HttpRequest::post(request.url, request.body.unwrap_or_default());
        if let Some(timeout) = request.timeout {
            host_request = host_request.with_timeout(timeout);
        }
        for (name, value) in request.headers {
            host_request = host_request.with_header(name, value);
        }
        let response = self
            .client
            .send(host_request)
            .await
            .map_err(savor_domain::errors::ExtractError::Core)?;
        Ok(ExtractorHttpResponse {
            status_code: response.status_code,
            headers: response
                .headers
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
            body: response.body,
            final_url: response.final_url,
        })
    }
}

fn ssrf_policy(config: &Config) -> SsrfPolicy {
    SsrfPolicy {
        allow_private_ips: config.network.ssrf_allow_private_ips,
        allowed_cidrs: config.network.ssrf_allowed_cidrs.clone(),
        blocked_cidrs: config.network.ssrf_blocked_cidrs.clone(),
        allowed_hosts: config.network.ssrf_allowed_hosts.clone(),
        blocked_hosts: config.network.ssrf_blocked_hosts.clone(),
        ..SsrfPolicy::default()
    }
}

/// A direct file link: the last path segment ends in a file extension (1 to 5 letters or digits)
/// that is not a web page. Site pages (no extension, `.html`, `.php`...) are not direct files and
/// must go through a site extractor.
fn is_direct_file_url(url: &str) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    let after_scheme = path
        .split_once("://")
        .map_or(path.as_str(), |(_, rest)| rest);
    let Some((_, path_only)) = after_scheme.split_once('/') else {
        return false;
    };
    let last = path_only.rsplit('/').next().unwrap_or("");
    let Some((stem, extension)) = last.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && (1..=5).contains(&extension.len())
        && extension.chars().all(|c| c.is_ascii_alphanumeric())
        && ![
            "html", "htm", "xhtml", "php", "asp", "aspx", "jsp", "cgi", "m3u8", "mpd",
        ]
        .contains(&extension)
}

/// Only the exact host `i.imgur.com` (Imgur's CDN). Measured on 2026-11-30: `<id>.gifv` there is
/// an HTML page and a deleted item redirects to `removed.png`; as a direct link both would be
/// saved as a successful download. These links go to the Imgur extractor, which checks the page.
fn is_imgur_cdn_url(url: &CanonicalUrl) -> bool {
    url.as_url()
        .host_str()
        .is_some_and(|host| host.eq_ignore_ascii_case("i.imgur.com"))
}

/// Only the exact Dropbox site hosts (`dropbox.com`, `www.dropbox.com`).
/// Measured on 2026-12-01: a share link ends in the file name (`/scl/fi/<id>/video.mp4?rlkey=...`),
/// so it looked like a direct file, and `direct_url` got the HTML viewer page and failed with
/// `NOT_DIRECT_MEDIA`. These links go to the Dropbox extractor. `dl.dropbox.com` (a redirect to
/// the file) and the file host `dl.dropboxusercontent.com` really serve the file and stay with
/// `direct_url`.
fn is_dropbox_share_url(url: &CanonicalUrl) -> bool {
    url.as_url().host_str().is_some_and(|host| {
        host.eq_ignore_ascii_case("dropbox.com") || host.eq_ignore_ascii_case("www.dropbox.com")
    })
}

/// Only the exact Discord CDN hosts (`cdn.discordapp.com`, `media.discordapp.net`) and the
/// external image proxy (`images-ext-1/2.discordapp.net`). Measured on 2026-12-03: an attachment
/// link without its signature (`ex`, `is`, `hm`) or with an expired one answers HTTP 404 with a
/// text body; as a direct link it would only fail late, without saying why. These links go to the
/// Discord extractor, which checks the signature before any request and the item with one byte.
fn is_discord_cdn_url(url: &CanonicalUrl) -> bool {
    url.as_url().host_str().is_some_and(|host| {
        [
            "cdn.discordapp.com",
            "media.discordapp.net",
            "images-ext-1.discordapp.net",
            "images-ext-2.discordapp.net",
        ]
        .iter()
        .any(|h| host.eq_ignore_ascii_case(h))
    })
}

/// Direct file links go to `DirectUrlExtractor`, except the Imgur CDN (see `is_imgur_cdn_url`),
/// Dropbox share links (see `is_dropbox_share_url`) and the Discord CDN (see
/// `is_discord_cdn_url`). A VSCO profile can contain a dot and still be an HTML page.
fn uses_direct_url_extractor(url: &CanonicalUrl) -> bool {
    is_direct_file_url(url.as_str())
        && !is_imgur_cdn_url(url)
        && !is_dropbox_share_url(url)
        && !is_discord_cdn_url(url)
        && !url.as_url().host_str().is_some_and(|host| {
            VscoExtractor::is_supported_host(host)
                || BlueskyExtractor::is_supported_host(host)
                || DailymotionExtractor::is_supported_host(host)
                || OdyseeExtractor::is_supported_host(host)
                || OneDrivePublicoExtractor::is_supported_host(host)
        })
}

fn merged_container_ext(video: &MediaFormat, audio: &MediaFormat) -> &'static str {
    if video.ext.eq_ignore_ascii_case("mp4") && audio.ext.eq_ignore_ascii_case("m4a") {
        "mp4"
    } else if video.ext.eq_ignore_ascii_case("webm") && audio.ext.eq_ignore_ascii_case("webm") {
        "webm"
    } else {
        "mkv"
    }
}

fn is_direct(format: &MediaFormat) -> bool {
    format.protocol == Protocol::Direct && format.url.is_some()
}

fn is_supported_format_policy(policy: &FormatPolicy) -> bool {
    matches!(policy, FormatPolicy::BestQuality | FormatPolicy::AudioOnly)
        || matches!(policy, FormatPolicy::CustomSelector(s) if s.eq_ignore_ascii_case("worst"))
}

fn select_direct_plan(
    formats: &[MediaFormat],
    policy: &FormatPolicy,
    ffmpeg_available: bool,
) -> Option<(Vec<MediaFormat>, Vec<PostProcessingStep>)> {
    let direct = formats.iter().filter(|f| is_direct(f));
    let audios = direct
        .clone()
        .filter(|f| f.media_kind == MediaKind::Audio || (f.acodec.is_some() && f.vcodec.is_none()));
    let audio_key = |f: &&MediaFormat| audio_quality(f);
    let single = |f: &MediaFormat| (vec![f.clone()], Vec::new());
    let worst = match policy {
        FormatPolicy::AudioOnly => return audios.max_by_key(audio_key).map(single),
        FormatPolicy::BestQuality => false,
        FormatPolicy::CustomSelector(s) if s.eq_ignore_ascii_case("worst") => true,
        _ => return None,
    };

    let quality = |f: &&MediaFormat| visual_quality(f);
    let muxed = direct
        .clone()
        .filter(|f| f.vcodec.is_some() && f.acodec.is_some());
    let videos = direct
        .clone()
        .filter(|f| f.media_kind == MediaKind::Video && f.vcodec.is_some() && f.acodec.is_none());
    let (muxed, video) = if worst {
        (muxed.min_by_key(quality), videos.min_by_key(quality))
    } else {
        let video = videos.max_by_key(|f| (visual_quality(f), f.ext.eq_ignore_ascii_case("mp4")));
        (muxed.max_by_key(quality), video)
    };

    if let Some(video) = video {
        let audio = if worst {
            audios.min_by_key(audio_key)
        } else {
            let prefer_m4a = video.ext.eq_ignore_ascii_case("mp4");
            audios.max_by_key(|f| {
                (
                    audio_key(f),
                    prefer_m4a && f.ext.eq_ignore_ascii_case("m4a"),
                )
            })
        };
        if let Some(audio) = audio {
            // Uma faixa isolada não substitui o vídeo completo.
            if let Some(combined) = muxed {
                let prefer_split = if worst {
                    visual_quality(video) < visual_quality(combined)
                } else {
                    visual_quality(video) > visual_quality(combined)
                };
                if !ffmpeg_available || !prefer_split {
                    return Some(single(combined));
                }
            }
            return ffmpeg_available.then(|| {
                (
                    vec![video.clone(), audio.clone()],
                    vec![PostProcessingStep::MergeVideoAudio],
                )
            });
        }
    }

    // Sem par de faixas, ainda aceitamos imagens, áudio, vídeos mudos e URLs sem codecs.
    muxed
        .or_else(|| {
            if worst {
                direct.min_by_key(quality)
            } else {
                direct.max_by_key(quality)
            }
        })
        .map(single)
}

fn muxed_fallback(formats: &[MediaFormat], policy: &FormatPolicy) -> Option<MediaFormat> {
    let (selected, _) = select_direct_plan(formats, policy, false)?;
    selected
        .into_iter()
        .find(|f| f.vcodec.is_some() && f.acodec.is_some())
}

fn select_manifest_plan(
    formats: &[MediaFormat],
) -> Option<(Vec<MediaFormat>, Vec<PostProcessingStep>)> {
    formats
        .iter()
        .find(|f| f.protocol == Protocol::Hls && f.url.is_some())
        .or_else(|| {
            formats
                .iter()
                .find(|f| f.protocol == Protocol::Dash && f.url.is_some())
        })
        .map(|format| (vec![format.clone()], Vec::new()))
}

fn is_hls_video_only(format: &MediaFormat) -> bool {
    format.protocol == Protocol::Hls
        && format.url.is_some()
        && format.media_kind == MediaKind::Video
        && format.vcodec.is_some()
        && format.acodec.is_none()
}

fn is_hls_audio_only(format: &MediaFormat) -> bool {
    format.protocol == Protocol::Hls
        && format.url.is_some()
        && (format.media_kind == MediaKind::Audio
            || (format.acodec.is_some() && format.vcodec.is_none()))
}

/// Duas listas HLS de mídia explícitas exigem junção. Manifestos master são
/// resolvidos pelo próprio downloader, que também verifica o backend de mídia.
fn select_hls_pair_plan(
    formats: &[MediaFormat],
    policy: &FormatPolicy,
    ffmpeg_available: bool,
) -> Option<(Vec<MediaFormat>, Vec<PostProcessingStep>)> {
    let videos: Vec<&MediaFormat> = formats.iter().filter(|f| is_hls_video_only(f)).collect();
    let audios: Vec<&MediaFormat> = formats.iter().filter(|f| is_hls_audio_only(f)).collect();
    let video_key = |f: &&MediaFormat| visual_quality(f);
    let audio_key = |f: &&MediaFormat| audio_quality(f);
    match policy {
        FormatPolicy::AudioOnly => audios
            .iter()
            .copied()
            .max_by_key(audio_key)
            .map(|audio| (vec![audio.clone()], Vec::new())),
        FormatPolicy::BestQuality if ffmpeg_available => {
            let video = videos.iter().copied().max_by_key(video_key)?;
            let audio = audios.iter().copied().max_by_key(audio_key)?;
            Some((
                vec![video.clone(), audio.clone()],
                vec![PostProcessingStep::MergeVideoAudio],
            ))
        }
        FormatPolicy::CustomSelector(selector)
            if ffmpeg_available && selector.eq_ignore_ascii_case("worst") =>
        {
            let video = videos.iter().copied().min_by_key(video_key)?;
            let audio = audios.iter().copied().min_by_key(audio_key)?;
            Some((
                vec![video.clone(), audio.clone()],
                vec![PostProcessingStep::MergeVideoAudio],
            ))
        }
        _ => None,
    }
}

pub fn select_plan_for_resource(
    resource: &ResolvedResource,
    policy: &FormatPolicy,
    ffmpeg_available: bool,
) -> Option<(Vec<MediaFormat>, Vec<PostProcessingStep>)> {
    let formats = &resource.formats;
    let live = resource.kind == MediaKind::LiveStream;
    let has_direct = formats.iter().any(is_direct);
    let hls_pair = formats.iter().any(is_hls_video_only) && formats.iter().any(is_hls_audio_only);
    if (live || !has_direct) && hls_pair {
        return select_hls_pair_plan(formats, policy, ffmpeg_available)
            .or_else(|| muxed_fallback(formats, policy).map(|f| (vec![f], Vec::new())));
    }
    if live {
        return select_manifest_plan(formats)
            .or_else(|| select_direct_plan(formats, policy, ffmpeg_available));
    }

    let direct = select_direct_plan(formats, policy, ffmpeg_available);
    if hls_pair && ffmpeg_available && matches!(policy, FormatPolicy::BestQuality) {
        // Áudio desempata vídeos equivalentes. Em empate completo, preferir o direto.
        return select_hls_pair_plan(formats, policy, ffmpeg_available)
            .into_iter()
            .chain(direct)
            .max_by_key(|(selected, _)| {
                (
                    visual_quality(&selected[0]),
                    selected.get(1).map(audio_quality).unwrap_or_default(),
                )
            });
    }
    // Se o par direto exige FFmpeg, não desviar para um manifesto sem garantia de áudio.
    if has_direct && !matches!(policy, FormatPolicy::AudioOnly) {
        return direct;
    }
    direct.or_else(|| select_manifest_plan(formats))
}

pub async fn prepare_download(
    request: &DownloadRequest,
    config: &Config,
) -> SavorResult<DownloadPlan> {
    if request.urls.len() != 1 {
        return Err(SavorError::input(
            "SINGLE_URL_REQUIRED",
            "Submit one URL per job",
        ));
    }
    if request.auth_profile.is_some()
        || request.output_template.is_some()
        || !is_supported_format_policy(&request.format_policy)
    {
        return Err(SavorError::unsupported(
            "UNSUPPORTED_OPTIONS",
            "Unsupported download options: supported format policies are best, worst, and audio",
        ));
    }
    let url = &request.urls[0];
    if !matches!(url.as_url().scheme(), "http" | "https")
        || !url.as_url().username().is_empty()
        || url.as_url().password().is_some()
    {
        return Err(SavorError::input(
            "INVALID_URL",
            "Use HTTP(S) without embedded credentials",
        ));
    }
    let resource = resolve_resource(url, config).await?;
    prepare_plan_for_resource(request, &resource, config).await
}

pub async fn prepare_plan_for_resource(
    request: &DownloadRequest,
    resource: &ResolvedResource,
    config: &Config,
) -> SavorResult<DownloadPlan> {
    if request.urls.len() != 1 {
        return Err(SavorError::input(
            "SINGLE_URL_REQUIRED",
            "Submit one URL per job",
        ));
    }
    if request.auth_profile.is_some()
        || request.output_template.is_some()
        || !is_supported_format_policy(&request.format_policy)
    {
        return Err(SavorError::unsupported(
            "UNSUPPORTED_OPTIONS",
            "Unsupported download options: supported format policies are best, worst, and audio",
        ));
    }
    let url = &request.urls[0];
    if !matches!(url.as_url().scheme(), "http" | "https")
        || !url.as_url().username().is_empty()
        || url.as_url().password().is_some()
    {
        return Err(SavorError::input(
            "INVALID_URL",
            "Use HTTP(S) without embedded credentials",
        ));
    }
    let backend = FFmpegBackend::discover().await;
    let (selected_formats, post_processing_steps) =
        select_plan_for_resource(resource, &request.format_policy, backend.is_ok()).ok_or_else(
            || {
                if let Err(error) = backend {
                    if select_plan_for_resource(resource, &request.format_policy, true)
                        .is_some_and(|(_, steps)| steps.contains(&PostProcessingStep::MergeVideoAudio))
                    {
                        return SavorError::media(
                            "MEDIA_BACKEND_NOT_FOUND",
                            format!("{error}. Para juntar vídeo e áudio, instale o FFmpeg e deixe ffmpeg e ffprobe no PATH."),
                        );
                    }
                }
                SavorError::unsupported(
                    "PROTOCOL_NOT_CONNECTED",
                    "No downloadable format matched the requested format policy",
                )
            },
        )?;
    let mut builder = DownloadPlan::builder(request.id, resource.identity.clone());
    builder
        .selected_formats(selected_formats)
        .output_dir(request.output_dir.as_deref().unwrap_or(&config.paths.base))
        .effective_format_policy(request.format_policy.clone())
        .retry_policy(request.retry_policy.clone())
        .concurrency_policy(request.concurrency_policy.clone());
    for step in post_processing_steps {
        builder.add_post_processing_step(step);
    }
    builder.build()
}

pub async fn resolve_resource(
    url: &CanonicalUrl,
    config: &Config,
) -> SavorResult<ResolvedResource> {
    if !matches!(url.as_url().scheme(), "http" | "https")
        || !url.as_url().username().is_empty()
        || url.as_url().password().is_some()
    {
        return Err(SavorError::input(
            "INVALID_URL",
            "Use HTTP(S) without embedded credentials",
        ));
    }
    let rumble = url
        .as_url()
        .host_str()
        .is_some_and(savor_domain::redaction::is_rumble_host);
    // Nem arquivos diretos nem manifestos podem ampliar as rotas aceitas do Rumble.
    if rumble && !RumbleExtractor::is_supported_url(url) {
        return Err(SavorError::unsupported(
            "RUMBLE_UNSUPPORTED_URL",
            "Use um vídeo, Short ou player público do Rumble. Playlists ainda não são suportadas",
        ));
    }
    if url.as_url().host_str().is_some_and(|host| {
        savor_domain::redaction::is_bilibili_cdn(host)
            || (BilibiliExtractor::is_supported_host(host)
                && !BilibiliExtractor::new().matches(url).is_match())
    }) {
        return Err(SavorError::unsupported(
            "BILIBILI_URL",
            "URL do Bilibili incompatível",
        ));
    }
    if uses_direct_url_extractor(url) {
        DirectUrlExtractor::new()
            .resolve(ExtractContext::default(), url.clone())
            .await
            .map_err(savor_domain::errors::SavorError::from)
    } else {
        let extractors: [Box<dyn Extractor>; 33] = [
            Box::new(YouTubeExtractor::try_new()?),
            Box::new(InstagramExtractor::try_new()?),
            Box::new(TikTokExtractor::try_new()?),
            Box::new(XTwitterExtractor::try_new()?),
            Box::new(FacebookExtractor::try_new()?),
            Box::new(RedditExtractor::try_new()?),
            Box::new(VimeoExtractor::try_new()?),
            Box::new(PinterestExtractor::try_new()?),
            Box::new(TwitchExtractor::try_new()?),
            Box::new(SoundCloudExtractor::try_new()?),
            Box::new(SteamExtractor::try_new()?),
            Box::new(KwaiExtractor::try_new()?),
            Box::new(FlickrExtractor::try_new()?),
            Box::new(ImgurExtractor::try_new()?),
            Box::new(GiphyExtractor::try_new()?),
            Box::new(TumblrExtractor::try_new()?),
            Box::new(DropboxPublicoExtractor::try_new()?),
            Box::new(GoogleDrivePublicoExtractor::try_new()?),
            Box::new(TelegramPublicoExtractor::try_new()?),
            Box::new(SpotifyExtractor::try_new()?),
            Box::new(DeezerExtractor::try_new()?),
            Box::new(ApplePodcastsExtractor::try_new()?),
            Box::new(BilibiliExtractor::try_new()?),
            Box::new(DiscordMidiaPublicaExtractor::try_new()?),
            Box::new(SnapchatStoriesPublicosExtractor::try_new()?),
            Box::new(BlueskyExtractor::try_new()?),
            Box::new(DailymotionExtractor::try_new()?),
            Box::new(OdyseeExtractor::try_new()?),
            Box::new(RumbleExtractor::try_new()?),
            Box::new(VscoExtractor::try_new()?),
            Box::new(OneDrivePublicoExtractor::try_new()?),
            // Link direto de manifesto (`.m3u8`, `.mpd`): existiam e não estavam ligados à CLI.
            // Pontuação baixa: o extrator do site, quando reconhece a URL, ganha.
            Box::new(HlsDirectExtractor::new()),
            Box::new(DashDirectExtractor::new()),
        ];
        let extractor = extractors
            .iter()
            .filter_map(|ext| {
                let score = ext.matches(url);
                score.is_match().then_some((score, ext.as_ref()))
            })
            .max_by_key(|(score, _)| *score)
            .map(|(_, ext)| ext)
            .ok_or_else(|| {
                SavorError::unsupported(
                    "ONLINE_EXTRACTOR_UNAVAILABLE",
                    "This site does not have a real online resolver connected yet",
                )
            })?;
        let cookie_store = if rumble
            || url
                .as_url()
                .host_str()
                .is_some_and(BilibiliExtractor::is_supported_host)
        {
            NetscapeExtractorCookieStore::empty()
        } else {
            load_cookie_store(config)?
        };
        let client = NativeHttpClient::new(
            ssrf_policy(config),
            Duration::from_secs(config.network.timeout_seconds),
        );
        let http = HostExtractorHttp { client: &client };
        let result = extractor
            .resolve(
                ExtractContext {
                    user_agent: Some("Savor/1.0"),
                    timeout: Some(Duration::from_secs(config.network.timeout_seconds)),
                    http: &http,
                    cookies: &cookie_store,
                    ..ExtractContext::default()
                },
                url.clone(),
            )
            .await
            .map_err(SavorError::from);
        match result {
            Err(error)
                if error.code.as_str() == "ONEDRIVE_BROWSER_REQUIRED"
                    && OneDrivePublicoExtractor::is_public_share(url) =>
            {
                let (mime, size) = crate::onedrive::browser(url, None, config).await?;
                OneDrivePublicoExtractor::browser_resource(url.clone(), &mime, size)
            }
            other => other,
        }
    }
}

pub struct DownloadProcessor {
    storage: Arc<SqliteStorage>,
    config: Config,
    downloader: HttpDownloader,
    hls_downloader: HlsDownloader,
    dash_downloader: DashDownloader,
}

struct StageTarget<'a> {
    job_id: JobId,
    bilibili: bool,
    plan_id: savor_domain::ids::PlanId,
    direct: &'a HttpDownloader,
    /// Política pedida: vale também para a escolha de faixa dentro do manifesto HLS/DASH.
    policy: &'a FormatPolicy,
    temp_dir: &'a std::path::Path,
    destination: &'a std::path::Path,
    staging: &'a StagingArea,
}

impl DownloadProcessor {
    pub fn new(storage: Arc<SqliteStorage>, config: &Config) -> SavorResult<Self> {
        if !config.network.proxy.is_empty() || config.download.rate_limit != "0" {
            return Err(SavorError::unsupported(
                "UNSUPPORTED_NETWORK_OPTIONS",
                "Proxy and rate-limited production transports are not connected",
            ));
        }
        let client: Arc<dyn HttpClient> = Arc::new(NativeHttpClient::new(
            ssrf_policy(config),
            Duration::from_secs(config.network.timeout_seconds),
        ));
        // `download.retries` (padrão 8) vale para os três baixadores; `fragment_concurrency`
        // (padrão 4) é quantos pedaços HLS/DASH de um mesmo download vão ao mesmo tempo.
        let retry_policy = savor_download::default_retry_policy(config.download.retries);
        let fragment_concurrency = config.download.fragment_concurrency.max(1) as usize;
        let mut hls_downloader = HlsDownloader::new(Arc::clone(&client))
            .with_concurrency(fragment_concurrency)
            .with_retry_policy(retry_policy.clone())
            .with_live_poll_interval(Duration::from_secs(2));
        if let Some(secs) = config.download.live_duration_seconds {
            hls_downloader = hls_downloader.with_max_live_duration(Duration::from_secs(secs));
        }
        Ok(Self {
            storage,
            config: config.clone(),
            downloader: HttpDownloader::new(Arc::clone(&client))
                .with_retry_policy(retry_policy.clone()),
            hls_downloader,
            dash_downloader: DashDownloader::new(client)
                .with_concurrency(fragment_concurrency)
                .with_retry_policy(retry_policy)
                .with_max_live_polls(1),
        })
    }

    async fn state(&self, id: &JobId) -> SavorResult<Job> {
        self.storage
            .get_job(id)
            .await
            .map_err(storage_error)?
            .ok_or_else(|| SavorError::storage("JOB_NOT_FOUND", "Job no longer exists"))
    }

    async fn transition(
        &self,
        job: &Job,
        to: JobState,
        payload: DomainEventPayload,
    ) -> SavorResult<()> {
        let sequence = self
            .storage
            .get_outbox_events(&job.id)
            .await
            .map_err(storage_error)?
            .iter()
            .map(|event| event.sequence_number)
            .max()
            .unwrap_or(0)
            + 1;
        let event = SavorEvent::for_job(job.id, sequence, chrono::Utc::now().to_rfc3339(), payload);
        let mut transition = JobTransition::new(job.id, job.state, to);
        if let DomainEventPayload::JobFailed {
            error_code,
            message,
            ..
        } = &event.payload
        {
            transition = transition.with_reason(format!("{error_code}: {message}"));
        }
        self.storage
            .transition_with_event(transition, Some(&event))
            .await
            .map_err(storage_error)
    }

    async fn advance(&self, id: &JobId, from: JobState, to: JobState) -> SavorResult<()> {
        let job = self.state(id).await?;
        if job.state != from {
            return Err(SavorError::internal(
                "JOB_INTERRUPTED",
                "Job state changed during execution",
            ));
        }
        self.transition(
            &job,
            to,
            DomainEventPayload::JobStateChanged {
                job_id: *id,
                previous_state: from,
                new_state: to,
            },
        )
        .await
    }

    async fn download_staged_direct(
        &self,
        target: &StageTarget<'_>,
        format: &MediaFormat,
        artifact_id: ArtifactId,
        destination_filename: String,
    ) -> SavorResult<savor_download::TransferReport> {
        if format.protocol != Protocol::Direct
            || format.ext.is_empty()
            || !format.ext.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return Err(SavorError::unsupported(
                "UNSUPPORTED_PLAN",
                "Expected a direct-media format with a safe extension",
            ));
        }
        let media_url = format.url.clone().ok_or_else(|| {
            SavorError::unsupported("UNRESOLVED_PLAN", "Plan has no resolved media URL")
        })?;
        // O parcial de uma tentativa anterior do mesmo job fica: o baixador direto retoma com
        // `Range` se a identidade salva no staging (ETag, Last-Modified, tamanho) ainda bate, e
        // recomeça do zero se não bate. Antes ele era apagado aqui e a retomada nunca acontecia.
        let partial = target.staging.staged_artifact_path(artifact_id);
        let artifact = PlannedArtifact {
            id: artifact_id,
            plan_id: target.plan_id,
            media_url,
            format: format.clone(),
            destination_filename,
            expected_size_bytes: format.byte_count.map(|b| b.as_u64()),
        };
        let ctx = TransferContext::new(target.temp_dir, target.destination);
        let transfer = target.direct.transfer(ctx, artifact);
        tokio::pin!(transfer);
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        let report = loop {
            tokio::select! {
                result = &mut transfer => break result.map_err(|e| match e {
                    savor_domain::errors::DownloadError::Core(err)
                        if err.code.as_str() == "ODYSEE_RATE_LIMITED" => err,
                    other => {
                    let mut reason = savor_config::redact_sensitive_info(&other.to_string());
                    if target.bilibili {
                        let track = if format.is_audio_only() { "áudio" } else { "vídeo" };
                        reason = format!("Falha na faixa de {track}. {reason}");
                    }
                    SavorError::network("TRANSFER_FAILED", reason)
                    }
                })?,
                _ = tick.tick() => {
                    if self.state(&target.job_id).await?.state != JobState::Downloading {
                        return Err(SavorError::internal("JOB_INTERRUPTED", "Transfer paused or cancelled"));
                    }
                }
            }
        };
        reject_non_media_prefix(&partial)?;
        Ok(report)
    }

    async fn download_staged_manifest(
        &self,
        target: &StageTarget<'_>,
        format: &MediaFormat,
        artifact_id: ArtifactId,
        destination_filename: String,
    ) -> SavorResult<savor_download::TransferReport> {
        let media_url = format.url.clone().ok_or_else(|| {
            SavorError::unsupported("UNRESOLVED_PLAN", "Plan has no resolved manifest URL")
        })?;
        let partial = target.staging.staged_artifact_path(artifact_id);
        // Só o manifesto HLS confirma se um link de vídeo é uma live com parcial.
        if format.protocol != Protocol::Hls && partial.exists() {
            std::fs::remove_file(&partial).map_err(io_error)?;
        }
        let artifact = PlannedArtifact {
            id: artifact_id,
            plan_id: target.plan_id,
            media_url,
            format: format.clone(),
            destination_filename,
            expected_size_bytes: None,
        };
        let cancel_token = CancellationToken::new();
        let ctx = TransferContext::new(target.temp_dir, target.destination)
            .with_cancellation_token(cancel_token.clone());
        let transfer = async {
            // A política pedida (só áudio, pior qualidade...) escolhe a faixa dentro do manifesto.
            match format.protocol {
                Protocol::Hls => {
                    self.hls_downloader
                        .clone()
                        .with_selection_criteria(HlsSelectionCriteria {
                            format_policy: target.policy.clone(),
                            ..HlsSelectionCriteria::default()
                        })
                        .transfer(ctx, artifact)
                        .await
                }
                Protocol::Dash => {
                    self.dash_downloader
                        .clone()
                        .with_selection_criteria(DashSelectionCriteria {
                            format_policy: target.policy.clone(),
                            ..DashSelectionCriteria::default()
                        })
                        .transfer(ctx, artifact)
                        .await
                }
                _ => Err(savor_domain::errors::DownloadError::Core(
                    SavorError::unsupported(
                        "UNSUPPORTED_PLAN",
                        "Expected HLS or DASH manifest protocol",
                    ),
                )),
            }
        };
        tokio::pin!(transfer);
        let mut tick = tokio::time::interval(Duration::from_millis(200));
        let mut ctrl_c_fired = false;
        let report = loop {
            tokio::select! {
                result = &mut transfer => break result.map_err(manifest_transfer_error)?,
                _ = wait_live_stop_signal(), if !ctrl_c_fired => {
                    ctrl_c_fired = true;
                    cancel_token.cancel(CancelMode::Graceful);
                }
                _ = tick.tick() => {
                    if self.state(&target.job_id).await?.state != JobState::Downloading {
                        cancel_token.cancel(CancelMode::Graceful);
                        if format.protocol != Protocol::Hls {
                            return Err(SavorError::internal("JOB_INTERRUPTED", "Transfer paused or cancelled"));
                        }
                    }
                }
            }
        };
        reject_non_media_prefix(&partial)?;
        Ok(report)
    }

    /// Uma parte (vídeo ou áudio) de um plano com `MergeVideoAudio`, no seu próprio arquivo:
    /// arquivo direto ou lista HLS/DASH de mídia.
    async fn download_staged_part(
        &self,
        target: &StageTarget<'_>,
        format: &MediaFormat,
        artifact_id: ArtifactId,
        destination_filename: String,
    ) -> SavorResult<savor_download::TransferReport> {
        match format.protocol {
            Protocol::Hls | Protocol::Dash => {
                self.download_staged_manifest(target, format, artifact_id, destination_filename)
                    .await
            }
            _ => {
                self.download_staged_direct(target, format, artifact_id, destination_filename)
                    .await
            }
        }
    }

    async fn try_adaptive_merge(
        &self,
        job_id: JobId,
        stage_target: &StageTarget<'_>,
        video_fmt: &MediaFormat,
        audio_fmt: &MediaFormat,
        final_ext: &str,
    ) -> SavorResult<(PathBuf, Option<String>, u64)> {
        // Ids fixos por plano (não aleatórios): uma nova tentativa do mesmo job reencontra as
        // partes no staging em vez de deixar as antigas esquecidas lá.
        let video_artifact_id = part_artifact_id(stage_target.plan_id, 1);
        let audio_artifact_id = part_artifact_id(stage_target.plan_id, 2);

        self.download_staged_part(
            stage_target,
            video_fmt,
            video_artifact_id,
            format!("{}_video.{}", job_id, video_fmt.ext),
        )
        .await?;
        self.download_staged_part(
            stage_target,
            audio_fmt,
            audio_artifact_id,
            format!("{}_audio.{}", job_id, audio_fmt.ext),
        )
        .await?;

        let video_staged = stage_target.staging.staged_artifact_path(video_artifact_id);
        let audio_staged = stage_target.staging.staged_artifact_path(audio_artifact_id);
        let merged_staged = stage_target
            .staging
            .job_dir()
            .join(format!("{}_merged.{}", job_id, final_ext));

        let backend = FFmpegBackend::discover()
            .await
            .map_err(|e| SavorError::media("MEDIA_BACKEND_NOT_FOUND", e.to_string()))?;
        backend
            .execute(MediaOperation::MergeVideoAudio {
                video_path: video_staged.clone(),
                audio_path: audio_staged.clone(),
                output_path: merged_staged.clone(),
            })
            .await
            .map_err(|e| SavorError::media("MEDIA_MERGE_FAILED", e.to_string()))?;

        let _ = std::fs::remove_file(&video_staged);
        let _ = std::fs::remove_file(&audio_staged);
        let (hash, len) = hash_file_blake3(&merged_staged)?;
        Ok((merged_staged, Some(hash), len))
    }

    async fn try_muxed_fallback(
        &self,
        job: &Job,
        request_id: &savor_domain::ids::RequestId,
        stage_target: &StageTarget<'_>,
        artifact_id: ArtifactId,
    ) -> SavorResult<(PathBuf, Option<String>, u64, String)> {
        let request = self
            .storage
            .get_request(request_id)
            .await
            .map_err(storage_error)?
            .ok_or_else(|| {
                SavorError::storage(
                    "REQUEST_NOT_FOUND",
                    "Original request not found for fallback",
                )
            })?;
        let url = request.urls.first().ok_or_else(|| {
            SavorError::input("INVALID_URL", "Original request has no URL for fallback")
        })?;
        let resource = resolve_resource(url, &self.config).await?;
        let muxed =
            muxed_fallback(&resource.formats, &FormatPolicy::BestQuality).ok_or_else(|| {
                SavorError::unsupported(
                    "FALLBACK_UNAVAILABLE",
                    "No muxed fallback format available",
                )
            })?;
        let fallback_filename = format!("{}.{}", job.id, muxed.ext);
        let report = self
            .download_staged_direct(stage_target, &muxed, artifact_id, fallback_filename)
            .await?;
        let partial = stage_target.staging.staged_artifact_path(artifact_id);
        Ok((
            partial,
            report.checksum_blake3,
            report.bytes_transferred,
            muxed.ext,
        ))
    }

    /// Quando o áudio sozinho é recusado pelo site (ex: YouTube exige PO Token para o stream
    /// adaptativo), baixa o formato muxed e extrai a trilha de áudio sem reencodar.
    async fn try_audio_from_muxed_fallback(
        &self,
        job: &Job,
        request_id: &savor_domain::ids::RequestId,
        stage_target: &StageTarget<'_>,
    ) -> SavorResult<(PathBuf, Option<String>, u64, String)> {
        // Artefato novo: o parcial do áudio que falhou não pode ser retomado com bytes do muxed.
        let muxed_artifact_id = ArtifactId::new();
        let (muxed_staged, _, _, muxed_ext) = self
            .try_muxed_fallback(job, request_id, stage_target, muxed_artifact_id)
            .await?;
        let audio_ext = audio_ext_for_muxed_container(&muxed_ext);
        let audio_staged = stage_target
            .staging
            .job_dir()
            .join(format!("{}_audio_from_muxed.{}", job.id, audio_ext));
        let extracted = match FFmpegBackend::discover().await {
            Ok(backend) => backend
                .execute(MediaOperation::ExtractAudio {
                    input_path: muxed_staged.clone(),
                    output_path: audio_staged.clone(),
                    target_codec: "copy".to_string(),
                })
                .await
                .map_err(|e| SavorError::media("MEDIA_EXTRACT_AUDIO_FAILED", e.to_string())),
            Err(e) => Err(SavorError::media("MEDIA_BACKEND_NOT_FOUND", e.to_string())),
        };
        let _ = std::fs::remove_file(&muxed_staged);
        extracted?;
        let (hash, len) = hash_file_blake3(&audio_staged)?;
        Ok((audio_staged, Some(hash), len, audio_ext.to_string()))
    }

    async fn transfer(&self, job: &Job) -> SavorResult<()> {
        let plan = self
            .storage
            .get_plan(&job.plan_id)
            .await
            .map_err(storage_error)?
            .ok_or_else(|| SavorError::storage("PLAN_NOT_FOUND", "Missing persisted plan"))?;

        let rumble = plan.resource_identity.extractor_id.as_str() == "rumble";
        let mut result = self.transfer_plan(job, plan).await;
        // A fila e os eventos também publicam a mensagem do worker.
        if let (true, Err(error)) = (rumble, &mut result) {
            error.user_message = "Falha ao baixar a mídia do Rumble".into();
        }
        result
    }

    async fn transfer_plan(&self, job: &Job, mut plan: DownloadPlan) -> SavorResult<()> {
        // O plano do Bilibili persiste a seleção, sem as URIs temporárias do CDN.
        let bilibili = plan.resource_identity.extractor_id.as_str() == "bilibili";
        if bilibili {
            let request = self
                .storage
                .get_request(&plan.request_id)
                .await
                .map_err(storage_error)?
                .ok_or_else(|| {
                    SavorError::storage("REQUEST_NOT_FOUND", "Pedido do Bilibili ausente")
                })?;
            let url = request
                .urls
                .first()
                .ok_or_else(|| SavorError::input("INVALID_URL", "Pedido do Bilibili sem URL"))?;
            let http = HostExtractorHttp {
                client: self.downloader.client().as_ref(),
            };
            let resource = BilibiliExtractor::try_new()?
                .resolve(
                    ExtractContext {
                        http: &http,
                        timeout: Some(Duration::from_secs(self.config.network.timeout_seconds)),
                        ..Default::default()
                    },
                    url.clone(),
                )
                .await?;
            let fresh = prepare_plan_for_resource(&request, &resource, &self.config).await?;
            if fresh.resource_identity != plan.resource_identity
                || fresh.selected_formats.len() != plan.selected_formats.len()
                || fresh
                    .selected_formats
                    .iter()
                    .zip(&plan.selected_formats)
                    .any(|(new, old)| {
                        new.format_id != old.format_id
                            || new.resolution != old.resolution
                            || new.bitrate < old.bitrate
                    })
            {
                return Err(SavorError::extract(
                    "BILIBILI_MEDIA_CHANGED",
                    "Conteúdo ou qualidade do Bilibili mudou",
                ));
            }
            plan.selected_formats = fresh.selected_formats;
        }

        let is_adaptive_merge = plan.selected_formats.len() == 2
            && plan.post_processing_steps == [PostProcessingStep::MergeVideoAudio];
        let is_single_artifact =
            plan.selected_formats.len() == 1 && plan.post_processing_steps.is_empty();

        if !is_single_artifact && !is_adaptive_merge {
            return Err(SavorError::unsupported(
                "UNSUPPORTED_PLAN",
                "Only single media or adaptive video+audio merge is supported by this worker",
            ));
        }

        let final_ext = if is_adaptive_merge {
            merged_container_ext(&plan.selected_formats[0], &plan.selected_formats[1]).to_string()
        } else {
            let format = &plan.selected_formats[0];
            match format.protocol {
                Protocol::Hls if format.ext.eq_ignore_ascii_case("m3u8") => "ts".to_string(),
                Protocol::Dash if format.ext.eq_ignore_ascii_case("mpd") => "mp4".to_string(),
                _ => {
                    if format.ext.is_empty()
                        || !format.ext.bytes().all(|b| b.is_ascii_alphanumeric())
                    {
                        return Err(SavorError::unsupported(
                            "UNSUPPORTED_PLAN",
                            "Expected a media format with a safe extension",
                        ));
                    }
                    format.ext.clone()
                }
            }
        };

        let destination = PathBuf::from(&plan.output_dir);
        let filename = format!("{}.{}", job.id, final_ext);
        // Um manifesto HLS/DASH só revela o contêiner depois de baixado (a extensão é corrigida
        // depois do download). Se uma tentativa anterior já publicou, o caminho real está no
        // checkpoint.
        let published_by_checkpoint = self
            .storage
            .get_checkpoint(&job.id)
            .await
            .map_err(storage_error)?
            .and_then(|c| c.data)
            .and_then(|d| d.get("file").and_then(|v| v.as_str()).map(PathBuf::from))
            .filter(|f| f.parent() == Some(destination.as_path()) && f.exists());
        let final_path = published_by_checkpoint.unwrap_or_else(|| destination.join(&filename));
        let artifact_id = ArtifactId::from_uuid(*plan.id.as_uuid());
        let temp_dir = destination.join(".savor-staging");
        let staging = StagingArea::new(&temp_dir, JobId::from_uuid(*plan.id.as_uuid()));

        if final_path.exists() {
            let checkpoint = self
                .storage
                .get_checkpoint(&job.id)
                .await
                .map_err(storage_error)?
                .ok_or_else(|| {
                    SavorError::storage(
                        "OUTPUT_EXISTS",
                        "Destination exists without a checkpoint; refusing to overwrite",
                    )
                })?;
            let (hash, len) = hash_file_blake3(&final_path)?;
            let expected = checkpoint
                .data
                .as_ref()
                .and_then(|data| data.get("blake3"))
                .and_then(|v| v.as_str());
            if expected != Some(hash.as_str()) || len != checkpoint.bytes_downloaded {
                return Err(SavorError::storage(
                    "OUTPUT_EXISTS",
                    "Existing destination does not match checkpoint; refusing to overwrite",
                ));
            }
            self.advance(&job.id, JobState::Downloading, JobState::Verifying)
                .await?;
            self.advance(&job.id, JobState::Verifying, JobState::Committing)
                .await?;
            let current = self.state(&job.id).await?;
            self.transition(
                &current,
                JobState::Completed,
                DomainEventPayload::JobCompleted {
                    job_id: job.id,
                    artifact_ids: vec![artifact_id],
                },
            )
            .await?;
            remove_job_staging(&staging);
            return Ok(());
        }

        let odysee = (plan.resource_identity.extractor_id.as_str() == "odysee").then(|| {
            self.downloader
                .clone()
                .with_rate_limit_code("ODYSEE_RATE_LIMITED")
        });
        let stage_target = StageTarget {
            job_id: job.id,
            bilibili,
            plan_id: plan.id,
            direct: odysee.as_ref().unwrap_or(&self.downloader),
            policy: &plan.effective_format_policy,
            temp_dir: &temp_dir,
            destination: &destination,
            staging: &staging,
        };

        let mut final_path = destination.join(&filename);
        let (staged_final_path, final_hash, final_bytes) = if is_adaptive_merge {
            let video_fmt = &plan.selected_formats[0];
            let audio_fmt = &plan.selected_formats[1];
            match self
                .try_adaptive_merge(job.id, &stage_target, video_fmt, audio_fmt, &final_ext)
                .await
            {
                Ok(result) => result,
                Err(merge_err)
                    if !bilibili
                        && plan.effective_format_policy == FormatPolicy::BestQuality
                        && merge_err.code.as_str() != "JOB_INTERRUPTED" =>
                {
                    tracing::warn!(
                        job_id = %job.id,
                        error = %merge_err,
                        "Download adaptativo em alta qualidade falhou; tentando fallback para formato muxed (360p)"
                    );
                    match self
                        .try_muxed_fallback(job, &plan.request_id, &stage_target, artifact_id)
                        .await
                    {
                        Ok((staged, hash, len, fallback_ext)) => {
                            final_path = destination.join(format!("{}.{}", job.id, fallback_ext));
                            (staged, hash, len)
                        }
                        Err(_) => return Err(merge_err),
                    }
                }
                Err(err) => return Err(err),
            }
        } else if plan.resource_identity.extractor_id.as_str() == "onedrive_publico"
            && plan.selected_formats[0].format_id == "original-browser"
        {
            let format = &plan.selected_formats[0];
            let share = format.url.as_ref().ok_or_else(|| {
                SavorError::unsupported("UNRESOLVED_PLAN", "Falta o link público do OneDrive")
            })?;
            let url = CanonicalUrl::parse(share.as_str())?;
            staging.create_dirs().map_err(storage_error)?;
            let partial = staging
                .staged_artifact_path(artifact_id)
                .with_extension(format!("{}.part", uuid::Uuid::new_v4()));
            let transfer = crate::onedrive::browser(&url, Some(&partial), &self.config);
            tokio::pin!(transfer);
            let mut tick = tokio::time::interval(Duration::from_millis(250));
            loop {
                tokio::select! {
                    result = &mut transfer => { result?; break; }
                    _ = tick.tick() => {
                        if self.state(&job.id).await?.state != JobState::Downloading {
                            return Err(SavorError::internal("JOB_INTERRUPTED", "Transfer paused or cancelled"));
                        }
                    }
                }
            }
            let (hash, len) = verify_onedrive_file(&partial, format)?;
            (partial.clone(), Some(hash), len)
        } else {
            let format = &plan.selected_formats[0];
            let mut result = match format.protocol {
                Protocol::Hls | Protocol::Dash => {
                    self.download_staged_manifest(
                        &stage_target,
                        format,
                        artifact_id,
                        filename.clone(),
                    )
                    .await
                }
                _ => {
                    self.download_staged_direct(
                        &stage_target,
                        format,
                        artifact_id,
                        filename.clone(),
                    )
                    .await
                }
            };
            // A URL do CDN pode expirar entre a leitura da playlist e a transferência.
            // Consulte o player público uma única vez, preservando o vídeo e a qualidade.
            if plan.resource_identity.extractor_id.as_str() == "dailymotion"
                && format.media_kind == MediaKind::Video
                && result
                    .as_ref()
                    .is_err_and(|e| e.technical_context.as_deref() == Some("HLS_URL_STALE"))
                && self.state(&job.id).await?.state == JobState::Downloading
            {
                if let Some(request) = self
                    .storage
                    .get_request(&plan.request_id)
                    .await
                    .map_err(storage_error)?
                {
                    let fresh = prepare_download(&request, &self.config).await?;
                    if let [replacement] = fresh.selected_formats.as_slice() {
                        if fresh.resource_identity == plan.resource_identity
                            && replacement.protocol == Protocol::Hls
                            && replacement.media_kind == MediaKind::Video
                            && visual_quality(replacement) >= visual_quality(format)
                        {
                            result = self
                                .download_staged_manifest(
                                    &stage_target,
                                    replacement,
                                    artifact_id,
                                    filename.clone(),
                                )
                                .await;
                        }
                    }
                }
            }
            match result {
                Ok(report) => {
                    let partial = staging.staged_artifact_path(artifact_id);
                    // HLS/DASH: a extensão vem do conteúdo baixado (fMP4 ou junção em MP4 →
                    // `.mp4`; MPEG-TS → `.ts`). Antes, um HLS em fMP4 saía com nome `.ts`.
                    if matches!(format.protocol, Protocol::Hls | Protocol::Dash) {
                        if let Some(ext) = sniff_container_ext(&partial) {
                            final_path = destination.join(format!("{}.{}", job.id, ext));
                        }
                    }
                    (partial, report.checksum_blake3, report.bytes_transferred)
                }
                Err(audio_err)
                    if !bilibili
                        && plan.effective_format_policy == FormatPolicy::AudioOnly
                        && format.protocol == Protocol::Direct
                        && !matches!(
                            audio_err.code.as_str(),
                            "JOB_INTERRUPTED" | "ODYSEE_RATE_LIMITED"
                        ) =>
                {
                    tracing::warn!(
                        job_id = %job.id,
                        error = %audio_err,
                        "Download só de áudio falhou; tentando extrair o áudio do formato muxed (360p)"
                    );
                    match self
                        .try_audio_from_muxed_fallback(job, &plan.request_id, &stage_target)
                        .await
                    {
                        Ok((staged, hash, len, audio_ext)) => {
                            final_path = destination.join(format!("{}.{}", job.id, audio_ext));
                            (staged, hash, len)
                        }
                        Err(fallback_err) => {
                            tracing::warn!(
                                job_id = %job.id,
                                error = %fallback_err,
                                "Extração de áudio do formato muxed também falhou"
                            );
                            return Err(audio_err);
                        }
                    }
                }
                Err(err) => return Err(err),
            }
        };

        self.advance(&job.id, JobState::Downloading, JobState::Verifying)
            .await?;
        if odysee.is_some() && plan.selected_formats[0].protocol == Protocol::Direct {
            let staged = staging.clone();
            let expected = plan.selected_formats[0].format_id.clone();
            tokio::task::spawn_blocking(move || {
                verify_odysee_original(&staged, artifact_id, &expected)
            })
            .await
            .map_err(storage_error)??;
        }
        let mut checkpoint = JobCheckpoint::new(job.id, final_bytes);
        checkpoint.last_artifact_id = Some(artifact_id);
        checkpoint.data = Some(serde_json::json!({"file": final_path, "blake3": final_hash}));
        self.storage
            .checkpoint(checkpoint)
            .await
            .map_err(storage_error)?;
        self.advance(&job.id, JobState::Verifying, JobState::Committing)
            .await?;
        if final_path.exists() {
            return Err(SavorError::storage(
                "OUTPUT_EXISTS",
                "Destination already exists; refusing to overwrite",
            ));
        }
        AtomicCommitter::commit(
            &staging,
            artifact_id,
            &staged_final_path,
            &final_path,
            final_hash,
            final_bytes,
        )
        .map_err(|e| SavorError::storage("COMMIT_FAILED", e.to_string()))?;
        let current = self.state(&job.id).await?;
        self.transition(
            &current,
            JobState::Completed,
            DomainEventPayload::JobCompleted {
                job_id: job.id,
                artifact_ids: vec![artifact_id],
            },
        )
        .await?;
        remove_job_staging(&staging);
        Ok(())
    }
}

#[async_trait]
impl JobProcessor for DownloadProcessor {
    async fn process_job(&self, job: &Job) -> SavorResult<()> {
        let result = self.transfer(job).await;
        if let Err(error) = &result {
            let current = self.state(&job.id).await?;
            if matches!(
                current.state,
                JobState::Downloading | JobState::Verifying | JobState::Committing
            ) {
                self.transition(
                    &current,
                    JobState::Failed,
                    DomainEventPayload::JobFailed {
                        job_id: job.id,
                        error_code: error.code.to_string(),
                        message: error.user_message.clone(),
                    },
                )
                .await?;
            }
        }
        result
    }
}

async fn wait_live_stop_signal() {
    #[cfg(windows)]
    {
        if let Ok(mut ctrl_break) = tokio::signal::windows::ctrl_break() {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = ctrl_break.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Container do áudio extraído sem reencodar: MP4 (AAC) vira `.m4a`; WebM fica `.webm`.
fn audio_ext_for_muxed_container(muxed_ext: &str) -> &'static str {
    if muxed_ext.eq_ignore_ascii_case("webm") {
        "webm"
    } else {
        "m4a"
    }
}

fn storage_error(error: impl std::fmt::Display) -> SavorError {
    SavorError::storage("STORAGE_ERROR", error.to_string())
}
fn io_error(error: std::io::Error) -> SavorError {
    SavorError::storage("IO_ERROR", error.to_string())
}

fn verify_odysee_original(
    staging: &StagingArea,
    artifact_id: ArtifactId,
    format_id: &str,
) -> SavorResult<()> {
    let path = staging.staged_artifact_path(artifact_id);
    use sha2::{Digest, Sha384};
    use std::io::Read;
    // No sha2 0.11 o hasher não implementa `io::Write` nem `LowerHex`: lê em blocos e
    // escreve o hexadecimal minúsculo à mão (o mesmo texto que `{:x}` dava no 0.10).
    let mut hash = Sha384::new();
    let mut file = std::fs::File::open(path).map_err(io_error)?;
    let mut block = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut block).map_err(io_error)?;
        if read == 0 {
            break;
        }
        hash.update(&block[..read]);
    }
    let digest_hex: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if format!("original-{digest_hex}") != format_id {
        // O arquivo divergente e a identidade de retomada não servem para outra tentativa.
        remove_job_staging(staging);
        return Err(SavorError::integrity(
            "ODYSEE_ORIGINAL_CHANGED",
            "O SHA-384 do vídeo não corresponde ao original anunciado pelo Odysee",
        ));
    }
    Ok(())
}

fn verify_onedrive_file(
    path: &std::path::Path,
    format: &MediaFormat,
) -> SavorResult<(String, u64)> {
    use std::io::Read;
    let mut prefix = [0; 16];
    let mut file = std::fs::File::open(path).map_err(io_error)?;
    file.read_exact(&mut prefix).map_err(io_error)?;
    OneDrivePublicoExtractor::validate_browser_file(
        format,
        &prefix,
        file.metadata().map_err(io_error)?.len(),
    )?;
    hash_file_blake3(path)
}

fn hash_file_blake3(path: &std::path::Path) -> SavorResult<(String, u64)> {
    let mut hasher = blake3::Hasher::new();
    let len = std::io::copy(
        &mut std::fs::File::open(path).map_err(io_error)?,
        &mut hasher,
    )
    .map_err(io_error)?;
    Ok((hasher.finalize().to_hex().to_string(), len))
}

/// Erro do baixador HLS/DASH para a execução. Pausa ou cancelamento do job (o baixador parou
/// de propósito) é `JOB_INTERRUPTED`, como no download direto; não é falha de transferência.
fn manifest_transfer_error(error: savor_domain::errors::DownloadError) -> SavorError {
    match error {
        savor_domain::errors::DownloadError::Core(err)
            if matches!(
                err.code.as_str(),
                "HLS_MANIFEST_FETCH_FAILED" | "HLS_SEGMENT_FETCH_FAILED"
            ) && matches!(
                err.technical_context.as_deref(),
                Some("403" | "404" | "410")
            ) =>
        {
            SavorError::network(
                "TRANSFER_FAILED",
                savor_config::redact_sensitive_info(&err.to_string()),
            )
            .with_context("HLS_URL_STALE")
        }
        savor_domain::errors::DownloadError::Paused(_)
        | savor_domain::errors::DownloadError::Cancelled(_) => {
            SavorError::internal("JOB_INTERRUPTED", "Transfer paused or cancelled")
        }
        other => SavorError::network(
            "TRANSFER_FAILED",
            savor_config::redact_sensitive_info(&other.to_string()),
        ),
    }
}

/// Contêiner pelo começo do arquivo: caixa `ftyp` (MP4/fMP4) ou byte de sincronia `0x47`
/// (MPEG-TS). `None` quando não reconhece (a extensão planejada fica).
fn sniff_container_ext(path: &std::path::Path) -> Option<&'static str> {
    use std::io::Read;
    let mut head = [0u8; 12];
    let n = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    if n >= 8 && &head[4..8] == b"ftyp" {
        Some("mp4")
    } else if n >= 1 && head[0] == 0x47 {
        Some("ts")
    } else {
        None
    }
}

/// Id fixo de uma parte (1 = vídeo, 2 = áudio) do plano, derivado do id do plano.
fn part_artifact_id(plan_id: savor_domain::ids::PlanId, part: u128) -> ArtifactId {
    ArtifactId::from_uuid(uuid::Uuid::from_u128(plan_id.as_uuid().as_u128() ^ part))
}

/// Depois do job concluído, a pasta de staging do plano (pedaços HLS, partes, diário do commit,
/// identidade do download direto) não serve mais: apaga, e apaga `.savor-staging` se ficar vazia.
/// Falha aqui não desfaz o download, que já está publicado.
pub(crate) fn remove_job_staging(staging: &StagingArea) {
    if let Err(err) = staging.cleanup() {
        tracing::warn!(error = %err, "Nao foi possivel apagar a pasta de staging do job");
    }
    let root = staging.staging_root();
    if root.ends_with(".savor-staging") {
        let _ = std::fs::remove_dir(root);
    }
}

fn reject_non_media_prefix(path: &std::path::Path) -> SavorResult<()> {
    use std::io::Read;
    let mut prefix = [0u8; 512];
    let n = std::fs::File::open(path)
        .map_err(io_error)?
        .read(&mut prefix)
        .map_err(io_error)?;
    let prefix = String::from_utf8_lossy(&prefix[..n])
        .trim_start()
        .to_ascii_lowercase();
    if prefix.starts_with('<')
        || prefix.starts_with('{')
        || prefix.starts_with('[')
        || prefix.starts_with("#extm3u")
    {
        return Err(SavorError::unsupported(
            "NOT_DIRECT_MEDIA",
            "Response is a document or manifest, not direct media",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod download_processor_config_tests {
    use super::DownloadProcessor;
    use savor_config::Config;
    use savor_storage::SqliteStorage;
    use std::sync::Arc;

    #[tokio::test]
    async fn odysee_final_429_survives_transfer_and_job_persistence() {
        use super::*;
        use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
        use savor_domain::{
            errors::ErrorCategory, ids::WorkerId, resource::ResourceIdentity, urls::MediaUrl,
        };
        use savor_net::{HttpResponse, MockHttpClient};

        let url =
            "https://odysee.com/$/download/teste-privado/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let client = Arc::new(MockHttpClient::new());
        client.push_response(HttpResponse::new(429, url, vec![]).with_header("Retry-After", "0"));
        client.push_response(
            HttpResponse::new(429, url, b"corpo-privado".to_vec()).with_header("retry-after", "17"),
        );
        let db = Arc::new(SqliteStorage::open_in_memory().unwrap());
        db.run_migrations().unwrap();
        let mut processor = DownloadProcessor::new(db.clone(), &Config::default()).unwrap();
        processor.downloader = HttpDownloader::new(client.clone())
            .with_retry_policy(savor_download::default_retry_policy(1));
        let dir = tempfile::tempdir().unwrap();
        let request = DownloadRequest::builder()
            .url(CanonicalUrl::parse("https://odysee.com/teste:1").unwrap())
            .build()
            .unwrap();
        let identity = ResourceIdentity::new(
            PlatformId::parse("odysee").unwrap(),
            ExtractorId::parse("odysee").unwrap(),
            ContentId::parse("1").unwrap(),
        );
        let mut format = MediaFormat::new("original", "mp4", MediaKind::Video, Protocol::Direct);
        format.url = Some(MediaUrl::parse(url).unwrap());
        let plan = DownloadPlan::builder(request.id, identity)
            .output_dir(dir.path().to_str().unwrap())
            .add_selected_format(format)
            .build()
            .unwrap();
        db.save_request(&request).await.unwrap();
        db.create_plan(&plan).await.unwrap();
        let job = db
            .lease_next(WorkerId::new(), Duration::from_secs(30))
            .await
            .unwrap()
            .unwrap();
        let err = processor.process_job(&job).await.unwrap_err();
        assert_eq!(client.recorded_requests().len(), 2);
        assert_eq!(err.category, ErrorCategory::RateLimit);
        assert_eq!(err.code.as_str(), "ODYSEE_RATE_LIMITED");
        assert_eq!(err.technical_context.as_deref(), Some("429"));
        let saved = db.get_job(&job.id).await.unwrap().unwrap();
        assert_eq!(saved.state, JobState::Failed);
        let reason = saved.error_message.unwrap();
        assert!(reason.starts_with("ODYSEE_RATE_LIMITED: "));
        assert!(reason.contains("HTTP 429") && reason.contains("17 s"));
        assert!(!reason.contains("privado") && !reason.contains("https://"));
    }

    #[tokio::test]
    async fn live_resume_preserves_paused_prefix_once() {
        verify_live_resume(super::MediaKind::LiveStream, false).await;
    }

    #[tokio::test]
    async fn direct_hls_live_resume_preserves_paused_prefix_once() {
        verify_live_resume(super::MediaKind::Video, false).await;
    }

    #[tokio::test]
    async fn odysee_live_resume_keeps_overlap_when_live_edge_moves() {
        verify_live_resume(super::MediaKind::LiveStream, true).await;
    }

    async fn verify_live_resume(kind: super::MediaKind, edge: bool) {
        use super::*;
        use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
        use savor_domain::resource::ResourceIdentity;
        use savor_domain::urls::MediaUrl;
        use savor_net::{HttpResponse, MockHttpClient};

        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(SqliteStorage::open_in_memory().unwrap());
        store.run_migrations().unwrap();
        let url = "https://example.com/live.m3u8";
        let request = DownloadRequest::builder()
            .url_str(url)
            .unwrap()
            .build()
            .unwrap();
        store.save_request(&request).await.unwrap();
        let platform = if edge {
            "odysee"
        } else if kind == MediaKind::LiveStream {
            "rumble"
        } else {
            "hls"
        };
        let identity = ResourceIdentity::new(
            PlatformId::parse(platform).unwrap(),
            ExtractorId::parse(platform).unwrap(),
            ContentId::parse("live").unwrap(),
        );
        let mut format = MediaFormat::new("live", "m3u8", kind, Protocol::Hls);
        if edge {
            format.extra = Some(serde_json::json!({"hls_start_at_live_edge": true}));
        }
        format.url = Some(MediaUrl::parse(url).unwrap());
        let plan = DownloadPlan::builder(request.id, identity)
            .add_selected_format(format)
            .output_dir(dir.path().to_string_lossy())
            .build()
            .unwrap();
        store.save_plan(&plan).await.unwrap();
        let mut job = Job::new(plan.id);
        job.transition_to(JobState::Downloading).unwrap();
        store.save_job(&job).await.unwrap();

        let packet = |n| {
            let mut bytes = vec![n; 188];
            bytes[0] = 0x47;
            bytes
        };
        let window = |first, last, case: &str| {
            let http = Arc::new(MockHttpClient::new());
            let mut list =
                format!("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:{first}\n");
            for n in first..=last {
                if n == 44 && case == "discontinuity" {
                    list.push_str("#EXT-X-DISCONTINUITY\n");
                }
                list.push_str(&format!("#EXTINF:2,\n{n}.ts\n"));
            }
            if case == "other URI" {
                list = list.replace("43.ts", "other.ts");
            }
            if case == "other container" {
                list = list.replacen("#EXTINF", "#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF", 1);
            }
            http.push_response(HttpResponse::new(200, url, list.into_bytes()));
            for n in first..=last {
                let data = match (n, case) {
                    (43, "different bytes") => packet(99),
                    (44, "not TS") => vec![0; 188],
                    _ => packet(n),
                };
                http.push_response(HttpResponse::new(
                    200,
                    format!("https://example.com/{n}.ts"),
                    data,
                ));
            }
            http
        };
        let mut worker = DownloadProcessor::new(store.clone(), &Config::default()).unwrap();
        let downloader = |http: Arc<MockHttpClient>| {
            HlsDownloader::new(http)
                .with_concurrency(1)
                .with_max_live_duration(Duration::from_secs(10))
                .with_live_poll_interval(Duration::from_secs(2))
        };
        let http = window(41, 43, "initial");
        worker.hls_downloader = downloader(http.clone());
        let pause = async {
            while http.recorded_requests().len() < 4 {
                tokio::task::yield_now().await;
            }
            worker
                .advance(&job.id, JobState::Downloading, JobState::Paused)
                .await
                .unwrap();
        };
        let (stopped, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(worker.process_job(&job), pause)
        })
        .await
        .unwrap();
        assert_eq!(stopped.unwrap_err().code.as_str(), "JOB_INTERRUPTED");
        let staged = StagingArea::new(
            dir.path().join(".savor-staging"),
            JobId::from_uuid(*plan.id.as_uuid()),
        )
        .staged_artifact_path(ArtifactId::from_uuid(*plan.id.as_uuid()));
        let original = (41..=43).flat_map(packet).collect::<Vec<_>>();
        assert!(std::fs::read(&staged).unwrap() == original);
        let receipt = std::fs::read_to_string(staged.with_extension("live.json")).unwrap();
        assert!(!receipt.contains("example.com"));

        worker
            .advance(&job.id, JobState::Paused, JobState::Downloading)
            .await
            .unwrap();
        let output_path = dir.path().join(format!("{}.ts", job.id));
        for case in [
            "expired",
            "other URI",
            "other container",
            "different bytes",
            "discontinuity",
            "not TS",
            "codec",
            "corrupt",
        ] {
            let mut input = original.clone();
            if case == "corrupt" {
                input[1] ^= 1;
            }
            std::fs::write(&staged, &input).unwrap();
            let mut attempt = plan.clone();
            if case == "codec" {
                attempt.selected_formats[0].vcodec = Some("av1".into());
            }
            store.save_plan(&attempt).await.unwrap();
            let start = if case == "expired" { 44 } else { 43 };
            worker.hls_downloader = downloader(window(start, 48, case));
            assert!(worker.process_job(&job).await.is_err(), "{case}");
            assert!(
                !output_path.exists() && std::fs::read(&staged).unwrap() == input,
                "{case}"
            );
            worker
                .advance(&job.id, JobState::Failed, JobState::Queued)
                .await
                .unwrap();
            worker
                .advance(&job.id, JobState::Queued, JobState::Downloading)
                .await
                .unwrap();
        }

        // A janela andou 4 s. O último segmento ainda está presente nas duas.
        std::fs::write(&staged, original).unwrap();
        worker.hls_downloader = downloader(window(43, 48, "resume"));
        worker.process_job(&job).await.unwrap();
        let output = std::fs::read(output_path).unwrap();
        assert_eq!(
            output
                .as_chunks::<188>()
                .0
                .iter()
                .map(|p| p[1])
                .collect::<Vec<_>>(),
            [41, 42, 43, 44, 45]
        );
        assert!(output == (41..=45).flat_map(packet).collect::<Vec<_>>());
        assert_eq!(
            worker.state(&job.id).await.unwrap().state,
            JobState::Completed
        );
    }

    #[tokio::test]
    async fn bilibili_audio_403_does_not_publish_a_muted_file_or_drop_the_next_job() {
        use super::*;
        use savor_domain::ids::WorkerId;
        use savor_net::{http_client::HttpResponse, mock_client::MockHttpClient};
        use serde_json::Value;
        let Ok(backend) = FFmpegBackend::discover().await else {
            eprintln!("FFmpeg e ffprobe ausentes, teste pulado");
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("out");
        assert!(std::process::Command::new("ffmpeg")
            .current_dir(tmp.path())
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=1:size=160x90:rate=10",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-map",
                "0:v",
                "-c:v",
                "mpeg4",
                "v.mp4",
                "-map",
                "1:a",
                "-c:a",
                "aac",
                "a.m4a"
            ])
            .status()
            .unwrap()
            .success());

        let storage = Arc::new(SqliteStorage::open_in_memory().unwrap());
        storage.run_migrations().unwrap();
        let mock = Arc::new(MockHttpClient::new());
        let mut processor = DownloadProcessor::new(storage.clone(), &Config::default()).unwrap();
        processor.downloader = HttpDownloader::new(mock.clone());
        let http = HostExtractorHttp {
            client: mock.as_ref(),
        };
        let mut data: Value = serde_json::from_str(include_str!(
            "../../../fixtures/extractors/bilibili/public.json"
        ))
        .unwrap();
        for (index, bv) in ["BV1Aa2Bb3Cc4", "BV1Xx2Yy3Zz4"].iter().enumerate() {
            let request = DownloadRequest::builder()
                .url_str(&format!("https://www.bilibili.com/video/{bv}/"))
                .unwrap()
                .output_dir(out.to_str().unwrap())
                .build()
                .unwrap();
            data["video"]["data"]["bvid"] = serde_json::json!(bv);
            // O planejamento e a renovação consultam a mesma publicação, sem sockets.
            for _ in 0..2 {
                mock.push_response(HttpResponse::new(
                    200,
                    format!("https://api.bilibili.com/x/web-interface/view?bvid={bv}"),
                    data["video"].to_string().into_bytes(),
                ));
                let play =
                    format!("https://api.bilibili.com/x/player/playurl?bvid={bv}&cid=11&qn=127");
                mock.push_response(HttpResponse::new(
                    200,
                    format!("{play}&fnval=4048&fourk=1"),
                    data["play"].to_string().into_bytes(),
                ));
                mock.push_response(HttpResponse::new(
                    200,
                    format!("{play}&fnval=1&fourk=1"),
                    br#"{"code":0,"data":{"quality":16}}"#.to_vec(),
                ));
            }
            let resource = BilibiliExtractor::new()
                .resolve(
                    ExtractContext {
                        http: &http,
                        ..Default::default()
                    },
                    request.urls[0].clone(),
                )
                .await
                .unwrap();
            let plan = prepare_plan_for_resource(&request, &resource, &processor.config)
                .await
                .unwrap();
            storage.save_request(&request).await.unwrap();
            storage.create_plan(&plan.redacted()).await.unwrap();
            let job = storage
                .lease_next(WorkerId::new(), Duration::from_secs(60))
                .await
                .unwrap()
                .unwrap();
            let media = |i: usize| plan.selected_formats[i].url.as_ref().unwrap().as_str();
            mock.push_response(HttpResponse::new(
                200,
                media(0),
                std::fs::read(tmp.path().join("v.mp4")).unwrap(),
            ));
            if index == 0 {
                // O motor HTTP tenta GET simples e depois o intervalo normal de 5 MiB.
                for _ in 0..2 {
                    mock.push_response(HttpResponse::new(403, media(1), b"do-not-retain".to_vec()));
                }
            } else {
                mock.push_response(HttpResponse::new(
                    200,
                    media(1),
                    std::fs::read(tmp.path().join("a.m4a")).unwrap(),
                ));
            }
            let result = processor.process_job(&job).await;
            let saved = processor.state(&job.id).await.unwrap();
            let final_file = out.join(format!("{}.mp4", job.id));
            if index == 0 {
                let error = result.unwrap_err();
                assert_eq!(error.category, savor_domain::errors::ErrorCategory::Network);
                assert_eq!(saved.state, JobState::Failed);
                let message = saved.error_message.unwrap();
                assert!(message.contains("403") && message.contains("áudio"));
                assert!(!["login", "bilivideo", "https://", "do-not-retain"]
                    .iter()
                    .any(|s| message.contains(s)));
                assert!(storage.get_checkpoint(&job.id).await.unwrap().is_none());
                assert!(!final_file.exists());
                // Planejamento e renovação consultam a página, o DASH e o MP4.
                let requests = mock.recorded_requests();
                assert_eq!(requests.len(), 9);
                for [page, dash, progressive] in requests[..6].as_chunks::<3>().0 {
                    assert!(page.url.contains("/view?"));
                    assert!(dash.url.contains("fnval=4048&"));
                    assert!(progressive.url.contains("fnval=1&"));
                }
                assert!(requests[6].url == media(0));
                assert!(requests[7..].iter().all(|req| req.url == media(1)));
            } else {
                result.unwrap();
                assert_eq!(saved.state, JobState::Completed);
                let probe = backend.probe(&final_file).await.unwrap();
                assert!(probe.has_audio && probe.has_video);
            }
        }
        assert_eq!(
            std::fs::read_dir(out)
                .unwrap()
                .flatten()
                .filter(|f| f.path().is_file())
                .count(),
            1
        );
    }

    #[test]
    fn retries_and_fragment_concurrency_come_from_config() {
        let storage = Arc::new(SqliteStorage::open_in_memory().unwrap());
        let mut cfg = Config::default();
        cfg.download.retries = 3;
        cfg.download.fragment_concurrency = 7;
        let processor = DownloadProcessor::new(storage, &cfg).unwrap();
        assert_eq!(processor.hls_downloader.concurrency(), 7);
        assert_eq!(processor.dash_downloader.concurrency(), 7);
        assert_eq!(processor.hls_downloader.retry_policy().max_retries, 3);
        assert_eq!(processor.dash_downloader.retry_policy().max_retries, 3);
        assert_eq!(processor.downloader.retry_policy().max_retries, 3);
    }

    #[test]
    fn config_defaults_give_8_retries_and_4_fragments() {
        let storage = Arc::new(SqliteStorage::open_in_memory().unwrap());
        let processor = DownloadProcessor::new(storage, &Config::default()).unwrap();
        assert_eq!(processor.hls_downloader.concurrency(), 4);
        assert_eq!(processor.dash_downloader.concurrency(), 4);
        assert_eq!(processor.hls_downloader.retry_policy().max_retries, 8);
        assert_eq!(processor.downloader.retry_policy().max_retries, 8);
    }

    #[test]
    fn retries_zero_disables_repetition() {
        let storage = Arc::new(SqliteStorage::open_in_memory().unwrap());
        let mut cfg = Config::default();
        cfg.download.retries = 0;
        let processor = DownloadProcessor::new(storage, &cfg).unwrap();
        assert_eq!(processor.downloader.retry_policy().max_retries, 0);
        assert_eq!(processor.dash_downloader.retry_policy().max_retries, 0);
    }
}

#[cfg(test)]
mod direct_file_tests {
    use super::is_direct_file_url;

    #[test]
    fn audio_from_muxed_keeps_codec_container() {
        assert_eq!(super::audio_ext_for_muxed_container("mp4"), "m4a");
        assert_eq!(super::audio_ext_for_muxed_container("WEBM"), "webm");
        assert_eq!(super::audio_ext_for_muxed_container("3gp"), "m4a");
    }

    #[test]
    fn direct_file_needs_a_file_extension_that_is_not_a_page() {
        for direto in [
            "http://127.0.0.1:9/video.bin",
            "https://cdn.example.com/a/b/filme.MP4?token=1",
            "https://example.com/arquivo.tar.gz",
            "http://example.com/x.zip#parte",
        ] {
            assert!(is_direct_file_url(direto), "{direto}");
        }
        for pagina in [
            "https://www.instagram.com/p/ABC123/",
            "https://example.com/watch",
            "https://example.com/index.html",
            "https://example.com/view.php?id=1",
            "https://example.com",
            "https://example.com/.env",
            "https://example.com/arquivo.muitolonga",
            "https://example.com/stream.m3u8",
            "https://example.com/manifest.mpd",
        ] {
            assert!(!is_direct_file_url(pagina), "{pagina}");
        }
    }

    #[test]
    fn vsco_pages_are_resolved_by_the_site_extractor() {
        use savor_domain::urls::CanonicalUrl;

        assert!(super::online_descriptors()
            .iter()
            .any(|desc| desc.id.as_str() == "vsco"));
        // Rotas do site com extensão podem ser páginas HTML, não o arquivo.
        for link in [
            "https://vsco.co/sample/media/invalid.jpg",
            "https://www.vsco.co/profile.jpg",
        ] {
            assert!(!super::uses_direct_url_extractor(
                &CanonicalUrl::parse(link).unwrap()
            ));
        }
        let cdn = CanonicalUrl::parse("https://im.vsco.co/photo.jpg").unwrap();
        assert!(super::uses_direct_url_extractor(&cdn));
    }

    #[test]
    fn imgur_cdn_goes_to_the_imgur_extractor_not_direct_url() {
        use savor_domain::urls::CanonicalUrl;

        let parse = |raw: &str| CanonicalUrl::parse(raw).unwrap();
        for imgur in [
            "https://i.imgur.com/2ixBxKK.jpg",
            "https://i.imgur.com/A61SaA1.gifv",
            "https://i.imgur.com/A61SaA1.mp4",
            "https://I.IMGUR.COM/2ixBxKK.png",
        ] {
            assert!(is_direct_file_url(imgur), "{imgur} tem extensão de arquivo");
            assert!(
                !super::uses_direct_url_extractor(&parse(imgur)),
                "{imgur} deve ir para o extrator do Imgur"
            );
        }
        // Só o host exato: qualquer outro link direto continua no direct_url.
        for direto in [
            "https://example.com/a.jpg",
            "https://imgur.com.example.com/a.jpg",
            "https://cdn.i.imgur.com/a.jpg",
            "https://i.stack.imgur.com/a.png",
            "https://i.imgur.com.evil.example/a.jpg",
        ] {
            assert!(
                super::uses_direct_url_extractor(&parse(direto)),
                "{direto} continua no direct_url"
            );
        }
    }

    #[test]
    fn dropbox_share_links_go_to_the_dropbox_extractor_not_direct_url() {
        use savor_domain::urls::CanonicalUrl;

        let parse = |raw: &str| CanonicalUrl::parse(raw).unwrap();
        for share in [
            "https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/youtube-dl-test-video-BaW_jenozKc.mp4?rlkey=zae0yts5dh5e6hh4jduo25w7v&dl=0",
            "https://www.dropbox.com/s/nelirfsxnmcfbfh/youtube-dl%20test%20video.mp4?dl=0",
            "https://dropbox.com/scl/fi/pq2ocwtkt950yxvgzbkxv/introduction.mp3?rlkey=x",
            "https://WWW.DROPBOX.COM/s/nelirfsxnmcfbfh/a.JPG",
        ] {
            assert!(is_direct_file_url(share), "{share} tem extensão de arquivo");
            assert!(
                !super::uses_direct_url_extractor(&parse(share)),
                "{share} deve ir para o extrator do Dropbox"
            );
        }
        // O link curto `dl.dropbox.com` (302 para o arquivo), o servidor de arquivos e hosts
        // parecidos continuam no direct_url.
        for direto in [
            "https://dl.dropbox.com/scl/fi/pq2ocwtkt950yxvgzbkxv/introduction.mp3?rlkey=x",
            "https://dl.dropboxusercontent.com/s/nelirfsxnmcfbfh/a.mp4",
            "https://dl.dropboxusercontent.com/scl/fi/cttkzvl75vuqwn2o5ctx0/a.mp4?rlkey=x",
            "https://dropbox.com.example.com/s/nelirfsxnmcfbfh/a.mp4",
            "https://notdropbox.com/s/a.mp4",
            "https://example.com/a.mp4",
            "https://www.dropbox.com.evil.example/a.mp4",
            "https://paper.dropbox.com/a.pdf",
        ] {
            assert!(
                super::uses_direct_url_extractor(&parse(direto)),
                "{direto} continua no direct_url"
            );
        }
    }

    #[test]
    fn discord_cdn_links_go_to_the_discord_extractor_not_direct_url() {
        use savor_domain::urls::CanonicalUrl;

        let parse = |raw: &str| CanonicalUrl::parse(raw).unwrap();
        for discord in [
            "https://cdn.discordapp.com/attachments/1/2/video.mp4?ex=1&is=2&hm=3",
            "https://media.discordapp.net/attachments/1/2/photo.png",
            "https://cdn.discordapp.com/emojis/1000632669622767686.gif",
            "https://CDN.DISCORDAPP.COM/embed/avatars/0.png",
            "https://images-ext-1.discordapp.net/external/abc/https/example.com/a.png",
        ] {
            assert!(
                is_direct_file_url(discord),
                "{discord} tem extensão de arquivo"
            );
            assert!(
                !super::uses_direct_url_extractor(&parse(discord)),
                "{discord} deve ir para o extrator do Discord"
            );
        }
        // Só os hosts exatos: parecidos continuam no direct_url.
        for direto in [
            "https://cdn.discordapp.com.evil.example/a.png",
            "https://notcdn.discordapp.com/a.png",
            "https://discordapp.com/assets/a.png",
            "https://cdn.discord.com/a.png",
        ] {
            assert!(
                super::uses_direct_url_extractor(&parse(direto)),
                "{direto} continua no direct_url"
            );
        }
    }

    #[test]
    fn select_best_direct_plan_prefers_adaptive_merge_above_muxed_when_ffmpeg_available() {
        use savor_domain::{
            formats::MediaFormat,
            media::{MediaKind, Protocol},
            policies::PostProcessingStep,
            urls::MediaUrl,
            value_objects::{Bitrate, Resolution},
        };

        let mut muxed = MediaFormat::new("18", "mp4", MediaKind::Video, Protocol::Direct);
        muxed.url = Some(MediaUrl::parse("https://cdn.example.com/18.mp4").unwrap());
        muxed.resolution = Some(Resolution {
            width: 640,
            height: 360,
        });
        muxed.vcodec = Some("avc1".to_string());
        muxed.acodec = Some("mp4a".to_string());
        muxed.quality_score = 360;

        let mut video_hd = MediaFormat::new("136", "mp4", MediaKind::Video, Protocol::Direct);
        video_hd.url = Some(MediaUrl::parse("https://cdn.example.com/136.mp4").unwrap());
        video_hd.resolution = Some(Resolution {
            width: 1280,
            height: 720,
        });
        video_hd.vcodec = Some("avc1".to_string());
        video_hd.quality_score = 720;

        let mut audio = MediaFormat::new("140", "m4a", MediaKind::Audio, Protocol::Direct);
        audio.url = Some(MediaUrl::parse("https://cdn.example.com/140.m4a").unwrap());
        audio.acodec = Some("mp4a".to_string());
        audio.bitrate = Some(Bitrate::from_bps(128_000));
        audio.quality_score = 128;

        let formats = vec![muxed, video_hd, audio];

        let (selected, steps) = super::select_direct_plan(
            &formats,
            &savor_domain::policies::FormatPolicy::BestQuality,
            true,
        )
        .unwrap();
        assert_eq!(selected.len(), 2);
        assert_eq!(selected[0].format_id, "136");
        assert_eq!(selected[1].format_id, "140");
        assert_eq!(steps, vec![PostProcessingStep::MergeVideoAudio]);

        let (fallback, fallback_steps) = super::select_direct_plan(
            &formats,
            &savor_domain::policies::FormatPolicy::BestQuality,
            false,
        )
        .unwrap();
        assert_eq!(fallback.len(), 1);
        assert_eq!(fallback[0].format_id, "18");
        assert!(fallback_steps.is_empty());

        let (audio_only, audio_steps) = super::select_direct_plan(
            &formats,
            &savor_domain::policies::FormatPolicy::AudioOnly,
            true,
        )
        .unwrap();
        assert_eq!(audio_only.len(), 1);
        assert_eq!(audio_only[0].format_id, "140");
        assert!(audio_steps.is_empty());

        let (worst, worst_steps) = super::select_direct_plan(
            &formats,
            &savor_domain::policies::FormatPolicy::CustomSelector("worst".to_string()),
            true,
        )
        .unwrap();
        assert_eq!(worst.len(), 1);
        assert_eq!(worst[0].format_id, "18");
        assert!(worst_steps.is_empty());

        let mut hls =
            MediaFormat::new("hls-manifest", "m3u8", MediaKind::LiveStream, Protocol::Hls);
        hls.url = Some(MediaUrl::parse("https://cdn.example.com/live.m3u8").unwrap());
        let (manifest, manifest_steps) = super::select_manifest_plan(&[hls]).unwrap();
        assert_eq!(manifest.len(), 1);
        assert_eq!(manifest[0].protocol, Protocol::Hls);
        assert!(manifest_steps.is_empty());
    }

    use savor_domain::{
        formats::MediaFormat,
        media::{MediaKind, Protocol},
        policies::PostProcessingStep,
        resource::ResolvedResource,
        urls::{CanonicalUrl, MediaUrl},
        value_objects::Bitrate,
    };

    fn hls_pair_formats() -> Vec<MediaFormat> {
        let video = |id: &str, w: u32, h: u32, bps: u64| {
            let mut f = MediaFormat::new(id, "mp4", MediaKind::Video, Protocol::Hls);
            f.url =
                Some(MediaUrl::parse(&format!("https://cdn.example.com/{id}/media.m3u8")).unwrap());
            f.vcodec = Some("avc1.640028".to_string());
            f.acodec = None;
            f.resolution = Some(savor_domain::value_objects::Resolution::new(w, h));
            f.bitrate = Some(Bitrate::from_bps(bps));
            f
        };
        let audio = |id: &str, bps: u64, score: i32| {
            let mut f = MediaFormat::new(id, "m4a", MediaKind::Audio, Protocol::Hls);
            f.url =
                Some(MediaUrl::parse(&format!("https://cdn.example.com/{id}/media.m3u8")).unwrap());
            f.vcodec = None;
            f.acodec = Some("mp4a.40.2".to_string());
            f.bitrate = Some(Bitrate::from_bps(bps));
            f.quality_score = score;
            f
        };
        vec![
            video("hls-720", 1280, 720, 2_600_000),
            video("hls-2160", 3840, 2160, 21_000_000),
            video("hls-240", 426, 240, 400_000),
            audio("hls-audio-low", 0, 1),
            audio("hls-audio-high", 0, 2),
        ]
    }

    fn resource_with(formats: Vec<MediaFormat>) -> ResolvedResource {
        let identity = savor_domain::resource::ResourceIdentity::new(
            savor_domain::identifiers::PlatformId::parse("vimeo").unwrap(),
            savor_domain::identifiers::ExtractorId::parse("vimeo").unwrap(),
            savor_domain::identifiers::ContentId::parse("1").unwrap(),
        );
        let mut resource = ResolvedResource::new(
            identity,
            CanonicalUrl::parse("https://player.vimeo.com/video/1").unwrap(),
            MediaKind::Video,
            "teste",
        );
        resource.formats = formats;
        resource
    }

    fn separate_direct_tracks() -> ResolvedResource {
        use savor_domain::value_objects::Resolution;

        let video = |id: &str, height| {
            let mut f = MediaFormat::new(id, "mp4", MediaKind::Video, Protocol::Direct);
            f.url = Some(MediaUrl::parse(&format!("https://cdn.example.com/{id}.mp4")).unwrap());
            f.vcodec = Some("avc1".into());
            f.resolution = Some(Resolution::new(height * 16 / 9, height));
            f
        };
        let audio = |id: &str, bps| {
            let mut f = MediaFormat::new(id, "m4a", MediaKind::Audio, Protocol::Direct);
            f.url = Some(MediaUrl::parse(&format!("https://cdn.example.com/{id}.m4a")).unwrap());
            f.acodec = Some("mp4a".into());
            f.bitrate = Some(Bitrate::from_bps(bps));
            f
        };
        resource_with(vec![
            video("hd", 720),
            audio("low", 48_000),
            video("sd", 144),
            audio("high", 128_000),
        ])
    }

    #[test]
    fn direct_tracks_worst_merges_lowest_video_and_audio() {
        use savor_domain::policies::FormatPolicy;

        let resource = separate_direct_tracks();
        let policy = FormatPolicy::CustomSelector("worst".into());
        let (formats, steps) = super::select_plan_for_resource(&resource, &policy, true).unwrap();
        let ids: Vec<_> = formats.iter().map(|f| f.format_id.as_str()).collect();
        assert_eq!(ids, ["sd", "low"]);
        assert_eq!(steps, [PostProcessingStep::MergeVideoAudio]);
    }

    #[test]
    fn direct_tracks_need_ffmpeg_except_for_audio_only() {
        use savor_domain::policies::FormatPolicy;

        let resource = separate_direct_tracks();
        let mut manifest = MediaFormat::new("auto", "m3u8", MediaKind::Video, Protocol::Hls);
        manifest.url = Some(MediaUrl::parse("https://cdn.example.com/master.m3u8").unwrap());
        let mut mixed = separate_direct_tracks();
        mixed.formats.push(manifest);
        for resource in [&resource, &mixed] {
            for policy in [
                FormatPolicy::BestQuality,
                FormatPolicy::CustomSelector("worst".into()),
            ] {
                assert!(super::select_plan_for_resource(resource, &policy, false).is_none());
            }
            let (audio, steps) =
                super::select_plan_for_resource(resource, &FormatPolicy::AudioOnly, false).unwrap();
            assert_eq!(audio[0].format_id, "high");
            assert!(steps.is_empty());
        }
    }

    #[test]
    fn direct_tracks_keep_complete_or_standalone_formats_without_ffmpeg() {
        use savor_domain::policies::FormatPolicy;

        let mut resource = separate_direct_tracks();
        let mut complete = resource.formats[0].clone();
        complete.format_id = "combined".into();
        complete.acodec = Some("mp4a".into());
        resource.formats.push(complete);
        for policy in [
            FormatPolicy::BestQuality,
            FormatPolicy::CustomSelector("worst".into()),
        ] {
            let (formats, steps) =
                super::select_plan_for_resource(&resource, &policy, false).unwrap();
            assert_eq!(formats[0].format_id, "combined");
            assert!(steps.is_empty());
            for single in &resource.formats[..2] {
                let (formats, steps) =
                    super::select_direct_plan(std::slice::from_ref(single), &policy, false)
                        .unwrap();
                assert_eq!(formats[0].format_id, single.format_id);
                assert!(steps.is_empty());
            }
        }
    }

    #[test]
    fn live_separate_hls_tracks_must_not_pick_the_first_playlist() {
        use savor_domain::policies::FormatPolicy;

        let mut resource = resource_with(hls_pair_formats());
        resource.kind = MediaKind::LiveStream;
        for policy in [
            FormatPolicy::BestQuality,
            FormatPolicy::CustomSelector("worst".into()),
        ] {
            assert!(super::select_plan_for_resource(&resource, &policy, false).is_none());
            let (formats, steps) =
                super::select_plan_for_resource(&resource, &policy, true).unwrap();
            assert_eq!(formats.len(), 2);
            assert_eq!(steps, [PostProcessingStep::MergeVideoAudio]);
        }
    }

    #[test]
    fn live_uses_complete_file_when_hls_cannot_be_merged() {
        use savor_domain::policies::FormatPolicy;

        let mut resource = resource_with(hls_pair_formats());
        resource.kind = MediaKind::LiveStream;
        let mut combined = resource.formats[0].clone();
        combined.protocol = Protocol::Direct;
        combined.format_id = "combined".into();
        combined.url = Some(MediaUrl::parse("https://cdn.example.com/complete.mp4").unwrap());
        combined.acodec = Some("mp4a".into());
        resource.formats.push(combined);

        let (formats, steps) =
            super::select_plan_for_resource(&resource, &FormatPolicy::BestQuality, false).unwrap();
        assert_eq!(formats[0].format_id, "combined");
        assert!(steps.is_empty());
    }

    #[test]
    fn separate_hls_video_and_audio_are_merged() {
        use savor_domain::policies::FormatPolicy;
        let resource = resource_with(hls_pair_formats());

        let (best, steps) =
            super::select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true).unwrap();
        let ids: Vec<&str> = best.iter().map(|f| f.format_id.as_str()).collect();
        assert_eq!(ids, ["hls-2160", "hls-audio-high"]);
        assert_eq!(steps, vec![PostProcessingStep::MergeVideoAudio]);
        assert_eq!(super::merged_container_ext(&best[0], &best[1]), "mp4");

        let (worst, worst_steps) = super::select_plan_for_resource(
            &resource,
            &FormatPolicy::CustomSelector("worst".to_string()),
            true,
        )
        .unwrap();
        let ids: Vec<&str> = worst.iter().map(|f| f.format_id.as_str()).collect();
        assert_eq!(ids, ["hls-240", "hls-audio-low"]);
        assert_eq!(worst_steps, vec![PostProcessingStep::MergeVideoAudio]);

        let (audio, audio_steps) =
            super::select_plan_for_resource(&resource, &FormatPolicy::AudioOnly, true).unwrap();
        assert_eq!(audio.len(), 1);
        assert_eq!(audio[0].format_id, "hls-audio-high");
        assert!(audio_steps.is_empty());

        // Sem ffmpeg não dá para juntar: recusa em vez de baixar vídeo mudo.
        assert!(
            super::select_plan_for_resource(&resource, &FormatPolicy::BestQuality, false).is_none()
        );
    }

    #[test]
    fn best_uses_bitrate_before_container_at_equal_resolution() {
        use savor_domain::policies::FormatPolicy;
        let mut resource = separate_direct_tracks();
        let mut video = resource.formats[0].clone();
        video.format_id = "higher-rate".into();
        video.ext = "webm".into();
        video.vcodec = Some("vp9".into());
        video.bitrate = Some(Bitrate::from_bps(3_000_000));
        let mut combined = resource.formats[0].clone();
        combined.acodec = Some("mp4a".into());
        combined.bitrate = Some(Bitrate::from_bps(1_000_000));
        resource.formats.extend([video, combined]);
        let (formats, steps) =
            super::select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true).unwrap();
        assert_eq!(formats[0].format_id, "higher-rate");
        assert_eq!(formats[1].format_id, "high");
        assert_eq!(steps, [PostProcessingStep::MergeVideoAudio]);
        assert_eq!(super::merged_container_ext(&formats[0], &formats[1]), "mkv");
    }

    #[test]
    fn best_uses_full_image_area_then_file_size() {
        use savor_domain::policies::FormatPolicy;
        use savor_domain::value_objects::Resolution;
        let image = |id: &str, width, height, bytes: u64| {
            let mut f = MediaFormat::new(id, "jpg", MediaKind::Image, Protocol::Direct);
            f.url = Some(MediaUrl::parse("https://example.com/image.jpg").unwrap());
            f.resolution = Some(Resolution::new(width, height));
            f.byte_count = Some(bytes.into());
            f
        };
        let mut resource = resource_with(vec![
            image("original", 2000, 1200, 800_000),
            image("compressed", 2000, 1200, 200_000),
            image("preview", 800, 1400, 100_000),
        ]);
        resource.kind = MediaKind::Image;
        let (formats, _) =
            super::select_plan_for_resource(&resource, &FormatPolicy::BestQuality, false).unwrap();
        assert_eq!(formats[0].format_id, "original");
    }

    #[test]
    fn best_breaks_equal_video_ties_by_audio_then_direct() {
        use savor_domain::policies::FormatPolicy;
        let mut formats = hls_pair_formats();
        let mut video = formats[1].clone();
        video.protocol = Protocol::Direct;
        let mut audio = formats[4].clone();
        audio.protocol = Protocol::Direct;
        audio.bitrate = Some(Bitrate::from_bps(128_000));
        formats.extend([video, audio]);
        for (bps, expected) in [
            (192_000, Protocol::Hls),
            (128_000, Protocol::Direct),
            (96_000, Protocol::Direct),
        ] {
            formats[4].bitrate = Some(Bitrate::from_bps(bps));
            let resource = resource_with(formats.clone());
            let (chosen, _) =
                super::select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true)
                    .unwrap();
            assert_eq!(chosen[0].protocol, expected);
            assert_eq!(chosen[1].protocol, expected);
        }
    }

    #[test]
    fn best_compares_direct_and_separate_hls_when_merge_is_possible() {
        use savor_domain::policies::FormatPolicy;
        let mut muxed = MediaFormat::new("18", "mp4", MediaKind::Video, Protocol::Direct);
        muxed.url = Some(MediaUrl::parse("https://cdn.example.com/18.mp4").unwrap());
        muxed.vcodec = Some("avc1".to_string());
        muxed.acodec = Some("mp4a".to_string());
        muxed.resolution = Some(savor_domain::value_objects::Resolution::new(640, 360));

        let mut with_hls_pair = hls_pair_formats();
        with_hls_pair.push(muxed.clone());
        let mut manifest =
            MediaFormat::new("hls-manifest", "m3u8", MediaKind::Video, Protocol::Hls);
        manifest.url = Some(MediaUrl::parse("https://cdn.example.com/master.m3u8").unwrap());

        let ids = |plan: Option<(Vec<MediaFormat>, Vec<PostProcessingStep>)>| {
            plan.map(|(f, s)| (f.into_iter().map(|x| x.format_id).collect::<Vec<_>>(), s))
        };
        let mut higher_direct = hls_pair_formats();
        let mut uhd = muxed.clone();
        uhd.resolution = Some(savor_domain::value_objects::Resolution::new(7680, 4320));
        higher_direct.push(uhd);
        for (formats, hls_is_better) in [
            (vec![muxed.clone()], false),
            (with_hls_pair, true),
            (higher_direct, false),
            (vec![muxed.clone(), manifest.clone()], false),
            (vec![manifest], false),
        ] {
            let resource = resource_with(formats);
            for policy in [
                FormatPolicy::BestQuality,
                FormatPolicy::AudioOnly,
                FormatPolicy::CustomSelector("worst".to_string()),
            ] {
                for ffmpeg in [true, false] {
                    let expected = if hls_is_better && ffmpeg && policy == FormatPolicy::BestQuality
                    {
                        Some((
                            vec!["hls-2160".into(), "hls-audio-high".into()],
                            vec![PostProcessingStep::MergeVideoAudio],
                        ))
                    } else {
                        ids(
                            super::select_direct_plan(&resource.formats, &policy, ffmpeg)
                                .or_else(|| super::select_manifest_plan(&resource.formats)),
                        )
                    };
                    assert_eq!(
                        ids(super::select_plan_for_resource(&resource, &policy, ffmpeg)),
                        expected,
                        "{policy:?} ffmpeg={ffmpeg}"
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn netscape_cookies_from_config_reach_youtube_extractor_end_to_end() {
        use std::sync::Mutex;

        use savor_config::Config;
        use savor_domain::urls::CanonicalUrl;
        use savor_extractor_sdk::{
            ExtractContext, Extractor, ExtractorCookieStore, ExtractorHttpClient,
            ExtractorHttpRequest, ExtractorHttpResponse,
        };
        use savor_extractors::YouTubeExtractor;

        let dir = tempfile::tempdir().unwrap();
        let cookies_path = dir.path().join("cookies.txt");
        let future_expiry = chrono::Utc::now().timestamp() + 86_400;
        std::fs::write(
            &cookies_path,
            format!(
                "# Netscape HTTP Cookie File\n\
.youtube.com\tTRUE\t/\tTRUE\t{future_expiry}\tSOCS\tCAESEwgDEgk2OTk4OTk5OTk\n\
.otherdomain.example\tTRUE\t/\tTRUE\t{future_expiry}\tSECRET\tmust_not_leak\n"
            ),
        )
        .unwrap();

        let mut cfg = Config::default();
        cfg.network.cookies_file = Some(cookies_path.to_string_lossy().into_owned());

        let cookie_store = super::load_cookie_store(&cfg).unwrap();
        let yt_header = cookie_store
            .cookie_header_for_url("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
            .unwrap();
        assert!(yt_header.contains("SOCS=CAESEwgDEgk2OTk4OTk5OTk"));
        assert!(!yt_header.contains("must_not_leak"));

        struct CapturingHttp {
            cookie: Mutex<Option<String>>,
        }

        #[async_trait::async_trait]
        impl ExtractorHttpClient for CapturingHttp {
            async fn post(
                &self,
                request: ExtractorHttpRequest,
            ) -> Result<ExtractorHttpResponse, savor_domain::errors::ExtractError> {
                *self.cookie.lock().unwrap() = request.headers.get("cookie").cloned();
                let body = serde_json::json!({
                    "playabilityStatus": { "status": "OK" },
                    "videoDetails": { "videoId": "jNQXAC9IVRw", "title": "Me at the zoo" },
                    "streamingData": {
                        "formats": [{
                            "itag": 18,
                            "url": "https://rr1---sn-example.googlevideo.com/videoplayback?itag=18",
                            "mimeType": "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"",
                            "width": 640,
                            "height": 360
                        }]
                    }
                });
                Ok(ExtractorHttpResponse {
                    status_code: 200,
                    headers: Default::default(),
                    body: serde_json::to_vec(&body).unwrap(),
                    final_url: request.url,
                })
            }
        }

        let http = CapturingHttp {
            cookie: Mutex::new(None),
        };
        let extractor = YouTubeExtractor::try_new().unwrap();
        let url = CanonicalUrl::parse("https://www.youtube.com/watch?v=jNQXAC9IVRw").unwrap();
        let resource = extractor
            .resolve(
                ExtractContext {
                    http: &http,
                    cookies: &cookie_store,
                    ..ExtractContext::default()
                },
                url,
            )
            .await
            .unwrap();
        assert_eq!(resource.title, "Me at the zoo");
        let sent_cookie = http.cookie.lock().unwrap().clone().unwrap();
        assert!(sent_cookie.contains("SOCS=CAESEwgDEgk2OTk4OTk5OTk"));
        assert!(!sent_cookie.contains("must_not_leak"));

        // Arquivo ausente falha fechado
        cfg.network.cookies_file = Some(dir.path().join("missing.txt").to_string_lossy().into());
        assert!(super::load_cookie_store(&cfg).is_err());
    }
}

#[cfg(test)]
mod staging_tests {
    use super::{
        manifest_transfer_error, part_artifact_id, remove_job_staging, sniff_container_ext,
    };

    #[test]
    fn container_is_sniffed_from_content() {
        let temp = tempfile::tempdir().unwrap();
        let cases: [(&[u8], Option<&str>); 4] = [
            (b"   ftypisom  ", Some("mp4")),
            (b"G@rest", Some("ts")),
            (b"<html>", None),
            (b"", None),
        ];
        for (i, (bytes, expected)) in cases.iter().enumerate() {
            let path = temp.path().join(format!("f{i}"));
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(sniff_container_ext(&path), *expected, "caso {i}");
        }
    }
    use savor_domain::errors::DownloadError;

    #[test]
    fn hls_refresh_only_for_rejected_media_urls() {
        for (code, status, expected) in [
            ("HLS_SEGMENT_FETCH_FAILED", "404", true),
            ("HLS_MANIFEST_FETCH_FAILED", "403", true),
            ("HLS_MANIFEST_FETCH_FAILED", "410", true),
            ("HLS_MANIFEST_FETCH_FAILED", "429", false),
            ("HLS_DRM_UNSUPPORTED", "403", false),
        ] {
            let error = savor_domain::errors::SavorError::network(code, "HLS").with_context(status);
            let mapped = manifest_transfer_error(DownloadError::Core(error));
            assert_eq!(mapped.code.as_str(), "TRANSFER_FAILED");
            assert_eq!(
                mapped.technical_context.as_deref() == Some("HLS_URL_STALE"),
                expected
            );
        }
    }

    /// Pausa/cancelamento do HLS ou DASH é job interrompido, não falha de transferência.
    #[test]
    fn paused_or_cancelled_manifest_is_job_interrupted() {
        for error in [
            DownloadError::Paused("p".into()),
            DownloadError::Cancelled("c".into()),
        ] {
            assert_eq!(
                manifest_transfer_error(error).code.as_str(),
                "JOB_INTERRUPTED"
            );
        }
        assert_eq!(
            manifest_transfer_error(DownloadError::Network("x".into()))
                .code
                .as_str(),
            "TRANSFER_FAILED"
        );
    }
    use savor_domain::ids::{JobId, PlanId};
    use savor_download::StagingArea;

    /// As partes de um plano têm ids fixos: a nova tentativa do job reencontra as mesmas partes.
    #[test]
    fn part_ids_are_stable_and_distinct() {
        let plan = PlanId::new();
        assert_eq!(part_artifact_id(plan, 1), part_artifact_id(plan, 1));
        assert_ne!(part_artifact_id(plan, 1), part_artifact_id(plan, 2));
        assert_ne!(
            part_artifact_id(plan, 1).as_uuid(),
            plan.as_uuid(),
            "parte não pode ter o id do arquivo principal"
        );
        assert_ne!(
            part_artifact_id(plan, 1),
            part_artifact_id(PlanId::new(), 1)
        );
    }

    #[test]
    fn odysee_checks_original_before_delivery_even_for_same_size() {
        let dir = tempfile::tempdir().unwrap();
        let stage = StagingArea::new(dir.path(), JobId::new());
        let id = savor_domain::ids::ArtifactId::new();
        let path = stage.staged_artifact_path(id);
        stage.create_dirs().unwrap();
        let expected = "original-cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7";
        std::fs::write(&path, b"abc").unwrap();
        super::verify_odysee_original(&stage, id, expected).unwrap();
        assert!(path.exists());
        for bad in [&b"ab"[..], b"abd"] {
            stage.create_dirs().unwrap();
            std::fs::write(stage.staged_identity_path(id), b"{}").unwrap();
            std::fs::write(&path, bad).unwrap();
            let error = super::verify_odysee_original(&stage, id, expected).unwrap_err();
            assert!(!path.exists() && !stage.staged_identity_path(id).exists());
            assert_eq!(
                error.category,
                savor_domain::errors::ErrorCategory::Integrity
            );
        }
    }

    /// Arquivo maior que o bloco de leitura (64 KiB): prova que a leitura em blocos dá o mesmo
    /// SHA-384 de referência (calculado com `hashlib.sha384` do Python).
    #[test]
    fn odysee_checks_original_hash_across_read_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let stage = StagingArea::new(dir.path(), JobId::new());
        let id = savor_domain::ids::ArtifactId::new();
        stage.create_dirs().unwrap();
        let data: Vec<u8> = (0..200_000_u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(stage.staged_artifact_path(id), &data).unwrap();
        let expected = "original-8044b00924d5cc247db52235d55752c4ddeced766f209ab58201103f60fdde2866e473ec7761f97dd4fbfd272b43b1a6";
        super::verify_odysee_original(&stage, id, expected).unwrap();
    }

    #[test]
    fn onedrive_staged_original_requires_exact_size_and_signature() {
        use super::{CanonicalUrl, OneDrivePublicoExtractor};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("original.part");
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01";
        let url = CanonicalUrl::parse("https://1drv.ms/i/c/0000000000000000/amostra").unwrap();
        let resource =
            OneDrivePublicoExtractor::browser_resource(url, "image/png", png.len() as u64).unwrap();
        let format = &resource.formats[0];
        std::fs::write(&file, png).unwrap();
        let (hash, size) = super::verify_onedrive_file(&file, format).unwrap();
        assert_eq!(size, png.len() as u64);
        assert_eq!(hash, blake3::hash(png).to_hex().to_string());
        for bad in [&png[..17], &[0; 20]] {
            std::fs::write(&file, bad).unwrap();
            assert!(super::verify_onedrive_file(&file, format).is_err());
        }
    }

    /// Depois do job, some a pasta do plano e a `.savor-staging` vazia; a de outro job fica.
    #[test]
    fn job_staging_is_removed_after_completion() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join(".savor-staging");
        let mine = StagingArea::new(&root, JobId::new());
        mine.create_dirs().unwrap();
        std::fs::write(mine.job_dir().join("frag_0.tmp"), b"x").unwrap();
        remove_job_staging(&mine);
        assert!(!root.exists());

        let custom = StagingArea::new(temp.path(), JobId::new());
        custom.create_dirs().unwrap();
        remove_job_staging(&custom);
        assert!(temp.path().exists());
        assert!(!custom.job_dir().exists());

        let other = StagingArea::new(&root, JobId::new());
        other.create_dirs().unwrap();
        let again = StagingArea::new(&root, JobId::new());
        again.create_dirs().unwrap();
        remove_job_staging(&again);
        assert!(other.job_dir().exists());
        assert!(!again.job_dir().exists());
    }
}
