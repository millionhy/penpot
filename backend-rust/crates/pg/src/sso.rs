//! PostgreSQL adapter for the public SSO lookup (M55).
//!
//! Restates `db/get* :sso-provider {:domain domain}` of
//! `app.rpc.commands.auth/get-sso-provider`: one row, no enabled check.

use async_trait::async_trait;
use errors::Cause;
use rpc::commands::sso::SsoStore;
use sqlx::Row;
use uuid::Uuid;

use crate::profile::PgProfileStore;

#[async_trait]
impl SsoStore for PgProfileStore {
    async fn provider_for_domain(&self, domain: &str) -> Result<Option<Uuid>, Cause> {
        let row = sqlx::query("SELECT id FROM sso_provider WHERE domain = $1")
            .bind(domain)
            .fetch_optional(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| row.try_get("id").map_err(db::map_sqlx))
            .transpose()
    }
}
