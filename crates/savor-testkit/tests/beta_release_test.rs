#![deny(unsafe_code)]

use std::fs;
use std::path::PathBuf;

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
fn test_beta_release_changelog() {
    let root = get_workspace_root();

    // 1. CHANGELOG.md presente e documentando a versão beta
    let changelog_path = root.join("CHANGELOG.md");
    assert!(
        changelog_path.exists(),
        "CHANGELOG.md deve existir na raiz do repositório"
    );

    let changelog = fs::read_to_string(&changelog_path).expect("Ler CHANGELOG.md");
    assert!(
        changelog.contains("[0.1.0-beta.1]"),
        "CHANGELOG.md deve conter a entrada para a release 0.1.0-beta.1"
    );
    assert!(
        changelog.contains("HLS"),
        "CHANGELOG.md deve documentar suporte a HLS"
    );
    assert!(
        changelog.contains("DASH"),
        "CHANGELOG.md deve documentar suporte a DASH"
    );
}

#[test]
fn test_beta_release_platform_artifacts_matrix() {
    let root = get_workspace_root();

    // Scripts de empacotamento existem
    let package_sh = root.join("scripts").join("package-release.sh");
    let package_ps1 = root.join("scripts").join("package-release.ps1");

    assert!(
        package_sh.exists(),
        "Script package-release.sh deve existir"
    );
    assert!(
        package_ps1.exists(),
        "Script package-release.ps1 deve existir"
    );

    // CI release workflow existe
    let release_workflow = root.join(".github").join("workflows").join("release.yml");
    assert!(
        release_workflow.exists(),
        "Workflow release.yml deve existir"
    );
}
