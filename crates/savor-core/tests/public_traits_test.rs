#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::default_constructed_unit_structs
)]

use std::path::PathBuf;
use std::time::Duration;

use savor_core::traits::{
    Downloader, ExtractContext, Extractor, JavaScriptRuntime, JobRepository, JsRequest,
    MediaBackend, MediaOperation, RefreshRequest, TransferContext,
};
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::ids::{PlanId, RequestId, WorkerId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::{DownloadPlan, PlannedArtifact};
use savor_domain::resource::ResourceIdentity;
use savor_domain::urls::{CanonicalUrl, MediaUrl};
use savor_testkit::{
    FakeDownloader, FakeExtractor, FakeJavaScriptRuntime, FakeJobRepository, FakeMediaBackend,
};

#[tokio::test]
async fn test_extractor_trait_with_fake_adapter() {
    let extractor: Box<dyn Extractor> = Box::new(FakeExtractor::new("yt", "youtube.com"));

    assert_eq!(extractor.descriptor().version, "1.0.0");

    let url = CanonicalUrl::parse("https://youtube.com/watch?v=dQw4w9WgXcQ").unwrap();
    let score = extractor.matches(&url);
    assert!(score.is_match());

    let ctx = ExtractContext::default();
    let resolved = extractor.resolve(ctx.clone(), url.clone()).await.unwrap();
    assert_eq!(resolved.title, "Test Title");

    let refresh_req = RefreshRequest::new(
        resolved.identity.clone(),
        MediaUrl::parse("https://stream.youtube.com/video.mp4").unwrap(),
        "137",
    );
    let refreshed = extractor.refresh_media_url(ctx, refresh_req).await.unwrap();
    assert_eq!(
        refreshed.media_url.as_str(),
        "https://stream.youtube.com/video.mp4"
    );
}

#[tokio::test]
async fn test_downloader_trait_with_fake_adapter() {
    let downloader: Box<dyn Downloader> = Box::new(FakeDownloader::default());

    assert!(downloader.supports(Protocol::Direct));
    assert!(downloader.supports(Protocol::Hls));

    let ctx = TransferContext::new("/tmp/staging", "/media/downloads");
    let plan_id = PlanId::new();
    let media_url = MediaUrl::parse("https://example.com/video.mp4").unwrap();
    let format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let artifact = PlannedArtifact::new(plan_id, media_url, format, "video.mp4");

    let report = downloader.transfer(ctx, artifact).await.unwrap();
    assert_eq!(report.bytes_transferred, 1024);
    assert_eq!(report.checksum_blake3.as_deref(), Some("fake_blake3_hash"));
}

#[tokio::test]
async fn test_media_backend_trait_with_fake_adapter() {
    let backend: Box<dyn MediaBackend> = Box::new(FakeMediaBackend::default());

    let probe = backend
        .probe(&PathBuf::from("/tmp/test.mp4"))
        .await
        .unwrap();
    assert_eq!(probe.format_name, "mp4");
    assert!(probe.has_video);
    assert!(probe.has_audio);

    let op = MediaOperation::MergeVideoAudio {
        video_path: PathBuf::from("/tmp/video.mp4"),
        audio_path: PathBuf::from("/tmp/audio.m4a"),
        output_path: PathBuf::from("/tmp/merged.mp4"),
    };
    let output = backend.execute(op).await.unwrap();
    assert_eq!(output.output_path, PathBuf::from("/tmp/merged.mp4"));
}

#[tokio::test]
async fn test_job_repository_trait_with_fake_adapter() {
    let repo: Box<dyn JobRepository> = Box::new(FakeJobRepository::default());

    let req_id = RequestId::new();
    let identity = ResourceIdentity::new(
        PlatformId::parse("youtube").unwrap(),
        ExtractorId::parse("yt").unwrap(),
        ContentId::parse("abc").unwrap(),
    );
    let format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req_id, identity)
        .add_selected_format(format)
        .build()
        .unwrap();

    repo.create_plan(&plan).await.unwrap();

    let worker = WorkerId::new();
    let leased_job = repo
        .lease_next(worker, Duration::from_secs(60))
        .await
        .unwrap();
    assert!(leased_job.is_some());
    assert_eq!(leased_job.unwrap().plan_id, plan.id);
}

#[tokio::test]
async fn test_javascript_runtime_trait_with_fake_adapter() {
    let js_runtime: Box<dyn JavaScriptRuntime> = Box::new(FakeJavaScriptRuntime::default());

    let req = JsRequest::eval("console.log('hello savor');");
    let val = js_runtime.evaluate(req).await.unwrap();
    assert_eq!(val.as_value()["status"], "ok");
    assert_eq!(val.as_value()["eval_script_len"], 27);
}
