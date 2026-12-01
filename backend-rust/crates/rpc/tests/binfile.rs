//! `export-binfile` through the real router (M148).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use binfile::{ExportFile, FileEntry};
use http_body_util::BodyExt;
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::commands::binfile::{
    BinfileCommands, BinfileSource, BinfileStorage, StoredObject, EXPORT_TTL_MS,
};
use rpc::commands::files::{FileMediaObjectRow, LibraryRow};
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
async fn export_binfile_rejects_merge_libraries() {
    let harness = app(Setup::new(file_data()));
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
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = body(response).await;
        assert_eq!(
            body.get_kw("code").and_then(Value::as_keyword),
            Some("export-type-not-implemented")
        );
    }
    assert!(harness.storage.puts.lock().expect("puts").is_empty());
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
