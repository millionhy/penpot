//! Live check for the `create-demo-profile` transaction of M108.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test demo_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgDemoProfiles;
use rpc::commands::demo::{DemoStore, NewDemoProfile};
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
async fn creates_the_profile_with_defaults_and_schedules_the_purge() {
    let database = database();
    let profile_id = Uuid::new_v4();
    let email = format!("demo-{profile_id}@demo.example.com");
    let now_ms = 1_800_000_000_000_i64;
    let delay_ms = 3_600_000_i64;
    let queue = format!("acme:{}", Uuid::new_v4());
    let features = vec!["variants/v1".to_owned()];

    PgDemoProfiles::new(database.clone(), features.clone())
        .create_demo_profile(
            NewDemoProfile {
                id: profile_id,
                email: email.clone(),
                fullname: format!("Demo User {profile_id}"),
                password_hash: "argon2".to_owned(),
                props: Value::map([
                    (Value::kw("onboarding-viewed"), Value::Bool(true)),
                    (Value::kw("renderer"), Value::kw("wasm")),
                ]),
                is_active: true,
                is_demo: true,
            },
            delay_ms,
            now_ms,
            &queue,
        )
        .await
        .expect("create demo profile");

    let profile = sqlx::query(
        "SELECT email, password, is_active, is_demo, props::text AS props, \
                default_team_id, default_project_id \
           FROM profile WHERE id = $1",
    )
    .bind(profile_id)
    .fetch_one(database.pool())
    .await
    .expect("profile row");
    assert_eq!(profile.get::<String, _>("email"), email);
    assert_eq!(profile.get::<String, _>("password"), "argon2");
    assert!(profile.get::<bool, _>("is_active"));
    assert!(profile.get::<bool, _>("is_demo"));
    assert!(profile.get::<String, _>("props").contains("renderer"));
    let team_id: Uuid = profile.get("default_team_id");
    let project_id: Uuid = profile.get("default_project_id");

    let team = sqlx::query("SELECT name, features, is_default FROM team WHERE id = $1")
        .bind(team_id)
        .fetch_one(database.pool())
        .await
        .expect("team row");
    assert_eq!(team.get::<String, _>("name"), "Default");
    assert_eq!(team.get::<Vec<String>, _>("features"), features);
    assert!(team.get::<bool, _>("is_default"));

    let owner = sqlx::query(
        "SELECT is_owner, is_admin, can_edit FROM team_profile_rel \
          WHERE team_id = $1 AND profile_id = $2",
    )
    .bind(team_id)
    .bind(profile_id)
    .fetch_one(database.pool())
    .await
    .expect("team owner row");
    assert!(owner.get::<bool, _>("is_owner"));
    assert!(owner.get::<bool, _>("is_admin"));
    assert!(owner.get::<bool, _>("can_edit"));

    let project = sqlx::query("SELECT name, is_default FROM project WHERE id = $1")
        .bind(project_id)
        .fetch_one(database.pool())
        .await
        .expect("project row");
    assert_eq!(project.get::<String, _>("name"), "Drafts");
    assert!(project.get::<bool, _>("is_default"));

    let project_owner = sqlx::query(
        "SELECT is_owner, is_admin, can_edit FROM project_profile_rel \
          WHERE project_id = $1 AND profile_id = $2",
    )
    .bind(project_id)
    .bind(profile_id)
    .fetch_one(database.pool())
    .await
    .expect("project owner row");
    assert!(project_owner.get::<bool, _>("is_owner"));
    assert!(project_owner.get::<bool, _>("is_admin"));
    assert!(project_owner.get::<bool, _>("can_edit"));

    let task = sqlx::query(
        "SELECT name, props::text AS props, priority, max_retries, \
                (extract(epoch FROM scheduled_at) * 1000)::bigint AS scheduled_ms \
           FROM task WHERE queue = $1",
    )
    .bind(&queue)
    .fetch_one(database.pool())
    .await
    .expect("purge task");
    assert_eq!(task.get::<String, _>("name"), "demo-purge");
    assert!(task
        .get::<String, _>("props")
        .contains(&profile_id.to_string()));
    assert_eq!(task.get::<i16, _>("priority"), 100);
    assert_eq!(task.get::<i16, _>("max_retries"), 3);
    assert_eq!(task.get::<i64, _>("scheduled_ms"), now_ms + delay_ms);

    cleanup(&database, profile_id, team_id, project_id, &queue).await;
}

async fn cleanup(
    database: &db::Database,
    profile_id: Uuid,
    team_id: Uuid,
    project_id: Uuid,
    queue: &str,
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
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile_id)
        .execute(&mut *tx)
        .await
        .expect("delete profile");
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
