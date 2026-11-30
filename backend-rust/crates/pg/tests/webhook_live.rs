//! Live `webhook` settings round trip for M27.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test webhook_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgWebhookSettingsStore;
use rpc::commands::webhooks::{NewWebhook, WebhookSettingsStore, MAX_HOOKS_FOR_TEAM};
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
#[allow(clippy::too_many_lines, reason = "one end-to-end webhook round trip")]
async fn webhooks_round_trip() {
    let database = database();
    let profile_id = Uuid::new_v4();
    let team_id = Uuid::new_v4();
    let email = format!("rust-webhooks-{profile_id}@example.com");

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Webhooks', '!', true)",
    )
    .bind(profile_id)
    .bind(&email)
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'Rust Webhooks')")
        .bind(team_id)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query(
        "INSERT INTO team_profile_rel (team_id, profile_id, is_owner, is_admin, can_edit) \
         VALUES ($1, $2, true, false, false)",
    )
    .bind(team_id)
    .bind(profile_id)
    .execute(database.pool())
    .await
    .expect("insert team relation");

    let store = PgWebhookSettingsStore::new(database.clone());
    assert_eq!(store.count_for_team(team_id).await.expect("empty count"), 0);
    assert!(store
        .webhooks_for_team(team_id)
        .await
        .expect("empty list")
        .is_empty());
    assert_eq!(MAX_HOOKS_FOR_TEAM, 8);

    // Insert out of order; the list must come back ordered by `uri`.
    let second = store
        .create_webhook(NewWebhook {
            id: Uuid::new_v4(),
            team_id,
            profile_id,
            uri: "https://b.test/hook".to_owned(),
            mtype: "application/transit+json".to_owned(),
            is_active: Some(false),
        })
        .await
        .expect("create second");
    let first = store
        .create_webhook(NewWebhook {
            id: Uuid::new_v4(),
            team_id,
            profile_id,
            uri: "https://a.test/hook".to_owned(),
            mtype: "application/json".to_owned(),
            is_active: Some(true),
        })
        .await
        .expect("create first");

    assert_eq!(first.team_id, team_id);
    assert_eq!(first.profile_id, Some(profile_id));
    assert_eq!(first.is_active, Some(true));
    assert_eq!(first.error_code, None);
    assert_eq!(first.error_count, Some(0));
    assert_eq!(first.secret_key, None);
    assert!(first.created_at_ms > 0);
    assert_eq!(first.created_at_ms, first.updated_at_ms);

    assert_eq!(store.count_for_team(team_id).await.expect("count"), 2);
    let rows = store.webhooks_for_team(team_id).await.expect("list rows");
    assert_eq!(
        rows.iter().map(|row| row.uri.clone()).collect::<Vec<_>>(),
        vec![
            "https://a.test/hook".to_owned(),
            "https://b.test/hook".to_owned()
        ]
    );
    assert_eq!(rows[0].id, first.id);
    assert_eq!(rows[0].mtype, "application/json");
    assert_eq!(rows[0].profile_id, Some(profile_id));
    assert_eq!(rows[1].id, second.id);
    assert_eq!(rows[1].is_active, Some(false));

    let loaded = store
        .webhook(first.id)
        .await
        .expect("read one")
        .expect("row exists");
    assert_eq!(loaded, first);
    assert!(store
        .webhook(Uuid::new_v4())
        .await
        .expect("read missing")
        .is_none());

    // Seed a delivery failure so the update has something to clear.
    sqlx::query("UPDATE webhook SET error_code = 'timeout', error_count = 2 WHERE id = $1")
        .bind(first.id)
        .execute(database.pool())
        .await
        .expect("seed error fields");

    let updated = store
        .update_webhook(
            first.id,
            "https://c.test/hook",
            "application/transit+json",
            false,
        )
        .await
        .expect("update")
        .expect("row exists");
    assert_eq!(updated.uri, "https://c.test/hook");
    assert_eq!(updated.mtype, "application/transit+json");
    assert_eq!(updated.is_active, Some(false));
    assert_eq!(updated.error_code, None);
    assert_eq!(updated.error_count, Some(0));
    assert_eq!(
        updated.updated_at_ms, first.updated_at_ms,
        "the update leaves updated_at alone, like the Clojure command"
    );
    assert!(store
        .update_webhook(Uuid::new_v4(), "https://x.test", "application/json", true)
        .await
        .expect("update missing")
        .is_none());

    assert!(store.delete_webhook(second.id).await.expect("delete"));
    assert!(!store.delete_webhook(second.id).await.expect("redelete"));
    assert!(store
        .webhook(second.id)
        .await
        .expect("read deleted")
        .is_none());
    let remaining = store
        .webhooks_for_team(team_id)
        .await
        .expect("list remaining");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, first.id);
    assert_eq!(remaining[0].uri, "https://c.test/hook");

    // Penpot guards profile rows with a deletion-protection trigger; the
    // cleanup turns it off for this transaction only.
    let mut tx = database.begin().await.expect("cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection TO off")
        .execute(&mut *tx)
        .await
        .expect("disable deletion protection");
    for (table, column, id) in [
        ("webhook", "team_id", team_id),
        ("team_profile_rel", "team_id", team_id),
        ("team", "id", team_id),
        ("profile", "id", profile_id),
    ] {
        let sql = format!("DELETE FROM {table} WHERE {column} = $1");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .execute(&mut *tx)
            .await
            .unwrap_or_else(|error| panic!("delete {table}: {error}"));
    }
    tx.commit().await.expect("commit cleanup");
}
