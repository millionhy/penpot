//! File snapshot list and metadata writes (M51 and M52).
//!
//! Mirrors `fsnap/get-visible-snapshots`: labelled `file_change` rows split
//! into unexpired system rows and live user rows, each side capped at 500.
//! M52 added the label, delete, lock and unlock writes and M53 the read-only
//! preview. The blob-backed create and restore commands stay out of scope
//! until the write path lands.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use super::files::{decode_file_blob, permission_map, FileBlobStore, FileDataBackend, FileStore};
use super::{authentication_required, cause, not_found, params_validation};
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

/// The fields `fsnap/get-minimal-snapshot` returns.
///
/// The metadata writes only need the owning file and the creator checks, not
/// the blob or the decoded feature set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotRef {
    pub id: Uuid,
    pub file_id: Uuid,
    pub label: String,
    pub created_by: String,
    pub profile_id: Option<Uuid>,
    pub locked_by: Option<Uuid>,
}

/// One `fsnap/get-snapshot` row: the label metadata plus the blob handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotBundleRow {
    pub id: Uuid,
    pub revn: i64,
    pub version: Option<i32>,
    pub features: Vec<String>,
    pub backend: FileDataBackend,
    pub data: Option<Vec<u8>>,
    pub storage_ref_id: Option<String>,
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

    /// `fsnap/get-minimal-snapshot`: one visible labelled row by id.
    async fn minimal_snapshot(&self, id: Uuid, now_ms: i64) -> Result<Option<SnapshotRef>, Cause>;

    /// `fsnap/get-snapshot`: a labelled row with its file data handle.
    async fn snapshot_bundle(
        &self,
        file_id: Uuid,
        id: Uuid,
        now_ms: i64,
    ) -> Result<Option<SnapshotBundleRow>, Cause>;

    /// `fsnap/update!`: relabel the row and clear its deleted markers.
    async fn update_snapshot(
        &self,
        id: Uuid,
        file_id: Uuid,
        label: &str,
        now_ms: i64,
    ) -> Result<bool, Cause>;

    /// `fsnap/delete!`: soft delete both the change row and its data row.
    async fn delete_snapshot(
        &self,
        id: Uuid,
        file_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<bool, Cause>;

    /// `fsnap/lock-by!`.
    async fn lock_snapshot(&self, id: Uuid, profile_id: Uuid) -> Result<bool, Cause>;

    /// `fsnap/unlock!`.
    async fn unlock_snapshot(&self, id: Uuid) -> Result<bool, Cause>;
}

/// Registers the M51 snapshot list and the M52 metadata writes.
pub struct SnapshotCommands {
    pub store: Arc<dyn SnapshotStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    /// Task queue of `delete-object`, already carrying the tenant prefix.
    pub queue: String,
    /// `deletion-delay` in milliseconds.
    pub deletion_delay_ms: i64,
    clock: Clock,
}

impl SnapshotCommands {
    #[must_use]
    pub fn new(store: Arc<dyn SnapshotStore>, tenant: &str, deletion_delay: Duration) -> Self {
        Self {
            store,
            blob_store: None,
            queue: format!("{tenant}:default"),
            deletion_delay_ms: i64::try_from(deletion_delay.as_millis()).unwrap_or(i64::MAX),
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

    /// Read `storage`-backed snapshot blobs through the object store.
    #[must_use]
    pub fn with_blob_store(mut self, blob_store: Arc<dyn FileBlobStore>) -> Self {
        self.blob_store = Some(blob_store);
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

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        let blob_store = self.blob_store.clone();
        registry.register(
            Command::new("get-file-snapshot", move |ctx| {
                get_file_snapshot(
                    Arc::clone(&store),
                    blob_store.clone(),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::optional("features", ParamKind::Set(Box::new(ParamKind::Str))),
            ])),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("update-file-snapshot", move |ctx| {
                update_file_snapshot(Arc::clone(&store), Arc::clone(&clock), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::required("label", ParamKind::Str),
            ])),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        let queue = self.queue.clone();
        let deletion_delay_ms = self.deletion_delay_ms;
        registry.register(
            Command::new("delete-file-snapshot", move |ctx| {
                delete_file_snapshot(
                    Arc::clone(&store),
                    Arc::clone(&clock),
                    queue.clone(),
                    deletion_delay_ms,
                    ctx,
                )
            })
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("lock-file-snapshot", move |ctx| {
                lock_file_snapshot(Arc::clone(&store), Arc::clone(&clock), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("unlock-file-snapshot", move |ctx| {
                unlock_file_snapshot(Arc::clone(&store), Arc::clone(&clock), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "id",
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

fn get_file_snapshot(
    store: Arc<dyn SnapshotStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let id = required_uuid(&ctx, "id")?;
        let Some(flags) = store.file_permissions(profile_id, file_id).await? else {
            return Err(not_found());
        };
        let now_ms = clock();
        let Some(snapshot) = store.snapshot_bundle(file_id, id, now_ms).await? else {
            return Err(cause(
                "not-found",
                "snapshot-not-found",
                Some("unable to find snapshot with the provided id"),
            ));
        };
        let Some(row) = store.file_bundle(file_id).await? else {
            return Err(not_found());
        };
        let data = decode_file_blob(
            snapshot.backend,
            snapshot.data.as_deref(),
            snapshot.storage_ref_id.as_deref(),
            blob_store.as_deref(),
        )
        .await?;
        let features: BTreeSet<String> = snapshot.features.into_iter().collect();
        let vern = i32::try_from(now_ms.rem_euclid(100_000)).unwrap_or(0);
        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(row.id)),
            (
                Value::kw("features"),
                Value::Set(features.into_iter().map(Value::str).collect()),
            ),
            (
                Value::kw("has-media-trimmed"),
                Value::Bool(row.has_media_trimmed),
            ),
            (
                Value::kw("comment-thread-seqn"),
                Value::Integer(row.comment_thread_seqn),
            ),
            (Value::kw("name"), Value::str(row.name)),
            (Value::kw("revn"), Value::Integer(snapshot.revn)),
            (Value::kw("vern"), Value::Integer(i64::from(vern))),
            (
                Value::kw("version"),
                snapshot
                    .version
                    .map_or(Value::Nil, |version| Value::Integer(i64::from(version))),
            ),
            (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
            (Value::kw("is-shared"), Value::Bool(row.is_shared)),
            (Value::kw("project-id"), Value::Uuid(row.project_id)),
            (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
            (Value::kw("data"), data),
            (Value::kw("permissions"), permission_map(flags)),
        ])))
    })
}

fn update_file_snapshot(
    store: Arc<dyn SnapshotStore>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let id = required_uuid(&ctx, "id")?;
        let label = match ctx.param("label") {
            Some(Value::Str(label)) if !label.trim().is_empty() => label.clone(),
            _ => return Err(params_validation()),
        };
        let now_ms = clock();
        let Some(snapshot) = store.minimal_snapshot(id, now_ms).await? else {
            return Err(not_found());
        };
        check_edition(store.as_ref(), profile_id, snapshot.file_id).await?;
        let updated = store
            .update_snapshot(id, snapshot.file_id, &label, now_ms)
            .await?;
        Ok(CommandResult::ok(Value::Bool(updated)))
    })
}

fn delete_file_snapshot(
    store: Arc<dyn SnapshotStore>,
    clock: Clock,
    queue: String,
    deletion_delay_ms: i64,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let id = required_uuid(&ctx, "id")?;
        let now_ms = clock();
        let Some(snapshot) = store.minimal_snapshot(id, now_ms).await? else {
            return Err(not_found());
        };
        check_edition(store.as_ref(), profile_id, snapshot.file_id).await?;
        if snapshot.created_by != "user" {
            return Err(cause(
                "validation",
                "system-snapshots-cant-be-deleted",
                None,
            ));
        }
        if let Some(locked_by) = snapshot.locked_by {
            if locked_by != profile_id {
                return Err(cause("validation", "snapshot-is-locked", None));
            }
        }
        let deleted_at_ms = now_ms.saturating_add(deletion_delay_ms);
        let deleted = store
            .delete_snapshot(id, snapshot.file_id, deleted_at_ms, now_ms, &queue)
            .await?;
        Ok(CommandResult::ok(Value::Bool(deleted)))
    })
}

fn lock_file_snapshot(
    store: Arc<dyn SnapshotStore>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let id = required_uuid(&ctx, "id")?;
        let now_ms = clock();
        let Some(snapshot) = store.minimal_snapshot(id, now_ms).await? else {
            return Err(not_found());
        };
        check_edition(store.as_ref(), profile_id, snapshot.file_id).await?;
        if snapshot.created_by != "user" {
            return Err(cause(
                "validation",
                "system-snapshots-cant-be-locked",
                Some("Only user-created versions can be locked"),
            ));
        }
        if snapshot.profile_id != Some(profile_id) {
            return Err(cause(
                "validation",
                "only-creator-can-lock",
                Some("Only the version creator can lock it"),
            ));
        }
        if snapshot.locked_by.is_some() {
            return Err(cause(
                "validation",
                "snapshot-already-locked",
                Some("Version is already locked"),
            ));
        }
        let locked = store.lock_snapshot(id, profile_id).await?;
        Ok(CommandResult::ok(Value::Bool(locked)))
    })
}

fn unlock_file_snapshot(
    store: Arc<dyn SnapshotStore>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let id = required_uuid(&ctx, "id")?;
        let now_ms = clock();
        let Some(snapshot) = store.minimal_snapshot(id, now_ms).await? else {
            return Err(not_found());
        };
        check_edition(store.as_ref(), profile_id, snapshot.file_id).await?;
        if snapshot.created_by != "user" {
            return Err(cause(
                "validation",
                "system-snapshots-cant-be-unlocked",
                Some("Only user-created versions can be unlocked"),
            ));
        }
        if snapshot.profile_id != Some(profile_id) {
            return Err(cause(
                "validation",
                "only-creator-can-unlock",
                Some("Only the version creator can unlock it"),
            ));
        }
        if snapshot.locked_by.is_none() {
            return Err(cause(
                "validation",
                "snapshot-not-locked",
                Some("Version is not locked"),
            ));
        }
        let unlocked = store.unlock_snapshot(id).await?;
        Ok(CommandResult::ok(Value::Bool(unlocked)))
    })
}

async fn check_edition(
    store: &dyn SnapshotStore,
    profile_id: Uuid,
    file_id: Uuid,
) -> Result<(), Cause> {
    match store.file_permissions(profile_id, file_id).await? {
        Some(flags) if flags.edits() => Ok(()),
        Some(_) | None => Err(not_found()),
    }
}

fn required_uuid(ctx: &CommandContext, name: &str) -> Result<Uuid, Cause> {
    ctx.param(name)
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)
}

fn system_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}
