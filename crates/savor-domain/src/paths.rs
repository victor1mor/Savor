use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Sanitiza um nome de arquivo, removendo caracteres inválidos e prevenindo Path Traversal e nomes reservados no Windows.
pub fn sanitize_filename(name: &str) -> String {
    let mut safe = String::with_capacity(name.len());

    // Evita Path Traversal e casos extremos vazios
    if name == "." || name == ".." || name.is_empty() {
        return "_".to_string();
    }

    for c in name.chars() {
        match c {
            // Caracteres proibidos no Windows (e muitos no Unix ou problemáticos em URLs/paths)
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0'..='\x1f' => safe.push('_'),
            _ => safe.push(c),
        }
    }

    // Nomes reservados no Windows
    let safe_upper = safe.to_ascii_uppercase();
    if is_windows_reserved(&safe_upper) {
        safe.insert(0, '_');
    }

    if safe.is_empty() || safe == "." || safe == ".." {
        safe.push('_');
    }

    safe
}

fn is_windows_reserved(name: &str) -> bool {
    let base = match name.find('.') {
        Some(idx) => &name[..idx],
        None => name,
    };

    matches!(
        base,
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Normaliza e sanitiza um caminho completo por componentes. Não permite caminhos absolutos e resolve `..`.
pub fn sanitize_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(&['/', '\\'][..]).collect();
    let mut safe_parts = Vec::new();

    for part in parts {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            safe_parts.pop();
            continue;
        }
        safe_parts.push(sanitize_filename(part));
    }

    if safe_parts.is_empty() {
        return "_".to_string();
    }

    safe_parts.join("/")
}

/// Resolve colisões de nome de arquivo adicionando `(1)`, `(2)`, etc., mantendo de forma determinística a idempotência quando possível (esta verificação de conteúdo pode ser feita externamente; esta função apenas acha um nome livre).
pub fn resolve_collision(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }

    let mut new_path = path.to_path_buf();
    let file_stem = path
        .file_stem()
        .unwrap_or_else(|| OsStr::new(""))
        .to_string_lossy()
        .to_string();
    let extension = path.extension().map(|e| e.to_string_lossy().to_string());

    let mut counter = 1;
    while new_path.exists() {
        let new_stem = format!("{file_stem} ({counter})");
        new_path.set_file_name(new_stem);
        if let Some(ext) = &extension {
            new_path.set_extension(ext.as_str());
        }
        counter += 1;
    }

    new_path
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn test_sanitize_filename() {
        assert_eq!(sanitize_filename("video<>.mp4"), "video__.mp4");
        assert_eq!(sanitize_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_filename("LPT1.txt"), "_LPT1.txt");
        assert_eq!(sanitize_filename("lpt1.zip"), "_lpt1.zip");
        assert_eq!(sanitize_filename("aux"), "_aux");
        assert_eq!(sanitize_filename("normal_file.txt"), "normal_file.txt");
        assert_eq!(sanitize_filename(".."), "_");
        assert_eq!(sanitize_filename("."), "_");
        assert_eq!(sanitize_filename("a/b"), "a_b");
    }

    #[test]
    fn test_sanitize_path() {
        assert_eq!(sanitize_path("a/b/c"), "a/b/c");
        assert_eq!(sanitize_path("/a/b/c"), "a/b/c"); // Remove leading slash e absolute path concept
        assert_eq!(sanitize_path("a/../b"), "b"); // Resolve ..
        assert_eq!(sanitize_path("a/./b"), "a/b");
        assert_eq!(sanitize_path("CON/a<b"), "_CON/a_b");
    }

    #[test]
    fn test_resolve_collision() {
        let dir = tempdir().unwrap();
        let base = dir.path().join("file.txt");

        fs::write(&base, "content").unwrap();

        let resolved = resolve_collision(&base);
        assert_eq!(resolved.file_name().unwrap(), "file (1).txt");

        fs::write(&resolved, "content2").unwrap();
        let resolved2 = resolve_collision(&base);
        assert_eq!(resolved2.file_name().unwrap(), "file (2).txt");
    }
}
