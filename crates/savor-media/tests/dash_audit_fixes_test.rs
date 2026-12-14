//! Testes de regressão dos defeitos de DASH apontados na auditoria (achados 1 a 12).
//!
//! Todos rodam sem rede: o MPD é texto fixo e só se confere o plano de segmentos gerado.

use std::time::{Duration, UNIX_EPOCH};

use savor_media::dash::model::{DashSegment, MpdDocument};
use savor_media::dash::parser::{decode_xml_entities, parse_iso_datetime_epoch_secs, parse_mpd};
use savor_media::dash::selector::{
    dash_period_timings, generate_dash_multi_period_segments,
    generate_dash_multi_period_segments_at, select_dash_multi_period_representations,
    select_dash_representation, DashSelectionCriteria,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const MANIFEST_URL: &str = "https://cdn.example.com/path/manifest.mpd";

/// Faz o caminho real do downloader: parse -> seleção multi-período -> plano de segmentos.
fn plan(
    xml: &str,
    is_video: bool,
) -> Result<(MpdDocument, Vec<DashSegment>), Box<dyn std::error::Error>> {
    let mpd = parse_mpd(xml)?;
    let sel = select_dash_multi_period_representations(
        &mpd,
        &DashSelectionCriteria::default(),
        Some(MANIFEST_URL),
    )?;
    let segs = generate_dash_multi_period_segments(&mpd, &sel, is_video, Some(MANIFEST_URL));
    Ok((mpd, segs.segments))
}

fn media(segs: &[DashSegment]) -> Vec<&DashSegment> {
    segs.iter().filter(|s| !s.is_init).collect()
}

// ─── Achado 1: SegmentTimeline com r="-1" ────────────────────────────────────────────────────

#[test]
fn achado01_timeline_r_negativo_repete_ate_fim_do_periodo() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT10S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1000" media="v_$Time$.m4s">
        <SegmentTimeline><S t="0" d="2000" r="-1" /></SegmentTimeline>
      </SegmentTemplate>
      <Representation id="v" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    let m = media(&segs);
    assert_eq!(m.len(), 5, "10 s / 2 s = 5 segmentos");
    assert_eq!(m[4].url, "https://cdn.example.com/path/v_8000.m4s");
    assert_eq!(m[4].start_secs, 8.0);
    Ok(())
}

#[test]
fn achado01_timeline_r_negativo_repete_ate_o_proximo_s_t() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT10S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1000" media="v_$Number$.m4s" startNumber="1">
        <SegmentTimeline>
          <S t="0" d="1000" r="-1" />
          <S t="4000" d="2000" r="2" />
        </SegmentTimeline>
      </SegmentTemplate>
      <Representation id="v" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    let m = media(&segs);
    let starts: Vec<f64> = m.iter().map(|s| s.start_secs).collect();
    assert_eq!(starts, vec![0.0, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0]);
    let numbers: Vec<u64> = m.iter().map(|s| s.number).collect();
    assert_eq!(numbers, vec![1, 2, 3, 4, 5, 6, 7]);
    Ok(())
}

// ─── Achado 2: BaseURL relativo repetido em cada nível ────────────────────────────────────────

#[test]
fn achado02_base_url_relativo_entra_uma_vez_so() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT4S">
  <BaseURL>dash/</BaseURL>
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="v" bandwidth="1000" width="640" height="360">
        <BaseURL>video.mp4</BaseURL>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    assert_eq!(segs.len(), 1);
    assert_eq!(segs[0].url, "https://cdn.example.com/path/dash/video.mp4");
    Ok(())
}

#[test]
fn achado02_base_url_relativo_nao_repete_com_segment_template() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT4S">
  <BaseURL>dash/</BaseURL>
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1" duration="2" startNumber="1" media="seg_$Number$.m4s" />
      <Representation id="v" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    assert_eq!(segs.len(), 2);
    assert_eq!(segs[0].url, "https://cdn.example.com/path/dash/seg_1.m4s");
    Ok(())
}

#[test]
fn achado02_base_url_do_mpd_e_do_periodo_nao_pega_o_da_representation() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT4S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="v" bandwidth="1000" width="640" height="360">
        <BaseURL>sub/video.mp4</BaseURL>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let mpd = parse_mpd(xml)?;
    assert_eq!(mpd.base_url, None, "o MPD não tem BaseURL próprio");
    assert_eq!(
        mpd.periods[0].base_url, None,
        "o Period não tem BaseURL próprio"
    );
    assert_eq!(mpd.periods[0].adaptation_sets[0].base_url, None);
    let (_, segs) = plan(xml, true)?;
    assert_eq!(segs[0].url, "https://cdn.example.com/path/sub/video.mp4");
    Ok(())
}

// ─── Achado 3: entidades XML ─────────────────────────────────────────────────────────────────

#[test]
fn achado03_entidades_xml_decodificadas_em_base_url_e_media() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT2S">
  <BaseURL>https://cdn.example.com/v/?a=1&amp;b=2</BaseURL>
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1" duration="2" startNumber="1" initialization="init.mp4?sig=x&amp;exp=1&#38;k=&#x26;" media="s_$Number$.m4s?sig=y&amp;exp=2&lt;&gt;&quot;&apos;" />
      <Representation id="v" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
</MPD>"#;
    let mpd = parse_mpd(xml)?;
    assert_eq!(
        mpd.base_url.as_deref(),
        Some("https://cdn.example.com/v/?a=1&b=2")
    );
    let tmpl = mpd.periods[0].adaptation_sets[0]
        .segment_template
        .as_ref()
        .ok_or("SegmentTemplate ausente")?;
    assert_eq!(
        tmpl.initialization.as_deref(),
        Some("init.mp4?sig=x&exp=1&k=&")
    );
    assert_eq!(
        tmpl.media.as_deref(),
        Some("s_$Number$.m4s?sig=y&exp=2<>\"'")
    );
    let (_, segs) = plan(xml, true)?;
    assert!(segs[0].url.contains("sig=x&exp=1"), "url: {}", segs[0].url);
    assert!(!segs.iter().any(|s| s.url.contains("&amp;")));
    Ok(())
}

// ─── Achado 4: arredondamento de ponto flutuante ─────────────────────────────────────────────

#[test]
fn achado04_sem_segmento_extra_por_arredondamento() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT30.03S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1000" duration="2002" startNumber="1" media="s_$Number$.m4s" />
      <Representation id="v" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    assert_eq!(media(&segs).len(), 15, "30,03 s / 2,002 s = 15 exatos");
    Ok(())
}

#[test]
fn achado04_sobra_real_continua_gerando_o_ultimo_segmento() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT30.4S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1" duration="2" startNumber="1" media="s_$Number$.m4s" />
      <Representation id="v" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    assert_eq!(media(&segs).len(), 16, "30,4 s / 2 s = 15,2 -> 16");
    Ok(())
}

// ─── Achado 5: multi-período sem Period@duration ─────────────────────────────────────────────

#[test]
fn achado05_duracao_do_periodo_vem_do_inicio_do_proximo() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT30S">
  <Period id="p1" start="PT0S">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1" duration="2" startNumber="1" media="p1_$Number$.m4s" />
      <Representation id="v1" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
  <Period id="p2" start="PT10S">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1" duration="2" startNumber="1" media="p2_$Number$.m4s" />
      <Representation id="v2" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    let p1 = segs.iter().filter(|s| s.period_index == 0).count();
    let p2 = segs.iter().filter(|s| s.period_index == 1).count();
    assert_eq!(p1, 5, "Period 1: 10 s / 2 s");
    assert_eq!(p2, 10, "Period 2 (último): 30 s - 10 s = 20 s / 2 s");
    Ok(())
}

// ─── Achado 6: MPD dinâmico com $Number$ e @duration ─────────────────────────────────────────

#[test]
fn achado06_ao_vivo_gera_os_segmentos_disponiveis_agora_relogio_real() -> TestResult {
    let xml = r#"<MPD type="dynamic" availabilityStartTime="2020-01-01T00:00:00Z" timeShiftBufferDepth="PT30S" minimumUpdatePeriod="PT2S">
  <Period id="p0" start="PT0S">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1" duration="2" startNumber="1" media="live_$Number$.m4s" />
      <Representation id="v" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    let m = media(&segs);
    // Desde 2020 já passaram muito mais de 1000 segmentos de 2 s; o primeiro (n.º 1) expirou.
    assert!(
        m.len() >= 14 && m.len() <= 16,
        "janela de 30 s = ~15 segmentos, veio {}",
        m.len()
    );
    assert!(m[0].number > 1000, "começou em {}", m[0].number);
    Ok(())
}

// ─── Achado 7: SegmentBase com <Initialization range> ────────────────────────────────────────

#[test]
fn achado07_segment_base_nao_baixa_o_cabecalho_duas_vezes() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT10S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="v" bandwidth="1000" width="640" height="360">
        <BaseURL>video.mp4</BaseURL>
        <SegmentBase indexRange="1000-1199">
          <Initialization range="0-999" />
        </SegmentBase>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    assert_eq!(segs.len(), 2);
    assert!(segs[0].is_init);
    assert_eq!(
        segs[0]
            .byte_range
            .as_ref()
            .map(|r| r.to_range_header())
            .as_deref(),
        Some("bytes=0-999")
    );
    assert!(!segs[1].is_init);
    // A mídia continua do byte seguinte ao cabeçalho até o fim do arquivo: cada byte uma vez só.
    assert_eq!(
        segs[1]
            .byte_range
            .as_ref()
            .map(|r| r.to_range_header())
            .as_deref(),
        Some("bytes=1000-")
    );
    Ok(())
}

// ─── Achado 8: miniaturas e legendas escolhidas como vídeo/áudio ─────────────────────────────

#[test]
fn achado08_miniatura_nao_vira_video_e_legenda_nao_vira_audio() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT10S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="video" bandwidth="1000000" width="1280" height="720"><BaseURL>v.mp4</BaseURL></Representation>
    </AdaptationSet>
    <AdaptationSet mimeType="audio/mp4" contentType="audio">
      <Representation id="audio" bandwidth="128000"><BaseURL>a.mp4</BaseURL></Representation>
    </AdaptationSet>
    <AdaptationSet contentType="image" mimeType="image/jpeg">
      <Representation id="thumbs" bandwidth="9000000" width="3200" height="1800"><BaseURL>t.jpg</BaseURL></Representation>
    </AdaptationSet>
    <AdaptationSet contentType="text" mimeType="application/ttml+xml" lang="pt">
      <Representation id="ttml" bandwidth="900000"><BaseURL>s.ttml</BaseURL></Representation>
    </AdaptationSet>
    <AdaptationSet mimeType="text/vtt">
      <Representation id="vtt" bandwidth="800000"><BaseURL>s.vtt</BaseURL></Representation>
    </AdaptationSet>
    <AdaptationSet>
      <Representation id="stpp" codecs="stpp" bandwidth="700000"><BaseURL>s.mp4</BaseURL></Representation>
      <Representation id="wvtt" codecs="wvtt" bandwidth="600000"><BaseURL>w.mp4</BaseURL></Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let mpd = parse_mpd(xml)?;
    let sel = select_dash_multi_period_representations(
        &mpd,
        &DashSelectionCriteria::default(),
        Some(MANIFEST_URL),
    )?;
    let p = &sel.period_selections[0];
    assert_eq!(
        p.video_representation.as_ref().map(|r| r.id.as_str()),
        Some("video")
    );
    assert_eq!(
        p.audio_representation.as_ref().map(|r| r.id.as_str()),
        Some("audio")
    );

    let single = select_dash_representation(&mpd, &DashSelectionCriteria::default(), None)?;
    assert_eq!(
        single.video_representation.map(|r| r.id),
        Some("video".to_string())
    );
    assert_eq!(
        single.audio_representation.map(|r| r.id),
        Some("audio".to_string())
    );
    Ok(())
}

// ─── Achado 9: SegmentList sem @duration / com SegmentTimeline ───────────────────────────────

#[test]
fn achado09_segment_list_sem_duracao_tem_inicios_distintos() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT10S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="v" bandwidth="1000" width="640" height="360">
        <BaseURL>video.mp4</BaseURL>
        <SegmentList>
          <SegmentURL mediaRange="0-99" />
          <SegmentURL mediaRange="100-199" />
          <SegmentURL mediaRange="200-299" />
        </SegmentList>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    let m = media(&segs);
    assert_eq!(m.len(), 3);
    assert!(m[0].start_secs < m[1].start_secs && m[1].start_secs < m[2].start_secs);
    Ok(())
}

#[test]
fn achado09_segment_list_usa_a_segment_timeline() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT7S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="v" bandwidth="1000" width="640" height="360">
        <SegmentList timescale="1000">
          <SegmentTimeline>
            <S t="0" d="2000" r="1" />
            <S d="3000" />
          </SegmentTimeline>
          <SegmentURL media="a.m4s" />
          <SegmentURL media="b.m4s" />
          <SegmentURL media="c.m4s" />
        </SegmentList>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    let m = media(&segs);
    let starts: Vec<f64> = m.iter().map(|s| s.start_secs).collect();
    let durs: Vec<f64> = m.iter().map(|s| s.duration_secs).collect();
    assert_eq!(starts, vec![0.0, 2.0, 4.0]);
    assert_eq!(durs, vec![2.0, 2.0, 3.0]);
    Ok(())
}

// ─── Achado 10: herança de atributos do SegmentTemplate ──────────────────────────────────────

#[test]
fn achado10_segment_template_da_representation_herda_atributos() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT6S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1000" duration="2000" startNumber="7" initialization="init_$RepresentationID$.mp4" media="aset_$Number$.m4s" />
      <Representation id="v" bandwidth="1000" width="640" height="360">
        <SegmentTemplate media="rep_$Number$.m4s" />
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    let urls: Vec<&str> = segs.iter().map(|s| s.url.as_str()).collect();
    assert_eq!(
        urls,
        vec![
            "https://cdn.example.com/path/init_v.mp4",
            "https://cdn.example.com/path/rep_7.m4s",
            "https://cdn.example.com/path/rep_8.m4s",
            "https://cdn.example.com/path/rep_9.m4s",
        ]
    );
    Ok(())
}

#[test]
fn achado10_template_de_um_irmao_nao_vaza_para_outro_adaptation_set() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT4S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="v" bandwidth="1000" width="640" height="360">
        <SegmentTemplate timescale="1" duration="2" startNumber="1" media="v_$Number$.m4s" />
      </Representation>
    </AdaptationSet>
    <AdaptationSet mimeType="audio/mp4" contentType="audio">
      <Representation id="a1" bandwidth="64000">
        <SegmentTemplate timescale="1" duration="2" startNumber="1" media="a1_$Number$.m4s" />
      </Representation>
      <Representation id="a2" bandwidth="128000">
        <BaseURL>a2.mp4</BaseURL>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let mpd = parse_mpd(xml)?;
    assert!(
        mpd.periods[0].segment_template.is_none(),
        "o Period não tem SegmentTemplate próprio"
    );
    assert!(
        mpd.periods[0].adaptation_sets[1].segment_template.is_none(),
        "o AdaptationSet de áudio não tem SegmentTemplate próprio"
    );
    let (_, audio) = plan(xml, false)?;
    assert_eq!(audio.len(), 1);
    assert_eq!(audio[0].url, "https://cdn.example.com/path/a2.mp4");
    Ok(())
}

// ─── Achado 11: ClearKey passa e a saída fica criptografada ──────────────────────────────────

#[test]
fn achado11_clearkey_e_recusado_antes_do_download() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT10S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <ContentProtection schemeIdUri="urn:uuid:e2719d58-a985-4f7c-94a9-73edef116615" />
      <Representation id="v" bandwidth="1000" width="640" height="360"><BaseURL>v.mp4</BaseURL></Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let mpd = parse_mpd(xml)?;
    let multi = select_dash_multi_period_representations(
        &mpd,
        &DashSelectionCriteria::default(),
        Some(MANIFEST_URL),
    );
    let err = multi
        .err()
        .ok_or("ClearKey deveria ser recusado (multi-período)")?;
    assert_eq!(err.code.as_str(), "DASH_DRM_UNSUPPORTED");
    assert!(
        err.user_message.contains("criptografado"),
        "{}",
        err.user_message
    );
    assert!(
        err.user_message.contains("não descriptografa"),
        "{}",
        err.user_message
    );

    let single = select_dash_representation(&mpd, &DashSelectionCriteria::default(), None);
    let err = single
        .err()
        .ok_or("ClearKey deveria ser recusado (um período)")?;
    assert_eq!(err.code.as_str(), "DASH_DRM_UNSUPPORTED");
    Ok(())
}

// ─── Achado 12: AdaptationSet achado pelo id da Representation ───────────────────────────────

#[test]
fn achado12_audio_usa_o_proprio_adaptation_set_mesmo_com_id_repetido() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT4S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <BaseURL>video/</BaseURL>
      <SegmentTemplate timescale="1" duration="2" startNumber="1" media="seg_$Number$.m4s" />
      <Representation id="1" bandwidth="1000000" width="640" height="360" />
    </AdaptationSet>
    <AdaptationSet mimeType="audio/mp4" contentType="audio">
      <BaseURL>audio/</BaseURL>
      <SegmentTemplate timescale="1" duration="2" startNumber="1" media="seg_$Number$.m4s" />
      <Representation id="1" bandwidth="128000" />
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, audio) = plan(xml, false)?;
    assert_eq!(audio.len(), 2);
    assert!(
        audio
            .iter()
            .all(|s| s.url.starts_with("https://cdn.example.com/path/audio/")),
        "{:?}",
        audio.iter().map(|s| &s.url).collect::<Vec<_>>()
    );
    Ok(())
}

// ─── APIs novas: "agora" injetável, datas ISO 8601, tempos de Period, entidades ──────────────

/// 2026-01-01T00:00:00Z em segundos desde a época Unix.
const AST_2026: f64 = 1_767_225_600.0;

fn plan_at(
    xml: &str,
    is_video: bool,
    secs_after_ast: f64,
) -> Result<Vec<DashSegment>, Box<dyn std::error::Error>> {
    let mpd = parse_mpd(xml)?;
    let sel = select_dash_multi_period_representations(
        &mpd,
        &DashSelectionCriteria::default(),
        Some(MANIFEST_URL),
    )?;
    let now = UNIX_EPOCH + Duration::from_secs_f64(AST_2026 + secs_after_ast);
    Ok(
        generate_dash_multi_period_segments_at(&mpd, &sel, is_video, Some(MANIFEST_URL), now)
            .segments,
    )
}

#[test]
fn achado06_data_iso_8601_com_e_sem_fuso() -> TestResult {
    assert_eq!(
        parse_iso_datetime_epoch_secs("2026-01-01T00:00:00Z")?,
        AST_2026
    );
    assert_eq!(
        parse_iso_datetime_epoch_secs("2026-01-01T02:00:00+02:00")?,
        AST_2026
    );
    assert_eq!(
        parse_iso_datetime_epoch_secs("2025-12-31T21:00:00-0300")?,
        AST_2026
    );
    assert_eq!(
        parse_iso_datetime_epoch_secs("2026-01-01T00:00:00")?,
        AST_2026
    );
    assert_eq!(
        parse_iso_datetime_epoch_secs("2026-01-01T00:00:01.5Z")?,
        AST_2026 + 1.5
    );
    assert_eq!(parse_iso_datetime_epoch_secs("1970-01-01T00:00:00Z")?, 0.0);
    assert!(parse_iso_datetime_epoch_secs("ontem").is_err());
    assert!(parse_iso_datetime_epoch_secs("2026-13-01T00:00:00Z").is_err());
    Ok(())
}

#[test]
fn achado06_mpd_dinamico_com_data_invalida_e_erro_e_estatico_ignora() -> TestResult {
    let dynamic = r#"<MPD type="dynamic" availabilityStartTime="x"><Period id="p0" /></MPD>"#;
    assert!(parse_mpd(dynamic).is_err());
    let static_mpd = r#"<MPD type="static" availabilityStartTime="x"><Period id="p0" /></MPD>"#;
    assert_eq!(
        parse_mpd(static_mpd)?.availability_start_time_epoch_secs,
        None
    );
    Ok(())
}

const LIVE_NUMBER_MPD: &str = r#"<MPD type="dynamic" availabilityStartTime="2026-01-01T00:00:00Z" timeShiftBufferDepth="PT10S" suggestedPresentationDelay="PT6S" minimumUpdatePeriod="PT2S">
  <Period id="p0" start="PT0S">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1000" duration="2000" startNumber="1" initialization="init.mp4" media="live_$Number$.m4s" />
      <Representation id="v" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
</MPD>"#;

#[test]
fn achado06_ao_vivo_janela_com_agora_injetado() -> TestResult {
    let mpd = parse_mpd(LIVE_NUMBER_MPD)?;
    assert_eq!(mpd.availability_start_time_epoch_secs, Some(AST_2026));
    assert_eq!(mpd.time_shift_buffer_depth_secs, Some(10.0));
    assert_eq!(mpd.suggested_presentation_delay_secs, Some(6.0));

    // 100,5 s depois do início: 50 segmentos completos; a janela de 10 s guarda os 5 últimos.
    let segs = plan_at(LIVE_NUMBER_MPD, true, 100.5)?;
    assert!(segs[0].is_init);
    let m = media(&segs);
    let numbers: Vec<u64> = m.iter().map(|s| s.number).collect();
    assert_eq!(numbers, vec![46, 47, 48, 49, 50]);
    assert_eq!(m[0].start_secs, 90.0);
    assert_eq!(m[0].url, "https://cdn.example.com/path/live_46.m4s");

    // Antes do início da transmissão: nenhum segmento de mídia.
    let early = plan_at(LIVE_NUMBER_MPD, true, -5.0)?;
    assert!(media(&early).is_empty());
    Ok(())
}

#[test]
fn achado06_ao_vivo_sem_time_shift_usa_janela_padrao_e_respeita_period_start() -> TestResult {
    let xml = r#"<MPD type="dynamic" availabilityStartTime="2026-01-01T00:00:00Z">
  <Period id="p0" start="PT20S">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1" duration="2" startNumber="10" media="n_$Number$.m4s" />
      <Representation id="v" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
</MPD>"#;
    // 80,5 s dentro do Period: 40 segmentos completos; sem timeShiftBufferDepth ficam os 3 últimos.
    let segs = plan_at(xml, true, 100.5)?;
    let m = media(&segs);
    let numbers: Vec<u64> = m.iter().map(|s| s.number).collect();
    assert_eq!(numbers, vec![47, 48, 49]);
    assert_eq!(m[0].start_secs, 20.0 + 74.0);
    Ok(())
}

#[test]
fn achado01_e_06_timeline_r_negativo_ao_vivo_para_no_agora() -> TestResult {
    let xml = r#"<MPD type="dynamic" availabilityStartTime="2026-01-01T00:00:00Z" timeShiftBufferDepth="PT4S">
  <Period id="p0" start="PT0S">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1000" media="t_$Time$_$Number$.m4s" startNumber="1">
        <SegmentTimeline><S t="0" d="2000" r="-1" /></SegmentTimeline>
      </SegmentTemplate>
      <Representation id="v" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
</MPD>"#;
    // 10,5 s: 5 segmentos completos (0 a 8 s); a janela de 4 s começa em 6,5 s.
    let segs = plan_at(xml, true, 10.5)?;
    let urls: Vec<&str> = segs.iter().map(|s| s.url.as_str()).collect();
    assert_eq!(
        urls,
        vec![
            "https://cdn.example.com/path/t_6000_4.m4s",
            "https://cdn.example.com/path/t_8000_5.m4s",
        ]
    );
    Ok(())
}

#[test]
fn achado06_mpd_estatico_ignora_o_agora() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT6S" availabilityStartTime="2026-01-01T00:00:00Z">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <SegmentTemplate timescale="1" duration="2" startNumber="1" media="s_$Number$.m4s" />
      <Representation id="v" bandwidth="1000" width="640" height="360" />
    </AdaptationSet>
  </Period>
</MPD>"#;
    assert_eq!(plan_at(xml, true, 1.0)?.len(), 3);
    assert_eq!(plan_at(xml, true, 1.0e6)?.len(), 3);
    Ok(())
}

#[test]
fn achado05_tempos_efetivos_dos_periodos() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT30S">
  <Period id="a" duration="PT4S" />
  <Period id="b" />
  <Period id="c" start="PT12S" />
</MPD>"#;
    let mpd = parse_mpd(xml)?;
    let t = dash_period_timings(&mpd);
    assert_eq!(
        (t[0].start_secs, t[0].duration_secs),
        (Some(0.0), Some(4.0))
    );
    assert_eq!(
        (t[1].start_secs, t[1].duration_secs),
        (Some(4.0), Some(8.0))
    );
    assert_eq!(
        (t[2].start_secs, t[2].duration_secs),
        (Some(12.0), Some(18.0))
    );
    Ok(())
}

#[test]
fn achado03_decodificador_de_entidades() {
    assert_eq!(decode_xml_entities("a&amp;b"), "a&b");
    assert_eq!(decode_xml_entities("&lt;&gt;&quot;&apos;"), "<>\"'");
    assert_eq!(decode_xml_entities("&#65;&#x42;&#X43;"), "ABC");
    // O que não é entidade válida fica como está.
    assert_eq!(
        decode_xml_entities("a & b &zzz; &#xZZ;"),
        "a & b &zzz; &#xZZ;"
    );
    assert_eq!(decode_xml_entities("sem entidade"), "sem entidade");
}

#[test]
fn achado07_segment_base_com_cabecalho_em_outro_arquivo_baixa_a_midia_inteira() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT10S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="v" bandwidth="1000" width="640" height="360">
        <BaseURL>video.mp4</BaseURL>
        <SegmentBase><Initialization sourceURL="init.mp4" range="0-999" /></SegmentBase>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    assert_eq!(segs.len(), 2);
    assert_eq!(segs[0].url, "https://cdn.example.com/path/init.mp4");
    assert_eq!(segs[1].url, "https://cdn.example.com/path/video.mp4");
    assert_eq!(segs[1].byte_range, None);
    Ok(())
}

#[test]
fn achado07_segment_base_sem_range_sai_so_o_arquivo_inteiro() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT10S">
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="v" bandwidth="1000" width="640" height="360">
        <BaseURL>video.mp4</BaseURL>
        <SegmentBase indexRange="800-999"><Initialization /></SegmentBase>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (_, segs) = plan(xml, true)?;
    assert_eq!(segs.len(), 1);
    assert!(!segs[0].is_init);
    assert_eq!(segs[0].byte_range, None);
    Ok(())
}

#[test]
fn achado02_base_url_com_prefixo_de_namespace_e_comentario() -> TestResult {
    let xml = r#"<MPD type="static" mediaPresentationDuration="PT2S">
  <!-- <BaseURL>comentario/</BaseURL> -->
  <dash:BaseURL>https://other.example.com/root/</dash:BaseURL>
  <Period id="p0">
    <AdaptationSet mimeType="video/mp4" contentType="video">
      <Representation id="v" bandwidth="1000" width="640" height="360"><BaseURL>v.mp4</BaseURL></Representation>
    </AdaptationSet>
  </Period>
</MPD>"#;
    let (mpd, segs) = plan(xml, true)?;
    assert_eq!(
        mpd.base_url.as_deref(),
        Some("https://other.example.com/root/")
    );
    assert_eq!(segs[0].url, "https://other.example.com/root/v.mp4");
    Ok(())
}
