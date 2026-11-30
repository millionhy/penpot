//! PostgreSQL adapter for `audit-log-archive` and `audit-log-gc`.

use async_trait::async_trait;
use sqlx::Row;
use worker::{AuditArchiveSink, AuditLogEvent, AuditLogTasks, ServiceError, AUDIT_ARCHIVE_BATCH};

const SQL_SELECT_CHUNK: &str = "SELECT id, name, source, type, \
        (extract(epoch FROM COALESCE(tracked_at, created_at)) * 1000)::bigint AS tracked_at_ms, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        profile_id, COALESCE(host(ip_addr), '0.0.0.0') AS ip_addr, \
        COALESCE(props, '{}'::jsonb) AS props, \
        COALESCE(context, '{}'::jsonb) AS context \
   FROM audit_log \
  WHERE archived_at IS NULL \
  ORDER BY created_at ASC \
  LIMIT $1 \
    FOR UPDATE SKIP LOCKED";

const SQL_MARK_ARCHIVED: &str = "UPDATE audit_log SET archived_at = now() WHERE id = ANY($1)";

const SQL_DELETE_ARCHIVED: &str = "DELETE FROM audit_log WHERE archived_at IS NOT NULL";

/// The two audit-log tasks over the shared database.
#[derive(Debug, Clone)]
pub struct PgAuditTasks {
    database: db::Database,
}

impl PgAuditTasks {
    /// Build the adapter.
    #[must_use]
    pub fn new(database: db::Database) -> Self {
        Self { database }
    }
}

#[async_trait]
impl AuditLogTasks for PgAuditTasks {
    async fn archive_chunk(&self, sink: &dyn AuditArchiveSink) -> Result<u64, ServiceError> {
        let mut tx = self
            .database
            .pool()
            .begin()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let rows = sqlx::query(SQL_SELECT_CHUNK)
            .bind(AUDIT_ARCHIVE_BATCH)
            .fetch_all(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        if rows.is_empty() {
            return Ok(0);
        }

        let events = rows
            .iter()
            .map(decode_event)
            .collect::<Result<Vec<_>, ServiceError>>()?;
        let accepted = sink
            .send(&events)
            .await
            .map_err(|error| ServiceError::new(error.message()))?;
        if !accepted {
            return Ok(0);
        }

        let ids: Vec<uuid::Uuid> = events.iter().map(|event| event.id).collect();
        let updated = sqlx::query(SQL_MARK_ARCHIVED)
            .bind(&ids)
            .execute(&mut *tx)
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        tx.commit()
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(updated.rows_affected())
    }

    async fn gc(&self) -> Result<u64, ServiceError> {
        let deleted = sqlx::query(SQL_DELETE_ARCHIVED)
            .execute(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(deleted.rows_affected())
    }
}

fn decode_event(row: &sqlx::postgres::PgRow) -> Result<AuditLogEvent, ServiceError> {
    let props: String = row
        .try_get("props")
        .map_err(|error| ServiceError::new(error.to_string()))?;
    let context: String = row
        .try_get("context")
        .map_err(|error| ServiceError::new(error.to_string()))?;
    Ok(AuditLogEvent {
        id: row
            .try_get("id")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        name: row
            .try_get("name")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        source: row
            .try_get("source")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        kind: row
            .try_get("type")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        tracked_at_ms: row
            .try_get("tracked_at_ms")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        created_at_ms: row
            .try_get("created_at_ms")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        profile_id: row
            .try_get("profile_id")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        ip_addr: row
            .try_get("ip_addr")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        props: transit::decode(&props)
            .map_err(|error| ServiceError::new(format!("invalid props: {error}")))?,
        context: transit::decode(&context)
            .map_err(|error| ServiceError::new(format!("invalid context: {error}")))?,
    })
}
