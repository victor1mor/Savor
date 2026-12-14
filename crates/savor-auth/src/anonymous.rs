#![deny(unsafe_code)]

//! Implementação da autenticação anônima (`AnonymousAuth`).

use savor_domain::errors::SavorResult;
use savor_net::http_client::{HttpRequest, HttpResponse};

use crate::provider::AuthProvider;

/// Estrutura responsável pela gestão da autenticação anônima no Savor.
///
/// Em modo anônimo:
/// - Nenhum cookie é carregado, mantido em memória ou persistido em disco.
/// - Qualquer cabeçalho `Cookie` ou `Cookie2` injetado inadvertidamente é expurgado das requisições.
/// - Cabeçalhos `Set-Cookie` em respostas HTTP são completamente ignorados.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnonymousAuth;

impl AnonymousAuth {
    /// Cria uma nova instância de `AnonymousAuth`.
    pub fn new() -> Self {
        Self
    }
}

impl AuthProvider for AnonymousAuth {
    fn name(&self) -> &str {
        "anonymous"
    }

    fn apply_auth(&self, request: &mut HttpRequest) -> SavorResult<()> {
        // Assegura que nenhum cookie seja enviado na requisição anônima
        request.headers.remove("Cookie");
        request.headers.remove("Cookie2");
        Ok(())
    }

    fn process_response(&self, _response: &HttpResponse) -> SavorResult<()> {
        // Modo anônimo descarta qualquer tentativa de definição de cookie pela resposta
        Ok(())
    }

    fn cookies_for_url(&self, _url: &str) -> Vec<String> {
        Vec::new()
    }

    fn cookie_count(&self) -> usize {
        0
    }

    fn is_anonymous(&self) -> bool {
        true
    }
}
