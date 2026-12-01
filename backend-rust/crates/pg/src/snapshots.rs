//! PostgreSQL adapter for the M51 snapshot list, M52 metadata writes and
//! M53 preview.
//!
//! Restates `sql:get-visible-snapshots` of `app.features.file-snapshots`.
//! Rows without a label are ordinary file changes, not snapshots.

use async_trait::async_trait;
use errors::Cause;
use rpc::commands::file_create::AVAILABLE_MIGRATIONS;
use rpc::commands::files::FileDataBackend;
use rpc::commands::snapshots::{
    NewSnapshot, RestoreSnapshot, SnapshotBundleRow, SnapshotCounts, SnapshotRef, SnapshotRow,
    SnapshotStore,
};
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

use crate::files::PgFileStore;
use crate::task;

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

/// `sql:get-snapshot-without-data`, trimmed to the fields the writes use.
const SQL_MINIMAL_SNAPSHOT: &str = "SELECT c.id, c.file_id, c.label, c.created_by, \
            c.profile_id, c.locked_by \
       FROM file_change AS c \
      WHERE c.label IS NOT NULL \
        AND c.id = $1 \
        AND CASE WHEN c.created_by = 'user' \
                 THEN c.deleted_at IS NULL \
                 WHEN c.created_by = 'system' \
                 THEN c.deleted_at IS NULL OR deleted_at >= \
                      to_timestamp($2::bigint::double precision / 1000.0) \
            END";

/// `fsnap/sql:get-snapshot`, trimmed to the fields the preview needs.
const SQL_SNAPSHOT_BUNDLE: &str = "SELECT c.id, c.revn, c.version, c.features, \
            c.migrations, \
            (extract(epoch FROM COALESCE(c.updated_at, c.created_at)) * 1000)::bigint \
                AS modified_at_ms, \
            COALESCE(fd.backend, 'legacy-db') AS backend, \
            fd.metadata->>'storage-ref-id' AS storage_ref_id, \
            CASE WHEN COALESCE(fd.backend, 'legacy-db') = 'legacy-db' \
                 THEN c.data ELSE fd.data END AS data \
       FROM file_change AS c \
       LEFT JOIN file_data AS fd ON (fd.file_id = c.file_id \
                                     AND fd.id = c.id \
                                     AND fd.type = 'snapshot') \
      WHERE c.label IS NOT NULL \
        AND c.file_id = $1 \
        AND c.id = $2 \
        AND CASE WHEN c.created_by = 'user' \
                 THEN c.deleted_at IS NULL \
                 WHEN c.created_by = 'system' \
                 THEN c.deleted_at IS NULL OR c.deleted_at >= \
                      to_timestamp($3::bigint::double precision / 1000.0) \
            END";

const SQL_UNDELETE_SNAPSHOT_DATA: &str = "UPDATE file_data \
        SET deleted_at = NULL, \
            modified_at = to_timestamp($3::bigint::double precision / 1000.0) \
      WHERE file_id = $1 \
        AND id = $2 \
        AND type = 'snapshot'";

const SQL_UPDATE_SNAPSHOT: &str = "UPDATE file_change \
        SET label = $3, \
            created_by = 'user', \
            updated_at = to_timestamp($4::bigint::double precision / 1000.0), \
            deleted_at = NULL \
      WHERE file_id = $1 \
        AND id = $2";

const SQL_DELETE_SNAPSHOT: &str = "UPDATE file_change \
        SET deleted_at = to_timestamp($3::bigint::double precision / 1000.0) \
      WHERE id = $1 \
        AND file_id = $2";

const SQL_DELETE_SNAPSHOT_DATA: &str = "UPDATE file_data \
        SET deleted_at = to_timestamp($3::bigint::double precision / 1000.0) \
      WHERE id = $1 \
        AND file_id = $2 \
        AND type = 'snapshot'";

const SQL_LOCK_SNAPSHOT: &str = "UPDATE file_change SET locked_by = $2 WHERE id = $1";

const SQL_UNLOCK_SNAPSHOT: &str = "UPDATE file_change SET locked_by = NULL WHERE id = $1";

/// Live user snapshots of one file.
///
/// Clojure counts only rows with `file_change.data`, which misses snapshots
/// written to `file_data` by the current default backend. Count either
/// column so the quota applies to both layouts.
const SQL_COUNT_SNAPSHOTS_PER_FILE: &str = "SELECT count(*) AS total \
        FROM file_change AS fc \
        LEFT JOIN file_data AS fd ON (fd.file_id = fc.file_id \
                                      AND fd.id = fc.id \
                                      AND fd.type = 'snapshot') \
       WHERE fc.file_id = $1 \
         AND fc.created_by = 'user' \
         AND fc.deleted_at IS NULL \
         AND (fc.data IS NOT NULL OR fd.data IS NOT NULL)";

/// Live user snapshots of every file in one team.
const SQL_COUNT_SNAPSHOTS_PER_TEAM: &str = "SELECT count(*) AS total \
        FROM file_change AS fc \
        JOIN file AS f ON (f.id = fc.file_id) \
        JOIN project AS p ON (p.id = f.project_id) \
        LEFT JOIN file_data AS fd ON (fd.file_id = fc.file_id \
                                      AND fd.id = fc.id \
                                      AND fd.type = 'snapshot') \
       WHERE p.team_id = $1 \
         AND fc.created_by = 'user' \
         AND fc.deleted_at IS NULL \
         AND (fc.data IS NOT NULL OR fd.data IS NOT NULL)";

/// `fsnap/create!` first insert.
const SQL_INSERT_SNAPSHOT_CHANGE: &str = "INSERT INTO file_change \
        (id, file_id, revn, version, label, created_by, profile_id, \
         features, migrations, created_at, updated_at, deleted_at) \
 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, \
         to_timestamp($10::bigint::double precision / 1000.0), \
         to_timestamp($10::bigint::double precision / 1000.0), \
         to_timestamp($11::bigint::double precision / 1000.0))";

/// `fdata/upsert!` for `type = 'snapshot'` on the `db` backend.
const SQL_INSERT_SNAPSHOT_DATA: &str = "INSERT INTO file_data \
        (id, file_id, type, backend, data, created_at, modified_at) \
 VALUES ($1, $2, 'snapshot', 'db', $3, \
         to_timestamp($4::bigint::double precision / 1000.0), \
         to_timestamp($4::bigint::double precision / 1000.0))";

const SQL_LOCK_FILE_FOR_RESTORE: &str = "SELECT revn FROM file \
        WHERE id = $1 AND deleted_at IS NULL FOR UPDATE";

const SQL_SNAPSHOT_IS_VISIBLE: &str = "SELECT 1 FROM file_change \
        WHERE id = $1 \
          AND file_id = $2 \
          AND label IS NOT NULL \
          AND CASE WHEN created_by = 'user' \
                   THEN deleted_at IS NULL \
                   WHEN created_by = 'system' \
                   THEN deleted_at IS NULL OR deleted_at >= \
                        to_timestamp($3::bigint::double precision / 1000.0) \
              END";

const SQL_UPSERT_RESTORED_DATA: &str = "INSERT INTO file_data \
        (id, file_id, type, backend, data, created_at, modified_at) \
 VALUES ($1, $1, 'main', 'db', $2, \
         to_timestamp($3::bigint::double precision / 1000.0), \
         to_timestamp($3::bigint::double precision / 1000.0)) \
 ON CONFLICT (file_id, id) DO UPDATE \
    SET backend = 'db', \
        data = EXCLUDED.data, \
        metadata = NULL, \
        deleted_at = NULL, \
        modified_at = EXCLUDED.modified_at";

const SQL_UPDATE_RESTORED_FILE: &str = "UPDATE file \
        SET revn = $2, \
            vern = $3, \
            version = $4, \
            has_media_trimmed = false, \
            features = $5, \
            modified_at = to_timestamp($6::bigint::double precision / 1000.0) \
      WHERE id = $1 AND deleted_at IS NULL";

const SQL_DELETE_FILE_MIGRATIONS: &str = "DELETE FROM file_migration WHERE file_id = $1";

const SQL_INSERT_FILE_MIGRATIONS: &str = "INSERT INTO file_migration (file_id, name) \
 SELECT $1, unnest($2::text[]) \
 ON CONFLICT DO NOTHING";

const SQL_CLEAR_OBJECT_THUMBNAILS: &str = "UPDATE file_tagged_object_thumbnail \
        SET deleted_at = now() \
      WHERE file_id = $1 AND deleted_at IS NULL";

const SQL_CLEAR_FILE_THUMBNAILS: &str = "UPDATE file_thumbnail \
        SET deleted_at = now() \
      WHERE file_id = $1 AND deleted_at IS NULL";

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

    async fn minimal_snapshot(&self, id: Uuid, now_ms: i64) -> Result<Option<SnapshotRef>, Cause> {
        let row = sqlx::query(SQL_MINIMAL_SNAPSHOT)
            .bind(id)
            .bind(now_ms)
            .fetch_optional(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| {
            Ok(SnapshotRef {
                id: row.try_get("id").map_err(db::map_sqlx)?,
                file_id: row.try_get("file_id").map_err(db::map_sqlx)?,
                label: row.try_get("label").map_err(db::map_sqlx)?,
                created_by: row.try_get("created_by").map_err(db::map_sqlx)?,
                profile_id: row.try_get("profile_id").map_err(db::map_sqlx)?,
                locked_by: row.try_get("locked_by").map_err(db::map_sqlx)?,
            })
        })
        .transpose()
    }

    async fn snapshot_bundle(
        &self,
        file_id: Uuid,
        id: Uuid,
        now_ms: i64,
    ) -> Result<Option<SnapshotBundleRow>, Cause> {
        let row = sqlx::query(SQL_SNAPSHOT_BUNDLE)
            .bind(file_id)
            .bind(id)
            .bind(now_ms)
            .fetch_optional(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let backend: String = row.try_get("backend").map_err(db::map_sqlx)?;
        let features: Option<Vec<String>> = row.try_get("features").map_err(db::map_sqlx)?;
        let migrations: Option<Vec<String>> = row.try_get("migrations").map_err(db::map_sqlx)?;
        Ok(Some(SnapshotBundleRow {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            revn: row.try_get("revn").map_err(db::map_sqlx)?,
            version: row.try_get("version").map_err(db::map_sqlx)?,
            features: features.unwrap_or_default(),
            migrations,
            modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
            backend: FileDataBackend::parse(&backend)?,
            data: row.try_get("data").map_err(db::map_sqlx)?,
            storage_ref_id: row.try_get("storage_ref_id").map_err(db::map_sqlx)?,
        }))
    }

    async fn update_snapshot(
        &self,
        id: Uuid,
        file_id: Uuid,
        label: &str,
        now_ms: i64,
    ) -> Result<bool, Cause> {
        let mut tx = self.database().begin().await?;
        sqlx::query(SQL_UNDELETE_SNAPSHOT_DATA)
            .bind(file_id)
            .bind(id)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let changed = sqlx::query(SQL_UPDATE_SNAPSHOT)
            .bind(file_id)
            .bind(id)
            .bind(label)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?
            .rows_affected();
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(changed > 0)
    }

    async fn snapshot_counts(&self, file_id: Uuid, team_id: Uuid) -> Result<SnapshotCounts, Cause> {
        let per_file: i64 = sqlx::query_scalar(SQL_COUNT_SNAPSHOTS_PER_FILE)
            .bind(file_id)
            .fetch_one(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        let per_team: i64 = sqlx::query_scalar(SQL_COUNT_SNAPSHOTS_PER_TEAM)
            .bind(team_id)
            .fetch_one(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(SnapshotCounts { per_file, per_team })
    }

    async fn create_snapshot(&self, snapshot: NewSnapshot) -> Result<(), Cause> {
        let mut tx = self.database().begin().await?;
        sqlx::query(SQL_INSERT_SNAPSHOT_CHANGE)
            .bind(snapshot.id)
            .bind(snapshot.file_id)
            .bind(snapshot.revn)
            .bind(snapshot.version)
            .bind(&snapshot.label)
            .bind(&snapshot.created_by)
            .bind(snapshot.profile_id)
            .bind(&snapshot.features)
            .bind(&snapshot.migrations)
            .bind(snapshot.created_at_ms)
            .bind(snapshot.deleted_at_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_INSERT_SNAPSHOT_DATA)
            .bind(snapshot.id)
            .bind(snapshot.file_id)
            .bind(&snapshot.data)
            .bind(snapshot.created_at_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn restore_snapshot(&self, restore: RestoreSnapshot) -> Result<i32, Cause> {
        let mut tx = self.database().begin().await?;
        let revn: Option<i64> = sqlx::query_scalar(SQL_LOCK_FILE_FOR_RESTORE)
            .bind(restore.file_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let Some(revn) = revn else {
            return Err(Cause::error(Value::map([
                (Value::kw("type"), Value::kw("conflict")),
                (Value::kw("code"), Value::kw("file-locked")),
                (
                    Value::kw("hint"),
                    Value::str("the file is currently locked by another operation, retry later"),
                ),
            ])));
        };
        if revn != restore.expected_revn {
            return Err(Cause::error(Value::map([
                (Value::kw("type"), Value::kw("conflict")),
                (Value::kw("code"), Value::kw("file-modified")),
                (
                    Value::kw("hint"),
                    Value::str("the file was modified during the restore process, please retry"),
                ),
            ])));
        }
        let visible: Option<i32> = sqlx::query_scalar(SQL_SNAPSHOT_IS_VISIBLE)
            .bind(restore.snapshot_id)
            .bind(restore.file_id)
            .bind(restore.now_ms)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        if visible.is_none() {
            return Err(Cause::error(Value::map([
                (Value::kw("type"), Value::kw("not-found")),
                (Value::kw("code"), Value::kw("snapshot-not-found")),
                (
                    Value::kw("hint"),
                    Value::str("unable to find snapshot with the provided id"),
                ),
            ])));
        }
        sqlx::query(SQL_UPSERT_RESTORED_DATA)
            .bind(restore.file_id)
            .bind(&restore.data)
            .bind(restore.now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_UPDATE_RESTORED_FILE)
            .bind(restore.file_id)
            .bind(restore.expected_revn + 1)
            .bind(restore.vern)
            .bind(restore.version)
            .bind(&restore.features)
            .bind(restore.modified_at_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_DELETE_FILE_MIGRATIONS)
            .bind(restore.file_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let migrations = migrations_for_restore(restore.migrations.as_deref());
        sqlx::query(SQL_INSERT_FILE_MIGRATIONS)
            .bind(restore.file_id)
            .bind(&migrations)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_CLEAR_OBJECT_THUMBNAILS)
            .bind(restore.file_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_CLEAR_FILE_THUMBNAILS)
            .bind(restore.file_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(restore.vern)
    }

    async fn delete_snapshot(
        &self,
        id: Uuid,
        file_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<bool, Cause> {
        let mut tx = self.database().begin().await?;
        sqlx::query(SQL_DELETE_SNAPSHOT)
            .bind(id)
            .bind(file_id)
            .bind(deleted_at_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_DELETE_SNAPSHOT_DATA)
            .bind(id)
            .bind(file_id)
            .bind(deleted_at_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        task::enqueue_delete_snapshot(&mut tx, id, file_id, deleted_at_ms, now_ms, queue)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(true)
    }

    async fn lock_snapshot(&self, id: Uuid, profile_id: Uuid) -> Result<bool, Cause> {
        let changed = sqlx::query(SQL_LOCK_SNAPSHOT)
            .bind(id)
            .bind(profile_id)
            .execute(self.database().pool())
            .await
            .map_err(db::map_sqlx)?
            .rows_affected();
        Ok(changed > 0)
    }

    async fn unlock_snapshot(&self, id: Uuid) -> Result<bool, Cause> {
        let changed = sqlx::query(SQL_UNLOCK_SNAPSHOT)
            .bind(id)
            .execute(self.database().pool())
            .await
            .map_err(db::map_sqlx)?
            .rows_affected();
        Ok(changed > 0)
    }
}

/// Old snapshots have a NULL migration set; start from the legacy subset.
fn migrations_for_restore(snapshot: Option<&[String]>) -> Vec<String> {
    snapshot.map_or_else(
        || {
            AVAILABLE_MIGRATIONS
                .iter()
                .filter(|name| name.starts_with("legacy-"))
                .map(|name| (*name).to_owned())
                .collect()
        },
        <[String]>::to_vec,
    )
}

#[cfg(test)]
mod tests {
    use super::{migrations_for_restore, AVAILABLE_MIGRATIONS};

    #[test]
    fn restore_uses_the_stored_set_or_the_legacy_fallback() {
        let stored = vec!["0030-remove-stroke-per-side-attr".to_owned()];
        assert_eq!(migrations_for_restore(Some(&stored)), stored);

        let fallback = migrations_for_restore(None);
        let expected = AVAILABLE_MIGRATIONS
            .iter()
            .filter(|name| name.starts_with("legacy-"))
            .count();
        assert_eq!(fallback.len(), expected);
        assert!(fallback.iter().all(|name| name.starts_with("legacy-")));
    }
}
