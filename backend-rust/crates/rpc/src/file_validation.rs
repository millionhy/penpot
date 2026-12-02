//! Referential integrity validation for `update-file` (M214).
//!
//! Ports the page and component checks of
//! `app.common.files.validate/validate-file-affected` that do not need
//! external library files. The command runs this after applying the
//! changes and before persisting, under the `file-validation` flag.
//!
//! Component instance contexts are not checked yet; a shape with a
//! `:component-id` only gets the structural head check. This keeps the
//! pass from inventing errors for data it cannot resolve.

use std::collections::{BTreeSet, HashMap, HashSet};

use errors::Cause;
use transit::{Map, Value};
use uuid::Uuid;

/// `uuid/zero`, the id of the root frame of every page.
const ROOT_ID: Uuid = Uuid::nil();

/// Shape change types that carry a page or component scope.
const SHAPE_CHANGE_TYPES: [&str; 7] = [
    "add-obj",
    "mod-obj",
    "del-obj",
    "fix-obj",
    "mov-objects",
    "reorder-children",
    "reg-objects",
];

/// `extract-affected-ids`: the pages and components a batch touched.
#[must_use]
pub fn extract_affected_ids(changes: &[Value]) -> (BTreeSet<Uuid>, BTreeSet<Uuid>) {
    let mut page_ids = BTreeSet::new();
    let mut component_ids = BTreeSet::new();
    for change in changes {
        let Some(kind) = change.get_kw("type").and_then(Value::as_keyword) else {
            continue;
        };
        if SHAPE_CHANGE_TYPES.contains(&kind) {
            if let Some(page_id) = change.get_kw("page-id").and_then(Value::as_uuid) {
                page_ids.insert(page_id);
            }
            if let Some(component_id) = change.get_kw("component-id").and_then(Value::as_uuid) {
                component_ids.insert(component_id);
            }
        } else if kind == "add-page" || kind == "mod-page" {
            if let Some(id) = change.get_kw("id").and_then(Value::as_uuid) {
                page_ids.insert(id);
            }
        } else if kind == "restore-component" {
            if let Some(page_id) = change.get_kw("page-id").and_then(Value::as_uuid) {
                page_ids.insert(page_id);
            }
            if let Some(id) = change.get_kw("id").and_then(Value::as_uuid) {
                component_ids.insert(id);
            }
        } else if kind == "add-component" || kind == "mod-component" {
            if let Some(id) = change.get_kw("id").and_then(Value::as_uuid) {
                component_ids.insert(id);
            }
        }
    }
    (page_ids, component_ids)
}

/// Validate the pages and components touched by `changes`.
///
/// Returns the error maps of `validate-file-affected`; an empty vector
/// means the file passes. Files without `components/v2` are skipped,
/// matching the Clojure `when`.
#[must_use]
pub fn validate_affected(
    file_id: Uuid,
    features: &[String],
    data: &Value,
    changes: &[Value],
) -> Vec<Value> {
    if !features.iter().any(|feature| feature == "components/v2") {
        return Vec::new();
    }

    let (page_ids, component_ids) = extract_affected_ids(changes);
    let mut errors = Vec::new();

    if let Some(pages) = data.get_kw("pages-index").and_then(Value::as_map) {
        for (key, page) in pages.iter() {
            let Some(page_id) = key.as_uuid() else {
                continue;
            };
            if page.is_nil() || !page_ids.contains(&page_id) {
                continue;
            }
            validate_page(file_id, page_id, page, &mut errors);
        }
    }

    if !component_ids.is_empty() {
        if let Some(components) = data.get_kw("components").and_then(Value::as_map) {
            for (key, component) in components.iter() {
                let Some(component_id) = key.as_uuid() else {
                    continue;
                };
                if component_ids.contains(&component_id) {
                    check_component(file_id, component, &mut errors);
                }
            }
        }
    }

    errors
}

/// `validate-file-affected!`: turn the first non-empty error list into
/// the `referential-integrity` validation cause.
#[must_use]
pub fn referential_integrity(file_id: Uuid, errors: Vec<Value>) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("referential-integrity")),
        (
            Value::kw("hint"),
            Value::str("error on validating file referential integrity"),
        ),
        (Value::kw("file-id"), Value::Uuid(file_id)),
        (Value::kw("details"), Value::vector(errors)),
    ]))
}

fn validate_page(file_id: Uuid, page_id: Uuid, page: &Value, errors: &mut Vec<Value>) {
    let Some(objects) = page.get_kw("objects").and_then(Value::as_map) else {
        return;
    };
    let children = build_children_sets(objects);
    let mut validator = Validator {
        file_id,
        page_id,
        objects,
        children,
        errors: Vec::new(),
    };

    let mut visited = BTreeSet::new();
    validator.check_shape(ROOT_ID, &mut visited);

    let orphans: Vec<Uuid> = objects
        .iter()
        .filter_map(|(key, shape)| {
            let id = key.as_uuid()?;
            if id == ROOT_ID {
                return None;
            }
            let parent = shape.get_kw("parent-id").and_then(Value::as_uuid);
            if parent.is_some_and(|parent| objects.get(&Value::Uuid(parent)).is_some()) {
                None
            } else {
                Some(id)
            }
        })
        .collect();
    for id in orphans {
        validator.check_shape(id, &mut visited);
    }

    errors.extend(validator.errors);
}

struct Validator<'a> {
    file_id: Uuid,
    page_id: Uuid,
    objects: &'a Map,
    children: HashMap<Uuid, HashSet<Uuid>>,
    errors: Vec<Value>,
}

impl Validator<'_> {
    fn check_shape(&mut self, id: Uuid, visited: &mut BTreeSet<Uuid>) {
        if !visited.insert(id) {
            return;
        }
        let Some(shape) = self.objects.get(&Value::Uuid(id)).cloned() else {
            return;
        };

        self.check_geometry(&shape);
        self.check_parent_children(&shape);
        self.check_frame(&shape);
        self.check_instance_head(&shape);
        self.check_duplicate_swap_slot(&shape);
        self.check_valid_touched(&shape);

        let children: Vec<Uuid> = shape
            .get_kw("shapes")
            .and_then(Value::items)
            .unwrap_or_default()
            .into_iter()
            .filter_map(Value::as_uuid)
            .collect();
        for child in children {
            self.check_shape(child, visited);
        }
    }

    fn check_geometry(&mut self, shape: &Value) {
        let kind = shape.get_kw("type").and_then(Value::as_keyword);
        if matches!(kind, Some("path" | "bool")) {
            return;
        }
        let missing = ["x", "y", "width", "height", "selrect", "points"]
            .into_iter()
            .any(|key| shape.get_kw(key).is_none_or(Value::is_nil));
        if missing {
            self.report(
                shape,
                "invalid-geometry",
                "Shape geometry is invalid",
                Vec::new(),
            );
        }
    }

    fn check_parent_children(&mut self, shape: &Value) {
        let Some(shape_id) = shape.get_kw("id").and_then(Value::as_uuid) else {
            return;
        };
        let parent_id = shape.get_kw("parent-id").and_then(Value::as_uuid);
        let parent = parent_id
            .and_then(|id| self.objects.get(&Value::Uuid(id)))
            .cloned();
        let Some(parent) = parent else {
            let hint = format!(
                "Parent {} not found",
                parent_id.map_or_else(|| "nil".to_owned(), |id| id.to_string())
            );
            self.report(shape, "parent-not-found", &hint, Vec::new());
            return;
        };

        if shape_id != ROOT_ID && !parent_has_child(&parent, shape_id) {
            self.report(
                shape,
                "child-not-in-parent",
                &format!("Shape {shape_id} not in parent's children list"),
                Vec::new(),
            );
        }

        let children: Vec<Value> = shape
            .get_kw("shapes")
            .and_then(Value::items)
            .unwrap_or_default()
            .into_iter()
            .cloned()
            .collect();
        let mut seen = HashSet::new();
        if children.iter().any(|child| !seen.insert(child.clone())) {
            self.report(
                shape,
                "duplicated-children",
                &format!("Shape {shape_id} has duplicated children"),
                Vec::new(),
            );
        }

        for child in &children {
            let Some(child_id) = child.as_uuid() else {
                continue;
            };
            match self.objects.get(child).cloned() {
                None => self.report(
                    shape,
                    "child-not-found",
                    &format!("Child {child_id} not found in parent {shape_id}"),
                    vec![
                        ("parent-id", Value::Uuid(shape_id)),
                        ("child-id", Value::Uuid(child_id)),
                    ],
                ),
                Some(child) => {
                    if child.get_kw("parent-id").and_then(Value::as_uuid) != Some(shape_id) {
                        self.report(
                            &child,
                            "invalid-parent",
                            &format!("Child {child_id} has invalid parent {shape_id}"),
                            vec![("parent-id", Value::Uuid(shape_id))],
                        );
                    }
                }
            }
        }
    }

    fn check_frame(&mut self, shape: &Value) {
        let frame_id = shape.get_kw("frame-id").and_then(Value::as_uuid);
        let Some(frame) = frame_id
            .and_then(|id| self.objects.get(&Value::Uuid(id)))
            .cloned()
        else {
            let hint = format!(
                "Frame {} not found",
                frame_id.map_or_else(|| "nil".to_owned(), |id| id.to_string())
            );
            self.report(shape, "frame-not-found", &hint, Vec::new());
            return;
        };
        if frame.get_kw("type").and_then(Value::as_keyword) != Some("frame") {
            self.report(
                shape,
                "invalid-frame",
                &format!(
                    "Frame {} is not actually a frame",
                    frame_id.map_or_else(|| "nil".to_owned(), |id| id.to_string())
                ),
                Vec::new(),
            );
            return;
        }

        let parent = shape
            .get_kw("parent-id")
            .and_then(Value::as_uuid)
            .and_then(|id| self.objects.get(&Value::Uuid(id)));
        let parent = parent.cloned();
        let Some(parent) = parent else {
            return;
        };
        if parent.get_kw("type").and_then(Value::as_keyword) == Some("frame") {
            if frame_id != parent.get_kw("id").and_then(Value::as_uuid) {
                let parent_id = parent
                    .get_kw("id")
                    .and_then(Value::as_uuid)
                    .map_or_else(|| "nil".to_owned(), |id| id.to_string());
                self.report(
                    shape,
                    "invalid-frame",
                    &format!("Frame-id should point to parent {parent_id}"),
                    Vec::new(),
                );
            }
        } else if frame_id != parent.get_kw("frame-id").and_then(Value::as_uuid) {
            self.report(
                shape,
                "invalid-frame",
                &format!(
                    "Frame-id should point to parent frame {}",
                    parent
                        .get_kw("frame-id")
                        .and_then(Value::as_uuid)
                        .map_or_else(|| "nil".to_owned(), |id| id.to_string())
                ),
                Vec::new(),
            );
        }
    }

    fn check_instance_head(&mut self, shape: &Value) {
        if shape.get_kw("component-id").is_none_or(Value::is_nil) {
            return;
        }
        if shape.get_kw("type").and_then(Value::as_keyword) != Some("frame") {
            self.report(
                shape,
                "instance-head-not-frame",
                "Instance head should be a frame",
                Vec::new(),
            );
        }
    }

    fn check_duplicate_swap_slot(&mut self, shape: &Value) {
        let Some(shape_id) = shape.get_kw("id").and_then(Value::as_uuid) else {
            return;
        };
        let child_ids: Vec<Uuid> = self
            .children
            .get(&shape_id)
            .map(|children| children.iter().copied().collect())
            .unwrap_or_default();
        if child_ids.is_empty() {
            return;
        }
        let mut slots = HashSet::new();
        for child in child_ids {
            let Some(child) = self.objects.get(&Value::Uuid(child)).cloned() else {
                continue;
            };
            if let Some(slot) = swap_slot(&child) {
                if !slots.insert(slot) {
                    self.report(
                        shape,
                        "duplicate-slot",
                        "This shape has children with the same swap slot",
                        Vec::new(),
                    );
                    return;
                }
            }
        }
    }

    fn check_valid_touched(&mut self, shape: &Value) {
        let touched: Vec<String> = shape
            .get_kw("touched")
            .and_then(Value::items)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| value.as_keyword().map(str::to_owned))
            .filter(|group| !group.starts_with("swap-slot-"))
            .collect();
        let content = touched.iter().any(|group| group == "content-group");
        let text = touched.iter().any(|group| {
            matches!(
                group.as_str(),
                "text-content-text" | "text-content-attribute" | "text-content-structure"
            )
        });
        if text && !content {
            self.report(
                shape,
                "invalid-text-touched",
                "This thape has text type touched but not content touched",
                Vec::new(),
            );
        }
    }

    fn report(&mut self, shape: &Value, code: &str, hint: &str, args: Vec<(&str, Value)>) {
        self.errors.push(report_error(
            self.file_id,
            Some(self.page_id),
            shape.get_kw("id").and_then(Value::as_uuid),
            code,
            hint,
            args,
        ));
    }
}

fn check_component(file_id: Uuid, component: &Value, errors: &mut Vec<Value>) {
    let deleted = component
        .get_kw("deleted")
        .is_some_and(|value| matches!(value, Value::Bool(true)));
    if let Some(objects_value) = component.get_kw("objects") {
        if objects_value.is_nil() {
            errors.push(report_error(
                file_id,
                None,
                None,
                "component-nil-objects-not-allowed",
                "Objects list cannot be nil",
                Vec::new(),
            ));
        } else if let Some(objects) = objects_value.as_map() {
            if !deleted && !objects.is_empty() {
                errors.push(report_error(
                    file_id,
                    None,
                    None,
                    "non-deleted-component-cannot-have-objects",
                    "A non-deleted component cannot have shapes inside",
                    Vec::new(),
                ));
            }
            if deleted {
                check_component_swap_slot(file_id, component, objects, errors);
                check_ref_cycles(file_id, objects, errors);
            }
        }
    }
}

fn check_component_swap_slot(
    file_id: Uuid,
    component: &Value,
    objects: &Map,
    errors: &mut Vec<Value>,
) {
    let main_id = component
        .get_kw("main-instance-id")
        .and_then(Value::as_uuid);
    let Some(main) = main_id.and_then(|id| objects.get(&Value::Uuid(id))) else {
        return;
    };
    let mut slots = HashSet::new();
    let duplicate = main
        .get_kw("shapes")
        .and_then(Value::items)
        .unwrap_or_default()
        .into_iter()
        .filter_map(Value::as_uuid)
        .filter_map(|id| objects.get(&Value::Uuid(id)))
        .filter_map(swap_slot)
        .any(|slot| !slots.insert(slot));
    if duplicate {
        errors.push(report_error(
            file_id,
            None,
            None,
            "component-duplicate-slot",
            "This deleted component has children with the same swap slot",
            Vec::new(),
        ));
    }
}

fn check_ref_cycles(file_id: Uuid, objects: &Map, errors: &mut Vec<Value>) {
    let cycles: Vec<Value> = objects
        .iter()
        .filter_map(|(key, shape)| {
            let id = key.as_uuid()?;
            if shape.get_kw("shape-ref").and_then(Value::as_uuid) == Some(id) {
                Some(Value::Uuid(id))
            } else {
                None
            }
        })
        .collect();
    if !cycles.is_empty() {
        errors.push(report_error(
            file_id,
            None,
            None,
            "shape-ref-cycle",
            "This deleted component has shapes with shape-ref pointing to self",
            vec![("cycles-ids", Value::vector(cycles))],
        ));
    }
}

fn build_children_sets(objects: &Map) -> HashMap<Uuid, HashSet<Uuid>> {
    let mut children = HashMap::new();
    for (key, shape) in objects.iter() {
        let Some(id) = key.as_uuid() else {
            continue;
        };
        let ids: HashSet<Uuid> = shape
            .get_kw("shapes")
            .and_then(Value::items)
            .unwrap_or_default()
            .into_iter()
            .filter_map(Value::as_uuid)
            .collect();
        if !ids.is_empty() {
            children.insert(id, ids);
        }
    }
    children
}

fn parent_has_child(parent: &Value, child: Uuid) -> bool {
    parent
        .get_kw("shapes")
        .and_then(Value::items)
        .unwrap_or_default()
        .into_iter()
        .filter_map(Value::as_uuid)
        .any(|id| id == child)
}

fn swap_slot(shape: &Value) -> Option<Uuid> {
    shape
        .get_kw("touched")
        .and_then(Value::items)
        .unwrap_or_default()
        .into_iter()
        .filter_map(Value::as_keyword)
        .find_map(|group| group.strip_prefix("swap-slot-"))
        .and_then(|value| Uuid::parse_str(value).ok())
}

fn report_error(
    file_id: Uuid,
    page_id: Option<Uuid>,
    shape_id: Option<Uuid>,
    code: &str,
    hint: &str,
    args: Vec<(&str, Value)>,
) -> Value {
    let mut entries = vec![
        (Value::kw("code"), Value::kw(code)),
        (Value::kw("hint"), Value::str(hint)),
        (Value::kw("file-id"), Value::Uuid(file_id)),
    ];
    if let Some(page_id) = page_id {
        entries.push((Value::kw("page-id"), Value::Uuid(page_id)));
    }
    if let Some(shape_id) = shape_id {
        entries.push((Value::kw("shape-id"), Value::Uuid(shape_id)));
    }
    if !args.is_empty() {
        entries.push((
            Value::kw("args"),
            Value::map(args.into_iter().map(|(key, value)| (Value::kw(key), value))),
        ));
    }
    Value::map(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: Uuid = Uuid::from_u128(1);
    const PAGE: Uuid = Uuid::from_u128(2);
    const FEATURES: [&str; 1] = ["components/v2"];

    fn geometry() -> Vec<(Value, Value)> {
        vec![
            (Value::kw("x"), Value::Integer(0)),
            (Value::kw("y"), Value::Integer(0)),
            (Value::kw("width"), Value::Integer(10)),
            (Value::kw("height"), Value::Integer(10)),
            (
                Value::kw("selrect"),
                Value::map([
                    (Value::kw("x"), Value::Integer(0)),
                    (Value::kw("y"), Value::Integer(0)),
                    (Value::kw("width"), Value::Integer(10)),
                    (Value::kw("height"), Value::Integer(10)),
                ]),
            ),
            (Value::kw("points"), Value::vector(Vec::new())),
        ]
    }

    fn frame(id: Uuid, parent: Uuid, children: &[Uuid]) -> Value {
        let mut entries = vec![
            (Value::kw("id"), Value::Uuid(id)),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("parent-id"), Value::Uuid(parent)),
            (Value::kw("frame-id"), Value::Uuid(parent)),
            (
                Value::kw("shapes"),
                Value::vector(children.iter().copied().map(Value::Uuid)),
            ),
        ];
        entries.extend(geometry());
        Value::map(entries)
    }

    fn rect(id: Uuid, parent: Uuid, frame_id: Uuid) -> Value {
        let mut entries = vec![
            (Value::kw("id"), Value::Uuid(id)),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("parent-id"), Value::Uuid(parent)),
            (Value::kw("frame-id"), Value::Uuid(frame_id)),
            (Value::kw("shapes"), Value::vector(Vec::new())),
        ];
        entries.extend(geometry());
        Value::map(entries)
    }

    fn file_data(objects: impl IntoIterator<Item = (Uuid, Value)>) -> Value {
        Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(PAGE),
                    Value::map([(
                        Value::kw("objects"),
                        Value::map(
                            objects
                                .into_iter()
                                .map(|(id, shape)| (Value::Uuid(id), shape)),
                        ),
                    )]),
                )]),
            ),
            (Value::kw("components"), Value::map(Vec::new())),
        ])
    }

    fn page_change() -> Value {
        Value::map([
            (Value::kw("type"), Value::kw("mod-obj")),
            (Value::kw("page-id"), Value::Uuid(PAGE)),
        ])
    }

    fn validate(data: &Value) -> Vec<Value> {
        validate_affected(FILE, &FEATURES.map(str::to_owned), data, &[page_change()])
    }

    fn codes(errors: &[Value]) -> Vec<String> {
        errors
            .iter()
            .filter_map(|error| error.get_kw("code").and_then(Value::as_keyword))
            .map(str::to_owned)
            .collect()
    }

    fn valid_objects() -> Vec<(Uuid, Value)> {
        vec![
            (ROOT_ID, frame(ROOT_ID, ROOT_ID, &[Uuid::from_u128(10)])),
            (
                Uuid::from_u128(10),
                frame(Uuid::from_u128(10), ROOT_ID, &[Uuid::from_u128(11)]),
            ),
            (
                Uuid::from_u128(11),
                rect(
                    Uuid::from_u128(11),
                    Uuid::from_u128(10),
                    Uuid::from_u128(10),
                ),
            ),
        ]
    }

    #[test]
    fn a_consistent_page_has_no_errors() {
        let errors = validate(&file_data(valid_objects()));
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn only_pages_named_by_a_change_are_validated() {
        let mut objects = valid_objects();
        objects[2].1 = rect(
            Uuid::from_u128(11),
            Uuid::from_u128(99),
            Uuid::from_u128(10),
        );
        let data = file_data(objects);
        let errors = validate_affected(FILE, &FEATURES.map(str::to_owned), &data, &[]);
        assert!(errors.is_empty());
    }

    #[test]
    fn files_without_components_v2_are_skipped() {
        let mut objects = valid_objects();
        objects.remove(0);
        let errors = validate_affected(FILE, &[], &file_data(objects), &[page_change()]);
        assert!(errors.is_empty());
    }

    #[test]
    fn a_missing_parent_is_reported() {
        let mut objects = valid_objects();
        objects.remove(0);
        let errors = validate(&file_data(objects));
        let codes = codes(&errors);
        assert!(codes.contains(&"parent-not-found".to_owned()));
    }

    #[test]
    fn children_must_be_listed_by_their_parent() {
        let mut objects = valid_objects();
        objects[2].1 = rect(
            Uuid::from_u128(11),
            Uuid::from_u128(12),
            Uuid::from_u128(10),
        );
        objects.push((
            Uuid::from_u128(12),
            rect(
                Uuid::from_u128(12),
                Uuid::from_u128(10),
                Uuid::from_u128(10),
            ),
        ));
        let errors = validate(&file_data(objects));
        assert!(codes(&errors).contains(&"child-not-in-parent".to_owned()));
    }

    #[test]
    fn duplicated_children_are_reported() {
        let mut objects = valid_objects();
        objects[0].1 = frame(
            ROOT_ID,
            ROOT_ID,
            &[Uuid::from_u128(10), Uuid::from_u128(10)],
        );
        let errors = validate(&file_data(objects));
        assert!(codes(&errors).contains(&"duplicated-children".to_owned()));
    }

    #[test]
    fn a_listed_child_must_exist() {
        let mut objects = valid_objects();
        objects[0].1 = frame(
            ROOT_ID,
            ROOT_ID,
            &[Uuid::from_u128(10), Uuid::from_u128(12)],
        );
        let errors = validate(&file_data(objects));
        assert!(codes(&errors).contains(&"child-not-found".to_owned()));
    }

    #[test]
    fn a_child_must_point_back_to_its_listing_parent() {
        let mut objects = valid_objects();
        objects[2].1 = rect(Uuid::from_u128(11), ROOT_ID, Uuid::from_u128(10));
        let errors = validate(&file_data(objects));
        assert!(codes(&errors).contains(&"invalid-parent".to_owned()));
    }

    #[test]
    fn geometry_is_required_for_non_path_shapes() {
        let mut objects = valid_objects();
        let Value::Map(mut map) = objects[2].1.clone() else {
            unreachable!()
        };
        map.remove(&Value::kw("selrect"));
        objects[2].1 = Value::Map(map);
        let errors = validate(&file_data(objects));
        assert!(codes(&errors).contains(&"invalid-geometry".to_owned()));
    }

    #[test]
    fn the_frame_reference_must_be_a_frame() {
        let mut objects = valid_objects();
        objects[2].1 = rect(
            Uuid::from_u128(11),
            Uuid::from_u128(10),
            Uuid::from_u128(11),
        );
        let errors = validate(&file_data(objects));
        assert!(codes(&errors).contains(&"invalid-frame".to_owned()));
    }

    #[test]
    fn a_missing_frame_is_reported() {
        let mut objects = valid_objects();
        objects[2].1 = rect(
            Uuid::from_u128(11),
            Uuid::from_u128(10),
            Uuid::from_u128(12),
        );
        let errors = validate(&file_data(objects));
        assert!(codes(&errors).contains(&"frame-not-found".to_owned()));
    }

    #[test]
    fn instance_heads_must_be_frames() {
        let mut objects = valid_objects();
        let Value::Map(mut map) = objects[2].1.clone() else {
            unreachable!()
        };
        map.insert(Value::kw("component-id"), Value::Uuid(Uuid::from_u128(20)));
        objects[2].1 = Value::Map(map);
        let errors = validate(&file_data(objects));
        assert!(codes(&errors).contains(&"instance-head-not-frame".to_owned()));
    }

    #[test]
    fn duplicate_swap_slots_are_reported() {
        let slot = Uuid::from_u128(30);
        let mut child_a = rect(Uuid::from_u128(10), ROOT_ID, ROOT_ID);
        let mut child_b = rect(Uuid::from_u128(11), ROOT_ID, ROOT_ID);
        for child in [&mut child_a, &mut child_b] {
            let Value::Map(map) = child else {
                unreachable!()
            };
            map.insert(
                Value::kw("touched"),
                Value::Set(transit::Set::from_iter([Value::kw(format!(
                    "swap-slot-{slot}"
                ))])),
            );
        }
        let objects = vec![
            (
                ROOT_ID,
                frame(
                    ROOT_ID,
                    ROOT_ID,
                    &[Uuid::from_u128(10), Uuid::from_u128(11)],
                ),
            ),
            (Uuid::from_u128(10), child_a),
            (Uuid::from_u128(11), child_b),
        ];
        let errors = validate(&file_data(objects));
        assert!(codes(&errors).contains(&"duplicate-slot".to_owned()));
    }

    #[test]
    fn text_touched_requires_content_touched() {
        let mut objects = valid_objects();
        let Value::Map(mut map) = objects[2].1.clone() else {
            unreachable!()
        };
        map.insert(
            Value::kw("touched"),
            Value::Set(transit::Set::from_iter([Value::kw("text-content-text")])),
        );
        objects[2].1 = Value::Map(map);
        let errors = validate(&file_data(objects));
        assert!(codes(&errors).contains(&"invalid-text-touched".to_owned()));
    }

    #[test]
    fn component_objects_must_not_be_nil() {
        let mut data = file_data(valid_objects());
        let Value::Map(mut map) = data else {
            unreachable!()
        };
        map.insert(
            Value::kw("components"),
            Value::map([(
                Value::Uuid(Uuid::from_u128(20)),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::from_u128(20))),
                    (Value::kw("objects"), Value::Nil),
                ]),
            )]),
        );
        data = Value::Map(map);
        let change = Value::map([
            (Value::kw("type"), Value::kw("mod-component")),
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(20))),
        ]);
        let errors = validate_affected(FILE, &FEATURES.map(str::to_owned), &data, &[change]);
        assert!(codes(&errors).contains(&"component-nil-objects-not-allowed".to_owned()));
    }

    #[test]
    fn live_components_cannot_keep_objects() {
        let mut data = file_data(valid_objects());
        let Value::Map(mut map) = data else {
            unreachable!()
        };
        map.insert(
            Value::kw("components"),
            Value::map([(
                Value::Uuid(Uuid::from_u128(20)),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::from_u128(20))),
                    (
                        Value::kw("objects"),
                        Value::map([(Value::Uuid(ROOT_ID), frame(ROOT_ID, ROOT_ID, &[]))]),
                    ),
                ]),
            )]),
        );
        data = Value::Map(map);
        let change = Value::map([
            (Value::kw("type"), Value::kw("mod-component")),
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(20))),
        ]);
        let errors = validate_affected(FILE, &FEATURES.map(str::to_owned), &data, &[change]);
        assert!(codes(&errors).contains(&"non-deleted-component-cannot-have-objects".to_owned()));
    }

    #[test]
    fn deleted_components_report_self_references() {
        let mut data = file_data(valid_objects());
        let Value::Map(mut map) = data else {
            unreachable!()
        };
        let id = Uuid::from_u128(21);
        let mut shape = rect(id, ROOT_ID, ROOT_ID);
        let Value::Map(ref mut shape_map) = shape else {
            unreachable!()
        };
        shape_map.insert(Value::kw("shape-ref"), Value::Uuid(id));
        map.insert(
            Value::kw("components"),
            Value::map([(
                Value::Uuid(Uuid::from_u128(20)),
                Value::map([
                    (Value::kw("id"), Value::Uuid(Uuid::from_u128(20))),
                    (Value::kw("deleted"), Value::Bool(true)),
                    (Value::kw("objects"), Value::map([(Value::Uuid(id), shape)])),
                ]),
            )]),
        );
        data = Value::Map(map);
        let change = Value::map([
            (Value::kw("type"), Value::kw("mod-component")),
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(20))),
        ]);
        let errors = validate_affected(FILE, &FEATURES.map(str::to_owned), &data, &[change]);
        assert!(codes(&errors).contains(&"shape-ref-cycle".to_owned()));
    }

    #[test]
    fn affected_ids_follow_the_change_types() {
        let page = Uuid::from_u128(40);
        let component = Uuid::from_u128(41);
        let changes = vec![
            Value::map([
                (Value::kw("type"), Value::kw("add-obj")),
                (Value::kw("page-id"), Value::Uuid(page)),
                (Value::kw("component-id"), Value::Uuid(component)),
            ]),
            Value::map([
                (Value::kw("type"), Value::kw("add-page")),
                (Value::kw("id"), Value::Uuid(Uuid::from_u128(42))),
            ]),
            Value::map([
                (Value::kw("type"), Value::kw("add-color")),
                (Value::kw("id"), Value::Uuid(Uuid::from_u128(43))),
            ]),
        ];
        let (pages, components) = extract_affected_ids(&changes);
        assert!(pages.contains(&page));
        assert!(pages.contains(&Uuid::from_u128(42)));
        assert!(!pages.contains(&Uuid::from_u128(43)));
        assert!(components.contains(&component));
    }
}
