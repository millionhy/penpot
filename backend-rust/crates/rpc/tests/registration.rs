//! Registration and email verification through the real router (M31).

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
use rpc::commands::invitations::EmailReports;
use rpc::commands::registration::{
    InvitationTarget, NewProfile, RegistrationCommands, RegistrationOptions, RegistrationStore,
};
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
const SECRET: &str = "registration-test-secret";
const EMAIL: &str = "ana@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const FULLNAME: &str = "Ana Perez";
const TEAM: Uuid = Uuid::from_u128(10);
const PROJECT: Uuid = Uuid::from_u128(11);
const SESSION: Uuid = Uuid::from_u128(12);

#[derive(Default)]
struct State {
    profiles: BTreeMap<String, AuthProfile>,
    live: BTreeSet<(Uuid, String)>,
    reports: BTreeMap<String, EmailReports>,
    created: Vec<(NewProfile, Option<InvitationTarget>)>,
    mails: Vec<(Value, String, i64)>,
    resends: Vec<(Uuid, Value, String, i64)>,
    session_count: usize,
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

    fn add_live_invitation(&self, team_id: Uuid, email: &str) {
        self.state
            .lock()
            .expect("state")
            .live
            .insert((team_id, email.to_owned()));
    }

    fn set_reports(&self, email: &str, bounce: bool, complaint: bool) {
        self.state
            .lock()
            .expect("state")
            .reports
            .insert(email.to_owned(), EmailReports { bounce, complaint });
    }

    fn created_count(&self) -> usize {
        self.state.lock().expect("state").created.len()
    }

    fn created(&self) -> Vec<(NewProfile, Option<InvitationTarget>)> {
        self.state.lock().expect("state").created.clone()
    }

    fn mails(&self) -> Vec<(Value, String, i64)> {
        self.state.lock().expect("state").mails.clone()
    }

    fn resends(&self) -> Vec<(Uuid, Value, String, i64)> {
        self.state.lock().expect("state").resends.clone()
    }

    fn session_count(&self) -> usize {
        self.state.lock().expect("state").session_count
    }

    fn profile(&self, email: &str) -> Option<AuthProfile> {
        self.state
            .lock()
            .expect("state")
            .profiles
            .get(email)
            .cloned()
    }

    fn set_modified_at(&self, email: &str, modified_at_ms: i64) {
        if let Some(profile) = self.state.lock().expect("state").profiles.get_mut(email) {
            profile.modified_at_ms = modified_at_ms;
        }
    }

    fn verify_email(&self, profile_id: Uuid, email: &str) -> Result<Option<AuthProfile>, Cause> {
        let mut state = self.state.lock().expect("state");
        let Some(profile) = state
            .profiles
            .get_mut(email)
            .filter(|profile| profile.id == profile_id)
        else {
            return Ok(None);
        };
        if !profile.is_active {
            if profile.email != email {
                return Err(invalid_token());
            }
            profile.is_active = true;
        }
        Ok(Some(profile.clone()))
    }
}

#[async_trait::async_trait]
impl RegistrationStore for Store {
    async fn profile_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause> {
        Ok(self.profile(email))
    }

    async fn email_reports(&self, email: &str) -> Result<EmailReports, Cause> {
        Ok(self
            .state
            .lock()
            .expect("state")
            .reports
            .get(email)
            .copied()
            .unwrap_or(EmailReports {
                bounce: false,
                complaint: false,
            }))
    }

    async fn live_invitation(
        &self,
        team_id: Uuid,
        email: &str,
        _now_ms: i64,
    ) -> Result<bool, Cause> {
        Ok(self
            .state
            .lock()
            .expect("state")
            .live
            .contains(&(team_id, email.to_owned())))
    }

    async fn create_profile(
        &self,
        profile: NewProfile,
        invitation: Option<InvitationTarget>,
        mail: Option<Value>,
        queue: &str,
        now_ms: i64,
    ) -> Result<AuthProfile, Cause> {
        let mut state = self.state.lock().expect("state");
        let stored = AuthProfile {
            id: profile.id,
            email: profile.email.clone(),
            fullname: profile.fullname.clone(),
            password_hash: profile.password_hash.clone(),
            is_active: profile.is_active,
            is_blocked: false,
            is_demo: false,
            is_muted: false,
            photo_id: None,
            lang: None,
            theme: None,
            auth_backend: Some("penpot".to_owned()),
            default_project_id: Some(PROJECT),
            default_team_id: Some(TEAM),
            created_at_ms: now_ms,
            modified_at_ms: now_ms,
            props: profile.props.clone(),
        };
        state.profiles.insert(stored.email.clone(), stored.clone());
        state.created.push((profile, invitation));
        if let Some(mail) = mail {
            state.mails.push((mail, queue.to_owned(), now_ms));
        }
        Ok(stored)
    }

    async fn resend_verification(
        &self,
        profile_id: Uuid,
        mail: Value,
        queue: &str,
        now_ms: i64,
    ) -> Result<(), Cause> {
        let mut state = self.state.lock().expect("state");
        for profile in state.profiles.values_mut() {
            if profile.id == profile_id {
                profile.modified_at_ms = now_ms;
            }
        }
        state
            .resends
            .push((profile_id, mail, queue.to_owned(), now_ms));
        Ok(())
    }
}

#[async_trait::async_trait]
impl ProfileStore for Store {
    async fn find_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause> {
        Ok(self.profile(email))
    }

    async fn read(&self, id: Uuid) -> Result<Option<AuthProfile>, Cause> {
        Ok(self
            .state
            .lock()
            .expect("state")
            .profiles
            .values()
            .find(|profile| profile.id == id)
            .cloned())
    }
}

#[async_trait::async_trait]
impl SessionCreator for Store {
    async fn create_session(
        &self,
        _profile_id: Uuid,
        _user_agent: Option<&str>,
    ) -> Result<CreatedSession, Cause> {
        self.state.lock().expect("state").session_count += 1;
        Ok(CreatedSession {
            id: SESSION,
            created_at_ms: NOW,
            modified_at_ms: NOW,
        })
    }
}

#[async_trait::async_trait]
impl VerifyTokenStore for Store {
    async fn profile(&self, _profile_id: Uuid) -> Result<Option<AcceptingProfile>, Cause> {
        Ok(None)
    }

    async fn verify_email_profile(
        &self,
        profile_id: Uuid,
        email: &str,
    ) -> Result<Option<AuthProfile>, Cause> {
        self.verify_email(profile_id, email)
    }

    async fn change_email(&self, _profile_id: Uuid, _email: &str) -> Result<bool, Cause> {
        Ok(true)
    }

    async fn live_invitation(
        &self,
        _team_id: Uuid,
        _email: &str,
        _now_ms: i64,
    ) -> Result<Option<LiveInvitation>, Cause> {
        Ok(None)
    }

    async fn accept(
        &self,
        _team_id: Uuid,
        _email: &str,
        _member_id: Uuid,
        _now_ms: i64,
    ) -> Result<Option<AcceptedInvitation>, Cause> {
        Ok(None)
    }
}

struct SessionRows;

#[async_trait::async_trait]
impl SessionStore for SessionRows {
    async fn read_session(&self, id: Uuid) -> Result<Option<SessionRecord>, Cause> {
        Ok((id == SESSION).then_some(SessionRecord {
            id: SESSION,
            profile_id: Uuid::from_u128(99),
            modified_at_ms: NOW,
        }))
    }
}

fn profile(is_active: bool) -> AuthProfile {
    AuthProfile {
        id: Uuid::from_u128(20),
        email: EMAIL.to_owned(),
        fullname: FULLNAME.to_owned(),
        password_hash: password::derive(PASSWORD).expect("derive"),
        is_active,
        is_blocked: false,
        is_demo: false,
        is_muted: false,
        photo_id: None,
        lang: None,
        theme: None,
        auth_backend: Some("penpot".to_owned()),
        default_project_id: Some(PROJECT),
        default_team_id: Some(TEAM),
        created_at_ms: NOW,
        modified_at_ms: NOW,
        props: Value::map([]),
    }
}

fn options() -> RegistrationOptions {
    RegistrationOptions {
        login_with_password: true,
        registration: true,
        email_verification: true,
        email_verify_threshold_ms: 15 * 60 * 1000,
        whitelist: None,
        blacklist: BTreeSet::new(),
        version: "2.18".to_owned(),
    }
}

fn app(store: Store, options: RegistrationOptions) -> Router {
    app_with_audit(store, options, None)
}

fn app_with_audit(
    store: Store,
    options: RegistrationOptions,
    audit: Option<Arc<dyn AuditStore>>,
) -> Router {
    let mut registry = Registry::new();
    let token = session::Token::new(SECRET).expect("token");
    let cookie = session::CookiePolicy::default();

    AuthCommands {
        profiles: Arc::new(store.clone()),
        sessions: Arc::new(store.clone()),
        token: token.clone(),
        cookie: cookie.clone(),
        admins: BTreeSet::new(),
        login_enabled: true,
        lockout: None,
    }
    .register(&mut registry);

    RegistrationCommands::new(
        Arc::new(store.clone()),
        Arc::new(store.clone()),
        token.clone(),
        cookie.clone(),
        "https://penpot.example",
        "default",
        options,
    )
    .with_clock(Arc::new(|| NOW))
    .register(&mut registry);

    VerifyTokenCommands::new(
        Arc::new(store.clone()),
        Arc::new(store),
        token.clone(),
        cookie,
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

fn invite_claims(exp_ms: i64, email: &str) -> Value {
    Value::map([
        (Value::kw("iss"), Value::kw("team-invitation")),
        (Value::kw("exp"), Value::Instant(exp_ms)),
        (Value::kw("profile-id"), Value::Uuid(Uuid::from_u128(30))),
        (Value::kw("role"), Value::kw("editor")),
        (Value::kw("team-id"), Value::Uuid(TEAM)),
        (Value::kw("member-email"), Value::str(email)),
    ])
}

fn one_shot() -> session::Token {
    session::Token::new(SECRET).expect("token").without_header()
}

fn invite_token(email: &str) -> String {
    one_shot()
        .encode_claims(&invite_claims(NOW + 60_000, email), NOW)
        .expect("encode")
}

fn request(name: &str, params: Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri(format!("/api/main/methods/{name}"))
        .header(header::CONTENT_TYPE, "application/transit+json")
        .body(Body::from(transit::encode(&params)))
        .expect("request")
}

fn prepare_request(email: &str, invitation: Option<&str>) -> Request<Body> {
    let mut entries = vec![
        (Value::kw("fullname"), Value::str(FULLNAME)),
        (Value::kw("email"), Value::str(email)),
        (Value::kw("password"), Value::str(PASSWORD)),
    ];
    if let Some(token) = invitation {
        entries.push((Value::kw("invitation-token"), Value::str(token)));
    }
    request("prepare-register-profile", Value::map(entries))
}

fn register_request(token: &str) -> Request<Body> {
    request(
        "register-profile",
        Value::map([(Value::kw("token"), Value::str(token))]),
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

fn keyword(value: &Value, name: &str) -> Option<String> {
    value
        .get_kw(name)
        .and_then(Value::as_keyword)
        .map(str::to_owned)
}

fn set_cookie(response: &Response<Body>) -> Option<String> {
    response
        .headers()
        .get(header::SET_COOKIE)
        .map(|value| value.to_str().expect("ascii").to_owned())
}

async fn prepare(router: &Router, email: &str, invitation: Option<&str>) -> String {
    let response = send(router, prepare_request(email, invitation)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    value
        .get_kw("token")
        .and_then(Value::as_str)
        .expect("token")
        .to_owned()
}

async fn register(router: &Router, token: &str) -> Response<Body> {
    send(router, register_request(token)).await
}

async fn assert_error(router: &Router, request: Request<Body>, expected: &str) {
    let response = send(router, request).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        keyword(&body(response).await, "code"),
        Some(expected.to_owned())
    );
}

fn mail_text(mail: &Value) -> &str {
    mail.get_kw("body")
        .and_then(Value::as_map)
        .and_then(|body| body.get(&Value::str("text/plain")))
        .and_then(Value::as_str)
        .expect("text body")
}

fn token_from_mail(mail: &Value) -> String {
    let text = mail_text(mail);
    let rest = text.split_once("token=").expect("token in the mail").1;
    rest.split(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.')))
        .next()
        .expect("token")
        .to_owned()
}

fn claims_of(token: &str) -> transit::Map {
    let Value::Map(claims) = one_shot().decode_claims(token).expect("claims") else {
        panic!("claims are not a map");
    };
    claims
}

#[tokio::test]
async fn a_registration_enqueues_the_mail_and_the_link_opens_a_session() {
    let store = Store::new();
    let router = app(store.clone(), options());
    let token = prepare(&router, EMAIL, None).await;

    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(set_cookie(&response).is_none());
    let value = body(response).await;
    assert_eq!(value.get_kw("email").and_then(Value::as_str), Some(EMAIL));

    let created = store.created();
    assert_eq!(created.len(), 1);
    let (profile, invitation) = &created[0];
    assert!(!profile.is_active);
    assert!(invitation.is_none());
    assert_eq!(
        profile
            .props
            .get_kw("release-notes-viewed")
            .and_then(Value::as_str),
        Some("2.18")
    );

    let mails = store.mails();
    assert_eq!(mails.len(), 1);
    let (mail, queue, _) = &mails[0];
    assert_eq!(queue, "default:default");
    assert_eq!(mail.get_kw("id").and_then(Value::as_str), Some("register"));
    assert_eq!(mail.get_kw("to").and_then(Value::as_str), Some(EMAIL));
    let text = mail_text(mail);
    assert!(text.contains("https://penpot.example/?screen=auth-verify-token&token="));
    assert!(text.contains("Hi Ana Perez,"));

    let identity = mail
        .get_kw("extra-data")
        .and_then(Value::as_str)
        .expect("identity token");
    let identity_claims = claims_of(identity);
    assert_eq!(
        keyword(&Value::Map(identity_claims.clone()), "iss"),
        Some("profile-identity".to_owned())
    );
    assert_eq!(
        identity_claims.get_kw("exp").and_then(|value| match value {
            Value::Instant(exp) => Some(*exp),
            _ => None,
        }),
        Some(NOW + 30 * 24 * 60 * 60 * 1000)
    );

    let verify = token_from_mail(mail);
    let verify_claims = claims_of(&verify);
    assert_eq!(
        keyword(&Value::Map(verify_claims.clone()), "iss"),
        Some("verify-email".to_owned())
    );
    assert_eq!(
        verify_claims.get_kw("profile-id").and_then(Value::as_uuid),
        Some(profile.id)
    );
    assert_eq!(
        verify_claims.get_kw("email").and_then(Value::as_str),
        Some(EMAIL)
    );

    // The mail link finishes the loop: it activates the profile, opens the
    // session and echoes the claims.
    let response = send(
        &router,
        request(
            "verify-token",
            Value::map([(Value::kw("token"), Value::str(verify))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(set_cookie(&response).is_some());
    let value = body(response).await;
    let stored = value
        .get_kw("profile")
        .and_then(Value::as_map)
        .expect("profile");
    assert_eq!(stored.get_kw("is-active"), Some(&Value::Bool(true)));
    assert_eq!(store.session_count(), 1);
    assert!(store.profile(EMAIL).expect("profile").is_active);
}

#[tokio::test]
async fn email_verification_off_activates_and_opens_a_session() {
    let store = Store::new();
    let router = app(
        store.clone(),
        RegistrationOptions {
            email_verification: false,
            ..options()
        },
    );
    let token = prepare(&router, EMAIL, None).await;
    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(set_cookie(&response).is_some());
    let value = body(response).await;
    assert_eq!(value.get_kw("is-active"), Some(&Value::Bool(true)));
    assert!(store.mails().is_empty());
    assert!(store.created()[0].0.is_active);
}

#[tokio::test]
async fn an_invitation_registration_returns_a_member_scoped_token() {
    let store = Store::new();
    store.add_live_invitation(TEAM, EMAIL);
    let router = app(
        store.clone(),
        RegistrationOptions {
            email_verification: false,
            ..options()
        },
    );

    let invitation = invite_token(EMAIL);
    let token = prepare(&router, EMAIL, Some(&invitation)).await;
    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(set_cookie(&response).is_some());
    let value = body(response).await;
    let returned = value
        .get_kw("invitation-token")
        .and_then(Value::as_str)
        .expect("invitation token");
    let claims = claims_of(returned);
    let member_id = store.created()[0].0.id;
    assert_eq!(
        claims.get_kw("member-id").and_then(Value::as_uuid),
        Some(member_id)
    );
    assert_eq!(
        claims.get_kw("team-id").and_then(Value::as_uuid),
        Some(TEAM)
    );
    assert_eq!(
        claims.get_kw("member-email").and_then(Value::as_str),
        Some(EMAIL)
    );
    assert_eq!(
        keyword(&Value::Map(claims), "iss"),
        Some("team-invitation".to_owned())
    );
}

#[tokio::test]
async fn an_invitation_registration_fails_when_the_address_differs() {
    let store = Store::new();
    store.add_live_invitation(TEAM, "other@example.com");
    let router = app(store, options());
    let invitation = invite_token("other@example.com");
    assert_error(
        &router,
        prepare_request(EMAIL, Some(&invitation)),
        "email-does-not-match-invitation",
    )
    .await;
}

#[tokio::test]
async fn an_inactive_invitation_registration_carries_the_token_in_the_mail() {
    let store = Store::new();
    store.add_live_invitation(TEAM, EMAIL);
    let router = app(store.clone(), options());
    let invitation = invite_token(EMAIL);
    let token = prepare(&router, EMAIL, Some(&invitation)).await;
    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(set_cookie(&response).is_none());

    let mails = store.mails();
    let verify = token_from_mail(&mails[0].0);
    let claims = claims_of(&verify);
    assert_eq!(
        claims.get_kw("invitation-token").and_then(Value::as_str),
        Some(invitation.as_str())
    );
}

#[tokio::test]
async fn a_second_registration_does_not_resend_before_the_threshold() {
    let store = Store::new();
    let router = app(store.clone(), options());
    let token = prepare(&router, EMAIL, None).await;
    let first = register(&router, &token).await;
    assert!(set_cookie(&first).is_none());

    let second = register(&router, &token).await;
    assert_eq!(second.status(), StatusCode::OK);
    assert!(set_cookie(&second).is_none());
    let value = body(second).await;
    assert_eq!(
        value.get_kw("id").and_then(Value::as_uuid),
        Some(store.created()[0].0.id)
    );
    assert_eq!(store.created_count(), 1);
    assert_eq!(store.mails().len(), 1);
    assert!(store.resends().is_empty());
}

#[tokio::test]
async fn a_new_inactive_profile_records_the_verification_action() {
    let store = Store::new();
    let audit = Arc::new(AuditRows::default());
    let router = app_with_audit(store.clone(), options(), Some(audit.clone()));
    let token = prepare(&router, EMAIL, None).await;

    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "register-profile")
        .collect();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    let profile_id = store.created()[0].0.id;
    assert_eq!(row.profile_id, profile_id);
    assert_eq!(
        row.context.get_kw("action").and_then(Value::as_str),
        Some("email-verification")
    );
    assert_eq!(
        row.props.get_kw("id").and_then(Value::as_uuid),
        Some(profile_id)
    );
    assert_eq!(row.props.get_kw("is-active"), Some(&Value::Bool(false)));
    assert_eq!(
        row.props.get_kw("from-invitation"),
        Some(&Value::Bool(false))
    );
    assert!(row.props.get_kw("token").is_none());
    assert!(row.props.get_kw("password").is_none());
}

#[tokio::test]
async fn an_active_registration_records_the_login_action() {
    let store = Store::new();
    let audit = Arc::new(AuditRows::default());
    let router = app_with_audit(
        store.clone(),
        RegistrationOptions {
            email_verification: false,
            ..options()
        },
        Some(audit.clone()),
    );
    let token = prepare(&router, EMAIL, None).await;

    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "register-profile")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].context.get_kw("action").and_then(Value::as_str),
        Some("login")
    );
    assert_eq!(rows[0].props.get_kw("is-active"), Some(&Value::Bool(true)));
    assert_eq!(
        rows[0].props.get_kw("from-invitation"),
        Some(&Value::Bool(false))
    );
}

#[tokio::test]
async fn an_invitation_registration_records_the_accept_action() {
    let store = Store::new();
    store.add_live_invitation(TEAM, EMAIL);
    let audit = Arc::new(AuditRows::default());
    let router = app_with_audit(
        store.clone(),
        RegistrationOptions {
            email_verification: false,
            ..options()
        },
        Some(audit.clone()),
    );
    let invitation = invite_token(EMAIL);
    let token = prepare(&router, EMAIL, Some(&invitation)).await;

    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "register-profile")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].context.get_kw("action").and_then(Value::as_str),
        Some("accept-invitation")
    );
    assert_eq!(
        rows[0].props.get_kw("from-invitation"),
        Some(&Value::Bool(true))
    );
    assert_eq!(rows[0].props.get_kw("is-active"), Some(&Value::Bool(true)));
}

#[tokio::test]
async fn a_second_registration_resends_after_the_threshold() {
    let store = Store::new();
    let router = app(store.clone(), options());
    let token = prepare(&router, EMAIL, None).await;
    let _ = register(&router, &token).await;
    store.set_modified_at(EMAIL, NOW - 20 * 60 * 1000);

    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(set_cookie(&response).is_none());
    let resends = store.resends();
    assert_eq!(resends.len(), 1);
    assert_eq!(resends[0].0, store.created()[0].0.id);
    assert_eq!(resends[0].3, NOW);
    assert_eq!(store.profile(EMAIL).expect("profile").modified_at_ms, NOW);
}

#[tokio::test]
async fn a_retry_past_the_threshold_records_the_resend_action() {
    let store = Store::new();
    let audit = Arc::new(AuditRows::default());
    let router = app_with_audit(store.clone(), options(), Some(audit.clone()));
    let token = prepare(&router, EMAIL, None).await;
    let _ = register(&router, &token).await;
    store.set_modified_at(EMAIL, NOW - 20 * 60 * 1000);

    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "register-profile-retry")
        .collect();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    let profile_id = store.created()[0].0.id;
    assert_eq!(row.profile_id, profile_id);
    assert_eq!(
        row.context.get_kw("action").and_then(Value::as_str),
        Some("resend-email-verification")
    );
    assert_eq!(
        row.props.get_kw("id").and_then(Value::as_uuid),
        Some(profile_id)
    );
    assert_eq!(
        row.props.get_kw("email").and_then(Value::as_str),
        Some(EMAIL)
    );
    assert!(row.props.get_kw("token").is_none());
    assert!(row.props.get_kw("password").is_none());
    assert!(row.props.get_kw("from-invitation").is_none());
}

#[tokio::test]
async fn complaints_win_over_the_resend_window() {
    let store = Store::new();
    let audit = Arc::new(AuditRows::default());
    let router = app_with_audit(store.clone(), options(), Some(audit.clone()));
    let token = prepare(&router, EMAIL, None).await;
    let _ = register(&router, &token).await;
    store.set_reports(EMAIL, true, false);
    store.set_modified_at(EMAIL, NOW - 20 * 60 * 1000);

    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(store.resends().is_empty());

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "register-profile-retry")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].context.get_kw("action").and_then(Value::as_str),
        Some("ignore-because-complaints")
    );
}

#[tokio::test]
async fn a_blocked_profile_gets_only_the_identity() {
    // An active profile never reaches `register-profile` (prepare refuses it),
    // so this models an account blocked between the two calls.
    let mut blocked = profile(false);
    blocked.is_blocked = true;
    let store = Store::with_profile(blocked.clone());
    let router = app(store.clone(), options());
    let token = prepare(&router, EMAIL, None).await;

    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(set_cookie(&response).is_none());
    let value = body(response).await;
    assert_eq!(
        value.get_kw("id").and_then(Value::as_uuid),
        Some(blocked.id)
    );
    assert_eq!(value.get_kw("email").and_then(Value::as_str), Some(EMAIL));
    assert_eq!(store.session_count(), 0);
}

#[tokio::test]
async fn a_blocked_retry_records_profile_props_and_context() {
    let mut blocked = profile(false);
    blocked.is_blocked = true;
    blocked.props = Value::map([(Value::kw("newsletter-updates"), Value::Bool(true))]);
    let store = Store::with_profile(blocked.clone());
    let audit = Arc::new(AuditRows::default());
    let router = app_with_audit(store.clone(), options(), Some(audit.clone()));
    let token = prepare(&router, EMAIL, None).await;

    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "register-profile-retry")
        .collect();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.profile_id, blocked.id);
    assert_eq!(
        row.context.get_kw("action").and_then(Value::as_str),
        Some("ignore-because-blocked")
    );
    assert_eq!(
        row.props.get_kw("id").and_then(Value::as_uuid),
        Some(blocked.id)
    );
    assert_eq!(
        row.props.get_kw("email").and_then(Value::as_str),
        Some(EMAIL)
    );
    assert_eq!(
        row.props.get_kw("from-invitation"),
        Some(&Value::Bool(false))
    );
    assert_eq!(
        row.props.get_kw("newsletter-updates"),
        Some(&Value::Bool(true))
    );
    assert!(row.props.get_kw("token").is_none());
    assert!(row.props.get_kw("password").is_none());
}

#[tokio::test]
async fn an_active_profile_cannot_be_prepared_for_registration() {
    let store = Store::with_profile(profile(true));
    let router = app(store, options());
    assert_error(
        &router,
        prepare_request(EMAIL, None),
        "email-already-exists",
    )
    .await;
}

#[tokio::test]
async fn an_inactive_profile_with_verification_off_is_already_taken() {
    let store = Store::with_profile(profile(false));
    let router = app(
        store,
        RegistrationOptions {
            email_verification: false,
            ..options()
        },
    );
    let token = prepare(&router, EMAIL, None).await;
    assert_error(&router, register_request(&token), "email-already-exists").await;
}

#[tokio::test]
async fn registration_without_the_flag_requires_an_invitation() {
    let store = Store::new();
    let router = app(
        store.clone(),
        RegistrationOptions {
            registration: false,
            ..options()
        },
    );
    assert_error(
        &router,
        prepare_request(EMAIL, None),
        "registration-disabled",
    )
    .await;

    store.add_live_invitation(TEAM, EMAIL);
    let invitation = invite_token(EMAIL);
    let token = prepare(&router, EMAIL, Some(&invitation)).await;
    let response = register(&router, &token).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(store.created_count(), 1);
}

#[tokio::test]
async fn the_whitelist_and_blacklist_restrict_the_domain() {
    let store = Store::new();
    let mut options = options();
    options.whitelist = Some(BTreeSet::from(["example.com".to_owned()]));
    options.blacklist = BTreeSet::from(["blocked.example.com".to_owned()]);
    let router = app(store, options);

    assert_error(
        &router,
        prepare_request("ana@other.test", None),
        "email-domain-is-not-allowed",
    )
    .await;
    assert_error(
        &router,
        prepare_request("ana@sub.blocked.example.com", None),
        "email-domain-is-not-allowed",
    )
    .await;
    let token = prepare(&router, EMAIL, None).await;
    assert!(!token.is_empty());
}

#[tokio::test]
async fn bounce_reports_block_the_registration() {
    let store = Store::new();
    store.set_reports(EMAIL, true, false);
    let router = app(store, options());
    assert_error(
        &router,
        prepare_request(EMAIL, None),
        "email-has-permanent-bounces",
    )
    .await;
}

#[tokio::test]
async fn the_email_cannot_be_the_password() {
    let router = app(Store::new(), options());
    let params = Value::map([
        (Value::kw("fullname"), Value::str(FULLNAME)),
        (Value::kw("email"), Value::str(EMAIL)),
        (Value::kw("password"), Value::str(EMAIL)),
    ]);
    assert_error(
        &router,
        request("prepare-register-profile", params),
        "email-as-password",
    )
    .await;
}

#[tokio::test]
async fn login_returns_the_invitation_token_for_the_matching_member() {
    let mut member = profile(true);
    member.id = Uuid::from_u128(40);
    let store = Store::with_profile(member.clone());
    let router = app(store, options());

    let exp = session::now_ms() + 3_600_000;
    let mut claims = invite_claims(exp, EMAIL);
    if let Value::Map(map) = &mut claims {
        map.insert(Value::kw("member-id"), Value::Uuid(member.id));
    }
    let invitation = one_shot()
        .encode_claims(&claims, session::now_ms())
        .expect("encode");
    let params = Value::map([
        (Value::kw("email"), Value::str(EMAIL)),
        (Value::kw("password"), Value::str(PASSWORD)),
        (
            Value::kw("invitation-token"),
            Value::str(invitation.clone()),
        ),
    ]);
    let response = send(&router, request("login-with-password", params)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    let map = value.as_map().expect("map");
    assert_eq!(map.len(), 1);
    assert_eq!(
        map.get_kw("invitation-token").and_then(Value::as_str),
        Some(invitation.as_str())
    );
}

#[tokio::test]
async fn login_ignores_an_invitation_for_another_member() {
    let store = Store::with_profile(profile(true));
    let router = app(store, options());
    let exp = session::now_ms() + 3_600_000;
    let mut claims = invite_claims(exp, EMAIL);
    if let Value::Map(map) = &mut claims {
        map.insert(Value::kw("member-id"), Value::Uuid(Uuid::from_u128(41)));
    }
    let invitation = one_shot()
        .encode_claims(&claims, session::now_ms())
        .expect("encode");
    let params = Value::map([
        (Value::kw("email"), Value::str(EMAIL)),
        (Value::kw("password"), Value::str(PASSWORD)),
        (Value::kw("invitation-token"), Value::str(invitation)),
    ]);
    let response = send(&router, request("login-with-password", params)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert!(value.get_kw("invitation-token").is_none());
    assert_eq!(value.get_kw("email").and_then(Value::as_str), Some(EMAIL));
}

fn invalid_token() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("invalid-token")),
    ]))
}
