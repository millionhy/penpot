//! Team webhook settings (M27).
//!
//! Ports `get-webhooks`, `create-webhook`, `update-webhook` and
//! `delete-webhook` from `app.rpc.commands.webhooks`. Any member may list the
//! hooks of a team; only an owner, admin, editor or a profile with `can-edit`
//! may create, change or delete one. The command layer owns the quota, the
//! HEAD probe and the wire shape; the PostgreSQL adapter owns the queries and
//! the command layer reuses [`ProjectStore`] for the role lookup.
//!
//! A HEAD reply of 200 or 204 passes. Other statuses and classified transport
//! failures become `validation/webhook-validation` with the same hints the
//! Clojure backend uses; an unclassified failure becomes
//! `internal/webhook-validation`.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use errors::Cause;
use httpclient::{HttpRequest, Transport, TransportError};
use transit::Value;
use uuid::Uuid;

use crate::commands::projects::{ProjectStore, RoleFlags};
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::{authentication_required, cause, not_found, params_validation};

/// `max-hooks-for-team` in `webhooks.clj`.
pub const MAX_HOOKS_FOR_TEAM: i64 = 8;
/// `(ct/duration "3s")` of the HEAD probe.
pub const VALIDATION_TIMEOUT: Duration = Duration::from_secs(3);
/// `valid-mtypes`.
pub const VALID_MTYPES: [&str; 2] = ["application/json", "application/transit+json"];

/// One `sql:get-webhooks` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookSummary {
    pub id: Uuid,
    pub uri: String,
    pub mtype: String,
    pub is_active: Option<bool>,
    pub error_code: Option<String>,
    pub error_count: Option<i16>,
    pub profile_id: Option<Uuid>,
}

/// One full `webhook` row, as `db/insert!` and `db/update!` return it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookRow {
    pub id: Uuid,
    pub team_id: Uuid,
    pub uri: String,
    pub mtype: String,
    pub is_active: Option<bool>,
    pub error_code: Option<String>,
    pub error_count: Option<i16>,
    pub profile_id: Option<Uuid>,
    pub secret_key: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Input of one insert.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWebhook {
    pub id: Uuid,
    pub team_id: Uuid,
    pub profile_id: Uuid,
    pub uri: String,
    pub mtype: String,
    /// The create schema does not list `is-active`, but the frontend sends it
    /// and `insert-webhook!` reads it, so the value is stored when present.
    pub is_active: Option<bool>,
}

/// Webhook reads and writes. Each write owns its transaction.
#[async_trait]
pub trait WebhookSettingsStore: Send + Sync {
    /// `select count(*) from webhook where team_id = ?`.
    async fn count_for_team(&self, team_id: Uuid) -> Result<i64, Cause>;

    /// List rows for a team, ordered by `uri` like `sql:get-webhooks`.
    async fn webhooks_for_team(&self, team_id: Uuid) -> Result<Vec<WebhookSummary>, Cause>;

    /// One full row; `None` when it does not exist.
    async fn webhook(&self, id: Uuid) -> Result<Option<WebhookRow>, Cause>;

    /// Insert one row; timestamps come from the column defaults.
    async fn create_webhook(&self, webhook: NewWebhook) -> Result<WebhookRow, Cause>;

    /// Update `uri`, `mtype` and `is_active`, and clear both error fields.
    ///
    /// `None` when the row disappeared between the read and the write.
    async fn update_webhook(
        &self,
        id: Uuid,
        uri: &str,
        mtype: &str,
        is_active: bool,
    ) -> Result<Option<WebhookRow>, Cause>;

    /// Delete one row; `false` when it was already gone.
    async fn delete_webhook(&self, id: Uuid) -> Result<bool, Cause>;
}

/// The team role lookup the webhook commands need.
///
/// [`ProjectStore`] already answers this question, so every project store is
/// a webhook permission store too. The narrower trait keeps command tests to
/// one fake method.
#[async_trait]
pub trait WebhookPermissions: Send + Sync {
    /// `None` when the profile is not a member of a live team.
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause>;
}

#[async_trait]
impl<T: ProjectStore + ?Sized> WebhookPermissions for T {
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        ProjectStore::team_permissions(self, profile_id, team_id).await
    }
}

/// Bridges a [`ProjectStore`] trait object to [`WebhookPermissions`].
///
/// Rust does not upcast `Arc<dyn ProjectStore>` to another trait object
/// through the blanket impl above, so the server wraps the shared store in
/// this adapter.
#[derive(Clone)]
pub struct ProjectWebhookPermissions {
    projects: Arc<dyn ProjectStore>,
}

impl ProjectWebhookPermissions {
    #[must_use]
    pub fn new(projects: Arc<dyn ProjectStore>) -> Self {
        Self { projects }
    }
}

#[async_trait]
impl WebhookPermissions for ProjectWebhookPermissions {
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        self.projects.team_permissions(profile_id, team_id).await
    }
}

/// Why a HEAD probe rejected a URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebhookValidationError {
    /// A reply other than 200/204; hint `unexpected-status:<status>`.
    UnexpectedStatus(u16),
    /// `interpret-exception` produced a hint, or `None` when unclassified.
    Transport(Option<String>),
}

/// Outbound probe of a webhook URI.
#[async_trait]
pub trait WebhookValidator: Send + Sync {
    /// Send one request and keep only the verdict.
    async fn validate(&self, uri: &str) -> Result<(), WebhookValidationError>;
}

/// HEAD probe over a [`Transport`].
pub struct HttpWebhookValidator {
    transport: Arc<dyn Transport>,
    timeout: Duration,
}

impl HttpWebhookValidator {
    /// Build the probe around an injected transport.
    #[must_use]
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self {
            transport,
            timeout: VALIDATION_TIMEOUT,
        }
    }

    /// Override the request timeout. Tests use this to keep runs short.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

#[async_trait]
impl WebhookValidator for HttpWebhookValidator {
    async fn validate(&self, uri: &str) -> Result<(), WebhookValidationError> {
        let request = HttpRequest {
            method: "HEAD".to_owned(),
            uri: uri.to_owned(),
            headers: Vec::new(),
            body: String::new(),
            timeout: self.timeout,
        };
        let response = self
            .transport
            .send(request)
            .await
            .map_err(interpret_transport)?;
        if response.status == 200 || response.status == 204 {
            Ok(())
        } else {
            Err(WebhookValidationError::UnexpectedStatus(response.status))
        }
    }
}

fn interpret_transport(error: TransportError) -> WebhookValidationError {
    WebhookValidationError::Transport(match error {
        TransportError::InvalidUri => Some("invalid-uri".to_owned()),
        TransportError::Blocked(hint) => Some(format!("blocked-request:{hint}")),
        TransportError::Timeout => Some("timeout".to_owned()),
        TransportError::Connect => Some("connection-error".to_owned()),
        TransportError::Tls => Some("ssl-validation-error".to_owned()),
        TransportError::Other(_) => None,
    })
}

/// Registers the four team webhook commands.
pub struct WebhookCommands {
    store: Arc<dyn WebhookSettingsStore>,
    permissions: Arc<dyn WebhookPermissions>,
    validator: Arc<dyn WebhookValidator>,
}

impl WebhookCommands {
    /// `permissions` may be any [`ProjectStore`].
    #[must_use]
    pub fn new(
        store: Arc<dyn WebhookSettingsStore>,
        permissions: Arc<dyn WebhookPermissions>,
        validator: Arc<dyn WebhookValidator>,
    ) -> Self {
        Self {
            store,
            permissions,
            validator,
        }
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let permissions = Arc::clone(&self.permissions);
        registry.register(
            Command::new("get-webhooks", move |ctx| {
                get_webhooks(Arc::clone(&store), Arc::clone(&permissions), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "team-id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let permissions = Arc::clone(&self.permissions);
        let validator = Arc::clone(&self.validator);
        registry.register(
            Command::new("create-webhook", move |ctx| {
                create_webhook(
                    Arc::clone(&store),
                    Arc::clone(&permissions),
                    Arc::clone(&validator),
                    ctx,
                )
            })
            .params(
                ParamSchema::new([
                    ParamSpec::required("team-id", ParamKind::Uuid),
                    ParamSpec::required("uri", ParamKind::Uri),
                    ParamSpec::required("mtype", ParamKind::Str),
                ])
                .open(),
            ),
        );

        let store = Arc::clone(&self.store);
        let permissions = Arc::clone(&self.permissions);
        let validator = Arc::clone(&self.validator);
        registry.register(
            Command::new("update-webhook", move |ctx| {
                update_webhook(
                    Arc::clone(&store),
                    Arc::clone(&permissions),
                    Arc::clone(&validator),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::required("uri", ParamKind::Uri),
                ParamSpec::required("mtype", ParamKind::Str),
                ParamSpec::required("is-active", ParamKind::Bool),
            ])),
        );

        let store = Arc::clone(&self.store);
        let permissions = Arc::clone(&self.permissions);
        registry.register(
            Command::new("delete-webhook", move |ctx| {
                delete_webhook(Arc::clone(&store), Arc::clone(&permissions), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );
    }
}

fn get_webhooks(
    store: Arc<dyn WebhookSettingsStore>,
    permissions: Arc<dyn WebhookPermissions>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        if permissions
            .team_permissions(profile_id, team_id)
            .await?
            .is_none()
        {
            return Err(not_found());
        }
        let rows = store.webhooks_for_team(team_id).await?;
        Ok(CommandResult::ok(Value::vector(
            rows.iter().map(summary_value),
        )))
    })
}

fn create_webhook(
    store: Arc<dyn WebhookSettingsStore>,
    permissions: Arc<dyn WebhookPermissions>,
    validator: Arc<dyn WebhookValidator>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let uri = required_uri(&ctx)?;
        let mtype = required_mtype(&ctx)?;
        let is_active = optional_bool(&ctx, "is-active")?;

        require_edit_permission(permissions.as_ref(), profile_id, team_id).await?;

        let total = store.count_for_team(team_id).await?;
        if total >= MAX_HOOKS_FOR_TEAM {
            return Err(quota_reached());
        }

        validate_uri(validator.as_ref(), &uri).await?;

        let row = store
            .create_webhook(NewWebhook {
                id: Uuid::new_v4(),
                team_id,
                profile_id,
                uri,
                mtype,
                is_active,
            })
            .await?;
        Ok(CommandResult::ok(full_value(&row)))
    })
}

fn update_webhook(
    store: Arc<dyn WebhookSettingsStore>,
    permissions: Arc<dyn WebhookPermissions>,
    validator: Arc<dyn WebhookValidator>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let id = required_uuid(&ctx, "id")?;
        let uri = required_uri(&ctx)?;
        let mtype = required_mtype(&ctx)?;
        let is_active = required_bool(&ctx, "is-active")?;

        let current = store.webhook(id).await?.ok_or_else(not_found)?;
        require_edit_permission(permissions.as_ref(), profile_id, current.team_id).await?;

        if current.uri != uri {
            validate_uri(validator.as_ref(), &uri).await?;
        }

        let row = store
            .update_webhook(id, &uri, &mtype, is_active)
            .await?
            .ok_or_else(not_found)?;
        Ok(CommandResult::ok(full_value(&row)))
    })
}

fn delete_webhook(
    store: Arc<dyn WebhookSettingsStore>,
    permissions: Arc<dyn WebhookPermissions>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let id = required_uuid(&ctx, "id")?;

        let current = store.webhook(id).await?.ok_or_else(not_found)?;
        require_edit_permission(permissions.as_ref(), profile_id, current.team_id).await?;

        store.delete_webhook(id).await?;
        Ok(CommandResult::empty())
    })
}

async fn require_edit_permission(
    permissions: &dyn WebhookPermissions,
    profile_id: Uuid,
    team_id: Uuid,
) -> Result<(), Cause> {
    match permissions.team_permissions(profile_id, team_id).await? {
        Some(flags) if flags.edits() => Ok(()),
        Some(_) | None => Err(not_found()),
    }
}

async fn validate_uri(validator: &dyn WebhookValidator, uri: &str) -> Result<(), Cause> {
    match validator.validate(uri).await {
        Ok(()) => Ok(()),
        Err(WebhookValidationError::UnexpectedStatus(status)) => Err(cause(
            "validation",
            "webhook-validation",
            Some(&format!("unexpected-status:{status}")),
        )),
        Err(WebhookValidationError::Transport(Some(hint))) => Err(webhook_error(
            "validation",
            "webhook-validation",
            Some(&hint),
            uri,
        )),
        Err(WebhookValidationError::Transport(None)) => {
            Err(webhook_error("internal", "webhook-validation", None, uri))
        }
    }
}

fn webhook_error(kind: &str, code: &str, hint: Option<&str>, uri: &str) -> Cause {
    let mut entries = vec![
        (Value::kw("type"), Value::kw(kind)),
        (Value::kw("code"), Value::kw(code)),
        (Value::kw("webhook-uri"), Value::str(uri.to_owned())),
    ];
    if let Some(hint) = hint {
        entries.push((Value::kw("hint"), Value::str(hint.to_owned())));
    }
    Cause::error(Value::map(entries))
}

fn quota_reached() -> Cause {
    cause(
        "restriction",
        "webhooks-quote-reached",
        Some(&format!(
            "can't create more than {MAX_HOOKS_FOR_TEAM} webhooks per team"
        )),
    )
}

fn required_uuid(ctx: &CommandContext, name: &str) -> Result<Uuid, Cause> {
    ctx.param(name)
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)
}

fn required_uri(ctx: &CommandContext) -> Result<String, Cause> {
    match ctx.param("uri") {
        Some(Value::Uri(uri) | Value::Str(uri)) => Ok(uri.clone()),
        _ => Err(params_validation()),
    }
}

fn required_mtype(ctx: &CommandContext) -> Result<String, Cause> {
    let Some(mtype) = ctx.param("mtype").and_then(Value::as_str) else {
        return Err(params_validation());
    };
    if VALID_MTYPES.contains(&mtype) {
        Ok(mtype.to_owned())
    } else {
        Err(params_validation())
    }
}

fn required_bool(ctx: &CommandContext, name: &str) -> Result<bool, Cause> {
    match ctx.param(name) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(params_validation()),
    }
}

fn optional_bool(ctx: &CommandContext, name: &str) -> Result<Option<bool>, Cause> {
    match ctx.param(name) {
        None | Some(Value::Nil) => Ok(None),
        Some(Value::Bool(flag)) => Ok(Some(*flag)),
        Some(_) => Err(params_validation()),
    }
}

fn summary_value(row: &WebhookSummary) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("uri"), Value::Uri(row.uri.clone())),
        (Value::kw("mtype"), Value::str(row.mtype.clone())),
        (Value::kw("is-active"), optional_bool_value(row.is_active)),
        (
            Value::kw("error-code"),
            optional_str_value(row.error_code.as_deref()),
        ),
        (
            Value::kw("error-count"),
            row.error_count
                .map_or(Value::Nil, |count| Value::Integer(i64::from(count))),
        ),
        (
            Value::kw("profile-id"),
            row.profile_id.map_or(Value::Nil, Value::Uuid),
        ),
    ])
}

fn full_value(row: &WebhookRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("team-id"), Value::Uuid(row.team_id)),
        (Value::kw("uri"), Value::Uri(row.uri.clone())),
        (Value::kw("mtype"), Value::str(row.mtype.clone())),
        (Value::kw("is-active"), optional_bool_value(row.is_active)),
        (
            Value::kw("error-code"),
            optional_str_value(row.error_code.as_deref()),
        ),
        (
            Value::kw("error-count"),
            row.error_count
                .map_or(Value::Nil, |count| Value::Integer(i64::from(count))),
        ),
        (
            Value::kw("profile-id"),
            row.profile_id.map_or(Value::Nil, Value::Uuid),
        ),
        (
            Value::kw("secret-key"),
            optional_str_value(row.secret_key.as_deref()),
        ),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("updated-at"), Value::Instant(row.updated_at_ms)),
    ])
}

fn optional_bool_value(value: Option<bool>) -> Value {
    value.map_or(Value::Nil, Value::Bool)
}

fn optional_str_value(value: Option<&str>) -> Value {
    value.map_or(Value::Nil, |text| Value::str(text.to_owned()))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use httpclient::HttpResponse;

    use super::*;

    struct Probe {
        response: Mutex<Option<Result<HttpResponse, TransportError>>>,
        requests: Mutex<Vec<HttpRequest>>,
    }

    #[async_trait]
    impl Transport for Probe {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
            self.requests.lock().expect("requests").push(request);
            self.response
                .lock()
                .expect("response")
                .take()
                .expect("one probe")
        }
    }

    fn probe(result: Result<HttpResponse, TransportError>) -> Arc<Probe> {
        Arc::new(Probe {
            response: Mutex::new(Some(result)),
            requests: Mutex::new(Vec::new()),
        })
    }

    fn response(status: u16) -> HttpResponse {
        HttpResponse {
            status,
            headers: Vec::new(),
            body: String::new(),
        }
    }

    #[tokio::test]
    async fn a_head_reply_of_200_or_204_passes() {
        for status in [200, 204] {
            let transport = probe(Ok(response(status)));
            let validator = HttpWebhookValidator::new(transport.clone());
            validator
                .validate("https://example.test/hook")
                .await
                .expect("accepted");
            let requests = transport.requests.lock().expect("requests");
            assert_eq!(requests[0].method, "HEAD");
            assert_eq!(requests[0].uri, "https://example.test/hook");
            assert!(requests[0].body.is_empty());
            assert_eq!(requests[0].timeout, VALIDATION_TIMEOUT);
        }
    }

    #[tokio::test]
    async fn other_statuses_keep_the_status_hint() {
        let validator = HttpWebhookValidator::new(probe(Ok(response(418))));
        assert_eq!(
            validator.validate("https://example.test").await,
            Err(WebhookValidationError::UnexpectedStatus(418))
        );
    }

    #[test]
    fn transport_failures_map_to_the_clojure_hints() {
        assert_eq!(
            interpret_transport(TransportError::InvalidUri),
            WebhookValidationError::Transport(Some("invalid-uri".to_owned()))
        );
        assert_eq!(
            interpret_transport(TransportError::Blocked("blocked".to_owned())),
            WebhookValidationError::Transport(Some("blocked-request:blocked".to_owned()))
        );
        assert_eq!(
            interpret_transport(TransportError::Timeout),
            WebhookValidationError::Transport(Some("timeout".to_owned()))
        );
        assert_eq!(
            interpret_transport(TransportError::Connect),
            WebhookValidationError::Transport(Some("connection-error".to_owned()))
        );
        assert_eq!(
            interpret_transport(TransportError::Tls),
            WebhookValidationError::Transport(Some("ssl-validation-error".to_owned()))
        );
        assert_eq!(
            interpret_transport(TransportError::Other("boom".to_owned())),
            WebhookValidationError::Transport(None)
        );
    }
}
