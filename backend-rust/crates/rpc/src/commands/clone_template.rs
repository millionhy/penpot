//! `clone-template`.
//!
//! The command checks the project's edit permission before it reads the
//! template, then runs the same archive pipeline as `import-binfile` and
//! answers the same progress stream. The template bytes come from a
//! [`TemplateSource`] so the RPC crate stays free of filesystem and HTTP
//! details; the server reads `builtin-templates/<id>` or downloads the
//! `:file-uri` of the embedded onboarding entry.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::binfile_import::BinfileImportStore;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::audit::{AuditRow, AuditStore};
use super::binfile_import::{
    import_events, run_import, BinfileImportStorage, ImportSchemaValidation,
};
use super::projects::ProjectStore;
use super::{authentication_required, cause, not_found, params_validation};

/// `schema:template-id` is `::sm/word-string`.
const MAX_TEMPLATE_ID: usize = 250;

/// Resolve one builtin template to its archive bytes.
///
/// `Ok(None)` is an unknown template id; `Err` keeps the transport or
/// filesystem message for the `unexpected-status-code` style failure.
#[async_trait]
pub trait TemplateSource: Send + Sync {
    async fn template(&self, template_id: &str) -> Result<Option<Vec<u8>>, String>;
}

/// Registers `clone-template` over the shared import stores.
pub struct CloneTemplateCommands {
    store: Arc<dyn BinfileImportStore>,
    projects: Arc<dyn ProjectStore>,
    templates: Arc<dyn TemplateSource>,
    storage: Arc<dyn BinfileImportStorage>,
    limits: binfile::ArchiveLimits,
    enabled_features: BTreeSet<String>,
    schema_validation: ImportSchemaValidation,
    audit: Option<Arc<dyn AuditStore>>,
    clock: Clock,
}

impl CloneTemplateCommands {
    #[must_use]
    pub fn new(
        store: Arc<dyn BinfileImportStore>,
        projects: Arc<dyn ProjectStore>,
        templates: Arc<dyn TemplateSource>,
        storage: Arc<dyn BinfileImportStorage>,
        limits: binfile::ArchiveLimits,
    ) -> Self {
        Self {
            store,
            projects,
            templates,
            storage,
            limits,
            enabled_features: BTreeSet::new(),
            schema_validation: ImportSchemaValidation::default(),
            audit: None,
            clock: Arc::new(system_now_ms),
        }
    }

    #[must_use]
    pub fn with_enabled_features(mut self, features: BTreeSet<String>) -> Self {
        self.enabled_features = features;
        self
    }

    /// The template path runs the same `save-file!` schema step as import.
    #[must_use]
    pub fn with_file_schema_validation(mut self, strict: bool, soft: bool) -> Self {
        self.schema_validation = ImportSchemaValidation { strict, soft };
        self
    }

    /// `audit/submit` runs only when the `audit-log` flag is on; the server
    /// passes the store in that case and leaves it out otherwise.
    #[must_use]
    pub fn with_audit(mut self, audit: Arc<dyn AuditStore>) -> Self {
        self.audit = Some(audit);
        self
    }

    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let projects = Arc::clone(&self.projects);
        let templates = Arc::clone(&self.templates);
        let storage = Arc::clone(&self.storage);
        let limits = self.limits;
        let enabled = self.enabled_features.clone();
        let schema_validation = self.schema_validation;
        let audit = self.audit.clone();
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("clone-template", move |ctx| {
                clone_template(
                    Arc::clone(&store),
                    Arc::clone(&projects),
                    Arc::clone(&templates),
                    Arc::clone(&storage),
                    limits,
                    enabled.clone(),
                    schema_validation,
                    audit.clone(),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("project-id", ParamKind::Uuid),
                ParamSpec::required("template-id", ParamKind::Str),
            ])),
        );
    }
}

#[allow(clippy::too_many_arguments, reason = "one command with its stores")]
fn clone_template(
    store: Arc<dyn BinfileImportStore>,
    projects: Arc<dyn ProjectStore>,
    templates: Arc<dyn TemplateSource>,
    storage: Arc<dyn BinfileImportStorage>,
    limits: binfile::ArchiveLimits,
    enabled_features: BTreeSet<String>,
    schema_validation: ImportSchemaValidation,
    audit: Option<Arc<dyn AuditStore>>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let project_id = ctx
            .param("project-id")
            .and_then(Value::as_uuid)
            .ok_or_else(params_validation)?;
        let template_id = template_id(&ctx)?;

        // The reference checks the project before it looks the template up,
        // so an unknown project never reaches the template source.
        match projects.project_permissions(profile_id, project_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }

        let Some(bytes) = templates.template(template_id).await.map_err(|error| {
            cause(
                "internal",
                "template-download-failed",
                Some(&format!("unable to read the template: {error}")),
            )
        })?
        else {
            return Err(cause(
                "not-found",
                "template-not-found",
                Some("template not found"),
            ));
        };

        let version = if bytes.starts_with(b"PK\x03\x04") {
            3
        } else {
            1
        };
        let timestamp_ms = clock();
        let outcome = run_import(
            store.as_ref(),
            projects.as_ref(),
            storage.as_ref(),
            &limits,
            &enabled_features,
            schema_validation,
            &bytes,
            version,
            profile_id,
            project_id,
            timestamp_ms,
            None,
        )
        .await?;

        if let Some(audit) = audit {
            let now_ms = clock();
            let rows = outcome
                .write
                .files
                .iter()
                .map(|file| {
                    create_file_event(
                        &ctx,
                        profile_id,
                        project_id,
                        template_id,
                        file.file.id,
                        now_ms,
                    )
                })
                .collect();
            if let Err(error) = audit.insert(rows).await {
                tracing::warn!("clone-template audit event failed: {error:?}");
            }
        }

        Ok(CommandResult::sse(import_events(&outcome)))
    })
}

fn template_id(ctx: &CommandContext) -> Result<&str, Cause> {
    match ctx.param("template-id") {
        Some(Value::Str(id)) => {
            let id = id.trim();
            if id.is_empty() || id.chars().count() > MAX_TEMPLATE_ID {
                return Err(params_validation());
            }
            Ok(id)
        }
        _ => Err(params_validation()),
    }
}

/// `audit/submit` of `{:name "create-file"}` for one imported file.
fn create_file_event(
    ctx: &CommandContext,
    profile_id: Uuid,
    project_id: Uuid,
    template_id: &str,
    file_id: Uuid,
    now_ms: i64,
) -> AuditRow {
    AuditRow {
        id: Uuid::new_v4(),
        name: "create-file".to_owned(),
        source: "backend".to_owned(),
        kind: "action".to_owned(),
        tracked_at_ms: now_ms,
        created_at_ms: now_ms,
        profile_id,
        ip_addr: ctx.client_ip.clone().unwrap_or_else(|| "0.0.0.0".into()),
        props: Value::map([
            (Value::kw("project-id"), Value::Uuid(project_id)),
            (Value::kw("template-id"), Value::str(template_id.to_owned())),
            (Value::kw("id"), Value::Uuid(file_id)),
        ]),
        context: Value::map([(Value::kw("request-id"), Value::Uuid(ctx.request_id))]),
    }
}

fn system_now_ms() -> i64 {
    session::now_ms()
}
