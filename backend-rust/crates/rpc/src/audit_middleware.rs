//! `mw/wrap-audit`: one `audit_log` row per successful RPC command.
//!
//! Clojure wraps every command that is not marked `::audit/skip` and
//! submits an event after the handler returns. This slice builds the same
//! base event (`action` type, backend source, sanitized params) and stores
//! it through [`AuditStore`]. Webhook fan-out and telemetry filtering stay
//! with their own modules.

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

/// Appends the audit row for one successful command.
pub struct AuditRecorder {
    store: Arc<dyn AuditStore>,
    clock: Clock,
}

impl AuditRecorder {
    #[must_use]
    pub fn new(store: Arc<dyn AuditStore>) -> Self {
        Self {
            store,
            clock: Arc::new(system_now_ms),
        }
    }

    /// Freeze the event clock. Tests use it.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// # Errors
    ///
    /// Returns the store error; the router logs it and keeps the response.
    pub async fn record(&self, ctx: &CommandContext) -> Result<(), Cause> {
        let row = build_row((self.clock)(), ctx);
        self.store.insert(vec![row]).await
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
pub fn build_row(now_ms: i64, ctx: &CommandContext) -> AuditRow {
    let name = if ctx.module.as_str() == "main" {
        ctx.name.clone()
    } else {
        format!("{}-{}", ctx.module.as_str(), ctx.name)
    };
    AuditRow {
        id: Uuid::new_v4(),
        name,
        source: "backend".to_owned(),
        kind: "action".to_owned(),
        tracked_at_ms: now_ms,
        created_at_ms: now_ms,
        profile_id: ctx.profile_id().unwrap_or_else(Uuid::nil),
        ip_addr: ctx
            .client_ip
            .clone()
            .unwrap_or_else(|| "0.0.0.0".to_owned()),
        props: clean_props(&ctx.params),
        context: context_map(ctx),
    }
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

fn context_map(ctx: &CommandContext) -> Value {
    Value::map([(Value::kw("request-id"), Value::Uuid(ctx.request_id))])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::Identity;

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
        let row = build_row(1000, &context(Value::map([])));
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
    fn management_commands_get_a_module_prefix() {
        let mut ctx = context(Value::map([]));
        ctx.module = crate::context::Module::Management;
        assert_eq!(build_row(0, &ctx).name, "management-update-file");
    }

    #[test]
    fn anonymous_commands_use_the_zero_profile_and_default_ip() {
        let mut ctx = context(Value::map([]));
        ctx.identity = Identity::default();
        ctx.client_ip = None;
        let row = build_row(0, &ctx);
        assert_eq!(row.profile_id, Uuid::nil());
        assert_eq!(row.ip_addr, "0.0.0.0");
    }
}
