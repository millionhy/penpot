//! Team reads and writes for the dashboard member, invitation and settings
//! pages (M28).
//!
//! The reads restate `sql:team-permissions`, `sql:team-users`,
//! `sql:team-invitations` and `sql:get-team-by-file` from
//! `app.rpc.commands.teams`. The full `create-team` flow inserts the team,
//! the owner relation, the default `Drafts` project and the project owner
//! relation. `delete-team` soft deletes the row and enqueues `delete-object`
//! in the same transaction.
//!
//! Team features come from the request. The Clojure command derives them from
//! the running build flags instead; there is no Rust feature catalog yet, so
//! this adapter stores what the shell sends.

use std::collections::HashMap;

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::invitations::{NewInvitation, TeamCreationStore};
use rpc::commands::nitrate::{NitrateTeamMemberRow, NitrateTeamRow, NitrateTeamStore};
use rpc::commands::projects::RoleFlags;
use rpc::commands::teams::{
    non_deletable_team, CreatedTeam, MemberTeam, OwnedTeam, TeamDetail, TeamInfo,
    TeamInvitationRow, TeamRole, TeamStats, TeamStore, TeamUserRow,
};
use sqlx::Row;
use uuid::Uuid;

use crate::task;

/// `sql:team-permissions` folded into one row.
const SQL_TEAM_PERMISSIONS: &str = "SELECT count(*) AS row_count, \
        COALESCE(bool_or(COALESCE(tpr.is_owner, false)), false) AS is_owner, \
        COALESCE(bool_or(COALESCE(tpr.is_admin, false)), false) AS is_admin, \
        COALESCE(bool_or(COALESCE(tpr.can_edit, false)), false) AS can_edit \
   FROM team_profile_rel AS tpr \
   JOIN team AS t ON (t.id = tpr.team_id) \
  WHERE tpr.profile_id = $1 \
    AND tpr.team_id = $2 \
    AND t.deleted_at IS NULL";

/// `sql:team-info` through `db/get*` (which drops soft-deleted rows).
const SQL_TEAM_INFO: &str = "SELECT id, is_default, features \
   FROM team \
  WHERE id = $1 \
    AND deleted_at IS NULL";

/// `sql:get-team-by-file`.
const SQL_TEAM_FOR_FILE: &str = "SELECT t.id \
   FROM team AS t \
   JOIN project AS p ON (p.team_id = t.id) \
   JOIN file AS f ON (f.project_id = p.id) \
  WHERE f.id = $1 \
    AND t.deleted_at IS NULL";

/// The owner-derived subscription of one team, as `teams/get-team` builds it
/// when the `subscriptions` flag is on.
const SQL_TEAM_SUBSCRIPTION: &str = "SELECT jsonb_build_object( \
                'type', COALESCE(op.props->'~:subscription'->>'~:type', 'professional'), \
                'status', CASE COALESCE(op.props->'~:subscription'->>'~:type', 'professional') \
                            WHEN 'professional' THEN 'active' \
                            ELSE COALESCE(op.props->'~:subscription'->>'~:status', 'incomplete') \
                          END)::text AS subscription \
          FROM team AS t \
          JOIN team_profile_rel AS tpr \
            ON (tpr.team_id = t.id AND tpr.is_owner IS true) \
          JOIN profile AS op ON (op.id = tpr.profile_id) \
         WHERE t.id = $1 \
           AND t.deleted_at IS NULL \
         LIMIT 1";

/// `sql:get-teams-with-permissions` narrowed to one team, with `is_default`
/// computed against the profile's default team.
const SQL_TEAM_DETAIL: &str = "SELECT t.id, t.name, t.features, t.photo_id, \
        (t.id = p.default_team_id) AS is_default, \
        (extract(epoch FROM t.created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM t.modified_at) * 1000)::bigint AS modified_at_ms, \
        COALESCE(tpr.is_owner, false) AS is_owner, \
        COALESCE(tpr.is_admin, false) AS is_admin, \
        COALESCE(tpr.can_edit, false) AS can_edit \
   FROM team AS t \
   JOIN profile AS p ON (p.id = $2) \
   JOIN team_profile_rel AS tpr \
     ON (tpr.team_id = t.id AND tpr.profile_id = $2) \
  WHERE t.id = $1 \
    AND t.deleted_at IS NULL";

/// `sql:get-teams-with-permissions`: every live team of one profile.
const SQL_TEAMS_FOR_PROFILE: &str = "SELECT t.id, t.name, t.features, t.photo_id, \
        (t.id = p.default_team_id) AS is_default, \
        (extract(epoch FROM t.created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM t.modified_at) * 1000)::bigint AS modified_at_ms, \
        COALESCE(tpr.is_owner, false) AS is_owner, \
        COALESCE(tpr.is_admin, false) AS is_admin, \
        COALESCE(tpr.can_edit, false) AS can_edit \
   FROM team AS t \
   JOIN profile AS p ON (p.id = $1) \
   JOIN team_profile_rel AS tpr \
     ON (tpr.team_id = t.id AND tpr.profile_id = $1) \
  WHERE t.deleted_at IS NULL \
  ORDER BY tpr.created_at ASC";

/// `sql:team-stats`: project and file totals of one team.
const SQL_TEAM_STATS: &str = "SELECT \
        (SELECT count(*) FROM project WHERE team_id = $1)::bigint AS projects, \
        (SELECT count(*) FROM file AS f \
           JOIN project AS p ON (p.id = f.project_id) \
          WHERE p.team_id = $1)::bigint AS files";

/// `sql:get-member-teams`.
const SQL_MEMBER_TEAMS: &str = "SELECT t.id, t.name, t.is_default \
   FROM team AS t \
   JOIN team_profile_rel AS tpr ON (t.id = tpr.team_id) \
  WHERE tpr.profile_id = $1 \
    AND t.deleted_at IS NULL";

/// `sql:get-owned-teams`.
const SQL_OWNED_TEAMS: &str = "SELECT t.id, t.name, \
        (SELECT count(*) FROM team_profile_rel \
          WHERE team_id = t.id)::bigint AS total_members, \
        (SELECT count(*) FROM team_profile_rel \
          WHERE team_id = t.id AND can_edit = true)::bigint AS total_editors \
   FROM team AS t \
   JOIN team_profile_rel AS tpr ON (t.id = tpr.team_id) \
  WHERE t.is_default IS false \
    AND tpr.is_owner IS true \
    AND tpr.profile_id = $1 \
    AND t.deleted_at IS NULL";

/// `sql:team-users`: team members, project members and file members.
const SQL_TEAM_USERS: &str = "SELECT pf.id, pf.fullname, pf.photo_id, pf.email \
   FROM profile AS pf \
   INNER JOIN team_profile_rel AS tpr ON (tpr.profile_id = pf.id) \
  WHERE tpr.team_id = $1 \
  UNION \
 SELECT pf.id, pf.fullname, pf.photo_id, pf.email \
   FROM profile AS pf \
   INNER JOIN project_profile_rel AS ppr ON (ppr.profile_id = pf.id) \
   INNER JOIN project AS p ON (ppr.project_id = p.id) \
  WHERE p.team_id = $1 \
  UNION \
 SELECT pf.id, pf.fullname, pf.photo_id, pf.email \
   FROM profile AS pf \
   INNER JOIN file_profile_rel AS fpr ON (fpr.profile_id = pf.id) \
   INNER JOIN file AS f ON (fpr.file_id = f.id) \
   INNER JOIN project AS p ON (f.project_id = p.id) \
  WHERE p.team_id = $1";

/// `sql:team-invitations`.
const SQL_TEAM_INVITATIONS: &str = "SELECT email_to AS email, role, \
        (valid_until < to_timestamp($1::bigint::double precision / 1000.0)) AS expired \
   FROM team_invitation \
  WHERE team_id = $2 \
  ORDER BY valid_until DESC, created_at DESC";

/// `(db/query cfg :team-profile-rel {:team-id team-id})` folded to ids.
const SQL_TEAM_MEMBER_IDS: &str = "SELECT profile_id FROM team_profile_rel \
  WHERE team_id = $1";

/// `sql:get-team-invitation-emails`: distinct valid recipients.
const SQL_TEAM_INVITATION_EMAILS: &str = "SELECT DISTINCT ON (email_to) \
        email_to AS email \
   FROM team_invitation \
  WHERE team_id = $1 \
    AND valid_until >= now() \
  ORDER BY email_to, valid_until DESC, created_at DESC";

/// `sql:get-member-teams-info`: the caller's role and member ids for the
/// organization teams it belongs to.
const SQL_NITRATE_ORGANIZATION_TEAMS: &str = "SELECT t.id, t.name, \
        COALESCE(tpr.is_owner, false) AS is_owner, \
        (SELECT count(*) FROM team_profile_rel \
          WHERE team_id = t.id)::bigint AS num_members, \
        (SELECT array_agg(profile_id) FROM team_profile_rel \
          WHERE team_id = t.id) AS member_ids \
   FROM team AS t \
   JOIN team_profile_rel AS tpr ON (tpr.team_id = t.id) \
  WHERE tpr.profile_id = $1 \
    AND t.id = ANY($2) \
    AND t.deleted_at IS NULL \
  ORDER BY t.id";

/// `sql:get-teams-files-counts`.
const SQL_NITRATE_TEAM_FILE_COUNTS: &str = "SELECT p.team_id, \
        count(*)::bigint AS total \
   FROM file AS f \
   JOIN project AS p ON (p.id = f.project_id) \
  WHERE p.team_id = ANY($1) \
    AND f.deleted_at IS NULL \
 GROUP BY p.team_id";

/// `teams/get-team-members` for the transferable-teams answer.
const SQL_NITRATE_TEAM_MEMBERS: &str = "SELECT tpr.team_id, p.id, \
        p.fullname AS name, p.email, \
        COALESCE(tpr.is_admin, false) AS is_admin \
   FROM team_profile_rel AS tpr \
   JOIN profile AS p ON (p.id = tpr.profile_id) \
  WHERE tpr.team_id = ANY($1) \
  ORDER BY tpr.team_id, tpr.created_at";

/// `create-team*` insert, returning the fields the response carries.
const SQL_INSERT_TEAM: &str = "INSERT INTO team \
        (id, name, features, is_default, created_at, modified_at) \
   VALUES ($1, $2, $3, $4, \
           to_timestamp($5::bigint::double precision / 1000.0), \
           to_timestamp($6::bigint::double precision / 1000.0)) \
  RETURNING id, name, is_default, features, photo_id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM modified_at) * 1000)::bigint AS modified_at_ms";

/// `create-team-role` with `:owner`.
const SQL_INSERT_TEAM_OWNER: &str = "INSERT INTO team_profile_rel \
        (id, team_id, profile_id, is_owner, is_admin, can_edit) \
   VALUES ($1, $2, $3, true, true, true)";

/// `create-team-default-project`: the `Drafts` project.
const SQL_INSERT_DEFAULT_PROJECT: &str = "INSERT INTO project \
        (id, team_id, name, is_default, created_at, modified_at) \
   VALUES ($1, $2, 'Drafts', true, \
           to_timestamp($3::bigint::double precision / 1000.0), \
           to_timestamp($4::bigint::double precision / 1000.0))";

/// `create-project-role` with `:owner`.
const SQL_INSERT_PROJECT_OWNER: &str = "INSERT INTO project_profile_rel \
        (id, project_id, profile_id, is_owner, is_admin, can_edit) \
   VALUES ($1, $2, $3, true, true, true)";

/// PostgreSQL team store.
#[derive(Debug, Clone)]
pub struct PgTeamStore {
    database: Database,
}

impl PgTeamStore {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    #[must_use]
    pub fn database(&self) -> &Database {
        &self.database
    }

    async fn role_flags(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        let row = sqlx::query(SQL_TEAM_PERMISSIONS)
            .bind(profile_id)
            .bind(team_id)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let count: i64 = row.try_get("row_count").map_err(db::map_sqlx)?;
        if count == 0 {
            return Ok(None);
        }
        Ok(Some(RoleFlags {
            is_owner: row.try_get("is_owner").map_err(db::map_sqlx)?,
            is_admin: row.try_get("is_admin").map_err(db::map_sqlx)?,
            can_edit: row.try_get("can_edit").map_err(db::map_sqlx)?,
        }))
    }

    /// `teams/delete-team` minus the permission checks the caller already
    /// made. `allow_default` admits an organization-scoped default team.
    async fn soft_delete_team(
        &self,
        team_id: Uuid,
        allow_default: bool,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        let row = sqlx::query(
            "SELECT is_default FROM team \
              WHERE id = $1 \
                AND deleted_at IS NULL \
                FOR UPDATE",
        )
        .bind(team_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Err(not_found());
        };
        let is_default: bool = row.try_get("is_default").map_err(db::map_sqlx)?;
        if is_default && !allow_default {
            return Err(non_deletable_team());
        }

        sqlx::query(
            "UPDATE team \
                SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
              WHERE id = $1",
        )
        .bind(team_id)
        .bind(deleted_at_ms)
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;

        task::enqueue_delete_object(&mut tx, "team", team_id, deleted_at_ms, now_ms, queue)
            .await
            .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

#[async_trait]
impl TeamStore for PgTeamStore {
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        self.role_flags(profile_id, team_id).await
    }

    async fn team_info(&self, team_id: Uuid) -> Result<Option<TeamInfo>, Cause> {
        let row = sqlx::query(SQL_TEAM_INFO)
            .bind(team_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let features: Option<Vec<String>> = row.try_get("features").map_err(db::map_sqlx)?;
        Ok(Some(TeamInfo {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            is_default: row.try_get("is_default").map_err(db::map_sqlx)?,
            features: features.unwrap_or_default(),
        }))
    }

    async fn team_subscription(
        &self,
        team_id: Uuid,
    ) -> Result<Option<rpc::logical_deletion::TeamSubscription>, Cause> {
        let row = sqlx::query(SQL_TEAM_SUBSCRIPTION)
            .bind(team_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(row
            .and_then(|row| {
                row.try_get::<Option<String>, _>("subscription")
                    .ok()
                    .flatten()
            })
            .and_then(|raw| rpc::logical_deletion::TeamSubscription::parse(&raw)))
    }

    async fn team_detail(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<TeamDetail>, Cause> {
        let row = sqlx::query(SQL_TEAM_DETAIL)
            .bind(team_id)
            .bind(profile_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let features: Option<Vec<String>> = row.try_get("features").map_err(db::map_sqlx)?;
        Ok(Some(TeamDetail {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            name: row.try_get("name").map_err(db::map_sqlx)?,
            is_default: row.try_get("is_default").map_err(db::map_sqlx)?,
            features: features.unwrap_or_default(),
            photo_id: row.try_get("photo_id").map_err(db::map_sqlx)?,
            created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
            modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
            flags: RoleFlags {
                is_owner: row.try_get("is_owner").map_err(db::map_sqlx)?,
                is_admin: row.try_get("is_admin").map_err(db::map_sqlx)?,
                can_edit: row.try_get("can_edit").map_err(db::map_sqlx)?,
            },
        }))
    }

    async fn teams_for_profile(&self, profile_id: Uuid) -> Result<Vec<TeamDetail>, Cause> {
        let rows = sqlx::query(SQL_TEAMS_FOR_PROFILE)
            .bind(profile_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let mut teams = Vec::with_capacity(rows.len());
        for row in rows {
            let features: Option<Vec<String>> = row.try_get("features").map_err(db::map_sqlx)?;
            teams.push(TeamDetail {
                id: row.try_get("id").map_err(db::map_sqlx)?,
                name: row.try_get("name").map_err(db::map_sqlx)?,
                is_default: row.try_get("is_default").map_err(db::map_sqlx)?,
                features: features.unwrap_or_default(),
                photo_id: row.try_get("photo_id").map_err(db::map_sqlx)?,
                created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
                modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
                flags: RoleFlags {
                    is_owner: row.try_get("is_owner").map_err(db::map_sqlx)?,
                    is_admin: row.try_get("is_admin").map_err(db::map_sqlx)?,
                    can_edit: row.try_get("can_edit").map_err(db::map_sqlx)?,
                },
            });
        }
        Ok(teams)
    }

    async fn team_stats(&self, team_id: Uuid) -> Result<TeamStats, Cause> {
        let row = sqlx::query(SQL_TEAM_STATS)
            .bind(team_id)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(TeamStats {
            projects: row.try_get("projects").map_err(db::map_sqlx)?,
            files: row.try_get("files").map_err(db::map_sqlx)?,
        })
    }

    async fn member_teams(&self, profile_id: Uuid) -> Result<Vec<MemberTeam>, Cause> {
        let rows = sqlx::query(SQL_MEMBER_TEAMS)
            .bind(profile_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(MemberTeam {
                    id: row.try_get("id").map_err(db::map_sqlx)?,
                    name: row.try_get("name").map_err(db::map_sqlx)?,
                    is_default: row.try_get("is_default").map_err(db::map_sqlx)?,
                })
            })
            .collect()
    }

    async fn owned_teams(&self, profile_id: Uuid) -> Result<Vec<OwnedTeam>, Cause> {
        let rows = sqlx::query(SQL_OWNED_TEAMS)
            .bind(profile_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(OwnedTeam {
                    id: row.try_get("id").map_err(db::map_sqlx)?,
                    name: row.try_get("name").map_err(db::map_sqlx)?,
                    total_members: row.try_get("total_members").map_err(db::map_sqlx)?,
                    total_editors: row.try_get("total_editors").map_err(db::map_sqlx)?,
                })
            })
            .collect()
    }

    async fn team_for_file(&self, file_id: Uuid) -> Result<Option<Uuid>, Cause> {
        let row = sqlx::query(SQL_TEAM_FOR_FILE)
            .bind(file_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| row.try_get("id").map_err(db::map_sqlx))
            .transpose()
    }

    async fn team_users(&self, team_id: Uuid) -> Result<Vec<TeamUserRow>, Cause> {
        let rows = sqlx::query(SQL_TEAM_USERS)
            .bind(team_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| TeamUserRow {
                id: row.get("id"),
                fullname: row.get("fullname"),
                photo_id: row.get("photo_id"),
                email: row.get("email"),
            })
            .collect())
    }

    async fn team_invitations(
        &self,
        team_id: Uuid,
        now_ms: i64,
    ) -> Result<Vec<TeamInvitationRow>, Cause> {
        let rows = sqlx::query(SQL_TEAM_INVITATIONS)
            .bind(now_ms)
            .bind(team_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| TeamInvitationRow {
                email: row.get("email"),
                role: row.get("role"),
                expired: row.get("expired"),
            })
            .collect())
    }

    async fn create_team(
        &self,
        profile_id: Uuid,
        name: &str,
        features: &[String],
        is_default: bool,
        now_ms: i64,
    ) -> Result<CreatedTeam, Cause> {
        let mut tx = self.database.begin().await?;
        let team_id = Uuid::new_v4();
        let row = sqlx::query(SQL_INSERT_TEAM)
            .bind(team_id)
            .bind(name)
            .bind(features)
            .bind(is_default)
            .bind(now_ms)
            .bind(now_ms)
            .fetch_one(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query(SQL_INSERT_TEAM_OWNER)
            .bind(Uuid::new_v4())
            .bind(team_id)
            .bind(profile_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        let project_id = Uuid::new_v4();
        sqlx::query(SQL_INSERT_DEFAULT_PROJECT)
            .bind(project_id)
            .bind(team_id)
            .bind(now_ms)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query(SQL_INSERT_PROJECT_OWNER)
            .bind(Uuid::new_v4())
            .bind(project_id)
            .bind(profile_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;

        let stored: Option<Vec<String>> = row.try_get("features").map_err(db::map_sqlx)?;
        Ok(CreatedTeam {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            name: row.try_get("name").map_err(db::map_sqlx)?,
            is_default: row.try_get("is_default").map_err(db::map_sqlx)?,
            features: stored.unwrap_or_default(),
            photo_id: row.try_get("photo_id").map_err(db::map_sqlx)?,
            created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
            modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
            default_project_id: project_id,
        })
    }

    async fn rename_team(&self, team_id: Uuid, name: &str) -> Result<(), Cause> {
        let result = sqlx::query(
            "UPDATE team SET name = $2 \
              WHERE id = $1 \
                AND deleted_at IS NULL",
        )
        .bind(team_id)
        .bind(name)
        .execute(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        if result.rows_affected() == 0 {
            return Err(not_found());
        }
        Ok(())
    }

    async fn set_team_photo(&self, team_id: Uuid, photo_id: Uuid) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        let row = sqlx::query(
            "SELECT photo_id FROM team \
              WHERE id = $1 AND deleted_at IS NULL \
              FOR UPDATE",
        )
        .bind(team_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Err(not_found());
        };
        let previous: Option<Uuid> = row.try_get("photo_id").map_err(db::map_sqlx)?;
        if let Some(previous) = previous {
            sqlx::query("UPDATE storage_object SET touched_at = now() WHERE id = $1")
                .bind(previous)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }
        sqlx::query("UPDATE team SET photo_id = $2 WHERE id = $1")
            .bind(team_id)
            .bind(photo_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn delete_team(
        &self,
        team_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause> {
        self.soft_delete_team(team_id, false, deleted_at_ms, now_ms, queue)
            .await
    }

    async fn team_member(
        &self,
        team_id: Uuid,
        member_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        let row = sqlx::query(
            "SELECT COALESCE(is_owner, false) AS is_owner, \
                    COALESCE(is_admin, false) AS is_admin, \
                    COALESCE(can_edit, false) AS can_edit \
               FROM team_profile_rel \
              WHERE team_id = $1 \
                AND profile_id = $2",
        )
        .bind(team_id)
        .bind(member_id)
        .fetch_optional(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        row.map(|row| {
            Ok(RoleFlags {
                is_owner: row.try_get("is_owner").map_err(db::map_sqlx)?,
                is_admin: row.try_get("is_admin").map_err(db::map_sqlx)?,
                can_edit: row.try_get("can_edit").map_err(db::map_sqlx)?,
            })
        })
        .transpose()
    }

    async fn team_member_count(&self, team_id: Uuid) -> Result<i64, Cause> {
        let row =
            sqlx::query("SELECT count(*) AS member_count FROM team_profile_rel WHERE team_id = $1")
                .bind(team_id)
                .fetch_one(self.database.pool())
                .await
                .map_err(db::map_sqlx)?;
        row.try_get("member_count").map_err(db::map_sqlx)
    }

    async fn set_team_member_role(
        &self,
        team_id: Uuid,
        member_id: Uuid,
        role: TeamRole,
        clear_owner_for: Option<Uuid>,
    ) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        if let Some(previous_owner) = clear_owner_for {
            sqlx::query(
                "UPDATE team_profile_rel SET is_owner = false \
                  WHERE team_id = $1 \
                    AND profile_id = $2",
            )
            .bind(team_id)
            .bind(previous_owner)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        }
        let flags = role.flags();
        sqlx::query(
            "UPDATE team_profile_rel \
                SET is_owner = $3, is_admin = $4, can_edit = $5 \
              WHERE team_id = $1 \
                AND profile_id = $2",
        )
        .bind(team_id)
        .bind(member_id)
        .bind(flags.is_owner)
        .bind(flags.is_admin)
        .bind(flags.can_edit)
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn remove_team_member(&self, team_id: Uuid, member_id: Uuid) -> Result<(), Cause> {
        sqlx::query(
            "DELETE FROM team_profile_rel \
              WHERE team_id = $1 \
                AND profile_id = $2",
        )
        .bind(team_id)
        .bind(member_id)
        .execute(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn leave_team(
        &self,
        team_id: Uuid,
        profile_id: Uuid,
        reassign_to: Option<Uuid>,
    ) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        if let Some(target) = reassign_to {
            sqlx::query(
                "UPDATE team_profile_rel SET is_owner = false \
                  WHERE team_id = $1 \
                    AND profile_id = $2",
            )
            .bind(team_id)
            .bind(profile_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

            sqlx::query(
                "UPDATE team_profile_rel \
                    SET is_owner = true, is_admin = true, can_edit = true \
                  WHERE team_id = $1 \
                    AND profile_id = $2",
            )
            .bind(team_id)
            .bind(target)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        }

        sqlx::query(
            "DELETE FROM team_profile_rel \
              WHERE team_id = $1 \
                AND profile_id = $2",
        )
        .bind(team_id)
        .bind(profile_id)
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn update_invitation_role(
        &self,
        team_id: Uuid,
        email: &str,
        role: TeamRole,
    ) -> Result<(), Cause> {
        sqlx::query(
            "UPDATE team_invitation \
                SET role = $3, updated_at = now() \
              WHERE team_id = $1 \
                AND email_to = $2",
        )
        .bind(team_id)
        .bind(email)
        .bind(role.name())
        .execute(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn delete_invitation(&self, team_id: Uuid, email: &str) -> Result<Option<Uuid>, Cause> {
        let row = sqlx::query(
            "DELETE FROM team_invitation \
              WHERE team_id = $1 \
                AND email_to = $2 \
          RETURNING id",
        )
        .bind(team_id)
        .bind(email)
        .fetch_optional(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        Ok(row.map(|row| row.get("id")))
    }
}

/// `not-found/object-not-found` for a row that vanished between the
/// permission check and the write.
fn not_found() -> Cause {
    use transit::Value;
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("not-found")),
        (Value::kw("code"), Value::kw("object-not-found")),
        (Value::kw("hint"), Value::str("not found")),
    ]))
}

#[async_trait]
impl NitrateTeamStore for PgTeamStore {
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        self.role_flags(profile_id, team_id).await
    }

    async fn team_member_ids(&self, team_id: Uuid) -> Result<Vec<Uuid>, Cause> {
        let rows = sqlx::query(SQL_TEAM_MEMBER_IDS)
            .bind(team_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| row.try_get("profile_id").map_err(db::map_sqlx))
            .collect()
    }

    async fn team_invitation_emails(&self, team_id: Uuid) -> Result<Vec<String>, Cause> {
        let rows = sqlx::query(SQL_TEAM_INVITATION_EMAILS)
            .bind(team_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| row.try_get("email").map_err(db::map_sqlx))
            .collect()
    }

    async fn organization_teams_for_profile(
        &self,
        profile_id: Uuid,
        team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamRow>, Cause> {
        if team_ids.is_empty() {
            return Ok(Vec::new());
        }
        let rows = sqlx::query(SQL_NITRATE_ORGANIZATION_TEAMS)
            .bind(profile_id)
            .bind(team_ids)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                let member_ids: Option<Vec<Uuid>> =
                    row.try_get("member_ids").map_err(db::map_sqlx)?;
                Ok(NitrateTeamRow {
                    id: row.try_get("id").map_err(db::map_sqlx)?,
                    name: row.try_get("name").map_err(db::map_sqlx)?,
                    is_owner: row.try_get("is_owner").map_err(db::map_sqlx)?,
                    member_count: row.try_get("num_members").map_err(db::map_sqlx)?,
                    member_ids: member_ids.unwrap_or_default(),
                })
            })
            .collect()
    }

    async fn team_file_counts(&self, team_ids: &[Uuid]) -> Result<HashMap<Uuid, i64>, Cause> {
        if team_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = sqlx::query(SQL_NITRATE_TEAM_FILE_COUNTS)
            .bind(team_ids)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let mut counts = HashMap::with_capacity(rows.len());
        for row in rows {
            let team_id: Uuid = row.try_get("team_id").map_err(db::map_sqlx)?;
            let total: i64 = row.try_get("total").map_err(db::map_sqlx)?;
            counts.insert(team_id, total);
        }
        Ok(counts)
    }

    async fn team_member_rows(
        &self,
        team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamMemberRow>, Cause> {
        if team_ids.is_empty() {
            return Ok(Vec::new());
        }
        let rows = sqlx::query(SQL_NITRATE_TEAM_MEMBERS)
            .bind(team_ids)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(NitrateTeamMemberRow {
                    team_id: row.try_get("team_id").map_err(db::map_sqlx)?,
                    id: row.try_get("id").map_err(db::map_sqlx)?,
                    name: row.try_get("name").map_err(db::map_sqlx)?,
                    email: row.try_get("email").map_err(db::map_sqlx)?,
                    is_admin: row.try_get("is_admin").map_err(db::map_sqlx)?,
                })
            })
            .collect()
    }

    async fn team_is_default(&self, team_id: Uuid) -> Result<Option<bool>, Cause> {
        let row = sqlx::query(
            "SELECT is_default FROM team \
              WHERE id = $1 \
                AND deleted_at IS NULL",
        )
        .bind(team_id)
        .fetch_optional(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        row.map(|row| row.try_get("is_default").map_err(db::map_sqlx))
            .transpose()
    }

    async fn leave_team(
        &self,
        team_id: Uuid,
        profile_id: Uuid,
        reassign_to: Option<Uuid>,
    ) -> Result<(), Cause> {
        <Self as TeamStore>::leave_team(self, team_id, profile_id, reassign_to).await
    }

    async fn delete_team(
        &self,
        team_id: Uuid,
        allow_default: bool,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause> {
        self.soft_delete_team(team_id, allow_default, deleted_at_ms, now_ms, queue)
            .await
    }

    async fn prefix_team_name_and_unset_default(
        &self,
        team_id: Uuid,
        prefix: &str,
    ) -> Result<(), Cause> {
        sqlx::query(
            "UPDATE team \
                SET name = $2 || name, \
                    is_default = FALSE \
              WHERE id = $1",
        )
        .bind(team_id)
        .bind(prefix)
        .execute(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;
        Ok(())
    }
}

#[async_trait]
impl TeamCreationStore for PgTeamStore {
    async fn create_team_with_invitations(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
        name: &str,
        features: &[String],
        now_ms: i64,
        invitations: Vec<NewInvitation>,
        queue: &str,
    ) -> Result<CreatedTeam, Cause> {
        let mut tx = self.database.begin().await?;
        let row = sqlx::query(SQL_INSERT_TEAM)
            .bind(team_id)
            .bind(name)
            .bind(features)
            .bind(false)
            .bind(now_ms)
            .bind(now_ms)
            .fetch_one(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query(SQL_INSERT_TEAM_OWNER)
            .bind(Uuid::new_v4())
            .bind(team_id)
            .bind(profile_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        let project_id = Uuid::new_v4();
        sqlx::query(SQL_INSERT_DEFAULT_PROJECT)
            .bind(project_id)
            .bind(team_id)
            .bind(now_ms)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query(SQL_INSERT_PROJECT_OWNER)
            .bind(Uuid::new_v4())
            .bind(project_id)
            .bind(profile_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        crate::invitation::upsert_invitations_tx(&mut tx, invitations, queue).await?;

        tx.commit().await.map_err(db::map_sqlx)?;

        let stored: Option<Vec<String>> = row.try_get("features").map_err(db::map_sqlx)?;
        Ok(CreatedTeam {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            name: row.try_get("name").map_err(db::map_sqlx)?,
            is_default: row.try_get("is_default").map_err(db::map_sqlx)?,
            features: stored.unwrap_or_default(),
            photo_id: row.try_get("photo_id").map_err(db::map_sqlx)?,
            created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
            modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
            default_project_id: project_id,
        })
    }
}
