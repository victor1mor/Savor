#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de integração do fluxo de download do X/Twitter (S0168).

use std::fs;
use std::path::PathBuf;

use savor_core::format_selection::{rank_images, rank_videos};
use savor_core::traits::{Downloader, JobRepository, TransferContext};
use savor_domain::ids::RequestId;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::{DownloadPlan, PlannedArtifact};
use savor_domain::policies::FormatPolicy;
use savor_domain::urls::CanonicalUrl;
use savor_extractors::XTwitterExtractor;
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

fn load_fixture(filename: &str) -> serde_json::Value {
    let fixture_path = get_workspace_root()
        .join("fixtures")
        .join("extractors")
        .join("x-twitter")
        .join(filename);
    assert!(
        fixture_path.exists(),
        "Fixture {filename} não encontrada em {fixture_path:?}"
    );
    let content = fs::read_to_string(&fixture_path).expect("Ler fixture");
    serde_json::from_str(&content).expect("Parse JSON da fixture")
}

#[tokio::test]
async fn test_x_twitter_standard_video_download_flow_best_quality() {
    let extractor = XTwitterExtractor::new();
    let json = load_fixture("tweet_video_single.json");
    let canonical =
        CanonicalUrl::parse("https://x.com/historyinmemes/status/1790637656616943991").unwrap();

    let resource = extractor
        .parse_syndication_tweet_response(&json, &canonical)
        .expect("Parsing de vídeo");

    assert_eq!(resource.kind, MediaKind::Video);
    let best_video = rank_videos(&resource.formats, &[])
        .into_iter()
        .next()
        .expect("Melhor formato de vídeo");

    assert_eq!(best_video.format_id, "video-best-720p");
    assert_eq!(best_video.ext, "mp4");
    assert_eq!(best_video.protocol, Protocol::Direct);
    assert_eq!(
        best_video.resolution.map(|r| (r.width, r.height)),
        Some((728, 720))
    );
    assert_eq!(best_video.acodec.as_deref(), Some("aac"));

    let request_id = RequestId::new();
    let mut plan_builder = DownloadPlan::builder(request_id, resource.identity.clone());
    plan_builder
        .effective_format_policy(FormatPolicy::BestQuality)
        .output_template("%(title)s [%(id)s].%(ext)s".to_string())
        .add_selected_format(best_video.clone());

    let plan = plan_builder.build().expect("Plano válido");
    let temp_dir = TestTempDir::new().expect("Temp dir");
    let downloader = FakeDownloader;
    let art = PlannedArtifact::new(
        plan.id,
        best_video.url.clone().unwrap(),
        best_video.clone(),
        "1790637656616943991_720p.mp4",
    );

    let report = downloader
        .transfer(
            TransferContext::new(temp_dir.path(), temp_dir.path()),
            art.clone(),
        )
        .await
        .expect("Download do vídeo");
    assert_eq!(report.bytes_transferred, 1024);
    assert_eq!(report.artifact_id, art.id);
}

#[tokio::test]
async fn test_x_twitter_image_download_flow_orig_resolution() {
    let extractor = XTwitterExtractor::new();
    let json = load_fixture("tweet_image_single.json");
    let canonical =
        CanonicalUrl::parse("https://x.com/NASAWebb/status/1546621080298835970").unwrap();

    let resource = extractor
        .parse_syndication_tweet_response(&json, &canonical)
        .expect("Parsing de foto única");

    let best_image = rank_images(&resource.formats)
        .into_iter()
        .next()
        .expect("Melhor formato de imagem");

    assert_eq!(best_image.ext, "jpg");
    assert!(best_image
        .url
        .as_ref()
        .unwrap()
        .as_str()
        .contains("name=orig"));
    assert_eq!(
        best_image.resolution.map(|r| (r.width, r.height)),
        Some((1386, 1415))
    );

    let request_id = RequestId::new();
    let mut plan_builder = DownloadPlan::builder(request_id, resource.identity.clone());
    plan_builder
        .effective_format_policy(FormatPolicy::BestQuality)
        .add_selected_format(best_image.clone());
    let plan = plan_builder.build().expect("Plano válido");

    let temp_dir = TestTempDir::new().expect("Temp dir");
    let downloader = FakeDownloader;
    let art = PlannedArtifact::new(
        plan.id,
        best_image.url.clone().unwrap(),
        best_image.clone(),
        "1546621080298835970_orig.jpg",
    );

    let report = downloader
        .transfer(TransferContext::new(temp_dir.path(), temp_dir.path()), art)
        .await
        .expect("Download da imagem");
    assert_eq!(report.bytes_transferred, 1024);
}

#[tokio::test]
async fn test_x_twitter_gallery_multi_image_expansion_and_jobs() {
    let extractor = XTwitterExtractor::new();
    let json = load_fixture("tweet_gallery_multi_image.json");
    let canonical = CanonicalUrl::parse("https://x.com/SpaceX/status/1845977050592723312").unwrap();

    let resource = extractor
        .parse_syndication_tweet_response(&json, &canonical)
        .expect("Parsing de galeria");

    assert_eq!(resource.kind, MediaKind::Gallery);
    assert_eq!(resource.children.len(), 2);

    let fake_storage = FakeJobRepository::default();
    let request_id = RequestId::new();

    for (i, child) in resource.children.iter().enumerate() {
        let child_fmt = rank_images(&child.formats)
            .into_iter()
            .next()
            .cloned()
            .expect("Formato de imagem filha");

        let mut child_plan_builder = DownloadPlan::builder(request_id, child.identity.clone());
        child_plan_builder
            .output_template(format!("%(title)s_foto_{:02}.%(ext)s", i + 1))
            .add_selected_format(child_fmt);

        let child_plan = child_plan_builder.build().expect("Plano filho válido");
        fake_storage
            .create_plan(&child_plan)
            .await
            .expect("Persistir plano filho");
    }
}

#[tokio::test]
async fn test_x_twitter_gif_animated_download_flow() {
    let extractor = XTwitterExtractor::new();
    let json = load_fixture("tweet_gif.json");
    let canonical =
        CanonicalUrl::parse("https://x.com/savor_dev/status/1789444444444444444").unwrap();

    let resource = extractor
        .parse_syndication_tweet_response(&json, &canonical)
        .expect("Parsing de GIF");

    assert_eq!(resource.kind, MediaKind::Video);
    let gif_fmt = &resource.formats[0];
    assert_eq!(gif_fmt.format_id, "gif-mp4");
    assert_eq!(gif_fmt.ext, "mp4");
    assert!(gif_fmt.acodec.is_none(), "GIF sem trilha de áudio");

    let request_id = RequestId::new();
    let mut plan_builder = DownloadPlan::builder(request_id, resource.identity.clone());
    plan_builder.add_selected_format(gif_fmt.clone());
    let plan = plan_builder.build().expect("Plano de GIF válido");

    let temp_dir = TestTempDir::new().expect("Temp dir");
    let downloader = FakeDownloader;
    let art = PlannedArtifact::new(
        plan.id,
        gif_fmt.url.clone().unwrap(),
        gif_fmt.clone(),
        "1789444444444444444_animation.mp4",
    );

    let report = downloader
        .transfer(TransferContext::new(temp_dir.path(), temp_dir.path()), art)
        .await
        .expect("Download do GIF");
    assert_eq!(report.bytes_transferred, 1024);
}
