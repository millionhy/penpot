//! `push-audit-events` through the real router.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::audit::{
    AuditCommands, AuditRow, AuditStore, ExceptionEvent, ExceptionReporter, EVENT_NAME_MAX,
};
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "audit-test-secret";
const EMAIL: &str = "user@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const FILE: Uuid = Uuid::from_u128(7);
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

#[derive(Default)]
struct Rows {
    rows: Mutex<Vec<AuditRow>>,
    fail: bool,
}

impl Rows {
    fn rows(&self) -> Vec<AuditRow> {
        self.rows.lock().expect("rows").clone()
    }
}

#[async_trait::async_trait]
impl AuditStore for Rows {
    async fn insert(&self, rows: Vec<AuditRow>) -> Result<(), Cause> {
        if self.fail {
            return Err(Cause::error(Value::map([])));
        }
        self.rows.lock().expect("rows").extend(rows);
        Ok(())
    }
}

#[derive(Default)]
struct Exceptions {
    events: Mutex<Vec<ExceptionEvent>>,
}

impl ExceptionReporter for Exceptions {
    fn report(&self, exception: ExceptionEvent) {
        self.events.lock().expect("events").push(exception);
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

fn app(store: Arc<Rows>, audit_log: bool, telemetry: bool) -> Router {
    app_with_reporter(store, audit_log, telemetry, None)
}

fn app_with_reporter(
    store: Arc<Rows>,
    audit_log: bool,
    telemetry: bool,
    reporter: Option<Arc<dyn ExceptionReporter>>,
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
    let commands = AuditCommands::new(store, audit_log, telemetry).with_clock(Arc::new(|| NOW));
    match reporter {
        Some(reporter) => commands.with_exception_reporter(reporter),
        None => commands,
    }
    .register(&mut registry);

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

fn post(cookie: &str, params: Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/push-audit-events")
        .header(header::CONTENT_TYPE, "application/transit+json")
        .header(header::COOKIE, cookie)
        .body(Body::from(transit::encode(&params)))
        .expect("request")
}

async fn send(router: &Router, request: Request<Body>) -> Response<Body> {
    router.clone().oneshot(request).await.expect("response")
}

async fn login_cookie(router: &Router) -> String {
    let response = send(router, login_request()).await;
    assert_eq!(response.status(), StatusCode::OK);
    response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .expect("set-cookie")
        .split(';')
        .next()
        .expect("cookie pair")
        .to_owned()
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

fn event(name: &str, kind: &str, timestamp_ms: i64, props: Value) -> Value {
    Value::map([
        (Value::kw("name"), Value::str(name)),
        (Value::kw("type"), Value::str(kind)),
        (Value::kw("timestamp"), Value::Instant(timestamp_ms)),
        (Value::kw("props"), props),
    ])
}

#[tokio::test]
async fn audit_rows_keep_the_event_and_adjust_bad_timestamps() {
    let store = Arc::new(Rows::default());
    let router = app(Arc::clone(&store), true, false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            &cookie,
            Value::map([(
                Value::kw("events"),
                Value::vector([
                    event(
                        "update-file",
                        "action",
                        NOW + 500,
                        Value::map([
                            (Value::kw("file-id"), Value::Uuid(FILE)),
                            (Value::kw("count"), Value::Integer(3)),
                        ]),
                    ),
                    event("get-profile", "identify", NOW + 7_200_000, Value::map([])),
                ]),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let rows = store.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].name, "update-file");
    assert_eq!(rows[0].kind, "action");
    assert_eq!(rows[0].source, "frontend");
    assert_eq!(rows[0].profile_id, PROFILE);
    assert_eq!(rows[0].tracked_at_ms, NOW + 500);
    assert_eq!(rows[0].created_at_ms, NOW);
    assert!(rows[0].context.get_kw("request-id").is_some());
    assert!(rows[0].context.get_kw("original-tracked-at").is_none());

    assert_eq!(
        rows[1].tracked_at_ms, NOW,
        "late events use the request time"
    );
    assert_eq!(
        rows[1].context.get_kw("original-tracked-at"),
        Some(&Value::Instant(NOW + 7_200_000))
    );
}

#[tokio::test]
async fn telemetry_rows_trim_props_context_and_days() {
    let store = Arc::new(Rows::default());
    let router = app(Arc::clone(&store), false, true);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            &cookie,
            Value::map([(
                Value::kw("events"),
                Value::vector([event(
                    "update-file",
                    "action",
                    NOW + 500,
                    Value::map([
                        (Value::kw("file-id"), Value::Uuid(FILE)),
                        (Value::kw("flag"), Value::Bool(true)),
                        (Value::kw("secret"), Value::str("text")),
                        (Value::str("string-key"), Value::Integer(1)),
                    ]),
                )]),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let rows = store.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].source, "telemetry:frontend");
    assert_eq!(rows[0].ip_addr, "0.0.0.0");
    assert_eq!(rows[0].created_at_ms % DAY_MS, 0);
    let Value::Map(props) = &rows[0].props else {
        panic!("props map");
    };
    assert_eq!(props.len(), 2);
    assert!(props.get_kw("file-id").is_some());
    assert!(props.get_kw("flag").is_some());
    assert!(props.get_kw("secret").is_none());
    assert!(props.get(&Value::str("string-key")).is_none());
    let Value::Map(context) = &rows[0].context else {
        panic!("context map");
    };
    assert!(context.get_kw("request-id").is_none());
}

#[tokio::test]
async fn disabled_flags_and_store_errors_do_not_fail_the_request() {
    let store = Arc::new(Rows::default());
    let router = app(Arc::clone(&store), false, false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            &cookie,
            Value::map([(
                Value::kw("events"),
                Value::vector([event("get-profile", "action", NOW, Value::map([]))]),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(store.rows().is_empty());

    let failing = Arc::new(Rows {
        fail: true,
        ..Rows::default()
    });
    let router = app(Arc::clone(&failing), true, false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            &cookie,
            Value::map([(
                Value::kw("events"),
                Value::vector([event("get-profile", "action", NOW, Value::map([]))]),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn malformed_events_are_rejected() {
    let store = Arc::new(Rows::default());
    let router = app(Arc::clone(&store), true, false);
    let cookie = login_cookie(&router).await;
    for bad in [
        event("bad name!", "action", NOW, Value::map([])),
        event("good-name", "bogus", NOW, Value::map([])),
        event(
            &"x".repeat(EVENT_NAME_MAX + 1),
            "action",
            NOW,
            Value::map([]),
        ),
        Value::map([
            (Value::kw("name"), Value::str("get-profile")),
            (Value::kw("type"), Value::str("action")),
            (Value::kw("timestamp"), Value::Instant(NOW)),
        ]),
    ] {
        let response = send(
            &router,
            post(
                &cookie,
                Value::map([(Value::kw("events"), Value::vector([bad]))]),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let Value::Map(map) = body(response).await else {
            panic!("error map");
        };
        assert_eq!(
            map.get_kw("code").and_then(Value::as_keyword),
            Some("params-validation")
        );
    }
    assert!(store.rows().is_empty());
}

#[tokio::test]
async fn exception_events_reach_the_reporter_without_flags() {
    let store = Arc::new(Rows::default());
    let exceptions = Arc::new(Exceptions::default());
    let reporter: Arc<dyn ExceptionReporter> = exceptions.clone();
    let router = app_with_reporter(Arc::clone(&store), false, false, Some(reporter));
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            &cookie,
            Value::map([(
                Value::kw("events"),
                Value::vector([
                    event(
                        "unhandled-exception",
                        "action",
                        NOW,
                        Value::map([
                            (Value::kw("hint"), Value::str("boom")),
                            (Value::kw("report"), Value::str("stack")),
                        ]),
                    ),
                    event("update-file", "action", NOW, Value::map([])),
                    event("exception-page", "identify", NOW, Value::map([])),
                ]),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(store.rows().is_empty(), "neither sink is enabled");

    let events = exceptions.events.lock().expect("events");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event.name, "unhandled-exception");
    assert_eq!(events[0].profile_id, PROFILE);
    assert_eq!(events[0].ip_addr, "0.0.0.0");
    assert_eq!(
        events[0].event.props.get_kw("hint"),
        Some(&Value::str("boom"))
    );
}
