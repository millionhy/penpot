//! Id remapping shared by duplicate-file and binfile import.
//!
//! `app.binfile.common/process-file` and `duplicate-file` both rewrite the
//! archived file/media references through a `<old-id, new-id>` index. The
//! rules live here so the two write paths cannot drift.

use std::collections::BTreeMap;

use transit::{Map, Value};
use uuid::Uuid;

/// `bfc/lookup-index`: unknown ids keep their value.
#[must_use]
pub fn lookup(index: &BTreeMap<Uuid, Uuid>, id: Uuid) -> Uuid {
    index.get(&id).copied().unwrap_or(id)
}

/// `cfh/relink-refs`: only the known reference slots are remapped.
#[must_use]
pub fn relink_refs(value: Value, index: &BTreeMap<Uuid, Uuid>) -> Value {
    match value {
        Value::Map(mut map) => {
            if map.get_kw("type").and_then(Value::as_keyword) == Some("image") {
                if let Some(metadata) = map.get_kw("metadata").and_then(Value::as_map) {
                    let metadata = relink_map_id(metadata, index);
                    map.insert(Value::kw("metadata"), Value::Map(metadata));
                }
            }
            for key in ["fill-image", "stroke-image"] {
                if let Some(image) = map.get_kw(key).and_then(Value::as_map) {
                    let image = relink_map_id(image, index);
                    map.insert(Value::kw(key), Value::Map(image));
                }
            }
            for key in [
                "fill-color-ref-file",
                "stroke-color-ref-file",
                "typography-ref-file",
                "component-file",
                "file-id",
            ] {
                if let Some(id) = map.get_kw(key).and_then(Value::as_uuid) {
                    map.insert(Value::kw(key), Value::Uuid(lookup(index, id)));
                }
            }
            let entries = map
                .into_entries()
                .into_iter()
                .map(|(key, value)| (key, relink_refs(value, index)))
                .collect();
            Value::Map(entries)
        }
        Value::List(items) => Value::List(
            items
                .into_iter()
                .map(|item| relink_refs(item, index))
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| relink_refs(item, index))
                .collect(),
        ),
        other => other,
    }
}

/// `bfc/relink-media`: rewrite the keys and the `:id` field of every media
/// entry.
#[must_use]
pub fn relink_media(media: &Map, index: &BTreeMap<Uuid, Uuid>) -> Value {
    let mut result = Map::new();
    for (key, entry) in media.iter() {
        let Some(id) = key.as_uuid() else {
            continue;
        };
        let id = lookup(index, id);
        let entry = match entry {
            Value::Map(entry) => {
                let mut entry = entry.clone();
                entry.insert(Value::kw("id"), Value::Uuid(id));
                Value::Map(entry)
            }
            other => other.clone(),
        };
        result.insert(Value::Uuid(id), entry);
    }
    Value::Map(result)
}

/// `bfc/relink-colors`: remap the `:image` of every color entry. Keys stay
/// as they are because color ids do not change on import.
#[must_use]
pub fn relink_colors(colors: &Map, index: &BTreeMap<Uuid, Uuid>) -> Value {
    let mut result = colors.clone();
    for (key, value) in colors.iter() {
        if let Some(image) = value.get_kw("image").and_then(Value::as_map) {
            if image.get_kw("id").and_then(Value::as_uuid).is_some() {
                let mut color = value.clone();
                let image = relink_map_id(image, index);
                if let Value::Map(color_map) = &mut color {
                    color_map.insert(Value::kw("image"), Value::Map(image));
                }
                result.insert(key.clone(), color);
            }
        }
    }
    Value::Map(result)
}

fn relink_map_id(map: &Map, index: &BTreeMap<Uuid, Uuid>) -> Map {
    let mut map = map.clone();
    if let Some(id) = map.get_kw("id").and_then(Value::as_uuid) {
        map.insert(Value::kw("id"), Value::Uuid(lookup(index, id)));
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uuid(value: u128) -> Uuid {
        Uuid::from_u128(value)
    }

    #[test]
    fn remaps_only_the_known_slots() {
        let index = [(uuid(1), uuid(10)), (uuid(2), uuid(20))]
            .into_iter()
            .collect();
        let value = Value::map([
            (Value::kw("id"), Value::Uuid(uuid(1))),
            (Value::kw("file-id"), Value::Uuid(uuid(1))),
            (Value::kw("component-file"), Value::Uuid(uuid(2))),
            (Value::kw("component-id"), Value::Uuid(uuid(1))),
            (
                Value::kw("fill-image"),
                Value::map([(Value::kw("id"), Value::Uuid(uuid(1)))]),
            ),
        ]);

        let Value::Map(relinked) = relink_refs(value, &index) else {
            panic!("expected map")
        };
        assert_eq!(relinked.get_kw("id"), Some(&Value::Uuid(uuid(1))));
        assert_eq!(relinked.get_kw("file-id"), Some(&Value::Uuid(uuid(10))));
        assert_eq!(
            relinked.get_kw("component-file"),
            Some(&Value::Uuid(uuid(20)))
        );
        assert_eq!(relinked.get_kw("component-id"), Some(&Value::Uuid(uuid(1))));
    }

    #[test]
    fn remaps_media_keys_and_ids() {
        let index = [(uuid(1), uuid(10))].into_iter().collect();
        let media = transit::Map::from_iter([(
            Value::Uuid(uuid(1)),
            Value::map([(Value::kw("id"), Value::Uuid(uuid(1)))]),
        )]);

        let Value::Map(result) = relink_media(&media, &index) else {
            panic!("expected map")
        };
        assert!(result.get(&Value::Uuid(uuid(1))).is_none());
        let Some(Value::Map(entry)) = result.get(&Value::Uuid(uuid(10))) else {
            panic!("expected remapped media")
        };
        assert_eq!(entry.get_kw("id"), Some(&Value::Uuid(uuid(10))));
    }
}
