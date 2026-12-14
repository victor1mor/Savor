#![deny(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::Path;
use tempfile::tempdir;

use savor_domain::ids::{ArtifactId, JobId};
use savor_download::staging::StagingArea;
use savor_download::TransferContext;

#[test]
fn test_staging_area_paths_and_isolation() {
    let temp = tempdir().expect("Falha ao criar tempdir");
    let job_id = JobId::new();
    let artifact_id = ArtifactId::new();

    let staging = StagingArea::new(temp.path(), job_id);

    assert_eq!(staging.job_id(), job_id);
    assert_eq!(staging.staging_root(), temp.path());
    assert_eq!(staging.job_dir(), temp.path().join(format!("job_{job_id}")));

    let art_path = staging.staged_artifact_path(artifact_id);
    let part_path = staging.staged_part_path(artifact_id, 0);
    let manifest_path = staging.staged_manifest_path(artifact_id);

    assert!(art_path
        .to_string_lossy()
        .contains(&artifact_id.to_string()));
    assert!(art_path.to_string_lossy().ends_with(".tmp"));
    assert!(part_path.to_string_lossy().ends_with(".part"));
    assert!(manifest_path.to_string_lossy().ends_with(".json"));

    assert!(staging.is_within_staging(&art_path));
    assert!(staging.is_within_staging(&part_path));
    assert!(staging.is_within_staging(&manifest_path));
}

#[test]
fn test_staging_creation_file_and_cleanup() {
    let temp = tempdir().expect("Falha ao criar tempdir");
    let job_id = JobId::new();
    let artifact_id = ArtifactId::new();

    let staging = StagingArea::new(temp.path(), job_id);
    assert!(!staging.job_dir().exists());

    let created_file = staging
        .create_staged_file(artifact_id)
        .expect("Falha ao criar arquivo de staging");

    assert!(staging.job_dir().exists());
    assert!(created_file.exists());
    assert!(staging.is_within_staging(&created_file));

    // Escreve conteúdo no arquivo de staging
    fs::write(&created_file, b"test content").expect("Falha ao escrever no arquivo de staging");
    assert_eq!(fs::read(&created_file).unwrap(), b"test content");

    // Limpeza
    staging.cleanup().expect("Falha na limpeza de staging");
    assert!(!staging.job_dir().exists());
    assert!(!created_file.exists());
}

#[test]
fn test_hostile_title_detection() {
    let hostile_titles = vec![
        "../../etc/passwd",
        "..\\..\\Windows\\System32\\cmd.exe",
        "/etc/shadow",
        "C:\\boot.ini",
        "title\0with_null",
        "file/with/slash",
        "file\\with\\backslash",
        "../escaped_title.mp4",
        "..",
    ];

    for title in hostile_titles {
        assert!(
            StagingArea::is_hostile_title(title),
            "Título hostil não foi detectado: {title}"
        );
    }

    let safe_titles = vec![
        "video.mp4",
        "My Awesome Video 2026",
        "sample-file_v1.mkv",
        "subtitles_pt_BR.vtt",
    ];

    for title in safe_titles {
        assert!(
            !StagingArea::is_hostile_title(title),
            "Título seguro foi incorretamente marcado como hostil: {title}"
        );
    }
}

#[test]
fn test_path_traversal_prevention_in_staging() {
    let temp = tempdir().expect("Falha ao criar tempdir");
    let job_id = JobId::new();
    let staging = StagingArea::new(temp.path(), job_id);

    let escaped_path = staging.job_dir().join("../outside.txt");
    assert!(
        !staging.is_within_staging(&escaped_path),
        "Caminho escapado foi aceito erroneamente"
    );

    let system_path = Path::new("/etc/passwd");
    assert!(
        !staging.is_within_staging(system_path),
        "Caminho do sistema foi aceito erroneamente"
    );
}

#[test]
fn test_transfer_context_staging_area_integration() {
    let temp = tempdir().expect("Falha ao criar tempdir");
    let ctx = TransferContext::new(temp.path(), "/downloads");
    let job_id = JobId::new();

    let staging = ctx.staging_area(job_id);
    assert_eq!(staging.job_id(), job_id);
    assert_eq!(staging.staging_root(), temp.path());
}
