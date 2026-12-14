#![deny(unsafe_code)]

//! Implementação mock de `HttpClient` para testes unitários e de integração sem IO de rede real.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use savor_domain::errors::{SavorError, SavorResult};

use crate::http_client::{HttpClient, HttpRequest, HttpResponse};

/// Cliente HTTP Mock configurável para gravação de requisições e reprodução de respostas.
#[derive(Debug, Clone)]
pub struct MockHttpClient {
    requests: Arc<Mutex<Vec<HttpRequest>>>,
    responses: Arc<Mutex<VecDeque<HttpResponse>>>,
    default_response: Arc<Mutex<Option<HttpResponse>>>,
}

impl Default for MockHttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl MockHttpClient {
    /// Cria uma nova instância de `MockHttpClient`.
    pub fn new() -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
            responses: Arc::new(Mutex::new(VecDeque::new())),
            default_response: Arc::new(Mutex::new(None)),
        }
    }

    /// Adiciona uma resposta à fila de respostas encadeadas.
    pub fn push_response(&self, response: HttpResponse) {
        if let Ok(mut resps) = self.responses.lock() {
            resps.push_back(response);
        }
    }

    /// Define a resposta padrão a ser retornada caso a fila esteja vazia.
    pub fn set_default_response(&self, response: HttpResponse) {
        if let Ok(mut def) = self.default_response.lock() {
            *def = Some(response);
        }
    }

    /// Retorna uma cópia de todas as requisições gravadas até o momento.
    pub fn recorded_requests(&self) -> Vec<HttpRequest> {
        self.requests
            .lock()
            .map(|reqs| reqs.clone())
            .unwrap_or_default()
    }

    /// Limpa o histórico de requisições gravadas.
    pub fn clear_requests(&self) {
        if let Ok(mut reqs) = self.requests.lock() {
            reqs.clear();
        }
    }
}

#[async_trait]
impl HttpClient for MockHttpClient {
    async fn send(&self, request: HttpRequest) -> SavorResult<HttpResponse> {
        if let Ok(mut reqs) = self.requests.lock() {
            reqs.push(request.clone());
        }

        if let Ok(mut resps) = self.responses.lock() {
            if let Some(resp) = resps.pop_front() {
                return Ok(resp);
            }
        }

        if let Ok(def) = self.default_response.lock() {
            if let Some(ref resp) = *def {
                return Ok(resp.clone());
            }
        }

        Err(SavorError::network(
            "MOCK_NO_RESPONSE",
            format!(
                "MockHttpClient: nenhuma resposta configurada para a requisição {}",
                request.url
            ),
        ))
    }
}
