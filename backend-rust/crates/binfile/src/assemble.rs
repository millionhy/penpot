//! Assemble the documents one imported file needs.
//!
//! `app.binfile.v3/read-file-data` turns the per-document archive entries
//! into the `file.data` shape: `pages`, `pages-index`, colors, typographies,
//! tokens, components and plugin data. This module builds the same
//! intermediate tree with kebab-case keys, so the later transit encoder can
//! turn it into keywords without another rename pass.
//!
//! Deferred: `tokens-status` name resolution against the tokens library,
//! `fix-root-shape` (`setup-shape`), and the schema checks malli does on
//! every decoded document.

use std::collections::BTreeMap;

use serde_json::{Map as JsonMap, Value as Json};
use transit::{Map as TransitMap, Value};
use uuid::Uuid;

use crate::document::{DocumentError, FileDoc, PageDoc};
use crate::dtcg::import_dtcg;
use crate::import::{required, FilePlan, ImportError, ImportPlan};
use crate::json::kebabize;
use crate::shape::{clean_post_decode, clean_pre_decode, ShapeDoc};
use crate::typed::{plugin_data_from_json, value_from_json};
use crate::CategoryEntry;

/// One assembled file.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedFile {
    pub document: FileDoc,
    /// Pages in `index` order.
    pub pages: Vec<ImportedPage>,
    pub colors: BTreeMap<Uuid, Json>,
    pub typographies: BTreeMap<Uuid, Json>,
    pub components: BTreeMap<Uuid, Json>,
    pub tokens_lib: Option<Value>,
    pub tokens_status: Option<Json>,
    pub plugin_data: Option<Json>,
}

/// One page plus the shapes that hang under it.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedPage {
    pub id: Uuid,
    pub name: String,
    /// Page fields with kebab-case keys and without `index`/`objects`.
    pub fields: JsonMap<String, Json>,
    pub objects: BTreeMap<Uuid, ShapeDoc>,
}

/// Assemble every file in a plan.
///
/// `timestamp_ms` replaces a missing file `created-at`/`modified-at`, as
/// `read-file` does with the import timestamp.
///
/// # Errors
///
/// Returns [`ImportError`] when an entry listed by the plan is missing or a
/// document cannot be decoded.
pub fn assemble_import(
    entries: &BTreeMap<String, Vec<u8>>,
    plan: &ImportPlan,
    timestamp_ms: i64,
) -> Result<Vec<ImportedFile>, ImportError> {
    plan.files
        .iter()
        .map(|file| assemble_file(entries, file, timestamp_ms))
        .collect()
}

/// Assemble one file.
///
/// # Errors
///
/// Returns [`ImportError`] when an entry listed by the plan is missing or a
/// document cannot be decoded.
pub fn assemble_file(
    entries: &BTreeMap<String, Vec<u8>>,
    file: &FilePlan,
    timestamp_ms: i64,
) -> Result<ImportedFile, ImportError> {
    let document = FileDoc::parse(required(entries, &file.document)?, timestamp_ms)
        .map_err(|error| document_error(&file.document, error))?;
    let pages = assemble_pages(entries, file)?;
    let colors = assemble_categories(entries, &file.colors)?;
    let typographies = assemble_categories(entries, &file.typographies)?;
    let components = assemble_components(entries, &file.components)?;
    let tokens_lib = file
        .tokens
        .as_deref()
        .map(|path| import_tokens(entries, path))
        .transpose()?;
    let tokens_status = assemble_optional(entries, file.tokens_status.as_deref())?;
    let plugin_data = assemble_optional(entries, file.plugin_data.as_deref())?;

    Ok(ImportedFile {
        document,
        pages,
        colors,
        typographies,
        components,
        tokens_lib,
        tokens_status,
        plugin_data,
    })
}

/// Build the `file.data` transit value.
///
/// Mirrors `app.binfile.v3/read-file-data`: pages in index order, the same
/// page maps under `pages-index`, uuid-keyed category maps, and optional
/// tokens and plugin data. Empty categories become `nil`, as `not-empty`
/// does in Clojure.
///
/// Deferred: `tokens-status` keeps names until `names->ids` is ported.
#[must_use]
pub fn file_data(file: &ImportedFile) -> Value {
    let mut pages = Vec::with_capacity(file.pages.len());
    let mut pages_index = TransitMap::new();
    for page in &file.pages {
        let value = page_value(page);
        pages_index.insert(Value::Uuid(page.id), value.clone());
        pages.push(value);
    }

    let mut map = TransitMap::new();
    map.insert(Value::kw("pages"), Value::vector(pages));
    map.insert(Value::kw("pages-index"), Value::Map(pages_index));
    map.insert(Value::kw("colors"), category_value(&file.colors));
    map.insert(
        Value::kw("typographies"),
        category_value(&file.typographies),
    );
    map.insert(
        Value::kw("tokens-lib"),
        file.tokens_lib.clone().unwrap_or(Value::Nil),
    );
    map.insert(
        Value::kw("tokens-status"),
        optional_value(file.tokens_status.as_ref()),
    );
    map.insert(Value::kw("components"), category_value(&file.components));
    map.insert(
        Value::kw("plugin-data"),
        file.plugin_data
            .as_ref()
            .map_or(Value::Nil, plugin_data_from_json),
    );
    Value::Map(map)
}

fn page_value(page: &ImportedPage) -> Value {
    let mut map = TransitMap::new();
    map.insert(Value::kw("id"), Value::Uuid(page.id));
    map.insert(Value::kw("name"), Value::str(page.name.clone()));
    insert_fields(&mut map, &page.fields);

    let mut objects = TransitMap::new();
    for (id, shape) in &page.objects {
        objects.insert(Value::Uuid(*id), shape_value(shape));
    }
    // `read-file-shapes` returns nil for a page without shapes.
    let objects = if objects.is_empty() {
        Value::Nil
    } else {
        Value::Map(objects)
    };
    map.insert(Value::kw("objects"), objects);
    Value::Map(map)
}

fn shape_value(shape: &ShapeDoc) -> Value {
    let mut map = TransitMap::new();
    map.insert(Value::kw("id"), Value::Uuid(shape.id));
    map.insert(Value::kw("type"), Value::Keyword(shape.kind.clone()));
    if let Some(page_id) = shape.page_id {
        map.insert(Value::kw("page-id"), Value::Uuid(page_id));
    }
    insert_fields(&mut map, &shape.fields);
    Value::Map(map)
}

fn insert_fields(target: &mut TransitMap, fields: &JsonMap<String, Json>) {
    if let Value::Map(map) = value_from_json(&Json::Object(fields.clone())) {
        for (key, value) in map.into_entries() {
            target.insert(key, value);
        }
    }
}

fn category_value(categories: &BTreeMap<Uuid, Json>) -> Value {
    if categories.is_empty() {
        return Value::Nil;
    }
    let mut map = TransitMap::new();
    for (id, value) in categories {
        map.insert(Value::Uuid(*id), value_from_json(value));
    }
    Value::Map(map)
}

fn optional_value(value: Option<&Json>) -> Value {
    value.map_or(Value::Nil, value_from_json)
}

fn import_tokens(entries: &BTreeMap<String, Vec<u8>>, path: &str) -> Result<Value, ImportError> {
    let bytes = required(entries, path)?;
    let document: Json =
        serde_json::from_slice(bytes).map_err(|_| ImportError::Json(path.to_owned()))?;
    import_dtcg(&document).map_err(|error| ImportError::Dtcg {
        path: path.to_owned(),
        error,
    })
}

fn assemble_pages(
    entries: &BTreeMap<String, Vec<u8>>,
    file: &FilePlan,
) -> Result<Vec<ImportedPage>, ImportError> {
    let mut pages = Vec::with_capacity(file.pages.len());
    for entry in &file.pages {
        let page = PageDoc::parse(required(entries, &entry.path)?)
            .map_err(|error| document_error(&entry.path, error))?;
        // `read-file-pages` drops a page whose id disagrees with its path.
        if page.id != entry.id {
            continue;
        }
        let mut fields = page.fields;
        kebabize_map(&mut fields);
        fields.remove("options");

        let mut objects = BTreeMap::new();
        for shape_entry in file.shapes.get(&entry.id).into_iter().flatten() {
            let shape = ShapeDoc::parse(required(entries, &shape_entry.path)?)
                .map_err(|error| document_error(&shape_entry.path, error))?;
            // `read-file-shapes` drops a shape whose id disagrees with its path.
            if shape.id != shape_entry.id {
                continue;
            }
            objects.insert(shape.id, shape);
        }

        pages.push((
            page.index,
            ImportedPage {
                id: page.id,
                name: page.name,
                fields,
                objects,
            },
        ));
    }
    // `read-file-pages` sorts by `:index` before dropping it.
    pages.sort_by_key(|(index, _)| *index);
    Ok(pages.into_iter().map(|(_, page)| page).collect())
}

fn assemble_categories(
    entries: &BTreeMap<String, Vec<u8>>,
    paths: &[CategoryEntry],
) -> Result<BTreeMap<Uuid, Json>, ImportError> {
    let mut result = BTreeMap::new();
    for entry in paths {
        let value = json_document(entries, &entry.path)?;
        let Some(id) = value.get("id").and_then(Json::as_str) else {
            continue;
        };
        let Ok(id) = Uuid::parse_str(id) else {
            continue;
        };
        if id == entry.id {
            result.insert(id, value);
        }
    }
    Ok(result)
}

fn assemble_components(
    entries: &BTreeMap<String, Vec<u8>>,
    paths: &[CategoryEntry],
) -> Result<BTreeMap<Uuid, Json>, ImportError> {
    let mut result = BTreeMap::new();
    for entry in paths {
        let mut value = json_document(entries, &entry.path)?;
        let Some(id) = value.get("id").and_then(Json::as_str) else {
            continue;
        };
        let Ok(id) = Uuid::parse_str(id) else {
            continue;
        };
        if id != entry.id {
            continue;
        }
        clean_component_objects(&mut value);
        result.insert(id, value);
    }
    Ok(result)
}

/// Apply the shape cleaners to the component's embedded objects.
fn clean_component_objects(component: &mut Json) {
    let Json::Object(component) = component else {
        return;
    };
    let Some(Json::Object(objects)) = component.get_mut("objects") else {
        return;
    };
    for object in objects.values_mut() {
        let Json::Object(fields) = object else {
            continue;
        };
        let kind = fields
            .get("type")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned();
        clean_pre_decode(fields, &kind);
        clean_post_decode(fields);
    }
}

fn assemble_optional(
    entries: &BTreeMap<String, Vec<u8>>,
    path: Option<&str>,
) -> Result<Option<Json>, ImportError> {
    path.map(|path| json_document(entries, path)).transpose()
}

fn json_document(entries: &BTreeMap<String, Vec<u8>>, path: &str) -> Result<Json, ImportError> {
    let mut value: Json = serde_json::from_slice(required(entries, path)?)
        .map_err(|_| ImportError::Json(path.to_owned()))?;
    kebabize(&mut value);
    Ok(value)
}

fn kebabize_map(fields: &mut JsonMap<String, Json>) {
    let mut holder = Json::Object(std::mem::take(fields));
    kebabize(&mut holder);
    if let Json::Object(restored) = holder {
        *fields = restored;
    }
}

fn document_error(path: &str, error: DocumentError) -> ImportError {
    ImportError::Document {
        path: path.to_owned(),
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::plan_import;

    const FILE: &str = "11111111-1111-1111-1111-111111111111";
    const PAGE_A: &str = "22222222-2222-2222-2222-222222222222";
    const PAGE_B: &str = "33333333-3333-3333-3333-333333333333";
    const SHAPE: &str = "44444444-4444-4444-4444-444444444444";
    const COLOR: &str = "55555555-5555-5555-5555-555555555555";
    const COMPONENT: &str = "66666666-6666-6666-6666-666666666666";

    fn insert(entries: &mut BTreeMap<String, Vec<u8>>, path: String, value: Json) {
        entries.insert(path, serde_json::to_vec(&value).expect("json"));
    }

    fn sample() -> BTreeMap<String, Vec<u8>> {
        let mut entries = BTreeMap::new();
        insert(
            &mut entries,
            "manifest.json".to_owned(),
            serde_json::json!({
                "version": 1,
                "type": "penpot/export-files",
                "files": [{"id": FILE, "name": "File", "features": []}],
                "relations": []
            }),
        );
        insert(
            &mut entries,
            format!("files/{FILE}.json"),
            serde_json::json!({"id": FILE, "name": "File", "features": []}),
        );
        // Page B declares index 0, so it sorts before page A.
        insert(
            &mut entries,
            format!("files/{FILE}/pages/{PAGE_A}.json"),
            serde_json::json!({
                "id": PAGE_A,
                "name": "Page A",
                "index": 1,
                "background": "#ffffff",
                "options": {"background": "canvas"}
            }),
        );
        insert(
            &mut entries,
            format!("files/{FILE}/pages/{PAGE_B}.json"),
            serde_json::json!({"id": PAGE_B, "name": "Page B", "index": 0}),
        );
        insert(
            &mut entries,
            format!("files/{FILE}/pages/{PAGE_A}/{SHAPE}.json"),
            serde_json::json!({
                "id": SHAPE,
                "type": "bool",
                "pageId": PAGE_A,
                "boolContent": ["c1"],
                "x": 10
            }),
        );
        insert(
            &mut entries,
            format!("files/{FILE}/colors/{COLOR}.json"),
            serde_json::json!({"id": COLOR, "name": "Red", "color": "#ff0000"}),
        );
        insert(
            &mut entries,
            format!("files/{FILE}/components/{COMPONENT}.json"),
            serde_json::json!({
                "id": COMPONENT,
                "name": "Button",
                "objects": {
                    SHAPE: {
                        "id": SHAPE,
                        "type": "bool",
                        "boolContent": ["c2"]
                    }
                }
            }),
        );
        insert(
            &mut entries,
            format!("files/{FILE}/tokens.json"),
            serde_json::json!({
                "$themes": [],
                "$metadata": {
                    "tokenSetOrder": ["core"],
                    "activeThemes": [],
                    "activeSets": []
                },
                "core": {
                    "colors": {
                        "red": {"$value": "#ff0000", "$type": "color"}
                    }
                }
            }),
        );
        insert(
            &mut entries,
            format!("files/{FILE}/plugin-data.json"),
            serde_json::json!({"pluginKey": {"value": 1}}),
        );
        entries
    }

    fn assemble(entries: &BTreeMap<String, Vec<u8>>) -> ImportedFile {
        let plan = plan_import(entries).expect("plan");
        assemble_file(entries, &plan.files[0], 1234).expect("file")
    }

    fn library_parts(tokens: &Value) -> (&TransitMap, &TransitMap, &transit::Set) {
        let Value::Tagged { tag, rep } = tokens else {
            panic!("expected tagged tokens")
        };
        assert_eq!(tag, "penpot/tokens-lib/v1.4");
        let Value::List(items) = &**rep else {
            panic!("expected token library list")
        };
        let [Value::OrderedMap(sets), Value::OrderedMap(themes), Value::Set(active)] =
            items.as_slice()
        else {
            panic!("expected sets, themes and active themes")
        };
        (sets, themes, active)
    }

    fn set_payload(value: &Value) -> &TransitMap {
        let Value::Tagged { tag, rep } = value else {
            panic!("expected token set")
        };
        assert!(tag.starts_with("penpot/token-set"));
        let Value::List(items) = &**rep else {
            panic!("expected token set list")
        };
        match &items[0] {
            Value::Map(map) | Value::OrderedMap(map) => map,
            _ => panic!("expected token set payload"),
        }
    }

    #[test]
    fn sorts_pages_and_attaches_shapes() {
        let file = assemble(&sample());

        assert_eq!(file.document.name, "File");
        assert_eq!(file.document.created_at_ms, 1234);
        assert_eq!(file.pages.len(), 2);
        assert_eq!(file.pages[0].name, "Page B");
        assert_eq!(file.pages[1].name, "Page A");
        assert!(!file.pages[1].fields.contains_key("index"));
        assert!(!file.pages[1].fields.contains_key("options"));
        assert_eq!(
            file.pages[1].fields["background"],
            Json::String(String::from("#ffffff"))
        );

        let objects = &file.pages[1].objects;
        assert_eq!(objects.len(), 1);
        let shape = &objects[&Uuid::parse_str(SHAPE).expect("shape")];
        assert_eq!(shape.kind, "bool");
        assert_eq!(shape.fields["content"], serde_json::json!(["c1"]));
        assert_eq!(shape.fields["x"], Json::from(10));
        assert!(file.pages[0].objects.is_empty());
    }

    #[test]
    fn collects_categories_and_optional_documents() {
        let file = assemble(&sample());

        assert_eq!(file.colors.len(), 1);
        assert_eq!(
            file.colors[&Uuid::parse_str(COLOR).expect("color")]["name"],
            Json::String(String::from("Red"))
        );
        let component = &file.components[&Uuid::parse_str(COMPONENT).expect("component")];
        assert_eq!(
            component["objects"][SHAPE]["content"],
            serde_json::json!(["c2"])
        );
        let tokens = file.tokens_lib.as_ref().expect("tokens");
        let (sets, _, _) = library_parts(tokens);
        let core = set_payload(sets.get(&Value::str("S-core")).expect("core set"));
        assert_eq!(core.get_kw("name"), Some(&Value::str("core")));
        assert!(file.plugin_data.is_some());
        assert!(file.tokens_status.is_none());
        assert!(file.typographies.is_empty());
    }

    #[test]
    fn skips_documents_that_disagree_with_their_path() {
        let mut entries = sample();
        insert(
            &mut entries,
            format!("files/{FILE}/pages/{PAGE_A}/{SHAPE}.json"),
            serde_json::json!({"id": COMPONENT, "type": "rect"}),
        );
        insert(
            &mut entries,
            format!("files/{FILE}/colors/{COLOR}.json"),
            serde_json::json!({"id": COMPONENT, "name": "Red"}),
        );

        let file = assemble(&entries);
        assert!(file.pages[1].objects.is_empty());
        assert!(file.colors.is_empty());
    }

    #[test]
    fn rejects_missing_and_broken_documents() {
        let mut entries = sample();
        let plan = plan_import(&entries).expect("plan");
        entries.remove(&format!("files/{FILE}/pages/{PAGE_A}.json"));
        assert_eq!(
            assemble_file(&entries, &plan.files[0], 0),
            Err(ImportError::MissingEntry(format!(
                "files/{FILE}/pages/{PAGE_A}.json"
            )))
        );

        let mut entries = sample();
        let plan = plan_import(&entries).expect("plan");
        entries.insert(format!("files/{FILE}/colors/{COLOR}.json"), b"{".to_vec());
        assert_eq!(
            assemble_file(&entries, &plan.files[0], 0),
            Err(ImportError::Json(format!(
                "files/{FILE}/colors/{COLOR}.json"
            )))
        );
    }

    fn uuid(text: &str) -> Uuid {
        Uuid::parse_str(text).expect("uuid")
    }

    #[test]
    fn builds_the_file_data_map() {
        let file = assemble(&sample());
        let Value::Map(data) = file_data(&file) else {
            panic!("expected file data")
        };

        let keys: Vec<_> = data.keys().cloned().collect();
        assert_eq!(
            keys,
            vec![
                Value::kw("pages"),
                Value::kw("pages-index"),
                Value::kw("colors"),
                Value::kw("typographies"),
                Value::kw("tokens-lib"),
                Value::kw("tokens-status"),
                Value::kw("components"),
                Value::kw("plugin-data"),
            ]
        );

        let Some(Value::List(pages)) = data.get_kw("pages") else {
            panic!("expected pages")
        };
        assert_eq!(pages.len(), 2);
        let Some(Value::Map(index)) = data.get_kw("pages-index") else {
            panic!("expected pages index")
        };
        assert_eq!(index.get(&Value::Uuid(uuid(PAGE_B))), Some(&pages[0]));

        let Value::Map(page_b) = &pages[0] else {
            panic!("expected page")
        };
        assert_eq!(page_b.get_kw("name"), Some(&Value::str("Page B")));
        assert_eq!(page_b.get_kw("objects"), Some(&Value::Nil));

        let Value::Map(page_a) = &pages[1] else {
            panic!("expected page")
        };
        assert_eq!(page_a.get_kw("background"), Some(&Value::str("#ffffff")));
        let Some(Value::Map(objects)) = page_a.get_kw("objects") else {
            panic!("expected objects")
        };
        let Value::Map(shape) = objects.get(&Value::Uuid(uuid(SHAPE))).expect("shape") else {
            panic!("expected shape")
        };
        assert_eq!(shape.get_kw("type"), Some(&Value::kw("bool")));
        assert_eq!(shape.get_kw("page-id"), Some(&Value::Uuid(uuid(PAGE_A))));
        assert_eq!(
            shape.get_kw("content"),
            Some(&Value::vector([Value::str("c1")]))
        );
        assert_eq!(shape.get_kw("x"), Some(&Value::Integer(10)));

        assert_eq!(data.get_kw("typographies"), Some(&Value::Nil));
        assert_eq!(data.get_kw("tokens-status"), Some(&Value::Nil));
    }

    #[test]
    fn keys_categories_and_component_shapes_by_uuid() {
        let file = assemble(&sample());
        let Value::Map(data) = file_data(&file) else {
            panic!("expected file data")
        };

        let Some(Value::Map(colors)) = data.get_kw("colors") else {
            panic!("expected colors")
        };
        let Value::Map(color) = colors.get(&Value::Uuid(uuid(COLOR))).expect("color") else {
            panic!("expected color")
        };
        assert_eq!(color.get_kw("name"), Some(&Value::str("Red")));
        assert_eq!(color.get_kw("color"), Some(&Value::str("#ff0000")));

        let Some(Value::Map(components)) = data.get_kw("components") else {
            panic!("expected components")
        };
        let Value::Map(component) = components
            .get(&Value::Uuid(uuid(COMPONENT)))
            .expect("component")
        else {
            panic!("expected component")
        };
        let Some(Value::Map(objects)) = component.get_kw("objects") else {
            panic!("expected component objects")
        };
        let Value::Map(shape) = objects.get(&Value::Uuid(uuid(SHAPE))).expect("object") else {
            panic!("expected component shape")
        };
        assert_eq!(shape.get_kw("type"), Some(&Value::kw("bool")));
        assert_eq!(
            shape.get_kw("content"),
            Some(&Value::vector([Value::str("c2")]))
        );
    }

    #[test]
    fn converts_tokens_and_plugin_data() {
        let file = assemble(&sample());
        let Value::Map(data) = file_data(&file) else {
            panic!("expected file data")
        };

        let tokens = data.get_kw("tokens-lib").expect("expected tokens");
        let (sets, themes, active) = library_parts(tokens);
        let core = set_payload(sets.get(&Value::str("S-core")).expect("core set"));
        assert_eq!(core.get_kw("name"), Some(&Value::str("core")));
        let Some(Value::OrderedMap(tokens)) = core.get_kw("tokens") else {
            panic!("expected core tokens")
        };
        let Some(Value::Tagged { rep, .. }) = tokens.get(&Value::str("colors.red")) else {
            panic!("expected color token")
        };
        let Value::List(items) = &**rep else {
            panic!("expected token list")
        };
        let Value::Map(token) = &items[0] else {
            panic!("expected token payload")
        };
        assert_eq!(token.get_kw("type"), Some(&Value::kw("color")));
        assert_eq!(token.get_kw("value"), Some(&Value::str("#ff0000")));
        assert!(themes.get(&Value::str("")).is_some());
        assert!(active.contains(&Value::str("/__PENPOT__HIDDEN__TOKEN__THEME__")));

        let Some(Value::Map(plugin)) = data.get_kw("plugin-data") else {
            panic!("expected plugin data")
        };
        let Some(Value::Map(entry)) = plugin.get(&Value::kw("plugin-key")) else {
            panic!("expected plugin entry")
        };
        assert_eq!(entry.get(&Value::str("value")), Some(&Value::Integer(1)));
    }

    #[test]
    fn assembles_the_real_exported_archive() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../backend/test/backend_tests/test_files/svg-attrs-camel-case.penpot"
        );
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let entries =
            crate::archive::read_archive(&bytes, &crate::archive::ArchiveLimits::default())
                .expect("archive");
        let plan = plan_import(&entries).expect("plan");
        let files = assemble_import(&entries, &plan, 0).expect("assemble");
        assert_eq!(files.len(), 1);

        let Value::Map(data) = file_data(&files[0]) else {
            panic!("expected file data")
        };
        let Some(Value::List(pages)) = data.get_kw("pages") else {
            panic!("expected pages")
        };
        let page = pages.first().expect("page");
        let Value::Map(page) = page else {
            panic!("expected page")
        };
        let Some(Value::Map(objects)) = page.get_kw("objects") else {
            panic!("expected objects")
        };
        let shape_id = Uuid::parse_str("ce3641bd-48c8-804c-8008-b54d35cc6f80").expect("shape");
        let Value::Map(shape) = objects.get(&Value::Uuid(shape_id)).expect("shape") else {
            panic!("expected shape")
        };
        assert_eq!(shape.get_kw("type"), Some(&Value::kw("path")));
        let Some(Value::Map(attrs)) = shape.get_kw("svg-attrs") else {
            panic!("expected svg attrs")
        };
        assert_eq!(
            attrs.get(&Value::kw("fillRule")),
            Some(&Value::str("evenodd"))
        );
        assert!(matches!(shape.get_kw("fills"), Some(Value::List(_))));
    }
}
