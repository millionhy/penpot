//! Nexus sink for `audit-log-archive`.
//!
//! The Clojure task posts one Transit JSON body with an `events` vector and
//! marks the chunk only on HTTP 204. This module keeps that contract behind
//! the `AuditArchiveSink` trait. The URI comes from deployment configuration,
//! so the transport uses the explicit unrestricted SSRF policy.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use chrono::{TimeZone, Utc};
use httpclient::{HttpRequest, SsrfPolicy, Transport};
use serde_json::{json, Map as JsonMap};
use transit::{Map, Value};
use worker::{AuditArchiveSink, AuditLogEvent, ServiceError};

use crate::transit_json::to_json;

const ARCHIVE_TIMEOUT: Duration = Duration::from_secs(12);
const NITRATE_RETRIES: usize = 3;

/// The event names `archive_task.clj` mirrors to the admin console.
const NITRATE_EVENT_NAMES: &[&str] = &[
    "accept-organization-invitation",
    "accept-team-invitation",
    "accept-team-invitation-from",
    "add-member-to-organization",
    "add-team-to-organization",
    "cancel-organization-invitation",
    "change-organization-advanced-permission",
    "create-file",
    "create-organization",
    "create-organization-invitation",
    "create-project",
    "create-team",
    "create-team-access-request",
    "create-team-invitation",
    "create-team-invitations",
    "create-webhook",
    "delete-font",
    "delete-organization",
    "delete-project",
    "delete-team",
    "delete-team-invitation",
    "delete-team-member",
    "leave-team",
    "move-project",
    "move-team-to-organization",
    "organization-sso-auth-failed",
    "organization-sso-auth-started",
    "organization-sso-auth-succeeded",
    "permanently-delete-team-files",
    "remove-organization-team",
    "remove-team-from-organization",
    "rename-organization",
    "rename-project",
    "restore-deleted-team-files",
    "update-organization-invitation",
    "update-organization-permissions",
    "update-team-invitation",
    "update-team-invitation-role",
    "update-team-member-role",
    "update-team-photo",
    "verify-token",
];

/// Posts archive chunks to Nexus.
pub struct NexusAuditArchiveSink {
    transport: Arc<dyn Transport>,
    uri: String,
    shared_key: String,
    origin: String,
}

impl NexusAuditArchiveSink {
    /// Build the sink from the deployment configuration.
    #[must_use]
    pub fn new(
        transport: Arc<dyn Transport>,
        uri: impl Into<String>,
        shared_key: impl Into<String>,
        origin: impl Into<String>,
    ) -> Self {
        Self {
            transport,
            uri: uri.into(),
            shared_key: shared_key.into(),
            origin: origin.into(),
        }
    }

    /// Transport with the policy the archive endpoint needs.
    #[must_use]
    pub fn transport() -> httpclient::ReqwestTransport {
        httpclient::ReqwestTransport::new(SsrfPolicy::unrestricted())
    }
}

#[async_trait]
impl AuditArchiveSink for NexusAuditArchiveSink {
    async fn send(&self, events: &[AuditLogEvent]) -> Result<bool, ServiceError> {
        let body = transit::encode(&payload(events));
        let request = HttpRequest {
            method: "POST".to_owned(),
            uri: self.uri.clone(),
            headers: vec![
                (
                    "content-type".to_owned(),
                    "application/transit+json".to_owned(),
                ),
                ("origin".to_owned(), self.origin.clone()),
                (
                    "x-shared-key".to_owned(),
                    format!("nexus {}", self.shared_key),
                ),
            ],
            body,
            timeout: ARCHIVE_TIMEOUT,
        };
        match self.transport.send(request).await {
            Ok(response) if response.status == 204 => Ok(true),
            Ok(response) => {
                tracing::error!(
                    status = response.status,
                    body = %response.body,
                    "unable to archive audit events"
                );
                Ok(false)
            }
            Err(error) => {
                tracing::error!(%error, "unable to archive audit events");
                Ok(false)
            }
        }
    }
}

/// A sink used when the archive flags are off. It refuses every chunk, so no
/// row can be marked without a real destination.
pub struct DisabledAuditArchiveSink;

#[async_trait]
impl AuditArchiveSink for DisabledAuditArchiveSink {
    async fn send(&self, _events: &[AuditLogEvent]) -> Result<bool, ServiceError> {
        tracing::warn!("audit archive is not configured; leaving rows pending");
        Ok(false)
    }
}

/// Posts the subset of events that the admin console mirrors.
pub struct NitrateAuditArchiveSink {
    transport: Arc<dyn Transport>,
    uri: String,
    shared_key: String,
}

impl NitrateAuditArchiveSink {
    /// Build the sink around `<admin-console-uri>/api/audit-log`.
    #[must_use]
    pub fn new(
        transport: Arc<dyn Transport>,
        uri: impl Into<String>,
        shared_key: impl Into<String>,
    ) -> Self {
        Self {
            transport,
            uri: uri.into(),
            shared_key: shared_key.into(),
        }
    }
}

#[async_trait]
impl AuditArchiveSink for NitrateAuditArchiveSink {
    async fn send(&self, events: &[AuditLogEvent]) -> Result<bool, ServiceError> {
        let selected: Vec<_> = events
            .iter()
            .filter(|event| NITRATE_EVENT_NAMES.contains(&event.name.as_str()))
            .collect();
        if selected.is_empty() {
            return Ok(true);
        }

        let body = json!({
            "events": selected.into_iter().map(nitrate_event).collect::<Vec<_>>(),
        })
        .to_string();
        for attempt in 1..=NITRATE_RETRIES {
            let request = HttpRequest {
                method: "POST".to_owned(),
                uri: self.uri.clone(),
                headers: vec![
                    ("content-type".to_owned(), "application/json".to_owned()),
                    ("accept".to_owned(), "application/json".to_owned()),
                    ("x-shared-key".to_owned(), self.shared_key.clone()),
                ],
                body: body.clone(),
                timeout: ARCHIVE_TIMEOUT,
            };
            match self.transport.send(request).await {
                Ok(response) if (200..300).contains(&response.status) => return Ok(true),
                Ok(response) => {
                    tracing::error!(
                        status = response.status,
                        body = %response.body,
                        "nitrate audit mirror failed"
                    );
                    return Ok(false);
                }
                Err(error) if attempt < NITRATE_RETRIES => {
                    tracing::warn!(%error, attempt, "nitrate audit mirror retry");
                }
                Err(error) => {
                    tracing::error!(%error, "nitrate audit mirror failed");
                    return Ok(false);
                }
            }
        }
        Ok(false)
    }
}

/// Archives to nitrate first and Nexus second.
///
/// The Clojure task marks a chunk only when Nexus succeeds, and a nitrate
/// failure aborts the chunk before Nexus is called. With Nexus off, nitrate
/// success is enough to mark the chunk.
pub struct CompositeAuditArchiveSink {
    pub nitrate: Option<Arc<dyn AuditArchiveSink>>,
    pub nexus: Option<Arc<dyn AuditArchiveSink>>,
}

#[async_trait]
impl AuditArchiveSink for CompositeAuditArchiveSink {
    async fn send(&self, events: &[AuditLogEvent]) -> Result<bool, ServiceError> {
        if let Some(nitrate) = &self.nitrate {
            if !nitrate.send(events).await? {
                return Ok(false);
            }
        }
        match &self.nexus {
            Some(nexus) => nexus.send(events).await,
            None => Ok(true),
        }
    }
}

fn payload(events: &[AuditLogEvent]) -> Value {
    let mut root = Map::new();
    root.insert(
        Value::kw("events"),
        Value::Array(events.iter().map(event_value).collect()),
    );
    Value::Map(root)
}

fn event_value(event: &AuditLogEvent) -> Value {
    let mut map = Map::new();
    map.insert(Value::kw("type"), Value::str(&event.kind));
    map.insert(Value::kw("name"), Value::str(&event.name));
    map.insert(Value::kw("source"), Value::str(&event.source));
    map.insert(Value::kw("created-at"), Value::Instant(event.created_at_ms));
    map.insert(Value::kw("tracked-at"), Value::Instant(event.tracked_at_ms));
    if let Some(profile_id) = event.profile_id {
        map.insert(Value::kw("profile-id"), Value::Uuid(profile_id));
    }
    map.insert(Value::kw("ip-addr"), Value::str(&event.ip_addr));
    map.insert(Value::kw("props"), event.props.clone());
    map.insert(Value::kw("context"), event.context.clone());
    Value::Map(map)
}

fn nitrate_event(event: &AuditLogEvent) -> serde_json::Value {
    let mut map = JsonMap::new();
    map.insert("id".into(), json!(event.id.to_string()));
    map.insert("name".into(), json!(event.name));
    map.insert("type".into(), json!(event.kind));
    map.insert("source".into(), json!(event.source));
    map.insert("createdAt".into(), json!(instant(event.created_at_ms)));
    map.insert("trackedAt".into(), json!(instant(event.tracked_at_ms)));
    if let Some(profile_id) = event.profile_id {
        map.insert("profileId".into(), json!(profile_id.to_string()));
    }
    map.insert("ipAddr".into(), json!(event.ip_addr));
    map.insert("props".into(), to_json(&event.props));
    map.insert("context".into(), to_json(&event.context));
    serde_json::Value::Object(map)
}

fn instant(millis: i64) -> String {
    Utc.timestamp_millis_opt(millis)
        .single()
        .map_or_else(String::new, |instant| instant.to_rfc3339())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use httpclient::{HttpResponse, TransportError};
    use uuid::Uuid;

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

    fn event() -> AuditLogEvent {
        AuditLogEvent {
            id: Uuid::from_u128(1),
            name: "create-file".into(),
            source: "frontend".into(),
            kind: "action".into(),
            tracked_at_ms: 1_800_000_000_000,
            created_at_ms: 1_800_000_001_000,
            profile_id: Some(Uuid::from_u128(2)),
            ip_addr: "203.0.113.7".into(),
            props: Value::Map(Map::new()),
            context: Value::Map(Map::new()),
        }
    }

    #[tokio::test]
    async fn a_204_marks_the_chunk() {
        let transport = Arc::new(RecordingTransport {
            status: 204,
            ..RecordingTransport::default()
        });
        let sink = NexusAuditArchiveSink::new(
            transport.clone(),
            "https://nexus.test/audit",
            "secret",
            "https://penpot.test",
        );

        assert!(sink.send(&[event()]).await.unwrap());

        let requests = transport.requests.lock().expect("lock");
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].uri, "https://nexus.test/audit");
        assert!(requests[0]
            .headers
            .contains(&("x-shared-key".into(), "nexus secret".into())));
        assert!(requests[0].body.contains("\"~:events\""));
        assert!(requests[0].body.contains("\"~:name\""));
        assert!(requests[0].body.contains("create-file"));
    }

    #[tokio::test]
    async fn a_non_204_leaves_the_chunk_pending() {
        let transport = Arc::new(RecordingTransport {
            status: 500,
            ..RecordingTransport::default()
        });
        let sink =
            NexusAuditArchiveSink::new(transport, "https://nexus.test/audit", "secret", "origin");

        assert!(!sink.send(&[event()]).await.unwrap());
    }

    fn named_event(name: &str) -> AuditLogEvent {
        AuditLogEvent {
            name: name.into(),
            ..event()
        }
    }

    #[tokio::test]
    async fn nitrate_posts_only_mirrored_names_with_camel_case_keys() {
        let transport = Arc::new(RecordingTransport {
            status: 204,
            ..RecordingTransport::default()
        });
        let sink = NitrateAuditArchiveSink::new(
            transport.clone(),
            "https://admin.test/api/audit-log",
            "secret",
        );

        assert!(sink
            .send(&[named_event("create-file"), named_event("not-mirrored")])
            .await
            .unwrap());

        let requests = transport.requests.lock().expect("lock");
        let body: serde_json::Value = serde_json::from_str(&requests[0].body).expect("json");
        assert_eq!(body["events"].as_array().expect("events").len(), 1);
        assert_eq!(body["events"][0]["name"], "create-file");
        assert!(body["events"][0].get("profileId").is_some());
        assert!(body["events"][0].get("createdAt").is_some());
        assert!(requests[0]
            .headers
            .contains(&("x-shared-key".into(), "secret".into())));
    }

    #[tokio::test]
    async fn nitrate_rejects_a_server_error() {
        let transport = Arc::new(RecordingTransport {
            status: 500,
            ..RecordingTransport::default()
        });
        let sink =
            NitrateAuditArchiveSink::new(transport, "https://admin.test/api/audit-log", "secret");

        assert!(!sink.send(&[named_event("create-file")]).await.unwrap());
    }

    #[tokio::test]
    async fn composite_stops_when_nitrate_rejects() {
        let transport = Arc::new(RecordingTransport {
            status: 500,
            ..RecordingTransport::default()
        });
        let sink = CompositeAuditArchiveSink {
            nitrate: Some(Arc::new(NitrateAuditArchiveSink::new(
                transport.clone(),
                "https://admin.test/api/audit-log",
                "secret",
            ))),
            nexus: Some(Arc::new(NexusAuditArchiveSink::new(
                transport.clone(),
                "https://nexus.test/audit",
                "secret",
                "origin",
            ))),
        };

        assert!(!sink.send(&[named_event("create-file")]).await.unwrap());
        assert_eq!(transport.requests.lock().expect("lock").len(), 1);
    }

    #[tokio::test]
    async fn composite_marks_a_chunk_without_nexus() {
        let transport = Arc::new(RecordingTransport {
            status: 204,
            ..RecordingTransport::default()
        });
        let sink = CompositeAuditArchiveSink {
            nitrate: Some(Arc::new(NitrateAuditArchiveSink::new(
                transport,
                "https://admin.test/api/audit-log",
                "secret",
            ))),
            nexus: None,
        };

        assert!(sink.send(&[named_event("create-file")]).await.unwrap());
    }
}
