//! Adapter de banco de dados SQLite com controle de conexão, pragmas e migrações.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use rusqlite::Connection;
use savor_domain::errors::StorageError;
use savor_domain::events::SavorEvent;
use savor_domain::ids::{JobId, PlanId, RequestId, WorkerId};
use savor_domain::job::{
    FragmentCheckpoint, FragmentStatus, Job, JobCheckpoint, JobState, JobTransition,
};
use savor_domain::plan::DownloadPlan;
use savor_domain::request::DownloadRequest;
use savor_domain::resource::ResolvedResource;

use crate::migrations::{Migration, INITIAL_MIGRATIONS};
use crate::{ArchiveRecord, ArchiveRepository, HashRepository, JobRepository, StorageMaintenance};

/// Estado dos pragmas validados no banco SQLite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlitePragmasStatus {
    pub foreign_keys: bool,
    pub journal_mode: String,
    pub busy_timeout_ms: u32,
}

/// Gerenciador de conexão SQLite do Savor.
#[derive(Debug)]
pub struct SqliteStorage {
    conn: Mutex<Connection>,
}

impl SqliteStorage {
    /// Abre uma conexão SQLite com um arquivo local no caminho especificado.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let conn = Connection::open(path)
            .map_err(|e| StorageError::Database(format!("Falha ao abrir SQLite: {e}")))?;
        let storage = Self {
            conn: Mutex::new(conn),
        };
        storage.apply_pragmas()?;
        Ok(storage)
    }

    /// Abre uma conexão SQLite em memória para testes ou armazenamento efêmero.
    pub fn open_in_memory() -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory().map_err(|e| {
            StorageError::Database(format!("Falha ao abrir SQLite em memória: {e}"))
        })?;
        let storage = Self {
            conn: Mutex::new(conn),
        };
        storage.apply_pragmas()?;
        Ok(storage)
    }

    /// Retorna a trava de conexão SQLite para manipulação direta em testes ou operações internas.
    pub fn raw_connection_lock(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, Connection>, StorageError> {
        self.conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))
    }

    /// Aplica pragmas obrigatórios conforme diretriz 14_PERSISTENCIA_SQLITE.md.
    pub fn apply_pragmas(&self) -> Result<(), StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        conn.execute_batch(
            r#"
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            "#,
        )
        .map_err(|e| StorageError::Database(format!("Falha ao aplicar pragmas: {e}")))?;

        Ok(())
    }

    /// Valida e retorna o estado atual dos pragmas configurados na conexão.
    pub fn validate_pragmas(&self) -> Result<SqlitePragmasStatus, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let fk: i32 = conn
            .query_row("PRAGMA foreign_keys;", [], |row| row.get(0))
            .map_err(|e| StorageError::Database(format!("Erro ao consultar foreign_keys: {e}")))?;

        let j_mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
            .map_err(|e| StorageError::Database(format!("Erro ao consultar journal_mode: {e}")))?;

        let timeout: u32 = conn
            .query_row("PRAGMA busy_timeout;", [], |row| row.get(0))
            .map_err(|e| StorageError::Database(format!("Erro ao consultar busy_timeout: {e}")))?;

        Ok(SqlitePragmasStatus {
            foreign_keys: fk == 1,
            journal_mode: j_mode.to_lowercase(),
            busy_timeout_ms: timeout,
        })
    }

    /// Executa as migrações fornecidas que ainda não foram aplicadas ao banco de dados.
    ///
    /// Recusa, sem alterar nada, um banco gravado por um Savor mais novo
    /// (com uma migration que este binário não conhece).
    pub fn run_migrations(&self) -> Result<usize, StorageError> {
        self.refuse_unknown_migrations(INITIAL_MIGRATIONS)?;
        self.run_custom_migrations(INITIAL_MIGRATIONS)
    }

    /// Versão do banco aberto: a maior migration aplicada (0 se for um banco vazio).
    pub fn schema_version(&self) -> Result<u32, StorageError> {
        Ok(self
            .applied_migrations_if_any()?
            .into_iter()
            .max()
            .unwrap_or(0))
    }

    /// Lista as migrations aplicadas sem criar a tabela `schema_migrations` quando ela não existe.
    fn applied_migrations_if_any(&self) -> Result<Vec<u32>, StorageError> {
        let has_table = {
            let conn = self
                .conn
                .lock()
                .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
                    [],
                    |row| row.get(0),
                )
                .map_err(|e| {
                    StorageError::Database(format!("Erro ao procurar schema_migrations: {e}"))
                })?;
            count > 0
        };
        if has_table {
            self.applied_migrations()
        } else {
            Ok(Vec::new())
        }
    }

    /// Erro claro quando o banco tem migration que esta lista não conhece.
    fn refuse_unknown_migrations(&self, known: &[Migration]) -> Result<(), StorageError> {
        let newest_known = known.iter().map(|m| m.version).max().unwrap_or(0);
        for version in self.applied_migrations_if_any()? {
            if !known.iter().any(|m| m.version == version) {
                return Err(StorageError::ValidationError(format!(
                    "o banco foi gravado por um Savor mais novo: ele tem a migration {version}, \
                     e este Savor conhece só até a {newest_known}. Nada foi alterado. \
                     Atualize o Savor ou use um backup do banco."
                )));
            }
        }
        Ok(())
    }

    /// Executa uma lista customizada de migrações (utilizado em testes ou expansões de schema).
    pub fn run_custom_migrations(&self, migrations: &[Migration]) -> Result<usize, StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        // Garante que a tabela schema_migrations exista
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                applied_at TEXT NOT NULL
            );
            "#,
        )
        .map_err(|e| StorageError::Database(format!("Erro ao criar schema_migrations: {e}")))?;

        let mut applied_count = 0;

        for migration in migrations {
            let already_applied: bool = conn
                .query_row(
                    "SELECT COUNT(*) FROM schema_migrations WHERE version = ?1",
                    [migration.version],
                    |row| {
                        let count: i64 = row.get(0)?;
                        Ok(count > 0)
                    },
                )
                .map_err(|e| {
                    StorageError::Database(format!("Erro ao checar versão de migração: {e}"))
                })?;

            if !already_applied {
                let tx = conn.transaction().map_err(|e| {
                    StorageError::Database(format!("Erro ao iniciar transação: {e}"))
                })?;

                tx.execute_batch(migration.sql).map_err(|e| {
                    StorageError::Database(format!(
                        "Erro ao executar migração v{} ({}): {e}",
                        migration.version, migration.name
                    ))
                })?;

                let now_utc = format!(
                    "{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0)
                );

                tx.execute(
                    "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
                    rusqlite::params![migration.version, migration.name, now_utc],
                )
                .map_err(|e| {
                    StorageError::Database(format!(
                        "Erro ao registrar migração v{}: {e}",
                        migration.version
                    ))
                })?;

                tx.commit().map_err(|e| {
                    StorageError::Database(format!("Erro ao dar commit na migração: {e}"))
                })?;

                applied_count += 1;
            }
        }

        Ok(applied_count)
    }

    /// Retorna a lista das versões de migrações já aplicadas.
    pub fn applied_migrations(&self) -> Result<Vec<u32>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare("SELECT version FROM schema_migrations ORDER BY version ASC")
            .map_err(|e| {
                StorageError::Database(format!("Erro ao consultar schema_migrations: {e}"))
            })?;

        let versions_iter = stmt
            .query_map([], |row| {
                let v: u32 = row.get(0)?;
                Ok(v)
            })
            .map_err(|e| StorageError::Database(format!("Erro no iterador de versões: {e}")))?;

        let mut result = Vec::new();
        for version in versions_iter {
            let v = version
                .map_err(|e| StorageError::Database(format!("Erro de linha de versão: {e}")))?;
            result.push(v);
        }

        Ok(result)
    }

    /// Retorna a lista de tabelas de usuário existentes no banco de dados.
    pub fn list_tables(&self) -> Result<Vec<String>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name ASC")
            .map_err(|e| StorageError::Database(format!("Erro ao consultar sqlite_master: {e}")))?;

        let tables_iter = stmt
            .query_map([], |row| {
                let name: String = row.get(0)?;
                Ok(name)
            })
            .map_err(|e| StorageError::Database(format!("Erro no iterador de tabelas: {e}")))?;

        let mut result = Vec::new();
        for table in tables_iter {
            let t = table
                .map_err(|e| StorageError::Database(format!("Erro de linha de tabela: {e}")))?;
            result.push(t);
        }

        Ok(result)
    }

    /// Executa um backup quente e consistente do banco de dados SQLite para o caminho especificado.
    pub fn backup(&self, destination_path: impl AsRef<Path>) -> Result<(), StorageError> {
        let path = destination_path.as_ref();
        if path.exists() {
            std::fs::remove_file(path).map_err(|e| {
                StorageError::Database(format!(
                    "Falha ao remover arquivo de backup existente '{}': {e}",
                    path.display()
                ))
            })?;
        }
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let dest_str = path.to_str().ok_or_else(|| {
            StorageError::Database(format!(
                "Caminho de destino de backup inválido: '{}'",
                path.display()
            ))
        })?;

        conn.execute("VACUUM INTO ?", rusqlite::params![dest_str])
            .map_err(|e| StorageError::Database(format!("Falha ao executar VACUUM INTO: {e}")))?;

        Ok(())
    }

    /// Executa verificação de integridade no banco de dados SQLite (PRAGMA integrity_check).
    pub fn integrity_check(&self) -> Result<bool, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn.prepare("PRAGMA integrity_check;").map_err(|e| {
            StorageError::Database(format!("Falha ao preparar integrity_check: {e}"))
        })?;

        let rows = stmt
            .query_map([], |row| {
                let msg: String = row.get(0)?;
                Ok(msg)
            })
            .map_err(|e| {
                StorageError::Database(format!("Falha ao executar integrity_check: {e}"))
            })?;

        let mut results = Vec::new();
        for r in rows {
            let msg = r.map_err(|e| {
                StorageError::Database(format!("Erro ao ler linha de integrity_check: {e}"))
            })?;
            results.push(msg);
        }

        Ok(results.len() == 1 && results[0] == "ok")
    }

    /// Otimiza e desfragmenta o banco de dados SQLite executando VACUUM.
    pub fn vacuum(&self) -> Result<(), StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        conn.execute_batch("VACUUM;")
            .map_err(|e| StorageError::Database(format!("Falha ao executar VACUUM: {e}")))?;

        Ok(())
    }

    /// Persiste uma requisição, um plano e recursos em uma única transação SQLite atômica.
    pub fn save_request_plan_and_resources_tx(
        &self,
        request: &DownloadRequest,
        plan: &DownloadPlan,
        resources: &[ResolvedResource],
    ) -> Result<(), StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let now_utc = current_utc_timestamp();

        let primary_url = request.urls.first().map(|u| u.as_str()).unwrap_or("");
        let req_json = serde_json::to_string(request)
            .map_err(|e| StorageError::Database(format!("Erro ao serializar request: {e}")))?;

        tx.execute(
            "INSERT INTO requests (id, url, options_json, created_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET url = excluded.url, options_json = excluded.options_json",
            rusqlite::params![request.id.to_string(), primary_url, req_json, now_utc],
        )
        .map_err(|e| StorageError::Database(format!("Erro ao inserir request: {e}")))?;

        let plan_json = serde_json::to_string(plan)
            .map_err(|e| StorageError::Database(format!("Erro ao serializar plan: {e}")))?;

        tx.execute(
            "INSERT INTO plans (id, request_id, kind, created_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET kind = excluded.kind",
            rusqlite::params![plan.id.to_string(), plan.request_id.to_string(), plan_json, now_utc],
        )
        .map_err(|e| StorageError::Database(format!("Erro ao inserir plan: {e}")))?;

        for res in resources {
            let res_id = format!(
                "{}:{}:{}",
                res.identity.platform_id, res.identity.extractor_id, res.identity.content_id
            );
            let res_json = serde_json::to_string(res)
                .map_err(|e| StorageError::Database(format!("Erro ao serializar resource: {e}")))?;

            tx.execute(
                "INSERT OR REPLACE INTO resources (id, plan_id, extractor_id, resource_type, title, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    res_id,
                    plan.id.to_string(),
                    res.identity.extractor_id.to_string(),
                    res_json,
                    res.title,
                    now_utc
                ],
            )
            .map_err(|e| StorageError::Database(format!("Erro ao inserir resource: {e}")))?;

            for fmt in &res.formats {
                let fmt_db_id = format!("{}:{}", res_id, fmt.format_id);
                let fmt_json = serde_json::to_string(fmt).map_err(|e| {
                    StorageError::Database(format!("Erro ao serializar format: {e}"))
                })?;

                tx.execute(
                    "INSERT OR REPLACE INTO formats (id, resource_id, format_id, ext, quality_score, details_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    rusqlite::params![
                        fmt_db_id,
                        res_id,
                        fmt.format_id,
                        fmt.ext,
                        fmt.quality_score,
                        fmt_json,
                        now_utc
                    ],
                )
                .map_err(|e| StorageError::Database(format!("Erro ao inserir format: {e}")))?;
            }
        }

        tx.commit()
            .map_err(|e| StorageError::Database(format!("Erro ao dar commit na transação: {e}")))?;

        Ok(())
    }
}

fn current_utc_timestamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{now}")
}

#[async_trait::async_trait]
impl crate::RequestRepository for SqliteStorage {
    async fn save_request(&self, request: &DownloadRequest) -> Result<(), StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let now_utc = current_utc_timestamp();
        let primary_url = request.urls.first().map(|u| u.as_str()).unwrap_or("");
        let req_json = serde_json::to_string(request)
            .map_err(|e| StorageError::Database(format!("Erro ao serializar request: {e}")))?;

        tx.execute(
            "INSERT INTO requests (id, url, options_json, created_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET url = excluded.url, options_json = excluded.options_json",
            rusqlite::params![request.id.to_string(), primary_url, req_json, now_utc],
        )
        .map_err(|e| StorageError::Database(format!("Erro ao inserir request: {e}")))?;

        tx.commit()
            .map_err(|e| StorageError::Database(format!("Erro ao dar commit na transação: {e}")))?;

        Ok(())
    }

    async fn get_request(&self, id: &RequestId) -> Result<Option<DownloadRequest>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare("SELECT options_json FROM requests WHERE id = ?1")
            .map_err(|e| {
                StorageError::Database(format!("Erro ao preparar consulta de request: {e}"))
            })?;

        let mut rows = stmt.query([id.to_string()]).map_err(|e| {
            StorageError::Database(format!("Erro ao executar consulta de request: {e}"))
        })?;

        if let Some(row) = rows
            .next()
            .map_err(|e| StorageError::Database(format!("Erro ao ler linha de request: {e}")))?
        {
            let json_str: String = row.get(0).map_err(|e| {
                StorageError::Database(format!("Erro ao obter json do request: {e}"))
            })?;

            let req: DownloadRequest = serde_json::from_str(&json_str).map_err(|e| {
                StorageError::Database(format!("Erro ao deserializar request: {e}"))
            })?;

            Ok(Some(req))
        } else {
            Ok(None)
        }
    }

    async fn delete_request(&self, id: &RequestId) -> Result<bool, StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let rows_affected = tx
            .execute("DELETE FROM requests WHERE id = ?1", [id.to_string()])
            .map_err(|e| StorageError::Database(format!("Erro ao deletar request: {e}")))?;

        tx.commit()
            .map_err(|e| StorageError::Database(format!("Erro ao dar commit na deleção: {e}")))?;

        Ok(rows_affected > 0)
    }
}

#[async_trait::async_trait]
impl crate::PlanRepository for SqliteStorage {
    async fn save_plan(&self, plan: &DownloadPlan) -> Result<(), StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let now_utc = current_utc_timestamp();
        let plan_json = serde_json::to_string(plan)
            .map_err(|e| StorageError::Database(format!("Erro ao serializar plan: {e}")))?;

        tx.execute(
            "INSERT INTO plans (id, request_id, kind, created_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET kind = excluded.kind",
            rusqlite::params![plan.id.to_string(), plan.request_id.to_string(), plan_json, now_utc],
        )
        .map_err(|e| StorageError::Database(format!("Erro ao inserir plan: {e}")))?;

        tx.commit()
            .map_err(|e| StorageError::Database(format!("Erro ao dar commit na transação: {e}")))?;

        Ok(())
    }

    async fn get_plan(&self, id: &PlanId) -> Result<Option<DownloadPlan>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare("SELECT kind FROM plans WHERE id = ?1")
            .map_err(|e| {
                StorageError::Database(format!("Erro ao preparar consulta de plan: {e}"))
            })?;

        let mut rows = stmt.query([id.to_string()]).map_err(|e| {
            StorageError::Database(format!("Erro ao executar consulta de plan: {e}"))
        })?;

        if let Some(row) = rows
            .next()
            .map_err(|e| StorageError::Database(format!("Erro ao ler linha de plan: {e}")))?
        {
            let json_str: String = row
                .get(0)
                .map_err(|e| StorageError::Database(format!("Erro ao obter json do plan: {e}")))?;

            let plan: DownloadPlan = serde_json::from_str(&json_str)
                .map_err(|e| StorageError::Database(format!("Erro ao deserializar plan: {e}")))?;

            Ok(Some(plan))
        } else {
            Ok(None)
        }
    }

    async fn get_plans_by_request(
        &self,
        request_id: &RequestId,
    ) -> Result<Vec<DownloadPlan>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare("SELECT kind FROM plans WHERE request_id = ?1 ORDER BY created_at ASC")
            .map_err(|e| {
                StorageError::Database(format!(
                    "Erro ao preparar consulta de plans por request: {e}"
                ))
            })?;

        let rows = stmt
            .query_map([request_id.to_string()], |row| {
                let json_str: String = row.get(0)?;
                Ok(json_str)
            })
            .map_err(|e| StorageError::Database(format!("Erro no query_map de plans: {e}")))?;

        let mut result = Vec::new();
        for r in rows {
            let json_str =
                r.map_err(|e| StorageError::Database(format!("Erro ao ler linha de plan: {e}")))?;
            let plan: DownloadPlan = serde_json::from_str(&json_str)
                .map_err(|e| StorageError::Database(format!("Erro ao deserializar plan: {e}")))?;
            result.push(plan);
        }

        Ok(result)
    }

    async fn delete_plan(&self, id: &PlanId) -> Result<bool, StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let rows_affected = tx
            .execute("DELETE FROM plans WHERE id = ?1", [id.to_string()])
            .map_err(|e| StorageError::Database(format!("Erro ao deletar plan: {e}")))?;

        tx.commit().map_err(|e| {
            StorageError::Database(format!("Erro ao dar commit na deleção de plan: {e}"))
        })?;

        Ok(rows_affected > 0)
    }
}

#[async_trait::async_trait]
impl crate::ResourceRepository for SqliteStorage {
    async fn save_resource(
        &self,
        plan_id: &PlanId,
        resource: &ResolvedResource,
    ) -> Result<(), StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let now_utc = current_utc_timestamp();
        let res_id = format!(
            "{}:{}:{}",
            resource.identity.platform_id,
            resource.identity.extractor_id,
            resource.identity.content_id
        );
        let res_json = serde_json::to_string(resource)
            .map_err(|e| StorageError::Database(format!("Erro ao serializar resource: {e}")))?;

        tx.execute(
            "INSERT OR REPLACE INTO resources (id, plan_id, extractor_id, resource_type, title, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                res_id,
                plan_id.to_string(),
                resource.identity.extractor_id.to_string(),
                res_json,
                resource.title,
                now_utc
            ],
        )
        .map_err(|e| StorageError::Database(format!("Erro ao inserir resource: {e}")))?;

        for fmt in &resource.formats {
            let fmt_db_id = format!("{}:{}", res_id, fmt.format_id);
            let fmt_json = serde_json::to_string(fmt)
                .map_err(|e| StorageError::Database(format!("Erro ao serializar format: {e}")))?;

            tx.execute(
                "INSERT OR REPLACE INTO formats (id, resource_id, format_id, ext, quality_score, details_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![
                    fmt_db_id,
                    res_id,
                    fmt.format_id,
                    fmt.ext,
                    fmt.quality_score,
                    fmt_json,
                    now_utc
                ],
            )
            .map_err(|e| StorageError::Database(format!("Erro ao inserir format: {e}")))?;
        }

        tx.commit()
            .map_err(|e| StorageError::Database(format!("Erro ao dar commit na transação: {e}")))?;

        Ok(())
    }

    async fn get_resources_by_plan(
        &self,
        plan_id: &PlanId,
    ) -> Result<Vec<ResolvedResource>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare(
                "SELECT resource_type FROM resources WHERE plan_id = ?1 ORDER BY created_at ASC",
            )
            .map_err(|e| {
                StorageError::Database(format!(
                    "Erro ao preparar consulta de resources por plan: {e}"
                ))
            })?;

        let rows = stmt
            .query_map([plan_id.to_string()], |row| {
                let json_str: String = row.get(0)?;
                Ok(json_str)
            })
            .map_err(|e| StorageError::Database(format!("Erro no query_map de resources: {e}")))?;

        let mut result = Vec::new();
        for r in rows {
            let json_str = r.map_err(|e| {
                StorageError::Database(format!("Erro ao ler linha de resource: {e}"))
            })?;
            let resource: ResolvedResource = serde_json::from_str(&json_str).map_err(|e| {
                StorageError::Database(format!("Erro ao deserializar resource: {e}"))
            })?;
            result.push(resource);
        }

        Ok(result)
    }

    async fn delete_resource(&self, id: &str) -> Result<bool, StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let rows_affected = tx
            .execute("DELETE FROM resources WHERE id = ?1", [id])
            .map_err(|e| StorageError::Database(format!("Erro ao deletar resource: {e}")))?;

        tx.commit().map_err(|e| {
            StorageError::Database(format!("Erro ao dar commit na deleção de resource: {e}"))
        })?;

        Ok(rows_affected > 0)
    }
}

#[async_trait::async_trait]
impl crate::JobRepository for SqliteStorage {
    async fn save_job(&self, job: &Job) -> Result<(), StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let now_utc = current_utc_timestamp();
        let state_str = job.state.to_string();

        tx.execute(
            "INSERT INTO jobs (id, plan_id, kind, state, priority, attempt, last_error_code, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT(id) DO UPDATE SET state = excluded.state, priority = excluded.priority, attempt = excluded.attempt, last_error_code = excluded.last_error_code, updated_at = excluded.updated_at",
            rusqlite::params![
                job.id.to_string(),
                job.plan_id.to_string(),
                "job",
                state_str,
                job.priority,
                job.retry_count,
                job.error_message,
                now_utc,
                now_utc
            ],
        )
        .map_err(|e| StorageError::Database(format!("Erro ao inserir job: {e}")))?;

        tx.commit().map_err(|e| {
            StorageError::Database(format!("Erro ao dar commit na transação de job: {e}"))
        })?;

        Ok(())
    }

    async fn get_job(&self, id: &JobId) -> Result<Option<Job>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare("SELECT id, plan_id, state, priority, attempt, last_error_code FROM jobs WHERE id = ?1")
            .map_err(|e| StorageError::Database(format!("Erro ao preparar consulta de job: {e}")))?;

        let mut rows = stmt.query([id.to_string()]).map_err(|e| {
            StorageError::Database(format!("Erro ao executar consulta de job: {e}"))
        })?;

        if let Some(row) = rows
            .next()
            .map_err(|e| StorageError::Database(format!("Erro ao ler linha de job: {e}")))?
        {
            let id_str: String = row
                .get(0)
                .map_err(|e| StorageError::Database(e.to_string()))?;
            let plan_id_str: String = row
                .get(1)
                .map_err(|e| StorageError::Database(e.to_string()))?;
            let state_str: String = row
                .get(2)
                .map_err(|e| StorageError::Database(e.to_string()))?;
            let priority: i32 = row
                .get(3)
                .map_err(|e| StorageError::Database(e.to_string()))?;
            let attempt: u32 = row
                .get(4)
                .map_err(|e| StorageError::Database(e.to_string()))?;
            let last_error_code: Option<String> = row
                .get(5)
                .map_err(|e| StorageError::Database(e.to_string()))?;

            let job_id = JobId::parse(&id_str)
                .map_err(|e| StorageError::Database(format!("Erro ao parsear JobId: {e}")))?;
            let plan_id = PlanId::parse(&plan_id_str)
                .map_err(|e| StorageError::Database(format!("Erro ao parsear PlanId: {e}")))?;
            let state: JobState =
                serde_json::from_str(&format!("\"{state_str}\"")).map_err(|e| {
                    StorageError::Database(format!("Erro ao deserializar JobState: {e}"))
                })?;

            Ok(Some(Job {
                schema_version: savor_domain::job::DEFAULT_JOB_SCHEMA_VERSION,
                id: job_id,
                plan_id,
                state,
                priority,
                retry_count: attempt,
                error_message: last_error_code,
            }))
        } else {
            Ok(None)
        }
    }

    async fn get_jobs_by_plan(&self, plan_id: &PlanId) -> Result<Vec<Job>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare("SELECT id, plan_id, state, priority, attempt, last_error_code FROM jobs WHERE plan_id = ?1 ORDER BY created_at ASC")
            .map_err(|e| StorageError::Database(format!("Erro ao preparar consulta de jobs por plan: {e}")))?;

        let rows = stmt
            .query_map([plan_id.to_string()], |row| {
                let id_str: String = row.get(0)?;
                let plan_id_str: String = row.get(1)?;
                let state_str: String = row.get(2)?;
                let priority: i32 = row.get(3)?;
                let attempt: u32 = row.get(4)?;
                let last_error_code: Option<String> = row.get(5)?;
                Ok((
                    id_str,
                    plan_id_str,
                    state_str,
                    priority,
                    attempt,
                    last_error_code,
                ))
            })
            .map_err(|e| StorageError::Database(format!("Erro no query_map de jobs: {e}")))?;

        let mut result = Vec::new();
        for r in rows {
            let (id_str, plan_id_str, state_str, priority, attempt, last_error_code) =
                r.map_err(|e| StorageError::Database(format!("Erro ao ler linha de job: {e}")))?;

            let job_id = JobId::parse(&id_str)
                .map_err(|e| StorageError::Database(format!("Erro ao parsear JobId: {e}")))?;
            let p_id = PlanId::parse(&plan_id_str)
                .map_err(|e| StorageError::Database(format!("Erro ao parsear PlanId: {e}")))?;
            let state: JobState =
                serde_json::from_str(&format!("\"{state_str}\"")).map_err(|e| {
                    StorageError::Database(format!("Erro ao deserializar JobState: {e}"))
                })?;

            result.push(Job {
                schema_version: savor_domain::job::DEFAULT_JOB_SCHEMA_VERSION,
                id: job_id,
                plan_id: p_id,
                state,
                priority,
                retry_count: attempt,
                error_message: last_error_code,
            });
        }

        Ok(result)
    }

    async fn list_jobs(&self, limit: u32, offset: u32) -> Result<Vec<Job>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let safe_limit = limit.clamp(1, 500);
        let mut stmt = conn
            .prepare(
                "SELECT id, plan_id, state, priority, attempt, last_error_code FROM jobs
                 ORDER BY created_at ASC LIMIT ?1 OFFSET ?2",
            )
            .map_err(|e| {
                StorageError::Database(format!("Erro ao preparar consulta de lista de jobs: {e}"))
            })?;

        let rows = stmt
            .query_map(rusqlite::params![safe_limit, offset], |row| {
                let id_str: String = row.get(0)?;
                let plan_id_str: String = row.get(1)?;
                let state_str: String = row.get(2)?;
                let priority: i32 = row.get(3)?;
                let attempt: u32 = row.get(4)?;
                let last_error_code: Option<String> = row.get(5)?;
                Ok((
                    id_str,
                    plan_id_str,
                    state_str,
                    priority,
                    attempt,
                    last_error_code,
                ))
            })
            .map_err(|e| StorageError::Database(format!("Erro no query_map de jobs: {e}")))?;

        let mut result = Vec::new();
        for r in rows {
            let (id_str, plan_id_str, state_str, priority, attempt, last_error_code) =
                r.map_err(|e| StorageError::Database(format!("Erro ao ler linha de job: {e}")))?;

            let job_id = JobId::parse(&id_str)
                .map_err(|e| StorageError::Database(format!("Erro ao parsear JobId: {e}")))?;
            let p_id = PlanId::parse(&plan_id_str)
                .map_err(|e| StorageError::Database(format!("Erro ao parsear PlanId: {e}")))?;
            let state: JobState =
                serde_json::from_str(&format!("\"{state_str}\"")).map_err(|e| {
                    StorageError::Database(format!("Erro ao deserializar JobState: {e}"))
                })?;

            result.push(Job {
                schema_version: savor_domain::job::DEFAULT_JOB_SCHEMA_VERSION,
                id: job_id,
                plan_id: p_id,
                state,
                priority,
                retry_count: attempt,
                error_message: last_error_code,
            });
        }

        Ok(result)
    }

    async fn create_plan(&self, plan: &DownloadPlan) -> Result<(), StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let now_utc = current_utc_timestamp();
        let plan_json = serde_json::to_string(plan)
            .map_err(|e| StorageError::Database(format!("Erro ao serializar plan: {e}")))?;

        tx.execute(
            "INSERT INTO plans (id, request_id, kind, created_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET kind = excluded.kind",
            rusqlite::params![plan.id.to_string(), plan.request_id.to_string(), plan_json, now_utc],
        )
        .map_err(|e| StorageError::Database(format!("Erro ao inserir plan: {e}")))?;

        let initial_job = Job::new(plan.id);
        let state_str = initial_job.state.to_string();

        tx.execute(
            "INSERT OR IGNORE INTO jobs (id, plan_id, kind, state, priority, attempt, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                initial_job.id.to_string(),
                initial_job.plan_id.to_string(),
                "job",
                state_str,
                initial_job.priority,
                initial_job.retry_count,
                now_utc,
                now_utc
            ],
        )
        .map_err(|e| StorageError::Database(format!("Erro ao inserir job inicial do plano: {e}")))?;

        tx.commit().map_err(|e| {
            StorageError::Database(format!("Erro ao dar commit na transação do plano: {e}"))
        })?;

        Ok(())
    }

    async fn lease_next_with_aging(
        &self,
        worker: WorkerId,
        ttl: Duration,
        aging_policy: savor_domain::job::AgingPolicy,
    ) -> Result<Option<Job>, StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let expires_secs = now_secs + ttl.as_secs();
        let now_str = format!("{now_secs}");
        let expires_str = format!("{expires_secs}");

        let candidate = if aging_policy.is_enabled() {
            let select_sql = r#"
                SELECT id, plan_id, state, priority, attempt, last_error_code
                FROM jobs
                WHERE (
                    (state IN ('queued', 'waiting', 'retry_wait', 'downloading', 'verifying', 'committing'))
                    AND (lease_owner IS NULL OR lease_expires_at < ?1)
                )
                AND (not_before IS NULL OR not_before <= ?1)
                AND NOT EXISTS (
                    SELECT 1 FROM job_dependencies d
                    JOIN jobs dep ON dep.id = d.depends_on_job_id
                    WHERE d.job_id = jobs.id AND dep.state != 'completed'
                )
                ORDER BY (
                    priority + MIN(
                        CAST((?1 - CAST(created_at AS INTEGER)) / ?2 AS INTEGER),
                        ?3
                    )
                ) DESC, created_at ASC
                LIMIT 1
            "#;

            let mut stmt = tx.prepare(select_sql).map_err(|e| {
                StorageError::Database(format!("Erro ao preparar select de lease com aging: {e}"))
            })?;

            let mut rows = stmt
                .query(rusqlite::params![
                    now_str,
                    aging_policy.seconds_per_priority_boost,
                    aging_policy.max_priority_boost
                ])
                .map_err(|e| {
                    StorageError::Database(format!("Erro ao consultar candidatos de lease: {e}"))
                })?;

            if let Some(row) = rows.next().map_err(|e| {
                StorageError::Database(format!("Erro ao ler candidato de lease: {e}"))
            })? {
                let id_str: String = row
                    .get(0)
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                let plan_id_str: String = row
                    .get(1)
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                let state_str: String = row
                    .get(2)
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                let priority: i32 = row
                    .get(3)
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                let attempt: u32 = row
                    .get(4)
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                let last_error_code: Option<String> = row
                    .get(5)
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                Some((
                    id_str,
                    plan_id_str,
                    state_str,
                    priority,
                    attempt,
                    last_error_code,
                ))
            } else {
                None
            }
        } else {
            let select_sql = r#"
                SELECT id, plan_id, state, priority, attempt, last_error_code
                FROM jobs
                WHERE (
                    (state IN ('queued', 'waiting', 'retry_wait', 'downloading', 'verifying', 'committing'))
                    AND (lease_owner IS NULL OR lease_expires_at < ?1)
                )
                AND (not_before IS NULL OR not_before <= ?1)
                AND NOT EXISTS (
                    SELECT 1 FROM job_dependencies d
                    JOIN jobs dep ON dep.id = d.depends_on_job_id
                    WHERE d.job_id = jobs.id AND dep.state != 'completed'
                )
                ORDER BY priority DESC, created_at ASC
                LIMIT 1
            "#;

            let mut stmt = tx.prepare(select_sql).map_err(|e| {
                StorageError::Database(format!("Erro ao preparar select de lease: {e}"))
            })?;

            let mut rows = stmt.query([&now_str]).map_err(|e| {
                StorageError::Database(format!("Erro ao consultar candidatos de lease: {e}"))
            })?;

            if let Some(row) = rows.next().map_err(|e| {
                StorageError::Database(format!("Erro ao ler candidato de lease: {e}"))
            })? {
                let id_str: String = row
                    .get(0)
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                let plan_id_str: String = row
                    .get(1)
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                let state_str: String = row
                    .get(2)
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                let priority: i32 = row
                    .get(3)
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                let attempt: u32 = row
                    .get(4)
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                let last_error_code: Option<String> = row
                    .get(5)
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                Some((
                    id_str,
                    plan_id_str,
                    state_str,
                    priority,
                    attempt,
                    last_error_code,
                ))
            } else {
                None
            }
        };

        if let Some((id_str, plan_id_str, current_state_str, priority, attempt, last_error_code)) =
            candidate
        {
            let next_state = JobState::Downloading;
            let next_state_str = next_state.to_string();

            let rows_affected = tx
                .execute(
                    r#"
                    UPDATE jobs
                    SET state = ?1,
                        lease_owner = ?2,
                        lease_expires_at = ?3,
                        updated_at = ?4
                    WHERE id = ?5 AND state = ?6 AND (lease_owner IS NULL OR lease_expires_at < ?4)
                    "#,
                    rusqlite::params![
                        &next_state_str,
                        worker.to_string(),
                        &expires_str,
                        &now_str,
                        &id_str,
                        &current_state_str
                    ],
                )
                .map_err(|e| {
                    StorageError::Database(format!("Erro ao atualizar lease de job: {e}"))
                })?;

            if rows_affected > 0 {
                tx.commit()
                    .map_err(|e| StorageError::Database(format!("Erro ao commitar lease: {e}")))?;

                let job_id = JobId::parse(&id_str)
                    .map_err(|e| StorageError::Database(format!("Erro ao parsear JobId: {e}")))?;
                let plan_id = PlanId::parse(&plan_id_str)
                    .map_err(|e| StorageError::Database(format!("Erro ao parsear PlanId: {e}")))?;

                return Ok(Some(Job {
                    schema_version: savor_domain::job::DEFAULT_JOB_SCHEMA_VERSION,
                    id: job_id,
                    plan_id,
                    state: next_state,
                    priority,
                    retry_count: attempt,
                    error_message: last_error_code,
                }));
            }
        }

        tx.commit()
            .map_err(|e| StorageError::Database(format!("Erro ao commitar transação nula: {e}")))?;

        Ok(None)
    }

    async fn renew_lease(
        &self,
        job_id: &JobId,
        worker: WorkerId,
        ttl: Duration,
    ) -> Result<bool, StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let expires_secs = now_secs + ttl.as_secs();
        let now_str = format!("{now_secs}");
        let expires_str = format!("{expires_secs}");

        let rows_affected = tx
            .execute(
                r#"
                UPDATE jobs
                SET lease_expires_at = ?1,
                    updated_at = ?2
                WHERE id = ?3
                  AND lease_owner = ?4
                  AND (lease_expires_at IS NULL OR lease_expires_at >= ?2)
                "#,
                rusqlite::params![expires_str, now_str, job_id.to_string(), worker.to_string(),],
            )
            .map_err(|e| StorageError::Database(format!("Erro ao renovar lease de job: {e}")))?;

        tx.commit().map_err(|e| {
            StorageError::Database(format!("Erro ao commitar renovação de lease: {e}"))
        })?;

        Ok(rows_affected > 0)
    }

    async fn recover_expired_leases(&self) -> Result<usize, StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let now_str = format!("{now_secs}");

        let rows_affected = tx
            .execute(
                r#"
                UPDATE jobs
                SET lease_owner = NULL,
                    lease_expires_at = NULL,
                    state = CASE
                        WHEN state IN ('downloading', 'resolving', 'verifying', 'post_processing', 'committing') THEN 'queued'
                        ELSE state
                    END,
                    updated_at = ?1
                WHERE lease_expires_at IS NOT NULL AND lease_expires_at < ?1
                "#,
                [now_str],
            )
            .map_err(|e| StorageError::Database(format!("Erro ao recuperar leases expirados: {e}")))?;

        tx.commit().map_err(|e| {
            StorageError::Database(format!("Erro ao commitar recuperação de leases: {e}"))
        })?;

        Ok(rows_affected)
    }

    async fn release_lease(&self, job_id: &JobId, worker: WorkerId) -> Result<bool, StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let now_str = format!("{now_secs}");

        let rows_affected = tx
            .execute(
                r#"
                UPDATE jobs
                SET lease_owner = NULL,
                    lease_expires_at = NULL,
                    state = CASE
                        WHEN state IN ('downloading', 'resolving', 'verifying', 'post_processing', 'committing') THEN 'queued'
                        ELSE state
                    END,
                    updated_at = ?1
                WHERE id = ?2 AND lease_owner = ?3
                "#,
                rusqlite::params![now_str, job_id.to_string(), worker.to_string()],
            )
            .map_err(|e| StorageError::Database(format!("Erro ao liberar lease: {e}")))?;

        tx.commit().map_err(|e| {
            StorageError::Database(format!("Erro ao commitar liberação de lease: {e}"))
        })?;

        Ok(rows_affected > 0)
    }

    async fn checkpoint(&self, checkpoint: JobCheckpoint) -> Result<(), StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let now_utc = current_utc_timestamp();

        tx.execute(
            r#"
            INSERT INTO transfer_checkpoints (job_id, downloaded_bytes, total_bytes, etag, last_modified, updated_at, checkpoint_json)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(job_id) DO UPDATE SET
                downloaded_bytes = excluded.downloaded_bytes,
                total_bytes = excluded.total_bytes,
                etag = excluded.etag,
                last_modified = excluded.last_modified,
                updated_at = excluded.updated_at,
                checkpoint_json = excluded.checkpoint_json
            "#,
            rusqlite::params![
                checkpoint.job_id.to_string(),
                checkpoint.bytes_downloaded,
                checkpoint.total_bytes,
                checkpoint.etag,
                checkpoint.last_modified,
                now_utc,
                serde_json::to_string(&checkpoint).map_err(|e| StorageError::Database(e.to_string()))?
            ],
        )
        .map_err(|e| StorageError::Database(format!("Erro ao gravar checkpoint: {e}")))?;

        tx.commit()
            .map_err(|e| StorageError::Database(format!("Erro ao commitar checkpoint: {e}")))?;

        Ok(())
    }

    async fn get_checkpoint(&self, job_id: &JobId) -> Result<Option<JobCheckpoint>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare(
                r#"
                SELECT downloaded_bytes, total_bytes, etag, last_modified, checkpoint_json
                FROM transfer_checkpoints
                WHERE job_id = ?1
                "#,
            )
            .map_err(|e| {
                StorageError::Database(format!("Erro ao preparar consulta de checkpoint: {e}"))
            })?;

        let mut rows = stmt
            .query(rusqlite::params![job_id.to_string()])
            .map_err(|e| {
                StorageError::Database(format!("Erro ao executar consulta de checkpoint: {e}"))
            })?;

        if let Some(row) = rows
            .next()
            .map_err(|e| StorageError::Database(format!("Erro ao ler linha de checkpoint: {e}")))?
        {
            let downloaded_bytes: i64 = row.get(0).map_err(|e| {
                StorageError::Database(format!("Erro ao ler downloaded_bytes: {e}"))
            })?;
            let total_bytes: Option<i64> = row
                .get(1)
                .map_err(|e| StorageError::Database(format!("Erro ao ler total_bytes: {e}")))?;
            let etag: Option<String> = row
                .get(2)
                .map_err(|e| StorageError::Database(format!("Erro ao ler etag: {e}")))?;
            let last_modified: Option<String> = row
                .get(3)
                .map_err(|e| StorageError::Database(format!("Erro ao ler last_modified: {e}")))?;

            let json: Option<String> = row
                .get(4)
                .map_err(|e| StorageError::Database(e.to_string()))?;
            if let Some(json) = json {
                return serde_json::from_str(&json)
                    .map(Some)
                    .map_err(|e| StorageError::Database(format!("Invalid checkpoint: {e}")));
            }
            let mut cp = JobCheckpoint::new(*job_id, downloaded_bytes as u64);
            if let Some(tb) = total_bytes {
                cp = cp.with_total_bytes(tb as u64);
            }
            if let Some(e) = etag {
                cp = cp.with_etag(e);
            }
            if let Some(lm) = last_modified {
                cp = cp.with_last_modified(lm);
            }
            Ok(Some(cp))
        } else {
            Ok(None)
        }
    }

    async fn save_fragment_checkpoint(
        &self,
        fragment: &FragmentCheckpoint,
    ) -> Result<(), StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let updated_at = if fragment.updated_at.is_empty() {
            current_utc_timestamp()
        } else {
            fragment.updated_at.clone()
        };

        tx.execute(
            r#"
            INSERT INTO fragment_checkpoints (id, job_id, sequence, status, downloaded_bytes, checksum, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(id) DO UPDATE SET
                status = excluded.status,
                downloaded_bytes = excluded.downloaded_bytes,
                checksum = excluded.checksum,
                updated_at = excluded.updated_at
            "#,
            rusqlite::params![
                fragment.id,
                fragment.job_id.to_string(),
                fragment.sequence,
                fragment.status.to_string(),
                fragment.downloaded_bytes,
                fragment.checksum,
                updated_at
            ],
        )
        .map_err(|e| StorageError::Database(format!("Erro ao gravar fragment checkpoint: {e}")))?;

        tx.commit().map_err(|e| {
            StorageError::Database(format!("Erro ao commitar fragment checkpoint: {e}"))
        })?;

        Ok(())
    }

    async fn get_fragment_checkpoints(
        &self,
        job_id: &JobId,
    ) -> Result<Vec<FragmentCheckpoint>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare(
                r#"
                SELECT id, sequence, status, downloaded_bytes, checksum, updated_at
                FROM fragment_checkpoints
                WHERE job_id = ?1
                ORDER BY sequence ASC
                "#,
            )
            .map_err(|e| {
                StorageError::Database(format!(
                    "Erro ao preparar consulta de fragment checkpoints: {e}"
                ))
            })?;

        let rows = stmt
            .query_map(rusqlite::params![job_id.to_string()], |row| {
                let id: String = row.get(0)?;
                let sequence: u32 = row.get(1)?;
                let status_str: String = row.get(2)?;
                let downloaded_bytes: i64 = row.get(3)?;
                let checksum: Option<String> = row.get(4)?;
                let updated_at: String = row.get(5)?;
                Ok((
                    id,
                    sequence,
                    status_str,
                    downloaded_bytes,
                    checksum,
                    updated_at,
                ))
            })
            .map_err(|e| {
                StorageError::Database(format!("Erro ao consultar fragment checkpoints: {e}"))
            })?;

        let mut result = Vec::new();
        for r in rows {
            let (id, sequence, status_str, downloaded_bytes, checksum, updated_at) =
                r.map_err(|e| {
                    StorageError::Database(format!("Erro ao ler fragment checkpoint: {e}"))
                })?;

            let status: FragmentStatus = status_str.parse().map_err(|e| {
                StorageError::Database(format!(
                    "Status de fragmento inválido no banco '{status_str}': {e}"
                ))
            })?;

            let mut fc = FragmentCheckpoint::new(id, *job_id, sequence, status)
                .with_downloaded_bytes(downloaded_bytes as u64)
                .with_updated_at(updated_at);
            if let Some(c) = checksum {
                fc = fc.with_checksum(c);
            }
            result.push(fc);
        }

        Ok(result)
    }

    async fn transition_with_event(
        &self,
        transition: JobTransition,
        event: Option<&SavorEvent>,
    ) -> Result<(), StorageError> {
        if !transition.from_state.can_transition_to(transition.to_state) {
            return Err(StorageError::Database(format!(
                "INVALID_JOB_STATE_TRANSITION: Transição inválida de '{}' para '{}' no Job {}",
                transition.from_state, transition.to_state, transition.job_id
            )));
        }

        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let now_utc = current_utc_timestamp();
        let from_state_str = transition.from_state.to_string();
        let to_state_str = transition.to_state.to_string();

        let rows_affected = tx
            .execute(
                r#"
                UPDATE jobs
                SET state = ?1,
                    last_error_code = COALESCE(?2, last_error_code),
                    updated_at = ?3
                WHERE id = ?4 AND state = ?5
                "#,
                rusqlite::params![
                    to_state_str,
                    transition.reason,
                    now_utc,
                    transition.job_id.to_string(),
                    from_state_str
                ],
            )
            .map_err(|e| StorageError::Database(format!("Erro na transição CAS do job: {e}")))?;

        if rows_affected == 0 {
            let actual_state: Option<String> = tx
                .query_row(
                    "SELECT state FROM jobs WHERE id = ?1",
                    [transition.job_id.to_string()],
                    |row| row.get(0),
                )
                .ok();

            if let Some(actual) = actual_state {
                return Err(StorageError::Database(format!(
                    "CAS_STATE_MISMATCH: Transição recusada para Job {}. Estado no banco é '{}', esperado '{}'",
                    transition.job_id, actual, transition.from_state
                )));
            } else {
                return Err(StorageError::Database(format!(
                    "JOB_NOT_FOUND: Job {} não encontrado para transição",
                    transition.job_id
                )));
            }
        }

        if let Some(evt) = event {
            let payload_json = serde_json::to_string(evt)
                .map_err(|e| StorageError::Database(format!("Erro de serialização: {e}")))?;
            let job_id_str = evt
                .job_id
                .as_ref()
                .map(|j| j.to_string())
                .unwrap_or_else(|| transition.job_id.to_string());
            let event_type_str = evt.payload.event_type();

            tx.execute(
                r#"
                INSERT INTO outbox_events (id, job_id, event_type, payload, created_at)
                VALUES (?1, ?2, ?3, ?4, ?5)
                "#,
                rusqlite::params![
                    evt.event_id.to_string(),
                    job_id_str,
                    event_type_str,
                    payload_json,
                    evt.timestamp,
                ],
            )
            .map_err(|e| {
                StorageError::Database(format!("Erro ao gravar evento de outbox na transição: {e}"))
            })?;
        }

        tx.commit().map_err(|e| {
            StorageError::Database(format!("Erro ao commitar transição de job: {e}"))
        })?;

        Ok(())
    }

    async fn add_job_dependency(
        &self,
        job_id: &JobId,
        depends_on_job_id: &JobId,
    ) -> Result<(), StorageError> {
        if job_id == depends_on_job_id {
            return Err(StorageError::ValidationError(
                "Um job não pode depender de si mesmo.".into(),
            ));
        }

        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let mut all_deps = Vec::new();
        {
            let mut stmt = tx
                .prepare("SELECT job_id, depends_on_job_id FROM job_dependencies")
                .map_err(|e| {
                    StorageError::Database(format!(
                        "Erro ao preparar consulta de dependências: {e}"
                    ))
                })?;

            let rows = stmt
                .query_map([], |row| {
                    let j: String = row.get(0)?;
                    let d: String = row.get(1)?;
                    Ok((j, d))
                })
                .map_err(|e| StorageError::Database(format!("Erro ao ler dependências: {e}")))?;

            for r in rows {
                let (j, d) = r.map_err(|e| StorageError::Database(e.to_string()))?;
                all_deps.push((j, d));
            }
        }

        let target_str = job_id.to_string();
        let start_str = depends_on_job_id.to_string();

        let mut visited = std::collections::HashSet::new();
        let mut queue = std::collections::VecDeque::new();
        queue.push_back(start_str.clone());
        visited.insert(start_str.clone());

        while let Some(current) = queue.pop_front() {
            if current == target_str {
                return Err(StorageError::ValidationError(format!(
                    "Ciclo de dependências detectado entre jobs: {job_id} e {depends_on_job_id}"
                )));
            }
            for (j, dep) in &all_deps {
                if j == &current && !visited.contains(dep) {
                    visited.insert(dep.clone());
                    queue.push_back(dep.clone());
                }
            }
        }

        tx.execute(
            r#"
            INSERT INTO job_dependencies (job_id, depends_on_job_id)
            VALUES (?1, ?2)
            ON CONFLICT(job_id, depends_on_job_id) DO NOTHING
            "#,
            rusqlite::params![target_str, start_str],
        )
        .map_err(|e| StorageError::Database(format!("Erro ao inserir dependência de job: {e}")))?;

        tx.commit().map_err(|e| {
            StorageError::Database(format!("Erro ao commitar dependência de job: {e}"))
        })?;

        Ok(())
    }

    async fn get_job_dependencies(&self, job_id: &JobId) -> Result<Vec<JobId>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare("SELECT depends_on_job_id FROM job_dependencies WHERE job_id = ?1")
            .map_err(|e| StorageError::Database(format!("Erro ao preparar consulta: {e}")))?;

        let rows = stmt
            .query_map([job_id.to_string()], |row| {
                let id_str: String = row.get(0)?;
                Ok(id_str)
            })
            .map_err(|e| StorageError::Database(format!("Erro ao buscar dependências: {e}")))?;

        let mut result = Vec::new();
        for r in rows {
            let id_str = r.map_err(|e| StorageError::Database(e.to_string()))?;
            let parsed = id_str.parse::<JobId>().map_err(|e| {
                StorageError::Database(format!("JobId inválido no banco '{id_str}': {e}"))
            })?;
            result.push(parsed);
        }

        Ok(result)
    }

    async fn get_dependents_for_job(&self, job_id: &JobId) -> Result<Vec<JobId>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare("SELECT job_id FROM job_dependencies WHERE depends_on_job_id = ?1")
            .map_err(|e| StorageError::Database(format!("Erro ao preparar consulta: {e}")))?;

        let rows = stmt
            .query_map([job_id.to_string()], |row| {
                let id_str: String = row.get(0)?;
                Ok(id_str)
            })
            .map_err(|e| StorageError::Database(format!("Erro ao buscar dependentes: {e}")))?;

        let mut result = Vec::new();
        for r in rows {
            let id_str = r.map_err(|e| StorageError::Database(e.to_string()))?;
            let parsed = id_str.parse::<JobId>().map_err(|e| {
                StorageError::Database(format!("JobId inválido no banco '{id_str}': {e}"))
            })?;
            result.push(parsed);
        }

        Ok(result)
    }

    async fn validate_dag(&self) -> Result<(), StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare("SELECT job_id, depends_on_job_id FROM job_dependencies")
            .map_err(|e| StorageError::Database(format!("Erro ao preparar consulta: {e}")))?;

        let rows = stmt
            .query_map([], |row| {
                let j: String = row.get(0)?;
                let d: String = row.get(1)?;
                Ok((j, d))
            })
            .map_err(|e| StorageError::Database(format!("Erro ao ler dependências: {e}")))?;

        let mut all_deps = Vec::new();
        for r in rows {
            let (j, d) = r.map_err(|e| StorageError::Database(e.to_string()))?;
            if j == d {
                return Err(StorageError::ValidationError(format!(
                    "Ciclo de auto-dependência detectado para job: {j}"
                )));
            }
            all_deps.push((j, d));
        }

        for (j, dep) in &all_deps {
            let mut visited = std::collections::HashSet::new();
            let mut queue = std::collections::VecDeque::new();
            queue.push_back(dep.clone());
            visited.insert(dep.clone());

            while let Some(current) = queue.pop_front() {
                if &current == j {
                    return Err(StorageError::ValidationError(format!(
                        "Ciclo de dependências detectado no DAG envolvendo job: {j}"
                    )));
                }
                for (from, to) in &all_deps {
                    if from == &current && !visited.contains(to) {
                        visited.insert(to.clone());
                        queue.push_back(to.clone());
                    }
                }
            }
        }

        Ok(())
    }

    async fn pause_job(&self, job_id: &JobId) -> Result<bool, StorageError> {
        let job = match self.get_job(job_id).await? {
            Some(j) => j,
            None => return Ok(false),
        };

        if !matches!(
            job.state,
            JobState::Queued | JobState::Waiting | JobState::Downloading | JobState::RetryWait
        ) {
            return Ok(false);
        }

        let transition = JobTransition::new(*job_id, job.state, JobState::Paused);
        match self.transition(transition).await {
            Ok(()) => Ok(true),
            Err(_) => Ok(false),
        }
    }

    async fn resume_job(&self, job_id: &JobId) -> Result<bool, StorageError> {
        let job = match self.get_job(job_id).await? {
            Some(j) => j,
            None => return Ok(false),
        };

        if job.state != JobState::Paused {
            return Ok(false);
        }

        let transition = JobTransition::new(*job_id, JobState::Paused, JobState::Waiting);
        match self.transition(transition).await {
            Ok(()) => Ok(true),
            Err(_) => Ok(false),
        }
    }

    async fn cancel_job(&self, job_id: &JobId) -> Result<bool, StorageError> {
        let job = match self.get_job(job_id).await? {
            Some(j) => j,
            None => return Ok(false),
        };

        if job.state.is_terminal()
            || matches!(job.state, JobState::Verifying | JobState::Committing)
        {
            return Ok(false);
        }

        let transition = JobTransition::new(*job_id, job.state, JobState::Cancelled);
        match self.transition(transition).await {
            Ok(()) => Ok(true),
            Err(_) => Ok(false),
        }
    }

    async fn retry_job(&self, job_id: &JobId) -> Result<bool, StorageError> {
        let job = match self.get_job(job_id).await? {
            Some(j) => j,
            None => return Ok(false),
        };

        if job.state != JobState::Failed {
            return Ok(false);
        }

        let transition = JobTransition::new(*job_id, job.state, JobState::Queued);
        match self.transition(transition).await {
            Ok(()) => {
                let conn = self
                    .conn
                    .lock()
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                let _ = conn.execute(
                    "UPDATE jobs SET attempt = attempt + 1 WHERE id = ?1",
                    rusqlite::params![job_id.to_string()],
                );
                Ok(true)
            }
            Err(_) => Ok(false),
        }
    }

    async fn re_resolve_job(&self, job_id: &JobId) -> Result<bool, StorageError> {
        let job = match self.get_job(job_id).await? {
            Some(j) => j,
            None => return Ok(false),
        };

        if job.state != JobState::Queued
            && !job.state.can_transition_to(JobState::Queued)
            && !job.state.is_terminal()
        {
            return Ok(false);
        }

        let plan_id_str = job.plan_id.to_string();
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(e.to_string()))?;
        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(e.to_string()))?;

        let _ = tx.execute("DELETE FROM formats WHERE resource_id IN (SELECT id FROM resources WHERE plan_id = ?1)", rusqlite::params![plan_id_str]);
        let _ = tx.execute(
            "DELETE FROM resources WHERE plan_id = ?1",
            rusqlite::params![plan_id_str],
        );

        let now_utc = current_utc_timestamp();
        let rows = tx.execute(
            "UPDATE jobs SET state = ?1, attempt = 0, last_error_code = NULL, updated_at = ?2 WHERE id = ?3",
            rusqlite::params![JobState::Queued.to_string(), now_utc, job_id.to_string()],
        ).map_err(|e| StorageError::Database(e.to_string()))?;

        tx.commit()
            .map_err(|e| StorageError::Database(e.to_string()))?;

        Ok(rows > 0)
    }

    async fn restart_job(
        &self,
        job_id: &JobId,
        clear_staging_confirmed: bool,
    ) -> Result<bool, StorageError> {
        if !clear_staging_confirmed {
            return Ok(false);
        }

        let job = match self.get_job(job_id).await? {
            Some(j) => j,
            None => return Ok(false),
        };

        if !job.state.can_transition_to(JobState::Queued) {
            return Ok(false);
        }

        let transition = JobTransition::new(*job_id, job.state, JobState::Queued);
        match self.transition(transition).await {
            Ok(()) => {
                let conn = self
                    .conn
                    .lock()
                    .map_err(|e| StorageError::Database(e.to_string()))?;
                let now_utc = current_utc_timestamp();
                let _ = conn.execute(
                    "UPDATE jobs SET attempt = 0, last_error_code = NULL, updated_at = ?1 WHERE id = ?2",
                    rusqlite::params![now_utc, job_id.to_string()],
                );

                let _ = conn.execute(
                    "DELETE FROM fragment_checkpoints WHERE job_id = ?1",
                    rusqlite::params![job_id.to_string()],
                );

                Ok(true)
            }
            Err(_) => Ok(false),
        }
    }
}

#[async_trait::async_trait]
impl ArchiveRepository for SqliteStorage {
    async fn record_archive(
        &self,
        job_id: &JobId,
        record: &ArchiveRecord,
    ) -> Result<(), StorageError> {
        let job = self
            .get_job(job_id)
            .await?
            .ok_or_else(|| StorageError::NotFound(format!("Job {job_id} não encontrado")))?;

        if job.state == JobState::Cancelled {
            return Err(StorageError::ValidationError(format!(
                "Impossível gravar archive para job cancelado {job_id}"
            )));
        }

        if job.state != JobState::Completed {
            return Err(StorageError::ValidationError(format!(
                "Impossível gravar archive para job {} no estado {:?}",
                job_id, job.state
            )));
        }

        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        conn.execute(
            "INSERT INTO archives (id, platform, extractor_id, media_id, file_path, recorded_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                record.id,
                record.platform,
                record.extractor_id,
                record.media_id,
                record.file_path,
                record.recorded_at,
            ],
        )
        .map_err(|e| StorageError::Database(e.to_string()))?;

        Ok(())
    }

    async fn is_archived(&self, platform: &str, media_id: &str) -> Result<bool, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let count: u64 = conn
            .query_row(
                "SELECT COUNT(*) FROM archives WHERE platform = ?1 AND media_id = ?2",
                rusqlite::params![platform, media_id],
                |row| row.get(0),
            )
            .map_err(|e| StorageError::Database(e.to_string()))?;

        Ok(count > 0)
    }
}

#[async_trait::async_trait]
impl crate::OutboxRepository for SqliteStorage {
    async fn save_outbox_event(&self, event: &SavorEvent) -> Result<(), StorageError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let tx = conn
            .transaction()
            .map_err(|e| StorageError::Database(format!("Erro ao iniciar transação: {e}")))?;

        let payload_json = serde_json::to_string(event)
            .map_err(|e| StorageError::Database(format!("Erro de serialização: {e}")))?;
        let job_id_str = event
            .job_id
            .as_ref()
            .map(|j| j.to_string())
            .unwrap_or_default();
        let event_type_str = event.payload.event_type();

        tx.execute(
            r#"
            INSERT INTO outbox_events (id, job_id, event_type, payload, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            "#,
            rusqlite::params![
                event.event_id.to_string(),
                job_id_str,
                event_type_str,
                payload_json,
                event.timestamp,
            ],
        )
        .map_err(|e| StorageError::Database(format!("Erro ao gravar evento de outbox: {e}")))?;

        tx.commit().map_err(|e| {
            StorageError::Database(format!("Erro ao commitar evento de outbox: {e}"))
        })?;

        Ok(())
    }

    async fn get_outbox_events(&self, job_id: &JobId) -> Result<Vec<SavorEvent>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare(
                r#"
                SELECT payload
                FROM outbox_events
                WHERE job_id = ?1
                ORDER BY created_at ASC, id ASC
                "#,
            )
            .map_err(|e| {
                StorageError::Database(format!("Erro ao preparar consulta de outbox_events: {e}"))
            })?;

        let rows = stmt
            .query_map(rusqlite::params![job_id.to_string()], |row| {
                let payload_json: String = row.get(0)?;
                Ok(payload_json)
            })
            .map_err(|e| StorageError::Database(format!("Erro ao consultar outbox_events: {e}")))?;

        let mut events = Vec::new();
        for r in rows {
            let payload_json =
                r.map_err(|e| StorageError::Database(format!("Erro ao ler linha de outbox: {e}")))?;
            let event: SavorEvent = serde_json::from_str(&payload_json).map_err(|e| {
                StorageError::Database(format!("Erro ao deserializar SavorEvent de outbox: {e}"))
            })?;
            events.push(event);
        }

        Ok(events)
    }
}

#[async_trait::async_trait]
impl crate::DaemonEventRepository for SqliteStorage {
    async fn append_daemon_event(&self, event: &SavorEvent) -> Result<u64, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let payload_json = serde_json::to_string(event)
            .map_err(|e| StorageError::Database(format!("Erro de serialização: {e}")))?;
        let job_id_str = event
            .job_id
            .as_ref()
            .map(|j| j.to_string())
            .unwrap_or_default();

        conn.execute(
            r#"
            INSERT OR IGNORE INTO daemon_event_log (event_id, job_id, event_type, payload, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            "#,
            rusqlite::params![
                event.event_id.to_string(),
                job_id_str,
                event.payload.event_type(),
                payload_json,
                event.timestamp,
            ],
        )
        .map_err(|e| {
            StorageError::Database(format!("Erro ao gravar evento no log do daemon: {e}"))
        })?;

        let seq: i64 = conn
            .query_row(
                "SELECT seq FROM daemon_event_log WHERE event_id = ?1",
                rusqlite::params![event.event_id.to_string()],
                |row| row.get(0),
            )
            .map_err(|e| {
                StorageError::Database(format!("Erro ao recuperar seq do evento log: {e}"))
            })?;

        Ok(seq.max(0) as u64)
    }

    async fn get_daemon_events_after(
        &self,
        seq: u64,
        limit: u32,
    ) -> Result<Vec<(u64, SavorEvent)>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let safe_limit = limit.clamp(1, 5000);
        let mut stmt = conn
            .prepare(
                "SELECT seq, payload FROM daemon_event_log WHERE seq > ?1 ORDER BY seq ASC LIMIT ?2",
            )
            .map_err(|e| {
                StorageError::Database(format!(
                    "Erro ao preparar consulta do log do daemon: {e}"
                ))
            })?;

        let rows = stmt
            .query_map(rusqlite::params![seq, safe_limit], |row| {
                let seq_i: i64 = row.get(0)?;
                let payload_json: String = row.get(1)?;
                Ok((seq_i, payload_json))
            })
            .map_err(|e| {
                StorageError::Database(format!("Erro ao ler linhas do log do daemon: {e}"))
            })?;

        let mut result = Vec::new();
        for r in rows {
            let (seq_i, payload_json) =
                r.map_err(|e| StorageError::Database(format!("Erro ao ler linha do log: {e}")))?;
            let event: SavorEvent = serde_json::from_str(&payload_json).map_err(|e| {
                StorageError::Database(format!("Erro ao deserializar evento do log: {e}"))
            })?;
            result.push((seq_i.max(0) as u64, event));
        }

        Ok(result)
    }

    async fn last_daemon_event_seq(&self) -> Result<u64, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let seq: Option<i64> = conn
            .query_row("SELECT MAX(seq) FROM daemon_event_log", [], |row| {
                row.get(0)
            })
            .map_err(|e| {
                StorageError::Database(format!("Erro ao consultar última seq do log: {e}"))
            })?;

        Ok(seq.map(|s| s.max(0) as u64).unwrap_or(0))
    }
}

#[async_trait]
impl StorageMaintenance for SqliteStorage {
    async fn backup(&self, destination_path: &Path) -> Result<(), StorageError> {
        self.backup(destination_path)
    }

    async fn integrity_check(&self) -> Result<bool, StorageError> {
        self.integrity_check()
    }

    async fn vacuum(&self) -> Result<(), StorageError> {
        self.vacuum()
    }
}

#[async_trait]
impl HashRepository for SqliteStorage {
    async fn save_content_hash(
        &self,
        hash_value: &str,
        algorithm: &str,
        artifact_id: &str,
    ) -> Result<(), StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let created_at = current_utc_timestamp();

        conn.execute(
            "INSERT OR IGNORE INTO content_hashes (hash_value, algorithm, artifact_id, created_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![hash_value, algorithm, artifact_id, created_at],
        )
        .map_err(|e| StorageError::Database(e.to_string()))?;

        Ok(())
    }

    async fn get_artifact_by_hash(
        &self,
        hash_value: &str,
        algorithm: &str,
    ) -> Result<Option<String>, StorageError> {
        let conn = self
            .conn
            .lock()
            .map_err(|e| StorageError::Database(format!("Erro de lock de conexão: {e}")))?;

        let mut stmt = conn
            .prepare(
                "SELECT artifact_id FROM content_hashes WHERE hash_value = ?1 AND algorithm = ?2",
            )
            .map_err(|e| StorageError::Database(e.to_string()))?;

        let mut rows = stmt
            .query(rusqlite::params![hash_value, algorithm])
            .map_err(|e| StorageError::Database(e.to_string()))?;

        if let Some(row) = rows
            .next()
            .map_err(|e| StorageError::Database(e.to_string()))?
        {
            let artifact_id: String = row
                .get(0)
                .map_err(|e| StorageError::Database(e.to_string()))?;
            Ok(Some(artifact_id))
        } else {
            Ok(None)
        }
    }
}
