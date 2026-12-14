use savor_media::hls::{
    parse_attributes, parse_hls_playlist, HlsByteRange, HlsMediaType, HlsParseError, HlsPlaylist,
    HlsPlaylistType,
};

#[test]
fn test_parse_attributes_helper() {
    let input = r#"BANDWIDTH=128000,AVERAGE-BANDWIDTH=100000,CODECS="avc1.4d401f,mp4a.40.2",RESOLUTION=1920x1080,FRAME-RATE=29.970,AUDIO="aud1""#;
    let attrs = parse_attributes(input);

    assert_eq!(attrs.get("BANDWIDTH").map(|s| s.as_str()), Some("128000"));
    assert_eq!(
        attrs.get("AVERAGE-BANDWIDTH").map(|s| s.as_str()),
        Some("100000")
    );
    assert_eq!(
        attrs.get("CODECS").map(|s| s.as_str()),
        Some("avc1.4d401f,mp4a.40.2")
    );
    assert_eq!(
        attrs.get("RESOLUTION").map(|s| s.as_str()),
        Some("1920x1080")
    );
    assert_eq!(attrs.get("FRAME-RATE").map(|s| s.as_str()), Some("29.970"));
    assert_eq!(attrs.get("AUDIO").map(|s| s.as_str()), Some("aud1"));
}

#[test]
fn test_parse_master_playlist() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = r#"#EXTM3U
#EXT-X-VERSION:6
#EXT-X-INDEPENDENT-SEGMENTS

#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="audio-aac",NAME="English",DEFAULT=YES,AUTOSELECT=YES,LANGUAGE="en",URI="audio_en.m3u8"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="subs",NAME="Portuguese",DEFAULT=NO,AUTOSELECT=YES,LANGUAGE="pt-BR",URI="subs_pt.m3u8"

#EXT-X-STREAM-INF:BANDWIDTH=2500000,AVERAGE-BANDWIDTH=2200000,RESOLUTION=1920x1080,CODECS="avc1.640028,mp4a.40.2",FRAME-RATE=60.0,AUDIO="audio-aac",SUBTITLES="subs"
v1080p/prog_index.m3u8

#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=1280x720,CODECS="avc1.4d401f,mp4a.40.2"
v720p/prog_index.m3u8
"#;

    let playlist = parse_hls_playlist(manifest)?;

    if let HlsPlaylist::Master(master) = playlist {
        assert_eq!(master.version, Some(6));
        assert!(master.independent_segments);
        assert_eq!(master.variants.len(), 2);
        assert_eq!(master.renditions.len(), 2);

        // Variante 1080p
        let v1 = &master.variants[0];
        assert_eq!(v1.bandwidth, 2500000);
        assert_eq!(v1.average_bandwidth, Some(2200000));
        assert_eq!(v1.uri, "v1080p/prog_index.m3u8");
        if let Some(res1) = v1.resolution {
            assert_eq!(res1.width, 1920);
            assert_eq!(res1.height, 1080);
        } else {
            return Err("Resolução 1080p esperada".into());
        }
        assert_eq!(v1.codecs.as_deref(), Some("avc1.640028,mp4a.40.2"));
        assert_eq!(v1.frame_rate, Some(60.0));
        assert_eq!(v1.audio_group.as_deref(), Some("audio-aac"));
        assert_eq!(v1.subtitles_group.as_deref(), Some("subs"));

        // Renditions
        let r_audio = &master.renditions[0];
        assert_eq!(r_audio.media_type, HlsMediaType::Audio);
        assert_eq!(r_audio.group_id, "audio-aac");
        assert_eq!(r_audio.name, "English");
        assert!(r_audio.is_default);
        assert!(r_audio.autoselect);
        assert_eq!(r_audio.language.as_deref(), Some("en"));
        assert_eq!(r_audio.uri.as_deref(), Some("audio_en.m3u8"));

        let r_sub = &master.renditions[1];
        assert_eq!(r_sub.media_type, HlsMediaType::Subtitles);
        assert_eq!(r_sub.group_id, "subs");
        assert_eq!(r_sub.language.as_deref(), Some("pt-BR"));
        assert!(!r_sub.is_default);
        assert!(r_sub.autoselect);
    } else {
        return Err("Esperado HlsPlaylist::Master".into());
    }

    Ok(())
}

#[test]
fn test_parse_media_playlist_vod() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = r#"#EXTM3U
#EXT-X-VERSION:7
#EXT-X-TARGETDURATION:10
#EXT-X-MEDIA-SEQUENCE:100
#EXT-X-PLAYLIST-TYPE:VOD
#EXT-X-INDEPENDENT-SEGMENTS
#EXT-X-MAP:URI="init.mp4",BYTERANGE="720@0"
#EXT-X-KEY:METHOD=AES-128,URI="https://example.com/key.bin",IV=0x0123456789ABCDEF0123456789ABCDEF

#EXTINF:9.009,Segmento Inicial
#EXT-X-BYTERANGE:1024@720
segment_01.ts

#EXT-X-DISCONTINUITY
#EXTINF:10.0,
#EXT-X-BYTERANGE:2048
segment_02.ts

#EXT-X-ENDLIST
"#;

    let playlist = parse_hls_playlist(manifest)?;

    if let HlsPlaylist::Media(media) = playlist {
        assert_eq!(media.version, Some(7));
        assert_eq!(media.target_duration, 10.0);
        assert_eq!(media.media_sequence, 100);
        assert_eq!(media.playlist_type, Some(HlsPlaylistType::Vod));
        assert!(media.is_endlist);
        assert!(media.independent_segments);

        // Init segment
        if let Some(init) = &media.init_segment {
            assert_eq!(init.uri, "init.mp4");
            assert_eq!(
                init.byte_range,
                Some(HlsByteRange {
                    length: 720,
                    offset: Some(0)
                })
            );
        } else {
            return Err("Init segment esperado".into());
        }

        // Segmentos
        assert_eq!(media.segments.len(), 2);

        let s1 = &media.segments[0];
        assert_eq!(s1.uri, "segment_01.ts");
        assert_eq!(s1.duration, 9.009);
        assert_eq!(s1.title.as_deref(), Some("Segmento Inicial"));
        assert_eq!(
            s1.byte_range,
            Some(HlsByteRange {
                length: 1024,
                offset: Some(720)
            })
        );
        assert!(!s1.discontinuity);
        assert_eq!(s1.sequence_number, 100);

        if let Some(key1) = &s1.key {
            assert_eq!(key1.method, "AES-128");
            assert_eq!(key1.uri.as_deref(), Some("https://example.com/key.bin"));
        } else {
            return Err("Chave AES-128 esperada".into());
        }

        let s2 = &media.segments[1];
        assert_eq!(s2.uri, "segment_02.ts");
        assert_eq!(s2.duration, 10.0);
        assert_eq!(s2.title, None);
        assert_eq!(
            s2.byte_range,
            Some(HlsByteRange {
                length: 2048,
                offset: None
            })
        );
        assert!(s2.discontinuity);
        assert_eq!(s2.sequence_number, 101);
    } else {
        return Err("Esperado HlsPlaylist::Media".into());
    }

    Ok(())
}

#[test]
fn test_parse_media_playlist_live() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = r#"#EXTM3U
#EXT-X-TARGETDURATION:4
#EXT-X-MEDIA-SEQUENCE:505

#EXTINF:3.9,
live_505.ts
#EXTINF:4.0,
live_506.ts
"#;

    let playlist = parse_hls_playlist(manifest)?;

    if let HlsPlaylist::Media(media) = playlist {
        assert_eq!(media.target_duration, 4.0);
        assert_eq!(media.media_sequence, 505);
        assert!(!media.is_endlist);
        assert_eq!(media.playlist_type, None);
        assert_eq!(media.segments.len(), 2);
        assert_eq!(media.segments[0].sequence_number, 505);
        assert_eq!(media.segments[1].sequence_number, 506);
    } else {
        return Err("Esperado HlsPlaylist::Media".into());
    }

    Ok(())
}

#[test]
fn test_parse_error_cases() -> Result<(), Box<dyn std::error::Error>> {
    // Header inválido
    match parse_hls_playlist("INVALID HEADER\n#EXTINF:10,\nseg.ts") {
        Err(HlsParseError::InvalidHeader) => {}
        other => return Err(format!("Esperado InvalidHeader, obtido: {other:?}").into()),
    }

    // Manifesto vazio
    match parse_hls_playlist("  \n\n ") {
        Err(HlsParseError::EmptyManifest) => {}
        other => return Err(format!("Esperado EmptyManifest, obtido: {other:?}").into()),
    }

    // Tag malformada
    let manifest_bad_version = "#EXTM3U\n#EXT-X-VERSION:abc\n";
    match parse_hls_playlist(manifest_bad_version) {
        Err(HlsParseError::MalformedTag { line, .. }) => assert_eq!(line, 2),
        other => return Err(format!("Esperado MalformedTag, obtido: {other:?}").into()),
    }

    // URI ausente
    let manifest_missing_uri = "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:10.0,\n";
    match parse_hls_playlist(manifest_missing_uri) {
        Err(HlsParseError::MissingUri { line }) => assert_eq!(line, 3),
        other => return Err(format!("Esperado MissingUri, obtido: {other:?}").into()),
    }

    Ok(())
}

#[test]
fn test_hls_parse_error_to_savor_error() {
    let parse_err = HlsParseError::InvalidHeader;
    let savor_err: savor_domain::errors::SavorError = parse_err.into();
    assert_eq!(savor_err.code.as_str(), "HLS_PARSE_ERROR");
}
