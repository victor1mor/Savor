#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use savor_domain::{
    ArtifactId, CanonicalUrl, ContentId, ExtractorId, HostKey, JobId, MediaUrl, PlanId, PlatformId,
};
use std::error::Error;
use std::str::FromStr;
use uuid::Uuid;

#[test]
fn test_job_id_lifecycle_and_serialization() -> Result<(), Box<dyn Error>> {
    let job_id = JobId::new();
    let display_str = job_id.to_string();

    let parsed_job_id = JobId::from_str(&display_str)?;
    assert_eq!(job_id, parsed_job_id);

    let json = serde_json::to_string(&job_id)?;
    let deserialized: JobId = serde_json::from_str(&json)?;
    assert_eq!(job_id, deserialized);

    let invalid_res = JobId::from_str("not-a-uuid");
    assert!(invalid_res.is_err(), "UUID inválido deve retornar erro");

    Ok(())
}

#[test]
fn test_plan_id_and_artifact_id() -> Result<(), Box<dyn Error>> {
    let raw_uuid = Uuid::new_v4();
    let plan_id = PlanId::from_uuid(raw_uuid);
    assert_eq!(*plan_id.as_uuid(), raw_uuid);

    let artifact_id = ArtifactId::new();
    let json = serde_json::to_string(&artifact_id)?;
    let round_trip: ArtifactId = serde_json::from_str(&json)?;
    assert_eq!(artifact_id, round_trip);

    Ok(())
}

#[test]
fn test_canonical_url_validation_and_host_key() -> Result<(), Box<dyn Error>> {
    let valid_url_str = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
    let canonical = CanonicalUrl::parse(valid_url_str)?;

    assert_eq!(canonical.as_str(), valid_url_str);
    let host_key = canonical.host_key();
    assert_eq!(host_key.as_str(), "www.youtube.com");

    let json = serde_json::to_string(&canonical)?;
    let round_trip: CanonicalUrl = serde_json::from_str(&json)?;
    assert_eq!(canonical, round_trip);

    assert!(
        CanonicalUrl::parse("ftp://example.com/file").is_err(),
        "ftp scheme deve falhar"
    );
    assert!(
        CanonicalUrl::parse("not-a-url").is_err(),
        "URL malformada deve falhar"
    );

    Ok(())
}

#[test]
fn test_media_url_and_host_key_parsing() -> Result<(), Box<dyn Error>> {
    let media_url_str = "https://cdn.example.com/video.mp4?token=123";
    let media_url = MediaUrl::parse(media_url_str)?;

    assert_eq!(media_url.host_key().as_str(), "cdn.example.com");

    let host_key = HostKey::parse("HTTPS://WWW.INSTAGRAM.COM/p/123/")?;
    assert_eq!(host_key.as_str(), "www.instagram.com");

    let json = serde_json::to_string(&host_key)?;
    let round_trip: HostKey = serde_json::from_str(&json)?;
    assert_eq!(host_key, round_trip);

    assert!(HostKey::parse("").is_err(), "HostKey vazio deve falhar");

    Ok(())
}

#[test]
fn test_platform_extractor_and_content_ids() -> Result<(), Box<dyn Error>> {
    let platform = PlatformId::parse("YouTube")?;
    assert_eq!(platform.as_str(), "youtube");

    let extractor = ExtractorId::parse("YouTube:Playlist")?;
    assert_eq!(extractor.as_str(), "youtube:playlist");

    let content = ContentId::parse("video-123_abc.456")?;
    assert_eq!(content.as_str(), "video-123_abc.456");

    assert!(
        PlatformId::parse("youtube site").is_err(),
        "Espaços devem ser rejeitados"
    );
    assert!(
        ExtractorId::parse("invalid@extractor").is_err(),
        "Símbolos inválidos devem falhar"
    );

    let json = serde_json::to_string(&platform)?;
    let round_trip: PlatformId = serde_json::from_str(&json)?;
    assert_eq!(platform, round_trip);

    Ok(())
}
