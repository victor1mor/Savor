#![deny(unsafe_code)]

//! Commit atômico de artefatos e journal de reconciliação pós-crash.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use savor_domain::errors::{DownloadError, SavorError};
use savor_domain::ids::{ArtifactId, JobId};

use crate::staging::StagingArea;

/// Estado do ciclo de vida de um commit no journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitState {
    /// Registro criado, arquivo de staging pronto para ser movido.
    Pending,
    /// Arquivo de staging movido com sucesso para o diretório de destino.
    Moved,
    /// Registro de banco/job concluído e verificado.
    Committed,
}

/// Registro do diário de commit de um artefato em staging.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitJournalEntry {
    /// Identificador do Job.
    pub job_id: JobId,
    /// Identificador do artefato.
    pub artifact_id: ArtifactId,
    /// Caminho do arquivo em staging.
    pub staged_path: PathBuf,
    /// Caminho final de destino.
    pub destination_path: PathBuf,
    /// Checksum BLAKE3 opcional para validação pós-reconciliação.
    pub checksum_blake3: Option<String>,
    /// Quantidade de bytes transferidos.
    pub bytes_transferred: u64,
    /// Estado atual do commit no journal.
    pub state: CommitState,
}

impl CommitJournalEntry {
    /// Cria uma nova entrada no diário com estado inicial `Pending`.
    pub fn new(
        job_id: JobId,
        artifact_id: ArtifactId,
        staged_path: impl Into<PathBuf>,
        destination_path: impl Into<PathBuf>,
        checksum_blake3: Option<String>,
        bytes_transferred: u64,
    ) -> Self {
        Self {
            job_id,
            artifact_id,
            staged_path: staged_path.into(),
            destination_path: destination_path.into(),
            checksum_blake3,
            bytes_transferred,
            state: CommitState::Pending,
        }
    }
}

/// Resultado de uma ação de reconciliação de journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconciliationReport {
    /// Identificador do artefato reconciliado.
    pub artifact_id: ArtifactId,
    /// Resultado/resultado da operação de reconciliação.
    pub outcome: ReconciliationOutcome,
}

/// Tipos de resultado durante a reconciliação pós-crash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReconciliationOutcome {
    /// O arquivo estava em staging com commit pendente e foi movido para o destino.
    ReconciledFromPending,
    /// O arquivo já havia sido movido para o destino antes do crash; o diário foi limpo.
    AlreadyMoved,
    /// Nem o arquivo de staging nem o de destino existiam; diário órfão limpo.
    StaleJournalRemoved,
}

/// Orquestrador de commits atômicos e reconciliação.
pub struct AtomicCommitter;

impl AtomicCommitter {
    /// Realiza o commit atômico de um artefato em staging para o destino.
    ///
    /// Grava o diário em staging (`Pending`), faz `fsync`, realiza a movimentação
    /// atômica (`rename` com fallback para cópia cross-device), atualiza para `Moved` e limpa o diário.
    pub fn commit(
        staging: &StagingArea,
        artifact_id: ArtifactId,
        staged_path: &Path,
        destination_path: &Path,
        checksum_blake3: Option<String>,
        bytes_transferred: u64,
    ) -> Result<PathBuf, DownloadError> {
        let mut entry = CommitJournalEntry::new(
            staging.job_id(),
            artifact_id,
            staged_path,
            destination_path,
            checksum_blake3,
            bytes_transferred,
        );

        // 1. Grava o diário no staging com estado Pending
        Self::save_journal_entry(staging, &entry)?;

        // A successful commit must not hide a failed fsync.
        fs::OpenOptions::new()
            .write(true)
            .open(staged_path)
            .and_then(|file| file.sync_all())
            .map_err(|e| {
                DownloadError::Core(SavorError::storage("STAGING_SYNC_FAILED", e.to_string()))
            })?;

        // 3. Garante que o diretório pai do destino exista
        if let Some(parent) = destination_path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                DownloadError::Core(SavorError::storage(
                    "DESTINATION_DIR_CREATE_FAILED",
                    format!(
                        "Falha ao criar diretório de destino '{}': {}",
                        parent.display(),
                        err
                    ),
                ))
            })?;
        }

        // 4. Publica sem nunca sobrescrever (hard_link; sem hard link: rename ou cópia). Destino
        //    com o mesmo conteúdo conta como publicado (publicação anterior interrompida).
        move_file_with(
            staged_path,
            destination_path,
            entry.checksum_blake3.as_deref(),
            &REAL_FS,
        )?;

        // 5. Atualiza o estado no diário para Moved
        entry.state = CommitState::Moved;
        Self::save_journal_entry(staging, &entry)?;

        // 6. Limpa o arquivo de diário de commit concluído
        Self::remove_journal_entry(staging, artifact_id);

        Ok(destination_path.to_path_buf())
    }

    /// Publica um arquivo de staging no destino, sem nunca sobrescrever um destino existente.
    ///
    /// Tenta `hard_link` (atômico e sem sobrescrita). Em sistemas de arquivos sem hard link
    /// (FAT32, exFAT, alguns compartilhamentos SMB) ou em volumes distintos, publica por `rename`
    /// ou por cópia para um temporário no diretório de destino. Se o destino já existe com o mesmo
    /// conteúdo da origem, conta como publicado. Falha ao apagar a origem depois de publicar não é
    /// erro (fica só um aviso no log).
    pub fn move_file(from: &Path, to: &Path) -> Result<(), DownloadError> {
        move_file_with(from, to, None, &REAL_FS).map(|_| ())
    }
}

/// Como terminou a publicação de um arquivo de staging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Published {
    /// O arquivo foi publicado agora.
    Now,
    /// O destino já tinha exatamente o mesmo conteúdo (publicação anterior interrompida entre
    /// publicar e apagar o staging).
    Already,
}

/// Operações de sistema de arquivos usadas na publicação (injetáveis em teste).
struct FsOps {
    link: fn(&Path, &Path) -> io::Result<()>,
    rename: fn(&Path, &Path) -> io::Result<()>,
    remove: fn(&Path) -> io::Result<()>,
}

fn real_link(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)
}

fn real_rename(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

fn real_remove(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

const REAL_FS: FsOps = FsOps {
    link: real_link,
    rename: real_rename,
    remove: real_remove,
};

fn move_file_with(
    from: &Path,
    to: &Path,
    expected_checksum: Option<&str>,
    ops: &FsOps,
) -> Result<Published, DownloadError> {
    let outcome = publish(from, to, expected_checksum, ops).map_err(commit_io)?;
    #[cfg(unix)]
    if outcome == Published::Now {
        if let Some(parent) = to.parent() {
            fs::File::open(parent)
                .and_then(|dir| dir.sync_all())
                .map_err(commit_io)?;
        }
    }
    Ok(outcome)
}

fn publish(
    from: &Path,
    to: &Path,
    expected_checksum: Option<&str>,
    ops: &FsOps,
) -> io::Result<Published> {
    // 1. hard_link publica de forma atômica e falha se o destino já existe.
    match (ops.link)(from, to) {
        Ok(()) => {
            discard_staged(from, ops);
            return Ok(Published::Now);
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            return already_published(from, to, expected_checksum, error, ops);
        }
        Err(error) => {
            tracing::debug!(%error, "hard_link indisponível; publicando por rename ou cópia");
        }
    }

    // 2. Sem hard link. `rename` SUBSTITUI um destino existente (Windows e Unix), então a
    //    ausência do destino é conferida logo antes. Fica uma janela mínima entre a conferência e
    //    o rename em que outro processo poderia criar o destino; aceita e documentada, porque a
    //    biblioteca padrão não tem rename sem sobrescrita e o diretório de destino é do usuário.
    if path_exists(to)? {
        let error = destination_exists(to);
        return already_published(from, to, expected_checksum, error, ops);
    }
    match (ops.rename)(from, to) {
        Ok(()) => return Ok(Published::Now),
        Err(error) => {
            tracing::debug!(%error, "rename falhou (provavelmente volumes distintos); publicando por cópia");
        }
    }

    // 3. Cópia para um temporário no diretório de destino, fsync, nova conferência e rename
    //    (mesma janela mínima do passo 2).
    let temp = to.with_extension(format!("{}.commit-part", ArtifactId::new()));
    let copied = copy_synced(from, &temp).and_then(|()| {
        if path_exists(to)? {
            return Err(destination_exists(to));
        }
        (ops.rename)(&temp, to)
    });
    if let Err(error) = copied {
        let _ = fs::remove_file(&temp);
        if error.kind() == io::ErrorKind::AlreadyExists {
            return already_published(from, to, expected_checksum, error, ops);
        }
        return Err(error);
    }
    discard_staged(from, ops);
    Ok(Published::Now)
}

/// Destino já existe: só é sucesso se o conteúdo for o mesmo da origem; senão, devolve o erro
/// original e não toca em nada.
fn already_published(
    from: &Path,
    to: &Path,
    expected_checksum: Option<&str>,
    error: io::Error,
    ops: &FsOps,
) -> io::Result<Published> {
    if same_content(from, to, expected_checksum).unwrap_or(false) {
        tracing::info!(
            destination = %to.display(),
            "Destino já tem o mesmo conteúdo do staging; publicação anterior considerada concluída"
        );
        discard_staged(from, ops);
        Ok(Published::Already)
    } else {
        Err(error)
    }
}

/// Mesmo tamanho e mesmo BLAKE3: o do diário, quando houver; senão, o do próprio staging.
fn same_content(from: &Path, to: &Path, expected_checksum: Option<&str>) -> io::Result<bool> {
    let destination = fs::metadata(to)?;
    if !destination.is_file() || destination.len() != fs::metadata(from)?.len() {
        return Ok(false);
    }
    let reference = match expected_checksum {
        Some(checksum) => checksum.trim().to_ascii_lowercase(),
        None => blake3_of(from)?,
    };
    Ok(blake3_of(to)? == reference)
}

fn blake3_of(path: &Path) -> io::Result<String> {
    let mut hasher = blake3::Hasher::new();
    io::copy(&mut fs::File::open(path)?, &mut hasher)?;
    Ok(hasher.finalize().to_hex().to_string())
}

fn copy_synced(from: &Path, temp: &Path) -> io::Result<()> {
    let mut source = fs::File::open(from)?;
    let mut target = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(temp)?;
    io::copy(&mut source, &mut target)?;
    target.sync_all()
}

fn path_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn destination_exists(to: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("o destino '{}' já existe", to.display()),
    )
}

/// Apaga o arquivo de staging depois de publicado. Falha aqui (arquivo em uso no Windows, por
/// exemplo) não desfaz a publicação: só avisa; a limpeza do staging do job apaga depois.
fn discard_staged(from: &Path, ops: &FsOps) {
    if let Err(error) = (ops.remove)(from) {
        tracing::warn!(
            staged = %from.display(),
            %error,
            "Arquivo publicado, mas não foi possível apagar o staging; fica para a limpeza do job"
        );
    }
}

impl AtomicCommitter {
    /// Salva um registro do diário de commit na área de staging.
    pub fn save_journal_entry(
        staging: &StagingArea,
        entry: &CommitJournalEntry,
    ) -> Result<(), DownloadError> {
        staging.create_dirs()?;
        let journal_path = staging.staged_commit_journal_path(entry.artifact_id);
        let content = serde_json::to_string_pretty(entry).map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "COMMIT_JOURNAL_SERIALIZE_FAILED",
                format!("Falha ao serializar CommitJournalEntry: {err}"),
            ))
        })?;
        fs::write(&journal_path, content).map_err(|err| {
            DownloadError::Core(SavorError::storage(
                "COMMIT_JOURNAL_SAVE_FAILED",
                format!(
                    "Falha ao salvar diário de commit '{}': {}",
                    journal_path.display(),
                    err
                ),
            ))
        })?;
        Ok(())
    }

    /// Carrega um diário de commit específico do staging.
    pub fn load_journal_entry(
        staging: &StagingArea,
        artifact_id: ArtifactId,
    ) -> Option<CommitJournalEntry> {
        let journal_path = staging.staged_commit_journal_path(artifact_id);
        if !journal_path.exists() {
            return None;
        }
        let content = fs::read_to_string(&journal_path).ok()?;
        serde_json::from_str(&content).ok()
    }

    /// Remove o arquivo de diário de commit do staging.
    pub fn remove_journal_entry(staging: &StagingArea, artifact_id: ArtifactId) {
        let journal_path = staging.staged_commit_journal_path(artifact_id);
        if journal_path.exists() {
            let _ = fs::remove_file(journal_path);
        }
    }

    /// Reconcilia todos os diários de commit pendentes em uma `StagingArea`.
    pub fn reconcile_staging(
        staging: &StagingArea,
    ) -> Result<Vec<ReconciliationReport>, DownloadError> {
        let journal_paths = staging.list_commit_journals()?;
        let mut reports = Vec::new();

        for path in journal_paths {
            let content = match fs::read_to_string(&path) {
                Ok(c) => c,
                Err(_) => continue,
            };

            let entry: CommitJournalEntry = match serde_json::from_str(&content) {
                Ok(e) => e,
                Err(_) => {
                    let _ = fs::remove_file(&path);
                    continue;
                }
            };

            let outcome = match entry.state {
                CommitState::Pending => {
                    if entry.staged_path.exists() {
                        Self::reconcile_publish(&entry)?
                    } else if entry.destination_path.exists() {
                        ReconciliationOutcome::AlreadyMoved
                    } else {
                        ReconciliationOutcome::StaleJournalRemoved
                    }
                }
                CommitState::Moved | CommitState::Committed => {
                    if entry.destination_path.exists() {
                        // Publicado; se sobrou o staging (falha ao apagar), apaga quando for o
                        // mesmo conteúdo do destino.
                        if entry.staged_path.exists()
                            && same_content(
                                &entry.staged_path,
                                &entry.destination_path,
                                entry.checksum_blake3.as_deref(),
                            )
                            .unwrap_or(false)
                        {
                            discard_staged(&entry.staged_path, &REAL_FS);
                        }
                        ReconciliationOutcome::AlreadyMoved
                    } else if entry.staged_path.exists() {
                        Self::reconcile_publish(&entry)?
                    } else {
                        ReconciliationOutcome::StaleJournalRemoved
                    }
                }
            };

            // Remove o diário após reconciliação concluída com sucesso
            let _ = fs::remove_file(&path);

            reports.push(ReconciliationReport {
                artifact_id: entry.artifact_id,
                outcome,
            });
        }

        Ok(reports)
    }

    /// Publica o staging de um diário. Destino com o mesmo conteúdo (crash entre publicar e
    /// apagar o staging) conta como já movido, em vez de falhar para sempre.
    fn reconcile_publish(
        entry: &CommitJournalEntry,
    ) -> Result<ReconciliationOutcome, DownloadError> {
        if let Some(parent) = entry.destination_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        Ok(
            match move_file_with(
                &entry.staged_path,
                &entry.destination_path,
                entry.checksum_blake3.as_deref(),
                &REAL_FS,
            )? {
                Published::Now => ReconciliationOutcome::ReconciledFromPending,
                Published::Already => ReconciliationOutcome::AlreadyMoved,
            },
        )
    }
}

fn commit_io(error: io::Error) -> DownloadError {
    DownloadError::Core(SavorError::storage(
        "ATOMIC_COMMIT_FAILED",
        error.to_string(),
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn no_link(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "sistema de arquivos sem hard link (simulado)",
        ))
    }

    /// Só o arquivo temporário de cópia (no diretório de destino) pode ser renomeado: o staging
    /// está em outro volume.
    fn rename_cross_device(from: &Path, to: &Path) -> io::Result<()> {
        if from.extension().and_then(|e| e.to_str()) == Some("commit-part") {
            fs::rename(from, to)
        } else {
            Err(io::Error::new(
                io::ErrorKind::CrossesDevices,
                "volumes distintos (simulado)",
            ))
        }
    }

    fn locked_remove(_: &Path) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "arquivo em uso (simulado)",
        ))
    }

    const NO_LINK_FS: FsOps = FsOps {
        link: no_link,
        rename: real_rename,
        remove: real_remove,
    };

    #[test]
    fn without_hard_links_publishes_by_rename() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("art.tmp");
        let to = dir.path().join("final.mp4");
        fs::write(&from, b"conteudo").unwrap();
        move_file_with(&from, &to, None, &NO_LINK_FS).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"conteudo");
        assert!(!from.exists());
    }

    #[test]
    fn without_hard_links_across_volumes_publishes_by_copy() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("art.tmp");
        let dest_dir = dir.path().join("dest");
        fs::create_dir_all(&dest_dir).unwrap();
        let to = dest_dir.join("final.mp4");
        fs::write(&from, b"conteudo").unwrap();
        let ops = FsOps {
            link: no_link,
            rename: rename_cross_device,
            remove: real_remove,
        };
        move_file_with(&from, &to, None, &ops).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"conteudo");
        assert!(!from.exists());
        let leftovers: Vec<_> = fs::read_dir(&dest_dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(leftovers.len(), 1, "{leftovers:?}");
    }

    #[test]
    fn without_hard_links_never_overwrites_destination() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("art.tmp");
        let to = dir.path().join("final.mp4");
        fs::write(&from, b"novo").unwrap();
        fs::write(&to, b"original").unwrap();
        assert!(move_file_with(&from, &to, None, &NO_LINK_FS).is_err());
        assert_eq!(fs::read(&to).unwrap(), b"original");
        assert_eq!(fs::read(&from).unwrap(), b"novo");
    }

    #[test]
    fn failed_staging_removal_after_publish_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("art.tmp");
        let to = dir.path().join("final.mp4");
        fs::write(&from, b"conteudo").unwrap();
        let ops = FsOps {
            link: real_link,
            rename: real_rename,
            remove: locked_remove,
        };
        move_file_with(&from, &to, None, &ops).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"conteudo");
    }
}
