//! `app.common.files.migrations` (M191).
//!
//! The Clojure namespace mixes four navigation rules and 86 data
//! transformations. This module keeps the navigation rules and the first
//! batch of transforms; the rest of `migrate-data` stays unimplemented and
//! fails closed with `internal/migration-not-implemented`.
//!
//! * `need_migration?` is true for a missing version, a version other than
//!   the current one, or any available migration the file has not recorded.
//! * A file without recorded migrations seeds the legacy ids synthesized
//!   from its numeric version, and every available migration is reported as
//!   applied so callers persist the full set.
//! * Pending migrations run in `available-migrations` order. Clojure reduces
//!   over a hash set, but the ordered set is the only stable contract we can
//!   copy, and the transforms in this batch do not depend on each other.
//!
//! The transforms here walk `:pages-index` and `:components` containers and
//! rebuild maps with their original variant (`Map`, `OrderedMap`,
//! `ObjectsMap`) so an objects map stays an objects map.

use errors::Cause;
use transit::{Map, Value};
use uuid::Uuid;

use crate::commands::cause;
use crate::commands::file_create::{AVAILABLE_MIGRATIONS, FILE_VERSION};

/// `migrate-data` methods ported in this crate.
pub const IMPLEMENTED: &[&str] = &[
    "legacy-2",
    "legacy-5",
    "0017-fix-layout-flex-dir",
    "0029-move-background-blur-out-of-blur",
    "0030-remove-stroke-per-side-attr",
];

/// What one `migrate-file` pass changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationOutcome {
    /// The full migration set the file must record, in available order.
    pub migrations: Vec<String>,
    /// Migrations actually applied by this pass.
    pub applied: Vec<String>,
    /// `app.common.files.defaults/version` after the pass.
    pub version: i64,
}

/// Available migrations missing from `migrations`, in available order.
#[must_use]
pub fn pending_migrations(migrations: &[String]) -> Vec<&'static str> {
    AVAILABLE_MIGRATIONS
        .iter()
        .copied()
        .filter(|name| !migrations.iter().any(|recorded| recorded == name))
        .collect()
}

/// Synthesize `legacy-N` ids for a file that predates `file_migration`.
#[must_use]
pub fn generate_migrations_from_version(version: Option<i64>) -> Vec<String> {
    let version = version.unwrap_or(0);
    AVAILABLE_MIGRATIONS
        .iter()
        .copied()
        .filter(|name| legacy_version(name).is_some_and(|value| value <= version))
        .map(str::to_owned)
        .collect()
}

/// `need-migration?`: a different version, or any available migration the
/// file has not recorded yet.
#[must_use]
pub fn need_migration(version: Option<i64>, migrations: &[String]) -> bool {
    version != Some(FILE_VERSION) || !pending_migrations(migrations).is_empty()
}

/// Apply every pending migration to `data`.
///
/// The caller passes the stored `file.version` and `file_migration` rows;
/// `data` must be the decoded main blob and receives `:id` like the
/// reference `update-file-data!`.
///
/// # Errors
///
/// Returns `internal/migration-not-implemented` for a pending id whose
/// transform has not landed. Normal files record every migration, so this
/// only fires for a legacy file that would otherwise be silently reported as
/// migrated.
pub fn migrate_file(
    declared_version: Option<i64>,
    migrations: &[String],
    file_id: Uuid,
    data: &mut Value,
) -> Result<MigrationOutcome, Cause> {
    if !data.is_map() {
        return Err(cause(
            "internal",
            "file-migration-data-invalid",
            Some("the file data is not a map"),
        ));
    }

    let version = declared_version.or_else(|| data.get_kw("version").and_then(Value::as_i64));
    let seeded = if migrations.is_empty() {
        generate_migrations_from_version(version)
    } else {
        migrations.to_vec()
    };
    let pending = pending_migrations(&seeded);

    set_key(data, "id", Value::Uuid(file_id));
    let mut applied = Vec::with_capacity(pending.len());
    for id in pending {
        apply_one(data, id)?;
        applied.push(id.to_owned());
    }
    remove_key(data, "version");

    let mut recorded = seeded;
    recorded.extend(applied.iter().cloned());
    Ok(MigrationOutcome {
        migrations: recorded,
        applied,
        version: FILE_VERSION,
    })
}

fn legacy_version(name: &str) -> Option<i64> {
    name.strip_prefix("legacy-")?.parse().ok()
}

fn apply_one(data: &mut Value, id: &str) -> Result<(), Cause> {
    match id {
        "legacy-2" => update_containers(data, |shape| Ok(normalize_shape_seq(shape))),
        "legacy-5" => {
            let Some(file_id) = data.get_kw("id").and_then(Value::as_uuid) else {
                return Err(cause(
                    "internal",
                    "file-migration-data-invalid",
                    Some("legacy-5 needs the file id"),
                ));
            };
            update_containers(data, move |shape| Ok(link_local_component(shape, file_id)))
        }
        "0017-fix-layout-flex-dir" => update_containers(data, |shape| Ok(fix_flex_dir(shape))),
        "0029-move-background-blur-out-of-blur" => {
            update_containers(data, |shape| Ok(move_background_blur(shape)))
        }
        "0030-remove-stroke-per-side-attr" => {
            update_containers(data, |shape| Ok(drop_stroke_per_side(shape)))
        }
        other => {
            let hint = format!("migration {other} is not implemented");
            Err(cause("internal", "migration-not-implemented", Some(&hint)))
        }
    }
}

/// legacy-2: old files stored `:shapes` as a seq; vectors are the new shape.
fn normalize_shape_seq(shape: &Value) -> Value {
    let Some(Value::List(items)) = shape.get_kw("shapes") else {
        return shape.clone();
    };
    let mut out = shape.clone();
    set_key(&mut out, "shapes", Value::Array(items.clone()));
    out
}

/// legacy-5: a local component instance without `:component-file` points at
/// the file that owns it.
fn link_local_component(shape: &Value, file_id: Uuid) -> Value {
    let has_component = shape
        .get_kw("component-id")
        .is_some_and(|value| !value.is_nil());
    let has_file = shape
        .get_kw("component-file")
        .is_some_and(|value| !value.is_nil());
    if !has_component || has_file {
        return shape.clone();
    }
    let mut out = shape.clone();
    set_key(&mut out, "component-file", Value::Uuid(file_id));
    out
}

/// 0017: the flex direction keyword was renamed.
fn fix_flex_dir(shape: &Value) -> Value {
    let is_reverse_row =
        shape.get_kw("layout-flex-dir").and_then(Value::as_keyword) == Some("reverse-row");
    if !is_reverse_row {
        return shape.clone();
    }
    let mut out = shape.clone();
    set_key(&mut out, "layout-flex-dir", Value::kw("row-reverse"));
    out
}

/// 0029: `:blur` used to carry a `:background-blur` map.
fn move_background_blur(shape: &Value) -> Value {
    let Some(blur) = shape.get_kw("blur") else {
        return shape.clone();
    };
    let is_background = blur.get_kw("type").and_then(Value::as_keyword) == Some("background-blur");
    if !is_background {
        return shape.clone();
    }
    let mut out = shape.clone();
    remove_key(&mut out, "blur");
    if out.get_kw("background-blur").is_none() {
        set_key(&mut out, "background-blur", blur.clone());
    }
    out
}

/// 0030: `:stroke-per-side` left the closed stroke schema.
fn drop_stroke_per_side(shape: &Value) -> Value {
    let Some(strokes) = shape.get_kw("strokes") else {
        return shape.clone();
    };
    let Some(updated) = map_sequence(strokes, |stroke| {
        let mut stroke = stroke.clone();
        remove_key(&mut stroke, "stroke-per-side");
        stroke
    }) else {
        return shape.clone();
    };
    let mut out = shape.clone();
    set_key(&mut out, "strokes", updated);
    out
}

/// Apply `f` to every shape under `:pages-index` and `:components`.
fn update_containers(
    data: &mut Value,
    f: impl Fn(&Value) -> Result<Value, Cause> + Copy,
) -> Result<(), Cause> {
    for key in ["pages-index", "components"] {
        let Some(containers) = data.get_kw(key).cloned() else {
            continue;
        };
        if !containers.is_map() {
            continue;
        }
        let updated = map_values(&containers, |container| {
            let Some(objects) = container.get_kw("objects") else {
                return Ok(container.clone());
            };
            let updated_objects = map_values(objects, f)?;
            let mut out = container.clone();
            set_key(&mut out, "objects", updated_objects);
            Ok(out)
        })?;
        set_key(data, key, updated);
    }
    Ok(())
}

/// Rebuild a map-shaped value, keeping its variant.
fn map_values(
    value: &Value,
    mut f: impl FnMut(&Value) -> Result<Value, Cause>,
) -> Result<Value, Cause> {
    let Some(map) = value.as_map() else {
        return Ok(value.clone());
    };
    let mut out = Map::new();
    for (key, item) in map.iter() {
        out.insert(key.clone(), f(item)?);
    }
    Ok(rebuild_like(value, out))
}

fn rebuild_like(original: &Value, map: Map) -> Value {
    match original {
        Value::OrderedMap(_) => Value::OrderedMap(map),
        Value::ObjectsMap(_) => Value::ObjectsMap(map),
        _ => Value::Map(map),
    }
}

fn map_sequence(value: &Value, mut f: impl FnMut(&Value) -> Value) -> Option<Value> {
    match value {
        Value::List(items) => Some(Value::List(items.iter().map(&mut f).collect())),
        Value::Array(items) => Some(Value::Array(items.iter().map(&mut f).collect())),
        _ => None,
    }
}

fn set_key(value: &mut Value, key: &str, new: Value) {
    if let Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) = value {
        map.insert(Value::kw(key), new);
    }
}

fn remove_key(value: &mut Value, key: &str) -> Option<Value> {
    match value {
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            map.remove(&Value::kw(key))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_migrations() -> Vec<String> {
        AVAILABLE_MIGRATIONS
            .iter()
            .map(|name| (*name).to_owned())
            .collect()
    }

    fn all_but(name: &str) -> Vec<String> {
        full_migrations()
            .into_iter()
            .filter(|item| item != name)
            .collect()
    }

    fn page_with(objects: Map) -> Value {
        Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(Uuid::nil()),
                    Value::map([(Value::kw("objects"), Value::ObjectsMap(objects))]),
                )]),
            ),
            (
                Value::kw("components"),
                Value::map([(
                    Value::Uuid(Uuid::from_u128(1)),
                    Value::map([(Value::kw("objects"), Value::Map(Map::new()))]),
                )]),
            ),
        ])
    }

    fn shape_in(data: &Value) -> &Value {
        data.get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .and_then(|objects| objects.get(&Value::Uuid(Uuid::from_u128(7))))
            .expect("shape")
    }

    fn single_shape(shape: Value) -> Value {
        let mut objects = Map::new();
        objects.insert(Value::Uuid(Uuid::from_u128(7)), shape);
        page_with(objects)
    }

    #[test]
    fn implemented_names_are_a_subsequence_of_available() {
        let expected: Vec<&str> = AVAILABLE_MIGRATIONS
            .iter()
            .copied()
            .filter(|name| IMPLEMENTED.contains(name))
            .collect();
        assert_eq!(expected, IMPLEMENTED);
    }

    #[test]
    fn need_migration_covers_version_and_missing_rows() {
        let full = full_migrations();
        assert!(need_migration(None, &full));
        assert!(need_migration(Some(FILE_VERSION - 1), &full));
        assert!(need_migration(Some(FILE_VERSION), &[]));
        assert!(!need_migration(Some(FILE_VERSION), &full));
        // Extra recorded rows do not make a current file stale.
        let mut extra = full.clone();
        extra.push("future-migration".to_owned());
        assert!(!need_migration(Some(FILE_VERSION), &extra));
    }

    #[test]
    fn legacy_ids_follow_the_numeric_version() {
        assert!(generate_migrations_from_version(Some(1)).is_empty());
        assert_eq!(
            generate_migrations_from_version(Some(3)),
            vec!["legacy-2".to_owned(), "legacy-3".to_owned()]
        );
        // 4 has no legacy row of its own.
        assert_eq!(
            generate_migrations_from_version(Some(4)),
            vec!["legacy-2".to_owned(), "legacy-3".to_owned()]
        );
        let all_legacy: Vec<String> = AVAILABLE_MIGRATIONS
            .iter()
            .filter(|name| name.starts_with("legacy-"))
            .map(|name| (*name).to_owned())
            .collect();
        assert_eq!(
            generate_migrations_from_version(Some(FILE_VERSION)),
            all_legacy
        );
        assert!(generate_migrations_from_version(None).is_empty());
    }

    #[test]
    fn pending_keeps_available_order() {
        let pending = pending_migrations(&[]);
        assert_eq!(pending, AVAILABLE_MIGRATIONS.to_vec());
        let pending = pending_migrations(&[AVAILABLE_MIGRATIONS[0].to_owned()]);
        assert_eq!(pending.len(), AVAILABLE_MIGRATIONS.len() - 1);
        assert_eq!(pending[0], AVAILABLE_MIGRATIONS[1]);
    }

    #[test]
    fn legacy_2_turns_a_shapes_seq_into_a_vector() {
        let shape = Value::map([(Value::kw("shapes"), Value::List(vec![Value::str("a")]))]);
        let shape = normalize_shape_seq(&shape);
        assert_eq!(
            shape.get_kw("shapes"),
            Some(&Value::Array(vec![Value::str("a")]))
        );

        let mut data = single_shape(Value::map([
            (Value::kw("shapes"), Value::List(vec![Value::str("a")])),
            (Value::kw("name"), Value::str("keep")),
        ]));
        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-2"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        assert_eq!(
            shape_in(&data).get_kw("shapes"),
            Some(&Value::Array(vec![Value::str("a")]))
        );
        assert_eq!(
            shape_in(&data).get_kw("name").and_then(Value::as_str),
            Some("keep")
        );
    }

    #[test]
    fn legacy_2_leaves_vectors_alone() {
        let shape = Value::map([(Value::kw("shapes"), Value::Array(vec![Value::str("a")]))]);
        assert_eq!(normalize_shape_seq(&shape), shape);
    }

    #[test]
    fn legacy_5_fills_the_local_component_file() {
        let shape = Value::map([
            (Value::kw("component-id"), Value::Uuid(Uuid::from_u128(9))),
            (Value::kw("component-file"), Value::Nil),
        ]);
        let shape = link_local_component(&shape, Uuid::from_u128(42));
        assert_eq!(
            shape.get_kw("component-file").and_then(Value::as_uuid),
            Some(Uuid::from_u128(42))
        );

        let external = Value::map([
            (Value::kw("component-id"), Value::Uuid(Uuid::from_u128(9))),
            (Value::kw("component-file"), Value::Uuid(Uuid::from_u128(5))),
        ]);
        assert_eq!(link_local_component(&external, Uuid::nil()), external);

        let plain = Value::map([(Value::kw("name"), Value::str("rect"))]);
        assert_eq!(link_local_component(&plain, Uuid::nil()), plain);
    }

    #[test]
    fn legacy_5_runs_with_the_file_id() {
        let mut data = single_shape(Value::map([
            (Value::kw("component-id"), Value::Uuid(Uuid::from_u128(9))),
            (Value::kw("component-file"), Value::Nil),
        ]));
        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-5"),
            Uuid::from_u128(77),
            &mut data,
        )
        .expect("migrate");
        assert_eq!(
            shape_in(&data)
                .get_kw("component-file")
                .and_then(Value::as_uuid),
            Some(Uuid::from_u128(77))
        );
        assert_eq!(
            data.get_kw("id").and_then(Value::as_uuid),
            Some(Uuid::from_u128(77))
        );
    }

    #[test]
    fn flex_direction_keyword_is_renamed() {
        let shape = Value::map([(Value::kw("layout-flex-dir"), Value::kw("reverse-row"))]);
        let shape = fix_flex_dir(&shape);
        assert_eq!(
            shape.get_kw("layout-flex-dir").and_then(Value::as_keyword),
            Some("row-reverse")
        );

        let row = Value::map([(Value::kw("layout-flex-dir"), Value::kw("row"))]);
        assert_eq!(fix_flex_dir(&row), row);
    }

    #[test]
    fn background_blur_moves_out_of_blur() {
        let blur = Value::map([
            (Value::kw("type"), Value::kw("background-blur")),
            (Value::kw("value"), Value::Integer(8)),
        ]);
        let shape = Value::map([(Value::kw("blur"), blur.clone())]);
        let shape = move_background_blur(&shape);
        assert!(shape.get_kw("blur").is_none());
        assert_eq!(shape.get_kw("background-blur"), Some(&blur));

        // An existing background blur wins and the mis-typed one is dropped.
        let existing = Value::map([(Value::kw("type"), Value::kw("background-blur"))]);
        let shape = Value::map([
            (Value::kw("blur"), blur),
            (Value::kw("background-blur"), existing.clone()),
        ]);
        let shape = move_background_blur(&shape);
        assert!(shape.get_kw("blur").is_none());
        assert_eq!(shape.get_kw("background-blur"), Some(&existing));

        let layer = Value::map([
            (Value::kw("type"), Value::kw("layer-blur")),
            (Value::kw("value"), Value::Integer(3)),
        ]);
        let shape = Value::map([(Value::kw("blur"), layer.clone())]);
        assert_eq!(move_background_blur(&shape), shape);
    }

    #[test]
    fn stroke_per_side_is_removed_but_widths_stay() {
        let stroke = Value::map([
            (Value::kw("stroke-per-side"), Value::Bool(true)),
            (Value::kw("stroke-width-top"), Value::Integer(2)),
        ]);
        let shape = Value::map([(Value::kw("strokes"), Value::List(vec![stroke.clone()]))]);
        let shape = drop_stroke_per_side(&shape);
        let Some(Value::List(strokes)) = shape.get_kw("strokes") else {
            panic!("strokes")
        };
        assert!(strokes[0].get_kw("stroke-per-side").is_none());
        assert_eq!(
            strokes[0]
                .get_kw("stroke-width-top")
                .and_then(Value::as_i64),
            Some(2)
        );
    }

    #[test]
    fn unimplemented_migrations_fail_closed() {
        let mut data = page_with(Map::new());
        let error = migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-3"),
            Uuid::nil(),
            &mut data,
        )
        .expect_err("legacy-3 is not ported");
        let Cause::Error(payload) = error else {
            panic!("expected an ex-data error")
        };
        assert_eq!(
            payload.data.get_kw("code").and_then(Value::as_keyword),
            Some("migration-not-implemented")
        );
    }

    #[test]
    fn migrate_reports_the_full_set_and_the_current_version() {
        let mut data = single_shape(Value::map([
            (
                Value::kw("strokes"),
                Value::List(vec![Value::map([(
                    Value::kw("stroke-per-side"),
                    Value::Bool(true),
                )])]),
            ),
            (Value::kw("version"), Value::Integer(66)),
        ]));
        let outcome = migrate_file(
            None,
            &all_but("0030-remove-stroke-per-side-attr"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        assert_eq!(
            outcome.applied,
            vec!["0030-remove-stroke-per-side-attr".to_owned()]
        );
        assert_eq!(outcome.migrations, full_migrations());
        assert_eq!(outcome.version, FILE_VERSION);
        // The old embedded version is dropped from the data.
        assert!(data.get_kw("version").is_none());
        let Some(Value::List(strokes)) = shape_in(&data).get_kw("strokes") else {
            panic!("strokes")
        };
        assert!(strokes[0].get_kw("stroke-per-side").is_none());
    }

    #[test]
    fn no_pending_migrations_leave_the_data_untouched() {
        let mut data = single_shape(Value::map([(
            Value::kw("strokes"),
            Value::List(vec![Value::map([(
                Value::kw("stroke-per-side"),
                Value::Bool(true),
            )])]),
        )]));
        let before = data.clone();
        let outcome = migrate_file(
            Some(FILE_VERSION),
            &full_migrations(),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        assert!(outcome.applied.is_empty());
        assert_eq!(outcome.migrations, full_migrations());
        // Only `:id` is added, like the reference `assoc :id id`.
        assert!(data.get_kw("id").is_some());
        assert_eq!(shape_in(&data), shape_in(&before));
    }

    #[test]
    fn missing_prior_rows_seed_the_legacy_set() {
        let mut data = single_shape(Value::map([(Value::kw("name"), Value::str("x"))]));
        let error = migrate_file(Some(FILE_VERSION), &[], Uuid::nil(), &mut data)
            .expect_err("the non-legacy transforms are not ported");
        let Cause::Error(payload) = error else {
            panic!("expected an ex-data error")
        };
        assert_eq!(
            payload.data.get_kw("code").and_then(Value::as_keyword),
            Some("migration-not-implemented")
        );
    }
}
