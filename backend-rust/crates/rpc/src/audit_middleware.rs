//! `mw/wrap-audit`: one `audit_log` row per successful RPC command.
//!
//! Clojure wraps every command that is not marked `::audit/skip` and
//! submits an event after the handler returns. This slice builds the same
//! base event (`action` type, backend source, sanitized params) and stores
//! it through [`AuditStore`]. When telemetry is enabled it also appends a
//! stripped copy tagged `telemetry:backend`. Webhook fan-out stays in its
//! own module.

use std::sync::Arc;

use errors::Cause;
use transit::{Map, Value};
use uuid::Uuid;

use crate::auth::Clock;
use crate::commands::audit::{AuditRow, AuditStore};
use crate::context::CommandContext;

/// `reserved-props` from `app.loggers.audit/clean-props`.
const RESERVED_PROPS: [&str; 5] = [
    "session-id",
    "password",
    "old-password",
    "token",
    "client-secret",
];

const SAFE_CONTEXT_KEYS: [&str; 4] = [
    "version",
    "initiator",
    "client-version",
    "client-user-agent",
];

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Appends the audit row for one successful command.
pub struct AuditRecorder {
    store: Arc<dyn AuditStore>,
    clock: Clock,
    audit: bool,
    telemetry: bool,
}

impl AuditRecorder {
    #[must_use]
    pub fn new(store: Arc<dyn AuditStore>) -> Self {
        Self {
            store,
            clock: Arc::new(system_now_ms),
            audit: true,
            telemetry: false,
        }
    }

    /// Freeze the event clock. Tests use it.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Toggle the full `audit-log` row.
    #[must_use]
    pub fn with_audit(mut self, enabled: bool) -> Self {
        self.audit = enabled;
        self
    }

    /// Toggle the stripped `telemetry:backend` copy.
    #[must_use]
    pub fn with_telemetry(mut self, enabled: bool) -> Self {
        self.telemetry = enabled;
        self
    }

    /// # Errors
    ///
    /// Returns the store error; the router logs it and keeps the response.
    pub async fn record(
        &self,
        ctx: &CommandContext,
        props: Option<&Value>,
        replace_props: Option<&Value>,
        actor: Option<Uuid>,
        audit_name: Option<&str>,
        audit_context: Option<&Value>,
    ) -> Result<(), Cause> {
        let now_ms = (self.clock)();
        let mut rows = Vec::with_capacity(2);
        if self.audit {
            rows.push(build_row(
                now_ms,
                ctx,
                props,
                replace_props,
                actor,
                audit_name,
                audit_context,
            ));
        }
        if self.telemetry {
            rows.push(build_telemetry_row(
                now_ms,
                ctx,
                props,
                replace_props,
                actor,
                audit_name,
                audit_context,
            ));
        }
        if rows.is_empty() {
            return Ok(());
        }
        self.store.insert(rows).await
    }
}

fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Build the `audit_log` row for a command, mirroring `prepare-rpc-event`.
#[must_use]
pub fn build_row(
    now_ms: i64,
    ctx: &CommandContext,
    props: Option<&Value>,
    replace_props: Option<&Value>,
    actor: Option<Uuid>,
    audit_name: Option<&str>,
    audit_context: Option<&Value>,
) -> AuditRow {
    let name = audit_name.map_or_else(
        || {
            if ctx.module.as_str() == "main" {
                ctx.name.clone()
            } else {
                format!("{}-{}", ctx.module.as_str(), ctx.name)
            }
        },
        str::to_owned,
    );
    // `::audit/replace-props` drops the request params entirely; otherwise the
    // result props are merged over them.
    let props = match replace_props {
        Some(replace) => replace.clone(),
        None => merge_props(&ctx.params, props),
    };
    AuditRow {
        id: Uuid::new_v4(),
        name,
        source: "backend".to_owned(),
        kind: "action".to_owned(),
        tracked_at_ms: now_ms,
        created_at_ms: now_ms,
        profile_id: actor.or_else(|| ctx.profile_id()).unwrap_or_else(Uuid::nil),
        ip_addr: ctx
            .client_ip
            .clone()
            .unwrap_or_else(|| "0.0.0.0".to_owned()),
        props: clean_props(&props),
        context: merge_context(audit_context, &context_map(ctx)),
    }
}

/// `(merge result-context request-context)`: request fields win on conflict.
fn merge_context(extra: Option<&Value>, request: &Value) -> Value {
    let mut out = extra.and_then(Value::as_map).cloned().unwrap_or_default();
    if let Some(map) = request.as_map() {
        for (key, value) in map.iter() {
            out.insert(key.clone(), value.clone());
        }
    }
    Value::Map(out)
}

/// `(merge params result-props)`: the command's extra props win.
fn merge_props(params: &Value, extra: Option<&Value>) -> Value {
    let Some(extra) = extra.and_then(Value::as_map) else {
        return params.clone();
    };
    let mut out = params.as_map().cloned().unwrap_or_default();
    for (key, value) in extra.iter() {
        out.insert(key.clone(), value.clone());
    }
    Value::Map(out)
}

/// `clean-props`: drop nil values, qualified keys and reserved params.
#[must_use]
pub fn clean_props(params: &Value) -> Value {
    let mut out = Map::new();
    let Some(map) = params.as_map() else {
        return Value::Map(out);
    };
    for (key, value) in map.iter() {
        if matches!(value, Value::Nil) {
            continue;
        }
        if let Value::Keyword(name) = key {
            if name.contains('/') || RESERVED_PROPS.contains(&name.as_str()) {
                continue;
            }
        }
        out.insert(key.clone(), value.clone());
    }
    Value::Map(out)
}

/// The `telemetry:backend` copy: safe props only, day precision, no ip.
#[must_use]
pub fn build_telemetry_row(
    now_ms: i64,
    ctx: &CommandContext,
    props: Option<&Value>,
    replace_props: Option<&Value>,
    actor: Option<Uuid>,
    audit_name: Option<&str>,
    audit_context: Option<&Value>,
) -> AuditRow {
    let base = build_row(
        now_ms,
        ctx,
        props,
        replace_props,
        actor,
        audit_name,
        audit_context,
    );
    AuditRow {
        id: Uuid::new_v4(),
        name: base.name,
        source: "telemetry:backend".to_owned(),
        kind: base.kind,
        tracked_at_ms: truncate_day(base.tracked_at_ms),
        created_at_ms: truncate_day(base.created_at_ms),
        profile_id: base.profile_id,
        ip_addr: "0.0.0.0".to_owned(),
        props: telemetry_props(&base.props),
        context: telemetry_context(&base.context),
    }
}

fn telemetry_props(props: &Value) -> Value {
    let mut out = Map::new();
    let Some(map) = props.as_map() else {
        return Value::Map(out);
    };
    for (key, value) in map.iter() {
        let Value::Keyword(name) = key else {
            continue;
        };
        if name.contains('/') {
            continue;
        }
        if matches!(
            value,
            Value::Uuid(_)
                | Value::Bool(_)
                | Value::Integer(_)
                | Value::Double(_)
                | Value::Special(_)
                | Value::BigInteger(_)
                | Value::BigDecimal(_)
        ) {
            out.insert(key.clone(), value.clone());
        }
    }
    Value::Map(out)
}

fn telemetry_context(context: &Value) -> Value {
    let mut out = Map::new();
    let Some(map) = context.as_map() else {
        return Value::Map(out);
    };
    for (key, value) in map.iter() {
        if let Value::Keyword(name) = key {
            if SAFE_CONTEXT_KEYS.contains(&name.as_str()) {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Map(out)
}

fn truncate_day(value: i64) -> i64 {
    value.div_euclid(DAY_MS) * DAY_MS
}

fn context_map(ctx: &CommandContext) -> Value {
    let mut out = Map::new();
    out.insert(Value::kw("request-id"), Value::Uuid(ctx.request_id));
    let initiator = ctx.identity.auth_key_id.as_deref().unwrap_or("app");
    out.insert(Value::kw("initiator"), Value::str(initiator));
    if let Some(version) = header_text(ctx, "x-frontend-version", 100) {
        out.insert(Value::kw("client-version"), Value::str(version));
    }
    if let Some(agent) = header_text(ctx, "user-agent", 500) {
        out.insert(Value::kw("client-user-agent"), Value::str(agent));
    }
    if let Some(session) = external_session(ctx) {
        out.insert(Value::kw("external-session-id"), Value::str(session));
    }
    Value::Map(out)
}

fn header_text(ctx: &CommandContext, name: &str, max: usize) -> Option<String> {
    let value = ctx.headers.get(name)?.to_str().ok()?.trim();
    if value.is_empty() || value == "null" {
        return None;
    }
    Some(value.chars().take(max).collect())
}

fn external_session(ctx: &CommandContext) -> Option<String> {
    let value = ctx
        .headers
        .get("x-external-session-id")?
        .to_str()
        .ok()?
        .trim();
    if value.is_empty() || value == "null" || value.chars().count() > 256 {
        return None;
    }
    Some(value.to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::context::Identity;

    #[derive(Default)]
    struct RecordingStore {
        rows: Mutex<Vec<AuditRow>>,
    }

    #[async_trait::async_trait]
    impl AuditStore for RecordingStore {
        async fn insert(&self, rows: Vec<AuditRow>) -> Result<(), Cause> {
            self.rows.lock().expect("lock").extend(rows);
            Ok(())
        }
    }

    fn context(params: Value) -> CommandContext {
        CommandContext {
            name: "update-file".to_owned(),
            module: crate::context::Module::Main,
            method: axum::http::Method::POST,
            path: "/api/rpc/command/update-file".to_owned(),
            request_id: Uuid::from_u128(7),
            session_id: None,
            client_ip: Some("10.0.0.1".to_owned()),
            params,
            identity: Identity::default()
                .with_profile(Uuid::from_u128(9), crate::context::AuthType::Session),
            headers: axum::http::HeaderMap::new(),
        }
    }

    #[test]
    fn props_drop_nil_qualified_and_reserved_keys() {
        let params = Value::map([
            (Value::kw("file-id"), Value::Uuid(Uuid::from_u128(1))),
            (Value::kw("password"), Value::Str("secret".to_owned())),
            (Value::kw("penpot/utm-source"), Value::Str("x".to_owned())),
            (Value::kw("revn"), Value::Nil),
        ]);
        let props = clean_props(&params);
        let map = props.as_map().expect("map");
        assert_eq!(map.len(), 1);
        assert!(map.get(&Value::kw("file-id")).is_some());
    }

    #[test]
    fn a_main_row_carries_identity_and_request_context() {
        let row = build_row(1000, &context(Value::map([])), None, None, None, None, None);
        assert_eq!(row.name, "update-file");
        assert_eq!(row.source, "backend");
        assert_eq!(row.kind, "action");
        assert_eq!(row.profile_id, Uuid::from_u128(9));
        assert_eq!(row.ip_addr, "10.0.0.1");
        assert_eq!(row.created_at_ms, 1000);
        assert_eq!(
            row.context.get_kw("request-id").and_then(Value::as_uuid),
            Some(Uuid::from_u128(7))
        );
    }

    #[test]
    fn result_props_are_merged_over_the_request_params() {
        let params = Value::map([
            (Value::kw("name"), Value::str("Board")),
            (Value::kw("project-id"), Value::Uuid(Uuid::from_u128(2))),
        ]);
        let ctx = context(params);
        let extra = Value::map([
            (Value::kw("team-id"), Value::Uuid(Uuid::from_u128(3))),
            (Value::kw("name"), Value::str("Override")),
        ]);
        let row = build_row(0, &ctx, Some(&extra), None, None, None, None);
        let props = row.props.as_map().expect("props");
        assert_eq!(
            props.get(&Value::kw("team-id")).and_then(Value::as_uuid),
            Some(Uuid::from_u128(3))
        );
        assert_eq!(
            props.get(&Value::kw("name")).and_then(Value::as_str),
            Some("Override")
        );
        assert_eq!(props.len(), 3);
    }

    #[test]
    fn replace_props_drop_the_request_params() {
        let ctx = context(Value::map([(Value::kw("password"), Value::str("secret"))]));
        let replace = Value::map([(Value::kw("email"), Value::str("ana@example.com"))]);
        let row = build_row(0, &ctx, None, Some(&replace), None, None, None);
        let props = row.props.as_map().expect("props");
        assert_eq!(props.len(), 1);
        assert_eq!(
            props.get_kw("email").and_then(Value::as_str),
            Some("ana@example.com")
        );
        assert!(props.get_kw("password").is_none());
    }

    #[test]
    fn audit_context_is_merged_under_the_request_context() {
        let ctx = context(Value::map([]));
        let extra = Value::map([
            (Value::kw("action"), Value::str("ignore")),
            (Value::kw("request-id"), Value::str("overridden")),
        ]);
        let row = build_row(0, &ctx, None, None, None, None, Some(&extra));
        assert_eq!(
            row.context.get_kw("action").and_then(Value::as_str),
            Some("ignore")
        );
        assert_eq!(
            row.context.get_kw("request-id").and_then(Value::as_uuid),
            Some(Uuid::from_u128(7))
        );
    }

    #[test]
    fn management_commands_get_a_module_prefix() {
        let mut ctx = context(Value::map([]));
        ctx.module = crate::context::Module::Management;
        assert_eq!(
            build_row(0, &ctx, None, None, None, None, None).name,
            "management-update-file"
        );
    }

    #[test]
    fn an_explicit_audit_name_wins_over_the_command_name() {
        let mut ctx = context(Value::map([]));
        ctx.module = crate::context::Module::Management;
        assert_eq!(
            build_row(
                0,
                &ctx,
                None,
                None,
                None,
                Some("verify-profile-email"),
                None,
            )
            .name,
            "verify-profile-email"
        );
    }

    #[test]
    fn anonymous_commands_use_the_zero_profile_and_default_ip() {
        let mut ctx = context(Value::map([]));
        ctx.identity = Identity::default();
        ctx.client_ip = None;
        let row = build_row(0, &ctx, None, None, None, None, None);
        assert_eq!(row.profile_id, Uuid::nil());
        assert_eq!(row.ip_addr, "0.0.0.0");
    }

    #[test]
    fn context_reads_the_visible_client_headers() {
        let mut ctx = context(Value::map([]));
        ctx.headers.insert(
            "x-frontend-version",
            axum::http::HeaderValue::from_static("1.2.3"),
        );
        ctx.headers.insert(
            "user-agent",
            axum::http::HeaderValue::from_static("penpot-test"),
        );
        let row = build_row(0, &ctx, None, None, None, None, None);
        assert_eq!(
            row.context.get_kw("client-version").and_then(Value::as_str),
            Some("1.2.3")
        );
        assert_eq!(
            row.context
                .get_kw("client-user-agent")
                .and_then(Value::as_str),
            Some("penpot-test")
        );
        assert_eq!(
            row.context.get_kw("initiator").and_then(Value::as_str),
            Some("app")
        );
    }

    #[tokio::test]
    async fn telemetry_adds_a_stripped_backend_copy() {
        let store = Arc::new(RecordingStore::default());
        let recorder = AuditRecorder::new(Arc::clone(&store) as Arc<dyn AuditStore>)
            .with_clock(Arc::new(|| 1_700_000_100_123))
            .with_telemetry(true);
        let params = Value::map([
            (Value::kw("file-id"), Value::Uuid(Uuid::from_u128(1))),
            (Value::kw("name"), Value::str("visible")),
            (Value::kw("revn"), Value::Integer(7)),
        ]);
        let mut ctx = context(params);
        ctx.headers.insert(
            "x-frontend-version",
            axum::http::HeaderValue::from_static("1.2.3"),
        );
        recorder
            .record(&ctx, None, None, None, None, None)
            .await
            .expect("record");
        let rows = store.rows.lock().expect("lock");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].source, "backend");
        let row = &rows[1];
        assert_eq!(row.source, "telemetry:backend");
        assert_eq!(row.ip_addr, "0.0.0.0");
        assert_eq!(row.created_at_ms % DAY_MS, 0);
        assert_eq!(row.tracked_at_ms % DAY_MS, 0);
        let props = row.props.as_map().expect("props");
        assert!(props.get(&Value::kw("file-id")).is_some());
        assert!(props.get(&Value::kw("revn")).is_some());
        assert!(props.get(&Value::kw("name")).is_none());
        let context = row.context.as_map().expect("context");
        assert!(context.get(&Value::kw("client-version")).is_some());
        assert!(context.get(&Value::kw("request-id")).is_none());
    }
}
