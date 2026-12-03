//! Settings profile writes (M25).
//!
//! Ports `update-profile`, `update-profile-password`,
//! `update-profile-notifications` and `update-profile-props` from
//! `app.rpc.commands.profile`. The commands keep password verification and
//! props coercion in this crate; the PostgreSQL adapter runs the row locks,
//! updates and session cleanup in one transaction.
//!
//! `update-profile-password` also queues the `password-changed` notice inside
//! the same store transaction as the hash update.
//!
//! M89 adds `update-profile-photo` and `delete-profile-photo`. The upload is
//! decoded, cropped to the 256x256 avatar and stored in the `profile` bucket;
//! only the resulting object id reaches PostgreSQL.
//!
//! M103 adds `delete-profile`: owned teams that still have other members block
//! the deletion with `validation/owner-teams-with-people`; otherwise the row
//! is soft deleted, `delete-object` is queued and every session is dropped.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::{Map, Value};
use uuid::Uuid;

use crate::auth::Clock;
use crate::climit::command_limits;
use crate::commands::auth::{filter_props, profile_audit_props, profile_map, AuthProfile};
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::files::{parse_thumbnail_upload, validate_media_size, DEFAULT_MEDIA_MAX_FILE_SIZE};
use super::{authentication_required, cause, params_validation, password_changed_mail};

/// One `sql:owned-teams` row: the team and the count of other members.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedTeamParticipants {
    pub id: Uuid,
    pub participants: i64,
}

/// One `sql:get-subscription-editors` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionEditor {
    pub id: Uuid,
    pub name: String,
    pub email: String,
}

/// `default-props-max-size`: 2 MiB.
pub const DEFAULT_PROPS_MAX_SIZE: usize = 2 * 1024 * 1024;

/// `schema:update-profile` bounds.
pub const FULLNAME_MAX: usize = 250;
pub const LANG_MAX: usize = 8;
pub const THEME_MAX: usize = 250;

/// `schema:update-profile-password` bounds.
pub const PASSWORD_MAX: usize = 500;

/// `media.v/validate-media-type!` set of `update-profile-photo`.
pub const PROFILE_PHOTO_TYPES: &[&str] = &["image/jpeg", "image/png", "image/webp"];

/// The profile identity needed after a successful password change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordChange {
    pub email: String,
    pub fullname: String,
}

/// Renders the `password-changed` mail from the identity the store reads
/// while it holds the profile row lock.
pub type PasswordChangedMail<'a> = &'a (dyn Fn(&str, &str) -> Value + Send + Sync);

/// Stores the rendered profile avatar in the `profile` bucket.
#[async_trait]
pub trait ProfileMediaStore: Send + Sync {
    /// Store one JPEG avatar and return its storage object id.
    async fn put_profile_photo(&self, content: Vec<u8>) -> Result<Uuid, String>;
}

/// Profile writes. Each method owns the transaction it needs.
#[async_trait]
pub trait ProfileSettingsStore: Send + Sync {
    /// Lock the profile, apply these fields and return the effective row.
    ///
    /// `None` for `lang` or `theme` means the request omitted the field, so
    /// the stored value stays unchanged.
    async fn update_profile(
        &self,
        profile_id: Uuid,
        fullname: &str,
        lang: Option<String>,
        theme: Option<String>,
    ) -> Result<AuthProfile, Cause>;

    /// Lock the profile, merge `patch` into its props and enforce `max_size`.
    async fn merge_profile_props(
        &self,
        profile_id: Uuid,
        patch: Value,
        max_size: usize,
    ) -> Result<Value, Cause>;

    /// Verify the old password, validate the new one, update the hash and
    /// delete every other session for this profile.
    async fn change_password(
        &self,
        profile_id: Uuid,
        old_password: Option<&str>,
        new_password: &str,
        current_auth_session: Option<Uuid>,
        mail: PasswordChangedMail<'_>,
        queue: &str,
        now_ms: i64,
    ) -> Result<PasswordChange, Cause>;

    /// Lock the profile, touch the previous photo object and store the new
    /// `photo_id`; `None` clears it.
    async fn set_profile_photo(
        &self,
        profile_id: Uuid,
        photo_id: Option<Uuid>,
    ) -> Result<(), Cause>;

    /// `sql:owned-teams`: live teams the profile owns, with the number of
    /// other members.
    async fn owned_teams(&self, profile_id: Uuid) -> Result<Vec<OwnedTeamParticipants>, Cause>;

    /// `sql:get-subscription-editors`: distinct editors in the teams the
    /// profile owns.
    async fn subscription_editors(
        &self,
        profile_id: Uuid,
    ) -> Result<Vec<SubscriptionEditor>, Cause>;

    /// Soft delete the profile, queue `delete-object` and drop every session.
    async fn delete_profile(
        &self,
        profile_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause>;
}

/// Registers the profile settings and photo writes.
pub struct ProfileCommands {
    pub store: Arc<dyn ProfileSettingsStore>,
    pub props_max_size: usize,
    public_uri: String,
    queue: String,
    clock: Clock,
    media: Option<Arc<dyn ProfileMediaStore>>,
    media_max_file_size: usize,
    cookie: Option<session::CookiePolicy>,
}

impl ProfileCommands {
    #[must_use]
    pub fn new(
        store: Arc<dyn ProfileSettingsStore>,
        props_max_size: usize,
        public_uri: &str,
        tenant: &str,
    ) -> Self {
        Self {
            store,
            props_max_size,
            public_uri: public_uri.trim_end_matches('/').to_owned(),
            queue: format!("{tenant}:default"),
            clock: Arc::new(system_now_ms),
            media: None,
            media_max_file_size: DEFAULT_MEDIA_MAX_FILE_SIZE,
            cookie: None,
        }
    }

    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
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

    /// Attach the cookie policy `delete-profile` uses to clear the session
    /// cookie it just revoked.
    #[must_use]
    pub fn with_cookie(mut self, cookie: session::CookiePolicy) -> Self {
        self.cookie = Some(cookie);
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("update-profile", move |ctx| {
                update_profile(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("fullname", ParamKind::Str),
                ParamSpec::optional("lang", ParamKind::Str),
                ParamSpec::optional("theme", ParamKind::Str),
            ])),
        );

        let store = Arc::clone(&self.store);
        let public_uri = self.public_uri.clone();
        let queue = self.queue.clone();
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("update-profile-password", move |ctx| {
                update_profile_password(
                    Arc::clone(&store),
                    public_uri.clone(),
                    queue.clone(),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("password", ParamKind::Str),
                ParamSpec::optional("old-password", ParamKind::Str),
            ]))
            .climits(command_limits("update-profile-password")),
        );

        let store = Arc::clone(&self.store);
        let props_max_size = self.props_max_size;
        registry.register(
            Command::new("update-profile-notifications", move |ctx| {
                update_profile_notifications(Arc::clone(&store), props_max_size, ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("dashboard-comments", ParamKind::Any),
                ParamSpec::required("email-comments", ParamKind::Any),
                ParamSpec::required("email-invites", ParamKind::Any),
            ]))
            .climits(command_limits("update-profile-notifications")),
        );

        let store = Arc::clone(&self.store);
        let props_max_size = self.props_max_size;
        registry.register(
            Command::new("update-profile-props", move |ctx| {
                update_profile_props(Arc::clone(&store), props_max_size, ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "props",
                ParamKind::Any,
            )])),
        );

        let store = Arc::clone(&self.store);
        let media = self.media.clone();
        let media_max_file_size = self.media_max_file_size;
        registry.register(
            Command::new("update-profile-photo", move |ctx| {
                update_profile_photo(Arc::clone(&store), media.clone(), media_max_file_size, ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "file",
                ParamKind::Any,
            )]))
            .climits(command_limits("update-profile-photo")),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("delete-profile-photo", move |ctx| {
                delete_profile_photo(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([])),
        );

        let store = Arc::clone(&self.store);
        let cookie = self.cookie.clone();
        let queue = self.queue.clone();
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("delete-profile", move |ctx| {
                delete_profile(
                    Arc::clone(&store),
                    cookie.clone(),
                    queue.clone(),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-subscription-usage", move |ctx| {
                get_subscription_usage(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([])),
        );
    }
}

fn get_subscription_usage(
    store: Arc<dyn ProfileSettingsStore>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let editors = store.subscription_editors(profile_id).await?;
        let items: Vec<Value> = editors
            .iter()
            .map(|editor| {
                Value::map([
                    (Value::kw("id"), Value::Uuid(editor.id)),
                    (Value::kw("name"), Value::str(editor.name.clone())),
                    (Value::kw("email"), Value::str(editor.email.clone())),
                ])
            })
            .collect();
        Ok(CommandResult::ok(Value::map([(
            Value::kw("editors"),
            Value::vector(items),
        )])))
    })
}

fn update_profile(store: Arc<dyn ProfileSettingsStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let fullname = required_trimmed_word(&ctx, "fullname", FULLNAME_MAX)?;
        let lang = optional_string(&ctx, "lang", LANG_MAX)?;
        let theme = optional_string(&ctx, "theme", THEME_MAX)?;
        let profile = store
            .update_profile(profile_id, &fullname, lang, theme)
            .await?;
        Ok(profile_result(&profile).with_props(profile_audit_props(&profile)))
    })
}

fn update_profile_password(
    store: Arc<dyn ProfileSettingsStore>,
    public_uri: String,
    queue: String,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let new_password = required_word(&ctx, "password", PASSWORD_MAX)?;
        let old_password = optional_word(&ctx, "old-password", PASSWORD_MAX)?;
        let now_ms = (clock)();
        let mail =
            |email: &str, fullname: &str| password_changed_mail(&public_uri, email, fullname);
        store
            .change_password(
                profile_id,
                old_password.as_deref(),
                &new_password,
                ctx.identity.auth_session_id,
                &mail,
                &queue,
                now_ms,
            )
            .await?;
        Ok(CommandResult::empty())
    })
}

fn update_profile_photo(
    store: Arc<dyn ProfileSettingsStore>,
    media: Option<Arc<dyn ProfileMediaStore>>,
    media_max_file_size: usize,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let upload = parse_thumbnail_upload(ctx.param("file"))?;
        if !PROFILE_PHOTO_TYPES.contains(&upload.mtype.as_str()) {
            return Err(cause(
                "validation",
                "media-type-not-allowed",
                Some("the uploaded media type is not allowed"),
            ));
        }
        validate_media_size(&upload, media_max_file_size)?;
        let Some(media) = media else {
            return Err(cause(
                "restriction",
                "media-storage-unsupported",
                Some("profile photo storage is not configured"),
            ));
        };
        let thumbnail = crate::media::profile_thumbnail(&upload.bytes, &upload.mtype)?;
        let photo_id = media.put_profile_photo(thumbnail).await.map_err(|_| {
            cause(
                "internal",
                "media-storage-write-failed",
                Some("the profile photo could not be stored"),
            )
        })?;
        store.set_profile_photo(profile_id, Some(photo_id)).await?;
        Ok(CommandResult::empty())
    })
}

fn delete_profile_photo(
    store: Arc<dyn ProfileSettingsStore>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        store.set_profile_photo(profile_id, None).await?;
        Ok(CommandResult::empty())
    })
}

fn delete_profile(
    store: Arc<dyn ProfileSettingsStore>,
    cookie: Option<session::CookiePolicy>,
    queue: String,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let teams = store.owned_teams(profile_id).await?;
        if teams.iter().any(|team| team.participants > 0) {
            return Err(owner_teams_with_people(&teams));
        }

        let now_ms = (clock)();
        store
            .delete_profile(profile_id, now_ms, now_ms, &queue)
            .await?;

        let result = CommandResult::empty();
        match cookie {
            Some(cookie) => {
                let clear = cookie
                    .clear()
                    .to_header_value()
                    .map_err(|_| cause("internal", "cookie-rendering", None))?;
                Ok(result.with_header("set-cookie", clear))
            }
            None => Ok(result),
        }
    })
}

fn update_profile_notifications(
    store: Arc<dyn ProfileSettingsStore>,
    props_max_size: usize,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let notifications = notifications_value(&ctx)?;
        let patch = Value::map([(Value::kw("notifications"), notifications)]);
        store
            .merge_profile_props(profile_id, patch, props_max_size)
            .await?;
        Ok(CommandResult::empty())
    })
}

fn update_profile_props(
    store: Arc<dyn ProfileSettingsStore>,
    props_max_size: usize,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let patch = validate_props(ctx.param("props").ok_or_else(params_validation)?)?;
        let props = store
            .merge_profile_props(profile_id, patch, props_max_size)
            .await?;
        Ok(CommandResult::ok(filter_props(&props)))
    })
}

fn profile_result(profile: &AuthProfile) -> CommandResult {
    let mut body = profile_map(profile);
    body.insert(Value::kw("subscription"), Value::Nil);
    let entries = body
        .into_entries()
        .into_iter()
        .filter(|(_, value)| !value.is_nil())
        .collect::<Vec<_>>();
    CommandResult::ok(Value::map(entries))
}

fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// `::sm/word-string`: nonblank, `count` at most `max`. The value keeps its
/// whitespace; only `fullname` gets trimmed after the schema check.
fn required_word(ctx: &CommandContext, name: &str, max: usize) -> Result<String, Cause> {
    let Some(raw) = ctx.param(name).and_then(Value::as_str) else {
        return Err(params_validation());
    };
    if raw.trim().is_empty() || utf16_len(raw) > max {
        return Err(params_validation());
    }
    Ok(raw.to_owned())
}

fn required_trimmed_word(ctx: &CommandContext, name: &str, max: usize) -> Result<String, Cause> {
    required_word(ctx, name, max).map(|raw| raw.trim().to_owned())
}

fn optional_word(ctx: &CommandContext, name: &str, max: usize) -> Result<Option<String>, Cause> {
    let Some(value) = ctx.param(name) else {
        return Ok(None);
    };
    // `[:maybe ::sm/word-string]`: an explicit null means "no old password".
    if matches!(value, Value::Nil) {
        return Ok(None);
    }
    let Some(raw) = value.as_str() else {
        return Err(params_validation());
    };
    if raw.trim().is_empty() || utf16_len(raw) > max {
        return Err(params_validation());
    }
    Ok(Some(raw.to_owned()))
}

fn optional_string(ctx: &CommandContext, name: &str, max: usize) -> Result<Option<String>, Cause> {
    let Some(value) = ctx.param(name) else {
        return Ok(None);
    };
    let Some(raw) = value.as_str() else {
        return Err(params_validation());
    };
    if utf16_len(raw) > max {
        return Err(params_validation());
    }
    Ok(Some(raw.trim().to_owned()))
}

fn notifications_value(ctx: &CommandContext) -> Result<Value, Cause> {
    let dashboard = notification_setting(ctx, "dashboard-comments", &["all", "partial", "none"])?;
    let email_comments = notification_setting(ctx, "email-comments", &["all", "partial", "none"])?;
    let email_invites = notification_setting(ctx, "email-invites", &["all", "none"])?;
    Ok(Value::map([
        (Value::kw("dashboard-comments"), dashboard),
        (Value::kw("email-comments"), email_comments),
        (Value::kw("email-invites"), email_invites),
    ]))
}

fn notification_setting(
    ctx: &CommandContext,
    name: &str,
    allowed: &[&str],
) -> Result<Value, Cause> {
    let value = ctx.param(name).ok_or_else(params_validation)?;
    let name = keyword_name(value)
        .filter(|name| allowed.contains(name))
        .ok_or_else(params_validation)?;
    Ok(Value::kw(name.to_owned()))
}

/// Closed `schema:props-writeable`, returning keyword keys and enum values.
///
/// # Errors
///
/// `params-validation` for a key or value the closed schema rejects.
pub fn validate_props(value: &Value) -> Result<Value, Cause> {
    let Some(map) = value.as_map() else {
        return Err(params_validation());
    };
    let mut out = Map::new();
    for (key, value) in map.iter() {
        let Some(name) = key.as_keyword() else {
            return Err(params_validation());
        };
        let normalized = match name {
            "renderer" => enum_value(value, &["svg", "wasm"])?,
            "mcp-enabled"
            | "newsletter-updates"
            | "newsletter-news"
            | "onboarding-viewed"
            | "onboarding-questions-answered"
            | "nitrate-onboarding-viewed"
            | "v2-info-shown"
            | "workspace-visited" => {
                if matches!(value, Value::Bool(_)) {
                    value.clone()
                } else {
                    return Err(params_validation());
                }
            }
            "onboarding-team-id" => {
                if matches!(value, Value::Uuid(_)) {
                    value.clone()
                } else {
                    return Err(params_validation());
                }
            }
            "onboarding-questions" => keyword_string_map(value)?,
            "release-notes-viewed" => {
                let Some(text) = value.as_str() else {
                    return Err(params_validation());
                };
                if text.trim().is_empty() || utf16_len(text) > 100 {
                    return Err(params_validation());
                }
                value.clone()
            }
            "notifications" => nested_notifications(value)?,
            "custom-shortcuts" => custom_shortcuts(value)?,
            "nudge" => nudge(value)?,
            // `system-managed-props` plus every key outside the closed schema.
            _ => return Err(params_validation()),
        };
        out.insert(Value::kw(name.to_owned()), normalized);
    }
    Ok(Value::Map(out))
}

fn nested_notifications(value: &Value) -> Result<Value, Cause> {
    let Some(map) = value.as_map() else {
        return Err(params_validation());
    };
    if map.len() != 3 {
        return Err(params_validation());
    }
    let dashboard = closed_setting(map, "dashboard-comments", &["all", "partial", "none"])?;
    let email_comments = closed_setting(map, "email-comments", &["all", "partial", "none"])?;
    let email_invites = closed_setting(map, "email-invites", &["all", "none"])?;
    if map.iter().any(|(key, _)| {
        !matches!(
            key.as_keyword(),
            Some("dashboard-comments" | "email-comments" | "email-invites")
        )
    }) {
        return Err(params_validation());
    }
    Ok(Value::map([
        (Value::kw("dashboard-comments"), dashboard),
        (Value::kw("email-comments"), email_comments),
        (Value::kw("email-invites"), email_invites),
    ]))
}

fn closed_setting(map: &Map, name: &str, allowed: &[&str]) -> Result<Value, Cause> {
    let value = map.get_kw(name).ok_or_else(params_validation)?;
    enum_value(value, allowed)
}

fn enum_value(value: &Value, allowed: &[&str]) -> Result<Value, Cause> {
    let name = keyword_name(value)
        .filter(|name| allowed.contains(name))
        .ok_or_else(params_validation)?;
    Ok(Value::kw(name.to_owned()))
}

fn keyword_name(value: &Value) -> Option<&str> {
    value.as_keyword().or_else(|| value.as_str())
}

fn keyword_string_map(value: &Value) -> Result<Value, Cause> {
    let Some(map) = value.as_map() else {
        return Err(params_validation());
    };
    let mut out = Map::new();
    for (key, value) in map.iter() {
        let Some(key) = key.as_keyword() else {
            return Err(params_validation());
        };
        let Some(value) = value.as_str() else {
            return Err(params_validation());
        };
        out.insert(Value::kw(key.to_owned()), Value::str(value.to_owned()));
    }
    Ok(Value::Map(out))
}

fn custom_shortcuts(value: &Value) -> Result<Value, Cause> {
    let Some(map) = value.as_map() else {
        return Err(params_validation());
    };
    let mut out = Map::new();
    for (key, value) in map.iter() {
        let Some(key) = key.as_keyword() else {
            return Err(params_validation());
        };
        out.insert(Value::kw(key.to_owned()), keyword_string_map(value)?);
    }
    Ok(Value::Map(out))
}

fn nudge(value: &Value) -> Result<Value, Cause> {
    let Some(map) = value.as_map() else {
        return Err(params_validation());
    };
    let mut out = Map::new();
    for (key, value) in map.iter() {
        let Some(key @ ("big" | "small")) = key.as_keyword() else {
            return Err(params_validation());
        };
        if !matches!(value, Value::Integer(_) | Value::Double(_)) {
            return Err(params_validation());
        }
        out.insert(Value::kw(key.to_owned()), value.clone());
    }
    Ok(Value::Map(out))
}

/// Merge one validated props patch into the stored map.
///
/// The write side drops system-managed keys, ignores namespaced keys and
/// removes a key when the patch value is nil, matching `update-profile-props`.
///
/// # Errors
///
/// `params-validation` for a non-map patch and `props-too-large` when the
/// merged map exceeds `max_size` serialized bytes.
pub fn merge_profile_props(
    existing: &Value,
    patch: &Value,
    max_size: usize,
) -> Result<Value, Cause> {
    let Some(patch) = patch.as_map() else {
        return Err(params_validation());
    };
    let mut merged = existing.as_map().cloned().unwrap_or_default();
    for (key, value) in patch.iter() {
        let Some(name) = key.as_keyword() else {
            continue;
        };
        if matches!(name, "plugins" | "subscription") || name.contains('/') {
            continue;
        }
        let key = Value::kw(name.to_owned());
        if value.is_nil() {
            merged.remove(&key);
        } else {
            merged.insert(key, value.clone());
        }
    }
    let merged = Value::Map(merged);
    if transit::encode_verbose(&merged).len() > max_size {
        return Err(props_too_large());
    }
    Ok(merged)
}

/// `validate-password!` followed by `update-profile-password!`.
///
/// Runs after the old password has been accepted and before hashing.
///
/// # Errors
///
/// `email-as-password` or `weak-password` with the translation keys under
/// `details`.
pub fn validate_new_password(email: &str, password: &str) -> Result<(), Cause> {
    if email.to_lowercase() == password.to_lowercase() {
        return Err(email_as_password());
    }
    validate_password_strength(password)
}

/// `app.auth.passwords/validate-password`: the strength rules alone.
///
/// The password-recovery flow calls this without the email comparison that
/// `update-profile-password` adds before it.
///
/// # Errors
///
/// `weak-password` with the translation keys under `details`.
pub fn validate_password_strength(password: &str) -> Result<(), Cause> {
    if utf16_len(password) < 8 {
        return Err(weak_password(&["errors.weak-password.too-short"]));
    }

    let mut details = Vec::new();
    // Passay's `EnglishCharacterData` classes are ASCII.
    if !password.chars().any(|ch| ch.is_ascii_lowercase()) {
        details.push("errors.weak-password.insufficient-lowercase");
    }
    if !password.chars().any(|ch| ch.is_ascii_uppercase()) {
        details.push("errors.weak-password.insufficient-uppercase");
    }
    if !password.chars().any(|ch| ch.is_ascii_digit()) {
        details.push("errors.weak-password.insufficient-digits");
    }
    if !password.chars().any(|ch| ch.is_ascii_punctuation()) {
        details.push("errors.weak-password.insufficient-special");
    }
    if details.is_empty() {
        Ok(())
    } else {
        Err(weak_password(&details))
    }
}

/// `validation/old-password-not-match`.
#[must_use]
pub fn old_password_not_match() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("old-password-not-match")),
    ]))
}

/// `validation/props-too-large`.
#[must_use]
pub fn props_too_large() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("props-too-large")),
        (
            Value::kw("hint"),
            Value::str("profile props exceed maximum size"),
        ),
    ]))
}

/// `validation/owner-teams-with-people`: every owned team id travels in
/// `context.teams`, matching the Clojure delete-account response.
#[must_use]
pub fn owner_teams_with_people(teams: &[OwnedTeamParticipants]) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("owner-teams-with-people")),
        (
            Value::kw("hint"),
            Value::str("The user need to transfer ownership of owned teams."),
        ),
        (
            Value::kw("context"),
            Value::map([(
                Value::kw("teams"),
                Value::vector(teams.iter().map(|team| Value::Uuid(team.id))),
            )]),
        ),
    ]))
}

fn email_as_password() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("email-as-password")),
        (
            Value::kw("hint"),
            Value::str("you can't use your email as password"),
        ),
    ]))
}

fn weak_password(details: &[&str]) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("weak-password")),
        (
            Value::kw("hint"),
            Value::str(
                "password must contain at least 1 lowercase letter, 1 uppercase letter, \
                 1 digit, and 1 special character",
            ),
        ),
        (
            Value::kw("details"),
            Value::vector(details.iter().map(|detail| Value::str(*detail))),
        ),
    ]))
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_validation_uses_the_frontend_translation_keys() {
        let cause = validate_new_password("user@example.com", "short").unwrap_err();
        let data = cause.data().and_then(Value::as_map).expect("ex-data");
        assert_eq!(
            data.get_kw("code").and_then(Value::as_keyword),
            Some("weak-password")
        );
        assert_eq!(
            data.get_kw("details").and_then(Value::items),
            Some(vec![&Value::str("errors.weak-password.too-short")])
        );

        let cause = validate_new_password("user@example.com", "user@example.com").unwrap_err();
        let data = cause.data().and_then(Value::as_map).expect("ex-data");
        assert_eq!(
            data.get_kw("code").and_then(Value::as_keyword),
            Some("email-as-password")
        );
    }

    #[test]
    fn props_merge_preserves_system_keys_and_removes_nil_values() {
        let existing = Value::map([
            (Value::kw("plugins"), Value::str("keep")),
            (Value::kw("renderer"), Value::kw("svg")),
            (Value::kw("workspace-visited"), Value::Bool(true)),
        ]);
        let patch = Value::map([
            (Value::kw("renderer"), Value::kw("wasm")),
            (Value::kw("workspace-visited"), Value::Nil),
            (Value::kw("mcp-enabled"), Value::Bool(true)),
        ]);
        let merged = merge_profile_props(&existing, &patch, 4096).expect("merge");
        assert_eq!(
            merged.get_kw("plugins").and_then(Value::as_str),
            Some("keep")
        );
        assert_eq!(
            merged.get_kw("renderer").and_then(Value::as_keyword),
            Some("wasm")
        );
        assert_eq!(merged.get_kw("workspace-visited"), None);
        assert_eq!(merged.get_kw("mcp-enabled"), Some(&Value::Bool(true)));
    }

    #[test]
    fn props_validation_is_closed_and_normalizes_enums() {
        let props = Value::map([
            (Value::kw("renderer"), Value::str("wasm")),
            (
                Value::kw("nudge"),
                Value::map([
                    (Value::kw("big"), Value::Integer(20)),
                    (Value::kw("small"), Value::Double(0.5)),
                ]),
            ),
        ]);
        let props = validate_props(&props).expect("valid props");
        assert_eq!(
            props.get_kw("renderer").and_then(Value::as_keyword),
            Some("wasm")
        );

        for invalid in [
            Value::map([(Value::kw("plugins"), Value::map([]))]),
            Value::map([(Value::kw("subscription"), Value::map([]))]),
            Value::map([(Value::kw("unknown"), Value::Bool(true))]),
            Value::map([(Value::str("renderer"), Value::str("wasm"))]),
            Value::map([(
                Value::kw("nudge"),
                Value::map([(Value::kw("big"), Value::str("ten"))]),
            )]),
        ] {
            assert!(validate_props(&invalid).is_err());
        }
    }
}
