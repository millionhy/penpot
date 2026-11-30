//! Audit-log maintenance boundaries.
//!
//! `audit-log-archive` selects one chunk of unarchived rows while holding
//! `FOR UPDATE SKIP LOCKED`, gives the decoded rows to a sink, and marks the
//! chunk only after the sink accepts it. `audit-log-gc` removes rows that a
//! previous archive run marked.
//!
//! The SQL adapters live in the `pg` crate; the outbound sender lives in the
//! server. This module keeps the retry and stop rules testable.

use async_trait::async_trait;
use transit::Value;
use uuid::Uuid;

use crate::{HandlerFailure, HandlerResult, ServiceError, Task, TaskHandler};

/// Rows read by one archive query, matching the Clojure `LIMIT 128`.
pub const AUDIT_ARCHIVE_BATCH: i64 = 128;

/// Pause between archive chunks, matching `px/sleep 100`.
pub const AUDIT_ARCHIVE_PAUSE_MS: u64 = 100;

/// One row of `audit_log` in the shape the archive sink consumes.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditLogEvent {
    /// Row id.
    pub id: Uuid,
    /// Event name.
    pub name: String,
    /// Origin, for example `frontend` or `telemetry:frontend`.
    pub source: String,
    /// Event type.
    pub kind: String,
    /// Time the event happened, in milliseconds since the epoch.
    pub tracked_at_ms: i64,
    /// Time the row was written, in milliseconds since the epoch.
    pub created_at_ms: i64,
    /// Profile that produced the event.
    pub profile_id: Option<Uuid>,
    /// Client address, already formatted as text.
    pub ip_addr: String,
    /// Event properties.
    pub props: Value,
    /// Request context.
    pub context: Value,
}

/// Outbound archive destination.
#[async_trait]
pub trait AuditArchiveSink: Send + Sync {
    /// Send one chunk. `false` leaves the chunk unmarked for the next run.
    async fn send(&self, events: &[AuditLogEvent]) -> Result<bool, ServiceError>;
}

/// Database side of the two audit-log tasks.
#[async_trait]
pub trait AuditLogTasks: Send + Sync {
    /// Lock and archive one chunk. Returns the number of rows marked.
    ///
    /// Returns zero when no rows are pending or when the sink rejects the
    /// chunk. Rejections are not retried in this run; the rows stay pending.
    async fn archive_chunk(&self, sink: &dyn AuditArchiveSink) -> Result<u64, ServiceError>;

    /// Delete every row whose `archived_at` is set.
    async fn gc(&self) -> Result<u64, ServiceError>;
}

pub(crate) struct AuditLogArchiveHandler {
    pub service: std::sync::Arc<dyn AuditLogTasks>,
    pub sink: std::sync::Arc<dyn AuditArchiveSink>,
}

#[async_trait]
impl TaskHandler for AuditLogArchiveHandler {
    async fn handle(&self, _task: &Task) -> Result<HandlerResult, HandlerFailure> {
        loop {
            let archived = self
                .service
                .archive_chunk(self.sink.as_ref())
                .await
                .map_err(|error| HandlerFailure::new(error.message()))?;
            if archived == 0 {
                return Ok(HandlerResult::Completed);
            }
            tracing::trace!(archived, "archived audit log chunk");
            tokio::time::sleep(std::time::Duration::from_millis(AUDIT_ARCHIVE_PAUSE_MS)).await;
        }
    }
}

pub(crate) struct AuditLogGcHandler {
    pub service: std::sync::Arc<dyn AuditLogTasks>,
}

#[async_trait]
impl TaskHandler for AuditLogGcHandler {
    async fn handle(&self, _task: &Task) -> Result<HandlerResult, HandlerFailure> {
        self.service
            .gc()
            .await
            .map(|_| HandlerResult::Completed)
            .map_err(|error| HandlerFailure::new(error.message()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    use super::*;
    use crate::SubmitOptions;
    use chrono::{TimeZone, Utc};

    struct FakeTasks {
        chunks: Vec<u64>,
        index: AtomicUsize,
        gc_calls: AtomicUsize,
    }

    #[async_trait]
    impl AuditLogTasks for FakeTasks {
        async fn archive_chunk(&self, _sink: &dyn AuditArchiveSink) -> Result<u64, ServiceError> {
            let index = self.index.fetch_add(1, Ordering::SeqCst);
            Ok(self.chunks.get(index).copied().unwrap_or(0))
        }

        async fn gc(&self) -> Result<u64, ServiceError> {
            self.gc_calls.fetch_add(1, Ordering::SeqCst);
            Ok(3)
        }
    }

    struct NullSink;

    #[async_trait]
    impl AuditArchiveSink for NullSink {
        async fn send(&self, _events: &[AuditLogEvent]) -> Result<bool, ServiceError> {
            Ok(true)
        }
    }

    fn task(name: &str) -> Task {
        Task::new(
            Uuid::from_u128(7),
            "acme",
            SubmitOptions::new(name),
            Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0)
                .single()
                .expect("instant"),
        )
    }

    #[tokio::test]
    async fn archive_drains_chunks_until_empty() {
        let service = Arc::new(FakeTasks {
            chunks: vec![128, 3],
            index: AtomicUsize::new(0),
            gc_calls: AtomicUsize::new(0),
        });
        let handler = AuditLogArchiveHandler {
            service: Arc::clone(&service) as Arc<dyn AuditLogTasks>,
            sink: Arc::new(NullSink),
        };

        let result = handler.handle(&task("audit-log-archive")).await.unwrap();

        assert_eq!(result, HandlerResult::Completed);
        assert_eq!(service.index.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn archive_stops_as_soon_as_the_sink_rejects_a_chunk() {
        let service = Arc::new(FakeTasks {
            chunks: vec![0],
            index: AtomicUsize::new(0),
            gc_calls: AtomicUsize::new(0),
        });
        let handler = AuditLogArchiveHandler {
            service: Arc::clone(&service) as Arc<dyn AuditLogTasks>,
            sink: Arc::new(NullSink),
        };

        handler.handle(&task("audit-log-archive")).await.unwrap();

        assert_eq!(service.index.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn gc_runs_once() {
        let service = Arc::new(FakeTasks {
            chunks: Vec::new(),
            index: AtomicUsize::new(0),
            gc_calls: AtomicUsize::new(0),
        });
        let handler = AuditLogGcHandler {
            service: Arc::clone(&service) as Arc<dyn AuditLogTasks>,
        };

        handler.handle(&task("audit-log-gc")).await.unwrap();

        assert_eq!(service.gc_calls.load(Ordering::SeqCst), 1);
    }
}
