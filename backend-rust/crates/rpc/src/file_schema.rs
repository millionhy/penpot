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
    for key in ["x", "y", "width", "height", "rotation"] {
        if let Some(value) = shape.get_kw(key) {
            if !matches!(value, Value::Integer(_)) && value.as_f64().is_none() {
                errors.push(format!("shape {id} :{key} is not a number"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        ])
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
