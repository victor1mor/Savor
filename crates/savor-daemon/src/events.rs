#![deny(unsafe_code)]

//! Barramento de eventos do daemon para o SSE (`GET /v1/events`).
//!
//! Cada evento publicado recebe uma sequência global monotônica persistida no
//! `daemon_event_log` (via `DaemonEventRepository`). O cliente SSE usa essa
//! sequência como `Last-Event-ID`, permitindo reconexão sem perda de eventos.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use savor_api_types::event::EventEnvelope;
use savor_core::storage::{DaemonEventRepository, OutboxRepository, SqliteStorage};
use savor_core::traits::JobRepository;
use savor_domain::errors::SavorError;
use savor_domain::events::SavorEvent;
use tokio::sync::broadcast;

/// Limite padrão de replay por reconexão.
pub const REPLAY_LIMIT: u32 = 5000;

/// Bus central de eventos: persiste (seq global) e difunde para conectados.
pub struct ApiEventBus {
    repo: Arc<SqliteStorage>,
    tx: broadcast::Sender<(u64, SavorEvent)>,
    /// Seq global mais recente vista por este processo.
    last_seq: AtomicU64,
    /// Event IDs já difundidos (dedup do poller de outbox).
    published_ids: Mutex<HashMap<String, u64>>,
}

impl ApiEventBus {
    /// Cria o bus, carregando o cursor persistido (replay de reconexão).
    pub async fn new(repo: Arc<SqliteStorage>) -> Self {
        let (tx, _) = broadcast::channel(4096);
        let last_seq = repo.last_daemon_event_seq().await.unwrap_or(0);
        let mut published_ids = HashMap::new();
        if let Ok(events) = repo.get_daemon_events_after(0, REPLAY_LIMIT).await {
            for (seq, ev) in events {
                published_ids.insert(ev.event_id.to_string(), seq);
            }
        }
        Self {
            repo,
            tx,
            last_seq: AtomicU64::new(last_seq),
            published_ids: Mutex::new(published_ids),
        }
    }

    /// Grava o evento no log (idempotente) e o difunde se for novo.
    ///
    /// Usado pelo poller de outbox; para eventos já persistidos com seq
    /// conhecida, `publish_at` preserva a ordem global.
    pub async fn publish(&self, ev: &SavorEvent) -> u64 {
        let seq = self.repo.append_daemon_event(ev).await.unwrap_or(0);
        let mut known = self
            .published_ids
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let key = ev.event_id.to_string();
        if let std::collections::hash_map::Entry::Vacant(e) = known.entry(key) {
            e.insert(seq);
            let _ = self.tx.send((seq, ev.clone()));
        }
        self.last_seq.fetch_max(seq, Ordering::Relaxed);
        seq
    }

    /// Última sequência global gravada.
    pub fn last_seq(&self) -> u64 {
        self.last_seq.load(Ordering::Relaxed)
    }

    /// Assina o fluxo ao vivo de eventos (com buffer próprio).
    pub fn subscribe(&self) -> broadcast::Receiver<(u64, SavorEvent)> {
        self.tx.subscribe()
    }

    /// Replay: eventos com seq > `after` (Last-Event-ID) até o limite.
    pub async fn replay_after(
        &self,
        after: u64,
        limit: u64,
    ) -> Result<Vec<(u64, EventEnvelope)>, SavorError> {
        let events = self
            .repo
            .get_daemon_events_after(after, limit as u32)
            .await
            .map_err(|e| {
                SavorError::new(
                    "EVENT_REPLAY",
                    savor_domain::errors::ErrorCategory::Storage,
                    format!("falha ao reler eventos: {e}"),
                )
            })?;
        Ok(events
            .into_iter()
            .map(|(seq, ev)| (seq, event_to_envelope(&ev)))
            .collect())
    }
}

/// Converte um `SavorEvent` de domínio no envelope público estável da API v1.
pub fn event_to_envelope(ev: &SavorEvent) -> EventEnvelope {
    let payload = serde_json::to_value(&ev.payload).unwrap_or(serde_json::Value::Null);
    EventEnvelope {
        event_id: ev.event_id.to_string(),
        job_id: ev.job_id.map(|j| j.to_string()),
        sequence_number: ev.sequence_number,
        timestamp: ev.timestamp.clone(),
        schema_version: ev.schema_version,
        event_type: ev.payload.event_type().to_string(),
        payload,
    }
}

/// Roda em segundo plano e difunde novos eventos do outbox SQLite para o bus.
///
/// O outbox é a fonte de verdade de eventos de domínio; o poller replica para
/// o SSE mesmo quando a mudança foi feita por outros acessos (ex.: CLI).
pub struct OutboxPoller {
    storage: Arc<SqliteStorage>,
    bus: Arc<EventBusAlias>,
    interval: Duration,
    batch: u32,
}

pub type EventBusAlias = ApiEventBus;

impl OutboxPoller {
    pub fn new(storage: Arc<SqliteStorage>, bus: Arc<ApiEventBus>, batch: u32) -> Self {
        Self {
            storage,
            bus,
            interval: Duration::from_millis(250),
            batch: batch.clamp(1, 500),
        }
    }

    /// Executa uma varredura única do outbox difundindo eventos novos.
    pub async fn poll_once(&self) {
        if let Ok(jobs) = self.storage.list_jobs(self.batch, 0).await {
            for job in jobs {
                if let Ok(events) = self.storage.get_outbox_events(&job.id).await {
                    for ev in events {
                        self.bus.publish(&ev).await;
                    }
                }
            }
        }
    }

    /// Loop contínuo até o sinal de parada.
    pub async fn run(self: Arc<Self>, mut stop: tokio::sync::broadcast::Receiver<()>) {
        let mut tick = tokio::time::interval(self.interval);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        tick.tick().await;
        loop {
            tokio::select! {
                _ = stop.recv() => break,
                _ = tick.tick() => {
                    self.poll_once().await;
                }
            }
        }
    }
}
