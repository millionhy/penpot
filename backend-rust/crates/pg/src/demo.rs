//! PostgreSQL adapter for the `demo-purge` task.

use async_trait::async_trait;
use chrono::Utc;
use uuid::Uuid;
use worker::{task_queue, DemoPurgeTasks, ServiceError};

use crate::task;

const SQL_MARK_PROFILE_DELETED: &str = "UPDATE profile \
      SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
    WHERE id = $1";

/// Marks demo profiles for deletion and queues their cleanup.
#[derive(Debug, Clone)]
pub struct PgDemoPurge {
    database: db::Database,
    tenant: String,
}

impl PgDemoPurge {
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
impl DemoPurgeTasks for PgDemoPurge {
    async fn purge(&self, profile_id: Uuid) -> Result<bool, ServiceError> {
        let mut tx = self
            .database
            .pool()
            .begin()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let now = Utc::now().timestamp_millis();
        let updated = sqlx::query(SQL_MARK_PROFILE_DELETED)
            .bind(profile_id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        task::enqueue_delete_object(
            &mut tx,
            "profile",
            profile_id,
            now,
            now,
            &task_queue(&self.tenant, "default"),
        )
        .await
        .map_err(|error| ServiceError::new(error.to_string()))?;
        tx.commit()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(updated.rows_affected() > 0)
    }
}
