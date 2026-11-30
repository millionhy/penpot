//! Convert decoded Transit values to plain JSON for outbound services.

use chrono::{TimeZone, Utc};
use serde_json::{json, Map, Value as JsonValue};
use transit::Value;

/// Convert one Transit value. Keyword keys lose their marker; UUIDs and
/// instants become strings, matching what the Clojure JSON encoder writes.
#[must_use]
pub fn to_json(value: &Value) -> JsonValue {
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
            JsonValue::Array(items.iter().map(to_json).collect())
        }
        Value::Set(items) | Value::OrderedSet(items) => {
            JsonValue::Array(items.iter().map(to_json).collect())
        }
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            let mut object = Map::new();
            for (key, value) in map.iter() {
                object.insert(key_text(key), to_json(value));
            }
            JsonValue::Object(object)
        }
        Value::Cmap(entries) => JsonValue::Array(
            entries
                .iter()
                .map(|(key, value)| json!([to_json(key), to_json(value)]))
                .collect(),
        ),
        Value::Quoted(value) | Value::WithMeta { value, .. } => to_json(value),
        Value::Pointer { id, .. } => to_json(id),
        Value::Tagged { rep, .. } => to_json(rep),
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
