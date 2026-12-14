//! Políticas de formato, retry, concorrência e pós-processamento do Savor.

use serde::{Deserialize, Serialize};

/// Política de seleção de formatos de mídia.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum FormatPolicy {
    /// Seleciona a melhor qualidade disponível (comportamento padrão).
    #[default]
    BestQuality,
    /// Seleciona apenas fluxos de áudio.
    AudioOnly,
    /// Seleciona apenas fluxos de vídeo.
    VideoOnly,
    /// Seleciona a combinação ideal de vídeo e áudio separados para fusão.
    VideoAndAudio,
    /// Especifica um formato rígido por seu ID.
    SpecificFormatId(String),
    /// Expressão DSL customizada de seleção.
    CustomSelector(String),
}

/// Política de retentativas para falhas temporárias de rede/download.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetryPolicy {
    /// Número máximo de tentativas por requisição/fragmento.
    pub max_retries: u32,
    /// Tempo de espera inicial em milissegundos.
    pub initial_backoff_ms: u64,
    /// Tempo de espera máximo em milissegundos.
    pub max_backoff_ms: u64,
    /// Multiplicador de backoff exponencial.
    pub backoff_multiplier: f64,
    /// Tenta novamente em falhas de rede transitórias.
    pub retry_on_network_errors: bool,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 3,
            initial_backoff_ms: 1000,
            max_backoff_ms: 30000,
            backoff_multiplier: 2.0,
            retry_on_network_errors: true,
        }
    }
}

/// Política de limites de concorrência e controle de banda.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ConcurrencyPolicy {
    /// Número máximo de downloads paralelos no agendador.
    pub max_parallel_downloads: u32,
    /// Número máximo de threads de fragmentos HLS/DASH.
    pub max_fragment_threads: u32,
    /// Limite opcional de velocidade em bytes por segundo.
    pub download_rate_limit_bytes_per_sec: Option<u64>,
}

impl Default for ConcurrencyPolicy {
    fn default() -> Self {
        Self {
            max_parallel_downloads: 4,
            max_fragment_threads: 4,
            download_rate_limit_bytes_per_sec: None,
        }
    }
}

/// Origem da requisição de download no ecossistema Savor.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum RequestSource {
    /// Execução via interface de linha de comando (`savor`).
    #[default]
    Cli,
    /// Execução solicitada ao Daemon via HTTP API.
    DaemonApi,
    /// Execução direta via API da biblioteca Rust.
    RustApi,
    /// Execução vinda de interface gráfica/Web UI.
    WebUi,
    /// Execução via arquivo em lote.
    Batch,
    /// Outra origem customizada.
    Custom(String),
}

/// Passos de pós-processamento agendados para execução após a conclusão do download.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostProcessingStep {
    /// Remux do contêiner sem reencodificação (ex: de ts para mp4).
    Remux { target_container: String },
    /// Fusão de faixas separadas de áudio e vídeo (usando FFmpeg).
    MergeVideoAudio,
    /// Extração de faixa de áudio no formato especificado.
    ExtractAudio { target_format: String },
    /// Embutir legendas no contêiner final.
    EmbedSubtitles,
    /// Embutir miniatura/capa no arquivo.
    EmbedThumbnail,
    /// Escrever arquivo sidecar com metadados em JSON.
    WriteMetadataJson,
    /// Operação customizada de pós-processamento.
    Custom(String),
}
