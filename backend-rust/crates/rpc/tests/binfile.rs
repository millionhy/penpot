//! `export-binfile` through the real router (M148).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use binfile::{ExportFile, FileEntry};
use http_body_util::BodyExt;
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::commands::binfile::{BinfileCommands, BinfileSource, BinfileStorage, EXPORT_TTL_MS};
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
    file: ExportFile,
}

#[async_trait::async_trait]
impl BinfileSource for Source {
    async fn can_read(&self, _profile_id: Uuid, _file_id: Uuid) -> Result<bool, Cause> {
        Ok(self.can_read)
    }

    async fn load(&self, _file_id: Uuid) -> Result<Option<ExportFile>, Cause> {
        Ok(Some(self.file.clone()))
    }
}

#[derive(Default)]
struct Storage {
    puts: Mutex<Vec<(Vec<u8>, i64)>>,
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
}

struct Harness {
    router: Router,
    storage: Arc<Storage>,
}

fn app(can_read: bool, data: Value) -> Harness {
    let storage = Arc::new(Storage::default());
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
    BinfileCommands {
        source: Arc::new(Source {
            can_read,
            file: export_file(data),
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

fn export_file(data: Value) -> ExportFile {
    ExportFile {
        entry: FileEntry {
            id: FILE,
            name: "Example".to_owned(),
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
    let harness = app(true, file_data());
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
    let harness = app(false, file_data());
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
async fn export_binfile_rejects_unported_library_types() {
    let harness = app(true, file_data());
    let cookie = login_cookie(&harness.router).await;
    for params in [
        Value::map([
            (Value::kw("file-id"), Value::Uuid(FILE)),
            (Value::kw("type"), Value::kw("include-libraries")),
        ]),
        Value::map([
            (Value::kw("file-id"), Value::Uuid(FILE)),
            (Value::kw("include-libraries"), Value::Bool(true)),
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

#[tokio::test]
async fn export_binfile_refuses_files_with_media() {
    let harness = app(true, file_data_with_media());
    let cookie = login_cookie(&harness.router).await;
    let response = send(&harness.router, export_request(&cookie, file_params())).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("media-export-not-implemented")
    );
    assert!(harness.storage.puts.lock().expect("puts").is_empty());
}
