#![deny(unsafe_code)]

//! S0195: congelamento do schema v1 do banco e upgrade a partir de um banco antigo real.
//!
//! `fixtures/storage/banco-7678457.sql` foi gravado pelo próprio código do commit
//! `7678457` (13/08/2026, migrations 1 e 2), rodado numa cópia antiga fora do
//! repositório e exportado com `sqlite3.iterdump()` do Python.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use savor_domain::errors::StorageError;
use savor_domain::ids::{JobId, WorkerId};
use savor_domain::job::{FragmentStatus, JobCheckpoint, JobState};
use savor_storage::migrations::INITIAL_MIGRATIONS;
use savor_storage::sqlite::SqliteStorage;
use savor_storage::{
    ArchiveRepository, DaemonEventRepository, JobRepository, OutboxRepository, PlanRepository,
    CURRENT_DB_SCHEMA_VERSION,
};
use tempfile::tempdir;

type TestResult = Result<(), Box<dyn Error>>;

const BANCO_ANTIGO: &str = include_str!("../../../fixtures/storage/banco-7678457.sql");

// Ids gravados no banco antigo (saída do gerador, ver a prova).
const JOB_FILA: &str = "e56b91c0-3aa6-4336-92f6-0d36127d4a42";
const JOB_PARCIAL: &str = "238581e8-b2e4-4f35-a7a2-79163d0ef281";
const JOB_HLS: &str = "04218acc-8963-4127-b8d5-d40fdb76392a";
const JOB_PRONTO: &str = "1ad919ee-e12e-4030-91d5-8d0ed2325e16";
const JOB_FALHA: &str = "0018310b-d61f-4142-bd2e-41ece97e66ff";

fn job_id(text: &str) -> Result<JobId, Box<dyn Error>> {
    Ok(JobId::from_str(text)?)
}

/// Esquema completo (tabelas e índices) como o SQLite guarda, para comparar bancos.
fn schema_of(storage: &SqliteStorage) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
    let conn = storage.raw_connection_lock()?;
    let mut stmt =
        conn.prepare("SELECT type, name, sql FROM sqlite_master WHERE sql IS NOT NULL")?;
    let rows = stmt.query_map([], |row| {
        let kind: String = row.get(0)?;
        let name: String = row.get(1)?;
        let sql: String = row.get(2)?;
        Ok((format!("{kind}:{name}"), sql))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (key, sql) = row?;
        out.insert(key, sql);
    }
    Ok(out)
}

fn render_migrations(count: usize) -> String {
    let mut text = String::new();
    for m in INITIAL_MIGRATIONS.iter().take(count) {
        text.push_str(&format!("-- migration {} {}\n", m.version, m.name));
        text.push_str(m.sql.trim());
        text.push_str("\n\n");
    }
    text
}

/// Lê um arquivo golden. Só cria quando ele ainda não existe e `SAVOR_GOLDEN_CRIAR=1`;
/// um golden que já existe nunca é reescrito pelo teste.
fn read_golden(path: &Path, current: &str) -> Result<String, Box<dyn Error>> {
    if !path.exists() && std::env::var("SAVOR_GOLDEN_CRIAR").as_deref() == Ok("1") {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, current)?;
    }
    Ok(std::fs::read_to_string(path)?.replace("\r\n", "\n"))
}

fn golden_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(name)
}

#[test]
fn migrations_do_schema_v1_estao_congeladas() -> TestResult {
    // As migrations 1 a 3 formam o schema v1. Editar qualquer uma quebra este teste:
    // mudança de banco entra como migration nova no fim da lista.
    let current = render_migrations(3);
    let golden = read_golden(&golden_path("migrations-v1.sql"), &current)?;
    assert_eq!(
        current, golden,
        "uma migration do schema v1 mudou; crie uma migration nova em vez de editar"
    );

    // Numeradas 1, 2, 3, ... sem buraco, e a constante acompanha a última.
    for (index, m) in INITIAL_MIGRATIONS.iter().enumerate() {
        assert_eq!(m.version as usize, index + 1, "migration fora de ordem");
    }
    assert_eq!(
        INITIAL_MIGRATIONS.last().map(|m| m.version),
        Some(CURRENT_DB_SCHEMA_VERSION)
    );
    Ok(())
}

#[tokio::test]
async fn banco_do_commit_7678457_atualiza_sem_perder_jobs() -> TestResult {
    let dir = tempdir()?;
    let path = dir.path().join("antigo.db");
    let storage = SqliteStorage::open(&path)?;
    {
        // O dump grava tabela por tabela em ordem alfabética; como no `sqlite3`,
        // a carga roda com as chaves estrangeiras desligadas e religa no fim.
        let conn = storage.raw_connection_lock()?;
        conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
        conn.execute_batch(&BANCO_ANTIGO.replace("\r\n", "\n"))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        let broken: i64 =
            conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })?;
        assert_eq!(broken, 0, "o banco antigo tem chave estrangeira quebrada");
    }
    assert!(storage.validate_pragmas()?.foreign_keys);

    // Antes: formato antigo de verdade (só 1 e 2, sem a coluna da migration 3).
    assert_eq!(storage.applied_migrations()?, vec![1, 2]);
    assert_eq!(storage.schema_version()?, 2);
    let old_schema = schema_of(&storage)?;
    let old_checkpoints = old_schema
        .get("table:transfer_checkpoints")
        .cloned()
        .unwrap_or_default();
    assert!(!old_checkpoints.contains("checkpoint_json"));

    // Upgrade.
    assert_eq!(storage.run_migrations()?, 1);
    assert_eq!(storage.applied_migrations()?, vec![1, 2, 3]);
    assert_eq!(storage.schema_version()?, CURRENT_DB_SCHEMA_VERSION);
    assert_eq!(storage.run_migrations()?, 0, "upgrade é idempotente");
    assert!(storage.integrity_check()?);

    // Mesmo esquema de um banco criado do zero hoje.
    let fresh = SqliteStorage::open_in_memory()?;
    fresh.run_migrations()?;
    assert_eq!(schema_of(&storage)?, schema_of(&fresh)?);

    // Os 5 jobs continuam lá, com estado, prioridade, tentativas e erro.
    let jobs = storage.list_jobs(100, 0).await?;
    assert_eq!(jobs.len(), 5);
    let by_id: BTreeMap<String, _> = jobs.iter().map(|j| (j.id.to_string(), j)).collect();
    assert_eq!(by_id[JOB_FILA].state, JobState::Queued);
    assert_eq!(by_id[JOB_PARCIAL].state, JobState::Queued);
    assert_eq!(by_id[JOB_HLS].state, JobState::Downloading);
    assert_eq!(by_id[JOB_HLS].priority, 10);
    assert_eq!(by_id[JOB_PRONTO].state, JobState::Completed);
    assert_eq!(by_id[JOB_FALHA].state, JobState::Failed);
    assert_eq!(by_id[JOB_FALHA].retry_count, 2);
    assert_eq!(by_id[JOB_FALHA].error_message.as_deref(), Some("HTTP_404"));

    // O plano de cada job ainda é lido.
    let plan = storage.get_plan(&by_id[JOB_PARCIAL].plan_id).await?;
    assert!(plan.is_some(), "plano do job parcial sumiu");

    // Checkpoint gravado sem checkpoint_json (formato antigo) é lido inteiro.
    let parcial = job_id(JOB_PARCIAL)?;
    let cp = storage
        .get_checkpoint(&parcial)
        .await?
        .ok_or("checkpoint antigo sumiu")?;
    assert_eq!(cp.bytes_downloaded, 1024);
    assert_eq!(cp.total_bytes, Some(4096));
    assert_eq!(cp.etag.as_deref(), Some("\"etag-s0195\""));
    assert_eq!(
        cp.last_modified.as_deref(),
        Some("Wed, 02 Dec 2026 10:00:00 GMT")
    );

    // Fragmentos do HLS, dependência, archive, outbox e log do daemon.
    let hls = job_id(JOB_HLS)?;
    let frags = storage.get_fragment_checkpoints(&hls).await?;
    let statuses: Vec<_> = frags.iter().map(|f| (f.sequence, f.status)).collect();
    assert_eq!(
        statuses,
        vec![
            (0, FragmentStatus::Completed),
            (1, FragmentStatus::Downloading),
            (2, FragmentStatus::Pending)
        ]
    );
    assert_eq!(
        storage.get_job_dependencies(&parcial).await?,
        vec![job_id(JOB_FILA)?]
    );
    assert!(storage.is_archived("direct_url", "pronto4").await?);
    let pronto = job_id(JOB_PRONTO)?;
    assert_eq!(storage.get_outbox_events(&pronto).await?.len(), 1);
    assert_eq!(storage.last_daemon_event_seq().await?, 1);
    assert_eq!(storage.get_daemon_events_after(0, 10).await?.len(), 1);

    // A fila volta a andar depois do upgrade: o lease do worker que "morreu"
    // venceu, o job volta para a fila e é pego de novo (prioridade 10 primeiro).
    assert_eq!(storage.recover_expired_leases().await?, 1);
    let leased = storage
        .lease_next(WorkerId::new(), Duration::from_secs(60))
        .await?
        .ok_or("nenhum job pego depois do upgrade")?;
    assert_eq!(leased.id, hls);

    // Checkpoint novo usa a coluna da migration 3 e convive com o antigo.
    storage
        .checkpoint(JobCheckpoint::new(parcial, 2048).with_total_bytes(4096))
        .await?;
    let cp = storage
        .get_checkpoint(&parcial)
        .await?
        .ok_or("checkpoint novo sumiu")?;
    assert_eq!(cp.bytes_downloaded, 2048);
    Ok(())
}

#[test]
fn banco_de_um_savor_mais_novo_e_recusado_sem_alterar() -> TestResult {
    let dir = tempdir()?;
    let path = dir.path().join("futuro.db");
    let storage = SqliteStorage::open(&path)?;
    storage.run_migrations()?;
    storage.raw_connection_lock()?.execute(
        "INSERT INTO schema_migrations (version, name, applied_at) VALUES (4, '0004_do_futuro', '0')",
        [],
    )?;
    let before = schema_of(&storage)?;

    let err = match storage.run_migrations() {
        Ok(n) => return Err(format!("banco do futuro foi aceito ({n} migrations)").into()),
        Err(e) => e,
    };
    assert!(matches!(err, StorageError::ValidationError(_)));
    let text = err.to_string();
    assert!(text.contains("Savor mais novo"), "{text}");
    assert!(text.contains("migration 4"), "{text}");
    assert!(text.contains("até a 3"), "{text}");
    assert!(text.contains("Nada foi alterado"), "{text}");

    assert_eq!(storage.applied_migrations()?, vec![1, 2, 3, 4]);
    assert_eq!(schema_of(&storage)?, before);
    Ok(())
}

#[test]
fn banco_vazio_tem_versao_zero_e_sobe_para_a_atual() -> TestResult {
    let storage = SqliteStorage::open_in_memory()?;
    assert_eq!(storage.schema_version()?, 0);
    assert_eq!(storage.run_migrations()?, INITIAL_MIGRATIONS.len());
    assert_eq!(storage.schema_version()?, CURRENT_DB_SCHEMA_VERSION);
    Ok(())
}
