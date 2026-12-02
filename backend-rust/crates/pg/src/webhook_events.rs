//! Webhook fan-out adapters.
//!
//! `PgWebhookEvents` queues the batched `process-webhook-event` task from the
//! RPC layer and ports `app.loggers.audit/process-event`'s webhook branch,
//! including the label-based dedupe of `wrk/submit!`.
//!
//! `PgWebhookFanout` runs the task: it resolves the active hooks for the
//! event's team, project or file, records the `webhook` trigger event and
//! queues one `run-webhook` task per hook, mirroring
//! `app.loggers.webhooks/process-event-handler`.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use rpc::commands::audit::{AuditRow, AuditStore};
use rpc::webhook_events::WebhookEvents;
use sqlx::Row;
use transit::{Map, Value};
use uuid::Uuid;
use worker::{ServiceError, WebhookFanout};

const TASK_PROCESS_WEBHOOK_EVENT: &str = "process-webhook-event";
const TASK_RUN_WEBHOOK: &str = "run-webhook";

const SQL_DELETE_PENDING: &str = "DELETE FROM task \
    WHERE name = $1 \
      AND queue = $2 \
      AND label = $3 \
      AND status = 'new' \
      AND scheduled_at > to_timestamp($4::bigint::double precision / 1000.0)";

const SQL_INSERT_TASK: &str = "insert into task \
        (id, name, props, queue, label, priority, max_retries, \
         created_at, modified_at, scheduled_at) \
   values ($1, $2, $3::text::jsonb, $4, $5, $6, $7, \
           to_timestamp($8::bigint::double precision / 1000.0), \
           to_timestamp($9::bigint::double precision / 1000.0), \
           to_timestamp($10::bigint::double precision / 1000.0))";

const SQL_WEBHOOKS_BY_TEAM: &str =
    "select id, uri, mtype from webhook where team_id = $1 and is_active = true";

const SQL_WEBHOOKS_BY_PROJECT: &str = "select w.id, w.uri, w.mtype \
      from webhook as w \
      join project as p on (p.team_id = w.team_id) \
     where p.id = $1 and w.is_active = true";

const SQL_WEBHOOKS_BY_FILE: &str = "select w.id, w.uri, w.mtype \
      from webhook as w \
      join project as p on (p.team_id = w.team_id) \
      join file as f on (f.project_id = p.id) \
     where f.id = $1 and w.is_active = true";

/// Queues `process-webhook-event` with the label dedupe of `wrk/submit!`.
#[derive(Debug, Clone)]
pub struct PgWebhookEvents {
    database: db::Database,
    queue: String,
}

impl PgWebhookEvents {
    /// Wrap a database handle and the fully qualified `webhooks` queue.
    #[must_use]
    pub fn new(database: db::Database, queue: impl Into<String>) -> Self {
        Self {
            database,
            queue: queue.into(),
        }
    }
}

#[async_trait]
impl WebhookEvents for PgWebhookEvents {
    async fn submit(
        &self,
        payload: Value,
        label: String,
        delay_ms: i64,
        dedupe: bool,
    ) -> Result<(), Cause> {
        let now_ms = now_ms();
        let mut tx = self.database.pool().begin().await.map_err(db::map_sqlx)?;
        if dedupe {
            sqlx::query(SQL_DELETE_PENDING)
                .bind(TASK_PROCESS_WEBHOOK_EVENT)
                .bind(&self.queue)
                .bind(&label)
                .bind(now_ms)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }
        insert_task(
            &mut tx,
            TASK_PROCESS_WEBHOOK_EVENT,
            &payload,
            &self.queue,
            &label,
            100,
            0,
            now_ms,
            now_ms.saturating_add(delay_ms),
        )
        .await?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

/// `process-webhook-event`: lookup, trigger audit row and `run-webhook` fan-out.
pub struct PgWebhookFanout {
    database: db::Database,
    queue: String,
    audit: Arc<dyn AuditStore>,
}

impl PgWebhookFanout {
    /// Wrap the database, the `webhooks` queue and the audit sink.
    #[must_use]
    pub fn new(
        database: db::Database,
        queue: impl Into<String>,
        audit: Arc<dyn AuditStore>,
    ) -> Self {
        Self {
            database,
            queue: queue.into(),
            audit,
        }
    }

    async fn lookup(&self, props: &Map) -> Result<Vec<Map>, ServiceError> {
        let Some((sql, id)) = lookup_target(props) else {
            return Ok(Vec::new());
        };
        let rows = sqlx::query(sql)
            .bind(id)
            .fetch_all(self.database.pool())
            .await
            .map_err(|cause| ServiceError::new(format!("{cause:?}")))?;
        rows.iter().map(webhook_row).collect()
    }
}

#[async_trait]
impl WebhookFanout for PgWebhookFanout {
    async fn fanout(&self, event: &Map) -> Result<u64, ServiceError> {
        let props = match event.get_kw("props") {
            Some(Value::Map(props)) => props.clone(),
            _ => Map::new(),
        };
        let hooks = self.lookup(&props).await?;
        let total = u64::try_from(hooks.len()).unwrap_or(u64::MAX);
        let name = event
            .get_kw("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let profile_id = event
            .get_kw("profile-id")
            .and_then(Value::as_uuid)
            .unwrap_or_else(Uuid::nil);
        let now = now_ms();
        let row = AuditRow {
            id: Uuid::new_v4(),
            name: "webhook".to_owned(),
            source: "backend".to_owned(),
            kind: "trigger".to_owned(),
            tracked_at_ms: now,
            created_at_ms: now,
            profile_id,
            ip_addr: "0.0.0.0".to_owned(),
            props: Value::map([
                (Value::kw("name"), Value::str(name)),
                (
                    Value::kw("total-affected"),
                    Value::Integer(i64::from(total_u32(total))),
                ),
            ]),
            context: Value::Map(Map::new()),
        };
        if let Err(cause) = self.audit.insert(vec![row]).await {
            tracing::warn!(?cause, "webhook trigger audit event failed");
        }
        for config in &hooks {
            let payload = Value::map([
                (Value::kw("event"), Value::Map(event.clone())),
                (Value::kw("config"), Value::Map(config.clone())),
            ]);
            let mut tx = self
                .database
                .pool()
                .begin()
                .await
                .map_err(|cause| ServiceError::new(cause.to_string()))?;
            insert_task(
                &mut tx,
                TASK_RUN_WEBHOOK,
                &payload,
                &self.queue,
                "",
                100,
                3,
                now,
                now,
            )
            .await
            .map_err(|cause| ServiceError::new(format!("{cause:?}")))?;
            tx.commit()
                .await
                .map_err(|cause| ServiceError::new(cause.to_string()))?;
        }
        Ok(total)
    }
}

/// The first present key wins, matching the `or` of `lookup-webhooks`.
fn lookup_target(props: &Map) -> Option<(&'static str, Uuid)> {
    for (key, sql) in [
        ("team-id", SQL_WEBHOOKS_BY_TEAM),
        ("project-id", SQL_WEBHOOKS_BY_PROJECT),
        ("file-id", SQL_WEBHOOKS_BY_FILE),
    ] {
        if let Some(id) = props.get_kw(key).and_then(Value::as_uuid) {
            return Some((sql, id));
        }
    }
    None
}

fn webhook_row(row: &sqlx::postgres::PgRow) -> Result<Map, ServiceError> {
    let id = row
        .try_get::<Uuid, _>("id")
        .map_err(|cause| ServiceError::new(cause.to_string()))?;
    let uri = row
        .try_get::<String, _>("uri")
        .map_err(|cause| ServiceError::new(cause.to_string()))?;
    let mtype = row
        .try_get::<String, _>("mtype")
        .map_err(|cause| ServiceError::new(cause.to_string()))?;
    Ok([
        (Value::kw("id"), Value::Uuid(id)),
        (Value::kw("uri"), Value::str(uri)),
        (Value::kw("mtype"), Value::str(mtype)),
    ]
    .into_iter()
    .collect())
}

fn total_u32(total: u64) -> u32 {
    u32::try_from(total).unwrap_or(u32::MAX)
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[allow(clippy::too_many_arguments)]
async fn insert_task(
    tx: &mut sqlx::Transaction<'_, db::Postgres>,
    name: &str,
    props: &Value,
    queue: &str,
    label: &str,
    priority: i16,
    max_retries: i16,
    now_ms: i64,
    scheduled_at_ms: i64,
) -> Result<(), Cause> {
    sqlx::query(SQL_INSERT_TASK)
        .bind(Uuid::new_v4())
        .bind(name)
        .bind(transit::encode_verbose(props))
        .bind(queue)
        .bind(label)
        .bind(priority)
        .bind(max_retries)
        .bind(now_ms)
        .bind(now_ms)
        .bind(scheduled_at_ms)
        .execute(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_prefers_team_then_project_then_file() {
        let team = Uuid::from_u128(1);
        let project = Uuid::from_u128(2);
        let file = Uuid::from_u128(3);
        let props = Value::map([
            (Value::kw("team-id"), Value::Uuid(team)),
            (Value::kw("project-id"), Value::Uuid(project)),
            (Value::kw("file-id"), Value::Uuid(file)),
        ]);
        let Value::Map(props) = props else {
            unreachable!()
        };
        assert_eq!(lookup_target(&props), Some((SQL_WEBHOOKS_BY_TEAM, team)));

        let mut props = props.clone();
        props.remove(&Value::kw("team-id"));
        assert_eq!(
            lookup_target(&props),
            Some((SQL_WEBHOOKS_BY_PROJECT, project))
        );

        props.remove(&Value::kw("project-id"));
        assert_eq!(lookup_target(&props), Some((SQL_WEBHOOKS_BY_FILE, file)));

        props.remove(&Value::kw("file-id"));
        assert_eq!(lookup_target(&props), None);
    }
}
