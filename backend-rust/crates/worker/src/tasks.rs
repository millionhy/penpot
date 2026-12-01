//! Task names and SQL contracts owned by the offline handlers.

/// Email delivery task.
pub const TASK_SENDMAIL: &str = "sendmail";
/// Domain object soft-deletion cascade.
pub const TASK_DELETE_OBJECT: &str = "delete-object";
/// Object and soft-deletion maintenance task.
pub const TASK_OBJECTS_GC: &str = "objects-gc";
/// Completed task-row cleanup.
pub const TASK_TASKS_GC: &str = "tasks-gc";
/// Expired HTTP session cleanup.
pub const TASK_SESSION_GC: &str = "session-gc";
/// Outbound webhook delivery.
pub const TASK_RUN_WEBHOOK: &str = "run-webhook";
/// Resolve the active hooks for one audit event and queue `run-webhook`.
pub const TASK_PROCESS_WEBHOOK_EVENT: &str = "process-webhook-event";
/// Reclaim `storage_object` rows whose blob write never finished.
pub const TASK_STORAGE_PENDING_GC: &str = "storage-pending-gc";
/// Inspect touched storage rows and freeze or tombstone them.
pub const TASK_STORAGE_GC_TOUCHED: &str = "storage-gc-touched";
/// Delete tombstoned storage rows and their blobs.
pub const TASK_STORAGE_GC_DELETED: &str = "storage-gc-deleted";
/// Ship unarchived audit-log rows to the configured archive endpoint.
pub const TASK_AUDIT_LOG_ARCHIVE: &str = "audit-log-archive";
/// Delete audit-log rows already marked as archived.
pub const TASK_AUDIT_LOG_GC: &str = "audit-log-gc";
/// Ship anonymous telemetry event rows and prune the buffer.
pub const TASK_TELEMETRY: &str = "telemetry";
/// Mark a demo profile for deletion and enqueue its cleanup.
pub const TASK_DEMO_PURGE: &str = "demo-purge";
/// Trim unused media and thumbnails from one idle file.
pub const TASK_FILE_GC: &str = "file-gc";
/// Enqueue `file-gc` for every idle file.
pub const TASK_FILE_GC_SCHEDULER: &str = "file-gc-scheduler";
/// Move a file's encoded blobs from the database to object storage.
pub const TASK_OFFLOAD_FILE_DATA: &str = "offload-file-data";

/// Task names owned by the Rust worker.
pub const PENPOT_TASK_NAMES: [&str; 17] = [
    TASK_SENDMAIL,
    TASK_DELETE_OBJECT,
    TASK_OBJECTS_GC,
    TASK_TASKS_GC,
    TASK_SESSION_GC,
    TASK_PROCESS_WEBHOOK_EVENT,
    TASK_RUN_WEBHOOK,
    TASK_STORAGE_PENDING_GC,
    TASK_STORAGE_GC_TOUCHED,
    TASK_STORAGE_GC_DELETED,
    TASK_AUDIT_LOG_ARCHIVE,
    TASK_AUDIT_LOG_GC,
    TASK_TELEMETRY,
    TASK_DEMO_PURGE,
    TASK_FILE_GC,
    TASK_FILE_GC_SCHEDULER,
    TASK_OFFLOAD_FILE_DATA,
];

/// Delete old task rows. The service binds a PostgreSQL interval.
///
/// sqlx talks to PostgreSQL, so the placeholder is `$1`, not the `?` used by
/// the Clojure/HoneySQL query this was ported from.
pub const SQL_TASKS_GC: &str = "DELETE FROM task WHERE scheduled_at < now() - $1::interval";

/// Reserve expired upload sessions in stable age order.
pub const SQL_OBJECTS_GC_UPLOAD_SESSIONS: &str = "SELECT us.id
     FROM upload_session AS us
    WHERE (us.deleted_at IS NOT NULL
           AND us.deleted_at <= ?)
       OR (us.deleted_at IS NULL
           AND us.created_at <= ?)
       OR EXISTS (SELECT 1
                    FROM profile AS p
                   WHERE p.id = us.profile_id
                     AND p.deleted_at IS NOT NULL
                     AND p.deleted_at <= ?)
    ORDER BY us.created_at ASC
    LIMIT ?
      FOR UPDATE OF us
     SKIP LOCKED";

/// Remove upload-session chunk links and return their storage objects.
pub const SQL_OBJECTS_GC_DELETE_CHUNKS: &str = "DELETE FROM upload_session_chunk
    WHERE session_id = ?
    RETURNING object_id";

/// Delete idle and absolutely expired sessions.
pub const SQL_SESSION_GC: &str = "DELETE FROM http_session_v2
    WHERE modified_at < ?::timestamptz
       OR created_at  < ?::timestamptz";

/// Increment a webhook error counter.
pub const SQL_WEBHOOK_ERROR: &str =
    "update webhook set error_code=?, error_count=error_count+1 where id=?";

/// Reset a webhook after a successful delivery.
pub const SQL_WEBHOOK_SUCCESS: &str =
    "update webhook set updated_at=?, error_code=NULL, error_count=0 where id=?";

/// Record one webhook delivery attempt.
pub const SQL_WEBHOOK_DELIVERY: &str = "insert into webhook_delivery (webhook_id, created_at, error_code, req_data, rsp_data) values (?, ?, ?, ?, ?)";
