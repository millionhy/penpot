//! Live check for the audit archive and GC SQL.
//!
//! Run only against a disposable migrated database. `audit-log-gc` deletes
//! every archived row, as the Clojure task does:
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@localhost:5433/penpot \
//!   cargo test -p pg --test audit_live -- --ignored
//! ```

use std::{sync::Mutex, time::Duration};

use async_trait::async_trait;
use pg::PgAuditTasks;
use uuid::Uuid;
use worker::{AuditArchiveSink, AuditLogEvent, AuditLogTasks, ServiceError};

fn test_url() -> String {
    std::env::var("PENPOT_TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://penpot:penpot@127.0.0.1:5433/penpot".to_owned())
}

fn database() -> db::Database {
    let mut options = db::DbOptions::new(test_url());
    options.max_connections = 4;
    options.min_connections = 0;
    options.acquire_timeout = Duration::from_secs(5);
    db::Database::connect(options).expect("pool")
}

#[derive(Default)]
struct RecordingSink {
    events: Mutex<Vec<AuditLogEvent>>,
    accept: bool,
}

#[async_trait]
impl AuditArchiveSink for RecordingSink {
    async fn send(&self, events: &[AuditLogEvent]) -> Result<bool, ServiceError> {
        self.events.lock().expect("lock").extend_from_slice(events);
        Ok(self.accept)
    }
}

#[tokio::test]
#[ignore = "needs a disposable migrated PostgreSQL database; deletes every archived row"]
async fn archive_marks_a_chunk_only_after_the_sink_accepts_it() {
    let database = database();
    let tasks = PgAuditTasks::new(database.clone());
    let id = Uuid::new_v4();
    let profile_id = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO audit_log \
         (id, name, type, created_at, profile_id, source, tracked_at, ip_addr, props, context) \
         VALUES ($1, 'create-file', 'action', now(), $2, 'frontend', now(), \
                 '203.0.113.7'::inet, '{}'::jsonb, '{}'::jsonb)",
    )
    .bind(id)
    .bind(profile_id)
    .execute(database.pool())
    .await
    .expect("insert audit row");

    let rejected = RecordingSink::default();
    assert_eq!(tasks.archive_chunk(&rejected).await.expect("archive"), 0);
    assert!(!rejected.events.lock().expect("lock").is_empty());
    let archived: bool =
        sqlx::query_scalar("SELECT archived_at IS NOT NULL FROM audit_log WHERE id = $1")
            .bind(id)
            .fetch_one(database.pool())
            .await
            .expect("archived_at");
    assert!(!archived, "rejected chunks stay pending");

    let accepted = RecordingSink {
        accept: true,
        ..RecordingSink::default()
    };
    assert!(tasks.archive_chunk(&accepted).await.expect("archive") >= 1);
    let archived: bool =
        sqlx::query_scalar("SELECT archived_at IS NOT NULL FROM audit_log WHERE id = $1")
            .bind(id)
            .fetch_one(database.pool())
            .await
            .expect("archived_at");
    assert!(archived);

    assert!(tasks.gc().await.expect("gc") >= 1);
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE id = $1")
        .bind(id)
        .fetch_one(database.pool())
        .await
        .expect("count");
    assert_eq!(remaining, 0);
}
