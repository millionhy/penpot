//! File snapshot list used by `get-file-snapshots` (M51).
//!
//! Mirrors `fsnap/get-visible-snapshots`: labelled `file_change` rows split
//! into unexpired system rows and live user rows, each side capped at 500.
//! The blob-backed create, preview and restore commands stay out of scope
//! until the write path lands.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use super::files::FileStore;
use super::{authentication_required, not_found, params_validation};
use crate::auth::Clock;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

/// One row of `sql:get-visible-snapshots`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotRow {
    pub id: Uuid,
    pub label: String,
    pub revn: i64,
    pub version: Option<i32>,
    pub created_at_ms: i64,
    pub modified_at_ms: Option<i64>,
    pub created_by: String,
    pub locked_by: Option<Uuid>,
    pub profile_id: Option<Uuid>,
    pub deleted_at_ms: Option<i64>,
}

/// The snapshot reads of `app.features.file-snapshots`.
#[async_trait]
pub trait SnapshotStore: FileStore {
    /// Visible snapshots of one file, newest first.
    async fn visible_snapshots(
        &self,
        file_id: Uuid,
        now_ms: i64,
    ) -> Result<Vec<SnapshotRow>, Cause>;
}

/// Registers the M51 snapshot list.
pub struct SnapshotCommands {
    pub store: Arc<dyn SnapshotStore>,
    clock: Clock,
}

impl SnapshotCommands {
    #[must_use]
    pub fn new(store: Arc<dyn SnapshotStore>) -> Self {
        Self {
            store,
            clock: Arc::new(system_now_ms),
        }
    }

    /// Freeze the handler clock. Tests use it; production keeps the wall
    /// clock.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("get-file-snapshots", move |ctx| {
                get_file_snapshots(Arc::clone(&store), Arc::clone(&clock), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "file-id",
                ParamKind::Uuid,
            )])),
        );
    }
}

fn get_file_snapshots(
    store: Arc<dyn SnapshotStore>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = ctx
            .param("file-id")
            .and_then(Value::as_uuid)
            .ok_or_else(params_validation)?;
        if store.file_permissions(profile_id, file_id).await?.is_none() {
            return Err(not_found());
        }
        let rows = store.visible_snapshots(file_id, clock()).await?;
        Ok(CommandResult::ok(Value::vector(
            rows.iter().map(snapshot_map),
        )))
    })
}

fn snapshot_map(row: &SnapshotRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("label"), Value::str(row.label.clone())),
        (Value::kw("revn"), Value::Integer(row.revn)),
        (
            Value::kw("version"),
            row.version
                .map_or(Value::Nil, |version| Value::Integer(i64::from(version))),
        ),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (
            Value::kw("modified-at"),
            row.modified_at_ms.map_or(Value::Nil, Value::Instant),
        ),
        (Value::kw("created-by"), Value::str(row.created_by.clone())),
        (
            Value::kw("locked-by"),
            row.locked_by.map_or(Value::Nil, Value::Uuid),
        ),
        (
            Value::kw("profile-id"),
            row.profile_id.map_or(Value::Nil, Value::Uuid),
        ),
        (
            Value::kw("deleted-at"),
            row.deleted_at_ms.map_or(Value::Nil, Value::Instant),
        ),
    ])
}

fn system_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}
