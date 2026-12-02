//! `push-audit-events`: the endpoint the frontend uses to collect events.
//!
//! Ports `app.rpc.commands.audit/push-audit-events`. The command validates
//! each event, keeps a timestamp that lags more than an hour or sits in the
//! future, and appends one `audit_log` row per storage sink that the flags
//! enable (`audit-log`, `telemetry`). Persistence errors are logged and do
//! not fail the request, matching the Clojure `try/catch`.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::{Map, Value};
use uuid::Uuid;

use crate::auth::Clock;
use crate::climit::command_limits;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::{authentication_required, params_validation};

/// `schema:frontend-event` caps every name at 250 characters.
pub const EVENT_NAME_MAX: usize = 250;
/// The regex is `[\d\w-]{1,50}`; `\w` is ASCII here.
pub const EVENT_NAME_SHAPE_MAX: usize = 50;
const TELEMETRY_MAX_MARGIN_MS: i64 = 60 * 60 * 1000;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// One validated frontend event.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditEvent {
    pub name: String,
    pub kind: String,
    pub props: Map,
    pub timestamp_ms: i64,
    pub context: Option<Map>,
}

/// One row for `audit_log`.
#[derive(Debug, Clone, PartialEq)]
pub struct AuditRow {
    pub id: Uuid,
    pub name: String,
    pub source: String,
    pub kind: String,
    pub tracked_at_ms: i64,
    pub created_at_ms: i64,
    pub profile_id: Uuid,
    pub ip_addr: String,
    pub props: Value,
    pub context: Value,
}

/// Append rows to `audit_log`.
#[async_trait]
pub trait AuditStore: Send + Sync {
    async fn insert(&self, rows: Vec<AuditRow>) -> Result<(), Cause>;
}

/// One frontend exception event, kept for the error reporters.
///
/// Clojure routes `unhandled-exception` and `exception-page` actions to
/// `loggers.db/emit` and `loggers.mm/emit` before it checks the
/// `audit-log` and `telemetry` flags, so these reports exist even when
/// both sinks are off.
#[derive(Debug, Clone, PartialEq)]
pub struct ExceptionEvent {
    pub id: Uuid,
    pub event: AuditEvent,
    pub profile_id: Uuid,
    pub ip_addr: String,
}

/// Sink for frontend exception events (`server_error_report` source 4).
pub trait ExceptionReporter: Send + Sync {
    fn report(&self, exception: ExceptionEvent);
}

/// Registers `push-audit-events`.
pub struct AuditCommands {
    pub store: Arc<dyn AuditStore>,
    audit_log: bool,
    telemetry: bool,
    exception_reporter: Option<Arc<dyn ExceptionReporter>>,
    clock: Clock,
}

impl AuditCommands {
    #[must_use]
    pub fn new(store: Arc<dyn AuditStore>, audit_log: bool, telemetry: bool) -> Self {
        Self {
            store,
            audit_log,
            telemetry,
            exception_reporter: None,
            clock: Arc::new(system_now_ms),
        }
    }

    /// Route frontend exception events to an error reporter.
    #[must_use]
    pub fn with_exception_reporter(mut self, reporter: Arc<dyn ExceptionReporter>) -> Self {
        self.exception_reporter = Some(reporter);
        self
    }

    /// Freeze the request clock. Tests use it.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let audit_log = self.audit_log;
        let telemetry = self.telemetry;
        let exception_reporter = self.exception_reporter.clone();
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("push-audit-events", move |ctx| {
                push_audit_events(
                    Arc::clone(&store),
                    audit_log,
                    telemetry,
                    exception_reporter.clone(),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([ParamSpec::required(
                "events",
                ParamKind::Vec(Box::new(ParamKind::Any)),
            )]))
            .climits(command_limits("push-audit-events"))
            .skip_audit(),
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

fn push_audit_events(
    store: Arc<dyn AuditStore>,
    audit_log: bool,
    telemetry: bool,
    exception_reporter: Option<Arc<dyn ExceptionReporter>>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let events = parse_events(ctx.param("events"))?;
        if events.is_empty() {
            return Ok(CommandResult::empty());
        }

        let ip_addr = ctx.client_ip.clone().unwrap_or_else(|| "0.0.0.0".into());
        let mut exception_ids: Vec<Option<Uuid>> = vec![None; events.len()];
        if let Some(reporter) = exception_reporter {
            for (index, event) in events.iter().enumerate() {
                if exception_event(event) {
                    let id = Uuid::new_v4();
                    exception_ids[index] = Some(id);
                    reporter.report(ExceptionEvent {
                        id,
                        event: event.clone(),
                        profile_id,
                        ip_addr: ip_addr.clone(),
                    });
                }
            }
        }
        if !audit_log && !telemetry {
            return Ok(CommandResult::empty());
        }

        let now_ms = clock();
        let context = request_context(&ctx);
        let mut rows = Vec::with_capacity(
            events.len() * usize::from(audit_log) + events.len() * usize::from(telemetry),
        );
        if audit_log {
            for (index, event) in events.iter().enumerate() {
                rows.push(row_for(
                    profile_id,
                    event,
                    "frontend",
                    now_ms,
                    &ip_addr,
                    &context,
                    exception_ids[index],
                ));
            }
        }
        if telemetry {
            for event in &events {
                rows.push(telemetry_row(profile_id, event, now_ms));
            }
        }

        if let Err(cause) = store.insert(rows).await {
            tracing::error!(?cause, "failed to persist frontend audit events");
        }
        Ok(CommandResult::empty())
    })
}

fn parse_events(value: Option<&Value>) -> Result<Vec<AuditEvent>, Cause> {
    let Some(Value::List(items) | Value::Array(items)) = value else {
        return Err(params_validation());
    };
    items.iter().map(parse_event).collect()
}

/// `exception-event?`: the two action names the error reporters keep.
#[must_use]
pub fn exception_event(event: &AuditEvent) -> bool {
    event.kind == "action"
        && matches!(
            event.name.as_str(),
            "unhandled-exception" | "exception-page"
        )
}

fn parse_event(value: &Value) -> Result<AuditEvent, Cause> {
    let Value::Map(map) = value else {
        return Err(params_validation());
    };
    let name = map
        .get_kw("name")
        .and_then(Value::as_str)
        .ok_or_else(params_validation)?;
    if name.chars().count() > EVENT_NAME_MAX || !valid_event_name(name) {
        return Err(params_validation());
    }
    let kind = map
        .get_kw("type")
        .and_then(Value::as_str)
        .ok_or_else(params_validation)?;
    if !matches!(kind, "action" | "identify" | "trigger") {
        return Err(params_validation());
    }
    let props = match map.get_kw("props") {
        Some(Value::Map(props)) => props.clone(),
        _ => return Err(params_validation()),
    };
    let timestamp_ms = match map.get_kw("timestamp") {
        Some(Value::Instant(value)) => *value,
        _ => return Err(params_validation()),
    };
    let context = match map.get_kw("context") {
        None | Some(Value::Nil) => None,
        Some(Value::Map(context)) => Some(context.clone()),
        Some(_) => return Err(params_validation()),
    };

    Ok(AuditEvent {
        name: name.to_owned(),
        kind: kind.to_owned(),
        props,
        timestamp_ms,
        context,
    })
}

fn valid_event_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= EVENT_NAME_SHAPE_MAX
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The backend context Clojure builds from request headers.
fn request_context(ctx: &CommandContext) -> Map {
    let mut context = Map::new();
    context.insert(Value::kw("request-id"), Value::Uuid(ctx.request_id));
    context.insert(
        Value::kw("initiator"),
        Value::str(
            ctx.identity
                .auth_key_id
                .clone()
                .unwrap_or_else(|| "app".into()),
        ),
    );
    for (header, key, limit) in [
        ("x-event-origin", "client-event-origin", 200),
        ("user-agent", "client-user-agent", 500),
        ("x-frontend-version", "client-version", 100),
        ("x-external-session-id", "external-session-id", 256),
    ] {
        if let Some(value) = header_value(ctx, header, limit) {
            context.insert(Value::kw(key), Value::str(value));
        }
    }
    context
}

fn header_value(ctx: &CommandContext, name: &str, limit: usize) -> Option<String> {
    let value = ctx.headers.get(name)?.to_str().ok()?.trim();
    if value.is_empty() || value == "null" {
        return None;
    }
    Some(value.chars().take(limit).collect())
}

fn row_for(
    profile_id: Uuid,
    event: &AuditEvent,
    source: &str,
    now_ms: i64,
    ip_addr: &str,
    request: &Map,
    id: Option<Uuid>,
) -> AuditRow {
    let (tracked_at_ms, mut context) = adjust_timestamp(event, now_ms);
    for (key, value) in request.iter() {
        context.insert(key.clone(), value.clone());
    }
    AuditRow {
        id: id.unwrap_or_else(Uuid::new_v4),
        name: event.name.clone(),
        source: source.to_owned(),
        kind: event.kind.clone(),
        tracked_at_ms,
        created_at_ms: now_ms,
        profile_id,
        ip_addr: ip_addr.to_owned(),
        props: Value::Map(event.props.clone()),
        context: Value::Map(context),
    }
}

fn adjust_timestamp(event: &AuditEvent, now_ms: i64) -> (i64, Map) {
    let margin = event.timestamp_ms.saturating_sub(now_ms);
    let mut context = event.context.clone().unwrap_or_default();
    if (0..=TELEMETRY_MAX_MARGIN_MS).contains(&margin) {
        (event.timestamp_ms, context)
    } else {
        context.insert(
            Value::kw("original-tracked-at"),
            Value::Instant(event.timestamp_ms),
        );
        (now_ms, context)
    }
}

fn telemetry_row(profile_id: Uuid, event: &AuditEvent, now_ms: i64) -> AuditRow {
    let (tracked_at_ms, context) = adjust_timestamp(event, now_ms);
    let props = event
        .props
        .iter()
        .filter(|(key, value)| {
            matches!(key, Value::Keyword(_))
                && matches!(
                    value,
                    Value::Uuid(_) | Value::Bool(_) | Value::Integer(_) | Value::Double(_)
                )
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<Map>();
    let context = context
        .iter()
        .filter(|(key, _)| {
            matches!(
                key,
                Value::Keyword(name)
                    if matches!(
                        name.as_str(),
                        "version" | "initiator" | "client-version" | "client-user-agent"
                    )
            )
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<Map>();

    AuditRow {
        id: Uuid::new_v4(),
        name: event.name.clone(),
        source: "telemetry:frontend".into(),
        kind: event.kind.clone(),
        tracked_at_ms: truncate_day(tracked_at_ms),
        created_at_ms: truncate_day(now_ms),
        profile_id,
        ip_addr: "0.0.0.0".into(),
        props: Value::Map(props),
        context: Value::Map(context),
    }
}

fn truncate_day(value: i64) -> i64 {
    value.div_euclid(DAY_MS) * DAY_MS
}
