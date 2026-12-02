//! The row fields and `file.data` payload for one imported file.
//!
//! `app.binfile.v3/import-file` turns the assembled documents into the
//! `file` row and the `file_data` blob. This module mirrors that step
//! without touching the database:
//!
//! - `read-file-data` drops nil slots, then adds `id`, `options` and the
//!   remapped `tokens-source`
//! - `save-file!` stamps both timestamps with the import time and sets
//!   `ignore-sync-until` five seconds ahead unless the import overwrites
//! - the file name comes from the manifest entry, not the document
//!
//! Deferred: migrations and the objects-map/pointer-map transforms applied
//! before encoding.

use std::collections::BTreeMap;

use transit::Value;
use uuid::Uuid;

use crate::assemble::{file_data, ImportedFile};
use crate::import::FilePlan;
use crate::manifest::Manifest;
use crate::relink::{relink_colors, relink_media, relink_refs};
use crate::typed::value_from_json;

/// How far ahead `ignore-sync-until` sits after an import.
pub const IGNORE_SYNC_WINDOW_MS: i64 = 5_000;

/// One file ready for the import transaction, before the blob is encoded.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredFile {
    pub id: Uuid,
    pub name: String,
    pub revn: i64,
    pub vern: Option<i32>,
    pub version: Option<i64>,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub ignore_sync_until_ms: Option<i64>,
    pub is_shared: Option<bool>,
    pub has_media_trimmed: Option<bool>,
    pub features: Vec<String>,
    /// `file_migration` rows the import records.
    pub migrations: Vec<String>,
    pub generated_by: Option<String>,
    pub referer: Option<String>,
    /// `file.data` with nil slots removed and the new ids injected.
    pub data: Value,
}

/// Build the stored file from one assembled file.
///
/// `id` is the new file id, `index` maps every archived id to its target,
/// and `timestamp_ms` is the import time.
#[must_use]
pub fn stored_file(
    file: &ImportedFile,
    plan: &FilePlan,
    manifest: &Manifest,
    id: Uuid,
    index: &BTreeMap<Uuid, Uuid>,
    timestamp_ms: i64,
    overwrite: bool,
) -> StoredFile {
    StoredFile {
        id,
        name: plan.name.clone(),
        revn: file.document.revn,
        vern: file.document.vern,
        version: file.document.version,
        // `save-file!` replaces both document timestamps with the import time.
        created_at_ms: timestamp_ms,
        modified_at_ms: timestamp_ms,
        ignore_sync_until_ms: (!overwrite)
            .then_some(timestamp_ms.saturating_add(IGNORE_SYNC_WINDOW_MS)),
        is_shared: file.document.is_shared,
        has_media_trimmed: file.document.has_media_trimmed,
        features: file.document.features.clone(),
        migrations: Vec::new(),
        generated_by: manifest.generated_by.clone(),
        referer: manifest.referer.clone(),
        data: stored_file_data(file, id, index),
    }
}

/// `file.data` as `import-file` stores it: without nil slots, with the new
/// file id, the decoded options and every reference remapped through
/// `index`.
fn stored_file_data(file: &ImportedFile, id: Uuid, index: &BTreeMap<Uuid, Uuid>) -> Value {
    let Value::Map(mut map) = process_file_data(file_data(file), id, index) else {
        unreachable!("file_data always returns a map")
    };

    if let Some(options) = &file.document.options {
        map.insert(Value::kw("options"), value_from_json(options));
    }
    if let Some(tokens_source) = file
        .document
        .tokens_source
        .and_then(|source| index.get(&source).copied())
    {
        map.insert(Value::kw("tokens-source"), Value::Uuid(tokens_source));
    }
    Value::Map(map)
}

/// `process-file`'s data step, shared by the v3 and v1 importers: relink
/// pages, components, media and colors, drop `:recent-colors` and nil slots,
/// then write the new file id.
#[must_use]
pub fn process_file_data(data: Value, id: Uuid, index: &BTreeMap<Uuid, Uuid>) -> Value {
    let Value::Map(mut map) = data else {
        return data;
    };

    relink_file_data(&mut map, index);
    map.remove(&Value::kw("recent-colors"));

    let nil_keys: Vec<Value> = map
        .iter()
        .filter(|(_, value)| matches!(value, Value::Nil))
        .map(|(key, _)| key.clone())
        .collect();
    for key in nil_keys {
        map.remove(&key);
    }

    map.insert(Value::kw("id"), Value::Uuid(id));
    Value::Map(map)
}

/// `process-file`'s relink step: pages-index and components through
/// `relink-refs`, media keys and ids, then color images.
fn relink_file_data(map: &mut transit::Map, index: &BTreeMap<Uuid, Uuid>) {
    for key in ["pages-index", "components"] {
        let Some(Value::Map(entries)) = map.get_kw(key) else {
            continue;
        };
        let entries = entries
            .iter()
            .map(|(key, value)| (key.clone(), relink_refs(value.clone(), index)))
            .collect();
        map.insert(Value::kw(key), Value::Map(entries));
    }
    if let Some(media) = map.get_kw("media").and_then(Value::as_map) {
        let media = relink_media(media, index);
        map.insert(Value::kw("media"), media);
    }
    if let Some(colors) = map.get_kw("colors").and_then(Value::as_map) {
        let colors = relink_colors(colors, index);
        map.insert(Value::kw("colors"), colors);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::plan_import;

    const FILE: &str = "11111111-1111-1111-1111-111111111111";
    const NEW_FILE: &str = "99999999-9999-9999-9999-999999999999";
    const TOKENS: &str = "55555555-5555-5555-5555-555555555555";
    const NEW_TOKENS: &str = "88888888-8888-8888-8888-888888888888";

    fn uuid(text: &str) -> Uuid {
        Uuid::parse_str(text).expect("uuid")
    }

    fn sample() -> std::collections::BTreeMap<String, Vec<u8>> {
        let mut entries = std::collections::BTreeMap::new();
        let insert = |entries: &mut std::collections::BTreeMap<String, Vec<u8>>,
                      path: String,
                      value: serde_json::Value| {
            entries.insert(path, serde_json::to_vec(&value).expect("json"));
        };
        insert(
            &mut entries,
            "manifest.json".to_owned(),
            serde_json::json!({
                "version": 1,
                "type": "penpot/export-files",
                "generatedBy": "penpot/2.17.0",
                "referer": "workspace",
                "files": [{"id": FILE, "name": "Manifest Name", "features": []}],
                "relations": []
            }),
        );
        insert(
            &mut entries,
            format!("files/{FILE}.json"),
            serde_json::json!({
                "id": FILE,
                "name": "Document Name",
                "revn": 4,
                "vern": 2,
                "version": 67,
                "features": ["design-tokens/v1"],
                "isShared": true,
                "hasMediaTrimmed": false,
                "options": {"componentsV2": true, "baseFontSize": "16px"},
                "tokensSource": TOKENS
            }),
        );
        insert(
            &mut entries,
            format!("files/{FILE}/pages/22222222-2222-2222-2222-222222222222.json"),
            serde_json::json!({
                "id": "22222222-2222-2222-2222-222222222222",
                "name": "Page 1",
                "index": 0
            }),
        );
        entries
    }

    fn stored(overwrite: bool) -> StoredFile {
        let entries = sample();
        let plan = plan_import(&entries).expect("plan");
        let files = crate::assemble::assemble_import(&entries, &plan, 0).expect("assemble");
        let index = [(uuid(TOKENS), uuid(NEW_TOKENS))].into_iter().collect();
        stored_file(
            &files[0],
            &plan.files[0],
            &plan.manifest,
            uuid(NEW_FILE),
            &index,
            1_700_000_000_000,
            overwrite,
        )
    }

    #[test]
    fn stores_the_import_row_fields() {
        let file = stored(false);

        assert_eq!(file.id, uuid(NEW_FILE));
        assert_eq!(file.name, "Manifest Name");
        assert_eq!(file.revn, 4);
        assert_eq!(file.vern, Some(2));
        assert_eq!(file.version, Some(67));
        assert_eq!(file.created_at_ms, 1_700_000_000_000);
        assert_eq!(file.modified_at_ms, 1_700_000_000_000);
        assert_eq!(file.ignore_sync_until_ms, Some(1_700_000_005_000));
        assert_eq!(file.is_shared, Some(true));
        assert_eq!(file.has_media_trimmed, Some(false));
        assert_eq!(file.features, ["design-tokens/v1"]);
        assert_eq!(file.generated_by.as_deref(), Some("penpot/2.17.0"));
        assert_eq!(file.referer.as_deref(), Some("workspace"));
    }

    #[test]
    fn overwrite_skips_the_sync_window() {
        assert_eq!(stored(true).ignore_sync_until_ms, None);
    }

    #[test]
    fn rewrites_the_data_id_and_drops_nil_slots() {
        let file = stored(false);
        let Value::Map(data) = &file.data else {
            panic!("expected file data")
        };

        assert_eq!(data.get_kw("id"), Some(&Value::Uuid(uuid(NEW_FILE))));
        assert_eq!(
            data.get_kw("tokens-source"),
            Some(&Value::Uuid(uuid(NEW_TOKENS)))
        );
        assert!(data.get_kw("colors").is_none());
        assert!(data.get_kw("typographies").is_none());
        assert!(data.get_kw("tokens-lib").is_none());
        assert!(data.get_kw("tokens-status").is_none());
        assert!(data.get_kw("components").is_none());
        assert!(data.get_kw("plugin-data").is_none());

        let Some(Value::Map(options)) = data.get_kw("options") else {
            panic!("expected options")
        };
        assert_eq!(options.get_kw("components-v2"), Some(&Value::Bool(true)));
        assert_eq!(options.get_kw("base-font-size"), Some(&Value::str("16px")));
    }
}
