//! Main-module environment probes and `logout` through the real router (M41).

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, HeaderMap, Method, Request, Response, StatusCode};
use axum::Router;
use config::FlagSet;
use http_body_util::BodyExt;
use rpc::commands::auth::{LogoutCommands, SessionRevoker};
use rpc::commands::environment::EnvironmentCommands;
use rpc::errors::Cause;
use rpc::{build_router, AppState, AuthType, Identity, Registry, SessionResolver};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);

struct Resolver;

#[async_trait::async_trait]
impl SessionResolver for Resolver {
    async fn resolve(
        &self,
        headers: &HeaderMap,
        _session_id: Option<Uuid>,
    ) -> Result<Identity, Cause> {
        let profile = uuid_header(headers, "x-test-profile");
        Ok(Identity {
            profile_id: profile,
            auth_type: profile.map(|_| AuthType::Session),
            auth_session_id: uuid_header(headers, "x-test-session"),
            ..Identity::default()
        })
    }
}

fn uuid_header(headers: &HeaderMap, name: &str) -> Option<Uuid> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
}

#[derive(Clone)]
struct Revoker {
    deleted: Arc<Mutex<Vec<Uuid>>>,
}

impl Revoker {
    fn new() -> Self {
        Self {
            deleted: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn deleted(&self) -> Vec<Uuid> {
        self.deleted.lock().expect("deleted").clone()
    }
}

#[async_trait::async_trait]
impl SessionRevoker for Revoker {
    async fn delete_session(&self, session_id: Uuid) -> Result<(), Cause> {
        self.deleted.lock().expect("deleted").push(session_id);
        Ok(())
    }
}

fn flags(names: &[&str]) -> FlagSet {
    let mut flags = FlagSet::default();
    for name in names {
        flags.insert(*name);
    }
    flags
}

fn app(flags: FlagSet, is_saas: bool, revoker: Revoker) -> Router {
    let mut registry = Registry::new();
    EnvironmentCommands::new(is_saas, flags).register(&mut registry);
    LogoutCommands {
        sessions: Arc::new(revoker),
        cookie: session::CookiePolicy::default(),
    }
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn post(
    uri: &str,
    profile: Option<Uuid>,
    auth_session: Option<Uuid>,
    params: Value,
) -> Request<Body> {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/transit+json");
    if let Some(profile) = profile {
        request = request.header("x-test-profile", profile.to_string());
    }
    if let Some(auth_session) = auth_session {
        request = request.header("x-test-session", auth_session.to_string());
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

fn keywords(value: &Value) -> Vec<String> {
    let mut out = value
        .items()
        .expect("set")
        .into_iter()
        .filter_map(|item| item.as_keyword())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    out.sort();
    out
}

#[tokio::test]
async fn environment_data_is_public_and_hides_other_flags() {
    let router = app(
        flags(&["audit-log", "registration", "telemetry"]),
        false,
        Revoker::new(),
    );
    let response = send(
        &router,
        post(
            "/api/main/methods/get-environment-data",
            None,
            None,
            Value::map([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let data = body(response).await;
    assert_eq!(
        data.get_kw("deployment").and_then(Value::as_str),
        Some("selfhost")
    );
    assert_eq!(
        keywords(data.get_kw("flags").expect("flags")),
        vec!["audit-log".to_owned(), "telemetry".to_owned()]
    );
}

#[tokio::test]
async fn environment_data_reports_saas() {
    let router = app(flags(&["audit-log"]), true, Revoker::new());
    let response = send(
        &router,
        post(
            "/api/main/methods/get-environment-data",
            None,
            None,
            Value::map([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let data = body(response).await;
    assert_eq!(
        data.get_kw("deployment").and_then(Value::as_str),
        Some("saas")
    );
    assert_eq!(
        keywords(data.get_kw("flags").expect("flags")),
        vec!["audit-log".to_owned()]
    );
}

#[tokio::test]
async fn enabled_flags_returns_the_same_subset() {
    let router = app(flags(&["telemetry", "smtp"]), false, Revoker::new());
    let response = send(
        &router,
        post(
            "/api/main/methods/get-enabled-flags",
            None,
            None,
            Value::map([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        keywords(&body(response).await),
        vec!["telemetry".to_owned()]
    );
}

#[tokio::test]
async fn logout_deletes_the_current_session_and_clears_the_cookie() {
    let revoker = Revoker::new();
    let router = app(flags(&[]), false, revoker.clone());
    let response = send(
        &router,
        post(
            "/api/main/methods/logout",
            Some(PROFILE),
            Some(SESSION),
            Value::map([(Value::kw("profile-id"), Value::Uuid(PROFILE))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|value| value.to_str().ok()),
        Some(
            session::CookiePolicy::default()
                .clear()
                .to_header_value()
                .expect("cookie")
                .as_str()
        )
    );
    assert_eq!(revoker.deleted(), vec![SESSION]);

    let body = body(response).await;
    assert!(matches!(&body, Value::Map(map) if map.is_empty()));
}

#[tokio::test]
async fn logout_with_another_profile_keeps_the_session() {
    let revoker = Revoker::new();
    let router = app(flags(&[]), false, revoker.clone());
    let response = send(
        &router,
        post(
            "/api/main/methods/logout",
            Some(PROFILE),
            Some(SESSION),
            Value::map([(Value::kw("profile-id"), Value::Uuid(Uuid::from_u128(404)))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().get(header::SET_COOKIE).is_none());
    assert!(revoker.deleted().is_empty());
}

#[tokio::test]
async fn anonymous_logout_still_clears_the_cookie() {
    let revoker = Revoker::new();
    let router = app(flags(&[]), false, revoker.clone());
    let response = send(
        &router,
        post("/api/main/methods/logout", None, None, Value::map([])),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().get(header::SET_COOKIE).is_some());
    assert!(revoker.deleted().is_empty());
}
