//! File metadata writes, the public file probe, the team trash (M22/M23) and
//! the read-only file open (M35/M36/M37/M43).
//!
//! Ports `rename-file`, `delete-file` and `move-files` from
//! `app.rpc.commands.files` / `app.rpc.commands.management`, plus
//! `get-file-info`, `get-team-deleted-files`, `restore-deleted-team-files`
//! and `permanently-delete-team-files`. M35 adds `get-file` and
//! `get-file-fragment`, which decode the stored blob through the `fdata`
//! reader.
//!
//! `get-file` decodes `db`, `legacy-db` and storage-backed blobs. It also
//! answers `if-none-match` with a 304 and exposes the matching `etag`, and it
//! checks team, client and file feature compatibility before decoding. Clojure
//! also migrates files and realizes pointer or objects maps for old clients;
//! those steps remain outside this slice.
//!
//! M43 adds `get-page` and the share-link read grant both it and
//! `get-file-fragment` use: membership first, then a `(share_link.id,
//! file_id)` lookup whose `pages` column limits the page and the fragment the
//! caller may read.
//!
//! `move-files` also accepts cross-team destinations: it compares the source
//! and destination team features and checks every moved file against the
//! destination enabled set first (M92).
//!
//! M56 adds `get-file-data-for-thumbnail`, the read-only dashboard thumbnail
//! path: it picks the page and frame to render, prunes the objects to that
//! frame tree, and (by default) swaps frames that already have a stored
//! thumbnail for `:thumbnail-id` with an empty `:shapes` vector.
//! M57/M58 add the object thumbnail listing and its two soft-delete
//! commands, which touch the previous media objects for the storage GC.
//! M60 adds `create-file-thumbnail`, which stores the uploaded PNG in the
//! `file-thumbnail` bucket and upserts `(file-id, revn)` in one transaction.
//! M61 adds `create-file-object-thumbnail`, the same write for one tagged
//! frame or component and the `file-object-thumbnail` bucket.
//! M62 adds `clone-file-media-object`, which copies an existing media row
//! into another file after checking both files' permissions.
//! M64 adds `upload-file-media-object`: it sanitises SVGs, measures the image,
//! stores the main blob plus the 100x100 JPEG thumbnail, and inserts the
//! `file_media_object` row while touching the file metadata.
//! M65 adds `create-file-media-object-from-url`, which downloads a remote
//! image through the SSRF-checked binary transport and then stores it the
//! same way.
//! M66 adds the first half of the chunked upload: `create-upload-session`
//! inserts an `upload_session` row and `upload-chunk` reserves one
//! `(session, index)` slot, stores the chunk and links the object.
//! M94 adds `duplicate-file`: it decodes the source blob, realizes pointer and
//! objects maps, copies the used media rows under fresh ids, relinks the
//! file/media references, re-encodes the data and inserts the new file with
//! its data, owner and library relations in one transaction.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use axum::http::header;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use binfile::{relink_colors, relink_media, relink_refs};
use blake2::digest::consts::U32;
use blake2::{Blake2b, Digest};
use errors::Cause;
use httpclient::BinaryTransport;
use transit::{Map, Value};
use uuid::Uuid;

use crate::auth::Clock;
use crate::climit::command_limits;
use crate::context::CommandContext;
use crate::file_migrations;
use crate::file_validation::Libraries;
use crate::media;
use crate::notify::{self, NoopNotifier, Notifier};
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::quotes::{QuoteChecker, QuoteRequest, QuoteTarget};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::{CommandResult, SseEvent};

use super::media_refs::collect_used_media;
use super::projects::{ProjectStore, RoleFlags};
use super::realize::{self, PointerLoader};
use super::stats;
use super::summary;
use super::{authentication_required, cause, not_found, params_validation};

/// `quotes-upload-sessions-per-profile` default.
pub const DEFAULT_MAX_UPLOAD_SESSIONS_PER_PROFILE: i32 = 5;

/// `[:string {:min 1 :max 250}]` of the rename schema.
pub const FILE_NAME_MAX: usize = 250;

/// `media-max-file-size` default from `app.config` (30 MiB).
pub const DEFAULT_MEDIA_MAX_FILE_SIZE: usize = 30 * 1024 * 1024;

/// `quotes-upload-chunks-per-session` default from `app.config`.
pub const DEFAULT_MAX_CHUNKS_PER_SESSION: i32 = 20;

/// `upload-max-chunk-size` default from `app.config` (30 MiB).
pub const DEFAULT_UPLOAD_MAX_CHUNK_SIZE: usize = 30 * 1024 * 1024;

/// `ct/in-future {:hours 1}` of `upload-chunk`: the chunk object stays
/// touched for an hour so storage GC does not race the link.
const CHUNK_TOUCH_AHEAD_MS: i64 = 60 * 60 * 1000;

/// Which `file_data.backend` column holds the main blob.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileDataBackend {
    /// The blob sits in the legacy `file.data` column.
    LegacyDb,
    /// The blob sits in `file_data.data`.
    Db,
    /// The blob sits in the object storage service.
    Storage,
}

impl FileDataBackend {
    /// Read the backend name from a row; an absent value is `legacy-db`,
    /// matching the `coalesce(fd.backend, 'legacy-db')` fold.
    ///
    /// # Errors
    ///
    /// `restriction` for a name this reader does not know, so a future
    /// backend does not silently fall back to the legacy column.
    pub fn parse(name: &str) -> Result<Self, Cause> {
        match name {
            "legacy-db" => Ok(Self::LegacyDb),
            "db" => Ok(Self::Db),
            "storage" => Ok(Self::Storage),
            other => Err(cause(
                "restriction",
                "file-data-backend-not-supported",
                Some(&format!("file data backend '{other}' is not known")),
            )),
        }
    }
}

/// One `sql:files-with-data` row of `app.binfile.common`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileBundleRow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub team_id: Uuid,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub deleted_at_ms: Option<i64>,
    pub name: String,
    pub is_shared: bool,
    pub has_media_trimmed: bool,
    pub revn: i64,
    pub vern: i32,
    pub version: Option<i32>,
    pub ignore_sync_until_ms: Option<i64>,
    pub comment_thread_seqn: i64,
    pub features: Vec<String>,
    pub migrations: Vec<String>,
    pub team_features: Vec<String>,
    pub backend: FileDataBackend,
    /// `file_data.metadata` as JSON text; `{}` when the row is absent.
    pub metadata: String,
    /// The raw blob for `db` (from `file_data.data`) or `legacy-db` (from
    /// `file.data`). `storage` leaves this empty.
    pub data: Option<Vec<u8>>,
    /// `file_data.metadata.storage-ref-id` for the `storage` backend.
    pub storage_ref_id: Option<String>,
}

/// One `file_data` row of type `fragment`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFragmentRow {
    pub id: Uuid,
    pub file_id: Uuid,
    pub created_at_ms: i64,
    pub backend: FileDataBackend,
    pub data: Option<Vec<u8>>,
    /// `file_data.metadata.storage-ref-id` for the `storage` backend.
    pub storage_ref_id: Option<String>,
}

/// One `file_tagged_object_thumbnail` row returned by the M61 write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectThumbnailRow {
    pub file_id: Uuid,
    pub object_id: String,
    pub tag: String,
    pub media_id: Uuid,
    pub created_at_ms: i64,
    pub updated_at_ms: Option<i64>,
    pub deleted_at_ms: Option<i64>,
}

/// One `file_media_object` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMediaObjectRow {
    pub id: Uuid,
    pub file_id: Uuid,
    pub created_at_ms: i64,
    pub deleted_at_ms: Option<i64>,
    pub name: String,
    pub width: i64,
    pub height: i64,
    pub mtype: String,
    pub is_local: bool,
    pub media_id: Uuid,
    pub thumbnail_id: Option<Uuid>,
}

/// One `file_media_object` row copied into a duplicated file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicatedMedia {
    pub id: Uuid,
    pub name: String,
    pub width: i64,
    pub height: i64,
    pub mtype: String,
    pub is_local: bool,
    pub media_id: Uuid,
    pub thumbnail_id: Option<Uuid>,
}

/// One direct `file_library_rel` edge, with the optional
/// `file_library_sync.synced_at` timestamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileLibraryRelation {
    pub library_file_id: Uuid,
    pub synced_at_ms: Option<i64>,
}

/// Everything `duplicate-file` inserts in one transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCopy {
    pub id: Uuid,
    /// The source file id.
    pub source_id: Uuid,
    pub project_id: Uuid,
    pub name: String,
    pub revn: i64,
    pub vern: i32,
    pub version: Option<i32>,
    /// The full `file_migration` set the copy records.
    pub migrations: Vec<String>,
    pub is_shared: bool,
    pub features: Vec<String>,
    pub has_media_trimmed: bool,
    pub comment_thread_seqn: i64,
    /// `file_data.metadata` without the source `storage-ref-id`.
    pub metadata: String,
    /// The encoded v4 main blob.
    pub data: Vec<u8>,
    /// Pointer fragments (`fdata/pointer-map`) of the copy.
    pub fragments: Vec<FileFragment>,
    pub media: Vec<DuplicatedMedia>,
    /// Direct library edges, already remapped through the copy index.
    pub libraries: Vec<FileLibraryRelation>,
    pub profile_id: Option<Uuid>,
    pub now_ms: i64,
}

/// One `file_data` row of `type = 'fragment'`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFragment {
    pub id: Uuid,
    pub data: Vec<u8>,
}

/// Outcome of reserving one `(session, index)` chunk slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkReservation {
    /// The slot is reserved. `index` is the normalized chunk index.
    Reserved { total_chunks: i32, index: i32 },
    /// No session with that id belongs to the caller.
    SessionNotFound,
    /// The session was already consumed.
    Consumed,
    /// The index is outside `0..total_chunks`.
    IndexOutOfRange { total_chunks: i32 },
    /// The declared size exceeds `upload-max-chunk-size`.
    TooLarge,
    /// The slot already holds a chunk or an in-flight reservation.
    AlreadyExists,
}

/// Chunk list of one upload session, in index order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadSessionChunks {
    /// Every chunk is stored and readable.
    Ready {
        total_chunks: i32,
        /// `(storage object id, declared size)` pairs.
        chunks: Vec<(Uuid, i64)>,
    },
    /// No session with that id belongs to the caller.
    NotFound,
    /// The session was already consumed.
    Consumed,
    /// Some chunks were never uploaded.
    MissingChunks { expected: i32, found: i32 },
}

/// Reads one `storage_object` blob by id.
#[async_trait::async_trait]
pub trait FileBlobStore: Send + Sync {
    /// Return the encoded blob bytes, or a backend error message.
    async fn read(&self, id: Uuid) -> Result<Vec<u8>, String>;
}

/// Writes one file-grid thumbnail to the object storage service.
#[async_trait::async_trait]
pub trait FileMediaStore: Send + Sync {
    /// Store `content` in the `file-thumbnail` bucket and return its object
    /// id. The caller has already checked the media type and size.
    async fn put_file_thumbnail(
        &self,
        content: Vec<u8>,
        content_type: &str,
    ) -> Result<Uuid, String>;

    /// Store `content` in the `file-object-thumbnail` bucket and return its
    /// object id.
    async fn put_object_thumbnail(
        &self,
        content: Vec<u8>,
        content_type: &str,
    ) -> Result<Uuid, String>;

    /// Store `content` in the `file-media-object` bucket and return its object
    /// id. Used for the main upload and its optional thumbnail.
    async fn put_file_media_object(
        &self,
        content: Vec<u8>,
        content_type: &str,
    ) -> Result<Uuid, String>;

    /// Store one chunked-upload chunk in the `upload-session` bucket. Chunks
    /// never deduplicate and keep an explicit touched-at.
    async fn put_upload_chunk(
        &self,
        content: Vec<u8>,
        content_type: &str,
        touched_at_ms: i64,
    ) -> Result<Uuid, String>;
}

/// One of the requested files, before the move checks run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileProjectRow {
    pub id: Uuid,
    pub project_id: Uuid,
}

/// The projection `rename-file` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamedFile {
    pub id: Uuid,
    pub project_id: Uuid,
    pub name: String,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
}

/// The projection `set-file-shared` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSharedRow {
    pub id: Uuid,
    pub project_id: Uuid,
    pub name: String,
    pub is_shared: bool,
}

/// Result of the `set-file-shared` row lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetFileSharedOutcome {
    /// The flag changed and the row now has the requested value.
    Updated(FileSharedRow),
    /// The row already had the requested value; nothing was written.
    Unchanged(FileSharedRow),
}

/// The row `delete-file` keeps for its `::audit/props`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedFileAudit {
    pub project_id: Uuid,
    pub name: String,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
}

/// The row `get-file-info` exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileInfoRow {
    pub id: Uuid,
}

/// The light row used to build a file `ETag` without loading its blob.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileEtagRow {
    pub modified_at_ms: i64,
    pub revn: i64,
    pub vern: i32,
}

/// One row of `sql:get-file-libraries`; the file body is loaded separately.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryRow {
    pub id: Uuid,
    pub features: Vec<String>,
    pub project_id: Uuid,
    pub team_id: Uuid,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub deleted_at_ms: Option<i64>,
    pub name: String,
    pub revn: i64,
    pub vern: i32,
    pub is_shared: bool,
    pub version: Option<i32>,
    pub synced_at_ms: Option<i64>,
    pub is_indirect: bool,
}

/// One `sql:team-deleted-files` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedFileRow {
    pub id: Uuid,
    pub revn: i64,
    pub vern: i32,
    pub project_id: Uuid,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub name: String,
    pub will_be_deleted_at_ms: Option<i64>,
    pub thumbnail_id: Option<Uuid>,
    pub row_num: i64,
    pub team_id: Uuid,
}

/// `sql:file-stats-library-counts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FileLibraryCounts {
    pub library_count: i64,
    pub referenced_by_count: i64,
}

/// File permission reads plus metadata writes and the team trash.
#[async_trait]
pub trait FileStore: Send + Sync {
    /// The folded `file_profile_rel` / `team_profile_rel` /
    /// `project_profile_rel` row; `None` when the profile has no relation.
    async fn file_permissions(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause>;

    /// `teams/get-team`'s owner-derived `:subscription`, used by
    /// `ldel/get-deletion-delay`. The default keeps fakes simple: no plan
    /// information means the global `deletion-delay`.
    async fn team_subscription(
        &self,
        _file_id: Uuid,
    ) -> Result<Option<crate::logical_deletion::TeamSubscription>, Cause> {
        Ok(None)
    }

    /// The live rows for the requested ids. Missing ids are absent.
    async fn file_projects(&self, ids: &[Uuid]) -> Result<Vec<FileProjectRow>, Cause>;

    /// `sql:get-files` feature sets for the requested ids.
    async fn file_features(&self, ids: &[Uuid]) -> Result<Vec<Vec<String>>, Cause>;

    /// Rename one live row, returning the fields `rename-file` projects.
    async fn rename_file(
        &self,
        file_id: Uuid,
        name: &str,
        now_ms: i64,
    ) -> Result<Option<RenamedFile>, Cause>;

    /// Soft delete the file, drop its library links and enqueue
    /// `delete-object` in one transaction. `None` means the row vanished.
    async fn delete_file(
        &self,
        file_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<Option<DeletedFileAudit>, Cause>;

    /// Repoint the files and touch every affected project in one transaction.
    async fn move_files(
        &self,
        file_ids: &[Uuid],
        project_id: Uuid,
        source_projects: &[Uuid],
        now_ms: i64,
    ) -> Result<(), Cause>;

    /// Lock the live file row, set `is-shared` and, when unsharing, drop
    /// inbound library relations in the same transaction. `None` means the
    /// row vanished; `NeedsAbsorb` aborts before any write.
    async fn set_file_shared(
        &self,
        file_id: Uuid,
        is_shared: bool,
        now_ms: i64,
    ) -> Result<Option<SetFileSharedOutcome>, Cause>;

    /// `None` for a missing or logically deleted file.
    async fn file_info(&self, file_id: Uuid) -> Result<Option<FileInfoRow>, Cause>;

    /// Whether the `file` row exists, including soft-deleted rows.
    async fn file_exists(&self, file_id: Uuid) -> Result<bool, Cause>;

    /// The live file's team, or `None` when the file or its project is gone.
    async fn file_team_id(&self, file_id: Uuid) -> Result<Option<Uuid>, Cause>;

    /// Version fields of one live file; `None` when absent.
    async fn file_etag(&self, file_id: Uuid) -> Result<Option<FileEtagRow>, Cause>;

    /// The `sql:files-with-data` row for one live file, `None` when absent.
    async fn file_bundle(&self, file_id: Uuid) -> Result<Option<FileBundleRow>, Cause>;

    /// `get-file-libraries`: every direct or indirect library id.
    ///
    /// The default keeps fakes simple; the read-migration pass then sees no
    /// linked libraries.
    async fn file_library_ids(&self, _file_id: Uuid) -> Result<Vec<Uuid>, Cause> {
        Ok(Vec::new())
    }

    /// Direct library relations with their sync timestamps.
    ///
    /// The default derives edges from [`Self::file_library_ids`] and leaves
    /// the sync timestamp unset, so fakes stay simple.
    async fn file_library_relations(
        &self,
        file_id: Uuid,
    ) -> Result<Vec<FileLibraryRelation>, Cause> {
        Ok(self
            .file_library_ids(file_id)
            .await?
            .into_iter()
            .map(|library_file_id| FileLibraryRelation {
                library_file_id,
                synced_at_ms: None,
            })
            .collect())
    }

    /// Persist a read-time migration: `file.version`, `file.features`, the
    /// new `file_migration` rows and the encoded main blob in one
    /// transaction. Returns `false` when another request already migrated the
    /// file or the backend has no writer (object storage).
    ///
    /// The default keeps fakes read-only; they report that nothing was saved.
    async fn persist_read_migration(
        &self,
        _file_id: Uuid,
        _data: &Value,
        _version: i32,
        _migrations: &[String],
        _features: &[String],
    ) -> Result<bool, Cause> {
        Ok(false)
    }

    /// Stored `file_tagged_object_thumbnail` media ids of one file, keyed by
    /// the formatted object id (`<file>/<page>/<frame>/frame`).
    async fn file_object_thumbnails(
        &self,
        file_id: Uuid,
        object_ids: &[String],
    ) -> Result<BTreeMap<String, Uuid>, Cause>;

    /// Active object thumbnails of one file, optionally limited to one tag.
    async fn file_object_thumbnails_by_tag(
        &self,
        file_id: Uuid,
        tag: Option<&str>,
    ) -> Result<BTreeMap<String, Uuid>, Cause>;

    /// Soft-delete one object thumbnail and touch its media object. Returns
    /// the touched media id; `None` when no row matched.
    async fn delete_object_thumbnail(
        &self,
        file_id: Uuid,
        object_id: &str,
    ) -> Result<Option<Uuid>, Cause>;

    /// Soft-delete every live row whose object id is listed and touch their
    /// media objects. Returns the touched media ids.
    async fn delete_object_thumbnails(&self, object_ids: &[String]) -> Result<Vec<Uuid>, Cause>;

    /// Insert or replace `file_thumbnail` for `(file_id, revn)`. The previous
    /// media object is touched when the id changes so the storage GC re-checks
    /// it. `None` when the file row does not exist.
    async fn upsert_file_thumbnail(
        &self,
        file_id: Uuid,
        revn: i64,
        media_id: Uuid,
        props: &Value,
        now_ms: i64,
    ) -> Result<Option<()>, Cause>;

    /// Insert or replace one tagged object thumbnail. The previous media
    /// object is touched when it changes. `None` when the file row is absent.
    async fn upsert_object_thumbnail(
        &self,
        file_id: Uuid,
        object_id: &str,
        tag: &str,
        media_id: Uuid,
        now_ms: i64,
    ) -> Result<Option<ObjectThumbnailRow>, Cause>;

    /// One media object row by id.
    async fn file_media_object(&self, id: Uuid) -> Result<Option<FileMediaObjectRow>, Cause>;

    /// The live media object rows with the requested ids. Missing ids are
    /// absent, like `sql:get-file-media` over `collect-used-media`.
    async fn file_media_objects(&self, ids: &[Uuid]) -> Result<Vec<FileMediaObjectRow>, Cause>;

    /// Insert one duplicated file with its data blob, owner relation,
    /// library relations and media rows in one transaction.
    async fn duplicate_file(&self, copy: FileCopy) -> Result<(), Cause>;

    /// Copy a media object row into `target_file_id` with a fresh id and
    /// return the inserted row.
    async fn clone_file_media_object(
        &self,
        source: &FileMediaObjectRow,
        target_file_id: Uuid,
        is_local: bool,
    ) -> Result<FileMediaObjectRow, Cause>;

    /// Insert one `file_media_object` row and refresh the file metadata in the
    /// same transaction. `None` when the live file row is gone.
    #[allow(clippy::too_many_arguments, reason = "one row, one call")]
    async fn insert_file_media_object(
        &self,
        file_id: Uuid,
        is_local: bool,
        name: &str,
        media_id: Uuid,
        thumbnail_id: Option<Uuid>,
        width: i64,
        height: i64,
        mtype: &str,
        now_ms: i64,
    ) -> Result<Option<FileMediaObjectRow>, Cause>;

    /// Insert one `upload_session` row.
    async fn create_upload_session(
        &self,
        id: Uuid,
        profile_id: Uuid,
        total_chunks: i32,
    ) -> Result<(), Cause>;

    /// Count live upload sessions belonging to one profile.
    async fn count_upload_sessions(&self, profile_id: Uuid) -> Result<i64, Cause>;

    /// Lock the session row, run the chunk validations and insert a mapping
    /// with a NULL object id, all in one transaction.
    async fn reserve_upload_chunk(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
        index: i64,
        size: i64,
        max_chunk_size: usize,
    ) -> Result<ChunkReservation, Cause>;

    /// Point a reserved slot at `object_id`. `false` when the slot vanished
    /// because the session was consumed or purged.
    async fn link_upload_chunk(
        &self,
        session_id: Uuid,
        index: i32,
        object_id: Uuid,
    ) -> Result<bool, Cause>;

    /// Drop one reservation after a failed chunk write.
    async fn delete_upload_chunk(&self, session_id: Uuid, index: i32) -> Result<(), Cause>;

    /// Read the session and its stored chunks in index order. Read-only:
    /// the session is consumed by the media insert.
    async fn upload_session_chunks(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
    ) -> Result<UploadSessionChunks, Cause>;

    /// Mark one live upload session consumed after its chunks were read.
    /// `false` when the session is gone or another request consumed it.
    async fn consume_upload_session(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
    ) -> Result<bool, Cause>;

    /// Insert one media object, refresh the file metadata and mark the upload
    /// session consumed in the same transaction. `None` when the file is gone
    /// or the session was consumed concurrently.
    #[allow(clippy::too_many_arguments, reason = "one row, one call")]
    async fn insert_file_media_object_from_session(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
        file_id: Uuid,
        is_local: bool,
        name: &str,
        media_id: Uuid,
        thumbnail_id: Option<Uuid>,
        width: i64,
        height: i64,
        mtype: &str,
        now_ms: i64,
    ) -> Result<Option<FileMediaObjectRow>, Cause>;

    /// One live `file_data` fragment row.
    async fn file_fragment(
        &self,
        file_id: Uuid,
        fragment_id: Uuid,
    ) -> Result<Option<FileFragmentRow>, Cause>;

    /// The `pages` granted by one share link. `None` when the link id does not
    /// belong to the file.
    async fn share_link_scope(
        &self,
        share_id: Uuid,
        file_id: Uuid,
    ) -> Result<Option<Vec<Uuid>>, Cause>;

    /// Inbound and outbound library counts of one file.
    async fn file_library_counts(&self, file_id: Uuid) -> Result<FileLibraryCounts, Cause>;

    /// Soft-deleted files in a team, including files under a soft-deleted
    /// project. Rows follow `sql:team-deleted-files`.
    async fn team_deleted_files(
        &self,
        team_id: Uuid,
        now_ms: i64,
    ) -> Result<Vec<DeletedFileRow>, Cause>;

    /// Mark every requested file in a live team for immediate deletion,
    /// enqueue `delete-object` for each and return the ids that matched.
    async fn permanently_delete_team_files(
        &self,
        team_id: Uuid,
        ids: &[Uuid],
        request_at_ms: i64,
        queue: &str,
    ) -> Result<Vec<Uuid>, Cause>;

    /// Clear the file, child-resource and project deletion marks in one
    /// transaction. Return the files that matched the live team.
    async fn restore_deleted_team_files(
        &self,
        team_id: Uuid,
        ids: &[Uuid],
    ) -> Result<Vec<Uuid>, Cause>;
}

/// Registers the M22 file commands.
pub struct FileCommands {
    pub store: Arc<dyn FileStore>,
    pub projects: Arc<dyn ProjectStore>,
    /// Task queue of `delete-object`, already carrying the tenant prefix.
    pub queue: String,
    /// `deletion-delay` in milliseconds.
    pub deletion_delay_ms: i64,
    /// Whether the `subscriptions` flag is on, which lets a paid plan pick a
    /// longer `deletion-delay`.
    subscriptions: bool,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    media_store: Option<Arc<dyn FileMediaStore>>,
    /// Downloads the source of `create-file-media-object-from-url`.
    image_transport: Option<Arc<dyn BinaryTransport>>,
    public_uri: String,
    media_max_file_size: usize,
    max_chunks_per_session: i32,
    max_sessions_per_profile: i32,
    upload_max_chunk_size: usize,
    enabled_features: BTreeSet<String>,
    clock: Clock,
    notifier: Arc<dyn Notifier>,
    quotes: Option<Arc<QuoteChecker>>,
}

impl FileCommands {
    #[must_use]
    pub fn new(
        store: Arc<dyn FileStore>,
        projects: Arc<dyn ProjectStore>,
        tenant: &str,
        deletion_delay: Duration,
    ) -> Self {
        Self {
            store,
            projects,
            queue: format!("{tenant}:default"),
            deletion_delay_ms: i64::try_from(deletion_delay.as_millis()).unwrap_or(i64::MAX),
            subscriptions: false,
            blob_store: None,
            media_store: None,
            image_transport: None,
            public_uri: "http://localhost:3449".to_owned(),
            media_max_file_size: DEFAULT_MEDIA_MAX_FILE_SIZE,
            max_chunks_per_session: DEFAULT_MAX_CHUNKS_PER_SESSION,
            max_sessions_per_profile: DEFAULT_MAX_UPLOAD_SESSIONS_PER_PROFILE,
            upload_max_chunk_size: DEFAULT_UPLOAD_MAX_CHUNK_SIZE,
            enabled_features: config::enabled_features(&config::FlagSet::default()),
            clock: Arc::new(system_now_ms),
            notifier: Arc::new(NoopNotifier),
            quotes: None,
        }
    }

    /// Read `storage`-backed file data through the object store.
    #[must_use]
    pub fn with_blob_store(mut self, blob_store: Arc<dyn FileBlobStore>) -> Self {
        self.blob_store = Some(blob_store);
        self
    }

    /// Let `teams/get-team`'s subscription pick a longer `deletion-delay`.
    #[must_use]
    pub fn with_subscriptions(mut self, subscriptions: bool) -> Self {
        self.subscriptions = subscriptions;
        self
    }

    /// Store file-grid thumbnails in the object storage service.
    #[must_use]
    pub fn with_media_store(mut self, media_store: Arc<dyn FileMediaStore>) -> Self {
        self.media_store = Some(media_store);
        self
    }

    /// Downloads remote images through the SSRF-checked binary transport.
    #[must_use]
    pub fn with_image_transport(mut self, transport: Arc<dyn BinaryTransport>) -> Self {
        self.image_transport = Some(transport);
        self
    }

    /// Base URI used to answer `create-file-thumbnail` with an asset URL.
    #[must_use]
    pub fn with_public_uri(mut self, public_uri: impl Into<String>) -> Self {
        self.public_uri = public_uri.into();
        self
    }

    /// Override `media-max-file-size`; tests use a small limit.
    #[must_use]
    pub fn with_media_max_file_size(mut self, bytes: usize) -> Self {
        self.media_max_file_size = bytes;
        self
    }

    /// Override `quotes-upload-chunks-per-session` and
    /// `upload-max-chunk-size`; tests use small values.
    #[must_use]
    pub fn with_upload_limits(mut self, max_chunks: i32, max_chunk_size: usize) -> Self {
        self.max_chunks_per_session = max_chunks;
        self.upload_max_chunk_size = max_chunk_size;
        self
    }

    /// Override `quotes-upload-sessions-per-profile`.
    #[must_use]
    pub fn with_upload_session_quota(mut self, max_sessions: i32) -> Self {
        self.max_sessions_per_profile = max_sessions;
        self
    }

    /// Wire the `upload-sessions-per-profile` and
    /// `media-storage-bytes-per-team` checks.
    #[must_use]
    pub fn with_quotes(mut self, quotes: Option<Arc<QuoteChecker>>) -> Self {
        self.quotes = quotes;
        self
    }

    /// Publish `file-deleted` to the file topic.
    #[must_use]
    pub fn with_notifier(mut self, notifier: Arc<dyn Notifier>) -> Self {
        self.notifier = notifier;
        self
    }

    /// Globally enabled file features, used by `get-file` compatibility checks.
    #[must_use]
    pub fn with_enabled_features(mut self, features: BTreeSet<String>) -> Self {
        self.enabled_features = features;
        self
    }

    /// Freeze the handler clock. Tests use it; production keeps the wall
    /// clock.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        self.register_thumbnail_writes(registry);
        self.register_media_writes(registry);
        self.register_chunked_upload(registry);

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("rename-file", move |ctx| {
                rename_file(Arc::clone(&store), Arc::clone(&clock), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("name", ParamKind::Str),
                ParamSpec::required("id", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        let queue = self.queue.clone();
        let deletion_delay_ms = self.deletion_delay_ms;
        let subscriptions = self.subscriptions;
        let notifier = Arc::clone(&self.notifier);
        registry.register(
            Command::new("delete-file", move |ctx| {
                delete_file(
                    Arc::clone(&store),
                    Arc::clone(&clock),
                    Arc::clone(&notifier),
                    queue.clone(),
                    deletion_delay_ms,
                    subscriptions,
                    ctx,
                )
            })
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let projects = Arc::clone(&self.projects);
        let clock = Arc::clone(&self.clock);
        let enabled_features = self.enabled_features.clone();
        registry.register(
            Command::new("move-files", move |ctx| {
                move_files(
                    Arc::clone(&store),
                    Arc::clone(&projects),
                    enabled_features.clone(),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("ids", ParamKind::Set(Box::new(ParamKind::Uuid))),
                ParamSpec::required("project-id", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-file-info", move |ctx| {
                get_file_info(Arc::clone(&store), ctx)
            })
            .public()
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let projects = Arc::clone(&self.projects);
        let blob_store = self.blob_store.clone();
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("duplicate-file", move |ctx| {
                duplicate_file(
                    Arc::clone(&store),
                    Arc::clone(&projects),
                    blob_store.clone(),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::optional("name", ParamKind::Str),
            ])),
        );

        self.register_file_reads(registry);
        self.register_trash(registry);
    }

    /// The team trash reads and writes (M23).
    fn register_trash(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let projects = Arc::clone(&self.projects);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("get-team-deleted-files", move |ctx| {
                get_team_deleted_files(
                    Arc::clone(&store),
                    Arc::clone(&projects),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([ParamSpec::required(
                "team-id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let projects = Arc::clone(&self.projects);
        let clock = Arc::clone(&self.clock);
        let queue = self.queue.clone();
        registry.register(
            Command::new("permanently-delete-team-files", move |ctx| {
                permanently_delete_team_files(
                    Arc::clone(&store),
                    Arc::clone(&projects),
                    Arc::clone(&clock),
                    queue.clone(),
                    ctx,
                )
            })
            .params(trash_params()),
        );

        let store = Arc::clone(&self.store);
        let projects = Arc::clone(&self.projects);
        registry.register(
            Command::new("restore-deleted-team-files", move |ctx| {
                restore_deleted_team_files(Arc::clone(&store), Arc::clone(&projects), ctx)
            })
            .params(trash_params()),
        );
    }

    /// The two thumbnail reads (M56/M57).
    fn register_thumbnail_reads(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let blob_store = self.blob_store.clone();
        let enabled_features = self.enabled_features.clone();
        registry.register(
            Command::new("get-file-data-for-thumbnail", move |ctx| {
                get_file_data_for_thumbnail(
                    Arc::clone(&store),
                    blob_store.clone(),
                    enabled_features.clone(),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::optional("revn", ParamKind::Int),
                ParamSpec::optional("strip-frames-with-thumbnails", ParamKind::Bool),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-file-object-thumbnails", move |ctx| {
                get_file_object_thumbnails(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::optional("tag", ParamKind::Str),
            ])),
        );
    }

    /// The two object thumbnail soft deletes (M58).
    fn register_thumbnail_writes(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let media_store = self.media_store.clone();
        let clock = Arc::clone(&self.clock);
        let public_uri = self.public_uri.clone();
        let media_max_file_size = self.media_max_file_size;
        registry.register(
            Command::new("create-file-thumbnail", move |ctx| {
                create_file_thumbnail(
                    Arc::clone(&store),
                    media_store.clone(),
                    Arc::clone(&clock),
                    public_uri.clone(),
                    media_max_file_size,
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("revn", ParamKind::Int),
                ParamSpec::required("media", ParamKind::Any),
                ParamSpec::optional("props", ParamKind::Any),
            ]))
            .climits(command_limits("create-file-thumbnail"))
            .skip_audit(),
        );

        let store = Arc::clone(&self.store);
        let media_store = self.media_store.clone();
        let clock = Arc::clone(&self.clock);
        let media_max_file_size = self.media_max_file_size;
        registry.register(
            Command::new("create-file-object-thumbnail", move |ctx| {
                create_file_object_thumbnail(
                    Arc::clone(&store),
                    media_store.clone(),
                    Arc::clone(&clock),
                    media_max_file_size,
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("object-id", ParamKind::Str),
                ParamSpec::required("media", ParamKind::Any),
                ParamSpec::optional("tag", ParamKind::Str),
            ]))
            .climits(command_limits("create-file-object-thumbnail"))
            .skip_audit(),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("delete-file-object-thumbnail", move |ctx| {
                delete_file_object_thumbnail(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("object-id", ParamKind::Str),
            ]))
            .skip_audit(),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("delete-file-object-thumbnails", move |ctx| {
                delete_file_object_thumbnails(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "object-ids",
                ParamKind::Vec(Box::new(ParamKind::Str)),
            )]))
            .climits(command_limits("delete-file-object-thumbnails"))
            .skip_audit(),
        );
    }

    /// `clone-file-media-object` (M62), `upload-file-media-object` (M64) and
    /// `create-file-media-object-from-url` (M65).
    fn register_media_writes(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let media_store = self.media_store.clone();
        let clock = Arc::clone(&self.clock);
        let media_max_file_size = self.media_max_file_size;
        let quotes = self.quotes.clone();
        registry.register(
            Command::new("upload-file-media-object", move |ctx| {
                upload_file_media_object(
                    Arc::clone(&store),
                    media_store.clone(),
                    Arc::clone(&clock),
                    media_max_file_size,
                    quotes.clone(),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("is-local", ParamKind::Bool),
                ParamSpec::required("name", ParamKind::Str),
                ParamSpec::required("content", ParamKind::Any),
            ]))
            .climits(command_limits("upload-file-media-object")),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("clone-file-media-object", move |ctx| {
                clone_file_media_object(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("is-local", ParamKind::Bool),
                ParamSpec::required("id", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        let media_store = self.media_store.clone();
        let image_transport = self.image_transport.clone();
        let clock = Arc::clone(&self.clock);
        let media_max_file_size = self.media_max_file_size;
        registry.register(
            Command::new("create-file-media-object-from-url", move |ctx| {
                create_file_media_object_from_url(
                    Arc::clone(&store),
                    media_store.clone(),
                    image_transport.clone(),
                    Arc::clone(&clock),
                    media_max_file_size,
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("is-local", ParamKind::Bool),
                ParamSpec::required("url", ParamKind::Uri),
                ParamSpec::optional("name", ParamKind::Str),
            ]))
            .climits(command_limits("create-file-media-object-from-url")),
        );
    }

    /// `create-upload-session` and `upload-chunk` (M66).
    fn register_chunked_upload(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let max_chunks = self.max_chunks_per_session;
        let max_sessions = self.max_sessions_per_profile;
        let quotes = self.quotes.clone();
        registry.register(
            Command::new("create-upload-session", move |ctx| {
                create_upload_session(
                    Arc::clone(&store),
                    max_chunks,
                    max_sessions,
                    quotes.clone(),
                    ctx,
                )
            })
            .params(ParamSchema::new([ParamSpec::required(
                "total-chunks",
                ParamKind::Int,
            )])),
        );

        let store = Arc::clone(&self.store);
        let media_store = self.media_store.clone();
        let clock = Arc::clone(&self.clock);
        let max_chunk_size = self.upload_max_chunk_size;
        registry.register(
            Command::new("upload-chunk", move |ctx| {
                upload_chunk(
                    Arc::clone(&store),
                    media_store.clone(),
                    Arc::clone(&clock),
                    max_chunk_size,
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("session-id", ParamKind::Uuid),
                ParamSpec::required("index", ParamKind::Int),
                ParamSpec::required("content", ParamKind::Any),
            ])),
        );

        let store = Arc::clone(&self.store);
        let media_store = self.media_store.clone();
        let blob_store = self.blob_store.clone();
        let clock = Arc::clone(&self.clock);
        let media_max_file_size = self.media_max_file_size;
        registry.register(
            Command::new("assemble-file-media-object", move |ctx| {
                assemble_file_media_object(
                    Arc::clone(&store),
                    media_store.clone(),
                    blob_store.clone(),
                    Arc::clone(&clock),
                    media_max_file_size,
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("session-id", ParamKind::Uuid),
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("is-local", ParamKind::Bool),
                ParamSpec::required("name", ParamKind::Str),
                ParamSpec::required("mtype", ParamKind::Str),
            ]))
            .climits(command_limits("assemble-file-media-object")),
        );
    }

    fn register_file_reads(&self, registry: &mut Registry) {
        self.register_thumbnail_reads(registry);

        let store = Arc::clone(&self.store);
        let blob_store = self.blob_store.clone();
        let enabled_features = self.enabled_features.clone();
        registry.register(
            Command::new("get-file", move |ctx| {
                get_file(
                    Arc::clone(&store),
                    blob_store.clone(),
                    enabled_features.clone(),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::optional("features", ParamKind::Set(Box::new(ParamKind::Str))),
            ])),
        );

        let store = Arc::clone(&self.store);
        let blob_store = self.blob_store.clone();
        registry.register(
            Command::new("get-file-fragment", move |ctx| {
                get_file_fragment(Arc::clone(&store), blob_store.clone(), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("fragment-id", ParamKind::Uuid),
                ParamSpec::optional("share-id", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        let blob_store = self.blob_store.clone();
        let enabled_features = self.enabled_features.clone();
        registry.register(
            Command::new("get-page", move |ctx| {
                get_page(
                    Arc::clone(&store),
                    blob_store.clone(),
                    enabled_features.clone(),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::optional("page-id", ParamKind::Uuid),
                ParamSpec::optional("share-id", ParamKind::Uuid),
                ParamSpec::optional("object-id", ParamKind::Any),
                ParamSpec::optional("features", ParamKind::Set(Box::new(ParamKind::Str))),
            ])),
        );

        let store = Arc::clone(&self.store);
        let blob_store = self.blob_store.clone();
        registry.register(
            Command::new("get-file-stats", move |ctx| {
                get_file_stats(Arc::clone(&store), blob_store.clone(), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let blob_store = self.blob_store.clone();
        registry.register(
            Command::new("get-file-summary", move |ctx| {
                get_file_summary(Arc::clone(&store), blob_store.clone(), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("set-file-shared", move |ctx| {
                set_file_shared(Arc::clone(&store), Arc::clone(&clock), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::required("is-shared", ParamKind::Bool),
            ])),
        );
    }
}

fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

fn rename_file(store: Arc<dyn FileStore>, clock: Clock, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "id")?;
        let name = file_name(&ctx)?;
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let Some(row) = store.rename_file(file_id, &name, clock()).await? else {
            return Err(not_found());
        };
        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(row.id)),
            (Value::kw("name"), Value::str(row.name)),
            (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
            (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
        ]))
        .with_props(Value::map([
            (Value::kw("project-id"), Value::Uuid(row.project_id)),
            (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
            (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
        ])))
    })
}

fn delete_file(
    store: Arc<dyn FileStore>,
    clock: Clock,
    notifier: Arc<dyn Notifier>,
    queue: String,
    deletion_delay_ms: i64,
    subscriptions: bool,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "id")?;
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let now_ms = clock();
        let delay_ms = if subscriptions {
            match store.team_subscription(file_id).await? {
                Some(subscription) => crate::logical_deletion::deletion_delay_ms(
                    deletion_delay_ms,
                    Some(&subscription),
                ),
                None => deletion_delay_ms,
            }
        } else {
            deletion_delay_ms
        };
        let deleted_at_ms = now_ms.saturating_add(delay_ms);
        let Some(deleted) = store
            .delete_file(file_id, deleted_at_ms, now_ms, &queue)
            .await?
        else {
            return Err(not_found());
        };
        notifier
            .publish(
                file_id,
                notify::message([
                    (Value::kw("type"), Value::kw("file-deleted")),
                    (Value::kw("file-id"), Value::Uuid(file_id)),
                    (Value::kw("profile-id"), Value::Uuid(profile_id)),
                ]),
            )
            .await;
        Ok(CommandResult::empty().with_props(Value::map([
            (Value::kw("project-id"), Value::Uuid(deleted.project_id)),
            (Value::kw("name"), Value::str(deleted.name)),
            (
                Value::kw("created-at"),
                Value::Instant(deleted.created_at_ms),
            ),
            (
                Value::kw("modified-at"),
                Value::Instant(deleted.modified_at_ms),
            ),
        ])))
    })
}

/// `app.rpc.commands.management/duplicate-file`: copy one file and its media
/// rows into the same project.
fn duplicate_file(
    store: Arc<dyn FileStore>,
    projects: Arc<dyn ProjectStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let requested_name = optional_file_name(&ctx)?;
        let Some(row) = store.file_bundle(file_id).await? else {
            return Err(not_found());
        };
        match projects
            .project_permissions(profile_id, row.project_id)
            .await?
        {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }

        let mut index = BTreeMap::new();
        let copy = prepare_file_copy(
            store.as_ref(),
            blob_store.as_deref(),
            row,
            requested_name,
            true,
            Some(profile_id),
            clock(),
            &mut index,
        )
        .await?;
        let summary = Value::map([
            (Value::kw("id"), Value::Uuid(copy.id)),
            (Value::kw("name"), Value::str(copy.name.clone())),
            (Value::kw("project-id"), Value::Uuid(copy.project_id)),
            (Value::kw("revn"), Value::Integer(copy.revn)),
            (Value::kw("vern"), Value::Integer(i64::from(copy.vern))),
            (Value::kw("is-shared"), Value::Bool(copy.is_shared)),
            (Value::kw("created-at"), Value::Instant(copy.now_ms)),
            (Value::kw("modified-at"), Value::Instant(copy.now_ms)),
        ]);
        store.duplicate_file(copy).await?;
        Ok(CommandResult::ok(summary))
    })
}

/// Build one `FileCopy` from a source bundle. Shared by `duplicate-file` and
/// `duplicate-project`; both callers run it before the write transaction, and
/// the store sets the target `project_id` again for a project copy. The copy
/// starts in the source project.
///
/// `index` maps every source id to its copy id. `duplicate-project` seeds it
/// with all of the project's file ids so cross-file references resolve to the
/// duplicated files instead of the originals; `duplicate-file` passes an empty
/// map.
pub(crate) async fn prepare_file_copy(
    store: &dyn FileStore,
    blob_store: Option<&dyn FileBlobStore>,
    row: FileBundleRow,
    name: Option<String>,
    reset_shared: bool,
    profile_id: Option<Uuid>,
    now_ms: i64,
    index: &mut BTreeMap<Uuid, Uuid>,
) -> Result<FileCopy, Cause> {
    let file_id = row.id;
    let mut data = decode_realized_file(store, blob_store, &row).await?;
    let mut version = row.version;
    let mut migrations = row.migrations.clone();
    let mut features = row.features.clone();
    if file_migrations::need_migration(version.map(i64::from), &migrations) {
        let libraries = load_read_libraries(store, blob_store, file_id).await?;
        let outcome = file_migrations::migrate_file_with_libraries(
            version.map(i64::from),
            &migrations,
            file_id,
            &mut data,
            &libraries,
        )?;
        version = Some(i32::try_from(outcome.version).map_err(|_| {
            cause(
                "internal",
                "file-migration-version-invalid",
                Some("the migration version does not fit the file column"),
            )
        })?);
        migrations = outcome.migrations;
        for feature in outcome.features {
            if !features.contains(&feature) {
                features.push(feature);
            }
        }
    }

    let media_ids: Vec<Uuid> = collect_used_media(&data).into_iter().collect();
    let media_rows = store.file_media_objects(&media_ids).await?;
    let new_id = *index.entry(file_id).or_insert_with(Uuid::new_v4);
    let mut media = Vec::with_capacity(media_rows.len());
    for media_row in media_rows {
        let new_media_id = Uuid::new_v4();
        index.insert(media_row.id, new_media_id);
        media.push(DuplicatedMedia {
            id: new_media_id,
            name: media_row.name,
            width: media_row.width,
            height: media_row.height,
            mtype: media_row.mtype,
            is_local: media_row.is_local,
            media_id: media_row.media_id,
            thumbnail_id: media_row.thumbnail_id,
        });
    }

    let libraries = store
        .file_library_relations(file_id)
        .await?
        .into_iter()
        .map(|relation| FileLibraryRelation {
            library_file_id: index
                .get(&relation.library_file_id)
                .copied()
                .unwrap_or(relation.library_file_id),
            synced_at_ms: relation.synced_at_ms,
        })
        .collect();

    let data = copy_file_data(data, new_id, index);
    let (data, fragments) = if features
        .iter()
        .any(|feature| feature == "fdata/pointer-map")
    {
        shard_pointer_map(data, now_ms)?
    } else {
        (data, Vec::new())
    };
    let encoded = fdata::encode(&data, &fdata::Limits::default()).map_err(|_| {
        cause(
            "internal",
            "file-data-encode-failed",
            Some("the duplicated file data could not be encoded"),
        )
    })?;
    Ok(FileCopy {
        id: new_id,
        source_id: file_id,
        project_id: row.project_id,
        name: name.unwrap_or_else(|| row.name.clone()),
        revn: row.revn,
        vern: row.vern,
        version,
        migrations,
        is_shared: if reset_shared { false } else { row.is_shared },
        features,
        has_media_trimmed: row.has_media_trimmed,
        comment_thread_seqn: row.comment_thread_seqn,
        metadata: strip_storage_ref(&row.metadata),
        data: encoded,
        fragments,
        media,
        libraries,
        profile_id,
        now_ms,
    })
}

/// A copy always writes a fresh blob, so the source `storage-ref-id` must not
/// be carried into the new `file_data` row.
fn strip_storage_ref(raw: &str) -> String {
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return "{}".to_owned();
    };
    if let serde_json::Value::Object(map) = &mut value {
        map.remove("storage-ref-id");
        value.to_string()
    } else {
        "{}".to_owned()
    }
}

/// Decode one file bundle and resolve its pointer/object maps, mirroring
/// `bfc/get-file` with `:realize? true`.
pub(crate) async fn decode_realized_file(
    store: &dyn FileStore,
    blob_store: Option<&dyn FileBlobStore>,
    row: &FileBundleRow,
) -> Result<Value, Cause> {
    let mut data = decode_file_blob(
        row.backend,
        row.data.as_deref(),
        row.storage_ref_id.as_deref(),
        blob_store,
    )
    .await?;
    if row
        .features
        .iter()
        .any(|feature| feature == "fdata/pointer-map")
    {
        let loader = FilePointers {
            store,
            blob_store,
            file_id: row.id,
        };
        data = realize::realize_pointers(data, &loader).await?;
    }
    if row
        .features
        .iter()
        .any(|feature| feature == "fdata/objects-map")
    {
        data = realize::realize_objects(data);
    }
    Ok(data)
}

/// `get-resolved-file-libraries` for the read-migration pass: every linked
/// file decoded without its own migration pass, as the reference does.
async fn load_read_libraries(
    store: &dyn FileStore,
    blob_store: Option<&dyn FileBlobStore>,
    file_id: Uuid,
) -> Result<Libraries, Cause> {
    let mut libraries = Libraries::new();
    for id in store.file_library_ids(file_id).await? {
        if id == file_id {
            continue;
        }
        if let Some(row) = store.file_bundle(id).await? {
            libraries.insert(id, decode_realized_file(store, blob_store, &row).await?);
        }
    }
    Ok(libraries)
}

fn set_file_shared(store: Arc<dyn FileStore>, clock: Clock, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "id")?;
        let is_shared = match ctx.param("is-shared") {
            Some(Value::Bool(value)) => *value,
            _ => return Err(params_validation()),
        };
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let Some(outcome) = store.set_file_shared(file_id, is_shared, clock()).await? else {
            return Err(not_found());
        };
        let row = match outcome {
            SetFileSharedOutcome::Updated(row) | SetFileSharedOutcome::Unchanged(row) => row,
        };
        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(row.id)),
            (Value::kw("name"), Value::str(row.name.clone())),
            (Value::kw("is-shared"), Value::Bool(row.is_shared)),
        ]))
        .with_props(Value::map([
            (Value::kw("name"), Value::str(row.name)),
            (Value::kw("project-id"), Value::Uuid(row.project_id)),
            (Value::kw("is-shared"), Value::Bool(row.is_shared)),
        ])))
    })
}

fn move_files(
    store: Arc<dyn FileStore>,
    projects: Arc<dyn ProjectStore>,
    enabled_features: BTreeSet<String>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_ids = uuid_set(&ctx, "ids")?;
        let project_id = required_uuid(&ctx, "project-id")?;
        let rows = store.file_projects(&file_ids).await?;
        if rows.len() != file_ids.len() {
            return Err(not_found());
        }
        if rows.iter().any(|row| row.project_id == project_id) {
            return Err(cant_move_to_same_project());
        }

        let destination_team = projects
            .project_team(project_id)
            .await?
            .ok_or_else(not_found)?;
        match projects.project_permissions(profile_id, project_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }

        let source_projects: BTreeSet<Uuid> = rows.iter().map(|row| row.project_id).collect();
        for source_project in &source_projects {
            match projects
                .project_permissions(profile_id, *source_project)
                .await?
            {
                Some(flags) if flags.edits() => {}
                Some(_) | None => return Err(not_found()),
            }
        }

        // Clojure takes the team of the first source project for the
        // compatibility check.
        let Some(first_source) = source_projects.iter().next().copied() else {
            return Err(not_found());
        };
        let source_team = projects
            .project_team(first_source)
            .await?
            .ok_or_else(not_found)?;
        let source_features = projects.team_features(source_team).await?;
        let destination_features = projects.team_features(destination_team).await?;
        super::projects::check_teams_compatibility(&source_features, &destination_features)?;

        let enabled = config::team_enabled_from(&enabled_features, &destination_features);
        for features in store.file_features(&file_ids).await? {
            check_file_features(&enabled, &features)?;
        }

        store
            .move_files(
                &file_ids,
                project_id,
                &source_projects.into_iter().collect::<Vec<_>>(),
                clock(),
            )
            .await?;
        Ok(CommandResult::empty())
    })
}

fn get_file_info(store: Arc<dyn FileStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let file_id = required_uuid(&ctx, "id")?;
        let Some(row) = store.file_info(file_id).await? else {
            return Err(not_found());
        };
        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(row.id)),
            (Value::kw("deleted-at"), Value::Nil),
        ])))
    })
}

fn file_etag(profile_id: Uuid, row: &FileEtagRow, flags: RoleFlags) -> String {
    let is_admin = flags.is_owner || flags.is_admin;
    let can_edit = is_admin || flags.can_edit;
    let permissions = format!(
        "type=membership&is-owner={}&is-admin={}&can-edit={}&can-read=true&is-logged=true",
        flags.is_owner, is_admin, can_edit
    );
    let source = format!(
        "{profile_id}/{}/{}/{}/{}/{}/",
        row.revn,
        row.vern,
        etag_migrations(),
        row.modified_at_ms,
        permissions
    );
    let digest = Blake2b::<U32>::digest(source.as_bytes());
    format!("W/\"{}\"", URL_SAFE_NO_PAD.encode(digest))
}

/// `(hash fmg/available-migrations)` of `get-file-etag`.
///
/// The digest follows the registered migration list, so shipping a new
/// migration changes every file `ETag` even when the row is untouched.
fn etag_migrations() -> &'static str {
    static MARKER: OnceLock<String> = OnceLock::new();
    MARKER.get_or_init(|| {
        let source = super::file_create::AVAILABLE_MIGRATIONS.join(",");
        let digest = Blake2b::<U32>::digest(source.as_bytes());
        URL_SAFE_NO_PAD.encode(digest)
    })
}

fn if_none_match(ctx: &CommandContext, etag: &str) -> bool {
    ctx.headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim() == etag)
}

pub(crate) fn feature_error(code: &str, feature: &str, hint: impl Into<String>) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("restriction")),
        (Value::kw("code"), Value::kw(code)),
        (Value::kw("feature"), Value::str(feature)),
        (Value::kw("hint"), Value::str(hint.into())),
    ]))
}

pub(crate) fn check_client_features(
    enabled_features: &BTreeSet<String>,
    client_features: Option<&Value>,
) -> Result<(), Cause> {
    let Some(client_features) = client_features else {
        return Ok(());
    };
    let Some(items) = client_features.items() else {
        return Ok(());
    };
    let client_features: BTreeSet<&str> = items.into_iter().filter_map(Value::as_str).collect();
    let unsupported: Vec<&str> = enabled_features
        .iter()
        .filter(|feature| {
            !client_features.contains(feature.as_str())
                && !config::FRONTEND_ONLY_FEATURES.contains(&feature.as_str())
                && !config::BACKEND_ONLY_FEATURES.contains(&feature.as_str())
        })
        .map(String::as_str)
        .collect();
    if let Some(feature) = unsupported.first() {
        return Err(feature_error(
            "feature-not-supported",
            feature,
            format!(
                "client declares no support for '{}' features",
                unsupported.join(",")
            ),
        ));
    }
    Ok(())
}

pub(crate) fn check_file_features(
    enabled_features: &BTreeSet<String>,
    file_features: &[String],
) -> Result<(), Cause> {
    let file_features: BTreeSet<String> = file_features
        .iter()
        .filter(|feature| !feature.starts_with("ephimeral/"))
        .cloned()
        .collect();
    let missing = enabled_features
        .difference(&file_features)
        .find(|feature| !config::NO_MIGRATION_FEATURES.contains(&feature.as_str()));
    if let Some(feature) = missing {
        return Err(feature_error(
            "file-feature-mismatch",
            feature,
            format!("enabled feature '{feature}' not present in file (missing migration)"),
        ));
    }
    if !file_features.contains("components/v2") {
        return Err(cause(
            "restriction",
            "file-in-components-v1",
            Some("components v1 is deprecated"),
        ));
    }
    let not_enabled = file_features.difference(enabled_features).find(|feature| {
        !config::BACKEND_ONLY_FEATURES.contains(&feature.as_str())
            && !config::FRONTEND_ONLY_FEATURES.contains(&feature.as_str())
    });
    if let Some(feature) = not_enabled {
        return Err(feature_error(
            "file-feature-mismatch",
            feature,
            format!("file feature '{feature}' not enabled"),
        ));
    }
    Ok(())
}

struct ReadFileData {
    data: Value,
    version: Option<i32>,
    migrations: Vec<String>,
    features: Vec<String>,
    migrated: bool,
}

/// Read the file data and, when the file was outdated, write the migration
/// result back like Clojure's `migrate-file` + `update-file!` pair.
async fn read_file_data_and_persist(
    store: &dyn FileStore,
    blob_store: Option<&dyn FileBlobStore>,
    row: &FileBundleRow,
    file_id: Uuid,
    client_features: Option<&Value>,
) -> Result<ReadFileData, Cause> {
    let read = read_file_data(store, blob_store, row, file_id, client_features, true).await?;
    if read.migrated {
        let version = read.version.ok_or_else(|| {
            cause(
                "internal",
                "file-migration-version-missing",
                Some("the migration pass produced no file version"),
            )
        })?;
        let persisted = store
            .persist_read_migration(
                file_id,
                &read.data,
                version,
                &read.migrations,
                &read.features,
            )
            .await?;
        if !persisted {
            tracing::warn!(
                file_id = %file_id,
                "read-time migration was not persisted"
            );
        }
    }
    Ok(read)
}

/// Mirrors `bfc/get-file`: outdated files are realized and migrated before
/// the feature checks, while current files only realize what the client
/// cannot decode.
async fn read_file_data(
    store: &dyn FileStore,
    blob_store: Option<&dyn FileBlobStore>,
    row: &FileBundleRow,
    file_id: Uuid,
    client_features: Option<&Value>,
    realize: bool,
) -> Result<ReadFileData, Cause> {
    let mut version = row.version;
    let mut migrations = row.migrations.clone();
    let mut features = row.features.clone();
    let data = if file_migrations::need_migration(version.map(i64::from), &migrations) {
        let mut data = decode_realized_file(store, blob_store, row).await?;
        if let Value::Map(mut map) = data {
            map.insert(Value::kw("id"), Value::Uuid(file_id));
            data = Value::Map(map);
        }
        let libraries = load_read_libraries(store, blob_store, file_id).await?;
        let outcome = file_migrations::migrate_file_with_libraries(
            version.map(i64::from),
            &migrations,
            file_id,
            &mut data,
            &libraries,
        )?;
        version = Some(i32::try_from(outcome.version).map_err(|_| {
            cause(
                "internal",
                "file-migration-version-invalid",
                Some("the migration version does not fit the file column"),
            )
        })?);
        migrations = outcome.migrations;
        for feature in outcome.features {
            if !features.contains(&feature) {
                features.push(feature);
            }
        }
        data
    } else {
        let mut data = decode_file_blob(
            row.backend,
            row.data.as_deref(),
            row.storage_ref_id.as_deref(),
            blob_store,
        )
        .await?;
        if realize {
            if realize::needs_realize(&row.features, client_features, "fdata/pointer-map") {
                let loader = FilePointers {
                    store,
                    blob_store,
                    file_id,
                };
                data = realize::realize_pointers(data, &loader).await?;
            }
            if realize::needs_realize(&row.features, client_features, "fdata/objects-map") {
                data = realize::realize_objects(data);
            }
        }
        data
    };
    Ok(ReadFileData {
        data,
        version,
        migrations,
        features,
        migrated: file_migrations::need_migration(row.version.map(i64::from), &row.migrations),
    })
}

/// Read path used by the analytics commands (`get-file-stats` and
/// `get-file-summary`). Clojure runs `bfc/get-file` there and walks the data
/// under `pmap/*load-fn*`, so pointers resolve even when the client claims the
/// feature. Do the same: migrate when needed, otherwise realize every pointer.
pub(crate) async fn read_file_data_for_analytics(
    store: &dyn FileStore,
    blob_store: Option<&dyn FileBlobStore>,
    row: &FileBundleRow,
    file_id: Uuid,
) -> Result<Value, Cause> {
    let read = read_file_data_and_persist(store, blob_store, row, file_id, None).await?;
    if read.migrated {
        return Ok(read.data);
    }
    let loader = FilePointers {
        store,
        blob_store,
        file_id,
    };
    realize::realize_pointers(read.data, &loader).await
}

fn get_file(
    store: Arc<dyn FileStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    enabled_features: BTreeSet<String>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "id")?;
        // Any relation row grants read access in `get-file-permissions`.
        let Some(flags) = store.file_permissions(profile_id, file_id).await? else {
            return Err(not_found());
        };
        let Some(version) = store.file_etag(file_id).await? else {
            return Err(not_found());
        };
        let etag = file_etag(profile_id, &version, flags);
        if if_none_match(&ctx, &etag) {
            return Ok(CommandResult::empty()
                .with_status(304)
                .with_header("etag", etag));
        }
        let Some(row) = store.file_bundle(file_id).await? else {
            return Err(not_found());
        };
        let team_features = config::team_enabled_from(&enabled_features, &row.team_features);
        check_client_features(&team_features, ctx.param("features"))?;
        let client_features = ctx.param("features");
        let ReadFileData {
            data,
            version,
            migrations,
            features: file_features,
            ..
        } = read_file_data_and_persist(
            store.as_ref(),
            blob_store.as_deref(),
            &row,
            file_id,
            client_features,
        )
        .await?;
        check_file_features(&team_features, &file_features)?;
        let features: BTreeSet<String> = file_features.into_iter().collect();
        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(row.id)),
            (
                Value::kw("features"),
                Value::Set(features.into_iter().map(Value::str).collect()),
            ),
            (
                Value::kw("has-media-trimmed"),
                Value::Bool(row.has_media_trimmed),
            ),
            (
                Value::kw("comment-thread-seqn"),
                Value::Integer(row.comment_thread_seqn),
            ),
            (Value::kw("name"), Value::str(row.name)),
            (Value::kw("revn"), Value::Integer(row.revn)),
            (Value::kw("vern"), Value::Integer(i64::from(row.vern))),
            (
                Value::kw("version"),
                version.map_or(Value::Nil, |value| Value::Integer(i64::from(value))),
            ),
            (
                Value::kw("migrations"),
                Value::Set(migrations.into_iter().map(Value::str).collect()),
            ),
            (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
            (Value::kw("is-shared"), Value::Bool(row.is_shared)),
            (Value::kw("project-id"), Value::Uuid(row.project_id)),
            (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
            (Value::kw("data"), data),
            (Value::kw("permissions"), permission_map(flags)),
        ]))
        .with_header("etag", etag))
    })
}

fn get_file_fragment(
    store: Arc<dyn FileStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let fragment_id = required_uuid(&ctx, "fragment-id")?;
        let share_id = ctx.param("share-id").and_then(Value::as_uuid);
        let Some(grant) = resolve_read_grant(store.as_ref(), profile_id, file_id, share_id).await?
        else {
            return Err(not_found());
        };
        let Some(row) = store.file_fragment(file_id, fragment_id).await? else {
            return Err(not_found());
        };
        if let ReadGrant::ShareLink { pages } = &grant {
            if !fragment_in_share_scope(
                store.as_ref(),
                blob_store.as_deref(),
                file_id,
                fragment_id,
                pages,
            )
            .await?
            {
                return Err(not_found());
            }
        }
        let data = decode_file_blob(
            row.backend,
            row.data.as_deref(),
            row.storage_ref_id.as_deref(),
            blob_store.as_deref(),
        )
        .await?;
        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(row.id)),
            (Value::kw("file-id"), Value::Uuid(row.file_id)),
            (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
            (Value::kw("content"), data),
        ])))
    })
}

fn get_file_stats(
    store: Arc<dyn FileStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "id")?;
        if store.file_permissions(profile_id, file_id).await?.is_none() {
            return Err(not_found());
        }
        let Some(row) = store.file_bundle(file_id).await? else {
            return Err(not_found());
        };
        // `get-file-stats` calls `bfc/get-file`, which migrates outdated files
        // before `calc-file-stats` walks the realized data.
        let data =
            read_file_data_for_analytics(store.as_ref(), blob_store.as_deref(), &row, file_id)
                .await?;
        let stats = stats::calc_file_stats(&data).ok_or_else(corrupt_file_data)?;
        let libraries = store.file_library_counts(file_id).await?;
        Ok(CommandResult::ok(Value::map([
            (Value::kw("file-id"), Value::Uuid(file_id)),
            (Value::kw("page-count"), Value::Integer(stats.page_count)),
            (Value::kw("shape-counts"), stats.shape_counts_value()),
            (
                Value::kw("component-count"),
                Value::Integer(stats.component_count),
            ),
            (
                Value::kw("deleted-component-count"),
                Value::Integer(stats.deleted_component_count),
            ),
            (Value::kw("color-count"), Value::Integer(stats.color_count)),
            (
                Value::kw("typography-count"),
                Value::Integer(stats.typography_count),
            ),
            (
                Value::kw("library-count"),
                Value::Integer(libraries.library_count),
            ),
            (
                Value::kw("referenced-by-count"),
                Value::Integer(libraries.referenced_by_count),
            ),
            (Value::kw("revn"), Value::Integer(row.revn)),
            (Value::kw("updated-at"), Value::Instant(row.modified_at_ms)),
        ])))
    })
}

fn get_file_summary(
    store: Arc<dyn FileStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "id")?;
        if store.file_permissions(profile_id, file_id).await?.is_none() {
            return Err(not_found());
        }
        let Some(row) = store.file_bundle(file_id).await? else {
            return Err(not_found());
        };
        // `get-file-summary` counts against `bfc/get-file` output, so an
        // outdated file migrates first and persists the result.
        let data =
            read_file_data_for_analytics(store.as_ref(), blob_store.as_deref(), &row, file_id)
                .await?;
        let mut summary = summary::calc_library_summary(&data).ok_or_else(corrupt_file_data)?;
        summary.insert(Value::kw("name"), Value::str(row.name));
        Ok(CommandResult::ok(Value::Map(summary)))
    })
}

/// Resolve `perms/get-file-read-permissions`: a membership relation wins over
/// an optional share link, and no relation plus no link grants nothing.
enum ReadGrant {
    Membership,
    ShareLink { pages: Vec<Uuid> },
}

async fn resolve_read_grant(
    store: &dyn FileStore,
    profile_id: Uuid,
    file_id: Uuid,
    share_id: Option<Uuid>,
) -> Result<Option<ReadGrant>, Cause> {
    if store.file_permissions(profile_id, file_id).await?.is_some() {
        return Ok(Some(ReadGrant::Membership));
    }
    let Some(share_id) = share_id else {
        return Ok(None);
    };
    Ok(store
        .share_link_scope(share_id, file_id)
        .await?
        .map(|pages| ReadGrant::ShareLink { pages }))
}

/// `get-used-pointer-ids` over the pages a share link grants. Only the file
/// data top level and each allowed page value can carry a pointer.
async fn fragment_in_share_scope(
    store: &dyn FileStore,
    blob_store: Option<&dyn FileBlobStore>,
    file_id: Uuid,
    fragment_id: Uuid,
    pages: &[Uuid],
) -> Result<bool, Cause> {
    let Some(row) = store.file_bundle(file_id).await? else {
        return Ok(false);
    };
    // `check-fragment-scope!` reads through `bfc/get-file :read-only? true`:
    // outdated files migrate in memory but the result is not written back.
    // A current file keeps its pointer maps, because Clojure does not ask for
    // realization on this path.
    let data = read_file_data(store, blob_store, &row, file_id, None, false)
        .await?
        .data;
    let Some(data) = data.as_map() else {
        return Ok(false);
    };
    for (key, value) in data.iter() {
        if key == &Value::kw("pages-index") {
            continue;
        }
        if pointer_id(value) == Some(fragment_id) {
            return Ok(true);
        }
    }
    let Some(index) = data.get_kw("pages-index").and_then(Value::as_map) else {
        return Ok(false);
    };
    Ok(pages.iter().any(|page| {
        index
            .get(&Value::Uuid(*page))
            .is_some_and(|value| pointer_id(value) == Some(fragment_id))
    }))
}

fn pointer_id(value: &Value) -> Option<Uuid> {
    match value {
        Value::Pointer { id, .. } => id.as_uuid(),
        _ => None,
    }
}

/// `::get-page`: one page, with shape thumbnails and, optionally, all objects
/// outside the requested object tree removed.
fn get_page(
    store: Arc<dyn FileStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    enabled_features: BTreeSet<String>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let page_id = ctx.param("page-id").and_then(Value::as_uuid);
        let object_ids = object_ids_param(&ctx)?;
        if object_ids.is_some() && page_id.is_none() {
            return Err(params_validation());
        }
        let share_id = ctx.param("share-id").and_then(Value::as_uuid);
        let Some(grant) = resolve_read_grant(store.as_ref(), profile_id, file_id, share_id).await?
        else {
            return Err(not_found());
        };
        let Some(row) = store.file_bundle(file_id).await? else {
            return Err(not_found());
        };
        let team_features = config::team_enabled_from(&enabled_features, &row.team_features);
        check_client_features(&team_features, ctx.param("features"))?;
        // Clojure calls `bfc/get-file` with `:read-only? true`, so the page
        // comes from migrated data but the migration never writes back.
        let ReadFileData {
            data,
            features: file_features,
            ..
        } = read_file_data(
            store.as_ref(),
            blob_store.as_deref(),
            &row,
            file_id,
            ctx.param("features"),
            true,
        )
        .await?;
        check_file_features(&team_features, &file_features)?;
        let Some(data) = data.as_map() else {
            return Err(corrupt_file_data());
        };
        let pages: Vec<Uuid> = data
            .get_kw("pages")
            .and_then(Value::items)
            .map(|items| items.into_iter().filter_map(Value::as_uuid).collect())
            .unwrap_or_default();
        let Some(resolved_page_id) = page_id.or_else(|| pages.first().copied()) else {
            return Ok(CommandResult::ok(Value::Nil));
        };
        if let ReadGrant::ShareLink { pages } = &grant {
            if !pages.contains(&resolved_page_id) {
                return Err(not_found());
            }
        }
        let Some(page) = data
            .get_kw("pages-index")
            .and_then(Value::as_map)
            .and_then(|index| index.get(&Value::Uuid(resolved_page_id)).cloned())
        else {
            return Ok(CommandResult::ok(Value::Nil));
        };
        let loader = FilePointers {
            store: store.as_ref(),
            blob_store: blob_store.as_deref(),
            file_id,
        };
        let page = realize::resolve_pointer(&loader, page).await?;
        let page = prune_thumbnails(page);
        let page = match object_ids {
            Some(ids) => prune_objects(page, &ids),
            None => page,
        };
        Ok(CommandResult::ok(page))
    })
}

/// `::get-file-data-for-thumbnail`: the page the dashboard thumbnail worker
/// renders, pruned to the chosen frame (M56).
fn get_file_data_for_thumbnail(
    store: Arc<dyn FileStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    enabled_features: BTreeSet<String>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let strip = match ctx.param("strip-frames-with-thumbnails") {
            None | Some(Value::Nil) => true,
            Some(Value::Bool(value)) => *value,
            Some(_) => return Err(params_validation()),
        };
        // `files/check-read-permissions!`: a relation row is the only grant.
        if store.file_permissions(profile_id, file_id).await?.is_none() {
            return Err(not_found());
        }
        let Some(row) = store.file_bundle(file_id).await? else {
            return Err(not_found());
        };
        let team_features = config::team_enabled_from(&enabled_features, &row.team_features);
        check_file_features(&team_features, &row.features)?;
        let loader = FilePointers {
            store: store.as_ref(),
            blob_store: blob_store.as_deref(),
            file_id,
        };
        let data = decode_file_blob(
            row.backend,
            row.data.as_deref(),
            row.storage_ref_id.as_deref(),
            blob_store.as_deref(),
        )
        .await?;
        let data = realize::realize_pointers(data, &loader).await?;
        let Some(data) = data.as_map() else {
            return Err(corrupt_file_data());
        };
        let pages = data.get_kw("pages-index").and_then(Value::as_map);
        let marked = pages.and_then(find_thumbnail_frame);
        let page_id = marked.map(|(page, _)| page).or_else(|| {
            data.get_kw("pages")
                .and_then(Value::items)
                .and_then(|items| items.first().and_then(|value| value.as_uuid()))
        });
        let Some(page_id) = page_id else {
            return Ok(CommandResult::ok(thumbnail_response(
                file_id,
                row.revn,
                Value::Nil,
            )));
        };
        let Some(page) = pages
            .and_then(|index| index.get(&Value::Uuid(page_id)))
            .cloned()
        else {
            return Ok(CommandResult::ok(thumbnail_response(
                file_id,
                row.revn,
                Value::Nil,
            )));
        };
        let frame_id = marked.map(|(_, frame)| frame);
        let object_ids: Vec<String> = match frame_id {
            Some(frame) => vec![thumbnail_object_id(file_id, page_id, frame)],
            None => page_frames(page.get_kw("objects"))
                .into_iter()
                .map(|frame| thumbnail_object_id(file_id, page_id, frame))
                .collect(),
        };
        // Clojure always runs the lookup; the map is only read when stripping,
        // so skipping the query when `false` keeps the answer identical.
        let thumbnails = if strip {
            store.file_object_thumbnails(file_id, &object_ids).await?
        } else {
            BTreeMap::new()
        };
        let page = thumbnail_page(page, file_id, page_id, frame_id, strip, &thumbnails);
        Ok(CommandResult::ok(thumbnail_response(
            file_id, row.revn, page,
        )))
    })
}

/// `::get-file-object-thumbnails`: every active object thumbnail of a file,
/// optionally narrowed to one tag.
fn get_file_object_thumbnails(store: Arc<dyn FileStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let tag = match ctx.param("tag") {
            None | Some(Value::Nil) => None,
            Some(Value::Str(tag)) if tag.chars().count() <= 50 => Some(tag.clone()),
            Some(_) => return Err(params_validation()),
        };
        if store.file_permissions(profile_id, file_id).await?.is_none() {
            return Err(not_found());
        }
        let thumbnails = store
            .file_object_thumbnails_by_tag(file_id, tag.as_deref())
            .await?;
        Ok(CommandResult::ok(Value::map(thumbnails.into_iter().map(
            |(object_id, media_id)| (Value::str(object_id), Value::Uuid(media_id)),
        ))))
    })
}

/// One parsed `media.v/schema:upload` value.
pub(crate) struct ThumbnailUpload {
    pub(crate) size: i64,
    pub(crate) mtype: String,
    pub(crate) bytes: Vec<u8>,
}

/// `::create-file-thumbnail`: store the grid image and upsert its row.
fn create_file_thumbnail(
    store: Arc<dyn FileStore>,
    media_store: Option<Arc<dyn FileMediaStore>>,
    clock: Clock,
    public_uri: String,
    media_max_file_size: usize,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let Some(revn) = ctx.param("revn").and_then(Value::as_i64) else {
            return Err(params_validation());
        };
        let upload = validate_thumbnail_upload(ctx.param("media"), media_max_file_size)?;
        let props = match ctx.param("props") {
            None | Some(Value::Nil) => Value::map([]),
            Some(props) => props.clone(),
        };
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            _ => return Err(not_found()),
        }
        if !store.file_exists(file_id).await? {
            return Err(not_found());
        }
        let Some(media_store) = media_store else {
            return Err(cause(
                "restriction",
                "media-storage-unsupported",
                Some("thumbnail storage is not configured"),
            ));
        };
        let media_id = media_store
            .put_file_thumbnail(upload.bytes, &upload.mtype)
            .await
            .map_err(|_| {
                cause(
                    "internal",
                    "media-storage-write-failed",
                    Some("the thumbnail could not be stored"),
                )
            })?;
        if store
            .upsert_file_thumbnail(file_id, revn, media_id, &props, clock())
            .await?
            .is_none()
        {
            return Err(not_found());
        }
        Ok(CommandResult::ok(Value::map([
            (
                Value::kw("uri"),
                Value::str(format!("{public_uri}/assets/by-id/{media_id}")),
            ),
            (Value::kw("id"), Value::Uuid(media_id)),
        ])))
    })
}

/// `::create-file-object-thumbnail`: store a frame/component preview and
/// upsert its tagged row.
fn create_file_object_thumbnail(
    store: Arc<dyn FileStore>,
    media_store: Option<Arc<dyn FileMediaStore>>,
    clock: Clock,
    media_max_file_size: usize,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let Some(object_id) = ctx.param("object-id").and_then(Value::as_str) else {
            return Err(params_validation());
        };
        if object_id.is_empty() || object_id.chars().count() > 250 {
            return Err(params_validation());
        }
        let tag = match ctx.param("tag") {
            None | Some(Value::Nil) => "frame",
            Some(Value::Str(tag)) if tag.chars().count() <= 50 => tag.as_str(),
            Some(_) => return Err(params_validation()),
        };
        let upload = validate_thumbnail_upload(ctx.param("media"), media_max_file_size)?;
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            _ => return Err(not_found()),
        }
        if !store.file_exists(file_id).await? {
            return Ok(CommandResult::ok(Value::Nil));
        }
        let Some(media_store) = media_store else {
            return Err(cause(
                "restriction",
                "media-storage-unsupported",
                Some("thumbnail storage is not configured"),
            ));
        };
        let media_id = media_store
            .put_object_thumbnail(upload.bytes, &upload.mtype)
            .await
            .map_err(|_| {
                cause(
                    "internal",
                    "media-storage-write-failed",
                    Some("the thumbnail could not be stored"),
                )
            })?;
        let Some(row) = store
            .upsert_object_thumbnail(file_id, object_id, tag, media_id, clock())
            .await?
        else {
            return Ok(CommandResult::ok(Value::Nil));
        };
        Ok(CommandResult::ok(object_thumbnail_response(row)))
    })
}

fn object_thumbnail_response(row: ObjectThumbnailRow) -> Value {
    Value::map([
        (Value::kw("file-id"), Value::Uuid(row.file_id)),
        (Value::kw("object-id"), Value::str(row.object_id)),
        (Value::kw("tag"), Value::str(row.tag)),
        (Value::kw("media-id"), Value::Uuid(row.media_id)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (
            Value::kw("updated-at"),
            row.updated_at_ms.map_or(Value::Nil, Value::Instant),
        ),
        (
            Value::kw("deleted-at"),
            row.deleted_at_ms.map_or(Value::Nil, Value::Instant),
        ),
    ])
}

/// `::upload-file-media-object`: store the main image and its optional
/// thumbnail, then insert the media row.
fn upload_file_media_object(
    store: Arc<dyn FileStore>,
    media_store: Option<Arc<dyn FileMediaStore>>,
    clock: Clock,
    media_max_file_size: usize,
    quotes: Option<Arc<QuoteChecker>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let is_local = match ctx.param("is-local") {
            Some(Value::Bool(value)) => *value,
            _ => return Err(params_validation()),
        };
        let Some(Value::Str(name)) = ctx.param("name") else {
            return Err(params_validation());
        };
        if name.chars().count() > FILE_NAME_MAX {
            return Err(params_validation());
        }
        let upload = parse_thumbnail_upload(ctx.param("content"))?;
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            _ => return Err(not_found()),
        }
        validate_media_type(&upload)?;
        validate_media_size(&upload, media_max_file_size)?;
        if let Some(quotes) = quotes {
            let team_id = store.file_team_id(file_id).await?.ok_or_else(not_found)?;
            let size = i64::try_from(upload.bytes.len()).unwrap_or(i64::MAX);
            quotes
                .check(
                    QuoteTarget::MediaStorageBytesPerTeam,
                    &QuoteRequest::new(profile_id)
                        .with_team(team_id)
                        .with_incr(size),
                )
                .await?;
        }
        if store.file_info(file_id).await?.is_none() {
            return Err(not_found());
        }
        let Some(media_store) = media_store else {
            return Err(cause(
                "restriction",
                "media-storage-unsupported",
                Some("media storage is not configured"),
            ));
        };
        let processed = media::process_image(&upload.mtype, &upload.bytes)?;
        let Some(row) = persist_file_media_object(
            &store,
            &media_store,
            &clock,
            file_id,
            is_local,
            name,
            processed,
        )
        .await?
        else {
            return Err(not_found());
        };
        Ok(CommandResult::ok(media_object_response(row)))
    })
}

/// `::create-file-media-object-from-url`: download one remote image and store
/// it like an upload.
fn create_file_media_object_from_url(
    store: Arc<dyn FileStore>,
    media_store: Option<Arc<dyn FileMediaStore>>,
    image_transport: Option<Arc<dyn BinaryTransport>>,
    clock: Clock,
    media_max_file_size: usize,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let is_local = match ctx.param("is-local") {
            Some(Value::Bool(value)) => *value,
            _ => return Err(params_validation()),
        };
        let Some(Value::Uri(url)) = ctx.param("url") else {
            return Err(params_validation());
        };
        let name = match ctx.param("name") {
            None | Some(Value::Nil) => "unknown".to_owned(),
            Some(Value::Str(name)) => {
                if name.chars().count() > FILE_NAME_MAX {
                    return Err(params_validation());
                }
                name.clone()
            }
            Some(_) => return Err(params_validation()),
        };
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            _ => return Err(not_found()),
        }
        if store.file_info(file_id).await?.is_none() {
            return Err(not_found());
        }
        let Some(media_store) = media_store else {
            return Err(cause(
                "restriction",
                "media-storage-unsupported",
                Some("media storage is not configured"),
            ));
        };
        let Some(image_transport) = image_transport else {
            return Err(cause(
                "restriction",
                "media-download-unsupported",
                Some("image download is not configured"),
            ));
        };
        let downloaded =
            media::download_image(image_transport.as_ref(), url, media_max_file_size).await?;
        let processed = media::process_image(&downloaded.mtype, &downloaded.bytes)?;
        let Some(row) = persist_file_media_object(
            &store,
            &media_store,
            &clock,
            file_id,
            is_local,
            &name,
            processed,
        )
        .await?
        else {
            return Err(not_found());
        };
        Ok(CommandResult::ok(media_object_response(row)))
    })
}

/// Store the processed image and its optional thumbnail, then insert the
/// media row. `None` means the file stopped being live before the insert.
async fn persist_file_media_object(
    store: &Arc<dyn FileStore>,
    media_store: &Arc<dyn FileMediaStore>,
    clock: &Clock,
    file_id: Uuid,
    is_local: bool,
    name: &str,
    processed: media::ProcessedMedia,
) -> Result<Option<FileMediaObjectRow>, Cause> {
    let (width, height, mtype, media_id, thumbnail_id) =
        store_processed_image(media_store, processed).await?;
    store
        .insert_file_media_object(
            file_id,
            is_local,
            name,
            media_id,
            thumbnail_id,
            width,
            height,
            &mtype,
            clock(),
        )
        .await
}

/// Write the main image and its optional thumbnail; return the row fields.
async fn store_processed_image(
    media_store: &Arc<dyn FileMediaStore>,
    processed: media::ProcessedMedia,
) -> Result<(i64, i64, String, Uuid, Option<Uuid>), Cause> {
    let media_id = media_store
        .put_file_media_object(processed.main, &processed.mtype)
        .await
        .map_err(media_write_failed)?;
    let thumbnail_id = match processed.thumbnail {
        Some(bytes) => Some(
            media_store
                .put_file_media_object(bytes, "image/jpeg")
                .await
                .map_err(media_write_failed)?,
        ),
        None => None,
    };
    Ok((
        processed.width,
        processed.height,
        processed.mtype,
        media_id,
        thumbnail_id,
    ))
}

/// `::assemble-file-media-object`: concatenate one session's chunks, process
/// the image and store it, consuming the session in the insert transaction.
fn assemble_file_media_object(
    store: Arc<dyn FileStore>,
    media_store: Option<Arc<dyn FileMediaStore>>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    clock: Clock,
    media_max_file_size: usize,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let session_id = required_uuid(&ctx, "session-id")?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let is_local = match ctx.param("is-local") {
            Some(Value::Bool(value)) => *value,
            _ => return Err(params_validation()),
        };
        let Some(Value::Str(name)) = ctx.param("name") else {
            return Err(params_validation());
        };
        if name.chars().count() > FILE_NAME_MAX {
            return Err(params_validation());
        }
        let Some(Value::Str(mtype)) = ctx.param("mtype") else {
            return Err(params_validation());
        };
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            _ => return Err(not_found()),
        }
        let Some(media_store) = media_store else {
            return Err(cause(
                "restriction",
                "media-storage-unsupported",
                Some("media storage is not configured"),
            ));
        };
        let Some(blob_store) = blob_store else {
            return Err(cause(
                "restriction",
                "media-storage-unsupported",
                Some("chunk storage is not configured"),
            ));
        };
        let chunks = upload_session_chunk_list(store.as_ref(), session_id, profile_id).await?;
        let bytes = read_upload_chunks(blob_store.as_ref(), chunks).await?;
        let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        if !media::IMAGE_TYPES.contains(&mtype.as_str()) {
            return Err(cause(
                "validation",
                "media-type-not-allowed",
                Some("the uploaded media type is not allowed"),
            ));
        }
        if size > i64::try_from(media_max_file_size).unwrap_or(i64::MAX) {
            return Err(cause(
                "restriction",
                "media-max-file-size-reached",
                Some("the uploaded file is larger than media-max-file-size"),
            ));
        }
        let processed = media::process_image(mtype, &bytes)?;
        let (width, height, stored_mtype, media_id, thumbnail_id) =
            store_processed_image(&media_store, processed).await?;
        let Some(row) = store
            .insert_file_media_object_from_session(
                session_id,
                profile_id,
                file_id,
                is_local,
                name,
                media_id,
                thumbnail_id,
                width,
                height,
                &stored_mtype,
                clock(),
            )
            .await?
        else {
            return Err(cause(
                "not-found",
                "object-not-found",
                Some("upload session is no longer available"),
            ));
        };
        Ok(CommandResult::ok(media_object_response(row)))
    })
}

pub(crate) async fn upload_session_chunk_list(
    store: &dyn FileStore,
    session_id: Uuid,
    profile_id: Uuid,
) -> Result<Vec<(Uuid, i64)>, Cause> {
    ready_chunks(store.upload_session_chunks(session_id, profile_id).await?)
}

/// Validate one upload-session read and return its ordered chunks.
pub(crate) fn ready_chunks(outcome: UploadSessionChunks) -> Result<Vec<(Uuid, i64)>, Cause> {
    match outcome {
        UploadSessionChunks::Ready { chunks, .. } => Ok(chunks),
        UploadSessionChunks::NotFound => Err(cause(
            "not-found",
            "object-not-found",
            Some("upload session not found"),
        )),
        UploadSessionChunks::Consumed => Err(cause(
            "not-found",
            "object-not-found",
            Some("upload session already consumed"),
        )),
        UploadSessionChunks::MissingChunks { expected, found } => Err(cause(
            "validation",
            "missing-chunks",
            Some(&format!(
                "number of stored chunks does not match expected total: expected {expected}, found {found}"
            )),
        )),
    }
}

pub(crate) async fn read_upload_chunks(
    blob_store: &dyn FileBlobStore,
    chunks: Vec<(Uuid, i64)>,
) -> Result<Vec<u8>, Cause> {
    let mut bytes = Vec::new();
    for (object_id, _size) in chunks {
        let chunk = blob_store.read(object_id).await.map_err(|error| {
            cause(
                "internal",
                "media-read-failed",
                Some(&format!("the chunk could not be read: {error}")),
            )
        })?;
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn media_write_failed(error: String) -> Cause {
    cause(
        "internal",
        "media-storage-write-failed",
        Some(&format!("the media object could not be stored: {error}")),
    )
}

/// One chunk part of a `multipart/form-data` request.
struct ChunkUpload {
    size: i64,
    /// `:mtype` is optional in `media.v/schema:upload`.
    mtype: Option<String>,
    bytes: Vec<u8>,
}

fn parse_chunk_upload(value: Option<&Value>) -> Result<ChunkUpload, Cause> {
    let Some(upload) = value.and_then(Value::as_map) else {
        return Err(params_validation());
    };
    let Some(filename) = upload.get_kw("filename").and_then(Value::as_str) else {
        return Err(params_validation());
    };
    if filename.is_empty() {
        return Err(params_validation());
    }
    let Some(size) = upload.get_kw("size").and_then(Value::as_i64) else {
        return Err(params_validation());
    };
    if size < 0 {
        return Err(params_validation());
    }
    let Some(Value::Binary(bytes)) = upload.get_kw("path") else {
        return Err(params_validation());
    };
    Ok(ChunkUpload {
        size,
        mtype: upload
            .get_kw("mtype")
            .and_then(Value::as_str)
            .map(str::to_owned),
        bytes: bytes.clone(),
    })
}

/// `::create-upload-session`: insert one ephemeral session row.
fn create_upload_session(
    store: Arc<dyn FileStore>,
    max_chunks: i32,
    max_sessions: i32,
    quotes: Option<Arc<QuoteChecker>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let Some(Value::Integer(total_chunks)) = ctx.param("total-chunks") else {
            return Err(params_validation());
        };
        let total_chunks = *total_chunks;
        if total_chunks < 1 {
            return Err(params_validation());
        }
        let Ok(total_chunks) = i32::try_from(total_chunks) else {
            return Err(max_quote_reached(max_chunks));
        };
        if total_chunks > max_chunks {
            return Err(max_quote_reached(max_chunks));
        }
        if let Some(quotes) = quotes {
            quotes
                .check(
                    QuoteTarget::UploadSessionsPerProfile,
                    &QuoteRequest::new(profile_id),
                )
                .await?;
        } else {
            let count = store.count_upload_sessions(profile_id).await?;
            if count >= i64::from(max_sessions) {
                return Err(session_quota_reached(max_sessions, count));
            }
        }
        let session_id = Uuid::new_v4();
        store
            .create_upload_session(session_id, profile_id, total_chunks)
            .await?;
        Ok(CommandResult::ok(Value::map([(
            Value::kw("session-id"),
            Value::Uuid(session_id),
        )])))
    })
}

fn session_quota_reached(quote: i32, count: i64) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("restriction")),
        (Value::kw("code"), Value::kw("max-quote-reached")),
        (
            Value::kw("target"),
            Value::str("upload-sessions-per-profile"),
        ),
        (Value::kw("quote"), Value::Integer(i64::from(quote))),
        (Value::kw("count"), Value::Integer(count)),
    ]))
}

fn max_quote_reached(max_chunks: i32) -> Cause {
    cause(
        "restriction",
        "max-quote-reached",
        Some(&format!(
            "total-chunks exceeds the limit of {max_chunks} chunks per session"
        )),
    )
}

/// `::upload-chunk`: reserve one slot, store the chunk and link the object.
fn upload_chunk(
    store: Arc<dyn FileStore>,
    media_store: Option<Arc<dyn FileMediaStore>>,
    clock: Clock,
    max_chunk_size: usize,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let session_id = required_uuid(&ctx, "session-id")?;
        let Some(Value::Integer(index)) = ctx.param("index") else {
            return Err(params_validation());
        };
        let upload = parse_chunk_upload(ctx.param("content"))?;
        let Some(media_store) = media_store else {
            return Err(cause(
                "restriction",
                "media-storage-unsupported",
                Some("media storage is not configured"),
            ));
        };
        let index = match store
            .reserve_upload_chunk(session_id, profile_id, *index, upload.size, max_chunk_size)
            .await?
        {
            ChunkReservation::Reserved { index, .. } => index,
            ChunkReservation::SessionNotFound => {
                return Err(cause(
                    "not-found",
                    "object-not-found",
                    Some("upload session not found"),
                ));
            }
            ChunkReservation::Consumed => {
                return Err(cause(
                    "not-found",
                    "object-not-found",
                    Some("upload session already consumed"),
                ));
            }
            ChunkReservation::IndexOutOfRange { total_chunks } => {
                return Err(cause(
                    "validation",
                    "invalid-chunk-index",
                    Some(&format!(
                        "chunk index is out of range for a session with {total_chunks} chunks"
                    )),
                ));
            }
            ChunkReservation::TooLarge => {
                return Err(cause(
                    "validation",
                    "chunk-too-large",
                    Some("chunk size exceeds the maximum allowed"),
                ));
            }
            ChunkReservation::AlreadyExists => {
                return Err(cause(
                    "validation",
                    "chunk-already-exists",
                    Some("chunk already uploaded for this session and index"),
                ));
            }
        };

        let mtype = upload
            .mtype
            .clone()
            .unwrap_or_else(|| "application/octet-stream".to_owned());
        let touched_at = clock().saturating_add(CHUNK_TOUCH_AHEAD_MS);
        let object_id = match media_store
            .put_upload_chunk(upload.bytes, &mtype, touched_at)
            .await
        {
            Ok(object_id) => object_id,
            Err(error) => {
                store.delete_upload_chunk(session_id, index).await?;
                return Err(cause(
                    "internal",
                    "media-storage-write-failed",
                    Some(&format!("the chunk could not be stored: {error}")),
                ));
            }
        };
        if !store
            .link_upload_chunk(session_id, index, object_id)
            .await?
        {
            return Err(cause(
                "not-found",
                "object-not-found",
                Some("upload session no longer available"),
            ));
        }
        Ok(CommandResult::ok(Value::map([
            (Value::kw("session-id"), Value::Uuid(session_id)),
            (Value::kw("index"), Value::Integer(i64::from(index))),
        ])))
    })
}

/// `::clone-file-media-object`: copy one media row into the target file.
fn clone_file_media_object(store: Arc<dyn FileStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let source_id = required_uuid(&ctx, "id")?;
        let is_local = match ctx.param("is-local") {
            Some(Value::Bool(value)) => *value,
            _ => return Err(params_validation()),
        };
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            _ => return Err(not_found()),
        }
        let Some(source) = store.file_media_object(source_id).await? else {
            return Err(cause(
                "not-found",
                "object-not-found",
                Some("source media object not found"),
            ));
        };
        if store
            .file_permissions(profile_id, source.file_id)
            .await?
            .is_none()
        {
            return Err(not_found());
        }
        let row = store
            .clone_file_media_object(&source, file_id, is_local)
            .await?;
        Ok(CommandResult::ok(media_object_response(row)))
    })
}

fn media_object_response(row: FileMediaObjectRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("file-id"), Value::Uuid(row.file_id)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (
            Value::kw("deleted-at"),
            row.deleted_at_ms.map_or(Value::Nil, Value::Instant),
        ),
        (Value::kw("name"), Value::str(row.name)),
        (Value::kw("width"), Value::Integer(row.width)),
        (Value::kw("height"), Value::Integer(row.height)),
        (Value::kw("mtype"), Value::str(row.mtype)),
        (Value::kw("is-local"), Value::Bool(row.is_local)),
        (Value::kw("media-id"), Value::Uuid(row.media_id)),
        (
            Value::kw("thumbnail-id"),
            row.thumbnail_id.map_or(Value::Nil, Value::Uuid),
        ),
    ])
}

/// Read the `filename`, `size`, `mtype` and `path` of one multipart media
/// part. `path` carries the file bytes from the router's form-data parser.
pub(crate) fn parse_thumbnail_upload(value: Option<&Value>) -> Result<ThumbnailUpload, Cause> {
    let Some(upload) = value.and_then(Value::as_map) else {
        return Err(params_validation());
    };
    let Some(filename) = upload.get_kw("filename").and_then(Value::as_str) else {
        return Err(params_validation());
    };
    if filename.is_empty() {
        return Err(params_validation());
    }
    let Some(size) = upload.get_kw("size").and_then(Value::as_i64) else {
        return Err(params_validation());
    };
    if size < 0 {
        return Err(params_validation());
    }
    let Some(mtype) = upload.get_kw("mtype").and_then(Value::as_str) else {
        return Err(params_validation());
    };
    let Some(Value::Binary(bytes)) = upload.get_kw("path") else {
        return Err(params_validation());
    };
    Ok(ThumbnailUpload {
        size,
        mtype: mtype.to_owned(),
        bytes: bytes.clone(),
    })
}

/// `media.v/validate-media-type!` plus `validate-media-size!`.
fn validate_thumbnail_upload(
    value: Option<&Value>,
    media_max_file_size: usize,
) -> Result<ThumbnailUpload, Cause> {
    let upload = parse_thumbnail_upload(value)?;
    validate_media_type(&upload)?;
    validate_media_size(&upload, media_max_file_size)?;
    Ok(upload)
}

/// `media.v/validate-media-type!`.
fn validate_media_type(upload: &ThumbnailUpload) -> Result<(), Cause> {
    if !media::IMAGE_TYPES.contains(&upload.mtype.as_str()) {
        return Err(cause(
            "validation",
            "media-type-not-allowed",
            Some("the uploaded media type is not allowed"),
        ));
    }
    Ok(())
}

/// `media.v/validate-media-size!`.
pub(crate) fn validate_media_size(
    upload: &ThumbnailUpload,
    media_max_file_size: usize,
) -> Result<(), Cause> {
    let max_size = i64::try_from(media_max_file_size).unwrap_or(i64::MAX);
    if upload.size > max_size {
        return Err(cause(
            "restriction",
            "media-max-file-size-reached",
            Some("the uploaded file is larger than media-max-file-size"),
        ));
    }
    Ok(())
}

/// `::delete-file-object-thumbnail`: edition only, soft-delete one row.
fn delete_file_object_thumbnail(store: Arc<dyn FileStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let Some(object_id) = ctx.param("object-id").and_then(Value::as_str) else {
            return Err(params_validation());
        };
        if object_id.chars().count() > 250 {
            return Err(params_validation());
        }
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            _ => return Err(not_found()),
        }
        store.delete_object_thumbnail(file_id, object_id).await?;
        Ok(CommandResult::ok(Value::Nil))
    })
}

/// `::delete-file-object-thumbnails`: edition on every file named by the
/// object ids, then one bulk soft delete.
fn delete_file_object_thumbnails(store: Arc<dyn FileStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let Some(items) = ctx.param("object-ids").and_then(Value::items) else {
            return Err(params_validation());
        };
        if items.len() > 200 {
            return Err(params_validation());
        }
        let mut object_ids = Vec::with_capacity(items.len());
        for item in items {
            let Some(object_id) = item.as_str() else {
                return Err(params_validation());
            };
            if object_id.chars().count() > 250 {
                return Err(params_validation());
            }
            object_ids.push(object_id.to_owned());
        }
        if object_ids.is_empty() {
            return Ok(CommandResult::ok(Value::Nil));
        }
        let mut file_ids: Vec<Uuid> = object_ids
            .iter()
            .filter_map(|object_id| thumbnail_file_id(object_id))
            .collect();
        file_ids.sort_unstable();
        file_ids.dedup();
        for file_id in file_ids {
            match store.file_permissions(profile_id, file_id).await? {
                Some(flags) if flags.edits() => {}
                _ => return Err(not_found()),
            }
        }
        store.delete_object_thumbnails(&object_ids).await?;
        Ok(CommandResult::ok(Value::Nil))
    })
}

/// `thc/get-file-id`: the first `/` segment, when it is a uuid.
fn thumbnail_file_id(object_id: &str) -> Option<Uuid> {
    object_id
        .split('/')
        .next()
        .and_then(|head| head.parse().ok())
}

fn thumbnail_response(file_id: Uuid, revn: i64, page: Value) -> Value {
    Value::map([
        (Value::kw("file-id"), Value::Uuid(file_id)),
        (Value::kw("revn"), Value::Integer(revn)),
        (Value::kw("page"), page),
    ])
}

fn thumbnail_object_id(file_id: Uuid, page_id: Uuid, frame_id: Uuid) -> String {
    format!("{file_id}/{page_id}/{frame_id}/frame")
}

fn is_frame_shape(shape: &Value) -> bool {
    match shape.get_kw("type") {
        Some(Value::Keyword(name) | Value::Str(name)) => name == "frame",
        _ => false,
    }
}

/// Clojure truthiness: only `nil` and `false` are falsey.
fn truthy(value: Option<&Value>) -> bool {
    !matches!(value, None | Some(Value::Nil | Value::Bool(false)))
}

/// First frame, in `pages-index` insertion order, marked for the thumbnail.
fn find_thumbnail_frame(pages: &Map) -> Option<(Uuid, Uuid)> {
    for (key, page) in pages.iter() {
        let Some(page) = page.as_map() else {
            continue;
        };
        let Some(page_id) = page
            .get_kw("id")
            .and_then(Value::as_uuid)
            .or_else(|| key.as_uuid())
        else {
            continue;
        };
        let Some(objects) = page.get_kw("objects").and_then(Value::as_map) else {
            continue;
        };
        for (key, shape) in objects.iter() {
            if !is_frame_shape(shape) {
                continue;
            }
            let marked = truthy(shape.get_kw("use-for-thumbnail"))
                || truthy(shape.get_kw("use-for-thumbnail?"));
            if !marked {
                continue;
            }
            if let Some(frame_id) = shape
                .get_kw("id")
                .and_then(Value::as_uuid)
                .or_else(|| key.as_uuid())
            {
                return Some((page_id, frame_id));
            }
        }
    }
    None
}

fn page_frames(objects: Option<&Value>) -> Vec<Uuid> {
    objects
        .and_then(Value::as_map)
        .map(|map| {
            map.iter()
                .filter(|(_, shape)| is_frame_shape(shape))
                .filter_map(|(key, shape)| {
                    shape
                        .get_kw("id")
                        .and_then(Value::as_uuid)
                        .or_else(|| key.as_uuid())
                })
                .collect()
        })
        .unwrap_or_default()
}

fn rewrite_objects(objects: Value, f: impl FnOnce(Map) -> Map) -> Value {
    match objects {
        Value::Map(map) => Value::Map(f(map)),
        Value::OrderedMap(map) => Value::OrderedMap(f(map)),
        Value::ObjectsMap(map) => Value::ObjectsMap(f(map)),
        other => other,
    }
}

fn shape_insert(shape: &mut Value, key: Value, value: Value) {
    match shape {
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            map.insert(key, value);
        }
        _ => {}
    }
}

fn shape_remove(shape: &mut Value, key: &Value) {
    match shape {
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            map.remove(key);
        }
        _ => {}
    }
}

fn thumbnail_page(
    page: Value,
    file_id: Uuid,
    page_id: Uuid,
    frame_id: Option<Uuid>,
    strip: bool,
    thumbnails: &BTreeMap<String, Uuid>,
) -> Value {
    let rewrite = |map| thumbnail_page_map(map, file_id, page_id, frame_id, strip, thumbnails);
    match page {
        Value::Map(map) => Value::Map(rewrite(map)),
        Value::OrderedMap(map) => Value::OrderedMap(rewrite(map)),
        Value::ObjectsMap(map) => Value::ObjectsMap(rewrite(map)),
        other => other,
    }
}

fn thumbnail_page_map(
    mut page: Map,
    file_id: Uuid,
    page_id: Uuid,
    frame_id: Option<Uuid>,
    strip: bool,
    thumbnails: &BTreeMap<String, Uuid>,
) -> Map {
    if let Some(frame_id) = frame_id {
        page.insert(Value::kw("thumbnail-frame-id"), Value::Uuid(frame_id));
        let objects = page.get_kw("objects").cloned().map_or_else(
            || Value::map([]),
            |objects| rewrite_objects(objects, |map| children_with_self(&map, frame_id)),
        );
        page.insert(Value::kw("objects"), objects);
    }
    if strip {
        if let Some(objects) = page.get_kw("objects").cloned() {
            let objects = rewrite_objects(objects, |map| {
                assoc_thumbnails_map(map, file_id, page_id, thumbnails)
            });
            page.insert(Value::kw("objects"), objects);
        }
    }
    page
}

fn children_with_self(objects: &Map, id: Uuid) -> Map {
    let mut kept = Map::new();
    let mut seen = BTreeSet::new();
    collect_shape_tree(objects, id, &mut kept, &mut seen);
    kept
}

fn collect_shape_tree(objects: &Map, id: Uuid, kept: &mut Map, seen: &mut BTreeSet<Uuid>) {
    if !seen.insert(id) {
        return;
    }
    let key = Value::Uuid(id);
    let Some(shape) = objects.get(&key) else {
        return;
    };
    let children = child_ids(objects, id);
    kept.push(key, shape.clone());
    for child in children {
        collect_shape_tree(objects, child, kept, seen);
    }
}

fn child_ids(objects: &Map, id: Uuid) -> Vec<Uuid> {
    objects
        .get(&Value::Uuid(id))
        .and_then(|shape| shape.get_kw("shapes"))
        .and_then(Value::items)
        .map(|items| items.into_iter().filter_map(Value::as_uuid).collect())
        .unwrap_or_default()
}

fn descendant_ids(objects: &Map, id: Uuid) -> Vec<Uuid> {
    let mut seen = BTreeSet::new();
    let mut pending = child_ids(objects, id);
    let mut out = Vec::new();
    while let Some(current) = pending.pop() {
        if !seen.insert(current) {
            continue;
        }
        out.push(current);
        pending.extend(child_ids(objects, current));
    }
    out
}

fn assoc_thumbnails_map(
    mut objects: Map,
    file_id: Uuid,
    page_id: Uuid,
    thumbnails: &BTreeMap<String, Uuid>,
) -> Map {
    let frames: Vec<(Value, Uuid)> = objects
        .iter()
        .filter(|(_, shape)| is_frame_shape(shape))
        .filter_map(|(key, shape)| {
            shape
                .get_kw("id")
                .and_then(Value::as_uuid)
                .or_else(|| key.as_uuid())
                .map(|id| (key.clone(), id))
        })
        .collect();
    for (key, frame_id) in frames {
        let Some(mut frame) = objects.get(&key).cloned() else {
            continue;
        };
        let children = descendant_ids(&objects, frame_id);
        let object_id = thumbnail_object_id(file_id, page_id, frame_id);
        // Clojure only drops `:thumbnail` on a miss; a stored thumbnail
        // leaves the legacy prop in place.
        if let Some(media_id) = thumbnails.get(&object_id) {
            shape_insert(
                &mut frame,
                Value::kw("thumbnail-id"),
                Value::Uuid(*media_id),
            );
            shape_insert(&mut frame, Value::kw("shapes"), Value::vector([]));
        } else {
            shape_remove(&mut frame, &Value::kw("thumbnail"));
        }
        if truthy(frame.get_kw("show-content")) {
            if let Some(bounds) = shapes_bounds(&objects, &frame, &children) {
                shape_insert(&mut frame, Value::kw("children-bounds"), bounds);
            }
        }
        objects.insert(key, frame);
    }
    objects
}

/// `gsh/shapes->rect` over the frame and its descendants.
fn shapes_bounds(objects: &Map, frame: &Value, children: &[Uuid]) -> Option<Value> {
    let shapes = std::iter::once(frame).chain(
        children
            .iter()
            .filter_map(|id| objects.get(&Value::Uuid(*id))),
    );
    let mut rect: Option<(f64, f64, f64, f64)> = None;
    for shape in shapes {
        let Some(points) = shape.get_kw("points").and_then(Value::items) else {
            continue;
        };
        for point in points {
            let (Some(x), Some(y)) = (
                point.get_kw("x").and_then(Value::as_f64),
                point.get_kw("y").and_then(Value::as_f64),
            ) else {
                continue;
            };
            rect = Some(match rect {
                None => (x, y, x, y),
                Some((left, top, right, bottom)) => {
                    (left.min(x), top.min(y), right.max(x), bottom.max(y))
                }
            });
        }
    }
    let (left, top, right, bottom) = rect?;
    let width = (right - left).max(0.01);
    let height = (bottom - top).max(0.01);
    Some(Value::map([
        (Value::kw("x"), Value::Double(left)),
        (Value::kw("y"), Value::Double(top)),
        (Value::kw("width"), Value::Double(width)),
        (Value::kw("height"), Value::Double(height)),
        (Value::kw("x1"), Value::Double(left)),
        (Value::kw("y1"), Value::Double(top)),
        (Value::kw("x2"), Value::Double(left + width)),
        (Value::kw("y2"), Value::Double(top + height)),
    ]))
}

/// `[:or ::sm/uuid [::sm/set ::sm/uuid]]`; the thin schema has no union.
fn object_ids_param(ctx: &CommandContext) -> Result<Option<Vec<Uuid>>, Cause> {
    let Some(value) = ctx.param("object-id") else {
        return Ok(None);
    };
    match value {
        Value::Nil => Ok(None),
        Value::Uuid(id) => Ok(Some(vec![*id])),
        Value::Set(items) | Value::OrderedSet(items) => {
            let ids: Option<Vec<Uuid>> = items.iter().map(Value::as_uuid).collect();
            ids.map(Some).ok_or_else(params_validation)
        }
        _ => Err(params_validation()),
    }
}

/// Remove the `:thumbnail` prop of every shape, keeping the objects container
/// variant.
fn prune_thumbnails(page: Value) -> Value {
    let Value::Map(mut page) = page else {
        return page;
    };
    let Some(objects) = page.get_kw("objects").cloned() else {
        return Value::Map(page);
    };
    page.insert(Value::kw("objects"), strip_thumbnails(objects));
    Value::Map(page)
}

fn strip_thumbnails(objects: Value) -> Value {
    fn strip(map: Map) -> Map {
        map.into_entries()
            .into_iter()
            .map(|(key, value)| {
                let value = match value {
                    Value::Map(mut shape) => {
                        shape.remove(&Value::kw("thumbnail"));
                        Value::Map(shape)
                    }
                    Value::OrderedMap(mut shape) => {
                        shape.remove(&Value::kw("thumbnail"));
                        Value::OrderedMap(shape)
                    }
                    other => other,
                };
                (key, value)
            })
            .collect()
    }
    match objects {
        Value::Map(map) => Value::Map(strip(map)),
        Value::OrderedMap(map) => Value::OrderedMap(strip(map)),
        Value::ObjectsMap(map) => Value::ObjectsMap(strip(map)),
        other => other,
    }
}

/// Keep only the requested objects and their `:shapes` descendants.
fn prune_objects(page: Value, ids: &[Uuid]) -> Value {
    let Value::Map(mut page) = page else {
        return page;
    };
    let Some(objects) = page.get_kw("objects").and_then(Value::as_map).cloned() else {
        page.insert(Value::kw("objects"), Value::map([]));
        return Value::Map(page);
    };
    let mut kept = Map::new();
    for id in ids {
        collect_object_tree(&objects, *id, &mut kept);
    }
    page.insert(Value::kw("objects"), Value::Map(kept));
    Value::Map(page)
}

fn collect_object_tree(objects: &Map, id: Uuid, kept: &mut Map) {
    let key = Value::Uuid(id);
    if kept.get(&key).is_some() {
        return;
    }
    let Some(shape) = objects.get(&key) else {
        return;
    };
    if let Some(children) = shape.get_kw("shapes").and_then(Value::items) {
        for child in children {
            if let Some(child_id) = child.as_uuid() {
                collect_object_tree(objects, child_id, kept);
            }
        }
    }
    kept.push(key, shape.clone());
}

pub(crate) fn corrupt_file_data() -> Cause {
    cause(
        "internal",
        "file-data-corrupt",
        Some("file data does not decode to a map"),
    )
}

/// `get-file-permissions` folds owner and admin into edition, mirrors the
/// boolean flags and always reports read access for a member.
pub(crate) fn permission_map(flags: RoleFlags) -> Value {
    Value::map([
        (Value::kw("type"), Value::kw("membership")),
        (Value::kw("is-owner"), Value::Bool(flags.is_owner)),
        (
            Value::kw("is-admin"),
            Value::Bool(flags.is_owner || flags.is_admin),
        ),
        (
            Value::kw("can-edit"),
            Value::Bool(flags.is_owner || flags.is_admin || flags.can_edit),
        ),
        (Value::kw("can-read"), Value::Bool(true)),
        (Value::kw("is-logged"), Value::Bool(true)),
    ])
}

/// Decode one `app.util.blob` payload for the supported backends.
///
/// # Errors
///
/// A `restriction`/`internal` cause when the storage-backed blob cannot be
/// resolved, or a decode error for a malformed blob.
pub async fn decode_file_blob(
    backend: FileDataBackend,
    data: Option<&[u8]>,
    storage_ref_id: Option<&str>,
    blob_store: Option<&dyn FileBlobStore>,
) -> Result<Value, Cause> {
    match backend {
        FileDataBackend::LegacyDb | FileDataBackend::Db => decode_blob_bytes(data),
        FileDataBackend::Storage => {
            let Some(blob_store) = blob_store else {
                return Err(cause(
                    "restriction",
                    "file-data-storage-unsupported",
                    Some("storage-backed file data is not configured"),
                ));
            };
            let Some(raw_ref) = storage_ref_id else {
                return Err(cause(
                    "internal",
                    "file-data-storage-ref-missing",
                    Some("storage-backed file data has no object reference"),
                ));
            };
            let object_id = Uuid::parse_str(raw_ref).map_err(|_| {
                cause(
                    "internal",
                    "file-data-storage-ref-missing",
                    Some("storage-backed file data has an invalid object reference"),
                )
            })?;
            let bytes = blob_store.read(object_id).await.map_err(|_| {
                cause(
                    "internal",
                    "file-data-storage-read-failed",
                    Some("storage-backed file data could not be read"),
                )
            })?;
            decode_blob_bytes(Some(&bytes))
        }
    }
}

/// `PointerLoader` over a [`FileStore`] plus the optional blob store.
struct FilePointers<'a> {
    store: &'a dyn FileStore,
    blob_store: Option<&'a dyn FileBlobStore>,
    file_id: Uuid,
}

#[async_trait]
impl PointerLoader for FilePointers<'_> {
    async fn load_pointer(&self, fragment_id: Uuid) -> Result<Value, Cause> {
        let Some(fragment) = self.store.file_fragment(self.file_id, fragment_id).await? else {
            return Err(realize::fragment_not_found());
        };
        decode_file_blob(
            fragment.backend,
            fragment.data.as_deref(),
            fragment.storage_ref_id.as_deref(),
            self.blob_store,
        )
        .await
    }
}

fn decode_blob_bytes(data: Option<&[u8]>) -> Result<Value, Cause> {
    let Some(bytes) = data else {
        return Err(cause(
            "internal",
            "file-data-missing",
            Some("file data is missing"),
        ));
    };
    fdata::decode(bytes, &fdata::Limits::default()).map_err(|_| {
        cause(
            "internal",
            "file-data-corrupt",
            Some("file data could not be decoded"),
        )
    })
}

fn get_team_deleted_files(
    store: Arc<dyn FileStore>,
    projects: Arc<dyn ProjectStore>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        if projects
            .team_permissions(profile_id, team_id)
            .await?
            .is_none()
        {
            return Err(not_found());
        }
        let rows = store.team_deleted_files(team_id, clock()).await?;
        Ok(CommandResult::ok(Value::vector(
            rows.iter().map(deleted_file_map),
        )))
    })
}

fn permanently_delete_team_files(
    store: Arc<dyn FileStore>,
    projects: Arc<dyn ProjectStore>,
    clock: Clock,
    queue: String,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let ids = uuid_set(&ctx, "ids")?;
        match projects.team_permissions(profile_id, team_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let request_at_ms = clock();
        let deleted = store
            .permanently_delete_team_files(team_id, &ids, request_at_ms, &queue)
            .await?;
        Ok(trash_stream(&deleted, deleted.len()))
    })
}

fn restore_deleted_team_files(
    store: Arc<dyn FileStore>,
    projects: Arc<dyn ProjectStore>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let ids = uuid_set(&ctx, "ids")?;
        match projects.team_permissions(profile_id, team_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let restored = store.restore_deleted_team_files(team_id, &ids).await?;
        Ok(trash_stream(&restored, ids.len()))
    })
}

fn required_uuid(ctx: &CommandContext, name: &str) -> Result<Uuid, Cause> {
    ctx.param(name)
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)
}

/// `[:set {:min 1} ::sm/uuid]`. The thin schema validator does not carry the
/// size bound, so the handler checks it after coercion.
fn uuid_set(ctx: &CommandContext, name: &str) -> Result<Vec<Uuid>, Cause> {
    let Some(value) = ctx.param(name) else {
        return Err(params_validation());
    };
    let items: Vec<&Value> = match value {
        Value::Set(items) => items.iter().collect(),
        Value::List(items) | Value::Array(items) => items.iter().collect(),
        _ => return Err(params_validation()),
    };
    if items.is_empty() {
        return Err(params_validation());
    }
    let mut ids = Vec::with_capacity(items.len());
    for item in items {
        ids.push(item.as_uuid().ok_or_else(params_validation)?);
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

fn trash_params() -> ParamSchema {
    ParamSchema::new([
        ParamSpec::required("team-id", ParamKind::Uuid),
        ParamSpec::required("ids", ParamKind::Set(Box::new(ParamKind::Uuid))),
    ])
}

/// `[:string {:min 1 :max 250}]`. `rename-file` does not trim; the dashboard
/// sends an already trimmed value.
fn file_name(ctx: &CommandContext) -> Result<String, Cause> {
    let Some(raw) = ctx.param("name").and_then(Value::as_str) else {
        return Err(params_validation());
    };
    let length = raw.encode_utf16().count();
    if !(1..=FILE_NAME_MAX).contains(&length) {
        return Err(params_validation());
    }
    Ok(raw.to_owned())
}

/// `[:string {:max 250}]` of `schema:duplicate-file`; the field is optional.
fn optional_file_name(ctx: &CommandContext) -> Result<Option<String>, Cause> {
    match ctx.param("name") {
        None | Some(Value::Nil) => Ok(None),
        Some(value) => {
            let Some(raw) = value.as_str() else {
                return Err(params_validation());
            };
            if raw.encode_utf16().count() > FILE_NAME_MAX {
                return Err(params_validation());
            }
            Ok(Some(raw.to_owned()))
        }
    }
}

/// `bfc/process-file` for a duplicate: point the data at the new file id,
/// drop `recent-colors`, and relink every file/media reference through
/// `index`. Ids outside the index keep their value, matching
/// `bfc/lookup-index`.
fn copy_file_data(data: Value, file_id: Uuid, index: &BTreeMap<Uuid, Uuid>) -> Value {
    let mut data = relink_refs(data, index);
    if let Value::Map(map) = &mut data {
        map.insert(Value::kw("id"), Value::Uuid(file_id));
        map.remove(&Value::kw("recent-colors"));
        if let Some(media) = map.get_kw("media").and_then(Value::as_map) {
            map.insert(Value::kw("media"), relink_media(media, index));
        }
        if let Some(colors) = map.get_kw("colors").and_then(Value::as_map) {
            map.insert(Value::kw("colors"), relink_colors(colors, index));
        }
    }
    data
}

/// `pmap/wrap` + `encode-file` + `persist-pointers!` for a duplicated file.
/// Every `pages-index` value and the `components` value becomes a pointer
/// stub in the main blob; its body is encoded as a `fragment` blob.
fn shard_pointer_map(data: Value, now_ms: i64) -> Result<(Value, Vec<FileFragment>), Cause> {
    let mut fragments = Vec::new();
    let Value::Map(mut map) = data else {
        return Ok((data, fragments));
    };
    if let Some(pages) = map.get_kw("pages-index").and_then(Value::as_map).cloned() {
        let mut wrapped = Map::new();
        for (key, page) in pages.iter() {
            let (id, fragment) = encode_fragment(page)?;
            fragments.push(fragment);
            wrapped.insert(key.clone(), pointer_stub(id, now_ms));
        }
        map.insert(Value::kw("pages-index"), Value::Map(wrapped));
    }
    if let Some(components) = map.get_kw("components").cloned() {
        if !matches!(&components, Value::Pointer { .. }) {
            let (id, fragment) = encode_fragment(&components)?;
            fragments.push(fragment);
            map.insert(Value::kw("components"), pointer_stub(id, now_ms));
        }
    }
    Ok((Value::Map(map), fragments))
}

fn encode_fragment(value: &Value) -> Result<(Uuid, FileFragment), Cause> {
    let id = Uuid::new_v4();
    let data = fdata::encode(value, &fdata::Limits::default()).map_err(|_| {
        cause(
            "internal",
            "file-data-encode-failed",
            Some("the duplicated fragment could not be encoded"),
        )
    })?;
    Ok((id, FileFragment { id, data }))
}

fn pointer_stub(id: Uuid, now_ms: i64) -> Value {
    Value::Pointer {
        id: Box::new(Value::Uuid(id)),
        meta: Some(Box::new(Value::map([(
            Value::kw("created-at"),
            Value::Instant(now_ms),
        )]))),
    }
}

fn deleted_file_map(row: &DeletedFileRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("revn"), Value::Integer(row.revn)),
        (Value::kw("vern"), Value::Integer(i64::from(row.vern))),
        (Value::kw("project-id"), Value::Uuid(row.project_id)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
        (Value::kw("name"), Value::str(row.name.clone())),
        (
            Value::kw("will-be-deleted-at"),
            row.will_be_deleted_at_ms.map_or(Value::Nil, Value::Instant),
        ),
        (
            Value::kw("thumbnail-id"),
            row.thumbnail_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("row-num"), Value::Integer(row.row_num)),
        (Value::kw("team-id"), Value::Uuid(row.team_id)),
    ])
}

/// The `progress` frames followed by the `end` frame used by both bulk trash
/// commands. Progress counts the rows the store handled, not holes in the
/// request.
fn trash_stream(file_ids: &[Uuid], total: usize) -> CommandResult {
    let mut events = Vec::with_capacity(file_ids.len() + 1);
    for (index, file_id) in file_ids.iter().enumerate() {
        events.push(SseEvent::new(
            "progress",
            Value::map([
                (Value::kw("file-id"), Value::Uuid(*file_id)),
                (
                    Value::kw("index"),
                    Value::Integer(i64::try_from(index + 1).unwrap_or(i64::MAX)),
                ),
                (
                    Value::kw("total"),
                    Value::Integer(i64::try_from(total).unwrap_or(i64::MAX)),
                ),
            ]),
        ));
    }
    events.push(SseEvent::new(
        "end",
        Value::Set(file_ids.iter().copied().map(Value::Uuid).collect()),
    ));
    CommandResult::sse(events)
}

/// `validation/cant-move-to-same-project`.
#[must_use]
pub fn cant_move_to_same_project() -> Cause {
    cause(
        "validation",
        "cant-move-to-same-project",
        Some("Unable to move a file to the same project"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingBlobs;

    #[async_trait::async_trait]
    impl FileBlobStore for FailingBlobs {
        async fn read(&self, _id: Uuid) -> Result<Vec<u8>, String> {
            Err("unavailable".to_owned())
        }
    }

    #[test]
    fn backend_names_map_to_the_closed_set() {
        assert_eq!(
            FileDataBackend::parse("legacy-db").expect("legacy"),
            FileDataBackend::LegacyDb
        );
        assert_eq!(
            FileDataBackend::parse("db").expect("db"),
            FileDataBackend::Db
        );
        assert_eq!(
            FileDataBackend::parse("storage").expect("storage"),
            FileDataBackend::Storage
        );
        assert!(FileDataBackend::parse("tape").is_err());
    }

    #[test]
    fn file_etags_are_stable_and_track_version_permissions_and_time() {
        let profile = Uuid::from_u128(1);
        let row = FileEtagRow {
            modified_at_ms: 100,
            revn: 3,
            vern: 2,
        };
        let flags = RoleFlags {
            is_owner: true,
            ..RoleFlags::default()
        };
        let etag = file_etag(profile, &row, flags);
        assert!(etag.starts_with("W/\""));
        assert!(etag.ends_with('"'));
        assert_eq!(etag, file_etag(profile, &row, flags));
        assert_ne!(
            etag,
            file_etag(
                profile,
                &FileEtagRow {
                    revn: row.revn + 1,
                    ..row
                },
                flags
            )
        );
        assert_ne!(
            etag,
            file_etag(
                profile,
                &FileEtagRow {
                    modified_at_ms: row.modified_at_ms + 1,
                    ..row
                },
                flags
            )
        );
        assert_ne!(etag, file_etag(profile, &row, RoleFlags::default()));
    }

    #[test]
    fn file_etag_marker_follows_the_registered_migrations() {
        let expected = {
            let source = super::super::file_create::AVAILABLE_MIGRATIONS.join(",");
            let digest = Blake2b::<U32>::digest(source.as_bytes());
            URL_SAFE_NO_PAD.encode(digest)
        };
        assert_eq!(etag_migrations(), expected);
        assert_eq!(etag_migrations(), etag_migrations());
        assert_ne!(etag_migrations(), "backend-rust-file-migrations-v1");
        assert_eq!(super::super::file_create::AVAILABLE_MIGRATIONS.len(), 86);
    }

    #[tokio::test]
    async fn storage_backend_without_a_reader_is_restricted() {
        let error = decode_file_blob(FileDataBackend::Storage, None, None, None)
            .await
            .expect_err("unsupported");
        assert_eq!(
            error.data().and_then(|data| data.get_kw("code")),
            Some(&Value::kw("file-data-storage-unsupported"))
        );
    }

    #[tokio::test]
    async fn storage_backend_checks_the_object_reference_and_read_errors() {
        let missing = decode_file_blob(FileDataBackend::Storage, None, None, Some(&FailingBlobs))
            .await
            .expect_err("missing reference");
        assert_eq!(
            missing.data().and_then(|data| data.get_kw("code")),
            Some(&Value::kw("file-data-storage-ref-missing"))
        );

        let invalid = decode_file_blob(
            FileDataBackend::Storage,
            None,
            Some("not-a-uuid"),
            Some(&FailingBlobs),
        )
        .await
        .expect_err("invalid reference");
        assert_eq!(
            invalid.data().and_then(|data| data.get_kw("code")),
            Some(&Value::kw("file-data-storage-ref-missing"))
        );

        let failed = decode_file_blob(
            FileDataBackend::Storage,
            None,
            Some("00000000-0000-0000-0000-000000000001"),
            Some(&FailingBlobs),
        )
        .await
        .expect_err("read failure");
        assert_eq!(
            failed.data().and_then(|data| data.get_kw("code")),
            Some(&Value::kw("file-data-storage-read-failed"))
        );
    }

    #[tokio::test]
    async fn missing_and_corrupt_blobs_are_internal_errors() {
        let missing = decode_file_blob(FileDataBackend::Db, None, None, None)
            .await
            .expect_err("missing");
        assert_eq!(
            missing.data().and_then(|data| data.get_kw("code")),
            Some(&Value::kw("file-data-missing"))
        );
        let corrupt = decode_file_blob(FileDataBackend::LegacyDb, Some(b"nope"), None, None)
            .await
            .expect_err("corrupt");
        assert_eq!(
            corrupt.data().and_then(|data| data.get_kw("code")),
            Some(&Value::kw("file-data-corrupt"))
        );
    }
}
