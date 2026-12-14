#![deny(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::useless_format,
    clippy::needless_borrows_for_generic_args
)]

use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tempfile::tempdir;

use savor_domain::errors::MediaError;

use savor_domain::formats::MediaFormat;
use savor_domain::ids::{JobId, PlanId};
use savor_domain::media::{MediaKind, Protocol};
use savor_domain::plan::PlannedArtifact;
use savor_domain::urls::MediaUrl;
use savor_media::hls::model::HlsMap;
use savor_media::hls::parser::parse_hls_playlist;
use savor_media::hls::HlsPlaylist;
use savor_media::{MediaBackend, MediaOperation, MediaOutput, MediaProbe};
use savor_net::http_client::HttpResponse;
use savor_net::mock_client::MockHttpClient;

use savor_download::hls::HlsDownloader;
use savor_download::{Downloader, StagingArea, TransferContext};

#[tokio::test]
async fn test_hls_discontinuity_parsing_and_sequence_tracking() {
    let manifest = r#"#EXTM3U
#EXT-X-VERSION:6
#EXT-X-TARGETDURATION:10
#EXT-X-MEDIA-SEQUENCE:100
#EXT-X-DISCONTINUITY-SEQUENCE:5
#EXT-X-MAP:URI="init1.mp4"
#EXTINF:10.0,
seg1.mp4
#EXT-X-DISCONTINUITY
#EXT-X-MAP:URI="init2.mp4"
#EXTINF:10.0,
seg2.mp4
#EXT-X-DISCONTINUITY
#EXTINF:10.0,
seg3.mp4
"#;

    let playlist = parse_hls_playlist(manifest).unwrap();
    if let HlsPlaylist::Media(media) = playlist {
        assert_eq!(media.media_sequence, 100);
        assert_eq!(media.discontinuity_sequence, 5);
        assert_eq!(media.segments.len(), 3);

        // Segment 1 (Sem descontinuidade previa)
        assert_eq!(media.segments[0].sequence_number, 100);
        assert_eq!(media.segments[0].discontinuity_sequence, 5);
        assert!(!media.segments[0].discontinuity);
        assert_eq!(
            media.segments[0].init_segment,
            Some(HlsMap {
                uri: "init1.mp4".to_string(),
                byte_range: None,
                key: None
            })
        );

        // Segment 2 (Após descontinuidade + nova init map)
        assert_eq!(media.segments[1].sequence_number, 101);
        assert_eq!(media.segments[1].discontinuity_sequence, 6);
        assert!(media.segments[1].discontinuity);
        assert_eq!(
            media.segments[1].init_segment,
            Some(HlsMap {
                uri: "init2.mp4".to_string(),
                byte_range: None,
                key: None
            })
        );

        // Segment 3 (Após segunda descontinuidade)
        assert_eq!(media.segments[2].sequence_number, 102);
        assert_eq!(media.segments[2].discontinuity_sequence, 7);
        assert!(media.segments[2].discontinuity);
        assert_eq!(
            media.segments[2].init_segment,
            Some(HlsMap {
                uri: "init2.mp4".to_string(),
                byte_range: None,
                key: None
            })
        );
    } else {
        panic!("Esperada media playlist");
    }
}

#[tokio::test]
async fn test_hls_discontinuity_and_per_segment_map_download() {
    let mock_client = Arc::new(MockHttpClient::new());

    let base_url = "https://cdn.example.com/hls";
    let media_manifest = format!(
        "#EXTM3U\n\
         #EXT-X-VERSION:6\n\
         #EXT-X-TARGETDURATION:10\n\
         #EXT-X-MAP:URI=\"init1.mp4\"\n\
         #EXTINF:10.0,\n\
         seg1.mp4\n\
         #EXT-X-DISCONTINUITY\n\
         #EXT-X-MAP:URI=\"init2.mp4\"\n\
         #EXTINF:10.0,\n\
         seg2.mp4\n\
         #EXT-X-ENDLIST\n"
    );

    let media_url = format!("{base_url}/media.m3u8");
    mock_client.push_response(HttpResponse::new(
        200,
        &media_url,
        media_manifest.into_bytes(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        &format!("{base_url}/init1.mp4"),
        b"INIT1_HEADER_DATA".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        &format!("{base_url}/seg1.mp4"),
        b"SEG1_BODY_DATA".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        &format!("{base_url}/init2.mp4"),
        b"INIT2_HEADER_DATA".to_vec(),
    ));
    mock_client.push_response(HttpResponse::new(
        200,
        &format!("{base_url}/seg2.mp4"),
        b"SEG2_BODY_DATA".to_vec(),
    ));

    let downloader = HlsDownloader::new(mock_client);
    let temp = tempdir().unwrap();
    let root = temp.path().to_path_buf();
    let job_id = JobId::new();
    let staging = StagingArea::new(&root, job_id);

    let media = downloader
        .fetch_media_playlist(&media_url, None)
        .await
        .unwrap();

    let ctx = TransferContext::new(&root, &root);

    let plan_id = PlanId::new();
    let m_url = MediaUrl::parse(&media_url).unwrap();
    let format = MediaFormat::new("hls", "mp4", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, m_url, format, "output.mp4");

    let report = downloader
        .download_vod_playlist(&ctx, artifact.id, job_id, &media, &media_url)
        .await
        .unwrap();

    let staged_file = staging.staged_artifact_path(artifact.id);
    let content = std::fs::read(&staged_file).unwrap();

    let expected = b"INIT1_HEADER_DATASEG1_BODY_DATAINIT2_HEADER_DATASEG2_BODY_DATA";
    assert_eq!(content, expected);
    assert_eq!(report.bytes_transferred, expected.len() as u64);
}

#[tokio::test]
async fn test_hls_alternate_audio_media_rendition_download() {
    let mock_client = Arc::new(MockHttpClient::new());

    let base_url = "https://cdn.example.com/hls";
    let master_url = format!("{base_url}/master.m3u8");
    let video_url = format!("{base_url}/video.m3u8");
    let audio_url = format!("{base_url}/audio.m3u8");

    let master_manifest = format!(
        "#EXTM3U\n\
         #EXT-X-VERSION:3\n\
         #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio-main\",NAME=\"English\",DEFAULT=YES,AUTOSELECT=YES,URI=\"audio.m3u8\"\n\
         #EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1920x1080,AUDIO=\"audio-main\"\n\
         video.m3u8\n"
    );

    let video_playlist = format!(
        "#EXTM3U\n\
         #EXT-X-VERSION:3\n\
         #EXT-X-TARGETDURATION:10\n\
         #EXTINF:10.0,\n\
         vseg1.mp4\n\
         #EXT-X-ENDLIST\n"
    );

    let audio_playlist = format!(
        "#EXTM3U\n\
         #EXT-X-VERSION:3\n\
         #EXT-X-TARGETDURATION:10\n\
         #EXTINF:10.0,\n\
         aseg1.mp4\n\
         #EXT-X-ENDLIST\n"
    );

    // Master manifest request
    mock_client.push_response(HttpResponse::new(
        200,
        &master_url,
        master_manifest.into_bytes(),
    ));
    // Video manifest request
    mock_client.push_response(HttpResponse::new(
        200,
        &video_url,
        video_playlist.into_bytes(),
    ));
    // Audio manifest request (as duas playlists são lidas antes dos pedaços)
    mock_client.push_response(HttpResponse::new(
        200,
        &audio_url,
        audio_playlist.into_bytes(),
    ));
    // Video segment request
    mock_client.push_response(HttpResponse::new(
        200,
        &format!("{base_url}/vseg1.mp4"),
        b"VIDEO_CHUNK".to_vec(),
    ));
    // Audio segment request
    mock_client.push_response(HttpResponse::new(
        200,
        &format!("{base_url}/aseg1.mp4"),
        b"AUDIO_CHUNK".to_vec(),
    ));

    // Antes, o áudio era gravado por cima do vídeo no mesmo arquivo e o relatório somava
    // 11 + 11 = 22 bytes. Agora cada faixa vai para o seu arquivo e o ffmpeg (aqui falso) junta.
    let merge = Arc::new(RecordingMerge::default());
    let downloader =
        HlsDownloader::new(mock_client).with_media_backend(merge.clone() as Arc<dyn MediaBackend>);
    let temp = tempdir().unwrap();
    let root = temp.path().to_path_buf();
    let plan_id = PlanId::new();

    let m_url = MediaUrl::parse(&master_url).unwrap();
    let format = MediaFormat::new("hls", "mp4", MediaKind::Video, Protocol::Hls);
    let artifact = PlannedArtifact::new(plan_id, m_url, format, "master_output.mp4");
    let artifact_id = artifact.id;

    let ctx = TransferContext::new(&root, &root);

    let report = downloader.transfer(ctx.clone(), artifact).await.unwrap();

    let seen = merge.seen.lock().unwrap().clone().unwrap();
    assert_eq!(seen.0, b"VIDEO_CHUNK");
    assert_eq!(seen.1, b"AUDIO_CHUNK");
    let staged = StagingArea::new(&root, JobId::from_uuid(*plan_id.as_uuid()))
        .staged_artifact_path(artifact_id);
    assert_eq!(std::fs::read(staged).unwrap(), b"VIDEO_CHUNK+AUDIO_CHUNK");
    assert_eq!(report.bytes_transferred, 23);
}

/// Backend falso: junta escrevendo `vídeo + "+" + áudio` e guarda o que recebeu.
#[derive(Default)]
struct RecordingMerge {
    seen: Mutex<Option<(Vec<u8>, Vec<u8>)>>,
}

#[async_trait]
impl MediaBackend for RecordingMerge {
    async fn probe(&self, _input: &Path) -> Result<MediaProbe, MediaError> {
        Err(MediaError::ProcessingFailed("não usado".into()))
    }

    async fn execute(&self, operation: MediaOperation) -> Result<MediaOutput, MediaError> {
        let MediaOperation::MergeVideoAudio {
            video_path,
            audio_path,
            output_path,
        } = operation
        else {
            panic!("o HLS só pede MergeVideoAudio");
        };
        let video = std::fs::read(&video_path).unwrap();
        let audio = std::fs::read(&audio_path).unwrap();
        let mut merged = video.clone();
        merged.push(b'+');
        merged.extend_from_slice(&audio);
        std::fs::write(&output_path, merged).unwrap();
        *self.seen.lock().unwrap() = Some((video, audio));
        Ok(MediaOutput::new(output_path))
    }
}
