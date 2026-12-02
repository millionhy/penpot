//! `ctf/absorb-assets`: embed library assets in a file.
//!
//! `export-binfile` with `:merge-libraries` copies the components, colors and
//! typographies a file uses from each linked library into the file itself.
//! Components get a main instance on a `Main components` page, exactly like
//! `app.common.types.file/absorb-assets`.
//!
//! Known deviations: component copies keep the library shape ids (the
//! reference does too, through `:keep-ids? true`), but placement uses the
//! frame bounds instead of the rotated bounding box. Path content moves with
//! the shape; boolean content does not.

use std::collections::BTreeSet;

use transit::{Map, PathData, Value};
use uuid::Uuid;

use crate::shape::ROOT_SHAPE_ID;

/// Gap between component copies on the `Main components` page.
const GRID_GAP: f64 = 50.0;
/// Name of the page that holds absorbed component mains.
const MAIN_COMPONENTS: &str = "Main components";

/// `ctf/absorb-assets`: return `file_data` with the assets `library_data`
/// contributes copied in and remapped to the file itself.
#[must_use]
pub fn absorb_assets(file_data: &Value, library_data: &Value, now_ms: i64) -> Value {
    let Some(library_id) = library_data.get_kw("id").and_then(Value::as_uuid) else {
        return file_data.clone();
    };
    let Some(file_id) = file_data.get_kw("id").and_then(Value::as_uuid) else {
        return file_data.clone();
    };

    let mut data = file_data.clone();
    let components = used_components(&data, library_data, library_id);
    if !components.is_empty() {
        absorb_components(&mut data, library_id, file_id, &components, now_ms);
    }

    let colors = used_colors(&data, library_data, library_id);
    if !colors.is_empty() {
        absorb_colors(&mut data, library_id, file_id, &colors, now_ms);
    }

    let typographies = used_typographies(&data, library_data, library_id);
    if !typographies.is_empty() {
        absorb_typographies(&mut data, library_id, file_id, &typographies, now_ms);
    }

    data
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContainerKind {
    Page,
    Component,
}

impl ContainerKind {
    fn key(self) -> &'static str {
        match self {
            Self::Page => "pages-index",
            Self::Component => "components",
        }
    }
}

#[derive(Clone, Copy)]
struct Container {
    kind: ContainerKind,
    id: Uuid,
}

struct UsedComponent {
    id: Uuid,
    name: String,
    main_id: Uuid,
    shapes: Vec<Value>,
    source: Value,
}

fn map_mut(value: &mut Value) -> Option<&mut Map> {
    match value {
        Value::Map(map) | Value::OrderedMap(map) | Value::ObjectsMap(map) => Some(map),
        _ => None,
    }
}

fn containers(data: &Value) -> Vec<Container> {
    let mut out = Vec::new();
    if let Some(pages) = data.get_kw("pages-index").and_then(Value::as_map) {
        for key in pages.keys() {
            if let Some(id) = key.as_uuid() {
                out.push(Container {
                    kind: ContainerKind::Page,
                    id,
                });
            }
        }
    }
    if let Some(components) = data.get_kw("components").and_then(Value::as_map) {
        for (key, component) in components.iter() {
            if matches!(component.get_kw("deleted"), Some(Value::Bool(true))) {
                continue;
            }
            if let Some(id) = key.as_uuid() {
                out.push(Container {
                    kind: ContainerKind::Component,
                    id,
                });
            }
        }
    }
    out
}

fn objects(data: &Value, container: Container) -> Option<&Map> {
    data.get_kw(container.kind.key())?
        .as_map()?
        .get(&Value::Uuid(container.id))?
        .get_kw("objects")?
        .as_map()
}

fn with_objects(data: &mut Value, container: Container, f: &mut dyn FnMut(&mut Map)) {
    let key = container.kind.key();
    let Some(root) = map_mut(data) else {
        return;
    };
    let Some(mut top) = root.get_kw(key).and_then(Value::as_map).cloned() else {
        return;
    };
    let Some(entry) = top.get(&Value::Uuid(container.id)).cloned() else {
        return;
    };
    let Some(mut entry_map) = entry.as_map().cloned() else {
        return;
    };
    let mut objects = entry_map
        .get_kw("objects")
        .and_then(Value::as_map)
        .cloned()
        .unwrap_or_default();
    f(&mut objects);
    entry_map.insert(Value::kw("objects"), Value::Map(objects));
    top.insert(Value::Uuid(container.id), Value::Map(entry_map));
    root.insert(Value::kw(key), Value::Map(top));
}

fn any_shape(data: &Value, mut predicate: impl FnMut(&Map) -> bool) -> bool {
    containers(data).into_iter().any(|container| {
        objects(data, container).is_some_and(|objects| {
            objects
                .values()
                .filter_map(Value::as_map)
                .any(&mut predicate)
        })
    })
}

fn used_components(data: &Value, library: &Value, library_id: Uuid) -> Vec<UsedComponent> {
    let Some(components) = library.get_kw("components").and_then(Value::as_map) else {
        return Vec::new();
    };
    let mut used = Vec::new();
    for (key, component) in components.iter() {
        if matches!(component.get_kw("deleted"), Some(Value::Bool(true))) {
            continue;
        }
        let Some(id) = key.as_uuid() else {
            continue;
        };
        let is_used = any_shape(data, |shape| {
            shape.get_kw("component-id").and_then(Value::as_uuid) == Some(id)
                && shape.get_kw("component-file").and_then(Value::as_uuid) == Some(library_id)
        });
        if !is_used {
            continue;
        }
        let Some(main_id) = component
            .get_kw("main-instance-id")
            .and_then(Value::as_uuid)
        else {
            continue;
        };
        let Some(main_page) = component
            .get_kw("main-instance-page")
            .and_then(Value::as_uuid)
        else {
            continue;
        };
        let shapes = component_shapes(library, main_page, main_id);
        if shapes.is_empty() {
            continue;
        }
        used.push(UsedComponent {
            id,
            name: component
                .get_kw("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            main_id,
            shapes,
            source: component.clone(),
        });
    }
    used.sort_by(|a, b| a.name.cmp(&b.name));
    used
}

fn component_shapes(library: &Value, page_id: Uuid, root_id: Uuid) -> Vec<Value> {
    let Some(objects) = library
        .get_kw("pages-index")
        .and_then(Value::as_map)
        .and_then(|pages| pages.get(&Value::Uuid(page_id)))
        .and_then(|page| page.get_kw("objects"))
        .and_then(Value::as_map)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    collect_shape(objects, &Value::Uuid(root_id), &mut seen, &mut out);
    out
}

fn collect_shape(objects: &Map, id: &Value, seen: &mut BTreeSet<Uuid>, out: &mut Vec<Value>) {
    let Some(shape) = objects.get(id) else {
        return;
    };
    let Some(shape_id) = id.as_uuid() else {
        return;
    };
    if !seen.insert(shape_id) {
        return;
    }
    out.push(shape.clone());
    if let Some(children) = shape.get_kw("shapes").and_then(Value::items) {
        for child in children {
            collect_shape(objects, child, seen, out);
        }
    }
}

fn absorb_components(
    data: &mut Value,
    library_id: Uuid,
    file_id: Uuid,
    components: &[UsedComponent],
    now_ms: i64,
) {
    let (page_id, start) = ensure_main_components_page(data);
    let positions = grid_positions(components, start);
    for (component, position) in components.iter().zip(positions) {
        let Some(root) = component.shapes.first().and_then(Value::as_map) else {
            continue;
        };
        let Some((x, y, _, _)) = bounds(root) else {
            continue;
        };
        let delta = (position.0 - x, position.1 - y);
        with_objects(
            data,
            Container {
                kind: ContainerKind::Page,
                id: page_id,
            },
            &mut |objects| {
                for (index, shape) in component.shapes.iter().enumerate() {
                    let Some(mut map) = shape.as_map().cloned() else {
                        continue;
                    };
                    move_shape(&mut map, delta.0, delta.1);
                    map.remove(&Value::kw("touched"));
                    map.remove(&Value::kw("variant-id"));
                    map.remove(&Value::kw("variant-name"));
                    map.remove(&Value::kw("shape-ref"));
                    if index == 0 {
                        map.insert(Value::kw("main-instance"), Value::Bool(true));
                        map.insert(Value::kw("component-id"), Value::Uuid(component.id));
                        map.insert(Value::kw("component-file"), Value::Uuid(file_id));
                        map.insert(Value::kw("component-root"), Value::Bool(true));
                        map.insert(Value::kw("parent-id"), Value::Uuid(ROOT_SHAPE_ID));
                        map.insert(Value::kw("frame-id"), Value::Uuid(ROOT_SHAPE_ID));
                    } else {
                        map.remove(&Value::kw("component-root"));
                    }
                    objects.insert(Value::Uuid(shape_id(shape)), Value::Map(map));
                }
                append_root_child(objects, component.main_id);
            },
        );
        insert_component(data, component, page_id, now_ms);
        remap_component_instances(data, library_id, file_id, component.id);
    }
}

fn ensure_main_components_page(data: &mut Value) -> (Uuid, (f64, f64)) {
    let existing = data
        .get_kw("pages-index")
        .and_then(Value::as_map)
        .and_then(|pages| {
            pages.iter().find_map(|(key, page)| {
                (page.get_kw("name").and_then(Value::as_str) == Some(MAIN_COMPONENTS))
                    .then(|| key.as_uuid())
                    .flatten()
            })
        });
    if let Some(id) = existing {
        let mut start: (f64, f64) = (0.0, 0.0);
        if let Some(objects) = objects(
            data,
            Container {
                kind: ContainerKind::Page,
                id,
            },
        ) {
            for shape in objects.values().filter_map(Value::as_map) {
                if let Some((x, y, _, height)) = bounds(shape) {
                    start.0 = start.0.min(x);
                    start.1 = start.1.max(y + height + GRID_GAP);
                }
            }
        }
        return (id, start);
    }

    let id = Uuid::new_v4();
    let page = empty_page(id);
    let Some(root) = map_mut(data) else {
        return (id, (0.0, 0.0));
    };
    let mut pages_index = root
        .get_kw("pages-index")
        .and_then(Value::as_map)
        .cloned()
        .unwrap_or_default();
    pages_index.insert(Value::Uuid(id), page);
    root.insert(Value::kw("pages-index"), Value::Map(pages_index));
    let pages = root.get_kw("pages").cloned();
    if let Some(page_ids) = pages {
        if let Some(updated) = append_item(&page_ids, Value::Uuid(id)) {
            root.insert(Value::kw("pages"), updated);
        }
    }
    (id, (0.0, 0.0))
}

#[allow(
    clippy::cast_precision_loss,
    reason = "grid indices are bounded by the component count"
)]
fn grid_positions(components: &[UsedComponent], start: (f64, f64)) -> Vec<(f64, f64)> {
    let bounds: Vec<(f64, f64, f64, f64)> = components
        .iter()
        .filter_map(|component| component.shapes.first())
        .filter_map(Value::as_map)
        .filter_map(bounds)
        .collect();
    if bounds.len() != components.len() || bounds.is_empty() {
        return Vec::new();
    }
    let count = bounds.len();
    let mut grid = 1usize;
    while grid * grid < count {
        grid += 1;
    }
    let row_size = bounds.iter().map(|b| b.3).fold(f64::NEG_INFINITY, f64::max) + GRID_GAP;
    let column_size = bounds.iter().map(|b| b.2).fold(f64::NEG_INFINITY, f64::max) + GRID_GAP;
    (0..count)
        .map(|index| {
            let row = index / grid;
            let column = index % grid;
            (
                start.0 + column as f64 * column_size,
                start.1 + row as f64 * row_size,
            )
        })
        .collect()
}

fn insert_component(data: &mut Value, component: &UsedComponent, page_id: Uuid, now_ms: i64) {
    let Some(root) = map_mut(data) else {
        return;
    };
    let mut components = root
        .get_kw("components")
        .and_then(Value::as_map)
        .cloned()
        .unwrap_or_default();
    let mut entry = Map::new();
    entry.insert(Value::kw("id"), Value::Uuid(component.id));
    entry.insert(Value::kw("name"), Value::str(component.name.clone()));
    for key in ["path", "annotation", "variant-id", "variant-properties"] {
        if let Some(value) = component.source.get_kw(key) {
            entry.insert(Value::kw(key), value.clone());
        }
    }
    entry.insert(
        Value::kw("main-instance-id"),
        Value::Uuid(component.main_id),
    );
    entry.insert(Value::kw("main-instance-page"), Value::Uuid(page_id));
    entry.insert(Value::kw("modified-at"), Value::Instant(now_ms));
    components.insert(Value::Uuid(component.id), Value::Map(entry));
    root.insert(Value::kw("components"), Value::Map(components));
}

fn remap_component_instances(data: &mut Value, library_id: Uuid, file_id: Uuid, component: Uuid) {
    for container in containers(data) {
        with_objects(data, container, &mut |objects| {
            let ids: Vec<Value> = objects
                .iter()
                .filter(|(_, shape)| {
                    shape.get_kw("component-id").and_then(Value::as_uuid) == Some(component)
                        && shape.get_kw("component-file").and_then(Value::as_uuid)
                            == Some(library_id)
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in ids {
                if let Some(mut shape) = objects.get(&id).and_then(Value::as_map).cloned() {
                    shape.insert(Value::kw("component-file"), Value::Uuid(file_id));
                    objects.insert(id, Value::Map(shape));
                }
            }
        });
    }
}

fn used_colors(data: &Value, library: &Value, library_id: Uuid) -> Vec<(Uuid, Value)> {
    let Some(colors) = library.get_kw("colors").and_then(Value::as_map) else {
        return Vec::new();
    };
    colors
        .iter()
        .filter_map(|(key, color)| {
            let id = key.as_uuid()?;
            let uses = any_shape(data, |shape| uses_color(shape, id, library_id));
            uses.then(|| (id, color.clone()))
        })
        .collect()
}

fn absorb_colors(
    data: &mut Value,
    library_id: Uuid,
    file_id: Uuid,
    colors: &[(Uuid, Value)],
    now_ms: i64,
) {
    insert_assets(data, "colors", colors, now_ms);
    for container in containers(data) {
        with_objects(data, container, &mut |objects| {
            let ids: Vec<Value> = objects.keys().cloned().collect();
            for id in ids {
                let Some(mut shape) = objects.get(&id).and_then(Value::as_map).cloned() else {
                    continue;
                };
                let mut changed = false;
                for (color, _) in colors {
                    changed |= remap_color(&mut shape, *color, library_id, file_id);
                }
                if changed {
                    objects.insert(id, Value::Map(shape));
                }
            }
        });
    }
}

fn used_typographies(data: &Value, library: &Value, library_id: Uuid) -> Vec<(Uuid, Value)> {
    let Some(typographies) = library.get_kw("typographies").and_then(Value::as_map) else {
        return Vec::new();
    };
    typographies
        .iter()
        .filter_map(|(key, typography)| {
            let id = key.as_uuid()?;
            let uses = any_shape(data, |shape| uses_typography(shape, id, library_id));
            uses.then(|| (id, typography.clone()))
        })
        .collect()
}

fn absorb_typographies(
    data: &mut Value,
    library_id: Uuid,
    file_id: Uuid,
    typographies: &[(Uuid, Value)],
    now_ms: i64,
) {
    insert_assets(data, "typographies", typographies, now_ms);
    for container in containers(data) {
        with_objects(data, container, &mut |objects| {
            let ids: Vec<Value> = objects.keys().cloned().collect();
            for id in ids {
                let Some(mut shape) = objects.get(&id).and_then(Value::as_map).cloned() else {
                    continue;
                };
                let mut changed = false;
                for (typography, _) in typographies {
                    changed |= remap_typography(&mut shape, *typography, library_id, file_id);
                }
                if changed {
                    objects.insert(id, Value::Map(shape));
                }
            }
        });
    }
}

fn insert_assets(data: &mut Value, key: &str, assets: &[(Uuid, Value)], now_ms: i64) {
    let Some(root) = map_mut(data) else {
        return;
    };
    let mut entries = root
        .get_kw(key)
        .and_then(Value::as_map)
        .cloned()
        .unwrap_or_default();
    for (id, asset) in assets {
        let Some(mut map) = asset.as_map().cloned() else {
            continue;
        };
        map.insert(Value::kw("modified-at"), Value::Instant(now_ms));
        entries.insert(Value::Uuid(*id), Value::Map(map));
    }
    root.insert(Value::kw(key), Value::Map(entries));
}

fn uses_color(shape: &Map, color: Uuid, library: Uuid) -> bool {
    paint_uses(
        shape,
        "fills",
        "fill-color-ref-id",
        "fill-color-ref-file",
        color,
        library,
    ) || paint_uses(
        shape,
        "strokes",
        "stroke-color-ref-id",
        "stroke-color-ref-file",
        color,
        library,
    ) || nested_uses(shape, "shadow", color, library)
        || nested_uses(shape, "grids", color, library)
        || shape
            .get_kw("content")
            .is_some_and(|content| node_uses_color(content, color, library))
}

fn paint_uses(
    map: &Map,
    list: &str,
    id_key: &str,
    file_key: &str,
    color: Uuid,
    library: Uuid,
) -> bool {
    map.get_kw(list)
        .and_then(Value::items)
        .is_some_and(|items| {
            items.iter().any(|item| {
                item.get_kw(id_key).and_then(Value::as_uuid) == Some(color)
                    && item.get_kw(file_key).and_then(Value::as_uuid) == Some(library)
            })
        })
}

fn nested_uses(shape: &Map, list: &str, color: Uuid, library: Uuid) -> bool {
    let nested = match list {
        "shadow" => "color",
        _ => "params",
    };
    shape
        .get_kw(list)
        .and_then(Value::items)
        .is_some_and(|items| {
            items.iter().any(|item| {
                item.get_kw(nested)
                    .and_then(|value| match list {
                        "shadow" => Some(value),
                        _ => value.get_kw("color"),
                    })
                    .is_some_and(|color_map| {
                        color_map.get_kw("ref-id").and_then(Value::as_uuid) == Some(color)
                            && color_map.get_kw("ref-file").and_then(Value::as_uuid)
                                == Some(library)
                    })
            })
        })
}

fn node_uses_color(node: &Value, color: Uuid, library: Uuid) -> bool {
    let Some(map) = node.as_map() else {
        return false;
    };
    paint_uses(
        map,
        "fills",
        "fill-color-ref-id",
        "fill-color-ref-file",
        color,
        library,
    ) || paint_uses(
        map,
        "strokes",
        "stroke-color-ref-id",
        "stroke-color-ref-file",
        color,
        library,
    ) || map
        .get_kw("children")
        .and_then(Value::items)
        .is_some_and(|children| {
            children
                .iter()
                .any(|child| node_uses_color(child, color, library))
        })
}

fn remap_color(shape: &mut Map, color: Uuid, library: Uuid, file: Uuid) -> bool {
    let mut changed = false;
    changed |= remap_paint(
        shape,
        "fills",
        "fill-color-ref-id",
        "fill-color-ref-file",
        color,
        library,
        file,
    );
    changed |= remap_paint(
        shape,
        "strokes",
        "stroke-color-ref-id",
        "stroke-color-ref-file",
        color,
        library,
        file,
    );
    changed |= remap_nested(shape, "shadow", color, library, file);
    changed |= remap_nested(shape, "grids", color, library, file);
    if let Some(content) = shape.get_kw("content").cloned() {
        let updated = remap_node_color(&content, color, library, file);
        if updated != content {
            shape.insert(Value::kw("content"), updated);
            changed = true;
        }
    }
    changed
}

fn remap_paint(
    map: &mut Map,
    list: &str,
    id_key: &str,
    file_key: &str,
    color: Uuid,
    library: Uuid,
    file: Uuid,
) -> bool {
    let Some(value) = map.get_kw(list).cloned() else {
        return false;
    };
    let Some(updated) = map_items(&value, &mut |item| {
        let Some(item_map) = item.as_map() else {
            return item.clone();
        };
        if item_map.get_kw(id_key).and_then(Value::as_uuid) != Some(color)
            || item_map.get_kw(file_key).and_then(Value::as_uuid) != Some(library)
        {
            return item.clone();
        }
        let mut new_map = item_map.clone();
        new_map.insert(Value::kw(file_key), Value::Uuid(file));
        Value::Map(new_map)
    }) else {
        return false;
    };
    if updated == value {
        return false;
    }
    map.insert(Value::kw(list), updated);
    true
}

fn remap_nested(shape: &mut Map, list: &str, color: Uuid, library: Uuid, file: Uuid) -> bool {
    let nested = match list {
        "shadow" => "color",
        _ => "params",
    };
    let Some(value) = shape.get_kw(list).cloned() else {
        return false;
    };
    let Some(updated) = map_items(&value, &mut |item| {
        let Some(item_map) = item.as_map() else {
            return item.clone();
        };
        let Some(container) = item_map.get_kw(nested).and_then(Value::as_map).cloned() else {
            return item.clone();
        };
        let color_map = match list {
            "shadow" => Some(container.clone()),
            _ => container.get_kw("color").and_then(Value::as_map).cloned(),
        };
        let Some(mut color_map) = color_map else {
            return item.clone();
        };
        if color_map.get_kw("ref-id").and_then(Value::as_uuid) != Some(color)
            || color_map.get_kw("ref-file").and_then(Value::as_uuid) != Some(library)
        {
            return item.clone();
        }
        color_map.insert(Value::kw("ref-file"), Value::Uuid(file));
        let mut new_map = item_map.clone();
        if list == "shadow" {
            new_map.insert(Value::kw(nested), Value::Map(color_map));
        } else {
            let mut params = container;
            params.insert(Value::kw("color"), Value::Map(color_map));
            new_map.insert(Value::kw(nested), Value::Map(params));
        }
        Value::Map(new_map)
    }) else {
        return false;
    };
    if updated == value {
        return false;
    }
    shape.insert(Value::kw(list), updated);
    true
}

fn remap_node_color(node: &Value, color: Uuid, library: Uuid, file: Uuid) -> Value {
    let Some(map) = node.as_map() else {
        return node.clone();
    };
    let mut new_map = map.clone();
    remap_paint(
        &mut new_map,
        "fills",
        "fill-color-ref-id",
        "fill-color-ref-file",
        color,
        library,
        file,
    );
    remap_paint(
        &mut new_map,
        "strokes",
        "stroke-color-ref-id",
        "stroke-color-ref-file",
        color,
        library,
        file,
    );
    if let Some(children) = map.get_kw("children").cloned() {
        if let Some(updated) = map_items(&children, &mut |child| {
            remap_node_color(child, color, library, file)
        }) {
            new_map.insert(Value::kw("children"), updated);
        }
    }
    Value::Map(new_map)
}

fn uses_typography(shape: &Map, typography: Uuid, library: Uuid) -> bool {
    shape
        .get_kw("content")
        .is_some_and(|content| node_uses_typography(content, typography, library))
}

fn node_uses_typography(node: &Value, typography: Uuid, library: Uuid) -> bool {
    let Some(map) = node.as_map() else {
        return false;
    };
    if map.get_kw("typography-ref-id").and_then(Value::as_uuid) == Some(typography)
        && map.get_kw("typography-ref-file").and_then(Value::as_uuid) == Some(library)
    {
        return true;
    }
    map.get_kw("children")
        .and_then(Value::items)
        .is_some_and(|children| {
            children
                .iter()
                .any(|child| node_uses_typography(child, typography, library))
        })
}

fn remap_typography(shape: &mut Map, typography: Uuid, library: Uuid, file: Uuid) -> bool {
    let Some(content) = shape.get_kw("content").cloned() else {
        return false;
    };
    let updated = remap_node_typography(&content, typography, library, file);
    if updated == content {
        return false;
    }
    shape.insert(Value::kw("content"), updated);
    true
}

fn remap_node_typography(node: &Value, typography: Uuid, library: Uuid, file: Uuid) -> Value {
    let Some(map) = node.as_map() else {
        return node.clone();
    };
    let mut new_map = map.clone();
    if map.get_kw("typography-ref-id").and_then(Value::as_uuid) == Some(typography)
        && map.get_kw("typography-ref-file").and_then(Value::as_uuid) == Some(library)
    {
        new_map.insert(Value::kw("typography-ref-file"), Value::Uuid(file));
    }
    if let Some(children) = map.get_kw("children").cloned() {
        if let Some(updated) = map_items(&children, &mut |child| {
            remap_node_typography(child, typography, library, file)
        }) {
            new_map.insert(Value::kw("children"), updated);
        }
    }
    Value::Map(new_map)
}

fn append_root_child(objects: &mut Map, id: Uuid) {
    let key = Value::Uuid(ROOT_SHAPE_ID);
    let Some(root) = objects.get(&key).and_then(Value::as_map).cloned() else {
        return;
    };
    let Some(shapes) = root.get_kw("shapes").cloned() else {
        return;
    };
    if let Some(updated) = append_item(&shapes, Value::Uuid(id)) {
        let mut new_root = root;
        new_root.insert(Value::kw("shapes"), updated);
        objects.insert(key, Value::Map(new_root));
    }
}

fn append_item(sequence: &Value, item: Value) -> Option<Value> {
    match sequence {
        Value::List(items) => {
            let mut items = items.clone();
            items.push(item);
            Some(Value::List(items))
        }
        Value::Array(items) => {
            let mut items = items.clone();
            items.push(item);
            Some(Value::Array(items))
        }
        _ => None,
    }
}

fn map_items(value: &Value, f: &mut dyn FnMut(&Value) -> Value) -> Option<Value> {
    match value {
        Value::List(items) => Some(Value::List(items.iter().map(f).collect())),
        Value::Array(items) => Some(Value::Array(items.iter().map(f).collect())),
        _ => None,
    }
}

fn shape_id(shape: &Value) -> Uuid {
    shape
        .get_kw("id")
        .and_then(Value::as_uuid)
        .unwrap_or(ROOT_SHAPE_ID)
}

fn bounds(shape: &Map) -> Option<(f64, f64, f64, f64)> {
    if let Some(points) = shape.get_kw("points").and_then(Value::items) {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for point in points {
            let x = point.get_kw("x").and_then(Value::as_f64)?;
            let y = point.get_kw("y").and_then(Value::as_f64)?;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        if min_x.is_finite() && min_y.is_finite() {
            return Some((min_x, min_y, max_x - min_x, max_y - min_y));
        }
    }
    let x = shape.get_kw("x").and_then(Value::as_f64)?;
    let y = shape.get_kw("y").and_then(Value::as_f64)?;
    let width = shape.get_kw("width").and_then(Value::as_f64).unwrap_or(0.0);
    let height = shape
        .get_kw("height")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    Some((x, y, width, height))
}

fn move_shape(shape: &mut Map, dx: f64, dy: f64) {
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    shift_key(shape, "x", dx);
    shift_key(shape, "y", dy);
    if let Some(selrect) = shape.get_kw("selrect").and_then(Value::as_map).cloned() {
        let mut selrect = selrect;
        shift_key(&mut selrect, "x", dx);
        shift_key(&mut selrect, "y", dy);
        shape.insert(Value::kw("selrect"), Value::Map(selrect));
    }
    if let Some(points) = shape.get_kw("points").cloned() {
        if let Some(updated) = map_items(&points, &mut |point| {
            let Some(map) = point.as_map() else {
                return point.clone();
            };
            let mut map = map.clone();
            shift_key(&mut map, "x", dx);
            shift_key(&mut map, "y", dy);
            Value::Map(map)
        }) {
            shape.insert(Value::kw("points"), updated);
        }
    }
    if let Some(position_data) = shape.get_kw("position-data").cloned() {
        if let Some(updated) = map_items(&position_data, &mut |point| {
            let Some(map) = point.as_map() else {
                return point.clone();
            };
            let mut map = map.clone();
            shift_key(&mut map, "x", dx);
            shift_key(&mut map, "y", dy);
            Value::Map(map)
        }) {
            shape.insert(Value::kw("position-data"), updated);
        }
    }
    if let Some(Value::PathData(path)) = shape.get_kw("content") {
        shape.insert(
            Value::kw("content"),
            Value::PathData(move_path(path, dx, dy)),
        );
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "shape coordinates are small integers"
)]
fn shift_key(map: &mut Map, key: &str, delta: f64) {
    let Some(value) = map.get_kw(key).cloned() else {
        return;
    };
    let shifted = match value {
        Value::Integer(value) => Some(value as f64 + delta),
        Value::Double(value) => Some(value + delta),
        _ => None,
    };
    if let Some(value) = shifted {
        map.insert(Value::kw(key), Value::Double(value));
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "path coordinates are float32 on the wire"
)]
fn move_path(path: &PathData, dx: f64, dy: f64) -> PathData {
    let mut bytes = path.as_bytes().to_vec();
    let dx = dx as f32;
    let dy = dy as f32;
    let mut offset = 0;
    while offset + PathData::SEGMENT_U8_SIZE <= bytes.len() {
        let code = i16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
        let mut shift = |at: usize, delta: f32| {
            let value =
                f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
            bytes[at..at + 4].copy_from_slice(&(value + delta).to_le_bytes());
        };
        match code {
            1 | 2 => {
                shift(20, dx);
                shift(24, dy);
            }
            3 => {
                shift(4, dx);
                shift(8, dy);
                shift(12, dx);
                shift(16, dy);
                shift(20, dx);
                shift(24, dy);
            }
            _ => {}
        }
        offset += PathData::SEGMENT_U8_SIZE;
    }
    PathData::from_bytes(bytes)
}

fn empty_page(id: Uuid) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(id)),
        (Value::kw("name"), Value::str(MAIN_COMPONENTS)),
        (
            Value::kw("objects"),
            Value::map([(Value::Uuid(ROOT_SHAPE_ID), root_frame())]),
        ),
    ])
}

fn root_frame() -> Value {
    let point = |x: f64, y: f64| {
        Value::map([
            (Value::kw("x"), Value::Double(x)),
            (Value::kw("y"), Value::Double(y)),
        ])
    };
    Value::map([
        (Value::kw("id"), Value::Uuid(ROOT_SHAPE_ID)),
        (Value::kw("type"), Value::kw("frame")),
        (Value::kw("name"), Value::str("Root Frame")),
        (Value::kw("parent-id"), Value::Uuid(ROOT_SHAPE_ID)),
        (Value::kw("frame-id"), Value::Uuid(ROOT_SHAPE_ID)),
        (Value::kw("x"), Value::Double(0.0)),
        (Value::kw("y"), Value::Double(0.0)),
        (Value::kw("width"), Value::Double(0.01)),
        (Value::kw("height"), Value::Double(0.01)),
        (Value::kw("rotation"), Value::Double(0.0)),
        (
            Value::kw("selrect"),
            Value::map([
                (Value::kw("x"), Value::Double(0.0)),
                (Value::kw("y"), Value::Double(0.0)),
                (Value::kw("width"), Value::Double(0.01)),
                (Value::kw("height"), Value::Double(0.01)),
            ]),
        ),
        (
            Value::kw("points"),
            Value::array([
                point(0.0, 0.0),
                point(0.01, 0.0),
                point(0.01, 0.01),
                point(0.0, 0.01),
            ]),
        ),
        (Value::kw("shapes"), Value::array([])),
        (
            Value::kw("fills"),
            Value::array([Value::map([
                (Value::kw("fill-color"), Value::str("#FFFFFF")),
                (Value::kw("fill-opacity"), Value::Double(1.0)),
            ])]),
        ),
        (Value::kw("strokes"), Value::array([])),
        (Value::kw("r1"), Value::Double(0.0)),
        (Value::kw("r2"), Value::Double(0.0)),
        (Value::kw("r3"), Value::Double(0.0)),
        (Value::kw("r4"), Value::Double(0.0)),
        (Value::kw("hide-fill-on-export"), Value::Bool(false)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: Uuid = Uuid::from_u128(1);
    const PAGE: Uuid = Uuid::from_u128(2);
    const LIBRARY: Uuid = Uuid::from_u128(3);
    const LIB_PAGE: Uuid = Uuid::from_u128(4);
    const COMPONENT: Uuid = Uuid::from_u128(5);
    const COMPONENT_ROOT: Uuid = Uuid::from_u128(6);
    const COMPONENT_CHILD: Uuid = Uuid::from_u128(7);
    const INSTANCE: Uuid = Uuid::from_u128(8);
    const COLOR: Uuid = Uuid::from_u128(9);
    const TYPOGRAPHY: Uuid = Uuid::from_u128(10);

    fn target_file() -> Value {
        Value::map([
            (Value::kw("id"), Value::Uuid(FILE)),
            (Value::kw("pages"), Value::vector([Value::Uuid(PAGE)])),
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(PAGE),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(PAGE)),
                        (Value::kw("name"), Value::str("Page 1")),
                        (
                            Value::kw("objects"),
                            Value::map([(Value::Uuid(INSTANCE), instance())]),
                        ),
                    ]),
                )]),
            ),
        ])
    }

    fn instance() -> Value {
        Value::map([
            (Value::kw("id"), Value::Uuid(INSTANCE)),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("component-id"), Value::Uuid(COMPONENT)),
            (Value::kw("component-file"), Value::Uuid(LIBRARY)),
            (
                Value::kw("fills"),
                Value::array([Value::map([
                    (Value::kw("fill-color"), Value::str("#000000")),
                    (Value::kw("fill-color-ref-id"), Value::Uuid(COLOR)),
                    (Value::kw("fill-color-ref-file"), Value::Uuid(LIBRARY)),
                ])]),
            ),
            (
                Value::kw("content"),
                Value::map([
                    (Value::kw("type"), Value::str("root")),
                    (
                        Value::kw("children"),
                        Value::vector([Value::map([
                            (Value::kw("typography-ref-id"), Value::Uuid(TYPOGRAPHY)),
                            (Value::kw("typography-ref-file"), Value::Uuid(LIBRARY)),
                        ])]),
                    ),
                ]),
            ),
        ])
    }

    fn library() -> Value {
        Value::map([
            (Value::kw("id"), Value::Uuid(LIBRARY)),
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(LIB_PAGE),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(LIB_PAGE)),
                        (Value::kw("name"), Value::str("Library")),
                        (
                            Value::kw("objects"),
                            Value::map([
                                (Value::Uuid(COMPONENT_ROOT), component_root()),
                                (Value::Uuid(COMPONENT_CHILD), component_child()),
                            ]),
                        ),
                    ]),
                )]),
            ),
            (
                Value::kw("components"),
                Value::map([(
                    Value::Uuid(COMPONENT),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(COMPONENT)),
                        (Value::kw("name"), Value::str("Card")),
                        (Value::kw("main-instance-id"), Value::Uuid(COMPONENT_ROOT)),
                        (Value::kw("main-instance-page"), Value::Uuid(LIB_PAGE)),
                    ]),
                )]),
            ),
            (
                Value::kw("colors"),
                Value::map([(
                    Value::Uuid(COLOR),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(COLOR)),
                        (Value::kw("name"), Value::str("Brand")),
                        (Value::kw("color"), Value::str("#123456")),
                    ]),
                )]),
            ),
            (
                Value::kw("typographies"),
                Value::map([(
                    Value::Uuid(TYPOGRAPHY),
                    Value::map([
                        (Value::kw("id"), Value::Uuid(TYPOGRAPHY)),
                        (Value::kw("name"), Value::str("Body")),
                    ]),
                )]),
            ),
        ])
    }

    fn component_root() -> Value {
        Value::map([
            (Value::kw("id"), Value::Uuid(COMPONENT_ROOT)),
            (Value::kw("type"), Value::kw("frame")),
            (Value::kw("name"), Value::str("Card")),
            (Value::kw("x"), Value::Double(100.0)),
            (Value::kw("y"), Value::Double(200.0)),
            (Value::kw("width"), Value::Double(100.0)),
            (Value::kw("height"), Value::Double(50.0)),
            (
                Value::kw("shapes"),
                Value::vector([Value::Uuid(COMPONENT_CHILD)]),
            ),
            (Value::kw("component-id"), Value::Uuid(COMPONENT)),
            (Value::kw("component-file"), Value::Uuid(LIBRARY)),
            (Value::kw("component-root"), Value::Bool(true)),
        ])
    }

    fn component_child() -> Value {
        Value::map([
            (Value::kw("id"), Value::Uuid(COMPONENT_CHILD)),
            (Value::kw("type"), Value::kw("rect")),
            (Value::kw("x"), Value::Double(110.0)),
            (Value::kw("y"), Value::Double(210.0)),
            (Value::kw("width"), Value::Double(20.0)),
            (Value::kw("height"), Value::Double(20.0)),
            (Value::kw("parent-id"), Value::Uuid(COMPONENT_ROOT)),
            (Value::kw("frame-id"), Value::Uuid(COMPONENT_ROOT)),
            (Value::kw("shape-ref"), Value::Uuid(COMPONENT_CHILD)),
        ])
    }

    #[test]
    fn absorbs_components_colors_and_typographies() {
        let data = absorb_assets(&target_file(), &library(), 1234);

        let components = data.get_kw("components").and_then(Value::as_map);
        let component = components.and_then(|map| map.get(&Value::Uuid(COMPONENT)));
        assert!(component.is_some(), "component should be copied");

        let main_page = data
            .get_kw("pages-index")
            .and_then(Value::as_map)
            .and_then(|pages| {
                pages.values().find(|page| {
                    page.get_kw("name").and_then(Value::as_str) == Some(MAIN_COMPONENTS)
                })
            })
            .expect("main components page");
        let main_page_id = main_page.get_kw("id").and_then(Value::as_uuid);
        assert_eq!(
            component
                .and_then(|component| component.get_kw("main-instance-page"))
                .and_then(Value::as_uuid),
            main_page_id
        );

        let objects = main_page.get_kw("objects").and_then(Value::as_map).unwrap();
        let root = objects
            .get(&Value::Uuid(COMPONENT_ROOT))
            .and_then(Value::as_map)
            .expect("component root");
        assert_eq!(root.get_kw("main-instance"), Some(&Value::Bool(true)));
        assert_eq!(
            root.get_kw("component-file").and_then(Value::as_uuid),
            Some(FILE)
        );
        assert_eq!(
            root.get_kw("x").and_then(Value::as_f64),
            Some(0.0),
            "root moves to the grid origin"
        );
        let child = objects
            .get(&Value::Uuid(COMPONENT_CHILD))
            .and_then(Value::as_map)
            .expect("component child");
        assert_eq!(child.get_kw("x").and_then(Value::as_f64), Some(10.0));
        assert_eq!(child.get_kw("y").and_then(Value::as_f64), Some(10.0));
        assert!(child.get_kw("shape-ref").is_none());

        let instance = data
            .get_kw("pages-index")
            .and_then(Value::as_map)
            .and_then(|pages| pages.get(&Value::Uuid(PAGE)))
            .and_then(|page| page.get_kw("objects"))
            .and_then(Value::as_map)
            .and_then(|objects| objects.get(&Value::Uuid(INSTANCE)))
            .unwrap();
        assert_eq!(
            instance.get_kw("component-file").and_then(Value::as_uuid),
            Some(FILE),
            "instance now points at the local copy"
        );
        assert_eq!(
            instance
                .get_kw("fills")
                .and_then(Value::items)
                .and_then(|fills| fills.first().copied())
                .and_then(|fill| fill.get_kw("fill-color-ref-file").and_then(Value::as_uuid)),
            Some(FILE),
            "fill now points at the local color"
        );
        assert!(data
            .get_kw("colors")
            .and_then(Value::as_map)
            .is_some_and(|colors| colors.get(&Value::Uuid(COLOR)).is_some()));
        let node = data
            .get_kw("pages-index")
            .and_then(Value::as_map)
            .and_then(|pages| pages.get(&Value::Uuid(PAGE)))
            .and_then(|page| page.get_kw("objects"))
            .and_then(Value::as_map)
            .and_then(|objects| objects.get(&Value::Uuid(INSTANCE)))
            .and_then(|shape| shape.get_kw("content"))
            .and_then(|content| content.get_kw("children"))
            .and_then(Value::items)
            .and_then(|children| children.first().copied())
            .unwrap();
        assert_eq!(
            node.get_kw("typography-ref-file").and_then(Value::as_uuid),
            Some(FILE),
            "typography now points at the local copy"
        );
        assert!(data
            .get_kw("typographies")
            .and_then(Value::as_map)
            .is_some_and(|map| map.get(&Value::Uuid(TYPOGRAPHY)).is_some()));
    }

    #[test]
    fn unused_assets_stay_out() {
        let data = absorb_assets(&target_file(), &library(), 1234);
        let colors = data.get_kw("colors").and_then(Value::as_map).unwrap();
        assert_eq!(colors.len(), 1);
        assert_eq!(
            colors
                .get(&Value::Uuid(COLOR))
                .and_then(|color| color.get_kw("modified-at")),
            Some(&Value::Instant(1234))
        );
    }
}
