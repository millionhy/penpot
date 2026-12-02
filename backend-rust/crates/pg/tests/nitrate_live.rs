//! Live `sql:get-profiles-by-emails` read for M112.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test nitrate_live -- --ignored
//! ```

use std::collections::HashMap;
use std::time::Duration;

use pg::{PgNitrateProfiles, PgSessionStore, PgTeamStore};
use rpc::commands::nitrate::{
    NewOrganizationInvitation, NitrateInvitationStore, NitrateOrganizationInviteStore,
    NitrateOrganizationStore, NitrateProfileStore, NitrateTeamStore, SsoSessionStore,
};
use rpc::commands::teams::TeamStore;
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

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn team_member_ids_lists_every_relation() {
    let database = database();
    let teams = PgTeamStore::new(database.clone());
    let owner = Uuid::new_v4();
    let member = Uuid::new_v4();
    for (id, label) in [(owner, "Owner"), (member, "Member")] {
        let email = format!("rust-nitrate-team-{id}@example.com");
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

    let created = teams
        .create_team(owner, "Nitrate", &[], false, 1_700_000_000_000)
        .await
        .expect("create team");
    sqlx::query(
        "INSERT INTO team_profile_rel \
             (id, team_id, profile_id, is_owner, is_admin, can_edit) \
         VALUES ($1, $2, $3, false, false, true)",
    )
    .bind(Uuid::new_v4())
    .bind(created.id)
    .bind(member)
    .execute(database.pool())
    .await
    .expect("insert member");

    let mut ids = teams.team_member_ids(created.id).await.expect("member ids");
    ids.sort();
    let mut expected = vec![owner, member];
    expected.sort();
    assert_eq!(ids, expected);

    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(created.id)
        .execute(database.pool())
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = ANY($1)")
        .bind(&[owner, member][..])
        .execute(database.pool())
        .await
        .expect("cleanup profiles");
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn organization_invitation_upsert_refreshes_the_organization_row() {
    use sqlx::Row as _;

    let database = database();
    let owner = Uuid::new_v4();
    let organization = Uuid::new_v4();
    let email = format!("rust-org-invite-{owner}@example.com");

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Owner', '!', true)",
    )
    .bind(owner)
    .bind(&email)
    .execute(database.pool())
    .await
    .expect("insert profile");

    let teams = PgTeamStore::new(database.clone());
    let invitation = |id: Uuid| NewOrganizationInvitation {
        id,
        organization_id: organization,
        email: email.clone(),
        created_by: owner,
        role: "editor".to_owned(),
        valid_until_ms: 4_000_000_000_000,
        now_ms: 1_796_083_200_000,
        mail: Some(Value::map([(
            Value::kw("id"),
            Value::str("invite-to-organization"),
        )])),
    };
    let stored = teams
        .upsert_organization_invitation(invitation(Uuid::new_v4()), "test:default")
        .await
        .expect("first upsert");
    assert!(!stored.recent);
    let refreshed = teams
        .upsert_organization_invitation(invitation(Uuid::new_v4()), "test:default")
        .await
        .expect("second upsert");
    assert!(refreshed.recent, "the row was just written");

    let creator = teams
        .invitation_creator(organization, &email)
        .await
        .expect("creator");
    assert_eq!(creator, Some(owner));
    let row = sqlx::query(
        "SELECT team_id, role FROM team_invitation \
          WHERE org_id = $1 AND email_to = $2",
    )
    .bind(organization)
    .bind(&email)
    .fetch_one(database.pool())
    .await
    .expect("invitation row");
    assert_eq!(row.get::<Option<Uuid>, _>("team_id"), None);
    assert_eq!(row.get::<String, _>("role"), "editor");

    sqlx::query("DELETE FROM team_invitation WHERE org_id = $1")
        .bind(organization)
        .execute(database.pool())
        .await
        .expect("cleanup invitation");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(owner)
        .execute(database.pool())
        .await
        .expect("cleanup profile");
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn session_sso_expiries_read_the_transit_props() {
    let database = database();
    let profile = Uuid::new_v4();
    let session_id = Uuid::new_v4();
    let organization_id = Uuid::new_v4();
    let expiry = 1_900_000_000_000_i64;

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Sso', '!', true)",
    )
    .bind(profile)
    .bind(format!("rust-sso-{profile}@example.com"))
    .execute(database.pool())
    .await
    .expect("insert profile");

    let props = transit::encode(&Value::map([(
        Value::kw("sso"),
        Value::map([(Value::Uuid(organization_id), Value::Instant(expiry))]),
    )]));
    sqlx::query("INSERT INTO http_session_v2 (id, profile_id, props) VALUES ($1, $2, $3::jsonb)")
        .bind(session_id)
        .bind(profile)
        .bind(&props)
        .execute(database.pool())
        .await
        .expect("insert session");

    let sessions = PgSessionStore::new(database.clone());
    let expiries = sessions.sso_expiries(session_id).await.expect("expiries");
    assert_eq!(expiries.get(&organization_id), Some(&expiry));
    assert_eq!(
        sessions
            .sso_expiries(Uuid::new_v4())
            .await
            .expect("missing session"),
        HashMap::new()
    );

    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile)
        .execute(database.pool())
        .await
        .expect("cleanup profile");
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn organization_writes_create_the_personal_team_and_drop_invitations() {
    let database = database();
    let store = PgTeamStore::new(database.clone());
    let profile = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Member', '!', true)",
    )
    .bind(profile)
    .bind(format!("rust-org-{profile}@example.com"))
    .execute(database.pool())
    .await
    .expect("insert profile");

    let team_id = store
        .create_default_team(profile, &["components/v2".to_owned()], 1_700_000_000_000)
        .await
        .expect("default team");
    let (name, is_default): (String, bool) =
        sqlx::query_as("SELECT name, is_default FROM team WHERE id = $1")
            .bind(team_id)
            .fetch_one(database.pool())
            .await
            .expect("team row");
    assert_eq!(name, "Personal Projects");
    assert!(is_default);

    let owner = sqlx::query_scalar::<_, bool>(
        "SELECT is_owner FROM team_profile_rel WHERE team_id = $1 AND profile_id = $2",
    )
    .bind(team_id)
    .bind(profile)
    .fetch_one(database.pool())
    .await
    .expect("owner relation");
    assert!(owner);

    sqlx::query(
        "INSERT INTO team_invitation (id, team_id, email_to, role, valid_until) \
         VALUES ($1, $2, 'external@example.com', 'editor', now() + interval '1 hour')",
    )
    .bind(Uuid::new_v4())
    .bind(team_id)
    .execute(database.pool())
    .await
    .expect("insert invitation");
    store
        .delete_team_external_invitations(team_id, &["external@example.com".to_owned()])
        .await
        .expect("delete invitations");
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM team_invitation WHERE team_id = $1")
            .bind(team_id)
            .fetch_one(database.pool())
            .await
            .expect("count invitations");
    assert_eq!(remaining, 0);

    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team_id)
        .execute(database.pool())
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile)
        .execute(database.pool())
        .await
        .expect("cleanup profile");
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn team_invitation_emails_skip_expired_rows() {
    let database = database();
    let teams = PgTeamStore::new(database.clone());
    let owner = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Owner', '!', true)",
    )
    .bind(owner)
    .bind(format!("rust-nitrate-invite-{owner}@example.com"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    let created = teams
        .create_team(owner, "Invitations", &[], false, 1_700_000_000_000)
        .await
        .expect("create team");

    for (email, window) in [
        ("valid@example.com", "1 day"),
        ("expired@example.com", "-1 day"),
    ] {
        sqlx::query(
            "INSERT INTO team_invitation (team_id, email_to, role, valid_until) \
             VALUES ($1, $2, 'editor', now() + ($3::text)::interval)",
        )
        .bind(created.id)
        .bind(email)
        .bind(window)
        .execute(database.pool())
        .await
        .expect("insert invitation");
    }

    let emails = teams
        .team_invitation_emails(created.id)
        .await
        .expect("emails");
    assert_eq!(emails, vec!["valid@example.com".to_owned()]);

    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(created.id)
        .execute(database.pool())
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(owner)
        .execute(database.pool())
        .await
        .expect("cleanup profile");
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn non_member_team_invitations_use_live_profile_emails() {
    let database = database();
    let teams = PgTeamStore::new(database.clone());
    let owner = Uuid::new_v4();
    let member = Uuid::new_v4();
    let member_email = format!("rust-nitrate-member-{member}@example.com");
    for (id, email) in [
        (owner, format!("rust-nitrate-owner-{owner}@example.com")),
        (member, member_email.clone()),
    ] {
        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active) \
             VALUES ($1, $2, 'Nitrate', '!', true)",
        )
        .bind(id)
        .bind(email)
        .execute(database.pool())
        .await
        .expect("insert profile");
    }
    let created = teams
        .create_team(owner, "Non-members", &[], false, 1_700_000_000_000)
        .await
        .expect("create team");
    for email in [member_email.as_str(), "external@example.com"] {
        sqlx::query(
            "INSERT INTO team_invitation (team_id, email_to, role, valid_until) \
             VALUES ($1, $2, 'editor', now() + interval '1 hour')",
        )
        .bind(created.id)
        .bind(email)
        .execute(database.pool())
        .await
        .expect("insert invitation");
    }

    assert_eq!(
        teams
            .profile_emails(&[member])
            .await
            .expect("member emails"),
        vec![member_email.clone()]
    );
    assert!(teams
        .exists_non_member_team_invitations(&[created.id], std::slice::from_ref(&member_email))
        .await
        .expect("exists"));
    assert!(teams
        .exists_non_member_team_invitations(&[created.id], &[])
        .await
        .expect("empty member set"));

    teams
        .delete_non_member_team_invitations(&[created.id], &[member])
        .await
        .expect("delete non-members");
    let remaining: Vec<String> = sqlx::query_scalar(
        "SELECT email_to FROM team_invitation WHERE team_id = $1 ORDER BY email_to",
    )
    .bind(created.id)
    .fetch_all(database.pool())
    .await
    .expect("remaining invitations");
    assert_eq!(remaining, std::slice::from_ref(&member_email));
    assert!(!teams
        .exists_non_member_team_invitations(&[created.id], std::slice::from_ref(&member_email))
        .await
        .expect("exists after delete"));

    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(created.id)
        .execute(database.pool())
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = ANY($1)")
        .bind(&[owner, member][..])
        .execute(database.pool())
        .await
        .expect("cleanup profiles");
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn leave_plan_reads_team_rows_counts_and_members() {
    let database = database();
    let teams = PgTeamStore::new(database.clone());
    let owner = Uuid::new_v4();
    let member = Uuid::new_v4();
    for (id, name, email) in [
        (
            owner,
            "Owner",
            format!("rust-leave-owner-{owner}@example.com"),
        ),
        (
            member,
            "Member",
            format!("rust-leave-member-{member}@example.com"),
        ),
    ] {
        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active) \
             VALUES ($1, $2, $3, '!', true)",
        )
        .bind(id)
        .bind(email)
        .bind(name)
        .execute(database.pool())
        .await
        .expect("insert profile");
    }

    let created = teams
        .create_team(owner, "Leave", &[], false, 1_700_000_000_000)
        .await
        .expect("create team");
    sqlx::query(
        "INSERT INTO team_profile_rel \
             (team_id, profile_id, is_owner, is_admin, can_edit) \
         VALUES ($1, $2, false, false, true)",
    )
    .bind(created.id)
    .bind(member)
    .execute(database.pool())
    .await
    .expect("insert member");
    sqlx::query("INSERT INTO file (id, project_id, name) VALUES ($1, $2, 'Landing')")
        .bind(Uuid::new_v4())
        .bind(created.default_project_id)
        .execute(database.pool())
        .await
        .expect("insert file");

    let rows = teams
        .organization_teams_for_profile(owner, &[created.id])
        .await
        .expect("team rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, created.id);
    assert_eq!(rows[0].name, "Leave");
    assert!(rows[0].is_owner);
    assert_eq!(rows[0].member_count, 2);
    assert_eq!(rows[0].member_ids.len(), 2);

    let counts = teams
        .team_file_counts(&[created.id])
        .await
        .expect("file counts");
    assert_eq!(counts.get(&created.id), Some(&1));

    let members = teams
        .team_member_rows(&[created.id])
        .await
        .expect("member rows");
    assert_eq!(members.len(), 2);
    let owner_row = members
        .iter()
        .find(|row| row.id == owner)
        .expect("owner row");
    assert_eq!(owner_row.name, "Owner");
    assert!(owner_row.is_admin, "create-team marks the owner as admin");
    let member_row = members
        .iter()
        .find(|row| row.id == member)
        .expect("member row");
    assert_eq!(member_row.name, "Member");
    assert!(!member_row.is_admin);

    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(created.id)
        .execute(database.pool())
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = ANY($1)")
        .bind(&[owner, member][..])
        .execute(database.pool())
        .await
        .expect("cleanup profiles");
}
