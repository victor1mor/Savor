//! Testes End-to-End (E2E) para validação do target Linux aarch64 (ARM64).
//!
//! Cobertura:
//! - Validação de execução de binários CLI em arquitetura ARM64 (Linux POSIX)
//! - Validação de variáveis de ambiente XDG específicas de Linux (.config, .local/share)
//! - Subcomandos do CLI (--help, --version, doctor, config paths, completions)
//! - Resolução de formato e tratamento de erros

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn test_e2e_linux_aarch64_cli_help_and_version() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Savor CLI"))
        .stdout(predicate::str::contains("download"))
        .stdout(predicate::str::contains("inspect"));

    let mut cmd_ver = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd_ver
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("savor"));
}

#[test]
fn test_e2e_linux_aarch64_doctor_json() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.env("SAVOR_STORAGE_URL", "sqlite::memory:")
        .arg("doctor")
        .arg("--json")
        .assert()
        .stdout(predicate::str::contains("\"db_health\""))
        .stdout(predicate::str::contains("\"savor_version\""));
}

#[test]
fn test_e2e_linux_aarch64_config_paths_env() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.env("HOME", "/tmp/savor-arm64-home")
        .env("XDG_CONFIG_HOME", "/tmp/savor-arm64-home/.config")
        .arg("config")
        .arg("paths")
        .arg("--json")
        .assert()
        .success()
        .stdout(predicate::str::contains("config_path"));
}

#[test]
fn test_e2e_linux_aarch64_completions() {
    let shells = &["bash", "zsh", "fish"];
    for shell in shells {
        let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
        cmd.arg("completion")
            .arg(shell)
            .assert()
            .success()
            .stdout(predicate::str::contains("savor"));
    }
}

#[test]
fn test_e2e_linux_aarch64_unsupported_url_error() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.arg("formats")
        .arg("unsupported-protocol://sample.video/manifest.mpd")
        .assert()
        .failure()
        .code(3); // UNSUPPORTED_URL
}
