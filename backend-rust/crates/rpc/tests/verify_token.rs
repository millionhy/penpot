//! `verify-token` for team invitations through the real router (M30).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::audit::{AuditRow, AuditStore};
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::commands::teams::TeamRole;
use rpc::commands::verify_token::{
    AcceptedInvitation, AcceptingProfile, LiveInvitation, VerifyTokenCommands, VerifyTokenStore,
};
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "verify-token-test-secret";
const EMAIL: &str = "owner@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const TEAM: Uuid = Uuid::from_u128(3);
const INVITER: Uuid = Uuid::from_u128(4);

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

type AcceptCall = (Uuid, String, Uuid);

#[derive(Clone)]
struct Store {
    profiles: BTreeMap<Uuid, AcceptingProfile>,
    email_profiles: BTreeMap<Uuid, AuthProfile>,
    live: BTreeMap<(Uuid, String), LiveInvitation>,
    accepted: Arc<Mutex<Vec<AcceptCall>>>,
    verified: Arc<Mutex<Vec<Uuid>>>,
    changed_emails: Arc<Mutex<Vec<(Uuid, String)>>>,
}

impl Store {
    fn empty() -> Self {
        Self {
            profiles: BTreeMap::new(),
            email_profiles: BTreeMap::new(),
            live: BTreeMap::new(),
            accepted: Arc::new(Mutex::new(Vec::new())),
            verified: Arc::new(Mutex::new(Vec::new())),
            changed_emails: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn pending(&mut self, email: &str, role: TeamRole) -> String {
        self.live.insert(
            (TEAM, email.to_owned()),
            LiveInvitation {
                role,
                created_by: Some(INVITER),
            },
        );
        token(claims(NOW + 60_000, email, None))
    }

    fn accepted(&self) -> Vec<AcceptCall> {
        self.accepted.lock().expect("accepted").clone()
    }

    fn verified(&self) -> Vec<Uuid> {
        self.verified.lock().expect("verified").clone()
    }

    fn changed_emails(&self) -> Vec<(Uuid, String)> {
        self.changed_emails.lock().expect("changed emails").clone()
    }
}

#[async_trait::async_trait]
impl VerifyTokenStore for Store {
    async fn profile(&self, profile_id: Uuid) -> Result<Option<AcceptingProfile>, Cause> {
        Ok(self.profiles.get(&profile_id).cloned())
    }

    async fn verify_email_profile(
        &self,
        profile_id: Uuid,
        email: &str,
    ) -> Result<Option<AuthProfile>, Cause> {
        let Some(profile) = self.email_profiles.get(&profile_id) else {
            return Ok(None);
        };
        let mut profile = profile.clone();
        if !profile.is_active {
            if profile.email != email {
                return Err(Cause::error(Value::map([
                    (Value::kw("type"), Value::kw("validation")),
                    (Value::kw("code"), Value::kw("invalid-token")),
                ])));
            }
            profile.is_active = true;
            self.verified.lock().expect("verified").push(profile_id);
        }
        Ok(Some(profile))
    }

    async fn change_email(&self, profile_id: Uuid, email: &str) -> Result<bool, Cause> {
        if !self.email_profiles.contains_key(&profile_id) {
            return Ok(false);
        }
        if self
            .email_profiles
            .values()
            .any(|profile| profile.email == email)
        {
            return Err(Cause::error(Value::map([
                (Value::kw("type"), Value::kw("validation")),
                (Value::kw("code"), Value::kw("email-already-exists")),
            ])));
        }
        self.changed_emails
            .lock()
            .expect("changed emails")
            .push((profile_id, email.to_owned()));
        Ok(true)
    }

    async fn live_invitation(
        &self,
        team_id: Uuid,
        email: &str,
        _now_ms: i64,
    ) -> Result<Option<LiveInvitation>, Cause> {
        Ok(self.live.get(&(team_id, email.to_owned())).cloned())
    }

    async fn accept(
        &self,
        team_id: Uuid,
        email: &str,
        member_id: Uuid,
        _now_ms: i64,
    ) -> Result<Option<AcceptedInvitation>, Cause> {
        let Some(live) = self.live.get(&(team_id, email.to_owned())) else {
            return Ok(None);
        };
        self.accepted
            .lock()
            .expect("accepted")
            .push((team_id, email.to_owned(), member_id));
        Ok(Some(AcceptedInvitation {
            role: live.role,
            created_by: live.created_by,
        }))
    }
}

fn profile() -> AuthProfile {
    AuthProfile {
        id: PROFILE,
        email: EMAIL.to_owned(),
        fullname: "Ana Perez".to_owned(),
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
        default_team_id: Some(TEAM),
        created_at_ms: NOW,
        modified_at_ms: NOW,
        props: Value::map([]),
    }
}

fn token(claims: Value) -> String {
    session::Token::new(SECRET)
        .expect("token")
        .without_header()
        .encode_claims(&claims, NOW)
        .expect("encode")
}

fn claims(exp_ms: i64, email: &str, member_id: Option<Uuid>) -> Value {
    let mut entries = vec![
        (Value::kw("iss"), Value::kw("team-invitation")),
        (Value::kw("exp"), Value::Instant(exp_ms)),
        (Value::kw("profile-id"), Value::Uuid(INVITER)),
        (Value::kw("role"), Value::kw("editor")),
        (Value::kw("team-id"), Value::Uuid(TEAM)),
        (Value::kw("member-email"), Value::str(email)),
    ];
    if let Some(member_id) = member_id {
        entries.push((Value::kw("member-id"), Value::Uuid(member_id)));
    }
    Value::map(entries)
}

fn verify_email_claims(
    exp_ms: i64,
    profile_id: Uuid,
    email: &str,
    invitation_token: Option<&str>,
) -> String {
    let mut entries = vec![
        (Value::kw("iss"), Value::kw("verify-email")),
        (Value::kw("exp"), Value::Instant(exp_ms)),
        (Value::kw("profile-id"), Value::Uuid(profile_id)),
        (Value::kw("email"), Value::str(email)),
    ];
    if let Some(token) = invitation_token {
        entries.push((Value::kw("invitation-token"), Value::str(token)));
    }
    token(Value::map(entries))
}

fn change_email_claims(exp_ms: i64, profile_id: Uuid, email: &str) -> String {
    token(Value::map([
        (Value::kw("iss"), Value::kw("change-email")),
        (Value::kw("exp"), Value::Instant(exp_ms)),
        (Value::kw("profile-id"), Value::Uuid(profile_id)),
        (Value::kw("email"), Value::str(email)),
    ]))
}

fn app(store: Store) -> Router {
    build_app(store, None)
}

fn app_with_audit(store: Store, audit: Arc<dyn AuditStore>) -> Router {
    build_app(store, Some(audit))
}

fn build_app(store: Store, audit: Option<Arc<dyn AuditStore>>) -> Router {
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

    VerifyTokenCommands::new(
        Arc::new(store) as Arc<dyn VerifyTokenStore>,
        Arc::new(NewSessions),
        token.clone(),
        session::CookiePolicy::default(),
    )
    .with_clock(Arc::new(|| NOW))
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

fn post(token: &str) -> Request<Body> {
    let params = Value::map([(Value::kw("token"), Value::str(token))]);
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/verify-token")
        .header(header::CONTENT_TYPE, "application/transit+json")
        .body(Body::from(transit::encode(&params)))
        .expect("request")
}

fn post_as(cookie: &str, token: &str) -> Request<Body> {
    let params = Value::map([(Value::kw("token"), Value::str(token))]);
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/verify-token")
        .header(header::CONTENT_TYPE, "application/transit+json")
        .header(header::COOKIE, cookie)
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

fn keyword(value: &Value, name: &str) -> Option<String> {
    value
        .get_kw(name)
        .and_then(Value::as_keyword)
        .map(str::to_owned)
}

async fn assert_error(router: &Router, request: Request<Body>, expected: &str) {
    let response = send(router, request).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        keyword(&body(response).await, "code"),
        Some(expected.to_owned())
    );
}

#[tokio::test]
async fn a_missing_token_is_a_params_validation_error() {
    let router = app(Store::empty());
    let response = send(
        &router,
        Request::builder()
            .method(Method::POST)
            .uri("/api/main/methods/verify-token")
            .header(header::CONTENT_TYPE, "application/transit+json")
            .body(Body::from(transit::encode(&Value::map([]))))
            .expect("request"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        keyword(&body(response).await, "code"),
        Some("params-validation".to_owned())
    );
}

#[tokio::test]
async fn an_overlong_token_is_a_params_validation_error() {
    let router = app(Store::empty());
    let response = send(&router, post(&"a".repeat(5001))).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        keyword(&body(response).await, "code"),
        Some("params-validation".to_owned())
    );
}

#[tokio::test]
async fn an_expired_token_reports_token_expired() {
    let router = app(Store::empty());
    let expired = token(claims(NOW - 1, EMAIL, None));
    let response = send(&router, post(&expired)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let value = body(response).await;
    assert_eq!(keyword(&value, "code"), Some("invalid-token".to_owned()));
    assert_eq!(keyword(&value, "reason"), Some("token-expired".to_owned()));
}

#[tokio::test]
async fn a_token_signed_with_another_secret_is_invalid() {
    let router = app(Store::empty());
    let foreign = session::Token::new("another-secret")
        .expect("token")
        .without_header()
        .encode_claims(&claims(NOW + 60_000, EMAIL, None), NOW)
        .expect("encode");
    assert_error(&router, post(&foreign), "invalid-token").await;
}

#[tokio::test]
async fn an_unported_issuer_is_invalid() {
    let router = app(Store::empty());
    let wrong = token(Value::map([
        (Value::kw("iss"), Value::kw("auth")),
        (Value::kw("exp"), Value::Instant(NOW + 60_000)),
        (Value::kw("profile-id"), Value::Uuid(PROFILE)),
    ]));
    assert_error(&router, post(&wrong), "invalid-token").await;
}

#[tokio::test]
async fn an_organization_token_is_rejected_as_invalid_claims() {
    let router = app(Store::empty());
    let organization = token(Value::map([
        (Value::kw("iss"), Value::kw("team-invitation")),
        (Value::kw("exp"), Value::Instant(NOW + 60_000)),
        (Value::kw("profile-id"), Value::Uuid(INVITER)),
        (Value::kw("role"), Value::kw("editor")),
        (Value::kw("organization-id"), Value::Uuid(TEAM)),
        (Value::kw("member-email"), Value::str(EMAIL)),
    ]));
    assert_error(&router, post(&organization), "invalid-invitation-token").await;
}

#[tokio::test]
async fn an_anonymous_invitation_points_to_register() {
    let mut store = Store::empty();
    let invite = store.pending(EMAIL, TeamRole::Editor);
    let router = app(store);

    let response = send(&router, post(&invite)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(keyword(&value, "iss"), Some("team-invitation".to_owned()));
    assert_eq!(keyword(&value, "state"), Some("pending".to_owned()));
    assert_eq!(
        keyword(&value, "redirect-to"),
        Some("auth-register".to_owned())
    );
    assert_eq!(
        value.get_kw("invitation-token").and_then(Value::as_str),
        Some(invite.as_str())
    );
}

#[tokio::test]
async fn an_anonymous_invitation_with_a_member_points_to_login() {
    let mut store = Store::empty();
    let invite = token(claims(NOW + 60_000, EMAIL, Some(PROFILE)));
    store.live.insert(
        (TEAM, EMAIL.to_owned()),
        LiveInvitation {
            role: TeamRole::Viewer,
            created_by: Some(INVITER),
        },
    );
    let router = app(store);

    let value = body(send(&router, post(&invite)).await).await;
    assert_eq!(keyword(&value, "state"), Some("pending".to_owned()));
    assert_eq!(
        keyword(&value, "redirect-to"),
        Some("auth-login".to_owned())
    );
}

#[tokio::test]
async fn an_anonymous_invitation_without_a_live_row_is_invalid() {
    let router = app(Store::empty());
    let invite = token(claims(NOW + 60_000, EMAIL, None));
    assert_error(&router, post(&invite), "invalid-token").await;
}

#[tokio::test]
async fn a_logged_in_member_accepts_the_invitation() {
    let mut store = Store::empty();
    store.profiles.insert(
        PROFILE,
        AcceptingProfile {
            id: PROFILE,
            email: EMAIL.to_owned(),
            is_active: false,
            is_blocked: false,
        },
    );
    let invite = store.pending(EMAIL, TeamRole::Viewer);
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;

    let response = send(&router, post_as(&cookie, &invite)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(keyword(&value, "iss"), Some("team-invitation".to_owned()));
    assert_eq!(keyword(&value, "state"), Some("created".to_owned()));
    assert_eq!(
        value.get_kw("profile-id").and_then(Value::as_uuid),
        Some(INVITER)
    );
    assert_eq!(
        value.get_kw("member-id").and_then(Value::as_uuid),
        Some(PROFILE)
    );
    assert_eq!(value.get_kw("team-id").and_then(Value::as_uuid), Some(TEAM));
    assert_eq!(store.accepted(), vec![(TEAM, EMAIL.to_owned(), PROFILE)]);
}

#[tokio::test]
async fn an_email_mismatch_is_reported_and_not_consumed() {
    let mut store = Store::empty();
    store.profiles.insert(
        PROFILE,
        AcceptingProfile {
            id: PROFILE,
            email: EMAIL.to_owned(),
            is_active: true,
            is_blocked: false,
        },
    );
    let invite = store.pending("other@example.com", TeamRole::Editor);
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;

    let response = send(&router, post_as(&cookie, &invite)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let value = body(response).await;
    assert_eq!(keyword(&value, "code"), Some("invalid-token".to_owned()));
    assert_eq!(keyword(&value, "reason"), Some("email-mismatch".to_owned()));
    assert!(store.accepted().is_empty());
}

#[tokio::test]
async fn a_blocked_profile_cannot_accept() {
    let mut store = Store::empty();
    store.profiles.insert(
        PROFILE,
        AcceptingProfile {
            id: PROFILE,
            email: EMAIL.to_owned(),
            is_active: true,
            is_blocked: true,
        },
    );
    let invite = store.pending(EMAIL, TeamRole::Editor);
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;

    assert_error(&router, post_as(&cookie, &invite), "profile-blocked").await;
    assert!(store.accepted().is_empty());
}

#[tokio::test]
async fn a_member_id_that_matches_accepts_a_renamed_profile() {
    let mut store = Store::empty();
    store.profiles.insert(
        PROFILE,
        AcceptingProfile {
            id: PROFILE,
            email: "renamed@example.com".to_owned(),
            is_active: true,
            is_blocked: false,
        },
    );
    let invite = token(claims(NOW + 60_000, EMAIL, Some(PROFILE)));
    store.live.insert(
        (TEAM, EMAIL.to_owned()),
        LiveInvitation {
            role: TeamRole::Admin,
            created_by: Some(INVITER),
        },
    );
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;

    let value = body(send(&router, post_as(&cookie, &invite)).await).await;
    assert_eq!(keyword(&value, "state"), Some("created".to_owned()));
    assert_eq!(store.accepted().len(), 1);
}

#[tokio::test]
async fn verify_email_activates_the_profile_and_sets_a_cookie() {
    let mut store = Store::empty();
    let mut pending = profile();
    pending.is_active = false;
    store.email_profiles.insert(PROFILE, pending);
    let router = app(store.clone());

    let verify = verify_email_claims(NOW + 60_000, PROFILE, EMAIL, None);
    let response = send(&router, post(&verify)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let set_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .expect("set-cookie")
        .to_str()
        .expect("ascii")
        .to_owned();
    assert!(set_cookie.starts_with("auth-token="));

    let value = body(response).await;
    assert_eq!(keyword(&value, "iss"), Some("verify-email".to_owned()));
    let stored = value
        .get_kw("profile")
        .and_then(Value::as_map)
        .expect("profile");
    assert_eq!(stored.get_kw("id").and_then(Value::as_uuid), Some(PROFILE));
    assert_eq!(stored.get_kw("is-active"), Some(&Value::Bool(true)));
    assert_eq!(store.verified(), vec![PROFILE]);
}

#[tokio::test]
async fn verify_email_records_the_profile_props_for_audit() {
    let audit = Arc::new(AuditRows::default());
    let mut store = Store::empty();
    let mut pending = profile();
    pending.is_active = false;
    store.email_profiles.insert(PROFILE, pending);
    let router = app_with_audit(store, audit.clone());

    let verify = verify_email_claims(NOW + 60_000, PROFILE, EMAIL, None);
    let response = send(&router, post(&verify)).await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "verify-profile-email")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].profile_id, PROFILE);
    assert_eq!(rows[0].props.get_kw("id"), Some(&Value::Uuid(PROFILE)));
    assert_eq!(rows[0].props.get_kw("email"), Some(&Value::str(EMAIL)));
    assert_eq!(rows[0].props.get_kw("is-active"), Some(&Value::Bool(true)));
    assert_eq!(
        rows[0].props.get_kw("default-team-id"),
        Some(&Value::Uuid(TEAM))
    );
}

#[tokio::test]
async fn verify_email_rejects_a_mismatched_address_while_inactive() {
    let mut store = Store::empty();
    let mut pending = profile();
    pending.is_active = false;
    store.email_profiles.insert(PROFILE, pending);
    let router = app(store.clone());

    let verify = verify_email_claims(NOW + 60_000, PROFILE, "other@example.com", None);
    assert_error(&router, post(&verify), "invalid-token").await;
    assert!(store.verified().is_empty());
}

#[tokio::test]
async fn verify_email_accepts_a_stale_address_on_an_active_profile() {
    let mut store = Store::empty();
    store.email_profiles.insert(PROFILE, profile());
    let router = app(store.clone());

    let verify = verify_email_claims(NOW + 60_000, PROFILE, "old@example.com", None);
    let response = send(&router, post(&verify)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(store.verified().is_empty());
}

#[tokio::test]
async fn verify_email_keeps_the_invitation_token() {
    let mut store = Store::empty();
    let mut pending = profile();
    pending.is_active = false;
    store.email_profiles.insert(PROFILE, pending);
    let router = app(store.clone());

    let verify = verify_email_claims(NOW + 60_000, PROFILE, EMAIL, Some("invitation-jwe"));
    let value = body(send(&router, post(&verify)).await).await;
    assert_eq!(
        value.get_kw("invitation-token").and_then(Value::as_str),
        Some("invitation-jwe")
    );
    assert_eq!(store.verified(), vec![PROFILE]);
}

#[tokio::test]
async fn verify_email_for_an_unknown_profile_is_not_found() {
    let router = app(Store::empty());
    let verify = verify_email_claims(NOW + 60_000, Uuid::from_u128(99), EMAIL, None);
    let response = send(&router, post(&verify)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        keyword(&body(response).await, "code"),
        Some("object-not-found".to_owned())
    );
}

#[tokio::test]
async fn change_email_updates_the_profile_without_a_session() {
    let mut store = Store::empty();
    store.email_profiles.insert(PROFILE, profile());
    let router = app(store.clone());

    let change = change_email_claims(NOW + 60_000, PROFILE, "new@example.com");
    let response = send(&router, post(&change)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().get(header::SET_COOKIE).is_none());
    let value = body(response).await;
    assert_eq!(keyword(&value, "iss"), Some("change-email".to_owned()));
    assert_eq!(
        value.get_kw("email").and_then(Value::as_str),
        Some("new@example.com")
    );
    assert_eq!(
        store.changed_emails(),
        vec![(PROFILE, "new@example.com".to_owned())]
    );
}

#[tokio::test]
async fn change_email_records_the_new_address_for_audit() {
    let audit = Arc::new(AuditRows::default());
    let mut store = Store::empty();
    store.email_profiles.insert(PROFILE, profile());
    let router = app_with_audit(store, audit.clone());

    let change = change_email_claims(NOW + 60_000, PROFILE, "new@example.com");
    let response = send(&router, post(&change)).await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "update-profile-email")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].profile_id, PROFILE);
    assert_eq!(
        rows[0].props.get_kw("email"),
        Some(&Value::str("new@example.com"))
    );
    assert!(rows[0].props.get_kw("token").is_none());
}

#[tokio::test]
async fn change_email_rejects_an_address_already_taken() {
    let mut store = Store::empty();
    store.email_profiles.insert(PROFILE, profile());
    let mut other = profile();
    other.id = Uuid::from_u128(20);
    other.email = "taken@example.com".to_owned();
    store.email_profiles.insert(other.id, other);
    let router = app(store.clone());

    let change = change_email_claims(NOW + 60_000, PROFILE, "taken@example.com");
    assert_error(&router, post(&change), "email-already-exists").await;
    assert!(store.changed_emails().is_empty());
}

#[tokio::test]
async fn change_email_for_an_unknown_profile_is_invalid() {
    let router = app(Store::empty());
    let change = change_email_claims(NOW + 60_000, PROFILE, "new@example.com");
    assert_error(&router, post(&change), "invalid-token").await;
}

#[tokio::test]
async fn change_email_rejects_a_malformed_address() {
    let mut store = Store::empty();
    store.email_profiles.insert(PROFILE, profile());
    let router = app(store.clone());

    let change = change_email_claims(NOW + 60_000, PROFILE, "not-an-email");
    assert_error(&router, post(&change), "invalid-token").await;
    assert!(store.changed_emails().is_empty());
}
