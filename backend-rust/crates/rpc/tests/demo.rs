//! `create-demo-profile` through the real router (M108).

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use base64::{engine::general_purpose::URL_SAFE, Engine as _};
use http_body_util::BodyExt;
use rpc::commands::demo::{DemoCommands, DemoOptions, DemoStore, NewDemoProfile};
use rpc::errors::Cause;
use rpc::{build_router, AppState, Registry};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq)]
struct Created {
    profile: NewDemoProfile,
    purge_delay_ms: i64,
    now_ms: i64,
    queue: String,
}

#[derive(Default)]
struct Store {
    created: Mutex<Vec<Created>>,
}

impl Store {
    fn created(&self) -> Vec<Created> {
        self.created.lock().expect("created").clone()
    }
}

#[async_trait::async_trait]
impl DemoStore for Store {
    async fn create_demo_profile(
        &self,
        profile: NewDemoProfile,
        purge_delay_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause> {
        self.created.lock().expect("created").push(Created {
            profile,
            purge_delay_ms,
            now_ms,
            queue: queue.to_owned(),
        });
        Ok(())
    }
}

fn options(enabled: bool) -> DemoOptions {
    DemoOptions {
        enabled,
        deletion_delay_ms: WEEK_MS,
        version: "2.9.0".to_owned(),
    }
}

fn app(enabled: bool) -> (Router, Arc<Store>) {
    let mut registry = Registry::new();
    let store = Arc::new(Store::default());
    DemoCommands::new(store.clone(), options(enabled), "acme:default")
        .with_clock(Arc::new(|| NOW))
        .with_hasher(Arc::new(|_password| Ok("hashed".to_owned())))
        .register(&mut registry);
    (
        build_router(
            AppState::new(registry).with_resolver(Arc::new(rpc::TokenResolver::new(
                session::Token::new("demo-test-secret").expect("token"),
                Arc::new(NoSessions),
            ))),
        ),
        store,
    )
}

struct NoSessions;

#[async_trait::async_trait]
impl rpc::SessionStore for NoSessions {
    async fn read_session(&self, _id: Uuid) -> Result<Option<rpc::SessionRecord>, Cause> {
        Ok(None)
    }
}

fn post(params: Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/create-demo-profile")
        .header(header::CONTENT_TYPE, "application/transit+json")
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

fn code(value: &Value) -> Option<&str> {
    value.get_kw("code").and_then(Value::as_keyword)
}

fn email_uuid(email: &str) -> Option<Uuid> {
    let rest = email.strip_prefix("demo-")?;
    Uuid::parse_str(rest.strip_suffix("@demo.example.com")?).ok()
}

#[tokio::test]
async fn creates_a_demo_profile_with_defaults_and_the_global_delay() {
    let (router, store) = app(true);
    let response = send(&router, post(Value::map([]))).await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    let email = value
        .get_kw("email")
        .and_then(Value::as_str)
        .expect("email");
    assert!(email_uuid(email).is_some(), "email is {email}");
    let password = value
        .get_kw("password")
        .and_then(Value::as_str)
        .expect("password");
    assert_eq!(
        URL_SAFE.decode(password).expect("base64url").len(),
        16,
        "16 random bytes"
    );
    assert_eq!(value.get_kw("id"), None, "only email and password return");

    let created = store.created();
    assert_eq!(created.len(), 1);
    let created = &created[0];
    assert_eq!(created.profile.email, email);
    assert_eq!(created.profile.password_hash, "hashed");
    assert!(created.profile.is_active);
    assert!(created.profile.is_demo);
    assert_eq!(created.purge_delay_ms, WEEK_MS);
    assert_eq!(created.now_ms, NOW);
    assert_eq!(created.queue, "acme:default");
    assert_eq!(
        created
            .profile
            .props
            .get_kw("release-notes-viewed")
            .and_then(Value::as_str),
        Some("2.9.0")
    );
    assert_eq!(created.profile.props.get_kw("onboarding-viewed"), None);
    assert_eq!(created.profile.props.get_kw("renderer"), None);
}

#[tokio::test]
async fn skip_onboarding_renderer_and_expires_in_override_the_defaults() {
    let (router, store) = app(true);
    let response = send(
        &router,
        post(Value::map([
            (Value::kw("skip-onboarding"), Value::Bool(true)),
            (Value::kw("expires-in"), Value::str("1h")),
            (Value::kw("renderer"), Value::kw("wasm")),
        ])),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let created = store.created();
    let created = &created[0];
    assert_eq!(created.purge_delay_ms, 3_600_000);
    assert_eq!(
        created.profile.props.get_kw("onboarding-viewed"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        created
            .profile
            .props
            .get_kw("renderer")
            .and_then(Value::as_keyword),
        Some("wasm")
    );
}

#[tokio::test]
async fn expires_in_accepts_durations_and_integers() {
    for expires in [Value::Duration(600_000), Value::Integer(600_000)] {
        let (router, store) = app(true);
        let response = send(
            &router,
            post(Value::map([(Value::kw("expires-in"), expires)])),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(store.created()[0].purge_delay_ms, 600_000);
    }
}

#[tokio::test]
async fn invalid_expires_in_and_renderer_are_validation_errors() {
    let cases = [
        (Value::str("4m"), "invalid-expires-in"),
        (Value::str("8d"), "invalid-expires-in"),
        (Value::Integer(-1), "invalid-expires-in"),
        (Value::str("nope"), "params-validation"),
        (Value::Bool(true), "params-validation"),
    ];
    let (router, store) = app(true);
    for (expires, expected) in cases {
        let response = send(
            &router,
            post(Value::map([(Value::kw("expires-in"), expires)])),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(code(&body(response).await), Some(expected));
    }
    let response = send(
        &router,
        post(Value::map([(Value::kw("renderer"), Value::kw("png"))])),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
    assert!(store.created().is_empty());
}

#[tokio::test]
async fn the_demo_users_flag_gates_the_command() {
    let (router, store) = app(false);
    let response = send(&router, post(Value::map([]))).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("demo-users-not-allowed"));
    assert!(store.created().is_empty());
}
