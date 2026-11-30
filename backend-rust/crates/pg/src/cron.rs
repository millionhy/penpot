//! `scheduled_task` lock adapter for the worker cron scheduler.
//!
//! The Clojure cron component upserts the row at start and keeps
//! `SELECT ... FOR UPDATE SKIP LOCKED` open for the whole run. Doing the same
//! here means two backend-worker replicas never execute one entry together.

use async_trait::async_trait;
use sqlx::{Postgres, Transaction};
use worker::{CronGuard, CronLock, Result, WorkerError};

const SQL_UPDATE_CRON_TASK: &str =
    "UPDATE scheduled_task SET cron_expr = $2, modified_at = now() WHERE id = $1";

/// PostgreSQL-backed cron lock.
#[derive(Debug, Clone)]
pub struct PgCronLock {
    database: db::Database,
}

impl PgCronLock {
    /// Wrap a database handle.
    #[must_use]
    pub fn new(database: db::Database) -> Self {
        Self { database }
    }

    /// The wrapped database handle.
    #[must_use]
    pub fn database(&self) -> &db::Database {
        &self.database
    }
}

#[async_trait]
impl CronLock for PgCronLock {
    async fn ensure(&self, id: &str, expression: &str) -> Result<()> {
        sqlx::query(worker::SQL_UPSERT_CRON_TASK)
            .bind(id)
            .bind(expression)
            .execute(self.database.pool())
            .await
            .map(|_| ())
            .map_err(WorkerError::repository)
    }

    async fn try_acquire(&self, id: &str, expression: &str) -> Result<Option<Box<dyn CronGuard>>> {
        let mut tx = self
            .database
            .begin()
            .await
            .map_err(|cause| WorkerError::repository(format!("{cause:?}")))?;
        for statement in [
            "SET LOCAL statement_timeout = 0",
            "SET LOCAL idle_in_transaction_session_timeout = 0",
        ] {
            sqlx::query(statement)
                .execute(&mut *tx)
                .await
                .map_err(WorkerError::repository)?;
        }

        let row = sqlx::query(worker::SQL_LOCK_SCHEDULED_TASK)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(WorkerError::repository)?;
        if row.is_none() {
            tx.rollback().await.map_err(WorkerError::repository)?;
            return Ok(None);
        }

        sqlx::query(SQL_UPDATE_CRON_TASK)
            .bind(id)
            .bind(expression)
            .execute(&mut *tx)
            .await
            .map_err(WorkerError::repository)?;
        Ok(Some(Box::new(PgCronGuard { tx })))
    }
}

struct PgCronGuard {
    tx: Transaction<'static, Postgres>,
}

#[async_trait]
impl CronGuard for PgCronGuard {
    async fn release(self: Box<Self>) -> Result<()> {
        self.tx.commit().await.map_err(WorkerError::repository)
    }
}
