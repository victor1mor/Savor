#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Testes de integração e validação das convenções de erro do Savor.

use savor_domain::errors::*;


#[test]
fn test_error_taxonomy_categories_count_and_formatting() {
    let categories = [
        ErrorCategory::Input,
        ErrorCategory::Config,
        ErrorCategory::Unsupported,
        ErrorCategory::Auth,
        ErrorCategory::Network,
        ErrorCategory::RateLimit,
        ErrorCategory::Extract,
        ErrorCategory::Format,
        ErrorCategory::Drm,
        ErrorCategory::Storage,
        ErrorCategory::Download,
        ErrorCategory::Integrity,
        ErrorCategory::Media,
        ErrorCategory::Plugin,
        ErrorCategory::Internal,
    ];

    assert_eq!(categories.len(), 15, "A taxonomia deve possuir exatamente 15 categorias normativas.");

    let expected_names = [
        "INPUT", "CONFIG", "UNSUPPORTED", "AUTH", "NETWORK",
        "RATE_LIMIT", "EXTRACT", "FORMAT", "DRM", "STORAGE",
        "DOWNLOAD", "INTEGRITY", "MEDIA", "PLUGIN", "INTERNAL",
    ];

    for (cat, expected) in categories.iter().zip(expected_names.iter()) {
        assert_eq!(cat.as_str(), *expected);
        assert_eq!(format!("{cat}"), *expected);
    }
}

#[test]
fn test_savor_error_construction_and_formatting() {
    let err = SavorError::new("SVR-ERR-INPUT-001", ErrorCategory::Input, "Parâmetro inválido")
        .with_retryable(true)
        .with_context("Campo 'url' está em formato incorreto");

    assert_eq!(err.code.as_str(), "SVR-ERR-INPUT-001");
    assert_eq!(err.category, ErrorCategory::Input);
    assert!(err.retryable);
    assert_eq!(err.user_message, "Parâmetro inválido");
    assert_eq!(err.technical_context.as_deref(), Some("Campo 'url' está em formato incorreto"));

    let formatted = format!("{err}");
    assert!(formatted.contains("[SVR-ERR-INPUT-001]"));
    assert!(formatted.contains("(INPUT)"));
    assert!(formatted.contains("Parâmetro inválido"));
}

#[test]
fn test_savor_result_alias() {
    fn successful_op() -> SavorResult<&'static str> {
        Ok("sucesso")
    }

    fn failing_op() -> SavorResult<&'static str> {
        Err(SavorError::new("SVR-ERR-NET-002", ErrorCategory::Network, "Timeout de rede"))
    }

    assert_eq!(successful_op().unwrap_or("falha"), "sucesso");
    assert!(failing_op().is_err());
}

#[test]
fn test_typed_subsystem_errors_from_core_error() {
    let base_err = SavorError::new("SVR-ERR-EXTRACT-010", ErrorCategory::Extract, "Falha de parser");
    let extract_err: ExtractError = ExtractError::from(base_err.clone());
    assert!(extract_err.to_string().contains("SVR-ERR-EXTRACT-010"));

    let download_err: DownloadError = DownloadError::from(base_err.clone());
    assert!(download_err.to_string().contains("SVR-ERR-EXTRACT-010"));

    let storage_err: StorageError = StorageError::from(base_err.clone());
    assert!(storage_err.to_string().contains("SVR-ERR-EXTRACT-010"));
}
