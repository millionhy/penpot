//! Multi-set DTCG export for the file token library.
//!
//! Mirrors `app.common.types.tokens-lib/export-dtcg-json`. The internal
//! library is a `penpot/tokens-lib` tagged value holding the sets tree, the
//! themes tree and the active theme paths. The binfile archive stores the
//! DTCG document under `files/<id>/tokens.json`, so this module flattens the
//! internal sets and converts token values back to their DTCG keys.

use serde_json::{Map as JsonMap, Value as Json};
use transit::{Map as TransitMap, Value};
use uuid::Uuid;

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

/// A DTCG document that cannot become a token library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DtcgError {
    /// The top-level JSON value is not an object.
    NotAnObject,
    /// The document held no set and no theme.
    NoTokens,
}

impl std::fmt::Display for DtcgError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAnObject => write!(formatter, "the token document is not an object"),
            Self::NoTokens => write!(formatter, "the token document contains no tokens"),
        }
    }
}

impl std::error::Error for DtcgError {}

/// Convert a multi-set DTCG document into the internal token library.
///
/// Mirrors `ctob/parse-multi-set-dtcg-json`: `$themes` and `$metadata`
/// provide themes, set order and active selections, every other top-level key
/// is a token set, and `$type` declared on a group is inherited by its
/// tokens. Tokens with an unknown type are dropped, as the reference
/// implementation does.
///
/// # Errors
///
/// Fails when the document is not an object or contains neither a set nor a
/// theme.
pub fn import_dtcg(document: &Json) -> Result<Value, DtcgError> {
    let Some(object) = document.as_object() else {
        return Err(DtcgError::NotAnObject);
    };
    let metadata = object.get("$metadata").and_then(Json::as_object);
    let theme_nodes = object
        .get("$themes")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();

    let order = metadata_strings(metadata, "tokenSetOrder");
    let (ordered, nodes) = collect_import_sets(object, &order);
    let active_sets: Vec<String> = metadata_strings(metadata, "activeSets")
        .iter()
        .map(|name| normalize_set_name(name))
        .collect();

    let now = chrono::Utc::now().timestamp_millis();
    let themes: Vec<ImportedTheme> = theme_nodes
        .iter()
        .map(|node| parse_theme(node, &ordered))
        .collect();

    let set_tree = import_set_tree(&ordered, &nodes, now);
    let theme_tree = import_theme_tree(&themes, &active_sets, now);
    if set_tree.is_empty() && themes.is_empty() {
        return Err(DtcgError::NoTokens);
    }

    let mut active_theme_names = metadata_strings(metadata, "activeThemes");
    if active_theme_names.is_empty() {
        active_theme_names.push(format!("/{HIDDEN_THEME_NAME}"));
    }
    let active = import_active_themes(&active_theme_names, &themes);

    Ok(Value::tagged(
        "penpot/tokens-lib/v1.4",
        Value::List(vec![
            Value::OrderedMap(set_tree),
            Value::OrderedMap(theme_tree),
            Value::Set(active),
        ]),
    ))
}

fn metadata_strings(metadata: Option<&JsonMap<String, Json>>, key: &str) -> Vec<String> {
    metadata
        .and_then(|map| map.get(key))
        .and_then(Json::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Json::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn collect_import_sets<'a>(
    object: &'a JsonMap<String, Json>,
    order: &[String],
) -> (Vec<String>, Vec<(String, &'a Json)>) {
    let mut ordered = Vec::new();
    for name in order {
        push_unique(&mut ordered, normalize_set_name(name));
    }
    let mut nodes = Vec::new();
    for (name, node) in object {
        if name == "$themes" || name == "$metadata" {
            continue;
        }
        let normalized = normalize_set_name(name);
        push_unique(&mut ordered, normalized.clone());
        nodes.push((normalized, node));
    }
    (ordered, nodes)
}

fn import_set_tree(ordered: &[String], nodes: &[(String, &Json)], now: i64) -> TransitMap {
    let mut tree = TransitMap::new();
    for name in ordered {
        let Some((_, node)) = nodes.iter().find(|(node_name, _)| node_name == name) else {
            continue;
        };
        let mut tokens = Vec::new();
        flatten_tokens(node, "", None, &mut tokens, now);
        insert_set(&mut tree, name, token_set_value(name, tokens, now));
    }
    tree
}

fn import_theme_tree(themes: &[ImportedTheme], active_sets: &[String], now: i64) -> TransitMap {
    let mut tree = TransitMap::new();
    insert_theme(
        &mut tree,
        "",
        HIDDEN_THEME_NAME,
        theme_value(
            Uuid::nil(),
            "",
            HIDDEN_THEME_NAME,
            "",
            Some(""),
            false,
            active_sets,
            now,
        ),
    );
    for theme in themes {
        insert_theme(
            &mut tree,
            &theme.group,
            &theme.name,
            theme_value(
                theme.id,
                &theme.group,
                &theme.name,
                &theme.description,
                theme.external_id.as_deref(),
                theme.is_source,
                &theme.sets,
                now,
            ),
        );
    }
    tree
}

fn import_active_themes(names: &[String], themes: &[ImportedTheme]) -> transit::Set {
    let hidden_path = format!("/{HIDDEN_THEME_NAME}");
    let mut active = transit::Set::new();
    active.insert(Value::str(hidden_path.clone()));
    for path in names {
        if *path == hidden_path {
            continue;
        }
        let Some((group, _)) = path.rsplit_once('/') else {
            continue;
        };
        let Some(theme) = themes
            .iter()
            .find(|theme| theme.group == group && theme.path() == *path)
        else {
            continue;
        };
        // Activating one theme turns off the other themes of its group. The
        // hidden theme keeps the base set selection and stays active.
        let group_paths: Vec<String> = themes
            .iter()
            .filter(|other| other.group == group)
            .map(ImportedTheme::path)
            .collect();
        let kept: Vec<Value> = active
            .iter()
            .filter(|item| {
                item.as_str()
                    .is_none_or(|name| !group_paths.iter().any(|path| path == name))
            })
            .cloned()
            .collect();
        active = kept.into_iter().collect();
        active.insert(Value::str(theme.path()));
    }
    active
}

struct ImportedTheme {
    id: Uuid,
    group: String,
    name: String,
    description: String,
    external_id: Option<String>,
    is_source: bool,
    sets: Vec<String>,
}

impl ImportedTheme {
    fn path(&self) -> String {
        format!("{}/{}", self.group, self.name)
    }
}

fn parse_theme(node: &Json, ordered: &[String]) -> ImportedTheme {
    let map = node.as_object();
    let raw_id = map.and_then(|map| map.get("id")).and_then(Json::as_str);
    let id = raw_id
        .and_then(|text| Uuid::parse_str(text).ok())
        .unwrap_or_else(Uuid::new_v4);
    let sets = map
        .and_then(|map| map.get("selectedTokenSets"))
        .and_then(Json::as_object)
        .map(|sets| {
            sets.keys()
                .map(|name| normalize_set_name(name))
                .filter(|name| ordered.contains(name))
                .collect()
        })
        .unwrap_or_default();
    ImportedTheme {
        id,
        group: map
            .and_then(|map| map.get("group"))
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned(),
        name: map
            .and_then(|map| map.get("name"))
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned(),
        description: map
            .and_then(|map| map.get("description"))
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned(),
        external_id: raw_id.map(ToOwned::to_owned),
        is_source: map
            .and_then(|map| {
                map.get("isSource")
                    .or_else(|| map.get("is-source"))
                    .and_then(Json::as_bool)
            })
            .unwrap_or(false),
        sets,
    }
}

fn flatten_tokens(
    node: &Json,
    parent: &str,
    inherited: Option<&str>,
    out: &mut Vec<(String, Value)>,
    now: i64,
) {
    let Some(map) = node.as_object() else {
        return;
    };
    for (key, child) in map {
        let path = if parent.is_empty() {
            key.clone()
        } else {
            format!("{parent}.{key}")
        };
        match child {
            Json::Object(fields) if !fields.contains_key("$value") => {
                let kind = fields.get("$type").and_then(Json::as_str).or(inherited);
                flatten_tokens(child, &path, kind, out, now);
            }
            _ => {
                let kind = child.get("$type").and_then(Json::as_str).or(inherited);
                let Some(kind) = kind.and_then(internal_type) else {
                    continue;
                };
                let value = child
                    .get("$value")
                    .map_or(Value::Nil, |value| token_value(kind, value));
                let description = child
                    .get("$description")
                    .and_then(Json::as_str)
                    .unwrap_or_default();
                out.push((
                    path.clone(),
                    token_value_from(path, kind, value, description, now),
                ));
            }
        }
    }
}

fn internal_type(dtcg: &str) -> Option<&'static str> {
    Some(match dtcg {
        "boolean" => "boolean",
        "borderRadius" => "border-radius",
        "color" => "color",
        "dimension" => "dimensions",
        "fontFamilies" | "fontFamily" => "font-family",
        "fontSizes" | "fontSize" => "font-size",
        "fontWeights" | "fontWeight" => "font-weight",
        "letterSpacing" => "letter-spacing",
        "number" => "number",
        "opacity" => "opacity",
        "other" => "other",
        "rotation" => "rotation",
        "shadow" | "boxShadow" => "shadow",
        "sizing" => "sizing",
        "spacing" => "spacing",
        "string" => "string",
        "borderWidth" => "stroke-width",
        "textCase" => "text-case",
        "textDecoration" => "text-decoration",
        "typography" => "typography",
        _ => return None,
    })
}

fn token_value(kind: &str, value: &Json) -> Value {
    match kind {
        "font-family" => font_family_value(value),
        "typography" => typography_import_value(value),
        "shadow" => shadow_import_value(value),
        _ => dtcg_value(value),
    }
}

fn font_family_value(value: &Json) -> Value {
    let Json::String(text) = value else {
        return dtcg_value(value);
    };
    Value::vector(
        text.split(',')
            .map(str::trim)
            .filter(|family| !family.is_empty())
            .map(Value::str),
    )
}

fn typography_import_value(value: &Json) -> Value {
    let Some(map) = value.as_object() else {
        return dtcg_value(value);
    };
    let mut out = TransitMap::new();
    for (key, item) in map {
        let Some(internal) = internal_composite_key(key) else {
            continue;
        };
        let value = if internal == "font-family" {
            font_family_value(item)
        } else {
            dtcg_value(item)
        };
        out.insert(Value::kw(internal), value);
    }
    Value::Map(out)
}

fn internal_composite_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "fontFamilies" | "fontFamily" | "font-families" | "font-family" => "font-family",
        "fontSizes" | "fontSize" | "font-sizes" | "font-size" => "font-size",
        "fontWeights" | "fontWeight" | "font-weights" | "font-weight" => "font-weight",
        "letterSpacing" | "letter-spacing" => "letter-spacing",
        "lineHeights" | "lineHeight" | "line-heights" | "line-height" => "line-height",
        "textCase" | "text-case" => "text-case",
        "textDecoration" | "text-decoration" => "text-decoration",
        "typography" => "typography",
        _ => return None,
    })
}

fn shadow_import_value(value: &Json) -> Value {
    match value {
        Json::Array(items) => Value::vector(items.iter().map(shadow_item)),
        Json::Object(_) => Value::vector([shadow_item(value)]),
        _ => dtcg_value(value),
    }
}

fn shadow_item(item: &Json) -> Value {
    let Some(map) = item.as_object() else {
        return dtcg_value(item);
    };
    let legacy_type = map.get("type").and_then(Json::as_str);
    let mut out = TransitMap::new();
    for (dtcg, internal) in [
        ("x", "offset-x"),
        ("offsetX", "offset-x"),
        ("y", "offset-y"),
        ("offsetY", "offset-y"),
        ("blur", "blur"),
        ("spread", "spread"),
        ("color", "color"),
    ] {
        if let Some(value) = map.get(dtcg) {
            out.insert(Value::kw(internal), dtcg_value(value));
        }
    }
    let inset = match map.get("inset") {
        Some(Json::Bool(value)) => *value,
        Some(Json::String(text)) if text == "true" => true,
        Some(Json::String(text)) if text == "false" => false,
        _ => legacy_type == Some("innerShadow"),
    };
    out.insert(Value::kw("inset"), Value::Bool(inset));
    Value::Map(out)
}

/// DTCG values are user data, so keys and strings stay exactly as written.
/// Only the JSON types are mapped onto transit values.
fn dtcg_value(value: &Json) -> Value {
    match value {
        Json::Null => Value::Nil,
        Json::Bool(flag) => Value::Bool(*flag),
        Json::Number(number) => match number.as_i64() {
            Some(integer) => Value::Integer(integer),
            None => Value::Double(number.as_f64().unwrap_or_default()),
        },
        Json::String(text) => Value::str(text.clone()),
        Json::Array(items) => Value::vector(items.iter().map(dtcg_value)),
        Json::Object(object) => Value::Map(
            object
                .iter()
                .map(|(key, item)| (Value::str(key.clone()), dtcg_value(item)))
                .collect(),
        ),
    }
}

fn token_set_value(name: &str, tokens: Vec<(String, Value)>, now: i64) -> Value {
    let mut payload = TransitMap::new();
    payload.insert(Value::kw("id"), Value::Uuid(Uuid::new_v4()));
    payload.insert(Value::kw("name"), Value::str(name));
    payload.insert(Value::kw("description"), Value::str(""));
    let mut entries = TransitMap::new();
    for (name, token) in tokens {
        entries.insert(Value::str(name), token);
    }
    payload.insert(Value::kw("tokens"), Value::OrderedMap(entries));
    payload.insert(Value::kw("modified-at"), Value::Instant(now));
    Value::tagged(
        "penpot/token-set/v2",
        Value::List(vec![Value::Map(payload)]),
    )
}

fn token_value_from(name: String, kind: &str, value: Value, description: &str, now: i64) -> Value {
    let mut payload = TransitMap::new();
    payload.insert(Value::kw("id"), Value::Uuid(Uuid::new_v4()));
    payload.insert(Value::kw("name"), Value::str(name));
    payload.insert(Value::kw("type"), Value::kw(kind));
    payload.insert(Value::kw("value"), value);
    payload.insert(Value::kw("description"), Value::str(description));
    payload.insert(Value::kw("modified-at"), Value::Instant(now));
    Value::tagged("penpot/token/v1", Value::List(vec![Value::Map(payload)]))
}

fn theme_value(
    id: Uuid,
    group: &str,
    name: &str,
    description: &str,
    external_id: Option<&str>,
    is_source: bool,
    sets: &[String],
    now: i64,
) -> Value {
    let mut payload = TransitMap::new();
    payload.insert(Value::kw("id"), Value::Uuid(id));
    let external_id = external_id.map_or_else(|| id.to_string(), ToOwned::to_owned);
    payload.insert(Value::kw("external-id"), Value::str(external_id));
    payload.insert(Value::kw("group"), Value::str(group));
    payload.insert(Value::kw("name"), Value::str(name));
    payload.insert(Value::kw("description"), Value::str(description));
    payload.insert(Value::kw("is-source"), Value::Bool(is_source));
    let mut names = transit::Set::new();
    for set in sets {
        names.insert(Value::str(set.clone()));
    }
    payload.insert(Value::kw("sets"), Value::Set(names));
    payload.insert(Value::kw("modified-at"), Value::Instant(now));
    Value::tagged(
        "penpot/token-theme/v1",
        Value::List(vec![Value::Map(payload)]),
    )
}

fn insert_set(tree: &mut TransitMap, name: &str, value: Value) {
    let parts: Vec<&str> = name.split('/').filter(|part| !part.is_empty()).collect();
    insert_set_path(tree, &parts, value);
}

fn insert_set_path(tree: &mut TransitMap, parts: &[&str], value: Value) {
    let Some((part, rest)) = parts.split_first() else {
        return;
    };
    if rest.is_empty() {
        tree.insert(Value::str(format!("S-{part}")), value);
        return;
    }
    let key = format!("G-{part}");
    let mut child = match tree.get(&Value::str(key.clone())) {
        Some(Value::OrderedMap(map)) => map.clone(),
        _ => TransitMap::new(),
    };
    insert_set_path(&mut child, rest, value);
    tree.insert(Value::str(key), Value::OrderedMap(child));
}

fn insert_theme(tree: &mut TransitMap, group: &str, name: &str, value: Value) {
    let mut names = match tree.get(&Value::str(group.to_owned())) {
        Some(Value::OrderedMap(map)) => map.clone(),
        _ => TransitMap::new(),
    };
    names.insert(Value::str(name.to_owned()), value);
    tree.insert(Value::str(group.to_owned()), Value::OrderedMap(names));
}

fn normalize_set_name(name: &str) -> String {
    name.split('/')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

fn push_unique(names: &mut Vec<String>, name: String) {
    if !name.is_empty() && !names.contains(&name) {
        names.push(name);
    }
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

    fn imported_parts(library: &Value) -> (&TransitMap, &TransitMap, &transit::Set) {
        let Value::Tagged { tag, rep } = library else {
            panic!("expected a tagged token library")
        };
        assert_eq!(tag, "penpot/tokens-lib/v1.4");
        let Value::List(items) = &**rep else {
            panic!("expected the library list")
        };
        let [Value::OrderedMap(sets), Value::OrderedMap(themes), Value::Set(active)] =
            items.as_slice()
        else {
            panic!("expected sets, themes and active themes")
        };
        (sets, themes, active)
    }

    fn set_payload<'a>(sets: &'a TransitMap, name: &str) -> &'a TransitMap {
        let Some(Value::Tagged { tag, rep }) = sets.get(&Value::str(format!("S-{name}"))) else {
            panic!("expected set {name}")
        };
        assert_eq!(tag, "penpot/token-set/v2");
        let Value::List(items) = &**rep else {
            panic!("expected set payload list")
        };
        match &items[0] {
            Value::Map(map) | Value::OrderedMap(map) => map,
            _ => panic!("expected set payload"),
        }
    }

    fn set_tokens<'a>(sets: &'a TransitMap, name: &str) -> &'a TransitMap {
        let Some(Value::OrderedMap(tokens)) = set_payload(sets, name).get_kw("tokens") else {
            panic!("expected tokens of {name}")
        };
        tokens
    }

    fn token_payload<'a>(sets: &'a TransitMap, set: &str, name: &str) -> &'a TransitMap {
        let Some(Value::Tagged { tag, rep }) = set_tokens(sets, set).get(&Value::str(name)) else {
            panic!("expected token {name}")
        };
        assert_eq!(tag, "penpot/token/v1");
        let Value::List(items) = &**rep else {
            panic!("expected token payload list")
        };
        match &items[0] {
            Value::Map(map) | Value::OrderedMap(map) => map,
            _ => panic!("expected token payload"),
        }
    }

    #[test]
    fn imports_sets_in_metadata_order() {
        let document = json!({
            "$themes": [],
            "$metadata": {"tokenSetOrder": ["beta", "alpha"]},
            "alpha": {
                "colors": {"red": {"$value": "#ff0000", "$type": "color"}}
            },
            "beta": {
                "spacing": {
                    "$type": "spacing",
                    "sm": {"$value": "8", "$description": "Small"}
                },
                "junk": {"$value": 1, "$type": "unsupported"}
            }
        });

        let library = import_dtcg(&document).expect("import");
        let (sets, _, _) = imported_parts(&library);
        assert_eq!(
            sets.keys().cloned().collect::<Vec<_>>(),
            vec![Value::str("S-beta"), Value::str("S-alpha")]
        );

        let sm = token_payload(sets, "beta", "spacing.sm");
        assert_eq!(sm.get_kw("type"), Some(&Value::kw("spacing")));
        assert_eq!(sm.get_kw("value"), Some(&Value::str("8")));
        assert_eq!(sm.get_kw("description"), Some(&Value::str("Small")));
        assert!(set_tokens(sets, "beta").get(&Value::str("junk")).is_none());

        let red = token_payload(sets, "alpha", "colors.red");
        assert_eq!(red.get_kw("type"), Some(&Value::kw("color")));
        assert_eq!(red.get_kw("value"), Some(&Value::str("#ff0000")));
    }

    #[test]
    fn imports_themes_and_active_selections() {
        let theme_id = "2b0c5a7e-0d24-4f45-9d51-3f0f1f8a1111";
        let document = json!({
            "$themes": [
                {
                    "id": theme_id,
                    "name": "dark",
                    "group": "modes",
                    "description": "Night",
                    "isSource": true,
                    "selectedTokenSets": {"core": "enabled", "missing": "enabled"}
                },
                {
                    "id": "4d0f7e6b-4a1c-4c6c-8d58-6f9b1c2d3e4f",
                    "name": "light",
                    "group": "modes",
                    "selectedTokenSets": {"core": "enabled"}
                }
            ],
            "$metadata": {
                "tokenSetOrder": ["core"],
                "activeThemes": ["modes/dark"],
                "activeSets": ["core"]
            },
            "core": {"colors": {"red": {"$value": "#000", "$type": "color"}}}
        });

        let library = import_dtcg(&document).expect("import");
        let (_, themes, active) = imported_parts(&library);
        let Some(Value::OrderedMap(modes)) = themes.get(&Value::str("modes")) else {
            panic!("expected modes group")
        };
        let Some(Value::Tagged { tag, rep }) = modes.get(&Value::str("dark")) else {
            panic!("expected dark theme")
        };
        assert_eq!(tag, "penpot/token-theme/v1");
        let Value::List(items) = &**rep else {
            panic!("expected theme list")
        };
        let Value::Map(dark) = &items[0] else {
            panic!("expected theme payload")
        };
        assert_eq!(dark.get_kw("external-id"), Some(&Value::str(theme_id)));
        assert_eq!(dark.get_kw("description"), Some(&Value::str("Night")));
        assert_eq!(dark.get_kw("is-source"), Some(&Value::Bool(true)));
        let Some(Value::Set(sets)) = dark.get_kw("sets") else {
            panic!("expected theme sets")
        };
        assert_eq!(sets.len(), 1);
        assert!(sets.contains(&Value::str("core")));

        assert!(active.contains(&Value::str("/__PENPOT__HIDDEN__TOKEN__THEME__")));
        assert!(active.contains(&Value::str("modes/dark")));
        assert!(!active.contains(&Value::str("modes/light")));

        let Some(Value::OrderedMap(hidden_group)) = themes.get(&Value::str("")) else {
            panic!("expected hidden theme group")
        };
        let Some(Value::Tagged { rep, .. }) = hidden_group.get(&Value::str(HIDDEN_THEME_NAME))
        else {
            panic!("expected hidden theme")
        };
        let Value::List(items) = &**rep else {
            panic!("expected hidden theme list")
        };
        let Value::Map(hidden) = &items[0] else {
            panic!("expected hidden theme payload")
        };
        let Some(Value::Set(sets)) = hidden.get_kw("sets") else {
            panic!("expected hidden theme sets")
        };
        assert!(sets.contains(&Value::str("core")));
    }

    #[test]
    fn inherits_group_types_and_converts_composites() {
        let document = json!({
            "$themes": [],
            "$metadata": {"tokenSetOrder": ["core"]},
            "core": {
                "type": {
                    "$type": "typography",
                    "body": {
                        "$value": {
                            "fontFamilies": "Roboto, Inter",
                            "fontSizes": "16",
                            "lineHeights": "1.2"
                        },
                        "$description": "Body"
                    }
                },
                "family": {
                    "$type": "fontFamilies",
                    "sans": {"$value": "Inter, sans-serif"}
                },
                "elevation": {
                    "$type": "shadow",
                    "card": {
                        "$value": [{
                            "offsetX": 0,
                            "offsetY": 2,
                            "blur": 4,
                            "spread": 0,
                            "color": "#00000033",
                            "inset": true
                        }]
                    }
                }
            }
        });

        let library = import_dtcg(&document).expect("import");
        let (sets, _, _) = imported_parts(&library);

        let body = token_payload(sets, "core", "type.body");
        assert_eq!(body.get_kw("type"), Some(&Value::kw("typography")));
        let Some(Value::Map(value)) = body.get_kw("value") else {
            panic!("expected typography value")
        };
        assert_eq!(
            value.get_kw("font-family"),
            Some(&Value::vector([Value::str("Roboto"), Value::str("Inter")]))
        );
        assert_eq!(value.get_kw("font-size"), Some(&Value::str("16")));
        assert_eq!(value.get_kw("line-height"), Some(&Value::str("1.2")));

        let sans = token_payload(sets, "core", "family.sans");
        assert_eq!(sans.get_kw("type"), Some(&Value::kw("font-family")));
        assert_eq!(
            sans.get_kw("value"),
            Some(&Value::vector([
                Value::str("Inter"),
                Value::str("sans-serif")
            ]))
        );

        let card = token_payload(sets, "core", "elevation.card");
        assert_eq!(card.get_kw("type"), Some(&Value::kw("shadow")));
        let Some(Value::List(shadows)) = card.get_kw("value") else {
            panic!("expected shadow list")
        };
        let Value::Map(shadow) = &shadows[0] else {
            panic!("expected shadow entry")
        };
        assert_eq!(shadow.get_kw("offset-y"), Some(&Value::Integer(2)));
        assert_eq!(shadow.get_kw("blur"), Some(&Value::Integer(4)));
        assert_eq!(shadow.get_kw("inset"), Some(&Value::Bool(true)));
    }

    #[test]
    fn rejects_empty_and_non_object_documents() {
        assert_eq!(import_dtcg(&json!([])), Err(DtcgError::NotAnObject));
        assert_eq!(import_dtcg(&json!({})), Err(DtcgError::NoTokens));
        assert_eq!(
            import_dtcg(&json!({"$themes": [], "$metadata": {}})),
            Err(DtcgError::NoTokens)
        );
    }

    #[test]
    fn round_trips_exported_documents() {
        let mut typography = TransitMap::new();
        typography.insert(
            Value::kw("font-family"),
            Value::vector([Value::str("Inter"), Value::str("sans-serif")]),
        );
        typography.insert(Value::kw("font-size"), Value::str("16"));

        let tokens = library(
            vec![token_set(
                "core",
                vec![
                    (
                        "colors.red",
                        token(
                            "colors.red",
                            "color",
                            Value::str("#ff0000"),
                            Some("Brand red"),
                        ),
                    ),
                    (
                        "type.body",
                        token(
                            "type.body",
                            "typography",
                            Value::Map(typography),
                            Some("Body"),
                        ),
                    ),
                ],
            )],
            vec![theme("dark", "modes", "id-1", &["core"])],
            &["modes/dark"],
        );

        let document = export_dtcg(&tokens).expect("export").expect("document");
        let imported = import_dtcg(&document).expect("import");
        let again = export_dtcg(&imported).expect("export").expect("document");
        assert_eq!(again, document);
    }
}
