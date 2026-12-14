use std::collections::HashMap;

use savor_domain::errors::SavorError;

use crate::hls::model::{
    HlsByteRange, HlsKey, HlsMap, HlsMasterPlaylist, HlsMediaPlaylist, HlsMediaRendition,
    HlsMediaType, HlsPlaylist, HlsPlaylistType, HlsResolution, HlsSegment, HlsVariantStream,
};

/// Erros de parsing de playlists HLS.
#[derive(Debug, Clone, thiserror::Error)]
pub enum HlsParseError {
    #[error("Manifest HLS não inicia com #EXTM3U")]
    InvalidHeader,
    #[error("Manifest vazio ou sem conteúdo válido")]
    EmptyManifest,
    #[error("Tag HLS malformada ou inválida na linha {line}: {reason}")]
    MalformedTag { line: usize, reason: String },
    #[error("Linha URI ausente após tag dependente na linha {line}")]
    MissingUri { line: usize },
    #[error("Tipo de playlist desconhecido ou indisponível")]
    UnknownPlaylistType,
    #[error(transparent)]
    Core(#[from] SavorError),
}

impl PartialEq for HlsParseError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::InvalidHeader, Self::InvalidHeader) => true,
            (Self::EmptyManifest, Self::EmptyManifest) => true,
            (
                Self::MalformedTag {
                    line: l1,
                    reason: r1,
                },
                Self::MalformedTag {
                    line: l2,
                    reason: r2,
                },
            ) => l1 == l2 && r1 == r2,
            (Self::MissingUri { line: l1 }, Self::MissingUri { line: l2 }) => l1 == l2,
            (Self::UnknownPlaylistType, Self::UnknownPlaylistType) => true,
            (Self::Core(e1), Self::Core(e2)) => {
                e1.code == e2.code && e1.user_message == e2.user_message
            }
            _ => false,
        }
    }
}

impl HlsParseError {
    pub fn to_savor_error(&self) -> SavorError {
        match self {
            Self::Core(err) => err.clone(),
            other => SavorError::format("HLS_PARSE_ERROR", other.to_string()),
        }
    }
}

impl From<HlsParseError> for SavorError {
    fn from(err: HlsParseError) -> Self {
        err.to_savor_error()
    }
}

/// Auxiliar para parsing de atributos no formato `KEY=VALUE` ou `KEY="VALUE"`.
pub fn parse_attributes(attr_str: &str) -> HashMap<String, String> {
    let mut attrs = HashMap::new();
    let mut chars = attr_str.chars().peekable();

    while chars.peek().is_some() {
        // Ignora espaços e vírgulas iniciais
        while let Some(&c) = chars.peek() {
            if c == ',' || c == ' ' || c == '\t' {
                chars.next();
            } else {
                break;
            }
        }
        if chars.peek().is_none() {
            break;
        }

        // Lê a chave até o '='
        let mut key = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' {
                chars.next();
                break;
            }
            key.push(c);
            chars.next();
        }
        let key = key.trim().to_uppercase();
        if key.is_empty() {
            continue;
        }

        // Lê o valor
        let mut val = String::new();
        if let Some(&'"') = chars.peek() {
            chars.next(); // consome aspa inicial
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                val.push(c);
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c == ',' || c == '\r' || c == '\n' {
                    break;
                }
                val.push(c);
                chars.next();
            }
        }
        attrs.insert(key, val.trim().to_string());
    }

    attrs
}

fn parse_byte_range(val: &str) -> Option<HlsByteRange> {
    let parts: Vec<&str> = val.split('@').collect();
    if parts.is_empty() {
        return None;
    }
    let length = parts[0].trim().parse::<u64>().ok()?;
    let offset = if parts.len() > 1 {
        parts[1].trim().parse::<u64>().ok()
    } else {
        None
    };
    Some(HlsByteRange { length, offset })
}

fn parse_resolution(val: &str) -> Option<HlsResolution> {
    let parts: Vec<&str> = val.split('x').collect();
    if parts.len() == 2 {
        let w = parts[0].trim().parse::<u64>().ok()?;
        let h = parts[1].trim().parse::<u64>().ok()?;
        Some(HlsResolution {
            width: w,
            height: h,
        })
    } else {
        None
    }
}

/// Faz o parsing de uma playlist HLS (Master ou Media) em formato M3U8 string.
pub fn parse_hls_playlist(content: &str) -> Result<HlsPlaylist, HlsParseError> {
    let content = content.trim_start_matches('\u{feff}'); // Remove BOM UTF-8 se presente
    let lines: Vec<(usize, &str)> = content
        .lines()
        .enumerate()
        .map(|(idx, l)| (idx + 1, l.trim()))
        .filter(|(_, l)| !l.is_empty())
        .collect();

    if lines.is_empty() {
        return Err(HlsParseError::EmptyManifest);
    }

    if !lines[0].1.starts_with("#EXTM3U") {
        return Err(HlsParseError::InvalidHeader);
    }

    // Identifica se é Master ou Media Playlist
    let is_master = lines.iter().any(|(_, l)| {
        l.starts_with("#EXT-X-STREAM-INF")
            || l.starts_with("#EXT-X-MEDIA:")
            || l.starts_with("#EXT-X-I-FRAME-STREAM-INF")
    });

    if is_master {
        parse_master_playlist(&lines)
    } else {
        parse_media_playlist(&lines)
    }
}

fn parse_master_playlist(lines: &[(usize, &str)]) -> Result<HlsPlaylist, HlsParseError> {
    let mut version = None;
    let mut independent_segments = false;
    let mut variants = Vec::new();
    let mut renditions = Vec::new();

    let mut pending_variant: Option<(usize, HashMap<String, String>)> = None;

    for &(line_idx, line) in lines {
        if line.starts_with("#EXTM3U") {
            continue;
        }

        if let Some(val) = line.strip_prefix("#EXT-X-VERSION:") {
            let v = val
                .parse::<u32>()
                .map_err(|_| HlsParseError::MalformedTag {
                    line: line_idx,
                    reason: format!("Versão inválida: '{val}'"),
                })?;
            version = Some(v);
            continue;
        }

        if line.starts_with("#EXT-X-INDEPENDENT-SEGMENTS") {
            independent_segments = true;
            continue;
        }

        if let Some(attr_str) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let attrs = parse_attributes(attr_str);
            pending_variant = Some((line_idx, attrs));
            continue;
        }

        if let Some(attr_str) = line.strip_prefix("#EXT-X-MEDIA:") {
            let attrs = parse_attributes(attr_str);
            let media_type_str = attrs
                .get("TYPE")
                .ok_or_else(|| HlsParseError::MalformedTag {
                    line: line_idx,
                    reason: "Tag #EXT-X-MEDIA sem atributo TYPE".to_string(),
                })?;

            let media_type = match media_type_str.to_uppercase().as_str() {
                "AUDIO" => HlsMediaType::Audio,
                "VIDEO" => HlsMediaType::Video,
                "SUBTITLES" => HlsMediaType::Subtitles,
                "CLOSED-CAPTIONS" => HlsMediaType::ClosedCaptions,
                other => {
                    return Err(HlsParseError::MalformedTag {
                        line: line_idx,
                        reason: format!("Tipo de mídia desconhecido: '{other}'"),
                    })
                }
            };

            let group_id =
                attrs
                    .get("GROUP-ID")
                    .cloned()
                    .ok_or_else(|| HlsParseError::MalformedTag {
                        line: line_idx,
                        reason: "Tag #EXT-X-MEDIA sem GROUP-ID".to_string(),
                    })?;

            let name = attrs
                .get("NAME")
                .cloned()
                .ok_or_else(|| HlsParseError::MalformedTag {
                    line: line_idx,
                    reason: "Tag #EXT-X-MEDIA sem NAME".to_string(),
                })?;

            let is_default = attrs
                .get("DEFAULT")
                .map(|v| v.eq_ignore_ascii_case("YES"))
                .unwrap_or(false);
            let autoselect = attrs
                .get("AUTOSELECT")
                .map(|v| v.eq_ignore_ascii_case("YES"))
                .unwrap_or(false);

            renditions.push(HlsMediaRendition {
                media_type,
                group_id,
                name,
                language: attrs.get("LANGUAGE").cloned(),
                is_default,
                autoselect,
                uri: attrs.get("URI").cloned(),
                channels: attrs.get("CHANNELS").cloned(),
            });
            continue;
        }

        // Se for outra tag iniciada por #, ignora ou processa se necessário
        if line.starts_with('#') {
            continue;
        }

        // Se for linha de URI e tiver variante pendente
        if let Some((tag_line, attrs)) = pending_variant.take() {
            let bw_str = attrs
                .get("BANDWIDTH")
                .ok_or_else(|| HlsParseError::MalformedTag {
                    line: tag_line,
                    reason: "#EXT-X-STREAM-INF sem BANDWIDTH".to_string(),
                })?;
            let bandwidth = bw_str
                .parse::<u64>()
                .map_err(|_| HlsParseError::MalformedTag {
                    line: tag_line,
                    reason: format!("BANDWIDTH inválido: '{bw_str}'"),
                })?;

            let average_bandwidth = attrs
                .get("AVERAGE-BANDWIDTH")
                .and_then(|s| s.parse::<u64>().ok());
            let resolution = attrs.get("RESOLUTION").and_then(|s| parse_resolution(s));
            let frame_rate = attrs.get("FRAME-RATE").and_then(|s| s.parse::<f64>().ok());

            variants.push(HlsVariantStream {
                uri: line.to_string(),
                bandwidth,
                average_bandwidth,
                resolution,
                codecs: attrs.get("CODECS").cloned(),
                frame_rate,
                audio_group: attrs.get("AUDIO").cloned(),
                video_group: attrs.get("VIDEO").cloned(),
                subtitles_group: attrs.get("SUBTITLES").cloned(),
                captions_group: attrs.get("CLOSED-CAPTIONS").cloned(),
            });
        }
    }

    if let Some((line_idx, _)) = pending_variant {
        return Err(HlsParseError::MissingUri { line: line_idx });
    }

    Ok(HlsPlaylist::Master(HlsMasterPlaylist {
        version,
        independent_segments,
        variants,
        renditions,
    }))
}

fn parse_media_playlist(lines: &[(usize, &str)]) -> Result<HlsPlaylist, HlsParseError> {
    let mut version = None;
    let mut target_duration = 0.0;
    let mut media_sequence = 0u64;
    let mut discontinuity_sequence = 0u64;
    let mut playlist_type = None;
    let mut is_endlist = false;
    let mut init_segment = None;
    let mut independent_segments = false;

    let mut segments = Vec::new();

    let mut pending_extinf: Option<(usize, f64, Option<String>)> = None;
    let mut pending_byte_range: Option<HlsByteRange> = None;
    let mut pending_discontinuity = false;
    let mut current_key: Option<HlsKey> = None;
    let mut current_seq = 0u64;
    let mut current_init_segment: Option<HlsMap> = None;
    let mut discontinuity_count = 0u64;

    for &(line_idx, line) in lines {
        if line.starts_with("#EXTM3U") {
            continue;
        }

        if let Some(val) = line.strip_prefix("#EXT-X-VERSION:") {
            let v = val
                .parse::<u32>()
                .map_err(|_| HlsParseError::MalformedTag {
                    line: line_idx,
                    reason: format!("Versão inválida: '{val}'"),
                })?;
            version = Some(v);
            continue;
        }

        if let Some(val) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            let td = val
                .parse::<f64>()
                .map_err(|_| HlsParseError::MalformedTag {
                    line: line_idx,
                    reason: format!("TARGETDURATION inválido: '{val}'"),
                })?;
            target_duration = td;
            continue;
        }

        if let Some(val) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            let ms = val
                .parse::<u64>()
                .map_err(|_| HlsParseError::MalformedTag {
                    line: line_idx,
                    reason: format!("MEDIA-SEQUENCE inválido: '{val}'"),
                })?;
            media_sequence = ms;
            current_seq = ms;
            continue;
        }

        if let Some(val) = line.strip_prefix("#EXT-X-DISCONTINUITY-SEQUENCE:") {
            let ds = val
                .parse::<u64>()
                .map_err(|_| HlsParseError::MalformedTag {
                    line: line_idx,
                    reason: format!("DISCONTINUITY-SEQUENCE inválido: '{val}'"),
                })?;
            discontinuity_sequence = ds;
            continue;
        }

        if let Some(val) = line.strip_prefix("#EXT-X-PLAYLIST-TYPE:") {
            let pt = match val.trim().to_uppercase().as_str() {
                "VOD" => HlsPlaylistType::Vod,
                "EVENT" => HlsPlaylistType::Event,
                other => {
                    return Err(HlsParseError::MalformedTag {
                        line: line_idx,
                        reason: format!("PLAYLIST-TYPE desconhecido: '{other}'"),
                    })
                }
            };
            playlist_type = Some(pt);
            continue;
        }

        if line.starts_with("#EXT-X-ENDLIST") {
            is_endlist = true;
            continue;
        }

        if line.starts_with("#EXT-X-INDEPENDENT-SEGMENTS") {
            independent_segments = true;
            continue;
        }

        if let Some(attr_str) = line.strip_prefix("#EXT-X-MAP:") {
            let attrs = parse_attributes(attr_str);
            let uri = attrs
                .get("URI")
                .cloned()
                .ok_or_else(|| HlsParseError::MalformedTag {
                    line: line_idx,
                    reason: "#EXT-X-MAP sem URI".to_string(),
                })?;
            let byte_range = attrs.get("BYTERANGE").and_then(|s| parse_byte_range(s));
            let map = HlsMap {
                uri,
                byte_range,
                key: current_key.clone(),
            };
            if init_segment.is_none() {
                init_segment = Some(map.clone());
            }
            current_init_segment = Some(map);
            continue;
        }

        if let Some(attr_str) = line.strip_prefix("#EXT-X-KEY:") {
            let attrs = parse_attributes(attr_str);
            let method =
                attrs
                    .get("METHOD")
                    .cloned()
                    .ok_or_else(|| HlsParseError::MalformedTag {
                        line: line_idx,
                        reason: "#EXT-X-KEY sem METHOD".to_string(),
                    })?;

            if method.eq_ignore_ascii_case("NONE") {
                current_key = None;
            } else {
                current_key = Some(HlsKey {
                    method,
                    uri: attrs.get("URI").cloned(),
                    iv: attrs.get("IV").cloned(),
                    key_format: attrs.get("KEYFORMAT").cloned(),
                    key_format_versions: attrs.get("KEYFORMATVERSIONS").cloned(),
                });
            }
            continue;
        }

        if let Some(val) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            pending_byte_range = parse_byte_range(val);
            continue;
        }

        if line.starts_with("#EXT-X-DISCONTINUITY") {
            pending_discontinuity = true;
            discontinuity_count += 1;
            continue;
        }

        if let Some(val) = line.strip_prefix("#EXTINF:") {
            let parts: Vec<&str> = val.splitn(2, ',').collect();
            let duration_str = parts[0].trim();
            let duration =
                duration_str
                    .parse::<f64>()
                    .map_err(|_| HlsParseError::MalformedTag {
                        line: line_idx,
                        reason: format!("Duração em EXTINF inválida: '{duration_str}'"),
                    })?;
            let title = if parts.len() > 1 && !parts[1].trim().is_empty() {
                Some(parts[1].trim().to_string())
            } else {
                None
            };
            pending_extinf = Some((line_idx, duration, title));
            continue;
        }

        // Ignora outras tags iniciadas por #
        if line.starts_with('#') {
            continue;
        }

        // Linha de URI de segmento
        if let Some((_, duration, title)) = pending_extinf.take() {
            segments.push(HlsSegment {
                uri: line.to_string(),
                duration,
                title,
                byte_range: pending_byte_range.take(),
                discontinuity: pending_discontinuity,
                key: current_key.clone(),
                sequence_number: current_seq,
                init_segment: current_init_segment.clone(),
                discontinuity_sequence: discontinuity_sequence + discontinuity_count,
            });
            pending_discontinuity = false;
            current_seq += 1;
        }
    }

    if let Some((line_idx, _, _)) = pending_extinf {
        return Err(HlsParseError::MissingUri { line: line_idx });
    }

    Ok(HlsPlaylist::Media(HlsMediaPlaylist {
        version,
        target_duration,
        media_sequence,
        discontinuity_sequence,
        playlist_type,
        is_endlist,
        init_segment,
        segments,
        independent_segments,
    }))
}

#[cfg(test)]
mod map_key_tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use super::*;

    fn media(text: &str) -> HlsMediaPlaylist {
        match parse_hls_playlist(text).unwrap() {
            HlsPlaylist::Media(m) => m,
            HlsPlaylist::Master(_) => panic!("esperava playlist de mídia"),
        }
    }

    #[test]
    fn map_carries_key_in_effect_when_it_appears() {
        let m = media(
            "#EXTM3U\n#EXT-X-TARGETDURATION:2\n\
             #EXT-X-KEY:METHOD=AES-128,URI=\"k\",IV=0x00000000000000000000000000000001\n\
             #EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2,\ns.m4s\n#EXT-X-ENDLIST\n",
        );
        let map = m.segments[0].init_segment.clone().unwrap();
        assert_eq!(map.key.unwrap().uri.as_deref(), Some("k"));
    }

    #[test]
    fn map_before_key_has_no_key() {
        let m = media(
            "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MAP:URI=\"init.mp4\"\n\
             #EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:2,\ns.m4s\n#EXT-X-ENDLIST\n",
        );
        assert!(m.segments[0].init_segment.clone().unwrap().key.is_none());
        assert!(m.segments[0].key.is_some());
    }
}
