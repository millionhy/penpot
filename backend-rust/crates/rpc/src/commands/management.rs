//! Management API commands (M122-M130).
//!
//! Ports the first read commands of `app.rpc.management.nitrate`:
//! `authenticate`, `get-profile-by-id`, `get-profile-by-email` and
//! `get-air-gapped`. The module is only reachable through
//! `/api/management/methods/<name>`, which the router gates on the
//! `x-shared-key` header, and the wiring registers it only when the
//! `admin-console` flag is on, like `resolve-management-methods`.
//!
//! M130 adds `upload-organization-logo`, which stores the logo in the
//! `organization` bucket after checking the image type.
//!
//! `authenticate` returns the short profile summary the admin console
//! reads on every page: id, name, email, created-at, photo-url, theme
//! and lang. The two profile lookups return the same summary without the
//! theme and lang fields.

use std::sync::Arc;

use async_trait::async_trait;
use config::FlagSet;
use errors::Cause;
use transit::{Map, Value};
use uuid::Uuid;

use super::{authentication_required, cause, not_found, params_validation};
use crate::auth::Clock;
use crate::commands::auth::{filter_props, AuthProfile, ProfileStore};
use crate::commands::files::parse_thumbnail_upload;
use crate::commands::nitrate::NitrateOrganizationStore;
use crate::commands::profile::{validate_props, ProfileSettingsStore, DEFAULT_PROPS_MAX_SIZE};
use crate::context::CommandContext;
use crate::media::IMAGE_TYPES;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::quotes::{QuoteChecker, QuoteRequest, QuoteTarget};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

/// `get-air-gapped` reads this dynamic flag.
const AIR_GAPPED_FLAG: &str = "air-gapped-conf";

/// One `sql:get-teams-summary` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamSummary {
    pub id: Uuid,
    pub name: String,
    pub is_default: bool,
}

/// One `sql:get-managed-profiles` row (`schema:basic-profile`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedProfile {
    pub id: Uuid,
    pub name: String,
    pub email: String,
}

/// One `sql:get-organization-member-team-counts` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberTeamCount {
    pub profile_id: Uuid,
    pub team_count: i64,
}

/// The team and profile reads of `app.rpc.management.nitrate`.
#[async_trait]
pub trait ManagementStore: Send + Sync {
    /// `sql:get-teams-summary`.
    async fn teams_summary(&self, ids: &[Uuid]) -> Result<Vec<TeamSummary>, Cause>;

    /// `sql:get-files-count`: one total across every team in `ids`.
    async fn teams_files_count(&self, ids: &[Uuid]) -> Result<i64, Cause>;

    /// `sql:get-managed-profiles`.
    async fn managed_profiles(&self, profile_id: Uuid) -> Result<Vec<ManagedProfile>, Cause>;

    /// `sql:get-organization-member-team-counts`.
    async fn organization_member_team_counts(
        &self,
        team_ids: &[Uuid],
    ) -> Result<Vec<MemberTeamCount>, Cause>;

    /// `update-profile-theme`: lock and replace one profile's theme.
    async fn update_theme(&self, profile_id: Uuid, theme: &str) -> Result<(), Cause>;

    /// `sql:get-profile-emails-by-ids`.
    async fn profile_emails(&self, ids: &[Uuid]) -> Result<Vec<String>, Cause>;

    /// `sql:exists-non-member-organization-team-invitations`.
    async fn non_member_invitation_exists(
        &self,
        team_ids: &[Uuid],
        emails: &[String],
    ) -> Result<bool, Cause>;

    /// `sql:delete-non-member-organization-team-invitations`.
    async fn delete_non_member_invitations(
        &self,
        team_ids: &[Uuid],
        member_ids: &[Uuid],
    ) -> Result<(), Cause>;
}

/// Organization logo objects of `upload-organization-logo`, stored in the
/// `organization` bucket.
#[async_trait]
pub trait OrganizationLogoStore: Send + Sync {
    /// `sto/touch-object!`: refresh the replaced logo's touched-at.
    async fn touch_object(&self, id: Uuid) -> Result<bool, String>;

    /// `sto/put-object!` with `:deduplicate? true` into the `organization`
    /// bucket, which requires the organization id in its metadata.
    async fn put_organization_logo(
        &self,
        content: Vec<u8>,
        content_type: &str,
        organization_id: Uuid,
    ) -> Result<Uuid, String>;
}

/// `upload-tempfile` objects, stored in the `tempfile` bucket.
#[async_trait]
pub trait TempfileStore: Send + Sync {
    /// `sto/put-object!` with `:deduplicate? false`, a ten-minute
    /// `touched-at` and the uploader in the metadata.
    async fn put_tempfile(
        &self,
        content: Vec<u8>,
        content_type: &str,
        profile_id: Uuid,
        touched_at_ms: i64,
    ) -> Result<Uuid, String>;
}

/// `ct/in-future {:minutes 10}` of the temporary upload.
pub const TEMPFILE_TTL_MS: i64 = 10 * 60 * 1000;

/// The management reads that do not touch Nitrate.
#[derive(Clone)]
pub struct ManagementCommands {
    profiles: Arc<dyn ProfileStore>,
    store: Arc<dyn ManagementStore>,
    settings: Option<Arc<dyn ProfileSettingsStore>>,
    props_max_size: usize,
    organizations: Option<Arc<dyn NitrateOrganizationStore>>,
    default_team_features: Vec<String>,
    logos: Option<Arc<dyn OrganizationLogoStore>>,
    tempfiles: Option<Arc<dyn TempfileStore>>,
    quotes: Option<Arc<QuoteChecker>>,
    clock: Clock,
    public_uri: String,
    flags: FlagSet,
}

impl ManagementCommands {
    #[must_use]
    pub fn new(
        profiles: Arc<dyn ProfileStore>,
        store: Arc<dyn ManagementStore>,
        public_uri: impl Into<String>,
        flags: FlagSet,
    ) -> Self {
        Self {
            profiles,
            store,
            settings: None,
            props_max_size: DEFAULT_PROPS_MAX_SIZE,
            organizations: None,
            default_team_features: Vec::new(),
            logos: None,
            tempfiles: None,
            quotes: None,
            clock: Arc::new(system_now_ms),
            public_uri: public_uri.into(),
            flags,
        }
    }

    /// Enable `update-profile-props`, which shares the settings store and
    /// size cap of the main namespace.
    #[must_use]
    pub fn with_profile_settings(
        mut self,
        settings: Arc<dyn ProfileSettingsStore>,
        props_max_size: usize,
    ) -> Self {
        self.settings = Some(settings);
        self.props_max_size = props_max_size;
        self
    }

    /// Enable `notify-user-added-to-organization`, which creates the
    /// caller's default team inside an organization.
    #[must_use]
    pub fn with_organization(
        mut self,
        organizations: Arc<dyn NitrateOrganizationStore>,
        default_team_features: Vec<String>,
    ) -> Self {
        self.organizations = Some(organizations);
        self.default_team_features = default_team_features;
        self
    }

    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Wire the `teams-per-profile` check of `create-default-organization-team`.
    #[must_use]
    pub fn with_quotes(mut self, quotes: Option<Arc<QuoteChecker>>) -> Self {
        self.quotes = quotes;
        self
    }

    /// Enable `upload-organization-logo`, which writes the `organization`
    /// storage bucket.
    #[must_use]
    pub fn with_logo_store(mut self, logos: Arc<dyn OrganizationLogoStore>) -> Self {
        self.logos = Some(logos);
        self
    }

    /// Enable `upload-tempfile`, which writes the `tempfile` storage bucket.
    #[must_use]
    pub fn with_tempfile(mut self, tempfiles: Arc<dyn TempfileStore>) -> Self {
        self.tempfiles = Some(tempfiles);
        self
    }

    #[allow(clippy::too_many_lines, reason = "explicit command wiring")]
    pub fn register(&self, registry: &mut Registry) {
        let profiles = Arc::clone(&self.profiles);
        let public_uri = self.public_uri.clone();
        registry.register(
            Command::new("authenticate", move |ctx| {
                authenticate(Arc::clone(&profiles), public_uri.clone(), ctx)
            })
            .params(ParamSchema::new([])),
        );

        let profiles = Arc::clone(&self.profiles);
        let public_uri = self.public_uri.clone();
        registry.register(
            Command::new("get-profile-by-id", move |ctx| {
                get_profile_by_id(Arc::clone(&profiles), public_uri.clone(), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );

        let profiles = Arc::clone(&self.profiles);
        let public_uri = self.public_uri.clone();
        registry.register(
            Command::new("get-profile-by-email", move |ctx| {
                get_profile_by_email(Arc::clone(&profiles), public_uri.clone(), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "email",
                ParamKind::Email,
            )])),
        );

        let air_gapped = self.flags.contains(AIR_GAPPED_FLAG);
        registry.register(
            Command::new("get-air-gapped", move |_ctx| {
                Box::pin(async move {
                    Ok(CommandResult::ok(Value::map([(
                        Value::kw("air-gapped"),
                        Value::Bool(air_gapped),
                    )])))
                })
            })
            .public()
            .params(ParamSchema::new([])),
        );

        let version = config::release_version();
        registry.register(
            Command::new("get-penpot-version", move |_ctx| {
                let version = version.clone();
                Box::pin(async move {
                    Ok(CommandResult::ok(Value::map([(
                        Value::kw("version"),
                        version_value(&version),
                    )])))
                })
            })
            .public()
            .params(ParamSchema::new([])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-teams-summary", move |ctx| {
                get_teams_summary(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "ids",
                ParamKind::Any,
            )])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-managed-profiles", move |ctx| {
                get_managed_profiles(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-organization-member-team-counts", move |ctx| {
                get_organization_member_team_counts(Arc::clone(&store), ctx)
            })
            .public()
            .params(ParamSchema::new([ParamSpec::required(
                "team-ids",
                ParamKind::Any,
            )])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("update-profile-theme", move |ctx| {
                update_profile_theme(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "theme",
                ParamKind::Str,
            )])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new(
                "exists-organization-team-invitations-for-non-members",
                move |ctx| exists_non_member_invitations(Arc::clone(&store), ctx),
            )
            .params(invitation_params()),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new(
                "delete-organization-team-invitations-for-non-members",
                move |ctx| delete_non_member_invitations(Arc::clone(&store), ctx),
            )
            .params(invitation_params()),
        );

        if let Some(settings) = self.settings.clone() {
            let props_max_size = self.props_max_size;
            registry.register(
                Command::new("update-profile-props", move |ctx| {
                    update_profile_props(Arc::clone(&settings), props_max_size, ctx)
                })
                .params(ParamSchema::new([ParamSpec::required(
                    "props",
                    ParamKind::Any,
                )])),
            );
        }

        if let Some(organizations) = self.organizations.clone() {
            let features = self.default_team_features.clone();
            let clock = Arc::clone(&self.clock);
            let quotes = self.quotes.clone();
            registry.register(
                Command::new("notify-user-added-to-organization", move |ctx| {
                    notify_user_added_to_organization(
                        Arc::clone(&organizations),
                        features.clone(),
                        clock(),
                        quotes.clone(),
                        ctx,
                    )
                })
                .public()
                .params(ParamSchema::new([
                    ParamSpec::required("profile-id", ParamKind::Uuid),
                    ParamSpec::required("organization-id", ParamKind::Uuid),
                    ParamSpec::required("role", ParamKind::Str),
                ])),
            );
        }

        if let Some(logos) = self.logos.clone() {
            registry.register(
                Command::new("upload-organization-logo", move |ctx| {
                    upload_organization_logo(Arc::clone(&logos), ctx)
                })
                .params(ParamSchema::new([
                    ParamSpec::required("content", ParamKind::Any),
                    ParamSpec::required("organization-id", ParamKind::Uuid),
                    ParamSpec::optional("previous-id", ParamKind::Uuid),
                ])),
            );
        }

        if let Some(tempfiles) = self.tempfiles.clone() {
            let clock = Arc::clone(&self.clock);
            let public_uri = self.public_uri.clone();
            registry.register(
                Command::new("upload-tempfile", move |ctx| {
                    upload_tempfile(
                        Arc::clone(&tempfiles),
                        public_uri.clone(),
                        Arc::clone(&clock),
                        ctx,
                    )
                })
                .params(ParamSchema::new([ParamSpec::required(
                    "content",
                    ParamKind::Any,
                )])),
            );
        }
    }
}

fn authenticate(
    profiles: Arc<dyn ProfileStore>,
    public_uri: String,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let profile = read_profile(&profiles, profile_id).await?;
        let mut body = profile_summary(&profile, &public_uri);
        body.insert(
            Value::kw("theme"),
            profile.theme.clone().map_or(Value::Nil, Value::str),
        );
        body.insert(
            Value::kw("lang"),
            profile.lang.clone().map_or(Value::Nil, Value::str),
        );
        Ok(CommandResult::ok(Value::Map(body)))
    })
}

fn get_profile_by_id(
    profiles: Arc<dyn ProfileStore>,
    public_uri: String,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let id = ctx
            .param("id")
            .and_then(Value::as_uuid)
            .ok_or_else(|| profile_not_found("id", Value::Nil))?;
        let profile = profiles
            .read(id)
            .await?
            .ok_or_else(|| profile_not_found("id", Value::Uuid(id)))?;
        Ok(CommandResult::ok(Value::Map(profile_summary(
            &profile,
            &public_uri,
        ))))
    })
}

fn get_profile_by_email(
    profiles: Arc<dyn ProfileStore>,
    public_uri: String,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let email = ctx
            .param("email")
            .and_then(Value::as_str)
            .ok_or_else(|| profile_not_found("email", Value::Nil))?;
        let profile = profiles
            .find_by_email(email)
            .await?
            .ok_or_else(|| profile_not_found("email", Value::str(email)))?;
        Ok(CommandResult::ok(Value::Map(profile_summary(
            &profile,
            &public_uri,
        ))))
    })
}

async fn read_profile(
    profiles: &Arc<dyn ProfileStore>,
    profile_id: uuid::Uuid,
) -> Result<AuthProfile, Cause> {
    profiles.read(profile_id).await?.ok_or_else(not_found)
}

fn update_profile_theme(store: Arc<dyn ManagementStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let theme = ctx
            .param("theme")
            .and_then(Value::as_str)
            .ok_or_else(params_validation)?;
        if !matches!(theme, "light" | "dark" | "system") {
            return Err(params_validation());
        }
        store.update_theme(profile_id, theme).await?;
        Ok(CommandResult::empty())
    })
}

fn update_profile_props(
    settings: Arc<dyn ProfileSettingsStore>,
    props_max_size: usize,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let patch = validate_props(ctx.param("props").ok_or_else(params_validation)?)?;
        let props = settings
            .merge_profile_props(profile_id, patch, props_max_size)
            .await?;
        Ok(CommandResult::ok(filter_props(&props)))
    })
}

/// The `team-ids` + `member-ids` schema both non-member invitation commands
/// share.
fn invitation_params() -> ParamSchema {
    ParamSchema::new([
        ParamSpec::required("team-ids", ParamKind::Vec(Box::new(ParamKind::Uuid))),
        ParamSpec::required("member-ids", ParamKind::Vec(Box::new(ParamKind::Uuid))),
    ])
}

fn exists_non_member_invitations(
    store: Arc<dyn ManagementStore>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let team_ids = uuid_vector(&ctx, "team-ids")?;
        let member_ids = uuid_vector(&ctx, "member-ids")?;
        let emails = store.profile_emails(&member_ids).await?;
        let exists = store
            .non_member_invitation_exists(&team_ids, &emails)
            .await?;
        Ok(CommandResult::ok(Value::map([(
            Value::kw("exists"),
            Value::Bool(exists),
        )])))
    })
}

fn delete_non_member_invitations(
    store: Arc<dyn ManagementStore>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let team_ids = uuid_vector(&ctx, "team-ids")?;
        let member_ids = uuid_vector(&ctx, "member-ids")?;
        store
            .delete_non_member_invitations(&team_ids, &member_ids)
            .await?;
        Ok(CommandResult::empty())
    })
}

/// `db/tx-run!` of `teams/create-default-organization-team`: the response
/// is the new team id, not an empty body.
fn notify_user_added_to_organization(
    store: Arc<dyn NitrateOrganizationStore>,
    features: Vec<String>,
    now_ms: i64,
    quotes: Option<Arc<QuoteChecker>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx
            .param("profile-id")
            .and_then(Value::as_uuid)
            .ok_or_else(params_validation)?;
        // Part of the closed schema; the default team itself does not store it.
        ctx.param("organization-id")
            .and_then(Value::as_uuid)
            .ok_or_else(params_validation)?;
        non_blank(&ctx, "role")?;
        if let Some(quotes) = quotes.as_ref() {
            quotes
                .check(QuoteTarget::TeamsPerProfile, &QuoteRequest::new(profile_id))
                .await?;
        }
        let team_id = store
            .create_default_team(profile_id, &features, now_ms)
            .await?;
        Ok(CommandResult::ok(Value::map([(
            Value::kw("id"),
            Value::Uuid(team_id),
        )])))
    })
}

/// `::upload-organization-logo`: check the image type, touch the replaced
/// logo and store the new one in the `organization` bucket.
fn upload_organization_logo(
    store: Arc<dyn OrganizationLogoStore>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        if ctx.profile_id().is_none() {
            return Err(authentication_required());
        }
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let previous_id = match ctx.param("previous-id") {
            None | Some(Value::Nil) => None,
            Some(Value::Uuid(id)) => Some(*id),
            Some(_) => return Err(params_validation()),
        };
        let upload = parse_thumbnail_upload(ctx.param("content"))?;
        if !IMAGE_TYPES.contains(&upload.mtype.as_str()) {
            return Err(cause(
                "validation",
                "media-type-not-allowed",
                Some("the uploaded media type is not allowed"),
            ));
        }
        if let Some(previous_id) = previous_id {
            store
                .touch_object(previous_id)
                .await
                .map_err(logo_write_failed)?;
        }
        let id = store
            .put_organization_logo(upload.bytes, &upload.mtype, organization_id)
            .await
            .map_err(logo_write_failed)?;
        Ok(CommandResult::ok(Value::map([(
            Value::kw("id"),
            Value::Uuid(id),
        )])))
    })
}

/// `sto/put-object!` failures of the logo upload.
fn logo_write_failed(error: String) -> Cause {
    cause(
        "internal",
        "storage-write-failed",
        Some(&format!(
            "the organization logo could not be stored: {error}"
        )),
    )
}

/// `::upload-tempfile`: check the temporary-file type and store the upload in
/// the `tempfile` bucket for ten minutes.
fn upload_tempfile(
    store: Arc<dyn TempfileStore>,
    public_uri: String,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let upload = parse_thumbnail_upload(ctx.param("content"))?;
        if !TEMPFILE_TYPES.contains(&upload.mtype.as_str()) {
            return Err(cause(
                "validation",
                "media-type-not-allowed",
                Some("the uploaded media type is not allowed"),
            ));
        }
        let touched_at_ms = (clock)().saturating_add(TEMPFILE_TTL_MS);
        let id = store
            .put_tempfile(upload.bytes, &upload.mtype, profile_id, touched_at_ms)
            .await
            .map_err(|error| {
                cause(
                    "internal",
                    "storage-write-failed",
                    Some(&format!("the temporary file could not be stored: {error}")),
                )
            })?;
        let uri = format!("{}/assets/by-id/{id}", public_uri.trim_end_matches('/'));
        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(id)),
            (Value::kw("uri"), Value::str(uri)),
        ])))
    })
}

/// `cm/tempfile-types`: the image types plus PDF and ZIP.
const TEMPFILE_TYPES: [&str; 7] = [
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/gif",
    "image/svg+xml",
    "application/pdf",
    "application/zip",
];

/// `::sm/text`: a trimmed, non-blank string.
fn non_blank(ctx: &CommandContext, name: &str) -> Result<String, Cause> {
    let Some(raw) = ctx.param(name).and_then(Value::as_str) else {
        return Err(params_validation());
    };
    let value = raw.trim();
    if value.is_empty() {
        return Err(params_validation());
    }
    Ok(value.to_owned())
}

fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

fn get_teams_summary(store: Arc<dyn ManagementStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let ids = uuid_list(ctx.param("ids"));
        if ids.is_empty() {
            return Ok(CommandResult::ok(teams_summary_value(&[], 0)));
        }
        let teams = store.teams_summary(&ids).await?;
        let num_files = store.teams_files_count(&ids).await?;
        Ok(CommandResult::ok(teams_summary_value(&teams, num_files)))
    })
}

fn get_managed_profiles(store: Arc<dyn ManagementStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let profiles = store.managed_profiles(profile_id).await?;
        let entries: Vec<Value> = profiles
            .iter()
            .map(|profile| {
                Value::map([
                    (Value::kw("id"), Value::Uuid(profile.id)),
                    (Value::kw("name"), Value::str(profile.name.clone())),
                    (Value::kw("email"), Value::str(profile.email.clone())),
                ])
            })
            .collect();
        Ok(CommandResult::ok(Value::List(entries)))
    })
}

fn get_organization_member_team_counts(
    store: Arc<dyn ManagementStore>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let team_ids = uuid_list(ctx.param("team-ids"));
        if team_ids.is_empty() {
            return Ok(CommandResult::ok(Value::List(Vec::new())));
        }
        let counts = store.organization_member_team_counts(&team_ids).await?;
        let entries: Vec<Value> = counts
            .iter()
            .map(|count| {
                Value::map([
                    (Value::kw("profile-id"), Value::Uuid(count.profile_id)),
                    (Value::kw("team-count"), Value::Integer(count.team_count)),
                ])
            })
            .collect();
        Ok(CommandResult::ok(Value::List(entries)))
    })
}

/// `(cond (uuid? ids) [ids] (and (vector? ids) (every? uuid? ids)) ids
///        :else [])`.
fn uuid_list(value: Option<&Value>) -> Vec<Uuid> {
    match value {
        Some(Value::Uuid(id)) => vec![*id],
        Some(value) => value
            .items()
            .map(|items| items.into_iter().filter_map(Value::as_uuid).collect())
            .unwrap_or_default(),
        None => Vec::new(),
    }
}

/// `[:vector ::sm/uuid]`: every item must be a uuid.
fn uuid_vector(ctx: &CommandContext, name: &str) -> Result<Vec<Uuid>, Cause> {
    let Some(items) = ctx.param(name).and_then(Value::items) else {
        return Err(params_validation());
    };
    items
        .into_iter()
        .map(|item| item.as_uuid().ok_or_else(params_validation))
        .collect()
}

fn teams_summary_value(teams: &[TeamSummary], num_files: i64) -> Value {
    let teams: Vec<Value> = teams
        .iter()
        .map(|team| {
            Value::map([
                (Value::kw("id"), Value::Uuid(team.id)),
                (Value::kw("name"), Value::str(team.name.clone())),
                (Value::kw("is-default"), Value::Bool(team.is_default)),
            ])
        })
        .collect();
    Value::map([
        (Value::kw("teams"), Value::List(teams)),
        (Value::kw("num-files"), Value::Integer(num_files)),
    ])
}

fn version_value(version: &config::Version) -> Value {
    let field = |value: &Option<String>| value.clone().map_or(Value::Nil, Value::str);
    Value::map([
        (Value::kw("full"), field(&version.full)),
        (Value::kw("branch"), field(&version.branch)),
        (Value::kw("base"), field(&version.base)),
        (Value::kw("main"), field(&version.main)),
        (Value::kw("major"), field(&version.major)),
        (Value::kw("minor"), field(&version.minor)),
        (Value::kw("patch"), field(&version.patch)),
        (Value::kw("modifier"), field(&version.modifier)),
        (Value::kw("commit"), field(&version.commit)),
        (Value::kw("commit-hash"), field(&version.commit_hash)),
    ])
}

/// `profile-to-map` of `app.rpc.management.nitrate`.
fn profile_summary(profile: &AuthProfile, public_uri: &str) -> Map {
    let mut body = Map::new();
    body.insert(Value::kw("id"), Value::Uuid(profile.id));
    body.insert(Value::kw("name"), Value::str(profile.fullname.clone()));
    body.insert(Value::kw("email"), Value::str(profile.email.clone()));
    body.insert(
        Value::kw("created-at"),
        Value::Instant(profile.created_at_ms),
    );
    body.insert(
        Value::kw("photo-url"),
        profile.photo_id.map_or(Value::Nil, |id| {
            Value::str(format!("{public_uri}/assets/by-id/{id}"))
        }),
    );
    body
}

fn profile_not_found(field: &str, value: Value) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("not-found")),
        (Value::kw("code"), Value::kw("profile-not-found")),
        (Value::kw("hint"), Value::str("profile does not exist")),
        (Value::kw(field), value),
    ]))
}
