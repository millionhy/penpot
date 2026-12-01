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

/// `schema:connectivity`: the air-gap probe of `get-nitrate-connectivity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NitrateConnectivity {
    pub licenses: bool,
}

/// One row of `schema:organization-summary-counts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedOrganizationSummary {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub team_count: i64,
    pub member_count: i64,
    pub avatar_bg_url: Option<String>,
    pub logo_id: Option<Uuid>,
}

/// One call to the admin console.
#[async_trait]
pub trait NitrateClient: Send + Sync {
    async fn subscription_warning(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<SubscriptionWarning>, Cause>;

    /// `api/connectivity`; `None` when the payload breaks the schema.
    async fn connectivity(&self) -> Result<Option<NitrateConnectivity>, Cause>;

    /// `api/users/<id>/owned-organizations-summary`; `None` when the payload
    /// is unusable, which the command turns into an empty vector.
    async fn owned_organizations_summary(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<Vec<OwnedOrganizationSummary>>, Cause>;
}

/// Registers `get-subscription-warning`.
pub struct NitrateCommands {
    /// `admin-console` flag.
    enabled: bool,
    /// `None` while configured but without a URI or shared key.
    client: Option<Arc<dyn NitrateClient>>,
    /// `public-uri`, prepended to the `custom-photo` of an owned
    /// organization.
    public_uri: String,
}

impl NitrateCommands {
    #[must_use]
    pub fn new(
        enabled: bool,
        client: Option<Arc<dyn NitrateClient>>,
        public_uri: impl Into<String>,
    ) -> Self {
        Self {
            enabled,
            client,
            public_uri: public_uri.into(),
        }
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

        let client = self.client.clone();
        registry.register(
            Command::new("get-nitrate-connectivity", move |_ctx| {
                connectivity(enabled, client.clone())
            })
            .params(ParamSchema::new([])),
        );

        let client = self.client.clone();
        let public_uri = self.public_uri.clone();
        registry.register(
            Command::new("get-owned-organizations-summary", move |ctx| {
                owned_organizations_summary(enabled, client.clone(), public_uri.clone(), ctx)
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
            return Err(not_configured());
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

fn connectivity(enabled: bool, client: Option<Arc<dyn NitrateClient>>) -> HandlerFuture {
    Box::pin(async move {
        if !enabled {
            return Ok(CommandResult::ok(Value::Nil));
        }
        let Some(client) = client else {
            return Err(not_configured());
        };
        Ok(CommandResult::ok(match client.connectivity().await? {
            None => Value::Nil,
            Some(connectivity) => {
                Value::map([(Value::kw("licenses"), Value::Bool(connectivity.licenses))])
            }
        }))
    })
}

fn owned_organizations_summary(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    public_uri: String,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        if !enabled {
            return Ok(CommandResult::ok(Value::Array(Vec::new())));
        }
        let Some(client) = client else {
            return Err(not_configured());
        };
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let organizations = client
            .owned_organizations_summary(profile_id)
            .await?
            .unwrap_or_default();
        Ok(CommandResult::ok(Value::Array(
            organizations
                .iter()
                .map(|organization| organization_value(organization, &public_uri))
                .collect(),
        )))
    })
}

fn not_configured() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("nitrate-not-configured")),
        (
            Value::kw("hint"),
            Value::str(
                "admin console is not configured; refer to the documentation to complete \
                 the setup",
            ),
        ),
    ]))
}

fn organization_value(organization: &OwnedOrganizationSummary, public_uri: &str) -> Value {
    let mut entries = vec![
        (Value::kw("id"), Value::Uuid(organization.id)),
        (Value::kw("name"), Value::str(organization.name.clone())),
        (Value::kw("slug"), Value::str(organization.slug.clone())),
        (
            Value::kw("team-count"),
            Value::Integer(organization.team_count),
        ),
        (
            Value::kw("member-count"),
            Value::Integer(organization.member_count),
        ),
    ];
    if let Some(avatar) = &organization.avatar_bg_url {
        entries.push((Value::kw("avatar-bg-url"), Value::str(avatar.clone())));
    }
    if let Some(logo) = organization.logo_id {
        entries.push((Value::kw("logo-id"), Value::Uuid(logo)));
        entries.push((
            Value::kw("custom-photo"),
            Value::str(public_asset_uri(public_uri, &logo.to_string())),
        ));
    }
    Value::map(entries)
}

/// `generate-public-uri "assets/by-id/" <logo-id>`.
fn public_asset_uri(public_uri: &str, id: &str) -> String {
    let base = public_uri.trim_end_matches('/');
    format!("{base}/assets/by-id/{id}")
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
        let body = self
            .fetch(
                &format!("api/subscription-warning/{profile_id}"),
                Some(profile_id),
            )
            .await?;
        Ok(body.and_then(|body| parse_warning(&body)))
    }

    async fn connectivity(&self) -> Result<Option<NitrateConnectivity>, Cause> {
        let body = self.fetch("api/connectivity", None).await?;
        Ok(body.and_then(|body| parse_connectivity(&body)))
    }

    async fn owned_organizations_summary(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<Vec<OwnedOrganizationSummary>>, Cause> {
        let body = self
            .fetch(
                &format!("api/users/{profile_id}/owned-organizations-summary"),
                Some(profile_id),
            )
            .await?;
        Ok(body.and_then(|body| parse_owned_organizations(&body)))
    }
}

impl NitrateHttpClient {
    /// `request-to-nitrate` up to the schema step: three attempts on transport
    /// failures, `None` for 4xx and 204, and the body of a 2xx answer.
    async fn fetch(&self, path: &str, profile_id: Option<Uuid>) -> Result<Option<String>, Cause> {
        let uri = join_uri(&self.base_uri, path);
        let request = HttpRequest {
            method: "GET".to_owned(),
            uri: uri.clone(),
            headers: vec![
                ("content-type".to_owned(), "application/json".to_owned()),
                ("accept".to_owned(), "application/json".to_owned()),
                ("x-shared-key".to_owned(), self.shared_key.clone()),
                (
                    "x-profile-id".to_owned(),
                    profile_id.map_or_else(String::new, |id| id.to_string()),
                ),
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
fn interpret(uri: &str, response: HttpResponse) -> Result<Option<String>, Cause> {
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
    Ok(Some(response.body))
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
fn parse_warning(body: &str) -> Option<SubscriptionWarning> {
    let json = decode_json(body)?;
    match json {
        Json::Null => None,
        Json::Object(map) => {
            let kind = match map.get("type").or_else(|| map.get(":type")) {
                None | Some(Json::Null) => None,
                Some(Json::String(kind)) => Some(kind.clone()),
                Some(_) => return None,
            };
            let days_from_expiry = optional_integer(&map, "days-from-expiry")?;
            let days_until_expiry = optional_integer(&map, "days-until-expiry")?;
            let expiration_date = match map.get("expiration-date") {
                None | Some(Json::Null) => None,
                Some(value) => Some(parse_instant(value)?),
            };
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

fn decode_json(body: &str) -> Option<Json> {
    match serde_json::from_str(body) {
        Ok(json) => Some(json),
        Err(error) => {
            tracing::error!(%error, "nitrate answered invalid JSON");
            None
        }
    }
}

fn parse_connectivity(body: &str) -> Option<NitrateConnectivity> {
    let Json::Object(map) = decode_json(body)? else {
        return None;
    };
    match map.get("licenses") {
        Some(Json::Bool(licenses)) => Some(NitrateConnectivity {
            licenses: *licenses,
        }),
        _ => None,
    }
}

fn parse_owned_organizations(body: &str) -> Option<Vec<OwnedOrganizationSummary>> {
    let Json::Array(items) = decode_json(body)? else {
        return None;
    };
    items.iter().map(parse_organization).collect()
}

fn parse_organization(value: &Json) -> Option<OwnedOrganizationSummary> {
    let Json::Object(map) = value else {
        return None;
    };
    let id = map
        .get("id")
        .and_then(Json::as_str)
        .and_then(|text| Uuid::parse_str(text).ok())?;
    let name = map.get("name").and_then(Json::as_str)?.to_owned();
    let slug = map.get("slug").and_then(Json::as_str)?.to_owned();
    let team_count = map.get("team-count").and_then(Json::as_i64)?;
    let member_count = map.get("member-count").and_then(Json::as_i64)?;
    let avatar_bg_url = match map.get("avatar-bg-url") {
        None | Some(Json::Null) => None,
        Some(Json::String(url)) => Some(url.clone()),
        Some(_) => return None,
    };
    let logo_id = match map.get("logo-id") {
        None | Some(Json::Null) => None,
        Some(Json::String(text)) => Some(Uuid::parse_str(text).ok()?),
        Some(_) => return None,
    };
    Some(OwnedOrganizationSummary {
        id,
        name,
        slug,
        team_count,
        member_count,
        avatar_bg_url,
        logo_id,
    })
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
        parse_warning(body)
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

    #[test]
    fn parses_connectivity() {
        assert_eq!(
            parse_connectivity(r#"{"licenses":true}"#),
            Some(NitrateConnectivity { licenses: true })
        );
        assert_eq!(
            parse_connectivity(r#"{"licenses":false,"extra":1}"#),
            Some(NitrateConnectivity { licenses: false })
        );
        for body in ["null", "{}", r#"{"licenses":"yes"}"#, "[]", "nope"] {
            assert_eq!(parse_connectivity(body), None, "{body}");
        }
    }

    #[test]
    fn parses_owned_organizations() {
        let rows = parse_owned_organizations(
            r#"[{"id":"00000000-0000-0000-0000-00000000000a",
                 "name":"Acme","slug":"acme","team-count":3,
                 "member-count":9,"avatar-bg-url":"https://a.example/bg",
                 "logo-id":"00000000-0000-0000-0000-00000000000b"}]"#,
        )
        .expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].team_count, 3);
        assert_eq!(rows[0].member_count, 9);
        assert_eq!(rows[0].logo_id, Some(Uuid::from_u128(0x0b)));
        assert_eq!(
            rows[0].avatar_bg_url.as_deref(),
            Some("https://a.example/bg")
        );
    }

    #[test]
    fn rejects_bad_organization_rows() {
        for body in [
            r#"{}"#,
            r#"[{"id":"nope","name":"a","slug":"a","team-count":1,"member-count":1}]"#,
            r#"[{"id":"00000000-0000-0000-0000-00000000000a","slug":"a","team-count":1,"member-count":1}]"#,
            r#"[{"id":"00000000-0000-0000-0000-00000000000a","name":"a","slug":"a","team-count":1.5,"member-count":1}]"#,
            r#"[{"id":"00000000-0000-0000-0000-00000000000a","name":"a","slug":"a","team-count":1,"member-count":1,"logo-id":7}]"#,
        ] {
            assert_eq!(parse_owned_organizations(body), None, "{body}");
        }
    }

    #[test]
    fn organization_values_add_the_custom_photo() {
        let organization = OwnedOrganizationSummary {
            id: Uuid::from_u128(1),
            name: "Acme".to_owned(),
            slug: "acme".to_owned(),
            team_count: 2,
            member_count: 4,
            avatar_bg_url: None,
            logo_id: Some(Uuid::from_u128(2)),
        };
        let value = organization_value(&organization, "http://penpot.example/");
        assert_eq!(
            value.get_kw("custom-photo").and_then(Value::as_str),
            Some("http://penpot.example/assets/by-id/00000000-0000-0000-0000-000000000002")
        );
        let value = organization_value(&organization, "http://penpot.example");
        assert_eq!(
            value.get_kw("custom-photo").and_then(Value::as_str),
            Some("http://penpot.example/assets/by-id/00000000-0000-0000-0000-000000000002")
        );
        let without_logo = OwnedOrganizationSummary {
            logo_id: None,
            ..organization
        };
        assert_eq!(
            organization_value(&without_logo, "http://penpot.example/").get_kw("custom-photo"),
            None
        );
    }

    #[tokio::test]
    async fn connectivity_uses_the_clojure_path() {
        let transport = FakeTransport::new(vec![response(200, r#"{"licenses":true}"#)]);
        let connectivity = client(Arc::clone(&transport))
            .connectivity()
            .await
            .expect("connectivity");
        assert_eq!(connectivity, Some(NitrateConnectivity { licenses: true }));
        let requests = transport.requests();
        assert_eq!(requests[0].uri, "http://nitrate.test/api/connectivity");
        assert!(requests[0]
            .headers
            .contains(&("x-profile-id".to_owned(), String::new())));
    }

    #[tokio::test]
    async fn owned_organizations_use_the_clojure_path() {
        let transport = FakeTransport::new(vec![response(
            200,
            r#"[{"id":"00000000-0000-0000-0000-00000000000a",
                 "name":"Acme","slug":"acme","team-count":1,"member-count":2}]"#,
        )]);
        let profile_id = Uuid::from_u128(5);
        let rows = client(Arc::clone(&transport))
            .owned_organizations_summary(profile_id)
            .await
            .expect("rows")
            .expect("some");
        assert_eq!(rows.len(), 1);
        assert_eq!(
            transport.requests()[0].uri,
            format!("http://nitrate.test/api/users/{profile_id}/owned-organizations-summary")
        );
    }
}
