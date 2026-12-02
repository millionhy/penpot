//! Team invitation rows and the invite mail task (M29).
//!
//! Restates the reads and the upsert of
//! `app.rpc.commands.teams-invitations`:
//!
//! * `sql:upsert-team-invitation` keeps the original `created_by` on
//!   conflict and refreshes `role`, `valid_until` and `updated_at`;
//! * `sql:check-recent-invitation` looks at the row's `updated_at` before
//!   the upsert, so a repeated request within five minutes does not mail
//!   twice;
//! * the `sendmail` task is inserted in the same transaction as the row.
//!
//! `props.notifications.email-invites` comes from the profile props Transit
//! document the profile adapter already decodes.

use std::collections::BTreeSet;

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::invitations::{
    AccessFile, AccessOwner, AccessRequester, AccessTeam, EmailReports, InvitationDetails,
    InvitationStore, InviteTeam, InviteeProfile, InviterProfile, NewAccessRequest, NewInvitation,
    StoredInvitation, TeamAccessStore,
};
use rpc::commands::projects::RoleFlags;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

use crate::task;

/// `sql:team-permissions`, folded like `teams/get-permissions`.
const SQL_TEAM_PERMISSIONS: &str = "SELECT count(*) AS row_count, \
        COALESCE(bool_or(COALESCE(tpr.is_owner, false)), false) AS is_owner, \
        COALESCE(bool_or(COALESCE(tpr.is_admin, false)), false) AS is_admin, \
        COALESCE(bool_or(COALESCE(tpr.can_edit, false)), false) AS can_edit \
   FROM team_profile_rel AS tpr \
   JOIN team AS t ON (t.id = tpr.team_id) \
  WHERE tpr.profile_id = $1 \
    AND tpr.team_id = $2 \
    AND t.deleted_at IS NULL";

/// The live team the invitation belongs to.
const SQL_TEAM: &str = "SELECT id, name FROM team \
  WHERE id = $1 AND deleted_at IS NULL";

/// `create-team-access-request`: the requester profile.
const SQL_ACCESS_PROFILE: &str = "SELECT fullname, email, is_muted FROM profile \
  WHERE id = $1 AND deleted_at IS NULL";

/// `create-team-access-request`: the team when the request names one.
const SQL_ACCESS_TEAM: &str = "SELECT id, name, is_default FROM team \
  WHERE id = $1 AND deleted_at IS NULL";

/// `sql:get-team-by-file`.
const SQL_ACCESS_TEAM_BY_FILE: &str = "SELECT t.id, t.name, t.is_default \
   FROM team AS t \
   JOIN project AS p ON (p.team_id = t.id) \
   JOIN file AS f ON (f.project_id = p.id) \
  WHERE f.id = $1 AND t.deleted_at IS NULL";

/// `sql:get-team-owner`, live profiles only.
const SQL_ACCESS_TEAM_OWNER: &str = "SELECT p.email \
   FROM profile AS p \
   JOIN team_profile_rel AS r ON (r.profile_id = p.id) \
  WHERE r.team_id = $1 AND r.is_owner IS TRUE AND p.deleted_at IS NULL \
  LIMIT 1";

/// The file name and first page of a file access request.
const SQL_ACCESS_FILE: &str = "SELECT name, data->'pages'->>0 AS page_id \
   FROM file WHERE id = $1 AND deleted_at IS NULL";

/// `check-existing-team-access-request`.
const SQL_ACCESS_REQUEST: &str = "SELECT \
        (extract(epoch FROM valid_until) * 1000)::bigint AS valid_until_ms \
   FROM team_access_request \
  WHERE team_id = $1 AND requester_id = $2";

/// `sql:upsert-team-access-request`.
const SQL_UPSERT_ACCESS_REQUEST: &str = "INSERT INTO team_access_request \
        (id, team_id, requester_id, valid_until, auto_join_until) \
   VALUES ($1, $2, $3, \
           to_timestamp($4::bigint::double precision / 1000.0), \
           to_timestamp($5::bigint::double precision / 1000.0)) \
   ON CONFLICT (team_id, requester_id) \
   DO UPDATE SET valid_until = \
                 to_timestamp($4::bigint::double precision / 1000.0), \
                 auto_join_until = \
                 to_timestamp($5::bigint::double precision / 1000.0), \
                 updated_at = now()";

/// The inviting profile.
const SQL_PROFILE: &str = "SELECT id, fullname, is_muted FROM profile \
  WHERE id = $1 AND deleted_at IS NULL";

/// `profile/get-profile-by-email` for the invited address.
const SQL_PROFILE_BY_EMAIL: &str = "SELECT id, email, is_muted, props::text AS props \
   FROM profile \
  WHERE email = $1 AND deleted_at IS NULL";

/// One invitation row.
const SQL_INVITATION: &str = "SELECT role, created_by, email_to, \
        (extract(epoch FROM valid_until) * 1000)::bigint AS valid_until_ms \
   FROM team_invitation \
  WHERE team_id = $1 AND email_to = $2";

/// `sql:team-members` reduced to the email.
const SQL_MEMBER_EMAILS: &str = "SELECT p.email \
   FROM team_profile_rel AS tp \
   JOIN profile AS p ON (p.id = tp.profile_id) \
  WHERE tp.team_id = $1";

/// `has-bounce-reports?` / `has-complaint-reports?` with threshold 1.
const SQL_EMAIL_REPORTS: &str = "SELECT \
        count(*) FILTER (WHERE type = 'bounce') AS bounces, \
        count(*) FILTER (WHERE type = 'complaint') AS complaints \
   FROM global_complaint_report \
  WHERE email = $1";

/// `sql:check-recent-invitation`.
const SQL_RECENT_INVITATION: &str = "SELECT 1 FROM team_invitation \
  WHERE team_id = $1 AND email_to = $2 \
    AND updated_at > now() - interval '5 minutes' \
  LIMIT 1";

/// `sql:upsert-team-invitation`.
const SQL_UPSERT_INVITATION: &str = "INSERT INTO team_invitation \
        (id, team_id, org_id, email_to, created_by, role, valid_until) \
   VALUES ($1, $2, NULL, $3, $4, $5, \
           to_timestamp($6::bigint::double precision / 1000.0)) \
   ON CONFLICT (team_id, email_to) DO UPDATE \
           SET role = EXCLUDED.role, \
               valid_until = EXCLUDED.valid_until, \
               updated_at = now()";

/// PostgreSQL invitation store.
#[derive(Debug, Clone)]
pub struct PgInvitationStore {
    database: Database,
}

impl PgInvitationStore {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    #[must_use]
    pub fn database(&self) -> &Database {
        &self.database
    }
}

#[async_trait]
impl InvitationStore for PgInvitationStore {
    async fn team_permissions(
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

    async fn team(&self, team_id: Uuid) -> Result<Option<InviteTeam>, Cause> {
        let row = sqlx::query(SQL_TEAM)
            .bind(team_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(InviteTeam {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            name: row.try_get("name").map_err(db::map_sqlx)?,
        }))
    }

    async fn profile(&self, profile_id: Uuid) -> Result<Option<InviterProfile>, Cause> {
        let row = sqlx::query(SQL_PROFILE)
            .bind(profile_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(InviterProfile {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            fullname: row.try_get("fullname").map_err(db::map_sqlx)?,
            is_muted: row.try_get("is_muted").map_err(db::map_sqlx)?,
        }))
    }

    async fn profile_by_email(&self, email: &str) -> Result<Option<InviteeProfile>, Cause> {
        let row = sqlx::query(SQL_PROFILE_BY_EMAIL)
            .bind(email)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let props: Option<String> = row.try_get("props").map_err(db::map_sqlx)?;
        Ok(Some(InviteeProfile {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            email: row.try_get("email").map_err(db::map_sqlx)?,
            is_muted: row.try_get("is_muted").map_err(db::map_sqlx)?,
            allow_email_invites: allow_email_invites(props),
        }))
    }

    async fn invitation(
        &self,
        team_id: Uuid,
        email: &str,
    ) -> Result<Option<InvitationDetails>, Cause> {
        let row = sqlx::query(SQL_INVITATION)
            .bind(team_id)
            .bind(email)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(InvitationDetails {
            role: row.try_get("role").map_err(db::map_sqlx)?,
            created_by: row.try_get("created_by").map_err(db::map_sqlx)?,
            email_to: row.try_get("email_to").map_err(db::map_sqlx)?,
            valid_until_ms: row.try_get("valid_until_ms").map_err(db::map_sqlx)?,
        }))
    }

    async fn member_emails(&self, team_id: Uuid) -> Result<BTreeSet<String>, Cause> {
        let rows = sqlx::query(SQL_MEMBER_EMAILS)
            .bind(team_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| row.get::<String, _>("email").trim().to_lowercase())
            .collect())
    }

    async fn email_reports(&self, email: &str) -> Result<EmailReports, Cause> {
        let row = sqlx::query(SQL_EMAIL_REPORTS)
            .bind(email)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let bounces: i64 = row.try_get("bounces").map_err(db::map_sqlx)?;
        let complaints: i64 = row.try_get("complaints").map_err(db::map_sqlx)?;
        Ok(EmailReports {
            bounce: bounces >= 1,
            complaint: complaints >= 1,
        })
    }

    async fn upsert_invitations(
        &self,
        invitations: Vec<NewInvitation>,
        queue: &str,
    ) -> Result<Vec<StoredInvitation>, Cause> {
        let mut tx = self.database.begin().await?;
        let stored = upsert_invitations_tx(&mut tx, invitations, queue).await?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(stored)
    }
}

/// Upsert every invitation row and enqueue its `sendmail` inside `tx`.
///
/// Both `create-team-invitations` and `create-team-with-invitations` use it
/// so a batch commits as one transaction, like Clojure's `db/tx-run!`.
pub(crate) async fn upsert_invitations_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    invitations: Vec<NewInvitation>,
    queue: &str,
) -> Result<Vec<StoredInvitation>, Cause> {
    let mut stored = Vec::with_capacity(invitations.len());
    for invitation in invitations {
        let recent = sqlx::query(SQL_RECENT_INVITATION)
            .bind(invitation.team_id)
            .bind(&invitation.email)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db::map_sqlx)?
            .is_some();

        sqlx::query(SQL_UPSERT_INVITATION)
            .bind(invitation.id)
            .bind(invitation.team_id)
            .bind(&invitation.email)
            .bind(invitation.created_by)
            .bind(invitation.role.name())
            .bind(invitation.valid_until_ms)
            .execute(&mut **tx)
            .await
            .map_err(db::map_sqlx)?;

        if let Some(mail) = invitation.mail {
            if !recent {
                task::enqueue_sendmail(tx, &mail, queue, invitation.now_ms)
                    .await
                    .map_err(db::map_sqlx)?;
            }
        }

        stored.push(StoredInvitation { recent });
    }
    Ok(stored)
}

/// `allow-invitation-emails?`: a missing profile or an unreadable props
/// document allows the mail; only an explicit `:none` blocks it.
pub(crate) fn allow_email_invites(props: Option<String>) -> bool {
    let Some(props) = props else {
        return true;
    };
    let Ok(Value::Map(map)) = transit::decode(&props) else {
        return true;
    };
    let Some(Value::Map(notifications)) = map.get_kw("notifications") else {
        return true;
    };
    !matches!(
        notifications.get_kw("email-invites"),
        Some(Value::Keyword(value)) if value == "none"
    )
}

/// `create-team-access-request` reads and the request upsert.
#[async_trait]
impl TeamAccessStore for PgInvitationStore {
    async fn profile(&self, profile_id: Uuid) -> Result<Option<AccessRequester>, Cause> {
        let row = sqlx::query(SQL_ACCESS_PROFILE)
            .bind(profile_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| {
            Ok(AccessRequester {
                fullname: row.try_get("fullname").map_err(db::map_sqlx)?,
                email: row.try_get("email").map_err(db::map_sqlx)?,
                is_muted: row.try_get("is_muted").map_err(db::map_sqlx)?,
            })
        })
        .transpose()
    }

    async fn team(&self, team_id: Uuid) -> Result<Option<AccessTeam>, Cause> {
        let row = sqlx::query(SQL_ACCESS_TEAM)
            .bind(team_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(access_team).transpose()
    }

    async fn team_for_file(&self, file_id: Uuid) -> Result<Option<AccessTeam>, Cause> {
        let row = sqlx::query(SQL_ACCESS_TEAM_BY_FILE)
            .bind(file_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(access_team).transpose()
    }

    async fn team_owner(&self, team_id: Uuid) -> Result<Option<AccessOwner>, Cause> {
        let row = sqlx::query(SQL_ACCESS_TEAM_OWNER)
            .bind(team_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| {
            Ok(AccessOwner {
                email: row.try_get("email").map_err(db::map_sqlx)?,
            })
        })
        .transpose()
    }

    async fn file(&self, file_id: Uuid) -> Result<Option<AccessFile>, Cause> {
        let row = sqlx::query(SQL_ACCESS_FILE)
            .bind(file_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let page_id: Option<String> = row.try_get("page_id").map_err(db::map_sqlx)?;
        let page_id = page_id
            .and_then(|value| Uuid::parse_str(&value).ok())
            .ok_or_else(|| Cause::other("the file has no first page"))?;
        Ok(Some(AccessFile {
            name: row.try_get("name").map_err(db::map_sqlx)?,
            page_id,
        }))
    }

    async fn email_reports(&self, email: &str) -> Result<EmailReports, Cause> {
        let row = sqlx::query(SQL_EMAIL_REPORTS)
            .bind(email)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(EmailReports {
            bounce: row.try_get::<i64, _>("bounces").map_err(db::map_sqlx)? > 0,
            complaint: row.try_get::<i64, _>("complaints").map_err(db::map_sqlx)? > 0,
        })
    }

    async fn access_request(
        &self,
        team_id: Uuid,
        requester_id: Uuid,
    ) -> Result<Option<i64>, Cause> {
        let row = sqlx::query(SQL_ACCESS_REQUEST)
            .bind(team_id)
            .bind(requester_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| row.try_get("valid_until_ms").map_err(db::map_sqlx))
            .transpose()
    }

    async fn upsert_access_request(
        &self,
        request: NewAccessRequest,
        mail: Value,
        queue: &str,
        now_ms: i64,
    ) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        sqlx::query(SQL_UPSERT_ACCESS_REQUEST)
            .bind(request.id)
            .bind(request.team_id)
            .bind(request.requester_id)
            .bind(request.valid_until_ms)
            .bind(request.auto_join_until_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        task::enqueue_sendmail(&mut tx, &mail, queue, now_ms)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

fn access_team(row: sqlx::postgres::PgRow) -> Result<AccessTeam, Cause> {
    Ok(AccessTeam {
        id: row.try_get("id").map_err(db::map_sqlx)?,
        name: row.try_get("name").map_err(db::map_sqlx)?,
        is_default: row.try_get("is_default").map_err(db::map_sqlx)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(entries: impl IntoIterator<Item = (Value, Value)>) -> String {
        transit::encode(&Value::map(entries))
    }

    #[test]
    fn email_invites_defaults_to_allowed() {
        assert!(allow_email_invites(None));
        assert!(allow_email_invites(Some("not transit".to_owned())));
        assert!(allow_email_invites(Some(props(std::iter::empty()))));
    }

    #[test]
    fn email_invites_none_blocks_the_mail() {
        let notifications = Value::map([(Value::kw("email-invites"), Value::kw("none"))]);
        let document = props([(Value::kw("notifications"), notifications)]);
        assert!(!allow_email_invites(Some(document)));
    }

    #[test]
    fn email_invites_all_allows_the_mail() {
        let notifications = Value::map([(Value::kw("email-invites"), Value::kw("all"))]);
        let document = props([(Value::kw("notifications"), notifications)]);
        assert!(allow_email_invites(Some(document)));
    }
}
