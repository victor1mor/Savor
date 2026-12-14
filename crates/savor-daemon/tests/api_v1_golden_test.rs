#![deny(unsafe_code)]

//! S0195: formato da API v1 do daemon congelado em arquivos golden.
//!
//! - `golden/openapi-v<API_VERSION>.json`: o OpenAPI que o daemon serve em
//!   `/v1/api-docs/openapi.json` (sem o bloco `info`, que vem do Cargo.toml).
//! - `golden/exemplos-v<API_VERSION>.json`: um exemplo fixo de cada resposta e de
//!   cada tipo de evento do SSE, como sai no fio.
//!
//! O golden de uma versão nunca é reescrito pelo teste. Mudou o formato? O teste
//! quebra. O caminho é subir `API_VERSION` (novo arquivo golden), não editar o
//! antigo. Para criar o golden de uma versão nova: `SAVOR_GOLDEN_CRIAR=1`.
//! v1 é o primeiro congelamento (nada foi publicado antes).

use std::error::Error;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use savor_api_types::download::JobActionResponse;
use savor_api_types::{
    ApiErrorBody, CreateDownloadRequest, CreateDownloadResponse, DownloadDetailView,
    DownloadListResponse, DownloadView, EventStreamHello, ExtractorView, HealthResponse,
    LastEventCursor, VersionResponse, API_VERSION, API_VERSION_STRING,
};
use savor_daemon::events::event_to_envelope;
use savor_daemon::http::ApiDoc;
use savor_domain::events::{DomainEventPayload, SavorEvent, DEFAULT_EVENT_SCHEMA_VERSION};
use savor_domain::ids::{ArtifactId, EventId, JobId, PlanId, RequestId};
use savor_domain::job::JobState;
use serde_json::{json, Value};
use utoipa::OpenApi;

type TestResult = Result<(), Box<dyn Error>>;

fn golden_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(name)
}

/// Compara com o golden. Só cria o arquivo quando ele não existe e
/// `SAVOR_GOLDEN_CRIAR=1`; um golden existente nunca é reescrito.
fn assert_golden(name: &str, current: &Value) -> TestResult {
    let path = golden_path(name);
    let pretty = format!("{}\n", serde_json::to_string_pretty(current)?);
    if !path.exists() && std::env::var("SAVOR_GOLDEN_CRIAR").as_deref() == Ok("1") {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, &pretty)?;
    }
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    assert_eq!(
        current, &golden,
        "o formato da API v{API_VERSION} mudou ({name}). Não edite o golden: suba API_VERSION."
    );
    Ok(())
}

#[test]
fn versao_da_api_e_explicita() {
    assert_eq!(API_VERSION, "1");
    assert_eq!(API_VERSION_STRING, format!("v{API_VERSION}"));
    assert_eq!(HealthResponse::ok("x", "ok").api_version, API_VERSION);
    assert_eq!(DEFAULT_EVENT_SCHEMA_VERSION, 1);
}

#[test]
fn openapi_do_daemon_bate_com_o_golden() -> TestResult {
    let mut doc: Value = serde_json::from_str(&ApiDoc::openapi().to_json()?)?;
    // `info` vem do Cargo.toml (nome, versão do binário, descrição, licença): não é formato.
    if let Some(root) = doc.as_object_mut() {
        root.remove("info");
    }
    // Toda rota pública mora debaixo de /v<API_VERSION>.
    let paths = doc
        .get("paths")
        .and_then(Value::as_object)
        .ok_or("OpenAPI sem paths")?;
    for path in paths.keys() {
        assert!(
            path.starts_with(&format!("/{API_VERSION_STRING}/")),
            "{path}"
        );
    }
    assert_golden(&format!("openapi-v{API_VERSION}.json"), &doc)
}

fn evento(job: JobId, seq: u64, payload: DomainEventPayload) -> Result<Value, Box<dyn Error>> {
    let mut ev = SavorEvent::for_job(job, seq, "2026-12-02T12:00:00Z", payload);
    ev.event_id = EventId::from_str("00000000-0000-4000-8000-0000000000e1")?;
    Ok(serde_json::to_value(event_to_envelope(&ev))?)
}

#[test]
fn exemplos_de_resposta_e_evento_batem_com_o_golden() -> TestResult {
    let job = JobId::from_str("00000000-0000-4000-8000-000000000001")?;
    let plan = PlanId::from_str("00000000-0000-4000-8000-000000000002")?;
    let request = RequestId::from_str("00000000-0000-4000-8000-000000000003")?;
    let artifact = ArtifactId::from_str("00000000-0000-4000-8000-000000000004")?;
    let view = DownloadView {
        id: job.to_string(),
        url: "https://example.com/a.mp4".into(),
        status: "queued".into(),
    };

    let mut eventos = serde_json::Map::new();
    let payloads = vec![
        DomainEventPayload::RequestAccepted {
            request_id: request,
            canonical_url: "https://example.com/a.mp4".into(),
        },
        DomainEventPayload::ResourceResolved {
            request_id: request,
            platform: "direct_url".into(),
            content_id: "a".into(),
            title: Some("A".into()),
        },
        DomainEventPayload::PlanCreated {
            plan_id: plan,
            request_id: request,
        },
        DomainEventPayload::JobStateChanged {
            job_id: job,
            previous_state: JobState::Queued,
            new_state: JobState::Downloading,
        },
        DomainEventPayload::TransferProgressed {
            job_id: job,
            bytes_downloaded: 1024,
            total_bytes: Some(4096),
            speed_bps: Some(512),
            eta_seconds: Some(6),
            fragment_index: Some(1),
            total_fragments: Some(4),
            attempt: 1,
        },
        DomainEventPayload::ArtifactVerified {
            job_id: job,
            artifact_id: artifact,
            blake3_digest: "blake3:abc".into(),
        },
        DomainEventPayload::PostProcessStarted {
            job_id: job,
            operation: "merge".into(),
        },
        DomainEventPayload::PostProcessFinished {
            job_id: job,
            operation: "merge".into(),
        },
        DomainEventPayload::JobCompleted {
            job_id: job,
            artifact_ids: vec![artifact],
        },
        DomainEventPayload::JobFailed {
            job_id: job,
            error_code: "HTTP_404".into(),
            message: "não encontrado".into(),
        },
        DomainEventPayload::JobBlocked {
            job_id: job,
            reason: "DRM".into(),
        },
    ];
    for (index, payload) in payloads.into_iter().enumerate() {
        let name = payload.event_type().to_string();
        eventos.insert(name, evento(job, index as u64 + 1, payload)?);
    }

    let exemplos = json!({
        "health": HealthResponse::ok("1.0.0", "ok"),
        "version": VersionResponse {
            name: "savor".into(),
            version: "1.0.0".into(),
            api_version: API_VERSION.into(),
            revision: String::new(),
        },
        "extractor": ExtractorView {
            id: "direct_url".into(),
            name: "Direct URL".into(),
            platform: "direct_url".into(),
            description: None,
        },
        "create_download_request": CreateDownloadRequest {
            urls: vec!["https://example.com/a.mp4".into()],
            format: Some("best".into()),
            output_dir: None,
            concurrency: Some(2),
        },
        "create_download_response": CreateDownloadResponse {
            request_id: request.to_string(),
            downloads: vec![view.clone()],
        },
        "download_list": DownloadListResponse {
            downloads: vec![view],
            total: 1,
            limit: 50,
            offset: 0,
        },
        "download_detail": DownloadDetailView {
            id: job.to_string(),
            request_id: request.to_string(),
            plan_id: plan.to_string(),
            url: "https://example.com/a.mp4".into(),
            status: "failed".into(),
            priority: 0,
            retry_count: 2,
            error_message: Some("HTTP_404".into()),
            created_at: "2026-12-02T12:00:00Z".into(),
            updated_at: "2026-12-02T12:00:01Z".into(),
        },
        "job_action": JobActionResponse {
            id: job.to_string(),
            ok: true,
            status: "paused".into(),
        },
        "error": ApiErrorBody::with_context("INVALID_URL", "URL inválida", "urls[0]"),
        "event_stream_hello": EventStreamHello {
            api_version: API_VERSION.into(),
            last_seq: 7,
        },
        "last_event_cursor": LastEventCursor { last_seq: 7 },
        "eventos_sse": eventos,
    });

    // Todo envelope de evento carrega a versão do schema.
    for (name, envelope) in exemplos["eventos_sse"].as_object().ok_or("eventos")? {
        assert_eq!(envelope["schema_version"], 1, "{name}");
        assert_eq!(envelope["type"], name.as_str());
    }

    assert_golden(&format!("exemplos-v{API_VERSION}.json"), &exemplos)
}
