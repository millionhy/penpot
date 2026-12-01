//! PostgreSQL adapter for the Nitrate commands' profile read.

use std::collections::HashMap;

use async_trait::async_trait;
use errors::Cause;
use rpc::commands::nitrate::{NitrateOrganizationStore, NitrateProfileStore, SsoSessionStore};
use rpc::commands::teams::TeamStore;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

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
