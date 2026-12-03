//! `login-with-password` and `get-profile` through the real router.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::audit::{AuditRow, AuditStore};
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, LockoutState, LoginLockout, ProfileStore,
    SessionCreator,
};
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "login-test-secret";
const EMAIL: &str = "user@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);

struct Profiles(HashMap<String, AuthProfile>);

#[async_trait::async_trait]
impl ProfileStore for Profiles {
    async fn find_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause> {
        Ok(self.0.get(email).cloned())
    }

    async fn read(&self, id: Uuid) -> Result<Option<AuthProfile>, Cause> {
        Ok(self.0.values().find(|profile| profile.id == id).cloned())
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
struct FakeLockoutState {
    locked: bool,
    ttl: Option<i64>,
    threshold: usize,
    failures: usize,
    clears: usize,
}

#[derive(Default)]
struct FakeLockout(std::sync::Mutex<FakeLockoutState>);

impl FakeLockout {
    fn new(threshold: usize) -> Self {
        Self(std::sync::Mutex::new(FakeLockoutState {
            threshold,
            ..FakeLockoutState::default()
        }))
    }

    fn locked(ttl: i64) -> Self {
        Self(std::sync::Mutex::new(FakeLockoutState {
            locked: true,
            ttl: Some(ttl),
            ..FakeLockoutState::default()
        }))
    }

    fn state(&self) -> LockoutState {
        let state = self.0.lock().expect("lockout state");
        LockoutState {
            locked: state.locked,
            ttl: state.ttl,
        }
    }

    fn clears(&self) -> usize {
        self.0.lock().expect("lockout state").clears
    }
}

#[async_trait::async_trait]
impl LoginLockout for FakeLockout {
    async fn locked(&self, _profile_id: Uuid) -> LockoutState {
        self.state()
    }

    async fn record_failure(&self, _profile_id: Uuid) -> Option<LockoutState> {
        let mut state = self.0.lock().expect("lockout state");
        state.failures += 1;
        if state.failures >= state.threshold.max(1) {
            state.locked = true;
            state.ttl = Some(900);
        }
        Some(LockoutState {
            locked: state.locked,
            ttl: state.ttl,
        })
    }

    async fn clear(&self, _profile_id: Uuid) {
        let mut state = self.0.lock().expect("lockout state");
        state.failures = 0;
        state.locked = false;
        state.ttl = None;
        state.clears += 1;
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
        photo_id: Some(Uuid::from_u128(7)),
        lang: None,
        theme: None,
        auth_backend: Some("penpot".to_owned()),
        default_project_id: None,
        default_team_id: None,
        created_at_ms: NOW,
        modified_at_ms: NOW,
        props: Value::map([
            (Value::kw("nudge"), Value::str("visible")),
            (Value::kw("private/key"), Value::str("hidden")),
        ]),
    }
}

fn app(profile: AuthProfile, login_enabled: bool) -> Router {
    app_with_lockout(profile, login_enabled, None)
}

fn app_with_lockout(
    profile: AuthProfile,
    login_enabled: bool,
    lockout: Option<Arc<dyn LoginLockout>>,
) -> Router {
    build(profile, login_enabled, lockout, None)
}

fn app_with_audit(profile: AuthProfile, audit: Arc<dyn AuditStore>) -> Router {
    build(profile, true, None, Some(audit))
}

fn build(
    profile: AuthProfile,
    login_enabled: bool,
    lockout: Option<Arc<dyn LoginLockout>>,
    audit: Option<Arc<dyn AuditStore>>,
) -> Router {
    let mut registry = Registry::new();
    let token = session::Token::new(SECRET).expect("token");
    AuthCommands {
        profiles: Arc::new(Profiles(HashMap::from([(profile.email.clone(), profile)]))),
        sessions: Arc::new(NewSessions),
        token: token.clone(),
        cookie: session::CookiePolicy::default(),
        admins: BTreeSet::new(),
        login_enabled,
        lockout,
    }
    .register(&mut registry);

    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    let mut state = AppState::new(registry).with_resolver(Arc::new(resolver));
    if let Some(audit) = audit {
        state = state.with_audit(Arc::new(rpc::AuditRecorder::new(audit)));
    }
    build_router(state)
}

fn login_request(email: &str, password: &str) -> Request<Body> {
    let body = transit::encode(&Value::map([
        (Value::kw("email"), Value::str(email)),
        (Value::kw("password"), Value::str(password)),
    ]));
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/login-with-password")
        .header(header::CONTENT_TYPE, "application/transit+json")
        .body(Body::from(body))
        .expect("request")
}

fn profile_request(cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::builder()
        .method(Method::GET)
        .uri("/api/main/methods/get-profile");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::empty()).expect("request")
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

struct AuditRows(Mutex<Vec<AuditRow>>);

impl AuditRows {
    fn rows(&self) -> Vec<AuditRow> {
        self.0.lock().expect("audit rows").clone()
    }
}

impl Default for AuditRows {
    fn default() -> Self {
        Self(Mutex::new(Vec::new()))
    }
}

#[async_trait::async_trait]
impl AuditStore for AuditRows {
    async fn insert(&self, rows: Vec<AuditRow>) -> Result<(), Cause> {
        self.0.lock().expect("audit rows").extend(rows);
        Ok(())
    }
}

#[tokio::test]
async fn login_records_the_profile_and_its_audit_props() {
    let audit = Arc::new(AuditRows::default());
    let router = app_with_audit(profile(), audit.clone());
    let response = send(&router, login_request(EMAIL, PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "login-with-password")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].profile_id, PROFILE);
    assert_eq!(rows[0].props.get_kw("id"), Some(&Value::Uuid(PROFILE)));
    assert_eq!(rows[0].props.get_kw("email"), Some(&Value::str(EMAIL)));
    assert_eq!(
        rows[0].props.get_kw("fullname"),
        Some(&Value::str("Test User"))
    );
    assert_eq!(rows[0].props.get_kw("is-active"), Some(&Value::Bool(true)));
    assert_eq!(rows[0].props.get_kw("nudge"), Some(&Value::str("visible")));
    assert!(rows[0].props.get_kw("private/key").is_none());
    assert!(rows[0].props.get_kw("password").is_none());
}

#[tokio::test]
async fn login_sets_a_cookie_and_get_profile_uses_it() {
    let router = app(profile(), true);
    let response = send(&router, login_request(EMAIL, PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let set_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .expect("set-cookie")
        .to_str()
        .expect("ascii")
        .to_owned();
    assert!(set_cookie.contains("HttpOnly"));

    let token = set_cookie
        .split(';')
        .next()
        .and_then(|pair| pair.strip_prefix("auth-token="))
        .expect("auth-token cookie");
    let claims = session::Token::new(SECRET)
        .expect("token")
        .verify(token, Some(session::AUTHENTICATION_ISSUER), NOW)
        .expect("claims");
    assert_eq!(claims.sid(), Some(SESSION));
    assert_eq!(claims.uid(), Some(PROFILE));

    let login = body(response).await;
    assert_eq!(login.get_kw("id").and_then(Value::as_uuid), Some(PROFILE));
    assert_eq!(login.get_kw("password"), None);

    let response = send(
        &router,
        profile_request(Some(&format!("auth-token={token}"))),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let profile = body(response).await;
    assert_eq!(profile.get_kw("id").and_then(Value::as_uuid), Some(PROFILE));
    assert_eq!(
        profile
            .get_kw("photo-id")
            .and_then(Value::as_uuid)
            .map(|id| id.to_string()),
        Some(Uuid::from_u128(7).to_string())
    );
    assert!(profile.get_kw("theme").is_some_and(Value::is_nil));
    let props = profile
        .get_kw("props")
        .and_then(Value::as_map)
        .expect("props");
    assert!(props.get_kw("nudge").is_some());
    assert!(props.get_kw("private/key").is_none());
}

#[tokio::test]
async fn get_profile_clamps_a_legacy_plugin_registry() {
    let mut profile = profile();
    profile.props = Value::map([
        (Value::kw("renderer"), Value::kw("wasm")),
        (
            Value::kw("plugins"),
            Value::map([
                (
                    Value::kw("ids"),
                    Value::vector([Value::str("one"), Value::str("dangling")]),
                ),
                (
                    Value::kw("data"),
                    Value::map([(
                        Value::str("one"),
                        Value::map([
                            (Value::kw("plugin-id"), Value::str("one")),
                            (
                                Value::kw("name"),
                                Value::str(format!("{}😀", "n".repeat(499))),
                            ),
                            (Value::kw("host"), Value::str("h".repeat(600))),
                            (Value::kw("code"), Value::str("plugin.js")),
                            (
                                Value::kw("permissions"),
                                Value::Set([Value::str("content:read")].into_iter().collect()),
                            ),
                        ]),
                    )]),
                ),
            ]),
        ),
    ]);
    let router = app(profile, true);
    let response = send(&router, login_request(EMAIL, PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let token = response
        .headers()
        .get(header::SET_COOKIE)
        .expect("set-cookie")
        .to_str()
        .expect("ascii")
        .split(';')
        .next()
        .and_then(|pair| pair.strip_prefix("auth-token="))
        .expect("auth-token cookie")
        .to_owned();

    let response = send(
        &router,
        profile_request(Some(&format!("auth-token={token}"))),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let profile = body(response).await;
    let props = profile
        .get_kw("props")
        .and_then(Value::as_map)
        .expect("props");
    assert_eq!(
        props.get_kw("renderer").and_then(Value::as_keyword),
        Some("wasm")
    );
    let plugins = props
        .get_kw("plugins")
        .and_then(Value::as_map)
        .expect("plugins");
    let ids = plugins.get_kw("ids").and_then(Value::items).expect("ids");
    assert_eq!(ids, vec![&Value::str("one")]);
    let entry = plugins
        .get_kw("data")
        .and_then(Value::as_map)
        .and_then(|data| data.get(&Value::str("one")))
        .and_then(Value::as_map)
        .expect("entry");
    let expected_name = "n".repeat(499);
    assert_eq!(
        entry.get_kw("name").and_then(Value::as_str),
        Some(expected_name.as_str())
    );
    assert_eq!(
        entry.get_kw("host").and_then(Value::as_str).map(str::len),
        Some(500)
    );
}

#[tokio::test]
async fn get_profile_is_anonymous_without_a_cookie() {
    let response = send(&app(profile(), true), profile_request(None)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("id").and_then(Value::as_uuid),
        Some(Uuid::nil())
    );
    assert_eq!(
        body.get_kw("fullname").and_then(Value::as_str),
        Some("Anonymous User")
    );
}

#[tokio::test]
async fn login_failures_match_the_clojure_error_codes() {
    let router = app(profile(), true);
    let cases = [
        (
            login_request(EMAIL, "wrong"),
            StatusCode::BAD_REQUEST,
            "wrong-credentials",
        ),
        (
            login_request("missing@example.com", PASSWORD),
            StatusCode::BAD_REQUEST,
            "wrong-credentials",
        ),
    ];
    for (request, status, expected) in cases {
        let response = send(&router, request).await;
        assert_eq!(response.status(), status);
        assert_eq!(code(&body(response).await), Some(expected));
    }

    let mut without_password = profile();
    without_password.password_hash = "!".to_owned();
    let response = send(&app(without_password, true), login_request(EMAIL, PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("account-without-password")
    );

    let mut inactive = profile();
    inactive.is_active = false;
    let response = send(&app(inactive, true), login_request(EMAIL, PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("wrong-credentials"));

    let mut blocked = profile();
    blocked.is_blocked = true;
    let response = send(&app(blocked, true), login_request(EMAIL, PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("profile-blocked"));

    let response = send(&app(profile(), false), login_request(EMAIL, PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("login-disabled"));
}

#[tokio::test]
async fn an_invalid_email_is_rejected_before_lookup() {
    let response = send(
        &app(profile(), true),
        login_request("not-an-email", PASSWORD),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
}

#[tokio::test]
async fn a_locked_account_is_rejected_before_the_password_check() {
    let lockout = Arc::new(FakeLockout::locked(900));
    let router = app_with_lockout(profile(), true, Some(lockout));

    let response = send(&router, login_request(EMAIL, PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.headers().get(header::RETRY_AFTER).unwrap(), "900");
    let body = body(response).await;
    assert_eq!(code(&body), Some("account-locked"));
    assert_eq!(
        body.get_kw("type").and_then(Value::as_keyword),
        Some("rate-limit")
    );
    assert_eq!(body.get_kw("ttl").and_then(Value::as_i64), Some(900));
}

#[tokio::test]
async fn repeated_failures_lock_the_account() {
    let lockout = Arc::new(FakeLockout::new(2));
    let router = app_with_lockout(profile(), true, Some(lockout));

    let response = send(&router, login_request(EMAIL, "wrong")).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("wrong-credentials"));

    let response = send(&router, login_request(EMAIL, "wrong")).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    let response_body = body(response).await;
    assert_eq!(code(&response_body), Some("account-locked"));
    assert_eq!(
        response_body.get_kw("ttl").and_then(Value::as_i64),
        Some(900)
    );
}

#[tokio::test]
async fn a_successful_login_clears_the_failure_counter() {
    let lockout = Arc::new(FakeLockout::new(2));
    let router = app_with_lockout(profile(), true, Some(lockout.clone()));

    let response = send(&router, login_request(EMAIL, "wrong")).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = send(&router, login_request(EMAIL, PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(lockout.clears(), 1);
}
