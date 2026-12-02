//! `export-binfile`.
//!
//! The command checks read permission, realizes the file data, builds the v3
//! JSON entries, copies the referenced media and thumbnail objects and
//! answers one SSE `end` frame with the download URL. The DTCG token export
//! is not ported yet.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::{CommandResult, SseEvent};

use binfile::{
    export_entries, manifest_files, manifest_json, ExportFile, ExportType, LayoutOptions,
};

use super::files::{
    decode_realized_file, FileBlobStore, FileMediaObjectRow, FileStore, LibraryRow,
};
use super::libraries::LibraryStore;
use super::media_refs::collect_used_media;
use super::zipfile::store_zip;
use super::{authentication_required, cause, not_found, params_validation};

pub use super::binfile_import::{BinfileImportCommands, BinfileImportStorage};
pub use crate::binfile_import::{BinfileImportSessions, BinfileImportStore};

/// Time the exported archive stays in the `tempfile` bucket.
pub const EXPORT_TTL_MS: i64 = 60 * 60 * 1000;

/// One storage object the archive copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredObject {
    pub content_type: String,
    pub size: i64,
    pub bucket: String,
    pub hash: Option<String>,
    pub data: Vec<u8>,
}

/// The reads the command needs from the file store.
#[async_trait]
pub trait BinfileSource: Send + Sync {
    /// Whether the profile may read the file (`get-file-permissions`).
    async fn can_read(&self, profile_id: Uuid, file_id: Uuid) -> Result<bool, Cause>;

    /// The live file row plus its realized data; `None` when absent.
    async fn load(&self, file_id: Uuid) -> Result<Option<ExportFile>, Cause>;

    /// The live media rows for the ids the file data references.
    async fn media(&self, ids: &[Uuid]) -> Result<Vec<FileMediaObjectRow>, Cause>;

    /// Active tagged object thumbnails, keyed by
    /// `<file>/<page>/<frame>/<tag>`.
    async fn thumbnails(&self, file_id: Uuid) -> Result<BTreeMap<String, Uuid>, Cause>;

    /// `bfc/get-libraries`: every library reachable from the ids.
    async fn libraries(&self, ids: &[Uuid]) -> Result<Vec<Uuid>, Cause>;

    /// The direct library rows of one file, without indirect edges.
    async fn direct_libraries(&self, file_id: Uuid) -> Result<Vec<LibraryRow>, Cause>;
}

/// The one storage write the command needs.
#[async_trait]
pub trait BinfileStorage: Send + Sync {
    /// Put `content` in the `tempfile` bucket and return the object id.
    async fn put_export(&self, content: Vec<u8>, touched_at_ms: i64) -> Result<Uuid, String>;

    /// Metadata plus bytes of one storage object; `None` when absent.
    async fn read_object(&self, id: Uuid) -> Result<Option<StoredObject>, String>;
}

/// Adapter over the file store and the storage blob reader.
pub struct FileBinfileSource {
    store: Arc<dyn FileStore>,
    libraries: Arc<dyn LibraryStore>,
    blobs: Option<Arc<dyn FileBlobStore>>,
}

impl FileBinfileSource {
    #[must_use]
    pub fn new(
        store: Arc<dyn FileStore>,
        libraries: Arc<dyn LibraryStore>,
        blobs: Option<Arc<dyn FileBlobStore>>,
    ) -> Self {
        Self {
            store,
            libraries,
            blobs,
        }
    }
}

#[async_trait]
impl BinfileSource for FileBinfileSource {
    async fn can_read(&self, profile_id: Uuid, file_id: Uuid) -> Result<bool, Cause> {
        Ok(self
            .store
            .file_permissions(profile_id, file_id)
            .await?
            .is_some())
    }

    async fn load(&self, file_id: Uuid) -> Result<Option<ExportFile>, Cause> {
        let Some(row) = self.store.file_bundle(file_id).await? else {
            return Ok(None);
        };
        let data = decode_realized_file(self.store.as_ref(), self.blobs.as_deref(), &row).await?;
        Ok(Some(ExportFile {
            entry: binfile::FileEntry {
                id: row.id,
                name: row.name,
                revn: row.revn,
                vern: Some(row.vern),
                created_at_ms: row.created_at_ms,
                modified_at_ms: row.modified_at_ms,
                project_id: Some(row.project_id),
                team_id: Some(row.team_id),
                is_shared: Some(row.is_shared),
                has_media_trimmed: Some(row.has_media_trimmed),
                version: row.version.map(i64::from),
                features: row.features,
            },
            data,
        }))
    }

    async fn media(&self, ids: &[Uuid]) -> Result<Vec<FileMediaObjectRow>, Cause> {
        self.store.file_media_objects(ids).await
    }

    async fn thumbnails(&self, file_id: Uuid) -> Result<BTreeMap<String, Uuid>, Cause> {
        self.store
            .file_object_thumbnails_by_tag(file_id, None)
            .await
    }

    async fn libraries(&self, ids: &[Uuid]) -> Result<Vec<Uuid>, Cause> {
        self.libraries.library_dependencies(ids).await
    }

    async fn direct_libraries(&self, file_id: Uuid) -> Result<Vec<LibraryRow>, Cause> {
        let rows = self.libraries.file_libraries(file_id).await?;
        Ok(rows.into_iter().filter(|row| !row.is_indirect).collect())
    }
}

/// Registers `export-binfile`.
pub struct BinfileCommands {
    pub source: Arc<dyn BinfileSource>,
    pub storage: Arc<dyn BinfileStorage>,
    /// `public-uri`, without the trailing slash.
    pub public_uri: String,
    /// `cf/version`'s `:full`.
    pub version: String,
}

impl BinfileCommands {
    pub fn register(&self, registry: &mut Registry) {
        let source = Arc::clone(&self.source);
        let storage = Arc::clone(&self.storage);
        let public_uri = self.public_uri.trim_end_matches('/').to_owned();
        let version = self.version.clone();

        registry.register(
            Command::new("export-binfile", move |ctx| {
                export(
                    Arc::clone(&source),
                    Arc::clone(&storage),
                    &public_uri,
                    &version,
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::optional("type", ParamKind::Keyword),
                ParamSpec::optional("include-libraries", ParamKind::Bool),
                ParamSpec::optional("embed-assets", ParamKind::Bool),
            ])),
        );
    }
}

fn export(
    source: Arc<dyn BinfileSource>,
    storage: Arc<dyn BinfileStorage>,
    public_uri: &str,
    version: &str,
    ctx: CommandContext,
) -> HandlerFuture {
    let public_uri = public_uri.to_owned();
    let version = version.to_owned();
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = ctx
            .param("file-id")
            .and_then(Value::as_uuid)
            .ok_or_else(params_validation)?;
        let export_type = export_type(&ctx)?;
        if !source.can_read(profile_id, file_id).await? {
            return Err(not_found());
        }

        let ids = export_ids(source.as_ref(), export_type, file_id).await?;
        let mut files = Vec::with_capacity(ids.len());
        for id in &ids {
            let Some(file) = source.load(*id).await? else {
                return Err(not_found());
            };
            files.push(file);
        }
        if export_type == ExportType::MergeLibraries {
            let now = session::now_ms();
            for library_id in source.libraries(&[file_id]).await? {
                if library_id == file_id {
                    continue;
                }
                if let Some(library) = source.load(library_id).await? {
                    files[0].data = binfile::absorb_assets(&files[0].data, &library.data, now);
                }
            }
        }
        let relations = if export_type == ExportType::IncludeLibraries {
            export_relations(source.as_ref(), &ids).await?
        } else {
            Vec::new()
        };
        let external_libraries = if export_type == ExportType::LinkLater {
            external_libraries(source.as_ref(), &ids, file_id).await?
        } else {
            Vec::new()
        };

        let options = LayoutOptions {
            export_type,
            generated_by: format!("penpot/{version}"),
            referer: "penpot".to_owned(),
            relations,
            external_libraries,
        };
        let mut entries = Vec::new();
        let mut storage_ids = BTreeSet::new();
        for file in &files {
            let id = file.entry.id;
            entries.extend(export_entries(file, &options).map_err(layout_error)?);
            let media_ids: Vec<Uuid> = collect_used_media(&file.data).into_iter().collect();
            let media = source.media(&media_ids).await?;
            let thumbnails = source.thumbnails(id).await?;
            append_media(&mut entries, &mut storage_ids, id, &media)?;
            append_thumbnails(&mut entries, &mut storage_ids, id, &thumbnails)?;
        }
        let manifest = manifest_json(&manifest_files(&files), &options).map_err(layout_error)?;
        entries.push(("manifest.json".to_owned(), json_bytes(manifest)?));
        append_storage_objects(&mut entries, storage.as_ref(), storage_ids).await?;

        let archive = store_zip(&entries).map_err(|_| internal("zip"))?;
        let object_id = storage
            .put_export(archive, session::now_ms() + EXPORT_TTL_MS)
            .await
            .map_err(|_| internal("storage"))?;
        let url = format!("{public_uri}/assets/by-id/{object_id}");
        Ok(CommandResult::sse(vec![SseEvent::new(
            "end",
            Value::str(url),
        )]))
    })
}

async fn export_ids(
    source: &dyn BinfileSource,
    export_type: ExportType,
    file_id: Uuid,
) -> Result<Vec<Uuid>, Cause> {
    let mut ids = vec![file_id];
    if export_type == ExportType::IncludeLibraries {
        for id in source.libraries(&[file_id]).await? {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    Ok(ids)
}

async fn export_relations(
    source: &dyn BinfileSource,
    ids: &[Uuid],
) -> Result<Vec<binfile::Relation>, Cause> {
    let mut relations = Vec::new();
    for id in ids {
        for row in source.direct_libraries(*id).await? {
            if ids.contains(&row.id) {
                relations.push((*id, row.id));
            }
        }
    }
    Ok(relations)
}

async fn external_libraries(
    source: &dyn BinfileSource,
    ids: &[Uuid],
    file_id: Uuid,
) -> Result<Vec<binfile::ExternalLibrary>, Cause> {
    let mut libraries = Vec::new();
    for row in source.direct_libraries(file_id).await? {
        if ids.contains(&row.id) {
            continue;
        }
        let slug = binfile::slugify_name(&row.name);
        if slug.is_empty() {
            continue;
        }
        libraries.push(binfile::ExternalLibrary {
            id: row.id,
            name: row.name,
            slug,
            used_by: vec![file_id],
        });
    }
    Ok(libraries)
}

fn append_media(
    entries: &mut Vec<(String, Vec<u8>)>,
    storage_ids: &mut BTreeSet<Uuid>,
    file_id: Uuid,
    rows: &[FileMediaObjectRow],
) -> Result<(), Cause> {
    for row in rows {
        let entry = binfile::MediaEntry {
            id: row.id,
            created_at_ms: row.created_at_ms,
            deleted_at_ms: row.deleted_at_ms,
            name: row.name.clone(),
            width: row.width,
            height: row.height,
            mtype: row.mtype.clone(),
            media_id: row.media_id,
            thumbnail_id: row.thumbnail_id,
            is_local: row.is_local,
        };
        entries.push((
            format!("files/{file_id}/media/{}.json", row.media_id),
            json_bytes(entry.to_json().map_err(json_error)?)?,
        ));
        storage_ids.insert(row.media_id);
        if let Some(thumbnail_id) = row.thumbnail_id {
            storage_ids.insert(thumbnail_id);
        }
    }
    Ok(())
}

fn append_thumbnails(
    entries: &mut Vec<(String, Vec<u8>)>,
    storage_ids: &mut BTreeSet<Uuid>,
    file_id: Uuid,
    thumbnails: &BTreeMap<String, Uuid>,
) -> Result<(), Cause> {
    for (object_id, media_id) in thumbnails {
        let mut parts = object_id.split('/');
        let (Some(_file), Some(page), Some(frame), Some(tag)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(internal("binfile-thumbnail-object-id"));
        };
        let page_id = Uuid::parse_str(page).map_err(|_| internal("binfile-thumbnail-object-id"))?;
        let frame_id =
            Uuid::parse_str(frame).map_err(|_| internal("binfile-thumbnail-object-id"))?;
        entries.push((
            format!("files/{file_id}/thumbnails/{tag}/{page_id}/{frame_id}.json"),
            json_bytes(
                binfile::thumbnail_json(file_id, page_id, frame_id, tag, *media_id)
                    .map_err(json_error)?,
            )?,
        ));
        storage_ids.insert(*media_id);
    }
    Ok(())
}

async fn append_storage_objects(
    entries: &mut Vec<(String, Vec<u8>)>,
    storage: &dyn BinfileStorage,
    ids: BTreeSet<Uuid>,
) -> Result<(), Cause> {
    for id in ids {
        let Some(object) = storage
            .read_object(id)
            .await
            .map_err(|_| internal("storage"))?
        else {
            return Err(cause(
                "internal",
                "binfile-storage-object",
                Some(&format!("storage object {id} is missing")),
            ));
        };
        entries.push((
            format!("objects/{id}.json"),
            json_bytes(
                binfile::storage_object_json(
                    id,
                    object.size,
                    &object.content_type,
                    &object.bucket,
                    object.hash.as_deref(),
                )
                .map_err(json_error)?,
            )?,
        ));
        let extension = binfile::mtype_extension(&object.content_type).unwrap_or("");
        entries.push((format!("objects/{id}{extension}"), object.data));
    }
    Ok(())
}

/// `type` wins over the legacy `include-libraries` / `embed-assets` flags.
fn export_type(ctx: &CommandContext) -> Result<ExportType, Cause> {
    if let Some(value) = ctx.param("type") {
        let name = value
            .as_keyword()
            .or_else(|| value.as_str())
            .ok_or_else(params_validation)?;
        return ExportType::parse(name).ok_or_else(params_validation);
    }
    let flag = |name: &str| matches!(ctx.param(name), Some(Value::Bool(true)));
    Ok(if flag("include-libraries") {
        ExportType::IncludeLibraries
    } else if flag("embed-assets") {
        ExportType::MergeLibraries
    } else {
        ExportType::DetachLibraries
    })
}

fn layout_error(error: binfile::LayoutError) -> Cause {
    cause("internal", "binfile-layout", Some(&error.to_string()))
}

fn json_error(error: binfile::JsonError) -> Cause {
    cause("internal", "binfile-json", Some(&error.to_string()))
}

fn json_bytes(value: serde_json::Value) -> Result<Vec<u8>, Cause> {
    serde_json::to_vec(&value).map_err(|_| internal("binfile-json"))
}

fn internal(code: &str) -> Cause {
    cause("internal", code, None)
}
