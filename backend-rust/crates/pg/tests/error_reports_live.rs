//! Live check for the `server_error_report` reads (M106).
//!
//! Run only against a disposable migrated database:
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@localhost:5433/penpot \
//!   cargo test -p pg --test error_reports_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgErrorReportStore;
use rpc::commands::error_reports::{ErrorReportQuery, ErrorReportStore};
use uuid::Uuid;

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

#[tokio::test]
#[ignore = "needs a disposable migrated PostgreSQL database; set PENPOT_TEST_DATABASE_URL"]
async fn list_and_detail_read_the_stored_transit() {
    let database = database();
    let store = PgErrorReportStore::new(database.clone());
    let id = Uuid::new_v4();
    let tenant = format!("m106-{id}");

    sqlx::query(
        "INSERT INTO server_error_report (id, created_at, source, content) \
         VALUES ($1, now(), 3, $2::jsonb)",
    )
    .bind(id)
    .bind(format!(
        r#"{{"~:kind":"handler","~:tenant":"{tenant}","~:version":"1.2.3","~:hint":"boom","~:profile-id":"p-1"}}"#
    ))
    .execute(database.pool())
    .await
    .expect("insert report");

    let query = ErrorReportQuery {
        since_ms: None,
        since_id: None,
        until_ms: None,
        limit: 201,
        source: Some(3),
        profile_id: Some("p-1".to_owned()),
        kind: Some("handler".to_owned()),
        tenant: Some(tenant.clone()),
        version: Some("1.2.3".to_owned()),
        hint: Some("boo".to_owned()),
    };
    let rows = store.list_error_reports(&query).await.expect("list");
    let row = rows.iter().find(|row| row.id == id).expect("inserted row");
    assert_eq!(row.source, Some(3));
    assert_eq!(row.kind.as_deref(), Some("handler"));
    assert_eq!(row.tenant.as_deref(), Some(tenant.as_str()));
    assert_eq!(row.version.as_deref(), Some("1.2.3"));
    assert_eq!(row.hint.as_deref(), Some("boom"));

    let detail = store.error_report(id).await.expect("detail").expect("row");
    assert_eq!(detail.source, Some(3));
    let decoded = transit::decode(&detail.content).expect("content transit");
    assert_eq!(
        decoded.get_kw("tenant").and_then(transit::Value::as_str),
        Some(tenant.as_str())
    );

    let none = ErrorReportQuery {
        source: Some(999_999),
        ..query
    };
    let filtered = store.list_error_reports(&none).await.expect("filtered");
    assert!(filtered.iter().all(|row| row.id != id));

    sqlx::query("DELETE FROM server_error_report WHERE id = $1")
        .bind(id)
        .execute(database.pool())
        .await
        .expect("cleanup");
}
