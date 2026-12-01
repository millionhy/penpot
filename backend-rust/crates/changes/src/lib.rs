//! A first subset of `app.common.files.changes/process-changes`.
//!
//! The Clojure processor dispatches one multimethod per `:type`. This port
//! starts with the page-level changes, plugin data, guides, flows, grids and
//! the color / media / typography collections. Shape changes live in the
//! same dispatcher but get their own milestone; anything not ported yet is a
//! controlled `validation/invalid-change` instead of silently landing.

use errors::Cause;
use transit::{Map, Value};
use uuid::Uuid;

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
        "add-color" => add_color(data, change, timestamp_ms),
        "mod-color" => mod_color(data, change, timestamp_ms),
        "del-color" => del_entry(data, "colors", change),
        "add-media" => put_entry(data, "media", change, "object"),
        "mod-media" => merge_entry(data, "media", change, "object"),
        "del-media" => del_entry(data, "media", change),
        "add-typography" => add_typography(data, change, timestamp_ms),
        "mod-typography" => mod_typography(data, change, timestamp_ms),
        "del-typography" => del_entry(data, "typographies", change),
        other => Err(invalid_change(&format!(
            "change type '{other}' is not ported yet"
        ))),
    }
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
        ])
    }

    fn page(id: Uuid) -> Value {
        Value::map([
            (kw("id"), Value::Uuid(id)),
            (kw("name"), Value::str("Page")),
        ])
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
        let result =
            process_changes_at(&mut data, &[Value::map([(kw("type"), kw("add-obj"))])], AT);
        let cause = result.expect_err("unknown change");
        let data = cause.data().expect("ex-data");
        assert_eq!(
            data.get_kw("code").and_then(Value::as_keyword),
            Some("invalid-change")
        );
    }
}
