//! Live check for the `scheduled_task` row lock.
//!
//! Run only against a disposable migrated database:
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@localhost:5433/penpot \
//!   cargo test -p pg --test cron_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgCronLock;
use uuid::Uuid;
use worker::CronLock;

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
async fn a_second_node_skips_an_entry_that_is_already_running() {
    let database = database();
    let lock = PgCronLock::new(database.clone());
    let id = format!("rust-cron-test-{}", Uuid::new_v4());
    let expression = "0 0 0 * * ?";

    lock.ensure(&id, expression).await.expect("insert row");
    let running = lock
        .try_acquire(&id, expression)
        .await
        .expect("first lock")
        .expect("first node owns the row");

    assert!(
        lock.try_acquire(&id, expression)
            .await
            .expect("second attempt")
            .is_none(),
        "the row stays locked while the first run is open"
    );

    running.release().await.expect("commit");
    let next = lock
        .try_acquire(&id, expression)
        .await
        .expect("third attempt")
        .expect("lock is free after the commit");
    next.release().await.expect("commit");

    sqlx::query("DELETE FROM scheduled_task WHERE id = $1")
        .bind(&id)
        .execute(database.pool())
        .await
        .expect("cleanup");
}
