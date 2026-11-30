//! Profile plugin registry commands through the real router (M98).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator, NO_PASSWORD,
};
use rpc::commands::plugins::{
    add_plugin_to_props, remove_plugin_from_props, PluginCommands, PluginRegistryStore, MAX_PLUGINS,
};
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "plugins-test-secret";
const EMAIL: &str = "user@example.com";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const LIMIT: usize = 1 << 20;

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

fn profile() -> AuthProfile {
    AuthProfile {
        id: PROFILE,
        email: EMAIL.to_owned(),
        fullname: "Test User".to_owned(),
        password_hash: NO_PASSWORD.to_owned(),
        is_active: true,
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
        modified_at_ms: NOW,
        props: Value::map([]),
    }
}

struct RegistryState {
    props: Value,
    writes: usize,
}

struct Plugins {
    state: Mutex<RegistryState>,
}

impl Plugins {
    fn new() -> Self {
        Self {
            state: Mutex::new(RegistryState {
                props: Value::map([]),
                writes: 0,
            }),
        }
    }

    fn writes(&self) -> usize {
        self.state.lock().expect("state").writes
    }

    fn props(&self) -> Value {
        self.state.lock().expect("state").props.clone()
    }
}

#[async_trait::async_trait]
impl PluginRegistryStore for Plugins {
    async fn add_plugin(
        &self,
        profile_id: Uuid,
        plugin: &Value,
        max_size: usize,
    ) -> Result<Value, Cause> {
        assert_eq!(profile_id, PROFILE);
        let mut state = self.state.lock().expect("state");
        let next = add_plugin_to_props(&state.props, plugin, max_size)?;
        state.props = next;
        state.writes += 1;
        Ok(plugin.clone())
    }

    async fn remove_plugin(
        &self,
        profile_id: Uuid,
        plugin_id: Uuid,
        max_size: usize,
    ) -> Result<bool, Cause> {
        assert_eq!(profile_id, PROFILE);
        let mut state = self.state.lock().expect("state");
        let (next, changed) = remove_plugin_from_props(&state.props, plugin_id, max_size)?;
        if changed {
            state.props = next;
            state.writes += 1;
        }
        Ok(changed)
    }
}

fn app(max_size: usize) -> (Router, Arc<Plugins>) {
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
    let plugins = Arc::new(Plugins::new());
    PluginCommands::new(plugins.clone(), max_size).register(&mut registry);
    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    (
        build_router(AppState::new(registry).with_resolver(Arc::new(resolver))),
        plugins,
    )
}

fn cookie() -> String {
    let token = session::Token::new(SECRET).expect("token");
    let claims = session::SessionClaims {
        iss: Some(session::AUTHENTICATION_ISSUER.to_owned()),
        aud: Some(session::PENPOT_AUDIENCE.to_owned()),
        sid: Some(SESSION),
        iat_ms: Some(NOW),
        uid: Some(PROFILE),
        ..session::SessionClaims::default()
    };
    format!(
        "auth-token={}",
        token.encode_at(&claims, NOW).expect("session token")
    )
}

fn plugin(id: &str) -> Value {
    Value::map([
        (Value::kw("plugin-id"), Value::str(id)),
        (Value::kw("version"), Value::Integer(1)),
        (Value::kw("name"), Value::str("Test plugin")),
        (Value::kw("description"), Value::str("Adds a test action.")),
        (Value::kw("host"), Value::str("https://plugins.example")),
        (Value::kw("code"), Value::str("plugin.js")),
        (Value::kw("icon"), Value::str("icon.svg")),
        (
            Value::kw("permissions"),
            Value::Set(
                [Value::str("content:read"), Value::str("library:write")]
                    .into_iter()
                    .collect(),
            ),
        ),
    ])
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
    if bytes.is_empty() {
        return Value::Nil;
    }
    let text = std::str::from_utf8(&bytes).expect("utf-8");
    transit::decode(text).unwrap_or_else(|error| panic!("bad transit `{text}`: {error}"))
}

fn code(value: &Value) -> Option<&str> {
    value.get_kw("code").and_then(Value::as_keyword)
}

#[tokio::test]
async fn add_plugin_returns_the_registry_entry() {
    let (router, plugins) = app(LIMIT);
    let response = send(
        &router,
        post(
            "/api/main/methods/add-profile-plugin",
            Some(&cookie()),
            Value::map([(Value::kw("plugin"), plugin("plugin-a"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let entry = body(response).await;
    assert_eq!(
        entry.get_kw("plugin-id").and_then(Value::as_str),
        Some("plugin-a")
    );
    assert_eq!(entry.get_kw("version").and_then(Value::as_i64), Some(1));
    assert_eq!(plugins.writes(), 1);
    assert!(plugins.props().get_kw("plugins").is_some());
}

#[tokio::test]
async fn add_plugin_rejects_invalid_permissions_with_the_values() {
    let (router, plugins) = app(LIMIT);
    let mut invalid = plugin("plugin-a");
    let map = invalid.as_map().cloned().expect("map");
    let mut entries = map.into_entries();
    for (key, value) in &mut entries {
        if key.as_keyword() == Some("permissions") {
            *value = Value::Set(
                [Value::str("content:read"), Value::str("content:admin")]
                    .into_iter()
                    .collect(),
            );
        }
    }
    invalid = Value::Map(entries.into_iter().collect());

    let response = send(
        &router,
        post(
            "/api/main/methods/add-profile-plugin",
            Some(&cookie()),
            Value::map([(Value::kw("plugin"), invalid)]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(code(&error), Some("invalid-plugin-permissions"));
    let rejected = error
        .get_kw("invalid-permissions")
        .and_then(Value::items)
        .expect("invalid permissions");
    assert_eq!(rejected, vec![&Value::str("content:admin")]);
    assert_eq!(plugins.writes(), 0);
}

#[tokio::test]
async fn plugin_registry_refuses_the_fifty_first_new_entry() {
    let (router, plugins) = app(LIMIT);
    for index in 0..MAX_PLUGINS {
        let response = send(
            &router,
            post(
                "/api/main/methods/add-profile-plugin",
                Some(&cookie()),
                Value::map([(Value::kw("plugin"), plugin(&format!("p{index}")))]),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
    }
    let response = send(
        &router,
        post(
            "/api/main/methods/add-profile-plugin",
            Some(&cookie()),
            Value::map([(Value::kw("plugin"), plugin("p50"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("too-many-plugins"));

    let response = send(
        &router,
        post(
            "/api/main/methods/add-profile-plugin",
            Some(&cookie()),
            Value::map([(Value::kw("plugin"), plugin("p0"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(plugins.writes(), MAX_PLUGINS + 1);
}

#[tokio::test]
async fn remove_plugin_deletes_both_registry_parts() {
    let (router, plugins) = app(LIMIT);
    let id = Uuid::from_u128(42);
    let response = send(
        &router,
        post(
            "/api/main/methods/add-profile-plugin",
            Some(&cookie()),
            Value::map([(Value::kw("plugin"), plugin(&id.to_string()))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = send(
        &router,
        post(
            "/api/main/methods/remove-profile-plugin",
            Some(&cookie()),
            Value::map([(Value::kw("plugin-id"), Value::Uuid(id))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let props = plugins.props();
    let registry = props.get_kw("plugins").expect("registry");
    assert!(registry
        .get_kw("ids")
        .and_then(Value::items)
        .is_some_and(|items| items.is_empty()));
    assert!(registry
        .get_kw("data")
        .and_then(Value::as_map)
        .is_some_and(transit::Map::is_empty));
}

#[tokio::test]
async fn remove_missing_plugin_does_not_write() {
    let (router, plugins) = app(LIMIT);
    let response = send(
        &router,
        post(
            "/api/main/methods/remove-profile-plugin",
            Some(&cookie()),
            Value::map([(Value::kw("plugin-id"), Value::Uuid(Uuid::from_u128(99)))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(plugins.writes(), 0);
}

#[tokio::test]
async fn plugin_add_reports_the_configured_props_limit() {
    let (router, plugins) = app(80);
    let response = send(
        &router,
        post(
            "/api/main/methods/add-profile-plugin",
            Some(&cookie()),
            Value::map([(Value::kw("plugin"), plugin("plugin-a"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("props-too-large"));
    assert_eq!(plugins.writes(), 0);
}

#[tokio::test]
async fn unauthenticated_plugin_writes_need_a_session() {
    let (router, plugins) = app(LIMIT);
    for (uri, params) in [
        (
            "/api/main/methods/add-profile-plugin",
            Value::map([(Value::kw("plugin"), plugin("plugin-a"))]),
        ),
        (
            "/api/main/methods/remove-profile-plugin",
            Value::map([(Value::kw("plugin-id"), Value::Uuid(Uuid::from_u128(42)))]),
        ),
    ] {
        let response = send(&router, post(uri, None, params)).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(
            code(&body(response).await),
            Some("authentication-required"),
            "{uri}"
        );
    }
    assert_eq!(plugins.writes(), 0);
}
