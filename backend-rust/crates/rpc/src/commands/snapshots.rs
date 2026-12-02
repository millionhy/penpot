//! File snapshot list and metadata writes (M51 and M52).
//!
//! Mirrors `fsnap/get-visible-snapshots`: labelled `file_change` rows split
//! into unexpired system rows and live user rows, each side capped at 500.
//! M52 added the label, delete, lock and unlock writes and M53 the read-only
//! preview. M104 adds the blob-backed create command; restore stays out of
//! scope until its write path lands.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use super::files::{
    decode_file_blob, decode_realized_file, permission_map, FileBlobStore, FileDataBackend,
    FileStore,
};
use super::{authentication_required, cause, not_found, params_validation};
use crate::auth::Clock;
use crate::climit::command_limits;
use crate::context::CommandContext;
use crate::notify::{self, NoopNotifier, Notifier};
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::quotes::{QuoteChecker, QuoteRequest, QuoteTarget};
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
    pub migrations: Option<Vec<String>>,
    pub modified_at_ms: i64,
    pub backend: FileDataBackend,
    pub data: Option<Vec<u8>>,
    pub storage_ref_id: Option<String>,
}

/// Live user snapshot counts used by the `snapshots-per-file` and
/// `snapshots-per-team` quotes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SnapshotCounts {
    pub per_file: i64,
    pub per_team: i64,
}

/// One `fsnap/create!` insert, already encoded by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSnapshot {
    pub id: Uuid,
    pub file_id: Uuid,
    pub revn: i64,
    pub version: Option<i32>,
    pub label: String,
    pub features: Vec<String>,
    pub migrations: Vec<String>,
    pub profile_id: Option<Uuid>,
    pub created_at_ms: i64,
    /// `fdata::encode` payload stored in `file_data.data`.
    pub data: Vec<u8>,
    /// `user` for the version camera; `system` for restore backups.
    pub created_by: String,
    /// Soft-delete marker; system backups expire after the deletion delay.
    pub deleted_at_ms: Option<i64>,
}

/// One `fsnap/restore!` write, with the snapshot blob already decoded and
/// re-encoded as plain realized data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreSnapshot {
    pub file_id: Uuid,
    pub snapshot_id: Uuid,
    pub expected_revn: i64,
    pub vern: i32,
    pub version: Option<i32>,
    pub features: Vec<String>,
    pub migrations: Option<Vec<String>>,
    pub modified_at_ms: i64,
    pub now_ms: i64,
    pub data: Vec<u8>,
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

    /// `::quotes/snapshots-per-file` and `::quotes/snapshots-per-team`.
    async fn snapshot_counts(&self, file_id: Uuid, team_id: Uuid) -> Result<SnapshotCounts, Cause>;

    /// `fsnap/create!`: insert the change row and the snapshot blob in one
    /// transaction.
    async fn create_snapshot(&self, snapshot: NewSnapshot) -> Result<(), Cause>;

    /// `fsnap/restore!`: lock the file, replace its data and soft-delete
    /// both thumbnail tables. Returns the new `vern`.
    async fn restore_snapshot(&self, restore: RestoreSnapshot) -> Result<i32, Cause>;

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
    /// `quotes-snapshots-per-file`; `Integer/MAX_VALUE` when unset.
    pub max_snapshots_per_file: i64,
    /// `quotes-snapshots-per-team`; `Integer/MAX_VALUE` when unset.
    pub max_snapshots_per_team: i64,
    notifier: Arc<dyn Notifier>,
    quotes: Option<Arc<QuoteChecker>>,
    /// Use the file team's plan for `restore-file-snapshot` backups and
    /// `delete-file-snapshot` markers when the `subscriptions` flag is on.
    subscriptions: bool,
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
            max_snapshots_per_file: i64::from(i32::MAX),
            max_snapshots_per_team: i64::from(i32::MAX),
            notifier: Arc::new(NoopNotifier),
            quotes: None,
            subscriptions: false,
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

    /// Override `quotes-snapshots-per-file` and `quotes-snapshots-per-team`.
    #[must_use]
    pub fn with_snapshot_quota(mut self, per_file: i64, per_team: i64) -> Self {
        self.max_snapshots_per_file = per_file;
        self.max_snapshots_per_team = per_team;
        self
    }

    /// Wire `snapshots-per-file` and `snapshots-per-team` through the quote
    /// engine; without a checker the fixed config caps still apply.
    #[must_use]
    pub fn with_quotes(mut self, quotes: Option<Arc<QuoteChecker>>) -> Self {
        self.quotes = quotes;
        self
    }

    /// Query the file team's plan for snapshot retention when the
    /// `subscriptions` flag is on.
    #[must_use]
    pub fn with_subscriptions(mut self, subscriptions: bool) -> Self {
        self.subscriptions = subscriptions;
        self
    }

    /// Publish `file-restored` to the file topic.
    #[must_use]
    pub fn with_notifier(mut self, notifier: Arc<dyn Notifier>) -> Self {
        self.notifier = notifier;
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
        let subscriptions = self.subscriptions;
        registry.register(
            Command::new("delete-file-snapshot", move |ctx| {
                delete_file_snapshot(
                    Arc::clone(&store),
                    Arc::clone(&clock),
                    queue.clone(),
                    deletion_delay_ms,
                    subscriptions,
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

        self.register_create(registry);
        self.register_restore(registry);
    }

    fn register_create(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        let blob_store = self.blob_store.clone();
        let max_per_file = self.max_snapshots_per_file;
        let max_per_team = self.max_snapshots_per_team;
        let quotes = self.quotes.clone();
        registry.register(
            Command::new("create-file-snapshot", move |ctx| {
                create_file_snapshot(
                    Arc::clone(&store),
                    blob_store.clone(),
                    Arc::clone(&clock),
                    max_per_file,
                    max_per_team,
                    quotes.clone(),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::optional("label", ParamKind::Str),
            ]))
            .climits(command_limits("create-file-snapshot")),
        );
    }

    fn register_restore(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        let blob_store = self.blob_store.clone();
        let notifier = Arc::clone(&self.notifier);
        let deletion_delay_ms = self.deletion_delay_ms;
        let subscriptions = self.subscriptions;
        registry.register(
            Command::new("restore-file-snapshot", move |ctx| {
                restore_file_snapshot(
                    Arc::clone(&store),
                    blob_store.clone(),
                    Arc::clone(&notifier),
                    Arc::clone(&clock),
                    deletion_delay_ms,
                    subscriptions,
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("id", ParamKind::Uuid),
            ]))
            .climits(command_limits("restore-file-snapshot")),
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
        let migrations: BTreeSet<String> = snapshot
            .migrations
            .unwrap_or_default()
            .into_iter()
            .collect();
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
            (
                Value::kw("migrations"),
                Value::Set(migrations.into_iter().map(Value::str).collect()),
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
    subscriptions: bool,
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
        let delay_ms = snapshot_delay(
            store.as_ref(),
            snapshot.file_id,
            deletion_delay_ms,
            subscriptions,
        )
        .await?;
        let deleted_at_ms = now_ms.saturating_add(delay_ms);
        let deleted = store
            .delete_snapshot(id, snapshot.file_id, deleted_at_ms, now_ms, &queue)
            .await?;
        Ok(CommandResult::ok(Value::Bool(deleted)))
    })
}

async fn snapshot_delay(
    store: &dyn SnapshotStore,
    file_id: Uuid,
    deletion_delay_ms: i64,
    subscriptions: bool,
) -> Result<i64, Cause> {
    if !subscriptions {
        return Ok(deletion_delay_ms);
    }
    match store.team_subscription(file_id).await? {
        Some(subscription) => Ok(crate::logical_deletion::deletion_delay_ms(
            deletion_delay_ms,
            Some(&subscription),
        )),
        None => Ok(deletion_delay_ms),
    }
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

fn create_file_snapshot(
    store: Arc<dyn SnapshotStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    clock: Clock,
    max_per_file: i64,
    max_per_team: i64,
    quotes: Option<Arc<QuoteChecker>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let label = match ctx.param("label") {
            None => None,
            Some(Value::Str(label)) => Some(label.clone()),
            Some(_) => return Err(params_validation()),
        };
        check_edition(store.as_ref(), profile_id, file_id).await?;
        let Some(row) = store.file_bundle(file_id).await? else {
            return Err(not_found());
        };
        if let Some(quotes) = quotes {
            let request = QuoteRequest::new(profile_id)
                .with_team(row.team_id)
                .with_project(row.project_id)
                .with_file(file_id);
            quotes
                .check(QuoteTarget::SnapshotsPerFile, &request)
                .await?;
            quotes
                .check(QuoteTarget::SnapshotsPerTeam, &request)
                .await?;
        } else {
            let counts = store.snapshot_counts(file_id, row.team_id).await?;
            if counts.per_file >= max_per_file {
                return Err(quota_reached(
                    "snapshots-per-file",
                    max_per_file,
                    counts.per_file,
                ));
            }
            if counts.per_team >= max_per_team {
                return Err(quota_reached(
                    "snapshots-per-team",
                    max_per_team,
                    counts.per_team,
                ));
            }
        }
        let data = decode_realized_file(store.as_ref(), blob_store.as_deref(), &row).await?;
        let encoded = encode_file_data(&data)?;
        let now_ms = clock();
        let snapshot = NewSnapshot {
            id: Uuid::new_v4(),
            file_id,
            revn: row.revn,
            version: row.version,
            label: label.unwrap_or_else(|| snapshot_label(now_ms)),
            features: row.features.clone(),
            migrations: row.migrations.clone(),
            profile_id: Some(profile_id),
            created_at_ms: now_ms,
            data: encoded,
            created_by: "user".to_owned(),
            deleted_at_ms: None,
        };
        store.create_snapshot(snapshot.clone()).await?;
        let features: BTreeSet<String> = snapshot.features.iter().cloned().collect();
        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(snapshot.id)),
            (Value::kw("revn"), Value::Integer(snapshot.revn)),
            (
                Value::kw("version"),
                snapshot
                    .version
                    .map_or(Value::Nil, |version| Value::Integer(i64::from(version))),
            ),
            (Value::kw("file-id"), Value::Uuid(snapshot.file_id)),
            (
                Value::kw("features"),
                Value::Set(features.into_iter().map(Value::str).collect()),
            ),
            (
                Value::kw("migrations"),
                Value::Set(
                    snapshot
                        .migrations
                        .iter()
                        .cloned()
                        .map(Value::str)
                        .collect(),
                ),
            ),
            (Value::kw("label"), Value::str(snapshot.label.clone())),
            (
                Value::kw("created-at"),
                Value::Instant(snapshot.created_at_ms),
            ),
            (
                Value::kw("modified-at"),
                Value::Instant(snapshot.created_at_ms),
            ),
            (Value::kw("created-by"), Value::str("user")),
        ])))
    })
}

fn quota_reached(target: &str, quote: i64, count: i64) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("restriction")),
        (Value::kw("code"), Value::kw("max-quote-reached")),
        (Value::kw("target"), Value::str(target)),
        (Value::kw("quote"), Value::Integer(quote)),
        (Value::kw("count"), Value::Integer(count)),
    ]))
}

fn restore_file_snapshot(
    store: Arc<dyn SnapshotStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    notifier: Arc<dyn Notifier>,
    clock: Clock,
    deletion_delay_ms: i64,
    subscriptions: bool,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let snapshot_id = required_uuid(&ctx, "id")?;
        check_edition(store.as_ref(), profile_id, file_id).await?;
        let Some(row) = store.file_bundle(file_id).await? else {
            return Err(not_found());
        };
        let now_ms = clock();
        let delay_ms =
            snapshot_delay(store.as_ref(), file_id, deletion_delay_ms, subscriptions).await?;

        // The backup commits before the restore transaction, so a failed
        // restore still leaves the current state recoverable.
        let current = decode_realized_file(store.as_ref(), blob_store.as_deref(), &row).await?;
        store
            .create_snapshot(NewSnapshot {
                id: Uuid::new_v4(),
                file_id,
                revn: row.revn,
                version: row.version,
                label: snapshot_label(now_ms),
                features: row.features.clone(),
                migrations: row.migrations.clone(),
                profile_id: Some(profile_id),
                created_at_ms: now_ms,
                data: encode_file_data(&current)?,
                created_by: "system".to_owned(),
                deleted_at_ms: Some(now_ms.saturating_add(delay_ms)),
            })
            .await?;

        let Some(snapshot) = store.snapshot_bundle(file_id, snapshot_id, now_ms).await? else {
            return Err(cause(
                "not-found",
                "snapshot-not-found",
                Some("unable to find snapshot with the provided id"),
            ));
        };
        let data = decode_file_blob(
            snapshot.backend,
            snapshot.data.as_deref(),
            snapshot.storage_ref_id.as_deref(),
            blob_store.as_deref(),
        )
        .await?;
        let vern = i32::try_from(now_ms.rem_euclid(i64::from(i32::MAX))).unwrap_or(0);
        let vern = store
            .restore_snapshot(RestoreSnapshot {
                file_id,
                snapshot_id,
                expected_revn: row.revn,
                vern,
                version: snapshot.version,
                features: snapshot.features,
                migrations: snapshot.migrations,
                modified_at_ms: snapshot.modified_at_ms,
                now_ms,
                data: encode_file_data(&data)?,
            })
            .await?;
        notifier
            .publish(
                file_id,
                notify::message([
                    (Value::kw("type"), Value::kw("file-restored")),
                    (Value::kw("file-id"), Value::Uuid(file_id)),
                    (Value::kw("vern"), Value::Integer(i64::from(vern))),
                ]),
            )
            .await;
        Ok(CommandResult::ok(Value::Nil))
    })
}

fn encode_file_data(data: &Value) -> Result<Vec<u8>, Cause> {
    fdata::encode(data, &fdata::Limits::default()).map_err(|_| {
        cause(
            "internal",
            "file-data-encode-failed",
            Some("the file data could not be encoded"),
        )
    })
}

/// `fsnap/create!` default label: `snapshot-<ISO instant>` with `T`, `:` and
/// `.` replaced by `-`. Milliseconds only; a whole second omits the fraction.
fn snapshot_label(now_ms: i64) -> String {
    let seconds = now_ms.div_euclid(1000);
    let millis = now_ms.rem_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let rem = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let mut label = format!(
        "snapshot-{year:04}-{month:02}-{day:02}-{:02}-{:02}-{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    );
    if millis != 0 {
        use std::fmt::Write as _;
        let _ = write!(label, "-{millis:03}");
    }
    label
}

/// Days since 1970-01-01 to a proleptic Gregorian date.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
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

#[cfg(test)]
mod tests {
    use super::snapshot_label;

    #[test]
    fn snapshot_label_matches_the_clojure_fold() {
        assert_eq!(snapshot_label(0), "snapshot-1970-01-01-00-00-00");
        assert_eq!(
            snapshot_label(1_700_000_000_000),
            "snapshot-2023-11-14-22-13-20"
        );
    }

    #[test]
    fn snapshot_label_keeps_milliseconds_and_leap_days() {
        assert_eq!(
            snapshot_label(1_709_208_000_123),
            "snapshot-2024-02-29-12-00-00-123"
        );
    }
}
