//! Structural schema checks for decoded file data.
//!
//! `ctf/check-file-data` validates the decoded map against the full malli
//! `schema:data`. This module ports the invariants that do not need the malli
//! registry: required top-level keys, UUID-keyed containers, matching
//! container ids and the basic shape field types. Deeper schema checks stay
//! with the future malli port.

use errors::Cause;
use std::collections::BTreeSet;
use transit::{Map, Value};
use uuid::Uuid;

/// Validate the file data map and return one message per problem found.
#[must_use]
pub fn validate_file_data(data: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    let Some(map) = data.as_map() else {
        errors.push("file data is not a map".to_owned());
        return errors;
    };
    check_pages(map.get_kw("pages"), &mut errors);
    match map.get_kw("pages-index").and_then(Value::as_map) {
        Some(pages) => {
            for (key, page) in pages.iter() {
                check_container("page", key, page, true, &mut errors);
            }
        }
        None => errors.push("pages-index is missing or not a map".to_owned()),
    }
    if let Some(components) = map.get_kw("components") {
        match components.as_map() {
            Some(components) => {
                for (key, component) in components.iter() {
                    check_container("component", key, component, false, &mut errors);
                }
            }
            None => errors.push("components is not a map".to_owned()),
        }
    }
    check_colors(map.get_kw("colors"), &mut errors);
    check_typographies(map.get_kw("typographies"), &mut errors);
    check_options(map.get_kw("options"), &mut errors);
    check_plugin_data("plugin-data", map.get_kw("plugin-data"), &mut errors);
    check_tokens_lib(map.get_kw("tokens-lib"), &mut errors);
    check_tokens_status(map.get_kw("tokens-status"), &mut errors);
    if let Some(source) = map.get_kw("tokens-source") {
        if source.as_uuid().is_none() {
            errors.push("tokens-source is not a uuid".to_owned());
        }
    }
    errors
}

/// Validate `ctf/schema:file-metadata` and return one message per problem.
///
/// The schema is open: unknown keys stay allowed. Every field is optional,
/// but when present it must have the declared type.
#[must_use]
pub fn validate_file_metadata(metadata: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    let Some(map) = metadata.as_map() else {
        errors.push("file metadata is not a map".to_owned());
        return errors;
    };
    if let Some(value) = metadata_value(map, "storage-ref-id") {
        if value.as_uuid().is_none() {
            errors.push("file metadata :storage-ref-id is not a uuid".to_owned());
        }
    }
    for key in ["generated-by", "referer"] {
        if let Some(value) = metadata_value(map, key) {
            if value.as_str().is_none() {
                errors.push(format!("file metadata :{key} is not a string"));
            }
        }
    }
    errors
}

/// Validate one decoded shape against the `cts/schema:shape` invariants.
///
/// The change schemas embed full shapes (`add-obj :obj`), while the file data
/// check reaches the same rules through a page or component container. This
/// entry point skips the container part and reports problems with the shape
/// id as the label.
#[must_use]
pub fn validate_shape(shape: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    let Some(map) = shape.as_map() else {
        errors.push("shape is not a map".to_owned());
        return errors;
    };
    match map.get_kw("id").and_then(Value::as_uuid) {
        Some(id) => check_shape_fields(id, map, &mut errors),
        None => errors.push("shape has no uuid :id".to_owned()),
    }
    errors
}

fn metadata_value<'a>(map: &'a Map, key: &str) -> Option<&'a Value> {
    map.get(&Value::kw(key))
        .or_else(|| map.get(&Value::str(key)))
}

/// `:assertion/:data-validation`, hint `invalid file data`.
#[must_use]
pub fn schema_invalid(file_id: Uuid, errors: Vec<String>) -> Cause {
    let details: Vec<Value> = errors.into_iter().map(Value::str).collect();
    let details = Value::vector(details);
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("assertion")),
        (Value::kw("code"), Value::kw("data-validation")),
        (Value::kw("hint"), Value::str("invalid file data")),
        (Value::kw("file-id"), Value::Uuid(file_id)),
        (Value::kw("details"), details),
    ]))
}

fn check_pages(pages: Option<&Value>, errors: &mut Vec<String>) {
    let Some(pages) = pages else {
        errors.push("pages is missing".to_owned());
        return;
    };
    let Some(items) = pages.items() else {
        errors.push("pages is not a vector".to_owned());
        return;
    };
    for item in items {
        if item.as_uuid().is_none() {
            errors.push("pages contains a non-uuid entry".to_owned());
        }
    }
}

fn check_container(
    kind: &str,
    key: &Value,
    value: &Value,
    needs_objects: bool,
    errors: &mut Vec<String>,
) {
    let Some(id) = key.as_uuid() else {
        errors.push(format!("{kind} key is not a uuid"));
        return;
    };
    let Some(container) = value.as_map() else {
        errors.push(format!("{kind} {id} is not a map"));
        return;
    };
    match container.get_kw("id").and_then(Value::as_uuid) {
        Some(value_id) if value_id == id => {}
        Some(_) => errors.push(format!("{kind} {id} has a different :id")),
        None => errors.push(format!("{kind} {id} has no uuid :id")),
    }
    if container.get_kw("name").and_then(Value::as_str).is_none() {
        errors.push(format!("{kind} {id} has no string :name"));
    }
    let label = format!("{kind} {id}");
    check_optional_string(container, "path", &label, errors);
    check_optional_instant(container, "modified-at", &label, errors);
    check_plugin_data(
        &format!("{label} :plugin-data"),
        container.get_kw("plugin-data"),
        errors,
    );
    if let Some(kind_value) = container.get_kw("type") {
        match kind_value.as_keyword() {
            Some("page" | "component") => {}
            Some(other) => errors.push(format!("{kind} {id} has unknown :type {other}")),
            None => errors.push(format!("{kind} {id} :type is not a keyword")),
        }
    }
    match container.get_kw("objects") {
        Some(objects) => match objects.as_map() {
            Some(objects) => {
                for (shape_key, shape) in objects.iter() {
                    check_shape(kind, id, shape_key, shape, errors);
                }
            }
            None => errors.push(format!("{kind} {id} :objects is not a map")),
        },
        None if needs_objects => errors.push(format!("{kind} {id} has no :objects")),
        None => {}
    }
    if kind == "page" {
        check_page_fields(id, container, errors);
    } else if kind == "component" {
        check_component_fields(id, container, errors);
    }
}

/// `cty/schema:component`: the component container requires a path and the
/// main instance references, and may carry variant metadata.
fn check_component_fields(id: Uuid, component: &Map, errors: &mut Vec<String>) {
    let label = format!("component {id}");
    match component.get_kw("path") {
        Some(path) if path.as_str().is_some() => {}
        Some(_) => errors.push(format!("{label} :path is not a string")),
        None => errors.push(format!("{label} has no :path")),
    }
    for key in ["main-instance-id", "main-instance-page"] {
        match component.get_kw(key) {
            Some(value) if value.as_uuid().is_some() => {}
            Some(_) => errors.push(format!("{label} :{key} is not a uuid")),
            None => errors.push(format!("{label} has no :{key}")),
        }
    }
    check_uuid(&label, component, "variant-id", errors);
    if let Some(properties) = component.get_kw("variant-properties") {
        let Some(items) = properties.items() else {
            errors.push(format!("{label} :variant-properties is not a vector"));
            return;
        };
        for (index, property) in items.into_iter().enumerate() {
            let property_label = format!("{label} :variant-properties[{index}]");
            let Some(property) = property.as_map() else {
                errors.push(format!("{property_label} is not a map"));
                continue;
            };
            for key in ["name", "value"] {
                match property.get_kw(key) {
                    Some(value) => match value.as_str() {
                        Some(value) if value.chars().count() <= 60 => {}
                        Some(_) => {
                            errors.push(format!("{property_label} :{key} is longer than 60"));
                        }
                        None => errors.push(format!("{property_label} :{key} is not a string")),
                    },
                    None => errors.push(format!("{property_label} has no :{key}")),
                }
            }
        }
    }
}

fn check_shape(kind: &str, container: Uuid, key: &Value, shape: &Value, errors: &mut Vec<String>) {
    let Some(id) = key.as_uuid() else {
        errors.push(format!("{kind} {container} has a non-uuid shape key"));
        return;
    };
    let Some(shape) = shape.as_map() else {
        errors.push(format!("shape {id} is not a map"));
        return;
    };
    match shape.get_kw("id").and_then(Value::as_uuid) {
        Some(value_id) if value_id == id => {}
        Some(_) => errors.push(format!("shape {id} has a different :id")),
        None => errors.push(format!("shape {id} has no uuid :id")),
    }
    check_shape_fields(id, shape, errors);
}

fn check_shape_fields(id: Uuid, shape: &transit::Map, errors: &mut Vec<String>) {
    let kind = shape.get_kw("type").and_then(Value::as_keyword);
    let nilable_geometry = matches!(kind, Some("bool" | "path"));
    for key in ["x", "y", "width", "height"] {
        match shape.get_kw(key) {
            Some(value) if value.is_nil() && nilable_geometry => {}
            Some(value) if safe_number(value) => {}
            Some(_) => errors.push(format!("shape {id} :{key} is not a safe number")),
            None => errors.push(format!("shape {id} has no :{key}")),
        }
    }
    match shape.get_kw("rotation") {
        Some(value) if value.is_nil() => {}
        Some(value) if safe_number(value) => {}
        Some(_) => errors.push(format!("shape {id} :rotation is not a safe number")),
        None => {}
    }
    match shape.get_kw("name") {
        Some(name) if name.as_str().is_some() => {}
        Some(_) => errors.push(format!("shape {id} :name is not a string")),
        None => errors.push(format!("shape {id} has no :name")),
    }
    match shape.get_kw("type") {
        Some(value) => match value.as_keyword() {
            Some(name) if SHAPE_TYPES.contains(&name) => {}
            Some(name) => errors.push(format!("shape {id} has unknown :type {name}")),
            None => errors.push(format!("shape {id} :type is not a keyword")),
        },
        None => errors.push(format!("shape {id} has no :type")),
    }
    check_shape_refs(id, shape, errors);
    check_shape_touched(id, shape, errors);
    for key in ["parent-id", "frame-id"] {
        match shape.get_kw(key) {
            Some(value) if value.as_uuid().is_some() => {}
            Some(_) => errors.push(format!("shape {id} :{key} is not a uuid")),
            None => errors.push(format!("shape {id} has no :{key}")),
        }
    }
    if let Some(shapes) = shape.get_kw("shapes") {
        match shapes.items() {
            Some(items) => {
                for item in items {
                    if item.as_uuid().is_none() {
                        errors.push(format!("shape {id} :shapes has a non-uuid entry"));
                    }
                }
            }
            None => errors.push(format!("shape {id} :shapes is not a collection")),
        }
    }
    if let Some(fills) = shape.get_kw("fills") {
        check_paint_list(&format!("shape {id} :fills"), fills, Paint::Fill, errors);
    }
    if let Some(strokes) = shape.get_kw("strokes") {
        check_paint_list(
            &format!("shape {id} :strokes"),
            strokes,
            Paint::Stroke,
            errors,
        );
    }
    if let Some(shadows) = shape.get_kw("shadow") {
        check_paint_list(
            &format!("shape {id} :shadow"),
            shadows,
            Paint::Shadow,
            errors,
        );
    }
    match shape.get_kw("selrect") {
        Some(selrect) => check_rect(id, "selrect", selrect, errors),
        None => errors.push(format!("shape {id} has no :selrect")),
    }
    match shape.get_kw("points") {
        Some(points) => match points.items() {
            Some(items) => {
                for item in items {
                    check_point(id, item, errors);
                }
            }
            None => errors.push(format!("shape {id} :points is not a collection")),
        },
        None => errors.push(format!("shape {id} has no :points")),
    }
    for field in ["transform", "transform-inverse"] {
        match shape.get_kw(field) {
            Some(matrix) => check_matrix(id, field, matrix, errors),
            None => errors.push(format!("shape {id} has no :{field}")),
        }
    }
    check_shape_generic(id, shape, errors);
    check_shape_scalars(id, shape, errors);
    check_shape_specific(id, shape, errors);
}

fn check_shape_scalars(id: Uuid, shape: &transit::Map, errors: &mut Vec<String>) {
    let label = format!("shape {id}");
    for key in [
        "hidden",
        "blocked",
        "locked",
        "masked-group",
        "proportion-lock",
    ] {
        check_bool(&label, shape, key, errors);
    }
    for key in ["flip-x", "flip-y"] {
        check_optional_bool(&label, shape, key, errors);
    }
    check_one_of(&label, shape, "blend-mode", &BLEND_MODES, errors);
    check_one_of(
        &label,
        shape,
        "constraints-h",
        &HORIZONTAL_CONSTRAINTS,
        errors,
    );
    check_one_of(
        &label,
        shape,
        "constraints-v",
        &VERTICAL_CONSTRAINTS,
        errors,
    );
    check_one_of(&label, shape, "layout-item-h-sizing", &ITEM_SIZINGS, errors);
    check_one_of(&label, shape, "layout-item-v-sizing", &ITEM_SIZINGS, errors);
    check_one_of(
        &label,
        shape,
        "layout-item-align-self",
        &ITEM_ALIGN_SELF,
        errors,
    );
    check_safe_number(&label, shape, "opacity", errors);
    for key in ["r1", "r2", "r3", "r4", "stroke-width"] {
        check_non_negative_safe(&label, shape, key, errors);
    }
    if let Some(blur) = shape.get_kw("blur") {
        check_blur(id, blur, errors);
    }
}

fn check_shape_specific(id: Uuid, shape: &transit::Map, errors: &mut Vec<String>) {
    match shape.get_kw("type").and_then(Value::as_keyword) {
        Some("text") => check_text(id, shape, errors),
        Some("path") => check_path(id, "path", shape, errors),
        Some("bool") => {
            require_shapes(id, "bool", shape, errors);
            let label = format!("bool shape {id}");
            if shape.get_kw("bool-type").is_none() {
                errors.push(format!("{label} has no :bool-type"));
            }
            check_one_of(&label, shape, "bool-type", &BOOL_TYPES, errors);
            check_path(id, "bool", shape, errors);
        }
        Some("group") => require_shapes(id, "group", shape, errors),
        Some("frame") => {
            require_shapes(id, "frame", shape, errors);
            let label = format!("shape {id}");
            for key in ["hide-fill-on-export", "show-content", "use-for-thumbnail"] {
                check_bool(&label, shape, key, errors);
            }
            check_uuid(&label, shape, "variant-id", errors);
            check_optional_string(shape, "variant-name", &label, errors);
            check_optional_string(shape, "variant-error", &label, errors);
            check_optional_bool(&label, shape, "is-variant-container", errors);
        }
        Some("rect" | "circle") => check_radii(id, shape, errors),
        Some("image") => check_image_metadata(id, shape, errors),
        Some("svg-raw") => check_svg_raw(id, shape, errors),
        _ => {}
    }
}

fn check_shape_refs(id: Uuid, shape: &transit::Map, errors: &mut Vec<String>) {
    for key in ["component-id", "component-file", "shape-ref"] {
        if let Some(value) = shape.get_kw(key) {
            if !value.is_nil() && value.as_uuid().is_none() {
                errors.push(format!("shape {id} :{key} is not a uuid"));
            }
        }
    }
    if let Some(value) = shape.get_kw("page-id") {
        if value.as_uuid().is_none() {
            errors.push(format!("shape {id} :page-id is not a uuid"));
        }
    }
}

fn check_shape_touched(id: Uuid, shape: &transit::Map, errors: &mut Vec<String>) {
    if let Some(value) = shape.get_kw("touched") {
        if !value.is_nil() {
            match value {
                Value::Set(items) | Value::OrderedSet(items) => {
                    if items.iter().any(|item| item.as_keyword().is_none()) {
                        errors.push(format!("shape {id} :touched has a non-keyword entry"));
                    }
                }
                _ => errors.push(format!("shape {id} :touched is not a set")),
            }
        }
    }
}

/// `:shapes` is required on group, frame and bool shapes.
fn require_shapes(id: Uuid, kind: &str, shape: &transit::Map, errors: &mut Vec<String>) {
    if shape.get_kw("shapes").is_none() {
        errors.push(format!("{kind} shape {id} has no :shapes"));
    }
}

/// `schema:rect-attrs` / `schema:circle-attrs`: legacy corner radii.
fn check_radii(id: Uuid, shape: &transit::Map, errors: &mut Vec<String>) {
    let label = format!("shape {id}");
    check_safe_number(&label, shape, "rx", errors);
    check_safe_number(&label, shape, "ry", errors);
}

/// `schema:image-attrs`: the stored image metadata.
fn check_image_metadata(id: Uuid, shape: &transit::Map, errors: &mut Vec<String>) {
    let Some(value) = shape.get_kw("metadata") else {
        errors.push(format!("image shape {id} has no :metadata"));
        return;
    };
    let Some(metadata) = value.as_map() else {
        errors.push(format!("image shape {id} :metadata is not a map"));
        return;
    };
    for key in ["width", "height"] {
        if metadata.get_kw(key).and_then(Value::as_i64).is_none() {
            errors.push(format!("image shape {id} :metadata has no integer :{key}"));
        }
    }
    if let Some(mtype) = metadata.get_kw("mtype") {
        if !mtype.is_nil() && mtype.as_str().is_none() {
            errors.push(format!("image shape {id} :metadata :mtype is not a string"));
        }
    }
    if metadata.get_kw("id").and_then(Value::as_uuid).is_none() {
        errors.push(format!("image shape {id} :metadata has no uuid :id"));
    }
}

/// `schema:svg-raw-attrs`: `:content` is either the parsed element or a
/// bare text node.
fn check_svg_raw(id: Uuid, shape: &transit::Map, errors: &mut Vec<String>) {
    if let Some(content) = shape.get_kw("content") {
        if content.as_map().is_none() && content.as_str().is_none() {
            errors.push(format!(
                "svg-raw shape {id} :content is neither a map nor a string"
            ));
        }
    }
}

/// `::grc/rect`: the four corners plus x/y/width/height are safe numbers.
fn check_rect(shape: Uuid, field: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(map) = value.as_map() else {
        errors.push(format!("shape {shape} :{field} is not a map"));
        return;
    };
    for key in ["x", "y", "width", "height", "x1", "y1", "x2", "y2"] {
        match map.get_kw(key) {
            Some(value) if safe_number(value) => {}
            Some(_) => errors.push(format!(
                "shape {shape} :{field} :{key} is not a safe number"
            )),
            None => errors.push(format!("shape {shape} :{field} has no :{key}")),
        }
    }
}

fn check_point(shape: Uuid, value: &Value, errors: &mut Vec<String>) {
    if value.as_map().is_none() {
        errors.push(format!("shape {shape} :points has a non-map entry"));
        return;
    }
    check_point_at(&format!("shape {shape} :points entry"), value, errors);
}

/// `::gpt/point`: x and y are required safe numbers.
fn check_point_at(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(map) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    for key in ["x", "y"] {
        match map.get_kw(key) {
            Some(value) if safe_number(value) => {}
            Some(_) => errors.push(format!("{label} :{key} is not a safe number")),
            None => errors.push(format!("{label} has no :{key}")),
        }
    }
}

/// `ctp/schema:page`: the page fields that live outside `:objects`.
fn check_page_fields(id: Uuid, page: &Map, errors: &mut Vec<String>) {
    if let Some(value) = page.get_kw("index") {
        if !matches!(value, Value::Integer(_)) {
            errors.push(format!("page {id} :index is not an integer"));
        }
    }
    for key in ["background", "pixel-grid-color"] {
        if let Some(value) = page.get_kw(key) {
            match value.as_str() {
                Some(hex) if hex_color(hex) => {}
                _ => errors.push(format!("page {id} :{key} is not a hex color")),
            }
        }
    }
    if let Some(value) = page.get_kw("pixel-grid-opacity") {
        if !safe_number(value) {
            errors.push(format!(
                "page {id} :pixel-grid-opacity is not a safe number"
            ));
        }
    }
    if let Some(value) = page.get_kw("background-token") {
        if !value.is_nil() {
            match value.as_str() {
                Some(name) if valid_token_name(name) => {}
                _ => errors.push(format!("page {id} :background-token is not a token name")),
            }
        }
    }
    check_page_flows(id, page.get_kw("flows"), errors);
    check_page_guides(id, page.get_kw("guides"), errors);
    check_comment_thread_positions(id, page.get_kw("comment-thread-positions"), errors);
    check_default_grids(id, page.get_kw("default-grids"), errors);
}

/// `ctp/schema:flows`.
fn check_page_flows(id: Uuid, value: Option<&Value>, errors: &mut Vec<String>) {
    let Some(value) = value else {
        return;
    };
    let Some(flows) = value.as_map() else {
        errors.push(format!("page {id} :flows is not a map"));
        return;
    };
    for (key, flow) in flows.iter() {
        if key.as_uuid().is_none() {
            errors.push(format!("page {id} :flows has a non-uuid key"));
            continue;
        }
        let Some(flow) = flow.as_map() else {
            errors.push(format!("page {id} :flows entry is not a map"));
            continue;
        };
        if flow.get_kw("id").and_then(Value::as_uuid).is_none() {
            errors.push(format!("page {id} :flows entry has no uuid :id"));
        }
        if flow.get_kw("name").and_then(Value::as_str).is_none() {
            errors.push(format!("page {id} :flows entry has no string :name"));
        }
        if flow
            .get_kw("starting-frame")
            .and_then(Value::as_uuid)
            .is_none()
        {
            errors.push(format!(
                "page {id} :flows entry has no uuid :starting-frame"
            ));
        }
    }
}

/// `ctp/schema:guides`.
fn check_page_guides(id: Uuid, value: Option<&Value>, errors: &mut Vec<String>) {
    let Some(value) = value else {
        return;
    };
    let Some(guides) = value.as_map() else {
        errors.push(format!("page {id} :guides is not a map"));
        return;
    };
    for (key, guide) in guides.iter() {
        if key.as_uuid().is_none() {
            errors.push(format!("page {id} :guides has a non-uuid key"));
            continue;
        }
        let Some(guide) = guide.as_map() else {
            errors.push(format!("page {id} :guides entry is not a map"));
            continue;
        };
        if guide.get_kw("id").and_then(Value::as_uuid).is_none() {
            errors.push(format!("page {id} :guides entry has no uuid :id"));
        }
        match guide.get_kw("axis").and_then(Value::as_keyword) {
            Some("x" | "y") => {}
            _ => errors.push(format!("page {id} :guides entry :axis is not x or y")),
        }
        match guide.get_kw("position") {
            Some(value) if safe_number(value) => {}
            Some(_) => errors.push(format!(
                "page {id} :guides entry :position is not a safe number"
            )),
            None => errors.push(format!("page {id} :guides entry has no :position")),
        }
        if let Some(frame) = guide.get_kw("frame-id") {
            if !frame.is_nil() && frame.as_uuid().is_none() {
                errors.push(format!("page {id} :guides entry :frame-id is not a uuid"));
            }
        }
        if let Some(color) = guide.get_kw("color") {
            if !color.is_nil() && color.as_str().is_none_or(|hex| !hex_color(hex)) {
                errors.push(format!("page {id} :guides entry :color is not a hex color"));
            }
        }
    }
}

/// `ctp/schema:comment-thread-position`.
fn check_comment_thread_positions(id: Uuid, value: Option<&Value>, errors: &mut Vec<String>) {
    let Some(value) = value else {
        return;
    };
    let Some(positions) = value.as_map() else {
        errors.push(format!("page {id} :comment-thread-positions is not a map"));
        return;
    };
    for (key, entry) in positions.iter() {
        if key.as_uuid().is_none() {
            errors.push(format!(
                "page {id} :comment-thread-positions has a non-uuid key"
            ));
            continue;
        }
        let Some(entry) = entry.as_map() else {
            errors.push(format!(
                "page {id} :comment-thread-positions entry is not a map"
            ));
            continue;
        };
        if entry.get_kw("frame-id").and_then(Value::as_uuid).is_none() {
            errors.push(format!(
                "page {id} :comment-thread-positions entry has no uuid :frame-id"
            ));
        }
        match entry.get_kw("position") {
            Some(position) => check_point_at("comment thread position", position, errors),
            None => errors.push(format!(
                "page {id} :comment-thread-positions entry has no :position"
            )),
        }
    }
}

/// `ctg/schema:default-grids`: the per-page square, row and column defaults.
fn check_default_grids(id: Uuid, value: Option<&Value>, errors: &mut Vec<String>) {
    let Some(value) = value else {
        return;
    };
    let Some(grids) = value.as_map() else {
        errors.push(format!("page {id} :default-grids is not a map"));
        return;
    };
    for key in ["square", "row", "column"] {
        let Some(params) = grids.get_kw(key) else {
            continue;
        };
        let label = format!("page {id} :default-grids :{key}");
        let Some(params) = params.as_map() else {
            errors.push(format!("{label} is not a map"));
            continue;
        };
        match params.get_kw("color") {
            Some(color) => check_grid_color(&format!("{label} :color"), color, errors),
            None => errors.push(format!("{label} has no :color")),
        }
        if key == "square" {
            check_optional_safe_number(&label, params, "size", errors);
            check_min(&label, params, "size", 0.01, errors);
        } else {
            check_one_of(&label, params, "type", &GRID_ALIGNMENTS, errors);
            check_optional_safe_number(&label, params, "size", errors);
            check_min(&label, params, "size", 1.0, errors);
            for key in ["margin", "item-length", "gutter"] {
                check_optional_safe_number(&label, params, key, errors);
            }
        }
    }
}

/// `::gmt/matrix`: a-f are required numbers.
fn check_matrix(shape: Uuid, field: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(map) = value.as_map() else {
        errors.push(format!("shape {shape} :{field} is not a map"));
        return;
    };
    for key in ["a", "b", "c", "d", "e", "f"] {
        match map.get_kw(key) {
            Some(value) if safe_number(value) => {}
            Some(_) => errors.push(format!(
                "shape {shape} :{field} :{key} is not a safe number"
            )),
            None => errors.push(format!("shape {shape} :{field} has no :{key}")),
        }
    }
}

/// `schema:blur`: an id, the `layer-blur` type, a non-negative value and a
/// hidden flag.
fn check_blur(shape: Uuid, value: &Value, errors: &mut Vec<String>) {
    let label = format!("shape {shape} :blur");
    let Some(map) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    match map.get_kw("id").and_then(Value::as_uuid) {
        Some(_) => {}
        None => errors.push(format!("{label} has no uuid :id")),
    }
    check_one_of(&label, map, "type", &["layer-blur"], errors);
    check_non_negative_safe(&label, map, "value", errors);
    check_bool(&label, map, "hidden", errors);
}

#[derive(Clone, Copy)]
enum Paint {
    Fill,
    Stroke,
    Shadow,
}

const FILL_KEYS: [&str; 6] = [
    "fill-color-ref-file",
    "fill-color-ref-id",
    "fill-opacity",
    "fill-color",
    "fill-color-gradient",
    "fill-image",
];

const STROKE_KEYS: [&str; 18] = [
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

const GRADIENT_KEYS: [&str; 7] = [
    "type", "start-x", "start-y", "end-x", "end-y", "width", "stops",
];

const IMAGE_KEYS: [&str; 7] = [
    "width",
    "height",
    "mtype",
    "id",
    "name",
    "keep-aspect-ratio",
    "transform",
];

const STROKE_STYLES: [&str; 4] = ["solid", "dotted", "dashed", "mixed"];
const STROKE_ALIGNMENTS: [&str; 3] = ["center", "inner", "outer"];
const STROKE_CAPS: [&str; 7] = [
    "round",
    "square",
    "line-arrow",
    "triangle-arrow",
    "square-marker",
    "circle-marker",
    "diamond-marker",
];
const GRADIENT_TYPES: [&str; 2] = ["linear", "radial"];
const SHADOW_STYLES: [&str; 2] = ["drop-shadow", "inner-shadow"];

fn check_paint_list(label: &str, value: &Value, paint: Paint, errors: &mut Vec<String>) {
    let Some(items) = value.items() else {
        errors.push(format!("{label} is not a collection"));
        return;
    };
    for (index, item) in items.iter().enumerate() {
        let Some(map) = item.as_map() else {
            errors.push(format!("{label} has a non-map entry"));
            continue;
        };
        let label = format!("{label}[{index}]");
        match paint {
            Paint::Fill => check_fill(&label, map, errors),
            Paint::Stroke => check_stroke(&label, map, errors),
            Paint::Shadow => check_shadow(&label, map, errors),
        }
    }
}

/// `schema:fill`: closed attrs with exactly one color source.
fn check_fill(label: &str, fill: &transit::Map, errors: &mut Vec<String>) {
    check_closed(label, fill, &FILL_KEYS, errors);
    check_uuid(label, fill, "fill-color-ref-file", errors);
    check_uuid(label, fill, "fill-color-ref-id", errors);
    check_unit(label, fill, "fill-opacity", errors);
    check_hex(label, fill, "fill-color", errors);
    if let Some(gradient) = fill.get_kw("fill-color-gradient") {
        check_gradient(&format!("{label} :fill-color-gradient"), gradient, errors);
    }
    if let Some(image) = fill.get_kw("fill-image") {
        check_image(&format!("{label} :fill-image"), image, errors);
    }
    check_one_kind(
        label,
        fill,
        &["fill-color", "fill-color-gradient", "fill-image"],
        errors,
    );
}

/// `schema:stroke`: closed attrs, style/width/cap enums, one color source.
fn check_stroke(label: &str, stroke: &transit::Map, errors: &mut Vec<String>) {
    check_closed(label, stroke, &STROKE_KEYS, errors);
    check_uuid(label, stroke, "stroke-color-ref-file", errors);
    check_uuid(label, stroke, "stroke-color-ref-id", errors);
    check_safe_number(label, stroke, "stroke-opacity", errors);
    check_one_of(label, stroke, "stroke-style", &STROKE_STYLES, errors);
    check_non_negative_safe(label, stroke, "stroke-width", errors);
    for key in [
        "stroke-width-top",
        "stroke-width-right",
        "stroke-width-bottom",
        "stroke-width-left",
    ] {
        check_non_negative_safe(label, stroke, key, errors);
    }
    check_safe_number(label, stroke, "stroke-dash", errors);
    check_safe_number(label, stroke, "stroke-gap", errors);
    check_one_of(
        label,
        stroke,
        "stroke-alignment",
        &STROKE_ALIGNMENTS,
        errors,
    );
    check_cap(label, stroke, "stroke-cap-start", errors);
    check_cap(label, stroke, "stroke-cap-end", errors);
    check_hex(label, stroke, "stroke-color", errors);
    if let Some(gradient) = stroke.get_kw("stroke-color-gradient") {
        check_gradient(&format!("{label} :stroke-color-gradient"), gradient, errors);
    }
    if let Some(image) = stroke.get_kw("stroke-image") {
        check_image(&format!("{label} :stroke-image"), image, errors);
    }
    check_bool(label, stroke, "hidden", errors);
    check_one_kind(
        label,
        stroke,
        &["stroke-color", "stroke-color-gradient", "stroke-image"],
        errors,
    );
}

/// `schema:gradient`: closed map with numeric geometry and color stops.
fn check_gradient(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(gradient) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    check_closed(label, gradient, &GRADIENT_KEYS, errors);
    check_one_of(label, gradient, "type", &GRADIENT_TYPES, errors);
    for key in ["start-x", "start-y", "end-x", "end-y", "width"] {
        check_safe_number(label, gradient, key, errors);
    }
    match gradient.get_kw("stops").and_then(Value::items) {
        Some(items) if !items.is_empty() => {
            for (index, item) in items.iter().enumerate() {
                check_gradient_stop(&format!("{label} :stops[{index}]"), item, errors);
            }
        }
        Some(_) => errors.push(format!("{label} :stops is empty")),
        None => errors.push(format!("{label} has no vector :stops")),
    }
}

fn check_gradient_stop(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(stop) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    check_closed(label, stop, &["color", "opacity", "offset"], errors);
    check_hex(label, stop, "color", errors);
    check_unit(label, stop, "opacity", errors);
    check_unit(label, stop, "offset", errors);
    if stop.get_kw("offset").is_none() {
        errors.push(format!("{label} has no :offset"));
    }
}

/// `schema:image`: closed map with media metadata and an optional transform.
fn check_image(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(image) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    check_closed(label, image, &IMAGE_KEYS, errors);
    for key in ["width", "height"] {
        match image.get_kw(key) {
            Some(value) if value.as_i64().is_some_and(|size| size >= 0) => {}
            Some(_) => errors.push(format!("{label} :{key} is not a non-negative integer")),
            None => errors.push(format!("{label} has no :{key}")),
        }
    }
    if image.get_kw("mtype").and_then(Value::as_str).is_none() {
        errors.push(format!("{label} has no string :mtype"));
    }
    match image.get_kw("id").and_then(Value::as_uuid) {
        Some(_) => {}
        None => errors.push(format!("{label} has no uuid :id")),
    }
    if let Some(name) = image.get_kw("name") {
        if name.as_str().is_none() {
            errors.push(format!("{label} :name is not a string"));
        }
    }
    check_bool(label, image, "keep-aspect-ratio", errors);
    if let Some(transform) = image.get_kw("transform") {
        let Some(transform) = transform.as_map() else {
            errors.push(format!("{label} :transform is not a map"));
            return;
        };
        check_closed(
            &format!("{label} :transform"),
            transform,
            &["x", "y", "width", "height"],
            errors,
        );
        for key in ["x", "y", "width", "height"] {
            check_number(&format!("{label} :transform"), transform, key, errors);
        }
    }
}

/// `schema:shadow`: closed map with a style and a plain color.
fn check_shadow(label: &str, shadow: &transit::Map, errors: &mut Vec<String>) {
    if let Some(id) = shadow.get_kw("id") {
        if !id.is_nil() && id.as_uuid().is_none() {
            errors.push(format!("{label} :id is not a uuid"));
        }
    }
    for key in [
        "style", "offset-x", "offset-y", "blur", "spread", "hidden", "color",
    ] {
        require_key(label, shadow, key, errors);
    }
    check_one_of(label, shadow, "style", &SHADOW_STYLES, errors);
    for key in ["offset-x", "offset-y", "spread"] {
        check_safe_number(label, shadow, key, errors);
    }
    check_non_negative_safe(label, shadow, "blur", errors);
    check_bool(label, shadow, "hidden", errors);
    match shadow.get_kw("color") {
        Some(color) => check_shadow_color(&format!("{label} :color"), color, errors),
        None => errors.push(format!("{label} has no :color")),
    }
}

fn check_shadow_color(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(color) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    check_closed(
        label,
        color,
        &["opacity", "ref-id", "ref-file", "color"],
        errors,
    );
    check_unit(label, color, "opacity", errors);
    check_uuid(label, color, "ref-id", errors);
    check_uuid(label, color, "ref-file", errors);
    match color.get_kw("color") {
        Some(_) => check_hex(label, color, "color", errors),
        None => errors.push(format!("{label} has no :color")),
    }
}

/// Report map keys that fall outside `allowed` (malli `:closed true`).
pub fn check_closed(label: &str, map: &transit::Map, allowed: &[&str], errors: &mut Vec<String>) {
    for key in map.keys() {
        let Some(name) = key.as_keyword().or_else(|| key.as_str()) else {
            continue;
        };
        if !allowed.contains(&name) {
            errors.push(format!("{label} has unknown key :{name}"));
        }
    }
}

fn check_uuid(label: &str, map: &transit::Map, key: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !value.is_nil() && value.as_uuid().is_none() {
            errors.push(format!("{label} :{key} is not a uuid"));
        }
    }
}

fn check_number(label: &str, map: &transit::Map, key: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !matches!(value, Value::Integer(_)) && value.as_f64().is_none() {
            errors.push(format!("{label} :{key} is not a number"));
        }
    }
}

/// `::sm/safe-number`: a finite number in the signed 32-bit range.
fn safe_number(value: &Value) -> bool {
    const MAX_SAFE_NUMBER: u64 = 2_147_483_647;
    match value {
        Value::Integer(number) => number.unsigned_abs() <= MAX_SAFE_NUMBER,
        other => other
            .as_f64()
            .is_some_and(|number| number.is_finite() && number.abs() <= 2_147_483_647.0),
    }
}

fn check_safe_number(label: &str, map: &transit::Map, key: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !safe_number(value) {
            errors.push(format!("{label} :{key} is not a safe number"));
        }
    }
}

fn check_optional_safe_number(
    label: &str,
    map: &transit::Map,
    key: &str,
    errors: &mut Vec<String>,
) {
    match map.get_kw(key) {
        Some(value) if value.is_nil() || safe_number(value) => {}
        Some(_) => errors.push(format!("{label} :{key} is not a safe number")),
        None => {}
    }
}

fn safe_int(value: &Value) -> bool {
    matches!(value, Value::Integer(number) if number.unsigned_abs() <= 2_147_483_647)
}

fn check_safe_int(label: &str, map: &transit::Map, key: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !safe_int(value) {
            errors.push(format!("{label} :{key} is not a safe integer"));
        }
    }
}

/// `::sm/non-negative-safe-number`: a safe number at or above zero.
fn non_negative_safe_number(value: &Value) -> bool {
    let non_negative = match value {
        Value::Integer(number) => *number >= 0,
        other => other.as_f64().is_some_and(|number| number >= 0.0),
    };
    non_negative && safe_number(value)
}

fn check_non_negative_safe(label: &str, map: &transit::Map, key: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !non_negative_safe_number(value) {
            errors.push(format!("{label} :{key} is not a non-negative safe number"));
        }
    }
}

fn check_unit(label: &str, map: &transit::Map, key: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !unit_number(value) {
            errors.push(format!("{label} :{key} is not between 0 and 1"));
        }
    }
}

fn check_hex(label: &str, map: &transit::Map, key: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !value.as_str().is_some_and(hex_color) {
            errors.push(format!("{label} :{key} is not a hex color"));
        }
    }
}

fn check_bool(label: &str, map: &transit::Map, key: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !matches!(value, Value::Bool(_)) {
            errors.push(format!("{label} :{key} is not a boolean"));
        }
    }
}

fn check_optional_bool(label: &str, map: &transit::Map, key: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !value.is_nil() && !matches!(value, Value::Bool(_)) {
            errors.push(format!("{label} :{key} is not a boolean"));
        }
    }
}

fn check_one_of(
    label: &str,
    map: &transit::Map,
    key: &str,
    values: &[&str],
    errors: &mut Vec<String>,
) {
    if let Some(value) = map.get_kw(key) {
        match value.as_keyword() {
            Some(name) if values.contains(&name) => {}
            Some(name) => errors.push(format!("{label} :{key} has unknown value :{name}")),
            None => errors.push(format!("{label} :{key} is not a keyword")),
        }
    }
}

fn check_cap(label: &str, map: &transit::Map, key: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if value.is_nil() {
            return;
        }
        match value.as_keyword() {
            Some(name) if STROKE_CAPS.contains(&name) => {}
            Some(name) => errors.push(format!("{label} :{key} has unknown cap :{name}")),
            None => errors.push(format!("{label} :{key} is not a keyword")),
        }
    }
}

fn check_one_kind(label: &str, map: &transit::Map, keys: &[&str], errors: &mut Vec<String>) {
    let kinds = keys.iter().filter(|key| map.get_kw(key).is_some()).count();
    if kinds != 1 {
        let names: Vec<String> = keys.iter().map(|key| format!(":{key}")).collect();
        errors.push(format!("{label} needs exactly one of {}", names.join("/")));
    }
}

const GRID_TYPES: [&str; 3] = ["column", "row", "square"];
const GRID_ALIGNMENTS: [&str; 4] = ["stretch", "left", "center", "right"];
const EXPORT_TYPES: [&str; 5] = ["png", "jpeg", "webp", "svg", "pdf"];
const EVENT_TYPES: [&str; 6] = [
    "click",
    "mouse-press",
    "mouse-over",
    "mouse-enter",
    "mouse-leave",
    "after-delay",
];
const ACTION_TYPES: [&str; 6] = [
    "navigate",
    "open-overlay",
    "toggle-overlay",
    "close-overlay",
    "prev-screen",
    "open-url",
];
const OVERLAY_POSITIONS: [&str; 8] = [
    "manual",
    "center",
    "top-left",
    "top-right",
    "top-center",
    "bottom-left",
    "bottom-right",
    "bottom-center",
];
const ANIMATION_TYPES: [&str; 3] = ["dissolve", "slide", "push"];
const EASING_TYPES: [&str; 5] = ["linear", "ease", "ease-in", "ease-out", "ease-in-out"];
const DIRECTION_TYPES: [&str; 4] = ["right", "left", "up", "down"];
const WAY_TYPES: [&str; 2] = ["in", "out"];
const GROW_TYPES: [&str; 3] = ["auto-width", "auto-height", "fixed"];
const SHAPE_TYPES: [&str; 9] = [
    "frame", "group", "bool", "rect", "path", "text", "circle", "svg-raw", "image",
];
const BLEND_MODES: [&str; 16] = [
    "normal",
    "darken",
    "multiply",
    "color-burn",
    "lighten",
    "screen",
    "color-dodge",
    "overlay",
    "soft-light",
    "hard-light",
    "difference",
    "exclusion",
    "hue",
    "saturation",
    "color",
    "luminosity",
];
const HORIZONTAL_CONSTRAINTS: [&str; 5] = ["left", "right", "leftright", "center", "scale"];
const VERTICAL_CONSTRAINTS: [&str; 5] = ["top", "bottom", "topbottom", "center", "scale"];
const ITEM_SIZINGS: [&str; 3] = ["fill", "fix", "auto"];
const ITEM_ALIGN_SELF: [&str; 4] = ["start", "end", "center", "stretch"];
const BOOL_TYPES: [&str; 4] = ["union", "difference", "exclude", "intersection"];

/// The remaining generic shape attrs: booleans, grids, exports,
/// interactions, background blur and applied tokens.
fn check_shape_generic(id: Uuid, shape: &transit::Map, errors: &mut Vec<String>) {
    let label = format!("shape {id}");
    for key in [
        "component-root",
        "main-instance",
        "remote-synced",
        "collapsed",
        "fixed-scroll",
        "hide-in-viewer",
    ] {
        check_bool(&label, shape, key, errors);
    }
    for key in ["svg-attrs", "svg-defs", "svg-transform", "svg-viewbox"] {
        if let Some(value) = shape.get_kw(key) {
            if value.as_map().is_none() {
                errors.push(format!("{label} :{key} is not a map"));
            }
        }
    }
    check_safe_number(&label, shape, "proportion", errors);
    check_one_of(&label, shape, "grow-type", &GROW_TYPES, errors);
    check_item_list(&label, shape, "grids", Item::Grid, errors);
    check_item_list(&label, shape, "exports", Item::Export, errors);
    check_item_list(&label, shape, "interactions", Item::Interaction, errors);
    if let Some(blur) = shape.get_kw("background-blur") {
        check_background_blur(&format!("{label} :background-blur"), blur, errors);
    }
    if let Some(tokens) = shape.get_kw("applied-tokens") {
        check_applied_tokens(&format!("{label} :applied-tokens"), tokens, errors);
    }
    check_plugin_data(
        &format!("{label} :plugin-data"),
        shape.get_kw("plugin-data"),
        errors,
    );
    check_layout_attrs(id, shape, errors);
}

#[derive(Clone, Copy)]
enum Item {
    Grid,
    Export,
    Interaction,
}

fn check_item_list(
    label: &str,
    shape: &transit::Map,
    key: &str,
    item: Item,
    errors: &mut Vec<String>,
) {
    let Some(values) = shape.get_kw(key) else {
        return;
    };
    let Some(items) = values.items() else {
        errors.push(format!("{label} :{key} is not a collection"));
        return;
    };
    for (index, value) in items.iter().enumerate() {
        let label = format!("{label} :{key}[{index}]");
        match item {
            Item::Grid => check_grid(&label, value, errors),
            Item::Export => check_export(&label, value, errors),
            Item::Interaction => check_interaction(&label, value, errors),
        }
    }
}

/// `schema:grid`: a display flag plus column/row/square params.
fn check_grid(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(grid) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    check_one_of(label, grid, "type", &GRID_TYPES, errors);
    check_bool(label, grid, "display", errors);
    let Some(params) = grid.get_kw("params").and_then(Value::as_map) else {
        errors.push(format!("{label} has no map :params"));
        return;
    };
    let params_label = format!("{label} :params");
    match params.get_kw("color") {
        Some(color) => check_grid_color(&format!("{params_label} :color"), color, errors),
        None => errors.push(format!("{params_label} has no :color")),
    }
    let square = grid.get_kw("type").and_then(Value::as_keyword) == Some("square");
    if square {
        check_optional_safe_number(&params_label, params, "size", errors);
        check_min(&params_label, params, "size", 0.01, errors);
        return;
    }
    check_one_of(&params_label, params, "type", &GRID_ALIGNMENTS, errors);
    check_optional_safe_number(&params_label, params, "size", errors);
    check_min(&params_label, params, "size", 1.0, errors);
    for key in ["margin", "item-length", "gutter"] {
        check_optional_safe_number(&params_label, params, key, errors);
    }
}

fn check_grid_color(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(color) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    check_hex(label, color, "color", errors);
    check_safe_number(label, color, "opacity", errors);
    if color.get_kw("color").is_none() {
        errors.push(format!("{label} has no :color"));
    }
    if color.get_kw("opacity").is_none() {
        errors.push(format!("{label} has no :opacity"));
    }
}

/// `schema:export`: type, positive scale and suffix.
fn check_export(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(export) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    check_one_of(label, export, "type", &EXPORT_TYPES, errors);
    match export.get_kw("scale") {
        Some(scale) if positive_number(scale) && safe_number(scale) => {}
        Some(_) => errors.push(format!("{label} :scale is not a positive safe number")),
        None => errors.push(format!("{label} has no :scale")),
    }
    if export.get_kw("suffix").and_then(Value::as_str).is_none() {
        errors.push(format!("{label} has no string :suffix"));
    }
}

/// `schema:interaction`: generic attrs, action/event enums and an
/// optional animation.
fn check_interaction(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(interaction) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    require_key(label, interaction, "action-type", errors);
    require_key(label, interaction, "event-type", errors);
    check_one_of(label, interaction, "action-type", &ACTION_TYPES, errors);
    check_one_of(label, interaction, "event-type", &EVENT_TYPES, errors);
    check_uuid(label, interaction, "destination", errors);
    check_uuid(label, interaction, "position-relative-to", errors);
    check_one_of(
        label,
        interaction,
        "overlay-pos-type",
        &OVERLAY_POSITIONS,
        errors,
    );
    if let Some(position) = interaction.get_kw("overlay-position") {
        check_point_at(&format!("{label} :overlay-position"), position, errors);
    }
    for key in [
        "preserve-scroll",
        "close-click-outside",
        "background-overlay",
    ] {
        check_bool(label, interaction, key, errors);
    }
    if let Some(url) = interaction.get_kw("url") {
        if url.as_str().is_none() {
            errors.push(format!("{label} :url is not a string"));
        }
    }
    if interaction
        .get_kw("action-type")
        .and_then(Value::as_keyword)
        == Some("open-url")
    {
        require_key(label, interaction, "url", errors);
    }
    if let Some(animation) = interaction.get_kw("animation") {
        check_animation(&format!("{label} :animation"), animation, errors);
    }
}

fn check_animation(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(animation) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    require_key(label, animation, "animation-type", errors);
    check_one_of(label, animation, "animation-type", &ANIMATION_TYPES, errors);
    require_key(label, animation, "easing", errors);
    check_one_of(label, animation, "easing", &EASING_TYPES, errors);
    check_one_of(label, animation, "way", &WAY_TYPES, errors);
    check_one_of(label, animation, "direction", &DIRECTION_TYPES, errors);
    check_safe_int(label, animation, "duration", errors);
    if animation.get_kw("duration").is_none() {
        errors.push(format!("{label} has no :duration"));
    }
    check_bool(label, animation, "offset-effect", errors);
    match animation
        .get_kw("animation-type")
        .and_then(Value::as_keyword)
    {
        Some("slide") => {
            for key in ["way", "direction", "offset-effect"] {
                require_key(label, animation, key, errors);
            }
        }
        Some("push") => require_key(label, animation, "direction", errors),
        _ => {}
    }
}

fn require_key(label: &str, map: &transit::Map, key: &str, errors: &mut Vec<String>) {
    if map.get_kw(key).is_none() {
        errors.push(format!("{label} has no :{key}"));
    }
}

/// `schema:background-blur`: a fixed type with a non-negative value.
fn check_background_blur(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(blur) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    match blur.get_kw("id").and_then(Value::as_uuid) {
        Some(_) => {}
        None => errors.push(format!("{label} has no uuid :id")),
    }
    check_one_of(label, blur, "type", &["background-blur"], errors);
    for key in ["value", "hidden"] {
        require_key(label, blur, key, errors);
    }
    check_non_negative_safe(label, blur, "value", errors);
    check_bool(label, blur, "hidden", errors);
}

/// `schema:applied-tokens`: keyword keys with token names or nil.
fn check_applied_tokens(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(tokens) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    for (key, token) in tokens.iter() {
        let Some(name) = key.as_keyword() else {
            errors.push(format!("{label} has a non-keyword key"));
            continue;
        };
        if token.is_nil() {
            continue;
        }
        match token.as_str() {
            Some(token_name) if valid_token_name(token_name) => {}
            Some(token_name) => errors.push(format!(
                "{label} :{name} has invalid token name {token_name}"
            )),
            None => errors.push(format!("{label} :{name} is not a string")),
        }
    }
}

const LAYOUT_TYPES: [&str; 2] = ["flex", "grid"];
const FLEX_DIRECTIONS: [&str; 4] = ["row", "row-reverse", "column", "column-reverse"];
const GAP_TYPES: [&str; 2] = ["simple", "multiple"];
const WRAP_TYPES: [&str; 2] = ["wrap", "nowrap"];
const JUSTIFY_CONTENT: [&str; 7] = [
    "start",
    "center",
    "end",
    "space-between",
    "space-around",
    "space-evenly",
    "stretch",
];
const ALIGN_CONTENT: [&str; 7] = [
    "start",
    "end",
    "center",
    "space-between",
    "space-around",
    "space-evenly",
    "stretch",
];
const ALIGN_ITEMS: [&str; 4] = ["start", "end", "center", "stretch"];
const GRID_DIRECTIONS: [&str; 2] = ["row", "column"];
const GRID_TRACK_TYPES: [&str; 4] = ["percent", "flex", "auto", "fixed"];
const GRID_POSITIONS: [&str; 3] = ["auto", "manual", "area"];
const GRID_SELF: [&str; 5] = ["auto", "start", "center", "end", "stretch"];

/// `schema:layout-attrs` and `schema:layout-child-attrs`.
fn check_layout_attrs(id: Uuid, shape: &transit::Map, errors: &mut Vec<String>) {
    let label = format!("shape {id}");
    check_one_of(&label, shape, "layout", &LAYOUT_TYPES, errors);
    check_one_of(&label, shape, "layout-flex-dir", &FLEX_DIRECTIONS, errors);
    check_one_of(&label, shape, "layout-gap-type", &GAP_TYPES, errors);
    check_one_of(&label, shape, "layout-wrap-type", &WRAP_TYPES, errors);
    check_one_of(&label, shape, "layout-padding-type", &GAP_TYPES, errors);
    check_one_of(
        &label,
        shape,
        "layout-justify-content",
        &JUSTIFY_CONTENT,
        errors,
    );
    check_one_of(&label, shape, "layout-justify-items", &ALIGN_ITEMS, errors);
    check_one_of(
        &label,
        shape,
        "layout-align-content",
        &ALIGN_CONTENT,
        errors,
    );
    check_one_of(&label, shape, "layout-align-items", &ALIGN_ITEMS, errors);
    check_one_of(&label, shape, "layout-grid-dir", &GRID_DIRECTIONS, errors);
    if let Some(gap) = shape.get_kw("layout-gap") {
        check_layout_gap(&format!("{label} :layout-gap"), gap, errors);
    }
    if let Some(padding) = shape.get_kw("layout-padding") {
        check_layout_box(
            &format!("{label} :layout-padding"),
            padding,
            "p",
            true,
            false,
            errors,
        );
    }
    if let Some(margin) = shape.get_kw("layout-item-margin") {
        check_layout_box(
            &format!("{label} :layout-item-margin"),
            margin,
            "m",
            false,
            true,
            errors,
        );
    }
    check_one_of(&label, shape, "layout-item-margin-type", &GAP_TYPES, errors);
    for key in [
        "layout-item-max-h",
        "layout-item-min-h",
        "layout-item-max-w",
        "layout-item-min-w",
    ] {
        check_non_negative_safe(&label, shape, key, errors);
    }
    check_bool(&label, shape, "layout-item-absolute", errors);
    check_safe_number(&label, shape, "layout-item-z-index", errors);
    if let Some(tracks) = shape.get_kw("layout-grid-rows") {
        check_grid_tracks(&format!("{label} :layout-grid-rows"), tracks, errors);
    }
    if let Some(tracks) = shape.get_kw("layout-grid-columns") {
        check_grid_tracks(&format!("{label} :layout-grid-columns"), tracks, errors);
    }
    if let Some(cells) = shape.get_kw("layout-grid-cells") {
        check_grid_cells(&format!("{label} :layout-grid-cells"), cells, errors);
    }
}

fn check_layout_gap(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(gap) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    for key in ["row-gap", "column-gap"] {
        check_non_negative_safe(label, gap, key, errors);
    }
}

fn check_layout_box(
    label: &str,
    value: &Value,
    prefix: &str,
    required: bool,
    signed: bool,
    errors: &mut Vec<String>,
) {
    let Some(map) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    for index in 1..=4 {
        let key = format!("{prefix}{index}");
        if map.get_kw(&key).is_none() {
            if required {
                errors.push(format!("{label} has no :{key}"));
            }
            continue;
        }
        if signed {
            check_safe_number(label, map, &key, errors);
        } else {
            check_non_negative_safe(label, map, &key, errors);
        }
    }
}

fn check_grid_tracks(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(items) = value.items() else {
        errors.push(format!("{label} is not a collection"));
        return;
    };
    for (index, item) in items.iter().enumerate() {
        let item_label = format!("{label}[{index}]");
        let Some(track) = item.as_map() else {
            errors.push(format!("{item_label} is not a map"));
            continue;
        };
        check_one_of(&item_label, track, "type", &GRID_TRACK_TYPES, errors);
        if let Some(size) = track.get_kw("value") {
            if !size.is_nil() {
                check_non_negative_safe(&item_label, track, "value", errors);
            }
        }
    }
}

fn check_grid_cells(label: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(cells) = value.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    for (key, cell) in cells.iter() {
        let Some(id) = key.as_uuid() else {
            errors.push(format!("{label} has a non-uuid key"));
            continue;
        };
        let cell_label = format!("{label} {id}");
        let Some(cell) = cell.as_map() else {
            errors.push(format!("{cell_label} is not a map"));
            continue;
        };
        match cell.get_kw("id").and_then(Value::as_uuid) {
            Some(value_id) if value_id == id => {}
            Some(_) => errors.push(format!("{cell_label} has a different :id")),
            None => errors.push(format!("{cell_label} has no uuid :id")),
        }
        if let Some(name) = cell.get_kw("area-name") {
            if name.as_str().is_none() {
                errors.push(format!("{cell_label} :area-name is not a string"));
            }
        }
        for key in ["row", "row-span", "column", "column-span"] {
            if cell.get_kw(key).and_then(Value::as_i64).is_none() {
                errors.push(format!("{cell_label} has no integer :{key}"));
            }
        }
        check_one_of(&cell_label, cell, "position", &GRID_POSITIONS, errors);
        check_one_of(&cell_label, cell, "align-self", &GRID_SELF, errors);
        check_one_of(&cell_label, cell, "justify-self", &GRID_SELF, errors);
        match cell.get_kw("shapes") {
            Some(shapes) => match shapes.items() {
                Some(items) => {
                    for shape in items {
                        if shape.as_uuid().is_none() {
                            errors.push(format!("{cell_label} :shapes has a non-uuid entry"));
                        }
                    }
                }
                None => errors.push(format!("{cell_label} :shapes is not a collection")),
            },
            None => errors.push(format!("{cell_label} has no :shapes")),
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn check_min(label: &str, map: &transit::Map, key: &str, min: f64, errors: &mut Vec<String>) {
    match map.get_kw(key) {
        Some(value) if value.is_nil() => {}
        Some(value) => {
            let number = match value {
                Value::Integer(number) => Some(*number as f64),
                other => other.as_f64(),
            };
            if number.is_none_or(|number| number < min) {
                errors.push(format!("{label} :{key} is below {min}"));
            }
        }
        None => {}
    }
}

fn positive_number(value: &Value) -> bool {
    match value {
        Value::Integer(number) => *number > 0,
        other => other.as_f64().is_some_and(|number| number > 0.0),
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

/// `schema:text-attrs`: the paragraph tree and the optional position data.
fn check_text(shape: Uuid, value: &transit::Map, errors: &mut Vec<String>) {
    if let Some(content) = value.get_kw("content") {
        if !content.is_nil() {
            check_text_content(shape, content, errors);
        }
    }
    if let Some(position) = value.get_kw("position-data") {
        if !position.is_nil() {
            check_position_data(shape, position, errors);
        }
    }
}

fn check_text_content(shape: Uuid, value: &Value, errors: &mut Vec<String>) {
    let Some(root) = value.as_map() else {
        errors.push(format!("text shape {shape} :content is not a map"));
        return;
    };
    check_text_type(shape, root, "root", errors);
    check_optional_text_key(shape, root, errors);
    let Some(sets) = root.get_kw("children").and_then(Value::items) else {
        errors.push(format!(
            "text shape {shape} :content :children is not a collection"
        ));
        return;
    };
    if sets.is_empty() {
        errors.push(format!("text shape {shape} :content :children is empty"));
    }
    for set in sets {
        let Some(set) = set.as_map() else {
            errors.push(format!(
                "text shape {shape} :content has a non-map paragraph set"
            ));
            continue;
        };
        check_text_type(shape, set, "paragraph-set", errors);
        check_optional_text_key(shape, set, errors);
        let Some(paragraphs) = set.get_kw("children").and_then(Value::items) else {
            errors.push(format!(
                "text shape {shape} paragraph set has no :children collection"
            ));
            continue;
        };
        if paragraphs.is_empty() {
            errors.push(format!(
                "text shape {shape} paragraph set :children is empty"
            ));
        }
        for paragraph in paragraphs {
            let Some(paragraph) = paragraph.as_map() else {
                errors.push(format!(
                    "text shape {shape} paragraph set has a non-map paragraph"
                ));
                continue;
            };
            check_text_type(shape, paragraph, "paragraph", errors);
            check_optional_text_key(shape, paragraph, errors);
            check_text_attrs(shape, paragraph, errors);
            let Some(leaves) = paragraph.get_kw("children").and_then(Value::items) else {
                errors.push(format!(
                    "text shape {shape} paragraph has no :children collection"
                ));
                continue;
            };
            if leaves.is_empty() {
                errors.push(format!("text shape {shape} paragraph :children is empty"));
            }
            for leaf in leaves {
                let Some(leaf) = leaf.as_map() else {
                    errors.push(format!(
                        "text shape {shape} paragraph has a non-map text node"
                    ));
                    continue;
                };
                check_optional_text_key(shape, leaf, errors);
                check_text_attrs(shape, leaf, errors);
                if leaf.get_kw("text").and_then(Value::as_str).is_none() {
                    errors.push(format!(
                        "text shape {shape} text node :text is not a string"
                    ));
                }
            }
        }
    }
}

fn check_text_type(shape: Uuid, node: &transit::Map, expected: &str, errors: &mut Vec<String>) {
    match node.get_kw("type").and_then(Value::as_str) {
        Some(kind) if kind == expected => {}
        Some(kind) => errors.push(format!(
            "text shape {shape} node :type is {kind}, expected {expected}"
        )),
        None => errors.push(format!("text shape {shape} node :type is not {expected}")),
    }
}

fn check_optional_text_key(shape: Uuid, node: &transit::Map, errors: &mut Vec<String>) {
    if let Some(key) = node.get_kw("key") {
        if key.as_str().is_none() {
            errors.push(format!("text shape {shape} node :key is not a string"));
        }
    }
}

fn check_text_attrs(shape: Uuid, node: &transit::Map, errors: &mut Vec<String>) {
    for key in [
        "font-family",
        "font-size",
        "font-style",
        "font-weight",
        "direction",
        "text-decoration",
        "text-transform",
    ] {
        if let Some(value) = node.get_kw(key) {
            if !value.is_nil() && value.as_str().is_none() {
                errors.push(format!("text shape {shape} node :{key} is not a string"));
            }
        }
    }
    for key in ["typography-ref-id", "typography-ref-file"] {
        if let Some(value) = node.get_kw(key) {
            if !value.is_nil() && value.as_uuid().is_none() {
                errors.push(format!("text shape {shape} node :{key} is not a uuid"));
            }
        }
    }
    if let Some(fills) = node.get_kw("fills") {
        check_maybe_paints(shape, "text", fills, errors);
    }
}

fn check_position_data(shape: Uuid, value: &Value, errors: &mut Vec<String>) {
    let Some(items) = value.items() else {
        errors.push(format!(
            "text shape {shape} :position-data is not a collection"
        ));
        return;
    };
    for item in items {
        let Some(item) = item.as_map() else {
            errors.push(format!(
                "text shape {shape} :position-data has a non-map entry"
            ));
            continue;
        };
        for key in ["x", "y", "width", "height"] {
            match item.get_kw(key) {
                Some(value) if safe_number(value) => {}
                Some(_) => errors.push(format!(
                    "text shape {shape} :position-data :{key} is not a safe number"
                )),
                None => errors.push(format!("text shape {shape} :position-data has no :{key}")),
            }
        }
        match item.get_kw("fills") {
            Some(fills) => check_maybe_paints(shape, "position-data", fills, errors),
            None => errors.push(format!("text shape {shape} :position-data has no :fills")),
        }
        if let Some(rtl) = item.get_kw("rtl") {
            if !matches!(rtl, Value::Bool(_)) {
                errors.push(format!(
                    "text shape {shape} :position-data :rtl is not a boolean"
                ));
            }
        }
        for key in [
            "text",
            "font-family",
            "font-size",
            "font-style",
            "font-weight",
            "text-decoration",
            "text-transform",
        ] {
            if let Some(value) = item.get_kw(key) {
                if !value.is_nil() && value.as_str().is_none() {
                    errors.push(format!(
                        "text shape {shape} :position-data :{key} is not a string"
                    ));
                }
            }
        }
    }
}

fn check_maybe_paints(shape: Uuid, field: &str, value: &Value, errors: &mut Vec<String>) {
    if value.is_nil() {
        return;
    }
    match value.items() {
        Some(items) => {
            for (index, item) in items.iter().enumerate() {
                match item.as_map() {
                    Some(fill) => {
                        check_fill(
                            &format!("text shape {shape} :{field} :fills[{index}]"),
                            fill,
                            errors,
                        );
                    }
                    None => errors.push(format!(
                        "text shape {shape} :{field} :fills has a non-map entry"
                    )),
                }
            }
        }
        None => errors.push(format!(
            "text shape {shape} :{field} :fills is not a collection"
        )),
    }
}

/// `schema:path-attrs`: `:content` is the packed path segment blob.
fn check_path(shape: Uuid, kind: &str, value: &transit::Map, errors: &mut Vec<String>) {
    match value.get_kw("content") {
        Some(Value::PathData(_)) => {}
        Some(other) if other.is_nil() => {
            errors.push(format!("{kind} shape {shape} :content is nil"));
        }
        Some(_) => errors.push(format!("{kind} shape {shape} :content is not path data")),
        None => errors.push(format!("{kind} shape {shape} has no :content")),
    }
}

/// `schema:colors`: UUID-keyed library colors with exactly one color kind.
fn check_colors(colors: Option<&Value>, errors: &mut Vec<String>) {
    let Some(colors) = colors else {
        return;
    };
    let Some(colors) = colors.as_map() else {
        errors.push("colors is not a map".to_owned());
        return;
    };
    for (key, color) in colors.iter() {
        let Some(id) = key.as_uuid() else {
            errors.push("colors contains a non-uuid key".to_owned());
            continue;
        };
        let Some(color) = color.as_map() else {
            errors.push(format!("color {id} is not a map"));
            continue;
        };
        match color.get_kw("id").and_then(Value::as_uuid) {
            Some(value_id) if value_id == id => {}
            Some(_) => errors.push(format!("color {id} has a different :id")),
            None => errors.push(format!("color {id} has no uuid :id")),
        }
        if color.get_kw("name").and_then(Value::as_str).is_none() {
            errors.push(format!("color {id} has no string :name"));
        }
        if let Some(path) = color.get_kw("path") {
            if path.as_str().is_none() {
                errors.push(format!("color {id} :path is not a string"));
            }
        }
        if let Some(opacity) = color.get_kw("opacity") {
            if !unit_number(opacity) {
                errors.push(format!("color {id} :opacity is not between 0 and 1"));
            }
        }
        let kinds = ["color", "gradient", "image"]
            .iter()
            .filter(|kind| color.get_kw(kind).is_some())
            .count();
        if kinds != 1 {
            errors.push(format!(
                "color {id} needs exactly one of :color/:gradient/:image"
            ));
        }
        if let Some(plain) = color.get_kw("color") {
            if !plain.as_str().is_some_and(hex_color) {
                errors.push(format!("color {id} :color is not a hex color"));
            }
        }
        if let Some(gradient) = color.get_kw("gradient") {
            check_gradient(&format!("color {id} :gradient"), gradient, errors);
        }
        if let Some(image) = color.get_kw("image") {
            check_image(&format!("color {id} :image"), image, errors);
        }
        let label = format!("color {id}");
        check_closed(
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
        check_optional_instant(color, "modified-at", &label, errors);
        check_plugin_data(
            &format!("{label} :plugin-data"),
            color.get_kw("plugin-data"),
            errors,
        );
    }
}

/// `schema:typographies`: every required field is a string and the id
/// matches its key.
fn check_typographies(typographies: Option<&Value>, errors: &mut Vec<String>) {
    const FIELDS: [&str; 10] = [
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
    ];
    let Some(typographies) = typographies else {
        return;
    };
    let Some(typographies) = typographies.as_map() else {
        errors.push("typographies is not a map".to_owned());
        return;
    };
    for (key, typography) in typographies.iter() {
        let Some(id) = key.as_uuid() else {
            errors.push("typographies contains a non-uuid key".to_owned());
            continue;
        };
        let Some(typography) = typography.as_map() else {
            errors.push(format!("typography {id} is not a map"));
            continue;
        };
        match typography.get_kw("id").and_then(Value::as_uuid) {
            Some(value_id) if value_id == id => {}
            Some(_) => errors.push(format!("typography {id} has a different :id")),
            None => errors.push(format!("typography {id} has no uuid :id")),
        }
        for field in FIELDS {
            if typography.get_kw(field).and_then(Value::as_str).is_none() {
                errors.push(format!("typography {id} has no string :{field}"));
            }
        }
        if let Some(path) = typography.get_kw("path") {
            if !path.is_nil() && path.as_str().is_none() {
                errors.push(format!("typography {id} :path is not a string"));
            }
        }
        let label = format!("typography {id}");
        check_optional_instant(typography, "modified-at", &label, errors);
        check_plugin_data(
            &format!("{label} :plugin-data"),
            typography.get_kw("plugin-data"),
            errors,
        );
    }
}

/// `schema:options`: only the two known optional fields.
fn check_options(options: Option<&Value>, errors: &mut Vec<String>) {
    let Some(options) = options else {
        return;
    };
    let Some(options) = options.as_map() else {
        errors.push("options is not a map".to_owned());
        return;
    };
    if let Some(value) = options.get_kw("components-v2") {
        if !matches!(value, Value::Bool(_)) {
            errors.push("options :components-v2 is not a boolean".to_owned());
        }
    }
    if let Some(value) = options.get_kw("base-font-size") {
        if value.as_str().is_none() {
            errors.push("options :base-font-size is not a string".to_owned());
        }
    }
}

/// `schema:plugin-data`: keyword plugin ids to string-to-string maps.
fn check_plugin_data(label: &str, plugin_data: Option<&Value>, errors: &mut Vec<String>) {
    let Some(plugin_data) = plugin_data else {
        return;
    };
    let Some(plugin_data) = plugin_data.as_map() else {
        errors.push(format!("{label} is not a map"));
        return;
    };
    for (key, value) in plugin_data.iter() {
        let Some(plugin) = key.as_keyword() else {
            errors.push(format!("{label} contains a non-keyword key"));
            continue;
        };
        let Some(entries) = value.as_map() else {
            errors.push(format!("{label} :{plugin} is not a map"));
            continue;
        };
        for (entry_key, entry_value) in entries.iter() {
            if entry_key.as_str().is_none() {
                errors.push(format!("{label} :{plugin} contains a non-string key"));
            }
            if entry_value.as_str().is_none() {
                errors.push(format!("{label} :{plugin} contains a non-string value"));
            }
        }
    }
}

/// `ctob/schema:tokens-lib`: the tagged `[sets themes active-themes]`
/// triplet, or the plain map form some files carry.
fn check_tokens_lib(value: Option<&Value>, errors: &mut Vec<String>) {
    let Some(value) = value else {
        return;
    };
    if value.is_nil() {
        return;
    }
    let rep = match value {
        Value::Tagged { tag, rep } if tag.starts_with("penpot/tokens-lib") => rep.as_ref(),
        Value::Tagged { tag, .. } => {
            errors.push(format!("tokens-lib has an unexpected tag {tag}"));
            return;
        }
        other => other,
    };
    let (sets, themes, active) = if let Some(items) = rep.items() {
        let [sets, themes, active] = items[..] else {
            errors.push(format!("tokens-lib has {} parts, expected 3", items.len()));
            return;
        };
        (Some(sets), Some(themes), Some(active))
    } else if let Some(map) = rep.as_map() {
        (
            map.get_kw("sets"),
            map.get_kw("themes"),
            map.get_kw("active-themes"),
        )
    } else {
        errors.push("tokens-lib is neither a collection nor a map".to_owned());
        return;
    };
    match sets {
        Some(sets) => {
            if let Value::OrderedMap(map) = sets {
                let mut ids = BTreeSet::new();
                check_token_set_map(map, "tokens-lib :sets", "", 0, &mut ids, errors);
            } else {
                errors.push("tokens-lib :sets is not an ordered map".to_owned());
            }
        }
        None => errors.push("tokens-lib has no :sets".to_owned()),
    }
    match themes {
        Some(themes) => {
            if let Value::OrderedMap(map) = themes {
                check_token_theme_map(map, "tokens-lib :themes", errors);
            } else {
                errors.push("tokens-lib :themes is not an ordered map".to_owned());
            }
        }
        None => errors.push("tokens-lib has no :themes".to_owned()),
    }
    match active {
        Some(active) => check_string_set(active, "tokens-lib", "active-themes", errors),
        None => errors.push("tokens-lib has no :active-themes".to_owned()),
    }
}

/// `ctos/schema:tokens-status`: two optional UUID sets.
fn check_tokens_status(value: Option<&Value>, errors: &mut Vec<String>) {
    let Some(value) = value else {
        return;
    };
    if value.is_nil() {
        return;
    }
    let rep = match value {
        Value::Tagged { tag, rep } if tag.starts_with("penpot/tokens-status") => rep.as_ref(),
        Value::Tagged { tag, .. } => {
            errors.push(format!("tokens-status has an unexpected tag {tag}"));
            return;
        }
        other => other,
    };
    let rep = match rep.items() {
        Some(items) if items.len() == 1 => items[0],
        _ => rep,
    };
    let Some(map) = rep.as_map() else {
        errors.push("tokens-status is not a map".to_owned());
        return;
    };
    for key in ["active-theme-ids", "active-set-ids"] {
        if let Some(ids) = map.get_kw(key) {
            check_uuid_set(ids, "tokens-status", key, errors);
        }
    }
}

const MAX_TOKEN_NESTING: usize = 64;

const TOKEN_TYPES: &[&str] = &[
    "boolean",
    "border-radius",
    "color",
    "dimensions",
    "font-family",
    "font-size",
    "font-weight",
    "letter-spacing",
    "number",
    "opacity",
    "other",
    "rotation",
    "shadow",
    "sizing",
    "spacing",
    "string",
    "stroke-width",
    "text-case",
    "text-decoration",
    "typography",
];

/// `ctob/schema:token-sets`: an ordered map of set names to either a token
/// set or another group of sets.
fn check_token_set_map(
    map: &Map,
    path: &str,
    prefix: &str,
    depth: usize,
    ids: &mut BTreeSet<Uuid>,
    errors: &mut Vec<String>,
) {
    if depth > MAX_TOKEN_NESTING {
        errors.push(format!("{path} is nested too deeply"));
        return;
    }
    for (key, node) in map.iter() {
        let Some(name) = key.as_str() else {
            errors.push(format!("{path} has a non-string key"));
            continue;
        };
        let (short, kind) = if let Some(short) = name.strip_prefix("S-") {
            (short, "S")
        } else if let Some(short) = name.strip_prefix("G-") {
            (short, "G")
        } else {
            errors.push(format!("{path} has an unexpected set key {name}"));
            continue;
        };
        let full_name = if prefix.is_empty() {
            short.to_owned()
        } else {
            format!("{prefix}/{short}")
        };
        let node_path = format!("{path}/{name}");
        let Some(node) = untag(node, &["penpot/token-set"], "token-set", errors) else {
            continue;
        };
        let Some(node_map) = node.as_map() else {
            errors.push(format!("{node_path} is not a map"));
            continue;
        };
        // A token set carries keyword attributes; a group is keyed by name.
        if node_map.keys().any(|key| matches!(key, Value::Keyword(_))) {
            check_token_set(node_map, &node_path, errors);
            if kind != "S" {
                errors.push(format!("{node_path} is a token set under a group key"));
            }
            if let Some(value) = node_map.get_kw("name").and_then(Value::as_str) {
                if value != full_name {
                    errors.push(format!(
                        "{node_path} :name {value} does not match its path {full_name}"
                    ));
                }
            }
            if let Some(id) = node_map.get_kw("id").and_then(Value::as_uuid) {
                if !ids.insert(id) {
                    errors.push(format!("{node_path} repeats a token set id {id}"));
                }
            }
        } else {
            if kind != "G" {
                errors.push(format!("{node_path} is a token set group under a set key"));
            }
            if !matches!(node, Value::OrderedMap(_)) {
                errors.push(format!("{node_path} is not an ordered map"));
            }
            check_token_set_map(node_map, &node_path, &full_name, depth + 1, ids, errors);
        }
    }
}

fn check_token_set(map: &Map, path: &str, errors: &mut Vec<String>) {
    match map.get_kw("id") {
        Some(id) if id.as_uuid().is_some() => {}
        Some(_) => errors.push(format!("{path} :id is not a uuid")),
        None => errors.push(format!("{path} has no :id")),
    }
    match map.get_kw("name") {
        Some(name) => match name.as_str() {
            Some(name) if normalized_set_name(name) => {}
            Some(_) => errors.push(format!("{path} :name is not normalized")),
            None => errors.push(format!("{path} :name is not a string")),
        },
        None => errors.push(format!("{path} has no :name")),
    }
    check_optional_string(map, "description", path, errors);
    check_optional_instant(map, "modified-at", path, errors);
    if let Some(tokens) = map.get_kw("tokens") {
        if !matches!(tokens, Value::OrderedMap(_)) {
            errors.push(format!("{path} :tokens is not an ordered map"));
            return;
        }
        let Some(tokens) = tokens.as_map() else {
            errors.push(format!("{path} :tokens is not a map"));
            return;
        };
        for (key, token) in tokens.iter() {
            let Some(name) = key.as_str() else {
                errors.push(format!("{path} :tokens has a non-string key"));
                continue;
            };
            if !valid_token_name(name) {
                errors.push(format!("{path} :tokens has an invalid name {name}"));
                continue;
            }
            check_token(token, &format!("{path} :tokens/{name}"), errors);
        }
    }
}

/// `cto/schema:token-attrs`.
fn check_token(value: &Value, path: &str, errors: &mut Vec<String>) {
    let Some(value) = untag(value, &["penpot/token"], "token", errors) else {
        return;
    };
    let Some(map) = value.as_map() else {
        errors.push(format!("{path} is not a map"));
        return;
    };
    match map.get_kw("id") {
        Some(id) if id.as_uuid().is_some() => {}
        Some(_) => errors.push(format!("{path} :id is not a uuid")),
        None => errors.push(format!("{path} has no :id")),
    }
    match map.get_kw("name") {
        Some(name) => match name.as_str() {
            Some(name) if valid_token_name(name) => {}
            Some(_) => errors.push(format!("{path} :name is not a valid token name")),
            None => errors.push(format!("{path} :name is not a string")),
        },
        None => errors.push(format!("{path} has no :name")),
    }
    let token_type = if let Some(kind) = map.get_kw("type") {
        match kind.as_keyword() {
            Some(kind) if TOKEN_TYPES.contains(&kind) => Some(kind),
            Some(_) => {
                errors.push(format!("{path} :type is not a token type"));
                None
            }
            None => {
                errors.push(format!("{path} :type is not a keyword"));
                None
            }
        }
    } else {
        errors.push(format!("{path} has no :type"));
        None
    };
    match map.get_kw("value") {
        Some(value) => check_token_value(token_type, value, path, errors),
        None => errors.push(format!("{path} has no :value")),
    }
    check_optional_string(map, "description", path, errors);
    check_optional_instant(map, "modified-at", path, errors);
}

/// `ctf/make-token-value-schema`: the value shape follows the token type.
fn check_token_value(kind: Option<&str>, value: &Value, path: &str, errors: &mut Vec<String>) {
    match kind {
        Some("opacity") => check_token_opacity(value, path, errors),
        Some("font-family") => check_token_font_family(value, path, errors),
        Some("font-weight") => check_token_text(value, path, "font-weight", errors),
        Some("font-size") => check_token_numeric(value, path, errors),
        Some("typography") => check_token_typography(value, path, errors),
        Some("shadow") => check_token_shadow(value, path, errors),
        _ => check_token_text(value, path, "value", errors),
    }
}

fn check_token_text(value: &Value, path: &str, label: &str, errors: &mut Vec<String>) {
    match value.as_str() {
        Some(text) if !text.trim().is_empty() => {}
        Some(_) => errors.push(format!("{path} :{label} is a blank string")),
        None => errors.push(format!("{path} :{label} is not a string")),
    }
}

fn check_token_numeric(value: &Value, path: &str, errors: &mut Vec<String>) {
    let Some(text) = value.as_str() else {
        errors.push(format!("{path} :value is not a string"));
        return;
    };
    if text.trim().is_empty() {
        errors.push(format!("{path} :value is a blank string"));
    } else if numeric_text(text) && parse_double_text(text).is_none() {
        errors.push(format!("{path} :value is not a valid number"));
    }
}

fn check_token_percent(value: &Value, path: &str, errors: &mut Vec<String>) {
    let Some(text) = value.as_str() else {
        errors.push(format!("{path} :value is not a string"));
        return;
    };
    if text.trim().is_empty() {
        errors.push(format!("{path} :value is a blank string"));
    } else if percent_text(text) && parse_percent_text(text).is_none() {
        errors.push(format!("{path} :value is not a valid percentage"));
    }
}

fn check_token_opacity(value: &Value, path: &str, errors: &mut Vec<String>) {
    let Some(text) = value.as_str() else {
        errors.push(format!("{path} :value is not a string"));
        return;
    };
    if text.trim().is_empty() {
        errors.push(format!("{path} :value is a blank string"));
        return;
    }
    // The reference only checks strings it considers numeric, so a
    // percentage stays for the resolver.
    if numeric_text(text)
        && parse_percent_text(text).is_none_or(|number| !(0.0..=1.0).contains(&number))
    {
        errors.push(format!("{path} :value is outside the opacity range"));
    }
}

fn check_token_font_family(value: &Value, path: &str, errors: &mut Vec<String>) {
    match value {
        Value::List(items) => {
            for (index, item) in items.iter().enumerate() {
                match item.as_str() {
                    Some(text) if !text.trim().is_empty() => {}
                    Some(_) => {
                        errors.push(format!("{path} :value[{index}] is a blank font family"));
                    }
                    None => errors.push(format!("{path} :value[{index}] is not a string")),
                }
            }
        }
        other => match other.as_str() {
            Some(text) if token_ref(text) => {}
            Some(_) => errors.push(format!("{path} :value is not a token reference")),
            None => errors.push(format!(
                "{path} :value is neither a font family vector nor a token reference"
            )),
        },
    }
}

fn check_token_typography(value: &Value, path: &str, errors: &mut Vec<String>) {
    if let Some(text) = value.as_str() {
        if text.trim().is_empty() {
            errors.push(format!("{path} :value is a blank string"));
        }
        return;
    }
    let Some(map) = value.as_map() else {
        errors.push(format!("{path} :value is not a typography map"));
        return;
    };
    if map.is_empty() {
        errors.push(format!("{path} :value is an empty typography map"));
        return;
    }
    if let Some(font_family) = map.get_kw("font-family") {
        check_token_font_family(font_family, &format!("{path} :font-family"), errors);
    }
    if let Some(font_size) = map.get_kw("font-size") {
        check_token_numeric(font_size, &format!("{path} :font-size"), errors);
    }
    if let Some(font_weight) = map.get_kw("font-weight") {
        check_token_text(
            font_weight,
            &format!("{path} :font-weight"),
            "value",
            errors,
        );
    }
    if let Some(line_height) = map.get_kw("line-height") {
        check_token_percent(line_height, &format!("{path} :line-height"), errors);
    }
    for key in [
        "letter-spacing",
        "paragraph-spacing",
        "text-decoration",
        "text-case",
    ] {
        if let Some(value) = map.get_kw(key) {
            check_token_text(value, &format!("{path} :{key}"), "value", errors);
        }
    }
    if map.get_kw("line-height").is_some() && map.get_kw("font-size").is_none() {
        errors.push(format!(
            "{path} :line-height requires a :font-size in the typography map"
        ));
    }
}

fn check_token_shadow(value: &Value, path: &str, errors: &mut Vec<String>) {
    if let Some(text) = value.as_str() {
        if text.trim().is_empty() {
            errors.push(format!("{path} :value is a blank string"));
        }
        return;
    }
    let Value::List(items) = value else {
        errors.push(format!("{path} :value is not a shadow vector"));
        return;
    };
    if items.is_empty() {
        errors.push(format!("{path} :value is an empty shadow vector"));
        return;
    }
    for (index, item) in items.iter().enumerate() {
        let item_path = format!("{path} :value[{index}]");
        let Some(shadow) = item.as_map() else {
            errors.push(format!("{item_path} is not a shadow map"));
            continue;
        };
        for key in ["offset-x", "offset-y", "color"] {
            match shadow.get_kw(key) {
                Some(value) if value.as_str().is_some() => {}
                Some(_) => errors.push(format!("{item_path} :{key} is not a string")),
                None => errors.push(format!("{item_path} has no :{key}")),
            }
        }
        for key in ["blur", "spread"] {
            match shadow.get_kw(key) {
                Some(value) => match value.as_str() {
                    Some(text) => {
                        if parse_double_text(text).is_some_and(|number| number < 0.0) {
                            errors.push(format!("{item_path} :{key} is negative"));
                        }
                    }
                    None => errors.push(format!("{item_path} :{key} is not a string")),
                },
                None => errors.push(format!("{item_path} has no :{key}")),
            }
        }
        if let Some(inset) = shadow.get_kw("inset") {
            if !matches!(inset, Value::Bool(_)) {
                errors.push(format!("{item_path} :inset is not a boolean"));
            }
        }
    }
}

/// A full numeric string, matching `cuerdas.core/numeric?` closely enough
/// for schema checks: sign, digits or a decimal point, and an optional
/// exponent. References and formulas stay for the resolver.
fn numeric_text(text: &str) -> bool {
    let body = text
        .strip_prefix('+')
        .or_else(|| text.strip_prefix('-'))
        .unwrap_or(text);
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(index) => (&body[..index], Some(&body[index + 1..])),
        None => (body, None),
    };
    if let Some(exponent) = exponent {
        let exponent = exponent
            .strip_prefix('+')
            .or_else(|| exponent.strip_prefix('-'))
            .unwrap_or(exponent);
        if exponent.is_empty() || !exponent.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
    }
    let mut parts = mantissa.split('.');
    let Some(whole) = parts.next() else {
        return false;
    };
    let fraction = parts.next();
    if parts.next().is_some() {
        return false;
    }
    let whole_valid = !whole.is_empty() && whole.bytes().all(|byte| byte.is_ascii_digit());
    let fraction_valid = fraction.is_none_or(|fraction| {
        !fraction.is_empty() && fraction.bytes().all(|byte| byte.is_ascii_digit())
    });
    if whole_valid && fraction_valid {
        return true;
    }
    whole.is_empty()
        && fraction.is_some_and(|fraction| {
            !fraction.is_empty() && fraction.bytes().all(|byte| byte.is_ascii_digit())
        })
}

fn parse_double_text(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|number| !number.is_nan())
}

fn percent_text(text: &str) -> bool {
    numeric_text(text.trim_end_matches('%'))
}

fn parse_percent_text(text: &str) -> Option<f64> {
    match text.strip_suffix('%') {
        Some(value) => parse_double_text(value).map(|number| number / 100.0),
        None => parse_double_text(text),
    }
}

fn token_ref(text: &str) -> bool {
    text.strip_prefix('{')
        .and_then(|text| text.strip_suffix('}'))
        .is_some_and(valid_token_name)
}

/// `ctob/schema:token-themes`: an ordered map of theme groups, each holding
/// themes keyed by name.
fn check_token_theme_map(map: &Map, path: &str, errors: &mut Vec<String>) {
    for (key, group) in map.iter() {
        let Some(group_name) = key.as_str() else {
            errors.push(format!("{path} has a non-string group key"));
            continue;
        };
        let group_path = format!("{path}/{group_name}");
        if !matches!(group, Value::OrderedMap(_)) {
            errors.push(format!("{group_path} is not an ordered map"));
        }
        let Some(group) = group.as_map() else {
            errors.push(format!("{group_path} is not a map"));
            continue;
        };
        for (key, theme) in group.iter() {
            let Some(theme_name) = key.as_str() else {
                errors.push(format!("{group_path} has a non-string theme key"));
                continue;
            };
            let theme_path = format!("{group_path}/{theme_name}");
            let Some(theme) = untag(theme, &["penpot/token-theme"], "token-theme", errors) else {
                continue;
            };
            let Some(theme) = theme.as_map() else {
                errors.push(format!("{theme_path} is not a map"));
                continue;
            };
            check_token_theme(theme, &theme_path, errors);
            if let Some(group) = theme.get_kw("group").and_then(Value::as_str) {
                if group != group_name {
                    errors.push(format!(
                        "{theme_path} :group {group} does not match its key {group_name}"
                    ));
                }
            }
            if let Some(name) = theme.get_kw("name").and_then(Value::as_str) {
                if name != theme_name {
                    errors.push(format!(
                        "{theme_path} :name {name} does not match its key {theme_name}"
                    ));
                }
            }
        }
    }
}

/// `ctob/schema:token-theme-attrs`.
fn check_token_theme(map: &Map, path: &str, errors: &mut Vec<String>) {
    match map.get_kw("id") {
        Some(id) if id.as_uuid().is_some() => {}
        Some(_) => errors.push(format!("{path} :id is not a uuid")),
        None => errors.push(format!("{path} has no :id")),
    }
    match map.get_kw("name") {
        Some(name) if name.as_str().is_some() => {}
        Some(_) => errors.push(format!("{path} :name is not a string")),
        None => errors.push(format!("{path} has no :name")),
    }
    for key in ["group", "description", "external-id"] {
        check_optional_string(map, key, path, errors);
    }
    if let Some(source) = map.get_kw("is-source") {
        if !matches!(source, Value::Bool(_) | Value::Nil) {
            errors.push(format!("{path} :is-source is not a boolean"));
        }
    }
    check_optional_instant(map, "modified-at", path, errors);
    if let Some(sets) = map.get_kw("sets") {
        check_string_set(sets, path, "sets", errors);
    }
}

fn check_string_set(value: &Value, path: &str, key: &str, errors: &mut Vec<String>) {
    match value {
        Value::Set(items) | Value::OrderedSet(items) => {
            if items.iter().any(|item| item.as_str().is_none()) {
                errors.push(format!("{path} :{key} has a non-string entry"));
            }
        }
        _ => errors.push(format!("{path} :{key} is not a set")),
    }
}

fn check_uuid_set(value: &Value, path: &str, key: &str, errors: &mut Vec<String>) {
    match value {
        Value::Set(items) | Value::OrderedSet(items) => {
            if items.iter().any(|item| item.as_uuid().is_none()) {
                errors.push(format!("{path} :{key} has a non-uuid entry"));
            }
        }
        _ => errors.push(format!("{path} :{key} is not a set")),
    }
}

fn check_optional_string(map: &Map, key: &str, path: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !value.is_nil() && value.as_str().is_none() {
            errors.push(format!("{path} :{key} is not a string"));
        }
    }
}

fn check_optional_instant(map: &Map, key: &str, path: &str, errors: &mut Vec<String>) {
    if let Some(value) = map.get_kw(key) {
        if !matches!(
            value,
            Value::Instant(_) | Value::VerboseInstant(_) | Value::Nil
        ) {
            errors.push(format!("{path} :{key} is not an instant"));
        }
    }
}

fn untag<'a>(
    value: &'a Value,
    prefixes: &[&str],
    what: &str,
    errors: &mut Vec<String>,
) -> Option<&'a Value> {
    match value {
        Value::Tagged { tag, rep } => {
            if !prefixes.iter().any(|prefix| tag.starts_with(prefix)) {
                errors.push(format!("{what} has an unexpected tag {tag}"));
                return None;
            }
            match rep.items() {
                Some(items) if items.len() == 1 => Some(items[0]),
                _ => {
                    errors.push(format!("{what} tag {tag} has an unexpected representation"));
                    None
                }
            }
        }
        other => Some(other),
    }
}

fn normalized_set_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .split('/')
            .all(|part| !part.is_empty() && part == part.trim())
}

fn unit_number(value: &Value) -> bool {
    match value {
        Value::Integer(number) => (0..=1).contains(number),
        other => other
            .as_f64()
            .is_some_and(|number| (0.0..=1.0).contains(&number)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_key(data: &mut Value, key: &str, value: Value) {
        let Value::Map(map) = data else {
            panic!("file data is a map");
        };
        map.insert(Value::kw(key), value);
    }

    fn base_shape_attrs(id: Uuid) -> Vec<(Value, Value)> {
        let number = |value: f64| Value::Double(value);
        let point =
            |x: f64, y: f64| Value::map([(Value::kw("x"), number(x)), (Value::kw("y"), number(y))]);
        let matrix = Value::map([
            (Value::kw("a"), number(1.0)),
            (Value::kw("b"), number(0.0)),
            (Value::kw("c"), number(0.0)),
            (Value::kw("d"), number(1.0)),
            (Value::kw("e"), number(0.0)),
            (Value::kw("f"), number(0.0)),
        ]);
        vec![
            (Value::kw("name"), Value::str("Shape")),
            (Value::kw("x"), number(0.0)),
            (Value::kw("y"), number(0.0)),
            (Value::kw("width"), number(10.0)),
            (Value::kw("height"), number(10.0)),
            (
                Value::kw("selrect"),
                Value::map([
                    (Value::kw("x"), number(0.0)),
                    (Value::kw("y"), number(0.0)),
                    (Value::kw("width"), number(10.0)),
                    (Value::kw("height"), number(10.0)),
                    (Value::kw("x1"), number(0.0)),
                    (Value::kw("y1"), number(0.0)),
                    (Value::kw("x2"), number(10.0)),
                    (Value::kw("y2"), number(10.0)),
                ]),
            ),
            (
                Value::kw("points"),
                Value::vector([
                    point(0.0, 0.0),
                    point(10.0, 0.0),
                    point(10.0, 10.0),
                    point(0.0, 10.0),
                ]),
            ),
            (Value::kw("transform"), matrix.clone()),
            (Value::kw("transform-inverse"), matrix),
            (Value::kw("parent-id"), Value::Uuid(id)),
            (Value::kw("frame-id"), Value::Uuid(id)),
        ]
    }

    fn with_base_attrs(shape: Value) -> Value {
        let Value::Map(mut map) = shape else {
            panic!("shape is a map");
        };
        let id = map
            .get_kw("id")
            .and_then(Value::as_uuid)
            .expect("shape has an id");
        for (key, value) in base_shape_attrs(id) {
            if map.get(&key).is_none() {
                map.insert(key, value);
            }
        }
        Value::Map(map)
    }

    fn file_with_shape(shape: Value) -> Value {
        let page = Uuid::from_u128(1);
        let shape = with_base_attrs(shape);
        let mut data = valid_file();
        set_key(
            &mut data,
            "pages-index",
            Value::map([(
                Value::Uuid(page),
                Value::map([
                    (Value::kw("id"), Value::Uuid(page)),
                    (Value::kw("name"), Value::str("Page 1")),
                    (
                        Value::kw("objects"),
                        Value::map([(Value::Uuid(Uuid::from_u128(2)), shape)]),
                    ),
                ]),
            )]),
        );
        data
    }

    fn valid_file() -> Value {
        let page = Uuid::from_u128(1);
        let shape = Uuid::from_u128(2);
        Value::map([
            (Value::kw("pages"), Value::vector([Value::Uuid(page)])),
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(page),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(page)),
                        (Value::kw("name"), Value::str("Page 1")),
                        (
                            Value::kw("objects"),
                            Value::map([(
                                Value::Uuid(shape),
                                with_base_attrs(Value::map([
                                    (Value::kw("id"), Value::Uuid(shape)),
                                    (Value::kw("type"), Value::kw("rect")),
                                    (Value::kw("x"), Value::Integer(0)),
                                    (Value::kw("width"), Value::Double(10.0)),
                                ])),
                            )]),
                        ),
                    ]),
                )]),
            ),
            (
                Value::kw("colors"),
                Value::map([(
                    Value::Uuid(Uuid::from_u128(10)),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(Uuid::from_u128(10))),
                        (Value::kw("name"), Value::str("Red")),
                        (Value::kw("color"), Value::str("#ff0000")),
                    ]),
                )]),
            ),
            (
                Value::kw("typographies"),
                Value::map([(
                    Value::Uuid(Uuid::from_u128(11)),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(Uuid::from_u128(11))),
                        (Value::kw("name"), Value::str("Body")),
                        (Value::kw("font-id"), Value::str("sourcesanspro")),
                        (Value::kw("font-family"), Value::str("sourcesanspro")),
                        (Value::kw("font-variant-id"), Value::str("regular")),
                        (Value::kw("font-size"), Value::str("16")),
                        (Value::kw("font-weight"), Value::str("400")),
                        (Value::kw("font-style"), Value::str("normal")),
                        (Value::kw("line-height"), Value::str("1.2")),
                        (Value::kw("letter-spacing"), Value::str("0")),
                        (Value::kw("text-transform"), Value::str("none")),
                    ]),
                )]),
            ),
            (
                Value::kw("options"),
                Value::map([
                    (Value::kw("components-v2"), Value::Bool(true)),
                    (Value::kw("base-font-size"), Value::str("16")),
                ]),
            ),
            (Value::kw("tokens-source"), Value::Uuid(Uuid::from_u128(12))),
        ])
    }

    #[test]
    fn a_color_needs_one_kind_and_a_unit_opacity() {
        let mut data = valid_file();
        let colors = Value::map([(
            Value::Uuid(Uuid::from_u128(10)),
            Value::map([
                (Value::kw("id"), Value::Uuid(Uuid::from_u128(10))),
                (Value::kw("name"), Value::str("Red")),
                (Value::kw("color"), Value::str("#ff0000")),
                (Value::kw("gradient"), Value::map([])),
                (Value::kw("opacity"), Value::Double(2.0)),
                (Value::kw("modified-at"), Value::str("yesterday")),
                (Value::kw("plugin-data"), Value::str("nope")),
                (Value::kw("unexpected"), Value::str("x")),
            ]),
        )]);
        set_key(&mut data, "colors", colors);
        let errors = validate_file_data(&data);
        assert!(errors.iter().any(|error| error.contains("exactly one of")));
        assert!(errors
            .iter()
            .any(|error| error.contains("opacity is not between")));
        assert!(errors
            .iter()
            .any(|error| error.contains(":modified-at is not an instant")));
        assert!(errors
            .iter()
            .any(|error| error.contains("plugin-data is not a map")));
        assert!(errors
            .iter()
            .any(|error| error.contains("has unknown key :unexpected")));
    }

    #[test]
    fn a_typography_missing_a_field_is_reported() {
        let mut data = valid_file();
        let typography = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(11))),
            (Value::kw("name"), Value::str("Body")),
            (Value::kw("font-family"), Value::str("sourcesanspro")),
            (Value::kw("font-variant-id"), Value::str("regular")),
            (Value::kw("font-size"), Value::str("16")),
            (Value::kw("font-weight"), Value::str("400")),
            (Value::kw("font-style"), Value::str("normal")),
            (Value::kw("line-height"), Value::str("1.2")),
            (Value::kw("letter-spacing"), Value::str("0")),
            (Value::kw("text-transform"), Value::str("none")),
        ]);
        let typographies = Value::map([(Value::Uuid(Uuid::from_u128(11)), typography)]);
        set_key(&mut data, "typographies", typographies);
        let errors = validate_file_data(&data);
        assert!(errors
            .iter()
            .any(|error| error.contains("no string :font-id")));
    }

    #[test]
    fn typography_optional_fields_are_checked() {
        let mut data = valid_file();
        let id = Uuid::from_u128(12);
        let typography = Value::map([
            (Value::kw("id"), Value::Uuid(id)),
            (Value::kw("name"), Value::str("Body")),
            (Value::kw("font-id"), Value::str("sourcesanspro")),
            (Value::kw("font-family"), Value::str("sourcesanspro")),
            (Value::kw("font-variant-id"), Value::str("regular")),
            (Value::kw("font-size"), Value::str("16")),
            (Value::kw("font-weight"), Value::str("400")),
            (Value::kw("font-style"), Value::str("normal")),
            (Value::kw("line-height"), Value::str("1.2")),
            (Value::kw("letter-spacing"), Value::str("0")),
            (Value::kw("text-transform"), Value::str("none")),
            (Value::kw("modified-at"), Value::str("now")),
            (
                Value::kw("plugin-data"),
                Value::map([(Value::str("bad"), Value::map([]))]),
            ),
        ]);
        set_key(
            &mut data,
            "typographies",
            Value::map([(Value::Uuid(id), typography)]),
        );
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":modified-at is not an instant")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":plugin-data contains a non-keyword key")),
            "{dump}"
        );
    }

    #[test]
    fn bad_options_and_tokens_source_are_reported() {
        let mut data = valid_file();
        set_key(
            &mut data,
            "options",
            Value::map([(Value::kw("components-v2"), Value::str("yes"))]),
        );
        set_key(&mut data, "tokens-source", Value::str("nope"));
        let errors = validate_file_data(&data);
        assert!(errors.iter().any(|error| error.contains("components-v2")));
        assert!(errors.iter().any(|error| error.contains("tokens-source")));
    }

    #[test]
    fn an_unknown_container_type_is_reported() {
        let mut data = valid_file();
        let pages = Value::map([(
            Value::Uuid(Uuid::from_u128(1)),
            Value::map([
                (Value::kw("id"), Value::Uuid(Uuid::from_u128(1))),
                (Value::kw("name"), Value::str("Page 1")),
                (Value::kw("type"), Value::kw("board")),
                (Value::kw("objects"), Value::map([])),
            ]),
        )]);
        set_key(&mut data, "pages-index", pages);
        let errors = validate_file_data(&data);
        assert!(errors.iter().any(|error| error.contains("unknown :type")));
    }

    #[test]
    fn a_well_formed_file_passes() {
        assert!(validate_file_data(&valid_file()).is_empty());
    }

    #[test]
    fn file_metadata_fields_are_checked() {
        let valid = Value::map([
            (
                Value::kw("storage-ref-id"),
                Value::Uuid(Uuid::from_u128(0x61)),
            ),
            (Value::kw("generated-by"), Value::str("penpot/2.18.0")),
            (Value::kw("referer"), Value::str("workspace")),
            (Value::kw("future-key"), Value::str("allowed")),
        ]);
        assert!(validate_file_metadata(&valid).is_empty());
        assert!(validate_file_metadata(&Value::map([])).is_empty());

        let invalid = Value::map([
            (Value::kw("storage-ref-id"), Value::str("not-a-uuid")),
            (Value::kw("generated-by"), Value::Integer(1)),
            (Value::kw("referer"), Value::Bool(true)),
        ]);
        let errors = validate_file_metadata(&invalid);
        for needle in [
            ":storage-ref-id is not a uuid",
            ":generated-by is not a string",
            ":referer is not a string",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {errors:?}"
            );
        }
        assert_eq!(
            validate_file_metadata(&Value::str("nope")),
            vec!["file metadata is not a map".to_owned()]
        );
    }

    #[test]
    fn component_containers_need_path_and_main_instance() {
        let mut data = valid_file();
        let id = Uuid::from_u128(0x51);
        set_key(
            &mut data,
            "components",
            Value::map([(
                Value::Uuid(id),
                Value::map([
                    (Value::kw("id"), Value::Uuid(id)),
                    (Value::kw("name"), Value::str("Button")),
                    (Value::kw("type"), Value::kw("component")),
                    (
                        Value::kw("variant-properties"),
                        Value::vector([Value::map([
                            (Value::kw("name"), Value::str("Size")),
                            (Value::kw("value"), Value::str("x".repeat(61))),
                        ])]),
                    ),
                ]),
            )]),
        );
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        for needle in [
            "has no :path",
            "has no :main-instance-id",
            "has no :main-instance-page",
            ":value is longer than 60",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {dump}"
            );
        }
    }

    #[test]
    fn a_page_id_mismatch_is_reported() {
        let data = Value::map([
            (
                Value::kw("pages"),
                Value::vector([Value::Uuid(Uuid::from_u128(1))]),
            ),
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(Uuid::from_u128(1)),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(Uuid::from_u128(9))),
                        (Value::kw("name"), Value::str("Page 1")),
                        (Value::kw("objects"), Value::map([])),
                    ]),
                )]),
            ),
        ]);
        let errors = validate_file_data(&data);
        assert!(errors.iter().any(|error| error.contains("different :id")));
    }

    #[test]
    fn a_missing_page_objects_map_is_reported() {
        let data = Value::map([
            (
                Value::kw("pages"),
                Value::vector([Value::Uuid(Uuid::from_u128(1))]),
            ),
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(Uuid::from_u128(1)),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(Uuid::from_u128(1))),
                        (Value::kw("name"), Value::str("Page 1")),
                    ]),
                )]),
            ),
        ]);
        let errors = validate_file_data(&data);
        assert!(errors.iter().any(|error| error.contains("no :objects")));
    }

    #[test]
    fn bad_shape_fields_are_reported() {
        let shape = Uuid::from_u128(2);
        let data = Value::map([
            (
                Value::kw("pages"),
                Value::vector([Value::Uuid(Uuid::from_u128(1))]),
            ),
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(Uuid::from_u128(1)),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(Uuid::from_u128(1))),
                        (Value::kw("name"), Value::str("Page 1")),
                        (
                            Value::kw("objects"),
                            Value::map([(
                                Value::Uuid(shape),
                                Value::map([
                                    (Value::kw("id"), Value::Uuid(shape)),
                                    (Value::kw("parent-id"), Value::str("bad")),
                                    (Value::kw("width"), Value::str("wide")),
                                ]),
                            )]),
                        ),
                    ]),
                )]),
            ),
        ]);
        let errors = validate_file_data(&data);
        assert!(errors.iter().any(|error| error.contains("parent-id")));
        assert!(errors.iter().any(|error| error.contains("width")));
    }

    #[test]
    fn bad_shape_children_and_geometry_are_reported() {
        let shape = Uuid::from_u128(2);
        let data = Value::map([
            (
                Value::kw("pages"),
                Value::vector([Value::Uuid(Uuid::from_u128(1))]),
            ),
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(Uuid::from_u128(1)),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(Uuid::from_u128(1))),
                        (Value::kw("name"), Value::str("Page 1")),
                        (
                            Value::kw("objects"),
                            Value::map([(
                                Value::Uuid(shape),
                                Value::map([
                                    (Value::kw("id"), Value::Uuid(shape)),
                                    (Value::kw("type"), Value::kw("frame")),
                                    (Value::kw("name"), Value::Integer(3)),
                                    (Value::kw("shapes"), Value::vector([Value::str("nope")])),
                                    (Value::kw("fills"), Value::vector([Value::Integer(1)])),
                                    (
                                        Value::kw("selrect"),
                                        Value::map([(Value::kw("x"), Value::str("wide"))]),
                                    ),
                                    (
                                        Value::kw("points"),
                                        Value::vector([Value::map([(
                                            Value::kw("y"),
                                            Value::str("tall"),
                                        )])]),
                                    ),
                                ]),
                            )]),
                        ),
                    ]),
                )]),
            ),
        ]);
        let errors = validate_file_data(&data);
        assert!(errors
            .iter()
            .any(|error| error.contains(":name is not a string")));
        assert!(errors.iter().any(|error| error.contains("non-uuid entry")));
        assert!(errors.iter().any(|error| error.contains("non-map entry")));
        assert!(errors.iter().any(|error| error.contains(":selrect :x")));
        assert!(errors
            .iter()
            .any(|error| error.contains(":points entry :y")));
    }

    #[test]
    fn a_shape_without_a_type_is_reported() {
        let shape = Uuid::from_u128(2);
        let mut data = valid_file();
        let objects = Value::map([(
            Value::Uuid(shape),
            Value::map([(Value::kw("id"), Value::Uuid(shape))]),
        )]);
        let pages = Value::map([(
            Value::Uuid(Uuid::from_u128(1)),
            Value::map([
                (Value::kw("id"), Value::Uuid(Uuid::from_u128(1))),
                (Value::kw("name"), Value::str("Page 1")),
                (Value::kw("objects"), objects),
            ]),
        )]);
        set_key(&mut data, "pages-index", pages);
        let errors = validate_file_data(&data);
        assert!(errors.iter().any(|error| error.contains("no :type")));
    }

    #[test]
    fn bad_shape_scalar_fields_are_reported() {
        let shape = Uuid::from_u128(2);
        let mut data = valid_file();
        let objects = Value::map([(
            Value::Uuid(shape),
            Value::map([
                (Value::kw("id"), Value::Uuid(shape)),
                (Value::kw("type"), Value::kw("rect")),
                (Value::kw("hidden"), Value::str("yes")),
                (Value::kw("blend-mode"), Value::str("normal")),
                (Value::kw("opacity"), Value::str("opaque")),
                (
                    Value::kw("blur"),
                    Value::map([
                        (Value::kw("type"), Value::str("gaussian")),
                        (Value::kw("value"), Value::str("4")),
                    ]),
                ),
            ]),
        )]);
        let pages = Value::map([(
            Value::Uuid(Uuid::from_u128(1)),
            Value::map([
                (Value::kw("id"), Value::Uuid(Uuid::from_u128(1))),
                (Value::kw("name"), Value::str("Page 1")),
                (Value::kw("objects"), objects),
            ]),
        )]);
        set_key(&mut data, "pages-index", pages);
        let errors = validate_file_data(&data);
        assert!(errors
            .iter()
            .any(|error| error.contains(":hidden is not a boolean")));
        assert!(errors
            .iter()
            .any(|error| error.contains(":blend-mode is not a keyword")));
        assert!(errors
            .iter()
            .any(|error| error.contains(":opacity is not a safe number")));
        assert!(errors.iter().any(|error| error.contains(":blur :type")));
        assert!(errors.iter().any(|error| error.contains(":blur :value")));
    }

    #[test]
    fn bad_text_trees_and_position_data_are_reported() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("text")),
            (
                Value::kw("content"),
                Value::map([
                    (Value::kw("type"), Value::str("paragraph-set")),
                    (Value::kw("key"), Value::Integer(1)),
                    (
                        Value::kw("children"),
                        Value::vector([Value::map([
                            (Value::kw("type"), Value::str("paragraph-set")),
                            (
                                Value::kw("children"),
                                Value::vector([Value::map([
                                    (Value::kw("type"), Value::str("paragraph")),
                                    (
                                        Value::kw("children"),
                                        Value::vector([Value::map([
                                            (Value::kw("text"), Value::Integer(3)),
                                            (Value::kw("typography-ref-id"), Value::str("body")),
                                            (Value::kw("fills"), Value::str("red")),
                                        ])]),
                                    ),
                                ])]),
                            ),
                        ])]),
                    ),
                ]),
            ),
            (
                Value::kw("position-data"),
                Value::vector([Value::map([
                    (Value::kw("x"), Value::str("0")),
                    (Value::kw("y"), Value::Integer(0)),
                    (Value::kw("width"), Value::Double(10.0)),
                    (Value::kw("height"), Value::Double(10.0)),
                    (Value::kw("rtl"), Value::str("no")),
                ])]),
            ),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:#?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains("node :type is paragraph-set, expected root")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("node :key is not a string")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("text node :text is not a string")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":typography-ref-id is not a uuid")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":fills is not a collection")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":position-data :x is not a safe number")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":position-data has no :fills")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":position-data :rtl is not a boolean")),
            "{dump}"
        );
    }

    #[test]
    fn text_node_fills_are_validated() {
        let shape = Uuid::from_u128(2);
        let content = Value::map([
            (Value::kw("type"), Value::str("root")),
            (
                Value::kw("children"),
                Value::vector([Value::map([
                    (Value::kw("type"), Value::str("paragraph-set")),
                    (
                        Value::kw("children"),
                        Value::vector([Value::map([
                            (Value::kw("type"), Value::str("paragraph")),
                            (
                                Value::kw("children"),
                                Value::vector([Value::map([
                                    (Value::kw("text"), Value::str("Hello")),
                                    (
                                        Value::kw("fills"),
                                        Value::vector([Value::map([
                                            (Value::kw("fill-color"), Value::str("#ff0000")),
                                            (Value::kw("fill-opacity"), Value::Double(2.0)),
                                        ])]),
                                    ),
                                ])]),
                            ),
                        ])]),
                    ),
                ])]),
            ),
        ]);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("text")),
            (Value::kw("content"), content),
        ]));
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":fills[0] :fill-opacity is not between 0 and 1")),
            "{errors:?}"
        );
    }

    #[test]
    fn a_path_shape_needs_packed_path_data() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("path")),
            (Value::kw("content"), Value::str("M0 0")),
        ]));
        let errors = validate_file_data(&data);
        assert!(errors
            .iter()
            .any(|error| error.contains(":content is not path data")));
    }

    #[test]
    fn the_error_uses_the_clojure_assertion_fields() {
        let error = schema_invalid(Uuid::from_u128(1), vec!["bad".to_owned()]);
        let body = error.data().expect("body");
        assert_eq!(
            body.get_kw("type").and_then(Value::as_keyword),
            Some("assertion")
        );
        assert_eq!(
            body.get_kw("code").and_then(Value::as_keyword),
            Some("data-validation")
        );
    }

    #[test]
    fn a_fill_needs_one_color_kind_and_a_valid_gradient() {
        let shape = Uuid::from_u128(2);
        let gradient = Value::map([
            (Value::kw("type"), Value::kw("linear")),
            (Value::kw("start-x"), Value::Integer(0)),
            (Value::kw("start-y"), Value::Integer(0)),
            (Value::kw("end-x"), Value::Integer(10)),
            (Value::kw("end-y"), Value::Integer(0)),
            (Value::kw("width"), Value::Integer(10)),
            (
                Value::kw("stops"),
                Value::vector([
                    Value::map([
                        (Value::kw("color"), Value::str("#ff0000")),
                        (Value::kw("offset"), Value::Double(0.0)),
                    ]),
                    Value::map([
                        (Value::kw("color"), Value::str("#00ff00")),
                        (Value::kw("offset"), Value::Double(1.0)),
                    ]),
                ]),
            ),
        ]);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (
                Value::kw("fills"),
                Value::vector([Value::map([
                    (Value::kw("fill-color"), Value::str("#ff0000")),
                    (Value::kw("fill-color-gradient"), gradient),
                    (Value::kw("fill-opacity"), Value::Double(1.5)),
                ])]),
            ),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":fills[0] needs exactly one of")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":fill-opacity is not between")),
            "{dump}"
        );
    }

    #[test]
    fn a_stroke_checks_style_width_and_caps() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (
                Value::kw("strokes"),
                Value::vector([Value::map([
                    (Value::kw("stroke-style"), Value::str("solid")),
                    (Value::kw("stroke-width"), Value::Integer(-1)),
                    (Value::kw("stroke-cap-start"), Value::kw("bad")),
                    (Value::kw("stroke-color"), Value::str("#fff")),
                ])]),
            ),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":stroke-style is not a keyword")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":stroke-width is not a non-negative safe number")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":stroke-cap-start has unknown cap")),
            "{dump}"
        );
        assert!(
            !errors
                .iter()
                .any(|error| error.contains("needs exactly one of")),
            "{dump}"
        );
    }

    #[test]
    fn a_shadow_checks_style_blur_and_color() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (
                Value::kw("shadow"),
                Value::vector([
                    Value::map([
                        (Value::kw("style"), Value::kw("inner-shadow")),
                        (Value::kw("offset-x"), Value::Integer(0)),
                        (Value::kw("offset-y"), Value::Integer(2)),
                        (Value::kw("blur"), Value::Integer(-1)),
                        (Value::kw("spread"), Value::Integer(0)),
                        (Value::kw("hidden"), Value::Bool(false)),
                        (
                            Value::kw("color"),
                            Value::map([(Value::kw("color"), Value::str("#000000"))]),
                        ),
                    ]),
                    Value::map([
                        (Value::kw("style"), Value::kw("drop-shadow")),
                        (Value::kw("color"), Value::map([])),
                        (Value::kw("extra"), Value::Bool(true)),
                    ]),
                ]),
            ),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":blur is not a non-negative safe number")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":shadow[1] has no :offset-x")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":shadow[1] :color has no :color")),
            "{dump}"
        );
    }

    #[test]
    fn library_colors_validate_gradients_and_images() {
        let mut data = valid_file();
        let colors = Value::map([
            (
                Value::Uuid(Uuid::from_u128(10)),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::from_u128(10))),
                    (Value::kw("name"), Value::str("Gradient")),
                    (
                        Value::kw("gradient"),
                        Value::map([(Value::kw("type"), Value::kw("radial"))]),
                    ),
                ]),
            ),
            (
                Value::Uuid(Uuid::from_u128(11)),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::from_u128(11))),
                    (Value::kw("name"), Value::str("Image")),
                    (
                        Value::kw("image"),
                        Value::map([
                            (Value::kw("width"), Value::Integer(-1)),
                            (Value::kw("height"), Value::Integer(10)),
                        ]),
                    ),
                ]),
            ),
        ]);
        set_key(&mut data, "colors", colors);
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":gradient has no vector :stops")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":image :width is not a non-negative integer")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":image has no string :mtype")),
            "{dump}"
        );
    }

    #[test]
    fn grids_exports_and_interactions_are_checked() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("frame")),
            (
                Value::kw("grids"),
                Value::vector([Value::map([
                    (Value::kw("type"), Value::kw("square")),
                    (Value::kw("display"), Value::Bool(true)),
                    (
                        Value::kw("params"),
                        Value::map([
                            (Value::kw("size"), Value::Double(0.001)),
                            (
                                Value::kw("color"),
                                Value::map([
                                    (Value::kw("color"), Value::str("red")),
                                    (Value::kw("opacity"), Value::Double(0.4)),
                                ]),
                            ),
                        ]),
                    ),
                ])]),
            ),
            (
                Value::kw("exports"),
                Value::vector([Value::map([
                    (Value::kw("type"), Value::kw("svg")),
                    (Value::kw("scale"), Value::Integer(0)),
                    (Value::kw("suffix"), Value::Integer(3)),
                ])]),
            ),
            (
                Value::kw("interactions"),
                Value::vector([Value::map([
                    (Value::kw("action-type"), Value::str("navigate")),
                    (Value::kw("event-type"), Value::kw("click")),
                    (Value::kw("destination"), Value::str("nope")),
                    (
                        Value::kw("animation"),
                        Value::map([
                            (Value::kw("animation-type"), Value::kw("slide")),
                            (Value::kw("duration"), Value::Double(1.5)),
                            (Value::kw("easing"), Value::kw("warp")),
                        ]),
                    ),
                ])]),
            ),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":size is below 0.01")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":params :color :color is not a hex color")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":exports[0] :scale is not a positive safe number")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":interactions[0] :destination is not a uuid")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":animation :easing has unknown value :warp")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":animation :duration is not a safe integer")),
            "{dump}"
        );
    }

    #[test]
    fn background_blur_and_applied_tokens_are_checked() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (
                Value::kw("background-blur"),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::from_u128(20))),
                    (Value::kw("type"), Value::kw("blur")),
                    (Value::kw("value"), Value::Integer(-1)),
                    (Value::kw("hidden"), Value::str("no")),
                ]),
            ),
            (
                Value::kw("applied-tokens"),
                Value::map([
                    (Value::kw("fill"), Value::str("color..red")),
                    (Value::kw("stroke-color"), Value::Integer(3)),
                ]),
            ),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":background-blur :type has unknown value :blur")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":background-blur :value is not a non-negative")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":applied-tokens :fill has invalid token name")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":applied-tokens :stroke-color is not a string")),
            "{dump}"
        );
    }

    #[test]
    fn generic_shape_flags_are_checked() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("component-root"), Value::str("yes")),
            (Value::kw("grow-type"), Value::kw("grow")),
            (Value::kw("proportion"), Value::str("half")),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":component-root is not a boolean")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":grow-type has unknown value :grow")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":proportion is not a safe number")),
            "{dump}"
        );
    }

    #[test]
    fn layout_attrs_and_boxes_are_checked() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("layout"), Value::kw("flex")),
            (
                Value::kw("layout-gap"),
                Value::map([(Value::kw("row-gap"), Value::Integer(-1))]),
            ),
            (
                Value::kw("layout-padding"),
                Value::map([
                    (Value::kw("p1"), Value::Integer(1)),
                    (Value::kw("p2"), Value::Integer(2)),
                ]),
            ),
            (
                Value::kw("layout-grid-rows"),
                Value::vector([Value::map([
                    (Value::kw("type"), Value::kw("percent")),
                    (Value::kw("value"), Value::Integer(-2)),
                ])]),
            ),
            (Value::kw("layout-align-items"), Value::kw("bad")),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":layout-gap :row-gap is not a non-negative")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":layout-padding has no :p3")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":layout-grid-rows[0] :value is not a non-negative")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":layout-align-items has unknown value :bad")),
            "{dump}"
        );
    }

    #[test]
    fn layout_numbers_use_safe_ranges_and_signed_margins() {
        let shape = Uuid::from_u128(2);
        let valid = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("shapes"), Value::vector([])),
            (Value::kw("layout"), Value::kw("flex")),
            (
                Value::kw("layout-gap"),
                Value::map([
                    (Value::kw("row-gap"), Value::Integer(8)),
                    (Value::kw("column-gap"), Value::Double(12.0)),
                ]),
            ),
            (
                Value::kw("layout-padding"),
                Value::map([
                    (Value::kw("p1"), Value::Integer(0)),
                    (Value::kw("p2"), Value::Integer(4)),
                    (Value::kw("p3"), Value::Integer(8)),
                    (Value::kw("p4"), Value::Integer(12)),
                ]),
            ),
            (
                Value::kw("layout-item-margin"),
                Value::map([
                    (Value::kw("m1"), Value::Integer(-8)),
                    (Value::kw("m2"), Value::Double(-4.0)),
                    (Value::kw("m3"), Value::Integer(0)),
                    (Value::kw("m4"), Value::Double(4.0)),
                ]),
            ),
            (Value::kw("layout-item-max-h"), Value::Integer(100)),
            (Value::kw("layout-item-min-h"), Value::Integer(0)),
            (Value::kw("layout-item-max-w"), Value::Integer(200)),
            (Value::kw("layout-item-min-w"), Value::Integer(10)),
            (Value::kw("layout-item-z-index"), Value::Integer(-3)),
        ]));
        let errors = validate_file_data(&valid);
        assert!(
            !errors.iter().any(|error| error.contains(":layout")),
            "{errors:?}"
        );

        let unsafe_number = Value::Integer(2_147_483_648);
        let invalid = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("shapes"), Value::vector([])),
            (
                Value::kw("layout-gap"),
                Value::map([(Value::kw("row-gap"), unsafe_number.clone())]),
            ),
            (
                Value::kw("layout-padding"),
                Value::map([
                    (Value::kw("p1"), Value::Integer(-1)),
                    (Value::kw("p2"), Value::Integer(0)),
                    (Value::kw("p3"), Value::Integer(0)),
                    (Value::kw("p4"), Value::Integer(0)),
                ]),
            ),
            (
                Value::kw("layout-item-margin"),
                Value::map([(Value::kw("m1"), unsafe_number.clone())]),
            ),
            (Value::kw("layout-item-max-h"), unsafe_number.clone()),
            (Value::kw("layout-item-z-index"), unsafe_number),
        ]));
        let errors = validate_file_data(&invalid);
        let dump = format!("{errors:?}");
        for needle in [
            ":layout-gap :row-gap is not a non-negative safe number",
            ":layout-padding :p1 is not a non-negative safe number",
            ":layout-item-margin :m1 is not a safe number",
            ":layout-item-max-h is not a non-negative safe number",
            ":layout-item-z-index is not a safe number",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {dump}"
            );
        }
    }

    #[test]
    fn grid_track_values_use_safe_range() {
        let shape = Uuid::from_u128(2);
        let track = |value: Value| {
            Value::map([
                (Value::kw("type"), Value::kw("percent")),
                (Value::kw("value"), value),
            ])
        };
        let valid = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("layout"), Value::kw("grid")),
            (
                Value::kw("layout-grid-rows"),
                Value::vector([
                    track(Value::Integer(120)),
                    track(Value::Double(12.5)),
                    track(Value::Nil),
                ]),
            ),
        ]));
        let errors = validate_file_data(&valid);
        let dump = format!("{errors:?}");
        assert!(
            !errors
                .iter()
                .any(|error| error.contains(":layout-grid-rows")),
            "{dump}"
        );

        let invalid = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("layout"), Value::kw("grid")),
            (
                Value::kw("layout-grid-rows"),
                Value::vector([
                    track(Value::Integer(2_147_483_648)),
                    track(Value::Integer(-1)),
                ]),
            ),
        ]));
        let errors = validate_file_data(&invalid);
        let dump = format!("{errors:?}");
        for index in [0, 1] {
            let needle =
                format!(":layout-grid-rows[{index}] :value is not a non-negative safe number");
            assert!(
                errors.iter().any(|error| error.contains(&needle)),
                "missing {needle}: {dump}"
            );
        }
    }

    #[test]
    fn grid_cells_are_checked() {
        let shape = Uuid::from_u128(2);
        let cell = Uuid::from_u128(30);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("layout"), Value::kw("grid")),
            (
                Value::kw("layout-grid-cells"),
                Value::map([(
                    Value::Uuid(cell),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(Uuid::from_u128(31))),
                        (Value::kw("row"), Value::str("1")),
                        (Value::kw("shapes"), Value::vector([Value::str("nope")])),
                    ]),
                )]),
            ),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains("has a different :id")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("has no integer :row")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":shapes has a non-uuid entry")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("has no integer :column-span")),
            "{dump}"
        );
    }

    #[test]
    fn group_frame_and_bool_require_children_and_flags() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("shapes"), Value::vector(Vec::new())),
            (Value::kw("hide-fill-on-export"), Value::str("yes")),
            (Value::kw("show-content"), Value::Integer(1)),
            (Value::kw("use-for-thumbnail"), Value::Nil),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":hide-fill-on-export is not a boolean")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":show-content is not a boolean")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":use-for-thumbnail is not a boolean")),
            "{dump}"
        );

        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("group")),
        ]));
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.starts_with("group shape") && error.ends_with("has no :shapes")),
            "{errors:?}"
        );

        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("bool")),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.starts_with("bool shape") && error.ends_with("has no :shapes")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("has no :bool-type")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.starts_with("bool shape") && error.ends_with("has no :content")),
            "{dump}"
        );
    }

    #[test]
    fn image_metadata_is_checked() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("image")),
            (
                Value::kw("metadata"),
                Value::map([
                    (Value::kw("width"), Value::str("10")),
                    (Value::kw("height"), Value::Double(10.5)),
                    (Value::kw("mtype"), Value::Integer(3)),
                    (Value::kw("id"), Value::Nil),
                ]),
            ),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":metadata has no integer :width")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":metadata has no integer :height")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":metadata :mtype is not a string")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":metadata has no uuid :id")),
            "{dump}"
        );
    }

    #[test]
    fn svg_raw_content_and_radii_are_checked() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("svg-raw")),
            (Value::kw("content"), Value::Integer(5)),
        ]));
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":content is neither a map nor a string")),
            "{errors:?}"
        );

        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("rx"), Value::str("1")),
            (Value::kw("ry"), Value::Bool(true)),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":rx is not a safe number")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":ry is not a safe number")),
            "{dump}"
        );
    }

    #[test]
    fn shape_type_and_enum_values_are_checked() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("line")),
        ]));
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains("has unknown :type line")),
            "{errors:?}"
        );

        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("blend-mode"), Value::kw("glow")),
            (Value::kw("constraints-h"), Value::kw("leftish")),
            (Value::kw("constraints-v"), Value::kw("topish")),
            (Value::kw("layout-item-h-sizing"), Value::kw("hug")),
            (Value::kw("layout-item-align-self"), Value::kw("middle")),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        for fragment in [
            ":blend-mode has unknown value :glow",
            ":constraints-h has unknown value :leftish",
            ":constraints-v has unknown value :topish",
            ":layout-item-h-sizing has unknown value :hug",
            ":layout-item-align-self has unknown value :middle",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(fragment)),
                "{dump}"
            );
        }

        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("bool")),
            (Value::kw("shapes"), Value::vector(Vec::new())),
            (Value::kw("bool-type"), Value::kw("merge")),
        ]));
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":bool-type has unknown value :merge")),
            "{errors:?}"
        );
    }

    #[test]
    fn shape_numbers_keep_safe_ranges() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("x"), Value::Double(3_000_000_000.0)),
            (Value::kw("rotation"), Value::Double(-3_000_000_000.0)),
            (Value::kw("opacity"), Value::Double(3_000_000_000.0)),
            (Value::kw("r1"), Value::Double(3_000_000_000.0)),
            (Value::kw("stroke-width"), Value::Double(3_000_000_000.0)),
            (
                Value::kw("strokes"),
                Value::vector([Value::map([
                    (Value::kw("stroke-color"), Value::str("#000000")),
                    (Value::kw("stroke-opacity"), Value::Double(3_000_000_000.0)),
                ])]),
            ),
            (
                Value::kw("shadow"),
                Value::vector([Value::map([
                    (Value::kw("style"), Value::kw("drop-shadow")),
                    (Value::kw("offset-x"), Value::Double(3_000_000_000.0)),
                    (Value::kw("offset-y"), Value::Double(0.0)),
                    (Value::kw("blur"), Value::Double(1.0)),
                    (Value::kw("spread"), Value::Double(0.0)),
                    (Value::kw("hidden"), Value::Bool(false)),
                    (
                        Value::kw("color"),
                        Value::map([
                            (Value::kw("color"), Value::str("#000000")),
                            (Value::kw("opacity"), Value::Double(1.0)),
                        ]),
                    ),
                ])]),
            ),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        for needle in [
            ":x is not a safe number",
            ":rotation is not a safe number",
            ":opacity is not a safe number",
            ":r1 is not a non-negative safe number",
            ":stroke-width is not a non-negative safe number",
            ":stroke-opacity is not a safe number",
            ":offset-x is not a safe number",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {dump}"
            );
        }
    }

    #[test]
    fn nilable_shape_flags_are_accepted() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("rotation"), Value::Nil),
            (Value::kw("flip-x"), Value::Nil),
            (Value::kw("flip-y"), Value::Nil),
        ]));
        assert!(validate_file_data(&data).is_empty());
    }

    #[test]
    fn svg_provenance_and_viewer_flags_are_checked() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("hide-in-viewer"), Value::str("yes")),
            (Value::kw("svg-attrs"), Value::str("x")),
            (Value::kw("svg-transform"), Value::map([])),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":hide-in-viewer is not a boolean")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":svg-attrs is not a map")),
            "{dump}"
        );
        assert!(
            !errors
                .iter()
                .any(|error| error.contains(":svg-transform is not a map")),
            "{dump}"
        );
    }

    #[test]
    fn interactions_require_action_and_animation_parts() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (
                Value::kw("interactions"),
                Value::vector([
                    Value::map([(Value::kw("action-type"), Value::kw("open-url"))]),
                    Value::map([
                        (Value::kw("action-type"), Value::kw("navigate")),
                        (Value::kw("event-type"), Value::kw("click")),
                        (
                            Value::kw("animation"),
                            Value::map([
                                (Value::kw("animation-type"), Value::kw("slide")),
                                (Value::kw("duration"), Value::Integer(300)),
                            ]),
                        ),
                    ]),
                    Value::map([
                        (Value::kw("action-type"), Value::kw("navigate")),
                        (Value::kw("event-type"), Value::kw("click")),
                        (
                            Value::kw("animation"),
                            Value::map([
                                (Value::kw("animation-type"), Value::kw("push")),
                                (Value::kw("duration"), Value::Integer(300)),
                                (Value::kw("easing"), Value::kw("linear")),
                            ]),
                        ),
                    ]),
                ]),
            ),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        for fragment in [
            ":interactions[0] has no :event-type",
            ":interactions[0] has no :url",
            ":interactions[1] :animation has no :easing",
            ":interactions[1] :animation has no :way",
            ":interactions[1] :animation has no :direction",
            ":interactions[1] :animation has no :offset-effect",
            ":interactions[2] :animation has no :direction",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(fragment)),
                "{dump}"
            );
        }
    }

    #[test]
    fn shape_base_fields_are_required() {
        let shape = Uuid::from_u128(2);
        let page = Uuid::from_u128(1);
        let mut data = valid_file();
        set_key(
            &mut data,
            "pages-index",
            Value::map([(
                Value::Uuid(page),
                Value::map([
                    (Value::kw("id"), Value::Uuid(page)),
                    (Value::kw("name"), Value::str("Page 1")),
                    (
                        Value::kw("objects"),
                        Value::map([(
                            Value::Uuid(shape),
                            Value::map([
                                (Value::kw("id"), Value::Uuid(shape)),
                                (Value::kw("type"), Value::kw("rect")),
                            ]),
                        )]),
                    ),
                ]),
            )]),
        );
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        for fragment in [
            "has no :name",
            "has no :x",
            "has no :y",
            "has no :width",
            "has no :height",
            "has no :selrect",
            "has no :points",
            "has no :transform",
            "has no :transform-inverse",
            "has no :parent-id",
            "has no :frame-id",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(fragment)),
                "{dump}"
            );
        }
    }

    #[test]
    fn base_geometry_values_are_typed() {
        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("name"), Value::Integer(1)),
            (
                Value::kw("selrect"),
                Value::map([(Value::kw("x"), Value::str("wide"))]),
            ),
            (
                Value::kw("points"),
                Value::vector([Value::map([(Value::kw("y"), Value::str("tall"))])]),
            ),
            (
                Value::kw("transform"),
                Value::map([(Value::kw("a"), Value::str("1"))]),
            ),
            (Value::kw("parent-id"), Value::str("nope")),
            (Value::kw("x"), Value::Nil),
        ]));
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        for fragment in [
            ":name is not a string",
            ":selrect :x is not a safe number",
            ":selrect has no :y",
            ":points entry :y is not a safe number",
            ":transform :a is not a safe number",
            ":transform has no :b",
            ":parent-id is not a uuid",
            ":x is not a safe number",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(fragment)),
                "{dump}"
            );
        }
    }

    #[test]
    fn nil_geometry_is_allowed_for_bool_and_path() {
        let shape = Uuid::from_u128(2);
        for kind in ["bool", "path"] {
            let data = file_with_shape(Value::map([
                (Value::kw("id"), Value::Uuid(shape)),
                (Value::kw("type"), Value::kw(kind)),
                (Value::kw("x"), Value::Nil),
                (Value::kw("y"), Value::Nil),
                (Value::kw("width"), Value::Nil),
                (Value::kw("height"), Value::Nil),
            ]));
            let errors = validate_file_data(&data);
            for key in ["x", "y", "width", "height"] {
                let prefix = format!("shape {shape} :{key}");
                assert!(
                    !errors.iter().any(|error| error.starts_with(&prefix)),
                    "{kind}: {errors:?}"
                );
            }
        }
    }

    #[test]
    fn frame_variant_fields_are_checked() {
        let shape = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(2))),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("shapes"), Value::vector([])),
            (Value::kw("variant-id"), Value::str("nope")),
            (Value::kw("variant-name"), Value::Integer(1)),
            (Value::kw("variant-error"), Value::Integer(2)),
            (Value::kw("is-variant-container"), Value::str("yes")),
        ]);
        let errors = validate_file_data(&file_with_shape(shape));
        let dump = format!("{errors:?}");
        for needle in [
            ":variant-id is not a uuid",
            ":variant-name is not a string",
            ":variant-error is not a string",
            ":is-variant-container is not a boolean",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {dump}"
            );
        }
    }

    #[test]
    fn plugin_data_and_overlay_positions_are_checked() {
        let mut data = valid_file();
        set_key(
            &mut data,
            "plugin-data",
            Value::map([
                (Value::str("not-a-keyword"), Value::map([])),
                (
                    Value::kw("my.plugin"),
                    Value::map([
                        (Value::Integer(1), Value::str("ok")),
                        (Value::str("k"), Value::Integer(2)),
                    ]),
                ),
            ]),
        );
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors.iter().any(|error| error.contains("non-keyword key")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":my.plugin contains a non-string key")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":my.plugin contains a non-string value")),
            "{dump}"
        );

        let shape = Uuid::from_u128(2);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (
                Value::kw("interactions"),
                Value::vector([Value::map([
                    (Value::kw("action-type"), Value::kw("open-overlay")),
                    (Value::kw("event-type"), Value::kw("click")),
                    (
                        Value::kw("overlay-position"),
                        Value::map([(Value::kw("x"), Value::Double(1.0))]),
                    ),
                ])]),
            ),
        ]));
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":overlay-position has no :y")),
            "{errors:?}"
        );

        let bad_shape_plugin_data = Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("plugin-data"), Value::str("nope")),
        ]);
        let errors = validate_file_data(&file_with_shape(bad_shape_plugin_data));
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":plugin-data is not a map")),
            "{errors:?}"
        );

        let bad_shape_plugin_entry = Value::map([
            (Value::kw("id"), Value::Uuid(shape)),
            (Value::kw("type"), Value::kw("rect")),
            (
                Value::kw("plugin-data"),
                Value::map([(
                    Value::kw("my.plugin"),
                    Value::map([(Value::str("k"), Value::Integer(2))]),
                )]),
            ),
        ]);
        let errors = validate_file_data(&file_with_shape(bad_shape_plugin_entry));
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":plugin-data :my.plugin contains a non-string value")),
            "{errors:?}"
        );
    }

    #[test]
    fn tokens_lib_structure_is_checked() {
        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-lib",
            Value::tagged(
                "penpot/tokens-lib/v1.4",
                Value::vector([Value::map([]), Value::map([])]),
            ),
        );
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains("has 2 parts, expected 3")),
            "{errors:?}"
        );

        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-lib",
            Value::tagged(
                "penpot/tokens-lib/v1.4",
                Value::vector([
                    Value::str("sets"),
                    Value::map([]),
                    Value::Set([Value::Integer(1)].into_iter().collect()),
                ]),
            ),
        );
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":sets is not an ordered map")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":active-themes has a non-string entry")),
            "{dump}"
        );

        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-lib",
            Value::map([
                (Value::kw("sets"), Value::ordered_map([])),
                (Value::kw("themes"), Value::ordered_map([])),
                (
                    Value::kw("active-themes"),
                    Value::Set([Value::str("/theme")].into_iter().collect()),
                ),
            ]),
        );
        let errors = validate_file_data(&data);
        assert!(
            !errors.iter().any(|error| error.contains("tokens-lib")),
            "{errors:?}"
        );

        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-lib",
            Value::map([
                (Value::kw("sets"), Value::ordered_map([])),
                (Value::kw("themes"), Value::ordered_map([])),
                (
                    Value::kw("active-themes"),
                    Value::vector([Value::str("/theme")]),
                ),
            ]),
        );
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":active-themes is not a set")),
            "{errors:?}"
        );
    }

    #[test]
    fn tokens_status_structure_is_checked() {
        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-status",
            Value::tagged(
                "penpot/tokens-status",
                Value::map([(
                    Value::kw("active-theme-ids"),
                    Value::Set([Value::str("nope")].into_iter().collect()),
                )]),
            ),
        );
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":active-theme-ids has a non-uuid entry")),
            "{errors:?}"
        );

        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-status",
            Value::tagged(
                "penpot/tokens-status",
                Value::map([(
                    Value::kw("active-set-ids"),
                    Value::vector([Value::Uuid(Uuid::from_u128(0x91))]),
                )]),
            ),
        );
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":active-set-ids is not a set")),
            "{errors:?}"
        );
    }

    #[test]
    fn token_sets_and_tokens_are_checked() {
        fn library(set: Value) -> Value {
            Value::map([
                (
                    Value::kw("sets"),
                    Value::ordered_map([(
                        Value::str("G-core"),
                        Value::ordered_map([(Value::str("S-colors"), set)]),
                    )]),
                ),
                (Value::kw("themes"), Value::ordered_map([])),
                (
                    Value::kw("active-themes"),
                    Value::Set([Value::str("/theme")].into_iter().collect()),
                ),
            ])
        }

        let token = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(0x21))),
            (Value::kw("name"), Value::str("color.primary")),
            (Value::kw("type"), Value::kw("color")),
            (Value::kw("value"), Value::str("#112233")),
        ]);
        let set = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(0x22))),
            (Value::kw("name"), Value::str("core/colors")),
            (
                Value::kw("tokens"),
                Value::ordered_map([(Value::str("color.primary"), token.clone())]),
            ),
        ]);
        let mut data = valid_file();
        set_key(&mut data, "tokens-lib", library(set));
        let errors = validate_file_data(&data);
        assert!(
            !errors.iter().any(|error| error.contains("tokens-lib")),
            "{errors:?}"
        );

        let plain_tokens = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(0x24))),
            (Value::kw("name"), Value::str("core/plain")),
            (
                Value::kw("tokens"),
                Value::map([(Value::str("color.primary"), token)]),
            ),
        ]);
        let mut data = valid_file();
        set_key(&mut data, "tokens-lib", library(plain_tokens));
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":tokens is not an ordered map")),
            "{errors:?}"
        );

        let bad_name = Value::map([
            (Value::kw("id"), Value::str("nope")),
            (Value::kw("name"), Value::str("color.primary")),
            (Value::kw("type"), Value::kw("color")),
            (Value::kw("value"), Value::str("#112233")),
        ]);
        let bad_token = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(0x23))),
            (Value::kw("name"), Value::str("color.secondary")),
            (Value::kw("type"), Value::kw("bogus")),
        ]);
        let bad_set = Value::map([
            (Value::kw("id"), Value::str("nope")),
            (Value::kw("name"), Value::str(" core / colors ")),
            (
                Value::kw("tokens"),
                Value::ordered_map([
                    (Value::str("bad name"), bad_name),
                    (Value::str("color.secondary"), bad_token),
                ]),
            ),
        ]);
        let mut data = valid_file();
        set_key(&mut data, "tokens-lib", library(bad_set));
        let errors = validate_file_data(&data);
        for needle in [
            ":id is not a uuid",
            ":name is not normalized",
            "invalid name bad name",
            ":type is not a token type",
            "has no :value",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {errors:?}"
            );
        }
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one table of token value cases")]
    fn token_values_follow_their_type_schema() {
        fn library(token: Value) -> Value {
            let set = Value::map([
                (Value::kw("id"), Value::Uuid(Uuid::from_u128(0x41))),
                (Value::kw("name"), Value::str("core/tokens")),
                (
                    Value::kw("tokens"),
                    Value::ordered_map([(Value::str("token.value"), token)]),
                ),
            ]);
            Value::map([
                (
                    Value::kw("sets"),
                    Value::ordered_map([(
                        Value::str("G-core"),
                        Value::ordered_map([(Value::str("S-tokens"), set)]),
                    )]),
                ),
                (Value::kw("themes"), Value::ordered_map([])),
                (
                    Value::kw("active-themes"),
                    Value::Set([Value::str("/theme")].into_iter().collect()),
                ),
            ])
        }

        fn token(kind: &str, value: Value) -> Value {
            Value::map([
                (Value::kw("id"), Value::Uuid(Uuid::from_u128(0x42))),
                (Value::kw("name"), Value::str("token.value")),
                (Value::kw("type"), Value::kw(kind)),
                (Value::kw("value"), value),
            ])
        }

        fn errors_for(token: Value) -> Vec<String> {
            let mut data = valid_file();
            set_key(&mut data, "tokens-lib", library(token));
            validate_file_data(&data)
        }

        let valid = [
            token("opacity", Value::str("0.5")),
            token("font-family", Value::vector([Value::str("sourcesanspro")])),
            token("font-weight", Value::str("700")),
            token("font-size", Value::str("16")),
            token(
                "typography",
                Value::map([
                    (
                        Value::kw("font-family"),
                        Value::vector([Value::str("sourcesanspro")]),
                    ),
                    (Value::kw("font-size"), Value::str("16")),
                    (Value::kw("font-weight"), Value::str("700")),
                    (Value::kw("line-height"), Value::str("120%")),
                ]),
            ),
            token(
                "shadow",
                Value::vector([Value::map([
                    (Value::kw("offset-x"), Value::str("0")),
                    (Value::kw("offset-y"), Value::str("4")),
                    (Value::kw("blur"), Value::str("8")),
                    (Value::kw("spread"), Value::str("0")),
                    (Value::kw("color"), Value::str("#000000")),
                    (Value::kw("inset"), Value::Bool(true)),
                ])]),
            ),
        ];
        for token in valid {
            let errors = errors_for(token);
            assert!(
                !errors.iter().any(|error| error.contains("token.value")),
                "{errors:?}"
            );
        }

        let invalid = [
            (
                token("opacity", Value::str("1.5")),
                "outside the opacity range",
            ),
            (
                token("font-family", Value::vector([Value::str(" ")])),
                "blank font family",
            ),
            (
                token("font-family", Value::str("sourcesanspro")),
                "not a token reference",
            ),
            (
                token("font-weight", Value::Integer(700)),
                "font-weight is not a string",
            ),
            (token("typography", Value::map([])), "empty typography map"),
            (
                token(
                    "typography",
                    Value::map([(Value::kw("line-height"), Value::str("1.2"))]),
                ),
                "line-height requires a :font-size",
            ),
            (token("shadow", Value::vector([])), "empty shadow vector"),
            (
                token(
                    "shadow",
                    Value::vector([Value::map([
                        (Value::kw("offset-x"), Value::str("0")),
                        (Value::kw("offset-y"), Value::str("4")),
                        (Value::kw("blur"), Value::str("-1")),
                        (Value::kw("spread"), Value::str("0")),
                        (Value::kw("color"), Value::str("#000000")),
                    ])]),
                ),
                "blur is negative",
            ),
        ];
        for (token, needle) in invalid {
            let errors = errors_for(token);
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {errors:?}"
            );
        }
    }

    #[test]
    fn token_themes_are_checked() {
        let theme = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(0x31))),
            (Value::kw("name"), Value::str("Dark")),
            (Value::kw("group"), Value::str("brand")),
            (Value::kw("description"), Value::str("night colors")),
            (Value::kw("is-source"), Value::Bool(true)),
            (
                Value::kw("sets"),
                Value::Set([Value::str("core/colors")].into_iter().collect()),
            ),
        ]);
        let lib = Value::map([
            (Value::kw("sets"), Value::ordered_map([])),
            (
                Value::kw("themes"),
                Value::ordered_map([(
                    Value::str("brand"),
                    Value::ordered_map([(Value::str("Dark"), theme)]),
                )]),
            ),
            (
                Value::kw("active-themes"),
                Value::Set([Value::str("/brand/Dark")].into_iter().collect()),
            ),
        ]);
        let mut data = valid_file();
        set_key(&mut data, "tokens-lib", lib);
        let errors = validate_file_data(&data);
        assert!(
            !errors.iter().any(|error| error.contains("tokens-lib")),
            "{errors:?}"
        );

        let bad_theme = Value::map([
            (Value::kw("id"), Value::str("nope")),
            (Value::kw("name"), Value::Integer(1)),
            (Value::kw("group"), Value::kw("brand")),
            (Value::kw("is-source"), Value::str("yes")),
            (
                Value::kw("sets"),
                Value::Set([Value::Integer(1)].into_iter().collect()),
            ),
            (Value::kw("modified-at"), Value::str("now")),
        ]);
        let lib = Value::map([
            (Value::kw("sets"), Value::ordered_map([])),
            (
                Value::kw("themes"),
                Value::ordered_map([(
                    Value::str("brand"),
                    Value::ordered_map([(Value::str("Dark"), bad_theme)]),
                )]),
            ),
            (
                Value::kw("active-themes"),
                Value::Set(transit::Set::default()),
            ),
        ]);
        let mut data = valid_file();
        set_key(&mut data, "tokens-lib", lib);
        let errors = validate_file_data(&data);
        for needle in [
            ":id is not a uuid",
            ":name is not a string",
            ":group is not a string",
            ":is-source is not a boolean",
            ":sets has a non-string entry",
            ":modified-at is not an instant",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {errors:?}"
            );
        }
    }

    #[test]
    fn token_theme_sets_must_be_sets() {
        let vector_sets_theme = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(0x32))),
            (Value::kw("name"), Value::str("Light")),
            (
                Value::kw("sets"),
                Value::vector([Value::str("core/colors")]),
            ),
        ]);
        let lib = Value::map([
            (Value::kw("sets"), Value::ordered_map([])),
            (
                Value::kw("themes"),
                Value::ordered_map([(
                    Value::str("brand"),
                    Value::ordered_map([(Value::str("Light"), vector_sets_theme)]),
                )]),
            ),
            (
                Value::kw("active-themes"),
                Value::Set(transit::Set::default()),
            ),
        ]);
        let mut data = valid_file();
        set_key(&mut data, "tokens-lib", lib);
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":sets is not a set")),
            "{errors:?}"
        );
    }

    #[test]
    fn token_libraries_require_ordered_maps_and_unique_set_ids() {
        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-lib",
            Value::map([
                (Value::kw("sets"), Value::map([])),
                (Value::kw("themes"), Value::ordered_map([])),
                (
                    Value::kw("active-themes"),
                    Value::Set(transit::Set::default()),
                ),
            ]),
        );
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":sets is not an ordered map")),
            "{errors:?}"
        );

        let shared = Uuid::from_u128(0x41);
        let set = |name: &str| {
            Value::map([
                (Value::kw("id"), Value::Uuid(shared)),
                (Value::kw("name"), Value::str(name)),
            ])
        };
        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-lib",
            Value::map([
                (
                    Value::kw("sets"),
                    Value::ordered_map([
                        (Value::str("S-core"), set("core")),
                        (
                            Value::str("G-group"),
                            Value::ordered_map([(Value::str("S-nested"), set("group/nested"))]),
                        ),
                    ]),
                ),
                (Value::kw("themes"), Value::ordered_map([])),
                (
                    Value::kw("active-themes"),
                    Value::Set(transit::Set::default()),
                ),
            ]),
        );
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains("repeats a token set id")),
            "{errors:?}"
        );

        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-lib",
            Value::map([
                (
                    Value::kw("sets"),
                    Value::ordered_map([(
                        Value::str("G-group"),
                        Value::map([(Value::str("S-core"), set("group/core"))]),
                    )]),
                ),
                (Value::kw("themes"), Value::ordered_map([])),
                (
                    Value::kw("active-themes"),
                    Value::Set(transit::Set::default()),
                ),
            ]),
        );
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains("is not an ordered map")),
            "{errors:?}"
        );
    }

    #[test]
    fn token_theme_paths_must_match_their_keys() {
        let theme = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(0x61))),
            (Value::kw("name"), Value::str("Light")),
            (Value::kw("group"), Value::str("other")),
        ]);
        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-lib",
            Value::map([
                (Value::kw("sets"), Value::ordered_map([])),
                (
                    Value::kw("themes"),
                    Value::ordered_map([(
                        Value::str("brand"),
                        Value::ordered_map([(Value::str("Dark"), theme)]),
                    )]),
                ),
                (
                    Value::kw("active-themes"),
                    Value::Set(transit::Set::default()),
                ),
            ]),
        );
        let errors = validate_file_data(&data);
        let dump = format!("{errors:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains("does not match its key brand")),
            "{dump}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("does not match its key Dark")),
            "{dump}"
        );
    }

    #[test]
    fn token_set_paths_must_match_their_names() {
        let set = |name: &str| {
            Value::map([
                (Value::kw("id"), Value::Uuid(Uuid::from_u128(0x71))),
                (Value::kw("name"), Value::str(name)),
            ])
        };
        let library = |sets: Value| {
            Value::map([
                (Value::kw("sets"), sets),
                (Value::kw("themes"), Value::ordered_map([])),
                (
                    Value::kw("active-themes"),
                    Value::Set(transit::Set::default()),
                ),
            ])
        };

        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-lib",
            library(Value::ordered_map([(Value::str("core"), set("core"))])),
        );
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains("unexpected set key core")),
            "{errors:?}"
        );

        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-lib",
            library(Value::ordered_map([(
                Value::str("G-group"),
                Value::ordered_map([(Value::str("S-nested"), set("other"))]),
            )])),
        );
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":name other does not match its path group/nested")),
            "{errors:?}"
        );

        let mut data = valid_file();
        set_key(
            &mut data,
            "tokens-lib",
            library(Value::ordered_map([(Value::str("G-core"), set("core"))])),
        );
        let errors = validate_file_data(&data);
        assert!(
            errors
                .iter()
                .any(|error| error.contains("is a token set under a group key")),
            "{errors:?}"
        );
    }

    fn page_with_attrs(attrs: Vec<(&str, Value)>) -> Value {
        let mut page = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(1))),
            (Value::kw("name"), Value::str("Page 1")),
            (Value::kw("objects"), Value::map([])),
        ]);
        for (key, value) in attrs {
            set_key(&mut page, key, value);
        }
        page
    }

    #[test]
    fn page_fields_are_checked() {
        let page = Uuid::from_u128(1);
        let flow = Uuid::from_u128(0x41);
        let guide = Uuid::from_u128(0x42);
        let thread = Uuid::from_u128(0x43);
        let frame = Uuid::from_u128(0x44);

        let good = page_with_attrs(vec![
            ("background", Value::str("#ffffff")),
            ("background-token", Value::str("color.bg")),
            ("pixel-grid-color", Value::str("#000")),
            ("pixel-grid-opacity", Value::Double(0.5)),
            (
                "plugin-data",
                Value::map([(
                    Value::kw("plugin-a"),
                    Value::map([(Value::str("k"), Value::str("v"))]),
                )]),
            ),
            (
                "flows",
                Value::map([(
                    Value::Uuid(flow),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(flow)),
                        (Value::kw("name"), Value::str("Onboarding")),
                        (Value::kw("starting-frame"), Value::Uuid(frame)),
                    ]),
                )]),
            ),
            (
                "guides",
                Value::map([(
                    Value::Uuid(guide),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(guide)),
                        (Value::kw("axis"), Value::kw("x")),
                        (Value::kw("position"), Value::Integer(10)),
                        (Value::kw("color"), Value::str("#ff0000")),
                    ]),
                )]),
            ),
            (
                "comment-thread-positions",
                Value::map([(
                    Value::Uuid(thread),
                    Value::map([
                        (Value::kw("frame-id"), Value::Uuid(frame)),
                        (
                            Value::kw("position"),
                            Value::map([
                                (Value::kw("x"), Value::Double(1.0)),
                                (Value::kw("y"), Value::Double(2.0)),
                            ]),
                        ),
                    ]),
                )]),
            ),
        ]);
        let mut data = valid_file();
        set_key(
            &mut data,
            "pages-index",
            Value::map([(Value::Uuid(page), good)]),
        );
        let errors = validate_file_data(&data);
        assert!(
            !errors
                .iter()
                .any(|error| error.contains("00000000-0000-0000-0000-000000000001")),
            "{errors:?}"
        );
    }

    #[test]
    fn bad_page_fields_are_reported() {
        let page = Uuid::from_u128(1);
        let flow = Uuid::from_u128(0x41);
        let guide = Uuid::from_u128(0x42);
        let thread = Uuid::from_u128(0x43);
        let frame = Uuid::from_u128(0x44);

        let bad = page_with_attrs(vec![
            ("background", Value::str("red")),
            ("background-token", Value::str("bad name")),
            ("pixel-grid-opacity", Value::str("half")),
            (
                "plugin-data",
                Value::map([(Value::kw("plugin-a"), Value::str("x"))]),
            ),
            (
                "flows",
                Value::map([(
                    Value::Uuid(flow),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(flow)),
                        (Value::kw("starting-frame"), Value::Uuid(frame)),
                    ]),
                )]),
            ),
            (
                "guides",
                Value::map([(
                    Value::Uuid(guide),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(guide)),
                        (Value::kw("axis"), Value::kw("z")),
                        (Value::kw("position"), Value::str("ten")),
                        (Value::kw("color"), Value::str("blue")),
                    ]),
                )]),
            ),
            (
                "comment-thread-positions",
                Value::map([(Value::Uuid(thread), Value::map([]))]),
            ),
        ]);
        let mut data = valid_file();
        set_key(
            &mut data,
            "pages-index",
            Value::map([(Value::Uuid(page), bad)]),
        );
        let errors = validate_file_data(&data);
        for needle in [
            ":background is not a hex color",
            ":background-token is not a token name",
            ":pixel-grid-opacity is not a safe number",
            ":flows entry has no string :name",
            ":axis is not x or y",
            ":position is not a safe number",
            ":color is not a hex color",
            ":comment-thread-positions entry has no uuid :frame-id",
            "plugin-data",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {errors:?}"
            );
        }
    }

    #[test]
    fn page_numbers_keep_integer_and_safe_ranges() {
        let page = Uuid::from_u128(1);
        let guide = Uuid::from_u128(0x42);

        let bad = page_with_attrs(vec![
            ("index", Value::Double(1.5)),
            ("pixel-grid-opacity", Value::Double(3_000_000_000.0)),
            (
                "guides",
                Value::map([(
                    Value::Uuid(guide),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(guide)),
                        (Value::kw("axis"), Value::kw("y")),
                        (Value::kw("position"), Value::Double(-3_000_000_000.0)),
                    ]),
                )]),
            ),
            (
                "default-grids",
                Value::map([(
                    Value::kw("square"),
                    Value::map([
                        (
                            Value::kw("color"),
                            Value::map([
                                (Value::kw("color"), Value::str("#ffffff")),
                                (Value::kw("opacity"), Value::Double(3_000_000_000.0)),
                            ]),
                        ),
                        (Value::kw("size"), Value::Double(3_000_000_000.0)),
                    ]),
                )]),
            ),
        ]);
        let mut data = valid_file();
        set_key(
            &mut data,
            "pages-index",
            Value::map([(Value::Uuid(page), bad)]),
        );
        let errors = validate_file_data(&data);
        for needle in [
            ":index is not an integer",
            ":pixel-grid-opacity is not a safe number",
            ":guides entry :position is not a safe number",
            ":default-grids :square :size is not a safe number",
            ":default-grids :square :color :opacity is not a safe number",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {errors:?}"
            );
        }
    }

    #[test]
    fn container_path_and_modified_at_are_checked() {
        let page = Uuid::from_u128(1);

        let good = page_with_attrs(vec![
            ("path", Value::str("pages/one")),
            ("modified-at", Value::Instant(1_700_000_000_000)),
        ]);
        let mut data = valid_file();
        set_key(
            &mut data,
            "pages-index",
            Value::map([(Value::Uuid(page), good)]),
        );
        let errors = validate_file_data(&data);
        assert!(
            !errors
                .iter()
                .any(|error| error.contains("00000000-0000-0000-0000-000000000001")),
            "{errors:?}"
        );

        let nil_path = page_with_attrs(vec![
            ("path", Value::Nil),
            (
                "modified-at",
                Value::VerboseInstant("2026-01-01T00:00:00Z".to_owned()),
            ),
        ]);
        let mut data = valid_file();
        set_key(
            &mut data,
            "pages-index",
            Value::map([(Value::Uuid(page), nil_path)]),
        );
        let errors = validate_file_data(&data);
        assert!(
            !errors
                .iter()
                .any(|error| error.contains("00000000-0000-0000-0000-000000000001")),
            "{errors:?}"
        );

        let bad = page_with_attrs(vec![
            ("path", Value::Integer(1)),
            ("modified-at", Value::str("now")),
        ]);
        let mut data = valid_file();
        set_key(
            &mut data,
            "pages-index",
            Value::map([(Value::Uuid(page), bad)]),
        );
        let errors = validate_file_data(&data);
        for needle in [":path is not a string", ":modified-at is not an instant"] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {errors:?}"
            );
        }
    }

    #[test]
    fn default_grids_are_checked() {
        let page = Uuid::from_u128(1);
        let color = || {
            Value::map([
                (Value::kw("color"), Value::str("#ffffff")),
                (Value::kw("opacity"), Value::Double(0.4)),
            ])
        };

        let good = page_with_attrs(vec![(
            "default-grids",
            Value::map([
                (
                    Value::kw("square"),
                    Value::map([
                        (Value::kw("size"), Value::Integer(16)),
                        (Value::kw("color"), color()),
                    ]),
                ),
                (
                    Value::kw("row"),
                    Value::map([
                        (Value::kw("type"), Value::kw("stretch")),
                        (Value::kw("size"), Value::Integer(12)),
                        (Value::kw("gutter"), Value::Integer(8)),
                        (Value::kw("color"), color()),
                    ]),
                ),
            ]),
        )]);
        let mut data = valid_file();
        set_key(
            &mut data,
            "pages-index",
            Value::map([(Value::Uuid(page), good)]),
        );
        let errors = validate_file_data(&data);
        assert!(
            !errors.iter().any(|error| error.contains(":default-grids")),
            "{errors:?}"
        );

        let bad = page_with_attrs(vec![(
            "default-grids",
            Value::map([
                (
                    Value::kw("square"),
                    Value::map([
                        (Value::kw("size"), Value::Integer(0)),
                        (
                            Value::kw("color"),
                            Value::map([(Value::kw("color"), Value::str("#fff"))]),
                        ),
                    ]),
                ),
                (
                    Value::kw("column"),
                    Value::map([
                        (Value::kw("type"), Value::kw("bogus")),
                        (Value::kw("size"), Value::Double(0.5)),
                        (Value::kw("gutter"), Value::str("big")),
                        (Value::kw("color"), color()),
                    ]),
                ),
            ]),
        )]);
        let mut data = valid_file();
        set_key(
            &mut data,
            "pages-index",
            Value::map([(Value::Uuid(page), bad)]),
        );
        let errors = validate_file_data(&data);
        for needle in [
            ":default-grids :square :size is below 0.01",
            ":default-grids :square :color has no :opacity",
            ":default-grids :column :type has unknown value :bogus",
            ":default-grids :column :size is below 1",
            ":default-grids :column :gutter is not a safe number",
        ] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {errors:?}"
            );
        }
    }

    #[test]
    fn nil_grid_sizes_are_allowed() {
        let color = || {
            Value::map([
                (Value::kw("color"), Value::str("#ffffff")),
                (Value::kw("opacity"), Value::Double(0.4)),
            ])
        };
        let grid = Value::map([
            (Value::kw("type"), Value::kw("square")),
            (Value::kw("display"), Value::Bool(true)),
            (
                Value::kw("params"),
                Value::map([
                    (Value::kw("size"), Value::Nil),
                    (Value::kw("color"), color()),
                ]),
            ),
        ]);
        let data = file_with_shape(Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(2))),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("shapes"), Value::vector([])),
            (Value::kw("grids"), Value::vector([grid])),
        ]));
        let errors = validate_file_data(&data);
        assert!(
            !errors.iter().any(|error| error.contains(":grids")),
            "{errors:?}"
        );

        let page = Uuid::from_u128(1);
        let mut data = valid_file();
        set_key(
            &mut data,
            "pages-index",
            Value::map([(
                Value::Uuid(page),
                Value::map([
                    (Value::kw("id"), Value::Uuid(page)),
                    (Value::kw("name"), Value::str("Page 1")),
                    (Value::kw("objects"), Value::map([])),
                    (
                        Value::kw("default-grids"),
                        Value::map([(
                            Value::kw("column"),
                            Value::map([
                                (Value::kw("type"), Value::kw("stretch")),
                                (Value::kw("size"), Value::Nil),
                                (Value::kw("margin"), Value::Nil),
                                (Value::kw("color"), color()),
                            ]),
                        )]),
                    ),
                ]),
            )]),
        );
        let errors = validate_file_data(&data);
        assert!(
            !errors.iter().any(|error| error.contains(":default-grids")),
            "{errors:?}"
        );
    }

    #[test]
    fn shape_page_id_and_touched_are_checked() {
        let shape = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(2))),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("page-id"), Value::Uuid(Uuid::from_u128(1))),
            (
                Value::kw("touched"),
                Value::Set(
                    [Value::kw("fill-group"), Value::kw("geometry")]
                        .into_iter()
                        .collect(),
                ),
            ),
        ]);
        let data = file_with_shape(shape);
        let errors = validate_file_data(&data);
        assert!(
            !errors.iter().any(|error| error.contains("shape ")),
            "{errors:?}"
        );

        let nil_touched = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(2))),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("touched"), Value::Nil),
        ]);
        let data = file_with_shape(nil_touched);
        let errors = validate_file_data(&data);
        assert!(
            !errors.iter().any(|error| error.contains(":touched")),
            "{errors:?}"
        );

        let bad = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(2))),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("page-id"), Value::str("nope")),
            (
                Value::kw("touched"),
                Value::Set([Value::Integer(1)].into_iter().collect()),
            ),
        ]);
        let data = file_with_shape(bad);
        let errors = validate_file_data(&data);
        for needle in [":page-id is not a uuid", ":touched has a non-keyword entry"] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {errors:?}"
            );
        }

        let vector_touched = Value::map([
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(2))),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("touched"), Value::vector([Value::kw("geometry")])),
        ]);
        let errors = validate_file_data(&file_with_shape(vector_touched));
        assert!(
            errors
                .iter()
                .any(|error| error.contains(":touched is not a set")),
            "{errors:?}"
        );
    }

    #[test]
    fn validate_shape_checks_base_fields_without_a_container() {
        let id = Uuid::from_u128(7);
        let shape = with_base_attrs(Value::map([
            (Value::kw("id"), Value::Uuid(id)),
            (Value::kw("type"), Value::kw("rect")),
        ]));
        assert_eq!(validate_shape(&shape), Vec::<String>::new(), "{shape:?}");

        let broken = Value::map([
            (Value::kw("id"), Value::Uuid(id)),
            (Value::kw("type"), Value::kw("rect")),
        ]);
        let errors = validate_shape(&broken);
        for needle in ["has no :selrect", "has no :parent-id", "has no :name"] {
            assert!(
                errors.iter().any(|error| error.contains(needle)),
                "missing {needle}: {errors:?}"
            );
        }

        let errors = validate_shape(&Value::str("nope"));
        assert_eq!(errors, vec!["shape is not a map".to_owned()]);

        let errors = validate_shape(&Value::map([(Value::kw("type"), Value::kw("rect"))]));
        assert_eq!(errors, vec!["shape has no uuid :id".to_owned()]);
    }
}
