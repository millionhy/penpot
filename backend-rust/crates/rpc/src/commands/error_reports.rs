//! Error report browsing (M106).
//!
//! Ports `app.rpc.commands.error-reports`: both commands accept only an
//! access token carrying `error-reports:read`. The list command pages by
//! `(created_at, id)` and the detail command merges the stored transit
//! content over the row columns.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use super::{cause, params_validation};
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{AuthPolicy, Command, HandlerFuture, Registry};
use crate::response::CommandResult;

/// `max-limit` of `schema:get-error-reports-params`.
pub const MAX_LIMIT: i64 = 200;
/// `default-limit` of `schema:get-error-reports-params`.
pub const DEFAULT_LIMIT: i64 = 50;

/// `error-reports:read` of both commands.
const PERMISSION: &str = "error-reports:read";

/// `source` column values to their public names.
const SOURCES: [(i32, &str); 5] = [
    (1, "legacy-v1"),
    (2, "legacy-v2"),
    (3, "logging"),
    (4, "audit-log"),
    (5, "rlimit"),
];

/// One decoded `get-error-reports` filter set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ErrorReportQuery {
    pub since_ms: Option<i64>,
    pub since_id: Option<Uuid>,
    pub until_ms: Option<i64>,
    /// Already incremented by one so the caller can detect another page.
    pub limit: i64,
    pub source: Option<i32>,
    pub profile_id: Option<String>,
    pub kind: Option<String>,
    pub tenant: Option<String>,
    pub version: Option<String>,
    pub hint: Option<String>,
}

/// One summary row of `get-error-reports`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorReportRow {
    pub id: Uuid,
    pub created_at_ms: i64,
    pub source: Option<i32>,
    pub profile_id: Option<String>,
    pub kind: Option<String>,
    pub tenant: Option<String>,
    pub version: Option<String>,
    pub hint: Option<String>,
}

/// One `get-error-report` row, with `content` still in transit JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorReportDetail {
    pub id: Uuid,
    pub created_at_ms: i64,
    pub source: Option<i32>,
    pub content: String,
}

/// The reads of `app.rpc.commands.error-reports`.
#[async_trait]
pub trait ErrorReportStore: Send + Sync {
    /// Rows ordered by `(created_at, id)`, at most `query.limit`.
    async fn list_error_reports(
        &self,
        query: &ErrorReportQuery,
    ) -> Result<Vec<ErrorReportRow>, Cause>;

    /// One row by id, including the raw transit content.
    async fn error_report(&self, id: Uuid) -> Result<Option<ErrorReportDetail>, Cause>;
}

/// Registers the M106 error report reads.
pub struct ErrorReportCommands {
    pub store: Arc<dyn ErrorReportStore>,
}

impl ErrorReportCommands {
    #[must_use]
    pub fn new(store: Arc<dyn ErrorReportStore>) -> Self {
        Self { store }
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-error-reports", move |ctx| {
                list_error_reports(Arc::clone(&store), ctx)
            })
            .auth(AuthPolicy::token([PERMISSION]))
            .params(ParamSchema::new([
                ParamSpec::optional("since", ParamKind::Instant),
                ParamSpec::optional("since-id", ParamKind::Uuid),
                ParamSpec::optional("until", ParamKind::Instant),
                ParamSpec::optional("limit", ParamKind::Int),
                ParamSpec::optional("source", ParamKind::Str),
                ParamSpec::optional("profile-id", ParamKind::Str),
                ParamSpec::optional("kind", ParamKind::Str),
                ParamSpec::optional("tenant", ParamKind::Str),
                ParamSpec::optional("version", ParamKind::Str),
                ParamSpec::optional("hint", ParamKind::Str),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-error-report", move |ctx| {
                error_report(Arc::clone(&store), ctx)
            })
            .auth(AuthPolicy::token([PERMISSION]))
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );
    }
}

fn list_error_reports(store: Arc<dyn ErrorReportStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let limit = match ctx.param("limit") {
            None => DEFAULT_LIMIT,
            Some(value) => match value.as_i64() {
                Some(limit) if (1..=MAX_LIMIT).contains(&limit) => limit,
                _ => return Err(params_validation()),
            },
        };
        let source = ctx
            .param("source")
            .and_then(Value::as_str)
            .and_then(source_id);
        let query = ErrorReportQuery {
            since_ms: ctx.param("since").and_then(Value::as_i64),
            since_id: ctx.param("since-id").and_then(Value::as_uuid),
            until_ms: ctx.param("until").and_then(Value::as_i64),
            limit: limit.saturating_add(1),
            source,
            profile_id: text_param(&ctx, "profile-id"),
            kind: text_param(&ctx, "kind"),
            tenant: text_param(&ctx, "tenant"),
            version: text_param(&ctx, "version"),
            hint: text_param(&ctx, "hint"),
        };
        let rows = store.list_error_reports(&query).await?;
        let has_more = i64::try_from(rows.len()).unwrap_or(i64::MAX) > limit;
        let take = usize::try_from(limit).unwrap_or(rows.len());
        let items: Vec<Value> = rows.iter().take(take).map(summary_map).collect();
        let last = rows.iter().take(take).next_back();
        let (next_since, next_id) = match (has_more, last) {
            (true, Some(last)) => (Value::Instant(last.created_at_ms), Value::Uuid(last.id)),
            _ => (Value::Nil, Value::Nil),
        };
        let entries = vec![
            (Value::kw("items"), Value::vector(items)),
            (Value::kw("next-since"), next_since),
            (Value::kw("next-id"), next_id),
        ];
        Ok(CommandResult::ok(Value::map(entries)))
    })
}

fn error_report(store: Arc<dyn ErrorReportStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let id = ctx
            .param("id")
            .and_then(Value::as_uuid)
            .ok_or_else(params_validation)?;
        let Some(detail) = store.error_report(id).await? else {
            return Err(cause(
                "not-found",
                "report-not-found",
                Some(&format!("error report {id} not found")),
            ));
        };
        let decoded = transit::decode(&detail.content).map_err(|_| {
            cause(
                "internal",
                "invalid-error-report-content",
                Some("the error report content could not be decoded"),
            )
        })?;
        let Value::Map(content) = decoded else {
            return Err(cause(
                "internal",
                "invalid-error-report-content",
                Some("the error report content is not a map"),
            ));
        };
        Ok(CommandResult::ok(detail_map(&detail, &content)))
    })
}

/// `(-> report (dissoc :content) (merge content) (update :source source->name)
/// (assoc :kind (or (:kind content) (:origin content)))
/// (assoc :version (:version content)) d/without-nils)`.
fn detail_map(detail: &ErrorReportDetail, content: &transit::Map) -> Value {
    let mut result = transit::Map::new();
    result.insert(Value::kw("id"), Value::Uuid(detail.id));
    result.insert(
        Value::kw("created-at"),
        Value::Instant(detail.created_at_ms),
    );
    result.insert(
        Value::kw("source"),
        detail
            .source
            .map_or(Value::Nil, |source| Value::Integer(i64::from(source))),
    );
    for (key, value) in content.iter() {
        result.insert(key.clone(), value.clone());
    }

    // `source->name` runs on the merged map, so a content-provided `:source`
    // wins over the row column exactly as it does in Clojure.
    let source = match result.get_kw("source") {
        Some(Value::Integer(id)) => source_name(i32::try_from(*id).ok()),
        Some(Value::Str(text)) => format!("unknown-{text}"),
        _ => "unknown-".to_owned(),
    };
    result.insert(Value::kw("source"), Value::str(source));

    let kind = content
        .get_kw("kind")
        .or_else(|| content.get_kw("origin"))
        .cloned()
        .unwrap_or(Value::Nil);
    result.insert(Value::kw("kind"), kind);
    result.insert(
        Value::kw("version"),
        content.get_kw("version").cloned().unwrap_or(Value::Nil),
    );

    let entries: Vec<(Value, Value)> = result
        .iter()
        .filter(|(_, value)| !matches!(value, Value::Nil))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    Value::map(entries)
}

fn text_param(ctx: &CommandContext, name: &str) -> Option<String> {
    ctx.param(name).and_then(Value::as_str).map(str::to_owned)
}

fn summary_map(row: &ErrorReportRow) -> Value {
    let mut entries = vec![
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("source"), Value::str(source_name(row.source))),
    ];
    push_text(&mut entries, "profile-id", row.profile_id.as_deref());
    push_text(&mut entries, "kind", row.kind.as_deref());
    push_text(&mut entries, "tenant", row.tenant.as_deref());
    push_text(&mut entries, "version", row.version.as_deref());
    push_text(&mut entries, "hint", row.hint.as_deref());
    Value::map(entries)
}

fn push_text(entries: &mut Vec<(Value, Value)>, name: &str, value: Option<&str>) {
    if let Some(value) = value {
        entries.push((Value::kw(name), Value::str(value.to_owned())));
    }
}

fn source_name(source: Option<i32>) -> String {
    match source {
        Some(id) => SOURCES
            .iter()
            .find(|(value, _)| *value == id)
            .map_or_else(|| format!("unknown-{id}"), |(_, name)| (*name).to_owned()),
        None => "unknown-".to_owned(),
    }
}

fn source_id(name: &str) -> Option<i32> {
    SOURCES
        .iter()
        .find(|(_, value)| *value == name)
        .map(|(id, _)| *id)
}

#[cfg(test)]
mod tests {
    use super::{detail_map, source_id, source_name, ErrorReportDetail};
    use transit::Value;
    use uuid::Uuid;

    #[test]
    fn source_names_round_trip() {
        assert_eq!(source_name(Some(3)), "logging");
        assert_eq!(source_name(Some(9)), "unknown-9");
        assert_eq!(source_name(None), "unknown-");
        assert_eq!(source_id("audit-log"), Some(4));
        assert_eq!(source_id("nope"), None);
    }

    fn detail(source: Option<i32>) -> ErrorReportDetail {
        ErrorReportDetail {
            id: Uuid::from_u128(7),
            created_at_ms: 1_700_000_000_000,
            source,
            content: String::new(),
        }
    }

    #[test]
    fn detail_merges_content_and_falls_back_to_origin() {
        let content = transit::decode(
            r#"["^ ","~:origin","handler","~:tenant","acme","~:profile-id","p-1","~:hint","boom"]"#,
        )
        .expect("content");
        let Value::Map(content) = content else {
            panic!("map");
        };
        let value = detail_map(&detail(Some(3)), &content);
        assert_eq!(
            value.get_kw("kind").and_then(Value::as_str),
            Some("handler")
        );
        assert_eq!(
            value.get_kw("origin").and_then(Value::as_str),
            Some("handler"),
            "origin stays in the merged map"
        );
        assert_eq!(
            value.get_kw("source").and_then(Value::as_str),
            Some("logging")
        );
        assert_eq!(value.get_kw("tenant").and_then(Value::as_str), Some("acme"));
        assert_eq!(value.get_kw("version"), None, "absent version is dropped");
    }

    #[test]
    fn detail_prefers_kind_and_content_version() {
        let content = transit::decode(
            r#"["^ ","~:kind","kind-1","~:origin","origin-1","~:version","1.2.3"]"#,
        )
        .expect("content");
        let Value::Map(content) = content else {
            panic!("map");
        };
        let value = detail_map(&detail(None), &content);
        assert_eq!(value.get_kw("kind").and_then(Value::as_str), Some("kind-1"));
        assert_eq!(
            value.get_kw("version").and_then(Value::as_str),
            Some("1.2.3")
        );
        assert_eq!(
            value.get_kw("source").and_then(Value::as_str),
            Some("unknown-"),
            "a null source column still names itself"
        );
    }
}
