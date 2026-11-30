//! Live library reads for M44.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test libraries_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgFileStore;
use rpc::commands::libraries::LibraryStore;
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
