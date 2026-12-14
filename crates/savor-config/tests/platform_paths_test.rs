use savor_config::{ConfigError, ConfigLoader, PlatformPaths, TargetOs};
use savor_testkit::TestTempDir;
use std::fs;

#[test]
fn test_platform_paths_resolution_matrix() {
    // Linux default paths
    let linux_paths = PlatformPaths::for_target(TargetOs::Linux, |key| match key {
        "HOME" => Some("/home/alice".to_string()),
        _ => None,
    });
    assert_eq!(
        linux_paths.system_config_path,
        std::path::PathBuf::from("/etc/savor/config.toml")
    );
    assert_eq!(
        linux_paths.user_config_path,
        std::path::PathBuf::from("/home/alice")
            .join(".config")
            .join("savor")
            .join("config.toml")
    );
    assert_eq!(
        linux_paths.user_data_dir,
        std::path::PathBuf::from("/home/alice")
            .join(".local")
            .join("share")
            .join("savor")
    );
    assert_eq!(
        linux_paths.default_storage_url(),
        "sqlite:///home/alice/.local/share/savor/savor.db"
    );

    // Linux custom XDG environment
    let linux_xdg = PlatformPaths::for_target(TargetOs::Linux, |key| match key {
        "HOME" => Some("/home/alice".to_string()),
        "XDG_CONFIG_HOME" => Some("/custom/config".to_string()),
        "XDG_DATA_HOME" => Some("/custom/data".to_string()),
        _ => None,
    });
    assert_eq!(
        linux_xdg.user_config_path,
        std::path::PathBuf::from("/custom/config")
            .join("savor")
            .join("config.toml")
    );
    assert_eq!(
        linux_xdg.user_data_dir,
        std::path::PathBuf::from("/custom/data").join("savor")
    );

    // Windows paths
    let win_paths = PlatformPaths::for_target(TargetOs::Windows, |key| match key {
        "USERPROFILE" => Some(r"C:\Users\Bob".to_string()),
        "ProgramData" => Some(r"C:\ProgramData".to_string()),
        "APPDATA" => Some(r"C:\Users\Bob\AppData\Roaming".to_string()),
        "LOCALAPPDATA" => Some(r"C:\Users\Bob\AppData\Local".to_string()),
        _ => None,
    });
    assert_eq!(
        win_paths.system_config_path,
        std::path::PathBuf::from(r"C:\ProgramData")
            .join("Savor")
            .join("config.toml")
    );
    assert_eq!(
        win_paths.user_config_path,
        std::path::PathBuf::from(r"C:\Users\Bob\AppData\Roaming")
            .join("Savor")
            .join("config.toml")
    );
    assert_eq!(
        win_paths.user_data_dir,
        std::path::PathBuf::from(r"C:\Users\Bob\AppData\Local").join("Savor")
    );

    // macOS paths
    let mac_paths = PlatformPaths::for_target(TargetOs::MacOs, |key| match key {
        "HOME" => Some("/Users/charlie".to_string()),
        _ => None,
    });
    assert_eq!(
        mac_paths.system_config_path,
        std::path::PathBuf::from("/Library/Application Support/Savor/config.toml")
    );
    assert_eq!(
        mac_paths.user_config_path,
        std::path::PathBuf::from("/Users/charlie")
            .join("Library")
            .join("Application Support")
            .join("Savor")
            .join("config.toml")
    );
    assert_eq!(
        mac_paths.user_data_dir,
        std::path::PathBuf::from("/Users/charlie")
            .join("Library")
            .join("Application Support")
            .join("Savor")
    );
}

#[test]
fn test_explicit_file_overrides_and_discovery() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = TestTempDir::new()?;
    let sys_file = temp_dir.path().join("sys_config.toml");
    let usr_file = temp_dir.path().join("usr_config.toml");
    let prj_file = temp_dir.path().join("prj_config.toml");
    let custom_file = temp_dir.path().join("custom_config.toml");

    fs::write(&sys_file, "[download]\nconcurrency = 5\nretries = 10\n")?;
    fs::write(&usr_file, "[download]\nconcurrency = 15\n")?;
    fs::write(&prj_file, "[download]\nconcurrency = 25\n")?;
    fs::write(&custom_file, "[download]\nconcurrency = 35\n")?;

    let platform_paths = PlatformPaths {
        target_os: TargetOs::Linux,
        system_config_path: sys_file.clone(),
        user_config_path: usr_file.clone(),
        project_config_path: prj_file.clone(),
        user_data_dir: temp_dir.path().join("data"),
    };

    // 1. Descoberta com project config desabilitada -> user (15) vence sys (5)
    let loader_no_prj =
        ConfigLoader::new().with_discovered_platform_configs(&platform_paths, false)?;
    let cfg1 = loader_no_prj.load()?;
    assert_eq!(cfg1.download.concurrency, 15);
    assert_eq!(cfg1.download.retries, 10);

    // 2. Descoberta com project config habilitada -> prj (25) vence user (15) e sys (5)
    let loader_prj = ConfigLoader::new().with_discovered_platform_configs(&platform_paths, true)?;
    let cfg2 = loader_prj.load()?;
    assert_eq!(cfg2.download.concurrency, 25);
    assert_eq!(cfg2.download.retries, 10);

    // 3. Override por custom file explicitamente indicado -> custom (35) vence prj (25)
    let loader_custom = ConfigLoader::new()
        .with_discovered_platform_configs(&platform_paths, true)?
        .with_custom_file(&custom_file)?;
    let cfg3 = loader_custom.load()?;
    assert_eq!(cfg3.download.concurrency, 35);

    Ok(())
}

#[test]
fn test_missing_optional_file_is_silently_ignored() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = TestTempDir::new()?;
    let non_existent = temp_dir.path().join("non_existent_config.toml");

    let loader = ConfigLoader::new()
        .with_system_file(&non_existent)?
        .with_user_file(&non_existent)?
        .with_project_file(&non_existent, true)?;

    let cfg = loader.load()?;
    assert_eq!(cfg.download.concurrency, 4); // Permanece default

    Ok(())
}

#[test]
fn test_missing_custom_file_returns_error() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = TestTempDir::new()?;
    let non_existent = temp_dir.path().join("missing_custom.toml");

    let res = ConfigLoader::new().with_custom_file(&non_existent);
    assert!(
        matches!(res, Err(ConfigError::TomlError { ref origin, .. }) if origin == "custom_file")
    );

    Ok(())
}
