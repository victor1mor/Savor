//! DTOs de metadados e saúde da API v1.

use serde::{Deserialize, Serialize};

use crate::API_VERSION;

/// Resposta de `GET /v1/health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct HealthResponse {
    /// `ok`, `degraded` ou `down`.
    pub status: String,
    /// Versão do build.
    pub version: String,
    /// Versão da API.
    pub api_version: String,
    /// Estado do banco: `ok` ou `error`.
    pub database: String,
}

impl HealthResponse {
    pub fn ok(version: &str, db: &str) -> Self {
        Self {
            status: "ok".to_string(),
            version: version.to_string(),
            api_version: API_VERSION.to_string(),
            database: db.to_string(),
        }
    }
}

/// Resposta de `GET /v1/version`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct VersionResponse {
    pub name: String,
    pub version: String,
    pub api_version: String,
    /// Revisão de controle de versão (vazia em builds de desenvolvimento).
    pub revision: String,
}

/// Visão de um extractor registrado (`GET /v1/extractors`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ExtractorView {
    /// Identificador do extrator (ex.: `direct_url`).
    pub id: String,
    /// Nome legível.
    pub name: String,
    /// Plataforma atendida.
    pub platform: String,
    /// Descrição opcional e créditos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}
