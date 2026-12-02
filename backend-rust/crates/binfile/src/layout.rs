//! The v3 archive layout: JSON entries, the manifest and the detach pass.
//!
//! Paths mirror `app.binfile.v3/export-file`:
//! `files/<id>.json`, `files/<id>/pages/<page>.json`,
//! `files/<id>/pages/<page>/<shape>.json`, then one directory per library
//! collection. Media binaries, thumbnails and storage objects are layered on
//! by the caller because they need the storage service.

use serde_json::Value as Json;
use transit::{Map, Value};
use uuid::Uuid;

use crate::json::{to_json, JsonError};

/// `manifest.json` `version`; only v1 exists for the v3 archive.
pub const MANIFEST_VERSION: i64 = 1;
/// `manifest.json` `type`.
pub const MANIFEST_TYPE: &str = "penpot/export-files";

/// How the export treats library references.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportType {
    DetachLibraries,
    IncludeLibraries,
    MergeLibraries,
    LinkLater,
}

impl ExportType {
    /// `:type` param; the legacy booleans resolve here in the command.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "detach-libraries" => Some(Self::DetachLibraries),
            "include-libraries" => Some(Self::IncludeLibraries),
            "merge-libraries" => Some(Self::MergeLibraries),
            "link-later" => Some(Self::LinkLater),
            _ => None,
        }
    }
}

/// The file row fields the archive carries.
#[derive(Debug, Clone, PartialEq)]
pub struct FileEntry {
    pub id: Uuid,
    pub name: String,
    pub revn: i64,
    pub vern: Option<i32>,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub project_id: Option<Uuid>,
    pub team_id: Option<Uuid>,
    pub is_shared: Option<bool>,
    pub has_media_trimmed: Option<bool>,
    pub version: Option<i64>,
    pub features: Vec<String>,
}

/// One file plus its decoded data.
#[derive(Debug, Clone)]
pub struct ExportFile {
    pub entry: FileEntry,
    pub data: Value,
}

/// One `manifest.json` file row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestFile {
    pub id: Uuid,
    pub name: String,
    pub features: Vec<String>,
}

/// One `manifest.json` relation: consumer file, library file.
pub type Relation = (Uuid, Uuid);

/// One external library of a `link-later` export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalLibrary {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub used_by: Vec<Uuid>,
}

/// `bfc/slugify-name`: lowercase, replace non-alphanumeric runs with `-`
/// and strip the leading/trailing dashes.
#[must_use]
pub fn slugify_name(name: &str) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;
    for character in name.chars() {
        if character.is_alphanumeric() {
            if pending_dash && !slug.is_empty() {
                slug.push('-');
            }
            pending_dash = false;
            slug.extend(character.to_lowercase());
        } else {
            pending_dash = true;
        }
    }
    slug
}

/// Everything the caller tells the layout.
#[derive(Debug, Clone)]
pub struct LayoutOptions {
    pub export_type: ExportType,
    /// `penpot/<version>`.
    pub generated_by: String,
    pub referer: String,
    pub relations: Vec<Relation>,
    pub external_libraries: Vec<ExternalLibrary>,
}

/// A layout failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutError {
    Json(JsonError),
    /// `serde_json` could not render the document.
    Serialize,
    /// `pages-index` is missing or not a map.
    CorruptData(&'static str),
}

impl From<JsonError> for LayoutError {
    fn from(error: JsonError) -> Self {
        Self::Json(error)
    }
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(error) => write!(formatter, "{error}"),
            Self::Serialize => write!(formatter, "could not serialize the document"),
            Self::CorruptData(what) => write!(formatter, "corrupt file data: {what}"),
        }
    }
}

impl std::error::Error for LayoutError {}

/// Build every JSON entry of one file, in `v3.clj` order.
///
/// # Errors
///
/// Returns [`LayoutError`] when the data is not shaped like a file or holds a
/// value the JSON encoder rejects.
pub fn export_entries(
    file: &ExportFile,
    options: &LayoutOptions,
) -> Result<Vec<(String, Vec<u8>)>, LayoutError> {
    let id = file.entry.id;
    let mut data = file.data.clone();
    if options.export_type == ExportType::DetachLibraries {
        data = detach_external_references(&data, id);
        if let Value::Map(map) = &mut data {
            map.remove(&Value::kw("libraries"));
        }
    }

    let mut entries = Vec::new();
    entries.push((
        format!("files/{id}.json"),
        json_bytes(&file_json(file, &data))?,
    ));

    let pages = data
        .get_kw("pages")
        .and_then(Value::items)
        .ok_or(LayoutError::CorruptData("pages"))?;
    let pages_index = data
        .get_kw("pages-index")
        .and_then(Value::as_map)
        .ok_or(LayoutError::CorruptData("pages-index"))?;

    for (index, page_id) in pages.iter().enumerate() {
        let page_id_value = (*page_id).clone();
        let Some(page_uuid) = page_id_value.as_uuid() else {
            return Err(LayoutError::CorruptData("page id"));
        };
        let Some(page) = pages_index.get(&page_id_value) else {
            continue;
        };
        let page_map = page.as_map().ok_or(LayoutError::CorruptData("page"))?;
        let mut page_entry = page_map.clone();
        page_entry.remove(&Value::kw("objects"));
        page_entry.insert(
            Value::kw("index"),
            Value::Integer(i64::try_from(index).unwrap_or(i64::MAX)),
        );
        entries.push((
            format!("files/{id}/pages/{page_uuid}.json"),
            json_bytes(&Value::Map(page_entry))?,
        ));

        let Some(objects) = page_map.get_kw("objects").and_then(Value::as_map) else {
            continue;
        };
        for (shape_id, shape) in objects.iter() {
            let Some(shape_map) = shape.as_map() else {
                return Err(LayoutError::CorruptData("shape"));
            };
            let mut shape_entry = shape_map.clone();
            shape_entry.insert(Value::kw("page-id"), page_id_value.clone());
            entries.push((
                format!("files/{id}/pages/{page_uuid}/{}.json", key_text(shape_id)?),
                json_bytes(&Value::Map(shape_entry))?,
            ));
        }
    }

    for (name, dir) in [
        ("components", "components"),
        ("typographies", "typographies"),
    ] {
        let Some(items) = data.get_kw(name).and_then(Value::as_map) else {
            continue;
        };
        for (item_id, item) in items.iter() {
            entries.push((
                format!("files/{id}/{dir}/{}.json", key_text(item_id)?),
                json_bytes(item)?,
            ));
        }
    }

    if let Some(colors) = data.get_kw("colors").and_then(Value::as_map) {
        for (color_id, color) in colors.iter() {
            entries.push((
                format!("files/{id}/colors/{}.json", key_text(color_id)?),
                json_bytes(&color_entry(color))?,
            ));
        }
    }

    if let Some(tokens) = data.get_kw("tokens-lib") {
        if let Some(document) = crate::dtcg::export_dtcg(tokens)? {
            let bytes = serde_json::to_vec(&document).map_err(|_| LayoutError::Serialize)?;
            entries.push((format!("files/{id}/tokens.json"), bytes));
        }
    }

    Ok(entries)
}

/// `manifest.json` as a JSON document.
///
/// # Errors
///
/// Fails only on values the encoder rejects; the arguments are already plain.
pub fn manifest_json(files: &[ManifestFile], options: &LayoutOptions) -> Result<Json, LayoutError> {
    let mut entries =
        vec![
            (Value::kw("type"), Value::str(MANIFEST_TYPE)),
            (Value::kw("version"), Value::Integer(MANIFEST_VERSION)),
            (
                Value::kw("generated-by"),
                Value::str(options.generated_by.clone()),
            ),
            (Value::kw("referer"), Value::str(options.referer.clone())),
            (
                Value::kw("files"),
                Value::vector(files.iter().map(manifest_file_value)),
            ),
            (
                Value::kw("relations"),
                Value::vector(options.relations.iter().map(|(file, library)| {
                    Value::vector([Value::Uuid(*file), Value::Uuid(*library)])
                })),
            ),
        ];
    if !options.external_libraries.is_empty() {
        entries.push((
            Value::kw("external-libraries"),
            Value::vector(options.external_libraries.iter().map(|library| {
                Value::map([
                    (Value::kw("id"), Value::Uuid(library.id)),
                    (Value::kw("name"), Value::str(library.name.clone())),
                    (Value::kw("slug"), Value::str(library.slug.clone())),
                    (
                        Value::kw("used-by"),
                        Value::vector(library.used_by.iter().copied().map(Value::Uuid)),
                    ),
                ])
            })),
        ));
    }
    Ok(to_json(&Value::map(entries))?)
}

/// `ctf/detach-external-references`: strip library references that point at
/// another file so the archive stands alone.
#[must_use]
pub fn detach_external_references(data: &Value, file_id: Uuid) -> Value {
    let Some(data_map) = data.as_map() else {
        return data.clone();
    };
    let Some(pages_index) = data_map.get_kw("pages-index").and_then(Value::as_map) else {
        return data.clone();
    };

    let mut detached_pages = Map::new();
    for (page_id, page) in pages_index.iter() {
        let Some(page_map) = page.as_map() else {
            detached_pages.insert(page_id.clone(), page.clone());
            continue;
        };
        let Some(objects) = page_map.get_kw("objects").and_then(Value::as_map) else {
            detached_pages.insert(page_id.clone(), page.clone());
            continue;
        };
        let mut detached_objects = Map::new();
        for (shape_id, shape) in objects.iter() {
            detached_objects.insert(shape_id.clone(), detach_shape(objects, shape, file_id));
        }
        let mut new_page = page_map.clone();
        new_page.insert(Value::kw("objects"), Value::Map(detached_objects));
        detached_pages.insert(page_id.clone(), Value::Map(new_page));
    }

    let mut new_data = data_map.clone();
    new_data.insert(Value::kw("pages-index"), Value::Map(detached_pages));
    Value::Map(new_data)
}

fn detach_shape(objects: &Map, shape: &Value, file_id: Uuid) -> Value {
    let Some(shape_map) = shape.as_map() else {
        return shape.clone();
    };
    let mut detached = shape_map.clone();
    drop_external_ref(
        &mut detached,
        "fill-color-ref-file",
        "fill-color-ref-id",
        file_id,
    );
    drop_external_ref(
        &mut detached,
        "stroke-color-ref-file",
        "stroke-color-ref-id",
        file_id,
    );
    if component_ref_file(objects, shape_map) != Some(file_id) {
        for key in [
            "component-id",
            "component-file",
            "shape-ref",
            "component-root",
        ] {
            detached.remove(&Value::kw(key));
        }
    }
    if shape_map.get_kw("type").and_then(Value::as_str) == Some("text") {
        if let Some(content) = shape_map.get_kw("content") {
            detached.insert(Value::kw("content"), detach_text_nodes(content, file_id));
        }
    }
    Value::Map(detached)
}

fn drop_external_ref(map: &mut Map, file_key: &str, id_key: &str, file_id: Uuid) {
    let external = map
        .get_kw(file_key)
        .and_then(Value::as_uuid)
        .is_none_or(|other| other != file_id);
    if external {
        map.remove(&Value::kw(id_key));
        map.remove(&Value::kw(file_key));
    }
}

fn component_ref_file(objects: &Map, shape: &Map) -> Option<Uuid> {
    let mut current = shape;
    loop {
        if let Some(file) = current.get_kw("component-file").and_then(Value::as_uuid) {
            return Some(file);
        }
        current.get_kw("shape-ref")?;
        let parent = current.get_kw("parent-id")?;
        current = objects.get(parent)?.as_map()?;
    }
}

fn detach_text_nodes(node: &Value, file_id: Uuid) -> Value {
    let Some(map) = node.as_map() else {
        return node.clone();
    };
    let mut detached = map.clone();
    drop_external_ref(
        &mut detached,
        "fill-color-ref-file",
        "fill-color-ref-id",
        file_id,
    );
    drop_external_ref(
        &mut detached,
        "typography-ref-file",
        "typography-ref-id",
        file_id,
    );
    if let Some(children) = map.get_kw("children").and_then(Value::items) {
        detached.insert(
            Value::kw("children"),
            Value::vector(
                children
                    .iter()
                    .map(|child| detach_text_nodes(child, file_id)),
            ),
        );
    }
    Value::Map(detached)
}

fn file_json(file: &ExportFile, data: &Value) -> Value {
    let entry = &file.entry;
    let mut map = vec![
        (Value::kw("id"), Value::Uuid(entry.id)),
        (Value::kw("name"), Value::str(entry.name.clone())),
        (Value::kw("revn"), Value::Integer(entry.revn)),
        (Value::kw("created-at"), Value::Instant(entry.created_at_ms)),
        (
            Value::kw("modified-at"),
            Value::Instant(entry.modified_at_ms),
        ),
        (
            Value::kw("version"),
            entry.version.map_or(Value::Nil, Value::Integer),
        ),
        (
            Value::kw("features"),
            Value::vector(entry.features.iter().map(|f| Value::str(f.clone()))),
        ),
    ];
    if let Some(vern) = entry.vern {
        map.push((Value::kw("vern"), Value::Integer(i64::from(vern))));
    }
    if let Some(project_id) = entry.project_id {
        map.push((Value::kw("project-id"), Value::Uuid(project_id)));
    }
    if let Some(team_id) = entry.team_id {
        map.push((Value::kw("team-id"), Value::Uuid(team_id)));
    }
    if let Some(is_shared) = entry.is_shared {
        map.push((Value::kw("is-shared"), Value::Bool(is_shared)));
    }
    if let Some(trimmed) = entry.has_media_trimmed {
        map.push((Value::kw("has-media-trimmed"), Value::Bool(trimmed)));
    }
    if let Some(options) = data.get_kw("options") {
        map.push((Value::kw("options"), options.clone()));
    }
    if let Some(tokens_source) = data.get_kw("tokens-source") {
        map.push((Value::kw("tokens-source"), tokens_source.clone()));
    }
    Value::map(map)
}

fn color_entry(color: &Value) -> Value {
    let Some(map) = color.as_map() else {
        return color.clone();
    };
    let mut entry = map.clone();
    entry.remove(&Value::kw("file-id"));
    if entry.get_kw("path").and_then(Value::as_str) == Some("") {
        entry.remove(&Value::kw("path"));
    }
    Value::Map(entry)
}

fn manifest_file_value(file: &ManifestFile) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(file.id)),
        (Value::kw("name"), Value::str(file.name.clone())),
        (
            Value::kw("features"),
            Value::vector(file.features.iter().map(|f| Value::str(f.clone()))),
        ),
    ])
}

fn json_bytes(value: &Value) -> Result<Vec<u8>, LayoutError> {
    let json = to_json(value)?;
    serde_json::to_vec(&json).map_err(|_| LayoutError::Serialize)
}

fn key_text(key: &Value) -> Result<String, LayoutError> {
    match key {
        Value::Str(text) => Ok(text.clone()),
        Value::Uuid(id) => Ok(id.to_string()),
        Value::Keyword(name) => Ok(name.clone()),
        _ => Err(LayoutError::CorruptData("collection key")),
    }
}

/// Group `manifest.json` rows by file id.
#[must_use]
pub fn manifest_files(files: &[ExportFile]) -> Vec<ManifestFile> {
    files
        .iter()
        .map(|file| ManifestFile {
            id: file.entry.id,
            name: file.entry.name.clone(),
            features: file.entry.features.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const FILE: Uuid = Uuid::from_u128(1);
    const PAGE: Uuid = Uuid::from_u128(2);
    const SHAPE: Uuid = Uuid::from_u128(3);
    const LIBRARY: Uuid = Uuid::from_u128(4);

    fn map(entries: Vec<(Value, Value)>) -> Value {
        Value::map(entries)
    }

    fn shape() -> Value {
        map(vec![
            (Value::kw("id"), Value::Uuid(SHAPE)),
            (Value::kw("type"), Value::str("rect")),
            (Value::kw("name"), Value::str("Box")),
        ])
    }

    fn sample_data() -> Value {
        let objects = map(vec![(Value::Uuid(SHAPE), shape())]);
        let page = map(vec![
            (Value::kw("id"), Value::Uuid(PAGE)),
            (Value::kw("name"), Value::str("Page 1")),
            (Value::kw("objects"), objects),
        ]);
        let mut pages_index = Map::new();
        pages_index.insert(Value::Uuid(PAGE), page);
        map(vec![
            (Value::kw("pages"), Value::vector([Value::Uuid(PAGE)])),
            (Value::kw("pages-index"), Value::Map(pages_index)),
            (
                Value::kw("options"),
                map(vec![(Value::kw("base-font-size"), Value::str("14"))]),
            ),
        ])
    }

    fn sample_file(data: Value) -> ExportFile {
        ExportFile {
            entry: FileEntry {
                id: FILE,
                name: "Board".to_owned(),
                revn: 7,
                vern: Some(3),
                created_at_ms: 0,
                modified_at_ms: 1_700_000_000_000,
                project_id: Some(Uuid::from_u128(9)),
                team_id: None,
                is_shared: Some(true),
                has_media_trimmed: None,
                version: Some(65),
                features: vec!["fdata/pointer-map".to_owned()],
            },
            data,
        }
    }

    fn options(export_type: ExportType) -> LayoutOptions {
        LayoutOptions {
            export_type,
            generated_by: "penpot/2.9".to_owned(),
            referer: "penpot".to_owned(),
            relations: Vec::new(),
            external_libraries: Vec::new(),
        }
    }

    fn entry(entries: &[(String, Vec<u8>)], path: &str) -> Json {
        let (_, bytes) = entries
            .iter()
            .find(|(name, _)| name == path)
            .unwrap_or_else(|| panic!("missing entry {path}: {:?}", names(entries)));
        serde_json::from_slice(bytes).expect("json")
    }

    fn names(entries: &[(String, Vec<u8>)]) -> Vec<String> {
        entries.iter().map(|(name, _)| name.clone()).collect()
    }

    #[test]
    fn entries_use_the_v3_paths() {
        let file = sample_file(sample_data());
        let entries = export_entries(&file, &options(ExportType::DetachLibraries)).expect("export");
        assert_eq!(
            names(&entries),
            vec![
                format!("files/{FILE}.json"),
                format!("files/{FILE}/pages/{PAGE}.json"),
                format!("files/{FILE}/pages/{PAGE}/{SHAPE}.json"),
            ]
        );

        let file_json = entry(&entries, &format!("files/{FILE}.json"));
        assert_eq!(file_json["name"], Json::from("Board"));
        assert_eq!(file_json["isShared"], Json::Bool(true));
        assert_eq!(file_json["revn"], Json::from(7));
        assert_eq!(file_json["options"]["baseFontSize"], Json::from("14"));
        assert_eq!(file_json["createdAt"], Json::from("1970-01-01T00:00:00Z"));

        let page_json = entry(&entries, &format!("files/{FILE}/pages/{PAGE}.json"));
        assert_eq!(page_json["index"], Json::from(0));
        assert!(page_json.get("objects").is_none());

        let shape_json = entry(&entries, &format!("files/{FILE}/pages/{PAGE}/{SHAPE}.json"));
        assert_eq!(shape_json["pageId"], Json::from(PAGE.to_string()));
        assert_eq!(shape_json["name"], Json::from("Box"));
    }

    #[test]
    fn colors_drop_the_file_id_and_an_empty_path() {
        let mut colors = BTreeMap::new();
        colors.insert(
            "primary".to_owned(),
            map(vec![
                (Value::kw("id"), Value::Uuid(Uuid::from_u128(5))),
                (Value::kw("file-id"), Value::Uuid(FILE)),
                (Value::kw("path"), Value::str("")),
                (Value::kw("name"), Value::str("Primary")),
            ]),
        );
        let mut entries = Map::new();
        for (name, color) in colors {
            entries.insert(Value::str(name), color);
        }
        let data = {
            let base = sample_data();
            let mut map = base.as_map().expect("map").clone();
            map.insert(Value::kw("colors"), Value::Map(entries));
            Value::Map(map)
        };
        let file = sample_file(data);
        let entries = export_entries(&file, &options(ExportType::DetachLibraries)).expect("export");
        let color = entry(&entries, &format!("files/{FILE}/colors/primary.json"));
        assert!(color.get("fileId").is_none());
        assert!(color.get("path").is_none());
        assert_eq!(color["name"], Json::from("Primary"));
    }

    #[test]
    fn detach_strips_references_to_other_files() {
        let mut shape_map = shape().as_map().expect("shape").clone();
        shape_map.insert(Value::kw("fill-color-ref-file"), Value::Uuid(LIBRARY));
        shape_map.insert(
            Value::kw("fill-color-ref-id"),
            Value::Uuid(Uuid::from_u128(6)),
        );
        shape_map.insert(Value::kw("component-file"), Value::Uuid(LIBRARY));
        shape_map.insert(Value::kw("component-id"), Value::Uuid(Uuid::from_u128(7)));
        shape_map.insert(Value::kw("shape-ref"), Value::Uuid(Uuid::from_u128(8)));
        shape_map.insert(Value::kw("component-root"), Value::Bool(true));

        let data = {
            let base = sample_data();
            let mut top = base.as_map().expect("map").clone();
            let mut index = top
                .get_kw("pages-index")
                .and_then(Value::as_map)
                .expect("index")
                .clone();
            let page = index.get(&Value::Uuid(PAGE)).expect("page");
            let mut page_map = page.as_map().expect("page").clone();
            let mut objects = page_map
                .get_kw("objects")
                .and_then(Value::as_map)
                .expect("objects")
                .clone();
            objects.insert(Value::Uuid(SHAPE), Value::Map(shape_map));
            page_map.insert(Value::kw("objects"), Value::Map(objects));
            index.insert(Value::Uuid(PAGE), Value::Map(page_map));
            top.insert(Value::kw("pages-index"), Value::Map(index));
            top.insert(
                Value::kw("libraries"),
                Value::vector([Value::Uuid(LIBRARY)]),
            );
            Value::Map(top)
        };

        let detached = detach_external_references(&data, FILE);
        let shape_value = detached
            .get_kw("pages-index")
            .and_then(Value::as_map)
            .and_then(|index| index.get(&Value::Uuid(PAGE)))
            .and_then(Value::as_map)
            .and_then(|page| page.get_kw("objects"))
            .and_then(Value::as_map)
            .and_then(|objects| objects.get(&Value::Uuid(SHAPE)))
            .expect("shape");
        let map = shape_value.as_map().expect("shape map");
        assert!(map.get_kw("fill-color-ref-file").is_none());
        assert!(map.get_kw("fill-color-ref-id").is_none());
        assert!(map.get_kw("component-file").is_none());
        assert!(map.get_kw("component-id").is_none());
        assert!(map.get_kw("shape-ref").is_none());
        assert!(map.get_kw("component-root").is_none());
    }

    #[test]
    fn detach_keeps_references_to_the_same_file() {
        let mut shape_map = shape().as_map().expect("shape").clone();
        shape_map.insert(Value::kw("fill-color-ref-file"), Value::Uuid(FILE));
        shape_map.insert(
            Value::kw("fill-color-ref-id"),
            Value::Uuid(Uuid::from_u128(6)),
        );
        let result = detach_shape(&Map::new(), &Value::Map(shape_map.clone()), FILE);
        let map = result.as_map().expect("shape");
        assert_eq!(
            map.get_kw("fill-color-ref-id").and_then(Value::as_uuid),
            Some(Uuid::from_u128(6))
        );
    }

    #[test]
    fn manifest_has_camel_keys_and_relations() {
        let file = sample_file(sample_data());
        let files = manifest_files(std::slice::from_ref(&file));
        let mut options = options(ExportType::IncludeLibraries);
        options.relations.push((FILE, LIBRARY));
        options.external_libraries.push(ExternalLibrary {
            id: LIBRARY,
            name: "Shared".to_owned(),
            slug: "shared".to_owned(),
            used_by: vec![FILE],
        });
        let manifest = manifest_json(&files, &options).expect("manifest");
        assert_eq!(manifest["type"], Json::from(MANIFEST_TYPE));
        assert_eq!(manifest["version"], Json::from(1));
        assert_eq!(manifest["generatedBy"], Json::from("penpot/2.9"));
        assert_eq!(manifest["files"][0]["name"], Json::from("Board"));
        assert_eq!(manifest["relations"][0][1], Json::from(LIBRARY.to_string()));
        assert_eq!(
            manifest["externalLibraries"][0]["slug"],
            Json::from("shared")
        );
    }

    #[test]
    fn slugs_follow_the_clojure_rule() {
        assert_eq!(slugify_name("Shared UI"), "shared-ui");
        assert_eq!(slugify_name("  Acme / Design  "), "acme-design");
        assert_eq!(slugify_name("A--B"), "a-b");
        assert_eq!(slugify_name("---"), "");
    }

    #[test]
    fn empty_tokens_lib_is_not_written() {
        let data = {
            let base = sample_data();
            let mut map = base.as_map().expect("map").clone();
            map.insert(
                Value::kw("tokens-lib"),
                map_of(vec![
                    (Value::kw("sets"), Value::map([])),
                    (Value::kw("themes"), Value::map([])),
                ]),
            );
            Value::Map(map)
        };
        let file = sample_file(data);
        let entries = export_entries(&file, &options(ExportType::DetachLibraries)).expect("export");
        assert!(!names(&entries)
            .iter()
            .any(|name| name.ends_with("tokens.json")));
    }

    #[test]
    fn tagged_tokens_lib_is_written_as_dtcg() {
        let mut token_map = Map::new();
        token_map.insert(Value::kw("name"), Value::str("colors.red"));
        token_map.insert(Value::kw("type"), Value::kw("color"));
        token_map.insert(Value::kw("value"), Value::str("#ff0000"));
        let token = Value::tagged("penpot/token/v1", Value::List(vec![Value::Map(token_map)]));

        let mut set_map = Map::new();
        set_map.insert(Value::kw("name"), Value::str("core"));
        let mut tokens = Map::new();
        tokens.insert(Value::str("colors.red"), token);
        set_map.insert(Value::kw("tokens"), Value::OrderedMap(tokens));
        let set = Value::tagged(
            "penpot/token-set/v2",
            Value::List(vec![Value::Map(set_map)]),
        );

        let mut sets = Map::new();
        sets.insert(Value::str("S-core"), set);
        let library = Value::tagged(
            "penpot/tokens-lib/v1.4",
            Value::List(vec![
                Value::OrderedMap(sets),
                Value::OrderedMap(Map::new()),
                Value::Set(transit::Set::new()),
            ]),
        );

        let data = {
            let base = sample_data();
            let mut map = base.as_map().expect("map").clone();
            map.insert(Value::kw("tokens-lib"), library);
            Value::Map(map)
        };
        let file = sample_file(data);
        let entries = export_entries(&file, &options(ExportType::DetachLibraries)).expect("export");
        let tokens = entry(&entries, &format!("files/{FILE}/tokens.json"));
        assert_eq!(tokens["core"]["colors"]["red"]["$type"], "color");
        assert_eq!(tokens["core"]["colors"]["red"]["$value"], "#ff0000");
        assert_eq!(tokens["$metadata"]["tokenSetOrder"][0], "core");
    }

    fn map_of(entries: Vec<(Value, Value)>) -> Value {
        Value::map(entries)
    }
}
