//! PostgreSQL adapter for the management reads (M122/M123).
//!
//! Restates the SQL constants of `app.rpc.management.nitrate` that back
//! `get-teams-summary`, `get-managed-profiles` and
//! `get-organization-member-team-counts`.

use async_trait::async_trait;
use errors::Cause;
use rpc::commands::management::{ManagedProfile, ManagementStore, MemberTeamCount, TeamSummary};
use sqlx::Row;
use uuid::Uuid;

use crate::profile::PgProfileStore;

const SQL_TEAMS_SUMMARY: &str = "SELECT t.id, t.name, t.is_default \
   FROM team AS t \
  WHERE t.id = ANY($1) \
    AND t.deleted_at IS NULL";

const SQL_TEAMS_FILES_COUNT: &str = "SELECT COUNT(f.*) AS count \
   FROM file AS f \
   JOIN project AS p ON f.project_id = p.id \
   JOIN team AS t ON t.id = p.team_id \
  WHERE p.team_id = ANY($1) \
    AND t.deleted_at IS NULL \
    AND p.deleted_at IS NULL \
    AND f.deleted_at IS NULL";

const SQL_MANAGED_PROFILES: &str = "SELECT DISTINCT p.id, p.fullname AS name, \
        p.email \
   FROM profile p \
   JOIN team_profile_rel tpr_member ON tpr_member.profile_id = p.id \
  WHERE p.id <> $1 \
    AND EXISTS (SELECT 1 \
                  FROM team_profile_rel tpr_owner \
                  JOIN team t ON t.id = tpr_owner.team_id \
                 WHERE tpr_owner.profile_id = $1 \
                   AND tpr_owner.team_id = tpr_member.team_id \
                   AND tpr_owner.is_owner IS TRUE \
                   AND t.is_default IS FALSE \
                   AND t.deleted_at IS NULL)";

const SQL_ORGANIZATION_MEMBER_TEAM_COUNTS: &str =
    "SELECT tpr.profile_id, COUNT(DISTINCT t.id) AS team_count \
       FROM team_profile_rel AS tpr \
       JOIN team AS t ON t.id = tpr.team_id \
      WHERE t.id = ANY($1) \
        AND t.deleted_at IS NULL \
        AND t.is_default IS FALSE \
   GROUP BY tpr.profile_id";

const SQL_PROFILE_EMAILS: &str = "SELECT email FROM profile \
  WHERE id = ANY($1) \
    AND deleted_at IS NULL";

const SQL_EXISTS_NON_MEMBER_INVITATIONS: &str = "SELECT EXISTS (SELECT 1 FROM team_invitation \
                     WHERE team_id = ANY($1) \
                       AND email_to <> ALL($2)) AS non_member";

const SQL_DELETE_NON_MEMBER_INVITATIONS: &str = "DELETE FROM team_invitation \
  WHERE team_id = ANY($1) \
    AND email_to <> ALL($2) \
 RETURNING email_to";

#[async_trait]
impl ManagementStore for PgProfileStore {
    async fn teams_summary(&self, ids: &[Uuid]) -> Result<Vec<TeamSummary>, Cause> {
        let rows = sqlx::query(SQL_TEAMS_SUMMARY)
            .bind(ids)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(TeamSummary {
                    id: row.try_get("id").map_err(db::map_sqlx)?,
                    name: row.try_get("name").map_err(db::map_sqlx)?,
                    is_default: row.try_get("is_default").map_err(db::map_sqlx)?,
                })
            })
            .collect()
    }

    async fn teams_files_count(&self, ids: &[Uuid]) -> Result<i64, Cause> {
        let row = sqlx::query(SQL_TEAMS_FILES_COUNT)
            .bind(ids)
            .fetch_one(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        row.try_get("count").map_err(db::map_sqlx)
    }

    async fn managed_profiles(&self, profile_id: Uuid) -> Result<Vec<ManagedProfile>, Cause> {
        let rows = sqlx::query(SQL_MANAGED_PROFILES)
            .bind(profile_id)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(ManagedProfile {
                    id: row.try_get("id").map_err(db::map_sqlx)?,
                    name: row.try_get("name").map_err(db::map_sqlx)?,
                    email: row.try_get("email").map_err(db::map_sqlx)?,
                })
            })
            .collect()
    }

    async fn organization_member_team_counts(
        &self,
        team_ids: &[Uuid],
    ) -> Result<Vec<MemberTeamCount>, Cause> {
        let rows = sqlx::query(SQL_ORGANIZATION_MEMBER_TEAM_COUNTS)
            .bind(team_ids)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(MemberTeamCount {
                    profile_id: row.try_get("profile_id").map_err(db::map_sqlx)?,
                    team_count: row.try_get("team_count").map_err(db::map_sqlx)?,
                })
            })
            .collect()
    }

    async fn update_theme(&self, profile_id: Uuid, theme: &str) -> Result<(), Cause> {
        let result =
            sqlx::query("UPDATE profile SET theme = $2 WHERE id = $1 AND deleted_at IS NULL")
                .bind(profile_id)
                .bind(theme)
                .execute(self.database().pool())
                .await
                .map_err(db::map_sqlx)?;
        if result.rows_affected() == 0 {
            // `profile/get-profile` uses `db/get-by-id`, whose miss is
            // `not-found/object-not-found`.
            return Err(Cause::error(transit::Value::map([
                (transit::Value::kw("type"), transit::Value::kw("not-found")),
                (
                    transit::Value::kw("code"),
                    transit::Value::kw("object-not-found"),
                ),
                (
                    transit::Value::kw("hint"),
                    transit::Value::str("database object not found"),
                ),
            ])));
        }
        Ok(())
    }

    async fn profile_emails(&self, ids: &[Uuid]) -> Result<Vec<String>, Cause> {
        let rows = sqlx::query(SQL_PROFILE_EMAILS)
            .bind(ids)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| row.try_get("email").map_err(db::map_sqlx))
            .collect()
    }

    async fn non_member_invitation_exists(
        &self,
        team_ids: &[Uuid],
        emails: &[String],
    ) -> Result<bool, Cause> {
        let row = sqlx::query(SQL_EXISTS_NON_MEMBER_INVITATIONS)
            .bind(team_ids)
            .bind(emails)
            .fetch_one(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        row.try_get("non_member").map_err(db::map_sqlx)
    }

    async fn delete_non_member_invitations(
        &self,
        team_ids: &[Uuid],
        member_ids: &[Uuid],
    ) -> Result<(), Cause> {
        let mut tx = self.database().begin().await?;
        let rows = sqlx::query(SQL_PROFILE_EMAILS)
            .bind(member_ids)
            .fetch_all(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let emails: Vec<String> = rows
            .into_iter()
            .map(|row| row.try_get("email").map_err(db::map_sqlx))
            .collect::<Result<_, _>>()?;
        sqlx::query(SQL_DELETE_NON_MEMBER_INVITATIONS)
            .bind(team_ids)
            .bind(&emails)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}
