//! Transit value to JSON document conversion for the binfile export.
//!
//! `app.binfile.v3` writes through `clojure.data.json/write` with
//! `:key-fn json/write-camel-key`. That means keyword keys become
//! lowerCamelCase, keyword values lose the colon, UUIDs and instants become
//! strings, and sets become arrays. Malli's JSON encoder contributes the
//! value rules (it leaves keyword/symbol names alone for values).

use std::fmt;

use base64::Engine;
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Map as JsonMap, Value as Json};
use transit::{PathSegment, SegmentKind, Value};

/// A value the export cannot represent as JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonError {
    /// `##NaN` / `##Inf` / `##-Inf` have no JSON form.
    NonFinite,
    /// A tagged value whose tag the exporter does not know.
    UnsupportedTag(String),
    /// A number written as text that JSON cannot parse.
    MalformedNumber(String),
    /// A map key that is not a scalar.
    UnsupportedKey(String),
}

impl fmt::Display for JsonError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => write!(formatter, "a non-finite number cannot be written"),
            Self::UnsupportedTag(tag) => write!(formatter, "unsupported tagged value `{tag}`"),
            Self::MalformedNumber(text) => write!(formatter, "malformed number `{text}`"),
            Self::UnsupportedKey(kind) => write!(formatter, "unsupported map key `{kind}`"),
        }
    }
}

impl std::error::Error for JsonError {}

/// `json/write-camel-key` for the key shapes Penpot uses.
///
/// `page-id` becomes `pageId`, `is-shared` becomes `isShared`, and a key with
/// no separator keeps its case (`fooBar` stays `fooBar`).
#[must_use]
pub fn camel_key(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper = false;
    for ch in name.chars() {
        if matches!(ch, '-' | '_' | ' ' | '/') {
            upper = !out.is_empty();
            continue;
        }
        if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// `json/read-kebab-key` for the key shapes Penpot uses.
///
/// `pageId` becomes `page-id`, `isShared` becomes `is-shared`, and keys with
/// a namespace separator are left alone.
#[must_use]
pub fn kebab_key(name: &str) -> String {
    if name.contains('/') {
        return name.to_owned();
    }
    let mut out = String::with_capacity(name.len() + 4);
    for ch in name.chars() {
        if matches!(ch, '_' | ' ') {
            out.push('-');
        } else if ch.is_uppercase() {
            if !out.is_empty() && !out.ends_with('-') {
                out.push('-');
            }
            out.extend(ch.to_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// Rewrite every object key to kebab-case, as `read-entry` does before the
/// malli decoder runs.
///
/// `svg-attrs` keeps camelCase prop names; `clean-shape-post-decode` restores
/// them in Clojure, and skipping the rewrite here has the same effect.
pub fn kebabize(value: &mut Json) {
    match value {
        Json::Object(object) => {
            let mut rewritten = JsonMap::with_capacity(object.len());
            for (key, mut item) in std::mem::take(object) {
                let key = kebab_key(&key);
                let keep_case = key == "svg-attrs";
                if !keep_case {
                    kebabize(&mut item);
                }
                rewritten.insert(key, item);
            }
            *object = rewritten;
        }
        Json::Array(items) => {
            for item in items {
                kebabize(item);
            }
        }
        _ => {}
    }
}

/// Encode one transit value as the JSON the archive stores.
///
/// # Errors
///
/// Returns [`JsonError`] for non-finite numbers, unknown tags and keys that
/// are not scalars.
pub fn to_json(value: &Value) -> Result<Json, JsonError> {
    Ok(match value {
        Value::Nil => Json::Null,
        Value::Bool(value) => Json::Bool(*value),
        Value::Integer(value) => Json::from(*value),
        Value::Double(value) => number(*value)?,
        Value::Special(_) => return Err(JsonError::NonFinite),
        Value::Char(value) => Json::String(value.to_string()),
        Value::BigInteger(text) | Value::BigDecimal(text) => json_number(text)?,
        Value::Keyword(name) | Value::Symbol(name) => Json::String(name.clone()),
        Value::Str(text) | Value::VerboseInstant(text) | Value::Uri(text) => {
            Json::String(text.clone())
        }
        Value::Binary(bytes) => {
            Json::String(base64::engine::general_purpose::STANDARD.encode(bytes))
        }
        Value::Uuid(id) => Json::String(id.to_string()),
        Value::Instant(ms) => Json::String(instant_text(*ms)),
        Value::Duration(ms) => Json::from(*ms),
        Value::List(items) | Value::Array(items) => {
            Json::Array(items.iter().map(to_json).collect::<Result<_, _>>()?)
        }
        Value::Set(items) | Value::OrderedSet(items) => {
            Json::Array(items.iter().map(to_json).collect::<Result<_, _>>()?)
        }
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => object(map.iter())?,
        Value::Cmap(entries) => object(entries.iter().map(|(key, value)| (key, value)))?,
        Value::Quoted(inner) => to_json(inner)?,
        Value::WithMeta { value, .. } => to_json(value)?,
        Value::Pointer { id, .. } => to_json(id)?,
        Value::PathData(path) => {
            Json::Array(path.segments().iter().map(segment_json).collect::<Vec<_>>())
        }
        Value::Tagged { tag, .. } => return Err(JsonError::UnsupportedTag(tag.clone())),
    })
}

fn object<'a>(entries: impl Iterator<Item = (&'a Value, &'a Value)>) -> Result<Json, JsonError> {
    let mut map = JsonMap::new();
    for (key, value) in entries {
        map.insert(key_text(key)?, to_json(value)?);
    }
    Ok(Json::Object(map))
}

fn key_text(key: &Value) -> Result<String, JsonError> {
    Ok(match key {
        Value::Keyword(name) | Value::Symbol(name) => camel_key(name),
        Value::Str(text) => text.clone(),
        Value::Integer(value) => value.to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Uuid(id) => id.to_string(),
        Value::Instant(ms) => instant_text(*ms),
        other => return Err(JsonError::UnsupportedKey(kind(other))),
    })
}

fn kind(value: &Value) -> String {
    match value {
        Value::Nil => "nil".to_owned(),
        Value::Bool(_) => "boolean".to_owned(),
        Value::Integer(_) => "integer".to_owned(),
        Value::Double(_) => "double".to_owned(),
        Value::Keyword(name) => format!(":{name}"),
        Value::Str(text) => format!("\"{text}\""),
        _ => "composite".to_owned(),
    }
}

fn number(value: f64) -> Result<Json, JsonError> {
    if value.is_finite() {
        Ok(Json::from(value))
    } else {
        Err(JsonError::NonFinite)
    }
}

fn json_number(text: &str) -> Result<Json, JsonError> {
    serde_json::from_str::<Json>(text).map_err(|_| JsonError::MalformedNumber(text.to_owned()))
}

/// `java.time.Instant.toString`: fractional seconds only when non-zero, with
/// groups of 3, 6 or 9 digits.
fn instant_text(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|instant| instant.to_rfc3339_opts(SecondsFormat::AutoSi, true))
        .unwrap_or_default()
}

fn segment_json(segment: &PathSegment) -> Json {
    let mut map = JsonMap::new();
    let command = match segment.kind {
        SegmentKind::MoveTo => "move-to",
        SegmentKind::LineTo => "line-to",
        SegmentKind::CurveTo => "curve-to",
        SegmentKind::ClosePath => "close-path",
    };
    map.insert("command".to_owned(), Json::from(command));
    match segment.kind {
        SegmentKind::ClosePath => {}
        SegmentKind::MoveTo | SegmentKind::LineTo => {
            map.insert("x".to_owned(), f32_json(segment.x));
            map.insert("y".to_owned(), f32_json(segment.y));
        }
        SegmentKind::CurveTo => {
            map.insert("x".to_owned(), f32_json(segment.x));
            map.insert("y".to_owned(), f32_json(segment.y));
            map.insert("c1x".to_owned(), f32_json(segment.c1x));
            map.insert("c1y".to_owned(), f32_json(segment.c1y));
            map.insert("c2x".to_owned(), f32_json(segment.c2x));
            map.insert("c2y".to_owned(), f32_json(segment.c2y));
        }
    }
    Json::Object(map)
}

/// Keep the float32 shortest form (`10.1`, not `10.100000381469727`) while
/// still writing whole values as floats (`1.0`), the way Jackson does.
fn f32_json(value: f32) -> Json {
    let mut text = format!("{value}");
    if !text.contains(['.', 'e', 'E']) {
        text.push_str(".0");
    }
    serde_json::from_str(&text).unwrap_or(Json::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use transit::{Map, PathData, Set};

    fn object_of(entries: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
        let mut map = Map::new();
        for (key, value) in entries {
            map.insert(Value::kw(key), value);
        }
        Value::Map(map)
    }

    #[test]
    fn camel_keys_follow_the_penpot_writer() {
        assert_eq!(camel_key("page-id"), "pageId");
        assert_eq!(camel_key("is-shared"), "isShared");
        assert_eq!(camel_key("x"), "x");
        assert_eq!(camel_key("fooBar"), "fooBar");
        assert_eq!(camel_key("penpot/pointer"), "penpotPointer");
        assert_eq!(camel_key("grow_type"), "growType");
    }

    #[test]
    fn kebab_keys_undo_the_writer() {
        assert_eq!(kebab_key("pageId"), "page-id");
        assert_eq!(kebab_key("isShared"), "is-shared");
        assert_eq!(kebab_key("x"), "x");
        assert_eq!(kebab_key("already-kebab"), "already-kebab");
        assert_eq!(kebab_key("penpot/pointer"), "penpot/pointer");
        assert_eq!(kebab_key("growType"), "grow-type");
    }

    #[test]
    fn kebabize_rewrites_nested_keys_but_keeps_svg_props() {
        let mut value = serde_json::json!({
            "pageId": "p",
            "strokeColorRefId": "c",
            "child": [{"fooBar": 1}],
            "svgAttrs": {"strokeWidth": 2}
        });
        kebabize(&mut value);

        assert_eq!(value["page-id"], Json::String(String::from("p")));
        assert_eq!(
            value["stroke-color-ref-id"],
            Json::String(String::from("c"))
        );
        assert_eq!(value["child"][0]["foo-bar"], Json::from(1));
        assert_eq!(value["svg-attrs"]["strokeWidth"], Json::from(2));
    }

    #[test]
    fn keywords_and_symbols_lose_their_marker() {
        assert_eq!(
            to_json(&Value::kw("stroke-alignment")).expect("json"),
            Json::from("stroke-alignment")
        );
        assert_eq!(
            to_json(&Value::Symbol("foo".to_owned())).expect("json"),
            Json::from("foo")
        );
    }

    #[test]
    fn uuids_and_instants_become_strings() {
        let id = uuid::Uuid::nil();
        assert_eq!(
            to_json(&Value::Uuid(id)).expect("json"),
            Json::from("00000000-0000-0000-0000-000000000000")
        );
        assert_eq!(
            to_json(&Value::Instant(0)).expect("json"),
            Json::from("1970-01-01T00:00:00Z")
        );
        assert_eq!(
            to_json(&Value::Instant(1_700_000_000_123)).expect("json"),
            Json::from("2023-11-14T22:13:20.123Z")
        );
    }

    #[test]
    fn maps_use_camel_keys_recursively() {
        let value = object_of([
            ("page-id", Value::Uuid(uuid::Uuid::nil())),
            (
                "selrect",
                object_of([("x", Value::Double(1.5)), ("y", Value::Double(2.0))]),
            ),
            ("is-shared", Value::Bool(true)),
        ]);
        let json = to_json(&value).expect("json");
        assert_eq!(json["isShared"], Json::Bool(true));
        assert_eq!(json["selrect"]["x"], Json::from(1.5));
        assert_eq!(json["pageId"], Json::from(uuid::Uuid::nil().to_string()));
        assert!(json.get("page-id").is_none());
    }

    #[test]
    fn string_keys_are_left_alone() {
        let mut map = Map::new();
        map.insert(Value::str("foo-bar"), Value::Integer(1));
        let json = to_json(&Value::Map(map)).expect("json");
        assert_eq!(json["foo-bar"], Json::from(1));
        assert!(json.get("fooBar").is_none());
    }

    #[test]
    fn sets_and_vectors_become_arrays() {
        let set: Set = [Value::str("a"), Value::str("b")].into_iter().collect();
        assert_eq!(
            to_json(&Value::Set(set)).expect("json"),
            Json::Array(vec![Json::from("a"), Json::from("b")])
        );
        assert_eq!(
            to_json(&Value::vector([Value::Integer(1)])).expect("json"),
            Json::Array(vec![Json::from(1)])
        );
    }

    #[test]
    fn non_finite_numbers_and_unknown_tags_are_rejected() {
        assert_eq!(
            to_json(&Value::Special(transit::SpecialDouble::NotANumber)),
            Err(JsonError::NonFinite)
        );
        assert_eq!(
            to_json(&Value::tagged("penpot/unknown", Value::Nil)),
            Err(JsonError::UnsupportedTag("penpot/unknown".to_owned()))
        );
    }

    #[test]
    fn path_data_becomes_segment_maps() {
        let mut bytes = segment_bytes(1, [0.0, 0.0, 0.0, 0.0, 1.0, 2.0]).to_vec();
        bytes.extend_from_slice(&segment_bytes(4, [0.0; 6]));

        let json = to_json(&Value::PathData(PathData::from_bytes(bytes))).expect("json");
        assert_eq!(json[0]["command"], Json::from("move-to"));
        assert_eq!(json[0]["x"], Json::from(1.0));
        assert_eq!(json[0]["y"], Json::from(2.0));
        assert_eq!(json[1]["command"], Json::from("close-path"));
        assert!(json[1].get("x").is_none());
    }

    /// One 28-byte segment: command, then c1x/c1y/c2x/c2y/x/y.
    fn segment_bytes(command: i16, values: [f32; 6]) -> [u8; 28] {
        let mut segment = [0u8; 28];
        segment[0..2].copy_from_slice(&command.to_le_bytes());
        for (index, value) in values.iter().enumerate() {
            let offset = 4 + index * 4;
            segment[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        segment
    }

    #[test]
    fn binary_values_use_base64() {
        assert_eq!(
            to_json(&Value::Binary(vec![1, 2, 3])).expect("json"),
            Json::from("AQID")
        );
    }
}
