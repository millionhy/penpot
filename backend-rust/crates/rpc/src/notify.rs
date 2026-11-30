//! Publish hook for realtime notifications.
//!
//! The Clojure commands publish to the msgbus with `mbus/pub!` as part of a
//! mutation. The transport lives in the `ws` crate; this trait keeps `rpc`
//! free of that dependency while letting the runnable server inject a real
//! bus.

use async_trait::async_trait;
use transit::{Map, Value};
use uuid::Uuid;

/// Build a notification map from keyword/value pairs.
#[must_use]
pub fn message<const N: usize>(entries: [(Value, Value); N]) -> Map {
    let Value::Map(map) = Value::map(entries) else {
        unreachable!("Value::map always builds a map")
    };
    map
}

/// One-way publish to a logical msgbus topic.
///
/// Delivery is best effort, matching `mbus/pub!`: a failed publish must not
/// roll back a mutation that already committed. Implementations log their
/// own errors.
#[async_trait]
pub trait Notifier: Send + Sync {
    async fn publish(&self, topic: Uuid, message: Map);
}

/// Drops every message; the default used by tests and bus-less binaries.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopNotifier;

#[async_trait]
impl Notifier for NoopNotifier {
    async fn publish(&self, _topic: Uuid, _message: Map) {}
}
