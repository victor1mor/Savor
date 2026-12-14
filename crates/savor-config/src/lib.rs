#![deny(unsafe_code)]

//! Carregamento, merge e validação de configurações do Savor.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Versão do schema de configuração (v1).
pub const CURRENT_CONFIG_VERSION: u32 = 1;

/// Erros de validação e parsing de configuração.
#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum ConfigError {
    /// Versão de configuração incompatível ou não suportada.
    #[error(
        "Versão de configuração não suportada (origem '{origin}'): config_version = {version}; \
         este Savor lê só config_version = 1"
    )]
    UnsupportedVersion { origin: String, version: u32 },

    /// Falha na serialização ou desserialização TOML.
    #[error("Erro no formato TOML (origem '{origin}'): {message}")]
    TomlError { origin: String, message: String },

    /// Chave desconhecida detectada na configuração.
    #[error("Chave desconhecida '{key}' na origem '{origin}'")]
    UnknownKey { origin: String, key: String },

    /// Erro de validação dos valores de configuração.
    #[error("Erro de validação na chave '{key}' (origem: {origin}): {message}")]
    ValidationError {
        origin: String,
        key: String,
        message: String,
    },

    /// Erro ocorrido durante a migração da configuração.
    #[error("Erro na migração de configuração (origem '{origin}'): {message}")]
    MigrationError { origin: String, message: String },
}

impl ConfigError {
    pub fn validation_error(
        origin: impl Into<String>,
        key: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::ValidationError {
            origin: origin.into(),
            key: key.into(),
            message: redact_sensitive_info(&message.into()),
        }
    }

    pub fn unknown_key(origin: impl Into<String>, key: impl Into<String>) -> Self {
        Self::UnknownKey {
            origin: origin.into(),
            key: key.into(),
        }
    }

    pub fn toml_error(origin: impl Into<String>, message: impl Into<String>) -> Self {
        Self::TomlError {
            origin: origin.into(),
            message: redact_sensitive_info(&message.into()),
        }
    }

    pub fn unsupported_version(origin: impl Into<String>, version: u32) -> Self {
        Self::UnsupportedVersion {
            origin: origin.into(),
            version,
        }
    }

    pub fn migration_error(origin: impl Into<String>, message: impl Into<String>) -> Self {
        Self::MigrationError {
            origin: origin.into(),
            message: redact_sensitive_info(&message.into()),
        }
    }
}

/// Redige informações sensíveis (cookies, tokens, senhas, chaves) delegando para a implementação central de redação do domínio.
pub fn redact_sensitive_info(input: &str) -> String {
    savor_domain::redact_sensitive_info(input)
}

/// Detecta chaves desconhecidas em uma string TOML para os schemas do Savor v1.
pub fn detect_unknown_keys(toml_str: &str, origin: &str) -> Result<(), ConfigError> {
    let value: toml::Value =
        toml::from_str(toml_str).map_err(|e| ConfigError::toml_error(origin, e.to_string()))?;

    let table = match value.as_table() {
        Some(t) => t,
        None => return Ok(()),
    };

    let allowed_top_level = [
        "config_version",
        "download",
        "paths",
        "network",
        "media",
        "storage",
        "daemon",
    ];

    for (k, v) in table {
        if !allowed_top_level.contains(&k.as_str()) {
            return Err(ConfigError::unknown_key(origin, k));
        }

        if let Some(subtable) = v.as_table() {
            let allowed_sub = match k.as_str() {
                "download" => vec![
                    "concurrency",
                    "fragment_concurrency",
                    "retries",
                    "rate_limit",
                    "live_duration_seconds",
                ],
                "paths" => vec!["base", "template"],
                "network" => vec![
                    "timeout_seconds",
                    "proxy",
                    "cookies_file",
                    "ssrf_allow_private_ips",
                    "ssrf_allowed_cidrs",
                    "ssrf_blocked_cidrs",
                    "ssrf_allowed_hosts",
                    "ssrf_blocked_hosts",
                ],
                "media" => vec!["backend"],
                "storage" => vec!["url"],
                "daemon" => vec![
                    "enabled",
                    "bind",
                    "port",
                    "token",
                    "token_file",
                    "max_body_bytes",
                    "rate_limit_per_minute",
                    "output_roots",
                ],
                _ => vec![],
            };

            for (sub_k, _) in subtable {
                if !allowed_sub.contains(&sub_k.as_str()) {
                    return Err(ConfigError::unknown_key(origin, format!("{k}.{sub_k}")));
                }
            }
        }
    }

    Ok(())
}

fn default_config_version() -> u32 {
    CURRENT_CONFIG_VERSION
}

fn default_concurrency() -> u32 {
    4
}

fn default_fragment_concurrency() -> u32 {
    4
}

fn default_retries() -> u32 {
    8
}

fn default_rate_limit() -> String {
    "0".to_string()
}

fn default_paths_base() -> String {
    "~/Downloads/Savor".to_string()
}

fn default_paths_template() -> String {
    "{platform}/{creator}/{date}-{title}-{id}.{ext}".to_string()
}

fn default_timeout_seconds() -> u64 {
    30
}

fn default_proxy() -> String {
    String::new()
}

fn default_media_backend() -> String {
    "ffmpeg".to_string()
}

fn default_storage_url() -> String {
    "sqlite://~/.local/share/savor/savor.db".to_string()
}

fn default_daemon_enabled() -> bool {
    false
}

fn default_daemon_bind() -> String {
    "127.0.0.1".to_string()
}

fn default_daemon_port() -> u16 {
    7290
}

fn default_daemon_token() -> String {
    String::new()
}

fn default_daemon_token_file() -> String {
    String::new()
}

fn default_daemon_max_body_bytes() -> u64 {
    16 * 1024 * 1024
}

fn default_daemon_rate_limit_per_minute() -> u64 {
    0
}

fn default_daemon_output_roots() -> Vec<String> {
    Vec::new()
}

/// Rastreamento da origem dos campos de configuração para relatório de erros preciso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldOrigins {
    pub config_version: String,
    pub concurrency: String,
    pub fragment_concurrency: String,
    pub retries: String,
    pub rate_limit: String,
    pub base: String,
    pub template: String,
    pub timeout_seconds: String,
    pub proxy: String,
    pub backend: String,
    pub storage_url: String,
    pub daemon_enabled: String,
    pub daemon_bind: String,
    pub daemon_port: String,
    pub daemon_token: String,
    pub daemon_token_file: String,
    pub daemon_max_body_bytes: String,
    pub daemon_rate_limit_per_minute: String,
}

impl Default for FieldOrigins {
    fn default() -> Self {
        Self {
            config_version: "defaults".to_string(),
            concurrency: "defaults".to_string(),
            fragment_concurrency: "defaults".to_string(),
            retries: "defaults".to_string(),
            rate_limit: "defaults".to_string(),
            base: "defaults".to_string(),
            template: "defaults".to_string(),
            timeout_seconds: "defaults".to_string(),
            proxy: "defaults".to_string(),
            backend: "defaults".to_string(),
            storage_url: "defaults".to_string(),
            daemon_enabled: "defaults".to_string(),
            daemon_bind: "defaults".to_string(),
            daemon_port: "defaults".to_string(),
            daemon_token: "defaults".to_string(),
            daemon_token_file: "defaults".to_string(),
            daemon_max_body_bytes: "defaults".to_string(),
            daemon_rate_limit_per_minute: "defaults".to_string(),
        }
    }
}

/// Configuração principal do Savor (v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Versão do schema de configuração.
    #[serde(default = "default_config_version")]
    pub config_version: u32,

    /// Configurações de download.
    #[serde(default)]
    pub download: DownloadConfig,

    /// Configurações de caminhos de arquivos e templates.
    #[serde(default)]
    pub paths: PathsConfig,

    /// Configurações de rede.
    #[serde(default)]
    pub network: NetworkConfig,

    /// Configurações de mídia e pós-processamento.
    #[serde(default)]
    pub media: MediaConfig,

    /// Configurações de armazenamento e banco de dados.
    #[serde(default)]
    pub storage: StorageConfig,

    /// Configurações do daemon e da API HTTP (serviço opcional).
    #[serde(default)]
    pub daemon: DaemonConfig,
}

/// Configurações de download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadConfig {
    /// Número de downloads concorrentes.
    #[serde(default = "default_concurrency")]
    pub concurrency: u32,

    /// Concorrência de fragmentos para HLS/DASH.
    #[serde(default = "default_fragment_concurrency")]
    pub fragment_concurrency: u32,

    /// Quantidade de tentativas em falhas temporárias.
    #[serde(default = "default_retries")]
    pub retries: u32,

    /// Limite de taxa de download (ex: "0" para ilimitado, "10M", etc.).
    #[serde(default = "default_rate_limit")]
    pub rate_limit: String,

    /// Duração máxima em segundos para gravação de lives (None = grava até o usuário parar).
    #[serde(default)]
    pub live_duration_seconds: Option<u64>,
}

impl Default for DownloadConfig {
    fn default() -> Self {
        Self {
            concurrency: default_concurrency(),
            fragment_concurrency: default_fragment_concurrency(),
            retries: default_retries(),
            rate_limit: default_rate_limit(),
            live_duration_seconds: None,
        }
    }
}

/// Configurações de caminhos e templates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathsConfig {
    /// Diretório base de downloads.
    #[serde(default = "default_paths_base")]
    pub base: String,

    /// Template de nomeação de arquivo final.
    #[serde(default = "default_paths_template")]
    pub template: String,
}

impl Default for PathsConfig {
    fn default() -> Self {
        Self {
            base: default_paths_base(),
            template: default_paths_template(),
        }
    }
}

/// Configurações de rede.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkConfig {
    /// Timeout de conexões e requisições em segundos.
    #[serde(default = "default_timeout_seconds")]
    pub timeout_seconds: u64,

    /// URL de proxy HTTP/HTTPS/SOCKS (vazia se nenhum).
    #[serde(default = "default_proxy")]
    pub proxy: String,

    /// Permite IPs privados/loopback/link-local se true (padrão: false).
    #[serde(default)]
    pub ssrf_allow_private_ips: bool,

    /// Lista de CIDRs explicitamente permitidos para SSRF.
    #[serde(default)]
    pub ssrf_allowed_cidrs: Vec<String>,

    /// Lista de CIDRs explicitamente bloqueados para SSRF.
    #[serde(default)]
    pub ssrf_blocked_cidrs: Vec<String>,

    /// Lista de hosts explicitamente permitidos para SSRF.
    #[serde(default)]
    pub ssrf_allowed_hosts: Vec<String>,

    /// Lista de hosts explicitamente bloqueados para SSRF.
    #[serde(default)]
    pub ssrf_blocked_hosts: Vec<String>,

    /// Caminho opcional para arquivo de cookies no formato Netscape (`cookies.txt`).
    #[serde(default)]
    pub cookies_file: Option<String>,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            timeout_seconds: default_timeout_seconds(),
            proxy: default_proxy(),
            ssrf_allow_private_ips: false,
            ssrf_allowed_cidrs: Vec::new(),
            ssrf_blocked_cidrs: Vec::new(),
            ssrf_allowed_hosts: Vec::new(),
            ssrf_blocked_hosts: Vec::new(),
            cookies_file: None,
        }
    }
}

/// Configurações de mídia e backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaConfig {
    /// Nome/caminho do backend de mídia (ex: "ffmpeg").
    #[serde(default = "default_media_backend")]
    pub backend: String,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            backend: default_media_backend(),
        }
    }
}

/// Configurações de armazenamento e persistência.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageConfig {
    /// URL de conexão com o banco de dados (ex: SQLite).
    #[serde(default = "default_storage_url")]
    pub url: String,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            url: default_storage_url(),
        }
    }
}

impl StorageConfig {
    /// Resolve SQLite paths once for all consumers; never create a literal `~` directory.
    pub fn sqlite_path(&self) -> std::io::Result<PathBuf> {
        if self.url == "sqlite::memory:" {
            return Ok(PathBuf::from(":memory:"));
        }
        let path = PathBuf::from(self.url.strip_prefix("sqlite://").unwrap_or(&self.url));
        if let Ok(relative) = path.strip_prefix("~") {
            let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
            let directory = std::env::var_os(home)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "home directory is unavailable",
                    )
                })?;
            return Ok(PathBuf::from(directory).join(relative));
        }
        Ok(path)
    }
}

/// Configurações do daemon e da API HTTP (serviço opcional).
///
/// Por padrão o daemon escuta somente loopback (`127.0.0.1`) e não exige token.
/// Bind não-loopback (LAN/WAN) exige token (via `token` ou `token_file`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonConfig {
    /// Habilita o serviço do daemon no carregamento padrão.
    #[serde(default = "default_daemon_enabled")]
    pub enabled: bool,

    /// Endereço de bind da API HTTP. Loopback por padrão.
    #[serde(default = "default_daemon_bind")]
    pub bind: String,

    /// Porta da API HTTP.
    #[serde(default = "default_daemon_port")]
    pub port: u16,

    /// Token bearer estático. Vazio significa "não configurado".
    /// Não deve ser usado em binds não-loopback.
    #[serde(default = "default_daemon_token")]
    pub token: String,

    /// Caminho de arquivo contendo o token bearer (uma linha, sem quebras).
    #[serde(default = "default_daemon_token_file")]
    pub token_file: String,

    /// Limite máximo de bytes aceitos no corpo das requisições.
    #[serde(default = "default_daemon_max_body_bytes")]
    pub max_body_bytes: u64,

    /// Limite de requisições por minuto por cliente (0 = sem limite).
    #[serde(default = "default_daemon_rate_limit_per_minute")]
    pub rate_limit_per_minute: u64,

    /// Raízes permitidas para caminhos de saída enviados pela API.
    /// Vazio = nenhuma root externa; somente o `paths.base` é permitido.
    #[serde(default = "default_daemon_output_roots")]
    pub output_roots: Vec<String>,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            enabled: default_daemon_enabled(),
            bind: default_daemon_bind(),
            port: default_daemon_port(),
            token: default_daemon_token(),
            token_file: default_daemon_token_file(),
            max_body_bytes: default_daemon_max_body_bytes(),
            rate_limit_per_minute: default_daemon_rate_limit_per_minute(),
            output_roots: default_daemon_output_roots(),
        }
    }
}

/// Retorna `true` se o endereço de bind informado é um endereço de loopback.
pub fn is_loopback_bind(bind: &str) -> bool {
    let bind = bind.trim();
    if bind.is_empty() {
        return false;
    }
    if bind.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Ok(ip) = bind.parse::<std::net::IpAddr>() {
        return ip.is_loopback();
    }
    // Sem DNS durante validação: qualquer outro hostname não é considerado loopback.
    false
}

impl Default for Config {
    fn default() -> Self {
        Self {
            config_version: CURRENT_CONFIG_VERSION,
            download: DownloadConfig::default(),
            paths: PathsConfig::default(),
            network: NetworkConfig::default(),
            media: MediaConfig::default(),
            storage: StorageConfig::default(),
            daemon: DaemonConfig::default(),
        }
    }
}

impl Config {
    /// Desserializa a configuração a partir de uma string TOML e valida os campos (com origem "toml").
    pub fn from_toml(toml_str: &str) -> Result<Self, ConfigError> {
        Self::from_toml_with_origin_and_compat(toml_str, "toml", false)
    }

    /// Desserializa a configuração especificando origem e modo de compatibilidade para chaves desconhecidas.
    pub fn from_toml_with_origin_and_compat(
        toml_str: &str,
        origin: &str,
        allow_unknown_keys: bool,
    ) -> Result<Self, ConfigError> {
        if !allow_unknown_keys {
            detect_unknown_keys(toml_str, origin)?;
        }
        let config: Config =
            toml::from_str(toml_str).map_err(|e| ConfigError::toml_error(origin, e.to_string()))?;
        config.validate_with_origin(origin)?;
        Ok(config)
    }

    /// Serializa a configuração para uma string TOML formatada.
    pub fn to_toml(&self) -> Result<String, ConfigError> {
        toml::to_string_pretty(self).map_err(|e| ConfigError::toml_error("runtime", e.to_string()))
    }

    /// Valida as invariantes e regras do schema v1 de configuração com origem "runtime".
    pub fn validate(&self) -> Result<(), ConfigError> {
        let origins = FieldOrigins::default();
        self.validate_with_origins(&origins)
    }

    /// Valida com uma origem única especificada.
    pub fn validate_with_origin(&self, origin: &str) -> Result<(), ConfigError> {
        let origins = FieldOrigins {
            config_version: origin.to_string(),
            concurrency: origin.to_string(),
            fragment_concurrency: origin.to_string(),
            retries: origin.to_string(),
            rate_limit: origin.to_string(),
            base: origin.to_string(),
            template: origin.to_string(),
            timeout_seconds: origin.to_string(),
            proxy: origin.to_string(),
            backend: origin.to_string(),
            storage_url: origin.to_string(),
            daemon_enabled: origin.to_string(),
            daemon_bind: origin.to_string(),
            daemon_port: origin.to_string(),
            daemon_token: origin.to_string(),
            daemon_token_file: origin.to_string(),
            daemon_max_body_bytes: origin.to_string(),
            daemon_rate_limit_per_minute: origin.to_string(),
        };
        self.validate_with_origins(&origins)
    }

    /// Valida as invariantes utilizando origens por campo.
    pub fn validate_with_origins(&self, origins: &FieldOrigins) -> Result<(), ConfigError> {
        if self.config_version != CURRENT_CONFIG_VERSION {
            return Err(ConfigError::unsupported_version(
                &origins.config_version,
                self.config_version,
            ));
        }

        if self.download.concurrency == 0 {
            return Err(ConfigError::validation_error(
                &origins.concurrency,
                "download.concurrency",
                "concorrência deve ser maior que 0",
            ));
        }

        if self.download.fragment_concurrency == 0 {
            return Err(ConfigError::validation_error(
                &origins.fragment_concurrency,
                "download.fragment_concurrency",
                "concorrência de fragmentos deve ser maior que 0",
            ));
        }

        if self.network.timeout_seconds == 0 {
            return Err(ConfigError::validation_error(
                &origins.timeout_seconds,
                "network.timeout_seconds",
                "timeout_seconds deve ser maior que 0",
            ));
        }

        if self.paths.base.trim().is_empty() {
            return Err(ConfigError::validation_error(
                &origins.base,
                "paths.base",
                "caminho base não pode ser vazio",
            ));
        }

        if self.paths.template.trim().is_empty() {
            return Err(ConfigError::validation_error(
                &origins.template,
                "paths.template",
                "template de caminho não pode ser vazio",
            ));
        }

        if self.storage.url.trim().is_empty() {
            return Err(ConfigError::validation_error(
                &origins.storage_url,
                "storage.url",
                "URL de storage não pode ser vazia",
            ));
        }

        if self.daemon.bind.trim().is_empty() {
            return Err(ConfigError::validation_error(
                &origins.daemon_bind,
                "daemon.bind",
                "endereço de bind do daemon não pode ser vazio",
            ));
        }

        if self.daemon.port == 0 {
            return Err(ConfigError::validation_error(
                &origins.daemon_port,
                "daemon.port",
                "porta do daemon deve ser maior que 0",
            ));
        }

        if self.daemon.max_body_bytes == 0 {
            return Err(ConfigError::validation_error(
                &origins.daemon_max_body_bytes,
                "daemon.max_body_bytes",
                "limite de corpo do daemon deve ser maior que 0",
            ));
        }

        let token_configured =
            !self.daemon.token.trim().is_empty() || !self.daemon.token_file.trim().is_empty();
        if !is_loopback_bind(&self.daemon.bind) && !token_configured {
            return Err(ConfigError::validation_error(
                &origins.daemon_bind,
                "daemon.bind",
                "bind não-loopback exige token (daemon.token ou daemon.token_file)",
            ));
        }

        self.assert_no_secrets(origins)?;

        Ok(())
    }

    /// Verifica se a configuração contém segredos expostos em texto plano nas strings visíveis.
    fn assert_no_secrets(&self, origins: &FieldOrigins) -> Result<(), ConfigError> {
        let suspicious_keywords = ["password=", "secret=", "token=", "bearer "];

        let fields_to_check = [
            ("network.proxy", self.network.proxy.as_str(), &origins.proxy),
            (
                "storage.url",
                self.storage.url.as_str(),
                &origins.storage_url,
            ),
        ];

        for (key, val, origin) in fields_to_check {
            let val_lower = val.to_lowercase();
            for kw in suspicious_keywords {
                if val_lower.contains(kw) {
                    let redacted_val = redact_sensitive_info(val);
                    return Err(ConfigError::validation_error(
                        origin,
                        key,
                        format!(
                            "configuração contém possível segredo exposto em texto plano: {redacted_val}"
                        ),
                    ));
                }
            }
        }

        Ok(())
    }
}

/// Configuração parcial usada para representar sobreposições (overrides) em qualquer nível de precedência.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartialConfig {
    pub config_version: Option<u32>,
    pub download: Option<PartialDownloadConfig>,
    pub paths: Option<PartialPathsConfig>,
    pub network: Option<PartialNetworkConfig>,
    pub media: Option<PartialMediaConfig>,
    pub storage: Option<PartialStorageConfig>,
    pub daemon: Option<PartialDaemonConfig>,
}

/// Parcial para `DownloadConfig`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartialDownloadConfig {
    pub concurrency: Option<u32>,
    pub fragment_concurrency: Option<u32>,
    pub retries: Option<u32>,
    pub rate_limit: Option<String>,
}

/// Parcial para `PathsConfig`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartialPathsConfig {
    pub base: Option<String>,
    pub template: Option<String>,
}

/// Parcial para `NetworkConfig`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartialNetworkConfig {
    pub timeout_seconds: Option<u64>,
    pub proxy: Option<String>,
    pub cookies_file: Option<String>,
    pub ssrf_allow_private_ips: Option<bool>,
    pub ssrf_allowed_cidrs: Option<Vec<String>>,
    pub ssrf_blocked_cidrs: Option<Vec<String>>,
    pub ssrf_allowed_hosts: Option<Vec<String>>,
    pub ssrf_blocked_hosts: Option<Vec<String>>,
}

/// Parcial para `MediaConfig`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartialMediaConfig {
    pub backend: Option<String>,
}

/// Parcial para `StorageConfig`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartialStorageConfig {
    pub url: Option<String>,
}

/// Parcial para `DaemonConfig`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartialDaemonConfig {
    pub enabled: Option<bool>,
    pub bind: Option<String>,
    pub port: Option<u16>,
    pub token: Option<String>,
    pub token_file: Option<String>,
    pub max_body_bytes: Option<u64>,
    pub rate_limit_per_minute: Option<u64>,
    pub output_roots: Option<Vec<String>>,
}

impl PartialConfig {
    /// Desserializa um TOML parcial (origem "toml").
    pub fn from_toml(toml_str: &str) -> Result<Self, ConfigError> {
        Self::from_toml_with_origin_and_compat(toml_str, "toml", false)
    }

    /// Desserializa um TOML parcial com origem e modo de compatibilidade explicitados.
    pub fn from_toml_with_origin_and_compat(
        toml_str: &str,
        origin: &str,
        allow_unknown_keys: bool,
    ) -> Result<Self, ConfigError> {
        if !allow_unknown_keys {
            detect_unknown_keys(toml_str, origin)?;
        }
        toml::from_str(toml_str).map_err(|e| ConfigError::toml_error(origin, e.to_string()))
    }

    /// Mescla outro `PartialConfig` por cima deste (in-place).
    pub fn merge_over(&mut self, overlay: PartialConfig) {
        if let Some(v) = overlay.config_version {
            self.config_version = Some(v);
        }

        if let Some(dl_overlay) = overlay.download {
            let dl = self.download.get_or_insert_with(Default::default);
            if let Some(v) = dl_overlay.concurrency {
                dl.concurrency = Some(v);
            }
            if let Some(v) = dl_overlay.fragment_concurrency {
                dl.fragment_concurrency = Some(v);
            }
            if let Some(v) = dl_overlay.retries {
                dl.retries = Some(v);
            }
            if let Some(v) = dl_overlay.rate_limit {
                dl.rate_limit = Some(v);
            }
        }

        if let Some(p_overlay) = overlay.paths {
            let p = self.paths.get_or_insert_with(Default::default);
            if let Some(v) = p_overlay.base {
                p.base = Some(v);
            }
            if let Some(v) = p_overlay.template {
                p.template = Some(v);
            }
        }

        if let Some(net_overlay) = overlay.network {
            let net = self.network.get_or_insert_with(Default::default);
            if let Some(v) = net_overlay.timeout_seconds {
                net.timeout_seconds = Some(v);
            }
            if let Some(v) = net_overlay.proxy {
                net.proxy = Some(v);
            }
            if let Some(v) = net_overlay.cookies_file {
                net.cookies_file = Some(v);
            }
            if let Some(v) = net_overlay.ssrf_allow_private_ips {
                net.ssrf_allow_private_ips = Some(v);
            }
            if let Some(v) = net_overlay.ssrf_allowed_cidrs {
                net.ssrf_allowed_cidrs = Some(v);
            }
            if let Some(v) = net_overlay.ssrf_blocked_cidrs {
                net.ssrf_blocked_cidrs = Some(v);
            }
            if let Some(v) = net_overlay.ssrf_allowed_hosts {
                net.ssrf_allowed_hosts = Some(v);
            }
            if let Some(v) = net_overlay.ssrf_blocked_hosts {
                net.ssrf_blocked_hosts = Some(v);
            }
        }

        if let Some(med_overlay) = overlay.media {
            let med = self.media.get_or_insert_with(Default::default);
            if let Some(v) = med_overlay.backend {
                med.backend = Some(v);
            }
        }

        if let Some(st_overlay) = overlay.storage {
            let st = self.storage.get_or_insert_with(Default::default);
            if let Some(v) = st_overlay.url {
                st.url = Some(v);
            }
        }

        if let Some(d_overlay) = overlay.daemon {
            let d = self.daemon.get_or_insert_with(Default::default);
            if let Some(v) = d_overlay.enabled {
                d.enabled = Some(v);
            }
            if let Some(v) = d_overlay.bind {
                d.bind = Some(v);
            }
            if let Some(v) = d_overlay.port {
                d.port = Some(v);
            }
            if let Some(v) = d_overlay.token {
                d.token = Some(v);
            }
            if let Some(v) = d_overlay.token_file {
                d.token_file = Some(v);
            }
            if let Some(v) = d_overlay.max_body_bytes {
                d.max_body_bytes = Some(v);
            }
            if let Some(v) = d_overlay.rate_limit_per_minute {
                d.rate_limit_per_minute = Some(v);
            }
            if let Some(v) = d_overlay.output_roots {
                d.output_roots = Some(v);
            }
        }
    }

    /// Aplica as definições deste `PartialConfig` em um `Config` e atualiza o rastreamento de origens.
    pub fn apply_to_with_origin(
        &self,
        target: &mut Config,
        origins: &mut FieldOrigins,
        origin_name: &str,
    ) {
        if let Some(v) = self.config_version {
            target.config_version = v;
            origins.config_version = origin_name.to_string();
        }

        if let Some(ref dl) = self.download {
            if let Some(v) = dl.concurrency {
                target.download.concurrency = v;
                origins.concurrency = origin_name.to_string();
            }
            if let Some(v) = dl.fragment_concurrency {
                target.download.fragment_concurrency = v;
                origins.fragment_concurrency = origin_name.to_string();
            }
            if let Some(v) = dl.retries {
                target.download.retries = v;
                origins.retries = origin_name.to_string();
            }
            if let Some(ref v) = dl.rate_limit {
                target.download.rate_limit = v.clone();
                origins.rate_limit = origin_name.to_string();
            }
        }

        if let Some(ref p) = self.paths {
            if let Some(ref v) = p.base {
                target.paths.base = v.clone();
                origins.base = origin_name.to_string();
            }
            if let Some(ref v) = p.template {
                target.paths.template = v.clone();
                origins.template = origin_name.to_string();
            }
        }

        if let Some(ref net) = self.network {
            if let Some(v) = net.timeout_seconds {
                target.network.timeout_seconds = v;
                origins.timeout_seconds = origin_name.to_string();
            }
            if let Some(ref v) = net.proxy {
                target.network.proxy = v.clone();
                origins.proxy = origin_name.to_string();
            }
            if let Some(ref v) = net.cookies_file {
                target.network.cookies_file = Some(v.clone());
            }
            if let Some(v) = net.ssrf_allow_private_ips {
                target.network.ssrf_allow_private_ips = v;
            }
            if let Some(ref v) = net.ssrf_allowed_cidrs {
                target.network.ssrf_allowed_cidrs = v.clone();
            }
            if let Some(ref v) = net.ssrf_blocked_cidrs {
                target.network.ssrf_blocked_cidrs = v.clone();
            }
            if let Some(ref v) = net.ssrf_allowed_hosts {
                target.network.ssrf_allowed_hosts = v.clone();
            }
            if let Some(ref v) = net.ssrf_blocked_hosts {
                target.network.ssrf_blocked_hosts = v.clone();
            }
        }

        if let Some(ref med) = self.media {
            if let Some(ref v) = med.backend {
                target.media.backend = v.clone();
                origins.backend = origin_name.to_string();
            }
        }

        if let Some(ref st) = self.storage {
            if let Some(ref v) = st.url {
                target.storage.url = v.clone();
                origins.storage_url = origin_name.to_string();
            }
        }

        if let Some(ref d) = self.daemon {
            if let Some(v) = d.enabled {
                target.daemon.enabled = v;
                origins.daemon_enabled = origin_name.to_string();
            }
            if let Some(ref v) = d.bind {
                target.daemon.bind = v.clone();
                origins.daemon_bind = origin_name.to_string();
            }
            if let Some(v) = d.port {
                target.daemon.port = v;
                origins.daemon_port = origin_name.to_string();
            }
            if let Some(ref v) = d.token {
                target.daemon.token = v.clone();
                origins.daemon_token = origin_name.to_string();
            }
            if let Some(ref v) = d.token_file {
                target.daemon.token_file = v.clone();
                origins.daemon_token_file = origin_name.to_string();
            }
            if let Some(v) = d.max_body_bytes {
                target.daemon.max_body_bytes = v;
                origins.daemon_max_body_bytes = origin_name.to_string();
            }
            if let Some(v) = d.rate_limit_per_minute {
                target.daemon.rate_limit_per_minute = v;
                origins.daemon_rate_limit_per_minute = origin_name.to_string();
            }
            if let Some(ref v) = d.output_roots {
                target.daemon.output_roots = v.clone();
            }
        }
    }

    /// Aplica as definições presentes neste `PartialConfig` sobre uma instância `Config`.
    pub fn apply_to(&self, target: &mut Config) {
        let mut origins = FieldOrigins::default();
        self.apply_to_with_origin(target, &mut origins, "override");
    }

    /// Tenta construir um `PartialConfig` a partir de um iterador de variáveis de ambiente suportadas.
    pub fn try_from_env_iter<I, K, V>(vars: I) -> Result<Self, ConfigError>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: AsRef<str>,
    {
        let mut partial = PartialConfig::default();

        for (k, v) in vars {
            let key_str = k.as_ref();
            let val_str = v.as_ref();

            match key_str {
                "SAVOR_DOWNLOAD_CONCURRENCY" => {
                    let parsed = val_str.parse::<u32>().map_err(|_| {
                        ConfigError::validation_error(
                            "env",
                            key_str,
                            "valor numérico inválido para concorrência",
                        )
                    })?;
                    let dl = partial.download.get_or_insert_with(Default::default);
                    dl.concurrency = Some(parsed);
                }
                "SAVOR_DOWNLOAD_FRAGMENT_CONCURRENCY" => {
                    let parsed = val_str.parse::<u32>().map_err(|_| {
                        ConfigError::validation_error(
                            "env",
                            key_str,
                            "valor numérico inválido para concorrência de fragmentos",
                        )
                    })?;
                    let dl = partial.download.get_or_insert_with(Default::default);
                    dl.fragment_concurrency = Some(parsed);
                }
                "SAVOR_DOWNLOAD_RETRIES" => {
                    let parsed = val_str.parse::<u32>().map_err(|_| {
                        ConfigError::validation_error(
                            "env",
                            key_str,
                            "valor numérico inválido para retries",
                        )
                    })?;
                    let dl = partial.download.get_or_insert_with(Default::default);
                    dl.retries = Some(parsed);
                }
                "SAVOR_DOWNLOAD_RATE_LIMIT" => {
                    let dl = partial.download.get_or_insert_with(Default::default);
                    dl.rate_limit = Some(val_str.to_string());
                }
                "SAVOR_PATHS_BASE" => {
                    let p = partial.paths.get_or_insert_with(Default::default);
                    p.base = Some(val_str.to_string());
                }
                "SAVOR_PATHS_TEMPLATE" => {
                    let p = partial.paths.get_or_insert_with(Default::default);
                    p.template = Some(val_str.to_string());
                }
                "SAVOR_NETWORK_TIMEOUT_SECONDS" => {
                    let parsed = val_str.parse::<u64>().map_err(|_| {
                        ConfigError::validation_error(
                            "env",
                            key_str,
                            "valor numérico inválido para timeout_seconds",
                        )
                    })?;
                    let net = partial.network.get_or_insert_with(Default::default);
                    net.timeout_seconds = Some(parsed);
                }
                "SAVOR_NETWORK_PROXY" => {
                    let net = partial.network.get_or_insert_with(Default::default);
                    net.proxy = Some(val_str.to_string());
                }
                "SAVOR_NETWORK_COOKIES_FILE" | "SAVOR_COOKIES_FILE" => {
                    let net = partial.network.get_or_insert_with(Default::default);
                    net.cookies_file = Some(val_str.to_string());
                }
                "SAVOR_NETWORK_SSRF_ALLOW_PRIVATE_IPS" => {
                    let parsed = val_str.parse::<bool>().map_err(|_| {
                        ConfigError::validation_error(
                            "env",
                            key_str,
                            "valor booleano inválido para ssrf_allow_private_ips",
                        )
                    })?;
                    let net = partial.network.get_or_insert_with(Default::default);
                    net.ssrf_allow_private_ips = Some(parsed);
                }
                "SAVOR_MEDIA_BACKEND" => {
                    let med = partial.media.get_or_insert_with(Default::default);
                    med.backend = Some(val_str.to_string());
                }
                "SAVOR_STORAGE_URL" => {
                    let st = partial.storage.get_or_insert_with(Default::default);
                    st.url = Some(val_str.to_string());
                }
                "SAVOR_DAEMON_ENABLED" => {
                    let parsed = val_str.parse::<bool>().map_err(|_| {
                        ConfigError::validation_error(
                            "env",
                            key_str,
                            "valor booleano inválido para daemon.enabled",
                        )
                    })?;
                    let d = partial.daemon.get_or_insert_with(Default::default);
                    d.enabled = Some(parsed);
                }
                "SAVOR_DAEMON_BIND" => {
                    let d = partial.daemon.get_or_insert_with(Default::default);
                    d.bind = Some(val_str.to_string());
                }
                "SAVOR_DAEMON_PORT" => {
                    let parsed = val_str.parse::<u16>().map_err(|_| {
                        ConfigError::validation_error(
                            "env",
                            key_str,
                            "valor numérico inválido para daemon.port",
                        )
                    })?;
                    let d = partial.daemon.get_or_insert_with(Default::default);
                    d.port = Some(parsed);
                }
                "SAVOR_DAEMON_TOKEN" => {
                    let d = partial.daemon.get_or_insert_with(Default::default);
                    d.token = Some(val_str.to_string());
                }
                "SAVOR_DAEMON_TOKEN_FILE" => {
                    let d = partial.daemon.get_or_insert_with(Default::default);
                    d.token_file = Some(val_str.to_string());
                }
                _ => {}
            }
        }

        Ok(partial)
    }

    /// Constrói um `PartialConfig` a partir do ambiente do sistema (`std::env::vars()`).
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::try_from_env_iter(std::env::vars())
    }
}

/// Plataformas / Sistemas Operacionais suportados pelo Savor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetOs {
    Linux,
    Windows,
    MacOs,
}

impl TargetOs {
    /// Retorna o sistema operacional alvo da compilação atual.
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Caminhos padronizados de configuração e armazenamento de dados por sistema operacional.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformPaths {
    /// Sistema operacional alvo destes caminhos.
    pub target_os: TargetOs,
    /// Caminho do arquivo de configuração global/sistema.
    pub system_config_path: PathBuf,
    /// Caminho do arquivo de configuração do usuário.
    pub user_config_path: PathBuf,
    /// Caminho do arquivo de configuração local do projeto (portável).
    pub project_config_path: PathBuf,
    /// Diretório base de armazenamento de dados (ex: SQLite, cache, estado).
    pub user_data_dir: PathBuf,
}

impl PlatformPaths {
    /// Resolve os caminhos padrão para um `TargetOs` específico utilizando uma função extratora de variáveis de ambiente.
    pub fn for_target<F>(target_os: TargetOs, get_env: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        let home = get_env("HOME")
            .or_else(|| get_env("USERPROFILE"))
            .unwrap_or_else(|| {
                if target_os == TargetOs::Windows {
                    r"C:\Users\Default".to_string()
                } else {
                    "/home/user".to_string()
                }
            });

        let (system_config_path, user_config_path, user_data_dir) = match target_os {
            TargetOs::Linux => {
                let sys = PathBuf::from("/etc/savor/config.toml");

                let user_cfg_base = get_env("XDG_CONFIG_HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(&home).join(".config"));
                let usr = user_cfg_base.join("savor").join("config.toml");

                let data_base = get_env("XDG_DATA_HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(&home).join(".local").join("share"));
                let data = data_base.join("savor");

                (sys, usr, data)
            }
            TargetOs::Windows => {
                let program_data = get_env("ProgramData")
                    .or_else(|| get_env("ALLUSERSPROFILE"))
                    .unwrap_or_else(|| r"C:\ProgramData".to_string());
                let sys = PathBuf::from(program_data)
                    .join("Savor")
                    .join("config.toml");

                let appdata =
                    get_env("APPDATA").unwrap_or_else(|| format!(r"{home}\AppData\Roaming"));
                let usr = PathBuf::from(appdata).join("Savor").join("config.toml");

                let localappdata =
                    get_env("LOCALAPPDATA").unwrap_or_else(|| format!(r"{home}\AppData\Local"));
                let data = PathBuf::from(localappdata).join("Savor");

                (sys, usr, data)
            }
            TargetOs::MacOs => {
                let sys = PathBuf::from("/Library/Application Support/Savor/config.toml");

                let usr = PathBuf::from(&home)
                    .join("Library")
                    .join("Application Support")
                    .join("Savor")
                    .join("config.toml");

                let data = PathBuf::from(&home)
                    .join("Library")
                    .join("Application Support")
                    .join("Savor");

                (sys, usr, data)
            }
        };

        let project_config_path = PathBuf::from("savor.toml");

        Self {
            target_os,
            system_config_path,
            user_config_path,
            project_config_path,
            user_data_dir,
        }
    }

    /// Resolve os caminhos padrão para o SO em execução via `std::env::var`.
    pub fn for_current_os() -> Self {
        Self::for_target(TargetOs::current(), |k| std::env::var(k).ok())
    }

    /// Retorna a URL padrão do banco SQLite baseada no `user_data_dir`.
    pub fn default_storage_url(&self) -> String {
        let db_path = self.user_data_dir.join("savor.db");
        format!("sqlite://{}", db_path.to_string_lossy().replace('\\', "/"))
    }
}

/// Carregador de configurações do Savor que gerencia a ordem de precedência dos 8 níveis.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigLoader {
    system_config: Option<PartialConfig>,
    user_config: Option<PartialConfig>,
    project_config: Option<PartialConfig>,
    allow_project_config: bool,
    custom_file_config: Option<PartialConfig>,
    env_config: Option<PartialConfig>,
    cli_config: Option<PartialConfig>,
    request_config: Option<PartialConfig>,
    allow_unknown_keys: bool,
}

impl ConfigLoader {
    /// Cria uma nova instância de `ConfigLoader`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Habilita ou desabilita o modo de compatibilidade para permitir chaves desconhecidas.
    pub fn with_compatibility_mode(mut self, enabled: bool) -> Self {
        self.allow_unknown_keys = enabled;
        self
    }

    /// Nível 2: Define a configuração do sistema via `PartialConfig`.
    pub fn with_system_config(mut self, config: PartialConfig) -> Self {
        self.system_config = Some(config);
        self
    }

    /// Nível 2: Define a configuração do sistema via string TOML.
    pub fn with_system_toml(self, toml_str: &str) -> Result<Self, ConfigError> {
        let partial = PartialConfig::from_toml_with_origin_and_compat(
            toml_str,
            "sistema",
            self.allow_unknown_keys,
        )?;
        Ok(self.with_system_config(partial))
    }

    /// Nível 3: Define a configuração do usuário via `PartialConfig`.
    pub fn with_user_config(mut self, config: PartialConfig) -> Self {
        self.user_config = Some(config);
        self
    }

    /// Nível 3: Define a configuração do usuário via string TOML.
    pub fn with_user_toml(self, toml_str: &str) -> Result<Self, ConfigError> {
        let partial = PartialConfig::from_toml_with_origin_and_compat(
            toml_str,
            "usuário",
            self.allow_unknown_keys,
        )?;
        Ok(self.with_user_config(partial))
    }

    /// Nível 4: Define a configuração do projeto e a flag se ela é explicitamente habilitada.
    pub fn with_project_config(mut self, config: PartialConfig, enabled: bool) -> Self {
        self.project_config = Some(config);
        self.allow_project_config = enabled;
        self
    }

    /// Nível 4: Define a configuração do projeto via string TOML e a flag de habilitação.
    pub fn with_project_toml(self, toml_str: &str, enabled: bool) -> Result<Self, ConfigError> {
        let partial = PartialConfig::from_toml_with_origin_and_compat(
            toml_str,
            "projeto",
            self.allow_unknown_keys,
        )?;
        Ok(self.with_project_config(partial, enabled))
    }

    /// Nível 5: Define a configuração vinda de um arquivo customizado (`--config`).
    pub fn with_custom_file_config(mut self, config: PartialConfig) -> Self {
        self.custom_file_config = Some(config);
        self
    }

    /// Nível 5: Define a configuração do arquivo customizado via string TOML.
    pub fn with_custom_file_toml(self, toml_str: &str) -> Result<Self, ConfigError> {
        let partial = PartialConfig::from_toml_with_origin_and_compat(
            toml_str,
            "custom_file",
            self.allow_unknown_keys,
        )?;
        Ok(self.with_custom_file_config(partial))
    }

    /// Nível 6: Define a configuração de variáveis de ambiente via `PartialConfig`.
    pub fn with_env_config(mut self, config: PartialConfig) -> Self {
        self.env_config = Some(config);
        self
    }

    /// Nível 6: Constrói a configuração a partir de um iterador de variáveis de ambiente.
    pub fn with_env_vars<I, K, V>(self, vars: I) -> Result<Self, ConfigError>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: AsRef<str>,
    {
        let partial = PartialConfig::try_from_env_iter(vars)?;
        Ok(self.with_env_config(partial))
    }

    /// Nível 7: Define a configuração vinda dos overrides da CLI.
    pub fn with_cli_config(mut self, config: PartialConfig) -> Self {
        self.cli_config = Some(config);
        self
    }

    /// Nível 8: Define a configuração vinda das opções da requisição/API.
    pub fn with_request_config(mut self, config: PartialConfig) -> Self {
        self.request_config = Some(config);
        self
    }

    /// Carrega configuração do sistema a partir de um arquivo em disco se ele existir.
    pub fn with_system_file<P: AsRef<Path>>(self, path: P) -> Result<Self, ConfigError> {
        let path = path.as_ref();
        if path.exists() {
            let content = std::fs::read_to_string(path).map_err(|e| {
                ConfigError::toml_error("sistema", format!("Erro ao ler '{path:?}': {e}"))
            })?;
            self.with_system_toml(&content)
        } else {
            Ok(self)
        }
    }

    /// Carrega configuração do usuário a partir de um arquivo em disco se ele existir.
    pub fn with_user_file<P: AsRef<Path>>(self, path: P) -> Result<Self, ConfigError> {
        let path = path.as_ref();
        if path.exists() {
            let content = std::fs::read_to_string(path).map_err(|e| {
                ConfigError::toml_error("usuário", format!("Erro ao ler '{path:?}': {e}"))
            })?;
            self.with_user_toml(&content)
        } else {
            Ok(self)
        }
    }

    /// Carrega configuração do projeto a partir de um arquivo em disco se a flag `enabled` for true e o arquivo existir.
    pub fn with_project_file<P: AsRef<Path>>(
        self,
        path: P,
        enabled: bool,
    ) -> Result<Self, ConfigError> {
        if !enabled {
            return Ok(self);
        }
        let path = path.as_ref();
        if path.exists() {
            let content = std::fs::read_to_string(path).map_err(|e| {
                ConfigError::toml_error("projeto", format!("Erro ao ler '{path:?}': {e}"))
            })?;
            self.with_project_toml(&content, true)
        } else {
            Ok(self)
        }
    }

    /// Carrega arquivo customizado indicado por `--config`. Retorna erro se o arquivo for especificado mas não existir.
    pub fn with_custom_file<P: AsRef<Path>>(self, path: P) -> Result<Self, ConfigError> {
        let path = path.as_ref();
        let content = std::fs::read_to_string(path).map_err(|e| {
            ConfigError::toml_error("custom_file", format!("Erro ao ler '{path:?}': {e}"))
        })?;
        self.with_custom_file_toml(&content)
    }

    /// Tenta descobrir e carregar automaticamente as configurações do sistema, usuário e projeto a partir dos caminhos especificados por `PlatformPaths`.
    pub fn with_discovered_platform_configs(
        self,
        paths: &PlatformPaths,
        allow_project_config: bool,
    ) -> Result<Self, ConfigError> {
        self.with_system_file(&paths.system_config_path)?
            .with_user_file(&paths.user_config_path)?
            .with_project_file(&paths.project_config_path, allow_project_config)
    }

    /// Consolida todos os níveis configurados respeitando estritamente a ordem de precedência (1 a 8) e valida o resultado final.
    pub fn load(&self) -> Result<Config, ConfigError> {
        let mut config = Config::default();
        let mut origins = FieldOrigins::default();

        // Nível 2: Config do sistema
        if let Some(ref sys) = self.system_config {
            sys.apply_to_with_origin(&mut config, &mut origins, "sistema");
        }

        // Nível 3: Config do usuário
        if let Some(ref usr) = self.user_config {
            usr.apply_to_with_origin(&mut config, &mut origins, "usuário");
        }

        // Nível 4: Config do projeto/portable (quando explicitamente habilitada)
        if self.allow_project_config {
            if let Some(ref prj) = self.project_config {
                prj.apply_to_with_origin(&mut config, &mut origins, "projeto");
            }
        }

        // Nível 5: Arquivo indicado por --config
        if let Some(ref custom) = self.custom_file_config {
            custom.apply_to_with_origin(&mut config, &mut origins, "custom_file");
        }

        // Nível 6: Variáveis de ambiente
        if let Some(ref env) = self.env_config {
            env.apply_to_with_origin(&mut config, &mut origins, "env");
        }

        // Nível 7: CLI
        if let Some(ref cli) = self.cli_config {
            cli.apply_to_with_origin(&mut config, &mut origins, "cli");
        }

        // Nível 8: Opções da requisição/API
        if let Some(ref req) = self.request_config {
            req.apply_to_with_origin(&mut config, &mut origins, "request");
        }

        config.validate_with_origins(&origins)?;

        Ok(config)
    }
}

/// Resultado ou plano de uma operação de migração de configuração.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationResult {
    /// Indica se a configuração foi (ou seria, no caso de dry-run) efetivamente migrada.
    pub migrated: bool,
    /// Versão original do schema antes da migração.
    pub from_version: u32,
    /// Versão de destino do schema após a migração.
    pub to_version: u32,
    /// Caminho do arquivo de backup criado (None em dry-run ou se não foi necessário migrar).
    pub backup_path: Option<PathBuf>,
    /// Diff textual mostrando as alterações entre a versão original e a migrada.
    pub diff: String,
    /// Conteúdo TOML migrado (resultado final).
    pub migrated_toml: String,
}

/// Gerenciador e executor de migrações de schema de configuração TOML do Savor.
#[derive(Debug, Clone, Default)]
pub struct ConfigMigrator;

impl ConfigMigrator {
    /// Cria uma nova instância do `ConfigMigrator`.
    pub fn new() -> Self {
        Self
    }

    /// Executa um teste de migração (dry-run) a partir de uma string TOML sem alterar arquivos no disco.
    pub fn dry_run(&self, toml_str: &str, origin: &str) -> Result<MigrationResult, ConfigError> {
        let from_version = Self::detect_version(toml_str, origin)?;

        if from_version == CURRENT_CONFIG_VERSION {
            return Ok(MigrationResult {
                migrated: false,
                from_version,
                to_version: CURRENT_CONFIG_VERSION,
                backup_path: None,
                diff: String::new(),
                migrated_toml: toml_str.to_string(),
            });
        }

        if from_version > CURRENT_CONFIG_VERSION {
            return Err(ConfigError::unsupported_version(origin, from_version));
        }

        let migrated_toml = Self::perform_migration(toml_str, from_version, origin)?;

        // Garantir que o resultado migrado é um TOML válido e deserializável como Config v1
        let _ = Config::from_toml_with_origin_and_compat(&migrated_toml, origin, false)?;

        let diff = Self::generate_diff(toml_str, &migrated_toml);

        Ok(MigrationResult {
            migrated: true,
            from_version,
            to_version: CURRENT_CONFIG_VERSION,
            backup_path: None,
            diff,
            migrated_toml,
        })
    }

    /// Executa a migração em um arquivo no disco com suporte a backup e flag dry_run.
    pub fn migrate_file(
        &self,
        file_path: &Path,
        backup_dir: Option<&Path>,
        dry_run: bool,
    ) -> Result<MigrationResult, ConfigError> {
        let origin = file_path.to_string_lossy().to_string();
        let content = std::fs::read_to_string(file_path).map_err(|e| {
            ConfigError::migration_error(&origin, format!("Erro ao ler arquivo para migração: {e}"))
        })?;

        let mut result = self.dry_run(&content, &origin)?;

        if !result.migrated || dry_run {
            return Ok(result);
        }

        let backup_path = Self::create_backup(file_path, backup_dir)?;

        std::fs::write(file_path, &result.migrated_toml).map_err(|e| {
            ConfigError::migration_error(&origin, format!("Erro ao escrever arquivo migrado: {e}"))
        })?;

        result.backup_path = Some(backup_path);
        Ok(result)
    }

    /// Detecta a versão da configuração a partir da string TOML. Se ausente, assume 0.
    pub fn detect_version(toml_str: &str, origin: &str) -> Result<u32, ConfigError> {
        let value: toml::Value =
            toml::from_str(toml_str).map_err(|e| ConfigError::toml_error(origin, e.to_string()))?;

        if let Some(table) = value.as_table() {
            if let Some(ver_val) = table.get("config_version") {
                if let Some(v) = ver_val.as_integer() {
                    if v < 0 {
                        return Err(ConfigError::migration_error(
                            origin,
                            "config_version não pode ser um inteiro negativo",
                        ));
                    }
                    return Ok(v as u32);
                } else {
                    return Err(ConfigError::validation_error(
                        origin,
                        "config_version",
                        "config_version deve ser um número inteiro",
                    ));
                }
            }
        }

        Ok(0)
    }

    /// Executa as etapas sequenciais de migração entre versões.
    fn perform_migration(
        toml_str: &str,
        mut current_ver: u32,
        origin: &str,
    ) -> Result<String, ConfigError> {
        let mut value: toml::Value =
            toml::from_str(toml_str).map_err(|e| ConfigError::toml_error(origin, e.to_string()))?;

        while current_ver < CURRENT_CONFIG_VERSION {
            match current_ver {
                0 => {
                    value = Self::migrate_v0_to_v1(value, origin)?;
                    current_ver = 1;
                }
                _ => break,
            }
        }

        toml::to_string_pretty(&value).map_err(|e| {
            ConfigError::toml_error(origin, format!("Erro ao serializar TOML migrado: {e}"))
        })
    }

    /// Transforma uma estrutura TOML v0 (sem versão ou com nomes legados de chave) para o schema v1.
    fn migrate_v0_to_v1(mut val: toml::Value, origin: &str) -> Result<toml::Value, ConfigError> {
        let table = val.as_table_mut().ok_or_else(|| {
            ConfigError::migration_error(origin, "A raiz da configuração TOML deve ser uma tabela")
        })?;

        // Inserir config_version = 1
        table.insert("config_version".to_string(), toml::Value::Integer(1));

        // Mapear chaves legadas na seção [download] se existirem
        if let Some(dl_val) = table.get_mut("download") {
            if let Some(dl_table) = dl_val.as_table_mut() {
                if let Some(threads) = dl_table.remove("threads") {
                    if !dl_table.contains_key("concurrency") {
                        dl_table.insert("concurrency".to_string(), threads);
                    }
                }
                if let Some(max_retries) = dl_table.remove("max_retries") {
                    if !dl_table.contains_key("retries") {
                        dl_table.insert("retries".to_string(), max_retries);
                    }
                }
            }
        }

        Ok(val)
    }

    /// Cria uma cópia de backup do arquivo original no diretório de destino ou no próprio diretório do arquivo.
    fn create_backup(file_path: &Path, backup_dir: Option<&Path>) -> Result<PathBuf, ConfigError> {
        let file_name = file_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "config.toml".to_string());

        let backup_name = format!("{file_name}.bak");

        let target_backup_path = match backup_dir {
            Some(dir) => {
                std::fs::create_dir_all(dir).map_err(|e| {
                    ConfigError::migration_error(
                        file_path.to_string_lossy(),
                        format!("Erro ao criar diretório de backup '{dir:?}': {e}"),
                    )
                })?;
                dir.join(backup_name)
            }
            None => {
                let parent = file_path.parent().unwrap_or_else(|| Path::new(""));
                parent.join(backup_name)
            }
        };

        std::fs::copy(file_path, &target_backup_path).map_err(|e| {
            ConfigError::migration_error(
                file_path.to_string_lossy(),
                format!("Erro ao copiar arquivo para backup em '{target_backup_path:?}': {e}"),
            )
        })?;

        Ok(target_backup_path)
    }

    /// Gera um diff textual simples mostrando adições e remoções de linhas entre o TOML original e o TOML migrado.
    pub fn generate_diff(original: &str, migrated: &str) -> String {
        let orig_lines: Vec<&str> = original.lines().collect();
        let mig_lines: Vec<&str> = migrated.lines().collect();

        let mut diff = String::new();
        diff.push_str("--- original\n+++ migrado\n");

        for line in &orig_lines {
            if !mig_lines.contains(line) {
                diff.push_str(&format!("- {line}\n"));
            }
        }

        for line in &mig_lines {
            if !orig_lines.contains(line) {
                diff.push_str(&format!("+ {line}\n"));
            }
        }

        diff
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config_valid() -> Result<(), ConfigError> {
        let config = Config::default();
        assert_eq!(config.config_version, CURRENT_CONFIG_VERSION);
        config.validate()?;
        Ok(())
    }

    #[test]
    fn test_toml_roundtrip() -> Result<(), ConfigError> {
        let config = Config::default();
        let toml_str = config.to_toml()?;
        let parsed = Config::from_toml(&toml_str)?;
        assert_eq!(config, parsed);
        Ok(())
    }

    #[test]
    fn test_parse_spec_example_toml() -> Result<(), ConfigError> {
        let spec_toml = r#"
config_version = 1

[download]
concurrency = 4
fragment_concurrency = 4
retries = 8
rate_limit = "0"

[paths]
base = "~/Downloads/Savor"
template = "{platform}/{creator}/{date}-{title}-{id}.{ext}"

[network]
timeout_seconds = 30
proxy = ""

[media]
backend = "ffmpeg"

[storage]
url = "sqlite://~/.local/share/savor/savor.db"
"#;

        let config = Config::from_toml(spec_toml)?;
        assert_eq!(config.download.concurrency, 4);
        assert_eq!(config.download.retries, 8);
        assert_eq!(config.media.backend, "ffmpeg");
        Ok(())
    }

    #[test]
    fn test_validation_fails_on_zero_concurrency() {
        let mut config = Config::default();
        config.download.concurrency = 0;
        let err = config.validate();
        assert!(
            matches!(err, Err(ConfigError::ValidationError { ref key, .. }) if key == "download.concurrency")
        );
    }

    #[test]
    fn test_validation_fails_on_invalid_version() {
        let config = Config {
            config_version: 99,
            ..Default::default()
        };
        let err = config.validate();
        assert_eq!(
            err,
            Err(ConfigError::UnsupportedVersion {
                origin: "defaults".to_string(),
                version: 99
            })
        );
    }

    #[test]
    fn test_validation_fails_on_secret_in_proxy_redacted() {
        let mut config = Config::default();
        config.network.proxy = "http://user:password=123@proxy.com".to_string();
        let err = config.validate();
        assert!(
            matches!(err, Err(ConfigError::ValidationError { ref key, ref message, .. }) if key == "network.proxy" && message.contains("[REDIGIDO]") && !message.contains("123"))
        );
    }

    #[test]
    fn test_unknown_key_rejection_by_default() {
        let invalid_toml = r#"
[download]
concurrency = 4
unknown_field = 123
"#;
        let err = Config::from_toml(invalid_toml);
        assert_eq!(
            err,
            Err(ConfigError::UnknownKey {
                origin: "toml".to_string(),
                key: "download.unknown_field".to_string(),
            })
        );
    }

    #[test]
    fn test_compatibility_mode_allows_unknown_keys() -> Result<(), ConfigError> {
        let invalid_toml = r#"
[download]
concurrency = 4
unknown_field = 123
"#;
        let config = Config::from_toml_with_origin_and_compat(invalid_toml, "compat_test", true)?;
        assert_eq!(config.download.concurrency, 4);
        Ok(())
    }

    #[test]
    fn test_platform_paths_linux() {
        let env_map = |key: &str| match key {
            "HOME" => Some("/home/testuser".to_string()),
            "XDG_CONFIG_HOME" => Some("/home/testuser/.config_custom".to_string()),
            "XDG_DATA_HOME" => Some("/home/testuser/.data_custom".to_string()),
            _ => None,
        };

        let paths = PlatformPaths::for_target(TargetOs::Linux, env_map);
        assert_eq!(paths.target_os, TargetOs::Linux);
        assert_eq!(
            paths.system_config_path,
            PathBuf::from("/etc/savor/config.toml")
        );
        assert_eq!(
            paths.user_config_path,
            PathBuf::from("/home/testuser/.config_custom/savor/config.toml")
        );
        assert_eq!(
            paths.user_data_dir,
            PathBuf::from("/home/testuser/.data_custom/savor")
        );
        assert_eq!(
            paths.default_storage_url(),
            "sqlite:///home/testuser/.data_custom/savor/savor.db"
        );
    }

    #[test]
    fn test_platform_paths_windows() {
        let env_map = |key: &str| match key {
            "USERPROFILE" => Some(r"C:\Users\TestUser".to_string()),
            "ProgramData" => Some(r"C:\ProgramData".to_string()),
            "APPDATA" => Some(r"C:\Users\TestUser\AppData\Roaming".to_string()),
            "LOCALAPPDATA" => Some(r"C:\Users\TestUser\AppData\Local".to_string()),
            _ => None,
        };

        let paths = PlatformPaths::for_target(TargetOs::Windows, env_map);
        assert_eq!(paths.target_os, TargetOs::Windows);
        assert_eq!(
            paths.system_config_path,
            PathBuf::from(r"C:\ProgramData")
                .join("Savor")
                .join("config.toml")
        );
        assert_eq!(
            paths.user_config_path,
            PathBuf::from(r"C:\Users\TestUser\AppData\Roaming")
                .join("Savor")
                .join("config.toml")
        );
        assert_eq!(
            paths.user_data_dir,
            PathBuf::from(r"C:\Users\TestUser\AppData\Local").join("Savor")
        );
        assert_eq!(
            paths.default_storage_url(),
            "sqlite://C:/Users/TestUser/AppData/Local/Savor/savor.db"
        );
    }

    #[test]
    fn test_platform_paths_macos() {
        let env_map = |key: &str| match key {
            "HOME" => Some("/Users/macuser".to_string()),
            _ => None,
        };

        let paths = PlatformPaths::for_target(TargetOs::MacOs, env_map);
        assert_eq!(paths.target_os, TargetOs::MacOs);
        assert_eq!(
            paths.system_config_path,
            PathBuf::from("/Library/Application Support/Savor/config.toml")
        );
        assert_eq!(
            paths.user_config_path,
            PathBuf::from("/Users/macuser/Library/Application Support/Savor/config.toml")
        );
        assert_eq!(
            paths.user_data_dir,
            PathBuf::from("/Users/macuser/Library/Application Support/Savor")
        );
        assert_eq!(
            paths.default_storage_url(),
            "sqlite:///Users/macuser/Library/Application Support/Savor/savor.db"
        );
    }
}
