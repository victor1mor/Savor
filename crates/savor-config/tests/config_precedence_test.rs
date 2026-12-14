use savor_config::{
    ConfigError, ConfigLoader, PartialConfig, PartialDownloadConfig, PartialNetworkConfig,
};

#[test]
fn test_config_precedence_all_eight_levels() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Defaults compilados (base): concurrency = 4
    let loader_l1 = ConfigLoader::new();
    assert_eq!(loader_l1.load()?.download.concurrency, 4);

    // 2. Config do sistema: concurrency = 10
    let loader_l2 = loader_l1.with_system_toml("[download]\nconcurrency = 10")?;
    assert_eq!(loader_l2.load()?.download.concurrency, 10);

    // 3. Config do usuário: concurrency = 20
    let loader_l3 = loader_l2.with_user_toml("[download]\nconcurrency = 20")?;
    assert_eq!(loader_l3.load()?.download.concurrency, 20);

    // 4. Config do projeto quando desabilitada -> ignora (continua 20)
    let loader_l4_off = loader_l3
        .clone()
        .with_project_toml("[download]\nconcurrency = 30", false)?;
    assert_eq!(loader_l4_off.load()?.download.concurrency, 20);

    // 4. Config do projeto quando habilitada -> concurrency = 30
    let loader_l4_on = loader_l3.with_project_toml("[download]\nconcurrency = 30", true)?;
    assert_eq!(loader_l4_on.load()?.download.concurrency, 30);

    // 5. Arquivo indicado por --config: concurrency = 40
    let loader_l5 = loader_l4_on.with_custom_file_toml("[download]\nconcurrency = 40")?;
    assert_eq!(loader_l5.load()?.download.concurrency, 40);

    // 6. Variáveis de ambiente: SAVOR_DOWNLOAD_CONCURRENCY = 50
    let loader_l6 = loader_l5.with_env_vars(vec![("SAVOR_DOWNLOAD_CONCURRENCY", "50")])?;
    assert_eq!(loader_l6.load()?.download.concurrency, 50);

    // 7. CLI flags/overrides: concurrency = 60
    let cli_override = PartialConfig {
        download: Some(PartialDownloadConfig {
            concurrency: Some(60),
            ..Default::default()
        }),
        ..Default::default()
    };
    let loader_l7 = loader_l6.with_cli_config(cli_override);
    assert_eq!(loader_l7.load()?.download.concurrency, 60);

    // 8. Opções de requisição / API: concurrency = 70
    let req_override = PartialConfig {
        download: Some(PartialDownloadConfig {
            concurrency: Some(70),
            ..Default::default()
        }),
        ..Default::default()
    };
    let loader_l8 = loader_l7.with_request_config(req_override);
    assert_eq!(loader_l8.load()?.download.concurrency, 70);

    Ok(())
}

#[test]
fn test_field_level_merge_across_multiple_layers() -> Result<(), Box<dyn std::error::Error>> {
    let loader = ConfigLoader::new()
        // Nível 2 define concurrency e timeout
        .with_system_toml(
            "[download]\nconcurrency = 8\nretries = 10\n\n[network]\ntimeout_seconds = 60",
        )?
        // Nível 3 apenas altera concurrency
        .with_user_toml("[download]\nconcurrency = 16")?
        // Nível 6 env var apenas altera proxy e rate_limit
        .with_env_vars(vec![
            ("SAVOR_NETWORK_PROXY", "http://127.0.0.1:8080"),
            ("SAVOR_DOWNLOAD_RATE_LIMIT", "5M"),
        ])?;

    let cfg = loader.load()?;

    assert_eq!(cfg.download.concurrency, 16); // Usuário venceu Sistema
    assert_eq!(cfg.download.retries, 10); // Sistema preservado
    assert_eq!(cfg.download.rate_limit, "5M"); // Env adicionou rate_limit
    assert_eq!(cfg.network.timeout_seconds, 60); // Sistema preservado
    assert_eq!(cfg.network.proxy, "http://127.0.0.1:8080"); // Env adicionou proxy
    assert_eq!(cfg.media.backend, "ffmpeg"); // Default compilado

    Ok(())
}

#[test]
fn test_validation_runs_after_precedence_merge() -> Result<(), Box<dyn std::error::Error>> {
    // Se o nível 2 define concorrência inválida (0), mas o nível 7 corrige para 4, o load final deve ter sucesso
    let loader_corrected = ConfigLoader::new()
        .with_system_toml("[download]\nconcurrency = 0")?
        .with_cli_config(PartialConfig {
            download: Some(PartialDownloadConfig {
                concurrency: Some(4),
                ..Default::default()
            }),
            ..Default::default()
        });

    assert!(loader_corrected.load().is_ok());

    // Se o nível final tentar definir valor inválido (ex: timeout_seconds = 0), deve retornar erro de validação
    let loader_invalid = ConfigLoader::new().with_request_config(PartialConfig {
        network: Some(PartialNetworkConfig {
            timeout_seconds: Some(0),
            ..Default::default()
        }),
        ..Default::default()
    });

    let err = loader_invalid.load();
    assert!(
        matches!(err, Err(ConfigError::ValidationError { ref key, .. }) if key == "network.timeout_seconds")
    );

    Ok(())
}
