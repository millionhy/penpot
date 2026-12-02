//! Structural schema checks for decoded file data.
//!
//! `ctf/check-file-data` validates the decoded map against the full malli
//! `schema:data`. This module ports the invariants that do not need the malli
//! registry: required top-level keys, UUID-keyed containers, matching
//! container ids and the basic shape field types. Deeper schema checks stay
//! with the future malli port.

use errors::Cause;
use transit::Value;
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
    if let Some(source) = map.get_kw("tokens-source") {
        if source.as_uuid().is_none() {
            errors.push("tokens-source is not a uuid".to_owned());
        }
    }
    errors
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
    for key in ["parent-id", "frame-id"] {
        if let Some(value) = shape.get_kw(key) {
            if value.as_uuid().is_none() {
                errors.push(format!("shape {id} :{key} is not a uuid"));
            }
        }
    }
    check_shape_fields(id, shape, errors);
}

fn check_shape_fields(id: Uuid, shape: &transit::Map, errors: &mut Vec<String>) {
    for key in ["x", "y", "width", "height", "rotation"] {
        if let Some(value) = shape.get_kw(key) {
            if !matches!(value, Value::Integer(_)) && value.as_f64().is_none() {
                errors.push(format!("shape {id} :{key} is not a number"));
            }
        }
    }
    if let Some(name) = shape.get_kw("name") {
        if name.as_str().is_none() {
            errors.push(format!("shape {id} :name is not a string"));
        }
    }
    match shape.get_kw("type") {
        Some(value) if value.as_keyword().is_some() => {}
        Some(_) => errors.push(format!("shape {id} :type is not a keyword")),
        None => errors.push(format!("shape {id} has no :type")),
    }
    for key in ["component-id", "component-file", "shape-ref"] {
        if let Some(value) = shape.get_kw(key) {
            if !value.is_nil() && value.as_uuid().is_none() {
                errors.push(format!("shape {id} :{key} is not a uuid"));
            }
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
    for key in ["fills", "strokes"] {
        if let Some(paints) = shape.get_kw(key) {
            match paints.items() {
                Some(items) => {
                    if items.iter().any(|item| item.as_map().is_none()) {
                        errors.push(format!("shape {id} :{key} has a non-map entry"));
                    }
                }
                None => errors.push(format!("shape {id} :{key} is not a collection")),
            }
        }
    }
    if let Some(selrect) = shape.get_kw("selrect") {
        check_geometry(id, "selrect", selrect, errors);
    }
    if let Some(points) = shape.get_kw("points") {
        match points.items() {
            Some(items) => {
                for item in items {
                    check_geometry(id, "points", item, errors);
                }
            }
            None => errors.push(format!("shape {id} :points is not a collection")),
        }
    }
    for key in [
        "hidden",
        "blocked",
        "locked",
        "masked-group",
        "proportion-lock",
        "flip-x",
        "flip-y",
    ] {
        if let Some(value) = shape.get_kw(key) {
            if !matches!(value, Value::Bool(_)) {
                errors.push(format!("shape {id} :{key} is not a boolean"));
            }
        }
    }
    for key in [
        "blend-mode",
        "constraints-h",
        "constraints-v",
        "layout-item-h-sizing",
        "layout-item-v-sizing",
        "layout-item-align-self",
    ] {
        if let Some(value) = shape.get_kw(key) {
            if !value.is_nil() && value.as_keyword().is_none() {
                errors.push(format!("shape {id} :{key} is not a keyword"));
            }
        }
    }
    for key in ["opacity", "r1", "r2", "r3", "r4", "stroke-width"] {
        if let Some(value) = shape.get_kw(key) {
            if !matches!(value, Value::Integer(_)) && value.as_f64().is_none() {
                errors.push(format!("shape {id} :{key} is not a number"));
            }
        }
    }
    if let Some(blur) = shape.get_kw("blur") {
        check_blur(id, blur, errors);
    }
}

/// Check the `x`/`y`/`width`/`height` fields of one geometry map.
fn check_geometry(shape: Uuid, field: &str, value: &Value, errors: &mut Vec<String>) {
    let Some(map) = value.as_map() else {
        errors.push(format!("shape {shape} :{field} is not a map"));
        return;
    };
    for key in ["x", "y", "width", "height"] {
        if let Some(value) = map.get_kw(key) {
            if !matches!(value, Value::Integer(_)) && value.as_f64().is_none() {
                errors.push(format!("shape {shape} :{field} :{key} is not a number"));
            }
        }
    }
}

/// `:blur` is a map with an optional keyword type and numeric value.
fn check_blur(shape: Uuid, value: &Value, errors: &mut Vec<String>) {
    let Some(map) = value.as_map() else {
        errors.push(format!("shape {shape} :blur is not a map"));
        return;
    };
    if let Some(kind) = map.get_kw("type") {
        if kind.as_keyword().is_none() {
            errors.push(format!("shape {shape} :blur :type is not a keyword"));
        }
    }
    if let Some(amount) = map.get_kw("value") {
        if !matches!(amount, Value::Integer(_)) && amount.as_f64().is_none() {
            errors.push(format!("shape {shape} :blur :value is not a number"));
        }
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
            if plain.as_str().is_none() {
                errors.push(format!("color {id} :color is not a string"));
            }
        }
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
                                Value::map([
                                    (Value::kw("id"), Value::Uuid(shape)),
                                    (Value::kw("type"), Value::kw("rect")),
                                    (Value::kw("x"), Value::Integer(0)),
                                    (Value::kw("width"), Value::Double(10.0)),
                                ]),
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
            ]),
        )]);
        set_key(&mut data, "colors", colors);
        let errors = validate_file_data(&data);
        assert!(errors.iter().any(|error| error.contains("exactly one of")));
        assert!(errors
            .iter()
            .any(|error| error.contains("opacity is not between")));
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
        assert!(errors.iter().any(|error| error.contains(":points :y")));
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
            .any(|error| error.contains(":opacity is not a number")));
        assert!(errors.iter().any(|error| error.contains(":blur :type")));
        assert!(errors.iter().any(|error| error.contains(":blur :value")));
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
}
