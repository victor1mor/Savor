#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de integração do fluxo de download e recursos avançados do Instagram (S0160).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use savor_core::format_selection::{rank_images, rank_videos};
use savor_core::traits::{
    Downloader, ExtractContext, Extractor, JobRepository, RefreshRequest, TransferContext,
};
use savor_domain::errors::{ErrorCategory, ExtractError};
use savor_domain::ids::RequestId;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::{DownloadPlan, PlannedArtifact};
use savor_domain::policies::{FormatPolicy, PostProcessingStep};
use savor_domain::urls::{CanonicalUrl, MediaUrl};
use savor_extractor_sdk::{ExtractorHttpClient, ExtractorHttpRequest, ExtractorHttpResponse};
use savor_extractors::InstagramExtractor;
use savor_testkit::fakes::{FakeDownloader, FakeJobRepository};
use savor_testkit::temp_dir::TestTempDir;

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

fn load_instagram_fixture(filename: &str) -> serde_json::Value {
    let fixture_path = get_workspace_root()
        .join("fixtures")
        .join("extractors")
        .join("instagram")
        .join(filename);
    assert!(
        fixture_path.exists(),
        "Fixture {filename} não encontrada em {fixture_path:?}"
    );
    let content = fs::read_to_string(&fixture_path).expect("Ler fixture");
    serde_json::from_str(&content).expect("Parse JSON da fixture")
}

#[tokio::test]
async fn test_instagram_single_image_download_flow() {
    let extractor = InstagramExtractor::new();
    let json = load_instagram_fixture("post_single_image.json");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").expect("URL canônica");

    let resource = extractor
        .parse_media_info_response(&json, &canonical)
        .expect("Parsing de foto única");

    assert_eq!(resource.identity.platform_id.as_str(), "instagram");
    assert_eq!(resource.identity.extractor_id.as_str(), "instagram");
    assert_eq!(resource.identity.content_id.as_str(), "mf0PAYtPrg");
    assert_eq!(resource.kind, MediaKind::Image);
    assert!(!resource.formats.is_empty(), "Formatos devem existir");

    let best_image = rank_images(&resource.formats)
        .into_iter()
        .next()
        .expect("Melhor formato de imagem");

    assert_eq!(best_image.format_id, "image-640x640");
    assert_eq!(best_image.ext, "jpg");
    assert_eq!(best_image.protocol, Protocol::Direct);
    let res = best_image.resolution.expect("Resolução");
    assert_eq!(res.width, 640);
    assert_eq!(res.height, 640);

    let request_id = RequestId::new();
    let mut plan_builder = DownloadPlan::builder(request_id, resource.identity.clone());
    plan_builder
        .effective_format_policy(FormatPolicy::BestQuality)
        .output_template("%(title)s [%(id)s].%(ext)s".to_string())
        .add_selected_format(best_image.clone());

    let plan = plan_builder.build().expect("Plano de download válido");
    assert_eq!(plan.selected_formats.len(), 1);

    let temp_dir = TestTempDir::new().expect("Temp dir");
    let downloader = FakeDownloader;

    let art = PlannedArtifact::new(
        plan.id,
        best_image.url.clone().unwrap(),
        best_image.clone(),
        "mf0PAYtPrg_640x640.jpg",
    );

    let transfer_ctx = TransferContext::new(temp_dir.path(), temp_dir.path());
    let report = downloader
        .transfer(transfer_ctx, art.clone())
        .await
        .expect("Download da imagem");

    assert_eq!(report.bytes_transferred, 1024);
    assert_eq!(report.artifact_id, art.id);
    assert!(!resource.thumbnails.is_empty());
    assert_eq!(resource.thumbnails[0].id.as_deref(), Some("display_url"));
    assert!(!resource.drm.is_protected);
}

#[tokio::test]
async fn test_instagram_video_and_reel_download_flow() {
    let extractor = InstagramExtractor::new();
    let json = load_instagram_fixture("reel_video.json");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/reel/DgLBIFYxY4O/").expect("URL Reel");

    let resource = extractor
        .parse_media_info_response(&json, &canonical)
        .expect("Parsing de Reel de vídeo");

    assert_eq!(resource.identity.platform_id.as_str(), "instagram");
    assert_eq!(resource.identity.content_id.as_str(), "DgLBIFYxY4O");
    assert_eq!(resource.kind, MediaKind::Video);
    assert!(!resource.formats.is_empty());

    let (selected, steps) = savor_core::execution::select_plan_for_resource(
        &resource,
        &FormatPolicy::BestQuality,
        true,
    )
    .expect("select_plan_for_resource deve selecionar vídeo + áudio");
    assert_eq!(selected.len(), 2);
    assert_eq!(steps, vec![PostProcessingStep::MergeVideoAudio]);

    let best_video = selected[0].clone();
    assert_eq!(best_video.media_kind, MediaKind::Video);
    assert_eq!(best_video.ext, "mp4");
    assert_eq!(best_video.protocol, Protocol::Direct);
    let res = best_video.resolution.expect("Resolução vertical");
    assert_eq!(res.width, 720);
    assert_eq!(res.height, 1280);

    let best_audio = selected[1].clone();
    assert_eq!(best_audio.media_kind, MediaKind::Audio);
    assert_eq!(best_audio.ext, "m4a");

    let request_id = RequestId::new();
    let mut plan_builder = DownloadPlan::builder(request_id, resource.identity.clone());
    plan_builder
        .effective_format_policy(FormatPolicy::BestQuality)
        .selected_formats(selected)
        .add_post_processing_step(PostProcessingStep::MergeVideoAudio);

    let plan = plan_builder.build().expect("Plano de vídeo válido");
    assert_eq!(plan.selected_formats.len(), 2);

    let temp_dir = TestTempDir::new().expect("Temp dir");
    let downloader = FakeDownloader;

    let art = PlannedArtifact::new(
        plan.id,
        best_video.url.clone().unwrap(),
        best_video,
        "DgLBIFYxY4O_reel.mp4",
    );

    let transfer_ctx = TransferContext::new(temp_dir.path(), temp_dir.path());
    let report = downloader
        .transfer(transfer_ctx, art.clone())
        .await
        .expect("Download do reel de vídeo");

    assert_eq!(report.bytes_transferred, 1024);
    assert_eq!(report.artifact_id, art.id);
}

#[tokio::test]
async fn test_instagram_carousel_sidecar_gallery_download_flow() {
    let extractor = InstagramExtractor::new();
    let json = load_instagram_fixture("post_carousel_sidecar.json");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/p/BQ0eAlwhDrw/").expect("URL Carrossel");

    let resource = extractor
        .parse_media_info_response(&json, &canonical)
        .expect("Parsing de carrossel");

    assert_eq!(resource.kind, MediaKind::Gallery);
    assert_eq!(resource.identity.content_id.as_str(), "BQ0eAlwhDrw");
    assert_eq!(resource.children.len(), 3);

    let fake_storage = FakeJobRepository::default();
    let temp_dir = TestTempDir::new().expect("Temp dir");
    let downloader = FakeDownloader;

    for (idx, child) in resource.children.iter().enumerate() {
        let request_id = RequestId::new();
        let best_fmt = if child.kind == MediaKind::Video {
            rank_videos(&child.formats, &[])
                .into_iter()
                .next()
                .cloned()
                .expect("Melhor vídeo do carrossel")
        } else {
            rank_images(&child.formats)
                .into_iter()
                .next()
                .cloned()
                .expect("Melhor foto do carrossel")
        };

        let mut plan_builder = DownloadPlan::builder(request_id, child.identity.clone());
        plan_builder
            .output_template(format!("carousel_%(autonumber)02d_{}.%(ext)s", idx + 1))
            .add_selected_format(best_fmt.clone());

        let plan = plan_builder.build().expect("Plano filho válido");
        fake_storage
            .create_plan(&plan)
            .await
            .expect("Criar plano filho no repositório");

        let art = PlannedArtifact::new(
            plan.id,
            best_fmt.url.clone().unwrap(),
            best_fmt,
            format!("carousel_item_{}.dat", idx + 1),
        );
        let transfer_ctx = TransferContext::new(temp_dir.path(), temp_dir.path());
        let report = downloader
            .transfer(transfer_ctx, art)
            .await
            .expect("Download de lâmina do carrossel");
        assert!(report.bytes_transferred > 0);
    }

    let jobs = fake_storage.jobs.lock().unwrap();
    assert_eq!(jobs.len(), 3);
}

#[tokio::test]
async fn test_instagram_stories_user_playlist_expansion_and_jobs() {
    let extractor = InstagramExtractor::new();
    let json = load_instagram_fixture("stories_user.json");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/stories/sampleuser/").expect("URL Stories");

    let resource = extractor
        .parse_stories_response(&json, &canonical)
        .expect("Parsing de stories de usuário");

    assert_eq!(resource.kind, MediaKind::Playlist);
    assert_eq!(resource.identity.content_id.as_str(), "sampleuser");
    assert_eq!(resource.children.len(), 2);

    let fake_storage = FakeJobRepository::default();

    for (idx, story_child) in resource.children.iter().enumerate() {
        let request_id = RequestId::new();
        let selected_format = if story_child.kind == MediaKind::Video {
            rank_videos(&story_child.formats, &[])
                .into_iter()
                .next()
                .cloned()
                .expect("Melhor vídeo do story")
        } else {
            rank_images(&story_child.formats)
                .into_iter()
                .next()
                .cloned()
                .expect("Melhor foto do story")
        };

        let mut plan_builder = DownloadPlan::builder(request_id, story_child.identity.clone());
        plan_builder
            .output_template(format!(
                "stories_sampleuser_%(autonumber)02d_{}.%(ext)s",
                idx + 1
            ))
            .add_selected_format(selected_format);

        let plan = plan_builder.build().expect("Plano de story válido");
        fake_storage
            .create_plan(&plan)
            .await
            .expect("Persistir plano de story");
    }

    let jobs = fake_storage.jobs.lock().unwrap();
    assert_eq!(jobs.len(), 2);
}

#[tokio::test]
async fn test_instagram_profile_timeline_expansion_and_jobs() {
    let extractor = InstagramExtractor::new();
    let json = load_instagram_fixture("profile_feed.json");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/natgeo/").expect("URL Perfil NatGeo");

    let resource = extractor
        .parse_profile_response(&json, &canonical)
        .expect("Parsing de perfil e timeline");

    assert_eq!(resource.kind, MediaKind::Playlist);
    assert_eq!(resource.identity.content_id.as_str(), "natgeo");
    assert_eq!(resource.children.len(), 2);

    let fake_storage = FakeJobRepository::default();

    for (idx, post_child) in resource.children.iter().enumerate() {
        let request_id = RequestId::new();
        let fmt = if post_child.kind == MediaKind::Video {
            rank_videos(&post_child.formats, &[])
                .into_iter()
                .next()
                .cloned()
                .expect("Vídeo do post")
        } else {
            rank_images(&post_child.formats)
                .into_iter()
                .next()
                .cloned()
                .expect("Foto do post")
        };

        let mut plan_builder = DownloadPlan::builder(request_id, post_child.identity.clone());
        plan_builder
            .output_template(format!(
                "natgeo_timeline_%(autonumber)03d_{}.%(ext)s",
                idx + 1
            ))
            .add_selected_format(fmt);

        let plan = plan_builder.build().expect("Plano de post de timeline");
        fake_storage
            .create_plan(&plan)
            .await
            .expect("Criar job para item da timeline");
    }

    let jobs = fake_storage.jobs.lock().unwrap();
    assert_eq!(jobs.len(), 2);
}

struct MockRefreshHttp {
    post_body: Mutex<Vec<u8>>,
}

#[async_trait::async_trait]
impl ExtractorHttpClient for MockRefreshHttp {
    async fn get(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        Ok(ExtractorHttpResponse {
            status_code: 200,
            headers: BTreeMap::new(),
            body: b"<html></html>".to_vec(),
            final_url: request.url,
        })
    }

    async fn post(
        &self,
        request: ExtractorHttpRequest,
    ) -> Result<ExtractorHttpResponse, ExtractError> {
        Ok(ExtractorHttpResponse {
            status_code: 200,
            headers: BTreeMap::new(),
            body: self.post_body.lock().unwrap().clone(),
            final_url: request.url,
        })
    }
}

#[tokio::test]
async fn test_instagram_expired_cdn_url_refresh_during_transfer() {
    let extractor = InstagramExtractor::try_new().unwrap();
    let fixture_bytes = fs::read(
        get_workspace_root()
            .join("fixtures")
            .join("extractors")
            .join("instagram")
            .join("post_single_image.json"),
    )
    .unwrap();
    let http = MockRefreshHttp {
        post_body: Mutex::new(fixture_bytes),
    };
    let ctx = ExtractContext {
        http: &http,
        ..ExtractContext::default()
    };
    let cid = savor_domain::identifiers::ContentId::parse("mf0PAYtPrg").unwrap();
    let identity = savor_domain::resource::ResourceIdentity::new(
        savor_domain::identifiers::PlatformId::parse("instagram").unwrap(),
        savor_domain::identifiers::ExtractorId::parse("instagram").unwrap(),
        cid,
    );

    let expired_url =
        MediaUrl::parse("https://scontent.cdninstagram.com/v/t51.2885-15/expired.jpg").unwrap();

    let refresh_req = RefreshRequest::new(identity, expired_url, "image-640x640");
    let refreshed = extractor
        .refresh_media_url(ctx, refresh_req)
        .await
        .expect("URL de CDN renovada com sucesso");

    assert!(refreshed
        .media_url
        .as_str()
        .contains("618230168_18549463000013390_7141990324438805164_n.jpg"));
    assert_eq!(
        refreshed.headers.get("Referer").map(|s| s.as_str()),
        Some("https://www.instagram.com/")
    );
    assert!(refreshed.headers.contains_key("User-Agent"));
}

#[test]
fn test_instagram_sidecars_and_captions_metadata() {
    let extractor = InstagramExtractor::new();
    let json = load_instagram_fixture("post_single_image.json");
    let canonical =
        CanonicalUrl::parse("https://www.instagram.com/p/mf0PAYtPrg/").expect("URL canônica");

    let resource = extractor
        .parse_media_info_response(&json, &canonical)
        .expect("Parsing de post com legenda");

    assert!(resource.title.contains("Back on ISS, life is good."));
    assert_eq!(resource.thumbnails.len(), 1);
    let thumb = &resource.thumbnails[0];
    assert!(thumb
        .url
        .as_str()
        .contains("618230168_18549463000013390_7141990324438805164_n.jpg"));
    let thumb_res = thumb.resolution.as_ref().expect("Resolução de thumbnail");
    assert_eq!(thumb_res.width, 640);
    assert_eq!(thumb_res.height, 640);
}

#[tokio::test]
async fn test_resolve_resource_routes_instagram_and_keeps_other_sites_unavailable() {
    let cfg = savor_config::Config::default();

    // Outro site não ligado continua retornando ONLINE_EXTRACTOR_UNAVAILABLE
    let other_url = CanonicalUrl::parse("https://www.dailymotion.com/video/x8savor").unwrap();
    let other_err = savor_core::resolve_resource(&other_url, &cfg)
        .await
        .expect_err("Site não ligado deve falhar");
    assert_eq!(other_err.code.as_str(), "ONLINE_EXTRACTOR_UNAVAILABLE");

    // Story do Instagram é roteado para o InstagramExtractor e recusa com erro de login (sem rede)
    let ig_story = CanonicalUrl::parse("https://www.instagram.com/stories/instagram/").unwrap();
    let ig_err = savor_core::resolve_resource(&ig_story, &cfg)
        .await
        .expect_err("Story sem login deve falhar");
    assert_eq!(ig_err.category, ErrorCategory::Auth);
}
