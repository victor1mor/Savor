use savor_config::Config;
use savor_domain::errors::{SavorError, SavorResult};
use savor_storage::sqlite::SqliteStorage;
use std::sync::Arc;

use crate::client::Savor;

/// Builder para a instância principal do Savor.
pub struct SavorBuilder {
    config: Option<Config>,
    storage_url: Option<String>,
    workers: bool,
}

impl Default for SavorBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl SavorBuilder {
    /// Cria um novo builder vazio.
    pub fn new() -> Self {
        Self {
            config: None,
            storage_url: None,
            workers: true,
        }
    }

    /// Injeta a configuração principal. Se não fornecida, usa os padrões.
    pub fn config(mut self, config: Config) -> Self {
        self.config = Some(config);
        self
    }

    /// Sobrescreve a URL de storage (útil para injeção rápida de banco em memória `sqlite::memory:`).
    pub fn storage_url(mut self, url: impl Into<String>) -> Self {
        self.storage_url = Some(url.into());
        self
    }

    /// Open the queue without executing jobs (inspection/control clients).
    pub fn workers(mut self, enabled: bool) -> Self {
        self.workers = enabled;
        self
    }

    /// Inicializa a engine, conecta ao storage e sobe os workers.
    pub async fn build(self) -> SavorResult<Savor> {
        let mut config = self.config.unwrap_or_default();

        if let Some(url) = self.storage_url {
            config.storage.url = url;
        }

        config
            .validate()
            .map_err(|e| SavorError::input("INVALID_CONFIG", e.to_string()))?;

        // Conecta ao Storage
        let storage = if config.storage.url.starts_with("sqlite::memory:") {
            SqliteStorage::open_in_memory().map_err(|e| {
                SavorError::internal("Falha ao abrir SQLite em memória", e.to_string())
            })?
        } else {
            let path = config
                .storage
                .sqlite_path()
                .map_err(|e| SavorError::storage("STORAGE_PATH", e.to_string()))?;
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)
                    .map_err(|e| SavorError::storage("STORAGE_DIRECTORY", e.to_string()))?;
            }
            SqliteStorage::open(path)
                .map_err(|e| SavorError::internal("Falha ao abrir SQLite", e.to_string()))?
        };

        // Rodar migrações
        storage
            .run_migrations()
            .map_err(|e| SavorError::internal("Falha em migrações", e.to_string()))?;

        let storage_arc = Arc::new(storage);

        let processor = savor_core::DownloadProcessor::new(storage_arc.clone(), &config)?;
        let mut scheduler = savor_core::JobScheduler::new(
            storage_arc.clone(),
            Arc::new(processor),
            savor_core::WorkerConfig {
                num_workers: config.download.concurrency as usize,
                ..savor_core::WorkerConfig::default()
            },
        );
        if self.workers {
            scheduler.start();
        }

        Ok(Savor {
            config: Arc::new(config),
            storage: storage_arc,
            scheduler,
        })
    }
}
