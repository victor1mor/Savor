//! Fixture de teste para captura e verificação de logs e spans de tracing.

use std::sync::{Arc, Mutex};
use tracing_subscriber::fmt::MakeWriter;

/// Writer thread-safe que acumula saída de logs em um buffer de memória.
#[derive(Clone)]
pub struct BufferWriter {
    buffer: Arc<Mutex<Vec<u8>>>,
}

impl BufferWriter {
    /// Cria uma nova instância associada a um buffer compartilhado.
    pub fn new(buffer: Arc<Mutex<Vec<u8>>>) -> Self {
        Self { buffer }
    }
}

impl std::io::Write for BufferWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Ok(mut guard) = self.buffer.lock() {
            guard.extend_from_slice(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for BufferWriter {
    type Writer = BufferWriter;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Harness de captura de logs de tracing em memória para suíte de testes.
pub struct TracingTestHarness {
    buffer: Arc<Mutex<Vec<u8>>>,
}

impl TracingTestHarness {
    /// Inicializa a captura global de logs em memória (se ainda não tiver sido inicializada).
    pub fn init() -> Self {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let writer = BufferWriter::new(buffer.clone());

        let subscriber = tracing_subscriber::fmt()
            .with_writer(writer)
            .with_ansi(false)
            .finish();

        let _ = ::tracing::subscriber::set_global_default(subscriber);

        Self { buffer }
    }

    /// Retorna o conteúdo dos logs capturados em formato `String`.
    pub fn get_logs(&self) -> String {
        if let Ok(guard) = self.buffer.lock() {
            String::from_utf8_lossy(&guard).to_string()
        } else {
            String::new()
        }
    }

    /// Limpa o buffer de logs capturados.
    pub fn clear(&self) {
        if let Ok(mut guard) = self.buffer.lock() {
            guard.clear();
        }
    }

    /// Verifica se uma determinada substring está contida nos logs capturados.
    pub fn contains(&self, expected: &str) -> bool {
        self.get_logs().contains(expected)
    }
}

impl Default for TracingTestHarness {
    fn default() -> Self {
        Self::init()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use savor_domain::*;
    use std::str::FromStr;

    #[test]
    fn test_tracing_harness_captures_correlated_spans() {
        let harness = TracingTestHarness::init();
        harness.clear();

        let req_id = RequestId::new();
        let host = HostKey::from_str("example.com").unwrap();
        let plan_id = PlanId::new();
        let job_id = JobId::new();
        let ext_id = ExtractorId::from_str("youtube").unwrap();
        let art_id = ArtifactId::new();

        {
            let _r_span = request_span(&req_id, Some(&host)).entered();
            ::tracing::info!("Processando requisição");

            {
                let _p_span = plan_span(&plan_id, Some(&req_id)).entered();
                ::tracing::info!("Criando plano");

                {
                    let _j_span = job_span(&job_id, Some(&plan_id), Some(&ext_id)).entered();
                    ::tracing::info!("Executando job");

                    {
                        let _a_span = artifact_span(&art_id, Some(&job_id)).entered();
                        ::tracing::info!("Gerando artefato");
                    }
                }
            }
        }

        let logs = harness.get_logs();
        assert!(harness.contains(&req_id.to_string()));
        assert!(harness.contains("example.com"));
        assert!(harness.contains(&plan_id.to_string()));
        assert!(harness.contains(&job_id.to_string()));
        assert!(harness.contains("youtube"));
        assert!(harness.contains(&art_id.to_string()));
        assert!(logs.contains("Processando requisição"));
        assert!(logs.contains("Criando plano"));
        assert!(logs.contains("Executando job"));
        assert!(logs.contains("Gerando artefato"));
    }
}
