//! `send-user-feedback` through the real router (M97).

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::commands::feedback::{
    FeedbackCommands, FeedbackMailQueue, CONTENT_MAX, ERROR_REPORT_MAX, SUBJECT_MAX,
};
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "feedback-test-secret";
const EMAIL: &str = "user@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const TENANT: &str = "acme";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const DESTINATION: &str = "feedback@penpot.example";

struct Profiles {
    exists: bool,
}

#[async_trait::async_trait]
impl ProfileStore for Profiles {
    async fn find_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause> {
        Ok((self.exists && email == EMAIL).then(profile))
    }

    async fn read(&self, id: Uuid) -> Result<Option<AuthProfile>, Cause> {
        Ok((self.exists && id == PROFILE).then(profile))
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

/// Captures the queued mails.
#[derive(Default)]
struct Queue {
    calls: Mutex<Vec<(Value, String, i64)>>,
}

impl Queue {
    fn calls(&self) -> Vec<(Value, String, i64)> {
        self.calls.lock().expect("calls").clone()
    }
}

#[async_trait::async_trait]
impl FeedbackMailQueue for Queue {
    async fn enqueue(&self, mail: Value, queue: &str, now_ms: i64) -> Result<(), Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push((mail, queue.to_owned(), now_ms));
        Ok(())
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

#[allow(clippy::too_many_arguments, reason = "router test fixture")]
fn app(exists: bool, enabled: bool, destination: Option<&str>) -> (Router, Arc<Queue>) {
    let mut registry = Registry::new();
    let token = session::Token::new(SECRET).expect("token");
    AuthCommands {
        profiles: Arc::new(Profiles { exists }),
        sessions: Arc::new(NewSessions),
        token: token.clone(),
        cookie: session::CookiePolicy::default(),
        admins: std::collections::BTreeSet::new(),
        login_enabled: true,
        lockout: None,
    }
    .register(&mut registry);

    let profiles: Arc<dyn ProfileStore> = Arc::new(Profiles { exists });
    let queue = Arc::new(Queue::default());
    FeedbackCommands::new(profiles, queue.clone(), TENANT)
        .with_enabled(enabled)
        .with_destination(destination.map(str::to_owned))
        .with_clock(Arc::new(|| NOW))
        .register(&mut registry);

    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    (
        build_router(AppState::new(registry).with_resolver(Arc::new(resolver))),
        queue,
    )
}

fn cookie() -> String {
    let token = session::Token::new(SECRET).expect("token");
    let claims = session::SessionClaims {
        iss: Some(session::AUTHENTICATION_ISSUER.to_owned()),
        aud: Some(session::PENPOT_AUDIENCE.to_owned()),
        sid: Some(SESSION),
        iat_ms: Some(NOW),
        uid: Some(PROFILE),
        ..session::SessionClaims::default()
    };
    format!(
        "auth-token={}",
        token.encode_at(&claims, NOW).expect("session token")
    )
}

fn params(subject: &str, content: &str) -> Value {
    Value::map([
        (Value::kw("subject"), Value::str(subject)),
        (Value::kw("content"), Value::str(content)),
    ])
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
    if text.is_empty() {
        return Value::Nil;
    }
    transit::decode(text).unwrap_or_else(|error| panic!("bad transit `{text}`: {error}"))
}

fn code(value: &Value) -> Option<&str> {
    value.get_kw("code").and_then(Value::as_keyword)
}

#[tokio::test]
async fn feedback_queues_the_operator_mail() {
    let (router, queue) = app(true, true, Some(DESTINATION));
    let response = send(
        &router,
        post(
            "/api/main/methods/send-user-feedback",
            Some(&cookie()),
            Value::map([
                (Value::kw("subject"), Value::str("The canvas is blank")),
                (
                    Value::kw("content"),
                    Value::str("Every page renders empty.\nPlease help."),
                ),
                (Value::kw("type"), Value::str("bug")),
                (Value::kw("error-report"), Value::str("stack trace")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let calls = queue.calls();
    assert_eq!(calls.len(), 1);
    let (mail, queue_name, now) = &calls[0];
    assert_eq!(queue_name, "acme:default");
    assert_eq!(*now, NOW);
    assert_eq!(mail.get_kw("id").and_then(Value::as_str), Some("feedback"));
    assert_eq!(mail.get_kw("to").and_then(Value::as_str), Some(DESTINATION));
    assert_eq!(mail.get_kw("reply-to").and_then(Value::as_str), Some(EMAIL));
    assert_eq!(
        mail.get_kw("subject").and_then(Value::as_str),
        Some("[PENPOT FEEDBACK]: The canvas is blank")
    );

    let body = mail.get_kw("body").and_then(Value::as_map).expect("body");
    let text = body
        .get(&Value::str("text/plain"))
        .and_then(Value::as_str)
        .expect("text body");
    assert!(text.contains("Type: bug"));
    assert!(text.contains("Every page renders empty."));
    assert!(text.contains("Test User <user@example.com>"));

    let attachments = mail
        .get_kw("attachments")
        .and_then(Value::as_map)
        .expect("attachments");
    assert_eq!(
        attachments
            .get(&Value::str("error-report.txt"))
            .and_then(Value::as_str),
        Some("stack trace")
    );
}

#[tokio::test]
async fn feedback_defaults_the_type_and_skips_missing_attachments() {
    let (router, queue) = app(true, true, Some(DESTINATION));
    let response = send(
        &router,
        post(
            "/api/main/methods/send-user-feedback",
            Some(&cookie()),
            params("Hello", "A note"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let calls = queue.calls();
    let (mail, _, _) = &calls[0];
    assert_eq!(mail.get_kw("attachments"), None);
    let body = mail.get_kw("body").and_then(Value::as_map).expect("body");
    let text = body
        .get(&Value::str("text/plain"))
        .and_then(Value::as_str)
        .expect("text body");
    assert!(text.contains("Type: not-specified"));
}

#[tokio::test]
async fn feedback_is_rejected_when_the_flag_is_off() {
    let (router, queue) = app(true, false, Some(DESTINATION));
    let response = send(
        &router,
        post(
            "/api/main/methods/send-user-feedback",
            Some(&cookie()),
            params("Hello", "A note"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("feedback-disabled"));
    assert!(queue.calls().is_empty());
}

#[tokio::test]
async fn feedback_hides_a_missing_profile() {
    let (router, queue) = app(false, true, Some(DESTINATION));
    let response = send(
        &router,
        post(
            "/api/main/methods/send-user-feedback",
            Some(&cookie()),
            params("Hello", "A note"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(queue.calls().is_empty());
}

#[tokio::test]
async fn feedback_rejects_oversized_fields() {
    let (router, queue) = app(true, true, Some(DESTINATION));
    let cases = [
        params(&"a".repeat(SUBJECT_MAX + 1), "A note"),
        params("Hello", &"a".repeat(CONTENT_MAX + 1)),
        Value::map([
            (Value::kw("subject"), Value::str("Hello")),
            (Value::kw("content"), Value::str("A note")),
            (
                Value::kw("error-report"),
                Value::str("a".repeat(ERROR_REPORT_MAX + 1)),
            ),
        ]),
    ];
    for params in cases {
        let response = send(
            &router,
            post(
                "/api/main/methods/send-user-feedback",
                Some(&cookie()),
                params,
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(code(&body(response).await), Some("params-validation"));
    }
    assert!(queue.calls().is_empty());
}

#[tokio::test]
async fn feedback_requires_a_session() {
    let (router, _queue) = app(true, true, Some(DESTINATION));
    let response = send(
        &router,
        post(
            "/api/main/methods/send-user-feedback",
            None,
            params("Hello", "A note"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
