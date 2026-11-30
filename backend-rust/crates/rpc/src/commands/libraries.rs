//! File library reads (M44): `get-file-libraries`,
//! `get-library-file-references`, `get-library-usage` and
//! `has-file-libraries`.
//!
//! Ports the four read commands of `app.rpc.commands.files`. Every command
//! needs a live file row and a read relation; the rows restate the SQL of
//! `app.binfile.common` and `app.rpc.commands.files`.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use super::files::{FileStore, LibraryRow};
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
}

/// Registers the M44 library reads.
pub struct LibraryCommands {
    pub store: Arc<dyn LibraryStore>,
    clock: Clock,
}

impl LibraryCommands {
    #[must_use]
    pub fn new(store: Arc<dyn LibraryStore>) -> Self {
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
