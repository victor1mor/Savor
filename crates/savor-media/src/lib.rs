#![deny(unsafe_code)]

//! Abstrações MediaBackend e integração de pós-processamento de mídia.

pub mod dash;
pub mod ffmpeg;
pub mod hls;

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use savor_domain::errors::MediaError;

/// Metadados de análise (probe) de um arquivo de mídia.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaProbe {
    /// Nome do formato/container (ex: `mp4`, `matroska`, `mp3`).
    pub format_name: String,
    /// Duração total em segundos, se aplicável.
    pub duration_secs: Option<f64>,
    /// Bitrate estimado em bits por segundo.
    pub bit_rate: Option<u64>,
    /// Quantidade de streams detectados (vídeo, áudio, legendas, etc).
    pub streams_count: usize,
    /// Indica se possui stream de vídeo.
    pub has_video: bool,
    /// Indica se possui stream de áudio.
    pub has_audio: bool,
}

impl MediaProbe {
    /// Cria um novo `MediaProbe`.
    pub fn new(format_name: impl Into<String>, streams_count: usize) -> Self {
        Self {
            format_name: format_name.into(),
            duration_secs: None,
            bit_rate: None,
            streams_count,
            has_video: false,
            has_audio: false,
        }
    }
}

/// Operações de pós-processamento e inspeção de mídia suportadas pelo backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]

pub enum MediaOperation {
    /// Inspecionar um arquivo e extrair probe.
    Probe {
        /// Caminho do arquivo a ser inspecionado.
        input_path: PathBuf,
    },
    /// Combinar um fluxo de vídeo e um fluxo de áudio em um único arquivo final.
    MergeVideoAudio {
        /// Caminho do arquivo contendo o vídeo.
        video_path: PathBuf,
        /// Caminho do arquivo contendo o áudio.
        audio_path: PathBuf,
        /// Caminho de destino final.
        output_path: PathBuf,
    },
    /// Remuxar um arquivo alterando o container sem reencodar os codecs.
    Remux {
        /// Arquivo de entrada.
        input_path: PathBuf,
        /// Arquivo de saída.
        output_path: PathBuf,
        /// Container de destino (ex: `mp4`, `mkv`).
        target_container: String,
    },
    /// Extrair áudio de um arquivo de vídeo.
    ExtractAudio {
        /// Arquivo de entrada com áudio.
        input_path: PathBuf,
        /// Arquivo de saída do áudio.
        output_path: PathBuf,
        /// Codec de saída desejado (ex: `mp3`, `aac`, `copy`).
        target_codec: String,
    },
    /// Incorporar legendas no arquivo de vídeo.
    EmbedSubtitles {
        input_path: PathBuf,
        subtitles_path: PathBuf,
        output_path: PathBuf,
    },
    /// Incorporar thumbnail no arquivo.
    EmbedThumbnail {
        input_path: PathBuf,
        thumbnail_path: PathBuf,
        output_path: PathBuf,
    },
    /// Escrever metadados no arquivo.
    WriteMetadata {
        input_path: PathBuf,
        metadata: std::collections::HashMap<String, String>,
        output_path: PathBuf,
    },
    /// Converter para formato de animação (ex: GIF, WebP, Ugoira).
    ConvertAnimation {
        input_path: PathBuf,
        output_path: PathBuf,
        format: String,
    },
    /// Transcodificar o arquivo.
    Transcode {
        input_path: PathBuf,
        output_path: PathBuf,
        video_codec: Option<String>,
        audio_codec: Option<String>,
    },
}

/// Resultado retornado pela execução de uma `MediaOperation`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaOutput {
    /// Caminho do arquivo resultante da operação.
    pub output_path: PathBuf,
    /// Probe opcional do arquivo gerado.
    pub probe: Option<MediaProbe>,
}

impl MediaOutput {
    /// Cria um novo `MediaOutput`.
    pub fn new(output_path: impl Into<PathBuf>) -> Self {
        Self {
            output_path: output_path.into(),
            probe: None,
        }
    }

    /// Anexa metadados de probe ao resultado.
    pub fn with_probe(mut self, probe: MediaProbe) -> Self {
        self.probe = Some(probe);
        self
    }
}

/// Contrato público soberano para backends de processamento de mídia do Savor.
#[async_trait]
pub trait MediaBackend: Send + Sync {
    /// Inspeciona o arquivo especificado e extrai a estrutura de probe.
    async fn probe(&self, input: &Path) -> Result<MediaProbe, MediaError>;

    /// Executa a operação de pós-processamento solicitada.
    async fn execute(&self, operation: MediaOperation) -> Result<MediaOutput, MediaError>;
}
