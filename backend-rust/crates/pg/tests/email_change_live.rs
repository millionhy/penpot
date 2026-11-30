//! Live email-change reads and writes for M33.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test email_change_live -- --ignored
//! ```

use std::time::Duration;

use pg::{PgEmailChangeStore, PgVerifyTokenStore};
use rpc::commands::email_change::EmailChangeStore;
use rpc::commands::verify_token::VerifyTokenStore;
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
async fn email_change_round_trip() {
    let fixture = Fixture::new().await;
    let store = PgEmailChangeStore::new(fixture.database.clone());
    let week_ms = 7 * 24 * 60 * 60 * 1000;

    let candidate = store
        .candidate(fixture.profile_id, week_ms, week_ms)
        .await
        .expect("candidate")
        .expect("profile");
    assert_eq!(candidate.id, fixture.profile_id);
    assert_eq!(candidate.email, fixture.email);
    assert_eq!(candidate.fullname, "Email Change");
    assert!(!candidate.is_muted);
    assert!(candidate.current_email_reports.bounce);
    assert!(!candidate.current_email_reports.complaint);
    assert_eq!(candidate.profile_bounces, 1);
    assert_eq!(candidate.profile_complaints, 2);

    assert!(!store
        .email_taken(&fixture.target_email)
        .await
        .expect("target address"));
    assert!(store
        .email_taken(&fixture.taken_email)
        .await
        .expect("taken address"));

    let reports = store
        .email_reports(&fixture.target_email)
        .await
        .expect("target reports");
    assert!(!reports.bounce);
    assert!(reports.complaint);

    store
        .queue_mail(fixture.mail("change-email"), &fixture.queue, fixture.now_ms)
        .await
        .expect("queue mail");
    let tasks: i64 = sqlx::query_scalar("SELECT count(*) FROM task WHERE queue = $1")
        .bind(&fixture.queue)
        .fetch_one(fixture.database.pool())
        .await
        .expect("task count");
    assert_eq!(tasks, 1);
    let props: String = sqlx::query_scalar("SELECT props::text FROM task WHERE queue = $1")
        .bind(&fixture.queue)
        .fetch_one(fixture.database.pool())
        .await
        .expect("task props");
    assert!(props.contains("change-email"));

    store
        .change_immediately(fixture.profile_id, &fixture.target_email)
        .await
        .expect("immediate change");
    assert_eq!(
        profile_email(fixture.database.pool(), fixture.profile_id).await,
        fixture.target_email
    );

    store
        .change_immediately(fixture.profile_id, &fixture.taken_email)
        .await
        .expect_err("taken address must fail");
    assert_eq!(
        profile_email(fixture.database.pool(), fixture.profile_id).await,
        fixture.target_email
    );

    let verify = PgVerifyTokenStore::new(fixture.database.clone());
    let verified_email = format!("rust-email-verified-{}@example.com", Uuid::new_v4());
    assert!(verify
        .change_email(fixture.profile_id, &verified_email)
        .await
        .expect("verify change"));
    assert_eq!(
        profile_email(fixture.database.pool(), fixture.profile_id).await,
        verified_email
    );

    // The Clojure lookup includes the profile itself, so replaying the same
    // successful link reports the address as already taken.
    verify
        .change_email(fixture.profile_id, &verified_email)
        .await
        .expect_err("repeated link must fail");
    assert!(!verify
        .change_email(Uuid::new_v4(), "missing@example.com")
        .await
        .expect("missing profile"));

    fixture.cleanup().await;
}

async fn profile_email(pool: &sqlx::PgPool, profile_id: Uuid) -> String {
    sqlx::query_scalar("SELECT email FROM profile WHERE id = $1")
        .bind(profile_id)
        .fetch_one(pool)
        .await
        .expect("profile email")
}

struct Fixture {
    database: db::Database,
    profile_id: Uuid,
    other_id: Uuid,
    email: String,
    target_email: String,
    taken_email: String,
    queue: String,
    now_ms: i64,
}

impl Fixture {
    async fn new() -> Self {
        let database = database();
        let profile_id = Uuid::new_v4();
        let other_id = Uuid::new_v4();
        let suffix = Uuid::new_v4();
        let email = format!("rust-email-current-{suffix}@example.com");
        let target_email = format!("rust-email-target-{suffix}@example.com");
        let taken_email = format!("rust-email-taken-{suffix}@example.com");
        let now_ms = 1_800_000_000_000_i64;

        for (id, address) in [
            (profile_id, email.as_str()),
            (other_id, taken_email.as_str()),
        ] {
            sqlx::query(
                "INSERT INTO profile (id, email, fullname, password, is_active) \
                 VALUES ($1, $2, 'Email Change', '!', true)",
            )
            .bind(id)
            .bind(address)
            .execute(database.pool())
            .await
            .expect("insert profile");
        }

        for (kind, seconds) in [("complaint", 1), ("complaint", 2), ("bounce", 3)] {
            sqlx::query(
                "INSERT INTO profile_complaint_report (profile_id, created_at, type) \
                 VALUES ($1, now() - $2::integer * interval '1 second', $3)",
            )
            .bind(profile_id)
            .bind(seconds)
            .bind(kind)
            .execute(database.pool())
            .await
            .expect("insert profile report");
        }
        sqlx::query("INSERT INTO global_complaint_report (email, type) VALUES ($1, 'bounce')")
            .bind(&email)
            .execute(database.pool())
            .await
            .expect("insert current global report");
        sqlx::query("INSERT INTO global_complaint_report (email, type) VALUES ($1, 'complaint')")
            .bind(&target_email)
            .execute(database.pool())
            .await
            .expect("insert target global report");

        Self {
            database,
            profile_id,
            other_id,
            email,
            target_email,
            taken_email,
            queue: format!("acme:{}", Uuid::new_v4()),
            now_ms,
        }
    }

    fn mail(&self, id: &str) -> Value {
        Value::map([
            (Value::kw("id"), Value::str(id)),
            (Value::kw("to"), Value::str(&self.email)),
            (Value::kw("subject"), Value::str("Mail")),
            (Value::kw("body"), Value::str("hello")),
        ])
    }

    async fn cleanup(&self) {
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
        sqlx::query("DELETE FROM profile_complaint_report WHERE profile_id = $1")
            .bind(self.profile_id)
            .execute(&mut *tx)
            .await
            .expect("delete profile reports");
        sqlx::query("DELETE FROM global_complaint_report WHERE email = ANY($1)")
            .bind([
                self.email.clone(),
                self.target_email.clone(),
                self.taken_email.clone(),
            ])
            .execute(&mut *tx)
            .await
            .expect("delete global reports");
        sqlx::query("DELETE FROM profile WHERE id = ANY($1)")
            .bind([self.profile_id, self.other_id])
            .execute(&mut *tx)
            .await
            .expect("delete profiles");
        tx.commit().await.expect("commit cleanup");
    }
}
