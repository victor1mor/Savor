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
fn test_license_files_exist_and_valid() {
    let root = get_workspace_root();

    // 1. Arquivos oficiais de licença na raiz
    let mit_path = root.join("LICENSE-MIT");
    let apache_path = root.join("LICENSE-APACHE");

    assert!(
        mit_path.exists(),
        "Arquivo LICENSE-MIT deve existir na raiz ({})",
        mit_path.display()
    );
    assert!(
        apache_path.exists(),
        "Arquivo LICENSE-APACHE deve existir na raiz ({})",
        apache_path.display()
    );

    let mit_content = fs::read_to_string(&mit_path).expect("Ler LICENSE-MIT");
    let apache_content = fs::read_to_string(&apache_path).expect("Ler LICENSE-APACHE");

    assert!(
        mit_content.contains("MIT License"),
        "LICENSE-MIT deve conter texto oficial da licença MIT"
    );
    assert!(
        apache_content.contains("Apache License"),
        "LICENSE-APACHE deve conter texto oficial da licença Apache 2.0"
    );
}

#[test]
fn test_deny_configuration_exists_and_configured() {
    let root = get_workspace_root();
    let deny_path = root.join("deny.toml");

    assert!(
        deny_path.exists(),
        "deny.toml deve existir na raiz do repositório"
    );
    let content = fs::read_to_string(&deny_path).expect("Ler deny.toml");

    let config: toml::Value = toml::from_str(&content).expect("deny.toml válido");
    let allowed = config["licenses"]["allow"]
        .as_array()
        .expect("allow-list explícita");
    let names: Vec<_> = allowed
        .iter()
        .map(|license| license.as_str().expect("SPDX string"))
        .collect();
    // cargo-deny denies every license absent from this approved allow-list.
    assert_eq!(
        names,
        [
            "MIT",
            "Apache-2.0",
            "Apache-2.0 WITH LLVM-exception",
            "BSD-2-Clause",
            "BSD-3-Clause",
            "ISC",
            "Unicode-3.0",
            "CC0-1.0",
            "Zlib",
            "OpenSSL"
        ]
    );
    let scoped: toml::Value = toml::from_str(
        r#"exceptions = [{ crate = "webpki-roots@1.0.9", allow = ["CDLA-Permissive-2.0"] }]"#,
    )
    .expect("expected scoped exception");
    assert_eq!(config["licenses"]["exceptions"], scoped["exceptions"]);
    assert!(
        config["licenses"].get("deny").is_none(),
        "obsolete cargo-deny key"
    );
}

#[test]
fn test_workspace_crates_license_metadata() {
    let root = get_workspace_root();

    // Root Cargo.toml
    let root_cargo = fs::read_to_string(root.join("Cargo.toml")).expect("Ler Cargo.toml raiz");
    assert!(
        root_cargo.contains("license = \"MIT OR Apache-2.0\""),
        "Cargo.toml raiz deve declarar licença workspace"
    );

    // Crates no workspace
    let crates_dir = root.join("crates");
    let entries = fs::read_dir(crates_dir).expect("Listar crates");

    for entry in entries {
        let entry = entry.expect("Entry válida");
        if entry.file_type().expect("File type").is_dir() {
            let cargo_toml = entry.path().join("Cargo.toml");
            if cargo_toml.exists() {
                let content = fs::read_to_string(&cargo_toml)
                    .unwrap_or_else(|_| panic!("Ler {}", cargo_toml.display()));
                let has_license = content.contains("license.workspace = true")
                    || content.contains("license = \"MIT OR Apache-2.0\"");
                assert!(
                    has_license,
                    "Crate {} deve declarar license.workspace = true ou 'MIT OR Apache-2.0'",
                    entry.path().display()
                );
            }
        }
    }
}
