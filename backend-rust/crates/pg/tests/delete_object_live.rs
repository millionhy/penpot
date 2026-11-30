//! Live check for the `delete-object` -> `objects-gc` chain.
//!
//! Run only against a disposable migrated database:
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@localhost:5433/penpot \
//!   cargo test -p pg --test delete_object_live -- --ignored
//! ```

use std::time::Duration;

use chrono::Utc;
use pg::{PgDeleteObject, PgObjectsGc};
use transit::{Map, Value};
use uuid::Uuid;
use worker::{DeleteObject, ObjectsGc};

fn test_url() -> String {
    std::env::var("PENPOT_TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://penpot:penpot@127.0.0.1:5433/penpot".to_owned())
}

fn database() -> db::Database {
    let mut options = db::DbOptions::new(test_url());
    options.max_connections = 2;
    options.min_connections = 0;
    options.acquire_timeout = Duration::from_secs(5);
    db::Database::connect(options).expect("pool")
}

fn delete_props(object: &str, id: Uuid, deleted_at_ms: i64) -> Map {
    let mut props = Map::new();
    props.insert(Value::kw("object"), Value::kw(object));
    props.insert(Value::kw("id"), Value::Uuid(id));
    props.insert(Value::kw("deleted-at"), Value::Instant(deleted_at_ms));
    props
}

#[tokio::test]
#[ignore = "needs a disposable migrated PostgreSQL database; set PENPOT_TEST_DATABASE_URL"]
async fn deleting_a_project_cascades_to_its_file_and_objects_gc_purges_both() {
    let database = database();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let file = Uuid::new_v4();
    let now = Utc::now();

    sqlx::query(
        "INSERT INTO profile (id, email, password, fullname) \
         VALUES ($1, $2, '!', 'rust-delete-live')",
    )
    .bind(profile)
    .bind(format!("rust-delete-{profile}@example.invalid"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-delete-live')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query(
        "INSERT INTO team_profile_rel (team_id, profile_id, is_owner) \
         VALUES ($1, $2, true)",
    )
    .bind(team)
    .bind(profile)
    .execute(database.pool())
    .await
    .expect("insert team relation");
    sqlx::query("INSERT INTO project (id, team_id, name) VALUES ($1, $2, 'rust-delete-live')")
        .bind(project)
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert project");
    sqlx::query("INSERT INTO file (id, project_id, name) VALUES ($1, $2, 'rust-delete-live')")
        .bind(file)
        .bind(project)
        .execute(database.pool())
        .await
        .expect("insert file");

    let affected = PgDeleteObject::new(database.clone())
        .run(&delete_props("project", project, now.timestamp_millis()))
        .await
        .expect("delete project");
    assert!(affected >= 2, "affected {affected} rows");

    let marked: (bool, bool) = sqlx::query_as(
        "SELECT \
           (SELECT deleted_at IS NOT NULL FROM project WHERE id = $1), \
           (SELECT deleted_at IS NOT NULL FROM file WHERE id = $2)",
    )
    .bind(project)
    .bind(file)
    .fetch_one(database.pool())
    .await
    .expect("read markers");
    assert_eq!(marked, (true, true));

    let mut gc_props = Map::new();
    gc_props.insert(Value::kw("skip-delay"), Value::Bool(true));
    PgObjectsGc::new(database.clone())
        .run(&gc_props)
        .await
        .expect("objects gc");

    let remaining: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM project WHERE id = $1) \
              + (SELECT count(*) FROM file WHERE id = $2)",
    )
    .bind(project)
    .bind(file)
    .fetch_one(database.pool())
    .await
    .expect("count remaining");
    assert_eq!(remaining, 0);

    sqlx::query("DELETE FROM team_profile_rel WHERE team_id = $1")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("cleanup relation");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile)
        .execute(database.pool())
        .await
        .expect("cleanup profile");
    database.close().await;
}
