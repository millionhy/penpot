//! A first subset of `app.common.files.changes/process-changes`.
//!
//! The Clojure processor dispatches one multimethod per `:type`. This port
//! starts with the page-level changes, plugin data, guides, flows, grids and
//! the color / media / typography collections. Shape changes live in the
//! same dispatcher but get their own milestone; anything not ported yet is a
//! controlled `validation/invalid-change` instead of silently landing.

use std::collections::BTreeSet;

use errors::Cause;
use transit::{Map, Value};
use uuid::Uuid;

mod reg_objects;
mod tokens;

pub mod media_refs;

/// `uuid/zero`: the root frame every empty page carries.
pub const ROOT_ID: Uuid = Uuid::nil();

/// Apply `changes` to a decoded `file.data` value.
///
/// # Errors
///
/// `validation/invalid-change` for an unknown change type or a change whose
/// shape does not match the reference schema.
pub fn process_changes(data: &mut Value, changes: &[Value]) -> Result<(), Cause> {
    process_changes_at(data, changes, now_ms())
}

/// [`process_changes`] with an explicit clock, so tests stay deterministic.
///
/// The reference `:add-color`, `:mod-color`, `:add-typography` and
/// `:mod-typography` handlers stamp `:modified-at` with `ct/now`.
///
/// # Errors
///
/// Same as [`process_changes`].
pub fn process_changes_at(
    data: &mut Value,
    changes: &[Value],
    timestamp_ms: i64,
) -> Result<(), Cause> {
    for change in changes {
        process_change(data, change, timestamp_ms)?;
    }
    Ok(())
}

/// `ctp/make-empty-page`: the page shape the `:add-page` change builds when
/// it carries only `:id` and `:name`.
#[must_use]
pub fn make_empty_page(id: Uuid, name: &str) -> Value {
    Value::map([
        (kw("id"), Value::Uuid(id)),
        (kw("name"), Value::str(name)),
        (
            kw("objects"),
            Value::map([(Value::Uuid(ROOT_ID), root_frame())]),
        ),
    ])
}

fn process_change(data: &mut Value, change: &Value, timestamp_ms: i64) -> Result<(), Cause> {
    let kind = change
        .get_kw("type")
        .and_then(Value::as_keyword)
        .ok_or_else(|| invalid_change("change without a :type"))?;
    match kind {
        "set-comment-thread-position" => set_comment_thread_position(data, change),
        "set-guide" => set_guide(data, change),
        "set-flow" => set_flow(data, change),
        "set-default-grid" => set_default_grid(data, change),
        "add-page" => add_page(data, change),
        "mod-page" => mod_page(data, change),
        "set-plugin-data" => set_plugin_data(data, change),
        "del-page" => del_page(data, change),
        "mov-page" => mov_page(data, change),
        "add-obj" => add_obj(data, change),
        "mod-obj" => mod_obj(data, change),
        "del-obj" => del_obj(data, change),
        "mov-objects" => mov_objects(data, change),
        "reg-objects" => reg_objects::process(data, change),
        "reorder-children" => reorder_children(data, change),
        "fix-obj" => fix_obj(data, change),
        "add-color" => add_color(data, change, timestamp_ms),
        "mod-color" => mod_color(data, change, timestamp_ms),
        "del-color" => del_entry(data, "colors", change),
        "add-media" => put_entry(data, "media", change, "object"),
        "mod-media" => merge_entry(data, "media", change, "object"),
        "del-media" => del_entry(data, "media", change),
        "add-component" => add_component(data, change, timestamp_ms),
        "mod-component" => mod_component(data, change, timestamp_ms),
        "del-component" => del_component(data, change, timestamp_ms),
        "restore-component" => restore_component(data, change, timestamp_ms),
        "purge-component" => purge_component(data, change),
        "add-typography" => add_typography(data, change, timestamp_ms),
        "mod-typography" => mod_typography(data, change, timestamp_ms),
        "del-typography" => del_entry(data, "typographies", change),
        "set-tokens-lib" => tokens::set_tokens_lib(data, change),
        "set-token" => tokens::set_token(data, change, timestamp_ms),
        "set-token-set" => tokens::set_token_set(data, change, timestamp_ms),
        "set-token-theme" => tokens::set_token_theme(data, change, timestamp_ms),
        "set-tokens-status" => tokens::set_tokens_status(data, change),
        "set-base-font-size" => tokens::set_base_font_size(data, change),
        "set-tokens-source" => tokens::set_tokens_source(data, change),
        "rename-token-set-group" => tokens::rename_token_set_group(data, change, timestamp_ms),
        "move-token-set" => tokens::move_token_set(data, change, timestamp_ms),
        "move-token-set-group" => tokens::move_token_set_group(data, change, timestamp_ms),
        other => Err(invalid_change(&format!(
            "change type '{other}' is not ported yet"
        ))),
    }
}

/// Validate the declared shape of the page-level change types ported here.
///
/// Application stays tolerant for old or synthesized changes; this function
/// is the schema check callers can run before applying. Unknown change types
/// return no messages so the dispatcher remains the authority for support.
#[must_use]
pub fn validate_change(change: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    let Some(map) = change.as_map() else {
        errors.push("change is not a map".to_owned());
        return errors;
    };
    let Some(kind) = map.get_kw("type").and_then(Value::as_keyword) else {
        errors.push("change has no keyword :type".to_owned());
        return errors;
    };
    match kind {
        "set-comment-thread-position" => check_set_comment_thread_position(map, &mut errors),
        "set-guide" => check_set_guide(map, &mut errors),
        "set-flow" => check_set_flow(map, &mut errors),
        "set-default-grid" => check_set_default_grid(map, &mut errors),
        "set-plugin-data" => check_set_plugin_data(map, &mut errors),
        "add-page" => check_add_page(map, &mut errors),
        "mod-page" => check_mod_page(map, &mut errors),
        "del-page" => check_required_uuid(map, "id", "del-page", &mut errors),
        "mov-page" => {
            check_required_uuid(map, "id", "mov-page", &mut errors);
            check_required_integer(map, "index", "mov-page", &mut errors);
        }
        "add-obj" => check_add_obj(map, &mut errors),
        "mod-obj" => check_mod_obj(map, &mut errors),
        "del-obj" => check_del_obj(map, &mut errors),
        "mov-objects" => check_mov_objects(map, &mut errors),
        "reorder-children" => check_reorder_children(map, &mut errors),
        "reg-objects" => check_reg_objects(map, &mut errors),
        "fix-obj" => check_fix_obj(map, &mut errors),
        "add-color" => check_library_color_change(map, "add-color", &mut errors),
        "mod-color" => check_library_color_change(map, "mod-color", &mut errors),
        "del-color" => check_required_uuid(map, "id", "del-color", &mut errors),
        "add-media" => check_media_change(map, "add-media", &mut errors),
        "mod-media" => check_media_change(map, "mod-media", &mut errors),
        "del-media" => check_required_uuid(map, "id", "del-media", &mut errors),
        "add-component" => check_add_component(map, &mut errors),
        "mod-component" => check_mod_component(map, &mut errors),
        "del-component" => check_del_component(map, &mut errors),
        "restore-component" => {
            check_required_uuid(map, "id", "restore-component", &mut errors);
            check_required_uuid(map, "page-id", "restore-component", &mut errors);
        }
        "purge-component" => check_required_uuid(map, "id", "purge-component", &mut errors),
        "add-typography" => check_typography_change(map, "add-typography", &mut errors),
        "mod-typography" => check_typography_change(map, "mod-typography", &mut errors),
        "del-typography" => check_required_uuid(map, "id", "del-typography", &mut errors),
        "set-tokens-lib" => check_set_tokens_lib(map, &mut errors),
        "set-token" => check_set_token(map, &mut errors),
        "set-token-set" => check_set_token_set(map, &mut errors),
        "set-token-theme" => check_set_token_theme(map, &mut errors),
        "set-tokens-status" => {
            check_uuid_set(map, "theme-ids", "set-tokens-status", &mut errors);
            check_uuid_set(map, "set-ids", "set-tokens-status", &mut errors);
        }
        "rename-token-set-group" => {
            check_string_collection(map, "set-group-path", "rename-token-set-group", &mut errors);
            check_required_string(
                map,
                "set-group-fname",
                "rename-token-set-group",
                &mut errors,
            );
        }
        "move-token-set" => check_move_token_set(map, "move-token-set", &mut errors),
        "move-token-set-group" => check_move_token_set(map, "move-token-set-group", &mut errors),
        "set-base-font-size" => {
            check_required_string(map, "base-font-size", "set-base-font-size", &mut errors);
        }
        "set-tokens-source" => {
            check_required_uuid(map, "file-id", "set-tokens-source", &mut errors);
            check_maybe_uuid(map, "library-id", "set-tokens-source", &mut errors);
        }
        _ => {}
    }
    errors
}

/// Verify a whole change batch, mirroring the reference `check-changes`.
///
/// Returns `validation/invalid-change` with an indexed hint on the first
/// batch that holds any malformed change.
///
/// # Errors
///
/// Every message from [`validate_change`], joined for the offending change.
pub fn check_changes(changes: &[Value]) -> Result<(), Cause> {
    let mut problems = Vec::new();
    for (index, change) in changes.iter().enumerate() {
        for error in validate_change(change) {
            problems.push(format!("change {index}: {error}"));
        }
    }
    if problems.is_empty() {
        return Ok(());
    }
    Err(Cause::error(Value::map([
        (kw("type"), kw("validation")),
        (kw("code"), kw("invalid-change")),
        (kw("hint"), Value::str(problems.join("; "))),
    ])))
}

fn check_set_comment_thread_position(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(
        change,
        "comment-thread-id",
        "set-comment-thread-position",
        errors,
    );
    check_required_uuid(change, "page-id", "set-comment-thread-position", errors);
    check_maybe_uuid(change, "frame-id", "set-comment-thread-position", errors);
    match change.get_kw("position") {
        None => errors.push("set-comment-thread-position has no :position".to_owned()),
        Some(position) if position.is_nil() => {}
        Some(position) => check_point_at(position, "set-comment-thread-position :position", errors),
    }
}

fn check_set_guide(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "page-id", "set-guide", errors);
    check_required_uuid(change, "id", "set-guide", errors);
    match change.get_kw("params") {
        None => errors.push("set-guide has no :params".to_owned()),
        Some(params) if params.is_nil() => {}
        Some(params) => {
            let Some(params) = params.as_map() else {
                errors.push("set-guide :params is not a map".to_owned());
                return;
            };
            let label = "set-guide :params";
            check_required_uuid(params, "id", label, errors);
            check_keyword_one_of(params, "axis", &["x", "y"], label, errors);
            check_required_safe_number(params, "position", label, errors);
            check_optional_uuid(params, "frame-id", label, errors);
            check_optional_hex(params, "color", label, errors);
        }
    }
}

fn check_set_flow(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "page-id", "set-flow", errors);
    check_required_uuid(change, "id", "set-flow", errors);
    match change.get_kw("params") {
        None => errors.push("set-flow has no :params".to_owned()),
        Some(params) if params.is_nil() => {}
        Some(params) => {
            let Some(params) = params.as_map() else {
                errors.push("set-flow :params is not a map".to_owned());
                return;
            };
            let label = "set-flow :params";
            check_required_uuid(params, "id", label, errors);
            check_required_string(params, "name", label, errors);
            check_required_uuid(params, "starting-frame", label, errors);
        }
    }
}

fn check_set_default_grid(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "page-id", "set-default-grid", errors);
    let grid_type = match change.get_kw("grid-type") {
        Some(value) => value.as_keyword(),
        None => None,
    };
    match grid_type {
        Some("square" | "column" | "row") => {}
        Some(_) => errors.push("set-default-grid :grid-type is not known".to_owned()),
        None => errors.push("set-default-grid has no keyword :grid-type".to_owned()),
    }
    match change.get_kw("params") {
        None => errors.push("set-default-grid has no :params".to_owned()),
        Some(params) if params.is_nil() => {}
        Some(params) => {
            let Some(params) = params.as_map() else {
                errors.push("set-default-grid :params is not a map".to_owned());
                return;
            };
            let label = "set-default-grid :params";
            check_grid_color(params, label, errors);
            match grid_type {
                Some("square") => {
                    check_optional_number(params, "size", 0.01, label, errors);
                }
                Some("column" | "row") => {
                    check_optional_keyword(
                        params,
                        "type",
                        &["stretch", "left", "center", "right"],
                        label,
                        errors,
                    );
                    check_optional_number(params, "size", 1.0, label, errors);
                    for key in ["margin", "item-length", "gutter"] {
                        check_optional_number(params, key, f64::NEG_INFINITY, label, errors);
                    }
                }
                _ => {}
            }
        }
    }
}

fn check_set_plugin_data(change: &Map, errors: &mut Vec<String>) {
    let object_type = check_keyword_one_of(
        change,
        "object-type",
        &["file", "page", "shape", "color", "typography", "component"],
        "set-plugin-data",
        errors,
    );
    check_optional_uuid(change, "object-id", "set-plugin-data", errors);
    check_optional_uuid(change, "page-id", "set-plugin-data", errors);
    if object_type == Some("shape") && change.get_kw("page-id").and_then(Value::as_uuid).is_none() {
        errors.push("set-plugin-data :shape requires a uuid :page-id".to_owned());
    }
    match change.get_kw("namespace") {
        Some(value) if value.as_keyword().is_some() => {}
        Some(_) => errors.push("set-plugin-data :namespace is not a keyword".to_owned()),
        None => errors.push("set-plugin-data has no :namespace".to_owned()),
    }
    check_required_string(change, "key", "set-plugin-data", errors);
    match change.get_kw("value") {
        Some(value) if value.is_nil() || value.as_str().is_some() => {}
        Some(_) => errors.push("set-plugin-data :value is not a string or nil".to_owned()),
        None => errors.push("set-plugin-data has no :value".to_owned()),
    }
}

fn check_add_page(change: &Map, errors: &mut Vec<String>) {
    check_optional_uuid(change, "id", "add-page", errors);
    check_optional_string(change, "name", "add-page", errors);
}

fn check_mod_page(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "id", "mod-page", errors);
    check_optional_string(change, "name", "mod-page", errors);
    check_maybe_hex(change, "background", "mod-page", errors);
    check_maybe_hex(change, "pixel-grid-color", "mod-page", errors);
    check_maybe_safe_number(change, "pixel-grid-opacity", "mod-page", errors);
    if let Some(value) = change.get_kw("background-token") {
        if !value.is_nil() && !value.as_str().is_some_and(valid_token_name) {
            errors.push("mod-page :background-token is not a token name".to_owned());
        }
    }
}

fn check_add_obj(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "id", "add-obj", errors);
    check_required_uuid(change, "frame-id", "add-obj", errors);
    check_optional_uuid(change, "page-id", "add-obj", errors);
    check_optional_uuid(change, "component-id", "add-obj", errors);
    check_optional_maybe_uuid(change, "parent-id", "add-obj", errors);
    check_maybe_integer(change, "index", "add-obj", errors);
    check_optional_bool(change, "ignore-touched", "add-obj", errors);
    match change.get_kw("obj") {
        None => errors.push("add-obj has no :obj".to_owned()),
        Some(obj) => {
            if obj.as_map().is_none() {
                errors.push("add-obj :obj is not a map".to_owned());
                return;
            }
            for error in fileschema::validate_shape(obj) {
                errors.push(format!("add-obj :obj: {error}"));
            }
        }
    }
}

fn check_mod_obj(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "id", "mod-obj", errors);
    check_optional_uuid(change, "page-id", "mod-obj", errors);
    check_optional_uuid(change, "component-id", "mod-obj", errors);
    match change.get_kw("operations") {
        None => errors.push("mod-obj has no :operations".to_owned()),
        Some(operations) => {
            let Some(operations) = operations.items() else {
                errors.push("mod-obj :operations is not a vector".to_owned());
                return;
            };
            for (index, operation) in operations.into_iter().enumerate() {
                check_operation(operation, index, errors);
            }
        }
    }
}

fn check_operation(operation: &Value, index: usize, errors: &mut Vec<String>) {
    let label = format!("mod-obj :operations[{index}]");
    let Some(operation) = operation.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    let Some(kind) = operation.get_kw("type").and_then(Value::as_keyword) else {
        errors.push(format!("{label} has no keyword :type"));
        return;
    };
    match kind {
        "assign" => {
            match operation.get_kw("value") {
                Some(value) => match value.as_map() {
                    Some(attributes) => {
                        if attributes.iter().any(|(key, _)| key.as_keyword().is_none()) {
                            errors.push(format!("{label} :value has a non-keyword key"));
                        }
                    }
                    None => errors.push(format!("{label} :value is not a map")),
                },
                None => errors.push(format!("{label} has no :value")),
            }
            check_optional_bool(operation, "ignore-touched", &label, errors);
            check_optional_bool(operation, "ignore-geometry", &label, errors);
        }
        "set" => {
            match operation.get_kw("attr") {
                Some(value) if value.as_keyword().is_some() => {}
                Some(_) => errors.push(format!("{label} :attr is not a keyword")),
                None => errors.push(format!("{label} has no :attr")),
            }
            if operation.get_kw("val").is_none() {
                errors.push(format!("{label} has no :val"));
            }
            check_optional_bool(operation, "ignore-touched", &label, errors);
            check_optional_bool(operation, "ignore-geometry", &label, errors);
        }
        "set-touched" => match operation.get_kw("touched") {
            Some(value) if value.is_nil() => {}
            Some(Value::Set(items) | Value::OrderedSet(items)) => {
                if items.iter().any(|item| item.as_keyword().is_none()) {
                    errors.push(format!("{label} :touched holds a non-keyword"));
                }
            }
            Some(_) => errors.push(format!("{label} :touched is not a set of keywords or nil")),
            None => errors.push(format!("{label} has no :touched")),
        },
        "set-remote-synced" => {
            if let Some(value) = operation.get_kw("remote-synced") {
                if !value.is_nil() && !matches!(value, Value::Bool(_)) {
                    errors.push(format!("{label} :remote-synced is not a boolean or nil"));
                }
            }
        }
        other => errors.push(format!("{label} has unknown :type {other}")),
    }
}

fn check_del_obj(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "id", "del-obj", errors);
    check_optional_uuid(change, "page-id", "del-obj", errors);
    check_optional_uuid(change, "component-id", "del-obj", errors);
    check_optional_bool(change, "ignore-touched", "del-obj", errors);
}

fn check_mov_objects(change: &Map, errors: &mut Vec<String>) {
    check_optional_uuid(change, "page-id", "mov-objects", errors);
    check_optional_uuid(change, "component-id", "mov-objects", errors);
    check_optional_bool(change, "ignore-touched", "mov-objects", errors);
    check_optional_bool(change, "allow-altering-copies", "mov-objects", errors);
    check_required_uuid(change, "parent-id", "mov-objects", errors);
    check_uuid_collection(change, "shapes", "mov-objects", errors);
    check_maybe_integer(change, "index", "mov-objects", errors);
    if let Some(value) = change.get_kw("after-shape") {
        if !value.is_nil() && value.as_uuid().is_none() {
            errors.push("mov-objects :after-shape is not a uuid or nil".to_owned());
        }
    }
}

fn check_reorder_children(change: &Map, errors: &mut Vec<String>) {
    check_optional_uuid(change, "page-id", "reorder-children", errors);
    check_optional_uuid(change, "component-id", "reorder-children", errors);
    check_optional_bool(change, "ignore-touched", "reorder-children", errors);
    check_optional_bool(change, "allow-altering-copies", "reorder-children", errors);
    check_required_uuid(change, "parent-id", "reorder-children", errors);
    check_uuid_collection(change, "shapes", "reorder-children", errors);
}

fn check_reg_objects(change: &Map, errors: &mut Vec<String>) {
    check_optional_uuid(change, "page-id", "reg-objects", errors);
    check_optional_uuid(change, "component-id", "reg-objects", errors);
    check_uuid_collection(change, "shapes", "reg-objects", errors);
}

fn check_fix_obj(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "id", "fix-obj", errors);
    check_optional_uuid(change, "page-id", "fix-obj", errors);
    check_optional_uuid(change, "component-id", "fix-obj", errors);
    if let Some(value) = change.get_kw("fix") {
        if value.as_keyword().is_none() {
            errors.push("fix-obj :fix is not a keyword".to_owned());
        }
    }
}

fn check_library_color_change(change: &Map, label: &str, errors: &mut Vec<String>) {
    match change.get_kw("color") {
        None => errors.push(format!("{label} has no :color")),
        Some(color) => check_library_color(color, label, errors),
    }
}

fn check_library_color(value: &Value, label: &str, errors: &mut Vec<String>) {
    let Some(color) = value.as_map() else {
        errors.push(format!("{label} :color is not a map"));
        return;
    };
    let label = format!("{label} :color");
    check_required_uuid(color, "id", &label, errors);
    check_required_text(color, "name", &label, errors);
    check_optional_string(color, "path", &label, errors);
    check_optional_unit(color, "opacity", &label, errors);
    check_optional_instant(color, "modified-at", &label, errors);
    if let Some(value) = color.get_kw("plugin-data") {
        if !value.is_nil() && value.as_map().is_none() {
            errors.push(format!("{label} :plugin-data is not a map or nil"));
        }
    }
    let present = ["color", "gradient", "image"]
        .iter()
        .filter(|key| color.get_kw(key).is_some())
        .count();
    if present != 1 {
        errors.push(format!(
            "{label} needs exactly one of :color, :gradient or :image"
        ));
    }
    if let Some(value) = color.get_kw("color") {
        if !value.as_str().is_some_and(hex_color) {
            errors.push(format!("{label} has a non-hex :color"));
        }
    }
    if let Some(value) = color.get_kw("gradient") {
        check_library_gradient(value, &label, errors);
    }
    if let Some(value) = color.get_kw("image") {
        check_library_image(value, &label, errors);
    }
    fileschema::check_closed(
        &label,
        color,
        &[
            "id",
            "name",
            "path",
            "opacity",
            "modified-at",
            "plugin-data",
            "color",
            "gradient",
            "image",
        ],
        errors,
    );
}

fn check_library_gradient(value: &Value, label: &str, errors: &mut Vec<String>) {
    let label = format!("{label} :gradient");
    let Some(gradient) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    fileschema::check_closed(
        &label,
        gradient,
        &[
            "type", "start-x", "start-y", "end-x", "end-y", "width", "stops",
        ],
        errors,
    );
    check_keyword_one_of(gradient, "type", &["linear", "radial"], &label, errors);
    for key in ["start-x", "start-y", "end-x", "end-y", "width"] {
        check_required_safe_number(gradient, key, &label, errors);
    }
    match gradient.get_kw("stops") {
        None => errors.push(format!("{label} has no :stops")),
        Some(value) => {
            let Some(stops) = value.items() else {
                errors.push(format!("{label} :stops is not a vector"));
                return;
            };
            if stops.is_empty() {
                errors.push(format!("{label} :stops is empty"));
            }
            for (index, stop) in stops.iter().enumerate() {
                let stop_label = format!("{label} :stops[{index}]");
                let Some(stop) = stop.as_map() else {
                    errors.push(format!("{stop_label} is not a map"));
                    continue;
                };
                match stop.get_kw("color") {
                    Some(value) if value.as_str().is_some_and(hex_color) => {}
                    Some(_) => errors.push(format!("{stop_label} :color is not a hex color")),
                    None => errors.push(format!("{stop_label} has no :color")),
                }
                check_optional_unit(stop, "opacity", &stop_label, errors);
                check_required_unit(stop, "offset", &stop_label, errors);
            }
        }
    }
}

fn check_library_image(value: &Value, label: &str, errors: &mut Vec<String>) {
    let label = format!("{label} :image");
    let Some(image) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    fileschema::check_closed(
        &label,
        image,
        &[
            "width",
            "height",
            "mtype",
            "id",
            "name",
            "keep-aspect-ratio",
            "transform",
        ],
        errors,
    );
    check_required_non_negative_integer(image, "width", &label, errors);
    check_required_non_negative_integer(image, "height", &label, errors);
    check_required_text(image, "mtype", &label, errors);
    check_required_uuid(image, "id", &label, errors);
    check_optional_text(image, "name", &label, errors);
    check_optional_bool(image, "keep-aspect-ratio", &label, errors);
    if let Some(value) = image.get_kw("transform") {
        let Some(transform) = value.as_map() else {
            errors.push(format!("{label} :transform is not a map"));
            return;
        };
        let transform_label = format!("{label} :transform");
        fileschema::check_closed(
            &transform_label,
            transform,
            &["x", "y", "width", "height"],
            errors,
        );
        for key in ["x", "y", "width", "height"] {
            if let Some(value) = transform.get_kw(key) {
                if !safe_number(value) {
                    errors.push(format!("{transform_label} :{key} is not a safe number"));
                }
            }
        }
    }
}

fn check_media_change(change: &Map, label: &str, errors: &mut Vec<String>) {
    let Some(object) = change.get_kw("object") else {
        errors.push(format!("{label} has no :object"));
        return;
    };
    let Some(media) = object.as_map() else {
        errors.push(format!("{label} :object is not a map"));
        return;
    };
    let label = format!("{label} :object");
    check_required_uuid(media, "id", &label, errors);
    check_required_string(media, "name", &label, errors);
    check_required_safe_integer(media, "width", &label, errors);
    check_required_safe_integer(media, "height", &label, errors);
    check_required_string(media, "mtype", &label, errors);
    check_required_uuid(media, "media-id", &label, errors);
    check_optional_uuid(media, "file-id", &label, errors);
    check_optional_uuid(media, "thumbnail-id", &label, errors);
    check_optional_bool(media, "is-local", &label, errors);
    check_optional_instant(media, "created-at", &label, errors);
    check_optional_instant(media, "deleted-at", &label, errors);
}

fn check_add_component(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "id", "add-component", errors);
    check_required_string(change, "name", "add-component", errors);
    check_required_string(change, "path", "add-component", errors);
    check_required_uuid(change, "main-instance-id", "add-component", errors);
    check_required_uuid(change, "main-instance-page", "add-component", errors);
    check_optional_uuid(change, "variant-id", "add-component", errors);
    check_variant_properties(change, "add-component", errors);
}

fn check_mod_component(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "id", "mod-component", errors);
    check_optional_string(change, "name", "mod-component", errors);
    check_optional_string(change, "path", "mod-component", errors);
    check_optional_uuid(change, "variant-id", "mod-component", errors);
    check_variant_properties(change, "mod-component", errors);
}

fn check_variant_properties(change: &Map, label: &str, errors: &mut Vec<String>) {
    let Some(value) = change.get_kw("variant-properties") else {
        return;
    };
    let Some(items) = value.items() else {
        errors.push(format!("{label} :variant-properties is not a vector"));
        return;
    };
    for (index, item) in items.iter().enumerate() {
        let property_label = format!("{label} :variant-properties[{index}]");
        let Some(property) = item.as_map() else {
            errors.push(format!("{property_label} is not a map"));
            continue;
        };
        for key in ["name", "value"] {
            match property.get_kw(key) {
                Some(value)
                    if value
                        .as_str()
                        .is_some_and(|text| text.chars().count() <= 60) => {}
                Some(_) => errors.push(format!(
                    "{property_label} :{key} is not a string of at most 60 chars"
                )),
                None => errors.push(format!("{property_label} has no :{key}")),
            }
        }
    }
}

fn check_del_component(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "id", "del-component", errors);
    if let Some(value) = change.get_kw("delta") {
        check_point_at(value, "del-component :delta", errors);
    }
    check_optional_bool(change, "skip-undelete?", "del-component", errors);
}

fn check_typography_change(change: &Map, label: &str, errors: &mut Vec<String>) {
    let Some(value) = change.get_kw("typography") else {
        errors.push(format!("{label} has no :typography"));
        return;
    };
    let Some(typography) = value.as_map() else {
        errors.push(format!("{label} :typography is not a map"));
        return;
    };
    let label = format!("{label} :typography");
    check_required_uuid(typography, "id", &label, errors);
    for key in [
        "name",
        "font-id",
        "font-family",
        "font-variant-id",
        "font-size",
        "font-weight",
        "font-style",
        "line-height",
        "letter-spacing",
        "text-transform",
    ] {
        check_required_string(typography, key, &label, errors);
    }
    check_optional_instant(typography, "modified-at", &label, errors);
    check_optional_maybe_string(typography, "path", &label, errors);
    if let Some(value) = typography.get_kw("plugin-data") {
        if !value.is_nil() && value.as_map().is_none() {
            errors.push(format!("{label} :plugin-data is not a map or nil"));
        }
    }
}

fn check_set_tokens_lib(change: &Map, errors: &mut Vec<String>) {
    match change.get_kw("tokens-lib") {
        None => errors.push("set-tokens-lib has no :tokens-lib".to_owned()),
        Some(value) if value.is_nil() => {}
        Some(Value::Tagged { tag, rep }) if tag == "penpot/tokens-lib/v1.4" => {
            check_tokens_lib_value(rep, errors);
        }
        Some(Value::Tagged { tag, .. }) => {
            errors.push(format!(
                "set-tokens-lib :tokens-lib has unsupported tag {tag}"
            ));
        }
        // The plain map form carries the same three fields as the tagged
        // payload, so it gets the same tree checks.
        Some(value @ (Value::Map(_) | Value::OrderedMap(_))) => {
            check_tokens_lib_value(value, errors);
        }
        Some(_) => {
            errors.push("set-tokens-lib :tokens-lib is not a tokens library or nil".to_owned());
        }
    }
}

/// `schema:tokens-lib` wraps `[sets themes active-themes]`; the three fields
/// are also accepted in map form and checked the same way.
fn check_tokens_lib_value(rep: &Value, errors: &mut Vec<String>) {
    match rep {
        Value::List(items) | Value::Array(items) => {
            let [sets, themes, active] = items.as_slice() else {
                errors.push(format!(
                    "set-tokens-lib :tokens-lib must hold 3 items, found {}",
                    items.len()
                ));
                return;
            };
            let mut ids = BTreeSet::new();
            check_token_sets_tree(sets, "set-tokens-lib :sets", errors, &mut ids);
            check_token_themes_tree(themes, "set-tokens-lib :themes", errors);
            check_string_set_value(active, "set-tokens-lib :active-themes", errors);
        }
        Value::Map(map) | Value::OrderedMap(map) => {
            let mut ids = BTreeSet::new();
            for (key, label) in [
                ("sets", "set-tokens-lib :sets"),
                ("themes", "set-tokens-lib :themes"),
                ("active-themes", "set-tokens-lib :active-themes"),
            ] {
                match map.get_kw(key) {
                    Some(value) if key == "active-themes" => {
                        check_string_set_value(value, label, errors);
                    }
                    Some(value) if key == "sets" => {
                        check_token_sets_tree(value, label, errors, &mut ids);
                    }
                    Some(value) => check_token_themes_tree(value, label, errors),
                    None => errors.push(format!("set-tokens-lib has no :{key}")),
                }
            }
        }
        _ => errors.push("set-tokens-lib :tokens-lib payload is not a list or map".to_owned()),
    }
}

/// `schema:token-sets`: an ordered map of string keys whose leaves are token
/// sets, with no repeated set ids across the tree.
fn check_token_sets_tree(
    value: &Value,
    label: &str,
    errors: &mut Vec<String>,
    ids: &mut BTreeSet<Uuid>,
) {
    match value {
        Value::Tagged { tag, .. } if tag.starts_with("penpot/token-set") => {
            check_token_set_attrs(value, label, errors);
            if let Some(id) = tagged_map(value)
                .and_then(|set| set.get_kw("id"))
                .and_then(Value::as_uuid)
            {
                if !ids.insert(id) {
                    errors.push(format!("{label} has a repeated set id {id}"));
                }
            }
        }
        Value::OrderedMap(map) if map.get_kw("id").is_some() => {
            check_token_set_attrs(value, label, errors);
            if let Some(id) = map.get_kw("id").and_then(Value::as_uuid) {
                if !ids.insert(id) {
                    errors.push(format!("{label} has a repeated set id {id}"));
                }
            }
        }
        Value::OrderedMap(map) => {
            for (key, node) in map.iter() {
                let Some(name) = key.as_str() else {
                    errors.push(format!("{label} has a non-string key"));
                    continue;
                };
                check_token_sets_tree(node, &format!("{label}[{name}]"), errors, ids);
            }
        }
        Value::Map(_) => errors.push(format!("{label} is not an ordered map")),
        _ => errors.push(format!("{label} is not a token set or group")),
    }
}

/// `schema:token-themes`: group -> name -> theme, both levels ordered maps.
fn check_token_themes_tree(value: &Value, label: &str, errors: &mut Vec<String>) {
    let Value::OrderedMap(groups) = value else {
        errors.push(format!("{label} is not an ordered map"));
        return;
    };
    for (group_key, names) in groups.iter() {
        let Some(group) = group_key.as_str() else {
            errors.push(format!("{label} has a non-string key"));
            continue;
        };
        let Value::OrderedMap(names) = names else {
            errors.push(format!("{label}[{group}] is not an ordered map"));
            continue;
        };
        for (name_key, theme) in names.iter() {
            let Some(name) = name_key.as_str() else {
                errors.push(format!("{label}[{group}] has a non-string key"));
                continue;
            };
            check_token_theme_attrs(theme, &format!("{label}[{group}][{name}]"), errors);
        }
    }
}

fn check_string_set_value(value: &Value, label: &str, errors: &mut Vec<String>) {
    match value {
        Value::Set(items) | Value::OrderedSet(items) => {
            if items.iter().any(|item| item.as_str().is_none()) {
                errors.push(format!("{label} holds a non-string"));
            }
        }
        _ => errors.push(format!("{label} is not a set of strings")),
    }
}

fn check_set_token(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "set-id", "set-token", errors);
    check_required_uuid(change, "token-id", "set-token", errors);
    match change.get_kw("attrs") {
        None => errors.push("set-token has no :attrs".to_owned()),
        Some(value) if value.is_nil() => {}
        Some(value) => check_token_attrs(value, "set-token :attrs", errors),
    }
}

fn check_token_attrs(value: &Value, label: &str, errors: &mut Vec<String>) {
    let Some(token) = tagged_map(value) else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    check_required_uuid(token, "id", label, errors);
    match token.get_kw("name") {
        Some(value) if value.as_str().is_some_and(valid_token_name) => {}
        Some(_) => errors.push(format!("{label} :name is not a token name")),
        None => errors.push(format!("{label} has no :name")),
    }
    match token.get_kw("type") {
        Some(value) if value.as_keyword().is_some_and(is_token_type) => {}
        Some(_) => errors.push(format!("{label} :type is not a token type")),
        None => errors.push(format!("{label} has no :type")),
    }
    if token.get_kw("value").is_none() {
        errors.push(format!("{label} has no :value"));
    }
    check_optional_string(token, "description", label, errors);
    check_optional_instant(token, "modified-at", label, errors);
}

fn is_token_type(kind: &str) -> bool {
    matches!(
        kind,
        "boolean"
            | "border-radius"
            | "color"
            | "dimensions"
            | "font-family"
            | "font-size"
            | "font-weight"
            | "letter-spacing"
            | "number"
            | "opacity"
            | "other"
            | "rotation"
            | "shadow"
            | "sizing"
            | "spacing"
            | "string"
            | "stroke-width"
            | "text-case"
            | "text-decoration"
            | "typography"
    )
}

/// Tokens, sets and themes reach changes as either plain maps or tagged
/// `penpot/token*` values whose rep wraps the attribute map.
fn tagged_map(value: &Value) -> Option<&Map> {
    match value {
        Value::Tagged { rep, .. } => match &**rep {
            Value::List(items) | Value::Array(items) => items.first().and_then(Value::as_map),
            Value::Map(map) | Value::OrderedMap(map) => Some(map),
            _ => None,
        },
        other => other.as_map(),
    }
}

fn check_set_token_set(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "id", "set-token-set", errors);
    match change.get_kw("attrs") {
        None => errors.push("set-token-set has no :attrs".to_owned()),
        Some(value) if value.is_nil() => {}
        Some(value) => check_token_set_attrs(value, "set-token-set :attrs", errors),
    }
}

fn check_token_set_attrs(value: &Value, label: &str, errors: &mut Vec<String>) {
    let Some(token_set) = tagged_map(value) else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    check_required_uuid(token_set, "id", label, errors);
    check_required_string(token_set, "name", label, errors);
    check_optional_string(token_set, "description", label, errors);
    check_optional_instant(token_set, "modified-at", label, errors);
    if let Some(tokens) = token_set.get_kw("tokens") {
        let Value::OrderedMap(tokens) = tokens else {
            errors.push(format!("{label} :tokens is not an ordered map"));
            return;
        };
        for (key, token) in tokens.iter() {
            let Some(name) = key.as_str() else {
                errors.push(format!("{label} :tokens has a non-string key"));
                continue;
            };
            check_token_attrs(token, &format!("{label} :tokens[{name}]"), errors);
        }
    }
}

fn check_set_token_theme(change: &Map, errors: &mut Vec<String>) {
    check_required_uuid(change, "id", "set-token-theme", errors);
    match change.get_kw("attrs") {
        None => errors.push("set-token-theme has no :attrs".to_owned()),
        Some(value) if value.is_nil() => {}
        Some(value) => check_token_theme_attrs(value, "set-token-theme :attrs", errors),
    }
}

fn check_token_theme_attrs(value: &Value, label: &str, errors: &mut Vec<String>) {
    let Some(theme) = tagged_map(value) else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    match theme.get_kw("id") {
        Some(value) if value.as_uuid().is_some() => {}
        Some(value)
            if value
                .as_str()
                .is_some_and(|text| Uuid::parse_str(text).is_ok()) => {}
        Some(_) => errors.push(format!("{label} :id is not a uuid")),
        None => errors.push(format!("{label} has no :id")),
    }
    check_required_string(theme, "name", label, errors);
    check_optional_string(theme, "group", label, errors);
    check_optional_string(theme, "description", label, errors);
    check_optional_bool(theme, "is-source", label, errors);
    check_optional_string(theme, "external-id", label, errors);
    check_optional_instant(theme, "modified-at", label, errors);
    if let Some(sets) = theme.get_kw("sets") {
        match sets {
            Value::Set(items) | Value::OrderedSet(items) => {
                if items.iter().any(|item| item.as_str().is_none()) {
                    errors.push(format!("{label} :sets holds a non-string"));
                }
            }
            _ => errors.push(format!("{label} :sets is not a set of strings")),
        }
    }
}

fn check_move_token_set(change: &Map, label: &str, errors: &mut Vec<String>) {
    check_string_collection(change, "from-path", label, errors);
    check_string_collection(change, "to-path", label, errors);
    match change.get_kw("before-path") {
        None => errors.push(format!("{label} has no :before-path")),
        Some(value) if value.is_nil() => {}
        Some(value) => {
            check_string_collection_value(value, &format!("{label} :before-path"), errors);
        }
    }
    check_maybe_bool(change, "before-group", label, errors);
}

fn check_required_uuid(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(value) if value.as_uuid().is_some() => {}
        Some(_) => errors.push(format!("{label} :{key} is not a uuid")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_optional_uuid(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !value.is_nil() && value.as_uuid().is_none() {
            errors.push(format!("{label} :{key} is not a uuid"));
        }
    }
}

fn check_maybe_uuid(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(value) if value.is_nil() || value.as_uuid().is_some() => {}
        Some(_) => errors.push(format!("{label} :{key} is not a uuid or nil")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_optional_maybe_uuid(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !value.is_nil() && value.as_uuid().is_none() {
            errors.push(format!("{label} :{key} is not a uuid or nil"));
        }
    }
}

fn check_optional_string(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if value.as_str().is_none() {
            errors.push(format!("{label} :{key} is not a string"));
        }
    }
}

fn check_optional_maybe_string(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !value.is_nil() && value.as_str().is_none() {
            errors.push(format!("{label} :{key} is not a string or nil"));
        }
    }
}

fn check_required_string(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(value) if value.as_str().is_some() => {}
        Some(_) => errors.push(format!("{label} :{key} is not a string")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_required_text(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(value) if value.as_str().is_some_and(|text| !text.trim().is_empty()) => {}
        Some(_) => errors.push(format!("{label} :{key} is not a non-empty string")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_optional_text(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if value.as_str().is_none_or(|text| text.trim().is_empty()) {
            errors.push(format!("{label} :{key} is not a non-empty string"));
        }
    }
}

fn check_required_integer(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(Value::Integer(_)) => {}
        Some(_) => errors.push(format!("{label} :{key} is not an integer")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_required_safe_integer(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(Value::Integer(number)) if (-2_147_483_648..=2_147_483_647).contains(number) => {}
        Some(_) => errors.push(format!("{label} :{key} is not a safe integer")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_required_non_negative_integer(
    map: &Map,
    key: &str,
    label: &str,
    errors: &mut Vec<String>,
) {
    match map.get_kw(key) {
        Some(Value::Integer(number)) if (0..=2_147_483_647).contains(number) => {}
        Some(_) => errors.push(format!("{label} :{key} is not a non-negative integer")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_required_unit(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(value)
            if value
                .as_f64()
                .is_some_and(|number| (0.0..=1.0).contains(&number)) => {}
        Some(_) => errors.push(format!("{label} :{key} is not between 0 and 1")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_optional_unit(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !value
            .as_f64()
            .is_some_and(|number| (0.0..=1.0).contains(&number))
        {
            errors.push(format!("{label} :{key} is not between 0 and 1"));
        }
    }
}

fn check_optional_instant(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !matches!(value, Value::Instant(_)) {
            errors.push(format!("{label} :{key} is not an instant"));
        }
    }
}

fn check_keyword_one_of<'a>(
    map: &'a Map,
    key: &str,
    allowed: &[&str],
    label: &str,
    errors: &mut Vec<String>,
) -> Option<&'a str> {
    if let Some(value) = map.get_kw(key) {
        match value.as_keyword() {
            Some(value) if allowed.contains(&value) => Some(value),
            Some(_) => {
                errors.push(format!("{label} :{key} is not an allowed value"));
                None
            }
            None => {
                errors.push(format!("{label} :{key} is not a keyword"));
                None
            }
        }
    } else {
        errors.push(format!("{label} has no :{key}"));
        None
    }
}

fn check_optional_keyword(
    map: &Map,
    key: &str,
    allowed: &[&str],
    label: &str,
    errors: &mut Vec<String>,
) {
    if let Some(value) = map.get_kw(key) {
        match value.as_keyword() {
            Some(value) if allowed.contains(&value) => {}
            Some(_) => errors.push(format!("{label} :{key} is not an allowed value")),
            None => errors.push(format!("{label} :{key} is not a keyword")),
        }
    }
}

fn check_required_safe_number(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(value) if safe_number(value) => {}
        Some(_) => errors.push(format!("{label} :{key} is not a safe number")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_optional_number(map: &Map, key: &str, min: f64, label: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if value.is_nil() {
            return;
        }
        let number = value.as_f64();
        if number.is_none_or(|number| !safe_number(value) || number < min) {
            errors.push(format!(
                "{label} :{key} is below {min} or not a safe number"
            ));
        }
    }
}

fn check_maybe_safe_number(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(value) if value.is_nil() || safe_number(value) => {}
        Some(_) => errors.push(format!("{label} :{key} is not a safe number or nil")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_maybe_integer(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !value.is_nil() && !matches!(value, Value::Integer(_)) {
            errors.push(format!("{label} :{key} is not an integer or nil"));
        }
    }
}

fn check_optional_bool(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !matches!(value, Value::Bool(_)) {
            errors.push(format!("{label} :{key} is not a boolean"));
        }
    }
}

fn check_uuid_collection(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(value) => {
            let Some(items) = value.items() else {
                errors.push(format!("{label} :{key} is not a vector of uuids"));
                return;
            };
            if items.iter().any(|item| item.as_uuid().is_none()) {
                errors.push(format!("{label} :{key} holds a non-uuid"));
            }
        }
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_uuid_set(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(Value::Set(items) | Value::OrderedSet(items)) => {
            if items.iter().any(|item| item.as_uuid().is_none()) {
                errors.push(format!("{label} :{key} holds a non-uuid"));
            }
        }
        Some(_) => errors.push(format!("{label} :{key} is not a set of uuids")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_string_collection(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(value) => check_string_collection_value(value, &format!("{label} :{key}"), errors),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_string_collection_value(value: &Value, label: &str, errors: &mut Vec<String>) {
    let Some(items) = value.items() else {
        errors.push(format!("{label} is not a vector of strings"));
        return;
    };
    if items.iter().any(|item| item.as_str().is_none()) {
        errors.push(format!("{label} holds a non-string"));
    }
}

fn check_maybe_bool(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(value) if value.is_nil() || matches!(value, Value::Bool(_)) => {}
        Some(_) => errors.push(format!("{label} :{key} is not a boolean or nil")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn check_point_at(value: &Value, label: &str, errors: &mut Vec<String>) {
    let Some(point) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    for key in ["x", "y"] {
        match point.get_kw(key) {
            Some(value) if safe_number(value) => {}
            Some(_) => errors.push(format!("{label} :{key} is not a safe number")),
            None => errors.push(format!("{label} has no :{key}")),
        }
    }
}

fn check_grid_color(params: &Map, label: &str, errors: &mut Vec<String>) {
    match params.get_kw("color") {
        Some(value) => {
            let Some(color) = value.as_map() else {
                errors.push(format!("{label} :color is not a map"));
                return;
            };
            check_optional_hex(color, "color", &format!("{label} :color"), errors);
            if color.get_kw("color").and_then(Value::as_str).is_none() {
                errors.push(format!("{label} :color has no string :color"));
            }
            check_required_safe_number(color, "opacity", &format!("{label} :color"), errors);
        }
        None => errors.push(format!("{label} has no :color")),
    }
}

fn check_optional_hex(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !value.is_nil() && !value.as_str().is_some_and(hex_color) {
            errors.push(format!("{label} :{key} is not a hex color"));
        }
    }
}

fn check_maybe_hex(map: &Map, key: &str, label: &str, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(value) if value.is_nil() || value.as_str().is_some_and(hex_color) => {}
        Some(_) => errors.push(format!("{label} :{key} is not a hex color or nil")),
        None => errors.push(format!("{label} has no :{key}")),
    }
}

fn safe_number(value: &Value) -> bool {
    match value {
        Value::Integer(number) => number.unsigned_abs() <= 2_147_483_647,
        other => other
            .as_f64()
            .is_some_and(|number| number.is_finite() && number.abs() <= 2_147_483_647.0),
    }
}

fn valid_token_name(name: &str) -> bool {
    let mut segments = name.split('.');
    let Some(first) = segments.next() else {
        return false;
    };
    if !first
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric() || first == '_' || first == '-')
    {
        return false;
    }
    let valid_segment = |segment: &str| {
        !segment.is_empty()
            && segment
                .chars()
                .all(|char| char.is_ascii_alphanumeric() || matches!(char, '_' | '-' | '$'))
    };
    valid_segment(first) && segments.all(valid_segment)
}

fn hex_color(value: &str) -> bool {
    let bytes = value.as_bytes();
    let digits = bytes.len().checked_sub(1);
    matches!(digits, Some(3 | 6))
        && bytes.first() == Some(&b'#')
        && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

fn set_comment_thread_position(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let page_id = page_id(change)?;
    let thread_id = required(change, "comment-thread-id")?.clone();
    let position = present(change, "position").cloned();
    let frame_id = present(change, "frame-id").cloned();
    with_page(data, page_id, |page| {
        let mut positions = match take(page, "comment-thread-positions") {
            Some(Value::Map(map)) => map,
            // The reference `(update page :comment-thread-positions dissoc
            // thread-id)` leaves a `nil` value behind on that path.
            Some(Value::Nil) | None => Map::new(),
            Some(other) => {
                page.insert(kw("comment-thread-positions"), other);
                return;
            }
        };
        if let (Some(position), Some(frame_id)) = (position, frame_id) {
            positions.insert(
                thread_id,
                Value::map([(kw("frame-id"), frame_id), (kw("position"), position)]),
            );
        } else {
            positions.remove(&thread_id);
        }
        if positions.is_empty() {
            page.remove(&kw("comment-thread-positions"));
        } else {
            page.insert(kw("comment-thread-positions"), Value::Map(positions));
        }
    });
    Ok(())
}

fn set_guide(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let page_id = page_id(change)?;
    let id = required(change, "id")?.clone();
    let params = present(change, "params").cloned();
    with_page(data, page_id, |page| {
        let mut entries = match take(page, "guides") {
            Some(Value::Map(map)) => map,
            Some(other) => {
                page.insert(kw("guides"), other);
                return;
            }
            None => Map::new(),
        };
        match params {
            Some(Value::Map(mut params)) => {
                params.insert(kw("id"), id.clone());
                entries.insert(id, Value::Map(params));
            }
            Some(other) => {
                page.insert(kw("guides"), other);
                return;
            }
            None => {
                entries.remove(&id);
            }
        }
        if entries.is_empty() {
            page.remove(&kw("guides"));
        } else {
            page.insert(kw("guides"), Value::Map(entries));
        }
    });
    Ok(())
}

fn set_flow(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let page_id = page_id(change)?;
    let id = required(change, "id")?.clone();
    let params = present(change, "params").cloned();
    with_page(data, page_id, |page| {
        let mut entries = match take(page, "flows") {
            Some(Value::Map(map)) => map,
            Some(other) => {
                page.insert(kw("flows"), other);
                return;
            }
            None => Map::new(),
        };
        match params {
            Some(Value::Map(mut params)) => {
                params.insert(kw("id"), id.clone());
                entries.insert(id, Value::Map(params));
            }
            Some(other) => {
                page.insert(kw("flows"), other);
                return;
            }
            None => {
                entries.remove(&id);
            }
        }
        if entries.is_empty() {
            page.remove(&kw("flows"));
        } else {
            page.insert(kw("flows"), Value::Map(entries));
        }
    });
    Ok(())
}

fn set_default_grid(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let page_id = page_id(change)?;
    let grid_type = required(change, "grid-type")?.clone();
    let params = present(change, "params").cloned();
    with_page(data, page_id, |page| {
        let mut entries = match take(page, "default-grids") {
            Some(Value::Map(map)) => map,
            Some(other) => {
                page.insert(kw("default-grids"), other);
                return;
            }
            None => Map::new(),
        };
        match params {
            Some(params) => {
                entries.insert(grid_type, params);
            }
            None => {
                entries.remove(&grid_type);
            }
        }
        if entries.is_empty() {
            page.remove(&kw("default-grids"));
        } else {
            page.insert(kw("default-grids"), Value::Map(entries));
        }
    });
    Ok(())
}

fn add_page(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let page = match change.get_kw("page") {
        Some(Value::Map(page)) => {
            if change.get_kw("id").is_some() && change.get_kw("name").is_some() {
                return Err(conflict("id+name or page should be provided, never both"));
            }
            Value::Map(page.clone())
        }
        Some(Value::Nil) | None => {
            let id = required_uuid(change, "id")?;
            let name = required(change, "name")?
                .as_str()
                .ok_or_else(|| invalid_change(":name must be a string"))?;
            make_empty_page(id, name)
        }
        Some(_) => return Err(invalid_change(":page must be a map")),
    };
    let Value::Map(mut page) = page else {
        return Err(invalid_change("add-page :page must be a map"));
    };
    let id = page
        .get_kw("id")
        .and_then(Value::as_uuid)
        .ok_or_else(|| invalid_change("add-page page without :id"))?;
    let index = page.get_kw("index").cloned();
    page.remove(&kw("index"));
    let page = Value::Map(page);

    with_root_map(data, "pages-index", |pages| {
        pages.insert(Value::Uuid(id), page);
    });
    with_root_sequence(data, "pages", |items| {
        if items.contains(&Value::Uuid(id)) {
            // The reference `ctpl/add-page` is idempotent: an existing id is
            // neither appended nor moved.
            return;
        }
        match index.and_then(|value| value.as_i64()) {
            Some(index) => insert_at_index(items, index, Value::Uuid(id)),
            None => items.push(Value::Uuid(id)),
        }
    });
    Ok(())
}

fn mod_page(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let page_id = page_id(change)?;
    with_page(data, page_id, |page| {
        set_string(page, change, "name", "name");
        set_string_or_remove(page, change, "background", "background");
        set_string_or_remove(page, change, "background-token", "background-token");
        set_string_or_remove(page, change, "pixel-grid-color", "pixel-grid-color");
        match change.get_kw("pixel-grid-opacity") {
            Some(Value::Nil) => {
                page.remove(&kw("pixel-grid-opacity"));
            }
            Some(value @ (Value::Double(_) | Value::Integer(_))) => {
                page.insert(kw("pixel-grid-opacity"), value.clone());
            }
            _ => {}
        }
    });
    Ok(())
}

fn set_plugin_data(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let object_type = required(change, "object-type")?
        .as_keyword()
        .ok_or_else(|| invalid_change("set-plugin-data :object-type must be a keyword"))?;
    let object_id = change.get_kw("object-id").cloned();
    let page_id = change.get_kw("page-id").and_then(Value::as_uuid);
    let namespace = required(change, "namespace")?.clone();
    let key = required(change, "key")?.clone();
    let value = change.get_kw("value").cloned().unwrap_or(Value::Nil);

    let mut apply =
        |target: &mut Map| set_plugin_entry(target, namespace.clone(), key.clone(), value.clone());
    match object_type {
        "file" => with_root(data, &mut apply),
        "page" => {
            let id = object_id
                .and_then(|value| value.as_uuid())
                .ok_or_else(|| invalid_change("set-plugin-data needs a uuid :object-id"))?;
            with_page(data, id, apply);
        }
        "shape" => {
            let id = page_id.ok_or_else(|| invalid_change("set-plugin-data needs :page-id"))?;
            let shape = object_id
                .and_then(|value| value.as_uuid())
                .ok_or_else(|| invalid_change("set-plugin-data needs a uuid :object-id"))?;
            with_shape(data, id, shape, &mut apply);
        }
        "color" => with_entry(data, "colors", object_id, &mut apply)?,
        "typography" => with_entry(data, "typographies", object_id, &mut apply)?,
        "component" => with_entry(data, "components", object_id, &mut apply)?,
        other => {
            return Err(invalid_change(&format!(
                "set-plugin-data object type '{other}' is not known"
            )))
        }
    }
    Ok(())
}

/// `(if (some? value) (assoc-in ...) (d/update-in-when data [:plugin-data
/// namespace] dissoc key))`. The reference leaves an empty namespace map,
/// or an empty `:plugin-data` map, behind; this mirrors that.
fn set_plugin_entry(target: &mut Map, namespace: Value, key: Value, value: Value) {
    let Some(Value::Map(mut plugin)) = take(target, "plugin-data") else {
        if value != Value::Nil {
            target.insert(
                kw("plugin-data"),
                Value::map([(namespace, Value::map([(key, value)]))]),
            );
        }
        return;
    };
    if value == Value::Nil {
        let Some(existing) = plugin.remove(&namespace) else {
            target.insert(kw("plugin-data"), Value::Map(plugin));
            return;
        };
        let updated = match existing {
            Value::Map(mut entries) => {
                entries.remove(&key);
                Value::Map(entries)
            }
            other => other,
        };
        plugin.insert(namespace, updated);
    } else {
        match plugin.remove(&namespace) {
            Some(Value::Map(mut entries)) => {
                entries.insert(key, value);
                plugin.insert(namespace, Value::Map(entries));
            }
            _ => {
                plugin.insert(namespace, Value::map([(key, value)]));
            }
        }
    }
    target.insert(kw("plugin-data"), Value::Map(plugin));
}

fn del_page(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    with_root_map(data, "pages-index", |pages| {
        pages.remove(&Value::Uuid(id));
    });
    with_root_sequence(data, "pages", |items| {
        items.retain(|item| item.as_uuid() != Some(id));
    });
    Ok(())
}

fn mov_page(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    let index = required_i64(change, "index")?;
    with_root_sequence(data, "pages", |items| {
        insert_at_index(items, index, Value::Uuid(id));
    });
    Ok(())
}

/// `ctst/add-shape`: insert the shape into the page or component object map,
/// then append its id to the parent's `:shapes`.
fn add_obj(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    let obj = required(change, "obj")?.clone();
    let Some(shape) = obj.clone().into_map() else {
        return Err(invalid_change(":obj must be a map"));
    };
    ensure_valid_shape(&obj, change)?;
    let frame_id = change.get_kw("frame-id").and_then(Value::as_uuid);
    let parent_id = change
        .get_kw("parent-id")
        .and_then(Value::as_uuid)
        .or(frame_id);
    let index = change.get_kw("index").and_then(Value::as_i64);
    let ignore_touched = is_true(change.get_kw("ignore-touched"));

    with_container(data, change, |container| {
        let Some(Value::Map(mut objects)) = take(container, "objects") else {
            return;
        };
        let parent = resolve_object_id(&objects, parent_id);
        let frame = resolve_object_id(&objects, frame_id);
        let mut shape = shape;
        shape.insert(kw("frame-id"), Value::Uuid(frame));
        shape.insert(kw("parent-id"), Value::Uuid(parent));
        shape.insert(kw("id"), Value::Uuid(id));
        objects.insert(Value::Uuid(id), Value::Map(shape));
        add_to_parent_shapes(&mut objects, parent, id, index, ignore_touched);
        container.insert(kw("objects"), Value::Map(objects));
    });
    Ok(())
}

/// `ctst/delete-shape`: drop the shape and every descendant, then remove the
/// id from the parent's `:shapes`.
fn del_obj(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    let ignore_touched = is_true(change.get_kw("ignore-touched"));
    with_container(data, change, |container| {
        let Some(Value::Map(mut objects)) = take(container, "objects") else {
            return;
        };
        let Some(target) = objects.get(&Value::Uuid(id)).cloned() else {
            container.insert(kw("objects"), Value::Map(objects));
            return;
        };
        let parent = target
            .get_kw("parent-id")
            .and_then(Value::as_uuid)
            .or_else(|| target.get_kw("frame-id").and_then(Value::as_uuid));
        let mut removed = vec![id];
        collect_descendants(&objects, id, &mut removed);
        for shape in removed {
            objects.remove(&Value::Uuid(shape));
        }
        if let Some(parent) = parent {
            remove_from_parent_shapes(&mut objects, parent, id, ignore_touched);
        }
        container.insert(kw("objects"), Value::Map(objects));
    });
    Ok(())
}

/// `:mod-obj`: run the operation list over one shape in place.
fn mod_obj(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    let operations: Vec<Value> = change
        .get_kw("operations")
        .and_then(Value::items)
        .unwrap_or_default()
        .into_iter()
        .cloned()
        .collect();
    let mut failure: Option<Cause> = None;
    with_container(data, change, |container| {
        let Some(Value::Map(mut objects)) = take(container, "objects") else {
            return;
        };
        let Some(mut shape) = objects.remove(&Value::Uuid(id)) else {
            container.insert(kw("objects"), Value::Map(objects));
            return;
        };
        if let Value::Map(map) = &mut shape {
            for operation in &operations {
                if let Err(cause) = apply_operation(map, operation) {
                    failure = Some(cause);
                    break;
                }
            }
        }
        if failure.is_none() {
            if let Err(cause) = ensure_valid_shape(&shape, change) {
                failure = Some(cause);
            }
        }
        objects.insert(Value::Uuid(id), shape);
        container.insert(kw("objects"), Value::Map(objects));
    });
    match failure {
        Some(cause) => Err(cause),
        None => Ok(()),
    }
}

/// `:mov-objects` / `ctn/move-objects`-style reparenting inside one
/// container.
fn mov_objects(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let parent_id = required_uuid(change, "parent-id")?;
    let shapes: Vec<Uuid> = change
        .get_kw("shapes")
        .and_then(Value::items)
        .unwrap_or_default()
        .into_iter()
        .filter_map(Value::as_uuid)
        .collect();
    let index = change.get_kw("index").and_then(Value::as_i64);
    let after_shape = change.get_kw("after-shape").and_then(Value::as_uuid);
    let allow_altering = is_true(change.get_kw("allow-altering-copies"));
    let syncing = is_true(change.get_kw("syncing"));

    let mut failure: Option<Cause> = None;
    with_container(data, change, |container| {
        let Some(Value::Map(mut objects)) = take(container, "objects") else {
            return;
        };
        if shapes.is_empty() || objects.get(&Value::Uuid(parent_id)).is_none() {
            container.insert(kw("objects"), Value::Map(objects));
            return;
        }
        let snapshot = objects.clone();
        for shape in &shapes {
            if !move_is_valid(&objects, *shape, parent_id, allow_altering || syncing) {
                container.insert(kw("objects"), Value::Map(objects));
                return;
            }
        }

        let parent = objects.get(&Value::Uuid(parent_id)).cloned();
        let Some(parent) = parent else {
            container.insert(kw("objects"), Value::Map(objects));
            return;
        };
        let resolved_index = match after_shape {
            Some(after) => parent
                .get_kw("shapes")
                .and_then(Value::items)
                .and_then(|items| {
                    items
                        .iter()
                        .position(|item| item.as_uuid() == Some(after))
                        .map(|position| i64::try_from(position + 1).unwrap_or(i64::MAX))
                })
                .or(index),
            None => index,
        };
        let frame_id = if is_frame(&parent) {
            parent_id
        } else {
            parent
                .get_kw("frame-id")
                .and_then(Value::as_uuid)
                .unwrap_or(ROOT_ID)
        };

        add_shapes_to_parent(&mut objects, parent_id, resolved_index, &shapes);
        for shape in &shapes {
            if let Some(Value::Map(entry)) = objects.remove(&Value::Uuid(*shape)) {
                let mut entry = entry;
                entry.insert(kw("parent-id"), Value::Uuid(parent_id));
                objects.insert(Value::Uuid(*shape), Value::Map(entry));
            }
        }
        for shape in &shapes {
            let previous = snapshot
                .get(&Value::Uuid(*shape))
                .and_then(|entry| entry.get_kw("parent-id").and_then(Value::as_uuid));
            if previous != Some(parent_id) {
                if let Some(previous) = previous {
                    remove_from_parent_shapes(&mut objects, previous, *shape, true);
                }
            }
            update_frame_id(&mut objects, frame_id, *shape);
        }
        for shape in &shapes {
            if let Some(value) = objects.get(&Value::Uuid(*shape)) {
                if let Err(cause) = ensure_valid_shape(value, change) {
                    failure = Some(cause);
                    break;
                }
            }
        }
        container.insert(kw("objects"), Value::Map(objects));
    });
    match failure {
        Some(cause) => Err(cause),
        None => Ok(()),
    }
}

fn move_is_valid(objects: &Map, shape: Uuid, parent: Uuid, allow_altering: bool) -> bool {
    let Some(entry) = objects.get(&Value::Uuid(shape)) else {
        return false;
    };
    let mut invalid: Vec<Uuid> = vec![shape];
    collect_descendants(objects, shape, &mut invalid);
    if invalid.contains(&parent) {
        return false;
    }
    if nesting_loop(objects, shape, parent) {
        return false;
    }
    if allow_altering {
        return true;
    }
    // The structure of a component copy must not change.
    let old_parent = entry
        .get_kw("parent-id")
        .and_then(Value::as_uuid)
        .and_then(|id| objects.get(&Value::Uuid(id)));
    let old_in_copy = old_parent.is_some_and(|parent| parent.get_kw("shape-ref").is_some());
    let new_in_copy = objects
        .get(&Value::Uuid(parent))
        .is_some_and(|parent| parent.get_kw("shape-ref").is_some());
    !old_in_copy && !new_in_copy
}

/// `cfh/components-nesting-loop?`: the moved subtree and the target parent
/// chain must not share a `:component-id`.
fn nesting_loop(objects: &Map, shape: Uuid, parent: Uuid) -> bool {
    let mut children: Vec<Uuid> = vec![shape];
    collect_descendants(objects, shape, &mut children);
    let children: BTreeSet<Uuid> = children
        .into_iter()
        .filter_map(|id| objects.get(&Value::Uuid(id)))
        .filter_map(|entry| entry.get_kw("component-id").and_then(Value::as_uuid))
        .collect();
    let mut parents: BTreeSet<Uuid> = BTreeSet::new();
    let mut current = Some(parent);
    while let Some(id) = current {
        let Some(entry) = objects.get(&Value::Uuid(id)) else {
            break;
        };
        if let Some(component) = entry.get_kw("component-id").and_then(Value::as_uuid) {
            parents.insert(component);
        }
        current = entry.get_kw("parent-id").and_then(Value::as_uuid);
        if current == Some(id) {
            break;
        }
    }
    children.intersection(&parents).next().is_some()
}

fn add_shapes_to_parent(objects: &mut Map, parent: Uuid, index: Option<i64>, shapes: &[Uuid]) {
    let Some(mut entry) = objects.remove(&Value::Uuid(parent)) else {
        return;
    };
    let Value::Map(map) = &mut entry else {
        objects.insert(Value::Uuid(parent), entry);
        return;
    };
    let mut current = match map.remove(&kw("shapes")) {
        Some(Value::List(items) | Value::Array(items)) => items,
        Some(Value::Nil) | None => Vec::new(),
        Some(other) => {
            map.insert(kw("shapes"), other);
            objects.insert(Value::Uuid(parent), entry);
            return;
        }
    };
    let values: Vec<Value> = shapes.iter().map(|id| Value::Uuid(*id)).collect();
    match index {
        Some(index) => insert_values_at_index(&mut current, index, &values),
        None => {
            for value in values {
                if !current.contains(&value) {
                    current.push(value);
                }
            }
        }
    }
    current.retain(|item| !item.is_nil());
    map.insert(kw("shapes"), Value::List(current));
    objects.insert(Value::Uuid(parent), entry);
}

fn insert_values_at_index(items: &mut Vec<Value>, index: i64, values: &[Value]) {
    let index = usize::try_from(index).unwrap_or(0).min(items.len());
    let (before, after) = items.split_at(index);
    let mut next = Vec::with_capacity(items.len() + values.len());
    next.extend(before.iter().filter(|item| !values.contains(item)).cloned());
    next.extend(values.iter().cloned());
    next.extend(after.iter().filter(|item| !values.contains(item)).cloned());
    *items = next;
}

/// `update-frame-id`: set the frame on the shape and, unless the shape is a
/// frame itself, on all descendants.
fn update_frame_id(objects: &mut Map, frame_id: Uuid, id: Uuid) {
    let Some(mut entry) = objects.remove(&Value::Uuid(id)) else {
        return;
    };
    let Value::Map(map) = &mut entry else {
        objects.insert(Value::Uuid(id), entry);
        return;
    };
    map.insert(kw("frame-id"), Value::Uuid(frame_id));
    let frame = map.get_kw("type").and_then(Value::as_keyword) == Some("frame");
    let children: Vec<Uuid> = map
        .get_kw("shapes")
        .and_then(Value::items)
        .unwrap_or_default()
        .into_iter()
        .filter_map(Value::as_uuid)
        .collect();
    objects.insert(Value::Uuid(id), entry);
    if !frame {
        for child in children {
            update_frame_id(objects, frame_id, child);
        }
    }
}

fn is_frame(shape: &Value) -> bool {
    shape.get_kw("type").and_then(Value::as_keyword) == Some("frame")
}

/// `:reorder-children` / `process-children-reordering`: reorder the parent's
/// child list by the position each id has in the change. Children the change
/// does not mention keep their relative order and sort first, which mirrors
/// the `-1` fallback in the reference.
fn reorder_children(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let parent_id = required_uuid(change, "parent-id")?;
    let shapes: Vec<Uuid> = change
        .get_kw("shapes")
        .and_then(Value::items)
        .unwrap_or_default()
        .into_iter()
        .filter_map(Value::as_uuid)
        .collect();
    let allow_altering = is_true(change.get_kw("allow-altering-copies"));

    with_container(data, change, |container| {
        let Some(Value::Map(mut objects)) = take(container, "objects") else {
            return;
        };
        let Some(parent) = objects.get(&Value::Uuid(parent_id)).cloned() else {
            container.insert(kw("objects"), Value::Map(objects));
            return;
        };
        let Some(Value::List(old_shapes) | Value::Array(old_shapes)) =
            parent.get_kw("shapes").cloned()
        else {
            container.insert(kw("objects"), Value::Map(objects));
            return;
        };
        if !allow_altering && parent.get_kw("shape-ref").is_some() {
            container.insert(kw("objects"), Value::Map(objects));
            return;
        }

        // `(group-by second ...)` keeps the first index for a repeated id.
        let mut index_of: std::collections::BTreeMap<Uuid, usize> =
            std::collections::BTreeMap::new();
        for (index, id) in shapes.iter().enumerate() {
            index_of.entry(*id).or_insert(index);
        }
        let mut new_shapes = old_shapes.clone();
        new_shapes.sort_by_key(|item| {
            item.as_uuid()
                .and_then(|id| index_of.get(&id).copied())
                .map_or(-1, |index| i64::try_from(index).unwrap_or(i64::MAX))
        });
        // The `-1` fallback matches the reference: unlisted children sort
        // first, and the stable sort keeps their original relative order.
        if new_shapes != old_shapes {
            if let Some(Value::Map(mut parent)) = objects.remove(&Value::Uuid(parent_id)) {
                parent.insert(kw("shapes"), Value::List(new_shapes));
                objects.insert(Value::Uuid(parent_id), Value::Map(parent));
            }
        }
        container.insert(kw("objects"), Value::Map(objects));
    });
    Ok(())
}

/// `:fix-obj` / `ctst/fix-broken-children`: drop child ids missing from the
/// object map. Any other repair code is a controlled internal error.
fn fix_obj(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    let fix = change
        .get_kw("fix")
        .and_then(Value::as_keyword)
        .unwrap_or("broken-children");
    if fix != "broken-children" {
        return Err(Cause::error(Value::map([
            (kw("type"), kw("internal")),
            (kw("code"), kw("fix-not-implemented")),
            (kw("fix"), kw(fix)),
        ])));
    }

    with_container(data, change, |container| {
        let Some(Value::Map(mut objects)) = take(container, "objects") else {
            return;
        };
        if let Some(Value::Map(mut shape)) = objects.remove(&Value::Uuid(id)) {
            if let Some(Value::List(children) | Value::Array(children)) =
                shape.remove(&kw("shapes"))
            {
                let kept: Vec<Value> = children
                    .into_iter()
                    .filter(|item| {
                        item.as_uuid()
                            .is_some_and(|child| objects.get(&Value::Uuid(child)).is_some())
                    })
                    .collect();
                shape.insert(kw("shapes"), Value::List(kept));
            }
            objects.insert(Value::Uuid(id), Value::Map(shape));
        }
        container.insert(kw("objects"), Value::Map(objects));
    });
    Ok(())
}

fn apply_operation(shape: &mut Map, operation: &Value) -> Result<(), Cause> {
    let kind = operation
        .get_kw("type")
        .and_then(Value::as_keyword)
        .ok_or_else(|| invalid_change("operation without a :type"))?;
    let ignore_touched = is_true(operation.get_kw("ignore-touched"));
    let ignore_geometry = is_true(operation.get_kw("ignore-geometry"));
    match kind {
        "assign" => {
            let Some(Value::Map(value)) = operation.get_kw("value") else {
                return Err(invalid_change("assign operation without a :value map"));
            };
            for (key, val) in value.iter() {
                let Some(attr) = key.as_keyword() else {
                    continue;
                };
                if attr == "type" {
                    continue;
                }
                if shape.get(key) == Some(val) {
                    continue;
                }
                set_shape_attr(shape, attr, val, ignore_touched, ignore_geometry);
            }
            Ok(())
        }
        "set" => {
            let attr = operation
                .get_kw("attr")
                .and_then(Value::as_keyword)
                .ok_or_else(|| invalid_change("set operation without a :attr"))?;
            let Some(val) = operation.get_kw("val") else {
                return Err(invalid_change("set operation without a :val"));
            };
            set_shape_attr(shape, attr, val, ignore_touched, ignore_geometry);
            Ok(())
        }
        "set-touched" => {
            let touched = operation.get_kw("touched");
            let in_copy = shape.get_kw("shape-ref").is_some();
            let empty = match touched {
                Some(Value::Set(set) | Value::OrderedSet(set)) => set.is_empty(),
                Some(Value::Nil) | None => true,
                Some(_) => false,
            };
            if !in_copy || empty {
                shape.remove(&kw("touched"));
            } else if let Some(touched) = touched {
                shape.insert(kw("touched"), touched.clone());
            }
            Ok(())
        }
        "set-remote-synced" => {
            let remote_synced = is_true(operation.get_kw("remote-synced"));
            if shape.get_kw("shape-ref").is_some() && remote_synced {
                shape.insert(kw("remote-synced"), Value::Bool(true));
            } else {
                shape.remove(&kw("remote-synced"));
            }
            Ok(())
        }
        other => Err(Cause::error(Value::map([
            (kw("type"), kw("not-implemented")),
            (kw("code"), kw("operation-not-implemented")),
            (
                kw("context"),
                Value::map([(kw("type"), Value::kw(other.to_owned()))]),
            ),
        ]))),
    }
}

/// `ctn/set-shape-attr`: write one attribute and mark the sync group on
/// component copies. The reference also annotates the shape value with a
/// `::touched` meta flag for its second processing pass; this port does not
/// run that pass, so the flag has no consumer here.
fn set_shape_attr(
    shape: &mut Map,
    attr: &str,
    val: &Value,
    ignore_touched: bool,
    ignore_geometry: bool,
) {
    let shape_type = shape.get_kw("type").and_then(Value::as_keyword);
    let group = sync_group(shape_type, attr);
    let current = shape.get_kw(attr).cloned();
    let ignore = ignore_touched || attr == "position-data";
    let geometry_group = matches!(group, Some("geometry-group"))
        || (matches!(group, Some("content-group")) && shape_type == Some("path"));
    let is_geometry = geometry_group && attr != "width" && attr != "height";
    let in_copy = shape.get_kw("shape-ref").is_some();
    let precision = if is_geometry { 1.0 } else { 0.001 };
    let equal = close_attrs(attr, val, current.as_ref(), precision);

    let mut groups: BTreeSet<&'static str> = BTreeSet::new();
    if attr == "applied-tokens" {
        groups.extend(token_groups(shape, val));
    }
    if let Some(group) = group {
        if !equal {
            groups.insert(group);
            if shape_type == Some("text") && attr == "content" {
                if let Some(current) = current.as_ref() {
                    groups.extend(text_diff_type(current, val));
                }
            }
        }
    }

    if in_copy && !groups.is_empty() && !ignore && (!ignore_geometry || !is_geometry) {
        add_touched_groups(shape, &groups);
        shape.remove(&kw("remote-synced"));
    }

    if val.is_nil() {
        shape.remove(&kw(attr));
    } else {
        shape.insert(kw(attr), val.clone());
    }
}

fn add_touched_groups(shape: &mut Map, groups: &BTreeSet<&'static str>) {
    let mut touched = match shape.remove(&kw("touched")) {
        Some(Value::Set(set) | Value::OrderedSet(set)) => set,
        _ => transit::Set::default(),
    };
    for group in groups {
        touched.insert(Value::kw((*group).to_owned()));
    }
    shape.insert(kw("touched"), Value::Set(touched));
}

/// `gsh/close-attrs?`: numeric attributes compare with a tolerance, the
/// structured geometry attributes compare field by field, everything else
/// uses equality.
fn close_attrs(attr: &str, val1: &Value, val2: Option<&Value>, precision: f64) -> bool {
    let numeric = matches!(val1, Value::Integer(_) | Value::Double(_))
        && matches!(val2, Some(Value::Integer(_) | Value::Double(_)));
    if numeric {
        return close_numbers(Some(val1), val2, precision);
    }
    match attr {
        "selrect" => ["x", "y", "x1", "y1", "x2", "y2", "width", "height"]
            .iter()
            .all(|key| {
                close_numbers(
                    val1.get_kw(key),
                    val2.and_then(|value| value.get_kw(key)),
                    precision,
                )
            }),
        "points" | "position-data" => {
            let left = val1.items().unwrap_or_default();
            let right = val2.and_then(Value::items).unwrap_or_default();
            left.iter().zip(right.iter()).all(|(a, b)| {
                close_numbers(a.get_kw("x"), b.get_kw("x"), precision)
                    && close_numbers(a.get_kw("y"), b.get_kw("y"), precision)
            })
        }
        _ => val2 == Some(val1),
    }
}

fn close_numbers(a: Option<&Value>, b: Option<&Value>, precision: f64) -> bool {
    match (a.and_then(Value::as_f64), b.and_then(Value::as_f64)) {
        (Some(a), Some(b)) => (a - b).abs() < precision,
        _ => false,
    }
}

/// `ctk/resolve-sync-group`.
fn sync_group(shape_type: Option<&str>, attr: &str) -> Option<&'static str> {
    Some(match attr {
        "content" => match shape_type {
            Some("path") => "geometry-group",
            Some("text") => "content-group",
            _ => return None,
        },
        "name" => "name-group",
        "fills" | "hide-fill-on-export" | "fill-color" | "fill-opacity" => "fill-group",
        "position-data" | "bool-type" | "bool-content" => "content-group",
        "hidden" => "visibility-group",
        "blocked" => "modifiable-group",
        "grow-type" | "font-family" | "font-size" | "font-style" | "font-weight" => {
            "text-font-group"
        }
        "letter-spacing" | "line-height" | "text-align" => "text-display-group",
        "strokes" | "stroke-width" => "stroke-group",
        "r1" | "r2" | "r3" | "r4" => "radius-group",
        "type" | "selrect" | "points" | "locked" | "proportion" | "proportion-lock" | "x" | "y"
        | "width" | "height" | "rotation" | "transform" | "transform-inverse" => "geometry-group",
        "opacity" | "blend-mode" => "layer-effects-group",
        "shadow" => "shadow-group",
        "blur" | "background-blur" => "blur-group",
        "masked-group" => "mask-group",
        "constraints-h" | "constraints-v" | "fixed-scroll" => "constraints-group",
        "exports" => "exports-group",
        "grids" => "grids-group",
        "show-content" => "show-content",
        "layout" => "layout-container",
        "layout-align-content" => "layout-align-content",
        "layout-align-items" => "layout-align-items",
        "layout-flex-dir" => "layout-flex-dir",
        "layout-gap" | "layout-gap-type" => "layout-gap",
        "layout-justify-content" => "layout-justify-content",
        "layout-justify-items" => "layout-justify-items",
        "layout-wrap-type" => "layout-wrap-type",
        "layout-padding-type" | "layout-padding" => "layout-padding",
        "layout-grid-dir" => "layout-grid-dir",
        "layout-grid-rows" => "layout-grid-rows",
        "layout-grid-columns" => "layout-grid-columns",
        "layout-grid-cells" => "layout-grid-cells",
        "layout-item-margin" => "layout-item-margin",
        "layout-item-margin-type" => "layout-item-margin-type",
        "layout-item-h-sizing" => "layout-item-h-sizing",
        "layout-item-v-sizing" => "layout-item-v-sizing",
        "layout-item-max-h" => "layout-item-max-h",
        "layout-item-min-h" => "layout-item-min-h",
        "layout-item-max-w" => "layout-item-max-w",
        "layout-item-min-w" => "layout-item-min-w",
        "layout-item-absolute" => "layout-item-absolute",
        "layout-item-z-index" => "layout-item-z-index",
        "layout-item-align-self" => "layout-item-align-self",
        _ => return None,
    })
}

/// `ctn/get-token-groups`: sync groups touched by a new `:applied-tokens`
/// value. Only keys that actually changed count.
fn token_groups(shape: &Map, new: &Value) -> BTreeSet<&'static str> {
    let old = shape.get_kw("applied-tokens").and_then(Value::as_map);
    let new = new.as_map();
    let mut changed: BTreeSet<String> = BTreeSet::new();
    for key in old
        .into_iter()
        .flat_map(Map::keys)
        .chain(new.into_iter().flat_map(Map::keys))
    {
        let Some(attr) = key.as_keyword() else {
            continue;
        };
        let before = old.and_then(|map| map.get(key));
        let after = new.and_then(|map| map.get(key));
        if before != after {
            changed.insert(attr.to_owned());
        }
    }
    let shape_type = shape.get_kw("type").and_then(Value::as_keyword);
    let mut groups: BTreeSet<&'static str> = BTreeSet::new();
    let mut text_content = false;
    for attr in &changed {
        text_content |= token_in_text_content(attr);
        if let Some(group) = sync_group(shape_type, token_shape_attr(attr)) {
            groups.insert(group);
        }
    }
    if shape_type == Some("text") && !groups.is_empty() && text_content {
        groups.insert("content-group");
        groups.insert("text-content-attribute");
    }
    groups
}

fn token_shape_attr(attr: &str) -> &str {
    match attr {
        "fill" => "fills",
        "stroke-color"
        | "stroke-width"
        | "stroke-width-top"
        | "stroke-width-right"
        | "stroke-width-bottom"
        | "stroke-width-left" => "strokes",
        other => other,
    }
}

fn token_in_text_content(attr: &str) -> bool {
    matches!(
        attr,
        "fill"
            | "font-family"
            | "font-size"
            | "font-weight"
            | "letter-spacing"
            | "line-height"
            | "text-case"
            | "text-decoration"
            | "typography"
    )
}

/// `cttx/get-diff-type`: classify a text `:content` change.
fn text_diff_type(a: &Value, b: &Value) -> BTreeSet<&'static str> {
    let mut out = BTreeSet::new();
    compare_text_content(a, b, &mut out);
    out
}

fn compare_text_content(a: &Value, b: &Value, out: &mut BTreeSet<&'static str>) {
    if a == b {
        return;
    }
    match (a.as_map(), b.as_map()) {
        (None, None) => {
            // Two different non-map nodes: only vectors are expected here;
            // the reference reports a structure change.
            out.insert("text-content-structure");
        }
        (Some(_), None) | (None, Some(_)) => {
            out.insert("text-content-structure");
        }
        (Some(a), Some(b)) => {
            for key in union_keys(a, b) {
                if key == "key" {
                    continue;
                }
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
    }
}

fn union_keys(a: &Map, b: &Map) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for key in a.keys().chain(b.keys()) {
        if let Some(name) = key.as_keyword() {
            if !keys.iter().any(|existing| existing == name) {
                keys.push(name.to_owned());
            }
        }
    }
    keys
}

/// `cttx/compare-text-attr`: only text node attributes count, defaults and
/// empty values are equal, and numeric text values compare with tolerance.
fn compare_text_attr(key: &str, a: Option<&Value>, b: Option<&Value>) -> bool {
    if !TEXT_NODE_ATTRS.contains(&key) {
        return false;
    }
    let default = default_text_attr(key);
    let a = normalize_text_attr(a, default);
    let b = normalize_text_attr(b, default);
    if a == b {
        return false;
    }
    match (
        a.as_deref().and_then(parse_number),
        b.as_deref().and_then(parse_number),
    ) {
        (Some(a), Some(b)) => (a - b).abs() >= 0.001,
        _ => true,
    }
}

fn normalize_text_attr(value: Option<&Value>, default: Option<&str>) -> Option<String> {
    let value = value?;
    let text = match value {
        Value::Integer(_) | Value::Double(_) => Some(value.as_f64()?.to_string()),
        Value::Str(text) => Some(text.clone()),
        Value::Nil => None,
        Value::List(items) | Value::Array(items) if items.is_empty() => None,
        _ => Some(format!("{value:?}")),
    }?;
    if text.is_empty() || Some(text.as_str()) == default {
        return None;
    }
    Some(text)
}

fn parse_number(text: &str) -> Option<f64> {
    text.parse().ok()
}

fn default_text_attr(key: &str) -> Option<&'static str> {
    Some(match key {
        "font-id" | "font-family" => "sourcesanspro",
        "font-variant-id" => "regular",
        "font-size" => "14",
        "font-weight" => "400",
        "font-style" => "normal",
        "line-height" => "1.2",
        "letter-spacing" => "0",
        "text-transform" | "text-decoration" => "none",
        "text-align" => "left",
        "text-direction" => "ltr",
        _ => return None,
    })
}

const TEXT_NODE_ATTRS: &[&str] = &[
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

/// `(if page-id ... (d/update-in-when data [:components component-id] ...))`.
fn with_container(data: &mut Value, change: &Value, apply: impl FnOnce(&mut Map)) {
    if let Some(page) = change.get_kw("page-id").and_then(Value::as_uuid) {
        with_page(data, page, apply);
    } else if let Some(component) = change.get_kw("component-id").and_then(Value::as_uuid) {
        with_existing_map(data, "components", |components| {
            let Some(mut entry) = components.remove(&Value::Uuid(component)) else {
                return;
            };
            if let Value::Map(map) = &mut entry {
                apply(map);
            }
            components.insert(Value::Uuid(component), entry);
        });
    }
}

/// `ctst/add-shape` resolves `:parent-id` and `:frame-id` against the object
/// map and falls back to `uuid/zero`.
fn resolve_object_id(objects: &Map, id: Option<Uuid>) -> Uuid {
    id.filter(|id| objects.get(&Value::Uuid(*id)).is_some())
        .unwrap_or(ROOT_ID)
}

fn add_to_parent_shapes(
    objects: &mut Map,
    parent: Uuid,
    id: Uuid,
    index: Option<i64>,
    ignore_touched: bool,
) {
    let Some(mut entry) = objects.remove(&Value::Uuid(parent)) else {
        return;
    };
    let Value::Map(map) = &mut entry else {
        objects.insert(Value::Uuid(parent), entry);
        return;
    };
    let mut shapes = match map.remove(&kw("shapes")) {
        Some(Value::List(items) | Value::Array(items)) => items,
        Some(Value::Nil) | None => Vec::new(),
        Some(other) => {
            map.insert(kw("shapes"), other);
            objects.insert(Value::Uuid(parent), entry);
            return;
        }
    };
    if !shapes.contains(&Value::Uuid(id)) {
        match index {
            Some(index) => insert_at_index(&mut shapes, index, Value::Uuid(id)),
            None => shapes.push(Value::Uuid(id)),
        }
    }
    // `d/vec-without-nils`
    shapes.retain(|item| !item.is_nil());
    map.insert(kw("shapes"), Value::List(shapes));
    if map.get_kw("shape-ref").is_some() && !ignore_touched {
        map.remove(&kw("remote-synced"));
    }
    objects.insert(Value::Uuid(parent), entry);
}

fn remove_from_parent_shapes(objects: &mut Map, parent: Uuid, id: Uuid, ignore_touched: bool) {
    let Some(mut entry) = objects.remove(&Value::Uuid(parent)) else {
        return;
    };
    let Value::Map(map) = &mut entry else {
        objects.insert(Value::Uuid(parent), entry);
        return;
    };
    match map.remove(&kw("shapes")) {
        Some(Value::List(items) | Value::Array(items)) => {
            let kept: Vec<Value> = items
                .into_iter()
                .filter(|item| item.as_uuid() != Some(id))
                .collect();
            map.insert(kw("shapes"), Value::List(kept));
        }
        Some(other) => {
            map.insert(kw("shapes"), other);
        }
        None => {}
    }
    if map.get_kw("shape-ref").is_some() && !ignore_touched {
        map.remove(&kw("remote-synced"));
    }
    objects.insert(Value::Uuid(parent), entry);
}

/// `cfh/get-children-ids`: every descendant, guarded against cycles.
fn collect_descendants(objects: &Map, id: Uuid, out: &mut Vec<Uuid>) {
    let Some(shape) = objects.get(&Value::Uuid(id)) else {
        return;
    };
    let Some(items) = shape.get_kw("shapes").and_then(Value::items) else {
        return;
    };
    for item in items {
        let Some(child) = item.as_uuid() else {
            continue;
        };
        if child == id || out.contains(&child) {
            continue;
        }
        out.push(child);
        collect_descendants(objects, child, out);
    }
}

/// `d/insert-at-index`: split the original sequence at `index`, drop every
/// occurrence of `value`, then insert it between both halves.
fn insert_at_index(items: &mut Vec<Value>, index: i64, value: Value) {
    let index = usize::try_from(index).unwrap_or(0).min(items.len());
    let (before, after) = items.split_at(index);
    let mut next = Vec::with_capacity(items.len() + 1);
    next.extend(before.iter().filter(|item| **item != value).cloned());
    next.push(value.clone());
    next.extend(after.iter().filter(|item| **item != value).cloned());
    *items = next;
}

fn add_color(data: &mut Value, change: &Value, timestamp_ms: i64) -> Result<(), Cause> {
    let Some(mut color) = required(change, "color")?.clone().into_map() else {
        return Err(invalid_change(":color must be a map"));
    };
    let id = color
        .get_kw("id")
        .and_then(Value::as_uuid)
        .ok_or_else(|| invalid_change(":color without :id"))?;
    color.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    with_root_map(data, "colors", |colors| {
        colors.insert(Value::Uuid(id), Value::Map(color));
    });
    Ok(())
}

/// `ctl/set-color`: replace an existing entry, never create one, and stamp
/// `:modified-at`.
fn mod_color(data: &mut Value, change: &Value, timestamp_ms: i64) -> Result<(), Cause> {
    let Some(mut color) = required(change, "color")?.clone().into_map() else {
        return Err(invalid_change(":color must be a map"));
    };
    let id = color
        .get_kw("id")
        .and_then(Value::as_uuid)
        .ok_or_else(|| invalid_change(":color without :id"))?;
    color.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    with_existing_map(data, "colors", |colors| {
        if colors.get(&Value::Uuid(id)).is_some() {
            colors.insert(Value::Uuid(id), Value::Map(color));
        }
    });
    Ok(())
}

fn add_typography(data: &mut Value, change: &Value, timestamp_ms: i64) -> Result<(), Cause> {
    let Some(mut typography) = required(change, "typography")?.clone().into_map() else {
        return Err(invalid_change(":typography must be a map"));
    };
    let id = typography
        .get_kw("id")
        .and_then(Value::as_uuid)
        .ok_or_else(|| invalid_change(":typography without :id"))?;
    typography.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    with_root_map(data, "typographies", |entries| {
        entries.insert(Value::Uuid(id), Value::Map(typography));
    });
    Ok(())
}

/// `ctyl/update-typography` with `merge`: an existing entry only, plus the
/// `:modified-at` stamp.
fn mod_typography(data: &mut Value, change: &Value, timestamp_ms: i64) -> Result<(), Cause> {
    let Some(typography) = required(change, "typography")?.clone().into_map() else {
        return Err(invalid_change(":typography must be a map"));
    };
    let id = typography
        .get_kw("id")
        .and_then(Value::as_uuid)
        .ok_or_else(|| invalid_change(":typography without :id"))?;
    with_existing_map(data, "typographies", |entries| {
        let Some(Value::Map(previous)) = entries.get(&Value::Uuid(id)).cloned() else {
            return;
        };
        let mut merged = previous;
        for (key, value) in typography.iter() {
            merged.insert(key.clone(), value.clone());
        }
        merged.insert(kw("modified-at"), Value::Instant(timestamp_ms));
        entries.insert(Value::Uuid(id), Value::Map(merged));
    });
    Ok(())
}

fn put_entry(data: &mut Value, collection: &str, change: &Value, field: &str) -> Result<(), Cause> {
    let Some(entry) = required(change, field)?.clone().into_map() else {
        return Err(invalid_change(&format!(":{field} must be a map")));
    };
    let id = entry
        .get_kw("id")
        .and_then(Value::as_uuid)
        .ok_or_else(|| invalid_change(&format!(":{field} without :id")))?;
    with_root_map(data, collection, |entries| {
        entries.insert(Value::Uuid(id), Value::Map(entry));
    });
    Ok(())
}

fn merge_entry(
    data: &mut Value,
    collection: &str,
    change: &Value,
    field: &str,
) -> Result<(), Cause> {
    let Some(entry) = required(change, field)?.clone().into_map() else {
        return Err(invalid_change(&format!(":{field} must be a map")));
    };
    let id = entry
        .get_kw("id")
        .and_then(Value::as_uuid)
        .ok_or_else(|| invalid_change(&format!(":{field} without :id")))?;
    with_existing_map(data, collection, |entries| {
        let Some(Value::Map(previous)) = entries.get(&Value::Uuid(id)).cloned() else {
            return;
        };
        let mut merged = previous;
        for (key, value) in entry.iter() {
            merged.insert(key.clone(), value.clone());
        }
        entries.insert(Value::Uuid(id), Value::Map(merged));
    });
    Ok(())
}

fn del_entry(data: &mut Value, collection: &str, change: &Value) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    with_existing_map(data, collection, |entries| {
        entries.remove(&Value::Uuid(id));
    });
    Ok(())
}

/// `ctkl/add-component`.
fn add_component(data: &mut Value, change: &Value, timestamp_ms: i64) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    let mut component = Map::new();
    component.insert(kw("id"), Value::Uuid(id));
    component.insert(kw("name"), required(change, "name")?.clone());
    component.insert(kw("path"), required(change, "path")?.clone());
    component.insert(
        kw("main-instance-id"),
        required(change, "main-instance-id")?.clone(),
    );
    component.insert(
        kw("main-instance-page"),
        required(change, "main-instance-page")?.clone(),
    );
    for field in ["annotation", "variant-id", "variant-properties"] {
        if let Some(value) = present(change, field) {
            component.insert(kw(field), value.clone());
        }
    }
    component.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    with_root_map(data, "components", |components| {
        components.insert(Value::Uuid(id), Value::Map(component));
    });
    Ok(())
}

/// `ctkl/mod-component`.
fn mod_component(data: &mut Value, change: &Value, timestamp_ms: i64) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    let Value::Map(root) = data else {
        return Ok(());
    };
    let Some(mut components) = remove_components(root) else {
        return Ok(());
    };
    let Some(mut entry) = components.remove(&Value::Uuid(id)) else {
        root.insert(kw("components"), Value::Map(components));
        return Ok(());
    };
    let Value::Map(component) = &mut entry else {
        components.insert(Value::Uuid(id), entry);
        root.insert(kw("components"), Value::Map(components));
        return Ok(());
    };
    let before = component.clone();
    for field in [
        "name",
        "path",
        "main-instance-id",
        "main-instance-page",
        "objects",
        "modified-at",
    ] {
        if let Some(value) = present(change, field) {
            component.insert(kw(field), value.clone());
        }
    }
    if change.get_kw("objects").is_some_and(Value::is_nil) {
        component.remove(&kw("objects"));
    }
    for field in ["annotation", "variant-id", "variant-properties"] {
        match change.get_kw(field) {
            Some(value) if value.is_nil() => {
                component.remove(&kw(field));
            }
            Some(value) => {
                component.insert(kw(field), value.clone());
            }
            None => {}
        }
    }
    if components_differ(&before, component) {
        component.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    }
    components.insert(Value::Uuid(id), entry);
    root.insert(kw("components"), Value::Map(components));
    Ok(())
}

/// `ctf/delete-component`.
fn del_component(data: &mut Value, change: &Value, timestamp_ms: i64) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    let skip_undelete = is_true(change.get_kw("skip-undelete?"));
    let (dx, dy) = point_delta(change);
    let Value::Map(root) = data else {
        return Ok(());
    };
    let Some(mut components) = remove_components(root) else {
        return Ok(());
    };
    let Some(mut entry) = components.remove(&Value::Uuid(id)) else {
        root.insert(kw("components"), Value::Map(components));
        return Ok(());
    };
    if skip_undelete {
        root.insert(kw("components"), Value::Map(components));
        return Ok(());
    }
    let Value::Map(component) = &mut entry else {
        components.insert(Value::Uuid(id), entry);
        root.insert(kw("components"), Value::Map(components));
        return Ok(());
    };
    if component
        .get_kw("objects")
        .is_none_or(|objects| objects.as_map().is_none_or(Map::is_empty))
    {
        if let Some(objects) = component_objects(root, component, dx, dy) {
            component.insert(kw("objects"), Value::Map(objects));
        }
    }
    component.insert(kw("deleted"), Value::Bool(true));
    component.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    components.insert(Value::Uuid(id), entry);
    root.insert(kw("components"), Value::Map(components));
    Ok(())
}

/// `ctf/restore-component`.
fn restore_component(data: &mut Value, change: &Value, timestamp_ms: i64) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    let page_id = required_uuid(change, "page-id")?;
    let Value::Map(root) = data else {
        return Ok(());
    };
    let Some(mut components) = remove_components(root) else {
        return Ok(());
    };
    let Some(mut entry) = components.remove(&Value::Uuid(id)) else {
        root.insert(kw("components"), Value::Map(components));
        return Ok(());
    };
    let Value::Map(component) = &mut entry else {
        components.insert(Value::Uuid(id), entry);
        root.insert(kw("components"), Value::Map(components));
        return Ok(());
    };
    if component.get_kw("variant-id").is_some() {
        let variant = main_instance_variant(root, page_id, component);
        component.insert(kw("variant-id"), variant);
    }
    component.remove(&kw("objects"));
    component.remove(&kw("deleted"));
    component.insert(kw("main-instance-page"), Value::Uuid(page_id));
    component.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    components.insert(Value::Uuid(id), entry);
    root.insert(kw("components"), Value::Map(components));
    Ok(())
}

/// `ctf/purge-component`.
fn purge_component(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    let Value::Map(root) = data else {
        return Ok(());
    };
    let Some(mut components) = remove_components(root) else {
        return Ok(());
    };
    components.remove(&Value::Uuid(id));
    root.insert(kw("components"), Value::Map(components));
    Ok(())
}

fn remove_components(root: &mut Map) -> Option<Map> {
    match root.remove(&kw("components")) {
        Some(Value::Map(components)) => Some(components),
        Some(other) => {
            root.insert(kw("components"), other);
            None
        }
        None => None,
    }
}

/// `load-component-objects`: the main instance and its descendants, moved by
/// `delta` so an undo of a cut-paste restores the old position.
fn component_objects(root: &Map, component: &Map, dx: f64, dy: f64) -> Option<Map> {
    let page_id = component
        .get_kw("main-instance-page")
        .and_then(Value::as_uuid)?;
    let main_id = component
        .get_kw("main-instance-id")
        .and_then(Value::as_uuid)?;
    let index = root.get_kw("pages-index")?.as_map()?;
    let page = index.get(&Value::Uuid(page_id))?.as_map()?;
    let objects = page.get_kw("objects")?.as_map()?;
    let mut ids = vec![main_id];
    collect_descendants(objects, main_id, &mut ids);
    let mut out = Map::new();
    for id in ids {
        if let Some(shape) = objects.get(&Value::Uuid(id)) {
            out.insert(Value::Uuid(id), move_shape(shape, dx, dy));
        }
    }
    Some(out)
}

fn main_instance_variant(root: &Map, page_id: Uuid, component: &Map) -> Value {
    let Some(main_id) = component
        .get_kw("main-instance-id")
        .and_then(Value::as_uuid)
    else {
        return Value::Nil;
    };
    root.get_kw("pages-index")
        .and_then(Value::as_map)
        .and_then(|index| index.get(&Value::Uuid(page_id)))
        .and_then(Value::as_map)
        .and_then(|page| page.get_kw("objects"))
        .and_then(Value::as_map)
        .and_then(|objects| objects.get(&Value::Uuid(main_id)))
        .and_then(|shape| shape.get_kw("variant-id"))
        .cloned()
        .unwrap_or(Value::Nil)
}

fn components_differ(before: &Map, after: &Map) -> bool {
    let ignored = |key: &Value| {
        matches!(
            key.as_keyword(),
            Some("annotation" | "modified-at" | "variant-id" | "variant-properties")
        )
    };
    let changed = |key: &Value| {
        if key.as_keyword() == Some("objects") {
            !same_object_ids(before.get(key), after.get(key))
        } else {
            before.get(key) != after.get(key)
        }
    };
    before
        .keys()
        .chain(after.keys())
        .any(|key| !ignored(key) && changed(key))
}

/// `ctk/extract-ids`: the object map keyed by id, so only the id set counts.
fn same_object_ids(before: Option<&Value>, after: Option<&Value>) -> bool {
    fn ids(value: Option<&Value>) -> BTreeSet<Uuid> {
        value
            .and_then(Value::as_map)
            .map(|objects| objects.keys().filter_map(Value::as_uuid).collect())
            .unwrap_or_default()
    }
    ids(before) == ids(after)
}

fn point_delta(change: &Value) -> (f64, f64) {
    let Some(Value::Map(delta)) = change.get_kw("delta") else {
        return (0.0, 0.0);
    };
    (
        delta.get_kw("x").and_then(Value::as_f64).unwrap_or(0.0),
        delta.get_kw("y").and_then(Value::as_f64).unwrap_or(0.0),
    )
}

/// `gsh/move`: selrect, points, x/y, position-data and path/bool content.
fn move_shape(shape: &Value, dx: f64, dy: f64) -> Value {
    if dx == 0.0 && dy == 0.0 {
        return shape.clone();
    }
    let mut shape = shape.clone();
    let Value::Map(map) = &mut shape else {
        return shape;
    };
    if let Some(value) = map.remove(&kw("selrect")) {
        match value {
            Value::Map(mut selrect) => {
                shift(&mut selrect, "x", dx);
                shift(&mut selrect, "y", dy);
                shift(&mut selrect, "x1", dx);
                shift(&mut selrect, "x2", dx);
                shift(&mut selrect, "y1", dy);
                shift(&mut selrect, "y2", dy);
                map.insert(kw("selrect"), Value::Map(selrect));
            }
            other => {
                map.insert(kw("selrect"), other);
            }
        }
    }
    if let Some(points) = map.remove(&kw("points")) {
        map.insert(kw("points"), move_points(&points, dx, dy));
    }
    shift(map, "x", dx);
    shift(map, "y", dy);
    if let Some(position_data) = map.remove(&kw("position-data")) {
        map.insert(kw("position-data"), move_points(&position_data, dx, dy));
    }
    if matches!(
        map.get_kw("type").and_then(Value::as_keyword),
        Some("path" | "bool")
    ) {
        if let Some(content) = map.remove(&kw("content")) {
            map.insert(kw("content"), move_content(&content, dx, dy));
        }
    }
    shape
}

fn move_points(points: &Value, dx: f64, dy: f64) -> Value {
    let (Value::List(items) | Value::Array(items)) = points else {
        return points.clone();
    };
    let moved = items
        .iter()
        .map(|point| {
            let mut point = point.clone();
            if let Value::Map(map) = &mut point {
                shift(map, "x", dx);
                shift(map, "y", dy);
            }
            point
        })
        .collect();
    Value::List(moved)
}

fn move_content(content: &Value, dx: f64, dy: f64) -> Value {
    let (Value::List(items) | Value::Array(items)) = content else {
        return content.clone();
    };
    let moved = items
        .iter()
        .map(|segment| {
            let mut segment = segment.clone();
            if let Value::Map(map) = &mut segment {
                if let Some(params) = map.remove(&kw("params")) {
                    if let Value::Map(mut params) = params {
                        shift(&mut params, "x", dx);
                        shift(&mut params, "y", dy);
                        shift(&mut params, "x1", dx);
                        shift(&mut params, "x2", dx);
                        shift(&mut params, "y1", dy);
                        shift(&mut params, "y2", dy);
                        map.insert(kw("params"), Value::Map(params));
                    } else {
                        map.insert(kw("params"), params);
                    }
                }
            }
            segment
        })
        .collect();
    Value::List(moved)
}

fn shift(map: &mut Map, key: &str, delta: f64) {
    if delta == 0.0 {
        return;
    }
    let Some(value) = map.remove(&kw(key)) else {
        return;
    };
    let next = match value {
        Value::Integer(number) => Value::Double(integer_to_f64(number) + delta),
        Value::Double(number) => Value::Double(number + delta),
        other => other,
    };
    map.insert(kw(key), next);
}

#[allow(clippy::cast_precision_loss)]
fn integer_to_f64(value: i64) -> f64 {
    value as f64
}

fn set_string(page: &mut Map, change: &Value, field: &str, key: &str) {
    if let Some(Value::Str(text)) = change.get_kw(field) {
        page.insert(kw(key), Value::str(text.clone()));
    }
}

fn set_string_or_remove(page: &mut Map, change: &Value, field: &str, key: &str) {
    match change.get_kw(field) {
        Some(Value::Str(text)) => {
            page.insert(kw(key), Value::str(text.clone()));
        }
        Some(Value::Nil) => {
            page.remove(&kw(key));
        }
        _ => {}
    }
}

/// `ctp/make-empty-page` root frame, including the default frame fill.
fn root_frame() -> Value {
    let point =
        |x: f64, y: f64| Value::map([(kw("x"), Value::Double(x)), (kw("y"), Value::Double(y))]);
    Value::map([
        (kw("id"), Value::Uuid(ROOT_ID)),
        (kw("type"), kw("frame")),
        (kw("name"), Value::str("Root Frame")),
        (kw("parent-id"), Value::Uuid(ROOT_ID)),
        (kw("frame-id"), Value::Uuid(ROOT_ID)),
        (kw("x"), Value::Double(0.0)),
        (kw("y"), Value::Double(0.0)),
        (kw("width"), Value::Double(0.01)),
        (kw("height"), Value::Double(0.01)),
        (kw("rotation"), Value::Double(0.0)),
        (
            kw("selrect"),
            Value::map([
                (kw("x"), Value::Double(0.0)),
                (kw("y"), Value::Double(0.0)),
                (kw("width"), Value::Double(0.01)),
                (kw("height"), Value::Double(0.01)),
            ]),
        ),
        (
            kw("points"),
            Value::Array(vec![
                point(0.0, 0.0),
                point(0.01, 0.0),
                point(0.01, 0.01),
                point(0.0, 0.01),
            ]),
        ),
        (kw("shapes"), Value::Array(Vec::new())),
        (
            kw("fills"),
            Value::Array(vec![Value::map([
                (kw("fill-color"), Value::str("#FFFFFF")),
                (kw("fill-opacity"), Value::Double(1.0)),
            ])]),
        ),
        (kw("strokes"), Value::Array(Vec::new())),
        (kw("r1"), Value::Double(0.0)),
        (kw("r2"), Value::Double(0.0)),
        (kw("r3"), Value::Double(0.0)),
        (kw("r4"), Value::Double(0.0)),
        (kw("hide-fill-on-export"), Value::Bool(false)),
    ])
}

fn page_id(change: &Value) -> Result<Uuid, Cause> {
    required_uuid(change, "page-id")
}

fn required<'a>(change: &'a Value, field: &str) -> Result<&'a Value, Cause> {
    change
        .get_kw(field)
        .ok_or_else(|| invalid_change(&format!("change without :{field}")))
}

/// A key that is present but `nil` reads as absent, the way Clojure's
/// `(if params ...)` does.
fn present<'a>(change: &'a Value, field: &str) -> Option<&'a Value> {
    change.get_kw(field).filter(|value| !value.is_nil())
}

fn required_uuid(change: &Value, field: &str) -> Result<Uuid, Cause> {
    required(change, field)?
        .as_uuid()
        .ok_or_else(|| invalid_change(&format!(":{field} must be a uuid")))
}

fn required_i64(change: &Value, field: &str) -> Result<i64, Cause> {
    required(change, field)?
        .as_i64()
        .ok_or_else(|| invalid_change(&format!(":{field} must be an integer")))
}

fn with_root(data: &mut Value, apply: &mut dyn FnMut(&mut Map)) {
    if let Value::Map(map) = data {
        apply(map);
    }
}

/// `(update data key assoc ...)`: creates an empty map when the key is
/// missing or nil.
fn with_root_map(data: &mut Value, key: &str, apply: impl FnOnce(&mut Map)) {
    let Value::Map(root) = data else {
        return;
    };
    let mut value = match root.remove(&kw(key)) {
        Some(Value::Map(map)) => Value::Map(map),
        Some(Value::Nil) | None => Value::Map(Map::new()),
        Some(other) => {
            root.insert(kw(key), other);
            return;
        }
    };
    if let Value::Map(map) = &mut value {
        apply(map);
    }
    root.insert(kw(key), value);
}

/// `d/update-when data key ...`: no-op when the key is missing.
fn with_existing_map(data: &mut Value, key: &str, apply: impl FnOnce(&mut Map)) {
    let Value::Map(root) = data else {
        return;
    };
    let Some(mut value) = root.remove(&kw(key)) else {
        return;
    };
    if let Value::Map(map) = &mut value {
        apply(map);
    }
    root.insert(kw(key), value);
}

/// `(update data key ...)` over the `:pages` sequence, keeping the container
/// variant (`~#list` vector or plain array) the file data arrived with.
fn with_root_sequence(data: &mut Value, key: &str, apply: impl FnOnce(&mut Vec<Value>)) {
    let Value::Map(root) = data else {
        return;
    };
    match root.remove(&kw(key)) {
        Some(Value::List(mut items)) => {
            apply(&mut items);
            root.insert(kw(key), Value::List(items));
        }
        Some(Value::Array(mut items)) => {
            apply(&mut items);
            root.insert(kw(key), Value::Array(items));
        }
        Some(Value::Nil) | None => {
            let mut items = Vec::new();
            apply(&mut items);
            root.insert(kw(key), Value::List(items));
        }
        Some(other) => {
            root.insert(kw(key), other);
        }
    }
}

fn with_page(data: &mut Value, id: Uuid, apply: impl FnOnce(&mut Map)) {
    with_existing_map(data, "pages-index", |pages| {
        let Some(mut page) = pages.remove(&Value::Uuid(id)) else {
            return;
        };
        if let Value::Map(page) = &mut page {
            apply(page);
        }
        pages.insert(Value::Uuid(id), page);
    });
}

/// Plugin data targets: a missing entry is a silent no-op, like
/// `d/update-in-when`.
fn with_entry(
    data: &mut Value,
    collection: &str,
    id: Option<Value>,
    apply: &mut dyn FnMut(&mut Map),
) -> Result<(), Cause> {
    let id = id
        .and_then(|value| value.as_uuid())
        .ok_or_else(|| invalid_change("set-plugin-data needs a uuid :object-id"))?;
    with_existing_map(data, collection, |entries| {
        let Some(mut entry) = entries.remove(&Value::Uuid(id)) else {
            return;
        };
        if let Value::Map(map) = &mut entry {
            apply(map);
        }
        entries.insert(Value::Uuid(id), entry);
    });
    Ok(())
}

/// Shape-level changes are added by the next milestone; the helper is shared
/// with `set-plugin-data :shape`.
fn with_shape(data: &mut Value, page: Uuid, shape: Uuid, apply: &mut dyn FnMut(&mut Map)) {
    with_page(data, page, |page| {
        let Some(Value::Map(mut objects)) = take(page, "objects") else {
            return;
        };
        let Some(mut object) = objects.remove(&Value::Uuid(shape)) else {
            page.insert(kw("objects"), Value::Map(objects));
            return;
        };
        if let Value::Map(object) = &mut object {
            apply(object);
        }
        objects.insert(Value::Uuid(shape), object);
        page.insert(kw("objects"), Value::Map(objects));
    });
}

fn take(data: &mut Map, key: &str) -> Option<Value> {
    data.remove(&kw(key))
}

fn kw(name: &str) -> Value {
    Value::kw(name.to_owned())
}

fn is_true(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Bool(true)))
}

/// `validate-shape`: the reference checks the final shape on the backend even
/// when the change schema was skipped.
fn ensure_valid_shape(shape: &Value, change: &Value) -> Result<(), Cause> {
    let errors = fileschema::validate_shape(shape);
    if errors.is_empty() {
        return Ok(());
    }
    let shape_id = shape.get_kw("id").and_then(Value::as_uuid);
    let hint = match shape_id {
        Some(id) => format!("invalid shape found '{id}'"),
        None => "invalid shape found".to_owned(),
    };
    let mut entries = vec![
        (kw("type"), kw("assertion")),
        (kw("code"), kw("data-validation")),
        (kw("hint"), Value::str(hint)),
    ];
    if let Some(page) = change.get_kw("page-id") {
        entries.push((kw("page-id"), page.clone()));
    }
    if let Some(id) = shape_id {
        entries.push((kw("shape-id"), Value::Uuid(id)));
    }
    let details: Vec<Value> = errors.into_iter().map(Value::str).collect();
    entries.push((kw("details"), Value::vector(details)));
    Err(Cause::error(Value::map(entries)))
}

fn invalid_change(hint: &str) -> Cause {
    Cause::error(Value::map([
        (kw("type"), kw("validation")),
        (kw("code"), kw("invalid-change")),
        (kw("hint"), Value::str(hint.to_owned())),
    ]))
}

fn conflict(hint: &str) -> Cause {
    Cause::error(Value::map([
        (kw("type"), kw("conflict")),
        (kw("hint"), Value::str(hint.to_owned())),
    ]))
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

trait IntoMap {
    fn into_map(self) -> Option<Map>;
}

impl IntoMap for Value {
    fn into_map(self) -> Option<Map> {
        match self {
            Value::Map(map) => Some(map),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: Uuid = Uuid::from_u128(0xf11e);
    const P1: Uuid = Uuid::from_u128(0x1111);
    const P2: Uuid = Uuid::from_u128(0x2222);
    const P3: Uuid = Uuid::from_u128(0x3333);
    const THREAD: Uuid = Uuid::from_u128(0x7777);
    const COLOR: Uuid = Uuid::from_u128(0xcccc);
    const TYPO: Uuid = Uuid::from_u128(0x7770);
    const RECT: Uuid = Uuid::from_u128(0xaaaa);
    const RECT2: Uuid = Uuid::from_u128(0xaaab);
    const OTHER: Uuid = Uuid::from_u128(0xaaae);
    const GROUP: Uuid = Uuid::from_u128(0xbbbb);
    const INNER: Uuid = Uuid::from_u128(0xbbbc);
    const OUTER: Uuid = Uuid::from_u128(0xbbbd);
    const MASKED: Uuid = Uuid::from_u128(0xbbbe);
    const BOOLG: Uuid = Uuid::from_u128(0xbbbf);
    const COMPONENT: Uuid = Uuid::from_u128(0xdddd);
    const AT: i64 = 1_700_000_000_000;

    fn base_data() -> Value {
        Value::map([
            (kw("id"), Value::Uuid(FILE)),
            (
                kw("pages"),
                Value::List(vec![Value::Uuid(P1), Value::Uuid(P2), Value::Uuid(P3)]),
            ),
            (
                kw("pages-index"),
                Value::map([
                    (Value::Uuid(P1), page(P1)),
                    (Value::Uuid(P2), page(P2)),
                    (Value::Uuid(P3), page(P3)),
                ]),
            ),
            (kw("colors"), Value::map([])),
            (kw("media"), Value::map([])),
            (kw("typographies"), Value::map([])),
            (kw("components"), Value::map([])),
        ])
    }

    fn page(id: Uuid) -> Value {
        Value::map([
            (kw("id"), Value::Uuid(id)),
            (kw("name"), Value::str("Page")),
            (
                kw("objects"),
                Value::map([(Value::Uuid(ROOT_ID), root_shape())]),
            ),
        ])
    }

    fn root_shape() -> Value {
        Value::map([
            (kw("id"), Value::Uuid(ROOT_ID)),
            (kw("type"), kw("frame")),
            (kw("parent-id"), Value::Uuid(ROOT_ID)),
            (kw("frame-id"), Value::Uuid(ROOT_ID)),
            (kw("shapes"), Value::List(Vec::new())),
        ])
    }

    fn objects(data: &Value, page: Uuid) -> Map {
        let page = page_map(data, page);
        let Some(Value::Map(objects)) = page.get_kw("objects") else {
            panic!("objects");
        };
        objects.clone()
    }

    fn shapes_of(objects: &Map, id: Uuid) -> Vec<Uuid> {
        let Some(shape) = objects.get(&Value::Uuid(id)) else {
            panic!("shape {id}");
        };
        shape
            .get_kw("shapes")
            .and_then(Value::items)
            .expect("shapes")
            .into_iter()
            .filter_map(Value::as_uuid)
            .collect()
    }

    fn page_map(data: &Value, id: Uuid) -> Map {
        let Value::Map(index) = data.get_kw("pages-index").expect("pages-index") else {
            panic!("pages-index is not a map");
        };
        let Value::Map(page) = index.get(&Value::Uuid(id)).expect("page") else {
            panic!("page is not a map");
        };
        page.clone()
    }

    fn pages(data: &Value) -> Vec<Uuid> {
        data.get_kw("pages")
            .and_then(Value::items)
            .expect("pages")
            .into_iter()
            .filter_map(Value::as_uuid)
            .collect()
    }

    fn apply(data: &mut Value, change: Value) {
        process_changes_at(data, std::slice::from_ref(&change), AT).expect("change applies");
    }

    fn set_root(data: &mut Value, key: &str, value: Value) {
        if let Value::Map(map) = data {
            map.insert(kw(key), value);
        }
    }

    #[test]
    fn add_page_builds_the_empty_page_and_appends_it() {
        let mut data = base_data();
        set_root(&mut data, "pages", Value::List(vec![Value::Uuid(P1)]));
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("add-page")),
                (kw("id"), Value::Uuid(P2)),
                (kw("name"), Value::str("Page 2")),
            ]),
        );
        assert_eq!(pages(&data), vec![P1, P2]);
        let page = page_map(&data, P2);
        assert_eq!(page.get_kw("name").and_then(Value::as_str), Some("Page 2"));
        let Some(Value::Map(objects)) = page.get_kw("objects") else {
            panic!("missing objects");
        };
        let Some(root) = objects.get(&Value::Uuid(ROOT_ID)) else {
            panic!("missing root frame");
        };
        assert_eq!(
            root.get_kw("name").and_then(Value::as_str),
            Some("Root Frame")
        );
        assert_eq!(
            root.get_kw("type").and_then(Value::as_keyword),
            Some("frame")
        );
    }

    #[test]
    fn add_page_page_form_honours_index_and_drops_it() {
        let mut data = base_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("add-page")),
                (
                    kw("page"),
                    Value::map([
                        (kw("id"), Value::Uuid(P2)),
                        (kw("name"), Value::str("Moved")),
                        (kw("index"), Value::Integer(1)),
                    ]),
                ),
            ]),
        );
        assert_eq!(pages(&data), vec![P1, P2, P3]);
        assert!(page_map(&data, P2).get_kw("index").is_none());
    }

    #[test]
    fn add_page_is_idempotent_and_rejects_both_forms() {
        let mut data = base_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("add-page")),
                (kw("id"), Value::Uuid(P2)),
                (kw("name"), Value::str("Page 2")),
            ]),
        );
        assert_eq!(pages(&data), vec![P1, P2, P3]);

        let mut again = base_data();
        let result = process_changes_at(
            &mut again,
            &[Value::map([
                (kw("type"), kw("add-page")),
                (kw("id"), Value::Uuid(P2)),
                (kw("name"), Value::str("Page 2")),
                (kw("page"), Value::map([(kw("id"), Value::Uuid(P2))])),
            ])],
            AT,
        );
        let cause = result.expect_err("both forms");
        let data = cause.data().expect("ex-data");
        assert_eq!(
            data.get_kw("type").and_then(Value::as_keyword),
            Some("conflict")
        );
    }

    #[test]
    fn mod_page_sets_and_clears_fields() {
        let mut data = base_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("mod-page")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("name"), Value::str("Renamed")),
                (kw("background"), Value::str("#111111")),
                (kw("pixel-grid-opacity"), Value::Double(0.25)),
            ]),
        );
        let page = page_map(&data, P1);
        assert_eq!(page.get_kw("name").and_then(Value::as_str), Some("Renamed"));
        assert_eq!(
            page.get_kw("background").and_then(Value::as_str),
            Some("#111111")
        );

        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("mod-page")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("background"), Value::Nil),
                (kw("pixel-grid-opacity"), Value::Nil),
            ]),
        );
        let page = page_map(&data, P1);
        assert!(page.get_kw("background").is_none());
        assert!(page.get_kw("pixel-grid-opacity").is_none());
        assert_eq!(page.get_kw("name").and_then(Value::as_str), Some("Renamed"));
    }

    #[test]
    fn del_page_drops_the_index_entry_and_mov_page_uses_the_reference_order() {
        let mut data = base_data();
        apply(
            &mut data,
            Value::map([(kw("type"), kw("del-page")), (kw("id"), Value::Uuid(P2))]),
        );
        assert_eq!(pages(&data), vec![P1, P3]);
        let Value::Map(index) = data.get_kw("pages-index").expect("pages-index") else {
            panic!("pages-index");
        };
        assert!(index.get(&Value::Uuid(P2)).is_none());

        // `d/insert-at-index` splits the original vector, so moving the first
        // page to index 2 lands after the middle one, not at the tail.
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("mov-page")),
                (kw("id"), Value::Uuid(P1)),
                (kw("index"), Value::Integer(2)),
            ]),
        );
        assert_eq!(pages(&data), vec![P3, P1]);
    }

    #[test]
    fn guides_flows_and_grids_set_and_remove_with_empty_cleanup() {
        let mut data = base_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("set-guide")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("id"), Value::Uuid(THREAD)),
                (kw("params"), Value::map([(kw("axis"), kw("x"))])),
            ]),
        );
        let page = page_map(&data, P1);
        let Some(Value::Map(guides)) = page.get_kw("guides") else {
            panic!("guides");
        };
        let Some(guide) = guides.get(&Value::Uuid(THREAD)) else {
            panic!("guide");
        };
        assert_eq!(guide.get_kw("id").and_then(Value::as_uuid), Some(THREAD));

        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("set-guide")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("id"), Value::Uuid(THREAD)),
                (kw("params"), Value::Nil),
            ]),
        );
        assert!(page_map(&data, P1).get_kw("guides").is_none());

        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("set-default-grid")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("grid-type"), kw("square")),
                (kw("params"), Value::map([(kw("size"), Value::Integer(8))])),
            ]),
        );
        assert!(page_map(&data, P1).get_kw("default-grids").is_some());
    }

    #[test]
    fn comment_thread_positions_set_and_remove() {
        let mut data = base_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("set-comment-thread-position")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("comment-thread-id"), Value::Uuid(THREAD)),
                (kw("frame-id"), Value::Uuid(P2)),
                (
                    kw("position"),
                    Value::map([(kw("x"), Value::Double(1.0)), (kw("y"), Value::Double(2.0))]),
                ),
            ]),
        );
        let page = page_map(&data, P1);
        let Some(Value::Map(positions)) = page.get_kw("comment-thread-positions") else {
            panic!("positions");
        };
        assert!(positions.get(&Value::Uuid(THREAD)).is_some());

        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("set-comment-thread-position")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("comment-thread-id"), Value::Uuid(THREAD)),
            ]),
        );
        assert!(page_map(&data, P1)
            .get_kw("comment-thread-positions")
            .is_none());
    }

    #[test]
    fn plugin_data_keeps_the_empty_namespace_like_the_reference() {
        let mut data = base_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("set-plugin-data")),
                (kw("object-type"), kw("file")),
                (kw("namespace"), Value::str("acme")),
                (kw("key"), Value::str("flag")),
                (kw("value"), Value::Bool(true)),
            ]),
        );
        assert!(data.get_kw("plugin-data").is_some());

        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("set-plugin-data")),
                (kw("object-type"), kw("file")),
                (kw("namespace"), Value::str("acme")),
                (kw("key"), Value::str("flag")),
                (kw("value"), Value::Nil),
            ]),
        );
        let Some(Value::Map(plugin)) = data.get_kw("plugin-data") else {
            panic!("plugin-data");
        };
        let Some(Value::Map(entries)) = plugin.get(&Value::str("acme")) else {
            panic!("namespace");
        };
        assert!(entries.is_empty());
    }

    #[test]
    fn plugin_data_on_a_missing_target_is_a_no_op() {
        let mut data = base_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("set-plugin-data")),
                (kw("object-type"), kw("color")),
                (kw("object-id"), Value::Uuid(COLOR)),
                (kw("namespace"), Value::str("acme")),
                (kw("key"), Value::str("flag")),
                (kw("value"), Value::Bool(true)),
            ]),
        );
        assert!(data
            .get_kw("colors")
            .and_then(Value::as_map)
            .is_some_and(Map::is_empty));
    }

    #[test]
    fn colors_stamp_modified_at_and_mod_replaces_the_entry() {
        let mut data = base_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("add-color")),
                (
                    kw("color"),
                    Value::map([
                        (kw("id"), Value::Uuid(COLOR)),
                        (kw("name"), Value::str("Brand")),
                        (kw("color"), Value::str("#ff0000")),
                    ]),
                ),
            ]),
        );
        let color = color_entry(&data);
        assert_eq!(color.get_kw("modified-at"), Some(&Value::Instant(AT)));

        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("mod-color")),
                (
                    kw("color"),
                    Value::map([
                        (kw("id"), Value::Uuid(COLOR)),
                        (kw("color"), Value::str("#00ff00")),
                    ]),
                ),
            ]),
        );
        let color = color_entry(&data);
        assert!(color.get_kw("name").is_none());
        assert_eq!(
            color.get_kw("color").and_then(Value::as_str),
            Some("#00ff00")
        );

        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("del-color")),
                (kw("id"), Value::Uuid(COLOR)),
            ]),
        );
        assert!(data
            .get_kw("colors")
            .and_then(Value::as_map)
            .is_some_and(Map::is_empty));
    }

    fn color_entry(data: &Value) -> Map {
        let Some(Value::Map(colors)) = data.get_kw("colors") else {
            panic!("colors");
        };
        let Some(Value::Map(color)) = colors.get(&Value::Uuid(COLOR)) else {
            panic!("color");
        };
        color.clone()
    }

    #[test]
    fn media_mod_merges_and_del_removes() {
        let mut data = base_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("add-media")),
                (
                    kw("object"),
                    Value::map([
                        (kw("id"), Value::Uuid(COLOR)),
                        (kw("name"), Value::str("photo")),
                        (kw("width"), Value::Integer(10)),
                    ]),
                ),
            ]),
        );
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("mod-media")),
                (
                    kw("object"),
                    Value::map([
                        (kw("id"), Value::Uuid(COLOR)),
                        (kw("width"), Value::Integer(20)),
                    ]),
                ),
            ]),
        );
        let Some(Value::Map(media)) = data.get_kw("media") else {
            panic!("media");
        };
        let Some(Value::Map(entry)) = media.get(&Value::Uuid(COLOR)) else {
            panic!("media entry");
        };
        assert_eq!(entry.get_kw("name").and_then(Value::as_str), Some("photo"));
        assert_eq!(entry.get_kw("width").and_then(Value::as_i64), Some(20));

        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("del-media")),
                (kw("id"), Value::Uuid(COLOR)),
            ]),
        );
        assert!(data
            .get_kw("media")
            .and_then(Value::as_map)
            .is_some_and(Map::is_empty));
    }

    #[test]
    fn typography_mod_merges_and_stamps_modified_at() {
        let mut data = base_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("add-typography")),
                (
                    kw("typography"),
                    Value::map([
                        (kw("id"), Value::Uuid(TYPO)),
                        (kw("name"), Value::str("Body")),
                        (kw("font-size"), Value::str("14")),
                    ]),
                ),
            ]),
        );
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("mod-typography")),
                (
                    kw("typography"),
                    Value::map([
                        (kw("id"), Value::Uuid(TYPO)),
                        (kw("font-size"), Value::str("16")),
                    ]),
                ),
            ]),
        );
        let Some(Value::Map(typographies)) = data.get_kw("typographies") else {
            panic!("typographies");
        };
        let Some(Value::Map(entry)) = typographies.get(&Value::Uuid(TYPO)) else {
            panic!("typography");
        };
        assert_eq!(entry.get_kw("name").and_then(Value::as_str), Some("Body"));
        assert_eq!(
            entry.get_kw("font-size").and_then(Value::as_str),
            Some("16")
        );
        assert_eq!(entry.get_kw("modified-at"), Some(&Value::Instant(AT)));
    }

    #[test]
    fn unknown_change_types_are_rejected() {
        let mut data = base_data();
        let result = process_changes_at(
            &mut data,
            &[Value::map([(kw("type"), kw("mov-objects"))])],
            AT,
        );
        let cause = result.expect_err("unknown change");
        let data = cause.data().expect("ex-data");
        assert_eq!(
            data.get_kw("code").and_then(Value::as_keyword),
            Some("invalid-change")
        );
    }

    #[test]
    fn validate_change_accepts_the_page_level_schemas() {
        let changes = [
            Value::map([
                (kw("type"), kw("set-guide")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("id"), Value::Uuid(THREAD)),
                (
                    kw("params"),
                    Value::map([
                        (kw("id"), Value::Uuid(THREAD)),
                        (kw("axis"), kw("x")),
                        (kw("position"), Value::Double(12.5)),
                        (kw("frame-id"), Value::Nil),
                        (kw("color"), Value::str("#abc")),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("set-guide")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("id"), Value::Uuid(THREAD)),
                (kw("params"), Value::Nil),
            ]),
            Value::map([
                (kw("type"), kw("set-flow")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("id"), Value::Uuid(THREAD)),
                (
                    kw("params"),
                    Value::map([
                        (kw("id"), Value::Uuid(THREAD)),
                        (kw("name"), Value::str("Flow")),
                        (kw("starting-frame"), Value::Uuid(RECT)),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("set-default-grid")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("grid-type"), kw("square")),
                (
                    kw("params"),
                    Value::map([
                        (kw("size"), Value::Nil),
                        (
                            kw("color"),
                            Value::map([
                                (kw("color"), Value::str("#ffffff")),
                                (kw("opacity"), Value::Double(0.4)),
                            ]),
                        ),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("set-default-grid")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("grid-type"), kw("column")),
                (
                    kw("params"),
                    Value::map([
                        (kw("type"), kw("stretch")),
                        (kw("size"), Value::Integer(12)),
                        (kw("margin"), Value::Integer(0)),
                        (kw("item-length"), Value::Nil),
                        (kw("gutter"), Value::Integer(8)),
                        (
                            kw("color"),
                            Value::map([
                                (kw("color"), Value::str("#123456")),
                                (kw("opacity"), Value::Double(0.1)),
                            ]),
                        ),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("set-plugin-data")),
                (kw("object-type"), kw("file")),
                (kw("namespace"), kw("acme")),
                (kw("key"), Value::str("flag")),
                (kw("value"), Value::Nil),
            ]),
            Value::map([
                (kw("type"), kw("set-plugin-data")),
                (kw("object-type"), kw("shape")),
                (kw("object-id"), Value::Uuid(RECT)),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("namespace"), kw("acme")),
                (kw("key"), Value::str("flag")),
                (kw("value"), Value::str("on")),
            ]),
        ];

        for change in changes {
            assert_eq!(validate_change(&change), Vec::<String>::new(), "{change:?}");
        }
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one table of malformed change cases")]
    fn validate_change_reports_malformed_page_level_shapes() {
        let cases = [
            (Value::str("not a change"), "change is not a map"),
            (
                Value::map([(kw("type"), Value::str("set-guide"))]),
                "change has no keyword :type",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-guide")),
                    (kw("id"), Value::Uuid(THREAD)),
                    (kw("params"), Value::Nil),
                ]),
                "set-guide has no :page-id",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-guide")),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("id"), Value::Uuid(THREAD)),
                    (
                        kw("params"),
                        Value::map([(kw("axis"), kw("x")), (kw("position"), Value::Integer(10))]),
                    ),
                ]),
                "set-guide :params has no :id",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-guide")),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("id"), Value::Uuid(THREAD)),
                    (
                        kw("params"),
                        Value::map([
                            (kw("id"), Value::Uuid(THREAD)),
                            (kw("axis"), kw("z")),
                            (kw("position"), Value::Integer(10)),
                        ]),
                    ),
                ]),
                "set-guide :params :axis is not an allowed value",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-guide")),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("id"), Value::Uuid(THREAD)),
                    (
                        kw("params"),
                        Value::map([
                            (kw("id"), Value::Uuid(THREAD)),
                            (kw("axis"), kw("y")),
                            (kw("position"), Value::str("10")),
                            (kw("color"), Value::str("red")),
                        ]),
                    ),
                ]),
                "set-guide :params :position is not a safe number",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-flow")),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("id"), Value::Uuid(THREAD)),
                    (
                        kw("params"),
                        Value::map([
                            (kw("id"), Value::Uuid(THREAD)),
                            (kw("name"), Value::str("Flow")),
                        ]),
                    ),
                ]),
                "set-flow :params has no :starting-frame",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-default-grid")),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("grid-type"), kw("spiral")),
                    (kw("params"), Value::Nil),
                ]),
                "set-default-grid :grid-type is not known",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-default-grid")),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("grid-type"), kw("square")),
                    (kw("params"), Value::map([(kw("size"), Value::Integer(8))])),
                ]),
                "set-default-grid :params has no :color",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-default-grid")),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("grid-type"), kw("square")),
                    (
                        kw("params"),
                        Value::map([
                            (kw("size"), Value::Double(0.001)),
                            (
                                kw("color"),
                                Value::map([
                                    (kw("color"), Value::str("#fff")),
                                    (kw("opacity"), Value::Integer(1)),
                                ]),
                            ),
                        ]),
                    ),
                ]),
                "set-default-grid :params :size is below 0.01",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-default-grid")),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("grid-type"), kw("column")),
                    (
                        kw("params"),
                        Value::map([
                            (kw("type"), kw("diagonal")),
                            (kw("size"), Value::Double(0.5)),
                            (
                                kw("color"),
                                Value::map([
                                    (kw("color"), Value::str("#fff")),
                                    (kw("opacity"), Value::Integer(1)),
                                ]),
                            ),
                        ]),
                    ),
                ]),
                "set-default-grid :params :size is below 1",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-plugin-data")),
                    (kw("object-type"), kw("file")),
                    (kw("namespace"), kw("acme")),
                    (kw("key"), Value::str("flag")),
                    (kw("value"), Value::Bool(true)),
                ]),
                "set-plugin-data :value is not a string or nil",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-plugin-data")),
                    (kw("object-type"), kw("shape")),
                    (kw("object-id"), Value::Uuid(RECT)),
                    (kw("namespace"), kw("acme")),
                    (kw("key"), Value::str("flag")),
                    (kw("value"), Value::Nil),
                ]),
                "set-plugin-data :shape requires a uuid :page-id",
            ),
        ];

        for (change, expected) in cases {
            let errors = validate_change(&change);
            assert!(
                errors.iter().any(|error| error.contains(expected)),
                "expected {expected:?} in {errors:?}"
            );
        }
    }

    #[test]
    fn validate_change_accepts_comment_and_page_change_schemas() {
        let changes = [
            Value::map([
                (kw("type"), kw("set-comment-thread-position")),
                (kw("comment-thread-id"), Value::Uuid(THREAD)),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("frame-id"), Value::Uuid(RECT)),
                (
                    kw("position"),
                    Value::map([
                        (kw("x"), Value::Double(10.0)),
                        (kw("y"), Value::Integer(20)),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("set-comment-thread-position")),
                (kw("comment-thread-id"), Value::Uuid(THREAD)),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("frame-id"), Value::Nil),
                (kw("position"), Value::Nil),
            ]),
            Value::map([
                (kw("type"), kw("add-page")),
                (kw("id"), Value::Uuid(P2)),
                (kw("name"), Value::str("Page 2")),
            ]),
            Value::map([
                (kw("type"), kw("add-page")),
                (
                    kw("page"),
                    Value::map([
                        (kw("id"), Value::Uuid(P2)),
                        (kw("name"), Value::str("Page 2")),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("mod-page")),
                (kw("id"), Value::Uuid(P1)),
                (kw("name"), Value::str("Renamed")),
                (kw("background"), Value::str("#abc")),
                (kw("background-token"), Value::str("color.bg")),
                (kw("pixel-grid-color"), Value::str("#123456")),
                (kw("pixel-grid-opacity"), Value::Double(0.5)),
            ]),
            Value::map([
                (kw("type"), kw("mod-page")),
                (kw("id"), Value::Uuid(P1)),
                (kw("background"), Value::Nil),
                (kw("background-token"), Value::Nil),
                (kw("pixel-grid-color"), Value::Nil),
                (kw("pixel-grid-opacity"), Value::Nil),
            ]),
            Value::map([(kw("type"), kw("del-page")), (kw("id"), Value::Uuid(P2))]),
            Value::map([
                (kw("type"), kw("mov-page")),
                (kw("id"), Value::Uuid(P1)),
                (kw("index"), Value::Integer(0)),
            ]),
        ];

        for change in changes {
            assert_eq!(validate_change(&change), Vec::<String>::new(), "{change:?}");
        }
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one table of malformed change cases")]
    fn validate_change_reports_malformed_comment_and_page_shapes() {
        let cases = [
            (
                Value::map([
                    (kw("type"), kw("set-comment-thread-position")),
                    (kw("comment-thread-id"), Value::Uuid(THREAD)),
                    (kw("frame-id"), Value::Nil),
                    (kw("position"), Value::Nil),
                ]),
                "set-comment-thread-position has no :page-id",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-comment-thread-position")),
                    (kw("comment-thread-id"), Value::Uuid(THREAD)),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("position"), Value::Nil),
                ]),
                "set-comment-thread-position has no :frame-id",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-comment-thread-position")),
                    (kw("comment-thread-id"), Value::Uuid(THREAD)),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("frame-id"), Value::str("frame")),
                    (kw("position"), Value::Nil),
                ]),
                "set-comment-thread-position :frame-id is not a uuid or nil",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-comment-thread-position")),
                    (kw("comment-thread-id"), Value::Uuid(THREAD)),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("frame-id"), Value::Nil),
                ]),
                "set-comment-thread-position has no :position",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-comment-thread-position")),
                    (kw("comment-thread-id"), Value::Uuid(THREAD)),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("frame-id"), Value::Uuid(RECT)),
                    (kw("position"), Value::str("10,20")),
                ]),
                "set-comment-thread-position :position is not a map",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-comment-thread-position")),
                    (kw("comment-thread-id"), Value::Uuid(THREAD)),
                    (kw("page-id"), Value::Uuid(P1)),
                    (kw("frame-id"), Value::Uuid(RECT)),
                    (
                        kw("position"),
                        Value::map([(kw("x"), Value::str("10")), (kw("y"), Value::Integer(20))]),
                    ),
                ]),
                "set-comment-thread-position :position :x is not a safe number",
            ),
            (
                Value::map([(kw("type"), kw("add-page")), (kw("id"), Value::str("page"))]),
                "add-page :id is not a uuid",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-page")),
                    (kw("name"), Value::Integer(2)),
                ]),
                "add-page :name is not a string",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-page")),
                    (kw("name"), Value::str("Renamed")),
                ]),
                "mod-page has no :id",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-page")),
                    (kw("id"), Value::Uuid(P1)),
                    (kw("name"), Value::Nil),
                ]),
                "mod-page :name is not a string",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-page")),
                    (kw("id"), Value::Uuid(P1)),
                    (kw("background"), Value::str("white")),
                ]),
                "mod-page :background is not a hex color or nil",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-page")),
                    (kw("id"), Value::Uuid(P1)),
                    (kw("background-token"), Value::str("bad name")),
                ]),
                "mod-page :background-token is not a token name",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-page")),
                    (kw("id"), Value::Uuid(P1)),
                    (kw("pixel-grid-opacity"), Value::str("half")),
                ]),
                "mod-page :pixel-grid-opacity is not a safe number or nil",
            ),
            (
                Value::map([(kw("type"), kw("del-page"))]),
                "del-page has no :id",
            ),
            (
                Value::map([
                    (kw("type"), kw("mov-page")),
                    (kw("id"), Value::Uuid(P1)),
                    (kw("index"), Value::Double(1.5)),
                ]),
                "mov-page :index is not an integer",
            ),
        ];

        for (change, expected) in cases {
            let errors = validate_change(&change);
            assert!(
                errors.iter().any(|error| error.contains(expected)),
                "expected {expected:?} in {errors:?}"
            );
        }
    }

    #[test]
    fn validate_change_accepts_the_object_change_schemas() {
        let changes = [
            Value::map([
                (kw("type"), kw("add-obj")),
                (kw("id"), Value::Uuid(RECT)),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("frame-id"), Value::Uuid(ROOT_ID)),
                (kw("parent-id"), Value::Nil),
                (kw("index"), Value::Integer(0)),
                (kw("ignore-touched"), Value::Bool(true)),
                (kw("obj"), rect(RECT)),
            ]),
            Value::map([
                (kw("type"), kw("add-obj")),
                (kw("id"), Value::Uuid(RECT)),
                (kw("component-id"), Value::Uuid(COMPONENT)),
                (kw("frame-id"), Value::Uuid(ROOT_ID)),
                (kw("obj"), rect(RECT)),
            ]),
            Value::map([
                (kw("type"), kw("mod-obj")),
                (kw("id"), Value::Uuid(RECT)),
                (kw("page-id"), Value::Uuid(P1)),
                (
                    kw("operations"),
                    Value::Array(vec![
                        Value::map([
                            (kw("type"), kw("assign")),
                            (
                                kw("value"),
                                Value::map([(kw("name"), Value::str("Renamed"))]),
                            ),
                            (kw("ignore-touched"), Value::Bool(false)),
                        ]),
                        Value::map([
                            (kw("type"), kw("set")),
                            (kw("attr"), kw("hidden")),
                            (kw("val"), Value::Bool(true)),
                        ]),
                        Value::map([
                            (kw("type"), kw("set-touched")),
                            (
                                kw("touched"),
                                Value::Set(transit::Set::from_iter([kw("geometry-group")])),
                            ),
                        ]),
                        Value::map([
                            (kw("type"), kw("set-remote-synced")),
                            (kw("remote-synced"), Value::Nil),
                        ]),
                    ]),
                ),
            ]),
            Value::map([(kw("type"), kw("del-obj")), (kw("id"), Value::Uuid(RECT))]),
            Value::map([
                (kw("type"), kw("mov-objects")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("parent-id"), Value::Uuid(ROOT_ID)),
                (kw("shapes"), Value::Array(vec![Value::Uuid(RECT)])),
                (kw("index"), Value::Nil),
                (kw("after-shape"), Value::Uuid(RECT2)),
                (kw("allow-altering-copies"), Value::Bool(false)),
            ]),
            Value::map([
                (kw("type"), kw("reorder-children")),
                (kw("component-id"), Value::Uuid(COMPONENT)),
                (kw("parent-id"), Value::Uuid(ROOT_ID)),
                (
                    kw("shapes"),
                    Value::Array(vec![Value::Uuid(RECT), Value::Uuid(RECT2)]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("reg-objects")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("shapes"), Value::Array(vec![Value::Uuid(RECT)])),
            ]),
            Value::map([
                (kw("type"), kw("fix-obj")),
                (kw("id"), Value::Uuid(RECT)),
                (kw("fix"), kw("children")),
            ]),
        ];

        for change in changes {
            assert_eq!(validate_change(&change), Vec::<String>::new(), "{change:?}");
        }
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one table of malformed change cases")]
    fn validate_change_reports_malformed_object_shapes() {
        let cases = [
            (
                Value::map([
                    (kw("type"), kw("add-obj")),
                    (kw("frame-id"), Value::Uuid(ROOT_ID)),
                    (kw("obj"), rect(RECT)),
                ]),
                "add-obj has no :id",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (kw("obj"), rect(RECT)),
                ]),
                "add-obj has no :frame-id",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (kw("frame-id"), Value::Uuid(ROOT_ID)),
                    (kw("obj"), Value::str("not a shape")),
                ]),
                "add-obj :obj is not a map",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (kw("frame-id"), Value::Uuid(ROOT_ID)),
                    (
                        kw("obj"),
                        Value::map([
                            (kw("id"), Value::Uuid(RECT)),
                            (kw("name"), Value::str("Rect")),
                        ]),
                    ),
                ]),
                "has no :type",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (kw("frame-id"), Value::Uuid(ROOT_ID)),
                    (
                        kw("obj"),
                        Value::map([
                            (kw("id"), Value::Uuid(RECT)),
                            (kw("type"), kw("rect")),
                            (kw("name"), Value::Integer(1)),
                        ]),
                    ),
                ]),
                ":name is not a string",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (kw("frame-id"), Value::Uuid(ROOT_ID)),
                    (
                        kw("obj"),
                        Value::map([
                            (kw("id"), Value::Uuid(RECT)),
                            (kw("type"), kw("rect")),
                            (kw("name"), Value::str("Rect")),
                            (kw("x"), Value::Double(0.0)),
                            (kw("y"), Value::Double(0.0)),
                            (kw("width"), Value::Double(10.0)),
                            (kw("height"), Value::Double(10.0)),
                        ]),
                    ),
                ]),
                "has no :selrect",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (kw("frame-id"), Value::Uuid(ROOT_ID)),
                    (kw("index"), Value::Double(1.5)),
                    (kw("obj"), rect(RECT)),
                ]),
                "add-obj :index is not an integer or nil",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (kw("frame-id"), Value::Uuid(ROOT_ID)),
                    (
                        kw("obj"),
                        Value::map([
                            (kw("id"), Value::Uuid(RECT)),
                            (kw("type"), kw("rect")),
                            (kw("name"), Value::str("Rect")),
                            (kw("width"), Value::str("wide")),
                        ]),
                    ),
                ]),
                ":width is not a safe number",
            ),
            (
                Value::map([(kw("type"), kw("mod-obj")), (kw("id"), Value::Uuid(RECT))]),
                "mod-obj has no :operations",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (kw("operations"), Value::str("nope")),
                ]),
                "mod-obj :operations is not a vector",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (
                        kw("operations"),
                        Value::Array(vec![Value::map([
                            (kw("type"), kw("set")),
                            (kw("val"), Value::Bool(true)),
                        ])]),
                    ),
                ]),
                ":operations[0] has no :attr",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (
                        kw("operations"),
                        Value::Array(vec![Value::map([
                            (kw("type"), kw("assign")),
                            (kw("value"), Value::str("nope")),
                        ])]),
                    ),
                ]),
                ":operations[0] :value is not a map",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (
                        kw("operations"),
                        Value::Array(vec![Value::map([
                            (kw("type"), kw("assign")),
                            (
                                kw("value"),
                                Value::map([(Value::str("name"), Value::str("Renamed"))]),
                            ),
                        ])]),
                    ),
                ]),
                ":operations[0] :value has a non-keyword key",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (
                        kw("operations"),
                        Value::Array(vec![Value::map([
                            (kw("type"), kw("set-touched")),
                            (kw("touched"), Value::Array(vec![Value::str("no")])),
                        ])]),
                    ),
                ]),
                ":operations[0] :touched is not a set of keywords or nil",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (
                        kw("operations"),
                        Value::Array(vec![Value::map([
                            (kw("type"), kw("set-touched")),
                            (kw("touched"), Value::vector([kw("geometry")])),
                        ])]),
                    ),
                ]),
                ":operations[0] :touched is not a set of keywords or nil",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (
                        kw("operations"),
                        Value::Array(vec![Value::map([
                            (kw("type"), kw("set-touched")),
                            (
                                kw("touched"),
                                Value::Set(transit::Set::from_iter([Value::str("no")])),
                            ),
                        ])]),
                    ),
                ]),
                ":operations[0] :touched holds a non-keyword",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (
                        kw("operations"),
                        Value::Array(vec![Value::map([(kw("type"), kw("explode"))])]),
                    ),
                ]),
                ":operations[0] has unknown :type",
            ),
            (
                Value::map([(kw("type"), kw("del-obj"))]),
                "del-obj has no :id",
            ),
            (
                Value::map([
                    (kw("type"), kw("mov-objects")),
                    (kw("shapes"), Value::Array(vec![Value::Uuid(RECT)])),
                ]),
                "mov-objects has no :parent-id",
            ),
            (
                Value::map([
                    (kw("type"), kw("mov-objects")),
                    (kw("parent-id"), Value::Uuid(ROOT_ID)),
                    (kw("shapes"), Value::Array(vec![Value::str("nope")])),
                ]),
                "mov-objects :shapes holds a non-uuid",
            ),
            (
                Value::map([
                    (kw("type"), kw("reorder-children")),
                    (kw("parent-id"), Value::Uuid(ROOT_ID)),
                ]),
                "reorder-children has no :shapes",
            ),
            (
                Value::map([
                    (kw("type"), kw("reg-objects")),
                    (kw("shapes"), Value::str("nope")),
                ]),
                "reg-objects :shapes is not a vector of uuids",
            ),
            (
                Value::map([
                    (kw("type"), kw("fix-obj")),
                    (kw("id"), Value::Uuid(RECT)),
                    (kw("fix"), Value::str("children")),
                ]),
                "fix-obj :fix is not a keyword",
            ),
        ];

        for (change, expected) in cases {
            let errors = validate_change(&change);
            assert!(
                errors.iter().any(|error| error.contains(expected)),
                "expected {expected:?} in {errors:?}"
            );
        }
    }

    #[test]
    fn validate_change_accepts_the_color_and_media_change_schemas() {
        let gradient = Value::map([
            (kw("type"), kw("linear")),
            (kw("start-x"), Value::Integer(0)),
            (kw("start-y"), Value::Integer(0)),
            (kw("end-x"), Value::Integer(10)),
            (kw("end-y"), Value::Integer(10)),
            (kw("width"), Value::Integer(1)),
            (
                kw("stops"),
                Value::Array(vec![Value::map([
                    (kw("color"), Value::str("#fff")),
                    (kw("offset"), Value::Double(0.0)),
                ])]),
            ),
        ]);
        let image = Value::map([
            (kw("width"), Value::Integer(16)),
            (kw("height"), Value::Integer(16)),
            (kw("mtype"), Value::str("image/png")),
            (kw("id"), Value::Uuid(OTHER)),
            (kw("transform"), Value::map([(kw("x"), Value::Integer(0))])),
        ]);
        let changes = [
            Value::map([
                (kw("type"), kw("add-color")),
                (
                    kw("color"),
                    Value::map([
                        (kw("id"), Value::Uuid(COLOR)),
                        (kw("name"), Value::str("Primary")),
                        (kw("color"), Value::str("#3366ff")),
                        (kw("opacity"), Value::Double(0.5)),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("mod-color")),
                (
                    kw("color"),
                    Value::map([
                        (kw("id"), Value::Uuid(COLOR)),
                        (kw("name"), Value::str("Fade")),
                        (kw("gradient"), gradient),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("add-color")),
                (
                    kw("color"),
                    Value::map([
                        (kw("id"), Value::Uuid(COLOR)),
                        (kw("name"), Value::str("Photo")),
                        (kw("image"), image),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("del-color")),
                (kw("id"), Value::Uuid(COLOR)),
            ]),
            Value::map([
                (kw("type"), kw("add-media")),
                (
                    kw("object"),
                    Value::map([
                        (kw("id"), Value::Uuid(OTHER)),
                        (kw("name"), Value::str("pic.png")),
                        (kw("width"), Value::Integer(100)),
                        (kw("height"), Value::Integer(50)),
                        (kw("mtype"), Value::str("image/png")),
                        (kw("media-id"), Value::Uuid(OTHER)),
                        (kw("file-id"), Value::Uuid(FILE)),
                        (kw("created-at"), Value::Instant(0)),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("mod-media")),
                (
                    kw("object"),
                    Value::map([
                        (kw("id"), Value::Uuid(OTHER)),
                        (kw("name"), Value::str("pic.png")),
                        (kw("width"), Value::Integer(100)),
                        (kw("height"), Value::Integer(50)),
                        (kw("mtype"), Value::str("image/png")),
                        (kw("media-id"), Value::Uuid(OTHER)),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("del-media")),
                (kw("id"), Value::Uuid(OTHER)),
            ]),
        ];

        for change in changes {
            assert_eq!(validate_change(&change), Vec::<String>::new(), "{change:?}");
        }
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one table of malformed change cases")]
    fn validate_change_reports_malformed_color_and_media_shapes() {
        let cases = [
            (
                Value::map([(kw("type"), kw("add-color"))]),
                "add-color has no :color",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (kw("color"), Value::str("nope")),
                ]),
                "add-color :color is not a map",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("name"), Value::str("Primary")),
                            (kw("color"), Value::str("#3366ff")),
                        ]),
                    ),
                ]),
                "add-color :color has no :id",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("   ")),
                            (kw("color"), Value::str("#3366ff")),
                        ]),
                    ),
                ]),
                "mod-color :color :name is not a non-empty string",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("Primary")),
                            (kw("color"), Value::str("#3366ff")),
                            (kw("opacity"), Value::Double(1.5)),
                        ]),
                    ),
                ]),
                "add-color :color :opacity is not between 0 and 1",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("Primary")),
                            (kw("color"), Value::str("#3366ff")),
                            (kw("gradient"), Value::map([])),
                        ]),
                    ),
                ]),
                "add-color :color needs exactly one of :color, :gradient or :image",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("Primary")),
                            (kw("color"), Value::str("#zzzzzz")),
                        ]),
                    ),
                ]),
                "add-color :color has a non-hex :color",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("Fade")),
                            (
                                kw("gradient"),
                                Value::map([
                                    (kw("type"), kw("diagonal")),
                                    (kw("start-x"), Value::Integer(0)),
                                    (kw("start-y"), Value::Integer(0)),
                                    (kw("end-x"), Value::Integer(1)),
                                    (kw("end-y"), Value::Integer(1)),
                                    (kw("width"), Value::Integer(1)),
                                    (
                                        kw("stops"),
                                        Value::Array(vec![Value::map([
                                            (kw("color"), Value::str("#fff")),
                                            (kw("offset"), Value::Double(0.0)),
                                        ])]),
                                    ),
                                ]),
                            ),
                        ]),
                    ),
                ]),
                "add-color :color :gradient :type is not an allowed value",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("Fade")),
                            (
                                kw("gradient"),
                                Value::map([
                                    (kw("type"), kw("linear")),
                                    (kw("start-x"), Value::Integer(0)),
                                    (kw("start-y"), Value::Integer(0)),
                                    (kw("end-x"), Value::Integer(1)),
                                    (kw("end-y"), Value::Integer(1)),
                                    (kw("width"), Value::Integer(1)),
                                    (kw("stops"), Value::Array(vec![])),
                                ]),
                            ),
                        ]),
                    ),
                ]),
                "add-color :color :gradient :stops is empty",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("Fade")),
                            (
                                kw("gradient"),
                                Value::map([
                                    (kw("type"), kw("linear")),
                                    (kw("start-x"), Value::Integer(0)),
                                    (kw("start-y"), Value::Integer(0)),
                                    (kw("end-x"), Value::Integer(1)),
                                    (kw("end-y"), Value::Integer(1)),
                                    (kw("width"), Value::Integer(1)),
                                    (
                                        kw("stops"),
                                        Value::Array(vec![Value::map([(
                                            kw("offset"),
                                            Value::Double(0.0),
                                        )])]),
                                    ),
                                ]),
                            ),
                        ]),
                    ),
                ]),
                ":stops[0] has no :color",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("Fade")),
                            (
                                kw("gradient"),
                                Value::map([
                                    (kw("type"), kw("linear")),
                                    (kw("start-x"), Value::Integer(0)),
                                    (kw("start-y"), Value::Integer(0)),
                                    (kw("end-x"), Value::Integer(1)),
                                    (kw("end-y"), Value::Integer(1)),
                                    (kw("width"), Value::Integer(1)),
                                    (
                                        kw("stops"),
                                        Value::Array(vec![Value::map([
                                            (kw("color"), Value::str("#fff")),
                                            (kw("offset"), Value::Double(2.0)),
                                        ])]),
                                    ),
                                ]),
                            ),
                        ]),
                    ),
                ]),
                ":stops[0] :offset is not between 0 and 1",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("Photo")),
                            (
                                kw("image"),
                                Value::map([
                                    (kw("width"), Value::Integer(-1)),
                                    (kw("height"), Value::Integer(16)),
                                    (kw("mtype"), Value::str("image/png")),
                                    (kw("id"), Value::Uuid(OTHER)),
                                ]),
                            ),
                        ]),
                    ),
                ]),
                "add-color :color :image :width is not a non-negative integer",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("Photo")),
                            (
                                kw("image"),
                                Value::map([
                                    (kw("width"), Value::Integer(16)),
                                    (kw("height"), Value::Integer(16)),
                                    (kw("id"), Value::Uuid(OTHER)),
                                ]),
                            ),
                        ]),
                    ),
                ]),
                "add-color :color :image has no :mtype",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("Primary")),
                            (kw("color"), Value::str("#3366ff")),
                            (kw("extra"), Value::Bool(true)),
                        ]),
                    ),
                ]),
                "add-color :color has unknown key :extra",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("Fade")),
                            (
                                kw("gradient"),
                                Value::map([
                                    (kw("type"), kw("linear")),
                                    (kw("start-x"), Value::Integer(0)),
                                    (kw("start-y"), Value::Integer(0)),
                                    (kw("end-x"), Value::Integer(1)),
                                    (kw("end-y"), Value::Integer(1)),
                                    (kw("width"), Value::Integer(1)),
                                    (kw("bogus"), Value::Integer(1)),
                                    (
                                        kw("stops"),
                                        Value::Array(vec![Value::map([
                                            (kw("color"), Value::str("#fff")),
                                            (kw("offset"), Value::Double(0.0)),
                                        ])]),
                                    ),
                                ]),
                            ),
                        ]),
                    ),
                ]),
                "add-color :color :gradient has unknown key :bogus",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-color")),
                    (
                        kw("color"),
                        Value::map([
                            (kw("id"), Value::Uuid(COLOR)),
                            (kw("name"), Value::str("Photo")),
                            (
                                kw("image"),
                                Value::map([
                                    (kw("width"), Value::Integer(16)),
                                    (kw("height"), Value::Integer(16)),
                                    (kw("mtype"), Value::str("image/png")),
                                    (kw("id"), Value::Uuid(OTHER)),
                                    (
                                        kw("transform"),
                                        Value::map([
                                            (kw("x"), Value::Integer(0)),
                                            (kw("bogus"), Value::Integer(1)),
                                        ]),
                                    ),
                                ]),
                            ),
                        ]),
                    ),
                ]),
                "add-color :color :image :transform has unknown key :bogus",
            ),
            (
                Value::map([(kw("type"), kw("add-media"))]),
                "add-media has no :object",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-media")),
                    (kw("object"), Value::str("nope")),
                ]),
                "add-media :object is not a map",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-media")),
                    (
                        kw("object"),
                        Value::map([
                            (kw("id"), Value::Uuid(OTHER)),
                            (kw("name"), Value::str("pic.png")),
                            (kw("width"), Value::Double(100.5)),
                            (kw("height"), Value::Integer(50)),
                            (kw("mtype"), Value::str("image/png")),
                            (kw("media-id"), Value::Uuid(OTHER)),
                        ]),
                    ),
                ]),
                "mod-media :object :width is not a safe integer",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-media")),
                    (
                        kw("object"),
                        Value::map([
                            (kw("id"), Value::Uuid(OTHER)),
                            (kw("name"), Value::str("pic.png")),
                            (kw("width"), Value::Integer(100)),
                            (kw("height"), Value::Integer(50)),
                            (kw("mtype"), Value::str("image/png")),
                        ]),
                    ),
                ]),
                "add-media :object has no :media-id",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-media")),
                    (
                        kw("object"),
                        Value::map([
                            (kw("id"), Value::Uuid(OTHER)),
                            (kw("name"), Value::str("pic.png")),
                            (kw("width"), Value::Integer(100)),
                            (kw("height"), Value::Integer(50)),
                            (kw("mtype"), Value::str("image/png")),
                            (kw("media-id"), Value::Uuid(OTHER)),
                            (kw("created-at"), Value::str("yesterday")),
                        ]),
                    ),
                ]),
                "add-media :object :created-at is not an instant",
            ),
            (
                Value::map([(kw("type"), kw("del-media"))]),
                "del-media has no :id",
            ),
            (
                Value::map([(kw("type"), kw("del-color"))]),
                "del-color has no :id",
            ),
        ];

        for (change, expected) in cases {
            let errors = validate_change(&change);
            assert!(
                errors.iter().any(|error| error.contains(expected)),
                "expected {expected:?} in {errors:?}"
            );
        }
    }

    #[test]
    fn validate_change_accepts_the_component_and_typography_schemas() {
        let typography = |name: &str| {
            Value::map([
                (kw("id"), Value::Uuid(TYPO)),
                (kw("name"), Value::str(name)),
                (kw("font-id"), Value::str("sourcesanspro")),
                (kw("font-family"), Value::str("sourcesanspro")),
                (kw("font-variant-id"), Value::str("regular")),
                (kw("font-size"), Value::str("14")),
                (kw("font-weight"), Value::str("400")),
                (kw("font-style"), Value::str("normal")),
                (kw("line-height"), Value::str("1.2")),
                (kw("letter-spacing"), Value::str("0")),
                (kw("text-transform"), Value::str("none")),
            ])
        };
        let changes = [
            Value::map([
                (kw("type"), kw("add-component")),
                (kw("id"), Value::Uuid(COMPONENT)),
                (kw("name"), Value::str("Card")),
                (kw("path"), Value::str("Cards")),
                (kw("main-instance-id"), Value::Uuid(RECT)),
                (kw("main-instance-page"), Value::Uuid(P1)),
                (kw("variant-id"), Value::Uuid(OTHER)),
            ]),
            Value::map([
                (kw("type"), kw("mod-component")),
                (kw("id"), Value::Uuid(COMPONENT)),
                (kw("name"), Value::str("Card")),
                (
                    kw("variant-properties"),
                    Value::Array(vec![
                        Value::map([
                            (kw("name"), Value::str("Size")),
                            (kw("value"), Value::str("Large")),
                        ]),
                        Value::map([
                            (kw("name"), Value::str("Tone")),
                            (kw("value"), Value::str("Dark")),
                        ]),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("del-component")),
                (kw("id"), Value::Uuid(COMPONENT)),
                (
                    kw("delta"),
                    Value::map([(kw("x"), Value::Integer(10)), (kw("y"), Value::Integer(-5))]),
                ),
                (kw("skip-undelete?"), Value::Bool(true)),
            ]),
            Value::map([
                (kw("type"), kw("restore-component")),
                (kw("id"), Value::Uuid(COMPONENT)),
                (kw("page-id"), Value::Uuid(P1)),
            ]),
            Value::map([
                (kw("type"), kw("purge-component")),
                (kw("id"), Value::Uuid(COMPONENT)),
            ]),
            Value::map([
                (kw("type"), kw("add-typography")),
                (kw("typography"), typography("Body")),
            ]),
            Value::map([
                (kw("type"), kw("mod-typography")),
                (
                    kw("typography"),
                    Value::map([
                        (kw("id"), Value::Uuid(TYPO)),
                        (kw("name"), Value::str("Body")),
                        (kw("font-id"), Value::str("sourcesanspro")),
                        (kw("font-family"), Value::str("sourcesanspro")),
                        (kw("font-variant-id"), Value::str("regular")),
                        (kw("font-size"), Value::str("16")),
                        (kw("font-weight"), Value::str("400")),
                        (kw("font-style"), Value::str("normal")),
                        (kw("line-height"), Value::str("1.2")),
                        (kw("letter-spacing"), Value::str("0")),
                        (kw("text-transform"), Value::str("none")),
                        (kw("modified-at"), Value::Instant(0)),
                        (kw("path"), Value::Nil),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("del-typography")),
                (kw("id"), Value::Uuid(TYPO)),
            ]),
        ];

        for change in changes {
            assert_eq!(validate_change(&change), Vec::<String>::new(), "{change:?}");
        }
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one table of malformed change cases")]
    fn validate_change_reports_malformed_component_and_typography_shapes() {
        let long_name = "x".repeat(61);
        let cases = [
            (
                Value::map([
                    (kw("type"), kw("add-component")),
                    (kw("id"), Value::Uuid(COMPONENT)),
                ]),
                "add-component has no :name",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-component")),
                    (kw("id"), Value::Uuid(COMPONENT)),
                    (kw("name"), Value::str("Card")),
                    (kw("path"), Value::str("Cards")),
                    (kw("main-instance-id"), Value::Double(1.0)),
                    (kw("main-instance-page"), Value::Uuid(P1)),
                ]),
                "add-component :main-instance-id is not a uuid",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-component")),
                    (kw("id"), Value::Uuid(COMPONENT)),
                    (kw("name"), Value::str("Card")),
                    (kw("path"), Value::str("Cards")),
                    (kw("main-instance-id"), Value::Uuid(RECT)),
                    (kw("main-instance-page"), Value::Uuid(P1)),
                    (kw("variant-properties"), Value::str("nope")),
                ]),
                "add-component :variant-properties is not a vector",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-component")),
                    (kw("id"), Value::Uuid(COMPONENT)),
                    (kw("name"), Value::str("Card")),
                    (kw("path"), Value::str("Cards")),
                    (kw("main-instance-id"), Value::Uuid(RECT)),
                    (kw("main-instance-page"), Value::Uuid(P1)),
                    (
                        kw("variant-properties"),
                        Value::Array(vec![Value::map([
                            (kw("name"), Value::str(long_name)),
                            (kw("value"), Value::str("Large")),
                        ])]),
                    ),
                ]),
                ":variant-properties[0] :name is not a string of at most 60 chars",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-component")),
                    (kw("id"), Value::Uuid(COMPONENT)),
                    (kw("name"), Value::str("Card")),
                    (kw("path"), Value::str("Cards")),
                    (kw("main-instance-id"), Value::Uuid(RECT)),
                    (kw("main-instance-page"), Value::Uuid(P1)),
                    (
                        kw("variant-properties"),
                        Value::Array(vec![Value::map([(kw("name"), Value::str("Size"))])]),
                    ),
                ]),
                ":variant-properties[0] has no :value",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-component")),
                    (kw("name"), Value::str("Card")),
                ]),
                "mod-component has no :id",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-component")),
                    (kw("id"), Value::Uuid(COMPONENT)),
                    (kw("name"), Value::Integer(1)),
                ]),
                "mod-component :name is not a string",
            ),
            (
                Value::map([
                    (kw("type"), kw("del-component")),
                    (kw("id"), Value::Uuid(COMPONENT)),
                    (kw("delta"), Value::str("nope")),
                ]),
                "del-component :delta is not a map",
            ),
            (
                Value::map([
                    (kw("type"), kw("del-component")),
                    (kw("id"), Value::Uuid(COMPONENT)),
                    (kw("skip-undelete?"), Value::str("yes")),
                ]),
                "del-component :skip-undelete? is not a boolean",
            ),
            (
                Value::map([
                    (kw("type"), kw("restore-component")),
                    (kw("id"), Value::Uuid(COMPONENT)),
                ]),
                "restore-component has no :page-id",
            ),
            (
                Value::map([(kw("type"), kw("purge-component"))]),
                "purge-component has no :id",
            ),
            (
                Value::map([(kw("type"), kw("add-typography"))]),
                "add-typography has no :typography",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-typography")),
                    (kw("typography"), Value::str("nope")),
                ]),
                "add-typography :typography is not a map",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-typography")),
                    (
                        kw("typography"),
                        Value::map([
                            (kw("id"), Value::Uuid(TYPO)),
                            (kw("name"), Value::str("Body")),
                        ]),
                    ),
                ]),
                "add-typography :typography has no :font-size",
            ),
            (
                Value::map([
                    (kw("type"), kw("add-typography")),
                    (
                        kw("typography"),
                        Value::map([
                            (kw("id"), Value::str("nope")),
                            (kw("name"), Value::str("Body")),
                            (kw("font-id"), Value::str("sourcesanspro")),
                            (kw("font-family"), Value::str("sourcesanspro")),
                            (kw("font-variant-id"), Value::str("regular")),
                            (kw("font-size"), Value::str("14")),
                            (kw("font-weight"), Value::str("400")),
                            (kw("font-style"), Value::str("normal")),
                            (kw("line-height"), Value::str("1.2")),
                            (kw("letter-spacing"), Value::str("0")),
                            (kw("text-transform"), Value::str("none")),
                        ]),
                    ),
                ]),
                "add-typography :typography :id is not a uuid",
            ),
            (
                Value::map([
                    (kw("type"), kw("mod-typography")),
                    (
                        kw("typography"),
                        Value::map([
                            (kw("id"), Value::Uuid(TYPO)),
                            (kw("name"), Value::str("Body")),
                            (kw("font-id"), Value::str("sourcesanspro")),
                            (kw("font-family"), Value::str("sourcesanspro")),
                            (kw("font-variant-id"), Value::str("regular")),
                            (kw("font-size"), Value::str("14")),
                            (kw("font-weight"), Value::str("400")),
                            (kw("font-style"), Value::str("normal")),
                            (kw("line-height"), Value::str("1.2")),
                            (kw("letter-spacing"), Value::str("0")),
                            (kw("text-transform"), Value::str("none")),
                            (kw("modified-at"), Value::str("yesterday")),
                        ]),
                    ),
                ]),
                "mod-typography :typography :modified-at is not an instant",
            ),
            (
                Value::map([(kw("type"), kw("del-typography"))]),
                "del-typography has no :id",
            ),
        ];

        for (change, expected) in cases {
            let errors = validate_change(&change);
            assert!(
                errors.iter().any(|error| error.contains(expected)),
                "expected {expected:?} in {errors:?}"
            );
        }
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one table of legal change cases")]
    fn validate_change_accepts_the_token_change_schemas() {
        let token = || {
            Value::map([
                (kw("id"), Value::Uuid(THREAD)),
                (kw("name"), Value::str("color.primary")),
                (kw("type"), kw("color")),
                (kw("value"), Value::str("#3366ff")),
            ])
        };
        let changes = [
            Value::map([
                (kw("type"), kw("set-tokens-lib")),
                (kw("tokens-lib"), Value::Nil),
            ]),
            Value::map([
                (kw("type"), kw("set-tokens-lib")),
                (
                    kw("tokens-lib"),
                    Value::map([
                        (kw("sets"), ordered_map_empty()),
                        (kw("themes"), ordered_map_empty()),
                        (kw("active-themes"), string_set(&[])),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("set-token")),
                (kw("set-id"), Value::Uuid(P1)),
                (kw("token-id"), Value::Uuid(THREAD)),
                (kw("attrs"), token()),
            ]),
            Value::map([
                (kw("type"), kw("set-token")),
                (kw("set-id"), Value::Uuid(P1)),
                (kw("token-id"), Value::Uuid(THREAD)),
                (kw("attrs"), Value::Nil),
            ]),
            Value::map([
                (kw("type"), kw("set-token-set")),
                (kw("id"), Value::Uuid(P1)),
                (
                    kw("attrs"),
                    Value::map([
                        (kw("id"), Value::Uuid(P1)),
                        (kw("name"), Value::str("Core")),
                        (
                            kw("tokens"),
                            Value::ordered_map([(Value::str("color.primary"), token())]),
                        ),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("set-token-theme")),
                (kw("id"), Value::Uuid(P2)),
                (
                    kw("attrs"),
                    Value::map([
                        (kw("id"), Value::Uuid(P2)),
                        (kw("name"), Value::str("Dark")),
                        (kw("is-source"), Value::Bool(true)),
                        (
                            kw("sets"),
                            Value::Set(transit::Set::from_iter([Value::str("Core")])),
                        ),
                    ]),
                ),
            ]),
            Value::map([
                (kw("type"), kw("set-tokens-status")),
                (
                    kw("theme-ids"),
                    Value::Set(transit::Set::from_iter([Value::Uuid(P2)])),
                ),
                (
                    kw("set-ids"),
                    Value::Set(transit::Set::from_iter([Value::Uuid(P1)])),
                ),
            ]),
            Value::map([
                (kw("type"), kw("rename-token-set-group")),
                (kw("set-group-path"), Value::Array(vec![Value::str("core")])),
                (kw("set-group-fname"), Value::str("Core")),
            ]),
            Value::map([
                (kw("type"), kw("move-token-set")),
                (kw("from-path"), Value::Array(vec![Value::str("core")])),
                (kw("to-path"), Value::Array(vec![Value::str("base")])),
                (kw("before-path"), Value::Nil),
                (kw("before-group"), Value::Nil),
            ]),
            Value::map([
                (kw("type"), kw("move-token-set-group")),
                (kw("from-path"), Value::Array(vec![Value::str("core")])),
                (kw("to-path"), Value::Array(vec![Value::str("base")])),
                (
                    kw("before-path"),
                    Value::Array(vec![Value::str("base"), Value::str("other")]),
                ),
                (kw("before-group"), Value::Bool(false)),
            ]),
            Value::map([
                (kw("type"), kw("set-base-font-size")),
                (kw("base-font-size"), Value::str("16")),
            ]),
            Value::map([
                (kw("type"), kw("set-tokens-source")),
                (kw("file-id"), Value::Uuid(FILE)),
                (kw("library-id"), Value::Nil),
            ]),
        ];

        for change in changes {
            assert_eq!(validate_change(&change), Vec::<String>::new(), "{change:?}");
        }
    }

    fn tokens_lib_v14(sets: Value, themes: Value, active: Value) -> Value {
        Value::tagged(
            "penpot/tokens-lib/v1.4",
            Value::List(vec![sets, themes, active]),
        )
    }

    fn ordered_map_empty() -> Value {
        Value::OrderedMap(Map::new())
    }

    fn string_set(values: &[&str]) -> Value {
        let mut set = transit::Set::new();
        for value in values {
            set.insert(Value::str(*value));
        }
        Value::Set(set)
    }

    #[test]
    fn validate_change_checks_the_tokens_library_envelope() {
        let change =
            |lib: Value| Value::map([(kw("type"), kw("set-tokens-lib")), (kw("tokens-lib"), lib)]);
        let valid = tokens_lib_v14(
            ordered_map_empty(),
            ordered_map_empty(),
            string_set(&["/group/theme"]),
        );
        assert_eq!(validate_change(&change(valid)), Vec::<String>::new());

        let mut non_string = transit::Set::new();
        non_string.insert(Value::Integer(1));
        let cases = [
            (
                Value::tagged("penpot/tokens-lib/v1.3", Value::List(vec![])),
                "has unsupported tag penpot/tokens-lib/v1.3",
            ),
            (
                Value::tagged(
                    "penpot/tokens-lib/v1.4",
                    Value::List(vec![ordered_map_empty()]),
                ),
                "must hold 3 items, found 1",
            ),
            (
                tokens_lib_v14(Value::Map(Map::new()), ordered_map_empty(), string_set(&[])),
                ":sets is not an ordered map",
            ),
            (
                tokens_lib_v14(ordered_map_empty(), Value::Map(Map::new()), string_set(&[])),
                ":themes is not an ordered map",
            ),
            (
                tokens_lib_v14(
                    ordered_map_empty(),
                    ordered_map_empty(),
                    Value::List(vec![Value::str("/group/theme")]),
                ),
                ":active-themes is not a set of strings",
            ),
            (
                tokens_lib_v14(
                    ordered_map_empty(),
                    ordered_map_empty(),
                    Value::Set(non_string),
                ),
                ":active-themes holds a non-string",
            ),
            (
                Value::tagged("penpot/tokens-lib/v1.4", Value::str("nope")),
                "payload is not a list or map",
            ),
            (
                Value::tagged(
                    "penpot/tokens-lib/v1.4",
                    Value::map([(kw("sets"), ordered_map_empty())]),
                ),
                "has no :themes",
            ),
        ];

        for (lib, expected) in cases {
            let errors = validate_change(&change(lib));
            assert!(
                errors.iter().any(|error| error.contains(expected)),
                "expected {expected:?} in {errors:?}"
            );
        }
    }

    fn ordered_map(entries: Vec<(Value, Value)>) -> Value {
        let mut map = Map::new();
        for (key, value) in entries {
            map.insert(key, value);
        }
        Value::OrderedMap(map)
    }

    #[test]
    fn validate_change_checks_the_plain_tokens_library_map() {
        let change =
            |lib: Value| Value::map([(kw("type"), kw("set-tokens-lib")), (kw("tokens-lib"), lib)]);
        let plain = |sets: Value, themes: Value, active: Value| {
            Value::map([
                (kw("sets"), sets),
                (kw("themes"), themes),
                (kw("active-themes"), active),
            ])
        };

        let valid = plain(
            ordered_map_empty(),
            ordered_map_empty(),
            string_set(&["/group/theme"]),
        );
        assert_eq!(validate_change(&change(valid)), Vec::<String>::new());

        let errors = validate_change(&change(plain(
            ordered_map_empty(),
            Value::Nil,
            string_set(&[]),
        )));
        assert!(
            errors.iter().any(|error| error.contains(":themes")),
            "expected a themes error in {errors:?}"
        );

        let errors = validate_change(&change(plain(
            ordered_map(vec![(Value::str("G"), Value::str("nope"))]),
            ordered_map_empty(),
            string_set(&[]),
        )));
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":sets[G] is not a token set or group")),
            "expected a set-tree error in {errors:?}"
        );
    }

    fn token_set(id: Uuid, name: &str) -> Value {
        Value::tagged(
            "penpot/token-set/v2",
            Value::map([(kw("id"), Value::Uuid(id)), (kw("name"), Value::str(name))]),
        )
    }

    fn token_theme(id: Uuid, name: &str) -> Value {
        Value::tagged(
            "penpot/token-theme/v1",
            Value::map([(kw("id"), Value::Uuid(id)), (kw("name"), Value::str(name))]),
        )
    }

    #[test]
    fn validate_change_checks_the_tokens_library_tree() {
        let change =
            |lib: Value| Value::map([(kw("type"), kw("set-tokens-lib")), (kw("tokens-lib"), lib)]);
        let sets = ordered_map(vec![(
            Value::str("G-Group"),
            ordered_map(vec![(Value::str("S-Core"), token_set(P1, "Core"))]),
        )]);
        let themes = ordered_map(vec![(
            Value::str("Group"),
            ordered_map(vec![(Value::str("Theme"), token_theme(P2, "Theme"))]),
        )]);
        let valid = tokens_lib_v14(sets, themes, string_set(&["Group/Theme"]));
        assert_eq!(validate_change(&change(valid)), Vec::<String>::new());

        let cases = [
            (
                tokens_lib_v14(
                    ordered_map(vec![(Value::Integer(1), token_set(P1, "Core"))]),
                    ordered_map_empty(),
                    string_set(&[]),
                ),
                "set-tokens-lib :sets has a non-string key",
            ),
            (
                tokens_lib_v14(
                    ordered_map(vec![(Value::str("G"), Value::str("nope"))]),
                    ordered_map_empty(),
                    string_set(&[]),
                ),
                "set-tokens-lib :sets[G] is not a token set or group",
            ),
            (
                tokens_lib_v14(
                    ordered_map(vec![(
                        Value::str("G"),
                        Value::tagged(
                            "penpot/token-set/v2",
                            Value::map([(kw("id"), Value::Uuid(P1))]),
                        ),
                    )]),
                    ordered_map_empty(),
                    string_set(&[]),
                ),
                "set-tokens-lib :sets[G] has no :name",
            ),
            (
                tokens_lib_v14(
                    ordered_map(vec![
                        (Value::str("G1"), token_set(P1, "A")),
                        (Value::str("G2"), token_set(P1, "B")),
                    ]),
                    ordered_map_empty(),
                    string_set(&[]),
                ),
                "set-tokens-lib :sets[G2] has a repeated set id",
            ),
            (
                tokens_lib_v14(
                    ordered_map_empty(),
                    ordered_map(vec![(
                        Value::str("G"),
                        Value::map([(Value::str("T"), token_theme(P2, "T"))]),
                    )]),
                    string_set(&[]),
                ),
                "set-tokens-lib :themes[G] is not an ordered map",
            ),
            (
                tokens_lib_v14(
                    ordered_map_empty(),
                    ordered_map(vec![(
                        Value::str("G"),
                        ordered_map(vec![(
                            Value::str("T"),
                            Value::tagged(
                                "penpot/token-theme/v1",
                                Value::map([(kw("id"), Value::Uuid(P2))]),
                            ),
                        )]),
                    )]),
                    string_set(&[]),
                ),
                "set-tokens-lib :themes[G][T] has no :name",
            ),
        ];

        for (lib, expected) in cases {
            let errors = validate_change(&change(lib));
            assert!(
                errors.iter().any(|error| error.contains(expected)),
                "expected {expected:?} in {errors:?}"
            );
        }
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one table of malformed change cases")]
    fn validate_change_reports_malformed_token_shapes() {
        let cases = [
            (
                Value::map([(kw("type"), kw("set-tokens-lib"))]),
                "set-tokens-lib has no :tokens-lib",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-tokens-lib")),
                    (kw("tokens-lib"), Value::str("nope")),
                ]),
                "set-tokens-lib :tokens-lib is not a tokens library or nil",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token")),
                    (kw("token-id"), Value::Uuid(THREAD)),
                    (kw("attrs"), Value::Nil),
                ]),
                "set-token has no :set-id",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token")),
                    (kw("set-id"), Value::Uuid(P1)),
                    (kw("token-id"), Value::Uuid(THREAD)),
                    (kw("attrs"), Value::str("nope")),
                ]),
                "set-token :attrs is not a map",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token")),
                    (kw("set-id"), Value::Uuid(P1)),
                    (kw("token-id"), Value::Uuid(THREAD)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(THREAD)),
                            (kw("name"), Value::str("$bad")),
                            (kw("type"), kw("color")),
                            (kw("value"), Value::str("#3366ff")),
                        ]),
                    ),
                ]),
                "set-token :attrs :name is not a token name",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token")),
                    (kw("set-id"), Value::Uuid(P1)),
                    (kw("token-id"), Value::Uuid(THREAD)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(THREAD)),
                            (kw("name"), Value::str("color.primary")),
                            (kw("type"), kw("explode")),
                            (kw("value"), Value::str("#3366ff")),
                        ]),
                    ),
                ]),
                "set-token :attrs :type is not a token type",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token")),
                    (kw("set-id"), Value::Uuid(P1)),
                    (kw("token-id"), Value::Uuid(THREAD)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(THREAD)),
                            (kw("name"), Value::str("color.primary")),
                            (kw("type"), kw("color")),
                        ]),
                    ),
                ]),
                "set-token :attrs has no :value",
            ),
            (
                Value::map([(kw("type"), kw("set-token-set")), (kw("attrs"), Value::Nil)]),
                "set-token-set has no :id",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token-set")),
                    (kw("id"), Value::Uuid(P1)),
                    (kw("attrs"), Value::map([(kw("id"), Value::Uuid(P1))])),
                ]),
                "set-token-set :attrs has no :name",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token-set")),
                    (kw("id"), Value::Uuid(P1)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(P1)),
                            (kw("name"), Value::str("Core")),
                            (kw("tokens"), Value::str("nope")),
                        ]),
                    ),
                ]),
                "set-token-set :attrs :tokens is not an ordered map",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token-set")),
                    (kw("id"), Value::Uuid(P1)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(P1)),
                            (kw("name"), Value::str("Core")),
                            (
                                kw("tokens"),
                                Value::map([(Value::str("color.primary"), Value::Nil)]),
                            ),
                        ]),
                    ),
                ]),
                "set-token-set :attrs :tokens is not an ordered map",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token-set")),
                    (kw("id"), Value::Uuid(P1)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(P1)),
                            (kw("name"), Value::str("Core")),
                            (
                                kw("tokens"),
                                Value::ordered_map([(
                                    Value::str("color.primary"),
                                    Value::str("nope"),
                                )]),
                            ),
                        ]),
                    ),
                ]),
                ":tokens[color.primary] is not a map",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token-theme")),
                    (kw("id"), Value::Uuid(P2)),
                    (kw("attrs"), Value::map([(kw("id"), Value::Uuid(P2))])),
                ]),
                "set-token-theme :attrs has no :name",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token-theme")),
                    (kw("id"), Value::Uuid(P2)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(P2)),
                            (kw("name"), Value::str("Dark")),
                            (
                                kw("sets"),
                                Value::Set(transit::Set::from_iter([Value::Uuid(P1)])),
                            ),
                        ]),
                    ),
                ]),
                "set-token-theme :attrs :sets holds a non-string",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token-theme")),
                    (kw("id"), Value::Uuid(P2)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(P2)),
                            (kw("name"), Value::str("Dark")),
                            (kw("sets"), Value::List(vec![Value::str("Core")])),
                        ]),
                    ),
                ]),
                "set-token-theme :attrs :sets is not a set of strings",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-token-theme")),
                    (kw("id"), Value::Uuid(P2)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(P2)),
                            (kw("name"), Value::str("Dark")),
                            (kw("is-source"), Value::str("yes")),
                        ]),
                    ),
                ]),
                "set-token-theme :attrs :is-source is not a boolean",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-tokens-status")),
                    (kw("theme-ids"), Value::str("nope")),
                    (
                        kw("set-ids"),
                        Value::Set(transit::Set::from_iter([Value::Uuid(P1)])),
                    ),
                ]),
                "set-tokens-status :theme-ids is not a set of uuids",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-tokens-status")),
                    (kw("theme-ids"), Value::vector([Value::Uuid(P2)])),
                    (
                        kw("set-ids"),
                        Value::Set(transit::Set::from_iter([Value::Uuid(P1)])),
                    ),
                ]),
                "set-tokens-status :theme-ids is not a set of uuids",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-tokens-status")),
                    (
                        kw("theme-ids"),
                        Value::Set(transit::Set::from_iter([Value::Uuid(P2)])),
                    ),
                    (
                        kw("set-ids"),
                        Value::Set(transit::Set::from_iter([Value::str("nope")])),
                    ),
                ]),
                "set-tokens-status :set-ids holds a non-uuid",
            ),
            (
                Value::map([
                    (kw("type"), kw("rename-token-set-group")),
                    (kw("set-group-fname"), Value::str("Core")),
                ]),
                "rename-token-set-group has no :set-group-path",
            ),
            (
                Value::map([
                    (kw("type"), kw("rename-token-set-group")),
                    (kw("set-group-path"), Value::Array(vec![Value::str("core")])),
                    (kw("set-group-fname"), Value::Integer(1)),
                ]),
                "rename-token-set-group :set-group-fname is not a string",
            ),
            (
                Value::map([
                    (kw("type"), kw("move-token-set")),
                    (kw("to-path"), Value::Array(vec![Value::str("base")])),
                    (kw("before-path"), Value::Nil),
                    (kw("before-group"), Value::Nil),
                ]),
                "move-token-set has no :from-path",
            ),
            (
                Value::map([
                    (kw("type"), kw("move-token-set")),
                    (kw("from-path"), Value::Array(vec![Value::str("core")])),
                    (kw("to-path"), Value::Array(vec![Value::str("base")])),
                    (kw("before-path"), Value::str("nope")),
                    (kw("before-group"), Value::Nil),
                ]),
                "move-token-set :before-path is not a vector of strings",
            ),
            (
                Value::map([
                    (kw("type"), kw("move-token-set-group")),
                    (kw("from-path"), Value::Array(vec![Value::str("core")])),
                    (kw("to-path"), Value::Array(vec![Value::str("base")])),
                    (kw("before-path"), Value::Nil),
                    (kw("before-group"), Value::str("yes")),
                ]),
                "move-token-set-group :before-group is not a boolean or nil",
            ),
            (
                Value::map([(kw("type"), kw("set-base-font-size"))]),
                "set-base-font-size has no :base-font-size",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-tokens-source")),
                    (kw("library-id"), Value::Nil),
                ]),
                "set-tokens-source has no :file-id",
            ),
            (
                Value::map([
                    (kw("type"), kw("set-tokens-source")),
                    (kw("file-id"), Value::Uuid(FILE)),
                    (kw("library-id"), Value::str("nope")),
                ]),
                "set-tokens-source :library-id is not a uuid or nil",
            ),
        ];

        for (change, expected) in cases {
            let errors = validate_change(&change);
            assert!(
                errors.iter().any(|error| error.contains(expected)),
                "expected {expected:?} in {errors:?}"
            );
        }
    }

    #[test]
    fn check_changes_reports_indexed_schema_errors() {
        let good = Value::map([(kw("type"), kw("del-page")), (kw("id"), Value::Uuid(P2))]);
        assert!(check_changes(std::slice::from_ref(&good)).is_ok());

        let bad = Value::map([(kw("type"), kw("mov-page")), (kw("id"), Value::Uuid(P1))]);
        let cause = check_changes(&[good, bad]).expect_err("malformed change");
        let text = format!("{cause:?}");
        assert!(
            text.contains("change 1: mov-page has no :index"),
            "unexpected hint: {text}"
        );
    }

    #[test]
    fn validate_change_unwraps_tagged_tokens_in_sets() {
        let token = Value::tagged(
            "penpot/token/v1",
            Value::List(vec![Value::map([
                (kw("id"), Value::Uuid(THREAD)),
                (kw("name"), Value::str("color.primary")),
                (kw("type"), kw("color")),
                (kw("value"), Value::str("#3366ff")),
            ])]),
        );
        let change = Value::map([
            (kw("type"), kw("set-token-set")),
            (kw("id"), Value::Uuid(P1)),
            (
                kw("attrs"),
                Value::map([
                    (kw("id"), Value::Uuid(P1)),
                    (kw("name"), Value::str("Core")),
                    (
                        kw("tokens"),
                        Value::ordered_map([(Value::str("color.primary"), token)]),
                    ),
                ]),
            ),
        ]);
        assert_eq!(validate_change(&change), Vec::<String>::new(), "{change:?}");
    }

    #[test]
    fn validate_change_leaves_unknown_types_to_the_dispatcher() {
        let change = Value::map([(kw("type"), kw("unknown-change"))]);
        assert!(validate_change(&change).is_empty());
    }

    fn rect(id: Uuid) -> Value {
        let number = |value: f64| Value::Double(value);
        let point = |x: f64, y: f64| Value::map([(kw("x"), number(x)), (kw("y"), number(y))]);
        let matrix = Value::map([
            (kw("a"), number(1.0)),
            (kw("b"), number(0.0)),
            (kw("c"), number(0.0)),
            (kw("d"), number(1.0)),
            (kw("e"), number(0.0)),
            (kw("f"), number(0.0)),
        ]);
        Value::map([
            (kw("id"), Value::Uuid(id)),
            (kw("type"), kw("rect")),
            (kw("name"), Value::str("Rect")),
            (kw("x"), number(0.0)),
            (kw("y"), number(0.0)),
            (kw("width"), number(10.0)),
            (kw("height"), number(10.0)),
            (
                kw("selrect"),
                Value::map([
                    (kw("x"), number(0.0)),
                    (kw("y"), number(0.0)),
                    (kw("width"), number(10.0)),
                    (kw("height"), number(10.0)),
                    (kw("x1"), number(0.0)),
                    (kw("y1"), number(0.0)),
                    (kw("x2"), number(10.0)),
                    (kw("y2"), number(10.0)),
                ]),
            ),
            (
                kw("points"),
                Value::vector([
                    point(0.0, 0.0),
                    point(10.0, 0.0),
                    point(10.0, 10.0),
                    point(0.0, 10.0),
                ]),
            ),
            (kw("transform"), matrix.clone()),
            (kw("transform-inverse"), matrix),
            (kw("parent-id"), Value::Uuid(ROOT_ID)),
            (kw("frame-id"), Value::Uuid(ROOT_ID)),
        ])
    }

    fn add_obj_change(id: Uuid, page: Uuid, shape: Value) -> Value {
        Value::map([
            (kw("type"), kw("add-obj")),
            (kw("id"), Value::Uuid(id)),
            (kw("page-id"), Value::Uuid(page)),
            (kw("frame-id"), Value::Uuid(ROOT_ID)),
            (kw("obj"), shape),
        ])
    }

    fn set_objects(data: &mut Value, page: Uuid, objs: Map) {
        with_page(data, page, |entry| {
            entry.insert(kw("objects"), Value::Map(objs.clone()));
        });
    }

    #[test]
    fn add_obj_fills_parent_and_frame_and_stays_idempotent() {
        let mut data = base_data();
        let change = add_obj_change(RECT, P1, rect(RECT));
        apply(&mut data, change.clone());
        let objs = objects(&data, P1);
        assert_eq!(shapes_of(&objs, ROOT_ID), vec![RECT]);
        let Some(shape) = objs.get(&Value::Uuid(RECT)) else {
            panic!("shape");
        };
        assert_eq!(
            shape.get_kw("parent-id").and_then(Value::as_uuid),
            Some(ROOT_ID)
        );
        assert_eq!(
            shape.get_kw("frame-id").and_then(Value::as_uuid),
            Some(ROOT_ID)
        );
        assert_eq!(shape.get_kw("id").and_then(Value::as_uuid), Some(RECT));

        apply(&mut data, change);
        assert_eq!(shapes_of(&objects(&data, P1), ROOT_ID), vec![RECT]);
    }

    #[test]
    fn add_obj_validates_the_shape_at_process_time() {
        let mut data = base_data();
        let mut shape = rect(RECT);
        if let Value::Map(map) = &mut shape {
            map.remove(&kw("selrect"));
        }
        let change = add_obj_change(RECT, P1, shape);
        let Err(cause) = process_changes_at(&mut data, std::slice::from_ref(&change), AT) else {
            panic!("shape validation error expected");
        };
        let text = format!("{cause:?}");
        assert!(text.contains("data-validation"), "{text}");
        assert!(text.contains("invalid shape found"), "{text}");
        assert!(text.contains("has no :selrect"), "{text}");
    }

    #[test]
    fn add_obj_honours_index_and_unknown_parents_fall_back_to_root() {
        let mut data = base_data();
        apply(&mut data, add_obj_change(RECT, P1, rect(RECT)));
        let mut first = add_obj_change(GROUP, P1, rect(GROUP));
        if let Value::Map(map) = &mut first {
            map.insert(kw("index"), Value::Integer(0));
        }
        apply(&mut data, first);
        assert_eq!(shapes_of(&objects(&data, P1), ROOT_ID), vec![GROUP, RECT]);

        let mut orphan = add_obj_change(TYPO, P1, rect(TYPO));
        if let Value::Map(map) = &mut orphan {
            map.insert(kw("frame-id"), Value::Uuid(Uuid::from_u128(0xdead)));
            map.insert(kw("parent-id"), Value::Uuid(Uuid::from_u128(0xbeef)));
        }
        apply(&mut data, orphan);
        let objs = objects(&data, P1);
        assert_eq!(shapes_of(&objs, ROOT_ID), vec![GROUP, RECT, TYPO]);
        let Some(shape) = objs.get(&Value::Uuid(TYPO)) else {
            panic!("orphan");
        };
        assert_eq!(
            shape.get_kw("parent-id").and_then(Value::as_uuid),
            Some(ROOT_ID)
        );
        assert_eq!(
            shape.get_kw("frame-id").and_then(Value::as_uuid),
            Some(ROOT_ID)
        );
    }

    #[test]
    fn add_obj_can_target_a_component() {
        let mut data = base_data();
        set_root(
            &mut data,
            "components",
            Value::map([(
                Value::Uuid(COMPONENT),
                Value::map([
                    (kw("id"), Value::Uuid(COMPONENT)),
                    (kw("name"), Value::str("Button")),
                    (
                        kw("objects"),
                        Value::map([(Value::Uuid(ROOT_ID), root_shape())]),
                    ),
                ]),
            )]),
        );
        let mut change = add_obj_change(RECT, P1, rect(RECT));
        if let Value::Map(map) = &mut change {
            map.remove(&kw("page-id"));
            map.insert(kw("component-id"), Value::Uuid(COMPONENT));
        }
        apply(&mut data, change);
        let Some(Value::Map(components)) = data.get_kw("components") else {
            panic!("components");
        };
        let Some(Value::Map(component)) = components.get(&Value::Uuid(COMPONENT)) else {
            panic!("component");
        };
        let Some(Value::Map(objs)) = component.get_kw("objects") else {
            panic!("component objects");
        };
        assert_eq!(shapes_of(objs, ROOT_ID), vec![RECT]);
    }

    #[test]
    fn del_obj_removes_the_subtree_and_clears_the_copy_parent() {
        let mut data = base_data();
        let mut objs = Map::new();
        objs.insert(
            Value::Uuid(ROOT_ID),
            Value::map([
                (kw("id"), Value::Uuid(ROOT_ID)),
                (kw("type"), kw("frame")),
                (kw("shape-ref"), Value::Uuid(GROUP)),
                (kw("remote-synced"), Value::Bool(true)),
                (kw("shapes"), Value::List(vec![Value::Uuid(GROUP)])),
            ]),
        );
        objs.insert(
            Value::Uuid(GROUP),
            Value::map([
                (kw("id"), Value::Uuid(GROUP)),
                (kw("type"), kw("group")),
                (kw("parent-id"), Value::Uuid(ROOT_ID)),
                (kw("shapes"), Value::List(vec![Value::Uuid(RECT)])),
            ]),
        );
        objs.insert(
            Value::Uuid(RECT),
            Value::map([
                (kw("id"), Value::Uuid(RECT)),
                (kw("type"), kw("rect")),
                (kw("parent-id"), Value::Uuid(GROUP)),
            ]),
        );
        set_objects(&mut data, P1, objs);

        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("del-obj")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("id"), Value::Uuid(GROUP)),
            ]),
        );
        let objs = objects(&data, P1);
        assert!(objs.get(&Value::Uuid(GROUP)).is_none());
        assert!(objs.get(&Value::Uuid(RECT)).is_none());
        assert_eq!(shapes_of(&objs, ROOT_ID), Vec::<Uuid>::new());
        let Some(root) = objs.get(&Value::Uuid(ROOT_ID)) else {
            panic!("root");
        };
        assert!(root.get_kw("remote-synced").is_none());
    }

    #[test]
    fn del_obj_ignores_unknown_ids() {
        let mut data = base_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("del-obj")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("id"), Value::Uuid(Uuid::from_u128(0xfeed))),
            ]),
        );
        assert_eq!(shapes_of(&objects(&data, P1), ROOT_ID), Vec::<Uuid>::new());
    }

    /// Fills the fields that `fileschema::validate_shape` requires so tests
    /// only state the attributes under test.
    fn with_shape_defaults(shape: Value) -> Value {
        let Value::Map(mut map) = shape else {
            return shape;
        };
        let defaults = [
            ("name", Value::str("Shape")),
            ("x", Value::Double(0.0)),
            ("y", Value::Double(0.0)),
            ("width", Value::Double(10.0)),
            ("height", Value::Double(10.0)),
            ("parent-id", Value::Uuid(ROOT_ID)),
            ("frame-id", Value::Uuid(ROOT_ID)),
            ("selrect", selrect_value(0.0, 0.0, 10.0, 10.0)),
            (
                "points",
                Value::List(vec![
                    point_value(0.0, 0.0),
                    point_value(10.0, 0.0),
                    point_value(10.0, 10.0),
                    point_value(0.0, 10.0),
                ]),
            ),
            ("transform", matrix_value()),
            ("transform-inverse", matrix_value()),
        ];
        for (key, value) in defaults {
            if map.get(&kw(key)).is_none() {
                map.insert(kw(key), value);
            }
        }
        Value::Map(map)
    }

    fn data_with_shape(shape: Value) -> Value {
        let mut data = base_data();
        let mut objs = Map::new();
        objs.insert(
            Value::Uuid(ROOT_ID),
            Value::map([
                (kw("id"), Value::Uuid(ROOT_ID)),
                (kw("type"), kw("frame")),
                (kw("shapes"), Value::List(vec![Value::Uuid(RECT)])),
            ]),
        );
        objs.insert(Value::Uuid(RECT), with_shape_defaults(shape));
        set_objects(&mut data, P1, objs);
        data
    }

    fn mod_change(operations: Vec<Value>) -> Value {
        Value::map([
            (kw("type"), kw("mod-obj")),
            (kw("page-id"), Value::Uuid(P1)),
            (kw("id"), Value::Uuid(RECT)),
            (kw("operations"), Value::vector(operations)),
        ])
    }

    fn op_set(attr: &str, val: Value) -> Value {
        Value::map([
            (kw("type"), kw("set")),
            (kw("attr"), kw(attr)),
            (kw("val"), val),
        ])
    }

    fn shape_of(data: &Value) -> Map {
        let objs = objects(data, P1);
        let Some(Value::Map(shape)) = objs.get(&Value::Uuid(RECT)) else {
            panic!("shape");
        };
        shape.clone()
    }

    fn touched_has(shape: &Map, group: &str) -> bool {
        match shape.get_kw("touched") {
            Some(Value::Set(set) | Value::OrderedSet(set)) => {
                set.iter().any(|item| item.as_keyword() == Some(group))
            }
            _ => false,
        }
    }

    #[test]
    fn mod_obj_set_writes_and_removes_values() {
        let mut data = data_with_shape(Value::map([
            (kw("id"), Value::Uuid(RECT)),
            (kw("type"), kw("rect")),
            (kw("name"), Value::str("Rect")),
            (kw("blocked"), Value::Bool(true)),
        ]));
        apply(
            &mut data,
            mod_change(vec![
                op_set("x", Value::Double(10.0)),
                op_set("blocked", Value::Nil),
            ]),
        );
        let shape = shape_of(&data);
        assert_eq!(shape.get_kw("x").and_then(Value::as_f64), Some(10.0));
        assert!(shape.get_kw("blocked").is_none());
    }

    #[test]
    fn mod_obj_validates_the_shape_after_operations() {
        let mut data = data_with_shape(Value::map([
            (kw("id"), Value::Uuid(RECT)),
            (kw("type"), kw("rect")),
            (kw("name"), Value::str("Rect")),
        ]));
        let change = mod_change(vec![op_set("name", Value::Nil)]);
        let Err(cause) = process_changes_at(&mut data, std::slice::from_ref(&change), AT) else {
            panic!("shape validation error expected");
        };
        let text = format!("{cause:?}");
        assert!(text.contains("data-validation"), "{text}");
        assert!(text.contains("invalid shape found"), "{text}");
        assert!(text.contains("has no :name"), "{text}");
    }

    #[test]
    fn mod_obj_assign_keeps_the_type_and_skips_equal_values() {
        let mut data = data_with_shape(Value::map([
            (kw("id"), Value::Uuid(RECT)),
            (kw("type"), kw("rect")),
            (kw("name"), Value::str("Same")),
        ]));
        apply(
            &mut data,
            mod_change(vec![Value::map([
                (kw("type"), kw("assign")),
                (
                    kw("value"),
                    Value::map([
                        (kw("type"), kw("path")),
                        (kw("name"), Value::str("Same")),
                        (kw("x"), Value::Double(4.0)),
                    ]),
                ),
            ])]),
        );
        let shape = shape_of(&data);
        assert_eq!(
            shape.get_kw("type").and_then(Value::as_keyword),
            Some("rect")
        );
        assert_eq!(shape.get_kw("x").and_then(Value::as_f64), Some(4.0));
    }

    #[test]
    fn mod_obj_touched_and_remote_synced_need_a_copy_shape() {
        let mut plain = data_with_shape(Value::map([
            (kw("id"), Value::Uuid(RECT)),
            (kw("type"), kw("rect")),
        ]));
        apply(
            &mut plain,
            mod_change(vec![
                Value::map([
                    (kw("type"), kw("set-touched")),
                    (
                        kw("touched"),
                        Value::Set(transit::Set::from_iter([kw("content-group")])),
                    ),
                ]),
                Value::map([
                    (kw("type"), kw("set-remote-synced")),
                    (kw("remote-synced"), Value::Bool(true)),
                ]),
            ]),
        );
        let shape = shape_of(&plain);
        assert!(shape.get_kw("touched").is_none());
        assert!(shape.get_kw("remote-synced").is_none());

        let mut copy = data_with_shape(Value::map([
            (kw("id"), Value::Uuid(RECT)),
            (kw("type"), kw("rect")),
            (kw("shape-ref"), Value::Uuid(GROUP)),
        ]));
        apply(
            &mut copy,
            mod_change(vec![
                Value::map([
                    (kw("type"), kw("set-touched")),
                    (
                        kw("touched"),
                        Value::Set(transit::Set::from_iter([kw("content-group")])),
                    ),
                ]),
                Value::map([
                    (kw("type"), kw("set-remote-synced")),
                    (kw("remote-synced"), Value::Bool(true)),
                ]),
            ]),
        );
        let shape = shape_of(&copy);
        assert!(touched_has(&shape, "content-group"));
        assert_eq!(shape.get_kw("remote-synced"), Some(&Value::Bool(true)));
    }

    #[test]
    fn mod_obj_marks_geometry_only_past_the_tolerance() {
        let mut data = data_with_shape(Value::map([
            (kw("id"), Value::Uuid(RECT)),
            (kw("type"), kw("rect")),
            (kw("shape-ref"), Value::Uuid(GROUP)),
            (kw("remote-synced"), Value::Bool(true)),
            (kw("x"), Value::Double(10.0)),
        ]));
        apply(
            &mut data,
            mod_change(vec![op_set("x", Value::Double(10.5))]),
        );
        assert!(shape_of(&data).get_kw("touched").is_none());

        apply(
            &mut data,
            mod_change(vec![op_set("x", Value::Double(20.0))]),
        );
        let shape = shape_of(&data);
        assert!(touched_has(&shape, "geometry-group"));
        assert!(shape.get_kw("remote-synced").is_none());
    }

    #[test]
    fn mod_obj_text_content_change_marks_text_and_content_groups() {
        let content = |text: &str| {
            Value::map([
                (kw("type"), Value::str("root")),
                (
                    kw("children"),
                    Value::List(vec![Value::map([
                        (kw("type"), Value::str("paragraph-set")),
                        (
                            kw("children"),
                            Value::List(vec![Value::map([
                                (kw("type"), Value::str("paragraph")),
                                (
                                    kw("children"),
                                    Value::List(vec![Value::map([
                                        (kw("type"), Value::str("text")),
                                        (kw("text"), Value::str(text)),
                                    ])]),
                                ),
                            ])]),
                        ),
                    ])]),
                ),
            ])
        };
        let mut data = data_with_shape(Value::map([
            (kw("id"), Value::Uuid(RECT)),
            (kw("type"), kw("text")),
            (kw("shape-ref"), Value::Uuid(GROUP)),
            (kw("content"), content("a")),
        ]));
        apply(&mut data, mod_change(vec![op_set("content", content("b"))]));
        let shape = shape_of(&data);
        assert!(touched_has(&shape, "content-group"));
        assert!(touched_has(&shape, "text-content-text"));
    }

    #[test]
    fn mod_obj_applied_tokens_mark_the_affected_groups() {
        let mut data = data_with_shape(Value::map([
            (kw("id"), Value::Uuid(RECT)),
            (kw("type"), kw("rect")),
            (kw("shape-ref"), Value::Uuid(GROUP)),
            (
                kw("applied-tokens"),
                Value::map([(kw("fill"), Value::str("token-1"))]),
            ),
        ]));
        apply(
            &mut data,
            mod_change(vec![op_set(
                "applied-tokens",
                Value::map([(kw("fill"), Value::str("token-2"))]),
            )]),
        );
        assert!(touched_has(&shape_of(&data), "fill-group"));
    }

    #[test]
    fn mod_obj_rejects_unknown_operations() {
        let mut data = data_with_shape(Value::map([
            (kw("id"), Value::Uuid(RECT)),
            (kw("type"), kw("rect")),
        ]));
        let cause = process_changes_at(
            &mut data,
            &[mod_change(vec![Value::map([(kw("type"), kw("explode"))])])],
            AT,
        )
        .expect_err("unknown operation");
        let data = cause.data().expect("ex-data");
        assert_eq!(
            data.get_kw("code").and_then(Value::as_keyword),
            Some("operation-not-implemented")
        );
    }

    fn frame(id: Uuid, shapes: Vec<Uuid>, parent: Uuid) -> Value {
        Value::map([
            (kw("id"), Value::Uuid(id)),
            (kw("type"), kw("frame")),
            (kw("parent-id"), Value::Uuid(parent)),
            (kw("frame-id"), Value::Uuid(id)),
            (
                kw("shapes"),
                Value::List(shapes.into_iter().map(Value::Uuid).collect()),
            ),
        ])
    }

    fn tree_data() -> Value {
        let mut data = base_data();
        let mut objs = Map::new();
        objs.insert(
            Value::Uuid(ROOT_ID),
            with_shape_defaults(frame(ROOT_ID, vec![GROUP], ROOT_ID)),
        );
        objs.insert(
            Value::Uuid(GROUP),
            with_shape_defaults(frame(GROUP, vec![RECT], ROOT_ID)),
        );
        objs.insert(
            Value::Uuid(RECT),
            with_shape_defaults(Value::map([
                (kw("id"), Value::Uuid(RECT)),
                (kw("type"), kw("rect")),
                (kw("parent-id"), Value::Uuid(GROUP)),
                (kw("frame-id"), Value::Uuid(GROUP)),
            ])),
        );
        set_objects(&mut data, P1, objs);
        data
    }

    fn mov_change(parent: Uuid, shapes: Vec<Uuid>) -> Value {
        Value::map([
            (kw("type"), kw("mov-objects")),
            (kw("page-id"), Value::Uuid(P1)),
            (kw("parent-id"), Value::Uuid(parent)),
            (
                kw("shapes"),
                Value::List(shapes.into_iter().map(Value::Uuid).collect()),
            ),
        ])
    }

    #[test]
    fn mov_objects_reparents_and_refreshes_frame_ids() {
        let mut data = tree_data();
        apply(&mut data, mov_change(ROOT_ID, vec![RECT]));
        let objs = objects(&data, P1);
        assert_eq!(shapes_of(&objs, ROOT_ID), vec![GROUP, RECT]);
        assert_eq!(shapes_of(&objs, GROUP), Vec::<Uuid>::new());
        let Some(shape) = objs.get(&Value::Uuid(RECT)) else {
            panic!("rect");
        };
        assert_eq!(
            shape.get_kw("parent-id").and_then(Value::as_uuid),
            Some(ROOT_ID)
        );
        assert_eq!(
            shape.get_kw("frame-id").and_then(Value::as_uuid),
            Some(ROOT_ID)
        );
    }

    #[test]
    fn mov_objects_honours_index_and_after_shape() {
        let mut data = tree_data();
        apply(&mut data, mov_change(ROOT_ID, vec![RECT]));
        let mut with_index = mov_change(ROOT_ID, vec![RECT]);
        if let Value::Map(map) = &mut with_index {
            map.insert(kw("index"), Value::Integer(0));
        }
        apply(&mut data, with_index);
        assert_eq!(shapes_of(&objects(&data, P1), ROOT_ID), vec![RECT, GROUP]);

        let mut after = mov_change(ROOT_ID, vec![RECT]);
        if let Value::Map(map) = &mut after {
            map.remove(&kw("shapes"));
            map.insert(kw("shapes"), Value::List(vec![Value::Uuid(RECT)]));
            map.insert(kw("after-shape"), Value::Uuid(GROUP));
        }
        apply(&mut data, after);
        assert_eq!(shapes_of(&objects(&data, P1), ROOT_ID), vec![GROUP, RECT]);
    }

    #[test]
    fn mov_objects_refuses_a_cycle() {
        let mut data = tree_data();
        apply(&mut data, mov_change(RECT, vec![GROUP]));
        let objs = objects(&data, P1);
        assert_eq!(shapes_of(&objs, ROOT_ID), vec![GROUP]);
        assert_eq!(shapes_of(&objs, GROUP), vec![RECT]);
    }

    #[test]
    fn mov_objects_refuses_to_restructure_a_component_copy() {
        let mut data = tree_data();
        let mut objs = objects(&data, P1);
        let Some(Value::Map(mut root)) = objs.remove(&Value::Uuid(ROOT_ID)) else {
            panic!("root");
        };
        root.insert(kw("shape-ref"), Value::Uuid(GROUP));
        objs.insert(Value::Uuid(ROOT_ID), Value::Map(root));
        set_objects(&mut data, P1, objs);

        apply(&mut data, mov_change(ROOT_ID, vec![RECT]));
        assert_eq!(shapes_of(&objects(&data, P1), ROOT_ID), vec![GROUP]);

        let mut allowed = mov_change(ROOT_ID, vec![RECT]);
        if let Value::Map(map) = &mut allowed {
            map.insert(kw("allow-altering-copies"), Value::Bool(true));
        }
        apply(&mut data, allowed);
        assert_eq!(shapes_of(&objects(&data, P1), ROOT_ID), vec![GROUP, RECT]);
    }

    #[test]
    fn mov_objects_validates_moved_shapes() {
        let mut data = tree_data();
        let mut objs = objects(&data, P1);
        let Some(Value::Map(mut rect)) = objs.remove(&Value::Uuid(RECT)) else {
            panic!("rect");
        };
        rect.remove(&kw("selrect"));
        objs.insert(Value::Uuid(RECT), Value::Map(rect));
        set_objects(&mut data, P1, objs);

        let change = mov_change(ROOT_ID, vec![RECT]);
        let Err(cause) = process_changes_at(&mut data, std::slice::from_ref(&change), AT) else {
            panic!("shape validation error expected");
        };
        let text = format!("{cause:?}");
        assert!(text.contains("data-validation"), "{text}");
        assert!(text.contains("invalid shape found"), "{text}");
        assert!(text.contains("has no :selrect"), "{text}");
    }

    fn reorder_change(parent: Uuid, shapes: Vec<Uuid>) -> Value {
        Value::map([
            (kw("type"), kw("reorder-children")),
            (kw("page-id"), Value::Uuid(P1)),
            (kw("parent-id"), Value::Uuid(parent)),
            (
                kw("shapes"),
                Value::List(shapes.into_iter().map(Value::Uuid).collect()),
            ),
        ])
    }

    #[test]
    fn reorder_children_sorts_listed_ids_and_keeps_unlisted_first() {
        let mut data = tree_data();
        let mut objs = objects(&data, P1);
        let Some(Value::Map(mut root)) = objs.remove(&Value::Uuid(ROOT_ID)) else {
            panic!("root");
        };
        root.insert(
            kw("shapes"),
            Value::List(vec![
                Value::Uuid(GROUP),
                Value::Uuid(RECT),
                Value::Uuid(COMPONENT),
            ]),
        );
        objs.insert(Value::Uuid(ROOT_ID), Value::Map(root));
        set_objects(&mut data, P1, objs);

        apply(&mut data, reorder_change(ROOT_ID, vec![COMPONENT, GROUP]));
        // RECT is unlisted and therefore keeps its place ahead of the pair.
        assert_eq!(
            shapes_of(&objects(&data, P1), ROOT_ID),
            vec![RECT, COMPONENT, GROUP]
        );
    }

    #[test]
    fn reorder_children_refuses_to_restructure_a_component_copy() {
        let mut data = tree_data();
        let mut objs = objects(&data, P1);
        let Some(Value::Map(mut root)) = objs.remove(&Value::Uuid(ROOT_ID)) else {
            panic!("root");
        };
        root.insert(kw("shape-ref"), Value::Uuid(GROUP));
        root.insert(
            kw("shapes"),
            Value::List(vec![Value::Uuid(GROUP), Value::Uuid(RECT)]),
        );
        objs.insert(Value::Uuid(ROOT_ID), Value::Map(root));
        set_objects(&mut data, P1, objs);

        apply(&mut data, reorder_change(ROOT_ID, vec![RECT, GROUP]));
        assert_eq!(shapes_of(&objects(&data, P1), ROOT_ID), vec![GROUP, RECT]);

        let mut allowed = reorder_change(ROOT_ID, vec![RECT, GROUP]);
        if let Value::Map(map) = &mut allowed {
            map.insert(kw("allow-altering-copies"), Value::Bool(true));
        }
        apply(&mut data, allowed);
        assert_eq!(shapes_of(&objects(&data, P1), ROOT_ID), vec![RECT, GROUP]);
    }

    #[test]
    fn fix_obj_drops_children_missing_from_the_object_map() {
        let missing = Uuid::from_u128(0x9999);
        let mut data = tree_data();
        let mut objs = objects(&data, P1);
        let Some(Value::Map(mut root)) = objs.remove(&Value::Uuid(ROOT_ID)) else {
            panic!("root");
        };
        root.insert(
            kw("shapes"),
            Value::List(vec![Value::Uuid(GROUP), Value::Uuid(missing)]),
        );
        objs.insert(Value::Uuid(ROOT_ID), Value::Map(root));
        set_objects(&mut data, P1, objs);

        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("fix-obj")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("id"), Value::Uuid(ROOT_ID)),
            ]),
        );
        // `missing` has no object entry, so the repair drops it and the list
        // keeps only the ids that resolve.
        assert_eq!(shapes_of(&objects(&data, P1), ROOT_ID), vec![GROUP]);
    }

    #[test]
    fn fix_obj_rejects_an_unknown_repair_code() {
        let mut data = tree_data();
        let cause = process_changes_at(
            &mut data,
            &[Value::map([
                (kw("type"), kw("fix-obj")),
                (kw("page-id"), Value::Uuid(P1)),
                (kw("id"), Value::Uuid(ROOT_ID)),
                (kw("fix"), kw("parents")),
            ])],
            AT,
        )
        .expect_err("unknown fix");
        let data = cause.data().expect("ex-data");
        assert_eq!(
            data.get_kw("code").and_then(Value::as_keyword),
            Some("fix-not-implemented")
        );
        assert_eq!(
            data.get_kw("fix").and_then(Value::as_keyword),
            Some("parents")
        );
    }

    fn component_change(kind: &str) -> Value {
        Value::map([
            (kw("type"), kw(kind)),
            (kw("id"), Value::Uuid(COMPONENT)),
            (kw("name"), Value::str("Button")),
            (kw("path"), Value::str("Components")),
            (kw("main-instance-id"), Value::Uuid(RECT)),
            (kw("main-instance-page"), Value::Uuid(P1)),
        ])
    }

    /// A page whose `RECT` has one child, plus an added component that points
    /// at it.
    fn component_data() -> Value {
        let mut data = base_data();
        let rect = Value::map([
            (kw("id"), Value::Uuid(RECT)),
            (kw("type"), kw("rect")),
            (kw("parent-id"), Value::Uuid(ROOT_ID)),
            (kw("x"), Value::Double(5.0)),
            (kw("y"), Value::Double(6.0)),
            (
                kw("selrect"),
                Value::map([
                    (kw("x"), Value::Double(5.0)),
                    (kw("y"), Value::Double(6.0)),
                    (kw("x1"), Value::Double(5.0)),
                    (kw("y1"), Value::Double(6.0)),
                    (kw("x2"), Value::Double(15.0)),
                    (kw("y2"), Value::Double(16.0)),
                    (kw("width"), Value::Double(10.0)),
                    (kw("height"), Value::Double(10.0)),
                ]),
            ),
            (
                kw("points"),
                Value::List(vec![Value::map([
                    (kw("x"), Value::Double(5.0)),
                    (kw("y"), Value::Double(6.0)),
                ])]),
            ),
            (kw("shapes"), Value::List(vec![Value::Uuid(GROUP)])),
        ]);
        let group = Value::map([
            (kw("id"), Value::Uuid(GROUP)),
            (kw("type"), kw("group")),
            (kw("parent-id"), Value::Uuid(RECT)),
            (kw("shapes"), Value::List(Vec::new())),
        ]);
        let root_shape = Value::map([
            (kw("id"), Value::Uuid(ROOT_ID)),
            (kw("type"), kw("frame")),
            (kw("parent-id"), Value::Uuid(ROOT_ID)),
            (kw("frame-id"), Value::Uuid(ROOT_ID)),
            (kw("shapes"), Value::List(vec![Value::Uuid(RECT)])),
        ]);
        let page = Value::map([
            (kw("id"), Value::Uuid(P1)),
            (kw("name"), Value::str("Page")),
            (
                kw("objects"),
                Value::map([
                    (Value::Uuid(ROOT_ID), root_shape),
                    (Value::Uuid(RECT), rect),
                    (Value::Uuid(GROUP), group),
                ]),
            ),
        ]);
        let Value::Map(root) = &mut data else {
            panic!("data");
        };
        let Some(Value::Map(mut index)) = root.remove(&kw("pages-index")) else {
            panic!("pages-index");
        };
        index.insert(Value::Uuid(P1), page);
        root.insert(kw("pages-index"), Value::Map(index));
        apply(&mut data, component_change("add-component"));
        data
    }

    fn component(data: &Value) -> &Map {
        let Some(Value::Map(components)) = data.get_kw("components") else {
            panic!("components");
        };
        let Some(Value::Map(component)) = components.get(&Value::Uuid(COMPONENT)) else {
            panic!("component");
        };
        component
    }

    #[test]
    fn add_component_stores_identity_and_touches_it() {
        let data = component_data();
        let component = component(&data);
        assert_eq!(component.get_kw("id"), Some(&Value::Uuid(COMPONENT)));
        assert_eq!(
            component.get_kw("name").and_then(Value::as_str),
            Some("Button")
        );
        assert_eq!(
            component.get_kw("path").and_then(Value::as_str),
            Some("Components")
        );
        assert_eq!(
            component.get_kw("main-instance-id"),
            Some(&Value::Uuid(RECT))
        );
        assert_eq!(
            component.get_kw("main-instance-page"),
            Some(&Value::Uuid(P1))
        );
        assert_eq!(component.get_kw("modified-at"), Some(&Value::Instant(AT)));
    }

    #[test]
    fn mod_component_touches_only_structural_changes() {
        let mut data = component_data();
        process_changes_at(
            &mut data,
            &[Value::map([
                (kw("type"), kw("mod-component")),
                (kw("id"), Value::Uuid(COMPONENT)),
                (kw("name"), Value::str("Primary")),
            ])],
            AT + 1,
        )
        .expect("rename");
        assert_eq!(
            component(&data).get_kw("name").and_then(Value::as_str),
            Some("Primary")
        );
        assert_eq!(
            component(&data).get_kw("modified-at"),
            Some(&Value::Instant(AT + 1))
        );

        process_changes_at(
            &mut data,
            &[Value::map([
                (kw("type"), kw("mod-component")),
                (kw("id"), Value::Uuid(COMPONENT)),
                (kw("annotation"), Value::str("note")),
            ])],
            AT + 2,
        )
        .expect("annotate");
        assert_eq!(
            component(&data)
                .get_kw("annotation")
                .and_then(Value::as_str),
            Some("note")
        );
        assert_eq!(
            component(&data).get_kw("modified-at"),
            Some(&Value::Instant(AT + 1))
        );
    }

    #[test]
    fn del_component_keeps_the_moved_subtree_and_restore_clears_it() {
        let mut data = component_data();
        process_changes_at(
            &mut data,
            &[Value::map([
                (kw("type"), kw("del-component")),
                (kw("id"), Value::Uuid(COMPONENT)),
                (
                    kw("delta"),
                    Value::map([
                        (kw("x"), Value::Double(10.0)),
                        (kw("y"), Value::Double(20.0)),
                    ]),
                ),
            ])],
            AT + 3,
        )
        .expect("delete");

        let entry = component(&data);
        assert_eq!(entry.get_kw("deleted"), Some(&Value::Bool(true)));
        assert_eq!(entry.get_kw("modified-at"), Some(&Value::Instant(AT + 3)));
        let Some(Value::Map(objects)) = entry.get_kw("objects") else {
            panic!("component objects");
        };
        assert_eq!(objects.len(), 2);
        let rect = objects.get(&Value::Uuid(RECT)).expect("main instance");
        assert_eq!(rect.get_kw("x"), Some(&Value::Double(15.0)));
        assert_eq!(rect.get_kw("y"), Some(&Value::Double(26.0)));
        let Some(Value::Map(selrect)) = rect.get_kw("selrect") else {
            panic!("selrect");
        };
        assert_eq!(selrect.get_kw("x"), Some(&Value::Double(15.0)));
        assert_eq!(selrect.get_kw("y1"), Some(&Value::Double(26.0)));
        assert!(objects.get(&Value::Uuid(GROUP)).is_some());

        process_changes_at(
            &mut data,
            &[Value::map([
                (kw("type"), kw("restore-component")),
                (kw("id"), Value::Uuid(COMPONENT)),
                (kw("page-id"), Value::Uuid(P1)),
            ])],
            AT + 4,
        )
        .expect("restore");
        let entry = component(&data);
        assert!(entry.get_kw("objects").is_none());
        assert!(entry.get_kw("deleted").is_none());
        assert_eq!(entry.get_kw("modified-at"), Some(&Value::Instant(AT + 4)));
    }

    #[test]
    fn del_component_can_skip_the_undelete_copy_and_purge_removes_it() {
        let mut data = component_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("del-component")),
                (kw("id"), Value::Uuid(COMPONENT)),
                (kw("skip-undelete?"), Value::Bool(true)),
            ]),
        );
        let Some(Value::Map(components)) = data.get_kw("components") else {
            panic!("components");
        };
        assert!(components.get(&Value::Uuid(COMPONENT)).is_none());

        let mut data = component_data();
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("purge-component")),
                (kw("id"), Value::Uuid(COMPONENT)),
            ]),
        );
        assert!(data
            .get_kw("components")
            .and_then(Value::as_map)
            .expect("components")
            .get(&Value::Uuid(COMPONENT))
            .is_none());
    }

    fn matrix_value() -> Value {
        Value::map([
            (kw("a"), Value::Double(1.0)),
            (kw("b"), Value::Double(0.0)),
            (kw("c"), Value::Double(0.0)),
            (kw("d"), Value::Double(1.0)),
            (kw("e"), Value::Double(0.0)),
            (kw("f"), Value::Double(0.0)),
        ])
    }

    fn point_value(x: f64, y: f64) -> Value {
        Value::map([(kw("x"), Value::Double(x)), (kw("y"), Value::Double(y))])
    }

    fn selrect_value(x: f64, y: f64, width: f64, height: f64) -> Value {
        Value::map([
            (kw("x"), Value::Double(x)),
            (kw("y"), Value::Double(y)),
            (kw("width"), Value::Double(width)),
            (kw("height"), Value::Double(height)),
            (kw("x1"), Value::Double(x)),
            (kw("y1"), Value::Double(y)),
            (kw("x2"), Value::Double(x + width)),
            (kw("y2"), Value::Double(y + height)),
        ])
    }

    fn geometry_shape(
        id: Uuid,
        kind: &str,
        parent: Uuid,
        children: Vec<Uuid>,
        rect: (f64, f64, f64, f64),
    ) -> Value {
        let (x, y, width, height) = rect;
        Value::map([
            (kw("id"), Value::Uuid(id)),
            (kw("type"), kw(kind)),
            (kw("name"), Value::str("Shape")),
            (kw("parent-id"), Value::Uuid(parent)),
            (kw("frame-id"), Value::Uuid(parent)),
            (
                kw("shapes"),
                Value::List(children.into_iter().map(Value::Uuid).collect()),
            ),
            (kw("x"), Value::Double(x)),
            (kw("y"), Value::Double(y)),
            (kw("width"), Value::Double(width)),
            (kw("height"), Value::Double(height)),
            (kw("selrect"), selrect_value(x, y, width, height)),
            (
                kw("points"),
                Value::List(vec![
                    point_value(x, y),
                    point_value(x + width, y),
                    point_value(x + width, y + height),
                    point_value(x, y + height),
                ]),
            ),
            (kw("transform"), matrix_value()),
            (kw("transform-inverse"), matrix_value()),
            (kw("rotation"), Value::Double(0.0)),
        ])
    }

    fn reg_change(shapes: Vec<Uuid>) -> Value {
        Value::map([
            (kw("type"), kw("reg-objects")),
            (kw("page-id"), Value::Uuid(P1)),
            (
                kw("shapes"),
                Value::List(shapes.into_iter().map(Value::Uuid).collect()),
            ),
        ])
    }

    fn nested_geometry_data() -> Value {
        let mut data = base_data();
        let mut objs = Map::new();
        objs.insert(Value::Uuid(ROOT_ID), root_shape());
        objs.insert(
            Value::Uuid(RECT),
            geometry_shape(RECT, "rect", INNER, vec![], (10.0, 10.0, 20.0, 20.0)),
        );
        objs.insert(
            Value::Uuid(INNER),
            geometry_shape(INNER, "group", OUTER, vec![RECT], (0.0, 0.0, 1.0, 1.0)),
        );
        objs.insert(
            Value::Uuid(OUTER),
            geometry_shape(OUTER, "group", ROOT_ID, vec![INNER], (0.0, 0.0, 2.0, 2.0)),
        );
        set_objects(&mut data, P1, objs);
        data
    }

    fn object_rect(objects: &Map, id: Uuid) -> Map {
        let Some(shape) = objects.get(&Value::Uuid(id)) else {
            panic!("shape {id}");
        };
        let Some(Value::Map(rect)) = shape.get_kw("selrect") else {
            panic!("selrect {id}");
        };
        rect.clone()
    }

    fn assert_rect(objects: &Map, id: Uuid, expected: (f64, f64, f64, f64)) {
        let rect = object_rect(objects, id);
        for (key, value) in [
            ("x", expected.0),
            ("y", expected.1),
            ("width", expected.2),
            ("height", expected.3),
        ] {
            let actual = rect.get_kw(key).and_then(Value::as_f64).expect(key);
            assert!(
                (actual - value).abs() < 1e-6,
                "{id} {key}: expected {value}, got {actual}"
            );
        }
    }

    #[test]
    fn reg_objects_updates_nested_groups_children_first() {
        let mut data = nested_geometry_data();
        apply(&mut data, reg_change(vec![RECT]));
        let objs = objects(&data, P1);
        assert_rect(&objs, INNER, (10.0, 10.0, 20.0, 20.0));
        assert_rect(&objs, OUTER, (10.0, 10.0, 20.0, 20.0));
        let Some(Value::Map(inner)) = objs.get(&Value::Uuid(INNER)) else {
            panic!("inner");
        };
        assert_eq!(inner.get_kw("x").and_then(Value::as_f64), Some(10.0));
        assert_eq!(inner.get_kw("flip-x"), Some(&Value::Bool(false)));
        assert_eq!(inner.get_kw("flip-y"), Some(&Value::Bool(false)));
    }

    #[test]
    fn reg_objects_validates_regrouped_groups() {
        let mut data = nested_geometry_data();
        let mut objs = objects(&data, P1);
        let Some(Value::Map(mut inner)) = objs.remove(&Value::Uuid(INNER)) else {
            panic!("inner");
        };
        inner.remove(&kw("name"));
        objs.insert(Value::Uuid(INNER), Value::Map(inner));
        set_objects(&mut data, P1, objs);

        let change = reg_change(vec![RECT]);
        let Err(cause) = process_changes_at(&mut data, std::slice::from_ref(&change), AT) else {
            panic!("shape validation error expected");
        };
        let text = format!("{cause:?}");
        assert!(text.contains("data-validation"), "{text}");
        assert!(text.contains("invalid shape found"), "{text}");
        assert!(text.contains("has no :name"), "{text}");
    }

    #[test]
    fn reg_objects_copies_the_first_child_for_masked_groups() {
        let mut data = base_data();
        let mut objs = Map::new();
        objs.insert(Value::Uuid(ROOT_ID), root_shape());
        objs.insert(
            Value::Uuid(RECT),
            geometry_shape(RECT, "rect", MASKED, vec![], (5.0, 6.0, 7.0, 8.0)),
        );
        objs.insert(
            Value::Uuid(OTHER),
            geometry_shape(OTHER, "rect", MASKED, vec![], (100.0, 100.0, 10.0, 10.0)),
        );
        let mut mask = geometry_shape(
            MASKED,
            "group",
            ROOT_ID,
            vec![RECT, OTHER],
            (0.0, 0.0, 1.0, 1.0),
        );
        if let Value::Map(map) = &mut mask {
            map.insert(kw("masked-group"), Value::Bool(true));
        }
        objs.insert(Value::Uuid(MASKED), mask);
        set_objects(&mut data, P1, objs);

        apply(&mut data, reg_change(vec![OTHER]));
        let objs = objects(&data, P1);
        assert_rect(&objs, MASKED, (5.0, 6.0, 7.0, 8.0));
        let Some(Value::Map(group)) = objs.get(&Value::Uuid(MASKED)) else {
            panic!("masked group");
        };
        assert_eq!(group.get_kw("x").and_then(Value::as_f64), Some(5.0));
        assert_eq!(
            group
                .get_kw("points")
                .and_then(Value::items)
                .map(|items| items.len()),
            Some(4)
        );
    }

    #[test]
    fn reg_objects_accepts_component_containers() {
        let mut data = base_data();
        let mut objs = Map::new();
        objs.insert(Value::Uuid(ROOT_ID), root_shape());
        objs.insert(
            Value::Uuid(RECT),
            geometry_shape(RECT, "rect", GROUP, vec![], (4.0, 5.0, 6.0, 7.0)),
        );
        objs.insert(
            Value::Uuid(GROUP),
            geometry_shape(GROUP, "group", ROOT_ID, vec![RECT], (0.0, 0.0, 1.0, 1.0)),
        );
        let mut components = Map::new();
        components.insert(
            Value::Uuid(COMPONENT),
            Value::map([
                (kw("id"), Value::Uuid(COMPONENT)),
                (kw("objects"), Value::Map(objs)),
            ]),
        );
        if let Value::Map(root) = &mut data {
            root.insert(kw("components"), Value::Map(components));
        }

        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("reg-objects")),
                (kw("component-id"), Value::Uuid(COMPONENT)),
                (kw("shapes"), Value::List(vec![Value::Uuid(RECT)])),
            ]),
        );
        let Some(Value::Map(components)) = data.get_kw("components") else {
            panic!("components");
        };
        let Some(Value::Map(component)) = components.get(&Value::Uuid(COMPONENT)) else {
            panic!("component");
        };
        let Some(Value::Map(objects)) = component.get_kw("objects") else {
            panic!("objects");
        };
        assert_rect(objects, GROUP, (4.0, 5.0, 6.0, 7.0));
    }

    #[test]
    fn reg_objects_keeps_empty_groups_and_ignores_missing_targets() {
        let mut data = base_data();
        let mut objs = Map::new();
        objs.insert(Value::Uuid(ROOT_ID), root_shape());
        objs.insert(
            Value::Uuid(GROUP),
            geometry_shape(GROUP, "group", ROOT_ID, vec![], (0.0, 0.0, 9.0, 9.0)),
        );
        set_objects(&mut data, P1, objs);

        apply(&mut data, reg_change(vec![GROUP]));
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("reg-objects")),
                (kw("page-id"), Value::Uuid(P2)),
                (kw("shapes"), Value::List(vec![Value::Uuid(RECT)])),
            ]),
        );
        apply(
            &mut data,
            Value::map([
                (kw("type"), kw("reg-objects")),
                (kw("shapes"), Value::List(vec![Value::Uuid(RECT)])),
            ]),
        );

        assert_rect(&objects(&data, P1), GROUP, (0.0, 0.0, 9.0, 9.0));
        assert!(objects(&data, P2).get(&Value::Uuid(RECT)).is_none());
    }

    #[test]
    fn reg_objects_rebuilds_bool_bounds_from_its_children() {
        let mut data = base_data();
        let mut objs = Map::new();
        objs.insert(Value::Uuid(ROOT_ID), root_shape());
        objs.insert(
            Value::Uuid(RECT),
            geometry_shape(RECT, "rect", BOOLG, vec![], (0.0, 0.0, 10.0, 10.0)),
        );
        objs.insert(
            Value::Uuid(RECT2),
            geometry_shape(RECT2, "rect", BOOLG, vec![], (20.0, 0.0, 10.0, 10.0)),
        );
        let mut boolean = geometry_shape(
            BOOLG,
            "bool",
            ROOT_ID,
            vec![RECT, RECT2],
            (0.0, 0.0, 1.0, 1.0),
        );
        if let Value::Map(map) = &mut boolean {
            map.insert(kw("bool-type"), kw("union"));
            map.insert(
                kw("content"),
                Value::PathData(transit::PathData::from_bytes(Vec::new())),
            );
        }
        objs.insert(Value::Uuid(BOOLG), boolean);
        set_objects(&mut data, P1, objs);

        apply(&mut data, reg_change(vec![RECT]));
        assert_rect(&objects(&data, P1), BOOLG, (0.0, 0.0, 30.0, 10.0));
    }
}
