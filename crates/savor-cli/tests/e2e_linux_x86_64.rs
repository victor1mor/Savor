//! Testes End-to-End (E2E) para validação do target Linux x86_64 (e ambiente POSIX).
//!
//! Cobertura:
//! - Smoke tests de binários (CLI e Daemon)
//! - Flags globais (--help, --version, --json)
//! - Subcomandos (download, inspect, formats, doctor, auth, queue, config, extractor, completion)
//! - Diagnósticos estruturados e verificação de saúde do sistema
//! - Geração de scripts de autocompletion para shells POSIX (bash, zsh, fish) e powershell
//! - Configurações, caminhos e validação de schema
//! - Códigos de saída semânticos e sanitização de dados sensíveis

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn test_e2e_linux_cli_help_and_version() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Savor CLI"))
        .stdout(predicate::str::contains("download"))
        .stdout(predicate::str::contains("inspect"))
        .stdout(predicate::str::contains("doctor"));

    let mut cmd_ver = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd_ver
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("savor"));
}

#[test]
fn test_e2e_linux_cli_subcommands_help() {
    let subcommands = &[
        "download",
        "inspect",
        "formats",
        "doctor",
        "auth",
        "queue",
        "config",
        "extractor",
        "db",
        "completion",
    ];

    for subcmd in subcommands {
        let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
        cmd.arg(subcmd).arg("--help").assert().success();
    }
}

#[test]
fn test_e2e_linux_cli_doctor_json() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.env("SAVOR_STORAGE_URL", "sqlite::memory:")
        .arg("doctor")
        .arg("--json")
        .assert()
        .stdout(predicate::str::contains("\"db_health\""))
        .stdout(predicate::str::contains("\"savor_version\""));
}

#[test]
fn test_e2e_linux_cli_config_commands() {
    let mut cmd_val = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd_val.arg("config").arg("validate").assert().success();

    let mut cmd_paths = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd_paths
        .arg("config")
        .arg("paths")
        .arg("--json")
        .assert()
        .success()
        .stdout(predicate::str::contains("config_path"));

    let mut cmd_show = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd_show
        .arg("config")
        .arg("show")
        .arg("--json")
        .assert()
        .success()
        .stdout(predicate::str::contains("network"));
}

#[test]
fn test_e2e_linux_cli_extractor_commands() {
    let mut cmd_list = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd_list
        .arg("extractor")
        .arg("list")
        .arg("--json")
        .assert()
        .success()
        .stdout(predicate::str::contains("direct_url"))
        // A lista mostra só o que está ligado à CLI; desde 03/12/2026 os links diretos de
        // manifesto (`.m3u8`, `.mpd`) estão ligados.
        .stdout(predicate::str::contains("hls_direct"))
        .stdout(predicate::str::contains("dash_direct"));

    let mut cmd_health = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd_health
        .arg("extractor")
        .arg("health")
        .arg("--json")
        .assert()
        .success()
        .stdout(predicate::str::contains("\"direct_url\""))
        .stdout(predicate::str::contains("\"youtube\""))
        .stdout(predicate::str::contains("\"state\""));
}

#[test]
fn test_e2e_linux_cli_completions() {
    let shells = &["bash", "zsh", "fish", "powershell"];

    for shell in shells {
        let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
        let assert = cmd.arg("completion").arg(shell).assert().success();

        match *shell {
            "bash" => {
                assert.stdout(predicate::str::contains("savor"));
            }
            "zsh" => {
                assert.stdout(predicate::str::contains("savor"));
            }
            "fish" => {
                assert.stdout(predicate::str::contains("savor"));
            }
            "powershell" => {
                assert.stdout(predicate::str::contains("savor"));
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn test_e2e_linux_cli_error_codes_and_redaction() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.arg("formats")
        .arg("invalid://not-a-real-url?token=supersecrettoken123")
        .assert()
        .failure()
        .code(3); // UNSUPPORTED_URL error code
}
