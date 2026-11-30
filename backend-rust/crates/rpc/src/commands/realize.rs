//! Backward-compatible `fdata` realize steps for old clients.
//!
//! Clojure's `get-file` resolves pointer maps and flattens objects maps when
//! the stored file has the matching `fdata/*` feature but the caller did not
//! claim it (`app.rpc.commands.files`). `get-view-only-bundle` always resolves
//! pointers before it walks share-link libraries
//! (`app.rpc.commands.viewer`). Both paths share this module so the walk
//! cannot drift apart.

use async_trait::async_trait;
use errors::Cause;
use transit::{Map, Value};
use uuid::Uuid;

use super::cause;

/// Loads one `file_data` fragment and decodes it to the in-memory shape.
#[async_trait]
pub(crate) trait PointerLoader: Send + Sync {
    async fn load_pointer(&self, fragment_id: Uuid) -> Result<Value, Cause>;
}

/// Mirrors Clojure's `(contains? (:features params) feature)` guard.
#[must_use]
pub(crate) fn client_claims(features: Option<&Value>, feature: &str) -> bool {
    features
        .and_then(Value::items)
        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(feature)))
}

/// True when the file carries `feature` and the caller did not claim it.
#[must_use]
pub(crate) fn needs_realize(
    file_features: &[String],
    client_features: Option<&Value>,
    feature: &str,
) -> bool {
    file_features.iter().any(|name| name == feature) && !client_claims(client_features, feature)
}

/// Resolve every pointer value at the file data top level, then every page of
/// `pages-index`. Mirrors `app.features.fdata/process-pointers`.
pub(crate) async fn realize_pointers(
    data: Value,
    loader: &dyn PointerLoader,
) -> Result<Value, Cause> {
    let Value::Map(mut map) = data else {
        return Ok(data);
    };
    let keys: Vec<Value> = map.keys().cloned().collect();
    for key in keys {
        let value = map.get(&key).cloned().unwrap_or(Value::Nil);
        let resolved = resolve_pointer(loader, value).await?;
        let resolved = if key == Value::kw("pages-index") {
            resolve_pages(loader, resolved).await?
        } else {
            resolved
        };
        map.insert(key, resolved);
    }
    Ok(Value::Map(map))
}

/// Replace every `objects-map` page with a plain map. Mirrors
/// `app.features.fdata/process-objects`. The legacy v1 Fressian rep arrives
/// as packed bytes and stays untouched.
#[must_use]
pub(crate) fn realize_objects(data: Value) -> Value {
    let Value::Map(mut map) = data else {
        return data;
    };
    let Some(Value::Map(pages)) = map.get_kw("pages-index").cloned() else {
        return Value::Map(map);
    };
    let mut resolved = Map::new();
    for (key, page) in pages.iter() {
        let Value::Map(mut page) = page.clone() else {
            resolved.push(key.clone(), page.clone());
            continue;
        };
        if let Some(Value::ObjectsMap(objects)) = page.get_kw("objects").cloned() {
            page.insert(Value::kw("objects"), Value::Map(objects));
        }
        resolved.push(key.clone(), Value::Map(page));
    }
    map.insert(Value::kw("pages-index"), Value::Map(resolved));
    Value::Map(map)
}

async fn resolve_pages(loader: &dyn PointerLoader, value: Value) -> Result<Value, Cause> {
    let Value::Map(entries) = value else {
        return Ok(value);
    };
    let mut resolved = Map::new();
    for (key, page) in entries.iter() {
        let page = resolve_pointer(loader, page.clone()).await?;
        resolved.push(key.clone(), page);
    }
    Ok(Value::Map(resolved))
}

pub(crate) async fn resolve_pointer(
    loader: &dyn PointerLoader,
    value: Value,
) -> Result<Value, Cause> {
    let Value::Pointer { id, .. } = value else {
        return Ok(value);
    };
    let Some(fragment_id) = id.as_uuid() else {
        return Err(fragment_not_found());
    };
    loader.load_pointer(fragment_id).await
}

pub(crate) fn fragment_not_found() -> Cause {
    cause("internal", "fragment-not-found", Some("fragment not found"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    struct Loader {
        fragments: BTreeMap<Uuid, Value>,
    }

    #[async_trait]
    impl PointerLoader for Loader {
        async fn load_pointer(&self, fragment_id: Uuid) -> Result<Value, Cause> {
            self.fragments
                .get(&fragment_id)
                .cloned()
                .ok_or_else(fragment_not_found)
        }
    }

    fn pointer(id: Uuid) -> Value {
        Value::Pointer {
            id: Box::new(Value::Uuid(id)),
            meta: None,
        }
    }

    #[test]
    fn client_claims_reads_only_the_set_members() {
        let claimed = Value::Set([Value::str("fdata/pointer-map")].into_iter().collect());
        assert!(client_claims(Some(&claimed), "fdata/pointer-map"));
        assert!(!client_claims(Some(&claimed), "fdata/objects-map"));
        assert!(!client_claims(None, "fdata/pointer-map"));
    }

    #[test]
    fn needs_realize_follows_the_file_feature_and_the_client_claim() {
        let features = vec!["components/v2".to_owned(), "fdata/objects-map".to_owned()];
        assert!(needs_realize(&features, None, "fdata/objects-map"));
        let claimed = Value::Set([Value::str("fdata/objects-map")].into_iter().collect());
        assert!(!needs_realize(
            &features,
            Some(&claimed),
            "fdata/objects-map"
        ));
        assert!(!needs_realize(&features, None, "fdata/pointer-map"));
    }

    #[tokio::test]
    async fn realize_pointers_resolves_top_level_and_pages() {
        let page = Uuid::from_u128(1);
        let loader = Loader {
            fragments: BTreeMap::from([
                (
                    Uuid::from_u128(2),
                    Value::map([(Value::Uuid(page), Value::map([]))]),
                ),
                (Uuid::from_u128(3), Value::map([])),
            ]),
        };
        let data = Value::map([
            (Value::kw("pages-index"), pointer(Uuid::from_u128(2))),
            (Value::kw("components"), pointer(Uuid::from_u128(3))),
        ]);
        let out = realize_pointers(data, &loader).await.expect("realize");
        let pages = out.get_kw("pages-index").and_then(Value::as_map);
        assert!(pages.is_some_and(|pages| pages.len() == 1));
        assert_eq!(out.get_kw("components"), Some(&Value::map([])));
    }

    #[tokio::test]
    async fn realize_pointers_resolves_each_page_value() {
        let page = Uuid::from_u128(1);
        let loader = Loader {
            fragments: BTreeMap::from([(Uuid::from_u128(2), Value::map([]))]),
        };
        let data = Value::map([(
            Value::kw("pages-index"),
            Value::map([(Value::Uuid(page), pointer(Uuid::from_u128(2)))]),
        )]);
        let out = realize_pointers(data, &loader).await.expect("realize");
        let pages = out
            .get_kw("pages-index")
            .and_then(Value::as_map)
            .expect("pages");
        assert_eq!(pages.get(&Value::Uuid(page)), Some(&Value::map([])));
    }

    #[tokio::test]
    async fn a_missing_fragment_is_an_internal_error() {
        let loader = Loader {
            fragments: BTreeMap::new(),
        };
        let data = Value::map([(Value::kw("pages-index"), pointer(Uuid::from_u128(9)))]);
        let error = realize_pointers(data, &loader).await.expect_err("error");
        let code = error
            .data()
            .and_then(|data| data.get_kw("code"))
            .and_then(Value::as_keyword);
        assert_eq!(code, Some("fragment-not-found"));
    }

    #[test]
    fn realize_objects_flattens_objects_maps_per_page() {
        let page = Uuid::from_u128(1);
        let shape = Uuid::from_u128(2);
        let page_value = Value::map([(
            Value::kw("objects"),
            Value::ObjectsMap([(Value::Uuid(shape), Value::map([]))].into_iter().collect()),
        )]);
        let data = Value::map([(
            Value::kw("pages-index"),
            Value::map([(Value::Uuid(page), page_value)]),
        )]);
        let out = realize_objects(data);
        let objects = out
            .get_kw("pages-index")
            .and_then(Value::as_map)
            .and_then(|pages| pages.get(&Value::Uuid(page)).cloned())
            .and_then(|page| page.get_kw("objects").cloned());
        assert!(matches!(objects, Some(Value::Map(_))));
    }

    #[test]
    fn realize_objects_leaves_plain_maps_alone() {
        let data = Value::map([(
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(Uuid::from_u128(1)),
                Value::map([(Value::kw("objects"), Value::map([]))]),
            )]),
        )]);
        assert_eq!(realize_objects(data.clone()), data);
    }
}
