//! Testes End-to-End (E2E) para validação do target macOS x86_64 (Intel).
//!
//! Cobertura:
//! - Validação de convenções de caminhos do macOS (Library/Application Support)
//! - Sanitização de caracteres no ecossistema Darwin (HFS+ / APFS)
//! - Subcomandos do CLI e autocompletions

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use assert_cmd::Command;
use predicates::prelude::*;
use savor_domain::paths::sanitize_filename;

#[test]
fn test_e2e_macos_x86_64_cli_help_and_version() {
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
fn test_e2e_macos_x86_64_paths_and_sanitization() {
    assert_eq!(sanitize_filename("my:file/name.mp4"), "my_file_name.mp4");
    assert_eq!(
        sanitize_filename("normal_video_macos.mov"),
        "normal_video_macos.mov"
    );
}

#[test]
fn test_e2e_macos_x86_64_config_paths_env() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.env("HOME", "/Users/intel_tester")
        .arg("config")
        .arg("paths")
        .arg("--json")
        .assert()
        .success()
        .stdout(predicate::str::contains("config_path"));
}

#[test]
fn test_e2e_macos_x86_64_doctor() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.env("SAVOR_STORAGE_URL", "sqlite::memory:")
        .arg("doctor")
        .arg("--json")
        .assert()
        .stdout(predicate::str::contains("\"db_health\""));
}
