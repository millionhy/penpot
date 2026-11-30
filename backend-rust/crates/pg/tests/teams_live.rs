//! Live profile team list for M54.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test teams_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgTeamStore;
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
async fn teams_for_profile_filter_order_and_flags() {
    let database = database();
    let profile = Uuid::new_v4();
    let default_team = Uuid::new_v4();
    let second_team = Uuid::new_v4();
    let deleted_team = Uuid::new_v4();

    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-default'), ($2, 'rust-second'), ($3, 'rust-deleted')")
        .bind(default_team)
        .bind(second_team)
        .bind(deleted_team)
        .execute(database.pool())
        .await
        .expect("insert teams");
    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active, default_team_id) \
         VALUES ($1, $2, 'Team Owner', '!', true, $3)",
    )
    .bind(profile)
    .bind(format!("rust-teams-{profile}@example.com"))
    .bind(default_team)
    .execute(database.pool())
    .await
    .expect("insert profile");

    for (team, is_owner, can_edit, seconds_ago) in [
        (default_team, true, false, 100_i64),
        (second_team, false, true, 50),
        (deleted_team, false, false, 10),
    ] {
        sqlx::query(
            "INSERT INTO team_profile_rel \
                 (team_id, profile_id, is_owner, can_edit, created_at) \
             VALUES ($1, $2, $3, $4, now() - ($5::bigint * interval '1 second'))",
        )
        .bind(team)
        .bind(profile)
        .bind(is_owner)
        .bind(can_edit)
        .bind(seconds_ago)
        .execute(database.pool())
        .await
        .expect("insert membership");
    }
    sqlx::query("UPDATE team SET deleted_at = now() WHERE id = $1")
        .bind(deleted_team)
        .execute(database.pool())
        .await
        .expect("soft delete team");

    let store = PgTeamStore::new(database.clone());
    let teams = store.teams_for_profile(profile).await.expect("team list");
    assert_eq!(teams.len(), 2);
    assert_eq!(teams[0].id, default_team);
    assert!(teams[0].is_default);
    assert!(teams[0].flags.is_owner);
    assert!(!teams[0].flags.can_edit);
    assert_eq!(teams[1].id, second_team);
    assert!(!teams[1].is_default);
    assert!(teams[1].flags.can_edit);
    assert!(teams.iter().all(|team| team.id != deleted_team));
}
