use savor_domain::errors::SavorError;
use savor_domain::paths;
use serde_json::Value;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Escreve conteúdo em um arquivo de forma atômica.
/// Usa um arquivo temporário no mesmo diretório e renomeia após a escrita.
pub fn write_atomic<P: AsRef<Path>>(path: P, content: &[u8]) -> Result<(), SavorError> {
    let target = path.as_ref();
    let parent = target.parent().unwrap_or_else(|| Path::new("."));

    // Garante que o diretório pai existe
    if !parent.exists() {
        fs::create_dir_all(parent).map_err(|e| SavorError::storage("FILE_ERROR", e.to_string()))?;
    }

    let file_name = target.file_name().unwrap_or_default().to_string_lossy();
    let tmp_path = parent.join(format!(".tmp_{}.{}", file_name, uuid::Uuid::new_v4()));

    // Escreve no temporário
    {
        let mut tmp_file = File::create(&tmp_path)
            .map_err(|e| SavorError::storage("FILE_ERROR", e.to_string()))?;
        tmp_file
            .write_all(content)
            .map_err(|e| SavorError::storage("FILE_ERROR", e.to_string()))?;
        tmp_file
            .sync_all()
            .map_err(|e| SavorError::storage("FILE_ERROR", e.to_string()))?;
    }

    // Renomeia atômicamente
    fs::rename(&tmp_path, target).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        SavorError::storage("RENAME_FAILED", format!("Rename failed: {e}"))
    })?;

    Ok(())
}

/// Escreve metadados em formato JSON em um arquivo sidecar.
pub fn write_metadata_json(path: &Path, metadata: &Value) -> Result<(), SavorError> {
    let json_bytes = serde_json::to_vec_pretty(metadata)
        .map_err(|e| SavorError::internal("JSON_SERIALIZE_ERROR", e.to_string()))?;
    write_atomic(path, &json_bytes)
}

/// Adiciona um registro JSON a um arquivo JSONL.
/// Usa append mode, sem atomic rename (JSONL é projetado para append-only).
pub fn append_metadata_jsonl(path: &Path, metadata: &Value) -> Result<(), SavorError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    if !parent.exists() {
        fs::create_dir_all(parent).map_err(|e| SavorError::storage("FILE_ERROR", e.to_string()))?;
    }

    let json_bytes = serde_json::to_vec(metadata)
        .map_err(|e| SavorError::internal("JSON_SERIALIZE_ERROR", e.to_string()))?;

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| SavorError::storage("FILE_ERROR", e.to_string()))?;

    file.write_all(&json_bytes)
        .map_err(|e| SavorError::storage("FILE_ERROR", e.to_string()))?;
    file.write_all(b"\n")
        .map_err(|e| SavorError::storage("FILE_ERROR", e.to_string()))?;
    file.sync_all()
        .map_err(|e| SavorError::storage("FILE_ERROR", e.to_string()))?;

    Ok(())
}

/// Helper para salvar um sidecar "best-effort". Se falhar, apenas loga e não retorna erro.
pub fn write_sidecar_best_effort<F>(action: F)
where
    F: FnOnce() -> Result<(), SavorError>,
{
    if let Err(e) = action() {
        tracing::warn!("Falha best-effort ao processar sidecar: {}", e);
    }
}

/// Helper para determinar o caminho de um sidecar (ex: thumbnail)
pub fn sidecar_path(base_media_path: &Path, extension: &str) -> PathBuf {
    let mut p = base_media_path.to_path_buf();
    p.set_extension(extension);
    paths::resolve_collision(&p)
}

/// Helper para determinar o caminho de legenda
pub fn subtitle_path(base_media_path: &Path, language: &str, extension: &str) -> PathBuf {
    let parent = base_media_path.parent().unwrap_or_else(|| Path::new("."));
    let mut subs_dir = parent.join("subtitles");
    let base_name = base_media_path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();

    let file_name = format!("{base_name}_{language}.{extension}");
    subs_dir.push(file_name);
    paths::resolve_collision(&subs_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn test_write_atomic_and_json() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("meta.json");
        let data = json!({"test": "value"});

        write_metadata_json(&path, &data).unwrap();
        assert!(path.exists());

        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains("\"test\""));
    }

    #[test]
    fn test_append_jsonl() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("col.jsonl");

        append_metadata_jsonl(&path, &json!({"id": 1})).unwrap();
        append_metadata_jsonl(&path, &json!({"id": 2})).unwrap();

        let content = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("\"id\":1"));
        assert!(lines[1].contains("\"id\":2"));
    }

    #[test]
    fn test_sidecar_paths() {
        let base = Path::new("Downloads/vid.mp4");
        let thumb = sidecar_path(base, "jpg");
        assert_eq!(thumb.file_name().unwrap(), "vid.jpg");

        let sub = subtitle_path(base, "pt", "vtt");
        assert_eq!(sub.file_name().unwrap(), "vid_pt.vtt");
        assert!(sub.parent().unwrap().ends_with("subtitles"));
    }
}
