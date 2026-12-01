//! Live registration transaction and email verification for M31.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test registration_live -- --ignored
//! ```

use std::time::Duration;

use pg::{PgRegistrationStore, PgVerifyTokenStore};
use rpc::commands::registration::{InvitationTarget, NewProfile, RegistrationStore};
use rpc::commands::verify_token::VerifyTokenStore;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

fn database() -> db::Database {
    let url = std::env::var("PENPOT_TEST_DATABASE_URL").expect("PENPOT_TEST_DATABASE_URL");
    let mut options = db::DbOptions::new(url);
    options.max_connections = 4;
    options.min_connections = 0;
    options.acquire_timeout = Duration::from_secs(5);
    db::Database::connect(options).expect("pool")
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(
    clippy::too_many_lines,
    reason = "one end-to-end registration round trip"
)]
async fn registration_round_trip() {
    let fixture = Fixture::new().await;
    let features = vec!["variants/v1".to_owned()];
    let store = PgRegistrationStore::new(fixture.database.clone(), features.clone());

    let email = fixture.registration_email();
    assert!(store
        .profile_by_email(&email)
        .await
        .expect("profile lookup")
        .is_none());
    let reports = store.email_reports(&email).await.expect("reports");
    assert!(!reports.bounce);
    assert!(!reports.complaint);
    assert!(store
        .live_invitation(fixture.team_id, &email, fixture.now_ms)
        .await
        .expect("live invitation"));

    // An expired row must fail before the profile insert.
    let expired_email = fixture.expired_email();
    let expired = store
        .create_profile(
            Fixture::new_profile(expired_email.clone()),
            Some(InvitationTarget {
                team_id: fixture.team_id,
                member_email: expired_email.clone(),
            }),
            None,
            &fixture.queue,
            fixture.now_ms + 3_600_000,
        )
        .await;
    assert!(expired.is_err());
    assert!(store
        .profile_by_email(&expired_email)
        .await
        .expect("profile lookup")
        .is_none());

    let profile = store
        .create_profile(
            Fixture::new_profile(email.clone()),
            Some(InvitationTarget {
                team_id: fixture.team_id,
                member_email: email.clone(),
            }),
            Some(fixture.mail()),
            &fixture.queue,
            fixture.now_ms,
        )
        .await
        .expect("create profile");
    assert_eq!(profile.email, email);
    assert!(!profile.is_active);
    assert!(profile.default_team_id.is_some());
    assert!(profile.default_project_id.is_some());
    let team_id = profile.default_team_id.expect("default team");
    let project_id = profile.default_project_id.expect("default project");

    let team = sqlx::query("SELECT name, features, is_default FROM team WHERE id = $1")
        .bind(team_id)
        .fetch_one(fixture.database.pool())
        .await
        .expect("team row");
    assert_eq!(team.get::<String, _>("name"), "Default");
    assert!(team.get::<bool, _>("is_default"));
    assert_eq!(team.get::<Vec<String>, _>("features"), features);

    let owner = sqlx::query(
        "SELECT is_owner, is_admin, can_edit FROM team_profile_rel \
          WHERE team_id = $1 AND profile_id = $2",
    )
    .bind(team_id)
    .bind(profile.id)
    .fetch_one(fixture.database.pool())
    .await
    .expect("team owner row");
    assert!(owner.get::<bool, _>("is_owner"));
    assert!(owner.get::<bool, _>("is_admin"));
    assert!(owner.get::<bool, _>("can_edit"));

    let project = sqlx::query("SELECT name, is_default FROM project WHERE id = $1")
        .bind(project_id)
        .fetch_one(fixture.database.pool())
        .await
        .expect("project row");
    assert_eq!(project.get::<String, _>("name"), "Drafts");
    assert!(project.get::<bool, _>("is_default"));

    let project_owner = sqlx::query(
        "SELECT is_owner, is_admin, can_edit FROM project_profile_rel \
          WHERE project_id = $1 AND profile_id = $2",
    )
    .bind(project_id)
    .bind(profile.id)
    .fetch_one(fixture.database.pool())
    .await
    .expect("project owner row");
    assert!(project_owner.get::<bool, _>("is_owner"));
    assert!(project_owner.get::<bool, _>("is_admin"));
    assert!(project_owner.get::<bool, _>("can_edit"));

    let refs = sqlx::query(
        "SELECT default_team_id, default_project_id, props::text AS props \
           FROM profile WHERE id = $1",
    )
    .bind(profile.id)
    .fetch_one(fixture.database.pool())
    .await
    .expect("profile refs");
    assert_eq!(refs.get::<Uuid, _>("default_team_id"), team_id);
    assert_eq!(refs.get::<Uuid, _>("default_project_id"), project_id);
    assert!(refs
        .get::<String, _>("props")
        .contains("release-notes-viewed"));

    let tasks = fixture.tasks().await;
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].get::<String, _>("name"), "sendmail");
    assert!(tasks[0].get::<String, _>("props").contains("register"));

    // Resending bumps `modified_at` and enqueues a second task.
    let before: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM modified_at) * 1000)::bigint FROM profile WHERE id = $1",
    )
    .bind(profile.id)
    .fetch_one(fixture.database.pool())
    .await
    .expect("modified_at");
    store
        .resend_verification(
            profile.id,
            fixture.mail(),
            &fixture.queue,
            fixture.now_ms + 1_000,
        )
        .await
        .expect("resend");
    let after: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM modified_at) * 1000)::bigint FROM profile WHERE id = $1",
    )
    .bind(profile.id)
    .fetch_one(fixture.database.pool())
    .await
    .expect("modified_at");
    assert!(after >= fixture.now_ms + 999);
    assert!(after > before);
    assert_eq!(fixture.tasks().await.len(), 2);

    // The verification link rejects another address while the profile is
    // inactive, then activates it with the right one.
    let verifier = PgVerifyTokenStore::new(fixture.database.clone());
    assert!(verifier
        .verify_email_profile(profile.id, "other@example.com")
        .await
        .is_err());
    let activated = verifier
        .verify_email_profile(profile.id, &email)
        .await
        .expect("verify")
        .expect("profile");
    assert!(activated.is_active);
    assert_eq!(activated.id, profile.id);
    let active: bool = sqlx::query_scalar("SELECT is_active FROM profile WHERE id = $1")
        .bind(profile.id)
        .fetch_one(fixture.database.pool())
        .await
        .expect("is_active");
    assert!(active);

    fixture.cleanup(profile.id, team_id, project_id).await;
}

struct Fixture {
    database: db::Database,
    owner_id: Uuid,
    team_id: Uuid,
    queue: String,
    now_ms: i64,
    suffix: Uuid,
}

impl Fixture {
    async fn new() -> Self {
        let database = database();
        let owner_id = Uuid::new_v4();
        let suffix = Uuid::new_v4();
        let now_ms = 1_800_000_000_000_i64;

        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active) \
             VALUES ($1, $2, 'Owner', '!', true)",
        )
        .bind(owner_id)
        .bind(format!("rust-register-owner-{suffix}@example.com"))
        .execute(database.pool())
        .await
        .expect("insert owner profile");

        let team_id = Uuid::new_v4();
        sqlx::query("INSERT INTO team (id, name, features) VALUES ($1, 'Register Team', '{}')")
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

        for (email, valid_until_ms) in [
            (
                format!("rust-register-{suffix}@example.com"),
                now_ms + 60_000,
            ),
            (
                format!("rust-register-expired-{suffix}@example.com"),
                now_ms - 60_000,
            ),
        ] {
            sqlx::query(
                "INSERT INTO team_invitation \
                    (id, team_id, org_id, email_to, created_by, role, valid_until) \
                 VALUES ($1, $2, NULL, $3, $4, 'editor', \
                         to_timestamp($5::bigint::double precision / 1000.0))",
            )
            .bind(Uuid::new_v4())
            .bind(team_id)
            .bind(email)
            .bind(owner_id)
            .bind(valid_until_ms)
            .execute(database.pool())
            .await
            .expect("insert invitation");
        }

        Self {
            database,
            owner_id,
            team_id,
            queue: format!("acme:{}", Uuid::new_v4()),
            now_ms,
            suffix,
        }
    }

    fn registration_email(&self) -> String {
        format!("rust-register-{}@example.com", self.suffix)
    }

    fn expired_email(&self) -> String {
        format!("rust-register-expired-{}@example.com", self.suffix)
    }

    fn new_profile(email: String) -> NewProfile {
        NewProfile {
            id: Uuid::new_v4(),
            email,
            fullname: "New Profile".to_owned(),
            password_hash: "!".to_owned(),
            props: Value::map([(Value::kw("release-notes-viewed"), Value::str("0.0"))]),
            is_active: false,
            backend: "penpot".to_owned(),
        }
    }

    fn mail(&self) -> Value {
        Value::map([
            (Value::kw("id"), Value::str("register")),
            (Value::kw("to"), Value::str(self.registration_email())),
            (
                Value::kw("subject"),
                Value::str("Verify your Penpot account"),
            ),
            (Value::kw("body"), Value::str("hello")),
        ])
    }

    async fn tasks(&self) -> Vec<sqlx::postgres::PgRow> {
        sqlx::query(
            "SELECT name, props::text AS props FROM task \
              WHERE queue = $1 ORDER BY created_at",
        )
        .bind(&self.queue)
        .fetch_all(self.database.pool())
        .await
        .expect("tasks")
    }

    async fn cleanup(&self, profile_id: Uuid, team_id: Uuid, project_id: Uuid) {
        let mut tx = self.database.begin().await.expect("cleanup transaction");
        sqlx::query("SET LOCAL rules.deletion_protection TO off")
            .execute(&mut *tx)
            .await
            .expect("disable deletion protection");
        sqlx::query("DELETE FROM task WHERE queue = $1")
            .bind(&self.queue)
            .execute(&mut *tx)
            .await
            .expect("delete tasks");
        sqlx::query("DELETE FROM project_profile_rel WHERE project_id = $1")
            .bind(project_id)
            .execute(&mut *tx)
            .await
            .expect("delete project relations");
        sqlx::query("DELETE FROM team_profile_rel WHERE team_id = $1")
            .bind(team_id)
            .execute(&mut *tx)
            .await
            .expect("delete team relations");
        sqlx::query("DELETE FROM team_invitation WHERE team_id = $1")
            .bind(team_id)
            .execute(&mut *tx)
            .await
            .expect("delete invitations");
        // `profile.default_team_id`/`default_project_id` point back at the
        // rows, so the profiles go before the team and the project.
        for profile in [profile_id, self.owner_id] {
            sqlx::query("DELETE FROM profile WHERE id = $1")
                .bind(profile)
                .execute(&mut *tx)
                .await
                .expect("delete profile");
        }
        sqlx::query("DELETE FROM project WHERE id = $1")
            .bind(project_id)
            .execute(&mut *tx)
            .await
            .expect("delete project");
        sqlx::query("DELETE FROM team WHERE id = $1")
            .bind(team_id)
            .execute(&mut *tx)
            .await
            .expect("delete team");
        tx.commit().await.expect("commit cleanup");
    }
}
