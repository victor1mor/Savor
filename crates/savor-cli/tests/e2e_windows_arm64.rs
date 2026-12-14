//! Testes End-to-End (E2E) para validação do target Windows ARM64 (aarch64-pc-windows-msvc).
//!
//! Cobertura:
//! - Validação de compilação e execução em arquitetura Windows ARM64
//! - Resolução de caminhos do sistema (ProgramData, APPDATA, LOCALAPPDATA)
//! - Validação de subcomandos do CLI e integridade do subsistema de diagnósticos

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn test_e2e_windows_arm64_cli_basic() {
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
fn test_e2e_windows_arm64_env_and_paths() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.env("USERPROFILE", r"C:\Users\Arm64User")
        .env("APPDATA", r"C:\Users\Arm64User\AppData\Roaming")
        .env("LOCALAPPDATA", r"C:\Users\Arm64User\AppData\Local")
        .env("ProgramData", r"C:\ProgramData")
        .arg("config")
        .arg("paths")
        .arg("--json")
        .assert()
        .success()
        .stdout(predicate::str::contains("config_path"));
}

#[test]
fn test_e2e_windows_arm64_doctor_output() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.env("SAVOR_STORAGE_URL", "sqlite::memory:")
        .arg("doctor")
        .arg("--json")
        .assert()
        .stdout(predicate::str::contains("\"db_health\""))
        .stdout(predicate::str::contains("\"savor_version\""));
}
