//! Media references held by one decoded file data map.
//!
//! Ports `cfh/collect-used-media` from `app.common.files.helpers`. File GC
//! uses it to keep referenced media rows, and `duplicate-file` uses it to
//! decide which `file_media_object` rows the copy needs.

use std::collections::BTreeSet;

use transit::Value;
use uuid::Uuid;

/// Ids referenced by shapes (and text content), plus every key of the
/// top-level `media` map.
#[must_use]
pub fn collect_used_media(data: &Value) -> BTreeSet<Uuid> {
    let mut used = BTreeSet::new();
    let Value::Map(data) = data else {
        return used;
    };
    for container in ["pages-index", "components"] {
        let Some(entries) = data.get_kw(container).and_then(Value::as_map) else {
            continue;
        };
        for container_value in entries.values() {
            let Some(objects) = container_value.get_kw("objects").and_then(Value::as_map) else {
                continue;
            };
            for shape in objects.values() {
                collect_shape_media(shape, &mut used);
            }
        }
    }
    if let Some(media) = data.get_kw("media").and_then(Value::as_map) {
        for key in media.keys() {
            if let Some(id) = key.as_uuid() {
                used.insert(id);
            }
        }
    }
    used
}

fn collect_shape_media(shape: &Value, used: &mut BTreeSet<Uuid>) {
    let Value::Map(shape) = shape else {
        return;
    };
    for key in ["fill-image", "metadata"] {
        if let Some(id) = shape
            .get_kw(key)
            .and_then(Value::as_map)
            .and_then(|inner| inner.get_kw("id"))
            .and_then(Value::as_uuid)
        {
            used.insert(id);
        }
    }
    for (key, inner) in [("fills", "fill-image"), ("strokes", "stroke-image")] {
        let Some(items) = shape.get_kw(key).and_then(Value::items) else {
            continue;
        };
        for item in items {
            if let Some(id) = item
                .get_kw(inner)
                .and_then(Value::as_map)
                .and_then(|image| image.get_kw("id"))
                .and_then(Value::as_uuid)
            {
                used.insert(id);
            }
        }
    }
    if let Some(content) = shape.get_kw("content") {
        collect_content_media(content, used);
    }
}

fn collect_content_media(node: &Value, used: &mut BTreeSet<Uuid>) {
    let Value::Map(node) = node else {
        return;
    };
    if let Some(fills) = node.get_kw("fills").and_then(Value::items) {
        for fill in fills {
            if let Some(id) = fill
                .get_kw("fill-image")
                .and_then(Value::as_map)
                .and_then(|image| image.get_kw("id"))
                .and_then(Value::as_uuid)
            {
                used.insert(id);
            }
        }
    }
    if let Some(children) = node.get_kw("children").and_then(Value::items) {
        for child in children {
            collect_content_media(child, used);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::collect_used_media;
    use std::collections::BTreeSet;
    use transit::Value;
    use uuid::Uuid;

    #[test]
    fn media_refs_from_every_shape_position_are_collected() {
        let shape = |fill: u128, stroke: u128| {
            Value::map([
                (
                    Value::kw("fills"),
                    Value::vector([Value::map([(
                        Value::kw("fill-image"),
                        Value::map([(Value::kw("id"), Value::Uuid(Uuid::from_u128(fill)))]),
                    )])]),
                ),
                (
                    Value::kw("strokes"),
                    Value::vector([Value::map([(
                        Value::kw("stroke-image"),
                        Value::map([(Value::kw("id"), Value::Uuid(Uuid::from_u128(stroke)))]),
                    )])]),
                ),
                (
                    Value::kw("content"),
                    Value::map([(
                        Value::kw("fills"),
                        Value::vector([Value::map([(
                            Value::kw("fill-image"),
                            Value::map([(Value::kw("id"), Value::Uuid(Uuid::from_u128(7)))]),
                        )])]),
                    )]),
                ),
            ])
        };
        let data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(Uuid::from_u128(10)),
                    Value::map([(
                        Value::kw("objects"),
                        Value::map([(Value::Uuid(Uuid::from_u128(11)), shape(1, 2))]),
                    )]),
                )]),
            ),
            (
                Value::kw("components"),
                Value::map([(
                    Value::Uuid(Uuid::from_u128(12)),
                    Value::map([(
                        Value::kw("objects"),
                        Value::map([(Value::Uuid(Uuid::from_u128(13)), shape(3, 4))]),
                    )]),
                )]),
            ),
            (
                Value::kw("media"),
                Value::map([
                    (Value::Uuid(Uuid::from_u128(5)), Value::map([])),
                    (Value::Uuid(Uuid::from_u128(6)), Value::map([])),
                ]),
            ),
        ]);
        let expected: BTreeSet<Uuid> = (1..=7).map(Uuid::from_u128).collect();
        assert_eq!(collect_used_media(&data), expected);
    }

    #[test]
    fn non_map_data_collects_nothing() {
        assert!(collect_used_media(&Value::map([])).is_empty());
        assert!(collect_used_media(&Value::Integer(1)).is_empty());
    }
}
