#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use savor_domain::{
    Bitrate, ByteCount, CanonicalUrl, Chapter, CollectionInfo, ContentId, CreatorInfo, DrmInfo,
    ExtractorId, FrameRate, MediaFormat, MediaKind, MediaUrl, PlatformId, Protocol, Resolution,
    ResolvedResource, ResourceAvailability, ResourceIdentity, Subtitle, Thumbnail,
    DEFAULT_RESOLVED_RESOURCE_SCHEMA_VERSION,
};
use std::error::Error;

#[test]
fn test_value_objects_formatting_and_round_trip() -> Result<(), Box<dyn Error>> {
    let byte_count = ByteCount::from_bytes(1_572_864);
    assert_eq!(byte_count.as_u64(), 1_572_864);
    assert_eq!(byte_count.to_human_readable(), "1.50 MB");

    let bitrate = Bitrate::from_kbps(128);
    assert_eq!(bitrate.as_bps(), 128_000);
    assert_eq!(bitrate.as_kbps(), 128);
    assert_eq!(bitrate.to_human_readable(), "128 kbps");

    let high_bitrate = Bitrate::from_bps(5_200_000);
    assert_eq!(high_bitrate.to_human_readable(), "5.20 Mbps");

    let res = Resolution::new(1920, 1080);
    assert_eq!(res.total_pixels(), 2_073_600);
    assert_eq!(res.to_string(), "1920x1080");

    let fps = FrameRate::new(59.94);
    assert_eq!(fps.as_f32(), 59.94);
    assert_eq!(fps.to_string(), "59.94 fps");

    // Serde round trip tests
    let json_bc = serde_json::to_string(&byte_count)?;
    let bc_deser: ByteCount = serde_json::from_str(&json_bc)?;
    assert_eq!(byte_count, bc_deser);

    let json_res = serde_json::to_string(&res)?;
    let res_deser: Resolution = serde_json::from_str(&json_res)?;
    assert_eq!(res, res_deser);

    Ok(())
}

#[test]
fn test_media_format_classification() {
    let mut format = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    format.vcodec = Some("avc1.640028".to_string());
    format.acodec = Some("none".to_string());
    assert!(format.is_video_only());
    assert!(!format.is_audio_only());

    let mut audio_format =
        MediaFormat::new("audio-high", "m4a", MediaKind::Audio, Protocol::Direct);
    audio_format.vcodec = Some("none".to_string());
    audio_format.acodec = Some("mp4a.40.2".to_string());
    assert!(audio_format.is_audio_only());
    assert!(!audio_format.is_video_only());
}

#[test]
fn test_resolved_resource_schema_version_and_serde() -> Result<(), Box<dyn Error>> {
    let platform = PlatformId::parse("youtube")?;
    let extractor = ExtractorId::parse("youtube")?;
    let content = ContentId::parse("dQw4w9WgXcQ")?;
    let identity = ResourceIdentity::new(platform, extractor, content);

    let canonical_url = CanonicalUrl::parse("https://www.youtube.com/watch?v=dQw4w9WgXcQ")?;
    let media_url = MediaUrl::parse("https://rr1---sn-5h176n7z.googlevideo.com/videoplayback")?;

    let mut resource = ResolvedResource::new(
        identity,
        canonical_url,
        MediaKind::Video,
        "Never Gonna Give You Up",
    );

    assert_eq!(
        resource.schema_version,
        DEFAULT_RESOLVED_RESOURCE_SCHEMA_VERSION
    );

    resource.creator = Some(CreatorInfo {
        name: "Rick Astley".to_string(),
        id: Some("@RickAstley".to_string()),
        url: Some(CanonicalUrl::parse("https://www.youtube.com/@RickAstley")?),
    });

    resource.collection = Some(CollectionInfo {
        name: "Greatest Hits".to_string(),
        id: Some("PL123456789".to_string()),
        index: Some(1),
        total_items: Some(10),
    });

    let mut format = MediaFormat::new("137", "mp4", MediaKind::Video, Protocol::Direct);
    format.url = Some(media_url.clone());
    format.resolution = Some(Resolution::new(1920, 1080));
    format.bitrate = Some(Bitrate::from_kbps(3000));
    format.frame_rate = Some(FrameRate::new(30.0));
    format.byte_count = Some(ByteCount::from_bytes(45_000_000));
    format.vcodec = Some("avc1.640028".to_string());
    format.acodec = Some("mp4a.40.2".to_string());
    format.quality_label = Some("1080p".to_string());
    format.quality_score = 1080;

    resource.formats.push(format);

    resource.thumbnails.push(Thumbnail {
        url: media_url.clone(),
        resolution: Some(Resolution::new(1280, 720)),
        id: Some("maxresdefault".to_string()),
    });

    resource.subtitles.push(Subtitle {
        url: media_url,
        language: "pt-BR".to_string(),
        ext: "vtt".to_string(),
        is_auto_generated: false,
    });

    resource.chapters.push(Chapter {
        title: "Intro".to_string(),
        start_time_secs: 0.0,
        end_time_secs: 15.0,
    });

    resource.availability = ResourceAvailability::Available;
    resource.drm = DrmInfo::none();

    // Verify serialization round-trip
    let json = serde_json::to_string_pretty(&resource)?;
    assert!(json.contains("\"schema_version\": 1"));

    let deserialized: ResolvedResource = serde_json::from_str(&json)?;
    assert_eq!(resource, deserialized);
    assert_eq!(deserialized.schema_version, 1);
    assert_eq!(
        deserialized.identity.to_string(),
        "youtube:youtube:dQw4w9WgXcQ"
    );

    Ok(())
}
