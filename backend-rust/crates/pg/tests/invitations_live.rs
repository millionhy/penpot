//! Live invitation upsert and mail task for M29.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test invitations_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgInvitationStore;
use rpc::commands::invitations::{InvitationStore, NewInvitation};
use rpc::commands::teams::TeamRole;
use sqlx::Row;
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
async fn invitation_round_trip() {
    let fixture = Fixture::new().await;
    let store = PgInvitationStore::new(fixture.database.clone());

    check_team_reads(&store, &fixture).await;
    check_opted_out_invitee(&store, &fixture).await;
    upsert_twice(&store, &fixture).await;
    check_single_mail_task(&fixture).await;
    check_member_emails(&store, &fixture).await;
    check_email_reports(&store, &fixture).await;

    fixture.cleanup().await;
}

/// The rows one run creates, so `cleanup` can remove them.
struct Fixture {
    database: db::Database,
    owner_id: Uuid,
    team_id: Uuid,
    invitee_id: Uuid,
    owner_email: String,
    invitee_email: String,
    queue: String,
    now_ms: i64,
}

impl Fixture {
    async fn new() -> Self {
        let database = database();
        let owner_id = Uuid::new_v4();
        let owner_email = format!("rust-invite-{owner_id}@example.com");
        let invitee_email = format!("rust-invitee-{owner_id}@example.com");

        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active) \
             VALUES ($1, $2, 'Owner', '!', true)",
        )
        .bind(owner_id)
        .bind(&owner_email)
        .execute(database.pool())
        .await
        .expect("insert profile");

        let team_id = Uuid::new_v4();
        sqlx::query("INSERT INTO team (id, name, features) VALUES ($1, 'Invite Team', '{}')")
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
        .expect("insert owner");

        // A registered invitee who opted out of invite emails.
        let invitee_id = Uuid::new_v4();
        let notifications = Value::map([(Value::kw("email-invites"), Value::kw("none"))]);
        let props = transit::encode(&Value::map([(Value::kw("notifications"), notifications)]));
        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active, props) \
             VALUES ($1, $2, 'Invitee', '!', true, $3::text::jsonb)",
        )
        .bind(invitee_id)
        .bind(&invitee_email)
        .bind(props)
        .execute(database.pool())
        .await
        .expect("insert invitee");

        Self {
            database,
            owner_id,
            team_id,
            invitee_id,
            owner_email,
            invitee_email,
            queue: format!("acme:{}", Uuid::new_v4()),
            now_ms: 1_800_000_000_000_i64,
        }
    }

    fn mail(&self) -> Value {
        Value::map([
            (Value::kw("id"), Value::str("invite-to-team")),
            (Value::kw("to"), Value::str(&self.invitee_email)),
            (Value::kw("subject"), Value::str("You are invited")),
            (Value::kw("body"), Value::str("hello")),
        ])
    }

    fn invitation(&self, role: TeamRole, mail: Option<Value>) -> NewInvitation {
        NewInvitation {
            id: Uuid::new_v4(),
            team_id: self.team_id,
            email: self.invitee_email.clone(),
            role,
            created_by: self.owner_id,
            valid_until_ms: self.now_ms,
            now_ms: self.now_ms,
            mail,
        }
    }

    async fn cleanup(&self) {
        cleanup(
            &self.database,
            self.team_id,
            [self.owner_id, self.invitee_id],
            &self.queue,
            &self.invitee_email,
        )
        .await;
    }
}

async fn check_team_reads(store: &PgInvitationStore, fixture: &Fixture) {
    let permissions = store
        .team_permissions(fixture.owner_id, fixture.team_id)
        .await
        .expect("permissions")
        .expect("owner row");
    assert!(permissions.is_owner);
    assert!(permissions.is_admin);
    assert!(permissions.can_edit);

    let team = store
        .team(fixture.team_id)
        .await
        .expect("team")
        .expect("live team");
    assert_eq!(team.name, "Invite Team");
}

async fn check_opted_out_invitee(store: &PgInvitationStore, fixture: &Fixture) {
    let invitee = store
        .profile_by_email(&fixture.invitee_email)
        .await
        .expect("invitee")
        .expect("profile");
    assert_eq!(invitee.id, fixture.invitee_id);
    assert!(!invitee.is_muted);
    assert!(!invitee.allow_email_invites);
}

async fn upsert_twice(store: &PgInvitationStore, fixture: &Fixture) {
    let first = store
        .upsert_invitations(
            vec![fixture.invitation(TeamRole::Editor, Some(fixture.mail()))],
            &fixture.queue,
        )
        .await
        .expect("first upsert");
    assert_eq!(first.len(), 1);
    assert!(!first[0].recent);

    let details = store
        .invitation(fixture.team_id, &fixture.invitee_email)
        .await
        .expect("invitation")
        .expect("row");
    assert_eq!(details.role, "editor");
    assert_eq!(details.created_by, Some(fixture.owner_id));

    // The second call inside five minutes refreshes the row without mailing.
    let second = store
        .upsert_invitations(
            vec![fixture.invitation(TeamRole::Viewer, Some(fixture.mail()))],
            &fixture.queue,
        )
        .await
        .expect("second upsert");
    assert_eq!(second.len(), 1);
    assert!(second[0].recent);

    let role: String =
        sqlx::query_scalar("SELECT role FROM team_invitation WHERE team_id = $1 AND email_to = $2")
            .bind(fixture.team_id)
            .bind(&fixture.invitee_email)
            .fetch_one(fixture.database.pool())
            .await
            .expect("stored role");
    assert_eq!(role, "viewer");
}

async fn check_single_mail_task(fixture: &Fixture) {
    let tasks: Vec<_> = sqlx::query(
        "SELECT name, priority, max_retries, props::text AS props FROM task \
          WHERE queue = $1 ORDER BY created_at",
    )
    .bind(&fixture.queue)
    .fetch_all(fixture.database.pool())
    .await
    .expect("tasks");
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].get::<String, _>("name"), "sendmail");
    assert_eq!(tasks[0].get::<i16, _>("priority"), 200);
    assert_eq!(tasks[0].get::<i16, _>("max_retries"), 4);
    let stored: String = tasks[0].get("props");
    assert!(stored.contains("invite-to-team"));
}

async fn check_member_emails(store: &PgInvitationStore, fixture: &Fixture) {
    let members = store.member_emails(fixture.team_id).await.expect("members");
    assert!(members.contains(&fixture.owner_email));
    assert!(!members.contains(&fixture.invitee_email));
}

async fn check_email_reports(store: &PgInvitationStore, fixture: &Fixture) {
    let reports = store
        .email_reports(&fixture.invitee_email)
        .await
        .expect("no reports");
    assert!(!reports.bounce);
    assert!(!reports.complaint);

    sqlx::query("INSERT INTO global_complaint_report (email, type) VALUES ($1, 'bounce')")
        .bind(&fixture.invitee_email)
        .execute(fixture.database.pool())
        .await
        .expect("insert bounce");
    let reports = store
        .email_reports(&fixture.invitee_email)
        .await
        .expect("bounce report");
    assert!(reports.bounce);
    assert!(!reports.complaint);
}

async fn cleanup(
    database: &db::Database,
    team_id: Uuid,
    profiles: [Uuid; 2],
    queue: &str,
    invitee_email: &str,
) {
    let mut tx = database.begin().await.expect("cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection TO off")
        .execute(&mut *tx)
        .await
        .expect("disable deletion protection");
    sqlx::query("DELETE FROM task WHERE queue = $1")
        .bind(queue)
        .execute(&mut *tx)
        .await
        .expect("delete tasks");
    sqlx::query("DELETE FROM global_complaint_report WHERE email = $1")
        .bind(invitee_email)
        .execute(&mut *tx)
        .await
        .expect("delete reports");
    sqlx::query("DELETE FROM team_invitation WHERE team_id = $1")
        .bind(team_id)
        .execute(&mut *tx)
        .await
        .expect("delete invitations");
    sqlx::query("DELETE FROM team_profile_rel WHERE team_id = $1")
        .bind(team_id)
        .execute(&mut *tx)
        .await
        .expect("delete relations");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team_id)
        .execute(&mut *tx)
        .await
        .expect("delete team");
    for profile in profiles {
        sqlx::query("DELETE FROM profile WHERE id = $1")
            .bind(profile)
            .execute(&mut *tx)
            .await
            .expect("delete profile");
    }
    tx.commit().await.expect("commit cleanup");
}
