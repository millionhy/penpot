//! Live share-link writes for M42 and the share-link read scope for M43.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test shares_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgFileStore;
use rpc::commands::files::FileStore;
use rpc::commands::shares::ShareStore;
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
async fn share_links_round_trip() {
    let database = database();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let file = Uuid::new_v4();
    let page = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Share Owner', '!', true)",
    )
    .bind(profile)
    .bind(format!("rust-share-{profile}@example.com"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-share')")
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
    sqlx::query("INSERT INTO project (id, team_id, name) VALUES ($1, $2, 'Drafts')")
        .bind(project)
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert project");
    sqlx::query("INSERT INTO file (id, project_id, name) VALUES ($1, $2, 'Landing')")
        .bind(file)
        .bind(project)
        .execute(database.pool())
        .await
        .expect("insert file");

    let store = PgFileStore::new(database.clone());
    let flags = FileStore::file_permissions(&store, profile, file)
        .await
        .expect("file permissions")
        .expect("team relation grants the file");
    assert!(flags.is_owner);

    let created = store
        .create_share_link(profile, file, "team", "all", &[page])
        .await
        .expect("create link");
    assert_eq!(created.file_id, file);
    assert_eq!(created.owner_id, Some(profile));
    assert_eq!(created.who_comment, "team");
    assert_eq!(created.who_inspect, "all");
    assert_eq!(created.pages, vec![page]);
    assert!(created.created_at_ms > 0);

    let read = store
        .share_link(created.id)
        .await
        .expect("read link")
        .expect("link row");
    assert_eq!(read, created);

    assert_eq!(
        store
            .share_link_scope(created.id, file)
            .await
            .expect("read scope"),
        Some(vec![page])
    );
    assert!(store
        .share_link_scope(created.id, Uuid::new_v4())
        .await
        .expect("wrong file")
        .is_none());

    store
        .delete_share_link(created.id)
        .await
        .expect("delete link");
    assert!(store
        .share_link(created.id)
        .await
        .expect("read deleted link")
        .is_none());
    assert!(store
        .share_link_scope(created.id, file)
        .await
        .expect("deleted scope")
        .is_none());
}
