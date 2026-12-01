//! `export-binfile`.
//!
//! The command checks read permission, realizes the file data, builds the v3
//! JSON entries and answers one SSE `end` frame with the download URL. Media
//! binaries, thumbnails and the DTCG token export are not ported yet, so a
//! file that references media is refused instead of exported without them.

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

use super::files::{decode_realized_file, FileBlobStore, FileStore};
use super::media_refs::collect_used_media;
use super::zipfile::store_zip;
use super::{authentication_required, cause, not_found, params_validation};

/// Time the exported archive stays in the `tempfile` bucket.
pub const EXPORT_TTL_MS: i64 = 60 * 60 * 1000;

/// The reads the command needs from the file store.
#[async_trait]
pub trait BinfileSource: Send + Sync {
    /// Whether the profile may read the file (`get-file-permissions`).
    async fn can_read(&self, profile_id: Uuid, file_id: Uuid) -> Result<bool, Cause>;

    /// The live file row plus its realized data; `None` when absent.
    async fn load(&self, file_id: Uuid) -> Result<Option<ExportFile>, Cause>;
}

/// The one storage write the command needs.
#[async_trait]
pub trait BinfileStorage: Send + Sync {
    /// Put `content` in the `tempfile` bucket and return the object id.
    async fn put_export(&self, content: Vec<u8>, touched_at_ms: i64) -> Result<Uuid, String>;
}

/// Adapter over the file store and the storage blob reader.
pub struct FileBinfileSource {
    store: Arc<dyn FileStore>,
    blobs: Option<Arc<dyn FileBlobStore>>,
}

impl FileBinfileSource {
    #[must_use]
    pub fn new(store: Arc<dyn FileStore>, blobs: Option<Arc<dyn FileBlobStore>>) -> Self {
        Self { store, blobs }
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
        if export_type != ExportType::DetachLibraries {
            return Err(cause(
                "restriction",
                "export-type-not-implemented",
                Some("only detach-libraries is ported"),
            ));
        }
        if !source.can_read(profile_id, file_id).await? {
            return Err(not_found());
        }
        let Some(file) = source.load(file_id).await? else {
            return Err(not_found());
        };
        if !collect_used_media(&file.data).is_empty() {
            return Err(cause(
                "restriction",
                "media-export-not-implemented",
                Some("media binaries are not exported yet"),
            ));
        }

        let options = LayoutOptions {
            export_type,
            generated_by: format!("penpot/{version}"),
            referer: "penpot".to_owned(),
            relations: Vec::new(),
            external_libraries: Vec::new(),
        };
        let mut entries = export_entries(&file, &options).map_err(layout_error)?;
        let manifest = manifest_json(&manifest_files(std::slice::from_ref(&file)), &options)
            .map_err(layout_error)?;
        let manifest = serde_json::to_vec(&manifest).map_err(|_| internal("manifest"))?;
        entries.push(("manifest.json".to_owned(), manifest));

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

fn internal(code: &str) -> Cause {
    cause("internal", code, None)
}
