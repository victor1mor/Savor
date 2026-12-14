#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::clone_on_copy
)]
#![deny(unsafe_code)]

use savor_config::Config;

use savor_core::doctor::{DiagnosticBundle, DoctorReport, DoctorRunner};
use savor_storage::SqliteStorage;
use savor_testkit::TestTempDir;
use std::fs;

#[tokio::test]
async fn test_doctor_full_diagnostics_run() {
    let temp_dir = TestTempDir::new().unwrap();
    let db_path = temp_dir.path().join("doctor_test.db");
    let storage = SqliteStorage::open(&db_path).unwrap();

    let config = Config::default();
    let report = DoctorRunner::run_full_diagnostics(Some(&config), Some(&storage), None, 5).await;

    assert_eq!(report.checks.len(), 5);
    assert!(report.summary.is_healthy);
    assert_eq!(report.summary.error_count, 0);
    assert_eq!(report.summary.ok_count, 4);
    assert_eq!(report.summary.warning_count, 1); // FFmpeg path None -> Warning
}

#[tokio::test]
async fn test_diagnostic_bundle_sanitizes_secrets() {
    let temp_dir = TestTempDir::new().unwrap();
    let bundle_path = temp_dir.path().join("bundle.json");

    let report = DoctorReport::new(vec![DoctorRunner::check_environment()]);

    let raw_config = r#"
[network]
user_agent = "Savor/1.0"
proxy = "http://admin:super_secret_password@proxy.example.com:8080"
auth_token = "secret_jwt_token_12345"
"#;

    let logs = vec![
        "2026-07-22 INFO Iniciando download com cookie: sessionid=secret_cookie_val_999; theme=dark".to_string(),
        "2026-07-22 ERROR Falha ao autenticar com token: bearer secret_bearer_token".to_string(),
    ];

    let bundle = DiagnosticBundle::new(report, Some(raw_config), logs);
    let json_output = bundle.to_json().unwrap();

    // Validar que nenhum segredo vazou no JSON final do bundle
    assert!(!json_output.contains("super_secret_password"));
    assert!(!json_output.contains("secret_jwt_token_12345"));
    assert!(!json_output.contains("secret_cookie_val_999"));
    assert!(!json_output.contains("secret_bearer_token"));

    // Validar presença de marcadores de redação
    assert!(json_output.contains("[REDIGIDO]"));

    // Gravar em disco e verificar conteúdo sanitizado
    let saved_path = bundle.write_to_file(&bundle_path).unwrap();
    assert!(saved_path.exists());

    let file_content = fs::read_to_string(&saved_path).unwrap();
    assert!(!file_content.contains("super_secret_password"));
    assert!(!file_content.contains("secret_jwt_token_12345"));
    assert!(file_content.contains("[REDIGIDO]"));
}
