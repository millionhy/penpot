//! Profile email changes through the real router (M33).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::commands::email_change::{
    EmailChangeCandidate, EmailChangeCommands, EmailChangeOptions, EmailChangeStore,
};
use rpc::commands::invitations::EmailReports;
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "email-change-test-secret";
const EMAIL: &str = "user@example.com";
const NEW_EMAIL: &str = "new@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);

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

#[derive(Debug, Clone, PartialEq)]
enum Call {
    ChangeImmediately(String),
    QueueMail(Value),
}

struct State {
    email: String,
    is_muted: bool,
    current_reports: EmailReports,
    profile_bounces: i64,
    profile_complaints: i64,
    taken: BTreeSet<String>,
    global_reports: BTreeMap<String, EmailReports>,
    calls: Vec<Call>,
}

struct Changes {
    state: Mutex<State>,
}

impl Changes {
    fn new() -> Self {
        Self {
            state: Mutex::new(State {
                email: EMAIL.to_owned(),
                is_muted: false,
                current_reports: EmailReports {
                    bounce: false,
                    complaint: false,
                },
                profile_bounces: 0,
                profile_complaints: 0,
                taken: BTreeSet::new(),
                global_reports: BTreeMap::new(),
                calls: Vec::new(),
            }),
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.state.lock().expect("state").calls.clone()
    }

    fn emails(&self) -> Vec<String> {
        self.calls()
            .iter()
            .filter_map(|call| match call {
                Call::QueueMail(mail) => {
                    mail.get_kw("to").and_then(Value::as_str).map(str::to_owned)
                }
                Call::ChangeImmediately(_) => None,
            })
            .collect()
    }

    fn current_email(&self) -> String {
        self.state.lock().expect("state").email.clone()
    }
}

#[async_trait::async_trait]
impl EmailChangeStore for Changes {
    async fn candidate(
        &self,
        profile_id: Uuid,
        _complaint_max_age_ms: i64,
        _bounce_max_age_ms: i64,
    ) -> Result<Option<EmailChangeCandidate>, Cause> {
        if profile_id != PROFILE {
            return Ok(None);
        }
        let state = self.state.lock().expect("state");
        Ok(Some(EmailChangeCandidate {
            id: PROFILE,
            email: state.email.clone(),
            fullname: "Test User".to_owned(),
            is_muted: state.is_muted,
            current_email_reports: state.current_reports,
            profile_bounces: state.profile_bounces,
            profile_complaints: state.profile_complaints,
        }))
    }

    async fn email_taken(&self, email: &str) -> Result<bool, Cause> {
        Ok(self.state.lock().expect("state").taken.contains(email))
    }

    async fn email_reports(&self, email: &str) -> Result<EmailReports, Cause> {
        Ok(self
            .state
            .lock()
            .expect("state")
            .global_reports
            .get(email)
            .copied()
            .unwrap_or(EmailReports {
                bounce: false,
                complaint: false,
            }))
    }

    async fn queue_mail(&self, mail: Value, _queue: &str, _now_ms: i64) -> Result<(), Cause> {
        self.state
            .lock()
            .expect("state")
            .calls
            .push(Call::QueueMail(mail));
        Ok(())
    }

    async fn change_immediately(&self, profile_id: Uuid, email: &str) -> Result<(), Cause> {
        assert_eq!(profile_id, PROFILE);
        let mut state = self.state.lock().expect("state");
        if email != state.email && state.taken.contains(email) {
            return Err(email_already_exists());
        }
        email.clone_into(&mut state.email);
        state.calls.push(Call::ChangeImmediately(email.to_owned()));
        Ok(())
    }
}

fn app(changes: Arc<Changes>, options: EmailChangeOptions) -> Router {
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
    EmailChangeCommands::new(
        changes,
        token.clone(),
        "https://penpot.example",
        "acme",
        options,
    )
    .with_clock(Arc::new(|| NOW))
    .register(&mut registry);

    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    build_router(AppState::new(registry).with_resolver(Arc::new(resolver)))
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
    let response = send(
        router,
        post(
            "/api/main/methods/login-with-password",
            None,
            Value::map([
                (Value::kw("email"), Value::str(EMAIL)),
                (Value::kw("password"), Value::str(PASSWORD)),
            ]),
        ),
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

fn error_email(value: &Value) -> Option<&str> {
    value.get_kw("email").and_then(Value::as_str)
}

fn mail_text(mail: &Value) -> &str {
    mail.get_kw("body")
        .and_then(Value::as_map)
        .and_then(|body| body.get(&Value::str("text/plain")))
        .and_then(Value::as_str)
        .expect("text body")
}

fn token_from_text(text: &str) -> &str {
    text.split_once("token=")
        .expect("token in mail")
        .1
        .split_whitespace()
        .next()
        .expect("token")
}

fn one_shot() -> session::Token {
    session::Token::new(SECRET).expect("token").without_header()
}

fn email_already_exists() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("email-already-exists")),
    ]))
}

fn request(email: &str) -> Value {
    Value::map([(Value::kw("email"), Value::str(email))])
}

#[tokio::test]
async fn without_smtp_the_address_changes_immediately() {
    let changes = Arc::new(Changes::new());
    let router = app(Arc::clone(&changes), EmailChangeOptions::default());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/request-email-change",
            Some(&cookie),
            request(NEW_EMAIL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(value.get_kw("changed"), Some(&Value::Bool(true)));
    assert_eq!(changes.current_email(), NEW_EMAIL);
    assert_eq!(
        changes.calls(),
        vec![Call::ChangeImmediately(NEW_EMAIL.to_owned())]
    );
}

#[tokio::test]
async fn without_smtp_a_taken_address_is_rejected() {
    let changes = Arc::new(Changes::new());
    changes
        .state
        .lock()
        .expect("state")
        .taken
        .insert(NEW_EMAIL.to_owned());
    let router = app(Arc::clone(&changes), EmailChangeOptions::default());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/request-email-change",
            Some(&cookie),
            request(NEW_EMAIL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("email-already-exists"));
    assert_eq!(changes.current_email(), EMAIL);
}

#[tokio::test]
async fn the_same_address_can_be_submitted_again() {
    let changes = Arc::new(Changes::new());
    changes
        .state
        .lock()
        .expect("state")
        .taken
        .insert(EMAIL.to_owned());
    let router = app(Arc::clone(&changes), EmailChangeOptions::default());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/request-email-change",
            Some(&cookie),
            request(EMAIL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(changes.current_email(), EMAIL);
}

#[tokio::test]
async fn smtp_queues_the_change_mail_and_tokens() {
    let changes = Arc::new(Changes::new());
    let router = app(
        Arc::clone(&changes),
        EmailChangeOptions {
            smtp: true,
            ..EmailChangeOptions::default()
        },
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/request-email-change",
            Some(&cookie),
            request(NEW_EMAIL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let calls = changes.calls();
    assert_eq!(calls.len(), 1);
    let Call::QueueMail(mail) = &calls[0] else {
        panic!("expected a queued mail, got {calls:?}");
    };
    assert_eq!(
        mail.get_kw("id").and_then(Value::as_str),
        Some("change-email")
    );
    assert_eq!(mail.get_kw("to").and_then(Value::as_str), Some(EMAIL));
    assert_eq!(
        mail.get_kw("subject").and_then(Value::as_str),
        Some("Email change")
    );
    assert_eq!(changes.emails(), vec![EMAIL.to_owned()]);

    let claims = one_shot()
        .decode_claims(token_from_text(mail_text(mail)))
        .expect("change claims");
    assert_eq!(
        claims.get_kw("iss").and_then(Value::as_keyword),
        Some("change-email")
    );
    assert_eq!(
        claims.get_kw("email").and_then(Value::as_str),
        Some(NEW_EMAIL)
    );
    assert_eq!(
        claims.get_kw("profile-id").and_then(Value::as_uuid),
        Some(PROFILE)
    );
    assert_eq!(
        claims.get_kw("exp"),
        Some(&Value::Instant(NOW + 15 * 60 * 1000))
    );

    let identity = mail
        .get_kw("extra-data")
        .and_then(Value::as_str)
        .expect("extra-data");
    let identity = one_shot().decode_claims(identity).expect("identity claims");
    assert_eq!(
        identity.get_kw("iss").and_then(Value::as_keyword),
        Some("profile-identity")
    );
    assert_eq!(
        identity.get_kw("exp"),
        Some(&Value::Instant(NOW + 30 * 24 * 60 * 60 * 1000))
    );
}

#[tokio::test]
async fn smtp_can_mail_an_unchanged_address() {
    let changes = Arc::new(Changes::new());
    changes
        .state
        .lock()
        .expect("state")
        .taken
        .insert(EMAIL.to_owned());
    let router = app(
        Arc::clone(&changes),
        EmailChangeOptions {
            smtp: true,
            ..EmailChangeOptions::default()
        },
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/request-email-change",
            Some(&cookie),
            request(EMAIL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(changes.emails(), vec![EMAIL.to_owned()]);
}

#[tokio::test]
async fn smtp_rejects_a_taken_address_before_mailing() {
    let changes = Arc::new(Changes::new());
    changes
        .state
        .lock()
        .expect("state")
        .taken
        .insert(NEW_EMAIL.to_owned());
    let router = app(
        Arc::clone(&changes),
        EmailChangeOptions {
            smtp: true,
            ..EmailChangeOptions::default()
        },
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/request-email-change",
            Some(&cookie),
            request(NEW_EMAIL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("email-already-exists"));
    assert!(changes.calls().is_empty());
}

#[tokio::test]
async fn smtp_rejects_muted_profiles() {
    let changes = Arc::new(Changes::new());
    changes.state.lock().expect("state").is_muted = true;
    let router = app(
        Arc::clone(&changes),
        EmailChangeOptions {
            smtp: true,
            ..EmailChangeOptions::default()
        },
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/request-email-change",
            Some(&cookie),
            request(NEW_EMAIL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("profile-is-muted"));
    assert!(changes.calls().is_empty());
}

#[tokio::test]
async fn smtp_rejects_profile_report_thresholds() {
    let changes = Arc::new(Changes::new());
    changes.state.lock().expect("state").profile_complaints = 2;
    let router = app(
        Arc::clone(&changes),
        EmailChangeOptions {
            smtp: true,
            ..EmailChangeOptions::default()
        },
    );
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/request-email-change",
            Some(&cookie),
            request(NEW_EMAIL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("profile-is-muted"));
    assert!(changes.calls().is_empty());
}

#[tokio::test]
async fn smtp_rejects_global_reports_for_either_address() {
    for (email, bounce, complaint, expected) in [
        (NEW_EMAIL, true, false, "email-has-permanent-bounces"),
        (NEW_EMAIL, false, true, "email-has-complaints"),
        (EMAIL, true, false, "email-has-permanent-bounces"),
        (EMAIL, false, true, "email-has-complaints"),
    ] {
        let changes = Arc::new(Changes::new());
        {
            let mut state = changes.state.lock().expect("state");
            let reports = EmailReports { bounce, complaint };
            state.global_reports.insert(email.to_owned(), reports);
            if email == EMAIL {
                state.current_reports = reports;
            }
        }
        let router = app(
            Arc::clone(&changes),
            EmailChangeOptions {
                smtp: true,
                ..EmailChangeOptions::default()
            },
        );
        let cookie = login_cookie(&router).await;

        let response = send(
            &router,
            post(
                "/api/main/methods/request-email-change",
                Some(&cookie),
                request(NEW_EMAIL),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let value = body(response).await;
        assert_eq!(code(&value), Some(expected));
        assert_eq!(error_email(&value), Some(email));
        assert!(changes.calls().is_empty());
    }
}

#[tokio::test]
async fn invalid_addresses_and_unauthenticated_calls_are_rejected() {
    let changes = Arc::new(Changes::new());
    let router = app(Arc::clone(&changes), EmailChangeOptions::default());

    let response = send(
        &router,
        post(
            "/api/main/methods/request-email-change",
            None,
            request(NEW_EMAIL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/request-email-change",
            Some(&cookie),
            request("not-an-email"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
    assert!(changes.calls().is_empty());
}
