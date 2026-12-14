//! Testes de integração e validação de invariantes para DownloadRequest e DownloadPlan.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use savor_domain::{
    CanonicalUrl, ConcurrencyPolicy, ContentId, DownloadPlan, DownloadRequest, ExtractorId,
    FormatPolicy, MediaFormat, MediaKind, PlatformId, PostProcessingStep, Protocol, RequestId,
    RequestSource, ResourceIdentity, RetryPolicy,
};

#[test]
fn test_download_request_full_workflow() {
    let mut builder = DownloadRequest::builder();
    let req = builder
        .url_str("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        .expect("URL válida")
        .output_dir("/var/downloads")
        .output_template("%(title)s [%(id)s].%(ext)s")
        .format_policy(FormatPolicy::VideoAndAudio)
        .retry_policy(RetryPolicy {
            max_retries: 5,
            initial_backoff_ms: 500,
            max_backoff_ms: 10000,
            backoff_multiplier: 1.5,
            retry_on_network_errors: true,
        })
        .concurrency_policy(ConcurrencyPolicy {
            max_parallel_downloads: 2,
            max_fragment_threads: 8,
            download_rate_limit_bytes_per_sec: Some(1024 * 1024),
        })
        .auth_profile("yt_premium_cookies")
        .request_source(RequestSource::DaemonApi)
        .extra_options(serde_json::json!({ "subtitles": ["pt-BR", "en"] }))
        .build()
        .expect("DownloadRequest válido deve ser construído");

    assert_eq!(req.schema_version, 1);
    assert_eq!(req.urls.len(), 1);
    assert_eq!(
        req.urls[0].as_str(),
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
    );
    assert_eq!(req.output_dir.as_deref(), Some("/var/downloads"));
    assert_eq!(
        req.output_template.as_deref(),
        Some("%(title)s [%(id)s].%(ext)s")
    );
    assert_eq!(req.format_policy, FormatPolicy::VideoAndAudio);
    assert_eq!(req.retry_policy.max_retries, 5);
    assert_eq!(req.concurrency_policy.max_fragment_threads, 8);
    assert_eq!(req.auth_profile.as_deref(), Some("yt_premium_cookies"));
    assert_eq!(req.request_source, RequestSource::DaemonApi);
}

#[test]
fn test_download_plan_full_workflow() {
    let req_id = RequestId::new();
    let identity = ResourceIdentity::new(
        PlatformId::parse("youtube").expect("PlatformId válido"),
        ExtractorId::parse("youtube").expect("ExtractorId válido"),
        ContentId::parse("dQw4w9WgXcQ").expect("ContentId válido"),
    );

    let format_video = MediaFormat::new("137", "mp4", MediaKind::Video, Protocol::Direct);
    let format_audio = MediaFormat::new("140", "m4a", MediaKind::Audio, Protocol::Direct);

    let plan = DownloadPlan::builder(req_id, identity.clone())
        .effective_format_policy(FormatPolicy::VideoAndAudio)
        .selected_formats(vec![format_video, format_audio])
        .output_dir("/var/downloads")
        .output_template("%(title)s.%(ext)s")
        .add_post_processing_step(PostProcessingStep::MergeVideoAudio)
        .add_post_processing_step(PostProcessingStep::EmbedSubtitles)
        .add_post_processing_step(PostProcessingStep::WriteMetadataJson)
        .build()
        .expect("DownloadPlan válido deve ser construído");

    assert_eq!(plan.schema_version, 1);
    assert_eq!(plan.request_id, req_id);
    assert_eq!(plan.resource_identity, identity);
    assert_eq!(plan.effective_format_policy, FormatPolicy::VideoAndAudio);
    assert_eq!(plan.selected_formats.len(), 2);
    assert_eq!(plan.output_dir, "/var/downloads");
    assert_eq!(plan.output_template, "%(title)s.%(ext)s");
    assert_eq!(
        plan.post_processing_steps,
        vec![
            PostProcessingStep::MergeVideoAudio,
            PostProcessingStep::EmbedSubtitles,
            PostProcessingStep::WriteMetadataJson,
        ]
    );
}

#[test]
fn test_download_request_and_plan_serde_stability() {
    let url = CanonicalUrl::parse("https://vimeo.com/123456").expect("URL válida");
    let request = DownloadRequest::builder()
        .url(url)
        .output_dir("/tmp/test")
        .build()
        .expect("Request válido");

    let req_json = serde_json::to_string_pretty(&request).expect("JSON serializável");
    let req_de: DownloadRequest = serde_json::from_str(&req_json).expect("JSON deserializável");
    assert_eq!(request, req_de);

    let identity = ResourceIdentity::new(
        PlatformId::parse("vimeo").expect("PlatformId válido"),
        ExtractorId::parse("vimeo").expect("ExtractorId válido"),
        ContentId::parse("123456").expect("ContentId válido"),
    );
    let format = MediaFormat::new("hls-1080p", "mp4", MediaKind::Video, Protocol::Hls);

    let plan = DownloadPlan::builder(request.id, identity)
        .add_selected_format(format)
        .build()
        .expect("Plan válido");

    let plan_json = serde_json::to_string_pretty(&plan).expect("JSON serializável");
    let plan_de: DownloadPlan = serde_json::from_str(&plan_json).expect("JSON deserializável");
    assert_eq!(plan, plan_de);
}
