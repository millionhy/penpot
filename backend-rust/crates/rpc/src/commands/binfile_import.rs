//! `import-binfile`.
//!
//! The command reads a v3 archive from a multipart upload or a finished
//! chunked-upload session, uploads every storage object, writes the rows in
//! one store transaction and answers the progress stream.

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

/// Registers `import-binfile`.
///
/// The command reads the archive, uploads every storage object and writes the
/// rows in the store's transaction. Only v3 ZIP archives are ported; v1 stays
/// behind a controlled `unsupported-version` error.
pub struct BinfileImportCommands {
    pub store: Arc<dyn BinfileImportStore>,
    pub projects: Arc<dyn ProjectStore>,
    /// Used only for `upload-id` chunk reads.
    pub sessions: Arc<dyn BinfileImportSessions>,
    pub blobs: Option<Arc<dyn FileBlobStore>>,
    pub storage: Arc<dyn BinfileImportStorage>,
    pub limits: binfile::ArchiveLimits,
    enabled_features: BTreeSet<String>,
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
        let (write, plan, resolution) = run_import(
            store.as_ref(),
            projects.as_ref(),
            storage.as_ref(),
            &limits,
            &enabled_features,
            &bytes,
            version,
            profile_id,
            project_id,
            clock(),
        )
        .await?;

        Ok(CommandResult::sse(import_events(
            &write,
            &plan,
            &resolution,
        )))
    })
}

/// The archive pipeline both `import-binfile` and `clone-template` run:
/// parse, check features, upload objects, merge team features and write the
/// rows in one transaction. Returns the write plan, the parsed plan and the
/// external library resolution so the caller can build its progress stream.
#[allow(clippy::too_many_arguments, reason = "one pipeline with its stores")]
pub(crate) async fn run_import(
    store: &dyn BinfileImportStore,
    projects: &dyn ProjectStore,
    storage: &dyn BinfileImportStorage,
    limits: &binfile::ArchiveLimits,
    enabled_features: &BTreeSet<String>,
    bytes: &[u8],
    version: i64,
    profile_id: Uuid,
    project_id: Uuid,
    timestamp_ms: i64,
) -> Result<
    (
        binfile::ImportWritePlan,
        binfile::ImportPlan,
        binfile::Resolution,
    ),
    Cause,
> {
    if version != 3 {
        return Err(cause(
            "validation",
            "unsupported-version",
            Some(&format!("binfile v{version} is not ported yet")),
        ));
    }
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
    append_library_relations(&mut write, &plan, &file_ids, &decisions);
    let team_features = store.team_features(team_id).await?;
    let base_features = config::team_enabled_from(enabled_features, &team_features);
    for file in &mut write.files {
        let mut features = base_features.clone();
        features.extend(file.file.features.iter().cloned());
        features.retain(|feature| !FRONTEND_ONLY_FEATURES.contains(&feature.as_str()));
        file.file.features = features.into_iter().collect();
    }
    store
        .write_import(&write, profile_id, project_id, timestamp_ms)
        .await?;
    Ok((write, plan, resolution))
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

pub(crate) fn import_events(
    write: &binfile::ImportWritePlan,
    plan: &binfile::ImportPlan,
    resolution: &binfile::Resolution,
) -> Vec<SseEvent> {
    let mut events = vec![
        progress_section("manifest"),
        progress_section("storage-objects"),
    ];
    for (file, planned) in write.files.iter().zip(&plan.files) {
        for media in &file.media {
            events.push(SseEvent::new(
                "progress",
                Value::map([
                    (Value::kw("section"), Value::kw("media")),
                    (Value::kw("id"), Value::Uuid(media.id)),
                    (Value::kw("file-id"), Value::Uuid(planned.id)),
                ]),
            ));
        }
        for thumbnail in &file.thumbnails {
            events.push(SseEvent::new(
                "progress",
                Value::map([
                    (Value::kw("section"), Value::kw("thumbnail")),
                    (Value::kw("file-id"), Value::Uuid(planned.id)),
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
                (Value::kw("file-id"), Value::Uuid(planned.id)),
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
            (Value::kw("resolution"), resolution.to_value()),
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

fn system_now_ms() -> i64 {
    session::now_ms()
}
