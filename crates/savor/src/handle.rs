use savor_domain::{
    errors::{SavorError, SavorResult},
    events::SavorEvent,
    ids::JobId,
    job::Job,
};
use savor_storage::{sqlite::SqliteStorage, JobRepository, OutboxRepository};
use std::{collections::VecDeque, sync::Arc, time::Duration};
use tokio_stream::Stream;

pub struct JobHandle {
    job_id: JobId,
    storage: Arc<SqliteStorage>,
}

impl JobHandle {
    pub(crate) fn new(job_id: JobId, storage: Arc<SqliteStorage>) -> Self {
        Self { job_id, storage }
    }
    pub fn id(&self) -> &JobId {
        &self.job_id
    }
    pub async fn cancel(&self) -> SavorResult<bool> {
        self.storage
            .cancel_job(&self.job_id)
            .await
            .map_err(storage_error)
    }

    /// Waits for persisted terminal state, including failures and cancellation.
    pub async fn wait(&self) -> SavorResult<Job> {
        loop {
            let job = self
                .storage
                .get_job(&self.job_id)
                .await
                .map_err(storage_error)?
                .ok_or_else(|| SavorError::storage("JOB_NOT_FOUND", "Job no longer exists"))?;
            if job.state.is_terminal() {
                return Ok(job);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Replays durable events, then follows them until the job is terminal.
    pub fn events(&self) -> impl Stream<Item = SavorEvent> {
        let storage = self.storage.clone();
        let id = self.job_id;
        futures_util::stream::unfold(
            (0, VecDeque::new(), false),
            move |(mut cursor, mut pending, mut done)| {
                let storage = storage.clone();
                async move {
                    loop {
                        if let Some(event) = pending.pop_front() {
                            return Some((event, (cursor, pending, done)));
                        }
                        if done {
                            return None;
                        }
                        // Read terminal state first so a concurrent completion cannot lose its final event.
                        done = match storage.get_job(&id).await {
                            Ok(Some(job)) => job.state.is_terminal(),
                            _ => return None,
                        };
                        let mut events = match storage.get_outbox_events(&id).await {
                            Ok(events) => events,
                            Err(_) => return None,
                        };
                        events.sort_by_key(|event| event.sequence_number);
                        for event in events {
                            if event.sequence_number > cursor {
                                cursor = event.sequence_number;
                                pending.push_back(event);
                            }
                        }
                        if pending.is_empty() && !done {
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                    }
                }
            },
        )
    }
}
fn storage_error(error: impl std::fmt::Display) -> SavorError {
    SavorError::storage("STORAGE_ERROR", error.to_string())
}
