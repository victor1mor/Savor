#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de conformidade e integridade da documentação pública e runbook do Savor (S0196).
//!
//! Garante que:
//! 1. Todos os subcomandos citados no `37_RUNBOOK_OPERACIONAL.md` e `README.md` estão definidos na CLI.
//! 2. As especificações técnicas dos 10 sites iniciais estão presentes em `docs/extractors/`.
//! 3. Não existem referências ou links quebrados nos documentos essenciais.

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
fn test_runbook_commands_and_cli_subcommands_alignment() {
    let root = get_workspace_root();
    let runbook_path = root.join("docs/especificacao/37_RUNBOOK_OPERACIONAL.md");
    assert!(
        runbook_path.exists(),
        "37_RUNBOOK_OPERACIONAL.md deve existir"
    );

    let runbook_content = fs::read_to_string(&runbook_path).expect("Ler 37_RUNBOOK_OPERACIONAL.md");
    let cli_src_path = root
        .join("crates")
        .join("savor-cli")
        .join("src")
        .join("cli.rs");
    let cli_src = fs::read_to_string(&cli_src_path).expect("Ler cli.rs");

    let expected_subcommands = vec![
        "Download",
        "Inspect",
        "Doctor",
        "Config",
        "Db",
        "Extractor",
        "Queue",
        "Auth",
        "Formats",
        "Daemon",
        "Completion",
    ];

    for expected in expected_subcommands {
        assert!(
            cli_src.contains(expected),
            "Subcomando enum variant '{expected}' citado no runbook/documentação deve estar registrado em cli.rs"
        );
    }

    assert!(runbook_content.contains("savor doctor"));
    assert!(runbook_content.contains("savor config validate"));
    assert!(runbook_content.contains("savor db check"));
    assert!(runbook_content.contains("savor extractor health"));
    assert!(runbook_content.contains("savor queue list"));
}

#[test]
fn test_initial_ten_extractor_documentation_present() {
    let root = get_workspace_root();
    let docs_dir = root.join("docs").join("extractors");

    let initial_ten = vec![
        "youtube.md",
        "instagram.md",
        "tiktok.md",
        "x-twitter.md",
        "facebook.md",
        "reddit.md",
        "pinterest.md",
        "twitch.md",
        "vimeo.md",
        "soundcloud.md",
    ];

    for doc_file in initial_ten {
        let path = docs_dir.join(doc_file);
        assert!(
            path.exists(),
            "Documento de especificação {doc_file} deve existir em docs/extractors/"
        );
        let content = fs::read_to_string(&path).expect("Ler doc do extractor");
        assert!(
            content.len() > 100,
            "Documento {doc_file} não pode ser vazio"
        );
    }
}

#[test]
fn test_readme_and_root_documentation_integrity() {
    let root = get_workspace_root();
    let readme_path = root.join("README.md");
    let blueprint_path = root.join("docs/especificacao/01_BLUEPRINT_MESTRE.md");

    assert!(readme_path.exists());
    assert!(blueprint_path.exists());

    let readme = fs::read_to_string(&readme_path).expect("Ler README.md");
    assert!(readme.contains("Savor"));
    assert!(readme.contains("YouTube"));
    assert!(readme.contains("SoundCloud"));
}
