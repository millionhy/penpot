//! `get-subscription-warning` through the real router (M109).

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, HeaderMap, Method, Request, Response, StatusCode};
use axum::Router;
use base64::Engine as _;
use errors::Cause;
use http_body_util::BodyExt;
use rpc::commands::nitrate::{
    NitrateClient, NitrateCommands, NitrateConnectivity, NitrateIdentity, NitrateProfileStore,
    OwnedOrganizationSummary, SubscriptionWarning,
};
use rpc::{build_router, AppState, AuthType, Identity, Registry, SessionResolver};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const PROFILE: Uuid = Uuid::from_u128(7);

struct Resolver;

#[async_trait::async_trait]
impl SessionResolver for Resolver {
    async fn resolve(
        &self,
        headers: &HeaderMap,
        _session_id: Option<Uuid>,
    ) -> Result<Identity, Cause> {
        let profile = headers
            .get("x-test-profile")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| Uuid::parse_str(value).ok());
        Ok(Identity {
            profile_id: profile,
            auth_type: profile.map(|_| AuthType::Session),
            ..Identity::default()
        })
    }
}

#[derive(Default)]
struct Client {
    calls: Mutex<Vec<Uuid>>,
    warning: Option<SubscriptionWarning>,
    connectivity: Option<NitrateConnectivity>,
    organizations: Option<Vec<OwnedOrganizationSummary>>,
    identity: Option<NitrateIdentity>,
    redeem: Option<Option<i64>>,
    error: Option<Cause>,
}

impl Client {
    fn answering(warning: SubscriptionWarning) -> Arc<Self> {
        Arc::new(Self {
            warning: Some(warning),
            ..Self::default()
        })
    }

    fn failing(error: Cause) -> Arc<Self> {
        Arc::new(Self {
            error: Some(error),
            ..Self::default()
        })
    }

    fn calls(&self) -> Vec<Uuid> {
        self.calls.lock().expect("calls").clone()
    }
}

#[async_trait::async_trait]
impl NitrateClient for Client {
    async fn subscription_warning(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<SubscriptionWarning>, Cause> {
        self.calls.lock().expect("calls").push(profile_id);
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.warning.clone())
    }

    async fn connectivity(&self) -> Result<Option<NitrateConnectivity>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.connectivity)
    }

    async fn owned_organizations_summary(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<Vec<OwnedOrganizationSummary>>, Cause> {
        self.calls.lock().expect("calls").push(profile_id);
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.organizations.clone())
    }

    async fn identity(&self) -> Result<Option<NitrateIdentity>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.identity.clone())
    }

    async fn redeem_activation_code(
        &self,
        _code: &str,
        _profile_id: Uuid,
        _email: Option<&str>,
    ) -> Result<Option<Option<i64>>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.redeem.clone())
    }
}

struct Profiles(Option<String>);

#[async_trait::async_trait]
impl NitrateProfileStore for Profiles {
    async fn profile_email(&self, _profile_id: Uuid) -> Result<Option<String>, Cause> {
        Ok(self.0.clone())
    }
}

fn app(enabled: bool, client: Option<Arc<Client>>) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        enabled,
        client.map(|client| client as Arc<dyn NitrateClient>),
        Arc::new(Profiles(Some("user@example.com".to_owned()))),
        "http://penpot.test/",
    )
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn post(profile: Option<Uuid>) -> Request<Body> {
    post_to("get-subscription-warning", profile)
}

fn post_to(command: &str, profile: Option<Uuid>) -> Request<Body> {
    post_params(command, profile, Value::map([]))
}

fn post_params(command: &str, profile: Option<Uuid>, params: Value) -> Request<Body> {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/main/methods/{command}"))
        .header(header::CONTENT_TYPE, "application/transit+json");
    if let Some(profile) = profile {
        request = request.header("x-test-profile", profile.to_string());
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

async fn text_body(response: Response<Body>) -> String {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    String::from_utf8(bytes.to_vec()).expect("utf-8")
}

fn kind(value: &Value) -> Option<&str> {
    value.get_kw("type").and_then(Value::as_keyword)
}

#[tokio::test]
async fn requires_a_session() {
    let router = app(
        true,
        Some(Client::answering(SubscriptionWarning::default())),
    );
    let response = send(&router, post(None)).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn flag_off_answers_null_without_calling_nitrate() {
    let router = app(false, None);
    let response = send(&router, post(Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Nil);
}

#[tokio::test]
async fn configured_without_a_client_is_not_configured() {
    let router = app(true, None);
    let response = send(&router, post(Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(kind(&body(response).await), Some("nitrate-not-configured"));
}

#[tokio::test]
async fn wraps_the_warning_for_transit() {
    let client = Client::answering(SubscriptionWarning {
        kind: Some("expiring".to_owned()),
        days_from_expiry: Some(-1),
        days_until_expiry: Some(6),
        expiration_date: Some(1_796_558_400_000),
    });
    let router = app(true, Some(Arc::clone(&client)));
    let response = send(&router, post(Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(
        data.get_kw("type").and_then(Value::as_str),
        Some("expiring")
    );
    assert_eq!(data.get_kw("days-from-expiry"), Some(&Value::Integer(-1)));
    assert_eq!(data.get_kw("days-until-expiry"), Some(&Value::Integer(6)));
    assert_eq!(
        data.get_kw("expiration-date"),
        Some(&Value::Instant(1_796_558_400_000))
    );
    assert_eq!(client.calls(), vec![PROFILE]);
}

#[tokio::test]
async fn an_empty_warning_answers_an_empty_map() {
    let router = app(
        true,
        Some(Client::answering(SubscriptionWarning::default())),
    );
    let response = send(&router, post(Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::map([]));
}

#[tokio::test]
async fn client_failures_keep_their_type() {
    let router = app(
        true,
        Some(Client::failing(Cause::error(Value::map([
            (Value::kw("type"), Value::kw("nitrate-unavailable")),
            (Value::kw("hint"), Value::str("down")),
        ])))),
    );
    let response = send(&router, post(Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(kind(&body(response).await), Some("nitrate-unavailable"));
}

#[tokio::test]
async fn connectivity_is_null_when_the_flag_is_off() {
    let router = app(false, None);
    let response = send(&router, post_to("get-nitrate-connectivity", Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Nil);
}

#[tokio::test]
async fn connectivity_returns_the_licence_probe() {
    let client = Arc::new(Client {
        connectivity: Some(NitrateConnectivity { licenses: true }),
        ..Client::default()
    });
    let router = app(true, Some(client));
    let response = send(&router, post_to("get-nitrate-connectivity", Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(data.get_kw("licenses"), Some(&Value::Bool(true)));
}

#[tokio::test]
async fn owned_organizations_are_empty_when_the_flag_is_off() {
    let router = app(false, None);
    let response = send(
        &router,
        post_to("get-owned-organizations-summary", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Array(Vec::new()));
}

#[tokio::test]
async fn owned_organizations_add_the_custom_photo() {
    let client = Arc::new(Client {
        organizations: Some(vec![OwnedOrganizationSummary {
            id: Uuid::from_u128(3),
            name: "Acme".to_owned(),
            slug: "acme".to_owned(),
            team_count: 2,
            member_count: 5,
            avatar_bg_url: Some("https://a.example/bg".to_owned()),
            logo_id: Some(Uuid::from_u128(4)),
        }]),
        ..Client::default()
    });
    let router = app(true, Some(Arc::clone(&client)));
    let response = send(
        &router,
        post_to("get-owned-organizations-summary", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    let items = data.items().expect("array");
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].get_kw("custom-photo").and_then(Value::as_str),
        Some("http://penpot.test/assets/by-id/00000000-0000-0000-0000-000000000004")
    );
    assert_eq!(
        items[0].get_kw("avatar-bg-url").and_then(Value::as_str),
        Some("https://a.example/bg")
    );
    assert_eq!(client.calls(), vec![PROFILE]);
}

#[tokio::test]
async fn unusable_owned_organizations_answer_an_empty_vector() {
    let client = Arc::new(Client::default());
    let router = app(true, Some(client));
    let response = send(
        &router,
        post_to("get-owned-organizations-summary", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Array(Vec::new()));
}

#[tokio::test]
async fn activation_code_request_encodes_the_identity_document() {
    let client = Arc::new(Client {
        identity: Some(NitrateIdentity {
            nitrate_id: "nitrate-1".to_owned(),
            public_key: "public-key".to_owned(),
        }),
        ..Client::default()
    });
    let router = app(true, Some(client));
    let response = send(
        &router,
        post_to("get-nitrate-activation-code-request", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/plain"
    );
    assert!(response
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap()
        .contains("penpot-activation-code-request.txt"));

    let encoded = text_body(response).await;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .expect("base64");
    let document: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(document["nitrateId"], "nitrate-1");
    assert_eq!(document["publicKey"], "public-key");
    assert_eq!(document["email"], "user@example.com");
    assert!(document["iat"].is_i64());
}

#[tokio::test]
async fn activation_code_request_needs_an_identity() {
    let router = app(true, Some(Arc::new(Client::default())));
    let response = send(
        &router,
        post_to("get-nitrate-activation-code-request", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        kind(&body(response).await),
        Some("validation"),
        "identity error is a validation error"
    );

    let router = app(false, None);
    let response = send(
        &router,
        post_to("get-nitrate-activation-code-request", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

fn http_error(status: u16) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("nitrate-http-error")),
        (Value::kw("status"), Value::Integer(i64::from(status))),
    ]))
}

#[tokio::test]
async fn redeem_maps_the_activation_errors() {
    for (status, expected) in [
        (410, "expired-activation-code"),
        (409, "used-activation-code"),
        (400, "invalid-activation-code"),
    ] {
        let client = Arc::new(Client {
            error: Some(http_error(status)),
            ..Client::default()
        });
        let router = app(true, Some(client));
        let response = send(
            &router,
            post_params(
                "redeem-nitrate-activation-code",
                Some(PROFILE),
                Value::map([(Value::kw("activation-code"), Value::str("code"))]),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let data = body(response).await;
        assert_eq!(
            data.get_kw("code").and_then(Value::as_keyword),
            Some(expected)
        );
    }
}

#[tokio::test]
async fn redeem_answers_the_cancel_date() {
    let client = Arc::new(Client {
        redeem: Some(Some(1_796_558_400_000)),
        ..Client::default()
    });
    let router = app(true, Some(client));
    let response = send(
        &router,
        post_params(
            "redeem-nitrate-activation-code",
            Some(PROFILE),
            Value::map([(Value::kw("activation-code"), Value::str("code"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("cancel-at"),
        Some(&Value::Instant(1_796_558_400_000))
    );

    let client = Arc::new(Client {
        redeem: Some(None),
        ..Client::default()
    });
    let router = app(true, Some(client));
    let response = send(
        &router,
        post_params(
            "redeem-nitrate-activation-code",
            Some(PROFILE),
            Value::map([(Value::kw("activation-code"), Value::str("code"))]),
        ),
    )
    .await;
    assert_eq!(body(response).await.get_kw("cancel-at"), Some(&Value::Nil));
}

#[tokio::test]
async fn redeem_without_a_body_is_invalid() {
    let router = app(true, Some(Arc::new(Client::default())));
    let response = send(
        &router,
        post_params(
            "redeem-nitrate-activation-code",
            Some(PROFILE),
            Value::map([(Value::kw("activation-code"), Value::str("code"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("invalid-activation-code")
    );
}

#[tokio::test]
async fn redeem_requires_the_activation_code() {
    let router = app(true, Some(Arc::new(Client::default())));
    let response = send(
        &router,
        post_to("redeem-nitrate-activation-code", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("params-validation")
    );
}
