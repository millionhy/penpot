//! Password recovery through the real router (M32).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::auth::AuthProfile;
use rpc::commands::invitations::EmailReports;
use rpc::commands::recovery::{
    RecoveryCandidate, RecoveryCommands, RecoveryIdentity, RecoveryOptions, RecoveryStore,
};
use rpc::errors::Cause;
use rpc::{build_router, AppState, Registry};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "recovery-test-secret";
const EMAIL: &str = "ana@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const FULLNAME: &str = "Ana Perez";
const PROFILE: Uuid = Uuid::from_u128(20);
const OLD_MODIFIED: i64 = NOW - 60 * 60 * 1000;

#[derive(Default)]
struct State {
    profiles: BTreeMap<String, AuthProfile>,
    reports: BTreeMap<String, EmailReports>,
    profile_bounces: BTreeMap<Uuid, i64>,
    profile_complaints: BTreeMap<Uuid, i64>,
    queued: Vec<(Uuid, Value, String, i64)>,
    resets: Vec<(Uuid, String, Value, String, i64)>,
}

#[derive(Clone)]
struct Store {
    state: Arc<Mutex<State>>,
}

impl Store {
    fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State::default())),
        }
    }

    fn with_profile(profile: AuthProfile) -> Self {
        let store = Self::new();
        store
            .state
            .lock()
            .expect("state")
            .profiles
            .insert(profile.email.clone(), profile);
        store
    }

    fn set_reports(&self, email: &str, bounce: bool, complaint: bool) {
        self.state
            .lock()
            .expect("state")
            .reports
            .insert(email.to_owned(), EmailReports { bounce, complaint });
    }

    fn set_profile_reports(&self, profile_id: Uuid, bounces: i64, complaints: i64) {
        let mut state = self.state.lock().expect("state");
        state.profile_bounces.insert(profile_id, bounces);
        state.profile_complaints.insert(profile_id, complaints);
    }

    fn set_muted(&self, email: &str, muted: bool) {
        if let Some(profile) = self.state.lock().expect("state").profiles.get_mut(email) {
            profile.is_muted = muted;
        }
    }

    fn set_modified_at(&self, email: &str, modified_at_ms: i64) {
        if let Some(profile) = self.state.lock().expect("state").profiles.get_mut(email) {
            profile.modified_at_ms = modified_at_ms;
        }
    }

    fn queued(&self) -> Vec<(Uuid, Value, String, i64)> {
        self.state.lock().expect("state").queued.clone()
    }

    fn resets(&self) -> Vec<(Uuid, String, Value, String, i64)> {
        self.state.lock().expect("state").resets.clone()
    }

    fn profile(&self, email: &str) -> Option<AuthProfile> {
        self.state
            .lock()
            .expect("state")
            .profiles
            .get(email)
            .cloned()
    }
}

#[async_trait::async_trait]
impl RecoveryStore for Store {
    async fn candidate(
        &self,
        email: &str,
        _complaint_max_age_ms: i64,
        _bounce_max_age_ms: i64,
    ) -> Result<Option<RecoveryCandidate>, Cause> {
        let state = self.state.lock().expect("state");
        let Some(profile) = state.profiles.get(email).cloned() else {
            return Ok(None);
        };
        Ok(Some(RecoveryCandidate {
            global_reports: state.reports.get(email).copied().unwrap_or(EmailReports {
                bounce: false,
                complaint: false,
            }),
            profile_bounces: state.profile_bounces.get(&profile.id).copied().unwrap_or(0),
            profile_complaints: state
                .profile_complaints
                .get(&profile.id)
                .copied()
                .unwrap_or(0),
            profile,
        }))
    }

    async fn identity(&self, profile_id: Uuid) -> Result<Option<RecoveryIdentity>, Cause> {
        Ok(self
            .state
            .lock()
            .expect("state")
            .profiles
            .values()
            .find(|profile| profile.id == profile_id)
            .map(|profile| RecoveryIdentity {
                email: profile.email.clone(),
                fullname: profile.fullname.clone(),
            }))
    }

    async fn queue_recovery(
        &self,
        profile_id: Uuid,
        mail: Value,
        queue: &str,
        now_ms: i64,
    ) -> Result<(), Cause> {
        self.state
            .lock()
            .expect("state")
            .queued
            .push((profile_id, mail, queue.to_owned(), now_ms));
        Ok(())
    }

    async fn reset_password(
        &self,
        profile_id: Uuid,
        password_hash: &str,
        mail: Value,
        queue: &str,
        now_ms: i64,
    ) -> Result<(), Cause> {
        let mut state = self.state.lock().expect("state");
        if let Some(profile) = state
            .profiles
            .values_mut()
            .find(|profile| profile.id == profile_id)
        {
            password_hash.clone_into(&mut profile.password_hash);
            profile.is_active = true;
        }
        state.resets.push((
            profile_id,
            password_hash.to_owned(),
            mail,
            queue.to_owned(),
            now_ms,
        ));
        Ok(())
    }
}

fn profile() -> AuthProfile {
    AuthProfile {
        id: PROFILE,
        email: EMAIL.to_owned(),
        fullname: FULLNAME.to_owned(),
        password_hash: "!".to_owned(),
        is_active: false,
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
        modified_at_ms: OLD_MODIFIED,
        props: Value::map([]),
    }
}

fn app(store: Store) -> Router {
    let mut registry = Registry::new();
    RecoveryCommands::new(
        Arc::new(store),
        session::Token::new(SECRET).expect("token"),
        "https://penpot.example/",
        "acme",
        RecoveryOptions::default(),
    )
    .with_clock(Arc::new(|| NOW))
    .register(&mut registry);
    build_router(AppState::new(registry))
}

fn one_shot() -> session::Token {
    session::Token::new(SECRET).expect("token").without_header()
}

fn token_with(issuer: &str, exp_ms: i64, profile_id: Uuid) -> String {
    let claims = Value::map([
        (Value::kw("iss"), Value::kw(issuer)),
        (Value::kw("exp"), Value::Instant(exp_ms)),
        (Value::kw("profile-id"), Value::Uuid(profile_id)),
    ]);
    one_shot().encode_claims(&claims, NOW).expect("encode")
}

fn recovery_token(profile_id: Uuid) -> String {
    token_with("password-recovery", NOW + 60_000, profile_id)
}

fn request(name: &str, params: Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri(format!("/api/main/methods/{name}"))
        .header(header::CONTENT_TYPE, "application/transit+json")
        .body(Body::from(transit::encode(&params)))
        .expect("request")
}

fn recovery_request(email: &str) -> Request<Body> {
    request(
        "request-profile-recovery",
        Value::map([(Value::kw("email"), Value::str(email))]),
    )
}

fn recover_request(token: &str, password: &str) -> Request<Body> {
    request(
        "recover-profile",
        Value::map([
            (Value::kw("token"), Value::str(token)),
            (Value::kw("password"), Value::str(password)),
        ]),
    )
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

fn code(value: &Value) -> Option<String> {
    value
        .get_kw("code")
        .and_then(Value::as_keyword)
        .map(str::to_owned)
}

fn text_body(mail: &Value) -> String {
    mail.get_kw("body")
        .and_then(Value::as_map)
        .and_then(|body| body.get(&Value::str("text/plain")))
        .and_then(Value::as_str)
        .expect("text body")
        .to_owned()
}

fn link_token(text: &str) -> String {
    text.split("token=")
        .nth(1)
        .and_then(|tail| tail.split_whitespace().next())
        .expect("token in link")
        .to_owned()
}

#[tokio::test]
async fn unknown_address_is_silent() {
    let store = Store::new();
    let response = send(&app(store.clone()), recovery_request(EMAIL)).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(store.queued().is_empty());
}

#[tokio::test]
async fn muted_profile_is_silent() {
    let store = Store::with_profile(profile());
    store.set_muted(EMAIL, true);
    let response = send(&app(store.clone()), recovery_request(EMAIL)).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(store.queued().is_empty());
}

#[tokio::test]
async fn global_bounce_or_complaint_blocks_mail() {
    for (bounce, complaint) in [(true, false), (false, true)] {
        let store = Store::with_profile(profile());
        store.set_reports(EMAIL, bounce, complaint);
        let response = send(&app(store.clone()), recovery_request(EMAIL)).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert!(store.queued().is_empty());
    }
}

#[tokio::test]
async fn profile_report_thresholds_block_mail() {
    let store = Store::with_profile(profile());
    store.set_profile_reports(PROFILE, 10, 0);
    let response = send(&app(store.clone()), recovery_request(EMAIL)).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(store.queued().is_empty());

    let store = Store::with_profile(profile());
    store.set_profile_reports(PROFILE, 0, 2);
    let response = send(&app(store.clone()), recovery_request(EMAIL)).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(store.queued().is_empty());
}

#[tokio::test]
async fn recent_attempt_is_throttled() {
    let store = Store::with_profile(profile());
    store.set_modified_at(EMAIL, NOW - 60_000);
    let response = send(&app(store.clone()), recovery_request(EMAIL)).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(store.queued().is_empty());
}

#[tokio::test]
async fn request_queues_a_fifteen_minute_recovery_mail() {
    let store = Store::with_profile(profile());
    let response = send(&app(store.clone()), recovery_request("ANA@Example.com")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let queued = store.queued();
    assert_eq!(queued.len(), 1);
    let (profile_id, mail, queue, now_ms) = &queued[0];
    assert_eq!(*profile_id, PROFILE);
    assert_eq!(queue, "acme:default");
    assert_eq!(*now_ms, NOW);
    assert_eq!(
        mail.get_kw("id").and_then(Value::as_str),
        Some("password-recovery")
    );
    assert_eq!(mail.get_kw("to").and_then(Value::as_str), Some(EMAIL));
    assert_eq!(
        mail.get_kw("subject").and_then(Value::as_str),
        Some("Password reset")
    );

    let token = link_token(&text_body(mail));
    let claims = one_shot().decode_claims(&token).expect("claims");
    assert_eq!(
        claims.get_kw("iss").and_then(Value::as_keyword),
        Some("password-recovery")
    );
    assert_eq!(
        claims.get_kw("exp"),
        Some(&Value::Instant(NOW + 15 * 60 * 1000))
    );
    assert_eq!(
        claims.get_kw("profile-id").and_then(Value::as_uuid),
        Some(PROFILE)
    );

    let identity = mail
        .get_kw("extra-data")
        .and_then(Value::as_str)
        .expect("extra-data");
    let claims = one_shot().decode_claims(identity).expect("identity claims");
    assert_eq!(
        claims.get_kw("iss").and_then(Value::as_keyword),
        Some("profile-identity")
    );
    assert_eq!(
        claims.get_kw("exp"),
        Some(&Value::Instant(NOW + 30 * 24 * 60 * 60 * 1000))
    );
}

#[tokio::test]
async fn recover_rejects_expired_token() {
    let store = Store::with_profile(profile());
    let token = token_with("password-recovery", NOW - 1, PROFILE);
    let response = send(&app(store.clone()), recover_request(&token, PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let value = body(response).await;
    assert_eq!(code(&value).as_deref(), Some("invalid-token"));
    assert_eq!(
        value.get_kw("reason").and_then(Value::as_keyword),
        Some("token-expired")
    );
    assert!(store.resets().is_empty());
}

#[tokio::test]
async fn recover_rejects_a_foreign_issuer() {
    let store = Store::with_profile(profile());
    let token = token_with("team-invitation", NOW + 60_000, PROFILE);
    let response = send(&app(store.clone()), recover_request(&token, PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let value = body(response).await;
    assert_eq!(
        value.get_kw("reason").and_then(Value::as_keyword),
        Some("invalid-issuer")
    );
    assert!(store.resets().is_empty());
}

#[tokio::test]
async fn recover_validates_strength_before_the_token() {
    let store = Store::with_profile(profile());
    let response = send(&app(store.clone()), recover_request("garbage", "short")).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let value = body(response).await;
    assert_eq!(code(&value).as_deref(), Some("weak-password"));
    assert!(store.resets().is_empty());
}

#[tokio::test]
async fn recover_updates_the_hash_and_queues_the_changed_mail() {
    let store = Store::with_profile(profile());
    let response = send(
        &app(store.clone()),
        recover_request(&recovery_token(PROFILE), PASSWORD),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let resets = store.resets();
    assert_eq!(resets.len(), 1);
    let (profile_id, hash, mail, queue, now_ms) = &resets[0];
    assert_eq!(*profile_id, PROFILE);
    assert_eq!(queue, "acme:default");
    assert_eq!(*now_ms, NOW);
    assert!(password::verify(PASSWORD, hash).expect("verify"));
    assert!(store.profile(EMAIL).expect("profile").is_active);

    assert_eq!(
        mail.get_kw("id").and_then(Value::as_str),
        Some("password-changed")
    );
    assert_eq!(mail.get_kw("to").and_then(Value::as_str), Some(EMAIL));
    assert_eq!(
        mail.get_kw("subject").and_then(Value::as_str),
        Some("Password changed")
    );
    assert!(text_body(mail).contains("Your password has been changed."));
}

#[tokio::test]
async fn recover_unknown_profile_is_silent() {
    let store = Store::with_profile(profile());
    let missing = Uuid::from_u128(99);
    let response = send(
        &app(store.clone()),
        recover_request(&recovery_token(missing), PASSWORD),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(store.resets().is_empty());
}

#[tokio::test]
async fn request_rejects_a_malformed_address() {
    let store = Store::new();
    let response = send(&app(store.clone()), recovery_request("not-an-email")).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let value = body(response).await;
    assert_eq!(code(&value).as_deref(), Some("params-validation"));
}

#[tokio::test]
async fn recover_rejects_an_overlong_token() {
    let store = Store::with_profile(profile());
    let token = "a".repeat(6001);
    let response = send(&app(store.clone()), recover_request(&token, PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(store.resets().is_empty());
}
