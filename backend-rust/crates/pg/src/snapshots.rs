//! PostgreSQL adapter for the M51 file snapshot list.
//!
//! Restates `sql:get-visible-snapshots` of `app.features.file-snapshots`.
//! Rows without a label are ordinary file changes, not snapshots.

use async_trait::async_trait;
use errors::Cause;
use rpc::commands::snapshots::{SnapshotRow, SnapshotStore};
use sqlx::Row;
use uuid::Uuid;

use crate::files::PgFileStore;

/// `sql:get-visible-snapshots` plus a stable outer ordering.
const SQL_VISIBLE_SNAPSHOTS: &str = "WITH snapshots1 AS ( \
        SELECT c.id, c.label, c.revn, c.version, c.created_at, \
               c.updated_at, c.created_by, c.locked_by, c.profile_id, \
               c.deleted_at, c.file_id \
          FROM file_change AS c \
         WHERE c.label IS NOT NULL \
    ), snapshots2 AS ( \
        SELECT id, label, revn, version, created_at, updated_at, created_by, \
               locked_by, profile_id, deleted_at \
          FROM snapshots1 \
         WHERE file_id = $1 \
    ), snapshots3 AS ( \
        (SELECT * FROM snapshots2 \
          WHERE created_by = 'system' \
            AND (deleted_at IS NULL OR deleted_at >= \
                 to_timestamp($2::bigint::double precision / 1000.0)) \
          LIMIT 500) \
        UNION ALL \
        (SELECT * FROM snapshots2 \
          WHERE created_by = 'user' \
            AND deleted_at IS NULL \
          LIMIT 500) \
    ) \
    SELECT id, label, revn, version, \
           (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
           (extract(epoch FROM updated_at) * 1000)::bigint AS modified_at_ms, \
           created_by, locked_by, profile_id, \
           (extract(epoch FROM deleted_at) * 1000)::bigint AS deleted_at_ms \
      FROM snapshots3 \
     ORDER BY created_at_ms DESC, id";

#[async_trait]
impl SnapshotStore for PgFileStore {
    async fn visible_snapshots(
        &self,
        file_id: Uuid,
        now_ms: i64,
    ) -> Result<Vec<SnapshotRow>, Cause> {
        let rows = sqlx::query(SQL_VISIBLE_SNAPSHOTS)
            .bind(file_id)
            .bind(now_ms)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(SnapshotRow {
                id: row.try_get("id").map_err(db::map_sqlx)?,
                label: row.try_get("label").map_err(db::map_sqlx)?,
                revn: row.try_get("revn").map_err(db::map_sqlx)?,
                version: row.try_get("version").map_err(db::map_sqlx)?,
                created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
                modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
                created_by: row.try_get("created_by").map_err(db::map_sqlx)?,
                locked_by: row.try_get("locked_by").map_err(db::map_sqlx)?,
                profile_id: row.try_get("profile_id").map_err(db::map_sqlx)?,
                deleted_at_ms: row.try_get("deleted_at_ms").map_err(db::map_sqlx)?,
            });
        }
        Ok(out)
    }
}
