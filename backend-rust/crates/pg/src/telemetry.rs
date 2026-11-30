//! PostgreSQL adapter for the `telemetry` event buffer.

use async_trait::async_trait;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;
use worker::{ServiceError, TelemetryEvent, TelemetryTasks, TELEMETRY_BATCH_SIZE};

const SQL_GC: &str = "DELETE FROM audit_log \
     WHERE source LIKE 'telemetry:%' \
       AND created_at < now() - interval '7 days'";

const SQL_FETCH: &str = "SELECT id, name, type, source, \
        (extract(epoch FROM COALESCE(tracked_at, created_at)) * 1000)::bigint AS tracked_at_ms, \
        profile_id, \
        COALESCE(props, '{}'::jsonb) AS props, \
        COALESCE(context, '{}'::jsonb) AS context \
   FROM audit_log \
  WHERE source LIKE 'telemetry:%' \
  ORDER BY created_at ASC \
  LIMIT $1";

const SQL_DELETE: &str = "DELETE FROM audit_log WHERE id = ANY($1)";

const SQL_INSTANCE_ID: &str = "SELECT content FROM server_prop WHERE id = 'instance-id'";

/// Audit-log rows in telemetry mode.
#[derive(Debug, Clone)]
pub struct PgTelemetryTasks {
    database: db::Database,
}

impl PgTelemetryTasks {
    /// Build the adapter.
    #[must_use]
    pub fn new(database: db::Database) -> Self {
        Self { database }
    }

    /// Read the persisted instance id used in every telemetry payload.
    ///
    /// # Errors
    ///
    /// Returns a service error when the query fails or the stored value is
    /// not a Transit UUID.
    pub async fn instance_id(&self) -> Result<Option<Uuid>, ServiceError> {
        let content: Option<String> = sqlx::query_scalar(SQL_INSTANCE_ID)
            .fetch_optional(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let Some(content) = content else {
            return Ok(None);
        };
        match transit::decode(&content) {
            Ok(Value::Uuid(id)) => Ok(Some(id)),
            Ok(_) => Err(ServiceError::new("instance-id is not a UUID")),
            Err(error) => Err(ServiceError::new(format!("invalid instance-id: {error}"))),
        }
    }
}

#[async_trait]
impl TelemetryTasks for PgTelemetryTasks {
    async fn gc(&self) -> Result<u64, ServiceError> {
        let deleted = sqlx::query(SQL_GC)
            .execute(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(deleted.rows_affected())
    }

    async fn fetch_batch(&self) -> Result<Vec<TelemetryEvent>, ServiceError> {
        let rows = sqlx::query(SQL_FETCH)
            .bind(TELEMETRY_BATCH_SIZE)
            .fetch_all(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        rows.iter().map(decode_event).collect()
    }

    async fn delete_batch(&self, ids: &[Uuid]) -> Result<u64, ServiceError> {
        if ids.is_empty() {
            return Ok(0);
        }
        let deleted = sqlx::query(SQL_DELETE)
            .bind(ids)
            .execute(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(deleted.rows_affected())
    }
}

fn decode_event(row: &sqlx::postgres::PgRow) -> Result<TelemetryEvent, ServiceError> {
    let props: String = row
        .try_get("props")
        .map_err(|error| ServiceError::new(error.to_string()))?;
    let context: String = row
        .try_get("context")
        .map_err(|error| ServiceError::new(error.to_string()))?;
    Ok(TelemetryEvent {
        id: row
            .try_get("id")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        name: row
            .try_get("name")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        kind: row
            .try_get("type")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        source: row
            .try_get("source")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        tracked_at_ms: row
            .try_get("tracked_at_ms")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        profile_id: row
            .try_get("profile_id")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        props: transit::decode(&props)
            .map_err(|error| ServiceError::new(format!("invalid props: {error}")))?,
        context: transit::decode(&context)
            .map_err(|error| ServiceError::new(format!("invalid context: {error}")))?,
    })
}
