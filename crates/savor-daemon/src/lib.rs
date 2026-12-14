#![deny(unsafe_code)]

//! Biblioteca do daemon do Savor: ciclo de vida, lock de instância e API HTTP v1.
//!
//! O `run_daemon` gerencia:
//! 1. resolução das opções (bind, port, storage, lock/pid paths);
//! 2. lock de single-instance (fd-lock) em `{data_dir}/daemon.lock`;
//! 3. abertura do banco com migrações e do barramento de eventos;
//! 4. servidor HTTP com shutdown gracioso (SIGTERM/CTRL_C/timer);
//! 5. parada limpa do poller de outbox.

use std::sync::Arc;

use tracing::info;

use crate::core::DaemonCore;
use crate::events::OutboxPoller;
use crate::lock::LockError;

pub mod core;
pub mod events;
pub mod http;
pub mod lock;
pub mod options;
pub mod service;

#[cfg(windows)]
pub mod win_service;

pub use crate::core::{ApiJobAction, DaemonError};
pub use crate::lock::InstanceLock;
pub use crate::options::{DaemonOptions, ResolvedDaemon};
pub use crate::service::{
    launchd_plist, systemd_notify_ready, systemd_unit, write_pid_file, ServiceError,
};

/// Erros de ciclo de vida do processo do daemon (pré-serve).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DaemonStartupError {
    /// Outra instância já está rodando com o mesmo lock.
    AlreadyRunning,
    /// Configuração insegura ou inválida.
    ConfigInsecure(String),
    /// Falhou ao escutar no endereço.
    Bind(String),
    /// Erro no lock de instância.
    Lock(LockError),
    /// Falha ao abrir storage/migrações.
    Storage(String),
}

impl std::fmt::Display for DaemonStartupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyRunning => write!(f, "outra instância do daemon já está em execução"),
            Self::ConfigInsecure(m) => write!(f, "configuração insegura: {m}"),
            Self::Bind(m) => write!(f, "falha no bind: {m}"),
            Self::Lock(e) => write!(f, "erro de lock: {e}"),
            Self::Storage(m) => write!(f, "falha no storage: {m}"),
        }
    }
}

impl std::error::Error for DaemonStartupError {}

impl From<LockError> for DaemonStartupError {
    fn from(e: LockError) -> Self {
        match e {
            LockError::AlreadyRunning => Self::AlreadyRunning,
            other => Self::Lock(other),
        }
    }
}

impl From<DaemonError> for DaemonStartupError {
    fn from(e: DaemonError) -> Self {
        match e {
            DaemonError::ConfigInsecure(m) => Self::ConfigInsecure(m),
            other => Self::Storage(other.message().to_string()),
        }
    }
}

/// Inicia todo o ciclo de vida do daemon: lock, DB, poller e servidor.
///
/// Bloqueia até o shutdown gracioso; em erro de inicialização retorna
/// `DaemonStartupError`. `shutdown_after` permite modo teste.
pub fn run_daemon(opts: DaemonOptions) -> Result<(), DaemonStartupError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| DaemonStartupError::Storage(format!("falha ao criar runtime: {e}")))?;

    let result = runtime.block_on(run_daemon_async(opts));
    runtime.shutdown_timeout(std::time::Duration::from_secs(5));
    result
}

/// Versão reutilizável e testável (usa um runtime fornecido pelo chamador).
pub async fn run_daemon_async(opts: DaemonOptions) -> Result<(), DaemonStartupError> {
    let mut opts = opts;
    if opts.revision.is_empty() {
        opts.revision = String::from(env!("CARGO_PKG_VERSION"));
    }
    let resolved = opts.resolve()?;
    resolved
        .config
        .validate()
        .map_err(|e| DaemonError::ConfigInsecure(e.to_string()))?;

    // Lock single-instance: um único dono do banco.
    let _lock = InstanceLock::acquire(&resolved.lock_path)?;

    // Abre banco + migrações e o barramento de eventos.
    let core = DaemonCore::open(resolved.clone()).await?;

    let router = http::build_router(core.clone());

    let addr = format!("{}:{}", resolved.bind, resolved.port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .map_err(|e| DaemonStartupError::Bind(format!("{addr}: {e}")))?;

    let processor = savor_core::DownloadProcessor::new(core.storage(), &resolved.config)
        .map_err(|e| DaemonError::ConfigInsecure(e.user_message))?;
    let mut scheduler = savor_core::JobScheduler::new(
        core.storage(),
        Arc::new(processor),
        savor_core::WorkerConfig {
            num_workers: resolved.config.download.concurrency as usize,
            ..savor_core::WorkerConfig::default()
        },
    );
    scheduler.start();

    let poller = Arc::new(OutboxPoller::new(core.storage(), core.bus.clone(), 100));
    let (stop_tx, stop_rx) = tokio::sync::broadcast::channel::<()>(1);
    let poller_task = tokio::spawn({
        let poller = poller.clone();
        let stop_rx = stop_rx.resubscribe();
        async move {
            poller.run(stop_rx).await;
        }
    });

    let shutdown_cfg = resolved.clone();
    let shutdown = shutdown_trigger(shutdown_cfg);

    // systemd: avisa prontidão quando NOTIFY_SOCKET estiver definida.
    match crate::service::systemd_notify_ready() {
        Ok(()) => info!("notificado systemd (READY)"),
        Err(crate::service::ServiceError::NoNotifySocket) => {}
        Err(e) => tracing::warn!("systemd notify falhou: {e}"),
    }

    info!("savor-daemon escutando em http://{addr}");

    let _ = axum::serve(listener, router)
        .with_graceful_shutdown(shutdown)
        .await;

    let _ = stop_tx.send(());
    scheduler.shutdown().await;
    let _ = poller_task.await;

    Ok(())
}

/// Sinal de parada: timer de `shutdown_after`, Ctrl+C ou SIGTERM.
async fn shutdown_trigger(resolved: ResolvedDaemon) {
    let timeout = async {
        match &resolved.shutdown_after {
            Some(d) => tokio::time::sleep(*d).await,
            None => std::future::pending::<()>().await,
        }
    };

    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term => {}
        _ = timeout => {}
    }
}

/// Assinatura do shutdown usada pelo CLI para sinais comuns (mantém compat).
pub fn exit_code_for(e: &DaemonStartupError) -> i32 {
    match e {
        DaemonStartupError::AlreadyRunning => 1,
        DaemonStartupError::ConfigInsecure(_) => 2,
        DaemonStartupError::Bind(_) => 3,
        DaemonStartupError::Lock(_) => 1,
        DaemonStartupError::Storage(_) => 4,
    }
}
