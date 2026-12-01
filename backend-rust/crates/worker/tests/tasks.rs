use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use chrono::{TimeZone, Utc};
use transit::{Map, Value};
use uuid::Uuid;
use worker::{
    penpot_registry, AuditArchiveSink, AuditLogEvent, AuditLogTasks, DeleteObject, DemoPurgeTasks,
    FileGcSchedulerTasks, FileGcTasks, HandlerResult, LegacyStats, Mailer, ObjectsGc,
    OffloadFileDataTasks, PenpotTaskServices, ServiceError, SessionGc, StorageGcTasks,
    SubmitOptions, Task, TasksGc, TelemetryEvent, TelemetryEventSink, TelemetryLegacySink,
    TelemetryLegacyTasks, TelemetryTasks, WebhookFanout, WebhookRunner, TASK_AUDIT_LOG_ARCHIVE,
    TASK_AUDIT_LOG_GC, TASK_DELETE_OBJECT, TASK_DEMO_PURGE, TASK_FILE_GC, TASK_FILE_GC_SCHEDULER,
    TASK_OBJECTS_GC, TASK_OFFLOAD_FILE_DATA, TASK_PROCESS_WEBHOOK_EVENT, TASK_RUN_WEBHOOK,
    TASK_SENDMAIL, TASK_SESSION_GC, TASK_STORAGE_GC_DELETED, TASK_STORAGE_GC_TOUCHED,
    TASK_STORAGE_PENDING_GC, TASK_TASKS_GC, TASK_TELEMETRY,
};

#[derive(Default)]
struct FakeMailer {
    emails: Mutex<Vec<Map>>,
}

#[async_trait]
impl Mailer for FakeMailer {
    async fn send(&self, email: &Map) -> std::result::Result<(), ServiceError> {
        self.emails
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(email.clone());
        Ok(())
    }
}

#[derive(Default)]
struct FakeDeleteObject {
    calls: Mutex<Vec<Map>>,
}

#[async_trait]
impl DeleteObject for FakeDeleteObject {
    async fn run(&self, props: &Map) -> std::result::Result<u64, ServiceError> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(props.clone());
        Ok(2)
    }
}

#[derive(Default)]
struct FakeObjectsGc {
    calls: Mutex<Vec<Map>>,
}

#[async_trait]
impl ObjectsGc for FakeObjectsGc {
    async fn run(&self, props: &Map) -> std::result::Result<u64, ServiceError> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(props.clone());
        Ok(12)
    }
}

#[derive(Default)]
struct FakeTasksGc {
    calls: Mutex<Vec<(Duration, bool)>>,
}

#[async_trait]
impl TasksGc for FakeTasksGc {
    fn default_min_age(&self) -> Duration {
        Duration::from_hours(168)
    }

    async fn run(
        &self,
        min_age: Duration,
        rollback: bool,
    ) -> std::result::Result<u64, ServiceError> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((min_age, rollback));
        Ok(4)
    }
}

#[derive(Default)]
struct FakeSessionGc {
    calls: Mutex<usize>,
}

#[async_trait]
impl SessionGc for FakeSessionGc {
    async fn run(&self) -> std::result::Result<u64, ServiceError> {
        *self
            .calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        Ok(3)
    }
}

#[derive(Default)]
struct FakeWebhookRunner {
    calls: Mutex<Vec<(Map, Map)>>,
}

/// Counts `process-webhook-event` fan-outs and answers a fixed hook total.
#[derive(Default)]
struct FakeWebhookFanout {
    events: Mutex<Vec<Map>>,
}

#[async_trait]
impl WebhookFanout for FakeWebhookFanout {
    async fn fanout(&self, event: &Map) -> std::result::Result<u64, ServiceError> {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event.clone());
        Ok(2)
    }
}

#[derive(Default)]
struct FakeStorageGc {
    pending: Mutex<usize>,
    touched: Mutex<Vec<bool>>,
    deleted: Mutex<usize>,
}

#[async_trait]
impl StorageGcTasks for FakeStorageGc {
    async fn pending(&self) -> std::result::Result<u64, ServiceError> {
        *self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        Ok(1)
    }

    async fn touched(&self, skip_delay: bool) -> std::result::Result<u64, ServiceError> {
        self.touched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(skip_delay);
        Ok(2)
    }

    async fn deleted(&self) -> std::result::Result<u64, ServiceError> {
        *self
            .deleted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        Ok(3)
    }
}

#[async_trait]
impl WebhookRunner for FakeWebhookRunner {
    async fn run(&self, event: &Map, config: &Map) -> std::result::Result<(), ServiceError> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((event.clone(), config.clone()));
        Ok(())
    }
}

#[derive(Default)]
struct FakeAuditLog {
    archived: Mutex<Vec<usize>>,
    gc: Mutex<usize>,
}

#[async_trait]
impl AuditLogTasks for FakeAuditLog {
    async fn archive_chunk(
        &self,
        sink: &dyn AuditArchiveSink,
    ) -> std::result::Result<u64, ServiceError> {
        if !self
            .archived
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
        {
            return Ok(0);
        }
        let events = vec![AuditLogEvent {
            id: Uuid::from_u128(11),
            name: "create-file".into(),
            source: "frontend".into(),
            kind: "action".into(),
            tracked_at_ms: 1,
            created_at_ms: 2,
            profile_id: None,
            ip_addr: "0.0.0.0".into(),
            props: Value::Map(Map::new()),
            context: Value::Map(Map::new()),
        }];
        let accepted = sink.send(&events).await?;
        self.archived
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(events.len());
        Ok(u64::from(accepted))
    }

    async fn gc(&self) -> std::result::Result<u64, ServiceError> {
        *self
            .gc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        Ok(2)
    }
}

#[derive(Default)]
struct FakeAuditArchive {
    sent: Mutex<usize>,
}

#[async_trait]
impl AuditArchiveSink for FakeAuditArchive {
    async fn send(&self, events: &[AuditLogEvent]) -> std::result::Result<bool, ServiceError> {
        *self
            .sent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += events.len();
        Ok(true)
    }
}

#[derive(Default)]
struct FakeTelemetry {
    gc: Mutex<usize>,
    deleted: Mutex<usize>,
}

#[async_trait]
impl TelemetryTasks for FakeTelemetry {
    async fn gc(&self) -> std::result::Result<u64, ServiceError> {
        *self
            .gc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        Ok(0)
    }

    async fn fetch_batch(&self) -> std::result::Result<Vec<TelemetryEvent>, ServiceError> {
        Ok(Vec::new())
    }

    async fn delete_batch(&self, ids: &[Uuid]) -> std::result::Result<u64, ServiceError> {
        *self
            .deleted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += ids.len();
        Ok(ids.len() as u64)
    }
}

#[derive(Default)]
struct FakeTelemetrySink;

#[async_trait]
impl TelemetryEventSink for FakeTelemetrySink {
    async fn send(&self, _events: &[TelemetryEvent]) -> std::result::Result<bool, ServiceError> {
        Ok(true)
    }
}

#[derive(Default)]
struct FakeTelemetryLegacy;

#[async_trait]
impl TelemetryLegacyTasks for FakeTelemetryLegacy {
    async fn legacy_stats(&self) -> std::result::Result<LegacyStats, ServiceError> {
        Ok(LegacyStats::default())
    }

    async fn subscriptions(&self) -> std::result::Result<Vec<String>, ServiceError> {
        Ok(Vec::new())
    }
}

#[derive(Default)]
struct FakeTelemetryLegacySink;

#[async_trait]
impl TelemetryLegacySink for FakeTelemetryLegacySink {
    async fn send(
        &self,
        _stats: Option<&LegacyStats>,
        _subscriptions: &[String],
    ) -> std::result::Result<bool, ServiceError> {
        Ok(true)
    }
}

#[derive(Default)]
struct FakeDemoPurge {
    purged: Mutex<Vec<Uuid>>,
}

#[async_trait]
impl DemoPurgeTasks for FakeDemoPurge {
    async fn purge(&self, profile_id: Uuid) -> std::result::Result<bool, ServiceError> {
        self.purged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(profile_id);
        Ok(true)
    }
}

#[derive(Default)]
struct FakeFileGcScheduler {
    min_ages: Mutex<Vec<Duration>>,
}

#[derive(Default)]
struct FakeFileGc {
    calls: Mutex<Vec<(Uuid, Option<i64>)>>,
}

#[derive(Default)]
struct FakeOffload {
    files: Mutex<Vec<Uuid>>,
}

#[async_trait]
impl OffloadFileDataTasks for FakeOffload {
    async fn offload(&self, file_id: Uuid) -> std::result::Result<u64, ServiceError> {
        self.files
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(file_id);
        Ok(1)
    }
}

#[async_trait]
impl FileGcTasks for FakeFileGc {
    async fn clean(
        &self,
        file_id: Uuid,
        revn: Option<i64>,
    ) -> std::result::Result<bool, ServiceError> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((file_id, revn));
        Ok(true)
    }
}

#[async_trait]
impl FileGcSchedulerTasks for FakeFileGcScheduler {
    async fn schedule(&self, min_age: Duration) -> std::result::Result<u64, ServiceError> {
        self.min_ages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(min_age);
        Ok(3)
    }
}

struct Services {
    mailer: Arc<FakeMailer>,
    delete_object: Arc<FakeDeleteObject>,
    objects_gc: Arc<FakeObjectsGc>,
    tasks_gc: Arc<FakeTasksGc>,
    session_gc: Arc<FakeSessionGc>,
    webhook: Arc<FakeWebhookRunner>,
    webhook_fanout: Arc<FakeWebhookFanout>,
    storage_gc: Arc<FakeStorageGc>,
    audit_log: Arc<FakeAuditLog>,
    audit_archive: Arc<FakeAuditArchive>,
    telemetry: Arc<FakeTelemetry>,
    demo_purge: Arc<FakeDemoPurge>,
    file_gc_scheduler: Arc<FakeFileGcScheduler>,
    file_gc: Arc<FakeFileGc>,
    offload: Arc<FakeOffload>,
}

impl Services {
    fn new() -> Self {
        Self {
            mailer: Arc::new(FakeMailer::default()),
            delete_object: Arc::new(FakeDeleteObject::default()),
            objects_gc: Arc::new(FakeObjectsGc::default()),
            tasks_gc: Arc::new(FakeTasksGc::default()),
            session_gc: Arc::new(FakeSessionGc::default()),
            webhook: Arc::new(FakeWebhookRunner::default()),
            webhook_fanout: Arc::new(FakeWebhookFanout::default()),
            storage_gc: Arc::new(FakeStorageGc::default()),
            audit_log: Arc::new(FakeAuditLog::default()),
            audit_archive: Arc::new(FakeAuditArchive::default()),
            telemetry: Arc::new(FakeTelemetry::default()),
            demo_purge: Arc::new(FakeDemoPurge::default()),
            file_gc_scheduler: Arc::new(FakeFileGcScheduler::default()),
            file_gc: Arc::new(FakeFileGc::default()),
            offload: Arc::new(FakeOffload::default()),
        }
    }

    fn bundle(&self) -> PenpotTaskServices {
        PenpotTaskServices {
            sendmail: self.mailer.clone(),
            delete_object: self.delete_object.clone(),
            objects_gc: self.objects_gc.clone(),
            tasks_gc: self.tasks_gc.clone(),
            session_gc: self.session_gc.clone(),
            webhook: self.webhook.clone(),
            webhook_fanout: self.webhook_fanout.clone(),
            storage_gc: self.storage_gc.clone(),
            audit_log: self.audit_log.clone(),
            audit_archive: self.audit_archive.clone(),
            telemetry: self.telemetry.clone(),
            telemetry_sink: Arc::new(FakeTelemetrySink),
            telemetry_legacy: Arc::new(FakeTelemetryLegacy),
            telemetry_legacy_sink: Arc::new(FakeTelemetryLegacySink),
            telemetry_enabled: true,
            audit_log_enabled: false,
            telemetry_excluded: false,
            demo_purge: self.demo_purge.clone(),
            file_gc_scheduler: self.file_gc_scheduler.clone(),
            file_gc: self.file_gc.clone(),
            offload_file_data: self.offload.clone(),
            file_clean_delay: Duration::from_hours(48),
        }
    }
}

fn now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 24, 12, 0, 0)
        .single()
        .expect("valid instant")
}

fn map(entries: impl IntoIterator<Item = (&'static str, Value)>) -> Map {
    entries
        .into_iter()
        .map(|(key, value)| (Value::kw(key), value))
        .collect()
}

fn task(name: &str, props: Map) -> Task {
    Task::new(
        Uuid::from_u128(5),
        "acme",
        SubmitOptions::new(name).props(props),
        now(),
    )
}

async fn invoke(
    registry: &worker::TaskRegistry,
    name: &str,
    task: &Task,
) -> std::result::Result<HandlerResult, worker::HandlerFailure> {
    registry
        .get(name)
        .expect("registered handler")
        .handle(task)
        .await
}

#[test]
fn penpot_registry_contains_exactly_the_offline_tasks() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());

    assert_eq!(
        registry.names(),
        [
            TASK_AUDIT_LOG_ARCHIVE,
            TASK_AUDIT_LOG_GC,
            TASK_DELETE_OBJECT,
            TASK_DEMO_PURGE,
            TASK_FILE_GC,
            TASK_FILE_GC_SCHEDULER,
            TASK_OBJECTS_GC,
            TASK_OFFLOAD_FILE_DATA,
            TASK_PROCESS_WEBHOOK_EVENT,
            TASK_RUN_WEBHOOK,
            TASK_SENDMAIL,
            TASK_SESSION_GC,
            TASK_STORAGE_GC_DELETED,
            TASK_STORAGE_GC_TOUCHED,
            TASK_STORAGE_PENDING_GC,
            TASK_TASKS_GC,
            TASK_TELEMETRY
        ]
    );
}

#[tokio::test]
async fn process_webhook_event_forwards_the_event_map() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());
    let props = map([
        ("name", Value::str("update-file")),
        ("profile-id", Value::Uuid(Uuid::new_v4())),
        (
            "props",
            Value::map([(Value::kw("team-id"), Value::Uuid(Uuid::new_v4()))]),
        ),
    ]);
    let task = task(TASK_PROCESS_WEBHOOK_EVENT, props.clone());

    let result = invoke(&registry, TASK_PROCESS_WEBHOOK_EVENT, &task)
        .await
        .expect("handler");

    assert_eq!(result, HandlerResult::Completed);
    assert_eq!(
        services.webhook_fanout.events.lock().expect("lock")[0],
        props
    );
}

#[tokio::test]
async fn delete_object_passes_the_cascade_props() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());
    let props = map([
        ("object", Value::kw("project")),
        ("id", Value::Uuid(Uuid::new_v4())),
        ("deleted-at", Value::Instant(1_800_000_000_000)),
    ]);
    let task = task(TASK_DELETE_OBJECT, props.clone());

    invoke(&registry, TASK_DELETE_OBJECT, &task)
        .await
        .expect("handler");

    assert_eq!(services.delete_object.calls.lock().expect("lock")[0], props);
}

#[tokio::test]
async fn sendmail_passes_the_task_props_to_the_mailer() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());
    let props = map([("subject", Value::str("Hello"))]);
    let task = task(TASK_SENDMAIL, props.clone());

    let result = invoke(&registry, TASK_SENDMAIL, &task)
        .await
        .expect("handler");

    assert_eq!(result, HandlerResult::Completed);
    assert_eq!(services.mailer.emails.lock().expect("lock")[0], props);
}

#[tokio::test]
async fn objects_gc_receives_skip_delay_and_passes_the_props() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());
    let props = map([
        ("skip-delay", Value::Bool(true)),
        ("chunk-size", Value::Integer(50)),
    ]);
    let task = task(TASK_OBJECTS_GC, props.clone());

    invoke(&registry, TASK_OBJECTS_GC, &task)
        .await
        .expect("handler");

    assert_eq!(services.objects_gc.calls.lock().expect("lock")[0], props);
}

#[tokio::test]
async fn tasks_gc_uses_the_props_override_and_rollback_flag() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());
    let props = map([
        ("min-age", Value::Duration(90_000)),
        ("rollback?", Value::Bool(true)),
    ]);
    let task = task(TASK_TASKS_GC, props);

    invoke(&registry, TASK_TASKS_GC, &task)
        .await
        .expect("handler");

    assert_eq!(
        services.tasks_gc.calls.lock().expect("lock")[0],
        (Duration::from_secs(90), true)
    );
}

#[tokio::test]
async fn tasks_gc_falls_back_to_the_service_minimum_age() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());
    let task = task(TASK_TASKS_GC, Map::new());

    invoke(&registry, TASK_TASKS_GC, &task)
        .await
        .expect("handler");

    assert_eq!(
        services.tasks_gc.calls.lock().expect("lock")[0],
        (Duration::from_hours(168), false)
    );
}

#[tokio::test]
async fn session_gc_runs_the_service_once() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());

    invoke(
        &registry,
        TASK_SESSION_GC,
        &task(TASK_SESSION_GC, Map::new()),
    )
    .await
    .expect("handler");

    assert_eq!(*services.session_gc.calls.lock().expect("lock"), 1);
}

#[tokio::test]
async fn run_webhook_separates_event_and_configuration() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());
    let event = map([("name", Value::str("file-update"))]);
    let config = map([("uri", Value::str("https://example.test/hook"))]);
    let props = map([
        ("event", Value::Map(event.clone())),
        ("config", Value::Map(config.clone())),
    ]);

    invoke(&registry, TASK_RUN_WEBHOOK, &task(TASK_RUN_WEBHOOK, props))
        .await
        .expect("handler");

    assert_eq!(
        services.webhook.calls.lock().expect("lock")[0],
        (event, config)
    );
}

#[tokio::test]
async fn run_webhook_rejects_a_missing_event_map() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());
    let props = map([("config", Value::Map(Map::new()))]);

    let error = invoke(&registry, TASK_RUN_WEBHOOK, &task(TASK_RUN_WEBHOOK, props))
        .await
        .expect_err("invalid props");

    assert_eq!(error.message(), "missing map property `event`");
}

#[tokio::test]
async fn service_error_becomes_a_retryable_handler_failure() {
    struct FailingSessionGc;

    #[async_trait]
    impl SessionGc for FailingSessionGc {
        async fn run(&self) -> std::result::Result<u64, ServiceError> {
            Err(ServiceError::new("database unavailable"))
        }
    }

    let services = PenpotTaskServices {
        sendmail: Arc::new(FakeMailer::default()),
        delete_object: Arc::new(FakeDeleteObject::default()),
        objects_gc: Arc::new(FakeObjectsGc::default()),
        tasks_gc: Arc::new(FakeTasksGc::default()),
        session_gc: Arc::new(FailingSessionGc),
        webhook: Arc::new(FakeWebhookRunner::default()),
        webhook_fanout: Arc::new(FakeWebhookFanout::default()),
        storage_gc: Arc::new(FakeStorageGc::default()),
        audit_log: Arc::new(FakeAuditLog::default()),
        audit_archive: Arc::new(FakeAuditArchive::default()),
        telemetry: Arc::new(FakeTelemetry::default()),
        telemetry_sink: Arc::new(FakeTelemetrySink),
        telemetry_legacy: Arc::new(FakeTelemetryLegacy),
        telemetry_legacy_sink: Arc::new(FakeTelemetryLegacySink),
        telemetry_enabled: true,
        audit_log_enabled: false,
        telemetry_excluded: false,
        demo_purge: Arc::new(FakeDemoPurge::default()),
        file_gc_scheduler: Arc::new(FakeFileGcScheduler::default()),
        file_gc: Arc::new(FakeFileGc::default()),
        offload_file_data: Arc::new(FakeOffload::default()),
        file_clean_delay: Duration::from_hours(48),
    };
    let registry = penpot_registry(services);

    let error = invoke(
        &registry,
        TASK_SESSION_GC,
        &task(TASK_SESSION_GC, Map::new()),
    )
    .await
    .expect_err("service failure");

    assert_eq!(error.message(), "database unavailable");
}

#[tokio::test]
async fn storage_pending_gc_runs_the_pending_phase() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());

    invoke(
        &registry,
        TASK_STORAGE_PENDING_GC,
        &task(TASK_STORAGE_PENDING_GC, Map::new()),
    )
    .await
    .expect("handler");

    assert_eq!(*services.storage_gc.pending.lock().expect("lock"), 1);
}

#[tokio::test]
async fn storage_gc_touched_reads_the_skip_delay_flag() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());
    let props = map([("skip-delay", Value::Bool(true))]);

    invoke(
        &registry,
        TASK_STORAGE_GC_TOUCHED,
        &task(TASK_STORAGE_GC_TOUCHED, props),
    )
    .await
    .expect("handler");

    assert_eq!(
        *services.storage_gc.touched.lock().expect("lock"),
        vec![true]
    );
}

#[tokio::test]
async fn storage_gc_touched_defaults_to_the_two_hour_guard() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());

    invoke(
        &registry,
        TASK_STORAGE_GC_TOUCHED,
        &task(TASK_STORAGE_GC_TOUCHED, Map::new()),
    )
    .await
    .expect("handler");

    assert_eq!(
        *services.storage_gc.touched.lock().expect("lock"),
        vec![false]
    );
}

#[tokio::test]
async fn storage_gc_deleted_runs_the_delete_phase() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());

    invoke(
        &registry,
        TASK_STORAGE_GC_DELETED,
        &task(TASK_STORAGE_GC_DELETED, Map::new()),
    )
    .await
    .expect("handler");

    assert_eq!(*services.storage_gc.deleted.lock().expect("lock"), 1);
}

#[tokio::test]
async fn audit_archive_passes_a_chunk_to_the_sink() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());

    invoke(
        &registry,
        TASK_AUDIT_LOG_ARCHIVE,
        &task(TASK_AUDIT_LOG_ARCHIVE, Map::new()),
    )
    .await
    .expect("handler");

    assert_eq!(*services.audit_archive.sent.lock().expect("lock"), 1);
}

#[tokio::test]
async fn audit_log_gc_runs_once() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());

    invoke(
        &registry,
        TASK_AUDIT_LOG_GC,
        &task(TASK_AUDIT_LOG_GC, Map::new()),
    )
    .await
    .expect("handler");

    assert_eq!(*services.audit_log.gc.lock().expect("lock"), 1);
}

#[tokio::test]
async fn telemetry_runs_gc_once() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());

    invoke(&registry, TASK_TELEMETRY, &task(TASK_TELEMETRY, Map::new()))
        .await
        .expect("handler");

    assert_eq!(*services.telemetry.gc.lock().expect("lock"), 1);
}

#[tokio::test]
async fn demo_purge_forwards_the_profile_id() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());
    let profile_id = Uuid::from_u128(42);
    let props = map([("profile-id", Value::Uuid(profile_id))]);

    invoke(&registry, TASK_DEMO_PURGE, &task(TASK_DEMO_PURGE, props))
        .await
        .expect("handler");

    assert_eq!(
        *services.demo_purge.purged.lock().expect("lock"),
        vec![profile_id]
    );
}

#[tokio::test]
async fn file_gc_scheduler_uses_the_configured_age() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());

    invoke(
        &registry,
        TASK_FILE_GC_SCHEDULER,
        &task(TASK_FILE_GC_SCHEDULER, Map::new()),
    )
    .await
    .expect("handler");

    assert_eq!(
        *services.file_gc_scheduler.min_ages.lock().expect("lock"),
        vec![Duration::from_hours(48)]
    );
}

#[tokio::test]
async fn offload_file_data_forwards_the_file_id() {
    let services = Services::new();
    let registry = penpot_registry(services.bundle());
    let file_id = Uuid::from_u128(77);
    let props = map([("file-id", Value::Uuid(file_id))]);

    invoke(
        &registry,
        TASK_OFFLOAD_FILE_DATA,
        &task(TASK_OFFLOAD_FILE_DATA, props),
    )
    .await
    .expect("handler");

    assert_eq!(*services.offload.files.lock().expect("lock"), vec![file_id]);
}
