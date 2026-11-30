//! Live invitation acceptance for M30.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test verify_token_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgVerifyTokenStore;
use rpc::commands::teams::TeamRole;
use rpc::commands::verify_token::VerifyTokenStore;
use sqlx::Row;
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
async fn accept_round_trip() {
    let fixture = Fixture::new().await;
    let store = PgVerifyTokenStore::new(fixture.database.clone());

    let profile = store
        .profile(fixture.invitee_id)
        .await
        .expect("profile")
        .expect("invitee profile");
    assert_eq!(profile.email, fixture.invitee_email);
    assert!(!profile.is_active);
    assert!(!profile.is_blocked);

    let now_ms = fixture.now_ms;
    let live = store
        .live_invitation(fixture.team_id, &fixture.invitee_email, now_ms)
        .await
        .expect("live")
        .expect("live invitation");
    assert_eq!(live.role, TeamRole::Editor);
    assert_eq!(live.created_by, Some(fixture.owner_id));

    let accepted = store
        .accept(
            fixture.team_id,
            &fixture.invitee_email,
            fixture.invitee_id,
            now_ms,
        )
        .await
        .expect("accept")
        .expect("accepted");
    assert_eq!(accepted.role, TeamRole::Editor);
    assert_eq!(accepted.created_by, Some(fixture.owner_id));

    let row = sqlx::query(
        "SELECT is_owner, is_admin, can_edit FROM team_profile_rel \
          WHERE team_id = $1 AND profile_id = $2",
    )
    .bind(fixture.team_id)
    .bind(fixture.invitee_id)
    .fetch_one(fixture.database.pool())
    .await
    .expect("member row");
    assert!(!row.get::<bool, _>("is_owner"));
    assert!(!row.get::<bool, _>("is_admin"));
    assert!(row.get::<bool, _>("can_edit"));

    let active: bool = sqlx::query_scalar("SELECT is_active FROM profile WHERE id = $1")
        .bind(fixture.invitee_id)
        .fetch_one(fixture.database.pool())
        .await
        .expect("profile flags");
    assert!(active);

    let invitations: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM team_invitation WHERE team_id = $1 AND email_to = $2",
    )
    .bind(fixture.team_id)
    .bind(&fixture.invitee_email)
    .fetch_one(fixture.database.pool())
    .await
    .expect("invitation count");
    assert_eq!(invitations, 0);

    let requests: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM team_access_request WHERE team_id = $1 AND requester_id = $2",
    )
    .bind(fixture.team_id)
    .bind(fixture.invitee_id)
    .fetch_one(fixture.database.pool())
    .await
    .expect("request count");
    assert_eq!(requests, 0);

    // A second exchange finds nothing left to consume.
    let again = store
        .accept(
            fixture.team_id,
            &fixture.invitee_email,
            fixture.invitee_id,
            now_ms,
        )
        .await
        .expect("second accept");
    assert!(again.is_none());

    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn an_expired_invitation_is_not_live() {
    let fixture = Fixture::new().await;
    let store = PgVerifyTokenStore::new(fixture.database.clone());

    let expired_at = fixture.now_ms + 3_600_000;
    let live = store
        .live_invitation(fixture.team_id, &fixture.invitee_email, expired_at)
        .await
        .expect("live");
    assert!(live.is_none());
    let accepted = store
        .accept(
            fixture.team_id,
            &fixture.invitee_email,
            fixture.invitee_id,
            expired_at,
        )
        .await
        .expect("accept");
    assert!(accepted.is_none());

    fixture.cleanup().await;
}

struct Fixture {
    database: db::Database,
    owner_id: Uuid,
    team_id: Uuid,
    invitee_id: Uuid,
    invitee_email: String,
    now_ms: i64,
}

impl Fixture {
    async fn new() -> Self {
        let database = database();
        let owner_id = Uuid::new_v4();
        let owner_email = format!("rust-verify-owner-{owner_id}@example.com");
        let invitee_id = Uuid::new_v4();
        let invitee_email = format!("rust-verify-invitee-{owner_id}@example.com");
        let now_ms = 1_800_000_000_000_i64;

        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active) \
             VALUES ($1, $2, 'Owner', '!', true)",
        )
        .bind(owner_id)
        .bind(&owner_email)
        .execute(database.pool())
        .await
        .expect("insert owner profile");
        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active) \
             VALUES ($1, $2, 'Invitee', '!', false)",
        )
        .bind(invitee_id)
        .bind(&invitee_email)
        .execute(database.pool())
        .await
        .expect("insert invitee profile");

        let team_id = Uuid::new_v4();
        sqlx::query("INSERT INTO team (id, name, features) VALUES ($1, 'Verify Team', '{}')")
            .bind(team_id)
            .execute(database.pool())
            .await
            .expect("insert team");
        sqlx::query(
            "INSERT INTO team_profile_rel (team_id, profile_id, is_owner, is_admin, can_edit) \
             VALUES ($1, $2, true, true, true)",
        )
        .bind(team_id)
        .bind(owner_id)
        .execute(database.pool())
        .await
        .expect("insert owner relation");

        sqlx::query(
            "INSERT INTO team_invitation \
                (id, team_id, org_id, email_to, created_by, role, valid_until) \
             VALUES ($1, $2, NULL, $3, $4, 'editor', \
                     to_timestamp($5::bigint::double precision / 1000.0))",
        )
        .bind(Uuid::new_v4())
        .bind(team_id)
        .bind(&invitee_email)
        .bind(owner_id)
        .bind(now_ms + 60_000)
        .execute(database.pool())
        .await
        .expect("insert invitation");

        sqlx::query(
            "INSERT INTO team_access_request \
                (id, team_id, requester_id, valid_until, auto_join_until) \
             VALUES ($1, $2, $3, now() + interval '1 day', now() + interval '7 days')",
        )
        .bind(Uuid::new_v4())
        .bind(team_id)
        .bind(invitee_id)
        .execute(database.pool())
        .await
        .expect("insert access request");

        Self {
            database,
            owner_id,
            team_id,
            invitee_id,
            invitee_email,
            now_ms,
        }
    }

    async fn cleanup(&self) {
        let mut tx = self.database.begin().await.expect("cleanup transaction");
        sqlx::query("SET LOCAL rules.deletion_protection TO off")
            .execute(&mut *tx)
            .await
            .expect("disable deletion protection");
        sqlx::query("DELETE FROM team_access_request WHERE team_id = $1")
            .bind(self.team_id)
            .execute(&mut *tx)
            .await
            .expect("delete requests");
        sqlx::query("DELETE FROM team_invitation WHERE team_id = $1")
            .bind(self.team_id)
            .execute(&mut *tx)
            .await
            .expect("delete invitations");
        sqlx::query("DELETE FROM team_profile_rel WHERE team_id = $1")
            .bind(self.team_id)
            .execute(&mut *tx)
            .await
            .expect("delete relations");
        sqlx::query("DELETE FROM team WHERE id = $1")
            .bind(self.team_id)
            .execute(&mut *tx)
            .await
            .expect("delete team");
        for profile in [self.owner_id, self.invitee_id] {
            sqlx::query("DELETE FROM profile WHERE id = $1")
                .bind(profile)
                .execute(&mut *tx)
                .await
                .expect("delete profile");
        }
        tx.commit().await.expect("commit cleanup");
    }
}
