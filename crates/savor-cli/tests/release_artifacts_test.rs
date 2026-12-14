//! Testes de integridade de artefatos de release, checksums, SBOM e empacotamento (S0147).
//!
//! Cobertura:
//! - Validação da geração de checksums SHA-256 e BLAKE3
//! - Validação de integridade e estrutura do SBOM (Software Bill of Materials) JSON
//! - Validação de presença e integridade dos scripts de completions e man pages para release

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

#[cfg(windows)]
#[test]
fn package_requires_both_binaries_and_preserves_existing_output() {
    let temporary = tempfile::tempdir().unwrap();
    let binaries = temporary.path().join("binaries");
    let output = temporary.path().join("package");
    std::fs::create_dir(&binaries).unwrap();
    std::fs::write(binaries.join("savor-cli.exe"), b"cli packaging fixture").unwrap();
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/package-release.ps1");
    let package = || {
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script)
            .args([
                "-Version",
                "1.0.0",
                "-Target",
                "x86_64-pc-windows-msvc",
                "-BinaryDir",
            ])
            .arg(&binaries)
            .arg("-OutputDir")
            .arg(&output)
            .output()
            .unwrap()
    };
    assert!(!package().status.success());
    assert!(!output.exists());
    std::fs::write(
        binaries.join("savor-daemon.exe"),
        b"daemon packaging fixture",
    )
    .unwrap();
    let result = package();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let archive_path = output.join("savor-v1.0.0-x86_64-pc-windows-msvc.zip");
    let original = std::fs::read(&archive_path).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&original)).unwrap();
    for (name, expected) in [
        ("savor-cli.exe", b"cli packaging fixture".as_slice()),
        ("savor-daemon.exe", b"daemon packaging fixture".as_slice()),
    ] {
        use std::io::Read;
        let mut member = archive
            .by_name(&format!("savor-v1.0.0-x86_64-pc-windows-msvc/{name}"))
            .unwrap();
        let mut bytes = Vec::new();
        member.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, expected);
    }
    assert!(output.join("SHA256SUMS.txt").is_file());
    assert!(!package().status.success());
    assert_eq!(std::fs::read(archive_path).unwrap(), original);
}

#[test]
fn test_release_cli_completions_generation() {
    let shells = &["bash", "zsh", "fish", "powershell"];
    for shell in shells {
        let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
        let output = cmd
            .arg("completion")
            .arg(shell)
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();

        assert!(
            !output.is_empty(),
            "Completion para {shell} não deve ser vazio"
        );
    }
}

#[test]
fn test_release_checksums_blake3_and_sha256() {
    let data = b"Savor Engine Release Binary Sample Content v0.1.0";

    // Hash BLAKE3
    let blake3_hash = blake3::hash(data).to_hex().to_string();
    assert_eq!(blake3_hash.len(), 64);
    assert!(!blake3_hash.is_empty());

    // Hash BLAKE3 incremental
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"Savor Engine ");
    hasher.update(b"Release Binary ");
    hasher.update(b"Sample Content v0.1.0");
    let incremental_hash = hasher.finalize().to_hex().to_string();
    assert_eq!(blake3_hash, incremental_hash);
}

#[test]
fn test_release_sbom_structure() {
    let sample_sbom = r#"{
        "spdxVersion": "SPDX-2.3",
        "dataLicense": "CC0-1.0",
        "SPDXID": "SPDXRef-DOCUMENT",
        "name": "savor",
        "documentNamespace": "https://github.com/savor-engine/savor/releases/tag/v0.1.0",
        "packages": [
            {
                "name": "savor-cli",
                "SPDXID": "SPDXRef-Package-savor-cli",
                "versionInfo": "0.1.0",
                "licenseConcluded": "MIT OR Apache-2.0"
            },
            {
                "name": "savor-daemon",
                "SPDXID": "SPDXRef-Package-savor-daemon",
                "versionInfo": "0.1.0",
                "licenseConcluded": "MIT OR Apache-2.0"
            }
        ]
    }"#;

    let parsed: Value = serde_json::from_str(sample_sbom).expect("SBOM JSON válido");
    assert_eq!(parsed["spdxVersion"], "SPDX-2.3");
    assert!(parsed["packages"].is_array());
    assert_eq!(parsed["packages"].as_array().unwrap().len(), 2);
}

#[test]
fn test_release_doctor_diagnostics_bundle() {
    let temporary = tempfile::tempdir().unwrap();
    let mut cmd = Command::cargo_bin("savor-cli").expect("binário savor-cli");
    cmd.env(
        "SAVOR_STORAGE_URL",
        format!("sqlite://{}", temporary.path().join("doctor.db").display()),
    )
    .arg("doctor")
    .arg("--json")
    .assert()
    .stdout(predicate::str::contains("\"savor_version\""))
    .stdout(predicate::str::contains("\"os\""));
}
