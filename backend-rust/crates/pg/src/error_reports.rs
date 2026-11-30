//! `server_error_report` reads for `get-error-reports` (M106).
//!
//! `content` is verbose Transit stored as JSONB, so the list query projects
//! the fields Clojure extracts with `content->>'~:kind'` and friends. The
//! detail query hands the raw JSON text back to the RPC layer, which decodes
//! it with the same reader the rest of the backend uses.

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::error_reports::{
    ErrorReportDetail, ErrorReportQuery, ErrorReportRow, ErrorReportStore,
};
use sqlx::postgres::PgRow;
use sqlx::Row;
use uuid::Uuid;

/// `base-list-sql` plus every optional filter of `build-list-query`.
///
/// The `IS NULL` guards keep one prepared statement for all filter
/// combinations. `$8`/`$10` carry the page cursor UUID (zero when absent),
/// matching `uuid/zero` in Clojure.
const SQL_LIST: &str = "SELECT id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        source, \
        COALESCE(content->>'~:kind', content->>'~:origin') AS kind, \
        content->>'~:tenant' AS tenant, \
        content->>'~:version' AS version, \
        content->>'~:hint' AS hint, \
        content->>'~:profile-id' AS profile_id \
   FROM server_error_report \
  WHERE ($1::integer IS NULL OR source = $1) \
    AND ($2::text IS NULL OR content->>'~:profile-id' = $2) \
    AND ($3::text IS NULL \
         OR COALESCE(content->>'~:kind', content->>'~:origin') = $3) \
    AND ($4::text IS NULL OR content->>'~:tenant' = $4) \
    AND ($5::text IS NULL OR content->>'~:version' = $5) \
    AND ($6::text IS NULL OR content->>'~:hint' ILIKE '%' || $6 || '%') \
    AND ($7::bigint IS NULL \
         OR (created_at, id) > \
            (to_timestamp($7::bigint::double precision / 1000.0), $8::uuid)) \
    AND ($9::bigint IS NULL \
         OR (created_at, id) < \
            (to_timestamp($9::bigint::double precision / 1000.0), $10::uuid)) \
  ORDER BY created_at ASC, id ASC \
  LIMIT $11";

const SQL_DETAIL: &str = "SELECT id, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        source, \
        content::text AS content \
   FROM server_error_report \
  WHERE id = $1";

/// PostgreSQL reads behind `ErrorReportCommands`.
#[derive(Debug, Clone)]
pub struct PgErrorReportStore {
    database: Database,
}

impl PgErrorReportStore {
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
impl ErrorReportStore for PgErrorReportStore {
    async fn list_error_reports(
        &self,
        query: &ErrorReportQuery,
    ) -> Result<Vec<ErrorReportRow>, Cause> {
        let rows = sqlx::query(SQL_LIST)
            .bind(query.source)
            .bind(query.profile_id.as_deref())
            .bind(query.kind.as_deref())
            .bind(query.tenant.as_deref())
            .bind(query.version.as_deref())
            .bind(query.hint.as_deref())
            .bind(query.since_ms)
            .bind(query.since_id.unwrap_or_else(Uuid::nil))
            .bind(query.until_ms)
            .bind(Uuid::nil())
            .bind(query.limit)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;

        rows.iter().map(summary_from_row).collect()
    }

    async fn error_report(&self, id: Uuid) -> Result<Option<ErrorReportDetail>, Cause> {
        let row = sqlx::query(SQL_DETAIL)
            .bind(id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;

        row.map(|row| {
            let content: Option<String> = row.try_get("content").map_err(db::map_sqlx)?;
            Ok(ErrorReportDetail {
                id: row.try_get("id").map_err(db::map_sqlx)?,
                created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
                source: row.try_get("source").map_err(db::map_sqlx)?,
                content: content.unwrap_or_else(|| "{}".to_owned()),
            })
        })
        .transpose()
    }
}

fn summary_from_row(row: &PgRow) -> Result<ErrorReportRow, Cause> {
    Ok(ErrorReportRow {
        id: row.try_get("id").map_err(db::map_sqlx)?,
        created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
        source: row.try_get("source").map_err(db::map_sqlx)?,
        profile_id: row.try_get("profile_id").map_err(db::map_sqlx)?,
        kind: row.try_get("kind").map_err(db::map_sqlx)?,
        tenant: row.try_get("tenant").map_err(db::map_sqlx)?,
        version: row.try_get("version").map_err(db::map_sqlx)?,
        hint: row.try_get("hint").map_err(db::map_sqlx)?,
    })
}
