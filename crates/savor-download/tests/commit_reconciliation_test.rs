#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;

use tempfile::tempdir;

use savor_domain::ids::{ArtifactId, JobId};
use savor_download::commit::{
    AtomicCommitter, CommitJournalEntry, CommitState, ReconciliationOutcome,
};
use savor_download::StagingArea;

#[test]
fn test_atomic_commit_successful_flow() {
    let temp_staging = tempdir().unwrap();
    let temp_dest = tempdir().unwrap();

    let job_id = JobId::new();
    let artifact_id = ArtifactId::new();
    let staging = StagingArea::new(temp_staging.path(), job_id);
    staging.create_dirs().unwrap();

    let staged_file = staging.staged_artifact_path(artifact_id);
    fs::write(&staged_file, b"PAYLOAD_DE_TESTE_ATOMICO").unwrap();

    let destination_file = temp_dest.path().join("subfolder").join("video_final.mp4");

    let result_path = AtomicCommitter::commit(
        &staging,
        artifact_id,
        &staged_file,
        &destination_file,
        Some("blake3-hash-123".to_string()),
        24,
    )
    .unwrap();

    assert_eq!(result_path, destination_file);
    assert!(destination_file.exists());
    assert!(!staged_file.exists());
    assert!(!staging.staged_commit_journal_path(artifact_id).exists());

    let content = fs::read(&destination_file).unwrap();
    assert_eq!(content, b"PAYLOAD_DE_TESTE_ATOMICO");
}

#[test]
fn test_reconciliation_crash_before_rename() {
    let temp_staging = tempdir().unwrap();
    let temp_dest = tempdir().unwrap();

    let job_id = JobId::new();
    let artifact_id = ArtifactId::new();
    let staging = StagingArea::new(temp_staging.path(), job_id);
    staging.create_dirs().unwrap();

    let staged_file = staging.staged_artifact_path(artifact_id);
    fs::write(&staged_file, b"CONTEUDO_PENDENTE_DE_RENAME").unwrap();

    let destination_file = temp_dest.path().join("output").join("arquivo.mkv");

    // Simula estado pós-crash antes de rename (journal gravado com estado Pending)
    let journal_entry = CommitJournalEntry::new(
        job_id,
        artifact_id,
        &staged_file,
        &destination_file,
        Some("hash-pending".to_string()),
        27,
    );
    AtomicCommitter::save_journal_entry(&staging, &journal_entry).unwrap();

    assert!(staging.staged_commit_journal_path(artifact_id).exists());
    assert!(staged_file.exists());
    assert!(!destination_file.exists());

    // Executa a reconciliação pós-crash
    let reports = AtomicCommitter::reconcile_staging(&staging).unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].artifact_id, artifact_id);
    assert_eq!(
        reports[0].outcome,
        ReconciliationOutcome::ReconciledFromPending
    );

    // O arquivo deve ter sido movido para o destino e o journal limpo
    assert!(destination_file.exists());
    assert!(!staged_file.exists());
    assert!(!staging.staged_commit_journal_path(artifact_id).exists());

    let content = fs::read(&destination_file).unwrap();
    assert_eq!(content, b"CONTEUDO_PENDENTE_DE_RENAME");
}

#[test]
fn test_reconciliation_crash_after_rename_before_db_commit() {
    let temp_staging = tempdir().unwrap();
    let temp_dest = tempdir().unwrap();

    let job_id = JobId::new();
    let artifact_id = ArtifactId::new();
    let staging = StagingArea::new(temp_staging.path(), job_id);
    staging.create_dirs().unwrap();

    let staged_file = staging.staged_artifact_path(artifact_id);
    let destination_file = temp_dest.path().join("midia.mp4");

    // Já movido para o destino fisicamente
    fs::write(&destination_file, b"CONTEUDO_JA_MOVIDO").unwrap();

    // Journal indica estado Moved (ou Pending) mas arquivo de staging já não existe mais
    let mut journal_entry = CommitJournalEntry::new(
        job_id,
        artifact_id,
        &staged_file,
        &destination_file,
        Some("hash-moved".to_string()),
        18,
    );
    journal_entry.state = CommitState::Moved;
    AtomicCommitter::save_journal_entry(&staging, &journal_entry).unwrap();

    let reports = AtomicCommitter::reconcile_staging(&staging).unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].artifact_id, artifact_id);
    assert_eq!(reports[0].outcome, ReconciliationOutcome::AlreadyMoved);

    // Garante que o arquivo de destino se manteve intacto e o diário foi limpo
    assert!(destination_file.exists());
    assert!(!staging.staged_commit_journal_path(artifact_id).exists());
}

#[test]
fn test_reconciliation_stale_journal_cleanup() {
    let temp_staging = tempdir().unwrap();
    let job_id = JobId::new();
    let artifact_id = ArtifactId::new();
    let staging = StagingArea::new(temp_staging.path(), job_id);
    staging.create_dirs().unwrap();

    let non_existent_staged = staging.staged_artifact_path(artifact_id);
    let non_existent_dest = temp_staging.path().join("nao_existe.tmp");

    let journal_entry = CommitJournalEntry::new(
        job_id,
        artifact_id,
        &non_existent_staged,
        &non_existent_dest,
        None,
        0,
    );
    AtomicCommitter::save_journal_entry(&staging, &journal_entry).unwrap();

    let reports = AtomicCommitter::reconcile_staging(&staging).unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(
        reports[0].outcome,
        ReconciliationOutcome::StaleJournalRemoved
    );
    assert!(!staging.staged_commit_journal_path(artifact_id).exists());
}
#[test]
fn commit_never_overwrites_an_existing_destination() {
    let dir = tempfile::tempdir().unwrap();
    let staged = dir.path().join("part");
    let destination = dir.path().join("final");
    std::fs::write(&staged, b"new").unwrap();
    std::fs::write(&destination, b"original").unwrap();
    assert!(savor_download::AtomicCommitter::move_file(&staged, &destination).is_err());
    assert_eq!(std::fs::read(destination).unwrap(), b"original");
    assert_eq!(std::fs::read(staged).unwrap(), b"new");
}
