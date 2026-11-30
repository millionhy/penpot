//! Public SSO provider lookup through the real router (M55).

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::sso::{SsoCommands, SsoStore};
use rpc::errors::Cause;
use rpc::{build_router, AppState, Registry};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const PROVIDER: Uuid = Uuid::from_u128(10);

#[derive(Clone)]
struct Store {
    provider: Option<Uuid>,
    domains: Arc<Mutex<Vec<String>>>,
}

impl Store {
    fn found() -> Self {
        Self {
            provider: Some(PROVIDER),
            domains: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn missing() -> Self {
        Self {
            provider: None,
            domains: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn domains(&self) -> Vec<String> {
        self.domains.lock().expect("domains").clone()
    }
}

#[async_trait::async_trait]
impl SsoStore for Store {
    async fn provider_for_domain(&self, domain: &str) -> Result<Option<Uuid>, Cause> {
        self.domains
            .lock()
            .expect("domains")
            .push(domain.to_owned());
        Ok(self.provider)
    }
}

fn app(store: Store) -> Router {
    let mut registry = Registry::new();
    SsoCommands::new(Arc::new(store)).register(&mut registry);
    build_router(AppState::new(registry))
}

fn request(email: Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/get-sso-provider")
        .header(header::CONTENT_TYPE, "application/transit+json")
        .body(Body::from(transit::encode(&Value::map([(
            Value::kw("email"),
            email,
        )]))))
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

#[tokio::test]
async fn get_sso_provider_is_public_and_normalizes_the_domain() {
    let store = Store::found();
    let router = app(store.clone());
    let response = send(&router, request(Value::str("person@Example.COM"))).await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("id").and_then(Value::as_uuid),
        Some(PROVIDER)
    );
    assert_eq!(store.domains(), vec!["example.com".to_owned()]);
}

#[tokio::test]
async fn get_sso_provider_answers_204_when_no_provider_matches() {
    let store = Store::missing();
    let router = app(store.clone());
    let response = send(&router, request(Value::str("person@unknown.test"))).await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(store.domains(), vec!["unknown.test".to_owned()]);
}

#[tokio::test]
async fn get_sso_provider_rejects_an_invalid_email() {
    let store = Store::found();
    let router = app(store.clone());
    let response = send(&router, request(Value::str("not-an-email"))).await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
    assert!(store.domains().is_empty());
}
