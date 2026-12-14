use savor_domain::{FormatPolicy, SavorError};
use savor_media::dash::{parse_mpd, select_dash_representation, DashSelectionCriteria};

#[test]
fn test_dash_representation_selection_and_base_url_hierarchical_resolution(
) -> Result<(), SavorError> {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT100S">
  <BaseURL>http://media.example.com/base/</BaseURL>
  <Period id="p0" start="PT0S" duration="PT100S">
    <BaseURL>period0/</BaseURL>
    <AdaptationSet id="1" mimeType="video/mp4" contentType="video">
      <BaseURL>video/</BaseURL>
      <Representation id="v4k" bandwidth="15000000" width="3840" height="2160" frameRate="60" codecs="av01.0.12M.08">
        <BaseURL>4k.mp4</BaseURL>
      </Representation>
      <Representation id="v1080p" bandwidth="5000000" width="1920" height="1080" frameRate="60" codecs="avc1.64002a">
        <BaseURL>1080p.mp4</BaseURL>
      </Representation>
      <Representation id="v720p" bandwidth="2000000" width="1280" height="720" frameRate="30" codecs="avc1.4d401f">
        <BaseURL>720p.mp4</BaseURL>
      </Representation>
    </AdaptationSet>
    <AdaptationSet id="2" mimeType="audio/mp4" contentType="audio" lang="pt-BR">
      <BaseURL>audio/</BaseURL>
      <Representation id="a_pt_256k" bandwidth="256000" audioSamplingRate="48000" codecs="mp4a.40.2">
        <BaseURL>pt_256k.mp4</BaseURL>
      </Representation>
      <Representation id="a_pt_128k" bandwidth="128000" audioSamplingRate="44100" codecs="mp4a.40.2">
        <BaseURL>pt_128k.mp4</BaseURL>
      </Representation>
    </AdaptationSet>
    <AdaptationSet id="3" mimeType="audio/mp4" contentType="audio" lang="en">
      <BaseURL>audio/</BaseURL>
      <Representation id="a_en_192k" bandwidth="192000" audioSamplingRate="48000" codecs="mp4a.40.2">
        <BaseURL>en_192k.mp4</BaseURL>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;

    let mpd = parse_mpd(xml).map_err(|e| e.to_savor_error())?;

    // 1. Teste de seleção BestQuality (sem restrição) -> 4K + Áudio pt 256k
    let criteria_best = DashSelectionCriteria {
        preferred_language: Some("pt".to_string()),
        ..Default::default()
    };
    let sel_best = select_dash_representation(&mpd, &criteria_best, None)?;

    let v_best = sel_best
        .video_representation
        .ok_or_else(|| SavorError::format("TEST_ERR", "video_representation missing"))?;
    let v_base = sel_best
        .video_base_url
        .ok_or_else(|| SavorError::format("TEST_ERR", "video_base_url missing"))?;
    let a_best = sel_best
        .audio_representation
        .ok_or_else(|| SavorError::format("TEST_ERR", "audio_representation missing"))?;
    let a_base = sel_best
        .audio_base_url
        .ok_or_else(|| SavorError::format("TEST_ERR", "audio_base_url missing"))?;

    assert_eq!(v_best.id, "v4k");
    assert_eq!(v_base, "http://media.example.com/base/period0/video/4k.mp4");
    assert_eq!(a_best.id, "a_pt_256k");
    assert_eq!(
        a_base,
        "http://media.example.com/base/period0/audio/pt_256k.mp4"
    );

    // 2. Teste de seleção com limite de altura <= 1080 -> 1080p
    let criteria_1080p = DashSelectionCriteria {
        max_height: Some(1080),
        preferred_language: Some("pt".to_string()),
        ..Default::default()
    };
    let sel_1080p = select_dash_representation(&mpd, &criteria_1080p, None)?;
    let v_1080p = sel_1080p
        .video_representation
        .ok_or_else(|| SavorError::format("TEST_ERR", "video_representation missing"))?;
    let v_1080p_base = sel_1080p
        .video_base_url
        .ok_or_else(|| SavorError::format("TEST_ERR", "video_base_url missing"))?;

    assert_eq!(v_1080p.id, "v1080p");
    assert_eq!(
        v_1080p_base,
        "http://media.example.com/base/period0/video/1080p.mp4"
    );

    // 3. Teste de seleção de idioma de áudio 'en' -> en_192k
    let criteria_en = DashSelectionCriteria {
        preferred_language: Some("en".to_string()),
        ..Default::default()
    };
    let sel_en = select_dash_representation(&mpd, &criteria_en, None)?;
    let a_en = sel_en
        .audio_representation
        .ok_or_else(|| SavorError::format("TEST_ERR", "audio_representation missing"))?;
    let a_en_base = sel_en
        .audio_base_url
        .ok_or_else(|| SavorError::format("TEST_ERR", "audio_base_url missing"))?;

    assert_eq!(a_en.id, "a_en_192k");
    assert_eq!(
        a_en_base,
        "http://media.example.com/base/period0/audio/en_192k.mp4"
    );

    // 4. Teste de seleção de menor qualidade via CustomSelector("worst") -> 720p
    let criteria_worst = DashSelectionCriteria {
        format_policy: FormatPolicy::CustomSelector("worst".to_string()),
        ..Default::default()
    };
    let sel_worst = select_dash_representation(&mpd, &criteria_worst, None)?;
    let v_worst = sel_worst
        .video_representation
        .ok_or_else(|| SavorError::format("TEST_ERR", "video_representation missing"))?;
    let v_worst_base = sel_worst
        .video_base_url
        .ok_or_else(|| SavorError::format("TEST_ERR", "video_base_url missing"))?;

    assert_eq!(v_worst.id, "v720p");
    assert_eq!(
        v_worst_base,
        "http://media.example.com/base/period0/video/720p.mp4"
    );

    Ok(())
}

#[test]
fn test_dash_representation_absolute_base_url_override() -> Result<(), SavorError> {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static">
  <BaseURL>http://cdn-origin.com/vod/</BaseURL>
  <Period id="p1">
    <AdaptationSet id="1" contentType="video">
      <Representation id="v1" bandwidth="1000000" width="1280" height="720">
        <BaseURL>https://cdn-fast.cdn.com/override/video.mp4</BaseURL>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;

    let mpd = parse_mpd(xml).map_err(|e| e.to_savor_error())?;
    let sel = select_dash_representation(&mpd, &DashSelectionCriteria::default(), None)?;
    let v1 = sel
        .video_representation
        .ok_or_else(|| SavorError::format("TEST_ERR", "video_representation missing"))?;
    let v1_base = sel
        .video_base_url
        .ok_or_else(|| SavorError::format("TEST_ERR", "video_base_url missing"))?;

    assert_eq!(v1.id, "v1");
    assert_eq!(v1_base, "https://cdn-fast.cdn.com/override/video.mp4");

    Ok(())
}

#[test]
fn test_dash_drm_unsupported_representation_rejection() -> Result<(), SavorError> {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static">
  <Period id="p1">
    <AdaptationSet id="1" contentType="video">
      <ContentProtection schemeIdUri="urn:uuid:edef8ba7-79a6-4ace-a3c8-27dcd51d21ed" value="Widevine"/>
      <Representation id="v1_drm" bandwidth="1000000" width="1280" height="720"/>
    </AdaptationSet>
  </Period>
</MPD>"#;

    let mpd = parse_mpd(xml).map_err(|e| e.to_savor_error())?;
    let res = select_dash_representation(&mpd, &DashSelectionCriteria::default(), None);

    match res {
        Ok(_) => Err(SavorError::format("TEST_ERR", "Expected DRM error")),
        Err(err) => {
            assert_eq!(err.code.as_str(), "DASH_DRM_UNSUPPORTED");
            Ok(())
        }
    }
}
