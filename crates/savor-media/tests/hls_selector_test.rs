use savor_domain::{FormatPolicy, SavorError};
use savor_media::hls::{parse_hls_playlist, select_hls_variant, HlsSelectionCriteria};

const MASTER_PLAYLIST_SAMPLE: &str = r#"#EXTM3U
#EXT-X-VERSION:4
#EXT-X-INDEPENDENT-SEGMENTS

#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="audio-main",NAME="English",LANGUAGE="en",DEFAULT=YES,AUTOSELECT=YES,URI="audio/en.m3u8",CHANNELS="2"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="audio-main",NAME="Português",LANGUAGE="pt-BR",DEFAULT=NO,AUTOSELECT=YES,URI="audio/pt.m3u8",CHANNELS="6"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="subs-main",NAME="Português",LANGUAGE="pt-BR",DEFAULT=YES,AUTOSELECT=YES,URI="subs/pt.m3u8"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="subs-main",NAME="English",LANGUAGE="en",DEFAULT=NO,AUTOSELECT=YES,URI="subs/en.m3u8"

#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,CODECS="avc1.4d401e,mp4a.40.2",AUDIO="audio-main",SUBTITLES="subs-main"
low/index.m3u8

#EXT-X-STREAM-INF:BANDWIDTH=2500000,RESOLUTION=1280x720,FRAME-RATE=30.000,CODECS="avc1.4d401f,mp4a.40.2",AUDIO="audio-main",SUBTITLES="subs-main"
mid/index.m3u8

#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080,FRAME-RATE=60.000,CODECS="avc1.64002a,mp4a.40.2",AUDIO="audio-main",SUBTITLES="subs-main"
high/index.m3u8

#EXT-X-STREAM-INF:BANDWIDTH=9000000,RESOLUTION=3840x2160,FRAME-RATE=60.000,CODECS="av01.0.08M.08,mp4a.40.2",AUDIO="audio-main",SUBTITLES="subs-main"
ultra/index.m3u8
"#;

#[test]
fn test_select_hls_best_quality_default() -> Result<(), SavorError> {
    let playlist = parse_hls_playlist(MASTER_PLAYLIST_SAMPLE)?;
    let criteria = HlsSelectionCriteria::default(); // BestQuality

    let selection = select_hls_variant(&playlist, &criteria)?;

    if let Some(variant) = selection.variant {
        assert_eq!(variant.uri, "ultra/index.m3u8");
        assert_eq!(variant.bandwidth, 9_000_000);
        if let Some(res) = variant.resolution {
            assert_eq!(res.height, 2160);
        } else {
            return Err(SavorError::format(
                "TEST_FAIL",
                "Resolution missing on variant",
            ));
        }
    } else {
        return Err(SavorError::format("TEST_FAIL", "No variant selected"));
    }

    assert!(selection.explanation.contains("3840x2160"));
    Ok(())
}

#[test]
fn test_select_hls_max_height_filter() -> Result<(), SavorError> {
    let playlist = parse_hls_playlist(MASTER_PLAYLIST_SAMPLE)?;
    let criteria = HlsSelectionCriteria {
        max_height: Some(1080),
        ..HlsSelectionCriteria::default()
    };

    let selection = select_hls_variant(&playlist, &criteria)?;

    if let Some(variant) = selection.variant {
        assert_eq!(variant.uri, "high/index.m3u8");
        if let Some(res) = variant.resolution {
            assert_eq!(res.height, 1080);
        } else {
            return Err(SavorError::format(
                "TEST_FAIL",
                "Resolution missing on variant",
            ));
        }
    } else {
        return Err(SavorError::format("TEST_FAIL", "No variant selected"));
    }

    Ok(())
}

#[test]
fn test_select_hls_preferred_language_audio_and_subs() -> Result<(), SavorError> {
    let playlist = parse_hls_playlist(MASTER_PLAYLIST_SAMPLE)?;
    let criteria = HlsSelectionCriteria {
        max_height: Some(1080),
        preferred_language: Some("pt-BR".to_string()),
        include_subtitles: true,
        ..HlsSelectionCriteria::default()
    };

    let selection = select_hls_variant(&playlist, &criteria)?;

    if let Some(audio) = selection.audio_rendition {
        assert_eq!(audio.name, "Português");
        assert_eq!(audio.language.as_deref(), Some("pt-BR"));
        assert_eq!(audio.channels.as_deref(), Some("6"));
    } else {
        return Err(SavorError::format("TEST_FAIL", "Audio rendition missing"));
    }

    assert_eq!(selection.subtitle_renditions.len(), 1);
    assert_eq!(
        selection.subtitle_renditions[0].language.as_deref(),
        Some("pt-BR")
    );
    Ok(())
}

#[test]
fn test_select_hls_dsl_selector() -> Result<(), SavorError> {
    let playlist = parse_hls_playlist(MASTER_PLAYLIST_SAMPLE)?;
    let criteria = HlsSelectionCriteria {
        format_policy: FormatPolicy::CustomSelector("best[height<=720,codec^=avc1]".to_string()),
        ..HlsSelectionCriteria::default()
    };

    let selection = select_hls_variant(&playlist, &criteria)?;

    if let Some(variant) = selection.variant {
        assert_eq!(variant.uri, "mid/index.m3u8");
        if let Some(res) = variant.resolution {
            assert_eq!(res.height, 720);
        } else {
            return Err(SavorError::format(
                "TEST_FAIL",
                "Resolution missing on variant",
            ));
        }
    } else {
        return Err(SavorError::format("TEST_FAIL", "No variant selected"));
    }

    Ok(())
}

#[test]
fn test_select_hls_audio_only_policy() -> Result<(), SavorError> {
    let playlist = parse_hls_playlist(MASTER_PLAYLIST_SAMPLE)?;
    let criteria = HlsSelectionCriteria {
        format_policy: FormatPolicy::AudioOnly,
        preferred_language: Some("en".to_string()),
        ..HlsSelectionCriteria::default()
    };

    let selection = select_hls_variant(&playlist, &criteria)?;

    if let Some(audio) = selection.audio_rendition {
        assert_eq!(audio.language.as_deref(), Some("en"));
    } else {
        return Err(SavorError::format("TEST_FAIL", "Audio rendition missing"));
    }

    Ok(())
}

#[test]
fn test_select_hls_determinism_100_runs() -> Result<(), SavorError> {
    let playlist = parse_hls_playlist(MASTER_PLAYLIST_SAMPLE)?;
    let criteria = HlsSelectionCriteria {
        max_height: Some(1080),
        preferred_language: Some("pt-BR".to_string()),
        ..HlsSelectionCriteria::default()
    };

    let first = select_hls_variant(&playlist, &criteria)?;

    for _ in 0..100 {
        let current = select_hls_variant(&playlist, &criteria)?;
        assert_eq!(first, current);
    }
    Ok(())
}

#[test]
fn test_select_hls_media_playlist_direct() -> Result<(), SavorError> {
    const MEDIA_PLAYLIST_SAMPLE: &str = r#"#EXTM3U
#EXT-X-TARGETDURATION:10
#EXTINF:10.0,
seg1.ts
#EXT-X-ENDLIST
"#;

    let playlist = parse_hls_playlist(MEDIA_PLAYLIST_SAMPLE)?;
    let criteria = HlsSelectionCriteria::default();

    let selection = select_hls_variant(&playlist, &criteria)?;

    assert!(selection.variant.is_none());
    assert!(selection.audio_rendition.is_none());
    assert!(selection
        .explanation
        .contains("única fornecida diretamente"));
    Ok(())
}

/// `--format worst` da CLI vira `CustomSelector("worst")`: escolhe a variante mais baixa.
/// Antes, o HLS ignorava e baixava a mais alta (o DASH já respeitava).
#[test]
fn test_select_hls_worst_picks_lowest_variant() -> Result<(), SavorError> {
    let playlist = parse_hls_playlist(MASTER_PLAYLIST_SAMPLE)?;
    let criteria = HlsSelectionCriteria {
        format_policy: FormatPolicy::CustomSelector("worst".to_string()),
        ..HlsSelectionCriteria::default()
    };
    let selection = select_hls_variant(&playlist, &criteria)?;
    assert_eq!(
        selection.variant.map(|v| v.uri),
        Some("low/index.m3u8".to_string())
    );
    Ok(())
}
