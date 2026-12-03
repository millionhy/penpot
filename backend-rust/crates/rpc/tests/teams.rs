//! Team reads and mutations through the real router (M28).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::audit::{AuditRow, AuditStore};
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::commands::profile::ProfileMediaStore;
use rpc::commands::projects::RoleFlags;
use rpc::commands::teams::{
    CreatedTeam, MemberTeam, OwnedTeam, TeamCommands, TeamDetail, TeamInfo, TeamInvitationRow,
    TeamRole, TeamStats, TeamStore, TeamUserRow,
};
use rpc::errors::Cause;
use rpc::notify::{NoopNotifier, Notifier};
use rpc::quotes::{QuoteChecker, QuoteRequest, QuoteStore, QuoteTarget};
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::{Map, Value};
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "team-test-secret";
const EMAIL: &str = "user@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const TENANT: &str = "acme";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const TEAM: Uuid = Uuid::from_u128(3);
const MEMBER: Uuid = Uuid::from_u128(4);
const FILE: Uuid = Uuid::from_u128(5);
const NEW_TEAM: Uuid = Uuid::from_u128(6);
const INVITATION: Uuid = Uuid::from_u128(7);
const NEW_PROJECT: Uuid = Uuid::from_u128(7);
const PHOTO: Uuid = Uuid::from_u128(8);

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

#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Create {
        profile_id: Uuid,
        name: String,
        features: Vec<String>,
        is_default: bool,
        now_ms: i64,
    },
    Rename {
        team_id: Uuid,
        name: String,
    },
    SetPhoto {
        team_id: Uuid,
        photo_id: Uuid,
    },
    Delete {
        team_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: String,
    },
    SetRole {
        team_id: Uuid,
        member_id: Uuid,
        role: TeamRole,
        clear_owner_for: Option<Uuid>,
    },
    RemoveMember {
        team_id: Uuid,
        member_id: Uuid,
    },
    Leave {
        team_id: Uuid,
        profile_id: Uuid,
        reassign_to: Option<Uuid>,
    },
    SetInvitationRole {
        team_id: Uuid,
        email: String,
        role: TeamRole,
    },
    DeleteInvitation {
        team_id: Uuid,
        email: String,
    },
}

#[derive(Clone)]
struct Store {
    flags: Option<RoleFlags>,
    info: Option<TeamInfo>,
    file_team: Option<Uuid>,
    users: Vec<TeamUserRow>,
    invitations: Vec<TeamInvitationRow>,
    member_flags: Option<RoleFlags>,
    member_count: i64,
    teams: Vec<TeamDetail>,
    stats: TeamStats,
    member_teams: Vec<MemberTeam>,
    owned_teams: Vec<OwnedTeam>,
    subscription: Option<rpc::logical_deletion::TeamSubscription>,
    photo: Arc<Mutex<Option<Uuid>>>,
    calls: Arc<Mutex<Vec<Call>>>,
}

impl Store {
    fn owner() -> Self {
        Self {
            flags: Some(RoleFlags {
                is_owner: true,
                is_admin: true,
                can_edit: true,
            }),
            info: Some(TeamInfo {
                id: TEAM,
                is_default: false,
                features: vec!["variants/v1".to_owned()],
            }),
            file_team: Some(TEAM),
            users: Vec::new(),
            invitations: Vec::new(),
            member_flags: Some(RoleFlags {
                is_owner: false,
                is_admin: false,
                can_edit: true,
            }),
            member_count: 2,
            teams: Vec::new(),
            stats: TeamStats {
                projects: 3,
                files: 7,
            },
            member_teams: Vec::new(),
            owned_teams: Vec::new(),
            subscription: None,
            photo: Arc::new(Mutex::new(None)),
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().expect("calls").clone()
    }
}

#[async_trait::async_trait]
impl TeamStore for Store {
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        Ok((profile_id == PROFILE && team_id == TEAM)
            .then_some(self.flags)
            .flatten())
    }

    async fn team_info(&self, team_id: Uuid) -> Result<Option<TeamInfo>, Cause> {
        Ok((team_id == TEAM).then_some(self.info.clone()).flatten())
    }

    async fn team_detail(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<TeamDetail>, Cause> {
        let Some(flags) = self
            .flags
            .filter(|_| profile_id == PROFILE && team_id == TEAM)
        else {
            return Ok(None);
        };
        Ok(Some(TeamDetail {
            id: TEAM,
            name: "Acme".to_owned(),
            is_default: true,
            features: vec!["variants/v1".to_owned()],
            photo_id: *self.photo.lock().expect("photo"),
            created_at_ms: NOW,
            modified_at_ms: NOW,
            flags,
        }))
    }

    async fn team_for_file(&self, file_id: Uuid) -> Result<Option<Uuid>, Cause> {
        Ok((file_id == FILE).then_some(self.file_team).flatten())
    }

    async fn team_subscription(
        &self,
        team_id: Uuid,
    ) -> Result<Option<rpc::logical_deletion::TeamSubscription>, Cause> {
        Ok((team_id == TEAM)
            .then(|| self.subscription.clone())
            .flatten())
    }

    async fn teams_for_profile(&self, profile_id: Uuid) -> Result<Vec<TeamDetail>, Cause> {
        Ok(if profile_id == PROFILE {
            self.teams.clone()
        } else {
            Vec::new()
        })
    }

    async fn team_stats(&self, team_id: Uuid) -> Result<TeamStats, Cause> {
        assert_eq!(team_id, TEAM);
        Ok(self.stats)
    }

    async fn member_teams(&self, profile_id: Uuid) -> Result<Vec<MemberTeam>, Cause> {
        Ok(if profile_id == PROFILE {
            self.member_teams.clone()
        } else {
            Vec::new()
        })
    }

    async fn owned_teams(&self, profile_id: Uuid) -> Result<Vec<OwnedTeam>, Cause> {
        Ok(if profile_id == PROFILE {
            self.owned_teams.clone()
        } else {
            Vec::new()
        })
    }

    async fn team_users(&self, team_id: Uuid) -> Result<Vec<TeamUserRow>, Cause> {
        assert_eq!(team_id, TEAM);
        Ok(self.users.clone())
    }

    async fn team_invitations(
        &self,
        team_id: Uuid,
        now_ms: i64,
    ) -> Result<Vec<TeamInvitationRow>, Cause> {
        assert_eq!(team_id, TEAM);
        assert_eq!(now_ms, NOW);
        Ok(self.invitations.clone())
    }

    async fn create_team(
        &self,
        profile_id: Uuid,
        name: &str,
        features: &[String],
        is_default: bool,
        now_ms: i64,
    ) -> Result<CreatedTeam, Cause> {
        self.calls.lock().expect("calls").push(Call::Create {
            profile_id,
            name: name.to_owned(),
            features: features.to_vec(),
            is_default,
            now_ms,
        });
        Ok(CreatedTeam {
            id: NEW_TEAM,
            name: name.to_owned(),
            is_default,
            features: features.to_vec(),
            photo_id: None,
            created_at_ms: now_ms,
            modified_at_ms: now_ms,
            default_project_id: NEW_PROJECT,
        })
    }

    async fn rename_team(&self, team_id: Uuid, name: &str) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::Rename {
            team_id,
            name: name.to_owned(),
        });
        Ok(())
    }

    async fn set_team_photo(&self, team_id: Uuid, photo_id: Uuid) -> Result<(), Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::SetPhoto { team_id, photo_id });
        *self.photo.lock().expect("photo") = Some(photo_id);
        Ok(())
    }

    async fn delete_team(
        &self,
        team_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::Delete {
            team_id,
            deleted_at_ms,
            now_ms,
            queue: queue.to_owned(),
        });
        Ok(())
    }

    async fn team_member(
        &self,
        team_id: Uuid,
        member_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        Ok((team_id == TEAM && member_id == MEMBER)
            .then_some(self.member_flags)
            .flatten())
    }

    async fn team_member_count(&self, team_id: Uuid) -> Result<i64, Cause> {
        assert_eq!(team_id, TEAM);
        Ok(self.member_count)
    }

    async fn set_team_member_role(
        &self,
        team_id: Uuid,
        member_id: Uuid,
        role: TeamRole,
        clear_owner_for: Option<Uuid>,
    ) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::SetRole {
            team_id,
            member_id,
            role,
            clear_owner_for,
        });
        Ok(())
    }

    async fn remove_team_member(&self, team_id: Uuid, member_id: Uuid) -> Result<(), Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::RemoveMember { team_id, member_id });
        Ok(())
    }

    async fn leave_team(
        &self,
        team_id: Uuid,
        profile_id: Uuid,
        reassign_to: Option<Uuid>,
    ) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::Leave {
            team_id,
            profile_id,
            reassign_to,
        });
        Ok(())
    }

    async fn update_invitation_role(
        &self,
        team_id: Uuid,
        email: &str,
        role: TeamRole,
    ) -> Result<(), Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::SetInvitationRole {
                team_id,
                email: email.to_owned(),
                role,
            });
        Ok(())
    }

    async fn delete_invitation(&self, team_id: Uuid, email: &str) -> Result<Option<Uuid>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::DeleteInvitation {
                team_id,
                email: email.to_owned(),
            });
        Ok(Some(INVITATION))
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
        default_project_id: Some(NEW_PROJECT),
        default_team_id: Some(TEAM),
        created_at_ms: NOW,
        modified_at_ms: NOW,
        props: Value::map([]),
    }
}

/// Captures the notifications a command publishes.
#[derive(Default)]
struct Published {
    messages: Mutex<Vec<(Uuid, Map)>>,
}

impl Published {
    fn messages(&self) -> Vec<(Uuid, Map)> {
        self.messages.lock().expect("messages").clone()
    }
}

#[async_trait::async_trait]
impl Notifier for Published {
    async fn publish(&self, topic: Uuid, message: Map) {
        self.messages
            .lock()
            .expect("messages")
            .push((topic, message));
    }
}

fn app(store: Store) -> Router {
    app_with(store, Arc::new(NoopNotifier), None, None, false, None)
}

fn app_with_notifier(store: Store, notifier: Arc<dyn Notifier>) -> Router {
    app_with(store, notifier, None, None, false, None)
}

fn app_with_media(store: Store, media: Arc<dyn ProfileMediaStore>) -> Router {
    app_with(
        store,
        Arc::new(NoopNotifier),
        Some(media),
        None,
        false,
        None,
    )
}

fn app_with_quotes(store: Store, quotes: Arc<QuoteChecker>) -> Router {
    app_with(
        store,
        Arc::new(NoopNotifier),
        None,
        Some(quotes),
        false,
        None,
    )
}

fn app_with_subscriptions(store: Store) -> Router {
    app_with(store, Arc::new(NoopNotifier), None, None, true, None)
}

fn app_with_audit(store: Store, audit: Arc<dyn AuditStore>) -> Router {
    app_with(
        store,
        Arc::new(NoopNotifier),
        None,
        None,
        false,
        Some(audit),
    )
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

fn app_with(
    store: Store,
    notifier: Arc<dyn Notifier>,
    media: Option<Arc<dyn ProfileMediaStore>>,
    quotes: Option<Arc<QuoteChecker>>,
    subscriptions: bool,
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
    let store: Arc<dyn TeamStore> = Arc::new(store);
    let mut teams = TeamCommands::new(store, TENANT, Duration::from_millis((7 * DAY_MS) as u64))
        .with_clock(Arc::new(|| NOW))
        .with_notifier(notifier)
        .with_subscriptions(subscriptions)
        .with_quotes(quotes);
    if let Some(media) = media {
        teams = teams.with_media(media, rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE);
    }
    teams.register(&mut registry);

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

#[tokio::test]
async fn get_team_info_is_public_and_returns_the_minimal_row() {
    let router = app(Store::owner());
    let response = send(
        &router,
        get(&format!("/api/main/methods/get-team-info?id={TEAM}"), None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let info = body(response).await;
    assert_eq!(info.get_kw("id").and_then(Value::as_uuid), Some(TEAM));
    assert_eq!(info.get_kw("is-default"), Some(&Value::Bool(false)));
    let features = info
        .get_kw("features")
        .and_then(Value::items)
        .expect("features");
    assert_eq!(
        features.first().and_then(|value| value.as_str()),
        Some("variants/v1")
    );
}

#[tokio::test]
async fn get_team_info_needs_an_id_or_a_file_id() {
    let router = app(Store::owner());
    assert_error(
        &router,
        get("/api/main/methods/get-team-info", None),
        StatusCode::BAD_REQUEST,
        "params-validation",
    )
    .await;
}

#[tokio::test]
async fn get_team_info_with_only_a_file_id_answers_nil() {
    // `get-team-info` reads `:id` only, so the file-id branch is empty.
    let router = app(Store::owner());
    let response = send(
        &router,
        get(
            &format!("/api/main/methods/get-team-info?file-id={FILE}"),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn get_team_users_requires_membership() {
    let mut store = Store::owner();
    store.flags = None;
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        get(
            &format!("/api/main/methods/get-team-users?team-id={TEAM}"),
            Some(&cookie),
        ),
        StatusCode::NOT_FOUND,
        "object-not-found",
    )
    .await;
}

#[tokio::test]
async fn get_team_users_resolves_a_file_id_and_returns_rows() {
    let mut store = Store::owner();
    store.users = vec![TeamUserRow {
        id: MEMBER,
        fullname: "Other User".to_owned(),
        photo_id: None,
        email: "other@example.com".to_owned(),
    }];
    let router = app(store);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        get(
            &format!("/api/main/methods/get-team-users?file-id={FILE}"),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let users = body(response).await;
    let rows = users.items().expect("user list");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get_kw("id").and_then(Value::as_uuid), Some(MEMBER));
    assert_eq!(
        rows[0].get_kw("fullname").and_then(Value::as_str),
        Some("Other User")
    );
    assert_eq!(rows[0].get_kw("photo-id"), Some(&Value::Nil));
}

#[tokio::test]
async fn get_team_users_without_ids_is_params_validation() {
    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        get("/api/main/methods/get-team-users", Some(&cookie)),
        StatusCode::BAD_REQUEST,
        "params-validation",
    )
    .await;
}

#[tokio::test]
async fn get_team_invitations_returns_keywords_and_expiry() {
    let mut store = Store::owner();
    store.invitations = vec![
        TeamInvitationRow {
            email: "pending@example.com".to_owned(),
            role: "editor".to_owned(),
            expired: false,
        },
        TeamInvitationRow {
            email: "old@example.com".to_owned(),
            role: "viewer".to_owned(),
            expired: true,
        },
    ];
    let router = app(store);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        get(
            &format!("/api/main/methods/get-team-invitations?team-id={TEAM}"),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let invitations = body(response).await;
    let rows = invitations.items().expect("invitation list");
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].get_kw("role").and_then(Value::as_keyword),
        Some("editor")
    );
    assert_eq!(rows[0].get_kw("expired"), Some(&Value::Bool(false)));
    assert_eq!(rows[1].get_kw("expired"), Some(&Value::Bool(true)));
}

#[tokio::test]
async fn create_team_trims_the_name_and_answers_the_new_team() {
    let store = Store::owner();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let mut features = transit::Set::new();
    features.insert(Value::str("variants/v1"));
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team",
            Some(&cookie),
            Value::map([
                (Value::kw("name"), Value::str("  Studio  ")),
                (Value::kw("features"), Value::Set(features)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let team = body(response).await;
    assert_eq!(team.get_kw("id").and_then(Value::as_uuid), Some(NEW_TEAM));
    assert_eq!(
        team.get_kw("default-project-id").and_then(Value::as_uuid),
        Some(NEW_PROJECT)
    );
    assert_eq!(team.get_kw("created-at").and_then(Value::as_i64), Some(NOW));
    assert_eq!(
        store.calls(),
        vec![Call::Create {
            profile_id: PROFILE,
            name: "Studio".to_owned(),
            features: vec!["variants/v1".to_owned()],
            is_default: false,
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn create_team_records_the_team_id_for_audit() {
    let audit = Arc::new(AuditRows::default());
    let router = app_with_audit(Store::owner(), audit.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team",
            Some(&cookie),
            Value::map([(Value::kw("name"), Value::str("Studio"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "create-team")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].props.get_kw("id"), Some(&Value::Uuid(NEW_TEAM)));
    assert_eq!(rows[0].props.get_kw("name"), Some(&Value::str("Studio")));
}

#[derive(Default)]
struct QuotaRows {
    limits: BTreeMap<QuoteTarget, i64>,
    usage: BTreeMap<QuoteTarget, i64>,
    seen: Mutex<Vec<QuoteTarget>>,
}

#[async_trait::async_trait]
impl QuoteStore for QuotaRows {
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
async fn create_team_rejects_when_the_team_quote_is_reached() {
    let store = Store::owner();
    let quotes = Arc::new(QuotaRows {
        limits: BTreeMap::from([(QuoteTarget::TeamsPerProfile, 1)]),
        usage: BTreeMap::from([(QuoteTarget::TeamsPerProfile, 1)]),
        seen: Mutex::new(Vec::new()),
    });
    let router = app_with_quotes(store.clone(), Arc::new(QuoteChecker::new(quotes)));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team",
            Some(&cookie),
            Value::map([(Value::kw("name"), Value::str("Studio"))]),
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
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn create_team_passes_when_the_team_quote_has_room() {
    let store = Store::owner();
    let quotes = Arc::new(QuotaRows {
        limits: BTreeMap::from([(QuoteTarget::TeamsPerProfile, 2)]),
        usage: BTreeMap::from([(QuoteTarget::TeamsPerProfile, 1)]),
        seen: Mutex::new(Vec::new()),
    });
    let router = app_with_quotes(store.clone(), Arc::new(QuoteChecker::new(quotes)));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-team",
            Some(&cookie),
            Value::map([(Value::kw("name"), Value::str("Studio"))]),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        store.calls(),
        vec![Call::Create {
            profile_id: PROFILE,
            name: "Studio".to_owned(),
            features: Vec::new(),
            is_default: false,
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn create_team_rejects_invalid_names() {
    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    for name in ["", "   ", "a.b", "a:b", "a/b", &"x".repeat(251)] {
        let response = send(
            &router,
            post(
                "/api/main/methods/create-team",
                Some(&cookie),
                Value::map([(Value::kw("name"), Value::str(name))]),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{name}");
        assert_eq!(code(&body(response).await), Some("params-validation"));
    }
}

#[tokio::test]
async fn update_team_needs_edit_permission_and_trims_the_name() {
    let mut store = Store::owner();
    store.flags = Some(RoleFlags::default());
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/update-team",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(TEAM)),
                (Value::kw("name"), Value::str("Renamed")),
            ]),
        ),
        StatusCode::NOT_FOUND,
        "object-not-found",
    )
    .await;
    assert!(store.calls().is_empty());

    let store = Store::owner();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-team",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(TEAM)),
                (Value::kw("name"), Value::str("  Renamed  ")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        store.calls(),
        vec![Call::Rename {
            team_id: TEAM,
            name: "Renamed".to_owned(),
        }]
    );
}

#[tokio::test]
async fn delete_team_guards_owner_and_default_team() {
    let mut store = Store::owner();
    store.flags = Some(RoleFlags {
        is_owner: false,
        is_admin: true,
        can_edit: true,
    });
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/delete-team",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(TEAM))]),
        ),
        StatusCode::BAD_REQUEST,
        "only-owner-can-delete-team",
    )
    .await;

    let mut store = Store::owner();
    store.info = Some(TeamInfo {
        id: TEAM,
        is_default: true,
        features: Vec::new(),
    });
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/delete-team",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(TEAM))]),
        ),
        StatusCode::BAD_REQUEST,
        "non-deletable-team",
    )
    .await;

    let store = Store::owner();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-team",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        store.calls(),
        vec![Call::Delete {
            team_id: TEAM,
            deleted_at_ms: NOW + 7 * DAY_MS,
            now_ms: NOW,
            queue: format!("{TENANT}:default"),
        }]
    );
}

#[tokio::test]
async fn delete_team_uses_the_owner_plan_retention() {
    let plan = |status: &str| {
        Some(rpc::logical_deletion::TeamSubscription {
            kind: "unlimited".to_owned(),
            status: status.to_owned(),
        })
    };

    let mut store = Store::owner();
    store.subscription = plan("active");
    let router = app_with_subscriptions(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-team",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        store.calls(),
        vec![Call::Delete {
            team_id: TEAM,
            deleted_at_ms: NOW + 30 * DAY_MS,
            now_ms: NOW,
            queue: format!("{TENANT}:default"),
        }]
    );

    let mut store = Store::owner();
    store.subscription = plan("canceled");
    let router = app_with_subscriptions(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-team",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        store.calls(),
        vec![Call::Delete {
            team_id: TEAM,
            deleted_at_ms: NOW + 7 * DAY_MS,
            now_ms: NOW,
            queue: format!("{TENANT}:default"),
        }]
    );

    let mut store = Store::owner();
    store.subscription = plan("active");
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-team",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        store.calls(),
        vec![Call::Delete {
            team_id: TEAM,
            deleted_at_ms: NOW + 7 * DAY_MS,
            now_ms: NOW,
            queue: format!("{TENANT}:default"),
        }],
        "flag off keeps the global delay"
    );
}

#[tokio::test]
async fn update_team_member_role_enforces_admin_and_single_owner() {
    let mut store = Store::owner();
    store.flags = Some(RoleFlags {
        is_owner: false,
        is_admin: false,
        can_edit: true,
    });
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/update-team-member-role",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("member-id"), Value::Uuid(MEMBER)),
                (Value::kw("role"), Value::kw("viewer")),
            ]),
        ),
        StatusCode::BAD_REQUEST,
        "insufficient-permissions",
    )
    .await;

    let mut store = Store::owner();
    store.flags = Some(RoleFlags {
        is_owner: false,
        is_admin: true,
        can_edit: true,
    });
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/update-team-member-role",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("member-id"), Value::Uuid(MEMBER)),
                (Value::kw("role"), Value::kw("owner")),
            ]),
        ),
        StatusCode::BAD_REQUEST,
        "cant-promote-to-owner",
    )
    .await;

    let store = Store::owner();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-team-member-role",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("member-id"), Value::Uuid(MEMBER)),
                (Value::kw("role"), Value::kw("owner")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        store.calls(),
        vec![Call::SetRole {
            team_id: TEAM,
            member_id: MEMBER,
            role: TeamRole::Owner,
            clear_owner_for: Some(PROFILE),
        }]
    );
}

#[tokio::test]
async fn update_team_member_role_rejects_a_missing_member_and_the_owner() {
    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/update-team-member-role",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("member-id"), Value::Uuid(Uuid::from_u128(99))),
                (Value::kw("role"), Value::kw("viewer")),
            ]),
        ),
        StatusCode::NOT_FOUND,
        "member-does-not-exist",
    )
    .await;

    let mut store = Store::owner();
    store.member_flags = Some(RoleFlags {
        is_owner: true,
        is_admin: true,
        can_edit: true,
    });
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/update-team-member-role",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("member-id"), Value::Uuid(MEMBER)),
                (Value::kw("role"), Value::kw("viewer")),
            ]),
        ),
        StatusCode::BAD_REQUEST,
        "cant-change-role-to-owner",
    )
    .await;
}

#[tokio::test]
async fn delete_team_member_guards_self_and_owner() {
    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/delete-team-member",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("member-id"), Value::Uuid(PROFILE)),
            ]),
        ),
        StatusCode::BAD_REQUEST,
        "cant-remove-yourself",
    )
    .await;

    let mut store = Store::owner();
    store.flags = Some(RoleFlags {
        is_owner: false,
        is_admin: true,
        can_edit: true,
    });
    store.member_flags = Some(RoleFlags {
        is_owner: true,
        is_admin: true,
        can_edit: true,
    });
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/delete-team-member",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("member-id"), Value::Uuid(MEMBER)),
            ]),
        ),
        StatusCode::BAD_REQUEST,
        "cant-remove-owner",
    )
    .await;

    let store = Store::owner();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-team-member",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("member-id"), Value::Uuid(MEMBER)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        store.calls(),
        vec![Call::RemoveMember {
            team_id: TEAM,
            member_id: MEMBER,
        }]
    );
}

#[tokio::test]
async fn update_team_member_role_publishes_the_role_change() {
    let notifier = Arc::new(Published::default());
    let router = app_with_notifier(Store::owner(), notifier.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-team-member-role",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("member-id"), Value::Uuid(MEMBER)),
                (Value::kw("role"), Value::kw("viewer")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let messages = notifier.messages();
    assert_eq!(messages.len(), 1);
    let (topic, message) = &messages[0];
    assert_eq!(*topic, MEMBER);
    assert_eq!(
        message.get_kw("type").and_then(Value::as_keyword),
        Some("team-role-change")
    );
    assert_eq!(
        message.get_kw("team-id"),
        Some(&Value::Uuid(TEAM)),
        "team id"
    );
    assert_eq!(
        message.get_kw("role").and_then(Value::as_keyword),
        Some("viewer")
    );
}

#[tokio::test]
async fn delete_team_member_publishes_the_membership_change() {
    let notifier = Arc::new(Published::default());
    let router = app_with_notifier(Store::owner(), notifier.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-team-member",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("member-id"), Value::Uuid(MEMBER)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let messages = notifier.messages();
    assert_eq!(messages.len(), 1);
    let (topic, message) = &messages[0];
    assert_eq!(*topic, MEMBER);
    assert_eq!(
        message.get_kw("type").and_then(Value::as_keyword),
        Some("team-membership-change")
    );
    assert_eq!(
        message.get_kw("change").and_then(Value::as_keyword),
        Some("removed")
    );
    assert_eq!(
        message.get_kw("team-name").and_then(Value::as_str),
        Some("Acme")
    );
}

#[tokio::test]
async fn rejected_member_writes_publish_nothing() {
    let notifier = Arc::new(Published::default());
    let mut store = Store::owner();
    store.flags = Some(RoleFlags {
        is_owner: false,
        is_admin: false,
        can_edit: true,
    });
    let router = app_with_notifier(store, notifier.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-team-member-role",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("member-id"), Value::Uuid(MEMBER)),
                (Value::kw("role"), Value::kw("viewer")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(notifier.messages().is_empty());
}

#[tokio::test]
async fn leave_team_handles_the_last_member_and_owner_transfer() {
    let mut store = Store::owner();
    store.member_count = 1;
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/leave-team",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(TEAM))]),
        ),
        StatusCode::BAD_REQUEST,
        "no-enough-members-for-leave",
    )
    .await;

    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/leave-team",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(TEAM))]),
        ),
        StatusCode::BAD_REQUEST,
        "owner-cant-leave-team",
    )
    .await;

    let store = Store::owner();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/leave-team",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(TEAM)),
                (Value::kw("reassign-to"), Value::Uuid(MEMBER)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        store.calls(),
        vec![Call::Leave {
            team_id: TEAM,
            profile_id: PROFILE,
            reassign_to: Some(MEMBER),
        }]
    );
}

#[tokio::test]
async fn leave_team_publishes_the_new_owner_role() {
    let notifier = Arc::new(Published::default());
    let router = app_with_notifier(Store::owner(), notifier.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/leave-team",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(TEAM)),
                (Value::kw("reassign-to"), Value::Uuid(MEMBER)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let messages = notifier.messages();
    assert_eq!(messages.len(), 1);
    let (topic, message) = &messages[0];
    assert_eq!(*topic, MEMBER);
    assert_eq!(
        message.get_kw("type").and_then(Value::as_keyword),
        Some("team-role-change")
    );
    assert_eq!(
        message.get_kw("role").and_then(Value::as_keyword),
        Some("owner")
    );
}

#[tokio::test]
async fn leave_team_ignores_reassign_to_for_a_non_owner() {
    let mut store = Store::owner();
    store.flags = Some(RoleFlags {
        is_owner: false,
        is_admin: false,
        can_edit: true,
    });
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/leave-team",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(TEAM)),
                (Value::kw("reassign-to"), Value::Uuid(MEMBER)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        store.calls(),
        vec![Call::Leave {
            team_id: TEAM,
            profile_id: PROFILE,
            reassign_to: None,
        }]
    );
}

#[tokio::test]
async fn invitation_writes_clean_the_email_and_check_admin() {
    let store = Store::owner();
    let router = app(store.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-team-invitation-role",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("email"), Value::str(" Invitee@Example.com ")),
                (Value::kw("role"), Value::kw("editor")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = send(
        &router,
        post(
            "/api/main/methods/delete-team-invitation",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("email"), Value::str("Invitee@Example.com")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        store.calls(),
        vec![
            Call::SetInvitationRole {
                team_id: TEAM,
                email: "invitee@example.com".to_owned(),
                role: TeamRole::Editor,
            },
            Call::DeleteInvitation {
                team_id: TEAM,
                email: "invitee@example.com".to_owned(),
            },
        ]
    );

    let mut store = Store::owner();
    store.flags = Some(RoleFlags {
        is_owner: false,
        is_admin: false,
        can_edit: true,
    });
    let router = app(store);
    let cookie = login_cookie(&router).await;
    assert_error(
        &router,
        post(
            "/api/main/methods/delete-team-invitation",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("email"), Value::str("invitee@example.com")),
            ]),
        ),
        StatusCode::BAD_REQUEST,
        "insufficient-permissions",
    )
    .await;
}

#[tokio::test]
async fn delete_team_invitation_records_the_invitation_id_for_audit() {
    let audit = Arc::new(AuditRows::default());
    let router = app_with_audit(Store::owner(), audit.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-team-invitation",
            Some(&cookie),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("email"), Value::str("invitee@example.com")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "delete-team-invitation")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].props.get_kw("invitation-id"),
        Some(&Value::Uuid(INVITATION))
    );
}

#[tokio::test]
async fn team_writes_require_a_session() {
    let router = app(Store::owner());
    for request in [
        post(
            "/api/main/methods/create-team",
            None,
            Value::map([(Value::kw("name"), Value::str("Studio"))]),
        ),
        post(
            "/api/main/methods/delete-team",
            None,
            Value::map([(Value::kw("id"), Value::Uuid(TEAM))]),
        ),
        post(
            "/api/main/methods/delete-team-member",
            None,
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("member-id"), Value::Uuid(MEMBER)),
            ]),
        ),
        post(
            "/api/main/methods/update-team-photo",
            None,
            Value::map([(Value::kw("team-id"), Value::Uuid(TEAM))]),
        ),
        get(
            &format!("/api/main/methods/get-team-users?team-id={TEAM}"),
            None,
        ),
        get(
            &format!("/api/main/methods/get-team-invitations?team-id={TEAM}"),
            None,
        ),
        get(&format!("/api/main/methods/get-team?id={TEAM}"), None),
    ] {
        let response = send(&router, request).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(code(&body(response).await), Some("authentication-required"));
    }
}

#[derive(Default)]
struct Photos {
    contents: Mutex<Vec<Vec<u8>>>,
}

impl Photos {
    fn contents(&self) -> Vec<Vec<u8>> {
        self.contents.lock().expect("contents").clone()
    }
}

#[async_trait::async_trait]
impl ProfileMediaStore for Photos {
    async fn put_profile_photo(&self, content: Vec<u8>) -> Result<Uuid, String> {
        self.contents.lock().expect("contents").push(content);
        Ok(PHOTO)
    }
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([
            u8::try_from(x % 256).expect("modulo 256 fits a byte"),
            u8::try_from(y % 256).expect("modulo 256 fits a byte"),
            96,
        ])
    });
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(image)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("png");
    bytes
}

fn photo_upload(mtype: &str, size: i64, bytes: Vec<u8>) -> Value {
    Value::map([
        (Value::kw("filename"), Value::str("logo.png")),
        (Value::kw("size"), Value::Integer(size)),
        (Value::kw("mtype"), Value::str(mtype)),
        (Value::kw("path"), Value::Binary(bytes)),
    ])
}

fn team_photo_request(cookie: &str, file: Value) -> Request<Body> {
    post(
        "/api/main/methods/update-team-photo",
        Some(cookie),
        Value::map([
            (Value::kw("team-id"), Value::Uuid(TEAM)),
            (Value::kw("file"), file),
        ]),
    )
}

#[tokio::test]
async fn update_team_photo_stores_a_square_jpeg_and_returns_the_team() {
    let photos = Arc::new(Photos::default());
    let store = Store::owner();
    let calls = Arc::clone(&store.calls);
    let router = app_with_media(store, photos.clone());
    let cookie = login_cookie(&router).await;
    let bytes = png(320, 240);
    let size = i64::try_from(bytes.len()).expect("size");

    let response = send(
        &router,
        team_photo_request(&cookie, photo_upload("image/png", size, bytes)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let team = body(response).await;
    assert!(matches!(team.get_kw("photo-id"), Some(Value::Uuid(id)) if *id == PHOTO));

    assert_eq!(
        calls.lock().expect("calls").clone(),
        vec![Call::SetPhoto {
            team_id: TEAM,
            photo_id: PHOTO,
        }]
    );
    let contents = photos.contents();
    assert_eq!(contents.len(), 1);
    let decoded = image::load_from_memory_with_format(&contents[0], image::ImageFormat::Jpeg)
        .expect("jpeg avatar");
    assert_eq!((decoded.width(), decoded.height()), (256, 256));
}

#[tokio::test]
async fn update_team_photo_needs_an_admin_role() {
    let photos = Arc::new(Photos::default());
    let mut store = Store::owner();
    store.flags = Some(RoleFlags {
        is_owner: false,
        is_admin: false,
        can_edit: true,
    });
    let calls = Arc::clone(&store.calls);
    let router = app_with_media(store, photos.clone());
    let cookie = login_cookie(&router).await;
    let bytes = png(16, 16);
    let size = i64::try_from(bytes.len()).expect("size");

    let response = send(
        &router,
        team_photo_request(&cookie, photo_upload("image/png", size, bytes)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
    assert!(calls.lock().expect("calls").is_empty());
    assert!(photos.contents().is_empty());
}

#[tokio::test]
async fn update_team_photo_rejects_other_media_types() {
    let photos = Arc::new(Photos::default());
    let store = Store::owner();
    let calls = Arc::clone(&store.calls);
    let router = app_with_media(store, photos.clone());
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        team_photo_request(&cookie, photo_upload("image/gif", 4, b"GIF;".to_vec())),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("media-type-not-allowed"));
    assert!(calls.lock().expect("calls").is_empty());
    assert!(photos.contents().is_empty());
}

#[tokio::test]
async fn update_team_photo_needs_a_configured_media_store() {
    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    let bytes = png(16, 16);
    let size = i64::try_from(bytes.len()).expect("size");

    let response = send(
        &router,
        team_photo_request(&cookie, photo_upload("image/png", size, bytes)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("media-storage-unsupported")
    );
}

#[tokio::test]
async fn get_team_answers_the_row_with_folded_permissions() {
    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-team",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let team = body(response).await;
    assert_eq!(team.get_kw("id").and_then(Value::as_uuid), Some(TEAM));
    assert_eq!(team.get_kw("name").and_then(Value::as_str), Some("Acme"));
    assert_eq!(team.get_kw("is-default"), Some(&Value::Bool(true)));
    assert_eq!(
        team.get_kw("features")
            .and_then(Value::items)
            .map(|items| items.len()),
        Some(1)
    );
    assert!(team.get_kw("is-owner").is_none());

    let permissions = team.get_kw("permissions").expect("permissions");
    assert_eq!(
        permissions.get_kw("type").and_then(Value::as_keyword),
        Some("membership")
    );
    assert_eq!(permissions.get_kw("is-owner"), Some(&Value::Bool(true)));
    assert_eq!(permissions.get_kw("is-admin"), Some(&Value::Bool(true)));
    assert_eq!(permissions.get_kw("can-edit"), Some(&Value::Bool(true)));
}

#[tokio::test]
async fn get_team_resolves_a_file_and_hides_unknown_teams() {
    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-team",
            Some(&cookie),
            Value::map([(Value::kw("file-id"), Value::Uuid(FILE))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("id").and_then(Value::as_uuid),
        Some(TEAM)
    );

    let response = send(
        &router,
        post(
            "/api/main/methods/get-team",
            Some(&cookie),
            Value::map([(Value::kw("file-id"), Value::Uuid(Uuid::from_u128(404)))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = send(
        &router,
        post(
            "/api/main/methods/get-team",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(Uuid::from_u128(404)))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

fn team_detail(id: Uuid, name: &str, is_default: bool, flags: RoleFlags) -> TeamDetail {
    TeamDetail {
        id,
        name: name.to_owned(),
        is_default,
        features: vec!["variants/v1".to_owned()],
        photo_id: None,
        created_at_ms: NOW,
        modified_at_ms: NOW,
        flags,
    }
}

#[tokio::test]
async fn get_teams_lists_each_membership_with_permissions() {
    let mut store = Store::owner();
    store.teams = vec![
        team_detail(
            TEAM,
            "Acme",
            true,
            RoleFlags {
                is_owner: true,
                is_admin: false,
                can_edit: false,
            },
        ),
        team_detail(
            NEW_TEAM,
            "Side",
            false,
            RoleFlags {
                is_owner: false,
                is_admin: true,
                can_edit: false,
            },
        ),
    ];
    let router = app(store);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post("/api/main/methods/get-teams", Some(&cookie), Value::map([])),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let teams = body(response).await;
    let teams = teams.items().expect("team vector");
    assert_eq!(teams.len(), 2);
    assert_eq!(teams[0].get_kw("id").and_then(Value::as_uuid), Some(TEAM));
    assert_eq!(
        teams[0].get_kw("name").and_then(Value::as_str),
        Some("Acme")
    );
    assert!(matches!(
        teams[0].get_kw("is-default"),
        Some(Value::Bool(true))
    ));
    let permissions = teams[0].get_kw("permissions").expect("permissions");
    assert_eq!(
        permissions.get_kw("type").and_then(Value::as_keyword),
        Some("membership")
    );
    assert!(matches!(
        permissions.get_kw("is-owner"),
        Some(Value::Bool(true))
    ));
    assert!(matches!(
        permissions.get_kw("is-admin"),
        Some(Value::Bool(true))
    ));
    assert!(matches!(
        permissions.get_kw("can-edit"),
        Some(Value::Bool(true))
    ));
    assert!(matches!(teams[1].get_kw("features"), Some(Value::Set(items)) if items.len() == 1));
}

#[tokio::test]
async fn get_teams_requires_a_session() {
    let router = app(Store::owner());
    let response = send(
        &router,
        post("/api/main/methods/get-teams", None, Value::map([])),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(code(&body(response).await), Some("authentication-required"));
}

#[tokio::test]
async fn get_member_teams_answers_compact_rows() {
    let mut store = Store::owner();
    store.member_teams = vec![
        MemberTeam {
            id: TEAM,
            name: "Acme".to_owned(),
            is_default: true,
        },
        MemberTeam {
            id: NEW_TEAM,
            name: "Side".to_owned(),
            is_default: false,
        },
    ];
    let router = app(store);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-member-teams",
            Some(&cookie),
            Value::map([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let teams = body(response).await;
    let teams = teams.items().expect("member team vector");
    assert_eq!(teams.len(), 2);
    assert_eq!(teams[0].get_kw("id").and_then(Value::as_uuid), Some(TEAM));
    assert_eq!(
        teams[0].get_kw("name").and_then(Value::as_str),
        Some("Acme")
    );
    assert!(matches!(
        teams[0].get_kw("is-default"),
        Some(Value::Bool(true))
    ));
    assert_eq!(
        teams[1].get_kw("id").and_then(Value::as_uuid),
        Some(NEW_TEAM)
    );
    assert!(matches!(
        teams[1].get_kw("is-default"),
        Some(Value::Bool(false))
    ));
}

#[tokio::test]
async fn get_owned_teams_answers_member_and_editor_totals() {
    let mut store = Store::owner();
    store.owned_teams = vec![OwnedTeam {
        id: NEW_TEAM,
        name: "Studio".to_owned(),
        total_members: 4,
        total_editors: 3,
    }];
    let router = app(store);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-owned-teams",
            Some(&cookie),
            Value::map([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let teams = body(response).await;
    let teams = teams.items().expect("owned team vector");
    assert_eq!(teams.len(), 1);
    assert_eq!(
        teams[0].get_kw("id").and_then(Value::as_uuid),
        Some(NEW_TEAM)
    );
    assert_eq!(
        teams[0].get_kw("name").and_then(Value::as_str),
        Some("Studio")
    );
    assert_eq!(
        teams[0].get_kw("total-members").and_then(Value::as_i64),
        Some(4)
    );
    assert_eq!(
        teams[0].get_kw("total-editors").and_then(Value::as_i64),
        Some(3)
    );
}

#[tokio::test]
async fn get_team_stats_answers_the_counts() {
    let router = app(Store::owner());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-team-stats",
            Some(&cookie),
            Value::map([(Value::kw("team-id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let stats = body(response).await;
    assert_eq!(stats.get_kw("projects").and_then(Value::as_i64), Some(3));
    assert_eq!(stats.get_kw("files").and_then(Value::as_i64), Some(7));
}

#[tokio::test]
async fn get_team_stats_requires_read_permission() {
    let mut store = Store::owner();
    store.flags = None;
    let router = app(store);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/get-team-stats",
            Some(&cookie),
            Value::map([(Value::kw("team-id"), Value::Uuid(TEAM))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}
