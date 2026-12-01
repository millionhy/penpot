//! Management API reads (M122).
//!
//! Ports the first read commands of `app.rpc.management.nitrate`:
//! `authenticate`, `get-profile-by-id`, `get-profile-by-email` and
//! `get-air-gapped`. The module is only reachable through
//! `/api/management/methods/<name>`, which the router gates on the
//! `x-shared-key` header, and the wiring registers it only when the
//! `admin-console` flag is on, like `resolve-management-methods`.
//!
//! `authenticate` returns the short profile summary the admin console
//! reads on every page: id, name, email, created-at, photo-url, theme
//! and lang. The two profile lookups return the same summary without the
//! theme and lang fields.

use std::sync::Arc;

use config::FlagSet;
use errors::Cause;
use transit::{Map, Value};

use super::authentication_required;
use crate::commands::auth::{AuthProfile, ProfileStore};
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

/// `get-air-gapped` reads this dynamic flag.
const AIR_GAPPED_FLAG: &str = "air-gapped-conf";

/// The management reads that do not touch Nitrate.
#[derive(Clone)]
pub struct ManagementCommands {
    profiles: Arc<dyn ProfileStore>,
    public_uri: String,
    flags: FlagSet,
}

impl ManagementCommands {
    #[must_use]
    pub fn new(
        profiles: Arc<dyn ProfileStore>,
        public_uri: impl Into<String>,
        flags: FlagSet,
    ) -> Self {
        Self {
            profiles,
            public_uri: public_uri.into(),
            flags,
        }
    }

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
    profiles
        .read(profile_id)
        .await?
        .ok_or_else(|| profile_not_found("id", Value::Uuid(profile_id)))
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
