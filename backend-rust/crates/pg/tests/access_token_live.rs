//! Live `access_token` round trip for M26.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test access_token_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgAccessTokenSettingsStore;
use rpc::commands::access_token::{AccessTokenSettingsStore, NewAccessToken, MCP_TOKEN_TYPE};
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
#[allow(clippy::too_many_lines, reason = "one end-to-end token round trip")]
async fn access_tokens_round_trip() {
    let database = database();
    let profile_id = Uuid::new_v4();
    let email = format!("rust-tokens-{profile_id}@example.com");
    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Tokens', '!', true)",
    )
    .bind(profile_id)
    .bind(&email)
    .execute(database.pool())
    .await
    .expect("insert profile");

    let store = PgAccessTokenSettingsStore::new(database.clone());
    let now = 1_700_000_000_000;

    let personal = store
        .create_token(NewAccessToken {
            id: Uuid::new_v4(),
            profile_id,
            name: "Personal".to_owned(),
            token: "personal-token".to_owned(),
            token_type: None,
            created_at_ms: now,
            expires_at_ms: Some(now + 720 * 3_600_000),
        })
        .await
        .expect("create personal token");
    assert_eq!(personal.token_type, None);
    assert_eq!(personal.created_at_ms, now);
    assert_eq!(personal.expires_at_ms, Some(now + 720 * 3_600_000));

    let first_mcp = store
        .create_token(NewAccessToken {
            id: Uuid::new_v4(),
            profile_id,
            name: "MCP key".to_owned(),
            token: "mcp-one".to_owned(),
            token_type: Some(MCP_TOKEN_TYPE.to_owned()),
            created_at_ms: now + 1,
            expires_at_ms: None,
        })
        .await
        .expect("create first mcp token");
    let second_mcp = store
        .create_token(NewAccessToken {
            id: Uuid::new_v4(),
            profile_id,
            name: "MCP key".to_owned(),
            token: "mcp-two".to_owned(),
            token_type: Some(MCP_TOKEN_TYPE.to_owned()),
            created_at_ms: now + 2,
            expires_at_ms: None,
        })
        .await
        .expect("create second mcp token");

    let rows = store.list_tokens(profile_id).await.expect("list tokens");
    let ids = rows.iter().map(|row| row.id).collect::<Vec<_>>();
    assert_eq!(ids, vec![personal.id, second_mcp.id]);
    assert!(
        !ids.contains(&first_mcp.id),
        "the older MCP key was deleted in the same transaction"
    );
    assert_eq!(
        rows.iter()
            .find(|row| row.id == second_mcp.id)
            .and_then(|row| row.token_type.as_deref()),
        Some(MCP_TOKEN_TYPE)
    );

    let perms: Option<Vec<String>> = sqlx::query("SELECT perms FROM access_token WHERE id = $1")
        .bind(personal.id)
        .fetch_one(database.pool())
        .await
        .expect("perms row")
        .try_get("perms")
        .expect("perms");
    assert_eq!(perms, Some(Vec::new()));

    store
        .delete_token(Uuid::new_v4(), personal.id)
        .await
        .expect("delete with another profile");
    assert!(
        store
            .list_tokens(profile_id)
            .await
            .expect("list after wrong delete")
            .iter()
            .any(|row| row.id == personal.id),
        "delete is scoped by profile"
    );

    store
        .delete_token(profile_id, personal.id)
        .await
        .expect("delete personal token");
    assert!(!store
        .list_tokens(profile_id)
        .await
        .expect("list after delete")
        .iter()
        .any(|row| row.id == personal.id));

    // Penpot guards profile rows with a deletion-protection trigger; the
    // cleanup turns it off for this transaction only.
    let mut tx = database.begin().await.expect("cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection TO off")
        .execute(&mut *tx)
        .await
        .expect("disable deletion protection");
    sqlx::query("DELETE FROM access_token WHERE profile_id = $1")
        .bind(profile_id)
        .execute(&mut *tx)
        .await
        .expect("delete tokens");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile_id)
        .execute(&mut *tx)
        .await
        .expect("delete profile");
    tx.commit().await.expect("commit cleanup");
}
