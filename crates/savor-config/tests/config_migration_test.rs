#![deny(unsafe_code)]

use savor_config::{Config, ConfigError, ConfigMigrator, CURRENT_CONFIG_VERSION};
use std::fs;
use tempfile::tempdir;

#[test]
fn test_detect_version_v1() -> Result<(), ConfigError> {
    let toml_str = r#"
config_version = 1

[download]
concurrency = 4
"#;
    let ver = ConfigMigrator::detect_version(toml_str, "test")?;
    assert_eq!(ver, 1);
    Ok(())
}

#[test]
fn test_detect_version_missing_assumes_v0() -> Result<(), ConfigError> {
    let toml_str = r#"
[download]
concurrency = 4
"#;
    let ver = ConfigMigrator::detect_version(toml_str, "test")?;
    assert_eq!(ver, 0);
    Ok(())
}

#[test]
fn test_detect_version_unsupported_future() {
    let toml_str = r#"
config_version = 99
"#;
    let migrator = ConfigMigrator::new();
    let res = migrator.dry_run(toml_str, "test");
    assert_eq!(
        res,
        Err(ConfigError::UnsupportedVersion {
            origin: "test".to_string(),
            version: 99,
        })
    );
}

#[test]
fn test_dry_run_up_to_date_config() -> Result<(), ConfigError> {
    let toml_str = r#"config_version = 1

[download]
concurrency = 4
"#;
    let migrator = ConfigMigrator::new();
    let res = migrator.dry_run(toml_str, "test")?;
    assert!(!res.migrated);
    assert_eq!(res.from_version, 1);
    assert_eq!(res.to_version, CURRENT_CONFIG_VERSION);
    assert!(res.backup_path.is_none());
    assert_eq!(res.migrated_toml, toml_str);
    Ok(())
}

#[test]
fn test_dry_run_migration_from_v0() -> Result<(), ConfigError> {
    let v0_toml = r#"
[download]
threads = 8
max_retries = 10
"#;
    let migrator = ConfigMigrator::new();
    let res = migrator.dry_run(v0_toml, "v0_test")?;

    assert!(res.migrated);
    assert_eq!(res.from_version, 0);
    assert_eq!(res.to_version, 1);
    assert!(res.backup_path.is_none());
    assert!(res.diff.contains("+ config_version = 1"));
    assert!(res.diff.contains("+ concurrency = 8"));
    assert!(res.diff.contains("+ retries = 10"));

    // Check if the resulting migrated TOML is valid v1 Config
    let config = Config::from_toml(&res.migrated_toml)?;
    assert_eq!(config.config_version, 1);
    assert_eq!(config.download.concurrency, 8);
    assert_eq!(config.download.retries, 10);

    Ok(())
}

#[test]
fn test_migrate_file_with_dry_run_flag() -> Result<(), ConfigError> {
    let dir = tempdir().map_err(|e| ConfigError::migration_error("test", e.to_string()))?;
    let file_path = dir.path().join("savor.toml");

    let legacy_toml = r#"
[download]
threads = 4
"#;
    fs::write(&file_path, legacy_toml)
        .map_err(|e| ConfigError::migration_error("test", e.to_string()))?;

    let migrator = ConfigMigrator::new();
    let res = migrator.migrate_file(&file_path, None, true)?;

    assert!(res.migrated);
    assert!(res.backup_path.is_none());

    // File on disk must NOT be modified when dry_run = true
    let disk_content = fs::read_to_string(&file_path)
        .map_err(|e| ConfigError::migration_error("test", e.to_string()))?;
    assert_eq!(disk_content, legacy_toml);

    Ok(())
}

#[test]
fn test_migrate_file_real_execution_and_backup() -> Result<(), ConfigError> {
    let dir = tempdir().map_err(|e| ConfigError::migration_error("test", e.to_string()))?;
    let file_path = dir.path().join("savor.toml");

    let legacy_toml = r#"
[download]
threads = 6
"#;
    fs::write(&file_path, legacy_toml)
        .map_err(|e| ConfigError::migration_error("test", e.to_string()))?;

    let migrator = ConfigMigrator::new();
    let res = migrator.migrate_file(&file_path, None, false)?;

    assert!(res.migrated);

    if let Some(backup_path) = res.backup_path {
        assert!(backup_path.exists());
        let backup_content = fs::read_to_string(&backup_path)
            .map_err(|e| ConfigError::migration_error("test", e.to_string()))?;
        assert_eq!(backup_content, legacy_toml);
    } else {
        return Err(ConfigError::migration_error("test", "Backup path esperado"));
    }

    // Check migrated file on disk
    let new_disk_content = fs::read_to_string(&file_path)
        .map_err(|e| ConfigError::migration_error("test", e.to_string()))?;
    let config = Config::from_toml(&new_disk_content)?;
    assert_eq!(config.config_version, 1);
    assert_eq!(config.download.concurrency, 6);

    Ok(())
}

#[test]
fn test_migrate_file_with_custom_backup_dir() -> Result<(), ConfigError> {
    let dir = tempdir().map_err(|e| ConfigError::migration_error("test", e.to_string()))?;
    let backup_dir = dir.path().join("backups");
    let file_path = dir.path().join("config.toml");

    let legacy_toml = r#"
[download]
threads = 2
"#;
    fs::write(&file_path, legacy_toml)
        .map_err(|e| ConfigError::migration_error("test", e.to_string()))?;

    let migrator = ConfigMigrator::new();
    let res = migrator.migrate_file(&file_path, Some(&backup_dir), false)?;

    assert!(res.migrated);
    if let Some(backup_path) = res.backup_path {
        if let Some(parent) = backup_path.parent() {
            assert_eq!(parent, backup_dir);
        } else {
            return Err(ConfigError::migration_error(
                "test",
                "Parent do backup esperado",
            ));
        }
        assert!(backup_path.exists());
    } else {
        return Err(ConfigError::migration_error("test", "Backup path esperado"));
    }

    Ok(())
}
