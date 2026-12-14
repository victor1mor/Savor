#![forbid(unsafe_code)]

//! Lock de single-instance do daemon baseado em lock exclusivo de arquivo.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;

/// Erros do lock de instância.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockError {
    /// Outra instância do daemon já está rodando com o mesmo lock.
    AlreadyRunning,
    /// Falha de IO ao manipular o arquivo de lock.
    Io(String),
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyRunning => write!(f, "outra instância do daemon já está em execução"),
            Self::Io(msg) => write!(f, "falha no lock de instância: {msg}"),
        }
    }
}

impl std::error::Error for LockError {}

/// Lock de arquivo exclusivo mantido durante toda a vida do daemon.
///
/// O arquivo de lock também carrega o PID do processo dono (para diagnóstico).
/// O `RwLock` do fd-lock é mantido vivo via `Box::leak` (uma única alocação,
/// por processo); o guard `'static` garante que o flock persiste até o fim.
pub struct InstanceLock {
    _guard: fd_lock::RwLockWriteGuard<'static, std::fs::File>,
    #[allow(dead_code)]
    pid_written: std::io::Result<()>,
}

impl std::fmt::Debug for InstanceLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.pid_written {
            Ok(()) => write!(f, "InstanceLock(held)"),
            Err(e) => write!(f, "InstanceLock(held, pid write: {e})"),
        }
    }
}

impl InstanceLock {
    /// Adquire o lock exclusivo em `path`, falhando com `AlreadyRunning` se
    /// já outra instância detém o lock. Escreve o PID no arquivo.
    pub fn acquire(path: &Path) -> Result<Self, LockError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| LockError::Io(format!("criar diretório {}: {e}", parent.display())))?;
        }

        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| LockError::Io(format!("abrir {}: {e}", path.display())))?;

        let rwlock: &'static mut fd_lock::RwLock<File> =
            Box::leak(Box::new(fd_lock::RwLock::new(file)));

        let guard = rwlock.try_write().map_err(|_| LockError::AlreadyRunning)?;

        let pid_text = format!("{}\n", std::process::id());
        let pid_written = (|| -> std::io::Result<()> {
            let file: &File = &guard;
            file.set_len(0)?;
            let mut writer = std::io::BufWriter::new(file);
            writer.write_all(pid_text.as_bytes())?;
            writer.flush()?;
            Ok(())
        })();

        Ok(Self {
            _guard: guard,
            pid_written,
        })
    }

    /// Retorna o PID gravado no arquivo de lock, se legível.
    pub fn pid_from_file(path: &Path) -> Result<Option<u32>, LockError> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| LockError::Io(format!("ler {}: {e}", path.display())))?;
        let pid = content.trim().parse::<u32>().ok();
        Ok(pid)
    }

    /// Verifica se o lock é mantido por outra instância (sem esperar).
    pub fn is_held(path: &Path) -> bool {
        matches!(Self::acquire(path), Err(LockError::AlreadyRunning))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_acquire_and_second_instance_fails() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("daemon.lock");

        let first = InstanceLock::acquire(&path).expect("primeiro lock deve funcionar");
        assert!(first.pid_written.is_ok());

        let second = InstanceLock::acquire(&path).expect_err("segunda instância deve falhar");
        assert_eq!(second, LockError::AlreadyRunning);

        assert!(InstanceLock::is_held(&path));

        drop(first);

        // Após liberar o lock, o pid gravado fica legível (no Windows o lock
        // exclusivo impede releitura com outro handle enquanto ativo).
        let pid = InstanceLock::pid_from_file(&path).expect("ler pid");
        assert_eq!(pid, Some(std::process::id()));

        let third = InstanceLock::acquire(&path).expect("lock deve ser adiquirido após drop");
        drop(third);
    }

    #[test]
    fn test_missing_guard_releases() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("daemon.lock");
        {
            let _lock = InstanceLock::acquire(&path).expect("primeiro");
            assert!(InstanceLock::is_held(&path));
        }
        assert!(!InstanceLock::is_held(&path));
    }
}
