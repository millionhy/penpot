//! Live file snapshot listing for M51.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test snapshots_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgFileStore;
use rpc::commands::snapshots::SnapshotStore;
use uuid::Uuid;

fn database() -> db::Database {
    let url = std::env::var("PENPOT_TEST_DATABASE_URL").expect("PENPOT_TEST_DATABASE_URL");
    let mut options = db::DbOptions::new(url);
    options.max_connections = 2;
    options.min_connections = 0;
    options.acquire_timeout = Duration::from_secs(5);
    db::Database::connect(options).expect("pool")
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end snapshot list")]
async fn visible_snapshots_filter_and_order() {
    let database = database();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let file = Uuid::new_v4();
    let other_file = Uuid::new_v4();
    let now_ms = 1_700_000_000_000_i64;

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Snapshot Owner', '!', true)",
    )
    .bind(profile)
    .bind(format!("rust-snapshot-{profile}@example.com"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-snapshot')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query("INSERT INTO project (id, team_id, name) VALUES ($1, $2, 'Drafts')")
        .bind(project)
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert project");
    for id in [file, other_file] {
        sqlx::query(
            "INSERT INTO file (id, project_id, name, features, is_shared) \
             VALUES ($1, $2, 'Board', ARRAY['components/v2'], false)",
        )
        .bind(id)
        .bind(project)
        .execute(database.pool())
        .await
        .expect("insert file");
    }

    let user_snapshot = Uuid::new_v4();
    let future_system = Uuid::new_v4();
    let expired_system = Uuid::new_v4();
    let unlabelled = Uuid::new_v4();
    let foreign = Uuid::new_v4();
    let rows = [
        (
            user_snapshot,
            file,
            Some("user-1"),
            "user",
            now_ms + 2_000,
            None,
        ),
        (
            future_system,
            file,
            Some("system-1"),
            "system",
            now_ms + 1_000,
            Some(now_ms + 3_600_000),
        ),
        (
            expired_system,
            file,
            Some("system-old"),
            "system",
            now_ms,
            Some(now_ms - 1_000),
        ),
        (unlabelled, file, None, "user", now_ms + 4_000, None),
        (
            foreign,
            other_file,
            Some("elsewhere"),
            "user",
            now_ms + 5_000,
            None,
        ),
    ];
    for (id, file_id, label, created_by, created_at_ms, deleted_at_ms) in rows {
        sqlx::query(
            "INSERT INTO file_change \
                 (id, file_id, label, created_by, version, revn, created_at, \
                  updated_at, deleted_at, features, migrations, profile_id) \
             VALUES ($1, $2, $3, $4, 67, 4, \
                     to_timestamp($5::bigint::double precision / 1000.0), \
                     to_timestamp($5::bigint::double precision / 1000.0), \
                     to_timestamp($6::bigint::double precision / 1000.0), \
                     ARRAY['components/v2'], ARRAY['migration-1'], $7)",
        )
        .bind(id)
        .bind(file_id)
        .bind(label)
        .bind(created_by)
        .bind(created_at_ms)
        .bind(deleted_at_ms)
        .bind(profile)
        .execute(database.pool())
        .await
        .expect("insert snapshot");
    }

    let store = PgFileStore::new(database.clone());
    let snapshots = store
        .visible_snapshots(file, now_ms)
        .await
        .expect("snapshots");
    assert_eq!(snapshots.len(), 2);
    assert_eq!(snapshots[0].id, user_snapshot);
    assert_eq!(snapshots[0].label, "user-1");
    assert_eq!(snapshots[0].created_by, "user");
    assert_eq!(snapshots[1].id, future_system);
    assert_eq!(snapshots[1].created_by, "system");
    assert!(snapshots[1].deleted_at_ms.is_some());
}
