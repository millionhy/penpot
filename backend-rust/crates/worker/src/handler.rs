//! Task handler registry and the thirteen Penpot task adapters.

use std::{collections::HashMap, sync::Arc, time::Duration};

use async_trait::async_trait;
use transit::{Map, Value};

use crate::{
    audit::{AuditLogArchiveHandler, AuditLogGcHandler},
    demo::{DemoPurgeHandler, DemoPurgeTasks},
    file_gc::{FileGcHandler, FileGcSchedulerHandler, FileGcSchedulerTasks, FileGcTasks},
    offload::{OffloadFileDataHandler, OffloadFileDataTasks},
    telemetry::TelemetryHandler,
    AuditArchiveSink, AuditLogTasks, HandlerFailure, HandlerResult, ServiceError, Task,
    TelemetryEventSink, TelemetryLegacySink, TelemetryLegacyTasks, TelemetryTasks,
    TASK_AUDIT_LOG_ARCHIVE, TASK_AUDIT_LOG_GC, TASK_DELETE_OBJECT, TASK_DEMO_PURGE, TASK_FILE_GC,
    TASK_FILE_GC_SCHEDULER, TASK_OBJECTS_GC, TASK_OFFLOAD_FILE_DATA, TASK_PROCESS_WEBHOOK_EVENT,
    TASK_RUN_WEBHOOK, TASK_SENDMAIL, TASK_SESSION_GC, TASK_STORAGE_GC_DELETED,
    TASK_STORAGE_GC_TOUCHED, TASK_STORAGE_PENDING_GC, TASK_TASKS_GC, TASK_TELEMETRY,
    TELEMETRY_START_DELAY_MS,
};

/// One executable task handler.
#[async_trait]
pub trait TaskHandler: Send + Sync {
    /// Execute a task. Errors retry until the row reaches `max_retries`.
    async fn handle(&self, task: &Task) -> std::result::Result<HandlerResult, HandlerFailure>;
}

/// Registry used by the runner.
#[derive(Clone, Default)]
pub struct TaskRegistry {
    handlers: HashMap<String, Arc<dyn TaskHandler>>,
}

impl TaskRegistry {
    /// Empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add or replace one handler.
    pub fn register<H>(&mut self, name: impl Into<String>, handler: H)
    where
        H: TaskHandler + 'static,
    {
        self.handlers.insert(name.into(), Arc::new(handler));
    }

    /// Register an already shared handler.
    pub fn register_shared(&mut self, name: impl Into<String>, handler: Arc<dyn TaskHandler>) {
        self.handlers.insert(name.into(), handler);
    }

    /// Look up one handler.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<Arc<dyn TaskHandler>> {
        self.handlers.get(name).cloned()
    }

    /// Sorted handler names.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.handlers.keys().cloned().collect();
        names.sort();
        names
    }

    /// Number of registered handlers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.handlers.len()
    }

    /// Whether no handlers are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.handlers.is_empty()
    }
}

/// Email delivery boundary.
#[async_trait]
pub trait Mailer: Send + Sync {
    /// Deliver one rendered email map.
    async fn send(&self, email: &Map) -> std::result::Result<(), ServiceError>;
}

/// Domain object soft-deletion cascade boundary.
#[async_trait]
pub trait DeleteObject: Send + Sync {
    /// Apply one `delete-object` task.
    async fn run(&self, props: &Map) -> std::result::Result<u64, ServiceError>;
}

/// Object and soft-deletion maintenance boundary.
#[async_trait]
pub trait ObjectsGc: Send + Sync {
    /// Execute object GC with the task props.
    async fn run(&self, props: &Map) -> std::result::Result<u64, ServiceError>;
}

/// Completed task cleanup boundary.
#[async_trait]
pub trait TasksGc: Send + Sync {
    /// Configured minimum age of deleted rows.
    fn default_min_age(&self) -> Duration;

    /// Delete rows older than `min_age`.
    async fn run(
        &self,
        min_age: Duration,
        rollback: bool,
    ) -> std::result::Result<u64, ServiceError>;
}

/// Expired HTTP session cleanup boundary.
#[async_trait]
pub trait SessionGc: Send + Sync {
    /// Delete idle and absolutely expired sessions.
    async fn run(&self) -> std::result::Result<u64, ServiceError>;
}

/// Outbound webhook delivery boundary.
#[async_trait]
pub trait WebhookRunner: Send + Sync {
    /// Deliver one event to one webhook configuration.
    async fn run(&self, event: &Map, config: &Map) -> std::result::Result<(), ServiceError>;
}

/// `process-webhook-event` boundary.
#[async_trait]
pub trait WebhookFanout: Send + Sync {
    /// Resolve the active hooks for one audit event, queue one `run-webhook`
    /// task per hook and record the trigger event. Returns the hook count.
    async fn fanout(&self, event: &Map) -> std::result::Result<u64, ServiceError>;
}

/// Storage garbage-collection boundary, one method per scheduled task.
#[async_trait]
pub trait StorageGcTasks: Send + Sync {
    /// `storage-pending-gc`: reclaim rows whose blob write never finished.
    async fn pending(&self) -> std::result::Result<u64, ServiceError>;

    /// `storage-gc-touched`: freeze or tombstone touched rows. `skip_delay`
    /// ignores the two-hour guard, like the `:skip-delay` task prop.
    async fn touched(&self, skip_delay: bool) -> std::result::Result<u64, ServiceError>;

    /// `storage-gc-deleted`: delete tombstones and their blobs.
    async fn deleted(&self) -> std::result::Result<u64, ServiceError>;
}

/// Dependencies for the thirteen offline Penpot tasks.
#[derive(Clone)]
pub struct PenpotTaskServices {
    /// `sendmail` handler.
    pub sendmail: Arc<dyn Mailer>,
    /// `delete-object` handler.
    pub delete_object: Arc<dyn DeleteObject>,
    /// `objects-gc` handler.
    pub objects_gc: Arc<dyn ObjectsGc>,
    /// `tasks-gc` handler.
    pub tasks_gc: Arc<dyn TasksGc>,
    /// `session-gc` handler.
    pub session_gc: Arc<dyn SessionGc>,
    /// `run-webhook` handler.
    pub webhook: Arc<dyn WebhookRunner>,
    /// `process-webhook-event` handler.
    pub webhook_fanout: Arc<dyn WebhookFanout>,
    /// `storage-gc-*` handlers.
    pub storage_gc: Arc<dyn StorageGcTasks>,
    /// `audit-log-archive` and `audit-log-gc` handlers.
    pub audit_log: Arc<dyn AuditLogTasks>,
    /// Outbound destination used by `audit-log-archive`.
    pub audit_archive: Arc<dyn AuditArchiveSink>,
    /// `telemetry` event buffer.
    pub telemetry: Arc<dyn TelemetryTasks>,
    /// Outbound destination used by `telemetry`.
    pub telemetry_sink: Arc<dyn TelemetryEventSink>,
    /// Legacy aggregate queries used by `telemetry`.
    pub telemetry_legacy: Arc<dyn TelemetryLegacyTasks>,
    /// Outbound destination for the legacy aggregate report.
    pub telemetry_legacy_sink: Arc<dyn TelemetryLegacySink>,
    /// Whether the `telemetry` flag is active.
    pub telemetry_enabled: bool,
    /// Whether the `audit-log` flag is active.
    pub audit_log_enabled: bool,
    /// Whether the public URI is an official `SaaS` host.
    pub telemetry_excluded: bool,
    /// `demo-purge` handler.
    pub demo_purge: Arc<dyn DemoPurgeTasks>,
    /// `file-gc-scheduler` handler.
    pub file_gc_scheduler: Arc<dyn FileGcSchedulerTasks>,
    /// `file-gc` handler.
    pub file_gc: Arc<dyn FileGcTasks>,
    /// `offload-file-data` handler.
    pub offload_file_data: Arc<dyn OffloadFileDataTasks>,
    /// Minimum file age before `file-gc-scheduler` queues a file.
    pub file_clean_delay: Duration,
}

/// Build the thirteen handlers registered by the Clojure worker.
#[allow(clippy::too_many_lines, reason = "explicit task wiring")]
#[must_use]
pub fn penpot_registry(services: PenpotTaskServices) -> TaskRegistry {
    let mut registry = TaskRegistry::new();
    registry.register(
        TASK_SENDMAIL,
        SendmailHandler {
            service: services.sendmail,
        },
    );
    registry.register(
        TASK_DELETE_OBJECT,
        DeleteObjectHandler {
            service: services.delete_object,
        },
    );
    registry.register(
        TASK_OBJECTS_GC,
        ObjectsGcHandler {
            service: services.objects_gc,
        },
    );
    registry.register(
        TASK_TASKS_GC,
        TasksGcHandler {
            service: services.tasks_gc,
        },
    );
    registry.register(
        TASK_SESSION_GC,
        SessionGcHandler {
            service: services.session_gc,
        },
    );
    registry.register(
        TASK_PROCESS_WEBHOOK_EVENT,
        ProcessWebhookEventHandler {
            service: services.webhook_fanout,
        },
    );
    registry.register(
        TASK_RUN_WEBHOOK,
        RunWebhookHandler {
            service: services.webhook,
        },
    );
    registry.register(
        TASK_STORAGE_PENDING_GC,
        StoragePendingGcHandler {
            service: Arc::clone(&services.storage_gc),
        },
    );
    registry.register(
        TASK_STORAGE_GC_TOUCHED,
        StorageGcTouchedHandler {
            service: Arc::clone(&services.storage_gc),
        },
    );
    registry.register(
        TASK_STORAGE_GC_DELETED,
        StorageGcDeletedHandler {
            service: services.storage_gc,
        },
    );
    registry.register(
        TASK_AUDIT_LOG_ARCHIVE,
        AuditLogArchiveHandler {
            service: Arc::clone(&services.audit_log),
            sink: services.audit_archive,
        },
    );
    registry.register(
        TASK_AUDIT_LOG_GC,
        AuditLogGcHandler {
            service: services.audit_log,
        },
    );
    registry.register(
        TASK_TELEMETRY,
        TelemetryHandler {
            service: services.telemetry,
            sink: services.telemetry_sink,
            legacy: services.telemetry_legacy,
            legacy_sink: services.telemetry_legacy_sink,
            enabled: services.telemetry_enabled,
            audit_log_enabled: services.audit_log_enabled,
            telemetry_excluded: services.telemetry_excluded,
            startup_delay_ms: TELEMETRY_START_DELAY_MS,
        },
    );
    registry.register(
        TASK_DEMO_PURGE,
        DemoPurgeHandler {
            service: services.demo_purge,
        },
    );
    registry.register(
        TASK_FILE_GC_SCHEDULER,
        FileGcSchedulerHandler {
            service: services.file_gc_scheduler,
            default_min_age: services.file_clean_delay,
        },
    );
    registry.register(
        TASK_FILE_GC,
        FileGcHandler {
            service: services.file_gc,
        },
    );
    registry.register(
        TASK_OFFLOAD_FILE_DATA,
        OffloadFileDataHandler {
            service: services.offload_file_data,
        },
    );
    registry
}

struct SendmailHandler {
    service: Arc<dyn Mailer>,
}

#[async_trait]
impl TaskHandler for SendmailHandler {
    async fn handle(&self, task: &Task) -> std::result::Result<HandlerResult, HandlerFailure> {
        self.service
            .send(&task.props)
            .await
            .map(|()| HandlerResult::Completed)
            .map_err(service_failure)
    }
}

struct DeleteObjectHandler {
    service: Arc<dyn DeleteObject>,
}

#[async_trait]
impl TaskHandler for DeleteObjectHandler {
    async fn handle(&self, task: &Task) -> std::result::Result<HandlerResult, HandlerFailure> {
        self.service
            .run(&task.props)
            .await
            .map(|_| HandlerResult::Completed)
            .map_err(service_failure)
    }
}

struct ObjectsGcHandler {
    service: Arc<dyn ObjectsGc>,
}

#[async_trait]
impl TaskHandler for ObjectsGcHandler {
    async fn handle(&self, task: &Task) -> std::result::Result<HandlerResult, HandlerFailure> {
        self.service
            .run(&task.props)
            .await
            .map(|_| HandlerResult::Completed)
            .map_err(service_failure)
    }
}

struct TasksGcHandler {
    service: Arc<dyn TasksGc>,
}

#[async_trait]
impl TaskHandler for TasksGcHandler {
    async fn handle(&self, task: &Task) -> std::result::Result<HandlerResult, HandlerFailure> {
        let min_age = match task.props.get_kw("min-age") {
            Some(value) => duration_value(value).ok_or_else(|| {
                HandlerFailure::new("property `min-age` must be a non-negative duration")
            })?,
            None => self.service.default_min_age(),
        };
        let rollback = bool_value(task.props.get_kw("rollback?")).unwrap_or(false);
        self.service
            .run(min_age, rollback)
            .await
            .map(|_| HandlerResult::Completed)
            .map_err(service_failure)
    }
}

struct SessionGcHandler {
    service: Arc<dyn SessionGc>,
}

#[async_trait]
impl TaskHandler for SessionGcHandler {
    async fn handle(&self, _task: &Task) -> std::result::Result<HandlerResult, HandlerFailure> {
        self.service
            .run()
            .await
            .map(|_| HandlerResult::Completed)
            .map_err(service_failure)
    }
}

struct RunWebhookHandler {
    service: Arc<dyn WebhookRunner>,
}

struct ProcessWebhookEventHandler {
    service: Arc<dyn WebhookFanout>,
}

#[async_trait]
impl TaskHandler for ProcessWebhookEventHandler {
    async fn handle(&self, task: &Task) -> std::result::Result<HandlerResult, HandlerFailure> {
        self.service
            .fanout(&task.props)
            .await
            .map(|_| HandlerResult::Completed)
            .map_err(service_failure)
    }
}

#[async_trait]
impl TaskHandler for RunWebhookHandler {
    async fn handle(&self, task: &Task) -> std::result::Result<HandlerResult, HandlerFailure> {
        let event = required_map(&task.props, "event")?;
        let config = required_map(&task.props, "config")?;
        self.service
            .run(event, config)
            .await
            .map(|()| HandlerResult::Completed)
            .map_err(service_failure)
    }
}

struct StoragePendingGcHandler {
    service: Arc<dyn StorageGcTasks>,
}

#[async_trait]
impl TaskHandler for StoragePendingGcHandler {
    async fn handle(&self, _task: &Task) -> std::result::Result<HandlerResult, HandlerFailure> {
        self.service
            .pending()
            .await
            .map(|_| HandlerResult::Completed)
            .map_err(service_failure)
    }
}

struct StorageGcTouchedHandler {
    service: Arc<dyn StorageGcTasks>,
}

#[async_trait]
impl TaskHandler for StorageGcTouchedHandler {
    async fn handle(&self, task: &Task) -> std::result::Result<HandlerResult, HandlerFailure> {
        let skip_delay = bool_value(task.props.get_kw("skip-delay")).unwrap_or(false);
        self.service
            .touched(skip_delay)
            .await
            .map(|_| HandlerResult::Completed)
            .map_err(service_failure)
    }
}

struct StorageGcDeletedHandler {
    service: Arc<dyn StorageGcTasks>,
}

#[async_trait]
impl TaskHandler for StorageGcDeletedHandler {
    async fn handle(&self, _task: &Task) -> std::result::Result<HandlerResult, HandlerFailure> {
        self.service
            .deleted()
            .await
            .map(|_| HandlerResult::Completed)
            .map_err(service_failure)
    }
}

fn required_map<'a>(props: &'a Map, name: &str) -> std::result::Result<&'a Map, HandlerFailure> {
    match props.get_kw(name).and_then(Value::as_map) {
        Some(value) => Ok(value),
        None => Err(HandlerFailure::new(format!(
            "missing map property `{name}`"
        ))),
    }
}

pub(crate) fn duration_value(value: &Value) -> Option<Duration> {
    let millis = match value {
        Value::Duration(millis) | Value::Integer(millis) => *millis,
        _ => return None,
    };
    u64::try_from(millis).ok().map(Duration::from_millis)
}

fn bool_value(value: Option<&Value>) -> Option<bool> {
    match value {
        Some(Value::Bool(value)) => Some(*value),
        _ => None,
    }
}

fn service_failure(error: ServiceError) -> HandlerFailure {
    HandlerFailure::new(error.message())
}
