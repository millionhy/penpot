//! Live `sql:get-profiles-by-emails` read for M112.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test nitrate_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgNitrateProfiles;
use rpc::commands::nitrate::NitrateProfileStore;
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
async fn profile_ids_by_emails_skip_deleted_profiles() {
    let database = database();
    let live = Uuid::new_v4();
    let deleted = Uuid::new_v4();
    let live_email = format!("rust-nitrate-{live}@example.com");
    let deleted_email = format!("rust-nitrate-{deleted}@example.com");

    for (id, email, deleted_at) in [
        (live, &live_email, None),
        (deleted, &deleted_email, Some("2026-01-01T00:00:00Z")),
    ] {
        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active, deleted_at) \
             VALUES ($1, $2, $3, '!', true, \
                     $4::timestamptz)",
        )
        .bind(id)
        .bind(email)
        .bind("Nitrate")
        .bind(deleted_at)
        .execute(database.pool())
        .await
        .expect("insert profile");
    }

    let profiles = PgNitrateProfiles::new(database.clone());
    let rows = profiles
        .profile_ids_by_emails(&[live_email.clone(), deleted_email.clone()])
        .await
        .expect("rows");
    assert_eq!(rows, vec![(live_email, live)]);

    sqlx::query("DELETE FROM profile WHERE id = ANY($1)")
        .bind(&[live, deleted][..])
        .execute(database.pool())
        .await
        .expect("cleanup");
}
