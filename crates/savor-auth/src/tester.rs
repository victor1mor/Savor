#![deny(unsafe_code)]

//! Módulo de execução e verificação de testes de autenticação (`auth test`) e redação regressiva.

use std::fmt;

use savor_domain::errors::{SavorError, SavorResult};
use savor_domain::redaction::redact_url;
use savor_net::http_client::{HttpClient, HttpRequest};

use crate::provider::{AuthMode, AuthProvider};

/// Resultado do teste de verificação de autenticação contra um destino.
#[derive(Clone, PartialEq, Eq)]
pub struct AuthTestResult {
    /// Nome do perfil de autenticação testado, se aplicável.
    pub profile_name: Option<String>,
    /// URL testada (com parâmetros de consulta sensíveis redigidos).
    pub redacted_url: String,
    /// Código HTTP de status retornado pelo servidor.
    pub status_code: u16,
    /// Indica se o envio de credenciais foi aceito/aprovado pelo destino.
    pub authenticated: bool,
    /// Quantidade de credenciais (cookies ou headers) enviadas para esta URL.
    pub credentials_sent_count: usize,
    /// Lista apenas com os NOMES das credenciais/cookies enviadas (sem valores).
    pub credential_names: Vec<String>,
    /// Indica se o teste foi executado no modo anônimo.
    pub is_anonymous: bool,
    /// Resumo explicativo e sanitizado do resultado do teste.
    pub summary: String,
}

impl fmt::Debug for AuthTestResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthTestResult")
            .field("profile_name", &self.profile_name)
            .field("redacted_url", &self.redacted_url)
            .field("status_code", &self.status_code)
            .field("authenticated", &self.authenticated)
            .field("credentials_sent_count", &self.credentials_sent_count)
            .field("credential_names", &self.credential_names)
            .field("is_anonymous", &self.is_anonymous)
            .field("summary", &self.summary)
            .finish()
    }
}

impl fmt::Display for AuthTestResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.summary)
    }
}

/// Executor soberano para testes de verificação de autenticação.
#[derive(Debug, Clone, Default)]
pub struct AuthTester;

impl AuthTester {
    /// Cria uma nova instância do `AuthTester`.
    pub fn new() -> Self {
        Self
    }

    /// Executa o teste de verificação de autenticação utilizando um `AuthProvider` contra uma URL.
    pub async fn test_auth(
        &self,
        provider: &impl AuthProvider,
        url: &str,
        client: &impl HttpClient,
        profile_name: Option<&str>,
    ) -> SavorResult<AuthTestResult> {
        let clean_url = redact_url(url);

        // 1. Prepara requisição HTTP
        let mut request = HttpRequest::get(url);

        // 2. Extrai nomes de cookies a serem enviados
        let formatted_cookies = provider.cookies_for_url(url);
        let credential_names: Vec<String> = formatted_cookies
            .iter()
            .map(|cookie_str| {
                if let Some((name, _)) = cookie_str.split_once('=') {
                    name.trim().to_string()
                } else {
                    cookie_str.trim().to_string()
                }
            })
            .collect();
        let credentials_sent_count = credential_names.len();

        // 3. Aplica autenticação na requisição
        provider.apply_auth(&mut request)?;

        // 4. Executa requisição com o cliente HTTP fornecido
        let response = client.send(request).await?;
        let status_code = response.status_code;

        // 5. Avalia resultado de autenticação
        let is_anonymous = provider.is_anonymous();
        let authenticated = if is_anonymous {
            (200..400).contains(&status_code)
        } else {
            (200..400).contains(&status_code) && status_code != 401 && status_code != 403
        };

        // 6. Constrói resumo sanitizado (sem expor segredos)
        let profile_desc = match profile_name {
            Some(name) => format!("perfil '{name}'"),
            None => format!("provedor '{}'", provider.name()),
        };

        let summary = if authenticated {
            if is_anonymous {
                format!(
                    "Teste de autenticação anônima bem-sucedido em '{clean_url}' (HTTP {status_code})"
                )
            } else {
                let names_str = if credential_names.is_empty() {
                    "nenhuma chave especificada".to_string()
                } else {
                    credential_names.join(", ")
                };
                format!(
                    "Autenticação via {profile_desc} bem-sucedida em '{clean_url}' (HTTP {status_code}, {credentials_sent_count} cookie(s) enviado(s): {names_str})"
                )
            }
        } else {
            format!(
                "Falha de autenticação via {profile_desc} em '{clean_url}' (HTTP {status_code}, {credentials_sent_count} cookie(s) enviado(s))"
            )
        };

        Ok(AuthTestResult {
            profile_name: profile_name.map(|n| n.to_string()),
            redacted_url: clean_url,
            status_code,
            authenticated,
            credentials_sent_count,
            credential_names,
            is_anonymous,
            summary,
        })
    }

    /// Executa o teste de verificação de autenticação utilizando um `AuthMode`.
    pub async fn test_auth_mode(
        &self,
        auth_mode: &AuthMode,
        url: &str,
        client: &impl HttpClient,
        profile_name: Option<&str>,
    ) -> SavorResult<AuthTestResult> {
        self.test_auth(auth_mode, url, client, profile_name).await
    }
}

/// Verificador de redação regressiva para garantir a ausência total de vazamento de segredos.
#[derive(Debug, Clone, Copy, Default)]
pub struct AuthRedactionVerifier;

impl AuthRedactionVerifier {
    /// Verifica se o texto retornado por logs, `Debug`, `Display` ou diagnósticos
    /// não contém nenhum dos valores sensíveis/segredos fornecidos.
    pub fn verify_no_secrets(content: &str, known_secrets: &[&str]) -> SavorResult<()> {
        for secret in known_secrets {
            if secret.trim().is_empty() {
                continue;
            }
            if content.contains(secret) {
                return Err(SavorError::auth(
                    "AUTH_REDACTION_LEAK_DETECTED",
                    "Segredo ou valor confidencial de autenticação detectado em saída pública/log",
                ));
            }
        }
        Ok(())
    }
}
