//! Live checks against a migrated Penpot database.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@localhost:5433/penpot \
//!   cargo test -p pg --test live -- --ignored
//! ```
//!
//! The auth tests read a random UUID and never write. The task test inserts
//! one row under a random tenant and removes it again; the storage tests do
//! the same with a random `storage_object` id. The GC test writes a pending
//! row plus one blob under a temporary directory. The `objects-gc` test
//! purges every pending soft delete with `skip-delay`, so run it only against
//! a disposable database.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use chrono::Utc;
use httpclient::{HttpRequest, HttpResponse, Transport, TransportError};
use pg::{
    PgAccessTokenStore, PgFileStore, PgObjectsGc, PgProjectStore, PgSessionGc, PgSessionStore,
    PgStorageGcRepository, PgStorageRepository, PgTaskRepository, PgTasksGc, PgWebhookRunner,
};
use rpc::auth::{AccessTokenStore, SessionStore};
use rpc::commands::file_create::FILE_VERSION;
use rpc::commands::files::{
    ChunkReservation, FileBlobStore, FileCopy, FileDataBackend, FileStore, UploadSessionChunks,
};
use rpc::commands::projects::ProjectStore;
use rpc::commands::viewer::{ViewerGrant, ViewerStore};
use rpc::file_update::FileDataWriter;
use sqlx::Row;
use storage::{
    Bucket, FsStore, ObjectStatus, StorageBackend, StorageGc, StorageMetadata, StorageObject,
    StorageRepository,
};
use transit::{Map, Value};
use uuid::Uuid;
use worker::{
    HandlerResult, ObjectsGc, SessionGc, SubmitOptions, Task, TaskRepository, TaskStatus, TasksGc,
    WebhookRunner,
};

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

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn an_unknown_session_is_none() {
    let store = PgSessionStore::new(database());
    let session = store
        .read_session(Uuid::new_v4())
        .await
        .expect("read session");
    assert!(session.is_none());
    store.database().close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn an_unknown_access_token_is_none() {
    let store = PgAccessTokenStore::new(database());
    let token = store.read_token(Uuid::new_v4()).await.expect("read token");
    assert!(token.is_none());
    store.database().close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn a_task_round_trips_through_claim_and_completion() {
    let repository = PgTaskRepository::new(database());
    let now = Utc::now();
    let mut props = Map::new();
    props.insert(
        Value::Keyword("email".into()),
        Value::Str("live@example.com".into()),
    );
    let tenant = format!("rust-live-{}", Uuid::new_v4());
    let task = Task::new(
        Uuid::new_v4(),
        &tenant,
        SubmitOptions::new("sendmail").props(props).label("live"),
        now,
    );

    repository.insert(&task).await.expect("insert task");

    let loaded = repository
        .get(task.id)
        .await
        .expect("read task")
        .expect("task row");
    assert_eq!(loaded.id, task.id);
    assert_eq!(loaded.name, "sendmail");
    assert_eq!(loaded.label, "live");
    assert_eq!(loaded.props, task.props);
    assert_eq!(loaded.status, TaskStatus::New);
    assert_eq!(loaded.scheduled_at, task.scheduled_at);

    let mut batch = repository.begin_batch().await.expect("begin batch");
    let claimed = batch
        .select_next(Utc::now(), &tenant, 10)
        .await
        .expect("select");
    assert_eq!(claimed.len(), 1);
    assert_eq!(claimed[0].id, task.id);
    assert_eq!(
        batch
            .mark_scheduled(&[task.id])
            .await
            .expect("mark scheduled"),
        1
    );
    batch.commit().await.expect("commit batch");

    assert!(repository
        .mark_running(task.id, Utc::now())
        .await
        .expect("mark running"));

    let mut finished = repository
        .get(task.id)
        .await
        .expect("reload")
        .expect("task row");
    finished.apply_result(HandlerResult::Completed, Utc::now());
    assert!(repository.save(&finished).await.expect("save"));

    let completed = repository
        .get(task.id)
        .await
        .expect("reload")
        .expect("task row");
    assert_eq!(completed.status, TaskStatus::Completed);
    assert!(completed.completed_at.is_some());

    sqlx::query("DELETE FROM task WHERE id = $1")
        .bind(task.id)
        .execute(repository.database().pool())
        .await
        .expect("delete task");
    repository.database().close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn a_storage_object_round_trips_and_soft_deletes() {
    let repository = PgStorageRepository::new(database());
    let hash = format!("blake2b:live-{}", Uuid::new_v4());
    let metadata = StorageMetadata::new(Bucket::FileMediaObject, "image/png").with_hash(&hash);
    let object =
        StorageObject::new_pending(Uuid::new_v4(), 42, Utc::now(), StorageBackend::Fs, metadata);

    repository.insert(&object).await.expect("insert object");
    assert!(repository
        .get_valid(object.id)
        .await
        .expect("pending is invisible")
        .is_none());

    assert!(repository.promote(object.id).await.expect("promote"));
    let valid = repository
        .get_valid(object.id)
        .await
        .expect("read object")
        .expect("valid row");
    assert_eq!(valid.id, object.id);
    assert_eq!(valid.size, 42);
    assert_eq!(valid.backend, StorageBackend::Fs);
    assert_eq!(valid.metadata, object.metadata);
    assert_eq!(valid.status, ObjectStatus::Valid);
    assert!(valid.expired_at.is_none());

    let found = repository
        .find_dedup(StorageBackend::Fs, "file-media-object", &hash)
        .await
        .expect("dedup probe")
        .expect("dedup row");
    assert_eq!(found.id, object.id);

    let touched = Utc::now();
    assert!(repository
        .set_touched(object.id, Some(touched))
        .await
        .expect("touch"));
    let touched_row = repository
        .get_valid(object.id)
        .await
        .expect("read object")
        .expect("valid row");
    assert_eq!(
        touched_row
            .touched_at
            .map(|instant| instant.timestamp_millis()),
        Some(touched.timestamp_millis())
    );

    assert!(repository
        .soft_delete(object.id, Utc::now())
        .await
        .expect("soft delete"));
    assert!(repository
        .get_valid(object.id)
        .await
        .expect("deleted is invisible")
        .is_none());
    assert!(!repository
        .soft_delete(object.id, Utc::now())
        .await
        .expect("second delete"));
    assert!(repository
        .find_dedup(StorageBackend::Fs, "file-media-object", &hash)
        .await
        .expect("dedup probe")
        .is_none());

    sqlx::query("DELETE FROM storage_object WHERE id = $1")
        .bind(object.id)
        .execute(repository.database().pool())
        .await
        .expect("delete object");
    repository.database().close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL and a writable temp directory; set PENPOT_TEST_DATABASE_URL"]
async fn a_pending_object_is_reclaimed_with_its_blob() {
    let database = database();
    let directory = std::env::temp_dir().join(format!("penpot-gc-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&directory).expect("temp directory");
    let store = Arc::new(FsStore::new(&directory));

    let id = Uuid::new_v4();
    let metadata = StorageMetadata::new(Bucket::Tempfile, "text/plain");
    let created_at = Utc::now() - chrono::Duration::hours(25);
    let object = StorageObject::new_pending(id, 6, created_at, StorageBackend::Fs, metadata);
    PgStorageRepository::new(database.clone())
        .insert(&object)
        .await
        .expect("insert pending");
    let blob = store.object_path(id);
    std::fs::create_dir_all(blob.parent().expect("blob parent")).expect("blob directory");
    std::fs::write(&blob, b"orphan").expect("blob");

    let gc = StorageGc::new(PgStorageGcRepository::new(database.clone()), store.clone());
    let report = gc.run_pending().await.expect("pending pass");
    assert!(report.pending_removed >= 1);
    assert!(!store.object_path(id).exists());

    let row: Option<Uuid> = sqlx::query_scalar("SELECT id FROM storage_object WHERE id = $1")
        .bind(id)
        .fetch_optional(database.pool())
        .await
        .expect("row probe");
    assert!(row.is_none());

    std::fs::remove_dir_all(&directory).expect("cleanup directory");
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn tasks_gc_deletes_old_rows_and_honours_rollback() {
    let database = database();
    let repository = PgTaskRepository::new(database.clone());
    let now = Utc::now();
    let tenant = format!("rust-gc-{}", Uuid::new_v4());
    let mut old = Task::new(Uuid::new_v4(), &tenant, SubmitOptions::new("tasks-gc"), now);
    old.scheduled_at = now - chrono::Duration::days(4000);
    let fresh = Task::new(Uuid::new_v4(), &tenant, SubmitOptions::new("tasks-gc"), now);
    repository.insert(&old).await.expect("insert old task");
    repository.insert(&fresh).await.expect("insert fresh task");

    let service = PgTasksGc::new(database.clone(), Duration::from_hours(24 * 7));
    let min_age = Duration::from_hours(24 * 3650);
    assert!(service.run(min_age, true).await.expect("dry run") >= 1);
    assert!(repository
        .get(old.id)
        .await
        .expect("read old task")
        .is_some());

    assert!(service.run(min_age, false).await.expect("delete pass") >= 1);
    assert!(repository
        .get(old.id)
        .await
        .expect("read old task")
        .is_none());
    assert!(repository
        .get(fresh.id)
        .await
        .expect("read fresh task")
        .is_some());

    sqlx::query("DELETE FROM task WHERE id = $1")
        .bind(fresh.id)
        .execute(database.pool())
        .await
        .expect("cleanup task");
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn session_gc_deletes_expired_rows() {
    let database = database();
    let now = Utc::now();
    let old_id = Uuid::new_v4();
    let fresh_id = Uuid::new_v4();
    let old_at = now - chrono::Duration::days(800);

    for (id, created_at) in [(old_id, old_at), (fresh_id, now)] {
        sqlx::query(
            "INSERT INTO http_session_v2 (id, created_at, modified_at, user_agent) \
             VALUES ($1, \
                     to_timestamp($2::bigint::double precision / 1000.0), \
                     to_timestamp($3::bigint::double precision / 1000.0), \
                     'rust-live')",
        )
        .bind(id)
        .bind(created_at.timestamp_millis())
        .bind(created_at.timestamp_millis())
        .execute(database.pool())
        .await
        .expect("insert session");
    }

    let service = PgSessionGc::new(
        database.clone(),
        Duration::from_hours(24 * 365),
        Duration::from_hours(24 * 730),
    );
    assert!(service.run().await.expect("session pass") >= 1);

    let remaining: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM http_session_v2 WHERE id = ANY($1::uuid[]) ORDER BY id")
            .bind(&[old_id, fresh_id][..])
            .fetch_all(database.pool())
            .await
            .expect("read sessions");
    assert_eq!(remaining, vec![fresh_id]);

    sqlx::query("DELETE FROM http_session_v2 WHERE id = $1")
        .bind(fresh_id)
        .execute(database.pool())
        .await
        .expect("cleanup session");
    database.close().await;
}

fn objects_gc_props() -> Map {
    let mut props = Map::new();
    props.insert(Value::Keyword("skip-delay".into()), Value::Bool(true));
    props
}

struct ObjectsGcFixture {
    profile: Uuid,
    team: Uuid,
    project: Uuid,
    file: Uuid,
    session: Uuid,
    object: Uuid,
}

async fn seed_objects_gc_fixture(
    database: &db::Database,
    now: chrono::DateTime<Utc>,
) -> ObjectsGcFixture {
    let fixture = ObjectsGcFixture {
        profile: Uuid::new_v4(),
        team: Uuid::new_v4(),
        project: Uuid::new_v4(),
        file: Uuid::new_v4(),
        session: Uuid::new_v4(),
        object: Uuid::new_v4(),
    };

    sqlx::query(
        "INSERT INTO profile (id, email, password, fullname, deleted_at) \
         VALUES ($1, $2, '!', 'rust-live', \
                 to_timestamp($3::bigint::double precision / 1000.0))",
    )
    .bind(fixture.profile)
    .bind(format!("rust-live-{}@example.invalid", fixture.profile))
    .bind((now - chrono::Duration::seconds(1)).timestamp_millis())
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live')")
        .bind(fixture.team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query(
        "INSERT INTO team_profile_rel (team_id, profile_id, is_owner) \
         VALUES ($1, $2, true)",
    )
    .bind(fixture.team)
    .bind(fixture.profile)
    .execute(database.pool())
    .await
    .expect("insert team relation");
    sqlx::query("INSERT INTO project (id, team_id, name) VALUES ($1, $2, 'rust-live')")
        .bind(fixture.project)
        .bind(fixture.team)
        .execute(database.pool())
        .await
        .expect("insert project");
    sqlx::query("INSERT INTO file (id, project_id, name) VALUES ($1, $2, 'rust-live')")
        .bind(fixture.file)
        .bind(fixture.project)
        .execute(database.pool())
        .await
        .expect("insert file");
    sqlx::query("INSERT INTO storage_object (id, size, backend) VALUES ($1, 1, 'fs')")
        .bind(fixture.object)
        .execute(database.pool())
        .await
        .expect("insert storage object");
    sqlx::query("INSERT INTO upload_session (id, profile_id, total_chunks) VALUES ($1, $2, 1)")
        .bind(fixture.session)
        .bind(fixture.profile)
        .execute(database.pool())
        .await
        .expect("insert upload session");
    sqlx::query(
        "INSERT INTO upload_session_chunk (session_id, object_id, chunk_index) \
         VALUES ($1, $2, 0)",
    )
    .bind(fixture.session)
    .bind(fixture.object)
    .execute(database.pool())
    .await
    .expect("insert upload chunk");
    fixture
}

#[tokio::test]
#[ignore = "needs a disposable migrated PostgreSQL database; set PENPOT_TEST_DATABASE_URL"]
async fn objects_gc_purges_a_deleted_profile_cascade_and_touches_chunks() {
    let database = database();
    let fixture = seed_objects_gc_fixture(&database, Utc::now()).await;

    let processed = PgObjectsGc::new(database.clone())
        .run(&objects_gc_props())
        .await
        .expect("objects gc");
    assert!(processed >= 5, "processed {processed} rows");

    let survivors: Vec<(String, bool)> = sqlx::query_as(
        "SELECT 'profile' AS name, EXISTS (SELECT 1 FROM profile WHERE id = $1) AS present \
          UNION ALL SELECT 'team', EXISTS (SELECT 1 FROM team WHERE id = $2) \
          UNION ALL SELECT 'project', EXISTS (SELECT 1 FROM project WHERE id = $3) \
          UNION ALL SELECT 'file', EXISTS (SELECT 1 FROM file WHERE id = $4) \
          UNION ALL SELECT 'upload_session', EXISTS (SELECT 1 FROM upload_session WHERE id = $5)",
    )
    .bind(fixture.profile)
    .bind(fixture.team)
    .bind(fixture.project)
    .bind(fixture.file)
    .bind(fixture.session)
    .fetch_all(database.pool())
    .await
    .expect("row probe");
    for (name, present) in survivors {
        assert!(!present, "{name} row survived");
    }

    let chunks: i64 =
        sqlx::query_scalar("SELECT count(*) FROM upload_session_chunk WHERE session_id = $1")
            .bind(fixture.session)
            .fetch_one(database.pool())
            .await
            .expect("chunk probe");
    assert_eq!(chunks, 0);

    let touched_ms: Option<i64> = sqlx::query_scalar(
        "SELECT (extract(epoch FROM touched_at) * 1000)::bigint \
           FROM storage_object WHERE id = $1",
    )
    .bind(fixture.object)
    .fetch_one(database.pool())
    .await
    .expect("object probe");
    let touched_ms = touched_ms.expect("chunk object was touched");
    // `skip-delay` pushes soft deletes ten years ahead, but storage objects
    // must stay on the wall clock so the storage GC can reclaim them.
    assert!(touched_ms <= Utc::now().timestamp_millis());

    sqlx::query("DELETE FROM storage_object WHERE id = $1")
        .bind(fixture.object)
        .execute(database.pool())
        .await
        .expect("cleanup object");
    database.close().await;
}

/// Fake transport for the webhook tests: no socket, fixed status.
struct FixedStatus {
    status: u16,
}

#[async_trait::async_trait]
impl Transport for FixedStatus {
    async fn send(&self, _request: HttpRequest) -> Result<HttpResponse, TransportError> {
        Ok(HttpResponse {
            status: self.status,
            headers: Vec::new(),
            body: String::new(),
        })
    }
}

fn webhook_event() -> Map {
    let mut props = Map::new();
    props.insert(Value::Keyword("team-id".into()), Value::Uuid(Uuid::nil()));
    let mut event = Map::new();
    event.insert(Value::Keyword("type".into()), Value::Str("command".into()));
    event.insert(
        Value::Keyword("name".into()),
        Value::Str("create-project".into()),
    );
    event.insert(Value::Keyword("props".into()), Value::Map(props));
    event
}

fn webhook_config(id: Uuid) -> Map {
    let mut config = Map::new();
    config.insert(Value::Keyword("id".into()), Value::Uuid(id));
    config.insert(
        Value::Keyword("uri".into()),
        Value::Str(format!("https://example.invalid/{id}")),
    );
    config.insert(
        Value::Keyword("mtype".into()),
        Value::Str("application/json".into()),
    );
    config
}

async fn insert_webhook(database: &db::Database, id: Uuid) -> Uuid {
    // `webhook.team_id` is a real foreign key, so the fixture owns a
    // throwaway team instead of relying on a pre-seeded zero UUID.
    let team = Uuid::new_v4();
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-webhook')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query(
        "INSERT INTO webhook (id, team_id, uri, mtype) \
         VALUES ($1, $2, $3, 'application/json')",
    )
    .bind(id)
    .bind(team)
    .bind(format!("https://example.invalid/{id}"))
    .execute(database.pool())
    .await
    .expect("insert webhook");
    team
}

/// Remove the webhook and its throwaway team. Deleting a team trips
/// `deletion_protection`, so the fixture turns the trigger off for the
/// cleanup transaction.
async fn cleanup_webhook(database: &db::Database, id: Uuid, team: Uuid) {
    sqlx::query("DELETE FROM webhook WHERE id = $1")
        .bind(id)
        .execute(database.pool())
        .await
        .expect("cleanup webhook");
    let mut tx = database.begin().await.expect("cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection = 'off'")
        .execute(&mut *tx)
        .await
        .expect("lift deletion protection");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team)
        .execute(&mut *tx)
        .await
        .expect("cleanup team");
    tx.commit().await.expect("cleanup commit");
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn webhook_failures_are_recorded_and_disable_the_hook() {
    let database = database();
    let id = Uuid::new_v4();
    let team = insert_webhook(&database, id).await;

    let runner = PgWebhookRunner::new(database.clone(), Arc::new(FixedStatus { status: 400 }));
    let event = webhook_event();
    let config = webhook_config(id);
    for _ in 0..3 {
        runner.run(&event, &config).await.expect("delivery");
    }

    let deliveries: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT error_code FROM webhook_delivery WHERE webhook_id = $1 ORDER BY created_at",
    )
    .bind(id)
    .fetch_all(database.pool())
    .await
    .expect("deliveries");
    assert_eq!(deliveries.len(), 3);
    assert!(deliveries
        .iter()
        .all(|code| code.as_deref() == Some("unexpected-status:400")));

    let row = sqlx::query("SELECT error_code, error_count, is_active FROM webhook WHERE id = $1")
        .bind(id)
        .fetch_one(database.pool())
        .await
        .expect("webhook row");
    let error_code: Option<String> = row.try_get("error_code").expect("error code");
    let error_count: i16 = row.try_get("error_count").expect("error count");
    let is_active: Option<bool> = row.try_get("is_active").expect("is active");
    assert_eq!(error_code.as_deref(), Some("unexpected-status:400"));
    assert_eq!(error_count, 3);
    assert_eq!(is_active, Some(false));

    cleanup_webhook(&database, id, team).await;
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn a_successful_delivery_clears_the_error_state() {
    let database = database();
    let id = Uuid::new_v4();
    let team = insert_webhook(&database, id).await;

    let event = webhook_event();
    let config = webhook_config(id);
    PgWebhookRunner::new(database.clone(), Arc::new(FixedStatus { status: 500 }))
        .run(&event, &config)
        .await
        .expect("failed delivery");
    PgWebhookRunner::new(database.clone(), Arc::new(FixedStatus { status: 204 }))
        .run(&event, &config)
        .await
        .expect("successful delivery");

    let row = sqlx::query("SELECT error_code, error_count FROM webhook WHERE id = $1")
        .bind(id)
        .fetch_one(database.pool())
        .await
        .expect("webhook row");
    let error_code: Option<String> = row.try_get("error_code").expect("error code");
    let error_count: i16 = row.try_get("error_count").expect("error count");
    assert!(error_code.is_none());
    assert_eq!(error_count, 0);

    let codes: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT error_code FROM webhook_delivery WHERE webhook_id = $1 ORDER BY created_at",
    )
    .bind(id)
    .fetch_all(database.pool())
    .await
    .expect("deliveries");
    assert_eq!(codes.len(), 2);
    assert_eq!(codes[0].as_deref(), Some("unexpected-status:500"));
    assert!(codes[1].is_none());

    cleanup_webhook(&database, id, team).await;
    database.close().await;
}

/// Remove a throwaway team, its projects and the owner profile. `project`
/// references `team` without a cascade, and both `team` and `profile` carry
/// `deletion_protection` triggers, so the cleanup lifts the setting and
/// deletes the rows in dependency order inside one transaction.
async fn delete_team_rows(database: &db::Database, team: Uuid, profile: Uuid) {
    let mut tx = database.begin().await.expect("cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection = 'off'")
        .execute(&mut *tx)
        .await
        .expect("lift deletion protection");
    sqlx::query("DELETE FROM file WHERE project_id IN (SELECT id FROM project WHERE team_id = $1)")
        .bind(team)
        .execute(&mut *tx)
        .await
        .expect("cleanup files");
    sqlx::query("DELETE FROM project WHERE team_id = $1")
        .bind(team)
        .execute(&mut *tx)
        .await
        .expect("cleanup projects");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team)
        .execute(&mut *tx)
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile)
        .execute(&mut *tx)
        .await
        .expect("cleanup profile");
    tx.commit().await.expect("cleanup commit");
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end project round trip")]
async fn project_writes_round_trip_and_enqueue_the_delete_task() {
    let database = database();
    let now = Utc::now();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let draft = Uuid::new_v4();
    let file = Uuid::new_v4();
    let queue = format!("rust-live-{}:default", Uuid::new_v4());

    sqlx::query(
        "INSERT INTO profile (id, email, password, fullname) \
         VALUES ($1, $2, '!', 'rust-live')",
    )
    .bind(profile)
    .bind(format!("rust-live-{profile}@example.invalid"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-project')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query(
        "INSERT INTO team_profile_rel (team_id, profile_id, is_owner) VALUES ($1, $2, true)",
    )
    .bind(team)
    .bind(profile)
    .execute(database.pool())
    .await
    .expect("insert team relation");
    sqlx::query(
        "INSERT INTO project (id, team_id, name, is_default) \
         VALUES ($1, $2, 'Drafts', true)",
    )
    .bind(draft)
    .bind(team)
    .execute(database.pool())
    .await
    .expect("insert draft project");
    sqlx::query("INSERT INTO file (id, project_id, name) VALUES ($1, $2, 'Landing')")
        .bind(file)
        .bind(draft)
        .execute(database.pool())
        .await
        .expect("insert file");

    let store = PgProjectStore::new(database.clone());
    let team_flags = store
        .team_permissions(profile, team)
        .await
        .expect("team permissions")
        .expect("team member row");
    assert!(team_flags.edits());

    let project_flags = store
        .project_permissions(profile, draft)
        .await
        .expect("project permissions")
        .expect("team relation grants the project");
    assert!(project_flags.edits());
    assert!(
        store
            .project_permissions(Uuid::new_v4(), draft)
            .await
            .expect("foreign permissions")
            .is_none(),
        "a stranger has no project relation"
    );

    let detail = store
        .project_detail(draft)
        .await
        .expect("project detail")
        .expect("project row");
    assert_eq!(detail.id, draft);
    assert_eq!(detail.team_id, team);
    assert_eq!(detail.name, "Drafts");
    assert!(detail.is_default);
    assert!(detail.deleted_at_ms.is_none());

    let files = store.project_files(draft).await.expect("project files");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].id, file);
    assert_eq!(files[0].team_id, team);
    assert!(files[0].thumbnail_id.is_none());

    let all = store.all_projects(profile).await.expect("all projects");
    let listed = all
        .iter()
        .find(|row| row.id == draft)
        .expect("the draft project is editable");
    assert_eq!(listed.team_name, "rust-live-project");
    assert!(!listed.is_default_team);

    let now_ms = now.timestamp_millis();
    let created = store
        .create_project(profile, team, "Live", now_ms)
        .await
        .expect("create project");
    assert_eq!(created.name, "Live");
    assert!(!created.is_default);
    assert!(!created.is_pinned);

    let owner_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM project_profile_rel WHERE project_id = $1 AND is_owner",
    )
    .bind(created.id)
    .fetch_one(database.pool())
    .await
    .expect("owner probe");
    assert_eq!(owner_rows, 1);
    let pin_rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM team_project_profile_rel \
          WHERE project_id = $1 AND profile_id = $2 AND NOT is_pinned",
    )
    .bind(created.id)
    .bind(profile)
    .fetch_one(database.pool())
    .await
    .expect("pin probe");
    assert_eq!(pin_rows, 1);

    assert!(store
        .set_project_pin(profile, team, created.id, true)
        .await
        .expect("pin"));
    let pinned: bool =
        sqlx::query_scalar("SELECT is_pinned FROM team_project_profile_rel WHERE project_id = $1")
            .bind(created.id)
            .fetch_one(database.pool())
            .await
            .expect("pinned probe");
    assert!(pinned);
    assert!(
        !store
            .set_project_pin(profile, Uuid::new_v4(), created.id, false)
            .await
            .expect("foreign team pin"),
        "the upsert refuses a team that does not own the project"
    );

    store
        .rename_project(created.id, "Renamed")
        .await
        .expect("rename");
    let name: String = sqlx::query_scalar("SELECT name FROM project WHERE id = $1")
        .bind(created.id)
        .fetch_one(database.pool())
        .await
        .expect("name probe");
    assert_eq!(name, "Renamed");

    let non_deletable = store
        .delete_project(draft, now_ms + 7 * 24 * 3600 * 1000, now_ms, &queue)
        .await
        .expect_err("the default project cannot be deleted");
    let code = non_deletable
        .data()
        .and_then(|data| data.get_kw("code"))
        .and_then(Value::as_keyword);
    assert_eq!(code, Some("non-deletable-project"));
    let draft_deleted: Option<i64> = sqlx::query_scalar(
        "SELECT (extract(epoch FROM deleted_at) * 1000)::bigint \
           FROM project WHERE id = $1",
    )
    .bind(draft)
    .fetch_one(database.pool())
    .await
    .expect("draft deletion probe");
    assert!(
        draft_deleted.is_none(),
        "the failed delete rolled its update back"
    );

    let deleted_at_ms = now_ms + 7 * 24 * 3600 * 1000;
    store
        .delete_project(created.id, deleted_at_ms, now_ms, &queue)
        .await
        .expect("delete project");
    let deleted_at: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM deleted_at) * 1000)::bigint \
           FROM project WHERE id = $1",
    )
    .bind(created.id)
    .fetch_one(database.pool())
    .await
    .expect("deleted_at probe");
    assert_eq!(deleted_at, deleted_at_ms);

    let task = sqlx::query(
        "SELECT name, props::text AS props, priority, max_retries \
           FROM task WHERE queue = $1",
    )
    .bind(&queue)
    .fetch_one(database.pool())
    .await
    .expect("delete-object task");
    let task_name: String = task.try_get("name").expect("task name");
    let props: String = task.try_get("props").expect("task props");
    let priority: i16 = task.try_get("priority").expect("priority");
    assert_eq!(task_name, "delete-object");
    assert_eq!(priority, 100);
    let decoded = transit::decode(&props).expect("transit props");
    assert_eq!(
        decoded.get_kw("object").and_then(Value::as_keyword),
        Some("project")
    );
    assert_eq!(
        decoded.get_kw("id").and_then(Value::as_uuid),
        Some(created.id)
    );
    assert_eq!(
        decoded.get_kw("deleted-at").and_then(Value::as_i64),
        Some(deleted_at_ms)
    );

    assert!(
        store.rename_project(created.id, "Gone").await.is_err(),
        "a soft-deleted project cannot be renamed"
    );

    sqlx::query("DELETE FROM task WHERE queue = $1")
        .bind(&queue)
        .execute(database.pool())
        .await
        .expect("cleanup task");
    delete_team_rows(&database, team, profile).await;
    database.close().await;
}

/// Remove the M22 fixture: library links first (`library_file_id` is
/// `ON DELETE RESTRICT`), then files, projects, the team and both profiles.
async fn delete_file_rows(database: &db::Database, team: Uuid, profiles: &[Uuid]) {
    let mut tx = database.begin().await.expect("cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection = 'off'")
        .execute(&mut *tx)
        .await
        .expect("lift deletion protection");
    sqlx::query(
        "DELETE FROM file_library_rel \
          WHERE file_id IN (SELECT id FROM file WHERE project_id IN \
                            (SELECT id FROM project WHERE team_id = $1)) \
             OR library_file_id IN (SELECT id FROM file WHERE project_id IN \
                                    (SELECT id FROM project WHERE team_id = $1))",
    )
    .bind(team)
    .execute(&mut *tx)
    .await
    .expect("cleanup library links");
    sqlx::query("DELETE FROM file WHERE project_id IN (SELECT id FROM project WHERE team_id = $1)")
        .bind(team)
        .execute(&mut *tx)
        .await
        .expect("cleanup files");
    sqlx::query("DELETE FROM project WHERE team_id = $1")
        .bind(team)
        .execute(&mut *tx)
        .await
        .expect("cleanup projects");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team)
        .execute(&mut *tx)
        .await
        .expect("cleanup team");
    for profile in profiles {
        sqlx::query("DELETE FROM profile WHERE id = $1")
            .bind(profile)
            .execute(&mut *tx)
            .await
            .expect("cleanup profile");
    }
    tx.commit().await.expect("cleanup commit");
}

async fn delete_trash_rows(database: &db::Database, team: Uuid, storage: Uuid) {
    let mut tx = database.begin().await.expect("trash cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection = 'off'")
        .execute(&mut *tx)
        .await
        .expect("lift deletion protection");
    for sql in [
        "DELETE FROM file_tagged_object_thumbnail WHERE file_id IN \
         (SELECT id FROM file WHERE project_id IN \
          (SELECT id FROM project WHERE team_id = $1))",
        "DELETE FROM file_thumbnail WHERE file_id IN \
         (SELECT id FROM file WHERE project_id IN \
          (SELECT id FROM project WHERE team_id = $1))",
        "DELETE FROM file_data WHERE file_id IN \
         (SELECT id FROM file WHERE project_id IN \
          (SELECT id FROM project WHERE team_id = $1))",
        "DELETE FROM file_change WHERE file_id IN \
         (SELECT id FROM file WHERE project_id IN \
          (SELECT id FROM project WHERE team_id = $1))",
        "DELETE FROM file_media_object WHERE file_id IN \
         (SELECT id FROM file WHERE project_id IN \
          (SELECT id FROM project WHERE team_id = $1))",
    ] {
        sqlx::query(sql)
            .bind(team)
            .execute(&mut *tx)
            .await
            .expect("delete trash child rows");
    }
    sqlx::query("DELETE FROM storage_object WHERE id = $1")
        .bind(storage)
        .execute(&mut *tx)
        .await
        .expect("delete storage object");
    tx.commit().await.expect("trash cleanup commit");
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end file round trip")]
async fn file_writes_round_trip_and_enqueue_the_delete_task() {
    let database = database();
    let now = Utc::now();
    let now_ms = now.timestamp_millis();
    let profile = Uuid::new_v4();
    let file_member = Uuid::new_v4();
    let team = Uuid::new_v4();
    let source = Uuid::new_v4();
    let dest = Uuid::new_v4();
    let file = Uuid::new_v4();
    let library = Uuid::new_v4();
    let consumer = Uuid::new_v4();
    let queue = format!("rust-live-{}:default", Uuid::new_v4());

    for (id, fullname) in [(profile, "owner"), (file_member, "member")] {
        sqlx::query(
            "INSERT INTO profile (id, email, password, fullname) \
             VALUES ($1, $2, '!', $3)",
        )
        .bind(id)
        .bind(format!("rust-live-{id}@example.invalid"))
        .bind(fullname)
        .execute(database.pool())
        .await
        .expect("insert profile");
    }
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-file')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query(
        "INSERT INTO team_profile_rel (team_id, profile_id, is_owner) VALUES ($1, $2, true)",
    )
    .bind(team)
    .bind(profile)
    .execute(database.pool())
    .await
    .expect("insert team relation");
    for (id, name) in [(source, "Source"), (dest, "Dest")] {
        sqlx::query(
            "INSERT INTO project (id, team_id, name, created_at, modified_at) \
             VALUES ($1, $2, $3, to_timestamp($4::bigint / 1000.0), \
                     to_timestamp($4::bigint / 1000.0))",
        )
        .bind(id)
        .bind(team)
        .bind(name)
        .bind(now_ms)
        .execute(database.pool())
        .await
        .expect("insert project");
    }
    for (id, project, name) in [
        (file, source, "Landing"),
        (library, source, "Library"),
        (consumer, source, "Consumer"),
    ] {
        sqlx::query("INSERT INTO file (id, project_id, name) VALUES ($1, $2, $3)")
            .bind(id)
            .bind(project)
            .bind(name)
            .execute(database.pool())
            .await
            .expect("insert file");
    }
    sqlx::query("INSERT INTO file_library_rel (file_id, library_file_id) VALUES ($1, $2)")
        .bind(consumer)
        .bind(library)
        .execute(database.pool())
        .await
        .expect("insert library link");
    sqlx::query(
        "INSERT INTO file_profile_rel (file_id, profile_id, can_edit) VALUES ($1, $2, true)",
    )
    .bind(file)
    .bind(file_member)
    .execute(database.pool())
    .await
    .expect("insert file relation");

    let store = PgFileStore::new(database.clone());

    let team_flags = store
        .file_permissions(profile, file)
        .await
        .expect("team permissions")
        .expect("team relation grants the file");
    assert!(team_flags.edits());
    let file_flags = store
        .file_permissions(file_member, file)
        .await
        .expect("file permissions")
        .expect("direct file relation");
    assert!(file_flags.edits());
    assert!(
        store
            .file_permissions(Uuid::new_v4(), file)
            .await
            .expect("foreign permissions")
            .is_none(),
        "a stranger has no file relation"
    );

    let rows = store
        .file_projects(&[file, library])
        .await
        .expect("file projects");
    assert_eq!(rows.len(), 2);

    let renamed = store
        .rename_file(file, "Renamed", now_ms + 1_000)
        .await
        .expect("rename")
        .expect("live row");
    assert_eq!(renamed.name, "Renamed");
    assert_eq!(renamed.modified_at_ms, now_ms + 1_000);

    store
        .move_files(&[file], dest, &[source], now_ms + 2_000)
        .await
        .expect("move");
    let project_id: Uuid = sqlx::query_scalar("SELECT project_id FROM file WHERE id = $1")
        .bind(file)
        .fetch_one(database.pool())
        .await
        .expect("project probe");
    assert_eq!(project_id, dest);
    let modified: Vec<i64> = sqlx::query_scalar(
        "SELECT (extract(epoch FROM modified_at) * 1000)::bigint \
           FROM project WHERE id = ANY($1) ORDER BY id",
    )
    .bind(vec![source, dest])
    .fetch_all(database.pool())
    .await
    .expect("modified probe");
    let dest_at = if dest < source {
        modified[0]
    } else {
        modified[1]
    };
    let source_at = if source < dest {
        modified[0]
    } else {
        modified[1]
    };
    assert_eq!(dest_at, now_ms + 2_000);
    assert_eq!(source_at, now_ms + 2_010);
    let rels: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_library_rel WHERE file_id = $1 AND library_file_id = $2",
    )
    .bind(consumer)
    .bind(library)
    .fetch_one(database.pool())
    .await
    .expect("relation probe");
    assert_eq!(rels, 1, "a same-team move keeps the library link");

    let consumer_counts = store
        .file_library_counts(consumer)
        .await
        .expect("consumer library counts");
    assert_eq!(consumer_counts.library_count, 1);
    assert_eq!(consumer_counts.referenced_by_count, 0);
    let library_counts = store
        .file_library_counts(library)
        .await
        .expect("library reference counts");
    assert_eq!(library_counts.library_count, 0);
    assert_eq!(library_counts.referenced_by_count, 1);

    assert!(store.file_info(file).await.expect("file info").is_some());

    let deleted_at_ms = now_ms + 7 * 24 * 3600 * 1000;
    store
        .delete_file(library, deleted_at_ms, now_ms, &queue)
        .await
        .expect("delete file")
        .expect("live row");
    let deleted: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM deleted_at) * 1000)::bigint FROM file WHERE id = $1",
    )
    .bind(library)
    .fetch_one(database.pool())
    .await
    .expect("deleted_at probe");
    assert_eq!(deleted, deleted_at_ms);
    let rels: i64 =
        sqlx::query_scalar("SELECT count(*) FROM file_library_rel WHERE library_file_id = $1")
            .bind(library)
            .fetch_one(database.pool())
            .await
            .expect("link cleanup probe");
    assert_eq!(rels, 0, "delete-file drops the library links");
    assert!(
        store
            .file_info(library)
            .await
            .expect("deleted info")
            .is_none(),
        "a soft-deleted file is not reported"
    );
    assert!(
        store
            .rename_file(library, "Gone", now_ms)
            .await
            .expect("rename deleted")
            .is_none(),
        "a soft-deleted file is not renamed"
    );
    assert!(
        store
            .delete_file(library, deleted_at_ms, now_ms, &queue)
            .await
            .expect("second delete")
            .is_none(),
        "a soft-deleted file is not deleted twice"
    );

    let task = sqlx::query("SELECT name, props::text AS props FROM task WHERE queue = $1")
        .bind(&queue)
        .fetch_one(database.pool())
        .await
        .expect("delete-object task");
    let task_name: String = task.try_get("name").expect("task name");
    let props: String = task.try_get("props").expect("task props");
    assert_eq!(task_name, "delete-object");
    let decoded = transit::decode(&props).expect("transit props");
    assert_eq!(
        decoded.get_kw("object").and_then(Value::as_keyword),
        Some("file")
    );
    assert_eq!(decoded.get_kw("id").and_then(Value::as_uuid), Some(library));
    assert_eq!(
        decoded.get_kw("deleted-at").and_then(Value::as_i64),
        Some(deleted_at_ms)
    );

    sqlx::query("DELETE FROM task WHERE queue = $1")
        .bind(&queue)
        .execute(database.pool())
        .await
        .expect("cleanup task");
    delete_file_rows(&database, team, &[profile, file_member]).await;
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end trash round trip")]
async fn trash_round_trip_lists_deletes_and_restores_files() {
    let database = database();
    let now = Utc::now();
    let now_ms = now.timestamp_millis();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project_a = Uuid::new_v4();
    let project_b = Uuid::new_v4();
    let file_a = Uuid::new_v4();
    let file_b = Uuid::new_v4();
    let storage = Uuid::new_v4();
    let media = Uuid::new_v4();
    let change = Uuid::new_v4();
    let data = Uuid::new_v4();
    let queue = format!("rust-live-{}:default", Uuid::new_v4());
    let deleted_at_ms = now_ms + 7 * 24 * 3600 * 1000;
    let request_at_ms = now_ms + 5_000;

    sqlx::query(
        "INSERT INTO profile (id, email, password, fullname) \
         VALUES ($1, $2, '!', 'rust-live-trash')",
    )
    .bind(profile)
    .bind(format!("rust-live-{profile}@example.invalid"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-trash')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query(
        "INSERT INTO team_profile_rel (team_id, profile_id, is_owner) VALUES ($1, $2, true)",
    )
    .bind(team)
    .bind(profile)
    .execute(database.pool())
    .await
    .expect("insert team relation");
    for (id, name, modified) in [(project_a, "A", now_ms), (project_b, "B", now_ms + 1_000)] {
        sqlx::query(
            "INSERT INTO project \
                (id, team_id, name, created_at, modified_at, deleted_at) \
             VALUES ($1, $2, $3, \
                     to_timestamp($4::bigint::double precision / 1000.0), \
                     to_timestamp($4::bigint::double precision / 1000.0), \
                     to_timestamp($5::bigint::double precision / 1000.0))",
        )
        .bind(id)
        .bind(team)
        .bind(name)
        .bind(modified)
        .bind(deleted_at_ms)
        .execute(database.pool())
        .await
        .expect("insert deleted project");
    }
    for (id, project, name, modified, deleted) in [
        (file_a, project_a, "A", now_ms + 2_000, Some(deleted_at_ms)),
        (file_b, project_b, "B", now_ms + 3_000, None),
    ] {
        sqlx::query(
            "INSERT INTO file \
                (id, project_id, name, revn, vern, modified_at, deleted_at, \
                 has_media_trimmed) \
             VALUES ($1, $2, $3, 4, 2, \
                     to_timestamp($4::bigint::double precision / 1000.0), \
                     to_timestamp($5::bigint::double precision / 1000.0), true)",
        )
        .bind(id)
        .bind(project)
        .bind(name)
        .bind(modified)
        .bind(deleted)
        .execute(database.pool())
        .await
        .expect("insert file");
    }
    sqlx::query("INSERT INTO storage_object (id, backend) VALUES ($1, 'fs')")
        .bind(storage)
        .execute(database.pool())
        .await
        .expect("insert storage object");
    sqlx::query(
        "INSERT INTO file_media_object \
            (id, file_id, deleted_at, name, width, height, mtype, is_local, media_id) \
         VALUES ($1, $2, now(), 'image', 10, 10, 'image/png', false, $3)",
    )
    .bind(media)
    .bind(file_a)
    .bind(storage)
    .execute(database.pool())
    .await
    .expect("insert media object");
    sqlx::query(
        "INSERT INTO file_change (id, file_id, revn, deleted_at) \
         VALUES ($1, $2, 4, now())",
    )
    .bind(change)
    .bind(file_a)
    .execute(database.pool())
    .await
    .expect("insert file change");
    sqlx::query(
        "INSERT INTO file_data (file_id, id, type, deleted_at) \
         VALUES ($1, $2, 'fragment', now())",
    )
    .bind(file_a)
    .bind(data)
    .execute(database.pool())
    .await
    .expect("insert file data");
    sqlx::query("INSERT INTO file_thumbnail (file_id, revn, deleted_at) VALUES ($1, 4, now())")
        .bind(file_a)
        .execute(database.pool())
        .await
        .expect("insert file thumbnail");
    sqlx::query(
        "INSERT INTO file_tagged_object_thumbnail \
            (file_id, tag, object_id, media_id, deleted_at) \
         VALUES ($1, 'frame', 'frame-1', $2, now())",
    )
    .bind(file_a)
    .bind(storage)
    .execute(database.pool())
    .await
    .expect("insert tagged thumbnail");

    let store = PgFileStore::new(database.clone());
    let rows = store
        .team_deleted_files(team, now_ms)
        .await
        .expect("deleted files");
    assert_eq!(rows.len(), 2);
    let row_a = rows.iter().find(|row| row.id == file_a).expect("file a");
    let row_b = rows.iter().find(|row| row.id == file_b).expect("file b");
    assert_eq!(row_a.team_id, team);
    assert_eq!(row_a.row_num, 1);
    assert_eq!(row_a.will_be_deleted_at_ms, Some(deleted_at_ms));
    assert_eq!(row_b.row_num, 1);
    assert_eq!(row_b.revn, 4);
    assert_eq!(row_b.vern, 2);

    assert_eq!(
        store
            .permanently_delete_team_files(team, &[file_a], request_at_ms, &queue)
            .await
            .expect("permanent delete"),
        vec![file_a]
    );
    let deleted: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM deleted_at) * 1000)::bigint \
           FROM file WHERE id = $1",
    )
    .bind(file_a)
    .fetch_one(database.pool())
    .await
    .expect("deleted_at probe");
    assert_eq!(deleted, request_at_ms);
    let task = sqlx::query("SELECT props::text AS props FROM task WHERE queue = $1")
        .bind(&queue)
        .fetch_one(database.pool())
        .await
        .expect("delete-object task");
    let props: String = task.try_get("props").expect("task props");
    let decoded = transit::decode(&props).expect("transit props");
    assert_eq!(
        decoded.get_kw("object").and_then(Value::as_keyword),
        Some("file")
    );
    assert_eq!(
        decoded.get_kw("deleted-at").and_then(Value::as_i64),
        Some(request_at_ms)
    );

    let mut restored = store
        .restore_deleted_team_files(team, &[file_a, file_b])
        .await
        .expect("restore");
    restored.sort_unstable();
    let mut expected = vec![file_a, file_b];
    expected.sort_unstable();
    assert_eq!(restored, expected);
    let files: Vec<(Uuid, Option<i64>, bool)> = sqlx::query_as(
        "SELECT id, \
                (extract(epoch FROM deleted_at) * 1000)::bigint, \
                has_media_trimmed \
           FROM file WHERE id = ANY($1) ORDER BY id",
    )
    .bind(vec![file_a, file_b])
    .fetch_all(database.pool())
    .await
    .expect("restored files");
    assert!(files
        .iter()
        .all(|(_, deleted, trimmed)| deleted.is_none() && !trimmed));
    let projects: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM project WHERE id = ANY($1) AND deleted_at IS NULL",
    )
    .bind(vec![project_a, project_b])
    .fetch_one(database.pool())
    .await
    .expect("restored projects");
    assert_eq!(projects, 2);
    for (table, sql) in [
        (
            "file_media_object",
            "SELECT count(*) FROM file_media_object \
              WHERE file_id = $1 AND deleted_at IS NOT NULL",
        ),
        (
            "file_change",
            "SELECT count(*) FROM file_change \
              WHERE file_id = $1 AND deleted_at IS NOT NULL",
        ),
        (
            "file_data",
            "SELECT count(*) FROM file_data \
              WHERE file_id = $1 AND deleted_at IS NOT NULL",
        ),
        (
            "file_thumbnail",
            "SELECT count(*) FROM file_thumbnail \
              WHERE file_id = $1 AND deleted_at IS NOT NULL",
        ),
        (
            "file_tagged_object_thumbnail",
            "SELECT count(*) FROM file_tagged_object_thumbnail \
              WHERE file_id = $1 AND deleted_at IS NOT NULL",
        ),
    ] {
        let pending: i64 = sqlx::query_scalar(sql)
            .bind(file_a)
            .fetch_one(database.pool())
            .await
            .unwrap_or_else(|error| panic!("{table} probe: {error}"));
        assert_eq!(pending, 0, "{table} deletion mark remains");
    }

    sqlx::query("DELETE FROM task WHERE queue = $1")
        .bind(&queue)
        .execute(database.pool())
        .await
        .expect("cleanup task");
    delete_trash_rows(&database, team, storage).await;
    delete_file_rows(&database, team, &[profile]).await;
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end bundle read")]
async fn file_bundle_and_fragment_select_the_stored_backend() {
    let database = database();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let db_file = Uuid::new_v4();
    let legacy_file = Uuid::new_v4();
    let storage_file = Uuid::new_v4();
    let storage_ref = Uuid::new_v4();
    let fragment = Uuid::new_v4();
    let storage_fragment = Uuid::new_v4();
    let storage_fragment_ref = Uuid::new_v4();
    let now_ms = Utc::now().timestamp_millis();
    let db_blob = vec![0u8, 5, 0, 0, 0, 0, 1];
    let legacy_blob = vec![0u8, 5, 0, 0, 0, 0, 2];
    let fragment_blob = vec![0u8, 5, 0, 0, 0, 0, 3];

    sqlx::query(
        "INSERT INTO profile (id, email, password, fullname) \
         VALUES ($1, $2, '!', 'bundle-owner')",
    )
    .bind(profile)
    .bind(format!("rust-live-{profile}@example.invalid"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-bundle')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query(
        "INSERT INTO project (id, team_id, name, created_at, modified_at) \
         VALUES ($1, $2, 'Bundle', to_timestamp($3::bigint / 1000.0), \
                 to_timestamp($3::bigint / 1000.0))",
    )
    .bind(project)
    .bind(team)
    .bind(now_ms)
    .execute(database.pool())
    .await
    .expect("insert project");
    sqlx::query(
        "INSERT INTO file (id, project_id, name, features, data, comment_thread_seqn) \
         VALUES ($1, $2, 'Database', ARRAY['components/v2'], $3, 4)",
    )
    .bind(db_file)
    .bind(project)
    .bind(legacy_blob.clone())
    .execute(database.pool())
    .await
    .expect("insert db file");
    sqlx::query(
        "INSERT INTO file_data (file_id, id, backend, type, data) \
         VALUES ($1, $1, 'db', 'main', $2)",
    )
    .bind(db_file)
    .bind(db_blob.clone())
    .execute(database.pool())
    .await
    .expect("insert main blob");
    sqlx::query(
        "INSERT INTO file (id, project_id, name, data) \
         VALUES ($1, $2, 'Legacy', $3)",
    )
    .bind(legacy_file)
    .bind(project)
    .bind(legacy_blob.clone())
    .execute(database.pool())
    .await
    .expect("insert legacy file");
    sqlx::query(
        "INSERT INTO file (id, project_id, name) \
         VALUES ($1, $2, 'Storage')",
    )
    .bind(storage_file)
    .bind(project)
    .execute(database.pool())
    .await
    .expect("insert storage file");
    sqlx::query(
        "INSERT INTO file_data (file_id, id, backend, type, metadata) \
         VALUES ($1, $1, 'storage', 'main', $2::jsonb)",
    )
    .bind(storage_file)
    .bind(format!(r#"{{"storage-ref-id":"{storage_ref}"}}"#))
    .execute(database.pool())
    .await
    .expect("insert storage main row");
    sqlx::query(
        "INSERT INTO file_data (file_id, id, backend, type, data) \
         VALUES ($1, $2, 'db', 'fragment', $3)",
    )
    .bind(db_file)
    .bind(fragment)
    .bind(fragment_blob.clone())
    .execute(database.pool())
    .await
    .expect("insert fragment");
    sqlx::query(
        "INSERT INTO file_data (file_id, id, backend, type, metadata) \
         VALUES ($1, $2, 'storage', 'fragment', $3::jsonb)",
    )
    .bind(db_file)
    .bind(storage_fragment)
    .bind(format!(r#"{{"storage-ref-id":"{storage_fragment_ref}"}}"#))
    .execute(database.pool())
    .await
    .expect("insert storage fragment");

    let store = PgFileStore::new(database.clone());
    let version = store
        .file_etag(db_file)
        .await
        .expect("file etag")
        .expect("file etag row");
    assert_eq!(version.modified_at_ms, now_ms);
    assert_eq!(version.revn, 0);
    assert_eq!(version.vern, 0);
    let bundle = store
        .file_bundle(db_file)
        .await
        .expect("db bundle")
        .expect("db row");
    assert_eq!(bundle.backend, rpc::commands::files::FileDataBackend::Db);
    assert_eq!(bundle.data.as_deref(), Some(db_blob.as_slice()));
    assert_eq!(bundle.features, vec!["components/v2".to_owned()]);
    assert_eq!(bundle.comment_thread_seqn, 4);

    let legacy = store
        .file_bundle(legacy_file)
        .await
        .expect("legacy bundle")
        .expect("legacy row");
    assert_eq!(
        legacy.backend,
        rpc::commands::files::FileDataBackend::LegacyDb
    );
    assert_eq!(legacy.data.as_deref(), Some(legacy_blob.as_slice()));
    assert!(legacy.features.is_empty());

    let storage = store
        .file_bundle(storage_file)
        .await
        .expect("storage bundle")
        .expect("storage row");
    assert_eq!(
        storage.backend,
        rpc::commands::files::FileDataBackend::Storage
    );
    assert!(storage.data.is_none());
    assert_eq!(
        storage.storage_ref_id.as_deref(),
        Some(storage_ref.to_string().as_str())
    );

    let row = store
        .file_fragment(db_file, fragment)
        .await
        .expect("fragment")
        .expect("fragment row");
    assert_eq!(row.data.as_deref(), Some(fragment_blob.as_slice()));
    let storage_row = store
        .file_fragment(db_file, storage_fragment)
        .await
        .expect("storage fragment")
        .expect("storage fragment row");
    assert!(storage_row.data.is_none());
    assert_eq!(
        storage_row.storage_ref_id.as_deref(),
        Some(storage_fragment_ref.to_string().as_str())
    );
    assert!(store
        .file_fragment(db_file, Uuid::new_v4())
        .await
        .expect("missing fragment")
        .is_none());
    assert!(store
        .file_bundle(Uuid::new_v4())
        .await
        .expect("missing bundle")
        .is_none());

    sqlx::query("DELETE FROM file_data WHERE file_id = ANY($1)")
        .bind(vec![db_file, legacy_file, storage_file])
        .execute(database.pool())
        .await
        .expect("delete file data");
    sqlx::query("DELETE FROM file WHERE id = ANY($1)")
        .bind(vec![db_file, legacy_file, storage_file])
        .execute(database.pool())
        .await
        .expect("delete files");
    sqlx::query("DELETE FROM project WHERE id = $1")
        .bind(project)
        .execute(database.pool())
        .await
        .expect("delete project");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("delete team");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile)
        .execute(database.pool())
        .await
        .expect("delete profile");
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn duplicated_files_follow_the_storage_backend() {
    let database = database();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let file = Uuid::new_v4();
    let object_id = Uuid::new_v4();
    let now_ms = 1_700_000_000_000_i64;

    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-copy')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query("INSERT INTO project (id, team_id, name) VALUES ($1, $2, 'copy')")
        .bind(project)
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert project");

    let calls = Arc::new(Mutex::new(Vec::new()));
    let store = PgFileStore::new(database.clone()).with_file_data(
        Arc::new(NoBlobs),
        Arc::new(RecordingWriter {
            object_id,
            calls: Arc::clone(&calls),
        }),
        FileDataBackend::Storage,
    );
    let data = fdata::encode(&Value::map([]), &fdata::Limits::default()).expect("blob");
    store
        .duplicate_file(FileCopy {
            id: file,
            source_id: Uuid::new_v4(),
            project_id: project,
            name: "Copy".to_owned(),
            revn: 0,
            vern: 0,
            version: Some(i32::try_from(FILE_VERSION).expect("version")),
            migrations: vec!["0030-remove-stroke-per-side-attr".to_owned()],
            is_shared: false,
            features: Vec::new(),
            has_media_trimmed: false,
            comment_thread_seqn: 0,
            metadata: r#"{"generated-by":"rust"}"#.to_owned(),
            data,
            fragments: Vec::new(),
            media: Vec::new(),
            libraries: Vec::new(),
            profile_id: None,
            now_ms,
        })
        .await
        .expect("duplicate file");

    let row = sqlx::query(
        "SELECT backend, metadata->>'storage-ref-id' AS storage_ref_id, \
                metadata->>'generated-by' AS generated_by, data, \
                (SELECT count(*) FROM file_migration WHERE file_id = $1) AS migrations \
           FROM file_data WHERE file_id = $1 AND id = $1",
    )
    .bind(file)
    .fetch_one(database.pool())
    .await
    .expect("file data row");
    assert_eq!(row.get::<String, _>("backend"), "storage");
    assert_eq!(
        row.get::<Option<String>, _>("storage_ref_id").as_deref(),
        Some(object_id.to_string().as_str())
    );
    assert_eq!(
        row.get::<Option<String>, _>("generated_by").as_deref(),
        Some("rust")
    );
    assert!(row.get::<Option<Vec<u8>>, _>("data").is_none());
    assert_eq!(row.get::<i64, _>("migrations"), 1);
    assert_eq!(calls.lock().expect("calls").as_slice(), &[file]);

    sqlx::query("DELETE FROM file_migration WHERE file_id = $1")
        .bind(file)
        .execute(database.pool())
        .await
        .expect("delete migrations");
    sqlx::query("DELETE FROM file_data WHERE file_id = $1")
        .bind(file)
        .execute(database.pool())
        .await
        .expect("delete file data");
    sqlx::query("DELETE FROM file WHERE id = $1")
        .bind(file)
        .execute(database.pool())
        .await
        .expect("delete file");
    sqlx::query("DELETE FROM project WHERE id = $1")
        .bind(project)
        .execute(database.pool())
        .await
        .expect("delete project");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("delete team");
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end thumbnail upsert")]
async fn file_thumbnail_upsert_replaces_media_and_follows_the_file() {
    let database = database();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let file = Uuid::new_v4();
    let first_media = Uuid::new_v4();
    let second_media = Uuid::new_v4();
    let now_ms = 1_700_000_000_000_i64;

    sqlx::query(
        "INSERT INTO profile (id, email, password, fullname) \
         VALUES ($1, $2, '!', 'rust-live-thumbnail')",
    )
    .bind(profile)
    .bind(format!("rust-live-{profile}@example.invalid"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-thumbnail')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query("INSERT INTO project (id, team_id, name) VALUES ($1, $2, 'thumbnails')")
        .bind(project)
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert project");
    sqlx::query(
        "INSERT INTO file (id, project_id, name, revn, vern) VALUES ($1, $2, 'grid', 1, 1)",
    )
    .bind(file)
    .bind(project)
    .execute(database.pool())
    .await
    .expect("insert file");
    for media in [first_media, second_media] {
        sqlx::query("INSERT INTO storage_object (id, backend) VALUES ($1, 'fs')")
            .bind(media)
            .execute(database.pool())
            .await
            .expect("insert storage object");
    }

    let store = PgFileStore::new(database.clone());
    let props = Value::map([(Value::kw("grid"), Value::Bool(true))]);
    assert!(store
        .upsert_file_thumbnail(file, 3, first_media, &props, now_ms)
        .await
        .expect("insert thumbnail")
        .is_some());
    let row = sqlx::query(
        "SELECT media_id, props::text AS props, deleted_at IS NOT NULL AS has_deleted, \
                (extract(epoch FROM updated_at) * 1000)::bigint AS updated_at_ms \
           FROM file_thumbnail WHERE file_id = $1 AND revn = 3",
    )
    .bind(file)
    .fetch_one(database.pool())
    .await
    .expect("read thumbnail");
    assert_eq!(
        row.try_get::<Option<Uuid>, _>("media_id")
            .expect("media id"),
        Some(first_media)
    );
    assert_eq!(
        row.try_get::<Option<String>, _>("props")
            .expect("props")
            .map(|text| transit::decode(&text).expect("props transit")),
        Some(props.clone())
    );
    assert!(!row.try_get::<bool, _>("has_deleted").expect("deleted at"));
    assert_eq!(
        row.try_get::<i64, _>("updated_at_ms").expect("updated at"),
        now_ms
    );

    assert!(store
        .upsert_file_thumbnail(file, 3, second_media, &props, now_ms + 1_000)
        .await
        .expect("replace thumbnail")
        .is_some());
    let replaced: Option<Uuid> =
        sqlx::query_scalar("SELECT media_id FROM file_thumbnail WHERE file_id = $1 AND revn = 3")
            .bind(file)
            .fetch_one(database.pool())
            .await
            .expect("replaced media");
    assert_eq!(replaced, Some(second_media));
    let first_touched: bool =
        sqlx::query_scalar("SELECT touched_at IS NOT NULL FROM storage_object WHERE id = $1")
            .bind(first_media)
            .fetch_one(database.pool())
            .await
            .expect("first touched");
    assert!(first_touched, "the replaced media object must be touched");

    sqlx::query(
        "UPDATE file SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
          WHERE id = $1",
    )
    .bind(file)
    .bind(now_ms + 2_000)
    .execute(database.pool())
    .await
    .expect("soft-delete file");
    assert!(store
        .upsert_file_thumbnail(file, 4, second_media, &props, now_ms + 3_000)
        .await
        .expect("deleted file thumbnail")
        .is_some());
    let deleted: bool = sqlx::query_scalar(
        "SELECT deleted_at IS NOT NULL FROM file_thumbnail WHERE file_id = $1 AND revn = 4",
    )
    .bind(file)
    .fetch_one(database.pool())
    .await
    .expect("deleted thumbnail");
    assert!(deleted, "the thumbnail follows the file tombstone");
    assert!(store
        .upsert_file_thumbnail(Uuid::new_v4(), 1, second_media, &props, now_ms)
        .await
        .expect("missing file")
        .is_none());

    let mut tx = database.begin().await.expect("cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection = 'off'")
        .execute(&mut *tx)
        .await
        .expect("lift deletion protection");
    sqlx::query("DELETE FROM file_thumbnail WHERE file_id = $1")
        .bind(file)
        .execute(&mut *tx)
        .await
        .expect("cleanup thumbnails");
    sqlx::query("DELETE FROM file WHERE id = $1")
        .bind(file)
        .execute(&mut *tx)
        .await
        .expect("cleanup file");
    sqlx::query("DELETE FROM project WHERE id = $1")
        .bind(project)
        .execute(&mut *tx)
        .await
        .expect("cleanup project");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team)
        .execute(&mut *tx)
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile)
        .execute(&mut *tx)
        .await
        .expect("cleanup profile");
    sqlx::query("DELETE FROM storage_object WHERE id = ANY($1)")
        .bind(vec![first_media, second_media])
        .execute(&mut *tx)
        .await
        .expect("cleanup storage objects");
    tx.commit().await.expect("cleanup commit");
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end object thumbnail")]
async fn object_thumbnail_upsert_replaces_media_and_keeps_tags_apart() {
    let database = database();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let file = Uuid::new_v4();
    let first_media = Uuid::new_v4();
    let second_media = Uuid::new_v4();
    let object_id = format!("{file}/page/{}/frame", Uuid::new_v4());
    let now_ms = 1_700_000_000_000_i64;

    sqlx::query(
        "INSERT INTO profile (id, email, password, fullname) \
         VALUES ($1, $2, '!', 'rust-live-object-thumbnail')",
    )
    .bind(profile)
    .bind(format!("rust-live-{profile}@example.invalid"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-object-thumbnail')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query("INSERT INTO project (id, team_id, name) VALUES ($1, $2, 'thumbnails')")
        .bind(project)
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert project");
    sqlx::query(
        "INSERT INTO file (id, project_id, name, revn, vern, deleted_at) \
         VALUES ($1, $2, 'grid', 1, 1, now())",
    )
    .bind(file)
    .bind(project)
    .execute(database.pool())
    .await
    .expect("insert deleted file");
    for media in [first_media, second_media] {
        sqlx::query("INSERT INTO storage_object (id, backend) VALUES ($1, 'fs')")
            .bind(media)
            .execute(database.pool())
            .await
            .expect("insert storage object");
    }

    let store = PgFileStore::new(database.clone());
    let first = store
        .upsert_object_thumbnail(file, &object_id, "frame", first_media, now_ms)
        .await
        .expect("insert object thumbnail")
        .expect("file exists");
    assert_eq!(first.media_id, first_media);
    assert!(first.created_at_ms > 0);
    assert!(first.updated_at_ms.is_none());
    assert!(first.deleted_at_ms.is_some());

    let second = store
        .upsert_object_thumbnail(file, &object_id, "frame", second_media, now_ms + 1_000)
        .await
        .expect("replace object thumbnail")
        .expect("file exists");
    assert_eq!(second.media_id, second_media);
    assert_eq!(second.created_at_ms, first.created_at_ms);
    assert_eq!(second.updated_at_ms, Some(now_ms + 1_000));
    let first_touched: bool =
        sqlx::query_scalar("SELECT touched_at IS NOT NULL FROM storage_object WHERE id = $1")
            .bind(first_media)
            .fetch_one(database.pool())
            .await
            .expect("first touched");
    assert!(first_touched, "the replaced media object must be touched");

    let component = store
        .upsert_object_thumbnail(file, &object_id, "component", second_media, now_ms + 2_000)
        .await
        .expect("second tag")
        .expect("file exists");
    assert_eq!(component.tag, "component");
    assert_ne!(component.created_at_ms, first.created_at_ms);
    assert!(store
        .upsert_object_thumbnail(Uuid::new_v4(), &object_id, "frame", second_media, now_ms)
        .await
        .expect("missing file")
        .is_none());

    let mut tx = database.begin().await.expect("cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection = 'off'")
        .execute(&mut *tx)
        .await
        .expect("lift deletion protection");
    sqlx::query("DELETE FROM file_tagged_object_thumbnail WHERE file_id = $1")
        .bind(file)
        .execute(&mut *tx)
        .await
        .expect("cleanup thumbnails");
    sqlx::query("DELETE FROM file WHERE id = $1")
        .bind(file)
        .execute(&mut *tx)
        .await
        .expect("cleanup file");
    sqlx::query("DELETE FROM project WHERE id = $1")
        .bind(project)
        .execute(&mut *tx)
        .await
        .expect("cleanup project");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team)
        .execute(&mut *tx)
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile)
        .execute(&mut *tx)
        .await
        .expect("cleanup profile");
    sqlx::query("DELETE FROM storage_object WHERE id = ANY($1)")
        .bind(vec![first_media, second_media])
        .execute(&mut *tx)
        .await
        .expect("cleanup storage objects");
    tx.commit().await.expect("cleanup commit");
    database.close().await;
}

struct CloneMediaFixture {
    profile: Uuid,
    team: Uuid,
    project: Uuid,
    source_file: Uuid,
    target_file: Uuid,
    source_id: Uuid,
    storage: Uuid,
}

async fn seed_clone_media_fixture(database: &db::Database) -> CloneMediaFixture {
    let fixture = CloneMediaFixture {
        profile: Uuid::new_v4(),
        team: Uuid::new_v4(),
        project: Uuid::new_v4(),
        source_file: Uuid::new_v4(),
        target_file: Uuid::new_v4(),
        source_id: Uuid::new_v4(),
        storage: Uuid::new_v4(),
    };
    sqlx::query(
        "INSERT INTO profile (id, email, password, fullname) \
         VALUES ($1, $2, '!', 'rust-live-clone-media')",
    )
    .bind(fixture.profile)
    .bind(format!("rust-live-{}@example.invalid", fixture.profile))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-clone-media')")
        .bind(fixture.team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query("INSERT INTO project (id, team_id, name) VALUES ($1, $2, 'clone')")
        .bind(fixture.project)
        .bind(fixture.team)
        .execute(database.pool())
        .await
        .expect("insert project");
    for id in [fixture.source_file, fixture.target_file] {
        sqlx::query(
            "INSERT INTO file (id, project_id, name, revn, vern) VALUES ($1, $2, 'media', 1, 1)",
        )
        .bind(id)
        .bind(fixture.project)
        .execute(database.pool())
        .await
        .expect("insert file");
    }
    sqlx::query("INSERT INTO storage_object (id, backend) VALUES ($1, 'fs')")
        .bind(fixture.storage)
        .execute(database.pool())
        .await
        .expect("insert storage object");
    sqlx::query(
        "INSERT INTO file_media_object \
            (id, file_id, name, width, height, mtype, is_local, media_id) \
         VALUES ($1, $2, 'logo', 640, 480, 'image/png', false, $3)",
    )
    .bind(fixture.source_id)
    .bind(fixture.source_file)
    .bind(fixture.storage)
    .execute(database.pool())
    .await
    .expect("insert media object");
    fixture
}

async fn cleanup_clone_media_fixture(database: &db::Database, fixture: &CloneMediaFixture) {
    let mut tx = database.begin().await.expect("cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection = 'off'")
        .execute(&mut *tx)
        .await
        .expect("lift deletion protection");
    sqlx::query("DELETE FROM file_media_object WHERE file_id = ANY($1)")
        .bind(vec![fixture.source_file, fixture.target_file])
        .execute(&mut *tx)
        .await
        .expect("cleanup media objects");
    sqlx::query("DELETE FROM file WHERE id = ANY($1)")
        .bind(vec![fixture.source_file, fixture.target_file])
        .execute(&mut *tx)
        .await
        .expect("cleanup files");
    sqlx::query("DELETE FROM project WHERE id = $1")
        .bind(fixture.project)
        .execute(&mut *tx)
        .await
        .expect("cleanup project");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(fixture.team)
        .execute(&mut *tx)
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(fixture.profile)
        .execute(&mut *tx)
        .await
        .expect("cleanup profile");
    sqlx::query("DELETE FROM storage_object WHERE id = $1")
        .bind(fixture.storage)
        .execute(&mut *tx)
        .await
        .expect("cleanup storage object");
    tx.commit().await.expect("cleanup commit");
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn clone_file_media_object_copies_the_source_row() {
    let database = database();
    let fixture = seed_clone_media_fixture(&database).await;
    let store = PgFileStore::new(database.clone());
    let source = store
        .file_media_object(fixture.source_id)
        .await
        .expect("source media object")
        .expect("source row");
    assert_eq!(source.file_id, fixture.source_file);
    assert_eq!(source.media_id, fixture.storage);
    let clone = store
        .clone_file_media_object(&source, fixture.target_file, true)
        .await
        .expect("clone media object");
    assert_ne!(clone.id, source.id);
    assert_eq!(clone.file_id, fixture.target_file);
    assert_eq!(clone.name, "logo");
    assert_eq!(clone.width, 640);
    assert_eq!(clone.height, 480);
    assert_eq!(clone.mtype, "image/png");
    assert!(clone.is_local);
    assert_eq!(clone.media_id, fixture.storage);
    assert!(clone.created_at_ms > 0);
    assert!(store
        .file_media_object(Uuid::new_v4())
        .await
        .expect("missing media object")
        .is_none());
    sqlx::query("UPDATE file_media_object SET deleted_at = clock_timestamp() WHERE id = $1")
        .bind(fixture.source_id)
        .execute(database.pool())
        .await
        .expect("soft delete media object");
    assert!(store
        .file_media_object(fixture.source_id)
        .await
        .expect("deleted media object")
        .is_none());

    cleanup_clone_media_fixture(&database, &fixture).await;
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn upload_media_insert_touches_file_metadata_and_rejects_deleted_files() {
    let database = database();
    let fixture = seed_clone_media_fixture(&database).await;
    let store = PgFileStore::new(database.clone());
    let now_ms = Utc::now().timestamp_millis();

    sqlx::query(
        "UPDATE file \
            SET has_media_trimmed = true, modified_at = '2000-01-01T00:00:00Z' \
          WHERE id = $1",
    )
    .bind(fixture.target_file)
    .execute(database.pool())
    .await
    .expect("seed file metadata");

    let row = store
        .insert_file_media_object(
            fixture.target_file,
            true,
            "upload.png",
            fixture.storage,
            None,
            320,
            240,
            "image/png",
            now_ms,
        )
        .await
        .expect("insert media object")
        .expect("row");
    assert_eq!(row.file_id, fixture.target_file);
    assert_eq!(row.name, "upload.png");
    assert_eq!((row.width, row.height), (320, 240));
    assert_eq!(row.mtype, "image/png");
    assert!(row.is_local);
    assert_eq!(row.media_id, fixture.storage);
    assert!(row.thumbnail_id.is_none());
    assert!(row.created_at_ms > 0);
    assert!(row.deleted_at_ms.is_none());

    let (modified_ms, trimmed): (i64, bool) = sqlx::query_as(
        "SELECT (extract(epoch FROM modified_at) * 1000)::bigint, has_media_trimmed \
           FROM file WHERE id = $1",
    )
    .bind(fixture.target_file)
    .fetch_one(database.pool())
    .await
    .expect("file metadata");
    assert_eq!(modified_ms, now_ms);
    assert!(!trimmed);

    assert!(store
        .file_media_object(row.id)
        .await
        .expect("stored media object")
        .is_some());

    sqlx::query("UPDATE file SET deleted_at = clock_timestamp() WHERE id = $1")
        .bind(fixture.target_file)
        .execute(database.pool())
        .await
        .expect("soft delete file");
    assert!(store
        .insert_file_media_object(
            fixture.target_file,
            false,
            "upload.png",
            fixture.storage,
            None,
            32,
            24,
            "image/png",
            now_ms,
        )
        .await
        .expect("deleted file")
        .is_none());

    cleanup_clone_media_fixture(&database, &fixture).await;
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn upload_session_reserves_links_and_guards_every_slot() {
    let database = database();
    let fixture = seed_clone_media_fixture(&database).await;
    let store = PgFileStore::new(database.clone());
    let session = Uuid::new_v4();

    store
        .create_upload_session(session, fixture.profile, 2)
        .await
        .expect("insert session");
    assert_eq!(
        store
            .reserve_upload_chunk(session, fixture.profile, 0, 10, 1024)
            .await
            .expect("reserve"),
        ChunkReservation::Reserved {
            total_chunks: 2,
            index: 0
        }
    );
    assert!(store
        .link_upload_chunk(session, 0, fixture.storage)
        .await
        .expect("link"));

    assert_eq!(
        store
            .reserve_upload_chunk(session, fixture.profile, 0, 10, 1024)
            .await
            .expect("duplicate"),
        ChunkReservation::AlreadyExists
    );
    assert_eq!(
        store
            .reserve_upload_chunk(session, fixture.profile, 2, 10, 1024)
            .await
            .expect("out of range"),
        ChunkReservation::IndexOutOfRange { total_chunks: 2 }
    );
    assert_eq!(
        store
            .reserve_upload_chunk(session, fixture.profile, 1, 4096, 1024)
            .await
            .expect("too large"),
        ChunkReservation::TooLarge
    );
    assert_eq!(
        store
            .reserve_upload_chunk(session, Uuid::new_v4(), 1, 10, 1024)
            .await
            .expect("other profile"),
        ChunkReservation::SessionNotFound
    );

    sqlx::query("UPDATE upload_session SET deleted_at = now() WHERE id = $1")
        .bind(session)
        .execute(database.pool())
        .await
        .expect("consume session");
    assert_eq!(
        store
            .reserve_upload_chunk(session, fixture.profile, 1, 10, 1024)
            .await
            .expect("consumed"),
        ChunkReservation::Consumed
    );

    sqlx::query("DELETE FROM upload_session_chunk WHERE session_id = $1")
        .bind(session)
        .execute(database.pool())
        .await
        .expect("cleanup chunks");
    sqlx::query("DELETE FROM upload_session WHERE id = $1")
        .bind(session)
        .execute(database.pool())
        .await
        .expect("cleanup session");

    cleanup_clone_media_fixture(&database, &fixture).await;
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one session lifecycle")]
async fn upload_session_chunks_are_ordered_valid_and_owned() {
    let database = database();
    let fixture = seed_clone_media_fixture(&database).await;
    let store = PgFileStore::new(database.clone());
    let session = Uuid::new_v4();

    store
        .create_upload_session(session, fixture.profile, 2)
        .await
        .expect("insert session");
    sqlx::query("UPDATE storage_object SET size = 123 WHERE id = $1")
        .bind(fixture.storage)
        .execute(database.pool())
        .await
        .expect("set chunk size");
    for index in [1, 0] {
        sqlx::query(
            "INSERT INTO upload_session_chunk (session_id, object_id, chunk_index) \
             VALUES ($1, $2, $3)",
        )
        .bind(session)
        .bind(fixture.storage)
        .bind(index)
        .execute(database.pool())
        .await
        .expect("insert chunk");
    }

    assert_eq!(
        store
            .upload_session_chunks(session, fixture.profile)
            .await
            .expect("ready chunks"),
        UploadSessionChunks::Ready {
            total_chunks: 2,
            chunks: vec![(fixture.storage, 123), (fixture.storage, 123)],
        }
    );
    assert_eq!(
        store
            .upload_session_chunks(session, Uuid::new_v4())
            .await
            .expect("other profile"),
        UploadSessionChunks::NotFound
    );

    sqlx::query("UPDATE storage_object SET status = 'pending' WHERE id = $1")
        .bind(fixture.storage)
        .execute(database.pool())
        .await
        .expect("pending object");
    assert_eq!(
        store
            .upload_session_chunks(session, fixture.profile)
            .await
            .expect("pending chunks"),
        UploadSessionChunks::MissingChunks {
            expected: 2,
            found: 0,
        }
    );
    sqlx::query("UPDATE storage_object SET status = 'valid' WHERE id = $1")
        .bind(fixture.storage)
        .execute(database.pool())
        .await
        .expect("valid object");

    sqlx::query("DELETE FROM upload_session_chunk WHERE session_id = $1 AND chunk_index = 1")
        .bind(session)
        .execute(database.pool())
        .await
        .expect("drop chunk");
    assert_eq!(
        store
            .upload_session_chunks(session, fixture.profile)
            .await
            .expect("missing chunk"),
        UploadSessionChunks::MissingChunks {
            expected: 2,
            found: 1,
        }
    );

    sqlx::query("UPDATE upload_session SET deleted_at = now() WHERE id = $1")
        .bind(session)
        .execute(database.pool())
        .await
        .expect("consume session");
    assert_eq!(
        store
            .upload_session_chunks(session, fixture.profile)
            .await
            .expect("consumed"),
        UploadSessionChunks::Consumed
    );

    sqlx::query("DELETE FROM upload_session_chunk WHERE session_id = $1")
        .bind(session)
        .execute(database.pool())
        .await
        .expect("cleanup chunks");
    sqlx::query("DELETE FROM upload_session WHERE id = $1")
        .bind(session)
        .execute(database.pool())
        .await
        .expect("cleanup session");
    cleanup_clone_media_fixture(&database, &fixture).await;
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn inserting_from_a_session_consumes_it_once() {
    let database = database();
    let fixture = seed_clone_media_fixture(&database).await;
    let store = PgFileStore::new(database.clone());
    let session = Uuid::new_v4();
    let now_ms = Utc::now().timestamp_millis();

    store
        .create_upload_session(session, fixture.profile, 1)
        .await
        .expect("insert session");
    assert!(store
        .insert_file_media_object_from_session(
            session,
            Uuid::new_v4(),
            fixture.target_file,
            false,
            "chunked.png",
            fixture.storage,
            None,
            20,
            10,
            "image/png",
            now_ms,
        )
        .await
        .expect("wrong profile")
        .is_none());

    let row = store
        .insert_file_media_object_from_session(
            session,
            fixture.profile,
            fixture.target_file,
            false,
            "chunked.png",
            fixture.storage,
            None,
            20,
            10,
            "image/png",
            now_ms,
        )
        .await
        .expect("insert media")
        .expect("media row");
    assert_eq!(row.file_id, fixture.target_file);
    assert_eq!(row.name, "chunked.png");
    assert!(store
        .file_media_object(row.id)
        .await
        .expect("stored media")
        .is_some());
    assert!(store
        .insert_file_media_object_from_session(
            session,
            fixture.profile,
            fixture.target_file,
            false,
            "chunked.png",
            fixture.storage,
            None,
            20,
            10,
            "image/png",
            now_ms,
        )
        .await
        .expect("second insert")
        .is_none());
    let consumed: bool =
        sqlx::query_scalar("SELECT deleted_at IS NOT NULL FROM upload_session WHERE id = $1")
            .bind(session)
            .fetch_one(database.pool())
            .await
            .expect("session state");
    assert!(consumed);

    sqlx::query("DELETE FROM upload_session WHERE id = $1")
        .bind(session)
        .execute(database.pool())
        .await
        .expect("cleanup session");
    cleanup_clone_media_fixture(&database, &fixture).await;
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn object_thumbnail_lookup_honours_the_object_id_filter() {
    let database = database();
    let store = PgFileStore::new(database.clone());
    let file = Uuid::new_v4();
    let page = Uuid::new_v4();
    let frame = Uuid::new_v4();
    let object_id = format!("{file}/{page}/{frame}/frame");

    let thumbnails = store
        .file_object_thumbnails(file, std::slice::from_ref(&object_id))
        .await
        .expect("object thumbnails");
    assert!(
        thumbnails.is_empty(),
        "a random file has no stored frame thumbnail"
    );
    assert!(!thumbnails.contains_key(&object_id));
    assert!(store
        .file_object_thumbnails(file, &[])
        .await
        .expect("empty object id list")
        .is_empty());
    assert!(store
        .file_object_thumbnails_by_tag(file, None)
        .await
        .expect("every object thumbnail")
        .is_empty());
    assert!(store
        .file_object_thumbnails_by_tag(file, Some("frame"))
        .await
        .expect("tagged object thumbnails")
        .is_empty());
    assert!(store
        .delete_object_thumbnail(file, &object_id)
        .await
        .expect("missing object thumbnail")
        .is_none());
    assert!(store
        .delete_object_thumbnails(std::slice::from_ref(&object_id))
        .await
        .expect("missing object thumbnails")
        .is_empty());
    database.close().await;
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end viewer read")]
async fn viewer_permissions_members_and_library_rows() {
    let database = database();
    let owner = Uuid::new_v4();
    let member = Uuid::new_v4();
    let stranger = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let file = Uuid::new_v4();
    let library = Uuid::new_v4();
    let nested_library = Uuid::new_v4();
    let share_a = Uuid::new_v4();
    let share_b = Uuid::new_v4();
    let page_a = Uuid::new_v4();
    let font_id = Uuid::new_v4();
    let font_variant = Uuid::new_v4();
    let now_ms = Utc::now().timestamp_millis();
    let blob = vec![0u8, 5, 0, 0, 0, 0, 1];

    for (id, fullname) in [(owner, "owner"), (member, "member"), (stranger, "stranger")] {
        sqlx::query(
            "INSERT INTO profile (id, email, password, fullname) \
             VALUES ($1, $2, '!', $3)",
        )
        .bind(id)
        .bind(format!("rust-live-{id}@example.invalid"))
        .bind(fullname)
        .execute(database.pool())
        .await
        .expect("insert profile");
    }
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-viewer')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query(
        "INSERT INTO team_profile_rel \
           (team_id, profile_id, is_owner, is_admin, can_edit) \
         VALUES ($1, $2, true, true, true), ($1, $3, false, false, true)",
    )
    .bind(team)
    .bind(owner)
    .bind(member)
    .execute(database.pool())
    .await
    .expect("insert team members");
    sqlx::query(
        "INSERT INTO project (id, team_id, name, created_at, modified_at) \
         VALUES ($1, $2, 'Viewer', to_timestamp($3::bigint / 1000.0), \
                 to_timestamp($3::bigint / 1000.0))",
    )
    .bind(project)
    .bind(team)
    .bind(now_ms)
    .execute(database.pool())
    .await
    .expect("insert project");
    sqlx::query(
        "INSERT INTO file (id, project_id, name, features, data) \
         VALUES ($1, $2, 'Main', ARRAY['components/v2'], $3)",
    )
    .bind(file)
    .bind(project)
    .bind(blob.clone())
    .execute(database.pool())
    .await
    .expect("insert file");
    sqlx::query(
        "INSERT INTO file (id, project_id, name, features, data, is_shared, revn, vern) \
         VALUES ($1, $2, 'Lib', ARRAY['components/v2'], $3, true, 7, 3)",
    )
    .bind(library)
    .bind(project)
    .bind(blob.clone())
    .execute(database.pool())
    .await
    .expect("insert library");
    sqlx::query(
        "INSERT INTO file (id, project_id, name, features, data, is_shared) \
         VALUES ($1, $2, 'Nested', ARRAY['components/v2'], $3, true)",
    )
    .bind(nested_library)
    .bind(project)
    .bind(blob.clone())
    .execute(database.pool())
    .await
    .expect("insert nested library");
    sqlx::query(
        "INSERT INTO file_library_rel (file_id, library_file_id) \
         VALUES ($1, $2), ($2, $3)",
    )
    .bind(file)
    .bind(library)
    .bind(nested_library)
    .execute(database.pool())
    .await
    .expect("link libraries");
    sqlx::query(
        "INSERT INTO file_library_sync (file_id, library_file_id, synced_at) \
         VALUES ($1, $2, to_timestamp($3::bigint / 1000.0))",
    )
    .bind(file)
    .bind(library)
    .bind(now_ms)
    .execute(database.pool())
    .await
    .expect("insert sync row");
    sqlx::query(
        "INSERT INTO share_link \
           (id, file_id, owner_id, pages, who_comment, who_inspect) \
         VALUES ($1, $2, $3, ARRAY[$4]::uuid[], 'team', 'team'), \
                ($5, $2, $3, NULL, 'all', 'all')",
    )
    .bind(share_a)
    .bind(file)
    .bind(owner)
    .bind(page_a)
    .bind(share_b)
    .execute(database.pool())
    .await
    .expect("insert share links");
    sqlx::query(
        "INSERT INTO team_font_variant \
           (id, team_id, profile_id, font_id, font_family, font_weight, font_style) \
         VALUES ($1, $2, $3, $4, 'Inter', 400, 'normal')",
    )
    .bind(font_variant)
    .bind(team)
    .bind(owner)
    .bind(font_id)
    .execute(database.pool())
    .await
    .expect("insert font variant");

    let store = PgFileStore::new(database.clone());

    let membership = store
        .read_permissions(Some(owner), file, None)
        .await
        .expect("membership permissions")
        .expect("owner grant");
    assert!(membership.is_logged);
    assert_eq!(
        membership.grant,
        ViewerGrant::Membership(rpc::commands::projects::RoleFlags {
            is_owner: true,
            is_admin: true,
            can_edit: true,
        })
    );

    let member_grant = store
        .read_permissions(Some(member), file, None)
        .await
        .expect("member permissions")
        .expect("member grant");
    assert_eq!(
        member_grant.grant,
        ViewerGrant::Membership(rpc::commands::projects::RoleFlags {
            is_owner: false,
            is_admin: false,
            can_edit: true,
        })
    );

    assert!(
        store
            .read_permissions(Some(stranger), file, None)
            .await
            .expect("stranger permissions")
            .is_none(),
        "a profile outside the team has no grant"
    );

    let anonymous = store
        .read_permissions(None, file, Some(share_a))
        .await
        .expect("share permissions")
        .expect("share grant");
    assert!(!anonymous.is_logged);
    assert_eq!(
        anonymous.grant,
        ViewerGrant::ShareLink {
            pages: vec![page_a],
            who_comment: "team".to_owned(),
            who_inspect: "team".to_owned(),
        }
    );

    assert_eq!(
        store
            .read_permissions(Some(stranger), file, Some(share_a))
            .await
            .expect("logged share permissions"),
        Some(rpc::commands::viewer::ViewerPermissions {
            grant: ViewerGrant::ShareLink {
                pages: vec![page_a],
                who_comment: "team".to_owned(),
                who_inspect: "team".to_owned(),
            },
            is_logged: true,
        })
    );

    assert_eq!(
        store
            .read_permissions(Some(owner), file, Some(share_a))
            .await
            .expect("precedence"),
        Some(membership),
        "membership wins over a share link"
    );

    assert!(
        store
            .read_permissions(None, library, Some(share_a))
            .await
            .expect("cross-file share")
            .is_none(),
        "a share id for another file grants nothing"
    );

    let members = store.team_members(team).await.expect("members");
    assert_eq!(members.len(), 2);
    assert_eq!(members[0].profile_id, owner);
    assert_eq!(
        members[0].email,
        format!("rust-live-{owner}@example.invalid")
    );
    assert!(members[0].is_owner && members[0].is_admin && members[0].can_edit);
    assert_eq!(members[1].profile_id, member);
    assert!(!members[1].is_owner && !members[1].is_admin && members[1].can_edit);
    assert!(members.iter().all(|row| row.is_active));

    let fonts = store.team_fonts(team).await.expect("fonts");
    assert_eq!(fonts.len(), 1);
    assert_eq!(fonts[0].id, font_variant);
    assert_eq!(fonts[0].font_id, font_id);
    assert_eq!(fonts[0].font_family, "Inter");
    assert_eq!(fonts[0].font_weight, 400);
    assert_eq!(fonts[0].font_style, "normal");

    let links = store.share_links(file, None).await.expect("share links");
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].id, share_a);
    assert_eq!(links[0].pages, vec![page_a]);
    assert_eq!(links[0].owner_id, Some(owner));
    assert_eq!(links[1].id, share_b);
    assert!(links[1].pages.is_empty());
    assert_eq!(links[1].who_comment, "all");

    let only = store
        .share_links(file, Some(share_b))
        .await
        .expect("one share link");
    assert_eq!(only.len(), 1);
    assert_eq!(only[0].id, share_b);

    assert!(
        store
            .share_links(library, Some(share_b))
            .await
            .expect("foreign share link")
            .is_empty(),
        "a share id is scoped to its file"
    );

    let libraries = store.file_libraries(file).await.expect("libraries");
    assert_eq!(libraries.len(), 2);
    let direct = libraries
        .iter()
        .find(|row| row.id == library)
        .expect("direct library");
    assert_eq!(direct.name, "Lib");
    assert_eq!(direct.features, vec!["components/v2".to_owned()]);
    assert_eq!(direct.revn, 7);
    assert_eq!(direct.vern, 3);
    assert!(direct.is_shared);
    assert!(!direct.is_indirect);
    assert_eq!(direct.synced_at_ms, Some(now_ms));
    let nested = libraries
        .iter()
        .find(|row| row.id == nested_library)
        .expect("nested library");
    assert!(nested.is_indirect);
    assert_eq!(nested.synced_at_ms, None);

    delete_file_rows(&database, team, &[owner, member, stranger]).await;
    database.close().await;
}

struct NoBlobs;

#[async_trait]
impl FileBlobStore for NoBlobs {
    async fn read(&self, _id: Uuid) -> Result<Vec<u8>, String> {
        Err("not configured".to_owned())
    }
}

struct RecordingWriter {
    object_id: Uuid,
    calls: Arc<Mutex<Vec<Uuid>>>,
}

#[async_trait]
impl FileDataWriter for RecordingWriter {
    async fn put_file_data(&self, file_id: Uuid, _data: Vec<u8>) -> Result<Uuid, String> {
        self.calls.lock().expect("calls").push(file_id);
        Ok(self.object_id)
    }
}

#[tokio::test]
#[ignore = "needs live PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end storage write")]
async fn read_migration_writes_a_storage_backed_file() {
    let database = database();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let file = Uuid::new_v4();
    let object_id = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO profile (id, email, password, fullname) \
         VALUES ($1, $2, '!', 'rust-live-migration')",
    )
    .bind(profile)
    .bind(format!("rust-live-{profile}@example.invalid"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-migration')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query("INSERT INTO project (id, team_id, name) VALUES ($1, $2, 'migration')")
        .bind(project)
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert project");
    sqlx::query(
        "INSERT INTO file (id, project_id, name, version, features) \
         VALUES ($1, $2, 'Storage', 10, ARRAY['components/v2'])",
    )
    .bind(file)
    .bind(project)
    .execute(database.pool())
    .await
    .expect("insert file");
    sqlx::query(
        "INSERT INTO file_data (file_id, id, backend, type, metadata) \
         VALUES ($1, $1, 'storage', 'main', '{}'::jsonb)",
    )
    .bind(file)
    .execute(database.pool())
    .await
    .expect("insert storage row");

    let calls = Arc::new(Mutex::new(Vec::new()));
    let writer = Arc::new(RecordingWriter {
        object_id,
        calls: Arc::clone(&calls),
    });
    let store = PgFileStore::new(database.clone()).with_file_data(
        Arc::new(NoBlobs),
        writer,
        FileDataBackend::Storage,
    );
    let saved = store
        .persist_read_migration(
            file,
            &Value::map([]),
            i32::try_from(FILE_VERSION).expect("version"),
            &["0030-remove-stroke-per-side-attr".to_owned()],
            &["components/v2".to_owned()],
        )
        .await
        .expect("persist migration");
    assert!(saved);

    let row = sqlx::query(
        "SELECT backend, metadata->>'storage-ref-id' AS storage_ref_id, data, \
                (SELECT version FROM file WHERE id = $1) AS version, \
                (SELECT count(*) FROM file_migration WHERE file_id = $1) AS migrations \
           FROM file_data WHERE file_id = $1 AND id = $1",
    )
    .bind(file)
    .fetch_one(database.pool())
    .await
    .expect("file data row");
    assert_eq!(row.get::<String, _>("backend"), "storage");
    assert_eq!(
        row.get::<Option<String>, _>("storage_ref_id").as_deref(),
        Some(object_id.to_string().as_str())
    );
    assert!(row.get::<Option<Vec<u8>>, _>("data").is_none());
    assert_eq!(
        row.get::<Option<i32>, _>("version"),
        Some(i32::try_from(FILE_VERSION).expect("version"))
    );
    assert_eq!(row.get::<i64, _>("migrations"), 1);
    assert_eq!(calls.lock().expect("calls").as_slice(), &[file]);

    sqlx::query("DELETE FROM file_migration WHERE file_id = $1")
        .bind(file)
        .execute(database.pool())
        .await
        .expect("delete migrations");
    sqlx::query("DELETE FROM file_data WHERE file_id = $1")
        .bind(file)
        .execute(database.pool())
        .await
        .expect("delete file data");
    sqlx::query("DELETE FROM file WHERE id = $1")
        .bind(file)
        .execute(database.pool())
        .await
        .expect("delete file");
    sqlx::query("DELETE FROM project WHERE id = $1")
        .bind(project)
        .execute(database.pool())
        .await
        .expect("delete project");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("delete team");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile)
        .execute(database.pool())
        .await
        .expect("delete profile");
    database.close().await;
}
