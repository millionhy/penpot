//! `webhook` rows for the team settings page (M27).
//!
//! Mirrors `app.rpc.commands.webhooks`: the list selects the seven columns of
//! `sql:get-webhooks`, and the writes return the full row. Creation leaves
//! the timestamps to the column defaults. An update sets `uri`, `mtype` and
//! `is_active`, clears `error_code` and resets `error_count`; it does not
//! touch `updated_at`, because neither the Clojure command nor the table does.

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::webhooks::{NewWebhook, WebhookRow, WebhookSettingsStore, WebhookSummary};
use sqlx::Row;
use uuid::Uuid;

/// `sql:get-webhooks` columns.
const SUMMARY_COLUMNS: &str = "id, uri, mtype, is_active, error_code, error_count, profile_id";

/// Every column `db/insert!` and `db/update!` return, with timestamps as
/// Unix milliseconds.
const FULL_COLUMNS: &str = "id, team_id, uri, mtype, is_active, error_code, error_count, \
    profile_id, secret_key, \
    (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
    (extract(epoch FROM updated_at) * 1000)::bigint AS updated_at_ms";

/// PostgreSQL adapter for [`WebhookSettingsStore`].
#[derive(Debug, Clone)]
pub struct PgWebhookSettingsStore {
    database: Database,
}

impl PgWebhookSettingsStore {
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
impl WebhookSettingsStore for PgWebhookSettingsStore {
    async fn count_for_team(&self, team_id: Uuid) -> Result<i64, Cause> {
        let row = sqlx::query("SELECT count(*)::bigint AS total FROM webhook WHERE team_id = $1")
            .bind(team_id)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.try_get("total").map_err(db::map_sqlx)
    }

    async fn webhooks_for_team(&self, team_id: Uuid) -> Result<Vec<WebhookSummary>, Cause> {
        let sql = format!("SELECT {SUMMARY_COLUMNS} FROM webhook WHERE team_id = $1 ORDER BY uri");
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(team_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter().map(row_to_summary).collect()
    }

    async fn webhook(&self, id: Uuid) -> Result<Option<WebhookRow>, Cause> {
        let sql = format!("SELECT {FULL_COLUMNS} FROM webhook WHERE id = $1");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(row_to_full).transpose()
    }

    async fn create_webhook(&self, webhook: NewWebhook) -> Result<WebhookRow, Cause> {
        let sql = format!(
            "INSERT INTO webhook (id, team_id, uri, mtype, profile_id, is_active) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             RETURNING {FULL_COLUMNS}"
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(webhook.id)
            .bind(webhook.team_id)
            .bind(&webhook.uri)
            .bind(&webhook.mtype)
            .bind(webhook.profile_id)
            .bind(webhook.is_active)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row_to_full(row)
    }

    async fn update_webhook(
        &self,
        id: Uuid,
        uri: &str,
        mtype: &str,
        is_active: bool,
    ) -> Result<Option<WebhookRow>, Cause> {
        let sql = format!(
            "UPDATE webhook \
                SET uri = $2, mtype = $3, is_active = $4, \
                    error_code = NULL, error_count = 0 \
              WHERE id = $1 \
          RETURNING {FULL_COLUMNS}"
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .bind(uri)
            .bind(mtype)
            .bind(is_active)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(row_to_full).transpose()
    }

    async fn delete_webhook(&self, id: Uuid) -> Result<bool, Cause> {
        let result = sqlx::query("DELETE FROM webhook WHERE id = $1")
            .bind(id)
            .execute(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(result.rows_affected() > 0)
    }
}

fn row_to_summary(row: sqlx::postgres::PgRow) -> Result<WebhookSummary, Cause> {
    Ok(WebhookSummary {
        id: row.try_get("id").map_err(db::map_sqlx)?,
        uri: row.try_get("uri").map_err(db::map_sqlx)?,
        mtype: row.try_get("mtype").map_err(db::map_sqlx)?,
        is_active: row.try_get("is_active").map_err(db::map_sqlx)?,
        error_code: row.try_get("error_code").map_err(db::map_sqlx)?,
        error_count: row.try_get("error_count").map_err(db::map_sqlx)?,
        profile_id: row.try_get("profile_id").map_err(db::map_sqlx)?,
    })
}

fn row_to_full(row: sqlx::postgres::PgRow) -> Result<WebhookRow, Cause> {
    Ok(WebhookRow {
        id: row.try_get("id").map_err(db::map_sqlx)?,
        team_id: row.try_get("team_id").map_err(db::map_sqlx)?,
        uri: row.try_get("uri").map_err(db::map_sqlx)?,
        mtype: row.try_get("mtype").map_err(db::map_sqlx)?,
        is_active: row.try_get("is_active").map_err(db::map_sqlx)?,
        error_code: row.try_get("error_code").map_err(db::map_sqlx)?,
        error_count: row.try_get("error_count").map_err(db::map_sqlx)?,
        profile_id: row.try_get("profile_id").map_err(db::map_sqlx)?,
        secret_key: row.try_get("secret_key").map_err(db::map_sqlx)?,
        created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
        updated_at_ms: row.try_get("updated_at_ms").map_err(db::map_sqlx)?,
    })
}
