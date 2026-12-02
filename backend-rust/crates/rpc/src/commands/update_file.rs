//! `update-file`.
//!
//! The command validates the file permission, client/file feature sets and
//! the incoming `revn`/`vern`, then hands the changes to the store, which
//! locks the row, applies them to the latest main blob and persists one
//! `file_change` row. The response keeps only the pre-commit `revn`, matching
//! the Clojure command's public map; lagged rows stay inside the adapter for
//! now.

use std::collections::BTreeSet;
use std::sync::Arc;

use config::FRONTEND_ONLY_FEATURES;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::climit::command_limits;
use crate::context::CommandContext;
use crate::file_update::{FileUpdateInput, FileUpdateStore, ValidationMode};
use crate::notify::{self, NoopNotifier, Notifier};
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;
use crate::webhook_events::{WebhookEvents, UPDATE_FILE_BATCH_MS};

use super::audit::{AuditRow, AuditStore};
use super::file_create::FILE_VERSION;
use super::files::{check_client_features, check_file_features, FileStore};
use super::{authentication_required, not_found, params_validation};

/// Changes that other files of the same team may reference.
const LIBRARY_CHANGE_TYPES: [&str; 13] = [
    "add-color",
    "mod-color",
    "del-color",
    "add-media",
    "mod-media",
    "del-media",
    "add-component",
    "mod-component",
    "del-component",
    "restore-component",
    "add-typography",
    "mod-typography",
    "del-typography",
];

const TOKEN_CHANGE_TYPES: [&str; 8] = [
    "set-tokens-lib",
    "set-token",
    "set-token-set",
    "set-token-theme",
    "rename-token-set-group",
    "move-token-set",
    "move-token-set-group",
    "set-base-font-size",
];

const FILE_CHANGE_TYPES: [&str; 5] = [
    "add-obj",
    "mod-obj",
    "del-obj",
    "reg-objects",
    "mov-objects",
];

/// Registers `update-file`.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one bool per reference flag, kept separate for clarity"
)]
pub struct UpdateFileCommands {
    pub store: Arc<dyn FileStore>,
    pub updates: Arc<dyn FileUpdateStore>,
    notifier: Arc<dyn Notifier>,
    enabled_features: BTreeSet<String>,
    audit: Option<Arc<dyn AuditStore>>,
    webhooks: Option<Arc<dyn WebhookEvents>>,
    clock: Clock,
    file_validation: bool,
    soft_file_validation: bool,
    file_schema_validation: bool,
    soft_file_schema_validation: bool,
}

impl UpdateFileCommands {
    #[must_use]
    pub fn new(store: Arc<dyn FileStore>, updates: Arc<dyn FileUpdateStore>) -> Self {
        Self {
            store,
            updates,
            notifier: Arc::new(NoopNotifier),
            enabled_features: BTreeSet::new(),
            audit: None,
            webhooks: None,
            clock: Arc::new(system_now_ms),
            file_validation: false,
            soft_file_validation: false,
            file_schema_validation: false,
            soft_file_schema_validation: false,
        }
    }

    #[must_use]
    pub fn with_notifier(mut self, notifier: Arc<dyn Notifier>) -> Self {
        self.notifier = notifier;
        self
    }

    #[must_use]
    pub fn with_enabled_features(mut self, features: BTreeSet<String>) -> Self {
        self.enabled_features = features;
        self
    }

    /// `audit/submit` runs only when the `audit-log` flag is on; the server
    /// passes the store in that case and leaves it out otherwise.
    #[must_use]
    pub fn with_audit(mut self, audit: Arc<dyn AuditStore>) -> Self {
        self.audit = Some(audit);
        self
    }

    /// `::webhooks/event?` runs only when the `webhooks` flag is on.
    #[must_use]
    pub fn with_webhooks(mut self, webhooks: Arc<dyn WebhookEvents>) -> Self {
        self.webhooks = Some(webhooks);
        self
    }

    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// `file-validation` and `soft-file-validation` flags. The strict pass
    /// is still skipped by the per-request `skip-validate` parameter.
    #[must_use]
    pub fn with_file_validation(mut self, strict: bool, soft: bool) -> Self {
        self.file_validation = strict;
        self.soft_file_validation = soft;
        self
    }

    #[must_use]
    pub fn with_file_schema_validation(mut self, strict: bool, soft: bool) -> Self {
        self.file_schema_validation = strict;
        self.soft_file_schema_validation = soft;
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let updates = Arc::clone(&self.updates);
        let notifier = Arc::clone(&self.notifier);
        let enabled = self.enabled_features.clone();
        let audit = self.audit.clone();
        let webhooks = self.webhooks.clone();
        let clock = Arc::clone(&self.clock);
        let file_validation = self.file_validation;
        let soft_file_validation = self.soft_file_validation;
        let file_schema_validation = self.file_schema_validation;
        let soft_file_schema_validation = self.soft_file_schema_validation;
        registry.register(
            Command::new("update-file", move |ctx| {
                update_file(
                    Arc::clone(&store),
                    Arc::clone(&updates),
                    Arc::clone(&notifier),
                    enabled.clone(),
                    audit.clone(),
                    webhooks.clone(),
                    Arc::clone(&clock),
                    file_validation,
                    soft_file_validation,
                    file_schema_validation,
                    soft_file_schema_validation,
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::required("session-id", ParamKind::Uuid),
                ParamSpec::required("revn", ParamKind::Int),
                ParamSpec::required("vern", ParamKind::Int),
                ParamSpec::optional("features", ParamKind::Any),
                ParamSpec::optional("changes", ParamKind::Vec(Box::new(ParamKind::Any))),
                ParamSpec::optional(
                    "changes-with-metadata",
                    ParamKind::Vec(Box::new(ParamKind::Any)),
                ),
                ParamSpec::optional("skip-validate", ParamKind::Bool),
            ]))
            .climits(command_limits("update-file")),
        );
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one command validates, writes, notifies and records the event"
)]
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "one bool per reference flag, kept separate for clarity"
)]
fn update_file(
    store: Arc<dyn FileStore>,
    updates: Arc<dyn FileUpdateStore>,
    notifier: Arc<dyn Notifier>,
    enabled_features: BTreeSet<String>,
    audit: Option<Arc<dyn AuditStore>>,
    webhooks: Option<Arc<dyn WebhookEvents>>,
    clock: Clock,
    file_validation: bool,
    soft_file_validation: bool,
    file_schema_validation: bool,
    soft_file_schema_validation: bool,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "id")?;
        let session_id = required_uuid(&ctx, "session-id")?;
        let revn = required_i64(&ctx, "revn")?;
        let vern = required_i64(&ctx, "vern")?;
        if revn < 0 || vern < 0 || vern > i64::from(i32::MAX) {
            return Err(params_validation());
        }
        let vern = i32::try_from(vern).map_err(|_| params_validation())?;

        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let Some(file) = store.file_bundle(file_id).await? else {
            return Err(not_found());
        };
        if file
            .version
            .is_some_and(|version| i64::from(version) > FILE_VERSION)
        {
            return Err(Cause::error(Value::map([
                (Value::kw("type"), Value::kw("restriction")),
                (Value::kw("code"), Value::kw("file-version-not-supported")),
                (
                    Value::kw("hint"),
                    Value::str("file version is greated that the maximum"),
                ),
                (
                    Value::kw("file-version"),
                    Value::Integer(file.version.map_or(0, i64::from)),
                ),
                (Value::kw("max-version"), Value::Integer(FILE_VERSION)),
            ])));
        }

        let enabled = config::team_enabled_from(&enabled_features, &file.team_features);
        check_client_features(&enabled, ctx.param("features"))?;
        check_file_features(&enabled, &file.features)?;

        if vern != file.vern {
            return Err(conflict(
                "vern-conflict",
                "A different version has been restored for the file.",
                revn,
                file.revn,
            ));
        }
        if revn > file.revn {
            return Err(conflict(
                "revn-conflict",
                "The incoming revision number is greater that stored version.",
                revn,
                file.revn,
            ));
        }

        let changes = read_changes(&ctx)?;
        let skip_validate = matches!(ctx.param("skip-validate"), Some(Value::Bool(true)));
        let validation = ValidationMode {
            strict: file_validation && !skip_validate,
            soft: soft_file_validation,
            schema_strict: file_schema_validation && !skip_validate,
            schema_soft: soft_file_schema_validation,
            skip_changes: skip_validate,
        };
        let features = file_features(&enabled, &file.features);
        let team_features = team_feature_update(&features, &file.team_features);
        let timestamp_ms = clock();

        let result = updates
            .write_update(FileUpdateInput {
                file_id,
                profile_id,
                session_id,
                incoming_revn: revn,
                expected_vern: vern,
                features: features.clone(),
                team_features,
                changes: changes.clone(),
                timestamp_ms,
                validation,
            })
            .await?;

        let library: Vec<Value> = changes
            .iter()
            .filter(|change| library_change(change))
            .cloned()
            .collect();
        notifier
            .publish(
                file_id,
                notify::message([
                    (Value::kw("type"), Value::kw("file-change")),
                    (Value::kw("profile-id"), Value::Uuid(profile_id)),
                    (Value::kw("file-id"), Value::Uuid(file_id)),
                    (Value::kw("session-id"), Value::Uuid(session_id)),
                    (Value::kw("revn"), Value::Integer(result.revn + 1)),
                    (Value::kw("vern"), Value::Integer(i64::from(file.vern))),
                    (Value::kw("changes"), Value::vector(changes)),
                ]),
            )
            .await;

        if file.is_shared && !library.is_empty() {
            notifier
                .publish(
                    file.team_id,
                    notify::message([
                        (Value::kw("type"), Value::kw("library-change")),
                        (Value::kw("profile-id"), Value::Uuid(profile_id)),
                        (Value::kw("file-id"), Value::Uuid(file_id)),
                        (Value::kw("session-id"), Value::Uuid(session_id)),
                        (Value::kw("revn"), Value::Integer(result.revn + 1)),
                        (Value::kw("modified-at"), Value::Instant(timestamp_ms)),
                        (Value::kw("changes"), Value::vector(library)),
                    ]),
                )
                .await;
        }

        record_events(
            audit,
            webhooks,
            &ctx,
            profile_id,
            &file,
            &features,
            timestamp_ms,
        )
        .await;

        // The compatible answer is the pre-commit `revn` alone. The Clojure
        // command keeps `:lagged` as map metadata for the webhook/audit
        // layers, and the shell never reads it from the response body.
        Ok(CommandResult::ok(Value::map([(
            Value::kw("revn"),
            Value::Integer(result.revn),
        )])))
    })
}

/// Post-commit audit row and webhook submission. Both are best effort, like
/// the Clojure middleware's `try/catch`.
async fn record_events(
    audit: Option<Arc<dyn AuditStore>>,
    webhooks: Option<Arc<dyn WebhookEvents>>,
    ctx: &CommandContext,
    profile_id: Uuid,
    file: &super::files::FileBundleRow,
    features: &[String],
    now_ms: i64,
) {
    if let Some(audit) = audit {
        let row = update_file_event(ctx, profile_id, file, features, now_ms);
        if let Err(error) = audit.insert(vec![row]).await {
            tracing::warn!("update-file audit event failed: {error:?}");
        }
    }
    if let Some(webhooks) = webhooks {
        let payload = webhook_payload(profile_id, file, features, now_ms);
        let label = format!("rpc:update-file:{profile_id}:{}", file.id);
        if let Err(error) = webhooks
            .submit(payload, label, UPDATE_FILE_BATCH_MS, true)
            .await
        {
            tracing::warn!("update-file webhook submission failed: {error:?}");
        }
    }
}

/// `::audit/replace-props` of `update-file`: the file identity, not the
/// request params, so the event stays small and never carries changes.
fn update_file_event(
    ctx: &CommandContext,
    profile_id: Uuid,
    file: &super::files::FileBundleRow,
    features: &[String],
    now_ms: i64,
) -> AuditRow {
    AuditRow {
        id: Uuid::new_v4(),
        name: "update-file".to_owned(),
        source: "backend".to_owned(),
        kind: "action".to_owned(),
        tracked_at_ms: now_ms,
        created_at_ms: now_ms,
        profile_id,
        ip_addr: ctx.client_ip.clone().unwrap_or_else(|| "0.0.0.0".into()),
        props: file_identity(file, features),
        context: Value::map([(Value::kw("request-id"), Value::Uuid(ctx.request_id))]),
    }
}

/// `::audit/replace-props` shared by the audit row and the webhook payload.
fn file_identity(file: &super::files::FileBundleRow, features: &[String]) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(file.id)),
        (Value::kw("name"), Value::str(file.name.clone())),
        (
            Value::kw("features"),
            Value::vector(features.iter().map(|f| Value::str(f.clone()))),
        ),
        (Value::kw("project-id"), Value::Uuid(file.project_id)),
        (Value::kw("team-id"), Value::Uuid(file.team_id)),
    ])
}

/// Task props of `process-webhook-event`: the RPC event minus the fields
/// `app.loggers.audit/process-event` drops before queueing.
fn webhook_payload(
    profile_id: Uuid,
    file: &super::files::FileBundleRow,
    features: &[String],
    now_ms: i64,
) -> Value {
    Value::map([
        (Value::kw("name"), Value::str("update-file")),
        (Value::kw("profile-id"), Value::Uuid(profile_id)),
        (Value::kw("props"), file_identity(file, features)),
        (Value::kw("created-at"), Value::Instant(now_ms)),
        (Value::kw("tracked-at"), Value::Instant(now_ms)),
    ])
}

fn library_change(change: &Value) -> bool {
    let Some(kind) = change.get_kw("type").and_then(Value::as_keyword) else {
        return false;
    };
    LIBRARY_CHANGE_TYPES.contains(&kind)
        || TOKEN_CHANGE_TYPES.contains(&kind)
        || FILE_CHANGE_TYPES.contains(&kind)
}

fn read_changes(ctx: &CommandContext) -> Result<Vec<Value>, Cause> {
    if let Some(Value::List(entries) | Value::Array(entries)) = ctx.param("changes-with-metadata") {
        let mut changes = Vec::new();
        for entry in entries {
            let Some(items) = entry.get_kw("changes").and_then(Value::items) else {
                return Err(params_validation());
            };
            changes.extend(items.into_iter().cloned());
        }
        return Ok(changes);
    }
    match ctx.param("changes") {
        Some(Value::List(items) | Value::Array(items)) => Ok(items.clone()),
        Some(Value::Nil) | None => Ok(Vec::new()),
        Some(_) => Err(params_validation()),
    }
}

fn file_features(enabled: &BTreeSet<String>, stored: &[String]) -> Vec<String> {
    let mut features: BTreeSet<String> = enabled
        .iter()
        .filter(|feature| !FRONTEND_ONLY_FEATURES.contains(&feature.as_str()))
        .cloned()
        .collect();
    features.extend(stored.iter().cloned());
    features.into_iter().collect()
}

/// `(features - team-features) - no-team-inheritable-features`, expressed as
/// the merged set to write back. `None` means the team already has every
/// inheritable feature, so no UPDATE is needed.
pub fn team_feature_update(features: &[String], team: &[String]) -> Option<Vec<String>> {
    let team: BTreeSet<&str> = team.iter().map(String::as_str).collect();
    let missing: BTreeSet<&str> = features
        .iter()
        .map(String::as_str)
        .filter(|feature| !team.contains(feature))
        .filter(|feature| !config::NO_TEAM_INHERITABLE_FEATURES.contains(feature))
        .collect();
    if missing.is_empty() {
        return None;
    }
    let mut merged: BTreeSet<String> = team.iter().map(|value| (*value).to_owned()).collect();
    merged.extend(features.iter().cloned());
    merged.retain(|feature| !config::NO_TEAM_INHERITABLE_FEATURES.contains(&feature.as_str()));
    Some(merged.into_iter().collect())
}

fn required_uuid(ctx: &CommandContext, name: &str) -> Result<Uuid, Cause> {
    ctx.param(name)
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)
}

fn required_i64(ctx: &CommandContext, name: &str) -> Result<i64, Cause> {
    ctx.param(name)
        .and_then(Value::as_i64)
        .ok_or_else(params_validation)
}

fn conflict(code: &str, hint: &str, incoming: i64, stored: i64) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw(code)),
        (Value::kw("hint"), Value::str(hint)),
        (
            Value::kw("context"),
            Value::map([
                (Value::kw("incoming-revn"), Value::Integer(incoming)),
                (Value::kw("stored-revn"), Value::Integer(stored)),
            ]),
        ),
    ]))
}

fn system_now_ms() -> i64 {
    session::now_ms()
}

#[cfg(test)]
mod tests {
    use super::team_feature_update;

    fn owned(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn team_feature_update_is_none_when_nothing_is_missing() {
        let team = owned(&["components/v2", "styles/v2"]);
        assert_eq!(team_feature_update(&owned(&["components/v2"]), &team), None);
    }

    #[test]
    fn team_feature_update_unions_only_inheritable_features() {
        let team = owned(&["components/v2"]);
        let merged = team_feature_update(
            &owned(&["components/v2", "styles/v2", "fdata/path-data"]),
            &team,
        )
        .expect("missing styles/v2");
        assert_eq!(merged, owned(&["components/v2", "styles/v2"]));
    }

    #[test]
    fn team_feature_update_ignores_non_inheritable_features() {
        let team = owned(&["components/v2"]);
        assert_eq!(
            team_feature_update(&owned(&["fdata/path-data"]), &team),
            None
        );
    }
}
