//! Management API reads through the real router (M122).
//!
//! The management route only answers requests that carry a shared key, and
//! the commands are registered by the server only when `admin-console` is
//! on. These tests pin the header gate, the session gate and the four
//! payloads.

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use config::FlagSet;
use http_body_util::BodyExt;
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::commands::management::ManagementCommands;
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "management-test-secret";
const SHARED_KEY: &str = "management-test-shared-key";
const EMAIL: &str = "admin@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const PHOTO: Uuid = Uuid::from_u128(3);

fn profile() -> AuthProfile {
    AuthProfile {
        id: PROFILE,
        email: EMAIL.to_owned(),
        fullname: "Admin User".to_owned(),
        password_hash: password::derive(PASSWORD).expect("derive"),
        is_active: true,
        is_blocked: false,
        is_demo: false,
        is_muted: false,
        photo_id: Some(PHOTO),
        lang: Some("en".to_owned()),
        theme: Some("dark".to_owned()),
        auth_backend: Some("penpot".to_owned()),
        default_project_id: None,
        default_team_id: None,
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

fn flags(air_gapped: bool) -> FlagSet {
    let mut flags = FlagSet::default();
    flags.insert("admin-console");
    if air_gapped {
        flags.insert("air-gapped-conf");
    }
    flags
}

fn app(air_gapped: bool) -> Router {
    app_with_shared_key(Some(SHARED_KEY), air_gapped)
}

fn app_with_shared_key(shared_key: Option<&str>, air_gapped: bool) -> Router {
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
    ManagementCommands::new(
        Arc::new(Profiles),
        "http://penpot.example",
        flags(air_gapped),
    )
    .register(&mut registry);

    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    let mut state = AppState::new(registry).with_resolver(Arc::new(resolver));
    if let Some(key) = shared_key {
        state = state.with_shared_key("admin-console", key);
    }
    build_router(state)
}

fn request(
    method: Method,
    name: &str,
    shared_key: Option<&str>,
    cookie: Option<&str>,
    params: Option<Value>,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(format!("/api/management/methods/{name}"));
    if let Some(key) = shared_key {
        builder = builder.header("x-shared-key", format!("admin-console {key}"));
    }
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    match params {
        Some(params) => builder
            .header(header::CONTENT_TYPE, "application/transit+json")
            .body(Body::from(transit::encode(&params)))
            .expect("request"),
        None => builder.body(Body::empty()).expect("request"),
    }
}

fn get(name: &str, cookie: Option<&str>) -> Request<Body> {
    request(Method::GET, name, Some(SHARED_KEY), cookie, None)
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
    let response = send(
        router,
        Request::builder()
            .method(Method::POST)
            .uri("/api/main/methods/login-with-password")
            .header(header::CONTENT_TYPE, "application/transit+json")
            .body(Body::from(transit::encode(&Value::map([
                (Value::kw("email"), Value::str(EMAIL)),
                (Value::kw("password"), Value::str(PASSWORD)),
            ]))))
            .expect("request"),
    )
    .await;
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

#[tokio::test]
async fn authenticate_returns_the_profile_summary_with_theme_and_lang() {
    let router = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "authenticate",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(body.get_kw("id").and_then(Value::as_uuid), Some(PROFILE));
    assert_eq!(
        body.get_kw("name").and_then(Value::as_str),
        Some("Admin User")
    );
    assert_eq!(body.get_kw("email").and_then(Value::as_str), Some(EMAIL));
    assert_eq!(body.get_kw("theme").and_then(Value::as_str), Some("dark"));
    assert_eq!(body.get_kw("lang").and_then(Value::as_str), Some("en"));
    assert_eq!(body.get_kw("created-at"), Some(&Value::Instant(NOW)));
    assert_eq!(
        body.get_kw("photo-url").and_then(Value::as_str),
        Some(format!("http://penpot.example/assets/by-id/{PHOTO}").as_str())
    );
}

#[tokio::test]
async fn authenticate_requires_a_session() {
    let router = app(false);
    let response = send(
        &router,
        request(
            Method::POST,
            "authenticate",
            Some(SHARED_KEY),
            None,
            Some(Value::map([])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(code(&body(response).await), Some("authentication-required"));
}

#[tokio::test]
async fn management_route_rejects_a_missing_or_wrong_shared_key() {
    let router = app(false);
    let missing = send(
        &router,
        request(Method::GET, "get-air-gapped", None, None, None),
    )
    .await;
    assert_eq!(missing.status(), StatusCode::FORBIDDEN);

    let wrong = send(
        &router,
        request(Method::GET, "get-air-gapped", Some("nope"), None, None),
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn get_profile_by_id_reads_the_row_behind_the_shared_key() {
    let router = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "get-profile-by-id",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([(Value::kw("id"), Value::Uuid(PROFILE))])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("name").and_then(Value::as_str),
        Some("Admin User")
    );
    assert!(body.get_kw("theme").is_none());
}

#[tokio::test]
async fn get_profile_by_email_reports_a_missing_profile() {
    let router = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "get-profile-by-email",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([(
                Value::kw("email"),
                Value::str("missing@example.com"),
            )])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = body(response).await;
    assert_eq!(code(&body), Some("profile-not-found"));
}

#[tokio::test]
async fn get_air_gapped_reflects_the_flag() {
    let on = send(&app(true), get("get-air-gapped", None)).await;
    assert_eq!(on.status(), StatusCode::OK);
    assert_eq!(
        body(on).await.get_kw("air-gapped"),
        Some(&Value::Bool(true))
    );

    let off = send(&app(false), get("get-air-gapped", None)).await;
    assert_eq!(off.status(), StatusCode::OK);
    assert_eq!(
        body(off).await.get_kw("air-gapped"),
        Some(&Value::Bool(false))
    );
}
