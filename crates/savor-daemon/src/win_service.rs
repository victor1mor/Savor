#![deny(unsafe_code)]

//! Integração com o Windows Service Manager (SCM).
//!
//! Referência: `29_COMPATIBILIDADE_PLATAFORMAS.md`.
//! - `install`: registra o serviço via API do SCM (windows-service 0.8).
//! - `run_service`: executa `run_daemon` no contexto do service dispatcher.

use std::ffi::OsString;
use std::path::PathBuf;

use windows_service::service::{
    ServiceAccess, ServiceErrorControl, ServiceInfo, ServiceStartType, ServiceState, ServiceStatus,
    ServiceType,
};
use windows_service::service_control_handler::ServiceControlHandlerResult;
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_control_handler, service_dispatcher};

use crate::{run_daemon, DaemonOptions};

/// Nome (label) do serviço Windows.
pub const SERVICE_NAME: &str = "savor-daemon";

/// Erros da integração de serviço Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WinServiceError {
    /// Falha ao registrar o serviço.
    Install(String),
    /// Falha ao iniciar o dispatcher.
    Dispatcher(String),
    /// Falha no ciclo de vida do serviço.
    Run(String),
}

impl std::fmt::Display for WinServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Install(m) => write!(f, "registrar serviço: {m}"),
            Self::Dispatcher(m) => write!(f, "dispatcher: {m}"),
            Self::Run(m) => write!(f, "execução do serviço: {m}"),
        }
    }
}

impl std::error::Error for WinServiceError {}

/// Instala o daemon como serviço do Windows (SCM).
pub fn install(exe_path: Option<PathBuf>) -> Result<(), WinServiceError> {
    let exe = match exe_path {
        Some(p) => p,
        None => std::env::current_exe()
            .map_err(|e| WinServiceError::Install(format!("caminho do exe: {e}")))?,
    };

    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .map_err(|e| WinServiceError::Install(format!("open manager: {e}")))?;

    let info = ServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from("Savor download daemon"),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::OnDemand,
        error_control: ServiceErrorControl::Normal,
        executable_path: exe,
        launch_arguments: vec![],
        dependencies: vec![],
        account_name: None,
        account_password: None,
    };

    let _service = manager
        .create_service(&info, ServiceAccess::QUERY_STATUS)
        .map_err(|e| WinServiceError::Install(format!("create: {e}")))?;

    Ok(())
}

/// Desinstala o serviço do Windows.
pub fn uninstall() -> Result<(), WinServiceError> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|e| WinServiceError::Install(format!("open manager: {e}")))?;
    let service = manager
        .open_service(SERVICE_NAME, ServiceAccess::DELETE)
        .map_err(|e| WinServiceError::Install(format!("open service: {e}")))?;
    service
        .delete()
        .map_err(|e| WinServiceError::Install(format!("delete: {e}")))
}

// Gera o boilerplate FFI registrado no dispatcher do SCM.
define_windows_service!(ffi_service_main, service_main);

/// Entry point chamado pelo dispatcher quando o serviço é acionado.
fn service_main(arguments: Vec<OsString>) {
    if let Err(e) = run_service(arguments) {
        tracing::error!("falha no serviço: {e}");
        std::process::exit(1);
    }
}

/// Executa `run_daemon` mantendo o status `RUNNING` e tratando `Stop`.
fn run_service(arguments: Vec<OsString>) -> Result<(), WinServiceError> {
    let mut opts = DaemonOptions::default();
    parse_service_args(arguments, &mut opts);

    let event_handler = move |control_event| -> ServiceControlHandlerResult {
        match control_event {
            windows_service::service::ServiceControl::Stop => {
                // Confirma a parada; o daemon encerra por sinal externo.
                ServiceControlHandlerResult::NoError
            }
            windows_service::service::ServiceControl::Interrogate => {
                ServiceControlHandlerResult::NoError
            }
            _ => ServiceControlHandlerResult::NotImplemented,
        }
    };

    let status_handle = service_control_handler::register(SERVICE_NAME, event_handler)
        .map_err(|e| WinServiceError::Run(format!("register handler: {e}")))?;

    status_handle
        .set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: ServiceState::Running,
            controls_accepted: windows_service::service::ServiceControlAccept::STOP,
            exit_code: windows_service::service::ServiceExitCode::NO_ERROR,
            checkpoint: 0,
            wait_hint: std::time::Duration::from_secs(0),
            process_id: None,
        })
        .map_err(|e| WinServiceError::Run(format!("set status RUNNING: {e}")))?;

    run_daemon(opts).map_err(|e| WinServiceError::Run(format!("run daemon: {e}")))
}

/// Ordena os argumentos do serviço nos campos de opções.
fn parse_service_args(args: Vec<OsString>, opts: &mut DaemonOptions) {
    let mut iter = args.into_iter();
    while let Some(a) = iter.next() {
        let s = a.to_string_lossy().into_owned();
        match s.as_str() {
            "--bind" => opts.bind_override = iter.next().map(|v| v.to_string_lossy().into_owned()),
            "--port" => {
                if let Some(v) = iter.next() {
                    opts.port_override = v.to_string_lossy().parse::<u16>().ok();
                }
            }
            "--storage" => {
                opts.storage_override = iter.next().map(|v| v.to_string_lossy().into_owned());
            }
            _ => {}
        }
    }
}

/// Ponto de entrada do modo serviço (chamado pelo `main` quando `--service`).
pub fn run_as_windows_service() -> Result<(), WinServiceError> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main)
        .map_err(|e| WinServiceError::Dispatcher(format!("{e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_service_args_maps_options() {
        let mut opts = DaemonOptions::default();
        parse_service_args(
            vec![
                OsString::from("--bind"),
                OsString::from("0.0.0.0"),
                OsString::from("--port"),
                OsString::from("7301"),
                OsString::from("--storage"),
                OsString::from("sqlite:///C:/savor/savor.db"),
            ],
            &mut opts,
        );
        assert_eq!(opts.bind_override.as_deref(), Some("0.0.0.0"));
        assert_eq!(opts.port_override, Some(7301));
        assert_eq!(
            opts.storage_override.as_deref(),
            Some("sqlite:///C:/savor/savor.db")
        );
    }
}
