use savor_media::dash::model::{
    DashByteRange, DashInitialization, DashRepresentation, DashSegmentBase, DashSegmentList,
};
use savor_media::dash::parser::{parse_byte_range, parse_mpd};

#[test]
fn test_dash_byte_range_methods_and_parsing() -> Result<(), Box<dyn std::error::Error>> {
    let range1 = parse_byte_range("0-499").ok_or("Falha ao analisar 0-499")?;
    assert_eq!(range1, DashByteRange { start: 0, end: 499 });
    assert_eq!(range1.length(), 500);
    assert_eq!(range1.to_range_header(), "bytes=0-499");

    let range2 = parse_byte_range(" 1000 - 1999 ").ok_or("Falha ao analisar 1000 - 1999")?;
    assert_eq!(
        range2,
        DashByteRange {
            start: 1000,
            end: 1999
        }
    );
    assert_eq!(range2.length(), 1000);
    assert_eq!(range2.to_range_header(), "bytes=1000-1999");

    assert!(parse_byte_range("invalid").is_none());
    assert!(parse_byte_range("500-100").is_none()); // start > end

    Ok(())
}

#[test]
fn test_mpd_parser_with_segment_list_and_byte_ranges() -> Result<(), Box<dyn std::error::Error>> {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT30S">
  <BaseURL>https://cdn.example.com/dash/</BaseURL>
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="1080p" bandwidth="5000000" width="1920" height="1080">
        <SegmentList timescale="1000" duration="5000" startNumber="1">
          <Initialization sourceURL="init_1080p.mp4" range="0-719" />
          <SegmentURL media="seg_1.m4s" mediaRange="720-100719" />
          <SegmentURL media="seg_2.m4s" mediaRange="100720-200719" />
          <SegmentURL media="seg_3.m4s" mediaRange="200720-300719" />
        </SegmentList>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;

    let mpd = parse_mpd(xml)?;
    assert_eq!(mpd.periods.len(), 1);
    let period = &mpd.periods[0];
    let aset = &period.adaptation_sets[0];
    let rep = &aset.representations[0];

    let seg_list = rep
        .resolve_segment_list(aset, period)
        .ok_or("SegmentList ausente")?;

    assert_eq!(seg_list.timescale, 1000);
    assert_eq!(seg_list.duration, Some(5000));
    assert_eq!(seg_list.start_number, 1);

    let init = seg_list
        .initialization
        .as_ref()
        .ok_or("Initialization ausente")?;
    assert_eq!(init.source_url.as_deref(), Some("init_1080p.mp4"));
    assert_eq!(init.range, Some(DashByteRange { start: 0, end: 719 }));

    assert_eq!(seg_list.segment_urls.len(), 3);
    assert_eq!(seg_list.segment_urls[0].media.as_deref(), Some("seg_1.m4s"));
    assert_eq!(
        seg_list.segment_urls[0].media_range,
        Some(DashByteRange {
            start: 720,
            end: 100719
        })
    );

    let effective_base_url = rep.resolve_base_url(
        Some("https://cdn.example.com/manifest.mpd"),
        mpd.base_url.as_deref(),
        period.base_url.as_deref(),
        aset.base_url.as_deref(),
    );

    let segments = rep.resolve_segments(
        aset,
        period,
        &effective_base_url,
        mpd.media_presentation_duration_secs,
    );

    // 1 segmento de inicialização + 3 segmentos de mídia = 4 segmentos
    assert_eq!(segments.len(), 4);

    // Segmento Init
    assert!(segments[0].is_init);
    assert_eq!(
        segments[0].url,
        "https://cdn.example.com/dash/init_1080p.mp4"
    );
    assert_eq!(
        segments[0].byte_range,
        Some(DashByteRange { start: 0, end: 719 })
    );

    // Segmento Mídia 1
    assert_eq!(segments[1].number, 1);
    assert_eq!(segments[1].url, "https://cdn.example.com/dash/seg_1.m4s");
    assert_eq!(segments[1].start_secs, 0.0);
    assert_eq!(segments[1].duration_secs, 5.0);
    assert_eq!(
        segments[1].byte_range,
        Some(DashByteRange {
            start: 720,
            end: 100719
        })
    );

    // Segmento Mídia 3
    assert_eq!(segments[3].number, 3);
    assert_eq!(segments[3].url, "https://cdn.example.com/dash/seg_3.m4s");
    assert_eq!(segments[3].start_secs, 10.0);
    assert_eq!(segments[3].duration_secs, 5.0);
    assert_eq!(
        segments[3].byte_range,
        Some(DashByteRange {
            start: 200720,
            end: 300719
        })
    );

    Ok(())
}

#[test]
fn test_mpd_parser_with_segment_base_single_file() -> Result<(), Box<dyn std::error::Error>> {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static">
  <Period id="p0">
    <AdaptationSet mimeType="audio/mp4" contentType="audio">
      <Representation id="a1" bandwidth="128000">
        <BaseURL>audio_single.mp4</BaseURL>
        <SegmentBase timescale="1000" indexRange="0-499">
          <Initialization range="500-999" />
        </SegmentBase>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;

    let mpd = parse_mpd(xml)?;
    let period = &mpd.periods[0];
    let aset = &period.adaptation_sets[0];
    let rep = &aset.representations[0];

    let seg_base: &DashSegmentBase = rep
        .resolve_segment_base(aset, period)
        .ok_or("SegmentBase ausente")?;

    assert_eq!(
        seg_base.index_range,
        Some(DashByteRange { start: 0, end: 499 })
    );
    assert_eq!(
        seg_base.initialization,
        Some(DashInitialization {
            source_url: None,
            range: Some(DashByteRange {
                start: 500,
                end: 999
            })
        })
    );

    let effective_base_url = rep.resolve_base_url(
        Some("https://cdn.example.com/manifest.mpd"),
        mpd.base_url.as_deref(),
        period.base_url.as_deref(),
        aset.base_url.as_deref(),
    );

    let segments = rep.resolve_segments(aset, period, &effective_base_url, None);

    assert_eq!(segments.len(), 2);
    assert!(segments[0].is_init);
    assert_eq!(segments[0].url, "https://cdn.example.com/audio_single.mp4");
    assert_eq!(
        segments[0].byte_range,
        Some(DashByteRange {
            start: 500,
            end: 999
        })
    );

    assert!(!segments[1].is_init);
    assert_eq!(segments[1].url, "https://cdn.example.com/audio_single.mp4");

    Ok(())
}

#[test]
fn test_segment_list_cascading_inheritance() -> Result<(), Box<dyn std::error::Error>> {
    let list_period = DashSegmentList {
        timescale: 1000,
        duration: Some(2000),
        start_number: 1,
        initialization: None,
        segment_urls: vec![],
    };

    let period = savor_media::dash::model::DashPeriod {
        id: Some("p0".to_string()),
        start_secs: None,
        duration_secs: None,
        base_url: None,
        adaptation_sets: vec![],
        segment_template: None,
        segment_list: Some(list_period),
        segment_base: None,
    };

    let aset = savor_media::dash::model::DashAdaptationSet {
        id: Some(1),
        mime_type: None,
        content_type: None,
        lang: None,
        base_url: None,
        content_protections: vec![],
        representations: vec![],
        segment_template: None,
        segment_list: None,
        segment_base: None,
    };

    let rep = DashRepresentation {
        id: "r1".to_string(),
        bandwidth: 1000,
        width: None,
        height: None,
        frame_rate: None,
        codecs: None,
        audio_sampling_rate: None,
        mime_type: None,
        base_url: None,
        content_protections: vec![],
        segment_template: None,
        segment_list: None,
        segment_base: None,
    };

    let resolved = rep
        .resolve_segment_list(&aset, &period)
        .ok_or("Falha ao resolver SegmentList do Period")?;
    assert_eq!(resolved.duration, Some(2000));

    Ok(())
}
