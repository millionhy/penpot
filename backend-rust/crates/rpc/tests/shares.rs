//! Share-link writes through the real router (M42).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::commands::projects::RoleFlags;
use rpc::commands::shares::{ShareCommands, ShareStore};
use rpc::commands::viewer::ShareLinkRow;
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "share-test-secret";
const EMAIL: &str = "user@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const FILE: Uuid = Uuid::from_u128(3);
const PAGE_A: Uuid = Uuid::from_u128(4);
const PAGE_B: Uuid = Uuid::from_u128(5);
const LINK: Uuid = Uuid::from_u128(6);
const OTHER: Uuid = Uuid::from_u128(7);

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
struct NewLink {
    profile_id: Uuid,
    file_id: Uuid,
    who_comment: String,
    who_inspect: String,
    pages: Vec<Uuid>,
}

#[derive(Clone)]
struct Store {
    flags: Option<RoleFlags>,
    link: Option<ShareLinkRow>,
    created: Arc<Mutex<Vec<NewLink>>>,
    deleted: Arc<Mutex<Vec<Uuid>>>,
}

impl Store {
    fn owner() -> Self {
        Self {
            flags: Some(RoleFlags {
                is_owner: true,
                is_admin: true,
                can_edit: true,
            }),
            link: Some(link_row(Some(PROFILE))),
            created: Arc::new(Mutex::new(Vec::new())),
            deleted: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn editor() -> Self {
        Self {
            flags: Some(RoleFlags {
                is_owner: false,
                is_admin: false,
                can_edit: true,
            }),
            link: Some(link_row(Some(OTHER))),
            created: Arc::new(Mutex::new(Vec::new())),
            deleted: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn stranger() -> Self {
        Self {
            flags: None,
            link: Some(link_row(Some(PROFILE))),
            created: Arc::new(Mutex::new(Vec::new())),
            deleted: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn created(&self) -> Vec<NewLink> {
        self.created.lock().expect("created").clone()
    }

    fn deleted(&self) -> Vec<Uuid> {
        self.deleted.lock().expect("deleted").clone()
    }
}

#[async_trait::async_trait]
impl ShareStore for Store {
    async fn file_permissions(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        Ok((profile_id == PROFILE && file_id == FILE)
            .then_some(self.flags)
            .flatten())
    }

    async fn share_link(&self, id: Uuid) -> Result<Option<ShareLinkRow>, Cause> {
        Ok((id == LINK).then_some(self.link.clone()).flatten())
    }

    async fn create_share_link(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
        who_comment: &str,
        who_inspect: &str,
        pages: &[Uuid],
    ) -> Result<ShareLinkRow, Cause> {
        self.created.lock().expect("created").push(NewLink {
            profile_id,
            file_id,
            who_comment: who_comment.to_owned(),
            who_inspect: who_inspect.to_owned(),
            pages: pages.to_vec(),
        });
        Ok(ShareLinkRow {
            id: LINK,
            file_id,
            owner_id: Some(profile_id),
            created_at_ms: NOW,
            pages: pages.to_vec(),
            who_comment: who_comment.to_owned(),
            who_inspect: who_inspect.to_owned(),
        })
    }

    async fn delete_share_link(&self, id: Uuid) -> Result<(), Cause> {
        self.deleted.lock().expect("deleted").push(id);
        Ok(())
    }
}

fn link_row(owner_id: Option<Uuid>) -> ShareLinkRow {
    ShareLinkRow {
        id: LINK,
        file_id: FILE,
        owner_id,
        created_at_ms: NOW,
        pages: vec![PAGE_A],
        who_comment: "team".to_owned(),
        who_inspect: "team".to_owned(),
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
        default_project_id: None,
        default_team_id: None,
        created_at_ms: NOW,
        modified_at_ms: NOW,
        props: Value::map([]),
    }
}

fn app(store: Store) -> Router {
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
    let store: Arc<dyn ShareStore> = Arc::new(store);
    ShareCommands::new(store).register(&mut registry);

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

fn pages() -> Value {
    Value::Set([PAGE_A, PAGE_B].into_iter().map(Value::Uuid).collect())
}

#[tokio::test]
async fn create_share_link_answers_the_new_row() {
    let store = Store::editor();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-share-link",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE)),
                (Value::kw("who-comment"), Value::str("team")),
                (Value::kw("who-inspect"), Value::str("all")),
                (Value::kw("pages"), pages()),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let link = body(response).await;
    assert_eq!(link.get_kw("id").and_then(Value::as_uuid), Some(LINK));
    assert_eq!(link.get_kw("file-id").and_then(Value::as_uuid), Some(FILE));
    assert_eq!(
        link.get_kw("owner-id").and_then(Value::as_uuid),
        Some(PROFILE)
    );
    assert_eq!(
        link.get_kw("who-inspect").and_then(Value::as_str),
        Some("all")
    );
    assert_eq!(
        link.get_kw("pages")
            .and_then(Value::items)
            .map(|items| items.len()),
        Some(2)
    );

    let created = store.created();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].profile_id, PROFILE);
    assert_eq!(created[0].who_comment, "team");
    assert_eq!(created[0].who_inspect, "all");
    assert_eq!(created[0].pages.len(), 2);
}

#[tokio::test]
async fn create_share_link_requires_edition_permission() {
    let store = Store::stranger();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-share-link",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE)),
                (Value::kw("who-comment"), Value::str("team")),
                (Value::kw("who-inspect"), Value::str("team")),
                (Value::kw("pages"), pages()),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(store.created().is_empty());
}

#[tokio::test]
async fn create_share_link_rejects_overlong_who_fields() {
    let router = app(Store::editor());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-share-link",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE)),
                (Value::kw("who-comment"), Value::str("x".repeat(251))),
                (Value::kw("who-inspect"), Value::str("team")),
                (Value::kw("pages"), pages()),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
}

#[tokio::test]
async fn delete_share_link_allows_the_owner() {
    let store = Store::owner();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-share-link",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(LINK))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(store.deleted(), vec![LINK]);
}

#[tokio::test]
async fn delete_share_link_allows_an_admin_who_did_not_create_it() {
    let mut store = Store::owner();
    store.link = Some(link_row(Some(OTHER)));
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-share-link",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(LINK))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(store.deleted(), vec![LINK]);
}

#[tokio::test]
async fn delete_share_link_rejects_an_editor_who_does_not_own_it() {
    let store = Store::editor();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-share-link",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(LINK))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(code(&body(response).await), Some("not-share-link-owner"));
    assert!(store.deleted().is_empty());
}

#[tokio::test]
async fn delete_share_link_hides_unknown_ids() {
    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-share-link",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(Uuid::from_u128(404)))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}
