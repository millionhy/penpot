//! Library summary used by `get-file-summary`.
//!
//! Mirrors the non-cached branch of `calculate-library-summary` in
//! `app.rpc.commands.files`. Pointer maps must be realized by the caller.

use std::collections::BTreeSet;

use transit::{Map, Value};
use uuid::Uuid;

const COMPONENT_SAMPLES: usize = 4;
const ASSET_SAMPLES: usize = 3;
const TOKEN_SET_TAG: &str = "penpot/token-set";
const TOKEN_THEME_TAG: &str = "penpot/token-theme";
const TOKENS_LIB_TAG: &str = "penpot/tokens-lib";
const HIDDEN_THEME_NAME: &str = "__PENPOT__HIDDEN__TOKEN__THEME__";

/// Build the file-local library summary from decoded data.
pub(crate) fn calc_library_summary(data: &Value) -> Option<Map> {
    let data = data.as_map()?;
    let (components, variants) = component_samples(data);
    let (tokens_count, token_sets_count, token_themes_count) =
        token_counts(data.get_kw("tokens-lib"));

    Some(
        [
            (Value::kw("components"), components),
            (
                Value::kw("variants"),
                Value::map([(Value::kw("count"), Value::Integer(variants))]),
            ),
            (
                Value::kw("colors"),
                sample_assets(data.get_kw("colors"), ASSET_SAMPLES),
            ),
            (
                Value::kw("typographies"),
                sample_assets(data.get_kw("typographies"), ASSET_SAMPLES),
            ),
            (Value::kw("tokens-count"), Value::Integer(tokens_count)),
            (
                Value::kw("token-sets-count"),
                Value::Integer(token_sets_count),
            ),
            (
                Value::kw("token-themes-count"),
                Value::Integer(token_themes_count),
            ),
        ]
        .into_iter()
        .collect(),
    )
}

fn component_samples(data: &Map) -> (Value, i64) {
    let mut variants = BTreeSet::new();
    let mut components = Vec::new();
    if let Some(values) = data.get_kw("components").and_then(Value::as_map) {
        for (_, component) in values.iter() {
            if component.get_kw("deleted").is_some_and(is_truthy) {
                continue;
            }
            if let Some(variant_id) = component.get_kw("variant-id").and_then(Value::as_uuid) {
                if !variants.insert(variant_id) {
                    continue;
                }
            }
            components.push(component.clone());
        }
    }

    let count = length(components.len());
    components.sort_by_key(|component| {
        component
            .get_kw("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_lowercase()
    });
    components.truncate(COMPONENT_SAMPLES);
    let sample = components
        .into_iter()
        .map(|component| load_component_objects(data, component))
        .collect();

    (
        Value::map([
            (Value::kw("count"), Value::Integer(count)),
            (Value::kw("sample"), Value::List(sample)),
        ]),
        length(variants.len()),
    )
}

fn sample_assets(assets: Option<&Value>, limit: usize) -> Value {
    let mut assets: Vec<Value> = assets
        .and_then(Value::as_map)
        .map(|map| map.iter().map(|(_, value)| value.clone()).collect())
        .unwrap_or_default();
    let count = length(assets.len());
    assets.sort_by_key(|asset| {
        asset
            .get_kw("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_lowercase()
    });
    assets.truncate(limit);
    Value::map([
        (Value::kw("count"), Value::Integer(count)),
        (Value::kw("sample"), Value::List(assets)),
    ])
}

fn load_component_objects(data: &Map, component: Value) -> Value {
    if component
        .get_kw("objects")
        .and_then(Value::as_map)
        .is_some_and(|objects| !objects.is_empty())
    {
        return component;
    }
    let Some(page_id) = component
        .get_kw("main-instance-page")
        .and_then(Value::as_uuid)
    else {
        return component;
    };
    let Some(main_id) = component
        .get_kw("main-instance-id")
        .and_then(Value::as_uuid)
    else {
        return component;
    };
    let Some(objects) = data
        .get_kw("pages-index")
        .and_then(Value::as_map)
        .and_then(|pages| pages.get(&Value::Uuid(page_id)))
        .and_then(|page| page.get_kw("objects"))
        .and_then(Value::as_map)
    else {
        return component;
    };

    let ids = component_object_ids(objects, main_id);
    let loaded: Map = ids
        .into_iter()
        .filter_map(|id| {
            objects
                .get(&Value::Uuid(id))
                .cloned()
                .map(|shape| (Value::Uuid(id), shape))
        })
        .collect();
    insert_kw(component, "objects", Value::Map(loaded))
}

fn component_object_ids(objects: &Map, root: Uuid) -> Vec<Uuid> {
    fn visit(objects: &Map, id: Uuid, seen: &mut BTreeSet<Uuid>, out: &mut Vec<Uuid>) {
        if !seen.insert(id) {
            return;
        }
        let Some(shape) = objects.get(&Value::Uuid(id)) else {
            return;
        };
        out.push(id);
        if let Some(children) = shape.get_kw("shapes").and_then(Value::items) {
            for child in children {
                if let Some(child_id) = child.as_uuid() {
                    visit(objects, child_id, seen, out);
                }
            }
        }
    }

    let mut seen = BTreeSet::new();
    let mut ids = Vec::new();
    visit(objects, root, &mut seen, &mut ids);
    ids
}

fn insert_kw(value: Value, key: &str, item: Value) -> Value {
    match value {
        Value::Map(mut map) => {
            map.insert(Value::kw(key), item);
            Value::Map(map)
        }
        Value::OrderedMap(mut map) => {
            map.insert(Value::kw(key), item);
            Value::OrderedMap(map)
        }
        other => other,
    }
}

fn token_counts(tokens_lib: Option<&Value>) -> (i64, i64, i64) {
    let Some(tokens_lib) = tagged_rep(tokens_lib, TOKENS_LIB_TAG).and_then(Value::as_map) else {
        return (0, 0, 0);
    };

    let mut tokens = 0_i64;
    let mut sets = 0_i64;
    for set in tagged_values(tokens_lib.get_kw("sets"), TOKEN_SET_TAG) {
        sets = sets.saturating_add(1);
        tokens = tokens.saturating_add(
            set.get_kw("tokens")
                .and_then(Value::as_map)
                .map_or(0, |tokens| length(tokens.len())),
        );
    }

    let mut themes = 0_i64;
    for theme in tagged_values(tokens_lib.get_kw("themes"), TOKEN_THEME_TAG) {
        let hidden = theme
            .get_kw("group")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .is_empty()
            && theme.get_kw("name").and_then(Value::as_str) == Some(HIDDEN_THEME_NAME);
        if !hidden {
            themes = themes.saturating_add(1);
        }
    }
    (tokens, sets, themes)
}

fn tagged_values<'a>(value: Option<&'a Value>, tag: &'a str) -> Vec<&'a Map> {
    let Some(value) = value else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        if let Value::Tagged { tag: current, rep } = value {
            if current == tag {
                if let Some(map) = rep.as_map() {
                    out.push(map);
                }
                continue;
            }
        }
        if let Some(map) = value.as_map() {
            pending.extend(map.iter().map(|(_, value)| value));
        }
    }
    out
}

fn tagged_rep<'a>(value: Option<&'a Value>, tag: &str) -> Option<&'a Value> {
    match value? {
        Value::Tagged { tag: current, rep } if current == tag => Some(rep),
        other => Some(other),
    }
}

fn is_truthy(value: &Value) -> bool {
    !matches!(value, Value::Nil | Value::Bool(false))
}

fn length(len: usize) -> i64 {
    i64::try_from(len).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token_set(tokens: &[&str]) -> Value {
        let tokens: Map = tokens
            .iter()
            .map(|name| (Value::str(*name), Value::map([])))
            .collect();
        Value::tagged(
            TOKEN_SET_TAG,
            Value::map([
                (Value::kw("id"), Value::Uuid(Uuid::new_v4())),
                (Value::kw("name"), Value::str("set")),
                (Value::kw("tokens"), Value::Map(tokens)),
            ]),
        )
    }

    fn theme(group: &str, name: &str) -> Value {
        Value::tagged(
            TOKEN_THEME_TAG,
            Value::map([
                (Value::kw("id"), Value::Uuid(Uuid::new_v4())),
                (Value::kw("group"), Value::str(group)),
                (Value::kw("name"), Value::str(name)),
            ]),
        )
    }

    fn asset(name: &str) -> Value {
        Value::map([(Value::kw("name"), Value::str(name))])
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one library summary fixture")]
    fn samples_components_assets_and_tokens() {
        let page = Uuid::from_u128(1);
        let main = Uuid::from_u128(2);
        let child = Uuid::from_u128(3);
        let variant = Uuid::from_u128(4);
        let data = Value::map([
            (
                Value::kw("components"),
                Value::map([
                    (
                        Value::Uuid(Uuid::from_u128(10)),
                        Value::map([
                            (Value::kw("id"), Value::Uuid(Uuid::from_u128(10))),
                            (Value::kw("name"), Value::str("Alpha")),
                            (Value::kw("main-instance-page"), Value::Uuid(page)),
                            (Value::kw("main-instance-id"), Value::Uuid(main)),
                            (Value::kw("variant-id"), Value::Uuid(variant)),
                        ]),
                    ),
                    (
                        Value::Uuid(Uuid::from_u128(11)),
                        Value::map([
                            (Value::kw("name"), Value::str("Ignored Variant")),
                            (Value::kw("variant-id"), Value::Uuid(variant)),
                        ]),
                    ),
                    (
                        Value::Uuid(Uuid::from_u128(12)),
                        Value::map([
                            (Value::kw("name"), Value::str("Beta")),
                            (Value::kw("main-instance-page"), Value::Uuid(page)),
                            (
                                Value::kw("main-instance-id"),
                                Value::Uuid(Uuid::from_u128(20)),
                            ),
                        ]),
                    ),
                    (
                        Value::Uuid(Uuid::from_u128(13)),
                        Value::map([
                            (Value::kw("name"), Value::str("Deleted")),
                            (Value::kw("deleted"), Value::Bool(true)),
                        ]),
                    ),
                ]),
            ),
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(page),
                    Value::map([(
                        Value::kw("objects"),
                        Value::map([
                            (
                                Value::Uuid(main),
                                Value::map([(
                                    Value::kw("shapes"),
                                    Value::vector([Value::Uuid(child)]),
                                )]),
                            ),
                            (Value::Uuid(child), Value::map([])),
                            (Value::Uuid(Uuid::from_u128(20)), Value::map([])),
                        ]),
                    )]),
                )]),
            ),
            (
                Value::kw("colors"),
                Value::map([
                    (Value::Uuid(Uuid::from_u128(30)), asset("Zulu")),
                    (Value::Uuid(Uuid::from_u128(31)), asset("alpha")),
                    (Value::Uuid(Uuid::from_u128(32)), asset("Bravo")),
                    (Value::Uuid(Uuid::from_u128(33)), asset("charlie")),
                ]),
            ),
            (
                Value::kw("typographies"),
                Value::map([(Value::Uuid(Uuid::from_u128(40)), asset("Body"))]),
            ),
            (
                Value::kw("tokens-lib"),
                Value::tagged(
                    TOKENS_LIB_TAG,
                    Value::map([
                        (
                            Value::kw("sets"),
                            Value::map([(
                                Value::str("G-group"),
                                Value::map([
                                    (Value::str("S-a"), token_set(&["one", "two"])),
                                    (Value::str("S-b"), token_set(&["three"])),
                                ]),
                            )]),
                        ),
                        (
                            Value::kw("themes"),
                            Value::map([
                                (
                                    Value::str(""),
                                    Value::map([(
                                        Value::str(HIDDEN_THEME_NAME),
                                        theme("", HIDDEN_THEME_NAME),
                                    )]),
                                ),
                                (
                                    Value::str("group"),
                                    Value::map([
                                        (Value::str("Light"), theme("group", "Light")),
                                        (Value::str("Dark"), theme("group", "Dark")),
                                    ]),
                                ),
                            ]),
                        ),
                    ]),
                ),
            ),
        ]);

        let summary = calc_library_summary(&data).expect("summary");
        let components = summary.get_kw("components").expect("components");
        assert_eq!(components.get_kw("count").and_then(Value::as_i64), Some(2));
        assert_eq!(
            summary
                .get_kw("variants")
                .and_then(|variants| variants.get_kw("count"))
                .and_then(Value::as_i64),
            Some(1)
        );
        let sample = components
            .get_kw("sample")
            .and_then(Value::items)
            .expect("component sample");
        assert_eq!(sample.len(), 2);
        assert_eq!(
            sample[0].get_kw("name").and_then(Value::as_str),
            Some("Alpha")
        );
        let objects = sample[0]
            .get_kw("objects")
            .and_then(Value::as_map)
            .expect("component objects");
        assert_eq!(objects.len(), 2);
        assert!(objects.get(&Value::Uuid(main)).is_some());
        assert!(objects.get(&Value::Uuid(child)).is_some());

        let colors = summary.get_kw("colors").expect("colors");
        assert_eq!(colors.get_kw("count").and_then(Value::as_i64), Some(4));
        let color_sample = colors
            .get_kw("sample")
            .and_then(Value::items)
            .expect("color sample");
        assert_eq!(color_sample.len(), 3);
        assert_eq!(
            color_sample[0].get_kw("name").and_then(Value::as_str),
            Some("alpha")
        );
        assert_eq!(
            summary.get_kw("tokens-count").and_then(Value::as_i64),
            Some(3)
        );
        assert_eq!(
            summary.get_kw("token-sets-count").and_then(Value::as_i64),
            Some(2)
        );
        assert_eq!(
            summary.get_kw("token-themes-count").and_then(Value::as_i64),
            Some(2)
        );
    }

    #[test]
    fn empty_data_answers_zeroes() {
        let summary = calc_library_summary(&Value::map([])).expect("summary");
        let components = summary.get_kw("components").expect("components");
        assert_eq!(components.get_kw("count").and_then(Value::as_i64), Some(0));
        assert_eq!(
            summary.get_kw("tokens-count").and_then(Value::as_i64),
            Some(0)
        );
        assert!(calc_library_summary(&Value::Nil).is_none());
    }
}
