//! Submission of the post-commit `process-webhook-event` task.
//!
//! The Clojure audit middleware feeds every command marked
//! `::webhooks/event?` into the `webhooks` queue. `update-file` batches its
//! events under a per-profile/file label, so a burst of saves turns into one
//! delivery after the batch timeout.

use async_trait::async_trait;
use errors::Cause;
use transit::Value;

/// `::webhooks/batch-timeout` of `update-file`.
pub const UPDATE_FILE_BATCH_MS: i64 = 2 * 60 * 1000;

/// Queue a `process-webhook-event` task.
#[async_trait]
pub trait WebhookEvents: Send + Sync {
    /// `payload` is the RPC event without `type`, `context`, `source` and
    /// `ip-addr`; `label` dedupes the pending row.
    async fn submit(&self, payload: Value, label: String, delay_ms: i64) -> Result<(), Cause>;
}
