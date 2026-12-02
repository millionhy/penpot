//! `:reg-objects` from `app.common.files.changes`.
//!
//! The reference walks every requested shape and its parent chain, keeps the
//! `:group` and `:bool` containers, then refreshes children before parents.
//! Group bounds follow `gsh/update-group-selrect`: points are moved back
//! through the group inverse transform, the axis-aligned box is rebuilt, and
//! the box is projected forward again. Masked groups copy the first child.

use errors::Cause;
use transit::{Map, Value};
use uuid::Uuid;

use super::{ensure_valid_shape, invalid_change, kw};

pub(super) fn process(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let shapes = shape_ids(change)?;

    if let Some(page) = change.get_kw("page-id").and_then(Value::as_uuid) {
        with_container(data, "pages-index", page, &shapes, change)
    } else if let Some(component) = change.get_kw("component-id").and_then(Value::as_uuid) {
        with_container(data, "components", component, &shapes, change)
    } else {
        Ok(())
    }
}

fn shape_ids(change: &Value) -> Result<Vec<Uuid>, Cause> {
    match change.get_kw("shapes") {
        Some(Value::List(items) | Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_uuid()
                    .ok_or_else(|| invalid_change(":reg-objects :shapes must hold uuids"))
            })
            .collect(),
        Some(Value::Nil) | None => Ok(Vec::new()),
        Some(_) => Err(invalid_change(":reg-objects :shapes must be a vector")),
    }
}

fn with_container(
    data: &mut Value,
    collection: &str,
    id: Uuid,
    shapes: &[Uuid],
    change: &Value,
) -> Result<(), Cause> {
    let Value::Map(root) = data else {
        return Ok(());
    };
    let Some(mut entries) = root.remove(&kw(collection)) else {
        return Ok(());
    };
    let Value::Map(entries_map) = &mut entries else {
        root.insert(kw(collection), entries);
        return Ok(());
    };
    let Some(mut entry) = entries_map.remove(&Value::Uuid(id)) else {
        root.insert(kw(collection), entries);
        return Ok(());
    };
    let result = if let Value::Map(container) = &mut entry {
        reg_container(container, shapes, change)
    } else {
        Ok(())
    };
    entries_map.insert(Value::Uuid(id), entry);
    root.insert(kw(collection), entries);
    result
}

fn reg_container(container: &mut Map, shapes: &[Uuid], change: &Value) -> Result<(), Cause> {
    let Some(mut objects) = container.remove(&kw("objects")) else {
        return Ok(());
    };
    let result = if let Value::Map(map) = &mut objects {
        reg_objects(map, shapes, change)
    } else {
        Ok(())
    };
    container.insert(kw("objects"), objects);
    result
}

fn reg_objects(objects: &mut Map, shapes: &[Uuid], change: &Value) -> Result<(), Cause> {
    let mut candidates: Vec<(Uuid, usize)> = Vec::new();

    for shape in shapes {
        for id in std::iter::once(*shape).chain(parent_ids(objects, *shape)) {
            if candidates.iter().any(|(known, _)| *known == id) {
                continue;
            }
            let Some(kind) = shape_type(objects, id) else {
                continue;
            };
            if kind != "group" && kind != "bool" {
                continue;
            }
            candidates.push((id, parent_ids(objects, id).len()));
        }
    }

    // Stable sort: children first, preserving discovery order on equal depth.
    candidates.sort_by(|(_, left), (_, right)| right.cmp(left));

    let mut result = Ok(());
    for (id, _) in candidates {
        let Some(mut shape) = objects.remove(&Value::Uuid(id)) else {
            continue;
        };
        if let Value::Map(group) = &mut shape {
            update_group(group, objects);
        }
        if result.is_ok() {
            if let Err(cause) = ensure_valid_shape(&shape, change) {
                result = Err(cause);
            }
        }
        objects.insert(Value::Uuid(id), shape);
        if result.is_err() {
            break;
        }
    }
    result
}

fn shape_type(objects: &Map, id: Uuid) -> Option<&str> {
    objects.get(&Value::Uuid(id))?.get_kw("type")?.as_keyword()
}

fn parent_id(objects: &Map, id: Uuid) -> Option<Uuid> {
    objects
        .get(&Value::Uuid(id))?
        .get_kw("parent-id")?
        .as_uuid()
}

fn parent_ids(objects: &Map, id: Uuid) -> Vec<Uuid> {
    let mut result = Vec::new();
    let mut current = id;
    while let Some(parent) = parent_id(objects, current) {
        if parent == current {
            break;
        }
        result.push(parent);
        current = parent;
    }
    result
}

fn update_group(group: &mut Map, objects: &Map) {
    let Some(children) = child_ids(group) else {
        return;
    };
    if children.is_empty() {
        // Empty groups stay untouched; a later cleanup removes them.
        return;
    }

    if group.get_kw("type").and_then(Value::as_keyword) == Some("bool") {
        update_bool_shape(group, objects, &children);
        return;
    }

    if matches!(group.get_kw("masked-group"), Some(Value::Bool(true))) {
        let child = children
            .first()
            .and_then(|id| objects.get(&Value::Uuid(*id)));
        if let Some(child) = child {
            copy_mask_geometry(group, child);
        }
        return;
    }

    let child_values: Vec<&Value> = children
        .iter()
        .filter_map(|id| objects.get(&Value::Uuid(*id)))
        .collect();
    update_group_selrect(group, &child_values);
}

fn child_ids(group: &Map) -> Option<Vec<Uuid>> {
    match group.get_kw("shapes") {
        Some(Value::List(items) | Value::Array(items)) => {
            Some(items.iter().filter_map(Value::as_uuid).collect::<Vec<_>>())
        }
        Some(Value::Nil) | None => Some(Vec::new()),
        Some(_) => None,
    }
}

/// The reference recomputes the boolean path first. The path boolean engine is
/// not ported yet, so this keeps the child-union bounds and leaves `:content`
/// untouched; the deviation is recorded in the milestone notes.
fn update_bool_shape(group: &mut Map, objects: &Map, children: &[Uuid]) {
    let points = children_points(objects, children);
    if points.is_empty() {
        return;
    }
    let rect = points_to_rect(&points);
    group.insert(kw("selrect"), rect.to_value());
    group.insert(kw("points"), points_to_value(&rect_points(&rect)));
}

fn copy_mask_geometry(group: &mut Map, mask: &Value) {
    let Some(mask) = mask.as_map() else {
        return;
    };
    if let Some(selrect) = mask.get_kw("selrect") {
        group.insert(kw("selrect"), selrect.clone());
        if let Some(selrect) = selrect.as_map() {
            for (key, target) in [
                ("x", "x"),
                ("y", "y"),
                ("width", "width"),
                ("height", "height"),
            ] {
                group.insert(
                    kw(target),
                    selrect.get_kw(key).cloned().unwrap_or(Value::Nil),
                );
            }
        }
    }
    group.insert(
        kw("points"),
        mask.get_kw("points").cloned().unwrap_or(Value::Nil),
    );
    for key in ["flip-x", "flip-y"] {
        group.insert(kw(key), mask.get_kw(key).cloned().unwrap_or(Value::Nil));
    }
}

fn update_group_selrect(group: &mut Map, children: &[&Value]) {
    let mut points: Vec<Point> = children
        .iter()
        .filter_map(|child| child.get_kw("points"))
        .flat_map(points_from)
        .collect();

    if points.is_empty() {
        points = group.get_kw("points").map(points_from).unwrap_or_default();
    }
    if points.is_empty() {
        return;
    }

    let center = points_center(&points);
    let inverse = matrix_from(group.get_kw("transform-inverse"));
    let transform = matrix_from(group.get_kw("transform"));

    let base = transform_points(&points, Some(center), inverse);
    let base_rect = points_to_rect(&base);
    let new_points = transform_points(&rect_points(&base_rect), Some(center), transform);
    let new_center = points_center(&new_points);
    let sr_transform = transform_in(new_center, inverse);
    let new_selrect = points_to_rect(&transform_points(&new_points, None, sr_transform));

    update_group_viewbox(group, &new_selrect);
    group.insert(kw("selrect"), new_selrect.to_value());
    group.insert(kw("points"), points_to_value(&new_points));
    group.insert(kw("flip-x"), Value::Bool(false));
    group.insert(kw("flip-y"), Value::Bool(false));

    apply_transform(group, Matrix::IDENTITY);
}

/// `update-group-viewbox`: move the imported-SVG viewbox by the same deltas.
fn update_group_viewbox(group: &mut Map, new_selrect: &Rect) {
    let Some(viewbox) = group.remove(&kw("svg-viewbox")) else {
        return;
    };
    let Value::Map(mut viewbox) = viewbox else {
        group.insert(kw("svg-viewbox"), viewbox);
        return;
    };
    let Some(old) = group.get_kw("selrect").and_then(Value::as_map) else {
        group.insert(kw("svg-viewbox"), Value::Map(viewbox));
        return;
    };
    let dx = new_selrect.x - num(old.get_kw("x")).unwrap_or(0.0);
    let dy = new_selrect.y - num(old.get_kw("y")).unwrap_or(0.0);
    let dw = new_selrect.width - num(old.get_kw("width")).unwrap_or(1.0);
    let dh = new_selrect.height - num(old.get_kw("height")).unwrap_or(1.0);
    add_to(&mut viewbox, "x", dx);
    add_to(&mut viewbox, "y", dy);
    add_to(&mut viewbox, "width", dw);
    add_to(&mut viewbox, "height", dh);
    group.insert(kw("svg-viewbox"), Value::Map(viewbox));
}

fn add_to(map: &mut Map, key: &str, delta: f64) {
    let value = num(map.get_kw(key)).unwrap_or(0.0) + delta;
    map.insert(kw(key), Value::Double(value));
}

/// `apply-transform` with the unit matrix, the branch `update-group-selrect`
/// uses after rebuilding the points.
fn apply_transform(shape: &mut Map, matrix: Matrix) {
    let Some(old_points) = shape.get_kw("points").map(points_from) else {
        return;
    };
    let points = transform_points(&old_points, None, matrix);
    adjust_shape_flips(shape, &old_points, &points);
    let center = points_center(&points);
    let selrect = calculate_selrect(&points, center);
    let (transform, inverse) = match calculate_transform(&points, center, &selrect) {
        Some(transform) => {
            let inverse = transform.inverse();
            if let Some(inverse) = inverse {
                (transform, inverse)
            } else {
                (
                    matrix_from(shape.get_kw("transform")),
                    matrix_from(shape.get_kw("transform-inverse")),
                )
            }
        }
        None => (
            matrix_from(shape.get_kw("transform")),
            matrix_from(shape.get_kw("transform-inverse")),
        ),
    };

    if shape.get_kw("type").and_then(Value::as_keyword) != Some("path")
        && shape.get_kw("type").and_then(Value::as_keyword) != Some("bool")
    {
        for (key, value) in [
            ("x", selrect.x),
            ("y", selrect.y),
            ("width", selrect.width),
            ("height", selrect.height),
        ] {
            shape.insert(kw(key), Value::Double(value));
        }
    }

    let rotation = num(shape.get_kw("rotation")).unwrap_or(0.0)
        + shape
            .get_kw("modifiers")
            .and_then(Value::as_map)
            .and_then(|modifiers| num(modifiers.get_kw("rotation")))
            .unwrap_or(0.0);

    shape.insert(kw("transform"), transform.to_value());
    shape.insert(kw("transform-inverse"), inverse.to_value());
    shape.insert(kw("selrect"), selrect.to_value());
    shape.insert(kw("points"), points_to_value(&points));
    shape.insert(kw("rotation"), Value::Double(rotation.rem_euclid(360.0)));
}

fn adjust_shape_flips(shape: &mut Map, old_points: &[Point], points: &[Point]) {
    if old_points.len() < 4 || points.len() < 4 {
        return;
    }
    let dot = |a0: Point, a1: Point, b0: Point, b1: Point| {
        let ax = a1.x - a0.x;
        let ay = a1.y - a0.y;
        let bx = b1.x - b0.x;
        let by = b1.y - b0.y;
        ax * bx + ay * by
    };
    let dot_x = dot(old_points[0], old_points[1], points[0], points[1]);
    let dot_y = dot(old_points[0], old_points[3], points[0], points[3]);
    if dot_x < 0.0 {
        shape.insert(
            kw("flip-x"),
            Value::Bool(!matches!(shape.get_kw("flip-x"), Some(Value::Bool(true)))),
        );
    }
    if dot_y < 0.0 {
        shape.insert(
            kw("flip-y"),
            Value::Bool(!matches!(shape.get_kw("flip-y"), Some(Value::Bool(true)))),
        );
    }
    if (dot_x < 0.0) != (dot_y < 0.0) {
        let rotation = -num(shape.get_kw("rotation")).unwrap_or(0.0);
        shape.insert(kw("rotation"), Value::Double(rotation));
    }
}

fn calculate_selrect(points: &[Point], center: Point) -> Rect {
    if points.len() < 4 {
        return Rect::default();
    }
    let width = (points[1].x - points[0].x).hypot(points[1].y - points[0].y);
    let height = (points[0].x - points[3].x).hypot(points[0].y - points[3].y);
    Rect {
        x: center.x - width / 2.0,
        y: center.y - height / 2.0,
        width: width.max(0.01),
        height: height.max(0.01),
    }
}

fn calculate_transform(points: &[Point], center: Point, selrect: &Rect) -> Option<Matrix> {
    let transform = transform_points_matrix(selrect, points)?;
    let centered = Matrix::translate(-center.x, -center.y)
        .multiply(transform)
        .multiply(Matrix::translate(center.x, center.y));
    if centered.is_unit() {
        Some(Matrix::IDENTITY)
    } else {
        Some(centered)
    }
}

fn transform_points_matrix(selrect: &Rect, points: &[Point]) -> Option<Matrix> {
    if points.len() < 4 {
        return None;
    }
    let x1 = round_to_zero(selrect.x);
    let y1 = round_to_zero(selrect.y);
    let x2 = round_to_zero(selrect.x + selrect.width);
    let y2 = round_to_zero(selrect.y + selrect.height);
    let det = (y1 - y2) * (x1 - x2);
    if det.abs() < f64::EPSILON {
        return None;
    }

    let ma0 = round_to_zero(points[0].x);
    let ma1 = round_to_zero(points[1].x);
    let ma2 = round_to_zero(points[3].x);
    let ma3 = round_to_zero(points[0].y);
    let ma4 = round_to_zero(points[1].y);
    let ma5 = round_to_zero(points[3].y);

    let mb0 = (y1 - y2) / det;
    let mb1 = (x1 - x2) / det;
    let mb2 = (x2 * y2 - x1 * y1) / det;
    let mb3 = (y2 - y1) / det;
    let mb4 = 0.0;
    let mb5 = (x1 * y1 - x1 * y2) / det;
    let mb6 = 0.0;
    let mb7 = (x2 - x1) / det;
    let mb8 = (x1 * y1 - x2 * y1) / det;

    Some(Matrix {
        a: ma0 * mb0 + ma1 * mb3 + ma2 * mb6,
        b: ma3 * mb0 + ma4 * mb3 + ma5 * mb6,
        c: ma0 * mb1 + ma1 * mb4 + ma2 * mb7,
        d: ma3 * mb1 + ma4 * mb4 + ma5 * mb7,
        e: ma0 * mb2 + ma1 * mb5 + ma2 * mb8,
        f: ma3 * mb2 + ma4 * mb5 + ma5 * mb8,
    })
}

fn round_to_zero(value: f64) -> f64 {
    if value.abs() < 1e-4 {
        0.0
    } else {
        value
    }
}

fn transform_in(point: Point, matrix: Matrix) -> Matrix {
    Matrix::translate(point.x, point.y)
        .multiply(matrix)
        .multiply(Matrix::translate(-point.x, -point.y))
}

fn children_points(objects: &Map, children: &[Uuid]) -> Vec<Point> {
    children
        .iter()
        .filter_map(|id| objects.get(&Value::Uuid(*id)))
        .filter_map(|child| child.get_kw("points"))
        .flat_map(points_from)
        .collect()
}

fn points_from(value: &Value) -> Vec<Point> {
    value
        .items()
        .map(|items| items.iter().copied().filter_map(point_from).collect())
        .unwrap_or_default()
}

fn points_to_value(points: &[Point]) -> Value {
    Value::List(
        points
            .iter()
            .map(|point| {
                Value::map([
                    (kw("x"), Value::Double(point.x)),
                    (kw("y"), Value::Double(point.y)),
                ])
            })
            .collect(),
    )
}

fn point_from(value: &Value) -> Option<Point> {
    Some(Point {
        x: num(value.get_kw("x"))?,
        y: num(value.get_kw("y"))?,
    })
}

fn points_center(points: &[Point]) -> Point {
    if points.is_empty() {
        return Point { x: 0.0, y: 0.0 };
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for point in points {
        min_x = min_x.min(point.x);
        min_y = min_y.min(point.y);
        max_x = max_x.max(point.x);
        max_y = max_y.max(point.y);
    }
    Point {
        x: f64::midpoint(min_x, max_x),
        y: f64::midpoint(min_y, max_y),
    }
}

fn points_to_rect(points: &[Point]) -> Rect {
    if points.is_empty() {
        return Rect::default();
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for point in points {
        min_x = min_x.min(point.x);
        min_y = min_y.min(point.y);
        max_x = max_x.max(point.x);
        max_y = max_y.max(point.y);
    }
    Rect {
        x: min_x,
        y: min_y,
        width: (max_x - min_x).max(0.01),
        height: (max_y - min_y).max(0.01),
    }
}

fn rect_points(rect: &Rect) -> Vec<Point> {
    let width = rect.width.max(0.01);
    let height = rect.height.max(0.01);
    vec![
        Point {
            x: rect.x,
            y: rect.y,
        },
        Point {
            x: rect.x + width,
            y: rect.y,
        },
        Point {
            x: rect.x + width,
            y: rect.y + height,
        },
        Point {
            x: rect.x,
            y: rect.y + height,
        },
    ]
}

fn transform_points(points: &[Point], center: Option<Point>, matrix: Matrix) -> Vec<Point> {
    let matrix = match center {
        Some(center) => Matrix::translate(center.x, center.y)
            .multiply(matrix)
            .multiply(Matrix::translate(-center.x, -center.y)),
        None => matrix,
    };
    points.iter().map(|point| matrix.apply(*point)).collect()
}

fn matrix_from(value: Option<&Value>) -> Matrix {
    let Some(map) = value.and_then(Value::as_map) else {
        return Matrix::IDENTITY;
    };
    Matrix {
        a: num(map.get_kw("a")).unwrap_or(1.0),
        b: num(map.get_kw("b")).unwrap_or(0.0),
        c: num(map.get_kw("c")).unwrap_or(0.0),
        d: num(map.get_kw("d")).unwrap_or(1.0),
        e: num(map.get_kw("e")).unwrap_or(0.0),
        f: num(map.get_kw("f")).unwrap_or(0.0),
    }
}

fn num(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Point {
    x: f64,
    y: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Rect {
    fn to_value(self) -> Value {
        let x2 = self.x + self.width.max(0.01);
        let y2 = self.y + self.height.max(0.01);
        Value::map([
            (kw("x"), Value::Double(self.x)),
            (kw("y"), Value::Double(self.y)),
            (kw("width"), Value::Double(self.width.max(0.01))),
            (kw("height"), Value::Double(self.height.max(0.01))),
            (kw("x1"), Value::Double(self.x)),
            (kw("y1"), Value::Double(self.y)),
            (kw("x2"), Value::Double(x2)),
            (kw("y2"), Value::Double(y2)),
        ])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Matrix {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Matrix {
    const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    fn translate(x: f64, y: f64) -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: x,
            f: y,
        }
    }

    fn multiply(self, other: Self) -> Self {
        Self {
            a: self.a * other.a + self.c * other.b,
            b: self.b * other.a + self.d * other.b,
            c: self.a * other.c + self.c * other.d,
            d: self.b * other.c + self.d * other.d,
            e: self.a * other.e + self.c * other.f + self.e,
            f: self.b * other.e + self.d * other.f + self.f,
        }
    }

    fn apply(self, point: Point) -> Point {
        Point {
            x: point.x * self.a + point.y * self.c + self.e,
            y: point.x * self.b + point.y * self.d + self.f,
        }
    }

    fn inverse(self) -> Option<Self> {
        let determinant = self.a * self.d - self.c * self.b;
        if determinant.abs() < 1e-10 {
            return None;
        }
        Some(Self {
            a: self.d / determinant,
            b: -self.b / determinant,
            c: -self.c / determinant,
            d: self.a / determinant,
            e: (self.c * self.f - self.d * self.e) / determinant,
            f: (self.b * self.e - self.a * self.f) / determinant,
        })
    }

    fn is_unit(self) -> bool {
        (self.a - 1.0).abs() < 1e-9
            && self.b.abs() < 1e-9
            && self.c.abs() < 1e-9
            && (self.d - 1.0).abs() < 1e-9
            && self.e.abs() < 1e-9
            && self.f.abs() < 1e-9
    }

    fn to_value(self) -> Value {
        Value::map([
            (kw("a"), Value::Double(self.a)),
            (kw("b"), Value::Double(self.b)),
            (kw("c"), Value::Double(self.c)),
            (kw("d"), Value::Double(self.d)),
            (kw("e"), Value::Double(self.e)),
            (kw("f"), Value::Double(self.f)),
        ])
    }
}
