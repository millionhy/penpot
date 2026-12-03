//! Submission of the post-commit `process-webhook-event` task.
//!
//! The Clojure audit middleware feeds every command marked
//! `::webhooks/event?` into the `webhooks` queue. `update-file` batches its
//! events under a per-profile/file label, so a burst of saves turns into one
//! delivery after the batch timeout.

use async_trait::async_trait;
use errors::Cause;
use transit::Value;

use crate::audit_middleware::clean_props;
use crate::context::CommandContext;

/// `::webhooks/batch-timeout` of `update-file`.
pub const UPDATE_FILE_BATCH_MS: i64 = 2 * 60 * 1000;
/// `::webhooks/batch-timeout` of `update-project-pin`.
pub const UPDATE_PROJECT_PIN_BATCH_MS: i64 = 5 * 1000;

/// Queue a `process-webhook-event` task.
#[async_trait]
pub trait WebhookEvents: Send + Sync {
    /// `payload` is the RPC event without `type`, `context`, `source` and
    /// `ip-addr`; `label` names the task and, when `dedupe` is set, replaces
    /// the pending row with the same label.
    async fn submit(
        &self,
        payload: Value,
        label: String,
        delay_ms: i64,
        dedupe: bool,
    ) -> Result<(), Cause>;
}

/// The queued event shape of `process-webhook-event`.
#[must_use]
pub fn event_payload(
    now_ms: i64,
    name: &str,
    ctx: &CommandContext,
    props: Option<&Value>,
    replace_props: Option<&Value>,
    actor: Option<uuid::Uuid>,
) -> Value {
    // `prepare-rpc-event`: `::audit/replace-props` wins over the params;
    // otherwise result props merge over them.
    let props = match replace_props {
        Some(replace) => replace.clone(),
        None => match props.and_then(Value::as_map) {
            Some(extra) => {
                let mut merged = ctx.params.as_map().cloned().unwrap_or_default();
                for (key, value) in extra.iter() {
                    merged.insert(key.clone(), value.clone());
                }
                Value::Map(merged)
            }
            None => ctx.params.clone(),
        },
    };
    let props = clean_props(&props);
    let profile_id = actor
        .or_else(|| ctx.profile_id())
        .unwrap_or_else(uuid::Uuid::nil);
    Value::map([
        (Value::kw("name"), Value::str(name)),
        (Value::kw("profile-id"), Value::Uuid(profile_id)),
        (Value::kw("props"), props),
        (Value::kw("created-at"), Value::Instant(now_ms)),
        (Value::kw("tracked-at"), Value::Instant(now_ms)),
    ])
}
