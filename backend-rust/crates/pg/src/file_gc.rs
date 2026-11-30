//! PostgreSQL adapter for the `file-gc-scheduler` task.

use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use sqlx::Row;
use uuid::Uuid;
use worker::{task_queue, FileGcSchedulerTasks, ServiceError};

use crate::task;

/// `sql:get-candidates` of `app.tasks.file-gc-scheduler`.
const SQL_GET_CANDIDATES: &str = "SELECT f.id, COALESCE(f.revn, 0)::bigint AS revn \
     FROM file AS f \
    WHERE f.has_media_trimmed IS false \
      AND f.modified_at < to_timestamp($1::bigint::double precision / 1000.0) \
      AND f.deleted_at IS NULL \
    ORDER BY f.modified_at DESC \
      FOR UPDATE OF f \
     SKIP LOCKED";

/// Queues `file-gc` for idle files of one tenant.
#[derive(Debug, Clone)]
pub struct PgFileGcScheduler {
    database: db::Database,
    tenant: String,
}

impl PgFileGcScheduler {
    /// Build the adapter for one tenant.
    #[must_use]
    pub fn new(database: db::Database, tenant: impl Into<String>) -> Self {
        Self {
            database,
            tenant: tenant.into(),
        }
    }
}

#[async_trait]
impl FileGcSchedulerTasks for PgFileGcScheduler {
    async fn schedule(&self, min_age: Duration) -> Result<u64, ServiceError> {
        let mut tx = self
            .database
            .pool()
            .begin()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let now_ms = Utc::now().timestamp_millis();
        let threshold =
            now_ms.saturating_sub(i64::try_from(min_age.as_millis()).unwrap_or(i64::MAX));
        let rows = sqlx::query(SQL_GET_CANDIDATES)
            .bind(threshold)
            .fetch_all(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let queue = task_queue(&self.tenant, "default");
        for row in &rows {
            let file_id: Uuid = row
                .try_get("id")
                .map_err(|error| ServiceError::new(error.to_string()))?;
            let revn: i64 = row
                .try_get("revn")
                .map_err(|error| ServiceError::new(error.to_string()))?;
            task::enqueue_file_gc(&mut tx, file_id, revn, now_ms, &queue)
                .await
                .map_err(|error| ServiceError::new(error.to_string()))?;
        }
        tx.commit()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(rows.len() as u64)
    }
}
