#![deny(unsafe_code)]

//! Módulo de agendamento (Scheduler) e trabalhadores internos (Workers) do Savor.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use savor_domain::errors::SavorResult;
use savor_domain::ids::WorkerId;
use savor_domain::job::{AgingPolicy, Job};
use savor_storage::JobRepository;

/// Trait soberana para processadores de Jobs executados pelos workers do scheduler.
#[async_trait]
pub trait JobProcessor: Send + Sync {
    /// Executa o processamento do Job reservado.
    async fn process_job(&self, job: &Job) -> SavorResult<()>;
}

/// Configurações operacionais dos workers do scheduler.
#[derive(Debug, Clone)]
pub struct WorkerConfig {
    /// Número de workers paralelos no pool.
    pub num_workers: usize,
    /// Tempo de vida (TTL) do lease obtido pelo worker.
    pub lease_ttl: Duration,
    /// Intervalo de renovação periódica (heartbeat) do lease durante o processamento.
    pub renew_interval: Duration,
    /// Intervalo de sondagem (polling) da fila quando não há jobs disponíveis.
    pub poll_interval: Duration,
    /// Política de aging de prioridade para a fila de jobs.
    pub aging_policy: AgingPolicy,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            num_workers: 4,
            lease_ttl: Duration::from_secs(30),
            renew_interval: Duration::from_secs(10),
            poll_interval: Duration::from_millis(50),
            aging_policy: AgingPolicy::default(),
        }
    }
}

/// Orquestrador de agendamento e pool de workers internos.
pub struct JobScheduler<R, P> {
    repo: Arc<R>,
    processor: Arc<P>,
    config: WorkerConfig,
    shutdown_tx: Option<tokio::sync::broadcast::Sender<()>>,
    handles: Vec<tokio::task::JoinHandle<()>>,
}

impl<R, P> JobScheduler<R, P>
where
    R: JobRepository + 'static,
    P: JobProcessor + 'static,
{
    /// Cria um novo `JobScheduler` associado ao repositório, processador e configuração informados.
    pub fn new(repo: Arc<R>, processor: Arc<P>, config: WorkerConfig) -> Self {
        Self {
            repo,
            processor,
            config,
            shutdown_tx: None,
            handles: Vec::new(),
        }
    }

    /// Inicia o pool de workers assíncronos em segundo plano.
    pub fn start(&mut self) {
        if self.shutdown_tx.is_some() {
            return;
        }
        let (tx, _) = tokio::sync::broadcast::channel(1);
        self.shutdown_tx = Some(tx.clone());

        for _ in 0..self.config.num_workers {
            let repo = Arc::clone(&self.repo);
            let processor = Arc::clone(&self.processor);
            let config = self.config.clone();
            let mut rx = tx.subscribe();

            let handle = tokio::spawn(async move {
                let worker_id = WorkerId::new();

                loop {
                    tokio::select! {
                        _ = rx.recv() => {
                            break;
                        }
                        _ = tokio::time::sleep(config.poll_interval) => {
                            match repo.lease_next_with_aging(worker_id, config.lease_ttl, config.aging_policy).await {
                                Ok(Some(job)) => {
                                    let stopping = {
                                    let process = processor.process_job(&job);
                                    tokio::pin!(process);
                                    let mut heartbeat = tokio::time::interval(config.renew_interval);
                                    loop {
                                        tokio::select! {
                                            _ = &mut process => break false,
                                            _ = rx.recv() => break true,
                                            _ = heartbeat.tick() => {
                                                if !matches!(repo.renew_lease(&job.id, worker_id, config.lease_ttl).await, Ok(true)) {
                                                    break false;
                                                }
                                            }
                                        }
                                    }
                                    };
                                    // Drop the transfer before releasing ownership to another worker.
                                    let _ = repo.release_lease(&job.id, worker_id).await;
                                    if stopping { break; }
                                }
                                Ok(None) => {
                                    // Fila vazia
                                }
                                Err(_err) => {
                                    // Erro no repositório de dados
                                }
                            }
                        }
                    }
                }
            });

            self.handles.push(handle);
        }
    }

    /// Executa o encerramento gracioso de todos os workers iniciados.
    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }

        for handle in self.handles.drain(..) {
            let _ = handle.await;
        }
    }
}

impl<R, P> Drop for JobScheduler<R, P> {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}
