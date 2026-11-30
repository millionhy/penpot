//! `send-user-feedback` mail queue (M97).
//!
//! The domain command renders the mail; this adapter only inserts the
//! `sendmail` task row, in the same shape `app.email/send!` uses.

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::feedback::FeedbackMailQueue;
use transit::Value;

use crate::task;

/// PostgreSQL feedback queue.
#[derive(Debug, Clone)]
pub struct PgFeedbackMailQueue {
    database: Database,
}

impl PgFeedbackMailQueue {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self { database }
    }
}

#[async_trait]
impl FeedbackMailQueue for PgFeedbackMailQueue {
    async fn enqueue(&self, mail: Value, queue: &str, now_ms: i64) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        task::enqueue_sendmail(&mut tx, &mail, queue, now_ms)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}
