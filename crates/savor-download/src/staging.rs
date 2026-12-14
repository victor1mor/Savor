//! Gerenciamento de diretórios de staging e nomes temporários internos.
//!
//! Conforme o documento 09_MOTOR_DE_DOWNLOAD.md:
//! - Cada artefato usa diretório de staging por job.
//! - Nomes temporários são internos e não derivados diretamente do título do arquivo.
//! - Nenhum título hostil escapa do staging.

use std::fs;
use std::path::{Component, Path, PathBuf};

use savor_domain::errors::{DownloadError, SavorError};
use savor_domain::ids::{ArtifactId, JobId};

/// Área de staging isolada para execução de downloads de um Job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagingArea {
    /// Diretório raiz de staging.
    staging_root: PathBuf,
    /// Identificador do Job.
    job_id: JobId,
    /// Caminho do diretório isolado do job: `<staging_root>/job_<job_id>`.
    job_dir: PathBuf,
}

impl StagingArea {
    /// Cria uma nova `StagingArea` vinculada a um `JobId` e um diretório raiz.
    pub fn new(staging_root: impl Into<PathBuf>, job_id: JobId) -> Self {
        let staging_root = staging_root.into();
        let job_dir = staging_root.join(format!("job_{job_id}"));
        Self {
            staging_root,
            job_id,
            job_dir,
        }
    }

    /// Retorna a raiz de staging configurada.
    pub fn staging_root(&self) -> &Path {
        &self.staging_root
    }

    /// Retorna o `JobId` desta área de staging.
    pub fn job_id(&self) -> JobId {
        self.job_id
    }

    /// Retorna o caminho do diretório isolado do job (`<staging_root>/job_<job_id>`).
    pub fn job_dir(&self) -> &Path {
        &self.job_dir
    }

    /// Cria fisicamente o diretório de staging do job (e seus pais, se inexistentes).
    pub fn create_dirs(&self) -> Result<(), DownloadError> {
        fs::create_dir_all(&self.job_dir).map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "STAGING_DIR_CREATE_FAILED",
                format!(
                    "Falha ao criar diretório de staging para job {}: {}",
                    self.job_id, err
                ),
            ))
        })
    }

    /// Limpa e remove completamente o diretório de staging do job e todo o seu conteúdo.
    pub fn cleanup(&self) -> Result<(), DownloadError> {
        if self.job_dir.exists() {
            fs::remove_dir_all(&self.job_dir).map_err(|err| {
                DownloadError::Core(SavorError::storage(
                    "STAGING_DIR_CLEANUP_FAILED",
                    format!(
                        "Falha ao remover diretório de staging para job {}: {}",
                        self.job_id, err
                    ),
                ))
            })?;
        }
        Ok(())
    }

    /// Gera o caminho temporário interno de um artefato em staging.
    ///
    /// O nome do arquivo depende exclusivamente de `ArtifactId` (`art_<artifact_id>.tmp`),
    /// garantindo que nenhum título hostil vindo de metadados externos seja utilizado.
    pub fn staged_artifact_path(&self, artifact_id: ArtifactId) -> PathBuf {
        self.job_dir.join(format!("art_{artifact_id}.tmp"))
    }

    /// Gera o caminho para um fragmento/parte numerada de um artefato em staging.
    pub fn staged_part_path(&self, artifact_id: ArtifactId, part_index: u32) -> PathBuf {
        self.job_dir
            .join(format!("art_{artifact_id}_part_{part_index}.part"))
    }

    /// Gera o caminho para o arquivo de manifesto temporário de um artefato em staging.
    pub fn staged_manifest_path(&self, artifact_id: ArtifactId) -> PathBuf {
        self.job_dir
            .join(format!("art_{artifact_id}_manifest.json"))
    }

    /// Gera o caminho para o arquivo de identidade remota temporário de um artefato em staging.
    pub fn staged_identity_path(&self, artifact_id: ArtifactId) -> PathBuf {
        self.job_dir
            .join(format!("art_{artifact_id}_identity.json"))
    }

    /// Gera o caminho para o arquivo de diário de commit de um artefato em staging.
    pub fn staged_commit_journal_path(&self, artifact_id: ArtifactId) -> PathBuf {
        self.job_dir.join(format!("art_{artifact_id}_commit.json"))
    }

    /// Lista todos os caminhos de arquivos de diário de commit presentes no diretório de staging do job.
    pub fn list_commit_journals(&self) -> Result<Vec<PathBuf>, DownloadError> {
        let mut result = Vec::new();
        if !self.job_dir.exists() {
            return Ok(result);
        }
        let read_dir = fs::read_dir(&self.job_dir).map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "STAGING_READ_DIR_FAILED",
                format!(
                    "Falha ao ler diretório de staging '{}': {}",
                    self.job_dir.display(),
                    err
                ),
            ))
        })?;

        for entry in read_dir.flatten() {
            let path = entry.path();
            if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
                if file_name.starts_with("art_") && file_name.ends_with("_commit.json") {
                    result.push(path);
                }
            }
        }

        Ok(result)
    }

    /// Salva os metadados de identidade remota de um artefato em staging.
    pub fn save_remote_identity(
        &self,
        artifact_id: ArtifactId,
        identity: &crate::identity::RemoteIdentity,
    ) -> Result<(), DownloadError> {
        self.create_dirs()?;
        let path = self.staged_identity_path(artifact_id);
        let content = serde_json::to_string_pretty(identity).map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "IDENTITY_SERIALIZE_FAILED",
                format!("Falha ao serializar RemoteIdentity: {err}"),
            ))
        })?;
        fs::write(&path, content).map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "IDENTITY_SAVE_FAILED",
                format!(
                    "Falha ao salvar arquivo de identidade remota '{}': {}",
                    path.display(),
                    err
                ),
            ))
        })?;
        Ok(())
    }

    /// Carrega os metadados de identidade remota de um artefato em staging, se existirem.
    pub fn load_remote_identity(
        &self,
        artifact_id: ArtifactId,
    ) -> Option<crate::identity::RemoteIdentity> {
        let path = self.staged_identity_path(artifact_id);
        if !path.exists() {
            return None;
        }
        let content = fs::read_to_string(&path).ok()?;
        serde_json::from_str(&content).ok()
    }

    /// Cria um novo arquivo temporário de artefato em staging.
    pub fn create_staged_file(&self, artifact_id: ArtifactId) -> Result<PathBuf, DownloadError> {
        self.create_dirs()?;
        let path = self.staged_artifact_path(artifact_id);
        fs::File::create(&path).map_err(|err| {
            DownloadError::Core(SavorError::download(
                "STAGING_FILE_CREATE_FAILED",
                format!(
                    "Falha ao criar arquivo de staging temporário '{}': {}",
                    path.display(),
                    err
                ),
            ))
        })?;
        Ok(path)
    }

    /// Sanitiza e valida se um nome/título proposto contém tentativa de path traversal
    /// ou separadores de caminho hostis.
    ///
    /// Retorna `true` se o título for considerado perigoso/hostil.
    pub fn is_hostile_title(title: &str) -> bool {
        if title.contains('/') || title.contains('\\') || title.contains('\0') {
            return true;
        }

        let path = Path::new(title);
        for component in path.components() {
            match component {
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => return true,
                Component::Normal(os_str) => {
                    let s = os_str.to_string_lossy();
                    if s.contains("..") || s.contains('/') || s.contains('\\') {
                        return true;
                    }
                }
                Component::CurDir => {}
            }
        }

        false
    }

    /// Valida se um determinado caminho de destino está estritamente contido no diretório do job.
    pub fn is_within_staging(&self, path: &Path) -> bool {
        let normalized_job_dir = normalize_path(&self.job_dir);
        let normalized_target = normalize_path(path);

        normalized_target.starts_with(&normalized_job_dir)
    }
}

/// Função utilitária para normalizar caminhos sem depender de canonicalize (que exige existência).
fn normalize_path(path: &Path) -> PathBuf {
    let mut components = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(..) | Component::RootDir => {
                components.clear();
                components.push(component);
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if let Some(last) = components.last() {
                    if matches!(last, Component::Normal(_)) {
                        components.pop();
                    }
                }
            }
            Component::Normal(_) => {
                components.push(component);
            }
        }
    }
    components.into_iter().collect()
}
