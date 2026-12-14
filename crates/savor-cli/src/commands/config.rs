use crate::cli::ConfigAction;
use crate::exit_codes;
use savor_config::Config;
use std::env;
use std::fs;
use std::path::PathBuf;

fn get_config_path() -> PathBuf {
    if let Ok(p) = env::var("SAVOR_CONFIG") {
        PathBuf::from(p)
    } else {
        PathBuf::from(env::var("HOME").unwrap_or_else(|_| ".".to_string()))
            .join(".config")
            .join("savor")
            .join("config.toml")
    }
}

pub async fn execute(action: ConfigAction, json: bool) {
    let path = get_config_path();
    let config = if path.exists() {
        let content = fs::read_to_string(&path).unwrap_or_default();
        Config::from_toml(&content).unwrap_or_else(|e| {
            exit_codes::exit_with_error(exit_codes::INVALID_USAGE, &e.to_string())
        })
    } else {
        Config::default()
    };

    match action {
        ConfigAction::Show => {
            if json {
                crate::json_out::print_object(serde_json::to_value(&config).unwrap_or_else(
                    |err| exit_codes::exit_with_error(exit_codes::INTERNAL_ERROR, &err.to_string()),
                ));
            } else {
                println!(
                    "{}",
                    config.to_toml().unwrap_or_else(|err| {
                        exit_codes::exit_with_error(exit_codes::INTERNAL_ERROR, &err.to_string())
                    })
                );
            }
        }
        ConfigAction::Validate => match config.validate() {
            Ok(_) => {
                if json {
                    crate::json_out::print_object(serde_json::json!({"valid": true}));
                } else {
                    println!("Configuração local é válida e segura.");
                }
            }
            Err(e) => {
                if json {
                    crate::json_out::print_object(
                        serde_json::json!({"valid": false, "error": e.to_string()}),
                    );
                    std::process::exit(exit_codes::INVALID_USAGE);
                } else {
                    exit_codes::exit_with_error(exit_codes::INVALID_USAGE, &e.to_string());
                }
            }
        },
        ConfigAction::Paths => {
            if json {
                crate::json_out::print_object(
                    serde_json::json!({"config_path": path.display().to_string(), "storage_url": config.storage.url}),
                );
            } else {
                println!("Config Path: {}", path.display());
                println!("DB Storage URL: {}", config.storage.url);
            }
        }
    }
}
