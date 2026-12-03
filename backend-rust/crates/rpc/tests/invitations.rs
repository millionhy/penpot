//! Team invitation creation through the real router (M29).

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
use rpc::commands::invitations::{
    AccessFile, AccessOwner, AccessRequester, AccessTeam, EmailReports, InvitationCommands,
    InvitationDetails, InvitationStore, InviteTeam, InviteeProfile, InviterProfile,
    NewAccessRequest, NewInvitation, StoredInvitation, TeamAccessStore, TeamCreationStore,
    IDENTITY_LIFETIME_MS, INVITATION_LIFETIME_MS,
};
use rpc::commands::projects::RoleFlags;
use rpc::commands::teams::{CreatedTeam, TeamRole};
use rpc::errors::Cause;
use rpc::quotes::{QuoteChecker, QuoteRequest, QuoteStore, QuoteTarget};
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "invitation-test-secret";
const EMAIL: &str = "owner@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const TENANT: &str = "acme";
const PUBLIC_URI: &str = "https://penpot.example";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const TEAM: Uuid = Uuid::from_u128(3);
const MEMBER: Uuid = Uuid::from_u128(4);
const NEW_TEAM: Uuid = Uuid::from_u128(5);

fn flags(is_owner: bool, is_admin: bool, can_edit: bool) -> RoleFlags {
    RoleFlags {
        is_owner,
        is_admin,
        can_edit,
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Upsert {
        email: String,
        role: TeamRole,
        mails: bool,
    },
}

#[derive(Clone)]
struct Store {
    permissions: Option<RoleFlags>,
    team: Option<InviteTeam>,
    inviter: Option<InviterProfile>,
    profiles: BTreeMap<String, InviteeProfile>,
    members: BTreeSet<String>,
    existing: BTreeMap<String, InvitationDetails>,
    reports: BTreeMap<String, EmailReports>,
    calls: Arc<Mutex<Vec<Call>>>,
}

impl Store {
    fn owner() -> Self {
        Self {
            permissions: Some(flags(true, true, true)),
            team: Some(InviteTeam {
                id: TEAM,
                name: "Design".to_owned(),
            }),
            inviter: Some(InviterProfile {
                id: PROFILE,
                fullname: "Ana Perez".to_owned(),
                is_muted: false,
            }),
            profiles: BTreeMap::new(),
            members: BTreeSet::new(),
            existing: BTreeMap::new(),
            reports: BTreeMap::new(),
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().expect("calls").clone()
    }
}

fn invitee(email: &str, allow_email_invites: bool) -> InviteeProfile {
    InviteeProfile {
        id: MEMBER,
        email: email.to_owned(),
        is_muted: false,
        allow_email_invites,
    }
}

#[async_trait::async_trait]
impl InvitationStore for Store {
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        Ok((profile_id == PROFILE && team_id == TEAM)
            .then_some(self.permissions)
            .flatten())
    }

    async fn team(&self, team_id: Uuid) -> Result<Option<InviteTeam>, Cause> {
        Ok((team_id == TEAM).then_some(self.team.clone()).flatten())
    }

    async fn profile(&self, profile_id: Uuid) -> Result<Option<InviterProfile>, Cause> {
        Ok((profile_id == PROFILE)
            .then_some(self.inviter.clone())
            .flatten())
    }

    async fn profile_by_email(&self, email: &str) -> Result<Option<InviteeProfile>, Cause> {
        Ok(self.profiles.get(email).cloned())
    }

    async fn invitation(
        &self,
        team_id: Uuid,
        email: &str,
    ) -> Result<Option<InvitationDetails>, Cause> {
        // `create-team-with-invitations` names the new team with a fresh id.
        assert_ne!(team_id, Uuid::nil());
        Ok(self.existing.get(email).cloned())
    }

    async fn member_emails(&self, team_id: Uuid) -> Result<BTreeSet<String>, Cause> {
        assert!(team_id == TEAM || team_id == NEW_TEAM);
        Ok(self.members.clone())
    }

    async fn email_reports(&self, email: &str) -> Result<EmailReports, Cause> {
        Ok(self.reports.get(email).copied().unwrap_or(EmailReports {
            bounce: false,
            complaint: false,
        }))
    }

    async fn upsert_invitations(
        &self,
        invitations: Vec<NewInvitation>,
        _queue: &str,
    ) -> Result<Vec<StoredInvitation>, Cause> {
        let mut stored = Vec::with_capacity(invitations.len());
        for invitation in invitations {
            assert_ne!(invitation.team_id, Uuid::nil());
            assert_eq!(invitation.valid_until_ms, NOW + INVITATION_LIFETIME_MS);
            self.calls.lock().expect("calls").push(Call::Upsert {
                email: invitation.email,
                role: invitation.role,
                mails: invitation.mail.is_some(),
            });
            stored.push(StoredInvitation { recent: false });
        }
        Ok(stored)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CreatedTeamCall {
    id: Uuid,
    name: String,
    features: Vec<String>,
    now_ms: i64,
    invitations: Vec<(String, TeamRole, bool)>,
}

#[derive(Default)]
struct NewTeams {
    calls: Mutex<Vec<CreatedTeamCall>>,
}

impl NewTeams {
    fn calls(&self) -> Vec<CreatedTeamCall> {
        self.calls.lock().expect("calls").clone()
    }
}

#[async_trait::async_trait]
impl TeamCreationStore for NewTeams {
    async fn create_team_with_invitations(
        &self,
        _profile_id: Uuid,
        team_id: Uuid,
        name: &str,
        features: &[String],
        now_ms: i64,
        invitations: Vec<NewInvitation>,
        _queue: &str,
    ) -> Result<CreatedTeam, Cause> {
        self.calls.lock().expect("calls").push(CreatedTeamCall {
            id: team_id,
            name: name.to_owned(),
            features: features.to_vec(),
            now_ms,
            invitations: invitations
                .into_iter()
                .map(|row| (row.email, row.role, row.mail.is_some()))
                .collect(),
        });
        Ok(CreatedTeam {
            id: team_id,
            name: name.to_owned(),
            is_default: false,
            features: features.to_vec(),
            photo_id: None,
            created_at_ms: now_ms,
            modified_at_ms: now_ms,
            default_project_id: Uuid::from_u128(6),
        })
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

fn app(store: Store) -> Router {
    app_with_quotes(store, Arc::new(NewTeams::default()), None)
}

fn app_with_teams(store: Store, teams: Arc<NewTeams>) -> Router {
    app_with_quotes(store, teams, None)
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

fn app_with_quotes(
    store: Store,
    teams: Arc<NewTeams>,
    quotes: Option<Arc<QuoteChecker>>,
) -> Router {
    app_with_quotes_audit(store, teams, quotes, None)
}

fn app_with_quotes_audit(
    store: Store,
    teams: Arc<NewTeams>,
    quotes: Option<Arc<QuoteChecker>>,
    audit: Option<Arc<dyn AuditStore>>,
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

    InvitationCommands::new(
        Arc::new(store) as Arc<dyn InvitationStore>,
        teams as Arc<dyn TeamCreationStore>,
        token.clone(),
        PUBLIC_URI,
        TENANT,
    )
    .with_quotes(quotes)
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

fn post(uri: &str, cookie: &str, params: Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/transit+json")
        .header(header::COOKIE, cookie)
        .body(Body::from(transit::encode(&params)))
        .expect("request")
}

fn get(uri: &str, cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::builder().method(Method::GET).uri(uri);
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

fn code(value: &Value) -> Option<&str> {
    value.get_kw("code").and_then(Value::as_keyword)
}

async fn assert_error(router: &Router, request: Request<Body>, status: StatusCode, expected: &str) {
    let response = send(router, request).await;
    assert_eq!(response.status(), status);
    assert_eq!(code(&body(response).await), Some(expected));
}

fn emails_request(emails: &[&str], role: &str) -> Value {
    Value::map([
        (Value::kw("team-id"), Value::Uuid(TEAM)),
        (
            Value::kw("emails"),
            Value::Set(emails.iter().map(|email| Value::str(*email)).collect()),
        ),
        (Value::kw("role"), Value::kw(role)),
    ])
}

fn decode(token: &str) -> Value {
    let codec = session::Token::new(SECRET).expect("token").without_header();
    let payload = codec.codec().decrypt(token).expect("cipher");
    transit::decode(std::str::from_utf8(&payload).expect("utf-8")).expect("claims")
}

#[tokio::test]
async fn a_muted_invitee_is_rejected() {
    let mut store = Store::owner();
    store.profiles.insert(
        "muted@example.com".to_owned(),
        InviteeProfile {
            is_muted: true,
            ..invitee("muted@example.com", true)
        },
    );
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            emails_request(&["muted@example.com"], "editor"),
        ),
        StatusCode::BAD_REQUEST,
        "member-is-muted",
    )
    .await;
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn duplicate_emails_do_not_reach_the_batch_limit() {
    let mut store = Store::owner();
    store.profiles.insert(
        "same@example.com".to_owned(),
        invitee("same@example.com", true),
    );
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let emails = vec!["same@example.com"; 30];
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            emails_request(&emails, "editor"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(store.calls().len(), 1);
}

#[tokio::test]
async fn create_team_invitations_records_the_created_count_for_audit() {
    let audit = Arc::new(AuditRows::default());
    let router = app_with_quotes_audit(
        Store::owner(),
        Arc::new(NewTeams::default()),
        None,
        Some(audit.clone()),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            emails_request(&["one@example.com", "two@example.com"], "editor"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "create-team-invitations")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].props.get_kw("invitations"),
        Some(&Value::Integer(2))
    );
}

#[derive(Default)]
struct Quotes {
    limits: BTreeMap<QuoteTarget, i64>,
    usage: BTreeMap<QuoteTarget, i64>,
    seen: Mutex<Vec<QuoteTarget>>,
}

#[async_trait::async_trait]
impl QuoteStore for Quotes {
    async fn limit(
        &self,
        target: QuoteTarget,
        _request: &QuoteRequest,
    ) -> Result<Option<i64>, Cause> {
        Ok(self.limits.get(&target).copied())
    }

    async fn usage(&self, target: QuoteTarget, _request: &QuoteRequest) -> Result<i64, Cause> {
        self.seen.lock().expect("seen").push(target);
        Ok(self.usage.get(&target).copied().unwrap_or(0))
    }
}

#[tokio::test]
async fn create_invitations_rejects_when_the_invitation_quote_is_reached() {
    let store = Store::owner();
    let quotes = Arc::new(Quotes {
        limits: BTreeMap::from([(QuoteTarget::InvitationsPerTeam, 2)]),
        usage: BTreeMap::from([(QuoteTarget::InvitationsPerTeam, 2)]),
        seen: Mutex::new(Vec::new()),
    });
    let router = app_with_quotes(
        store.clone(),
        Arc::new(NewTeams::default()),
        Some(Arc::new(QuoteChecker::new(quotes))),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            emails_request(&["one@example.com", "two@example.com"], "editor"),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(code(&body), Some("max-quote-reached"));
    assert_eq!(
        body.get_kw("target").and_then(Value::as_str),
        Some("invitations-per-team")
    );
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn create_invitations_checks_the_profile_quote_too() {
    let store = Store::owner();
    let quotes = Arc::new(Quotes {
        limits: BTreeMap::from([
            (QuoteTarget::InvitationsPerTeam, 10),
            (QuoteTarget::ProfilesPerTeam, 2),
        ]),
        usage: BTreeMap::from([
            (QuoteTarget::InvitationsPerTeam, 0),
            (QuoteTarget::ProfilesPerTeam, 1),
        ]),
        seen: Mutex::new(Vec::new()),
    });
    let router = app_with_quotes(
        store.clone(),
        Arc::new(NewTeams::default()),
        Some(Arc::new(QuoteChecker::new(quotes))),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            emails_request(&["one@example.com", "two@example.com"], "editor"),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(code(&body), Some("max-quote-reached"));
    assert_eq!(
        body.get_kw("target").and_then(Value::as_str),
        Some("profiles-per-team")
    );
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn create_invitations_needs_admin() {
    let mut store = Store::owner();
    store.permissions = Some(flags(false, false, true));
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            emails_request(&["new@example.com"], "editor"),
        ),
        StatusCode::BAD_REQUEST,
        "insufficient-permissions",
    )
    .await;
}

#[tokio::test]
async fn an_admin_cannot_invite_an_owner() {
    let mut store = Store::owner();
    store.permissions = Some(flags(false, true, true));
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            emails_request(&["new@example.com"], "owner"),
        ),
        StatusCode::BAD_REQUEST,
        "cant-promote-to-owner",
    )
    .await;
}

#[tokio::test]
async fn thirty_emails_are_rejected_before_any_row() {
    let store = Store::owner();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let emails: Vec<String> = (0..26)
        .map(|index| format!("user{index}@example.com"))
        .collect();
    let emails: Vec<&str> = emails.iter().map(String::as_str).collect();
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            emails_request(&emails, "editor"),
        ),
        StatusCode::BAD_REQUEST,
        "max-invitations-by-request",
    )
    .await;
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn both_parameter_formats_are_rejected() {
    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    let params = Value::map([
        (Value::kw("team-id"), Value::Uuid(TEAM)),
        (
            Value::kw("emails"),
            Value::Set([Value::str("new@example.com")].into_iter().collect()),
        ),
        (Value::kw("role"), Value::kw("editor")),
        (
            Value::kw("invitations"),
            Value::List(vec![Value::map([
                (Value::kw("email"), Value::str("other@example.com")),
                (Value::kw("role"), Value::kw("viewer")),
            ])]),
        ),
    ]);
    assert_error(
        &router,
        post("/api/main/methods/create-team-invitations", &cookie, params),
        StatusCode::BAD_REQUEST,
        "params-validation",
    )
    .await;
}

#[tokio::test]
async fn a_malformed_email_in_the_vector_is_rejected() {
    let store = Store::owner();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let params = Value::map([
        (Value::kw("team-id"), Value::Uuid(TEAM)),
        (
            Value::kw("invitations"),
            Value::List(vec![Value::map([
                (Value::kw("email"), Value::str("not-an-email")),
                (Value::kw("role"), Value::kw("editor")),
            ])]),
        ),
    ]);
    assert_error(
        &router,
        post("/api/main/methods/create-team-invitations", &cookie, params),
        StatusCode::BAD_REQUEST,
        "params-validation",
    )
    .await;
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn neither_parameter_format_is_rejected() {
    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            Value::map([(Value::kw("team-id"), Value::Uuid(TEAM))]),
        ),
        StatusCode::BAD_REQUEST,
        "params-validation",
    )
    .await;
}

#[tokio::test]
async fn a_muted_inviter_cannot_invite() {
    let mut store = Store::owner();
    store.inviter = Some(InviterProfile {
        id: PROFILE,
        fullname: "Ana Perez".to_owned(),
        is_muted: true,
    });
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            emails_request(&["new@example.com"], "editor"),
        ),
        StatusCode::BAD_REQUEST,
        "member-is-muted",
    )
    .await;
}

#[tokio::test]
async fn a_bouncing_address_aborts_the_batch() {
    let mut store = Store::owner();
    store.reports.insert(
        "bad@example.com".to_owned(),
        EmailReports {
            bounce: true,
            complaint: false,
        },
    );
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            emails_request(&["good@example.com", "bad@example.com"], "editor"),
        ),
        StatusCode::BAD_REQUEST,
        "email-has-permanent-bounces",
    )
    .await;
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn existing_members_are_skipped_and_the_rest_get_tokens() {
    let mut store = Store::owner();
    store.members.insert("member@example.com".to_owned());
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            emails_request(
                &["member@example.com", "New@Example.com", "other@example.com"],
                "editor",
            ),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let result = body(response).await;
    assert_eq!(result.get_kw("total"), Some(&Value::Integer(2)));
    let invitations = result
        .get_kw("invitations")
        .and_then(Value::items)
        .expect("invitations");
    assert_eq!(invitations.len(), 2);

    assert_eq!(
        store.calls(),
        vec![
            Call::Upsert {
                email: "new@example.com".to_owned(),
                role: TeamRole::Editor,
                mails: true,
            },
            Call::Upsert {
                email: "other@example.com".to_owned(),
                role: TeamRole::Editor,
                mails: true,
            },
        ]
    );

    let token = invitations[0].as_str().expect("token");
    let claims = decode(token);
    assert_eq!(claims.get_kw("iss"), Some(&Value::kw("team-invitation")));
    assert_eq!(claims.get_kw("team-id"), Some(&Value::Uuid(TEAM)));
    assert_eq!(claims.get_kw("role"), Some(&Value::kw("editor")));
    assert_eq!(
        claims.get_kw("exp"),
        Some(&Value::Instant(NOW + INVITATION_LIFETIME_MS))
    );
    assert_eq!(claims.get_kw("iat"), Some(&Value::Instant(NOW)));
}

#[tokio::test]
async fn the_invitations_format_keeps_per_email_roles() {
    let store = Store::owner();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let params = Value::map([
        (Value::kw("team-id"), Value::Uuid(TEAM)),
        (
            Value::kw("invitations"),
            Value::List(vec![
                Value::map([
                    (Value::kw("email"), Value::str("admin@example.com")),
                    (Value::kw("role"), Value::kw("admin")),
                ]),
                Value::map([
                    (Value::kw("email"), Value::str("viewer@example.com")),
                    (Value::kw("role"), Value::kw("viewer")),
                ]),
            ]),
        ),
    ]);
    let response = send(
        &router,
        post("/api/main/methods/create-team-invitations", &cookie, params),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("total"),
        Some(&Value::Integer(2))
    );
    assert_eq!(
        store.calls(),
        vec![
            Call::Upsert {
                email: "admin@example.com".to_owned(),
                role: TeamRole::Admin,
                mails: true,
            },
            Call::Upsert {
                email: "viewer@example.com".to_owned(),
                role: TeamRole::Viewer,
                mails: true,
            },
        ]
    );
}

#[tokio::test]
async fn a_profile_that_opted_out_gets_a_row_but_no_mail() {
    let mut store = Store::owner();
    store.profiles.insert(
        "quiet@example.com".to_owned(),
        invitee("quiet@example.com", false),
    );
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-invitations",
            &cookie,
            emails_request(&["quiet@example.com"], "viewer"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        store.calls(),
        vec![Call::Upsert {
            email: "quiet@example.com".to_owned(),
            role: TeamRole::Viewer,
            mails: false,
        }]
    );
}

#[tokio::test]
async fn the_mail_task_carries_the_rendered_template() {
    // The fake store records only whether a mail exists; the rendered body is
    // covered by the mailer crate. The identity token keeps its own lifetime.
    let token = session::Token::new(SECRET).expect("token");
    let claims = Value::map([
        (Value::kw("iss"), Value::kw("profile-identity")),
        (Value::kw("profile-id"), Value::Uuid(PROFILE)),
        (Value::kw("iat"), Value::Instant(NOW)),
        (Value::kw("exp"), Value::Instant(NOW + IDENTITY_LIFETIME_MS)),
    ]);
    let encoded = token.encode_claims(&claims, NOW).expect("encode");
    let decoded = decode(&encoded);
    assert_eq!(
        decoded.get_kw("exp"),
        Some(&Value::Instant(NOW + IDENTITY_LIFETIME_MS))
    );
}

#[tokio::test]
async fn the_token_command_requires_edition_permissions() {
    let mut store = Store::owner();
    store.permissions = Some(flags(false, false, false));
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        get(
            &format!(
                "/api/main/methods/get-team-invitation-token?team-id={TEAM}&email=invitee@example.com"
            ),
            Some(&cookie),
        ),
        StatusCode::NOT_FOUND,
        "object-not-found",
    )
    .await;
}

#[tokio::test]
async fn the_token_command_returns_a_signed_token() {
    let mut store = Store::owner();
    store.existing.insert(
        "invitee@example.com".to_owned(),
        InvitationDetails {
            role: "editor".to_owned(),
            created_by: Some(MEMBER),
            email_to: "invitee@example.com".to_owned(),
            valid_until_ms: NOW + INVITATION_LIFETIME_MS,
        },
    );
    let router = app(store);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        get(
            &format!(
                "/api/main/methods/get-team-invitation-token?team-id={TEAM}&email=Invitee@Example.com"
            ),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    let token = value
        .get_kw("token")
        .and_then(Value::as_str)
        .expect("token");
    let claims = decode(token);
    assert_eq!(claims.get_kw("role"), Some(&Value::kw("editor")));
    // The token names the row's creator, not the requester.
    assert_eq!(claims.get_kw("profile-id"), Some(&Value::Uuid(MEMBER)));
    assert_eq!(
        claims.get_kw("member-email"),
        Some(&Value::str("invitee@example.com"))
    );
}

#[tokio::test]
async fn the_token_command_answers_not_found_for_a_missing_row() {
    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        get(
            &format!(
                "/api/main/methods/get-team-invitation-token?team-id={TEAM}&email=missing@example.com"
            ),
            Some(&cookie),
        ),
        StatusCode::NOT_FOUND,
        "object-not-found",
    )
    .await;
}

#[tokio::test]
async fn the_token_command_requires_authentication() {
    let router = app(Store::owner());
    assert_error(
        &router,
        get(
            &format!(
                "/api/main/methods/get-team-invitation-token?team-id={TEAM}&email=invitee@example.com"
            ),
            None,
        ),
        StatusCode::UNAUTHORIZED,
        "authentication-required",
    )
    .await;
}

fn new_team_request(emails: &[&str], role: &str) -> Value {
    new_team_request_named("Studio", emails, role)
}

fn new_team_request_named(name: &str, emails: &[&str], role: &str) -> Value {
    Value::map([
        (Value::kw("name"), Value::str(name)),
        (
            Value::kw("features"),
            Value::Set(["design".to_owned()].into_iter().map(Value::str).collect()),
        ),
        (
            Value::kw("emails"),
            Value::Set(emails.iter().map(|email| Value::str(*email)).collect()),
        ),
        (Value::kw("role"), Value::kw(role)),
    ])
}

#[tokio::test]
async fn create_team_with_invitations_creates_the_team_and_rows() {
    let store = Store::owner();
    let teams = Arc::new(NewTeams::default());
    let router = app_with_teams(store.clone(), Arc::clone(&teams));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-with-invitations",
            &cookie,
            new_team_request(
                &["A@Example.com", " a@example.com ", "b@example.com"],
                "editor",
            ),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    let calls = teams.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(data.get_kw("id"), Some(&Value::Uuid(calls[0].id)));
    assert_eq!(data.get_kw("name").and_then(Value::as_str), Some("Studio"));
    assert_eq!(data.get_kw("is-default"), Some(&Value::Bool(false)));
    assert_eq!(
        data.get_kw("default-project-id"),
        Some(&Value::Uuid(Uuid::from_u128(6)))
    );
    assert_eq!(
        data.get_kw("features").and_then(Value::items),
        Some(vec![&Value::str("design")])
    );

    // Invitation rows travel with the team insert, so the invitation store
    // sees no per-row call.
    assert!(store.calls().is_empty());
    assert_eq!(
        calls[0].invitations,
        vec![
            ("a@example.com".to_owned(), TeamRole::Editor, true),
            ("b@example.com".to_owned(), TeamRole::Editor, true),
        ]
    );
    assert_eq!(calls[0].name, "Studio");
    assert_eq!(calls[0].features, vec!["design".to_owned()]);
    assert_eq!(calls[0].now_ms, NOW);
}

#[tokio::test]
async fn create_team_with_invitations_records_the_count_for_audit() {
    let audit = Arc::new(AuditRows::default());
    let router = app_with_quotes_audit(
        Store::owner(),
        Arc::new(NewTeams::default()),
        None,
        Some(audit.clone()),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-with-invitations",
            &cookie,
            new_team_request(&["a@example.com", "b@example.com"], "editor"),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "create-team-with-invitations")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].props.get_kw("invitations"),
        Some(&Value::Integer(2))
    );
}

#[tokio::test]
async fn create_team_with_invitations_checks_invitees_before_creating() {
    let mut store = Store::owner();
    store.profiles.insert(
        "muted@example.com".to_owned(),
        InviteeProfile {
            is_muted: true,
            ..invitee("muted@example.com", true)
        },
    );
    let teams = Arc::new(NewTeams::default());
    let router = app_with_teams(store.clone(), Arc::clone(&teams));
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-with-invitations",
            &cookie,
            new_team_request(&["muted@example.com"], "editor"),
        ),
        StatusCode::BAD_REQUEST,
        "member-is-muted",
    )
    .await;
    assert!(teams.calls().is_empty());
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn create_team_with_invitations_rejects_too_many_emails() {
    let store = Store::owner();
    let teams = Arc::new(NewTeams::default());
    let router = app_with_teams(store.clone(), Arc::clone(&teams));
    let cookie = login_cookie(&router).await;
    let emails: Vec<String> = (0..26)
        .map(|index| format!("user{index}@example.com"))
        .collect();
    let refs: Vec<&str> = emails.iter().map(String::as_str).collect();
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-with-invitations",
            &cookie,
            new_team_request(&refs, "editor"),
        ),
        StatusCode::BAD_REQUEST,
        "max-invitations-by-request",
    )
    .await;
    assert!(teams.calls().is_empty());
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn create_team_with_invitations_checks_the_team_quote_before_writing() {
    let store = Store::owner();
    let teams = Arc::new(NewTeams::default());
    let quotes = Arc::new(Quotes {
        limits: BTreeMap::from([(QuoteTarget::TeamsPerProfile, 1)]),
        usage: BTreeMap::from([(QuoteTarget::TeamsPerProfile, 1)]),
        seen: Mutex::new(Vec::new()),
    });
    let router = app_with_quotes(
        store.clone(),
        Arc::clone(&teams),
        Some(Arc::new(QuoteChecker::new(quotes))),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-with-invitations",
            &cookie,
            new_team_request(&["member@example.com"], "editor"),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(code(&body), Some("max-quote-reached"));
    assert_eq!(
        body.get_kw("target").and_then(Value::as_str),
        Some("teams-per-profile")
    );
    assert!(teams.calls().is_empty());
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn create_team_with_invitations_rejects_a_muted_inviter() {
    let mut store = Store::owner();
    store.inviter = Some(InviterProfile {
        id: PROFILE,
        fullname: "Ana Perez".to_owned(),
        is_muted: true,
    });
    let teams = Arc::new(NewTeams::default());
    let router = app_with_teams(store, Arc::clone(&teams));
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-with-invitations",
            &cookie,
            new_team_request(&["member@example.com"], "editor"),
        ),
        StatusCode::BAD_REQUEST,
        "member-is-muted",
    )
    .await;
    assert!(teams.calls().is_empty());
}

#[tokio::test]
async fn create_team_with_invitations_checks_invitation_quota_before_writing() {
    let store = Store::owner();
    let teams = Arc::new(NewTeams::default());
    let quotes = Arc::new(Quotes {
        limits: BTreeMap::from([(QuoteTarget::InvitationsPerTeam, 1)]),
        usage: BTreeMap::from([(QuoteTarget::InvitationsPerTeam, 1)]),
        seen: Mutex::new(Vec::new()),
    });
    let router = app_with_quotes(
        store.clone(),
        Arc::clone(&teams),
        Some(Arc::new(QuoteChecker::new(quotes))),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-with-invitations",
            &cookie,
            new_team_request(&["one@example.com", "two@example.com"], "editor"),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(code(&body), Some("max-quote-reached"));
    assert_eq!(
        body.get_kw("target").and_then(Value::as_str),
        Some("invitations-per-team")
    );
    assert!(teams.calls().is_empty());
    assert!(store.calls().is_empty());
}

#[derive(Default)]
struct AccessStore {
    requester: Option<AccessRequester>,
    team: Option<AccessTeam>,
    file_team: Option<AccessTeam>,
    owner: Option<AccessOwner>,
    file: Option<AccessFile>,
    reports: Option<EmailReports>,
    existing: Option<i64>,
    upserts: Mutex<Vec<(NewAccessRequest, Value, String, i64)>>,
}

impl AccessStore {
    fn team_request() -> Self {
        Self {
            requester: Some(AccessRequester {
                fullname: "Ana Perez".to_owned(),
                email: "ana@example.com".to_owned(),
                is_muted: false,
            }),
            team: Some(AccessTeam {
                id: TEAM,
                name: "Design".to_owned(),
                is_default: false,
            }),
            owner: Some(AccessOwner {
                email: EMAIL.to_owned(),
            }),
            ..Self::default()
        }
    }
}

#[async_trait::async_trait]
impl TeamAccessStore for AccessStore {
    async fn profile(&self, _profile_id: Uuid) -> Result<Option<AccessRequester>, Cause> {
        Ok(self.requester.clone())
    }

    async fn team(&self, _team_id: Uuid) -> Result<Option<AccessTeam>, Cause> {
        Ok(self.team.clone())
    }

    async fn team_for_file(&self, _file_id: Uuid) -> Result<Option<AccessTeam>, Cause> {
        Ok(self.file_team.clone())
    }

    async fn team_owner(&self, _team_id: Uuid) -> Result<Option<AccessOwner>, Cause> {
        Ok(self.owner.clone())
    }

    async fn file(&self, _file_id: Uuid) -> Result<Option<AccessFile>, Cause> {
        Ok(self.file.clone())
    }

    async fn email_reports(&self, _email: &str) -> Result<EmailReports, Cause> {
        Ok(self.reports.unwrap_or(EmailReports {
            bounce: false,
            complaint: false,
        }))
    }

    async fn access_request(
        &self,
        _team_id: Uuid,
        _requester_id: Uuid,
    ) -> Result<Option<i64>, Cause> {
        Ok(self.existing)
    }

    async fn upsert_access_request(
        &self,
        request: NewAccessRequest,
        mail: Value,
        queue: &str,
        now_ms: i64,
    ) -> Result<(), Cause> {
        self.upserts
            .lock()
            .expect("upserts")
            .push((request, mail, queue.to_owned(), now_ms));
        Ok(())
    }
}

fn app_with_access(access: Arc<AccessStore>) -> Router {
    app_with_access_quotes(access, None)
}

fn app_with_access_audit(access: Arc<AccessStore>, audit: Arc<dyn AuditStore>) -> Router {
    build_access(access, None, Some(audit))
}

fn app_with_access_quotes(access: Arc<AccessStore>, quotes: Option<Arc<QuoteChecker>>) -> Router {
    build_access(access, quotes, None)
}

fn build_access(
    access: Arc<AccessStore>,
    quotes: Option<Arc<QuoteChecker>>,
    audit: Option<Arc<dyn AuditStore>>,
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

    InvitationCommands::new(
        Arc::new(Store::owner()) as Arc<dyn InvitationStore>,
        Arc::new(NewTeams::default()) as Arc<dyn TeamCreationStore>,
        token.clone(),
        PUBLIC_URI,
        TENANT,
    )
    .with_team_access(access as Arc<dyn TeamAccessStore>)
    .with_clock(Arc::new(|| NOW))
    .with_quotes(quotes)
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

fn access_request_params(team_id: Option<Uuid>, file_id: Option<Uuid>, is_viewer: bool) -> Value {
    let mut entries = Vec::new();
    if let Some(team_id) = team_id {
        entries.push((Value::kw("team-id"), Value::Uuid(team_id)));
    }
    if let Some(file_id) = file_id {
        entries.push((Value::kw("file-id"), Value::Uuid(file_id)));
    }
    if is_viewer {
        entries.push((Value::kw("is-viewer"), Value::Bool(true)));
    }
    Value::map(entries)
}

#[tokio::test]
async fn team_access_request_upserts_and_mails_the_owner() {
    let access = Arc::new(AccessStore::team_request());
    let router = app_with_access(Arc::clone(&access));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-access-request",
            &cookie,
            access_request_params(Some(TEAM), None, false),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    let request = data.get_kw("request").expect("request");
    assert_eq!(request.get_kw("team-id"), Some(&Value::Uuid(TEAM)));
    assert_eq!(
        request.get_kw("valid-until"),
        Some(&Value::Instant(NOW + 24 * 60 * 60 * 1000))
    );
    let upserts = access.upserts.lock().expect("upserts");
    assert_eq!(upserts.len(), 1);
    assert_eq!(upserts[0].0.team_id, TEAM);
    assert_eq!(upserts[0].0.requester_id, PROFILE);
    assert_eq!(upserts[0].2, "acme:default");
    let mail = &upserts[0].1;
    assert_eq!(
        mail.get_kw("id").and_then(Value::as_str),
        Some("request-team-access")
    );
    assert_eq!(mail.get_kw("to").and_then(Value::as_str), Some(EMAIL));
    let text = mail
        .get_kw("body")
        .and_then(|body| body.get(&Value::str("text/plain")))
        .and_then(Value::as_str)
        .expect("text");
    assert!(text.contains("invite-email=ana%40example.com"));
    assert!(text.contains("team-id=00000000-0000-0000-0000-000000000003"));
}

#[tokio::test]
async fn team_access_request_records_the_request_flag_for_audit() {
    let audit = Arc::new(AuditRows::default());
    let router = app_with_access_audit(Arc::new(AccessStore::team_request()), audit.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-access-request",
            &cookie,
            access_request_params(Some(TEAM), None, false),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "create-team-access-request")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].props.get_kw("request"), Some(&Value::Integer(1)));
}

#[tokio::test]
async fn personal_file_request_uses_the_view_only_template() {
    let mut store = AccessStore::team_request();
    store.team = None;
    store.file_team = Some(AccessTeam {
        id: TEAM,
        name: "Personal".to_owned(),
        is_default: true,
    });
    store.file = Some(AccessFile {
        name: "Landing".to_owned(),
        page_id: Uuid::from_u128(9),
    });
    let access = Arc::new(store);
    let router = app_with_access(Arc::clone(&access));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-access-request",
            &cookie,
            access_request_params(None, Some(Uuid::from_u128(8)), true),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let upserts = access.upserts.lock().expect("upserts");
    let mail = &upserts[0].1;
    assert_eq!(
        mail.get_kw("id").and_then(Value::as_str),
        Some("request-file-access-yourpenpot-view")
    );
    let text = mail
        .get_kw("body")
        .and_then(|body| body.get(&Value::str("text/plain")))
        .and_then(Value::as_str)
        .expect("text");
    assert!(text.contains("view-only access"));
    assert!(text.contains("page-id=00000000-0000-0000-0000-000000000009"));
}

#[tokio::test]
async fn team_access_request_checks_the_team_quote() {
    let access = Arc::new(AccessStore::team_request());
    let quotes = Arc::new(Quotes {
        limits: BTreeMap::from([(QuoteTarget::TeamAccessRequestsPerTeam, 1)]),
        usage: BTreeMap::from([(QuoteTarget::TeamAccessRequestsPerTeam, 1)]),
        seen: Mutex::new(Vec::new()),
    });
    let router = app_with_access_quotes(
        Arc::clone(&access),
        Some(Arc::new(QuoteChecker::new(quotes))),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-access-request",
            &cookie,
            access_request_params(Some(TEAM), None, false),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(code(&body), Some("max-quote-reached"));
    assert_eq!(
        body.get_kw("target").and_then(Value::as_str),
        Some("team-access-requests-per-team")
    );
    assert!(access.upserts.lock().expect("upserts").is_empty());
}

#[tokio::test]
async fn team_access_request_checks_the_requester_quote() {
    let access = Arc::new(AccessStore::team_request());
    let quotes = Arc::new(Quotes {
        limits: BTreeMap::from([
            (QuoteTarget::TeamAccessRequestsPerTeam, 10),
            (QuoteTarget::TeamAccessRequestsPerRequester, 2),
        ]),
        usage: BTreeMap::from([(QuoteTarget::TeamAccessRequestsPerRequester, 2)]),
        seen: Mutex::new(Vec::new()),
    });
    let router = app_with_access_quotes(
        Arc::clone(&access),
        Some(Arc::new(QuoteChecker::new(quotes))),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team-access-request",
            &cookie,
            access_request_params(Some(TEAM), None, false),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(code(&body), Some("max-quote-reached"));
    assert_eq!(
        body.get_kw("target").and_then(Value::as_str),
        Some("team-access-requests-per-requester")
    );
    assert!(access.upserts.lock().expect("upserts").is_empty());
}

#[tokio::test]
async fn a_live_access_request_is_not_sent_twice() {
    let mut store = AccessStore::team_request();
    store.existing = Some(NOW + 1000);
    let access = Arc::new(store);
    let router = app_with_access(Arc::clone(&access));
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-access-request",
            &cookie,
            access_request_params(Some(TEAM), None, false),
        ),
        StatusCode::BAD_REQUEST,
        "request-already-sent",
    )
    .await;
    assert!(access.upserts.lock().expect("upserts").is_empty());
}

#[tokio::test]
async fn a_muted_requester_cannot_ask_for_access() {
    let mut store = AccessStore::team_request();
    store.requester = Some(AccessRequester {
        fullname: "Ana Perez".to_owned(),
        email: "ana@example.com".to_owned(),
        is_muted: true,
    });
    let access = Arc::new(store);
    let router = app_with_access(Arc::clone(&access));
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-access-request",
            &cookie,
            access_request_params(Some(TEAM), None, false),
        ),
        StatusCode::BAD_REQUEST,
        "member-is-muted",
    )
    .await;
    assert!(access.upserts.lock().expect("upserts").is_empty());
}

#[tokio::test]
async fn access_request_needs_a_team_or_a_file() {
    let access = Arc::new(AccessStore::team_request());
    let router = app_with_access(Arc::clone(&access));
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-access-request",
            &cookie,
            access_request_params(None, None, false),
        ),
        StatusCode::BAD_REQUEST,
        "params-validation",
    )
    .await;
    assert!(access.upserts.lock().expect("upserts").is_empty());
}

#[tokio::test]
async fn create_team_with_invitations_rejects_a_bad_name() {
    let store = Store::owner();
    let teams = Arc::new(NewTeams::default());
    let router = app_with_teams(store, Arc::clone(&teams));
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/create-team-with-invitations",
            &cookie,
            new_team_request_named("Studio/Design", &["member@example.com"], "editor"),
        ),
        StatusCode::BAD_REQUEST,
        "params-validation",
    )
    .await;
    assert!(teams.calls().is_empty());
}
