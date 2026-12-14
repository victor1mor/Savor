#![deny(unsafe_code)]

//! Integração com supervisores de serviço: systemd (notify) e launchd (plist).
//!
//! Referência: `29_COMPATIBILIDADE_PLATAFORMAS.md`.
//! - Linux: o daemon usa `Type=notify` do systemd (sd_notify com `READY=1`).
//! - macOS: plist do launchd é gerado pelo CLI (`launchd plist`).

use std::io::Write;

/// Erros de integração com o supervisor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceError {
    /// NOTIFY_SOCKET não definida (não rodando sob systemd).
    NoNotifySocket,
    /// Falha de IO ao escrever no socket/arquivo.
    Io(String),
}

impl std::fmt::Display for ServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoNotifySocket => write!(f, "NOTIFY_SOCKET não definida (fora do systemd)"),
            Self::Io(m) => write!(f, "falha de IO: {m}"),
        }
    }
}

impl std::error::Error for ServiceError {}

/// Notifica o systemd que o serviço está pronto (`READY=1`).
///
/// No-op (Ok) quando `NOTIFY_SOCKET` não está definida — o serviço segue
/// rodando normalmente fora do systemd.
pub fn systemd_notify_ready() -> Result<(), ServiceError> {
    let Ok(socket_path) = std::env::var("NOTIFY_SOCKET") else {
        return Err(ServiceError::NoNotifySocket);
    };
    if socket_path.trim().is_empty() {
        return Err(ServiceError::NoNotifySocket);
    }
    send_datagram(socket_path, b"READY=1\n")
}

/// Envia uma datagrama para o socket do systemd (AF_UNIX datagram).
fn send_datagram(socket_path: String, payload: &[u8]) -> Result<(), ServiceError> {
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixDatagram;
        let socket =
            UnixDatagram::unbound().map_err(|e| ServiceError::Io(format!("unbound: {e}")))?;
        socket
            .connect(&socket_path)
            .map_err(|e| ServiceError::Io(format!("connect to {socket_path}: {e}")))?;
        socket
            .send(payload)
            .map_err(|e| ServiceError::Io(format!("send: {e}")))?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (socket_path, payload);
        Err(ServiceError::Io(
            "NOTIFY_SOCKET não é suportado fora do Unix".to_string(),
        ))
    }
}

/// Gera o plist do launchd (macOS) para o daemon.
///
/// Uso:
/// ```ignore
/// let plist = launchd_plist("/usr/local/bin/savor-daemon", "savor.daemon", 7290);
/// std::fs::write("/Library/LaunchDaemons/savor.daemon.plist", plist);
/// ```
pub fn launchd_plist(
    executable: &str,
    label: &str,
    bind: &str,
    port: u16,
    storage_url: &str,
) -> String {
    let label = escape_xml(label);
    let executable = escape_xml(executable);
    let bind = escape_xml(bind);
    let storage_url = escape_xml(storage_url);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{label}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{executable}</string>
        <string>--bind</string><string>{bind}</string>
        <string>--port</string><string>{port}</string>
        <string>--storage</string><string>{storage_url}</string>
    </array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><true/>
    <key>StandardErrorPath</key><string>/var/log/savor-daemon.err.log</string>
    <key>StandardOutPath</key><string>/var/log/savor-daemon.out.log</string>
</dict>
</plist>
"#
    )
}

/// Gera a unit do systemd (Linux) para o usuário ou sistema.
pub fn systemd_unit(exe_path: &str, run_user: &str) -> String {
    format!(
        r#"[Unit]
Description=Savor download daemon
After=network-online.target
Wants=network-online.target

[Service]
Type=notify
User={run_user}
ExecStart={exe_path}
Restart=on-failure
RestartSec=5
NotifyAccess=all
NoNewPrivileges=true
PrivateTmp=true

[Install]
WantedBy=multi-user.target
"#
    )
}

/// Escapa caracteres reservados do XML para o plist.
fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Escreve o arquivo `.pid` do processo (sancionado a serviços).
pub fn write_pid_file(path: &std::path::Path, pid: u32) -> Result<(), ServiceError> {
    let mut file = std::fs::File::create(path)
        .map_err(|e| ServiceError::Io(format!("criar {}: {e}", path.display())))?;
    file.write_all(format!("{pid}\n").as_bytes())
        .map_err(|e| ServiceError::Io(format!("gravar pid: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_launchd_plist_contains_label_and_args() {
        let plist = launchd_plist(
            "/usr/local/bin/savor-daemon",
            "com.savor.daemon",
            "127.0.0.1",
            7293,
            "sqlite:///var/lib/savor/savor.db",
        );
        assert!(plist.contains("<key>Label</key><string>com.savor.daemon</string>"));
        assert!(plist.contains("<string>--port</string><string>7293</string>"));
        assert!(plist.contains("sqlite:///var/lib/savor/savor.db"));
        assert!(plist.contains("<key>KeepAlive</key><true/>"));
    }

    #[test]
    fn test_launchd_plist_escapes_ampersands() {
        let plist = launchd_plist("/tmp/x", "lbl", "127.0.0.1", 1, "sqlite:///a&b.db");
        assert!(plist.contains("a&amp;b.db"));
    }

    #[test]
    fn test_systemd_unit_shape() {
        let unit = systemd_unit("/bin/savor-daemon", "savor");
        assert!(unit.contains("Type=notify"));
        assert!(unit.contains("ExecStart=/bin/savor-daemon"));
        assert!(unit.contains("User=savor"));
    }

    #[test]
    fn test_systemd_notify_without_socket_is_noop_error() {
        std::env::remove_var("NOTIFY_SOCKET");
        let res = systemd_notify_ready();
        assert_eq!(res, Err(ServiceError::NoNotifySocket));
    }

    #[test]
    fn test_write_pid_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("daemon.pid");
        write_pid_file(&path, 4242).expect("write pid");
        let content = std::fs::read_to_string(&path).expect("read pid");
        assert_eq!(content, "4242\n");
    }
}
