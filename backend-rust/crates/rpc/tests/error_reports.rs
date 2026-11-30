//! Error report browsing through the real router (M106).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::auth::{AccessTokenRecord, AccessTokenStore, SessionRecord, SessionStore};
use rpc::commands::error_reports::{
    ErrorReportCommands, ErrorReportDetail, ErrorReportQuery, ErrorReportRow, ErrorReportStore,
};
use rpc::errors::Cause;
use rpc::{build_router, AppState, AuthOptions, Registry, TokenResolver};
use session::SessionClaims;
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "error-reports-test-secret";
const PROFILE: Uuid = Uuid::from_u128(1);
const TID: Uuid = Uuid::from_u128(2);
const SESSION: Uuid = Uuid::from_u128(3);
const ROW_1: Uuid = Uuid::from_u128(10);
const ROW_2: Uuid = Uuid::from_u128(11);
const ROW_3: Uuid = Uuid::from_u128(12);

fn row(id: Uuid, created_at_ms: i64, source: Option<i32>) -> ErrorReportRow {
    ErrorReportRow {
        id,
        created_at_ms,
        source,
        profile_id: Some("profile-1".to_owned()),
        kind: Some("handler".to_owned()),
        tenant: Some("acme".to_owned()),
        version: Some("1.2.3".to_owned()),
        hint: Some("boom".to_owned()),
    }
}

struct Reports {
    rows: Vec<ErrorReportRow>,
    detail: Option<ErrorReportDetail>,
    queries: Mutex<Vec<ErrorReportQuery>>,
    reads: Mutex<Vec<Uuid>>,
}

impl Reports {
    fn seeded() -> Self {
        Self {
            rows: vec![
                row(ROW_1, NOW, Some(3)),
                row(ROW_2, NOW + 1_000, Some(4)),
                row(ROW_3, NOW + 2_000, None),
            ],
            detail: Some(ErrorReportDetail {
                id: ROW_1,
                created_at_ms: NOW,
                source: Some(3),
                content: r#"["^ ","~:origin","handler","~:tenant","acme","~:version","1.2.3","~:hint","boom"]"#
                    .to_owned(),
            }),
            queries: Mutex::new(Vec::new()),
            reads: Mutex::new(Vec::new()),
        }
    }

    fn queries(&self) -> Vec<ErrorReportQuery> {
        self.queries.lock().expect("queries").clone()
    }

    fn reads(&self) -> Vec<Uuid> {
        self.reads.lock().expect("reads").clone()
    }
}

#[async_trait::async_trait]
impl ErrorReportStore for Reports {
    async fn list_error_reports(
        &self,
        query: &ErrorReportQuery,
    ) -> Result<Vec<ErrorReportRow>, Cause> {
        self.queries.lock().expect("queries").push(query.clone());
        let take = usize::try_from(query.limit).unwrap_or(usize::MAX);
        Ok(self.rows.iter().take(take).cloned().collect())
    }

    async fn error_report(&self, id: Uuid) -> Result<Option<ErrorReportDetail>, Cause> {
        self.reads.lock().expect("reads").push(id);
        Ok(self
            .detail
            .as_ref()
            .filter(|detail| detail.id == id)
            .cloned())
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

struct Tokens(BTreeSet<String>);

#[async_trait::async_trait]
impl AccessTokenStore for Tokens {
    async fn read_token(&self, id: Uuid) -> Result<Option<AccessTokenRecord>, Cause> {
        Ok((id == TID).then(|| AccessTokenRecord {
            profile_id: Some(PROFILE),
            perms: self.0.clone(),
            expires_at_ms: None,
        }))
    }
}

fn app(perms: &[&str]) -> (Router, Arc<Reports>) {
    let mut registry = Registry::new();
    let store = Arc::new(Reports::seeded());
    ErrorReportCommands::new(store.clone()).register(&mut registry);

    let perms = perms.iter().map(|perm| (*perm).to_owned()).collect();
    let resolver = TokenResolver::new(
        session::Token::new(SECRET).expect("token"),
        Arc::new(Sessions),
    )
    .with_options(AuthOptions::default())
    .with_access_tokens(Arc::new(Tokens(perms)))
    .with_clock(Arc::new(|| NOW));
    (
        build_router(AppState::new(registry).with_resolver(Arc::new(resolver))),
        store,
    )
}

fn access_token() -> String {
    let token = session::Token::new(SECRET).expect("token").without_header();
    let claims = Value::map([
        (Value::kw("iss"), Value::str("access-token")),
        (Value::kw("tid"), Value::Uuid(TID)),
        (Value::kw("iat"), Value::Instant(NOW)),
    ]);
    token
        .codec()
        .encrypt(transit::encode(&claims).as_bytes())
        .expect("encrypt")
}

fn session_cookie() -> String {
    let token = session::Token::new(SECRET).expect("token");
    let claims = SessionClaims {
        iss: Some(session::AUTHENTICATION_ISSUER.to_owned()),
        aud: Some(session::PENPOT_AUDIENCE.to_owned()),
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

fn get(uri: &str, credentials: Option<(&str, &str)>) -> Request<Body> {
    let mut request = Request::builder().method(Method::GET).uri(uri);
    if let Some((name, value)) = credentials {
        request = request.header(name, value);
    }
    request.body(Body::empty()).expect("request")
}

async fn send(router: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = router.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let text = std::str::from_utf8(&bytes).expect("utf-8");
    let value =
        transit::decode(text).unwrap_or_else(|error| panic!("bad transit `{text}`: {error}"));
    (status, value)
}

fn token_header() -> (&'static str, String) {
    (
        header::AUTHORIZATION.as_str(),
        format!("Token {}", access_token()),
    )
}

fn code(value: &Value) -> Option<&str> {
    value.get_kw("code").and_then(Value::as_keyword)
}

#[tokio::test]
async fn list_pages_and_forwards_every_filter() {
    let (router, store) = app(&["error-reports:read"]);
    let (name, value) = token_header();
    let (status, body) = send(
        &router,
        get(
            "/api/main/methods/get-error-reports?limit=2&source=logging&tenant=acme\
             &kind=handler&version=1.2.3&hint=boo&profile-id=profile-1",
            Some((name, &value)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body:?}");

    let items = body
        .get_kw("items")
        .and_then(Value::items)
        .unwrap_or_else(|| panic!("items: {body:?}"));
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[0].get_kw("source").and_then(Value::as_str),
        Some("logging")
    );
    assert_eq!(items[0].get_kw("created-at"), Some(&Value::Instant(NOW)));
    assert_eq!(
        body.get_kw("next-since"),
        Some(&Value::Instant(NOW + 1_000)),
        "the cursor names the last returned row"
    );
    assert_eq!(body.get_kw("next-id"), Some(&Value::Uuid(ROW_2)));

    let query = store.queries().remove(0);
    assert_eq!(query.limit, 3, "the handler asks for one extra row");
    assert_eq!(query.source, Some(3));
    assert_eq!(query.tenant.as_deref(), Some("acme"));
    assert_eq!(query.kind.as_deref(), Some("handler"));
    assert_eq!(query.version.as_deref(), Some("1.2.3"));
    assert_eq!(query.hint.as_deref(), Some("boo"));
    assert_eq!(query.profile_id.as_deref(), Some("profile-1"));
    assert_eq!(query.since_ms, None);
    assert_eq!(query.since_id, None);
}

#[tokio::test]
async fn list_accepts_iso_cursors_and_defaults_the_since_id() {
    let (router, store) = app(&["error-reports:read"]);
    let (name, value) = token_header();
    let (status, body) = send(
        &router,
        get(
            "/api/main/methods/get-error-reports\
             ?since=2026-12-01T00:00:00Z&since-id=00000000-0000-0000-0000-00000000000a\
             &until=2026-12-02T00:00:00Z",
            Some((name, &value)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body.get_kw("next-id"),
        Some(&Value::Nil),
        "a short page has no cursor"
    );

    let query = store.queries().remove(0);
    let expected = chrono::DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
        .expect("since")
        .timestamp_millis();
    assert_eq!(query.since_ms, Some(expected));
    assert_eq!(query.since_id, Some(Uuid::from_u128(10)));
    assert_eq!(
        query.until_ms,
        Some(
            chrono::DateTime::parse_from_rfc3339("2026-12-02T00:00:00Z")
                .expect("until")
                .timestamp_millis()
        )
    );
    assert_eq!(query.limit, 51, "default limit plus the look-ahead row");
}

#[tokio::test]
async fn list_rejects_out_of_range_limits() {
    let (router, store) = app(&["error-reports:read"]);
    let (name, value) = token_header();
    for limit in ["0", "201", "not-a-number"] {
        let (status, body) = send(
            &router,
            get(
                &format!("/api/main/methods/get-error-reports?limit={limit}"),
                Some((name, &value)),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(code(&body), Some("params-validation"));
    }
    assert!(store.queries().is_empty());
}

#[tokio::test]
async fn an_unknown_source_name_is_ignored() {
    let (router, store) = app(&["error-reports:read"]);
    let (name, value) = token_header();
    let (status, _) = send(
        &router,
        get(
            "/api/main/methods/get-error-reports?source=bogus",
            Some((name, &value)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(store.queries().remove(0).source, None);
}

#[tokio::test]
async fn detail_merges_the_stored_content() {
    let (router, store) = app(&["error-reports:read"]);
    let (name, value) = token_header();
    let (status, body) = send(
        &router,
        get(
            &format!("/api/main/methods/get-error-report?id={ROW_1}"),
            Some((name, &value)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body.get_kw("source").and_then(Value::as_str),
        Some("logging")
    );
    assert_eq!(
        body.get_kw("kind").and_then(Value::as_str),
        Some("handler"),
        "kind falls back to origin"
    );
    assert_eq!(
        body.get_kw("origin").and_then(Value::as_str),
        Some("handler")
    );
    assert_eq!(
        body.get_kw("version").and_then(Value::as_str),
        Some("1.2.3")
    );
    assert_eq!(body.get_kw("created-at"), Some(&Value::Instant(NOW)));
    assert_eq!(store.reads(), vec![ROW_1]);
}

#[tokio::test]
async fn a_missing_report_is_not_found() {
    let (router, store) = app(&["error-reports:read"]);
    let (name, value) = token_header();
    let (status, body) = send(
        &router,
        get(
            &format!("/api/main/methods/get-error-report?id={ROW_3}"),
            Some((name, &value)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(code(&body), Some("report-not-found"));
    assert_eq!(store.reads(), vec![ROW_3]);
}

#[tokio::test]
async fn a_token_without_the_permission_is_forbidden() {
    let (router, store) = app(&[]);
    let (name, value) = token_header();
    let (status, body) = send(
        &router,
        get("/api/main/methods/get-error-reports", Some((name, &value))),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(code(&body), Some("missing-perms"));
    assert!(store.queries().is_empty());
}

#[tokio::test]
async fn anonymous_and_session_requests_are_rejected() {
    let (router, store) = app(&["error-reports:read"]);
    let (status, body) = send(&router, get("/api/main/methods/get-error-reports", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(code(&body), Some("authentication-required"));

    let cookie = session_cookie();
    let (status, body) = send(
        &router,
        get(
            "/api/main/methods/get-error-reports",
            Some((header::COOKIE.as_str(), &cookie)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(code(&body), Some("token-auth-required"));
    assert!(store.queries().is_empty());
}
