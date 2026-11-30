//! PostgreSQL adapter for the `offload-file-data` task.

use std::sync::Arc;

use async_trait::async_trait;
use sqlx::Row;
use uuid::Uuid;
use worker::{FileDataBlobStore, OffloadFileDataTasks, ServiceError};

/// `sql:get-file-data` of `app.tasks.offload-file-data`.
const SQL_GET_FILE_DATA: &str = "SELECT id, data \
   FROM file_data \
  WHERE file_id = $1 \
    AND backend = 'db' \
    AND deleted_at IS NULL";

/// `fdata/upsert!` with `backend = "storage"`.
const SQL_MARK_OFFLOADED: &str = "UPDATE file_data \
     SET backend = 'storage', \
         metadata = $3::jsonb, \
         data = NULL \
   WHERE file_id = $1 \
     AND id = $2";

/// Moves inline `file_data` blobs of one file into object storage.
pub struct PgFileDataOffload {
    database: db::Database,
    store: Arc<dyn FileDataBlobStore>,
}

impl PgFileDataOffload {
    /// Build the adapter with the storage writer.
    #[must_use]
    pub fn new(database: db::Database, store: Arc<dyn FileDataBlobStore>) -> Self {
        Self { database, store }
    }
}

#[async_trait]
impl OffloadFileDataTasks for PgFileDataOffload {
    async fn offload(&self, file_id: Uuid) -> Result<u64, ServiceError> {
        let mut tx = self
            .database
            .pool()
            .begin()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let rows = sqlx::query(SQL_GET_FILE_DATA)
            .bind(file_id)
            .fetch_all(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let mut offloaded = 0;
        for row in rows {
            let id: Uuid = row
                .try_get("id")
                .map_err(|error| ServiceError::new(error.to_string()))?;
            let data: Option<Vec<u8>> = row
                .try_get("data")
                .map_err(|error| ServiceError::new(error.to_string()))?;
            let Some(data) = data else {
                continue;
            };
            let object_id = self.store.put(file_id, id, data).await?;
            let metadata = format!(r#"{{"storage-ref-id":"{object_id}"}}"#);
            sqlx::query(SQL_MARK_OFFLOADED)
                .bind(file_id)
                .bind(id)
                .bind(metadata)
                .execute(&mut *tx)
                .await
                .map_err(|error| ServiceError::new(error.to_string()))?;
            offloaded += 1;
        }
        tx.commit()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(offloaded)
    }
}
