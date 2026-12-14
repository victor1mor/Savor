use serde::{Deserialize, Serialize};

/// Tipo de manifesto MPD DASH (Static ou Dynamic).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MpdType {
    /// Playlist/manifesto estático (VOD).
    Static,
    /// Playlist/manifesto dinâmico (Live stream).
    Dynamic,
}

/// Classificação soberana de DRM / Proteção de Conteúdo em DASH.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DrmClassification {
    /// Sem proteção de DRM detectada (conteúdo livre/aberto).
    Clear,
    /// ClearKey (`e2719d58-a985-4f7c-94a9-73edef116615`). A chave pode ser aberta, mas o conteúdo
    /// continua criptografado e o Savor não descriptografa: é recusado como os demais DRMs.
    LegitimateClearKey,
    /// Google Widevine DRM (`edef8ba7-79a6-4ace-a3c8-27dcd51d21ed`).
    Widevine,
    /// Microsoft PlayReady DRM (`9a04f07d-989c-415d-9f06-710911a35046`).
    PlayReady,
    /// Apple FairPlay DRM (`94ce8607-077e-414d-8452-455dce0e269d`).
    FairPlay,
    /// Outro sistema de DRM não suportado ou proprietário.
    UnknownDrm(String),
}

impl DrmClassification {
    /// Indica se a proteção criptografa o conteúdo. Tudo o que não for `Clear` exige
    /// descriptografia, inclusive ClearKey, e o Savor não descriptografa: a saída ficaria ilegível.
    pub fn requires_decryption(&self) -> bool {
        !matches!(self, DrmClassification::Clear)
    }
}

/// Elemento `<ContentProtection>` em MPD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashContentProtection {
    /// URI do esquema de proteção (`schemeIdUri`).
    pub scheme_id_uri: String,
    /// Valor opcional do atributo `value`.
    pub value: Option<String>,
    /// Identificador PSSH opcional em base64 (se presente em `<cenc:pssh>`).
    pub pssh: Option<String>,
    /// KID padrão em hexadecimal/UUID se especificado (`cenc:default_KID`).
    pub default_kid: Option<String>,
    /// Classificação do sistema de DRM.
    pub classification: DrmClassification,
}

/// Tipo de conteúdo de um AdaptationSet em DASH.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DashContentType {
    Video,
    Audio,
    Text,
    Other(String),
}

/// Entrada de linha de tempo de segmento (`<S t="..." d="..." r="..." />`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentTimelineEntry {
    /// Timestamp inicial da entrada em unidades de `timescale` (se presente).
    pub t: Option<u64>,
    /// Duração do segmento em unidades de `timescale`.
    pub d: u64,
    /// Contagem de repetições adicionais (0 = 1 segmento total, r > 0 = r + 1 segmentos).
    pub r: i64,
}

/// Linha de tempo de segmento (`<SegmentTimeline>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SegmentTimeline {
    /// Entradas de tempo da timeline.
    pub entries: Vec<SegmentTimelineEntry>,
}

/// Intervalo de bytes inclusivo [start, end] para segmentos ou inicialização em DASH.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashByteRange {
    /// Byte de início (inclusive, 0-based).
    pub start: u64,
    /// Byte final (inclusive).
    pub end: u64,
}

impl DashByteRange {
    /// Intervalo aberto: do byte `start` até o fim do arquivo (`Range: bytes=start-`).
    /// Representado com `end == u64::MAX`.
    pub fn open_ended(start: u64) -> Self {
        Self {
            start,
            end: u64::MAX,
        }
    }

    /// Indica se o intervalo vai até o fim do arquivo (ver [`DashByteRange::open_ended`]).
    pub fn is_open_ended(&self) -> bool {
        self.end == u64::MAX
    }

    /// Retorna a quantidade de bytes no intervalo (end - start + 1).
    /// Para intervalo aberto o tamanho é desconhecido e o valor satura em `u64::MAX`.
    pub fn length(&self) -> u64 {
        if self.end >= self.start {
            (self.end - self.start).saturating_add(1)
        } else {
            0
        }
    }

    /// Formata no formato de cabeçalho HTTP Range `bytes=start-end` (ou `bytes=start-` se aberto).
    pub fn to_range_header(&self) -> String {
        if self.is_open_ended() {
            format!("bytes={}-", self.start)
        } else {
            format!("bytes={}-{}", self.start, self.end)
        }
    }
}

/// Elemento `<Initialization>` que especifica a URL e/ou byte range do segmento de inicialização.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashInitialization {
    /// URL de origem do segmento de inicialização (`sourceURL`).
    pub source_url: Option<String>,
    /// Range de bytes do segmento de inicialização (`range="start-end"`).
    pub range: Option<DashByteRange>,
}

/// Elemento `<SegmentURL>` em uma lista de segmentos (`<SegmentList>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashSegmentUrl {
    /// URL do segmento de mídia (`media`).
    pub media: Option<String>,
    /// Range de bytes de mídia (`mediaRange="start-end"` ou `range="start-end"`).
    pub media_range: Option<DashByteRange>,
    /// Range de bytes de índice (`indexRange="start-end"`).
    pub index_range: Option<DashByteRange>,
    /// Início do segmento em unidades de `timescale`, quando a `<SegmentList>` tem `<SegmentTimeline>`.
    #[serde(default)]
    pub start_time: Option<u64>,
    /// Duração do segmento em unidades de `timescale`, quando a `<SegmentList>` tem `<SegmentTimeline>`.
    #[serde(default)]
    pub duration: Option<u64>,
}

/// Elemento `<SegmentList>` definindo lista explícita de segmentos e/ou byte ranges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashSegmentList {
    /// Escala de tempo em unidades por segundo (default: 1).
    pub timescale: u64,
    /// Duração de cada segmento em unidades de timescale.
    pub duration: Option<u64>,
    /// Número inicial do segmento (default: 1).
    pub start_number: u64,
    /// Elemento de inicialização opcional (`<Initialization>`).
    pub initialization: Option<DashInitialization>,
    /// Lista de URLs e byte ranges dos segmentos (`<SegmentURL>`).
    pub segment_urls: Vec<DashSegmentUrl>,
}

/// Elemento `<SegmentBase>` para arquivos de segmento único ou indexRange.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashSegmentBase {
    /// Escala de tempo em unidades por segundo (default: 1).
    pub timescale: u64,
    /// Range de índice (`indexRange="start-end"`).
    pub index_range: Option<DashByteRange>,
    /// Segmento de inicialização (`<Initialization>`).
    pub initialization: Option<DashInitialization>,
}

/// Modelo de segmento DASH (`<SegmentTemplate>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashSegmentTemplate {
    /// Modelo de URL dos segmentos de mídia (ex: `"$RepresentationID$/segment_$Number$.m4s"`).
    pub media: Option<String>,
    /// Modelo de URL do segmento de inicialização (ex: `"$RepresentationID$/init.mp4"`).
    pub initialization: Option<String>,
    /// Escala de tempo em unidades por segundo (default: 1).
    pub timescale: u64,
    /// Duração fixa de segmento em unidades de `timescale` (quando `segment_timeline` ausente).
    pub duration: Option<u64>,
    /// Número inicial de segmento (default: 1).
    pub start_number: u64,
    /// Offset de tempo de apresentação em unidades de `timescale`.
    pub presentation_time_offset: Option<u64>,
    /// Linha de tempo explícita de segmentos (`<SegmentTimeline>`).
    pub segment_timeline: Option<SegmentTimeline>,
}

/// Segmento DASH resolvido e pronto para download.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashSegment {
    /// Número de sequência do segmento (1-based ou conforme `startNumber`).
    pub number: u64,
    /// URL completa e resolvida do segmento.
    pub url: String,
    /// Tempo de início em segundos a partir do início da apresentação.
    pub start_secs: f64,
    /// Duração do segmento em segundos.
    pub duration_secs: f64,
    /// Range de bytes opcional para solicitações HTTP parciais (Range header).
    pub byte_range: Option<DashByteRange>,
    /// Flag indicando se é o segmento de inicialização.
    pub is_init: bool,
    /// Índice do Período no manifesto MPD (0-based).
    #[serde(default)]
    pub period_index: usize,
}

/// Representação de uma faixa de mídia (`<Representation>`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashRepresentation {
    /// Identificador único da representação no AdaptationSet.
    pub id: String,
    /// Largura de banda mínima necessária em bits por segundo.
    pub bandwidth: u64,
    /// Largura da imagem em pixels (se vídeo).
    pub width: Option<u64>,
    /// Altura da imagem em pixels (se vídeo).
    pub height: Option<u64>,
    /// Taxa de quadros por segundo (fps).
    pub frame_rate: Option<f64>,
    /// Codecs do fluxo (ex: `"avc1.4d401f,mp4a.40.2"`).
    pub codecs: Option<String>,
    /// Taxa de amostragem de áudio (Hz).
    pub audio_sampling_rate: Option<u32>,
    /// MIME type do contêiner/fluxo.
    pub mime_type: Option<String>,
    /// URL base relativa/absoluta especificada no elemento ou ancestral.
    pub base_url: Option<String>,
    /// Elementos de ContentProtection vinculados diretamente a esta representação.
    pub content_protections: Vec<DashContentProtection>,
    /// Modelo de segmento opcional definido no nível de representação.
    pub segment_template: Option<DashSegmentTemplate>,
    /// Lista explícita de segmentos no nível de representação.
    pub segment_list: Option<DashSegmentList>,
    /// Definição de segmento único no nível de representação.
    pub segment_base: Option<DashSegmentBase>,
}

/// Conjunto de adaptação (`<AdaptationSet>`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashAdaptationSet {
    /// ID numérico ou string do AdaptationSet.
    pub id: Option<u32>,
    /// MIME type padrão para o conjunto de adaptação.
    pub mime_type: Option<String>,
    /// Tipo de conteúdo (vídeo, áudio, legendas).
    pub content_type: Option<DashContentType>,
    /// Idioma das faixas (ex: `"en"`, `"pt"`).
    pub lang: Option<String>,
    /// URL base relativa/absoluta especificada no nível de AdaptationSet.
    pub base_url: Option<String>,
    /// Elementos de ContentProtection presentes no AdaptationSet.
    pub content_protections: Vec<DashContentProtection>,
    /// Lista de representações disponíveis.
    pub representations: Vec<DashRepresentation>,
    /// Modelo de segmento opcional definido no nível de conjunto de adaptação.
    pub segment_template: Option<DashSegmentTemplate>,
    /// Lista explícita de segmentos no nível de conjunto de adaptação.
    pub segment_list: Option<DashSegmentList>,
    /// Definição de segmento único no nível de conjunto de adaptação.
    pub segment_base: Option<DashSegmentBase>,
}

/// Período de reprodução (`<Period>`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashPeriod {
    /// Identificador opcional do período.
    pub id: Option<String>,
    /// Tempo de início em segundos.
    pub start_secs: Option<f64>,
    /// Duração do período em segundos.
    pub duration_secs: Option<f64>,
    /// URL base relativa/absoluta especificada no nível do período.
    pub base_url: Option<String>,
    /// Lista de AdaptationSets contidos neste período.
    pub adaptation_sets: Vec<DashAdaptationSet>,
    /// Modelo de segmento opcional definido no nível de período.
    pub segment_template: Option<DashSegmentTemplate>,
    /// Lista explícita de segmentos no nível de período.
    pub segment_list: Option<DashSegmentList>,
    /// Definição de segmento único no nível de período.
    pub segment_base: Option<DashSegmentBase>,
}

/// Documento MPD raiz de um manifesto DASH.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MpdDocument {
    /// Tipo de manifesto (`Static` ou `Dynamic`).
    pub mpd_type: MpdType,
    /// Duração total de apresentação em segundos (se VOD / `Static`).
    pub media_presentation_duration_secs: Option<f64>,
    /// Tempo mínimo de buffer em segundos (`minBufferTime`).
    pub min_buffer_time_secs: Option<f64>,
    /// Período mínimo de atualização do MPD em segundos (se `Dynamic`).
    pub minimum_update_period_secs: Option<f64>,
    /// Perfis suportados ou declarados (`profiles`).
    pub profiles: Option<String>,
    /// URL base relativa/absoluta especificada na raiz.
    pub base_url: Option<String>,
    /// Lista de períodos de reprodução.
    pub periods: Vec<DashPeriod>,
    /// `availabilityStartTime` (MPD dinâmico) em segundos desde a época Unix (UTC).
    #[serde(default)]
    pub availability_start_time_epoch_secs: Option<f64>,
    /// `timeShiftBufferDepth` em segundos: quanto do passado continua disponível no ao vivo.
    #[serde(default)]
    pub time_shift_buffer_depth_secs: Option<f64>,
    /// `suggestedPresentationDelay` em segundos. É uma dica de reprodução; não muda quais
    /// segmentos estão disponíveis, então só fica registrado aqui.
    #[serde(default)]
    pub suggested_presentation_delay_secs: Option<f64>,
}

/// Janela ao vivo de um Period de MPD dinâmico, calculada para um instante "agora".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DashLiveWindow {
    /// Segundos decorridos entre o início do Period e "agora"
    /// (`agora - availabilityStartTime - Period@start`).
    pub elapsed_in_period_secs: f64,
    /// `timeShiftBufferDepth` em segundos, se o MPD declarar.
    pub time_shift_buffer_depth_secs: Option<f64>,
}

/// Contexto de tempo usado para gerar os segmentos de um Period.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DashTimingContext {
    /// Duração do Period em segundos, quando conhecida.
    pub period_duration_secs: Option<f64>,
    /// Janela ao vivo (só MPD dinâmico com `availabilityStartTime`). `None` = VOD.
    pub live: Option<DashLiveWindow>,
}

impl DashTimingContext {
    /// Contexto de VOD, com a duração do Period conhecida ou não.
    pub fn vod(period_duration_secs: Option<f64>) -> Self {
        Self {
            period_duration_secs,
            live: None,
        }
    }
}

/// Folga, em frações de segmento, para o erro de ponto flutuante não criar um segmento a mais
/// (ex.: 30,03 s / 2,002 s dá 15,000000000000002 em `f64`).
const SEGMENT_COUNT_EPSILON: f64 = 1e-6;

/// Quantos segmentos de `segment_len` cobrem `total` (o último pode ser parcial).
fn segment_count_covering(total: f64, segment_len: f64) -> u64 {
    let ratio = total / segment_len;
    if !ratio.is_finite() || ratio <= 0.0 {
        return 0;
    }
    (ratio - SEGMENT_COUNT_EPSILON).ceil().max(0.0) as u64
}

/// Quantos segmentos de `segment_len` cabem inteiros em `total`.
fn segment_count_complete(total: f64, segment_len: f64) -> u64 {
    let ratio = total / segment_len;
    if !ratio.is_finite() || ratio <= 0.0 {
        return 0;
    }
    (ratio + SEGMENT_COUNT_EPSILON).floor().max(0.0) as u64
}

/// Janela padrão do ao vivo, em segmentos, quando o MPD não declara `timeShiftBufferDepth`.
/// Pela norma a janela seria infinita (tudo desde `availabilityStartTime`), o que num canal
/// no ar há dias geraria milhões de pedidos; ficam só os últimos segmentos, como num player.
pub const DASH_DEFAULT_LIVE_WINDOW_SEGMENTS: u64 = 3;

/// Seleção determinística de representações para um único Período DASH.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashPeriodSelection {
    /// Índice (no Period) do AdaptationSet da representação de vídeo escolhida.
    #[serde(default)]
    pub video_adaptation_set_index: Option<usize>,
    /// Índice (no Period) do AdaptationSet da representação de áudio escolhida.
    #[serde(default)]
    pub audio_adaptation_set_index: Option<usize>,
    /// Índice do período no manifesto MPD (0-based).
    pub period_index: usize,
    /// ID do Período (atributo `id="..."` se presente).
    pub period_id: Option<String>,
    /// Representação de vídeo selecionada para este período.
    pub video_representation: Option<DashRepresentation>,
    /// Representação de áudio selecionada para este período.
    pub audio_representation: Option<DashRepresentation>,
    /// URL base resolvida para o vídeo selecionado.
    pub video_base_url: Option<String>,
    /// URL base resolvida para o áudio selecionado.
    pub audio_base_url: Option<String>,
    /// Tempo de início em segundos deste período em relação ao manifesto MPD.
    pub start_secs: Option<f64>,
    /// Duração em segundos deste período.
    pub duration_secs: Option<f64>,
}

/// Resultado da seleção de representações para todos os períodos em um manifesto MPD.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashMultiPeriodSelection {
    /// Lista de seleções por período, preservando a ordem exata dos `<Period>` no MPD.
    pub period_selections: Vec<DashPeriodSelection>,
    /// Explicação auditável da seleção de múltiplos períodos.
    pub explanation: String,
}

/// Sequência planejada de segmentos para um fluxo DASH multi-período.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashMultiPeriodSegments {
    /// Lista ordenada e contínua de segmentos de todos os períodos.
    pub segments: Vec<DashSegment>,
    /// Duração total acumulada em segundos de todos os segmentos de mídia.
    pub total_duration_secs: f64,
}

impl MpdDocument {
    /// Verifica se qualquer período/adaptation set/representação possui DRM incompatível.
    /// Resolves if any period/adaptation set/representation contains incompatible DRM.
    pub fn has_incompatible_drm(&self) -> bool {
        // Qualquer ContentProtection que criptografa o conteúdo (inclusive ClearKey) conta:
        // o Savor não descriptografa, e baixar daria um arquivo ilegível.
        self.periods.iter().any(|period| {
            period.adaptation_sets.iter().any(|aset| {
                aset.content_protections
                    .iter()
                    .chain(
                        aset.representations
                            .iter()
                            .flat_map(|rep| rep.content_protections.iter()),
                    )
                    .any(|cp| cp.classification.requires_decryption())
            })
        })
    }
}

impl DashRepresentation {
    /// Resolve o BaseURL efetivo desta representação combinando a hierarquia MPD -> Period -> AdaptationSet -> Representation.
    pub fn resolve_base_url(
        &self,
        manifest_url: Option<&str>,
        mpd_base_url: Option<&str>,
        period_base_url: Option<&str>,
        aset_base_url: Option<&str>,
    ) -> String {
        let mut cur = manifest_url.unwrap_or("").to_string();
        if let Some(mpd_b) = mpd_base_url {
            cur = resolve_dash_url(if cur.is_empty() { None } else { Some(&cur) }, mpd_b);
        }
        if let Some(p_b) = period_base_url {
            cur = resolve_dash_url(if cur.is_empty() { None } else { Some(&cur) }, p_b);
        }
        if let Some(a_b) = aset_base_url {
            cur = resolve_dash_url(if cur.is_empty() { None } else { Some(&cur) }, a_b);
        }
        if let Some(r_b) = &self.base_url {
            cur = resolve_dash_url(if cur.is_empty() { None } else { Some(&cur) }, r_b);
        }
        cur
    }

    /// Retorna o SegmentTemplate efetivo considerando a hierarquia Representation -> AdaptationSet -> Period.
    ///
    /// O `parse_mpd` já grava, em cada nível que tem `<SegmentTemplate>` próprio, o modelo com os
    /// atributos que faltavam herdados dos níveis de cima (media, initialization, timescale,
    /// duration, startNumber, presentationTimeOffset, SegmentTimeline). Por isso basta pegar o
    /// nível mais baixo que tiver um.
    pub fn resolve_segment_template<'a>(
        &'a self,
        aset: &'a DashAdaptationSet,
        period: &'a DashPeriod,
    ) -> Option<&'a DashSegmentTemplate> {
        self.segment_template
            .as_ref()
            .or(aset.segment_template.as_ref())
            .or(period.segment_template.as_ref())
    }

    /// Retorna o SegmentList efetivo considerando a hierarquia Representation -> AdaptationSet -> Period.
    pub fn resolve_segment_list<'a>(
        &'a self,
        aset: &'a DashAdaptationSet,
        period: &'a DashPeriod,
    ) -> Option<&'a DashSegmentList> {
        self.segment_list
            .as_ref()
            .or(aset.segment_list.as_ref())
            .or(period.segment_list.as_ref())
    }

    /// Retorna o SegmentBase efetivo considerando a hierarquia Representation -> AdaptationSet -> Period.
    pub fn resolve_segment_base<'a>(
        &'a self,
        aset: &'a DashAdaptationSet,
        period: &'a DashPeriod,
    ) -> Option<&'a DashSegmentBase> {
        self.segment_base
            .as_ref()
            .or(aset.segment_base.as_ref())
            .or(period.segment_base.as_ref())
    }

    /// Gera os segmentos de mídia resolvidos utilizando a ordem de precedência:
    /// SegmentTemplate > SegmentList > SegmentBase > BaseURL.
    ///
    /// `mpd_duration_secs` é a duração do Period (ou da apresentação, se o Period não declarar).
    /// Para MPD dinâmico use [`DashRepresentation::resolve_segments_with_timing`].
    pub fn resolve_segments(
        &self,
        aset: &DashAdaptationSet,
        period: &DashPeriod,
        effective_base_url: &str,
        mpd_duration_secs: Option<f64>,
    ) -> Vec<DashSegment> {
        self.resolve_segments_with_timing(
            aset,
            period,
            effective_base_url,
            &DashTimingContext::vod(mpd_duration_secs),
        )
    }

    /// Igual a [`DashRepresentation::resolve_segments`], com o contexto de tempo completo
    /// (duração do Period e, no ao vivo, a janela disponível "agora").
    pub fn resolve_segments_with_timing(
        &self,
        aset: &DashAdaptationSet,
        period: &DashPeriod,
        effective_base_url: &str,
        timing: &DashTimingContext,
    ) -> Vec<DashSegment> {
        let mpd_duration_secs = timing.period_duration_secs;
        if let Some(tmpl) = self.resolve_segment_template(aset, period) {
            tmpl.generate_segments_with_timing(self, effective_base_url, timing)
        } else if let Some(list) = self.resolve_segment_list(aset, period) {
            list.generate_segments(self, effective_base_url)
        } else if let Some(base) = self.resolve_segment_base(aset, period) {
            base.generate_segments(self, effective_base_url)
        } else {
            vec![DashSegment {
                number: 1,
                url: effective_base_url.to_string(),
                start_secs: 0.0,
                duration_secs: mpd_duration_secs.unwrap_or(0.0),
                byte_range: None,
                is_init: false,
                period_index: 0,
            }]
        }
    }
}

impl DashSegmentList {
    /// Gera a lista de segmentos resolvidos a partir de um `<SegmentList>`.
    pub fn generate_segments(
        &self,
        rep: &DashRepresentation,
        effective_base_url: &str,
    ) -> Vec<DashSegment> {
        let mut segments = Vec::new();
        let timescale = if self.timescale > 0 {
            self.timescale
        } else {
            1
        };
        let timescale_f = timescale as f64;

        // 1. Segmento de Inicialização
        if let Some(init) = &self.initialization {
            let init_url = if let Some(src) = &init.source_url {
                let expanded = DashSegmentTemplate::format_url_template(
                    src,
                    &rep.id,
                    rep.bandwidth,
                    None,
                    None,
                );
                resolve_dash_url(Some(effective_base_url), &expanded)
            } else {
                effective_base_url.to_string()
            };

            segments.push(DashSegment {
                number: 0,
                url: init_url,
                start_secs: 0.0,
                duration_secs: 0.0,
                byte_range: init.range.clone(),
                is_init: true,
                period_index: 0,
            });
        }

        // 2. Mídias de SegmentURL. O início de cada uma vem, nesta ordem, da SegmentTimeline
        // (gravada em cada SegmentURL pelo parser), do @duration acumulado ou, sem nenhum dos
        // dois, do próprio índice (0, 1, 2...): um valor só de ordem, para que pedaços da mesma
        // URL com `mediaRange` diferentes não fiquem com o mesmo início.
        let duration_secs = self.duration.map(|d| d as f64 / timescale_f);

        for (index, (current_number, seg_url)) in (self.start_number..)
            .zip(self.segment_urls.iter())
            .enumerate()
        {
            let (current_time_secs, seg_duration_secs) = match (seg_url.start_time, duration_secs) {
                (Some(t), _) => (
                    t as f64 / timescale_f,
                    seg_url
                        .duration
                        .map(|d| d as f64 / timescale_f)
                        .unwrap_or(0.0),
                ),
                (None, Some(d)) => (index as f64 * d, d),
                (None, None) => (index as f64, 0.0),
            };
            let full_url = if let Some(media) = &seg_url.media {
                let expanded = DashSegmentTemplate::format_url_template(
                    media,
                    &rep.id,
                    rep.bandwidth,
                    Some(current_number),
                    None,
                );
                resolve_dash_url(Some(effective_base_url), &expanded)
            } else {
                effective_base_url.to_string()
            };

            segments.push(DashSegment {
                number: current_number,
                url: full_url,
                start_secs: current_time_secs,
                duration_secs: seg_duration_secs,
                byte_range: seg_url.media_range.clone(),
                is_init: false,
                period_index: 0,
            });
        }

        segments
    }
}

impl DashSegmentBase {
    /// Gera a lista de segmentos resolvidos a partir de um `<SegmentBase>`.
    ///
    /// O arquivo inteiro já começa com o cabeçalho (`<Initialization range>`). Para cada byte
    /// sair uma vez só, quando o cabeçalho está no próprio arquivo de mídia:
    /// - sai o cabeçalho com o seu `range` (segmento de inicialização);
    /// - e a mídia vai do byte seguinte ao fim do cabeçalho até o fim do arquivo
    ///   (`Range: bytes=fim+1-`).
    ///
    /// No caso normal (cabeçalho em `0-N`) isso reproduz o arquivo original byte a byte.
    /// Quando o cabeçalho está em outro arquivo (`sourceURL` diferente), a mídia é o arquivo
    /// inteiro, sem `Range`. Sem `range` no cabeçalho do próprio arquivo, sai só o arquivo inteiro.
    pub fn generate_segments(
        &self,
        rep: &DashRepresentation,
        effective_base_url: &str,
    ) -> Vec<DashSegment> {
        let mut segments = Vec::new();
        let mut media_range = None;

        if let Some(init) = &self.initialization {
            let init_url = if let Some(src) = &init.source_url {
                let expanded = DashSegmentTemplate::format_url_template(
                    src,
                    &rep.id,
                    rep.bandwidth,
                    None,
                    None,
                );
                resolve_dash_url(Some(effective_base_url), &expanded)
            } else {
                effective_base_url.to_string()
            };
            let same_file = init_url == effective_base_url;

            match (&init.range, same_file) {
                // Cabeçalho dentro do próprio arquivo, sem range: o arquivo inteiro já o contém.
                (None, true) => {}
                (range, _) => {
                    if same_file {
                        media_range = range
                            .as_ref()
                            .and_then(|r| r.end.checked_add(1))
                            .map(DashByteRange::open_ended);
                    }
                    segments.push(DashSegment {
                        number: 0,
                        url: init_url,
                        start_secs: 0.0,
                        duration_secs: 0.0,
                        byte_range: range.clone(),
                        is_init: true,
                        period_index: 0,
                    });
                }
            }
        }

        segments.push(DashSegment {
            number: 1,
            url: effective_base_url.to_string(),
            start_secs: 0.0,
            duration_secs: 0.0,
            byte_range: media_range,
            is_init: false,
            period_index: 0,
        });

        segments
    }
}

impl DashSegmentTemplate {
    /// Substitui variáveis no formato DASH `$Identifier%0Nd$` em uma string de template de URL.
    pub fn format_url_template(
        template: &str,
        rep_id: &str,
        bandwidth: u64,
        number: Option<u64>,
        time: Option<u64>,
    ) -> String {
        let mut result = String::new();
        let mut chars = template.chars().peekable();

        while let Some(ch) = chars.next() {
            if ch == '$' {
                if chars.peek() == Some(&'$') {
                    chars.next();
                    result.push('$');
                    continue;
                }

                let mut tag = String::new();
                while let Some(&next_ch) = chars.peek() {
                    if next_ch == '$' {
                        chars.next();
                        break;
                    }
                    tag.push(next_ch);
                    chars.next();
                }

                if tag.is_empty() {
                    result.push('$');
                    continue;
                }

                if tag.starts_with("RepresentationID") {
                    result.push_str(rep_id);
                } else if tag.starts_with("Bandwidth") {
                    let formatted = format_tag_number(&tag, "Bandwidth", bandwidth);
                    result.push_str(&formatted);
                } else if tag.starts_with("Number") {
                    let val = number.unwrap_or(1);
                    let formatted = format_tag_number(&tag, "Number", val);
                    result.push_str(&formatted);
                } else if tag.starts_with("Time") {
                    let val = time.unwrap_or(0);
                    let formatted = format_tag_number(&tag, "Time", val);
                    result.push_str(&formatted);
                } else {
                    result.push('$');
                    result.push_str(&tag);
                    result.push('$');
                }
            } else {
                result.push(ch);
            }
        }

        result
    }

    /// Gera a lista de segmentos resolvidos para uma representação e URL base efetiva.
    ///
    /// `mpd_duration_secs` é a duração do Period (ou da apresentação). Para MPD dinâmico use
    /// [`DashSegmentTemplate::generate_segments_with_timing`].
    pub fn generate_segments(
        &self,
        rep: &DashRepresentation,
        effective_base_url: &str,
        mpd_duration_secs: Option<f64>,
    ) -> Vec<DashSegment> {
        self.generate_segments_with_timing(
            rep,
            effective_base_url,
            &DashTimingContext::vod(mpd_duration_secs),
        )
    }

    /// Gera os segmentos com o contexto de tempo completo: duração do Period e, no ao vivo,
    /// a janela de segmentos disponíveis no instante calculado em `timing.live`.
    pub fn generate_segments_with_timing(
        &self,
        rep: &DashRepresentation,
        effective_base_url: &str,
        timing: &DashTimingContext,
    ) -> Vec<DashSegment> {
        let mut segments = Vec::new();

        // 1. Segmento de Inicialização
        if let Some(init_tmpl) = &self.initialization {
            let expanded_init =
                Self::format_url_template(init_tmpl, &rep.id, rep.bandwidth, None, None);
            let full_init_url = resolve_dash_url(Some(effective_base_url), &expanded_init);
            segments.push(DashSegment {
                number: 0,
                url: full_init_url,
                start_secs: 0.0,
                duration_secs: 0.0,
                byte_range: None,
                is_init: true,
                period_index: 0,
            });
        }

        let media_tmpl = match &self.media {
            Some(m) => m,
            None => return segments,
        };

        if let Some(timeline) = &self.segment_timeline {
            // 2. Mídia com SegmentTimeline
            self.push_timeline_segments(
                timeline,
                rep,
                media_tmpl,
                effective_base_url,
                timing,
                &mut segments,
            );
        } else if let Some(duration) = self.duration.filter(|d| *d > 0) {
            // 3. Mídia com duration fixo (sem timeline)
            let timescale_f = self.effective_timescale() as f64;
            let pto = self.presentation_time_offset.unwrap_or(0);
            let duration_secs = duration as f64 / timescale_f;
            let period_count = timing
                .period_duration_secs
                .filter(|total| *total > 0.0)
                .map(|total| segment_count_covering(total, duration_secs));

            let (first_index, end_index) = match timing.live {
                Some(live) => {
                    // Ao vivo: só os segmentos já completos ("agora" passou do fim deles) e
                    // ainda dentro da janela de timeShiftBufferDepth.
                    let mut available =
                        segment_count_complete(live.elapsed_in_period_secs, duration_secs);
                    if let Some(total) = period_count {
                        available = available.min(total);
                    }
                    let window_secs = live
                        .time_shift_buffer_depth_secs
                        .unwrap_or(DASH_DEFAULT_LIVE_WINDOW_SEGMENTS as f64 * duration_secs);
                    let first = segment_count_complete(
                        live.elapsed_in_period_secs - window_secs,
                        duration_secs,
                    )
                    .min(available);
                    (first, available)
                }
                None => (0, period_count.unwrap_or(1)),
            };

            for i in first_index..end_index {
                let current_number = self.start_number + i;
                let current_time = i * duration;
                let start_secs = (current_time.saturating_sub(pto)) as f64 / timescale_f;

                let expanded_media = Self::format_url_template(
                    media_tmpl,
                    &rep.id,
                    rep.bandwidth,
                    Some(current_number),
                    Some(current_time),
                );
                let full_url = resolve_dash_url(Some(effective_base_url), &expanded_media);

                segments.push(DashSegment {
                    number: current_number,
                    url: full_url,
                    start_secs,
                    duration_secs,
                    byte_range: None,
                    is_init: false,
                    period_index: 0,
                });
            }
        }

        segments
    }

    fn effective_timescale(&self) -> u64 {
        if self.timescale > 0 {
            self.timescale
        } else {
            1
        }
    }

    /// Expande a `<SegmentTimeline>`. Um `<S r="-1">` repete até o próximo `S@t`; no último `S`,
    /// até o fim do Period e, no ao vivo, até o último segmento já completo "agora" (o que vier
    /// antes), descartando os que já saíram da janela de timeShiftBufferDepth.
    fn push_timeline_segments(
        &self,
        timeline: &SegmentTimeline,
        rep: &DashRepresentation,
        media_tmpl: &str,
        effective_base_url: &str,
        timing: &DashTimingContext,
        segments: &mut Vec<DashSegment>,
    ) {
        let timescale_f = self.effective_timescale() as f64;
        let pto = self.presentation_time_offset.unwrap_or(0);
        let pto_f = pto as f64;
        // Limites em unidades de timescale (tempo de mídia, que começa em @presentationTimeOffset).
        let period_end = timing
            .period_duration_secs
            .filter(|d| *d > 0.0)
            .map(|d| pto_f + d * timescale_f);
        let live_now = timing
            .live
            .map(|l| pto_f + l.elapsed_in_period_secs * timescale_f);
        let live_window_start = timing.live.and_then(|l| {
            l.time_shift_buffer_depth_secs
                .map(|tsbd| pto_f + (l.elapsed_in_period_secs - tsbd) * timescale_f)
        });

        let mut current_number = self.start_number;
        let mut current_time = 0u64;

        for (entry_idx, entry) in timeline.entries.iter().enumerate() {
            if let Some(explicit_t) = entry.t {
                current_time = explicit_t;
            } else if entry_idx == 0 {
                current_time = 0;
            }

            let mut count = if entry.r >= 0 {
                (entry.r as u64).saturating_add(1)
            } else if entry.d == 0 {
                1
            } else {
                let d = entry.d as f64;
                let start = current_time as f64;
                let next_t = timeline.entries.get(entry_idx + 1).map(|next| next.t);
                match next_t {
                    // Repete até o próximo S@t.
                    Some(Some(next)) => segment_count_covering(next as f64 - start, d),
                    // O próximo S não tem @t: a norma não define; fica um só segmento.
                    Some(None) => 1,
                    // Último S: até o fim do Period e/ou até "agora" no ao vivo.
                    None => {
                        let by_period =
                            period_end.map(|end| segment_count_covering(end - start, d));
                        let by_now = live_now.map(|now| segment_count_complete(now - start, d));
                        match (by_period, by_now) {
                            (Some(p), Some(n)) => p.min(n),
                            (Some(p), None) => p,
                            (None, Some(n)) => n,
                            (None, None) => 1,
                        }
                    }
                }
            };

            // No ao vivo, uma repetição aberta (r=-1) pode começar muito antes da janela:
            // pula os segmentos que já expiraram, sem deixar de contar o $Number$.
            if entry.r < 0 && entry.d > 0 {
                let window_start = live_window_start.or_else(|| {
                    live_now
                        .map(|now| now - DASH_DEFAULT_LIVE_WINDOW_SEGMENTS as f64 * entry.d as f64)
                });
                if let Some(window_start) = window_start {
                    let skip =
                        segment_count_complete(window_start - current_time as f64, entry.d as f64)
                            .min(count);
                    current_number += skip;
                    current_time += skip * entry.d;
                    count -= skip;
                }
            }

            for _ in 0..count {
                let start_secs = (current_time.saturating_sub(pto)) as f64 / timescale_f;
                let dur_secs = entry.d as f64 / timescale_f;

                let expanded_media = Self::format_url_template(
                    media_tmpl,
                    &rep.id,
                    rep.bandwidth,
                    Some(current_number),
                    Some(current_time),
                );
                let full_url = resolve_dash_url(Some(effective_base_url), &expanded_media);

                segments.push(DashSegment {
                    number: current_number,
                    url: full_url,
                    start_secs,
                    duration_secs: dur_secs,
                    byte_range: None,
                    is_init: false,
                    period_index: 0,
                });

                current_number += 1;
                current_time += entry.d;
            }
        }
    }
}

fn format_tag_number(tag: &str, name: &str, val: u64) -> String {
    let suffix = tag.strip_prefix(name).unwrap_or("");
    if suffix.is_empty() {
        return val.to_string();
    }
    if suffix.starts_with('%') && suffix.ends_with('d') {
        let fmt_spec = &suffix[1..suffix.len() - 1];
        let width_str = fmt_spec.trim_start_matches('0');
        if let Ok(width) = width_str.parse::<usize>() {
            return format!("{val:0width$}");
        }
    }
    val.to_string()
}

/// Resolve uma URL de destino relativa ou absoluta contra um BaseURL pai no ecossistema DASH MPD.
pub fn resolve_dash_url(base: Option<&str>, target: &str) -> String {
    let target_trimmed = target.trim();
    if target_trimmed.is_empty() {
        return base.unwrap_or("").to_string();
    }
    if target_trimmed.starts_with("http://") || target_trimmed.starts_with("https://") {
        return target_trimmed.to_string();
    }
    match base {
        Some(b) if !b.trim().is_empty() => {
            let b_trimmed = b.trim();
            if let Ok(base_parsed) = url::Url::parse(b_trimmed) {
                if let Ok(resolved) = base_parsed.join(target_trimmed) {
                    return resolved.to_string();
                }
            }
            if b_trimmed.ends_with('/') {
                format!("{b_trimmed}{target_trimmed}")
            } else if target_trimmed.starts_with('/') {
                format!("{}{}", b_trimmed.trim_end_matches('/'), target_trimmed)
            } else {
                format!("{b_trimmed}/{target_trimmed}")
            }
        }
        _ => target_trimmed.to_string(),
    }
}
