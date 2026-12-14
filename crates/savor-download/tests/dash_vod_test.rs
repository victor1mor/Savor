#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::sync::Arc;

use tempfile::tempdir;

use savor_domain::formats::MediaFormat;
use savor_domain::ids::PlanId;
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::urls::MediaUrl;
use savor_download::dash::DashDownloader;
use savor_download::{Downloader, TransferContext};
use savor_net::http_client::HttpResponse;
use savor_net::mock_client::MockHttpClient;

/// Arquivo pronto que o baixador DASH deixa no staging (`art_<id>.tmp`); quem publica no destino
/// é quem chama (a CLI).
fn staged_output(dir: &std::path::Path) -> std::path::PathBuf {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, &mut files);
    let ready: Vec<_> = files
        .into_iter()
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            name.starts_with("art_") && name.ends_with(".tmp") && name.matches('.').count() == 1
        })
        .collect();
    assert_eq!(
        ready.len(),
        1,
        "esperava um arquivo pronto no staging: {ready:?}"
    );
    ready.into_iter().next().unwrap()
}

#[tokio::test]
async fn test_dash_vod_static_download() {
    let mock_client = Arc::new(MockHttpClient::new());
    let manifest_url_str = "https://example.com/dash/vod.mpd";

    let mpd = r#"<?xml version="1.0" encoding="UTF-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT6S">
    <Period id="p0" start="PT0S">
        <AdaptationSet mimeType="video/mp4" contentType="video">
            <Representation id="video1" bandwidth="2000000" width="1920" height="1080">
                <SegmentTemplate initialization="init.mp4" media="seg_$Number$.m4s" duration="2" startNumber="1" />
            </Representation>
        </AdaptationSet>
    </Period>
</MPD>"#;

    mock_client.push_response(HttpResponse::new(
        200,
        manifest_url_str,
        mpd.as_bytes().to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/dash/init.mp4",
        b"DASH_HEADER_".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/dash/seg_1.m4s",
        b"CHUNK1_".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/dash/seg_2.m4s",
        b"CHUNK2_".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        "https://example.com/dash/seg_3.m4s",
        b"CHUNK3".to_vec(),
    ));

    let downloader = DashDownloader::new(mock_client);
    assert!(downloader.supports(Protocol::Dash));

    let temp_dir = tempdir().unwrap();
    let dest_dir = tempdir().unwrap();
    let ctx = TransferContext::new(temp_dir.path(), dest_dir.path());

    let media_url = MediaUrl::parse(manifest_url_str).unwrap();
    let format = MediaFormat::new("video1", "mp4", MediaKind::Video, Protocol::Dash);

    let artifact = PlannedArtifact::new(PlanId::new(), media_url, format, "video_vod.mp4");

    let report = downloader.transfer(ctx, artifact).await.unwrap();

    assert_eq!(report.bytes_transferred, 32);

    // O baixador deixa o arquivo pronto no staging; o destino fica vazio (a CLI publica).
    assert!(!dest_dir.path().join("video_vod.mp4").exists());
    let output_file_path = staged_output(temp_dir.path());
    assert!(output_file_path.exists());

    let content = fs::read(&output_file_path).unwrap();
    assert_eq!(content, b"DASH_HEADER_CHUNK1_CHUNK2_CHUNK3");
}
