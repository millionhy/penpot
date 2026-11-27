//! File metadata writes, the public file probe and the team trash (M22/M23).
//!
//! Ports `rename-file`, `delete-file` and `move-files` from
//! `app.rpc.commands.files` / `app.rpc.commands.management`, plus
//! `get-file-info`, `get-team-deleted-files`, `restore-deleted-team-files`
//! and `permanently-delete-team-files`. The commands here touch only file,
//! project and task
//! metadata. Anything that decodes `file.data` (create-file, duplicate-file,
//! file summaries and unpublishing a shared file) stays on the Clojure side
//! until a Fressian reader exists.
//!
//! `move-files` is limited to one team for now. Clojure also checks team and
//! file feature compatibility for cross-team moves; those feature tables are
//! not ported yet, so a cross-team call fails instead of risking a file that
//! the destination cannot open.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::{CommandResult, SseEvent};

use super::projects::{ProjectStore, RoleFlags};
use super::{authentication_required, cause, not_found, params_validation};

/// `[:string {:min 1 :max 250}]` of the rename schema.
pub const FILE_NAME_MAX: usize = 250;

/// One of the requested files, before the move checks run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileProjectRow {
    pub id: Uuid,
    pub project_id: Uuid,
}

/// The projection `rename-file` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamedFile {
    pub id: Uuid,
    pub name: String,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
}

/// The row `get-file-info` exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileInfoRow {
    pub id: Uuid,
}

/// One `sql:team-deleted-files` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedFileRow {
    pub id: Uuid,
    pub revn: i64,
    pub vern: i32,
    pub project_id: Uuid,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub name: String,
    pub will_be_deleted_at_ms: Option<i64>,
    pub thumbnail_id: Option<Uuid>,
    pub row_num: i64,
    pub team_id: Uuid,
}

/// File permission reads plus metadata writes and the team trash.
#[async_trait]
pub trait FileStore: Send + Sync {
    /// The folded `file_profile_rel` / `team_profile_rel` /
    /// `project_profile_rel` row; `None` when the profile has no relation.
    async fn file_permissions(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause>;

    /// The live rows for the requested ids. Missing ids are absent.
    async fn file_projects(&self, ids: &[Uuid]) -> Result<Vec<FileProjectRow>, Cause>;

    /// Rename one live row, returning the fields `rename-file` projects.
    async fn rename_file(
        &self,
        file_id: Uuid,
        name: &str,
        now_ms: i64,
    ) -> Result<Option<RenamedFile>, Cause>;

    /// Soft delete the file, drop its library links and enqueue
    /// `delete-object` in one transaction. `false` means the row vanished.
    async fn delete_file(
        &self,
        file_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<bool, Cause>;

    /// Repoint the files and touch every affected project in one transaction.
    async fn move_files(
        &self,
        file_ids: &[Uuid],
        project_id: Uuid,
        source_projects: &[Uuid],
        now_ms: i64,
    ) -> Result<(), Cause>;

    /// `None` for a missing or logically deleted file.
    async fn file_info(&self, file_id: Uuid) -> Result<Option<FileInfoRow>, Cause>;

    /// Soft-deleted files in a team, including files under a soft-deleted
    /// project. Rows follow `sql:team-deleted-files`.
    async fn team_deleted_files(
        &self,
        team_id: Uuid,
        now_ms: i64,
    ) -> Result<Vec<DeletedFileRow>, Cause>;

    /// Mark every requested file in a live team for immediate deletion,
    /// enqueue `delete-object` for each and return the ids that matched.
    async fn permanently_delete_team_files(
        &self,
        team_id: Uuid,
        ids: &[Uuid],
        request_at_ms: i64,
        queue: &str,
    ) -> Result<Vec<Uuid>, Cause>;

    /// Clear the file, child-resource and project deletion marks in one
    /// transaction. Return the files that matched the live team.
    async fn restore_deleted_team_files(
        &self,
        team_id: Uuid,
        ids: &[Uuid],
    ) -> Result<Vec<Uuid>, Cause>;
}

/// Registers the M22 file commands.
pub struct FileCommands {
    pub store: Arc<dyn FileStore>,
    pub projects: Arc<dyn ProjectStore>,
    /// Task queue of `delete-object`, already carrying the tenant prefix.
    pub queue: String,
    /// `deletion-delay` in milliseconds.
    pub deletion_delay_ms: i64,
    clock: Clock,
}

impl FileCommands {
    #[must_use]
    pub fn new(
        store: Arc<dyn FileStore>,
        projects: Arc<dyn ProjectStore>,
        tenant: &str,
        deletion_delay: Duration,
    ) -> Self {
        Self {
            store,
            projects,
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

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("rename-file", move |ctx| {
                rename_file(Arc::clone(&store), Arc::clone(&clock), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("name", ParamKind::Str),
                ParamSpec::required("id", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        let queue = self.queue.clone();
        let deletion_delay_ms = self.deletion_delay_ms;
        registry.register(
            Command::new("delete-file", move |ctx| {
                delete_file(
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
        let projects = Arc::clone(&self.projects);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("move-files", move |ctx| {
                move_files(
                    Arc::clone(&store),
                    Arc::clone(&projects),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("ids", ParamKind::Set(Box::new(ParamKind::Uuid))),
                ParamSpec::required("project-id", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-file-info", move |ctx| {
                get_file_info(Arc::clone(&store), ctx)
            })
            .public()
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let projects = Arc::clone(&self.projects);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("get-team-deleted-files", move |ctx| {
                get_team_deleted_files(
                    Arc::clone(&store),
                    Arc::clone(&projects),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([ParamSpec::required(
                "team-id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let projects = Arc::clone(&self.projects);
        let clock = Arc::clone(&self.clock);
        let queue = self.queue.clone();
        registry.register(
            Command::new("permanently-delete-team-files", move |ctx| {
                permanently_delete_team_files(
                    Arc::clone(&store),
                    Arc::clone(&projects),
                    Arc::clone(&clock),
                    queue.clone(),
                    ctx,
                )
            })
            .params(trash_params()),
        );

        let store = Arc::clone(&self.store);
        let projects = Arc::clone(&self.projects);
        registry.register(
            Command::new("restore-deleted-team-files", move |ctx| {
                restore_deleted_team_files(Arc::clone(&store), Arc::clone(&projects), ctx)
            })
            .params(trash_params()),
        );
    }
}

fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

fn rename_file(store: Arc<dyn FileStore>, clock: Clock, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "id")?;
        let name = file_name(&ctx)?;
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let Some(row) = store.rename_file(file_id, &name, clock()).await? else {
            return Err(not_found());
        };
        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(row.id)),
            (Value::kw("name"), Value::str(row.name)),
            (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
            (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
        ])))
    })
}

fn delete_file(
    store: Arc<dyn FileStore>,
    clock: Clock,
    queue: String,
    deletion_delay_ms: i64,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "id")?;
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let now_ms = clock();
        let deleted_at_ms = now_ms.saturating_add(deletion_delay_ms);
        if !store
            .delete_file(file_id, deleted_at_ms, now_ms, &queue)
            .await?
        {
            return Err(not_found());
        }
        Ok(CommandResult::empty())
    })
}

fn move_files(
    store: Arc<dyn FileStore>,
    projects: Arc<dyn ProjectStore>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_ids = uuid_set(&ctx, "ids")?;
        let project_id = required_uuid(&ctx, "project-id")?;
        let rows = store.file_projects(&file_ids).await?;
        if rows.len() != file_ids.len() {
            return Err(not_found());
        }
        if rows.iter().any(|row| row.project_id == project_id) {
            return Err(cant_move_to_same_project());
        }

        let destination_team = projects
            .project_team(project_id)
            .await?
            .ok_or_else(not_found)?;
        match projects.project_permissions(profile_id, project_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }

        let source_projects: BTreeSet<Uuid> = rows.iter().map(|row| row.project_id).collect();
        for source_project in &source_projects {
            match projects
                .project_permissions(profile_id, *source_project)
                .await?
            {
                Some(flags) if flags.edits() => {}
                Some(_) | None => return Err(not_found()),
            }
            let source_team = projects
                .project_team(*source_project)
                .await?
                .ok_or_else(not_found)?;
            if source_team != destination_team {
                return Err(cross_team_move_unsupported());
            }
        }

        store
            .move_files(
                &file_ids,
                project_id,
                &source_projects.into_iter().collect::<Vec<_>>(),
                clock(),
            )
            .await?;
        Ok(CommandResult::empty())
    })
}

fn get_file_info(store: Arc<dyn FileStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let file_id = required_uuid(&ctx, "id")?;
        let Some(row) = store.file_info(file_id).await? else {
            return Err(not_found());
        };
        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(row.id)),
            (Value::kw("deleted-at"), Value::Nil),
        ])))
    })
}

fn get_team_deleted_files(
    store: Arc<dyn FileStore>,
    projects: Arc<dyn ProjectStore>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        if projects
            .team_permissions(profile_id, team_id)
            .await?
            .is_none()
        {
            return Err(not_found());
        }
        let rows = store.team_deleted_files(team_id, clock()).await?;
        Ok(CommandResult::ok(Value::vector(
            rows.iter().map(deleted_file_map),
        )))
    })
}

fn permanently_delete_team_files(
    store: Arc<dyn FileStore>,
    projects: Arc<dyn ProjectStore>,
    clock: Clock,
    queue: String,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let ids = uuid_set(&ctx, "ids")?;
        match projects.team_permissions(profile_id, team_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let request_at_ms = clock();
        let deleted = store
            .permanently_delete_team_files(team_id, &ids, request_at_ms, &queue)
            .await?;
        Ok(trash_stream(&deleted, deleted.len()))
    })
}

fn restore_deleted_team_files(
    store: Arc<dyn FileStore>,
    projects: Arc<dyn ProjectStore>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let ids = uuid_set(&ctx, "ids")?;
        match projects.team_permissions(profile_id, team_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let restored = store.restore_deleted_team_files(team_id, &ids).await?;
        Ok(trash_stream(&restored, ids.len()))
    })
}

fn required_uuid(ctx: &CommandContext, name: &str) -> Result<Uuid, Cause> {
    ctx.param(name)
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)
}

/// `[:set {:min 1} ::sm/uuid]`. The thin schema validator does not carry the
/// size bound, so the handler checks it after coercion.
fn uuid_set(ctx: &CommandContext, name: &str) -> Result<Vec<Uuid>, Cause> {
    let Some(value) = ctx.param(name) else {
        return Err(params_validation());
    };
    let items: Vec<&Value> = match value {
        Value::Set(items) => items.iter().collect(),
        Value::List(items) | Value::Array(items) => items.iter().collect(),
        _ => return Err(params_validation()),
    };
    if items.is_empty() {
        return Err(params_validation());
    }
    let mut ids = Vec::with_capacity(items.len());
    for item in items {
        ids.push(item.as_uuid().ok_or_else(params_validation)?);
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

fn trash_params() -> ParamSchema {
    ParamSchema::new([
        ParamSpec::required("team-id", ParamKind::Uuid),
        ParamSpec::required("ids", ParamKind::Set(Box::new(ParamKind::Uuid))),
    ])
}

/// `[:string {:min 1 :max 250}]`. `rename-file` does not trim; the dashboard
/// sends an already trimmed value.
fn file_name(ctx: &CommandContext) -> Result<String, Cause> {
    let Some(raw) = ctx.param("name").and_then(Value::as_str) else {
        return Err(params_validation());
    };
    let length = raw.encode_utf16().count();
    if !(1..=FILE_NAME_MAX).contains(&length) {
        return Err(params_validation());
    }
    Ok(raw.to_owned())
}

fn deleted_file_map(row: &DeletedFileRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("revn"), Value::Integer(row.revn)),
        (Value::kw("vern"), Value::Integer(i64::from(row.vern))),
        (Value::kw("project-id"), Value::Uuid(row.project_id)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
        (Value::kw("name"), Value::str(row.name.clone())),
        (
            Value::kw("will-be-deleted-at"),
            row.will_be_deleted_at_ms.map_or(Value::Nil, Value::Instant),
        ),
        (
            Value::kw("thumbnail-id"),
            row.thumbnail_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("row-num"), Value::Integer(row.row_num)),
        (Value::kw("team-id"), Value::Uuid(row.team_id)),
    ])
}

/// The `progress` frames followed by the `end` frame used by both bulk trash
/// commands. Progress counts the rows the store handled, not holes in the
/// request.
fn trash_stream(file_ids: &[Uuid], total: usize) -> CommandResult {
    let mut events = Vec::with_capacity(file_ids.len() + 1);
    for (index, file_id) in file_ids.iter().enumerate() {
        events.push(SseEvent::new(
            "progress",
            Value::map([
                (Value::kw("file-id"), Value::Uuid(*file_id)),
                (
                    Value::kw("index"),
                    Value::Integer(i64::try_from(index + 1).unwrap_or(i64::MAX)),
                ),
                (
                    Value::kw("total"),
                    Value::Integer(i64::try_from(total).unwrap_or(i64::MAX)),
                ),
            ]),
        ));
    }
    events.push(SseEvent::new(
        "end",
        Value::Set(file_ids.iter().copied().map(Value::Uuid).collect()),
    ));
    CommandResult::sse(events)
}

/// `validation/cant-move-to-same-project`.
#[must_use]
pub fn cant_move_to_same_project() -> Cause {
    cause(
        "validation",
        "cant-move-to-same-project",
        Some("Unable to move a file to the same project"),
    )
}

/// Temporary limit until the team/file feature compatibility tables are
/// ported. Rejecting is safer than moving a file into a team that cannot
/// open it.
#[must_use]
pub fn cross_team_move_unsupported() -> Cause {
    cause(
        "restriction",
        "cross-team-move-unsupported",
        Some("cross-team file moves need feature compatibility checks"),
    )
}
