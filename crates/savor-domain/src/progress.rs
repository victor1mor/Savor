//! Mecanismos de throttling e controle de frequência para eventos de progresso de transferência.

use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};

use crate::errors::SavorResult;
use crate::events::{DomainEventPayload, JobEventSequencer, SavorEvent};
use crate::ids::JobId;

/// Intervalo padrão de throttling para eventos de progresso (250 ms).
pub const DEFAULT_PROGRESS_INTERVAL_MS: u64 = 250;

/// Configuração de throttling para emissão de eventos de progresso.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressThrottleConfig {
    /// Intervalo de tempo mínimo entre a emissão de dois eventos sucessivos de progresso.
    pub min_interval: Duration,
    /// Mínimo de bytes transferidos antes de permitir um novo evento (opcional).
    pub min_bytes_delta: Option<u64>,
}

impl ProgressThrottleConfig {
    /// Cria uma nova configuração com o intervalo de tempo especificado e sem delta mínimo de bytes.
    pub fn new(min_interval: Duration) -> Self {
        Self {
            min_interval,
            min_bytes_delta: None,
        }
    }

    /// Adiciona a exigência de um delta mínimo de bytes transferidos.
    pub fn with_min_bytes_delta(mut self, min_bytes_delta: u64) -> Self {
        self.min_bytes_delta = Some(min_bytes_delta);
        self
    }
}

impl Default for ProgressThrottleConfig {
    fn default() -> Self {
        Self::new(Duration::from_millis(DEFAULT_PROGRESS_INTERVAL_MS))
    }
}

/// Instantâneo dos dados de progresso de transferência de um Job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressSnapshot {
    /// Identificador do Job.
    pub job_id: JobId,
    /// Bytes já transferidos.
    pub bytes_downloaded: u64,
    /// Tamanho total esperado em bytes (se conhecido).
    pub total_bytes: Option<u64>,
    /// Velocidade atual em bytes por segundo (se disponível).
    pub speed_bps: Option<u64>,
    /// Estimativa de tempo restante em segundos (se disponível).
    pub eta_seconds: Option<u64>,
    /// Índice do fragmento atual (para HLS/DASH).
    pub fragment_index: Option<u32>,
    /// Total de fragmentos planejados (para HLS/DASH).
    pub total_fragments: Option<u32>,
    /// Número da tentativa atual de download.
    pub attempt: u32,
}

impl ProgressSnapshot {
    /// Verifica se o instantâneo representa uma conclusão completa (100% dos bytes ou fragmentos).
    pub fn is_complete(&self) -> bool {
        let bytes_complete = self
            .total_bytes
            .is_some_and(|total| total > 0 && self.bytes_downloaded >= total);

        let fragments_complete = match (self.fragment_index, self.total_fragments) {
            (Some(idx), Some(total)) => total > 0 && idx >= total,
            _ => false,
        };

        bytes_complete || fragments_complete
    }

    /// Converte o instantâneo em um `DomainEventPayload::TransferProgressed`.
    pub fn to_event_payload(&self) -> DomainEventPayload {
        DomainEventPayload::TransferProgressed {
            job_id: self.job_id,
            bytes_downloaded: self.bytes_downloaded,
            total_bytes: self.total_bytes,
            speed_bps: self.speed_bps,
            eta_seconds: self.eta_seconds,
            fragment_index: self.fragment_index,
            total_fragments: self.total_fragments,
            attempt: self.attempt,
        }
    }
}

/// Controlador de frequência (throttler) para determinar se um evento de progresso deve ser emitido.
#[derive(Debug, Clone)]
pub struct ProgressThrottler {
    config: ProgressThrottleConfig,
    last_emitted_at: Option<SystemTime>,
    last_emitted_bytes: u64,
    last_emitted_fragment: Option<u32>,
    is_first_event: bool,
}

impl ProgressThrottler {
    /// Cria um novo `ProgressThrottler` com a configuração especificada.
    pub fn new(config: ProgressThrottleConfig) -> Self {
        Self {
            config,
            last_emitted_at: None,
            last_emitted_bytes: 0,
            last_emitted_fragment: None,
            is_first_event: true,
        }
    }

    /// Retorna a configuração atual.
    pub fn config(&self) -> &ProgressThrottleConfig {
        &self.config
    }

    /// Determina se o instantâneo deve ser emitido com base no tempo atual, deltas e estado de conclusão.
    pub fn should_emit(&self, snapshot: &ProgressSnapshot, now: SystemTime) -> bool {
        // 1. O primeiro evento de progresso é sempre emitido
        if self.is_first_event {
            return true;
        }

        // 2. O evento de conclusão (100%) é sempre emitido
        if snapshot.is_complete() {
            return true;
        }

        // 3. Verifica a condição de tempo decorrido
        let time_allowed = match self.last_emitted_at {
            None => true,
            Some(last_time) => match now.duration_since(last_time) {
                Ok(elapsed) => elapsed >= self.config.min_interval,
                Err(_) => true, // Relógio retrocedeu; permite emissão por segurança
            },
        };

        if !time_allowed {
            return false;
        }

        // 4. Verifica o delta mínimo de bytes (se configurado)
        if let Some(min_bytes) = self.config.min_bytes_delta {
            let bytes_diff = snapshot
                .bytes_downloaded
                .saturating_sub(self.last_emitted_bytes);
            if bytes_diff < min_bytes && !snapshot.is_complete() {
                return false;
            }
        }

        true
    }

    /// Registra que um evento foi emitido no tempo `now` com os dados do instantâneo.
    pub fn record_emission(&mut self, snapshot: &ProgressSnapshot, now: SystemTime) {
        self.last_emitted_at = Some(now);
        self.last_emitted_bytes = snapshot.bytes_downloaded;
        self.last_emitted_fragment = snapshot.fragment_index;
        self.is_first_event = false;
    }

    /// Processa o instantâneo. Retorna `true` se deve ser emitido e atualiza o estado interno.
    pub fn process(&mut self, snapshot: &ProgressSnapshot, now: SystemTime) -> bool {
        if self.should_emit(snapshot, now) {
            self.record_emission(snapshot, now);
            true
        } else {
            false
        }
    }

    /// Reinicia o estado do throttler (ex: para reutilização ou reinício de tentativa).
    pub fn reset(&mut self) {
        self.last_emitted_at = None;
        self.last_emitted_bytes = 0;
        self.last_emitted_fragment = None;
        self.is_first_event = true;
    }
}

impl Default for ProgressThrottler {
    fn default() -> Self {
        Self::new(ProgressThrottleConfig::default())
    }
}

/// Emissor de progresso integrado ao `JobEventSequencer` e `ProgressThrottler`.
#[derive(Debug, Clone)]
pub struct ProgressEmitter {
    sequencer: JobEventSequencer,
    throttler: ProgressThrottler,
}

impl ProgressEmitter {
    /// Cria um novo `ProgressEmitter` associando um sequenciador de eventos e configuração de throttling.
    pub fn new(sequencer: JobEventSequencer, config: ProgressThrottleConfig) -> Self {
        Self {
            sequencer,
            throttler: ProgressThrottler::new(config),
        }
    }

    /// Retorna uma referência imutável ao sequenciador de eventos subjacente.
    pub fn sequencer(&self) -> &JobEventSequencer {
        &self.sequencer
    }

    /// Retorna uma referência mutável ao sequenciador de eventos subjacente.
    pub fn sequencer_mut(&mut self) -> &mut JobEventSequencer {
        &mut self.sequencer
    }

    /// Retorna uma referência imutável ao throttler de progresso.
    pub fn throttler(&self) -> &ProgressThrottler {
        &self.throttler
    }

    /// Tenta emitir um evento de progresso.
    ///
    /// Se a emissão for permitida pelo throttler, incrementa a sequência do job e retorna `Ok(Some(SavorEvent))`.
    /// Caso contrário (throttled), retorna `Ok(None)`.
    pub fn emit_progress(
        &mut self,
        timestamp: impl Into<String>,
        snapshot: &ProgressSnapshot,
        now: SystemTime,
    ) -> SavorResult<Option<SavorEvent>> {
        if self.throttler.process(snapshot, now) {
            let event = self
                .sequencer
                .next_event(timestamp, snapshot.to_event_payload())?;
            Ok(Some(event))
        } else {
            Ok(None)
        }
    }

    /// Força a emissão imediata de um evento de progresso (ex: no `flush` final), ignorando intervalos.
    pub fn force_emit_progress(
        &mut self,
        timestamp: impl Into<String>,
        snapshot: &ProgressSnapshot,
        now: SystemTime,
    ) -> SavorResult<SavorEvent> {
        self.throttler.record_emission(snapshot, now);
        self.sequencer
            .next_event(timestamp, snapshot.to_event_payload())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_progress_snapshot_is_complete() {
        let job_id = JobId::new();

        let partial = ProgressSnapshot {
            job_id,
            bytes_downloaded: 500,
            total_bytes: Some(1000),
            speed_bps: None,
            eta_seconds: None,
            fragment_index: None,
            total_fragments: None,
            attempt: 1,
        };
        assert!(!partial.is_complete());

        let complete_bytes = ProgressSnapshot {
            job_id,
            bytes_downloaded: 1000,
            total_bytes: Some(1000),
            speed_bps: None,
            eta_seconds: None,
            fragment_index: None,
            total_fragments: None,
            attempt: 1,
        };
        assert!(complete_bytes.is_complete());

        let complete_fragments = ProgressSnapshot {
            job_id,
            bytes_downloaded: 400,
            total_bytes: None,
            speed_bps: None,
            eta_seconds: None,
            fragment_index: Some(10),
            total_fragments: Some(10),
            attempt: 1,
        };
        assert!(complete_fragments.is_complete());
    }

    #[test]
    fn test_throttler_first_and_final_always_emit() {
        let job_id = JobId::new();
        let config = ProgressThrottleConfig::new(Duration::from_secs(10));
        let mut throttler = ProgressThrottler::new(config);
        let start_time = SystemTime::UNIX_EPOCH;

        let snap1 = ProgressSnapshot {
            job_id,
            bytes_downloaded: 10,
            total_bytes: Some(1000),
            speed_bps: None,
            eta_seconds: None,
            fragment_index: None,
            total_fragments: None,
            attempt: 1,
        };

        // 1º evento sempre emitido
        assert!(throttler.process(&snap1, start_time));

        // 2º evento 1 segundo depois (< 10s min_interval) -> Throttled
        let snap2 = ProgressSnapshot {
            bytes_downloaded: 500,
            ..snap1.clone()
        };
        let time_1s = start_time + Duration::from_secs(1);
        assert!(!throttler.process(&snap2, time_1s));

        // 3º evento é a conclusão (100%) -> Sempre emitido mesmo antes de 10s
        let snap_complete = ProgressSnapshot {
            bytes_downloaded: 1000,
            ..snap1
        };
        assert!(throttler.process(&snap_complete, time_1s));
    }
}
