#![deny(unsafe_code)]

//! Camada HTTP da API v1 do daemon (axum 0.7).
//!
//! Rotas estáveis definidas em `23_DAEMON_E_HTTP_API.md`:
//! - `GET  /v1/health`, `GET /v1/version`, `GET /v1/extractors`
//! - `POST /v1/downloads`, `GET /v1/downloads`, `GET /v1/downloads/:id`
//! - `POST /v1/downloads/:id/:action` (pause|resume|cancel|retry)
//! - `GET  /v1/events` (SSE com replay via `Last-Event-ID`)

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{extract::DefaultBodyLimit, Json, Router};
use futures_util::stream::StreamExt;
use futures_util::Stream;
use serde::Deserialize;
use tokio_stream::wrappers::BroadcastStream;

use savor_api_types::error::ApiErrorBody;
use savor_api_types::event::{EventEnvelope, EventStreamHello};
use savor_api_types::meta::{ExtractorView, HealthResponse, VersionResponse};

use crate::core::{ApiJobAction, DaemonCore};
use crate::events::{event_to_envelope, REPLAY_LIMIT};

/// Query de paginação de `GET /v1/downloads`.
#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: Option<u32>,
}

/// Cliente para rate limiting por IP/fingerprint.
#[derive(Clone)]
pub struct RateLimiter {
    buckets: Arc<Mutex<HashMap<String, (Instant, u64)>>>,
    limit_per_minute: u64,
}

impl RateLimiter {
    pub fn new(limit_per_minute: u64) -> Self {
        Self {
            buckets: Arc::new(Mutex::new(HashMap::new())),
            limit_per_minute,
        }
    }

    /// Impede ou não a requisição do cliente (janela deslizante de 60s).
    pub fn allow(&self, client: &str) -> bool {
        let limit = self.limit_per_minute;
        if limit == 0 {
            return true;
        }
        let now = Instant::now();
        let mut buckets = match self.buckets.lock() {
            Ok(b) => b,
            Err(_) => return true,
        };
        let cutoff = now.checked_sub(Duration::from_secs(60)).unwrap_or(now);
        buckets.retain(|_, (t, _)| *t > cutoff);

        match buckets.get_mut(client) {
            Some((t, count)) if now.duration_since(*t) <= Duration::from_secs(60) => {
                *count += 1;
                *count <= limit
            }
            _ => {
                buckets.insert(client.to_string(), (now, 1));
                true
            }
        }
    }
}

/// Estado compartilhado do roteador.
#[derive(Clone)]
pub(crate) struct HttpState {
    pub core: DaemonCore,
    pub limiter: RateLimiter,
}

/// Contador global de requisições (instrumentação).
#[allow(dead_code)]
static GLOBAL_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Monta o roteador completo da API v1.
///
/// Bind não-loopback exige token — aqui protegemos também com limiter
/// de requisição no próprio roteador: o rate global nunca bloqueia (0).
pub fn build_router(core: DaemonCore) -> Router {
    let state = HttpState {
        core: core.clone(),
        limiter: RateLimiter::new(core.rate_limit_per_minute()),
    };

    let max_body = core.max_body_bytes();

    Router::new()
        .route("/v1/health", get(health))
        .route("/v1/version", get(version))
        .route("/v1/extractors", get(extractors))
        .route("/v1/events", get(events_sse))
        .route("/v1/downloads", post(create_download).get(list_downloads))
        .route("/v1/downloads/{id}", get(get_download))
        .route("/v1/downloads/{id}/{action}", post(job_action))
        .merge(
            utoipa_swagger_ui::SwaggerUi::new("/v1/swagger-ui")
                .url("/v1/api-docs/openapi.json", ApiDoc::openapi()),
        )
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            exigir_token,
        ))
        .layer(DefaultBodyLimit::max(max_body.max(1024)))
        .with_state(state)
}

/// Com token configurado, toda rota exige `Authorization: Bearer <token>`, menos `/v1/health`
/// (monitoramento). Sem token configurado, o daemon só sobe em loopback (`options.rs`).
async fn exigir_token(
    State(state): State<HttpState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let Some(esperado) = state.core.token() else {
        return next.run(request).await;
    };
    if request.uri().path() == "/v1/health" {
        return next.run(request).await;
    }
    let recebido = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|valor| valor.to_str().ok())
        .and_then(|valor| valor.strip_prefix("Bearer "));
    match recebido {
        Some(recebido) if mesmo_token(recebido.as_bytes(), esperado.as_bytes()) => {
            next.run(request).await
        }
        // Mesmo corpo de erro padrão das outras respostas (`ApiErrorBody`), com o cabeçalho
        // `WWW-Authenticate` que o 401 exige.
        _ => (
            StatusCode::UNAUTHORIZED,
            [(axum::http::header::WWW_AUTHENTICATE, "Bearer")],
            Json(ApiErrorBody::new(
                "UNAUTHORIZED",
                "token bearer ausente ou incorreto",
            )),
        )
            .into_response(),
    }
}

/// Comparação que não para no primeiro byte diferente (não vaza a posição pelo tempo).
fn mesmo_token(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn client_fingerprint(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').next().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "local".to_string())
}

#[utoipa::path(
    get,
    path = "/v1/health",
    responses(
        (status = 200, description = "Daemon health status", body = HealthResponse)
    )
)]
async fn health(State(state): State<HttpState>) -> impl IntoResponse {
    let (version, _) = state.core.version_summary();
    let db_status = match state.core.storage().integrity_check() {
        Ok(true) => "ok".to_string(),
        _ => "error".to_string(),
    };
    let status = if db_status == "ok" { "ok" } else { "degraded" };
    Json(HealthResponse {
        status: status.to_string(),
        version,
        api_version: savor_api_types::API_VERSION_STRING.to_string(),
        database: db_status,
    })
}

#[utoipa::path(
    get,
    path = "/v1/version",
    responses(
        (status = 200, description = "Daemon version information", body = VersionResponse),
        (status = 401, description = "Missing or wrong bearer token (only when a token is configured)", body = ApiErrorBody)
    )
)]
async fn version(State(state): State<HttpState>) -> impl IntoResponse {
    let (version, revision) = state.core.version_summary();
    Json(VersionResponse {
        name: "savor-daemon".to_string(),
        version,
        api_version: savor_api_types::API_VERSION_STRING.to_string(),
        revision,
    })
}

#[utoipa::path(
    get,
    path = "/v1/extractors",
    responses(
        (status = 200, description = "List of registered extractors", body = Vec<ExtractorView>),
        (status = 401, description = "Missing or wrong bearer token (only when a token is configured)", body = ApiErrorBody)
    )
)]
async fn extractors(State(state): State<HttpState>) -> impl IntoResponse {
    Json(state.core.extractors())
}

#[utoipa::path(
    post,
    path = "/v1/downloads",
    request_body = CreateDownloadRequest,
    responses(
        (status = 202, description = "Download request accepted", body = CreateDownloadResponse),
        (status = 400, description = "Invalid request", body = ApiErrorBody),
        (status = 401, description = "Missing or wrong bearer token (only when a token is configured)", body = ApiErrorBody),
        (status = 429, description = "Rate limited", body = ApiErrorBody)
    )
)]
async fn create_download(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Result<
        Json<savor_api_types::download::CreateDownloadRequest>,
        axum::extract::rejection::JsonRejection,
    >,
) -> Response {
    if !state.limiter.allow(&client_fingerprint(&headers)) {
        return err_response(
            StatusCode::TOO_MANY_REQUESTS,
            "RATE_LIMITED",
            "limite de requisições excedido",
        );
    }
    let req = match body {
        Ok(Json(req)) => req,
        Err(_) => {
            return err_response(
                StatusCode::BAD_REQUEST,
                "INVALID_BODY",
                "corpo deve ser um JSON válido de CreateDownloadRequest",
            )
        }
    };
    match state.core.create_downloads(&req).await {
        Ok(resp) => (StatusCode::ACCEPTED, Json(resp)).into_response(),
        Err(e) => err_response(e.http_status(), e.code(), e.message()),
    }
}

#[utoipa::path(
    get,
    path = "/v1/downloads",
    params(
        ("limit" = Option<u32>, Query, description = "Max items to return"),
        ("offset" = Option<u32>, Query, description = "Pagination offset")
    ),
    responses(
        (status = 200, description = "List of downloads", body = DownloadListResponse),
        (status = 401, description = "Missing or wrong bearer token (only when a token is configured)", body = ApiErrorBody),
        (status = 500, description = "Server error", body = ApiErrorBody)
    )
)]
async fn list_downloads(
    State(state): State<HttpState>,
    Query(query): Query<ListQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(50);
    let offset = query.offset.unwrap_or(0);
    match state.core.list_downloads(limit, offset).await {
        Ok(resp) => Json(resp).into_response(),
        Err(e) => err_response(e.http_status(), e.code(), e.message()),
    }
}

#[utoipa::path(
    get,
    path = "/v1/downloads/{id}",
    params(
        ("id" = String, Path, description = "Download ID")
    ),
    responses(
        (status = 200, description = "Download details", body = DownloadDetailView),
        (status = 401, description = "Missing or wrong bearer token (only when a token is configured)", body = ApiErrorBody),
        (status = 404, description = "Not found", body = ApiErrorBody)
    )
)]
async fn get_download(State(state): State<HttpState>, Path(id): Path<String>) -> Response {
    match state.core.get_download(&id).await {
        Ok(Some(detail)) => Json(detail).into_response(),
        Ok(None) => err_response(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            "download não encontrado",
        ),
        Err(e) => err_response(e.http_status(), e.code(), e.message()),
    }
}

#[utoipa::path(
    post,
    path = "/v1/downloads/{id}/{action}",
    params(
        ("id" = String, Path, description = "Download ID"),
        ("action" = String, Path, description = "Action to perform: pause, resume, cancel, retry")
    ),
    responses(
        (status = 200, description = "Action result", body = JobActionResponse),
        (status = 401, description = "Missing or wrong bearer token (only when a token is configured)", body = ApiErrorBody),
        (status = 404, description = "Not found or invalid action", body = ApiErrorBody)
    )
)]
async fn job_action(
    State(state): State<HttpState>,
    Path((id, action)): Path<(String, String)>,
) -> Response {
    let Some(action) = ApiJobAction::parse_route(&action) else {
        return err_response(StatusCode::NOT_FOUND, "NOT_FOUND", "ação desconhecida");
    };
    match state.core.job_action(&id, action).await {
        Ok(resp) => Json(resp).into_response(),
        Err(e) => err_response(e.http_status(), e.code(), e.message()),
    }
}

/// SSE: primeiro o replay (Last-Event-ID), depois o fluxo ao vivo.
#[utoipa::path(
    get,
    path = "/v1/events",
    responses(
        (status = 200, description = "Server Sent Events stream of EventEnvelope"),
        (status = 401, description = "Missing or wrong bearer token (only when a token is configured)", body = ApiErrorBody)
    )
)]
// axum 0.8: `Response` como erro de handler é o padrão do framework; o tamanho é o do próprio tipo.
#[allow(clippy::result_large_err)]
async fn events_sse(
    State(state): State<HttpState>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<SseEvent, Infallible>>>, Response> {
    let last_id = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0);

    let hello = EventStreamHello {
        api_version: savor_api_types::API_VERSION_STRING.to_string(),
        last_seq: state.core.bus.last_seq(),
    };

    let replay = match state
        .core
        .bus
        .replay_after(last_id, u64::from(REPLAY_LIMIT))
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return Err(err_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "EVENT_REPLAY",
                &format!("falha ao reler eventos: {e}"),
            ))
        }
    };

    let replay_stream =
        futures_util::stream::iter(replay.into_iter().map(move |(seq, envelope)| {
            Ok::<SseEvent, Infallible>(encode_envelope(seq, &envelope))
        }));

    let live_rx = state.core.bus.subscribe();
    let live_stream = BroadcastStream::new(live_rx).map(|item| {
        let (seq, ev) = match item {
            Ok(v) => v,
            Err(_) => return Ok::<SseEvent, Infallible>(SseEvent::default()),
        };
        Ok(encode_from_event(seq, &ev))
    });

    let combined = replay_stream.chain(live_stream);
    let hello_event = SseEvent::default()
        .event("hello")
        .json_data(&EventStreamHello {
            api_version: savor_api_types::API_VERSION_STRING.to_string(),
            last_seq: hello.last_seq,
        })
        .unwrap_or_default();

    // O primeiríssimo evento é o "hello" com o cursor atual.
    let with_hello = futures_util::stream::once(async move { Ok(hello_event) }).chain(combined);

    Ok(Sse::new(with_hello).keep_alive(KeepAlive::new().interval(Duration::from_secs(5))))
}

fn encode_envelope(seq: u64, envelope: &EventEnvelope) -> SseEvent {
    SseEvent::default()
        .event("message")
        .id(seq.to_string())
        .json_data(envelope)
        .unwrap_or_default()
}

fn encode_from_event(seq: u64, ev: &savor_domain::events::SavorEvent) -> SseEvent {
    let envelope = event_to_envelope(ev);
    encode_envelope(seq, &envelope)
}

/// Constrói uma resposta de erro com o corpo estável da API v1.
pub fn err_response(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(ApiErrorBody::new(code, message))).into_response()
}

#[cfg(test)]
mod tests {
    // os testes HTTP vivem em `tests/` dentro do crate; testes de unidade
    // ficam em módulos internos de cada arquivo.
}

use savor_api_types::download::*;
use savor_api_types::error::*;
use savor_api_types::event::*;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(
    paths(
        health,
        version,
        extractors,
        create_download,
        list_downloads,
        get_download,
        job_action,
        events_sse
    ),
    components(
        schemas(
            HealthResponse,
            VersionResponse,
            ExtractorView,
            CreateDownloadRequest,
            CreateDownloadResponse,
            DownloadView,
            DownloadListResponse,
            DownloadDetailView,
            JobActionResponse,
            DownloadErrorKind,
            ApiErrorBody,
            ErrorDetail,
            EventEnvelope,
            EventStreamHello,
            LastEventCursor
        )
    ),
    tags(
        (name = "savor", description = "Savor Daemon API v1")
    )
)]
pub struct ApiDoc;
