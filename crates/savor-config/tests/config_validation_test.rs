#![deny(unsafe_code)]

use savor_config::{
    detect_unknown_keys, redact_sensitive_info, ConfigError, ConfigLoader, PartialConfig,
    PartialNetworkConfig,
};

#[test]
fn test_validation_reports_origin_key_and_message() -> Result<(), ConfigError> {
    let loader = ConfigLoader::new()
        .with_system_toml("[download]\nconcurrency = 10")?
        .with_user_toml("[network]\ntimeout_seconds = 0")?;

    let result = loader.load();
    if let Err(ConfigError::ValidationError {
        origin,
        key,
        message,
    }) = result
    {
        assert_eq!(origin, "usuário");
        assert_eq!(key, "network.timeout_seconds");
        assert!(message.contains("timeout_seconds deve ser maior que 0"));
        Ok(())
    } else {
        Err(ConfigError::validation_error(
            "test",
            "test",
            "Esperado ValidationError ao carregar config com timeout 0",
        ))
    }
}

#[test]
fn test_unknown_key_error_by_default() -> Result<(), ConfigError> {
    let toml_invalid_key = r#"
[download]
concurrency = 4
opcao_desconhecida = true
"#;

    let res = detect_unknown_keys(toml_invalid_key, "user_config");
    assert_eq!(
        res,
        Err(ConfigError::UnknownKey {
            origin: "user_config".to_string(),
            key: "download.opcao_desconhecida".to_string(),
        })
    );

    let loader_res = ConfigLoader::new().with_user_toml(toml_invalid_key);
    if let Err(err) = loader_res {
        assert_eq!(
            err,
            ConfigError::UnknownKey {
                origin: "usuário".to_string(),
                key: "download.opcao_desconhecida".to_string(),
            }
        );
        Ok(())
    } else {
        Err(ConfigError::validation_error(
            "test",
            "test",
            "Esperado UnknownKey ao carregar TOML com chave desconhecida",
        ))
    }
}

#[test]
fn test_compatibility_mode_allows_unknown_keys() -> Result<(), ConfigError> {
    let toml_invalid_key = r#"
[download]
concurrency = 8
opcao_desconhecida = true
"#;

    let loader = ConfigLoader::new()
        .with_compatibility_mode(true)
        .with_user_toml(toml_invalid_key)?;

    let cfg = loader.load()?;
    assert_eq!(cfg.download.concurrency, 8);
    Ok(())
}

#[test]
fn test_sensitive_information_redaction() -> Result<(), ConfigError> {
    let raw_secret_proxy = "http://admin:secret_password_123@proxy.example.com";
    let redacted = redact_sensitive_info(raw_secret_proxy);
    assert!(!redacted.contains("secret_password_123"));
    assert!(redacted.contains("[REDIGIDO]"));

    let raw_cookie = "cookie=session_token_xyz123; path=/";
    let redacted_cookie = redact_sensitive_info(raw_cookie);
    assert!(!redacted_cookie.contains("session_token_xyz123"));
    assert!(redacted_cookie.contains("[REDIGIDO]"));

    let loader = ConfigLoader::new().with_request_config(PartialConfig {
        network: Some(PartialNetworkConfig {
            proxy: Some("http://user:password=supersecret@proxy.com".to_string()),
            ..Default::default()
        }),
        ..Default::default()
    });

    let result = loader.load();
    if let Err(ConfigError::ValidationError {
        origin,
        key,
        message,
    }) = result
    {
        assert_eq!(origin, "request");
        assert_eq!(key, "network.proxy");
        assert!(!message.contains("supersecret"));
        assert!(message.contains("[REDIGIDO]"));
        Ok(())
    } else {
        Err(ConfigError::validation_error(
            "test",
            "test",
            "Esperado ValidationError com segredo redigido",
        ))
    }
}
