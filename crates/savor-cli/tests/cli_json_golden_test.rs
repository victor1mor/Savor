#![deny(unsafe_code)]

//! S0195: formato de TODAS as saídas `--json` da CLI congelado (v1).
//!
//! Roda o binário de verdade, sem internet: um servidor HTTP local serve a mídia
//! e a fila vem das linhas do banco real do commit `7678457`
//! (`fixtures/storage/banco-7678457.sql`). De cada saída guarda a FORMA (chaves e
//! tipos, não os valores) em `golden/cli-json-v1.json`.
//!
//! - Objetos: têm `schema_version` = `CLI_JSON_SCHEMA_VERSION` (hoje 1).
//! - Listas cruas (`queue list`, `extractor list`, `formats`, `auth list`): sem
//!   versão em v1; envolver em `{schema_version, data}` seria a v2.
//!
//! O golden nunca é reescrito pelo teste. Para criar o de uma versão nova:
//! `SAVOR_GOLDEN_CRIAR=1`. v1 é o primeiro congelamento (nada foi publicado antes).

use std::error::Error;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use savor_api_types::CLI_JSON_SCHEMA_VERSION;
use serde_json::{Map, Value};

type TestResult = Result<(), Box<dyn Error>>;

const BANCO_ANTIGO: &str = include_str!("../../../fixtures/storage/banco-7678457.sql");
const JOB_FILA: &str = "e56b91c0-3aa6-4336-92f6-0d36127d4a42";
const JOB_PARCIAL: &str = "238581e8-b2e4-4f35-a7a2-79163d0ef281";
const JOB_PRONTO: &str = "1ad919ee-e12e-4030-91d5-8d0ed2325e16";
const JOB_FALHA: &str = "0018310b-d61f-4142-bd2e-41ece97e66ff";

/// As saídas que são uma lista crua no topo (sem versão em v1).
const LISTAS_CRUAS: [&str; 4] = ["queue list", "extractor list", "formats", "auth list"];

/// Servidor HTTP local: qualquer caminho devolve um MP4 pequeno.
fn start_server() -> Result<String, Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    std::thread::spawn(move || {
        let body = b"S0195 midia local";
        for stream in listener.incoming() {
            let Ok(mut socket) = stream else { continue };
            let mut request = [0u8; 4096];
            if socket.read(&mut request).is_err() {
                continue;
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(head.as_bytes());
            let is_head = request.starts_with(b"HEAD");
            if !is_head {
                let _ = socket.write_all(body);
            }
        }
    });
    Ok(format!("http://{address}/s0195/midia.mp4"))
}

struct Cli {
    dir: PathBuf,
    db: PathBuf,
}

impl Cli {
    /// Roda `savor-cli <args> --json` e devolve cada linha do stdout já como JSON.
    fn run(&self, args: &[&str]) -> Result<Vec<Value>, Box<dyn Error>> {
        let output = Command::cargo_bin("savor-cli")?
            .current_dir(&self.dir)
            .env("SAVOR_STORAGE_URL", &self.db)
            .env("SAVOR_CONFIG", self.dir.join("nao-existe.toml"))
            .env("SAVOR_NETWORK_SSRF_ALLOW_PRIVATE_IPS", "true")
            .args(args)
            .arg("--json")
            .output()?;
        if !output.status.success() {
            return Err(format!(
                "{args:?} saiu com {:?}: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stderr)
            )
            .into());
        }
        let stdout = String::from_utf8(output.stdout)?;
        let mut lines = Vec::new();
        for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
            let value: Value = serde_json::from_str(line)
                .map_err(|e| format!("{args:?}: linha não é JSON ({e}): {line}"))?;
            lines.push(value);
        }
        if lines.is_empty() {
            return Err(format!("{args:?} não imprimiu JSON").into());
        }
        Ok(lines)
    }
}

/// Forma do JSON: as mesmas chaves, e o tipo no lugar de cada valor.
/// Numa lista, cada forma diferente dos itens uma vez, em ordem fixa (a ordem
/// dos itens não importa: `queue list` não garante ordem entre jobs da mesma hora).
fn shape(value: &Value) -> Value {
    match value {
        Value::Null => Value::from("null"),
        Value::Bool(_) => Value::from("bool"),
        Value::Number(_) => Value::from("number"),
        Value::String(_) => Value::from("string"),
        Value::Array(items) => {
            let distinct: std::collections::BTreeMap<String, Value> = items
                .iter()
                .map(shape)
                .map(|s| (s.to_string(), s))
                .collect();
            Value::Array(distinct.into_values().collect())
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), shape(item)))
                .collect(),
        ),
    }
}

fn golden_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(format!("cli-json-v{CLI_JSON_SCHEMA_VERSION}.json"))
}

/// Põe na fila do banco as linhas de requests, planos e jobs do banco antigo real.
async fn load_old_queue(db: &Path) -> TestResult {
    let client = savor::Savor::builder()
        .storage_url(db.to_string_lossy().to_string())
        .workers(false)
        .build()
        .await?;
    let conn = client.storage.raw_connection_lock()?;
    let rows: String = BANCO_ANTIGO
        .lines()
        .filter(|line| {
            line.starts_with("INSERT INTO \"requests\"")
                || line.starts_with("INSERT INTO \"plans\"")
                || line.starts_with("INSERT INTO \"jobs\"")
        })
        .map(|line| format!("{line}\n"))
        .collect();
    // O dump vem em ordem alfabética (jobs antes de plans): chaves estrangeiras
    // desligadas só durante a carga, como no `sqlite3`.
    conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
    conn.execute_batch(&rows)?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    Ok(())
}

#[tokio::test]
async fn todas_as_saidas_json_da_cli_batem_com_o_golden() -> TestResult {
    let temp = tempfile::tempdir()?;
    let url = start_server()?;
    let cli = Cli {
        dir: temp.path().to_path_buf(),
        db: temp.path().join("jobs.db"),
    };
    let output_dir = temp.path().join("saida");
    let output_dir = output_dir.to_string_lossy().to_string();
    let backup = temp.path().join("backup.db");
    let backup = backup.to_string_lossy().to_string();

    // Perfil de cookies inventado (nenhum segredo de verdade).
    let profiles = temp.path().join(".savor_profiles");
    std::fs::create_dir_all(&profiles)?;
    let cookies =
        "# Netscape HTTP Cookie File\n.example.com\tTRUE\t/\tFALSE\t0\tnome\tvalor-inventado\n";
    std::fs::write(profiles.join("teste.cookies.txt"), cookies)?;
    let cookies_file = temp.path().join("cookies.txt");
    std::fs::write(&cookies_file, cookies)?;
    let cookies_file = cookies_file.to_string_lossy().to_string();

    let mut outputs: Vec<(&str, Vec<Value>)> = vec![
        ("extractor list", cli.run(&["extractor", "list"])?),
        (
            "extractor show",
            cli.run(&["extractor", "show", "youtube"])?,
        ),
        ("extractor health", cli.run(&["extractor", "health"])?),
        ("config show", cli.run(&["config", "show"])?),
        ("config validate", cli.run(&["config", "validate"])?),
        ("config paths", cli.run(&["config", "paths"])?),
        ("doctor", cli.run(&["doctor"])?),
        ("db status", cli.run(&["db", "status"])?),
        ("db check", cli.run(&["db", "check"])?),
        ("db vacuum", cli.run(&["db", "vacuum"])?),
        ("db backup", cli.run(&["db", "backup", &backup])?),
        ("auth list", cli.run(&["auth", "list"])?),
        ("auth validate", cli.run(&["auth", "validate"])?),
        ("auth import", cli.run(&["auth", "import", &cookies_file])?),
        ("auth test", cli.run(&["auth", "test"])?),
        ("auth remove", cli.run(&["auth", "remove", "teste"])?),
        ("inspect", cli.run(&["inspect", &url])?),
        ("formats", cli.run(&["formats", &url])?),
        ("extractor test", cli.run(&["extractor", "test", &url])?),
        (
            "download --dry-run",
            cli.run(&["download", &url, "--dry-run"])?,
        ),
        (
            "download",
            cli.run(&["download", &url, "--output", &output_dir])?,
        ),
    ];

    // A fila do banco antigo, num banco só dela (sem workers: nada é baixado).
    let queue = Cli {
        dir: temp.path().to_path_buf(),
        db: temp.path().join("fila.db"),
    };
    load_old_queue(&queue.db).await?;
    outputs.push(("queue list", queue.run(&["queue", "list"])?));
    outputs.push(("queue show", queue.run(&["queue", "show", JOB_PRONTO])?));
    outputs.push(("queue pause", queue.run(&["queue", "pause", JOB_FILA])?));
    outputs.push(("queue resume", queue.run(&["queue", "resume", JOB_FILA])?));
    outputs.push((
        "queue cancel",
        queue.run(&["queue", "cancel", JOB_PARCIAL])?,
    ));
    outputs.push(("queue retry", queue.run(&["queue", "retry", JOB_FALHA])?));

    // Versão: todo objeto tem schema_version da constante; as 4 listas, não.
    let mut shapes = Map::new();
    for (name, lines) in &outputs {
        for line in lines {
            if LISTAS_CRUAS.contains(name) {
                assert!(line.is_array(), "{name}: era uma lista crua");
            } else {
                assert_eq!(
                    line.get("schema_version").and_then(Value::as_u64),
                    Some(u64::from(CLI_JSON_SCHEMA_VERSION)),
                    "{name}: sem schema_version = {CLI_JSON_SCHEMA_VERSION}: {line}"
                );
            }
        }
        shapes.insert(
            (*name).to_string(),
            Value::Array(lines.iter().map(shape).collect()),
        );
    }
    assert_eq!(CLI_JSON_SCHEMA_VERSION, 1);
    assert_eq!(
        outputs.len(),
        27,
        "toda saída --json da CLI entra no golden"
    );

    let current = Value::Object(shapes);
    let path = golden_path();
    if !path.exists() && std::env::var("SAVOR_GOLDEN_CRIAR").as_deref() == Ok("1") {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(
            &path,
            format!("{}\n", serde_json::to_string_pretty(&current)?),
        )?;
    }
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    assert_eq!(
        current, golden,
        "o formato do --json da CLI mudou. Não edite o golden: suba CLI_JSON_SCHEMA_VERSION."
    );
    Ok(())
}
