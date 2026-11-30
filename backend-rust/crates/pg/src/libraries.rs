//! PostgreSQL adapter for the M44 library reads.
//!
//! `get-file-libraries` reuses the recursive query of the viewer adapter;
//! the other three restate the SQL of `app.binfile.common` and
//! `app.rpc.commands.files`.

use async_trait::async_trait;
use errors::Cause;
use rpc::commands::files::{FileBundleRow, FileStore, LibraryRow};
use rpc::commands::libraries::{LibraryReferenceRow, LibraryStore, TeamSharedFileRow};
use rpc::commands::viewer::ViewerStore;
use sqlx::Row;
use uuid::Uuid;

use crate::files::PgFileStore;

const SQL_LIBRARY_REFERENCES: &str = "SELECT f.id, f.name \
   FROM file_library_rel AS flr \
   JOIN file AS f ON (f.id = flr.file_id) \
  WHERE flr.library_file_id = $1 \
    AND (f.deleted_at IS NULL OR f.deleted_at > now())";

const SQL_LIBRARY_USAGE: &str = "SELECT COUNT(*) AS used \
   FROM file_library_rel AS flr \
   JOIN file AS fl ON (fl.id = flr.library_file_id) \
  WHERE flr.library_file_id = $1 \
    AND (fl.deleted_at IS NULL OR fl.deleted_at > now())";

const SQL_HAS_FILE_LIBRARIES: &str = "SELECT COUNT(*) > 0 AS has_libraries \
   FROM file_library_rel AS flr \
   JOIN file AS fl ON (flr.library_file_id = fl.id) \
  WHERE flr.file_id = $1 \
    AND (fl.deleted_at IS NULL OR fl.deleted_at > now())";

const SQL_LIBRARY_DEPENDENCIES: &str = "WITH RECURSIVE libs AS ( \
        SELECT fl.id \
          FROM file AS fl \
          JOIN file_library_rel AS flr ON (flr.library_file_id = fl.id) \
         WHERE flr.file_id = ANY($1) \
        UNION \
        SELECT fl.id \
          FROM file AS fl \
          JOIN file_library_rel AS flr ON (flr.library_file_id = fl.id) \
          JOIN libs AS l ON (flr.file_id = l.id) \
    ) \
    SELECT DISTINCT l.id FROM libs AS l";

const SQL_FILE_TEAM: &str = "SELECT p.team_id \
   FROM file AS f \
   JOIN project AS p ON (p.id = f.project_id) \
  WHERE f.id = $1 \
    AND f.deleted_at IS NULL";

/// `ignore-sync`: `db/update! file` with `::db/return-keys true`.
const SQL_IGNORE_SYNC: &str = "UPDATE file \
        SET ignore_sync_until = \
                to_timestamp($2::bigint::double precision / 1000.0), \
            modified_at = \
                to_timestamp($3::bigint::double precision / 1000.0) \
      WHERE id = $1 \
        AND deleted_at IS NULL \
  RETURNING id";

/// `sql:team-shared-files`, without the thumbnail join `get-team-shared-files`
/// drops from its answer.
const SQL_TEAM_SHARED_FILES: &str = "WITH file_library_agg AS ( \
        SELECT flr.file_id, \
               coalesce(array_agg(flr.library_file_id) \
                        FILTER (WHERE flr.library_file_id IS NOT NULL), \
                        '{}'::uuid[]) AS library_file_ids \
          FROM file_library_rel AS flr \
         GROUP BY flr.file_id \
    ) \
    SELECT f.id, fla.library_file_ids \
      FROM file AS f \
      INNER JOIN project AS p ON (p.id = f.project_id) \
      LEFT JOIN file_library_agg AS fla ON (fla.file_id = f.id) \
     WHERE f.is_shared = true \
       AND f.deleted_at IS NULL \
       AND p.deleted_at IS NULL \
       AND p.team_id = $1 \
     ORDER BY f.modified_at DESC";

const SQL_LINK_FILE_LIBRARY: &str = "INSERT INTO file_library_rel \
        (file_id, library_file_id) \
   VALUES ($1, $2) \
   ON CONFLICT DO NOTHING";

const SQL_UNLINK_FILE_LIBRARY: &str = "DELETE FROM file_library_rel \
  WHERE file_id = $1 \
    AND library_file_id = $2";

const SQL_UPSERT_FILE_LIBRARY_SYNC: &str = "INSERT INTO file_library_sync \
        (file_id, library_file_id, synced_at) \
   VALUES ($1, $2, to_timestamp($3::bigint::double precision / 1000.0)) \
   ON CONFLICT (file_id, library_file_id) \
   DO UPDATE SET synced_at = EXCLUDED.synced_at";

#[async_trait]
impl LibraryStore for PgFileStore {
    async fn file_libraries(&self, file_id: Uuid) -> Result<Vec<LibraryRow>, Cause> {
        <Self as ViewerStore>::file_libraries(self, file_id).await
    }

    async fn library_file_references(
        &self,
        file_id: Uuid,
    ) -> Result<Vec<LibraryReferenceRow>, Cause> {
        let rows = sqlx::query(SQL_LIBRARY_REFERENCES)
            .bind(file_id)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| LibraryReferenceRow {
                id: row.get("id"),
                name: row.get("name"),
            })
            .collect())
    }

    async fn library_usage(&self, file_id: Uuid) -> Result<i64, Cause> {
        let row = sqlx::query(SQL_LIBRARY_USAGE)
            .bind(file_id)
            .fetch_one(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        row.try_get("used").map_err(db::map_sqlx)
    }

    async fn has_file_libraries(&self, file_id: Uuid) -> Result<bool, Cause> {
        let row = sqlx::query(SQL_HAS_FILE_LIBRARIES)
            .bind(file_id)
            .fetch_one(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        row.try_get("has_libraries").map_err(db::map_sqlx)
    }

    async fn library_dependencies(&self, ids: &[Uuid]) -> Result<Vec<Uuid>, Cause> {
        let rows = sqlx::query(SQL_LIBRARY_DEPENDENCIES)
            .bind(ids)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(rows.into_iter().map(|row| row.get("id")).collect())
    }

    async fn file_team(&self, file_id: Uuid) -> Result<Option<Uuid>, Cause> {
        let row = sqlx::query(SQL_FILE_TEAM)
            .bind(file_id)
            .fetch_optional(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(row.map(|row| row.get("team_id")))
    }

    async fn link_file_to_library(
        &self,
        file_id: Uuid,
        library_id: Uuid,
        now_ms: i64,
    ) -> Result<(), Cause> {
        let mut tx = self.database().begin().await?;
        sqlx::query(SQL_LINK_FILE_LIBRARY)
            .bind(file_id)
            .bind(library_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_UPSERT_FILE_LIBRARY_SYNC)
            .bind(file_id)
            .bind(library_id)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn unlink_file_from_library(&self, file_id: Uuid, library_id: Uuid) -> Result<(), Cause> {
        sqlx::query(SQL_UNLINK_FILE_LIBRARY)
            .bind(file_id)
            .bind(library_id)
            .execute(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn upsert_file_library_sync(
        &self,
        file_id: Uuid,
        library_id: Uuid,
        synced_at_ms: i64,
    ) -> Result<(), Cause> {
        sqlx::query(SQL_UPSERT_FILE_LIBRARY_SYNC)
            .bind(file_id)
            .bind(library_id)
            .bind(synced_at_ms)
            .execute(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn team_shared_files(&self, team_id: Uuid) -> Result<Vec<TeamSharedFileRow>, Cause> {
        let rows = sqlx::query(SQL_TEAM_SHARED_FILES)
            .bind(team_id)
            .fetch_all(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        let mut files = Vec::with_capacity(rows.len());
        for row in rows {
            files.push(TeamSharedFileRow {
                id: row.try_get("id").map_err(db::map_sqlx)?,
                library_file_ids: row.try_get("library_file_ids").map_err(db::map_sqlx)?,
            });
        }
        Ok(files)
    }

    async fn ignore_file_library_sync(
        &self,
        file_id: Uuid,
        until_ms: i64,
        now_ms: i64,
    ) -> Result<Option<FileBundleRow>, Cause> {
        let updated = sqlx::query(SQL_IGNORE_SYNC)
            .bind(file_id)
            .bind(until_ms)
            .bind(now_ms)
            .fetch_optional(self.database().pool())
            .await
            .map_err(db::map_sqlx)?;
        if updated.is_none() {
            return Ok(None);
        }
        <Self as FileStore>::file_bundle(self, file_id).await
    }
}
