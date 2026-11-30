//! Telemetry event shipping.
//!
//! The Clojure task deletes telemetry rows older than seven days, sends the
//! remaining rows in batches of 10,000, and deletes each batch only after the
//! receiver accepts it. The legacy aggregate report and the subscriber-email
//! fallback are separate parts of the same Clojure task and are not ported
//! here yet.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{TimeZone, Utc};
use transit::Value;
use uuid::Uuid;

use crate::{HandlerFailure, HandlerResult, ServiceError, Task, TaskHandler};

/// Rows fetched per send, matching the Clojure `batch-size`.
pub const TELEMETRY_BATCH_SIZE: i64 = 10_000;

/// One telemetry row ready for JSON serialisation.
#[derive(Debug, Clone, PartialEq)]
pub struct TelemetryEvent {
    /// Row id.
    pub id: Uuid,
    /// Event name.
    pub name: String,
    /// Event type.
    pub kind: String,
    /// Row source, always `telemetry:*`.
    pub source: String,
    /// Event time, in milliseconds since the epoch.
    pub tracked_at_ms: i64,
    /// Profile that produced the event.
    pub profile_id: Option<Uuid>,
    /// Trimmed properties.
    pub props: Value,
    /// Trimmed context.
    pub context: Value,
}

impl TelemetryEvent {
    /// The receiver expects an ISO 8601 instant.
    #[must_use]
    pub fn tracked_at(&self) -> String {
        Utc.timestamp_millis_opt(self.tracked_at_ms)
            .single()
            .map_or_else(String::new, |instant| instant.to_rfc3339())
    }
}

/// Outbound telemetry destination.
#[async_trait]
pub trait TelemetryEventSink: Send + Sync {
    /// Send one batch. `false` stops the run and leaves the rows in place.
    async fn send(&self, events: &[TelemetryEvent]) -> Result<bool, ServiceError>;
}

/// Database side of the telemetry event buffer.
#[async_trait]
pub trait TelemetryTasks: Send + Sync {
    /// Delete rows older than seven days.
    async fn gc(&self) -> Result<u64, ServiceError>;

    /// Read the next batch in `created_at` order.
    async fn fetch_batch(&self) -> Result<Vec<TelemetryEvent>, ServiceError>;

    /// Delete rows after a successful send.
    async fn delete_batch(&self, ids: &[Uuid]) -> Result<u64, ServiceError>;
}

pub(crate) struct TelemetryHandler {
    pub service: Arc<dyn TelemetryTasks>,
    pub sink: Arc<dyn TelemetryEventSink>,
    pub enabled: bool,
    pub audit_log_enabled: bool,
}

#[async_trait]
impl TaskHandler for TelemetryHandler {
    async fn handle(&self, task: &Task) -> Result<HandlerResult, HandlerFailure> {
        let send = bool_prop(&task.props, "send?", true);
        let enabled = bool_prop(&task.props, "enabled?", self.enabled);
        if !send || !enabled {
            return Ok(HandlerResult::Completed);
        }

        self.service
            .gc()
            .await
            .map_err(|error| HandlerFailure::new(error.message()))?;
        if self.audit_log_enabled {
            return Ok(HandlerResult::Completed);
        }

        loop {
            let batch = self
                .service
                .fetch_batch()
                .await
                .map_err(|error| HandlerFailure::new(error.message()))?;
            if batch.is_empty() {
                return Ok(HandlerResult::Completed);
            }
            let accepted = self
                .sink
                .send(&batch)
                .await
                .map_err(|error| HandlerFailure::new(error.message()))?;
            if !accepted {
                return Ok(HandlerResult::Completed);
            }
            let ids: Vec<Uuid> = batch.iter().map(|event| event.id).collect();
            self.service
                .delete_batch(&ids)
                .await
                .map_err(|error| HandlerFailure::new(error.message()))?;
        }
    }
}

fn bool_prop(props: &transit::Map, name: &str, default: bool) -> bool {
    match props.get_kw(name) {
        Some(Value::Bool(value)) => *value,
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };

    use super::*;
    use crate::SubmitOptions;

    struct FakeTasks {
        gc_calls: AtomicUsize,
        batches: Mutex<Vec<Vec<TelemetryEvent>>>,
        deleted: Mutex<Vec<Uuid>>,
    }

    #[async_trait]
    impl TelemetryTasks for FakeTasks {
        async fn gc(&self) -> Result<u64, ServiceError> {
            self.gc_calls.fetch_add(1, Ordering::SeqCst);
            Ok(1)
        }

        async fn fetch_batch(&self) -> Result<Vec<TelemetryEvent>, ServiceError> {
            let mut batches = self.batches.lock().expect("lock");
            if batches.is_empty() {
                Ok(Vec::new())
            } else {
                Ok(batches.remove(0))
            }
        }

        async fn delete_batch(&self, ids: &[Uuid]) -> Result<u64, ServiceError> {
            self.deleted.lock().expect("lock").extend_from_slice(ids);
            Ok(ids.len() as u64)
        }
    }

    #[derive(Default)]
    struct FakeSink {
        sent: Mutex<Vec<usize>>,
        accept: bool,
    }

    #[async_trait]
    impl TelemetryEventSink for FakeSink {
        async fn send(&self, events: &[TelemetryEvent]) -> Result<bool, ServiceError> {
            self.sent.lock().expect("lock").push(events.len());
            Ok(self.accept)
        }
    }

    fn event(id: u128) -> TelemetryEvent {
        TelemetryEvent {
            id: Uuid::from_u128(id),
            name: "create-file".into(),
            kind: "action".into(),
            source: "telemetry:frontend".into(),
            tracked_at_ms: 1_800_000_000_000,
            profile_id: None,
            props: Value::Map(transit::Map::new()),
            context: Value::Map(transit::Map::new()),
        }
    }

    fn task(props: transit::Map) -> Task {
        Task::new(
            Uuid::from_u128(1),
            "acme",
            SubmitOptions::new("telemetry").props(props),
            Utc.timestamp_opt(1_800_000_000, 0)
                .single()
                .expect("instant"),
        )
    }

    fn handler(service: Arc<FakeTasks>, sink: Arc<FakeSink>) -> TelemetryHandler {
        TelemetryHandler {
            service,
            sink,
            enabled: true,
            audit_log_enabled: false,
        }
    }

    #[tokio::test]
    async fn ships_every_batch_and_deletes_it() {
        let service = Arc::new(FakeTasks {
            gc_calls: AtomicUsize::new(0),
            batches: Mutex::new(vec![vec![event(1), event(2)], vec![event(3)]]),
            deleted: Mutex::new(Vec::new()),
        });
        let sink = Arc::new(FakeSink {
            accept: true,
            ..FakeSink::default()
        });

        handler(Arc::clone(&service), sink.clone())
            .handle(&task(transit::Map::new()))
            .await
            .expect("handler");

        assert_eq!(service.gc_calls.load(Ordering::SeqCst), 1);
        assert_eq!(*sink.sent.lock().expect("lock"), vec![2, 1]);
        assert_eq!(service.deleted.lock().expect("lock").len(), 3);
    }

    #[tokio::test]
    async fn a_rejected_batch_is_not_deleted() {
        let service = Arc::new(FakeTasks {
            gc_calls: AtomicUsize::new(0),
            batches: Mutex::new(vec![vec![event(1)]]),
            deleted: Mutex::new(Vec::new()),
        });
        let sink = Arc::new(FakeSink::default());

        handler(Arc::clone(&service), sink)
            .handle(&task(transit::Map::new()))
            .await
            .expect("handler");

        assert!(service.deleted.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn audit_log_mode_skips_event_shipping() {
        let service = Arc::new(FakeTasks {
            gc_calls: AtomicUsize::new(0),
            batches: Mutex::new(Vec::new()),
            deleted: Mutex::new(Vec::new()),
        });
        let sink = Arc::new(FakeSink::default());
        let handler = TelemetryHandler {
            service: Arc::clone(&service) as Arc<dyn TelemetryTasks>,
            sink: sink.clone(),
            enabled: true,
            audit_log_enabled: true,
        };

        handler
            .handle(&task(transit::Map::new()))
            .await
            .expect("handler");

        assert_eq!(service.gc_calls.load(Ordering::SeqCst), 1);
        assert!(sink.sent.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn task_props_can_disable_the_run() {
        let service = Arc::new(FakeTasks {
            gc_calls: AtomicUsize::new(0),
            batches: Mutex::new(Vec::new()),
            deleted: Mutex::new(Vec::new()),
        });
        let sink = Arc::new(FakeSink::default());
        let mut props = transit::Map::new();
        props.insert(Value::kw("send?"), Value::Bool(false));

        handler(Arc::clone(&service), sink)
            .handle(&task(props))
            .await
            .expect("handler");

        assert_eq!(service.gc_calls.load(Ordering::SeqCst), 0);
    }
}
