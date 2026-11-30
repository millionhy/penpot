//! Pure file statistics used by `get-file-stats`.
//!
//! Mirrors `app.common.files.stats/calc-file-stats`. The walk is local to the
//! decoded file data and never follows pointers; the command realizes them
//! first.

use std::collections::BTreeMap;

use transit::Value;
use uuid::Uuid;

/// Aggregate counts for one decoded file data map.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FileStats {
    pub page_count: i64,
    pub shape_count: i64,
    pub shapes_by_type: BTreeMap<String, i64>,
    pub component_count: i64,
    pub deleted_component_count: i64,
    pub color_count: i64,
    pub typography_count: i64,
}

impl FileStats {
    /// `:shape-counts`, with keyword keys for shape types.
    #[must_use]
    pub fn shape_counts_value(&self) -> Value {
        let by_type = self
            .shapes_by_type
            .iter()
            .map(|(shape_type, count)| (Value::Keyword(shape_type.clone()), Value::Integer(*count)))
            .collect();
        Value::map([
            (Value::kw("total"), Value::Integer(self.shape_count)),
            (Value::kw("by-type"), Value::Map(by_type)),
        ])
    }
}

/// Count pages, shapes, components, colors and typographies in one pass over
/// the decoded data. `None` means the value is not a map.
pub(crate) fn calc_file_stats(data: &Value) -> Option<FileStats> {
    let data = data.as_map()?;
    let mut stats = FileStats {
        component_count: collection_count(data.get_kw("components")),
        deleted_component_count: collection_count(data.get_kw("deleted-components")),
        color_count: collection_count(data.get_kw("colors")),
        typography_count: collection_count(data.get_kw("typographies")),
        ..FileStats::default()
    };

    let Some(pages) = data.get_kw("pages-index").and_then(Value::as_map) else {
        return Some(stats);
    };
    stats.page_count = length(pages.len());
    for (_, page) in pages.iter() {
        let Some(objects) = page.get_kw("objects").and_then(Value::as_map) else {
            continue;
        };
        for (id, shape) in objects.iter() {
            if id.as_uuid() == Some(Uuid::nil()) {
                continue;
            }
            stats.shape_count = stats.shape_count.saturating_add(1);
            if let Some(shape_type) = shape.get_kw("type").and_then(Value::as_keyword) {
                let count = stats
                    .shapes_by_type
                    .entry(shape_type.to_owned())
                    .or_default();
                *count = count.saturating_add(1);
            }
        }
    }
    Some(stats)
}

fn collection_count(value: Option<&Value>) -> i64 {
    let Some(value) = value else {
        return 0;
    };
    value.as_map().map_or_else(
        || value.items().map_or(0, |items| length(items.len())),
        |map| length(map.len()),
    )
}

fn length(len: usize) -> i64 {
    i64::try_from(len).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_pages_shapes_and_resources_while_skipping_the_root() {
        let page_a = Uuid::from_u128(1);
        let page_b = Uuid::from_u128(2);
        let rect = Uuid::from_u128(3);
        let frame = Uuid::from_u128(4);
        let data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([
                    (
                        Value::Uuid(page_a),
                        Value::map([(
                            Value::kw("objects"),
                            Value::ObjectsMap(
                                [
                                    (
                                        Value::Uuid(Uuid::nil()),
                                        Value::map([(Value::kw("type"), Value::kw("frame"))]),
                                    ),
                                    (
                                        Value::Uuid(rect),
                                        Value::map([(Value::kw("type"), Value::kw("rect"))]),
                                    ),
                                ]
                                .into_iter()
                                .collect(),
                            ),
                        )]),
                    ),
                    (
                        Value::Uuid(page_b),
                        Value::map([(
                            Value::kw("objects"),
                            Value::map([(
                                Value::Uuid(frame),
                                Value::map([(Value::kw("type"), Value::kw("frame"))]),
                            )]),
                        )]),
                    ),
                ]),
            ),
            (
                Value::kw("components"),
                Value::map([
                    (Value::Uuid(Uuid::from_u128(5)), Value::map([])),
                    (Value::Uuid(Uuid::from_u128(6)), Value::map([])),
                ]),
            ),
            (
                Value::kw("deleted-components"),
                Value::map([(Value::Uuid(Uuid::from_u128(7)), Value::map([]))]),
            ),
            (
                Value::kw("colors"),
                Value::map([(Value::Uuid(Uuid::from_u128(8)), Value::map([]))]),
            ),
            (
                Value::kw("typographies"),
                Value::map([(Value::Uuid(Uuid::from_u128(9)), Value::map([]))]),
            ),
        ]);

        let stats = calc_file_stats(&data).expect("stats");
        assert_eq!(stats.page_count, 2);
        assert_eq!(stats.shape_count, 2);
        assert_eq!(stats.shapes_by_type.get("rect"), Some(&1));
        assert_eq!(stats.shapes_by_type.get("frame"), Some(&1));
        assert_eq!(stats.component_count, 2);
        assert_eq!(stats.deleted_component_count, 1);
        assert_eq!(stats.color_count, 1);
        assert_eq!(stats.typography_count, 1);
    }

    #[test]
    fn missing_collections_count_as_zero_and_non_maps_are_rejected() {
        let stats = calc_file_stats(&Value::map([])).expect("stats");
        assert_eq!(stats, FileStats::default());
        assert!(calc_file_stats(&Value::Nil).is_none());
    }
}
