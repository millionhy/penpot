//! File metadata writes and the public file probe through the real router
//! (M22).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use httpclient::{BinaryTransport, FetchRequest, FetchResponse, TransportError};
use rpc::commands::audit::{AuditRow, AuditStore};
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::commands::dashboard::ProjectRow;
use rpc::commands::file_create::{
    CreateFileCommands, FileCreateStore, NewFile, AVAILABLE_MIGRATIONS, FILE_VERSION,
};
use rpc::commands::files::{
    ChunkReservation, DeletedFileAudit, DeletedFileRow, FileBlobStore, FileBundleRow, FileCommands,
    FileCopy, FileDataBackend, FileEtagRow, FileFragmentRow, FileInfoRow, FileLibraryCounts,
    FileLibraryRelation, FileMediaObjectRow, FileMediaStore, FileProjectRow, FileSharedRow,
    FileStore, LibraryRow, ObjectThumbnailRow, RenamedFile, SetFileSharedOutcome,
    UploadSessionChunks, FILE_NAME_MAX,
};
use rpc::commands::libraries::{
    file_summary_cache_key, LibraryCommands, LibraryReferenceRow, LibraryStore, SummaryCache,
    TeamSharedFileRow, SUMMARY_CACHE_TTL_SECS,
};
use rpc::commands::projects::{
    AllProjectRow, ProjectCommands, ProjectCopy, ProjectDetail, ProjectFileRow, ProjectStore,
    RoleFlags,
};
use rpc::commands::snapshots::{
    NewSnapshot, RestoreSnapshot, SnapshotBundleRow, SnapshotCommands, SnapshotCounts, SnapshotRef,
    SnapshotRow, SnapshotStore,
};
use rpc::commands::update_file::UpdateFileCommands;
use rpc::errors::Cause;
use rpc::file_update::{FileUpdateInput, FileUpdateResult, FileUpdateStore, ValidationMode};
use rpc::logical_deletion::TeamSubscription;
use rpc::notify::{NoopNotifier, Notifier};
use rpc::quotes::{QuoteChecker, QuoteRequest, QuoteStore, QuoteTarget};
use rpc::webhook_events::WebhookEvents;
use rpc::{
    build_router, AppState, AuthOptions, ClimitLimit, Registry, SessionRecord, SessionStore,
    TokenResolver,
};
use tower::ServiceExt;
use transit::{Map, Value};
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "file-test-secret";
const EMAIL: &str = "user@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const TENANT: &str = "acme";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const TEAM: Uuid = Uuid::from_u128(3);
const OTHER_TEAM: Uuid = Uuid::from_u128(4);
const SOURCE_PROJECT: Uuid = Uuid::from_u128(5);
const DEST_PROJECT: Uuid = Uuid::from_u128(6);
const FILE_A: Uuid = Uuid::from_u128(7);
const FILE_B: Uuid = Uuid::from_u128(8);
const CLONE_MEDIA_ID: Uuid = Uuid::from_u128(990);
const UPLOAD_MEDIA_ID: Uuid = Uuid::from_u128(991);
const UPLOAD_THUMBNAIL_ID: Uuid = Uuid::from_u128(992);
const UPLOADED_MEDIA_ROW: Uuid = Uuid::from_u128(993);

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

struct Profiles;

#[async_trait::async_trait]
impl ProfileStore for Profiles {
    async fn find_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause> {
        Ok((email == EMAIL).then(profile))
    }

    async fn read(&self, id: Uuid) -> Result<Option<AuthProfile>, Cause> {
        Ok((id == PROFILE).then(profile))
    }
}

struct NewSessions;

#[async_trait::async_trait]
impl SessionCreator for NewSessions {
    async fn create_session(
        &self,
        _profile_id: Uuid,
        _user_agent: Option<&str>,
    ) -> Result<CreatedSession, Cause> {
        Ok(CreatedSession {
            id: SESSION,
            created_at_ms: NOW,
            modified_at_ms: NOW,
        })
    }
}

struct SessionRows;

#[async_trait::async_trait]
impl SessionStore for SessionRows {
    async fn read_session(&self, id: Uuid) -> Result<Option<SessionRecord>, Cause> {
        Ok((id == SESSION).then_some(SessionRecord {
            id: SESSION,
            profile_id: PROFILE,
            modified_at_ms: NOW,
        }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Rename {
        file_id: Uuid,
        name: String,
        now_ms: i64,
    },
    Delete {
        file_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: String,
    },
    Move {
        file_ids: Vec<Uuid>,
        project_id: Uuid,
        source_projects: Vec<Uuid>,
        now_ms: i64,
    },
    DuplicateFile {
        id: Uuid,
        source_id: Uuid,
        name: String,
        media: usize,
        version: Option<i32>,
        migrations: Vec<String>,
        metadata: String,
        data: Vec<u8>,
        fragments: Vec<(Uuid, Vec<u8>)>,
    },
    DeletedFiles {
        team_id: Uuid,
        now_ms: i64,
    },
    PermanentlyDelete {
        team_id: Uuid,
        ids: Vec<Uuid>,
        request_at_ms: i64,
        queue: String,
    },
    Restore {
        team_id: Uuid,
        ids: Vec<Uuid>,
    },
    PersistReadMigration {
        file_id: Uuid,
        version: i32,
        migrations: Vec<String>,
        features: Vec<String>,
    },
    Link {
        file_id: Uuid,
        library_id: Uuid,
        now_ms: i64,
    },
    Unlink {
        file_id: Uuid,
        library_id: Uuid,
    },
    CreateUploadSession {
        id: Uuid,
        profile_id: Uuid,
        total_chunks: i32,
    },
    ReserveUploadChunk {
        session_id: Uuid,
        profile_id: Uuid,
        index: i64,
        size: i64,
    },
    LinkUploadChunk {
        session_id: Uuid,
        index: i32,
        object_id: Uuid,
    },
    DeleteUploadChunk {
        session_id: Uuid,
        index: i32,
    },
    UploadSessionChunks {
        session_id: Uuid,
        profile_id: Uuid,
    },
    InsertFileMediaObjectFromSession {
        session_id: Uuid,
        profile_id: Uuid,
        file_id: Uuid,
        is_local: bool,
        name: String,
        media_id: Uuid,
        thumbnail_id: Option<Uuid>,
        width: i64,
        height: i64,
        mtype: String,
    },
    Sync {
        file_id: Uuid,
        library_id: Uuid,
        now_ms: i64,
    },
    SetShared {
        file_id: Uuid,
        is_shared: bool,
        now_ms: i64,
    },
    IgnoreSync {
        file_id: Uuid,
        until_ms: i64,
        now_ms: i64,
    },
    SnapshotUpdate {
        id: Uuid,
        file_id: Uuid,
        label: String,
        now_ms: i64,
    },
    SnapshotDelete {
        id: Uuid,
        file_id: Uuid,
        deleted_at_ms: i64,
        queue: String,
    },
    SnapshotLock {
        id: Uuid,
        profile_id: Uuid,
    },
    SnapshotUnlock {
        id: Uuid,
    },
    SnapshotCreate {
        id: Uuid,
        file_id: Uuid,
        revn: i64,
        version: Option<i32>,
        label: String,
        features: Vec<String>,
        profile_id: Option<Uuid>,
        created_at_ms: i64,
        data_len: usize,
        created_by: String,
        deleted_at_ms: Option<i64>,
    },
    SnapshotRestore {
        file_id: Uuid,
        snapshot_id: Uuid,
        expected_revn: i64,
        vern: i32,
        version: Option<i32>,
        features: Vec<String>,
        modified_at_ms: i64,
        data_len: usize,
    },
    DeleteObjectThumbnail {
        file_id: Uuid,
        object_id: String,
    },
    DeleteObjectThumbnails {
        object_ids: Vec<String>,
    },
    UpsertFileThumbnail {
        file_id: Uuid,
        revn: i64,
        media_id: Uuid,
        props: Value,
    },
    UpsertObjectThumbnail {
        file_id: Uuid,
        object_id: String,
        tag: String,
        media_id: Uuid,
    },
    CloneFileMediaObject {
        source_id: Uuid,
        target_file_id: Uuid,
        is_local: bool,
    },
    InsertFileMediaObject {
        file_id: Uuid,
        is_local: bool,
        name: String,
        media_id: Uuid,
        thumbnail_id: Option<Uuid>,
        width: i64,
        height: i64,
        mtype: String,
    },
    CreateFile {
        id: Uuid,
        page_id: Uuid,
        team_id: Uuid,
        project_id: Uuid,
        name: String,
        is_shared: bool,
        features: Vec<String>,
    },
}

fn editor() -> RoleFlags {
    RoleFlags {
        is_owner: true,
        ..RoleFlags::default()
    }
}

#[derive(Clone)]
#[allow(clippy::struct_excessive_bools, reason = "router test fixture")]
struct Files {
    permissions: Option<RoleFlags>,
    denied: BTreeSet<Uuid>,
    rows: Vec<FileProjectRow>,
    file_alive: bool,
    info: Option<Uuid>,
    bundle: Option<FileBundleRow>,
    /// Bundles keyed by file id, used by multi-file copies.
    extra_bundles: BTreeMap<Uuid, FileBundleRow>,
    object_thumbnails: BTreeMap<String, Uuid>,
    object_thumbnail_tags: BTreeMap<String, String>,
    media_objects: BTreeMap<Uuid, FileMediaObjectRow>,
    fragment: Option<FileFragmentRow>,
    extra_fragments: Arc<BTreeMap<(Uuid, Uuid), FileFragmentRow>>,
    share_links: Vec<(Uuid, Uuid, Vec<Uuid>)>,
    library_counts: FileLibraryCounts,
    libraries: Vec<LibraryRow>,
    library_references: Vec<LibraryReferenceRow>,
    library_usage: i64,
    has_libraries: bool,
    dependencies: Vec<Uuid>,
    /// Per-file library edges used by the duplicate copy.
    library_relations: BTreeMap<Uuid, Vec<FileLibraryRelation>>,
    file_teams: Vec<(Uuid, Uuid)>,
    empty_file_features: bool,
    shared_state: bool,
    team_shared_rows: Vec<TeamSharedFileRow>,
    snapshots: Vec<SnapshotRow>,
    snapshot_bundle: Option<SnapshotBundleRow>,
    snapshot_counts: SnapshotCounts,
    snapshot_quota: Option<(i64, i64)>,
    /// Quote checker for `create-file-snapshot`, when the test wires one.
    snapshot_quotes: Option<Arc<QuoteChecker>>,
    trash_rows: Vec<DeletedFileRow>,
    deleted_candidates: Vec<Uuid>,
    restored: Vec<Uuid>,
    /// Answer of `reserve-upload-chunk`; `None` accepts the slot.
    chunk_reservation: Option<ChunkReservation>,
    link_upload_chunk_ok: bool,
    upload_chunks: Option<UploadSessionChunks>,
    upload_sessions: i64,
    /// Quote checker for `create-upload-session`, when the test wires one.
    chunk_quotes: Option<Arc<QuoteChecker>>,
    /// Quote checker for `upload-file-media-object`, when the test wires one.
    media_quotes: Option<Arc<QuoteChecker>>,
    insert_from_session_ok: bool,
    /// Owner-derived plan used by `delete-file` when subscriptions are on.
    subscription: Option<TeamSubscription>,
    /// Summary cache for `get-team-shared-files`, when a test wires one.
    summary_cache: Option<Arc<dyn SummaryCache>>,
    calls: Arc<Mutex<Vec<Call>>>,
}

#[derive(Clone, Default)]
struct Blobs {
    rows: Arc<BTreeMap<Uuid, Vec<u8>>>,
}

/// Records `update-file` writes and answers the pre-commit revision.
#[derive(Clone, Default)]
struct Updates {
    calls: Arc<Mutex<Vec<FileUpdateInput>>>,
    revn: i64,
}

impl Updates {
    fn calls(&self) -> Vec<FileUpdateInput> {
        self.calls.lock().expect("update calls").clone()
    }
}

/// In-memory `SummaryCache` that records the TTL of every write.
#[derive(Clone, Default)]
struct MemorySummaryCache {
    entries: Arc<Mutex<BTreeMap<String, String>>>,
    writes: Arc<Mutex<Vec<(String, u64)>>>,
}

impl MemorySummaryCache {
    fn insert(&self, key: &str, value: &str) {
        self.entries
            .lock()
            .expect("summary cache")
            .insert(key.to_owned(), value.to_owned());
    }

    fn get(&self, key: &str) -> Option<String> {
        self.entries
            .lock()
            .expect("summary cache")
            .get(key)
            .cloned()
    }

    fn writes(&self) -> Vec<(String, u64)> {
        self.writes.lock().expect("summary writes").clone()
    }
}

#[async_trait::async_trait]
impl SummaryCache for MemorySummaryCache {
    async fn get(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.get(key))
    }

    async fn set(&self, key: &str, value: &str, ttl_secs: u64) -> Result<(), String> {
        self.insert(key, value);
        self.writes
            .lock()
            .expect("summary writes")
            .push((key.to_owned(), ttl_secs));
        Ok(())
    }
}

/// Records the backend audit rows written by `update-file`.
#[derive(Clone, Default)]
struct AuditRows {
    rows: Arc<Mutex<Vec<AuditRow>>>,
}

impl AuditRows {
    fn rows(&self) -> Vec<AuditRow> {
        self.rows.lock().expect("audit rows").clone()
    }
}

#[async_trait::async_trait]
impl AuditStore for AuditRows {
    async fn insert(&self, rows: Vec<AuditRow>) -> Result<(), Cause> {
        self.rows.lock().expect("audit rows").extend(rows);
        Ok(())
    }
}

/// Records `process-webhook-event` submissions.
type WebhookCall = (Value, String, i64, bool);

#[derive(Clone, Default)]
struct WebhookSubmissions {
    calls: Arc<Mutex<Vec<WebhookCall>>>,
}

impl WebhookSubmissions {
    fn calls(&self) -> Vec<WebhookCall> {
        self.calls.lock().expect("webhook calls").clone()
    }
}

#[async_trait::async_trait]
impl WebhookEvents for WebhookSubmissions {
    async fn submit(
        &self,
        payload: Value,
        label: String,
        delay_ms: i64,
        dedupe: bool,
    ) -> Result<(), Cause> {
        self.calls
            .lock()
            .expect("webhook calls")
            .push((payload, label, delay_ms, dedupe));
        Ok(())
    }
}

#[async_trait::async_trait]
impl FileUpdateStore for Updates {
    async fn write_update(&self, input: FileUpdateInput) -> Result<FileUpdateResult, Cause> {
        self.calls.lock().expect("update calls").push(input);
        Ok(FileUpdateResult {
            revn: self.revn,
            lagged: Vec::new(),
        })
    }
}

impl Blobs {
    fn with(id: Uuid, data: Vec<u8>) -> Self {
        Self {
            rows: Arc::new(BTreeMap::from([(id, data)])),
        }
    }

    fn from_rows(rows: impl IntoIterator<Item = (Uuid, Vec<u8>)>) -> Self {
        Self {
            rows: Arc::new(rows.into_iter().collect()),
        }
    }
}

#[async_trait::async_trait]
impl FileBlobStore for Blobs {
    async fn read(&self, id: Uuid) -> Result<Vec<u8>, String> {
        self.rows
            .get(&id)
            .cloned()
            .ok_or_else(|| format!("missing blob {id}"))
    }
}

#[derive(Clone)]
struct Media {
    id: Uuid,
    next_ids: Arc<Mutex<Vec<Uuid>>>,
    calls: Arc<Mutex<Vec<MediaPut>>>,
    fail_chunks: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MediaPut {
    bucket: MediaBucket,
    mtype: String,
    content: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MediaBucket {
    File,
    Object,
    Media,
    Upload,
}

/// Fake binary transport for `create-file-media-object-from-url`.
#[derive(Clone)]
struct Fetch {
    response: Arc<Mutex<Result<FetchResponse, TransportError>>>,
    requests: Arc<Mutex<Vec<FetchRequest>>>,
}

impl Fetch {
    fn new(response: Result<FetchResponse, TransportError>) -> Self {
        Self {
            response: Arc::new(Mutex::new(response)),
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn requests(&self) -> Vec<FetchRequest> {
        self.requests.lock().expect("fetch requests").clone()
    }
}

#[async_trait::async_trait]
impl BinaryTransport for Fetch {
    async fn fetch(&self, request: FetchRequest) -> Result<FetchResponse, TransportError> {
        self.requests.lock().expect("fetch requests").push(request);
        self.response.lock().expect("fetch response").clone()
    }
}

fn image_response(content_type: &str, body: Vec<u8>) -> FetchResponse {
    FetchResponse {
        status: 200,
        headers: vec![
            ("content-type".to_owned(), content_type.to_owned()),
            ("content-length".to_owned(), body.len().to_string()),
        ],
        body,
        truncated: false,
    }
}

impl Media {
    fn new(id: Uuid) -> Self {
        Self {
            id,
            next_ids: Arc::new(Mutex::new(Vec::new())),
            calls: Arc::new(Mutex::new(Vec::new())),
            fail_chunks: false,
        }
    }

    /// Reject every `put_upload_chunk` call.
    fn failing_chunks(id: Uuid) -> Self {
        Self {
            fail_chunks: true,
            ..Self::new(id)
        }
    }

    /// Answer one id per put, in order, then fall back to `id`.
    fn sequence(ids: &[Uuid]) -> Self {
        let mut media = Self::new(ids.first().copied().unwrap_or(Uuid::nil()));
        media.next_ids = Arc::new(Mutex::new(ids.to_vec()));
        media
    }

    fn next_id(&self) -> Uuid {
        let mut ids = self.next_ids.lock().expect("media ids");
        if ids.is_empty() {
            self.id
        } else {
            ids.remove(0)
        }
    }

    fn calls(&self) -> Vec<MediaPut> {
        self.calls.lock().expect("media calls").clone()
    }
}

#[async_trait::async_trait]
impl FileMediaStore for Media {
    async fn put_file_thumbnail(
        &self,
        content: Vec<u8>,
        content_type: &str,
    ) -> Result<Uuid, String> {
        self.calls.lock().expect("media calls").push(MediaPut {
            bucket: MediaBucket::File,
            mtype: content_type.to_owned(),
            content,
        });
        Ok(self.next_id())
    }

    async fn put_object_thumbnail(
        &self,
        content: Vec<u8>,
        content_type: &str,
    ) -> Result<Uuid, String> {
        self.calls.lock().expect("media calls").push(MediaPut {
            bucket: MediaBucket::Object,
            mtype: content_type.to_owned(),
            content,
        });
        Ok(self.next_id())
    }

    async fn put_file_media_object(
        &self,
        content: Vec<u8>,
        content_type: &str,
    ) -> Result<Uuid, String> {
        self.calls.lock().expect("media calls").push(MediaPut {
            bucket: MediaBucket::Media,
            mtype: content_type.to_owned(),
            content,
        });
        Ok(self.next_id())
    }

    async fn put_upload_chunk(
        &self,
        content: Vec<u8>,
        content_type: &str,
        _touched_at_ms: i64,
    ) -> Result<Uuid, String> {
        if self.fail_chunks {
            return Err("chunk storage is down".to_owned());
        }
        self.calls.lock().expect("media calls").push(MediaPut {
            bucket: MediaBucket::Upload,
            mtype: content_type.to_owned(),
            content,
        });
        Ok(self.next_id())
    }
}

impl Files {
    fn editor() -> Self {
        Self {
            permissions: Some(editor()),
            denied: BTreeSet::new(),
            rows: vec![
                FileProjectRow {
                    id: FILE_A,
                    project_id: SOURCE_PROJECT,
                },
                FileProjectRow {
                    id: FILE_B,
                    project_id: SOURCE_PROJECT,
                },
            ],
            file_alive: true,
            info: Some(FILE_A),
            bundle: None,
            extra_bundles: BTreeMap::new(),
            object_thumbnails: BTreeMap::new(),
            object_thumbnail_tags: BTreeMap::new(),
            media_objects: BTreeMap::new(),
            fragment: None,
            extra_fragments: Arc::new(BTreeMap::new()),
            share_links: Vec::new(),
            library_counts: FileLibraryCounts::default(),
            libraries: Vec::new(),
            library_references: Vec::new(),
            library_usage: 0,
            has_libraries: false,
            dependencies: Vec::new(),
            library_relations: BTreeMap::new(),
            file_teams: Vec::new(),
            empty_file_features: false,
            shared_state: false,
            team_shared_rows: Vec::new(),
            snapshots: Vec::new(),
            snapshot_bundle: None,
            snapshot_counts: SnapshotCounts::default(),
            snapshot_quota: None,
            snapshot_quotes: None,
            trash_rows: Vec::new(),
            deleted_candidates: Vec::new(),
            restored: Vec::new(),
            chunk_reservation: None,
            link_upload_chunk_ok: true,
            upload_chunks: None,
            upload_sessions: 0,
            chunk_quotes: None,
            media_quotes: None,
            insert_from_session_ok: true,
            subscription: None,
            summary_cache: None,
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().expect("calls").clone()
    }
}

#[async_trait::async_trait]
impl FileCreateStore for Files {
    async fn team_features(&self, _team_id: Uuid) -> Result<Vec<String>, Cause> {
        Ok(vec!["components/v2".to_owned()])
    }

    async fn create_file(&self, file: &NewFile) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::CreateFile {
            id: file.id,
            page_id: file.page_id,
            team_id: file.team_id,
            project_id: file.project_id,
            name: file.name.clone(),
            is_shared: file.is_shared,
            features: file.features.clone(),
        });
        Ok(())
    }
}

#[async_trait::async_trait]
impl FileStore for Files {
    async fn file_permissions(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        Ok((profile_id == PROFILE && !self.denied.contains(&file_id))
            .then_some(self.permissions)
            .flatten())
    }

    async fn team_subscription(&self, _file_id: Uuid) -> Result<Option<TeamSubscription>, Cause> {
        Ok(self.subscription.clone())
    }

    async fn persist_read_migration(
        &self,
        file_id: Uuid,
        _data: &Value,
        version: i32,
        migrations: &[String],
        features: &[String],
    ) -> Result<bool, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::PersistReadMigration {
                file_id,
                version,
                migrations: migrations.to_vec(),
                features: features.to_vec(),
            });
        Ok(true)
    }

    async fn consume_upload_session(
        &self,
        _session_id: Uuid,
        _profile_id: Uuid,
    ) -> Result<bool, Cause> {
        Ok(true)
    }

    async fn file_projects(&self, ids: &[Uuid]) -> Result<Vec<FileProjectRow>, Cause> {
        Ok(self
            .rows
            .iter()
            .filter(|row| ids.contains(&row.id))
            .cloned()
            .collect())
    }

    async fn file_features(&self, ids: &[Uuid]) -> Result<Vec<Vec<String>>, Cause> {
        let features = if self.empty_file_features {
            Vec::new()
        } else {
            vec!["components/v2".to_owned()]
        };
        Ok(ids.iter().map(|_| features.clone()).collect())
    }

    async fn rename_file(
        &self,
        file_id: Uuid,
        name: &str,
        now_ms: i64,
    ) -> Result<Option<RenamedFile>, Cause> {
        self.calls.lock().expect("calls").push(Call::Rename {
            file_id,
            name: name.to_owned(),
            now_ms,
        });
        Ok(self.file_alive.then_some(RenamedFile {
            id: file_id,
            project_id: SOURCE_PROJECT,
            name: name.to_owned(),
            created_at_ms: NOW - 1_000,
            modified_at_ms: now_ms,
        }))
    }

    async fn delete_file(
        &self,
        file_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<Option<DeletedFileAudit>, Cause> {
        self.calls.lock().expect("calls").push(Call::Delete {
            file_id,
            deleted_at_ms,
            now_ms,
            queue: queue.to_owned(),
        });
        Ok(self.file_alive.then_some(DeletedFileAudit {
            project_id: SOURCE_PROJECT,
            name: "Board".to_owned(),
            created_at_ms: NOW - 1_000,
            modified_at_ms: NOW,
        }))
    }

    async fn move_files(
        &self,
        file_ids: &[Uuid],
        project_id: Uuid,
        source_projects: &[Uuid],
        now_ms: i64,
    ) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::Move {
            file_ids: file_ids.to_vec(),
            project_id,
            source_projects: source_projects.to_vec(),
            now_ms,
        });
        Ok(())
    }

    async fn set_file_shared(
        &self,
        file_id: Uuid,
        is_shared: bool,
        now_ms: i64,
    ) -> Result<Option<SetFileSharedOutcome>, Cause> {
        self.calls.lock().expect("calls").push(Call::SetShared {
            file_id,
            is_shared,
            now_ms,
        });
        if !self.file_alive {
            return Ok(None);
        }
        let row = FileSharedRow {
            id: file_id,
            project_id: SOURCE_PROJECT,
            name: "Board".to_owned(),
            is_shared,
        };
        if self.shared_state == is_shared {
            Ok(Some(SetFileSharedOutcome::Unchanged(row)))
        } else {
            Ok(Some(SetFileSharedOutcome::Updated(row)))
        }
    }

    async fn file_info(&self, file_id: Uuid) -> Result<Option<FileInfoRow>, Cause> {
        Ok(self
            .info
            .filter(|known| *known == file_id)
            .map(|id| FileInfoRow { id }))
    }

    async fn file_exists(&self, _file_id: Uuid) -> Result<bool, Cause> {
        Ok(self.file_alive)
    }

    async fn file_team_id(&self, _file_id: Uuid) -> Result<Option<Uuid>, Cause> {
        Ok(Some(TEAM))
    }

    async fn file_etag(&self, file_id: Uuid) -> Result<Option<FileEtagRow>, Cause> {
        Ok(self
            .bundle
            .as_ref()
            .filter(|row| row.id == file_id)
            .map(|row| FileEtagRow {
                modified_at_ms: row.modified_at_ms,
                revn: row.revn,
                vern: row.vern,
            }))
    }

    async fn file_bundle(&self, file_id: Uuid) -> Result<Option<FileBundleRow>, Cause> {
        Ok(self
            .extra_bundles
            .get(&file_id)
            .cloned()
            .or_else(|| self.bundle.clone().filter(|row| row.id == file_id)))
    }

    async fn file_library_relations(
        &self,
        file_id: Uuid,
    ) -> Result<Vec<FileLibraryRelation>, Cause> {
        Ok(self
            .library_relations
            .get(&file_id)
            .cloned()
            .unwrap_or_default())
    }

    async fn file_object_thumbnails(
        &self,
        _file_id: Uuid,
        object_ids: &[String],
    ) -> Result<BTreeMap<String, Uuid>, Cause> {
        Ok(self
            .object_thumbnails
            .iter()
            .filter(|(object_id, _)| object_ids.iter().any(|id| id == *object_id))
            .map(|(object_id, media_id)| (object_id.clone(), *media_id))
            .collect())
    }

    async fn file_object_thumbnails_by_tag(
        &self,
        _file_id: Uuid,
        tag: Option<&str>,
    ) -> Result<BTreeMap<String, Uuid>, Cause> {
        Ok(self
            .object_thumbnails
            .iter()
            .filter(|(object_id, _)| {
                tag.is_none_or(|tag| {
                    self.object_thumbnail_tags
                        .get(*object_id)
                        .is_some_and(|object_tag| object_tag == tag)
                })
            })
            .map(|(object_id, media_id)| (object_id.clone(), *media_id))
            .collect())
    }

    async fn delete_object_thumbnail(
        &self,
        file_id: Uuid,
        object_id: &str,
    ) -> Result<Option<Uuid>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::DeleteObjectThumbnail {
                file_id,
                object_id: object_id.to_owned(),
            });
        Ok(self.object_thumbnails.get(object_id).copied())
    }

    async fn delete_object_thumbnails(&self, object_ids: &[String]) -> Result<Vec<Uuid>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::DeleteObjectThumbnails {
                object_ids: object_ids.to_vec(),
            });
        Ok(object_ids
            .iter()
            .filter_map(|object_id| self.object_thumbnails.get(object_id).copied())
            .collect())
    }

    async fn upsert_file_thumbnail(
        &self,
        file_id: Uuid,
        revn: i64,
        media_id: Uuid,
        props: &Value,
        _now_ms: i64,
    ) -> Result<Option<()>, Cause> {
        if !self.file_alive {
            return Ok(None);
        }
        self.calls
            .lock()
            .expect("calls")
            .push(Call::UpsertFileThumbnail {
                file_id,
                revn,
                media_id,
                props: props.clone(),
            });
        Ok(Some(()))
    }

    async fn upsert_object_thumbnail(
        &self,
        file_id: Uuid,
        object_id: &str,
        tag: &str,
        media_id: Uuid,
        now_ms: i64,
    ) -> Result<Option<ObjectThumbnailRow>, Cause> {
        if !self.file_alive {
            return Ok(None);
        }
        self.calls
            .lock()
            .expect("calls")
            .push(Call::UpsertObjectThumbnail {
                file_id,
                object_id: object_id.to_owned(),
                tag: tag.to_owned(),
                media_id,
            });
        Ok(Some(ObjectThumbnailRow {
            file_id,
            object_id: object_id.to_owned(),
            tag: tag.to_owned(),
            media_id,
            created_at_ms: now_ms,
            updated_at_ms: None,
            deleted_at_ms: None,
        }))
    }

    async fn file_media_object(&self, id: Uuid) -> Result<Option<FileMediaObjectRow>, Cause> {
        Ok(self.media_objects.get(&id).cloned())
    }

    async fn file_media_objects(&self, ids: &[Uuid]) -> Result<Vec<FileMediaObjectRow>, Cause> {
        Ok(ids
            .iter()
            .filter_map(|id| self.media_objects.get(id).cloned())
            .collect())
    }

    async fn duplicate_file(&self, copy: FileCopy) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::DuplicateFile {
            id: copy.id,
            source_id: copy.source_id,
            name: copy.name.clone(),
            media: copy.media.len(),
            version: copy.version,
            migrations: copy.migrations.clone(),
            metadata: copy.metadata.clone(),
            data: copy.data.clone(),
            fragments: copy
                .fragments
                .iter()
                .map(|fragment| (fragment.id, fragment.data.clone()))
                .collect(),
        });
        Ok(())
    }

    async fn clone_file_media_object(
        &self,
        source: &FileMediaObjectRow,
        target_file_id: Uuid,
        is_local: bool,
    ) -> Result<FileMediaObjectRow, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::CloneFileMediaObject {
                source_id: source.id,
                target_file_id,
                is_local,
            });
        Ok(FileMediaObjectRow {
            id: CLONE_MEDIA_ID,
            file_id: target_file_id,
            is_local,
            ..source.clone()
        })
    }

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
        _now_ms: i64,
    ) -> Result<Option<FileMediaObjectRow>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::InsertFileMediaObject {
                file_id,
                is_local,
                name: name.to_owned(),
                media_id,
                thumbnail_id,
                width,
                height,
                mtype: mtype.to_owned(),
            });
        Ok(self
            .info
            .filter(|known| *known == file_id)
            .map(|_| FileMediaObjectRow {
                id: UPLOADED_MEDIA_ROW,
                file_id,
                created_at_ms: NOW,
                deleted_at_ms: None,
                name: name.to_owned(),
                width,
                height,
                mtype: mtype.to_owned(),
                is_local,
                media_id,
                thumbnail_id,
            }))
    }

    async fn create_upload_session(
        &self,
        id: Uuid,
        profile_id: Uuid,
        total_chunks: i32,
    ) -> Result<(), Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::CreateUploadSession {
                id,
                profile_id,
                total_chunks,
            });
        Ok(())
    }

    async fn count_upload_sessions(&self, profile_id: Uuid) -> Result<i64, Cause> {
        Ok(if profile_id == PROFILE {
            self.upload_sessions
        } else {
            0
        })
    }

    async fn reserve_upload_chunk(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
        index: i64,
        size: i64,
        _max_chunk_size: usize,
    ) -> Result<ChunkReservation, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::ReserveUploadChunk {
                session_id,
                profile_id,
                index,
                size,
            });
        Ok(self
            .chunk_reservation
            .unwrap_or(ChunkReservation::Reserved {
                total_chunks: 1,
                index: i32::try_from(index).unwrap_or(0),
            }))
    }

    async fn link_upload_chunk(
        &self,
        session_id: Uuid,
        index: i32,
        object_id: Uuid,
    ) -> Result<bool, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::LinkUploadChunk {
                session_id,
                index,
                object_id,
            });
        Ok(self.link_upload_chunk_ok)
    }

    async fn delete_upload_chunk(&self, session_id: Uuid, index: i32) -> Result<(), Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::DeleteUploadChunk { session_id, index });
        Ok(())
    }

    async fn upload_session_chunks(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
    ) -> Result<UploadSessionChunks, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::UploadSessionChunks {
                session_id,
                profile_id,
            });
        Ok(self
            .upload_chunks
            .clone()
            .unwrap_or(UploadSessionChunks::MissingChunks {
                expected: 1,
                found: 0,
            }))
    }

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
        _now_ms: i64,
    ) -> Result<Option<FileMediaObjectRow>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::InsertFileMediaObjectFromSession {
                session_id,
                profile_id,
                file_id,
                is_local,
                name: name.to_owned(),
                media_id,
                thumbnail_id,
                width,
                height,
                mtype: mtype.to_owned(),
            });
        Ok(
            (self.insert_from_session_ok && self.file_alive).then_some(FileMediaObjectRow {
                id: UPLOADED_MEDIA_ROW,
                file_id,
                created_at_ms: NOW,
                deleted_at_ms: None,
                name: name.to_owned(),
                width,
                height,
                mtype: mtype.to_owned(),
                is_local,
                media_id,
                thumbnail_id,
            }),
        )
    }

    async fn file_fragment(
        &self,
        file_id: Uuid,
        fragment_id: Uuid,
    ) -> Result<Option<FileFragmentRow>, Cause> {
        Ok(self
            .fragment
            .clone()
            .filter(|row| row.file_id == file_id && row.id == fragment_id)
            .or_else(|| self.extra_fragments.get(&(file_id, fragment_id)).cloned()))
    }

    async fn share_link_scope(
        &self,
        share_id: Uuid,
        file_id: Uuid,
    ) -> Result<Option<Vec<Uuid>>, Cause> {
        Ok(self
            .share_links
            .iter()
            .find(|(id, file, _)| *id == share_id && *file == file_id)
            .map(|(_, _, pages)| pages.clone()))
    }

    async fn file_library_counts(&self, _file_id: Uuid) -> Result<FileLibraryCounts, Cause> {
        Ok(self.library_counts)
    }

    async fn team_deleted_files(
        &self,
        team_id: Uuid,
        now_ms: i64,
    ) -> Result<Vec<DeletedFileRow>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::DeletedFiles { team_id, now_ms });
        Ok(self.trash_rows.clone())
    }

    async fn permanently_delete_team_files(
        &self,
        team_id: Uuid,
        ids: &[Uuid],
        request_at_ms: i64,
        queue: &str,
    ) -> Result<Vec<Uuid>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::PermanentlyDelete {
                team_id,
                ids: ids.to_vec(),
                request_at_ms,
                queue: queue.to_owned(),
            });
        Ok(self.deleted_candidates.clone())
    }

    async fn restore_deleted_team_files(
        &self,
        team_id: Uuid,
        ids: &[Uuid],
    ) -> Result<Vec<Uuid>, Cause> {
        self.calls.lock().expect("calls").push(Call::Restore {
            team_id,
            ids: ids.to_vec(),
        });
        Ok(self.restored.clone())
    }
}

#[async_trait::async_trait]
impl LibraryStore for Files {
    async fn file_libraries(&self, _file_id: Uuid) -> Result<Vec<LibraryRow>, Cause> {
        Ok(self.libraries.clone())
    }

    async fn library_file_references(
        &self,
        _file_id: Uuid,
    ) -> Result<Vec<LibraryReferenceRow>, Cause> {
        Ok(self.library_references.clone())
    }

    async fn library_usage(&self, _file_id: Uuid) -> Result<i64, Cause> {
        Ok(self.library_usage)
    }

    async fn has_file_libraries(&self, _file_id: Uuid) -> Result<bool, Cause> {
        Ok(self.has_libraries)
    }

    async fn library_dependencies(&self, _ids: &[Uuid]) -> Result<Vec<Uuid>, Cause> {
        Ok(self.dependencies.clone())
    }

    async fn file_team(&self, file_id: Uuid) -> Result<Option<Uuid>, Cause> {
        Ok(self
            .file_teams
            .iter()
            .find(|(id, _)| *id == file_id)
            .map(|(_, team)| *team))
    }

    async fn link_file_to_library(
        &self,
        file_id: Uuid,
        library_id: Uuid,
        now_ms: i64,
    ) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::Link {
            file_id,
            library_id,
            now_ms,
        });
        Ok(())
    }

    async fn unlink_file_from_library(&self, file_id: Uuid, library_id: Uuid) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::Unlink {
            file_id,
            library_id,
        });
        Ok(())
    }

    async fn upsert_file_library_sync(
        &self,
        file_id: Uuid,
        library_id: Uuid,
        synced_at_ms: i64,
    ) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::Sync {
            file_id,
            library_id,
            now_ms: synced_at_ms,
        });
        Ok(())
    }

    async fn team_shared_files(&self, _team_id: Uuid) -> Result<Vec<TeamSharedFileRow>, Cause> {
        Ok(self.team_shared_rows.clone())
    }

    async fn ignore_file_library_sync(
        &self,
        file_id: Uuid,
        until_ms: i64,
        now_ms: i64,
    ) -> Result<Option<FileBundleRow>, Cause> {
        self.calls.lock().expect("calls").push(Call::IgnoreSync {
            file_id,
            until_ms,
            now_ms,
        });
        Ok(self
            .bundle
            .clone()
            .filter(|row| row.id == file_id)
            .map(|mut row| {
                row.ignore_sync_until_ms = Some(until_ms);
                row.modified_at_ms = now_ms;
                row
            }))
    }
}

#[async_trait::async_trait]
impl SnapshotStore for Files {
    async fn visible_snapshots(
        &self,
        _file_id: Uuid,
        _now_ms: i64,
    ) -> Result<Vec<SnapshotRow>, Cause> {
        Ok(self.snapshots.clone())
    }

    async fn minimal_snapshot(&self, id: Uuid, _now_ms: i64) -> Result<Option<SnapshotRef>, Cause> {
        Ok(self
            .snapshots
            .iter()
            .find(|row| row.id == id)
            .map(|row| SnapshotRef {
                id: row.id,
                file_id: FILE_A,
                label: row.label.clone(),
                created_by: row.created_by.clone(),
                profile_id: row.profile_id,
                locked_by: row.locked_by,
            }))
    }

    async fn snapshot_bundle(
        &self,
        _file_id: Uuid,
        _id: Uuid,
        _now_ms: i64,
    ) -> Result<Option<SnapshotBundleRow>, Cause> {
        Ok(self.snapshot_bundle.clone())
    }

    async fn snapshot_counts(
        &self,
        _file_id: Uuid,
        _team_id: Uuid,
    ) -> Result<SnapshotCounts, Cause> {
        Ok(self.snapshot_counts)
    }

    async fn create_snapshot(&self, snapshot: NewSnapshot) -> Result<(), Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::SnapshotCreate {
                id: snapshot.id,
                file_id: snapshot.file_id,
                revn: snapshot.revn,
                version: snapshot.version,
                label: snapshot.label,
                features: snapshot.features,
                profile_id: snapshot.profile_id,
                created_at_ms: snapshot.created_at_ms,
                data_len: snapshot.data.len(),
                created_by: snapshot.created_by,
                deleted_at_ms: snapshot.deleted_at_ms,
            });
        Ok(())
    }

    async fn restore_snapshot(&self, restore: RestoreSnapshot) -> Result<i32, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::SnapshotRestore {
                file_id: restore.file_id,
                snapshot_id: restore.snapshot_id,
                expected_revn: restore.expected_revn,
                vern: restore.vern,
                version: restore.version,
                features: restore.features,
                modified_at_ms: restore.modified_at_ms,
                data_len: restore.data.len(),
            });
        Ok(restore.vern)
    }

    async fn update_snapshot(
        &self,
        id: Uuid,
        file_id: Uuid,
        label: &str,
        now_ms: i64,
    ) -> Result<bool, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::SnapshotUpdate {
                id,
                file_id,
                label: label.to_owned(),
                now_ms,
            });
        Ok(self.snapshots.iter().any(|row| row.id == id))
    }

    async fn delete_snapshot(
        &self,
        id: Uuid,
        file_id: Uuid,
        deleted_at_ms: i64,
        _now_ms: i64,
        queue: &str,
    ) -> Result<bool, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::SnapshotDelete {
                id,
                file_id,
                deleted_at_ms,
                queue: queue.to_owned(),
            });
        Ok(self.snapshots.iter().any(|row| row.id == id))
    }

    async fn lock_snapshot(&self, id: Uuid, profile_id: Uuid) -> Result<bool, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::SnapshotLock { id, profile_id });
        Ok(self.snapshots.iter().any(|row| row.id == id))
    }

    async fn unlock_snapshot(&self, id: Uuid) -> Result<bool, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::SnapshotUnlock { id });
        Ok(self.snapshots.iter().any(|row| row.id == id))
    }
}

#[derive(Clone)]
struct Projects {
    source_flags: Option<RoleFlags>,
    dest_flags: Option<RoleFlags>,
    team_flags: Option<RoleFlags>,
    source_team: Uuid,
    dest_team: Uuid,
    source_features: Vec<String>,
    dest_features: Vec<String>,
    detail: Option<ProjectDetail>,
    file_rows: Vec<ProjectFileRow>,
    duplicate: Arc<Mutex<Vec<ProjectCopy>>>,
}

impl Projects {
    fn same_team() -> Self {
        Self {
            source_flags: Some(editor()),
            dest_flags: Some(editor()),
            team_flags: Some(editor()),
            source_team: TEAM,
            dest_team: TEAM,
            source_features: vec!["components/v2".to_owned()],
            dest_features: vec!["components/v2".to_owned()],
            detail: None,
            file_rows: Vec::new(),
            duplicate: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn duplicate_calls(&self) -> Vec<ProjectCopy> {
        self.duplicate.lock().expect("duplicate").clone()
    }
}

#[async_trait::async_trait]
impl ProjectStore for Projects {
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        _team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        Ok((profile_id == PROFILE).then_some(self.team_flags).flatten())
    }

    async fn project_permissions(
        &self,
        profile_id: Uuid,
        project_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        if profile_id != PROFILE {
            return Ok(None);
        }
        Ok(if project_id == SOURCE_PROJECT {
            self.source_flags
        } else if project_id == DEST_PROJECT {
            self.dest_flags
        } else {
            None
        })
    }

    async fn project_team(&self, project_id: Uuid) -> Result<Option<Uuid>, Cause> {
        Ok(if project_id == SOURCE_PROJECT {
            Some(self.source_team)
        } else if project_id == DEST_PROJECT {
            Some(self.dest_team)
        } else {
            None
        })
    }

    async fn project_detail(
        &self,
        project_id: Uuid,
    ) -> Result<Option<rpc::commands::projects::ProjectDetail>, Cause> {
        Ok(self.detail.clone().filter(|detail| detail.id == project_id))
    }

    async fn project_files(
        &self,
        project_id: Uuid,
    ) -> Result<Vec<rpc::commands::projects::ProjectFileRow>, Cause> {
        Ok(self
            .file_rows
            .iter()
            .filter(|row| row.project_id == project_id)
            .cloned()
            .collect())
    }

    async fn all_projects(&self, _profile_id: Uuid) -> Result<Vec<AllProjectRow>, Cause> {
        Ok(Vec::new())
    }

    async fn create_project(
        &self,
        _profile_id: Uuid,
        _team_id: Uuid,
        _name: &str,
        _now_ms: i64,
    ) -> Result<rpc::commands::dashboard::ProjectRow, Cause> {
        unimplemented!("not used by the file tests")
    }

    async fn set_project_pin(
        &self,
        _profile_id: Uuid,
        _team_id: Uuid,
        _project_id: Uuid,
        _is_pinned: bool,
    ) -> Result<bool, Cause> {
        unimplemented!("not used by the file tests")
    }

    async fn rename_project(&self, _project_id: Uuid, _name: &str) -> Result<(), Cause> {
        unimplemented!("not used by the file tests")
    }

    async fn delete_project(
        &self,
        _project_id: Uuid,
        _deleted_at_ms: i64,
        _now_ms: i64,
        _queue: &str,
    ) -> Result<(), Cause> {
        unimplemented!("not used by the file tests")
    }

    async fn move_project(&self, _project_id: Uuid, _team_id: Uuid) -> Result<(), Cause> {
        unimplemented!("not used by the file tests")
    }

    async fn duplicate_project(&self, copy: ProjectCopy) -> Result<ProjectRow, Cause> {
        self.duplicate.lock().expect("duplicate").push(copy.clone());
        Ok(ProjectRow {
            id: Uuid::from_u128(4_242),
            name: copy.name.clone(),
            team_id: copy.team_id,
            is_default: copy.is_default,
            is_pinned: false,
            count: 0,
            total_count: 0,
            created_at_ms: copy.now_ms,
            modified_at_ms: copy.now_ms,
            deleted_at_ms: None,
        })
    }

    async fn team_features(&self, team_id: Uuid) -> Result<Vec<String>, Cause> {
        Ok(if team_id == self.source_team {
            self.source_features.clone()
        } else {
            self.dest_features.clone()
        })
    }

    async fn project_file_features(&self, _project_id: Uuid) -> Result<Vec<Vec<String>>, Cause> {
        Ok(Vec::new())
    }
}

fn profile() -> AuthProfile {
    AuthProfile {
        id: PROFILE,
        email: EMAIL.to_owned(),
        fullname: "Test User".to_owned(),
        password_hash: password::derive(PASSWORD).expect("derive"),
        is_active: true,
        is_blocked: false,
        is_demo: false,
        is_muted: false,
        photo_id: None,
        lang: None,
        theme: None,
        auth_backend: Some("penpot".to_owned()),
        default_project_id: Some(SOURCE_PROJECT),
        default_team_id: Some(TEAM),
        created_at_ms: NOW,
        modified_at_ms: NOW,
        props: Value::map([]),
    }
}

/// Captures the notifications a command publishes.
#[derive(Default)]
struct Published {
    messages: Mutex<Vec<(Uuid, Map)>>,
}

impl Published {
    fn messages(&self) -> Vec<(Uuid, Map)> {
        self.messages.lock().expect("messages").clone()
    }
}

#[async_trait::async_trait]
impl Notifier for Published {
    async fn publish(&self, topic: Uuid, message: Map) {
        self.messages
            .lock()
            .expect("messages")
            .push((topic, message));
    }
}

#[allow(clippy::too_many_arguments, reason = "router test fixture")]
fn app_with_notifier(files: Files, projects: Projects, notifier: Arc<dyn Notifier>) -> Router {
    app_full(
        files,
        projects,
        None,
        None,
        None,
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
        notifier,
        Updates::default(),
    )
}

fn app(files: Files, projects: Projects) -> Router {
    app_with_blobs(files, projects, None)
}

fn app_with_blobs(
    files: Files,
    projects: Projects,
    blobs: Option<Arc<dyn FileBlobStore>>,
) -> Router {
    app_with_features(files, projects, blobs, BTreeSet::new())
}

fn app_with_features(
    files: Files,
    projects: Projects,
    blobs: Option<Arc<dyn FileBlobStore>>,
    enabled_features: BTreeSet<String>,
) -> Router {
    app_with_media(
        files,
        projects,
        blobs,
        None,
        enabled_features,
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
    )
}

#[allow(clippy::too_many_arguments, reason = "router test fixture")]
fn app_with_media(
    files: Files,
    projects: Projects,
    blobs: Option<Arc<dyn FileBlobStore>>,
    media: Option<Arc<dyn FileMediaStore>>,
    enabled_features: BTreeSet<String>,
    public_uri: &str,
    media_max_file_size: usize,
) -> Router {
    app_with_media_and_fetch(
        files,
        projects,
        blobs,
        media,
        None,
        enabled_features,
        public_uri,
        media_max_file_size,
    )
}

#[allow(clippy::too_many_arguments, reason = "router test fixture")]
fn app_with_media_and_fetch(
    files: Files,
    projects: Projects,
    blobs: Option<Arc<dyn FileBlobStore>>,
    media: Option<Arc<dyn FileMediaStore>>,
    fetch: Option<Arc<dyn BinaryTransport>>,
    enabled_features: BTreeSet<String>,
    public_uri: &str,
    media_max_file_size: usize,
) -> Router {
    app_full(
        files,
        projects,
        blobs,
        media,
        fetch,
        enabled_features,
        public_uri,
        media_max_file_size,
        Arc::new(NoopNotifier),
        Updates::default(),
    )
}

#[allow(clippy::too_many_arguments, reason = "router test fixture")]
fn app_full(
    files: Files,
    projects: Projects,
    blobs: Option<Arc<dyn FileBlobStore>>,
    media: Option<Arc<dyn FileMediaStore>>,
    fetch: Option<Arc<dyn BinaryTransport>>,
    enabled_features: BTreeSet<String>,
    public_uri: &str,
    media_max_file_size: usize,
    notifier: Arc<dyn Notifier>,
    updates: Updates,
) -> Router {
    app_full_with_audit(
        files,
        projects,
        blobs,
        media,
        fetch,
        enabled_features,
        public_uri,
        media_max_file_size,
        notifier,
        updates,
        None,
        None,
        (false, false, false, false),
    )
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "router test fixture"
)]
fn app_full_with_audit(
    files: Files,
    projects: Projects,
    blobs: Option<Arc<dyn FileBlobStore>>,
    media: Option<Arc<dyn FileMediaStore>>,
    fetch: Option<Arc<dyn BinaryTransport>>,
    enabled_features: BTreeSet<String>,
    public_uri: &str,
    media_max_file_size: usize,
    notifier: Arc<dyn Notifier>,
    updates: Updates,
    audit: Option<Arc<dyn AuditStore>>,
    webhooks: Option<Arc<dyn WebhookEvents>>,
    validation: (bool, bool, bool, bool),
) -> Router {
    let mut registry = Registry::new();
    let token = session::Token::new(SECRET).expect("token");
    AuthCommands {
        profiles: Arc::new(Profiles),
        sessions: Arc::new(NewSessions),
        token: token.clone(),
        cookie: session::CookiePolicy::default(),
        admins: BTreeSet::new(),
        login_enabled: true,
        lockout: None,
    }
    .register(&mut registry);
    let projects: Arc<dyn ProjectStore> = Arc::new(projects);
    let snapshot_quota = files.snapshot_quota;
    let snapshot_quotes = files.snapshot_quotes.clone();
    let media_quotes = files.media_quotes.clone();
    let subscriptions = files.subscription.is_some();
    let summary_cache = files.summary_cache.clone();
    let store = Arc::new(files);
    let file_store: Arc<dyn FileStore> = store.clone();
    let create_store: Arc<dyn FileCreateStore> = store.clone();
    let library_store: Arc<dyn LibraryStore> = store.clone();
    let snapshot_store: Arc<dyn SnapshotStore> = store.clone();
    ProjectCommands::new(
        Arc::clone(&projects),
        TENANT,
        Duration::from_millis((7 * DAY_MS) as u64),
    )
    .with_file_store(Arc::clone(&file_store), blobs.clone())
    .with_clock(Arc::new(|| NOW))
    .register(&mut registry);
    let mut files = FileCommands::new(
        file_store.clone(),
        Arc::clone(&projects),
        TENANT,
        Duration::from_millis((7 * DAY_MS) as u64),
    )
    .with_enabled_features(enabled_features.clone())
    .with_subscriptions(subscriptions)
    .with_public_uri(public_uri)
    .with_media_max_file_size(media_max_file_size)
    .with_quotes(media_quotes)
    .with_notifier(Arc::clone(&notifier))
    .with_clock(Arc::new(|| NOW));
    let mut library =
        LibraryCommands::new(library_store, Arc::clone(&projects)).with_clock(Arc::new(|| NOW));
    if let Some(cache) = summary_cache {
        library = library.with_summary_cache(cache, TENANT);
    }
    if let Some(blobs) = blobs.clone() {
        files = files.with_blob_store(blobs);
    }
    if let Some(blobs) = blobs.clone() {
        library = library.with_blob_store(blobs);
    }
    if let Some(media) = media {
        files = files.with_media_store(media);
    }
    if let Some(fetch) = fetch {
        files = files.with_image_transport(fetch);
    }
    files.register(&mut registry);
    let mut update_commands = UpdateFileCommands::new(file_store.clone(), Arc::new(updates))
        .with_enabled_features(enabled_features.clone())
        .with_file_validation(validation.0, validation.1)
        .with_file_schema_validation(validation.2, validation.3)
        .with_notifier(Arc::clone(&notifier))
        .with_clock(Arc::new(|| NOW));
    if let Some(audit) = audit {
        update_commands = update_commands.with_audit(audit);
    }
    if let Some(webhooks) = webhooks {
        update_commands = update_commands.with_webhooks(webhooks);
    }
    update_commands.register(&mut registry);
    CreateFileCommands::new(create_store, Arc::clone(&projects), enabled_features)
        .with_clock(Arc::new(|| NOW))
        .register(&mut registry);
    library.register(&mut registry);
    let mut snapshots = SnapshotCommands::new(
        snapshot_store,
        TENANT,
        Duration::from_millis((7 * DAY_MS) as u64),
    )
    .with_clock(Arc::new(|| NOW))
    .with_subscriptions(subscriptions);
    if let Some((per_file, per_team)) = snapshot_quota {
        snapshots = snapshots.with_snapshot_quota(per_file, per_team);
    }
    if let Some(quotes) = snapshot_quotes {
        snapshots = snapshots.with_quotes(Some(quotes));
    }
    let mut snapshots = snapshots.with_notifier(notifier);
    if let Some(blobs) = blobs {
        snapshots = snapshots.with_blob_store(blobs);
    }
    snapshots.register(&mut registry);

    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    build_router(AppState::new(registry).with_resolver(Arc::new(resolver)))
}

fn login_request() -> Request<Body> {
    let body = transit::encode(&Value::map([
        (Value::kw("email"), Value::str(EMAIL)),
        (Value::kw("password"), Value::str(PASSWORD)),
    ]));
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/login-with-password")
        .header(header::CONTENT_TYPE, "application/transit+json")
        .body(Body::from(body))
        .expect("request")
}

fn post(uri: &str, cookie: Option<&str>, params: Value) -> Request<Body> {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/transit+json");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request
        .body(Body::from(transit::encode(&params)))
        .expect("request")
}

fn get(uri: &str, cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::builder().method(Method::GET).uri(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::empty()).expect("request")
}

async fn send(router: &Router, request: Request<Body>) -> Response<Body> {
    router.clone().oneshot(request).await.expect("response")
}

async fn body(response: Response<Body>) -> Value {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let text = std::str::from_utf8(&bytes).expect("utf-8");
    transit::decode(text).unwrap_or_else(|error| panic!("bad transit `{text}`: {error}"))
}

async fn sse(response: Response<Body>) -> Vec<(String, Value)> {
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .expect("content-type"),
        "text/event-stream;charset=UTF-8"
    );
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let text = std::str::from_utf8(&bytes).expect("utf-8");
    text.split("\n\n")
        .filter(|block| !block.is_empty())
        .map(|block| {
            let mut event = None;
            let mut data = None;
            for line in block.lines() {
                if let Some(value) = line.strip_prefix("event: ") {
                    event = Some(value.to_owned());
                } else if let Some(value) = line.strip_prefix("data: ") {
                    data = Some(
                        transit::decode(value)
                            .unwrap_or_else(|error| panic!("bad transit `{value}`: {error}")),
                    );
                }
            }
            (event.expect("event"), data.expect("data"))
        })
        .collect()
}

async fn login_cookie(router: &Router) -> String {
    let response = send(router, login_request()).await;
    assert_eq!(response.status(), StatusCode::OK);
    response
        .headers()
        .get(header::SET_COOKIE)
        .expect("set-cookie")
        .to_str()
        .expect("ascii")
        .split(';')
        .next()
        .expect("cookie pair")
        .to_owned()
}

fn code(value: &Value) -> Option<&str> {
    value.get_kw("code").and_then(Value::as_keyword)
}

fn id_set(ids: &[Uuid]) -> Value {
    Value::Set(ids.iter().copied().map(Value::Uuid).collect())
}

#[tokio::test]
async fn rename_file_answers_the_simplified_row_and_touches_the_file() {
    let files = Files::editor();
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/rename-file",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(FILE_A)),
                (Value::kw("name"), Value::str("Renamed")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let file = body(response).await;
    assert_eq!(file.get_kw("id").and_then(Value::as_uuid), Some(FILE_A));
    assert_eq!(file.get_kw("name").and_then(Value::as_str), Some("Renamed"));
    assert_eq!(
        file.get_kw("created-at").and_then(Value::as_i64),
        Some(NOW - 1_000)
    );
    assert_eq!(
        file.get_kw("modified-at").and_then(Value::as_i64),
        Some(NOW)
    );
    assert_eq!(
        files.calls(),
        vec![Call::Rename {
            file_id: FILE_A,
            name: "Renamed".to_owned(),
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn rename_file_records_the_project_times_for_audit() {
    let audit = Arc::new(AuditRows::default());
    let router = app_with_files_audit(Files::editor(), audit.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/rename-file",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(FILE_A)),
                (Value::kw("name"), Value::str("Renamed")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "rename-file")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].props,
        Value::map([
            (Value::kw("id"), Value::Uuid(FILE_A)),
            (Value::kw("name"), Value::str("Renamed")),
            (Value::kw("project-id"), Value::Uuid(SOURCE_PROJECT)),
            (Value::kw("created-at"), Value::Instant(NOW - 1_000)),
            (Value::kw("modified-at"), Value::Instant(NOW)),
        ])
    );
}

#[tokio::test]
async fn rename_file_hides_the_file_from_a_read_only_member() {
    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/rename-file",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(FILE_A)),
                (Value::kw("name"), Value::str("Renamed")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn rename_file_rejects_an_empty_or_overlong_name() {
    let router = app(Files::editor(), Projects::same_team());
    let cookie = login_cookie(&router).await;

    for name in [String::new(), "x".repeat(FILE_NAME_MAX + 1)] {
        let response = send(
            &router,
            post(
                "/api/main/methods/rename-file",
                Some(&cookie),
                Value::map([
                    (Value::kw("id"), Value::Uuid(FILE_A)),
                    (Value::kw("name"), Value::str(name)),
                ]),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(code(&body(response).await), Some("params-validation"));
    }
}

#[tokio::test]
async fn rename_file_accepts_a_name_after_utf16_width_is_checked() {
    let files = Files::editor();
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    // Each emoji is one code point but two UTF-16 units, and the schema counts
    // UTF-16 units like Clojure's `count`.
    let name = "\u{1F600}".repeat(FILE_NAME_MAX / 2);
    let response = send(
        &router,
        post(
            "/api/main/methods/rename-file",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(FILE_A)),
                (Value::kw("name"), Value::str(name)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn delete_file_schedules_the_object_task_and_answers_empty() {
    let files = Files::editor();
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        files.calls(),
        vec![Call::Delete {
            file_id: FILE_A,
            deleted_at_ms: NOW + 7 * DAY_MS,
            now_ms: NOW,
            queue: format!("{TENANT}:default"),
        }]
    );
}

#[tokio::test]
async fn delete_file_records_the_row_for_audit() {
    let audit = Arc::new(AuditRows::default());
    let router = app_with_files_audit(Files::editor(), audit.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "delete-file")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].props,
        Value::map([
            (Value::kw("id"), Value::Uuid(FILE_A)),
            (Value::kw("name"), Value::str("Board")),
            (Value::kw("project-id"), Value::Uuid(SOURCE_PROJECT)),
            (Value::kw("created-at"), Value::Instant(NOW - 1_000)),
            (Value::kw("modified-at"), Value::Instant(NOW)),
        ])
    );
}

#[tokio::test]
async fn delete_file_publishes_file_deleted() {
    let notifier = Arc::new(Published::default());
    let router = app_with_notifier(Files::editor(), Projects::same_team(), notifier.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let messages = notifier.messages();
    assert_eq!(messages.len(), 1);
    let (topic, message) = &messages[0];
    assert_eq!(*topic, FILE_A);
    assert_eq!(
        message.get_kw("type").and_then(Value::as_keyword),
        Some("file-deleted")
    );
    assert_eq!(message.get_kw("file-id"), Some(&Value::Uuid(FILE_A)));
    assert_eq!(message.get_kw("profile-id"), Some(&Value::Uuid(PROFILE)));
}

#[tokio::test]
async fn delete_file_uses_the_paid_plan_deletion_delay() {
    let mut files = Files::editor();
    files.subscription = Some(TeamSubscription {
        kind: "unlimited".to_owned(),
        status: "active".to_owned(),
    });
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        files.calls(),
        vec![Call::Delete {
            file_id: FILE_A,
            deleted_at_ms: NOW + 30 * DAY_MS,
            now_ms: NOW,
            queue: format!("{TENANT}:default"),
        }]
    );
}

#[tokio::test]
async fn delete_file_keeps_the_global_delay_for_a_canceled_plan() {
    let mut files = Files::editor();
    files.subscription = Some(TeamSubscription {
        kind: "enterprise".to_owned(),
        status: "canceled".to_owned(),
    });
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        files.calls(),
        vec![Call::Delete {
            file_id: FILE_A,
            deleted_at_ms: NOW + 7 * DAY_MS,
            now_ms: NOW,
            queue: format!("{TENANT}:default"),
        }]
    );
}

#[tokio::test]
async fn delete_file_answers_not_found_when_the_row_vanished() {
    let mut files = Files::editor();
    files.file_alive = false;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn move_files_rejects_the_current_project() {
    let router = app(Files::editor(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/move-files",
            Some(&cookie),
            Value::map([
                (Value::kw("ids"), id_set(&[FILE_A])),
                (Value::kw("project-id"), Value::Uuid(SOURCE_PROJECT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("cant-move-to-same-project")
    );
}

#[tokio::test]
async fn move_files_moves_a_compatible_cross_team_file() {
    let mut projects = Projects::same_team();
    projects.source_team = OTHER_TEAM;
    let files = Files::editor();
    let router = app(files.clone(), projects);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/move-files",
            Some(&cookie),
            Value::map([
                (Value::kw("ids"), id_set(&[FILE_A])),
                (Value::kw("project-id"), Value::Uuid(DEST_PROJECT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        files.calls(),
        vec![Call::Move {
            file_ids: vec![FILE_A],
            project_id: DEST_PROJECT,
            source_projects: vec![SOURCE_PROJECT],
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn move_files_rejects_incompatible_cross_team_features() {
    let mut projects = Projects::same_team();
    projects.source_team = OTHER_TEAM;
    projects.source_features = vec!["components/v2".to_owned(), "custom/feature".to_owned()];
    let files = Files::editor();
    let router = app(files.clone(), projects);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/move-files",
            Some(&cookie),
            Value::map([
                (Value::kw("ids"), id_set(&[FILE_A])),
                (Value::kw("project-id"), Value::Uuid(DEST_PROJECT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("team-feature-mismatch"));
    assert!(!files
        .calls()
        .iter()
        .any(|call| matches!(call, Call::Move { .. })));
}

#[tokio::test]
async fn move_files_rejects_files_missing_destination_features() {
    let mut projects = Projects::same_team();
    projects.source_team = OTHER_TEAM;
    let mut files = Files::editor();
    files.empty_file_features = true;
    let router = app(files.clone(), projects);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/move-files",
            Some(&cookie),
            Value::map([
                (Value::kw("ids"), id_set(&[FILE_A])),
                (Value::kw("project-id"), Value::Uuid(DEST_PROJECT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("file-feature-mismatch"));
    assert!(!files
        .calls()
        .iter()
        .any(|call| matches!(call, Call::Move { .. })));
}

#[tokio::test]
async fn move_files_needs_edition_rights_on_the_destination() {
    let mut projects = Projects::same_team();
    projects.dest_flags = Some(RoleFlags::default());
    let files = Files::editor();
    let router = app(files.clone(), projects);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/move-files",
            Some(&cookie),
            Value::map([
                (Value::kw("ids"), id_set(&[FILE_A])),
                (Value::kw("project-id"), Value::Uuid(DEST_PROJECT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn move_files_sorts_the_ids_and_passes_one_source_project() {
    let files = Files::editor();
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/move-files",
            Some(&cookie),
            Value::map([
                (Value::kw("ids"), id_set(&[FILE_B, FILE_A])),
                (Value::kw("project-id"), Value::Uuid(DEST_PROJECT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        files.calls(),
        vec![Call::Move {
            file_ids: vec![FILE_A, FILE_B],
            project_id: DEST_PROJECT,
            source_projects: vec![SOURCE_PROJECT],
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn move_files_needs_edition_rights_on_every_source_project() {
    let mut projects = Projects::same_team();
    projects.source_flags = Some(RoleFlags::default());
    let files = Files::editor();
    let router = app(files.clone(), projects);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/move-files",
            Some(&cookie),
            Value::map([
                (Value::kw("ids"), id_set(&[FILE_A])),
                (Value::kw("project-id"), Value::Uuid(DEST_PROJECT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(files.calls().is_empty());
}

fn duplicate_file_params(name: Option<&str>) -> Value {
    let mut entries = vec![(Value::kw("file-id"), Value::Uuid(FILE_A))];
    if let Some(name) = name {
        entries.push((Value::kw("name"), Value::str(name)));
    }
    Value::map(entries)
}

fn duplicate_file_data(media: Uuid) -> Value {
    let page_id = Uuid::from_u128(301);
    let shape_id = Uuid::from_u128(302);
    let color_id = Uuid::from_u128(303);
    Value::map([
        (Value::kw("id"), Value::Uuid(FILE_A)),
        (
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page_id),
                Value::map([(
                    Value::kw("objects"),
                    Value::map([(
                        Value::Uuid(shape_id),
                        Value::map([
                            (Value::kw("type"), Value::kw("rect")),
                            (
                                Value::kw("fill-image"),
                                Value::map([(Value::kw("id"), Value::Uuid(media))]),
                            ),
                            (Value::kw("component-file"), Value::Uuid(FILE_A)),
                        ]),
                    )]),
                )]),
            )]),
        ),
        (
            Value::kw("media"),
            Value::map([(
                Value::Uuid(media),
                Value::map([
                    (Value::kw("id"), Value::Uuid(media)),
                    (Value::kw("name"), Value::str("photo.png")),
                ]),
            )]),
        ),
        (
            Value::kw("colors"),
            Value::map([(
                Value::Uuid(color_id),
                Value::map([(
                    Value::kw("image"),
                    Value::map([(Value::kw("id"), Value::Uuid(media))]),
                )]),
            )]),
        ),
        (
            Value::kw("recent-colors"),
            Value::vector([Value::str("#ffffff")]),
        ),
    ])
}

fn duplicate_media_row(id: Uuid) -> FileMediaObjectRow {
    FileMediaObjectRow {
        id,
        file_id: FILE_A,
        created_at_ms: NOW - 5_000,
        deleted_at_ms: None,
        name: "photo.png".to_owned(),
        width: 640,
        height: 480,
        mtype: "image/png".to_owned(),
        is_local: false,
        media_id: Uuid::from_u128(310),
        thumbnail_id: Some(Uuid::from_u128(311)),
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one end-to-end copy assertion")]
async fn duplicate_file_copies_the_data_and_remaps_media() {
    let media = Uuid::from_u128(300);
    let mut files = Files::editor();
    let mut row = bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&duplicate_file_data(media))),
    );
    row.metadata = r#"{"generated-by":"rust","storage-ref-id":"stale"}"#.to_owned();
    files.bundle = Some(row);
    files
        .media_objects
        .insert(media, duplicate_media_row(media));
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/duplicate-file",
            Some(&cookie),
            duplicate_file_params(Some("Landing Copy")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let summary = body(response).await;
    let new_id = summary
        .get_kw("id")
        .and_then(Value::as_uuid)
        .expect("new id");
    assert_ne!(new_id, FILE_A);
    assert_eq!(
        summary.get_kw("name").and_then(Value::as_str),
        Some("Landing Copy")
    );
    assert_eq!(
        summary.get_kw("project-id").and_then(Value::as_uuid),
        Some(SOURCE_PROJECT)
    );

    let calls = files.calls();
    let Some(Call::DuplicateFile {
        id,
        source_id,
        name,
        media: media_count,
        migrations,
        metadata,
        data,
        ..
    }) = calls.first()
    else {
        panic!("expected duplicate call: {calls:?}");
    };
    assert_eq!(*id, new_id);
    assert_eq!(*source_id, FILE_A);
    assert_eq!(name, "Landing Copy");
    assert_eq!(*media_count, 1);
    assert_eq!(migrations.len(), AVAILABLE_MIGRATIONS.len());
    assert!(metadata.contains("generated-by"));
    assert!(!metadata.contains("storage-ref-id"));
    let copied = fdata::decode(data, &fdata::Limits::default()).expect("copied blob");
    assert_eq!(copied.get_kw("id").and_then(Value::as_uuid), Some(new_id));
    assert!(copied.get_kw("recent-colors").is_none());
    let media_map = copied
        .get_kw("media")
        .and_then(Value::as_map)
        .expect("media");
    assert_eq!(media_map.len(), 1);
    let (new_media_key, entry) = media_map.iter().next().expect("media entry");
    let new_media = new_media_key.as_uuid().expect("uuid key");
    assert_ne!(new_media, media);
    assert_eq!(entry.get_kw("id").and_then(Value::as_uuid), Some(new_media));

    let pages = copied
        .get_kw("pages-index")
        .and_then(Value::as_map)
        .expect("pages");
    let objects = pages
        .values()
        .next()
        .and_then(|page| page.get_kw("objects"))
        .and_then(Value::as_map)
        .expect("objects");
    let shape = objects.values().next().expect("shape");
    assert_eq!(
        shape
            .get_kw("fill-image")
            .and_then(Value::as_map)
            .and_then(|image| image.get_kw("id"))
            .and_then(Value::as_uuid),
        Some(new_media)
    );
    assert_eq!(
        shape.get_kw("component-file").and_then(Value::as_uuid),
        Some(new_id)
    );
    let colors = copied
        .get_kw("colors")
        .and_then(Value::as_map)
        .expect("colors");
    let color = colors.values().next().expect("color");
    assert_eq!(
        color
            .get_kw("image")
            .and_then(Value::as_map)
            .and_then(|image| image.get_kw("id"))
            .and_then(Value::as_uuid),
        Some(new_media)
    );
}

#[tokio::test]
async fn duplicate_file_shards_pointer_maps_into_fragments() {
    let page = Uuid::from_u128(401);
    let component = Uuid::from_u128(402);
    let data = Value::map([
        (Value::kw("id"), Value::Uuid(FILE_A)),
        (Value::kw("pages"), Value::vector([Value::Uuid(page)])),
        (
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page),
                Value::map([
                    (Value::kw("id"), Value::Uuid(page)),
                    (Value::kw("objects"), Value::map([])),
                ]),
            )]),
        ),
        (
            Value::kw("components"),
            Value::map([(
                Value::Uuid(component),
                Value::map([
                    (Value::kw("id"), Value::Uuid(component)),
                    (Value::kw("marker"), Value::str("components")),
                ]),
            )]),
        ),
    ]);
    let mut files = Files::editor();
    let mut row = bundle_row(FileDataBackend::Db, Some(blob_value(&data)));
    row.features.push("fdata/pointer-map".to_owned());
    files.bundle = Some(row);
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/duplicate-file",
            Some(&cookie),
            duplicate_file_params(None),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let calls = files.calls();
    let Some(Call::DuplicateFile {
        data, fragments, ..
    }) = calls.first()
    else {
        panic!("expected duplicate call: {calls:?}");
    };
    let copied = fdata::decode(data, &fdata::Limits::default()).expect("copied blob");
    let page_stub = copied
        .get_kw("pages-index")
        .and_then(Value::as_map)
        .and_then(|pages| pages.values().next())
        .expect("page stub");
    let Value::Pointer {
        id: page_pointer, ..
    } = page_stub
    else {
        panic!("expected a page pointer: {page_stub:?}");
    };
    let page_pointer = page_pointer.as_uuid().expect("pointer uuid");
    let component_stub = copied.get_kw("components").expect("components stub");
    let Value::Pointer {
        id: component_pointer,
        ..
    } = component_stub
    else {
        panic!("expected a components pointer: {component_stub:?}");
    };
    let component_pointer = component_pointer.as_uuid().expect("pointer uuid");

    assert_eq!(fragments.len(), 2);
    assert_ne!(page_pointer, component_pointer);
    let mut seen_page = false;
    let mut seen_components = false;
    for (fragment_id, blob) in fragments {
        let decoded = fdata::decode(blob, &fdata::Limits::default()).expect("fragment blob");
        if *fragment_id == page_pointer {
            assert_eq!(decoded.get_kw("id").and_then(Value::as_uuid), Some(page));
            assert!(decoded.get_kw("objects").is_some());
            seen_page = true;
        }
        if *fragment_id == component_pointer {
            let entry = decoded
                .as_map()
                .and_then(|map| map.get(&Value::Uuid(component)))
                .expect("component entry");
            assert_eq!(
                entry.get_kw("marker").and_then(Value::as_str),
                Some("components")
            );
            seen_components = true;
        }
    }
    assert!(seen_page && seen_components);
}

#[tokio::test]
async fn duplicate_file_migrates_an_outdated_source() {
    let page = Uuid::from_u128(0x50a9f);
    let data = Value::map([
        (Value::kw("version"), Value::Integer(10)),
        (Value::kw("pages"), Value::vector([Value::Uuid(page)])),
        (
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page),
                Value::map([
                    (Value::kw("id"), Value::Uuid(page)),
                    (Value::kw("name"), Value::str("Page")),
                    (Value::kw("objects"), Value::map([])),
                ]),
            )]),
        ),
    ]);
    let mut files = Files::editor();
    let mut row = bundle_row(FileDataBackend::Db, Some(blob_value(&data)));
    row.version = Some(10);
    row.migrations = Vec::new();
    files.bundle = Some(row);
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/duplicate-file",
            Some(&cookie),
            duplicate_file_params(Some("Landing Copy")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let summary = body(response).await;
    let new_id = summary
        .get_kw("id")
        .and_then(Value::as_uuid)
        .expect("new id");

    let calls = files.calls();
    let Some(Call::DuplicateFile {
        version,
        migrations,
        data,
        ..
    }) = calls.first()
    else {
        panic!("expected duplicate call: {calls:?}");
    };
    assert_eq!(
        *version,
        Some(i32::try_from(FILE_VERSION).expect("version"))
    );
    assert_eq!(migrations.len(), AVAILABLE_MIGRATIONS.len());
    assert!(migrations
        .iter()
        .any(|name| name == "0030-remove-stroke-per-side-attr"));

    let copied = fdata::decode(data, &fdata::Limits::default()).expect("copied blob");
    assert_eq!(copied.get_kw("id").and_then(Value::as_uuid), Some(new_id));
    assert!(copied.get_kw("version").is_none());
}

#[tokio::test]
async fn duplicate_file_needs_edition_rights_on_the_project() {
    let mut projects = Projects::same_team();
    projects.source_flags = Some(RoleFlags::default());
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&duplicate_file_data(Uuid::from_u128(300)))),
    ));
    let router = app(files.clone(), projects);
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/duplicate-file",
            Some(&cookie),
            duplicate_file_params(Some("Landing Copy")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn duplicate_file_rejects_a_name_over_250_characters() {
    let router = app(Files::editor(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let name = "a".repeat(FILE_NAME_MAX + 1);

    let response = send(
        &router,
        post(
            "/api/main/methods/duplicate-file",
            Some(&cookie),
            duplicate_file_params(Some(&name)),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
}

#[tokio::test]
async fn duplicate_file_hides_a_missing_source() {
    let router = app(Files::editor(), Projects::same_team());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/duplicate-file",
            Some(&cookie),
            duplicate_file_params(Some("Landing Copy")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

fn duplicate_project_params(name: Option<&str>) -> Value {
    let mut entries = vec![(Value::kw("project-id"), Value::Uuid(SOURCE_PROJECT))];
    if let Some(name) = name {
        entries.push((Value::kw("name"), Value::str(name)));
    }
    Value::map(entries)
}

/// One editable source project with a single shared file in it.
fn project_fixture() -> Projects {
    let mut projects = Projects::same_team();
    projects.detail = Some(ProjectDetail {
        id: SOURCE_PROJECT,
        team_id: TEAM,
        name: "Landing".to_owned(),
        is_default: false,
        created_at_ms: NOW - 9_000,
        modified_at_ms: NOW - 8_000,
        deleted_at_ms: None,
    });
    projects.file_rows = vec![ProjectFileRow {
        id: FILE_A,
        project_id: SOURCE_PROJECT,
        team_id: TEAM,
        name: "Landing".to_owned(),
        revn: 7,
        vern: 3,
        is_shared: true,
        thumbnail_id: None,
        created_at_ms: NOW - 2_000,
        modified_at_ms: NOW - 1_000,
    }];
    projects
}

#[tokio::test]
async fn duplicate_project_copies_every_file_and_keeps_shared() {
    let media = Uuid::from_u128(300);
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&duplicate_file_data(media))),
    ));
    files
        .media_objects
        .insert(media, duplicate_media_row(media));
    let projects = project_fixture();
    let router = app(files.clone(), projects.clone());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/duplicate-project",
            Some(&cookie),
            duplicate_project_params(Some("Landing Copy")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let summary = body(response).await;
    assert_eq!(
        summary.get_kw("id").and_then(Value::as_uuid),
        Some(Uuid::from_u128(4_242))
    );
    assert_eq!(
        summary.get_kw("team-id").and_then(Value::as_uuid),
        Some(TEAM)
    );
    assert_eq!(
        summary.get_kw("name").and_then(Value::as_str),
        Some("Landing Copy")
    );

    let calls = projects.duplicate_calls();
    assert_eq!(calls.len(), 1);
    let copy = &calls[0];
    assert_eq!(copy.team_id, TEAM);
    assert_eq!(copy.name, "Landing Copy");
    assert!(!copy.is_default);
    assert_eq!(copy.profile_id, PROFILE);
    assert_eq!(copy.now_ms, NOW);
    assert_eq!(copy.files.len(), 1);
    let file = &copy.files[0];
    assert_eq!(file.name, "Landing");
    assert!(file.is_shared, "a project copy keeps the shared flag");
    assert_eq!(file.project_id, SOURCE_PROJECT, "the store remaps it");
    let copied = fdata::decode(&file.data, &fdata::Limits::default()).expect("copied blob");
    assert_eq!(copied.get_kw("id").and_then(Value::as_uuid), Some(file.id));
}

#[tokio::test]
async fn duplicate_project_relinks_references_between_copied_files() {
    let mut files = Files::editor();
    files.extra_bundles.insert(
        FILE_A,
        bundle_row_for(
            FILE_A,
            "Landing",
            FileDataBackend::Db,
            Some(blob_value(&cross_file_data(FILE_B))),
        ),
    );
    files.extra_bundles.insert(
        FILE_B,
        bundle_row_for(
            FILE_B,
            "Library",
            FileDataBackend::Db,
            Some(blob_value(&Value::map([(
                Value::kw("id"),
                Value::Uuid(FILE_B),
            )]))),
        ),
    );
    let mut projects = project_fixture();
    projects.file_rows.push(ProjectFileRow {
        id: FILE_B,
        project_id: SOURCE_PROJECT,
        team_id: TEAM,
        name: "Library".to_owned(),
        revn: 1,
        vern: 1,
        is_shared: true,
        thumbnail_id: None,
        created_at_ms: NOW - 2_000,
        modified_at_ms: NOW - 1_000,
    });
    let router = app(files, projects.clone());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/duplicate-project",
            Some(&cookie),
            duplicate_project_params(None),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let calls = projects.duplicate_calls();
    assert_eq!(calls.len(), 1);
    let copies = &calls[0].files;
    assert_eq!(copies.len(), 2);
    let copy_a = &copies[0];
    let copy_b = &copies[1];
    assert_ne!(copy_a.id, FILE_A);
    assert_ne!(copy_b.id, FILE_B);

    let data = fdata::decode(&copy_a.data, &fdata::Limits::default()).expect("copied blob");
    assert_eq!(data.get_kw("id").and_then(Value::as_uuid), Some(copy_a.id));
    let page = data
        .get_kw("pages-index")
        .and_then(Value::as_map)
        .and_then(|pages| pages.values().next())
        .expect("page");
    let object = page
        .get_kw("objects")
        .and_then(Value::as_map)
        .and_then(|objects| objects.values().next())
        .expect("shape");
    assert_eq!(
        object.get_kw("component-file").and_then(Value::as_uuid),
        Some(copy_b.id),
        "a reference to the sibling file must follow the copy"
    );
}

#[tokio::test]
async fn duplicate_project_remaps_library_relations() {
    let mut files = Files::editor();
    files.extra_bundles.insert(
        FILE_A,
        bundle_row_for(
            FILE_A,
            "Landing",
            FileDataBackend::Db,
            Some(blob_value(&cross_file_data(FILE_B))),
        ),
    );
    files.extra_bundles.insert(
        FILE_B,
        bundle_row_for(
            FILE_B,
            "Library",
            FileDataBackend::Db,
            Some(blob_value(&Value::map([(
                Value::kw("id"),
                Value::Uuid(FILE_B),
            )]))),
        ),
    );
    files.library_relations.insert(
        FILE_A,
        vec![FileLibraryRelation {
            library_file_id: FILE_B,
            synced_at_ms: Some(NOW - 500),
        }],
    );
    let mut projects = project_fixture();
    projects.file_rows.push(ProjectFileRow {
        id: FILE_B,
        project_id: SOURCE_PROJECT,
        team_id: TEAM,
        name: "Library".to_owned(),
        revn: 1,
        vern: 1,
        is_shared: true,
        thumbnail_id: None,
        created_at_ms: NOW - 2_000,
        modified_at_ms: NOW - 1_000,
    });
    let router = app(files, projects.clone());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/duplicate-project",
            Some(&cookie),
            duplicate_project_params(None),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let calls = projects.duplicate_calls();
    let copies = &calls[0].files;
    assert_eq!(
        copies[0].libraries,
        vec![FileLibraryRelation {
            library_file_id: copies[1].id,
            synced_at_ms: Some(NOW - 500),
        }],
        "the library edge must point at the duplicated sibling"
    );
    assert!(copies[1].libraries.is_empty());
}

#[tokio::test]
async fn duplicate_project_defaults_to_the_source_name() {
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&duplicate_file_data(Uuid::from_u128(300)))),
    ));
    let projects = project_fixture();
    let router = app(files, projects.clone());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/duplicate-project",
            Some(&cookie),
            duplicate_project_params(None),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("name").and_then(Value::as_str),
        Some("Landing")
    );
    assert_eq!(projects.duplicate_calls()[0].name, "Landing");
}

#[tokio::test]
async fn duplicate_project_needs_team_edition_rights() {
    let mut projects = project_fixture();
    projects.team_flags = Some(RoleFlags::default());
    let router = app(Files::editor(), projects.clone());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/duplicate-project",
            Some(&cookie),
            duplicate_project_params(None),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(projects.duplicate_calls().is_empty());
}

#[tokio::test]
async fn duplicate_project_rejects_a_name_over_250_characters() {
    let router = app(Files::editor(), project_fixture());
    let cookie = login_cookie(&router).await;
    let name = "a".repeat(rpc::commands::projects::PROJECT_NAME_MAX + 1);

    let response = send(
        &router,
        post(
            "/api/main/methods/duplicate-project",
            Some(&cookie),
            duplicate_project_params(Some(&name)),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
}

#[tokio::test]
async fn get_file_info_is_public() {
    let router = app(Files::editor(), Projects::same_team());
    let uri = format!("/api/main/methods/get-file-info?id={FILE_A}");
    let response = send(&router, get(&uri, None)).await;
    assert_eq!(response.status(), StatusCode::OK);

    let info = body(response).await;
    assert_eq!(info.get_kw("id").and_then(Value::as_uuid), Some(FILE_A));
    assert_eq!(info.get_kw("deleted-at"), Some(&Value::Nil));
}

#[tokio::test]
async fn get_file_info_hides_a_missing_file() {
    let router = app(Files::editor(), Projects::same_team());
    let uri = format!("/api/main/methods/get-file-info?id={}", Uuid::from_u128(99));
    let response = send(&router, get(&uri, None)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn get_team_deleted_files_returns_the_trash_rows_for_a_reader() {
    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    files.trash_rows = vec![DeletedFileRow {
        id: FILE_A,
        revn: 12,
        vern: 3,
        project_id: SOURCE_PROJECT,
        created_at_ms: NOW - 10_000,
        modified_at_ms: NOW - 1_000,
        name: "Trashed".to_owned(),
        will_be_deleted_at_ms: Some(NOW + 7 * DAY_MS),
        thumbnail_id: Some(Uuid::from_u128(30)),
        row_num: 1,
        team_id: TEAM,
    }];
    let mut projects = Projects::same_team();
    projects.team_flags = Some(RoleFlags::default());
    let router = app(files.clone(), projects);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-team-deleted-files",
            Some(&cookie),
            Value::map([(Value::kw("team-id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows = body(response).await;
    let Value::List(rows) = rows else {
        panic!("expected a vector");
    };
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.get_kw("id").and_then(Value::as_uuid), Some(FILE_A));
    assert_eq!(row.get_kw("revn").and_then(Value::as_i64), Some(12));
    assert_eq!(row.get_kw("vern").and_then(Value::as_i64), Some(3));
    assert_eq!(row.get_kw("row-num").and_then(Value::as_i64), Some(1));
    assert_eq!(
        row.get_kw("will-be-deleted-at").and_then(Value::as_i64),
        Some(NOW + 7 * DAY_MS)
    );
    assert_eq!(
        files.calls(),
        vec![Call::DeletedFiles {
            team_id: TEAM,
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn get_team_deleted_files_hides_a_foreign_team() {
    let mut projects = Projects::same_team();
    projects.team_flags = None;
    let files = Files::editor();
    let router = app(files.clone(), projects);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-team-deleted-files",
            Some(&cookie),
            Value::map([(Value::kw("team-id"), Value::Uuid(OTHER_TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn permanently_delete_team_files_streams_progress_and_the_end_set() {
    let mut files = Files::editor();
    files.deleted_candidates = vec![FILE_A, FILE_B];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/permanently-delete-team-files",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("ids"), id_set(&[FILE_B, FILE_A])),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let events = sse(response).await;
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].0, "progress");
    assert_eq!(
        events[0].1.get_kw("file-id").and_then(Value::as_uuid),
        Some(FILE_A)
    );
    assert_eq!(events[0].1.get_kw("index").and_then(Value::as_i64), Some(1));
    assert_eq!(events[0].1.get_kw("total").and_then(Value::as_i64), Some(2));
    assert_eq!(events[1].0, "progress");
    assert_eq!(
        events[1].1.get_kw("file-id").and_then(Value::as_uuid),
        Some(FILE_B)
    );
    assert_eq!(events[2].0, "end");
    assert_eq!(
        events[2].1,
        Value::Set([FILE_A, FILE_B].into_iter().map(Value::Uuid).collect())
    );
    assert_eq!(
        files.calls(),
        vec![Call::PermanentlyDelete {
            team_id: TEAM,
            ids: vec![FILE_A, FILE_B],
            request_at_ms: NOW,
            queue: format!("{TENANT}:default"),
        }]
    );
}

#[tokio::test]
async fn permanently_delete_team_files_needs_edition_rights() {
    let mut projects = Projects::same_team();
    projects.team_flags = Some(RoleFlags::default());
    let files = Files::editor();
    let router = app(files.clone(), projects);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/permanently-delete-team-files",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("ids"), id_set(&[FILE_A])),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn restore_deleted_team_files_uses_the_request_size_for_progress() {
    let mut files = Files::editor();
    files.restored = vec![FILE_A];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/restore-deleted-team-files",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("ids"), id_set(&[FILE_A, FILE_B])),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let events = sse(response).await;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].1.get_kw("total").and_then(Value::as_i64), Some(2));
    assert_eq!(events[1].0, "end");
    assert_eq!(
        events[1].1,
        Value::Set([FILE_A].into_iter().map(Value::Uuid).collect())
    );
    assert_eq!(
        files.calls(),
        vec![Call::Restore {
            team_id: TEAM,
            ids: vec![FILE_A, FILE_B],
        }]
    );
}

#[tokio::test]
async fn trash_commands_require_a_session() {
    let files = Files::editor();
    let router = app(files.clone(), Projects::same_team());
    for (uri, params) in [
        (
            "/api/main/methods/get-team-deleted-files",
            Value::map([(Value::kw("team-id"), Value::Uuid(TEAM))]),
        ),
        (
            "/api/main/methods/restore-deleted-team-files",
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("ids"), id_set(&[FILE_A])),
            ]),
        ),
        (
            "/api/main/methods/duplicate-file",
            Value::map([(Value::kw("file-id"), Value::Uuid(FILE_A))]),
        ),
    ] {
        let response = send(&router, post(uri, None, params)).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(code(&body(response).await), Some("authentication-required"));
    }
    assert!(files.calls().is_empty());
}

/// A v1 blob: Transit JSON through an LZ4 block that only emits literals.
fn blob_v1(json: &str) -> Vec<u8> {
    wrap_v1(json.as_bytes())
}

/// A v1 blob built from a value the transit writer encodes.
fn blob_value(value: &Value) -> Vec<u8> {
    let text = transit::encode(value);
    wrap_v1(text.as_bytes())
}

fn wrap_v1(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&1i16.to_be_bytes());
    out.extend_from_slice(&i32::try_from(bytes.len()).expect("len").to_be_bytes());
    if bytes.len() < 15 {
        out.push(u8::try_from(bytes.len()).expect("small") << 4);
    } else {
        out.push(0xF0);
        let mut rest = bytes.len() - 15;
        while rest >= 255 {
            out.push(255);
            rest -= 255;
        }
        out.push(u8::try_from(rest).expect("small"));
    }
    out.extend_from_slice(bytes);
    out
}

fn cross_file_data(component_file: Uuid) -> Value {
    let page_id = Uuid::from_u128(321);
    let shape_id = Uuid::from_u128(322);
    Value::map([
        (Value::kw("id"), Value::Uuid(FILE_A)),
        (
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page_id),
                Value::map([(
                    Value::kw("objects"),
                    Value::map([(
                        Value::Uuid(shape_id),
                        Value::map([
                            (Value::kw("type"), Value::kw("rect")),
                            (Value::kw("component-file"), Value::Uuid(component_file)),
                        ]),
                    )]),
                )]),
            )]),
        ),
    ])
}

fn bundle_row(backend: FileDataBackend, data: Option<Vec<u8>>) -> FileBundleRow {
    FileBundleRow {
        id: FILE_A,
        project_id: SOURCE_PROJECT,
        team_id: TEAM,
        created_at_ms: NOW - 2_000,
        modified_at_ms: NOW - 1_000,
        deleted_at_ms: None,
        name: "Landing".to_owned(),
        is_shared: true,
        has_media_trimmed: false,
        revn: 7,
        vern: 3,
        version: Some(67),
        ignore_sync_until_ms: None,
        comment_thread_seqn: 2,
        features: vec!["components/v2".to_owned(), "components/v2".to_owned()],
        migrations: AVAILABLE_MIGRATIONS
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
        team_features: vec!["components/v2".to_owned()],
        backend,
        metadata: "{}".to_owned(),
        data,
        storage_ref_id: None,
    }
}

fn bundle_row_for(
    id: Uuid,
    name: &str,
    backend: FileDataBackend,
    data: Option<Vec<u8>>,
) -> FileBundleRow {
    let mut row = bundle_row(backend, data);
    row.id = id;
    name.clone_into(&mut row.name);
    row
}

fn get_file_params() -> Value {
    get_file_params_with_features(&["fdata/pointer-map", "components/v2"])
}

fn get_file_params_with_features(features: &[&str]) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(FILE_A)),
        (
            Value::kw("features"),
            Value::Set(features.iter().copied().map(Value::str).collect()),
        ),
    ])
}

fn feature_set(features: &[&str]) -> BTreeSet<String> {
    features
        .iter()
        .map(|feature| (*feature).to_owned())
        .collect()
}

fn shape(shape_type: &str) -> Value {
    Value::map([(Value::kw("type"), Value::kw(shape_type))])
}

fn resource_map(ids: &[u128]) -> Value {
    Value::map(
        ids.iter()
            .map(|id| (Value::Uuid(Uuid::from_u128(*id)), Value::map([]))),
    )
}

fn named_asset(name: &str) -> Value {
    Value::map([(Value::kw("name"), Value::str(name))])
}

fn stats_files() -> Files {
    let fragment = Uuid::from_u128(180);
    let page_a = Uuid::from_u128(181);
    let page_b = Uuid::from_u128(182);
    let pages = Value::map([
        (
            Value::Uuid(page_a),
            Value::map([(
                Value::kw("objects"),
                Value::ObjectsMap(
                    [
                        (Value::Uuid(Uuid::nil()), shape("frame")),
                        (Value::Uuid(Uuid::from_u128(183)), shape("rect")),
                        (Value::Uuid(Uuid::from_u128(184)), shape("frame")),
                    ]
                    .into_iter()
                    .collect(),
                ),
            )]),
        ),
        (
            Value::Uuid(page_b),
            Value::map([(
                Value::kw("objects"),
                Value::map([(Value::Uuid(Uuid::from_u128(191)), shape("frame"))]),
            )]),
        ),
    ]);
    let data = Value::map([
        (
            Value::kw("pages-index"),
            Value::Pointer {
                id: Box::new(Value::Uuid(fragment)),
                meta: None,
            },
        ),
        (Value::kw("components"), resource_map(&[185, 186])),
        (Value::kw("deleted-components"), resource_map(&[187])),
        (Value::kw("colors"), resource_map(&[188, 189])),
        (Value::kw("typographies"), resource_map(&[190])),
    ]);

    let mut files = Files::editor();
    files.library_counts = FileLibraryCounts {
        library_count: 4,
        referenced_by_count: 5,
    };
    files.bundle = Some(bundle_row(FileDataBackend::Db, Some(blob_value(&data))));
    files.extra_fragments = Arc::new(BTreeMap::from([(
        (FILE_A, fragment),
        FileFragmentRow {
            id: fragment,
            file_id: FILE_A,
            created_at_ms: NOW - 500,
            backend: FileDataBackend::Db,
            data: Some(blob_value(&pages)),
            storage_ref_id: None,
        },
    )]));
    files
}

fn summary_files() -> Files {
    let page = Uuid::from_u128(200);
    let main = Uuid::from_u128(201);
    let child = Uuid::from_u128(202);
    let component = Uuid::from_u128(203);
    let token_set = Value::tagged(
        "penpot/token-set",
        Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(204))),
            (
                Value::kw("tokens"),
                Value::map([
                    (Value::str("primary"), Value::map([])),
                    (Value::str("secondary"), Value::map([])),
                ]),
            ),
        ]),
    );
    let data = Value::map([
        (
            Value::kw("components"),
            Value::map([(
                Value::Uuid(component),
                Value::map([
                    (Value::kw("id"), Value::Uuid(component)),
                    (Value::kw("name"), Value::str("Alpha")),
                    (Value::kw("main-instance-page"), Value::Uuid(page)),
                    (Value::kw("main-instance-id"), Value::Uuid(main)),
                ]),
            )]),
        ),
        (
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page),
                Value::map([(
                    Value::kw("objects"),
                    Value::map([
                        (
                            Value::Uuid(main),
                            Value::map([(
                                Value::kw("shapes"),
                                Value::vector([Value::Uuid(child)]),
                            )]),
                        ),
                        (Value::Uuid(child), Value::map([])),
                    ]),
                )]),
            )]),
        ),
        (
            Value::kw("colors"),
            Value::map([
                (Value::Uuid(Uuid::from_u128(205)), named_asset("Zulu")),
                (Value::Uuid(Uuid::from_u128(206)), named_asset("Alpha")),
            ]),
        ),
        (
            Value::kw("typographies"),
            Value::map([(Value::Uuid(Uuid::from_u128(207)), named_asset("Body"))]),
        ),
        (
            Value::kw("tokens-lib"),
            Value::tagged(
                "penpot/tokens-lib",
                Value::map([(
                    Value::kw("sets"),
                    Value::map([(Value::str("S-base"), token_set)]),
                )]),
            ),
        ),
    ]);
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(FileDataBackend::Db, Some(blob_value(&data))));
    files
}

#[tokio::test]
async fn get_file_requires_a_session() {
    let files = Files::editor();
    let router = app(files, Projects::same_team());
    let response = send(
        &router,
        post("/api/main/methods/get-file", None, get_file_params()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(code(&body(response).await), Some("authentication-required"));
}

#[tokio::test]
async fn get_file_stats_counts_the_realized_file_and_library_links() {
    let router = app(stats_files(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-stats",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let stats = body(response).await;
    assert_eq!(
        stats.get_kw("file-id").and_then(Value::as_uuid),
        Some(FILE_A)
    );
    assert_eq!(stats.get_kw("page-count").and_then(Value::as_i64), Some(2));
    assert_eq!(
        stats.get_kw("component-count").and_then(Value::as_i64),
        Some(2)
    );
    assert_eq!(
        stats
            .get_kw("deleted-component-count")
            .and_then(Value::as_i64),
        Some(1)
    );
    assert_eq!(stats.get_kw("color-count").and_then(Value::as_i64), Some(2));
    assert_eq!(
        stats.get_kw("typography-count").and_then(Value::as_i64),
        Some(1)
    );
    assert_eq!(
        stats.get_kw("library-count").and_then(Value::as_i64),
        Some(4)
    );
    assert_eq!(
        stats.get_kw("referenced-by-count").and_then(Value::as_i64),
        Some(5)
    );
    assert_eq!(stats.get_kw("revn").and_then(Value::as_i64), Some(7));
    assert_eq!(
        stats.get_kw("updated-at").and_then(Value::as_i64),
        Some(NOW - 1_000)
    );

    let shape_counts = stats
        .get_kw("shape-counts")
        .and_then(Value::as_map)
        .expect("shape counts");
    assert_eq!(
        shape_counts.get_kw("total").and_then(Value::as_i64),
        Some(3)
    );
    let by_type = shape_counts
        .get_kw("by-type")
        .and_then(Value::as_map)
        .expect("shape types");
    assert_eq!(
        by_type.get(&Value::kw("rect")).and_then(Value::as_i64),
        Some(1)
    );
    assert_eq!(
        by_type.get(&Value::kw("frame")).and_then(Value::as_i64),
        Some(2)
    );
}

#[tokio::test]
async fn get_file_stats_migrates_an_outdated_file_on_read() {
    let mut files = Files::editor();
    let page = Uuid::from_u128(0x50a9e);
    let data = Value::map([
        (Value::kw("version"), Value::Integer(10)),
        (Value::kw("pages"), Value::vector([Value::Uuid(page)])),
        (
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page),
                Value::map([
                    (Value::kw("id"), Value::Uuid(page)),
                    (Value::kw("name"), Value::str("Page")),
                    (
                        Value::kw("objects"),
                        Value::map([(
                            Value::Uuid(Uuid::from_u128(0x50a9f)),
                            Value::map([
                                (Value::kw("id"), Value::Uuid(Uuid::from_u128(0x50a9f))),
                                (Value::kw("type"), Value::kw("rect")),
                            ]),
                        )]),
                    ),
                ]),
            )]),
        ),
    ]);
    let mut row = bundle_row(FileDataBackend::Db, Some(blob_value(&data)));
    row.version = Some(10);
    row.migrations = Vec::new();
    files.bundle = Some(row);
    let calls = files.calls.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-stats",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    let http_status = response.status();
    let stats = body(response).await;
    assert_eq!(http_status, StatusCode::OK, "{stats:?}");
    assert_eq!(stats.get_kw("page-count").and_then(Value::as_i64), Some(1));
    let shape_counts = stats
        .get_kw("shape-counts")
        .and_then(Value::as_map)
        .expect("shape counts");
    assert_eq!(
        shape_counts.get_kw("total").and_then(Value::as_i64),
        Some(1)
    );
    let calls = calls.lock().expect("calls");
    assert_eq!(calls.len(), 1, "{calls:?}");
    let Call::PersistReadMigration {
        file_id,
        version,
        migrations,
        ..
    } = &calls[0]
    else {
        panic!("expected a read-migration write, got {:?}", calls[0]);
    };
    assert_eq!(*file_id, FILE_A);
    assert_eq!(*version, i32::try_from(FILE_VERSION).expect("version fits"));
    assert_eq!(migrations.len(), AVAILABLE_MIGRATIONS.len());
}

#[tokio::test]
async fn get_file_stats_does_not_persist_a_current_file() {
    let files = stats_files();
    let calls = files.calls.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-stats",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(calls.lock().expect("calls").is_empty());
}

#[tokio::test]
async fn get_file_stats_requires_a_session_and_hides_a_foreign_file() {
    let mut files = Files::editor();
    let router = app(files.clone(), Projects::same_team());
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-stats",
            None,
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    files.permissions = None;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-stats",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn get_file_summary_answers_the_library_sample() {
    let router = app(summary_files(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-summary",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let summary = body(response).await;
    assert_eq!(
        summary.get_kw("name").and_then(Value::as_str),
        Some("Landing")
    );
    let components = summary
        .get_kw("components")
        .and_then(Value::as_map)
        .expect("components");
    assert_eq!(components.get_kw("count").and_then(Value::as_i64), Some(1));
    let sample = components
        .get_kw("sample")
        .and_then(Value::items)
        .expect("component sample");
    assert_eq!(sample.len(), 1);
    let objects = sample[0]
        .get_kw("objects")
        .and_then(Value::as_map)
        .expect("loaded objects");
    assert_eq!(objects.len(), 2);
    assert_eq!(
        summary
            .get_kw("colors")
            .and_then(|colors| colors.get_kw("count"))
            .and_then(Value::as_i64),
        Some(2)
    );
    assert_eq!(
        summary.get_kw("tokens-count").and_then(Value::as_i64),
        Some(2)
    );
    assert_eq!(
        summary.get_kw("token-sets-count").and_then(Value::as_i64),
        Some(1)
    );
}

#[tokio::test]
async fn get_file_summary_migrates_an_outdated_file_on_read() {
    let mut files = Files::editor();
    let page = Uuid::from_u128(0x50a9e);
    let component = Uuid::from_u128(0x50a9d);
    let data = Value::map([
        (Value::kw("version"), Value::Integer(10)),
        (
            Value::kw("components"),
            Value::map([(
                Value::Uuid(component),
                Value::map([
                    (Value::kw("id"), Value::Uuid(component)),
                    (Value::kw("name"), Value::str("Alpha")),
                    (Value::kw("main-instance-page"), Value::Uuid(page)),
                    (
                        Value::kw("main-instance-id"),
                        Value::Uuid(Uuid::from_u128(0x50a9c)),
                    ),
                ]),
            )]),
        ),
        (Value::kw("pages"), Value::vector([Value::Uuid(page)])),
        (
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page),
                Value::map([
                    (Value::kw("id"), Value::Uuid(page)),
                    (Value::kw("objects"), Value::map([])),
                ]),
            )]),
        ),
    ]);
    let mut row = bundle_row(FileDataBackend::Db, Some(blob_value(&data)));
    row.version = Some(10);
    row.migrations = Vec::new();
    files.bundle = Some(row);
    let calls = files.calls.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-summary",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    let http_status = response.status();
    let summary = body(response).await;
    assert_eq!(http_status, StatusCode::OK, "{summary:?}");
    let components = summary
        .get_kw("components")
        .and_then(Value::as_map)
        .expect("components");
    assert_eq!(components.get_kw("count").and_then(Value::as_i64), Some(1));
    let calls = calls.lock().expect("calls");
    assert_eq!(calls.len(), 1, "{calls:?}");
    let Call::PersistReadMigration {
        file_id,
        version,
        migrations,
        ..
    } = &calls[0]
    else {
        panic!("expected a read-migration write, got {:?}", calls[0]);
    };
    assert_eq!(*file_id, FILE_A);
    assert_eq!(*version, i32::try_from(FILE_VERSION).expect("version fits"));
    assert_eq!(migrations.len(), AVAILABLE_MIGRATIONS.len());
}

#[tokio::test]
async fn get_file_summary_does_not_persist_a_current_file() {
    let files = summary_files();
    let calls = files.calls.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-summary",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(calls.lock().expect("calls").is_empty());
}

#[tokio::test]
async fn get_file_summary_requires_a_session_and_hides_a_foreign_file() {
    let mut files = Files::editor();
    let router = app(files.clone(), Projects::same_team());
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-summary",
            None,
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    files.permissions = None;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-summary",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn get_file_decodes_the_blob_and_reports_permissions() {
    let mut files = Files::editor();
    let mut bundle = bundle_row(
        FileDataBackend::Db,
        Some(blob_v1(r#"["^ ","~:pages",["~#set",[]]]"#)),
    );
    bundle.version = Some(67);
    bundle.migrations = AVAILABLE_MIGRATIONS
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    files.bundle = Some(bundle);
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let file = body(response).await;
    assert_eq!(file.get_kw("id").and_then(Value::as_uuid), Some(FILE_A));
    assert_eq!(file.get_kw("name").and_then(Value::as_str), Some("Landing"));
    assert_eq!(file.get_kw("revn").and_then(Value::as_i64), Some(7));
    assert_eq!(file.get_kw("vern").and_then(Value::as_i64), Some(3));
    assert_eq!(file.get_kw("version").and_then(Value::as_i64), Some(67));
    let migrations = file
        .get_kw("migrations")
        .and_then(Value::items)
        .expect("migrations");
    assert_eq!(migrations.len(), AVAILABLE_MIGRATIONS.len());
    assert!(migrations
        .iter()
        .any(|value| value.as_str() == Some("0030-remove-stroke-per-side-attr")));
    assert_eq!(
        file.get_kw("comment-thread-seqn").and_then(Value::as_i64),
        Some(2)
    );
    assert_eq!(
        file.get_kw("created-at").and_then(Value::as_i64),
        Some(NOW - 2_000)
    );
    assert_eq!(
        file.get_kw("modified-at").and_then(Value::as_i64),
        Some(NOW - 1_000)
    );
    assert_eq!(file.get_kw("is-shared"), Some(&Value::Bool(true)));
    assert_eq!(
        file.get_kw("project-id").and_then(Value::as_uuid),
        Some(SOURCE_PROJECT)
    );
    let features = file
        .get_kw("features")
        .and_then(Value::items)
        .expect("features");
    assert_eq!(features.len(), 1, "the set deduplicates repeated names");
    assert!(features
        .iter()
        .any(|value| *value == &Value::str("components/v2")));

    let data = file.get_kw("data").and_then(Value::as_map).expect("data");
    let pages = data.get_kw("pages").and_then(Value::items).expect("pages");
    assert!(pages.is_empty());

    let permissions = file
        .get_kw("permissions")
        .and_then(Value::as_map)
        .expect("permissions");
    assert_eq!(
        permissions.get_kw("type").and_then(Value::as_keyword),
        Some("membership")
    );
    assert_eq!(permissions.get_kw("is-owner"), Some(&Value::Bool(true)));
    assert_eq!(permissions.get_kw("is-admin"), Some(&Value::Bool(true)));
    assert_eq!(permissions.get_kw("can-edit"), Some(&Value::Bool(true)));
    assert_eq!(permissions.get_kw("can-read"), Some(&Value::Bool(true)));
    assert_eq!(permissions.get_kw("is-logged"), Some(&Value::Bool(true)));
}

#[tokio::test]
async fn get_file_rejects_a_client_without_a_required_feature() {
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_v1(r#"["^ ","~:pages",["~#set",[]]]"#)),
    ));
    let router = app_with_features(
        files,
        Projects::same_team(),
        None,
        feature_set(&["layout/grid"]),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params_with_features(&["components/v2"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(code(&error), Some("feature-not-supported"));
    assert_eq!(
        error.get_kw("feature").and_then(Value::as_str),
        Some("layout/grid")
    );
}

#[tokio::test]
async fn get_file_migrates_an_outdated_file_on_read() {
    let mut files = Files::editor();
    let page = Uuid::from_u128(0x50a9e);
    let data = Value::map([
        (Value::kw("version"), Value::Integer(10)),
        (Value::kw("pages"), Value::vector([Value::Uuid(page)])),
        (
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page),
                Value::map([
                    (Value::kw("id"), Value::Uuid(page)),
                    (Value::kw("name"), Value::str("Page")),
                    (Value::kw("objects"), Value::map([])),
                ]),
            )]),
        ),
    ]);
    let mut row = bundle_row(FileDataBackend::Db, Some(blob_value(&data)));
    row.version = Some(10);
    row.migrations = Vec::new();
    row.team_features = vec![
        "components/v2".to_owned(),
        "fdata/path-data".to_owned(),
        "fdata/shape-data-type".to_owned(),
    ];
    files.bundle = Some(row);
    let calls = files.calls.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params_with_features(&[
                "fdata/pointer-map",
                "components/v2",
                "fdata/path-data",
                "fdata/shape-data-type",
            ]),
        ),
    )
    .await;
    let status = response.status();
    let file = body(response).await;
    assert_eq!(status, StatusCode::OK, "{file:?}");
    assert_eq!(
        file.get_kw("version").and_then(Value::as_i64),
        Some(FILE_VERSION)
    );
    let migrations = file
        .get_kw("migrations")
        .and_then(Value::items)
        .expect("migrations");
    assert_eq!(migrations.len(), AVAILABLE_MIGRATIONS.len());
    let data = file.get_kw("data").and_then(Value::as_map).expect("data");
    assert_eq!(data.get_kw("id"), Some(&Value::Uuid(FILE_A)));
    let calls = calls.lock().expect("calls");
    assert_eq!(calls.len(), 1, "{calls:?}");
    let Call::PersistReadMigration {
        file_id,
        version,
        migrations,
        features,
    } = &calls[0]
    else {
        panic!("expected a read-migration write, got {:?}", calls[0]);
    };
    assert_eq!(*file_id, FILE_A);
    assert_eq!(*version, i32::try_from(FILE_VERSION).expect("version fits"));
    assert_eq!(migrations.len(), AVAILABLE_MIGRATIONS.len());
    assert!(features.contains(&"components/v2".to_owned()));
}

#[tokio::test]
async fn get_file_does_not_persist_a_current_file() {
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_v1(r#"["^ ","~:pages",["~#set",[]]]"#)),
    ));
    let calls = files.calls.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(calls.lock().expect("calls").is_empty());
}

#[tokio::test]
async fn get_file_allows_a_client_to_omit_frontend_and_backend_only_features() {
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_v1(r#"["^ ","~:pages",["~#set",[]]]"#)),
    ));
    let router = app_with_features(
        files,
        Projects::same_team(),
        None,
        feature_set(&["styles/v2", "fdata/pointer-map"]),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params_with_features(&["components/v2"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let _ = body(response).await;
}

#[tokio::test]
async fn get_file_rejects_a_file_missing_a_migration_feature() {
    let mut files = Files::editor();
    let mut row = bundle_row(
        FileDataBackend::Db,
        Some(blob_v1(r#"["^ ","~:pages",["~#set",[]]]"#)),
    );
    row.features.clear();
    row.team_features = vec!["components/v2".to_owned()];
    files.bundle = Some(row);
    let router = app_with_features(files, Projects::same_team(), None, BTreeSet::new());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params_with_features(&["components/v2"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(code(&error), Some("file-feature-mismatch"));
    assert_eq!(
        error.get_kw("feature").and_then(Value::as_str),
        Some("components/v2")
    );
}

#[tokio::test]
async fn get_file_rejects_components_v1_files() {
    let mut files = Files::editor();
    let mut row = bundle_row(
        FileDataBackend::Db,
        Some(blob_v1(r#"["^ ","~:pages",["~#set",[]]]"#)),
    );
    row.features.clear();
    row.team_features.clear();
    files.bundle = Some(row);
    let router = app_with_features(files, Projects::same_team(), None, BTreeSet::new());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params_with_features(&["components/v2"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("file-in-components-v1"));
}

#[tokio::test]
async fn get_file_rejects_a_file_feature_that_is_not_enabled() {
    let mut files = Files::editor();
    let mut row = bundle_row(
        FileDataBackend::Db,
        Some(blob_v1(r#"["^ ","~:pages",["~#set",[]]]"#)),
    );
    row.features.push("migration/example".to_owned());
    row.team_features = vec!["components/v2".to_owned()];
    files.bundle = Some(row);
    let router = app_with_features(files, Projects::same_team(), None, BTreeSet::new());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params_with_features(&["components/v2"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(code(&error), Some("file-feature-mismatch"));
    assert_eq!(
        error.get_kw("feature").and_then(Value::as_str),
        Some("migration/example")
    );
}

#[tokio::test]
async fn get_file_answers_etag_and_returns_304_for_a_matching_header() {
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_v1(r#"["^ ","~:pages",["~#set",[]]]"#)),
    ));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let etag = response
        .headers()
        .get(header::ETAG)
        .expect("etag header")
        .to_str()
        .expect("etag text")
        .to_owned();
    assert!(etag.starts_with("W/\""));
    let _ = body(response).await;

    let mut request = post(
        "/api/main/methods/get-file",
        Some(&cookie),
        get_file_params(),
    );
    request.headers_mut().insert(
        header::IF_NONE_MATCH,
        etag.parse().expect("if-none-match value"),
    );
    let response = send(&router, request).await;
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        response.headers().get(header::ETAG).expect("etag"),
        etag.as_str()
    );
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    assert!(bytes.is_empty());
}

#[tokio::test]
async fn get_file_hides_a_missing_relation_or_row() {
    let mut files = Files::editor();
    files.permissions = None;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let mut files = Files::editor();
    files.bundle = None;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn get_file_reports_the_storage_backend_restriction() {
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(FileDataBackend::Storage, None));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("file-data-storage-unsupported")
    );
}

#[tokio::test]
async fn get_file_reads_storage_backed_data_through_the_blob_store() {
    let storage_id = Uuid::from_u128(77);
    let mut files = Files::editor();
    let mut row = bundle_row(FileDataBackend::Storage, None);
    row.storage_ref_id = Some(storage_id.to_string());
    files.bundle = Some(row);
    let blobs = Arc::new(Blobs::with(
        storage_id,
        blob_v1(r#"["^ ","~:pages",["~#set",[]]]"#),
    ));
    let router = app_with_blobs(files, Projects::same_team(), Some(blobs));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let file = body(response).await;
    let data = file.get_kw("data").and_then(Value::as_map).expect("data");
    let pages = data.get_kw("pages").and_then(Value::items).expect("pages");
    assert!(pages.is_empty());
}

#[tokio::test]
async fn get_file_realizes_pointer_maps_for_old_clients() {
    let fragment_id = Uuid::from_u128(160);
    let page = Uuid::from_u128(161);
    let mut files = Files::editor();
    let mut bundle = bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([(
            Value::kw("pages-index"),
            Value::Pointer {
                id: Box::new(Value::Uuid(fragment_id)),
                meta: None,
            },
        )]))),
    );
    bundle.features = vec!["components/v2".to_owned(), "fdata/pointer-map".to_owned()];
    files.bundle = Some(bundle);
    files.extra_fragments = Arc::new(BTreeMap::from([(
        (FILE_A, fragment_id),
        FileFragmentRow {
            id: fragment_id,
            file_id: FILE_A,
            created_at_ms: NOW - 500,
            backend: FileDataBackend::Db,
            data: Some(blob_value(&Value::map([(
                Value::Uuid(page),
                Value::map([]),
            )]))),
            storage_ref_id: None,
        },
    )]));

    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params_with_features(&["components/v2"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let file = body(response).await;
    let data = file.get_kw("data").and_then(Value::as_map).expect("data");
    let pages = data
        .get_kw("pages-index")
        .and_then(Value::as_map)
        .expect("realized pages");
    assert_eq!(pages.len(), 1);
    assert!(pages.get(&Value::Uuid(page)).is_some());
}

#[tokio::test]
async fn get_file_keeps_pointer_maps_when_the_client_claims_them() {
    let fragment_id = Uuid::from_u128(162);
    let mut files = Files::editor();
    let mut bundle = bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([(
            Value::kw("pages-index"),
            Value::Pointer {
                id: Box::new(Value::Uuid(fragment_id)),
                meta: None,
            },
        )]))),
    );
    bundle.features = vec!["components/v2".to_owned(), "fdata/pointer-map".to_owned()];
    files.bundle = Some(bundle);

    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params_with_features(&["components/v2", "fdata/pointer-map"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let file = body(response).await;
    let data = file.get_kw("data").and_then(Value::as_map).expect("data");
    assert!(matches!(
        data.get_kw("pages-index"),
        Some(Value::Pointer { .. })
    ));
}

#[tokio::test]
async fn get_file_flattens_objects_maps_for_old_clients() {
    let page = Uuid::from_u128(163);
    let shape = Uuid::from_u128(164);
    let mut files = Files::editor();
    let mut bundle = bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([(
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page),
                Value::map([(
                    Value::kw("objects"),
                    Value::ObjectsMap([(Value::Uuid(shape), Value::map([]))].into_iter().collect()),
                )]),
            )]),
        )]))),
    );
    bundle.features = vec!["components/v2".to_owned(), "fdata/objects-map".to_owned()];
    files.bundle = Some(bundle);

    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params_with_features(&["components/v2"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let file = body(response).await;
    let objects = file
        .get_kw("data")
        .and_then(Value::as_map)
        .and_then(|data| data.get_kw("pages-index"))
        .and_then(Value::as_map)
        .and_then(|pages| pages.get(&Value::Uuid(page)).cloned())
        .and_then(|page| page.get_kw("objects").cloned());
    assert!(matches!(objects, Some(Value::Map(_))));
}

#[tokio::test]
async fn get_file_keeps_objects_maps_when_the_client_claims_them() {
    let page = Uuid::from_u128(165);
    let shape = Uuid::from_u128(166);
    let mut files = Files::editor();
    let mut bundle = bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([(
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page),
                Value::map([(
                    Value::kw("objects"),
                    Value::ObjectsMap([(Value::Uuid(shape), Value::map([]))].into_iter().collect()),
                )]),
            )]),
        )]))),
    );
    bundle.features = vec!["components/v2".to_owned(), "fdata/objects-map".to_owned()];
    files.bundle = Some(bundle);

    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file",
            Some(&cookie),
            get_file_params_with_features(&["components/v2", "fdata/objects-map"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let file = body(response).await;
    let objects = file
        .get_kw("data")
        .and_then(Value::as_map)
        .and_then(|data| data.get_kw("pages-index"))
        .and_then(Value::as_map)
        .and_then(|pages| pages.get(&Value::Uuid(page)).cloned())
        .and_then(|page| page.get_kw("objects").cloned());
    assert!(matches!(objects, Some(Value::ObjectsMap(_))));
}

#[tokio::test]
async fn get_file_fragment_decodes_the_fragment_and_checks_the_relation() {
    let mut files = Files::editor();
    files.fragment = Some(FileFragmentRow {
        id: Uuid::from_u128(42),
        file_id: FILE_A,
        created_at_ms: NOW - 500,
        backend: FileDataBackend::Db,
        data: Some(blob_v1(r#"["^ ","~:id",1]"#)),
        storage_ref_id: None,
    });
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let params = Value::map([
        (Value::kw("file-id"), Value::Uuid(FILE_A)),
        (Value::kw("fragment-id"), Value::Uuid(Uuid::from_u128(42))),
    ]);
    let response = send(
        &router,
        post("/api/main/methods/get-file-fragment", Some(&cookie), params),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let fragment = body(response).await;
    assert_eq!(
        fragment.get_kw("id").and_then(Value::as_uuid),
        Some(Uuid::from_u128(42))
    );
    assert_eq!(
        fragment.get_kw("file-id").and_then(Value::as_uuid),
        Some(FILE_A)
    );
    assert_eq!(
        fragment.get_kw("created-at").and_then(Value::as_i64),
        Some(NOW - 500)
    );
    assert_eq!(
        fragment
            .get_kw("content")
            .and_then(Value::as_map)
            .and_then(|data| data.get_kw("id")),
        Some(&Value::Integer(1))
    );

    let mut files = Files::editor();
    files.permissions = None;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-fragment",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE_A)),
                (Value::kw("fragment-id"), Value::Uuid(Uuid::from_u128(42))),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

fn app_with_update(files: Files, updates: Updates, notifier: Arc<dyn Notifier>) -> Router {
    app_full(
        files,
        Projects::same_team(),
        None,
        None,
        None,
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
        notifier,
        updates,
    )
}

fn app_with_update_audit(
    files: Files,
    updates: Updates,
    notifier: Arc<dyn Notifier>,
    audit: Arc<dyn AuditStore>,
) -> Router {
    app_full_with_audit(
        files,
        Projects::same_team(),
        None,
        None,
        None,
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
        notifier,
        updates,
        Some(audit),
        None,
        (false, false, false, false),
    )
}

fn app_with_files_audit(files: Files, audit: Arc<dyn AuditStore>) -> Router {
    let mut registry = Registry::new();
    let token = session::Token::new(SECRET).expect("token");
    AuthCommands {
        profiles: Arc::new(Profiles),
        sessions: Arc::new(NewSessions),
        token: token.clone(),
        cookie: session::CookiePolicy::default(),
        admins: BTreeSet::new(),
        login_enabled: true,
        lockout: None,
    }
    .register(&mut registry);
    let projects: Arc<dyn ProjectStore> = Arc::new(Projects::same_team());
    let file_store: Arc<dyn FileStore> = Arc::new(files);
    FileCommands::new(
        file_store,
        projects,
        TENANT,
        Duration::from_millis((7 * DAY_MS) as u64),
    )
    .with_clock(Arc::new(|| NOW))
    .register(&mut registry);

    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    let state = AppState::new(registry)
        .with_resolver(Arc::new(resolver))
        .with_audit(Arc::new(rpc::AuditRecorder::new(audit)));
    build_router(state)
}

fn app_with_update_webhooks(
    files: Files,
    updates: Updates,
    notifier: Arc<dyn Notifier>,
    webhooks: Arc<dyn WebhookEvents>,
) -> Router {
    app_full_with_audit(
        files,
        Projects::same_team(),
        None,
        None,
        None,
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
        notifier,
        updates,
        None,
        Some(webhooks),
        (false, false, false, false),
    )
}

fn app_with_update_validation(
    files: Files,
    updates: Updates,
    validation: ValidationMode,
) -> Router {
    app_full_with_audit(
        files,
        Projects::same_team(),
        None,
        None,
        None,
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
        Arc::new(NoopNotifier),
        updates,
        None,
        None,
        (
            validation.strict,
            validation.soft,
            validation.schema_strict,
            validation.schema_soft,
        ),
    )
}

fn update_params(revn: i64, vern: i64, changes: Value) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(FILE_A)),
        (Value::kw("session-id"), Value::Uuid(SESSION)),
        (Value::kw("revn"), Value::Integer(revn)),
        (Value::kw("vern"), Value::Integer(vern)),
        (Value::kw("changes"), changes),
    ])
}

fn change(kind: &str) -> Value {
    Value::map([
        (Value::kw("type"), Value::kw(kind)),
        (Value::kw("id"), Value::Uuid(Uuid::from_u128(5_000))),
    ])
}

fn unshared_bundle() -> Files {
    let mut row = bundle_row(FileDataBackend::Db, None);
    row.is_shared = false;
    Files {
        bundle: Some(row),
        ..Files::editor()
    }
}

#[tokio::test]
async fn update_file_persists_the_changes_and_answers_the_old_revision() {
    let files = unshared_bundle();
    let updates = Updates {
        revn: 7,
        ..Updates::default()
    };
    let notifier = Arc::new(Published::default());
    let router = app_with_update(files, updates.clone(), notifier.clone());
    let cookie = login_cookie(&router).await;
    let changes = Value::vector([change("mod-obj")]);
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file",
            Some(&cookie),
            update_params(7, 3, changes.clone()),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await,
        Value::map([(Value::kw("revn"), Value::Integer(7))])
    );

    assert_eq!(
        updates.calls(),
        vec![FileUpdateInput {
            file_id: FILE_A,
            profile_id: PROFILE,
            session_id: SESSION,
            incoming_revn: 7,
            expected_vern: 3,
            features: vec!["components/v2".to_owned()],
            team_features: None,
            changes: vec![change("mod-obj")],
            timestamp_ms: NOW,
            validation: ValidationMode::default(),
        }]
    );

    let messages = notifier.messages();
    assert_eq!(messages.len(), 1);
    let (topic, message) = &messages[0];
    assert_eq!(*topic, FILE_A);
    assert_eq!(
        message.get_kw("type").and_then(Value::as_keyword),
        Some("file-change")
    );
    assert_eq!(message.get_kw("revn"), Some(&Value::Integer(8)));
    assert_eq!(message.get_kw("vern"), Some(&Value::Integer(3)));
    assert_eq!(message.get_kw("profile-id"), Some(&Value::Uuid(PROFILE)));
    assert_eq!(message.get_kw("session-id"), Some(&Value::Uuid(SESSION)));
    assert_eq!(message.get_kw("changes"), Some(&changes));
}

#[tokio::test]
async fn update_file_flattens_changes_with_metadata() {
    let files = unshared_bundle();
    let updates = Updates {
        revn: 7,
        ..Updates::default()
    };
    let router = app_with_update(files, updates.clone(), Arc::new(NoopNotifier));
    let cookie = login_cookie(&router).await;
    let params = Value::map([
        (Value::kw("id"), Value::Uuid(FILE_A)),
        (Value::kw("session-id"), Value::Uuid(SESSION)),
        (Value::kw("revn"), Value::Integer(7)),
        (Value::kw("vern"), Value::Integer(3)),
        (
            Value::kw("changes-with-metadata"),
            Value::vector([
                Value::map([
                    (Value::kw("changes"), Value::vector([change("mod-obj")])),
                    (Value::kw("hint-origin"), Value::kw("workspace")),
                ]),
                Value::map([(
                    Value::kw("changes"),
                    Value::vector([change("add-color"), change("del-color")]),
                )]),
            ]),
        ),
    ]);
    let response = send(
        &router,
        post("/api/main/methods/update-file", Some(&cookie), params),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let calls = updates.calls();
    assert_eq!(
        calls[0].changes,
        vec![change("mod-obj"), change("add-color"), change("del-color")]
    );
}

#[tokio::test]
async fn update_file_rejects_a_stale_version() {
    let files = unshared_bundle();
    let updates = Updates::default();
    let router = app_with_update(files, updates.clone(), Arc::new(NoopNotifier));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file",
            Some(&cookie),
            update_params(7, 2, Value::vector([change("mod-obj")])),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let value = body(response).await;
    assert_eq!(code(&value), Some("vern-conflict"));
    let context = value
        .get_kw("context")
        .expect("context")
        .as_map()
        .expect("map");
    assert_eq!(
        context.get(&Value::kw("incoming-revn")),
        Some(&Value::Integer(7))
    );
    assert_eq!(
        context.get(&Value::kw("stored-revn")),
        Some(&Value::Integer(7))
    );
    assert!(updates.calls().is_empty());
}

#[tokio::test]
async fn update_file_rejects_a_newer_file_version() {
    let mut files = unshared_bundle();
    files.bundle.as_mut().expect("bundle").version = Some(68);
    let updates = Updates::default();
    let router = app_with_update(files, updates.clone(), Arc::new(NoopNotifier));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file",
            Some(&cookie),
            update_params(7, 3, Value::vector([change("mod-obj")])),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let value = body(response).await;
    assert_eq!(code(&value), Some("file-version-not-supported"));
    assert_eq!(value.get_kw("file-version"), Some(&Value::Integer(68)));
    assert_eq!(value.get_kw("max-version"), Some(&Value::Integer(67)));
    assert!(updates.calls().is_empty());
}

#[tokio::test]
async fn update_file_forwards_the_validation_flags() {
    let files = unshared_bundle();
    let updates = Updates::default();
    let router = app_with_update_validation(
        files,
        updates.clone(),
        ValidationMode {
            strict: true,
            soft: false,
            schema_strict: false,
            schema_soft: false,
            skip_changes: false,
        },
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file",
            Some(&cookie),
            update_params(7, 3, Value::vector([change("mod-obj")])),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        updates.calls()[0].validation,
        ValidationMode {
            strict: true,
            soft: false,
            schema_strict: false,
            schema_soft: false,
            skip_changes: false,
        }
    );
}

#[tokio::test]
async fn update_file_forwards_the_schema_validation_flags() {
    let files = unshared_bundle();
    let updates = Updates::default();
    let router = app_with_update_validation(
        files,
        updates.clone(),
        ValidationMode {
            strict: false,
            soft: false,
            schema_strict: true,
            schema_soft: true,
            skip_changes: false,
        },
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file",
            Some(&cookie),
            update_params(7, 3, Value::vector([change("mod-obj")])),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        updates.calls()[0].validation,
        ValidationMode {
            strict: false,
            soft: false,
            schema_strict: true,
            schema_soft: true,
            skip_changes: false,
        }
    );
}

#[tokio::test]
async fn update_file_skip_validate_keeps_only_the_soft_pass() {
    let files = unshared_bundle();
    let updates = Updates::default();
    let router = app_with_update_validation(
        files,
        updates.clone(),
        ValidationMode {
            strict: true,
            soft: true,
            schema_strict: false,
            schema_soft: false,
            skip_changes: false,
        },
    );
    let cookie = login_cookie(&router).await;
    let params = Value::map([
        (Value::kw("id"), Value::Uuid(FILE_A)),
        (Value::kw("session-id"), Value::Uuid(SESSION)),
        (Value::kw("revn"), Value::Integer(7)),
        (Value::kw("vern"), Value::Integer(3)),
        (Value::kw("changes"), Value::vector([change("mod-obj")])),
        (Value::kw("skip-validate"), Value::Bool(true)),
    ]);
    let response = send(
        &router,
        post("/api/main/methods/update-file", Some(&cookie), params),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        updates.calls()[0].validation,
        ValidationMode {
            strict: false,
            soft: true,
            schema_strict: false,
            schema_soft: false,
            skip_changes: true,
        }
    );
}

#[tokio::test]
async fn update_file_rejects_a_newer_incoming_revision() {
    let files = unshared_bundle();
    let updates = Updates::default();
    let router = app_with_update(files, updates.clone(), Arc::new(NoopNotifier));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file",
            Some(&cookie),
            update_params(8, 3, Value::vector([change("mod-obj")])),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("revn-conflict"));
    assert!(updates.calls().is_empty());
}

#[tokio::test]
async fn update_file_needs_edition_rights() {
    let files = Files {
        permissions: Some(RoleFlags::default()),
        ..unshared_bundle()
    };
    let updates = Updates::default();
    let router = app_with_update(files, updates.clone(), Arc::new(NoopNotifier));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file",
            Some(&cookie),
            update_params(7, 3, Value::vector([change("mod-obj")])),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(updates.calls().is_empty());
}

#[tokio::test]
async fn update_file_requires_a_session() {
    let updates = Updates::default();
    let router = app_with_update(unshared_bundle(), updates.clone(), Arc::new(NoopNotifier));
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file",
            None,
            update_params(7, 3, Value::vector([change("mod-obj")])),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(code(&body(response).await), Some("authentication-required"));
    assert!(updates.calls().is_empty());
}

#[tokio::test]
async fn update_file_publishes_a_library_change_for_shared_files() {
    let files = Files {
        bundle: Some(bundle_row(FileDataBackend::Db, None)),
        ..Files::editor()
    };
    let updates = Updates {
        revn: 7,
        ..Updates::default()
    };
    let notifier = Arc::new(Published::default());
    let router = app_with_update(files, updates, notifier.clone());
    let cookie = login_cookie(&router).await;
    let changes = Value::vector([
        change("add-color"),
        change("mod-obj"),
        change("del-color"),
        change("set-plugin-data"),
    ]);
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file",
            Some(&cookie),
            update_params(7, 3, changes),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let messages = notifier.messages();
    assert_eq!(messages.len(), 2);
    let (file_topic, file_change) = &messages[0];
    assert_eq!(*file_topic, FILE_A);
    assert_eq!(
        file_change.get_kw("type").and_then(Value::as_keyword),
        Some("file-change")
    );

    let (team_topic, library_change) = &messages[1];
    assert_eq!(*team_topic, TEAM);
    assert_eq!(
        library_change.get_kw("type").and_then(Value::as_keyword),
        Some("library-change")
    );
    assert_eq!(
        library_change.get_kw("modified-at"),
        Some(&Value::Instant(NOW))
    );
    assert_eq!(
        library_change.get_kw("changes"),
        Some(&Value::vector([
            change("add-color"),
            change("mod-obj"),
            change("del-color"),
        ]))
    );
}

#[tokio::test]
async fn update_file_rejects_a_non_vector_change_list() {
    let updates = Updates::default();
    let router = app_with_update(unshared_bundle(), updates.clone(), Arc::new(NoopNotifier));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file",
            Some(&cookie),
            update_params(7, 3, Value::str("nope")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
    assert!(updates.calls().is_empty());
}

#[tokio::test]
async fn update_file_records_a_backend_audit_event() {
    let updates = Updates {
        revn: 7,
        ..Updates::default()
    };
    let audit = Arc::new(AuditRows::default());
    let router = app_with_update_audit(
        unshared_bundle(),
        updates,
        Arc::new(NoopNotifier),
        audit.clone(),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file",
            Some(&cookie),
            update_params(7, 3, Value::vector([change("mod-obj")])),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows = audit.rows();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.name, "update-file");
    assert_eq!(row.source, "backend");
    assert_eq!(row.kind, "action");
    assert_eq!(row.profile_id, PROFILE);
    assert_eq!(row.tracked_at_ms, NOW);
    assert_eq!(row.created_at_ms, NOW);
    assert_eq!(row.ip_addr, "0.0.0.0");
    assert_eq!(
        row.props,
        Value::map([
            (Value::kw("id"), Value::Uuid(FILE_A)),
            (Value::kw("name"), Value::str("Landing")),
            (
                Value::kw("features"),
                Value::vector([Value::str("components/v2")]),
            ),
            (Value::kw("project-id"), Value::Uuid(SOURCE_PROJECT)),
            (Value::kw("team-id"), Value::Uuid(TEAM)),
        ])
    );
    let Value::Map(context) = &row.context else {
        panic!("unexpected audit context: {:?}", row.context);
    };
    assert_eq!(context.len(), 1);
    assert!(matches!(context.get_kw("request-id"), Some(Value::Uuid(_))));
}

#[tokio::test]
async fn update_file_queues_one_batched_webhook_event() {
    let updates = Updates {
        revn: 7,
        ..Updates::default()
    };
    let webhooks = Arc::new(WebhookSubmissions::default());
    let router = app_with_update_webhooks(
        unshared_bundle(),
        updates,
        Arc::new(NoopNotifier),
        webhooks.clone(),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file",
            Some(&cookie),
            update_params(7, 3, Value::vector([change("mod-obj")])),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let calls = webhooks.calls();
    assert_eq!(calls.len(), 1);
    let (payload, label, delay_ms, dedupe) = &calls[0];
    assert_eq!(*delay_ms, rpc::webhook_events::UPDATE_FILE_BATCH_MS);
    assert!(*dedupe);
    assert_eq!(label, &format!("rpc:update-file:{PROFILE}:{FILE_A}"));
    assert_eq!(
        payload,
        &Value::map([
            (Value::kw("name"), Value::str("update-file")),
            (Value::kw("profile-id"), Value::Uuid(PROFILE)),
            (
                Value::kw("props"),
                Value::map([
                    (Value::kw("id"), Value::Uuid(FILE_A)),
                    (Value::kw("name"), Value::str("Landing")),
                    (
                        Value::kw("features"),
                        Value::vector([Value::str("components/v2")]),
                    ),
                    (Value::kw("project-id"), Value::Uuid(SOURCE_PROJECT)),
                    (Value::kw("team-id"), Value::Uuid(TEAM)),
                ]),
            ),
            (Value::kw("created-at"), Value::Instant(NOW)),
            (Value::kw("tracked-at"), Value::Instant(NOW)),
        ])
    );
}

#[tokio::test]
async fn create_file_answers_with_the_default_page_and_owner() {
    let files = Files::editor();
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file",
            Some(&cookie),
            Value::map([
                (Value::kw("name"), Value::str("Board")),
                (Value::kw("project-id"), Value::Uuid(SOURCE_PROJECT)),
                (Value::kw("is-shared"), Value::Bool(true)),
                (
                    Value::kw("features"),
                    Value::Array(vec![Value::str("components/v2")]),
                ),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let file = body(response).await;
    let migrations = file
        .get_kw("migrations")
        .and_then(Value::items)
        .expect("migrations");
    assert_eq!(migrations.len(), AVAILABLE_MIGRATIONS.len());
    assert!(migrations
        .iter()
        .any(|name| name.as_str() == Some("0030-remove-stroke-per-side-attr")));
    let id = file.get_kw("id").and_then(Value::as_uuid).expect("id");
    let pages = file
        .get_kw("data")
        .and_then(|data| data.get_kw("pages"))
        .and_then(Value::items)
        .expect("pages");
    assert_eq!(pages.len(), 1);
    let page_id = pages[0].as_uuid().expect("page id");
    let objects = file
        .get_kw("data")
        .and_then(|data| data.get_kw("pages-index"))
        .and_then(|pages| pages.get(&Value::Uuid(page_id)))
        .and_then(|page| page.get_kw("objects"))
        .expect("objects");
    let root = objects.get(&Value::Uuid(Uuid::nil())).expect("root frame");
    assert_eq!(
        root.get_kw("type").and_then(Value::as_keyword),
        Some("frame")
    );
    assert_eq!(
        root.get_kw("name").and_then(Value::as_str),
        Some("Root Frame")
    );

    let calls = files.calls();
    let Some(Call::CreateFile {
        id: created,
        page_id: created_page,
        team_id,
        project_id,
        name,
        is_shared,
        features,
    }) = calls.last()
    else {
        panic!("expected a create-file call, got {calls:?}");
    };
    assert_eq!(*created, id);
    assert_eq!(*created_page, page_id);
    assert_eq!(*team_id, TEAM);
    assert_eq!(*project_id, SOURCE_PROJECT);
    assert_eq!(name, "Board");
    assert!(*is_shared);
    assert!(features.contains(&"components/v2".to_owned()));
}

#[tokio::test]
async fn create_file_needs_edition_rights_and_a_valid_name() {
    let files = Files::editor();
    let read_only = Projects {
        source_flags: Some(RoleFlags::default()),
        ..Projects::same_team()
    };
    let router = app(files.clone(), read_only);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file",
            Some(&cookie),
            Value::map([
                (Value::kw("name"), Value::str("Board")),
                (Value::kw("project-id"), Value::Uuid(SOURCE_PROJECT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file",
            Some(&cookie),
            Value::map([
                (Value::kw("name"), Value::str("x".repeat(251))),
                (Value::kw("project-id"), Value::Uuid(SOURCE_PROJECT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
    assert!(!files
        .calls()
        .iter()
        .any(|call| matches!(call, Call::CreateFile { .. })));
}

fn media_from_url_params(file_id: Uuid, name: Option<&str>) -> Value {
    let mut entries = vec![
        (Value::kw("file-id"), Value::Uuid(file_id)),
        (Value::kw("is-local"), Value::Bool(true)),
        (
            Value::kw("url"),
            Value::str("https://cdn.example.com/logo.png"),
        ),
    ];
    if let Some(name) = name {
        entries.push((Value::kw("name"), Value::str(name)));
    }
    Value::map(entries)
}

fn media_from_url_router(files: Files, fetch: Fetch, media: Media) -> Router {
    app_with_media_and_fetch(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media)),
        Some(Arc::new(fetch)),
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
    )
}

#[tokio::test]
async fn create_file_media_object_from_url_stores_the_downloaded_image() {
    let files = Files::editor();
    let media = Media::new(UPLOAD_MEDIA_ID);
    let png = png_bytes(20, 10);
    let mut downloaded = png.clone();
    downloaded.extend_from_slice(b"garbage appended by the origin");
    let fetch = Fetch::new(Ok(image_response("image/png", downloaded)));
    let router = media_from_url_router(files, fetch.clone(), media.clone());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-media-object-from-url",
            Some(&cookie),
            media_from_url_params(FILE_A, Some("logo.png")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(
        value.get_kw("id").and_then(Value::as_uuid),
        Some(UPLOADED_MEDIA_ROW)
    );
    assert_eq!(
        value.get_kw("name").and_then(Value::as_str),
        Some("logo.png")
    );
    assert_eq!(value.get_kw("width").and_then(Value::as_i64), Some(20));
    assert_eq!(value.get_kw("height").and_then(Value::as_i64), Some(10));
    assert_eq!(
        value.get_kw("mtype").and_then(Value::as_str),
        Some("image/png")
    );

    // The trailing bytes after the PNG IEND chunk are dropped before storage.
    let calls = media.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].bucket, MediaBucket::Media);
    assert_eq!(calls[0].content, png);

    let requests = fetch.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].uri, "https://cdn.example.com/logo.png");
    assert_eq!(requests[0].max_redirects, 3);
}

#[tokio::test]
async fn create_file_media_object_from_url_defaults_the_name_to_unknown() {
    let media = Media::new(UPLOAD_MEDIA_ID);
    let fetch = Fetch::new(Ok(image_response("image/png", png_bytes(4, 4))));
    let router = media_from_url_router(Files::editor(), fetch, media);
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-media-object-from-url",
            Some(&cookie),
            media_from_url_params(FILE_A, None),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(
        value.get_kw("name").and_then(Value::as_str),
        Some("unknown")
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "six rejection branches, one router")]
async fn create_file_media_object_from_url_rejects_bad_downloads() {
    let media = Media::new(UPLOAD_MEDIA_ID);
    let png = png_bytes(4, 4);

    let mut not_found = image_response("image/png", png.clone());
    not_found.status = 404;
    let router = media_from_url_router(Files::editor(), Fetch::new(Ok(not_found)), media.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-media-object-from-url",
            Some(&cookie),
            media_from_url_params(FILE_A, Some("logo.png")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("unable-to-download-image")
    );

    let mut unknown_size = image_response("image/png", png.clone());
    unknown_size
        .headers
        .retain(|(name, _)| name != "content-length");
    let router =
        media_from_url_router(Files::editor(), Fetch::new(Ok(unknown_size)), media.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-media-object-from-url",
            Some(&cookie),
            media_from_url_params(FILE_A, Some("logo.png")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("unknown-size"));

    let router = media_from_url_router(
        Files::editor(),
        Fetch::new(Ok(image_response("text/html", b"<html/>".to_vec()))),
        media.clone(),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-media-object-from-url",
            Some(&cookie),
            media_from_url_params(FILE_A, Some("logo.png")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("media-type-not-allowed"));

    let router = app_with_media_and_fetch(
        Files::editor(),
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        Some(Arc::new(Fetch::new(Ok(image_response(
            "image/png",
            png.clone(),
        ))))),
        BTreeSet::new(),
        "http://localhost:3449",
        8,
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-media-object-from-url",
            Some(&cookie),
            media_from_url_params(FILE_A, Some("logo.png")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("media-max-file-size-reached")
    );

    let mut short = image_response("image/png", png.clone());
    short.headers.retain(|(name, _)| name != "content-length");
    short
        .headers
        .push(("content-length".to_owned(), "999".to_owned()));
    let router = media_from_url_router(Files::editor(), Fetch::new(Ok(short)), media.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-media-object-from-url",
            Some(&cookie),
            media_from_url_params(FILE_A, Some("logo.png")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(code(&body(response).await), Some("mismatch-write-size"));

    let router = media_from_url_router(
        Files::editor(),
        Fetch::new(Err(TransportError::Blocked(
            "uri target is not allowed".to_owned(),
        ))),
        media.clone(),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-media-object-from-url",
            Some(&cookie),
            media_from_url_params(FILE_A, Some("logo.png")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("ssrf-blocked-target"));
    assert!(media.calls().is_empty());
}

#[tokio::test]
async fn create_file_media_object_from_url_requires_edit_permissions() {
    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    let media = Media::new(UPLOAD_MEDIA_ID);
    let fetch = Fetch::new(Ok(image_response("image/png", png_bytes(4, 4))));
    let router = media_from_url_router(files, fetch.clone(), media.clone());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-media-object-from-url",
            Some(&cookie),
            media_from_url_params(FILE_A, Some("logo.png")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(fetch.requests().is_empty());
    assert!(media.calls().is_empty());
}

const UPLOAD_SESSION: Uuid = Uuid::from_u128(994);
const CHUNK_0: Uuid = Uuid::from_u128(995);
const CHUNK_1: Uuid = Uuid::from_u128(996);

fn chunk_router(
    files: Files,
    media: Media,
    blobs: Option<Arc<dyn FileBlobStore>>,
    max_chunks: i32,
    max_chunk_size: usize,
) -> Router {
    let mut registry = Registry::new();
    let token = session::Token::new(SECRET).expect("token");
    AuthCommands {
        profiles: Arc::new(Profiles),
        sessions: Arc::new(NewSessions),
        token: token.clone(),
        cookie: session::CookiePolicy::default(),
        admins: BTreeSet::new(),
        login_enabled: true,
        lockout: None,
    }
    .register(&mut registry);
    let projects: Arc<dyn ProjectStore> = Arc::new(Projects::same_team());
    let chunk_quotes = files.chunk_quotes.clone();
    let mut files = FileCommands::new(
        Arc::new(files),
        projects,
        TENANT,
        Duration::from_millis((7 * DAY_MS) as u64),
    )
    .with_media_store(Arc::new(media))
    .with_upload_limits(max_chunks, max_chunk_size)
    .with_upload_session_quota(2)
    .with_quotes(chunk_quotes)
    .with_clock(Arc::new(|| NOW));
    if let Some(blobs) = blobs {
        files = files.with_blob_store(blobs);
    }
    files.register(&mut registry);
    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    build_router(AppState::new(registry).with_resolver(Arc::new(resolver)))
}

fn chunk_upload_multipart(
    cookie: &str,
    session_id: Uuid,
    index: i64,
    mtype: &str,
    bytes: &[u8],
) -> Request<Body> {
    let boundary = "rust-chunk-upload-boundary";
    let mut body = Vec::new();
    for (field, value) in [
        ("session-id".to_owned(), session_id.to_string()),
        ("index".to_owned(), index.to_string()),
    ] {
        body.extend(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"\r\n\r\n{value}\r\n"
            )
            .bytes(),
        );
    }
    body.extend(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"content\"; \
             filename=\"upload\"\r\nContent-Type: {mtype}\r\n\r\n"
        )
        .bytes(),
    );
    body.extend(bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").bytes());
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/upload-chunk")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .header(header::COOKIE, cookie)
        .body(Body::from(body))
        .expect("request")
}

fn session_params(total_chunks: i64) -> Value {
    Value::map([(Value::kw("total-chunks"), Value::Integer(total_chunks))])
}

fn assemble_params(session_id: Uuid, mtype: &str) -> Value {
    Value::map([
        (Value::kw("session-id"), Value::Uuid(session_id)),
        (Value::kw("file-id"), Value::Uuid(FILE_A)),
        (Value::kw("is-local"), Value::Bool(true)),
        (Value::kw("name"), Value::str("chunked.png")),
        (Value::kw("mtype"), Value::str(mtype)),
    ])
}

#[tokio::test]
async fn create_upload_session_checks_the_chunk_limit_and_inserts_the_row() {
    let files = Files::editor();
    let observed = files.clone();
    let router = chunk_router(
        files,
        Media::new(UPLOAD_MEDIA_ID),
        None,
        2,
        rpc::commands::files::DEFAULT_UPLOAD_MAX_CHUNK_SIZE,
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/create-upload-session",
            Some(&cookie),
            session_params(3),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("max-quote-reached"));

    let response = send(
        &router,
        post(
            "/api/main/methods/create-upload-session",
            Some(&cookie),
            session_params(0),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));

    let response = send(
        &router,
        post(
            "/api/main/methods/create-upload-session",
            Some(&cookie),
            session_params(2),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    let session_id = value
        .get_kw("session-id")
        .and_then(Value::as_uuid)
        .expect("session id");
    assert_eq!(
        observed.calls(),
        vec![Call::CreateUploadSession {
            id: session_id,
            profile_id: PROFILE,
            total_chunks: 2,
        }]
    );
}

#[tokio::test]
async fn create_upload_session_enforces_the_profile_quota() {
    let mut files = Files::editor();
    files.upload_sessions = 2;
    let observed = files.clone();
    let router = chunk_router(
        files,
        Media::new(UPLOAD_MEDIA_ID),
        None,
        20,
        rpc::commands::files::DEFAULT_UPLOAD_MAX_CHUNK_SIZE,
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/create-upload-session",
            Some(&cookie),
            session_params(2),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("max-quote-reached"));
    assert!(observed.calls().is_empty());
}

#[tokio::test]
async fn create_upload_session_uses_the_quote_engine() {
    let mut files = Files::editor();
    files.chunk_quotes = Some(Arc::new(QuoteChecker::new(Arc::new(SnapshotQuotes {
        limits: BTreeMap::from([(QuoteTarget::UploadSessionsPerProfile, 1)]),
        usage: BTreeMap::from([(QuoteTarget::UploadSessionsPerProfile, 1)]),
    }))));
    let observed = files.clone();
    let router = chunk_router(
        files,
        Media::new(UPLOAD_MEDIA_ID),
        None,
        20,
        rpc::commands::files::DEFAULT_UPLOAD_MAX_CHUNK_SIZE,
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/create-upload-session",
            Some(&cookie),
            session_params(2),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(code(&body), Some("max-quote-reached"));
    assert_eq!(
        body.get_kw("target").and_then(Value::as_str),
        Some("upload-sessions-per-profile")
    );
    assert!(observed.calls().is_empty());
}

#[tokio::test]
async fn upload_chunk_stores_and_links_one_chunk() {
    let files = Files::editor();
    let observed = files.clone();
    let media = Media::new(UPLOAD_MEDIA_ID);
    let router = chunk_router(
        files,
        media.clone(),
        None,
        20,
        rpc::commands::files::DEFAULT_UPLOAD_MAX_CHUNK_SIZE,
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        chunk_upload_multipart(&cookie, UPLOAD_SESSION, 0, "image/png", b"chunk-bytes"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(
        value.get_kw("session-id").and_then(Value::as_uuid),
        Some(UPLOAD_SESSION)
    );
    assert_eq!(value.get_kw("index").and_then(Value::as_i64), Some(0));

    let calls = media.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].bucket, MediaBucket::Upload);
    assert_eq!(calls[0].mtype, "image/png");
    assert_eq!(calls[0].content, b"chunk-bytes");

    let calls = observed.calls();
    assert_eq!(
        calls[0],
        Call::ReserveUploadChunk {
            session_id: UPLOAD_SESSION,
            profile_id: PROFILE,
            index: 0,
            size: 11,
        }
    );
    assert_eq!(
        calls[1],
        Call::LinkUploadChunk {
            session_id: UPLOAD_SESSION,
            index: 0,
            object_id: UPLOAD_MEDIA_ID,
        }
    );
}

async fn upload_chunk_error(reservation: ChunkReservation) -> (StatusCode, Option<String>) {
    let mut files = Files::editor();
    files.chunk_reservation = Some(reservation);
    let router = chunk_router(
        files,
        Media::new(UPLOAD_MEDIA_ID),
        None,
        20,
        rpc::commands::files::DEFAULT_UPLOAD_MAX_CHUNK_SIZE,
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        chunk_upload_multipart(&cookie, UPLOAD_SESSION, 1, "image/png", b"x"),
    )
    .await;
    let status = response.status();
    let value = body(response).await;
    (status, code(&value).map(str::to_owned))
}

#[tokio::test]
async fn upload_chunk_reports_each_slot_error() {
    assert_eq!(
        upload_chunk_error(ChunkReservation::SessionNotFound).await,
        (StatusCode::NOT_FOUND, Some("object-not-found".to_owned()))
    );
    assert_eq!(
        upload_chunk_error(ChunkReservation::Consumed).await,
        (StatusCode::NOT_FOUND, Some("object-not-found".to_owned()))
    );
    assert_eq!(
        upload_chunk_error(ChunkReservation::IndexOutOfRange { total_chunks: 2 }).await,
        (
            StatusCode::BAD_REQUEST,
            Some("invalid-chunk-index".to_owned())
        )
    );
    assert_eq!(
        upload_chunk_error(ChunkReservation::TooLarge).await,
        (StatusCode::BAD_REQUEST, Some("chunk-too-large".to_owned()))
    );
    assert_eq!(
        upload_chunk_error(ChunkReservation::AlreadyExists).await,
        (
            StatusCode::BAD_REQUEST,
            Some("chunk-already-exists".to_owned())
        )
    );
}

#[tokio::test]
async fn upload_chunk_drops_the_reservation_when_storage_fails() {
    let files = Files::editor();
    let observed = files.clone();
    let router = chunk_router(
        files,
        Media::failing_chunks(UPLOAD_MEDIA_ID),
        None,
        20,
        rpc::commands::files::DEFAULT_UPLOAD_MAX_CHUNK_SIZE,
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        chunk_upload_multipart(&cookie, UPLOAD_SESSION, 0, "image/png", b"x"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        code(&body(response).await),
        Some("media-storage-write-failed")
    );
    assert_eq!(
        observed.calls().last(),
        Some(&Call::DeleteUploadChunk {
            session_id: UPLOAD_SESSION,
            index: 0,
        })
    );
}

#[tokio::test]
async fn upload_chunk_reports_a_vanished_slot() {
    let mut files = Files::editor();
    files.link_upload_chunk_ok = false;
    let router = chunk_router(
        files,
        Media::new(UPLOAD_MEDIA_ID),
        None,
        20,
        rpc::commands::files::DEFAULT_UPLOAD_MAX_CHUNK_SIZE,
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        chunk_upload_multipart(&cookie, UPLOAD_SESSION, 0, "image/png", b"x"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn assemble_file_media_object_joins_chunks_and_inserts_the_row() {
    let files = Files::editor();
    let observed = files.clone();
    let png = png_bytes(20, 10);
    let split = png.len() / 2;
    let mut files = files;
    files.upload_chunks = Some(UploadSessionChunks::Ready {
        total_chunks: 2,
        chunks: vec![
            (CHUNK_0, i64::try_from(split).expect("chunk size")),
            (
                CHUNK_1,
                i64::try_from(png.len() - split).expect("chunk size"),
            ),
        ],
    });
    let media = Media::new(UPLOAD_MEDIA_ID);
    let blobs = Blobs::from_rows([
        (CHUNK_0, png[..split].to_vec()),
        (CHUNK_1, png[split..].to_vec()),
    ]);
    let router = chunk_router(
        files,
        media.clone(),
        Some(Arc::new(blobs)),
        20,
        rpc::commands::files::DEFAULT_UPLOAD_MAX_CHUNK_SIZE,
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/assemble-file-media-object",
            Some(&cookie),
            assemble_params(UPLOAD_SESSION, "image/png"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(
        value.get_kw("id").and_then(Value::as_uuid),
        Some(UPLOADED_MEDIA_ROW)
    );
    assert_eq!(
        value.get_kw("name").and_then(Value::as_str),
        Some("chunked.png")
    );
    assert_eq!(value.get_kw("width").and_then(Value::as_i64), Some(20));
    assert_eq!(value.get_kw("height").and_then(Value::as_i64), Some(10));

    let media_calls = media.calls();
    assert_eq!(media_calls.len(), 1);
    assert_eq!(media_calls[0].bucket, MediaBucket::Media);
    assert_eq!(media_calls[0].content, png);
    assert_eq!(
        observed.calls(),
        vec![
            Call::UploadSessionChunks {
                session_id: UPLOAD_SESSION,
                profile_id: PROFILE,
            },
            Call::InsertFileMediaObjectFromSession {
                session_id: UPLOAD_SESSION,
                profile_id: PROFILE,
                file_id: FILE_A,
                is_local: true,
                name: "chunked.png".to_owned(),
                media_id: UPLOAD_MEDIA_ID,
                thumbnail_id: None,
                width: 20,
                height: 10,
                mtype: "image/png".to_owned(),
            },
        ]
    );
}

async fn assemble_error(
    files: Files,
    chunks: UploadSessionChunks,
    mtype: &str,
    blobs: Option<Arc<dyn FileBlobStore>>,
) -> (StatusCode, Option<String>) {
    let mut files = files;
    files.upload_chunks = Some(chunks);
    let router = chunk_router(
        files,
        Media::new(UPLOAD_MEDIA_ID),
        blobs,
        20,
        rpc::commands::files::DEFAULT_UPLOAD_MAX_CHUNK_SIZE,
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/assemble-file-media-object",
            Some(&cookie),
            assemble_params(UPLOAD_SESSION, mtype),
        ),
    )
    .await;
    let status = response.status();
    (status, code(&body(response).await).map(str::to_owned))
}

#[tokio::test]
async fn assemble_file_media_object_reports_session_and_chunk_errors() {
    let missing_chunks = UploadSessionChunks::MissingChunks {
        expected: 2,
        found: 1,
    };
    let blobs = Some(Arc::new(Blobs::default()) as Arc<dyn FileBlobStore>);
    assert_eq!(
        assemble_error(
            Files::editor(),
            UploadSessionChunks::NotFound,
            "image/png",
            blobs.clone(),
        )
        .await,
        (StatusCode::NOT_FOUND, Some("object-not-found".to_owned()))
    );
    assert_eq!(
        assemble_error(
            Files::editor(),
            UploadSessionChunks::Consumed,
            "image/png",
            blobs.clone(),
        )
        .await,
        (StatusCode::NOT_FOUND, Some("object-not-found".to_owned()))
    );
    assert_eq!(
        assemble_error(Files::editor(), missing_chunks, "image/png", blobs).await,
        (StatusCode::BAD_REQUEST, Some("missing-chunks".to_owned()))
    );
}

#[tokio::test]
async fn assemble_file_media_object_validates_the_type_and_edit_permission() {
    let png = png_bytes(4, 4);
    let chunks = UploadSessionChunks::Ready {
        total_chunks: 1,
        chunks: vec![(CHUNK_0, i64::try_from(png.len()).expect("chunk size"))],
    };
    let blobs = Arc::new(Blobs::with(CHUNK_0, png));
    assert_eq!(
        assemble_error(
            Files::editor(),
            chunks.clone(),
            "text/plain",
            Some(blobs.clone()),
        )
        .await,
        (
            StatusCode::BAD_REQUEST,
            Some("media-type-not-allowed".to_owned())
        )
    );

    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    assert_eq!(
        assemble_error(files, chunks, "image/png", Some(blobs)).await,
        (StatusCode::NOT_FOUND, Some("object-not-found".to_owned()))
    );
}

#[tokio::test]
async fn get_file_fragment_reads_storage_backed_data_through_the_blob_store() {
    let storage_id = Uuid::from_u128(78);
    let mut files = Files::editor();
    files.fragment = Some(FileFragmentRow {
        id: Uuid::from_u128(42),
        file_id: FILE_A,
        created_at_ms: NOW - 500,
        backend: FileDataBackend::Storage,
        data: None,
        storage_ref_id: Some(storage_id.to_string()),
    });
    let blobs = Arc::new(Blobs::with(storage_id, blob_v1(r#"["^ ","~:id",7]"#)));
    let router = app_with_blobs(files, Projects::same_team(), Some(blobs));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-fragment",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE_A)),
                (Value::kw("fragment-id"), Value::Uuid(Uuid::from_u128(42))),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let fragment = body(response).await;
    assert_eq!(
        fragment
            .get_kw("content")
            .and_then(Value::as_map)
            .and_then(|data| data.get_kw("id")),
        Some(&Value::Integer(7))
    );
}

fn page_with_objects(page_id: Uuid, objects: Value) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(page_id)),
        (Value::kw("name"), Value::str("Page-1")),
        (Value::kw("objects"), objects),
    ])
}

fn bundle_with_pages(pages: &[Uuid], index: Value) -> FileBundleRow {
    bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([
            (
                Value::kw("pages"),
                Value::vector(pages.iter().copied().map(Value::Uuid)),
            ),
            (Value::kw("pages-index"), index),
        ]))),
    )
}

fn page_params(extra: impl IntoIterator<Item = (Value, Value)>) -> Value {
    let mut entries = vec![(Value::kw("file-id"), Value::Uuid(FILE_A))];
    entries.extend(extra);
    Value::map(entries)
}

#[allow(clippy::too_many_arguments, reason = "one multipart fixture")]
fn thumbnail_multipart(
    cookie: &str,
    file_id: Uuid,
    revn: i64,
    filename: &str,
    mtype: &str,
    bytes: &[u8],
) -> Request<Body> {
    let boundary = "rust-thumbnail-boundary";
    let mut body = Vec::new();
    for (name, value) in [("file-id", file_id.to_string()), ("revn", revn.to_string())] {
        body.extend(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .bytes(),
        );
    }
    body.extend(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"media\"; \
             filename=\"{filename}\"\r\nContent-Type: {mtype}\r\n\r\n"
        )
        .bytes(),
    );
    body.extend(bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").bytes());
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/create-file-thumbnail")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .header(header::COOKIE, cookie)
        .body(Body::from(body))
        .expect("request")
}

#[tokio::test]
async fn create_file_thumbnail_stores_the_upload_and_answers_the_asset() {
    const MEDIA: Uuid = Uuid::from_u128(900);
    let files = Files::editor();
    let observed = files.clone();
    let media = Media::new(MEDIA);
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
    );
    let cookie = login_cookie(&router).await;
    let png = b"\x89PNG\r\n\x1a\nthumbnail";
    let response = send(
        &router,
        thumbnail_multipart(&cookie, FILE_A, 42, "grid.png", "image/png", png),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(value.get_kw("id").and_then(Value::as_uuid), Some(MEDIA));
    let expected_uri = format!("http://localhost:3449/assets/by-id/{MEDIA}");
    assert_eq!(
        value.get_kw("uri").and_then(Value::as_str),
        Some(expected_uri.as_str())
    );
    assert_eq!(
        media.calls.lock().expect("media calls").as_slice(),
        &[MediaPut {
            bucket: MediaBucket::File,
            mtype: "image/png".to_owned(),
            content: png.to_vec(),
        }]
    );
    assert_eq!(
        observed.calls(),
        vec![Call::UpsertFileThumbnail {
            file_id: FILE_A,
            revn: 42,
            media_id: MEDIA,
            props: Value::map([]),
        }]
    );
}

#[tokio::test]
async fn create_file_thumbnail_persists_props() {
    const MEDIA: Uuid = Uuid::from_u128(902);
    let files = Files::editor();
    let observed = files.clone();
    let media = Media::new(MEDIA);
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
    );
    let cookie = login_cookie(&router).await;
    let png = b"\x89PNG\r\n\x1a\nthumbnail";
    let props = Value::map([
        (Value::kw("grid"), Value::Bool(true)),
        (Value::kw("width"), Value::Integer(252)),
    ]);
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-thumbnail",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE_A)),
                (Value::kw("revn"), Value::Integer(43)),
                (
                    Value::kw("media"),
                    Value::map([
                        (Value::kw("filename"), Value::str("grid.png")),
                        (
                            Value::kw("size"),
                            Value::Integer(i64::try_from(png.len()).expect("size")),
                        ),
                        (Value::kw("mtype"), Value::str("image/png")),
                        (Value::kw("path"), Value::Binary(png.to_vec())),
                    ]),
                ),
                (Value::kw("props"), props.clone()),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        observed.calls(),
        vec![Call::UpsertFileThumbnail {
            file_id: FILE_A,
            revn: 43,
            media_id: MEDIA,
            props,
        }]
    );
}

#[tokio::test]
async fn create_file_thumbnail_checks_type_size_and_edition() {
    const MEDIA: Uuid = Uuid::from_u128(901);
    let files = Files::editor();
    let observed = files.clone();
    let media = Media::new(MEDIA);
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        4,
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        thumbnail_multipart(&cookie, FILE_A, 1, "grid.txt", "text/plain", b"nope"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("media-type-not-allowed"));

    let response = send(
        &router,
        thumbnail_multipart(&cookie, FILE_A, 1, "grid.png", "image/png", b"12345"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("media-max-file-size-reached")
    );
    assert!(media.calls.lock().expect("media calls").is_empty());
    assert!(observed.calls().is_empty());

    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    let observed = files.clone();
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        64,
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        thumbnail_multipart(&cookie, FILE_A, 1, "grid.png", "image/png", b"png"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(media.calls.lock().expect("media calls").is_empty());
    assert!(observed.calls().is_empty());
}

#[allow(clippy::too_many_arguments, reason = "one multipart fixture")]
fn object_thumbnail_multipart(
    cookie: &str,
    file_id: Uuid,
    object_id: &str,
    tag: Option<&str>,
    filename: &str,
    mtype: &str,
    bytes: &[u8],
) -> Request<Body> {
    let boundary = "rust-object-thumbnail-boundary";
    let mut body = Vec::new();
    let mut fields = vec![
        ("file-id".to_owned(), file_id.to_string()),
        ("object-id".to_owned(), object_id.to_owned()),
    ];
    if let Some(tag) = tag {
        fields.push(("tag".to_owned(), tag.to_owned()));
    }
    for (name, value) in fields {
        body.extend(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .bytes(),
        );
    }
    body.extend(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"media\"; \
             filename=\"{filename}\"\r\nContent-Type: {mtype}\r\n\r\n"
        )
        .bytes(),
    );
    body.extend(bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").bytes());
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/create-file-object-thumbnail")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .header(header::COOKIE, cookie)
        .body(Body::from(body))
        .expect("request")
}

#[tokio::test]
async fn create_file_object_thumbnail_defaults_the_tag_and_answers_the_row() {
    const MEDIA: Uuid = Uuid::from_u128(910);
    let object_id = format!("{FILE_A}/page/{}/frame", Uuid::from_u128(911));
    let files = Files::editor();
    let observed = files.clone();
    let media = Media::new(MEDIA);
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
    );
    let cookie = login_cookie(&router).await;
    let png = b"\x89PNG\r\n\x1a\nobject";
    let response = send(
        &router,
        object_thumbnail_multipart(
            &cookie,
            FILE_A,
            &object_id,
            None,
            "frame.png",
            "image/png",
            png,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(
        value.get_kw("media-id").and_then(Value::as_uuid),
        Some(MEDIA)
    );
    assert_eq!(
        value.get_kw("object-id").and_then(Value::as_str),
        Some(object_id.as_str())
    );
    assert_eq!(value.get_kw("tag").and_then(Value::as_str), Some("frame"));
    let created_at = Value::Instant(NOW);
    assert_eq!(value.get_kw("created-at"), Some(&created_at));
    assert_eq!(
        media.calls.lock().expect("media calls").as_slice(),
        &[MediaPut {
            bucket: MediaBucket::Object,
            mtype: "image/png".to_owned(),
            content: png.to_vec(),
        }]
    );
    assert_eq!(
        observed.calls(),
        vec![Call::UpsertObjectThumbnail {
            file_id: FILE_A,
            object_id: object_id.clone(),
            tag: "frame".to_owned(),
            media_id: MEDIA,
        }]
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "one table of rejection cases")]
async fn create_file_object_thumbnail_validates_tag_object_and_edition() {
    const MEDIA: Uuid = Uuid::from_u128(912);
    let object_id = format!("{FILE_A}/page/{}/frame", Uuid::from_u128(913));
    let media = Media::new(MEDIA);

    let files = Files::editor();
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        64,
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        object_thumbnail_multipart(
            &cookie,
            FILE_A,
            &object_id,
            Some("component"),
            "component.png",
            "image/png",
            b"png",
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("tag").and_then(Value::as_str),
        Some("component")
    );

    let long_tag = "t".repeat(51);
    let response = send(
        &router,
        object_thumbnail_multipart(
            &cookie,
            FILE_A,
            &object_id,
            Some(&long_tag),
            "component.png",
            "image/png",
            b"png",
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));

    let long_object = "o".repeat(251);
    let response = send(
        &router,
        object_thumbnail_multipart(
            &cookie,
            FILE_A,
            &long_object,
            None,
            "component.png",
            "image/png",
            b"png",
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));

    let response = send(
        &router,
        object_thumbnail_multipart(
            &cookie,
            FILE_A,
            &object_id,
            None,
            "component.txt",
            "text/plain",
            b"nope",
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("media-type-not-allowed"));

    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    let observed = files.clone();
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        64,
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        object_thumbnail_multipart(
            &cookie,
            FILE_A,
            &object_id,
            None,
            "frame.png",
            "image/png",
            b"png",
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(observed.calls().is_empty());

    let mut files = Files::editor();
    files.file_alive = false;
    let observed = files.clone();
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        64,
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        object_thumbnail_multipart(
            &cookie,
            FILE_A,
            &object_id,
            None,
            "frame.png",
            "image/png",
            b"png",
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(body(response).await.is_nil());
    assert!(observed.calls().is_empty());
}

fn media_object(id: Uuid, file_id: Uuid) -> FileMediaObjectRow {
    FileMediaObjectRow {
        id,
        file_id,
        created_at_ms: NOW,
        deleted_at_ms: None,
        name: "logo".to_owned(),
        width: 640,
        height: 480,
        mtype: "image/png".to_owned(),
        is_local: false,
        media_id: Uuid::from_u128(921),
        thumbnail_id: Some(Uuid::from_u128(922)),
    }
}

#[tokio::test]
async fn clone_file_media_object_copies_the_row_into_the_target() {
    let source_id = Uuid::from_u128(920);
    let mut files = Files::editor();
    files
        .media_objects
        .insert(source_id, media_object(source_id, FILE_B));
    let observed = files.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/clone-file-media-object",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE_A)),
                (Value::kw("is-local"), Value::Bool(true)),
                (Value::kw("id"), Value::Uuid(source_id)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(
        value.get_kw("id").and_then(Value::as_uuid),
        Some(CLONE_MEDIA_ID)
    );
    assert_eq!(
        value.get_kw("file-id").and_then(Value::as_uuid),
        Some(FILE_A)
    );
    assert_eq!(
        value.get_kw("media-id").and_then(Value::as_uuid),
        Some(Uuid::from_u128(921))
    );
    assert_eq!(
        value.get_kw("thumbnail-id").and_then(Value::as_uuid),
        Some(Uuid::from_u128(922))
    );
    assert_eq!(value.get_kw("name").and_then(Value::as_str), Some("logo"));
    assert_eq!(value.get_kw("width").and_then(Value::as_i64), Some(640));
    assert_eq!(value.get_kw("height").and_then(Value::as_i64), Some(480));
    let created_at = Value::Instant(NOW);
    assert_eq!(value.get_kw("created-at"), Some(&created_at));
    assert_eq!(
        observed.calls(),
        vec![Call::CloneFileMediaObject {
            source_id,
            target_file_id: FILE_A,
            is_local: true,
        }]
    );
}

#[tokio::test]
async fn clone_file_media_object_checks_source_and_target_permissions() {
    let source_id = Uuid::from_u128(930);
    let mut files = Files::editor();
    files
        .media_objects
        .insert(source_id, media_object(source_id, FILE_B));
    let observed = files.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/clone-file-media-object",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE_A)),
                (Value::kw("is-local"), Value::Bool(false)),
                (Value::kw("id"), Value::Uuid(Uuid::from_u128(931))),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(observed.calls().is_empty());

    let mut files = Files::editor();
    files.denied.insert(FILE_B);
    files
        .media_objects
        .insert(source_id, media_object(source_id, FILE_B));
    let observed = files.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/clone-file-media-object",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE_A)),
                (Value::kw("is-local"), Value::Bool(false)),
                (Value::kw("id"), Value::Uuid(source_id)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(observed.calls().is_empty());

    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    files
        .media_objects
        .insert(source_id, media_object(source_id, FILE_B));
    let observed = files.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/clone-file-media-object",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE_A)),
                (Value::kw("is-local"), Value::Bool(false)),
                (Value::kw("id"), Value::Uuid(source_id)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(observed.calls().is_empty());
}

#[tokio::test]
async fn get_page_returns_the_first_page_without_shape_thumbnails() {
    let page = Uuid::from_u128(200);
    let shape = Uuid::from_u128(201);
    let mut files = Files::editor();
    files.bundle = Some(bundle_with_pages(
        &[page],
        Value::map([(
            Value::Uuid(page),
            page_with_objects(
                page,
                Value::map([(
                    Value::Uuid(shape),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(shape)),
                        (Value::kw("thumbnail"), Value::str("cached")),
                    ]),
                )]),
            ),
        )]),
    ));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post("/api/main/methods/get-page", Some(&cookie), page_params([])),
    )
    .await;
    let http_status = response.status();
    let page_value = body(response).await;
    assert_eq!(http_status, StatusCode::OK, "{page_value:?}");
    assert_eq!(
        page_value.get_kw("name").and_then(Value::as_str),
        Some("Page-1")
    );
    let shape_value = page_value
        .get_kw("objects")
        .and_then(Value::as_map)
        .and_then(|objects| objects.get(&Value::Uuid(shape)))
        .expect("shape");
    assert!(shape_value.get_kw("thumbnail").is_none());
    assert_eq!(
        shape_value.get_kw("id").and_then(Value::as_uuid),
        Some(shape)
    );
}

#[tokio::test]
async fn get_page_migrates_an_outdated_file_without_persisting() {
    let page = Uuid::from_u128(220);
    let mut files = Files::editor();
    let mut bundle = bundle_with_pages(
        &[page],
        Value::map([(Value::Uuid(page), page_with_objects(page, Value::map([])))]),
    );
    bundle.version = Some(10);
    bundle.migrations = Vec::new();
    bundle.team_features = vec![
        "components/v2".to_owned(),
        "fdata/path-data".to_owned(),
        "fdata/shape-data-type".to_owned(),
    ];
    files.bundle = Some(bundle);
    let calls = files.calls.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post("/api/main/methods/get-page", Some(&cookie), page_params([])),
    )
    .await;
    let http_status = response.status();
    let page_value = body(response).await;
    assert_eq!(http_status, StatusCode::OK, "{page_value:?}");
    assert_eq!(
        page_value.get_kw("name").and_then(Value::as_str),
        Some("Page-1")
    );
    assert!(
        calls.lock().expect("calls").is_empty(),
        "a read-only page must not persist its migration"
    );
}

#[tokio::test]
async fn get_page_honours_share_link_pages_and_the_object_page_rule() {
    let page_one = Uuid::from_u128(210);
    let page_two = Uuid::from_u128(211);
    let share_id = Uuid::from_u128(212);
    let mut files = Files::editor();
    files.permissions = None;
    files.share_links = vec![(share_id, FILE_A, vec![page_one])];
    files.bundle = Some(bundle_with_pages(
        &[page_one, page_two],
        Value::map([
            (
                Value::Uuid(page_one),
                page_with_objects(page_one, Value::map([])),
            ),
            (
                Value::Uuid(page_two),
                page_with_objects(page_two, Value::map([])),
            ),
        ]),
    ));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/get-page",
            Some(&cookie),
            page_params([
                (Value::kw("page-id"), Value::Uuid(page_two)),
                (Value::kw("share-id"), Value::Uuid(share_id)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = send(
        &router,
        post(
            "/api/main/methods/get-page",
            Some(&cookie),
            page_params([
                (Value::kw("page-id"), Value::Uuid(page_one)),
                (Value::kw("share-id"), Value::Uuid(share_id)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = send(
        &router,
        post(
            "/api/main/methods/get-page",
            Some(&cookie),
            page_params([(Value::kw("object-id"), Value::Uuid(Uuid::from_u128(213)))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
}

#[tokio::test]
async fn get_page_prunes_objects_to_the_requested_tree() {
    let page = Uuid::from_u128(220);
    let parent = Uuid::from_u128(221);
    let child = Uuid::from_u128(222);
    let other = Uuid::from_u128(223);
    let mut files = Files::editor();
    files.bundle = Some(bundle_with_pages(
        &[page],
        Value::map([(
            Value::Uuid(page),
            page_with_objects(
                page,
                Value::map([
                    (
                        Value::Uuid(parent),
                        Value::map([
                            (Value::kw("id"), Value::Uuid(parent)),
                            (Value::kw("shapes"), Value::vector([Value::Uuid(child)])),
                        ]),
                    ),
                    (
                        Value::Uuid(child),
                        Value::map([(Value::kw("id"), Value::Uuid(child))]),
                    ),
                    (
                        Value::Uuid(other),
                        Value::map([(Value::kw("id"), Value::Uuid(other))]),
                    ),
                ]),
            ),
        )]),
    ));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-page",
            Some(&cookie),
            page_params([
                (Value::kw("page-id"), Value::Uuid(page)),
                (Value::kw("object-id"), Value::Uuid(parent)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let objects = body(response)
        .await
        .get_kw("objects")
        .and_then(Value::as_map)
        .cloned()
        .expect("objects");
    assert!(objects.get(&Value::Uuid(parent)).is_some());
    assert!(objects.get(&Value::Uuid(child)).is_some());
    assert!(objects.get(&Value::Uuid(other)).is_none());
}

#[tokio::test]
async fn get_page_resolves_a_pointer_page_through_the_fragment() {
    let page = Uuid::from_u128(230);
    let fragment = Uuid::from_u128(231);
    let mut files = Files::editor();
    files.bundle = Some(bundle_with_pages(
        &[page],
        Value::map([(
            Value::Uuid(page),
            Value::Pointer {
                id: Box::new(Value::Uuid(fragment)),
                meta: None,
            },
        )]),
    ));
    files.extra_fragments = Arc::new(BTreeMap::from([(
        (FILE_A, fragment),
        FileFragmentRow {
            id: fragment,
            file_id: FILE_A,
            created_at_ms: NOW - 500,
            backend: FileDataBackend::Db,
            data: Some(blob_value(&page_with_objects(page, Value::map([])))),
            storage_ref_id: None,
        },
    )]));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post("/api/main/methods/get-page", Some(&cookie), page_params([])),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let page_value = body(response).await;
    assert_eq!(page_value.get_kw("id").and_then(Value::as_uuid), Some(page));
    assert_eq!(
        page_value.get_kw("name").and_then(Value::as_str),
        Some("Page-1")
    );
}

#[tokio::test]
async fn thumbnail_data_returns_the_marked_frame_subtree_without_stripping() {
    let page = Uuid::from_u128(300);
    let frame = Uuid::from_u128(301);
    let child = Uuid::from_u128(302);
    let other = Uuid::from_u128(303);
    let media = Uuid::from_u128(304);
    let mut files = Files::editor();
    files.object_thumbnails = BTreeMap::from([(format!("{FILE_A}/{page}/{frame}/frame"), media)]);
    files.bundle = Some(bundle_with_pages(
        &[page],
        Value::map([(
            Value::Uuid(page),
            page_with_objects(
                page,
                Value::map([
                    (
                        Value::Uuid(frame),
                        Value::map([
                            (Value::kw("id"), Value::Uuid(frame)),
                            (Value::kw("type"), Value::kw("frame")),
                            (Value::kw("use-for-thumbnail"), Value::Bool(true)),
                            (Value::kw("shapes"), Value::vector([Value::Uuid(child)])),
                        ]),
                    ),
                    (
                        Value::Uuid(child),
                        Value::map([(Value::kw("id"), Value::Uuid(child))]),
                    ),
                    (
                        Value::Uuid(other),
                        Value::map([(Value::kw("id"), Value::Uuid(other))]),
                    ),
                ]),
            ),
        )]),
    ));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-data-for-thumbnail",
            Some(&cookie),
            page_params([(
                Value::kw("strip-frames-with-thumbnails"),
                Value::Bool(false),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let answer = body(response).await;
    assert_eq!(
        answer.get_kw("file-id").and_then(Value::as_uuid),
        Some(FILE_A)
    );
    assert_eq!(answer.get_kw("revn").and_then(Value::as_i64), Some(7));
    let page_value = answer.get_kw("page").expect("page");
    assert_eq!(
        page_value
            .get_kw("thumbnail-frame-id")
            .and_then(Value::as_uuid),
        Some(frame)
    );
    let objects = page_value
        .get_kw("objects")
        .and_then(Value::as_map)
        .expect("objects");
    assert!(objects.get(&Value::Uuid(frame)).is_some());
    assert!(objects.get(&Value::Uuid(child)).is_some());
    assert!(objects.get(&Value::Uuid(other)).is_none());
    // `false` keeps the frame intact: the stored thumbnail is not injected.
    let frame_value = objects.get(&Value::Uuid(frame)).expect("frame");
    assert!(frame_value.get_kw("thumbnail-id").is_none());
    assert_eq!(
        frame_value
            .get_kw("shapes")
            .and_then(Value::items)
            .map(|items| items.len()),
        Some(1)
    );
}

#[tokio::test]
async fn thumbnail_data_strips_frames_with_stored_thumbnails_by_default() {
    let page = Uuid::from_u128(310);
    let frame = Uuid::from_u128(311);
    let child = Uuid::from_u128(312);
    let media = Uuid::from_u128(313);
    let mut files = Files::editor();
    files.object_thumbnails = BTreeMap::from([(format!("{FILE_A}/{page}/{frame}/frame"), media)]);
    files.bundle = Some(bundle_with_pages(
        &[page],
        Value::map([(
            Value::Uuid(page),
            page_with_objects(
                page,
                Value::ObjectsMap(Map::from_iter([
                    (
                        Value::Uuid(frame),
                        Value::map([
                            (Value::kw("id"), Value::Uuid(frame)),
                            (Value::kw("type"), Value::kw("frame")),
                            (Value::kw("use-for-thumbnail"), Value::Bool(true)),
                            (Value::kw("show-content"), Value::Bool(true)),
                            (
                                Value::kw("points"),
                                Value::vector([
                                    Value::map([
                                        (Value::kw("x"), Value::Double(0.0)),
                                        (Value::kw("y"), Value::Double(0.0)),
                                    ]),
                                    Value::map([
                                        (Value::kw("x"), Value::Double(10.0)),
                                        (Value::kw("y"), Value::Double(10.0)),
                                    ]),
                                ]),
                            ),
                            (Value::kw("shapes"), Value::vector([Value::Uuid(child)])),
                        ]),
                    ),
                    (
                        Value::Uuid(child),
                        Value::map([
                            (Value::kw("id"), Value::Uuid(child)),
                            (
                                Value::kw("points"),
                                Value::vector([
                                    Value::map([
                                        (Value::kw("x"), Value::Double(5.0)),
                                        (Value::kw("y"), Value::Double(5.0)),
                                    ]),
                                    Value::map([
                                        (Value::kw("x"), Value::Double(20.0)),
                                        (Value::kw("y"), Value::Double(30.0)),
                                    ]),
                                ]),
                            ),
                        ]),
                    ),
                ])),
            ),
        )]),
    ));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-data-for-thumbnail",
            Some(&cookie),
            page_params([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let page_value = body(response).await.get_kw("page").cloned().expect("page");
    let objects = page_value.get_kw("objects").expect("objects");
    assert!(
        matches!(objects, Value::ObjectsMap(_)),
        "the objects-map tag must survive the rewrite"
    );
    let frame_value = objects.get(&Value::Uuid(frame)).expect("frame");
    assert_eq!(
        frame_value.get_kw("thumbnail-id").and_then(Value::as_uuid),
        Some(media)
    );
    assert!(
        frame_value
            .get_kw("shapes")
            .and_then(Value::items)
            .is_some_and(|items| items.is_empty()),
        "a stored thumbnail empties the frame shapes"
    );
    let bounds = frame_value.get_kw("children-bounds").expect("bounds");
    assert_eq!(bounds.get_kw("width").and_then(Value::as_f64), Some(20.0));
    assert_eq!(bounds.get_kw("height").and_then(Value::as_f64), Some(30.0));
    assert_eq!(bounds.get_kw("x1").and_then(Value::as_f64), Some(0.0));
    assert_eq!(bounds.get_kw("y2").and_then(Value::as_f64), Some(30.0));
}

#[tokio::test]
async fn thumbnail_data_falls_back_to_the_first_page_without_a_marked_frame() {
    let page_one = Uuid::from_u128(320);
    let page_two = Uuid::from_u128(321);
    let frame = Uuid::from_u128(322);
    let tagged = Uuid::from_u128(323);
    let mut files = Files::editor();
    files.bundle = Some(bundle_with_pages(
        &[page_one, page_two],
        Value::map([
            (
                Value::Uuid(page_one),
                page_with_objects(
                    page_one,
                    Value::map([
                        (
                            Value::Uuid(frame),
                            Value::map([
                                (Value::kw("id"), Value::Uuid(frame)),
                                (Value::kw("type"), Value::kw("frame")),
                                (Value::kw("thumbnail"), Value::str("stale")),
                                (Value::kw("shapes"), Value::vector([Value::Uuid(tagged)])),
                            ]),
                        ),
                        (
                            Value::Uuid(tagged),
                            Value::map([(Value::kw("id"), Value::Uuid(tagged))]),
                        ),
                    ]),
                ),
            ),
            (
                Value::Uuid(page_two),
                page_with_objects(
                    page_two,
                    Value::map([(
                        Value::Uuid(Uuid::from_u128(324)),
                        Value::map([
                            (Value::kw("id"), Value::Uuid(Uuid::from_u128(324))),
                            (Value::kw("type"), Value::kw("frame")),
                        ]),
                    )]),
                ),
            ),
        ]),
    ));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-data-for-thumbnail",
            Some(&cookie),
            page_params([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let page_value = body(response).await.get_kw("page").cloned().expect("page");
    assert_eq!(
        page_value.get_kw("id").and_then(Value::as_uuid),
        Some(page_one)
    );
    assert!(page_value.get_kw("thumbnail-frame-id").is_none());
    let objects = page_value
        .get_kw("objects")
        .and_then(Value::as_map)
        .expect("objects");
    assert!(objects.get(&Value::Uuid(tagged)).is_some());
    let frame_value = objects.get(&Value::Uuid(frame)).expect("frame");
    assert!(frame_value.get_kw("thumbnail").is_none());
    assert_eq!(
        frame_value
            .get_kw("shapes")
            .and_then(Value::items)
            .map(|items| items.len()),
        Some(1)
    );
}

#[tokio::test]
async fn thumbnail_data_resolves_a_pointer_page() {
    let page = Uuid::from_u128(330);
    let fragment = Uuid::from_u128(331);
    let frame = Uuid::from_u128(332);
    let mut files = Files::editor();
    files.bundle = Some(bundle_with_pages(
        &[page],
        Value::map([(
            Value::Uuid(page),
            Value::Pointer {
                id: Box::new(Value::Uuid(fragment)),
                meta: None,
            },
        )]),
    ));
    files.extra_fragments = Arc::new(BTreeMap::from([(
        (FILE_A, fragment),
        FileFragmentRow {
            id: fragment,
            file_id: FILE_A,
            created_at_ms: NOW - 500,
            backend: FileDataBackend::Db,
            data: Some(blob_value(&page_with_objects(
                page,
                Value::map([(
                    Value::Uuid(frame),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(frame)),
                        (Value::kw("type"), Value::kw("frame")),
                        (Value::kw("use-for-thumbnail"), Value::Bool(true)),
                    ]),
                )]),
            ))),
            storage_ref_id: None,
        },
    )]));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-data-for-thumbnail",
            Some(&cookie),
            page_params([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let page_value = body(response).await.get_kw("page").cloned().expect("page");
    assert_eq!(page_value.get_kw("id").and_then(Value::as_uuid), Some(page));
    assert_eq!(
        page_value
            .get_kw("thumbnail-frame-id")
            .and_then(Value::as_uuid),
        Some(frame)
    );
}

#[tokio::test]
async fn thumbnail_data_hides_files_without_a_relation() {
    let page = Uuid::from_u128(340);
    let mut files = Files::editor();
    files.permissions = None;
    files.bundle = Some(bundle_with_pages(
        &[page],
        Value::map([(Value::Uuid(page), page_with_objects(page, Value::map([])))]),
    ));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-data-for-thumbnail",
            Some(&cookie),
            page_params([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn thumbnail_data_accepts_revn_and_rejects_unknown_params() {
    let page = Uuid::from_u128(350);
    let mut files = Files::editor();
    files.bundle = Some(bundle_with_pages(
        &[page],
        Value::map([(Value::Uuid(page), page_with_objects(page, Value::map([])))]),
    ));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-data-for-thumbnail",
            Some(&cookie),
            page_params([(Value::kw("revn"), Value::Integer(7))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-data-for-thumbnail",
            Some(&cookie),
            page_params([(Value::kw("unknown"), Value::Bool(true))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
}

#[tokio::test]
async fn object_thumbnails_answer_the_optional_tag_filter() {
    let frame = Uuid::from_u128(360);
    let icon = Uuid::from_u128(361);
    let frame_media = Uuid::from_u128(362);
    let icon_media = Uuid::from_u128(363);
    let frame_id = format!("{FILE_A}/page/{frame}/frame");
    let icon_id = format!("{FILE_A}/page/{icon}/icon");
    let mut files = Files::editor();
    files.object_thumbnails = BTreeMap::from([
        (frame_id.clone(), frame_media),
        (icon_id.clone(), icon_media),
    ]);
    files.object_thumbnail_tags = BTreeMap::from([
        (frame_id.clone(), "frame".to_owned()),
        (icon_id.clone(), "icon".to_owned()),
    ]);
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-object-thumbnails",
            Some(&cookie),
            page_params([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let thumbnails = body(response)
        .await
        .as_map()
        .cloned()
        .expect("thumbnail map");
    assert_eq!(thumbnails.len(), 2);
    assert_eq!(
        thumbnails
            .get(&Value::str(frame_id))
            .and_then(Value::as_uuid),
        Some(frame_media)
    );

    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-object-thumbnails",
            Some(&cookie),
            page_params([(Value::kw("tag"), Value::str("icon"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let thumbnails = body(response)
        .await
        .as_map()
        .cloned()
        .expect("thumbnail map");
    assert_eq!(thumbnails.len(), 1);
    assert_eq!(
        thumbnails
            .get(&Value::str(icon_id))
            .and_then(Value::as_uuid),
        Some(icon_media)
    );

    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-object-thumbnails",
            Some(&cookie),
            page_params([(Value::kw("tag"), Value::str("missing"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(body(response).await.as_map().is_some_and(Map::is_empty));
}

#[tokio::test]
async fn object_thumbnails_require_a_relation_and_a_short_tag() {
    let mut files = Files::editor();
    files.permissions = None;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-object-thumbnails",
            Some(&cookie),
            page_params([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let mut files = Files::editor();
    files.object_thumbnails = BTreeMap::from([(
        format!("{FILE_A}/page/{}/frame", Uuid::from_u128(370)),
        Uuid::from_u128(371),
    )]);
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-object-thumbnails",
            Some(&cookie),
            page_params([(Value::kw("tag"), Value::str("x".repeat(51)))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
}

#[tokio::test]
async fn delete_object_thumbnail_requires_edition_and_records_the_call() {
    let object_id = format!("{FILE_A}/page/{}/frame", Uuid::from_u128(380));
    let files = Files::editor();
    let observed = files.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file-object-thumbnail",
            Some(&cookie),
            page_params([(Value::kw("object-id"), Value::str(object_id.clone()))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(body(response).await.is_nil());
    assert_eq!(
        observed.calls(),
        vec![Call::DeleteObjectThumbnail {
            file_id: FILE_A,
            object_id,
        }]
    );

    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    let observed = files.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file-object-thumbnail",
            Some(&cookie),
            page_params([(Value::kw("object-id"), Value::str("thumb"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(observed.calls().is_empty());
}

#[tokio::test]
async fn delete_object_thumbnails_checks_every_file_and_validates_the_list() {
    let first = format!("{FILE_A}/page/one/frame");
    let second = format!("{FILE_B}/page/two/frame");
    let files = Files::editor();
    let observed = files.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let object_ids = vec![first.clone(), second.clone(), first.clone()];
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file-object-thumbnails",
            Some(&cookie),
            Value::map([(
                Value::kw("object-ids"),
                Value::vector(object_ids.iter().cloned().map(Value::str)),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(body(response).await.is_nil());
    assert_eq!(
        observed.calls(),
        vec![Call::DeleteObjectThumbnails {
            object_ids: object_ids.clone(),
        }]
    );

    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    let observed = files.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file-object-thumbnails",
            Some(&cookie),
            Value::map([(
                Value::kw("object-ids"),
                Value::vector([Value::str(first.clone())]),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(observed.calls().is_empty());

    let files = Files::editor();
    let observed = files.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let too_many: Vec<Value> = (0..201)
        .map(|index| Value::str(format!("{FILE_A}/page/{index}/frame")))
        .collect();
    let cases = [
        (Value::vector([]), StatusCode::OK),
        (Value::vector(too_many), StatusCode::BAD_REQUEST),
        (
            Value::vector([Value::str("x".repeat(251))]),
            StatusCode::BAD_REQUEST,
        ),
    ];
    for (object_ids, expected) in cases {
        let response = send(
            &router,
            post(
                "/api/main/methods/delete-file-object-thumbnails",
                Some(&cookie),
                Value::map([(Value::kw("object-ids"), object_ids)]),
            ),
        )
        .await;
        assert_eq!(response.status(), expected);
    }
    assert!(observed.calls().is_empty());
}

#[tokio::test]
async fn get_file_fragment_limits_share_links_to_their_pages() {
    let page_one = Uuid::from_u128(240);
    let page_two = Uuid::from_u128(241);
    let fragment_one = Uuid::from_u128(242);
    let fragment_two = Uuid::from_u128(243);
    let share_id = Uuid::from_u128(244);
    let mut files = Files::editor();
    files.permissions = None;
    files.share_links = vec![(share_id, FILE_A, vec![page_one])];
    files.bundle = Some(bundle_with_pages(
        &[page_one, page_two],
        Value::map([
            (
                Value::Uuid(page_one),
                Value::Pointer {
                    id: Box::new(Value::Uuid(fragment_one)),
                    meta: None,
                },
            ),
            (
                Value::Uuid(page_two),
                Value::Pointer {
                    id: Box::new(Value::Uuid(fragment_two)),
                    meta: None,
                },
            ),
        ]),
    ));
    files.extra_fragments = Arc::new(BTreeMap::from([
        (
            (FILE_A, fragment_one),
            FileFragmentRow {
                id: fragment_one,
                file_id: FILE_A,
                created_at_ms: NOW - 500,
                backend: FileDataBackend::Db,
                data: Some(blob_value(&page_with_objects(page_one, Value::map([])))),
                storage_ref_id: None,
            },
        ),
        (
            (FILE_A, fragment_two),
            FileFragmentRow {
                id: fragment_two,
                file_id: FILE_A,
                created_at_ms: NOW - 500,
                backend: FileDataBackend::Db,
                data: Some(blob_value(&page_with_objects(page_two, Value::map([])))),
                storage_ref_id: None,
            },
        ),
    ]));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;

    for (fragment_id, status) in [
        (fragment_two, StatusCode::NOT_FOUND),
        (fragment_one, StatusCode::OK),
    ] {
        let response = send(
            &router,
            post(
                "/api/main/methods/get-file-fragment",
                Some(&cookie),
                Value::map([
                    (Value::kw("file-id"), Value::Uuid(FILE_A)),
                    (Value::kw("fragment-id"), Value::Uuid(fragment_id)),
                    (Value::kw("share-id"), Value::Uuid(share_id)),
                ]),
            ),
        )
        .await;
        assert_eq!(response.status(), status);
    }
}

#[tokio::test]
async fn get_file_fragment_migrates_share_link_files_without_persisting() {
    let page = Uuid::from_u128(245);
    let fragment = Uuid::from_u128(246);
    let share_id = Uuid::from_u128(247);
    let mut files = Files::editor();
    files.permissions = None;
    files.share_links = vec![(share_id, FILE_A, vec![page])];
    let mut bundle = bundle_with_pages(
        &[page],
        Value::map([(
            Value::Uuid(page),
            Value::Pointer {
                id: Box::new(Value::Uuid(fragment)),
                meta: None,
            },
        )]),
    );
    bundle.version = Some(10);
    bundle.migrations = Vec::new();
    bundle.features = vec!["components/v2".to_owned(), "fdata/pointer-map".to_owned()];
    files.bundle = Some(bundle);
    files.extra_fragments = Arc::new(BTreeMap::from([(
        (FILE_A, fragment),
        FileFragmentRow {
            id: fragment,
            file_id: FILE_A,
            created_at_ms: NOW - 500,
            backend: FileDataBackend::Db,
            data: Some(blob_value(&page_with_objects(page, Value::map([])))),
            storage_ref_id: None,
        },
    )]));
    let calls = files.calls.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-fragment",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE_A)),
                (Value::kw("fragment-id"), Value::Uuid(fragment)),
                (Value::kw("share-id"), Value::Uuid(share_id)),
            ]),
        ),
    )
    .await;
    // `check-fragment-scope!` runs after `bfc/get-file :read-only? true`
    // migrated and realized the page pointers, so the reference sees no
    // pointer ids and answers not-found. Mirror that order here.
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(
        calls.lock().expect("calls").is_empty(),
        "a share-link scope check must not persist its migration"
    );
}

fn library_row() -> LibraryRow {
    LibraryRow {
        id: Uuid::from_u128(250),
        features: vec!["components/v2".to_owned()],
        project_id: SOURCE_PROJECT,
        team_id: TEAM,
        created_at_ms: NOW - 3_000,
        modified_at_ms: NOW - 2_000,
        deleted_at_ms: None,
        name: "Shared".to_owned(),
        revn: 4,
        vern: 2,
        is_shared: true,
        version: Some(3),
        synced_at_ms: Some(NOW - 1_000),
        is_indirect: true,
    }
}

#[tokio::test]
async fn get_file_libraries_answers_the_row_and_needs_read_access() {
    let mut files = Files::editor();
    files.libraries = vec![library_row()];
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-libraries",
            Some(&cookie),
            Value::map([(Value::kw("file-id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let libraries = body(response).await;
    let items = libraries.items().expect("vector");
    assert_eq!(items.len(), 1);
    let library = items[0];
    assert_eq!(
        library.get_kw("id").and_then(Value::as_uuid),
        Some(Uuid::from_u128(250))
    );
    assert_eq!(
        library.get_kw("name").and_then(Value::as_str),
        Some("Shared")
    );
    assert_eq!(
        library.get_kw("is-indirect").and_then(|value| match value {
            Value::Bool(value) => Some(*value),
            _ => None,
        }),
        Some(true)
    );
    assert_eq!(
        library.get_kw("synced-at").and_then(Value::as_i64),
        Some(NOW - 1_000)
    );
    assert!(library
        .get_kw("features")
        .and_then(Value::items)
        .is_some_and(|features| features
            .iter()
            .any(|feature| feature.as_str() == Some("components/v2"))));

    let mut files = Files::editor();
    files.permissions = None;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-libraries",
            Some(&cookie),
            Value::map([(Value::kw("file-id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn library_reads_need_a_live_file() {
    let mut files = Files::editor();
    files.info = None;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/has-file-libraries",
            Some(&cookie),
            Value::map([(Value::kw("file-id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn get_library_file_references_lists_using_files() {
    let mut files = Files::editor();
    files.library_references = vec![LibraryReferenceRow {
        id: FILE_B,
        name: "Uses the library".to_owned(),
    }];
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-library-file-references",
            Some(&cookie),
            Value::map([(Value::kw("file-id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let references = body(response).await;
    let items = references.items().expect("vector");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].get_kw("id").and_then(Value::as_uuid), Some(FILE_B));
    assert_eq!(
        items[0].get_kw("name").and_then(Value::as_str),
        Some("Uses the library")
    );
}

#[tokio::test]
async fn get_library_usage_answers_used_in() {
    let mut files = Files::editor();
    files.library_usage = 3;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-library-usage",
            Some(&cookie),
            Value::map([(Value::kw("file-id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let usage = body(response).await;
    assert_eq!(usage.get_kw("used-in").and_then(Value::as_i64), Some(3));
}

#[tokio::test]
async fn has_file_libraries_answers_a_bare_boolean() {
    let mut files = Files::editor();
    files.has_libraries = true;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/has-file-libraries",
            Some(&cookie),
            Value::map([(Value::kw("file-id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Bool(true));
}

const LIBRARY: Uuid = Uuid::from_u128(260);

fn link_params(library_id: Uuid) -> Value {
    Value::map([
        (Value::kw("file-id"), Value::Uuid(FILE_A)),
        (Value::kw("library-id"), Value::Uuid(library_id)),
    ])
}

#[tokio::test]
async fn link_file_to_library_answers_the_dependencies_and_records_the_write() {
    let mut files = Files::editor();
    files.file_teams = vec![(FILE_A, TEAM), (LIBRARY, TEAM)];
    files.dependencies = vec![LIBRARY];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/link-file-to-library",
            Some(&cookie),
            link_params(LIBRARY),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let dependencies = body(response).await;
    assert!(dependencies
        .items()
        .is_some_and(|items| items.iter().any(|item| item.as_uuid() == Some(LIBRARY))));
    assert_eq!(
        files.calls(),
        vec![Call::Link {
            file_id: FILE_A,
            library_id: LIBRARY,
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn link_file_to_library_rejects_self_links_and_cycles() {
    let router = app(Files::editor(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/link-file-to-library",
            Some(&cookie),
            link_params(FILE_A),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("invalid-library"));

    let mut files = Files::editor();
    files.file_teams = vec![(FILE_A, TEAM), (LIBRARY, TEAM)];
    files.dependencies = vec![FILE_A];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/link-file-to-library",
            Some(&cookie),
            link_params(LIBRARY),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("circular-library-reference")
    );
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn link_file_to_library_rejects_a_cross_team_library() {
    let mut files = Files::editor();
    files.file_teams = vec![(FILE_A, TEAM), (LIBRARY, OTHER_TEAM)];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/link-file-to-library",
            Some(&cookie),
            link_params(LIBRARY),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn unlink_file_from_library_answers_empty() {
    let mut files = Files::editor();
    files.file_teams = vec![(FILE_A, TEAM), (LIBRARY, TEAM)];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/unlink-file-from-library",
            Some(&cookie),
            link_params(LIBRARY),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        files.calls(),
        vec![Call::Unlink {
            file_id: FILE_A,
            library_id: LIBRARY,
        }]
    );
}

#[tokio::test]
async fn update_file_library_sync_status_records_now() {
    let mut files = Files::editor();
    files.file_teams = vec![(FILE_A, TEAM), (LIBRARY, TEAM)];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file-library-sync-status",
            Some(&cookie),
            link_params(LIBRARY),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        files.calls(),
        vec![Call::Sync {
            file_id: FILE_A,
            library_id: LIBRARY,
            now_ms: NOW,
        }]
    );
}

fn shared_params(is_shared: bool) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(FILE_A)),
        (Value::kw("is-shared"), Value::Bool(is_shared)),
    ])
}

#[tokio::test]
async fn set_file_shared_toggles_the_flag_and_answers_the_row() {
    let files = Files::editor();
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/set-file-shared",
            Some(&cookie),
            shared_params(true),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let file = body(response).await;
    assert_eq!(file.get_kw("id").and_then(Value::as_uuid), Some(FILE_A));
    assert_eq!(file.get_kw("name").and_then(Value::as_str), Some("Board"));
    assert!(matches!(file.get_kw("is-shared"), Some(Value::Bool(true))));
    assert_eq!(
        files.calls(),
        vec![Call::SetShared {
            file_id: FILE_A,
            is_shared: true,
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn set_file_shared_records_the_file_row_for_audit() {
    let audit = Arc::new(AuditRows::default());
    let router = app_with_files_audit(Files::editor(), audit.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/set-file-shared",
            Some(&cookie),
            shared_params(true),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "set-file-shared")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].props,
        Value::map([
            (Value::kw("id"), Value::Uuid(FILE_A)),
            (Value::kw("is-shared"), Value::Bool(true)),
            (Value::kw("name"), Value::str("Board")),
            (Value::kw("project-id"), Value::Uuid(SOURCE_PROJECT)),
        ])
    );
}

#[tokio::test]
async fn set_file_shared_is_idempotent() {
    let mut files = Files::editor();
    files.shared_state = true;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/set-file-shared",
            Some(&cookie),
            shared_params(true),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(matches!(
        body(response).await.get_kw("is-shared"),
        Some(Value::Bool(true))
    ));
}

#[tokio::test]
async fn set_file_shared_unshares_a_library_with_dependents() {
    let mut files = Files::editor();
    files.shared_state = true;
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/set-file-shared",
            Some(&cookie),
            shared_params(false),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(matches!(
        body(response).await.get_kw("is-shared"),
        Some(Value::Bool(false))
    ));
    assert_eq!(
        files.calls(),
        vec![Call::SetShared {
            file_id: FILE_A,
            is_shared: false,
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn set_file_shared_hides_the_file_from_a_read_only_member() {
    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/set-file-shared",
            Some(&cookie),
            shared_params(true),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn set_file_shared_requires_a_boolean() {
    let router = app(Files::editor(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/set-file-shared",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(FILE_A)),
                (Value::kw("is-shared"), Value::str("yes")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
}

#[tokio::test]
async fn get_team_shared_files_answers_rows_with_summaries() {
    let mut files = summary_files();
    files.team_shared_rows = vec![TeamSharedFileRow {
        id: FILE_A,
        library_file_ids: vec![FILE_B],
    }];
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-team-shared-files",
            Some(&cookie),
            Value::map([(Value::kw("team-id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let payload = body(response).await;
    let rows = payload.items().expect("set of shared files");
    assert_eq!(rows.len(), 1);
    let file = rows[0];
    assert_eq!(file.get_kw("id").and_then(Value::as_uuid), Some(FILE_A));
    assert_eq!(file.get_kw("team-id").and_then(Value::as_uuid), Some(TEAM));
    assert_eq!(file.get_kw("name").and_then(Value::as_str), Some("Landing"));
    assert!(matches!(file.get_kw("is-shared"), Some(Value::Bool(true))));
    assert!(matches!(file.get_kw("deleted-at"), Some(Value::Nil)));
    let library_ids = file
        .get_kw("library-file-ids")
        .and_then(Value::items)
        .expect("library ids");
    assert_eq!(library_ids.len(), 1);
    assert_eq!(library_ids[0].as_uuid(), Some(FILE_B));
    let summary = file
        .get_kw("library-summary")
        .and_then(Value::as_map)
        .expect("library summary");
    assert_eq!(
        summary.get_kw("tokens-count").and_then(Value::as_i64),
        Some(2)
    );
    // The duplicate `components/v2` collapses in the set.
    let features = file
        .get_kw("features")
        .and_then(Value::items)
        .expect("features");
    assert_eq!(features.len(), 1);
}

#[tokio::test]
async fn get_team_shared_files_migrates_an_outdated_file() {
    let mut files = Files::editor();
    let page = Uuid::from_u128(0x50a9e);
    let component = Uuid::from_u128(0x50a9d);
    let data = Value::map([
        (Value::kw("version"), Value::Integer(10)),
        (
            Value::kw("components"),
            Value::map([(
                Value::Uuid(component),
                Value::map([
                    (Value::kw("id"), Value::Uuid(component)),
                    (Value::kw("name"), Value::str("Alpha")),
                    (Value::kw("main-instance-page"), Value::Uuid(page)),
                    (
                        Value::kw("main-instance-id"),
                        Value::Uuid(Uuid::from_u128(0x50a9c)),
                    ),
                ]),
            )]),
        ),
        (Value::kw("pages"), Value::vector([Value::Uuid(page)])),
        (
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page),
                Value::map([
                    (Value::kw("id"), Value::Uuid(page)),
                    (Value::kw("objects"), Value::map([])),
                ]),
            )]),
        ),
    ]);
    let mut row = bundle_row(FileDataBackend::Db, Some(blob_value(&data)));
    row.version = Some(10);
    row.migrations = Vec::new();
    files.bundle = Some(row);
    files.team_shared_rows = vec![TeamSharedFileRow {
        id: FILE_A,
        library_file_ids: Vec::new(),
    }];
    let calls = files.calls.clone();
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-team-shared-files",
            Some(&cookie),
            Value::map([(Value::kw("team-id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    let http_status = response.status();
    let payload = body(response).await;
    assert_eq!(http_status, StatusCode::OK, "{payload:?}");
    let rows = payload.items().expect("set of shared files");
    let summary = rows[0]
        .get_kw("library-summary")
        .and_then(Value::as_map)
        .expect("library summary");
    let components = summary
        .get_kw("components")
        .and_then(Value::as_map)
        .expect("components");
    assert_eq!(components.get_kw("count").and_then(Value::as_i64), Some(1));
    let calls = calls.lock().expect("calls");
    assert_eq!(calls.len(), 1, "{calls:?}");
    let Call::PersistReadMigration {
        file_id, version, ..
    } = &calls[0]
    else {
        panic!("expected a read-migration write, got {:?}", calls[0]);
    };
    assert_eq!(*file_id, FILE_A);
    assert_eq!(*version, i32::try_from(FILE_VERSION).expect("version fits"));
}

#[tokio::test]
async fn get_team_shared_files_stores_the_summary_in_the_cache() {
    let mut files = summary_files();
    files.team_shared_rows = vec![TeamSharedFileRow {
        id: FILE_A,
        library_file_ids: Vec::new(),
    }];
    let cache = MemorySummaryCache::default();
    files.summary_cache = Some(Arc::new(cache.clone()));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-team-shared-files",
            Some(&cookie),
            Value::map([(Value::kw("team-id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let key = file_summary_cache_key(TENANT, FILE_A);
    let raw = cache.get(&key).expect("summary stored");
    let stored = transit::decode(&raw).expect("cached summary is transit");
    assert_eq!(
        stored.get_kw("tokens-count").and_then(Value::as_i64),
        Some(2)
    );
    assert_eq!(cache.writes(), vec![(key, SUMMARY_CACHE_TTL_SECS)]);
}

#[tokio::test]
async fn get_team_shared_files_prefers_the_cached_summary() {
    let mut files = summary_files();
    files.team_shared_rows = vec![TeamSharedFileRow {
        id: FILE_A,
        library_file_ids: Vec::new(),
    }];
    let cache = MemorySummaryCache::default();
    let key = file_summary_cache_key(TENANT, FILE_A);
    cache.insert(
        &key,
        &transit::encode(&Value::map([(
            Value::kw("tokens-count"),
            Value::Integer(99),
        )])),
    );
    files.summary_cache = Some(Arc::new(cache.clone()));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-team-shared-files",
            Some(&cookie),
            Value::map([(Value::kw("team-id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let payload = body(response).await;
    let rows = payload.items().expect("set of shared files");
    assert_eq!(rows.len(), 1);
    let summary = rows[0]
        .get_kw("library-summary")
        .and_then(Value::as_map)
        .expect("library summary");
    assert_eq!(
        summary.get_kw("tokens-count").and_then(Value::as_i64),
        Some(99)
    );
    assert!(cache.writes().is_empty());
}

#[tokio::test]
async fn get_team_shared_files_hides_a_foreign_team() {
    let mut projects = Projects::same_team();
    projects.team_flags = None;
    let router = app(Files::editor(), projects);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-team-shared-files",
            Some(&cookie),
            Value::map([(Value::kw("team-id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn ignore_file_library_sync_status_stamps_the_file() {
    let files = summary_files();
    let until = NOW + 3_600_000;
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/ignore-file-library-sync-status",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE_A)),
                (Value::kw("date"), Value::Instant(until)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let file = body(response).await;
    assert_eq!(file.get_kw("id").and_then(Value::as_uuid), Some(FILE_A));
    assert_eq!(
        file.get_kw("ignore-sync-until").and_then(Value::as_i64),
        Some(until)
    );
    assert_eq!(
        file.get_kw("modified-at").and_then(Value::as_i64),
        Some(NOW)
    );
    assert!(file.get_kw("features").and_then(Value::items).is_some());
    assert_eq!(
        files.calls(),
        vec![Call::IgnoreSync {
            file_id: FILE_A,
            until_ms: until,
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn ignore_file_library_sync_status_needs_edition_rights() {
    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/ignore-file-library-sync-status",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE_A)),
                (Value::kw("date"), Value::Instant(NOW)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(files.calls().is_empty());
}

fn snapshot_row(id: u128, label: &str, created_at_ms: i64) -> SnapshotRow {
    SnapshotRow {
        id: Uuid::from_u128(id),
        label: label.to_owned(),
        revn: 4,
        version: Some(67),
        created_at_ms,
        modified_at_ms: Some(created_at_ms),
        created_by: "user".to_owned(),
        locked_by: None,
        profile_id: Some(PROFILE),
        deleted_at_ms: None,
    }
}

#[tokio::test]
async fn get_file_snapshots_lists_the_rows() {
    let mut files = Files::editor();
    files.snapshots = vec![
        snapshot_row(301, "newest", NOW),
        snapshot_row(300, "older", NOW - 60_000),
    ];
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-snapshots",
            Some(&cookie),
            Value::map([(Value::kw("file-id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows = body(response).await;
    let rows = rows.items().expect("snapshot vector");
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].get_kw("label").and_then(Value::as_str),
        Some("newest")
    );
    assert_eq!(
        rows[0].get_kw("created-by").and_then(Value::as_str),
        Some("user")
    );
    assert_eq!(
        rows[0].get_kw("modified-at").and_then(Value::as_i64),
        Some(NOW)
    );
    assert!(matches!(rows[0].get_kw("locked-by"), Some(Value::Nil)));
    assert!(matches!(rows[0].get_kw("deleted-at"), Some(Value::Nil)));
}

#[tokio::test]
async fn get_file_snapshots_hides_a_foreign_file() {
    let mut files = Files::editor();
    files.permissions = None;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-snapshots",
            Some(&cookie),
            Value::map([(Value::kw("file-id"), Value::Uuid(FILE_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

fn create_snapshot_params(label: Option<&str>) -> Value {
    let mut params = vec![(Value::kw("file-id"), Value::Uuid(FILE_A))];
    if let Some(label) = label {
        params.push((Value::kw("label"), Value::str(label)));
    }
    Value::map(params)
}

#[tokio::test]
async fn create_file_snapshot_stores_the_encoded_file() {
    let mut files = Files::editor();
    let data = Value::map([(
        Value::kw("pages-index"),
        Value::map([(Value::str("page-1"), Value::map([]))]),
    )]);
    let mut bundle = bundle_row(FileDataBackend::Db, Some(blob_value(&data)));
    bundle.migrations = vec!["0030-remove-stroke-per-side-attr".to_owned()];
    files.bundle = Some(bundle);
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-snapshot",
            Some(&cookie),
            create_snapshot_params(Some("Before refactor")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let snapshot = body(response).await;
    let id = snapshot
        .get_kw("id")
        .and_then(Value::as_uuid)
        .expect("snapshot id");
    assert_ne!(id, Uuid::nil());
    assert_eq!(
        snapshot.get_kw("label").and_then(Value::as_str),
        Some("Before refactor")
    );
    assert_eq!(snapshot.get_kw("revn").and_then(Value::as_i64), Some(7));
    assert_eq!(
        snapshot.get_kw("file-id").and_then(Value::as_uuid),
        Some(FILE_A)
    );
    assert_eq!(
        snapshot.get_kw("created-by").and_then(Value::as_str),
        Some("user")
    );
    assert_eq!(
        snapshot.get_kw("created-at").and_then(Value::as_i64),
        Some(NOW)
    );
    let migrations = snapshot
        .get_kw("migrations")
        .and_then(Value::items)
        .expect("migrations");
    assert_eq!(migrations.len(), 1);
    assert_eq!(
        migrations[0].as_str(),
        Some("0030-remove-stroke-per-side-attr")
    );

    let calls = files.calls();
    assert_eq!(calls.len(), 1);
    let Call::SnapshotCreate {
        id: called_id,
        file_id,
        revn,
        label,
        profile_id,
        created_at_ms,
        data_len,
        created_by,
        deleted_at_ms,
        ..
    } = &calls[0]
    else {
        panic!("expected snapshot create, got {:?}", calls[0]);
    };
    assert_eq!(*called_id, id);
    assert_eq!(*file_id, FILE_A);
    assert_eq!(*revn, 7);
    assert_eq!(label, "Before refactor");
    assert_eq!(*profile_id, Some(PROFILE));
    assert_eq!(*created_at_ms, NOW);
    assert!(*data_len > 0);
    assert_eq!(created_by, "user");
    assert!(deleted_at_ms.is_none());
}

#[tokio::test]
async fn create_file_snapshot_generates_a_label_when_omitted() {
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([]))),
    ));
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-snapshot",
            Some(&cookie),
            create_snapshot_params(None),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("label").and_then(Value::as_str),
        Some("snapshot-2023-11-14-22-13-20")
    );
}

#[tokio::test]
async fn create_file_snapshot_needs_edition_rights() {
    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([]))),
    ));
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-snapshot",
            Some(&cookie),
            create_snapshot_params(Some("Nope")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn create_file_snapshot_stops_at_the_file_quota() {
    let mut files = Files::editor();
    files.snapshot_counts = SnapshotCounts {
        per_file: 3,
        per_team: 0,
    };
    files.snapshot_quota = Some((3, 100));
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([]))),
    ));
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-snapshot",
            Some(&cookie),
            create_snapshot_params(Some("Over")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(code(&error), Some("max-quote-reached"));
    assert_eq!(
        error.get_kw("target").and_then(Value::as_str),
        Some("snapshots-per-file")
    );
    assert_eq!(error.get_kw("quote").and_then(Value::as_i64), Some(3));
    assert_eq!(error.get_kw("count").and_then(Value::as_i64), Some(3));
    assert!(files.calls().is_empty());
}

#[derive(Default)]
struct SnapshotQuotes {
    limits: BTreeMap<QuoteTarget, i64>,
    usage: BTreeMap<QuoteTarget, i64>,
}

#[async_trait::async_trait]
impl QuoteStore for SnapshotQuotes {
    async fn limit(
        &self,
        target: QuoteTarget,
        _request: &QuoteRequest,
    ) -> Result<Option<i64>, Cause> {
        Ok(self.limits.get(&target).copied())
    }

    async fn usage(&self, target: QuoteTarget, _request: &QuoteRequest) -> Result<i64, Cause> {
        Ok(self.usage.get(&target).copied().unwrap_or(0))
    }
}

#[tokio::test]
async fn create_file_snapshot_uses_the_quote_engine_per_file() {
    let mut files = Files::editor();
    files.snapshot_quotes = Some(Arc::new(QuoteChecker::new(Arc::new(SnapshotQuotes {
        limits: BTreeMap::from([(QuoteTarget::SnapshotsPerFile, 2)]),
        usage: BTreeMap::from([(QuoteTarget::SnapshotsPerFile, 2)]),
    }))));
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([]))),
    ));
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-snapshot",
            Some(&cookie),
            create_snapshot_params(Some("Over")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(code(&error), Some("max-quote-reached"));
    assert_eq!(
        error.get_kw("target").and_then(Value::as_str),
        Some("snapshots-per-file")
    );
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn create_file_snapshot_uses_the_quote_engine_per_team() {
    let mut files = Files::editor();
    files.snapshot_quotes = Some(Arc::new(QuoteChecker::new(Arc::new(SnapshotQuotes {
        limits: BTreeMap::from([
            (QuoteTarget::SnapshotsPerFile, 100),
            (QuoteTarget::SnapshotsPerTeam, 4),
        ]),
        usage: BTreeMap::from([(QuoteTarget::SnapshotsPerTeam, 4)]),
    }))));
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([]))),
    ));
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-snapshot",
            Some(&cookie),
            create_snapshot_params(Some("Over")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(code(&error), Some("max-quote-reached"));
    assert_eq!(
        error.get_kw("target").and_then(Value::as_str),
        Some("snapshots-per-team")
    );
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn create_file_snapshot_stops_at_the_team_quota() {
    let mut files = Files::editor();
    files.snapshot_counts = SnapshotCounts {
        per_file: 0,
        per_team: 5,
    };
    files.snapshot_quota = Some((100, 5));
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([]))),
    ));
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-snapshot",
            Some(&cookie),
            create_snapshot_params(Some("Over")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(code(&error), Some("max-quote-reached"));
    assert_eq!(
        error.get_kw("target").and_then(Value::as_str),
        Some("snapshots-per-team")
    );
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn create_file_snapshot_requires_a_session() {
    let files = Files::editor();
    let router = app(files, Projects::same_team());
    let response = send(
        &router,
        post(
            "/api/main/methods/create-file-snapshot",
            None,
            create_snapshot_params(Some("No session")),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(code(&body(response).await), Some("authentication-required"));
}

#[tokio::test]
async fn restore_file_snapshot_backs_up_and_restores() {
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([]))),
    ));
    files.snapshot_bundle = Some(snapshot_bundle_row(Value::map([(
        Value::kw("pages-index"),
        Value::map([]),
    )])));
    let published = Arc::new(Published::default());
    let router = app_with_notifier(files.clone(), Projects::same_team(), published.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/restore-file-snapshot",
            Some(&cookie),
            snapshot_preview_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(matches!(body(response).await, Value::Nil));

    let calls = files.calls();
    assert_eq!(calls.len(), 2);
    let Call::SnapshotCreate {
        file_id,
        revn,
        label,
        created_by,
        deleted_at_ms,
        ..
    } = &calls[0]
    else {
        panic!("expected backup create, got {:?}", calls[0]);
    };
    assert_eq!(*file_id, FILE_A);
    assert_eq!(*revn, 7);
    assert_eq!(label, "snapshot-2023-11-14-22-13-20");
    assert_eq!(created_by, "system");
    assert_eq!(*deleted_at_ms, Some(NOW + 7 * DAY_MS));
    let Call::SnapshotRestore {
        snapshot_id: restored_id,
        expected_revn,
        version,
        modified_at_ms,
        data_len,
        ..
    } = &calls[1]
    else {
        panic!("expected restore, got {:?}", calls[1]);
    };
    assert_eq!(*restored_id, snapshot_id());
    assert_eq!(*expected_revn, 7);
    assert_eq!(*version, Some(67));
    assert_eq!(*modified_at_ms, NOW - 30_000);
    assert!(*data_len > 0);

    let messages = published.messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].0, FILE_A);
    assert_eq!(
        messages[0].1.get_kw("type").and_then(Value::as_keyword),
        Some("file-restored")
    );
    assert_eq!(
        messages[0].1.get_kw("file-id").and_then(Value::as_uuid),
        Some(FILE_A)
    );
    assert_eq!(
        messages[0].1.get_kw("vern").and_then(Value::as_i64),
        Some(i64::from(
            i32::try_from(NOW.rem_euclid(i64::from(i32::MAX))).unwrap()
        ))
    );
}

#[tokio::test]
async fn restore_file_snapshot_uses_the_team_plan_for_the_backup() {
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([]))),
    ));
    files.snapshot_bundle = Some(snapshot_bundle_row(Value::map([(
        Value::kw("pages-index"),
        Value::map([]),
    )])));
    files.subscription = Some(TeamSubscription {
        kind: "enterprise".to_owned(),
        status: "active".to_owned(),
    });
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/restore-file-snapshot",
            Some(&cookie),
            snapshot_preview_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(matches!(body(response).await, Value::Nil));

    let calls = files.calls();
    let Call::SnapshotCreate { deleted_at_ms, .. } = &calls[0] else {
        panic!("expected backup create, got {:?}", calls[0]);
    };
    assert_eq!(*deleted_at_ms, Some(NOW + 90 * DAY_MS));
}

#[tokio::test]
async fn restore_file_snapshot_rejects_a_missing_snapshot() {
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(
        FileDataBackend::Db,
        Some(blob_value(&Value::map([]))),
    ));
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/restore-file-snapshot",
            Some(&cookie),
            snapshot_preview_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("snapshot-not-found"));
    assert_eq!(files.calls().len(), 1, "backup still runs first");
}

#[tokio::test]
async fn restore_file_snapshot_needs_edition_rights() {
    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/restore-file-snapshot",
            Some(&cookie),
            snapshot_preview_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn restore_file_snapshot_requires_a_session() {
    let files = Files::editor();
    let router = app(files, Projects::same_team());
    let response = send(
        &router,
        post(
            "/api/main/methods/restore-file-snapshot",
            None,
            snapshot_preview_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(code(&body(response).await), Some("authentication-required"));
}

fn snapshot_id() -> Uuid {
    Uuid::from_u128(400)
}

#[tokio::test]
async fn update_file_snapshot_relabels_and_answers_true() {
    let mut files = Files::editor();
    files.snapshots = vec![snapshot_row(400, "before", NOW - 60_000)];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file-snapshot",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(snapshot_id())),
                (Value::kw("label"), Value::str("after")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(matches!(body(response).await, Value::Bool(true)));
    assert_eq!(
        files.calls(),
        vec![Call::SnapshotUpdate {
            id: snapshot_id(),
            file_id: FILE_A,
            label: "after".to_owned(),
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn update_file_snapshot_rejects_a_blank_label() {
    let mut files = Files::editor();
    files.snapshots = vec![snapshot_row(400, "before", NOW - 60_000)];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file-snapshot",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(snapshot_id())),
                (Value::kw("label"), Value::str("   ")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn update_file_snapshot_hides_an_unknown_snapshot() {
    let files = Files::editor();
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-file-snapshot",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(snapshot_id())),
                (Value::kw("label"), Value::str("after")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn delete_file_snapshot_soft_deletes_and_queues_the_task() {
    let mut files = Files::editor();
    files.snapshots = vec![snapshot_row(400, "keep", NOW - 60_000)];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file-snapshot",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(snapshot_id()))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(matches!(body(response).await, Value::Bool(true)));
    assert_eq!(
        files.calls(),
        vec![Call::SnapshotDelete {
            id: snapshot_id(),
            file_id: FILE_A,
            deleted_at_ms: NOW + 7 * DAY_MS,
            queue: format!("{TENANT}:default"),
        }]
    );
}

#[tokio::test]
async fn delete_file_snapshot_uses_the_team_plan_retention() {
    let mut files = Files::editor();
    files.snapshots = vec![snapshot_row(400, "keep", NOW - 60_000)];
    files.subscription = Some(TeamSubscription {
        kind: "unlimited".to_owned(),
        status: "active".to_owned(),
    });
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file-snapshot",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(snapshot_id()))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(matches!(body(response).await, Value::Bool(true)));
    assert_eq!(
        files.calls(),
        vec![Call::SnapshotDelete {
            id: snapshot_id(),
            file_id: FILE_A,
            deleted_at_ms: NOW + 30 * DAY_MS,
            queue: format!("{TENANT}:default"),
        }]
    );
}

#[tokio::test]
async fn delete_file_snapshot_rejects_a_system_snapshot() {
    let mut files = Files::editor();
    let mut row = snapshot_row(400, "system", NOW - 60_000);
    row.created_by = "system".to_owned();
    files.snapshots = vec![row];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file-snapshot",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(snapshot_id()))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("system-snapshots-cant-be-deleted")
    );
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn delete_file_snapshot_rejects_a_lock_held_by_someone_else() {
    let mut files = Files::editor();
    let mut row = snapshot_row(400, "locked", NOW - 60_000);
    row.locked_by = Some(Uuid::from_u128(99));
    files.snapshots = vec![row];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-file-snapshot",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(snapshot_id()))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("snapshot-is-locked"));
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn lock_file_snapshot_requires_the_creator() {
    let mut files = Files::editor();
    let mut row = snapshot_row(400, "mine", NOW - 60_000);
    row.profile_id = Some(Uuid::from_u128(99));
    files.snapshots = vec![row];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/lock-file-snapshot",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(snapshot_id()))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("only-creator-can-lock"));
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn lock_file_snapshot_marks_the_row() {
    let mut files = Files::editor();
    files.snapshots = vec![snapshot_row(400, "mine", NOW - 60_000)];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/lock-file-snapshot",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(snapshot_id()))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(matches!(body(response).await, Value::Bool(true)));
    assert_eq!(
        files.calls(),
        vec![Call::SnapshotLock {
            id: snapshot_id(),
            profile_id: PROFILE,
        }]
    );
}

#[tokio::test]
async fn unlock_file_snapshot_clears_the_lock() {
    let mut files = Files::editor();
    let mut row = snapshot_row(400, "mine", NOW - 60_000);
    row.locked_by = Some(PROFILE);
    files.snapshots = vec![row];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/unlock-file-snapshot",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(snapshot_id()))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(matches!(body(response).await, Value::Bool(true)));
    assert_eq!(
        files.calls(),
        vec![Call::SnapshotUnlock { id: snapshot_id() }]
    );
}

#[tokio::test]
async fn unlock_file_snapshot_rejects_an_unlocked_row() {
    let mut files = Files::editor();
    files.snapshots = vec![snapshot_row(400, "mine", NOW - 60_000)];
    let router = app(files.clone(), Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/unlock-file-snapshot",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(snapshot_id()))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("snapshot-not-locked"));
    assert!(files.calls().is_empty());
}

fn snapshot_bundle_row(data: Value) -> SnapshotBundleRow {
    SnapshotBundleRow {
        id: snapshot_id(),
        revn: 3,
        version: Some(67),
        features: vec!["components/v2".to_owned()],
        migrations: Some(vec!["0030-remove-stroke-per-side-attr".to_owned()]),
        modified_at_ms: NOW - 30_000,
        backend: FileDataBackend::Db,
        data: Some(blob_value(&data)),
        storage_ref_id: None,
    }
}

fn snapshot_preview_params() -> Value {
    Value::map([
        (Value::kw("file-id"), Value::Uuid(FILE_A)),
        (Value::kw("id"), Value::Uuid(snapshot_id())),
    ])
}

#[tokio::test]
async fn get_file_snapshot_overlays_the_snapshot_fields() {
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(FileDataBackend::Db, None));
    files.snapshot_bundle = Some(snapshot_bundle_row(Value::map([(
        Value::kw("pages-index"),
        Value::map([(Value::str("page"), Value::map([]))]),
    )])));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-snapshot",
            Some(&cookie),
            snapshot_preview_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let file = body(response).await;
    assert_eq!(file.get_kw("id").and_then(Value::as_uuid), Some(FILE_A));
    assert_eq!(file.get_kw("name").and_then(Value::as_str), Some("Landing"));
    assert_eq!(file.get_kw("revn").and_then(Value::as_i64), Some(3));
    assert_eq!(file.get_kw("version").and_then(Value::as_i64), Some(67));
    let vern = file.get_kw("vern").and_then(Value::as_i64).expect("vern");
    assert!((0..100_000).contains(&vern));
    let features = file.get_kw("features").expect("features");
    assert!(
        matches!(features, Value::Set(items) if items.len() == 1),
        "one snapshot feature"
    );
    let migrations = file
        .get_kw("migrations")
        .and_then(Value::items)
        .expect("migrations");
    assert_eq!(migrations.len(), 1);
    assert_eq!(
        migrations[0].as_str(),
        Some("0030-remove-stroke-per-side-attr")
    );
    let data = file.get_kw("data").expect("data");
    assert!(matches!(data.get_kw("pages-index"), Some(Value::Map(_))));
    assert!(matches!(file.get_kw("permissions"), Some(Value::Map(_))));
}

#[tokio::test]
async fn get_file_snapshot_reports_a_missing_row() {
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(FileDataBackend::Db, None));
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-snapshot",
            Some(&cookie),
            snapshot_preview_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("snapshot-not-found"));
}

#[tokio::test]
async fn get_file_snapshot_hides_a_foreign_file() {
    let mut files = Files::editor();
    files.permissions = None;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-snapshot",
            Some(&cookie),
            snapshot_preview_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn get_file_snapshot_reads_a_storage_blob() {
    let object_id = Uuid::from_u128(500);
    let data = Value::map([(Value::kw("pages-index"), Value::map([]))]);
    let blobs = Arc::new(Blobs::with(object_id, blob_value(&data)));
    let mut files = Files::editor();
    files.bundle = Some(bundle_row(FileDataBackend::Db, None));
    files.snapshot_bundle = Some(SnapshotBundleRow {
        storage_ref_id: Some(object_id.to_string()),
        backend: FileDataBackend::Storage,
        data: None,
        ..snapshot_bundle_row(data)
    });
    let router = app_with_blobs(files, Projects::same_team(), Some(blobs));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-file-snapshot",
            Some(&cookie),
            snapshot_preview_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let file = body(response).await;
    assert!(matches!(
        file.get_kw("data")
            .and_then(|data| data.get_kw("pages-index")),
        Some(Value::Map(_))
    ));
}

fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([png_channel(x), png_channel(y), 64])
    });
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(image)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("png");
    bytes
}

fn png_channel(value: u32) -> u8 {
    u8::try_from(value % 256).expect("modulo 256 fits a byte")
}

fn media_upload_multipart(
    cookie: &str,
    file_id: Uuid,
    name: &str,
    is_local: bool,
    filename: &str,
    mtype: &str,
    bytes: &[u8],
) -> Request<Body> {
    let boundary = "rust-media-upload-boundary";
    let mut body = Vec::new();
    for (field, value) in [
        ("file-id".to_owned(), file_id.to_string()),
        ("is-local".to_owned(), is_local.to_string()),
        ("name".to_owned(), name.to_owned()),
    ] {
        body.extend(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"\r\n\r\n{value}\r\n"
            )
            .bytes(),
        );
    }
    body.extend(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"content\"; \
             filename=\"{filename}\"\r\nContent-Type: {mtype}\r\n\r\n"
        )
        .bytes(),
    );
    body.extend(bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").bytes());
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/upload-file-media-object")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .header(header::COOKIE, cookie)
        .body(Body::from(body))
        .expect("request")
}

#[tokio::test]
async fn upload_file_media_object_stores_a_small_raster_without_a_thumbnail() {
    let files = Files::editor();
    let observed = files.clone();
    let media = Media::new(UPLOAD_MEDIA_ID);
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
    );
    let cookie = login_cookie(&router).await;
    let png = png_bytes(20, 10);
    let response = send(
        &router,
        media_upload_multipart(
            &cookie,
            FILE_A,
            "logo.png",
            true,
            "logo.png",
            "image/png",
            &png,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(
        value.get_kw("id").and_then(Value::as_uuid),
        Some(UPLOADED_MEDIA_ROW)
    );
    assert_eq!(
        value.get_kw("file-id").and_then(Value::as_uuid),
        Some(FILE_A)
    );
    assert_eq!(
        value.get_kw("name").and_then(Value::as_str),
        Some("logo.png")
    );
    assert_eq!(value.get_kw("width").and_then(Value::as_i64), Some(20));
    assert_eq!(value.get_kw("height").and_then(Value::as_i64), Some(10));
    assert_eq!(
        value.get_kw("mtype").and_then(Value::as_str),
        Some("image/png")
    );
    assert_eq!(value.get_kw("is-local"), Some(&Value::Bool(true)));
    assert_eq!(
        value.get_kw("media-id").and_then(Value::as_uuid),
        Some(UPLOAD_MEDIA_ID)
    );
    assert_eq!(value.get_kw("thumbnail-id"), Some(&Value::Nil));

    let calls = media.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].bucket, MediaBucket::Media);
    assert_eq!(calls[0].mtype, "image/png");
    assert_eq!(calls[0].content, png);
    assert_eq!(
        observed.calls(),
        vec![Call::InsertFileMediaObject {
            file_id: FILE_A,
            is_local: true,
            name: "logo.png".to_owned(),
            media_id: UPLOAD_MEDIA_ID,
            thumbnail_id: None,
            width: 20,
            height: 10,
            mtype: "image/png".to_owned(),
        }]
    );
}

#[tokio::test]
async fn upload_file_media_object_checks_the_team_byte_quote() {
    let mut files = Files::editor();
    files.media_quotes = Some(Arc::new(QuoteChecker::new(Arc::new(SnapshotQuotes {
        limits: BTreeMap::from([(QuoteTarget::MediaStorageBytesPerTeam, 500)]),
        usage: BTreeMap::from([(QuoteTarget::MediaStorageBytesPerTeam, 500)]),
    }))));
    let observed = files.clone();
    let media = Media::new(UPLOAD_MEDIA_ID);
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
    );
    let cookie = login_cookie(&router).await;
    let png = png_bytes(20, 10);
    let response = send(
        &router,
        media_upload_multipart(
            &cookie,
            FILE_A,
            "logo.png",
            true,
            "logo.png",
            "image/png",
            &png,
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let value = body(response).await;
    assert_eq!(code(&value), Some("max-quote-reached"));
    assert_eq!(
        value.get_kw("target").and_then(Value::as_str),
        Some("media-storage-bytes-per-team")
    );
    assert!(observed.calls().is_empty());
    assert!(media.calls().is_empty());
}

#[tokio::test]
async fn upload_file_media_object_generates_a_jpeg_thumbnail_for_large_images() {
    let files = Files::editor();
    let media = Media::sequence(&[UPLOAD_MEDIA_ID, UPLOAD_THUMBNAIL_ID]);
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
    );
    let cookie = login_cookie(&router).await;
    let png = png_bytes(400, 200);
    let response = send(
        &router,
        media_upload_multipart(
            &cookie,
            FILE_A,
            "photo.png",
            false,
            "photo.png",
            "image/png",
            &png,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(value.get_kw("width").and_then(Value::as_i64), Some(400));
    assert_eq!(value.get_kw("height").and_then(Value::as_i64), Some(200));
    assert_eq!(
        value.get_kw("thumbnail-id").and_then(Value::as_uuid),
        Some(UPLOAD_THUMBNAIL_ID)
    );

    let calls = media.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].bucket, MediaBucket::Media);
    assert_eq!(calls[0].mtype, "image/png");
    assert_eq!(calls[0].content, png);
    assert_eq!(calls[1].bucket, MediaBucket::Media);
    assert_eq!(calls[1].mtype, "image/jpeg");
    let thumbnail =
        image::load_from_memory_with_format(&calls[1].content, image::ImageFormat::Jpeg)
            .expect("jpeg thumbnail");
    assert_eq!((thumbnail.width(), thumbnail.height()), (100, 50));
}

#[tokio::test]
async fn upload_file_media_object_sanitises_svg_and_reads_the_viewbox() {
    let files = Files::editor();
    let media = Media::new(UPLOAD_MEDIA_ID);
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
    );
    let cookie = login_cookie(&router).await;
    let svg = br#"<svg viewBox="0 0 320 240"><script>alert(1)</script><rect width="10" height="10" onclick="x()"/></svg>"#;
    let response = send(
        &router,
        media_upload_multipart(
            &cookie,
            FILE_A,
            "art.svg",
            true,
            "art.svg",
            "image/svg+xml",
            svg,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(value.get_kw("width").and_then(Value::as_i64), Some(320));
    assert_eq!(value.get_kw("height").and_then(Value::as_i64), Some(240));
    assert_eq!(
        value.get_kw("mtype").and_then(Value::as_str),
        Some("image/svg+xml")
    );
    assert_eq!(value.get_kw("thumbnail-id"), Some(&Value::Nil));

    let calls = media.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].mtype, "image/svg+xml");
    let stored = String::from_utf8(calls[0].content.clone()).expect("utf8 svg");
    assert!(!stored.contains("script"));
    assert!(!stored.contains("onclick"));
    assert!(stored.contains("<rect"));
}

#[tokio::test]
#[allow(clippy::too_many_lines, reason = "six rejection branches, one router")]
async fn upload_file_media_object_rejects_bad_uploads() {
    let files = Files::editor();
    let observed = files.clone();
    let media = Media::new(UPLOAD_MEDIA_ID);
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        media_upload_multipart(
            &cookie,
            FILE_A,
            "a.txt",
            true,
            "a.txt",
            "text/plain",
            b"nope",
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("media-type-not-allowed"));

    let response = send(
        &router,
        media_upload_multipart(
            &cookie,
            FILE_A,
            "mislabelled.jpg",
            true,
            "mislabelled.jpg",
            "image/jpeg",
            &png_bytes(2, 2),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("media-type-mismatch"));
    assert!(media.calls().is_empty());
    assert!(observed.calls().is_empty());

    let files = Files::editor();
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        8,
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        media_upload_multipart(
            &cookie,
            FILE_A,
            "big.png",
            true,
            "big.png",
            "image/png",
            b"more-than-eight-bytes",
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("media-max-file-size-reached")
    );

    let long_name = "n".repeat(FILE_NAME_MAX + 1);
    let files = Files::editor();
    let router = app_with_media(
        files,
        Projects::same_team(),
        None,
        Some(Arc::new(media.clone())),
        BTreeSet::new(),
        "http://localhost:3449",
        rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE,
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        media_upload_multipart(
            &cookie,
            FILE_A,
            &long_name,
            true,
            "a.png",
            "image/png",
            &png_bytes(2, 2),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));

    let mut files = Files::editor();
    files.permissions = Some(RoleFlags::default());
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        media_upload_multipart(
            &cookie,
            FILE_A,
            "a.png",
            true,
            "a.png",
            "image/png",
            &png_bytes(2, 2),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let mut files = Files::editor();
    files.info = None;
    let router = app(files, Projects::same_team());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        media_upload_multipart(
            &cookie,
            FILE_A,
            "a.png",
            true,
            "a.png",
            "image/png",
            &png_bytes(2, 2),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[test]
fn update_file_declares_the_climit_buckets_in_wrapping_order() {
    let mut registry = Registry::new();
    UpdateFileCommands::new(Arc::new(Files::editor()), Arc::new(Updates::default()))
        .register(&mut registry);
    let command = registry.get("update-file").expect("update-file");
    assert_eq!(
        command.climits,
        vec![
            ClimitLimit::global("update-file/global"),
            ClimitLimit::profile("update-file/by-profile"),
        ]
    );
}
