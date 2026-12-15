//! O navegador usa uma sessão descartável. O plano só conhece o link compartilhado.
use std::{path::Path, process::Stdio, time::Duration};

use savor_domain::{
    errors::{SavorError, SavorResult},
    urls::CanonicalUrl,
};
use savor_extractors::OneDrivePublicoExtractor;
use tokio::{io::AsyncWriteExt, process::Command};

fn dependency() -> SavorError {
    SavorError::config(
        "ONEDRIVE_BROWSER_UNAVAILABLE",
        "O OneDrive precisa de Python 3.11+, Playwright e Edge, Chrome ou Chromium instalado pelo Playwright",
    )
}

fn unavailable() -> SavorError {
    SavorError::extract(
        "ONEDRIVE_UNAVAILABLE",
        "O OneDrive não ofereceu o arquivo público original",
    )
}

pub(super) async fn browser(
    url: &CanonicalUrl,
    output: Option<&Path>,
    config: &savor_config::Config,
) -> SavorResult<(String, u64)> {
    if !OneDrivePublicoExtractor::is_public_share(url) {
        return Err(SavorError::unsupported(
            "INVALID_ONEDRIVE_SHARE",
            "Link individual do OneDrive inválido",
        ));
    }
    // O navegador não herda as restrições de rede configuradas no cliente HTTP.
    let network = &config.network;
    if !network.ssrf_allowed_hosts.is_empty()
        || !network.ssrf_blocked_hosts.is_empty()
        || !network.ssrf_allowed_cidrs.is_empty()
        || !network.ssrf_blocked_cidrs.is_empty()
        || !network.proxy.is_empty()
    {
        return Err(SavorError::unsupported(
            "ONEDRIVE_BROWSER_NETWORK_POLICY",
            "O navegador do OneDrive não suporta as regras de rede personalizadas",
        ));
    }
    let input = serde_json::to_vec(&(url.as_str(), output)).map_err(|_| unavailable())?;
    let python = if cfg!(windows) {
        "python.exe"
    } else {
        "python3"
    };
    let mut child = Command::new(python)
        .args([
            "-E",
            "-P",
            "-B",
            "-X",
            "utf8",
            "-c",
            include_str!("onedrive.py"),
        ])
        .env_remove("PWDEBUG")
        .env_remove("DEBUG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| dependency())?;
    child
        .stdin
        .take()
        .ok_or_else(dependency)?
        .write_all(&input)
        .await
        .map_err(|_| dependency())?;
    let limit = if output.is_some() { 3600 } else { 90 };
    let result = tokio::time::timeout(Duration::from_secs(limit), child.wait_with_output())
        .await
        .map_err(|_| {
            SavorError::network(
                "ONEDRIVE_TIMEOUT",
                "Tempo esgotado no visualizador do OneDrive",
            )
        })?
        .map_err(|_| unavailable())?;
    decode(result.status.code(), &result.stdout)
}

fn decode(status: Option<i32>, stdout: &[u8]) -> SavorResult<(String, u64)> {
    match status {
        Some(0) => serde_json::from_slice(stdout).map_err(|_| unavailable()),
        Some(2 | 3 | 9009) => Err(dependency()),
        Some(4) => Err(SavorError::auth(
            "ONEDRIVE_LOGIN",
            "O OneDrive exige autorização",
        )),
        Some(7) => Err(SavorError::network(
            "ONEDRIVE_NETWORK",
            "O visualizador do OneDrive não respondeu",
        )),
        Some(8) => Err(SavorError::rate_limit(
            "ONEDRIVE_RATE_LIMITED",
            "Limite de solicitações do OneDrive (HTTP 429)",
        )),
        Some(9) => Err(SavorError::integrity(
            "ONEDRIVE_INCOMPLETE",
            "O tamanho do arquivo difere do original",
        )),
        _ => Err(unavailable()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onedrive_requires_explicit_metadata_and_explains_missing_tools() {
        let err = decode(Some(3), b"ignored output").unwrap_err();
        assert_eq!(err.code.as_str(), "ONEDRIVE_BROWSER_UNAVAILABLE");
        assert!(err.user_message.contains("Playwright"));
        assert!(!err.user_message.contains("ignored output"));
        assert!(decode(Some(0), b"<html>").is_err());
        assert_eq!(
            decode(Some(0), br#"["image/png",39685]"#).unwrap(),
            ("image/png".into(), 39685)
        );
    }

    #[tokio::test]
    async fn onedrive_never_ignores_custom_network_restrictions() {
        let mut config = savor_config::Config::default();
        config.network.ssrf_blocked_hosts.push("example.org".into());
        let url = CanonicalUrl::parse("https://1drv.ms/i/c/0000000000000000/amostra").unwrap();
        let err = browser(&url, None, &config).await.unwrap_err();
        assert_eq!(err.code.as_str(), "ONEDRIVE_BROWSER_NETWORK_POLICY");
    }
}
