//! Estrutura de erro padronizada da API v1.

use serde::{Deserialize, Serialize};

/// Detalhe de erro único com código estável e mensagem redigida.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ErrorDetail {
    /// Código estável do erro (ex: `INVALID_BODY`).
    pub code: String,
    /// Mensagem legível, sem segredos.
    pub message: String,
    /// Contexto adicional opcional (ex.: nome do campo inválido).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

/// Corpo padrão de erro de toda a API v1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ApiErrorBody {
    pub error: ErrorDetail,
}

impl ApiErrorBody {
    /// Cria um corpo de erro com código estável e mensagem.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            error: ErrorDetail {
                code: code.into(),
                message: message.into(),
                context: None,
            },
        }
    }

    /// Cria um corpo de erro com contexto adicional.
    pub fn with_context(
        code: impl Into<String>,
        message: impl Into<String>,
        context: impl Into<String>,
    ) -> Self {
        Self {
            error: ErrorDetail {
                code: code.into(),
                message: message.into(),
                context: Some(context.into()),
            },
        }
    }
}
