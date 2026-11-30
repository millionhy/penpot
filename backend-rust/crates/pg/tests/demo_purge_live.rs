//! Live check for the demo-profile purge transaction.
//!
//! Run only against a disposable migrated database:
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@localhost:5433/penpot \
//!   cargo test -p pg --test demo_purge_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgDemoPurge;
use uuid::Uuid;
use worker::DemoPurgeTasks;

fn database() -> db::Database {
    let url = std::env::var("PENPOT_TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://penpot:penpot@127.0.0.1:5433/penpot".to_owned());
    let mut options = db::DbOptions::new(url);
    options.max_connections = 4;
    options.min_connections = 0;
    options.acquire_timeout = Duration::from_secs(5);
    db::Database::connect(options).expect("pool")
}

#[tokio::test]
#[ignore = "needs a disposable migrated PostgreSQL database"]
async fn purge_marks_the_profile_and_enqueues_delete_object() {
    let database = database();
    let profile_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO profile (id, fullname, email, photo, password, is_demo) \
         VALUES ($1, 'Demo', $2, '', '!', true)",
    )
    .bind(profile_id)
    .bind(format!("demo-{profile_id}@example.com"))
    .execute(database.pool())
    .await
    .expect("insert profile");

    let purged = PgDemoPurge::new(database.clone(), "acme")
        .purge(profile_id)
        .await
        .expect("purge");
    assert!(purged);

    let deleted_at: Option<i64> = sqlx::query_scalar(
        "SELECT (extract(epoch FROM deleted_at) * 1000)::bigint \
           FROM profile WHERE id = $1",
    )
    .bind(profile_id)
    .fetch_one(database.pool())
    .await
    .expect("profile");
    assert!(deleted_at.is_some());

    let queued: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM task \
          WHERE name = 'delete-object' \
            AND queue = 'acme:default' \
            AND props->>'~:id' = $1",
    )
    .bind(profile_id.to_string())
    .fetch_one(database.pool())
    .await
    .expect("queued task");
    assert_eq!(queued, 1);

    sqlx::query("DELETE FROM task WHERE props->>'~:id' = $1")
        .bind(profile_id.to_string())
        .execute(database.pool())
        .await
        .expect("cleanup task");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile_id)
        .execute(database.pool())
        .await
        .expect("cleanup profile");
}
