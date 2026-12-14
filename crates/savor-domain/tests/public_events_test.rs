#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use savor_domain::{
    ArtifactId, DomainEventPayload, JobEventSequencer, JobId, JobState, PlanId, RequestId,
    SavorEvent, DEFAULT_EVENT_SCHEMA_VERSION,
};

#[test]
fn test_public_event_full_lifecycle_and_sequence() {
    let request_id = RequestId::new();
    let plan_id = PlanId::new();
    let job_id = JobId::new();
    let artifact_id = ArtifactId::new();

    let mut sequencer = JobEventSequencer::new(job_id);

    let events = vec![
        sequencer
            .next_event(
                "2026-07-21T21:00:00Z",
                DomainEventPayload::RequestAccepted {
                    request_id,
                    canonical_url: "https://example.com/video/123".into(),
                },
            )
            .unwrap(),
        sequencer
            .next_event(
                "2026-07-21T21:00:01Z",
                DomainEventPayload::PlanCreated {
                    plan_id,
                    request_id,
                },
            )
            .unwrap(),
        sequencer
            .next_event(
                "2026-07-21T21:00:02Z",
                DomainEventPayload::JobStateChanged {
                    job_id,
                    previous_state: JobState::Queued,
                    new_state: JobState::Downloading,
                },
            )
            .unwrap(),
        sequencer
            .next_event(
                "2026-07-21T21:00:03Z",
                DomainEventPayload::TransferProgressed {
                    job_id,
                    bytes_downloaded: 500,
                    total_bytes: Some(1000),
                    speed_bps: Some(500),
                    eta_seconds: Some(1),
                    fragment_index: Some(1),
                    total_fragments: Some(2),
                    attempt: 1,
                },
            )
            .unwrap(),
        sequencer
            .next_event(
                "2026-07-21T21:00:04Z",
                DomainEventPayload::ArtifactVerified {
                    job_id,
                    artifact_id,
                    blake3_digest: "a1b2c3d4e5f6".into(),
                },
            )
            .unwrap(),
        sequencer
            .next_event(
                "2026-07-21T21:00:05Z",
                DomainEventPayload::JobCompleted {
                    job_id,
                    artifact_ids: vec![artifact_id],
                },
            )
            .unwrap(),
    ];

    assert_eq!(events.len(), 6);
    assert_eq!(sequencer.last_sequence(), 6);

    for (idx, event) in events.iter().enumerate() {
        assert_eq!(event.sequence_number, (idx + 1) as u64);
        assert_eq!(event.job_id, Some(job_id));
        assert_eq!(event.schema_version, DEFAULT_EVENT_SCHEMA_VERSION);
        assert!(event.validate().is_ok());
    }

    // Test sorting preserves sequence order
    let mut shuffled = events.clone();
    shuffled.reverse();
    shuffled.sort();
    assert_eq!(events, shuffled);
}

#[test]
fn test_public_event_serde_roundtrip_stability() {
    let job_id = JobId::new();
    let artifact_id = ArtifactId::new();

    let event = SavorEvent::for_job(
        job_id,
        1,
        "2026-07-21T21:10:00Z",
        DomainEventPayload::ArtifactVerified {
            job_id,
            artifact_id,
            blake3_digest: "1234567890abcdef".into(),
        },
    );

    let json_str = serde_json::to_string_pretty(&event).unwrap();
    let parsed: SavorEvent = serde_json::from_str(&json_str).unwrap();

    assert_eq!(event, parsed);
    assert!(json_str.contains("\"blake3_digest\": \"1234567890abcdef\""));
    assert!(json_str.contains("\"type\": \"artifact_verified\""));
}
