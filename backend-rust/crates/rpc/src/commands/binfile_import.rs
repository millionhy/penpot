//! `import-binfile`.
//!
//! The command reads a v1 or v3 binfile from a multipart upload or a finished
//! chunked-upload session, uploads every storage object, writes the rows in
//! one store transaction and answers the progress stream. Imported files run
//! the migration pass and, when the schema flags are on, the data schema
//! check that `save-file!` performs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use async_trait::async_trait;
use config::FRONTEND_ONLY_FEATURES;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::binfile_import::{BinfileImportSessions, BinfileImportStore};
use crate::climit::command_limits;
use crate::context::CommandContext;
use crate::file_migrations;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::{CommandResult, SseEvent};

use super::files::{read_upload_chunks, ready_chunks, FileBlobStore};
use super::projects::ProjectStore;
use super::{authentication_required, cause, not_found, params_validation};

/// Storage writes `import-binfile` needs before the transaction.
#[async_trait]
pub trait BinfileImportStorage: Send + Sync {
    /// Put one archive object in its bucket and return the storage object id.
    async fn put_import_object(
        &self,
        content: Vec<u8>,
        content_type: &str,
        bucket: &str,
        touched_at_ms: i64,
    ) -> Result<Uuid, String>;
}

/// The two schema flags `save-file!` reads after `process-file`.
///
/// `strict` maps to `file-schema-validation` and rejects the import;
/// `soft` maps to `soft-file-schema-validation` and only logs the errors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ImportSchemaValidation {
    pub strict: bool,
    pub soft: bool,
}

/// Registers `import-binfile`.
///
/// The command reads the archive, uploads every storage object and writes the
/// rows in the store's transaction. v1 and v3 are ported; v2 stays behind a
/// controlled `unsupported-version` error.
pub struct BinfileImportCommands {
    pub store: Arc<dyn BinfileImportStore>,
    pub projects: Arc<dyn ProjectStore>,
    /// Used only for `upload-id` chunk reads.
    pub sessions: Arc<dyn BinfileImportSessions>,
    pub blobs: Option<Arc<dyn FileBlobStore>>,
    pub storage: Arc<dyn BinfileImportStorage>,
    pub limits: binfile::ArchiveLimits,
    enabled_features: BTreeSet<String>,
    schema_validation: ImportSchemaValidation,
    clock: Clock,
}

impl BinfileImportCommands {
    #[must_use]
    pub fn new(
        store: Arc<dyn BinfileImportStore>,
        projects: Arc<dyn ProjectStore>,
        sessions: Arc<dyn BinfileImportSessions>,
        storage: Arc<dyn BinfileImportStorage>,
        limits: binfile::ArchiveLimits,
    ) -> Self {
        Self {
            store,
            projects,
            sessions,
            blobs: None,
            storage,
            limits,
            enabled_features: BTreeSet::new(),
            schema_validation: ImportSchemaValidation::default(),
            clock: Arc::new(system_now_ms),
        }
    }

    #[must_use]
    pub fn with_blob_store(mut self, blobs: Arc<dyn FileBlobStore>) -> Self {
        self.blobs = Some(blobs);
        self
    }

    #[must_use]
    pub fn with_enabled_features(mut self, features: BTreeSet<String>) -> Self {
        self.enabled_features = features;
        self
    }

    /// Mirrors `UpdateFileCommands::with_file_schema_validation`.
    #[must_use]
    pub fn with_file_schema_validation(mut self, strict: bool, soft: bool) -> Self {
        self.schema_validation = ImportSchemaValidation { strict, soft };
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
        let sessions = Arc::clone(&self.sessions);
        let blobs = self.blobs.clone();
        let storage = Arc::clone(&self.storage);
        let limits = self.limits;
        let enabled = self.enabled_features.clone();
        let schema_validation = self.schema_validation;
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("import-binfile", move |ctx| {
                import_binfile(
                    Arc::clone(&store),
                    Arc::clone(&projects),
                    Arc::clone(&sessions),
                    blobs.clone(),
                    Arc::clone(&storage),
                    limits,
                    enabled.clone(),
                    schema_validation,
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("name", ParamKind::Any),
                ParamSpec::required("project-id", ParamKind::Uuid),
                ParamSpec::optional("version", ParamKind::Int),
                ParamSpec::optional("file", ParamKind::Any),
                ParamSpec::optional("upload-id", ParamKind::Uuid),
            ]))
            .climits(command_limits("import-binfile")),
        );
    }
}

#[allow(clippy::too_many_arguments, reason = "one command with its stores")]
fn import_binfile(
    store: Arc<dyn BinfileImportStore>,
    projects: Arc<dyn ProjectStore>,
    sessions: Arc<dyn BinfileImportSessions>,
    blobs: Option<Arc<dyn FileBlobStore>>,
    storage: Arc<dyn BinfileImportStorage>,
    limits: binfile::ArchiveLimits,
    enabled_features: BTreeSet<String>,
    schema_validation: ImportSchemaValidation,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let project_id = ctx
            .param("project-id")
            .and_then(Value::as_uuid)
            .ok_or_else(params_validation)?;
        validate_name(ctx.param("name"))?;
        match projects.project_permissions(profile_id, project_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let bytes =
            read_import_bytes(&ctx, sessions.as_ref(), blobs.as_deref(), profile_id).await?;
        let version = match ctx.param("version").and_then(Value::as_i64) {
            Some(version) => version,
            None if bytes.starts_with(b"PK\x03\x04") => 3,
            None => 1,
        };
        let name = ctx.param("name").and_then(Value::as_str);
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
            clock(),
            name,
        )
        .await?;

        Ok(CommandResult::sse(import_events(&outcome))
            .with_props(import_audit_props(&outcome.write)))
    })
}

/// `::audit/props` of `import-binfile`: the archive manifest identity.
///
/// `file` is set to nil so the uploaded descriptor never lands in the
/// event; `clean-props` then drops every nil, matching the Clojure result.
fn import_audit_props(write: &binfile::ImportWritePlan) -> Value {
    let file = write.files.first().map(|entry| &entry.file);
    let generated_by = file
        .and_then(|file| file.generated_by.clone())
        .map_or(Value::Nil, Value::str);
    let referer = file
        .and_then(|file| file.referer.clone())
        .map_or(Value::Nil, Value::str);
    Value::map([
        (Value::kw("file"), Value::Nil),
        (Value::kw("generated-by"), generated_by),
        (Value::kw("referer"), referer),
    ])
}

/// What one import wrote, plus the parsed archive information the progress
/// stream and the `end` event need.
pub(crate) struct ImportOutcome {
    pub write: binfile::ImportWritePlan,
    /// `None` for v1, which has no manifest.
    pub plan: Option<binfile::ImportPlan>,
    pub resolution: binfile::Resolution,
}

/// The archive pipeline both `import-binfile` and `clone-template` run.
#[allow(clippy::too_many_arguments, reason = "one pipeline with its stores")]
pub(crate) async fn run_import(
    store: &dyn BinfileImportStore,
    projects: &dyn ProjectStore,
    storage: &dyn BinfileImportStorage,
    limits: &binfile::ArchiveLimits,
    enabled_features: &BTreeSet<String>,
    schema_validation: ImportSchemaValidation,
    bytes: &[u8],
    version: i64,
    profile_id: Uuid,
    project_id: Uuid,
    timestamp_ms: i64,
    name: Option<&str>,
) -> Result<ImportOutcome, Cause> {
    match version {
        1 => {
            run_import_v1(
                store,
                projects,
                storage,
                limits,
                enabled_features,
                schema_validation,
                bytes,
                profile_id,
                project_id,
                timestamp_ms,
                name,
            )
            .await
        }
        3 => {
            run_import_v3(
                store,
                projects,
                storage,
                limits,
                enabled_features,
                schema_validation,
                bytes,
                profile_id,
                project_id,
                timestamp_ms,
            )
            .await
        }
        _ => Err(cause(
            "validation",
            "unsupported-version",
            Some(&format!("binfile v{version} is not ported yet")),
        )),
    }
}

#[allow(clippy::too_many_arguments, reason = "one pipeline with its stores")]
async fn run_import_v3(
    store: &dyn BinfileImportStore,
    projects: &dyn ProjectStore,
    storage: &dyn BinfileImportStorage,
    limits: &binfile::ArchiveLimits,
    enabled_features: &BTreeSet<String>,
    schema_validation: ImportSchemaValidation,
    bytes: &[u8],
    profile_id: Uuid,
    project_id: Uuid,
    timestamp_ms: i64,
) -> Result<ImportOutcome, Cause> {
    let Some(team_id) = projects.project_team(project_id).await? else {
        return Err(not_found());
    };

    let entries = binfile::read_archive(bytes, limits)
        .map_err(|error| invalid_binfile(&error.to_string()))?;
    let plan =
        binfile::plan_import(&entries).map_err(|error| invalid_binfile(&error.to_string()))?;
    check_supported_features(&plan)?;

    let mut file_ids: BTreeMap<Uuid, Uuid> = plan
        .manifest
        .files
        .iter()
        .map(|file| (file.id, Uuid::new_v4()))
        .collect();
    let mut object_ids = BTreeMap::new();
    for object in &plan.objects {
        let Some(content) = entries.get(&object.binary) else {
            return Err(invalid_binfile(&format!(
                "storage object {} is missing from the archive",
                object.id
            )));
        };
        let id = storage
            .put_import_object(
                content.clone(),
                &object.content_type,
                &object.bucket,
                timestamp_ms,
            )
            .await
            .map_err(|error| {
                cause(
                    "internal",
                    "binfile-storage-write-failed",
                    Some(&format!("the storage object could not be written: {error}")),
                )
            })?;
        object_ids.insert(object.id, id);
    }

    let (matches, decisions) = resolve_external_libraries(
        store,
        team_id,
        profile_id,
        &plan.manifest.external_libraries,
    )
    .await?;
    for (old_library, target) in &decisions {
        file_ids.insert(*old_library, *target);
    }
    let files_info: BTreeMap<Uuid, String> = plan
        .manifest
        .files
        .iter()
        .filter_map(|file| file_ids.get(&file.id).map(|id| (*id, file.name.clone())))
        .collect();
    let resolution = binfile::build_resolution(
        &plan.manifest.external_libraries,
        &file_ids,
        &files_info,
        &matches,
        &decisions,
    );

    let mut write =
        binfile::plan_write(&entries, &plan, &file_ids, &object_ids, timestamp_ms, false)
            .map_err(|error| invalid_binfile(&error.to_string()))?;
    apply_file_migrations(&mut write)?;
    validate_imported_files(&write, schema_validation)?;
    append_library_relations(&mut write, &plan, &file_ids, &decisions);
    merge_file_features(store, team_id, enabled_features, &mut write).await?;
    store
        .write_import(&write, profile_id, project_id, timestamp_ms)
        .await?;
    Ok(ImportOutcome {
        write,
        plan: Some(plan),
        resolution,
    })
}

/// v1 pipeline: decode the binary stream, upload the embedded storage
/// objects, then plan and write the rows in one transaction.
#[allow(clippy::too_many_arguments, reason = "one pipeline with its stores")]
async fn run_import_v1(
    store: &dyn BinfileImportStore,
    projects: &dyn ProjectStore,
    storage: &dyn BinfileImportStorage,
    limits: &binfile::ArchiveLimits,
    enabled_features: &BTreeSet<String>,
    schema_validation: ImportSchemaValidation,
    bytes: &[u8],
    profile_id: Uuid,
    project_id: Uuid,
    timestamp_ms: i64,
    name: Option<&str>,
) -> Result<ImportOutcome, Cause> {
    let Some(team_id) = projects.project_team(project_id).await? else {
        return Err(not_found());
    };
    let archive =
        binfile::read_v1(bytes, limits).map_err(|error| invalid_v1(&error.to_string()))?;

    let mut ids = binfile::V1WriteIds::default();
    for file in &archive.files {
        ids.files.insert(file.id, Uuid::new_v4());
    }
    let thumbnails = binfile::thumbnail_media_ids(&archive);
    for object in &archive.objects {
        let content_type = object
            .metadata
            .get_kw("content-type")
            .and_then(Value::as_str)
            .unwrap_or("application/octet-stream");
        let bucket = if thumbnails.contains(&object.id) {
            "file-object-thumbnail"
        } else {
            "file-media-object"
        };
        let id = storage
            .put_import_object(object.content.clone(), content_type, bucket, timestamp_ms)
            .await
            .map_err(|error| {
                cause(
                    "internal",
                    "binfile-storage-write-failed",
                    Some(&format!("the storage object could not be written: {error}")),
                )
            })?;
        ids.objects.insert(object.id, id);
    }

    let mut write = binfile::plan_v1_write(&archive, &ids, timestamp_ms, name)
        .map_err(|error| invalid_v1(&error.to_string()))?;
    apply_file_migrations(&mut write)?;
    validate_imported_files(&write, schema_validation)?;
    merge_file_features(store, team_id, enabled_features, &mut write).await?;
    store
        .write_import(&write, profile_id, project_id, timestamp_ms)
        .await?;
    Ok(ImportOutcome {
        write,
        plan: None,
        resolution: binfile::Resolution::default(),
    })
}

/// `process-file`'s migration step. Every imported file starts without
/// `file_migration` rows, so the pass seeds the legacy ids from the declared
/// version, applies the pending transforms and records the full set.
fn apply_file_migrations(write: &mut binfile::ImportWritePlan) -> Result<(), Cause> {
    for file in &mut write.files {
        let mut data = file.file.data.clone();
        let outcome =
            file_migrations::migrate_file(file.file.version, &[], file.file.id, &mut data)?;
        file.file.data = data;
        file.file.version = Some(outcome.version);
        file.file.migrations = outcome.migrations;
        file.file.features.extend(outcome.features);
    }
    Ok(())
}

/// `save-file!`'s schema step. It runs after the migration pass, so the check
/// sees the data the import is about to store. Strict validation fails the
/// whole import before the transaction; soft validation logs and keeps it.
fn validate_imported_files(
    write: &binfile::ImportWritePlan,
    validation: ImportSchemaValidation,
) -> Result<(), Cause> {
    if !validation.strict && !validation.soft {
        return Ok(());
    }
    for file in &write.files {
        let errors = fileschema::validate_file_data(&file.file.data);
        if errors.is_empty() {
            continue;
        }
        if validation.strict {
            return Err(fileschema::schema_invalid(file.file.id, errors));
        }
        tracing::error!(
            file_id = %file.file.id,
            ?errors,
            "file schema validation failed"
        );
    }
    Ok(())
}

/// Team features plus the file's own, minus frontend-only entries.
async fn merge_file_features(
    store: &dyn BinfileImportStore,
    team_id: Uuid,
    enabled_features: &BTreeSet<String>,
    write: &mut binfile::ImportWritePlan,
) -> Result<(), Cause> {
    let team_features = store.team_features(team_id).await?;
    let base_features = config::team_enabled_from(enabled_features, &team_features);
    for file in &mut write.files {
        let mut features = base_features.clone();
        features.extend(file.file.features.iter().cloned());
        features.retain(|feature| !FRONTEND_ONLY_FEATURES.contains(&feature.as_str()));
        file.file.features = features.into_iter().collect();
    }
    Ok(())
}

/// `compute-link-decisions`: a single slug match the caller can edit is
/// auto-linked. The candidates are kept for the `pending` answer even when
/// the caller cannot edit (or when several files share the name).
async fn resolve_external_libraries(
    store: &dyn BinfileImportStore,
    team_id: Uuid,
    profile_id: Uuid,
    libraries: &[binfile::ManifestLibrary],
) -> Result<
    (
        BTreeMap<Uuid, Vec<binfile::SharedLibraryFile>>,
        binfile::LinkDecisions,
    ),
    Cause,
> {
    let mut matches = BTreeMap::new();
    let mut decisions = binfile::LinkDecisions::default();
    for library in libraries {
        if library.slug.is_empty() {
            continue;
        }
        let candidates = store.shared_files_by_slug(team_id, &library.slug).await?;
        if candidates.len() == 1 && store.file_can_edit(profile_id, candidates[0].id).await? {
            decisions.insert(library.id, candidates[0].id);
        }
        matches.insert(library.id, candidates);
    }
    Ok((matches, decisions))
}

/// `resolve-and-link-libraries`'s write half: one `file-library-rel` row for
/// each imported file that used an auto-linked library.
fn append_library_relations(
    write: &mut binfile::ImportWritePlan,
    plan: &binfile::ImportPlan,
    file_ids: &BTreeMap<Uuid, Uuid>,
    decisions: &binfile::LinkDecisions,
) {
    let imported: BTreeSet<Uuid> = plan.manifest.files.iter().map(|file| file.id).collect();
    for library in &plan.manifest.external_libraries {
        let Some(target) = decisions.get(&library.id) else {
            continue;
        };
        for used_by in &library.used_by {
            if !imported.contains(used_by) {
                continue;
            }
            if let Some(file_id) = file_ids.get(used_by) {
                write.relations.push((*file_id, *target));
            }
        }
    }
    write.relations.sort_unstable();
    write.relations.dedup();
}

/// Accept string or UUID-keyed map names. v3 ignores the value; the check
/// keeps the schema contract (250 characters per name).
fn validate_name(value: Option<&Value>) -> Result<(), Cause> {
    match value {
        Some(Value::Str(name)) if name.chars().count() <= 250 => Ok(()),
        Some(Value::Map(names)) => {
            for name in names.values() {
                let Some(name) = name.as_str() else {
                    return Err(params_validation());
                };
                if name.chars().count() > 250 {
                    return Err(params_validation());
                }
            }
            Ok(())
        }
        _ => Err(params_validation()),
    }
}

async fn read_import_bytes(
    ctx: &CommandContext,
    sessions: &dyn BinfileImportSessions,
    blobs: Option<&dyn FileBlobStore>,
    profile_id: Uuid,
) -> Result<Vec<u8>, Cause> {
    if let Some(upload_id) = ctx.param("upload-id").and_then(Value::as_uuid) {
        let Some(blobs) = blobs else {
            return Err(cause(
                "restriction",
                "upload-storage-unsupported",
                Some("chunked upload storage is not configured"),
            ));
        };
        let chunks = ready_chunks(sessions.session_chunks(upload_id, profile_id).await?)?;
        let bytes = read_upload_chunks(blobs, chunks).await?;
        if !sessions.consume_session(upload_id, profile_id).await? {
            return Err(not_found());
        }
        return Ok(bytes);
    }

    let Some(Value::Map(upload)) = ctx.param("file") else {
        return Err(params_validation());
    };
    if let Some(size) = upload.get_kw("size").and_then(Value::as_i64) {
        if size < 0 {
            return Err(params_validation());
        }
    }
    match upload.get_kw("path") {
        Some(Value::Binary(bytes)) => Ok(bytes.clone()),
        _ => Err(params_validation()),
    }
}

/// `cfeat/check-supported-features!` over every manifest file.
fn check_supported_features(plan: &binfile::ImportPlan) -> Result<(), Cause> {
    for file in &plan.manifest.files {
        if let Some(feature) = file
            .features
            .iter()
            .find(|feature| !config::SUPPORTED_FEATURES.contains(&feature.as_str()))
        {
            return Err(cause(
                "restriction",
                "feature-not-supported",
                Some(&format!(
                    "feature '{feature}' not supported on this backend"
                )),
            ));
        }
    }
    Ok(())
}

pub(crate) fn import_events(outcome: &ImportOutcome) -> Vec<SseEvent> {
    let write = &outcome.write;
    let mut events = vec![
        progress_section(if outcome.plan.is_some() {
            "manifest"
        } else {
            "metadata"
        }),
        progress_section("storage-objects"),
    ];
    for file in &write.files {
        for media in &file.media {
            events.push(SseEvent::new(
                "progress",
                Value::map([
                    (Value::kw("section"), Value::kw("media")),
                    (Value::kw("id"), Value::Uuid(media.id)),
                    (Value::kw("file-id"), Value::Uuid(file.file.id)),
                ]),
            ));
        }
        for thumbnail in &file.thumbnails {
            events.push(SseEvent::new(
                "progress",
                Value::map([
                    (Value::kw("section"), Value::kw("thumbnail")),
                    (Value::kw("file-id"), Value::Uuid(file.file.id)),
                    (
                        Value::kw("object-id"),
                        Value::str(thumbnail.object_id.clone()),
                    ),
                ]),
            ));
        }
        events.push(SseEvent::new(
            "progress",
            Value::map([
                (Value::kw("section"), Value::kw("file")),
                (Value::kw("file-id"), Value::Uuid(file.file.id)),
            ]),
        ));
    }
    if !write.relations.is_empty() {
        events.push(progress_section("relations"));
    }
    events.push(SseEvent::new(
        "end",
        Value::map([
            (
                Value::kw("file-ids"),
                Value::List(
                    write
                        .files
                        .iter()
                        .map(|file| Value::Uuid(file.file.id))
                        .collect(),
                ),
            ),
            (Value::kw("resolution"), outcome.resolution.to_value()),
        ]),
    ));
    events
}

fn progress_section(section: &str) -> SseEvent {
    SseEvent::new(
        "progress",
        Value::map([(Value::kw("section"), Value::kw(section))]),
    )
}

fn invalid_binfile(hint: &str) -> Cause {
    cause("validation", "invalid-binfile-v3", Some(hint))
}

fn invalid_v1(hint: &str) -> Cause {
    cause("validation", "invalid-binfile-v1", Some(hint))
}

fn system_now_ms() -> i64 {
    session::now_ms()
}
