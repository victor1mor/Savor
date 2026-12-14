#![deny(unsafe_code)]

//! Sandbox para execução isolada de código JavaScript (JavaScriptRuntime).

pub mod runtime;
#[cfg(test)]
mod tests;

pub use runtime::QuickJsRuntime;

use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use savor_domain::errors::JsError;

/// Requisição de avaliação de código no sandbox JavaScript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsRequest {
    /// Código-fonte JavaScript a ser avaliado.
    pub script: String,
    /// Nome opcional de função global a invocar após carregar o script.
    pub function_name: Option<String>,
    /// Argumentos JSON a serem passados para a função.
    pub args: Vec<Value>,
    /// Limite máximo de tempo de execução.
    pub timeout: Option<Duration>,
}

impl JsRequest {
    /// Cria uma nova requisição para avaliar um script puro.
    pub fn eval(script: impl Into<String>) -> Self {
        Self {
            script: script.into(),
            function_name: None,
            args: Vec::new(),
            timeout: None,
        }
    }

    /// Cria uma requisição para invocar uma função com argumentos.
    pub fn call_function(
        script: impl Into<String>,
        function_name: impl Into<String>,
        args: Vec<Value>,
    ) -> Self {
        Self {
            script: script.into(),
            function_name: Some(function_name.into()),
            args,
            timeout: None,
        }
    }

    /// Define um tempo limite de execução.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

/// Valor retornado pela avaliação do sandbox JavaScript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JsValue(pub Value);

impl JsValue {
    /// Cria uma nova instância de `JsValue`.
    pub const fn new(value: Value) -> Self {
        Self(value)
    }

    /// Retorna a referência ao `serde_json::Value` interno.
    pub const fn as_value(&self) -> &Value {
        &self.0
    }
}

impl From<Value> for JsValue {
    fn from(val: Value) -> Self {
        Self(val)
    }
}

/// Contrato público soberano para o runtime de sandbox JavaScript do Savor.
#[async_trait]
pub trait JavaScriptRuntime: Send + Sync {
    /// Avalia o script JS especificado na requisição e devolve o resultado serializado.
    async fn evaluate(&self, request: JsRequest) -> Result<JsValue, JsError>;
}
