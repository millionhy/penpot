//! Access tokens and MCP keys through the real router (M26).

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::access_token::{
    AccessTokenCommands, AccessTokenRow, AccessTokenSettingsStore, NewAccessToken,
    ACCESS_TOKEN_ISSUER, MCP_TOKEN_ISSUER, MCP_TOKEN_TYPE,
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
const SECRET: &str = "access-token-test-secret";
const PROFILE: Uuid = Uuid::from_u128(1);
const OTHER_PROFILE: Uuid = Uuid::from_u128(2);
const SESSION: Uuid = Uuid::from_u128(3);
const PERSONAL: Uuid = Uuid::from_u128(10);
const MCP: Uuid = Uuid::from_u128(11);

#[derive(Debug, Clone, PartialEq)]
enum Call {
    List(Uuid),
    Create(NewAccessToken),
    Delete { profile_id: Uuid, id: Uuid },
}

struct Store {
    rows: Mutex<Vec<AccessTokenRow>>,
    calls: Mutex<Vec<Call>>,
}

impl Store {
    fn seeded() -> Self {
        let rows = vec![
            row(PERSONAL, PROFILE, "Personal", "personal-secret", None),
            row(MCP, PROFILE, "MCP key", "mcp-secret", Some(MCP_TOKEN_TYPE)),
            row(
                Uuid::from_u128(12),
                OTHER_PROFILE,
                "Other",
                "other-secret",
                None,
            ),
        ];
        Self {
            rows: Mutex::new(rows),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().expect("calls").clone()
    }

    fn rows(&self) -> Vec<AccessTokenRow> {
        self.rows.lock().expect("rows").clone()
    }
}

fn row(
    id: Uuid,
    profile_id: Uuid,
    name: &str,
    token: &str,
    token_type: Option<&str>,
) -> AccessTokenRow {
    AccessTokenRow {
        id,
        profile_id,
        name: name.to_owned(),
        token: token.to_owned(),
        token_type: token_type.map(str::to_owned),
        created_at_ms: NOW,
        updated_at_ms: NOW,
        expires_at_ms: None,
    }
}

#[async_trait::async_trait]
impl AccessTokenSettingsStore for Store {
    async fn list_tokens(&self, profile_id: Uuid) -> Result<Vec<AccessTokenRow>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::List(profile_id));
        Ok(self
            .rows
            .lock()
            .expect("rows")
            .iter()
            .filter(|row| row.profile_id == profile_id)
            .cloned()
            .collect())
    }

    async fn create_token(&self, token: NewAccessToken) -> Result<AccessTokenRow, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::Create(token.clone()));
        let created = AccessTokenRow {
            id: token.id,
            profile_id: token.profile_id,
            name: token.name.clone(),
            token: token.token.clone(),
            token_type: token.token_type.clone(),
            created_at_ms: token.created_at_ms,
            updated_at_ms: token.created_at_ms,
            expires_at_ms: token.expires_at_ms,
        };
        let mut rows = self.rows.lock().expect("rows");
        if token.token_type.as_deref() == Some(MCP_TOKEN_TYPE) {
            rows.retain(|row| {
                !(row.profile_id == token.profile_id
                    && row.id != token.id
                    && row.token_type.as_deref() == Some(MCP_TOKEN_TYPE))
            });
        }
        rows.push(created.clone());
        Ok(created)
    }

    async fn delete_token(&self, profile_id: Uuid, id: Uuid) -> Result<(), Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push(Call::Delete { profile_id, id });
        self.rows
            .lock()
            .expect("rows")
            .retain(|row| !(row.id == id && row.profile_id == profile_id));
        Ok(())
    }
}

struct Sessions;

#[async_trait::async_trait]
impl SessionStore for Sessions {
    async fn read_session(&self, id: Uuid) -> Result<Option<SessionRecord>, Cause> {
        Ok((id == SESSION).then_some(SessionRecord {
            id: SESSION,
            profile_id: PROFILE,
            modified_at_ms: NOW,
        }))
    }
}

fn app() -> (Router, Arc<Store>) {
    let mut registry = Registry::new();
    let store = Arc::new(Store::seeded());
    let token = session::Token::new(SECRET).expect("token");
    AccessTokenCommands::new(store.clone(), token.clone())
        .with_clock(Arc::new(|| NOW))
        .register(&mut registry);

    let resolver = TokenResolver::new(token, Arc::new(Sessions))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    (
        build_router(AppState::new(registry).with_resolver(Arc::new(resolver))),
        store,
    )
}

fn cookie() -> String {
    let token = session::Token::new(SECRET).expect("token");
    let claims = SessionClaims {
        iss: Some(AUTHENTICATION_ISSUER.to_owned()),
        aud: Some(PENPOT_AUDIENCE.to_owned()),
        sid: Some(SESSION),
        iat_ms: Some(NOW),
        uid: Some(PROFILE),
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

fn code(value: &Value) -> Option<&str> {
    value.get_kw("code").and_then(Value::as_keyword)
}

fn decode_claims(token: &str) -> session::Claims {
    session::Token::new(SECRET)
        .expect("token")
        .without_header()
        .verify(token, None, NOW)
        .expect("claims")
}

#[tokio::test]
async fn list_hides_personal_tokens_and_keeps_the_mcp_key() {
    let (router, store) = app();
    let response = send(
        &router,
        get("/api/main/methods/get-access-tokens", Some(&cookie())),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let rows = body(response).await;
    let rows = rows.items().expect("vector");
    assert_eq!(rows.len(), 2);

    let personal = rows[0].as_map().expect("personal row");
    assert_eq!(
        personal.get_kw("id").and_then(Value::as_uuid),
        Some(PERSONAL)
    );
    assert_eq!(
        personal.get_kw("type"),
        Some(&Value::Nil),
        "personal rows carry a nil type"
    );
    assert_eq!(
        personal.get_kw("token"),
        None,
        "personal tokens never come back from the list"
    );
    assert_eq!(personal.get_kw("perms"), None);

    let mcp = rows[1].as_map().expect("mcp row");
    assert_eq!(
        mcp.get_kw("type").and_then(Value::as_str),
        Some(MCP_TOKEN_TYPE)
    );
    assert_eq!(
        mcp.get_kw("token").and_then(Value::as_str),
        Some("mcp-secret")
    );
    assert_eq!(store.calls(), vec![Call::List(PROFILE)]);
}

#[tokio::test]
async fn create_returns_the_token_and_an_expiry() {
    let (router, store) = app();
    let response = send(
        &router,
        post(
            "/api/main/methods/create-access-token",
            Some(&cookie()),
            Value::map([
                (Value::kw("name"), Value::str("CI token")),
                (Value::kw("expiration"), Value::str("720h")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let created = body(response).await;
    let id = created.get_kw("id").and_then(Value::as_uuid).expect("id");
    assert_eq!(
        created.get_kw("profile-id").and_then(Value::as_uuid),
        Some(PROFILE)
    );
    assert_eq!(
        created.get_kw("name").and_then(Value::as_str),
        Some("CI token")
    );
    assert_eq!(created.get_kw("type"), Some(&Value::Nil));
    assert_eq!(
        created.get_kw("expires-at"),
        Some(&Value::Instant(NOW + 720 * 3_600_000))
    );
    let token = created
        .get_kw("token")
        .and_then(Value::as_str)
        .expect("token");

    let calls = store.calls();
    let Call::Create(input) = &calls[0] else {
        panic!("expected a create call, got {calls:?}");
    };
    assert_eq!(input.id, id);
    assert_eq!(input.profile_id, PROFILE);
    assert_eq!(input.name, "CI token");
    assert_eq!(input.token_type, None);
    assert_eq!(input.created_at_ms, NOW);
    assert_eq!(input.expires_at_ms, Some(NOW + 720 * 3_600_000));

    let claims = decode_claims(input.token.as_str());
    assert_eq!(claims.iss(), Some(ACCESS_TOKEN_ISSUER));
    assert_eq!(claims.uid(), Some(PROFILE));
    assert_eq!(claims.tid(), Some(id));
    assert_eq!(claims.iat_ms(), Some(NOW));
    assert_eq!(token, input.token);
}

#[tokio::test]
async fn create_without_expiration_never_expires() {
    let (router, _store) = app();
    let response = send(
        &router,
        post(
            "/api/main/methods/create-access-token",
            Some(&cookie()),
            Value::map([(Value::kw("name"), Value::str("Forever"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let created = body(response).await;
    assert_eq!(created.get_kw("expires-at"), Some(&Value::Nil));
}

#[tokio::test]
async fn an_mcp_key_replaces_the_previous_one() {
    let (router, store) = app();
    let response = send(
        &router,
        post(
            "/api/main/methods/create-access-token",
            Some(&cookie()),
            Value::map([
                (Value::kw("name"), Value::str("MCP key")),
                (Value::kw("type"), Value::str(MCP_TOKEN_TYPE)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let created = body(response).await;
    let id = created.get_kw("id").and_then(Value::as_uuid).expect("id");

    let calls = store.calls();
    let Call::Create(input) = &calls[0] else {
        panic!("expected a create call, got {calls:?}");
    };
    assert_eq!(input.token_type.as_deref(), Some(MCP_TOKEN_TYPE));
    let claims = decode_claims(&input.token);
    assert_eq!(claims.iss(), Some(MCP_TOKEN_ISSUER));

    let rows = store.rows();
    assert_eq!(rows.iter().filter(|row| row.id == MCP).count(), 0);
    let mcp = rows.iter().find(|row| row.id == id).expect("new mcp row");
    assert_eq!(mcp.token_type.as_deref(), Some(MCP_TOKEN_TYPE));
    assert!(rows.iter().any(|row| row.id == PERSONAL));
}

#[tokio::test]
async fn create_rejects_invalid_names_durations_and_types() {
    let (router, store) = app();
    let cookie = cookie();
    for params in [
        Value::map([(Value::kw("name"), Value::str(""))]),
        Value::map([(Value::kw("name"), Value::str("x".repeat(251)))]),
        Value::map([
            (Value::kw("name"), Value::str("Key")),
            (Value::kw("expiration"), Value::str("sometime")),
        ]),
        Value::map([
            (Value::kw("name"), Value::str("Key")),
            (Value::kw("type"), Value::Integer(1)),
        ]),
        Value::map([]),
    ] {
        let response = send(
            &router,
            post(
                "/api/main/methods/create-access-token",
                Some(&cookie),
                params,
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(code(&body(response).await), Some("params-validation"));
    }
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn delete_is_scoped_to_the_profile() {
    let (router, store) = app();
    let cookie = cookie();
    for id in [PERSONAL, Uuid::from_u128(12), Uuid::new_v4()] {
        let response = send(
            &router,
            post(
                "/api/main/methods/delete-access-token",
                Some(&cookie),
                Value::map([(Value::kw("id"), Value::Uuid(id))]),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    let rows = store.rows();
    assert_eq!(
        rows.iter().filter(|row| row.id == PERSONAL).count(),
        0,
        "the profile's own row is gone"
    );
    assert_eq!(
        rows.iter()
            .filter(|row| row.id == Uuid::from_u128(12))
            .count(),
        1,
        "another profile's row stays"
    );
    assert_eq!(rows.iter().filter(|row| row.id == MCP).count(), 1);
}

#[tokio::test]
async fn every_command_requires_a_session() {
    let (router, _store) = app();
    let requests = [
        get("/api/main/methods/get-access-tokens", None),
        get("/api/main/methods/get-current-mcp-token", None),
        post(
            "/api/main/methods/create-access-token",
            None,
            Value::map([(Value::kw("name"), Value::str("Key"))]),
        ),
        post(
            "/api/main/methods/delete-access-token",
            None,
            Value::map([(Value::kw("id"), Value::Uuid(PERSONAL))]),
        ),
    ];
    for request in requests {
        let response = send(&router, request).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn current_mcp_token_returns_the_mcp_key() {
    let (router, _store) = app();
    let response = send(
        &router,
        get("/api/main/methods/get-current-mcp-token", Some(&cookie())),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    let row = value.as_map().expect("map");
    assert_eq!(
        row.get_kw("token").and_then(Value::as_str),
        Some("mcp-secret")
    );
    assert_eq!(row.get_kw("expires-at"), Some(&Value::Nil));
    assert_eq!(
        row.get_kw("id"),
        None,
        "only the token and its expiry come back"
    );
}

#[tokio::test]
async fn current_mcp_token_skips_expired_keys() {
    let (router, store) = app();
    {
        let mut rows = store.rows.lock().expect("rows");
        rows.clear();
        let mut expired = row(
            Uuid::from_u128(20),
            PROFILE,
            "Old",
            "old-secret",
            Some(MCP_TOKEN_TYPE),
        );
        expired.expires_at_ms = Some(NOW - 1);
        let mut live = row(
            Uuid::from_u128(21),
            PROFILE,
            "Live",
            "live-secret",
            Some(MCP_TOKEN_TYPE),
        );
        live.expires_at_ms = Some(NOW + 1_000);
        rows.push(expired);
        rows.push(live);
    }

    let response = send(
        &router,
        get("/api/main/methods/get-current-mcp-token", Some(&cookie())),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    assert_eq!(
        value.get_kw("token").and_then(Value::as_str),
        Some("live-secret")
    );
    assert_eq!(
        value.get_kw("expires-at"),
        Some(&Value::Instant(NOW + 1_000))
    );
}

#[tokio::test]
async fn current_mcp_token_is_nil_without_an_mcp_key() {
    let (router, store) = app();
    {
        let mut rows = store.rows.lock().expect("rows");
        rows.retain(|row| row.token_type.is_none());
    }

    let response = send(
        &router,
        get("/api/main/methods/get-current-mcp-token", Some(&cookie())),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Nil);
}
