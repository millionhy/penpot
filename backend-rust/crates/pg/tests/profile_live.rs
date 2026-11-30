//! Live settings profile writes for M25.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test profile_live -- --ignored
//! ```

use std::time::Duration;

use pg::{PgProfileSettingsStore, PgTeamStore};
use rpc::commands::profile::ProfileSettingsStore;
use rpc::commands::teams::TeamStore;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

const OLD_PASSWORD: &str = "Penpot-old-123!";
const NEW_PASSWORD: &str = "Penpot-new-456!";

fn database() -> db::Database {
    let url = std::env::var("PENPOT_TEST_DATABASE_URL").expect("PENPOT_TEST_DATABASE_URL");
    let mut options = db::DbOptions::new(url);
    options.max_connections = 2;
    options.min_connections = 0;
    options.acquire_timeout = Duration::from_secs(5);
    db::Database::connect(options).expect("pool")
}

fn error_code(cause: &rpc::errors::Cause) -> Option<&str> {
    cause
        .data()
        .and_then(Value::as_map)
        .and_then(|data| data.get_kw("code"))
        .and_then(Value::as_keyword)
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end settings round trip")]
async fn settings_profile_writes_round_trip() {
    let database = database();
    let id = Uuid::new_v4();
    let email = format!("rust-settings-{id}@example.com");
    let props = transit::encode_verbose(&Value::map([
        (Value::kw("renderer"), Value::kw("svg")),
        (Value::kw("plugins"), Value::str("system")),
    ]));

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active, props) \
         VALUES ($1, $2, $3, $4, true, $5::jsonb)",
    )
    .bind(id)
    .bind(&email)
    .bind("Before")
    .bind(password::derive(OLD_PASSWORD).expect("derive"))
    .bind(props)
    .execute(database.pool())
    .await
    .expect("insert profile");

    let store = PgProfileSettingsStore::new(database.clone());

    let updated = store
        .update_profile(id, "After Name", Some("es".to_owned()), None)
        .await
        .expect("update profile");
    assert_eq!(updated.fullname, "After Name");
    assert_eq!(updated.lang.as_deref(), Some("es"));
    assert_eq!(updated.theme, None);

    let updated = store
        .update_profile(id, "After Name", None, Some("light".to_owned()))
        .await
        .expect("update profile again");
    assert_eq!(updated.lang.as_deref(), Some("es"));
    assert_eq!(updated.theme.as_deref(), Some("light"));

    let row = sqlx::query("SELECT fullname, lang, theme FROM profile WHERE id = $1")
        .bind(id)
        .fetch_one(database.pool())
        .await
        .expect("profile row");
    assert_eq!(row.get::<String, _>("fullname"), "After Name");
    assert_eq!(row.get::<Option<String>, _>("lang").as_deref(), Some("es"));
    assert_eq!(
        row.get::<Option<String>, _>("theme").as_deref(),
        Some("light")
    );

    let merged = store
        .merge_profile_props(
            id,
            Value::map([
                (Value::kw("renderer"), Value::kw("wasm")),
                (Value::kw("mcp-enabled"), Value::Bool(true)),
                // System-managed keys never move through the user writer.
                (Value::kw("plugins"), Value::Nil),
            ]),
            2 * 1024 * 1024,
        )
        .await
        .expect("merge props");
    assert_eq!(
        merged.get_kw("renderer").and_then(Value::as_keyword),
        Some("wasm")
    );
    assert_eq!(
        merged.get_kw("plugins").and_then(Value::as_str),
        Some("system")
    );

    let stored: String = sqlx::query("SELECT props::text AS props FROM profile WHERE id = $1")
        .bind(id)
        .fetch_one(database.pool())
        .await
        .expect("props row")
        .get("props");
    let stored = transit::decode(&stored).expect("stored props");
    assert_eq!(
        stored.get_kw("mcp-enabled"),
        Some(&Value::Bool(true)),
        "props are stored as verbose transit"
    );

    let current = Uuid::new_v4();
    let other = Uuid::new_v4();
    let queue = format!("acme:{}", Uuid::new_v4());
    let now_ms = 1_800_000_000_000_i64;
    let mail = |to: &str, name: &str| {
        Value::map([
            (Value::kw("id"), Value::str("password-changed")),
            (Value::kw("to"), Value::str(to)),
            (Value::kw("subject"), Value::str("Password changed")),
            (Value::kw("body"), Value::str(format!("Hello {name}"))),
        ])
    };
    for session in [current, other] {
        sqlx::query("INSERT INTO http_session_v2 (id, profile_id) VALUES ($1, $2)")
            .bind(session)
            .bind(id)
            .execute(database.pool())
            .await
            .expect("insert session");
    }

    let cause = store
        .change_password(
            id,
            Some("wrong"),
            NEW_PASSWORD,
            Some(current),
            &mail,
            &queue,
            now_ms,
        )
        .await
        .expect_err("wrong old password");
    assert_eq!(error_code(&cause), Some("old-password-not-match"));

    let cause = store
        .change_password(
            id,
            Some(OLD_PASSWORD),
            &email,
            Some(current),
            &mail,
            &queue,
            now_ms,
        )
        .await
        .expect_err("email as password");
    assert_eq!(error_code(&cause), Some("email-as-password"));

    let cause = store
        .change_password(
            id,
            Some(OLD_PASSWORD),
            "shorter1",
            Some(current),
            &mail,
            &queue,
            now_ms,
        )
        .await
        .expect_err("weak password");
    assert_eq!(error_code(&cause), Some("weak-password"));

    let change = store
        .change_password(
            id,
            Some(OLD_PASSWORD),
            NEW_PASSWORD,
            Some(current),
            &mail,
            &queue,
            now_ms,
        )
        .await
        .expect("change password");
    assert_eq!(change.email, email);
    assert_eq!(change.fullname, "After Name");

    let hash: String = sqlx::query("SELECT password FROM profile WHERE id = $1")
        .bind(id)
        .fetch_one(database.pool())
        .await
        .expect("password row")
        .get("password");
    assert!(password::verify(NEW_PASSWORD, &hash).expect("verify"));
    assert!(!password::verify(OLD_PASSWORD, &hash).expect("verify old"));
    let tasks: Vec<(String, String)> =
        sqlx::query_as("SELECT name, props::text FROM task WHERE queue = $1")
            .bind(&queue)
            .fetch_all(database.pool())
            .await
            .expect("tasks");
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].0, "sendmail");
    assert!(tasks[0].1.contains("password-changed"));

    let remaining: Vec<Uuid> = sqlx::query("SELECT id FROM http_session_v2 WHERE profile_id = $1")
        .bind(id)
        .fetch_all(database.pool())
        .await
        .expect("sessions")
        .into_iter()
        .map(|row| row.get("id"))
        .collect();
    assert_eq!(
        remaining,
        vec![current],
        "only the current session survives"
    );

    // An access-token caller has no authenticated session, so the id <> NULL
    // filter removes nothing.
    let token_session = Uuid::new_v4();
    sqlx::query("INSERT INTO http_session_v2 (id, profile_id) VALUES ($1, $2)")
        .bind(token_session)
        .bind(id)
        .execute(database.pool())
        .await
        .expect("insert session");
    store
        .change_password(
            id,
            Some(NEW_PASSWORD),
            NEW_PASSWORD,
            None,
            &mail,
            &queue,
            now_ms,
        )
        .await
        .expect("token password change");
    let count: i64 =
        sqlx::query("SELECT count(*) AS count FROM http_session_v2 WHERE profile_id = $1")
            .bind(id)
            .fetch_one(database.pool())
            .await
            .expect("session count")
            .get("count");
    assert_eq!(count, 2);

    // Penpot guards profile rows with a deletion-protection trigger; the
    // cleanup turns it off for this transaction only.
    let mut tx = database.begin().await.expect("cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection TO off")
        .execute(&mut *tx)
        .await
        .expect("disable deletion protection");
    sqlx::query("DELETE FROM task WHERE queue = $1")
        .bind(&queue)
        .execute(&mut *tx)
        .await
        .expect("delete tasks");
    sqlx::query("DELETE FROM http_session_v2 WHERE profile_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .expect("delete sessions");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .expect("delete profile");
    tx.commit().await.expect("commit cleanup");
    database.close().await;
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end profile deletion")]
async fn delete_profile_checks_owned_teams_and_queues_cleanup() {
    let database = database();
    let owner = Uuid::new_v4();
    let member = Uuid::new_v4();
    let now_ms = 1_800_000_000_000_i64;
    let queue = format!("acme:{}", Uuid::new_v4());

    for (id, label) in [(owner, "Owner"), (member, "Member")] {
        let email = format!("rust-delete-profile-{id}@example.com");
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
    let team = teams
        .create_team(owner, "Owned", &[], false, now_ms)
        .await
        .expect("create team");
    let profiles = PgProfileSettingsStore::new(database.clone());
    for session in [Uuid::new_v4(), Uuid::new_v4()] {
        sqlx::query("INSERT INTO http_session_v2 (id, profile_id) VALUES ($1, $2)")
            .bind(session)
            .bind(owner)
            .execute(database.pool())
            .await
            .expect("insert session");
    }

    let team_rows = profiles.owned_teams(owner).await.expect("owned teams");
    assert_eq!(team_rows.len(), 1);
    assert_eq!(team_rows[0].id, team.id);
    assert_eq!(team_rows[0].participants, 0);

    sqlx::query(
        "INSERT INTO team_profile_rel (team_id, profile_id, is_owner, is_admin, can_edit) \
         VALUES ($1, $2, false, false, false)",
    )
    .bind(team.id)
    .bind(member)
    .execute(database.pool())
    .await
    .expect("insert member");

    let cause = profiles
        .delete_profile(owner, now_ms, now_ms, &queue)
        .await
        .expect_err("owned team has another member");
    assert_eq!(error_code(&cause), Some("owner-teams-with-people"));
    let deleted: bool =
        sqlx::query_scalar("SELECT deleted_at IS NOT NULL FROM profile WHERE id = $1")
            .bind(owner)
            .fetch_one(database.pool())
            .await
            .expect("profile state");
    assert!(!deleted);

    sqlx::query("DELETE FROM team_profile_rel WHERE team_id = $1 AND profile_id = $2")
        .bind(team.id)
        .bind(member)
        .execute(database.pool())
        .await
        .expect("delete member");

    profiles
        .delete_profile(owner, now_ms, now_ms, &queue)
        .await
        .expect("delete profile");
    let deleted: bool =
        sqlx::query_scalar("SELECT deleted_at IS NOT NULL FROM profile WHERE id = $1")
            .bind(owner)
            .fetch_one(database.pool())
            .await
            .expect("deleted profile");
    assert!(deleted);

    let tasks: Vec<(String, String)> =
        sqlx::query_as("SELECT name, props::text FROM task WHERE queue = $1")
            .bind(&queue)
            .fetch_all(database.pool())
            .await
            .expect("tasks");
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].0, "delete-object");
    assert!(tasks[0].1.contains(&owner.to_string()));

    let sessions: i64 =
        sqlx::query_scalar("SELECT count(*) FROM http_session_v2 WHERE profile_id = $1")
            .bind(owner)
            .fetch_one(database.pool())
            .await
            .expect("session count");
    assert_eq!(sessions, 0);

    let mut tx = database.begin().await.expect("cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection TO off")
        .execute(&mut *tx)
        .await
        .expect("disable deletion protection");
    sqlx::query("DELETE FROM task WHERE queue = $1")
        .bind(&queue)
        .execute(&mut *tx)
        .await
        .expect("delete tasks");
    sqlx::query("DELETE FROM http_session_v2 WHERE profile_id = $1")
        .bind(owner)
        .execute(&mut *tx)
        .await
        .expect("delete sessions");
    sqlx::query(
        "DELETE FROM project_profile_rel \
          WHERE project_id IN (SELECT id FROM project WHERE team_id = $1)",
    )
    .bind(team.id)
    .execute(&mut *tx)
    .await
    .expect("delete project relations");
    sqlx::query("DELETE FROM team_profile_rel WHERE team_id = $1")
        .bind(team.id)
        .execute(&mut *tx)
        .await
        .expect("delete team relations");
    sqlx::query("DELETE FROM project WHERE team_id = $1")
        .bind(team.id)
        .execute(&mut *tx)
        .await
        .expect("delete projects");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team.id)
        .execute(&mut *tx)
        .await
        .expect("delete team");
    for profile in [owner, member] {
        sqlx::query("DELETE FROM profile WHERE id = $1")
            .bind(profile)
            .execute(&mut *tx)
            .await
            .expect("delete profile");
    }
    tx.commit().await.expect("commit cleanup");
    database.close().await;
}
