//! Seleção determinística de representações DASH (áudio e vídeo) a partir de um documento MPD.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::dash::model::{
    DashAdaptationSet, DashContentType, DashLiveWindow, DashMultiPeriodSegments,
    DashMultiPeriodSelection, DashPeriod, DashPeriodSelection, DashRepresentation,
    DashTimingContext, MpdDocument, MpdType,
};
use savor_domain::{FormatPolicy, SavorError};
use serde::{Deserialize, Serialize};

/// Mensagem única para conteúdo protegido: o Savor não descriptografa nada.
const DASH_ENCRYPTED_MESSAGE: &str = "O conteúdo DASH está criptografado (ContentProtection: Widevine, PlayReady, FairPlay, ClearKey ou outro) e o Savor não descriptografa conteúdo protegido.";

fn encrypted_content_error() -> SavorError {
    SavorError::download("DASH_DRM_UNSUPPORTED", DASH_ENCRYPTED_MESSAGE)
}

/// Critérios de seleção de representações DASH.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashSelectionCriteria {
    /// Política de formato do domínio.
    pub format_policy: FormatPolicy,
    /// Resolução máxima de altura em pixels (ex: 1080).
    pub max_height: Option<u64>,
    /// Largura de banda máxima permitida em bits/s.
    pub max_bandwidth: Option<u64>,
    /// Código de idioma preferido para áudio (ex: `"pt"`, `"en"`).
    pub preferred_language: Option<String>,
    /// Codec preferido (ex: `"avc1"`, `"vp9"`, `"mp4a"`).
    pub preferred_codec: Option<String>,
}

impl Default for DashSelectionCriteria {
    fn default() -> Self {
        Self {
            format_policy: FormatPolicy::BestQuality,
            max_height: None,
            max_bandwidth: None,
            preferred_language: None,
            preferred_codec: None,
        }
    }
}

/// Resultado determinístico da seleção de faixas DASH.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashSelection {
    /// Representação de vídeo selecionada.
    pub video_representation: Option<DashRepresentation>,
    /// Representação de áudio selecionada.
    pub audio_representation: Option<DashRepresentation>,
    /// ID do Período selecionado.
    pub period_id: Option<String>,
    /// URL base resolvida para o vídeo selecionado.
    pub video_base_url: Option<String>,
    /// URL base resolvida para o áudio selecionado.
    pub audio_base_url: Option<String>,
    /// Explicação auditável da seleção realizada.
    pub explanation: String,
}

#[derive(Debug, Clone)]
struct CandidateRep {
    rep: DashRepresentation,
    aset_lang: Option<String>,
    base_url: String,
    /// Índice do AdaptationSet de origem dentro do Period (ids de Representation podem repetir).
    aset_index: usize,
}

/// Tipo de faixa de uma representação para fins de download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackKind {
    Video,
    Audio,
    /// Legenda, miniatura (`image/*`) ou qualquer outra coisa: não entra no download de mídia.
    Other,
}

/// Codecs de texto/legenda (TTML em MP4, WebVTT em MP4, 3GPP Timed Text).
const TEXT_CODECS: [&str; 5] = ["stpp", "wvtt", "tx3g", "ttml", "vtt"];
const VIDEO_CODECS: [&str; 10] = [
    "avc1", "avc3", "hev1", "hvc1", "vp08", "vp09", "vp8", "vp9", "av01", "dvh",
];
const AUDIO_CODECS: [&str; 9] = [
    "mp4a", "opus", "ac-3", "ec-3", "ac-4", "flac", "vorbis", "mp3", "dts",
];

fn kind_from_mime(mime: &str) -> TrackKind {
    let lower = mime.to_ascii_lowercase();
    if lower.starts_with("video/") {
        TrackKind::Video
    } else if lower.starts_with("audio/") {
        TrackKind::Audio
    } else {
        TrackKind::Other
    }
}

fn kind_from_codecs(codecs: &str) -> Option<TrackKind> {
    let lower = codecs.to_ascii_lowercase();
    let mut kind = None;
    for codec in lower.split(',').map(str::trim) {
        if TEXT_CODECS.iter().any(|c| codec.starts_with(c)) {
            return Some(TrackKind::Other);
        }
        if VIDEO_CODECS.iter().any(|c| codec.starts_with(c)) {
            kind = Some(TrackKind::Video);
        } else if kind.is_none() && AUDIO_CODECS.iter().any(|c| codec.starts_with(c)) {
            kind = Some(TrackKind::Audio);
        }
    }
    kind
}

/// Classifica a representação. Só `video/*` (ou `contentType="video"`) é vídeo e só `audio/*`
/// (ou `contentType="audio"`) é áudio; legendas (`text`, TTML, WebVTT, `stpp`, `wvtt`),
/// miniaturas (`image/*`) e o resto ficam de fora. Sem `contentType` nem `mimeType`, decide pelos
/// codecs; se nem os codecs forem conhecidos, cai na regra antiga (largura/altura = vídeo).
fn classify_track(aset: &DashAdaptationSet, rep: &DashRepresentation) -> TrackKind {
    match &aset.content_type {
        Some(DashContentType::Video) => return TrackKind::Video,
        Some(DashContentType::Audio) => return TrackKind::Audio,
        Some(DashContentType::Text) | Some(DashContentType::Other(_)) => return TrackKind::Other,
        None => {}
    }
    if let Some(mime) = rep.mime_type.as_deref().or(aset.mime_type.as_deref()) {
        return kind_from_mime(mime);
    }
    if let Some(kind) = rep.codecs.as_deref().and_then(kind_from_codecs) {
        return kind;
    }
    if rep.width.is_some() || rep.height.is_some() {
        TrackKind::Video
    } else {
        TrackKind::Audio
    }
}

/// Junta os candidatos de vídeo e de áudio de um Period, já com a URL base resolvida.
fn collect_candidates(
    mpd: &MpdDocument,
    period: &DashPeriod,
    manifest_url: Option<&str>,
) -> (Vec<CandidateRep>, Vec<CandidateRep>) {
    let mut candidate_video: Vec<CandidateRep> = Vec::new();
    let mut candidate_audio: Vec<CandidateRep> = Vec::new();

    for (aset_index, aset) in period.adaptation_sets.iter().enumerate() {
        for rep in &aset.representations {
            if has_unsupported_drm(aset, rep) {
                continue;
            }

            let kind = classify_track(aset, rep);
            if kind == TrackKind::Other {
                continue;
            }

            let effective_base_url = rep.resolve_base_url(
                manifest_url,
                mpd.base_url.as_deref(),
                period.base_url.as_deref(),
                aset.base_url.as_deref(),
            );

            let cand = CandidateRep {
                rep: rep.clone(),
                aset_lang: aset.lang.clone(),
                base_url: effective_base_url,
                aset_index,
            };

            match kind {
                TrackKind::Video => candidate_video.push(cand),
                TrackKind::Audio => candidate_audio.push(cand),
                TrackKind::Other => {}
            }
        }
    }

    (candidate_video, candidate_audio)
}

/// Seleciona deterministicamente a melhor representação de vídeo e/ou áudio em um manifesto MPD.
pub fn select_dash_representation(
    mpd: &MpdDocument,
    criteria: &DashSelectionCriteria,
    manifest_url: Option<&str>,
) -> Result<DashSelection, SavorError> {
    if mpd.periods.is_empty() {
        return Err(SavorError::format(
            "DASH_NO_PERIODS",
            "Manifesto MPD não contém nenhum período (<Period>)",
        ));
    }

    let period = &mpd.periods[0];
    let period_id = period.id.clone();

    let (candidate_video, candidate_audio) = collect_candidates(mpd, period, manifest_url);

    let selected_video = if matches!(criteria.format_policy, FormatPolicy::AudioOnly) {
        None
    } else {
        select_best_video(&candidate_video, criteria)
    };

    let selected_audio = if matches!(criteria.format_policy, FormatPolicy::VideoOnly) {
        None
    } else {
        select_best_audio(&candidate_audio, criteria)
    };

    if selected_video.is_none() && selected_audio.is_none() {
        if mpd.has_incompatible_drm() {
            return Err(encrypted_content_error());
        }
        return Err(SavorError::format(
            "DASH_NO_MATCHING_REPRESENTATION",
            "Nenhuma representação de áudio ou vídeo compatível encontrada com os critérios especificados.",
        ));
    }

    let explanation = format!(
        "Seleção DASH concluída: vídeo={}, áudio={}",
        selected_video
            .as_ref()
            .map_or("Nenhum", |v| v.rep.id.as_str()),
        selected_audio
            .as_ref()
            .map_or("Nenhum", |a| a.rep.id.as_str())
    );

    Ok(DashSelection {
        video_representation: selected_video.as_ref().map(|v| v.rep.clone()),
        audio_representation: selected_audio.as_ref().map(|a| a.rep.clone()),
        period_id,
        video_base_url: selected_video.as_ref().map(|v| v.base_url.clone()),
        audio_base_url: selected_audio.as_ref().map(|a| a.base_url.clone()),
        explanation,
    })
}

fn has_unsupported_drm(aset: &DashAdaptationSet, rep: &DashRepresentation) -> bool {
    aset.content_protections
        .iter()
        .chain(rep.content_protections.iter())
        .any(|cp| cp.classification.requires_decryption())
}

fn select_best_video<'a>(
    candidates: &'a [CandidateRep],
    criteria: &DashSelectionCriteria,
) -> Option<&'a CandidateRep> {
    if candidates.is_empty() {
        return None;
    }

    let filtered: Vec<&CandidateRep> = candidates
        .iter()
        .filter(|c| {
            if let Some(max_h) = criteria.max_height {
                if let Some(h) = c.rep.height {
                    if h > max_h {
                        return false;
                    }
                }
            }
            if let Some(max_bw) = criteria.max_bandwidth {
                if c.rep.bandwidth > max_bw {
                    return false;
                }
            }
            if let Some(ref pref_codec) = criteria.preferred_codec {
                if let Some(ref codec) = c.rep.codecs {
                    if !codec.to_lowercase().contains(&pref_codec.to_lowercase()) {
                        return false;
                    }
                }
            }
            true
        })
        .collect();

    let pool = if filtered.is_empty() {
        candidates.iter().collect::<Vec<_>>()
    } else {
        filtered
    };

    let is_worst = match &criteria.format_policy {
        FormatPolicy::CustomSelector(dsl) => dsl.to_lowercase().contains("worst"),
        _ => false,
    };

    if is_worst {
        pool.into_iter().min_by(|a, b| {
            let area_a = a.rep.height.unwrap_or(0) * a.rep.width.unwrap_or(0);
            let area_b = b.rep.height.unwrap_or(0) * b.rep.width.unwrap_or(0);
            area_a
                .cmp(&area_b)
                .then_with(|| a.rep.bandwidth.cmp(&b.rep.bandwidth))
                .then_with(|| a.rep.id.cmp(&b.rep.id))
        })
    } else {
        pool.into_iter().max_by(|a, b| {
            let area_a = a.rep.height.unwrap_or(0) * a.rep.width.unwrap_or(0);
            let area_b = b.rep.height.unwrap_or(0) * b.rep.width.unwrap_or(0);
            area_a
                .cmp(&area_b)
                .then_with(|| a.rep.bandwidth.cmp(&b.rep.bandwidth))
                .then_with(|| {
                    let fps_a = a.rep.frame_rate.unwrap_or(0.0);
                    let fps_b = b.rep.frame_rate.unwrap_or(0.0);
                    fps_a
                        .partial_cmp(&fps_b)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| b.rep.id.cmp(&a.rep.id))
        })
    }
}

fn select_best_audio<'a>(
    candidates: &'a [CandidateRep],
    criteria: &DashSelectionCriteria,
) -> Option<&'a CandidateRep> {
    if candidates.is_empty() {
        return None;
    }

    let filtered: Vec<&CandidateRep> = candidates
        .iter()
        .filter(|c| {
            if let Some(max_bw) = criteria.max_bandwidth {
                if c.rep.bandwidth > max_bw {
                    return false;
                }
            }
            true
        })
        .collect();

    let pool = if filtered.is_empty() {
        candidates.iter().collect::<Vec<_>>()
    } else {
        filtered
    };

    if let Some(ref pref_lang) = criteria.preferred_language {
        let lang_matches: Vec<&&CandidateRep> = pool
            .iter()
            .filter(|c| {
                c.aset_lang
                    .as_ref()
                    .is_some_and(|l| l.to_lowercase().starts_with(&pref_lang.to_lowercase()))
            })
            .collect();

        if !lang_matches.is_empty() {
            return lang_matches
                .into_iter()
                .max_by(|a, b| {
                    a.rep
                        .bandwidth
                        .cmp(&b.rep.bandwidth)
                        .then_with(|| a.rep.audio_sampling_rate.cmp(&b.rep.audio_sampling_rate))
                        .then_with(|| b.rep.id.cmp(&a.rep.id))
                })
                .copied();
        }
    }

    pool.into_iter().max_by(|a, b| {
        a.rep
            .bandwidth
            .cmp(&b.rep.bandwidth)
            .then_with(|| a.rep.audio_sampling_rate.cmp(&b.rep.audio_sampling_rate))
            .then_with(|| b.rep.id.cmp(&a.rep.id))
    })
}

/// Seleciona deterministicamente a melhor representação para cada período de um manifesto MPD.
pub fn select_dash_multi_period_representations(
    mpd: &MpdDocument,
    criteria: &DashSelectionCriteria,
    manifest_url: Option<&str>,
) -> Result<DashMultiPeriodSelection, SavorError> {
    if mpd.periods.is_empty() {
        return Err(SavorError::format(
            "DASH_NO_PERIODS",
            "Manifesto MPD não contém nenhum período (<Period>)",
        ));
    }

    if mpd.has_incompatible_drm() {
        return Err(encrypted_content_error());
    }

    let timings = dash_period_timings(mpd);
    let mut period_selections = Vec::new();

    for (p_idx, period) in mpd.periods.iter().enumerate() {
        let (candidate_video, candidate_audio) = collect_candidates(mpd, period, manifest_url);

        let selected_video = if matches!(criteria.format_policy, FormatPolicy::AudioOnly) {
            None
        } else {
            select_best_video(&candidate_video, criteria)
        };

        let selected_audio = if matches!(criteria.format_policy, FormatPolicy::VideoOnly) {
            None
        } else {
            select_best_audio(&candidate_audio, criteria)
        };

        period_selections.push(DashPeriodSelection {
            video_adaptation_set_index: selected_video.map(|v| v.aset_index),
            audio_adaptation_set_index: selected_audio.map(|a| a.aset_index),
            period_index: p_idx,
            period_id: period.id.clone(),
            video_representation: selected_video.as_ref().map(|v| v.rep.clone()),
            audio_representation: selected_audio.as_ref().map(|a| a.rep.clone()),
            video_base_url: selected_video.as_ref().map(|v| v.base_url.clone()),
            audio_base_url: selected_audio.as_ref().map(|a| a.base_url.clone()),
            start_secs: period.start_secs,
            duration_secs: timings.get(p_idx).and_then(|t| t.duration_secs),
        });
    }

    let explanation = format!(
        "Seleção multi-período DASH realizada para {} período(s).",
        period_selections.len()
    );

    Ok(DashMultiPeriodSelection {
        period_selections,
        explanation,
    })
}

/// Início e duração efetivos de um Period, em segundos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DashPeriodTiming {
    /// Início: `Period@start`; sem ele, o fim do Period anterior (o primeiro começa em 0).
    pub start_secs: Option<f64>,
    /// Duração: `Period@duration`; sem ela, o início do próximo Period menos o deste; no último,
    /// `mediaPresentationDuration` menos o início deste.
    pub duration_secs: Option<f64>,
}

/// Calcula início e duração de cada Period pela regra da norma DASH (ISO/IEC 23009-1, 5.3.2).
pub fn dash_period_timings(mpd: &MpdDocument) -> Vec<DashPeriodTiming> {
    let mut timings: Vec<DashPeriodTiming> = Vec::with_capacity(mpd.periods.len());

    for (idx, period) in mpd.periods.iter().enumerate() {
        let start_secs = period.start_secs.or_else(|| match idx {
            0 => Some(0.0),
            _ => timings.last().and_then(|prev| match prev {
                DashPeriodTiming {
                    start_secs: Some(s),
                    duration_secs: Some(d),
                } => Some(s + d),
                _ => None,
            }),
        });

        let duration_secs = period.duration_secs.or_else(|| {
            let start = start_secs?;
            let end = match mpd.periods.get(idx + 1) {
                Some(next) => next.start_secs?,
                None => mpd.media_presentation_duration_secs?,
            };
            Some(end - start).filter(|d| *d > 0.0)
        });

        timings.push(DashPeriodTiming {
            start_secs,
            duration_secs,
        });
    }

    timings
}

/// Gera a sequência contínua e ordenada de segmentos para um fluxo DASH multi-período (vídeo ou áudio).
///
/// No MPD dinâmico (ao vivo) os segmentos são os disponíveis no relógio do sistema agora; para
/// fixar o instante (testes), use [`generate_dash_multi_period_segments_at`].
pub fn generate_dash_multi_period_segments(
    mpd: &MpdDocument,
    selection: &DashMultiPeriodSelection,
    is_video: bool,
    manifest_url: Option<&str>,
) -> DashMultiPeriodSegments {
    generate_dash_multi_period_segments_at(
        mpd,
        selection,
        is_video,
        manifest_url,
        SystemTime::now(),
    )
}

/// Igual a [`generate_dash_multi_period_segments`], com o instante "agora" informado.
///
/// MPD estático: `now` não é usado. MPD dinâmico com `availabilityStartTime`: cada Period gera só
/// os segmentos já completos em `now` e ainda dentro da janela `timeShiftBufferDepth`
/// (sem ela, os últimos [`crate::dash::model::DASH_DEFAULT_LIVE_WINDOW_SEGMENTS`] segmentos).
pub fn generate_dash_multi_period_segments_at(
    mpd: &MpdDocument,
    selection: &DashMultiPeriodSelection,
    is_video: bool,
    manifest_url: Option<&str>,
    now: SystemTime,
) -> DashMultiPeriodSegments {
    let mut all_segments = Vec::new();
    let mut cumulative_time_secs = 0.0f64;
    let timings = dash_period_timings(mpd);

    let live_clock = match (mpd.mpd_type, mpd.availability_start_time_epoch_secs) {
        (MpdType::Dynamic, Some(ast)) => {
            let now_epoch = now
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            Some(now_epoch - ast)
        }
        _ => None,
    };

    for period_sel in &selection.period_selections {
        if period_sel.period_index >= mpd.periods.len() {
            continue;
        }

        let period = &mpd.periods[period_sel.period_index];
        let (rep, aset_index) = if is_video {
            (
                &period_sel.video_representation,
                period_sel.video_adaptation_set_index,
            )
        } else {
            (
                &period_sel.audio_representation,
                period_sel.audio_adaptation_set_index,
            )
        };

        let rep = match rep {
            Some(r) => r,
            None => continue,
        };

        // O AdaptationSet vem do índice guardado na seleção: ids de Representation podem se
        // repetir entre vídeo e áudio. A busca pelo id fica só para seleções antigas sem índice.
        let aset = match aset_index {
            Some(idx) => period.adaptation_sets.get(idx),
            None => period
                .adaptation_sets
                .iter()
                .find(|a| a.representations.iter().any(|r| r.id == rep.id)),
        };

        let aset = match aset {
            Some(a) => a,
            None => continue,
        };

        let timing = timings.get(period_sel.period_index).copied();
        let period_start_secs = period.start_secs.unwrap_or(cumulative_time_secs);
        let period_duration_secs = timing.and_then(|t| t.duration_secs);

        let effective_base_url = rep.resolve_base_url(
            manifest_url,
            mpd.base_url.as_deref(),
            period.base_url.as_deref(),
            aset.base_url.as_deref(),
        );

        let timing_ctx = DashTimingContext {
            period_duration_secs,
            live: live_clock.map(|since_ast| DashLiveWindow {
                elapsed_in_period_secs: since_ast - period_start_secs,
                time_shift_buffer_depth_secs: mpd.time_shift_buffer_depth_secs,
            }),
        };

        let mut period_segments =
            rep.resolve_segments_with_timing(aset, period, &effective_base_url, &timing_ctx);

        let mut period_duration_calculated = 0.0f64;

        for seg in &mut period_segments {
            seg.period_index = period_sel.period_index;
            seg.start_secs += period_start_secs;
            if !seg.is_init {
                period_duration_calculated += seg.duration_secs;
            }
        }

        all_segments.extend(period_segments);

        let period_duration = period_duration_secs.unwrap_or(period_duration_calculated);
        cumulative_time_secs = period_start_secs + period_duration;
    }

    DashMultiPeriodSegments {
        segments: all_segments,
        total_duration_secs: cumulative_time_secs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dash::model::{
        DashAdaptationSet, DashPeriod, DashRepresentation, MpdDocument, MpdType,
    };

    #[test]
    fn test_dash_base_url_resolution_and_selection() -> Result<(), SavorError> {
        let rep_1080p = DashRepresentation {
            id: "v1080p".to_string(),
            bandwidth: 5_000_000,
            width: Some(1920),
            height: Some(1080),
            frame_rate: Some(60.0),
            codecs: Some("avc1.64002a".to_string()),
            audio_sampling_rate: None,
            mime_type: Some("video/mp4".to_string()),
            base_url: Some("video_1080p.mp4".to_string()),
            content_protections: Vec::new(),
            segment_template: None,
            segment_list: None,
            segment_base: None,
        };

        let rep_720p = DashRepresentation {
            id: "v720p".to_string(),
            bandwidth: 2_500_000,
            width: Some(1280),
            height: Some(720),
            frame_rate: Some(30.0),
            codecs: Some("avc1.4d401f".to_string()),
            audio_sampling_rate: None,
            mime_type: Some("video/mp4".to_string()),
            base_url: Some("video_720p.mp4".to_string()),
            content_protections: Vec::new(),
            segment_template: None,
            segment_list: None,
            segment_base: None,
        };

        let video_aset = DashAdaptationSet {
            id: Some(1),
            mime_type: Some("video/mp4".to_string()),
            content_type: Some(DashContentType::Video),
            lang: None,
            base_url: Some("video/".to_string()),
            content_protections: Vec::new(),
            representations: vec![rep_720p, rep_1080p],
            segment_template: None,
            segment_list: None,
            segment_base: None,
        };

        let audio_rep = DashRepresentation {
            id: "a128k".to_string(),
            bandwidth: 128_000,
            width: None,
            height: None,
            frame_rate: None,
            codecs: Some("mp4a.40.2".to_string()),
            audio_sampling_rate: Some(44100),
            mime_type: Some("audio/mp4".to_string()),
            base_url: Some("audio_128k.mp4".to_string()),
            content_protections: Vec::new(),
            segment_template: None,
            segment_list: None,
            segment_base: None,
        };

        let audio_aset = DashAdaptationSet {
            id: Some(2),
            mime_type: Some("audio/mp4".to_string()),
            content_type: Some(DashContentType::Audio),
            lang: Some("en".to_string()),
            base_url: Some("audio/".to_string()),
            content_protections: Vec::new(),
            representations: vec![audio_rep],
            segment_template: None,
            segment_list: None,
            segment_base: None,
        };

        let period = DashPeriod {
            id: Some("p1".to_string()),
            start_secs: Some(0.0),
            duration_secs: Some(60.0),
            base_url: Some("p1/".to_string()),
            adaptation_sets: vec![video_aset, audio_aset],
            segment_template: None,
            segment_list: None,
            segment_base: None,
        };

        let mpd = MpdDocument {
            mpd_type: MpdType::Static,
            media_presentation_duration_secs: Some(60.0),
            min_buffer_time_secs: Some(2.0),
            minimum_update_period_secs: None,
            profiles: None,
            base_url: Some("http://cdn.example.com/dash/".to_string()),
            periods: vec![period],
            availability_start_time_epoch_secs: None,
            time_shift_buffer_depth_secs: None,
            suggested_presentation_delay_secs: None,
        };

        let criteria = DashSelectionCriteria {
            max_height: Some(1080),
            ..Default::default()
        };

        let sel = select_dash_representation(&mpd, &criteria, None)?;
        let v = sel
            .video_representation
            .ok_or_else(|| SavorError::format("TEST_ERR", "video_representation missing"))?;
        let v_base = sel
            .video_base_url
            .ok_or_else(|| SavorError::format("TEST_ERR", "video_base_url missing"))?;
        let a = sel
            .audio_representation
            .ok_or_else(|| SavorError::format("TEST_ERR", "audio_representation missing"))?;
        let a_base = sel
            .audio_base_url
            .ok_or_else(|| SavorError::format("TEST_ERR", "audio_base_url missing"))?;

        assert_eq!(v.id, "v1080p");
        assert_eq!(
            v_base,
            "http://cdn.example.com/dash/p1/video/video_1080p.mp4"
        );
        assert_eq!(a.id, "a128k");
        assert_eq!(
            a_base,
            "http://cdn.example.com/dash/p1/audio/audio_128k.mp4"
        );

        Ok(())
    }
}
