//! Live team reads, member and invitation writes for M28.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test teams_live -- --ignored
//! ```

use std::time::Duration;

use pg::PgTeamStore;
use rpc::commands::projects::RoleFlags;
use rpc::commands::teams::{TeamRole, TeamStore};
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

fn viewer() -> RoleFlags {
    RoleFlags {
        is_owner: false,
        is_admin: false,
        can_edit: false,
    }
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one end-to-end team round trip")]
async fn teams_round_trip() {
    let database = database();
    let owner_id = Uuid::new_v4();
    let member_id = Uuid::new_v4();
    let now_ms = 1_700_000_000_000_i64;

    for (id, label) in [(owner_id, "Owner"), (member_id, "Member")] {
        let email = format!("rust-team-{id}@example.com");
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

    let store = PgTeamStore::new(database.clone());
    let features = vec!["variants/v1".to_owned()];
    let created = store
        .create_team(owner_id, "Studio", &features, false, now_ms)
        .await
        .expect("create team");
    assert_eq!(created.name, "Studio");
    assert!(!created.is_default);
    assert_eq!(created.features, features);
    assert_eq!(created.created_at_ms, now_ms);

    let info = store
        .team_info(created.id)
        .await
        .expect("team info")
        .expect("team exists");
    assert_eq!(info.id, created.id);
    assert_eq!(info.features, features);

    let detail = store
        .team_detail(owner_id, created.id)
        .await
        .expect("team detail")
        .expect("owner relation");
    assert_eq!(detail.id, created.id);
    assert_eq!(detail.name, "Studio");
    assert!(!detail.is_default, "the fresh profile has no default team");
    assert_eq!(detail.features, features);
    assert!(detail.flags.is_owner);
    assert!(
        store
            .team_detail(Uuid::new_v4(), created.id)
            .await
            .expect("stranger detail")
            .is_none(),
        "a stranger cannot read the team row"
    );

    let owner_flags = store
        .team_permissions(owner_id, created.id)
        .await
        .expect("owner permissions")
        .expect("owner row");
    assert_eq!(
        owner_flags,
        RoleFlags {
            is_owner: true,
            is_admin: true,
            can_edit: true,
        }
    );

    // The default project and its owner relation belong to the same
    // transaction as the team insert.
    let project = sqlx::query("SELECT id, name, is_default FROM project WHERE team_id = $1")
        .bind(created.id)
        .fetch_all(database.pool())
        .await
        .expect("default project");
    assert_eq!(project.len(), 1);
    assert_eq!(project[0].get::<Uuid, _>("id"), created.default_project_id);
    assert_eq!(project[0].get::<String, _>("name"), "Drafts");
    assert!(project[0].get::<bool, _>("is_default"));

    let project_owners: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM project_profile_rel \
          WHERE project_id = $1 AND profile_id = $2 AND is_owner",
    )
    .bind(created.default_project_id)
    .bind(owner_id)
    .fetch_one(database.pool())
    .await
    .expect("project owner");
    assert_eq!(project_owners, 1);

    sqlx::query(
        "INSERT INTO team_profile_rel (team_id, profile_id, is_owner, is_admin, can_edit) \
         VALUES ($1, $2, false, false, false)",
    )
    .bind(created.id)
    .bind(member_id)
    .execute(database.pool())
    .await
    .expect("insert member");

    assert_eq!(
        store
            .team_member(created.id, member_id)
            .await
            .expect("member flags"),
        Some(viewer())
    );
    assert_eq!(
        store
            .team_member_count(created.id)
            .await
            .expect("member count"),
        2
    );
    let member_teams = store
        .member_teams(member_id)
        .await
        .expect("member team list");
    assert_eq!(member_teams.len(), 1);
    assert_eq!(member_teams[0].id, created.id);
    assert_eq!(member_teams[0].name, "Studio");
    assert!(!member_teams[0].is_default);
    let owned_teams = store.owned_teams(owner_id).await.expect("owned team list");
    assert_eq!(owned_teams.len(), 1);
    assert_eq!(owned_teams[0].id, created.id);
    assert_eq!(owned_teams[0].total_members, 2);
    assert_eq!(owned_teams[0].total_editors, 1);
    let users = store.team_users(created.id).await.expect("team users");
    assert_eq!(users.len(), 2);
    assert!(users.iter().any(|row| row.id == owner_id));
    assert!(users.iter().any(|row| row.id == member_id));

    // `get-team-users` may be addressed by file id.
    let file_id = Uuid::new_v4();
    sqlx::query("INSERT INTO file (id, project_id, name) VALUES ($1, $2, 'Landing')")
        .bind(file_id)
        .bind(created.default_project_id)
        .execute(database.pool())
        .await
        .expect("insert file");
    assert_eq!(
        store.team_for_file(file_id).await.expect("team for file"),
        Some(created.id)
    );
    assert_eq!(
        store
            .team_for_file(Uuid::new_v4())
            .await
            .expect("missing file"),
        None
    );

    // One pending invitation and one that expired an hour ago.
    for (email, role, valid_until) in [
        ("pending@example.com", "editor", "2027-01-01T00:00:00Z"),
        ("expired@example.com", "viewer", "2023-01-01T00:00:00Z"),
    ] {
        sqlx::query(
            "INSERT INTO team_invitation (id, team_id, email_to, role, valid_until) \
             VALUES ($1, $2, $3, $4, $5::timestamptz)",
        )
        .bind(Uuid::new_v4())
        .bind(created.id)
        .bind(email)
        .bind(role)
        .bind(valid_until)
        .execute(database.pool())
        .await
        .expect("insert invitation");
    }
    let pending_ms = 1_780_000_000_000_i64;
    let invitations = store
        .team_invitations(created.id, pending_ms)
        .await
        .expect("invitations");
    assert_eq!(invitations.len(), 2);
    assert_eq!(invitations[0].email, "pending@example.com");
    assert_eq!(invitations[0].role, "editor");
    assert!(!invitations[0].expired);
    assert_eq!(invitations[1].email, "expired@example.com");
    assert!(invitations[1].expired);

    store
        .update_invitation_role(created.id, "pending@example.com", TeamRole::Admin)
        .await
        .expect("update invitation role");
    let role: String =
        sqlx::query_scalar("SELECT role FROM team_invitation WHERE team_id = $1 AND email_to = $2")
            .bind(created.id)
            .bind("pending@example.com")
            .fetch_one(database.pool())
            .await
            .expect("invitation role");
    assert_eq!(role, "admin");

    let deleted = store
        .delete_invitation(created.id, "expired@example.com")
        .await
        .expect("delete invitation");
    assert!(deleted.is_some(), "the deleted invitation id is returned");
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM team_invitation WHERE team_id = $1")
            .bind(created.id)
            .fetch_one(database.pool())
            .await
            .expect("remaining invitations");
    assert_eq!(remaining, 1);

    store
        .rename_team(created.id, "Renamed")
        .await
        .expect("rename");
    let name: String = sqlx::query_scalar("SELECT name FROM team WHERE id = $1")
        .bind(created.id)
        .fetch_one(database.pool())
        .await
        .expect("team name");
    assert_eq!(name, "Renamed");

    // Role writes keep a single owner.
    store
        .set_team_member_role(created.id, member_id, TeamRole::Admin, None)
        .await
        .expect("promote to admin");
    assert_eq!(
        store
            .team_member(created.id, member_id)
            .await
            .expect("admin flags"),
        Some(RoleFlags {
            is_owner: false,
            is_admin: true,
            can_edit: true,
        })
    );

    store
        .leave_team(created.id, owner_id, Some(member_id))
        .await
        .expect("leave and reassign");
    assert_eq!(
        store
            .team_member(created.id, owner_id)
            .await
            .expect("removed owner"),
        None
    );
    assert_eq!(
        store
            .team_member(created.id, member_id)
            .await
            .expect("new owner"),
        Some(RoleFlags {
            is_owner: true,
            is_admin: true,
            can_edit: true,
        })
    );

    // A default team cannot be deleted, and the failed write rolls back.
    let default_team = store
        .create_team(member_id, "Personal", &[], true, now_ms)
        .await
        .expect("create default team");
    let error = store
        .delete_team(default_team.id, now_ms + 1000, now_ms, "acme:default")
        .await
        .expect_err("default team is protected");
    assert_eq!(
        error.data().and_then(|data| data.get_kw("code")),
        Some(&transit::Value::kw("non-deletable-team"))
    );
    assert!(store
        .team_info(default_team.id)
        .await
        .expect("default team info")
        .is_some());

    let deleted_at_ms = now_ms + 7 * 24 * 60 * 60 * 1000;
    store
        .delete_team(created.id, deleted_at_ms, now_ms, "acme:default")
        .await
        .expect("delete team");
    assert!(store
        .team_info(created.id)
        .await
        .expect("deleted team info")
        .is_none());
    assert_eq!(
        store
            .team_permissions(member_id, created.id)
            .await
            .expect("deleted permissions"),
        None
    );
    let tasks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM task \
          WHERE queue = 'acme:default' \
            AND props::text LIKE '%' || $1::text || '%'",
    )
    .bind(created.id)
    .fetch_one(database.pool())
    .await
    .expect("delete task");
    assert_eq!(tasks, 1);

    cleanup(
        &database,
        created.id,
        default_team.id,
        [owner_id, member_id],
    )
    .await;
}

async fn cleanup(database: &db::Database, team_id: Uuid, default_team: Uuid, profiles: [Uuid; 2]) {
    let mut tx = database.begin().await.expect("cleanup transaction");
    sqlx::query("SET LOCAL rules.deletion_protection TO off")
        .execute(&mut *tx)
        .await
        .expect("disable deletion protection");

    // Remove the rows the store created, child first, so the deletion
    // protection trigger never has to cascade through a live team.
    sqlx::query(
        "DELETE FROM task WHERE props::text LIKE '%' || $1::text || '%' \
            OR props::text LIKE '%' || $2::text || '%'",
    )
    .bind(team_id)
    .bind(default_team)
    .execute(&mut *tx)
    .await
    .expect("delete tasks");
    for id in [team_id, default_team] {
        sqlx::query(
            "DELETE FROM file WHERE project_id IN (SELECT id FROM project WHERE team_id = $1)",
        )
        .bind(id)
        .execute(&mut *tx)
        .await
        .expect("delete files");
        sqlx::query("DELETE FROM team_invitation WHERE team_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .expect("delete invitations");
        sqlx::query(
            "DELETE FROM project_profile_rel \
              WHERE project_id IN (SELECT id FROM project WHERE team_id = $1)",
        )
        .bind(id)
        .execute(&mut *tx)
        .await
        .expect("delete project relations");
        sqlx::query("DELETE FROM team_profile_rel WHERE team_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .expect("delete team relations");
        sqlx::query("DELETE FROM project WHERE team_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .expect("delete projects");
        sqlx::query("DELETE FROM team WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .expect("delete team");
    }
    for profile in profiles {
        sqlx::query("DELETE FROM profile WHERE id = $1")
            .bind(profile)
            .execute(&mut *tx)
            .await
            .expect("delete profile");
    }
    tx.commit().await.expect("commit cleanup");
}

/// `sql:get-teams-with-permissions`: live memberships in creation order.
#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
async fn teams_for_profile_filter_order_and_flags() {
    let database = database();
    let profile = Uuid::new_v4();
    let default_team = Uuid::new_v4();
    let second_team = Uuid::new_v4();
    let deleted_team = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO team (id, name) VALUES ($1, 'rust-default'), \
         ($2, 'rust-second'), ($3, 'rust-deleted')",
    )
    .bind(default_team)
    .bind(second_team)
    .bind(deleted_team)
    .execute(database.pool())
    .await
    .expect("insert teams");
    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active, \
         default_team_id) \
         VALUES ($1, $2, 'Team Owner', '!', true, $3)",
    )
    .bind(profile)
    .bind(format!("rust-teams-{profile}@example.com"))
    .bind(default_team)
    .execute(database.pool())
    .await
    .expect("insert profile");

    for (team, is_owner, can_edit, seconds_ago) in [
        (default_team, true, false, 100_i64),
        (second_team, false, true, 50),
        (deleted_team, false, false, 10),
    ] {
        sqlx::query(
            "INSERT INTO team_profile_rel \
                 (team_id, profile_id, is_owner, can_edit, created_at) \
             VALUES ($1, $2, $3, $4, \
                     now() - ($5::bigint * interval '1 second'))",
        )
        .bind(team)
        .bind(profile)
        .bind(is_owner)
        .bind(can_edit)
        .bind(seconds_ago)
        .execute(database.pool())
        .await
        .expect("insert membership");
    }
    sqlx::query("UPDATE team SET deleted_at = now() WHERE id = $1")
        .bind(deleted_team)
        .execute(database.pool())
        .await
        .expect("soft delete team");

    let store = PgTeamStore::new(database.clone());
    let teams = store.teams_for_profile(profile).await.expect("team list");
    assert_eq!(teams.len(), 2);
    assert_eq!(teams[0].id, default_team);
    assert!(teams[0].is_default);
    assert!(teams[0].flags.is_owner);
    assert!(!teams[0].flags.can_edit);
    assert_eq!(teams[1].id, second_team);
    assert!(!teams[1].is_default);
    assert!(teams[1].flags.can_edit);
    assert!(teams.iter().all(|team| team.id != deleted_team));
}
