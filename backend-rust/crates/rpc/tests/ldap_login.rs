//! `login-with-ldap` through the real router.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::auth::{AuthProfile, CreatedSession, ProfileStore, SessionCreator, NO_PASSWORD};
use rpc::commands::invitations::EmailReports;
use rpc::commands::ldap_login::{LdapIdentity, LdapLoginCommands, LdapProvider};
use rpc::commands::registration::{InvitationTarget, NewProfile, RegistrationStore};
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "ldap-login-test-secret";
const EMAIL: &str = "ana@example.com";
const PASSWORD: &str = "secret";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);

fn profile() -> AuthProfile {
    AuthProfile {
        id: PROFILE,
        email: EMAIL.to_owned(),
        fullname: "Ana Example".to_owned(),
        password_hash: NO_PASSWORD.to_owned(),
        is_active: true,
        is_blocked: false,
        is_demo: false,
        is_muted: false,
        photo_id: None,
        lang: None,
        theme: None,
        auth_backend: Some("ldap".to_owned()),
        default_project_id: None,
        default_team_id: None,
        created_at_ms: NOW,
        modified_at_ms: NOW,
        props: Value::map([]),
    }
}

struct Profiles(Mutex<HashMap<String, AuthProfile>>);

#[async_trait::async_trait]
impl ProfileStore for Profiles {
    async fn find_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause> {
        Ok(self.0.lock().expect("profiles").get(email).cloned())
    }

    async fn read(&self, id: Uuid) -> Result<Option<AuthProfile>, Cause> {
        Ok(self
            .0
            .lock()
            .expect("profiles")
            .values()
            .find(|profile| profile.id == id)
            .cloned())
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

struct Directory {
    verdict: Option<LdapIdentity>,
    calls: Mutex<Vec<(String, String)>>,
}

#[async_trait::async_trait]
impl LdapProvider for Directory {
    async fn authenticate(
        &self,
        email: &str,
        password: &str,
    ) -> Result<Option<LdapIdentity>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push((email.to_owned(), password.to_owned()));
        Ok(self.verdict.clone())
    }
}

struct Registrations {
    created: Mutex<Vec<NewProfile>>,
    existing: Vec<String>,
}

#[async_trait::async_trait]
impl RegistrationStore for Registrations {
    async fn profile_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause> {
        Ok(self
            .existing
            .iter()
            .any(|candidate| candidate == email)
            .then(profile))
    }

    async fn email_reports(&self, _email: &str) -> Result<EmailReports, Cause> {
        Ok(EmailReports {
            bounce: false,
            complaint: false,
        })
    }

    async fn live_invitation(
        &self,
        _team_id: Uuid,
        _email: &str,
        _now_ms: i64,
    ) -> Result<bool, Cause> {
        Ok(false)
    }

    async fn create_profile(
        &self,
        mut profile: NewProfile,
        _invitation: Option<InvitationTarget>,
        _mail: Option<Value>,
        _queue: &str,
        _now_ms: i64,
    ) -> Result<AuthProfile, Cause> {
        profile.id = PROFILE;
        self.created.lock().expect("created").push(profile.clone());
        Ok(AuthProfile {
            id: PROFILE,
            email: profile.email,
            fullname: profile.fullname,
            password_hash: profile.password_hash,
            is_active: profile.is_active,
            is_blocked: false,
            is_demo: false,
            is_muted: false,
            photo_id: None,
            lang: None,
            theme: None,
            auth_backend: Some(profile.backend),
            default_project_id: None,
            default_team_id: None,
            created_at_ms: NOW,
            modified_at_ms: NOW,
            props: profile.props,
        })
    }

    async fn resend_verification(
        &self,
        _profile_id: Uuid,
        _mail: Value,
        _queue: &str,
        _now_ms: i64,
    ) -> Result<(), Cause> {
        Ok(())
    }
}

struct Harness {
    router: Router,
    directory: Arc<Directory>,
    registrations: Arc<Registrations>,
}

fn app(profiles: Vec<AuthProfile>, verdict: Option<LdapIdentity>) -> Harness {
    let mut map = HashMap::new();
    for profile in profiles {
        map.insert(profile.email.clone(), profile);
    }
    let existing: Vec<String> = map.keys().cloned().collect();
    let profiles = Arc::new(Profiles(Mutex::new(map)));
    let directory = Arc::new(Directory {
        verdict,
        calls: Mutex::new(Vec::new()),
    });
    let registrations = Arc::new(Registrations {
        created: Mutex::new(Vec::new()),
        existing,
    });
    let token = session::Token::new(SECRET).expect("token");
    let mut registry = Registry::new();
    LdapLoginCommands {
        profiles,
        sessions: Arc::new(NewSessions),
        token: token.clone(),
        cookie: session::CookiePolicy::default(),
        admins: BTreeSet::new(),
        lockout: None,
        registration: registrations.clone(),
        provider: Some(directory.clone()),
        queue: "default".to_owned(),
        version: "0.0".to_owned(),
    }
    .register(&mut registry);
    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    Harness {
        router: build_router(AppState::new(registry).with_resolver(Arc::new(resolver))),
        directory,
        registrations,
    }
}

fn post(params: Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/login-with-ldap")
        .header(header::CONTENT_TYPE, "application/transit+json")
        .body(Body::from(transit::encode(&params)))
        .expect("request")
}

fn params(email: &str, password: &str) -> Value {
    Value::map([
        (Value::kw("email"), Value::str(email)),
        (Value::kw("password"), Value::str(password)),
    ])
}

async fn body(response: Response<Body>) -> Value {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    transit::decode(std::str::from_utf8(&bytes).expect("utf-8")).expect("transit")
}

#[tokio::test]
async fn an_existing_profile_logs_in_with_the_directory_identity() {
    let harness = app(
        vec![profile()],
        Some(LdapIdentity {
            fullname: "Ana Example".to_owned(),
            email: EMAIL.to_owned(),
        }),
    );
    let response = harness
        .router
        .clone()
        .oneshot(post(params(EMAIL, PASSWORD)))
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers().contains_key(header::SET_COOKIE));
    let body = body(response).await;
    assert_eq!(body.get_kw("email").and_then(Value::as_str), Some(EMAIL));
    assert_eq!(harness.directory.calls.lock().expect("calls").len(), 1);
    assert!(harness
        .registrations
        .created
        .lock()
        .expect("created")
        .is_empty());
}

#[tokio::test]
async fn a_first_login_creates_an_ldap_profile() {
    let harness = app(
        Vec::new(),
        Some(LdapIdentity {
            fullname: "Ana Example".to_owned(),
            email: EMAIL.to_owned(),
        }),
    );
    let response = harness
        .router
        .clone()
        .oneshot(post(params(EMAIL, PASSWORD)))
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let created = harness.registrations.created.lock().expect("created");
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].backend, "ldap");
    assert!(created[0].is_active);
}

#[tokio::test]
async fn a_rejected_password_answers_wrong_credentials() {
    let harness = app(vec![profile()], None);
    let response = harness
        .router
        .clone()
        .oneshot(post(params(EMAIL, "nope")))
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("wrong-credentials")
    );
}

#[tokio::test]
async fn an_unconfigured_provider_is_a_restriction() {
    let mut registry = Registry::new();
    let token = session::Token::new(SECRET).expect("token");
    LdapLoginCommands {
        profiles: Arc::new(Profiles(Mutex::new(HashMap::new()))),
        sessions: Arc::new(NewSessions),
        token: token.clone(),
        cookie: session::CookiePolicy::default(),
        admins: BTreeSet::new(),
        lockout: None,
        registration: Arc::new(Registrations {
            created: Mutex::new(Vec::new()),
            existing: Vec::new(),
        }),
        provider: None,
        queue: "default".to_owned(),
        version: "0.0".to_owned(),
    }
    .register(&mut registry);
    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    let router = build_router(AppState::new(registry).with_resolver(Arc::new(resolver)));
    let response = router
        .oneshot(post(params(EMAIL, PASSWORD)))
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("code").and_then(Value::as_keyword),
        Some("ldap-not-initialized")
    );
}

#[tokio::test]
async fn the_directory_address_decides_which_profile_logs_in() {
    // The typed address only feeds the lockout counter. The session must
    // follow the address the directory returned.
    let harness = app(
        vec![profile()],
        Some(LdapIdentity {
            fullname: "Ana Example".to_owned(),
            email: EMAIL.to_owned(),
        }),
    );
    let response = harness
        .router
        .clone()
        .oneshot(post(params("alias@example.com", PASSWORD)))
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(body.get_kw("email").and_then(Value::as_str), Some(EMAIL));
    assert!(harness
        .registrations
        .created
        .lock()
        .expect("created")
        .is_empty());
}

#[tokio::test]
async fn a_first_login_uses_the_create_profile_defaults() {
    let harness = app(
        Vec::new(),
        Some(LdapIdentity {
            fullname: "Ana Example".to_owned(),
            email: EMAIL.to_owned(),
        }),
    );
    let response = harness
        .router
        .clone()
        .oneshot(post(params(EMAIL, PASSWORD)))
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::OK);

    let created = harness.registrations.created.lock().expect("created");
    let props = created[0].props.clone();
    assert_eq!(created[0].password_hash, NO_PASSWORD);
    assert_eq!(props.get_kw("viewed-tutorial?"), Some(&Value::Bool(false)));
    assert_eq!(
        props.get_kw("release-notes-viewed").and_then(Value::as_str),
        Some("0.0")
    );
    assert_eq!(props.get_kw("onboarding-viewed"), None);
}
