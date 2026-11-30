//! Live check for the telemetry event buffer.
//!
//! Run only against a disposable migrated database:
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@localhost:5433/penpot \
//!   cargo test -p pg --test telemetry_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgTelemetryTasks;
use uuid::Uuid;
use worker::{TelemetryLegacyTasks, TelemetryTasks};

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
#[ignore = "needs a disposable migrated PostgreSQL database"]
async fn old_rows_are_pruned_and_recent_rows_round_trip() {
    let database = database();
    let tasks = PgTelemetryTasks::new(database.clone());
    let old = Uuid::new_v4();
    let recent = Uuid::new_v4();
    let profile_id = Uuid::new_v4();

    for (id, age) in [(old, "8 days"), (recent, "0 days")] {
        sqlx::query(
            "INSERT INTO audit_log \
             (id, name, type, created_at, profile_id, source, tracked_at, props, context) \
             VALUES ($1, 'create-file', 'action', now() - $2::interval, $3, \
                     'telemetry:frontend', now(), \
                     '{\"~:count\":1}'::jsonb, '{}'::jsonb)",
        )
        .bind(id)
        .bind(age)
        .bind(profile_id)
        .execute(database.pool())
        .await
        .expect("insert telemetry row");
    }

    assert!(tasks.gc().await.expect("gc") >= 1);
    let batch = tasks.fetch_batch().await.expect("fetch");
    let fetched = batch
        .iter()
        .find(|event| event.id == recent)
        .expect("recent row");
    assert_eq!(fetched.name, "create-file");

    tasks.delete_batch(&[recent]).await.expect("delete batch");
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE id = ANY($1)")
        .bind([old, recent])
        .fetch_one(database.pool())
        .await
        .expect("count");
    assert_eq!(remaining, 0);
}

#[tokio::test]
#[ignore = "needs a disposable migrated PostgreSQL database"]
async fn legacy_aggregates_and_subscriptions_run_against_the_schema() {
    let database = database();
    let tasks = PgTelemetryTasks::new(database);

    let stats = tasks.legacy_stats().await.expect("legacy stats");
    assert!(stats.total_teams >= 0);
    assert!(stats.total_projects >= 0);
    assert!(stats.total_files >= 0);
    assert!(stats.total_users >= 0);
    assert!(stats
        .email_domains
        .windows(2)
        .all(|pair| pair[0] <= pair[1]));
    assert_eq!(
        stats.total_events,
        stats
            .event_counters
            .iter()
            .map(|(_, count)| count)
            .sum::<i64>()
    );

    let subscriptions = tasks.subscriptions().await.expect("subscriptions");
    assert!(subscriptions.iter().all(|email| email.contains('@')));
}
