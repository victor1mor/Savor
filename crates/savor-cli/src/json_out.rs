//! Saída `--json` da CLI com versão (S0195).
//!
//! Toda saída `--json` que é um objeto passa por aqui e ganha `schema_version`
//! no topo, vindo só de `savor_api_types::CLI_JSON_SCHEMA_VERSION`. Quando o
//! objeto já tem um `schema_version` próprio (o `Job` em `queue show`, o
//! `health.json` em `extractor health`), o do topo passa a ser o da CLI; hoje
//! os dois valem 1. Listas cruas não têm versão em v1 (ver a constante).

use savor_api_types::CLI_JSON_SCHEMA_VERSION;
use serde_json::Value;

/// Põe `schema_version` no topo de um objeto JSON da CLI.
pub fn versioned(mut value: Value) -> Value {
    if let Value::Object(map) = &mut value {
        map.insert(
            "schema_version".to_string(),
            Value::from(CLI_JSON_SCHEMA_VERSION),
        );
    }
    value
}

/// Imprime um objeto JSON da CLI já com `schema_version`, numa linha.
pub fn print_object(value: Value) {
    println!("{}", versioned(value));
}
