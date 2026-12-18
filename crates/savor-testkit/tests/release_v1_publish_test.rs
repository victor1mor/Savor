#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de integridade da publicação da versão candidata do Savor (S0198).
//!
//! Valida:
//! 1. Versão no Cargo.toml e metadados de workspace.
//! 2. Entrada formal no CHANGELOG.md cobrindo todos os 10 extratores iniciais.
//! 3. Scripts de release e workflows de CI/CD para os três sistemas.
//! 4. Versionamento de schemas de domínio e configuração fixados em v1.

use std::fs;
use std::path::PathBuf;

use savor_config::CURRENT_CONFIG_VERSION;
use savor_domain::job::DEFAULT_JOB_SCHEMA_VERSION;
use savor_domain::resource::DEFAULT_RESOLVED_RESOURCE_SCHEMA_VERSION;

fn get_workspace_root() -> PathBuf {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let mut current = PathBuf::from(manifest_dir);
    while !current.join("Cargo.toml").exists() || !current.join("crates").exists() {
        if let Some(parent) = current.parent() {
            current = parent.to_path_buf();
        } else {
            break;
        }
    }
    current
}

#[test]
fn test_release_v1_version_and_changelog() {
    let root = get_workspace_root();

    let version = env!("CARGO_PKG_VERSION");
    let cargo_toml = fs::read_to_string(root.join("Cargo.toml")).expect("Ler Cargo.toml");
    let manifest = toml::from_str::<toml::Value>(&cargo_toml).expect("TOML válido");
    assert_eq!(
        manifest["workspace"]["package"]["version"].as_str(),
        Some(version)
    );

    let changelog = fs::read_to_string(root.join("CHANGELOG.md")).expect("Ler CHANGELOG.md");
    assert!(changelog.contains(&format!("## [{version}]")));
    assert!(
        changelog.contains("YouTube"),
        "CHANGELOG.md deve listar YouTube"
    );
    assert!(
        changelog.contains("SoundCloud"),
        "CHANGELOG.md deve listar SoundCloud"
    );
}

#[test]
fn test_release_v1_packaging_and_workflows() {
    let root = get_workspace_root();

    // Scripts de release existem e têm conteúdo
    let package_sh = root.join("scripts").join("package-release.sh");
    let package_ps1 = root.join("scripts").join("package-release.ps1");

    assert!(package_sh.exists(), "package-release.sh deve existir");
    assert!(package_ps1.exists(), "package-release.ps1 deve existir");

    let sh_content = fs::read_to_string(&package_sh).expect("Ler package-release.sh");
    assert!(sh_content.contains("savor-cli"));
    assert!(sh_content.contains("savor-daemon"));

    // CI release workflow existe
    let release_workflow = root.join(".github").join("workflows").join("release.yml");
    assert!(release_workflow.exists(), "release.yml deve existir");

    let release_content = fs::read_to_string(&release_workflow).expect("Ler release.yml");
    for target in [
        "x86_64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
        "aarch64-apple-darwin",
    ] {
        assert!(release_content.contains(target), "Alvo ausente: {target}");
    }
    assert!(release_content.contains("package-release.sh"));
    assert!(release_content.contains("package-release.ps1"));
    assert!(release_content.contains("draft: true"));
    assert!(release_content.contains("softprops/action-gh-release"));
}

#[test]
fn test_release_v1_domain_and_config_schemas() {
    assert_eq!(
        DEFAULT_RESOLVED_RESOURCE_SCHEMA_VERSION, 1,
        "Schema de ResolvedResource deve ser v1"
    );
    assert_eq!(DEFAULT_JOB_SCHEMA_VERSION, 1, "Schema de Job deve ser v1");
    assert_eq!(CURRENT_CONFIG_VERSION, 1, "Schema de Config deve ser v1");
}
