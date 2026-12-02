//! PostgreSQL adapter for the Nitrate commands' profile read.

use std::collections::HashMap;

use async_trait::async_trait;
use errors::Cause;
use rpc::commands::invitations::{EmailReports, InviteeProfile, InviterProfile};
use rpc::commands::nitrate::{
    NewOrganizationInvitation, NitrateInvitationStore, NitrateOrganizationInviteStore,
    NitrateOrganizationStore, NitrateProfileStore, NitrateReassignStore, NitrateRenewalStore,
    NitrateSsoChangeStore, NitrateTeamDetailStore, OrganizationInvitation, SsoMailProfile,
    SsoSessionStore, StoredOrganizationInvitation, TeamDetailRow,
};
use rpc::commands::teams::TeamStore;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

use crate::invitation::allow_email_invites;
use crate::task;

/// `(db/get cfg :profile {:id profile-id})`, which skips soft-deleted rows.
const SQL_PROFILE_EMAIL: &str = "SELECT email FROM profile \
  WHERE id = $1 AND deleted_at IS NULL";

/// `sql:get-profiles-by-emails`, which skips soft-deleted rows.
const SQL_PROFILE_IDS_BY_EMAILS: &str = "SELECT id, email FROM profile \
  WHERE email = ANY($1) AND deleted_at IS NULL";

/// Reads the email of one profile.
#[derive(Debug, Clone)]
pub struct PgNitrateProfiles {
    database: db::Database,
}

impl PgNitrateProfiles {
    #[must_use]
    pub fn new(database: db::Database) -> Self {
        Self { database }
    }
}

#[async_trait]
impl NitrateProfileStore for PgNitrateProfiles {
    async fn profile_email(&self, profile_id: Uuid) -> Result<Option<String>, Cause> {
        let row = sqlx::query(SQL_PROFILE_EMAIL)
            .bind(profile_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| row.try_get("email").map_err(db::map_sqlx))
            .transpose()
    }

    async fn profile_ids_by_emails(&self, emails: &[String]) -> Result<Vec<(String, Uuid)>, Cause> {
        let rows = sqlx::query(SQL_PROFILE_IDS_BY_EMAILS)
            .bind(emails)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                let email: String = row.try_get("email").map_err(db::map_sqlx)?;
                let id: Uuid = row.try_get("id").map_err(db::map_sqlx)?;
                Ok((email, id))
            })
            .collect()
    }
}

/// `http_session_v2.props` is verbose Transit JSONB.
const SQL_SESSION_PROPS: &str = "SELECT props::text AS props FROM http_session_v2 WHERE id = $1";

/// `sql:clear-organization-sso-sessions`.
const SQL_CLEAR_ORGANIZATION_SSO_SESSIONS: &str = "UPDATE http_session_v2 \
   SET props = props #- ARRAY['~:sso', $1]::text[] \
 WHERE props IS NOT NULL \
   AND jsonb_exists(props -> '~:sso', $1)";

#[async_trait]
impl SsoSessionStore for crate::PgSessionStore {
    /// `(:sso props)`, dropping entries whose value is not an instant.
    async fn sso_expiries(&self, session_id: Uuid) -> Result<HashMap<Uuid, i64>, Cause> {
        let row = sqlx::query(SQL_SESSION_PROPS)
            .bind(session_id)
            .fetch_optional(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(HashMap::new());
        };
        let text: Option<String> = row.try_get("props").map_err(db::map_sqlx)?;
        let Some(text) = text else {
            return Ok(HashMap::new());
        };
        let Ok(decoded) = transit::decode(&text) else {
            return Ok(HashMap::new());
        };
        let Some(Value::Map(sso)) = decoded.get_kw("sso") else {
            return Ok(HashMap::new());
        };
        let mut expiries = HashMap::with_capacity(sso.len());
        for (key, value) in sso.iter() {
            let organization_id = match key {
                Value::Uuid(id) => Some(*id),
                Value::Str(text) => Uuid::parse_str(text).ok(),
                _ => None,
            };
            let expiry = match value {
                Value::Instant(ms) | Value::Integer(ms) => Some(*ms),
                _ => None,
            };
            if let (Some(organization_id), Some(expiry)) = (organization_id, expiry) {
                expiries.insert(organization_id, expiry);
            }
        }
        Ok(expiries)
    }

    async fn clear_organization_sso_sessions(&self, organization_id: Uuid) -> Result<(), Cause> {
        let organization_key = format!("~u{organization_id}");
        sqlx::query(SQL_CLEAR_ORGANIZATION_SSO_SESSIONS)
            .bind(organization_key)
            .execute(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(())
    }
}

#[async_trait]
impl NitrateOrganizationStore for crate::PgTeamStore {
    /// `teams/create-default-organization-team`: the caller's default team
    /// inside an organization is a plain `Personal Projects` team.
    async fn create_default_team(
        &self,
        profile_id: Uuid,
        features: &[String],
        now_ms: i64,
    ) -> Result<Uuid, Cause> {
        let team = <Self as TeamStore>::create_team(
            self,
            profile_id,
            "Personal Projects",
            features,
            true,
            now_ms,
        )
        .await?;
        Ok(team.id)
    }

    async fn delete_team_external_invitations(
        &self,
        team_id: Uuid,
        emails: &[String],
    ) -> Result<(), Cause> {
        sqlx::query(
            "DELETE FROM team_invitation \
              WHERE team_id = $1 \
                AND email_to = ANY($2) \
                AND valid_until > now()",
        )
        .bind(team_id)
        .bind(emails)
        .execute(self.database().pool())
        .await
        .map_err(db::map_sqlx)?;
        Ok(())
    }
}

/// `sql:get-organization-invitations` of `app.rpc.nitrate.organization-helper`.
const SQL_ORGANIZATION_INVITATIONS: &str = "SELECT DISTINCT ON (email_to) \
        ti.id, \
        ti.org_id AS organization_id, \
        ti.email_to AS email, \
        (EXTRACT(EPOCH FROM ti.created_at) * 1000)::bigint AS sent_at_ms, \
        p.fullname AS name, \
        p.id AS profile_id, \
        p.photo_id \
   FROM team_invitation AS ti \
   LEFT JOIN profile AS p \
     ON p.email = ti.email_to \
    AND p.deleted_at IS NULL \
  WHERE ti.valid_until >= now() \
    AND (ti.org_id = $1 OR ti.team_id = ANY($2)) \
  ORDER BY ti.email_to, ti.valid_until DESC, ti.created_at DESC";

/// `sql:delete-organization-invitations`.
const SQL_DELETE_ORGANIZATION_INVITATIONS: &str = "DELETE FROM team_invitation AS ti \
  WHERE ti.email_to = $1 \
    AND (ti.org_id = $2 OR ti.team_id = ANY($3))";

/// `sql:delete-all-organization-invitations`.
const SQL_DELETE_ALL_ORGANIZATION_INVITATIONS: &str = "DELETE FROM team_invitation AS ti \
  WHERE ti.org_id = $1 \
     OR ti.team_id = ANY($2)";

/// `sql:get-profile-emails-by-ids`.
const SQL_PROFILE_EMAILS_BY_IDS: &str = "SELECT email \
   FROM profile \
  WHERE id = ANY($1) \
    AND deleted_at IS NULL";

/// `sql:exists-non-member-organization-team-invitations`.
const SQL_EXISTS_NON_MEMBER_TEAM_INVITATIONS: &str = "SELECT EXISTS ( \
            SELECT 1 \
              FROM team_invitation \
             WHERE team_id = ANY($1) \
               AND email_to <> ALL($2) \
         ) AS non_member";

/// `sql:delete-non-member-organization-team-invitations`.
const SQL_DELETE_NON_MEMBER_TEAM_INVITATIONS: &str = "DELETE FROM team_invitation \
  WHERE team_id = ANY($1) \
    AND email_to <> ALL($2) \
 RETURNING email_to";

#[async_trait]
impl NitrateInvitationStore for crate::PgTeamStore {
    async fn organization_invitations(
        &self,
        organization_id: Uuid,
        team_ids: &[Uuid],
    ) -> Result<Vec<OrganizationInvitation>, Cause> {
        let rows = sqlx::query(SQL_ORGANIZATION_INVITATIONS)
            .bind(organization_id)
            .bind(team_ids)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(OrganizationInvitation {
                    id: row.try_get("id").map_err(db::map_sqlx)?,
                    organization_id: row.try_get("organization_id").map_err(db::map_sqlx)?,
                    email: row.try_get("email").map_err(db::map_sqlx)?,
                    sent_at_ms: row.try_get("sent_at_ms").map_err(db::map_sqlx)?,
                    name: row.try_get("name").map_err(db::map_sqlx)?,
                    profile_id: row.try_get("profile_id").map_err(db::map_sqlx)?,
                    photo_id: row.try_get("photo_id").map_err(db::map_sqlx)?,
                })
            })
            .collect()
    }

    async fn delete_organization_invitations(
        &self,
        organization_id: Uuid,
        email: &str,
        team_ids: &[Uuid],
    ) -> Result<(), Cause> {
        sqlx::query(SQL_DELETE_ORGANIZATION_INVITATIONS)
            .bind(email)
            .bind(organization_id)
            .bind(team_ids)
            .execute(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn delete_all_organization_invitations(
        &self,
        organization_id: Uuid,
        team_ids: &[Uuid],
    ) -> Result<(), Cause> {
        sqlx::query(SQL_DELETE_ALL_ORGANIZATION_INVITATIONS)
            .bind(organization_id)
            .bind(team_ids)
            .execute(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn profile_emails(&self, member_ids: &[Uuid]) -> Result<Vec<String>, Cause> {
        let rows = sqlx::query(SQL_PROFILE_EMAILS_BY_IDS)
            .bind(member_ids)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| row.try_get("email").map_err(db::map_sqlx))
            .collect()
    }

    async fn exists_non_member_team_invitations(
        &self,
        team_ids: &[Uuid],
        member_emails: &[String],
    ) -> Result<bool, Cause> {
        let row = sqlx::query(SQL_EXISTS_NON_MEMBER_TEAM_INVITATIONS)
            .bind(team_ids)
            .bind(member_emails)
            .fetch_one(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        row.try_get("non_member").map_err(db::map_sqlx)
    }

    async fn delete_non_member_team_invitations(
        &self,
        team_ids: &[Uuid],
        member_ids: &[Uuid],
    ) -> Result<(), Cause> {
        let mut tx = self.database().begin().await?;
        let rows = sqlx::query(SQL_PROFILE_EMAILS_BY_IDS)
            .bind(member_ids)
            .fetch_all(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let member_emails: Vec<String> = rows
            .into_iter()
            .map(|row| row.try_get("email").map_err(db::map_sqlx))
            .collect::<Result<_, _>>()?;
        sqlx::query(SQL_DELETE_NON_MEMBER_TEAM_INVITATIONS)
            .bind(team_ids)
            .bind(&member_emails)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

/// The inviting profile of `create-organization-invitation`.
const SQL_ORG_INVITE_INVITER: &str = "SELECT id, fullname, is_muted FROM profile \
  WHERE id = $1 AND deleted_at IS NULL";

/// `profile/get-profile-by-email` for the invited address.
const SQL_ORG_INVITE_PROFILE_BY_EMAIL: &str = "SELECT id, email, is_muted, props::text AS props \
   FROM profile \
  WHERE email = $1 AND deleted_at IS NULL";

/// `has-bounce-reports?` / `has-complaint-reports?` with threshold 1.
const SQL_ORG_INVITE_EMAIL_REPORTS: &str = "SELECT \
        count(*) FILTER (WHERE type = 'bounce') AS bounces, \
        count(*) FILTER (WHERE type = 'complaint') AS complaints \
   FROM global_complaint_report \
  WHERE email = $1";

/// `created-by` of the pending organization invitation.
const SQL_ORG_INVITATION_CREATOR: &str = "SELECT created_by FROM team_invitation \
  WHERE org_id = $1 AND email_to = $2 AND team_id IS NULL";

/// `sql:check-recent-org-invitation`.
const SQL_RECENT_ORG_INVITATION: &str = "SELECT 1 FROM team_invitation \
  WHERE org_id = $1 AND email_to = $2 \
    AND updated_at > now() - interval '5 minutes' \
  LIMIT 1";

/// `sql:upsert-organization-invitation`: the `team_id IS NULL` row is the
/// organization-scope invitation.
const SQL_UPSERT_ORG_INVITATION: &str = "INSERT INTO team_invitation \
        (id, team_id, org_id, email_to, created_by, role, valid_until) \
   VALUES ($1, NULL, $2, $3, $4, $5, \
           to_timestamp($6::bigint::double precision / 1000.0)) \
   ON CONFLICT (org_id, email_to) WHERE team_id IS NULL DO UPDATE \
           SET role = EXCLUDED.role, \
               valid_until = EXCLUDED.valid_until, \
               updated_at = now()";

#[async_trait]
impl NitrateOrganizationInviteStore for crate::PgTeamStore {
    async fn inviter(&self, profile_id: Uuid) -> Result<Option<InviterProfile>, Cause> {
        let row = sqlx::query(SQL_ORG_INVITE_INVITER)
            .bind(profile_id)
            .fetch_optional(self.database().pool())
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
        let row = sqlx::query(SQL_ORG_INVITE_PROFILE_BY_EMAIL)
            .bind(email)
            .fetch_optional(self.database().pool())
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

    async fn email_reports(&self, email: &str) -> Result<EmailReports, Cause> {
        let row = sqlx::query(SQL_ORG_INVITE_EMAIL_REPORTS)
            .bind(email)
            .fetch_one(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        let bounces: i64 = row.try_get("bounces").map_err(db::map_sqlx)?;
        let complaints: i64 = row.try_get("complaints").map_err(db::map_sqlx)?;
        Ok(EmailReports {
            bounce: bounces >= 1,
            complaint: complaints >= 1,
        })
    }

    async fn invitation_creator(
        &self,
        organization_id: Uuid,
        email: &str,
    ) -> Result<Option<Uuid>, Cause> {
        let row = sqlx::query(SQL_ORG_INVITATION_CREATOR)
            .bind(organization_id)
            .bind(email)
            .fetch_optional(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| row.try_get("created_by").map_err(db::map_sqlx))
            .transpose()
    }

    async fn upsert_organization_invitation(
        &self,
        invitation: NewOrganizationInvitation,
        queue: &str,
    ) -> Result<StoredOrganizationInvitation, Cause> {
        let mut tx = self.database().begin().await?;

        let recent = sqlx::query(SQL_RECENT_ORG_INVITATION)
            .bind(invitation.organization_id)
            .bind(&invitation.email)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?
            .is_some();

        sqlx::query(SQL_UPSERT_ORG_INVITATION)
            .bind(invitation.id)
            .bind(invitation.organization_id)
            .bind(&invitation.email)
            .bind(invitation.created_by)
            .bind(&invitation.role)
            .bind(invitation.valid_until_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        if let Some(mail) = invitation.mail {
            if !recent {
                task::enqueue_sendmail(&mut tx, &mail, queue, invitation.now_ms)
                    .await
                    .map_err(db::map_sqlx)?;
            }
        }

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(StoredOrganizationInvitation { recent })
    }
}

/// `sql:get-reassign-to` of `remove-from-organization`: admins first, then
/// the oldest non-owner member, never the removed profile.
const SQL_REASSIGN_TO: &str = "SELECT tpr.profile_id \
     FROM team_profile_rel AS tpr \
    WHERE tpr.team_id = $1 \
      AND tpr.profile_id <> $2 \
      AND tpr.is_owner IS NOT TRUE \
    ORDER BY CASE WHEN tpr.is_admin IS TRUE THEN 1 ELSE 2 END, \
             tpr.created_at, \
             tpr.profile_id \
    LIMIT 1";

#[async_trait]
impl NitrateReassignStore for crate::PgTeamStore {
    async fn reassign_target(
        &self,
        team_id: Uuid,
        profile_id: Uuid,
    ) -> Result<Option<Uuid>, Cause> {
        let row = sqlx::query(SQL_REASSIGN_TO)
            .bind(team_id)
            .bind(profile_id)
            .fetch_optional(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| row.try_get("profile_id").map_err(db::map_sqlx))
            .transpose()
    }
}

/// `profile/get-profile`'s `fullname`, skipping soft-deleted rows.
const SQL_PROFILE_FULLNAME: &str = "SELECT fullname FROM profile \
  WHERE id = $1 AND deleted_at IS NULL";

/// `sql:get-profile-emails-by-ids` of the SSO activation mail helper.
const SQL_SSO_PROFILE_EMAILS_BY_IDS: &str = "SELECT email FROM profile \
  WHERE id = ANY($1) AND deleted_at IS NULL";

/// `sql:get-profiles-by-emails` plus the report counters of
/// `app.email/allow-send-emails?`.
const SQL_SSO_MAIL_PROFILES: &str = "SELECT p.email, p.is_muted, \
        (SELECT count(*) FROM profile_complaint_report \
          WHERE profile_id = p.id AND type = 'bounce' \
            AND created_at > now() \
                - ($3::double precision / 1000.0) * interval '1 second') \
          AS bounces, \
        (SELECT count(*) FROM profile_complaint_report \
          WHERE profile_id = p.id AND type = 'complaint' \
            AND created_at > now() \
                - ($2::double precision / 1000.0) * interval '1 second') \
          AS complaints \
   FROM profile AS p \
  WHERE lower(p.email) = ANY($1) \
    AND p.deleted_at IS NULL";

#[async_trait]
impl NitrateRenewalStore for crate::PgTeamStore {
    async fn profile_fullname(&self, profile_id: Uuid) -> Result<Option<String>, Cause> {
        let row = sqlx::query(SQL_PROFILE_FULLNAME)
            .bind(profile_id)
            .fetch_optional(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| row.try_get("fullname").map_err(db::map_sqlx))
            .transpose()
    }

    async fn enqueue_mail(&self, mail: Value, queue: &str, now_ms: i64) -> Result<(), Cause> {
        let mut tx = self.database().begin().await?;
        task::enqueue_sendmail(&mut tx, &mail, queue, now_ms)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

#[async_trait]
impl NitrateSsoChangeStore for crate::PgTeamStore {
    async fn profile_emails_by_ids(&self, profile_ids: &[Uuid]) -> Result<Vec<String>, Cause> {
        let rows = sqlx::query(SQL_SSO_PROFILE_EMAILS_BY_IDS)
            .bind(profile_ids)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| row.try_get("email").map_err(db::map_sqlx))
            .collect()
    }

    async fn profiles_by_emails(
        &self,
        emails: &[String],
        complaint_max_age_ms: i64,
        bounce_max_age_ms: i64,
    ) -> Result<Vec<SsoMailProfile>, Cause> {
        let emails: Vec<String> = emails.iter().map(|email| email.to_lowercase()).collect();
        let rows = sqlx::query(SQL_SSO_MAIL_PROFILES)
            .bind(emails)
            .bind(complaint_max_age_ms)
            .bind(bounce_max_age_ms)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(SsoMailProfile {
                    email: row.try_get("email").map_err(db::map_sqlx)?,
                    is_muted: row.try_get("is_muted").map_err(db::map_sqlx)?,
                    bounces: row.try_get("bounces").map_err(db::map_sqlx)?,
                    complaints: row.try_get("complaints").map_err(db::map_sqlx)?,
                })
            })
            .collect()
    }

    async fn enqueue_mail(&self, mail: Value, queue: &str, now_ms: i64) -> Result<(), Cause> {
        let mut tx = self.database().begin().await?;
        task::enqueue_sendmail(&mut tx, &mail, queue, now_ms)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

/// `sql:get-teams-detail` of `app.rpc.management.nitrate`; the two
/// timestamps are returned as epoch milliseconds to keep the PG decode
/// free of chrono.
const SQL_TEAMS_DETAIL: &str = "SELECT \
        t.id, \
        t.name, \
        t.photo_id, \
        (EXTRACT(EPOCH FROM t.created_at) * 1000)::bigint AS created_at_ms, \
        (SELECT (EXTRACT(EPOCH FROM MAX(activity.modified_at)) * 1000)::bigint \
           FROM ( \
             SELECT p2.modified_at \
               FROM project AS p2 \
              WHERE p2.team_id = t.id \
                AND p2.deleted_at IS NULL \
                AND p2.is_default IS FALSE \
             UNION ALL \
             SELECT f.modified_at \
               FROM file AS f \
               JOIN project AS p ON p.id = f.project_id \
              WHERE p.team_id = t.id \
                AND p.deleted_at IS NULL \
                AND f.deleted_at IS NULL \
             UNION ALL \
             SELECT tpr2.created_at \
               FROM team_profile_rel AS tpr2 \
              WHERE tpr2.team_id = t.id \
                AND tpr2.is_owner IS NOT TRUE \
             UNION ALL \
             SELECT ti.updated_at \
               FROM team_invitation AS ti \
              WHERE ti.team_id = t.id \
           ) AS activity) AS last_activity_at_ms, \
        owner_tpr.profile_id AS owner_profile_id, \
        owner_p.fullname AS owner_name, \
        owner_p.photo_id AS owner_photo_id, \
        (SELECT COUNT(*) \
           FROM project AS p3 \
          WHERE p3.team_id = t.id \
            AND p3.deleted_at IS NULL \
            AND p3.is_default IS FALSE) AS num_projects, \
        (SELECT COUNT(*) \
           FROM file AS f \
           JOIN project AS p4 ON p4.id = f.project_id \
          WHERE p4.team_id = t.id \
            AND f.deleted_at IS NULL \
            AND p4.deleted_at IS NULL) AS num_files, \
        (SELECT COUNT(*) \
           FROM team_profile_rel AS tpr \
          WHERE tpr.team_id = t.id) AS num_members \
   FROM team AS t \
   LEFT JOIN team_profile_rel AS owner_tpr \
     ON owner_tpr.team_id = t.id AND owner_tpr.is_owner IS TRUE \
   LEFT JOIN profile AS owner_p \
     ON owner_p.id = owner_tpr.profile_id \
  WHERE t.id = ANY($1) \
    AND t.deleted_at IS NULL \
    AND t.is_default IS FALSE \
  ORDER BY last_activity_at_ms DESC NULLS LAST";

#[async_trait]
impl NitrateTeamDetailStore for crate::PgTeamStore {
    async fn teams_detail(&self, team_ids: &[Uuid]) -> Result<Vec<TeamDetailRow>, Cause> {
        let rows = sqlx::query(SQL_TEAMS_DETAIL)
            .bind(team_ids)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(TeamDetailRow {
                    id: row.try_get("id").map_err(db::map_sqlx)?,
                    name: row.try_get("name").map_err(db::map_sqlx)?,
                    photo_id: row.try_get("photo_id").map_err(db::map_sqlx)?,
                    created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
                    last_activity_at_ms: row
                        .try_get("last_activity_at_ms")
                        .map_err(db::map_sqlx)?,
                    owner_profile_id: row.try_get("owner_profile_id").map_err(db::map_sqlx)?,
                    owner_name: row.try_get("owner_name").map_err(db::map_sqlx)?,
                    owner_photo_id: row.try_get("owner_photo_id").map_err(db::map_sqlx)?,
                    num_projects: row.try_get("num_projects").map_err(db::map_sqlx)?,
                    num_files: row.try_get("num_files").map_err(db::map_sqlx)?,
                    num_members: row.try_get("num_members").map_err(db::map_sqlx)?,
                })
            })
            .collect()
    }
}
