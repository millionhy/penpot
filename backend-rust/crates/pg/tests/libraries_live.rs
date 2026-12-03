//! Live library reads for M44.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test libraries_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgFileStore;
use rpc::commands::files::{FileStore, SetFileSharedOutcome};
use rpc::commands::libraries::LibraryStore;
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
#[allow(clippy::too_many_lines, reason = "one end-to-end library round trip")]
async fn library_reads_round_trip() {
    let database = database();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let library = Uuid::new_v4();
    let user = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Library Owner', '!', true)",
    )
    .bind(profile)
    .bind(format!("rust-library-{profile}@example.com"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-library')")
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
    for (id, name) in [(library, "Library"), (user, "User")] {
        sqlx::query(
            "INSERT INTO file (id, project_id, name, features, is_shared, revn, vern) \
             VALUES ($1, $2, $3, ARRAY['components/v2'], true, 4, 2)",
        )
        .bind(id)
        .bind(project)
        .bind(name)
        .execute(database.pool())
        .await
        .expect("insert file");
    }
    sqlx::query("INSERT INTO file_library_rel (file_id, library_file_id) VALUES ($1, $2)")
        .bind(user)
        .bind(library)
        .execute(database.pool())
        .await
        .expect("link library");

    let store = PgFileStore::new(database.clone());
    assert!(store.has_file_libraries(user).await.expect("has libraries"));
    assert!(!store
        .has_file_libraries(library)
        .await
        .expect("library itself names no library"));
    assert_eq!(store.library_usage(library).await.expect("usage"), 1);

    let shared = store
        .team_shared_files(team)
        .await
        .expect("team shared files");
    assert_eq!(shared.len(), 2);
    let user_row = shared.iter().find(|row| row.id == user).expect("user row");
    assert_eq!(user_row.library_file_ids, vec![library]);
    let library_row = shared
        .iter()
        .find(|row| row.id == library)
        .expect("library row");
    assert!(library_row.library_file_ids.is_empty());

    let references = store
        .library_file_references(library)
        .await
        .expect("references");
    assert_eq!(references.len(), 1);
    assert_eq!(references[0].id, user);
    assert_eq!(references[0].name, "User");

    let libraries = store.file_libraries(user).await.expect("libraries");
    assert_eq!(libraries.len(), 1);
    assert_eq!(libraries[0].id, library);
    assert_eq!(libraries[0].name, "Library");
    assert!(!libraries[0].is_indirect);
    assert_eq!(libraries[0].synced_at_ms, None);

    let other_library = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO file (id, project_id, name, features, is_shared, revn, vern) \
         VALUES ($1, $2, 'Nested', ARRAY['components/v2'], true, 4, 2)",
    )
    .bind(other_library)
    .bind(project)
    .execute(database.pool())
    .await
    .expect("insert nested library");

    let now_ms = 1_700_000_001_000;
    store
        .link_file_to_library(library, other_library, now_ms)
        .await
        .expect("link nested library");
    let nested = store
        .library_dependencies(&[library])
        .await
        .expect("dependencies");
    assert!(nested.contains(&other_library));
    let transitive = store
        .library_dependencies(&[user])
        .await
        .expect("transitive dependencies");
    assert!(transitive.contains(&library));
    assert!(transitive.contains(&other_library));

    assert_eq!(store.file_team(user).await.expect("file team"), Some(team));
    assert!(store
        .file_team(Uuid::new_v4())
        .await
        .expect("missing file")
        .is_none());

    store
        .upsert_file_library_sync(user, library, now_ms + 1_000)
        .await
        .expect("sync status");
    let synced = store.file_libraries(user).await.expect("libraries");
    let direct = synced
        .iter()
        .find(|row| row.id == library)
        .expect("direct library");
    assert_eq!(direct.synced_at_ms, Some(now_ms + 1_000));

    store
        .unlink_file_from_library(user, library)
        .await
        .expect("unlink library");
    assert!(!store.has_file_libraries(user).await.expect("has libraries"));
    assert_eq!(store.library_usage(library).await.expect("usage"), 0);
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(
    clippy::too_many_lines,
    reason = "one end-to-end shared flag round trip"
)]
async fn set_file_shared_round_trip() {
    let database = database();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let library = Uuid::new_v4();
    let user = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Shared Owner', '!', true)",
    )
    .bind(profile)
    .bind(format!("rust-shared-{profile}@example.com"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-shared')")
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
    for (id, name) in [(library, "Library"), (user, "User")] {
        sqlx::query(
            "INSERT INTO file (id, project_id, name, features, is_shared, revn, vern) \
             VALUES ($1, $2, $3, ARRAY['components/v2'], true, 4, 2)",
        )
        .bind(id)
        .bind(project)
        .bind(name)
        .execute(database.pool())
        .await
        .expect("insert file");
    }
    sqlx::query("INSERT INTO file_library_rel (file_id, library_file_id) VALUES ($1, $2)")
        .bind(user)
        .bind(library)
        .execute(database.pool())
        .await
        .expect("link library");

    let page = Uuid::new_v4();
    let lib_page = Uuid::new_v4();
    let component = Uuid::new_v4();
    let component_root = Uuid::new_v4();
    let instance = Uuid::new_v4();
    let library_data = Value::map([
        (
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(lib_page),
                Value::map([
                    (Value::kw("id"), Value::Uuid(lib_page)),
                    (Value::kw("name"), Value::str("Library")),
                    (
                        Value::kw("objects"),
                        Value::map([(
                            Value::Uuid(component_root),
                            shape_value(component_root, None),
                        )]),
                    ),
                ]),
            )]),
        ),
        (
            Value::kw("components"),
            Value::map([(
                Value::Uuid(component),
                Value::map([
                    (Value::kw("id"), Value::Uuid(component)),
                    (Value::kw("name"), Value::str("Card")),
                    (Value::kw("main-instance-id"), Value::Uuid(component_root)),
                    (Value::kw("main-instance-page"), Value::Uuid(lib_page)),
                ]),
            )]),
        ),
    ]);
    let consumer_data = Value::map([
        (
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page),
                Value::map([
                    (Value::kw("id"), Value::Uuid(page)),
                    (Value::kw("name"), Value::str("Page 1")),
                    (
                        Value::kw("objects"),
                        Value::map([(
                            Value::Uuid(instance),
                            shape_value(instance, Some((component, library))),
                        )]),
                    ),
                ]),
            )]),
        ),
        (Value::kw("components"), Value::map([])),
    ]);
    for (file_id, data) in [(library, &library_data), (user, &consumer_data)] {
        let blob = fdata::encode(data, &fdata::Limits::default()).expect("encode file data");
        sqlx::query(
            "INSERT INTO file_data (file_id, id, type, backend, data, created_at, modified_at) \
             VALUES ($1, $1, 'main', 'db', $2, now(), now())",
        )
        .bind(file_id)
        .bind(blob)
        .execute(database.pool())
        .await
        .expect("insert file data");
    }

    let store = PgFileStore::new(database.clone());
    let now_ms = 1_700_000_002_000;

    let unshared = store
        .set_file_shared(library, false, now_ms)
        .await
        .expect("dependent library");
    match unshared {
        Some(SetFileSharedOutcome::Updated(row)) => {
            assert_eq!(row.id, library);
            assert_eq!(row.name, "Library");
            assert!(!row.is_shared);
        }
        other => panic!("unexpected outcome {other:?}"),
    }
    assert_eq!(store.library_usage(library).await.expect("usage"), 0);
    let revn: i64 = sqlx::query_scalar("SELECT revn FROM file WHERE id = $1")
        .bind(user)
        .fetch_one(database.pool())
        .await
        .expect("consumer revn");
    assert_eq!(revn, 5);
    let raw: Vec<u8> =
        sqlx::query_scalar("SELECT data FROM file_data WHERE file_id = $1 AND id = $1")
            .bind(user)
            .fetch_one(database.pool())
            .await
            .expect("consumer data");
    let data = fdata::decode(&raw, &fdata::Limits::default()).expect("decode consumer");
    let absorbed = data
        .get_kw("components")
        .and_then(Value::as_map)
        .and_then(|components| components.get(&Value::Uuid(component)))
        .expect("absorbed component");
    assert_eq!(
        absorbed.get_kw("component-file").and_then(Value::as_uuid),
        Some(user)
    );

    assert!(matches!(
        store
            .set_file_shared(library, true, now_ms)
            .await
            .expect("reshare"),
        Some(SetFileSharedOutcome::Updated(_))
    ));
    assert!(matches!(
        store
            .set_file_shared(library, true, now_ms)
            .await
            .expect("already shared"),
        Some(SetFileSharedOutcome::Unchanged(_))
    ));

    sqlx::query("UPDATE file SET is_shared = false WHERE id = $1")
        .bind(user)
        .execute(database.pool())
        .await
        .expect("reset shared flag");
    let shared = store
        .set_file_shared(user, true, now_ms)
        .await
        .expect("share file");
    assert_eq!(
        shared,
        Some(SetFileSharedOutcome::Updated(
            rpc::commands::files::FileSharedRow {
                id: user,
                project_id: project,
                name: "User".to_owned(),
                is_shared: true,
            }
        ))
    );

    let until = now_ms + 3_600_000;
    let ignored = store
        .ignore_file_library_sync(user, until, now_ms)
        .await
        .expect("ignore sync")
        .expect("row");
    assert_eq!(ignored.id, user);
    assert_eq!(ignored.ignore_sync_until_ms, Some(until));
    assert_eq!(ignored.modified_at_ms, now_ms);

    assert_eq!(
        store
            .set_file_shared(Uuid::new_v4(), true, now_ms)
            .await
            .expect("missing file"),
        None
    );
}

fn shape_value(id: Uuid, component: Option<(Uuid, Uuid)>) -> Value {
    let mut entries = vec![
        (Value::kw("id"), Value::Uuid(id)),
        (Value::kw("type"), Value::kw("frame")),
        (Value::kw("name"), Value::str("Shape")),
        (Value::kw("x"), Value::Double(0.0)),
        (Value::kw("y"), Value::Double(0.0)),
        (Value::kw("width"), Value::Double(100.0)),
        (Value::kw("height"), Value::Double(100.0)),
    ];
    if let Some((component_id, component_file)) = component {
        entries.push((Value::kw("component-id"), Value::Uuid(component_id)));
        entries.push((Value::kw("component-file"), Value::Uuid(component_file)));
    }
    Value::map(entries)
}
