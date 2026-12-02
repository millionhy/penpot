//! File library reads (M44): `get-file-libraries`,
//! `get-library-file-references`, `get-library-usage` and
//! `has-file-libraries`.
//!
//! Ports the four read commands of `app.rpc.commands.files`. Every command
//! needs a live file row and a read relation; the rows restate the SQL of
//! `app.binfile.common` and `app.rpc.commands.files`. M48 added the
//! `set-file-shared` write path, M49 the `get-team-shared-files` read.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use errors::Cause;
use transit::{Map, Value};
use uuid::Uuid;

use super::files::{
    corrupt_file_data, read_file_data_for_analytics, FileBlobStore, FileBundleRow, FileStore,
    LibraryRow,
};
use super::projects::ProjectStore;
use super::summary;
use super::{authentication_required, cause, not_found, params_validation};
use crate::auth::Clock;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

/// One `sql:library-using-files` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryReferenceRow {
    pub id: Uuid,
    pub name: String,
}

/// One `sql:team-shared-files` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamSharedFileRow {
    pub id: Uuid,
    pub library_file_ids: Vec<Uuid>,
}

/// Cache of `get-team-shared-files` library summaries. The reference keeps
/// them in Redis for 30 days when the `redis-cache` flag is on.
#[async_trait]
pub trait SummaryCache: Send + Sync {
    async fn get(&self, key: &str) -> Result<Option<String>, String>;
    async fn set(&self, key: &str, value: &str, ttl_secs: u64) -> Result<(), String>;
}

/// `file-summary-cache-key`: tenant-scoped so deployments can share Redis.
#[must_use]
pub fn file_summary_cache_key(tenant: &str, file_id: Uuid) -> String {
    format!("penpot.library-summary.{tenant}.{file_id}")
}

/// `file-summary-cache-key-ttl`.
pub const SUMMARY_CACHE_TTL_SECS: u64 = 30 * 24 * 60 * 60;

/// The library reads of `app.rpc.commands.files`.
#[async_trait]
pub trait LibraryStore: FileStore {
    /// Every library the file links, direct or indirect.
    async fn file_libraries(&self, file_id: Uuid) -> Result<Vec<LibraryRow>, Cause>;

    /// The files that use this file as a library.
    async fn library_file_references(
        &self,
        file_id: Uuid,
    ) -> Result<Vec<LibraryReferenceRow>, Cause>;

    /// How many live files use this file as a library.
    async fn library_usage(&self, file_id: Uuid) -> Result<i64, Cause>;

    /// Whether the file links any live library.
    async fn has_file_libraries(&self, file_id: Uuid) -> Result<bool, Cause>;

    /// `bfc/get-libraries`: every library reachable from `ids`.
    async fn library_dependencies(&self, ids: &[Uuid]) -> Result<Vec<Uuid>, Cause>;

    /// Team of one live file.
    async fn file_team(&self, file_id: Uuid) -> Result<Option<Uuid>, Cause>;

    /// Insert the relation and upsert its sync row in one transaction.
    async fn link_file_to_library(
        &self,
        file_id: Uuid,
        library_id: Uuid,
        now_ms: i64,
    ) -> Result<(), Cause>;

    async fn unlink_file_from_library(&self, file_id: Uuid, library_id: Uuid) -> Result<(), Cause>;

    /// `bfc/upsert-file-library-sync!`.
    async fn upsert_file_library_sync(
        &self,
        file_id: Uuid,
        library_id: Uuid,
        synced_at_ms: i64,
    ) -> Result<(), Cause>;

    /// `sql:team-shared-files`: the published files of one team, ordered by
    /// `modified_at` descending, with the libraries each one links.
    async fn team_shared_files(&self, team_id: Uuid) -> Result<Vec<TeamSharedFileRow>, Cause>;

    /// `ignore-sync`: stamp `ignore_sync_until` and `modified_at`, then return
    /// the fresh row bundle. `None` when the live file vanished.
    async fn ignore_file_library_sync(
        &self,
        file_id: Uuid,
        until_ms: i64,
        now_ms: i64,
    ) -> Result<Option<FileBundleRow>, Cause>;
}

/// Registers the M44 library reads.
pub struct LibraryCommands {
    pub store: Arc<dyn LibraryStore>,
    permissions: Arc<dyn ProjectStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    summary_cache: Option<Arc<dyn SummaryCache>>,
    tenant: String,
    clock: Clock,
}

impl LibraryCommands {
    #[must_use]
    pub fn new(store: Arc<dyn LibraryStore>, permissions: Arc<dyn ProjectStore>) -> Self {
        Self {
            store,
            permissions,
            blob_store: None,
            summary_cache: None,
            tenant: "default".to_owned(),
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

    /// Needed by `get-team-shared-files` when a file's blob lives in the
    /// object store.
    #[must_use]
    pub fn with_blob_store(mut self, blob_store: Arc<dyn FileBlobStore>) -> Self {
        self.blob_store = Some(blob_store);
        self
    }

    /// Enables the 30 day summary cache. `redis-cache` wiring lives in the
    /// server crate; without it every request recomputes from the blob.
    #[must_use]
    pub fn with_summary_cache(mut self, cache: Arc<dyn SummaryCache>, tenant: &str) -> Self {
        self.summary_cache = Some(cache);
        tenant.clone_into(&mut self.tenant);
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-file-libraries", move |ctx| {
                get_file_libraries(Arc::clone(&store), ctx)
            })
            .params(file_params()),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-library-file-references", move |ctx| {
                get_library_file_references(Arc::clone(&store), ctx)
            })
            .params(file_params()),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-library-usage", move |ctx| {
                get_library_usage(Arc::clone(&store), ctx)
            })
            .params(file_params()),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("has-file-libraries", move |ctx| {
                has_file_libraries(Arc::clone(&store), ctx)
            })
            .params(file_params()),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("link-file-to-library", move |ctx| {
                link_file_to_library(Arc::clone(&store), Arc::clone(&clock), ctx)
            })
            .params(link_params()),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("unlink-file-from-library", move |ctx| {
                unlink_file_from_library(Arc::clone(&store), ctx)
            })
            .params(link_params()),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("update-file-library-sync-status", move |ctx| {
                update_file_library_sync_status(Arc::clone(&store), Arc::clone(&clock), ctx)
            })
            .params(link_params()),
        );

        let store = Arc::clone(&self.store);
        let permissions = Arc::clone(&self.permissions);
        let blob_store = self.blob_store.clone();
        let summary_cache = self.summary_cache.clone();
        let tenant = self.tenant.clone();
        registry.register(
            Command::new("get-team-shared-files", move |ctx| {
                get_team_shared_files(
                    Arc::clone(&store),
                    Arc::clone(&permissions),
                    blob_store.clone(),
                    summary_cache.clone(),
                    tenant.clone(),
                    ctx,
                )
            })
            .params(ParamSchema::new([ParamSpec::required(
                "team-id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("ignore-file-library-sync-status", move |ctx| {
                ignore_file_library_sync_status(Arc::clone(&store), Arc::clone(&clock), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("date", ParamKind::Instant),
            ])),
        );
    }
}

fn file_params() -> ParamSchema {
    ParamSchema::new([ParamSpec::required("file-id", ParamKind::Uuid)])
}

fn link_params() -> ParamSchema {
    ParamSchema::new([
        ParamSpec::required("file-id", ParamKind::Uuid),
        ParamSpec::required("library-id", ParamKind::Uuid),
    ])
}

fn get_file_libraries(store: Arc<dyn LibraryStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let file_id = require_read(store.as_ref(), &ctx).await?;
        let rows = store.file_libraries(file_id).await?;
        Ok(CommandResult::ok(Value::vector(
            rows.iter().map(library_map),
        )))
    })
}

fn get_library_file_references(store: Arc<dyn LibraryStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let file_id = require_read(store.as_ref(), &ctx).await?;
        let rows = store.library_file_references(file_id).await?;
        Ok(CommandResult::ok(Value::vector(rows.iter().map(|row| {
            Value::map([
                (Value::kw("id"), Value::Uuid(row.id)),
                (Value::kw("name"), Value::str(row.name.clone())),
            ])
        }))))
    })
}

fn get_library_usage(store: Arc<dyn LibraryStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let file_id = require_read(store.as_ref(), &ctx).await?;
        let used = store.library_usage(file_id).await?;
        Ok(CommandResult::ok(Value::map([(
            Value::kw("used-in"),
            Value::Integer(used),
        )])))
    })
}

fn has_file_libraries(store: Arc<dyn LibraryStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let file_id = require_read(store.as_ref(), &ctx).await?;
        let has = store.has_file_libraries(file_id).await?;
        Ok(CommandResult::ok(Value::Bool(has)))
    })
}

/// `bfc/check-file-exists` followed by `check-read-permissions!`.
async fn require_read(store: &dyn LibraryStore, ctx: &CommandContext) -> Result<Uuid, Cause> {
    let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
    let file_id = ctx
        .param("file-id")
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)?;
    if store.file_info(file_id).await?.is_none() {
        return Err(not_found());
    }
    if store.file_permissions(profile_id, file_id).await?.is_none() {
        return Err(not_found());
    }
    Ok(file_id)
}

/// `check-edition-permissions!`: a missing relation and a read-only relation
/// answer the same 404.
async fn require_edition(
    store: &dyn LibraryStore,
    profile_id: Uuid,
    file_id: Uuid,
) -> Result<(), Cause> {
    match store.file_permissions(profile_id, file_id).await? {
        Some(flags) if flags.edits() => Ok(()),
        Some(_) | None => Err(not_found()),
    }
}

/// `check-library-team-ownership!`.
async fn require_same_team(
    store: &dyn LibraryStore,
    file_id: Uuid,
    library_id: Uuid,
) -> Result<(), Cause> {
    let file_team = store.file_team(file_id).await?;
    let library_team = store.file_team(library_id).await?;
    match (file_team, library_team) {
        (Some(file_team), Some(library_team)) if file_team == library_team => Ok(()),
        _ => Err(not_found()),
    }
}

/// Shared edition, team and circularity checks of the three relation writes.
async fn check_link(
    store: &dyn LibraryStore,
    profile_id: Uuid,
    file_id: Uuid,
    library_id: Uuid,
) -> Result<(), Cause> {
    require_edition(store, profile_id, file_id).await?;
    require_edition(store, profile_id, library_id).await?;
    require_same_team(store, file_id, library_id).await
}

fn link_file_to_library(
    store: Arc<dyn LibraryStore>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let (file_id, library_id) = link_ids(&ctx)?;
        if file_id == library_id {
            return Err(cause(
                "validation",
                "invalid-library",
                Some("A file cannot be linked to itself"),
            ));
        }
        check_link(store.as_ref(), profile_id, file_id, library_id).await?;
        let dependencies = store.library_dependencies(&[library_id]).await?;
        if dependencies.contains(&file_id) {
            return Err(cause(
                "validation",
                "circular-library-reference",
                Some("linking this library would create a circular dependency"),
            ));
        }
        store
            .link_file_to_library(file_id, library_id, clock())
            .await?;
        let dependencies = store.library_dependencies(&[library_id]).await?;
        Ok(CommandResult::ok(Value::Set(
            dependencies.into_iter().map(Value::Uuid).collect(),
        )))
    })
}

fn unlink_file_from_library(store: Arc<dyn LibraryStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let (file_id, library_id) = link_ids(&ctx)?;
        check_link(store.as_ref(), profile_id, file_id, library_id).await?;
        store.unlink_file_from_library(file_id, library_id).await?;
        Ok(CommandResult::empty())
    })
}

fn update_file_library_sync_status(
    store: Arc<dyn LibraryStore>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let (file_id, library_id) = link_ids(&ctx)?;
        check_link(store.as_ref(), profile_id, file_id, library_id).await?;
        store
            .upsert_file_library_sync(file_id, library_id, clock())
            .await?;
        Ok(CommandResult::empty())
    })
}

fn get_team_shared_files(
    store: Arc<dyn LibraryStore>,
    permissions: Arc<dyn ProjectStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    summary_cache: Option<Arc<dyn SummaryCache>>,
    tenant: String,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = ctx
            .param("team-id")
            .and_then(Value::as_uuid)
            .ok_or_else(params_validation)?;
        // `teams/check-read-permissions!`: any live membership grants read.
        if permissions
            .team_permissions(profile_id, team_id)
            .await?
            .is_none()
        {
            return Err(not_found());
        }
        let rows = store.team_shared_files(team_id).await?;
        let mut files = Vec::with_capacity(rows.len());
        for row in rows {
            let Some(bundle) = store.file_bundle(row.id).await? else {
                continue;
            };
            let summary = cached_library_summary(
                store.as_ref(),
                blob_store.as_deref(),
                summary_cache.as_deref(),
                &tenant,
                row.id,
                &bundle,
            )
            .await?;
            files.push(shared_file_map(&bundle, summary, &row.library_file_ids));
        }
        Ok(CommandResult::ok(Value::Set(files.into_iter().collect())))
    })
}

/// `get-file-with-summary`: prefer the cached summary, otherwise decode the
/// blob, compute it and write it back. Cache failures fall through to the
/// database path.
async fn cached_library_summary(
    store: &dyn LibraryStore,
    blob_store: Option<&dyn FileBlobStore>,
    cache: Option<&dyn SummaryCache>,
    tenant: &str,
    file_id: Uuid,
    bundle: &FileBundleRow,
) -> Result<Map, Cause> {
    let key = file_summary_cache_key(tenant, file_id);
    if let Some(cache) = cache {
        match cache.get(&key).await {
            Ok(Some(raw)) => match transit::decode(&raw) {
                Ok(Value::Map(map) | Value::OrderedMap(map)) => return Ok(map),
                Ok(other) => {
                    tracing::warn!(?other, "library summary cache holds a non-map value");
                }
                Err(error) => {
                    tracing::warn!(?error, "library summary cache holds invalid transit");
                }
            },
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, "library summary cache read failed");
            }
        }
    }

    // `get-team-shared-files` reuses `get-file-with-summary`, whose uncached
    // branch reads through `bfc/get-file` and therefore migrates.
    let data = read_file_data_for_analytics(store, blob_store, bundle, file_id).await?;
    let summary = summary::calc_library_summary(&data).ok_or_else(corrupt_file_data)?;
    if let Some(cache) = cache {
        let encoded = transit::encode(&Value::Map(summary.clone()));
        if let Err(error) = cache.set(&key, &encoded, SUMMARY_CACHE_TTL_SECS).await {
            tracing::warn!(%error, "library summary cache write failed");
        }
    }
    Ok(summary)
}

fn ignore_file_library_sync_status(
    store: Arc<dyn LibraryStore>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = ctx
            .param("file-id")
            .and_then(Value::as_uuid)
            .ok_or_else(params_validation)?;
        let until_ms = match ctx.param("date") {
            Some(Value::Instant(milliseconds)) => *milliseconds,
            _ => return Err(params_validation()),
        };
        require_edition(store.as_ref(), profile_id, file_id).await?;
        let Some(row) = store
            .ignore_file_library_sync(file_id, until_ms, clock())
            .await?
        else {
            return Err(not_found());
        };
        Ok(CommandResult::ok(Value::Map(
            file_row_entries(&row).into_iter().collect(),
        )))
    })
}

/// `get-file-with-summary` row: the file columns without data, plus the
/// library summary and inbound library ids.
fn shared_file_map(row: &FileBundleRow, summary: Map, library_file_ids: &[Uuid]) -> Value {
    let mut entries = file_row_entries(row);
    entries.push((Value::kw("library-summary"), Value::Map(summary)));
    entries.push((
        Value::kw("library-file-ids"),
        Value::Set(library_file_ids.iter().copied().map(Value::Uuid).collect()),
    ));
    Value::Map(entries.into_iter().collect())
}

/// The `file` columns `ignore-sync` returns, without the legacy blob.
/// `clean-file-features` drops the frontend-only and backend-only entries.
fn file_row_entries(row: &FileBundleRow) -> Vec<(Value, Value)> {
    let features: BTreeSet<String> = row
        .features
        .iter()
        .filter(|feature| {
            !config::FRONTEND_ONLY_FEATURES.contains(&feature.as_str())
                && !config::BACKEND_ONLY_FEATURES.contains(&feature.as_str())
        })
        .cloned()
        .collect();
    vec![
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("project-id"), Value::Uuid(row.project_id)),
        (Value::kw("team-id"), Value::Uuid(row.team_id)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
        (Value::kw("deleted-at"), Value::Nil),
        (Value::kw("name"), Value::str(row.name.clone())),
        (Value::kw("is-shared"), Value::Bool(row.is_shared)),
        (
            Value::kw("has-media-trimmed"),
            Value::Bool(row.has_media_trimmed),
        ),
        (Value::kw("revn"), Value::Integer(row.revn)),
        (Value::kw("vern"), Value::Integer(i64::from(row.vern))),
        (
            Value::kw("version"),
            row.version
                .map_or(Value::Nil, |version| Value::Integer(i64::from(version))),
        ),
        (
            Value::kw("ignore-sync-until"),
            row.ignore_sync_until_ms.map_or(Value::Nil, Value::Instant),
        ),
        (
            Value::kw("comment-thread-seqn"),
            Value::Integer(row.comment_thread_seqn),
        ),
        (
            Value::kw("features"),
            Value::Set(features.into_iter().map(Value::str).collect()),
        ),
    ]
}

fn link_ids(ctx: &CommandContext) -> Result<(Uuid, Uuid), Cause> {
    let file_id = ctx
        .param("file-id")
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)?;
    let library_id = ctx
        .param("library-id")
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)?;
    Ok((file_id, library_id))
}

fn system_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// `decode-row-features` of `app.binfile.common/get-file-libraries`.
fn library_map(row: &LibraryRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (
            Value::kw("features"),
            Value::Set(row.features.iter().cloned().map(Value::str).collect()),
        ),
        (Value::kw("project-id"), Value::Uuid(row.project_id)),
        (Value::kw("team-id"), Value::Uuid(row.team_id)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
        (
            Value::kw("deleted-at"),
            row.deleted_at_ms.map_or(Value::Nil, Value::Instant),
        ),
        (Value::kw("name"), Value::str(row.name.clone())),
        (Value::kw("revn"), Value::Integer(row.revn)),
        (Value::kw("vern"), Value::Integer(i64::from(row.vern))),
        (Value::kw("is-shared"), Value::Bool(row.is_shared)),
        (
            Value::kw("version"),
            row.version
                .map_or(Value::Nil, |version| Value::Integer(i64::from(version))),
        ),
        (
            Value::kw("synced-at"),
            row.synced_at_ms.map_or(Value::Nil, Value::Instant),
        ),
        (Value::kw("is-indirect"), Value::Bool(row.is_indirect)),
    ])
}
