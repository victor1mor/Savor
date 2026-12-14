use savor_domain::SavorError;
use savor_media::dash::parser::parse_mpd;
use savor_media::dash::selector::{
    generate_dash_multi_period_segments, select_dash_multi_period_representations,
    DashSelectionCriteria,
};

#[test]
fn test_multi_period_mpd_parsing_and_selection() -> Result<(), Box<dyn std::error::Error>> {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT30S">
  <BaseURL>https://cdn.example.com/dash/</BaseURL>
  <Period id="period_1" start="PT0S" duration="PT10S">
    <AdaptationSet id="1" mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1000" initialization="p1/init.mp4" media="p1/seg_$Number$.m4s" duration="5000" startNumber="1" />
      <Representation id="v_1080p_p1" bandwidth="5000000" width="1920" height="1080" />
      <Representation id="v_720p_p1" bandwidth="2500000" width="1280" height="720" />
    </AdaptationSet>
    <AdaptationSet id="2" mimeType="audio/mp4" contentType="audio" lang="en">
      <SegmentTemplate timescale="1000" initialization="p1/audio_init.mp4" media="p1/audio_seg_$Number$.m4s" duration="5000" startNumber="1" />
      <Representation id="a_128k_p1" bandwidth="128000" audioSamplingRate="44100" />
    </AdaptationSet>
  </Period>
  <Period id="period_2" start="PT10S" duration="PT20S">
    <AdaptationSet id="1" mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1000" initialization="p2/init.mp4" media="p2/seg_$Number$.m4s" duration="5000" startNumber="10" />
      <Representation id="v_1080p_p2" bandwidth="5000000" width="1920" height="1080" />
    </AdaptationSet>
    <AdaptationSet id="2" mimeType="audio/mp4" contentType="audio" lang="en">
      <SegmentTemplate timescale="1000" initialization="p2/audio_init.mp4" media="p2/audio_seg_$Number$.m4s" duration="5000" startNumber="10" />
      <Representation id="a_128k_p2" bandwidth="128000" audioSamplingRate="44100" />
    </AdaptationSet>
  </Period>
</MPD>"#;

    let mpd = parse_mpd(xml)?;
    assert_eq!(mpd.periods.len(), 2);
    assert_eq!(mpd.periods[0].id.as_deref(), Some("period_1"));
    assert_eq!(mpd.periods[1].id.as_deref(), Some("period_2"));

    let criteria = DashSelectionCriteria::default();
    let multi_sel = select_dash_multi_period_representations(&mpd, &criteria, None)?;

    assert_eq!(multi_sel.period_selections.len(), 2);

    // Período 1
    let p1_sel = &multi_sel.period_selections[0];
    assert_eq!(p1_sel.period_index, 0);
    assert_eq!(p1_sel.period_id.as_deref(), Some("period_1"));
    let p1_v = p1_sel
        .video_representation
        .as_ref()
        .ok_or("p1 video rep missing")?;
    assert_eq!(p1_v.id, "v_1080p_p1");

    // Período 2
    let p2_sel = &multi_sel.period_selections[1];
    assert_eq!(p2_sel.period_index, 1);
    assert_eq!(p2_sel.period_id.as_deref(), Some("period_2"));
    let p2_v = p2_sel
        .video_representation
        .as_ref()
        .ok_or("p2 video rep missing")?;
    assert_eq!(p2_v.id, "v_1080p_p2");

    Ok(())
}

#[test]
fn test_multi_period_segment_generation_and_order_preservation(
) -> Result<(), Box<dyn std::error::Error>> {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static">
  <BaseURL>https://cdn.example.com/dash/</BaseURL>
  <Period id="p1" start="PT0S" duration="PT10S">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1000" initialization="p1/init.mp4" media="p1/seg_$Number$.m4s" duration="5000" startNumber="1" />
      <Representation id="v1" bandwidth="2000000" width="1280" height="720" />
    </AdaptationSet>
  </Period>
  <Period id="p2" start="PT10S" duration="PT15S">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1000" initialization="p2/init.mp4" media="p2/seg_$Number$.m4s" duration="5000" startNumber="1" />
      <Representation id="v2" bandwidth="2000000" width="1280" height="720" />
    </AdaptationSet>
  </Period>
</MPD>"#;

    let mpd = parse_mpd(xml)?;
    let criteria = DashSelectionCriteria::default();
    let multi_sel = select_dash_multi_period_representations(&mpd, &criteria, None)?;

    let video_multi_segments = generate_dash_multi_period_segments(&mpd, &multi_sel, true, None);

    // Period 1: 1 init + 2 mídia (5s cada) = 3 segs
    // Period 2: 1 init + 3 mídia (5s cada) = 4 segs
    // Total = 7 segs
    assert_eq!(video_multi_segments.segments.len(), 7);

    // Testar ordenação dos períodos
    let seg_period_indices: Vec<usize> = video_multi_segments
        .segments
        .iter()
        .map(|s| s.period_index)
        .collect();
    assert_eq!(seg_period_indices, vec![0, 0, 0, 1, 1, 1, 1]);

    // Testar init segments
    assert!(video_multi_segments.segments[0].is_init);
    assert_eq!(
        video_multi_segments.segments[0].url,
        "https://cdn.example.com/dash/p1/init.mp4"
    );

    assert!(video_multi_segments.segments[3].is_init);
    assert_eq!(
        video_multi_segments.segments[3].url,
        "https://cdn.example.com/dash/p2/init.mp4"
    );

    // Testar timestamps do Período 1 (começando em 0.0s)
    let p1_m1 = &video_multi_segments.segments[1];
    let p1_m2 = &video_multi_segments.segments[2];
    assert_eq!(p1_m1.start_secs, 0.0);
    assert_eq!(p1_m1.duration_secs, 5.0);
    assert_eq!(p1_m2.start_secs, 5.0);
    assert_eq!(p1_m2.duration_secs, 5.0);

    // Testar timestamps do Período 2 (começando em 10.0s offset)
    let p2_m1 = &video_multi_segments.segments[4];
    let p2_m2 = &video_multi_segments.segments[5];
    let p2_m3 = &video_multi_segments.segments[6];
    assert_eq!(p2_m1.start_secs, 10.0);
    assert_eq!(p2_m1.duration_secs, 5.0);
    assert_eq!(p2_m2.start_secs, 15.0);
    assert_eq!(p2_m2.duration_secs, 5.0);
    assert_eq!(p2_m3.start_secs, 20.0);
    assert_eq!(p2_m3.duration_secs, 5.0);

    // Duração total acumulada (10s + 15s = 25s)
    assert_eq!(video_multi_segments.total_duration_secs, 25.0);

    Ok(())
}

#[test]
fn test_multi_period_unsupported_drm_rejection() -> Result<(), Box<dyn std::error::Error>> {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static">
  <Period id="p1">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="v1" bandwidth="1000000" />
    </AdaptationSet>
  </Period>
  <Period id="p2">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <ContentProtection schemeIdUri="urn:uuid:edef8ba7-79a6-4ace-a3c8-27dcd51d21ed" />
      <Representation id="v2" bandwidth="1000000" />
    </AdaptationSet>
  </Period>
</MPD>"#;

    let mpd = parse_mpd(xml)?;
    let criteria = DashSelectionCriteria::default();
    let res = select_dash_multi_period_representations(&mpd, &criteria, None);

    assert!(res.is_err());
    if let Err(SavorError { code, .. }) = res {
        assert_eq!(code.as_str(), "DASH_DRM_UNSUPPORTED");
    }

    Ok(())
}
