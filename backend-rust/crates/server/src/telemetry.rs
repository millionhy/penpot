//! HTTP sink for the `telemetry` task.
//!
//! The Clojure task posts plain JSON with the instance id, version and one
//! `events` vector. Only status 206 or lower counts as delivered; any failure
//! leaves the batch for the next run.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use chrono::{TimeZone, Utc};
use httpclient::{HttpRequest, SsrfPolicy, Transport};
use serde_json::{json, Map as JsonMap, Value as JsonValue};
use transit::Value;
use uuid::Uuid;
use worker::{ServiceError, TelemetryEvent, TelemetryEventSink};

const TELEMETRY_TIMEOUT: Duration = Duration::from_secs(20);

/// Posts telemetry event batches.
pub struct TelemetryHttpSink {
    transport: Arc<dyn Transport>,
    uri: String,
    version: String,
    instance_id: Option<Uuid>,
}

impl TelemetryHttpSink {
    /// Build the sink.
    #[must_use]
    pub fn new(
        transport: Arc<dyn Transport>,
        uri: impl Into<String>,
        version: impl Into<String>,
        instance_id: Option<Uuid>,
    ) -> Self {
        Self {
            transport,
            uri: uri.into(),
            version: version.into(),
            instance_id,
        }
    }

    /// Transport for the operator-configured telemetry endpoint.
    #[must_use]
    pub fn transport() -> httpclient::ReqwestTransport {
        httpclient::ReqwestTransport::new(SsrfPolicy::unrestricted())
    }
}

#[async_trait]
impl TelemetryEventSink for TelemetryHttpSink {
    async fn send(&self, events: &[TelemetryEvent]) -> Result<bool, ServiceError> {
        let mut payload = JsonMap::new();
        payload.insert("type".into(), json!("telemetry-events"));
        payload.insert("version".into(), json!(self.version));
        if let Some(instance_id) = self.instance_id {
            payload.insert("instance-id".into(), json!(instance_id.to_string()));
        }
        payload.insert(
            "events".into(),
            JsonValue::Array(events.iter().map(event_json).collect()),
        );

        let request = HttpRequest {
            method: "POST".to_owned(),
            uri: self.uri.clone(),
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            body: JsonValue::Object(payload).to_string(),
            timeout: TELEMETRY_TIMEOUT,
        };
        match self.transport.send(request).await {
            Ok(response) if response.status <= 206 => Ok(true),
            Ok(response) => {
                tracing::warn!(
                    status = response.status,
                    body = %response.body,
                    "telemetry event batch send failed"
                );
                Ok(false)
            }
            Err(error) => {
                tracing::warn!(%error, "telemetry event batch send failed");
                Ok(false)
            }
        }
    }
}

pub fn event_json(event: &TelemetryEvent) -> JsonValue {
    let mut map = JsonMap::new();
    map.insert("name".into(), json!(event.name));
    map.insert("type".into(), json!(event.kind));
    map.insert("source".into(), json!(event.source));
    map.insert("tracked-at".into(), json!(event.tracked_at()));
    if let Some(profile_id) = event.profile_id {
        map.insert("profile-id".into(), json!(profile_id.to_string()));
    }
    map.insert("props".into(), transit_json(&event.props));
    map.insert("context".into(), transit_json(&event.context));
    JsonValue::Object(map)
}

fn transit_json(value: &Value) -> JsonValue {
    match value {
        Value::Nil => JsonValue::Null,
        Value::Bool(value) => json!(value),
        Value::Integer(value) => json!(value),
        Value::Double(value) => json!(value),
        Value::Special(value) => json!(value.rep()),
        Value::Char(value) => json!(value.to_string()),
        Value::BigInteger(value) | Value::BigDecimal(value) => value
            .parse::<serde_json::Number>()
            .map_or_else(|_| json!(value), JsonValue::Number),
        Value::Keyword(value)
        | Value::Symbol(value)
        | Value::Str(value)
        | Value::VerboseInstant(value)
        | Value::Uri(value) => json!(value),
        Value::Binary(value) => json!(base64(value)),
        Value::Uuid(value) => json!(value.to_string()),
        Value::Instant(millis) => json!(instant(*millis)),
        Value::Duration(millis) => json!(millis),
        Value::List(items) | Value::Array(items) => {
            JsonValue::Array(items.iter().map(transit_json).collect())
        }
        Value::Set(items) | Value::OrderedSet(items) => {
            JsonValue::Array(items.iter().map(transit_json).collect())
        }
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            let mut object = JsonMap::new();
            for (key, value) in map.iter() {
                object.insert(key_text(key), transit_json(value));
            }
            JsonValue::Object(object)
        }
        Value::Cmap(entries) => JsonValue::Array(
            entries
                .iter()
                .map(|(key, value)| json!([transit_json(key), transit_json(value)]))
                .collect(),
        ),
        Value::Quoted(value) | Value::WithMeta { value, .. } => transit_json(value),
        Value::Pointer { id, .. } => transit_json(id),
        Value::Tagged { rep, .. } => transit_json(rep),
        Value::PathData(value) => json!(format!("{value:?}")),
    }
}

fn key_text(value: &Value) -> String {
    match value {
        Value::Keyword(value) | Value::Symbol(value) | Value::Str(value) => value.clone(),
        Value::Integer(value) => value.to_string(),
        other => other.to_string(),
    }
}

fn instant(millis: i64) -> String {
    Utc.timestamp_millis_opt(millis)
        .single()
        .map_or_else(String::new, |instant| instant.to_rfc3339())
}

fn base64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use httpclient::{HttpResponse, TransportError};
    use transit::Map;

    use super::*;

    #[derive(Default)]
    struct RecordingTransport {
        requests: Mutex<Vec<HttpRequest>>,
        status: u16,
    }

    #[async_trait]
    impl Transport for RecordingTransport {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
            self.requests.lock().expect("lock").push(request);
            Ok(HttpResponse {
                status: self.status,
                headers: Vec::new(),
                body: String::new(),
            })
        }
    }

    fn event() -> TelemetryEvent {
        let mut props = Map::new();
        props.insert(Value::kw("version"), Value::str("1.2.3"));
        props.insert(Value::kw("count"), Value::Integer(3));
        TelemetryEvent {
            id: Uuid::from_u128(1),
            name: "create-file".into(),
            kind: "action".into(),
            source: "telemetry:frontend".into(),
            tracked_at_ms: 1_800_000_000_000,
            profile_id: Some(Uuid::from_u128(2)),
            props: Value::Map(props),
            context: Value::Map(Map::new()),
        }
    }

    fn sink(transport: Arc<RecordingTransport>) -> TelemetryHttpSink {
        TelemetryHttpSink::new(
            transport,
            "https://telemetry.test/",
            "0.1.0",
            Some(Uuid::from_u128(9)),
        )
    }

    #[tokio::test]
    async fn a_206_posts_the_expected_json() {
        let transport = Arc::new(RecordingTransport {
            status: 206,
            ..RecordingTransport::default()
        });

        assert!(sink(transport.clone()).send(&[event()]).await.unwrap());

        let requests = transport.requests.lock().expect("lock");
        let body: JsonValue = serde_json::from_str(&requests[0].body).expect("json");
        assert_eq!(body["type"], "telemetry-events");
        assert_eq!(body["version"], "0.1.0");
        assert_eq!(body["instance-id"], Uuid::from_u128(9).to_string());
        assert_eq!(body["events"][0]["name"], "create-file");
        assert_eq!(body["events"][0]["props"]["version"], "1.2.3");
        assert_eq!(body["events"][0]["props"]["count"], 3);
    }

    #[tokio::test]
    async fn a_207_leaves_the_batch_pending() {
        let transport = Arc::new(RecordingTransport {
            status: 207,
            ..RecordingTransport::default()
        });

        assert!(!sink(transport).send(&[event()]).await.unwrap());
    }
}
