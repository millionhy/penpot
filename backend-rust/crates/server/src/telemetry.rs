//! HTTP sink for the `telemetry` task.
//!
//! The Clojure task posts plain JSON with the instance id, version and one
//! `events` vector. Only status 206 or lower counts as delivered; any failure
//! leaves the batch for the next run.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use httpclient::{HttpRequest, SsrfPolicy, Transport};
use serde_json::{json, Map as JsonMap, Value as JsonValue};
use uuid::Uuid;
use worker::{LegacyStats, ServiceError, TelemetryEvent, TelemetryEventSink, TelemetryLegacySink};

use crate::transit_json::to_json;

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

/// Posts the legacy aggregate report and the newsletter fallback.
///
/// Clojure reports JVM heap figures and the local time-zone name. The Rust
/// port omits the heap values and only reports `user-tz` when `TZ` is set.
pub struct TelemetryLegacyHttpSink {
    transport: Arc<dyn Transport>,
    uri: String,
    version: String,
    instance_id: Option<Uuid>,
    public_uri: String,
    referer: Option<String>,
}

impl TelemetryLegacyHttpSink {
    /// Build the sink.
    #[must_use]
    pub fn new(
        transport: Arc<dyn Transport>,
        uri: impl Into<String>,
        version: impl Into<String>,
        instance_id: Option<Uuid>,
        public_uri: impl Into<String>,
        referer: Option<String>,
    ) -> Self {
        Self {
            transport,
            uri: uri.into(),
            version: version.into(),
            instance_id,
            public_uri: public_uri.into(),
            referer,
        }
    }

    fn payload(&self, stats: Option<&LegacyStats>, subscriptions: &[String]) -> JsonValue {
        let mut payload = JsonMap::new();
        payload.insert("type".into(), json!("telemetry-legacy-report"));
        payload.insert("version".into(), json!(self.version));
        if let Some(instance_id) = self.instance_id {
            payload.insert("instance-id".into(), json!(instance_id.to_string()));
        }
        if let Some(stats) = stats {
            payload.insert("stats".into(), self.stats_json(stats));
        }
        if !subscriptions.is_empty() {
            payload.insert("subscriptions".into(), json!(subscriptions));
        }
        JsonValue::Object(payload)
    }

    fn stats_json(&self, stats: &LegacyStats) -> JsonValue {
        let mut map = JsonMap::new();
        map.insert("public-uri".into(), json!(self.public_uri));
        if let Some(referer) = &self.referer {
            map.insert("referer".into(), json!(referer));
        }
        map.insert("total-teams".into(), json!(stats.total_teams));
        map.insert("total-projects".into(), json!(stats.total_projects));
        map.insert("total-files".into(), json!(stats.total_files));
        map.insert("total-users".into(), json!(stats.total_users));
        map.insert("total-fonts".into(), json!(stats.total_fonts));
        map.insert("total-comments".into(), json!(stats.total_comments));
        map.insert("total-file-changes".into(), json!(stats.total_file_changes));
        map.insert(
            "total-touched-files".into(),
            json!(stats.total_touched_files),
        );
        insert_optional(&mut map, "avg-projects-on-team", stats.avg_projects_on_team);
        insert_optional(&mut map, "max-projects-on-team", stats.max_projects_on_team);
        insert_optional(&mut map, "avg-files-on-project", stats.avg_files_on_project);
        insert_optional(&mut map, "max-files-on-project", stats.max_files_on_project);
        insert_optional(
            &mut map,
            "avg-comment-threads-on-file",
            stats.avg_comment_threads_on_file,
        );
        insert_optional(
            &mut map,
            "max-comment-threads-on-file",
            stats.max_comment_threads_on_file,
        );
        insert_optional(&mut map, "avg-users-on-team", stats.avg_users_on_team);
        insert_optional(&mut map, "max-users-on-team", stats.max_users_on_team);
        map.insert("email-domains".into(), json!(stats.email_domains));

        let mut counters = JsonMap::new();
        for (name, count) in &stats.event_counters {
            counters.insert(name.clone(), json!(count));
        }
        map.insert("total-accomulated-events".into(), json!(stats.total_events));
        map.insert("event-counters".into(), JsonValue::Object(counters));
        for (backend, count) in &stats.auth_backends {
            map.insert(format!("auth-backend-{backend}"), json!(count));
        }

        map.insert(
            "jvm-cpus".into(),
            json!(std::thread::available_parallelism().map_or(0, std::num::NonZeroUsize::get)),
        );
        map.insert("os-arch".into(), json!(std::env::consts::ARCH));
        map.insert("os-name".into(), json!(std::env::consts::OS));
        if let Ok(timezone) = std::env::var("TZ") {
            map.insert("user-tz".into(), json!(timezone));
        }
        JsonValue::Object(map)
    }
}

#[async_trait]
impl TelemetryLegacySink for TelemetryLegacyHttpSink {
    async fn send(
        &self,
        stats: Option<&LegacyStats>,
        subscriptions: &[String],
    ) -> Result<bool, ServiceError> {
        let request = HttpRequest {
            method: "POST".to_owned(),
            uri: self.uri.clone(),
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            body: self.payload(stats, subscriptions).to_string(),
            timeout: TELEMETRY_TIMEOUT,
        };
        match self.transport.send(request).await {
            Ok(response) if response.status <= 206 => Ok(true),
            Ok(response) => {
                tracing::warn!(
                    status = response.status,
                    body = %response.body,
                    "telemetry legacy report send failed"
                );
                Ok(false)
            }
            Err(error) => {
                tracing::warn!(%error, "telemetry legacy report send failed");
                Ok(false)
            }
        }
    }
}

fn insert_optional(map: &mut JsonMap<String, JsonValue>, key: &str, value: Option<i64>) {
    if let Some(value) = value {
        map.insert(key.to_owned(), json!(value));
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
    map.insert("props".into(), to_json(&event.props));
    map.insert("context".into(), to_json(&event.context));
    JsonValue::Object(map)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use httpclient::{HttpResponse, TransportError};
    use transit::Map;
    use transit::Value;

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

    fn stats() -> LegacyStats {
        LegacyStats {
            total_teams: 2,
            total_projects: 5,
            total_files: 11,
            total_users: 3,
            total_fonts: 4,
            total_comments: 6,
            total_file_changes: 7,
            total_touched_files: 2,
            avg_projects_on_team: Some(2),
            max_projects_on_team: Some(4),
            avg_files_on_project: Some(2),
            max_files_on_project: Some(6),
            avg_comment_threads_on_file: Some(0),
            max_comment_threads_on_file: Some(2),
            avg_users_on_team: Some(1),
            max_users_on_team: Some(3),
            email_domains: vec!["example.com".into()],
            auth_backends: vec![("penpot".into(), 2), ("ldap".into(), 1)],
            total_events: 9,
            event_counters: vec![("create-file".into(), 9)],
        }
    }

    fn legacy_sink(transport: Arc<RecordingTransport>) -> TelemetryLegacyHttpSink {
        TelemetryLegacyHttpSink::new(
            transport,
            "https://telemetry.test/",
            "0.1.0",
            Some(Uuid::from_u128(9)),
            "https://penpot.example/",
            Some("taiga".into()),
        )
    }

    #[tokio::test]
    async fn legacy_report_posts_aggregates_and_subscriptions() {
        let transport = Arc::new(RecordingTransport {
            status: 204,
            ..RecordingTransport::default()
        });

        assert!(legacy_sink(transport.clone())
            .send(Some(&stats()), &["member@example.com".into()])
            .await
            .unwrap());

        let requests = transport.requests.lock().expect("lock");
        let body: JsonValue = serde_json::from_str(&requests[0].body).expect("json");
        assert_eq!(body["type"], "telemetry-legacy-report");
        assert_eq!(body["version"], "0.1.0");
        assert_eq!(body["stats"]["referer"], "taiga");
        assert_eq!(body["stats"]["total-teams"], 2);
        assert_eq!(body["stats"]["avg-projects-on-team"], 2);
        assert_eq!(body["stats"]["email-domains"][0], "example.com");
        assert_eq!(body["stats"]["auth-backend-penpot"], 2);
        assert_eq!(body["stats"]["total-accomulated-events"], 9);
        assert_eq!(body["stats"]["event-counters"]["create-file"], 9);
        assert_eq!(body["stats"]["os-arch"], std::env::consts::ARCH);
        assert_eq!(body["subscriptions"][0], "member@example.com");
    }

    #[tokio::test]
    async fn newsletter_fallback_omits_stats() {
        let transport = Arc::new(RecordingTransport {
            status: 200,
            ..RecordingTransport::default()
        });

        assert!(legacy_sink(transport.clone())
            .send(None, &["member@example.com".into()])
            .await
            .unwrap());

        let requests = transport.requests.lock().expect("lock");
        let body: JsonValue = serde_json::from_str(&requests[0].body).expect("json");
        assert!(body.get("stats").is_none());
        assert_eq!(body["subscriptions"][0], "member@example.com");
    }
}
