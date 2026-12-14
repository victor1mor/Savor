//! Fixture para diretórios temporários isolados em testes.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Gerenciador RAII para diretórios temporários criados durante os testes.
#[derive(Debug)]
pub struct TestTempDir {
    path: PathBuf,
}

impl TestTempDir {
    /// Cria um novo diretório temporário único no diretório temp do sistema.
    pub fn new() -> Result<Self, std::io::Error> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let timestamp = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(duration) => duration.as_nanos(),
            Err(_) => 0,
        };
        let dir_name = format!("savor_test_{}_{}_{}", std::process::id(), timestamp, count);
        let path = std::env::temp_dir().join(dir_name);
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    /// Retorna o caminho do diretório temporário.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestTempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
