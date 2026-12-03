//! Team settings, member management and invitation rows (M28).
//!
//! Ports the team mutations and the reads used by the dashboard member and
//! invitation pages from `app.rpc.commands.teams` and
//! `app.rpc.commands.teams-invitations`. Invitation creation and invitation
//! tokens stay out of this slice because they need email templates and token
//! issuance. M93 adds `update-team-photo`; the avatar goes through the same
//! `profile` bucket writer as `update-profile-photo`.
//!
//! The organization/Nitrate branches, broadcasts and audit events are not
//! ported. Permission failures follow the Clojure commands: object reads
//! answer `not-found`, while member and invitation writes use the command's
//! specific validation code.
//!
//! M276 wires the `teams-per-profile` quote into `create-team`.
//!
//! M63 adds `get-member-teams` and `get-owned-teams`, the two compact team
//! lists used by the management shell.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use errors::Cause;
use transit::{Map, Set, Value};
use uuid::Uuid;

use crate::auth::Clock;
use crate::commands::projects::RoleFlags;
use crate::context::CommandContext;
use crate::notify::{self, NoopNotifier, Notifier};
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::quotes::{QuoteChecker, QuoteRequest, QuoteTarget};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::files::{parse_thumbnail_upload, validate_media_size, DEFAULT_MEDIA_MAX_FILE_SIZE};
use super::profile::{ProfileMediaStore, PROFILE_PHOTO_TYPES};
use super::{authentication_required, cause, not_found, params_validation};

/// `schema:team-name` uses `::sm/text` with a maximum of 250 characters.
pub const TEAM_NAME_MAX: usize = 250;

/// The roles accepted by `types.team/schema:role`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamRole {
    Owner,
    Admin,
    Editor,
    Viewer,
}

impl TeamRole {
    #[must_use]
    pub fn from_value(value: Option<&Value>) -> Option<Self> {
        match value.and_then(Value::as_keyword) {
            Some("owner") => Some(Self::Owner),
            Some("admin") => Some(Self::Admin),
            Some("editor") => Some(Self::Editor),
            Some("viewer") => Some(Self::Viewer),
            _ => None,
        }
    }

    /// Parse the text stored in `team_invitation.role`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "owner" => Some(Self::Owner),
            "admin" => Some(Self::Admin),
            "editor" => Some(Self::Editor),
            "viewer" => Some(Self::Viewer),
            _ => None,
        }
    }

    /// The `team_profile_rel` flags of `types.team/permissions-for-role`.
    #[must_use]
    pub const fn flags(self) -> RoleFlags {
        match self {
            Self::Owner => RoleFlags {
                is_owner: true,
                is_admin: true,
                can_edit: true,
            },
            Self::Admin => RoleFlags {
                is_owner: false,
                is_admin: true,
                can_edit: true,
            },
            Self::Editor => RoleFlags {
                is_owner: false,
                is_admin: false,
                can_edit: true,
            },
            Self::Viewer => RoleFlags {
                is_owner: false,
                is_admin: false,
                can_edit: false,
            },
        }
    }

    /// The Clojure keyword name stored in `team_invitation.role`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Editor => "editor",
            Self::Viewer => "viewer",
        }
    }
}

/// The minimal team row returned by `get-team-info`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamInfo {
    pub id: Uuid,
    pub is_default: bool,
    pub features: Vec<String>,
}

/// The complete `team` row plus the caller's folded permissions, as
/// `get-team` returns it. `is_default` follows the profile's default team,
/// not the row's own flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamDetail {
    pub id: Uuid,
    pub name: String,
    pub is_default: bool,
    pub features: Vec<String>,
    pub photo_id: Option<Uuid>,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub flags: RoleFlags,
}

/// One `sql:team-stats` row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TeamStats {
    pub projects: i64,
    pub files: i64,
}

/// One row of `sql:get-member-teams`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberTeam {
    pub id: Uuid,
    pub name: String,
    pub is_default: bool,
}

/// One row of `sql:get-owned-teams`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedTeam {
    pub id: Uuid,
    pub name: String,
    pub total_members: i64,
    pub total_editors: i64,
}

/// One row of `sql:team-users`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamUserRow {
    pub id: Uuid,
    pub fullname: String,
    pub photo_id: Option<Uuid>,
    pub email: String,
}

/// One row of `sql:team-invitations`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamInvitationRow {
    pub email: String,
    pub role: String,
    pub expired: bool,
}

/// The result of the complete team creation flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedTeam {
    pub id: Uuid,
    pub name: String,
    pub is_default: bool,
    pub features: Vec<String>,
    pub photo_id: Option<Uuid>,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub default_project_id: Uuid,
}

/// Team and membership reads plus their mutations.
///
/// Methods that change more than one row own one transaction in the PG
/// adapter, matching the `::db/transaction` metadata on the Clojure commands.
#[async_trait]
pub trait TeamStore: Send + Sync {
    /// `None` when the profile is not a member of a live team.
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause>;

    async fn team_info(&self, team_id: Uuid) -> Result<Option<TeamInfo>, Cause>;

    /// The live team row, but only when the profile is a member.
    async fn team_detail(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<TeamDetail>, Cause>;

    /// `sql:get-teams-with-permissions`: every live team of one profile,
    /// oldest membership first.
    async fn teams_for_profile(&self, profile_id: Uuid) -> Result<Vec<TeamDetail>, Cause>;

    /// `sql:team-stats`: project and file totals of one team.
    async fn team_stats(&self, team_id: Uuid) -> Result<TeamStats, Cause>;

    /// `sql:get-member-teams`: compact rows for every live team the profile
    /// belongs to.
    async fn member_teams(&self, profile_id: Uuid) -> Result<Vec<MemberTeam>, Cause>;

    /// `sql:get-owned-teams`: non-default teams owned by the profile, with
    /// member and editor totals.
    async fn owned_teams(&self, profile_id: Uuid) -> Result<Vec<OwnedTeam>, Cause>;

    /// The live project's team, or `None` when the project or team is gone.
    async fn team_for_file(&self, file_id: Uuid) -> Result<Option<Uuid>, Cause>;

    /// `teams/get-team`'s owner-derived `:subscription`, used by
    /// `ldel/get-deletion-delay`. The default keeps fakes simple: no plan
    /// information means the global `deletion-delay`.
    async fn team_subscription(
        &self,
        _team_id: Uuid,
    ) -> Result<Option<crate::logical_deletion::TeamSubscription>, Cause> {
        Ok(None)
    }

    /// Members, project members and file members, without duplicates.
    async fn team_users(&self, team_id: Uuid) -> Result<Vec<TeamUserRow>, Cause>;

    async fn team_invitations(
        &self,
        team_id: Uuid,
        now_ms: i64,
    ) -> Result<Vec<TeamInvitationRow>, Cause>;

    async fn create_team(
        &self,
        profile_id: Uuid,
        name: &str,
        features: &[String],
        is_default: bool,
        now_ms: i64,
    ) -> Result<CreatedTeam, Cause>;

    async fn rename_team(&self, team_id: Uuid, name: &str) -> Result<(), Cause>;

    /// Lock the team, touch the previous avatar object and store the new
    /// `photo_id`.
    async fn set_team_photo(&self, team_id: Uuid, photo_id: Uuid) -> Result<(), Cause>;

    /// Soft delete the team and enqueue `delete-object` in one transaction.
    async fn delete_team(
        &self,
        team_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause>;

    /// The target member's relation flags, or `None` when not a member.
    async fn team_member(&self, team_id: Uuid, member_id: Uuid)
        -> Result<Option<RoleFlags>, Cause>;

    async fn team_member_count(&self, team_id: Uuid) -> Result<i64, Cause>;

    /// Update the target role. `clear_owner_for` demotes the previous owner
    /// when another member is promoted.
    async fn set_team_member_role(
        &self,
        team_id: Uuid,
        member_id: Uuid,
        role: TeamRole,
        clear_owner_for: Option<Uuid>,
    ) -> Result<(), Cause>;

    async fn remove_team_member(&self, team_id: Uuid, member_id: Uuid) -> Result<(), Cause>;

    /// Remove the caller. When `reassign_to` is set, transfer owner in the
    /// same transaction before deleting the caller's relation.
    async fn leave_team(
        &self,
        team_id: Uuid,
        profile_id: Uuid,
        reassign_to: Option<Uuid>,
    ) -> Result<(), Cause>;

    async fn update_invitation_role(
        &self,
        team_id: Uuid,
        email: &str,
        role: TeamRole,
    ) -> Result<(), Cause>;

    /// Delete one invitation and return its id, when a row matched.
    async fn delete_invitation(&self, team_id: Uuid, email: &str) -> Result<Option<Uuid>, Cause>;
}

/// Registers the M28 commands.
pub struct TeamCommands {
    pub store: Arc<dyn TeamStore>,
    queue: String,
    deletion_delay_ms: i64,
    subscriptions: bool,
    clock: Clock,
    notifier: Arc<dyn Notifier>,
    media: Option<Arc<dyn ProfileMediaStore>>,
    media_max_file_size: usize,
    quotes: Option<Arc<QuoteChecker>>,
}

impl TeamCommands {
    #[must_use]
    pub fn new(store: Arc<dyn TeamStore>, tenant: &str, deletion_delay: Duration) -> Self {
        Self {
            store,
            queue: format!("{tenant}:default"),
            deletion_delay_ms: i64::try_from(deletion_delay.as_millis()).unwrap_or(i64::MAX),
            subscriptions: false,
            clock: Arc::new(system_now_ms),
            notifier: Arc::new(NoopNotifier),
            media: None,
            media_max_file_size: DEFAULT_MEDIA_MAX_FILE_SIZE,
            quotes: None,
        }
    }

    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Publish member and role changes to the msgbus.
    #[must_use]
    pub fn with_notifier(mut self, notifier: Arc<dyn Notifier>) -> Self {
        self.notifier = notifier;
        self
    }

    /// Attach the avatar bucket writer and the `media-max-file-size` cap.
    #[must_use]
    pub fn with_media(
        mut self,
        media: Arc<dyn ProfileMediaStore>,
        media_max_file_size: usize,
    ) -> Self {
        self.media = Some(media);
        self.media_max_file_size = media_max_file_size;
        self
    }

    /// Wire the `teams-per-profile` check into `create-team`.
    #[must_use]
    pub fn with_quotes(mut self, quotes: Option<Arc<QuoteChecker>>) -> Self {
        self.quotes = quotes;
        self
    }

    /// Query the team owner's plan for `delete-team` when the
    /// `subscriptions` flag is on.
    #[must_use]
    pub fn with_subscriptions(mut self, subscriptions: bool) -> Self {
        self.subscriptions = subscriptions;
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        self.register_reads(registry);
        self.register_writes(registry);
        self.register_photo(registry);
    }

    fn register_photo(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let media = self.media.clone();
        let media_max_file_size = self.media_max_file_size;
        registry.register(
            Command::new("update-team-photo", move |ctx| {
                update_team_photo(Arc::clone(&store), media.clone(), media_max_file_size, ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("file", ParamKind::Any),
            ])),
        );
    }

    fn register_reads(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-teams", move |ctx| get_teams(Arc::clone(&store), ctx))
                .params(ParamSchema::new([])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-member-teams", move |ctx| {
                get_member_teams(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-owned-teams", move |ctx| {
                get_owned_teams(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-team-stats", move |ctx| {
                get_team_stats(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "team-id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-team-info", move |ctx| {
                get_team_info(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::optional("id", ParamKind::Uuid),
                ParamSpec::optional("file-id", ParamKind::Uuid),
            ]))
            .public(),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-team-users", move |ctx| {
                get_team_users(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::optional("team-id", ParamKind::Uuid),
                ParamSpec::optional("file-id", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-team", move |ctx| get_team(Arc::clone(&store), ctx)).params(
                ParamSchema::new([
                    ParamSpec::optional("id", ParamKind::Uuid),
                    ParamSpec::optional("file-id", ParamKind::Uuid),
                ]),
            ),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("get-team-invitations", move |ctx| {
                get_team_invitations(Arc::clone(&store), Arc::clone(&clock), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "team-id",
                ParamKind::Uuid,
            )])),
        );
    }

    #[allow(clippy::too_many_lines, reason = "explicit command wiring")]
    fn register_writes(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        let quotes = self.quotes.clone();
        registry.register(
            Command::new("create-team", move |ctx| {
                create_team(Arc::clone(&store), Arc::clone(&clock), quotes.clone(), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("name", ParamKind::Str),
                ParamSpec::optional("features", ParamKind::Set(Box::new(ParamKind::Str))),
                ParamSpec::optional("organization-id", ParamKind::Uuid),
                ParamSpec::optional("is-default", ParamKind::Bool),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("update-team", move |ctx| {
                update_team(Arc::clone(&store), ctx)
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
            Command::new("delete-team", move |ctx| {
                delete_team(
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
        let notifier = Arc::clone(&self.notifier);
        registry.register(
            Command::new("update-team-member-role", move |ctx| {
                update_team_member_role(Arc::clone(&store), Arc::clone(&notifier), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("member-id", ParamKind::Uuid),
                ParamSpec::required("role", ParamKind::Keyword),
            ])),
        );

        let store = Arc::clone(&self.store);
        let notifier = Arc::clone(&self.notifier);
        registry.register(
            Command::new("delete-team-member", move |ctx| {
                delete_team_member(Arc::clone(&store), Arc::clone(&notifier), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("member-id", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        let notifier = Arc::clone(&self.notifier);
        registry.register(
            Command::new("leave-team", move |ctx| {
                leave_team(Arc::clone(&store), Arc::clone(&notifier), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::optional("reassign-to", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("update-team-invitation-role", move |ctx| {
                update_team_invitation_role(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("email", ParamKind::Email),
                ParamSpec::required("role", ParamKind::Keyword),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("delete-team-invitation", move |ctx| {
                delete_team_invitation(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("email", ParamKind::Email),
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

fn get_team_info(store: Arc<dyn TeamStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        // `schema:get-team` accepts `file-id` for its other callers, but
        // `get-team-info` itself reads only `:id`; a file-only request answers
        // nil, which the router renders as 204.
        let team_id = optional_uuid(&ctx, "id");
        let file_id = optional_uuid(&ctx, "file-id");
        if team_id.is_none() && file_id.is_none() {
            return Err(params_validation());
        }
        let Some(team_id) = team_id else {
            return Ok(CommandResult::empty());
        };
        let Some(info) = store.team_info(team_id).await? else {
            return Ok(CommandResult::empty());
        };
        Ok(CommandResult::ok(team_info_map(&info)))
    })
}

fn get_team_users(store: Arc<dyn TeamStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = optional_uuid(&ctx, "team-id");
        let file_id = optional_uuid(&ctx, "file-id");
        let team_id = match (team_id, file_id) {
            (Some(team_id), _) => team_id,
            (None, Some(file_id)) => store.team_for_file(file_id).await?.ok_or_else(not_found)?,
            (None, None) => return Err(params_validation()),
        };
        require_read(store.as_ref(), profile_id, team_id).await?;
        let rows = store.team_users(team_id).await?;
        Ok(CommandResult::ok(Value::vector(
            rows.iter().map(team_user_map),
        )))
    })
}

fn get_team(store: Arc<dyn TeamStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = optional_uuid(&ctx, "id");
        let file_id = optional_uuid(&ctx, "file-id");
        let team_id = match (team_id, file_id) {
            (Some(team_id), _) => Some(team_id),
            (None, Some(file_id)) => store.team_for_file(file_id).await?,
            (None, None) => return Err(params_validation()),
        };
        let Some(team_id) = team_id else {
            return Ok(CommandResult::empty());
        };
        let Some(team) = store.team_detail(profile_id, team_id).await? else {
            return Ok(CommandResult::empty());
        };
        Ok(CommandResult::ok(team_detail_map(&team)))
    })
}

fn get_teams(store: Arc<dyn TeamStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let teams = store.teams_for_profile(profile_id).await?;
        Ok(CommandResult::ok(Value::vector(
            teams.iter().map(team_detail_map),
        )))
    })
}

fn get_member_teams(store: Arc<dyn TeamStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let teams = store.member_teams(profile_id).await?;
        Ok(CommandResult::ok(Value::vector(teams.iter().map(|team| {
            Value::map([
                (Value::kw("id"), Value::Uuid(team.id)),
                (Value::kw("name"), Value::str(team.name.clone())),
                (Value::kw("is-default"), Value::Bool(team.is_default)),
            ])
        }))))
    })
}

fn get_owned_teams(store: Arc<dyn TeamStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let teams = store.owned_teams(profile_id).await?;
        Ok(CommandResult::ok(Value::vector(teams.iter().map(|team| {
            Value::map([
                (Value::kw("id"), Value::Uuid(team.id)),
                (Value::kw("name"), Value::str(team.name.clone())),
                (
                    Value::kw("total-members"),
                    Value::Integer(team.total_members),
                ),
                (
                    Value::kw("total-editors"),
                    Value::Integer(team.total_editors),
                ),
            ])
        }))))
    })
}

fn get_team_stats(store: Arc<dyn TeamStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        require_read(store.as_ref(), profile_id, team_id).await?;
        let stats = store.team_stats(team_id).await?;
        Ok(CommandResult::ok(Value::map([
            (Value::kw("projects"), Value::Integer(stats.projects)),
            (Value::kw("files"), Value::Integer(stats.files)),
        ])))
    })
}

fn get_team_invitations(
    store: Arc<dyn TeamStore>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        require_read(store.as_ref(), profile_id, team_id).await?;
        let rows = store.team_invitations(team_id, clock()).await?;
        Ok(CommandResult::ok(Value::vector(
            rows.iter().map(team_invitation_map),
        )))
    })
}

fn create_team(
    store: Arc<dyn TeamStore>,
    clock: Clock,
    quotes: Option<Arc<QuoteChecker>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let name = team_name(&ctx, "name")?;
        let features = string_set(&ctx, "features").unwrap_or_default();
        let is_default = matches!(ctx.param("is-default"), Some(Value::Bool(true)));
        let _organization_id = optional_uuid(&ctx, "organization-id");
        if let Some(quotes) = quotes {
            quotes
                .check(QuoteTarget::TeamsPerProfile, &QuoteRequest::new(profile_id))
                .await?;
        }
        let team = store
            .create_team(profile_id, &name, &features, is_default, clock())
            .await?;
        Ok(CommandResult::ok(created_team_map(&team))
            .with_props(Value::map([(Value::kw("id"), Value::Uuid(team.id))])))
    })
}

fn update_team(store: Arc<dyn TeamStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "id")?;
        let name = team_name(&ctx, "name")?;
        match store.team_permissions(profile_id, team_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        store.rename_team(team_id, &name).await?;
        Ok(CommandResult::empty())
    })
}

/// `app.rpc.commands.teams/update-team-photo`: validate the upload, require
/// team membership and an owner/admin role, then store the 256x256 JPEG in
/// the `profile` bucket and repoint `team.photo_id`.
fn update_team_photo(
    store: Arc<dyn TeamStore>,
    media: Option<Arc<dyn ProfileMediaStore>>,
    media_max_file_size: usize,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let upload = parse_thumbnail_upload(ctx.param("file"))?;
        if !PROFILE_PHOTO_TYPES.contains(&upload.mtype.as_str()) {
            return Err(cause(
                "validation",
                "media-type-not-allowed",
                Some("the uploaded media type is not allowed"),
            ));
        }
        validate_media_size(&upload, media_max_file_size)?;

        let Some(flags) = store.team_permissions(profile_id, team_id).await? else {
            return Err(team_does_not_exist());
        };
        if !(flags.is_owner || flags.is_admin) {
            return Err(not_found());
        }
        let Some(media) = media else {
            return Err(cause(
                "restriction",
                "media-storage-unsupported",
                Some("team photo storage is not configured"),
            ));
        };
        let thumbnail = crate::media::profile_thumbnail(&upload.bytes, &upload.mtype)?;
        let photo_id = media.put_profile_photo(thumbnail).await.map_err(|_| {
            cause(
                "internal",
                "media-storage-write-failed",
                Some("the team photo could not be stored"),
            )
        })?;
        store.set_team_photo(team_id, photo_id).await?;

        let Some(team) = store.team_detail(profile_id, team_id).await? else {
            return Err(team_does_not_exist());
        };
        Ok(CommandResult::ok(team_detail_map(&team)))
    })
}

fn delete_team(
    store: Arc<dyn TeamStore>,
    clock: Clock,
    queue: String,
    deletion_delay_ms: i64,
    subscriptions: bool,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "id")?;
        let Some(flags) = store.team_permissions(profile_id, team_id).await? else {
            return Err(team_does_not_exist());
        };
        if !flags.is_owner {
            return Err(validation("only-owner-can-delete-team"));
        }
        let Some(info) = store.team_info(team_id).await? else {
            return Err(team_does_not_exist());
        };
        if info.is_default {
            return Err(validation_hint(
                "non-deletable-team",
                "impossible to delete default team",
            ));
        }
        let now_ms = clock();
        let delay_ms = if subscriptions {
            match store.team_subscription(team_id).await? {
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
            .delete_team(team_id, deleted_at_ms, now_ms, &queue)
            .await?;
        Ok(CommandResult::empty())
    })
}

fn update_team_member_role(
    store: Arc<dyn TeamStore>,
    notifier: Arc<dyn Notifier>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let member_id = required_uuid(&ctx, "member-id")?;
        let role = required_role(&ctx)?;

        let Some(member) = store.team_member(team_id, member_id).await? else {
            return Err(member_does_not_exist());
        };
        let Some(flags) = store.team_permissions(profile_id, team_id).await? else {
            return Err(validation("insufficient-permissions"));
        };
        if !(flags.is_owner || flags.is_admin) {
            return Err(validation("insufficient-permissions"));
        }
        if member.is_owner {
            return Err(validation("cant-change-role-to-owner"));
        }
        if role == TeamRole::Owner && !flags.is_owner {
            return Err(validation("cant-promote-to-owner"));
        }

        let clear_owner_for = (role == TeamRole::Owner).then_some(profile_id);
        store
            .set_team_member_role(team_id, member_id, role, clear_owner_for)
            .await?;
        // Clojure publishes inside the transaction; publishing after the
        // write commits avoids announcing a role change that rolled back.
        notifier
            .publish(
                member_id,
                notify::message([
                    (Value::kw("type"), Value::kw("team-role-change")),
                    (Value::kw("topic"), Value::str(member_id.to_string())),
                    (Value::kw("team-id"), Value::Uuid(team_id)),
                    (Value::kw("role"), Value::kw(role.name())),
                ]),
            )
            .await;
        Ok(CommandResult::empty())
    })
}

fn delete_team_member(
    store: Arc<dyn TeamStore>,
    notifier: Arc<dyn Notifier>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let member_id = required_uuid(&ctx, "member-id")?;
        let Some(flags) = store.team_permissions(profile_id, team_id).await? else {
            return Err(team_does_not_exist());
        };
        if !(flags.is_owner || flags.is_admin) {
            return Err(validation("insufficient-permissions"));
        }
        if member_id == profile_id {
            return Err(validation("cant-remove-yourself"));
        }
        let Some(member) = store.team_member(team_id, member_id).await? else {
            return Err(member_does_not_exist());
        };
        if member.is_owner && !flags.is_owner {
            return Err(validation("cant-remove-owner"));
        }
        let team_name = store
            .team_detail(profile_id, team_id)
            .await?
            .map(|team| team.name)
            .unwrap_or_default();
        store.remove_team_member(team_id, member_id).await?;
        notifier
            .publish(
                member_id,
                notify::message([
                    (Value::kw("type"), Value::kw("team-membership-change")),
                    (Value::kw("change"), Value::kw("removed")),
                    (Value::kw("team-id"), Value::Uuid(team_id)),
                    (Value::kw("team-name"), Value::str(team_name)),
                ]),
            )
            .await;
        Ok(CommandResult::empty())
    })
}

fn leave_team(
    store: Arc<dyn TeamStore>,
    notifier: Arc<dyn Notifier>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "id")?;
        let reassign_to = optional_uuid(&ctx, "reassign-to");
        let Some(flags) = store.team_permissions(profile_id, team_id).await? else {
            return Err(team_does_not_exist());
        };
        if store.team_member_count(team_id).await? <= 1 {
            return Err(validation("no-enough-members-for-leave"));
        }

        // A non-owner's `reassign-to` is ignored, exactly like the Clojure
        // cond: only the owner branch transfers the role.
        let transfer = if flags.is_owner {
            reassign_to.filter(|target| *target != profile_id)
        } else {
            None
        };
        if let Some(target) = transfer {
            if store.team_member(team_id, target).await?.is_none() {
                return Err(member_does_not_exist());
            }
        } else if flags.is_owner {
            return Err(validation("owner-cant-leave-team"));
        }

        store.leave_team(team_id, profile_id, transfer).await?;
        if let Some(target) = transfer {
            notifier
                .publish(
                    target,
                    notify::message([
                        (Value::kw("type"), Value::kw("team-role-change")),
                        (Value::kw("topic"), Value::str(target.to_string())),
                        (Value::kw("team-id"), Value::Uuid(team_id)),
                        (Value::kw("role"), Value::kw("owner")),
                    ]),
                )
                .await;
        }
        Ok(CommandResult::empty())
    })
}

fn update_team_invitation_role(store: Arc<dyn TeamStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let email = required_email(&ctx)?;
        let role = required_role(&ctx)?;
        let Some(flags) = store.team_permissions(profile_id, team_id).await? else {
            return Err(validation("insufficient-permissions"));
        };
        if !(flags.is_owner || flags.is_admin) {
            return Err(validation("insufficient-permissions"));
        }
        if role == TeamRole::Owner && !flags.is_owner {
            return Err(validation("cant-promote-to-owner"));
        }
        store.update_invitation_role(team_id, &email, role).await?;
        Ok(CommandResult::empty())
    })
}

fn delete_team_invitation(store: Arc<dyn TeamStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let email = required_email(&ctx)?;
        let Some(flags) = store.team_permissions(profile_id, team_id).await? else {
            return Err(validation("insufficient-permissions"));
        };
        if !(flags.is_owner || flags.is_admin) {
            return Err(validation("insufficient-permissions"));
        }
        let invitation_id = store.delete_invitation(team_id, &email).await?;
        let mut props = Map::new();
        if let Some(invitation_id) = invitation_id {
            props.insert(Value::kw("invitation-id"), Value::Uuid(invitation_id));
        }
        Ok(CommandResult::empty().with_props(Value::Map(props)))
    })
}

async fn require_read(store: &dyn TeamStore, profile_id: Uuid, team_id: Uuid) -> Result<(), Cause> {
    match store.team_permissions(profile_id, team_id).await? {
        Some(_) => Ok(()),
        None => Err(not_found()),
    }
}

fn required_uuid(ctx: &CommandContext, name: &str) -> Result<Uuid, Cause> {
    optional_uuid(ctx, name).ok_or_else(params_validation)
}

fn optional_uuid(ctx: &CommandContext, name: &str) -> Option<Uuid> {
    ctx.param(name).and_then(Value::as_uuid)
}

fn required_email(ctx: &CommandContext) -> Result<String, Cause> {
    ctx.param("email")
        .and_then(Value::as_str)
        .map(clean_email)
        .ok_or_else(params_validation)
}

/// `profile/clean-email`: trim, then lower-case.
fn clean_email(value: &str) -> String {
    value.trim().to_lowercase()
}

fn required_role(ctx: &CommandContext) -> Result<TeamRole, Cause> {
    TeamRole::from_value(ctx.param("role")).ok_or_else(params_validation)
}

fn string_set(ctx: &CommandContext, name: &str) -> Option<Vec<String>> {
    let values = match ctx.param(name)? {
        Value::Set(values) => values.iter().collect::<Vec<_>>(),
        Value::List(values) | Value::Array(values) => values.iter().collect::<Vec<_>>(),
        _ => return None,
    };
    let mut out = Vec::with_capacity(values.len());
    for value in values {
        out.push(value.as_str()?.to_owned());
    }
    Some(out)
}

pub(crate) fn team_name(ctx: &CommandContext, name: &str) -> Result<String, Cause> {
    let Some(raw) = ctx.param(name).and_then(Value::as_str) else {
        return Err(params_validation());
    };
    let value = raw.trim();
    if value.is_empty()
        || value.encode_utf16().count() > TEAM_NAME_MAX
        || value.chars().any(|c| matches!(c, '.' | ':' | '/'))
    {
        return Err(params_validation());
    }
    Ok(value.to_owned())
}

fn team_info_map(info: &TeamInfo) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(info.id)),
        (Value::kw("is-default"), Value::Bool(info.is_default)),
        (
            Value::kw("features"),
            Value::Set(
                info.features
                    .iter()
                    .cloned()
                    .map(Value::str)
                    .collect::<Set>(),
            ),
        ),
    ])
}

fn team_detail_map(team: &TeamDetail) -> Value {
    let flags = team.flags;
    Value::map([
        (Value::kw("id"), Value::Uuid(team.id)),
        (Value::kw("name"), Value::str(team.name.clone())),
        (Value::kw("is-default"), Value::Bool(team.is_default)),
        (
            Value::kw("features"),
            Value::Set(
                team.features
                    .iter()
                    .cloned()
                    .map(Value::str)
                    .collect::<Set>(),
            ),
        ),
        (
            Value::kw("photo-id"),
            team.photo_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("created-at"), Value::Instant(team.created_at_ms)),
        (
            Value::kw("modified-at"),
            Value::Instant(team.modified_at_ms),
        ),
        (Value::kw("deleted-at"), Value::Nil),
        (
            Value::kw("permissions"),
            Value::map([
                (Value::kw("type"), Value::kw("membership")),
                (Value::kw("is-owner"), Value::Bool(flags.is_owner)),
                (
                    Value::kw("is-admin"),
                    Value::Bool(flags.is_owner || flags.is_admin),
                ),
                (Value::kw("can-edit"), Value::Bool(flags.edits())),
            ]),
        ),
    ])
}

fn team_user_map(row: &TeamUserRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("fullname"), Value::str(row.fullname.clone())),
        (
            Value::kw("photo-id"),
            row.photo_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("email"), Value::str(row.email.clone())),
    ])
}

fn team_invitation_map(row: &TeamInvitationRow) -> Value {
    Value::map([
        (Value::kw("email"), Value::str(row.email.clone())),
        (Value::kw("role"), Value::kw(row.role.clone())),
        (Value::kw("expired"), Value::Bool(row.expired)),
    ])
}

pub(crate) fn created_team_map(team: &CreatedTeam) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(team.id)),
        (Value::kw("name"), Value::str(team.name.clone())),
        (Value::kw("is-default"), Value::Bool(team.is_default)),
        (
            Value::kw("features"),
            Value::Set(
                team.features
                    .iter()
                    .cloned()
                    .map(Value::str)
                    .collect::<Set>(),
            ),
        ),
        (
            Value::kw("photo-id"),
            team.photo_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("created-at"), Value::Instant(team.created_at_ms)),
        (
            Value::kw("modified-at"),
            Value::Instant(team.modified_at_ms),
        ),
        (
            Value::kw("default-project-id"),
            Value::Uuid(team.default_project_id),
        ),
    ])
}

fn validation(code: &str) -> Cause {
    cause("validation", code, None)
}

fn validation_hint(code: &str, hint: &str) -> Cause {
    cause("validation", code, Some(hint))
}

fn team_does_not_exist() -> Cause {
    cause("not-found", "team-does-not-exist", None)
}

fn member_does_not_exist() -> Cause {
    cause("not-found", "member-does-not-exist", None)
}

/// `validation/non-deletable-team` of `delete-team`.
#[must_use]
pub fn non_deletable_team() -> Cause {
    validation_hint("non-deletable-team", "impossible to delete default team")
}
