//! Access tokens and MCP keys (M26).
//!
//! Ports `get-access-tokens`, `get-current-mcp-token`, `create-access-token`
//! and `delete-access-token` from `app.rpc.commands.access-token`. The command
//! layer validates the name and duration, mints the JWE, and decides which
//! row fields the frontend may see; the PostgreSQL adapter owns the
//! transaction that inserts the row and removes the previous MCP key.
//!
//! `type` is `nil` for a personal token and `"mcp"` for the single MCP key
//! per profile. MCP keys use `urn:penpot:mcp-token` as the issuer and keep
//! their clear token in list responses; personal tokens hide it after
//! creation. The `access-tokens-per-profile` quote runs when
//! [`AccessTokenCommands`] is given a checker.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use errors::Cause;
use session::SessionClaims;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::quotes::{QuoteChecker, QuoteRequest, QuoteTarget};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::{authentication_required, params_validation};

/// `:iss` of a personal access token (`app.http.access-token`).
pub const ACCESS_TOKEN_ISSUER: &str = "access-token";
/// `:iss` of an MCP key (`create-access-token`).
pub const MCP_TOKEN_ISSUER: &str = "urn:penpot:mcp-token";
/// `type` value of the single MCP key per profile.
pub const MCP_TOKEN_TYPE: &str = "mcp";
/// `[:string {:min 1 :max 250}]` of the create schema.
pub const NAME_MAX: usize = 250;

/// One `access_token` row after timestamps became Unix milliseconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessTokenRow {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub name: String,
    /// The JWE stored in `access_token.token`.
    pub token: String,
    /// `access_token.type`; `None` for a personal token.
    pub token_type: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    /// `None` never expires.
    pub expires_at_ms: Option<i64>,
}

/// Input of one insert. The command mints `token` before the transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAccessToken {
    pub id: Uuid,
    pub profile_id: Uuid,
    pub name: String,
    pub token: String,
    pub token_type: Option<String>,
    pub created_at_ms: i64,
    pub expires_at_ms: Option<i64>,
}

/// Access-token reads and writes. Each write owns its transaction.
#[async_trait]
pub trait AccessTokenSettingsStore: Send + Sync {
    /// Rows for a profile, ordered by `expires_at` then `created_at`.
    async fn list_tokens(&self, profile_id: Uuid) -> Result<Vec<AccessTokenRow>, Cause>;

    /// Insert one row and, for `type = "mcp"`, delete the profile's other
    /// MCP rows in the same transaction.
    async fn create_token(&self, token: NewAccessToken) -> Result<AccessTokenRow, Cause>;

    /// Delete by `(id, profile_id)`. A missing row is not an error.
    async fn delete_token(&self, profile_id: Uuid, id: Uuid) -> Result<(), Cause>;
}

/// Registers the three integrations commands.
pub struct AccessTokenCommands {
    store: Arc<dyn AccessTokenSettingsStore>,
    token: session::Token,
    quotes: Option<Arc<QuoteChecker>>,
    clock: Clock,
}

impl AccessTokenCommands {
    /// `token` may carry the session header; the command clones the key into
    /// a headerless codec before minting, as `app.tokens/generate` does.
    #[must_use]
    pub fn new(store: Arc<dyn AccessTokenSettingsStore>, token: session::Token) -> Self {
        Self {
            store,
            token: token.without_header(),
            quotes: None,
            clock: Arc::new(session::now_ms),
        }
    }

    /// Wire the `access-tokens-per-profile` quote check.
    #[must_use]
    pub fn with_quotes(mut self, quotes: Option<Arc<QuoteChecker>>) -> Self {
        self.quotes = quotes;
        self
    }

    /// Replace the clock. Tests use this to pin `created_at` and `iat`.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-access-tokens", move |ctx| {
                get_access_tokens(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([])),
        );

        let store = Arc::clone(&self.store);
        let token = self.token.clone();
        let clock = Arc::clone(&self.clock);
        let quotes = self.quotes.clone();
        registry.register(
            Command::new("create-access-token", move |ctx| {
                create_access_token(
                    Arc::clone(&store),
                    token.clone(),
                    Arc::clone(&clock),
                    quotes.clone(),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("name", ParamKind::Str),
                ParamSpec::optional("expiration", ParamKind::Str),
                ParamSpec::optional("type", ParamKind::Str),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("delete-access-token", move |ctx| {
                delete_access_token(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("get-current-mcp-token", move |ctx| {
                get_current_mcp_token(Arc::clone(&store), Arc::clone(&clock), ctx)
            })
            .params(ParamSchema::new([])),
        );
    }
}

fn get_access_tokens(
    store: Arc<dyn AccessTokenSettingsStore>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let rows = store.list_tokens(profile_id).await?;
        let tokens = rows.iter().map(list_value).collect::<Vec<_>>();
        Ok(CommandResult::ok(Value::vector(tokens)))
    })
}

fn create_access_token(
    store: Arc<dyn AccessTokenSettingsStore>,
    token: session::Token,
    clock: Clock,
    quotes: Option<Arc<QuoteChecker>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let name = required_name(&ctx)?;
        let expiration = optional_duration(&ctx)?;
        let token_type = optional_type(&ctx)?;
        if let Some(quotes) = quotes {
            quotes
                .check(
                    QuoteTarget::AccessTokensPerProfile,
                    &QuoteRequest::new(profile_id),
                )
                .await?;
        }
        let now = (clock)();

        let id = Uuid::new_v4();
        let issuer = if token_type.as_deref() == Some(MCP_TOKEN_TYPE) {
            MCP_TOKEN_ISSUER
        } else {
            ACCESS_TOKEN_ISSUER
        };
        let claims = SessionClaims {
            iss: Some(issuer.to_owned()),
            iat_ms: Some(now),
            uid: Some(profile_id),
            tid: Some(id),
            ..SessionClaims::default()
        };
        let encoded = token
            .encode_at(&claims, now)
            .map_err(|error| Cause::other(format!("could not encode the access token: {error}")))?;

        let row = store
            .create_token(NewAccessToken {
                id,
                profile_id,
                name,
                token: encoded,
                token_type,
                created_at_ms: now,
                expires_at_ms: expiration.map(|duration| {
                    now.saturating_add(i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
                }),
            })
            .await?;
        Ok(CommandResult::ok(create_value(&row)))
    })
}

fn delete_access_token(
    store: Arc<dyn AccessTokenSettingsStore>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let id = ctx
            .param("id")
            .and_then(Value::as_uuid)
            .ok_or_else(params_validation)?;
        store.delete_token(profile_id, id).await?;
        Ok(CommandResult::empty())
    })
}

/// `get-current-mcp-token`: the first non-expired MCP key of the caller, or
/// nil. Clojure asks the list query (ordered by `expires_at` then
/// `created_at`) and drops expired rows afterwards, so the newest usable key
/// wins.
fn get_current_mcp_token(
    store: Arc<dyn AccessTokenSettingsStore>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let now = (clock)();
        let rows = store.list_tokens(profile_id).await?;
        let row = rows.into_iter().find(|row| {
            row.token_type.as_deref() == Some(MCP_TOKEN_TYPE)
                && row.expires_at_ms.is_none_or(|expires| expires >= now)
        });
        let value = row.map_or(Value::Nil, |row| {
            Value::map([
                (Value::kw("token"), Value::str(row.token)),
                (
                    Value::kw("expires-at"),
                    row.expires_at_ms.map_or(Value::Nil, Value::Instant),
                ),
            ])
        });
        Ok(CommandResult::ok(value))
    })
}

/// `[:string {:min 1 :max 250}]`, counted in UTF-16 code units like Java.
fn required_name(ctx: &CommandContext) -> Result<String, Cause> {
    let Some(name) = ctx.param("name").and_then(Value::as_str) else {
        return Err(params_validation());
    };
    let length = name.encode_utf16().count();
    if length == 0 || length > NAME_MAX {
        return Err(params_validation());
    }
    Ok(name.to_owned())
}

/// `::ct/duration`: a frontend string such as `720h`, decoded to a duration.
fn optional_duration(ctx: &CommandContext) -> Result<Option<Duration>, Cause> {
    let Some(value) = ctx.param("expiration") else {
        return Ok(None);
    };
    let Some(text) = value.as_str() else {
        return Err(params_validation());
    };
    config::parse_duration(text)
        .map(Some)
        .map_err(|_| params_validation())
}

fn optional_type(ctx: &CommandContext) -> Result<Option<String>, Cause> {
    let Some(value) = ctx.param("type") else {
        return Ok(None);
    };
    let Some(text) = value.as_str() else {
        return Err(params_validation());
    };
    Ok(Some(text.to_owned()))
}

/// `get-access-tokens`: `:perms` is gone, and only MCP rows keep `:token`.
fn list_value(row: &AccessTokenRow) -> Value {
    let mut entries = row_entries(row);
    if row.token_type.as_deref() == Some(MCP_TOKEN_TYPE) {
        entries.push((Value::kw("token"), Value::str(row.token.clone())));
    }
    Value::map(entries)
}

/// `create-access-token`: the inserted row keeps every column but `:perms`.
fn create_value(row: &AccessTokenRow) -> Value {
    let entries = vec![
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("profile-id"), Value::Uuid(row.profile_id)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("updated-at"), Value::Instant(row.updated_at_ms)),
        (Value::kw("name"), Value::str(row.name.clone())),
        (Value::kw("token"), Value::str(row.token.clone())),
        (expires_at(row)),
        (token_type(row)),
    ];
    Value::map(entries)
}

fn row_entries(row: &AccessTokenRow) -> Vec<(Value, Value)> {
    vec![
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("name"), Value::str(row.name.clone())),
        (token_type(row)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("updated-at"), Value::Instant(row.updated_at_ms)),
        (expires_at(row)),
    ]
}

fn token_type(row: &AccessTokenRow) -> (Value, Value) {
    (
        Value::kw("type"),
        row.token_type
            .as_ref()
            .map_or(Value::Nil, |value| Value::str(value.clone())),
    )
}

fn expires_at(row: &AccessTokenRow) -> (Value, Value) {
    (
        Value::kw("expires-at"),
        row.expires_at_ms.map_or(Value::Nil, Value::Instant),
    )
}
