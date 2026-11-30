//! Live password-recovery reads and writes for M32.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test recovery_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgRecoveryStore;
use rpc::commands::recovery::RecoveryStore;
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
async fn recovery_round_trip() {
    let fixture = Fixture::new().await;
    let store = PgRecoveryStore::new(fixture.database.clone());
    let week_ms = 7 * 24 * 60 * 60 * 1000;

    let missing = store
        .candidate("missing@example.com", week_ms, week_ms)
        .await
        .expect("missing candidate");
    assert!(missing.is_none());

    let candidate = store
        .candidate(&fixture.email, week_ms, week_ms)
        .await
        .expect("candidate")
        .expect("profile");
    assert_eq!(candidate.profile.id, fixture.profile_id);
    assert!(!candidate.profile.is_active);
    assert!(!candidate.global_reports.bounce);
    assert!(!candidate.global_reports.complaint);
    assert_eq!(candidate.profile_bounces, 1);
    assert_eq!(candidate.profile_complaints, 2);

    let identity = store
        .identity(fixture.profile_id)
        .await
        .expect("identity")
        .expect("profile");
    assert_eq!(identity.email, fixture.email);
    assert_eq!(identity.fullname, "Recovery Profile");

    store
        .queue_recovery(
            fixture.profile_id,
            fixture.mail("password-recovery"),
            &fixture.queue,
            fixture.now_ms,
        )
        .await
        .expect("queue recovery");
    let modified_at: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM modified_at) * 1000)::bigint \
           FROM profile WHERE id = $1",
    )
    .bind(fixture.profile_id)
    .fetch_one(fixture.database.pool())
    .await
    .expect("modified_at");
    assert!(modified_at >= fixture.now_ms - 1);

    let new_hash = "argon2id$00112233445566778899aabbccddeeff$32768$3$2$";
    store
        .reset_password(
            fixture.profile_id,
            new_hash,
            fixture.mail("password-changed"),
            &fixture.queue,
            fixture.now_ms + 1_000,
        )
        .await
        .expect("reset password");
    let row = sqlx::query("SELECT password, is_active FROM profile WHERE id = $1")
        .bind(fixture.profile_id)
        .fetch_one(fixture.database.pool())
        .await
        .expect("profile row");
    assert_eq!(row.get::<String, _>("password"), new_hash);
    assert!(row.get::<bool, _>("is_active"));

    let tasks = fixture.tasks().await;
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].get::<String, _>("name"), "sendmail");
    assert!(tasks[0]
        .get::<String, _>("props")
        .contains("password-recovery"));
    assert_eq!(tasks[1].get::<String, _>("name"), "sendmail");
    assert!(tasks[1]
        .get::<String, _>("props")
        .contains("password-changed"));

    fixture.cleanup().await;
}

struct Fixture {
    database: db::Database,
    profile_id: Uuid,
    email: String,
    queue: String,
    now_ms: i64,
}

impl Fixture {
    async fn new() -> Self {
        let database = database();
        let profile_id = Uuid::new_v4();
        let suffix = Uuid::new_v4();
        let email = format!("rust-recovery-{suffix}@example.com");
        let now_ms = 1_800_000_000_000_i64;
        let old_ms = now_ms - 60 * 60 * 1000;

        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active, modified_at) \
             VALUES ($1, $2, 'Recovery Profile', '!', false, \
                     to_timestamp($3::bigint::double precision / 1000.0))",
        )
        .bind(profile_id)
        .bind(&email)
        .bind(old_ms)
        .execute(database.pool())
        .await
        .expect("insert profile");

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

        Self {
            database,
            profile_id,
            email,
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
            .expect("delete reports");
        sqlx::query("DELETE FROM profile WHERE id = $1")
            .bind(self.profile_id)
            .execute(&mut *tx)
            .await
            .expect("delete profile");
        tx.commit().await.expect("commit cleanup");
    }
}
