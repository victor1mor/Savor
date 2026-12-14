//! Testes End-to-End (E2E) para validação do target macOS Apple Silicon (aarch64-apple-darwin).
//!
//! Cobertura:
//! - Validação de execução na arquitetura Apple Silicon (ARM64)
//! - Autocompletion Zsh padrão do macOS
//! - Estrutura de diretórios de usuário e diagnósticos Doctor

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn test_e2e_macos_aarch64_cli_help_and_version() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Savor CLI"));

    let mut cmd_ver = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd_ver
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("savor"));
}

#[test]
fn test_e2e_macos_aarch64_zsh_completion() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.arg("completion")
        .arg("zsh")
        .assert()
        .success()
        .stdout(predicate::str::contains("savor"));
}

#[test]
fn test_e2e_macos_aarch64_doctor_json() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.env("SAVOR_STORAGE_URL", "sqlite::memory:")
        .arg("doctor")
        .arg("--json")
        .assert()
        .stdout(predicate::str::contains("\"db_health\""))
        .stdout(predicate::str::contains("\"savor_version\""));
}
