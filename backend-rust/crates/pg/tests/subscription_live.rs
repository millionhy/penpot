//! Live `get-subscription-usage` read for M107.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test subscription_live -- --ignored
//! ```

use std::time::Duration;

use pg::{PgProfileSettingsStore, PgTeamStore};
use rpc::commands::profile::ProfileSettingsStore;
use rpc::commands::teams::TeamStore;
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
async fn subscription_editors_only_include_owned_teams() {
    let database = database();
    let owner = Uuid::new_v4();
    let editor = Uuid::new_v4();
    let outsider = Uuid::new_v4();
    for (id, label) in [(owner, "Owner"), (editor, "Editor"), (outsider, "Outsider")] {
        let email = format!("rust-subscription-{id}@example.com");
        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active) \
             VALUES ($1, $2, $3, '!', true)",
        )
        .bind(id)
        .bind(&email)
        .bind(label)
        .execute(database.pool())
        .await
        .expect("insert profile");
    }

    let teams = PgTeamStore::new(database.clone());
    let created = teams
        .create_team(owner, "Subscription", &[], false, 1_700_000_000_000)
        .await
        .expect("create team");
    sqlx::query(
        "INSERT INTO team_profile_rel \
             (id, team_id, profile_id, is_owner, is_admin, can_edit) \
         VALUES ($1, $2, $3, false, false, true)",
    )
    .bind(Uuid::new_v4())
    .bind(created.id)
    .bind(editor)
    .execute(database.pool())
    .await
    .expect("insert editor");

    let store = PgProfileSettingsStore::new(database.clone());
    let editors = store.subscription_editors(owner).await.expect("usage");
    assert!(editors.iter().any(|row| row.id == owner));
    assert!(editors.iter().any(|row| row.id == editor));
    assert!(editors.iter().all(|row| row.id != outsider));

    let none = store
        .subscription_editors(editor)
        .await
        .expect("non-owner usage");
    assert!(none.is_empty(), "only team owners have a subscription");
}
