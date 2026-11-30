//! `audit_log` appender for `push-audit-events`.
//!
//! `props` and `context` use verbose Transit JSON, the same encoding as
//! Clojure's `db/tjson`, stored in the existing `jsonb` columns.

use async_trait::async_trait;
use errors::Cause;
use rpc::commands::audit::{AuditRow, AuditStore};

const SQL_INSERT: &str = "INSERT INTO audit_log \
        (id, name, source, type, tracked_at, created_at, profile_id, \
         ip_addr, props, context) \
     VALUES ($1, $2, $3, $4, \
             to_timestamp($5::bigint / 1000.0), \
             to_timestamp($6::bigint / 1000.0), \
             $7, $8::inet, $9::jsonb, $10::jsonb)";

/// Appends frontend audit events without owning a transaction.
#[derive(Debug, Clone)]
pub struct PgAuditStore {
    database: db::Database,
}

impl PgAuditStore {
    #[must_use]
    pub fn new(database: db::Database) -> Self {
        Self { database }
    }
}

#[async_trait]
impl AuditStore for PgAuditStore {
    async fn insert(&self, rows: Vec<AuditRow>) -> Result<(), Cause> {
        for row in rows {
            let props = transit::encode_verbose(&row.props);
            let context = transit::encode_verbose(&row.context);
            sqlx::query(SQL_INSERT)
                .bind(row.id)
                .bind(&row.name)
                .bind(&row.source)
                .bind(&row.kind)
                .bind(row.tracked_at_ms)
                .bind(row.created_at_ms)
                .bind(row.profile_id)
                .bind(&row.ip_addr)
                .bind(props)
                .bind(context)
                .execute(self.database.pool())
                .await
                .map_err(db::map_sqlx)?;
        }
        Ok(())
    }
}
