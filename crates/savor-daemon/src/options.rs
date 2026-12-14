#![deny(unsafe_code)]

//! Opções de inicialização do daemon.

use std::path::PathBuf;
use std::time::Duration;

use savor_config::{is_loopback_bind, Config, PlatformPaths};

use crate::core::DaemonError;

/// Porta padrão do daemon (7290).
pub const DEFAULT_PORT: u16 = 7290;

/// Opções resolvidas e usadas durante o ciclo de vida do processo.
#[derive(Debug, Clone, Default)]
pub struct DaemonOptions {
    /// Configuração efetiva (vinda do loader ou de defaults).
    pub config: Config,
    /// Endereço de bind (override da config, ex.: CLI).
    pub bind_override: Option<String>,
    /// Porta (override da CLI).
    pub port_override: Option<u16>,
    /// Caminho do banco (override da CLI, útil em testes).
    pub storage_override: Option<String>,
    /// Diretório de dados (lock/pid). Default: derivado do SO.
    pub data_dir: Option<PathBuf>,
    /// Fecha o daemon após esse tempo (modo teste/ferramenta).
    pub shutdown_after: Option<Duration>,
    /// Revisão de build exibida em /v1/version.
    pub revision: String,
}

/// Opções completamente resolvidas (bind final, porta e caminhos de lock/pid).
#[derive(Debug, Clone)]
pub struct ResolvedDaemon {
    pub config: Config,
    pub bind: String,
    pub port: u16,
    pub storage_url: String,
    pub data_dir: PathBuf,
    pub lock_path: PathBuf,
    pub pid_path: PathBuf,
    pub shutdown_after: Option<Duration>,
    pub revision: String,
    /// Bearer token exigido em toda rota (menos `/v1/health`), vindo de `daemon.token` ou `daemon.token_file`.
    pub token: Option<String>,
}

impl DaemonOptions {
    /// Resolve bind, porta, storage e caminhos de estado derivados.
    pub fn resolve(&self) -> Result<ResolvedDaemon, DaemonError> {
        let mut cfg = self.config.clone();

        if let Some(bind) = &self.bind_override {
            cfg.daemon.bind = bind.clone();
        }
        if let Some(port) = self.port_override {
            cfg.daemon.port = port;
        }
        if let Some(url) = &self.storage_override {
            cfg.storage.url = url.clone();
        }

        // O token vem do texto ou do arquivo; arquivo indicado e ilegivel ou vazio e erro, nunca "sem token".
        let token = if !cfg.daemon.token.trim().is_empty() {
            Some(cfg.daemon.token.trim().to_string())
        } else if !cfg.daemon.token_file.trim().is_empty() {
            let lido = std::fs::read_to_string(cfg.daemon.token_file.trim()).map_err(|e| {
                DaemonError::ConfigInsecure(format!("daemon.token_file ilegivel: {e}"))
            })?;
            let lido = lido.trim().to_string();
            if lido.is_empty() {
                return Err(DaemonError::ConfigInsecure(
                    "daemon.token_file vazio".into(),
                ));
            }
            Some(lido)
        } else {
            None
        };

        // Regra soberana: bind não-loopback exige token.
        if !is_loopback_bind(&cfg.daemon.bind) && token.is_none() {
            return Err(DaemonError::ConfigInsecure(
                "bind não-loopback exige token bearer (config: daemon.token ou token_file)".into(),
            ));
        }

        let bind = if cfg.daemon.bind.trim().is_empty() {
            "127.0.0.1".to_string()
        } else {
            cfg.daemon.bind.trim().to_string()
        };

        let port = if cfg.daemon.port == 0 {
            DEFAULT_PORT
        } else {
            cfg.daemon.port
        };

        let data_dir = match &self.data_dir {
            Some(dir) => dir.clone(),
            None => {
                let paths = PlatformPaths::for_current_os();
                if cfg.storage.url.starts_with("sqlite://") {
                    // Mesmo diretório do banco para lock/pid (instalação única por db).
                    let expanded = cfg
                        .storage
                        .sqlite_path()
                        .map_err(|e| DaemonError::Internal(format!("caminho do banco: {e}")))?;
                    if let Some(parent) = expanded.parent() {
                        if !parent.as_os_str().is_empty() {
                            parent.to_path_buf()
                        } else {
                            paths.user_data_dir.clone()
                        }
                    } else {
                        paths.user_data_dir.clone()
                    }
                } else {
                    paths.user_data_dir.clone()
                }
            }
        };

        let lock_path = data_dir.join("daemon.lock");
        let pid_path = data_dir.join("daemon.pid");

        let storage_url = cfg.storage.url.clone();
        Ok(ResolvedDaemon {
            config: cfg,
            bind,
            port,
            storage_url,
            data_dir,
            lock_path,
            pid_path,
            shutdown_after: self.shutdown_after,
            revision: self.revision.clone(),
            token,
        })
    }
}
