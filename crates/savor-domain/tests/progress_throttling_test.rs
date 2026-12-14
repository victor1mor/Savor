#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use savor_domain::{
    DomainEventPayload, JobEventSequencer, JobId, ProgressEmitter, ProgressSnapshot,
    ProgressThrottleConfig, ProgressThrottler,
};
use std::time::{Duration, SystemTime};

#[test]
fn test_progress_throttler_first_and_final_event_guarantee() {
    let job_id = JobId::new();
    let config = ProgressThrottleConfig::new(Duration::from_millis(500));
    let mut throttler = ProgressThrottler::new(config);

    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);

    // 1. Primeiras métricas (0 de 1000 bytes) -> Deve emitir (primeiro evento)
    let snap1 = ProgressSnapshot {
        job_id,
        bytes_downloaded: 0,
        total_bytes: Some(1000),
        speed_bps: Some(100),
        eta_seconds: Some(10),
        fragment_index: None,
        total_fragments: None,
        attempt: 1,
    };
    assert!(throttler.process(&snap1, start));

    // 2. Atualização rápida 100ms depois (< 500ms min_interval) -> Deve ser suprimida (throttled)
    let snap2 = ProgressSnapshot {
        bytes_downloaded: 200,
        ..snap1.clone()
    };
    let time_100ms = start + Duration::from_millis(100);
    assert!(!throttler.process(&snap2, time_100ms));

    // 3. Conclusão completa 200ms depois (< 500ms min_interval, mas é final) -> DEVE EMITIR SEMPRE
    let snap_final = ProgressSnapshot {
        bytes_downloaded: 1000,
        ..snap1
    };
    let time_200ms = start + Duration::from_millis(200);
    assert!(throttler.process(&snap_final, time_200ms));
}

#[test]
fn test_progress_throttler_time_and_byte_delta_rules() {
    let job_id = JobId::new();
    let config = ProgressThrottleConfig::new(Duration::from_millis(300)).with_min_bytes_delta(1000);
    let mut throttler = ProgressThrottler::new(config);

    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(5000);

    let snap_init = ProgressSnapshot {
        job_id,
        bytes_downloaded: 100,
        total_bytes: Some(50000),
        speed_bps: Some(500),
        eta_seconds: Some(100),
        fragment_index: None,
        total_fragments: None,
        attempt: 1,
    };
    assert!(throttler.process(&snap_init, start));

    // 400ms depois (tempo OK), mas apenas +500 bytes (< 1000 min delta) -> Throttled
    let snap_small_byte = ProgressSnapshot {
        bytes_downloaded: 600,
        ..snap_init.clone()
    };
    let time_400ms = start + Duration::from_millis(400);
    assert!(!throttler.process(&snap_small_byte, time_400ms));

    // 450ms depois, +1500 bytes (>= 1000 min delta e tempo OK) -> Emitido
    let snap_good = ProgressSnapshot {
        bytes_downloaded: 1600,
        ..snap_init
    };
    let time_450ms = start + Duration::from_millis(450);
    assert!(throttler.process(&snap_good, time_450ms));
}

#[test]
fn test_progress_emitter_integration() {
    let job_id = JobId::new();
    let sequencer = JobEventSequencer::new(job_id);
    let config = ProgressThrottleConfig::new(Duration::from_millis(250));
    let mut emitter = ProgressEmitter::new(sequencer, config);

    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(10000);

    let snap1 = ProgressSnapshot {
        job_id,
        bytes_downloaded: 1024,
        total_bytes: Some(4096),
        speed_bps: Some(1024),
        eta_seconds: Some(3),
        fragment_index: Some(1),
        total_fragments: Some(4),
        attempt: 1,
    };

    // 1. Emitir 1º progresso -> Retorna Some(SavorEvent) com seq=1
    let event1 = emitter
        .emit_progress("2026-07-22T12:00:00Z", &snap1, start)
        .unwrap();
    assert!(event1.is_some());
    let e1 = event1.unwrap();
    assert_eq!(e1.sequence_number, 1);
    assert_eq!(e1.job_id, Some(job_id));

    if let DomainEventPayload::TransferProgressed {
        bytes_downloaded, ..
    } = e1.payload
    {
        assert_eq!(bytes_downloaded, 1024);
    } else {
        panic!("Payload incorreto em e1");
    }

    // 2. Tentar emitir 50ms depois -> Retorna Ok(None), sequência do job NÃO avança
    let snap2 = ProgressSnapshot {
        bytes_downloaded: 2048,
        fragment_index: Some(2),
        ..snap1.clone()
    };
    let time_50ms = start + Duration::from_millis(50);
    let event2 = emitter
        .emit_progress("2026-07-22T12:00:01Z", &snap2, time_50ms)
        .unwrap();
    assert!(event2.is_none());
    assert_eq!(emitter.sequencer().last_sequence(), 1);

    // 3. Emitir 300ms depois (>= 250ms min_interval) -> Retorna Some(SavorEvent) com seq=2
    let snap3 = ProgressSnapshot {
        bytes_downloaded: 3072,
        fragment_index: Some(3),
        ..snap1.clone()
    };
    let time_300ms = start + Duration::from_millis(300);
    let event3 = emitter
        .emit_progress("2026-07-22T12:00:02Z", &snap3, time_300ms)
        .unwrap();
    assert!(event3.is_some());
    let e3 = event3.unwrap();
    assert_eq!(e3.sequence_number, 2);

    // 4. Testar force_emit_progress (ex: flush final) -> Força emissão imediata e incrementa sequência para 3
    let snap4 = ProgressSnapshot {
        bytes_downloaded: 4096,
        fragment_index: Some(4),
        ..snap1
    };
    let time_310ms = start + Duration::from_millis(310);
    let e4 = emitter
        .force_emit_progress("2026-07-22T12:00:03Z", &snap4, time_310ms)
        .unwrap();
    assert_eq!(e4.sequence_number, 3);
    assert!(e4.validate().is_ok());
}
