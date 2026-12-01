//! Profile plugin registry writes (M98).
//!
//! Ports `add-profile-plugin` and `remove-profile-plugin` from
//! `app.rpc.commands.plugins`. The registry lives under `profile.props.plugins`
//! as `{:ids [...] :data {plugin-id entry}}`; both commands lock the profile
//! row, modify that structure and check the complete props document against
//! `profile-props-max-size` before writing.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::{Map, Set, Value};
use uuid::Uuid;

use crate::climit::command_limits;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::{authentication_required, cause, params_validation, profile::props_too_large};

/// `ctp/valid-permissions`.
pub const VALID_PERMISSIONS: &[&str] = &[
    "content:read",
    "content:write",
    "library:read",
    "library:write",
    "comment:read",
    "comment:write",
    "clipboard:read",
    "clipboard:write",
    "user:read",
    "allow:downloads",
    "allow:localstorage",
];

/// `ctp/max-plugins`.
pub const MAX_PLUGINS: usize = 50;

/// `ctp/registry-entry-max-lengths`.
pub const NAME_MAX: usize = 500;
pub const DESCRIPTION_MAX: usize = 4096;
pub const HOST_MAX: usize = 500;
pub const CODE_MAX: usize = 500;
pub const ICON_MAX: usize = 500;

/// Profile registry persistence. Each method owns its transaction.
#[async_trait]
pub trait PluginRegistryStore: Send + Sync {
    /// Lock the profile, add or replace one entry, then return the entry.
    async fn add_plugin(
        &self,
        profile_id: Uuid,
        plugin: &Value,
        max_size: usize,
    ) -> Result<Value, Cause>;

    /// Lock the profile and remove one entry. Returns `true` when a row was
    /// written.
    async fn remove_plugin(
        &self,
        profile_id: Uuid,
        plugin_id: Uuid,
        max_size: usize,
    ) -> Result<bool, Cause>;
}

/// Registers the two profile plugin registry commands.
pub struct PluginCommands {
    store: Arc<dyn PluginRegistryStore>,
    props_max_size: usize,
}

impl PluginCommands {
    #[must_use]
    pub fn new(store: Arc<dyn PluginRegistryStore>, props_max_size: usize) -> Self {
        Self {
            store,
            props_max_size,
        }
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let props_max_size = self.props_max_size;
        registry.register(
            Command::new("add-profile-plugin", move |ctx| {
                add_profile_plugin(Arc::clone(&store), props_max_size, ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "plugin",
                ParamKind::Any,
            )]))
            .climits(command_limits("add-profile-plugin")),
        );

        let store = Arc::clone(&self.store);
        let props_max_size = self.props_max_size;
        registry.register(
            Command::new("remove-profile-plugin", move |ctx| {
                remove_profile_plugin(Arc::clone(&store), props_max_size, ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "plugin-id",
                ParamKind::Uuid,
            )]))
            .climits(command_limits("remove-profile-plugin")),
        );
    }
}

fn add_profile_plugin(
    store: Arc<dyn PluginRegistryStore>,
    props_max_size: usize,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let plugin = ctx.param("plugin").ok_or_else(params_validation)?;
        let plugin = validate_registry_entry(plugin)?;
        let plugin = store
            .add_plugin(profile_id, &plugin, props_max_size)
            .await?;
        Ok(CommandResult::ok(plugin))
    })
}

fn remove_profile_plugin(
    store: Arc<dyn PluginRegistryStore>,
    props_max_size: usize,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let plugin_id = ctx
            .param("plugin-id")
            .and_then(Value::as_uuid)
            .ok_or_else(params_validation)?;
        store
            .remove_plugin(profile_id, plugin_id, props_max_size)
            .await?;
        Ok(CommandResult::empty())
    })
}

/// Validate and normalize `ctp/schema:registry-entry`.
///
/// # Errors
///
/// `params-validation` for missing, mistyped, overlong or extra fields;
/// `invalid-plugin-permissions` with the rejected values in
/// `invalid-permissions`.
pub fn validate_registry_entry(value: &Value) -> Result<Value, Cause> {
    let Some(map) = value.as_map() else {
        return Err(params_validation());
    };
    if map.iter().any(|(key, _)| {
        !matches!(
            key.as_keyword(),
            Some(
                "plugin-id"
                    | "version"
                    | "name"
                    | "description"
                    | "host"
                    | "code"
                    | "icon"
                    | "permissions"
            )
        )
    }) {
        return Err(params_validation());
    }

    let plugin_id = required_string(map, "plugin-id", usize::MAX)?;
    let name = required_string(map, "name", NAME_MAX)?;
    let host = required_string(map, "host", HOST_MAX)?;
    let code = required_string(map, "code", CODE_MAX)?;
    let permissions = required_permissions(map)?;

    let mut out = Map::new();
    out.insert(Value::kw("plugin-id"), Value::str(plugin_id));
    if let Some(version) = optional_integer(map, "version")? {
        out.insert(Value::kw("version"), Value::Integer(version));
    }
    out.insert(Value::kw("name"), Value::str(name));
    if let Some(description) = optional_string(map, "description", DESCRIPTION_MAX)? {
        out.insert(Value::kw("description"), Value::str(description));
    }
    out.insert(Value::kw("host"), Value::str(host));
    out.insert(Value::kw("code"), Value::str(code));
    if let Some(icon) = optional_string(map, "icon", ICON_MAX)? {
        out.insert(Value::kw("icon"), Value::str(icon));
    }
    out.insert(Value::kw("permissions"), permissions);
    Ok(Value::Map(out))
}

fn required_string(map: &Map, name: &str, max: usize) -> Result<String, Cause> {
    let Some(value) = map.get_kw(name) else {
        return Err(params_validation());
    };
    let Some(value) = value.as_str() else {
        return Err(params_validation());
    };
    if utf16_len(value) > max {
        return Err(params_validation());
    }
    Ok(value.to_owned())
}

fn optional_string(map: &Map, name: &str, max: usize) -> Result<Option<String>, Cause> {
    match map.get_kw(name) {
        None => Ok(None),
        Some(value) => {
            let Some(value) = value.as_str() else {
                return Err(params_validation());
            };
            if utf16_len(value) > max {
                return Err(params_validation());
            }
            Ok(Some(value.to_owned()))
        }
    }
}

fn optional_integer(map: &Map, name: &str) -> Result<Option<i64>, Cause> {
    match map.get_kw(name) {
        None => Ok(None),
        Some(Value::Integer(value)) => Ok(Some(*value)),
        Some(_) => Err(params_validation()),
    }
}

fn required_permissions(map: &Map) -> Result<Value, Cause> {
    let Some(permissions) = map.get_kw("permissions") else {
        return Err(params_validation());
    };
    let (Value::Set(items) | Value::OrderedSet(items)) = permissions else {
        return Err(params_validation());
    };

    let mut invalid = Set::new();
    let mut normalized = Set::new();
    for value in items.iter() {
        let Some(permission) = value.as_str() else {
            return Err(params_validation());
        };
        if VALID_PERMISSIONS.contains(&permission) {
            normalized.insert(Value::str(permission));
        } else {
            invalid.insert(Value::str(permission));
        }
    }
    if !invalid.is_empty() {
        let names = invalid
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        return Err(Cause::error(Value::map([
            (Value::kw("type"), Value::kw("validation")),
            (Value::kw("code"), Value::kw("invalid-plugin-permissions")),
            (
                Value::kw("hint"),
                Value::str(format!("Invalid permissions: {names}")),
            ),
            (Value::kw("invalid-permissions"), Value::Set(invalid)),
        ])));
    }
    Ok(Value::Set(normalized))
}

/// Add or replace one entry in a profile props map.
///
/// # Errors
///
/// `too-many-plugins` when a new id would make the registry exceed
/// [`MAX_PLUGINS`], and `props-too-large` when the resulting document exceeds
/// `max_size`.
pub fn add_plugin_to_props(props: &Value, plugin: &Value, max_size: usize) -> Result<Value, Cause> {
    let plugin_id = plugin
        .get_kw("plugin-id")
        .and_then(Value::as_str)
        .ok_or_else(params_validation)?;
    let (mut ids, mut data) = registry_parts(props);
    let exists = ids.iter().any(|id| id == plugin_id);
    if !exists && ids.len() >= MAX_PLUGINS {
        return Err(cause(
            "validation",
            "too-many-plugins",
            Some("plugin registry exceeds maximum size"),
        ));
    }
    if !exists {
        ids.push(plugin_id.to_owned());
    }
    data.insert(Value::str(plugin_id), plugin.clone());

    let props = with_registry(props, ids, data);
    check_props_size(&props, max_size)
}

/// Remove one entry from a profile props map.
///
/// Returns the original props and `false` when neither `ids` nor `data`
/// contains the id, so the caller does not write the row.
///
/// # Errors
///
/// `props-too-large` when the remaining document still exceeds `max_size`.
pub fn remove_plugin_from_props(
    props: &Value,
    plugin_id: Uuid,
    max_size: usize,
) -> Result<(Value, bool), Cause> {
    let id = plugin_id.to_string();
    let (mut ids, mut data) = registry_parts(props);
    let key = Value::str(id.clone());
    let present = ids.iter().any(|value| value == &id) || data.get(&key).is_some();
    if !present {
        return Ok((props.clone(), false));
    }
    ids.retain(|value| value != &id);
    data.remove(&key);

    let props = with_registry(props, ids, data);
    check_props_size(&props, max_size).map(|props| (props, true))
}

/// Fit a stored registry into the schema caps without writing the row.
///
/// Keeps the first [`MAX_PLUGINS`] ids that have data, drops dangling ids and
/// other data entries, and truncates bounded entry strings without splitting a
/// surrogate pair. Every other prop and registry key stays untouched.
#[must_use]
pub fn clamp_profile_plugins(props: &Value) -> Value {
    let Some(plugins) = props.get_kw("plugins").and_then(Value::as_map) else {
        return props.clone();
    };
    let data = plugins
        .get_kw("data")
        .and_then(Value::as_map)
        .cloned()
        .unwrap_or_default();
    let mut ids = Vec::new();
    if let Some(values) = plugins.get_kw("ids").and_then(Value::items) {
        for value in values {
            let Some(id) = value.as_str() else {
                continue;
            };
            if ids.iter().any(|existing| existing == id) {
                continue;
            }
            if data.get(&Value::str(id)).is_none() {
                continue;
            }
            ids.push(id.to_owned());
            if ids.len() == MAX_PLUGINS {
                break;
            }
        }
    }

    let mut selected = Map::new();
    for id in &ids {
        if let Some(entry) = data.get(&Value::str(id.clone())) {
            selected.insert(Value::str(id.clone()), clamp_plugin_entry(entry));
        }
    }
    let mut clamped = plugins.clone();
    clamped.insert(
        Value::kw("ids"),
        Value::vector(ids.into_iter().map(Value::str)),
    );
    clamped.insert(Value::kw("data"), Value::Map(selected));

    let mut props = props.as_map().cloned().unwrap_or_default();
    props.insert(Value::kw("plugins"), Value::Map(clamped));
    Value::Map(props)
}

fn clamp_plugin_entry(entry: &Value) -> Value {
    let Some(map) = entry.as_map() else {
        return entry.clone();
    };
    let mut out = map.clone();
    for (name, max) in [
        ("name", NAME_MAX),
        ("description", DESCRIPTION_MAX),
        ("host", HOST_MAX),
        ("code", CODE_MAX),
        ("icon", ICON_MAX),
    ] {
        let key = Value::kw(name);
        let Some(Value::Str(value)) = out.get(&key) else {
            continue;
        };
        if utf16_len(value) > max {
            out.insert(key, Value::str(truncate_utf16(value, max)));
        }
    }
    Value::Map(out)
}

fn truncate_utf16(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut length = 0;
    for character in text.chars() {
        let width = character.len_utf16();
        if length + width > max {
            break;
        }
        length += width;
        out.push(character);
    }
    out
}

fn registry_parts(props: &Value) -> (Vec<String>, Map) {
    let Some(plugins) = props.get_kw("plugins").and_then(Value::as_map) else {
        return (Vec::new(), Map::new());
    };
    let mut ids = Vec::new();
    if let Some(values) = plugins.get_kw("ids").and_then(Value::items) {
        for value in values {
            let Some(id) = value.as_str() else {
                continue;
            };
            if !ids.iter().any(|existing| existing == id) {
                ids.push(id.to_owned());
            }
        }
    }
    let data = plugins
        .get_kw("data")
        .and_then(Value::as_map)
        .cloned()
        .unwrap_or_default();
    (ids, data)
}

fn with_registry(props: &Value, ids: Vec<String>, data: Map) -> Value {
    let mut props = props.as_map().cloned().unwrap_or_default();
    let registry = Value::map([
        (
            Value::kw("ids"),
            Value::vector(ids.into_iter().map(Value::str)),
        ),
        (Value::kw("data"), Value::Map(data)),
    ]);
    props.insert(Value::kw("plugins"), registry);
    Value::Map(props)
}

fn check_props_size(props: &Value, max_size: usize) -> Result<Value, Cause> {
    if transit::encode_verbose(props).len() > max_size {
        Err(props_too_large())
    } else {
        Ok(props.clone())
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(id: &str) -> Value {
        Value::map([
            (Value::kw("plugin-id"), Value::str(id)),
            (Value::kw("name"), Value::str("Test")),
            (Value::kw("description"), Value::str("Test plugin")),
            (Value::kw("host"), Value::str("https://plugin.example")),
            (Value::kw("code"), Value::str("plugin.js")),
            (Value::kw("icon"), Value::str("icon.svg")),
            (
                Value::kw("permissions"),
                Value::Set([Value::str("content:read")].into_iter().collect()),
            ),
        ])
    }

    #[test]
    fn registry_add_is_idempotent_for_an_existing_id() {
        let props = Value::map([]);
        let props = add_plugin_to_props(&props, &plugin("one"), 4096).expect("add");
        let props = add_plugin_to_props(&props, &plugin("one"), 4096).expect("replace");
        let ids = props
            .get_kw("plugins")
            .and_then(|registry| registry.get_kw("ids"))
            .and_then(Value::items)
            .expect("ids");
        assert_eq!(ids, vec![&Value::str("one")]);
    }

    #[test]
    fn registry_stops_at_fifty_new_entries() {
        let mut props = Value::map([]);
        for index in 0..MAX_PLUGINS {
            props =
                add_plugin_to_props(&props, &plugin(&format!("p{index}")), 1 << 20).expect("add");
        }
        assert!(add_plugin_to_props(&props, &plugin("extra"), 1 << 20).is_err());
        assert!(add_plugin_to_props(&props, &plugin("p0"), 1 << 20).is_ok());
    }

    #[test]
    fn read_clamping_keeps_only_fifty_backed_ids_and_truncates_fields() {
        let mut entries = (0..60)
            .map(|index| plugin(&format!("p{index}")))
            .collect::<Vec<_>>();
        let name = format!("{}😀", "n".repeat(499));
        entries[0] = Value::Map(
            entries[0]
                .as_map()
                .cloned()
                .expect("entry")
                .into_entries()
                .into_iter()
                .map(|(key, value)| {
                    if key.as_keyword() == Some("name") {
                        (key, Value::str(name.clone()))
                    } else if matches!(
                        key.as_keyword(),
                        Some("description" | "host" | "code" | "icon")
                    ) {
                        (key, Value::str("x".repeat(10_000)))
                    } else {
                        (key, value)
                    }
                })
                .collect::<Map>(),
        );
        let data = entries
            .iter()
            .map(|entry| {
                let id = entry
                    .get_kw("plugin-id")
                    .and_then(Value::as_str)
                    .expect("plugin id");
                (Value::str(id), entry.clone())
            })
            .collect::<Map>();
        let mut ids = entries
            .iter()
            .map(|entry| {
                Value::str(
                    entry
                        .get_kw("plugin-id")
                        .and_then(Value::as_str)
                        .expect("plugin id"),
                )
            })
            .collect::<Vec<_>>();
        ids.push(Value::str("dangling"));
        let props = Value::map([
            (Value::kw("renderer"), Value::kw("wasm")),
            (
                Value::kw("plugins"),
                Value::map([
                    (Value::kw("ids"), Value::vector(ids)),
                    (Value::kw("data"), Value::Map(data)),
                ]),
            ),
        ]);

        let props = clamp_profile_plugins(&props);
        assert_eq!(
            props.get_kw("renderer").and_then(Value::as_keyword),
            Some("wasm")
        );
        let plugins = props
            .get_kw("plugins")
            .and_then(Value::as_map)
            .expect("plugins");
        let ids = plugins.get_kw("ids").and_then(Value::items).expect("ids");
        assert_eq!(ids.len(), MAX_PLUGINS);
        assert!(!ids.contains(&&Value::str("dangling")));
        let data = plugins
            .get_kw("data")
            .and_then(Value::as_map)
            .expect("data");
        assert_eq!(data.len(), MAX_PLUGINS);
        let first = data
            .get(&Value::str("p0"))
            .and_then(Value::as_map)
            .expect("first entry");
        let expected_name = "n".repeat(499);
        assert_eq!(
            first.get_kw("name").and_then(Value::as_str),
            Some(expected_name.as_str())
        );
        for (name, max) in [
            ("description", DESCRIPTION_MAX),
            ("host", HOST_MAX),
            ("code", CODE_MAX),
            ("icon", ICON_MAX),
        ] {
            assert_eq!(
                first
                    .get_kw(name)
                    .and_then(Value::as_str)
                    .map(|value| value.encode_utf16().count()),
                Some(max)
            );
        }
    }
}
