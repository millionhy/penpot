//! Media references created by `:add-obj`.
//!
//! The reference collects every `file_media_object` id carried by a newly
//! added shape and later relinks the shape when a referenced row belongs to
//! another file. `app.binfile.common/update-media-references!` copies those
//! rows into the target file and rewrites the ids in place.

use std::collections::BTreeMap;

use transit::{Map, Value};
use uuid::Uuid;

/// One media id used by an `:add-obj` change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShapeMediaRef {
    /// `nil` for component changes; the reference only relinks pages.
    pub page_id: Option<Uuid>,
    pub shape_id: Uuid,
    pub media_id: Uuid,
}

/// `cfh/collect-shape-media-refs` over every `:add-obj` change.
#[must_use]
pub fn collect_added_media_refs(changes: &[Value]) -> Vec<ShapeMediaRef> {
    let mut refs: Vec<ShapeMediaRef> = Vec::new();
    for change in changes {
        if change.get_kw("type").and_then(Value::as_keyword) != Some("add-obj") {
            continue;
        }
        let Some(shape_id) = change.get_kw("id").and_then(Value::as_uuid) else {
            continue;
        };
        let Some(object) = change.get_kw("obj") else {
            continue;
        };
        let page_id = change.get_kw("page-id").and_then(Value::as_uuid);
        for media_id in shape_media_ids(object) {
            let entry = ShapeMediaRef {
                page_id,
                shape_id,
                media_id,
            };
            if !refs.contains(&entry) {
                refs.push(entry);
            }
        }
    }
    refs
}

/// Rewrite the collected shapes with `lookup` (`cfh/relink-refs`).
///
/// Changes without a `:page-id` stay untouched, matching the reference's
/// `update-in-when` on `[:pages-index nil ...]`.
pub fn apply_media_refs(data: &mut Value, refs: &[ShapeMediaRef], lookup: &BTreeMap<Uuid, Uuid>) {
    if lookup.is_empty() {
        return;
    }
    let Value::Map(root) = data else {
        return;
    };
    let Some(mut pages) = root.remove(&kw("pages-index")) else {
        return;
    };
    if let Value::Map(pages) = &mut pages {
        for entry in refs {
            let Some(page_id) = entry.page_id else {
                continue;
            };
            relink_in_page(pages, page_id, entry.shape_id, lookup);
        }
    }
    root.insert(kw("pages-index"), pages);
}

fn relink_in_page(pages: &mut Map, page_id: Uuid, shape_id: Uuid, lookup: &BTreeMap<Uuid, Uuid>) {
    let Some(mut page) = pages.remove(&Value::Uuid(page_id)) else {
        return;
    };
    if let Value::Map(page) = &mut page {
        if let Some(mut objects) = page.remove(&kw("objects")) {
            if let Value::Map(objects) = &mut objects {
                if let Some(mut shape) = objects.remove(&Value::Uuid(shape_id)) {
                    relink_value(&mut shape, lookup);
                    objects.insert(Value::Uuid(shape_id), shape);
                }
            }
            page.insert(kw("objects"), objects);
        }
    }
    pages.insert(Value::Uuid(page_id), page);
}

fn shape_media_ids(shape: &Value) -> Vec<Uuid> {
    let mut ids = Vec::new();
    push_image_id(shape.get_kw("fill-image"), &mut ids);
    push_image_id(shape.get_kw("metadata"), &mut ids);
    for fill in items(shape.get_kw("fills")) {
        push_image_id(fill.get_kw("fill-image"), &mut ids);
    }
    for stroke in items(shape.get_kw("strokes")) {
        push_image_id(stroke.get_kw("stroke-image"), &mut ids);
    }
    if let Some(content) = shape.get_kw("content") {
        collect_content_fills(content, &mut ids);
    }
    ids
}

fn collect_content_fills(node: &Value, ids: &mut Vec<Uuid>) {
    let Value::Map(map) = node else {
        return;
    };
    if let Some(fills) = map.get_kw("fills") {
        for fill in items(Some(fills)) {
            push_image_id(fill.get_kw("fill-image"), ids);
        }
    }
    if let Some(children) = map.get_kw("children") {
        for child in items(Some(children)) {
            collect_content_fills(child, ids);
        }
    }
}

fn push_image_id(image: Option<&Value>, ids: &mut Vec<Uuid>) {
    let Some(image) = image.and_then(Value::as_map) else {
        return;
    };
    if let Some(id) = image.get_kw("id").and_then(Value::as_uuid) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
}

fn items(value: Option<&Value>) -> Vec<&Value> {
    value.and_then(Value::items).unwrap_or_default()
}

/// `walk/postwalk` over a shape map: children first, then the map rules.
fn relink_value(value: &mut Value, lookup: &BTreeMap<Uuid, Uuid>) {
    match value {
        Value::Map(map) => {
            let entries = std::mem::take(map).into_entries();
            let mut rebuilt = Map::new();
            for (key, mut child) in entries {
                relink_value(&mut child, lookup);
                rebuilt.insert(key, child);
            }
            *map = rebuilt;
            relink_map_refs(map, lookup);
        }
        Value::List(items) | Value::Array(items) => {
            for item in items {
                relink_value(item, lookup);
            }
        }
        _ => {}
    }
}

fn relink_map_refs(map: &mut Map, lookup: &BTreeMap<Uuid, Uuid>) {
    for key in ["fill-image", "stroke-image"] {
        relink_image(map, key, lookup);
    }
    if map.get_kw("type").and_then(Value::as_keyword) == Some("image") {
        relink_image(map, "metadata", lookup);
    }
    for key in [
        "fill-color-ref-file",
        "stroke-color-ref-file",
        "typography-ref-file",
        "component-file",
        "file-id",
    ] {
        let Some(id) = map.get_kw(key).and_then(Value::as_uuid) else {
            continue;
        };
        if let Some(new_id) = lookup.get(&id) {
            map.insert(kw(key), Value::Uuid(*new_id));
        }
    }
}

fn relink_image(map: &mut Map, key: &str, lookup: &BTreeMap<Uuid, Uuid>) {
    let Some(image) = map.get_kw(key).and_then(Value::as_map) else {
        return;
    };
    let Some(id) = image.get_kw("id").and_then(Value::as_uuid) else {
        return;
    };
    let Some(new_id) = lookup.get(&id) else {
        return;
    };
    let mut image = image.clone();
    image.insert(kw("id"), Value::Uuid(*new_id));
    map.insert(kw(key), Value::Map(image));
}

fn kw(name: &str) -> Value {
    Value::Keyword(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: Uuid = Uuid::from_u128(0x11);
    const SHAPE: Uuid = Uuid::from_u128(0x22);
    const OLD: Uuid = Uuid::from_u128(0x33);
    const NEW: Uuid = Uuid::from_u128(0x44);

    fn image(id: Uuid) -> Value {
        Value::map([(kw("id"), Value::Uuid(id))])
    }

    fn add_obj(shape: Value) -> Value {
        Value::map([
            (kw("type"), kw("add-obj")),
            (kw("id"), Value::Uuid(SHAPE)),
            (kw("page-id"), Value::Uuid(PAGE)),
            (kw("obj"), shape),
        ])
    }

    #[test]
    fn collects_every_media_slot() {
        let shape = Value::map([
            (kw("type"), kw("image")),
            (kw("metadata"), image(OLD)),
            (
                kw("fills"),
                Value::List(vec![Value::map([(kw("fill-image"), image(OLD))])]),
            ),
            (
                kw("strokes"),
                Value::List(vec![Value::map([(kw("stroke-image"), image(OLD))])]),
            ),
        ]);
        let refs = collect_added_media_refs(&[add_obj(shape)]);
        assert_eq!(
            refs,
            vec![ShapeMediaRef {
                page_id: Some(PAGE),
                shape_id: SHAPE,
                media_id: OLD,
            }]
        );
    }

    #[test]
    fn collects_text_content_fills() {
        let shape = Value::map([(
            kw("content"),
            Value::map([(
                kw("children"),
                Value::List(vec![Value::map([(
                    kw("fills"),
                    Value::List(vec![Value::map([(kw("fill-image"), image(OLD))])]),
                )])]),
            )]),
        )]);
        let refs = collect_added_media_refs(&[add_obj(shape)]);
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].media_id, OLD);
    }

    #[test]
    fn ignores_other_change_types() {
        let change = Value::map([
            (kw("type"), kw("mod-obj")),
            (kw("id"), Value::Uuid(SHAPE)),
            (kw("page-id"), Value::Uuid(PAGE)),
            (kw("obj"), Value::map([(kw("fill-image"), image(OLD))])),
        ]);
        assert!(collect_added_media_refs(&[change]).is_empty());
    }

    #[test]
    fn relinks_all_reference_shapes() {
        let mut shape = Value::map([
            (kw("type"), kw("image")),
            (kw("metadata"), image(OLD)),
            (kw("fill-image"), image(OLD)),
            (
                kw("fills"),
                Value::List(vec![Value::map([(kw("fill-image"), image(OLD))])]),
            ),
        ]);
        let lookup = BTreeMap::from([(OLD, NEW)]);
        relink_value(&mut shape, &lookup);
        assert_eq!(
            shape
                .get_kw("metadata")
                .and_then(|value| value.get_kw("id"))
                .and_then(Value::as_uuid),
            Some(NEW)
        );
        assert_eq!(
            shape
                .get_kw("fill-image")
                .and_then(|value| value.get_kw("id"))
                .and_then(Value::as_uuid),
            Some(NEW)
        );
        // Non-image metadata is not touched.
        let mut rect = Value::map([(kw("type"), kw("rect")), (kw("metadata"), image(OLD))]);
        relink_value(&mut rect, &lookup);
        assert_eq!(
            rect.get_kw("metadata")
                .and_then(|value| value.get_kw("id"))
                .and_then(Value::as_uuid),
            Some(OLD)
        );
    }

    #[test]
    fn apply_media_refs_targets_the_page_copy() {
        let mut data = Value::map([(
            kw("pages-index"),
            Value::map([(
                Value::Uuid(PAGE),
                Value::map([(
                    kw("objects"),
                    Value::map([(
                        Value::Uuid(SHAPE),
                        Value::map([(kw("fill-image"), image(OLD))]),
                    )]),
                )]),
            )]),
        )]);
        let refs = vec![ShapeMediaRef {
            page_id: Some(PAGE),
            shape_id: SHAPE,
            media_id: OLD,
        }];
        apply_media_refs(&mut data, &refs, &BTreeMap::from([(OLD, NEW)]));
        assert_eq!(
            data.get_kw("pages-index")
                .and_then(|pages| pages.get(&Value::Uuid(PAGE)))
                .and_then(|page| page.get_kw("objects"))
                .and_then(|objects| objects.get(&Value::Uuid(SHAPE)))
                .and_then(|shape| shape.get_kw("fill-image"))
                .and_then(|image| image.get_kw("id"))
                .and_then(Value::as_uuid),
            Some(NEW)
        );
    }

    #[test]
    fn component_refs_are_not_relinked() {
        let mut data = Value::map([(kw("pages-index"), Value::Map(Map::new()))]);
        let refs = vec![ShapeMediaRef {
            page_id: None,
            shape_id: SHAPE,
            media_id: OLD,
        }];
        let before = data.clone();
        apply_media_refs(&mut data, &refs, &BTreeMap::from([(OLD, NEW)]));
        assert_eq!(data, before);
    }
}
