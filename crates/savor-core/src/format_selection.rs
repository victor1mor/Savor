use std::cmp::Reverse;

use savor_domain::format_dsl::{Filter, Operator};
use savor_domain::formats::MediaFormat;

/// A classificação e o plano de download usam os mesmos critérios.
pub(crate) fn visual_quality(f: &MediaFormat) -> (u64, u64, i32) {
    let pixels = f.resolution.map_or(0, |r| r.total_pixels());
    let size = if f.media_kind == savor_domain::media::MediaKind::Image {
        f.byte_count.map_or(0, |b| b.as_u64())
    } else {
        f.bitrate.map_or(0, |b| b.as_bps())
    };
    (pixels, size, f.quality_score)
}

pub(crate) fn audio_quality(f: &MediaFormat) -> (u64, i32) {
    (f.bitrate.map_or(0, |b| b.as_bps()), f.quality_score)
}

/// Retorna a melhor imagem de uma lista de formatos de acordo com os critérios (S0079).
/// Critérios de desempate:
/// 1. Maior resolução (área).
/// 2. Maior tamanho (bytes).
/// 3. Pontuação de qualidade.
pub fn rank_images(formats: &[MediaFormat]) -> Vec<&MediaFormat> {
    let mut images: Vec<&MediaFormat> = formats
        .iter()
        .filter(|f| f.media_kind == savor_domain::media::MediaKind::Image)
        .collect();

    images.sort_by_key(|f| Reverse(visual_quality(f)));

    images
}

/// Aplica filtros da DSL a um formato de mídia.
fn apply_filters(format: &MediaFormat, filters: &[Filter]) -> bool {
    for filter in filters {
        let field_val = match filter.field.as_str() {
            "height" => format.resolution.map(|r| r.height as u64),
            "width" => format.resolution.map(|r| r.width as u64),
            "bitrate" => format.bitrate.map(|b| b.as_bps()),
            "fps" => format.frame_rate.map(|f| f.as_f32() as u64),
            "lossless" => {
                // Se lossless=true, validamos o codec ou qualidade
                let is_lossless = format.acodec.as_deref() == Some("flac")
                    || format.acodec.as_deref() == Some("alac");
                if filter.value == "true" && !is_lossless {
                    return false;
                }
                if filter.value == "false" && is_lossless {
                    return false;
                }
                continue;
            }
            "codec" => {
                let codec = if format.is_video_only() {
                    format.vcodec.as_deref()
                } else if format.is_audio_only() {
                    format.acodec.as_deref()
                } else {
                    format.vcodec.as_deref().or(format.acodec.as_deref())
                };

                let codec_str = codec.unwrap_or("");
                let matched = match filter.operator {
                    Operator::Eq => codec_str == filter.value,
                    Operator::NotEq => codec_str != filter.value,
                    Operator::StartsWith => codec_str.starts_with(&filter.value),
                    Operator::EndsWith => codec_str.ends_with(&filter.value),
                    Operator::Contains => codec_str.contains(&filter.value),
                    _ => false,
                };
                if !matched {
                    return false;
                }
                continue;
            }
            _ => None, // Field não suportado numérico, falha ao aplicar se operador for numérico
        };

        if let Some(val) = field_val {
            let filter_num = filter.value.parse::<u64>().unwrap_or(0);
            let matched = match filter.operator {
                Operator::Eq => val == filter_num,
                Operator::NotEq => val != filter_num,
                Operator::Gt => val > filter_num,
                Operator::Lt => val < filter_num,
                Operator::GtEq => val >= filter_num,
                Operator::LtEq => val <= filter_num,
                _ => false,
            };
            if !matched {
                return false;
            }
        }
    }
    true
}

/// Retorna os melhores vídeos ordenados por critérios e filtros da DSL (S0080).
pub fn rank_videos<'a>(formats: &'a [MediaFormat], filters: &[Filter]) -> Vec<&'a MediaFormat> {
    let mut videos: Vec<&MediaFormat> = formats
        .iter()
        .filter(|f| f.media_kind == savor_domain::media::MediaKind::Video || f.is_video_only())
        .filter(|f| apply_filters(f, filters))
        .collect();

    videos.sort_by_key(|f| Reverse(visual_quality(f)));

    videos
}

/// Retorna os melhores áudios ordenados por critérios e filtros da DSL (S0080).
pub fn rank_audios<'a>(formats: &'a [MediaFormat], filters: &[Filter]) -> Vec<&'a MediaFormat> {
    let mut audios: Vec<&MediaFormat> = formats
        .iter()
        .filter(|f| f.media_kind == savor_domain::media::MediaKind::Audio || f.is_audio_only())
        .filter(|f| apply_filters(f, filters))
        .collect();

    audios.sort_by_key(|f| Reverse(audio_quality(f)));

    audios
}

#[cfg(test)]
mod tests {
    use super::*;
    use savor_domain::media::{MediaKind, Protocol};
    use savor_domain::value_objects::{Bitrate, ByteCount, Resolution};

    #[test]
    fn test_rank_images_thumbnail_proxy() {
        let mut f1 = MediaFormat::new("proxy", "jpg", MediaKind::Image, Protocol::Direct);
        f1.resolution = Some(Resolution::new(800, 600));
        f1.byte_count = Some(ByteCount::from_bytes(50_000));

        let mut f2 = MediaFormat::new("thumb", "jpg", MediaKind::Image, Protocol::Direct);
        f2.resolution = Some(Resolution::new(320, 240));
        f2.byte_count = Some(ByteCount::from_bytes(10_000));

        let mut f3 = MediaFormat::new("original", "png", MediaKind::Image, Protocol::Direct);
        f3.resolution = Some(Resolution::new(1920, 1080));
        f3.byte_count = Some(ByteCount::from_bytes(1_500_000));
        f3.quality_score = 10;

        let formats = vec![f1, f2, f3];
        let ranked = rank_images(&formats);
        assert_eq!(ranked.len(), 3);
        assert_eq!(ranked[0].format_id, "original");
        assert_eq!(ranked[1].format_id, "proxy");
        assert_eq!(ranked[2].format_id, "thumb");
    }

    #[test]
    fn test_rank_videos_with_filters() {
        let mut f1 = MediaFormat::new("1080p", "mp4", MediaKind::Video, Protocol::Direct);
        f1.resolution = Some(Resolution::new(1920, 1080));
        f1.vcodec = Some("avc1".to_string());

        let mut f2 = MediaFormat::new("720p", "mp4", MediaKind::Video, Protocol::Direct);
        f2.resolution = Some(Resolution::new(1280, 720));
        f2.vcodec = Some("av1.0".to_string());

        let mut f3 = MediaFormat::new("4k", "mp4", MediaKind::Video, Protocol::Direct);
        f3.resolution = Some(Resolution::new(3840, 2160));
        f3.vcodec = Some("av1.0".to_string());

        let formats = vec![f1, f2, f3];

        // Sem filtros
        let ranked = rank_videos(&formats, &[]);
        assert_eq!(ranked[0].format_id, "4k");

        // Com filtro de altura
        let filters = vec![Filter {
            field: "height".to_string(),
            operator: Operator::LtEq,
            value: "1080".to_string(),
        }];
        let ranked = rank_videos(&formats, &filters);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].format_id, "1080p");

        // Com filtro de codec
        let filters = vec![Filter {
            field: "codec".to_string(),
            operator: Operator::StartsWith,
            value: "av1".to_string(),
        }];
        let ranked = rank_videos(&formats, &filters);
        assert_eq!(ranked.len(), 2); // 720p e 4k
        assert_eq!(ranked[0].format_id, "4k"); // Maior resolução vence
    }

    #[test]
    fn test_rank_audios_lossless() {
        let mut f1 = MediaFormat::new("aac", "m4a", MediaKind::Audio, Protocol::Direct);
        f1.acodec = Some("aac".to_string());
        f1.bitrate = Some(Bitrate::from_bps(128_000));

        let mut f2 = MediaFormat::new("flac", "flac", MediaKind::Audio, Protocol::Direct);
        f2.acodec = Some("flac".to_string());
        f2.bitrate = Some(Bitrate::from_bps(900_000));

        let formats = vec![f1, f2];

        // Filtro lossless
        let filters = vec![Filter {
            field: "lossless".to_string(),
            operator: Operator::Eq,
            value: "true".to_string(),
        }];
        let ranked = rank_audios(&formats, &filters);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].format_id, "flac");
    }
}
