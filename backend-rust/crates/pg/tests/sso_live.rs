//! Live public SSO provider lookup for M55.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test sso_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgProfileStore;
use rpc::commands::sso::SsoStore;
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
async fn provider_for_domain_reads_disabled_rows_and_ignores_other_domains() {
    let database = database();
    let id = Uuid::new_v4();
    let domain = format!("rust-sso-{id}.test");

    sqlx::query(
        "INSERT INTO sso_provider \
             (id, is_enabled, type, domain, client_id, client_secret, base_uri) \
         VALUES ($1, false, 'oidc', $2, 'client', 'secret', 'https://idp.test')",
    )
    .bind(id)
    .bind(&domain)
    .execute(database.pool())
    .await
    .expect("insert provider");

    let store = PgProfileStore::new(database.clone());
    assert_eq!(
        store
            .provider_for_domain(&domain)
            .await
            .expect("provider lookup"),
        Some(id)
    );
    assert_eq!(
        store
            .provider_for_domain("rust-sso-unknown.test")
            .await
            .expect("missing lookup"),
        None
    );

    sqlx::query("DELETE FROM sso_provider WHERE id = $1")
        .bind(id)
        .execute(database.pool())
        .await
        .expect("delete provider");
}
