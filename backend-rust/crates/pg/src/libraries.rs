//! PostgreSQL adapter for the M44 library reads.
//!
//! `get-file-libraries` reuses the recursive query of the viewer adapter;
//! the other three restate the SQL of `app.binfile.common` and
//! `app.rpc.commands.files`.

use async_trait::async_trait;
use errors::Cause;
use rpc::commands::files::LibraryRow;
use rpc::commands::libraries::{LibraryReferenceRow, LibraryStore};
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
}
