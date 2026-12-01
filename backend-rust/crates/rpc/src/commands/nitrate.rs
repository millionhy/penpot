//! `get-subscription-warning` (M109).
//!
//! Ports the command of `app.rpc.commands.nitrate` and the
//! `api/subscription-warning/<profile-id>` call of `app.nitrate`.
//!
//! The command only answers when the `admin-console` flag is on; otherwise it
//! returns `null`, like `nitrate/call`. The HTTP adapter mirrors
//! `request-to-nitrate`: three attempts on transport failures, no retry on an
//! HTTP status, `null` for 4xx and 204, and `null` again when the JSON body
//! does not fit the warning schema.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::DateTime;
use errors::Cause;
use httpclient::{HttpRequest, HttpResponse, Transport, TransportError};
use serde_json::Value as Json;
use transit::Value;
use uuid::Uuid;

use crate::params::ParamSchema;
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::authentication_required;

/// `(with-retries 3)` counts three total attempts.
const ATTEMPTS: usize = 3;
/// `http/req`'s timeout; the audit mirror uses the same bound.
const TIMEOUT: Duration = Duration::from_secs(12);

/// `schema:subscription-warning`: every field is optional.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubscriptionWarning {
    pub kind: Option<String>,
    pub days_from_expiry: Option<i64>,
    pub days_until_expiry: Option<i64>,
    /// Epoch milliseconds of `expiration-date`.
    pub expiration_date: Option<i64>,
}

/// One call to the admin console.
#[async_trait]
pub trait NitrateClient: Send + Sync {
    async fn subscription_warning(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<SubscriptionWarning>, Cause>;
}

/// Registers `get-subscription-warning`.
pub struct NitrateCommands {
    /// `admin-console` flag.
    enabled: bool,
    /// `None` while configured but without a URI or shared key.
    client: Option<Arc<dyn NitrateClient>>,
}

impl NitrateCommands {
    #[must_use]
    pub fn new(enabled: bool, client: Option<Arc<dyn NitrateClient>>) -> Self {
        Self { enabled, client }
    }

    pub fn register(&self, registry: &mut Registry) {
        let enabled = self.enabled;
        let client = self.client.clone();
        registry.register(
            Command::new("get-subscription-warning", move |ctx| {
                subscription_warning(enabled, client.clone(), ctx)
            })
            .params(ParamSchema::new([])),
        );
    }
}

fn subscription_warning(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        if !enabled {
            return Ok(CommandResult::ok(Value::Nil));
        }
        let Some(client) = client else {
            return Err(Cause::error(Value::map([
                (Value::kw("type"), Value::kw("nitrate-not-configured")),
                (
                    Value::kw("hint"),
                    Value::str(
                        "admin console is not configured; refer to the documentation to \
                         complete the setup",
                    ),
                ),
            ])));
        };
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let warning = client.subscription_warning(profile_id).await?;
        Ok(CommandResult::ok(match warning {
            None => Value::Nil,
            Some(warning) => warning_value(&warning),
        }))
    })
}

fn warning_value(warning: &SubscriptionWarning) -> Value {
    let mut entries = Vec::new();
    if let Some(kind) = &warning.kind {
        entries.push((Value::kw("type"), Value::str(kind.clone())));
    }
    if let Some(days) = warning.days_from_expiry {
        entries.push((Value::kw("days-from-expiry"), Value::Integer(days)));
    }
    if let Some(days) = warning.days_until_expiry {
        entries.push((Value::kw("days-until-expiry"), Value::Integer(days)));
    }
    if let Some(instant) = warning.expiration_date {
        entries.push((Value::kw("expiration-date"), Value::Instant(instant)));
    }
    Value::map(entries)
}

/// `nitrate/call :get-subscription-warning`: GET to the admin console with
/// the shared key and profile headers.
pub struct NitrateHttpClient {
    transport: Arc<dyn Transport>,
    base_uri: String,
    shared_key: String,
}

impl NitrateHttpClient {
    #[must_use]
    pub fn new(
        transport: Arc<dyn Transport>,
        base_uri: impl Into<String>,
        shared_key: impl Into<String>,
    ) -> Self {
        Self {
            transport,
            base_uri: base_uri.into(),
            shared_key: shared_key.into(),
        }
    }
}

#[async_trait]
impl NitrateClient for NitrateHttpClient {
    async fn subscription_warning(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<SubscriptionWarning>, Cause> {
        let uri = join_uri(
            &self.base_uri,
            &format!("api/subscription-warning/{profile_id}"),
        );
        let request = HttpRequest {
            method: "GET".to_owned(),
            uri: uri.clone(),
            headers: vec![
                ("content-type".to_owned(), "application/json".to_owned()),
                ("accept".to_owned(), "application/json".to_owned()),
                ("x-shared-key".to_owned(), self.shared_key.clone()),
                ("x-profile-id".to_owned(), profile_id.to_string()),
            ],
            body: String::new(),
            timeout: TIMEOUT,
        };
        let mut last: Option<TransportError> = None;
        for attempt in 1..=ATTEMPTS {
            match self.transport.send(request.clone()).await {
                Ok(response) => return interpret(&uri, response),
                Err(error) if attempt < ATTEMPTS => {
                    tracing::warn!(%error, attempt, "nitrate request failed, retrying");
                    last = Some(error);
                }
                Err(error) => {
                    tracing::error!(%error, "nitrate request failed after retries");
                    last = Some(error);
                }
            }
        }
        tracing::error!(
            %uri,
            cause = last.map_or_else(String::new, |error| error.to_string()),
            "nitrate is unreachable"
        );
        Err(unavailable(uri.as_str(), None))
    }
}

fn join_uri(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), path)
}

/// `with-validate` minus the schema coercer's exception path.
fn interpret(uri: &str, response: HttpResponse) -> Result<Option<SubscriptionWarning>, Cause> {
    let status = response.status;
    if status >= 500 {
        tracing::error!(%uri, status, body = %response.body, "nitrate server error");
        return Err(unavailable(uri, Some(status)));
    }
    if status >= 400 {
        if status != 404 {
            tracing::error!(%uri, status, body = %response.body, "nitrate request error");
        }
        return Ok(None);
    }
    if status == 204 {
        return Ok(None);
    }
    Ok(parse_warning(&response.body, uri))
}

fn unavailable(uri: &str, status: Option<u16>) -> Cause {
    let mut entries = vec![(Value::kw("type"), Value::kw("nitrate-unavailable"))];
    if let Some(status) = status {
        entries.push((Value::kw("status"), Value::Integer(i64::from(status))));
    }
    entries.push((
        Value::kw("hint"),
        Value::str(match status {
            Some(status) => format!("nitrate is unavailable, HTTP {status} at {uri}"),
            None => format!("nitrate is unreachable at {uri}"),
        }),
    ));
    Cause::error(Value::map(entries))
}

/// Read a warning body; any schema mismatch answers `None`, matching
/// `with-validate`'s coercer failure.
fn parse_warning(body: &str, uri: &str) -> Option<SubscriptionWarning> {
    let json: Json = match serde_json::from_str(body) {
        Ok(json) => json,
        Err(error) => {
            tracing::error!(%uri, %error, "nitrate answered invalid JSON");
            return None;
        }
    };
    match json {
        Json::Null => None,
        Json::Object(map) => {
            let kind = match map.get("type").or_else(|| map.get(":type")) {
                None | Some(Json::Null) => None,
                Some(Json::String(kind)) => Some(kind.clone()),
                Some(_) => return None,
            };
            let days_from_expiry = match optional_integer(&map, "days-from-expiry") {
                Some(days) => days,
                None => return None,
            };
            let days_until_expiry = match optional_integer(&map, "days-until-expiry") {
                Some(days) => days,
                None => return None,
            };
            let expiration_date = match map.get("expiration-date") {
                None | Some(Json::Null) => Some(None),
                Some(value) => match parse_instant(value) {
                    Some(instant) => Some(Some(instant)),
                    None => None,
                },
            }?;
            Some(SubscriptionWarning {
                kind,
                days_from_expiry,
                days_until_expiry,
                expiration_date,
            })
        }
        _ => None,
    }
}

/// `Some(None)` when the key is absent or null, `Some(Some(days))` for an
/// integer, and `None` when the value breaks the schema.
fn optional_integer(map: &serde_json::Map<String, Json>, key: &str) -> Option<Option<i64>> {
    match map.get(key) {
        None | Some(Json::Null) => Some(None),
        Some(Json::Number(number)) => number.as_i64().map(Some),
        Some(_) => None,
    }
}

/// `ct/inst`: an integer is epoch milliseconds, a string is ISO date-time.
fn parse_instant(value: &Json) -> Option<i64> {
    match value {
        Json::Number(number) => number.as_i64(),
        Json::String(text) => DateTime::parse_from_rfc3339(text)
            .ok()
            .map(|instant| instant.timestamp_millis()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn warning_json(body: &str) -> Option<SubscriptionWarning> {
        parse_warning(body, "http://nitrate.test/api/subscription-warning/x")
    }

    #[test]
    fn parses_the_full_warning() {
        let warning = warning_json(
            r#"{"type":"expiring","days-from-expiry":-2,"days-until-expiry":5,
                "expiration-date":"2026-12-06T12:00:00Z","extra":true}"#,
        )
        .expect("warning");
        assert_eq!(warning.kind.as_deref(), Some("expiring"));
        assert_eq!(warning.days_from_expiry, Some(-2));
        assert_eq!(warning.days_until_expiry, Some(5));
        assert_eq!(
            warning.expiration_date,
            Some(1_796_558_400_000),
            "2026-12-06T12:00:00Z"
        );
    }

    #[test]
    fn parses_epoch_millis_and_nulls() {
        let warning =
            warning_json(r#"{"expiration-date":1796558400000,"type":null}"#).expect("warning");
        assert_eq!(warning.kind, None);
        assert_eq!(warning.expiration_date, Some(1_796_558_400_000));
        assert_eq!(warning_json("null"), None);
        assert_eq!(warning_json("{}"), Some(SubscriptionWarning::default()));
    }

    #[test]
    fn rejects_schema_mismatches() {
        for body in [
            r#"[]"#,
            r#""warning""#,
            r#"{"type":7}"#,
            r#"{"days-from-expiry":"5"}"#,
            r#"{"days-until-expiry":1.5}"#,
            r#"{"expiration-date":"tomorrow"}"#,
            "not json",
        ] {
            assert_eq!(warning_json(body), None, "{body}");
        }
    }

    struct FakeTransport {
        responses: Mutex<Vec<Result<HttpResponse, TransportError>>>,
        requests: Mutex<Vec<HttpRequest>>,
    }

    impl FakeTransport {
        fn new(responses: Vec<Result<HttpResponse, TransportError>>) -> Arc<Self> {
            Arc::new(Self {
                responses: Mutex::new(responses),
                requests: Mutex::new(Vec::new()),
            })
        }

        fn requests(&self) -> Vec<HttpRequest> {
            self.requests.lock().expect("requests").clone()
        }
    }

    #[async_trait]
    impl Transport for FakeTransport {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
            self.requests.lock().expect("requests").push(request);
            self.responses.lock().expect("responses").remove(0)
        }
    }

    fn response(status: u16, body: &str) -> Result<HttpResponse, TransportError> {
        Ok(HttpResponse {
            status,
            headers: Vec::new(),
            body: body.to_owned(),
        })
    }

    fn client(transport: Arc<FakeTransport>) -> NitrateHttpClient {
        NitrateHttpClient::new(transport, "http://nitrate.test/", "shared-key")
    }

    #[tokio::test]
    async fn sends_the_clojure_request_shape() {
        let transport = FakeTransport::new(vec![response(
            200,
            r#"{"type":"expiring","days-until-expiry":3}"#,
        )]);
        let profile_id = Uuid::from_u128(9);
        let warning = client(Arc::clone(&transport))
            .subscription_warning(profile_id)
            .await
            .expect("warning");
        assert_eq!(warning.expect("some").days_until_expiry, Some(3));

        let requests = transport.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(
            requests[0].uri,
            format!("http://nitrate.test/api/subscription-warning/{profile_id}")
        );
        assert_eq!(requests[0].body, "");
        assert!(requests[0]
            .headers
            .contains(&("x-shared-key".to_owned(), "shared-key".to_owned())));
        assert!(requests[0]
            .headers
            .contains(&("x-profile-id".to_owned(), profile_id.to_string())));
        assert!(requests[0]
            .headers
            .contains(&("accept".to_owned(), "application/json".to_owned())));
    }

    #[tokio::test]
    async fn retries_transport_failures_three_times() {
        let transport = FakeTransport::new(vec![
            Err(TransportError::Connect),
            Err(TransportError::Timeout),
            Err(TransportError::Connect),
        ]);
        let error = client(Arc::clone(&transport))
            .subscription_warning(Uuid::from_u128(1))
            .await
            .expect_err("unavailable");
        assert_eq!(transport.requests().len(), 3);
        let data = error.data().expect("data");
        assert_eq!(
            data.get_kw("type").and_then(Value::as_keyword),
            Some("nitrate-unavailable")
        );
        assert!(data
            .get_kw("hint")
            .and_then(Value::as_str)
            .expect("hint")
            .contains("nitrate is unreachable at"));
    }

    #[tokio::test]
    async fn server_errors_are_unavailable_without_a_retry() {
        let transport = FakeTransport::new(vec![response(503, "down")]);
        let error = client(Arc::clone(&transport))
            .subscription_warning(Uuid::from_u128(1))
            .await
            .expect_err("unavailable");
        assert_eq!(transport.requests().len(), 1);
        let data = error.data().expect("data");
        assert_eq!(data.get_kw("status"), Some(&Value::Integer(503)));
        assert_eq!(
            data.get_kw("hint").and_then(Value::as_str),
            Some("nitrate is unavailable, HTTP 503 at http://nitrate.test/api/subscription-warning/00000000-0000-0000-0000-000000000001")
        );
    }

    #[tokio::test]
    async fn client_errors_and_empty_bodies_answer_none() {
        for response in [response(404, ""), response(400, "nope"), response(204, "")] {
            let transport = FakeTransport::new(vec![response]);
            let warning = client(Arc::clone(&transport))
                .subscription_warning(Uuid::from_u128(1))
                .await
                .expect("warning");
            assert_eq!(warning, None);
            assert_eq!(transport.requests().len(), 1);
        }
    }
}
