//! File library reads (M44): `get-file-libraries`,
//! `get-library-file-references`, `get-library-usage` and
//! `has-file-libraries`.
//!
//! Ports the four read commands of `app.rpc.commands.files`. Every command
//! needs a live file row and a read relation; the rows restate the SQL of
//! `app.binfile.common` and `app.rpc.commands.files`.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use super::files::{FileStore, LibraryRow};
use super::{authentication_required, not_found, params_validation};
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
}

/// Registers the M44 library reads.
pub struct LibraryCommands {
    pub store: Arc<dyn LibraryStore>,
}

impl LibraryCommands {
    #[must_use]
    pub fn new(store: Arc<dyn LibraryStore>) -> Self {
        Self { store }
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
    }
}

fn file_params() -> ParamSchema {
    ParamSchema::new([ParamSpec::required("file-id", ParamKind::Uuid)])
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
