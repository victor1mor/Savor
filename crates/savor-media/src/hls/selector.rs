//! Seleção determinística de variantes HLS, faixas de áudio alternativas e legendas.

use crate::hls::model::{
    HlsMasterPlaylist, HlsMediaRendition, HlsMediaType, HlsPlaylist, HlsVariantStream,
};
use savor_domain::{FormatPolicy, SavorError};
use serde::{Deserialize, Serialize};

/// Critérios de seleção de variantes HLS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HlsSelectionCriteria {
    /// Política de formato do domínio.
    pub format_policy: FormatPolicy,
    /// Resolução máxima de altura (ex: 1080).
    pub max_height: Option<u64>,
    /// Largura de banda máxima permitida em bits/s.
    pub max_bandwidth: Option<u64>,
    /// Código de idioma preferido (ex: `"pt-BR"`, `"en"`).
    pub preferred_language: Option<String>,
    /// Codec preferido (ex: `"avc1"`, `"av1"`, `"hevc"`).
    pub preferred_codec: Option<String>,
    /// Indica se faixas de legenda devem ser incluídas na seleção.
    pub include_subtitles: bool,
}

impl Default for HlsSelectionCriteria {
    fn default() -> Self {
        Self {
            format_policy: FormatPolicy::BestQuality,
            max_height: None,
            max_bandwidth: None,
            preferred_language: None,
            preferred_codec: None,
            include_subtitles: true,
        }
    }
}

/// Resultado determinístico da seleção de variantes HLS.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HlsSelection {
    /// Variante de fluxo principal (vídeo/master) selecionada.
    pub variant: Option<HlsVariantStream>,
    /// Faixa de áudio alternativa selecionada (se não for multiplexada).
    pub audio_rendition: Option<HlsMediaRendition>,
    /// Faixas de legenda selecionadas.
    pub subtitle_renditions: Vec<HlsMediaRendition>,
    /// Faixa de vídeo alternativa selecionada (se separada em EXT-X-MEDIA).
    pub video_rendition: Option<HlsMediaRendition>,
    /// Explicação detalhada da seleção para auditoria e `--explain-formats`.
    pub explanation: String,
}

/// Seleciona deterministicamente a melhor variante HLS e mídias associadas.
pub fn select_hls_variant(
    playlist: &HlsPlaylist,
    criteria: &HlsSelectionCriteria,
) -> Result<HlsSelection, SavorError> {
    match playlist {
        HlsPlaylist::Media(_) => Ok(HlsSelection {
            variant: None,
            audio_rendition: None,
            subtitle_renditions: Vec::new(),
            video_rendition: None,
            explanation: "Playlist de mídia HLS única fornecida diretamente sem variantes."
                .to_string(),
        }),
        HlsPlaylist::Master(master) => select_master_variant(master, criteria),
    }
}

fn select_master_variant(
    master: &HlsMasterPlaylist,
    criteria: &HlsSelectionCriteria,
) -> Result<HlsSelection, SavorError> {
    if master.variants.is_empty() {
        return Err(SavorError::format(
            "HLS_NO_VARIANTS",
            "Master playlist HLS não possui fluxos de variantes (#EXT-X-STREAM-INF)",
        ));
    }

    // Processa override de critérios via DSL se format_policy for CustomSelector
    let effective_criteria = match &criteria.format_policy {
        FormatPolicy::CustomSelector(dsl) => parse_dsl_criteria(dsl, criteria)?,
        _ => criteria.clone(),
    };

    // 1. Filtrar variantes conforme restrições rígidas
    let candidate_variants: Vec<(usize, &HlsVariantStream)> = master
        .variants
        .iter()
        .enumerate()
        .filter(|(_, v)| {
            if let Some(max_h) = effective_criteria.max_height {
                if let Some(res) = &v.resolution {
                    if res.height > max_h {
                        return false;
                    }
                }
            }
            if let Some(max_bw) = effective_criteria.max_bandwidth {
                if v.bandwidth > max_bw {
                    return false;
                }
            }
            true
        })
        .collect();

    // Se nenhuma variante passar no filtro rígido, fallback para todas com aviso
    let (fallback_used, active_candidates) = if candidate_variants.is_empty() {
        (true, master.variants.iter().enumerate().collect::<Vec<_>>())
    } else {
        (false, candidate_variants)
    };

    // 2. Pontuar e ordenar variantes deterministicamente. `worst` (seletor da CLI) pega a de
    //    menor pontuação, como no DASH; antes o HLS ignorava e pegava sempre a maior.
    let is_worst = matches!(
        &effective_criteria.format_policy,
        FormatPolicy::CustomSelector(dsl) if dsl.to_lowercase().contains("worst")
    );
    let by_score = |(idx_a, var_a): &(usize, &HlsVariantStream),
                    (idx_b, var_b): &(usize, &HlsVariantStream)| {
        score_variant(var_a, *idx_a, &effective_criteria).cmp(&score_variant(
            var_b,
            *idx_b,
            &effective_criteria,
        ))
    };
    let best_variant_entry = if is_worst {
        active_candidates.into_iter().min_by(by_score)
    } else {
        active_candidates.into_iter().max_by(by_score)
    };

    let (selected_idx, selected_variant) = match best_variant_entry {
        Some((idx, v)) => (idx, v.clone()),
        None => {
            return Err(SavorError::format(
                "HLS_SELECTION_FAILED",
                "Nenhuma variante HLS pôde ser selecionada",
            ));
        }
    };

    // 3. Selecionar áudio alternativo (se variante possuir audio_group)
    let selected_audio = if let Some(ref audio_group) = selected_variant.audio_group {
        select_audio_rendition(master, audio_group, &effective_criteria)
    } else {
        None
    };

    // 4. Selecionar vídeo alternativo (se variante possuir video_group)
    let selected_video = if let Some(ref video_group) = selected_variant.video_group {
        select_video_rendition(master, video_group, &effective_criteria)
    } else {
        None
    };

    // 5. Selecionar legendas (se ativas e se variante possuir subtitles_group)
    let selected_subtitles = if effective_criteria.include_subtitles {
        if let Some(ref subtitles_group) = selected_variant.subtitles_group {
            select_subtitle_renditions(master, subtitles_group, &effective_criteria)
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    // 6. Gerar explicação amigável
    let res_str = selected_variant
        .resolution
        .map(|r| format!("{}x{}", r.width, r.height))
        .unwrap_or_else(|| "desconhecida".to_string());

    let audio_str = selected_audio
        .as_ref()
        .map(|a| {
            format!(
                " (Áudio: {} [{}])",
                a.name,
                a.language.as_deref().unwrap_or("indefinido")
            )
        })
        .unwrap_or_default();

    let sub_str = if !selected_subtitles.is_empty() {
        let subs: Vec<String> = selected_subtitles
            .iter()
            .map(|s| {
                format!(
                    "{} [{}]",
                    s.name,
                    s.language.as_deref().unwrap_or("indefinido")
                )
            })
            .collect();
        format!(" (Legendas: {})", subs.join(", "))
    } else {
        String::new()
    };

    let fallback_str = if fallback_used {
        " [Aviso: filtros de altura/bandwidth excedidos, aplicado fallback para melhor qualidade disponível]"
    } else {
        ""
    };

    let explanation = format!(
        "Variante HLS #{} selecionada: Resolução={}, Bandwidth={} bps, Codecs={:?}{}{}{}",
        selected_idx,
        res_str,
        selected_variant.bandwidth,
        selected_variant
            .codecs
            .as_deref()
            .unwrap_or("não especificado"),
        audio_str,
        sub_str,
        fallback_str
    );

    Ok(HlsSelection {
        variant: Some(selected_variant),
        audio_rendition: selected_audio,
        subtitle_renditions: selected_subtitles,
        video_rendition: selected_video,
        explanation,
    })
}

/// Pontuação determinística de uma variante HLS.
/// Retorna uma tupla que implementa Ord (comparação lexicográfica estrita).
fn score_variant(
    variant: &HlsVariantStream,
    index: usize,
    criteria: &HlsSelectionCriteria,
) -> (u64, u64, u64, usize) {
    match criteria.format_policy {
        FormatPolicy::AudioOnly => {
            // Em modo AudioOnly, prioriza variantes sem vídeo (res == 0) e depois por bandwidth
            let has_no_video = if variant.resolution.is_none() { 1 } else { 0 };
            let bw = variant.bandwidth;
            let inv_idx = usize::MAX - index;
            (has_no_video, bw, 0, inv_idx)
        }
        _ => {
            // Modo padrão (BestQuality, VideoOnly, VideoAndAudio, SpecificFormatId, CustomSelector)
            let area = variant.resolution.map(|r| r.width * r.height).unwrap_or(0);
            let bw = variant.bandwidth;
            let fps = (variant.frame_rate.unwrap_or(0.0) * 1000.0) as u64;
            let inv_idx = usize::MAX - index;

            // Bônus se contiver o codec preferido
            let codec_bonus = if let Some(ref pref_codec) = criteria.preferred_codec {
                if variant
                    .codecs
                    .as_ref()
                    .map(|c| c.to_lowercase().contains(&pref_codec.to_lowercase()))
                    .unwrap_or(false)
                {
                    1_000_000
                } else {
                    0
                }
            } else {
                0
            };

            (area + codec_bonus, bw, fps, inv_idx)
        }
    }
}

fn select_audio_rendition(
    master: &HlsMasterPlaylist,
    group_id: &str,
    criteria: &HlsSelectionCriteria,
) -> Option<HlsMediaRendition> {
    let audio_renditions: Vec<(usize, &HlsMediaRendition)> = master
        .renditions
        .iter()
        .enumerate()
        .filter(|(_, r)| r.media_type == HlsMediaType::Audio && r.group_id == group_id)
        .collect();

    if audio_renditions.is_empty() {
        return None;
    }

    let best = audio_renditions.into_iter().max_by_key(|(idx, r)| {
        let mut score = 0u64;

        // Idioma correspondente
        if let (Some(pref_lang), Some(lang)) = (&criteria.preferred_language, &r.language) {
            if lang.to_lowercase().starts_with(&pref_lang.to_lowercase()) {
                score += 10_000;
            }
        }

        // Padrão e autoselect
        if r.is_default {
            score += 1_000;
        }
        if r.autoselect {
            score += 100;
        }

        // Canais
        if let Some(ref ch_str) = r.channels {
            if let Ok(ch) = ch_str.parse::<u64>() {
                score += ch;
            }
        }

        let inv_idx = (usize::MAX - idx) as u64;
        (score, inv_idx)
    });

    best.map(|(_, r)| r.clone())
}

fn select_video_rendition(
    master: &HlsMasterPlaylist,
    group_id: &str,
    _criteria: &HlsSelectionCriteria,
) -> Option<HlsMediaRendition> {
    master
        .renditions
        .iter()
        .find(|r| r.media_type == HlsMediaType::Video && r.group_id == group_id)
        .cloned()
}

fn select_subtitle_renditions(
    master: &HlsMasterPlaylist,
    group_id: &str,
    criteria: &HlsSelectionCriteria,
) -> Vec<HlsMediaRendition> {
    let matching_subs: Vec<&HlsMediaRendition> = master
        .renditions
        .iter()
        .filter(|r| r.media_type == HlsMediaType::Subtitles && r.group_id == group_id)
        .collect();

    if matching_subs.is_empty() {
        return Vec::new();
    }

    // Se houver idioma preferido, tenta filtrar por ele
    if let Some(ref pref_lang) = criteria.preferred_language {
        let lang_matched: Vec<HlsMediaRendition> = matching_subs
            .iter()
            .filter(|r| {
                r.language
                    .as_ref()
                    .map(|l| l.to_lowercase().starts_with(&pref_lang.to_lowercase()))
                    .unwrap_or(false)
            })
            .map(|&r| r.clone())
            .collect();

        if !lang_matched.is_empty() {
            return lang_matched;
        }
    }

    // Senão, retorna a legenda marcadas como default ou autoselect ou a primeira disponível
    let default_subs: Vec<HlsMediaRendition> = matching_subs
        .iter()
        .filter(|r| r.is_default || r.autoselect)
        .map(|&r| r.clone())
        .collect();

    if !default_subs.is_empty() {
        default_subs
    } else {
        matching_subs.into_iter().cloned().collect()
    }
}

/// Parser básico de DSL para expressões como `best`, `best[height<=1080]`, `bestaudio`, `bestvideo`.
fn parse_dsl_criteria(
    dsl: &str,
    base_criteria: &HlsSelectionCriteria,
) -> Result<HlsSelectionCriteria, SavorError> {
    let mut criteria = base_criteria.clone();
    let lower_dsl = dsl.to_lowercase();

    if lower_dsl.contains("bestaudio") || lower_dsl.contains("audioonly") {
        criteria.format_policy = FormatPolicy::AudioOnly;
    } else if lower_dsl.contains("bestvideo") || lower_dsl.contains("videoonly") {
        criteria.format_policy = FormatPolicy::VideoOnly;
    }

    // Parse de altura ex: height<=1080
    if let Some(height_idx) = lower_dsl.find("height<=") {
        let rest = &lower_dsl[height_idx + 8..];
        let num_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(h) = num_str.parse::<u64>() {
            criteria.max_height = Some(h);
        }
    }

    // Parse de bandwidth ex: bandwidth<=5000000 ou bw<=5000000
    if let Some(bw_idx) = lower_dsl
        .find("bandwidth<=")
        .or_else(|| lower_dsl.find("bw<="))
    {
        let prefix_len = if lower_dsl.contains("bandwidth<=") {
            11
        } else {
            4
        };
        let rest = &lower_dsl[bw_idx + prefix_len..];
        let num_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(bw) = num_str.parse::<u64>() {
            criteria.max_bandwidth = Some(bw);
        }
    }

    // Parse de codec ex: codec^=av1 ou codec=avc1
    if let Some(codec_idx) = lower_dsl
        .find("codec^=")
        .or_else(|| lower_dsl.find("codec="))
    {
        let prefix_len = if lower_dsl.contains("codec^=") { 7 } else { 6 };
        let rest = &lower_dsl[codec_idx + prefix_len..];
        let codec_str: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_' || *c == '-')
            .collect();
        if !codec_str.is_empty() {
            criteria.preferred_codec = Some(codec_str);
        }
    }

    Ok(criteria)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hls::model::{HlsResolution, HlsVariantStream};

    #[test]
    fn test_score_variant_determinism() {
        let criteria = HlsSelectionCriteria::default();
        let var1 = HlsVariantStream {
            uri: "v1.m3u8".to_string(),
            bandwidth: 2_000_000,
            average_bandwidth: None,
            resolution: Some(HlsResolution {
                width: 1920,
                height: 1080,
            }),
            codecs: Some("avc1.4d401f".to_string()),
            frame_rate: Some(30.0),
            audio_group: None,
            video_group: None,
            subtitles_group: None,
            captions_group: None,
        };

        let var2 = HlsVariantStream {
            uri: "v2.m3u8".to_string(),
            bandwidth: 5_000_000,
            average_bandwidth: None,
            resolution: Some(HlsResolution {
                width: 1920,
                height: 1080,
            }),
            codecs: Some("avc1.4d401f".to_string()),
            frame_rate: Some(60.0),
            audio_group: None,
            video_group: None,
            subtitles_group: None,
            captions_group: None,
        };

        let score1 = score_variant(&var1, 0, &criteria);
        let score2 = score_variant(&var2, 1, &criteria);

        // var2 tem a mesma resolução, mas bandwidth e fps maiores, logo ganha
        assert!(score2 > score1);
    }

    #[test]
    fn test_parse_dsl_criteria() -> Result<(), SavorError> {
        let base = HlsSelectionCriteria::default();
        let parsed = parse_dsl_criteria("best[height<=720,codec^=av1]", &base)?;

        assert_eq!(parsed.max_height, Some(720));
        assert_eq!(parsed.preferred_codec, Some("av1".to_string()));
        Ok(())
    }
}
