//! Team webhook settings through the real router (M27).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::projects::RoleFlags;
use rpc::commands::webhooks::{
    NewWebhook, WebhookCommands, WebhookRow, WebhookSettingsStore, WebhookSummary,
    WebhookValidationError, WebhookValidator,
};
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use session::{SessionClaims, AUTHENTICATION_ISSUER, PENPOT_AUDIENCE};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "webhook-test-secret";
const PROFILE: Uuid = Uuid::from_u128(1);
const VIEWER: Uuid = Uuid::from_u128(2);
const SESSION: Uuid = Uuid::from_u128(3);
const VIEWER_SESSION: Uuid = Uuid::from_u128(4);
const TEAM: Uuid = Uuid::from_u128(10);
const OTHER_TEAM: Uuid = Uuid::from_u128(11);
const HOOK_A: Uuid = Uuid::from_u128(20);
const HOOK_B: Uuid = Uuid::from_u128(21);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Count(Uuid),
    List(Uuid),
    Get(Uuid),
    Create(NewWebhook),
    Update {
        id: Uuid,
        uri: String,
        mtype: String,
        is_active: bool,
    },
    Delete(Uuid),
}

struct Store {
    hooks: Mutex<Vec<WebhookRow>>,
    count: Mutex<Option<i64>>,
    calls: Mutex<Vec<Call>>,
}

impl Store {
    fn seeded() -> Self {
        Self {
            hooks: Mutex::new(vec![
                row(
                    HOOK_A,
                    TEAM,
                    "https://a.test/hook",
                    "application/json",
                    Some(true),
                    None,
                    Some(0),
                    Some(PROFILE),
                ),
                row(
                    HOOK_B,
                    TEAM,
                    "https://b.test/hook",
                    "application/transit+json",
                    Some(false),
                    Some("timeout"),
                    Some(2),
                    Some(VIEWER),
                ),
            ]),
            count: Mutex::new(None),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().expect("calls").clone()
    }

    fn set_count(&self, total: i64) {
        *self.count.lock().expect("count") = Some(total);
    }

    fn ids(&self, team_id: Uuid) -> Vec<Uuid> {
        self.hooks
            .lock()
            .expect("hooks")
            .iter()
            .filter(|row| row.team_id == team_id)
            .map(|row| row.id)
            .collect()
    }
}

fn row(
    id: Uuid,
    team_id: Uuid,
    uri: &str,
    mtype: &str,
    is_active: Option<bool>,
    error_code: Option<&str>,
    error_count: Option<i16>,
    profile_id: Option<Uuid>,
) -> WebhookRow {
    WebhookRow {
        id,
        team_id,
        uri: uri.to_owned(),
        mtype: mtype.to_owned(),
        is_active,
        error_code: error_code.map(str::to_owned),
        error_count,
        profile_id,
        secret_key: None,
        created_at_ms: NOW,
        updated_at_ms: NOW,
    }
}

#[async_trait::async_trait]
impl WebhookSettingsStore for Store {
    async fn count_for_team(&self, team_id: Uuid) -> Result<i64, Cause> {
        self.calls.lock().expect("calls").push(Call::Count(team_id));
        if let Some(total) = *self.count.lock().expect("count") {
            return Ok(total);
        }
        Ok(i64::try_from(self.ids(team_id).len()).expect("count"))
    }

    async fn webhooks_for_team(&self, team_id: Uuid) -> Result<Vec<WebhookSummary>, Cause> {
        self.calls.lock().expect("calls").push(Call::List(team_id));
        let mut rows = self
            .hooks
            .lock()
            .expect("hooks")
            .iter()
            .filter(|row| row.team_id == team_id)
            .map(|row| WebhookSummary {
                id: row.id,
                uri: row.uri.clone(),
                mtype: row.mtype.clone(),
                is_active: row.is_active,
                error_code: row.error_code.clone(),
                error_count: row.error_count,
                profile_id: row.profile_id,
            })
            .collect::<Vec<_>>();
        rows.sort_by(|left, right| left.uri.cmp(&right.uri));
        Ok(rows)
    }

    async fn webhook(&self, id: Uuid) -> Result<Option<WebhookRow>, Cause> {
        self.calls.lock().expect("calls").push(Call::Get(id));
        Ok(self
            .hooks
            .lock()
            .expect("hooks")
            .iter()
            .find(|row| row.id == id)
            .cloned())
    }

    async fn create_webhook(&self, webhook: NewWebhook) -> Result<WebhookRow, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::Create(webhook.clone()));
        let created = row(
            webhook.id,
            webhook.team_id,
            &webhook.uri,
            &webhook.mtype,
            webhook.is_active,
            None,
            Some(0),
            Some(webhook.profile_id),
        );
        self.hooks.lock().expect("hooks").push(created.clone());
        Ok(created)
    }

    async fn update_webhook(
        &self,
        id: Uuid,
        uri: &str,
        mtype: &str,
        is_active: bool,
    ) -> Result<Option<WebhookRow>, Cause> {
        self.calls.lock().expect("calls").push(Call::Update {
            id,
            uri: uri.to_owned(),
            mtype: mtype.to_owned(),
            is_active,
        });
        let mut hooks = self.hooks.lock().expect("hooks");
        let Some(row) = hooks.iter_mut().find(|row| row.id == id) else {
            return Ok(None);
        };
        uri.clone_into(&mut row.uri);
        mtype.clone_into(&mut row.mtype);
        row.is_active = Some(is_active);
        row.error_code = None;
        row.error_count = Some(0);
        Ok(Some(row.clone()))
    }

    async fn delete_webhook(&self, id: Uuid) -> Result<bool, Cause> {
        self.calls.lock().expect("calls").push(Call::Delete(id));
        let mut hooks = self.hooks.lock().expect("hooks");
        let before = hooks.len();
        hooks.retain(|row| row.id != id);
        Ok(hooks.len() != before)
    }
}

struct Permissions {
    roles: HashMap<(Uuid, Uuid), RoleFlags>,
}

impl Permissions {
    fn seeded() -> Self {
        Self {
            roles: HashMap::from([
                (
                    (PROFILE, TEAM),
                    RoleFlags {
                        is_owner: true,
                        is_admin: false,
                        can_edit: false,
                    },
                ),
                (
                    (VIEWER, TEAM),
                    RoleFlags {
                        is_owner: false,
                        is_admin: false,
                        can_edit: false,
                    },
                ),
            ]),
        }
    }
}

#[async_trait::async_trait]
impl rpc::commands::webhooks::WebhookPermissions for Permissions {
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        Ok(self.roles.get(&(profile_id, team_id)).copied())
    }
}

struct Validator {
    results: Mutex<Vec<Result<(), WebhookValidationError>>>,
    calls: Mutex<Vec<String>>,
}

impl Validator {
    fn accepting() -> Self {
        Self {
            results: Mutex::new(Vec::new()),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn refusing(result: WebhookValidationError) -> Self {
        Self {
            results: Mutex::new(vec![Err(result)]),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("calls").clone()
    }
}

#[async_trait::async_trait]
impl WebhookValidator for Validator {
    async fn validate(&self, uri: &str) -> Result<(), WebhookValidationError> {
        self.calls.lock().expect("calls").push(uri.to_owned());
        let mut results = self.results.lock().expect("results");
        if results.is_empty() {
            Ok(())
        } else {
            results.remove(0)
        }
    }
}

struct Sessions;

#[async_trait::async_trait]
impl SessionStore for Sessions {
    async fn read_session(&self, id: Uuid) -> Result<Option<SessionRecord>, Cause> {
        let profile_id = match id {
            SESSION => PROFILE,
            VIEWER_SESSION => VIEWER,
            _ => return Ok(None),
        };
        Ok(Some(SessionRecord {
            id,
            profile_id,
            modified_at_ms: NOW,
        }))
    }
}

fn app(validator: Arc<Validator>) -> (Router, Arc<Store>) {
    let mut registry = Registry::new();
    let store = Arc::new(Store::seeded());
    let permissions = Arc::new(Permissions::seeded());
    let token = session::Token::new(SECRET).expect("token");
    WebhookCommands::new(store.clone(), permissions, validator).register(&mut registry);

    let resolver = TokenResolver::new(token, Arc::new(Sessions))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    (
        build_router(AppState::new(registry).with_resolver(Arc::new(resolver))),
        store,
    )
}

fn cookie_for(profile_id: Uuid) -> String {
    let token = session::Token::new(SECRET).expect("token");
    let sid = if profile_id == VIEWER {
        VIEWER_SESSION
    } else {
        SESSION
    };
    let claims = SessionClaims {
        iss: Some(AUTHENTICATION_ISSUER.to_owned()),
        aud: Some(PENPOT_AUDIENCE.to_owned()),
        sid: Some(sid),
        iat_ms: Some(NOW),
        uid: Some(profile_id),
        ..SessionClaims::default()
    };
    format!(
        "auth-token={}",
        token.encode_at(&claims, NOW).expect("session token")
    )
}

fn get(uri: &str, cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::builder().method(Method::GET).uri(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::empty()).expect("request")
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
    let text = std::str::from_utf8(&bytes).expect("utf-8");
    transit::decode(text).unwrap_or_else(|error| panic!("bad transit `{text}`: {error}"))
}

fn keyword(value: &Value, key: &str) -> Option<String> {
    value
        .get_kw(key)
        .and_then(Value::as_keyword)
        .map(str::to_owned)
}

fn create_params(team_id: Uuid, is_active: bool) -> Value {
    Value::map([
        (Value::kw("team-id"), Value::Uuid(team_id)),
        (Value::kw("uri"), Value::str("https://c.test/hook")),
        (Value::kw("mtype"), Value::str("application/json")),
        (Value::kw("is-active"), Value::Bool(is_active)),
    ])
}

#[tokio::test]
async fn a_viewer_lists_every_webhook_column() {
    let (router, store) = app(Arc::new(Validator::accepting()));
    let response = send(
        &router,
        get(
            &format!("/api/main/methods/get-webhooks?team-id={TEAM}"),
            Some(&cookie_for(VIEWER)),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let rows = body(response).await;
    let rows = rows.items().expect("vector");
    assert_eq!(rows.len(), 2);

    let first = rows[0].as_map().expect("first row");
    assert_eq!(first.get_kw("id").and_then(Value::as_uuid), Some(HOOK_A));
    assert_eq!(
        first.get_kw("uri"),
        Some(&Value::Uri("https://a.test/hook".to_owned()))
    );
    assert_eq!(
        first.get_kw("mtype").and_then(Value::as_str),
        Some("application/json")
    );
    assert_eq!(first.get_kw("is-active"), Some(&Value::Bool(true)));
    assert_eq!(first.get_kw("error-code"), Some(&Value::Nil));
    assert_eq!(first.get_kw("error-count"), Some(&Value::Integer(0)));
    assert_eq!(
        first.get_kw("profile-id").and_then(Value::as_uuid),
        Some(PROFILE)
    );

    let second = rows[1].as_map().expect("second row");
    assert_eq!(second.get_kw("is-active"), Some(&Value::Bool(false)));
    assert_eq!(
        second.get_kw("error-code").and_then(Value::as_str),
        Some("timeout")
    );
    assert_eq!(second.get_kw("error-count"), Some(&Value::Integer(2)));
    assert_eq!(store.calls(), vec![Call::List(TEAM)]);
}

#[tokio::test]
async fn a_non_member_gets_not_found() {
    let (router, _store) = app(Arc::new(Validator::accepting()));
    let response = send(
        &router,
        get(
            &format!("/api/main/methods/get-webhooks?team-id={OTHER_TEAM}"),
            Some(&cookie_for(PROFILE)),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let error = body(response).await;
    assert_eq!(keyword(&error, "type").as_deref(), Some("not-found"));
    assert_eq!(keyword(&error, "code").as_deref(), Some("object-not-found"));
}

#[tokio::test]
async fn create_checks_permissions_quota_then_probes_and_inserts() {
    let validator = Arc::new(Validator::accepting());
    let (router, store) = app(validator.clone());
    let response = send(
        &router,
        post(
            "/api/main/methods/create-webhook",
            Some(&cookie_for(PROFILE)),
            create_params(TEAM, true),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let created = body(response).await;
    assert_eq!(
        created.get_kw("team-id").and_then(Value::as_uuid),
        Some(TEAM)
    );
    assert_eq!(
        created.get_kw("uri"),
        Some(&Value::Uri("https://c.test/hook".to_owned()))
    );
    assert_eq!(created.get_kw("is-active"), Some(&Value::Bool(true)));
    assert_eq!(
        created.get_kw("profile-id").and_then(Value::as_uuid),
        Some(PROFILE)
    );
    assert_eq!(created.get_kw("created-at"), Some(&Value::Instant(NOW)));
    assert_eq!(created.get_kw("secret-key"), Some(&Value::Nil));

    let calls = store.calls();
    assert_eq!(calls[0], Call::Count(TEAM));
    let Call::Create(input) = &calls[1] else {
        panic!("expected a create call, got {calls:?}");
    };
    assert_eq!(input.team_id, TEAM);
    assert_eq!(input.profile_id, PROFILE);
    assert_eq!(input.is_active, Some(true));
    assert_eq!(validator.calls(), vec!["https://c.test/hook".to_owned()]);
}

#[tokio::test]
async fn a_viewer_cannot_create_a_webhook() {
    let validator = Arc::new(Validator::accepting());
    let (router, store) = app(validator.clone());
    let response = send(
        &router,
        post(
            "/api/main/methods/create-webhook",
            Some(&cookie_for(VIEWER)),
            create_params(TEAM, true),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(store.calls().is_empty());
    assert!(validator.calls().is_empty());
}

#[tokio::test]
async fn the_quota_is_checked_before_the_probe() {
    let validator = Arc::new(Validator::accepting());
    let (router, store) = app(validator.clone());
    store.set_count(8);
    let response = send(
        &router,
        post(
            "/api/main/methods/create-webhook",
            Some(&cookie_for(PROFILE)),
            create_params(TEAM, true),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(keyword(&error, "type").as_deref(), Some("restriction"));
    assert_eq!(
        keyword(&error, "code").as_deref(),
        Some("webhooks-quote-reached")
    );
    assert_eq!(
        error.get_kw("hint").and_then(Value::as_str),
        Some("can't create more than 8 webhooks per team")
    );
    assert!(validator.calls().is_empty());
    assert!(!store
        .calls()
        .iter()
        .any(|call| matches!(call, Call::Create(_))));
}

#[tokio::test]
async fn an_unknown_mtype_is_rejected() {
    let validator = Arc::new(Validator::accepting());
    let (router, _store) = app(validator.clone());
    let response = send(
        &router,
        post(
            "/api/main/methods/create-webhook",
            Some(&cookie_for(PROFILE)),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("uri"), Value::str("https://c.test/hook")),
                (Value::kw("mtype"), Value::str("text/plain")),
                (Value::kw("is-active"), Value::Bool(true)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(
        keyword(&error, "code").as_deref(),
        Some("params-validation")
    );
    assert!(validator.calls().is_empty());
}

#[tokio::test]
async fn an_unexpected_status_becomes_a_webhook_validation_hint() {
    let (router, _store) = app(Arc::new(Validator::refusing(
        WebhookValidationError::UnexpectedStatus(302),
    )));
    let response = send(
        &router,
        post(
            "/api/main/methods/create-webhook",
            Some(&cookie_for(PROFILE)),
            create_params(TEAM, true),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(keyword(&error, "type").as_deref(), Some("validation"));
    assert_eq!(
        keyword(&error, "code").as_deref(),
        Some("webhook-validation")
    );
    assert_eq!(
        error.get_kw("hint").and_then(Value::as_str),
        Some("unexpected-status:302")
    );
}

#[tokio::test]
async fn a_transport_hint_keeps_the_uri() {
    let (router, _store) = app(Arc::new(Validator::refusing(
        WebhookValidationError::Transport(Some("timeout".to_owned())),
    )));
    let response = send(
        &router,
        post(
            "/api/main/methods/create-webhook",
            Some(&cookie_for(PROFILE)),
            create_params(TEAM, true),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(
        error.get_kw("hint").and_then(Value::as_str),
        Some("timeout")
    );
    assert_eq!(
        error.get_kw("webhook-uri").and_then(Value::as_str),
        Some("https://c.test/hook")
    );
}

#[tokio::test]
async fn an_unclassified_transport_failure_is_internal() {
    let (router, _store) = app(Arc::new(Validator::refusing(
        WebhookValidationError::Transport(None),
    )));
    let response = send(
        &router,
        post(
            "/api/main/methods/create-webhook",
            Some(&cookie_for(PROFILE)),
            create_params(TEAM, true),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let error = body(response).await;
    assert_eq!(keyword(&error, "type").as_deref(), Some("server-error"));
    assert_eq!(
        keyword(&error, "code").as_deref(),
        Some("webhook-validation")
    );
}

#[tokio::test]
async fn update_skips_the_probe_when_the_uri_is_unchanged() {
    let validator = Arc::new(Validator::accepting());
    let (router, store) = app(validator.clone());
    let response = send(
        &router,
        post(
            "/api/main/methods/update-webhook",
            Some(&cookie_for(PROFILE)),
            Value::map([
                (Value::kw("id"), Value::Uuid(HOOK_A)),
                (Value::kw("uri"), Value::str("https://a.test/hook")),
                (Value::kw("mtype"), Value::str("application/transit+json")),
                (Value::kw("is-active"), Value::Bool(true)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = body(response).await;
    assert_eq!(
        updated.get_kw("mtype").and_then(Value::as_str),
        Some("application/transit+json")
    );
    assert!(validator.calls().is_empty());
    assert!(store
        .calls()
        .iter()
        .any(|call| matches!(call, Call::Update { id, .. } if *id == HOOK_A)));
}

#[tokio::test]
async fn update_probes_a_changed_uri_and_clears_errors() {
    let validator = Arc::new(Validator::accepting());
    let (router, _store) = app(validator.clone());
    let response = send(
        &router,
        post(
            "/api/main/methods/update-webhook",
            Some(&cookie_for(PROFILE)),
            Value::map([
                (Value::kw("id"), Value::Uuid(HOOK_B)),
                (Value::kw("uri"), Value::str("https://c.test/hook")),
                (Value::kw("mtype"), Value::str("application/json")),
                (Value::kw("is-active"), Value::Bool(true)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = body(response).await;
    assert_eq!(
        updated.get_kw("uri"),
        Some(&Value::Uri("https://c.test/hook".to_owned()))
    );
    assert_eq!(updated.get_kw("error-code"), Some(&Value::Nil));
    assert_eq!(updated.get_kw("error-count"), Some(&Value::Integer(0)));
    assert_eq!(validator.calls(), vec!["https://c.test/hook".to_owned()]);
}

#[tokio::test]
async fn a_viewer_cannot_update_a_webhook() {
    let validator = Arc::new(Validator::accepting());
    let (router, store) = app(validator.clone());
    let response = send(
        &router,
        post(
            "/api/main/methods/update-webhook",
            Some(&cookie_for(VIEWER)),
            Value::map([
                (Value::kw("id"), Value::Uuid(HOOK_A)),
                (Value::kw("uri"), Value::str("https://a.test/hook")),
                (Value::kw("mtype"), Value::str("application/json")),
                (Value::kw("is-active"), Value::Bool(false)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(validator.calls().is_empty());
    assert!(!store
        .calls()
        .iter()
        .any(|call| matches!(call, Call::Update { .. })));
}

#[tokio::test]
async fn update_requires_is_active() {
    let (router, _store) = app(Arc::new(Validator::accepting()));
    let response = send(
        &router,
        post(
            "/api/main/methods/update-webhook",
            Some(&cookie_for(PROFILE)),
            Value::map([
                (Value::kw("id"), Value::Uuid(HOOK_A)),
                (Value::kw("uri"), Value::str("https://a.test/hook")),
                (Value::kw("mtype"), Value::str("application/json")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(
        keyword(&error, "code").as_deref(),
        Some("params-validation")
    );
}

#[tokio::test]
async fn delete_removes_the_hook_and_answers_204() {
    let (router, store) = app(Arc::new(Validator::accepting()));
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-webhook",
            Some(&cookie_for(PROFILE)),
            Value::map([(Value::kw("id"), Value::Uuid(HOOK_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(store.ids(TEAM), vec![HOOK_B]);
    assert!(store
        .calls()
        .iter()
        .any(|call| matches!(call, Call::Delete(id) if *id == HOOK_A)));
}

#[tokio::test]
async fn a_viewer_cannot_delete_a_webhook() {
    let (router, store) = app(Arc::new(Validator::accepting()));
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-webhook",
            Some(&cookie_for(VIEWER)),
            Value::map([(Value::kw("id"), Value::Uuid(HOOK_A))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(store.ids(TEAM).contains(&HOOK_A));
    assert!(!store
        .calls()
        .iter()
        .any(|call| matches!(call, Call::Delete(_))));
}

#[tokio::test]
async fn an_unauthenticated_request_is_rejected() {
    let (router, _store) = app(Arc::new(Validator::accepting()));
    let response = send(
        &router,
        get(
            &format!("/api/main/methods/get-webhooks?team-id={TEAM}"),
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let error = body(response).await;
    assert_eq!(
        keyword(&error, "code").as_deref(),
        Some("authentication-required")
    );
}
