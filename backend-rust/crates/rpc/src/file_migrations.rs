//! `app.common.files.migrations` (M191).
//!
//! The Clojure namespace mixes four navigation rules and 86 data
//! transformations. This module ports every registered transform and fails
//! closed with `internal/migration-not-implemented` for unknown ids.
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
use transit::{Map, PathData, SegmentKind, Set, Value};
use uuid::Uuid;

use crate::commands::cause;
use crate::commands::file_create::{AVAILABLE_MIGRATIONS, FILE_VERSION};
use crate::file_validation::Libraries;

/// `migrate-data` methods ported in this crate.
pub const IMPLEMENTED: &[&str] = &[
    "legacy-2",
    "legacy-3",
    "legacy-5",
    "legacy-6",
    "legacy-7",
    "legacy-8",
    "legacy-9",
    "legacy-10",
    "legacy-11",
    "legacy-12",
    "legacy-13",
    "legacy-14",
    "legacy-16",
    "legacy-17",
    "legacy-18",
    "legacy-19",
    "legacy-25",
    "legacy-26",
    "legacy-27",
    "legacy-28",
    "legacy-29",
    "legacy-31",
    "legacy-32",
    "legacy-33",
    "legacy-34",
    "legacy-36",
    "legacy-37",
    "legacy-38",
    "legacy-39",
    "legacy-40",
    "legacy-41",
    "legacy-42",
    "legacy-43",
    "legacy-44",
    "legacy-45",
    "legacy-46",
    "legacy-47",
    "legacy-48",
    "legacy-49",
    "legacy-50",
    "legacy-51",
    "legacy-52",
    "legacy-53",
    "legacy-54",
    "legacy-55",
    "legacy-56",
    "legacy-57",
    "legacy-59",
    "legacy-62",
    "legacy-65",
    "legacy-66",
    "legacy-67",
    "0001-remove-tokens-from-groups",
    "0002-normalize-bool-content-v2",
    "0002-clean-shape-interactions",
    "0003-fix-root-shape",
    "0003-convert-path-content-v2",
    "0005-deprecate-image-type",
    "0006-fix-old-texts-fills",
    "0008-fix-library-colors-v4",
    "0009-clean-library-colors",
    "0009-add-partial-text-touched-flags",
    "0010-fix-swap-slots-pointing-non-existent-shapes",
    "0011-fix-invalid-text-touched-flags",
    "0012-fix-position-data",
    "0013-fix-component-path",
    "0013-clear-invalid-strokes-and-fills",
    "0014-fix-tokens-lib-duplicate-ids",
    "0014-clear-components-nil-objects",
    "0015-fix-text-attrs-blank-strings",
    "0015-clean-shadow-color",
    "0016-copy-fills-from-position-data-to-text-node",
    "0017-fix-layout-flex-dir",
    "0018-remove-unneeded-objects-from-components",
    "0019-fix-missing-swap-slots",
    "0020-sync-component-id-with-near-main",
    "0021-fix-shape-svg-attrs",
    "0022-normalize-component-root-and-resync",
    "0023-repair-token-themes-with-inexistent-sets",
    "0024b-fix-stroke-cap-placement",
    "0025-repair-empty-text-content",
    "0026-fix-svg-raw-shapes-uuids",
    "0027-separate-tokens-status",
    "0028-normalize-constrained-values",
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
    /// Features the migrations registered (`cfeat/*new*`).
    pub features: Vec<String>,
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
/// Returns `internal/migration-not-implemented` for an unknown id. This keeps
/// future migration rows from being silently reported as applied.
pub fn migrate_file(
    declared_version: Option<i64>,
    migrations: &[String],
    file_id: Uuid,
    data: &mut Value,
) -> Result<MigrationOutcome, Cause> {
    migrate_file_with_libraries(
        declared_version,
        migrations,
        file_id,
        data,
        &Libraries::new(),
    )
}

/// Migration entry point with the linked libraries resolved, so transforms
/// that walk component references can cross file boundaries.
///
/// # Errors
///
/// Fails when the data is not a map or when a pending transform reports an
/// invalid shape.
pub fn migrate_file_with_libraries(
    declared_version: Option<i64>,
    migrations: &[String],
    file_id: Uuid,
    data: &mut Value,
    libraries: &Libraries,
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
    let mut features = Vec::new();
    for id in pending {
        apply_one_with_libraries(data, id, libraries)?;
        applied.push(id.to_owned());
        for feature in migration_features(id) {
            if !features.iter().any(|item| item == feature) {
                features.push((*feature).to_owned());
            }
        }
    }
    remove_key(data, "version");

    let mut recorded = seeded;
    recorded.extend(applied.iter().cloned());
    Ok(MigrationOutcome {
        migrations: recorded,
        applied,
        version: FILE_VERSION,
        features,
    })
}

/// `bfl/clean-file`: normalize decoded data before the GC passes.
///
/// The shape fixes mirror `app.binfile.cleaner/clean-shape-post-decode`
/// (shadows, legacy flex direction, svg props) and the container pass drops
/// a `nil` key from every `:objects` map. Root-shape geometry regeneration
/// stays in migration `0003-fix-root-shape`.
///
/// Returns whether the data changed.
pub fn clean_file_data(data: &mut Value) -> bool {
    let before = data.clone();
    let _ = update_containers(data, |shape| Ok(clean_shape(shape)));
    let _ = update_container_maps(data, |container| Ok(drop_nil_object_key(container)));
    *data = drop_nil_entries(data);
    *data != before
}

fn clean_shape(shape: &Value) -> Value {
    let shape = clean_shadow_colors(shape);
    let shape = fix_flex_dir(&shape);
    let Some(attrs) = shape.get_kw("svg-attrs").and_then(Value::as_map) else {
        return shape;
    };
    let mut out = shape.clone();
    set_key(&mut out, "svg-attrs", Value::Map(svg_attrs_to_props(attrs)));
    out
}

fn legacy_version(name: &str) -> Option<i64> {
    name.strip_prefix("legacy-")?.parse().ok()
}

#[allow(
    clippy::too_many_lines,
    reason = "one dispatch arm per ported migration"
)]
fn apply_one_with_libraries(
    data: &mut Value,
    id: &str,
    libraries: &Libraries,
) -> Result<(), Cause> {
    match id {
        "legacy-2" => update_containers(data, |shape| Ok(normalize_shape_seq(shape))),
        "legacy-3" => update_pages(data, |page| Ok(migrate_legacy_3_page(page))),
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
        "legacy-6" => update_containers(data, |shape| Ok(fix_line_paths(shape))),
        "legacy-7" => update_pages(data, |page| {
            let Some(objects) = page.get_kw("objects") else {
                return Ok(page.clone());
            };
            update_objects(page, move |shape| {
                Ok(drop_dangling_interactions(shape, objects))
            })
        }),
        "legacy-8" => {
            clean_group_containers(data);
            Ok(())
        }
        "legacy-9" => update_pages(data, |page| Ok(clean_orphan_groups(page))),
        "legacy-10" => update_pages(data, |page| Ok(drop_page_root_rect(page))),
        "legacy-11" => update_pages(data, |page| {
            let Some(objects) = page.get_kw("objects") else {
                return Ok(page.clone());
            };
            update_objects(page, move |shape| {
                Ok(drop_missing_frame_children(shape, objects))
            })
        }),
        "legacy-12" => update_pages(data, |page| Ok(fix_saved_grids(page))),
        "legacy-13" => update_containers(data, |shape| Ok(add_image_radius(shape))),
        "legacy-14" => {
            clean_legacy_image_fills(data);
            Ok(())
        }
        "legacy-16" => update_containers(data, |shape| Ok(migrate_legacy_fill_stroke(shape))),
        "legacy-17" => update_containers(data, |shape| Ok(drop_legacy_image_fill(shape))),
        "legacy-18" => update_containers(data, |shape| Ok(drop_text_position_data(shape))),
        "legacy-19" => update_containers(data, |shape| Ok(drop_invalid_position_data(shape))),
        "legacy-25" => update_containers(data, |shape| Ok(normalize_shape_selrect(shape))),
        "legacy-26" => update_containers(data, |shape| Ok(fix_nil_transforms(shape))),
        "legacy-27" => update_containers(data, |shape| Ok(rename_component_flags(shape))),
        "legacy-28" => update_container_maps(data, |container| {
            let Some(objects) = container.get_kw("objects") else {
                return Ok(container.clone());
            };
            update_objects(container, move |shape| Ok(fix_frame_id(shape, objects)))
        }),
        "legacy-29" => update_containers(data, |shape| Ok(fix_text_reference_ids(shape))),
        "legacy-31" => update_containers(data, |shape| Ok(rename_thumbnail_flag(shape))),
        "legacy-32" => update_containers(data, |shape| Ok(fix_svg_attrs(shape))),
        "legacy-33" => update_pages(data, |page| {
            update_objects(page, |shape| Ok(fix_root_shape(shape)))
        }),
        "legacy-34" => update_containers(data, |shape| Ok(drop_path_geometry(shape))),
        "legacy-36" => update_container_maps(data, |container| Ok(drop_nil_object_key(container))),
        "legacy-37" => {
            *data = drop_nil_entries(data);
            Ok(())
        }
        "legacy-38" => update_containers(data, |shape| Ok(fix_gradient_types(shape))),
        "legacy-39" => update_containers(data, |shape| Ok(add_empty_content(shape))),
        "legacy-40" => update_containers(data, |shape| Ok(fix_frame_with_content(shape))),
        "legacy-41" => update_containers(data, |shape| Ok(repair_geometry(shape))),
        "legacy-42" => update_containers(data, |shape| Ok(add_empty_children(shape))),
        "legacy-43" => update_containers(data, |shape| Ok(fix_text_node_attrs(shape))),
        "legacy-44" => update_containers(data, |shape| Ok(fix_string_shadow_colors(shape))),
        "legacy-45" => update_pages(data, |page| {
            update_objects(page, |shape| Ok(fix_missing_frame_parent(shape)))
        }),
        "legacy-46" => update_containers(data, |shape| Ok(drop_thumbnail(shape))),
        "legacy-47" => {
            let snapshot = data.clone();
            let file_id = data.get_kw("id").and_then(Value::as_uuid);
            update_pages(data, |page| {
                Ok(drop_unchanged_swap_slots(page, &snapshot, file_id))
            })
        }
        "legacy-48" => update_pages(data, |page| {
            update_objects(page, |shape| Ok(drop_orphan_swap_slot(shape)))
        }),
        "legacy-49" => update_pages(data, |page| Ok(drop_hidden_interaction_shapes(page))),
        "legacy-50" => update_containers(data, |shape| Ok(normalize_path_segments(shape))),
        "legacy-51" => {
            filter_library_colors(data);
            Ok(())
        }
        "legacy-52" => update_pages(data, |page| {
            update_objects(page, |shape| Ok(rename_wrap_type(shape)))
        }),
        "legacy-53" => update_containers(data, |shape| Ok(fix_nil_transforms(shape))),
        "legacy-54" => update_containers(data, |shape| Ok(fix_legacy_shadows(shape))),
        "legacy-55" => update_pages(data, |page| Ok(move_page_options(page))),
        "legacy-56" => update_containers(data, |shape| Ok(fix_legacy_fills_and_refs(shape))),
        "legacy-57" => {
            remove_nil_pages(data);
            update_pages(data, |page| Ok(fix_comment_thread_positions(page)))
        }
        "legacy-59" => update_containers(data, |shape| Ok(keywordize_touched(shape))),
        "legacy-62" => {
            detach_component_cycle_instances(data);
            Ok(())
        }
        "legacy-65" => {
            strip_plugin_data_nils_everywhere(data);
            Ok(())
        }
        "legacy-66" => update_containers(data, |shape| Ok(copy_radius_from_rx(shape))),
        "legacy-67" => update_containers(data, |shape| Ok(reverse_shadows(shape))),
        "0001-remove-tokens-from-groups" => update_pages(data, |page| {
            update_objects(page, |shape| Ok(remove_tokens_from_groups(shape)))
        }),
        "0006-fix-old-texts-fills" => {
            update_containers(data, |shape| Ok(migrate_old_text_fills(shape)))
        }
        "0008-fix-library-colors-v4" => {
            fix_library_colors(data);
            Ok(())
        }
        "0009-clean-library-colors" => {
            clean_library_colors(data);
            Ok(())
        }
        "0009-add-partial-text-touched-flags" => {
            add_partial_text_touched_flags(data, libraries)?;
            Ok(())
        }
        "0010-fix-swap-slots-pointing-non-existent-shapes" => {
            fix_swap_slots_pointing_non_existent_shapes(data, libraries)?;
            Ok(())
        }
        "0002-normalize-bool-content-v2" => {
            update_containers(data, |shape| Ok(normalize_bool_content(shape)))
        }
        "0002-clean-shape-interactions" => {
            update_containers(data, |shape| Ok(clean_shape_interactions(shape)))
        }
        "0003-fix-root-shape" => {
            update_containers(data, |shape| Ok(fix_root_shape(shape)))?;
            *data = drop_nil_entries(data);
            Ok(())
        }
        "0003-convert-path-content-v2" => update_containers(data, convert_path_content),
        "0005-deprecate-image-type" => {
            update_containers(data, |shape| Ok(deprecate_image_type(shape)))
        }
        "0011-fix-invalid-text-touched-flags" => {
            update_containers(data, |shape| Ok(fix_text_touched_flags(shape)))
        }
        "0012-fix-position-data" => update_containers(data, |shape| Ok(fix_position_data(shape))),
        "0013-fix-component-path" => {
            let Some(components) = data.get_kw("components").cloned() else {
                return Ok(());
            };
            if !components.is_map() {
                return Ok(());
            }
            let updated = map_values(&components, |component| Ok(fix_component_path(component)))?;
            set_key(data, "components", updated);
            Ok(())
        }
        "0013-clear-invalid-strokes-and-fills" => {
            update_containers(data, |shape| Ok(clear_invalid_paints(shape)))
        }
        "0014-fix-tokens-lib-duplicate-ids" => {
            if let Some(tokens) = data.get_kw("tokens-lib").cloned() {
                set_key(data, "tokens-lib", dedupe_token_set_ids(&tokens));
            }
            Ok(())
        }
        "0014-clear-components-nil-objects" => {
            let Some(components) = data.get_kw("components").cloned() else {
                return Ok(());
            };
            if !components.is_map() {
                return Ok(());
            }
            let updated = map_values(&components, |component| Ok(drop_nil_entries(component)))?;
            set_key(data, "components", updated);
            Ok(())
        }
        "0015-fix-text-attrs-blank-strings" => {
            update_containers(data, |shape| Ok(fix_blank_text_attrs(shape)))
        }
        "0015-clean-shadow-color" => {
            update_containers(data, |shape| Ok(clean_shadow_colors(shape)))
        }
        "0016-copy-fills-from-position-data-to-text-node" => {
            update_containers(data, |shape| Ok(copy_text_fills(shape)))
        }
        "0017-fix-layout-flex-dir" => update_containers(data, |shape| Ok(fix_flex_dir(shape))),
        "0018-remove-unneeded-objects-from-components" => {
            fix_component_objects(data);
            Ok(())
        }
        "0019-fix-missing-swap-slots" => {
            fix_missing_swap_slots(data, libraries);
            Ok(())
        }
        "0020-sync-component-id-with-near-main" => {
            sync_component_ids(data, libraries);
            Ok(())
        }
        "0021-fix-shape-svg-attrs" => update_containers(data, |shape| Ok(fix_svg_attrs(shape))),
        "0022-normalize-component-root-and-resync" => {
            normalize_component_root(data);
            fix_missing_swap_slots(data, libraries);
            sync_component_ids(data, libraries);
            Ok(())
        }
        "0023-repair-token-themes-with-inexistent-sets" => {
            if let Some(tokens) = data.get_kw("tokens-lib").cloned() {
                set_key(data, "tokens-lib", repair_token_themes(&tokens));
            }
            Ok(())
        }
        "0024b-fix-stroke-cap-placement" => {
            update_containers(data, |shape| Ok(fix_stroke_caps(shape)))
        }
        "0025-repair-empty-text-content" => {
            update_containers(data, |shape| Ok(repair_text_content(shape)))
        }
        "0026-fix-svg-raw-shapes-uuids" => {
            update_containers(data, |shape| Ok(fix_svg_raw_shape_uuids(shape)))
        }
        "0027-separate-tokens-status" => {
            separate_tokens_status(data);
            Ok(())
        }
        "0028-normalize-constrained-values" => {
            update_pages(data, |page| Ok(repair_constrained_page(page)))?;
            let Some(components) = data.get_kw("components").cloned() else {
                return Ok(());
            };
            if !components.is_map() {
                return Ok(());
            }
            let updated = map_values(&components, |component| {
                Ok(repair_constrained_container(component))
            })?;
            set_key(data, "components", updated);
            Ok(())
        }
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

fn migration_features(id: &str) -> &'static [&'static str] {
    match id {
        "0003-convert-path-content-v2" => &["fdata/path-data"],
        "0021-fix-shape-svg-attrs" | "legacy-25" | "legacy-32" => &["fdata/shape-data-type"],
        _ => &[],
    }
}

/// 0003: old path and bool content is a segment vector, not packed path data.
fn convert_path_content(shape: &Value) -> Result<Value, Cause> {
    let kind = shape.get_kw("type").and_then(Value::as_keyword);
    if !matches!(kind, Some("bool" | "path")) {
        return Ok(shape.clone());
    }

    let content = match shape.get_kw("content") {
        Some(Value::PathData(_)) => return Ok(shape.clone()),
        None | Some(Value::Nil) => Value::PathData(PathData::from_bytes(Vec::new())),
        Some(content) => Value::PathData(pack_path_segments(content)?),
    };

    let mut out = shape.clone();
    set_key(&mut out, "content", content);
    Ok(out)
}

fn pack_path_segments(content: &Value) -> Result<PathData, Cause> {
    let (Value::List(items) | Value::Array(items)) = content else {
        return Err(invalid_path_content("content is not a segment vector"));
    };

    let mut bytes = Vec::with_capacity(items.len() * PathData::SEGMENT_U8_SIZE);
    for item in items {
        let map = item
            .as_map()
            .ok_or_else(|| invalid_path_content("a path segment is not a map"))?;
        let command = map
            .get_kw("command")
            .and_then(path_command)
            .ok_or_else(|| invalid_path_content("a path segment has no valid command"))?;

        let mut segment = [0_u8; PathData::SEGMENT_U8_SIZE];
        let code = match command {
            "move-to" => 1_i16,
            "line-to" => 2,
            "curve-to" => 3,
            "close-path" => 4,
            _ => {
                return Err(invalid_path_content(
                    "a path segment has an unknown command",
                ))
            }
        };
        segment[0..2].copy_from_slice(&code.to_le_bytes());

        match command {
            "move-to" | "line-to" => {
                let params = map
                    .get_kw("params")
                    .and_then(Value::as_map)
                    .ok_or_else(|| invalid_path_content("a path segment has no params"))?;
                let (x, y) = path_xy(params)?;
                write_path_float(&mut segment, 20, x);
                write_path_float(&mut segment, 24, y);
            }
            "curve-to" => {
                let params = map
                    .get_kw("params")
                    .and_then(Value::as_map)
                    .ok_or_else(|| invalid_path_content("a curve segment has no params"))?;
                let (x, y) = path_xy(params)?;
                let c1x = optional_path_number(params, "c1x")?.unwrap_or(x);
                let c1y = optional_path_number(params, "c1y")?.unwrap_or(y);
                let c2x = optional_path_number(params, "c2x")?.unwrap_or(x);
                let c2y = optional_path_number(params, "c2y")?.unwrap_or(y);
                write_path_float(&mut segment, 4, c1x);
                write_path_float(&mut segment, 8, c1y);
                write_path_float(&mut segment, 12, c2x);
                write_path_float(&mut segment, 16, c2y);
                write_path_float(&mut segment, 20, x);
                write_path_float(&mut segment, 24, y);
            }
            "close-path" => {}
            _ => unreachable!("the command was checked above"),
        }
        bytes.extend_from_slice(&segment);
    }
    Ok(PathData::from_bytes(bytes))
}

fn path_command(value: &Value) -> Option<&str> {
    let command = match value {
        Value::Keyword(command) | Value::Str(command) => command.as_str(),
        _ => return None,
    };
    Some(match command {
        "moveTo" => "move-to",
        "lineTo" => "line-to",
        "curveTo" => "curve-to",
        "closePath" => "close-path",
        other => other,
    })
}

fn path_xy(params: &Map) -> Result<(f64, f64), Cause> {
    let x = required_path_number(params, "x")?;
    let y = required_path_number(params, "y")?;
    Ok((x, y))
}

fn required_path_number(map: &Map, key: &str) -> Result<f64, Cause> {
    optional_path_number(map, key)?
        .ok_or_else(|| invalid_path_content("a path coordinate is missing"))
}

fn optional_path_number(map: &Map, key: &str) -> Result<Option<f64>, Cause> {
    match map.get_kw(key) {
        None => Ok(None),
        Some(value) => value
            .as_f64()
            .map(Some)
            .ok_or_else(|| invalid_path_content("a path coordinate is not a number")),
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "PathData stores coordinates as float32"
)]
fn write_path_float(segment: &mut [u8], offset: usize, value: f64) {
    let value = value.clamp(
        f64::from(PathData::MIN_SAFE_COORD),
        f64::from(PathData::MAX_SAFE_COORD),
    );
    segment[offset..offset + 4].copy_from_slice(&(value as f32).to_le_bytes());
}

fn invalid_path_content(hint: &str) -> Cause {
    cause(
        "internal",
        "file-migration-invalid-path-content",
        Some(hint),
    )
}

/// legacy-3: old paths stored a point vector in `:segments`.
fn migrate_legacy_3_page(page: &Value) -> Value {
    let Some(objects) = page.get_kw("objects") else {
        return page.clone();
    };
    let updated = map_values_infallible(objects, migrate_legacy_3_shape);
    let mut out = page.clone();
    set_key(&mut out, "objects", updated);
    out
}

fn migrate_legacy_3_shape(shape: &Value) -> Value {
    let mut out = shape.clone();
    let mut kind = out
        .get_kw("type")
        .and_then(Value::as_keyword)
        .map(str::to_owned);
    if kind.as_deref() == Some("curve") {
        set_key(&mut out, "type", Value::kw("path"));
        kind = Some("path".to_owned());
    }

    if kind.as_deref() == Some("path") && out.get_kw("content").is_none() {
        if let Some(segments) = out.get_kw("segments") {
            let content = legacy_points_to_content(segments, truthy(out.get_kw("close?")));
            let selrect = path_content_selrect(&content);
            let points = root_points(&selrect, None, "path");
            remove_key(&mut out, "segments");
            remove_key(&mut out, "close?");
            set_key(&mut out, "content", content);
            set_key(&mut out, "selrect", selrect);
            set_key(&mut out, "points", Value::Array(points));
        }
    }

    let is_root = out.get_kw("id").and_then(Value::as_uuid) == Some(Uuid::nil());
    if kind.as_deref() == Some("frame") && !is_root {
        if let Some(selrect) = geometry_selrect(&out) {
            let points = root_points(&selrect, None, "frame");
            set_key(&mut out, "selrect", selrect);
            set_key(&mut out, "points", Value::Array(points));
        }
    }

    if !is_root && is_empty_sequence(out.get_kw("points")) {
        if let Some(selrect) = out.get_kw("selrect").cloned() {
            set_key(&mut out, "selrect", rect_from_value(&selrect));
        }
        out = setup_shape_with_selrect(&out);
    }
    out
}

fn legacy_points_to_content(points: &Value, close: bool) -> Value {
    let Some(points) = points.items() else {
        return Value::Array(Vec::new());
    };
    let Some(first) = points.first().and_then(|point| point_xy(point)) else {
        return Value::Array(Vec::new());
    };
    let mut content = vec![path_segment("move-to", &[("x", first.0), ("y", first.1)])];
    for point in points.iter().skip(1) {
        if let Some((x, y)) = point_xy(point) {
            content.push(path_segment("line-to", &[("x", x), ("y", y)]));
        }
    }
    if close {
        content.push(Value::map([(
            Value::kw("command"),
            Value::kw("close-path"),
        )]));
    }
    Value::Array(content)
}

fn point_xy(value: &Value) -> Option<(f64, f64)> {
    Some((
        value.get_kw("x").and_then(number_as_f64)?,
        value.get_kw("y").and_then(number_as_f64)?,
    ))
}

fn path_segment(command: &str, params: &[(&str, f64)]) -> Value {
    let mut map = Map::new();
    for (key, value) in params {
        map.insert(Value::kw(*key), Value::Double(*value));
    }
    Value::map([
        (Value::kw("command"), Value::kw(command)),
        (Value::kw("params"), Value::Map(map)),
    ])
}

fn path_content_selrect(content: &Value) -> Value {
    let mut points = Vec::new();
    match content {
        Value::PathData(path) => {
            for segment in path.segments() {
                match segment.kind {
                    SegmentKind::ClosePath => {}
                    SegmentKind::MoveTo | SegmentKind::LineTo => {
                        points.push((f64::from(segment.x), f64::from(segment.y)));
                    }
                    SegmentKind::CurveTo => {
                        points.push((f64::from(segment.c1x), f64::from(segment.c1y)));
                        points.push((f64::from(segment.c2x), f64::from(segment.c2y)));
                        points.push((f64::from(segment.x), f64::from(segment.y)));
                    }
                }
            }
        }
        Value::List(items) | Value::Array(items) => {
            for item in items {
                let Some(params) = item.get_kw("params").and_then(Value::as_map) else {
                    continue;
                };
                let command = item.get_kw("command").and_then(path_command);
                if command == Some("close-path") {
                    continue;
                }
                if let Some(x) = params.get_kw("x").and_then(number_as_f64) {
                    if let Some(y) = params.get_kw("y").and_then(number_as_f64) {
                        points.push((x, y));
                    }
                }
                if command == Some("curve-to") {
                    for prefix in ["c1", "c2"] {
                        let x = params.get_kw(&format!("{prefix}x")).and_then(number_as_f64);
                        let y = params.get_kw(&format!("{prefix}y")).and_then(number_as_f64);
                        if let (Some(x), Some(y)) = (x, y) {
                            points.push((x, y));
                        }
                    }
                }
            }
        }
        _ => {}
    }
    points_bbox_rect(&points)
}

fn points_bbox_rect(points: &[(f64, f64)]) -> Value {
    let Some((first, rest)) = points.split_first() else {
        return make_shape_rect(0.0, 0.0, 0.01, 0.01);
    };
    let mut min_x = first.0;
    let mut min_y = first.1;
    let mut max_x = first.0;
    let mut max_y = first.1;
    for (x, y) in rest {
        min_x = min_x.min(*x);
        min_y = min_y.min(*y);
        max_x = max_x.max(*x);
        max_y = max_y.max(*y);
    }
    make_shape_rect(min_x, min_y, max_x - min_x, max_y - min_y)
}

/// Bounds before `make-shape-rect` clamps a zero axis to `0.01`.
fn raw_points_bounds(points: &Value) -> Option<(f64, f64, f64, f64)> {
    let items = points.items()?;
    let coords = items
        .iter()
        .map(|point| point_xy(point))
        .collect::<Option<Vec<(f64, f64)>>>()?;
    let (first, rest) = coords.split_first()?;
    let mut min_x = first.0;
    let mut min_y = first.1;
    let mut max_x = first.0;
    let mut max_y = first.1;
    for (x, y) in rest {
        min_x = min_x.min(*x);
        min_y = min_y.min(*y);
        max_x = max_x.max(*x);
        max_y = max_y.max(*y);
    }
    Some((min_x, min_y, max_x, max_y))
}

fn geometry_selrect(shape: &Value) -> Option<Value> {
    Some(make_shape_rect(
        shape.get_kw("x").and_then(number_as_f64)?,
        shape.get_kw("y").and_then(number_as_f64)?,
        shape.get_kw("width").and_then(number_as_f64)?,
        shape.get_kw("height").and_then(number_as_f64)?,
    ))
}

fn rect_from_value(value: &Value) -> Value {
    let Some(map) = value.as_map() else {
        return make_shape_rect(0.0, 0.0, 0.01, 0.01);
    };
    make_shape_rect(
        map.get_kw("x").and_then(number_as_f64).unwrap_or(0.0),
        map.get_kw("y").and_then(number_as_f64).unwrap_or(0.0),
        map.get_kw("width").and_then(number_as_f64).unwrap_or(0.01),
        map.get_kw("height").and_then(number_as_f64).unwrap_or(0.01),
    )
}

fn setup_shape_with_selrect(shape: &Value) -> Value {
    let kind = shape
        .get_kw("type")
        .and_then(Value::as_keyword)
        .unwrap_or("frame")
        .to_owned();
    let mut out = drop_nil_entries(shape);
    apply_root_defaults(&mut out, &kind);
    set_default(&mut out, "parent-id", Value::Uuid(Uuid::nil()));
    set_default(&mut out, "frame-id", Value::Uuid(Uuid::nil()));
    if out.get_kw("transform").is_none_or(Value::is_nil) {
        set_key(&mut out, "transform", identity_matrix());
    }
    if out.get_kw("transform-inverse").is_none_or(Value::is_nil) {
        set_key(&mut out, "transform-inverse", identity_matrix());
    }
    let selrect = out
        .get_kw("selrect")
        .map_or_else(|| root_selrect(&out), rect_from_value);
    let points = root_points(&selrect, out.get_kw("transform"), &kind);
    set_key(&mut out, "selrect", selrect.clone());
    set_key(&mut out, "points", Value::Array(points));
    apply_root_proportions(&mut out, &kind, &selrect);
    out
}

/// legacy-6: line-like paths can have zero-width or zero-height points.
fn fix_line_paths(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("path") {
        return shape.clone();
    }
    let line_like = shape
        .get_kw("points")
        .and_then(raw_points_bounds)
        .is_none_or(|(min_x, min_y, max_x, max_y)| {
            (max_x - min_x).abs() < 1e-4 || (max_y - min_y).abs() < 1e-4
        });
    if !line_like {
        return shape.clone();
    }

    let selrect = shape.get_kw("content").map_or_else(
        || make_shape_rect(0.0, 0.0, 0.01, 0.01),
        path_content_selrect,
    );
    let points = root_points(&selrect, None, "path");
    let mut out = shape.clone();
    set_key(&mut out, "selrect", selrect);
    set_key(&mut out, "points", Value::Array(points));
    set_key(&mut out, "transform", identity_matrix());
    set_key(&mut out, "transform-inverse", identity_matrix());
    out
}

/// legacy-8: remove empty groups from pages and components until the
/// removal of a child group no longer leaves its parent empty.
fn clean_group_containers(data: &mut Value) {
    for key in ["pages-index", "components"] {
        let Some(containers) = data.get_kw(key).cloned() else {
            continue;
        };
        if !containers.is_map() {
            continue;
        }
        let updated = map_values_infallible(&containers, clean_legacy_8_container);
        set_key(data, key, updated);
    }
}

fn clean_legacy_8_container(container: &Value) -> Value {
    let Some(objects) = container.get_kw("objects").cloned() else {
        return container.clone();
    };
    let mut objects = objects;
    for _ in 0..1000 {
        let (deleted, updated) = remove_groups_matching(&objects, |shape| {
            shape.get_kw("type").and_then(Value::as_keyword) == Some("group")
                && (is_empty_sequence(shape.get_kw("shapes"))
                    || shape.get_kw("selrect").is_none_or(Value::is_nil))
        });
        if deleted.is_empty() {
            break;
        }
        objects = updated;
    }
    let mut out = container.clone();
    set_key(&mut out, "objects", objects);
    drop_nil_entries(&out)
}

/// legacy-9: remove groups whose children all point at missing objects.
fn clean_orphan_groups(page: &Value) -> Value {
    let Some(objects) = page.get_kw("objects").cloned() else {
        return page.clone();
    };
    let mut objects = objects;
    loop {
        let (deleted, updated) = remove_groups_matching(&objects, |shape| {
            shape.get_kw("type").and_then(Value::as_keyword) == Some("group")
                && group_has_no_existing_children(shape, &objects)
        });
        if deleted.is_empty() {
            break;
        }
        objects = updated;
    }
    let mut out = page.clone();
    set_key(&mut out, "objects", objects);
    out
}

fn group_has_no_existing_children(shape: &Value, objects: &Value) -> bool {
    match shape.get_kw("shapes") {
        None | Some(Value::Nil) => true,
        Some(value) => value.items().is_some_and(|items| {
            items.iter().all(|child| {
                child
                    .as_uuid()
                    .is_none_or(|id| objects.get(&Value::Uuid(id)).is_none())
            })
        }),
    }
}

/// Delete matching objects, then remove their ids from the remaining
/// objects' `:shapes` lists. Mirrors `process-changes :del-obj`.
fn remove_groups_matching(
    objects: &Value,
    mut is_empty: impl FnMut(&Value) -> bool,
) -> (std::collections::BTreeSet<Uuid>, Value) {
    let Some(map) = objects.as_map() else {
        return (std::collections::BTreeSet::new(), objects.clone());
    };
    let mut deleted = std::collections::BTreeSet::new();
    let mut remaining = Map::new();
    for (key, shape) in map.iter() {
        if is_empty(shape) {
            if let Some(id) = key.as_uuid() {
                deleted.insert(id);
            }
            continue;
        }
        remaining.insert(key.clone(), shape.clone());
    }
    if deleted.is_empty() {
        return (deleted, objects.clone());
    }
    let mut cleaned = Map::new();
    for (key, shape) in remaining.iter() {
        let mut shape = shape.clone();
        if let Some(shapes) = shape.get_kw("shapes") {
            let filtered = if shapes.is_nil() {
                Value::Array(Vec::new())
            } else {
                filter_sequence(shapes, |child| {
                    child.as_uuid().is_none_or(|id| !deleted.contains(&id))
                })
                .unwrap_or_else(|| shapes.clone())
            };
            set_key(&mut shape, "shapes", filtered);
        }
        cleaned.insert(key.clone(), shape);
    }
    (deleted, rebuild_like(objects, cleaned))
}

/// 0012: text position data came through JSON, so its typed leaves can still
/// be strings.
fn fix_position_data(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("text") {
        return shape.clone();
    }
    let Some(position) = shape.get_kw("position-data").cloned() else {
        return shape.clone();
    };
    let mut out = shape.clone();
    set_key(&mut out, "position-data", decode_position_data(&position));
    out
}

fn decode_position_data(value: &Value) -> Value {
    map_sequence(value, decode_position_entry).unwrap_or_else(|| value.clone())
}

fn decode_position_entry(entry: &Value) -> Value {
    let mut out = entry.clone();
    for key in ["x", "y", "width", "height"] {
        update_key(&mut out, key, decode_json_number);
    }
    update_key(&mut out, "fills", decode_json_fills);
    update_key(&mut out, "rtl", decode_json_boolean);
    out
}

fn decode_json_fills(value: &Value) -> Value {
    map_sequence(value, decode_json_fill).unwrap_or_else(|| value.clone())
}

fn decode_json_fill(fill: &Value) -> Value {
    let mut out = fill.clone();
    update_key(&mut out, "fill-opacity", decode_json_number);
    for key in ["fill-color-ref-id", "fill-color-ref-file"] {
        update_key(&mut out, key, decode_json_uuid);
    }
    update_key(&mut out, "fill-color-gradient", decode_json_gradient);
    update_key(&mut out, "fill-image", decode_json_image);
    out
}

fn decode_json_gradient(gradient: &Value) -> Value {
    let mut out = gradient.clone();
    update_key(&mut out, "type", decode_json_keyword);
    for key in ["start-x", "start-y", "end-x", "end-y", "width"] {
        update_key(&mut out, key, decode_json_number);
    }
    update_key(&mut out, "stops", |stops| {
        map_sequence(stops, decode_json_gradient_stop).unwrap_or_else(|| stops.clone())
    });
    out
}

fn decode_json_gradient_stop(stop: &Value) -> Value {
    let mut out = stop.clone();
    for key in ["opacity", "offset"] {
        update_key(&mut out, key, decode_json_number);
    }
    out
}

fn decode_json_image(image: &Value) -> Value {
    let mut out = image.clone();
    for key in ["width", "height"] {
        update_key(&mut out, key, decode_json_integer);
    }
    update_key(&mut out, "id", decode_json_uuid);
    update_key(&mut out, "keep-aspect-ratio", decode_json_boolean);
    update_key(&mut out, "transform", |transform| {
        let mut out = transform.clone();
        for key in ["x", "y", "width", "height"] {
            update_key(&mut out, key, decode_json_number);
        }
        out
    });
    out
}

fn decode_json_number(value: &Value) -> Value {
    match value {
        Value::Str(text) => text
            .parse::<f64>()
            .map_or_else(|_| value.clone(), Value::Double),
        _ => value.clone(),
    }
}

fn decode_json_integer(value: &Value) -> Value {
    match value {
        Value::Str(text) => text
            .parse::<i64>()
            .map_or_else(|_| value.clone(), Value::Integer),
        _ => value.clone(),
    }
}

fn decode_json_boolean(value: &Value) -> Value {
    match value {
        Value::Str(text) => match text.to_ascii_lowercase().as_str() {
            "true" | "t" | "1" => Value::Bool(true),
            "false" | "f" | "0" => Value::Bool(false),
            _ => value.clone(),
        },
        _ => value.clone(),
    }
}

fn decode_json_keyword(value: &Value) -> Value {
    match value {
        Value::Str(text) => Value::kw(camel_to_kebab(text)),
        _ => value.clone(),
    }
}

fn decode_json_uuid(value: &Value) -> Value {
    match value {
        Value::Str(text) => Uuid::parse_str(text).map_or_else(|_| value.clone(), Value::Uuid),
        _ => value.clone(),
    }
}

fn camel_to_kebab(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, character) in text.char_indices() {
        if character.is_ascii_uppercase() {
            if index > 0 {
                out.push('-');
            }
            out.push(character.to_ascii_lowercase());
        } else {
            out.push(character);
        }
    }
    out
}

/// legacy-38: gradient types were strings before they became keywords.
fn fix_gradient_types(shape: &Value) -> Value {
    let mut out = repair_fills(shape);
    let is_text = out.get_kw("type").and_then(Value::as_keyword) == Some("text");
    if !is_text {
        return out;
    }
    if let Some(content) = out.get_kw("content").cloned() {
        let mut fix = |node: &Value| repair_fills(node);
        let updated = postwalk(&content, &mut fix);
        set_key(&mut out, "content", updated);
    }
    if let Some(position) = out.get_kw("position-data").cloned() {
        if let Some(updated) = map_sequence(&position, repair_fills) {
            set_key(&mut out, "position-data", updated);
        }
    }
    out
}

fn repair_fills(value: &Value) -> Value {
    let Some(fills) = value.get_kw("fills") else {
        return value.clone();
    };
    let Some(updated) = map_sequence(fills, fix_gradient) else {
        return value.clone();
    };
    let mut out = value.clone();
    set_key(&mut out, "fills", updated);
    out
}

fn fix_gradient(fill: &Value) -> Value {
    let Some(gradient) = fill.get_kw("fill-color-gradient") else {
        return fill.clone();
    };
    let Some(Value::Str(kind)) = gradient.get_kw("type") else {
        return fill.clone();
    };
    let kind = kind.clone();
    let mut gradient = gradient.clone();
    set_key(&mut gradient, "type", Value::kw(kind));
    let mut out = fill.clone();
    set_key(&mut out, "fill-color-gradient", gradient);
    out
}

/// 0021: shape svg attributes keep camelCase prop names now.
fn fix_svg_attrs(shape: &Value) -> Value {
    let mut out = shape.clone();
    if let Some(attrs) = shape.get_kw("svg-attrs").and_then(Value::as_map) {
        set_key(&mut out, "svg-attrs", Value::Map(svg_attrs_to_props(attrs)));
    }
    if let Some(viewbox) = shape.get_kw("svg-viewbox").cloned() {
        set_key(&mut out, "svg-viewbox", viewbox_to_rect(&viewbox));
    }
    out
}

fn svg_attrs_to_props(attrs: &Map) -> Map {
    let mut out = Map::new();
    for (key, value) in attrs.iter() {
        let Some(name) = prop_key(key) else {
            continue;
        };
        if value.is_nil() {
            continue;
        }
        if name == "style" {
            let style = match value {
                Value::Str(text) => Value::Map(parse_style(text)),
                other => other.clone(),
            };
            let Some(style) = style.as_map() else {
                continue;
            };
            let props = svg_attrs_to_props(style);
            if !props.is_empty() {
                out.insert(Value::kw(name), Value::Map(props));
            }
            continue;
        }
        let value = match value {
            Value::Str(text) => Value::Str(text.trim().to_owned()),
            other => other.clone(),
        };
        out.insert(Value::kw(name), value);
    }
    out
}

/// `csvg/prop-key`: map an SVG attribute name to its React prop name.
fn prop_key(key: &Value) -> Option<String> {
    let name = match key {
        Value::Keyword(name) | Value::Symbol(name) => name.clone(),
        Value::Str(text) => text.clone(),
        _ => return None,
    };
    if name.is_empty() {
        return None;
    }
    Some(match name.as_str() {
        "class" => "className".to_owned(),
        "for" => "htmlFor".to_owned(),
        other => {
            let camel = camelize(other);
            if other.chars().next().is_some_and(char::is_uppercase) {
                let mut chars = camel.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().chain(chars).collect(),
                    None => camel,
                }
            } else {
                camel
            }
        }
    })
}

/// `camel-snake-kebab` camel: `stroke-width` -> `strokeWidth`.
fn camelize(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for character in name.chars() {
        if character == '-' || character == '_' {
            upper = true;
            continue;
        }
        if upper {
            out.extend(character.to_uppercase());
            upper = false;
        } else {
            out.push(character);
        }
    }
    out
}

/// `csvg/parse-style`: `fill: red; stroke: blue` into a prop map.
fn parse_style(text: &str) -> Map {
    let mut out = Map::new();
    for item in text.split(';') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let (key, value) = match item.split_once(':') {
            Some((key, value)) => (key.trim(), Some(Value::str(value))),
            None => (item, None),
        };
        let Some(name) = prop_key(&Value::kw(key)) else {
            continue;
        };
        let key = Value::kw(name);
        if out.get(&key).is_some() {
            continue;
        }
        out.insert(key, value.unwrap_or(Value::Nil));
    }
    out
}

/// `geom.rect/make-rect` on a legacy `svg-viewbox` map.
fn viewbox_to_rect(viewbox: &Value) -> Value {
    let map = viewbox.as_map();
    let x = viewbox_number(map, "x", 0.0);
    let y = viewbox_number(map, "y", 0.0);
    let width = viewbox_number(map, "width", 0.01);
    let height = viewbox_number(map, "height", 0.01);
    match (x, y, width, height) {
        (Some(x), Some(y), Some(width), Some(height)) => {
            make_rect(x, y, width.max(0.01), height.max(0.01))
        }
        _ => make_rect(0.0, 0.0, 0.01, 0.01),
    }
}

fn viewbox_number(map: Option<&Map>, key: &str, default: f64) -> Option<f64> {
    match map.and_then(|map| map.get_kw(key)) {
        None | Some(Value::Nil) => Some(default),
        Some(value) => number_value(value),
    }
}

#[allow(clippy::cast_precision_loss)]
fn number_value(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(current) => Some(*current as f64),
        Value::Double(current) => Some(*current),
        _ => None,
    }
}

fn make_rect(x: f64, y: f64, width: f64, height: f64) -> Value {
    Value::map([
        (Value::kw("x"), Value::Double(x)),
        (Value::kw("y"), Value::Double(y)),
        (Value::kw("width"), Value::Double(width)),
        (Value::kw("height"), Value::Double(height)),
        (Value::kw("x1"), Value::Double(x)),
        (Value::kw("y1"), Value::Double(y)),
        (Value::kw("x2"), Value::Double(x + width)),
        (Value::kw("y2"), Value::Double(y + height)),
    ])
}

/// legacy-26: every shape carries its transform and inverse.
fn fix_nil_transforms(shape: &Value) -> Value {
    let mut out = shape.clone();
    for key in ["transform", "transform-inverse"] {
        if out.get_kw(key).is_none_or(Value::is_nil) {
            set_key(&mut out, key, identity_matrix());
        }
    }
    out
}

fn identity_matrix() -> Value {
    Value::map([
        (Value::kw("a"), Value::Double(1.0)),
        (Value::kw("b"), Value::Double(0.0)),
        (Value::kw("c"), Value::Double(0.0)),
        (Value::kw("d"), Value::Double(1.0)),
        (Value::kw("e"), Value::Double(0.0)),
        (Value::kw("f"), Value::Double(0.0)),
    ])
}

const TEXT_TOUCHED_GROUPS: [&str; 3] = [
    "text-content-text",
    "text-content-attribute",
    "text-content-structure",
];

/// 0011: text-level touched flags imply the content group.
fn fix_text_touched_flags(shape: &Value) -> Value {
    let Some(touched) = shape.get_kw("touched") else {
        return shape.clone();
    };
    let mut has_content_group = false;
    let mut has_text_group = false;
    if let Some(items) = touched.items() {
        for item in items {
            let Some(group) = item.as_keyword() else {
                continue;
            };
            if group.starts_with("swap-slot-") {
                continue;
            }
            has_content_group |= group == "content-group";
            has_text_group |= TEXT_TOUCHED_GROUPS.contains(&group);
        }
    }
    if !has_text_group || has_content_group {
        return shape.clone();
    }
    let mut out = shape.clone();
    set_key(
        &mut out,
        "touched",
        add_touched_group(touched, "content-group"),
    );
    out
}

fn add_touched_group(touched: &Value, group: &str) -> Value {
    match touched {
        Value::Set(set) => {
            let mut out = set.clone();
            out.insert(Value::kw(group));
            Value::Set(out)
        }
        Value::OrderedSet(set) => {
            let mut out = set.clone();
            out.insert(Value::kw(group));
            Value::OrderedSet(out)
        }
        Value::List(items) => {
            let mut out = items.clone();
            out.push(Value::kw(group));
            Value::List(out)
        }
        Value::Array(items) => {
            let mut out = items.clone();
            out.push(Value::kw(group));
            Value::Array(out)
        }
        Value::Nil => {
            let mut out = Set::new();
            out.insert(Value::kw(group));
            Value::Set(out)
        }
        other => other.clone(),
    }
}

const TEXT_NODE_ATTRS: [&str; 17] = [
    "typography-ref-id",
    "typography-ref-file",
    "font-id",
    "font-family",
    "font-variant-id",
    "font-size",
    "font-weight",
    "font-style",
    "line-height",
    "letter-spacing",
    "text-decoration",
    "text-transform",
    "fill-color",
    "fill-opacity",
    "fill-color-ref-id",
    "fill-color-ref-file",
    "fill-color-gradient",
];

/// 0009: copied text shapes may have diverged before partial text touched
/// groups existed. Add the groups that explain the current difference.
fn add_partial_text_touched_flags(data: &mut Value, libraries: &Libraries) -> Result<(), Cause> {
    let snapshot = data.clone();
    let file_id = data.get_kw("id").and_then(Value::as_uuid);
    update_pages(data, |page| {
        update_objects(page, |shape| {
            if shape.get_kw("type").and_then(Value::as_keyword) != Some("text")
                || shape.get_kw("shape-ref").is_none_or(Value::is_nil)
            {
                return Ok(shape.clone());
            }
            let Some((ref_shape, _)) =
                find_ref_shape_in(&snapshot, file_id, page, shape, true, false, libraries)
            else {
                return Ok(shape.clone());
            };
            let content = shape.get_kw("content").cloned().unwrap_or(Value::Nil);
            let ref_content = ref_shape.get_kw("content").cloned().unwrap_or(Value::Nil);
            let groups = text_diff_type(&content, &ref_content);
            if groups.is_empty() {
                return Ok(shape.clone());
            }
            let touched = shape.get_kw("touched").cloned().unwrap_or(Value::Nil);
            let touched = groups
                .iter()
                .fold(touched, |touched, group| add_touched_group(&touched, group));
            let mut out = shape.clone();
            set_key(&mut out, "touched", touched);
            Ok(out)
        })
    })
}

fn text_diff_type(a: &Value, b: &Value) -> std::collections::BTreeSet<&'static str> {
    let mut out = std::collections::BTreeSet::new();
    compare_text_content(a, b, &mut out);
    out
}

fn compare_text_content(a: &Value, b: &Value, out: &mut std::collections::BTreeSet<&'static str>) {
    if a == b {
        return;
    }
    let (Some(a), Some(b)) = (a.as_map(), b.as_map()) else {
        out.insert("text-content-structure");
        return;
    };
    let mut keys = std::collections::BTreeSet::new();
    for key in a.keys().chain(b.keys()) {
        if let Some(name) = key.as_keyword() {
            if name != "key" {
                keys.insert(name.to_owned());
            }
        }
    }
    for key in keys {
        let before = a.get_kw(&key);
        let after = b.get_kw(&key);
        match key.as_str() {
            "children" => {
                let left = before.and_then(Value::items).unwrap_or_default();
                let right = after.and_then(Value::items).unwrap_or_default();
                if left.len() == right.len() {
                    for (left, right) in left.iter().zip(right.iter()) {
                        compare_text_content(left, right, out);
                    }
                } else {
                    out.insert("text-content-structure");
                }
            }
            "text" => {
                if before != after {
                    out.insert("text-content-text");
                }
            }
            _ => {
                if compare_text_attr(&key, before, after) {
                    out.insert("text-content-attribute");
                }
            }
        }
    }
}

enum NormalizedTextAttr {
    Scalar(String),
    Other(Value),
}

fn compare_text_attr(key: &str, a: Option<&Value>, b: Option<&Value>) -> bool {
    if !TEXT_NODE_ATTRS.contains(&key) {
        return false;
    }
    let default = default_text_attr(key);
    match (
        normalize_text_attr(a, default),
        normalize_text_attr(b, default),
    ) {
        (None, None) => false,
        (Some(NormalizedTextAttr::Scalar(a)), Some(NormalizedTextAttr::Scalar(b))) => {
            if a == b {
                return false;
            }
            match (a.parse::<f64>(), b.parse::<f64>()) {
                (Ok(a), Ok(b)) => (a - b).abs() > 0.001,
                _ => true,
            }
        }
        (Some(NormalizedTextAttr::Other(a)), Some(NormalizedTextAttr::Other(b))) => a != b,
        _ => true,
    }
}

fn normalize_text_attr(value: Option<&Value>, default: Option<&str>) -> Option<NormalizedTextAttr> {
    let value = value?;
    match value {
        Value::Nil => None,
        Value::Str(text) => normalize_text_scalar(text.clone(), default),
        Value::Integer(number) => normalize_text_scalar(number.to_string(), default),
        Value::Double(number) => normalize_text_scalar(number.to_string(), default),
        Value::BigInteger(number) | Value::BigDecimal(number) => {
            normalize_text_scalar(number.clone(), default)
        }
        Value::List(items) | Value::Array(items) if items.is_empty() => None,
        Value::Set(items) | Value::OrderedSet(items) if items.is_empty() => None,
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) if map.is_empty() => None,
        other => Some(NormalizedTextAttr::Other(other.clone())),
    }
}

fn normalize_text_scalar(text: String, default: Option<&str>) -> Option<NormalizedTextAttr> {
    if text.is_empty() || Some(text.as_str()) == default {
        None
    } else {
        Some(NormalizedTextAttr::Scalar(text))
    }
}

fn default_text_attr(key: &str) -> Option<&'static str> {
    match key {
        "font-id" | "font-family" => Some("sourcesanspro"),
        "font-variant-id" => Some("regular"),
        "font-size" => Some("14"),
        "font-weight" => Some("400"),
        "font-style" => Some("normal"),
        "line-height" => Some("1.2"),
        "letter-spacing" => Some("0"),
        "text-transform" | "text-decoration" => Some("none"),
        "text-align" => Some("left"),
        "text-direction" => Some("ltr"),
        _ => None,
    }
}

/// 0026: `svg-raw` child ids were persisted as plain strings.
fn fix_svg_raw_shape_uuids(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("svg-raw") {
        return shape.clone();
    }
    let Some(shapes) = shape.get_kw("shapes") else {
        return shape.clone();
    };
    let Some(updated) = map_sequence(shapes, |item| match item {
        Value::Str(text) => Uuid::parse_str(text).map_or(Value::Nil, Value::Uuid),
        other => other.clone(),
    }) else {
        return shape.clone();
    };
    let mut out = shape.clone();
    set_key(&mut out, "shapes", updated);
    out
}

fn default_text_span() -> Value {
    Value::map([
        (Value::kw("text"), Value::str("")),
        (
            Value::kw("fills"),
            Value::List(vec![Value::map([
                (Value::kw("fill-color"), Value::str("#000000")),
                (Value::kw("fill-opacity"), Value::Integer(1)),
            ])]),
        ),
    ])
}

fn default_text_paragraph() -> Value {
    Value::map([
        (Value::kw("type"), Value::str("paragraph")),
        (
            Value::kw("children"),
            Value::List(vec![default_text_span()]),
        ),
    ])
}

fn default_text_paragraph_set() -> Value {
    Value::map([
        (Value::kw("type"), Value::str("paragraph-set")),
        (
            Value::kw("children"),
            Value::List(vec![default_text_paragraph()]),
        ),
    ])
}

/// 0025: repair text trees with empty or missing children levels.
fn repair_text_content(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("text") {
        return shape.clone();
    }
    let content = shape.get_kw("content").cloned().unwrap_or(Value::Nil);
    let mut out = shape.clone();
    set_key(&mut out, "content", repair_text_root(&content));
    out
}

fn repair_text_root(content: &Value) -> Value {
    let is_root = content.get_kw("type").and_then(Value::as_str) == Some("root");
    let Some(map) = content.as_map().filter(|_| is_root) else {
        let mut out = Map::new();
        out.insert(Value::kw("vertical-align"), Value::str("top"));
        out.insert(Value::kw("type"), Value::str("root"));
        out.insert(
            Value::kw("children"),
            Value::List(vec![default_text_paragraph_set()]),
        );
        if let Some(map) = content.as_map() {
            if let Some(align) = map.get_kw("vertical-align") {
                out.insert(Value::kw("vertical-align"), align.clone());
            }
        }
        return Value::Map(out);
    };
    let children = match map.get_kw("children") {
        Some(children) if sequence_len(children) > 0 => children.clone(),
        _ => Value::List(vec![default_text_paragraph_set()]),
    };
    let mut out = Map::new();
    out.insert(Value::kw("vertical-align"), Value::str("top"));
    out.insert(Value::kw("type"), Value::str("root"));
    if let Some(align) = map.get_kw("vertical-align") {
        out.insert(Value::kw("vertical-align"), align.clone());
    }
    let repaired = map_sequence(&children, repair_text_paragraph_set)
        .unwrap_or_else(|| Value::List(vec![default_text_paragraph_set()]));
    out.insert(Value::kw("children"), repaired);
    Value::Map(out)
}

fn repair_text_paragraph_set(node: &Value) -> Value {
    if node.get_kw("type").and_then(Value::as_str) != Some("paragraph-set") {
        return default_text_paragraph_set();
    }
    let Some(children) = node.get_kw("children") else {
        return with_children(node, vec![default_text_paragraph()]);
    };
    if sequence_len(children) == 0 {
        return with_children(node, vec![default_text_paragraph()]);
    }
    let Some(updated) = map_sequence(children, repair_text_paragraph) else {
        return with_children(node, vec![default_text_paragraph()]);
    };
    with_key(node, "children", updated)
}

fn repair_text_paragraph(node: &Value) -> Value {
    if node.get_kw("type").and_then(Value::as_str) != Some("paragraph") {
        return default_text_paragraph();
    }
    let Some(children) = node.get_kw("children") else {
        return with_children(node, vec![default_text_span()]);
    };
    if sequence_len(children) == 0 {
        return with_children(node, vec![default_text_span()]);
    }
    let Some(updated) = map_sequence(children, repair_text_span) else {
        return with_children(node, vec![default_text_span()]);
    };
    with_key(node, "children", updated)
}

fn repair_text_span(node: &Value) -> Value {
    match (node.as_map(), node.get_kw("text").and_then(Value::as_str)) {
        (Some(_), Some(_)) => node.clone(),
        _ => default_text_span(),
    }
}

fn with_children(node: &Value, children: Vec<Value>) -> Value {
    with_key(node, "children", Value::List(children))
}

fn with_key(node: &Value, key: &str, value: Value) -> Value {
    let mut out = node.clone();
    set_key(&mut out, key, value);
    out
}

fn sequence_len(value: &Value) -> usize {
    match value {
        Value::List(items) | Value::Array(items) => items.len(),
        _ => 0,
    }
}

/// 0023: theme `:sets` may name token sets that no longer exist.
fn repair_token_themes(tokens_lib: &Value) -> Value {
    let Some(sets) = tokens_lib.get_kw("sets") else {
        return tokens_lib.clone();
    };
    let mut names = std::collections::BTreeSet::new();
    collect_token_set_names(sets, &mut names);
    let Some(themes) = tokens_lib.get_kw("themes") else {
        return tokens_lib.clone();
    };
    let updated = map_token_themes(themes, &names);
    let mut out = tokens_lib.clone();
    set_key(&mut out, "themes", updated);
    out
}

fn collect_token_set_names(value: &Value, names: &mut std::collections::BTreeSet<String>) {
    match value {
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            if map.get_kw("tokens").is_some() {
                if let Some(name) = map.get_kw("name").and_then(Value::as_str) {
                    names.insert(name.to_owned());
                }
            }
            for (_, item) in map.iter() {
                collect_token_set_names(item, names);
            }
        }
        Value::List(items) | Value::Array(items) => {
            for item in items {
                collect_token_set_names(item, names);
            }
        }
        _ => {}
    }
}

fn map_token_themes(value: &Value, names: &std::collections::BTreeSet<String>) -> Value {
    let (Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map)) = value else {
        return value.clone();
    };
    let mut out = Map::new();
    for (key, item) in map.iter() {
        let item = if key.as_keyword() == Some("sets") {
            repair_theme_sets(item, names)
        } else {
            map_token_themes(item, names)
        };
        out.insert(key.clone(), item);
    }
    rebuild_like(value, out)
}

fn repair_theme_sets(sets: &Value, names: &std::collections::BTreeSet<String>) -> Value {
    let keep = |item: &Value| item.as_str().is_some_and(|name| names.contains(name));
    match sets {
        Value::Set(set) => {
            let mut out = Set::new();
            for item in set.iter() {
                if keep(item) {
                    out.insert(item.clone());
                }
            }
            Value::Set(out)
        }
        Value::OrderedSet(set) => {
            let mut out = Set::new();
            for item in set.iter() {
                if keep(item) {
                    out.insert(item.clone());
                }
            }
            Value::OrderedSet(out)
        }
        Value::List(_) | Value::Array(_) => {
            filter_sequence(sets, keep).unwrap_or_else(|| sets.clone())
        }
        other => other.clone(),
    }
}

/// legacy-59: touched groups were written as strings.
fn keywordize_touched(shape: &Value) -> Value {
    let Some(touched) = shape.get_kw("touched") else {
        return shape.clone();
    };
    let updated = match touched {
        Value::Set(set) => {
            let mut out = Set::new();
            for item in set.iter() {
                out.insert(keywordize_touched_item(item));
            }
            Value::Set(out)
        }
        Value::OrderedSet(set) => {
            let mut out = Set::new();
            for item in set.iter() {
                out.insert(keywordize_touched_item(item));
            }
            Value::OrderedSet(out)
        }
        Value::List(items) => Value::List(items.iter().map(keywordize_touched_item).collect()),
        Value::Array(items) => Value::Array(items.iter().map(keywordize_touched_item).collect()),
        other => other.clone(),
    };
    let mut out = shape.clone();
    set_key(&mut out, "touched", updated);
    out
}

fn keywordize_touched_item(item: &Value) -> Value {
    match item {
        Value::Str(text) => Value::kw(text),
        other => other.clone(),
    }
}

/// legacy-65: plugin data kept nil values.
fn strip_plugin_data_nils_everywhere(data: &mut Value) {
    *data = strip_plugin_data_nils(data);
    for key in ["pages-index", "colors", "typographies", "components"] {
        let Some(containers) = data.get_kw(key).cloned() else {
            continue;
        };
        if !containers.is_map() {
            continue;
        }
        let updated = map_values_infallible(&containers, strip_plugin_data_nils);
        set_key(data, key, updated);
    }
    let Some(pages) = data.get_kw("pages-index").cloned() else {
        return;
    };
    if !pages.is_map() {
        return;
    }
    let updated = map_values_infallible(&pages, |page| {
        let page = strip_plugin_data_nils(page);
        let Some(objects) = page.get_kw("objects").cloned() else {
            return page;
        };
        let mut out = page.clone();
        set_key(
            &mut out,
            "objects",
            map_values_infallible(&objects, strip_plugin_data_nils),
        );
        out
    });
    set_key(data, "pages-index", updated);
}

fn strip_plugin_data_nils(value: &Value) -> Value {
    let Some(plugin) = value.get_kw("plugin-data").cloned() else {
        return value.clone();
    };
    let mut out = value.clone();
    set_key(&mut out, "plugin-data", drop_nil_entries(&plugin));
    out
}

/// legacy-66: `rx` predates the per-corner radii.
fn copy_radius_from_rx(shape: &Value) -> Value {
    let mut out = shape.clone();
    let has_radius = truthy(shape.get_kw("rx"));
    let has_r1 = truthy(shape.get_kw("r1"));
    if !has_radius || has_r1 {
        return out;
    }
    let rx = out.get_kw("rx").cloned().unwrap_or(Value::Nil);
    for key in ["r1", "r2", "r3", "r4"] {
        set_key(&mut out, key, rx.clone());
    }
    out
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Nil | Value::Bool(false)) => false,
        Some(_) => true,
    }
}

/// legacy-67: the shadow list was stored bottom-up.
fn reverse_shadows(shape: &Value) -> Value {
    let Some(shadow) = shape.get_kw("shadow") else {
        return shape.clone();
    };
    let updated = match shadow {
        Value::List(items) => Value::List(items.iter().rev().cloned().collect()),
        Value::Array(items) => Value::Array(items.iter().rev().cloned().collect()),
        other => other.clone(),
    };
    let mut out = shape.clone();
    set_key(&mut out, "shadow", updated);
    out
}

/// 0006: old text nodes kept fill keys outside `:fills`.
fn migrate_old_text_fills(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("text") {
        return shape.clone();
    }
    let Some(content) = shape.get_kw("content").cloned() else {
        return shape.clone();
    };
    let mut fix = |node: &Value| fix_old_text_node_fills(node);
    let updated = transform_text_nodes(&content, &mut fix);
    let mut out = shape.clone();
    set_key(&mut out, "content", updated);
    out
}

fn transform_text_nodes(value: &Value, f: &mut impl FnMut(&Value) -> Value) -> Value {
    match value {
        Value::List(items) => Value::List(
            items
                .iter()
                .map(|item| transform_text_nodes(item, f))
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| transform_text_nodes(item, f))
                .collect(),
        ),
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            let mut out = Map::new();
            for (key, item) in map.iter() {
                out.insert(key.clone(), transform_text_nodes(item, f));
            }
            let rebuilt = rebuild_like(value, out);
            let is_paragraph_set =
                rebuilt.get_kw("type").and_then(Value::as_str) == Some("paragraph-set");
            if is_paragraph_set {
                rebuilt
            } else {
                f(&rebuilt)
            }
        }
        other => other.clone(),
    }
}

const FILL_ATTRS: [&str; 6] = [
    "fill-color-ref-file",
    "fill-color-ref-id",
    "fill-opacity",
    "fill-color",
    "fill-color-gradient",
    "fill-image",
];

fn fix_old_text_node_fills(node: &Value) -> Value {
    let mut out = node.clone();
    let fills = node.get_kw("fills");
    let empty_fills = fills.is_none_or(|fills| sequence_len(fills) == 0);
    let flat_fill = ["fill-color", "fill-opacity", "fill-color-gradient"]
        .iter()
        .any(|key| node.get_kw(key).is_some());
    if empty_fills && flat_fill {
        let mut fill = Map::new();
        for key in FILL_ATTRS {
            if let Some(value) = node.get_kw(key) {
                fill.insert(Value::kw(key), sanitize_fill_reference(key, value));
            }
        }
        let fill = drop_nil_entries(&Value::Map(fill));
        set_key(&mut out, "fills", Value::List(vec![fill]));
    } else if let Some(fills) = fills {
        set_key(&mut out, "fills", fills.clone());
    }
    for key in FILL_ATTRS {
        remove_key(&mut out, key);
    }
    out
}

fn sanitize_fill_reference(key: &str, value: &Value) -> Value {
    match (key, value) {
        ("fill-color-ref-file" | "fill-color-ref-id", Value::Str(text)) => {
            Uuid::parse_str(text).map_or(Value::Nil, Value::Uuid)
        }
        _ => value.clone(),
    }
}

const STROKE_ATTRS: [&str; 18] = [
    "stroke-color-ref-file",
    "stroke-color-ref-id",
    "stroke-opacity",
    "stroke-style",
    "stroke-width",
    "stroke-width-top",
    "stroke-width-right",
    "stroke-width-bottom",
    "stroke-width-left",
    "stroke-dash",
    "stroke-gap",
    "stroke-alignment",
    "stroke-cap-start",
    "stroke-cap-end",
    "stroke-color",
    "stroke-color-gradient",
    "stroke-image",
    "hidden",
];

const STROKE_CAPS: [&str; 7] = [
    "round",
    "square",
    "line-arrow",
    "triangle-arrow",
    "square-marker",
    "circle-marker",
    "diamond-marker",
];

const GRADIENT_ATTRS: [&str; 7] = [
    "type", "start-x", "start-y", "end-x", "end-y", "width", "stops",
];

const IMAGE_ATTRS: [&str; 7] = [
    "width",
    "height",
    "mtype",
    "id",
    "name",
    "keep-aspect-ratio",
    "transform",
];

const IMAGE_TYPES: [&str; 5] = [
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/gif",
    "image/svg+xml",
];

fn select_keys(map: &Map, keys: &[&str]) -> Map {
    let mut out = Map::new();
    for key in keys {
        if let Some(value) = map.get_kw(key) {
            out.insert(Value::kw(*key), value.clone());
        }
    }
    out
}

/// 0013: drop stroke and fill data the current schemas reject.
fn clear_invalid_paints(shape: &Value) -> Value {
    let mut out = clear_shape_paints(shape);
    if out.get_kw("type").and_then(Value::as_keyword) != Some("text") {
        return out;
    }
    if let Some(position) = out.get_kw("position-data").cloned() {
        if let Some(updated) = map_sequence(&position, clear_shape_paints) {
            set_key(&mut out, "position-data", updated);
        }
    }
    if let Some(content) = out.get_kw("content").cloned() {
        let mut fix = |node: &Value| clear_shape_paints(node);
        let updated = transform_text_nodes(&content, &mut fix);
        set_key(&mut out, "content", strip_paragraph_set_fills(&updated));
    }
    out
}

fn clear_shape_paints(value: &Value) -> Value {
    let mut out = value.clone();
    if let Some(strokes) = out.get_kw("strokes").cloned() {
        set_key(&mut out, "strokes", fix_strokes(&strokes));
    }
    if let Some(fills) = out.get_kw("fills").cloned() {
        set_key(&mut out, "fills", fix_fills(&fills));
    }
    out
}

fn fix_strokes(strokes: &Value) -> Value {
    let Some(updated) = map_sequence(strokes, clear_stroke) else {
        return strokes.clone();
    };
    filter_sequence(&updated, valid_stroke).unwrap_or(updated)
}

fn clear_stroke(stroke: &Value) -> Value {
    let Some(map) = stroke.as_map() else {
        return stroke.clone();
    };
    let mut out = select_keys(map, &STROKE_ATTRS);
    if let Some(gradient) = map.get_kw("stroke-color-gradient") {
        out.insert(
            Value::kw("stroke-color-gradient"),
            Value::Map(clear_gradient(gradient)),
        );
    }
    if let Some(image) = map.get_kw("stroke-image") {
        out.insert(Value::kw("stroke-image"), Value::Map(clear_image(image)));
    }
    if let Some(style) = map.get_kw("stroke-style").and_then(Value::as_keyword) {
        if matches!(style, "svg" | "none") {
            out.insert(Value::kw("stroke-style"), Value::kw("solid"));
        }
    }
    Value::Map(out)
}

fn fix_fills(fills: &Value) -> Value {
    let flatten = remove_nested_fills(fills);
    let Some(updated) = map_sequence(&flatten, clear_fill) else {
        return fills.clone();
    };
    filter_sequence(&updated, valid_fill).unwrap_or(updated)
}

fn remove_nested_fills(fills: &Value) -> Value {
    let Some(items) = fills.items() else {
        return fills.clone();
    };
    if items.len() != 1 {
        return fills.clone();
    }
    let Some(nested) = items[0].get_kw("fills") else {
        return fills.clone();
    };
    nested.clone()
}

fn clear_fill(fill: &Value) -> Value {
    let Some(map) = fill.as_map() else {
        return fill.clone();
    };
    let mut out = select_keys(map, &FILL_ATTRS);
    if let Some(image) = map.get_kw("fill-image") {
        out.insert(Value::kw("fill-image"), Value::Map(clear_image(image)));
    }
    if let Some(gradient) = map.get_kw("fill-color-gradient") {
        out.insert(
            Value::kw("fill-color-gradient"),
            Value::Map(clear_gradient(gradient)),
        );
    }
    Value::Map(out)
}

fn clear_gradient(gradient: &Value) -> Map {
    gradient
        .as_map()
        .map(|map| select_keys(map, &GRADIENT_ATTRS))
        .unwrap_or_default()
}

fn clear_image(image: &Value) -> Map {
    image
        .as_map()
        .map(|map| select_keys(map, &IMAGE_ATTRS))
        .unwrap_or_default()
}

fn strip_paragraph_set_fills(value: &Value) -> Value {
    match value {
        Value::List(items) => Value::List(items.iter().map(strip_paragraph_set_fills).collect()),
        Value::Array(items) => Value::Array(items.iter().map(strip_paragraph_set_fills).collect()),
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            let mut out = Map::new();
            for (key, item) in map.iter() {
                out.insert(key.clone(), strip_paragraph_set_fills(item));
            }
            let mut rebuilt = rebuild_like(value, out);
            if rebuilt.get_kw("type").and_then(Value::as_str) == Some("paragraph-set") {
                remove_key(&mut rebuilt, "fills");
            }
            rebuilt
        }
        other => other.clone(),
    }
}

fn valid_stroke(stroke: &Value) -> bool {
    let Some(map) = stroke.as_map() else {
        return false;
    };
    if !keys_within(map, &STROKE_ATTRS) {
        return false;
    }
    let paints = ["stroke-color", "stroke-color-gradient", "stroke-image"]
        .iter()
        .filter(|key| map.get_kw(key).is_some())
        .count();
    if paints != 1 {
        return false;
    }
    if let Some(style) = optional_keyword(map, "stroke-style") {
        if !matches!(style, "solid" | "dotted" | "dashed" | "mixed") {
            return false;
        }
    }
    for key in ["stroke-opacity", "stroke-dash", "stroke-gap"] {
        if let Some(value) = map.get_kw(key) {
            if !is_safe_number(value) {
                return false;
            }
        }
    }
    for key in [
        "stroke-width",
        "stroke-width-top",
        "stroke-width-right",
        "stroke-width-bottom",
        "stroke-width-left",
    ] {
        if let Some(value) = map.get_kw(key) {
            if !is_number_at_least(value, 0.0) {
                return false;
            }
        }
    }
    if let Some(alignment) = optional_keyword(map, "stroke-alignment") {
        if !matches!(alignment, "center" | "inner" | "outer") {
            return false;
        }
    }
    for key in ["stroke-cap-start", "stroke-cap-end"] {
        if let Some(value) = map.get_kw(key) {
            if !value.is_nil() {
                let Some(cap) = value.as_keyword() else {
                    return false;
                };
                if !STROKE_CAPS.contains(&cap) {
                    return false;
                }
            }
        }
    }
    for key in ["stroke-color-ref-file", "stroke-color-ref-id"] {
        if let Some(value) = map.get_kw(key) {
            if value.as_uuid().is_none() {
                return false;
            }
        }
    }
    if let Some(color) = map.get_kw("stroke-color") {
        if !is_hex_color(color) {
            return false;
        }
    }
    if let Some(gradient) = map.get_kw("stroke-color-gradient") {
        if !valid_gradient(gradient) {
            return false;
        }
    }
    if let Some(image) = map.get_kw("stroke-image") {
        if !valid_image(image) {
            return false;
        }
    }
    if let Some(hidden) = map.get_kw("hidden") {
        if !matches!(hidden, Value::Bool(_)) {
            return false;
        }
    }
    true
}

fn valid_fill(fill: &Value) -> bool {
    let Some(map) = fill.as_map() else {
        return false;
    };
    if !keys_within(map, &FILL_ATTRS) {
        return false;
    }
    let paints = ["fill-image", "fill-color", "fill-color-gradient"]
        .iter()
        .filter(|key| map.get_kw(key).is_some())
        .count();
    if paints != 1 {
        return false;
    }
    if let Some(opacity) = map.get_kw("fill-opacity") {
        if !is_number_between(opacity, 0.0, 1.0) {
            return false;
        }
    }
    for key in ["fill-color-ref-file", "fill-color-ref-id"] {
        if let Some(value) = map.get_kw(key) {
            if value.as_uuid().is_none() {
                return false;
            }
        }
    }
    if let Some(color) = map.get_kw("fill-color") {
        if !is_hex_color(color) {
            return false;
        }
    }
    if let Some(gradient) = map.get_kw("fill-color-gradient") {
        if !valid_gradient(gradient) {
            return false;
        }
    }
    if let Some(image) = map.get_kw("fill-image") {
        if !valid_image(image) {
            return false;
        }
    }
    true
}

fn valid_gradient(gradient: &Value) -> bool {
    let Some(map) = gradient.as_map() else {
        return false;
    };
    if !keys_within(map, &GRADIENT_ATTRS) {
        return false;
    }
    match optional_keyword(map, "type") {
        Some("linear" | "radial") => {}
        _ => return false,
    }
    for key in ["start-x", "start-y", "end-x", "end-y", "width"] {
        if !map.get_kw(key).is_some_and(is_safe_number) {
            return false;
        }
    }
    let Some(stops) = map.get_kw("stops").and_then(Value::items) else {
        return false;
    };
    if stops.is_empty() {
        return false;
    }
    stops.iter().all(|stop| {
        let Some(stop) = stop.as_map() else {
            return false;
        };
        if !keys_within(stop, &["color", "opacity", "offset"]) {
            return false;
        }
        if !stop.get_kw("color").is_some_and(is_hex_color) {
            return false;
        }
        if let Some(opacity) = stop.get_kw("opacity") {
            if !is_number_between(opacity, 0.0, 1.0) {
                return false;
            }
        }
        stop.get_kw("offset")
            .is_some_and(|offset| is_number_between(offset, 0.0, 1.0))
    })
}

fn valid_image(image: &Value) -> bool {
    let Some(map) = image.as_map() else {
        return false;
    };
    if !keys_within(map, &IMAGE_ATTRS) {
        return false;
    }
    for key in ["width", "height"] {
        match map.get_kw(key) {
            Some(Value::Integer(value)) if *value >= 0 => {}
            _ => return false,
        }
    }
    match map.get_kw("mtype").and_then(Value::as_str) {
        Some(mtype) if IMAGE_TYPES.contains(&mtype) => {}
        _ => return false,
    }
    if map.get_kw("id").and_then(Value::as_uuid).is_none() {
        return false;
    }
    if let Some(name) = map.get_kw("name") {
        if name.as_str().is_none() {
            return false;
        }
    }
    if let Some(keep) = map.get_kw("keep-aspect-ratio") {
        if !matches!(keep, Value::Bool(_)) {
            return false;
        }
    }
    if let Some(transform) = map.get_kw("transform") {
        let Some(transform) = transform.as_map() else {
            return false;
        };
        if !keys_within(transform, &["x", "y", "width", "height"]) {
            return false;
        }
        for key in ["x", "y", "width", "height"] {
            if let Some(value) = transform.get_kw(key) {
                if !is_safe_number(value) {
                    return false;
                }
            }
        }
    }
    true
}

fn keys_within(map: &Map, allowed: &[&str]) -> bool {
    map.keys()
        .all(|key| key.as_keyword().is_some_and(|name| allowed.contains(&name)))
}

fn optional_keyword<'a>(map: &'a Map, key: &str) -> Option<&'a str> {
    map.get_kw(key).and_then(Value::as_keyword)
}

fn is_safe_number(value: &Value) -> bool {
    match value {
        Value::Integer(_) => true,
        Value::Double(current) => current.is_finite(),
        _ => false,
    }
}

#[allow(clippy::cast_precision_loss)]
fn number_as_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(current) => Some(*current as f64),
        Value::Double(current) => Some(*current),
        _ => None,
    }
}

fn is_number_at_least(value: &Value, minimum: f64) -> bool {
    number_as_f64(value).is_some_and(|current| current >= minimum)
}

fn is_number_between(value: &Value, minimum: f64, maximum: f64) -> bool {
    number_as_f64(value).is_some_and(|current| current >= minimum && current <= maximum)
}

fn is_hex_color(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    let Some(digits) = text.strip_prefix('#') else {
        return false;
    };
    matches!(digits.len(), 3 | 6)
        && digits
            .chars()
            .all(|character| character.is_ascii_hexdigit())
}

/// legacy-54: drop nil keys from shadow colors, then drop invalid shadows.
fn fix_legacy_shadows(shape: &Value) -> Value {
    let Some(shadow) = shape.get_kw("shadow") else {
        return shape.clone();
    };
    let Some(updated) = map_sequence(shadow, |item| {
        let mut out = item.clone();
        if let Some(color) = item.get_kw("color").cloned() {
            set_key(&mut out, "color", drop_nil_entries(&color));
        }
        out
    }) else {
        return shape.clone();
    };
    let filtered = filter_sequence(&updated, valid_shadow).unwrap_or(updated);
    let mut out = shape.clone();
    set_key(&mut out, "shadow", filtered);
    out
}

/// 0015: keep only known shadow color attributes and drop bad shadows.
fn clean_shadow_colors(shape: &Value) -> Value {
    let Some(shadow) = shape.get_kw("shadow") else {
        return shape.clone();
    };
    let Some(updated) = map_sequence(shadow, |item| {
        let mut out = item.clone();
        if let Some(color) = item.get_kw("color") {
            set_key(&mut out, "color", clean_shadow_color(color));
        }
        out
    }) else {
        return shape.clone();
    };
    let filtered = filter_sequence(&updated, valid_shadow).unwrap_or(updated);
    let mut out = shape.clone();
    set_key(&mut out, "shadow", filtered);
    out
}

fn clean_shadow_color(color: &Value) -> Value {
    let Some(map) = color.as_map() else {
        return Value::Map(Map::new());
    };
    let mut out = Map::new();
    for key in ["opacity", "color", "gradient", "image"] {
        if let Some(value) = map.get_kw(key) {
            out.insert(Value::kw(key), value.clone());
        }
    }
    if let Some(ref_id) = map.get_kw("id") {
        if truthy(Some(ref_id)) {
            out.insert(Value::kw("ref-id"), ref_id.clone());
        }
    }
    if let Some(ref_file) = map.get_kw("file-id") {
        if truthy(Some(ref_file)) {
            out.insert(Value::kw("ref-file"), ref_file.clone());
        }
    }
    drop_nil_entries(&Value::Map(out))
}

fn valid_shadow(shadow: &Value) -> bool {
    let Some(map) = shadow.as_map() else {
        return false;
    };
    if !keys_within(
        map,
        &[
            "id", "style", "offset-x", "offset-y", "blur", "spread", "hidden", "color",
        ],
    ) {
        return false;
    }
    if let Some(id) = map.get_kw("id") {
        if !id.is_nil() && id.as_uuid().is_none() {
            return false;
        }
    } else {
        return false;
    }
    match optional_keyword(map, "style") {
        Some("drop-shadow" | "inner-shadow") => {}
        _ => return false,
    }
    for key in ["offset-x", "offset-y", "spread"] {
        if !map.get_kw(key).is_some_and(is_safe_number) {
            return false;
        }
    }
    if !map
        .get_kw("blur")
        .is_some_and(|blur| is_number_at_least(blur, 0.0))
    {
        return false;
    }
    if !matches!(map.get_kw("hidden"), Some(Value::Bool(_))) {
        return false;
    }
    map.get_kw("color").is_some_and(valid_color)
}

fn valid_color(color: &Value) -> bool {
    let Some(map) = color.as_map() else {
        return false;
    };
    if !keys_within(
        map,
        &[
            "opacity", "ref-id", "ref-file", "color", "gradient", "image",
        ],
    ) {
        return false;
    }
    let paints = ["color", "gradient", "image"]
        .iter()
        .filter(|key| map.get_kw(key).is_some())
        .count();
    if paints != 1 {
        return false;
    }
    if let Some(opacity) = map.get_kw("opacity") {
        if !is_number_between(opacity, 0.0, 1.0) {
            return false;
        }
    }
    for key in ["ref-id", "ref-file"] {
        if let Some(value) = map.get_kw(key) {
            if value.as_uuid().is_none() {
                return false;
            }
        }
    }
    if let Some(color) = map.get_kw("color") {
        if !is_hex_color(color) {
            return false;
        }
    }
    if let Some(gradient) = map.get_kw("gradient") {
        if !valid_gradient(gradient) {
            return false;
        }
    }
    if let Some(image) = map.get_kw("image") {
        if !valid_image(image) {
            return false;
        }
    }
    true
}

const BLANK_TEXT_DEFAULTS: [(&str, &str); 7] = [
    ("font-family", "sourcesanspro"),
    ("font-size", "14"),
    ("font-style", "normal"),
    ("font-weight", "400"),
    ("direction", "ltr"),
    ("text-decoration", "none"),
    ("text-transform", "none"),
];

/// 0015: blank text attributes fall back to the schema defaults.
fn fix_blank_text_attrs(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("text") {
        return shape.clone();
    }
    let mut out = shape.clone();
    if let Some(content) = out.get_kw("content").cloned() {
        let mut fix = |node: &Value| fix_blank_text_node(node);
        set_key(
            &mut out,
            "content",
            transform_text_nodes(&content, &mut fix),
        );
    }
    if let Some(position) = out.get_kw("position-data").cloned() {
        if let Some(updated) = map_sequence(&position, fix_blank_text_node) {
            set_key(&mut out, "position-data", updated);
        }
    }
    out
}

fn fix_blank_text_node(node: &Value) -> Value {
    let Some(map) = node.as_map() else {
        return node.clone();
    };
    let mut out = node.clone();
    for (attr, default) in BLANK_TEXT_DEFAULTS {
        let Some(value) = map.get_kw(attr) else {
            continue;
        };
        let blank = match value {
            Value::Nil => true,
            Value::Str(text) => text.trim().is_empty(),
            _ => false,
        };
        if blank {
            set_key(&mut out, attr, Value::str(default));
        }
    }
    out
}

/// 0001: groups no longer keep applied tokens.
fn remove_tokens_from_groups(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("group") {
        return shape.clone();
    }
    let Some(applied) = shape.get_kw("applied-tokens") else {
        return shape.clone();
    };
    let mut out = shape.clone();
    if applied.get_kw("fill").is_some() {
        set_key(&mut out, "fills", Value::List(Vec::new()));
    }
    remove_key(&mut out, "applied-tokens");
    out
}

const LIBRARY_COLOR_ATTRS: [&str; 9] = [
    "id",
    "name",
    "path",
    "opacity",
    "modified-at",
    "plugin-data",
    "color",
    "gradient",
    "image",
];

/// 0008: library colors lose unknown keys and a nil opacity becomes 1.
fn fix_library_colors(data: &mut Value) {
    let Some(colors) = data.get_kw("colors").cloned() else {
        return;
    };
    if !colors.is_map() {
        return;
    }
    set_key(
        data,
        "colors",
        map_values_infallible(&colors, clear_library_color),
    );
}

fn clear_library_color(color: &Value) -> Value {
    let Some(map) = color.as_map() else {
        return color.clone();
    };
    let mut out = select_keys(map, &LIBRARY_COLOR_ATTRS);
    if matches!(map.get_kw("opacity"), Some(Value::Nil)) {
        out.insert(Value::kw("opacity"), Value::Integer(1));
    }
    drop_nil_entries(&Value::Map(out))
}

/// 0009: drop library colors the schema rejects.
fn clean_library_colors(data: &mut Value) {
    let Some(colors) = data.get_kw("colors").cloned() else {
        return;
    };
    let Some(map) = colors.as_map() else {
        return;
    };
    let mut out = Map::new();
    for (key, color) in map.iter() {
        if valid_library_color(color) {
            out.insert(key.clone(), color.clone());
        }
    }
    set_key(data, "colors", rebuild_like(&colors, out));
}

/// legacy-51: drop library colors that no longer match the schema.
fn filter_library_colors(data: &mut Value) {
    let Some(colors) = data.get_kw("colors").cloned() else {
        return;
    };
    let Some(map) = colors.as_map() else {
        return;
    };
    let mut out = Map::new();
    for (key, color) in map.iter() {
        if valid_library_color(color) {
            out.insert(key.clone(), color.clone());
        }
    }
    set_key(data, "colors", rebuild_like(&colors, out));
}

fn valid_library_color(color: &Value) -> bool {
    let Some(map) = color.as_map() else {
        return false;
    };
    if !keys_within(map, &LIBRARY_COLOR_ATTRS) {
        return false;
    }
    if map.get_kw("id").and_then(Value::as_uuid).is_none() {
        return false;
    }
    match map.get_kw("name").and_then(Value::as_str) {
        Some(name) if !name.trim().is_empty() => {}
        _ => return false,
    }
    if let Some(path) = map.get_kw("path") {
        if path.as_str().is_none() {
            return false;
        }
    }
    if let Some(opacity) = map.get_kw("opacity") {
        if !is_number_between(opacity, 0.0, 1.0) {
            return false;
        }
    }
    if let Some(modified) = map.get_kw("modified-at") {
        if !matches!(modified, Value::Instant(_) | Value::VerboseInstant(_)) {
            return false;
        }
    }
    if let Some(plugin) = map.get_kw("plugin-data") {
        if plugin.as_map().is_none() {
            return false;
        }
    }
    let paints = ["color", "gradient", "image"]
        .iter()
        .filter(|key| map.get_kw(key).is_some())
        .count();
    if paints != 1 {
        return false;
    }
    if let Some(color) = map.get_kw("color") {
        if !is_hex_color(color) {
            return false;
        }
    }
    if let Some(gradient) = map.get_kw("gradient") {
        if !valid_gradient(gradient) {
            return false;
        }
    }
    if let Some(image) = map.get_kw("image") {
        if !valid_image(image) {
            return false;
        }
    }
    true
}

/// 0018: deleted components keep `:objects`, live ones drop it.
fn fix_component_objects(data: &mut Value) {
    let Some(components) = data.get_kw("components").cloned() else {
        return;
    };
    if !components.is_map() {
        return;
    }
    let updated = map_values_infallible(&components, |component| {
        if truthy(component.get_kw("deleted")) {
            if component.get_kw("objects").is_none() {
                return with_key(component, "objects", Value::Map(Map::new()));
            }
            return component.clone();
        }
        let mut out = component.clone();
        remove_key(&mut out, "objects");
        out
    });
    set_key(data, "components", updated);
}

/// legacy-62: a shape whose `:shape-ref` points at itself makes the copy
/// graph cycle; detach the whole instance copy that contains it.
fn detach_component_cycle_instances(data: &mut Value) {
    let Some(components) = data.get_kw("components").cloned() else {
        return;
    };
    if !components.is_map() {
        return;
    }
    let updated = map_values_infallible(&components, fix_component_cycles);
    set_key(data, "components", updated);
}

fn fix_component_cycles(component: &Value) -> Value {
    let Some(objects) = component.get_kw("objects").cloned() else {
        return component.clone();
    };
    let Some(map) = objects.as_map() else {
        return component.clone();
    };
    let mut heads = std::collections::BTreeSet::new();
    for (_, shape) in map.iter() {
        let id = shape.get_kw("id").and_then(Value::as_uuid);
        if id.is_some() && id == shape.get_kw("shape-ref").and_then(Value::as_uuid) {
            if let Some(head_id) = head_shape(&objects, shape)
                .and_then(|head| head.get_kw("id"))
                .and_then(Value::as_uuid)
            {
                heads.insert(head_id);
            }
        }
    }
    if heads.is_empty() {
        return component.clone();
    }
    let mut detach = std::collections::BTreeSet::new();
    for head in heads {
        let mut ancestors = Vec::new();
        collect_instance_shape_ids(&objects, head, &mut ancestors, &mut detach);
    }
    let mut out = Map::new();
    for (key, shape) in map.iter() {
        let item = if key.as_uuid().is_some_and(|id| detach.contains(&id)) {
            detach_component_shape(shape)
        } else {
            shape.clone()
        };
        out.insert(key.clone(), item);
    }
    with_key(component, "objects", rebuild_like(&objects, out))
}

/// `ctn/get-head-shape`: nearest ancestor that is an instance head, stopping
/// at the page root or a shape outside a component copy.
fn head_shape<'a>(objects: &'a Value, shape: &'a Value) -> Option<&'a Value> {
    let mut current = shape;
    loop {
        let is_root = current.get_kw("type").and_then(Value::as_keyword) == Some("frame")
            && current.get_kw("id").and_then(Value::as_uuid) == Some(Uuid::nil());
        if is_root {
            return None;
        }
        if current
            .get_kw("component-id")
            .is_some_and(|value| !value.is_nil())
        {
            return Some(current);
        }
        if current.get_kw("shape-ref").is_none_or(Value::is_nil) {
            return None;
        }
        let parent = current.get_kw("parent-id").and_then(Value::as_uuid)?;
        current = objects.get(&Value::Uuid(parent))?;
    }
}

/// `ctn/get-children-in-instance`: walk down `:shapes` but stop at nested
/// instance heads that are not the starting head.
fn collect_instance_shape_ids(
    objects: &Value,
    id: Uuid,
    ancestors: &mut Vec<Uuid>,
    out: &mut std::collections::BTreeSet<Uuid>,
) {
    let Some(shape) = objects.get(&Value::Uuid(id)) else {
        return;
    };
    let is_head = shape
        .get_kw("component-id")
        .is_some_and(|value| !value.is_nil());
    if is_head && !ancestors.is_empty() {
        return;
    }
    ancestors.push(id);
    out.insert(id);
    if let Some(children) = shape.get_kw("shapes").and_then(Value::items) {
        for child in children.iter().filter_map(|child| child.as_uuid()) {
            collect_instance_shape_ids(objects, child, ancestors, out);
        }
    }
    ancestors.pop();
}

/// `ctk/detach-shape`.
fn detach_component_shape(shape: &Value) -> Value {
    let mut out = shape.clone();
    for key in [
        "component-id",
        "component-file",
        "component-root",
        "main-instance",
        "remote-synced",
        "shape-ref",
        "touched",
    ] {
        remove_key(&mut out, key);
    }
    out
}

/// legacy-41: shapes with a selrect but missing geometry copy it back.
fn repair_geometry(shape: &Value) -> Value {
    let kind = shape.get_kw("type").and_then(Value::as_keyword);
    if matches!(kind, Some("path" | "bool")) {
        return shape.clone();
    }
    let Some(selrect) = shape.get_kw("selrect") else {
        return shape.clone();
    };
    let missing = ["x", "y", "width", "height"]
        .iter()
        .any(|attr| shape.get_kw(attr).is_none_or(Value::is_nil));
    if !missing {
        return shape.clone();
    }
    let mut out = shape.clone();
    for attr in ["x", "y", "width", "height"] {
        let value = selrect.get_kw(attr).cloned().unwrap_or(Value::Nil);
        set_key(&mut out, attr, value);
    }
    out
}

/// 0028: clamp values that the current schemas reject.
fn repair_constrained_page(page: &Value) -> Value {
    let mut out = repair_constrained_container(page);
    if let Some(grids) = out.get_kw("default-grids").cloned() {
        set_key(&mut out, "default-grids", repair_default_grids(&grids));
    }
    out
}

fn repair_constrained_container(container: &Value) -> Value {
    let mut out = container.clone();
    if let Some(objects) = out.get_kw("objects").cloned() {
        let updated = map_values_infallible(&objects, repair_constrained_shape);
        set_key(&mut out, "objects", updated);
    }
    if let Some(properties) = out.get_kw("variant-properties").cloned() {
        let updated = repair_vector(&properties, repair_variant_property);
        set_key(&mut out, "variant-properties", updated);
    }
    out
}

fn repair_constrained_shape(shape: &Value) -> Value {
    const RADII: [&str; 4] = ["r1", "r2", "r3", "r4"];
    const ITEM_LIMITS: [&str; 4] = [
        "layout-item-min-w",
        "layout-item-max-w",
        "layout-item-min-h",
        "layout-item-max-h",
    ];
    let mut out = shape.clone();
    for attr in RADII.into_iter().chain(ITEM_LIMITS) {
        update_key(&mut out, attr, |value| clamp_minimum(value, 0.0));
    }
    update_key(&mut out, "layout-gap", |value| {
        clamp_attributes(value, &["row-gap", "column-gap"])
    });
    update_key(&mut out, "layout-padding", |value| {
        clamp_attributes(value, &["p1", "p2", "p3", "p4"])
    });
    update_key(&mut out, "layout-grid-rows", |value| {
        repair_vector(value, repair_grid_track)
    });
    update_key(&mut out, "layout-grid-columns", |value| {
        repair_vector(value, repair_grid_track)
    });
    update_key(&mut out, "strokes", |value| {
        repair_vector(value, repair_stroke)
    });
    update_key(&mut out, "shadow", |value| {
        repair_vector(value, repair_shadow)
    });
    update_key(&mut out, "blur", repair_blur);
    update_key(&mut out, "background-blur", repair_blur);
    update_key(&mut out, "exports", |value| {
        repair_vector(value, repair_export)
    });
    update_key(&mut out, "grids", |value| repair_vector(value, repair_grid));
    out
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn clamp_minimum(value: &Value, minimum: f64) -> Value {
    match value {
        Value::Integer(current) => {
            if (*current as f64) < minimum {
                if minimum.fract() == 0.0 {
                    Value::Integer(minimum as i64)
                } else {
                    Value::Double(minimum)
                }
            } else {
                value.clone()
            }
        }
        Value::Double(current) => {
            if *current < minimum {
                Value::Double(minimum)
            } else {
                value.clone()
            }
        }
        _ => value.clone(),
    }
}

fn positive_or_default(value: &Value, default: i64) -> Value {
    match value {
        Value::Integer(current) if *current <= 0 => Value::Integer(default),
        Value::Double(current) if *current <= 0.0 => Value::Integer(default),
        _ => value.clone(),
    }
}

fn clamp_attributes(value: &Value, attrs: &[&str]) -> Value {
    let mut out = value.clone();
    for attr in attrs {
        update_key(&mut out, attr, |current| clamp_minimum(current, 0.0));
    }
    out
}

fn repair_vector(value: &Value, f: impl Fn(&Value) -> Value + Copy) -> Value {
    map_sequence(value, f).unwrap_or_else(|| value.clone())
}

fn repair_grid_params(params: &Value, kind: Option<&str>) -> Value {
    match kind {
        Some("square") => update_key_clone(params, "size", |value| clamp_minimum(value, 0.01)),
        Some("row" | "column") => {
            update_key_clone(params, "size", |value| clamp_minimum(value, 1.0))
        }
        _ => params.clone(),
    }
}

fn repair_grid(grid: &Value) -> Value {
    let kind = grid.get_kw("type").and_then(Value::as_keyword);
    let kind = kind.map(str::to_owned);
    let Some(params) = grid.get_kw("params").cloned() else {
        return grid.clone();
    };
    let updated = repair_grid_params(&params, kind.as_deref());
    let mut out = grid.clone();
    set_key(&mut out, "params", updated);
    out
}

fn repair_default_grids(grids: &Value) -> Value {
    let mut out = grids.clone();
    for kind in ["square", "row", "column"] {
        if let Some(current) = out.get_kw(kind).cloned() {
            let updated = repair_grid_params(&current, Some(kind));
            set_key(&mut out, kind, updated);
        }
    }
    out
}

fn repair_grid_track(track: &Value) -> Value {
    update_key_clone(track, "value", |value| clamp_minimum(value, 0.0))
}

fn repair_export(export: &Value) -> Value {
    update_key_clone(export, "scale", |value| positive_or_default(value, 1))
}

fn repair_stroke(stroke: &Value) -> Value {
    clamp_attributes(
        stroke,
        &[
            "stroke-width",
            "stroke-width-top",
            "stroke-width-right",
            "stroke-width-bottom",
            "stroke-width-left",
        ],
    )
}

fn repair_shadow(shadow: &Value) -> Value {
    update_key_clone(shadow, "blur", |value| clamp_minimum(value, 0.0))
}

fn repair_blur(blur: &Value) -> Value {
    update_key_clone(blur, "value", |value| clamp_minimum(value, 0.0))
}

const VARIANT_PROPERTY_MAX_LENGTH: usize = 60;

fn repair_variant_property(property: &Value) -> Value {
    let mut out = property.clone();
    update_key(&mut out, "name", truncate_text);
    update_key(&mut out, "value", truncate_text);
    out
}

fn truncate_text(value: &Value) -> Value {
    let Value::Str(text) = value else {
        return value.clone();
    };
    if text.encode_utf16().count() <= VARIANT_PROPERTY_MAX_LENGTH {
        return value.clone();
    }
    Value::Str(truncate_utf16(text, VARIANT_PROPERTY_MAX_LENGTH))
}

fn truncate_utf16(text: &str, max: usize) -> String {
    let mut units = 0;
    let mut end = 0;
    for (index, character) in text.char_indices() {
        let width = character.len_utf16();
        if units + width > max {
            break;
        }
        units += width;
        end = index + character.len_utf8();
    }
    text[..end].to_owned()
}

/// Apply `f` to a map key in place when the key exists.
fn update_key(value: &mut Value, key: &str, f: impl FnOnce(&Value) -> Value) {
    let Some(current) = value.get_kw(key).cloned() else {
        return;
    };
    set_key(value, key, f(&current));
}

fn update_key_clone(value: &Value, key: &str, f: impl FnOnce(&Value) -> Value) -> Value {
    let mut out = value.clone();
    update_key(&mut out, key, f);
    out
}

/// legacy-7: interactions that point at a missing shape are dropped.
fn drop_dangling_interactions(shape: &Value, objects: &Value) -> Value {
    let Some(interactions) = shape.get_kw("interactions") else {
        return shape.clone();
    };
    let Some(updated) = filter_sequence(interactions, |item| {
        item.get_kw("destination")
            .is_some_and(|destination| objects.get(destination).is_some())
    }) else {
        return shape.clone();
    };
    let mut out = shape.clone();
    set_key(&mut out, "interactions", updated);
    out
}

const INTERACTION_ACTION_TYPES: &[&str] = &[
    "navigate",
    "open-overlay",
    "toggle-overlay",
    "close-overlay",
    "prev-screen",
    "open-url",
];
const INTERACTION_EVENT_TYPES: &[&str] = &[
    "click",
    "mouse-press",
    "mouse-over",
    "mouse-enter",
    "mouse-leave",
    "after-delay",
];
const OVERLAY_POSITION_TYPES: &[&str] = &[
    "manual",
    "center",
    "top-left",
    "top-right",
    "top-center",
    "bottom-left",
    "bottom-right",
    "bottom-center",
];
const EASING_TYPES: &[&str] = &["linear", "ease", "ease-in", "ease-out", "ease-in-out"];
const DIRECTION_TYPES: &[&str] = &["right", "left", "up", "down"];
const WAY_TYPES: &[&str] = &["in", "out"];
const ANIMATION_TYPES: &[&str] = &["dissolve", "slide", "push"];
const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

/// `0002-clean-shape-interactions`: decode every interaction and keep the
/// entries that pass the current schema.
fn clean_shape_interactions(shape: &Value) -> Value {
    let Some(interactions) = shape.get_kw("interactions") else {
        return shape.clone();
    };
    let kept = interactions
        .items()
        .unwrap_or_default()
        .into_iter()
        .filter_map(decode_interaction)
        .collect();
    let mut out = shape.clone();
    set_key(&mut out, "interactions", Value::Array(kept));
    out
}

fn decode_interaction(value: &Value) -> Option<Value> {
    let map = value.as_map()?;
    let mut decoded = Map::new();
    for (key, item) in map.iter() {
        let key = match key {
            Value::Str(text) => Value::kw(camel_to_kebab(text)),
            _ => key.clone(),
        };
        decoded.insert(key, item.clone());
    }
    let mut decoded = rebuild_like(value, decoded);

    for key in ["action-type", "event-type", "overlay-pos-type"] {
        update_key(&mut decoded, key, decode_json_keyword);
    }
    for key in ["destination", "position-relative-to"] {
        update_key(&mut decoded, key, decode_json_uuid);
    }
    for key in [
        "preserve-scroll",
        "close-click-outside",
        "background-overlay",
    ] {
        update_key(&mut decoded, key, decode_json_boolean);
    }

    if let Some(point) = decoded.get_kw("overlay-position").cloned() {
        let point = decode_interaction_point(&point)?;
        set_key(&mut decoded, "overlay-position", point);
    }
    if let Some(animation) = decoded.get_kw("animation").cloned() {
        let animation = decode_interaction_animation(&animation)?;
        set_key(&mut decoded, "animation", animation);
    }

    valid_interaction(&decoded).then_some(decoded)
}

fn decode_interaction_animation(value: &Value) -> Option<Value> {
    let map = value.as_map()?;
    let mut decoded = Map::new();
    for (key, item) in map.iter() {
        let key = match key {
            Value::Str(text) => Value::kw(camel_to_kebab(text)),
            _ => key.clone(),
        };
        decoded.insert(key, item.clone());
    }
    let mut decoded = rebuild_like(value, decoded);

    for key in ["animation-type", "easing", "way", "direction"] {
        update_key(&mut decoded, key, decode_json_keyword);
    }
    update_key(&mut decoded, "duration", decode_json_integer);
    update_key(&mut decoded, "offset-effect", decode_json_boolean);

    valid_animation(&decoded).then_some(decoded)
}

fn decode_interaction_point(value: &Value) -> Option<Value> {
    if let Value::Str(text) = value {
        let (x, y) = text.split_once(',')?;
        let x = x.trim().parse::<f64>().ok()?;
        let y = y.trim().parse::<f64>().ok()?;
        return point_value(x, y);
    }

    let map = value.as_map()?;
    let mut decoded = Map::new();
    for (key, item) in map.iter() {
        let key = match key {
            Value::Str(text) => Value::kw(camel_to_kebab(text)),
            _ => key.clone(),
        };
        decoded.insert(key, item.clone());
    }
    let mut decoded = rebuild_like(value, decoded);
    update_key(&mut decoded, "x", decode_json_number);
    update_key(&mut decoded, "y", decode_json_number);
    let x = decoded.get_kw("x").and_then(number_as_f64)?;
    let y = decoded.get_kw("y").and_then(number_as_f64)?;
    if !is_safe_number(decoded.get_kw("x")?) || !is_safe_number(decoded.get_kw("y")?) {
        return None;
    }
    point_value(x, y)
}

fn point_value(x: f64, y: f64) -> Option<Value> {
    if x.is_finite() && y.is_finite() {
        Some(Value::map([
            (Value::kw("x"), Value::Double(x)),
            (Value::kw("y"), Value::Double(y)),
        ]))
    } else {
        None
    }
}

fn valid_interaction(value: &Value) -> bool {
    let Some(action) = value.get_kw("action-type").and_then(Value::as_keyword) else {
        return false;
    };
    if !INTERACTION_ACTION_TYPES.contains(&action) {
        return false;
    }
    let Some(event) = value.get_kw("event-type").and_then(Value::as_keyword) else {
        return false;
    };
    if !INTERACTION_EVENT_TYPES.contains(&event) {
        return false;
    }

    for key in ["destination", "position-relative-to"] {
        if value
            .get_kw(key)
            .is_some_and(|item| !item.is_nil() && item.as_uuid().is_none())
        {
            return false;
        }
    }
    for key in [
        "preserve-scroll",
        "close-click-outside",
        "background-overlay",
    ] {
        if value
            .get_kw(key)
            .is_some_and(|item| !matches!(item, Value::Bool(_)))
        {
            return false;
        }
    }
    if value.get_kw("overlay-pos-type").is_some_and(|item| {
        !item
            .as_keyword()
            .is_some_and(|name| OVERLAY_POSITION_TYPES.contains(&name))
    }) {
        return false;
    }
    if value.get_kw("overlay-position").is_some_and(|point| {
        !point.get_kw("x").is_some_and(is_safe_number)
            || !point.get_kw("y").is_some_and(is_safe_number)
    }) {
        return false;
    }
    if value
        .get_kw("url")
        .is_some_and(|url| url.as_str().is_none())
    {
        return false;
    }
    if value
        .get_kw("animation")
        .is_some_and(|animation| !valid_animation(animation))
    {
        return false;
    }
    if action == "open-url" && value.get_kw("url").and_then(Value::as_str).is_none() {
        return false;
    }
    true
}

fn valid_animation(value: &Value) -> bool {
    let Some(kind) = value.get_kw("animation-type").and_then(Value::as_keyword) else {
        return false;
    };
    if !ANIMATION_TYPES.contains(&kind) {
        return false;
    }
    if !value.get_kw("duration").is_some_and(is_safe_integer) {
        return false;
    }
    if value.get_kw("easing").is_none_or(|item| {
        !item
            .as_keyword()
            .is_some_and(|name| EASING_TYPES.contains(&name))
    }) {
        return false;
    }
    if kind != "dissolve"
        && !value.get_kw("direction").is_some_and(|item| {
            item.as_keyword()
                .is_some_and(|name| DIRECTION_TYPES.contains(&name))
        })
    {
        return false;
    }
    if kind == "slide"
        && !value.get_kw("way").is_some_and(|item| {
            item.as_keyword()
                .is_some_and(|name| WAY_TYPES.contains(&name))
        })
    {
        return false;
    }
    if kind == "slide" && value.get_kw("offset-effect").is_none() {
        return false;
    }
    if value
        .get_kw("offset-effect")
        .is_some_and(|item| !matches!(item, Value::Bool(_)))
    {
        return false;
    }
    if value.get_kw("way").is_some_and(|item| {
        !item
            .as_keyword()
            .is_some_and(|name| WAY_TYPES.contains(&name))
    }) {
        return false;
    }
    if value.get_kw("direction").is_some_and(|item| {
        !item
            .as_keyword()
            .is_some_and(|name| DIRECTION_TYPES.contains(&name))
    }) {
        return false;
    }
    true
}

fn is_safe_integer(value: &Value) -> bool {
    value
        .as_i64()
        .is_some_and(|number| (-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(&number))
}

/// legacy-27: the `?` suffix left five shape flags.
fn rename_component_flags(shape: &Value) -> Value {
    const RENAMES: [(&str, &str); 5] = [
        ("main-instance?", "main-instance"),
        ("component-root?", "component-root"),
        ("remote-synced?", "remote-synced"),
        ("masked-group?", "masked-group"),
        ("saved-component-root?", "saved-component-root"),
    ];
    rename_pairs(shape, &RENAMES)
}

/// legacy-31: `:use-for-thumbnail?` lost its suffix.
fn rename_thumbnail_flag(shape: &Value) -> Value {
    rename_pairs(shape, &[("use-for-thumbnail?", "use-for-thumbnail")])
}

fn rename_pairs(shape: &Value, pairs: &[(&str, &str)]) -> Value {
    let mut out = shape.clone();
    for (old, new) in pairs {
        if let Some(value) = out.get_kw(old).cloned() {
            set_key(&mut out, new, value);
            remove_key(&mut out, old);
        }
    }
    out
}

/// legacy-34: path and bool shapes keep their geometry in the path data.
fn drop_path_geometry(shape: &Value) -> Value {
    let kind = shape.get_kw("type").and_then(Value::as_keyword);
    if !matches!(kind, Some("path" | "bool")) {
        return shape.clone();
    }
    let mut out = shape.clone();
    for attr in ["x", "y", "width", "height"] {
        remove_key(&mut out, attr);
    }
    out
}

/// legacy-36: an old writer could leave a nil key in the objects map.
fn drop_nil_object_key(container: &Value) -> Value {
    let Some(objects) = container.get_kw("objects") else {
        return container.clone();
    };
    let Some(map) = objects.as_map() else {
        return container.clone();
    };
    let mut updated = map.clone();
    updated.remove(&Value::Nil);
    let mut out = container.clone();
    set_key(&mut out, "objects", rebuild_like(objects, updated));
    out
}

/// legacy-39: bool and path shapes need their content attribute.
fn add_empty_content(shape: &Value) -> Value {
    let kind = shape.get_kw("type").and_then(Value::as_keyword);
    let mut out = shape.clone();
    match kind {
        Some("bool") if out.get_kw("bool-content").is_none() => {
            set_key(&mut out, "bool-content", Value::Array(Vec::new()));
        }
        Some("path") if out.get_kw("content").is_none() => {
            set_key(&mut out, "content", Value::Array(Vec::new()));
        }
        _ => {}
    }
    out
}

/// legacy-40: a frame that actually holds path content becomes a path.
fn fix_frame_with_content(shape: &Value) -> Value {
    let is_frame = shape.get_kw("type").and_then(Value::as_keyword) == Some("frame");
    if !is_frame {
        return shape.clone();
    }
    if shape.get_kw("selrect").is_none() || is_empty_sequence(shape.get_kw("content")) {
        return shape.clone();
    }
    if !is_empty_sequence(shape.get_kw("shapes")) {
        return shape.clone();
    }
    let Some(first) = shape.get_kw("content").and_then(first_sequence_item) else {
        return shape.clone();
    };
    if first.get_kw("command").is_none() {
        return shape.clone();
    }
    let mut out = shape.clone();
    set_key(&mut out, "type", Value::kw("path"));
    for attr in ["x", "y", "width", "height"] {
        set_key(&mut out, attr, Value::Nil);
    }
    out
}

/// legacy-42: containers without children carry an empty vector.
fn add_empty_children(shape: &Value) -> Value {
    let kind = shape.get_kw("type").and_then(Value::as_keyword);
    if !matches!(kind, Some("frame" | "group" | "bool")) {
        return shape.clone();
    }
    if !is_empty_sequence(shape.get_kw("shapes")) {
        return shape.clone();
    }
    let mut out = shape.clone();
    set_key(&mut out, "shapes", Value::Array(Vec::new()));
    out
}

/// 0002: bool content moved from `:bool-content` to `:content`.
fn normalize_bool_content(shape: &Value) -> Value {
    let is_bool = shape.get_kw("type").and_then(Value::as_keyword) == Some("bool");
    let mut out = shape.clone();
    if is_bool {
        if out.get_kw("content").is_some() {
            remove_key(&mut out, "bool-content");
        } else {
            let content = out.get_kw("bool-content").cloned().unwrap_or(Value::Nil);
            set_key(&mut out, "content", content);
            remove_key(&mut out, "bool-content");
        }
    } else {
        remove_key(&mut out, "bool-content");
        remove_key(&mut out, "bool-type");
    }
    out
}

/// 0005: image shapes became rects with a `fill-image`.
fn deprecate_image_type(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("image") {
        return shape.clone();
    }
    let mut image = shape
        .get_kw("metadata")
        .and_then(Value::as_map)
        .cloned()
        .unwrap_or_default();
    image.insert(Value::kw("keep-aspect-ratio"), Value::Bool(false));
    let fill = Value::map([
        (Value::kw("fill-image"), Value::Map(image)),
        (Value::kw("opacity"), Value::Integer(1)),
    ]);
    let mut fills = vec![fill];
    if let Some(existing) = shape.get_kw("fills").and_then(Value::items) {
        fills.extend(existing.into_iter().cloned());
    }
    let mut out = shape.clone();
    set_key(&mut out, "fills", Value::Array(fills));
    remove_key(&mut out, "metadata");
    set_key(&mut out, "type", Value::kw("rect"));
    out
}

/// 0013: component paths default to an empty string.
fn fix_component_path(component: &Value) -> Value {
    let mut out = component.clone();
    let path = out.get_kw("path").cloned();
    if matches!(path, None | Some(Value::Nil)) {
        set_key(&mut out, "path", Value::str(""));
    }
    out
}

/// legacy-10: the page root does not keep a geometric rect.
fn drop_page_root_rect(page: &Value) -> Value {
    let Some(objects) = page.get_kw("objects") else {
        return page.clone();
    };
    let Some(root) = objects.get(&Value::Uuid(Uuid::nil())) else {
        return page.clone();
    };
    let mut root = root.clone();
    remove_key(&mut root, "points");
    remove_key(&mut root, "selrect");
    let Some(map) = objects.as_map() else {
        return page.clone();
    };
    let mut updated = map.clone();
    updated.insert(Value::Uuid(Uuid::nil()), root);
    let mut out = page.clone();
    set_key(&mut out, "objects", rebuild_like(objects, updated));
    out
}

const LEGACY_FILL_ATTRS: &[&str] = &[
    "fill-color",
    "fill-color-gradient",
    "fill-color-ref-file",
    "fill-color-ref-id",
    "fill-opacity",
];

const LEGACY_STROKE_ATTRS: &[&str] = &[
    "stroke-style",
    "stroke-alignment",
    "stroke-width",
    "stroke-color",
    "stroke-color-ref-id",
    "stroke-color-ref-file",
    "stroke-opacity",
    "stroke-color-gradient",
    "stroke-cap-start",
    "stroke-cap-end",
];

/// legacy-14: old image placeholders carried a flat default fill.
fn clean_legacy_image_fills(data: &mut Value) {
    for key in ["pages-index", "components"] {
        let Some(containers) = data.get_kw(key).cloned() else {
            continue;
        };
        if !containers.is_map() {
            continue;
        }
        let updated = map_values_infallible(&containers, clean_legacy_image_container);
        set_key(data, key, updated);
    }
}

fn clean_legacy_image_container(container: &Value) -> Value {
    let Some(objects) = container.get_kw("objects") else {
        return container.clone();
    };
    let Some(map) = objects.as_map() else {
        return container.clone();
    };
    let mut updated = map.clone();
    let mut frames = Vec::new();
    for (id, shape) in map.iter() {
        if shape.get_kw("type").and_then(Value::as_keyword) != Some("image") {
            continue;
        }
        let color = shape
            .get_kw("fill-color")
            .and_then(Value::as_str)
            .map(str::to_uppercase);
        let opacity = shape.get_kw("fill-opacity").and_then(number_as_f64);
        let default_fill =
            opacity == Some(1.0) && matches!(color.as_deref(), Some("#B1B2B5" | "#7B7D85"));
        if !default_fill {
            continue;
        }
        let mut shape = shape.clone();
        remove_key(&mut shape, "fill-color");
        remove_key(&mut shape, "fill-opacity");
        if let Some(frame_id) = shape.get_kw("frame-id").and_then(Value::as_uuid) {
            frames.push(Value::Uuid(frame_id));
        }
        updated.insert(id.clone(), shape);
    }
    for frame_id in frames {
        if let Some(frame) = updated.get(&frame_id).cloned() {
            let mut frame = frame;
            remove_key(&mut frame, "thumbnail");
            updated.insert(frame_id, frame);
        }
    }
    let mut out = container.clone();
    set_key(&mut out, "objects", rebuild_like(objects, updated));
    drop_nil_entries(&out)
}

/// legacy-16: lift flat fill and stroke props into one-element lists.
fn migrate_legacy_fill_stroke(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) == Some("text") {
        return shape.clone();
    }
    let mut out = shape.clone();
    if out.get_kw("strokes").is_none() {
        if let Some(attrs) = collect_present_attrs(shape, LEGACY_STROKE_ATTRS) {
            set_key(&mut out, "strokes", Value::Array(vec![attrs]));
        }
    }
    if out.get_kw("fills").is_none() {
        if let Some(attrs) = collect_present_attrs(shape, LEGACY_FILL_ATTRS) {
            set_key(&mut out, "fills", Value::Array(vec![attrs]));
        }
    }
    out
}

fn collect_present_attrs(shape: &Value, keys: &[&str]) -> Option<Value> {
    let mut map = Map::new();
    for key in keys {
        if let Some(value) = shape.get_kw(key) {
            if !value.is_nil() {
                map.insert(Value::kw(*key), value.clone());
            }
        }
    }
    if map.is_empty() {
        None
    } else {
        Some(Value::Map(map))
    }
}

/// legacy-17: drop a duplicated default fill that already lives in `fills`.
fn drop_legacy_image_fill(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("image") {
        return shape.clone();
    }
    let Some(fills) = shape.get_kw("fills").and_then(Value::items) else {
        return shape.clone();
    };
    let [fill] = fills.as_slice() else {
        return shape.clone();
    };
    let old_color = shape
        .get_kw("fill-color")
        .and_then(Value::as_str)
        .map(str::to_uppercase);
    let new_color = fill
        .get_kw("fill-color")
        .and_then(Value::as_str)
        .map(str::to_uppercase);
    let old_opacity = shape.get_kw("fill-opacity").and_then(number_as_f64);
    let new_opacity = fill.get_kw("fill-opacity").and_then(number_as_f64);
    let default_fill = old_color.is_some()
        && old_color == new_color
        && matches!(old_color.as_deref(), Some("#B1B2B5" | "#7B7D85"))
        && old_opacity == Some(1.0)
        && new_opacity == Some(1.0);
    if !default_fill {
        return shape.clone();
    }
    let mut out = shape.clone();
    set_key(&mut out, "fills", Value::Array(Vec::new()));
    out
}

/// legacy-19: drop text position data that does not touch the shape.
fn drop_invalid_position_data(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("text") {
        return shape.clone();
    }
    let Some(position_data) = shape.get_kw("position-data").and_then(Value::items) else {
        return shape.clone();
    };
    if position_data.is_empty() {
        return shape.clone();
    }
    let Some((min_x, min_y, max_x, max_y)) = shape.get_kw("points").and_then(raw_points_bounds)
    else {
        let mut out = shape.clone();
        remove_key(&mut out, "position-data");
        return out;
    };
    let overlaps = position_data.iter().any(|item| {
        let Some(x) = item.get_kw("x").and_then(number_as_f64) else {
            return false;
        };
        let Some(y) = item.get_kw("y").and_then(number_as_f64) else {
            return false;
        };
        let width = item.get_kw("width").and_then(number_as_f64).unwrap_or(0.0);
        let height = item.get_kw("height").and_then(number_as_f64).unwrap_or(0.0);
        let y = y - height;
        x + width >= min_x && max_x >= x && y <= max_y && min_y <= y + height
    });
    if overlaps {
        return shape.clone();
    }
    let mut out = shape.clone();
    remove_key(&mut out, "position-data");
    out
}

/// legacy-28: recompute frame-id from the nearest frame ancestor.
fn fix_frame_id(shape: &Value, objects: &Value) -> Value {
    let Some(id) = shape.get_kw("id").and_then(Value::as_uuid) else {
        return shape.clone();
    };
    let mut current = id;
    let mut seen = std::collections::BTreeSet::new();
    let mut calculated = None;
    while seen.insert(current) {
        let Some(parent_id) = objects
            .get(&Value::Uuid(current))
            .and_then(|item| item.get_kw("parent-id"))
            .and_then(Value::as_uuid)
        else {
            break;
        };
        if parent_id == current {
            break;
        }
        if let Some(parent) = objects.get(&Value::Uuid(parent_id)) {
            if parent.get_kw("type").and_then(Value::as_keyword) == Some("frame") {
                calculated = Some(parent_id);
                break;
            }
        }
        current = parent_id;
    }
    let frame_id = calculated.or_else(|| shape.get_kw("frame-id").and_then(Value::as_uuid));
    let mut out = shape.clone();
    set_key(
        &mut out,
        "frame-id",
        frame_id.map_or(Value::Nil, Value::Uuid),
    );
    out
}

fn is_text_content_node(node: &Value) -> bool {
    if node.as_map().is_none() {
        return false;
    }
    match node.get_kw("type") {
        None => node.get_kw("text").and_then(Value::as_str).is_some(),
        Some(value) if value.is_nil() => node.get_kw("text").and_then(Value::as_str).is_some(),
        Some(value) => matches!(value.as_str(), Some("root" | "paragraph")),
    }
}

/// legacy-29: text nodes may carry non-UUID reference ids.
fn fix_text_reference_ids(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("text") {
        return shape.clone();
    }
    let Some(content) = shape.get_kw("content") else {
        return shape.clone();
    };
    let updated = postwalk(content, &mut |item| {
        if is_text_content_node(item) {
            clear_invalid_text_refs(item)
        } else {
            item.clone()
        }
    });
    with_key(shape, "content", updated)
}

fn clear_invalid_text_refs(node: &Value) -> Value {
    let mut out = node.clone();
    for key in [
        "typography-ref-file",
        "typography-ref-id",
        "fill-color-ref-file",
        "fill-color-ref-id",
    ] {
        if let Some(value) = node.get_kw(key) {
            if !value.is_nil() && value.as_uuid().is_none() {
                set_key(&mut out, key, Value::Nil);
            }
        }
    }
    out
}

/// legacy-43: normalize legacy numeric text attrs and fill lists.
fn fix_text_node_attrs(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("text") {
        return shape.clone();
    }
    let Some(content) = shape.get_kw("content") else {
        return shape.clone();
    };
    let updated = postwalk(content, &mut |item| {
        if is_text_content_node(item) {
            fix_legacy_text_node(item)
        } else {
            item.clone()
        }
    });
    with_key(shape, "content", updated)
}

fn fix_legacy_text_node(node: &Value) -> Value {
    let mut out = node.clone();
    if let Some(fills) = node.get_kw("fills") {
        let filtered =
            filter_sequence(fills, valid_fill).unwrap_or_else(|| Value::Array(Vec::new()));
        set_key(&mut out, "fills", filtered);
    }
    for key in ["font-size", "font-weight"] {
        if let Some(value) = node.get_kw(key) {
            if let Some(number) = value.as_f64() {
                set_key(&mut out, key, Value::str(number.to_string()));
            }
        }
    }
    drop_nil_entries(&out)
}

/// legacy-44: shadow colors used to be plain strings.
fn fix_string_shadow_colors(shape: &Value) -> Value {
    let Some(shadows) = shape.get_kw("shadow") else {
        return shape.clone();
    };
    let Some(items) = shadows.items() else {
        return shape.clone();
    };
    let fixed: Vec<Value> = items
        .iter()
        .map(|item| {
            let mut out = (**item).clone();
            let color = match item.get_kw("color") {
                Some(Value::Str(value)) => Value::map([
                    (Value::kw("color"), Value::Str(value.clone())),
                    (Value::kw("opacity"), Value::Integer(1)),
                ]),
                Some(value) => drop_nil_entries(value),
                None => Value::Map(Map::new()),
            };
            set_key(&mut out, "color", color);
            out
        })
        .filter(valid_shadow)
        .collect();
    let mut out = shape.clone();
    set_key(&mut out, "shadow", Value::Array(fixed));
    out
}

/// legacy-45: fill parent and frame defaults.
fn fix_missing_frame_parent(shape: &Value) -> Value {
    let mut out = shape.clone();
    let frame_id = shape
        .get_kw("frame-id")
        .filter(|value| !value.is_nil())
        .cloned()
        .unwrap_or(Value::Uuid(Uuid::nil()));
    let parent_id = shape
        .get_kw("parent-id")
        .filter(|value| !value.is_nil())
        .cloned()
        .unwrap_or_else(|| frame_id.clone());
    set_key(&mut out, "frame-id", frame_id);
    set_key(&mut out, "parent-id", parent_id);
    out
}

/// legacy-46: thumbnails moved out of shape objects.
fn drop_thumbnail(shape: &Value) -> Value {
    let mut out = shape.clone();
    remove_key(&mut out, "thumbnail");
    out
}

/// legacy-49: shapes tied to interactions cannot stay hidden.
fn drop_hidden_interaction_shapes(page: &Value) -> Value {
    let Some(objects) = page.get_kw("objects") else {
        return page.clone();
    };
    let Some(map) = objects.as_map() else {
        return page.clone();
    };
    let mut destinations = std::collections::BTreeSet::new();
    for (_, shape) in map.iter() {
        let Some(interactions) = shape.get_kw("interactions").and_then(Value::items) else {
            continue;
        };
        for item in interactions {
            if let Some(destination) = item.get_kw("destination").and_then(Value::as_uuid) {
                destinations.insert(destination);
            }
        }
    }
    let mut updated = Map::new();
    for (key, shape) in map.iter() {
        let has_interactions = shape
            .get_kw("interactions")
            .is_some_and(|value| !value.is_nil());
        let is_destination = key.as_uuid().is_some_and(|id| destinations.contains(&id));
        let mut shape = shape.clone();
        if has_interactions || is_destination {
            remove_key(&mut shape, "hide-in-viewer");
        }
        updated.insert(key.clone(), shape);
    }
    let mut out = page.clone();
    set_key(&mut out, "objects", rebuild_like(objects, updated));
    out
}

/// legacy-50: old path segments could have points as params and no
/// curve control points.
fn normalize_path_segments(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("path") {
        return shape.clone();
    }
    let Some(content) = shape.get_kw("content") else {
        return shape.clone();
    };
    let Some(updated) = map_sequence(content, normalize_path_segment) else {
        return shape.clone();
    };
    let mut out = shape.clone();
    set_key(&mut out, "content", updated);
    out
}

fn normalize_path_segment(segment: &Value) -> Value {
    let mut out = segment.clone();
    let Some(params) = segment.get_kw("params") else {
        return out;
    };
    let mut params = params_to_map(params);
    if segment.get_kw("command").and_then(path_command) == Some("curve-to") {
        let x = params.get_kw("x").cloned();
        let y = params.get_kw("y").cloned();
        for (key, fallback) in [
            ("c1x", x.as_ref()),
            ("c1y", y.as_ref()),
            ("c2x", x.as_ref()),
            ("c2y", y.as_ref()),
        ] {
            if params.get_kw(key).is_none_or(Value::is_nil) {
                if let Some(value) = fallback {
                    set_key(&mut params, key, value.clone());
                }
            }
        }
    }
    set_key(&mut out, "params", params);
    out
}

fn params_to_map(params: &Value) -> Value {
    if params.as_map().is_some() {
        return params.clone();
    }
    let Some(items) = params.items() else {
        return Value::Map(Map::new());
    };
    let mut map = Map::new();
    let mut iter = items.iter();
    while let Some(key) = iter.next() {
        let Some(value) = iter.next() else {
            break;
        };
        map.insert((**key).clone(), (**value).clone());
    }
    Value::Map(map)
}

/// legacy-47: a swap slot that equals the slot of the referenced main shape,
/// whose ref parent is the main instance, marks no real swap.
fn drop_unchanged_swap_slots(page: &Value, file: &Value, file_id: Option<Uuid>) -> Value {
    let Some(objects) = page.get_kw("objects") else {
        return page.clone();
    };
    let updated = map_values_infallible(objects, |shape| {
        let Some(slot) = swap_slot_of(shape) else {
            return shape.clone();
        };
        let Some((ref_shape, ref_objects)) = find_ref_shape(file, file_id, page, shape, true, true)
        else {
            return shape.clone();
        };
        if swap_slot_of(&ref_shape) != Some(slot) {
            return shape.clone();
        }
        let Some(parent) = ref_shape
            .get_kw("parent-id")
            .and_then(Value::as_uuid)
            .and_then(|id| ref_objects.get(&Value::Uuid(id)))
        else {
            return shape.clone();
        };
        if !matches!(parent.get_kw("main-instance"), Some(Value::Bool(true))) {
            return shape.clone();
        }
        remove_swap_slot(shape)
    });
    with_key(page, "objects", updated)
}

fn swap_slot_of(shape: &Value) -> Option<Uuid> {
    let touched = shape.get_kw("touched").and_then(Value::items)?;
    for item in touched {
        let Some(name) = item.as_keyword() else {
            continue;
        };
        let Some(raw) = name.strip_prefix("swap-slot-") else {
            continue;
        };
        if let Ok(id) = Uuid::parse_str(raw) {
            return Some(id);
        }
    }
    None
}

fn remove_swap_slot(shape: &Value) -> Value {
    let Some(touched) = shape.get_kw("touched") else {
        return shape.clone();
    };
    let keep = |item: &Value| {
        !item
            .as_keyword()
            .is_some_and(|name| name.starts_with("swap-slot-"))
    };
    let filtered = match touched {
        Value::Set(set) | Value::OrderedSet(set) => {
            let mut out = Set::new();
            for item in set.iter() {
                if keep(item) {
                    out.insert(item.clone());
                }
            }
            if matches!(touched, Value::OrderedSet(_)) {
                Value::OrderedSet(out)
            } else {
                Value::Set(out)
            }
        }
        other => match filter_sequence(other, keep) {
            Some(value) => value,
            None => return shape.clone(),
        },
    };
    with_key(shape, "touched", filtered)
}

/// Same-file `ctf/find-ref-shape`. `ignore-component-file` mirrors the
/// legacy-47 workaround for files cloned with stale `:component-file` ids.
fn find_ref_shape(
    file: &Value,
    file_id: Option<Uuid>,
    container: &Value,
    shape: &Value,
    include_deleted: bool,
    ignore_component_file: bool,
) -> Option<(Value, Value)> {
    find_ref_shape_in(
        file,
        file_id,
        container,
        shape,
        include_deleted,
        ignore_component_file,
        &Libraries::new(),
    )
}

/// `ctf/find-ref-shape` with linked libraries: a head that points at another
/// file resolves the component in that library's data.
fn find_ref_shape_in(
    file: &Value,
    file_id: Option<Uuid>,
    container: &Value,
    shape: &Value,
    include_deleted: bool,
    ignore_component_file: bool,
    libraries: &Libraries,
) -> Option<(Value, Value)> {
    let objects = container.get_kw("objects")?;
    for head_id in parent_head_ids(objects, shape) {
        let Some(head) = objects.get(&Value::Uuid(head_id)) else {
            continue;
        };
        let component_file = if ignore_component_file {
            let Some(file_id) = file_id else {
                continue;
            };
            file_id
        } else {
            let Some(component_file) = head.get_kw("component-file").and_then(Value::as_uuid)
            else {
                continue;
            };
            if Some(component_file) != file_id {
                // Only a resolved library makes another file addressable.
                if !libraries.contains(component_file) {
                    continue;
                }
            }
            component_file
        };
        let component_data = if Some(component_file) == file_id {
            file
        } else {
            match libraries.get(component_file) {
                Some(data) => data,
                None => continue,
            }
        };
        let Some(component_id) = head.get_kw("component-id").and_then(Value::as_uuid) else {
            continue;
        };
        let Some(component) = component_data
            .get_kw("components")
            .and_then(|components| components.get(&Value::Uuid(component_id)))
        else {
            continue;
        };
        if !include_deleted && truthy(component.get_kw("deleted")) {
            continue;
        }
        let shape_ref = shape.get_kw("shape-ref").and_then(Value::as_uuid)?;
        if let Some(found) = component_shape(component_data, component, shape_ref) {
            return Some(found);
        }
    }
    None
}

/// Component heads containing `shape`, top-down.
fn parent_head_ids(objects: &Value, shape: &Value) -> Vec<Uuid> {
    let mut ids = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut current = shape.get_kw("id").and_then(Value::as_uuid);
    while let Some(id) = current {
        if !seen.insert(id) {
            break;
        }
        let Some(node) = objects.get(&Value::Uuid(id)) else {
            break;
        };
        if node
            .get_kw("component-id")
            .is_some_and(|value| !value.is_nil())
        {
            ids.push(id);
        }
        current = node.get_kw("parent-id").and_then(Value::as_uuid);
    }
    ids.reverse();
    ids
}

/// `ctf/get-component-shape`: returns the referenced shape plus the objects
/// map that holds it, so callers can look up its parent.
fn component_shape(file: &Value, component: &Value, shape_id: Uuid) -> Option<(Value, Value)> {
    if truthy(component.get_kw("deleted")) {
        let objects = component.get_kw("objects")?;
        let shape = objects.get(&Value::Uuid(shape_id))?.clone();
        return Some((shape, objects.clone()));
    }
    let page_id = component
        .get_kw("main-instance-page")
        .and_then(Value::as_uuid)?;
    let page = file
        .get_kw("pages-index")
        .and_then(|pages| pages.get(&Value::Uuid(page_id)))?;
    let objects = page.get_kw("objects")?;
    let root = component
        .get_kw("main-instance-id")
        .and_then(Value::as_uuid)?;
    let shape = find_descendant(objects, root, shape_id)?;
    Some((shape, objects.clone()))
}

fn find_descendant(objects: &Value, root: Uuid, target: Uuid) -> Option<Value> {
    let mut visited = std::collections::BTreeSet::new();
    find_descendant_at(objects, root, target, &mut visited)
}

fn find_descendant_where(
    objects: &Value,
    root: Uuid,
    predicate: impl Fn(&Value) -> bool,
) -> Option<Value> {
    let mut visited = std::collections::BTreeSet::new();
    let parent = objects.get(&Value::Uuid(root))?;
    for child in parent
        .get_kw("shapes")
        .and_then(Value::items)
        .unwrap_or_default()
    {
        let Some(child_id) = child.as_uuid() else {
            continue;
        };
        if let Some(found) = find_child_where(objects, child_id, &predicate, &mut visited) {
            return Some(found);
        }
    }
    None
}

fn find_child_where(
    objects: &Value,
    id: Uuid,
    predicate: &impl Fn(&Value) -> bool,
    visited: &mut std::collections::BTreeSet<Uuid>,
) -> Option<Value> {
    if !visited.insert(id) {
        return None;
    }
    let shape = objects.get(&Value::Uuid(id))?;
    if predicate(shape) {
        return Some(shape.clone());
    }
    for child in shape
        .get_kw("shapes")
        .and_then(Value::items)
        .unwrap_or_default()
    {
        let Some(child_id) = child.as_uuid() else {
            continue;
        };
        if let Some(found) = find_child_where(objects, child_id, predicate, visited) {
            return Some(found);
        }
    }
    None
}

fn find_descendant_at(
    objects: &Value,
    current: Uuid,
    target: Uuid,
    visited: &mut std::collections::BTreeSet<Uuid>,
) -> Option<Value> {
    if !visited.insert(current) {
        return None;
    }
    if current == target {
        return objects.get(&Value::Uuid(current)).cloned();
    }
    let node = objects.get(&Value::Uuid(current))?;
    for child in node
        .get_kw("shapes")
        .and_then(Value::items)
        .unwrap_or_default()
    {
        if let Some(child_id) = child.as_uuid() {
            if let Some(found) = find_descendant_at(objects, child_id, target, visited) {
                return Some(found);
            }
        }
    }
    None
}

/// `ctf/update-all-shapes`: depth-first over every page and component,
/// replacing a shape when `f` returns one.
fn update_all_shapes(data: &mut Value, mut f: impl FnMut(&Value, &Value) -> Option<Value>) {
    for key in ["pages-index", "components"] {
        let Some(containers) = data.get_kw(key).cloned() else {
            continue;
        };
        if !containers.is_map() {
            continue;
        }
        let is_page = key == "pages-index";
        let updated = map_values_infallible(&containers, |container| {
            update_objects_tree(container, is_page, &mut f)
        });
        set_key(data, key, updated);
    }
}

fn update_objects_tree(
    container: &Value,
    is_page: bool,
    f: &mut impl FnMut(&Value, &Value) -> Option<Value>,
) -> Value {
    let Some(objects) = container.get_kw("objects").cloned() else {
        return container.clone();
    };
    if objects.as_map().is_none() {
        return container.clone();
    }
    let root = if is_page {
        Some(Uuid::nil())
    } else {
        container
            .get_kw("main-instance-id")
            .and_then(Value::as_uuid)
    };
    let Some(root) = root else {
        return container.clone();
    };
    let mut objects = objects;
    let mut visited = std::collections::BTreeSet::new();
    walk_shapes(container, &mut objects, root, f, &mut visited);
    with_key(container, "objects", objects)
}

fn walk_shapes(
    container: &Value,
    objects: &mut Value,
    id: Uuid,
    f: &mut impl FnMut(&Value, &Value) -> Option<Value>,
    visited: &mut std::collections::BTreeSet<Uuid>,
) {
    if !visited.insert(id) {
        return;
    }
    let Some(shape) = objects.get(&Value::Uuid(id)).cloned() else {
        return;
    };
    if let Some(updated) = f(&shape, container) {
        if let Some(map) = map_mut(objects) {
            map.insert(Value::Uuid(id), updated);
        }
    }
    for child in shape
        .get_kw("shapes")
        .and_then(Value::items)
        .unwrap_or_default()
    {
        if let Some(child_id) = child.as_uuid() {
            walk_shapes(container, objects, child_id, f, visited);
        }
    }
}

fn map_mut(value: &mut Value) -> Option<&mut Map> {
    match value {
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => Some(map),
        _ => None,
    }
}

/// 0019 and 0022: swapped subcopy heads without a swap slot get one that
/// points at the near match.
fn fix_missing_swap_slots(data: &mut Value, libraries: &Libraries) {
    let snapshot = data.clone();
    let file_id = data.get_kw("id").and_then(Value::as_uuid);
    update_all_shapes(data, |shape, container| {
        if !is_subcopy_head(shape) || swap_slot_of(shape).is_some() {
            return None;
        }
        if !is_swapped_subhead(&snapshot, file_id, container, shape, libraries) {
            return None;
        }
        let near = find_near_match(&snapshot, file_id, container, shape, libraries)?;
        let near_id = near.get_kw("id").and_then(Value::as_uuid)?;
        if shape.get_kw("shape-ref").and_then(Value::as_uuid) == Some(near_id) {
            return None;
        }
        Some(set_swap_slot(shape, near_id))
    });
}

fn is_swapped_subhead(
    file: &Value,
    file_id: Option<Uuid>,
    container: &Value,
    shape: &Value,
    libraries: &Libraries,
) -> bool {
    let Some(objects) = container.get_kw("objects") else {
        return false;
    };
    let Some(parent_id) = shape.get_kw("parent-id").and_then(Value::as_uuid) else {
        return false;
    };
    let Some(parent) = objects.get(&Value::Uuid(parent_id)) else {
        return false;
    };
    let Some((parent_ref, _)) =
        find_ref_shape_in(file, file_id, container, parent, true, false, libraries)
    else {
        return false;
    };
    let Some(shape_ref) = shape.get_kw("shape-ref").and_then(Value::as_uuid) else {
        return false;
    };
    !parent_ref
        .get_kw("shapes")
        .and_then(Value::items)
        .unwrap_or_default()
        .iter()
        .any(|child| child.as_uuid() == Some(shape_ref))
}

fn find_near_match(
    file: &Value,
    file_id: Option<Uuid>,
    container: &Value,
    shape: &Value,
    libraries: &Libraries,
) -> Option<Value> {
    let objects = container.get_kw("objects")?;
    let parent_id = shape.get_kw("parent-id").and_then(Value::as_uuid)?;
    let parent = objects.get(&Value::Uuid(parent_id))?;
    let (parent_ref, ref_objects) =
        find_ref_shape_in(file, file_id, container, parent, true, false, libraries)?;
    let shape_id = shape.get_kw("id").and_then(Value::as_uuid)?;
    let index = parent
        .get_kw("shapes")
        .and_then(Value::items)?
        .iter()
        .position(|child| child.as_uuid() == Some(shape_id))?;
    let near_id = parent_ref
        .get_kw("shapes")
        .and_then(Value::items)?
        .get(index)
        .and_then(|child| child.as_uuid())?;
    ref_objects.get(&Value::Uuid(near_id)).cloned()
}

fn set_swap_slot(shape: &Value, slot: Uuid) -> Value {
    let group = Value::kw(format!("swap-slot-{slot}"));
    let updated = match shape.get_kw("touched") {
        Some(Value::Set(set)) => {
            let mut out = set.clone();
            out.insert(group);
            Value::Set(out)
        }
        Some(Value::OrderedSet(set)) => {
            let mut out = set.clone();
            out.insert(group);
            Value::OrderedSet(out)
        }
        Some(Value::List(items)) => {
            let mut out = items.clone();
            out.push(group);
            Value::List(out)
        }
        Some(Value::Array(items)) => {
            let mut out = items.clone();
            out.push(group);
            Value::Array(out)
        }
        _ => Value::Set(Set::from_iter([group])),
    };
    with_key(shape, "touched", updated)
}

/// 0010: a swap slot that no longer resolves through the component reference
/// chain would prevent the copy from syncing, so drop it.
fn fix_swap_slots_pointing_non_existent_shapes(
    data: &mut Value,
    libraries: &Libraries,
) -> Result<(), Cause> {
    let snapshot = data.clone();
    let file_id = data.get_kw("id").and_then(Value::as_uuid);
    update_pages(data, |page| {
        update_objects(page, |shape| {
            if swap_slot_of(shape).is_none() {
                return Ok(shape.clone());
            }
            if find_ref_id_for_swapped(&snapshot, file_id, page, shape, libraries).is_some() {
                Ok(shape.clone())
            } else {
                Ok(remove_swap_slot(shape))
            }
        })
    })
}

fn find_ref_id_for_swapped(
    file: &Value,
    file_id: Option<Uuid>,
    container: &Value,
    shape: &Value,
    libraries: &Libraries,
) -> Option<Uuid> {
    let swap_slot = swap_slot_of(shape)?;
    let objects = container.get_kw("objects")?;
    let parent_id = shape.get_kw("parent-id").and_then(Value::as_uuid)?;
    let parent = objects.get(&Value::Uuid(parent_id))?;
    let parent_head = head_shape(objects, parent)?;
    let (parent_ref, ref_objects) = find_ref_shape_in(
        file,
        file_id,
        container,
        parent_head,
        true,
        false,
        libraries,
    )?;
    let ref_container = Value::map([(Value::kw("objects"), ref_objects)]);
    find_next_related_swap_shape_id(
        file,
        file_id,
        &ref_container,
        &parent_ref,
        swap_slot,
        &mut std::collections::BTreeSet::new(),
        libraries,
    )
}

fn find_next_related_swap_shape_id(
    file: &Value,
    file_id: Option<Uuid>,
    container: &Value,
    parent: &Value,
    swap_slot: Uuid,
    visited: &mut std::collections::BTreeSet<Uuid>,
    libraries: &Libraries,
) -> Option<Uuid> {
    let parent_id = parent.get_kw("id").and_then(Value::as_uuid)?;
    if !visited.insert(parent_id) {
        return None;
    }
    let objects = container.get_kw("objects")?;
    if let Some(found) = find_descendant_where(objects, parent_id, |shape| {
        shape.get_kw("id").and_then(Value::as_uuid) == Some(swap_slot)
    }) {
        return found.get_kw("id").and_then(Value::as_uuid);
    }

    let (parent_ref, ref_objects) =
        find_ref_shape_in(file, file_id, container, parent, true, false, libraries)?;
    let ref_container = Value::map([(Value::kw("objects"), ref_objects)]);
    let next_id = find_next_related_swap_shape_id(
        file,
        file_id,
        &ref_container,
        &parent_ref,
        swap_slot,
        visited,
        libraries,
    )?;
    find_descendant_where(objects, parent_id, |shape| {
        shape.get_kw("shape-ref").and_then(Value::as_uuid) == Some(next_id)
    })
    .and_then(|shape| shape.get_kw("id").and_then(Value::as_uuid))
}

/// 0020 and 0022: keep subcopy heads pointing at the component of their ref
/// shape. Repeats because a fix inside a main copy must reach outer copies.
fn sync_component_ids(data: &mut Value, libraries: &Libraries) {
    for _ in 0..=20 {
        let before = data.clone();
        let snapshot = data.clone();
        let file_id = data.get_kw("id").and_then(Value::as_uuid);
        update_all_shapes(data, |shape, container| {
            if !is_subcopy_head(shape) || swap_slot_of(shape).is_some() {
                return None;
            }
            let (ref_shape, _) =
                find_ref_shape_in(&snapshot, file_id, container, shape, true, false, libraries)?;
            let cid = shape.get_kw("component-id").and_then(Value::as_uuid);
            let cid_ref = ref_shape.get_kw("component-id").and_then(Value::as_uuid);
            let cf = shape.get_kw("component-file").and_then(Value::as_uuid);
            let cf_ref = ref_shape.get_kw("component-file").and_then(Value::as_uuid);
            if cid == cid_ref && cf == cf_ref {
                return None;
            }
            let mut out = shape.clone();
            if let Some(id) = cid_ref {
                set_key(&mut out, "component-id", Value::Uuid(id));
            } else {
                remove_key(&mut out, "component-id");
            }
            if let Some(id) = cf_ref {
                set_key(&mut out, "component-file", Value::Uuid(id));
            } else {
                remove_key(&mut out, "component-file");
            }
            Some(out)
        });
        if *data == before {
            break;
        }
    }
}

/// 0022: explicit `:component-root false` is the same as absent.
fn normalize_component_root(data: &mut Value) {
    update_all_shapes(data, |shape, _container| {
        if !matches!(shape.get_kw("component-root"), Some(Value::Bool(false))) {
            return None;
        }
        let mut out = shape.clone();
        remove_key(&mut out, "component-root");
        Some(out)
    });
}

/// legacy-48: only subcopy heads keep swap-slot touched groups.
fn drop_orphan_swap_slot(shape: &Value) -> Value {
    if !has_valid_swap_slot(shape) || is_subcopy_head(shape) {
        return shape.clone();
    }
    let Some(touched) = shape.get_kw("touched") else {
        return shape.clone();
    };
    let Some(filtered) = filter_sequence(touched, |item| {
        !item
            .as_keyword()
            .is_some_and(|name| name.starts_with("swap-slot-"))
    }) else {
        return shape.clone();
    };
    let mut out = shape.clone();
    set_key(&mut out, "touched", filtered);
    out
}

fn has_valid_swap_slot(shape: &Value) -> bool {
    let Some(touched) = shape.get_kw("touched").and_then(Value::items) else {
        return false;
    };
    touched.iter().any(|item| {
        item.as_keyword().is_some_and(|name| {
            name.strip_prefix("swap-slot-")
                .is_some_and(|id| Uuid::parse_str(id).is_ok())
        })
    })
}

fn is_subcopy_head(shape: &Value) -> bool {
    shape
        .get_kw("component-id")
        .is_some_and(|value| !value.is_nil())
        && shape.get_kw("component-root").is_none_or(Value::is_nil)
        && shape
            .get_kw("shape-ref")
            .is_some_and(|value| !value.is_nil())
}

/// legacy-55: page options moved to the page level.
fn move_page_options(page: &Value) -> Value {
    let Some(options) = page.get_kw("options").and_then(Value::as_map) else {
        return page.clone();
    };
    let mut out = page.clone();
    for (option, target) in [
        ("saved-grids", "default-grids"),
        ("background", "background"),
        ("guides", "guides"),
        ("comment-threads-position", "comment-thread-positions"),
    ] {
        if let Some(value) = options.get_kw(option).filter(|value| !value.is_nil()) {
            if out.get_kw(target).is_none() {
                set_key(&mut out, target, value.clone());
            }
        }
    }
    if let Some(flows) = options.get_kw("flows").filter(|value| !value.is_nil()) {
        let needs_index = out.get_kw("flows").is_none_or(|value| !value.is_map());
        if needs_index {
            set_key(&mut out, "flows", index_by_id(flows));
        }
    }
    out
}

fn index_by_id(value: &Value) -> Value {
    let Some(items) = value.items() else {
        return Value::Map(Map::new());
    };
    let mut out = Map::new();
    for item in items {
        if let Some(id) = item.get_kw("id") {
            out.insert(id.clone(), (*item).clone());
        }
    }
    Value::Map(out)
}

/// legacy-56: filter invalid fills and drop a nil shape-ref.
fn fix_legacy_fills_and_refs(shape: &Value) -> Value {
    let mut out = shape.clone();
    if let Some(fills) = shape.get_kw("fills") {
        let filtered =
            filter_sequence(fills, valid_fill).unwrap_or_else(|| Value::Array(Vec::new()));
        set_key(&mut out, "fills", filtered);
    }
    if shape.get_kw("shape-ref").is_some_and(Value::is_nil) {
        remove_key(&mut out, "shape-ref");
    }
    if shape.get_kw("type").and_then(Value::as_keyword) == Some("text") {
        if let Some(content) = shape.get_kw("content") {
            let updated = postwalk(content, &mut |item| {
                if is_text_content_node(item) {
                    filter_node_fills(item)
                } else {
                    item.clone()
                }
            });
            set_key(&mut out, "content", updated);
        }
    }
    out
}

fn filter_node_fills(node: &Value) -> Value {
    let Some(fills) = node.get_kw("fills") else {
        return node.clone();
    };
    let mut out = node.clone();
    let filtered = filter_sequence(fills, valid_fill).unwrap_or_else(|| Value::Array(Vec::new()));
    set_key(&mut out, "fills", filtered);
    out
}

/// legacy-57: normalize page lists and legacy comment positions.
fn remove_nil_pages(data: &mut Value) {
    if let Some(pages) = data.get_kw("pages").cloned() {
        if let Some(filtered) = filter_sequence(&pages, |page| !page.is_nil()) {
            set_key(data, "pages", filtered);
        }
    }
    let Some(pages_index) = data.get_kw("pages-index").cloned() else {
        return;
    };
    let Some(map) = pages_index.as_map() else {
        return;
    };
    let mut out = map.clone();
    out.remove(&Value::Nil);
    set_key(data, "pages-index", rebuild_like(&pages_index, out));
}

fn fix_comment_thread_positions(page: &Value) -> Value {
    let Some(positions) = page.get_kw("comment-thread-positions") else {
        return page.clone();
    };
    if !positions.is_map() {
        return page.clone();
    }
    let updated = map_values_infallible(positions, |entry| {
        let mut out = entry.clone();
        let position = normalize_comment_position(entry.get_kw("position"));
        set_key(&mut out, "position", position);
        out
    });
    let mut out = page.clone();
    set_key(&mut out, "comment-thread-positions", updated);
    out
}

fn normalize_comment_position(position: Option<&Value>) -> Value {
    let Some(position) = position else {
        return empty_point();
    };
    if position.tag() == Some("point") {
        return position.clone();
    }
    let Some(map) = position.as_map() else {
        return empty_point();
    };
    let Some(x) = map.get_kw("x").filter(|value| is_safe_number(value)) else {
        return empty_point();
    };
    let Some(y) = map.get_kw("y").filter(|value| is_safe_number(value)) else {
        return empty_point();
    };
    Value::tagged(
        "point",
        Value::map([(Value::kw("x"), x.clone()), (Value::kw("y"), y.clone())]),
    )
}

fn empty_point() -> Value {
    Value::tagged(
        "point",
        Value::map([
            (Value::kw("x"), Value::Integer(0)),
            (Value::kw("y"), Value::Integer(0)),
        ]),
    )
}

/// 0016: restore text leaf fills from matching position data.
fn copy_text_fills(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("text") {
        return shape.clone();
    }
    let Some(content) = shape.get_kw("content") else {
        return shape.clone();
    };
    let Some(position_data) = shape.get_kw("position-data").and_then(Value::items) else {
        return shape.clone();
    };
    let mut text_nodes = Vec::new();
    collect_text_leaves(content, &mut text_nodes);
    if text_nodes.is_empty()
        || text_nodes.len() != position_data.len()
        || !text_nodes.iter().all(|node| fills_empty(node))
        || !position_data.iter().all(|item| {
            item.get_kw("fills")
                .is_some_and(|fills| !fills_empty_value(fills))
        })
    {
        return shape.clone();
    }

    let mut index = 0;
    let updated = postwalk(content, &mut |item| {
        if !is_text_leaf(item) {
            return item.clone();
        }
        let mut node = item.clone();
        if let Some(fills) = position_data
            .get(index)
            .and_then(|entry| entry.get_kw("fills"))
        {
            set_key(&mut node, "fills", fills.clone());
        }
        index += 1;
        node
    });
    let mut out = shape.clone();
    set_key(&mut out, "content", updated);
    out
}

fn collect_text_leaves<'a>(node: &'a Value, out: &mut Vec<&'a Value>) {
    if is_text_leaf(node) {
        out.push(node);
        return;
    }
    let Some(children) = node.get_kw("children").and_then(Value::items) else {
        return;
    };
    for child in children {
        collect_text_leaves(child, out);
    }
}

fn is_text_leaf(node: &Value) -> bool {
    node.get_kw("type").is_none_or(Value::is_nil)
        && node.get_kw("text").and_then(Value::as_str).is_some()
}

fn fills_empty(node: &Value) -> bool {
    node.get_kw("fills").is_none_or(fills_empty_value)
}

fn fills_empty_value(fills: &Value) -> bool {
    fills.is_nil()
        || fills.items().is_some_and(|items| items.is_empty())
        || fills.as_map().is_some_and(Map::is_empty)
}

/// 0027: derive the legacy tokens status from the active tokens library data.
fn separate_tokens_status(data: &mut Value) {
    let Some(tokens_lib) = data.get_kw("tokens-lib").cloned() else {
        return;
    };
    let active_paths: std::collections::BTreeSet<String> = tokens_lib
        .get_kw("active-themes")
        .and_then(Value::items)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let mut active_theme_ids = std::collections::BTreeSet::new();
    let mut active_set_names = std::collections::BTreeSet::new();
    let themes = tokens_lib.get_kw("themes");
    for path in &active_paths {
        let Some(theme) = themes.and_then(|themes| theme_by_path(themes, path)) else {
            continue;
        };
        if let Some(id) = theme
            .get_kw("id")
            .and_then(Value::as_uuid)
            .filter(|id| !id.is_nil())
        {
            active_theme_ids.insert(id);
        }
        if let Some(sets) = theme.get_kw("sets").and_then(Value::items) {
            for name in sets.iter().filter_map(|value| value.as_str()) {
                active_set_names.insert(name.to_owned());
            }
        }
    }
    let mut set_ids = std::collections::BTreeMap::new();
    collect_token_set_ids(tokens_lib.get_kw("sets"), &mut set_ids);
    let active_set_ids: std::collections::BTreeSet<Uuid> = active_set_names
        .iter()
        .filter_map(|name| set_ids.get(name).copied())
        .collect();
    let status = Value::tagged(
        "penpot/tokens-status/v1",
        Value::List(vec![Value::map([
            (
                Value::kw("active-theme-ids"),
                Value::Set(Set::from_iter(
                    active_theme_ids.into_iter().map(Value::Uuid),
                )),
            ),
            (
                Value::kw("active-set-ids"),
                Value::Set(Set::from_iter(active_set_ids.into_iter().map(Value::Uuid))),
            ),
        ])]),
    );
    set_key(data, "tokens-status", status);
}

fn theme_by_path<'a>(themes: &'a Value, path: &str) -> Option<&'a Value> {
    let mut parts = path
        .split('/')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let name = parts.pop()?;
    let group = parts.join("/");
    themes
        .get(&Value::str(group))
        .and_then(|group| group.get(&Value::str(name)))
}

fn collect_token_set_ids(
    value: Option<&Value>,
    ids: &mut std::collections::BTreeMap<String, Uuid>,
) {
    let Some(value) = value else {
        return;
    };
    if let Value::Tagged { rep, .. } = value {
        collect_token_set_ids(Some(rep), ids);
        return;
    }
    if let Some(map) = value.as_map() {
        if map.get_kw("tokens").is_some() {
            if let (Some(name), Some(id)) = (
                map.get_kw("name").and_then(Value::as_str),
                map.get_kw("id").and_then(Value::as_uuid),
            ) {
                ids.insert(name.to_owned(), id);
            }
        }
        for (_, item) in map.iter() {
            collect_token_set_ids(Some(item), ids);
        }
    } else if let Some(items) = value.items() {
        for item in items {
            collect_token_set_ids(Some(item), ids);
        }
    }
}

/// 0014: `ctob/fix-duplicate-token-set-ids`; the first occurrence of an id
/// wins and every later set with the same id gets a fresh one.
fn dedupe_token_set_ids(tokens_lib: &Value) -> Value {
    let Some(sets) = tokens_lib_sets(tokens_lib) else {
        return tokens_lib.clone();
    };
    let mut seen = std::collections::BTreeSet::new();
    let updated = dedupe_set_node(&sets, &mut seen);
    tokens_lib_with_sets(tokens_lib, updated)
}

fn tokens_lib_sets(tokens_lib: &Value) -> Option<Value> {
    match tokens_lib {
        Value::Tagged { rep, .. } => match &**rep {
            Value::List(items) | Value::Array(items) => items.first().cloned(),
            Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
                map.get_kw("sets").cloned()
            }
            _ => None,
        },
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            map.get_kw("sets").cloned()
        }
        _ => None,
    }
}

fn tokens_lib_with_sets(tokens_lib: &Value, sets: Value) -> Value {
    match tokens_lib {
        Value::Tagged { tag, rep } => match &**rep {
            Value::List(items) => {
                let mut items = items.clone();
                if items.is_empty() {
                    return tokens_lib.clone();
                }
                items[0] = sets;
                Value::tagged(tag.clone(), Value::List(items))
            }
            Value::Array(items) => {
                let mut items = items.clone();
                if items.is_empty() {
                    return tokens_lib.clone();
                }
                items[0] = sets;
                Value::tagged(tag.clone(), Value::Array(items))
            }
            Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
                let mut map = map.clone();
                map.insert(Value::kw("sets"), sets);
                Value::tagged(tag.clone(), rebuild_like(rep, map))
            }
            _ => tokens_lib.clone(),
        },
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            let mut map = map.clone();
            map.insert(Value::kw("sets"), sets);
            rebuild_like(tokens_lib, map)
        }
        _ => tokens_lib.clone(),
    }
}

fn dedupe_set_node(value: &Value, seen: &mut std::collections::BTreeSet<Option<Uuid>>) -> Value {
    if is_token_set_node(value) {
        let id = token_set_attrs(value)
            .and_then(|map| map.get_kw("id"))
            .and_then(Value::as_uuid);
        if seen.insert(id) {
            return value.clone();
        }
        let mut fresh = Uuid::new_v4();
        while seen.contains(&Some(fresh)) {
            fresh = Uuid::new_v4();
        }
        seen.insert(Some(fresh));
        return replace_token_set_id(value, fresh);
    }
    match value {
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            let mut out = Map::new();
            for (key, item) in map.iter() {
                out.insert(key.clone(), dedupe_set_node(item, seen));
            }
            rebuild_like(value, out)
        }
        Value::Tagged { tag, rep } => {
            let inner = dedupe_set_node(rep, seen);
            Value::tagged(tag.clone(), inner)
        }
        _ => value.clone(),
    }
}

fn is_token_set_node(value: &Value) -> bool {
    token_set_attrs(value).is_some()
}

fn token_set_attrs(value: &Value) -> Option<&Map> {
    let map = match value {
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => map,
        Value::Tagged { rep, .. } => match &**rep {
            Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => map,
            Value::List(items) | Value::Array(items) => match items.first() {
                Some(Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map)) => map,
                _ => return None,
            },
            _ => return None,
        },
        _ => return None,
    };
    map.get_kw("tokens").map(|_| map)
}

fn replace_token_set_id(value: &Value, id: Uuid) -> Value {
    let mut out = value.clone();
    if let Some(map) = token_set_attrs_mut(&mut out) {
        map.insert(Value::kw("id"), Value::Uuid(id));
    }
    out
}

fn token_set_attrs_mut(value: &mut Value) -> Option<&mut Map> {
    match value {
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => Some(map),
        Value::Tagged { rep, .. } => match &mut **rep {
            Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => Some(map),
            Value::List(items) | Value::Array(items) => match items.first_mut() {
                Some(Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map)) => {
                    Some(map)
                }
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// legacy-11: a frame only names children that still exist.
fn drop_missing_frame_children(shape: &Value, objects: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("frame") {
        return shape.clone();
    }
    let Some(shapes) = shape.get_kw("shapes") else {
        return shape.clone();
    };
    let Some(filtered) = filter_sequence(shapes, |child| {
        child
            .as_uuid()
            .is_some_and(|id| objects.get(&Value::Uuid(id)).is_some())
    }) else {
        return shape.clone();
    };
    let mut out = shape.clone();
    set_key(&mut out, "shapes", filtered);
    out
}

/// legacy-18: old position data broke text positioning.
fn drop_text_position_data(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("text") {
        return shape.clone();
    }
    let mut out = shape.clone();
    remove_key(&mut out, "position-data");
    out
}

/// legacy-25: normalize non-root selrects through `make-rect`.
fn normalize_shape_selrect(shape: &Value) -> Value {
    let is_root = shape.get_kw("type").and_then(Value::as_keyword) == Some("frame")
        && shape.get_kw("id").and_then(Value::as_uuid) == Some(Uuid::nil());
    if is_root {
        return shape.clone();
    }
    let selrect = shape
        .get_kw("selrect")
        .map_or_else(|| make_shape_rect(0.0, 0.0, 0.01, 0.01), rect_from_value);
    let mut out = shape.clone();
    set_key(&mut out, "selrect", selrect);
    out
}

/// `0003-fix-root-shape`: rebuild the root shape with `setup-shape` defaults.
fn fix_root_shape(shape: &Value) -> Value {
    if shape.get_kw("id").and_then(Value::as_uuid) != Some(Uuid::nil()) {
        return shape.clone();
    }
    let kind = shape
        .get_kw("type")
        .and_then(Value::as_keyword)
        .unwrap_or("frame")
        .to_owned();

    let mut out = drop_nil_entries(shape);
    apply_root_defaults(&mut out, &kind);
    set_key(&mut out, "parent-id", Value::Uuid(Uuid::nil()));
    set_key(&mut out, "frame-id", Value::Uuid(Uuid::nil()));
    remove_key(&mut out, "selrect");
    remove_key(&mut out, "points");

    if out.get_kw("transform").is_none_or(Value::is_nil) {
        set_key(&mut out, "transform", identity_matrix());
    }
    if out.get_kw("transform-inverse").is_none_or(Value::is_nil) {
        set_key(&mut out, "transform-inverse", identity_matrix());
    }

    let selrect = root_selrect(&out);
    let points = root_points(&selrect, out.get_kw("transform"), &kind);
    set_key(&mut out, "selrect", selrect.clone());
    set_key(&mut out, "points", Value::Array(points));
    apply_root_proportions(&mut out, &kind, &selrect);
    out
}

fn apply_root_defaults(shape: &mut Value, kind: &str) {
    match kind {
        "frame" => {
            set_default(
                shape,
                "fills",
                Value::Array(vec![Value::map([
                    (Value::kw("fill-color"), Value::str("#FFFFFF")),
                    (Value::kw("fill-opacity"), Value::Integer(1)),
                ])]),
            );
            set_default(shape, "strokes", Value::Array(Vec::new()));
            set_default(shape, "name", Value::str("Board"));
            set_default(shape, "shapes", Value::Array(Vec::new()));
            set_default(shape, "hide-fill-on-export", Value::Bool(false));
            for key in ["r1", "r2", "r3", "r4"] {
                set_default(shape, key, Value::Integer(0));
            }
        }
        "rect" => {
            set_default(
                shape,
                "fills",
                Value::Array(vec![Value::map([
                    (Value::kw("fill-color"), Value::str("#B1B2B5")),
                    (Value::kw("fill-opacity"), Value::Integer(1)),
                ])]),
            );
            set_default(shape, "strokes", Value::Array(Vec::new()));
            set_default(shape, "name", Value::str("Rectangle"));
            for key in ["r1", "r2", "r3", "r4"] {
                set_default(shape, key, Value::Integer(0));
            }
        }
        "circle" => {
            set_default(
                shape,
                "fills",
                Value::Array(vec![Value::map([
                    (Value::kw("fill-color"), Value::str("#B1B2B5")),
                    (Value::kw("fill-opacity"), Value::Integer(1)),
                ])]),
            );
            set_default(shape, "strokes", Value::Array(Vec::new()));
            set_default(shape, "name", Value::str("Ellipse"));
        }
        "group" => {
            set_default(shape, "fills", Value::Array(Vec::new()));
            set_default(shape, "strokes", Value::Array(Vec::new()));
            set_default(shape, "shapes", Value::Array(Vec::new()));
            set_default(shape, "name", Value::str("Group"));
        }
        "bool" => {
            set_default(shape, "fills", Value::Array(Vec::new()));
            set_default(shape, "strokes", Value::Array(Vec::new()));
            set_default(shape, "shapes", Value::Array(Vec::new()));
            set_default(shape, "name", Value::str("Bool"));
        }
        "text" => set_default(shape, "name", Value::str("Text")),
        "path" => {
            set_default(shape, "fills", Value::Array(Vec::new()));
            set_default(
                shape,
                "strokes",
                Value::Array(vec![Value::map([
                    (Value::kw("stroke-style"), Value::kw("solid")),
                    (Value::kw("stroke-alignment"), Value::kw("center")),
                    (Value::kw("stroke-width"), Value::Integer(1)),
                    (Value::kw("stroke-color"), Value::str("#000000")),
                    (Value::kw("stroke-opacity"), Value::Integer(1)),
                ])]),
            );
            set_default(shape, "name", Value::str("Path"));
        }
        "svg-raw" => {
            set_default(shape, "fills", Value::Array(Vec::new()));
            set_default(shape, "strokes", Value::Array(Vec::new()));
        }
        "image" => {
            set_default(shape, "fills", Value::Array(Vec::new()));
            set_default(shape, "strokes", Value::Array(Vec::new()));
            for key in ["r1", "r2", "r3", "r4"] {
                set_default(shape, key, Value::Integer(0));
            }
        }
        _ => set_default(shape, "name", Value::str(kind)),
    }

    if shape.get_kw("rotation").is_none_or(Value::is_nil) {
        set_key(shape, "rotation", Value::Integer(0));
    }
    if matches!(kind, "path" | "bool") {
        return;
    }
    for (key, value) in [
        ("x", Value::Integer(0)),
        ("y", Value::Integer(0)),
        ("width", Value::Double(0.01)),
        ("height", Value::Double(0.01)),
    ] {
        set_default(shape, key, value);
    }
}

fn set_default(shape: &mut Value, key: &str, value: Value) {
    if shape.get_kw(key).is_none_or(Value::is_nil) {
        set_key(shape, key, value);
    }
}

fn root_selrect(shape: &Value) -> Value {
    let geometry = ["x", "y", "width", "height"].map(|key| {
        shape
            .get_kw(key)
            .and_then(number_as_f64)
            .filter(|value| value.is_finite())
    });
    let [Some(x), Some(y), Some(width), Some(height)] = geometry else {
        return make_shape_rect(0.0, 0.0, 0.01, 0.01);
    };
    make_shape_rect(x, y, width, height)
}

fn make_shape_rect(x: f64, y: f64, width: f64, height: f64) -> Value {
    make_rect(x, y, width.max(0.01), height.max(0.01))
}

fn root_points(selrect: &Value, transform: Option<&Value>, kind: &str) -> Vec<Value> {
    let x = selrect.get_kw("x").and_then(number_as_f64).unwrap_or(0.0);
    let y = selrect.get_kw("y").and_then(number_as_f64).unwrap_or(0.0);
    let width = selrect
        .get_kw("width")
        .and_then(number_as_f64)
        .unwrap_or(0.01)
        .max(0.01);
    let height = selrect
        .get_kw("height")
        .and_then(number_as_f64)
        .unwrap_or(0.01)
        .max(0.01);
    let corners = vec![
        (x, y),
        (x + width, y),
        (x + width, y + height),
        (x, y + height),
    ];
    let matrix = if matches!(kind, "path" | "bool") {
        None
    } else {
        transform.and_then(matrix_components)
    };
    let center = (x + width / 2.0, y + height / 2.0);
    corners
        .into_iter()
        .map(|(point_x, point_y)| {
            let (point_x, point_y) = matrix.map_or((point_x, point_y), |[a, b, c, d, e, f]| {
                let dx = point_x - center.0;
                let dy = point_y - center.1;
                (
                    a * dx + c * dy + e + center.0,
                    b * dx + d * dy + f + center.1,
                )
            });
            Value::map([
                (Value::kw("x"), Value::Double(point_x)),
                (Value::kw("y"), Value::Double(point_y)),
            ])
        })
        .collect()
}

fn matrix_components(value: &Value) -> Option<[f64; 6]> {
    let map = value.as_map()?;
    Some([
        map.get_kw("a")?.as_f64()?,
        map.get_kw("b")?.as_f64()?,
        map.get_kw("c")?.as_f64()?,
        map.get_kw("d")?.as_f64()?,
        map.get_kw("e")?.as_f64()?,
        map.get_kw("f")?.as_f64()?,
    ])
}

fn apply_root_proportions(shape: &mut Value, kind: &str, selrect: &Value) {
    if kind == "text" {
        return;
    }
    let size = selrect.get_kw("width").and_then(number_as_f64).zip(
        selrect
            .get_kw("height")
            .and_then(number_as_f64)
            .filter(|height| *height != 0.0),
    );
    let image_size = shape
        .get_kw("metadata")
        .and_then(Value::as_map)
        .and_then(|metadata| {
            metadata
                .get_kw("width")
                .and_then(number_as_f64)
                .zip(metadata.get_kw("height").and_then(number_as_f64))
        });
    let all_image_fills = shape
        .get_kw("fills")
        .and_then(Value::items)
        .is_some_and(|fills| {
            !fills.is_empty()
                && fills
                    .iter()
                    .all(|fill| fill.get_kw("fill-image").is_some_and(|item| !item.is_nil()))
        });
    let proportional = match kind {
        "image" => image_size,
        "svg-raw" => size,
        _ if all_image_fills => size,
        _ => None,
    };
    if let Some((width, height)) = proportional.filter(|(_, height)| *height != 0.0) {
        set_key(shape, "proportion", Value::Double(width / height));
        set_key(shape, "proportion-lock", Value::Bool(true));
    } else {
        set_key(shape, "proportion", Value::Double(1.0));
        set_key(shape, "proportion-lock", Value::Bool(false));
    }
}

/// legacy-12: `:auto` grid size became the absence of a size.
fn fix_saved_grids(page: &Value) -> Value {
    let Some(options) = page.get_kw("options") else {
        return page.clone();
    };
    let Some(grids) = options.get_kw("saved-grids") else {
        return page.clone();
    };
    let Ok(updated) = map_values(grids, |grid| {
        let is_auto = grid.get_kw("size").and_then(Value::as_keyword) == Some("auto");
        if !is_auto {
            return Ok(grid.clone());
        }
        let mut out = grid.clone();
        set_key(&mut out, "size", Value::Nil);
        Ok(out)
    }) else {
        return page.clone();
    };
    let mut out_options = options.clone();
    set_key(&mut out_options, "saved-grids", updated);
    let mut out = page.clone();
    set_key(&mut out, "options", out_options);
    out
}

/// legacy-13: images gained explicit corner radii.
fn add_image_radius(shape: &Value) -> Value {
    if shape.get_kw("type").and_then(Value::as_keyword) != Some("image") {
        return shape.clone();
    }
    if shape.get_kw("rx").is_some() || shape.get_kw("r1").is_some() {
        return shape.clone();
    }
    let mut out = shape.clone();
    set_key(&mut out, "rx", Value::Integer(0));
    set_key(&mut out, "ry", Value::Integer(0));
    out
}

/// legacy-52: the `:no-wrap` keyword was renamed.
fn rename_wrap_type(shape: &Value) -> Value {
    let is_no_wrap =
        shape.get_kw("layout-wrap-type").and_then(Value::as_keyword) == Some("no-wrap");
    if !is_no_wrap {
        return shape.clone();
    }
    let mut out = shape.clone();
    set_key(&mut out, "layout-wrap-type", Value::kw("nowrap"));
    out
}

/// 0024b: the cap style moved from the shape into its first stroke.
fn fix_stroke_caps(shape: &Value) -> Value {
    let cap_start = cap_keyword(shape.get_kw("stroke-cap-start"));
    let cap_end = cap_keyword(shape.get_kw("stroke-cap-end"));
    if cap_start.is_none() && cap_end.is_none() {
        return shape.clone();
    }
    let mut out = shape.clone();
    remove_key(&mut out, "stroke-cap-start");
    remove_key(&mut out, "stroke-cap-end");
    let Some(strokes) = out.get_kw("strokes").cloned() else {
        return out;
    };
    let Some(updated) = map_sequence(&strokes, |stroke| {
        let mut stroke = stroke.clone();
        for attr in ["stroke-cap-start", "stroke-cap-end"] {
            if let Some(Value::Str(text)) = stroke.get_kw(attr).cloned() {
                set_key(&mut stroke, attr, Value::kw(text));
            }
        }
        stroke
    }) else {
        return out;
    };
    let updated = match updated {
        Value::List(items) if !items.is_empty() => Value::List(first_stroke_caps(
            &items,
            cap_start.as_deref(),
            cap_end.as_deref(),
        )),
        Value::Array(items) if !items.is_empty() => Value::Array(first_stroke_caps(
            &items,
            cap_start.as_deref(),
            cap_end.as_deref(),
        )),
        other => other,
    };
    set_key(&mut out, "strokes", updated);
    out
}

fn first_stroke_caps(items: &[Value], start: Option<&str>, end: Option<&str>) -> Vec<Value> {
    let mut items = items.to_vec();
    if let Some(start) = start {
        set_key(&mut items[0], "stroke-cap-start", Value::kw(start));
    }
    if let Some(end) = end {
        set_key(&mut items[0], "stroke-cap-end", Value::kw(end));
    }
    items
}

fn cap_keyword(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::Str(text) | Value::Keyword(text)) => Some(text.clone()),
        _ => None,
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
    let replacement = match shape.get_kw("layout-flex-dir").and_then(Value::as_keyword) {
        Some("reverse-row") => Some("row-reverse"),
        Some("reverse-column") => Some("column-reverse"),
        _ => None,
    };
    let Some(replacement) = replacement else {
        return shape.clone();
    };
    let mut out = shape.clone();
    set_key(&mut out, "layout-flex-dir", Value::kw(replacement));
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
    update_container_maps(data, move |container| update_objects(container, f))
}

/// Apply `f` to every container under `:pages-index` and `:components`.
fn update_container_maps(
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
        let updated = map_values(&containers, f)?;
        set_key(data, key, updated);
    }
    Ok(())
}

/// Apply `f` to every page.
fn update_pages(
    data: &mut Value,
    f: impl Fn(&Value) -> Result<Value, Cause> + Copy,
) -> Result<(), Cause> {
    let Some(pages) = data.get_kw("pages-index").cloned() else {
        return Ok(());
    };
    if !pages.is_map() {
        return Ok(());
    }
    let updated = map_values(&pages, f)?;
    set_key(data, "pages-index", updated);
    Ok(())
}

/// Apply `f` to every object of one container.
fn update_objects(
    container: &Value,
    f: impl Fn(&Value) -> Result<Value, Cause> + Copy,
) -> Result<Value, Cause> {
    let Some(objects) = container.get_kw("objects") else {
        return Ok(container.clone());
    };
    let updated = map_values(objects, f)?;
    let mut out = container.clone();
    set_key(&mut out, "objects", updated);
    Ok(out)
}

/// `d/without-nils` on one map level.
fn drop_nil_entries(value: &Value) -> Value {
    let Some(map) = value.as_map() else {
        return value.clone();
    };
    let mut out = Map::new();
    for (key, item) in map.iter() {
        if !item.is_nil() {
            out.insert(key.clone(), item.clone());
        }
    }
    rebuild_like(value, out)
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

fn map_values_infallible(value: &Value, mut f: impl FnMut(&Value) -> Value) -> Value {
    let Some(map) = value.as_map() else {
        return value.clone();
    };
    let mut out = Map::new();
    for (key, item) in map.iter() {
        out.insert(key.clone(), f(item));
    }
    rebuild_like(value, out)
}

/// `walk/postwalk` over maps and sequences.
fn postwalk(value: &Value, f: &mut impl FnMut(&Value) -> Value) -> Value {
    let walked = match value {
        Value::List(items) => Value::List(items.iter().map(|item| postwalk(item, f)).collect()),
        Value::Array(items) => Value::Array(items.iter().map(|item| postwalk(item, f)).collect()),
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => {
            let mut out = Map::new();
            for (key, item) in map.iter() {
                out.insert(key.clone(), postwalk(item, f));
            }
            rebuild_like(value, out)
        }
        other => other.clone(),
    };
    f(&walked)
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

fn filter_sequence(value: &Value, mut keep: impl FnMut(&Value) -> bool) -> Option<Value> {
    match value {
        Value::List(items) => Some(Value::List(
            items.iter().filter(|item| keep(item)).cloned().collect(),
        )),
        Value::Array(items) => Some(Value::Array(
            items.iter().filter(|item| keep(item)).cloned().collect(),
        )),
        _ => None,
    }
}

/// `(not (seq x))`: nil, an absent key, or an empty sequence.
fn is_empty_sequence(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Nil) => true,
        Some(value) => match value.items() {
            Some(items) => items.is_empty(),
            None => false,
        },
    }
}

fn first_sequence_item(value: &Value) -> Option<&Value> {
    match value {
        Value::List(items) | Value::Array(items) => items.first(),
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
    use transit::SegmentKind;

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
        assert_eq!(IMPLEMENTED.len(), AVAILABLE_MIGRATIONS.len());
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
    fn legacy_10_drops_the_page_root_rect() {
        let mut objects = Map::new();
        objects.insert(
            Value::Uuid(Uuid::nil()),
            Value::map([
                (Value::kw("points"), Value::Array(vec![Value::Integer(0)])),
                (Value::kw("selrect"), Value::map([])),
                (Value::kw("name"), Value::str("root")),
            ]),
        );
        objects.insert(
            Value::Uuid(Uuid::from_u128(8)),
            Value::map([(Value::kw("selrect"), Value::map([]))]),
        );
        let mut data = page_with(objects);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-10"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        let pages = data.get_kw("pages-index").expect("pages");
        let page = pages.get(&Value::Uuid(Uuid::nil())).expect("page");
        let root = page
            .get_kw("objects")
            .and_then(|objects| objects.get(&Value::Uuid(Uuid::nil())))
            .expect("root");
        assert!(root.get_kw("points").is_none());
        assert!(root.get_kw("selrect").is_none());
        assert_eq!(root.get_kw("name").and_then(Value::as_str), Some("root"));
        // Other shapes keep their rect.
        let other = page
            .get_kw("objects")
            .and_then(|objects| objects.get(&Value::Uuid(Uuid::from_u128(8))))
            .expect("other");
        assert!(other.get_kw("selrect").is_some());
    }

    #[test]
    fn legacy_12_clears_the_auto_grid_size() {
        let page = Value::map([(
            Value::kw("options"),
            Value::map([(
                Value::kw("saved-grids"),
                Value::map([
                    (
                        Value::Uuid(Uuid::from_u128(1)),
                        Value::map([
                            (Value::kw("type"), Value::kw("square")),
                            (Value::kw("size"), Value::kw("auto")),
                        ]),
                    ),
                    (
                        Value::Uuid(Uuid::from_u128(2)),
                        Value::map([(Value::kw("size"), Value::Integer(16))]),
                    ),
                ]),
            )]),
        )]);
        let page = fix_saved_grids(&page);
        let grids = page
            .get_kw("options")
            .and_then(|options| options.get_kw("saved-grids"))
            .expect("grids");
        let auto = grids
            .get(&Value::Uuid(Uuid::from_u128(1)))
            .expect("auto grid");
        assert_eq!(auto.get_kw("size"), Some(&Value::Nil));
        let fixed = grids
            .get(&Value::Uuid(Uuid::from_u128(2)))
            .expect("fixed grid");
        assert_eq!(fixed.get_kw("size").and_then(Value::as_i64), Some(16));
    }

    #[test]
    fn legacy_13_gives_images_a_zero_radius() {
        let image = Value::map([(Value::kw("type"), Value::kw("image"))]);
        let image = add_image_radius(&image);
        assert_eq!(image.get_kw("rx").and_then(Value::as_i64), Some(0));
        assert_eq!(image.get_kw("ry").and_then(Value::as_i64), Some(0));

        let with_rx = Value::map([
            (Value::kw("type"), Value::kw("image")),
            (Value::kw("rx"), Value::Integer(4)),
        ]);
        assert_eq!(add_image_radius(&with_rx), with_rx);

        let rect = Value::map([(Value::kw("type"), Value::kw("rect"))]);
        assert_eq!(add_image_radius(&rect), rect);
    }

    #[test]
    fn legacy_37_drops_only_top_level_nils() {
        let mut data = Value::map([
            (Value::kw("keep"), Value::Integer(1)),
            (Value::kw("drop"), Value::Nil),
            (
                Value::kw("nested"),
                Value::map([(Value::kw("drop"), Value::Nil)]),
            ),
        ]);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-37"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        assert!(data.get_kw("drop").is_none());
        assert_eq!(data.get_kw("keep").and_then(Value::as_i64), Some(1));
        // `d/without-nils` is shallow.
        assert!(data
            .get_kw("nested")
            .and_then(|nested| nested.get_kw("drop"))
            .is_some());
    }

    #[test]
    fn legacy_52_renames_the_wrap_type_on_pages_only() {
        let mut data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(Uuid::nil()),
                    Value::map([(
                        Value::kw("objects"),
                        Value::Map(Map::from_iter([(
                            Value::Uuid(Uuid::from_u128(3)),
                            Value::map([(Value::kw("layout-wrap-type"), Value::kw("no-wrap"))]),
                        )])),
                    )]),
                )]),
            ),
            (
                Value::kw("components"),
                Value::map([(
                    Value::Uuid(Uuid::from_u128(4)),
                    Value::map([(
                        Value::kw("objects"),
                        Value::Map(Map::from_iter([(
                            Value::Uuid(Uuid::from_u128(5)),
                            Value::map([(Value::kw("layout-wrap-type"), Value::kw("no-wrap"))]),
                        )])),
                    )]),
                )]),
            ),
        ]);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-52"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        let page_shape = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .and_then(|objects| objects.get(&Value::Uuid(Uuid::from_u128(3))))
            .expect("page shape");
        assert_eq!(
            page_shape
                .get_kw("layout-wrap-type")
                .and_then(Value::as_keyword),
            Some("nowrap")
        );
        let component_shape = data
            .get_kw("components")
            .and_then(|components| components.get(&Value::Uuid(Uuid::from_u128(4))))
            .and_then(|component| component.get_kw("objects"))
            .and_then(|objects| objects.get(&Value::Uuid(Uuid::from_u128(5))))
            .expect("component shape");
        assert_eq!(
            component_shape
                .get_kw("layout-wrap-type")
                .and_then(Value::as_keyword),
            Some("no-wrap")
        );
    }

    #[test]
    fn component_nil_values_are_dropped() {
        let mut data = Value::map([(
            Value::kw("components"),
            Value::map([(
                Value::Uuid(Uuid::from_u128(6)),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::from_u128(6))),
                    (Value::kw("objects"), Value::Nil),
                ]),
            )]),
        )]);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("0014-clear-components-nil-objects"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        let component = data
            .get_kw("components")
            .and_then(|components| components.get(&Value::Uuid(Uuid::from_u128(6))))
            .expect("component");
        assert!(component.get_kw("objects").is_none());
        assert!(component.get_kw("id").is_some());
    }

    #[test]
    fn stroke_caps_move_to_the_first_stroke() {
        let shape = Value::map([
            (Value::kw("type"), Value::kw("path")),
            (Value::kw("stroke-cap-start"), Value::str("round")),
            (Value::kw("stroke-cap-end"), Value::kw("square")),
            (
                Value::kw("strokes"),
                Value::List(vec![
                    Value::map([(Value::kw("stroke-width"), Value::Integer(2))]),
                    Value::map([(Value::kw("stroke-cap-start"), Value::str("butt"))]),
                ]),
            ),
        ]);
        let shape = fix_stroke_caps(&shape);
        assert!(shape.get_kw("stroke-cap-start").is_none());
        assert!(shape.get_kw("stroke-cap-end").is_none());
        let Some(Value::List(strokes)) = shape.get_kw("strokes") else {
            panic!("strokes")
        };
        assert_eq!(
            strokes[0]
                .get_kw("stroke-cap-start")
                .and_then(Value::as_keyword),
            Some("round")
        );
        assert_eq!(
            strokes[0]
                .get_kw("stroke-cap-end")
                .and_then(Value::as_keyword),
            Some("square")
        );
        // String caps inside other strokes become keywords, without being
        // copied over by the shape-level value.
        assert_eq!(
            strokes[1]
                .get_kw("stroke-cap-start")
                .and_then(Value::as_keyword),
            Some("butt")
        );

        let empty = Value::map([
            (Value::kw("stroke-cap-start"), Value::str("round")),
            (Value::kw("stroke-cap-end"), Value::str("round")),
            (Value::kw("strokes"), Value::List(Vec::new())),
        ]);
        let empty = fix_stroke_caps(&empty);
        assert!(empty.get_kw("stroke-cap-start").is_none());
        assert!(empty.get_kw("stroke-cap-end").is_none());
        assert_eq!(empty.get_kw("strokes"), Some(&Value::List(Vec::new())));
    }

    #[test]
    fn legacy_7_drops_interactions_to_missing_shapes() {
        let target = Uuid::from_u128(21);
        let missing = Uuid::from_u128(22);
        let mut objects = Map::new();
        objects.insert(
            Value::Uuid(Uuid::from_u128(20)),
            Value::map([(
                Value::kw("interactions"),
                Value::List(vec![
                    Value::map([(Value::kw("destination"), Value::Uuid(target))]),
                    Value::map([(Value::kw("destination"), Value::Uuid(missing))]),
                    Value::map([(Value::kw("action-type"), Value::kw("navigate"))]),
                ]),
            )]),
        );
        objects.insert(Value::Uuid(target), Value::map([]));
        let mut data = page_with(objects);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-7"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        let shape = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .and_then(|objects| objects.get(&Value::Uuid(Uuid::from_u128(20))))
            .expect("shape");
        let Some(Value::List(items)) = shape.get_kw("interactions") else {
            panic!("interactions")
        };
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].get_kw("destination").and_then(Value::as_uuid),
            Some(target)
        );
    }

    #[test]
    fn legacy_27_and_31_rename_shape_flags() {
        let shape = Value::map([
            (Value::kw("main-instance?"), Value::Bool(true)),
            (Value::kw("component-root?"), Value::Bool(false)),
            (Value::kw("remote-synced?"), Value::Bool(true)),
            (Value::kw("masked-group?"), Value::Bool(true)),
            (Value::kw("saved-component-root?"), Value::Bool(false)),
            (Value::kw("use-for-thumbnail?"), Value::Bool(true)),
        ]);
        let renamed = rename_component_flags(&shape);
        for old in [
            "main-instance?",
            "component-root?",
            "remote-synced?",
            "masked-group?",
            "saved-component-root?",
        ] {
            assert!(renamed.get_kw(old).is_none(), "{old} should be gone");
        }
        assert_eq!(
            renamed.get_kw("main-instance").and_then(|v| match v {
                Value::Bool(value) => Some(*value),
                _ => None,
            }),
            Some(true)
        );
        let renamed = rename_thumbnail_flag(&renamed);
        assert!(renamed.get_kw("use-for-thumbnail?").is_none());
        assert!(renamed.get_kw("use-for-thumbnail").is_some());
    }

    #[test]
    fn legacy_34_drops_path_and_bool_geometry() {
        let path = Value::map([
            (Value::kw("type"), Value::kw("path")),
            (Value::kw("x"), Value::Integer(1)),
            (Value::kw("y"), Value::Integer(2)),
            (Value::kw("width"), Value::Integer(3)),
            (Value::kw("height"), Value::Integer(4)),
        ]);
        let path = drop_path_geometry(&path);
        for attr in ["x", "y", "width", "height"] {
            assert!(path.get_kw(attr).is_none(), "{attr} should be gone");
        }

        let rect = Value::map([
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("x"), Value::Integer(1)),
        ]);
        assert_eq!(drop_path_geometry(&rect), rect);
    }

    #[test]
    fn legacy_36_drops_the_nil_object_key() {
        let mut objects = Map::new();
        objects.insert(Value::Nil, Value::map([]));
        objects.insert(Value::Uuid(Uuid::from_u128(30)), Value::map([]));
        let mut data = page_with(objects);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-36"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        let page = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .expect("page");
        let objects = page.get_kw("objects").expect("objects");
        assert!(objects.get(&Value::Nil).is_none());
        assert!(objects.get(&Value::Uuid(Uuid::from_u128(30))).is_some());
    }

    #[test]
    fn legacy_39_adds_empty_content_only_once() {
        let bool_shape = Value::map([(Value::kw("type"), Value::kw("bool"))]);
        let bool_shape = add_empty_content(&bool_shape);
        assert_eq!(
            bool_shape.get_kw("bool-content"),
            Some(&Value::Array(Vec::new()))
        );
        let again = add_empty_content(&bool_shape);
        assert_eq!(again, bool_shape);

        let path = Value::map([(Value::kw("type"), Value::kw("path"))]);
        let path = add_empty_content(&path);
        assert_eq!(path.get_kw("content"), Some(&Value::Array(Vec::new())));

        let rect = Value::map([(Value::kw("type"), Value::kw("rect"))]);
        assert_eq!(add_empty_content(&rect), rect);
    }

    #[test]
    fn legacy_40_recovers_a_path_hidden_in_a_frame() {
        let frame = Value::map([
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("selrect"), Value::map([])),
            (
                Value::kw("content"),
                Value::Array(vec![Value::map([(
                    Value::kw("command"),
                    Value::kw("move-to"),
                )])]),
            ),
            (Value::kw("shapes"), Value::Array(Vec::new())),
            (Value::kw("x"), Value::Integer(1)),
        ]);
        let fixed = fix_frame_with_content(&frame);
        assert_eq!(
            fixed.get_kw("type").and_then(Value::as_keyword),
            Some("path")
        );
        assert_eq!(fixed.get_kw("x"), Some(&Value::Nil));

        let with_children = Value::map([
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("selrect"), Value::map([])),
            (
                Value::kw("content"),
                Value::Array(vec![Value::map([(
                    Value::kw("command"),
                    Value::kw("move-to"),
                )])]),
            ),
            (
                Value::kw("shapes"),
                Value::Array(vec![Value::Uuid(Uuid::from_u128(31))]),
            ),
        ]);
        assert_eq!(fix_frame_with_content(&with_children), with_children);
    }

    #[test]
    fn legacy_42_gives_empty_containers_a_children_vector() {
        let group = Value::map([(Value::kw("type"), Value::kw("group"))]);
        let group = add_empty_children(&group);
        assert_eq!(group.get_kw("shapes"), Some(&Value::Array(Vec::new())));

        let frame = Value::map([
            (Value::kw("type"), Value::kw("frame")),
            (
                Value::kw("shapes"),
                Value::Array(vec![Value::Uuid(Uuid::from_u128(32))]),
            ),
        ]);
        assert_eq!(add_empty_children(&frame), frame);

        let rect = Value::map([(Value::kw("type"), Value::kw("rect"))]);
        assert_eq!(add_empty_children(&rect), rect);
    }

    #[test]
    fn bool_content_moves_to_content() {
        let bool_shape = Value::map([
            (Value::kw("type"), Value::kw("bool")),
            (
                Value::kw("bool-content"),
                Value::Array(vec![Value::str("child")]),
            ),
        ]);
        let fixed = normalize_bool_content(&bool_shape);
        assert!(fixed.get_kw("bool-content").is_none());
        assert_eq!(
            fixed.get_kw("content"),
            Some(&Value::Array(vec![Value::str("child")]))
        );

        let already = Value::map([
            (Value::kw("type"), Value::kw("bool")),
            (Value::kw("content"), Value::Array(Vec::new())),
            (Value::kw("bool-content"), Value::Array(Vec::new())),
        ]);
        let fixed = normalize_bool_content(&already);
        assert!(fixed.get_kw("bool-content").is_none());
        assert_eq!(fixed.get_kw("content"), Some(&Value::Array(Vec::new())));

        let rect = Value::map([
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("bool-type"), Value::kw("union")),
        ]);
        let fixed = normalize_bool_content(&rect);
        assert!(fixed.get_kw("bool-type").is_none());
    }

    #[test]
    fn image_shapes_become_rects_with_a_fill_image() {
        let image = Value::map([
            (Value::kw("type"), Value::kw("image")),
            (
                Value::kw("metadata"),
                Value::map([(Value::kw("id"), Value::Uuid(Uuid::from_u128(40)))]),
            ),
            (
                Value::kw("fills"),
                Value::Array(vec![Value::map([(
                    Value::kw("fill-color"),
                    Value::str("#000000"),
                )])]),
            ),
        ]);
        let fixed = deprecate_image_type(&image);
        assert_eq!(
            fixed.get_kw("type").and_then(Value::as_keyword),
            Some("rect")
        );
        assert!(fixed.get_kw("metadata").is_none());
        let Some(Value::Array(fills)) = fixed.get_kw("fills") else {
            panic!("fills")
        };
        assert_eq!(fills.len(), 2);
        let fill_image = fills[0].get_kw("fill-image").expect("fill-image");
        assert_eq!(
            fill_image
                .get_kw("keep-aspect-ratio")
                .and_then(|v| match v {
                    Value::Bool(value) => Some(*value),
                    _ => None,
                }),
            Some(false)
        );
        assert_eq!(fills[0].get_kw("opacity").and_then(Value::as_i64), Some(1));
    }

    #[test]
    fn component_path_defaults_to_empty_string() {
        let missing = Value::map([(Value::kw("id"), Value::Uuid(Uuid::nil()))]);
        assert_eq!(
            fix_component_path(&missing)
                .get_kw("path")
                .and_then(Value::as_str),
            Some("")
        );
        let nil = Value::map([(Value::kw("path"), Value::Nil)]);
        assert_eq!(
            fix_component_path(&nil)
                .get_kw("path")
                .and_then(Value::as_str),
            Some("")
        );
        let set = Value::map([(Value::kw("path"), Value::str("Frame"))]);
        assert_eq!(fix_component_path(&set), set);
    }

    #[test]
    fn unknown_migrations_fail_closed() {
        let mut data = page_with(Map::new());
        let error = apply_one_with_libraries(&mut data, "future-migration", &Libraries::new())
            .expect_err("an unknown migration must fail closed");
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
    fn missing_prior_rows_seed_the_legacy_set_and_run_the_rest() {
        let mut data = single_shape(Value::map([(Value::kw("name"), Value::str("x"))]));
        let outcome = migrate_file(Some(FILE_VERSION), &[], Uuid::nil(), &mut data)
            .expect("migrate all non-legacy transforms");
        let expected: Vec<String> = AVAILABLE_MIGRATIONS
            .iter()
            .filter(|name| !name.starts_with("legacy-"))
            .map(|name| (*name).to_owned())
            .collect();
        assert_eq!(outcome.applied, expected);
        assert_eq!(
            outcome.migrations,
            AVAILABLE_MIGRATIONS
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        );
    }

    fn gradient_fill(kind: &str) -> Value {
        Value::map([
            (Value::kw("fill-color"), Value::str("#ffffff")),
            (
                Value::kw("fill-color-gradient"),
                Value::map([(Value::kw("type"), Value::str(kind))]),
            ),
        ])
    }

    fn fill_gradient_type(fill: &Value) -> Option<String> {
        fill.get_kw("fill-color-gradient")
            .and_then(|gradient| gradient.get_kw("type"))
            .and_then(Value::as_keyword)
            .map(str::to_owned)
    }

    #[test]
    fn legacy_38_turns_string_gradient_types_into_keywords() {
        let fills = || Value::List(vec![gradient_fill("linear")]);
        let shape = Value::map([
            (Value::kw("type"), Value::kw("text")),
            (Value::kw("fills"), fills()),
            (
                Value::kw("content"),
                Value::map([
                    (Value::kw("type"), Value::kw("paragraph-set")),
                    (
                        Value::kw("children"),
                        Value::List(vec![Value::map([
                            (Value::kw("type"), Value::kw("paragraph")),
                            (
                                Value::kw("children"),
                                Value::List(vec![Value::map([
                                    (Value::kw("type"), Value::kw("text")),
                                    (Value::kw("fills"), fills()),
                                ])]),
                            ),
                        ])]),
                    ),
                ]),
            ),
            (
                Value::kw("position-data"),
                Value::List(vec![Value::map([(Value::kw("fills"), fills())])]),
            ),
        ]);

        let shape = fix_gradient_types(&shape);
        let Some(Value::List(fills)) = shape.get_kw("fills") else {
            panic!("fills")
        };
        assert_eq!(fill_gradient_type(&fills[0]).as_deref(), Some("linear"));
        let content = shape.get_kw("content").expect("content");
        let Some(Value::List(paragraphs)) = content.get_kw("children") else {
            panic!("paragraphs")
        };
        let Some(Value::List(spans)) = paragraphs[0].get_kw("children") else {
            panic!("spans")
        };
        let Some(Value::List(span_fills)) = spans[0].get_kw("fills") else {
            panic!("span fills")
        };
        assert_eq!(
            fill_gradient_type(&span_fills[0]).as_deref(),
            Some("linear")
        );
        let Some(Value::List(position)) = shape.get_kw("position-data") else {
            panic!("position-data")
        };
        let Some(Value::List(position_fills)) = position[0].get_kw("fills") else {
            panic!("position fills")
        };
        assert_eq!(
            fill_gradient_type(&position_fills[0]).as_deref(),
            Some("linear")
        );
    }

    #[test]
    fn legacy_38_runs_through_the_migration_pass() {
        let mut data = single_shape(Value::map([
            (Value::kw("type"), Value::kw("rect")),
            (
                Value::kw("fills"),
                Value::List(vec![gradient_fill("radial")]),
            ),
        ]));
        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-38"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        let Some(Value::List(fills)) = shape_in(&data).get_kw("fills") else {
            panic!("fills")
        };
        assert_eq!(fill_gradient_type(&fills[0]).as_deref(), Some("radial"));
    }

    #[test]
    fn legacy_41_copies_missing_geometry_from_the_selrect() {
        let selrect = Value::map([
            (Value::kw("x"), Value::Double(1.0)),
            (Value::kw("y"), Value::Double(2.0)),
            (Value::kw("width"), Value::Double(30.0)),
            (Value::kw("height"), Value::Double(40.0)),
        ]);
        let shape = Value::map([
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("selrect"), selrect.clone()),
            (Value::kw("x"), Value::Nil),
            (Value::kw("y"), Value::Double(2.0)),
            (Value::kw("height"), Value::Double(40.0)),
        ]);
        let shape = repair_geometry(&shape);
        assert_eq!(shape.get_kw("x"), Some(&Value::Double(1.0)));
        assert_eq!(shape.get_kw("width"), Some(&Value::Double(30.0)));

        let path = Value::map([
            (Value::kw("type"), Value::kw("path")),
            (Value::kw("selrect"), selrect.clone()),
            (Value::kw("x"), Value::Nil),
        ]);
        assert_eq!(repair_geometry(&path), path);
        let boolean = Value::map([
            (Value::kw("type"), Value::kw("bool")),
            (Value::kw("selrect"), selrect),
            (Value::kw("x"), Value::Nil),
        ]);
        assert_eq!(repair_geometry(&boolean), boolean);

        let complete = Value::map([
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("x"), Value::Double(5.0)),
            (Value::kw("y"), Value::Double(6.0)),
            (Value::kw("width"), Value::Double(7.0)),
            (Value::kw("height"), Value::Double(8.0)),
        ]);
        assert_eq!(repair_geometry(&complete), complete);
    }

    #[test]
    fn migration_0021_rewrites_svg_attrs_and_registers_the_feature() {
        let shape = Value::map([
            (Value::kw("type"), Value::kw("rect")),
            (
                Value::kw("svg-attrs"),
                Value::map([
                    (Value::kw("class"), Value::str(" hero ")),
                    (Value::kw("stroke-width"), Value::Integer(2)),
                    (Value::kw("fill"), Value::Nil),
                    (
                        Value::kw("style"),
                        Value::str("fill: red; stroke-width: 3;"),
                    ),
                    (Value::kw("data-x"), Value::str(" keep ")),
                ]),
            ),
            (
                Value::kw("svg-viewbox"),
                Value::map([
                    (Value::kw("x"), Value::Integer(1)),
                    (Value::kw("y"), Value::Integer(2)),
                    (Value::kw("width"), Value::Integer(0)),
                    (Value::kw("height"), Value::Integer(10)),
                ]),
            ),
        ]);
        let mut data = single_shape(shape);
        let outcome = migrate_file(
            Some(FILE_VERSION),
            &all_but("0021-fix-shape-svg-attrs"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        assert_eq!(outcome.features, vec!["fdata/shape-data-type".to_owned()]);

        let shape = shape_in(&data);
        let attrs = shape.get_kw("svg-attrs").expect("svg-attrs");
        assert_eq!(
            attrs.get_kw("className").and_then(Value::as_str),
            Some("hero")
        );
        assert_eq!(attrs.get_kw("strokeWidth"), Some(&Value::Integer(2)));
        assert!(attrs.get_kw("fill").is_none());
        assert_eq!(attrs.get_kw("dataX").and_then(Value::as_str), Some("keep"));
        let Some(style) = attrs.get_kw("style").and_then(Value::as_map) else {
            panic!("style")
        };
        assert_eq!(style.get_kw("fill").and_then(Value::as_str), Some("red"));
        assert_eq!(
            style.get_kw("strokeWidth").and_then(Value::as_str),
            Some("3")
        );

        let viewbox = shape.get_kw("svg-viewbox").expect("svg-viewbox");
        assert_eq!(viewbox.get_kw("x"), Some(&Value::Double(1.0)));
        assert_eq!(viewbox.get_kw("width"), Some(&Value::Double(0.01)));
        assert_eq!(viewbox.get_kw("x2"), Some(&Value::Double(1.01)));
        assert_eq!(viewbox.get_kw("y2"), Some(&Value::Double(12.0)));
    }

    fn constrained_shape() -> Value {
        Value::map([
            (Value::kw("r1"), Value::Double(-4.5)),
            (
                Value::kw("layout-gap"),
                Value::map([
                    (Value::kw("row-gap"), Value::Integer(-3)),
                    (Value::kw("column-gap"), Value::Integer(8)),
                ]),
            ),
            (
                Value::kw("layout-padding"),
                Value::map([(Value::kw("p1"), Value::Double(-1.0))]),
            ),
            (
                Value::kw("strokes"),
                Value::List(vec![Value::map([
                    (Value::kw("stroke-width"), Value::Double(-1.0)),
                    (Value::kw("stroke-width-top"), Value::Integer(2)),
                ])]),
            ),
            (
                Value::kw("shadow"),
                Value::List(vec![Value::map([(Value::kw("blur"), Value::Integer(-2))])]),
            ),
            (
                Value::kw("blur"),
                Value::map([(Value::kw("value"), Value::Double(-1.0))]),
            ),
            (
                Value::kw("exports"),
                Value::List(vec![Value::map([(Value::kw("scale"), Value::Integer(0))])]),
            ),
            (
                Value::kw("grids"),
                Value::List(vec![Value::map([
                    (Value::kw("type"), Value::kw("square")),
                    (
                        Value::kw("params"),
                        Value::map([(Value::kw("size"), Value::Double(-2.0))]),
                    ),
                ])]),
            ),
        ])
    }

    #[test]
    fn migration_0028_clamps_constrained_values() {
        let shape = constrained_shape();
        let page = Value::map([
            (
                Value::kw("objects"),
                Value::ObjectsMap(Map::from_iter([(Value::Uuid(Uuid::from_u128(7)), shape)])),
            ),
            (
                Value::kw("default-grids"),
                Value::map([(
                    Value::kw("column"),
                    Value::map([(Value::kw("size"), Value::Double(0.5))]),
                )]),
            ),
        ]);

        let page = repair_constrained_page(&page);
        let shape = page
            .get_kw("objects")
            .and_then(|objects| objects.get(&Value::Uuid(Uuid::from_u128(7))))
            .expect("shape");
        assert_eq!(shape.get_kw("r1"), Some(&Value::Double(0.0)));
        assert_eq!(
            shape
                .get_kw("layout-gap")
                .and_then(|gap| gap.get_kw("row-gap")),
            Some(&Value::Integer(0))
        );
        assert_eq!(
            shape
                .get_kw("layout-padding")
                .and_then(|padding| padding.get_kw("p1")),
            Some(&Value::Double(0.0))
        );
        let Some(Value::List(strokes)) = shape.get_kw("strokes") else {
            panic!("strokes")
        };
        assert_eq!(strokes[0].get_kw("stroke-width"), Some(&Value::Double(0.0)));
        let Some(Value::List(shadows)) = shape.get_kw("shadow") else {
            panic!("shadow")
        };
        assert_eq!(shadows[0].get_kw("blur"), Some(&Value::Integer(0)));
        assert_eq!(
            shape.get_kw("blur").and_then(|blur| blur.get_kw("value")),
            Some(&Value::Double(0.0))
        );
        let Some(Value::List(exports)) = shape.get_kw("exports") else {
            panic!("exports")
        };
        assert_eq!(exports[0].get_kw("scale"), Some(&Value::Integer(1)));
        let Some(Value::List(grids)) = shape.get_kw("grids") else {
            panic!("grids")
        };
        assert_eq!(
            grids[0]
                .get_kw("params")
                .and_then(|params| params.get_kw("size")),
            Some(&Value::Double(0.01))
        );

        let Some(grids) = page.get_kw("default-grids") else {
            panic!("default-grids")
        };
        assert_eq!(
            grids
                .get_kw("column")
                .and_then(|column| column.get_kw("size")),
            Some(&Value::Double(1.0))
        );
    }

    #[test]
    fn migration_0028_truncates_variant_properties_by_utf16_units() {
        let name = "n".repeat(VARIANT_PROPERTY_MAX_LENGTH + 5);
        let emoji = "\u{1f642}".repeat(40);
        let page = Value::map([(
            Value::kw("variant-properties"),
            Value::List(vec![Value::map([
                (Value::kw("name"), Value::str(name.clone())),
                (Value::kw("value"), Value::str(emoji)),
            ])]),
        )]);

        let page = repair_constrained_page(&page);
        let Some(Value::List(properties)) = page.get_kw("variant-properties") else {
            panic!("variant-properties")
        };
        let expected_name = name[..VARIANT_PROPERTY_MAX_LENGTH].to_owned();
        assert_eq!(
            properties[0].get_kw("name").and_then(Value::as_str),
            Some(expected_name.as_str())
        );
        let value = properties[0]
            .get_kw("value")
            .and_then(Value::as_str)
            .expect("value");
        assert_eq!(value.encode_utf16().count(), VARIANT_PROPERTY_MAX_LENGTH);
        assert_eq!(value, "\u{1f642}".repeat(30));
    }

    #[test]
    fn legacy_26_fills_missing_transforms() {
        let shape = Value::map([(Value::kw("name"), Value::str("rect"))]);
        let shape = fix_nil_transforms(&shape);
        assert_eq!(shape.get_kw("transform"), Some(&identity_matrix()));
        assert_eq!(shape.get_kw("transform-inverse"), Some(&identity_matrix()));

        let existing = Value::map([(Value::kw("a"), Value::Double(2.0))]);
        let shape = Value::map([
            (Value::kw("transform"), existing.clone()),
            (Value::kw("transform-inverse"), Value::Nil),
        ]);
        let shape = fix_nil_transforms(&shape);
        assert_eq!(shape.get_kw("transform"), Some(&existing));
        assert_eq!(shape.get_kw("transform-inverse"), Some(&identity_matrix()));
    }

    #[test]
    fn legacy_32_converts_svg_attrs_and_registers_the_feature() {
        let mut data = single_shape(Value::map([
            (Value::kw("type"), Value::kw("rect")),
            (
                Value::kw("svg-attrs"),
                Value::map([(Value::kw("class"), Value::str("hero"))]),
            ),
            (
                Value::kw("svg-viewbox"),
                Value::map([
                    (Value::kw("x"), Value::Integer(0)),
                    (Value::kw("y"), Value::Integer(0)),
                    (Value::kw("width"), Value::Integer(10)),
                    (Value::kw("height"), Value::Integer(20)),
                ]),
            ),
        ]));
        let outcome = migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-32"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        assert_eq!(outcome.features, vec!["fdata/shape-data-type".to_owned()]);
        let shape = shape_in(&data);
        assert_eq!(
            shape
                .get_kw("svg-attrs")
                .and_then(|attrs| attrs.get_kw("className"))
                .and_then(Value::as_str),
            Some("hero")
        );
        assert_eq!(
            shape
                .get_kw("svg-viewbox")
                .and_then(|viewbox| viewbox.get_kw("x2")),
            Some(&Value::Double(10.0))
        );
    }

    #[test]
    fn text_touched_flags_gain_the_content_group() {
        let touched = Value::Set(Set::from_iter([
            Value::kw("text-content-text"),
            Value::kw("swap-slot-00000000-0000-0000-0000-000000000001"),
        ]));
        let shape = Value::map([(Value::kw("touched"), touched.clone())]);
        let shape = fix_text_touched_flags(&shape);
        let Some(Value::Set(out)) = shape.get_kw("touched") else {
            panic!("touched")
        };
        assert!(out.contains(&Value::kw("content-group")));
        assert!(out.contains(&Value::kw("text-content-text")));

        let complete = Value::Set(Set::from_iter([
            Value::kw("text-content-text"),
            Value::kw("content-group"),
        ]));
        let shape = Value::map([(Value::kw("touched"), complete.clone())]);
        assert_eq!(
            fix_text_touched_flags(&shape).get_kw("touched"),
            Some(&complete)
        );

        let plain = Value::map([(Value::kw("name"), Value::str("rect"))]);
        assert_eq!(fix_text_touched_flags(&plain), plain);
    }

    #[test]
    fn svg_raw_child_ids_become_uuids() {
        let id = Uuid::from_u128(5);
        let shape = Value::map([
            (Value::kw("type"), Value::kw("svg-raw")),
            (
                Value::kw("shapes"),
                Value::List(vec![Value::str(id.to_string()), Value::Uuid(id)]),
            ),
        ]);
        let shape = fix_svg_raw_shape_uuids(&shape);
        let Some(Value::List(shapes)) = shape.get_kw("shapes") else {
            panic!("shapes")
        };
        assert_eq!(shapes[0].as_uuid(), Some(id));
        assert_eq!(shapes[1].as_uuid(), Some(id));

        let invalid = Value::map([
            (Value::kw("type"), Value::kw("svg-raw")),
            (Value::kw("shapes"), Value::List(vec![Value::str("nope")])),
        ]);
        let invalid = fix_svg_raw_shape_uuids(&invalid);
        let Some(Value::List(shapes)) = invalid.get_kw("shapes") else {
            panic!("shapes")
        };
        assert!(shapes[0].is_nil());

        let rect = Value::map([(Value::kw("type"), Value::kw("rect"))]);
        assert_eq!(fix_svg_raw_shape_uuids(&rect), rect);
    }

    #[test]
    fn repair_empty_text_content_seeds_missing_levels() {
        let shape = Value::map([
            (Value::kw("type"), Value::kw("text")),
            (
                Value::kw("content"),
                Value::map([
                    (Value::kw("type"), Value::str("root")),
                    (Value::kw("vertical-align"), Value::str("bottom")),
                    (Value::kw("children"), Value::List(Vec::new())),
                ]),
            ),
        ]);
        let shape = repair_text_content(&shape);
        let content = shape.get_kw("content").expect("content");
        assert_eq!(content.get_kw("type").and_then(Value::as_str), Some("root"));
        assert_eq!(
            content.get_kw("vertical-align").and_then(Value::as_str),
            Some("bottom")
        );
        let Some(Value::List(paragraph_sets)) = content.get_kw("children") else {
            panic!("paragraph sets")
        };
        assert_eq!(paragraph_sets.len(), 1);
        let Some(Value::List(paragraphs)) = paragraph_sets[0].get_kw("children") else {
            panic!("paragraphs")
        };
        assert_eq!(paragraphs.len(), 1);
        let Some(Value::List(spans)) = paragraphs[0].get_kw("children") else {
            panic!("spans")
        };
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].get_kw("text").and_then(Value::as_str), Some(""));
        let Some(Value::List(fills)) = spans[0].get_kw("fills") else {
            panic!("fills")
        };
        assert_eq!(
            fills[0].get_kw("fill-color").and_then(Value::as_str),
            Some("#000000")
        );

        let broken = Value::map([
            (Value::kw("type"), Value::kw("text")),
            (Value::kw("content"), Value::str("broken")),
        ]);
        let broken = repair_text_content(&broken);
        assert_eq!(
            broken
                .get_kw("content")
                .and_then(|content| content.get_kw("type"))
                .and_then(Value::as_str),
            Some("root")
        );
    }

    #[test]
    fn token_themes_drop_missing_set_names() {
        let tokens = Value::map([
            (
                Value::kw("sets"),
                Value::map([(
                    Value::Uuid(Uuid::from_u128(1)),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(Uuid::from_u128(1))),
                        (Value::kw("name"), Value::str("core")),
                        (Value::kw("tokens"), Value::Map(Map::new())),
                    ]),
                )]),
            ),
            (
                Value::kw("themes"),
                Value::map([(
                    Value::Uuid(Uuid::from_u128(2)),
                    Value::map([
                        (Value::kw("name"), Value::str("Group")),
                        (
                            Value::kw("themes"),
                            Value::map([(
                                Value::Uuid(Uuid::from_u128(3)),
                                Value::map([
                                    (Value::kw("id"), Value::Uuid(Uuid::from_u128(3))),
                                    (Value::kw("name"), Value::str("Theme")),
                                    (
                                        Value::kw("sets"),
                                        Value::Set(Set::from_iter([
                                            Value::str("core"),
                                            Value::str("missing"),
                                        ])),
                                    ),
                                ]),
                            )]),
                        ),
                    ]),
                )]),
            ),
        ]);
        let tokens = repair_token_themes(&tokens);
        let theme = tokens
            .get_kw("themes")
            .and_then(|groups| groups.get(&Value::Uuid(Uuid::from_u128(2))))
            .and_then(|group| group.get_kw("themes"))
            .and_then(|themes| themes.get(&Value::Uuid(Uuid::from_u128(3))))
            .expect("theme");
        let Some(Value::Set(sets)) = theme.get_kw("sets") else {
            panic!("sets")
        };
        assert_eq!(sets.len(), 1);
        assert!(sets.contains(&Value::str("core")));
    }

    #[test]
    fn legacy_53_shares_the_transform_repair() {
        let mut data = single_shape(Value::map([(Value::kw("name"), Value::str("rect"))]));
        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-53"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        assert_eq!(
            shape_in(&data).get_kw("transform"),
            Some(&identity_matrix())
        );
    }

    #[test]
    fn legacy_59_turns_touched_strings_into_keywords() {
        let shape = Value::map([(
            Value::kw("touched"),
            Value::Set(Set::from_iter([
                Value::str("content-group"),
                Value::kw("text-content-text"),
            ])),
        )]);
        let shape = keywordize_touched(&shape);
        let Some(Value::Set(touched)) = shape.get_kw("touched") else {
            panic!("touched")
        };
        assert!(touched.contains(&Value::kw("content-group")));
        assert!(touched.contains(&Value::kw("text-content-text")));
        assert_eq!(touched.len(), 2);
    }

    #[test]
    fn legacy_65_strips_plugin_data_nils() {
        let mut data = Value::map([
            (
                Value::kw("plugin-data"),
                Value::map([
                    (Value::kw("a"), Value::Integer(1)),
                    (Value::kw("b"), Value::Nil),
                ]),
            ),
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(Uuid::nil()),
                    Value::map([
                        (
                            Value::kw("plugin-data"),
                            Value::map([(Value::kw("x"), Value::Nil)]),
                        ),
                        (
                            Value::kw("objects"),
                            Value::ObjectsMap(Map::from_iter([(
                                Value::Uuid(Uuid::from_u128(7)),
                                Value::map([(
                                    Value::kw("plugin-data"),
                                    Value::map([
                                        (Value::kw("keep"), Value::Integer(2)),
                                        (Value::kw("drop"), Value::Nil),
                                    ]),
                                )]),
                            )])),
                        ),
                    ]),
                )]),
            ),
        ]);
        strip_plugin_data_nils_everywhere(&mut data);
        let Some(plugin) = data.get_kw("plugin-data").and_then(Value::as_map) else {
            panic!("plugin-data")
        };
        assert_eq!(plugin.len(), 1);
        assert!(plugin.get_kw("b").is_none());
        let page = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .expect("page");
        assert!(page
            .get_kw("plugin-data")
            .and_then(Value::as_map)
            .is_some_and(Map::is_empty));
        let shape_plugin = page
            .get_kw("objects")
            .and_then(|objects| objects.get(&Value::Uuid(Uuid::from_u128(7))))
            .and_then(|shape| shape.get_kw("plugin-data"))
            .and_then(Value::as_map)
            .expect("shape plugin-data");
        assert_eq!(shape_plugin.len(), 1);
        assert_eq!(shape_plugin.get_kw("keep"), Some(&Value::Integer(2)));
    }

    #[test]
    fn legacy_66_copies_rx_into_the_corner_radii() {
        let shape = Value::map([(Value::kw("rx"), Value::Double(4.5))]);
        let shape = copy_radius_from_rx(&shape);
        for key in ["r1", "r2", "r3", "r4"] {
            assert_eq!(shape.get_kw(key), Some(&Value::Double(4.5)));
        }

        let zero = Value::map([
            (Value::kw("rx"), Value::Double(4.5)),
            (Value::kw("r1"), Value::Integer(0)),
        ]);
        assert_eq!(copy_radius_from_rx(&zero), zero);

        let no_radius = Value::map([(Value::kw("r1"), Value::Nil)]);
        assert_eq!(copy_radius_from_rx(&no_radius), no_radius);
    }

    #[test]
    fn legacy_67_reverses_the_shadow_list() {
        let shape = Value::map([(
            Value::kw("shadow"),
            Value::List(vec![Value::str("top"), Value::str("bottom")]),
        )]);
        let shape = reverse_shadows(&shape);
        assert_eq!(
            shape.get_kw("shadow"),
            Some(&Value::List(vec![Value::str("bottom"), Value::str("top")]))
        );
    }

    #[test]
    fn old_text_fills_move_flat_keys_into_the_fill_list() {
        let reference = Uuid::from_u128(9);
        let shape = Value::map([
            (Value::kw("type"), Value::kw("text")),
            (
                Value::kw("content"),
                Value::map([
                    (Value::kw("type"), Value::str("root")),
                    (
                        Value::kw("children"),
                        Value::List(vec![Value::map([
                            (Value::kw("type"), Value::str("paragraph-set")),
                            (
                                Value::kw("children"),
                                Value::List(vec![Value::map([
                                    (Value::kw("type"), Value::str("paragraph")),
                                    (
                                        Value::kw("children"),
                                        Value::List(vec![Value::map([
                                            (Value::kw("text"), Value::str("hi")),
                                            (Value::kw("fill-color"), Value::str("#ffffff")),
                                            (Value::kw("fill-opacity"), Value::Integer(1)),
                                            (
                                                Value::kw("fill-color-ref-id"),
                                                Value::str(reference.to_string()),
                                            ),
                                        ])]),
                                    ),
                                ])]),
                            ),
                        ])]),
                    ),
                ]),
            ),
        ]);
        let shape = migrate_old_text_fills(&shape);
        let span = shape
            .get_kw("content")
            .and_then(|content| content.get_kw("children"))
            .and_then(|sets| match sets {
                Value::List(items) => items.first(),
                _ => None,
            })
            .and_then(|set| set.get_kw("children"))
            .and_then(|paragraphs| match paragraphs {
                Value::List(items) => items.first(),
                _ => None,
            })
            .and_then(|paragraph| paragraph.get_kw("children"))
            .and_then(|spans| match spans {
                Value::List(items) => items.first(),
                _ => None,
            })
            .expect("span");
        assert!(span.get_kw("fill-color").is_none());
        assert!(span.get_kw("fill-opacity").is_none());
        let Some(Value::List(fills)) = span.get_kw("fills") else {
            panic!("fills")
        };
        assert_eq!(fills.len(), 1);
        assert_eq!(
            fills[0].get_kw("fill-color").and_then(Value::as_str),
            Some("#ffffff")
        );
        assert_eq!(
            fills[0]
                .get_kw("fill-color-ref-id")
                .and_then(Value::as_uuid),
            Some(reference)
        );
    }

    fn gradient_value() -> Value {
        Value::map([
            (Value::kw("type"), Value::kw("linear")),
            (Value::kw("start-x"), Value::Double(0.0)),
            (Value::kw("start-y"), Value::Double(0.0)),
            (Value::kw("end-x"), Value::Double(1.0)),
            (Value::kw("end-y"), Value::Double(1.0)),
            (Value::kw("width"), Value::Double(1.0)),
            (
                Value::kw("stops"),
                Value::List(vec![
                    Value::map([
                        (Value::kw("color"), Value::str("#000000")),
                        (Value::kw("offset"), Value::Double(0.0)),
                    ]),
                    Value::map([
                        (Value::kw("color"), Value::str("#ffffff")),
                        (Value::kw("offset"), Value::Double(1.0)),
                    ]),
                ]),
            ),
        ])
    }

    #[test]
    fn clear_invalid_paints_keeps_only_schema_shapes() {
        let shape = Value::map([
            (
                Value::kw("strokes"),
                Value::List(vec![
                    Value::map([
                        (Value::kw("stroke-style"), Value::kw("svg")),
                        (Value::kw("stroke-width"), Value::Double(2.0)),
                        (Value::kw("stroke-extra"), Value::str("drop")),
                        (Value::kw("stroke-color-gradient"), gradient_value()),
                    ]),
                    Value::map([
                        (Value::kw("stroke-style"), Value::kw("solid")),
                        (Value::kw("stroke-width"), Value::Double(-1.0)),
                    ]),
                    Value::map([
                        (Value::kw("stroke-style"), Value::kw("dashed")),
                        (Value::kw("stroke-color-gradient"), gradient_value()),
                    ]),
                ]),
            ),
            (
                Value::kw("fills"),
                Value::List(vec![Value::map([(
                    Value::kw("fills"),
                    Value::List(vec![Value::map([
                        (Value::kw("fill-color"), Value::str("#00ff00")),
                        (Value::kw("fill-opacity"), Value::Integer(1)),
                    ])]),
                )])]),
            ),
        ]);
        let shape = clear_invalid_paints(&shape);
        let Some(Value::List(strokes)) = shape.get_kw("strokes") else {
            panic!("strokes")
        };
        assert_eq!(strokes.len(), 2);
        assert_eq!(
            strokes[0]
                .get_kw("stroke-style")
                .and_then(Value::as_keyword),
            Some("solid")
        );
        assert!(strokes[0].get_kw("stroke-color").is_none());
        assert!(strokes[0].get_kw("stroke-extra").is_none());
        assert_eq!(
            strokes[0]
                .get_kw("stroke-color-gradient")
                .and_then(|gradient| gradient.get_kw("type"))
                .and_then(Value::as_keyword),
            Some("linear")
        );
        let Some(Value::List(fills)) = shape.get_kw("fills") else {
            panic!("fills")
        };
        assert_eq!(fills.len(), 1);
        assert_eq!(
            fills[0].get_kw("fill-color").and_then(Value::as_str),
            Some("#00ff00")
        );
    }

    #[test]
    fn clean_shadow_colors_renames_reference_keys() {
        let reference = Uuid::from_u128(11);
        let shape = Value::map([(
            Value::kw("shadow"),
            Value::List(vec![
                Value::map([
                    (Value::kw("id"), Value::Uuid(reference)),
                    (Value::kw("style"), Value::kw("drop-shadow")),
                    (Value::kw("offset-x"), Value::Double(1.0)),
                    (Value::kw("offset-y"), Value::Double(2.0)),
                    (Value::kw("blur"), Value::Double(3.0)),
                    (Value::kw("spread"), Value::Double(0.0)),
                    (Value::kw("hidden"), Value::Bool(false)),
                    (
                        Value::kw("color"),
                        Value::map([
                            (Value::kw("id"), Value::Uuid(reference)),
                            (Value::kw("file-id"), Value::Uuid(reference)),
                            (Value::kw("color"), Value::str("#112233")),
                            (Value::kw("opacity"), Value::Double(0.5)),
                            (Value::kw("junk"), Value::str("drop")),
                        ]),
                    ),
                ]),
                Value::map([(Value::kw("style"), Value::kw("drop-shadow"))]),
            ]),
        )]);
        let shape = clean_shadow_colors(&shape);
        let Some(Value::List(shadows)) = shape.get_kw("shadow") else {
            panic!("shadow")
        };
        assert_eq!(shadows.len(), 1);
        let color = shadows[0].get_kw("color").expect("color");
        assert_eq!(
            color.get_kw("ref-id").and_then(Value::as_uuid),
            Some(reference)
        );
        assert_eq!(
            color.get_kw("ref-file").and_then(Value::as_uuid),
            Some(reference)
        );
        assert!(color.get_kw("junk").is_none());
        assert!(color.get_kw("id").is_none());
    }

    #[test]
    fn legacy_54_drops_nil_shadow_color_keys() {
        let shape = Value::map([(
            Value::kw("shadow"),
            Value::List(vec![Value::map([
                (Value::kw("id"), Value::Nil),
                (Value::kw("style"), Value::kw("inner-shadow")),
                (Value::kw("offset-x"), Value::Double(0.0)),
                (Value::kw("offset-y"), Value::Double(0.0)),
                (Value::kw("blur"), Value::Double(4.0)),
                (Value::kw("spread"), Value::Double(0.0)),
                (Value::kw("hidden"), Value::Bool(true)),
                (
                    Value::kw("color"),
                    Value::map([
                        (Value::kw("color"), Value::str("#000000")),
                        (Value::kw("opacity"), Value::Nil),
                    ]),
                ),
            ])]),
        )]);
        let shape = fix_legacy_shadows(&shape);
        let Some(Value::List(shadows)) = shape.get_kw("shadow") else {
            panic!("shadow")
        };
        assert_eq!(shadows.len(), 1);
        let color = shadows[0].get_kw("color").expect("color");
        assert!(color.get_kw("opacity").is_none());
    }

    #[test]
    fn blank_text_attrs_take_the_defaults() {
        let shape = Value::map([
            (Value::kw("type"), Value::kw("text")),
            (
                Value::kw("content"),
                Value::map([
                    (Value::kw("type"), Value::str("root")),
                    (
                        Value::kw("children"),
                        Value::List(vec![Value::map([
                            (Value::kw("type"), Value::str("paragraph")),
                            (
                                Value::kw("children"),
                                Value::List(vec![Value::map([
                                    (Value::kw("text"), Value::str("hi")),
                                    (Value::kw("font-size"), Value::str("")),
                                    (Value::kw("font-family"), Value::Nil),
                                    (Value::kw("direction"), Value::str("   ")),
                                    (Value::kw("font-weight"), Value::str("700")),
                                ])]),
                            ),
                        ])]),
                    ),
                ]),
            ),
        ]);
        let shape = fix_blank_text_attrs(&shape);
        let span = shape
            .get_kw("content")
            .and_then(|content| content.get_kw("children"))
            .and_then(|paragraphs| match paragraphs {
                Value::List(items) => items.first(),
                _ => None,
            })
            .and_then(|paragraph| paragraph.get_kw("children"))
            .and_then(|spans| match spans {
                Value::List(items) => items.first(),
                _ => None,
            })
            .expect("span");
        assert_eq!(span.get_kw("font-size").and_then(Value::as_str), Some("14"));
        assert_eq!(
            span.get_kw("font-family").and_then(Value::as_str),
            Some("sourcesanspro")
        );
        assert_eq!(
            span.get_kw("direction").and_then(Value::as_str),
            Some("ltr")
        );
        assert_eq!(
            span.get_kw("font-weight").and_then(Value::as_str),
            Some("700")
        );
    }

    #[test]
    fn path_content_is_packed_and_registers_the_feature() {
        let path_id = Uuid::from_u128(90);
        let content = Value::List(vec![
            Value::map([
                (Value::kw("command"), Value::str("moveTo")),
                (
                    Value::kw("params"),
                    Value::map([
                        (Value::kw("x"), Value::Double(1.0)),
                        (Value::kw("y"), Value::Double(2.0)),
                    ]),
                ),
            ]),
            Value::map([
                (Value::kw("command"), Value::kw("line-to")),
                (
                    Value::kw("params"),
                    Value::map([
                        (Value::kw("x"), Value::Integer(3)),
                        (Value::kw("y"), Value::Integer(4)),
                    ]),
                ),
            ]),
            Value::map([
                (Value::kw("command"), Value::kw("curve-to")),
                (
                    Value::kw("params"),
                    Value::map([
                        (Value::kw("x"), Value::Double(5.0)),
                        (Value::kw("y"), Value::Double(6.0)),
                        (Value::kw("c1x"), Value::Double(7.0)),
                    ]),
                ),
            ]),
            Value::map([(Value::kw("command"), Value::kw("close-path"))]),
        ]);
        let shape = Value::map([
            (Value::kw("id"), Value::Uuid(path_id)),
            (Value::kw("type"), Value::kw("path")),
            (Value::kw("content"), content),
        ]);
        let mut data = single_shape(shape);
        let outcome = migrate_file(
            Some(FILE_VERSION),
            &all_but("0003-convert-path-content-v2"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        assert_eq!(outcome.features, vec!["fdata/path-data".to_owned()]);

        let Some(Value::PathData(path)) = shape_in(&data).get_kw("content") else {
            panic!("path data")
        };
        let segments = path.segments();
        assert_eq!(segments.len(), 4);
        assert_eq!(segments[0].kind, SegmentKind::MoveTo);
        assert_eq!((segments[0].x, segments[0].y), (1.0, 2.0));
        assert_eq!(segments[1].kind, SegmentKind::LineTo);
        assert_eq!((segments[1].x, segments[1].y), (3.0, 4.0));
        assert_eq!(segments[2].kind, SegmentKind::CurveTo);
        assert_eq!(
            (
                segments[2].c1x,
                segments[2].c1y,
                segments[2].c2x,
                segments[2].c2y,
                segments[2].x,
                segments[2].y,
            ),
            (7.0, 6.0, 5.0, 6.0, 5.0, 6.0)
        );
        assert_eq!(segments[3].kind, SegmentKind::ClosePath);
    }

    #[test]
    fn missing_path_content_becomes_an_empty_path_data() {
        for kind in ["path", "bool"] {
            let shape = Value::map([(Value::kw("type"), Value::kw(kind))]);
            let fixed = convert_path_content(&shape).expect("convert");
            let Some(Value::PathData(path)) = fixed.get_kw("content") else {
                panic!("path data")
            };
            assert!(path.segments().is_empty());
        }

        let existing = Value::map([
            (Value::kw("type"), Value::kw("path")),
            (
                Value::kw("content"),
                Value::PathData(PathData::from_bytes(vec![0])),
            ),
        ]);
        assert_eq!(convert_path_content(&existing).expect("convert"), existing);
    }

    #[test]
    fn position_data_decodes_json_typed_values() {
        let ref_id = Uuid::from_u128(91);
        let image_id = Uuid::from_u128(92);
        let shape = Value::map([
            (Value::kw("type"), Value::kw("text")),
            (
                Value::kw("position-data"),
                Value::List(vec![Value::map([
                    (Value::kw("x"), Value::str("1.5")),
                    (Value::kw("y"), Value::Integer(2)),
                    (Value::kw("width"), Value::str("3.25")),
                    (Value::kw("height"), Value::Double(4.0)),
                    (Value::kw("rtl"), Value::str("TRUE")),
                    (
                        Value::kw("fills"),
                        Value::List(vec![Value::map([
                            (Value::kw("fill-opacity"), Value::str("0.5")),
                            (
                                Value::kw("fill-color-ref-id"),
                                Value::str(ref_id.to_string()),
                            ),
                            (
                                Value::kw("fill-color-gradient"),
                                Value::map([
                                    (Value::kw("type"), Value::str("linear")),
                                    (Value::kw("start-x"), Value::str("10")),
                                    (
                                        Value::kw("stops"),
                                        Value::List(vec![Value::map([
                                            (Value::kw("opacity"), Value::str("0.25")),
                                            (Value::kw("offset"), Value::str("0.75")),
                                        ])]),
                                    ),
                                ]),
                            ),
                            (
                                Value::kw("fill-image"),
                                Value::map([
                                    (Value::kw("width"), Value::str("64")),
                                    (Value::kw("height"), Value::Integer(32)),
                                    (Value::kw("id"), Value::str(image_id.to_string())),
                                    (Value::kw("keep-aspect-ratio"), Value::str("false")),
                                    (
                                        Value::kw("transform"),
                                        Value::map([(Value::kw("x"), Value::str("2"))]),
                                    ),
                                ]),
                            ),
                        ])]),
                    ),
                ])]),
            ),
        ]);
        let mut data = single_shape(shape);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("0012-fix-position-data"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let Some(Value::List(position)) = shape_in(&data).get_kw("position-data") else {
            panic!("position-data")
        };
        let entry = &position[0];
        assert_eq!(entry.get_kw("x"), Some(&Value::Double(1.5)));
        assert_eq!(entry.get_kw("y"), Some(&Value::Integer(2)));
        assert_eq!(entry.get_kw("width"), Some(&Value::Double(3.25)));
        assert_eq!(entry.get_kw("rtl"), Some(&Value::Bool(true)));

        let Some(Value::List(fills)) = entry.get_kw("fills") else {
            panic!("fills")
        };
        let fill = &fills[0];
        assert_eq!(fill.get_kw("fill-opacity"), Some(&Value::Double(0.5)));
        assert_eq!(fill.get_kw("fill-color-ref-id"), Some(&Value::Uuid(ref_id)));
        let gradient = fill.get_kw("fill-color-gradient").expect("gradient");
        assert_eq!(
            gradient.get_kw("type").and_then(Value::as_keyword),
            Some("linear")
        );
        assert_eq!(gradient.get_kw("start-x"), Some(&Value::Double(10.0)));
        let Some(Value::List(stops)) = gradient.get_kw("stops") else {
            panic!("stops")
        };
        assert_eq!(stops[0].get_kw("opacity"), Some(&Value::Double(0.25)));
        assert_eq!(stops[0].get_kw("offset"), Some(&Value::Double(0.75)));

        let image = fill.get_kw("fill-image").expect("image");
        assert_eq!(image.get_kw("width"), Some(&Value::Integer(64)));
        assert_eq!(image.get_kw("height"), Some(&Value::Integer(32)));
        assert_eq!(image.get_kw("id"), Some(&Value::Uuid(image_id)));
        assert_eq!(image.get_kw("keep-aspect-ratio"), Some(&Value::Bool(false)));
        assert_eq!(
            image
                .get_kw("transform")
                .and_then(|transform| transform.get_kw("x")),
            Some(&Value::Double(2.0))
        );
    }

    #[test]
    fn groups_lose_applied_tokens_and_fill() {
        let group = Value::map([
            (Value::kw("type"), Value::kw("group")),
            (
                Value::kw("applied-tokens"),
                Value::map([(Value::kw("fill"), Value::str("token"))]),
            ),
            (
                Value::kw("fills"),
                Value::List(vec![Value::map([(
                    Value::kw("fill-color"),
                    Value::str("#000000"),
                )])]),
            ),
        ]);
        let group = remove_tokens_from_groups(&group);
        assert!(group.get_kw("applied-tokens").is_none());
        assert_eq!(group.get_kw("fills"), Some(&Value::List(Vec::new())));

        let stroke_only = Value::map([
            (Value::kw("type"), Value::kw("group")),
            (
                Value::kw("applied-tokens"),
                Value::map([(Value::kw("stroke"), Value::str("token"))]),
            ),
        ]);
        let stroke_only = remove_tokens_from_groups(&stroke_only);
        assert!(stroke_only.get_kw("fills").is_none());
        assert!(stroke_only.get_kw("applied-tokens").is_none());

        let rect = Value::map([
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("applied-tokens"), Value::Map(Map::new())),
        ]);
        assert_eq!(remove_tokens_from_groups(&rect), rect);
    }

    #[test]
    fn library_color_cleanup_drops_unknown_keys() {
        let mut data = Value::map([(
            Value::kw("colors"),
            Value::map([(
                Value::Uuid(Uuid::from_u128(1)),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::from_u128(1))),
                    (Value::kw("name"), Value::str("Brand")),
                    (Value::kw("opacity"), Value::Nil),
                    (Value::kw("color"), Value::str("#123456")),
                    (Value::kw("junk"), Value::str("drop")),
                ]),
            )]),
        )]);
        fix_library_colors(&mut data);
        let color = data
            .get_kw("colors")
            .and_then(|colors| colors.get(&Value::Uuid(Uuid::from_u128(1))))
            .expect("color");
        assert!(color.get_kw("junk").is_none());
        assert_eq!(color.get_kw("opacity"), Some(&Value::Integer(1)));
        assert_eq!(
            color.get_kw("color").and_then(Value::as_str),
            Some("#123456")
        );
    }

    #[test]
    fn invalid_library_colors_are_dropped() {
        let mut data = Value::map([(
            Value::kw("colors"),
            Value::map([
                (
                    Value::Uuid(Uuid::from_u128(1)),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(Uuid::from_u128(1))),
                        (Value::kw("name"), Value::str("Brand")),
                        (Value::kw("color"), Value::str("#123456")),
                    ]),
                ),
                (
                    Value::Uuid(Uuid::from_u128(2)),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(Uuid::from_u128(2))),
                        (Value::kw("name"), Value::str("Both")),
                        (Value::kw("color"), Value::str("#123456")),
                        (Value::kw("gradient"), gradient_value()),
                    ]),
                ),
                (
                    Value::Uuid(Uuid::from_u128(3)),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(Uuid::from_u128(3))),
                        (Value::kw("color"), Value::str("#123456")),
                    ]),
                ),
            ]),
        )]);
        clean_library_colors(&mut data);
        let Some(colors) = data.get_kw("colors").and_then(Value::as_map) else {
            panic!("colors")
        };
        assert_eq!(colors.len(), 1);
        assert!(colors.get(&Value::Uuid(Uuid::from_u128(1))).is_some());
    }

    #[test]
    fn component_objects_follow_the_deleted_flag() {
        let mut data = Value::map([(
            Value::kw("components"),
            Value::map([
                (
                    Value::Uuid(Uuid::from_u128(1)),
                    Value::map([(Value::kw("deleted"), Value::Bool(true))]),
                ),
                (
                    Value::Uuid(Uuid::from_u128(2)),
                    Value::map([
                        (Value::kw("deleted"), Value::Bool(false)),
                        (Value::kw("objects"), Value::Map(Map::new())),
                    ]),
                ),
            ]),
        )]);
        fix_component_objects(&mut data);
        let components = data.get_kw("components").expect("components");
        let deleted = components
            .get(&Value::Uuid(Uuid::from_u128(1)))
            .expect("deleted");
        assert!(deleted.get_kw("objects").is_some());
        let live = components
            .get(&Value::Uuid(Uuid::from_u128(2)))
            .expect("live");
        assert!(live.get_kw("objects").is_none());
    }

    #[test]
    fn interactions_are_decoded_and_invalid_entries_are_dropped() {
        let destination = Uuid::from_u128(44);
        let shape = Value::map([(
            Value::kw("interactions"),
            Value::List(vec![
                Value::map([
                    (Value::str("actionType"), Value::str("navigate")),
                    (Value::str("eventType"), Value::str("mouseOver")),
                    (
                        Value::str("destination"),
                        Value::str(destination.to_string()),
                    ),
                    (Value::str("preserveScroll"), Value::str("false")),
                ]),
                Value::map([
                    (Value::kw("action-type"), Value::str("explode")),
                    (Value::kw("event-type"), Value::kw("click")),
                ]),
                Value::map([
                    (Value::kw("action-type"), Value::kw("open-url")),
                    (Value::kw("event-type"), Value::kw("click")),
                ]),
                Value::map([
                    (Value::kw("action-type"), Value::kw("open-url")),
                    (Value::kw("event-type"), Value::str("click")),
                    (Value::kw("url"), Value::str("https://example.com")),
                    (
                        Value::kw("animation"),
                        Value::map([
                            (Value::str("animationType"), Value::str("slide")),
                            (Value::str("duration"), Value::str("300")),
                            (Value::str("easing"), Value::str("easeInOut")),
                            (Value::str("way"), Value::str("in")),
                            (Value::str("direction"), Value::str("left")),
                            (Value::str("offsetEffect"), Value::str("true")),
                        ]),
                    ),
                ]),
                Value::map([
                    (Value::kw("action-type"), Value::str("open-overlay")),
                    (Value::kw("event-type"), Value::str("mousePress")),
                    (Value::kw("overlay-position"), Value::str("10,20")),
                    (Value::kw("overlay-pos-type"), Value::str("topLeft")),
                ]),
            ]),
        )]);

        let shape = clean_shape_interactions(&shape);
        let Some(Value::Array(interactions)) = shape.get_kw("interactions") else {
            panic!("interactions")
        };
        assert_eq!(interactions.len(), 3);
        assert_eq!(
            interactions[0]
                .get_kw("action-type")
                .and_then(Value::as_keyword),
            Some("navigate")
        );
        assert_eq!(
            interactions[0]
                .get_kw("event-type")
                .and_then(Value::as_keyword),
            Some("mouse-over")
        );
        assert_eq!(
            interactions[0]
                .get_kw("destination")
                .and_then(Value::as_uuid),
            Some(destination)
        );
        assert_eq!(
            interactions[0].get_kw("preserve-scroll"),
            Some(&Value::Bool(false))
        );

        let animation = interactions[1].get_kw("animation").expect("animation");
        assert_eq!(
            animation.get_kw("duration").and_then(Value::as_i64),
            Some(300)
        );
        assert_eq!(
            animation.get_kw("direction").and_then(Value::as_keyword),
            Some("left")
        );
        assert_eq!(
            interactions[2]
                .get_kw("overlay-position")
                .and_then(|point| point.get_kw("y"))
                .and_then(Value::as_f64),
            Some(20.0)
        );
    }

    #[test]
    fn root_shape_gets_geometry_defaults_and_transformed_points() {
        let root_id = Uuid::nil();
        let mut objects = Map::new();
        objects.insert(
            Value::Uuid(root_id),
            Value::map([
                (Value::kw("id"), Value::Uuid(root_id)),
                (Value::kw("type"), Value::kw("frame")),
                (Value::kw("x"), Value::Integer(10)),
                (Value::kw("y"), Value::Integer(20)),
                (Value::kw("width"), Value::Integer(100)),
                (Value::kw("height"), Value::Integer(50)),
                (
                    Value::kw("transform"),
                    Value::map([
                        (Value::kw("a"), Value::Double(0.0)),
                        (Value::kw("b"), Value::Double(1.0)),
                        (Value::kw("c"), Value::Double(-1.0)),
                        (Value::kw("d"), Value::Double(0.0)),
                        (Value::kw("e"), Value::Double(0.0)),
                        (Value::kw("f"), Value::Double(0.0)),
                    ]),
                ),
            ]),
        );
        let mut data = page_with(objects);
        set_key(&mut data, "nil-key", Value::Nil);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("0003-fix-root-shape"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        assert!(data.get_kw("nil-key").is_none());
        let root = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .and_then(|objects| objects.get(&Value::Uuid(root_id)))
            .expect("root");
        assert_eq!(
            root.get_kw("parent-id").and_then(Value::as_uuid),
            Some(Uuid::nil())
        );
        assert_eq!(
            root.get_kw("frame-id").and_then(Value::as_uuid),
            Some(Uuid::nil())
        );
        assert_eq!(root.get_kw("name").and_then(Value::as_str), Some("Board"));
        assert_eq!(
            root.get_kw("transform-inverse")
                .and_then(|value| { value.get_kw("a").and_then(Value::as_f64) }),
            Some(1.0)
        );
        assert_eq!(root.get_kw("proportion").and_then(Value::as_f64), Some(1.0));
        assert_eq!(root.get_kw("proportion-lock"), Some(&Value::Bool(false)));

        let selrect = root.get_kw("selrect").expect("selrect");
        assert_eq!(selrect.get_kw("width").and_then(Value::as_f64), Some(100.0));
        let Some(Value::Array(points)) = root.get_kw("points") else {
            panic!("points")
        };
        assert_eq!(points.len(), 4);
        assert_eq!(points[0].get_kw("x").and_then(Value::as_f64), Some(85.0));
        assert_eq!(points[0].get_kw("y").and_then(Value::as_f64), Some(-5.0));
    }

    #[test]
    fn legacy_3_builds_path_content_and_repairs_frames() {
        let curve_id = Uuid::from_u128(7);
        let frame_id = Uuid::from_u128(8);
        let mut objects = Map::new();
        objects.insert(
            Value::Uuid(curve_id),
            Value::map([
                (Value::kw("id"), Value::Uuid(curve_id)),
                (Value::kw("type"), Value::kw("curve")),
                (Value::kw("close?"), Value::Bool(true)),
                (
                    Value::kw("segments"),
                    Value::Array(vec![
                        Value::map([
                            (Value::kw("x"), Value::Integer(10)),
                            (Value::kw("y"), Value::Integer(10)),
                        ]),
                        Value::map([
                            (Value::kw("x"), Value::Integer(20)),
                            (Value::kw("y"), Value::Integer(10)),
                        ]),
                    ]),
                ),
            ]),
        );
        objects.insert(
            Value::Uuid(frame_id),
            Value::map([
                (Value::kw("id"), Value::Uuid(frame_id)),
                (Value::kw("type"), Value::kw("frame")),
                (Value::kw("x"), Value::Integer(1)),
                (Value::kw("y"), Value::Integer(2)),
                (Value::kw("width"), Value::Integer(3)),
                (Value::kw("height"), Value::Integer(4)),
            ]),
        );
        let mut data = page_with(objects);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-3"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let path = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .and_then(|objects| objects.get(&Value::Uuid(curve_id)))
            .expect("path");
        assert_eq!(
            path.get_kw("type").and_then(Value::as_keyword),
            Some("path")
        );
        assert!(path.get_kw("segments").is_none());
        let Some(content) = path.get_kw("content").and_then(Value::items) else {
            panic!("content")
        };
        assert_eq!(content.len(), 3);
        assert_eq!(
            content[0].get_kw("command").and_then(Value::as_keyword),
            Some("move-to")
        );
        assert_eq!(
            content[1].get_kw("command").and_then(Value::as_keyword),
            Some("line-to")
        );
        assert_eq!(
            content[2].get_kw("command").and_then(Value::as_keyword),
            Some("close-path")
        );

        let frame = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .and_then(|objects| objects.get(&Value::Uuid(frame_id)))
            .expect("frame");
        let selrect = frame.get_kw("selrect").expect("selrect");
        assert_eq!(selrect.get_kw("x").and_then(Value::as_f64), Some(1.0));
        assert_eq!(selrect.get_kw("height").and_then(Value::as_f64), Some(4.0));
        assert_eq!(
            frame
                .get_kw("points")
                .and_then(Value::items)
                .map(|items| items.len()),
            Some(4)
        );
    }

    #[test]
    fn legacy_6_repairs_zero_width_paths() {
        let shape = Value::map([
            (Value::kw("type"), Value::kw("path")),
            (
                Value::kw("points"),
                Value::Array(vec![
                    Value::map([
                        (Value::kw("x"), Value::Integer(10)),
                        (Value::kw("y"), Value::Integer(10)),
                    ]),
                    Value::map([
                        (Value::kw("x"), Value::Integer(10)),
                        (Value::kw("y"), Value::Integer(20)),
                    ]),
                ]),
            ),
            (
                Value::kw("content"),
                Value::Array(vec![
                    path_segment("move-to", &[("x", 10.0), ("y", 10.0)]),
                    path_segment("line-to", &[("x", 10.0), ("y", 20.0)]),
                ]),
            ),
            (
                Value::kw("transform"),
                Value::map([
                    (Value::kw("a"), Value::Double(2.0)),
                    (Value::kw("b"), Value::Double(0.0)),
                    (Value::kw("c"), Value::Double(0.0)),
                    (Value::kw("d"), Value::Double(2.0)),
                    (Value::kw("e"), Value::Double(0.0)),
                    (Value::kw("f"), Value::Double(0.0)),
                ]),
            ),
        ]);
        let shape = fix_line_paths(&shape);
        let selrect = shape.get_kw("selrect").expect("selrect");
        assert_eq!(selrect.get_kw("x").and_then(Value::as_f64), Some(10.0));
        assert_eq!(selrect.get_kw("width").and_then(Value::as_f64), Some(0.01));
        assert_eq!(selrect.get_kw("height").and_then(Value::as_f64), Some(10.0));
        assert_eq!(
            shape
                .get_kw("transform")
                .and_then(|value| value.get_kw("a"))
                .and_then(Value::as_f64),
            Some(1.0)
        );
        assert_eq!(
            shape
                .get_kw("points")
                .and_then(Value::items)
                .map(|items| items.len()),
            Some(4)
        );
    }

    fn object_map(entries: Vec<(Uuid, Value)>) -> Map {
        entries
            .into_iter()
            .map(|(id, shape)| (Value::Uuid(id), shape))
            .collect()
    }

    fn group_shape(id: Uuid, shapes: Option<&[Uuid]>, with_selrect: bool) -> Value {
        let mut entries = vec![
            (Value::kw("id"), Value::Uuid(id)),
            (Value::kw("type"), Value::kw("group")),
        ];
        if let Some(shapes) = shapes {
            entries.push((
                Value::kw("shapes"),
                Value::Array(shapes.iter().map(|id| Value::Uuid(*id)).collect()),
            ));
        }
        if with_selrect {
            entries.push((Value::kw("selrect"), Value::Map(Map::new())));
        }
        Value::map(entries)
    }

    fn plain_shape(id: Uuid) -> Value {
        Value::map([
            (Value::kw("id"), Value::Uuid(id)),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("selrect"), Value::Map(Map::new())),
        ])
    }

    #[test]
    fn legacy_8_removes_empty_groups_round_by_round() {
        let keep = Uuid::from_u128(20);
        let inner = Uuid::from_u128(21);
        let middle = Uuid::from_u128(22);
        let outer = Uuid::from_u128(23);
        let parent = Uuid::from_u128(24);
        let no_selrect = Uuid::from_u128(25);
        let no_shapes = Uuid::from_u128(26);
        let comp_keep = Uuid::from_u128(27);
        let comp_child = Uuid::from_u128(28);
        let comp_empty = Uuid::from_u128(29);
        let component_id = Uuid::from_u128(30);

        let page = Value::map([
            (
                Value::kw("objects"),
                Value::ObjectsMap(object_map(vec![
                    (keep, plain_shape(keep)),
                    (inner, group_shape(inner, Some(&[]), true)),
                    (middle, group_shape(middle, Some(&[inner]), true)),
                    (outer, group_shape(outer, Some(&[middle]), true)),
                    (
                        parent,
                        group_shape(parent, Some(&[no_selrect, no_shapes, keep]), true),
                    ),
                    (no_selrect, group_shape(no_selrect, Some(&[keep]), false)),
                    (no_shapes, group_shape(no_shapes, None, true)),
                ])),
            ),
            (Value::kw("drop-me"), Value::Nil),
        ]);
        let component = Value::map([(
            Value::kw("objects"),
            Value::ObjectsMap(object_map(vec![
                (comp_child, plain_shape(comp_child)),
                (comp_keep, group_shape(comp_keep, Some(&[comp_child]), true)),
                (comp_empty, group_shape(comp_empty, Some(&[]), true)),
            ])),
        )]);
        let mut data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(Value::Uuid(Uuid::nil()), page)]),
            ),
            (
                Value::kw("components"),
                Value::map([(Value::Uuid(component_id), component)]),
            ),
        ]);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-8"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let pages = data.get_kw("pages-index").expect("pages");
        let page = pages.get(&Value::Uuid(Uuid::nil())).expect("page");
        assert!(page.get_kw("drop-me").is_none());
        let objects = page.get_kw("objects").expect("objects");
        for id in [inner, middle, outer, no_selrect, no_shapes] {
            assert!(
                objects.get(&Value::Uuid(id)).is_none(),
                "group {id} should be removed"
            );
        }
        let parent = objects.get(&Value::Uuid(parent)).expect("parent");
        let shapes = parent
            .get_kw("shapes")
            .and_then(Value::items)
            .expect("shapes");
        assert_eq!(shapes.len(), 1);
        assert_eq!(shapes[0].as_uuid(), Some(keep));

        let components = data.get_kw("components").expect("components");
        let component = components
            .get(&Value::Uuid(component_id))
            .expect("component");
        let objects = component.get_kw("objects").expect("objects");
        assert!(objects.get(&Value::Uuid(comp_empty)).is_none());
        assert!(objects.get(&Value::Uuid(comp_keep)).is_some());
    }

    #[test]
    fn legacy_9_removes_orphan_groups_and_cleans_parents() {
        let keep = Uuid::from_u128(40);
        let missing = Uuid::from_u128(41);
        let orphan = Uuid::from_u128(42);
        let nested = Uuid::from_u128(43);
        let parent = Uuid::from_u128(44);
        let no_shapes = Uuid::from_u128(45);
        let comp_empty = Uuid::from_u128(46);
        let component_id = Uuid::from_u128(47);

        let page = Value::map([(
            Value::kw("objects"),
            Value::ObjectsMap(object_map(vec![
                (keep, plain_shape(keep)),
                (orphan, group_shape(orphan, Some(&[missing]), true)),
                (nested, group_shape(nested, Some(&[orphan]), true)),
                (
                    parent,
                    Value::map([
                        (Value::kw("id"), Value::Uuid(parent)),
                        (Value::kw("type"), Value::kw("frame")),
                        (
                            Value::kw("shapes"),
                            Value::Array(vec![Value::Uuid(orphan), Value::Uuid(keep)]),
                        ),
                    ]),
                ),
                (no_shapes, group_shape(no_shapes, None, true)),
            ])),
        )]);
        let component = Value::map([(
            Value::kw("objects"),
            Value::ObjectsMap(object_map(vec![(
                comp_empty,
                group_shape(comp_empty, Some(&[]), true),
            )])),
        )]);
        let mut data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(Value::Uuid(Uuid::nil()), page)]),
            ),
            (
                Value::kw("components"),
                Value::map([(Value::Uuid(component_id), component)]),
            ),
        ]);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-9"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let pages = data.get_kw("pages-index").expect("pages");
        let page = pages.get(&Value::Uuid(Uuid::nil())).expect("page");
        let objects = page.get_kw("objects").expect("objects");
        for id in [orphan, nested, no_shapes] {
            assert!(
                objects.get(&Value::Uuid(id)).is_none(),
                "group {id} should be removed"
            );
        }
        let parent = objects.get(&Value::Uuid(parent)).expect("parent");
        let shapes = parent
            .get_kw("shapes")
            .and_then(Value::items)
            .expect("shapes");
        assert_eq!(shapes.len(), 1);
        assert_eq!(shapes[0].as_uuid(), Some(keep));

        let components = data.get_kw("components").expect("components");
        let component = components
            .get(&Value::Uuid(component_id))
            .expect("component");
        let objects = component.get_kw("objects").expect("objects");
        assert!(objects.get(&Value::Uuid(comp_empty)).is_some());
    }

    #[test]
    fn legacy_11_drops_missing_frame_children() {
        let frame_id = Uuid::from_u128(7);
        let keep = Uuid::from_u128(8);
        let missing = Uuid::from_u128(9);
        let mut objects = Map::new();
        objects.insert(
            Value::Uuid(frame_id),
            Value::map([
                (Value::kw("id"), Value::Uuid(frame_id)),
                (Value::kw("type"), Value::kw("frame")),
                (
                    Value::kw("shapes"),
                    Value::Array(vec![Value::Uuid(keep), Value::Uuid(missing)]),
                ),
            ]),
        );
        objects.insert(
            Value::Uuid(keep),
            Value::map([
                (Value::kw("id"), Value::Uuid(keep)),
                (Value::kw("type"), Value::kw("rect")),
            ]),
        );
        objects.insert(
            Value::Uuid(Uuid::from_u128(10)),
            Value::map([
                (Value::kw("id"), Value::Uuid(Uuid::from_u128(10))),
                (Value::kw("type"), Value::kw("rect")),
                (
                    Value::kw("shapes"),
                    Value::Array(vec![Value::Uuid(missing)]),
                ),
            ]),
        );
        let mut data = page_with(objects);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-11"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let shapes = shape_in(&data)
            .get_kw("shapes")
            .and_then(Value::items)
            .expect("frame shapes");
        assert_eq!(shapes.len(), 1);
        assert_eq!(shapes[0].as_uuid(), Some(keep));

        let objects = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .expect("objects");
        let other = objects
            .get(&Value::Uuid(Uuid::from_u128(10)))
            .expect("other");
        assert_eq!(
            other
                .get_kw("shapes")
                .and_then(Value::items)
                .map(|items| items.len()),
            Some(1)
        );
    }

    #[test]
    fn legacy_18_removes_text_position_data() {
        let text = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(7))),
            (Value::kw("type"), Value::kw("text")),
            (
                Value::kw("position-data"),
                Value::Array(vec![Value::map([(Value::kw("text"), Value::str("old"))])]),
            ),
        ]);
        let mut data = single_shape(text);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-18"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        assert!(shape_in(&data).get_kw("position-data").is_none());
    }

    #[test]
    fn legacy_25_normalizes_non_root_selrects_and_registers_the_feature() {
        let shape_id = Uuid::from_u128(7);
        let page = Value::map([(
            Value::kw("objects"),
            Value::ObjectsMap(object_map(vec![
                (
                    shape_id,
                    Value::map([
                        (Value::kw("id"), Value::Uuid(shape_id)),
                        (Value::kw("type"), Value::kw("rect")),
                        (
                            Value::kw("selrect"),
                            Value::map([
                                (Value::kw("x"), Value::Integer(1)),
                                (Value::kw("y"), Value::Integer(2)),
                                (Value::kw("width"), Value::Integer(0)),
                                (Value::kw("height"), Value::Integer(5)),
                            ]),
                        ),
                    ]),
                ),
                (
                    Uuid::nil(),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(Uuid::nil())),
                        (Value::kw("type"), Value::kw("frame")),
                        (
                            Value::kw("selrect"),
                            Value::map([
                                (Value::kw("x"), Value::Integer(0)),
                                (Value::kw("y"), Value::Integer(0)),
                                (Value::kw("width"), Value::Integer(0)),
                                (Value::kw("height"), Value::Integer(0)),
                            ]),
                        ),
                    ]),
                ),
            ])),
        )]);
        let mut data = Value::map([(
            Value::kw("pages-index"),
            Value::map([(Value::Uuid(Uuid::nil()), page)]),
        )]);

        let outcome = migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-25"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");
        assert_eq!(outcome.features, vec!["fdata/shape-data-type".to_owned()]);

        let selrect = shape_in(&data).get_kw("selrect").expect("selrect");
        assert_eq!(selrect.get_kw("width").and_then(Value::as_f64), Some(0.01));
        assert_eq!(selrect.get_kw("height").and_then(Value::as_f64), Some(5.0));
        let root = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .and_then(|objects| objects.get(&Value::Uuid(Uuid::nil())))
            .expect("root");
        assert_eq!(
            root.get_kw("selrect")
                .and_then(|selrect| selrect.get_kw("width"))
                .and_then(Value::as_f64),
            Some(0.0)
        );
    }

    #[test]
    fn legacy_33_rebuilds_the_root_shape() {
        let root = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::nil())),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("x"), Value::Integer(5)),
            (Value::kw("y"), Value::Integer(6)),
            (Value::kw("width"), Value::Integer(50)),
            (Value::kw("height"), Value::Integer(60)),
            (Value::kw("parent-id"), Value::Uuid(Uuid::from_u128(99))),
            (
                Value::kw("selrect"),
                Value::map([
                    (Value::kw("x"), Value::Integer(1)),
                    (Value::kw("y"), Value::Integer(1)),
                    (Value::kw("width"), Value::Integer(1)),
                    (Value::kw("height"), Value::Integer(1)),
                ]),
            ),
            (Value::kw("points"), Value::Array(Vec::new())),
        ]);
        let mut objects = Map::new();
        objects.insert(Value::Uuid(Uuid::nil()), root);
        let mut data = page_with(objects);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-33"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let root = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .and_then(|objects| objects.get(&Value::Uuid(Uuid::nil())))
            .expect("root");
        assert_eq!(
            root.get_kw("parent-id").and_then(Value::as_uuid),
            Some(Uuid::nil())
        );
        assert_eq!(
            root.get_kw("frame-id").and_then(Value::as_uuid),
            Some(Uuid::nil())
        );
        assert_eq!(
            root.get_kw("selrect")
                .and_then(|selrect| selrect.get_kw("width"))
                .and_then(Value::as_f64),
            Some(50.0)
        );
        assert_eq!(
            root.get_kw("points")
                .and_then(Value::items)
                .map(|items| items.len()),
            Some(4)
        );
    }

    #[test]
    fn legacy_14_drops_default_image_fill_and_frame_thumbnail() {
        let image = Uuid::from_u128(7);
        let frame = Uuid::from_u128(8);
        let colored = Uuid::from_u128(9);
        let data = page_with(object_map(vec![
            (
                image,
                Value::map([
                    (Value::kw("id"), Value::Uuid(image)),
                    (Value::kw("type"), Value::kw("image")),
                    (Value::kw("fill-color"), Value::str("#b1b2b5")),
                    (Value::kw("fill-opacity"), Value::Integer(1)),
                    (Value::kw("frame-id"), Value::Uuid(frame)),
                ]),
            ),
            (
                frame,
                Value::map([
                    (Value::kw("id"), Value::Uuid(frame)),
                    (Value::kw("type"), Value::kw("frame")),
                    (
                        Value::kw("thumbnail"),
                        Value::map([(Value::kw("tag"), Value::str("old"))]),
                    ),
                ]),
            ),
            (
                colored,
                Value::map([
                    (Value::kw("id"), Value::Uuid(colored)),
                    (Value::kw("type"), Value::kw("image")),
                    (Value::kw("fill-color"), Value::str("#FF0000")),
                    (Value::kw("fill-opacity"), Value::Integer(1)),
                ]),
            ),
        ]));
        let mut data = data;

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-14"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let objects = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .expect("objects");
        let image = objects.get(&Value::Uuid(image)).expect("image");
        assert!(image.get_kw("fill-color").is_none());
        assert!(image.get_kw("fill-opacity").is_none());
        let frame = objects.get(&Value::Uuid(frame)).expect("frame");
        assert!(frame.get_kw("thumbnail").is_none());
        let colored = objects.get(&Value::Uuid(colored)).expect("colored");
        assert_eq!(
            colored.get_kw("fill-color").and_then(Value::as_str),
            Some("#FF0000")
        );
    }

    #[test]
    fn legacy_16_lifts_flat_fill_and_stroke_attrs() {
        let rect = Uuid::from_u128(7);
        let text = Uuid::from_u128(8);
        let data = page_with(object_map(vec![
            (
                rect,
                Value::map([
                    (Value::kw("id"), Value::Uuid(rect)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("fill-color"), Value::str("#fff")),
                    (Value::kw("fill-opacity"), Value::Nil),
                    (Value::kw("stroke-width"), Value::Integer(2)),
                ]),
            ),
            (
                text,
                Value::map([
                    (Value::kw("id"), Value::Uuid(text)),
                    (Value::kw("type"), Value::kw("text")),
                    (Value::kw("fill-color"), Value::str("#fff")),
                ]),
            ),
        ]));
        let mut data = data;

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-16"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let objects = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .expect("objects");
        let rect = objects.get(&Value::Uuid(rect)).expect("rect");
        let fills = rect.get_kw("fills").and_then(Value::items).expect("fills");
        assert_eq!(fills.len(), 1);
        assert_eq!(
            fills[0].get_kw("fill-color").and_then(Value::as_str),
            Some("#fff")
        );
        assert!(fills[0].get_kw("fill-opacity").is_none());
        let strokes = rect
            .get_kw("strokes")
            .and_then(Value::items)
            .expect("strokes");
        assert_eq!(strokes.len(), 1);
        assert_eq!(
            strokes[0].get_kw("stroke-width").and_then(Value::as_i64),
            Some(2)
        );
        let text = objects.get(&Value::Uuid(text)).expect("text");
        assert!(text.get_kw("fills").is_none());
    }

    #[test]
    fn legacy_17_clears_duplicated_default_image_fill_list() {
        let image = Uuid::from_u128(7);
        let colored = Uuid::from_u128(8);
        let data = page_with(object_map(vec![
            (
                image,
                Value::map([
                    (Value::kw("id"), Value::Uuid(image)),
                    (Value::kw("type"), Value::kw("image")),
                    (
                        Value::kw("fills"),
                        Value::Array(vec![Value::map([
                            (Value::kw("fill-color"), Value::str("#7b7d85")),
                            (Value::kw("fill-opacity"), Value::Integer(1)),
                        ])]),
                    ),
                    (Value::kw("fill-color"), Value::str("#7B7D85")),
                    (Value::kw("fill-opacity"), Value::Integer(1)),
                ]),
            ),
            (
                colored,
                Value::map([
                    (Value::kw("id"), Value::Uuid(colored)),
                    (Value::kw("type"), Value::kw("image")),
                    (
                        Value::kw("fills"),
                        Value::Array(vec![Value::map([
                            (Value::kw("fill-color"), Value::str("#FF0000")),
                            (Value::kw("fill-opacity"), Value::Integer(1)),
                        ])]),
                    ),
                    (Value::kw("fill-color"), Value::str("#FF0000")),
                    (Value::kw("fill-opacity"), Value::Integer(1)),
                ]),
            ),
        ]));
        let mut data = data;

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-17"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let objects = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .expect("objects");
        let image = objects.get(&Value::Uuid(image)).expect("image");
        assert_eq!(
            image
                .get_kw("fills")
                .and_then(Value::items)
                .map(|items| items.len()),
            Some(0)
        );
        let colored = objects.get(&Value::Uuid(colored)).expect("colored");
        assert_eq!(
            colored
                .get_kw("fills")
                .and_then(Value::items)
                .map(|items| items.len()),
            Some(1)
        );
    }

    #[test]
    fn legacy_19_drops_position_data_outside_the_text_box() {
        let inside = Uuid::from_u128(7);
        let outside = Uuid::from_u128(8);
        let points = || {
            Value::Array(vec![
                Value::map([
                    (Value::kw("x"), Value::Integer(0)),
                    (Value::kw("y"), Value::Integer(0)),
                ]),
                Value::map([
                    (Value::kw("x"), Value::Integer(100)),
                    (Value::kw("y"), Value::Integer(0)),
                ]),
                Value::map([
                    (Value::kw("x"), Value::Integer(100)),
                    (Value::kw("y"), Value::Integer(20)),
                ]),
                Value::map([
                    (Value::kw("x"), Value::Integer(0)),
                    (Value::kw("y"), Value::Integer(20)),
                ]),
            ])
        };
        let position = |y: i64| {
            Value::Array(vec![Value::map([
                (Value::kw("x"), Value::Integer(10)),
                (Value::kw("y"), Value::Integer(y)),
                (Value::kw("width"), Value::Integer(10)),
                (Value::kw("height"), Value::Integer(10)),
            ])])
        };
        let data = page_with(object_map(vec![
            (
                inside,
                Value::map([
                    (Value::kw("id"), Value::Uuid(inside)),
                    (Value::kw("type"), Value::kw("text")),
                    (Value::kw("points"), points()),
                    (Value::kw("position-data"), position(30)),
                ]),
            ),
            (
                outside,
                Value::map([
                    (Value::kw("id"), Value::Uuid(outside)),
                    (Value::kw("type"), Value::kw("text")),
                    (Value::kw("points"), points()),
                    (Value::kw("position-data"), position(100)),
                ]),
            ),
        ]));
        let mut data = data;

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-19"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let objects = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .expect("objects");
        assert!(objects
            .get(&Value::Uuid(inside))
            .expect("inside")
            .get_kw("position-data")
            .is_some());
        assert!(objects
            .get(&Value::Uuid(outside))
            .expect("outside")
            .get_kw("position-data")
            .is_none());
    }

    #[test]
    fn legacy_28_recomputes_frame_ids_from_parents() {
        let frame = Uuid::from_u128(10);
        let group = Uuid::from_u128(11);
        let child = Uuid::from_u128(12);
        let wrong = Uuid::from_u128(99);
        let data = page_with(object_map(vec![
            (
                Uuid::nil(),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::nil())),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("parent-id"), Value::Uuid(Uuid::nil())),
                    (Value::kw("frame-id"), Value::Uuid(Uuid::nil())),
                ]),
            ),
            (
                frame,
                Value::map([
                    (Value::kw("id"), Value::Uuid(frame)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("parent-id"), Value::Uuid(Uuid::nil())),
                    (Value::kw("frame-id"), Value::Uuid(Uuid::nil())),
                ]),
            ),
            (
                group,
                Value::map([
                    (Value::kw("id"), Value::Uuid(group)),
                    (Value::kw("type"), Value::kw("group")),
                    (Value::kw("parent-id"), Value::Uuid(frame)),
                    (Value::kw("frame-id"), Value::Uuid(frame)),
                ]),
            ),
            (
                child,
                Value::map([
                    (Value::kw("id"), Value::Uuid(child)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(group)),
                    (Value::kw("frame-id"), Value::Uuid(wrong)),
                ]),
            ),
        ]));
        let mut data = data;

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-28"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let objects = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .expect("objects");
        assert_eq!(
            objects
                .get(&Value::Uuid(child))
                .expect("child")
                .get_kw("frame-id")
                .and_then(Value::as_uuid),
            Some(frame)
        );
    }

    #[test]
    fn legacy_29_clears_invalid_text_reference_ids() {
        let text = Uuid::from_u128(7);
        let file_id = Uuid::from_u128(50);
        let content = Value::map([
            (Value::kw("type"), Value::str("root")),
            (
                Value::kw("children"),
                Value::Array(vec![Value::map([
                    (Value::kw("type"), Value::str("paragraph")),
                    (Value::kw("typography-ref-file"), Value::str("bad")),
                    (
                        Value::kw("children"),
                        Value::Array(vec![Value::map([
                            (Value::kw("text"), Value::str("hi")),
                            (Value::kw("typography-ref-id"), Value::str("bad")),
                            (Value::kw("fill-color-ref-file"), Value::Uuid(file_id)),
                        ])]),
                    ),
                ])]),
            ),
        ]);
        let data = page_with(object_map(vec![(
            text,
            Value::map([
                (Value::kw("id"), Value::Uuid(text)),
                (Value::kw("type"), Value::kw("text")),
                (Value::kw("content"), content),
            ]),
        )]));
        let mut data = data;

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-29"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let content = shape_in(&data).get_kw("content").expect("content");
        let paragraph = content
            .get_kw("children")
            .and_then(Value::items)
            .and_then(|items| items.first().copied())
            .expect("paragraph");
        assert_eq!(paragraph.get_kw("typography-ref-file"), Some(&Value::Nil));
        let leaf = paragraph
            .get_kw("children")
            .and_then(Value::items)
            .and_then(|items| items.first().copied())
            .expect("leaf");
        assert_eq!(leaf.get_kw("typography-ref-id"), Some(&Value::Nil));
        assert_eq!(
            leaf.get_kw("fill-color-ref-file").and_then(Value::as_uuid),
            Some(file_id)
        );
    }

    #[test]
    fn legacy_43_filters_fills_and_stringifies_text_numbers() {
        let text = Uuid::from_u128(7);
        let content = Value::map([
            (Value::kw("type"), Value::str("root")),
            (
                Value::kw("children"),
                Value::Array(vec![Value::map([
                    (Value::kw("type"), Value::str("paragraph")),
                    (
                        Value::kw("children"),
                        Value::Array(vec![Value::map([
                            (Value::kw("text"), Value::str("hi")),
                            (
                                Value::kw("fills"),
                                Value::Array(vec![
                                    Value::map([
                                        (Value::kw("fill-color"), Value::str("#000000")),
                                        (Value::kw("fill-opacity"), Value::Integer(1)),
                                    ]),
                                    Value::map([(Value::kw("fill-opacity"), Value::Integer(1))]),
                                ]),
                            ),
                            (Value::kw("font-size"), Value::Integer(12)),
                            (Value::kw("font-weight"), Value::Double(700.0)),
                            (Value::kw("font-style"), Value::Nil),
                        ])]),
                    ),
                ])]),
            ),
        ]);
        let data = page_with(object_map(vec![(
            text,
            Value::map([
                (Value::kw("id"), Value::Uuid(text)),
                (Value::kw("type"), Value::kw("text")),
                (Value::kw("content"), content),
            ]),
        )]));
        let mut data = data;

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-43"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let content = shape_in(&data).get_kw("content").expect("content");
        let paragraph = content
            .get_kw("children")
            .and_then(Value::items)
            .and_then(|items| items.first().copied())
            .expect("paragraph");
        let leaf = paragraph
            .get_kw("children")
            .and_then(Value::items)
            .and_then(|items| items.first().copied())
            .expect("leaf");
        assert_eq!(
            leaf.get_kw("fills")
                .and_then(Value::items)
                .map(|items| items.len()),
            Some(1)
        );
        assert_eq!(leaf.get_kw("font-size").and_then(Value::as_str), Some("12"));
        assert_eq!(
            leaf.get_kw("font-weight").and_then(Value::as_str),
            Some("700")
        );
        assert!(leaf.get_kw("font-style").is_none());
    }

    #[test]
    fn legacy_44_turns_string_shadow_colors_into_maps() {
        let shape = Uuid::from_u128(7);
        let shadow = |with_blur: bool| {
            let mut entries = vec![
                (Value::kw("id"), Value::Nil),
                (Value::kw("style"), Value::kw("drop-shadow")),
                (Value::kw("offset-x"), Value::Integer(1)),
                (Value::kw("offset-y"), Value::Integer(2)),
                (Value::kw("spread"), Value::Integer(0)),
                (Value::kw("hidden"), Value::Bool(false)),
                (Value::kw("color"), Value::str("#000000")),
            ];
            if with_blur {
                entries.push((Value::kw("blur"), Value::Integer(3)));
            }
            Value::map(entries)
        };
        let data = page_with(object_map(vec![(
            shape,
            Value::map([
                (Value::kw("id"), Value::Uuid(shape)),
                (Value::kw("type"), Value::kw("rect")),
                (
                    Value::kw("shadow"),
                    Value::Array(vec![shadow(true), shadow(false)]),
                ),
            ]),
        )]));
        let mut data = data;

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-44"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let shadows = shape_in(&data)
            .get_kw("shadow")
            .and_then(Value::items)
            .expect("shadows");
        assert_eq!(shadows.len(), 1);
        let color = shadows[0].get_kw("color").expect("color");
        assert_eq!(
            color.get_kw("color").and_then(Value::as_str),
            Some("#000000")
        );
        assert_eq!(color.get_kw("opacity").and_then(Value::as_i64), Some(1));
    }

    #[test]
    fn legacy_45_fills_parent_and_frame_defaults() {
        let orphan = Uuid::from_u128(7);
        let frame = Uuid::from_u128(8);
        let child = Uuid::from_u128(9);
        let data = page_with(object_map(vec![
            (
                orphan,
                Value::map([
                    (Value::kw("id"), Value::Uuid(orphan)),
                    (Value::kw("type"), Value::kw("rect")),
                ]),
            ),
            (
                child,
                Value::map([
                    (Value::kw("id"), Value::Uuid(child)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("frame-id"), Value::Uuid(frame)),
                    (Value::kw("parent-id"), Value::Nil),
                ]),
            ),
        ]));
        let mut data = data;

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-45"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let objects = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .expect("objects");
        let orphan = objects.get(&Value::Uuid(orphan)).expect("orphan");
        assert_eq!(
            orphan.get_kw("frame-id").and_then(Value::as_uuid),
            Some(Uuid::nil())
        );
        assert_eq!(
            orphan.get_kw("parent-id").and_then(Value::as_uuid),
            Some(Uuid::nil())
        );
        let child = objects.get(&Value::Uuid(child)).expect("child");
        assert_eq!(
            child.get_kw("parent-id").and_then(Value::as_uuid),
            Some(frame)
        );
    }

    #[test]
    fn legacy_46_removes_thumbnails_from_pages_and_components() {
        let page_shape = Uuid::from_u128(7);
        let comp_shape = Uuid::from_u128(8);
        let component_id = Uuid::from_u128(9);
        let page = Value::map([(
            Value::kw("objects"),
            Value::ObjectsMap(object_map(vec![(
                page_shape,
                Value::map([
                    (Value::kw("id"), Value::Uuid(page_shape)),
                    (Value::kw("type"), Value::kw("frame")),
                    (
                        Value::kw("thumbnail"),
                        Value::map([(Value::kw("tag"), Value::str("old"))]),
                    ),
                ]),
            )])),
        )]);
        let component = Value::map([(
            Value::kw("objects"),
            Value::ObjectsMap(object_map(vec![(
                comp_shape,
                Value::map([
                    (Value::kw("id"), Value::Uuid(comp_shape)),
                    (Value::kw("type"), Value::kw("frame")),
                    (
                        Value::kw("thumbnail"),
                        Value::map([(Value::kw("tag"), Value::str("old"))]),
                    ),
                ]),
            )])),
        )]);
        let mut data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(Value::Uuid(Uuid::nil()), page)]),
            ),
            (
                Value::kw("components"),
                Value::map([(Value::Uuid(component_id), component)]),
            ),
        ]);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-46"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let page = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .expect("page");
        assert!(page
            .get_kw("objects")
            .and_then(|objects| objects.get(&Value::Uuid(page_shape)))
            .expect("page shape")
            .get_kw("thumbnail")
            .is_none());
        let component = data
            .get_kw("components")
            .and_then(|components| components.get(&Value::Uuid(component_id)))
            .expect("component");
        assert!(component
            .get_kw("objects")
            .and_then(|objects| objects.get(&Value::Uuid(comp_shape)))
            .expect("component shape")
            .get_kw("thumbnail")
            .is_none());
    }

    #[test]
    fn legacy_49_unhides_interaction_shapes() {
        let source = Uuid::from_u128(1);
        let destination = Uuid::from_u128(2);
        let plain = Uuid::from_u128(3);
        let empty = Uuid::from_u128(4);
        let mut objects = Map::new();
        objects.insert(
            Value::Uuid(source),
            Value::map([
                (Value::kw("id"), Value::Uuid(source)),
                (Value::kw("type"), Value::kw("rect")),
                (
                    Value::kw("interactions"),
                    Value::Array(vec![Value::map([(
                        Value::kw("destination"),
                        Value::Uuid(destination),
                    )])]),
                ),
                (Value::kw("hide-in-viewer"), Value::Bool(true)),
            ]),
        );
        for (id, interactions) in [
            (destination, None),
            (plain, None),
            (empty, Some(Value::Array(Vec::new()))),
        ] {
            let mut entries = vec![
                (Value::kw("id"), Value::Uuid(id)),
                (Value::kw("type"), Value::kw("rect")),
                (Value::kw("hide-in-viewer"), Value::Bool(true)),
            ];
            if let Some(interactions) = interactions {
                entries.push((Value::kw("interactions"), interactions));
            }
            objects.insert(Value::Uuid(id), Value::map(entries));
        }
        let mut data = page_with(objects);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-49"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let objects = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .expect("objects");
        for id in [source, destination, empty] {
            assert!(
                objects
                    .get(&Value::Uuid(id))
                    .expect("shape")
                    .get_kw("hide-in-viewer")
                    .is_none(),
                "shape {id} should be unhidden"
            );
        }
        assert!(matches!(
            objects
                .get(&Value::Uuid(plain))
                .expect("plain")
                .get_kw("hide-in-viewer"),
            Some(Value::Bool(true))
        ));
    }

    #[test]
    fn legacy_50_normalizes_path_segment_params() {
        let path = Uuid::from_u128(7);
        let content = Value::List(vec![
            Value::map([
                (Value::kw("command"), Value::kw("curve-to")),
                (
                    Value::kw("params"),
                    Value::map([
                        (Value::kw("x"), Value::Integer(1)),
                        (Value::kw("y"), Value::Integer(2)),
                    ]),
                ),
            ]),
            Value::map([
                (Value::kw("command"), Value::kw("line-to")),
                (
                    Value::kw("params"),
                    Value::Array(vec![
                        Value::kw("x"),
                        Value::Integer(10),
                        Value::kw("y"),
                        Value::Integer(20),
                    ]),
                ),
            ]),
        ]);
        let data = page_with(object_map(vec![(
            path,
            Value::map([
                (Value::kw("id"), Value::Uuid(path)),
                (Value::kw("type"), Value::kw("path")),
                (Value::kw("content"), content),
            ]),
        )]));
        let mut data = data;

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-50"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let content = shape_in(&data).get_kw("content").expect("content");
        let Value::List(segments) = content else {
            panic!("content should stay a list");
        };
        let curve = segments[0]
            .get_kw("params")
            .and_then(Value::as_map)
            .expect("curve params");
        for key in ["c1x", "c2x"] {
            assert_eq!(curve.get_kw(key).and_then(Value::as_i64), Some(1));
        }
        for key in ["c1y", "c2y"] {
            assert_eq!(curve.get_kw(key).and_then(Value::as_i64), Some(2));
        }
        let line = segments[1]
            .get_kw("params")
            .and_then(Value::as_map)
            .expect("line params");
        assert_eq!(line.get_kw("x").and_then(Value::as_i64), Some(10));
        assert_eq!(line.get_kw("y").and_then(Value::as_i64), Some(20));
    }

    #[test]
    fn legacy_48_keeps_swap_slots_only_on_subcopy_heads() {
        let slot = Uuid::from_u128(42);
        let swap_slot = Value::kw(format!("swap-slot-{slot}"));
        let subcopy = Uuid::from_u128(7);
        let orphan = Uuid::from_u128(8);
        let mut data = page_with(object_map(vec![
            (
                subcopy,
                Value::map([
                    (Value::kw("id"), Value::Uuid(subcopy)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("component-id"), Value::Uuid(Uuid::from_u128(9))),
                    (Value::kw("shape-ref"), Value::Uuid(Uuid::from_u128(10))),
                    (
                        Value::kw("touched"),
                        Value::Array(vec![swap_slot.clone(), Value::kw("geometry")]),
                    ),
                ]),
            ),
            (
                orphan,
                Value::map([
                    (Value::kw("id"), Value::Uuid(orphan)),
                    (Value::kw("type"), Value::kw("rect")),
                    (
                        Value::kw("touched"),
                        Value::Array(vec![swap_slot, Value::kw("geometry")]),
                    ),
                ]),
            ),
        ]));

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-48"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let objects = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .expect("objects");
        let subcopy_touched = objects
            .get(&Value::Uuid(subcopy))
            .and_then(|shape| shape.get_kw("touched"))
            .and_then(Value::items)
            .expect("subcopy touched");
        assert_eq!(subcopy_touched.len(), 2);
        let orphan_touched = objects
            .get(&Value::Uuid(orphan))
            .and_then(|shape| shape.get_kw("touched"))
            .and_then(Value::items)
            .expect("orphan touched");
        assert_eq!(orphan_touched.len(), 1);
        assert_eq!(
            orphan_touched.first().and_then(|item| item.as_keyword()),
            Some("geometry")
        );
    }

    #[test]
    fn legacy_51_filters_invalid_library_colors() {
        let valid_id = Uuid::from_u128(1);
        let invalid_id = Uuid::from_u128(2);
        let mut data = Value::map([(
            Value::kw("colors"),
            Value::map([
                (
                    Value::Uuid(valid_id),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(valid_id)),
                        (Value::kw("name"), Value::str("Ink")),
                        (Value::kw("color"), Value::str("#000000")),
                    ]),
                ),
                (
                    Value::Uuid(invalid_id),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(invalid_id)),
                        (Value::kw("name"), Value::str("Broken")),
                    ]),
                ),
            ]),
        )]);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-51"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let colors = data
            .get_kw("colors")
            .and_then(Value::as_map)
            .expect("colors");
        assert!(colors.get(&Value::Uuid(valid_id)).is_some());
        assert!(colors.get(&Value::Uuid(invalid_id)).is_none());
    }

    #[test]
    fn legacy_55_moves_page_options_without_overwriting_targets() {
        let flow_id = Uuid::from_u128(3);
        let page = Value::map([
            (Value::kw("objects"), Value::ObjectsMap(Map::new())),
            (Value::kw("background"), Value::str("#ffffff")),
            (
                Value::kw("options"),
                Value::map([
                    (
                        Value::kw("saved-grids"),
                        Value::Array(vec![Value::kw("new-grid")]),
                    ),
                    (Value::kw("background"), Value::str("#ff0000")),
                    (Value::kw("guides"), Value::Array(vec![Value::Integer(12)])),
                    (
                        Value::kw("flows"),
                        Value::Array(vec![Value::map([
                            (Value::kw("id"), Value::Uuid(flow_id)),
                            (Value::kw("name"), Value::str("Flow")),
                        ])]),
                    ),
                ]),
            ),
        ]);
        let mut data = Value::map([(
            Value::kw("pages-index"),
            Value::map([(Value::Uuid(Uuid::nil()), page)]),
        )]);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-55"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let page = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .expect("page");
        assert_eq!(
            page.get_kw("background").and_then(Value::as_str),
            Some("#ffffff")
        );
        assert_eq!(
            page.get_kw("default-grids")
                .and_then(Value::items)
                .and_then(|items| items.first().copied())
                .and_then(Value::as_keyword),
            Some("new-grid")
        );
        assert_eq!(
            page.get_kw("guides")
                .and_then(Value::items)
                .and_then(|items| items.first().copied())
                .and_then(Value::as_i64),
            Some(12)
        );
        assert!(page
            .get_kw("flows")
            .and_then(|flows| flows.get(&Value::Uuid(flow_id)))
            .is_some());
    }

    #[test]
    fn legacy_56_filters_shape_and_text_fills_and_drops_nil_shape_ref() {
        let text_id = Uuid::from_u128(7);
        let content = Value::map([
            (Value::kw("type"), Value::str("root")),
            (
                Value::kw("children"),
                Value::Array(vec![Value::map([
                    (Value::kw("type"), Value::str("paragraph")),
                    (
                        Value::kw("children"),
                        Value::Array(vec![Value::map([
                            (Value::kw("text"), Value::str("hi")),
                            (
                                Value::kw("fills"),
                                Value::Array(vec![
                                    Value::map([
                                        (Value::kw("fill-color"), Value::str("#000000")),
                                        (Value::kw("fill-opacity"), Value::Integer(1)),
                                    ]),
                                    Value::map([(Value::kw("fill-opacity"), Value::Integer(1))]),
                                ]),
                            ),
                        ])]),
                    ),
                ])]),
            ),
        ]);
        let mut data = page_with(object_map(vec![(
            text_id,
            Value::map([
                (Value::kw("id"), Value::Uuid(text_id)),
                (Value::kw("type"), Value::kw("text")),
                (Value::kw("shape-ref"), Value::Nil),
                (
                    Value::kw("fills"),
                    Value::Array(vec![
                        Value::map([
                            (Value::kw("fill-color"), Value::str("#111111")),
                            (Value::kw("fill-opacity"), Value::Integer(1)),
                        ]),
                        Value::map([(Value::kw("fill-opacity"), Value::Integer(1))]),
                    ]),
                ),
                (Value::kw("content"), content),
            ]),
        )]));

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-56"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let shape = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(Uuid::nil())))
            .and_then(|page| page.get_kw("objects"))
            .and_then(|objects| objects.get(&Value::Uuid(text_id)))
            .expect("shape");
        assert!(shape.get_kw("shape-ref").is_none());
        assert_eq!(
            shape
                .get_kw("fills")
                .and_then(Value::items)
                .map(|items| items.len()),
            Some(1)
        );
        let leaf = shape
            .get_kw("content")
            .and_then(|content| content.get_kw("children"))
            .and_then(Value::items)
            .and_then(|items| items.first().copied())
            .and_then(|paragraph| paragraph.get_kw("children"))
            .and_then(Value::items)
            .and_then(|items| items.first().copied())
            .expect("leaf");
        assert_eq!(
            leaf.get_kw("fills")
                .and_then(Value::items)
                .map(|items| items.len()),
            Some(1)
        );
    }

    #[test]
    fn legacy_57_removes_nil_pages_and_normalizes_comment_positions() {
        let page_id = Uuid::from_u128(1);
        let first = Uuid::from_u128(2);
        let second = Uuid::from_u128(3);
        let third = Uuid::from_u128(4);
        let page = Value::map([
            (Value::kw("objects"), Value::ObjectsMap(Map::new())),
            (
                Value::kw("comment-thread-positions"),
                Value::map([
                    (
                        Value::Uuid(first),
                        Value::map([(
                            Value::kw("position"),
                            Value::map([
                                (Value::kw("x"), Value::Integer(10)),
                                (Value::kw("y"), Value::Double(20.5)),
                            ]),
                        )]),
                    ),
                    (
                        Value::Uuid(second),
                        Value::map([(
                            Value::kw("position"),
                            Value::tagged(
                                "point",
                                Value::map([
                                    (Value::kw("x"), Value::Integer(1)),
                                    (Value::kw("y"), Value::Integer(2)),
                                ]),
                            ),
                        )]),
                    ),
                    (
                        Value::Uuid(third),
                        Value::map([(
                            Value::kw("position"),
                            Value::map([(Value::kw("x"), Value::str("bad"))]),
                        )]),
                    ),
                ]),
            ),
        ]);
        let mut data = Value::map([
            (
                Value::kw("pages"),
                Value::Array(vec![page.clone(), Value::Nil]),
            ),
            (
                Value::kw("pages-index"),
                Value::map([(Value::Nil, Value::map([])), (Value::Uuid(page_id), page)]),
            ),
        ]);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-57"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        assert_eq!(
            data.get_kw("pages")
                .and_then(Value::items)
                .map(|pages| pages.len()),
            Some(1)
        );
        let pages = data
            .get_kw("pages-index")
            .and_then(Value::as_map)
            .expect("pages-index");
        assert!(pages.get(&Value::Nil).is_none());
        let positions = pages
            .get(&Value::Uuid(page_id))
            .and_then(|page| page.get_kw("comment-thread-positions"))
            .expect("positions");
        for id in [first, second] {
            let position = positions
                .get(&Value::Uuid(id))
                .and_then(|entry| entry.get_kw("position"))
                .expect("position");
            assert_eq!(position.tag(), Some("point"));
        }
        let first_position = positions
            .get(&Value::Uuid(first))
            .and_then(|entry| entry.get_kw("position"))
            .expect("first position");
        assert_eq!(first_position.get_kw("x").and_then(Value::as_i64), Some(10));
        assert_eq!(
            first_position.get_kw("y").and_then(Value::as_f64),
            Some(20.5)
        );
        let third_position = positions
            .get(&Value::Uuid(third))
            .and_then(|entry| entry.get_kw("position"))
            .expect("third position");
        assert_eq!(third_position.get_kw("x").and_then(Value::as_i64), Some(0));
        assert_eq!(third_position.get_kw("y").and_then(Value::as_i64), Some(0));
    }

    #[test]
    fn migration_0016_copies_fills_from_position_data_to_text_leaves() {
        let text_id = Uuid::from_u128(7);
        let leaf = |text: &str| {
            Value::map([
                (Value::kw("text"), Value::str(text)),
                (Value::kw("font-size"), Value::str("12")),
            ])
        };
        let content = Value::map([
            (Value::kw("type"), Value::str("root")),
            (
                Value::kw("children"),
                Value::Array(vec![Value::map([
                    (Value::kw("type"), Value::str("paragraph")),
                    (
                        Value::kw("children"),
                        Value::Array(vec![leaf("first"), leaf("second")]),
                    ),
                ])]),
            ),
        ]);
        let fill = |color: &str| {
            Value::map([
                (Value::kw("fill-color"), Value::str(color)),
                (Value::kw("fill-opacity"), Value::Integer(1)),
            ])
        };
        let mut data = page_with(object_map(vec![(
            text_id,
            Value::map([
                (Value::kw("id"), Value::Uuid(text_id)),
                (Value::kw("type"), Value::kw("text")),
                (Value::kw("content"), content),
                (
                    Value::kw("position-data"),
                    Value::Array(vec![
                        Value::map([(Value::kw("fills"), Value::Array(vec![fill("#111111")]))]),
                        Value::map([(Value::kw("fills"), Value::Array(vec![fill("#222222")]))]),
                    ]),
                ),
            ]),
        )]));

        migrate_file(
            Some(FILE_VERSION),
            &all_but("0016-copy-fills-from-position-data-to-text-node"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let content = shape_in(&data).get_kw("content").expect("content");
        let leaves = content
            .get_kw("children")
            .and_then(Value::items)
            .and_then(|items| items.first().copied())
            .and_then(|paragraph| paragraph.get_kw("children"))
            .and_then(Value::items)
            .expect("leaves");
        for (index, color) in ["#111111", "#222222"].iter().enumerate() {
            let fills = leaves[index]
                .get_kw("fills")
                .and_then(Value::items)
                .expect("fills");
            assert_eq!(
                fills[0].get_kw("fill-color").and_then(Value::as_str),
                Some(*color)
            );
        }
    }

    #[test]
    fn migration_0027_builds_tokens_status_from_active_legacy_themes() {
        let set_id = Uuid::from_u128(11);
        let theme_id = Uuid::from_u128(12);
        let token_set = Value::tagged(
            "penpot/token-set",
            Value::map([
                (Value::kw("id"), Value::Uuid(set_id)),
                (Value::kw("name"), Value::str("Base")),
                (Value::kw("tokens"), Value::map([])),
            ]),
        );
        let theme = Value::tagged(
            "penpot/token-theme",
            Value::map([
                (Value::kw("id"), Value::Uuid(theme_id)),
                (Value::kw("name"), Value::str("Dark")),
                (Value::kw("group"), Value::str("Group")),
                (
                    Value::kw("sets"),
                    Value::Set(Set::from_iter([Value::str("Base")])),
                ),
            ]),
        );
        let mut data = Value::map([(
            Value::kw("tokens-lib"),
            Value::tagged(
                "penpot/tokens-lib",
                Value::map([
                    (
                        Value::kw("sets"),
                        Value::map([(Value::str("Base"), token_set)]),
                    ),
                    (
                        Value::kw("themes"),
                        Value::map([(
                            Value::str("Group"),
                            Value::map([(Value::str("Dark"), theme)]),
                        )]),
                    ),
                    (
                        Value::kw("active-themes"),
                        Value::Set(Set::from_iter([Value::str("Group/Dark")])),
                    ),
                ]),
            ),
        )]);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("0027-separate-tokens-status"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let status = data.get_kw("tokens-status").expect("tokens-status");
        assert_eq!(status.tag(), Some("penpot/tokens-status/v1"));
        let payload = status_fields(status);
        let theme_ids = payload
            .get_kw("active-theme-ids")
            .and_then(Value::items)
            .expect("theme ids");
        assert_eq!(theme_ids, [&Value::Uuid(theme_id)]);
        let set_ids = payload
            .get_kw("active-set-ids")
            .and_then(Value::items)
            .expect("set ids");
        assert_eq!(set_ids, [&Value::Uuid(set_id)]);
    }

    fn status_fields(value: &Value) -> &Map {
        let Value::Tagged { rep, .. } = value else {
            panic!("tokens status must stay tagged");
        };
        let Value::List(items) = &**rep else {
            panic!("tokens status rep must be a list");
        };
        items[0].as_map().expect("tokens status payload")
    }

    fn token_set(name: &str, id: Uuid) -> Value {
        Value::tagged(
            "penpot/token-set/v2",
            Value::List(vec![Value::map([
                (Value::kw("id"), Value::Uuid(id)),
                (Value::kw("name"), Value::str(name)),
                (Value::kw("tokens"), Value::map([])),
            ])]),
        )
    }

    fn token_set_fields(value: &Value) -> &Map {
        let Value::Tagged { rep, .. } = value else {
            panic!("token set must stay tagged");
        };
        let Value::List(items) = &**rep else {
            panic!("token set rep must stay a list");
        };
        items[0].as_map().expect("token set payload")
    }

    #[test]
    fn migration_0014_renumbers_duplicate_token_set_ids() {
        let shared = Uuid::from_u128(31);
        let mut data = Value::map([(
            Value::kw("tokens-lib"),
            Value::tagged(
                "penpot/tokens-lib/v1.4",
                Value::List(vec![
                    Value::map([(
                        Value::str("G-Group"),
                        Value::map([
                            (Value::str("S-One"), token_set("one", shared)),
                            (Value::str("S-Two"), token_set("two", shared)),
                        ]),
                    )]),
                    Value::map([]),
                    Value::Set(Set::new()),
                ]),
            ),
        )]);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("0014-fix-tokens-lib-duplicate-ids"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let lib = data.get_kw("tokens-lib").expect("lib");
        assert_eq!(lib.tag(), Some("penpot/tokens-lib/v1.4"));
        let Value::Tagged { rep, .. } = lib else {
            panic!("lib must stay tagged");
        };
        let Value::List(items) = &**rep else {
            panic!("lib rep must stay a list");
        };
        let group = items[0].get(&Value::str("G-Group")).expect("group");
        let one = group.get(&Value::str("S-One")).expect("one");
        let two = group.get(&Value::str("S-Two")).expect("two");
        assert_eq!(
            token_set_fields(one).get_kw("id").and_then(Value::as_uuid),
            Some(shared)
        );
        let fresh = token_set_fields(two)
            .get_kw("id")
            .and_then(Value::as_uuid)
            .expect("fresh id");
        assert_ne!(fresh, shared);
        assert_eq!(
            token_set_fields(two).get_kw("name").and_then(Value::as_str),
            Some("two")
        );
    }

    #[test]
    fn migration_0014_keeps_unique_ids_in_map_shaped_libs() {
        let first = Uuid::from_u128(51);
        let second = Uuid::from_u128(52);
        let mut data = Value::map([(
            Value::kw("tokens-lib"),
            Value::tagged(
                "penpot/tokens-lib",
                Value::map([
                    (
                        Value::kw("sets"),
                        Value::map([
                            (Value::str("S-One"), token_set("one", first)),
                            (Value::str("S-Two"), token_set("two", second)),
                        ]),
                    ),
                    (Value::kw("themes"), Value::map([])),
                    (Value::kw("active-themes"), Value::Set(Set::new())),
                ]),
            ),
        )]);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("0014-fix-tokens-lib-duplicate-ids"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let lib = data.get_kw("tokens-lib").expect("lib");
        assert_eq!(lib.tag(), Some("penpot/tokens-lib"));
        assert!(matches!(lib, Value::Tagged { rep, .. } if matches!(&**rep, Value::Map(_))));
        let sets = lib.get_kw("sets").expect("sets");
        let one = sets.get(&Value::str("S-One")).expect("one");
        let two = sets.get(&Value::str("S-Two")).expect("two");
        assert_eq!(
            token_set_fields(one).get_kw("id").and_then(Value::as_uuid),
            Some(first)
        );
        assert_eq!(
            token_set_fields(two).get_kw("id").and_then(Value::as_uuid),
            Some(second)
        );
    }

    #[test]
    fn migration_0014_tolerates_missing_or_empty_tokens_lib() {
        let mut data = page_with(Map::new());
        migrate_file(
            Some(FILE_VERSION),
            &all_but("0014-fix-tokens-lib-duplicate-ids"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate without a tokens lib");

        let mut data = Value::map([(Value::kw("tokens-lib"), Value::map([]))]);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("0014-fix-tokens-lib-duplicate-ids"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate without sets");
        assert!(data.get_kw("tokens-lib").expect("lib").is_map());
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "the fixture spells out every shape in the copy graph"
    )]
    fn migration_legacy_62_detaches_instance_with_self_shape_ref() {
        let root = Uuid::nil();
        let head = Uuid::from_u128(201);
        let child = Uuid::from_u128(202);
        let cycle = Uuid::from_u128(203);
        let nested = Uuid::from_u128(204);
        let nested_child = Uuid::from_u128(205);
        let component_id = Uuid::from_u128(206);
        let objects = object_map(vec![
            (
                root,
                Value::map([
                    (Value::kw("id"), Value::Uuid(root)),
                    (Value::kw("type"), Value::kw("frame")),
                ]),
            ),
            (
                head,
                Value::map([
                    (Value::kw("id"), Value::Uuid(head)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("parent-id"), Value::Uuid(root)),
                    (Value::kw("component-id"), Value::Uuid(component_id)),
                    (Value::kw("component-file"), Value::Uuid(component_id)),
                    (Value::kw("component-root"), Value::Bool(true)),
                    (Value::kw("shape-ref"), Value::Uuid(Uuid::from_u128(207))),
                    (Value::kw("touched"), Value::Set(Set::new())),
                    (Value::kw("shapes"), Value::List(vec![Value::Uuid(child)])),
                ]),
            ),
            (
                child,
                Value::map([
                    (Value::kw("id"), Value::Uuid(child)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(head)),
                    (Value::kw("shape-ref"), Value::Uuid(Uuid::from_u128(208))),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(cycle), Value::Uuid(nested)]),
                    ),
                ]),
            ),
            (
                cycle,
                Value::map([
                    (Value::kw("id"), Value::Uuid(cycle)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(child)),
                    (Value::kw("shape-ref"), Value::Uuid(cycle)),
                ]),
            ),
            (
                nested,
                Value::map([
                    (Value::kw("id"), Value::Uuid(nested)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(child)),
                    (Value::kw("component-id"), Value::Uuid(Uuid::from_u128(209))),
                    (Value::kw("shape-ref"), Value::Uuid(Uuid::from_u128(210))),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(nested_child)]),
                    ),
                ]),
            ),
            (
                nested_child,
                Value::map([
                    (Value::kw("id"), Value::Uuid(nested_child)),
                    (Value::kw("parent-id"), Value::Uuid(nested)),
                    (Value::kw("shape-ref"), Value::Uuid(Uuid::from_u128(211))),
                ]),
            ),
        ]);
        let mut data = Value::map([(
            Value::kw("components"),
            Value::map([(
                Value::Uuid(component_id),
                Value::map([
                    (Value::kw("id"), Value::Uuid(component_id)),
                    (Value::kw("deleted"), Value::Bool(true)),
                    (Value::kw("objects"), Value::ObjectsMap(objects)),
                ]),
            )]),
        )]);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-62"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let component = data
            .get_kw("components")
            .and_then(|items| items.get(&Value::Uuid(component_id)))
            .expect("component");
        let objects = component.get_kw("objects").expect("objects");
        assert!(matches!(objects, Value::ObjectsMap(_)));
        for id in [head, child, cycle] {
            let shape = objects.get(&Value::Uuid(id)).expect("detached shape");
            for key in [
                "component-id",
                "component-file",
                "component-root",
                "main-instance",
                "remote-synced",
                "shape-ref",
                "touched",
            ] {
                assert!(shape.get_kw(key).is_none(), "{key} stays detached");
            }
            assert_eq!(shape.get_kw("id").and_then(Value::as_uuid), Some(id));
        }
        let nested_shape = objects.get(&Value::Uuid(nested)).expect("nested head");
        assert!(nested_shape.get_kw("component-id").is_some());
        let nested_child_shape = objects
            .get(&Value::Uuid(nested_child))
            .expect("nested child");
        assert!(nested_child_shape.get_kw("shape-ref").is_some());
    }

    #[test]
    fn migration_legacy_62_keeps_acyclic_components() {
        let component_id = Uuid::from_u128(221);
        let head = Uuid::from_u128(222);
        let child = Uuid::from_u128(223);
        let objects = object_map(vec![
            (
                head,
                Value::map([
                    (Value::kw("id"), Value::Uuid(head)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("component-id"), Value::Uuid(component_id)),
                    (Value::kw("shape-ref"), Value::Uuid(Uuid::from_u128(224))),
                    (Value::kw("shapes"), Value::List(vec![Value::Uuid(child)])),
                ]),
            ),
            (
                child,
                Value::map([
                    (Value::kw("id"), Value::Uuid(child)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(head)),
                    (Value::kw("shape-ref"), Value::Uuid(Uuid::from_u128(225))),
                ]),
            ),
        ]);
        let before = Value::map([
            (Value::kw("id"), Value::Uuid(component_id)),
            (Value::kw("objects"), Value::ObjectsMap(objects.clone())),
        ]);
        let mut data = Value::map([(
            Value::kw("components"),
            Value::map([(Value::Uuid(component_id), before.clone())]),
        )]);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-62"),
            Uuid::nil(),
            &mut data,
        )
        .expect("migrate");

        let component = data
            .get_kw("components")
            .and_then(|items| items.get(&Value::Uuid(component_id)))
            .expect("component");
        assert_eq!(component, &before);

        let mut empty = Value::map([]);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-62"),
            Uuid::nil(),
            &mut empty,
        )
        .expect("migrate without components");
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "the fixture builds both the main page and the copy page"
    )]
    fn migration_legacy_47_drops_swap_slot_equal_to_ref() {
        let file_id = Uuid::from_u128(500);
        let component_id = Uuid::from_u128(501);
        let component_page = Uuid::from_u128(502);
        let main_root = Uuid::from_u128(503);
        let main_child = Uuid::from_u128(504);
        let file_page = Uuid::from_u128(505);
        let copy_head = Uuid::from_u128(506);
        let copy_child = Uuid::from_u128(507);
        let copy_other = Uuid::from_u128(508);
        let slot = Uuid::from_u128(509);
        let other_slot = Uuid::from_u128(510);
        let touched_slot =
            |id: Uuid| Value::Set(Set::from_iter([Value::kw(format!("swap-slot-{id}"))]));

        let main_objects = object_map(vec![
            (
                main_root,
                Value::map([
                    (Value::kw("id"), Value::Uuid(main_root)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("main-instance"), Value::Bool(true)),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(main_child)]),
                    ),
                ]),
            ),
            (
                main_child,
                Value::map([
                    (Value::kw("id"), Value::Uuid(main_child)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(main_root)),
                    (Value::kw("touched"), touched_slot(slot)),
                ]),
            ),
        ]);
        let copy_objects = object_map(vec![
            (
                copy_head,
                Value::map([
                    (Value::kw("id"), Value::Uuid(copy_head)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("component-id"), Value::Uuid(component_id)),
                    (Value::kw("component-file"), Value::Uuid(file_id)),
                    (Value::kw("shape-ref"), Value::Uuid(Uuid::from_u128(511))),
                    (Value::kw("touched"), Value::Set(Set::new())),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(copy_child), Value::Uuid(copy_other)]),
                    ),
                ]),
            ),
            (
                copy_child,
                Value::map([
                    (Value::kw("id"), Value::Uuid(copy_child)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(copy_head)),
                    (Value::kw("shape-ref"), Value::Uuid(main_child)),
                    (Value::kw("touched"), touched_slot(slot)),
                ]),
            ),
            (
                copy_other,
                Value::map([
                    (Value::kw("id"), Value::Uuid(copy_other)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(copy_head)),
                    (Value::kw("shape-ref"), Value::Uuid(main_child)),
                    (Value::kw("touched"), touched_slot(other_slot)),
                ]),
            ),
        ]);
        let mut data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([
                    (
                        Value::Uuid(component_page),
                        Value::map([(Value::kw("objects"), Value::ObjectsMap(main_objects))]),
                    ),
                    (
                        Value::Uuid(file_page),
                        Value::map([(Value::kw("objects"), Value::ObjectsMap(copy_objects))]),
                    ),
                ]),
            ),
            (
                Value::kw("components"),
                Value::map([(
                    Value::Uuid(component_id),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(component_id)),
                        (Value::kw("main-instance-page"), Value::Uuid(component_page)),
                        (Value::kw("main-instance-id"), Value::Uuid(main_root)),
                    ]),
                )]),
            ),
        ]);

        migrate_file(
            Some(FILE_VERSION),
            &all_but("legacy-47"),
            file_id,
            &mut data,
        )
        .expect("migrate");

        let page = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(file_page)))
            .expect("page");
        let objects = page.get_kw("objects").expect("objects");
        let child = objects.get(&Value::Uuid(copy_child)).expect("child");
        assert_eq!(swap_slot_of(child), None);
        let other = objects.get(&Value::Uuid(copy_other)).expect("other");
        assert_eq!(swap_slot_of(other), Some(other_slot));
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the fixture builds the main component page and three copies"
    )]
    fn swap_slot_repair_fixture() -> (Value, Uuid, Uuid, Uuid, Uuid) {
        let file_id = Uuid::from_u128(700);
        let main_page = Uuid::from_u128(701);
        let main_root = Uuid::from_u128(702);
        let main_child = Uuid::from_u128(703);
        let component_id = Uuid::from_u128(704);
        let file_page = Uuid::from_u128(705);
        let copy_root = Uuid::from_u128(706);
        let valid_copy = Uuid::from_u128(707);
        let invalid_copy = Uuid::from_u128(708);
        let plain_copy = Uuid::from_u128(709);
        let invalid_slot = Uuid::from_u128(710);

        let main_objects = object_map(vec![
            (
                main_root,
                Value::map([
                    (Value::kw("id"), Value::Uuid(main_root)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("main-instance"), Value::Bool(true)),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(main_child)]),
                    ),
                ]),
            ),
            (
                main_child,
                Value::map([
                    (Value::kw("id"), Value::Uuid(main_child)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(main_root)),
                ]),
            ),
        ]);
        let copy_objects = object_map(vec![
            (
                Uuid::nil(),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::nil())),
                    (Value::kw("type"), Value::kw("frame")),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(copy_root)]),
                    ),
                ]),
            ),
            (
                copy_root,
                Value::map([
                    (Value::kw("id"), Value::Uuid(copy_root)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("component-root"), Value::Bool(true)),
                    (Value::kw("component-id"), Value::Uuid(component_id)),
                    (Value::kw("component-file"), Value::Uuid(file_id)),
                    (Value::kw("shape-ref"), Value::Uuid(main_root)),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![
                            Value::Uuid(valid_copy),
                            Value::Uuid(invalid_copy),
                            Value::Uuid(plain_copy),
                        ]),
                    ),
                ]),
            ),
            (
                valid_copy,
                Value::map([
                    (Value::kw("id"), Value::Uuid(valid_copy)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(copy_root)),
                    (Value::kw("shape-ref"), Value::Uuid(main_child)),
                    (
                        Value::kw("touched"),
                        Value::Set(Set::from_iter([Value::kw(format!(
                            "swap-slot-{main_child}"
                        ))])),
                    ),
                ]),
            ),
            (
                invalid_copy,
                Value::map([
                    (Value::kw("id"), Value::Uuid(invalid_copy)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(copy_root)),
                    (Value::kw("shape-ref"), Value::Uuid(main_child)),
                    (
                        Value::kw("touched"),
                        Value::Set(Set::from_iter([Value::kw(format!(
                            "swap-slot-{invalid_slot}"
                        ))])),
                    ),
                ]),
            ),
            (
                plain_copy,
                Value::map([
                    (Value::kw("id"), Value::Uuid(plain_copy)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(copy_root)),
                ]),
            ),
        ]);
        let data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([
                    (
                        Value::Uuid(main_page),
                        Value::map([(Value::kw("objects"), Value::ObjectsMap(main_objects))]),
                    ),
                    (
                        Value::Uuid(file_page),
                        Value::map([(Value::kw("objects"), Value::ObjectsMap(copy_objects))]),
                    ),
                ]),
            ),
            (
                Value::kw("components"),
                Value::map([(
                    Value::Uuid(component_id),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(component_id)),
                        (Value::kw("main-instance-page"), Value::Uuid(main_page)),
                        (Value::kw("main-instance-id"), Value::Uuid(main_root)),
                    ]),
                )]),
            ),
        ]);
        (data, file_page, valid_copy, invalid_copy, plain_copy)
    }

    #[test]
    fn migration_0010_drops_only_unresolved_swap_slots() {
        let (mut data, file_page, valid_copy, invalid_copy, plain_copy) =
            swap_slot_repair_fixture();
        migrate_file(
            Some(FILE_VERSION),
            &all_but("0010-fix-swap-slots-pointing-non-existent-shapes"),
            Uuid::from_u128(700),
            &mut data,
        )
        .expect("migrate");

        let valid = shape_in_data(&data, file_page, valid_copy);
        assert_eq!(
            swap_slot_of(valid),
            Some(Uuid::from_u128(703)),
            "a resolvable slot stays"
        );
        let invalid = shape_in_data(&data, file_page, invalid_copy);
        assert_eq!(swap_slot_of(invalid), None);
        let plain = shape_in_data(&data, file_page, plain_copy);
        assert_eq!(swap_slot_of(plain), None);
    }

    /// A swap slot that only exists in a linked library must survive once the
    /// library is resolved.
    #[allow(
        clippy::too_many_lines,
        reason = "the fixture spells out both files so the reference chain is visible"
    )]
    fn library_swap_slot_fixture() -> (Value, Libraries, Uuid, Uuid, Uuid) {
        let lib_id = Uuid::from_u128(720);
        let lib_page = Uuid::from_u128(721);
        let main_root = Uuid::from_u128(722);
        let main_child = Uuid::from_u128(723);
        let component_id = Uuid::from_u128(724);
        let file_id = Uuid::from_u128(725);
        let page = Uuid::from_u128(726);
        let copy_root = Uuid::from_u128(727);
        let copy = Uuid::from_u128(728);

        let library_objects = object_map(vec![
            (
                main_root,
                Value::map([
                    (Value::kw("id"), Value::Uuid(main_root)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("main-instance"), Value::Bool(true)),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(main_child)]),
                    ),
                ]),
            ),
            (
                main_child,
                Value::map([
                    (Value::kw("id"), Value::Uuid(main_child)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(main_root)),
                ]),
            ),
        ]);
        let library = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(lib_page),
                    Value::map([(Value::kw("objects"), Value::ObjectsMap(library_objects))]),
                )]),
            ),
            (
                Value::kw("components"),
                Value::map([(
                    Value::Uuid(component_id),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(component_id)),
                        (Value::kw("main-instance-page"), Value::Uuid(lib_page)),
                        (Value::kw("main-instance-id"), Value::Uuid(main_root)),
                    ]),
                )]),
            ),
        ]);

        let copy_objects = object_map(vec![
            (
                Uuid::nil(),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::nil())),
                    (Value::kw("type"), Value::kw("frame")),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(copy_root)]),
                    ),
                ]),
            ),
            (
                copy_root,
                Value::map([
                    (Value::kw("id"), Value::Uuid(copy_root)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("component-root"), Value::Bool(true)),
                    (Value::kw("component-id"), Value::Uuid(component_id)),
                    (Value::kw("component-file"), Value::Uuid(lib_id)),
                    (Value::kw("shape-ref"), Value::Uuid(main_root)),
                    (Value::kw("shapes"), Value::List(vec![Value::Uuid(copy)])),
                ]),
            ),
            (
                copy,
                Value::map([
                    (Value::kw("id"), Value::Uuid(copy)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(copy_root)),
                    (Value::kw("shape-ref"), Value::Uuid(main_child)),
                    (
                        Value::kw("touched"),
                        Value::Set(Set::from_iter([Value::kw(format!(
                            "swap-slot-{main_child}"
                        ))])),
                    ),
                ]),
            ),
        ]);
        let data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(page),
                    Value::map([(Value::kw("objects"), Value::ObjectsMap(copy_objects))]),
                )]),
            ),
            (Value::kw("components"), Value::map(Vec::new())),
        ]);
        let mut libraries = Libraries::new();
        libraries.insert(lib_id, library);
        (data, libraries, file_id, page, copy)
    }

    #[test]
    fn migration_0010_resolves_library_swap_slots() {
        let (mut data, libraries, file_id, page, copy) = library_swap_slot_fixture();
        migrate_file_with_libraries(
            Some(FILE_VERSION),
            &all_but("0010-fix-swap-slots-pointing-non-existent-shapes"),
            file_id,
            &mut data,
            &libraries,
        )
        .expect("migrate");
        assert_eq!(
            swap_slot_of(shape_in_data(&data, page, copy)),
            Some(Uuid::from_u128(723)),
            "a slot found in the library stays"
        );
    }

    #[test]
    fn migration_0010_drops_library_slots_without_libraries() {
        let (mut data, _libraries, file_id, page, copy) = library_swap_slot_fixture();
        migrate_file(
            Some(FILE_VERSION),
            &all_but("0010-fix-swap-slots-pointing-non-existent-shapes"),
            file_id,
            &mut data,
        )
        .expect("migrate");
        assert_eq!(
            swap_slot_of(shape_in_data(&data, page, copy)),
            None,
            "an unresolved library slot is dropped"
        );
    }

    /// A copy of a library component whose subcopy head references a shape
    /// that is not a child of the library main instance.
    #[allow(
        clippy::too_many_lines,
        reason = "the fixture spells out both files so the reference chain is visible"
    )]
    fn library_subcopy_fixture(subcopy_ref: Uuid) -> (Value, Libraries, Uuid, Uuid) {
        let lib_id = Uuid::from_u128(730);
        let lib_page = Uuid::from_u128(731);
        let main_head = Uuid::from_u128(732);
        let main_child = Uuid::from_u128(733);
        let component_id = Uuid::from_u128(734);
        let page = Uuid::from_u128(736);
        let copy_root = Uuid::from_u128(737);
        let subcopy = Uuid::from_u128(738);

        let library_objects = object_map(vec![
            (
                main_head,
                Value::map([
                    (Value::kw("id"), Value::Uuid(main_head)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("main-instance"), Value::Bool(true)),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(main_child)]),
                    ),
                ]),
            ),
            (
                main_child,
                Value::map([
                    (Value::kw("id"), Value::Uuid(main_child)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(main_head)),
                ]),
            ),
        ]);
        let library = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(lib_page),
                    Value::map([(Value::kw("objects"), Value::ObjectsMap(library_objects))]),
                )]),
            ),
            (
                Value::kw("components"),
                Value::map([(
                    Value::Uuid(component_id),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(component_id)),
                        (Value::kw("main-instance-page"), Value::Uuid(lib_page)),
                        (Value::kw("main-instance-id"), Value::Uuid(main_head)),
                    ]),
                )]),
            ),
        ]);

        let objects = object_map(vec![
            (
                Uuid::nil(),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::nil())),
                    (Value::kw("type"), Value::kw("frame")),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(copy_root)]),
                    ),
                ]),
            ),
            (
                copy_root,
                Value::map([
                    (Value::kw("id"), Value::Uuid(copy_root)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("component-root"), Value::Bool(true)),
                    (Value::kw("component-id"), Value::Uuid(component_id)),
                    (Value::kw("component-file"), Value::Uuid(lib_id)),
                    (Value::kw("shape-ref"), Value::Uuid(main_head)),
                    (Value::kw("shapes"), Value::List(vec![Value::Uuid(subcopy)])),
                ]),
            ),
            (
                subcopy,
                Value::map([
                    (Value::kw("id"), Value::Uuid(subcopy)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(copy_root)),
                    (Value::kw("component-id"), Value::Uuid(component_id)),
                    (Value::kw("component-file"), Value::Uuid(lib_id)),
                    (Value::kw("shape-ref"), Value::Uuid(subcopy_ref)),
                ]),
            ),
        ]);
        let data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(page),
                    Value::map([(Value::kw("objects"), Value::ObjectsMap(objects))]),
                )]),
            ),
            (Value::kw("components"), Value::map(Vec::new())),
        ]);
        let mut libraries = Libraries::new();
        libraries.insert(lib_id, library);
        (data, libraries, page, subcopy)
    }

    #[test]
    fn migration_0019_sets_library_near_match_slots() {
        let (mut data, libraries, page, subcopy) = library_subcopy_fixture(Uuid::from_u128(739));
        apply_one_with_libraries(&mut data, "0019-fix-missing-swap-slots", &libraries)
            .expect("migration");
        assert_eq!(
            swap_slot_of(shape_in_data(&data, page, subcopy)),
            Some(Uuid::from_u128(733)),
            "the near match comes from the library main instance"
        );
    }

    #[test]
    fn migration_0020_syncs_ids_through_a_library() {
        let (mut data, libraries, page, subcopy) = library_subcopy_fixture(Uuid::from_u128(733));
        apply_one_with_libraries(
            &mut data,
            "0020-sync-component-id-with-near-main",
            &libraries,
        )
        .expect("migration");
        let shape = shape_in_data(&data, page, subcopy);
        assert!(
            shape.get_kw("component-id").is_none_or(Value::is_nil),
            "the plain library ref shape clears the stale component id"
        );
    }

    fn text_content(text: &str, font_size: &str, leaves: usize) -> Value {
        let children = (0..leaves)
            .map(|index| {
                Value::map([
                    (Value::kw("text"), Value::str(format!("{text}-{index}"))),
                    (Value::kw("font-size"), Value::str(font_size)),
                ])
            })
            .collect();
        Value::map([
            (Value::kw("type"), Value::str("root")),
            (
                Value::kw("children"),
                Value::List(vec![Value::map([
                    (Value::kw("type"), Value::str("paragraph")),
                    (Value::kw("children"), Value::List(children)),
                ])]),
            ),
        ])
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the fixture builds the main component page and two copy shapes"
    )]
    fn text_copy_fixture(ref_content: Value, copy_content: Value) -> (Value, Uuid, Uuid, Uuid) {
        let file_id = Uuid::from_u128(800);
        let main_page = Uuid::from_u128(801);
        let main_root = Uuid::from_u128(802);
        let main_text = Uuid::from_u128(803);
        let component_id = Uuid::from_u128(804);
        let file_page = Uuid::from_u128(805);
        let copy_root = Uuid::from_u128(806);
        let copy_text = Uuid::from_u128(807);
        let plain_text = Uuid::from_u128(808);

        let main_objects = object_map(vec![
            (
                main_root,
                Value::map([
                    (Value::kw("id"), Value::Uuid(main_root)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("main-instance"), Value::Bool(true)),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(main_text)]),
                    ),
                ]),
            ),
            (
                main_text,
                Value::map([
                    (Value::kw("id"), Value::Uuid(main_text)),
                    (Value::kw("type"), Value::kw("text")),
                    (Value::kw("parent-id"), Value::Uuid(main_root)),
                    (Value::kw("content"), ref_content),
                ]),
            ),
        ]);
        let copy_objects = object_map(vec![
            (
                Uuid::nil(),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::nil())),
                    (Value::kw("type"), Value::kw("frame")),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(copy_root)]),
                    ),
                ]),
            ),
            (
                copy_root,
                Value::map([
                    (Value::kw("id"), Value::Uuid(copy_root)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("component-root"), Value::Bool(true)),
                    (Value::kw("component-id"), Value::Uuid(component_id)),
                    (Value::kw("component-file"), Value::Uuid(file_id)),
                    (Value::kw("shape-ref"), Value::Uuid(main_root)),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(copy_text), Value::Uuid(plain_text)]),
                    ),
                ]),
            ),
            (
                copy_text,
                Value::map([
                    (Value::kw("id"), Value::Uuid(copy_text)),
                    (Value::kw("type"), Value::kw("text")),
                    (Value::kw("parent-id"), Value::Uuid(copy_root)),
                    (Value::kw("shape-ref"), Value::Uuid(main_text)),
                    (Value::kw("content"), copy_content.clone()),
                ]),
            ),
            (
                plain_text,
                Value::map([
                    (Value::kw("id"), Value::Uuid(plain_text)),
                    (Value::kw("type"), Value::kw("text")),
                    (Value::kw("parent-id"), Value::Uuid(copy_root)),
                    (Value::kw("content"), text_content("unlinked", "20", 1)),
                ]),
            ),
        ]);
        let data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([
                    (
                        Value::Uuid(main_page),
                        Value::map([(Value::kw("objects"), Value::ObjectsMap(main_objects))]),
                    ),
                    (
                        Value::Uuid(file_page),
                        Value::map([(Value::kw("objects"), Value::ObjectsMap(copy_objects))]),
                    ),
                ]),
            ),
            (
                Value::kw("components"),
                Value::map([(
                    Value::Uuid(component_id),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(component_id)),
                        (Value::kw("main-instance-page"), Value::Uuid(main_page)),
                        (Value::kw("main-instance-id"), Value::Uuid(main_root)),
                    ]),
                )]),
            ),
        ]);
        (data, file_page, copy_text, plain_text)
    }

    #[test]
    fn migration_0009_adds_partial_text_touched_flags() {
        let (mut data, file_page, copy_text, plain_text) = text_copy_fixture(
            text_content("same", "15", 1),
            text_content("changed", "20", 1),
        );
        let page = data
            .get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(file_page)))
            .expect("page");
        let copy = shape_in_data(&data, file_page, copy_text);
        let (ref_shape, _) =
            find_ref_shape(&data, Some(Uuid::from_u128(800)), page, copy, true, false)
                .expect("text reference");
        assert!(!text_diff_type(
            copy.get_kw("content").expect("content"),
            ref_shape.get_kw("content").expect("ref content"),
        )
        .is_empty());
        migrate_file(
            Some(FILE_VERSION),
            &all_but("0009-add-partial-text-touched-flags"),
            Uuid::from_u128(800),
            &mut data,
        )
        .expect("migrate");

        let copy = shape_in_data(&data, file_page, copy_text);
        let touched = copy.get_kw("touched").expect("touched");
        assert!(touched.items().is_some_and(|items| items
            .iter()
            .any(|item| item.as_keyword() == Some("text-content-text"))));
        assert!(touched.items().is_some_and(|items| items
            .iter()
            .any(|item| item.as_keyword() == Some("text-content-attribute"))));
        assert!(!touched.items().is_some_and(|items| items
            .iter()
            .any(|item| item.as_keyword() == Some("text-content-structure"))));
        let plain = shape_in_data(&data, file_page, plain_text);
        assert!(plain.get_kw("touched").is_none());
    }

    #[test]
    fn text_diff_ignores_keys_defaults_and_small_numeric_drift() {
        let reference = text_content("same", "15", 1);
        let mut copy = text_content("same", "15.0005", 1);
        if let Some(root) = copy.as_map() {
            let mut root = root.clone();
            root.insert(Value::kw("key"), Value::str("draft"));
            copy = Value::Map(root);
        }
        assert!(text_diff_type(&reference, &copy).is_empty());
        let structural = text_diff_type(
            &text_content("same", "15", 1),
            &text_content("same", "15", 2),
        );
        assert_eq!(
            structural,
            std::collections::BTreeSet::from(["text-content-structure"])
        );
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the fixture builds the main component page and one copy"
    )]
    fn copy_fixture(
        swapped: bool,
        component_root_false: bool,
        stale_ids: bool,
    ) -> (Value, Uuid, Uuid, Uuid, Uuid) {
        let file_id = Uuid::from_u128(600);
        let main_page = Uuid::from_u128(601);
        let main_root = Uuid::from_u128(602);
        let ref_a = Uuid::from_u128(603);
        let other = Uuid::from_u128(604);
        let c_main = Uuid::from_u128(605);
        let c_inner = Uuid::from_u128(606);
        let c_wrong = Uuid::from_u128(607);
        let file_page = Uuid::from_u128(608);
        let copy_root = Uuid::from_u128(609);
        let copy_child = Uuid::from_u128(610);

        let ref_shapes = if swapped {
            vec![Value::Uuid(other)]
        } else {
            vec![Value::Uuid(ref_a)]
        };
        let main_objects = object_map(vec![
            (
                Uuid::nil(),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::nil())),
                    (Value::kw("type"), Value::kw("frame")),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(main_root)]),
                    ),
                ]),
            ),
            (
                main_root,
                Value::map([
                    (Value::kw("id"), Value::Uuid(main_root)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("main-instance"), Value::Bool(true)),
                    (Value::kw("shapes"), Value::List(ref_shapes)),
                ]),
            ),
            (
                ref_a,
                Value::map([
                    (Value::kw("id"), Value::Uuid(ref_a)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(main_root)),
                    (Value::kw("component-id"), Value::Uuid(c_inner)),
                    (Value::kw("component-file"), Value::Uuid(file_id)),
                    (Value::kw("shape-ref"), Value::Uuid(Uuid::from_u128(611))),
                ]),
            ),
            (
                other,
                Value::map([
                    (Value::kw("id"), Value::Uuid(other)),
                    (Value::kw("type"), Value::kw("rect")),
                    (Value::kw("parent-id"), Value::Uuid(main_root)),
                ]),
            ),
        ]);
        let mut child = vec![
            (Value::kw("id"), Value::Uuid(copy_child)),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("parent-id"), Value::Uuid(copy_root)),
            (Value::kw("shape-ref"), Value::Uuid(ref_a)),
            (
                Value::kw("component-id"),
                Value::Uuid(if stale_ids { c_wrong } else { c_inner }),
            ),
            (
                Value::kw("component-file"),
                Value::Uuid(if stale_ids {
                    Uuid::from_u128(612)
                } else {
                    file_id
                }),
            ),
        ];
        if component_root_false {
            child.push((Value::kw("component-root"), Value::Bool(false)));
        }
        let copy_objects = object_map(vec![
            (
                Uuid::nil(),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::nil())),
                    (Value::kw("type"), Value::kw("frame")),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(copy_root)]),
                    ),
                ]),
            ),
            (
                copy_root,
                Value::map([
                    (Value::kw("id"), Value::Uuid(copy_root)),
                    (Value::kw("type"), Value::kw("frame")),
                    (Value::kw("component-root"), Value::Bool(true)),
                    (Value::kw("component-id"), Value::Uuid(c_main)),
                    (Value::kw("component-file"), Value::Uuid(file_id)),
                    (Value::kw("shape-ref"), Value::Uuid(main_root)),
                    (
                        Value::kw("shapes"),
                        Value::List(vec![Value::Uuid(copy_child)]),
                    ),
                ]),
            ),
            (copy_child, Value::map(child)),
        ]);
        let data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([
                    (
                        Value::Uuid(main_page),
                        Value::map([(Value::kw("objects"), Value::ObjectsMap(main_objects))]),
                    ),
                    (
                        Value::Uuid(file_page),
                        Value::map([(Value::kw("objects"), Value::ObjectsMap(copy_objects))]),
                    ),
                ]),
            ),
            (
                Value::kw("components"),
                Value::map([
                    (
                        Value::Uuid(c_main),
                        Value::map([
                            (Value::kw("id"), Value::Uuid(c_main)),
                            (Value::kw("main-instance-page"), Value::Uuid(main_page)),
                            (Value::kw("main-instance-id"), Value::Uuid(main_root)),
                        ]),
                    ),
                    (
                        Value::Uuid(c_inner),
                        Value::map([(Value::kw("id"), Value::Uuid(c_inner))]),
                    ),
                ]),
            ),
        ]);
        (data, copy_child, other, c_inner, file_id)
    }

    fn shape_in_data(data: &Value, page: Uuid, shape: Uuid) -> &Value {
        data.get_kw("pages-index")
            .and_then(|pages| pages.get(&Value::Uuid(page)))
            .and_then(|page| page.get_kw("objects"))
            .and_then(|objects| objects.get(&Value::Uuid(shape)))
            .expect("shape")
    }

    #[test]
    fn migration_0019_adds_the_near_match_swap_slot() {
        let (mut data, copy_child, near, _, _) = copy_fixture(true, false, false);
        let file_page = Uuid::from_u128(608);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("0019-fix-missing-swap-slots"),
            Uuid::from_u128(600),
            &mut data,
        )
        .expect("migrate");
        let child = shape_in_data(&data, file_page, copy_child);
        assert_eq!(swap_slot_of(child), Some(near));
    }

    #[test]
    fn migration_0020_syncs_component_ids() {
        let (mut data, copy_child, _, c_inner, file_id) = copy_fixture(false, false, true);
        let file_page = Uuid::from_u128(608);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("0020-sync-component-id-with-near-main"),
            file_id,
            &mut data,
        )
        .expect("migrate");
        let child = shape_in_data(&data, file_page, copy_child);
        assert_eq!(
            child.get_kw("component-id").and_then(Value::as_uuid),
            Some(c_inner)
        );
        assert_eq!(
            child.get_kw("component-file").and_then(Value::as_uuid),
            Some(file_id)
        );
    }

    #[test]
    fn migration_0022_normalizes_component_root_then_syncs() {
        let (mut data, copy_child, _, c_inner, file_id) = copy_fixture(false, true, true);
        let file_page = Uuid::from_u128(608);
        migrate_file(
            Some(FILE_VERSION),
            &all_but("0022-normalize-component-root-and-resync"),
            file_id,
            &mut data,
        )
        .expect("migrate");
        let child = shape_in_data(&data, file_page, copy_child);
        assert!(child.get_kw("component-root").is_none());
        assert_eq!(
            child.get_kw("component-id").and_then(Value::as_uuid),
            Some(c_inner)
        );
    }

    #[test]
    fn clean_file_normalizes_shapes_and_containers() {
        let page = Uuid::from_u128(1);
        let shape = Uuid::from_u128(2);
        let mut data = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(page),
                    Value::map([(
                        Value::kw("objects"),
                        Value::map([
                            (
                                Value::Uuid(shape),
                                Value::map([
                                    (Value::kw("layout-flex-dir"), Value::kw("reverse-column")),
                                    (
                                        Value::kw("svg-attrs"),
                                        Value::map([(
                                            Value::kw("stroke-width"),
                                            Value::Str("2".to_owned()),
                                        )]),
                                    ),
                                ]),
                            ),
                            (Value::Nil, Value::map([])),
                        ]),
                    )]),
                )]),
            ),
            (Value::kw("version"), Value::Nil),
        ]);
        assert!(clean_file_data(&mut data));
        let objects = data
            .get_kw("pages-index")
            .and_then(|value| value.get(&Value::Uuid(page)))
            .and_then(|value| value.get_kw("objects"))
            .and_then(Value::as_map)
            .expect("objects");
        assert!(objects.get(&Value::Nil).is_none());
        let shape = objects.get(&Value::Uuid(shape)).expect("shape");
        assert_eq!(
            shape.get_kw("layout-flex-dir").and_then(Value::as_keyword),
            Some("column-reverse")
        );
        assert!(shape
            .get_kw("svg-attrs")
            .and_then(Value::as_map)
            .is_some_and(|attrs| attrs.get(&Value::kw("strokeWidth")).is_some()));
        assert!(data.get_kw("version").is_none());
    }

    #[test]
    fn clean_file_reports_no_change_on_clean_data() {
        let mut data = Value::map([(
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(Uuid::from_u128(1)),
                Value::map([(Value::kw("objects"), Value::map([]))]),
            )]),
        )]);
        assert!(!clean_file_data(&mut data));
    }
}
