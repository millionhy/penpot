//! Settings profile writes through the real router (M25).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::audit::{AuditRow, AuditStore};
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator, NO_PASSWORD,
};
use rpc::commands::profile::{
    merge_profile_props, validate_new_password, OwnedTeamParticipants, PasswordChange,
    ProfileCommands, ProfileMediaStore, ProfileSettingsStore, SubscriptionEditor,
};
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "profile-test-secret";
const EMAIL: &str = "user@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const TEAM: Uuid = Uuid::from_u128(3);
const PROJECT: Uuid = Uuid::from_u128(4);

const PROPS_LIMIT: usize = 4096;
const MEDIA_LIMIT: usize = rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE;
const PHOTO: Uuid = Uuid::from_u128(9);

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
        default_project_id: Some(PROJECT),
        default_team_id: Some(TEAM),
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
    UpdateProfile {
        fullname: String,
        lang: Option<String>,
        theme: Option<String>,
    },
    MergeProps {
        patch: Value,
        max_size: usize,
    },
    ChangePassword {
        old_password: Option<String>,
        new_password: String,
        current_auth_session: Option<Uuid>,
    },
    SetPhoto {
        photo_id: Option<Uuid>,
    },
    OwnedTeams,
    DeleteProfile {
        deleted_at_ms: i64,
        now_ms: i64,
        queue: String,
    },
    SubscriptionEditors,
}

struct State {
    profile: AuthProfile,
    owned_teams: Vec<OwnedTeamParticipants>,
    editors: Vec<SubscriptionEditor>,
    calls: Vec<Call>,
    mails: Vec<Value>,
}

struct Settings {
    state: Mutex<State>,
}

impl Settings {
    fn new() -> Self {
        Self {
            state: Mutex::new(State {
                profile: profile(),
                owned_teams: Vec::new(),
                editors: Vec::new(),
                calls: Vec::new(),
                mails: Vec::new(),
            }),
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.state.lock().expect("state").calls.clone()
    }

    fn mails(&self) -> Vec<Value> {
        self.state.lock().expect("state").mails.clone()
    }

    fn set_owned_teams(&self, teams: Vec<OwnedTeamParticipants>) {
        self.state.lock().expect("state").owned_teams = teams;
    }

    fn set_editors(&self, editors: Vec<SubscriptionEditor>) {
        self.state.lock().expect("state").editors = editors;
    }
}

#[async_trait::async_trait]
impl ProfileSettingsStore for Settings {
    async fn update_profile(
        &self,
        profile_id: Uuid,
        fullname: &str,
        lang: Option<String>,
        theme: Option<String>,
    ) -> Result<AuthProfile, Cause> {
        let mut state = self.state.lock().expect("state");
        assert_eq!(profile_id, PROFILE);
        state.calls.push(Call::UpdateProfile {
            fullname: fullname.to_owned(),
            lang: lang.clone(),
            theme: theme.clone(),
        });
        fullname.clone_into(&mut state.profile.fullname);
        if lang.is_some() {
            state.profile.lang = lang;
        }
        if theme.is_some() {
            state.profile.theme = theme;
        }
        Ok(state.profile.clone())
    }

    async fn merge_profile_props(
        &self,
        profile_id: Uuid,
        patch: Value,
        max_size: usize,
    ) -> Result<Value, Cause> {
        let mut state = self.state.lock().expect("state");
        assert_eq!(profile_id, PROFILE);
        state.calls.push(Call::MergeProps {
            patch: patch.clone(),
            max_size,
        });
        let merged = merge_profile_props(&state.profile.props, &patch, max_size)?;
        state.profile.props = merged.clone();
        Ok(merged)
    }

    async fn change_password(
        &self,
        profile_id: Uuid,
        old_password: Option<&str>,
        new_password: &str,
        current_auth_session: Option<Uuid>,
        mail: rpc::commands::profile::PasswordChangedMail<'_>,
        _queue: &str,
        _now_ms: i64,
    ) -> Result<PasswordChange, Cause> {
        let mut state = self.state.lock().expect("state");
        assert_eq!(profile_id, PROFILE);
        state.calls.push(Call::ChangePassword {
            old_password: old_password.map(str::to_owned),
            new_password: new_password.to_owned(),
            current_auth_session,
        });

        let stored = state.profile.password_hash.clone();
        if stored != NO_PASSWORD {
            let valid = old_password
                .is_some_and(|attempt| password::verify(attempt, &stored).unwrap_or(false));
            if !valid {
                return Err(rpc::commands::profile::old_password_not_match());
            }
        }
        validate_new_password(&state.profile.email, new_password)?;
        state.profile.password_hash = password::derive(new_password).expect("derive");
        let props = mail(&state.profile.email, &state.profile.fullname);
        state.mails.push(props);
        Ok(PasswordChange {
            email: state.profile.email.clone(),
            fullname: state.profile.fullname.clone(),
        })
    }

    async fn set_profile_photo(
        &self,
        profile_id: Uuid,
        photo_id: Option<Uuid>,
    ) -> Result<(), Cause> {
        let mut state = self.state.lock().expect("state");
        assert_eq!(profile_id, PROFILE);
        state.calls.push(Call::SetPhoto { photo_id });
        state.profile.photo_id = photo_id;
        Ok(())
    }

    async fn owned_teams(&self, profile_id: Uuid) -> Result<Vec<OwnedTeamParticipants>, Cause> {
        let mut state = self.state.lock().expect("state");
        assert_eq!(profile_id, PROFILE);
        state.calls.push(Call::OwnedTeams);
        Ok(state.owned_teams.clone())
    }

    async fn subscription_editors(
        &self,
        profile_id: Uuid,
    ) -> Result<Vec<SubscriptionEditor>, Cause> {
        let mut state = self.state.lock().expect("state");
        assert_eq!(profile_id, PROFILE);
        state.calls.push(Call::SubscriptionEditors);
        Ok(state.editors.clone())
    }

    async fn delete_profile(
        &self,
        profile_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause> {
        let mut state = self.state.lock().expect("state");
        assert_eq!(profile_id, PROFILE);
        state.calls.push(Call::DeleteProfile {
            deleted_at_ms,
            now_ms,
            queue: queue.to_owned(),
        });
        Ok(())
    }
}

#[derive(Default)]
struct Photos {
    contents: Mutex<Vec<Vec<u8>>>,
}

impl Photos {
    fn contents(&self) -> Vec<Vec<u8>> {
        self.contents.lock().expect("photos").clone()
    }
}

#[async_trait::async_trait]
impl ProfileMediaStore for Photos {
    async fn put_profile_photo(&self, content: Vec<u8>) -> Result<Uuid, String> {
        self.contents.lock().expect("photos").push(content);
        Ok(PHOTO)
    }
}

fn app() -> (Router, Arc<Settings>) {
    app_with(None)
}

fn app_with(media: Option<Arc<dyn ProfileMediaStore>>) -> (Router, Arc<Settings>) {
    build(media, None)
}

fn app_with_audit(audit: Arc<dyn AuditStore>) -> (Router, Arc<Settings>) {
    build(None, Some(audit))
}

fn build(
    media: Option<Arc<dyn ProfileMediaStore>>,
    audit: Option<Arc<dyn AuditStore>>,
) -> (Router, Arc<Settings>) {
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
    let settings = Arc::new(Settings::new());
    let mut commands = ProfileCommands::new(
        settings.clone(),
        PROPS_LIMIT,
        "https://penpot.example",
        "acme",
    )
    .with_clock(Arc::new(|| NOW))
    .with_cookie(session::CookiePolicy::default());
    if let Some(media) = media {
        commands = commands.with_media(media, MEDIA_LIMIT);
    }
    commands.register(&mut registry);

    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    let mut state = AppState::new(registry).with_resolver(Arc::new(resolver));
    if let Some(audit) = audit {
        state = state.with_audit(Arc::new(rpc::AuditRecorder::new(audit)));
    }
    (build_router(state), settings)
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
async fn update_profile_trims_fullname_and_keeps_omitted_lang_and_theme() {
    let (router, settings) = app();
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile",
            Some(&cookie),
            Value::map([(Value::kw("fullname"), Value::str("  Ada Lovelace  "))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    assert_eq!(
        settings.calls(),
        vec![Call::UpdateProfile {
            fullname: "Ada Lovelace".to_owned(),
            lang: None,
            theme: None,
        }]
    );
    let profile = body(response).await;
    assert_eq!(
        profile.get_kw("fullname").and_then(Value::as_str),
        Some("Ada Lovelace")
    );
    assert_eq!(profile.get_kw("lang").and_then(Value::as_str), Some("en"));
    assert_eq!(
        profile.get_kw("theme").and_then(Value::as_str),
        Some("dark")
    );
    assert_eq!(
        profile.get_kw("password"),
        None,
        "profile responses never carry the hash"
    );
}

#[tokio::test]
async fn update_profile_records_the_profile_props_for_audit() {
    let audit = Arc::new(AuditRows::default());
    let (router, _settings) = app_with_audit(audit.clone());
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile",
            Some(&cookie),
            Value::map([(Value::kw("fullname"), Value::str("Ada Lovelace"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows: Vec<_> = audit
        .rows()
        .into_iter()
        .filter(|row| row.name == "update-profile")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].profile_id, PROFILE);
    assert_eq!(
        rows[0].props.get_kw("fullname"),
        Some(&Value::str("Ada Lovelace"))
    );
    assert_eq!(rows[0].props.get_kw("email"), Some(&Value::str(EMAIL)));
    assert_eq!(rows[0].props.get_kw("lang"), Some(&Value::str("en")));
    assert_eq!(
        rows[0].props.get_kw("default-team-id"),
        Some(&Value::Uuid(TEAM))
    );
    assert_eq!(
        rows[0].props.get_kw("default-project-id"),
        Some(&Value::Uuid(PROJECT))
    );
    assert!(rows[0].props.get_kw("theme").is_none());
}

#[tokio::test]
async fn update_profile_rejects_blank_fullname_and_overlong_fields() {
    let (router, settings) = app();
    let cookie = login_cookie(&router).await;
    for params in [
        Value::map([(Value::kw("fullname"), Value::str("   "))]),
        Value::map([(Value::kw("fullname"), Value::str("x".repeat(251)))]),
        Value::map([
            (Value::kw("fullname"), Value::str("Ada")),
            (Value::kw("lang"), Value::str("x".repeat(9))),
        ]),
    ] {
        let response = send(
            &router,
            post("/api/main/methods/update-profile", Some(&cookie), params),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(code(&body(response).await), Some("params-validation"));
    }
    assert!(settings.calls().is_empty());
}

#[tokio::test]
async fn update_profile_notifications_replaces_the_nested_map() {
    let (router, settings) = app();
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile-notifications",
            Some(&cookie),
            Value::map([
                (Value::kw("dashboard-comments"), Value::kw("all")),
                (Value::kw("email-comments"), Value::kw("partial")),
                (Value::kw("email-invites"), Value::kw("none")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let calls = settings.calls();
    let Call::MergeProps { patch, max_size } = &calls[0] else {
        panic!("expected a props merge, got {calls:?}");
    };
    assert_eq!(*max_size, PROPS_LIMIT);
    let notifications = patch
        .get_kw("notifications")
        .and_then(Value::as_map)
        .expect("notifications");
    assert_eq!(
        notifications
            .get_kw("email-comments")
            .and_then(Value::as_keyword),
        Some("partial")
    );

    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile-notifications",
            Some(&cookie),
            Value::map([
                (Value::kw("dashboard-comments"), Value::kw("all")),
                (Value::kw("email-comments"), Value::kw("sometimes")),
                (Value::kw("email-invites"), Value::kw("none")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn update_profile_props_merges_valid_keys_and_returns_the_map() {
    let (router, settings) = app();
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile-props",
            Some(&cookie),
            Value::map([(
                Value::kw("props"),
                Value::map([
                    (Value::kw("renderer"), Value::str("wasm")),
                    (Value::kw("mcp-enabled"), Value::Bool(true)),
                ]),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let props = body(response).await;
    assert_eq!(
        props.get_kw("renderer").and_then(Value::as_keyword),
        Some("wasm")
    );
    assert_eq!(props.get_kw("mcp-enabled"), Some(&Value::Bool(true)));

    // The closed schema rejects nil; key removal only happens for stored props
    // the schema no longer covers, which the unit tests exercise.
    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile-props",
            Some(&cookie),
            Value::map([(
                Value::kw("props"),
                Value::map([(Value::kw("nudge"), Value::Nil)]),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(settings.calls().len(), 1);
}

#[tokio::test]
async fn update_profile_props_rejects_closed_and_system_keys() {
    let (router, settings) = app();
    let cookie = login_cookie(&router).await;
    for props in [
        Value::map([(Value::kw("plugins"), Value::map([]))]),
        Value::map([(Value::kw("subscription"), Value::map([]))]),
        Value::map([(Value::kw("unknown"), Value::Bool(true))]),
        Value::map([(Value::str("renderer"), Value::kw("svg"))]),
        Value::map([(
            Value::kw("notifications"),
            Value::map([(Value::kw("dashboard-comments"), Value::kw("all"))]),
        )]),
    ] {
        let response = send(
            &router,
            post(
                "/api/main/methods/update-profile-props",
                Some(&cookie),
                Value::map([(Value::kw("props"), props)]),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(code(&body(response).await), Some("params-validation"));
    }
    assert!(settings.calls().is_empty());
}

#[tokio::test]
async fn update_profile_props_reports_the_configured_size_limit() {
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
    ProfileCommands::new(
        Arc::new(Settings::new()),
        8,
        "https://penpot.example",
        "acme",
    )
    .with_clock(Arc::new(|| NOW))
    .register(&mut registry);
    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    let router = build_router(AppState::new(registry).with_resolver(Arc::new(resolver)));

    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile-props",
            Some(&cookie),
            Value::map([(
                Value::kw("props"),
                Value::map([(Value::kw("renderer"), Value::str("wasm"))]),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("props-too-large"));
}

#[tokio::test]
async fn password_change_keeps_the_current_session_and_checks_the_old_one() {
    let (router, settings) = app();
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile-password",
            Some(&cookie),
            Value::map([
                (Value::kw("old-password"), Value::str(PASSWORD)),
                (Value::kw("password"), Value::str("A-new-Pass-456!")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let calls = settings.calls();
    assert_eq!(
        calls,
        vec![Call::ChangePassword {
            old_password: Some(PASSWORD.to_owned()),
            new_password: "A-new-Pass-456!".to_owned(),
            // The authenticated `http_session_v2.id`, not the client tab id.
            current_auth_session: Some(SESSION),
        }]
    );
    let mails = settings.mails();
    assert_eq!(mails.len(), 1);
    assert_eq!(
        mails[0].get_kw("id").and_then(Value::as_str),
        Some("password-changed")
    );
    assert_eq!(mails[0].get_kw("to").and_then(Value::as_str), Some(EMAIL));
    assert_eq!(
        mails[0].get_kw("subject").and_then(Value::as_str),
        Some("Password changed")
    );

    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile-password",
            Some(&cookie),
            Value::map([
                (Value::kw("old-password"), Value::str("wrong-password")),
                (Value::kw("password"), Value::str("A-new-Pass-456!")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("old-password-not-match"));
}

#[tokio::test]
async fn password_change_rejects_email_and_weak_passwords() {
    let (router, _settings) = app();
    let cookie = login_cookie(&router).await;
    for (expected, new_password) in [
        ("email-as-password", EMAIL.to_owned()),
        ("weak-password", "short".to_owned()),
        ("weak-password", "alllowercase1!".to_owned()),
    ] {
        let response = send(
            &router,
            post(
                "/api/main/methods/update-profile-password",
                Some(&cookie),
                Value::map([
                    (Value::kw("old-password"), Value::str(PASSWORD)),
                    (Value::kw("password"), Value::str(new_password)),
                ]),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(code(&body(response).await), Some(expected));
    }
}

#[tokio::test]
async fn unauthenticated_profile_writes_need_a_session() {
    let (router, settings) = app();
    for (uri, params) in [
        (
            "/api/main/methods/update-profile",
            Value::map([(Value::kw("fullname"), Value::str("Ada"))]),
        ),
        (
            "/api/main/methods/update-profile-password",
            Value::map([(Value::kw("password"), Value::str("A-new-Pass-456!"))]),
        ),
        (
            "/api/main/methods/update-profile-notifications",
            Value::map([
                (Value::kw("dashboard-comments"), Value::kw("all")),
                (Value::kw("email-comments"), Value::kw("all")),
                (Value::kw("email-invites"), Value::kw("all")),
            ]),
        ),
        (
            "/api/main/methods/update-profile-props",
            Value::map([(
                Value::kw("props"),
                Value::map([(Value::kw("renderer"), Value::kw("svg"))]),
            )]),
        ),
        ("/api/main/methods/update-profile-photo", Value::map([])),
        ("/api/main/methods/delete-profile-photo", Value::map([])),
        ("/api/main/methods/delete-profile", Value::map([])),
    ] {
        let response = send(&router, post(uri, None, params)).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(
            code(&body(response).await),
            Some("authentication-required"),
            "{uri}"
        );
    }
    assert!(settings.calls().is_empty());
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
        (Value::kw("filename"), Value::str("avatar.png")),
        (Value::kw("size"), Value::Integer(size)),
        (Value::kw("mtype"), Value::str(mtype)),
        (Value::kw("path"), Value::Binary(bytes)),
    ])
}

#[tokio::test]
async fn update_profile_photo_stores_a_256_square_jpeg_and_links_it() {
    let photos = Arc::new(Photos::default());
    let (router, settings) = app_with(Some(photos.clone()));
    let cookie = login_cookie(&router).await;
    let bytes = png(400, 300);
    let size = i64::try_from(bytes.len()).expect("size");
    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile-photo",
            Some(&cookie),
            Value::map([(Value::kw("file"), photo_upload("image/png", size, bytes))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    assert_eq!(
        settings.calls(),
        vec![Call::SetPhoto {
            photo_id: Some(PHOTO)
        }]
    );
    let contents = photos.contents();
    assert_eq!(contents.len(), 1);
    let decoded = image::load_from_memory_with_format(&contents[0], image::ImageFormat::Jpeg)
        .expect("jpeg avatar");
    assert_eq!((decoded.width(), decoded.height()), (256, 256));
}

#[tokio::test]
async fn update_profile_photo_rejects_unsupported_types_and_oversized_files() {
    let photos = Arc::new(Photos::default());
    let (router, settings) = app_with(Some(photos.clone()));
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile-photo",
            Some(&cookie),
            Value::map([(
                Value::kw("file"),
                photo_upload("image/gif", 4, b"GIF;".to_vec()),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("media-type-not-allowed"));

    let over = i64::try_from(MEDIA_LIMIT + 1).expect("limit");
    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile-photo",
            Some(&cookie),
            Value::map([(
                Value::kw("file"),
                photo_upload("image/png", over, png(8, 8)),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("media-max-file-size-reached")
    );

    assert!(settings.calls().is_empty());
    assert!(photos.contents().is_empty());
}

#[tokio::test]
async fn profile_photo_upload_needs_a_configured_media_store() {
    let (router, settings) = app();
    let cookie = login_cookie(&router).await;
    let bytes = png(16, 16);
    let size = i64::try_from(bytes.len()).expect("size");
    let response = send(
        &router,
        post(
            "/api/main/methods/update-profile-photo",
            Some(&cookie),
            Value::map([(Value::kw("file"), photo_upload("image/png", size, bytes))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("media-storage-unsupported")
    );
    assert!(settings.calls().is_empty());
}

#[tokio::test]
async fn delete_profile_photo_clears_the_link() {
    let (router, settings) = app();
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-profile-photo",
            Some(&cookie),
            Value::map([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(settings.calls(), vec![Call::SetPhoto { photo_id: None }]);
}

#[tokio::test]
async fn delete_profile_rejects_owned_teams_that_still_have_people() {
    let (router, settings) = app();
    settings.set_owned_teams(vec![
        OwnedTeamParticipants {
            id: TEAM,
            participants: 0,
        },
        OwnedTeamParticipants {
            id: PROJECT,
            participants: 2,
        },
    ]);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-profile",
            Some(&cookie),
            Value::map([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(response.headers().get(header::SET_COOKIE).is_none());

    let body = body(response).await;
    assert_eq!(code(&body), Some("owner-teams-with-people"));
    assert_eq!(
        body.get_kw("hint").and_then(Value::as_str),
        Some("The user need to transfer ownership of owned teams.")
    );
    let teams = body
        .get_kw("context")
        .and_then(Value::as_map)
        .and_then(|context| context.get_kw("teams"))
        .and_then(Value::items)
        .expect("context teams");
    assert_eq!(
        teams
            .iter()
            .filter_map(|team| team.as_uuid())
            .collect::<Vec<_>>(),
        vec![TEAM, PROJECT]
    );
    assert_eq!(settings.calls(), vec![Call::OwnedTeams]);
}

#[tokio::test]
async fn delete_profile_queues_cleanup_and_clears_the_cookie() {
    let (router, settings) = app();
    settings.set_owned_teams(vec![OwnedTeamParticipants {
        id: TEAM,
        participants: 0,
    }]);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-profile",
            Some(&cookie),
            Value::map([]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        response
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|value| value.to_str().ok()),
        Some(
            session::CookiePolicy::default()
                .clear()
                .to_header_value()
                .expect("cookie")
                .as_str()
        )
    );
    assert_eq!(
        settings.calls(),
        vec![
            Call::OwnedTeams,
            Call::DeleteProfile {
                deleted_at_ms: NOW,
                now_ms: NOW,
                queue: "acme:default".to_owned(),
            },
        ]
    );
}

#[tokio::test]
async fn get_subscription_usage_lists_distinct_editors() {
    let (router, settings) = app();
    settings.set_editors(vec![
        SubscriptionEditor {
            id: Uuid::from_u128(30),
            name: "Owner".to_owned(),
            email: "owner@example.com".to_owned(),
        },
        SubscriptionEditor {
            id: Uuid::from_u128(31),
            name: "Editor".to_owned(),
            email: "editor@example.com".to_owned(),
        },
    ]);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        get("/api/main/methods/get-subscription-usage", Some(&cookie)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    let editors = value
        .get_kw("editors")
        .and_then(Value::items)
        .expect("editors");
    assert_eq!(editors.len(), 2);
    assert_eq!(
        editors[0].get_kw("id").and_then(Value::as_uuid),
        Some(Uuid::from_u128(30))
    );
    assert_eq!(
        editors[0].get_kw("name").and_then(Value::as_str),
        Some("Owner")
    );
    assert_eq!(
        editors[1].get_kw("email").and_then(Value::as_str),
        Some("editor@example.com")
    );
    assert_eq!(settings.calls(), vec![Call::SubscriptionEditors]);

    let response = send(
        &router,
        get("/api/main/methods/get-subscription-usage", None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
