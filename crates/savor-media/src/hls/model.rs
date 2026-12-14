use serde::{Deserialize, Serialize};

/// Tipo de playlist HLS (Master ou Media).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HlsPlaylist {
    /// Playlist master contendo referências para variantes e mídias alternativas.
    Master(HlsMasterPlaylist),
    /// Playlist de mídia contendo segmentos de áudio/vídeo/legendas.
    Media(HlsMediaPlaylist),
}

/// Intervalo de bytes em um arquivo (`#EXT-X-BYTERANGE`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HlsByteRange {
    /// Tamanho do bloco em bytes.
    pub length: u64,
    /// Offset inicial em bytes. Se ausente, é subsequente ao bloco anterior.
    pub offset: Option<u64>,
}

/// Chave de criptografia/proteção de segmento (`#EXT-X-KEY`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HlsKey {
    /// Método de criptografia (ex: `NONE`, `AES-128`, `SAMPLE-AES`).
    pub method: String,
    /// URI para obtenção da chave.
    pub uri: Option<String>,
    /// Vetor de inicialização (IV) em hexadecimal.
    pub iv: Option<String>,
    /// Formato da chave (ex: `identity`).
    pub key_format: Option<String>,
    /// Versões do formato de chave.
    pub key_format_versions: Option<String>,
}

/// Mapa do segmento de inicialização (`#EXT-X-MAP`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HlsMap {
    /// URI do segmento de inicialização (fMP4 init section).
    pub uri: String,
    /// Intervalo de bytes opcional.
    pub byte_range: Option<HlsByteRange>,
    /// Chave em vigor quando o `#EXT-X-MAP` apareceu (RFC 8216 4.3.2.5). Com AES-128, o
    /// segmento de inicialização também está cifrado (e o IV precisa ser explícito).
    /// `None` = segmento de inicialização em claro.
    #[serde(default)]
    pub key: Option<HlsKey>,
}

/// Informação de segmento em uma media playlist (`#EXTINF`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HlsSegment {
    /// URI do segmento.
    pub uri: String,
    /// Duração do segmento em segundos.
    pub duration: f64,
    /// Título opcional da faixa (`#EXTINF`).
    pub title: Option<String>,
    /// Byte range opcional (`#EXT-X-BYTERANGE`).
    pub byte_range: Option<HlsByteRange>,
    /// Flag indicando descontinuidade antes deste segmento (`#EXT-X-DISCONTINUITY`).
    pub discontinuity: bool,
    /// Chave ativa para este segmento (`#EXT-X-KEY`).
    pub key: Option<HlsKey>,
    /// Número de sequência deste segmento na playlist.
    pub sequence_number: u64,
    /// Segmento de inicialização ativo para este segmento (`#EXT-X-MAP`).
    pub init_segment: Option<HlsMap>,
    /// Sequência de descontinuidade deste segmento.
    pub discontinuity_sequence: u64,
}

/// Tipo de playlist de mídia (VOD ou EVENT).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HlsPlaylistType {
    Vod,
    Event,
}

/// Playlist de mídia HLS.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HlsMediaPlaylist {
    /// Versão da playlist (`#EXT-X-VERSION`).
    pub version: Option<u32>,
    /// Duração máxima garantida de segmento em segundos (`#EXT-X-TARGETDURATION`).
    pub target_duration: f64,
    /// Sequência do primeiro segmento (`#EXT-X-MEDIA-SEQUENCE`).
    pub media_sequence: u64,
    /// Sequência de descontinuidade (`#EXT-X-DISCONTINUITY-SEQUENCE`).
    pub discontinuity_sequence: u64,
    /// Tipo de playlist VOD ou Event (`#EXT-X-PLAYLIST-TYPE`).
    pub playlist_type: Option<HlsPlaylistType>,
    /// Indica se é uma playlist finalizada (`#EXT-X-ENDLIST`).
    pub is_endlist: bool,
    /// Segmento de inicialização comum (`#EXT-X-MAP`).
    pub init_segment: Option<HlsMap>,
    /// Lista de segmentos.
    pub segments: Vec<HlsSegment>,
    /// Segredos/segmentos independentes (`#EXT-X-INDEPENDENT-SEGMENTS`).
    pub independent_segments: bool,
}

/// Resolução de vídeo WxH.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HlsResolution {
    pub width: u64,
    pub height: u64,
}

/// Fluxo de variante em Master Playlist (`#EXT-X-STREAM-INF`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HlsVariantStream {
    /// URI da playlist de mídia desta variante.
    pub uri: String,
    /// Largura de banda exigida em bits/s.
    pub bandwidth: u64,
    /// Largura de banda média estimada em bits/s.
    pub average_bandwidth: Option<u64>,
    /// Resolução de vídeo (largura x altura).
    pub resolution: Option<HlsResolution>,
    /// String de codecs (ex: `"avc1.4d401f,mp4a.40.2"`).
    pub codecs: Option<String>,
    /// Taxa de quadros por segundo (fps).
    pub frame_rate: Option<f64>,
    /// Grupo de áudio alternativo associado (`AUDIO="..."`).
    pub audio_group: Option<String>,
    /// Grupo de vídeo alternativo associado (`VIDEO="..."`).
    pub video_group: Option<String>,
    /// Grupo de legendas associado (`SUBTITLES="..."`).
    pub subtitles_group: Option<String>,
    /// Grupo de closed captions associado (`CLOSED-CAPTIONS="..."`).
    pub captions_group: Option<String>,
}

/// Tipo de mídia alternativa (`#EXT-X-MEDIA`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HlsMediaType {
    Audio,
    Video,
    Subtitles,
    ClosedCaptions,
}

/// Rendition/Mídia alternativa em Master Playlist (`#EXT-X-MEDIA`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HlsMediaRendition {
    /// Tipo da mídia (AUDIO, VIDEO, SUBTITLES, CLOSED-CAPTIONS).
    pub media_type: HlsMediaType,
    /// Identificador do grupo.
    pub group_id: String,
    /// Nome descritivo da mídia.
    pub name: String,
    /// Código de idioma (ex: `"en"`, `"pt-BR"`).
    pub language: Option<String>,
    /// Indica se é a mídia padrão do grupo.
    pub is_default: bool,
    /// Indica se deve ser selecionada automaticamente pelo tocador.
    pub autoselect: bool,
    /// URI da playlist desta mídia (se não for multiplexada).
    pub uri: Option<String>,
    /// Canais de áudio (ex: `"6"` para 5.1 Surround).
    pub channels: Option<String>,
}

/// Master Playlist HLS.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HlsMasterPlaylist {
    /// Versão da playlist (`#EXT-X-VERSION`).
    pub version: Option<u32>,
    /// Indica se todos os segmentos são independentes.
    pub independent_segments: bool,
    /// Lista de fluxos de variantes disponíveis.
    pub variants: Vec<HlsVariantStream>,
    /// Lista de renditions de mídia alternativas.
    pub renditions: Vec<HlsMediaRendition>,
}
