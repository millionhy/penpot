//! Referential integrity validation for `update-file` (M214).
//!
//! Ports the page and component checks of
//! `app.common.files.validate/validate-file-affected`. The command runs this
//! after applying the changes and before persisting, under the
//! `file-validation` flag.
//!
//! Component references resolve in the current file and, when the caller
//! supplies them, in the linked libraries (`:libs` of the reference
//! implementation). A reference to a file that was not loaded stays
//! undecidable and produces no error.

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

/// Resolved library files available to a validation pass.
///
/// Mirrors `get-resolved-file-libraries`: a map from file id to that file's
/// `:data` map. The current file is deliberately absent; the validator reads
/// it from the data under test.
#[derive(Debug, Clone, Default)]
pub struct Libraries {
    files: HashMap<Uuid, Value>,
}

impl Libraries {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, file_id: Uuid, data: Value) {
        self.files.insert(file_id, data);
    }

    #[must_use]
    pub fn get(&self, file_id: Uuid) -> Option<&Value> {
        self.files.get(&file_id)
    }

    #[must_use]
    pub fn contains(&self, file_id: Uuid) -> bool {
        self.files.contains_key(&file_id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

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
    validate_affected_with_libraries(file_id, features, data, &Libraries::new(), changes)
}

/// Validate with the linked libraries resolved, so cross-file component
/// references can be checked instead of skipped.
#[must_use]
pub fn validate_affected_with_libraries(
    file_id: Uuid,
    features: &[String],
    data: &Value,
    libraries: &Libraries,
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
            validate_page(file_id, data, libraries, page_id, page, &mut errors);
        }
    }

    if !component_ids.is_empty() {
        if let Some(components) = data.get_kw("components").and_then(Value::as_map) {
            for (key, component) in components.iter() {
                let Some(component_id) = key.as_uuid() else {
                    continue;
                };
                if component_ids.contains(&component_id) {
                    check_component(file_id, data, component, &mut errors);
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

fn validate_page(
    file_id: Uuid,
    data: &Value,
    libraries: &Libraries,
    page_id: Uuid,
    page: &Value,
    errors: &mut Vec<Value>,
) {
    let Some(objects) = page.get_kw("objects").and_then(Value::as_map) else {
        return;
    };
    let children = build_children_sets(objects);
    let mut validator = Validator {
        file_id,
        data,
        libraries,
        page_id,
        objects,
        children,
        errors: Vec::new(),
    };

    let mut visited = BTreeSet::new();
    validator.check_shape(ROOT_ID, Context::NotComponent, false, &mut visited);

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
        validator.check_shape(id, Context::NotComponent, false, &mut visited);
    }

    errors.extend(validator.errors);
}

struct Validator<'a> {
    file_id: Uuid,
    data: &'a Value,
    libraries: &'a Libraries,
    page_id: Uuid,
    objects: &'a Map,
    children: HashMap<Uuid, HashSet<Uuid>>,
    errors: Vec<Value>,
}

impl Validator<'_> {
    #[allow(
        clippy::too_many_lines,
        reason = "one shape dispatch covers the seven component contexts"
    )]
    fn check_shape(
        &mut self,
        id: Uuid,
        context: Context,
        library_exists: bool,
        visited: &mut BTreeSet<Uuid>,
    ) {
        if !visited.insert(id) {
            return;
        }
        let Some(shape) = self.objects.get(&Value::Uuid(id)).cloned() else {
            return;
        };

        self.check_geometry(&shape);
        self.check_parent_children(&shape);
        self.check_frame(&shape);
        self.check_duplicate_swap_slot(&shape);
        self.check_valid_touched(&shape);

        if shape
            .get_kw("is-variant-container")
            .is_some_and(|value| matches!(value, Value::Bool(true)))
        {
            self.check_variant_container(&shape);
        }
        if shape
            .get_kw("variant-id")
            .is_some_and(|value| !value.is_nil())
        {
            self.check_variant(&shape);
        }

        let head = shape
            .get_kw("component-id")
            .is_some_and(|value| !value.is_nil());
        let root = shape
            .get_kw("component-root")
            .is_some_and(|value| matches!(value, Value::Bool(true)));
        let main = shape
            .get_kw("main-instance")
            .is_some_and(|value| matches!(value, Value::Bool(true)));
        let copy = shape
            .get_kw("shape-ref")
            .is_some_and(|value| !value.is_nil());

        if head {
            if shape.get_kw("type").and_then(Value::as_keyword) != Some("frame") {
                self.report(
                    &shape,
                    "instance-head-not-frame",
                    "Instance head should be a frame",
                    Vec::new(),
                );
            }

            if root {
                if main {
                    if matches!(context, Context::NotComponent) {
                        self.check_main_root_top(&shape, visited);
                    } else {
                        self.report(
                            &shape,
                            "root-main-not-allowed",
                            "Root main component not allowed inside other component",
                            Vec::new(),
                        );
                    }
                } else {
                    if matches!(context, Context::NotComponent) {
                        self.check_copy_root_top(&shape, visited);
                    } else {
                        self.report(
                            &shape,
                            "root-copy-not-allowed",
                            "Root copy component not allowed inside other component",
                            Vec::new(),
                        );
                    }
                }
            } else if main {
                if matches!(context, Context::NotComponent | Context::MainTop) {
                    self.report(
                        &shape,
                        "nested-main-not-allowed",
                        "Component main not allowed inside other component",
                        Vec::new(),
                    );
                } else {
                    self.check_main_root_nested(&shape, visited);
                }
            } else if context == Context::NotComponent {
                self.report(
                    &shape,
                    "nested-copy-not-allowed",
                    "Nested copy component only allowed inside other component",
                    Vec::new(),
                );
            } else {
                self.check_copy_root_nested(&shape, library_exists, visited);
            }
        } else if copy {
            if matches!(
                context,
                Context::CopyTop | Context::CopyNested | Context::CopyAny
            ) {
                self.check_copy_not_root(&shape, visited);
            } else {
                self.report(
                    &shape,
                    "not-head-copy-not-allowed",
                    "Non-root copy only allowed inside a copy",
                    Vec::new(),
                );
            }
        } else {
            let in_main = matches!(
                context,
                Context::MainTop | Context::MainNested | Context::MainAny
            ) || self.inside_component_main(&shape);
            if in_main {
                if matches!(
                    context,
                    Context::MainTop | Context::MainNested | Context::MainAny
                ) {
                    self.check_main_not_root(&shape, visited);
                } else {
                    self.report(
                        &shape,
                        "not-head-main-not-allowed",
                        "Non-root main only allowed inside a main component",
                        Vec::new(),
                    );
                }
            } else if matches!(
                context,
                Context::MainTop | Context::MainNested | Context::MainAny
            ) {
                self.report(
                    &shape,
                    "not-component-not-allowed",
                    "Not components are not allowed inside a main",
                    Vec::new(),
                );
            } else {
                self.check_not_component(&shape, visited);
            }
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

    fn check_main_root_top(&mut self, shape: &Value, visited: &mut BTreeSet<Uuid>) {
        self.check_component_main_head(shape);
        self.check_component_root(shape);
        self.check_component_not_ref(shape);
        self.check_empty_swap_slot(shape);
        self.check_children(shape, Context::MainTop, false, visited);
    }

    fn check_main_root_nested(&mut self, shape: &Value, visited: &mut BTreeSet<Uuid>) {
        self.check_component_main_head(shape);
        self.check_component_not_root(shape);
        self.check_component_not_ref(shape);
        self.check_empty_swap_slot(shape);
        self.check_children(shape, Context::MainNested, false, visited);
    }

    fn check_copy_root_top(&mut self, shape: &Value, visited: &mut BTreeSet<Uuid>) {
        let library_exists = self.library_exists(shape);
        self.check_component_not_main_head(shape);
        self.check_component_root(shape);
        self.check_component_ref(shape);
        self.check_ref_is_head(shape);
        self.check_empty_swap_slot(shape);
        self.check_children(shape, Context::CopyTop, library_exists, visited);
    }

    fn check_copy_root_nested(
        &mut self,
        shape: &Value,
        library_exists: bool,
        visited: &mut BTreeSet<Uuid>,
    ) {
        self.check_component_not_main_head(shape);
        self.check_component_not_root(shape);
        self.check_ref_component_id(shape);
        self.check_required_swap_slot(shape);
        if library_exists {
            self.check_component_ref(shape);
            self.check_ref_is_head(shape);
        }
        self.check_children(shape, Context::CopyNested, library_exists, visited);
    }

    fn check_main_not_root(&mut self, shape: &Value, visited: &mut BTreeSet<Uuid>) {
        self.check_component_not_main_not_head(shape);
        self.check_component_not_root(shape);
        self.check_component_not_ref(shape);
        self.check_empty_swap_slot(shape);
        self.check_children(shape, Context::MainAny, false, visited);
    }

    fn check_copy_not_root(&mut self, shape: &Value, visited: &mut BTreeSet<Uuid>) {
        self.check_component_not_main_not_head(shape);
        self.check_component_not_root(shape);
        self.check_component_ref(shape);
        self.check_ref_is_not_head(shape);
        self.check_empty_swap_slot(shape);
        self.check_children(shape, Context::CopyAny, false, visited);
    }

    fn check_not_component(&mut self, shape: &Value, visited: &mut BTreeSet<Uuid>) {
        self.check_component_not_main_not_head(shape);
        self.check_component_not_root(shape);
        self.check_component_not_ref(shape);
        self.check_empty_swap_slot(shape);
        self.check_children(shape, Context::NotComponent, false, visited);
    }

    fn check_children(
        &mut self,
        shape: &Value,
        context: Context,
        library_exists: bool,
        visited: &mut BTreeSet<Uuid>,
    ) {
        let children: Vec<Uuid> = shape
            .get_kw("shapes")
            .and_then(Value::items)
            .unwrap_or_default()
            .into_iter()
            .filter_map(Value::as_uuid)
            .collect();
        for child in children {
            self.check_shape(child, context, library_exists, visited);
        }
    }

    fn check_component_main_head(&mut self, shape: &Value) {
        if !is_true(shape, "main-instance") {
            self.report(
                shape,
                "component-not-main",
                "Shape expected to be main instance",
                Vec::new(),
            );
        }
        if shape.get_kw("component-file").and_then(Value::as_uuid) != Some(self.file_id) {
            self.report(
                shape,
                "component-main-external",
                "Main instance should refer to a component in the same file",
                Vec::new(),
            );
        }
        let Some(component) = self.component_of(shape) else {
            self.report(
                shape,
                "component-not-found",
                &format!(
                    "Component {} not found in file {}",
                    uuid_text(shape.get_kw("component-id")),
                    uuid_text(shape.get_kw("component-file"))
                ),
                Vec::new(),
            );
            return;
        };
        if component
            .get_kw("main-instance-id")
            .and_then(Value::as_uuid)
            != shape.get_kw("id").and_then(Value::as_uuid)
        {
            self.report(
                shape,
                "invalid-main-instance-id",
                &format!(
                    "Main instance id of component {} is not valid",
                    uuid_text(shape.get_kw("component-id"))
                ),
                Vec::new(),
            );
        }
        if component
            .get_kw("main-instance-page")
            .and_then(Value::as_uuid)
            != Some(self.page_id)
        {
            let main_is_head = component
                .get_kw("main-instance-id")
                .and_then(Value::as_uuid)
                .and_then(|id| self.component_shape(self.file_id, &component, id))
                .is_some_and(|reference| is_true(&reference.shape, "main-instance"));
            if main_is_head {
                self.report(
                    shape,
                    "component-main",
                    "Shape not expected to be main instance",
                    Vec::new(),
                );
            } else {
                self.report(
                    shape,
                    "invalid-main-instance-page",
                    &format!(
                        "Main instance page of component {} is not valid",
                        uuid_text(shape.get_kw("component-id"))
                    ),
                    Vec::new(),
                );
            }
        }
    }

    fn check_component_not_main_head(&mut self, shape: &Value) {
        if is_true(shape, "main-instance") {
            self.report(
                shape,
                "component-not-main",
                "Shape not expected to be main instance",
                Vec::new(),
            );
        }
        if !self.library_exists(shape) {
            return;
        }
        let Some(component) = self.component_of(shape) else {
            self.report(
                shape,
                "component-not-found",
                &format!(
                    "Component {} not found in file {}",
                    uuid_text(shape.get_kw("component-id")),
                    uuid_text(shape.get_kw("component-file"))
                ),
                Vec::new(),
            );
            return;
        };
        if component
            .get_kw("main-instance-id")
            .and_then(Value::as_uuid)
            == shape.get_kw("id").and_then(Value::as_uuid)
            && component
                .get_kw("main-instance-page")
                .and_then(Value::as_uuid)
                == Some(self.page_id)
        {
            self.report(
                shape,
                "invalid-main-instance",
                &format!(
                    "Main instance of component {} should not be this shape",
                    uuid_text(component.get_kw("id"))
                ),
                Vec::new(),
            );
        }
    }

    fn check_component_not_main_not_head(&mut self, shape: &Value) {
        if is_true(shape, "main-instance") {
            self.report(
                shape,
                "component-main",
                "Shape not expected to be main instance",
                Vec::new(),
            );
        }
        if shape
            .get_kw("component-id")
            .is_some_and(|value| !value.is_nil())
            || shape
                .get_kw("component-file")
                .is_some_and(|value| !value.is_nil())
        {
            self.report(
                shape,
                "component-main",
                "Shape not expected to be component head",
                Vec::new(),
            );
        }
    }

    fn check_component_root(&mut self, shape: &Value) {
        if !is_true(shape, "component-root") {
            self.report(
                shape,
                "should-be-component-root",
                "Shape should be component root",
                Vec::new(),
            );
        }
    }

    fn check_component_not_root(&mut self, shape: &Value) {
        if is_true(shape, "component-root") {
            self.report(
                shape,
                "should-not-be-component-root",
                "Shape should not be component root",
                Vec::new(),
            );
        }
    }

    fn check_component_not_ref(&mut self, shape: &Value) {
        if shape
            .get_kw("shape-ref")
            .is_some_and(|value| !value.is_nil())
        {
            self.report(
                shape,
                "shape-ref-in-main",
                "Shape inside main instance should not have shape-ref",
                Vec::new(),
            );
        }
    }

    fn check_component_ref(&mut self, shape: &Value) {
        if self.library_exists(shape) && self.find_ref_shape(shape).is_none() {
            self.report(
                shape,
                "ref-shape-not-found",
                &format!(
                    "Referenced shape {} not found in near component",
                    uuid_text(shape.get_kw("shape-ref"))
                ),
                Vec::new(),
            );
        }
    }

    fn check_ref_is_not_head(&mut self, shape: &Value) {
        if let Some(reference) = self.find_ref_shape(shape) {
            if reference
                .shape
                .get_kw("component-id")
                .is_some_and(|value| !value.is_nil())
            {
                self.report(
                    shape,
                    "ref-shape-is-head",
                    &format!(
                        "Referenced shape {} is a component, so the copy must also be",
                        uuid_text(shape.get_kw("shape-ref"))
                    ),
                    Vec::new(),
                );
            }
        }
    }

    fn check_ref_is_head(&mut self, shape: &Value) {
        if let Some(reference) = self.find_ref_shape(shape) {
            if reference
                .shape
                .get_kw("component-id")
                .is_none_or(Value::is_nil)
            {
                self.report(
                    shape,
                    "ref-shape-is-not-head",
                    &format!(
                        "Referenced shape {} of a head copy must also be a head",
                        uuid_text(shape.get_kw("shape-ref"))
                    ),
                    vec![
                        (
                            "component-file",
                            reference
                                .shape
                                .get_kw("component-file")
                                .cloned()
                                .unwrap_or(Value::Nil),
                        ),
                        (
                            "component-id",
                            reference
                                .shape
                                .get_kw("component-id")
                                .cloned()
                                .unwrap_or(Value::Nil),
                        ),
                    ],
                );
            }
        }
    }

    fn check_ref_component_id(&mut self, shape: &Value) {
        if swap_slot(shape).is_some() {
            return;
        }
        let Some(reference) = self.find_ref_shape(shape) else {
            return;
        };
        if shape.get_kw("component-id") != reference.shape.get_kw("component-id")
            || shape.get_kw("component-file") != reference.shape.get_kw("component-file")
        {
            self.report(
                shape,
                "component-id-mismatch",
                "Nested copy component-id and component-file must be the same as the near main",
                vec![
                    (
                        "component-id",
                        reference
                            .shape
                            .get_kw("component-id")
                            .cloned()
                            .unwrap_or(Value::Nil),
                    ),
                    (
                        "component-file",
                        reference
                            .shape
                            .get_kw("component-file")
                            .cloned()
                            .unwrap_or(Value::Nil),
                    ),
                ],
            );
        }
    }

    fn check_empty_swap_slot(&mut self, shape: &Value) {
        if swap_slot(shape).is_some() {
            self.report(
                shape,
                "misplaced-slot",
                "This shape should not have swap slot",
                Vec::new(),
            );
        }
    }

    fn check_required_swap_slot(&mut self, shape: &Value) {
        if swap_slot(shape).is_some() {
            return;
        }
        let Some(parent_id) = shape.get_kw("parent-id").and_then(Value::as_uuid) else {
            return;
        };
        let Some(parent) = self.objects.get(&Value::Uuid(parent_id)).cloned() else {
            return;
        };
        let Some(parent_ref) = self.find_ref_shape(&parent) else {
            return;
        };
        let shape_ref = shape.get_kw("shape-ref").and_then(Value::as_uuid);
        if shape_ref.is_some_and(|shape_ref| parent_has_child(&parent_ref.shape, shape_ref)) {
            return;
        }
        let Some(index) = shape.get_kw("id").and_then(Value::as_uuid).and_then(|id| {
            parent
                .get_kw("shapes")
                .and_then(Value::items)
                .unwrap_or_default()
                .into_iter()
                .filter_map(Value::as_uuid)
                .position(|child| child == id)
        }) else {
            return;
        };
        let Some(near_id) = parent_ref
            .shape
            .get_kw("shapes")
            .and_then(Value::items)
            .unwrap_or_default()
            .get(index)
            .and_then(|value| value.as_uuid())
        else {
            return;
        };
        let Some(near) = self.shape_in_reference(&parent_ref, near_id) else {
            return;
        };
        let slot = swap_slot(&near).map_or_else(
            || near.get_kw("id").cloned().unwrap_or(Value::Nil),
            Value::Uuid,
        );
        self.report(
            shape,
            "missing-slot",
            "Shape has been swapped, should have swap slot",
            vec![("swap-slot", slot)],
        );
    }

    fn check_variant_container(&mut self, shape: &Value) {
        let Some(shape_id) = shape.get_kw("id").and_then(Value::as_uuid) else {
            return;
        };
        let children: Vec<Uuid> = shape
            .get_kw("shapes")
            .and_then(Value::items)
            .unwrap_or_default()
            .into_iter()
            .filter_map(Value::as_uuid)
            .collect();
        let prop_names = children
            .first()
            .and_then(|id| self.objects.get(&Value::Uuid(*id)))
            .and_then(|child| self.properties_names(child));
        for child_id in children {
            let Some(child) = self.objects.get(&Value::Uuid(child_id)).cloned() else {
                continue;
            };
            if child.get_kw("variant-id").is_none_or(Value::is_nil) {
                self.report(
                    &child,
                    "main-instance-not-a-variant",
                    &format!("Main instance shape {child_id} should be a variant"),
                    vec![("variant-id", Value::Uuid(shape_id))],
                );
                continue;
            }
            if child.get_kw("variant-id").and_then(Value::as_uuid) != Some(shape_id) {
                self.report(
                    &child,
                    "main-instance-invalid-variant-id",
                    &format!(
                        "Main instance in variant {child_id} should have the variant-id of the container but has {}",
                        uuid_text(child.get_kw("variant-id"))
                    ),
                    vec![("variant-id", Value::Uuid(shape_id))],
                );
            }
            let child_names = self.properties_names(&child);
            if child_names != prop_names {
                self.report(
                    &child,
                    "invalid-variant-properties",
                    &format!(
                        "Variant {child_id} has invalid properties {}",
                        debug_names(prop_names.as_deref())
                    ),
                    vec![(
                        "prop-names",
                        Value::vector(
                            prop_names
                                .clone()
                                .unwrap_or_default()
                                .into_iter()
                                .map(Value::str),
                        ),
                    )],
                );
            }
        }
    }

    fn check_variant(&mut self, shape: &Value) {
        let Some(shape_id) = shape.get_kw("id").and_then(Value::as_uuid) else {
            return;
        };
        let parent = shape
            .get_kw("parent-id")
            .and_then(Value::as_uuid)
            .and_then(|id| self.objects.get(&Value::Uuid(id)))
            .cloned();
        let component = self.component_of(shape);
        let variant_name = component
            .as_ref()
            .and_then(|component| properties_to_name(component.get_kw("variant-properties")));

        if !is_true(shape, "main-instance") {
            self.report(
                shape,
                "variant-not-main",
                &format!("Variant {shape_id} is not a main instance"),
                Vec::new(),
            );
        }
        if !parent.as_ref().is_some_and(|parent| {
            parent
                .get_kw("is-variant-container")
                .is_some_and(|value| matches!(value, Value::Bool(true)))
        }) {
            self.report(
                shape,
                "parent-not-variant",
                &format!("Variant {shape_id} has an invalid parent"),
                Vec::new(),
            );
        }
        let current_name = shape.get_kw("variant-name").and_then(Value::as_str);
        if current_name.map(str::to_owned) != variant_name {
            self.report(
                shape,
                "variant-main-bad-variant-name",
                &format!("Variant {shape_id} has an invalid variant-name"),
                vec![(
                    "variant-name",
                    variant_name.clone().map_or(Value::Nil, Value::str),
                )],
            );
        }
        if let Some(parent) = parent.as_ref() {
            if parent.get_kw("name").and_then(Value::as_str)
                != shape.get_kw("name").and_then(Value::as_str)
            {
                self.report(
                    shape,
                    "variant-main-bad-name",
                    &format!("Main instance inside variant {shape_id} has an invalid name"),
                    vec![(
                        "variant-name",
                        parent.get_kw("name").cloned().unwrap_or(Value::Nil),
                    )],
                );
            }
            if let Some(component) = component.as_ref() {
                let merged = merge_path_item(
                    component.get_kw("path").and_then(Value::as_str),
                    component.get_kw("name").and_then(Value::as_str),
                );
                if parent.get_kw("name").and_then(Value::as_str) != merged.as_deref() {
                    self.report(
                        shape,
                        "variant-component-bad-name",
                        &format!("Component {shape_id} has an invalid name"),
                        vec![(
                            "variant-container-name",
                            parent.get_kw("name").cloned().unwrap_or(Value::Nil),
                        )],
                    );
                }
                if component.get_kw("variant-id") != shape.get_kw("variant-id") {
                    self.report(
                        shape,
                        "variant-component-bad-id",
                        &format!("Variant {shape_id} has adifferent variant-id than its component"),
                        vec![(
                            "variant-id",
                            component
                                .get_kw("variant-id")
                                .cloned()
                                .unwrap_or(Value::Nil),
                        )],
                    );
                }
            }
        }
    }

    fn library_exists(&self, shape: &Value) -> bool {
        shape
            .get_kw("component-file")
            .and_then(Value::as_uuid)
            .is_some_and(|file_id| file_id == self.file_id || self.libraries.contains(file_id))
    }

    /// `:data` of the current file or of a resolved library.
    fn file_data(&self, file_id: Uuid) -> Option<&Value> {
        if file_id == self.file_id {
            Some(self.data)
        } else {
            self.libraries.get(file_id)
        }
    }

    fn component_of(&self, shape: &Value) -> Option<Value> {
        let file_id = shape.get_kw("component-file").and_then(Value::as_uuid)?;
        let component_id = shape.get_kw("component-id").and_then(Value::as_uuid)?;
        self.file_data(file_id)?
            .get_kw("components")
            .and_then(Value::as_map)?
            .get(&Value::Uuid(component_id))
            .cloned()
    }

    fn component_shape(
        &self,
        file_id: Uuid,
        component: &Value,
        shape_id: Uuid,
    ) -> Option<RefShape> {
        let file = self.file_data(file_id)?;
        let deleted = is_true(component, "deleted");
        if deleted {
            let shape = component
                .get_kw("objects")
                .and_then(|objects| objects.get(&Value::Uuid(shape_id)))
                .cloned()?;
            return Some(RefShape {
                shape,
                file_id,
                page_id: None,
                component_id: component.get_kw("id").and_then(Value::as_uuid),
            });
        }
        let page_id = component
            .get_kw("main-instance-page")
            .and_then(Value::as_uuid)?;
        let page = file
            .get_kw("pages-index")
            .and_then(Value::as_map)?
            .get(&Value::Uuid(page_id))?;
        let objects = page.get_kw("objects").and_then(Value::as_map)?;
        let head = component
            .get_kw("main-instance-id")
            .and_then(Value::as_uuid)?;
        let mut visited = BTreeSet::new();
        let shape = get_child(objects, head, shape_id, &mut visited)?;
        Some(RefShape {
            shape,
            file_id,
            page_id: Some(page_id),
            component_id: None,
        })
    }

    fn find_ref_shape(&self, shape: &Value) -> Option<RefShape> {
        let shape_ref = shape.get_kw("shape-ref").and_then(Value::as_uuid)?;
        for head in self.parent_heads(shape) {
            let Some(component_file) = head.get_kw("component-file").and_then(Value::as_uuid)
            else {
                continue;
            };
            let Some(component) = self.component_of(&head) else {
                continue;
            };
            if let Some(reference) = self.component_shape(component_file, &component, shape_ref) {
                return Some(reference);
            }
        }
        None
    }

    fn parent_heads(&self, shape: &Value) -> Vec<Value> {
        let mut heads = Vec::new();
        let mut current = Some(shape.clone());
        let mut visited = BTreeSet::new();
        while let Some(shape) = current {
            let Some(id) = shape.get_kw("id").and_then(Value::as_uuid) else {
                break;
            };
            if !visited.insert(id) {
                break;
            }
            if shape
                .get_kw("component-id")
                .is_some_and(|value| !value.is_nil())
            {
                heads.push(shape.clone());
            }
            current = shape
                .get_kw("parent-id")
                .and_then(Value::as_uuid)
                .and_then(|parent| self.objects.get(&Value::Uuid(parent)))
                .cloned();
        }
        heads.reverse();
        heads
    }

    fn inside_component_main(&self, shape: &Value) -> bool {
        let mut current = Some(shape.clone());
        let mut visited = BTreeSet::new();
        while let Some(shape) = current {
            let Some(id) = shape.get_kw("id").and_then(Value::as_uuid) else {
                return false;
            };
            if !visited.insert(id) {
                return false;
            }
            if shape.get_kw("type").and_then(Value::as_keyword) == Some("frame") && id == ROOT_ID {
                return false;
            }
            let Some(parent_id) = shape.get_kw("parent-id").and_then(Value::as_uuid) else {
                return true;
            };
            if is_true(&shape, "main-instance") {
                return true;
            }
            if shape
                .get_kw("component-id")
                .is_some_and(|value| !value.is_nil())
            {
                return false;
            }
            current = self.objects.get(&Value::Uuid(parent_id)).cloned();
        }
        false
    }

    fn shape_in_reference(&self, reference: &RefShape, shape_id: Uuid) -> Option<Value> {
        if let Some(page_id) = reference.page_id {
            let page = self
                .file_data(reference.file_id)?
                .get_kw("pages-index")
                .and_then(Value::as_map)?
                .get(&Value::Uuid(page_id))?;
            let objects = page.get_kw("objects").and_then(Value::as_map)?;
            return objects.get(&Value::Uuid(shape_id)).cloned();
        }
        let component_id = reference.component_id?;
        let component = self
            .file_data(reference.file_id)?
            .get_kw("components")
            .and_then(Value::as_map)?
            .get(&Value::Uuid(component_id))?;
        component
            .get_kw("objects")
            .and_then(|objects| objects.get(&Value::Uuid(shape_id)))
            .cloned()
    }

    fn properties_names(&self, shape: &Value) -> Option<Vec<String>> {
        let component = self.component_of(shape)?;
        let properties = component.get_kw("variant-properties")?.items()?;
        Some(
            properties
                .into_iter()
                .filter_map(|property| property.get_kw("name").and_then(Value::as_str))
                .map(str::to_owned)
                .collect(),
        )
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Context {
    NotComponent,
    MainTop,
    MainNested,
    CopyTop,
    CopyNested,
    MainAny,
    CopyAny,
}

struct RefShape {
    shape: Value,
    file_id: Uuid,
    page_id: Option<Uuid>,
    component_id: Option<Uuid>,
}

fn is_true(shape: &Value, key: &str) -> bool {
    shape
        .get_kw(key)
        .is_some_and(|value| matches!(value, Value::Bool(true)))
}

fn uuid_text(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_uuid)
        .map_or_else(|| "nil".to_owned(), |id| id.to_string())
}

fn debug_names(names: Option<&[String]>) -> String {
    format!("{names:?}")
}

fn properties_to_name(properties: Option<&Value>) -> Option<String> {
    let items = properties?.items()?;
    let values: Vec<&str> = items
        .into_iter()
        .filter_map(|property| property.get_kw("value").and_then(Value::as_str))
        .filter(|value| !value.is_empty())
        .collect();
    if values.is_empty() {
        None
    } else {
        Some(values.join(", "))
    }
}

fn merge_path_item(path: Option<&str>, name: Option<&str>) -> Option<String> {
    let path = path.unwrap_or_default();
    let name = name.unwrap_or_default();
    if !path.is_empty() && !name.is_empty() {
        Some(format!("{path} / {name}"))
    } else if !path.is_empty() {
        Some(path.to_owned())
    } else if !name.is_empty() {
        Some(name.to_owned())
    } else {
        None
    }
}

fn get_child(objects: &Map, id: Uuid, target: Uuid, visited: &mut BTreeSet<Uuid>) -> Option<Value> {
    if !visited.insert(id) {
        return None;
    }
    if id == target {
        return objects.get(&Value::Uuid(id)).cloned();
    }
    let shape = objects.get(&Value::Uuid(id))?;
    for child in shape
        .get_kw("shapes")
        .and_then(Value::items)
        .unwrap_or_default()
    {
        if let Some(child_id) = child.as_uuid() {
            if let Some(found) = get_child(objects, child_id, target, visited) {
                return Some(found);
            }
        }
    }
    None
}

fn check_component(file_id: Uuid, data: &Value, component: &Value, errors: &mut Vec<Value>) {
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
    if !deleted {
        check_main_inside_main(file_id, data, component, errors);
    }
    if component
        .get_kw("variant-id")
        .is_some_and(|value| !value.is_nil())
    {
        check_variant_component(file_id, data, component, errors);
    }
}

fn component_page<'a>(data: &'a Value, component: &Value) -> Option<&'a Value> {
    let page_id = component
        .get_kw("main-instance-page")
        .and_then(Value::as_uuid)?;
    data.get_kw("pages-index")
        .and_then(Value::as_map)?
        .get(&Value::Uuid(page_id))
}

fn component_main_shape(data: &Value, component: &Value) -> Option<Value> {
    let main_id = component
        .get_kw("main-instance-id")
        .and_then(Value::as_uuid)?;
    if is_true(component, "deleted") {
        return component
            .get_kw("objects")
            .and_then(|objects| objects.get(&Value::Uuid(main_id)))
            .cloned();
    }
    let page = component_page(data, component)?;
    page.get_kw("objects")
        .and_then(Value::as_map)?
        .get(&Value::Uuid(main_id))
        .cloned()
}

fn check_main_inside_main(file_id: Uuid, data: &Value, component: &Value, errors: &mut Vec<Value>) {
    let Some(page) = component_page(data, component) else {
        return;
    };
    let Some(objects) = page.get_kw("objects").and_then(Value::as_map) else {
        return;
    };
    let Some(main) = component_main_shape(data, component) else {
        return;
    };
    let mut current = main
        .get_kw("parent-id")
        .and_then(Value::as_uuid)
        .and_then(|parent| objects.get(&Value::Uuid(parent)))
        .cloned();
    let mut visited = BTreeSet::new();
    while let Some(shape) = current {
        let Some(id) = shape.get_kw("id").and_then(Value::as_uuid) else {
            break;
        };
        if !visited.insert(id) {
            break;
        }
        if is_true(&shape, "main-instance") {
            errors.push(report_error(
                file_id,
                None,
                main.get_kw("id").and_then(Value::as_uuid),
                "nested-main-not-allowed",
                "Component main not allowed inside other component",
                Vec::new(),
            ));
            return;
        }
        current = shape
            .get_kw("parent-id")
            .and_then(Value::as_uuid)
            .and_then(|parent| objects.get(&Value::Uuid(parent)))
            .cloned();
    }
}

fn check_variant_component(
    file_id: Uuid,
    data: &Value,
    component: &Value,
    errors: &mut Vec<Value>,
) {
    let Some(main) = component_main_shape(data, component) else {
        return;
    };
    if main.get_kw("variant-id").is_none_or(Value::is_nil) {
        errors.push(report_error(
            file_id,
            None,
            main.get_kw("id").and_then(Value::as_uuid),
            "main-instance-not-a-variant",
            &format!(
                "Main instance shape {} should be a variant",
                uuid_text(main.get_kw("id"))
            ),
            vec![(
                "variant-id",
                component
                    .get_kw("variant-id")
                    .cloned()
                    .unwrap_or(Value::Nil),
            )],
        ));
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
        file_data_with(objects, Vec::new())
    }

    fn file_data_with(
        objects: impl IntoIterator<Item = (Uuid, Value)>,
        components: impl IntoIterator<Item = (Uuid, Value)>,
    ) -> Value {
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
            (
                Value::kw("components"),
                Value::map(
                    components
                        .into_iter()
                        .map(|(id, component)| (Value::Uuid(id), component)),
                ),
            ),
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

    fn validate_with_libraries(data: &Value, libraries: &Libraries) -> Vec<Value> {
        validate_affected_with_libraries(
            FILE,
            &FEATURES.map(str::to_owned),
            data,
            libraries,
            &[page_change()],
        )
    }

    fn validate_components(data: &Value) -> Vec<Value> {
        let change = Value::map([
            (Value::kw("type"), Value::kw("mod-component")),
            (Value::kw("id"), Value::Uuid(Uuid::from_u128(40))),
        ]);
        validate_affected(FILE, &FEATURES.map(str::to_owned), data, &[change])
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

    fn with_attrs(shape: Value, attrs: &[(&str, Value)]) -> Value {
        let Value::Map(mut map) = shape else {
            unreachable!()
        };
        for (key, value) in attrs {
            map.insert(Value::kw(*key), value.clone());
        }
        Value::Map(map)
    }

    fn component(id: Uuid, main_id: Uuid, page: Uuid) -> Value {
        Value::map([
            (Value::kw("id"), Value::Uuid(id)),
            (Value::kw("main-instance-id"), Value::Uuid(main_id)),
            (Value::kw("main-instance-page"), Value::Uuid(page)),
        ])
    }

    fn copy_fixture() -> Value {
        copy_fixture_with_ref(Uuid::from_u128(30))
    }

    const LIB: Uuid = Uuid::from_u128(3);
    const LIB_PAGE: Uuid = Uuid::from_u128(4);
    const LIB_COMPONENT: Uuid = Uuid::from_u128(0x45);
    const LIB_MAIN_HEAD: Uuid = Uuid::from_u128(0x31);
    const LIB_MAIN_CHILD: Uuid = Uuid::from_u128(0x21);

    /// A library file whose component page holds one main instance and one
    /// child shape.
    fn library_fixture() -> Value {
        let objects = Value::map([
            (
                Value::Uuid(ROOT_ID),
                frame(ROOT_ID, ROOT_ID, &[LIB_MAIN_HEAD]),
            ),
            (
                Value::Uuid(LIB_MAIN_HEAD),
                with_attrs(
                    frame(LIB_MAIN_HEAD, ROOT_ID, &[LIB_MAIN_CHILD]),
                    &[
                        ("component-id", Value::Uuid(LIB_COMPONENT)),
                        ("component-file", Value::Uuid(LIB)),
                        ("component-root", Value::Bool(true)),
                        ("main-instance", Value::Bool(true)),
                    ],
                ),
            ),
            (
                Value::Uuid(LIB_MAIN_CHILD),
                rect(LIB_MAIN_CHILD, LIB_MAIN_HEAD, LIB_MAIN_HEAD),
            ),
        ]);
        Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(LIB_PAGE),
                    Value::map([(Value::kw("objects"), objects)]),
                )]),
            ),
            (
                Value::kw("components"),
                Value::map([(
                    Value::Uuid(LIB_COMPONENT),
                    component(LIB_COMPONENT, LIB_MAIN_HEAD, LIB_PAGE),
                )]),
            ),
        ])
    }

    /// A copy in the current file whose head and child reference the library
    /// component. `head_ref` is the shape-ref of the copy head.
    fn external_copy_fixture(head_ref: Uuid) -> Value {
        let copy_head = Uuid::from_u128(0x10);
        let copy_child = Uuid::from_u128(0x11);
        let objects = vec![
            (ROOT_ID, frame(ROOT_ID, ROOT_ID, &[copy_head])),
            (
                copy_head,
                with_attrs(
                    frame(copy_head, ROOT_ID, &[copy_child]),
                    &[
                        ("component-id", Value::Uuid(LIB_COMPONENT)),
                        ("component-file", Value::Uuid(LIB)),
                        ("component-root", Value::Bool(true)),
                        ("shape-ref", Value::Uuid(head_ref)),
                    ],
                ),
            ),
            (
                copy_child,
                with_attrs(
                    rect(copy_child, copy_head, copy_head),
                    &[("shape-ref", Value::Uuid(LIB_MAIN_CHILD))],
                ),
            ),
        ];
        file_data(objects)
    }

    fn copy_fixture_with_ref(copy_ref: Uuid) -> Value {
        let component_id = Uuid::from_u128(40);
        let copy_head = Uuid::from_u128(10);
        let copy_child = Uuid::from_u128(11);
        let main_head = Uuid::from_u128(30);
        let main_child = Uuid::from_u128(20);
        let objects = vec![
            (ROOT_ID, frame(ROOT_ID, ROOT_ID, &[copy_head, main_head])),
            (
                copy_head,
                with_attrs(
                    frame(copy_head, ROOT_ID, &[copy_child]),
                    &[
                        ("component-id", Value::Uuid(component_id)),
                        ("component-file", Value::Uuid(FILE)),
                        ("component-root", Value::Bool(true)),
                        ("shape-ref", Value::Uuid(copy_ref)),
                    ],
                ),
            ),
            (
                copy_child,
                with_attrs(
                    rect(copy_child, copy_head, copy_head),
                    &[("shape-ref", Value::Uuid(main_child))],
                ),
            ),
            (
                main_head,
                with_attrs(
                    frame(main_head, ROOT_ID, &[main_child]),
                    &[
                        ("component-id", Value::Uuid(component_id)),
                        ("component-file", Value::Uuid(FILE)),
                        ("component-root", Value::Bool(true)),
                        ("main-instance", Value::Bool(true)),
                    ],
                ),
            ),
            (main_child, rect(main_child, main_head, main_head)),
        ];
        file_data_with(
            objects,
            [(component_id, component(component_id, main_head, PAGE))],
        )
    }

    fn with_shape_attrs(data: Value, shape_id: Uuid, attrs: &[(&str, Value)]) -> Value {
        let Value::Map(mut root) = data else {
            unreachable!()
        };
        let pages = root.remove(&Value::kw("pages-index")).expect("pages");
        let Value::Map(mut pages) = pages else {
            unreachable!()
        };
        let page = pages.remove(&Value::Uuid(PAGE)).expect("page");
        let Value::Map(mut page) = page else {
            unreachable!()
        };
        let objects = page.remove(&Value::kw("objects")).expect("objects");
        let Value::Map(mut objects) = objects else {
            unreachable!()
        };
        let shape = objects.remove(&Value::Uuid(shape_id)).expect("shape");
        objects.insert(Value::Uuid(shape_id), with_attrs(shape, attrs));
        page.insert(Value::kw("objects"), Value::Map(objects));
        pages.insert(Value::Uuid(PAGE), Value::Map(page));
        root.insert(Value::kw("pages-index"), Value::Map(pages));
        Value::Map(root)
    }

    fn with_component_attrs(data: Value, component_id: Uuid, attrs: &[(&str, Value)]) -> Value {
        let Value::Map(mut root) = data else {
            unreachable!()
        };
        let components = root.remove(&Value::kw("components")).expect("components");
        let Value::Map(mut components) = components else {
            unreachable!()
        };
        let value = components
            .remove(&Value::Uuid(component_id))
            .expect("component");
        components.insert(Value::Uuid(component_id), with_attrs(value, attrs));
        root.insert(Value::kw("components"), Value::Map(components));
        Value::Map(root)
    }

    #[test]
    fn a_consistent_component_copy_has_no_errors() {
        let errors = validate(&copy_fixture());
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn a_copy_head_must_reference_an_existing_shape() {
        let errors = validate(&copy_fixture_with_ref(Uuid::from_u128(99)));
        assert!(codes(&errors).contains(&"ref-shape-not-found".to_owned()));
    }

    #[test]
    fn a_library_copy_resolves_its_reference() {
        let mut libraries = Libraries::new();
        libraries.insert(LIB, library_fixture());
        let errors = validate_with_libraries(&external_copy_fixture(LIB_MAIN_HEAD), &libraries);
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn a_library_copy_must_reference_an_existing_shape() {
        let mut libraries = Libraries::new();
        libraries.insert(LIB, library_fixture());
        let errors =
            validate_with_libraries(&external_copy_fixture(Uuid::from_u128(0x99)), &libraries);
        assert!(codes(&errors).contains(&"ref-shape-not-found".to_owned()));
    }

    #[test]
    fn an_unloaded_library_stays_undecidable() {
        let errors = validate(&external_copy_fixture(Uuid::from_u128(0x99)));
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn a_copy_head_must_reference_another_head() {
        let data = copy_fixture_with_ref(Uuid::from_u128(20));
        let errors = validate(&data);
        assert!(codes(&errors).contains(&"ref-shape-is-not-head".to_owned()));
    }

    #[test]
    fn a_main_head_must_reference_a_known_component() {
        let data = with_shape_attrs(
            copy_fixture(),
            Uuid::from_u128(30),
            &[("component-id", Value::Uuid(Uuid::from_u128(41)))],
        );
        let errors = validate(&data);
        assert!(codes(&errors).contains(&"component-not-found".to_owned()));
    }

    #[test]
    fn a_main_head_must_live_on_the_component_page() {
        let data = with_component_attrs(
            copy_fixture(),
            Uuid::from_u128(40),
            &[("main-instance-page", Value::Uuid(Uuid::from_u128(99)))],
        );
        let errors = validate(&data);
        assert!(codes(&errors).contains(&"invalid-main-instance-page".to_owned()));
    }

    #[test]
    fn a_nested_copy_head_needs_an_enclosing_copy() {
        let data = with_shape_attrs(
            copy_fixture(),
            Uuid::from_u128(10),
            &[("component-root", Value::Bool(false))],
        );
        let errors = validate(&data);
        assert!(codes(&errors).contains(&"nested-copy-not-allowed".to_owned()));
    }

    #[test]
    fn a_main_head_must_not_carry_a_swap_slot() {
        let slot = Uuid::from_u128(50);
        let data = with_shape_attrs(
            copy_fixture(),
            Uuid::from_u128(30),
            &[(
                "touched",
                Value::Set(transit::Set::from_iter([Value::kw(format!(
                    "swap-slot-{slot}"
                ))])),
            )],
        );
        let errors = validate(&data);
        assert!(codes(&errors).contains(&"misplaced-slot".to_owned()));
    }

    #[test]
    fn variant_names_join_non_empty_values() {
        let properties = Value::vector([
            Value::map([
                (Value::kw("name"), Value::str("size")),
                (Value::kw("value"), Value::str("S")),
            ]),
            Value::map([
                (Value::kw("name"), Value::str("color")),
                (Value::kw("value"), Value::str("")),
            ]),
            Value::map([
                (Value::kw("name"), Value::str("style")),
                (Value::kw("value"), Value::str("Bold")),
            ]),
        ]);
        assert_eq!(
            properties_to_name(Some(&properties)).as_deref(),
            Some("S, Bold")
        );
        assert_eq!(
            merge_path_item(Some("Group"), Some("Button")).as_deref(),
            Some("Group / Button")
        );
    }

    #[test]
    fn a_variant_component_needs_a_variant_main() {
        let data = with_component_attrs(
            copy_fixture(),
            Uuid::from_u128(40),
            &[("variant-id", Value::Uuid(Uuid::from_u128(60)))],
        );
        let errors = validate_components(&data);
        assert!(codes(&errors).contains(&"main-instance-not-a-variant".to_owned()));
    }
}
