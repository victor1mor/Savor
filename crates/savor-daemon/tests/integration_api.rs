//! Testes de integração do daemon via HTTP real (reqwest blocking).
//!
//! Cobertura: health/version/extractors, criação de downloads, listagem,
//! detalhe, ações pause/cancel, validação de output roots, SSE com replay,
//! lock single-instance, bind ocupado e bind inseguro recusado.

#![allow(
    clippy::expect_used,
    clippy::field_reassign_with_default,
    clippy::panic
)]

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use savor_config::Config;
use savor_daemon::DaemonOptions;

const BASE: &str = "http://127.0.0.1";

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("savor-daemon-it-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("criar tempdir");
    dir
}

/// Porta livre no momento da chamada.
fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind efêmero");
    let port = listener.local_addr().expect("addr").port();
    drop(listener);
    port
}

fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("client")
}

struct DaemonHarness {
    port: u16,
    dir: PathBuf,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for DaemonHarness {
    fn drop(&mut self) {
        // ponytail: use the existing shutdown timer; joining costs up to 30s per
        // batch but prevents live daemon threads from racing process teardown.
        if let Some(handle) = self.handle.take() {
            let result = handle.join();
            if !std::thread::panicking() {
                result.expect("daemon thread shutdown");
            }
        }
    }
}

impl DaemonHarness {
    fn start(
        tag: &str,
        opts_mod: impl FnOnce(&mut DaemonOptions, &PathBuf) + Send + 'static,
    ) -> Self {
        let dir = tmp_dir(tag);
        let port = free_port();

        let mut opts = DaemonOptions::default();
        opts.config = Config::default();
        opts.bind_override = Some("127.0.0.1".to_string());
        opts.port_override = Some(port);
        opts.data_dir = Some(dir.join("run"));
        opts.storage_override = Some(format!("sqlite://{}", dir.join("savor.db").display()));
        opts.shutdown_after = Some(Duration::from_secs(30));
        opts_mod(&mut opts, &dir);

        let handle = std::thread::spawn(move || {
            savor_daemon::run_daemon(opts).expect("daemon lifecycle");
        });

        wait_health(port);

        Self {
            port,
            dir,
            handle: Some(handle),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{BASE}:{}{}", self.port, path)
    }
}

fn wait_health(port: u16) {
    let c = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .expect("client");
    let url = format!("{BASE}:{port}/v1/health");
    for _ in 0..60 {
        if c.get(&url)
            .send()
            .map(|r| r.status().is_success())
            .unwrap_or(false)
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    panic!("daemon não subiu em 15s");
}

// ---------------------------------------------------------------------------
// Testes
// ---------------------------------------------------------------------------

#[test]
fn test_health_version_and_extractors() {
    let h = DaemonHarness::start("health", |_, _| {});
    let c = client();

    let health: serde_json::Value = c
        .get(h.url("/v1/health"))
        .send()
        .expect("health")
        .json()
        .expect("json health");
    assert_eq!(health["status"], "ok");
    assert_eq!(health["database"], "ok");
    assert!(!health["version"].as_str().unwrap_or("").is_empty());
    assert_eq!(health["api_version"], "v1");

    let version: serde_json::Value = c
        .get(h.url("/v1/version"))
        .send()
        .expect("version")
        .json()
        .expect("json version");
    assert_eq!(version["name"], "savor-daemon");

    let extractors: serde_json::Value = c
        .get(h.url("/v1/extractors"))
        .send()
        .expect("extractors")
        .json()
        .expect("json extractors");
    let ids: Vec<&str> = extractors
        .as_array()
        .expect("array")
        .iter()
        .map(|e| e["id"].as_str().unwrap_or(""))
        .collect();
    assert!(ids.contains(&"direct_url"));
    assert_eq!(ids, vec!["direct_url"]);
}

#[test]
fn test_create_list_get_and_detail() {
    let h = DaemonHarness::start("create", |_, _| {});
    let c = client();

    let resp = c
        .post(h.url("/v1/downloads"))
        .json(&serde_json::json!({
            "urls": ["https://example.com/a.mp4", "https://example.com/b.mp4"],
            "format": "best",
        }))
        .send()
        .expect("post downloads");
    assert_eq!(resp.status(), reqwest::StatusCode::ACCEPTED);
    let created: serde_json::Value = resp.json().expect("json created");
    let downloads = created["downloads"].as_array().expect("downloads array");
    assert_eq!(downloads.len(), 2);
    let first_id = downloads[0]["id"].as_str().expect("id").to_string();
    assert_eq!(downloads[0]["status"], "queued");

    let list: serde_json::Value = c
        .get(h.url("/v1/downloads?limit=10&offset=0"))
        .send()
        .expect("list")
        .json()
        .expect("json list");
    assert_eq!(list["total"].as_u64().unwrap_or(0), 2);
    assert_eq!(list["downloads"].as_array().map(Vec::len).unwrap_or(0), 2);

    let detail: serde_json::Value = c
        .get(h.url(&format!("/v1/downloads/{first_id}")))
        .send()
        .expect("detail")
        .json()
        .expect("json detail");
    assert_eq!(detail["id"], first_id);
    // The worker may advance between POST and GET; validate the state, not its timing.
    assert!(
        serde_json::from_value::<savor_domain::job::JobState>(detail["status"].clone()).is_ok()
    );
    assert_eq!(detail["url"], "https://example.com/a.mp4");
    assert!(detail["created_at"].as_str().map(str::len).unwrap_or(0) > 0);
    assert!(detail["updated_at"].as_str().map(str::len).unwrap_or(0) > 0);
}

#[test]
fn test_validation_errors_are_stable() {
    let h = DaemonHarness::start("validate", |_, _| {});
    let c = client();

    let resp = c
        .post(h.url("/v1/downloads"))
        .json(&serde_json::json!({ "urls": ["not-a-url"] }))
        .send()
        .expect("post bad url");
    assert_eq!(resp.status(), reqwest::StatusCode::BAD_REQUEST);
    let body: serde_json::Value = resp.json().expect("json");
    assert_eq!(body["error"]["code"], "INVALID_URL");

    let resp = c
        .post(h.url("/v1/downloads"))
        .json(&serde_json::json!({ "urls": [] }))
        .send()
        .expect("post empty urls");
    assert_eq!(resp.status(), reqwest::StatusCode::BAD_REQUEST);
    let body: serde_json::Value = resp.json().expect("json");
    assert_eq!(body["error"]["code"], "INVALID_BODY");

    let resp = c
        .get(h.url("/v1/downloads/00000000-0000-4000-8000-000000000000"))
        .send()
        .expect("get missing");
    assert_eq!(resp.status(), reqwest::StatusCode::NOT_FOUND);
    let body: serde_json::Value = resp.json().expect("json");
    assert_eq!(body["error"]["code"], "NOT_FOUND");
}

#[test]
fn test_actions_pause_cancel_and_conflict() {
    let h = DaemonHarness::start("actions", |_, _| {});
    let c = client();

    let created: serde_json::Value = c
        .post(h.url("/v1/downloads"))
        .json(&serde_json::json!({ "urls": ["https://example.com/act.mp4"] }))
        .send()
        .expect("post")
        .json()
        .expect("json");
    let id = created["downloads"][0]["id"]
        .as_str()
        .expect("id")
        .to_string();

    let action: serde_json::Value = c
        .post(h.url(&format!("/v1/downloads/{id}/pause")))
        .send()
        .expect("pause")
        .json()
        .expect("json");
    assert_eq!(action["ok"], true);
    assert_eq!(action["status"], "paused");

    let resp = c
        .post(h.url(&format!("/v1/downloads/{id}/pause")))
        .send()
        .expect("pause again");
    assert_eq!(resp.status(), reqwest::StatusCode::CONFLICT);
    let body: serde_json::Value = resp.json().expect("json");
    assert_eq!(body["error"]["code"], "CONFLICT");

    let action: serde_json::Value = c
        .post(h.url(&format!("/v1/downloads/{id}/cancel")))
        .send()
        .expect("cancel")
        .json()
        .expect("json");
    assert_eq!(action["ok"], true);
    assert_eq!(action["status"], "cancelled");

    let resp = c
        .post(h.url(&format!("/v1/downloads/{id}/explode")))
        .send()
        .expect("weird action");
    assert_eq!(resp.status(), reqwest::StatusCode::NOT_FOUND);
}

#[test]
fn test_output_roots_allow_inside_and_deny_outside() {
    let h = DaemonHarness::start("roots", |opts, dir| {
        opts.config.daemon.output_roots = vec![dir.join("out").to_string_lossy().to_string()];
    });
    let c = client();

    let ok_resp = c
        .post(h.url("/v1/downloads"))
        .json(&serde_json::json!({
            "urls": ["https://example.com/r.mp4"],
            "output_dir": h.dir.join("out").to_string_lossy(),
        }))
        .send()
        .expect("post inside root");
    assert_eq!(ok_resp.status(), reqwest::StatusCode::ACCEPTED);

    let denied_resp = c
        .post(h.url("/v1/downloads"))
        .json(&serde_json::json!({
            "urls": ["https://example.com/r2.mp4"],
            "output_dir": h.dir.join("elsewhere").to_string_lossy(),
        }))
        .send()
        .expect("post outside root");
    assert_eq!(denied_resp.status(), reqwest::StatusCode::BAD_REQUEST);
    let body: serde_json::Value = denied_resp.json().expect("json");
    assert_eq!(body["error"]["code"], "OUTPUT_PATH_DENIED");
}

#[test]
fn test_events_sse_has_hello_and_replay() {
    let h = DaemonHarness::start("sse", |_, _| {});
    let c = client();

    c.post(h.url("/v1/downloads"))
        .json(&serde_json::json!({ "urls": ["https://example.com/sse.mp4"] }))
        .send()
        .expect("post for sse");

    let mut resp = c
        .get(h.url("/v1/events"))
        .header("accept", "text/event-stream")
        .header("last-event-id", "0")
        .send()
        .expect("sse connect");
    assert!(resp.status().is_success());

    // Lê o começo do stream até ver o replay ou estourar o timeout.
    let mut buf = Vec::with_capacity(65536);
    let start = std::time::Instant::now();
    while buf.len() < 65536 && start.elapsed() < Duration::from_secs(10) {
        let mut chunk = [0u8; 4096];
        let n = resp.read(&mut chunk).expect("read sse");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&buf);
        // hello vem primeiro e o replay (job_state_changed) logo em seguida.
        if text.contains("event: message") && text.contains("job_state_changed") {
            break;
        }
    }

    let text = String::from_utf8_lossy(&buf);
    assert!(text.contains("event: hello"), "sem hello: {text}");
    assert!(text.contains("job_state_changed"), "sem replay: {text}");
}

#[test]
fn test_lock_prevents_second_instance() {
    let dir = tmp_dir("lock2");
    let data_dir = dir.join("run");

    let mut opts = DaemonOptions::default();
    opts.config = Config::default();
    opts.bind_override = Some("127.0.0.1".to_string());
    opts.port_override = Some(free_port());
    opts.data_dir = Some(data_dir.clone());
    opts.storage_override = Some(format!("sqlite://{}", dir.join("db.sqlite").display()));

    let lock =
        savor_daemon::InstanceLock::acquire(&data_dir.join("daemon.lock")).expect("lock manual");
    let err = savor_daemon::run_daemon(opts).expect_err("daemon deve falhar com lock held");
    assert_eq!(err, savor_daemon::DaemonStartupError::AlreadyRunning);
    drop(lock);
}

#[test]
fn test_bind_failure_reports_error() {
    let dir = tmp_dir("bindfail");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();

    let mut opts = DaemonOptions::default();
    opts.config = Config::default();
    opts.bind_override = Some("127.0.0.1".to_string());
    opts.port_override = Some(port);
    opts.data_dir = Some(dir.join("run"));
    opts.storage_override = Some(format!("sqlite://{}", dir.join("db.sqlite").display()));
    opts.shutdown_after = Some(Duration::from_secs(30));

    let err = savor_daemon::run_daemon(opts).expect_err("bind deve falhar");
    assert!(matches!(err, savor_daemon::DaemonStartupError::Bind(_)));

    drop(listener);
}

#[test]
fn test_insecure_bound_refused_without_token() {
    let mut opts = DaemonOptions::default();
    opts.config = Config::default();
    opts.bind_override = Some("0.0.0.0".to_string());

    let err = savor_daemon::run_daemon(opts).expect_err("bind não-loopback sem token");
    assert!(matches!(
        err,
        savor_daemon::DaemonStartupError::ConfigInsecure(_)
    ));
}
#[test]
fn real_download_worker_completes_and_preserves_bytes() {
    use std::io::Write;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("origin");
    let origin = listener.local_addr().expect("origin address");
    let body = b"real daemon transfer bytes";
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("accept");
        let mut request = [0u8; 4096];
        assert!(socket.read(&mut request).expect("request") > 0);
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n", body.len()).expect("headers");
        socket.write_all(body).expect("body");
    });
    let h = DaemonHarness::start("real-worker", |opts, dir| {
        opts.config.network.ssrf_allow_private_ips = true;
        opts.config.daemon.output_roots = vec![dir.join("output").to_string_lossy().into()];
    });
    let c = client();
    let created: serde_json::Value = c
        .post(h.url("/v1/downloads"))
        .json(&serde_json::json!({"urls": [format!("http://{origin}/media.bin")]}))
        .send()
        .expect("submit")
        .error_for_status()
        .expect("accepted")
        .json()
        .expect("json");
    let id = created["downloads"][0]["id"].as_str().expect("job id");
    let mut completed = false;
    for _ in 0..100 {
        let detail: serde_json::Value = c
            .get(h.url(&format!("/v1/downloads/{id}")))
            .send()
            .expect("detail")
            .json()
            .expect("json");
        if detail["status"] == "completed" {
            completed = true;
            break;
        }
        assert_ne!(detail["status"], "failed", "{detail}");
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(completed, "worker did not complete");
    assert_eq!(
        std::fs::read(h.dir.join("output").join(format!("{id}.bin"))).expect("file"),
        body
    );
    server.join().expect("server");
}

#[test]
fn output_traversal_is_denied() {
    let h = DaemonHarness::start("traversal", |opts, dir| {
        opts.config.daemon.output_roots = vec![dir.join("allowed").to_string_lossy().into()];
    });
    let response = client().post(h.url("/v1/downloads"))
        .json(&serde_json::json!({"urls": ["https://example.com/video.mp4"], "output_dir": h.dir.join("allowed").join("..").join("outside").to_string_lossy()}))
        .send().expect("post");
    assert!(!response.status().is_success());
    assert!(!h.dir.join("outside").exists());
}

#[test]
fn token_exigido_em_toda_rota_menos_health() {
    const TOKEN: &str = "token-de-teste-9f2c";
    let d = DaemonHarness::start("token", |opts, _| {
        opts.config.daemon.token = TOKEN.to_string();
    });
    let c = client();
    let status = |path: &str, auth: Option<&str>| {
        let mut req = c.get(d.url(path));
        if let Some(auth) = auth {
            req = req.header("Authorization", auth);
        }
        req.send().expect("pedido").status()
    };
    assert_eq!(status("/v1/health", None), reqwest::StatusCode::OK);
    for path in [
        "/v1/downloads",
        "/v1/version",
        "/v1/extractors",
        "/v1/api-docs/openapi.json",
    ] {
        assert_eq!(
            status(path, None),
            reqwest::StatusCode::UNAUTHORIZED,
            "{path} sem token"
        );
        assert_eq!(
            status(path, Some("Bearer token-de-teste-9f2d")),
            reqwest::StatusCode::UNAUTHORIZED,
            "{path} com token errado"
        );
        assert_eq!(
            status(path, Some(TOKEN)),
            reqwest::StatusCode::UNAUTHORIZED,
            "{path} sem o prefixo Bearer"
        );
        assert_eq!(
            status(path, Some(&format!("Bearer {TOKEN}"))),
            reqwest::StatusCode::OK,
            "{path} com token certo"
        );
    }
    let criar = c
        .post(d.url("/v1/downloads"))
        .json(&serde_json::json!({"urls": ["http://127.0.0.1:9/x.bin"]}))
        .send()
        .expect("post");
    assert_eq!(
        criar.status(),
        reqwest::StatusCode::UNAUTHORIZED,
        "POST sem token"
    );
}

/// S0195b: o 401 usa o mesmo corpo de erro padrão das outras respostas de erro
/// (`{"error":{"code","message"}}`), com `WWW-Authenticate: Bearer`.
#[test]
fn resposta_401_usa_o_corpo_de_erro_padrao() {
    let d = DaemonHarness::start("token-401-corpo", |opts, _| {
        opts.config.daemon.token = "token-de-teste-401".to_string();
    });
    let resposta = client()
        .get(d.url("/v1/downloads"))
        .send()
        .expect("pedido sem token");
    assert_eq!(resposta.status(), reqwest::StatusCode::UNAUTHORIZED);
    assert_eq!(
        resposta
            .headers()
            .get(reqwest::header::WWW_AUTHENTICATE)
            .and_then(|v| v.to_str().ok()),
        Some("Bearer")
    );
    let corpo: serde_json::Value = resposta.json().expect("corpo JSON");
    // Todos os campos: só `error`, e dentro dele só `code` e `message` (sem `context`).
    assert_eq!(
        corpo,
        serde_json::json!({
            "error": {
                "code": "UNAUTHORIZED",
                "message": "token bearer ausente ou incorreto"
            }
        })
    );
    // E o corpo é lido pelo mesmo tipo das outras respostas de erro.
    let padrao: savor_api_types::ApiErrorBody =
        serde_json::from_value(corpo).expect("ApiErrorBody");
    assert_eq!(
        padrao,
        savor_api_types::ApiErrorBody::new("UNAUTHORIZED", "token bearer ausente ou incorreto")
    );
}

#[test]
fn token_lido_do_arquivo_e_arquivo_vazio_recusado() {
    let d = DaemonHarness::start("token-arquivo", |opts, dir| {
        std::fs::create_dir_all(dir).unwrap();
        let arquivo = dir.join("token.txt");
        std::fs::write(&arquivo, "token-do-arquivo-7a1\n").unwrap();
        opts.config.daemon.token_file = arquivo.display().to_string();
    });
    let c = client();
    let sem = c.get(d.url("/v1/downloads")).send().unwrap().status();
    let com = c
        .get(d.url("/v1/downloads"))
        .header("Authorization", "Bearer token-do-arquivo-7a1")
        .send()
        .unwrap()
        .status();
    assert_eq!(sem, reqwest::StatusCode::UNAUTHORIZED);
    assert_eq!(com, reqwest::StatusCode::OK);

    let vazio = tmp_dir("token-vazio");
    std::fs::create_dir_all(&vazio).unwrap();
    std::fs::write(vazio.join("token.txt"), "  \n").unwrap();
    let mut opts = DaemonOptions::default();
    opts.config = Config::default();
    opts.bind_override = Some("0.0.0.0".to_string());
    opts.config.daemon.token_file = vazio.join("token.txt").display().to_string();
    let err = savor_daemon::run_daemon(opts).expect_err("token_file vazio");
    assert!(matches!(
        err,
        savor_daemon::DaemonStartupError::ConfigInsecure(_)
    ));
}
