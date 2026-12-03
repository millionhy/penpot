//! `export-binfile` through the real router (M148).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use binfile::{ExportFile, FileEntry, SharedLibraryFile};
use http_body_util::BodyExt;
use rpc::commands::audit::{AuditRow, AuditStore};
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::commands::binfile::{
    BinfileCommands, BinfileImportCommands, BinfileImportSessions, BinfileImportStorage,
    BinfileImportStore, BinfileSource, BinfileStorage, StoredObject, EXPORT_TTL_MS,
};
use rpc::commands::clone_template::{CloneTemplateCommands, TemplateSource};
use rpc::commands::dashboard::ProjectRow;
use rpc::commands::files::{FileBlobStore, FileMediaObjectRow, LibraryRow, UploadSessionChunks};
use rpc::commands::projects::{
    AllProjectRow, ProjectCopy, ProjectDetail, ProjectFileRow, ProjectStore, RoleFlags,
};
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "binfile-test-secret";
const EMAIL: &str = "user@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const PUBLIC_URI: &str = "http://localhost:3450";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const TEAM: Uuid = Uuid::from_u128(3);
const PROJECT: Uuid = Uuid::from_u128(4);
const FILE: Uuid = Uuid::from_u128(5);
const PAGE: Uuid = Uuid::from_u128(6);
const MEDIA: Uuid = Uuid::from_u128(7);
const OBJECT: Uuid = Uuid::from_u128(8);
const FRAME: Uuid = Uuid::from_u128(9);
const THUMB: Uuid = Uuid::from_u128(10);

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
        default_project_id: Some(PROJECT),
        default_team_id: Some(TEAM),
        created_at_ms: NOW,
        modified_at_ms: NOW,
        props: Value::map([]),
    }
}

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

struct Source {
    can_read: bool,
    files: BTreeMap<Uuid, ExportFile>,
    media: Vec<FileMediaObjectRow>,
    thumbnails: BTreeMap<String, Uuid>,
    libraries: Vec<Uuid>,
    direct: BTreeMap<Uuid, Vec<LibraryRow>>,
}

#[async_trait::async_trait]
impl BinfileSource for Source {
    async fn can_read(&self, _profile_id: Uuid, _file_id: Uuid) -> Result<bool, Cause> {
        Ok(self.can_read)
    }

    async fn load(&self, file_id: Uuid) -> Result<Option<ExportFile>, Cause> {
        Ok(self.files.get(&file_id).cloned())
    }

    async fn media(&self, _ids: &[Uuid]) -> Result<Vec<FileMediaObjectRow>, Cause> {
        Ok(self.media.clone())
    }

    async fn thumbnails(&self, _file_id: Uuid) -> Result<BTreeMap<String, Uuid>, Cause> {
        Ok(self.thumbnails.clone())
    }

    async fn libraries(&self, _ids: &[Uuid]) -> Result<Vec<Uuid>, Cause> {
        Ok(self.libraries.clone())
    }

    async fn direct_libraries(&self, file_id: Uuid) -> Result<Vec<LibraryRow>, Cause> {
        Ok(self.direct.get(&file_id).cloned().unwrap_or_default())
    }
}

#[derive(Default)]
struct Storage {
    puts: Mutex<Vec<(Vec<u8>, i64)>>,
    objects: BTreeMap<Uuid, StoredObject>,
}

#[async_trait::async_trait]
impl BinfileStorage for Storage {
    async fn put_export(&self, content: Vec<u8>, touched_at_ms: i64) -> Result<Uuid, String> {
        self.puts
            .lock()
            .expect("puts")
            .push((content, touched_at_ms));
        Ok(OBJECT)
    }

    async fn read_object(&self, id: Uuid) -> Result<Option<StoredObject>, String> {
        Ok(self.objects.get(&id).cloned())
    }
}

struct Harness {
    router: Router,
    storage: Arc<Storage>,
}

struct Setup {
    can_read: bool,
    data: Value,
    media: Vec<FileMediaObjectRow>,
    thumbnails: BTreeMap<String, Uuid>,
    objects: BTreeMap<Uuid, StoredObject>,
    libraries: Vec<Uuid>,
    library_data: BTreeMap<Uuid, Value>,
    direct: BTreeMap<Uuid, Vec<LibraryRow>>,
    extra_files: Vec<Uuid>,
}

impl Setup {
    fn new(data: Value) -> Self {
        Self {
            can_read: true,
            data,
            media: Vec::new(),
            thumbnails: BTreeMap::new(),
            objects: BTreeMap::new(),
            libraries: Vec::new(),
            library_data: BTreeMap::new(),
            direct: BTreeMap::new(),
            extra_files: Vec::new(),
        }
    }
}

fn app(setup: Setup) -> Harness {
    let Setup {
        can_read,
        data,
        media,
        thumbnails,
        objects,
        libraries,
        library_data,
        direct,
        extra_files,
    } = setup;
    let storage = Arc::new(Storage {
        puts: Mutex::new(Vec::new()),
        objects,
    });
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
    let mut files = BTreeMap::from([(FILE, export_file(FILE, "Example", data))]);
    for id in extra_files {
        files.insert(id, export_file(id, "Library", empty_file_data()));
    }
    for (id, data) in library_data {
        files.insert(id, export_file(id, "Library", data));
    }
    BinfileCommands {
        source: Arc::new(Source {
            can_read,
            files,
            media,
            thumbnails,
            libraries,
            direct,
        }),
        storage: storage.clone(),
        public_uri: PUBLIC_URI.to_owned(),
        version: "2.19.0".to_owned(),
    }
    .register(&mut registry);
    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    Harness {
        router: build_router(AppState::new(registry).with_resolver(Arc::new(resolver))),
        storage,
    }
}

fn export_file(id: Uuid, name: &str, data: Value) -> ExportFile {
    ExportFile {
        entry: FileEntry {
            id,
            name: name.to_owned(),
            revn: 1,
            vern: Some(1),
            created_at_ms: NOW,
            modified_at_ms: NOW,
            project_id: Some(PROJECT),
            team_id: Some(TEAM),
            is_shared: Some(false),
            has_media_trimmed: Some(false),
            version: None,
            features: Vec::new(),
        },
        data,
    }
}

fn empty_file_data() -> Value {
    Value::map([
        (Value::kw("pages"), Value::vector([])),
        (Value::kw("pages-index"), Value::map([])),
    ])
}

fn file_data() -> Value {
    Value::map([
        (Value::kw("pages"), Value::vector([Value::Uuid(PAGE)])),
        (
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(PAGE),
                Value::map([
                    (Value::kw("id"), Value::Uuid(PAGE)),
                    (Value::kw("name"), Value::str("Page 1")),
                    (Value::kw("objects"), Value::map([])),
                ]),
            )]),
        ),
    ])
}

fn file_data_with_media() -> Value {
    let mut data = file_data();
    if let Value::Map(map) = &mut data {
        map.insert(
            Value::kw("media"),
            Value::map([(Value::Uuid(MEDIA), Value::map([]))]),
        );
    }
    data
}

fn login_request() -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/login-with-password")
        .header(header::CONTENT_TYPE, "application/transit+json")
        .body(Body::from(transit::encode(&Value::map([
            (Value::kw("email"), Value::str(EMAIL)),
            (Value::kw("password"), Value::str(PASSWORD)),
        ]))))
        .expect("request")
}

fn export_request(cookie: &str, params: Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/export-binfile")
        .header(header::CONTENT_TYPE, "application/transit+json")
        .header(header::COOKIE, cookie)
        .body(Body::from(transit::encode(&params)))
        .expect("request")
}

async fn login_cookie(router: &Router) -> String {
    let response = router
        .clone()
        .oneshot(login_request())
        .await
        .expect("response");
    response
        .headers()
        .get(header::SET_COOKIE)
        .expect("set-cookie")
        .to_str()
        .expect("cookie")
        .split(';')
        .next()
        .expect("cookie pair")
        .to_owned()
}

async fn send(router: &Router, request: Request<Body>) -> Response<Body> {
    router.clone().oneshot(request).await.expect("response")
}

async fn text(response: Response<Body>) -> String {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    String::from_utf8(bytes.to_vec()).expect("utf-8")
}

async fn body(response: Response<Body>) -> Value {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    transit::decode(std::str::from_utf8(&bytes).expect("utf-8")).expect("transit")
}

fn file_params() -> Value {
    Value::map([(Value::kw("file-id"), Value::Uuid(FILE))])
}

#[tokio::test]
async fn export_binfile_answers_one_end_frame_with_the_archive_url() {
    let harness = app(Setup::new(file_data()));
    let cookie = login_cookie(&harness.router).await;
    let response = send(&harness.router, export_request(&cookie, file_params())).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("text/event-stream;charset=UTF-8")
    );
    let payload = text(response).await;
    assert_eq!(
        payload,
        format!("event: end\ndata: {{\"~#'\":\"{PUBLIC_URI}/assets/by-id/{OBJECT}\"}}\n\n")
    );

    let puts = harness.storage.puts.lock().expect("puts");
    assert_eq!(puts.len(), 1);
    let (archive, touched_at) = &puts[0];
    let now = chrono::Utc::now().timestamp_millis();
    assert!(
        (*touched_at - (now + EXPORT_TTL_MS)).abs() < 60_000,
        "unexpected touched-at {touched_at}"
    );
    let archive = String::from_utf8_lossy(archive);
    assert!(archive.contains("manifest.json"), "{archive}");
    assert!(archive.contains(&format!("files/{FILE}.json")), "{archive}");
    assert!(archive.contains("penpot/export-files"), "{archive}");
}

#[tokio::test]
async fn export_binfile_hides_files_the_profile_cannot_read() {
    let mut setup = Setup::new(file_data());
    setup.can_read = false;
    let harness = app(setup);
    let cookie = login_cookie(&harness.router).await;
    let response = send(&harness.router, export_request(&cookie, file_params())).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("object-not-found")
    );
    assert!(harness.storage.puts.lock().expect("puts").is_empty());
}

#[tokio::test]
async fn export_binfile_merges_library_assets() {
    let library = Uuid::from_u128(11);
    let color = Uuid::from_u128(12);
    let mut setup = Setup::new(file_data_with_library_color(color, library));
    setup.libraries = vec![library];
    setup.library_data = BTreeMap::from([(library, library_data(color))]);
    let harness = app(setup);
    let cookie = login_cookie(&harness.router).await;
    for params in [
        Value::map([
            (Value::kw("file-id"), Value::Uuid(FILE)),
            (Value::kw("type"), Value::kw("merge-libraries")),
        ]),
        Value::map([
            (Value::kw("file-id"), Value::Uuid(FILE)),
            (Value::kw("embed-assets"), Value::Bool(true)),
        ]),
    ] {
        let response = send(&harness.router, export_request(&cookie, params)).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    let puts = harness.storage.puts.lock().expect("puts");
    assert_eq!(puts.len(), 2);
    let archive = String::from_utf8_lossy(&puts[1].0);
    assert!(
        archive.contains(&format!("files/{FILE}/colors/{color}.json")),
        "{archive}"
    );
    assert!(
        archive.contains(&format!("\"fillColorRefFile\":\"{FILE}\"")),
        "{archive}"
    );
    assert!(
        !archive.contains(&format!("files/{library}.json")),
        "{archive}"
    );
}

fn file_data_with_library_color(color: Uuid, library: Uuid) -> Value {
    let mut data = file_data();
    if let Value::Map(map) = &mut data {
        map.insert(Value::kw("id"), Value::Uuid(FILE));
        map.insert(
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(PAGE),
                Value::map([
                    (Value::kw("id"), Value::Uuid(PAGE)),
                    (Value::kw("name"), Value::str("Page 1")),
                    (
                        Value::kw("objects"),
                        Value::map([(
                            Value::Uuid(FRAME),
                            Value::map([
                                (Value::kw("id"), Value::Uuid(FRAME)),
                                (Value::kw("type"), Value::kw("rect")),
                                (
                                    Value::kw("fills"),
                                    Value::array([Value::map([
                                        (Value::kw("fill-color-ref-id"), Value::Uuid(color)),
                                        (Value::kw("fill-color-ref-file"), Value::Uuid(library)),
                                    ])]),
                                ),
                            ]),
                        )]),
                    ),
                ]),
            )]),
        );
    }
    data
}

fn library_data(color: Uuid) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(Uuid::from_u128(11))),
        (
            Value::kw("colors"),
            Value::map([(
                Value::Uuid(color),
                Value::map([
                    (Value::kw("id"), Value::Uuid(color)),
                    (Value::kw("name"), Value::str("Brand")),
                    (Value::kw("color"), Value::str("#123456")),
                ]),
            )]),
        ),
    ])
}

fn library_row(id: Uuid, name: &str, is_indirect: bool) -> LibraryRow {
    LibraryRow {
        id,
        features: Vec::new(),
        project_id: PROJECT,
        team_id: TEAM,
        created_at_ms: NOW,
        modified_at_ms: NOW,
        deleted_at_ms: None,
        name: name.to_owned(),
        revn: 1,
        vern: 1,
        is_shared: true,
        version: None,
        synced_at_ms: None,
        is_indirect,
    }
}

#[tokio::test]
async fn export_binfile_includes_libraries_and_their_relations() {
    let library = Uuid::from_u128(11);
    let mut setup = Setup::new(file_data());
    setup.libraries = vec![library];
    setup.extra_files = vec![library];
    setup.direct = BTreeMap::from([
        (FILE, vec![library_row(library, "Shared UI", false)]),
        (library, Vec::new()),
    ]);
    let harness = app(setup);
    let cookie = login_cookie(&harness.router).await;
    let params = Value::map([
        (Value::kw("file-id"), Value::Uuid(FILE)),
        (Value::kw("type"), Value::kw("include-libraries")),
    ]);
    let response = send(&harness.router, export_request(&cookie, params)).await;
    assert_eq!(response.status(), StatusCode::OK);

    let puts = harness.storage.puts.lock().expect("puts");
    assert_eq!(puts.len(), 1);
    let archive = String::from_utf8_lossy(&puts[0].0);
    assert!(archive.contains(&format!("files/{FILE}.json")), "{archive}");
    assert!(
        archive.contains(&format!("files/{library}.json")),
        "{archive}"
    );
    assert!(
        archive.contains(&format!("\"relations\":[[\"{FILE}\",\"{library}\"]]")),
        "{archive}"
    );
}

#[tokio::test]
async fn export_binfile_link_later_names_external_libraries() {
    let library = Uuid::from_u128(11);
    let mut setup = Setup::new(file_data());
    setup.direct = BTreeMap::from([(FILE, vec![library_row(library, "Shared UI", false)])]);
    let harness = app(setup);
    let cookie = login_cookie(&harness.router).await;
    let params = Value::map([
        (Value::kw("file-id"), Value::Uuid(FILE)),
        (Value::kw("type"), Value::kw("link-later")),
    ]);
    let response = send(&harness.router, export_request(&cookie, params)).await;
    assert_eq!(response.status(), StatusCode::OK);

    let puts = harness.storage.puts.lock().expect("puts");
    assert_eq!(puts.len(), 1);
    let archive = String::from_utf8_lossy(&puts[0].0);
    assert!(archive.contains(&format!("files/{FILE}.json")), "{archive}");
    assert!(
        !archive.contains(&format!("files/{library}.json")),
        "{archive}"
    );
    assert!(
        archive.contains("\"externalLibraries\":[{\"id\":\""),
        "{archive}"
    );
    assert!(archive.contains("\"slug\":\"shared-ui\""), "{archive}");
    assert!(
        archive.contains(&format!("\"usedBy\":[\"{FILE}\"]")),
        "{archive}"
    );
}

fn media_row(thumbnail_id: Option<Uuid>) -> FileMediaObjectRow {
    FileMediaObjectRow {
        id: MEDIA,
        file_id: FILE,
        created_at_ms: NOW,
        deleted_at_ms: None,
        name: "photo.png".to_owned(),
        width: 640,
        height: 480,
        mtype: "image/png".to_owned(),
        is_local: true,
        media_id: MEDIA,
        thumbnail_id,
    }
}

#[tokio::test]
async fn export_binfile_writes_media_thumbnails_and_storage_objects() {
    let thumbnails = BTreeMap::from([(format!("{FILE}/{PAGE}/{FRAME}/frame"), THUMB)]);
    let objects = BTreeMap::from([
        (
            MEDIA,
            StoredObject {
                content_type: "image/png".to_owned(),
                size: 3,
                bucket: "file-media-object".to_owned(),
                hash: Some("abc".to_owned()),
                data: b"PNG".to_vec(),
            },
        ),
        (
            THUMB,
            StoredObject {
                content_type: "image/webp".to_owned(),
                size: 3,
                bucket: "file-object-thumbnail".to_owned(),
                hash: None,
                data: b"WEB".to_vec(),
            },
        ),
    ]);
    let mut setup = Setup::new(file_data_with_media());
    setup.media = vec![media_row(Some(THUMB))];
    setup.thumbnails = thumbnails;
    setup.objects = objects;
    let harness = app(setup);
    let cookie = login_cookie(&harness.router).await;
    let response = send(&harness.router, export_request(&cookie, file_params())).await;
    assert_eq!(response.status(), StatusCode::OK);

    let puts = harness.storage.puts.lock().expect("puts");
    assert_eq!(puts.len(), 1);
    let archive = String::from_utf8_lossy(&puts[0].0);
    assert!(
        archive.contains(&format!("files/{FILE}/media/{MEDIA}.json")),
        "{archive}"
    );
    assert!(
        archive.contains(&format!(
            "files/{FILE}/thumbnails/frame/{PAGE}/{FRAME}.json"
        )),
        "{archive}"
    );
    assert!(
        archive.contains(&format!("objects/{MEDIA}.json")),
        "{archive}"
    );
    assert!(
        archive.contains(&format!("objects/{MEDIA}.png")),
        "{archive}"
    );
    assert!(
        archive.contains(&format!("objects/{THUMB}.webp")),
        "{archive}"
    );
    assert!(
        archive.contains("\"contentType\":\"image/png\""),
        "{archive}"
    );
    assert!(
        archive.contains(&format!("\"mediaId\":\"{MEDIA}\"")),
        "{archive}"
    );
    assert!(
        !archive.contains(&format!("\"fileId\":\"{MEDIA}\"")),
        "{archive}"
    );
}

#[tokio::test]
async fn export_binfile_reports_a_missing_storage_object() {
    let mut setup = Setup::new(file_data_with_media());
    setup.media = vec![media_row(None)];
    let harness = app(setup);
    let cookie = login_cookie(&harness.router).await;
    let response = send(&harness.router, export_request(&cookie, file_params())).await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("binfile-storage-object")
    );
    assert!(harness.storage.puts.lock().expect("puts").is_empty());
}

// --- import-binfile (M166) -------------------------------------------------

const IMPORT_FILE: Uuid = Uuid::from_u128(80);
const IMPORT_PAGE: Uuid = Uuid::from_u128(81);
const IMPORT_MEDIA: Uuid = Uuid::from_u128(82);
const IMPORT_OBJECT: Uuid = Uuid::from_u128(900);
const IMPORT_CHUNK: Uuid = Uuid::from_u128(901);
const IMPORT_SHAPE: Uuid = Uuid::from_u128(83);
const IMPORT_COMPONENT: Uuid = Uuid::from_u128(84);
const EXTERNAL_LIBRARY: Uuid = Uuid::from_u128(70);
const CANDIDATE_A: Uuid = Uuid::from_u128(71);
const CANDIDATE_B: Uuid = Uuid::from_u128(72);

#[derive(Default)]
struct ImportStore {
    writes: Mutex<Vec<(binfile::ImportWritePlan, Uuid, Uuid, i64)>>,
    shared: Mutex<BTreeMap<String, Vec<SharedLibraryFile>>>,
    editable: Mutex<BTreeSet<Uuid>>,
}

impl ImportStore {
    fn share(&self, slug: &str, files: Vec<SharedLibraryFile>) {
        self.shared
            .lock()
            .expect("shared")
            .insert(slug.to_owned(), files);
    }

    fn allow_edit(&self, file_id: Uuid) {
        self.editable.lock().expect("editable").insert(file_id);
    }
}

#[async_trait::async_trait]
impl BinfileImportStore for ImportStore {
    async fn team_features(&self, _team_id: Uuid) -> Result<Vec<String>, Cause> {
        Ok(vec![
            "design-tokens/v1".to_owned(),
            "tokens/numeric-input".to_owned(),
        ])
    }

    async fn shared_files_by_slug(
        &self,
        _team_id: Uuid,
        slug: &str,
    ) -> Result<Vec<SharedLibraryFile>, Cause> {
        Ok(self
            .shared
            .lock()
            .expect("shared")
            .get(slug)
            .cloned()
            .unwrap_or_default())
    }

    async fn file_can_edit(&self, _profile_id: Uuid, file_id: Uuid) -> Result<bool, Cause> {
        Ok(self.editable.lock().expect("editable").contains(&file_id))
    }

    async fn write_import(
        &self,
        plan: &binfile::ImportWritePlan,
        profile_id: Uuid,
        project_id: Uuid,
        timestamp_ms: i64,
    ) -> Result<(), Cause> {
        self.writes.lock().expect("writes").push((
            plan.clone(),
            profile_id,
            project_id,
            timestamp_ms,
        ));
        Ok(())
    }
}

/// `(content, content-type, bucket, touched-at)` of one stored object.
type ImportPut = (Vec<u8>, String, String, i64);

#[derive(Default)]
struct ImportStorage {
    puts: Mutex<Vec<ImportPut>>,
}

#[async_trait::async_trait]
impl BinfileImportStorage for ImportStorage {
    async fn put_import_object(
        &self,
        content: Vec<u8>,
        content_type: &str,
        bucket: &str,
        touched_at_ms: i64,
    ) -> Result<Uuid, String> {
        self.puts.lock().expect("puts").push((
            content,
            content_type.to_owned(),
            bucket.to_owned(),
            touched_at_ms,
        ));
        Ok(IMPORT_OBJECT)
    }
}

struct ImportSessions {
    calls: std::sync::atomic::AtomicUsize,
    consume_calls: std::sync::atomic::AtomicUsize,
    consume_ok: std::sync::atomic::AtomicBool,
    chunks: Option<Vec<(Uuid, i64)>>,
}

impl ImportSessions {
    fn new(chunks: Option<Vec<(Uuid, i64)>>) -> Self {
        Self {
            calls: std::sync::atomic::AtomicUsize::new(0),
            consume_calls: std::sync::atomic::AtomicUsize::new(0),
            consume_ok: std::sync::atomic::AtomicBool::new(true),
            chunks,
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn consume_calls(&self) -> usize {
        self.consume_calls.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn reject_consume(&self) {
        self.consume_ok
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl BinfileImportSessions for ImportSessions {
    async fn session_chunks(
        &self,
        _session_id: Uuid,
        _profile_id: Uuid,
    ) -> Result<UploadSessionChunks, Cause> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(match &self.chunks {
            Some(chunks) => UploadSessionChunks::Ready {
                total_chunks: i32::try_from(chunks.len()).expect("chunk count"),
                chunks: chunks.clone(),
            },
            None => UploadSessionChunks::NotFound,
        })
    }

    async fn consume_session(&self, _session_id: Uuid, _profile_id: Uuid) -> Result<bool, Cause> {
        self.consume_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(self.consume_ok.load(std::sync::atomic::Ordering::SeqCst))
    }
}

struct ImportChunks(BTreeMap<Uuid, Vec<u8>>);

#[async_trait::async_trait]
impl FileBlobStore for ImportChunks {
    async fn read(&self, id: Uuid) -> Result<Vec<u8>, String> {
        self.0
            .get(&id)
            .cloned()
            .ok_or_else(|| "missing chunk".to_owned())
    }
}

struct ImportProject {
    flags: Option<RoleFlags>,
}

const EDIT: RoleFlags = RoleFlags {
    is_owner: false,
    is_admin: false,
    can_edit: true,
};

#[async_trait::async_trait]
impl ProjectStore for ImportProject {
    async fn team_permissions(
        &self,
        _profile_id: Uuid,
        _team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        Ok(self.flags)
    }

    async fn project_permissions(
        &self,
        profile_id: Uuid,
        project_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        if profile_id != PROFILE || project_id != PROJECT {
            return Ok(None);
        }
        Ok(self.flags)
    }

    async fn project_team(&self, project_id: Uuid) -> Result<Option<Uuid>, Cause> {
        Ok((project_id == PROJECT).then_some(TEAM))
    }

    async fn project_detail(&self, _project_id: Uuid) -> Result<Option<ProjectDetail>, Cause> {
        unimplemented!("not used by the import tests")
    }

    async fn project_files(&self, _project_id: Uuid) -> Result<Vec<ProjectFileRow>, Cause> {
        unimplemented!("not used by the import tests")
    }

    async fn all_projects(&self, _profile_id: Uuid) -> Result<Vec<AllProjectRow>, Cause> {
        unimplemented!("not used by the import tests")
    }

    async fn create_project(
        &self,
        _profile_id: Uuid,
        _team_id: Uuid,
        _name: &str,
        _now_ms: i64,
    ) -> Result<ProjectRow, Cause> {
        unimplemented!("not used by the import tests")
    }

    async fn set_project_pin(
        &self,
        _profile_id: Uuid,
        _team_id: Uuid,
        _project_id: Uuid,
        _is_pinned: bool,
    ) -> Result<bool, Cause> {
        unimplemented!("not used by the import tests")
    }

    async fn rename_project(&self, _project_id: Uuid, _name: &str) -> Result<(), Cause> {
        unimplemented!("not used by the import tests")
    }

    async fn delete_project(
        &self,
        _project_id: Uuid,
        _deleted_at_ms: i64,
        _now_ms: i64,
        _queue: &str,
    ) -> Result<(), Cause> {
        unimplemented!("not used by the import tests")
    }

    async fn team_features(&self, _team_id: Uuid) -> Result<Vec<String>, Cause> {
        unimplemented!("not used by the import tests")
    }

    async fn project_file_features(&self, _project_id: Uuid) -> Result<Vec<Vec<String>>, Cause> {
        unimplemented!("not used by the import tests")
    }

    async fn move_project(&self, _project_id: Uuid, _team_id: Uuid) -> Result<(), Cause> {
        unimplemented!("not used by the import tests")
    }

    async fn duplicate_project(&self, _copy: ProjectCopy) -> Result<ProjectRow, Cause> {
        unimplemented!("not used by the import tests")
    }
}

struct ImportHarness {
    router: Router,
    store: Arc<ImportStore>,
    storage: Arc<ImportStorage>,
    sessions: Arc<ImportSessions>,
}

fn import_app(
    flags: Option<RoleFlags>,
    chunks: Option<Vec<(Uuid, i64)>>,
    blobs: BTreeMap<Uuid, Vec<u8>>,
) -> ImportHarness {
    import_app_with_schema(flags, chunks, blobs, false, false)
}

fn import_app_with_schema(
    flags: Option<RoleFlags>,
    chunks: Option<Vec<(Uuid, i64)>>,
    blobs: BTreeMap<Uuid, Vec<u8>>,
    schema_strict: bool,
    schema_soft: bool,
) -> ImportHarness {
    build_import_app(flags, chunks, blobs, schema_strict, schema_soft, None)
}

fn import_app_with_audit(
    flags: Option<RoleFlags>,
    chunks: Option<Vec<(Uuid, i64)>>,
    blobs: BTreeMap<Uuid, Vec<u8>>,
) -> (ImportHarness, Arc<ImportAuditRows>) {
    let audit = Arc::new(ImportAuditRows::default());
    let harness = build_import_app(flags, chunks, blobs, false, false, Some(audit.clone()));
    (harness, audit)
}

fn build_import_app(
    flags: Option<RoleFlags>,
    chunks: Option<Vec<(Uuid, i64)>>,
    blobs: BTreeMap<Uuid, Vec<u8>>,
    schema_strict: bool,
    schema_soft: bool,
    audit: Option<Arc<dyn AuditStore>>,
) -> ImportHarness {
    let store = Arc::new(ImportStore::default());
    let storage = Arc::new(ImportStorage::default());
    let sessions = Arc::new(ImportSessions::new(chunks));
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
    BinfileImportCommands::new(
        store.clone(),
        Arc::new(ImportProject { flags }),
        sessions.clone(),
        storage.clone(),
        binfile::ArchiveLimits::default(),
    )
    .with_blob_store(Arc::new(ImportChunks(blobs)))
    .with_file_schema_validation(schema_strict, schema_soft)
    .with_clock(Arc::new(|| NOW))
    .register(&mut registry);
    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    let mut state = AppState::new(registry).with_resolver(Arc::new(resolver));
    if let Some(audit) = audit {
        state = state.with_audit(Arc::new(rpc::AuditRecorder::new(audit)));
    }
    ImportHarness {
        router: build_router(state),
        store,
        storage,
        sessions,
    }
}

#[derive(Default)]
struct ImportAuditRows(Mutex<Vec<AuditRow>>);

impl ImportAuditRows {
    fn rows(&self) -> Vec<AuditRow> {
        self.0.lock().expect("audit rows").clone()
    }
}

#[async_trait::async_trait]
impl AuditStore for ImportAuditRows {
    async fn insert(&self, rows: Vec<AuditRow>) -> Result<(), Cause> {
        self.0.lock().expect("audit rows").extend(rows);
        Ok(())
    }
}

fn stored_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut local = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let crc = crc.sum();
        let size = u32::try_from(data.len()).expect("entry size");
        let name_len = u16::try_from(name.len()).expect("name length");
        let offset = u32::try_from(local.len()).expect("entry offset");

        local.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        local.extend_from_slice(&20_u16.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(&crc.to_le_bytes());
        local.extend_from_slice(&size.to_le_bytes());
        local.extend_from_slice(&size.to_le_bytes());
        local.extend_from_slice(&name_len.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(name.as_bytes());
        local.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }

    let directory_offset = u32::try_from(local.len()).expect("directory offset");
    let directory_size = u32::try_from(central.len()).expect("directory size");
    let count = u16::try_from(entries.len()).expect("entry count");
    local.extend_from_slice(&central);
    local.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    local.extend_from_slice(&0_u16.to_le_bytes());
    local.extend_from_slice(&0_u16.to_le_bytes());
    local.extend_from_slice(&count.to_le_bytes());
    local.extend_from_slice(&count.to_le_bytes());
    local.extend_from_slice(&directory_size.to_le_bytes());
    local.extend_from_slice(&directory_offset.to_le_bytes());
    local.extend_from_slice(&0_u16.to_le_bytes());
    local
}

fn import_entries(feature: &str, include_object: bool) -> Vec<(String, Vec<u8>)> {
    let json = |value: serde_json::Value| serde_json::to_vec(&value).expect("json");
    let mut entries = vec![
        (
            "manifest.json".to_owned(),
            json(serde_json::json!({
                "version": 1,
                "type": "penpot/export-files",
                "generatedBy": "penpot/2.19.0",
                "referer": "workspace",
                "files": [{"id": IMPORT_FILE.to_string(), "name": "Imported", "features": [feature]}],
                "relations": []
            })),
        ),
        (
            format!("files/{IMPORT_FILE}.json"),
            json(serde_json::json!({
                "id": IMPORT_FILE.to_string(),
                "name": "Document",
                "revn": 3,
                "vern": 1,
                "features": [feature]
            })),
        ),
        (
            format!("files/{IMPORT_FILE}/pages/{IMPORT_PAGE}.json"),
            json(serde_json::json!({
                "id": IMPORT_PAGE.to_string(),
                "name": "Page 1",
                "index": 0
            })),
        ),
        (
            format!("files/{IMPORT_FILE}/media/{IMPORT_MEDIA}.json"),
            json(serde_json::json!({
                "id": IMPORT_MEDIA.to_string(),
                "mediaId": IMPORT_MEDIA.to_string(),
                "name": "a.png",
                "width": 4,
                "height": 5,
                "mtype": "image/png"
            })),
        ),
        (
            format!("objects/{IMPORT_MEDIA}.json"),
            json(serde_json::json!({
                "id": IMPORT_MEDIA.to_string(),
                "size": 3,
                "contentType": "image/png",
                "bucket": "file-media-object"
            })),
        ),
    ];
    if include_object {
        entries.push((format!("objects/{IMPORT_MEDIA}.png"), b"png".to_vec()));
    }
    entries
}

fn import_zip(feature: &str) -> Vec<u8> {
    stored_zip(&import_entries(feature, true))
}

/// A v3 archive whose page carries a non-string `path`, which decodes fine
/// but fails `ctf/check-file-data`.
fn import_zip_with_invalid_page() -> Vec<u8> {
    let mut entries = import_entries("design-tokens/v1", true);
    let path = format!("files/{IMPORT_FILE}/pages/{IMPORT_PAGE}.json");
    let entry = entries
        .iter_mut()
        .find(|(name, _)| *name == path)
        .expect("page entry");
    let mut page: serde_json::Value = serde_json::from_slice(&entry.1).expect("page json");
    page["path"] = serde_json::json!(5);
    entry.1 = serde_json::to_vec(&page).expect("page json");
    stored_zip(&entries)
}

// --- v1 binfile (M343) ------------------------------------------------------

const V1_FILE: Uuid = Uuid::from_u128(90);
const V1_PAGE: Uuid = Uuid::from_u128(91);
const V1_MEDIA: Uuid = Uuid::from_u128(92);
const V1_LIBRARY: Uuid = Uuid::from_u128(94);
const V1_STORAGE: Uuid = Uuid::from_u128(95);
const V1_THUMB_STORAGE: Uuid = Uuid::from_u128(96);

fn v1_obj(value: &Value) -> Vec<u8> {
    let bytes = fdata::encode_fressian(value).expect("fressian");
    let mut out = vec![5_u8];
    out.extend_from_slice(&i64::try_from(bytes.len()).expect("size").to_be_bytes());
    out.extend_from_slice(&bytes);
    out
}

fn v1_label(name: &str) -> Vec<u8> {
    let mut out = vec![4_u8];
    out.extend(v1_obj(&Value::kw(name)));
    out
}

fn v1_uuid(id: Uuid) -> Vec<u8> {
    let (high, low) = id.as_u64_pair();
    let mut out = vec![3_u8];
    out.extend_from_slice(&i64::from_be_bytes(high.to_be_bytes()).to_be_bytes());
    out.extend_from_slice(&i64::from_be_bytes(low.to_be_bytes()).to_be_bytes());
    out
}

fn v1_stream(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![2_u8];
    out.extend_from_slice(&i64::try_from(bytes.len()).expect("size").to_be_bytes());
    out.extend_from_slice(bytes);
    out
}

fn v1_archive() -> Vec<u8> {
    use std::io::Write;

    let mut body = Vec::new();
    body.extend(v1_label("v1/metadata"));
    body.extend(v1_obj(&Value::map([
        (Value::kw("version"), Value::map([])),
        (Value::kw("files"), Value::vector([Value::Uuid(V1_FILE)])),
    ])));
    body.extend(v1_label("v1/files"));
    body.extend(v1_obj(&Value::map([
        (Value::kw("id"), Value::Uuid(V1_FILE)),
        (Value::kw("name"), Value::str("Document")),
        (Value::kw("revn"), Value::Integer(3)),
        (Value::kw("vern"), Value::Integer(1)),
        (
            Value::kw("features"),
            Value::Set([Value::str("design-tokens/v1")].into_iter().collect()),
        ),
        (Value::kw("is-shared"), Value::Bool(false)),
        (
            Value::kw("data"),
            Value::map([
                (Value::kw("id"), Value::Uuid(V1_FILE)),
                (Value::kw("pages"), Value::vector([Value::Uuid(V1_PAGE)])),
                (
                    Value::kw("pages-index"),
                    Value::map([(
                        Value::Uuid(V1_PAGE),
                        Value::map([
                            (Value::kw("id"), Value::Uuid(V1_PAGE)),
                            (Value::kw("file-id"), Value::Uuid(V1_FILE)),
                        ]),
                    )]),
                ),
            ]),
        ),
        (
            Value::kw("thumbnails"),
            Value::vector([Value::map([
                (
                    Value::kw("object-id"),
                    Value::str(format!("{V1_FILE}/{V1_PAGE}/frame/full")),
                ),
                (Value::kw("tag"), Value::str("full")),
                (Value::kw("media-id"), Value::Uuid(V1_THUMB_STORAGE)),
            ])]),
        ),
    ])));
    body.extend(v1_obj(&Value::vector([Value::map([
        (Value::kw("id"), Value::Uuid(V1_MEDIA)),
        (Value::kw("file-id"), Value::Uuid(V1_FILE)),
        (Value::kw("media-id"), Value::Uuid(V1_STORAGE)),
        (Value::kw("thumbnail-id"), Value::Uuid(V1_THUMB_STORAGE)),
        (Value::kw("name"), Value::str("a.png")),
        (Value::kw("width"), Value::Integer(4)),
        (Value::kw("height"), Value::Integer(5)),
        (Value::kw("mtype"), Value::str("image/png")),
        (Value::kw("is-local"), Value::Bool(true)),
    ])])));
    body.extend(v1_label("v1/rels"));
    body.extend(v1_obj(&Value::vector([Value::map([
        (Value::kw("file-id"), Value::Uuid(V1_FILE)),
        (Value::kw("library-file-id"), Value::Uuid(V1_LIBRARY)),
    ])])));
    body.extend(v1_label("v1/sobjects"));
    body.extend(v1_obj(&Value::vector([
        Value::Uuid(V1_STORAGE),
        Value::Uuid(V1_THUMB_STORAGE),
    ])));
    for (id, kind, bytes) in [
        (V1_STORAGE, "image/png", b"png".as_slice()),
        (V1_THUMB_STORAGE, "image/jpeg", b"jpg".as_slice()),
    ] {
        body.extend(v1_uuid(id));
        body.extend(v1_obj(&Value::map([
            (Value::kw("id"), Value::Uuid(id)),
            (
                Value::kw("size"),
                Value::Integer(i64::try_from(bytes.len()).expect("size")),
            ),
            (Value::kw("content-type"), Value::str(kind)),
        ])));
        body.extend(v1_stream(bytes));
    }

    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), 3).expect("encoder");
    encoder.write_all(&body).expect("write");
    let compressed = encoder.finish().expect("finish");

    let mut out = vec![1_u8];
    out.extend_from_slice(&binfile::v1::MAGIC.to_be_bytes());
    out.extend_from_slice(&1_i64.to_be_bytes());
    out.extend_from_slice(&compressed);
    out
}

fn library_import_zip() -> Vec<u8> {
    let json = |value: serde_json::Value| serde_json::to_vec(&value).expect("json");
    let mut entries = import_entries("design-tokens/v1", true);
    entries[0].1 = json(serde_json::json!({
        "version": 1,
        "type": "penpot/export-files",
        "generatedBy": "penpot/2.19.0",
        "files": [{
            "id": IMPORT_FILE.to_string(),
            "name": "Imported",
            "features": ["design-tokens/v1"]
        }],
        "relations": [],
        "externalLibraries": [{
            "id": EXTERNAL_LIBRARY.to_string(),
            "name": "Icons Library",
            "slug": "icons-library",
            "usedBy": [IMPORT_FILE.to_string()]
        }]
    }));
    entries.push((
        format!("files/{IMPORT_FILE}/pages/{IMPORT_PAGE}/{IMPORT_SHAPE}.json"),
        json(serde_json::json!({
            "id": IMPORT_SHAPE.to_string(),
            "type": "rect",
            "pageId": IMPORT_PAGE.to_string(),
            "fileId": IMPORT_FILE.to_string(),
            "componentId": IMPORT_COMPONENT.to_string(),
            "componentFile": EXTERNAL_LIBRARY.to_string(),
            "x": 0,
            "y": 0,
            "width": 10,
            "height": 10
        })),
    ));
    stored_zip(&entries)
}

fn candidate(id: Uuid) -> SharedLibraryFile {
    SharedLibraryFile {
        id,
        name: "Icons Library".to_owned(),
        project_id: PROJECT,
        project_name: "Drafts".to_owned(),
    }
}

fn imported_shape(data: &Value) -> &transit::Map {
    let Some(data) = data.as_map() else {
        panic!("expected file data")
    };
    let Some(pages) = data.get_kw("pages-index").and_then(Value::as_map) else {
        panic!("expected pages-index")
    };
    let page = pages
        .iter()
        .find_map(|(_, page)| page.as_map())
        .expect("page");
    let objects = page
        .get_kw("objects")
        .and_then(Value::as_map)
        .expect("objects");
    objects
        .iter()
        .find_map(|(_, shape)| shape.as_map())
        .expect("shape")
}

fn multipart_body(fields: &[(&str, String)], file: Option<&[u8]>) -> Vec<u8> {
    const BOUNDARY: &str = "penpot-test-boundary";
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    if let Some(bytes) = file {
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; \
                 filename=\"import.penpot\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

fn import_request(cookie: &str, fields: &[(&str, String)], file: Option<&[u8]>) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/import-binfile")
        .header(
            header::CONTENT_TYPE,
            "multipart/form-data; boundary=penpot-test-boundary",
        )
        .header(header::COOKIE, cookie)
        .body(Body::from(multipart_body(fields, file)))
        .expect("request")
}

fn import_fields() -> Vec<(&'static str, String)> {
    vec![
        ("name", "Imported".to_owned()),
        ("project-id", PROJECT.to_string()),
    ]
}

#[tokio::test]
async fn import_binfile_writes_a_v3_archive() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    let cookie = login_cookie(&harness.router).await;
    let zip = import_zip("design-tokens/v1");
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(&zip)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("text/event-stream;charset=UTF-8")
    );
    let payload = text(response).await;
    assert!(
        payload.contains("\"~:section\":\"~:manifest\""),
        "{payload}"
    );
    assert!(
        payload.contains("\"~:section\":\"~:storage-objects\""),
        "{payload}"
    );
    assert!(payload.contains("\"~:section\":\"~:media\""), "{payload}");
    assert!(payload.contains("\"~:section\":\"~:file\""), "{payload}");
    assert!(payload.contains("event: end"), "{payload}");

    let puts = harness.storage.puts.lock().expect("puts");
    assert_eq!(puts.len(), 1);
    assert_eq!(puts[0].0, b"png");
    assert_eq!(puts[0].2, "file-media-object");
    assert_eq!(puts[0].3, NOW);

    let writes = harness.store.writes.lock().expect("writes");
    assert_eq!(writes.len(), 1);
    let (plan, profile_id, project_id, timestamp) = &writes[0];
    assert_eq!(*profile_id, PROFILE);
    assert_eq!(*project_id, PROJECT);
    assert_eq!(*timestamp, NOW);
    assert_eq!(plan.files.len(), 1);
    let file = &plan.files[0];
    assert_eq!(file.file.name, "Imported");
    assert!(file.file.features.contains(&"design-tokens/v1".to_owned()));
    assert!(!file
        .file
        .features
        .contains(&"tokens/numeric-input".to_owned()));
    assert_eq!(file.media.len(), 1);
    assert!(file.media[0].is_local);
    assert_eq!(file.media[0].file_id, file.file.id);
    assert_eq!(file.media[0].media_id, IMPORT_OBJECT);
    assert_eq!(
        file.file.version,
        Some(rpc::commands::file_create::FILE_VERSION)
    );
    assert_eq!(
        file.file.migrations.len(),
        rpc::commands::file_create::AVAILABLE_MIGRATIONS.len()
    );
    assert!(
        file.file
            .data
            .as_map()
            .is_some_and(|data| data.get_kw("version").is_none()),
        "migrated data keeps no version key"
    );
    assert!(payload.contains(&file.file.id.to_string()), "{payload}");
}

#[tokio::test]
async fn import_binfile_records_the_manifest_identity_for_audit() {
    let (harness, audit) = import_app_with_audit(Some(EDIT), None, BTreeMap::new());
    let cookie = login_cookie(&harness.router).await;
    let zip = import_zip("design-tokens/v1");
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(&zip)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let _ = text(response).await;

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "import-binfile")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].profile_id, PROFILE);
    assert_eq!(
        rows[0].props.get_kw("generated-by"),
        Some(&Value::str("penpot/2.19.0"))
    );
    assert_eq!(
        rows[0].props.get_kw("referer"),
        Some(&Value::str("workspace"))
    );
    assert!(
        rows[0].props.get_kw("file").is_none(),
        "the upload descriptor is masked"
    );
    assert_eq!(rows[0].props.get_kw("name"), Some(&Value::str("Imported")));
}

#[tokio::test]
async fn import_binfile_writes_a_v1_binfile() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    let cookie = login_cookie(&harness.router).await;
    let bytes = v1_archive();
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(&bytes)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let payload = text(response).await;
    assert!(
        payload.contains("\"~:section\":\"~:metadata\""),
        "{payload}"
    );
    assert!(
        payload.contains("\"~:section\":\"~:storage-objects\""),
        "{payload}"
    );
    assert!(payload.contains("\"~:section\":\"~:file\""), "{payload}");
    assert!(payload.contains("event: end"), "{payload}");

    let puts = harness.storage.puts.lock().expect("puts");
    assert_eq!(puts.len(), 2);
    assert_eq!(puts[0].0, b"png");
    assert_eq!(puts[0].1, "image/png");
    assert_eq!(puts[0].2, "file-media-object");
    assert_eq!(puts[0].3, NOW);
    assert_eq!(puts[1].0, b"jpg");
    assert_eq!(puts[1].1, "image/jpeg");
    assert_eq!(puts[1].2, "file-object-thumbnail");

    let writes = harness.store.writes.lock().expect("writes");
    assert_eq!(writes.len(), 1);
    let (plan, profile_id, project_id, timestamp) = &writes[0];
    assert_eq!(*profile_id, PROFILE);
    assert_eq!(*project_id, PROJECT);
    assert_eq!(*timestamp, NOW);
    assert_eq!(plan.files.len(), 1);
    let file = &plan.files[0];
    assert_eq!(file.file.name, "Imported");
    assert_eq!(file.file.revn, 3);
    assert!(file.file.features.contains(&"design-tokens/v1".to_owned()));
    assert_eq!(file.media.len(), 1);
    assert_eq!(file.media[0].file_id, file.file.id);
    assert_eq!(file.media[0].media_id, IMPORT_OBJECT);
    assert_eq!(file.media[0].thumbnail_id, Some(IMPORT_OBJECT));
    assert_eq!(
        file.file.version,
        Some(rpc::commands::file_create::FILE_VERSION)
    );
    assert_eq!(
        file.file.migrations.len(),
        rpc::commands::file_create::AVAILABLE_MIGRATIONS.len()
    );
    assert_eq!(file.thumbnails.len(), 1);
    assert_eq!(file.thumbnails[0].media_id, IMPORT_OBJECT);
    assert!(file.thumbnails[0]
        .object_id
        .starts_with(&format!("{}/", file.file.id)));
    assert!(plan.relations.is_empty());

    let data = file.file.data.as_map().expect("data");
    assert_eq!(data.get_kw("id"), Some(&Value::Uuid(file.file.id)));
    let page = data
        .get_kw("pages-index")
        .and_then(Value::as_map)
        .and_then(|pages| pages.get(&Value::Uuid(V1_PAGE)))
        .and_then(Value::as_map)
        .expect("page");
    assert_eq!(page.get_kw("file-id"), Some(&Value::Uuid(file.file.id)));
}

#[tokio::test]
async fn import_binfile_rejects_a_corrupt_v1_binfile() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    let cookie = login_cookie(&harness.router).await;
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(b"penpot v1")),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("invalid-binfile-v1")
    );
    assert!(harness.store.writes.lock().expect("writes").is_empty());
    assert!(harness.storage.puts.lock().expect("puts").is_empty());
}

#[tokio::test]
async fn import_binfile_auto_links_a_single_candidate() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    harness
        .store
        .share("icons-library", vec![candidate(CANDIDATE_A)]);
    harness.store.allow_edit(CANDIDATE_A);
    let cookie = login_cookie(&harness.router).await;
    let zip = library_import_zip();
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(&zip)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let payload = text(response).await;
    assert!(payload.contains("\"~:linked-to\""), "{payload}");
    assert!(payload.contains(&CANDIDATE_A.to_string()), "{payload}");
    assert!(!payload.contains("\"~:candidates\""), "{payload}");

    let writes = harness.store.writes.lock().expect("writes");
    assert_eq!(writes.len(), 1);
    let plan = &writes[0].0;
    let file = &plan.files[0];
    assert_eq!(plan.relations, [(file.file.id, CANDIDATE_A)]);
    let shape = imported_shape(&file.file.data);
    assert_eq!(
        shape.get_kw("component-file"),
        Some(&Value::Uuid(CANDIDATE_A))
    );
    assert_eq!(shape.get_kw("file-id"), Some(&Value::Uuid(file.file.id)));
    assert_eq!(
        shape.get_kw("component-id"),
        Some(&Value::Uuid(IMPORT_COMPONENT))
    );
}

#[tokio::test]
async fn import_binfile_returns_candidates_on_a_multi_match() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    harness.store.share(
        "icons-library",
        vec![candidate(CANDIDATE_A), candidate(CANDIDATE_B)],
    );
    harness.store.allow_edit(CANDIDATE_A);
    let cookie = login_cookie(&harness.router).await;
    let zip = library_import_zip();
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(&zip)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let payload = text(response).await;
    assert!(payload.contains("\"~:candidates\""), "{payload}");
    assert!(payload.contains(&CANDIDATE_A.to_string()), "{payload}");
    assert!(payload.contains(&CANDIDATE_B.to_string()), "{payload}");
    assert!(!payload.contains("\"~:linked-to\""), "{payload}");

    let writes = harness.store.writes.lock().expect("writes");
    let plan = &writes[0].0;
    assert!(plan.relations.is_empty());
    let shape = imported_shape(&plan.files[0].file.data);
    assert_eq!(
        shape.get_kw("component-file"),
        Some(&Value::Uuid(EXTERNAL_LIBRARY))
    );
}

#[tokio::test]
async fn import_binfile_requires_edit_permission_to_auto_link() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    harness
        .store
        .share("icons-library", vec![candidate(CANDIDATE_A)]);
    let cookie = login_cookie(&harness.router).await;
    let zip = library_import_zip();
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(&zip)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let payload = text(response).await;
    assert!(payload.contains("\"~:candidates\""), "{payload}");
    assert!(!payload.contains("\"~:linked-to\""), "{payload}");

    let writes = harness.store.writes.lock().expect("writes");
    let plan = &writes[0].0;
    assert!(plan.relations.is_empty());
    let shape = imported_shape(&plan.files[0].file.data);
    assert_eq!(
        shape.get_kw("component-file"),
        Some(&Value::Uuid(EXTERNAL_LIBRARY))
    );
}

#[tokio::test]
async fn import_binfile_keeps_the_resolution_empty_without_matches() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    let cookie = login_cookie(&harness.router).await;
    let zip = library_import_zip();
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(&zip)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let payload = text(response).await;
    assert!(payload.contains("\"~:resolution\""), "{payload}");
    assert!(!payload.contains("\"~:done\""), "{payload}");
    assert!(!payload.contains("\"~:pending\""), "{payload}");

    let writes = harness.store.writes.lock().expect("writes");
    let plan = &writes[0].0;
    assert!(plan.relations.is_empty());
    let shape = imported_shape(&plan.files[0].file.data);
    assert_eq!(
        shape.get_kw("component-file"),
        Some(&Value::Uuid(EXTERNAL_LIBRARY))
    );
}

#[tokio::test]
async fn import_binfile_checks_permission_before_reading_chunks() {
    let harness = import_app(None, Some(vec![(IMPORT_CHUNK, 3)]), BTreeMap::new());
    let cookie = login_cookie(&harness.router).await;
    let mut fields = import_fields();
    fields.push(("upload-id", Uuid::from_u128(500).to_string()));
    let response = send(&harness.router, import_request(&cookie, &fields, None)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("object-not-found")
    );
    assert_eq!(harness.sessions.calls(), 0);
    assert!(harness.store.writes.lock().expect("writes").is_empty());
    assert!(harness.storage.puts.lock().expect("puts").is_empty());
}

#[tokio::test]
async fn import_binfile_rejects_unported_versions() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    let cookie = login_cookie(&harness.router).await;
    let zip = import_zip("design-tokens/v1");
    for version in ["2"] {
        let mut fields = import_fields();
        fields.push(("version", version.to_owned()));
        let response = send(
            &harness.router,
            import_request(&cookie, &fields, Some(&zip)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = body(response).await;
        assert_eq!(
            body.get_kw("code").and_then(Value::as_keyword),
            Some("unsupported-version")
        );
    }
    assert!(harness.store.writes.lock().expect("writes").is_empty());
    assert!(harness.storage.puts.lock().expect("puts").is_empty());
}

#[tokio::test]
async fn import_binfile_rejects_unknown_features_before_uploading() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    let cookie = login_cookie(&harness.router).await;
    let zip = import_zip("no-such-feature/v1");
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(&zip)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("feature-not-supported")
    );
    assert!(harness.storage.puts.lock().expect("puts").is_empty());
    assert!(harness.store.writes.lock().expect("writes").is_empty());
}

#[tokio::test]
async fn import_binfile_rejects_a_corrupt_archive() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    let cookie = login_cookie(&harness.router).await;
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(b"PK\x03\x04broken")),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("invalid-binfile-v3")
    );
    assert!(harness.store.writes.lock().expect("writes").is_empty());
}

#[tokio::test]
async fn import_binfile_rejects_a_missing_storage_object() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    let cookie = login_cookie(&harness.router).await;
    let zip = stored_zip(&import_entries("design-tokens/v1", false));
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(&zip)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("invalid-binfile-v3")
    );
    assert!(harness.storage.puts.lock().expect("puts").is_empty());
    assert!(harness.store.writes.lock().expect("writes").is_empty());
}

#[tokio::test]
async fn import_binfile_reads_a_chunked_upload() {
    let zip = import_zip("design-tokens/v1");
    let chunks = vec![(IMPORT_CHUNK, i64::try_from(zip.len()).expect("size"))];
    let blobs = BTreeMap::from([(IMPORT_CHUNK, zip)]);
    let harness = import_app(Some(EDIT), Some(chunks), blobs);
    let cookie = login_cookie(&harness.router).await;
    let mut fields = import_fields();
    fields.push(("upload-id", Uuid::from_u128(500).to_string()));
    let response = send(&harness.router, import_request(&cookie, &fields, None)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(harness.sessions.calls(), 1);
    assert_eq!(harness.sessions.consume_calls(), 1);
    assert_eq!(harness.store.writes.lock().expect("writes").len(), 1);
}

#[tokio::test]
async fn import_binfile_rejects_a_consumed_chunked_upload() {
    let zip = import_zip("design-tokens/v1");
    let chunks = vec![(IMPORT_CHUNK, i64::try_from(zip.len()).expect("size"))];
    let blobs = BTreeMap::from([(IMPORT_CHUNK, zip)]);
    let harness = import_app(Some(EDIT), Some(chunks), blobs);
    harness.sessions.reject_consume();
    let cookie = login_cookie(&harness.router).await;
    let mut fields = import_fields();
    fields.push(("upload-id", Uuid::from_u128(500).to_string()));
    let response = send(&harness.router, import_request(&cookie, &fields, None)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(harness.sessions.consume_calls(), 1);
    assert!(harness.store.writes.lock().expect("writes").is_empty());
    assert!(harness.storage.puts.lock().expect("puts").is_empty());
}

#[tokio::test]
async fn import_binfile_requires_the_archive_bytes() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    let cookie = login_cookie(&harness.router).await;
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("params-validation")
    );
    assert!(harness.store.writes.lock().expect("writes").is_empty());
}

#[tokio::test]
async fn import_binfile_rejects_invalid_file_data_with_schema_validation() {
    let harness = import_app_with_schema(Some(EDIT), None, BTreeMap::new(), true, false);
    let cookie = login_cookie(&harness.router).await;
    let zip = import_zip_with_invalid_page();
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(&zip)),
    )
    .await;
    // `check-file-data` raises an assertion error, which `errors.clj` maps
    // to a 500 `server-error`/`assertion` body.
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("type").and_then(Value::as_keyword),
        Some("server-error")
    );
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("assertion")
    );
    assert_eq!(
        body.get_kw("hint").and_then(Value::as_str),
        Some("invalid file data")
    );
    assert!(harness.store.writes.lock().expect("writes").is_empty());
}

#[tokio::test]
async fn import_binfile_keeps_invalid_file_data_with_soft_schema_validation() {
    let harness = import_app_with_schema(Some(EDIT), None, BTreeMap::new(), false, true);
    let cookie = login_cookie(&harness.router).await;
    let zip = import_zip_with_invalid_page();
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(&zip)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let payload = text(response).await;
    assert!(payload.contains("event: end"), "{payload}");
    assert_eq!(harness.store.writes.lock().expect("writes").len(), 1);
}

#[tokio::test]
async fn import_binfile_accepts_invalid_file_data_without_schema_flags() {
    let harness = import_app(Some(EDIT), None, BTreeMap::new());
    let cookie = login_cookie(&harness.router).await;
    let zip = import_zip_with_invalid_page();
    let response = send(
        &harness.router,
        import_request(&cookie, &import_fields(), Some(&zip)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(harness.store.writes.lock().expect("writes").len(), 1);
}

// --- clone-template (M167) -------------------------------------------------

const TEMPLATE: &str = "welcome";

struct BuiltinTemplates {
    calls: std::sync::atomic::AtomicUsize,
    bytes: Option<Vec<u8>>,
}

impl BuiltinTemplates {
    fn new(bytes: Option<Vec<u8>>) -> Self {
        Self {
            calls: std::sync::atomic::AtomicUsize::new(0),
            bytes,
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl TemplateSource for BuiltinTemplates {
    async fn template(&self, template_id: &str) -> Result<Option<Vec<u8>>, String> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if template_id != TEMPLATE {
            return Ok(None);
        }
        Ok(self.bytes.clone())
    }
}

#[derive(Default)]
struct TemplateAudit {
    rows: Mutex<Vec<AuditRow>>,
}

#[async_trait::async_trait]
impl AuditStore for TemplateAudit {
    async fn insert(&self, rows: Vec<AuditRow>) -> Result<(), Cause> {
        self.rows.lock().expect("rows").extend(rows);
        Ok(())
    }
}

struct CloneHarness {
    router: Router,
    store: Arc<ImportStore>,
    storage: Arc<ImportStorage>,
    templates: Arc<BuiltinTemplates>,
    audit: Arc<TemplateAudit>,
}

fn clone_app(flags: Option<RoleFlags>, bytes: Option<Vec<u8>>) -> CloneHarness {
    clone_app_with_schema(flags, bytes, false, false)
}

fn clone_app_with_schema(
    flags: Option<RoleFlags>,
    bytes: Option<Vec<u8>>,
    schema_strict: bool,
    schema_soft: bool,
) -> CloneHarness {
    let store = Arc::new(ImportStore::default());
    let storage = Arc::new(ImportStorage::default());
    let templates = Arc::new(BuiltinTemplates::new(bytes));
    let audit = Arc::new(TemplateAudit::default());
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
    CloneTemplateCommands::new(
        store.clone(),
        Arc::new(ImportProject { flags }),
        templates.clone(),
        storage.clone(),
        binfile::ArchiveLimits::default(),
    )
    .with_audit(audit.clone())
    .with_file_schema_validation(schema_strict, schema_soft)
    .with_clock(Arc::new(|| NOW))
    .register(&mut registry);
    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    CloneHarness {
        router: build_router(AppState::new(registry).with_resolver(Arc::new(resolver))),
        store,
        storage,
        templates,
        audit,
    }
}

fn clone_request(cookie: &str, template_id: &str) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/clone-template")
        .header(header::CONTENT_TYPE, "application/transit+json")
        .header(header::COOKIE, cookie)
        .body(Body::from(transit::encode(&Value::map([
            (Value::kw("project-id"), Value::Uuid(PROJECT)),
            (Value::kw("template-id"), Value::str(template_id)),
        ]))))
        .expect("request")
}

#[tokio::test]
async fn clone_template_imports_the_builtin_archive() {
    let harness = clone_app(Some(EDIT), Some(import_zip("design-tokens/v1")));
    let cookie = login_cookie(&harness.router).await;
    let response = send(&harness.router, clone_request(&cookie, TEMPLATE)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("text/event-stream;charset=UTF-8")
    );
    let payload = text(response).await;
    assert!(payload.contains("event: end"), "{payload}");
    assert_eq!(harness.templates.calls(), 1);
    assert_eq!(harness.storage.puts.lock().expect("puts").len(), 1);

    let writes = harness.store.writes.lock().expect("writes");
    assert_eq!(writes.len(), 1);
    let (plan, profile_id, project_id, timestamp) = &writes[0];
    assert_eq!(*profile_id, PROFILE);
    assert_eq!(*project_id, PROJECT);
    assert_eq!(*timestamp, NOW);
    assert_eq!(plan.files.len(), 1);

    let rows = harness.audit.rows.lock().expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "create-file");
    assert_eq!(rows[0].source, "backend");
    assert_eq!(rows[0].kind, "action");
    assert_eq!(rows[0].profile_id, PROFILE);
    assert_eq!(
        rows[0].props.get_kw("id"),
        Some(&Value::Uuid(plan.files[0].file.id))
    );
    assert_eq!(
        rows[0].props.get_kw("template-id"),
        Some(&Value::str(TEMPLATE))
    );
}

#[tokio::test]
async fn clone_template_checks_permissions_before_the_template() {
    let harness = clone_app(None, Some(import_zip("design-tokens/v1")));
    let cookie = login_cookie(&harness.router).await;
    let response = send(&harness.router, clone_request(&cookie, TEMPLATE)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(harness.templates.calls(), 0);
    assert!(harness.store.writes.lock().expect("writes").is_empty());
    assert!(harness.storage.puts.lock().expect("puts").is_empty());
    assert!(harness.audit.rows.lock().expect("rows").is_empty());
}

#[tokio::test]
async fn clone_template_reports_an_unknown_template() {
    let harness = clone_app(Some(EDIT), None);
    let cookie = login_cookie(&harness.router).await;
    let response = send(&harness.router, clone_request(&cookie, "no-such-template")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("template-not-found")
    );
    assert_eq!(harness.templates.calls(), 1);
    assert!(harness.store.writes.lock().expect("writes").is_empty());
}

#[tokio::test]
async fn clone_template_imports_a_v1_archive() {
    let harness = clone_app(Some(EDIT), Some(v1_archive()));
    let cookie = login_cookie(&harness.router).await;
    let response = send(&harness.router, clone_request(&cookie, TEMPLATE)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let payload = text(response).await;
    assert!(payload.contains("event: end"), "{payload}");
    assert_eq!(harness.storage.puts.lock().expect("puts").len(), 2);

    let writes = harness.store.writes.lock().expect("writes");
    assert_eq!(writes.len(), 1);
    let plan = &writes[0].0;
    assert_eq!(plan.files.len(), 1);
    assert_eq!(plan.files[0].file.name, "Document");
    let rows = harness.audit.rows.lock().expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].props.get_kw("id"),
        Some(&Value::Uuid(plan.files[0].file.id))
    );
}

#[tokio::test]
async fn clone_template_rejects_invalid_file_data_with_schema_validation() {
    let harness = clone_app_with_schema(
        Some(EDIT),
        Some(import_zip_with_invalid_page()),
        true,
        false,
    );
    let cookie = login_cookie(&harness.router).await;
    let response = send(&harness.router, clone_request(&cookie, TEMPLATE)).await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("assertion")
    );
    assert!(harness.store.writes.lock().expect("writes").is_empty());
    assert!(harness.audit.rows.lock().expect("rows").is_empty());
}

#[tokio::test]
async fn clone_template_rejects_a_corrupt_v1_archive() {
    let harness = clone_app(Some(EDIT), Some(b"penpot v1".to_vec()));
    let cookie = login_cookie(&harness.router).await;
    let response = send(&harness.router, clone_request(&cookie, TEMPLATE)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("invalid-binfile-v1")
    );
    assert!(harness.store.writes.lock().expect("writes").is_empty());
    assert!(harness.audit.rows.lock().expect("rows").is_empty());
}
