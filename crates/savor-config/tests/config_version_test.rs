#![deny(unsafe_code)]

//! S0195: config v1 congelada.
//!
//! `fixtures/config/config-7678457.toml` foi gravada pelo próprio código do commit
//! `7678457` (13/08/2026): `Config::default().to_toml()` rodado numa cópia antiga
//! fora do repositório. É a config mais antiga que este código já escreveu. Nada
//! disso foi publicado: v1 é o primeiro congelamento.

use std::error::Error;

use savor_config::{Config, ConfigError, ConfigLoader, ConfigMigrator, CURRENT_CONFIG_VERSION};
use tempfile::tempdir;

type TestResult = Result<(), Box<dyn Error>>;

const CONFIG_ANTIGA: &str = include_str!("../../../fixtures/config/config-7678457.toml");

#[test]
fn versao_atual_da_config_e_1() {
    assert_eq!(CURRENT_CONFIG_VERSION, 1);
    assert_eq!(Config::default().config_version, 1);
}

#[test]
fn config_do_commit_7678457_e_lida_sem_mudar_nada() -> TestResult {
    let text = CONFIG_ANTIGA.replace("\r\n", "\n");
    assert!(text.starts_with("config_version = 1\n"));

    // Lida direto e pelo carregador (o caminho do --config), sem chave desconhecida.
    let parsed = Config::from_toml(&text)?;
    assert_eq!(parsed, Config::default());

    let dir = tempdir()?;
    let path = dir.path().join("savor.toml");
    std::fs::write(&path, &text)?;
    let loaded = ConfigLoader::new().with_custom_file(&path)?.load()?;
    assert_eq!(loaded, Config::default());

    // Não precisa de migração.
    let plan = ConfigMigrator::new().dry_run(&text, "fixture")?;
    assert!(!plan.migrated);
    assert_eq!(plan.from_version, 1);
    Ok(())
}

#[test]
fn config_sem_config_version_e_lida_como_1() -> TestResult {
    let text = "[download]\nconcurrency = 2\n";
    let parsed = Config::from_toml(text)?;
    assert_eq!(parsed.config_version, 1);
    let loaded = ConfigLoader::new().with_custom_file_toml(text)?.load()?;
    assert_eq!(loaded.config_version, 1);
    assert_eq!(loaded.download.concurrency, 2);
    Ok(())
}

#[test]
fn config_de_versao_desconhecida_e_recusada_com_mensagem_clara() -> TestResult {
    for version in [0u32, 2, 99] {
        let text = format!("config_version = {version}\n");
        let expected = ConfigError::UnsupportedVersion {
            origin: "toml".to_string(),
            version,
        };
        match Config::from_toml(&text) {
            Err(err) => {
                assert_eq!(err, expected);
                let message = err.to_string();
                assert!(
                    message.contains(&format!("config_version = {version}")),
                    "{message}"
                );
                assert!(
                    message.contains("este Savor lê só config_version = 1"),
                    "{message}"
                );
            }
            Ok(_) => return Err(format!("config_version = {version} foi aceita").into()),
        }

        // Pelo carregador (arquivo --config), a origem aparece na mensagem.
        let loaded = ConfigLoader::new().with_custom_file_toml(&text)?.load();
        match loaded {
            Err(ConfigError::UnsupportedVersion { origin, version: v }) => {
                assert_eq!(origin, "custom_file");
                assert_eq!(v, version);
            }
            other => return Err(format!("esperava recusa, veio {other:?}").into()),
        }
    }
    Ok(())
}
