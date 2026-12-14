#![deny(unsafe_code)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Testes de congelamento e validação de compatibilidade dos Schemas v1 e Migrations (S0195).
//!
//! Cobre:
//! 1. Banco de dados SQLite: integridade do schema v1, migrations aplicadas e idempotência.
//! 2. Configuração TOML: congelamento do config_version = 1 e framework de migração.
//! 3. Tipos e Contratos de API v1: estabilidade de DTOs, endpoints `/v1` e envelopes de eventos.

use savor_api_types::{
    CreateDownloadRequest, HealthResponse, VersionResponse, API_VERSION, API_VERSION_STRING,
};
use savor_config::{Config, ConfigError, ConfigMigrator, CURRENT_CONFIG_VERSION};
use savor_storage::sqlite::SqliteStorage;
use tempfile::tempdir;

#[test]
fn test_sqlite_v1_schema_freeze_and_migrations_integrity() {
    let temp_dir = tempdir().expect("Criar tempdir");
    let db_path = temp_dir.path().join("savor_v1_freeze.db");

    let storage = SqliteStorage::open(&db_path).expect("Abrir SQLite");
    let applied = storage.run_migrations().expect("Executar migrações v1");
    assert!(
        applied >= 2,
        "Pelo menos 2 migrações v1 devem ter sido aplicadas"
    );

    // Idempotência
    let reapplied = storage.run_migrations().expect("Re-executar migrações");
    assert_eq!(reapplied, 0, "Nenhuma nova migração deve ser aplicada");

    let versions = storage
        .applied_migrations()
        .expect("Listar migrações aplicadas");
    assert_eq!(versions, vec![1, 2, 3]); // additive checkpoint persistence migration

    let tables = storage.list_tables().expect("Listar tabelas");
    let expected_tables = vec![
        "archives",
        "artifacts",
        "content_hashes",
        "daemon_event_log",
        "extractor_cache",
        "extractor_health",
        "formats",
        "fragment_checkpoints",
        "job_dependencies",
        "jobs",
        "outbox_events",
        "plans",
        "requests",
        "resources",
        "schema_migrations",
        "transfer_checkpoints",
    ];

    for expected in expected_tables {
        assert!(
            tables.contains(&expected.to_string()),
            "Tabela congelada '{expected}' não encontrada no banco v1"
        );
    }
}

#[test]
fn test_config_v1_schema_freeze_and_migration() {
    assert_eq!(
        CURRENT_CONFIG_VERSION, 1,
        "Versão soberana de config deve ser 1"
    );

    let default_config = Config::default();
    assert_eq!(default_config.config_version, 1);

    // Validação de TOML v1 padrão
    let toml_str = r#"
config_version = 1

[download]
concurrency = 4
staging_dir = "/tmp/savor-staging"
destination_dir = "/tmp/savor-downloads"

[network]
user_agent = "Savor/1.0"
max_retries = 3

[storage]
database_path = "/tmp/savor.db"
"#;

    let migrator = ConfigMigrator::new();
    let res = migrator
        .dry_run(toml_str, "test_v1")
        .expect("Validar config v1");
    assert!(!res.migrated);
    assert_eq!(res.from_version, 1);
    assert_eq!(res.to_version, 1);

    // Validação de migração v0 -> v1
    let v0_str = r#"
[download]
concurrency = 8
"#;
    let v0_res = migrator
        .dry_run(v0_str, "test_v0")
        .expect("Migrar config v0");
    assert!(v0_res.migrated);
    assert_eq!(v0_res.from_version, 0);
    assert_eq!(v0_res.to_version, 1);
    assert!(v0_res.migrated_toml.contains("config_version = 1"));

    // Validação de rejeição de versão futura não suportada
    let future_str = "config_version = 99\n";
    let future_res = migrator.dry_run(future_str, "test_future");
    assert!(matches!(
        future_res,
        Err(ConfigError::UnsupportedVersion { .. })
    ));
}

#[test]
fn test_api_v1_contracts_and_schema_freeze() {
    assert_eq!(API_VERSION, "1");
    assert_eq!(API_VERSION_STRING, "v1");

    // Validação de DTOs v1 serializáveis
    let req = CreateDownloadRequest {
        urls: vec!["https://www.youtube.com/watch?v=dQw4w9WgXcQ".into()],
        format: Some("best".into()),
        output_dir: None,
        concurrency: Some(2),
    };
    req.validate().expect("DTO válido");
    let req_json = serde_json::to_string(&req).expect("Serializar CreateDownloadRequest");
    assert!(req_json.contains("dQw4w9WgXcQ"));

    let health = HealthResponse::ok("1.0.0", "ok");
    let health_json = serde_json::to_string(&health).expect("Serializar HealthResponse");
    assert!(health_json.contains("\"status\":\"ok\""));
    assert!(health_json.contains("\"version\":\"1.0.0\""));
    assert!(health_json.contains("\"api_version\":\"1\""));

    let version_info = VersionResponse {
        name: "savor".into(),
        version: "1.0.0".into(),
        api_version: API_VERSION.into(),
        revision: "stable".into(),
    };
    let version_json = serde_json::to_string(&version_info).expect("Serializar VersionResponse");
    assert!(version_json.contains("\"api_version\":\"1\""));
}
