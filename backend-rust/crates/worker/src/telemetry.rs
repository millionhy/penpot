//! Telemetry reporting.
//!
//! The task always ships the legacy aggregate report first, then ships
//! telemetry-mode audit rows in batches of 10,000 when `audit-log` is off.
//! With telemetry disabled, only subscribed emails are sent on non-official
//! deployments.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use chrono::{TimeZone, Utc};
use rand::Rng;
use transit::Value;
use uuid::Uuid;

use crate::{HandlerFailure, HandlerResult, ServiceError, Task, TaskHandler};

/// Rows fetched per send, matching the Clojure `batch-size`.
pub const TELEMETRY_BATCH_SIZE: i64 = 10_000;

/// Default upper bound for the randomised start delay, matching Clojure.
pub const TELEMETRY_START_DELAY_MS: u64 = 10_000;

/// Aggregate counters collected by the legacy report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LegacyStats {
    /// Teams.
    pub total_teams: i64,
    /// Projects.
    pub total_projects: i64,
    /// Files.
    pub total_files: i64,
    /// Profiles.
    pub total_users: i64,
    /// Team font variants.
    pub total_fonts: i64,
    /// Comments.
    pub total_comments: i64,
    /// File changes created today.
    pub total_file_changes: i64,
    /// Distinct files changed today.
    pub total_touched_files: i64,
    /// Average projects per team.
    pub avg_projects_on_team: Option<i64>,
    /// Largest project count on a team.
    pub max_projects_on_team: Option<i64>,
    /// Average files per project.
    pub avg_files_on_project: Option<i64>,
    /// Largest file count in a project.
    pub max_files_on_project: Option<i64>,
    /// Average comment threads per file.
    pub avg_comment_threads_on_file: Option<i64>,
    /// Largest comment-thread count on a file.
    pub max_comment_threads_on_file: Option<i64>,
    /// Average members per team.
    pub avg_users_on_team: Option<i64>,
    /// Largest member count on a team.
    pub max_users_on_team: Option<i64>,
    /// Distinct email domains, sorted.
    pub email_domains: Vec<String>,
    /// Authentication backend counts.
    pub auth_backends: Vec<(String, i64)>,
    /// Telemetry events recorded today.
    pub total_events: i64,
    /// Event counts by name, highest first.
    pub event_counters: Vec<(String, i64)>,
}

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

/// Database side of the legacy aggregate report.
#[async_trait]
pub trait TelemetryLegacyTasks: Send + Sync {
    /// Collect the aggregate statistics.
    async fn legacy_stats(&self) -> Result<LegacyStats, ServiceError>;

    /// Profiles with the newsletter preference enabled.
    async fn subscriptions(&self) -> Result<Vec<String>, ServiceError>;
}

/// Outbound destination for the legacy aggregate report.
#[async_trait]
pub trait TelemetryLegacySink: Send + Sync {
    /// Send the report. `None` stats produce the limited newsletter report.
    ///
    /// Returns `Ok(false)` when the endpoint rejects the payload.
    async fn send(
        &self,
        stats: Option<&LegacyStats>,
        subscriptions: &[String],
    ) -> Result<bool, ServiceError>;
}

pub(crate) struct TelemetryHandler {
    pub service: Arc<dyn TelemetryTasks>,
    pub sink: Arc<dyn TelemetryEventSink>,
    pub legacy: Arc<dyn TelemetryLegacyTasks>,
    pub legacy_sink: Arc<dyn TelemetryLegacySink>,
    pub enabled: bool,
    pub audit_log_enabled: bool,
    pub telemetry_excluded: bool,
    pub startup_delay_ms: u64,
}

#[async_trait]
impl TaskHandler for TelemetryHandler {
    async fn handle(&self, task: &Task) -> Result<HandlerResult, HandlerFailure> {
        let send = bool_prop(&task.props, "send?", true);
        let enabled = bool_prop(&task.props, "enabled?", self.enabled);
        if !send {
            return Ok(HandlerResult::Completed);
        }

        if !enabled {
            if !self.telemetry_excluded {
                let subscriptions = self
                    .legacy
                    .subscriptions()
                    .await
                    .map_err(|error| HandlerFailure::new(error.message()))?;
                if !subscriptions.is_empty() {
                    self.sleep_before_send().await;
                    self.send_legacy(None, &subscriptions).await;
                }
            }
            return Ok(HandlerResult::Completed);
        }

        self.service
            .gc()
            .await
            .map_err(|error| HandlerFailure::new(error.message()))?;
        self.sleep_before_send().await;
        self.send_full_legacy().await;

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
                break;
            }
            let ids: Vec<Uuid> = batch.iter().map(|event| event.id).collect();
            self.service
                .delete_batch(&ids)
                .await
                .map_err(|error| HandlerFailure::new(error.message()))?;
        }
        Ok(HandlerResult::Completed)
    }
}

impl TelemetryHandler {
    async fn send_full_legacy(&self) {
        let stats = match self.legacy.legacy_stats().await {
            Ok(stats) => stats,
            Err(error) => {
                tracing::warn!(%error, "unable to collect legacy telemetry");
                return;
            }
        };
        let subscriptions = match self.legacy.subscriptions().await {
            Ok(subscriptions) => subscriptions,
            Err(error) => {
                tracing::warn!(%error, "unable to read telemetry subscriptions");
                Vec::new()
            }
        };
        self.send_legacy(Some(&stats), &subscriptions).await;
    }

    async fn send_legacy(&self, stats: Option<&LegacyStats>, subscriptions: &[String]) {
        match self.legacy_sink.send(stats, subscriptions).await {
            Ok(true) => {}
            Ok(false) => tracing::warn!("telemetry legacy report was rejected"),
            Err(error) => tracing::warn!(%error, "unable to send legacy report"),
        }
    }

    async fn sleep_before_send(&self) {
        if self.startup_delay_ms == 0 {
            return;
        }
        let millis = rand::thread_rng().gen_range(0..=self.startup_delay_ms);
        tokio::time::sleep(Duration::from_millis(millis)).await;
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

    struct FakeLegacy {
        stats_calls: AtomicUsize,
        subscriptions: Vec<String>,
    }

    #[async_trait]
    impl TelemetryLegacyTasks for FakeLegacy {
        async fn legacy_stats(&self) -> Result<LegacyStats, ServiceError> {
            self.stats_calls.fetch_add(1, Ordering::SeqCst);
            Ok(LegacyStats {
                total_teams: 2,
                ..LegacyStats::default()
            })
        }

        async fn subscriptions(&self) -> Result<Vec<String>, ServiceError> {
            Ok(self.subscriptions.clone())
        }
    }

    #[derive(Default)]
    struct FakeLegacySink {
        reports: Mutex<Vec<(bool, usize)>>,
    }

    #[async_trait]
    impl TelemetryLegacySink for FakeLegacySink {
        async fn send(
            &self,
            stats: Option<&LegacyStats>,
            subscriptions: &[String],
        ) -> Result<bool, ServiceError> {
            self.reports
                .lock()
                .expect("lock")
                .push((stats.is_some(), subscriptions.len()));
            Ok(true)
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

    fn legacy(subscriptions: &[&str]) -> Arc<FakeLegacy> {
        Arc::new(FakeLegacy {
            stats_calls: AtomicUsize::new(0),
            subscriptions: subscriptions
                .iter()
                .map(|&value| value.to_owned())
                .collect(),
        })
    }

    fn handler(
        service: Arc<FakeTasks>,
        sink: Arc<FakeSink>,
        legacy: Arc<FakeLegacy>,
        legacy_sink: Arc<FakeLegacySink>,
    ) -> TelemetryHandler {
        TelemetryHandler {
            service,
            sink,
            legacy,
            legacy_sink,
            enabled: true,
            audit_log_enabled: false,
            telemetry_excluded: false,
            startup_delay_ms: 0,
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
        let legacy_sink = Arc::new(FakeLegacySink::default());

        handler(
            Arc::clone(&service),
            sink.clone(),
            legacy(&[]),
            legacy_sink.clone(),
        )
        .handle(&task(transit::Map::new()))
        .await
        .expect("handler");

        assert_eq!(service.gc_calls.load(Ordering::SeqCst), 1);
        assert_eq!(*sink.sent.lock().expect("lock"), vec![2, 1]);
        assert_eq!(service.deleted.lock().expect("lock").len(), 3);
        assert_eq!(*legacy_sink.reports.lock().expect("lock"), vec![(true, 0)]);
    }

    #[tokio::test]
    async fn a_rejected_batch_is_not_deleted() {
        let service = Arc::new(FakeTasks {
            gc_calls: AtomicUsize::new(0),
            batches: Mutex::new(vec![vec![event(1)]]),
            deleted: Mutex::new(Vec::new()),
        });
        let sink = Arc::new(FakeSink::default());

        handler(
            Arc::clone(&service),
            sink,
            legacy(&[]),
            Arc::new(FakeLegacySink::default()),
        )
        .handle(&task(transit::Map::new()))
        .await
        .expect("handler");

        assert!(service.deleted.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn audit_log_mode_skips_events_but_sends_the_legacy_report() {
        let service = Arc::new(FakeTasks {
            gc_calls: AtomicUsize::new(0),
            batches: Mutex::new(Vec::new()),
            deleted: Mutex::new(Vec::new()),
        });
        let sink = Arc::new(FakeSink::default());
        let legacy_sink = Arc::new(FakeLegacySink::default());
        let handler = TelemetryHandler {
            service: Arc::clone(&service) as Arc<dyn TelemetryTasks>,
            sink: sink.clone(),
            legacy: legacy(&[]),
            legacy_sink: legacy_sink.clone(),
            enabled: true,
            audit_log_enabled: true,
            telemetry_excluded: false,
            startup_delay_ms: 0,
        };

        handler
            .handle(&task(transit::Map::new()))
            .await
            .expect("handler");

        assert_eq!(service.gc_calls.load(Ordering::SeqCst), 1);
        assert!(sink.sent.lock().expect("lock").is_empty());
        assert_eq!(*legacy_sink.reports.lock().expect("lock"), vec![(true, 0)]);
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

        handler(
            Arc::clone(&service),
            sink,
            legacy(&["member@example.com"]),
            Arc::new(FakeLegacySink::default()),
        )
        .handle(&task(props))
        .await
        .expect("handler");

        assert_eq!(service.gc_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn disabled_telemetry_sends_only_the_subscriber_report() {
        let service = Arc::new(FakeTasks {
            gc_calls: AtomicUsize::new(0),
            batches: Mutex::new(Vec::new()),
            deleted: Mutex::new(Vec::new()),
        });
        let legacy = legacy(&["first@example.com", "second@example.com"]);
        let legacy_sink = Arc::new(FakeLegacySink::default());
        let handler = TelemetryHandler {
            service: Arc::clone(&service) as Arc<dyn TelemetryTasks>,
            sink: Arc::new(FakeSink::default()),
            legacy: Arc::clone(&legacy) as Arc<dyn TelemetryLegacyTasks>,
            legacy_sink: legacy_sink.clone(),
            enabled: false,
            audit_log_enabled: false,
            telemetry_excluded: false,
            startup_delay_ms: 0,
        };

        handler
            .handle(&task(transit::Map::new()))
            .await
            .expect("handler");

        assert_eq!(service.gc_calls.load(Ordering::SeqCst), 0);
        assert_eq!(legacy.stats_calls.load(Ordering::SeqCst), 0);
        assert_eq!(*legacy_sink.reports.lock().expect("lock"), vec![(false, 2)]);
    }

    #[tokio::test]
    async fn disabled_telemetry_skips_official_hosts() {
        let service = Arc::new(FakeTasks {
            gc_calls: AtomicUsize::new(0),
            batches: Mutex::new(Vec::new()),
            deleted: Mutex::new(Vec::new()),
        });
        let legacy_sink = Arc::new(FakeLegacySink::default());
        let handler = TelemetryHandler {
            service: Arc::clone(&service) as Arc<dyn TelemetryTasks>,
            sink: Arc::new(FakeSink::default()),
            legacy: legacy(&["first@example.com"]),
            legacy_sink: legacy_sink.clone(),
            enabled: false,
            audit_log_enabled: false,
            telemetry_excluded: true,
            startup_delay_ms: 0,
        };

        handler
            .handle(&task(transit::Map::new()))
            .await
            .expect("handler");

        assert!(legacy_sink.reports.lock().expect("lock").is_empty());
    }
}
