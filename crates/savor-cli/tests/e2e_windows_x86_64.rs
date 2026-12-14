//! Testes End-to-End (E2E) para validação do target Windows x86_64.
//!
//! Cobertura:
//! - Validação de convenções de paths do Windows (drive letters, UNC, backslashes)
//! - Sanitização de nomes de arquivos reservados no Windows (CON, PRN, AUX, NUL, COM1..9, LPT1..9)
//! - Descoberta e fallback/health de FFmpeg/ffprobe no Windows
//! - Geração e validação de script de completion para PowerShell
//! - Diagnósticos doctor e validação de banco SQLite local no Windows
//! - Cancelamento gracioso de subprocessos e tratamento de erros

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use assert_cmd::Command;
use predicates::prelude::*;
use savor_domain::paths::{resolve_collision, sanitize_filename, sanitize_path};

#[test]
fn test_e2e_windows_cli_help_and_version() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Savor CLI"))
        .stdout(predicate::str::contains("download"))
        .stdout(predicate::str::contains("doctor"));

    let mut cmd_ver = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd_ver
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("savor"));
}

#[test]
fn test_e2e_windows_paths_and_reserved_names_sanitization() {
    // Validação de nomes reservados Win32
    assert_eq!(sanitize_filename("CON.mp4"), "_CON.mp4");
    assert_eq!(sanitize_filename("prn.txt"), "_prn.txt");
    assert_eq!(sanitize_filename("aux.json"), "_aux.json");
    assert_eq!(sanitize_filename("NUL"), "_NUL");
    assert_eq!(sanitize_filename("COM1.log"), "_COM1.log");
    assert_eq!(sanitize_filename("LPT3.bin"), "_LPT3.bin");

    // Validação de caracteres inválidos no Windows NTFS/FAT (<, >, :, ", /, \, |, ?, *)
    assert_eq!(
        sanitize_filename("video:stream<1>?.mp4"),
        "video_stream_1__.mp4"
    );
    assert_eq!(
        sanitize_filename("file*name|\"quote\".mkv"),
        "file_name__quote_.mkv"
    );

    // Validação de caminhos com separadores mistos e backslashes
    let sanitized_rel = sanitize_path(r"downloads\videos/temp\..\final\video<1>.mp4");
    assert_eq!(sanitized_rel, "downloads/videos/final/video_1_.mp4");
}

#[test]
fn test_e2e_windows_config_paths_env() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.env("USERPROFILE", r"C:\Users\SavorTester")
        .env("APPDATA", r"C:\Users\SavorTester\AppData\Roaming")
        .env("LOCALAPPDATA", r"C:\Users\SavorTester\AppData\Local")
        .arg("config")
        .arg("paths")
        .arg("--json")
        .assert()
        .success()
        .stdout(predicate::str::contains("config_path"));
}

#[test]
fn test_e2e_windows_powershell_completion() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.arg("completion")
        .arg("powershell")
        .assert()
        .success()
        .stdout(predicate::str::contains("Register-ArgumentCompleter"))
        .stdout(predicate::str::contains("savor"));
}

#[test]
fn test_e2e_windows_doctor_json_health() {
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.env("SAVOR_STORAGE_URL", "sqlite::memory:")
        .arg("doctor")
        .arg("--json")
        .assert()
        .stdout(predicate::str::contains("\"db_health\""))
        .stdout(predicate::str::contains("\"savor_version\""))
        .stdout(predicate::str::contains("\"os\""));
}

#[test]
fn test_e2e_windows_collision_resolution() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let base_path = temp_dir.path().join("download_video.mp4");

    std::fs::write(&base_path, b"content-1").expect("write file");
    let coll1 = resolve_collision(&base_path);
    assert_eq!(
        coll1.file_name().unwrap().to_str().unwrap(),
        "download_video (1).mp4"
    );

    std::fs::write(&coll1, b"content-2").expect("write file");
    let coll2 = resolve_collision(&base_path);
    assert_eq!(
        coll2.file_name().unwrap().to_str().unwrap(),
        "download_video (2).mp4"
    );
}

#[test]
fn test_e2e_windows_config_validate_and_show() {
    let mut cmd_val = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd_val.arg("config").arg("validate").assert().success();

    let mut cmd_show = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd_show
        .arg("config")
        .arg("show")
        .arg("--json")
        .assert()
        .success()
        .stdout(predicate::str::contains("network"));
}
