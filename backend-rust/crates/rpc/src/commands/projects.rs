//! Project mutations and the per-project file list (M21).
//!
//! Ports `create-project`, `update-project-pin`, `rename-project`,
//! `delete-project` from `app.rpc.commands.projects` and `get-project-files`
//! from `app.rpc.commands.files`. The permission model is the one in those
//! namespaces: a call succeeds when the profile is a team member of the
//! project's team with the needed flag, or when `project_profile_rel` grants
//! it directly. A denied call answers `not-found/object-not-found`, never 403.
//!
//! Not ported: the organization-owner (Nitrate) fallback, the
//! `delete-object` webhook/audit events, and the subscription-based deletion
//! tiers. The `projects-per-team` quote runs when [`ProjectCommands`] is
//! given a checker. `delete-project` therefore uses the
//! configured `deletion-delay` (7 days by default), which is what
//! `app.features.logical-deletion/get-deletion-delay` falls back to when the
//! `subscriptions` flag is off.
//!
//! `get-all-projects` (`sql:all-projects`) is also here: the file menu asks
//! for the editable projects across every team before it offers move targets.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::commands::dashboard::{project_map, ProjectRow};
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::quotes::{QuoteChecker, QuoteRequest, QuoteTarget};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::files::{
    check_file_features, feature_error, prepare_file_copy, FileBlobStore, FileCopy, FileStore,
};
use super::{authentication_required, cause, not_found, params_validation};

/// `[:string {:min 1 :max 250}]` of the create/rename schemas.
pub const PROJECT_NAME_MAX: usize = 250;

/// The `is-owner` / `is-admin` / `can-edit` triple of one relation row, after
/// `get-permissions` in `app.rpc.commands.teams` and `.projects` folds them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RoleFlags {
    pub is_owner: bool,
    pub is_admin: bool,
    pub can_edit: bool,
}

impl RoleFlags {
    /// `:can-edit` after the fold: owner and admin imply edition.
    #[must_use]
    pub const fn edits(self) -> bool {
        self.is_owner || self.is_admin || self.can_edit
    }
}

/// One row of `sql:project-files` in `app.rpc.commands.files`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFileRow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub team_id: Uuid,
    pub name: String,
    pub revn: i64,
    pub vern: i32,
    pub is_shared: bool,
    pub thumbnail_id: Option<Uuid>,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
}

/// One `sql:all-projects` row: a project the profile may edit, with the team
/// fields the move-to menu groups by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllProjectRow {
    pub id: Uuid,
    pub name: String,
    pub team_id: Uuid,
    pub is_default: bool,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub deleted_at_ms: Option<i64>,
    pub team_name: String,
    pub is_default_team: bool,
}

/// The complete `project` row `get-project` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDetail {
    pub id: Uuid,
    pub team_id: Uuid,
    pub name: String,
    pub is_default: bool,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub deleted_at_ms: Option<i64>,
}

/// Everything `duplicate-project` inserts in one transaction. The store picks
/// the new project id and rewrites every `files[*].project_id` to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCopy {
    pub team_id: Uuid,
    pub name: String,
    pub is_default: bool,
    pub profile_id: Uuid,
    pub now_ms: i64,
    pub files: Vec<FileCopy>,
}

/// Team and project permission reads plus the four project mutations.
///
/// Every method that writes owns its transaction: the router's
/// `TransactionHook` is still the M3 placeholder, and the create/delete paths
/// must commit several rows together.
#[async_trait]
pub trait ProjectStore: Send + Sync {
    /// `None` when the profile is not a member of a live team.
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause>;

    /// `None` when neither the team relation nor the project relation exists.
    async fn project_permissions(
        &self,
        profile_id: Uuid,
        project_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause>;

    /// The live project's team, or `None` when the project is gone.
    async fn project_team(&self, project_id: Uuid) -> Result<Option<Uuid>, Cause>;

    /// `teams/get-team`'s owner-derived `:subscription` for the project's
    /// team, used by `ldel/get-deletion-delay`. The default keeps fakes
    /// simple: no plan information means the global `deletion-delay`.
    async fn team_subscription(
        &self,
        _project_id: Uuid,
    ) -> Result<Option<crate::logical_deletion::TeamSubscription>, Cause> {
        Ok(None)
    }

    /// The live project row, or `None` when the project is gone.
    async fn project_detail(&self, project_id: Uuid) -> Result<Option<ProjectDetail>, Cause>;

    async fn project_files(&self, project_id: Uuid) -> Result<Vec<ProjectFileRow>, Cause>;

    /// Every live project the profile may edit, ordered by team then name.
    async fn all_projects(&self, profile_id: Uuid) -> Result<Vec<AllProjectRow>, Cause>;

    /// Insert the project, its owner relation and the caller's pin row.
    async fn create_project(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
        name: &str,
        now_ms: i64,
    ) -> Result<ProjectRow, Cause>;

    /// `sql:update-project-pin`; `false` when `team_id` does not own the
    /// project (the Clojure code would write a stray relation row instead).
    async fn set_project_pin(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
        project_id: Uuid,
        is_pinned: bool,
    ) -> Result<bool, Cause>;

    /// Lock the row, then rename it. A soft-deleted project is not found.
    async fn rename_project(&self, project_id: Uuid, name: &str) -> Result<(), Cause>;

    /// Soft delete the project and enqueue `delete-object` in the same
    /// transaction.
    async fn delete_project(
        &self,
        project_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause>;

    /// `team.features` of a live team.
    async fn team_features(&self, team_id: Uuid) -> Result<Vec<String>, Cause>;

    /// `file.features` for every live file in the project.
    async fn project_file_features(&self, project_id: Uuid) -> Result<Vec<Vec<String>>, Cause>;

    /// Lock the project, repoint it to `team_id` and delete the library
    /// relations the new team breaks, all in one transaction.
    async fn move_project(&self, project_id: Uuid, team_id: Uuid) -> Result<(), Cause>;

    /// Insert the copied project, the caller's owner relation and every
    /// prepared file copy in one transaction.
    async fn duplicate_project(&self, copy: ProjectCopy) -> Result<ProjectRow, Cause>;
}

/// Registers the M21 commands behind the default authenticated policy.
pub struct ProjectCommands {
    pub store: Arc<dyn ProjectStore>,
    /// Task queue of `delete-object`, already carrying the tenant prefix.
    pub queue: String,
    /// `deletion-delay` in milliseconds.
    pub deletion_delay_ms: i64,
    /// File and blob stores used by `duplicate-project`; both are optional so
    /// the other project commands stay usable without them.
    file_store: Option<Arc<dyn FileStore>>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    /// Global enabled features, used by `move-project` compatibility checks.
    enabled_features: BTreeSet<String>,
    /// `quotes/check!` for `projects-per-team`; `None` keeps the old
    /// behaviour when the `quotes` flag is off.
    quotes: Option<Arc<QuoteChecker>>,
    /// Query the team owner's plan for `delete-project` when the
    /// `subscriptions` flag is on.
    subscriptions: bool,
    clock: Clock,
}

impl ProjectCommands {
    #[must_use]
    pub fn new(store: Arc<dyn ProjectStore>, tenant: &str, deletion_delay: Duration) -> Self {
        Self {
            store,
            queue: format!("{tenant}:default"),
            deletion_delay_ms: i64::try_from(deletion_delay.as_millis()).unwrap_or(i64::MAX),
            file_store: None,
            blob_store: None,
            enabled_features: BTreeSet::new(),
            quotes: None,
            subscriptions: false,
            clock: Arc::new(system_now_ms),
        }
    }

    /// Wire the `projects-per-team` quote check.
    #[must_use]
    pub fn with_quotes(mut self, quotes: Option<Arc<QuoteChecker>>) -> Self {
        self.quotes = quotes;
        self
    }

    /// Query the team owner's plan for `delete-project` when the
    /// `subscriptions` flag is on.
    #[must_use]
    pub fn with_subscriptions(mut self, subscriptions: bool) -> Self {
        self.subscriptions = subscriptions;
        self
    }

    /// Wire the stores `duplicate-project` needs to read and encode files.
    #[must_use]
    pub fn with_file_store(
        mut self,
        file_store: Arc<dyn FileStore>,
        blob_store: Option<Arc<dyn FileBlobStore>>,
    ) -> Self {
        self.file_store = Some(file_store);
        self.blob_store = blob_store;
        self
    }

    /// Set the global enabled features used by `move-project`.
    #[must_use]
    pub fn with_enabled_features(mut self, features: BTreeSet<String>) -> Self {
        self.enabled_features = features;
        self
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
        let quotes = self.quotes.clone();
        registry.register(
            Command::new("create-project", move |ctx| {
                create_project(Arc::clone(&store), Arc::clone(&clock), quotes.clone(), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("name", ParamKind::Str),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("update-project-pin", move |ctx| {
                update_project_pin(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("is-pinned", ParamKind::Bool),
                ParamSpec::required("id", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("rename-project", move |ctx| {
                rename_project(Arc::clone(&store), ctx)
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
        let subscriptions = self.subscriptions;
        registry.register(
            Command::new("delete-project", move |ctx| {
                delete_project(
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

        self.register_duplicate_project(registry);

        let store = Arc::clone(&self.store);
        let enabled_features = self.enabled_features.clone();
        registry.register(
            Command::new("move-project", move |ctx| {
                move_project(Arc::clone(&store), enabled_features.clone(), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("project-id", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-project-files", move |ctx| {
                get_project_files(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "project-id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-all-projects", move |ctx| {
                get_all_projects(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-project", move |ctx| {
                get_project(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );
    }

    /// `duplicate-project` needs the file and blob stores; the other project
    /// commands do not.
    fn register_duplicate_project(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let file_store = self.file_store.clone();
        let blob_store = self.blob_store.clone();
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("duplicate-project", move |ctx| {
                duplicate_project(
                    Arc::clone(&store),
                    file_store.clone(),
                    blob_store.clone(),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("project-id", ParamKind::Uuid),
                ParamSpec::optional("name", ParamKind::Str),
            ])),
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

fn create_project(
    store: Arc<dyn ProjectStore>,
    clock: Clock,
    quotes: Option<Arc<QuoteChecker>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let name = project_name(&ctx)?;
        match store.team_permissions(profile_id, team_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        if let Some(quotes) = quotes {
            quotes
                .check(
                    QuoteTarget::ProjectsPerTeam,
                    &QuoteRequest::new(profile_id).with_team(team_id),
                )
                .await?;
        }
        let row = store
            .create_project(profile_id, team_id, &name, clock())
            .await?;
        Ok(CommandResult::ok(project_map(&row)))
    })
}

fn update_project_pin(store: Arc<dyn ProjectStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let project_id = required_uuid(&ctx, "id")?;
        let Some(Value::Bool(is_pinned)) = ctx.param("is-pinned").cloned() else {
            return Err(params_validation());
        };
        if store
            .project_permissions(profile_id, project_id)
            .await?
            .is_none()
        {
            return Err(not_found());
        }
        if !store
            .set_project_pin(profile_id, team_id, project_id, is_pinned)
            .await?
        {
            return Err(not_found());
        }
        Ok(CommandResult::empty())
    })
}

fn rename_project(store: Arc<dyn ProjectStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let project_id = required_uuid(&ctx, "id")?;
        let name = project_name(&ctx)?;
        match store.project_permissions(profile_id, project_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let Some(project) = store.project_detail(project_id).await? else {
            return Err(not_found());
        };
        store.rename_project(project_id, &name).await?;
        Ok(CommandResult::empty().with_props(Value::map([
            (Value::kw("team-id"), Value::Uuid(project.team_id)),
            (Value::kw("prev-name"), Value::str(project.name)),
        ])))
    })
}

fn delete_project(
    store: Arc<dyn ProjectStore>,
    clock: Clock,
    queue: String,
    deletion_delay_ms: i64,
    subscriptions: bool,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let project_id = required_uuid(&ctx, "id")?;
        match store.project_permissions(profile_id, project_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let Some(project) = store.project_detail(project_id).await? else {
            return Err(not_found());
        };
        let now_ms = clock();
        let delay_ms = if subscriptions {
            match store.team_subscription(project_id).await? {
                Some(subscription) => crate::logical_deletion::deletion_delay_ms(
                    deletion_delay_ms,
                    Some(&subscription),
                ),
                None => deletion_delay_ms,
            }
        } else {
            deletion_delay_ms
        };
        let deleted_at_ms = now_ms.saturating_add(delay_ms);
        store
            .delete_project(project_id, deleted_at_ms, now_ms, &queue)
            .await?;
        Ok(CommandResult::empty().with_props(Value::map([
            (Value::kw("team-id"), Value::Uuid(project.team_id)),
            (Value::kw("name"), Value::str(project.name)),
            (
                Value::kw("created-at"),
                Value::Instant(project.created_at_ms),
            ),
            (
                Value::kw("modified-at"),
                Value::Instant(project.modified_at_ms),
            ),
        ])))
    })
}

/// `app.rpc.commands.management/duplicate-project`: copy the project and every
/// live file in it. Clojure checks the team edition rights only, not a project
/// relation, and copies files with their shared flag untouched.
fn duplicate_project(
    store: Arc<dyn ProjectStore>,
    file_store: Option<Arc<dyn FileStore>>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let project_id = required_uuid(&ctx, "project-id")?;
        let requested_name = optional_project_name(&ctx)?;
        let Some(files) = file_store else {
            return Err(cause(
                "internal",
                "file-store-not-configured",
                Some("duplicate-project is not wired to a file store"),
            ));
        };
        let Some(project) = store.project_detail(project_id).await? else {
            return Err(not_found());
        };
        match store.team_permissions(profile_id, project.team_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }

        let now_ms = clock();
        let rows = store.project_files(project_id).await?;
        // One shared index per project copy: a reference from one file to
        // another must point at the duplicated sibling, not the original.
        let mut index: BTreeMap<Uuid, Uuid> =
            rows.iter().map(|row| (row.id, Uuid::new_v4())).collect();
        let mut copies = Vec::new();
        for row in rows {
            let Some(bundle) = files.file_bundle(row.id).await? else {
                return Err(not_found());
            };
            copies.push(
                prepare_file_copy(
                    files.as_ref(),
                    blob_store.as_deref(),
                    bundle,
                    None,
                    false,
                    Some(profile_id),
                    now_ms,
                    &mut index,
                )
                .await?,
            );
        }

        let name = requested_name.unwrap_or(project.name).trim().to_owned();
        let row = store
            .duplicate_project(ProjectCopy {
                team_id: project.team_id,
                name,
                is_default: project.is_default,
                profile_id,
                now_ms,
                files: copies,
            })
            .await?;
        Ok(CommandResult::ok(project_map(&row)))
    })
}

fn move_project(
    store: Arc<dyn ProjectStore>,
    enabled_features: BTreeSet<String>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let project_id = required_uuid(&ctx, "project-id")?;
        let Some(project) = store.project_detail(project_id).await? else {
            return Err(not_found());
        };
        if project.team_id == team_id {
            return Err(cause(
                "validation",
                "cant-move-to-same-team",
                Some("Unable to move a project to same team"),
            ));
        }
        for team in [project.team_id, team_id] {
            match store.team_permissions(profile_id, team).await? {
                Some(flags) if flags.edits() => {}
                Some(_) | None => return Err(not_found()),
            }
        }
        let source_features = store.team_features(project.team_id).await?;
        let destination_features = store.team_features(team_id).await?;
        check_teams_compatibility(&source_features, &destination_features)?;

        let enabled = config::team_enabled_from(&enabled_features, &destination_features);
        for features in store.project_file_features(project_id).await? {
            check_file_features(&enabled, &features)?;
        }
        store.move_project(project_id, team_id).await?;
        Ok(CommandResult::empty())
    })
}

/// `cfeat/check-teams-compatibility!`: both directions must agree on every
/// feature outside `no-migration-features` and `default-features`.
pub(crate) fn check_teams_compatibility(
    source: &[String],
    destination: &[String],
) -> Result<(), Cause> {
    let source: BTreeSet<&str> = source.iter().map(String::as_str).collect();
    let destination: BTreeSet<&str> = destination.iter().map(String::as_str).collect();
    if source.contains("ephimeral/migration") {
        return Err(cause(
            "restriction",
            "migration-in-progress",
            Some("the source team is in migration process"),
        ));
    }
    if destination.contains("ephimeral/migration") {
        return Err(cause(
            "restriction",
            "migration-in-progress",
            Some("the destination team is in migration process"),
        ));
    }
    let missing = feature_gap(&source, &destination);
    if let Some(feature) = missing.first() {
        return Err(feature_error(
            "team-feature-mismatch",
            feature,
            format!(
                "the destination team does not have support '{}' features",
                missing.join(",")
            ),
        ));
    }
    let missing = feature_gap(&destination, &source);
    if let Some(feature) = missing.first() {
        return Err(feature_error(
            "team-feature-mismatch",
            feature,
            format!(
                "the source team does not have support '{}' features",
                missing.join(",")
            ),
        ));
    }
    Ok(())
}

fn feature_gap<'a>(left: &'a BTreeSet<&'a str>, right: &'a BTreeSet<&'a str>) -> Vec<&'a str> {
    left.difference(right)
        .copied()
        .filter(|feature| {
            !config::NO_MIGRATION_FEATURES.contains(feature)
                && !config::DEFAULT_FEATURES.contains(feature)
        })
        .collect()
}

fn get_project_files(store: Arc<dyn ProjectStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let project_id = required_uuid(&ctx, "project-id")?;
        if store
            .project_permissions(profile_id, project_id)
            .await?
            .is_none()
        {
            return Err(not_found());
        }
        let rows = store.project_files(project_id).await?;
        Ok(CommandResult::ok(Value::vector(
            rows.iter().map(project_file_map),
        )))
    })
}

fn get_all_projects(store: Arc<dyn ProjectStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let rows = store.all_projects(profile_id).await?;
        Ok(CommandResult::ok(Value::vector(
            rows.iter().map(all_project_map),
        )))
    })
}

fn get_project(store: Arc<dyn ProjectStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let project_id = required_uuid(&ctx, "id")?;
        if store
            .project_permissions(profile_id, project_id)
            .await?
            .is_none()
        {
            return Err(not_found());
        }
        let Some(project) = store.project_detail(project_id).await? else {
            return Err(not_found());
        };
        Ok(CommandResult::ok(project_detail_map(&project)))
    })
}

fn required_uuid(ctx: &CommandContext, name: &str) -> Result<Uuid, Cause> {
    ctx.param(name)
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)
}

/// `[:string {:min 1 :max 250}]` then `d/normalize-string` (trim). malli counts
/// UTF-16 code units, so an astral character counts twice, like Java.
fn project_name(ctx: &CommandContext) -> Result<String, Cause> {
    let Some(raw) = ctx.param("name").and_then(Value::as_str) else {
        return Err(params_validation());
    };
    let length = raw.encode_utf16().count();
    if !(1..=PROJECT_NAME_MAX).contains(&length) {
        return Err(params_validation());
    }
    Ok(raw.trim().to_owned())
}

/// `schema:duplicate-project` takes an optional name with the same 250-unit
/// cap but no minimum; `teams/create-project` then trims it.
fn optional_project_name(ctx: &CommandContext) -> Result<Option<String>, Cause> {
    match ctx.param("name") {
        None | Some(Value::Nil) => Ok(None),
        Some(value) => {
            let Some(raw) = value.as_str() else {
                return Err(params_validation());
            };
            if raw.encode_utf16().count() > PROJECT_NAME_MAX {
                return Err(params_validation());
            }
            Ok(Some(raw.trim().to_owned()))
        }
    }
}

fn project_file_map(row: &ProjectFileRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("project-id"), Value::Uuid(row.project_id)),
        (Value::kw("team-id"), Value::Uuid(row.team_id)),
        (Value::kw("name"), Value::str(row.name.clone())),
        (Value::kw("revn"), Value::Integer(row.revn)),
        (Value::kw("vern"), Value::Integer(i64::from(row.vern))),
        (Value::kw("is-shared"), Value::Bool(row.is_shared)),
        (
            Value::kw("thumbnail-id"),
            row.thumbnail_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
    ])
}

fn all_project_map(row: &AllProjectRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("name"), Value::str(row.name.clone())),
        (Value::kw("team-id"), Value::Uuid(row.team_id)),
        (Value::kw("is-default"), Value::Bool(row.is_default)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
        (
            Value::kw("deleted-at"),
            row.deleted_at_ms.map_or(Value::Nil, Value::Instant),
        ),
        (Value::kw("team-name"), Value::str(row.team_name.clone())),
        (
            Value::kw("is-default-team"),
            Value::Bool(row.is_default_team),
        ),
    ])
}

fn project_detail_map(row: &ProjectDetail) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("team-id"), Value::Uuid(row.team_id)),
        (Value::kw("name"), Value::str(row.name.clone())),
        (Value::kw("is-default"), Value::Bool(row.is_default)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
        (
            Value::kw("deleted-at"),
            row.deleted_at_ms.map_or(Value::Nil, Value::Instant),
        ),
    ])
}

/// `validation/non-deletable-project` of `delete-project`.
#[must_use]
pub fn non_deletable_project() -> Cause {
    cause(
        "validation",
        "non-deletable-project",
        Some("impossible to delete default project"),
    )
}
