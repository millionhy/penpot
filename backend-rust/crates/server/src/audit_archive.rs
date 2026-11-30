//! Nexus sink for `audit-log-archive`.
//!
//! The Clojure task posts one Transit JSON body with an `events` vector and
//! marks the chunk only on HTTP 204. This module keeps that contract behind
//! the `AuditArchiveSink` trait. The URI comes from deployment configuration,
//! so the transport uses the explicit unrestricted SSRF policy.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use httpclient::{HttpRequest, SsrfPolicy, Transport};
use transit::{Map, Value};
use worker::{AuditArchiveSink, AuditLogEvent, ServiceError};

const ARCHIVE_TIMEOUT: Duration = Duration::from_secs(12);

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
}
