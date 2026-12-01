//! Live `sql:get-profiles-by-emails` read for M112.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test nitrate_live -- --ignored
//! ```

use std::time::Duration;

use pg::{PgNitrateProfiles, PgTeamStore};
use rpc::commands::nitrate::{NitrateProfileStore, NitrateTeamStore};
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
async fn profile_ids_by_emails_skip_deleted_profiles() {
    let database = database();
    let live = Uuid::new_v4();
    let deleted = Uuid::new_v4();
    let live_email = format!("rust-nitrate-{live}@example.com");
    let deleted_email = format!("rust-nitrate-{deleted}@example.com");

    for (id, email, deleted_at) in [
        (live, &live_email, None),
        (deleted, &deleted_email, Some("2026-01-01T00:00:00Z")),
    ] {
        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active, deleted_at) \
             VALUES ($1, $2, $3, '!', true, \
                     $4::timestamptz)",
        )
        .bind(id)
        .bind(email)
        .bind("Nitrate")
        .bind(deleted_at)
        .execute(database.pool())
        .await
        .expect("insert profile");
    }

    let profiles = PgNitrateProfiles::new(database.clone());
    let rows = profiles
        .profile_ids_by_emails(&[live_email.clone(), deleted_email.clone()])
        .await
        .expect("rows");
    assert_eq!(rows, vec![(live_email, live)]);

    sqlx::query("DELETE FROM profile WHERE id = ANY($1)")
        .bind(&[live, deleted][..])
        .execute(database.pool())
        .await
        .expect("cleanup");
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn team_member_ids_lists_every_relation() {
    let database = database();
    let teams = PgTeamStore::new(database.clone());
    let owner = Uuid::new_v4();
    let member = Uuid::new_v4();
    for (id, label) in [(owner, "Owner"), (member, "Member")] {
        let email = format!("rust-nitrate-team-{id}@example.com");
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

    let created = teams
        .create_team(owner, "Nitrate", &[], false, 1_700_000_000_000)
        .await
        .expect("create team");
    sqlx::query(
        "INSERT INTO team_profile_rel \
             (id, team_id, profile_id, is_owner, is_admin, can_edit) \
         VALUES ($1, $2, $3, false, false, true)",
    )
    .bind(Uuid::new_v4())
    .bind(created.id)
    .bind(member)
    .execute(database.pool())
    .await
    .expect("insert member");

    let mut ids = teams.team_member_ids(created.id).await.expect("member ids");
    ids.sort();
    let mut expected = vec![owner, member];
    expected.sort();
    assert_eq!(ids, expected);

    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(created.id)
        .execute(database.pool())
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = ANY($1)")
        .bind(&[owner, member][..])
        .execute(database.pool())
        .await
        .expect("cleanup profiles");
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn team_invitation_emails_skip_expired_rows() {
    let database = database();
    let teams = PgTeamStore::new(database.clone());
    let owner = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Owner', '!', true)",
    )
    .bind(owner)
    .bind(format!("rust-nitrate-invite-{owner}@example.com"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    let created = teams
        .create_team(owner, "Invitations", &[], false, 1_700_000_000_000)
        .await
        .expect("create team");

    for (email, window) in [
        ("valid@example.com", "1 day"),
        ("expired@example.com", "-1 day"),
    ] {
        sqlx::query(
            "INSERT INTO team_invitation (team_id, email_to, role, valid_until) \
             VALUES ($1, $2, 'editor', now() + ($3::text)::interval)",
        )
        .bind(created.id)
        .bind(email)
        .bind(window)
        .execute(database.pool())
        .await
        .expect("insert invitation");
    }

    let emails = teams
        .team_invitation_emails(created.id)
        .await
        .expect("emails");
    assert_eq!(emails, vec!["valid@example.com".to_owned()]);

    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(created.id)
        .execute(database.pool())
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(owner)
        .execute(database.pool())
        .await
        .expect("cleanup profile");
}
