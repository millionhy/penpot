//! Persist frontend exception events as `server_error_report` rows.
//!
//! `app.loggers.database/handle-audit-event` writes source 4 for the
//! `unhandled-exception` and `exception-page` actions that
//! `push-audit-events` receives. Clojure prints the context with
//! `pp/pprint-str`; this module prints an EDN-shaped single line from the
//! same fields.

use std::fmt::Write as _;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use db::Database;
use httpclient::{ReqwestTransport, SsrfPolicy};
use rpc::commands::audit::{ExceptionEvent, ExceptionReporter};
use transit::{Map, Value};

use crate::mattermost::{escape_markdown, spawn_notice};

/// `source`/`version` column value for audit-log error reports.
const SOURCE: i32 = 4;

/// Writes `server_error_report` rows for frontend exception events.
pub struct PgExceptionReporter {
    database: Database,
    host: String,
    tenant: String,
    public_uri: String,
    version: String,
}

impl PgExceptionReporter {
    #[must_use]
    pub fn new(
        database: Database,
        host: impl Into<String>,
        tenant: impl Into<String>,
        public_uri: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        Self {
            database,
            host: host.into(),
            tenant: tenant.into(),
            public_uri: public_uri.into(),
            version: version.into(),
        }
    }
}

impl ExceptionReporter for PgExceptionReporter {
    fn report(&self, exception: ExceptionEvent) {
        let database = self.database.clone();
        let content = report_json(
            &exception,
            &self.host,
            &self.tenant,
            &self.public_uri,
            &self.version,
        );
        tokio::spawn(async move {
            let result = db::sqlx::query(
                "INSERT INTO server_error_report (id, source, version, content) \
                 VALUES ($1, $2, $3, $4::jsonb)",
            )
            .bind(exception.id)
            .bind(SOURCE)
            .bind(SOURCE)
            .bind(content)
            .execute(database.pool())
            .await;
            if let Err(error) = result {
                tracing::warn!(%error, "frontend exception report was not persisted");
            }
        });
    }
}

/// `app.loggers.mattermost` for frontend exception events.
pub struct MattermostExceptionReporter {
    transport: Arc<ReqwestTransport>,
    webhook: String,
    host: String,
    tenant: String,
    public_uri: String,
    version: String,
}

impl MattermostExceptionReporter {
    #[must_use]
    pub fn new(
        webhook: impl Into<String>,
        host: impl Into<String>,
        tenant: impl Into<String>,
        public_uri: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        Self {
            transport: Arc::new(ReqwestTransport::new(SsrfPolicy::unrestricted())),
            webhook: webhook.into(),
            host: host.into(),
            tenant: tenant.into(),
            public_uri: public_uri.into(),
            version: version.into(),
        }
    }
}

impl ExceptionReporter for MattermostExceptionReporter {
    fn report(&self, exception: ExceptionEvent) {
        let text = mattermost_text(
            &exception,
            &self.host,
            &self.tenant,
            &self.public_uri,
            &self.version,
        );
        spawn_notice(Arc::clone(&self.transport), self.webhook.clone(), text);
    }
}

/// Fan-out for the database and mattermost exception reporters.
pub struct ExceptionFanout {
    reporters: Vec<Arc<dyn ExceptionReporter>>,
}

impl ExceptionFanout {
    #[must_use]
    pub fn new(reporters: Vec<Arc<dyn ExceptionReporter>>) -> Self {
        Self { reporters }
    }
}

impl ExceptionReporter for ExceptionFanout {
    fn report(&self, exception: ExceptionEvent) {
        for reporter in &self.reporters {
            reporter.report(exception.clone());
        }
    }
}

/// `app.loggers.database/audit-event->report`.
fn report_json(
    exception: &ExceptionEvent,
    host: &str,
    tenant: &str,
    public_uri: &str,
    version: &str,
) -> String {
    let event = &exception.event;
    let mut report = serde_json::Map::new();
    report.insert(
        "~:context".into(),
        context_string(exception, host, tenant, public_uri, version).into(),
    );
    report.insert("~:kind".into(), event.name.clone().into());
    report.insert(
        "~:profile-id".into(),
        exception.profile_id.to_string().into(),
    );
    if let Some(href) = event.props.get_kw("href").and_then(Value::as_str) {
        report.insert("~:href".into(), href.into());
    }
    if let Some(hint) = event.props.get_kw("hint").and_then(Value::as_str) {
        report.insert("~:hint".into(), hint.into());
    }
    if let Some(trace) = event.props.get_kw("report").and_then(Value::as_str) {
        report.insert("~:trace".into(), trace.into());
    }
    report.insert("~:tenant".into(), tenant.into());
    report.insert("~:version".into(), version.into());
    serde_json::Value::Object(report).to_string()
}

/// `app.loggers.mattermost/send-mattermost-notification!` for an audit
/// report.
///
/// The audit report has no frontend version and no `info` block; the
/// trace from `:props :report` stands alone in a code fence.
fn mattermost_text(
    exception: &ExceptionEvent,
    host: &str,
    tenant: &str,
    public_uri: &str,
    version: &str,
) -> String {
    let event = &exception.event;
    let base = public_uri.trim_end_matches('/');
    let hint = event
        .props
        .get_kw("hint")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut text = format!(
        "#exception | {}\n{base}/dbg/error/{} (pid: #ip-{})\n\
         - host: #{host}\n- tenant: #{tenant}\n- origin: #audit-log\n",
        escape_markdown(hint),
        exception.id,
        exception.profile_id
    );
    if let Some(href) = event.props.get_kw("href").and_then(Value::as_str) {
        let _ = writeln!(text, "- href: `{}`", escape_markdown(href));
    }
    if !version.is_empty() {
        let _ = writeln!(text, "- backend-version: `{version}`");
    }
    if let Some(trace) = event.props.get_kw("report").and_then(Value::as_str) {
        let _ = write!(text, "\n```\nTrace:\n{trace}```");
    }
    text
}

/// The frontend context with the backend fields added, sorted by key.
fn context_string(
    exception: &ExceptionEvent,
    host: &str,
    tenant: &str,
    public_uri: &str,
    version: &str,
) -> String {
    let mut entries: Vec<(String, String)> = Vec::new();
    if let Some(context) = &exception.event.context {
        frontend_entries(context, &mut entries);
    }
    for (key, value) in [
        ("backend/host", host),
        ("backend/public-uri", public_uri),
        ("backend/tenant", tenant),
        ("backend/version", version),
        ("frontend/ip-addr", exception.ip_addr.as_str()),
    ] {
        entries.push((key.to_owned(), quoted(value)));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let body = entries
        .iter()
        .map(|(key, value)| format!(":{key} {value}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{{body}}}")
}

fn frontend_entries(context: &Map, entries: &mut Vec<(String, String)>) {
    for (key, value) in context.iter() {
        let Some(name) = key.as_keyword() else {
            continue;
        };
        let short = name.rsplit('/').next().unwrap_or(name);
        entries.push((format!("frontend/{short}"), edn(value)));
    }
}

/// A compact EDN rendering, close to what `pr-str` prints.
fn edn(value: &Value) -> String {
    match value {
        Value::Nil => "nil".to_owned(),
        Value::Bool(value) => value.to_string(),
        Value::Integer(value) => value.to_string(),
        Value::Double(value) => transit::json::fmt_f64(*value),
        Value::Special(value) => value.rep().to_owned(),
        Value::BigInteger(value) => format!("{value}N"),
        Value::BigDecimal(value) => format!("{value}M"),
        Value::Char(value) => format!("\\{value}"),
        Value::Keyword(name) => format!(":{name}"),
        Value::Symbol(name) => name.clone(),
        Value::Str(value) | Value::Uri(value) => quoted(value),
        Value::Uuid(value) => format!("#uuid \"{value}\""),
        Value::Instant(ms) => match DateTime::<Utc>::from_timestamp_millis(*ms) {
            Some(time) => format!("#inst \"{}\"", time.format("%Y-%m-%dT%H:%M:%S%.3fZ")),
            None => format!("#inst \"{ms}ms\""),
        },
        Value::VerboseInstant(value) => format!("#inst \"{value}\""),
        Value::Duration(ms) => format!("#duration \"{ms}ms\""),
        Value::Binary(bytes) => format!("\"<{} bytes>\"", bytes.len()),
        Value::List(items) | Value::Array(items) => {
            format!("[{}]", sequence(items, " "))
        }
        Value::Set(items) | Value::OrderedSet(items) => {
            let body = items.iter().map(edn).collect::<Vec<_>>().join(" ");
            format!("#{{{body}}}")
        }
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => map_edn(map),
        Value::Cmap(entries) => {
            let body = entries
                .iter()
                .map(|(key, value)| format!("[{} {}]", edn(key), edn(value)))
                .collect::<Vec<_>>()
                .join(" ");
            format!("({body})")
        }
        Value::Quoted(value) => format!("'{}", edn(value)),
        Value::WithMeta { value, .. } => edn(value),
        Value::Pointer { id, .. } => format!("#pointer \"{id}\""),
        Value::PathData(data) => quoted(&data.to_svg()),
        Value::Tagged { tag, rep } => format!("#{tag} {}", edn(rep)),
    }
}

fn sequence(items: &[Value], separator: &str) -> String {
    items.iter().map(edn).collect::<Vec<_>>().join(separator)
}

fn map_edn(map: &Map) -> String {
    let mut entries = Vec::with_capacity(map.len());
    for (key, value) in map.iter() {
        let rendered = format!("{} {}", edn(key), edn(value));
        entries.push((edn(key), rendered));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let body = entries
        .into_iter()
        .map(|(_, rendered)| rendered)
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{{body}}}")
}

fn quoted(value: &str) -> String {
    let mut text = String::with_capacity(value.len() + 2);
    text.push('"');
    for character in value.chars() {
        match character {
            '"' => text.push_str("\\\""),
            '\\' => text.push_str("\\\\"),
            '\n' => text.push_str("\\n"),
            '\r' => text.push_str("\\r"),
            '\t' => text.push_str("\\t"),
            other => text.push(other),
        }
    }
    text.push('"');
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpc::commands::audit::AuditEvent;
    use std::sync::Mutex;
    use uuid::Uuid;

    fn exception(context: Option<Map>, props: Map) -> ExceptionEvent {
        ExceptionEvent {
            id: Uuid::from_u128(9),
            event: AuditEvent {
                name: "unhandled-exception".to_owned(),
                kind: "action".to_owned(),
                props,
                timestamp_ms: 1_700_000_000_000,
                context,
            },
            profile_id: Uuid::from_u128(7),
            ip_addr: "10.1.2.3".to_owned(),
        }
    }

    #[test]
    fn report_keeps_the_frontend_context_and_props() {
        let mut context = Map::new();
        context.insert(Value::kw("version"), Value::str("1.4.0"));
        let mut props = Map::new();
        props.insert(Value::kw("hint"), Value::str("boom"));
        props.insert(Value::kw("report"), Value::str("stack"));
        props.insert(Value::kw("href"), Value::str("https://penpot.test/view"));
        let parsed: serde_json::Value = serde_json::from_str(&report_json(
            &exception(Some(context), props),
            "penpot.local",
            "team",
            "https://penpot.test",
            "2.17.0",
        ))
        .expect("json");

        assert_eq!(parsed["~:kind"], "unhandled-exception");
        assert_eq!(
            parsed["~:profile-id"],
            "00000000-0000-0000-0000-000000000007"
        );
        assert_eq!(parsed["~:hint"], "boom");
        assert_eq!(parsed["~:trace"], "stack");
        assert_eq!(parsed["~:tenant"], "team");
        assert_eq!(parsed["~:version"], "2.17.0");
        let context = parsed["~:context"].as_str().expect("context");
        assert!(context.starts_with("{:backend/host \"penpot.local\""));
        assert!(context.contains(":frontend/ip-addr \"10.1.2.3\""));
        assert!(context.contains(":frontend/version \"1.4.0\""));
    }

    #[test]
    fn report_drops_props_it_does_not_have() {
        let parsed: serde_json::Value = serde_json::from_str(&report_json(
            &exception(None, Map::new()),
            "penpot.local",
            "team",
            "https://penpot.test",
            "2.17.0",
        ))
        .expect("json");
        assert!(parsed.get("~:href").is_none());
        assert!(parsed.get("~:hint").is_none());
        assert!(parsed.get("~:trace").is_none());
    }

    #[test]
    fn edn_renders_scalars_and_containers() {
        let value = Value::map([
            (Value::kw("name"), Value::str("a \"quoted\" name")),
            (Value::kw("id"), Value::Uuid(Uuid::nil())),
            (
                Value::kw("list"),
                Value::vector([Value::Integer(1), Value::Bool(true)]),
            ),
        ]);
        let rendered = edn(&value);
        assert!(rendered.contains(":id #uuid \"00000000-0000-0000-0000-000000000000\""));
        assert!(rendered.contains(":list [1 true]"));
        assert!(rendered.contains("\"a \\\"quoted\\\" name\""));
    }

    fn props_with_trace() -> Map {
        let mut props = Map::new();
        props.insert(Value::kw("hint"), Value::str("failed at app.main"));
        props.insert(Value::kw("report"), Value::str("stack"));
        props.insert(Value::kw("href"), Value::str("https://penpot.test/view"));
        props
    }

    #[test]
    fn mattermost_text_follows_the_template() {
        let text = mattermost_text(
            &exception(None, props_with_trace()),
            "penpot.local",
            "team",
            "https://penpot.test/",
            "2.17.0",
        );
        assert!(text.starts_with("#exception | failed at app\\.main\n"));
        assert!(text.contains(
            "/dbg/error/00000000-0000-0000-0000-000000000009 \
             (pid: #ip-00000000-0000-0000-0000-000000000007)"
        ));
        assert!(text.contains("- origin: #audit-log"));
        assert!(text.contains("- href: `https://penpot\\.test/view`"));
        assert!(text.contains("- backend-version: `2.17.0`"));
        assert!(text.contains("```\nTrace:\nstack```"));
    }

    #[test]
    fn mattermost_text_keeps_only_the_present_lines() {
        let text = mattermost_text(&exception(None, Map::new()), "h", "t", "https://p.test", "");
        assert!(!text.contains("- href:"));
        assert!(!text.contains("- backend-version:"));
        assert!(!text.contains("Trace:"));
    }

    #[test]
    fn the_fanout_calls_every_reporter() {
        struct Count(Arc<Mutex<usize>>);

        impl ExceptionReporter for Count {
            fn report(&self, _exception: ExceptionEvent) {
                *self.0.lock().expect("count") += 1;
            }
        }

        let calls = Arc::new(Mutex::new(0));
        let fanout = ExceptionFanout::new(vec![
            Arc::new(Count(Arc::clone(&calls))),
            Arc::new(Count(Arc::clone(&calls))),
        ]);
        fanout.report(exception(None, Map::new()));
        assert_eq!(*calls.lock().expect("count"), 2);
    }
}
