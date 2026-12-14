use std::borrow::Cow;

use savor_domain::errors::SavorError;

use crate::dash::model::{
    DashAdaptationSet, DashByteRange, DashContentProtection, DashContentType, DashInitialization,
    DashPeriod, DashRepresentation, DashSegmentBase, DashSegmentList, DashSegmentTemplate,
    DashSegmentUrl, DrmClassification, MpdDocument, MpdType, SegmentTimeline, SegmentTimelineEntry,
};

/// Erros de parsing de manifestos DASH (MPD).
#[derive(Debug, Clone, thiserror::Error)]
pub enum DashParseError {
    #[error("Manifesto MPD vazio ou sem conteúdo válido")]
    EmptyManifest,
    #[error("Manifesto MPD malformado ou XML inválido: {reason}")]
    InvalidXml { reason: String },
    #[error("Elemento MPD raiz <MPD> ausente no manifesto")]
    MissingRootMpd,
    #[error("Formato ISO 8601 de duração inválido: {duration}")]
    InvalidIsoDuration { duration: String },
    #[error("Data e hora ISO 8601 inválida no manifesto MPD: {value}")]
    InvalidIsoDateTime { value: String },
    #[error(transparent)]
    Core(#[from] SavorError),
}

impl PartialEq for DashParseError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::EmptyManifest, Self::EmptyManifest) => true,
            (Self::MissingRootMpd, Self::MissingRootMpd) => true,
            (Self::InvalidXml { reason: r1 }, Self::InvalidXml { reason: r2 }) => r1 == r2,
            (
                Self::InvalidIsoDuration { duration: d1 },
                Self::InvalidIsoDuration { duration: d2 },
            ) => d1 == d2,
            (Self::InvalidIsoDateTime { value: v1 }, Self::InvalidIsoDateTime { value: v2 }) => {
                v1 == v2
            }
            (Self::Core(e1), Self::Core(e2)) => {
                e1.code == e2.code && e1.user_message == e2.user_message
            }
            _ => false,
        }
    }
}

impl DashParseError {
    pub fn to_savor_error(&self) -> SavorError {
        match self {
            Self::Core(err) => err.clone(),
            other => SavorError::format("DASH_PARSE_ERROR", other.to_string()),
        }
    }
}

/// Lê um atributo de duração ISO 8601 opcional.
fn optional_duration_attr(start_tag: &str, attr: &str) -> Result<Option<f64>, DashParseError> {
    match get_attribute(start_tag, attr) {
        Some(raw) => Ok(Some(parse_iso_duration(&raw)?)),
        None => Ok(None),
    }
}

/// Realiza o parsing de um manifesto XML MPD DASH.
///
/// Cada nível (MPD, Period, AdaptationSet, Representation) guarda só o `<BaseURL>`,
/// `<SegmentTemplate>`, `<SegmentList>` e `<SegmentBase>` que são filhos diretos dele: nada de
/// um irmão ou de um descendente vaza para outro nível. A exceção é o `<SegmentTemplate>`, que
/// já sai com os atributos que faltavam herdados do AdaptationSet e do Period (norma DASH).
pub fn parse_mpd(xml_content: &str) -> Result<MpdDocument, DashParseError> {
    let trimmed = xml_content.trim();
    if trimmed.is_empty() {
        return Err(DashParseError::EmptyManifest);
    }

    let mpd_node = find_element(trimmed, "MPD").ok_or(DashParseError::MissingRootMpd)?;

    // Atributos raiz <MPD>
    let mpd_type = if get_attribute(mpd_node.start_tag, "type")
        .is_some_and(|t| t.eq_ignore_ascii_case("dynamic"))
    {
        MpdType::Dynamic
    } else {
        MpdType::Static
    };

    let media_presentation_duration_secs =
        optional_duration_attr(mpd_node.start_tag, "mediaPresentationDuration")?;
    let min_buffer_time_secs = optional_duration_attr(mpd_node.start_tag, "minBufferTime")?;
    let minimum_update_period_secs =
        optional_duration_attr(mpd_node.start_tag, "minimumUpdatePeriod")?;
    let time_shift_buffer_depth_secs =
        optional_duration_attr(mpd_node.start_tag, "timeShiftBufferDepth")?;
    let suggested_presentation_delay_secs =
        optional_duration_attr(mpd_node.start_tag, "suggestedPresentationDelay")?;

    // availabilityStartTime só importa no MPD dinâmico; num estático malformado é ignorado.
    let availability_start_time_epoch_secs =
        match get_attribute(mpd_node.start_tag, "availabilityStartTime") {
            Some(raw) => match parse_iso_datetime_epoch_secs(&raw) {
                Ok(secs) => Some(secs),
                Err(err) if mpd_type == MpdType::Dynamic => return Err(err),
                Err(_) => None,
            },
            None => None,
        };

    let profiles = get_attribute(mpd_node.start_tag, "profiles").map(|s| s.to_string());
    let mpd_base_url = direct_child_text(mpd_node.inner_content, "BaseURL");

    // Períodos (<Period>)
    let period_nodes = find_all_elements(mpd_node.inner_content, "Period");
    let mut periods = Vec::new();

    for p_node in period_nodes {
        let p_id = get_attribute(p_node.start_tag, "id").map(|s| s.to_string());
        let p_start = optional_duration_attr(p_node.start_tag, "start")?;
        let p_dur = optional_duration_attr(p_node.start_tag, "duration")?;
        let p_base_url = direct_child_text(p_node.inner_content, "BaseURL");
        let p_template_raw = direct_child(p_node.inner_content, "SegmentTemplate")
            .map(|n| RawSegmentTemplate::parse(&n));
        let p_segment_template = p_template_raw
            .clone()
            .map(RawSegmentTemplate::into_template);
        let p_segment_list =
            direct_child(p_node.inner_content, "SegmentList").map(|n| parse_segment_list_node(&n));
        let p_segment_base =
            direct_child(p_node.inner_content, "SegmentBase").map(|n| parse_segment_base_node(&n));

        // AdaptationSets (<AdaptationSet>)
        let aset_nodes = find_all_elements(p_node.inner_content, "AdaptationSet");
        let mut adaptation_sets = Vec::new();

        for a_node in aset_nodes {
            let a_id = get_attribute(a_node.start_tag, "id").and_then(|s| s.parse::<u32>().ok());
            let a_mime = get_attribute(a_node.start_tag, "mimeType").map(|s| s.to_string());
            let a_lang = get_attribute(a_node.start_tag, "lang").map(|s| s.to_string());
            let a_content_type_str = get_attribute(a_node.start_tag, "contentType");
            let a_content_type =
                parse_content_type(a_content_type_str.as_deref(), a_mime.as_deref());
            let a_codecs = get_attribute(a_node.start_tag, "codecs").map(|s| s.to_string());

            let a_base_url = direct_child_text(a_node.inner_content, "BaseURL");

            let a_content_protections = parse_content_protections(a_node.inner_content);

            // SegmentTemplate do AdaptationSet herda o que faltar do Period.
            let a_template_own = direct_child(a_node.inner_content, "SegmentTemplate")
                .map(|n| RawSegmentTemplate::parse(&n));
            let a_has_own_template = a_template_own.is_some();
            let a_template_effective = match (a_template_own, &p_template_raw) {
                (Some(own), Some(parent)) => Some(own.inherit_from(parent)),
                (Some(own), None) => Some(own),
                (None, parent) => parent.clone(),
            };
            // Sem SegmentTemplate próprio o AdaptationSet fica sem (a resolução sobe ao Period).
            let a_segment_template = a_template_effective
                .clone()
                .filter(|_| a_has_own_template)
                .map(RawSegmentTemplate::into_template);
            let a_segment_list = direct_child(a_node.inner_content, "SegmentList")
                .map(|n| parse_segment_list_node(&n));
            let a_segment_base = direct_child(a_node.inner_content, "SegmentBase")
                .map(|n| parse_segment_base_node(&n));

            // Representations (<Representation>)
            let rep_nodes = find_all_elements(a_node.inner_content, "Representation");
            let mut representations = Vec::new();

            for r_node in rep_nodes {
                let r_id = get_attribute(r_node.start_tag, "id")
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "unknown".to_string());
                let r_bandwidth = get_attribute(r_node.start_tag, "bandwidth")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                let r_width =
                    get_attribute(r_node.start_tag, "width").and_then(|s| s.parse::<u64>().ok());
                let r_height =
                    get_attribute(r_node.start_tag, "height").and_then(|s| s.parse::<u64>().ok());
                let r_frame_rate =
                    get_attribute(r_node.start_tag, "frameRate").and_then(|s| parse_frame_rate(&s));
                let r_codecs = get_attribute(r_node.start_tag, "codecs")
                    .map(|s| s.to_string())
                    .or_else(|| a_codecs.clone());
                let r_audio_sampling_rate = get_attribute(r_node.start_tag, "audioSamplingRate")
                    .and_then(|s| s.parse::<u32>().ok());
                let r_mime = get_attribute(r_node.start_tag, "mimeType")
                    .map(|s| s.to_string())
                    .or_else(|| a_mime.clone());
                let r_base_url = direct_child_text(r_node.inner_content, "BaseURL");

                let r_content_protections = parse_content_protections(r_node.inner_content);
                // SegmentTemplate da Representation herda o que faltar do AdaptationSet/Period.
                let r_segment_template =
                    direct_child(r_node.inner_content, "SegmentTemplate").map(|n| {
                        let own = RawSegmentTemplate::parse(&n);
                        match &a_template_effective {
                            Some(parent) => own.inherit_from(parent),
                            None => own,
                        }
                        .into_template()
                    });
                let r_segment_list = direct_child(r_node.inner_content, "SegmentList")
                    .map(|n| parse_segment_list_node(&n));
                let r_segment_base = direct_child(r_node.inner_content, "SegmentBase")
                    .map(|n| parse_segment_base_node(&n));

                representations.push(DashRepresentation {
                    id: r_id,
                    bandwidth: r_bandwidth,
                    width: r_width,
                    height: r_height,
                    frame_rate: r_frame_rate,
                    codecs: r_codecs,
                    audio_sampling_rate: r_audio_sampling_rate,
                    mime_type: r_mime,
                    base_url: r_base_url,
                    content_protections: r_content_protections,
                    segment_template: r_segment_template,
                    segment_list: r_segment_list,
                    segment_base: r_segment_base,
                });
            }

            adaptation_sets.push(DashAdaptationSet {
                id: a_id,
                mime_type: a_mime,
                content_type: a_content_type,
                lang: a_lang,
                base_url: a_base_url,
                content_protections: a_content_protections,
                representations,
                segment_template: a_segment_template,
                segment_list: a_segment_list,
                segment_base: a_segment_base,
            });
        }

        periods.push(DashPeriod {
            id: p_id,
            start_secs: p_start,
            duration_secs: p_dur,
            base_url: p_base_url,
            adaptation_sets,
            segment_template: p_segment_template,
            segment_list: p_segment_list,
            segment_base: p_segment_base,
        });
    }

    Ok(MpdDocument {
        mpd_type,
        media_presentation_duration_secs,
        min_buffer_time_secs,
        minimum_update_period_secs,
        profiles,
        base_url: mpd_base_url,
        periods,
        availability_start_time_epoch_secs,
        time_shift_buffer_depth_secs,
        suggested_presentation_delay_secs,
    })
}

/// Analisa a classificação de DRM com base em `schemeIdUri` e atributos/elementos associados.
pub fn classify_drm(scheme_id_uri: &str, value: Option<&str>) -> DrmClassification {
    let lower_uri = scheme_id_uri.to_lowercase();

    if lower_uri.contains("edef8ba7-79a6-4ace-a3c8-27dcd51d21ed") {
        DrmClassification::Widevine
    } else if lower_uri.contains("9a04f07d-989c-415d-9f06-710911a35046") {
        DrmClassification::PlayReady
    } else if lower_uri.contains("94ce8607-077e-414d-8452-455dce0e269d") {
        DrmClassification::FairPlay
    } else if lower_uri.contains("e2719d58-a985-4f7c-94a9-73edef116615")
        || (lower_uri.contains("mp4protection")
            && value
                .map(|v| v.eq_ignore_ascii_case("clearkey"))
                .unwrap_or(false))
    {
        // Conteúdo criptografado com ClearKey: continua exigindo descriptografia, que o Savor
        // não faz (ver `DrmClassification::requires_decryption`).
        DrmClassification::LegitimateClearKey
    } else if scheme_id_uri.is_empty() {
        DrmClassification::Clear
    } else {
        DrmClassification::UnknownDrm(scheme_id_uri.to_string())
    }
}

/// Extrai blocos `<ContentProtection>` em um trecho XML.
fn parse_content_protections(xml_fragment: &str) -> Vec<DashContentProtection> {
    let cp_nodes = find_all_elements(xml_fragment, "ContentProtection");
    let mut protections = Vec::new();

    for cp_node in cp_nodes {
        let scheme_id_uri = get_attribute(cp_node.start_tag, "schemeIdUri")
            .map(|s| s.to_string())
            .unwrap_or_default();
        let value = get_attribute(cp_node.start_tag, "value").map(|s| s.to_string());
        let default_kid = get_attribute(cp_node.start_tag, "cenc:default_KID")
            .map(|s| s.replace('-', "").to_lowercase());
        let pssh = extract_child_text(cp_node.inner_content, "cenc:pssh")
            .or_else(|| extract_child_text(cp_node.inner_content, "pssh"));

        let classification = classify_drm(&scheme_id_uri, value.as_deref());

        protections.push(DashContentProtection {
            scheme_id_uri,
            value,
            pssh,
            default_kid,
            classification,
        });
    }

    protections
}

/// `<SegmentTemplate>` lido com cada atributo opcional, para a herança entre níveis.
#[derive(Debug, Clone, Default)]
struct RawSegmentTemplate {
    media: Option<String>,
    initialization: Option<String>,
    timescale: Option<u64>,
    duration: Option<u64>,
    start_number: Option<u64>,
    presentation_time_offset: Option<u64>,
    segment_timeline: Option<SegmentTimeline>,
}

impl RawSegmentTemplate {
    fn parse(node: &XmlElement<'_>) -> Self {
        let num = |attr: &str| {
            get_attribute(node.start_tag, attr).and_then(|s| s.trim().parse::<u64>().ok())
        };
        Self {
            media: get_attribute(node.start_tag, "media").map(|s| s.to_string()),
            initialization: get_attribute(node.start_tag, "initialization").map(|s| s.to_string()),
            timescale: num("timescale"),
            duration: num("duration"),
            start_number: num("startNumber"),
            presentation_time_offset: num("presentationTimeOffset"),
            segment_timeline: find_element(node.inner_content, "SegmentTimeline")
                .map(|tl| parse_segment_timeline(&tl)),
        }
    }

    /// Completa os atributos ausentes com os do nível de cima (`parent`).
    fn inherit_from(self, parent: &RawSegmentTemplate) -> Self {
        Self {
            media: self.media.or_else(|| parent.media.clone()),
            initialization: self
                .initialization
                .or_else(|| parent.initialization.clone()),
            timescale: self.timescale.or(parent.timescale),
            duration: self.duration.or(parent.duration),
            start_number: self.start_number.or(parent.start_number),
            presentation_time_offset: self
                .presentation_time_offset
                .or(parent.presentation_time_offset),
            segment_timeline: self
                .segment_timeline
                .or_else(|| parent.segment_timeline.clone()),
        }
    }

    fn into_template(self) -> DashSegmentTemplate {
        DashSegmentTemplate {
            media: self.media,
            initialization: self.initialization,
            timescale: self.timescale.unwrap_or(1),
            duration: self.duration,
            start_number: self.start_number.unwrap_or(1),
            presentation_time_offset: self.presentation_time_offset,
            segment_timeline: self.segment_timeline,
        }
    }
}

/// Lê as entradas `<S t d r>` de uma `<SegmentTimeline>`.
fn parse_segment_timeline(tl_node: &XmlElement<'_>) -> SegmentTimeline {
    let entries = find_all_elements(tl_node.inner_content, "S")
        .into_iter()
        .map(|s_node| SegmentTimelineEntry {
            t: get_attribute(s_node.start_tag, "t").and_then(|s| s.trim().parse::<u64>().ok()),
            d: get_attribute(s_node.start_tag, "d")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0),
            r: get_attribute(s_node.start_tag, "r")
                .and_then(|s| s.trim().parse::<i64>().ok())
                .unwrap_or(0),
        })
        .collect();
    SegmentTimeline { entries }
}

/// Extrai o elemento `<SegmentTemplate>` (e seu filho `<SegmentTimeline>`) em um trecho XML.
///
/// Busca o primeiro `<SegmentTemplate>` do trecho, sem herança. O `parse_mpd` usa só os filhos
/// diretos de cada nível e aplica a herança entre níveis.
pub fn parse_segment_template(xml_fragment: &str) -> Option<DashSegmentTemplate> {
    let tmpl_node = find_element(xml_fragment, "SegmentTemplate")?;
    Some(RawSegmentTemplate::parse(&tmpl_node).into_template())
}

/// Faz o parsing de uma string de byte range DASH (ex: `"0-499"` -> `DashByteRange { start: 0, end: 499 }`).
pub fn parse_byte_range(val: &str) -> Option<DashByteRange> {
    let trimmed = val.trim();
    let parts: Vec<&str> = trimmed.split('-').collect();
    if parts.len() == 2 {
        let start = parts[0].trim().parse::<u64>().ok()?;
        let end = parts[1].trim().parse::<u64>().ok()?;
        if start <= end {
            return Some(DashByteRange { start, end });
        }
    }
    None
}

/// Extrai o elemento `<Initialization>` em um trecho XML.
pub fn parse_initialization(xml_fragment: &str) -> Option<DashInitialization> {
    let init_node = find_element(xml_fragment, "Initialization")?;
    let source_url = get_attribute(init_node.start_tag, "sourceURL").map(|s| s.to_string());
    let range = get_attribute(init_node.start_tag, "range").and_then(|s| parse_byte_range(&s));
    Some(DashInitialization { source_url, range })
}

/// Extrai todos os elementos `<SegmentURL>` em um trecho XML.
pub fn parse_segment_urls(xml_fragment: &str) -> Vec<DashSegmentUrl> {
    let seg_nodes = find_all_elements(xml_fragment, "SegmentURL");
    let mut urls = Vec::new();
    for seg_node in seg_nodes {
        let media = get_attribute(seg_node.start_tag, "media").map(|s| s.to_string());
        let media_range = get_attribute(seg_node.start_tag, "mediaRange")
            .or_else(|| get_attribute(seg_node.start_tag, "range"))
            .and_then(|s| parse_byte_range(&s));
        let index_range =
            get_attribute(seg_node.start_tag, "indexRange").and_then(|s| parse_byte_range(&s));
        urls.push(DashSegmentUrl {
            media,
            media_range,
            index_range,
            start_time: None,
            duration: None,
        });
    }
    urls
}

/// Grava em cada `<SegmentURL>` o início e a duração vindos da `<SegmentTimeline>`, na ordem.
/// Um `<S r="-1">` repete até o próximo `S@t` ou até acabarem as `<SegmentURL>`.
fn apply_timeline_to_segment_urls(timeline: &SegmentTimeline, urls: &mut [DashSegmentUrl]) {
    let mut slot = 0usize;
    let mut current_time = 0u64;
    for (idx, entry) in timeline.entries.iter().enumerate() {
        if let Some(t) = entry.t {
            current_time = t;
        }
        let repeats = if entry.r >= 0 {
            (entry.r as u64).saturating_add(1)
        } else {
            match timeline.entries.get(idx + 1).and_then(|next| next.t) {
                Some(next_t) if entry.d > 0 && next_t > current_time => {
                    (next_t - current_time).div_ceil(entry.d)
                }
                Some(_) => 1,
                None => u64::MAX,
            }
        };
        let mut done = 0u64;
        while done < repeats {
            let Some(url) = urls.get_mut(slot) else {
                return;
            };
            url.start_time = Some(current_time);
            url.duration = Some(entry.d);
            slot += 1;
            done += 1;
            current_time = current_time.saturating_add(entry.d);
        }
    }
}

fn parse_segment_list_node(list_node: &XmlElement<'_>) -> DashSegmentList {
    let timescale = get_attribute(list_node.start_tag, "timescale")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(1);
    let duration =
        get_attribute(list_node.start_tag, "duration").and_then(|s| s.trim().parse::<u64>().ok());
    let start_number = get_attribute(list_node.start_tag, "startNumber")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(1);
    let initialization = parse_initialization(list_node.inner_content);
    let mut segment_urls = parse_segment_urls(list_node.inner_content);
    if let Some(tl_node) = find_element(list_node.inner_content, "SegmentTimeline") {
        apply_timeline_to_segment_urls(&parse_segment_timeline(&tl_node), &mut segment_urls);
    }

    DashSegmentList {
        timescale,
        duration,
        start_number,
        initialization,
        segment_urls,
    }
}

/// Extrai o elemento `<SegmentList>` em um trecho XML.
pub fn parse_segment_list(xml_fragment: &str) -> Option<DashSegmentList> {
    let list_node = find_element(xml_fragment, "SegmentList")?;
    Some(parse_segment_list_node(&list_node))
}

fn parse_segment_base_node(base_node: &XmlElement<'_>) -> DashSegmentBase {
    let timescale = get_attribute(base_node.start_tag, "timescale")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(1);
    let index_range =
        get_attribute(base_node.start_tag, "indexRange").and_then(|s| parse_byte_range(&s));
    let initialization = parse_initialization(base_node.inner_content);

    DashSegmentBase {
        timescale,
        index_range,
        initialization,
    }
}

/// Extrai o elemento `<SegmentBase>` em um trecho XML.
pub fn parse_segment_base(xml_fragment: &str) -> Option<DashSegmentBase> {
    let base_node = find_element(xml_fragment, "SegmentBase")?;
    Some(parse_segment_base_node(&base_node))
}

fn parse_content_type(ct_str: Option<&str>, mime_str: Option<&str>) -> Option<DashContentType> {
    if let Some(ct) = ct_str {
        match ct.to_lowercase().as_str() {
            "video" => Some(DashContentType::Video),
            "audio" => Some(DashContentType::Audio),
            "text" | "subtitles" => Some(DashContentType::Text),
            other => Some(DashContentType::Other(other.to_string())),
        }
    } else if let Some(mime) = mime_str {
        if mime.starts_with("video/") {
            Some(DashContentType::Video)
        } else if mime.starts_with("audio/") {
            Some(DashContentType::Audio)
        } else if mime.starts_with("text/") || mime.contains("vtt") || mime.contains("ttml") {
            Some(DashContentType::Text)
        } else {
            None
        }
    } else {
        None
    }
}

fn parse_frame_rate(fr_str: &str) -> Option<f64> {
    if let Some((num, den)) = fr_str.split_once('/') {
        let n: f64 = num.parse().ok()?;
        let d: f64 = den.parse().ok()?;
        if d != 0.0 {
            Some(n / d)
        } else {
            None
        }
    } else {
        fr_str.parse().ok()
    }
}

/// Converte uma duração ISO 8601 em segundos (ex: `"PT1H2M3.45S"` -> `3723.45`).
pub fn parse_iso_duration(s: &str) -> Result<f64, DashParseError> {
    let raw = s.trim();
    if !raw.starts_with('P') {
        return Err(DashParseError::InvalidIsoDuration {
            duration: raw.to_string(),
        });
    }

    let mut seconds = 0.0;
    let mut current_num = String::new();
    let mut in_time = false;

    for ch in raw.chars().skip(1) {
        match ch {
            'T' => {
                in_time = true;
            }
            '0'..='9' | '.' => {
                current_num.push(ch);
            }
            'Y' => {
                let years: f64 =
                    current_num
                        .parse()
                        .map_err(|_| DashParseError::InvalidIsoDuration {
                            duration: raw.to_string(),
                        })?;
                seconds += years * 365.25 * 86400.0;
                current_num.clear();
            }
            'M' if !in_time => {
                let months: f64 =
                    current_num
                        .parse()
                        .map_err(|_| DashParseError::InvalidIsoDuration {
                            duration: raw.to_string(),
                        })?;
                seconds += months * 30.4375 * 86400.0;
                current_num.clear();
            }
            'D' => {
                let days: f64 =
                    current_num
                        .parse()
                        .map_err(|_| DashParseError::InvalidIsoDuration {
                            duration: raw.to_string(),
                        })?;
                seconds += days * 86400.0;
                current_num.clear();
            }
            'H' if in_time => {
                let hours: f64 =
                    current_num
                        .parse()
                        .map_err(|_| DashParseError::InvalidIsoDuration {
                            duration: raw.to_string(),
                        })?;
                seconds += hours * 3600.0;
                current_num.clear();
            }
            'M' if in_time => {
                let mins: f64 =
                    current_num
                        .parse()
                        .map_err(|_| DashParseError::InvalidIsoDuration {
                            duration: raw.to_string(),
                        })?;
                seconds += mins * 60.0;
                current_num.clear();
            }
            'S' if in_time => {
                let secs: f64 =
                    current_num
                        .parse()
                        .map_err(|_| DashParseError::InvalidIsoDuration {
                            duration: raw.to_string(),
                        })?;
                seconds += secs;
                current_num.clear();
            }
            _ => {
                return Err(DashParseError::InvalidIsoDuration {
                    duration: raw.to_string(),
                });
            }
        }
    }

    Ok(seconds)
}

/// Converte uma data e hora ISO 8601 (`xs:dateTime`) em segundos desde a época Unix (UTC).
///
/// Aceita `AAAA-MM-DDThh:mm:ss[.fração][Z|±hh:mm|±hhmm]`. Sem fuso, vale UTC (DASH-IF IOP).
pub fn parse_iso_datetime_epoch_secs(s: &str) -> Result<f64, DashParseError> {
    let raw = s.trim();
    let invalid = || DashParseError::InvalidIsoDateTime {
        value: raw.to_string(),
    };

    let (date, time) = raw.split_once(['T', 't']).ok_or_else(invalid)?;

    let mut date_parts = date.splitn(3, '-');
    let year: i64 = date_parts
        .next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(invalid)?;
    let month: i64 = date_parts
        .next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(invalid)?;
    let day: i64 = date_parts
        .next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(invalid)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return Err(invalid());
    }

    // Fuso: `Z`, `+hh:mm`, `-hh:mm`, `+hhmm` ou nada (UTC).
    let (clock, offset_secs) = if let Some(clock) = time.strip_suffix(['Z', 'z']) {
        (clock, 0i64)
    } else if let Some(idx) = time.rfind(['+', '-']) {
        let (clock, tz) = time.split_at(idx);
        let sign = if tz.starts_with('-') { -1 } else { 1 };
        let digits: String = tz[1..].chars().filter(|c| *c != ':').collect();
        if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid());
        }
        let hours: i64 = digits[..2].parse().map_err(|_| invalid())?;
        let minutes: i64 = digits[2..].parse().map_err(|_| invalid())?;
        (clock, sign * (hours * 3600 + minutes * 60))
    } else {
        (time, 0i64)
    };

    let mut clock_parts = clock.splitn(3, ':');
    let hour: i64 = clock_parts
        .next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(invalid)?;
    let minute: i64 = clock_parts
        .next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(invalid)?;
    let second: f64 = clock_parts
        .next()
        .and_then(|v| v.parse().ok())
        .ok_or_else(invalid)?;
    if !(0..=24).contains(&hour) || !(0..=59).contains(&minute) || !(0.0..61.0).contains(&second) {
        return Err(invalid());
    }

    let days = days_from_civil(year, month, day);
    let whole = days * 86_400 + hour * 3_600 + minute * 60 - offset_secs;
    Ok(whole as f64 + second)
}

/// Dias desde 1970-01-01 para uma data do calendário gregoriano (algoritmo de H. Hinnant).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

struct XmlElement<'a> {
    start_tag: &'a str,
    inner_content: &'a str,
}

fn find_element<'a>(xml: &'a str, tag_name: &str) -> Option<XmlElement<'a>> {
    find_all_elements(xml, tag_name).into_iter().next()
}

fn find_all_elements<'a>(xml: &'a str, tag_name: &str) -> Vec<XmlElement<'a>> {
    let mut elements = Vec::new();
    let mut pos = 0;

    while pos < xml.len() {
        let rest = &xml[pos..];
        let open_pattern = format!("<{tag_name}");

        if let Some(idx) = rest.find(&open_pattern) {
            let start_idx = pos + idx;
            let tag_rest = &xml[start_idx..];

            // Garantir que é o nome exato da tag
            let after_tag_char = tag_rest.chars().nth(open_pattern.len());
            if let Some(c) = after_tag_char {
                if !c.is_whitespace() && c != '>' && c != '/' {
                    pos = start_idx + open_pattern.len();
                    continue;
                }
            }

            if let Some(end_tag_idx) = tag_rest.find('>') {
                let start_tag = &tag_rest[..=end_tag_idx];

                if start_tag.ends_with("/>") {
                    // Auto-fechada
                    elements.push(XmlElement {
                        start_tag,
                        inner_content: "",
                    });
                    pos = start_idx + end_tag_idx + 1;
                } else {
                    let close_tag = format!("</{tag_name}>");
                    let content_start = start_idx + end_tag_idx + 1;

                    if let Some(close_idx) = xml[content_start..].find(&close_tag) {
                        let inner_content = &xml[content_start..content_start + close_idx];
                        elements.push(XmlElement {
                            start_tag,
                            inner_content,
                        });
                        pos = content_start + close_idx + close_tag.len();
                    } else {
                        pos = start_idx + end_tag_idx + 1;
                    }
                }
            } else {
                break;
            }
        } else {
            break;
        }
    }

    elements
}

/// Posição do `>` que fecha a tag iniciada em `tag[0] == '<'`, ignorando `>` entre aspas.
fn find_tag_end(tag: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (idx, ch) in tag.char_indices() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"') | (None, '\'') => quote = Some(ch),
            (None, '>') => return Some(idx),
            (None, _) => {}
        }
    }
    None
}

/// Nome da tag (`<nome ...>` ou `</nome>`), sem o `<` / `</`.
fn tag_name_of(tag: &str) -> &str {
    let body = tag.trim_start_matches('<').trim_start_matches('/');
    let end = body
        .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .unwrap_or(body.len());
    &body[..end]
}

/// Compara o nome da tag com o procurado, aceitando prefixo de namespace (`dash:BaseURL`).
fn tag_name_matches(found: &str, wanted: &str) -> bool {
    found == wanted
        || found
            .rsplit_once(':')
            .is_some_and(|(_, local)| local == wanted)
}

/// Filhos diretos (um nível só) de um trecho XML com o nome pedido, na ordem do documento.
/// Comentários, `<?...?>`, `<!...>` e CDATA são pulados.
fn direct_children<'a>(xml: &'a str, wanted: &str) -> Vec<XmlElement<'a>> {
    let mut found = Vec::new();
    let mut depth = 0usize;
    // Filho direto aberto à espera do fechamento: (tag de abertura, início do conteúdo).
    let mut open_child: Option<(&'a str, usize)> = None;
    let mut pos = 0usize;

    while let Some(rel) = xml[pos..].find('<') {
        let lt = pos + rel;
        let rest = &xml[lt..];

        let skip_to = |terminator: &str| {
            rest.find(terminator)
                .map(|end| lt + end + terminator.len())
                .unwrap_or(xml.len())
        };
        if rest.starts_with("<!--") {
            pos = skip_to("-->");
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            pos = skip_to("]]>");
            continue;
        }
        if rest.starts_with("<?") {
            pos = skip_to("?>");
            continue;
        }
        if rest.starts_with("<!") {
            pos = skip_to(">");
            continue;
        }

        let Some(end_rel) = find_tag_end(rest) else {
            break;
        };
        let tag = &rest[..=end_rel];
        let after = lt + end_rel + 1;

        if tag.starts_with("</") {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                if let Some((start_tag, content_start)) = open_child.take() {
                    found.push(XmlElement {
                        start_tag,
                        inner_content: &xml[content_start..lt],
                    });
                }
            }
        } else {
            let self_closing = tag.ends_with("/>");
            if depth == 0 && tag_name_matches(tag_name_of(tag), wanted) {
                if self_closing {
                    found.push(XmlElement {
                        start_tag: tag,
                        inner_content: "",
                    });
                } else {
                    open_child = Some((tag, after));
                }
            }
            if !self_closing {
                depth += 1;
            }
        }
        pos = after;
    }

    found
}

/// Primeiro filho direto com o nome pedido.
fn direct_child<'a>(xml: &'a str, wanted: &str) -> Option<XmlElement<'a>> {
    direct_children(xml, wanted).into_iter().next()
}

/// Texto (com entidades decodificadas) do primeiro filho direto com o nome pedido.
fn direct_child_text(xml: &str, wanted: &str) -> Option<String> {
    direct_child(xml, wanted)
        .map(|elem| decode_xml_entities(elem.inner_content.trim()).into_owned())
}

/// Valor de um atributo da tag de abertura, com as entidades XML já decodificadas
/// (`&amp;` vira `&`, o que é essencial em URLs assinadas).
fn get_attribute<'a>(start_tag: &'a str, attr_name: &str) -> Option<Cow<'a, str>> {
    for prefix in [" ", "\t", "\n", "\r", "<"] {
        let pattern = format!("{prefix}{attr_name}=\"");
        if let Some(idx) = start_tag.find(&pattern) {
            let val_start = idx + pattern.len();
            let rest = &start_tag[val_start..];
            if let Some(quote_idx) = rest.find('"') {
                return Some(decode_xml_entities(&rest[..quote_idx]));
            }
        }

        let pattern_single = format!("{prefix}{attr_name}='");
        if let Some(idx) = start_tag.find(&pattern_single) {
            let val_start = idx + pattern_single.len();
            let rest = &start_tag[val_start..];
            if let Some(quote_idx) = rest.find('\'') {
                return Some(decode_xml_entities(&rest[..quote_idx]));
            }
        }
    }

    None
}

/// Texto (com entidades decodificadas) do primeiro elemento com o nome pedido, em qualquer nível.
fn extract_child_text(xml_fragment: &str, tag_name: &str) -> Option<String> {
    find_element(xml_fragment, tag_name)
        .map(|elem| decode_xml_entities(elem.inner_content.trim()).into_owned())
}

/// Decodifica as entidades XML padrão (`&amp;` `&lt;` `&gt;` `&quot;` `&apos;`) e as numéricas
/// (`&#NN;` e `&#xNN;`). Uma sequência que não é entidade válida fica como está.
pub fn decode_xml_entities(raw: &str) -> Cow<'_, str> {
    if !raw.contains('&') {
        return Cow::Borrowed(raw);
    }

    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + 1..];
        let decoded = after
            .find(';')
            .filter(|end| *end <= 10)
            .and_then(|end| decode_entity(&after[..end]).map(|ch| (ch, end)));
        match decoded {
            Some((ch, end)) => {
                out.push(ch);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn decode_entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number
                .strip_prefix('x')
                .or_else(|| number.strip_prefix('X'))
            {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse::<u32>().ok()?,
            };
            char::from_u32(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_iso_duration() -> Result<(), String> {
        let d1 = parse_iso_duration("PT0S").map_err(|e| e.to_string())?;
        assert!((d1 - 0.0).abs() < f64::EPSILON);

        let d2 = parse_iso_duration("PT15S").map_err(|e| e.to_string())?;
        assert!((d2 - 15.0).abs() < f64::EPSILON);

        let d3 = parse_iso_duration("PT1M30S").map_err(|e| e.to_string())?;
        assert!((d3 - 90.0).abs() < f64::EPSILON);

        let d4 = parse_iso_duration("PT1H2M3.5S").map_err(|e| e.to_string())?;
        assert!((d4 - 3723.5).abs() < f64::EPSILON);

        Ok(())
    }

    #[test]
    fn test_parse_mpd_static_unprotected() -> Result<(), String> {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
        <MPD type="static" mediaPresentationDuration="PT1M30S" minBufferTime="PT1.5S">
            <Period id="p0" start="PT0S">
                <BaseURL>https://cdn.example.com/media/</BaseURL>
                <AdaptationSet id="1" mimeType="video/mp4" contentType="video">
                    <Representation id="v1080" bandwidth="5000000" width="1920" height="1080" frameRate="30/1" codecs="avc1.640028">
                        <BaseURL>video_1080p.mp4</BaseURL>
                    </Representation>
                </AdaptationSet>
                <AdaptationSet id="2" mimeType="audio/mp4" contentType="audio" lang="en">
                    <Representation id="a1" bandwidth="128000" audioSamplingRate="44100" codecs="mp4a.40.2">
                        <BaseURL>audio_en.mp4</BaseURL>
                    </Representation>
                </AdaptationSet>
            </Period>
        </MPD>"#;

        let doc = parse_mpd(xml).map_err(|e| e.to_string())?;
        assert_eq!(doc.mpd_type, MpdType::Static);
        assert_eq!(doc.media_presentation_duration_secs, Some(90.0));
        assert_eq!(doc.min_buffer_time_secs, Some(1.5));
        assert_eq!(doc.periods.len(), 1);
        assert!(!doc.has_incompatible_drm());

        let p0 = &doc.periods[0];
        assert_eq!(p0.id.as_deref(), Some("p0"));
        assert_eq!(p0.adaptation_sets.len(), 2);

        let v_set = &p0.adaptation_sets[0];
        assert_eq!(v_set.content_type, Some(DashContentType::Video));
        assert_eq!(v_set.representations.len(), 1);
        assert_eq!(v_set.representations[0].width, Some(1920));
        assert_eq!(v_set.representations[0].height, Some(1080));
        assert_eq!(v_set.representations[0].frame_rate, Some(30.0));

        let a_set = &p0.adaptation_sets[1];
        assert_eq!(a_set.content_type, Some(DashContentType::Audio));
        assert_eq!(a_set.lang.as_deref(), Some("en"));

        Ok(())
    }

    #[test]
    fn test_parse_mpd_with_widevine_drm() -> Result<(), String> {
        let xml = r#"<MPD type="static" mediaPresentationDuration="PT30S">
            <Period id="p1">
                <AdaptationSet id="1" mimeType="video/mp4">
                    <ContentProtection schemeIdUri="urn:uuid:edef8ba7-79a6-4ace-a3c8-27dcd51d21ed" value="Widevine">
                        <cenc:pssh>AAAAR3Bzc2gAAAAA7e+LqXnWSs6jyCfc1R0h7QAAACMIARIQ...</cenc:pssh>
                    </ContentProtection>
                    <Representation id="video1" bandwidth="2000000" />
                </AdaptationSet>
            </Period>
        </MPD>"#;

        let doc = parse_mpd(xml).map_err(|e| e.to_string())?;
        assert!(doc.has_incompatible_drm());

        let cp = &doc.periods[0].adaptation_sets[0].content_protections[0];
        assert_eq!(cp.classification, DrmClassification::Widevine);
        assert_eq!(cp.value.as_deref(), Some("Widevine"));
        assert!(cp.pssh.is_some());

        Ok(())
    }

    #[test]
    fn test_parse_mpd_with_clearkey() -> Result<(), String> {
        let xml = r#"<MPD type="static" mediaPresentationDuration="PT10S">
            <Period id="p1">
                <AdaptationSet id="1" mimeType="video/mp4">
                    <ContentProtection schemeIdUri="urn:uuid:e2719d58-a985-4f7c-94a9-73edef116615" cenc:default_KID="12345678-1234-1234-1234-123456789abc" />
                    <Representation id="video1" bandwidth="1000000" />
                </AdaptationSet>
            </Period>
        </MPD>"#;

        let doc = parse_mpd(xml).map_err(|e| e.to_string())?;
        let cp = &doc.periods[0].adaptation_sets[0].content_protections[0];
        assert_eq!(cp.classification, DrmClassification::LegitimateClearKey);
        assert_eq!(
            cp.default_kid.as_deref(),
            Some("12345678123412341234123456789abc")
        );
        // ClearKey criptografa o conteúdo e o Savor não descriptografa: conta como incompatível.
        assert!(cp.classification.requires_decryption());
        assert!(doc.has_incompatible_drm());

        Ok(())
    }

    #[test]
    fn test_parse_mpd_invalid() {
        assert!(matches!(parse_mpd(""), Err(DashParseError::EmptyManifest)));
        assert!(matches!(
            parse_mpd("   \n "),
            Err(DashParseError::EmptyManifest)
        ));
        assert!(matches!(
            parse_mpd("<InvalidXml></InvalidXml>"),
            Err(DashParseError::MissingRootMpd)
        ));
    }
}
