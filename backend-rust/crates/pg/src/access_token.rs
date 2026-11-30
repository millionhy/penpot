//! `access_token` rows for the integrations page (M26).
//!
//! Mirrors `app.rpc.commands.access-token`: the list orders by
//! `expires_at, created_at`, creation inserts with empty permissions and
//! replaces any other MCP key in the same transaction, and deletion is
//! scoped by `(id, profile_id)`.

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::access_token::{
    AccessTokenRow, AccessTokenSettingsStore, NewAccessToken, MCP_TOKEN_TYPE,
};
use sqlx::Row;
use uuid::Uuid;

const COLUMNS: &str = "id, profile_id, name, token, type, \
    (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
    (extract(epoch FROM updated_at) * 1000)::bigint AS updated_at_ms, \
    (extract(epoch FROM expires_at) * 1000)::bigint AS expires_at_ms";

/// PostgreSQL adapter for [`AccessTokenSettingsStore`].
#[derive(Debug, Clone)]
pub struct PgAccessTokenSettingsStore {
    database: Database,
}

impl PgAccessTokenSettingsStore {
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
impl AccessTokenSettingsStore for PgAccessTokenSettingsStore {
    async fn list_tokens(&self, profile_id: Uuid) -> Result<Vec<AccessTokenRow>, Cause> {
        let sql = format!(
            "SELECT {COLUMNS} FROM access_token \
              WHERE profile_id = $1 \
              ORDER BY expires_at ASC, created_at ASC"
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(profile_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter().map(row_to_token).collect()
    }

    async fn create_token(&self, token: NewAccessToken) -> Result<AccessTokenRow, Cause> {
        let mut tx = self.database.begin().await?;
        let sql = format!(
            "INSERT INTO access_token \
                (id, profile_id, name, token, type, created_at, updated_at, \
                 expires_at, perms) \
             VALUES \
                ($1, $2, $3, $4, $5, \
                 to_timestamp($6::bigint::double precision / 1000.0), \
                 to_timestamp($6::bigint::double precision / 1000.0), \
                 to_timestamp($7::bigint::double precision / 1000.0), \
                 ARRAY[]::text[]) \
             RETURNING {COLUMNS}"
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(token.id)
            .bind(token.profile_id)
            .bind(&token.name)
            .bind(&token.token)
            .bind(token.token_type.as_deref())
            .bind(token.created_at_ms)
            .bind(token.expires_at_ms)
            .fetch_one(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let created = row_to_token(row)?;

        if token.token_type.as_deref() == Some(MCP_TOKEN_TYPE) {
            sqlx::query(
                "DELETE FROM access_token \
                  WHERE profile_id = $1 \
                    AND id <> $2 \
                    AND type = 'mcp'",
            )
            .bind(token.profile_id)
            .bind(token.id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        }

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(created)
    }

    async fn delete_token(&self, profile_id: Uuid, id: Uuid) -> Result<(), Cause> {
        sqlx::query("DELETE FROM access_token WHERE id = $1 AND profile_id = $2")
            .bind(id)
            .bind(profile_id)
            .execute(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(())
    }
}

fn row_to_token(row: sqlx::postgres::PgRow) -> Result<AccessTokenRow, Cause> {
    Ok(AccessTokenRow {
        id: row.try_get("id").map_err(db::map_sqlx)?,
        profile_id: row.try_get("profile_id").map_err(db::map_sqlx)?,
        name: row.try_get("name").map_err(db::map_sqlx)?,
        token: row.try_get("token").map_err(db::map_sqlx)?,
        token_type: row.try_get("type").map_err(db::map_sqlx)?,
        created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
        updated_at_ms: row.try_get("updated_at_ms").map_err(db::map_sqlx)?,
        expires_at_ms: row.try_get("expires_at_ms").map_err(db::map_sqlx)?,
    })
}
