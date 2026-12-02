//! Management API commands through the real router (M122-M125).
//!
//! The management route only answers requests that carry a shared key, and
//! the commands are registered by the server only when `admin-console` is
//! on. These tests pin the header gate, the session gate and the four
//! payloads.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use config::FlagSet;
use http_body_util::BodyExt;
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::commands::management::{
    ManagedProfile, ManagementCommands, ManagementStore, MemberTeamCount, OrganizationLogoStore,
    TeamSummary, TempfileStore,
};
use rpc::commands::nitrate::NitrateOrganizationStore;
use rpc::commands::profile::{
    merge_profile_props, OwnedTeamParticipants, PasswordChange, PasswordChangedMail,
    ProfileSettingsStore, SubscriptionEditor,
};
use rpc::errors::Cause;
use rpc::quotes::{QuoteChecker, QuoteRequest, QuoteStore, QuoteTarget};
use rpc::{
    build_router, AppState, AuthOptions, AuthType, Identity, Registry, SessionRecord,
    SessionResolver, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "management-test-secret";
const SHARED_KEY: &str = "management-test-shared-key";
const EMAIL: &str = "admin@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const PHOTO: Uuid = Uuid::from_u128(3);
const ORGANIZATION: Uuid = Uuid::from_u128(4);

fn profile() -> AuthProfile {
    AuthProfile {
        id: PROFILE,
        email: EMAIL.to_owned(),
        fullname: "Admin User".to_owned(),
        password_hash: password::derive(PASSWORD).expect("derive"),
        is_active: true,
        is_blocked: false,
        is_demo: false,
        is_muted: false,
        photo_id: Some(PHOTO),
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

fn flags(air_gapped: bool) -> FlagSet {
    let mut flags = FlagSet::default();
    flags.insert("admin-console");
    if air_gapped {
        flags.insert("air-gapped-conf");
    }
    flags
}

const TEAM: Uuid = Uuid::from_u128(10);
const OTHER_PROFILE: Uuid = Uuid::from_u128(11);

/// One stored organization logo.
struct StoredLogo {
    id: Uuid,
    content_type: String,
    bytes: Vec<u8>,
    organization_id: Uuid,
}

/// One stored temporary upload.
struct StoredTempfile {
    id: Uuid,
    content_type: String,
    bytes: Vec<u8>,
    profile_id: Uuid,
    touched_at_ms: i64,
}

struct Store {
    calls: Mutex<Vec<String>>,
    /// Current profile props, including a namespaced key the response
    /// must filter out.
    props: Mutex<Value>,
    /// One row per stored organization logo.
    logos: Mutex<Vec<StoredLogo>>,
    /// One row per stored temporary upload.
    tempfiles: Mutex<Vec<StoredTempfile>>,
}

struct QuotaStore;

#[async_trait::async_trait]
impl QuoteStore for QuotaStore {
    async fn limit(
        &self,
        _target: QuoteTarget,
        _request: &QuoteRequest,
    ) -> Result<Option<i64>, Cause> {
        Ok(Some(0))
    }

    async fn usage(&self, _target: QuoteTarget, _request: &QuoteRequest) -> Result<i64, Cause> {
        Ok(0)
    }
}

impl Store {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            props: Mutex::new(Value::map([(
                Value::kw("plugin/secret"),
                Value::str("keep-out"),
            )])),
            logos: Mutex::new(Vec::new()),
            tempfiles: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("calls").clone()
    }
}

#[async_trait::async_trait]
impl ManagementStore for Store {
    async fn teams_summary(&self, ids: &[Uuid]) -> Result<Vec<TeamSummary>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(format!("teams-summary:{}", ids.len()));
        Ok(vec![TeamSummary {
            id: ids[0],
            name: "Design Team".to_owned(),
            is_default: false,
        }])
    }

    async fn teams_files_count(&self, ids: &[Uuid]) -> Result<i64, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(format!("files-count:{}", ids.len()));
        Ok(7)
    }

    async fn managed_profiles(&self, profile_id: Uuid) -> Result<Vec<ManagedProfile>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(format!("managed:{profile_id}"));
        Ok(vec![ManagedProfile {
            id: OTHER_PROFILE,
            name: "Other User".to_owned(),
            email: "other@example.com".to_owned(),
        }])
    }

    async fn organization_member_team_counts(
        &self,
        team_ids: &[Uuid],
    ) -> Result<Vec<MemberTeamCount>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(format!("counts:{}", team_ids.len()));
        Ok(vec![MemberTeamCount {
            profile_id: OTHER_PROFILE,
            team_count: 2,
        }])
    }

    async fn update_theme(&self, profile_id: Uuid, theme: &str) -> Result<(), Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(format!("theme:{profile_id}:{theme}"));
        Ok(())
    }

    async fn profile_emails(&self, ids: &[Uuid]) -> Result<Vec<String>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(format!("emails:{}", ids.len()));
        Ok(vec!["member@example.com".to_owned()])
    }

    async fn non_member_invitation_exists(
        &self,
        team_ids: &[Uuid],
        emails: &[String],
    ) -> Result<bool, Cause> {
        self.calls.lock().expect("calls").push(format!(
            "exists:{}:{}",
            team_ids.len(),
            emails.len()
        ));
        Ok(true)
    }

    async fn delete_non_member_invitations(
        &self,
        team_ids: &[Uuid],
        member_ids: &[Uuid],
    ) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(format!(
            "delete-invitations:{}:{}",
            team_ids.len(),
            member_ids.len()
        ));
        Ok(())
    }
}

#[async_trait::async_trait]
impl ProfileSettingsStore for Store {
    async fn update_profile(
        &self,
        _profile_id: Uuid,
        _fullname: &str,
        _lang: Option<String>,
        _theme: Option<String>,
    ) -> Result<AuthProfile, Cause> {
        unimplemented!("not used by the management tests")
    }

    async fn merge_profile_props(
        &self,
        profile_id: Uuid,
        patch: Value,
        max_size: usize,
    ) -> Result<Value, Cause> {
        assert_eq!(profile_id, PROFILE);
        let mut props = self.props.lock().expect("props");
        let merged = merge_profile_props(&props, &patch, max_size)?;
        self.calls
            .lock()
            .expect("calls")
            .push(format!("props:{max_size}"));
        *props = merged.clone();
        Ok(merged)
    }

    async fn change_password(
        &self,
        _profile_id: Uuid,
        _old_password: Option<&str>,
        _new_password: &str,
        _current_auth_session: Option<Uuid>,
        _mail: PasswordChangedMail<'_>,
        _queue: &str,
        _now_ms: i64,
    ) -> Result<PasswordChange, Cause> {
        unimplemented!("not used by the management tests")
    }

    async fn set_profile_photo(
        &self,
        _profile_id: Uuid,
        _photo_id: Option<Uuid>,
    ) -> Result<(), Cause> {
        unimplemented!("not used by the management tests")
    }

    async fn owned_teams(&self, _profile_id: Uuid) -> Result<Vec<OwnedTeamParticipants>, Cause> {
        unimplemented!("not used by the management tests")
    }

    async fn subscription_editors(
        &self,
        _profile_id: Uuid,
    ) -> Result<Vec<SubscriptionEditor>, Cause> {
        unimplemented!("not used by the management tests")
    }

    async fn delete_profile(
        &self,
        _profile_id: Uuid,
        _deleted_at_ms: i64,
        _now_ms: i64,
        _queue: &str,
    ) -> Result<(), Cause> {
        unimplemented!("not used by the management tests")
    }
}

#[async_trait::async_trait]
impl OrganizationLogoStore for Store {
    async fn touch_object(&self, id: Uuid) -> Result<bool, String> {
        self.calls
            .lock()
            .expect("calls")
            .push(format!("touch:{id}"));
        Ok(true)
    }

    async fn put_organization_logo(
        &self,
        content: Vec<u8>,
        content_type: &str,
        organization_id: Uuid,
    ) -> Result<Uuid, String> {
        let id = Uuid::from_u128(0x30);
        self.logos.lock().expect("logos").push(StoredLogo {
            id,
            content_type: content_type.to_owned(),
            bytes: content,
            organization_id,
        });
        Ok(id)
    }
}

#[async_trait::async_trait]
impl TempfileStore for Store {
    async fn put_tempfile(
        &self,
        content: Vec<u8>,
        content_type: &str,
        profile_id: Uuid,
        touched_at_ms: i64,
    ) -> Result<Uuid, String> {
        let id = Uuid::from_u128(0x32);
        self.tempfiles
            .lock()
            .expect("tempfiles")
            .push(StoredTempfile {
                id,
                content_type: content_type.to_owned(),
                bytes: content,
                profile_id,
                touched_at_ms,
            });
        Ok(id)
    }
}

#[async_trait::async_trait]
impl NitrateOrganizationStore for Store {
    async fn create_default_team(
        &self,
        profile_id: Uuid,
        features: &[String],
        now_ms: i64,
    ) -> Result<Uuid, Cause> {
        self.calls.lock().expect("calls").push(format!(
            "default-team:{profile_id}:{now_ms}:{}",
            features.join(",")
        ));
        Ok(TEAM)
    }

    async fn delete_team_external_invitations(
        &self,
        _team_id: Uuid,
        _emails: &[String],
    ) -> Result<(), Cause> {
        unimplemented!("not used by the management tests")
    }
}

fn app(air_gapped: bool) -> (Router, Arc<Store>) {
    app_with_shared_key(Some(SHARED_KEY), air_gapped)
}

fn app_with_shared_key(shared_key: Option<&str>, air_gapped: bool) -> (Router, Arc<Store>) {
    app_with_shared_key_and_quotes(shared_key, air_gapped, None)
}

fn app_with_shared_key_and_quotes(
    shared_key: Option<&str>,
    air_gapped: bool,
    quotes: Option<Arc<QuoteChecker>>,
) -> (Router, Arc<Store>) {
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
    let store = Arc::new(Store::new());
    ManagementCommands::new(
        Arc::new(Profiles),
        store.clone(),
        "http://penpot.example",
        flags(air_gapped),
    )
    .with_profile_settings(store.clone(), 4096)
    .with_organization(store.clone(), vec!["fdata/objects-map".to_owned()])
    .with_quotes(quotes)
    .with_logo_store(store.clone())
    .with_tempfile(store.clone())
    .with_clock(Arc::new(|| NOW))
    .register(&mut registry);

    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    let mut state = AppState::new(registry).with_resolver(Arc::new(resolver));
    if let Some(key) = shared_key {
        state = state.with_shared_key("admin-console", key);
    }
    (build_router(state), store)
}

fn request(
    method: Method,
    name: &str,
    shared_key: Option<&str>,
    cookie: Option<&str>,
    params: Option<Value>,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(format!("/api/management/methods/{name}"));
    if let Some(key) = shared_key {
        builder = builder.header("x-shared-key", format!("admin-console {key}"));
    }
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    match params {
        Some(params) => builder
            .header(header::CONTENT_TYPE, "application/transit+json")
            .body(Body::from(transit::encode(&params)))
            .expect("request"),
        None => builder.body(Body::empty()).expect("request"),
    }
}

fn get(name: &str, cookie: Option<&str>) -> Request<Body> {
    request(Method::GET, name, Some(SHARED_KEY), cookie, None)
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
        Request::builder()
            .method(Method::POST)
            .uri("/api/main/methods/login-with-password")
            .header(header::CONTENT_TYPE, "application/transit+json")
            .body(Body::from(transit::encode(&Value::map([
                (Value::kw("email"), Value::str(EMAIL)),
                (Value::kw("password"), Value::str(PASSWORD)),
            ]))))
            .expect("request"),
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

#[tokio::test]
async fn authenticate_returns_the_profile_summary_with_theme_and_lang() {
    let (router, _store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "authenticate",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(body.get_kw("id").and_then(Value::as_uuid), Some(PROFILE));
    assert_eq!(
        body.get_kw("name").and_then(Value::as_str),
        Some("Admin User")
    );
    assert_eq!(body.get_kw("email").and_then(Value::as_str), Some(EMAIL));
    assert_eq!(body.get_kw("theme").and_then(Value::as_str), Some("dark"));
    assert_eq!(body.get_kw("lang").and_then(Value::as_str), Some("en"));
    assert_eq!(body.get_kw("created-at"), Some(&Value::Instant(NOW)));
    assert_eq!(
        body.get_kw("photo-url").and_then(Value::as_str),
        Some(format!("http://penpot.example/assets/by-id/{PHOTO}").as_str())
    );
}

#[tokio::test]
async fn authenticate_requires_a_session() {
    let (router, _store) = app(false);
    let response = send(
        &router,
        request(
            Method::POST,
            "authenticate",
            Some(SHARED_KEY),
            None,
            Some(Value::map([])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(code(&body(response).await), Some("authentication-required"));
}

#[tokio::test]
async fn management_route_rejects_a_missing_or_wrong_shared_key() {
    let (router, _store) = app(false);
    let missing = send(
        &router,
        request(Method::GET, "get-air-gapped", None, None, None),
    )
    .await;
    assert_eq!(missing.status(), StatusCode::FORBIDDEN);

    let wrong = send(
        &router,
        request(Method::GET, "get-air-gapped", Some("nope"), None, None),
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn get_profile_by_id_reads_the_row_behind_the_shared_key() {
    let (router, _store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "get-profile-by-id",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([(Value::kw("id"), Value::Uuid(PROFILE))])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("name").and_then(Value::as_str),
        Some("Admin User")
    );
    assert!(body.get_kw("theme").is_none());
}

#[tokio::test]
async fn get_profile_by_email_reports_a_missing_profile() {
    let (router, _store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "get-profile-by-email",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([(
                Value::kw("email"),
                Value::str("missing@example.com"),
            )])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = body(response).await;
    assert_eq!(code(&body), Some("profile-not-found"));
}

#[tokio::test]
async fn get_air_gapped_reflects_the_flag() {
    let (on_app, _on_store) = app(true);
    let on = send(&on_app, get("get-air-gapped", None)).await;
    assert_eq!(on.status(), StatusCode::OK);
    assert_eq!(
        body(on).await.get_kw("air-gapped"),
        Some(&Value::Bool(true))
    );

    let (off_app, _off_store) = app(false);
    let off = send(&off_app, get("get-air-gapped", None)).await;
    assert_eq!(off.status(), StatusCode::OK);
    assert_eq!(
        body(off).await.get_kw("air-gapped"),
        Some(&Value::Bool(false))
    );
}

#[tokio::test]
async fn get_penpot_version_reports_the_release_fields() {
    let (router, _store) = app(false);
    let response = send(&router, get("get-penpot-version", None)).await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    let version = body.get_kw("version").expect("version map");
    for field in [
        "full",
        "branch",
        "base",
        "main",
        "major",
        "minor",
        "patch",
        "modifier",
        "commit",
        "commit-hash",
    ] {
        assert!(
            version.get_kw(field).is_some(),
            "missing version field {field}"
        );
    }
    assert!(version.get_kw("full").and_then(Value::as_str).is_some());
}

#[tokio::test]
async fn get_teams_summary_accepts_one_id() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "get-teams-summary",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([(Value::kw("ids"), Value::Uuid(TEAM))])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    let teams = body
        .get_kw("teams")
        .and_then(Value::items)
        .expect("teams list");
    assert_eq!(teams.len(), 1);
    assert_eq!(
        teams[0].get_kw("name").and_then(Value::as_str),
        Some("Design Team")
    );
    assert_eq!(teams[0].get_kw("is-default"), Some(&Value::Bool(false)));
    assert_eq!(body.get_kw("num-files"), Some(&Value::Integer(7)));
    assert_eq!(
        store.calls(),
        vec!["teams-summary:1".to_owned(), "files-count:1".to_owned()]
    );
}

#[tokio::test]
async fn get_teams_summary_with_an_empty_list_skips_the_store() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "get-teams-summary",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([(Value::kw("ids"), Value::List(Vec::new()))])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("teams")
            .and_then(Value::items)
            .map(|items| items.len()),
        Some(0)
    );
    assert_eq!(body.get_kw("num-files"), Some(&Value::Integer(0)));
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn get_teams_summary_requires_a_session() {
    let (router, _store) = app(false);
    let response = send(
        &router,
        request(
            Method::POST,
            "get-teams-summary",
            Some(SHARED_KEY),
            None,
            Some(Value::map([(Value::kw("ids"), Value::Uuid(TEAM))])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn get_managed_profiles_lists_the_callers_team_members() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "get-managed-profiles",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    let rows = body.items().expect("profile list");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].get_kw("email").and_then(Value::as_str),
        Some("other@example.com")
    );
    assert_eq!(store.calls(), vec![format!("managed:{PROFILE}")]);
}

#[tokio::test]
async fn get_organization_member_team_counts_is_public() {
    let (router, store) = app(false);
    let response = send(
        &router,
        request(
            Method::POST,
            "get-organization-member-team-counts",
            Some(SHARED_KEY),
            None,
            Some(Value::map([(
                Value::kw("team-ids"),
                Value::List(vec![Value::Uuid(TEAM)]),
            )])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    let rows = body.items().expect("count list");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get_kw("team-count"), Some(&Value::Integer(2)));
    assert_eq!(store.calls(), vec!["counts:1".to_owned()]);
}

fn invitation_params() -> Value {
    Value::map([
        (
            Value::kw("team-ids"),
            Value::List(vec![Value::Uuid(TEAM), Value::Uuid(OTHER_PROFILE)]),
        ),
        (
            Value::kw("member-ids"),
            Value::List(vec![Value::Uuid(PROFILE)]),
        ),
    ])
}

#[tokio::test]
async fn exists_non_member_invitations_returns_the_boolean() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "exists-organization-team-invitations-for-non-members",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(invitation_params()),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(body.get_kw("exists"), Some(&Value::Bool(true)));
    assert_eq!(
        store.calls(),
        vec!["emails:1".to_owned(), "exists:2:1".to_owned()]
    );
}

#[tokio::test]
async fn delete_non_member_invitations_returns_204() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "delete-organization-team-invitations-for-non-members",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(invitation_params()),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(store.calls(), vec!["delete-invitations:2:1".to_owned()]);
}

#[tokio::test]
async fn non_member_invitation_commands_require_uuid_vectors_and_a_session() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let bad = send(
        &router,
        request(
            Method::POST,
            "exists-organization-team-invitations-for-non-members",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([
                (Value::kw("team-ids"), Value::Uuid(TEAM)),
                (
                    Value::kw("member-ids"),
                    Value::List(vec![Value::Uuid(PROFILE)]),
                ),
            ])),
        ),
    )
    .await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    let anonymous = send(
        &router,
        request(
            Method::POST,
            "exists-organization-team-invitations-for-non-members",
            Some(SHARED_KEY),
            None,
            Some(invitation_params()),
        ),
    )
    .await;
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn update_profile_theme_returns_204_and_records_the_choice() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "update-profile-theme",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([(Value::kw("theme"), Value::str("system"))])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(store.calls(), vec![format!("theme:{PROFILE}:system")]);
}

#[tokio::test]
async fn update_profile_theme_rejects_an_unknown_value() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "update-profile-theme",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([(Value::kw("theme"), Value::str("neon"))])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn update_profile_props_merges_and_returns_the_filtered_map() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "update-profile-props",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(Value::map([(
                Value::kw("props"),
                Value::map([
                    (Value::kw("renderer"), Value::str("wasm")),
                    (Value::kw("v2-info-shown"), Value::Bool(true)),
                ]),
            )])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("renderer").and_then(Value::as_keyword),
        Some("wasm")
    );
    assert_eq!(body.get_kw("v2-info-shown"), Some(&Value::Bool(true)));
    assert!(body.get_kw("plugin/secret").is_none());
    assert_eq!(store.calls(), vec!["props:4096".to_owned()]);
}

#[tokio::test]
async fn update_profile_props_rejects_unknown_or_namespaced_keys() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    for props in [
        Value::map([(Value::kw("renderer"), Value::str("gpu"))]),
        Value::map([(Value::kw("plugin/secret"), Value::str("nope"))]),
    ] {
        let response = send(
            &router,
            request(
                Method::POST,
                "update-profile-props",
                Some(SHARED_KEY),
                Some(&cookie),
                Some(Value::map([(Value::kw("props"), props)])),
            ),
        )
        .await;

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn update_profile_props_requires_a_session() {
    let (router, _store) = app(false);
    let response = send(
        &router,
        request(
            Method::POST,
            "update-profile-props",
            Some(SHARED_KEY),
            None,
            Some(Value::map([(Value::kw("props"), Value::map([]))])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(code(&body(response).await), Some("authentication-required"));
}

#[tokio::test]
async fn notify_user_added_creates_the_default_team_without_a_session() {
    let (router, store) = app(false);
    let response = send(
        &router,
        request(
            Method::POST,
            "notify-user-added-to-organization",
            Some(SHARED_KEY),
            None,
            Some(Value::map([
                (Value::kw("profile-id"), Value::Uuid(PROFILE)),
                (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
                (Value::kw("role"), Value::str("owner")),
            ])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(body.get_kw("id").and_then(Value::as_uuid), Some(TEAM));
    assert_eq!(
        store.calls(),
        vec![format!("default-team:{PROFILE}:{NOW}:fdata/objects-map")]
    );
}

#[tokio::test]
async fn notify_user_added_checks_the_team_quota_before_creating() {
    let (router, store) = app_with_shared_key_and_quotes(
        Some(SHARED_KEY),
        false,
        Some(Arc::new(QuoteChecker::new(Arc::new(QuotaStore)))),
    );
    let response = send(
        &router,
        request(
            Method::POST,
            "notify-user-added-to-organization",
            Some(SHARED_KEY),
            None,
            Some(Value::map([
                (Value::kw("profile-id"), Value::Uuid(PROFILE)),
                (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
                (Value::kw("role"), Value::str("owner")),
            ])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("max-quote-reached"));
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn notify_user_added_rejects_a_blank_role() {
    let (router, store) = app(false);
    let response = send(
        &router,
        request(
            Method::POST,
            "notify-user-added-to-organization",
            Some(SHARED_KEY),
            None,
            Some(Value::map([
                (Value::kw("profile-id"), Value::Uuid(PROFILE)),
                (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
                (Value::kw("role"), Value::str("   ")),
            ])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn notify_user_added_requires_the_closed_schema() {
    let (router, store) = app(false);
    let response = send(
        &router,
        request(
            Method::POST,
            "notify-user-added-to-organization",
            Some(SHARED_KEY),
            None,
            Some(Value::map([
                (Value::kw("profile-id"), Value::Uuid(PROFILE)),
                (Value::kw("role"), Value::str("owner")),
            ])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(store.calls().is_empty());
}

struct MissingProfiles;

#[async_trait::async_trait]
impl ProfileStore for MissingProfiles {
    async fn find_by_email(&self, _email: &str) -> Result<Option<AuthProfile>, Cause> {
        Ok(None)
    }

    async fn read(&self, _id: Uuid) -> Result<Option<AuthProfile>, Cause> {
        Ok(None)
    }
}

struct FixedIdentity;

#[async_trait::async_trait]
impl SessionResolver for FixedIdentity {
    async fn resolve(
        &self,
        _headers: &axum::http::HeaderMap,
        _session_id: Option<Uuid>,
    ) -> Result<Identity, Cause> {
        Ok(Identity::default().with_profile(PROFILE, AuthType::Session))
    }
}

#[tokio::test]
async fn authenticate_reports_object_not_found_for_a_missing_profile() {
    let mut registry = Registry::new();
    ManagementCommands::new(
        Arc::new(MissingProfiles),
        Arc::new(Store::new()),
        "http://penpot.example",
        flags(false),
    )
    .register(&mut registry);
    let state = AppState::new(registry)
        .with_resolver(Arc::new(FixedIdentity))
        .with_shared_key("admin-console", SHARED_KEY);
    let router = build_router(state);

    let response = send(
        &router,
        request(
            Method::POST,
            "authenticate",
            Some(SHARED_KEY),
            None,
            Some(Value::map([])),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

fn logo_params(mtype: &str, previous: Option<Uuid>) -> Value {
    let bytes = vec![0x89, 0x50, 0x4e, 0x47];
    let mut fields = vec![
        (
            Value::kw("content"),
            Value::map([
                (Value::kw("filename"), Value::str("logo.png")),
                (
                    Value::kw("size"),
                    Value::Integer(i64::try_from(bytes.len()).expect("size")),
                ),
                (Value::kw("mtype"), Value::str(mtype)),
                (Value::kw("path"), Value::Binary(bytes)),
            ]),
        ),
        (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
    ];
    if let Some(previous) = previous {
        fields.push((Value::kw("previous-id"), Value::Uuid(previous)));
    }
    Value::map(fields)
}

#[tokio::test]
async fn upload_organization_logo_touches_the_previous_and_stores_the_image() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let previous = Uuid::from_u128(0x31);
    let response = send(
        &router,
        request(
            Method::POST,
            "upload-organization-logo",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(logo_params("image/png", Some(previous))),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(data.get_kw("id"), Some(&Value::Uuid(Uuid::from_u128(0x30))));
    assert_eq!(store.calls(), vec![format!("touch:{previous}")]);
    let logos = store.logos.lock().expect("logos");
    assert_eq!(logos.len(), 1);
    assert_eq!(logos[0].id, Uuid::from_u128(0x30));
    assert_eq!(logos[0].content_type, "image/png");
    assert_eq!(logos[0].bytes, vec![0x89, 0x50, 0x4e, 0x47]);
    assert_eq!(logos[0].organization_id, ORGANIZATION);
}

#[tokio::test]
async fn upload_organization_logo_rejects_a_non_image_type() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "upload-organization-logo",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(logo_params("text/plain", None)),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("media-type-not-allowed"));
    assert!(store.calls().is_empty());
    assert!(store.logos.lock().expect("logos").is_empty());
}

#[tokio::test]
async fn upload_organization_logo_requires_a_session() {
    let (router, store) = app(false);
    let response = send(
        &router,
        request(
            Method::POST,
            "upload-organization-logo",
            Some(SHARED_KEY),
            None,
            Some(logo_params("image/png", None)),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(store.logos.lock().expect("logos").is_empty());
}

fn tempfile_params(mtype: &str) -> Value {
    let bytes = vec![0x50, 0x4b, 0x03, 0x04];
    Value::map([(
        Value::kw("content"),
        Value::map([
            (Value::kw("filename"), Value::str("export.zip")),
            (
                Value::kw("size"),
                Value::Integer(i64::try_from(bytes.len()).expect("size")),
            ),
            (Value::kw("mtype"), Value::str(mtype)),
            (Value::kw("path"), Value::Binary(bytes)),
        ]),
    )])
}

#[tokio::test]
async fn upload_tempfile_stores_the_upload_for_ten_minutes() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "upload-tempfile",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(tempfile_params("application/zip")),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(data.get_kw("id"), Some(&Value::Uuid(Uuid::from_u128(0x32))));
    assert_eq!(
        data.get_kw("uri").and_then(Value::as_str),
        Some("http://penpot.example/assets/by-id/00000000-0000-0000-0000-000000000032")
    );
    let tempfiles = store.tempfiles.lock().expect("tempfiles");
    assert_eq!(tempfiles.len(), 1);
    assert_eq!(tempfiles[0].id, Uuid::from_u128(0x32));
    assert_eq!(tempfiles[0].content_type, "application/zip");
    assert_eq!(tempfiles[0].bytes, vec![0x50, 0x4b, 0x03, 0x04]);
    assert_eq!(tempfiles[0].profile_id, PROFILE);
    assert_eq!(tempfiles[0].touched_at_ms, NOW + 10 * 60 * 1000);
}

#[tokio::test]
async fn upload_tempfile_rejects_a_foreign_media_type() {
    let (router, store) = app(false);
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        request(
            Method::POST,
            "upload-tempfile",
            Some(SHARED_KEY),
            Some(&cookie),
            Some(tempfile_params("text/plain")),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("media-type-not-allowed"));
    assert!(store.tempfiles.lock().expect("tempfiles").is_empty());
}

#[tokio::test]
async fn upload_tempfile_requires_a_session() {
    let (router, store) = app(false);
    let response = send(
        &router,
        request(
            Method::POST,
            "upload-tempfile",
            Some(SHARED_KEY),
            None,
            Some(tempfile_params("application/zip")),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(store.tempfiles.lock().expect("tempfiles").is_empty());
}
