#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de integração offline do fluxo de planejamento e download do Facebook (S0172).

use std::fs;
use std::path::PathBuf;

use savor_core::execution::select_plan_for_resource;
use savor_core::format_selection::rank_videos;
use savor_core::traits::{Downloader, JobRepository, TransferContext};
use savor_domain::ids::RequestId;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::{DownloadPlan, PlannedArtifact};
use savor_domain::policies::{FormatPolicy, PostProcessingStep};
use savor_domain::urls::CanonicalUrl;
use savor_extractors::FacebookExtractor;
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
        .join("facebook")
        .join(filename);
    assert!(
        fixture_path.exists(),
        "Fixture {filename} não encontrada em {fixture_path:?}"
    );
    let content = fs::read_to_string(&fixture_path).expect("Ler fixture");
    serde_json::from_str(&content).expect("Parse JSON da fixture")
}

#[tokio::test]
async fn test_facebook_dash_1080p_merge_plan_and_transfer() {
    let extractor = FacebookExtractor::new();
    let json = load_fixture("video_dash_1080p.json");
    let canonical =
        CanonicalUrl::parse("https://www.facebook.com/cnn/videos/10155529876156509/").unwrap();

    let resource = extractor
        .parse_fixture_envelope(&json, &canonical)
        .expect("Parsing fixture real 1080p");

    assert_eq!(resource.kind, MediaKind::Video);
    let (selected, steps) = select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true)
        .expect("Plano BestQuality");
    assert_eq!(steps, vec![PostProcessingStep::MergeVideoAudio]);
    assert_eq!(selected.len(), 2);
    assert_eq!(
        selected[0].resolution.map(|r| (r.width, r.height)),
        Some((1080, 1080))
    );
    assert_eq!(selected[1].media_kind, MediaKind::Audio);

    let mut plan_builder = DownloadPlan::builder(RequestId::new(), resource.identity.clone());
    plan_builder
        .effective_format_policy(FormatPolicy::BestQuality)
        .selected_formats(selected.clone())
        .add_post_processing_step(PostProcessingStep::MergeVideoAudio);
    let plan = plan_builder.build().expect("Plano válido");

    let temp_dir = TestTempDir::new().expect("Temp dir");
    let downloader = FakeDownloader;
    for (idx, fmt) in plan.selected_formats.iter().enumerate() {
        let art = PlannedArtifact::new(
            plan.id,
            fmt.url.clone().unwrap(),
            fmt.clone(),
            format!("fb_stream_{idx}.{}", fmt.ext),
        );
        let report = downloader
            .transfer(TransferContext::new(temp_dir.path(), temp_dir.path()), art)
            .await
            .expect("Transferência fake");
        assert_eq!(report.bytes_transferred, 1024);
    }
}

#[tokio::test]
async fn test_facebook_progressive_sd_plan_and_worst_policy() {
    let extractor = FacebookExtractor::new();
    let json = load_fixture("video_progressive_sd.json");
    let canonical =
        CanonicalUrl::parse("https://www.facebook.com/video.php?v=274175099429670").unwrap();

    let resource = extractor
        .parse_fixture_envelope(&json, &canonical)
        .expect("Parsing fixture real progressivo");

    let ranked = rank_videos(&resource.formats, &[]);
    assert!(!ranked.is_empty());

    let (selected, steps) = select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true)
        .expect("Plano BestQuality progressivo");
    assert!(steps.is_empty());
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].protocol, Protocol::Direct);
    assert_eq!(selected[0].format_id, "sd");

    let (worst, worst_steps) = select_plan_for_resource(
        &resource,
        &FormatPolicy::CustomSelector("worst".to_string()),
        true,
    )
    .expect("Plano Worst");
    assert!(worst_steps.is_empty());
    assert_eq!(worst[0].format_id, "sd");
}

#[tokio::test]
async fn test_facebook_reel_dash_plan() {
    let extractor = FacebookExtractor::new();
    let json = load_fixture("reel_dash.json");
    let canonical = CanonicalUrl::parse("https://www.facebook.com/reel/1195289147628387").unwrap();

    let resource = extractor
        .parse_fixture_envelope(&json, &canonical)
        .expect("Parsing fixture real Reel");

    let (selected, steps) =
        select_plan_for_resource(&resource, &FormatPolicy::BestQuality, true).expect("Plano Reel");
    assert_eq!(steps, vec![PostProcessingStep::MergeVideoAudio]);
    assert_eq!(
        selected[0].resolution.map(|r| (r.width, r.height)),
        Some((480, 848))
    );
}

#[tokio::test]
async fn test_facebook_multi_video_gallery_expansion_and_jobs() {
    // Fixture sintética (ver seção 5.7): valida expansão de post multi-vídeo em jobs filhos
    let extractor = FacebookExtractor::new();
    let json = load_fixture("synthetic_multi_video_post.json");
    let canonical =
        CanonicalUrl::parse("https://www.facebook.com/metaopensource/posts/777888999000111")
            .unwrap();

    let resource = extractor
        .parse_fixture_envelope(&json, &canonical)
        .expect("Parsing multi-vídeo");
    assert_eq!(resource.kind, MediaKind::Gallery);
    assert_eq!(resource.children.len(), 2);

    let fake_storage = FakeJobRepository::default();
    let request_id = RequestId::new();
    for (i, child) in resource.children.iter().enumerate() {
        let (selected, _) =
            select_plan_for_resource(child, &FormatPolicy::BestQuality, true).expect("Plano filho");
        let mut child_plan_builder = DownloadPlan::builder(request_id, child.identity.clone());
        child_plan_builder
            .output_template(format!("%(title)s_clip_{:02}.%(ext)s", i + 1))
            .selected_formats(selected);
        let child_plan = child_plan_builder.build().expect("Plano filho válido");
        fake_storage
            .create_plan(&child_plan)
            .await
            .expect("Persistir plano filho");
    }
}
