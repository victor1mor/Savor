#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de integração do fluxo de download e recursos avançados do YouTube (S0156).
//!
//! Cobre a integração completa do `YouTubeExtractor` com o motor de planejamento,
//! seleção de formatos, pós-processamento, sidecars, playlists, lives e DRM.

use std::fs;
use std::path::PathBuf;

use savor_core::format_selection::{rank_audios, rank_videos};
use savor_core::traits::{
    Downloader, ExtractContext, Extractor, MediaBackend, MediaOperation, RefreshRequest,
    TransferContext,
};
use savor_domain::formats::MediaFormat;
use savor_domain::ids::RequestId;
use savor_domain::media::{DrmType, MediaKind, Protocol, ResourceAvailability};
use savor_domain::plan::{DownloadPlan, PlannedArtifact};
use savor_domain::policies::{FormatPolicy, PostProcessingStep};
use savor_domain::urls::{CanonicalUrl, MediaUrl};
use savor_extractor_sdk::{ExtractorHttpClient, ExtractorHttpRequest, ExtractorHttpResponse};
use savor_extractors::YouTubeExtractor;
use savor_testkit::fakes::{FakeDownloader, FakeJobRepository, FakeMediaBackend};
use savor_testkit::temp_dir::TestTempDir;

struct FixtureHttp {
    body: Vec<u8>,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FixtureHttp {
    async fn get(
        &self,
        _request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, savor_domain::errors::ExtractError> {
        Ok(ExtractorHttpResponse {
            status_code: 200,
            headers: Default::default(),
            body: self.body.clone(),
            final_url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string(),
        })
    }
}

struct InnertubePostFixtureHttp {
    body: Vec<u8>,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for InnertubePostFixtureHttp {
    async fn post(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, savor_domain::errors::ExtractError> {
        assert!(
            request.url.contains("/youtubei/v1/player"),
            "Esperado POST para /youtubei/v1/player, obtido: {}",
            request.url
        );
        Ok(ExtractorHttpResponse {
            status_code: 200,
            headers: Default::default(),
            body: self.body.clone(),
            final_url: request.url,
        })
    }
}

fn get_workspace_root() -> PathBuf {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let mut current = PathBuf::from(manifest_dir);
    while !current.join("Cargo.toml").exists() || !current.join("crates").exists() {
        if let Some(parent) = current.parent() {
            current = parent.to_path_buf();
        } else {
            break;
        }
    }
    current
}

fn load_youtube_fixture(filename: &str) -> serde_json::Value {
    let root = get_workspace_root();
    let fixture_path = root
        .join("fixtures")
        .join("extractors")
        .join("youtube")
        .join(filename);
    assert!(
        fixture_path.exists(),
        "Fixture {filename} não encontrada em {fixture_path:?}"
    );
    let content = fs::read_to_string(&fixture_path).expect("Ler fixture");
    serde_json::from_str(&content).expect("Parse JSON da fixture")
}

#[tokio::test]
async fn test_youtube_regular_video_download_flow_and_adaptive_merge() {
    let extractor = YouTubeExtractor::new();
    let json = load_youtube_fixture("player_regular_video.json");
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=dQw4w9WgXcQ").expect("URL canônica");

    // 1. Resolução dos metadados e formatos do YouTube
    let resource = extractor
        .parse_player_response(&json, &canonical)
        .expect("Parsing do vídeo regular");

    assert_eq!(resource.identity.platform_id.as_str(), "youtube");
    assert_eq!(resource.kind, MediaKind::Video);
    assert!(!resource.formats.is_empty(), "Formatos devem existir");

    // 2. Seleção de Formatos: Melhor Vídeo Adaptativo + Melhor Áudio Adaptativo
    let best_video = rank_videos(&resource.formats, &[])
        .into_iter()
        .next()
        .expect("Melhor vídeo");
    let best_audio = rank_audios(&resource.formats, &[])
        .into_iter()
        .next()
        .expect("Melhor áudio");

    assert_eq!(best_video.format_id, "137", "Itag 137 é 1080p AVC1");
    assert!(
        best_audio.is_audio_only(),
        "Melhor áudio deve ser audio-only"
    );
    assert_eq!(
        best_audio.format_id, "251",
        "Itag 251 é Opus 160k (qualidade máxima)"
    );

    // 3. Construção do DownloadPlan com passo de merge
    let (selected, steps) = savor_core::execution::select_plan_for_resource(
        &resource,
        &FormatPolicy::BestQuality,
        true,
    )
    .expect("Plano adaptativo da CLI");
    assert_eq!(selected[0].format_id, best_video.format_id);
    assert_eq!(selected[1].format_id, best_audio.format_id);
    let request_id = RequestId::new();
    let mut plan_builder = DownloadPlan::builder(request_id, resource.identity.clone());
    plan_builder
        .effective_format_policy(FormatPolicy::BestQuality)
        .selected_formats(selected);
    for step in steps {
        plan_builder.add_post_processing_step(step);
    }

    let plan = plan_builder.build().expect("Plano de download válido");
    assert_eq!(plan.selected_formats.len(), 2);
    assert_eq!(
        plan.post_processing_steps,
        vec![PostProcessingStep::MergeVideoAudio]
    );

    // 4. Execução mockada de download dos 2 fluxos em staging
    let temp_dir = TestTempDir::new().expect("Temp dir");
    let downloader = FakeDownloader;
    let media_backend = FakeMediaBackend;

    let video_staging = temp_dir.path().join("video_stream.mp4");
    let audio_staging = temp_dir.path().join("audio_stream.webm");
    let final_merged = temp_dir.path().join("Rick_Astley_1080p.mp4");

    let v_art = PlannedArtifact::new(
        plan.id,
        best_video.url.clone().unwrap(),
        best_video.clone(),
        "video_stream.mp4",
    );
    let a_art = PlannedArtifact::new(
        plan.id,
        best_audio.url.clone().unwrap(),
        best_audio.clone(),
        "audio_stream.webm",
    );

    let transfer_ctx = TransferContext::new(temp_dir.path(), temp_dir.path());
    let v_report = downloader
        .transfer(transfer_ctx.clone(), v_art)
        .await
        .expect("Download do vídeo");
    let a_report = downloader
        .transfer(transfer_ctx, a_art)
        .await
        .expect("Download do áudio");

    assert_eq!(v_report.bytes_transferred, 1024);
    assert_eq!(a_report.bytes_transferred, 1024);

    // 5. Execução do merge de áudio e vídeo via MediaBackend
    let merge_op = MediaOperation::MergeVideoAudio {
        video_path: video_staging.clone(),
        audio_path: audio_staging.clone(),
        output_path: final_merged.clone(),
    };
    let media_output = media_backend
        .execute(merge_op)
        .await
        .expect("Merge de áudio + vídeo");
    assert_eq!(media_output.output_path, final_merged);

    // 6. Verificação de Sidecars (Thumbnails e Legendas)
    assert!(
        !resource.thumbnails.is_empty(),
        "Thumbnails devem ser extraídas"
    );
    assert!(
        !resource.subtitles.is_empty(),
        "Legendas devem ser extraídas"
    );
    let subtitle_vtt = &resource.subtitles[0];
    assert_eq!(subtitle_vtt.ext, "vtt");
    assert!(!subtitle_vtt.language.is_empty());
}

#[tokio::test]
async fn test_youtube_music_audio_only_download_flow() {
    let extractor = YouTubeExtractor::new();
    let json = load_youtube_fixture("player_regular_video.json");
    let canonical = CanonicalUrl::parse("https://music.youtube.com/watch?v=dQw4w9WgXcQ")
        .expect("URL YouTube Music");

    // 1. Resolução
    let resource = extractor
        .parse_player_response(&json, &canonical)
        .expect("Parsing YouTube Music");

    // 2. Seleção de Formato: Apenas Áudio (Best Audio)
    let best_audio = rank_audios(&resource.formats, &[])
        .into_iter()
        .next()
        .expect("Melhor trilha de áudio");

    assert!(best_audio.is_audio_only());
    assert_eq!(best_audio.format_id, "251");
    assert_eq!(best_audio.ext, "webm");

    // 3. DownloadPlan para áudio dedicado
    let request_id = RequestId::new();
    let mut plan_builder = DownloadPlan::builder(request_id, resource.identity.clone());
    plan_builder
        .effective_format_policy(FormatPolicy::AudioOnly)
        .add_selected_format(best_audio.clone());

    let plan = plan_builder.build().expect("Plano de áudio");
    assert_eq!(plan.selected_formats.len(), 1);
    assert_eq!(plan.selected_formats[0].ext, "webm");

    // 4. Execução de download
    let temp_dir = TestTempDir::new().expect("Temp dir");
    let downloader = FakeDownloader;

    let art = PlannedArtifact::new(
        plan.id,
        best_audio.url.clone().unwrap(),
        best_audio.clone(),
        "rick_astley_track.webm",
    );

    let transfer_ctx = TransferContext::new(temp_dir.path(), temp_dir.path());
    let report = downloader
        .transfer(transfer_ctx, art)
        .await
        .expect("Download de áudio");
    assert!(report.bytes_transferred > 0);
}

#[tokio::test]
async fn test_youtube_shorts_vertical_video_download_flow() {
    let extractor = YouTubeExtractor::new();
    let json = load_youtube_fixture("player_shorts.json");
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/shorts/short123456").expect("URL Shorts");

    // 1. Resolução
    let resource = extractor
        .parse_player_response(&json, &canonical)
        .expect("Parsing de Shorts");

    assert_eq!(resource.kind, MediaKind::Video);
    assert_eq!(resource.title, "Epic Vertical Short");

    // 2. Seleção de vídeo vertical
    let best_video = rank_videos(&resource.formats, &[])
        .into_iter()
        .next()
        .expect("Formato de vídeo vertical");

    let res = best_video.resolution.expect("Resolução vertical");
    assert_eq!(res.width, 1080);
    assert_eq!(res.height, 1920);

    // 3. Plano e download
    let request_id = RequestId::new();
    let mut plan_builder = DownloadPlan::builder(request_id, resource.identity.clone());
    plan_builder.add_selected_format(best_video.clone());
    let plan = plan_builder.build().expect("Plano de Shorts");

    let temp_dir = TestTempDir::new().expect("Temp dir");
    let downloader = FakeDownloader;

    let art = PlannedArtifact::new(
        plan.id,
        best_video.url.clone().unwrap(),
        best_video.clone(),
        "short123456.mp4",
    );

    let transfer_ctx = TransferContext::new(temp_dir.path(), temp_dir.path());
    let report = downloader
        .transfer(transfer_ctx, art)
        .await
        .expect("Download de Shorts");
    assert!(report.bytes_transferred > 0);
}

#[tokio::test]
async fn test_youtube_live_stream_manifest_planning() {
    let extractor = YouTubeExtractor::new();
    let json = load_youtube_fixture("player_live_stream.json");
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/live/live1234567").expect("URL Live");

    // 1. Resolução de Live Stream
    let resource = extractor
        .parse_player_response(&json, &canonical)
        .expect("Parsing de Live Stream");

    assert_eq!(resource.kind, MediaKind::LiveStream);
    assert_eq!(resource.title, "NASA Live: Official Stream");

    // 2. Verificar manifestos HLS e DASH
    let hls_format = resource
        .formats
        .iter()
        .find(|f| f.protocol == Protocol::Hls)
        .expect("Manifesto HLS");
    let dash_format = resource
        .formats
        .iter()
        .find(|f| f.protocol == Protocol::Dash)
        .expect("Manifesto DASH");

    assert!(hls_format
        .url
        .as_ref()
        .unwrap()
        .as_str()
        .contains("hls_live"));
    assert!(dash_format
        .url
        .as_ref()
        .unwrap()
        .as_str()
        .contains("dash_live"));

    // 3. Plano de download selecionando o manifesto HLS
    let request_id = RequestId::new();
    let mut plan_builder = DownloadPlan::builder(request_id, resource.identity.clone());
    plan_builder.add_selected_format(hls_format.clone());
    let plan = plan_builder.build().expect("Plano de Live Stream");

    assert_eq!(plan.selected_formats[0].protocol, Protocol::Hls);
}

#[tokio::test]
async fn test_youtube_playlist_expansion_and_child_jobs() {
    let extractor = YouTubeExtractor::new();
    let json = load_youtube_fixture("browse_playlist.json");
    let canonical = CanonicalUrl::parse(
        "https://www.youtube.com/playlist?list=PLrEnWoR732-BtG1kJpG1x9t_l5y7XbS0Z",
    )
    .expect("URL Playlist");

    // 1. Resolução da Playlist
    let resource = extractor
        .parse_browse_response(&json, &canonical)
        .expect("Parsing de Playlist");

    assert_eq!(resource.kind, MediaKind::Playlist);
    assert_eq!(resource.children.len(), 2);

    // 2. Criação de planos de download filhos para cada item da playlist
    let fake_storage = FakeJobRepository::default();

    for (idx, child) in resource.children.iter().enumerate() {
        assert_eq!(child.identity.platform_id.as_str(), "youtube");
        let request_id = RequestId::new();
        let mut child_format = MediaFormat::new("18", "mp4", MediaKind::Video, Protocol::Direct);
        let media_url_str = format!(
            "https://rr1---sn-4g5ednls.googlevideo.com/videoplayback?id={}&itag=18",
            child.identity.content_id.as_str()
        );
        child_format.url = Some(MediaUrl::parse(&media_url_str).unwrap());

        let mut plan_builder = DownloadPlan::builder(request_id, child.identity.clone());
        plan_builder
            .output_template(format!(
                "%(playlist_index)02d - %(title)s [{}].mp4",
                idx + 1
            ))
            .add_selected_format(child_format);

        let plan = plan_builder.build().expect("Plano de item da playlist");
        savor_core::traits::JobRepository::create_plan(&fake_storage, &plan)
            .await
            .expect("Criar plano filho no repositório");
    }

    // 3. Validar que os jobs filhos foram persistidos no repositório
    let jobs = fake_storage.jobs.lock().unwrap();
    assert_eq!(jobs.len(), 2, "Dois jobs filhos criados na fila");
}

#[tokio::test]
async fn test_youtube_expired_url_refresh_during_transfer() {
    let extractor = YouTubeExtractor::new();
    let player = serde_json::to_string(&load_youtube_fixture("player_regular_video.json"))
        .expect("Serializar fixture do player");
    let http = FixtureHttp {
        body: format!("<script>var ytInitialPlayerResponse = {player};</script>").into_bytes(),
    };
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };
    let cid = savor_domain::identifiers::ContentId::parse("dQw4w9WgXcQ").unwrap();
    let identity = savor_domain::resource::ResourceIdentity::new(
        savor_domain::identifiers::PlatformId::parse("youtube").unwrap(),
        savor_domain::identifiers::ExtractorId::parse("youtube").unwrap(),
        cid,
    );

    // 1. Simular URL expirada de stream do GoogleVideo
    let expired_url = MediaUrl::parse(
        "https://rr1---sn-4g5ednls.googlevideo.com/videoplayback?expire=1700000000&id=dQw4w9WgXcQ&itag=137"
    ).unwrap();

    let refresh_req = RefreshRequest::new(identity, expired_url, "137");

    // 2. Renovar via `refresh_media_url`
    let refreshed = extractor
        .refresh_media_url(ctx, refresh_req)
        .await
        .expect("URL renovada com sucesso");

    // 3. Validar que a URL renovada contém novo expire e headers essenciais
    assert!(refreshed.media_url.as_str().contains("expire=1723737600"));
    assert_eq!(
        refreshed.headers.get("Referer").map(|s| s.as_str()),
        Some("https://www.youtube.com/")
    );
}

#[test]
fn test_youtube_drm_widevine_protected_rejection() {
    let extractor = YouTubeExtractor::new();
    let json = load_youtube_fixture("player_drm_protected.json");
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=drmvideo123").expect("URL canônica");

    // 1. Resolução do conteúdo protegido por Widevine
    let resource = extractor
        .parse_player_response(&json, &canonical)
        .expect("Parsing de payload DRM");

    // 2. Validação soberana: DRM identificado, disponibilidade indisponível, sem bypass
    assert!(resource.drm.is_protected);
    assert_eq!(resource.drm.drm_type, DrmType::Widevine);
    match resource.availability {
        ResourceAvailability::Unavailable(reason) => {
            assert!(
                reason.contains("Widevine DRM"),
                "Motivo de indisponibilidade deve citar Widevine DRM"
            );
        }
        _ => panic!("Disponibilidade deveria ser Unavailable"),
    }
}

#[tokio::test]
async fn test_youtube_innertube_post_resolution_with_real_fixture() {
    let extractor = YouTubeExtractor::try_new().expect("Criar YouTubeExtractor");
    let raw = fs::read(
        get_workspace_root().join("fixtures/extractors/youtube/player_innertube_real.json"),
    )
    .expect("Ler fixture real sanitizada do Innertube");
    let http = InnertubePostFixtureHttp { body: raw };
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };
    let canonical =
        CanonicalUrl::parse("https://www.youtube.com/watch?v=jNQXAC9IVRw").expect("URL canônica");

    let resource = extractor
        .resolve(ctx, canonical)
        .await
        .expect("Resolução via POST Innertube");

    assert_eq!(resource.identity.platform_id.as_str(), "youtube");
    assert_eq!(resource.identity.content_id.as_str(), "jNQXAC9IVRw");
    assert_eq!(resource.title, "Me at the zoo");
    assert!(!resource.formats.is_empty());
    let has_muxed_mp4 = resource.formats.iter().any(|f| {
        f.format_id == "18"
            && f.protocol == Protocol::Direct
            && f.ext == "mp4"
            && f.vcodec.is_some()
            && f.acodec.is_some()
    });
    assert!(
        has_muxed_mp4,
        "Fixture real do Innertube deve conter formato muxed itag 18"
    );
}

struct BrowsePostFixtureHttp {
    body: Vec<u8>,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for BrowsePostFixtureHttp {
    async fn post(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, savor_domain::errors::ExtractError> {
        assert!(
            request.url.contains("/youtubei/v1/browse"),
            "Esperado POST para /youtubei/v1/browse, obtido: {}",
            request.url
        );
        Ok(ExtractorHttpResponse {
            status_code: 200,
            headers: Default::default(),
            body: self.body.clone(),
            final_url: request.url,
        })
    }
}

#[tokio::test]
async fn test_youtube_online_playlist_resolution_lockup_view_model() {
    let extractor = YouTubeExtractor::try_new().expect("Criar YouTubeExtractor");
    let payload = serde_json::json!({
        "metadata": {
            "playlistMetadataRenderer": {
                "title": "Blender Open Movies"
            }
        },
        "contents": {
            "twoColumnBrowseResultsRenderer": {
                "tabs": [{
                    "tabRenderer": {
                        "content": {
                            "sectionListRenderer": {
                                "contents": [{
                                    "itemSectionRenderer": {
                                        "contents": [
                                            {
                                                "lockupViewModel": {
                                                    "contentId": "jNQXAC9IVRw",
                                                    "metadata": {
                                                        "lockupMetadataViewModel": {
                                                            "title": { "content": "Me at the zoo" }
                                                        }
                                                    }
                                                }
                                            },
                                            {
                                                "lockupViewModel": {
                                                    "contentId": "EngW7tLk6R8",
                                                    "metadata": {
                                                        "lockupMetadataViewModel": {
                                                            "title": { "content": "Sample Video" }
                                                        }
                                                    }
                                                }
                                            }
                                        ]
                                    }
                                }]
                            }
                        }
                    }
                }]
            }
        }
    });
    let http = BrowsePostFixtureHttp {
        body: serde_json::to_vec(&payload).expect("Serializar browse"),
    };
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };
    let url = CanonicalUrl::parse(
        "https://www.youtube.com/playlist?list=PLBIGlZuGFTxFAwRb_VdHq_GFGrXxAYl3j",
    )
    .expect("URL playlist");

    let resource = extractor
        .resolve(ctx, url)
        .await
        .expect("Resolução online de playlist");

    assert_eq!(resource.kind, MediaKind::Playlist);
    assert_eq!(resource.title, "Blender Open Movies");
    assert_eq!(resource.children.len(), 2);
    assert_eq!(
        resource.children[0].identity.content_id.as_str(),
        "jNQXAC9IVRw"
    );
    assert_eq!(
        resource.children[1].identity.content_id.as_str(),
        "EngW7tLk6R8"
    );
}

struct PaginatedBrowseHttp {
    page1: Vec<u8>,
    page2: Vec<u8>,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for PaginatedBrowseHttp {
    async fn post(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, savor_domain::errors::ExtractError> {
        let req_str = String::from_utf8_lossy(request.body.as_deref().unwrap_or_default());
        let body = if req_str.contains("PAGE_2_TOKEN") {
            self.page2.clone()
        } else {
            self.page1.clone()
        };
        Ok(ExtractorHttpResponse {
            status_code: 200,
            headers: Default::default(),
            body,
            final_url: request.url,
        })
    }
}

#[tokio::test]
async fn test_youtube_playlist_continuation_pagination() {
    let extractor = YouTubeExtractor::try_new().expect("Criar YouTubeExtractor");
    let page1 = serde_json::json!({
        "metadata": { "playlistMetadataRenderer": { "title": "Big Playlist" } },
        "contents": {
            "items": [
                { "lockupViewModel": { "contentId": "jNQXAC9IVRw", "metadata": { "lockupMetadataViewModel": { "title": { "content": "Video 1" } } } } },
                { "continuationItemRenderer": { "continuationEndpoint": { "continuationCommand": { "token": "PAGE_2_TOKEN" } } } }
            ]
        }
    });
    let page2 = serde_json::json!({
        "onResponseReceivedActions": [{
            "appendContinuationItemsAction": {
                "continuationItems": [
                    { "lockupViewModel": { "contentId": "dQw4w9WgXcQ", "metadata": { "lockupMetadataViewModel": { "title": { "content": "Video 2" } } } } }
                ]
            }
        }]
    });
    let http = PaginatedBrowseHttp {
        page1: serde_json::to_vec(&page1).unwrap(),
        page2: serde_json::to_vec(&page2).unwrap(),
    };
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };
    let url =
        CanonicalUrl::parse("https://www.youtube.com/playlist?list=PLTESTCONTINUATION123").unwrap();
    let resource = extractor.resolve(ctx, url).await.unwrap();
    assert_eq!(resource.kind, MediaKind::Playlist);
    assert_eq!(resource.children.len(), 2);
    assert_eq!(
        resource.children[0].identity.content_id.as_str(),
        "jNQXAC9IVRw"
    );
    assert_eq!(
        resource.children[1].identity.content_id.as_str(),
        "dQw4w9WgXcQ"
    );
}

struct FailingSecondPageHttp {
    page1: Vec<u8>,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for FailingSecondPageHttp {
    async fn post(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, savor_domain::errors::ExtractError> {
        let req_str = String::from_utf8_lossy(request.body.as_deref().unwrap_or_default());
        let (status_code, body) = if req_str.contains("PAGE_2_TOKEN") {
            (500, Vec::new())
        } else {
            (200, self.page1.clone())
        };
        Ok(ExtractorHttpResponse {
            status_code,
            headers: Default::default(),
            body,
            final_url: request.url,
        })
    }
}

#[tokio::test]
async fn test_youtube_playlist_marks_incomplete_when_a_page_fails() {
    let extractor = YouTubeExtractor::try_new().expect("Criar YouTubeExtractor");
    let page1 = serde_json::json!({
        "metadata": { "playlistMetadataRenderer": { "title": "Big Playlist" } },
        "contents": {
            "items": [
                { "lockupViewModel": { "contentId": "jNQXAC9IVRw", "metadata": { "lockupMetadataViewModel": { "title": { "content": "Video 1" } } } } },
                { "continuationItemRenderer": { "continuationEndpoint": { "continuationCommand": { "token": "PAGE_2_TOKEN" } } } }
            ]
        }
    });
    let http = FailingSecondPageHttp {
        page1: serde_json::to_vec(&page1).unwrap(),
    };
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };
    let url =
        CanonicalUrl::parse("https://www.youtube.com/playlist?list=PLTESTCONTINUATION123").unwrap();
    let resource = extractor.resolve(ctx, url).await.unwrap();
    assert_eq!(resource.children.len(), 1);
    let reason = resource
        .extra_metadata
        .get(savor_extractors::youtube::PLAYLIST_INCOMPLETE_KEY)
        .and_then(|v| v.as_str())
        .expect("a playlist deve ser marcada como incompleta");
    assert!(reason.contains("página 2"), "{reason}");
}

#[tokio::test]
async fn test_youtube_complete_playlist_is_not_marked_incomplete() {
    let extractor = YouTubeExtractor::try_new().expect("Criar YouTubeExtractor");
    let page1 = serde_json::json!({
        "metadata": { "playlistMetadataRenderer": { "title": "Small Playlist" } },
        "contents": {
            "items": [
                { "lockupViewModel": { "contentId": "jNQXAC9IVRw", "metadata": { "lockupMetadataViewModel": { "title": { "content": "Video 1" } } } } }
            ]
        }
    });
    let http = FailingSecondPageHttp {
        page1: serde_json::to_vec(&page1).unwrap(),
    };
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };
    let url =
        CanonicalUrl::parse("https://www.youtube.com/playlist?list=PLTESTCONTINUATION123").unwrap();
    let resource = extractor.resolve(ctx, url).await.unwrap();
    assert_eq!(resource.children.len(), 1);
    assert!(resource
        .extra_metadata
        .get(savor_extractors::youtube::PLAYLIST_INCOMPLETE_KEY)
        .is_none());
}
