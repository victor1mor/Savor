use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use savor_domain::errors::{ErrorCategory, SavorError, SavorResult};
use savor_domain::ids::JobId;
use savor_download::staging::StagingArea;
use savor_storage::JobRepository;

/// Responsável por realizar a limpeza de diretórios de staging órfãos
/// de jobs que falharam permanentemente, foram concluídos ou cancelados,
/// ou que sequer existem no banco de dados.
pub struct StagingCleaner<R> {
    repo: Arc<R>,
    staging_root: PathBuf,
}

impl<R> StagingCleaner<R>
where
    R: JobRepository + 'static,
{
    /// Cria uma nova instância do `StagingCleaner`.
    pub fn new(repo: Arc<R>, staging_root: impl Into<PathBuf>) -> Self {
        Self {
            repo,
            staging_root: staging_root.into(),
        }
    }

    /// Executa a varredura e limpeza de órfãos respeitando o período de segurança.
    /// Retorna a quantidade de diretórios removidos.
    pub async fn clean_orphans(&self, safety_period: Duration) -> SavorResult<usize> {
        let mut removed_count = 0;

        if !self.staging_root.exists() {
            return Ok(0);
        }

        let entries = fs::read_dir(&self.staging_root).map_err(|e| {
            SavorError::new(
                "STAGING_CLEANUP_READ_DIR_FAILED",
                ErrorCategory::Internal,
                format!("Falha ao ler diretório de staging: {e}"),
            )
        })?;

        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }

            let file_name = match path.file_name().and_then(|n| n.to_str()) {
                Some(name) => name,
                None => continue,
            };

            // Esperamos padrão "job_<UUID>"
            if !file_name.starts_with("job_") {
                continue;
            }

            let id_str = &file_name["job_".len()..];
            let job_id = match JobId::parse(id_str) {
                Ok(id) => id,
                Err(_) => continue,
            };

            // Verifica o período de segurança
            if let Ok(metadata) = entry.metadata() {
                if let Ok(modified) = metadata.modified() {
                    if let Ok(elapsed) = modified.elapsed() {
                        if elapsed < safety_period {
                            continue;
                        }
                    } else {
                        // Se `elapsed()` falhar (por ex, tempo do sistema no passado), por segurança ignoramos
                        continue;
                    }
                } else {
                    continue; // Sistema não suporta modified(), pula por segurança.
                }
            } else {
                continue; // Falha ao ler metadata, não remove.
            }

            // Reconcilia com banco
            let should_remove = match self.repo.get_job(&job_id).await {
                Ok(Some(job)) => {
                    // Job existe, remove apenas se estiver em estado terminal
                    job.state.is_terminal()
                }
                Ok(None) => {
                    // Job não existe no banco, é um órfão verdadeiro
                    true
                }
                Err(_) => {
                    // Erro ao consultar o banco, melhor não remover por precaução
                    false
                }
            };

            if should_remove {
                let staging = StagingArea::new(&self.staging_root, job_id);
                // Erros na remoção física são suprimidos para continuar varrendo outros
                if staging.cleanup().is_ok() {
                    removed_count += 1;
                }
            }
        }

        Ok(removed_count)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use savor_domain::ids::PlanId;
    use savor_domain::job::{Job, JobState};
    use savor_testkit::fakes::FakeJobRepository;
    use savor_testkit::TestTempDir;

    #[tokio::test]
    async fn test_clean_orphans() {
        let repo = Arc::new(FakeJobRepository::default());
        let temp_dir = TestTempDir::new().unwrap();
        let staging_root = temp_dir.path().to_path_buf();
        let cleaner = StagingCleaner::new(repo.clone(), &staging_root);

        // Job 1: Ativo (não deve ser removido, mesmo passando o tempo)
        let plan_id1 = PlanId::new();
        let job1 = Job::new(plan_id1); // Queued
        repo.save_job(&job1).await.unwrap();
        let staging1 = StagingArea::new(&staging_root, job1.id);
        staging1.create_dirs().unwrap();

        // Job 2: Terminal (deve ser removido se passar o tempo)
        let plan_id2 = PlanId::new();
        let mut job2 = Job::new(plan_id2);
        job2.state = JobState::Failed;
        repo.save_job(&job2).await.unwrap();
        let staging2 = StagingArea::new(&staging_root, job2.id);
        staging2.create_dirs().unwrap();

        // Job 3: Inexistente no banco (deve ser removido se passar o tempo)
        let job3_id = JobId::new();
        let staging3 = StagingArea::new(&staging_root, job3_id);
        staging3.create_dirs().unwrap();

        // Força a data de modificação dos diretórios para ficarem antigas (ex: 2 horas atrás)
        let past_time = std::fs::FileTimes::new()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(7200));
        std::fs::set_times(staging1.job_dir(), past_time).unwrap();
        std::fs::set_times(staging2.job_dir(), past_time).unwrap();
        std::fs::set_times(staging3.job_dir(), past_time).unwrap();

        // Job 4: Terminal, mas criado agora (não passou safety period)
        let plan_id4 = PlanId::new();
        let mut job4 = Job::new(plan_id4);
        job4.state = JobState::Completed;
        repo.save_job(&job4).await.unwrap();
        let staging4 = StagingArea::new(&staging_root, job4.id);
        staging4.create_dirs().unwrap();
        // Não alteramos a data dele, será atual

        let safety_period = Duration::from_secs(3600); // 1 hora
        let removed = cleaner.clean_orphans(safety_period).await.unwrap();

        // Espera remover apenas Job 2 e Job 3
        assert_eq!(removed, 2);
        assert!(staging1.job_dir().exists()); // Ativo
        assert!(!staging2.job_dir().exists()); // Terminal antigo
        assert!(!staging3.job_dir().exists()); // Inexistente antigo
        assert!(staging4.job_dir().exists()); // Terminal recente
    }
}
