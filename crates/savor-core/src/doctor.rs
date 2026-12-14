#![deny(unsafe_code)]

//! Módulo de diagnóstico (`savor doctor`) e geração de bundles sanitizados.
//!
//! Fornece verificações operacionais e estruturais do ambiente, configuração,
//! integridade do banco de dados SQLite, ferramentas de mídia e saúde dos extractors.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use savor_config::Config;
use savor_domain::errors::{SavorError, SavorResult};
use savor_domain::redaction::Redactor;
use savor_storage::StorageMaintenance;

/// Status de uma verificação de diagnóstico.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckStatus {
    Ok,
    Warning,
    Error,
}

/// Categoria do diagnóstico.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckCategory {
    Environment,
    Config,
    Storage,
    Media,
    Extractors,
}

/// Verificação individual de diagnóstico.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticCheck {
    pub name: String,
    pub category: CheckCategory,
    pub status: CheckStatus,
    pub message: String,
    pub details: Option<String>,
}

/// Sumário geral da execução de diagnóstico.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorSummary {
    pub total_checks: usize,
    pub ok_count: usize,
    pub warning_count: usize,
    pub error_count: usize,
    pub is_healthy: bool,
}

/// Relatório consolidado de diagnóstico.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    pub timestamp: String,
    pub version: String,
    pub checks: Vec<DiagnosticCheck>,
    pub summary: DoctorSummary,
}

impl DoctorReport {
    /// Constrói um novo relatório a partir de uma lista de checagens.
    pub fn new(checks: Vec<DiagnosticCheck>) -> Self {
        let mut ok_count = 0;
        let mut warning_count = 0;
        let mut error_count = 0;

        for check in &checks {
            match check.status {
                CheckStatus::Ok => ok_count += 1,
                CheckStatus::Warning => warning_count += 1,
                CheckStatus::Error => error_count += 1,
            }
        }

        let total_checks = checks.len();
        let is_healthy = error_count == 0;

        Self {
            timestamp: "2026-07-22T00:00:00Z".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            checks,
            summary: DoctorSummary {
                total_checks,
                ok_count,
                warning_count,
                error_count,
                is_healthy,
            },
        }
    }
}

/// Pacote sanitizado de diagnóstico para suporte (`savor doctor --bundle`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticBundle {
    pub report: DoctorReport,
    pub redacted_config: Option<String>,
    pub logs_sample: Vec<String>,
}

impl DiagnosticBundle {
    /// Cria um novo `DiagnosticBundle` garantindo a sanitização estrita de todo dado sensível.
    pub fn new(report: DoctorReport, raw_config: Option<&str>, logs_sample: Vec<String>) -> Self {
        let redacted_config = raw_config.map(Redactor::redact_text);
        let sanitized_logs = logs_sample
            .into_iter()
            .map(|line| Redactor::redact_text(&line))
            .collect();

        // Sanitizar mensagens e detalhes do próprio relatório
        let sanitized_checks = report
            .checks
            .into_iter()
            .map(|mut check| {
                check.name = Redactor::redact_text(&check.name);
                check.message = Redactor::redact_text(&check.message);
                check.details = check.details.map(|d| Redactor::redact_text(&d));
                check
            })
            .collect();

        let sanitized_report = DoctorReport {
            checks: sanitized_checks,
            ..report
        };

        Self {
            report: sanitized_report,
            redacted_config,
            logs_sample: sanitized_logs,
        }
    }

    /// Serializa o pacote em formato JSON garantindo sanitização final sobre a string completa.
    pub fn to_json(&self) -> SavorResult<String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| {
            SavorError::internal(
                "DOCTOR_BUNDLE_ERROR",
                format!("Falha ao serializar bundle de diagnóstico: {e}"),
            )
        })?;
        Ok(Redactor::redact_text(&json))
    }

    /// Grava o pacote de diagnóstico sanitizado em um arquivo no caminho especificado.
    pub fn write_to_file(&self, output_path: &Path) -> SavorResult<PathBuf> {
        let json_content = self.to_json()?;
        if let Some(parent) = output_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(output_path, json_content).map_err(|e| {
            SavorError::storage(
                "DOCTOR_WRITE_ERROR",
                format!(
                    "Falha ao escrever bundle de diagnóstico em {}: {e}",
                    output_path.display()
                ),
            )
        })?;
        Ok(output_path.to_path_buf())
    }
}

/// Executor das checagens de diagnóstico do Savor.
#[derive(Debug, Default)]
pub struct DoctorRunner;

impl DoctorRunner {
    /// Executa as checagens de diagnóstico do ambiente de execução.
    pub fn check_environment() -> DiagnosticCheck {
        let os = std::env::consts::OS;
        let arch = std::env::consts::ARCH;
        DiagnosticCheck {
            name: "Ambiente do Sistema".to_string(),
            category: CheckCategory::Environment,
            status: CheckStatus::Ok,
            message: format!(
                "Savor v{} executando em {} ({})",
                env!("CARGO_PKG_VERSION"),
                os,
                arch
            ),
            details: None,
        }
    }

    /// Valida a configuração ativa do Savor.
    pub fn check_config(config: Option<&Config>) -> DiagnosticCheck {
        match config {
            Some(cfg) => {
                let base_path = &cfg.paths.base;
                let storage_url = &cfg.storage.url;

                DiagnosticCheck {
                    name: "Validação de Configuração".to_string(),
                    category: CheckCategory::Config,
                    status: CheckStatus::Ok,
                    message: "Configuração v1 carregada com sucesso".to_string(),
                    details: Some(Redactor::redact_text(&format!(
                        "Paths Base: {base_path}, Storage URL: {storage_url}"
                    ))),
                }
            }
            None => DiagnosticCheck {
                name: "Validação de Configuração".to_string(),
                category: CheckCategory::Config,
                status: CheckStatus::Warning,
                message: "Nenhuma configuração explícita fornecida; usando padrões".to_string(),
                details: None,
            },
        }
    }

    /// Executa verificação de integridade no armazenamento SQLite.
    pub async fn check_storage(storage: Option<&dyn StorageMaintenance>) -> DiagnosticCheck {
        match storage {
            Some(stg) => match stg.integrity_check().await {
                Ok(true) => DiagnosticCheck {
                    name: "Integridade do Banco de Dados".to_string(),
                    category: CheckCategory::Storage,
                    status: CheckStatus::Ok,
                    message: "PRAGMA integrity_check retornou ok".to_string(),
                    details: None,
                },
                Ok(false) => DiagnosticCheck {
                    name: "Integridade do Banco de Dados".to_string(),
                    category: CheckCategory::Storage,
                    status: CheckStatus::Error,
                    message: "PRAGMA integrity_check detectou corrupção".to_string(),
                    details: Some("O banco de dados SQLite necessita de manutenção".to_string()),
                },
                Err(e) => DiagnosticCheck {
                    name: "Integridade do Banco de Dados".to_string(),
                    category: CheckCategory::Storage,
                    status: CheckStatus::Error,
                    message: format!("Falha ao checar integridade: {e}"),
                    details: None,
                },
            },
            None => DiagnosticCheck {
                name: "Integridade do Banco de Dados".to_string(),
                category: CheckCategory::Storage,
                status: CheckStatus::Warning,
                message: "Storage não inicializado para diagnóstico de banco".to_string(),
                details: None,
            },
        }
    }

    /// Verifica a disponibilidade de ferramentas de mídia (ex: FFmpeg).
    pub fn check_media(ffmpeg_path: Option<&Path>) -> DiagnosticCheck {
        if let Some(path) = ffmpeg_path {
            if path.exists() {
                DiagnosticCheck {
                    name: "Ferramentas de Mídia (FFmpeg)".to_string(),
                    category: CheckCategory::Media,
                    status: CheckStatus::Ok,
                    message: format!("FFmpeg encontrado em {}", path.display()),
                    details: None,
                }
            } else {
                DiagnosticCheck {
                    name: "Ferramentas de Mídia (FFmpeg)".to_string(),
                    category: CheckCategory::Media,
                    status: CheckStatus::Warning,
                    message: format!(
                        "Caminho configurado para FFmpeg não existe: {}",
                        path.display()
                    ),
                    details: None,
                }
            }
        } else {
            DiagnosticCheck {
                name: "Ferramentas de Mídia (FFmpeg)".to_string(),
                category: CheckCategory::Media,
                status: CheckStatus::Warning,
                message: "FFmpeg não especificado no diagnóstico".to_string(),
                details: None,
            }
        }
    }

    /// Verifica o registro de extractors disponíveis.
    pub fn check_extractors(extractor_count: usize) -> DiagnosticCheck {
        DiagnosticCheck {
            name: "Saúde dos Extractors".to_string(),
            category: CheckCategory::Extractors,
            status: CheckStatus::Ok,
            message: format!("{extractor_count} extractors registrados e disponíveis"),
            details: None,
        }
    }

    /// Executa todas as checagens padrão e retorna o relatório consolidado.
    pub async fn run_full_diagnostics(
        config: Option<&Config>,
        storage: Option<&dyn StorageMaintenance>,
        ffmpeg_path: Option<&Path>,
        extractor_count: usize,
    ) -> DoctorReport {
        let mut checks = Vec::new();
        checks.push(Self::check_environment());
        checks.push(Self::check_config(config));
        checks.push(Self::check_storage(storage).await);
        checks.push(Self::check_media(ffmpeg_path));
        checks.push(Self::check_extractors(extractor_count));

        DoctorReport::new(checks)
    }
}
