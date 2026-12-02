//! Live management reads for M123.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test management_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgProfileStore;
use rpc::commands::management::ManagementStore;
use sqlx::Row;
use uuid::Uuid;

const LIVE_HASH: &str = "$argon2id$v=19$m=16,t=2,p=1$c29tZXNhbHQ$Z2VuZXJhdGVk";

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
#[allow(clippy::too_many_lines, reason = "one fixture walks the read path")]
async fn management_reads_see_live_teams_files_and_members() {
    let database = database();
    let pool = database.pool();
    let owner = Uuid::new_v4();
    let member = Uuid::new_v4();
    let team = Uuid::new_v4();
    let default_team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let file = Uuid::new_v4();

    for (id, email, name) in [
        (owner, format!("owner-{owner}@example.com"), "Rust Owner"),
        (
            member,
            format!("member-{member}@example.com"),
            "Rust Member",
        ),
    ] {
        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active) \
             VALUES ($1, $2, $3, $4, true)",
        )
        .bind(id)
        .bind(email)
        .bind(name)
        .bind(LIVE_HASH)
        .execute(pool)
        .await
        .expect("insert profile");
    }

    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'Rust Managed')")
        .bind(team)
        .execute(pool)
        .await
        .expect("insert team");
    sqlx::query(
        "INSERT INTO team (id, name, is_default) \
         VALUES ($1, 'Personal Projects', true)",
    )
    .bind(default_team)
    .execute(pool)
    .await
    .expect("insert default team");
    sqlx::query(
        "INSERT INTO team_profile_rel (team_id, profile_id, is_owner, is_admin, can_edit) \
         VALUES ($1, $2, true, true, true), ($1, $3, false, false, true), \
                ($4, $2, true, true, true)",
    )
    .bind(team)
    .bind(owner)
    .bind(member)
    .bind(default_team)
    .execute(pool)
    .await
    .expect("insert rels");
    sqlx::query("INSERT INTO project (id, team_id, name) VALUES ($1, $2, 'Drafts')")
        .bind(project)
        .bind(team)
        .execute(pool)
        .await
        .expect("insert project");
    sqlx::query(
        "INSERT INTO file (id, project_id, name, revn, vern) \
         VALUES ($1, $2, 'Landing', 1, 0)",
    )
    .bind(file)
    .bind(project)
    .execute(pool)
    .await
    .expect("insert file");

    let store = PgProfileStore::new(database.clone());

    let teams = store
        .teams_summary(&[team, default_team])
        .await
        .expect("teams");
    assert_eq!(teams.len(), 2);
    assert!(teams.iter().any(|row| row.id == team && !row.is_default));
    assert!(teams
        .iter()
        .any(|row| row.id == default_team && row.is_default));

    assert_eq!(
        store
            .teams_files_count(&[team, default_team])
            .await
            .expect("count"),
        1
    );

    let managed = store.managed_profiles(owner).await.expect("managed");
    assert_eq!(managed.len(), 1);
    assert_eq!(managed[0].id, member);

    let counts = store
        .organization_member_team_counts(&[team, default_team])
        .await
        .expect("counts");
    let owner_count = counts
        .iter()
        .find(|row| row.profile_id == owner)
        .expect("owner row");
    assert_eq!(owner_count.team_count, 1, "the default team is excluded");

    for (sql, id) in [
        ("DELETE FROM file WHERE id = $1", file),
        ("DELETE FROM project WHERE id = $1", project),
        ("DELETE FROM team_profile_rel WHERE team_id = $1", team),
        (
            "DELETE FROM team_profile_rel WHERE team_id = $1",
            default_team,
        ),
        ("DELETE FROM team WHERE id = $1", team),
        ("DELETE FROM team WHERE id = $1", default_team),
        ("DELETE FROM profile WHERE id = $1", member),
        ("DELETE FROM profile WHERE id = $1", owner),
    ] {
        let _ = sqlx::query(sql).bind(id).execute(pool).await;
    }
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn update_theme_writes_the_column_and_reports_a_missing_row() {
    let database = database();
    let pool = database.pool();
    let profile = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Rust Theme', $3, true)",
    )
    .bind(profile)
    .bind(format!("theme-{profile}@example.com"))
    .bind(LIVE_HASH)
    .execute(pool)
    .await
    .expect("insert profile");

    let store = PgProfileStore::new(database.clone());
    store.update_theme(profile, "dark").await.expect("update");
    let theme: Option<String> = sqlx::query("SELECT theme FROM profile WHERE id = $1")
        .bind(profile)
        .fetch_one(pool)
        .await
        .expect("read theme")
        .try_get("theme")
        .expect("theme column");
    assert_eq!(theme.as_deref(), Some("dark"));

    let error = store
        .update_theme(Uuid::new_v4(), "dark")
        .await
        .expect_err("missing profile");
    assert_eq!(
        error
            .data()
            .and_then(|data| data.get_kw("code"))
            .and_then(transit::Value::as_keyword),
        Some("object-not-found")
    );

    let _ = sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile)
        .execute(pool)
        .await;
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn non_member_invitations_read_live_emails_and_delete_them() {
    let database = database();
    let pool = database.pool();
    let owner = Uuid::new_v4();
    let member = Uuid::new_v4();
    let team = Uuid::new_v4();
    let member_email = format!("member-{member}@example.com");

    for (id, email) in [
        (owner, format!("owner-{owner}@example.com")),
        (member, member_email.clone()),
    ] {
        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active) \
             VALUES ($1, $2, 'Rust Invitation', $3, true)",
        )
        .bind(id)
        .bind(email)
        .bind(LIVE_HASH)
        .execute(pool)
        .await
        .expect("insert profile");
    }
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'Rust Invitations')")
        .bind(team)
        .execute(pool)
        .await
        .expect("insert team");
    for email in [member_email.as_str(), "external@example.com"] {
        sqlx::query(
            "INSERT INTO team_invitation (team_id, email_to, role, valid_until) \
             VALUES ($1, $2, 'editor', now() + interval '1 hour')",
        )
        .bind(team)
        .bind(email)
        .execute(pool)
        .await
        .expect("insert invitation");
    }

    let store = PgProfileStore::new(database.clone());
    assert_eq!(
        store.profile_emails(&[member]).await.expect("member email"),
        vec![member_email.clone()]
    );
    assert!(store
        .non_member_invitation_exists(&[team], std::slice::from_ref(&member_email))
        .await
        .expect("exists"));
    assert!(store
        .non_member_invitation_exists(&[team], &[])
        .await
        .expect("empty member set"));

    store
        .delete_non_member_invitations(&[team], &[member])
        .await
        .expect("delete non-members");
    let remaining: Vec<String> = sqlx::query_scalar(
        "SELECT email_to FROM team_invitation WHERE team_id = $1 ORDER BY email_to",
    )
    .bind(team)
    .fetch_all(pool)
    .await
    .expect("remaining invitations");
    assert_eq!(remaining, std::slice::from_ref(&member_email));
    assert!(!store
        .non_member_invitation_exists(&[team], std::slice::from_ref(&member_email))
        .await
        .expect("exists after delete"));

    let _ = sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM profile WHERE id = ANY($1)")
        .bind(&[owner, member][..])
        .execute(pool)
        .await;
}
