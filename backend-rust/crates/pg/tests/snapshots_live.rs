//! Live file snapshot listing, metadata writes, creation and restore.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test snapshots_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgFileStore;
use rpc::commands::snapshots::{NewSnapshot, RestoreSnapshot, SnapshotCounts, SnapshotStore};
use sqlx::Row;
use transit::Value;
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

    // The user snapshot owns a soft-deleted data row so the update path can
    // prove it clears both deleted markers.
    sqlx::query(
        "INSERT INTO file_data (file_id, id, type, deleted_at) \
         VALUES ($1, $2, 'snapshot', \
                 to_timestamp($3::bigint::double precision / 1000.0))",
    )
    .bind(file)
    .bind(user_snapshot)
    .bind(now_ms - 1_000)
    .execute(database.pool())
    .await
    .expect("insert snapshot data");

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

    let minimal = store
        .minimal_snapshot(user_snapshot, now_ms)
        .await
        .expect("minimal snapshot")
        .expect("visible row");
    assert_eq!(minimal.file_id, file);
    assert_eq!(minimal.label, "user-1");
    assert_eq!(minimal.created_by, "user");
    assert_eq!(minimal.profile_id, Some(profile));
    assert!(minimal.locked_by.is_none());
    assert!(store
        .minimal_snapshot(expired_system, now_ms)
        .await
        .expect("expired lookup")
        .is_none());

    assert!(store
        .update_snapshot(user_snapshot, file, "renamed", now_ms + 10)
        .await
        .expect("update snapshot"));
    let label: String = sqlx::query_scalar("SELECT label FROM file_change WHERE id = $1")
        .bind(user_snapshot)
        .fetch_one(database.pool())
        .await
        .expect("label probe");
    assert_eq!(label, "renamed");
    let data_deleted: Option<i64> = sqlx::query_scalar(
        "SELECT (extract(epoch FROM deleted_at) * 1000)::bigint \
           FROM file_data WHERE file_id = $1 AND id = $2",
    )
    .bind(file)
    .bind(user_snapshot)
    .fetch_one(database.pool())
    .await
    .expect("data probe");
    assert!(data_deleted.is_none());

    let bundle = store
        .snapshot_bundle(file, user_snapshot, now_ms)
        .await
        .expect("snapshot bundle")
        .expect("visible bundle");
    assert_eq!(bundle.revn, 4);
    assert_eq!(bundle.version, Some(67));
    assert_eq!(bundle.features, vec!["components/v2".to_owned()]);
    assert!(bundle.data.is_none());
    assert!(store
        .snapshot_bundle(other_file, user_snapshot, now_ms)
        .await
        .expect("foreign bundle")
        .is_none());

    assert!(store
        .lock_snapshot(user_snapshot, profile)
        .await
        .expect("lock"));
    let locked_by: Option<Uuid> =
        sqlx::query_scalar("SELECT locked_by FROM file_change WHERE id = $1")
            .bind(user_snapshot)
            .fetch_one(database.pool())
            .await
            .expect("lock probe");
    assert_eq!(locked_by, Some(profile));
    assert!(store.unlock_snapshot(user_snapshot).await.expect("unlock"));
    let locked_by: Option<Uuid> =
        sqlx::query_scalar("SELECT locked_by FROM file_change WHERE id = $1")
            .bind(user_snapshot)
            .fetch_one(database.pool())
            .await
            .expect("unlock probe");
    assert!(locked_by.is_none());

    let queue = "live:default";
    let target = now_ms + 7 * 24 * 3600 * 1000;
    assert!(store
        .delete_snapshot(user_snapshot, file, target, now_ms, queue)
        .await
        .expect("delete snapshot"));
    let change_deleted: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM deleted_at) * 1000)::bigint \
           FROM file_change WHERE id = $1",
    )
    .bind(user_snapshot)
    .fetch_one(database.pool())
    .await
    .expect("change deleted probe");
    assert_eq!(change_deleted, target);
    let data_deleted: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM deleted_at) * 1000)::bigint \
           FROM file_data WHERE file_id = $1 AND id = $2",
    )
    .bind(file)
    .bind(user_snapshot)
    .fetch_one(database.pool())
    .await
    .expect("data deleted probe");
    assert_eq!(data_deleted, target);
    assert!(store
        .minimal_snapshot(user_snapshot, now_ms)
        .await
        .expect("deleted lookup")
        .is_none());

    let task = sqlx::query("SELECT name, props::text AS props FROM task WHERE queue = $1")
        .bind(queue)
        .fetch_one(database.pool())
        .await
        .expect("delete-object task");
    let task_name: String = task.try_get("name").expect("task name");
    let props: String = task.try_get("props").expect("task props");
    assert_eq!(task_name, "delete-object");
    let decoded = transit::decode(&props).expect("transit props");
    assert_eq!(
        decoded.get_kw("object").and_then(Value::as_keyword),
        Some("snapshot")
    );
    assert_eq!(
        decoded.get_kw("id").and_then(Value::as_uuid),
        Some(user_snapshot)
    );
    assert_eq!(
        decoded.get_kw("file-id").and_then(Value::as_uuid),
        Some(file)
    );
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end snapshot create")]
async fn create_snapshot_inserts_change_and_data_rows() {
    let database = database();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let file = Uuid::new_v4();
    let snapshot_id = Uuid::new_v4();
    let now_ms = 1_700_000_000_000_i64;

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Snapshot Writer', '!', true)",
    )
    .bind(profile)
    .bind(format!("rust-snapshot-create-{profile}@example.com"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-snapshot-create')")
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
    sqlx::query(
        "INSERT INTO file (id, project_id, name, features, is_shared) \
         VALUES ($1, $2, 'Board', ARRAY['components/v2'], false)",
    )
    .bind(file)
    .bind(project)
    .execute(database.pool())
    .await
    .expect("insert file");

    let store = PgFileStore::new(database.clone());
    store
        .create_snapshot(NewSnapshot {
            id: snapshot_id,
            file_id: file,
            revn: 9,
            version: Some(68),
            label: "first".to_owned(),
            features: vec!["components/v2".to_owned()],
            migrations: vec!["0030-remove-stroke-per-side-attr".to_owned()],
            profile_id: Some(profile),
            created_at_ms: now_ms,
            data: vec![1, 2, 3],
            created_by: "user".to_owned(),
            deleted_at_ms: None,
        })
        .await
        .expect("create snapshot");

    let change = sqlx::query(
        "SELECT revn, version, label, created_by, features, migrations, \
                (extract(epoch FROM created_at) * 1000)::bigint AS created_ms, \
                (extract(epoch FROM updated_at) * 1000)::bigint AS updated_ms, \
                profile_id \
           FROM file_change WHERE id = $1",
    )
    .bind(snapshot_id)
    .fetch_one(database.pool())
    .await
    .expect("change row");
    assert_eq!(change.try_get::<i64, _>("revn").unwrap(), 9);
    assert_eq!(change.try_get::<i32, _>("version").unwrap(), 68);
    assert_eq!(change.try_get::<String, _>("label").unwrap(), "first");
    assert_eq!(change.try_get::<String, _>("created_by").unwrap(), "user");
    assert_eq!(
        change
            .try_get::<Vec<String>, _>("features")
            .unwrap()
            .as_slice(),
        ["components/v2"]
    );
    assert!(change
        .try_get::<Option<Vec<String>>, _>("migrations")
        .unwrap()
        .is_some_and(|rows| rows.is_empty()));
    assert_eq!(change.try_get::<i64, _>("created_ms").unwrap(), now_ms);
    assert_eq!(change.try_get::<i64, _>("updated_ms").unwrap(), now_ms);
    assert_eq!(
        change.try_get::<Option<Uuid>, _>("profile_id").unwrap(),
        Some(profile)
    );

    let data =
        sqlx::query("SELECT type, backend, data FROM file_data WHERE file_id = $1 AND id = $2")
            .bind(file)
            .bind(snapshot_id)
            .fetch_one(database.pool())
            .await
            .expect("data row");
    assert_eq!(data.try_get::<String, _>("type").unwrap(), "snapshot");
    assert_eq!(data.try_get::<String, _>("backend").unwrap(), "db");
    assert_eq!(data.try_get::<Vec<u8>, _>("data").unwrap(), vec![1, 2, 3]);

    let counts = store.snapshot_counts(file, team).await.expect("counts");
    assert_eq!(
        counts,
        SnapshotCounts {
            per_file: 1,
            per_team: 1
        }
    );

    sqlx::query(
        "UPDATE file_change SET deleted_at = \
            to_timestamp($2::bigint::double precision / 1000.0) WHERE id = $1",
    )
    .bind(snapshot_id)
    .bind(now_ms)
    .execute(database.pool())
    .await
    .expect("soft delete change");
    let counts = store
        .snapshot_counts(file, team)
        .await
        .expect("counts after delete");
    assert_eq!(
        counts,
        SnapshotCounts {
            per_file: 0,
            per_team: 0
        }
    );
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end snapshot restore")]
async fn restore_snapshot_replaces_file_data_and_bumps_revn() {
    let database = database();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let file = Uuid::new_v4();
    let snapshot_id = Uuid::new_v4();
    let now_ms = 1_700_000_000_000_i64;

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Restore Owner', '!', true)",
    )
    .bind(profile)
    .bind(format!("rust-restore-{profile}@example.com"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-restore')")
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
    sqlx::query(
        "INSERT INTO file (id, project_id, name, revn, vern, version, features, \
                           has_media_trimmed, is_shared) \
         VALUES ($1, $2, 'Board', 3, 10, 65, ARRAY['components/v2'], true, false)",
    )
    .bind(file)
    .bind(project)
    .execute(database.pool())
    .await
    .expect("insert file");
    sqlx::query(
        "INSERT INTO file_data (id, file_id, type, backend, data) \
         VALUES ($1, $1, 'main', 'db', $2)",
    )
    .bind(file)
    .bind(vec![9_u8, 9, 9])
    .execute(database.pool())
    .await
    .expect("insert main data");
    sqlx::query(
        "INSERT INTO file_change \
             (id, file_id, label, created_by, version, revn, features, \
              migrations, profile_id, created_at, updated_at) \
         VALUES ($1, $2, 'restore-me', 'user', 66, 2, ARRAY['components/v2'], \
                 ARRAY[]::text[], $3, now(), now())",
    )
    .bind(snapshot_id)
    .bind(file)
    .bind(profile)
    .execute(database.pool())
    .await
    .expect("insert snapshot change");
    sqlx::query(
        "INSERT INTO file_data (id, file_id, type, backend, data) \
         VALUES ($1, $2, 'snapshot', 'db', $3)",
    )
    .bind(snapshot_id)
    .bind(file)
    .bind(vec![1_u8, 2, 3])
    .execute(database.pool())
    .await
    .expect("insert snapshot data");

    let store = PgFileStore::new(database.clone());
    let vern = 42_i32;
    let modified_at_ms = now_ms - 60_000;
    let restored = store
        .restore_snapshot(RestoreSnapshot {
            file_id: file,
            snapshot_id,
            expected_revn: 3,
            vern,
            version: Some(66),
            features: vec!["components/v2".to_owned()],
            migrations: Some(vec!["0030-remove-stroke-per-side-attr".to_owned()]),
            modified_at_ms,
            now_ms,
            data: vec![1, 2, 3],
        })
        .await
        .expect("restore snapshot");
    assert_eq!(restored, vern);

    let row = sqlx::query(
        "SELECT revn, vern, version, has_media_trimmed, features, \
                (extract(epoch FROM modified_at) * 1000)::bigint AS modified_ms \
           FROM file WHERE id = $1",
    )
    .bind(file)
    .fetch_one(database.pool())
    .await
    .expect("file row");
    assert_eq!(row.try_get::<i64, _>("revn").unwrap(), 4);
    assert_eq!(row.try_get::<i32, _>("vern").unwrap(), vern);
    assert_eq!(row.try_get::<i32, _>("version").unwrap(), 66);
    assert!(!row.try_get::<bool, _>("has_media_trimmed").unwrap());
    assert_eq!(
        row.try_get::<Vec<String>, _>("features")
            .unwrap()
            .as_slice(),
        ["components/v2"]
    );
    assert_eq!(
        row.try_get::<i64, _>("modified_ms").unwrap(),
        modified_at_ms
    );
    let data: Vec<u8> = sqlx::query_scalar(
        "SELECT data FROM file_data WHERE file_id = $1 AND id = $1 AND type = 'main'",
    )
    .bind(file)
    .fetch_one(database.pool())
    .await
    .expect("main data");
    assert_eq!(data, vec![1, 2, 3]);
    let migrations: Vec<String> =
        sqlx::query_scalar("SELECT name FROM file_migration WHERE file_id = $1")
            .bind(file)
            .fetch_all(database.pool())
            .await
            .expect("restored migrations");
    assert_eq!(migrations, ["0030-remove-stroke-per-side-attr"]);

    let stale = store
        .restore_snapshot(RestoreSnapshot {
            file_id: file,
            snapshot_id,
            expected_revn: 3,
            vern,
            version: Some(66),
            features: vec!["components/v2".to_owned()],
            migrations: Some(vec!["0030-remove-stroke-per-side-attr".to_owned()]),
            modified_at_ms,
            now_ms,
            data: vec![1, 2, 3],
        })
        .await
        .expect_err("stale revn");
    assert_eq!(
        stale
            .data()
            .and_then(|data| data.get_kw("code"))
            .and_then(Value::as_keyword),
        Some("file-modified")
    );
}
