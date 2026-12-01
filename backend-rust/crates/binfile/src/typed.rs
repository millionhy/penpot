//! Turn archive JSON back into the transit values file data stores.
//!
//! The writer runs every document through malli's JSON transformer: keyword
//! keys become kebab-case strings, UUIDs and instants become strings, and
//! keywords lose their marker. The reader cannot consult malli here, so the
//! conversion inverts the conventions instead:
//!
//! - object keys become keywords, except `svg-attrs` prop names, which keep
//!   their camelCase name
//! - values under the enum keys listed in [`KEYWORD_VALUE_KEYS`] become
//!   keywords
//! - `*-at` values that parse as RFC 3339 become instants
//! - other strings that parse as UUIDs become UUID values
//! - `touched` becomes a set of keywords
//!
//! Arrays become vectors. Penpot only stores sets in `touched`, `features`
//! and a few theme slots, so this covers the documents the importer reads.

use chrono::DateTime;
use serde_json::Value as Json;
use transit::Value;
use uuid::Uuid;

/// Keys whose string values are keywords in file data.
///
/// Taken from the shape, layout, text and shadow schemas under
/// `common/src/app/common/types`.
pub const KEYWORD_VALUE_KEYS: &[&str] = &[
    "action-type",
    "align-self",
    "blend-mode",
    "bool-type",
    "constraints-h",
    "constraints-v",
    "delay-type",
    "font-style",
    "grow-type",
    "justify-self",
    "layout",
    "layout-align-content",
    "layout-align-items",
    "layout-flex-dir",
    "layout-gap-type",
    "layout-grid-dir",
    "layout-item-align-self",
    "layout-item-h-sizing",
    "layout-item-margin-type",
    "layout-item-v-sizing",
    "layout-justify-content",
    "layout-justify-items",
    "layout-padding-type",
    "layout-wrap-type",
    "position",
    "position-relative-to",
    "stroke-alignment",
    "stroke-cap-end",
    "stroke-cap-start",
    "stroke-style",
    "style",
    "text-align",
    "text-direction",
    "trigger-type",
    "type",
    "vertical-align",
];

/// Convert one decoded JSON document into a transit value.
#[must_use]
pub fn value_from_json(value: &Json) -> Value {
    convert(value, None, Context::Normal)
}

/// Convert one decoded JSON document, treating it as the body of a shape
/// `svg-attrs` map.
#[must_use]
pub fn svg_attrs_from_json(value: &Json) -> Value {
    convert(value, None, Context::SvgAttrs)
}

/// Convert the file-level `plugin-data.json` document.
///
/// The schema is `[:map-of :keyword [:map-of :string :string]]`, so outer
/// keys become keywords and inner keys stay strings.
#[must_use]
pub fn plugin_data_from_json(value: &Json) -> Value {
    let Some(object) = value.as_object() else {
        return Value::Nil;
    };
    let mut result = transit::Map::new();
    for (plugin, data) in object {
        let inner = match data {
            Json::Object(entries) => {
                let mut map = transit::Map::new();
                for (key, value) in entries {
                    map.insert(
                        Value::Str(key.clone()),
                        convert(value, None, Context::Normal),
                    );
                }
                Value::Map(map)
            }
            other => convert(other, None, Context::Normal),
        };
        result.insert(Value::Keyword(kebab(plugin)), inner);
    }
    Value::Map(result)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    Normal,
    SvgAttrs,
}

fn convert(value: &Json, key: Option<&str>, context: Context) -> Value {
    match value {
        Json::Null => Value::Nil,
        Json::Bool(value) => Value::Bool(*value),
        Json::Number(number) => match number.as_i64() {
            Some(value) => Value::Integer(value),
            None => Value::Double(number.as_f64().unwrap_or_default()),
        },
        Json::String(text) => convert_string(text, key, context),
        Json::Array(items) => Value::vector(items.iter().map(|item| convert(item, None, context))),
        Json::Object(object) => Value::Map(
            object
                .iter()
                .map(|(key, item)| {
                    let key_name = if context == Context::SvgAttrs {
                        key.clone()
                    } else {
                        kebab(key)
                    };
                    let child = if context == Context::SvgAttrs || key_name == "svg-attrs" {
                        Context::SvgAttrs
                    } else {
                        Context::Normal
                    };
                    let value = match (key_name.as_str(), child) {
                        ("touched", Context::Normal) => touched_set(item),
                        _ => convert(item, Some(&key_name), child),
                    };
                    let key_value = if context == Context::Normal {
                        match Uuid::parse_str(&key_name) {
                            Ok(id) => Value::Uuid(id),
                            Err(_) => Value::Keyword(key_name),
                        }
                    } else {
                        Value::Keyword(key_name)
                    };
                    (key_value, value)
                })
                .collect(),
        ),
    }
}

fn convert_string(text: &str, key: Option<&str>, context: Context) -> Value {
    if context == Context::Normal {
        if let Some(key) = key {
            if KEYWORD_VALUE_KEYS.contains(&key) {
                return Value::Keyword(text.to_owned());
            }
            if key.ends_with("-at") {
                if let Ok(instant) = DateTime::parse_from_rfc3339(text) {
                    return Value::Instant(instant.timestamp_millis());
                }
            }
        }
        if let Ok(id) = Uuid::parse_str(text) {
            return Value::Uuid(id);
        }
    }
    Value::Str(text.to_owned())
}

fn touched_set(value: &Json) -> Value {
    let Some(items) = value.as_array() else {
        return convert(value, None, Context::Normal);
    };
    let mut set = transit::Set::new();
    for item in items {
        if let Some(name) = item.as_str() {
            set.insert(Value::Keyword(kebab(name)));
        }
    }
    Value::Set(set)
}

/// The value-side companion of `json::kebab_key`.
fn kebab(name: &str) -> String {
    crate::json::kebab_key(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHAPE: &str = "ce3641bd-48c8-804c-8008-b54d35cc6f80";
    const FILE: &str = "e107d05f-5f14-8095-8008-b53f45328894";
    const COLOR: &str = "1fe6b5d0-c070-8052-8004-9a6e0032f3b3";
    const PAGE: &str = "fc80ab5f-1bf2-817c-8008-b5408f039100";

    #[test]
    fn converts_the_exported_shape_fixture() {
        let json = serde_json::json!({
            "id": SHAPE,
            "name": "Ellipse 8 (Stroke)",
            "type": "path",
            "blendMode": "normal",
            "parentId": "00000000-0000-0000-0000-000000000000",
            "frameId": "00000000-0000-0000-0000-000000000000",
            "pageId": PAGE,
            "rotation": 0,
            "flipX": null,
            "hidden": false,
            "svgAttrs": {"fillRule": "evenodd"},
            "fills": [{
                "fillColor": "#007ca5",
                "fillColorRefFile": FILE,
                "fillColorRefId": COLOR,
                "fillOpacity": 1
            }]
        });
        let value = value_from_json(&json);
        let Value::Map(map) = &value else {
            panic!("expected a map")
        };

        assert_eq!(map.get(&Value::kw("type")), Some(&Value::kw("path")));
        assert_eq!(
            map.get(&Value::kw("blend-mode")),
            Some(&Value::kw("normal"))
        );
        assert_eq!(
            map.get(&Value::kw("id")),
            Some(&Value::Uuid(Uuid::parse_str(SHAPE).expect("shape")))
        );
        assert_eq!(map.get(&Value::kw("rotation")), Some(&Value::Integer(0)));
        assert_eq!(map.get(&Value::kw("flip-x")), Some(&Value::Nil));

        let Some(Value::List(fills)) = map.get(&Value::kw("fills")) else {
            panic!("expected fills")
        };
        let fill = fills.first().expect("fill");
        let Value::Map(fill) = fill else {
            panic!("expected fill map")
        };
        assert_eq!(
            fill.get(&Value::kw("fill-color")),
            Some(&Value::str("#007ca5"))
        );
        assert_eq!(
            fill.get(&Value::kw("fill-color-ref-file")),
            Some(&Value::Uuid(Uuid::parse_str(FILE).expect("file")))
        );
        assert_eq!(
            fill.get(&Value::kw("fill-opacity")),
            Some(&Value::Integer(1))
        );

        let Some(Value::Map(attrs)) = map.get(&Value::kw("svg-attrs")) else {
            panic!("expected svg attrs")
        };
        assert_eq!(
            attrs.get(&Value::kw("fillRule")),
            Some(&Value::str("evenodd"))
        );
    }

    #[test]
    fn converts_instants_under_at_keys() {
        let json = serde_json::json!({
            "createdAt": "2026-09-28T12:16:21.518032Z",
            "syncedAt": "2026-09-28T12:16:21Z",
            "name": "2026-09-28T12:16:21Z"
        });
        let Value::Map(map) = value_from_json(&json) else {
            panic!("expected a map")
        };

        let expected = DateTime::parse_from_rfc3339("2026-09-28T12:16:21.518032Z")
            .expect("instant")
            .timestamp_millis();
        assert_eq!(
            map.get(&Value::kw("created-at")),
            Some(&Value::Instant(expected))
        );
        assert!(matches!(
            map.get(&Value::kw("synced-at")),
            Some(Value::Instant(_))
        ));
        // Only `*-at` keys take the instant form.
        assert!(matches!(map.get(&Value::kw("name")), Some(Value::Str(_))));
    }

    #[test]
    fn converts_touched_to_a_keyword_set() {
        let json = serde_json::json!({"touched": ["positionData", "fills"]});
        let Value::Map(map) = value_from_json(&json) else {
            panic!("expected a map")
        };
        let Some(Value::Set(set)) = map.get(&Value::kw("touched")) else {
            panic!("expected a set")
        };
        assert!(set.contains(&Value::kw("position-data")));
        assert!(set.contains(&Value::kw("fills")));
    }

    #[test]
    fn keeps_plain_strings_and_numbers() {
        let json = serde_json::json!({
            "name": "Rect 1",
            "opacity": 0.5,
            "proportionLock": false,
            "strokes": [],
            "layoutFlexDir": "row-reverse"
        });
        let Value::Map(map) = value_from_json(&json) else {
            panic!("expected a map")
        };

        assert_eq!(map.get(&Value::kw("name")), Some(&Value::str("Rect 1")));
        assert_eq!(map.get(&Value::kw("opacity")), Some(&Value::Double(0.5)));
        assert_eq!(
            map.get(&Value::kw("proportion-lock")),
            Some(&Value::Bool(false))
        );
        assert_eq!(
            map.get(&Value::kw("layout-flex-dir")),
            Some(&Value::kw("row-reverse"))
        );
    }

    #[test]
    fn uuid_shaped_keys_become_uuid_keys() {
        let json = serde_json::json!({
            "objects": {
                SHAPE: {"id": SHAPE, "type": "rect"},
                "not-a-uuid": {"id": SHAPE}
            }
        });
        let Value::Map(map) = value_from_json(&json) else {
            panic!("expected a map")
        };
        let Some(Value::Map(objects)) = map.get(&Value::kw("objects")) else {
            panic!("expected objects")
        };

        assert!(objects
            .get(&Value::Uuid(Uuid::parse_str(SHAPE).expect("shape")))
            .is_some());
        assert!(objects.get(&Value::kw("not-a-uuid")).is_some());
    }

    #[test]
    fn plugin_data_keeps_string_inner_keys() {
        let json = serde_json::json!({
            "pluginKey": {"fooBar": "value"}
        });
        let Value::Map(map) = plugin_data_from_json(&json) else {
            panic!("expected a map")
        };
        let Some(Value::Map(entry)) = map.get(&Value::kw("plugin-key")) else {
            panic!("expected plugin entry")
        };

        assert_eq!(entry.get(&Value::str("fooBar")), Some(&Value::str("value")));
    }
}
