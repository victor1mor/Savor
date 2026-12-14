use savor_media::dash::model::{
    DashAdaptationSet, DashPeriod, DashRepresentation, DashSegmentTemplate, SegmentTimelineEntry,
};
use savor_media::dash::parser::parse_mpd;

#[test]
fn test_dash_url_template_formatting() {
    let rep_id = "video_1080p";
    let bandwidth = 5_000_000u64;

    // $RepresentationID$ e $Number%05d$
    let tmpl = "$RepresentationID$/segment_$Number%05d$.m4s";
    let res = DashSegmentTemplate::format_url_template(tmpl, rep_id, bandwidth, Some(7), None);
    assert_eq!(res, "video_1080p/segment_00007.m4s");

    // $Bandwidth$ e $Time%09d$
    let tmpl2 = "stream_$Bandwidth$/chunk_$Time%09d$.m4s";
    let res2 =
        DashSegmentTemplate::format_url_template(tmpl2, rep_id, bandwidth, None, Some(90000));
    assert_eq!(res2, "stream_5000000/chunk_000090000.m4s");

    // Escape $$
    let tmpl3 = "$$RepresentationID$$/$Number$.mp4";
    let res3 = DashSegmentTemplate::format_url_template(tmpl3, rep_id, bandwidth, Some(1), None);
    assert_eq!(res3, "$RepresentationID$/1.mp4");
}

#[test]
fn test_mpd_parser_with_segment_template_and_timeline() -> Result<(), Box<dyn std::error::Error>> {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT30S">
  <BaseURL>https://cdn.example.com/media/</BaseURL>
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1000" initialization="$RepresentationID$/init.mp4" media="$RepresentationID$/seg_$Number$.m4s" startNumber="100">
        <SegmentTimeline>
          <S t="0" d="2000" r="2" />
          <S d="4000" r="0" />
        </SegmentTimeline>
      </SegmentTemplate>
      <Representation id="1080p" bandwidth="4000000" width="1920" height="1080" />
    </AdaptationSet>
  </Period>
</MPD>"#;

    let mpd = parse_mpd(xml)?;
    assert_eq!(mpd.periods.len(), 1);
    let period = &mpd.periods[0];
    let aset = &period.adaptation_sets[0];
    let rep = &aset.representations[0];

    let tmpl = rep
        .resolve_segment_template(aset, period)
        .ok_or("SegmentTemplate não encontrado")?;
    assert_eq!(tmpl.timescale, 1000);
    assert_eq!(tmpl.start_number, 100);
    assert_eq!(
        tmpl.initialization.as_deref(),
        Some("$RepresentationID$/init.mp4")
    );

    let timeline = tmpl
        .segment_timeline
        .as_ref()
        .ok_or("SegmentTimeline ausente")?;
    assert_eq!(timeline.entries.len(), 2);
    assert_eq!(
        timeline.entries[0],
        SegmentTimelineEntry {
            t: Some(0),
            d: 2000,
            r: 2
        }
    );
    assert_eq!(
        timeline.entries[1],
        SegmentTimelineEntry {
            t: None,
            d: 4000,
            r: 0
        }
    );

    let effective_base_url = rep.resolve_base_url(
        Some("https://cdn.example.com/manifest.mpd"),
        mpd.base_url.as_deref(),
        period.base_url.as_deref(),
        aset.base_url.as_deref(),
    );

    let segments = tmpl.generate_segments(
        rep,
        &effective_base_url,
        mpd.media_presentation_duration_secs,
    );

    // 1 init + (3 repetições de 2s) + (1 segmento de 4s) = 5 segmentos
    assert_eq!(segments.len(), 5);

    // Init segment
    assert!(segments[0].is_init);
    assert_eq!(
        segments[0].url,
        "https://cdn.example.com/media/1080p/init.mp4"
    );

    // Media segment 1
    assert_eq!(segments[1].number, 100);
    assert_eq!(
        segments[1].url,
        "https://cdn.example.com/media/1080p/seg_100.m4s"
    );
    assert_eq!(segments[1].start_secs, 0.0);
    assert_eq!(segments[1].duration_secs, 2.0);

    // Media segment 2
    assert_eq!(segments[2].number, 101);
    assert_eq!(segments[2].start_secs, 2.0);
    assert_eq!(segments[2].duration_secs, 2.0);

    // Media segment 3
    assert_eq!(segments[3].number, 102);
    assert_eq!(segments[3].start_secs, 4.0);
    assert_eq!(segments[3].duration_secs, 2.0);

    // Media segment 4 (d=4000)
    assert_eq!(segments[4].number, 103);
    assert_eq!(segments[4].start_secs, 6.0);
    assert_eq!(segments[4].duration_secs, 4.0);

    Ok(())
}

#[test]
fn test_dash_segment_generation_with_fixed_duration() -> Result<(), Box<dyn std::error::Error>> {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT10S">
  <Period id="p1">
    <AdaptationSet mimeType="audio/mp4" contentType="audio">
      <Representation id="audio_en" bandwidth="128000">
        <SegmentTemplate timescale="10" duration="20" media="audio_$Number$.mp4" startNumber="1" />
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;

    let mpd = parse_mpd(xml)?;
    let period = &mpd.periods[0];
    let aset = &period.adaptation_sets[0];
    let rep = &aset.representations[0];

    let tmpl = rep
        .resolve_segment_template(aset, period)
        .ok_or("SegmentTemplate ausente na representação")?;

    let segments = tmpl.generate_segments(
        rep,
        "https://example.com/dash/",
        mpd.media_presentation_duration_secs,
    );

    // Duração total = 10s, cada segmento = 20/10 = 2s. Total = 5 segmentos de mídia (sem init)
    assert_eq!(segments.len(), 5);
    assert_eq!(segments[0].number, 1);
    assert_eq!(segments[0].url, "https://example.com/dash/audio_1.mp4");
    assert_eq!(segments[0].start_secs, 0.0);
    assert_eq!(segments[0].duration_secs, 2.0);

    assert_eq!(segments[4].number, 5);
    assert_eq!(segments[4].url, "https://example.com/dash/audio_5.mp4");
    assert_eq!(segments[4].start_secs, 8.0);
    assert_eq!(segments[4].duration_secs, 2.0);

    Ok(())
}

#[test]
fn test_segment_template_cascading_inheritance() -> Result<(), Box<dyn std::error::Error>> {
    let tmpl_period = DashSegmentTemplate {
        media: Some("period_$Number$.m4s".to_string()),
        initialization: None,
        timescale: 1000,
        duration: Some(2000),
        start_number: 1,
        presentation_time_offset: None,
        segment_timeline: None,
    };

    let tmpl_rep = DashSegmentTemplate {
        media: Some("rep_$Number$.m4s".to_string()),
        initialization: None,
        timescale: 1000,
        duration: Some(1000),
        start_number: 1,
        presentation_time_offset: None,
        segment_timeline: None,
    };

    let period = DashPeriod {
        id: Some("p0".to_string()),
        start_secs: None,
        duration_secs: None,
        base_url: None,
        adaptation_sets: vec![],
        segment_template: Some(tmpl_period),
        segment_list: None,
        segment_base: None,
    };

    let aset = DashAdaptationSet {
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
        id: "rep1".to_string(),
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

    // Caso 1: Herdado do Period
    let resolved1 = rep
        .resolve_segment_template(&aset, &period)
        .ok_or("Falha ao resolver do period")?;
    assert_eq!(resolved1.media.as_deref(), Some("period_$Number$.m4s"));

    // Caso 2: Sobrescrito pelo Rep
    let mut rep_override = rep.clone();
    rep_override.segment_template = Some(tmpl_rep);
    let resolved2 = rep_override
        .resolve_segment_template(&aset, &period)
        .ok_or("Falha ao resolver do rep")?;
    assert_eq!(resolved2.media.as_deref(), Some("rep_$Number$.m4s"));

    Ok(())
}
