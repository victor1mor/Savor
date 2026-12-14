#![deny(unsafe_code)]

use savor_config::{
    is_loopback_bind, ConfigError, ConfigLoader, PartialConfig, PartialDaemonConfig,
};

#[test]
fn test_daemon_defaults_bind_loopback_and_no_token() -> Result<(), ConfigError> {
    let cfg = ConfigLoader::new().load()?;
    assert_eq!(cfg.daemon.bind, "127.0.0.1");
    assert_eq!(cfg.daemon.port, 7290);
    assert!(!cfg.daemon.enabled);
    assert!(cfg.daemon.token.is_empty());
    Ok(())
}

#[test]
fn test_daemon_toml_section_roundtrip() -> Result<(), ConfigError> {
    let toml_str = r#"
[daemon]
enabled = true
bind = "0.0.0.0"
port = 8000
token = "segredo-do-teste"
max_body_bytes = 4096
rate_limit_per_minute = 30
output_roots = ["/tmp/saidas", "~/Downloads"]
"#;

    let cfg = ConfigLoader::new().with_user_toml(toml_str)?.load()?;
    assert!(cfg.daemon.enabled);
    assert_eq!(cfg.daemon.bind, "0.0.0.0");
    assert_eq!(cfg.daemon.port, 8000);
    assert_eq!(cfg.daemon.token, "segredo-do-teste");
    assert_eq!(cfg.daemon.max_body_bytes, 4096);
    assert_eq!(cfg.daemon.rate_limit_per_minute, 30);
    assert_eq!(cfg.daemon.output_roots.len(), 2);

    let serialized = cfg.to_toml()?;
    let reloaded = ConfigLoader::new().with_user_toml(&serialized)?.load()?;
    assert_eq!(reloaded.daemon, cfg.daemon);
    Ok(())
}

#[test]
fn test_daemon_partial_merge_and_env() -> Result<(), ConfigError> {
    let mut partial = PartialConfig {
        daemon: Some(PartialDaemonConfig {
            enabled: Some(true),
            port: Some(9100),
            ..Default::default()
        }),
        ..Default::default()
    };

    let overlay = PartialConfig {
        daemon: Some(PartialDaemonConfig {
            port: Some(9200),
            bind: Some("::1".to_string()),
            ..Default::default()
        }),
        ..Default::default()
    };
    partial.merge_over(overlay);

    let d = partial.daemon.expect("daemon parcial presente");
    assert_eq!(d.enabled, Some(true));
    assert_eq!(d.port, Some(9200));
    assert_eq!(d.bind.as_deref(), Some("::1"));

    let env = PartialConfig::try_from_env_iter([
        ("SAVOR_DAEMON_ENABLED", "true"),
        ("SAVOR_DAEMON_PORT", "7000"),
        ("SAVOR_DAEMON_TOKEN", "token-env"),
    ])?;
    let env_d = env.daemon.expect("daemon do env presente");
    assert_eq!(env_d.enabled, Some(true));
    assert_eq!(env_d.port, Some(7000));
    assert_eq!(env_d.token.as_deref(), Some("token-env"));

    let env_invalid = PartialConfig::try_from_env_iter([("SAVOR_DAEMON_PORT", "nao-numero")]);
    assert!(env_invalid.is_err());
    Ok(())
}

#[test]
fn test_daemon_lan_bind_requires_token() {
    let toml_lan_without_token = r#"
[daemon]
bind = "0.0.0.0"
"#;
    let loader = ConfigLoader::new()
        .with_user_toml(toml_lan_without_token)
        .expect("toml válido");
    let cfg = loader.load();
    if let Err(ConfigError::ValidationError { key, message, .. }) = cfg {
        assert_eq!(key, "daemon.bind");
        assert!(message.contains("token"));
    } else {
        panic!("LAN bind sem token deve ser recusado");
    }
}

#[test]
fn test_daemon_env_lan_bind_requires_token() {
    let loader = ConfigLoader::new().with_env_config(
        PartialConfig::try_from_env_iter([("SAVOR_DAEMON_BIND", "192.168.1.10")])
            .expect("env válido"),
    );
    let res = loader.load();
    assert!(matches!(res, Err(ConfigError::ValidationError { key, .. }) if key == "daemon.bind"));
}

#[test]
fn test_daemon_loopback_bind_without_token_is_valid() -> Result<(), ConfigError> {
    let cfg = ConfigLoader::new()
        .with_user_toml("[daemon]\nbind = \"127.0.0.1\"")?
        .load()?;
    assert!(cfg.daemon.token.is_empty());
    Ok(())
}

#[test]
fn test_is_loopback_bind() {
    assert!(is_loopback_bind("127.0.0.1"));
    assert!(is_loopback_bind("::1"));
    assert!(is_loopback_bind("localhost"));
    assert!(!is_loopback_bind("0.0.0.0"));
    assert!(!is_loopback_bind("192.168.0.5"));
    assert!(!is_loopback_bind(""));
}
