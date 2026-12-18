#![deny(unsafe_code)]

use std::sync::Arc;
use std::time::Instant;

use blake3::Hasher;
use savor_domain::formats::MediaFormat;
use savor_domain::identifiers::{ContentId, ExtractorId, PlatformId};
use savor_domain::ids::JobId;
use savor_domain::job::{Job, JobState, JobTransition};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::DownloadPlan;
use savor_domain::request::DownloadRequest;
use savor_domain::resource::ResourceIdentity;
use savor_media::dash::parser::parse_mpd;
use savor_media::hls::model::HlsPlaylist;
use savor_media::hls::parser::parse_hls_playlist;
use savor_storage::sqlite::SqliteStorage;
use savor_storage::{JobRepository, PlanRepository, RequestRepository};

#[test]
fn test_performance_blake3_streaming_throughput() {
    let chunk_size = 64 * 1024; // 64 KB
    let total_bytes = 16 * 1024 * 1024; // 16 MB
    let chunk = vec![0xABu8; chunk_size];

    let start = Instant::now();
    let mut hasher = Hasher::new();
    let mut written = 0;
    while written < total_bytes {
        hasher.update(&chunk);
        written += chunk_size;
    }
    let hash = hasher.finalize();
    let elapsed = start.elapsed();

    let mb = (total_bytes as f64) / (1024.0 * 1024.0);
    let mb_per_sec = mb / elapsed.as_secs_f64();

    println!(
        "BLAKE3 Streaming: {:.2} MB processados em {:.3} ms ({:.2} MB/s). Hash: {}",
        mb,
        elapsed.as_secs_f64() * 1000.0,
        mb_per_sec,
        hash.to_hex()
    );

    // BLAKE3 deve processar a mais de 25 MB/s mesmo em modo debug/testes. No macOS Apple Silicon
    // da CI (servidor compartilhado) a mesma compilação mede de 30 a 69 MB/s, então 50 MB/s era
    // limite de sorte; 25 MB/s ainda acusa uma regressão grande.
    assert!(
        mb_per_sec > 25.0,
        "Throughput de hashing BLAKE3 abaixo do esperado (mínimo 25 MB/s): {mb_per_sec:.2} MB/s"
    );
}

#[test]
fn test_performance_hls_playlist_parsing_latency() {
    let mut playlist = String::from("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:10\n");
    for i in 0..1000 {
        playlist.push_str(&format!("#EXTINF:10.0,\nsegment_{i}.ts\n"));
    }
    playlist.push_str("#EXT-X-ENDLIST\n");

    let start = Instant::now();
    let parsed = parse_hls_playlist(&playlist).expect("Parse HLS");
    let elapsed = start.elapsed();

    println!(
        "HLS Parser: 1000 segmentos parseados em {:.3} ms",
        elapsed.as_secs_f64() * 1000.0
    );

    assert!(
        elapsed.as_millis() < 50,
        "Parsing de 1000 segmentos HLS excedeu teto de 50ms"
    );
    match parsed {
        HlsPlaylist::Media(m) => assert_eq!(m.segments.len(), 1000),
        _ => panic!("Esperado HlsPlaylist::Media"),
    }
}

#[test]
fn test_performance_dash_mpd_parsing_latency() {
    let mut mpd = String::from(
        r#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" mediaPresentationDuration="PT3600S" minBufferTime="PT2S">
  <Period id="1">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="1080p" bandwidth="5000000" width="1920" height="1080">
        <SegmentTemplate timescale="1000" initialization="init.mp4" media="chunk_$Number$.m4s">
          <SegmentTimeline>
"#,
    );
    for _ in 0..500 {
        mpd.push_str("            <S t=\"0\" d=\"2000\" r=\"10\" />\n");
    }
    mpd.push_str(
        r#"          </SegmentTimeline>
        </SegmentTemplate>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#,
    );

    let start = Instant::now();
    let doc = parse_mpd(&mpd).expect("Parse MPD");
    let elapsed = start.elapsed();

    println!(
        "DASH Parser: Timeline densa (500 nós) parseada em {:.3} ms",
        elapsed.as_secs_f64() * 1000.0
    );

    assert!(
        elapsed.as_millis() < 50,
        "Parsing de MPD denso excedeu teto de 50ms"
    );
    assert_eq!(doc.periods.len(), 1);
}

#[tokio::test]
async fn test_performance_sqlite_cas_transitions_latency() {
    let storage = Arc::new(SqliteStorage::open_in_memory().expect("Banco em memória"));
    storage.run_migrations().expect("Migrações");

    let req = DownloadRequest::builder()
        .url_str("https://example.com/perf_cas")
        .unwrap()
        .build()
        .unwrap();
    storage.save_request(&req).await.unwrap();

    let identity = ResourceIdentity::new(
        PlatformId::parse("generic").unwrap(),
        ExtractorId::parse("generic").unwrap(),
        ContentId::parse("perf_test_123").unwrap(),
    );
    let fmt = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
    let plan = DownloadPlan::builder(req.id, identity)
        .add_selected_format(fmt)
        .build()
        .unwrap();
    storage.save_plan(&plan).await.unwrap();

    let mut job_ids = Vec::with_capacity(50);
    for _ in 0..50 {
        let job = Job::with_details(JobId::new(), plan.id, 5);
        storage.save_job(&job).await.unwrap();
        job_ids.push(job.id);
    }

    let start = Instant::now();
    for id in &job_ids {
        storage
            .transition(JobTransition::new(
                *id,
                JobState::Queued,
                JobState::Downloading,
            ))
            .await
            .unwrap();
        storage
            .transition(JobTransition::new(
                *id,
                JobState::Downloading,
                JobState::Verifying,
            ))
            .await
            .unwrap();
        storage
            .transition(JobTransition::new(
                *id,
                JobState::Verifying,
                JobState::Committing,
            ))
            .await
            .unwrap();
        storage
            .transition(JobTransition::new(
                *id,
                JobState::Committing,
                JobState::Completed,
            ))
            .await
            .unwrap();
    }
    let elapsed = start.elapsed();

    let total_transitions = job_ids.len() * 4;
    let avg_per_transition = (elapsed.as_secs_f64() * 1000.0) / (total_transitions as f64);

    println!(
        "SQLite CAS Transitions: {} transições em {:.3} ms (média de {:.3} ms por transição)",
        total_transitions,
        elapsed.as_secs_f64() * 1000.0,
        avg_per_transition
    );

    assert!(
        avg_per_transition < 5.0,
        "Latência média de transição CAS excede 5ms"
    );
}
