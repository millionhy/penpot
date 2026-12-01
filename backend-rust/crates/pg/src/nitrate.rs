//! PostgreSQL adapter for the Nitrate commands' profile read.

use async_trait::async_trait;
use errors::Cause;
use rpc::commands::nitrate::NitrateProfileStore;
use sqlx::Row;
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
