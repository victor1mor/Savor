#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Teste ao vivo do baixador DASH com a repetição e a concorrência de pedaços (S0246b).
//!
//! Nenhum site provado do Savor chega hoje ao baixador DASH pela CLI (o plano prefere arquivo
//! direto e HLS). Por isso o teste usa um fluxo DASH público de referência, feito para testar
//! players: `dash.akamaized.net/akamai/bbb_30fps` (Big Buck Bunny, `SegmentTemplate`, vídeo e áudio).
//! Limitado a 180p para ficar pequeno (~50 MB). Vídeo e áudio vêm em faixas separadas e o
//! arquivo final precisa ter as duas (conferido com o ffprobe; exige ffmpeg no PATH).
//!
//! Executável via: `cargo test -p savor-download --locked --test dash_live_test -- --ignored`
//! Com `SAVOR_LIVE_OUT=<pasta>`, o arquivo fica nessa pasta para conferência.

use std::sync::Arc;
use std::time::Duration;

use savor_domain::formats::MediaFormat;
use savor_domain::ids::PlanId;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::urls::MediaUrl;
use savor_download::dash::DashDownloader;
use savor_download::{Downloader, TransferContext};
use savor_media::dash::selector::DashSelectionCriteria;
use savor_media::ffmpeg::FFmpegBackend;
use savor_media::MediaBackend;
use savor_net::{NativeHttpClient, SsrfPolicy};

const REFERENCE_MPD: &str = "https://dash.akamaized.net/akamai/bbb_30fps/bbb_30fps.mpd";

#[tokio::test]
#[ignore = "acessa um fluxo DASH público real"]
async fn dash_live_reference_stream_with_fragment_concurrency() {
    let client = Arc::new(NativeHttpClient::new(
        SsrfPolicy::default(),
        Duration::from_secs(30),
    ));
    let criteria = DashSelectionCriteria {
        max_height: Some(180),
        ..DashSelectionCriteria::default()
    };
    // Mesma montagem da CLI: 4 pedaços ao mesmo tempo e a repetição padrão (8).
    let downloader = DashDownloader::new(client)
        .with_concurrency(4)
        .with_selection_criteria(criteria);
    assert_eq!(downloader.retry_policy().max_retries, 8);

    let temp = tempfile::tempdir().unwrap();
    let out = std::env::var("SAVOR_LIVE_OUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| temp.path().join("out"));
    std::fs::create_dir_all(&out).unwrap();

    let format = MediaFormat::new("dash", "mp4", MediaKind::Video, Protocol::Dash);
    let artifact = PlannedArtifact::new(
        PlanId::new(),
        MediaUrl::parse(REFERENCE_MPD).unwrap(),
        format,
        "bbb_180p_dash.mp4",
    );
    let started = std::time::Instant::now();
    let staging_root = temp.path().join("staging");
    let staged = savor_download::StagingArea::new(
        &staging_root,
        savor_domain::ids::JobId::from_uuid(*artifact.plan_id.as_uuid()),
    )
    .staged_artifact_path(artifact.id);
    let report = downloader
        .transfer(TransferContext::new(&staging_root, &out), artifact)
        .await
        .unwrap();
    // O baixador deixa o arquivo pronto no staging (a CLI é quem publica); copia para conferir.
    let file = out.join("bbb_180p_dash.mp4");
    std::fs::copy(&staged, &file).unwrap();
    let size = std::fs::metadata(&file).unwrap().len();
    eprintln!(
        "DASH ao vivo: {} bytes em {:.1} s, blake3 {:?}, arquivo {}",
        size,
        started.elapsed().as_secs_f64(),
        report.checksum_blake3,
        file.display()
    );
    assert_eq!(report.bytes_transferred, size);
    assert!(size > 20_000_000, "arquivo pequeno demais: {size} bytes");

    let probe = FFmpegBackend::discover()
        .await
        .expect("este teste precisa de ffmpeg e ffprobe no PATH")
        .probe(&file)
        .await
        .unwrap();
    eprintln!("ffprobe: {probe:?}");
    assert!(probe.has_video && probe.has_audio, "{probe:?}");
    assert_eq!(probe.streams_count, 2, "{probe:?}");
}
