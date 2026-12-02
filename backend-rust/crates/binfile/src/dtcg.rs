//! Multi-set DTCG export for the file token library.
//!
//! Mirrors `app.common.types.tokens-lib/export-dtcg-json`. The internal
//! library is a `penpot/tokens-lib` tagged value holding the sets tree, the
//! themes tree and the active theme paths. The binfile archive stores the
//! DTCG document under `files/<id>/tokens.json`, so this module flattens the
//! internal sets and converts token values back to their DTCG keys.

use serde_json::{Map as JsonMap, Value as Json};
use transit::{Map as TransitMap, Value};

use crate::json::{to_json, JsonError};

const LIB_TAG: &str = "penpot/tokens-lib";
const SET_TAG: &str = "penpot/token-set";
const THEME_TAG: &str = "penpot/token-theme";
const HIDDEN_THEME_NAME: &str = "__PENPOT__HIDDEN__TOKEN__THEME__";

/// Convert a token library into the multi-set DTCG document.
///
/// Returns `None` for an empty library (no sets and only the hidden theme),
/// matching `export-dtcg-json`, which yields `nil` and makes the exporter
/// skip `tokens.json` entirely. A value that is already a DTCG document is
/// passed through, so files imported from a binfile keep their tokens.
///
/// # Errors
///
/// Fails on values the JSON encoder cannot represent, such as an unsupported
/// tagged value inside a token value.
pub fn export_dtcg(tokens: &Value) -> Result<Option<Json>, JsonError> {
    let Some(library) = Library::parse(tokens) else {
        return Ok(Some(to_json(tokens)?));
    };
    let sets = library.sets();
    let themes = library.themes();
    if sets.is_empty() && themes.iter().all(Theme::hidden) {
        return Ok(None);
    }

    let active = library.active_names();
    let mut document = JsonMap::new();
    let mut ordered_names = Vec::with_capacity(sets.len());
    for (name, tokens) in &sets {
        ordered_names.push(Json::String(name.clone()));
        document.insert(name.clone(), tokens_tree(tokens)?);
    }

    let exported_themes = themes
        .iter()
        .filter(|theme| !theme.hidden())
        .map(theme_json)
        .collect();
    document.insert("$themes".to_owned(), Json::Array(exported_themes));

    let mut active_themes = Vec::new();
    let mut active_sets: Vec<Json> = Vec::new();
    for theme in &themes {
        if active.contains(&theme.path()) {
            for name in &theme.sets {
                let value = Json::String(name.clone());
                if !active_sets.contains(&value) {
                    active_sets.push(value);
                }
            }
            if !theme.hidden() {
                active_themes.push(Json::String(theme.path()));
            }
        }
    }

    let mut metadata = JsonMap::new();
    metadata.insert("tokenSetOrder".to_owned(), Json::Array(ordered_names));
    metadata.insert("activeThemes".to_owned(), Json::Array(active_themes));
    metadata.insert("activeSets".to_owned(), Json::Array(active_sets));
    document.insert("$metadata".to_owned(), Json::Object(metadata));

    Ok(Some(Json::Object(document)))
}

/// The three internal library fields, in the shapes the tagged value uses.
struct Library<'a> {
    sets: Option<&'a Value>,
    themes: Option<&'a Value>,
    active: Option<&'a Value>,
}

impl<'a> Library<'a> {
    fn parse(value: &'a Value) -> Option<Self> {
        match value {
            Value::Tagged { tag, rep } if tag.starts_with(LIB_TAG) => match &**rep {
                Value::List(items) | Value::Array(items) => {
                    let [sets, themes, active] = items.as_slice() else {
                        return None;
                    };
                    Some(Self {
                        sets: Some(sets),
                        themes: Some(themes),
                        active: Some(active),
                    })
                }
                Value::Map(map) | Value::OrderedMap(map) => Some(Self::from_map(map)),
                _ => None,
            },
            Value::Map(map) | Value::OrderedMap(map)
                if map.get_kw("sets").is_some() || map.get_kw("themes").is_some() =>
            {
                Some(Self::from_map(map))
            }
            _ => None,
        }
    }

    fn from_map(map: &'a TransitMap) -> Self {
        Self {
            sets: map.get_kw("sets"),
            themes: map.get_kw("themes"),
            active: map.get_kw("active-themes"),
        }
    }

    fn sets(&self) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        if let Some(sets) = self.sets {
            collect_sets(sets, &mut out);
        }
        out
    }

    fn themes(&self) -> Vec<Theme> {
        let mut out = Vec::new();
        if let Some(themes) = self.themes {
            collect_themes(themes, &mut out);
        }
        out
    }

    fn active_names(&self) -> Vec<String> {
        self.active
            .and_then(Value::items)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| item.as_str().map(ToOwned::to_owned))
            .collect()
    }
}

fn collect_sets(node: &Value, out: &mut Vec<(String, Value)>) {
    if is_tagged(node, SET_TAG) {
        let payload = payload(node);
        let name = payload
            .and_then(|map| map.get_kw("name"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let tokens = payload
            .and_then(|map| map.get_kw("tokens"))
            .cloned()
            .unwrap_or_else(|| Value::OrderedMap(TransitMap::new()));
        out.push((name, tokens));
        return;
    }
    if let Some(map) = node.as_map() {
        for child in map.values() {
            collect_sets(child, out);
        }
    }
}

struct Theme {
    name: String,
    group: Option<String>,
    description: Option<String>,
    external_id: Option<String>,
    is_source: Option<bool>,
    sets: Vec<String>,
}

impl Theme {
    fn hidden(&self) -> bool {
        self.name == HIDDEN_THEME_NAME
    }

    fn path(&self) -> String {
        format!(
            "{}/{}",
            self.group.as_deref().unwrap_or_default(),
            self.name
        )
    }
}

fn collect_themes(node: &Value, out: &mut Vec<Theme>) {
    if is_tagged(node, THEME_TAG) {
        let Some(map) = payload(node) else {
            return;
        };
        let name = map
            .get_kw("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let sets = map
            .get_kw("sets")
            .and_then(Value::items)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| item.as_str().map(ToOwned::to_owned))
            .collect();
        out.push(Theme {
            name,
            group: field_str(map, "group"),
            description: field_str(map, "description"),
            external_id: field_str(map, "external-id"),
            is_source: match map.get_kw("is-source") {
                Some(Value::Bool(value)) => Some(*value),
                _ => None,
            },
            sets,
        });
        return;
    }
    if let Some(map) = node.as_map() {
        for child in map.values() {
            collect_themes(child, out);
        }
    }
}

fn theme_json(theme: &Theme) -> Json {
    let mut map = JsonMap::new();
    if let Some(id) = &theme.external_id {
        map.insert("id".to_owned(), Json::String(id.clone()));
    }
    map.insert("name".to_owned(), Json::String(theme.name.clone()));
    if let Some(group) = &theme.group {
        map.insert("group".to_owned(), Json::String(group.clone()));
    }
    if let Some(description) = &theme.description {
        map.insert("description".to_owned(), Json::String(description.clone()));
    }
    if let Some(is_source) = theme.is_source {
        map.insert("isSource".to_owned(), Json::Bool(is_source));
    }
    let mut sets = JsonMap::new();
    for name in &theme.sets {
        sets.insert(name.clone(), Json::String("enabled".to_owned()));
    }
    map.insert("selectedTokenSets".to_owned(), Json::Object(sets));
    Json::Object(map)
}

fn tokens_tree(tokens: &Value) -> Result<Json, JsonError> {
    let mut root = JsonMap::new();
    let Some(map) = tokens.as_map() else {
        return Ok(Json::Object(root));
    };
    for (key, token) in map.iter() {
        let name = payload(token)
            .and_then(|map| map.get_kw("name"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .or_else(|| key.as_str().map(ToOwned::to_owned))
            .unwrap_or_default();
        let path: Vec<&str> = name.split('.').collect();
        if path.iter().any(|segment| segment.is_empty()) {
            continue;
        }
        insert_path(&mut root, &path, token_json(token)?);
    }
    Ok(Json::Object(root))
}

fn insert_path(root: &mut JsonMap<String, Json>, path: &[&str], value: Json) {
    let Some((segment, rest)) = path.split_first() else {
        return;
    };
    if rest.is_empty() {
        root.insert((*segment).to_owned(), value);
        return;
    }
    let entry = root
        .entry((*segment).to_owned())
        .or_insert_with(|| Json::Object(JsonMap::new()));
    if !entry.is_object() {
        *entry = Json::Object(JsonMap::new());
    }
    if let Json::Object(map) = entry {
        insert_path(map, rest, value);
    }
}

fn token_json(token: &Value) -> Result<Json, JsonError> {
    let map = payload(token);
    let kind = map
        .and_then(|map| map.get_kw("type"))
        .and_then(|value| value.as_keyword().or_else(|| value.as_str()));
    let raw_value = map.and_then(|map| map.get_kw("value"));
    let value = match (kind, raw_value) {
        (Some("typography"), Some(value)) => typography_value(value)?,
        (Some("shadow"), Some(value)) => shadow_value(value)?,
        (_, Some(value)) => to_json(value)?,
        (_, None) => Json::Null,
    };

    let mut out = JsonMap::new();
    out.insert("$value".to_owned(), value);
    out.insert("$type".to_owned(), dtcg_type(kind));
    if let Some(description) = map
        .and_then(|map| map.get_kw("description"))
        .and_then(Value::as_str)
    {
        out.insert(
            "$description".to_owned(),
            Json::String(description.to_owned()),
        );
    }
    Ok(Json::Object(out))
}

fn dtcg_type(kind: Option<&str>) -> Json {
    let name = match kind {
        Some("boolean") => "boolean",
        Some("border-radius") => "borderRadius",
        Some("color") => "color",
        Some("dimensions") => "dimension",
        Some("font-family") => "fontFamilies",
        Some("font-size") => "fontSizes",
        Some("font-weight") => "fontWeights",
        Some("letter-spacing") => "letterSpacing",
        Some("number") => "number",
        Some("opacity") => "opacity",
        Some("other") => "other",
        Some("rotation") => "rotation",
        Some("shadow") => "shadow",
        Some("sizing") => "sizing",
        Some("spacing") => "spacing",
        Some("string") => "string",
        Some("stroke-width") => "borderWidth",
        Some("text-case") => "textCase",
        Some("text-decoration") => "textDecoration",
        Some("typography") => "typography",
        _ => return Json::Null,
    };
    Json::String(name.to_owned())
}

fn typography_value(value: &Value) -> Result<Json, JsonError> {
    let Some(map) = value.as_map() else {
        return to_json(value);
    };
    let mut out = JsonMap::new();
    for (key, value) in map.iter() {
        let Some(name) = composite_key(key) else {
            continue;
        };
        out.insert(name.to_owned(), to_json(value)?);
    }
    Ok(Json::Object(out))
}

fn composite_key(key: &Value) -> Option<&'static str> {
    let name = key.as_keyword().or_else(|| key.as_str())?;
    Some(match name {
        "font-family" => "fontFamilies",
        "font-size" => "fontSizes",
        "font-weight" => "fontWeights",
        "letter-spacing" => "letterSpacing",
        "line-height" => "lineHeights",
        "text-case" => "textCase",
        "text-decoration" => "textDecoration",
        "typography" => "typography",
        _ => return None,
    })
}

fn shadow_value(value: &Value) -> Result<Json, JsonError> {
    let Some(items) = value.items() else {
        return to_json(value);
    };
    let mut shadows = Vec::with_capacity(items.len());
    for item in items {
        let Some(map) = item.as_map() else {
            shadows.push(to_json(item)?);
            continue;
        };
        let mut shadow = JsonMap::new();
        for (internal, dtcg) in [
            ("offset-x", "offsetX"),
            ("offset-y", "offsetY"),
            ("blur", "blur"),
            ("spread", "spread"),
            ("color", "color"),
            ("inset", "inset"),
        ] {
            if let Some(field) = map.get_kw(internal) {
                shadow.insert(dtcg.to_owned(), to_json(field)?);
            }
        }
        shadows.push(Json::Object(shadow));
    }
    Ok(Json::Array(shadows))
}

fn payload(value: &Value) -> Option<&TransitMap> {
    match value {
        Value::Tagged { rep, .. } => match &**rep {
            Value::Map(map) | Value::OrderedMap(map) => Some(map),
            Value::List(items) | Value::Array(items) => match items.first() {
                Some(Value::Map(map) | Value::OrderedMap(map)) => Some(map),
                _ => None,
            },
            _ => None,
        },
        Value::Map(map) | Value::OrderedMap(map) => Some(map),
        _ => None,
    }
}

fn is_tagged(value: &Value, prefix: &str) -> bool {
    matches!(value, Value::Tagged { tag, .. } if tag.starts_with(prefix))
}

fn field_str(map: &TransitMap, key: &str) -> Option<String> {
    map.get_kw(key)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uuid::Uuid;

    use super::*;

    fn token(name: &str, kind: &str, value: Value, description: Option<&str>) -> Value {
        let mut map = TransitMap::new();
        map.insert(Value::kw("id"), Value::Uuid(Uuid::new_v4()));
        map.insert(Value::kw("name"), Value::str(name));
        map.insert(Value::kw("type"), Value::kw(kind));
        map.insert(Value::kw("value"), value);
        if let Some(description) = description {
            map.insert(Value::kw("description"), Value::str(description));
        }
        Value::tagged("penpot/token/v1", Value::List(vec![Value::Map(map)]))
    }

    fn token_set(name: &str, tokens: Vec<(&str, Value)>) -> Value {
        let mut map = TransitMap::new();
        map.insert(Value::kw("id"), Value::Uuid(Uuid::new_v4()));
        map.insert(Value::kw("name"), Value::str(name));
        map.insert(Value::kw("description"), Value::str(""));
        let mut items = TransitMap::new();
        for (name, token) in tokens {
            items.insert(Value::str(name), token);
        }
        map.insert(Value::kw("tokens"), Value::OrderedMap(items));
        Value::tagged("penpot/token-set/v2", Value::List(vec![Value::Map(map)]))
    }

    fn theme(name: &str, group: &str, external_id: &str, sets: &[&str]) -> Value {
        let mut map = TransitMap::new();
        map.insert(Value::kw("id"), Value::Uuid(Uuid::new_v4()));
        map.insert(Value::kw("external-id"), Value::str(external_id));
        map.insert(Value::kw("group"), Value::str(group));
        map.insert(Value::kw("name"), Value::str(name));
        map.insert(Value::kw("description"), Value::str(""));
        map.insert(Value::kw("is-source"), Value::Bool(false));
        let mut names = transit::Set::new();
        for set in sets {
            names.insert(Value::str(*set));
        }
        map.insert(Value::kw("sets"), Value::Set(names));
        Value::tagged("penpot/token-theme/v1", Value::List(vec![Value::Map(map)]))
    }

    fn library(sets: Vec<Value>, themes: Vec<Value>, active: &[&str]) -> Value {
        let mut set_tree = TransitMap::new();
        for set in sets {
            let name = payload(&set)
                .and_then(|map| map.get_kw("name"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            set_tree.insert(Value::str(format!("S-{name}")), set);
        }
        let mut theme_tree = TransitMap::new();
        for item in themes {
            let group = payload(&item)
                .and_then(|map| map.get_kw("group"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let name = payload(&item)
                .and_then(|map| map.get_kw("name"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let mut names = match theme_tree.get(&Value::str(group.clone())) {
                Some(Value::OrderedMap(map)) => map.clone(),
                _ => TransitMap::new(),
            };
            names.insert(Value::str(name), item);
            theme_tree.insert(Value::str(group), Value::OrderedMap(names));
        }
        let mut active_set = transit::Set::new();
        for path in active {
            active_set.insert(Value::str(*path));
        }
        Value::tagged(
            "penpot/tokens-lib/v1.4",
            Value::List(vec![
                Value::OrderedMap(set_tree),
                Value::OrderedMap(theme_tree),
                Value::Set(active_set),
            ]),
        )
    }

    #[test]
    fn exports_sets_tokens_and_metadata() {
        let tokens = library(
            vec![token_set(
                "core",
                vec![
                    (
                        "colors.red.600",
                        token("colors.red.600", "color", Value::str("#e53e3e"), Some("")),
                    ),
                    (
                        "spacing.multi-value",
                        token(
                            "spacing.multi-value",
                            "spacing",
                            Value::str("{dimension.sm} {dimension.xl}"),
                            Some("Multiple values"),
                        ),
                    ),
                ],
            )],
            vec![theme("theme-1", "group-1", "test-id-00", &["core"])],
            &[],
        );

        let document = export_dtcg(&tokens).expect("export").expect("document");
        assert_eq!(
            document,
            json!({
                "core": {
                    "colors": {"red": {"600": {
                        "$value": "#e53e3e",
                        "$type": "color",
                        "$description": ""
                    }}},
                    "spacing": {"multi-value": {
                        "$value": "{dimension.sm} {dimension.xl}",
                        "$type": "spacing",
                        "$description": "Multiple values"
                    }}
                },
                "$themes": [{
                    "id": "test-id-00",
                    "name": "theme-1",
                    "group": "group-1",
                    "description": "",
                    "isSource": false,
                    "selectedTokenSets": {"core": "enabled"}
                }],
                "$metadata": {
                    "tokenSetOrder": ["core"],
                    "activeThemes": [],
                    "activeSets": []
                }
            })
        );
    }

    #[test]
    fn converts_typography_and_shadow_values() {
        let mut typography = TransitMap::new();
        typography.insert(Value::kw("font-family"), Value::str("Roboto"));
        typography.insert(Value::kw("font-size"), Value::str("16"));
        typography.insert(Value::kw("line-height"), Value::str("1.2"));
        typography.insert(Value::kw("ignored"), Value::str("x"));

        let mut shadow = TransitMap::new();
        shadow.insert(Value::kw("offset-x"), Value::Integer(1));
        shadow.insert(Value::kw("offset-y"), Value::Integer(2));
        shadow.insert(Value::kw("blur"), Value::Integer(3));
        shadow.insert(Value::kw("color"), Value::str("#00000033"));
        shadow.insert(Value::kw("ignored"), Value::Bool(true));

        let tokens = library(
            vec![token_set(
                "core",
                vec![
                    (
                        "type.body",
                        token("type.body", "typography", Value::Map(typography), None),
                    ),
                    (
                        "shadow.card",
                        token(
                            "shadow.card",
                            "shadow",
                            Value::vector([Value::Map(shadow)]),
                            None,
                        ),
                    ),
                ],
            )],
            vec![],
            &[],
        );

        let document = export_dtcg(&tokens).expect("export").expect("document");
        assert_eq!(
            document["core"]["type"]["body"],
            json!({
                "$value": {
                    "fontFamilies": "Roboto",
                    "fontSizes": "16",
                    "lineHeights": "1.2"
                },
                "$type": "typography"
            })
        );
        assert_eq!(
            document["core"]["shadow"]["card"],
            json!({
                "$value": [{
                    "offsetX": 1,
                    "offsetY": 2,
                    "blur": 3,
                    "color": "#00000033"
                }],
                "$type": "shadow"
            })
        );
    }

    #[test]
    fn empty_library_exports_nothing() {
        let hidden = theme(HIDDEN_THEME_NAME, "", "", &[]);
        let tokens = library(vec![], vec![hidden], &["/__PENPOT__HIDDEN__TOKEN__THEME__"]);
        assert_eq!(export_dtcg(&tokens).expect("export"), None);
    }

    #[test]
    fn active_theme_selects_sets() {
        let tokens = library(
            vec![token_set(
                "core",
                vec![(
                    "colors.red",
                    token("colors.red", "color", Value::str("#ff0000"), None),
                )],
            )],
            vec![theme("theme-1", "group-1", "t1", &["core"])],
            &["group-1/theme-1"],
        );
        let document = export_dtcg(&tokens).expect("export").expect("document");
        assert_eq!(
            document["$metadata"]["activeThemes"],
            json!(["group-1/theme-1"])
        );
        assert_eq!(document["$metadata"]["activeSets"], json!(["core"]));

        let legacy = library(
            vec![token_set("core", vec![])],
            vec![theme(HIDDEN_THEME_NAME, "", "", &["core"])],
            &["/__PENPOT__HIDDEN__TOKEN__THEME__"],
        );
        let document = export_dtcg(&legacy).expect("export").expect("document");
        assert_eq!(document["$metadata"]["activeThemes"], json!([]));
        assert_eq!(document["$metadata"]["activeSets"], json!(["core"]));
        assert_eq!(document["$themes"], json!([]));
    }

    #[test]
    fn dtcg_documents_pass_through() {
        let document = json!({
            "$themes": [],
            "$metadata": {"tokenSetOrder": ["core"]},
            "core": {"color": {"$value": "#fff", "$type": "color"}}
        });
        let value = crate::typed::value_from_json(&document);
        assert_eq!(export_dtcg(&value).expect("export"), Some(document));
    }
}
