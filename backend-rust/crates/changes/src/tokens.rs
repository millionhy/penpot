//! Design token changes: `:set-token*`, `:set-tokens-*` and the set moves.
//!
//! The tokens library lives in `file.data` as a tagged value:
//! `penpot/tokens-lib/v1.4` wraps `[sets themes active-themes]`. Sets are a
//! nested ordered map keyed by `G-<group>` / `S-<set>` paths, themes are an
//! ordered map of group -> name -> theme and every leaf carries its own tag
//! (`penpot/token-set/v2`, `penpot/token-theme/v1`, `penpot/token/v1`).
//!
//! The reference implementation works on `TokensLib` deftypes. Here the same
//! rules run over the decoded values, keeping each container variant intact so
//! the blob round-trips through the Fressian writer.

use errors::Cause;
use transit::{Map, Set, Value};
use uuid::Uuid;

use super::{invalid_change, is_true, kw, present, required, required_uuid, IntoMap};

const LIB_TAG: &str = "penpot/tokens-lib/v1.4";
const SET_TAG: &str = "penpot/token-set/v2";
const THEME_TAG: &str = "penpot/token-theme/v1";
const TOKEN_TAG: &str = "penpot/token/v1";
const STATUS_TAG: &str = "penpot/tokens-status";
const HIDDEN_THEME_GROUP: &str = "";
const HIDDEN_THEME_NAME: &str = "__PENPOT__HIDDEN__TOKEN__THEME__";

/// How the library value carried its three fields, so writing it back keeps
/// the same shape (Fressian writes a three-field struct, transit a map).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rep {
    List,
    Array,
    Map,
}

struct Lib {
    tag: String,
    rep: Rep,
    sets: Value,
    themes: Value,
    active: Value,
}

impl Lib {
    fn parse(value: &Value) -> Option<Self> {
        match value {
            Value::Tagged { tag, rep } if tag.starts_with("penpot/tokens-lib") => match &**rep {
                Value::List(items) => Self::from_items(tag, Rep::List, items),
                Value::Array(items) => Self::from_items(tag, Rep::Array, items),
                Value::Map(map) | Value::OrderedMap(map) => Self::from_map(tag, Rep::Map, map),
                _ => None,
            },
            Value::Map(map) | Value::OrderedMap(map) => Self::from_map("", Rep::Map, map),
            _ => None,
        }
    }

    fn from_items(tag: &str, rep: Rep, items: &[Value]) -> Option<Self> {
        let [sets, themes, active] = items else {
            return None;
        };
        Some(Self {
            tag: tag.to_owned(),
            rep,
            sets: sets.clone(),
            themes: themes.clone(),
            active: active.clone(),
        })
    }

    fn from_map(tag: &str, rep: Rep, map: &Map) -> Option<Self> {
        Some(Self {
            tag: tag.to_owned(),
            rep,
            sets: map.get_kw("sets")?.clone(),
            themes: map
                .get_kw("themes")
                .cloned()
                .unwrap_or_else(|| Value::OrderedMap(Map::new())),
            active: map
                .get_kw("active-themes")
                .cloned()
                .unwrap_or_else(empty_set),
        })
    }

    /// `ctob/make-tokens-lib`: empty sets plus the hidden theme.
    fn make(timestamp_ms: i64) -> Self {
        let mut names = Map::new();
        names.insert(Value::str(HIDDEN_THEME_NAME), hidden_theme(timestamp_ms));
        let mut themes = Map::new();
        themes.insert(Value::str(HIDDEN_THEME_GROUP), Value::OrderedMap(names));
        let mut active = Set::new();
        active.insert(Value::str(hidden_theme_path()));
        Self {
            tag: LIB_TAG.to_owned(),
            rep: Rep::List,
            sets: Value::OrderedMap(Map::new()),
            themes: Value::OrderedMap(themes),
            active: Value::Set(active),
        }
    }

    fn into_value(self) -> Value {
        match self.rep {
            Rep::List => Value::tagged(
                self.tag,
                Value::List(vec![self.sets, self.themes, self.active]),
            ),
            Rep::Array => Value::tagged(
                self.tag,
                Value::Array(vec![self.sets, self.themes, self.active]),
            ),
            Rep::Map => {
                let mut map = Map::new();
                map.insert(kw("sets"), self.sets);
                map.insert(kw("themes"), self.themes);
                map.insert(kw("active-themes"), self.active);
                if self.tag.is_empty() {
                    Value::Map(map)
                } else {
                    Value::tagged(self.tag, Value::Map(map))
                }
            }
        }
    }

    fn set(&self, id: Uuid) -> Option<&Value> {
        self.sets_iter().find(|set| id_of(set) == Some(id))
    }

    fn sets_iter(&self) -> impl Iterator<Item = &Value> {
        let mut out = Vec::new();
        collect_sets(&self.sets, &mut out);
        out.into_iter()
    }

    /// `ctob/update-set`: rename-aware replacement by id.
    fn update_set(&mut self, id: Uuid, next: Value, timestamp_ms: i64) {
        let Some(previous) = self.set(id).cloned() else {
            return;
        };
        let old_name = name_of(&previous).unwrap_or_default().to_owned();
        let new_name = name_of(&next).unwrap_or_default().to_owned();
        if old_name == new_name {
            self.sets = assoc_in(&self.sets, &prefixed_path(&old_name), next);
            return;
        }
        let old_path = prefixed_path(&old_name);
        self.sets = assoc_in_before(&self.sets, &old_path, &prefixed_path(&new_name), next);
        self.sets = dissoc_in(&self.sets, &old_path);
        self.themes = map_themes(&self.themes, &|theme| {
            rename_theme_set(theme, &old_name, &new_name, timestamp_ms)
        });
    }

    fn add_token(&mut self, set_id: Uuid, token: Value, timestamp_ms: i64) {
        let Some(set) = self.set(set_id).cloned() else {
            return;
        };
        let name = name_of(&token).unwrap_or_default().to_owned();
        let mut payload = payload(&set).cloned().unwrap_or_default();
        let tokens = tokens_of(&set)
            .cloned()
            .unwrap_or_else(|| Value::OrderedMap(Map::new()));
        let mut tokens = tokens.as_map().cloned().unwrap_or_default();
        tokens.insert(Value::str(name), token);
        payload.insert(kw("tokens"), wrap_like(&tokens_value(&set), tokens));
        payload.insert(kw("modified-at"), Value::Instant(timestamp_ms));
        self.update_set(set_id, retag(&set, payload), timestamp_ms);
    }

    fn update_token(&mut self, set_id: Uuid, token_id: Uuid, attrs: &Value, timestamp_ms: i64) {
        let Some(set) = self.set(set_id).cloned() else {
            return;
        };
        let Some(previous) = find_token(&set, token_id).cloned() else {
            return;
        };
        let Some(attrs) = attrs.as_map() else {
            return;
        };
        let mut merged = payload(&previous).cloned().unwrap_or_default();
        for (key, value) in attrs.iter() {
            merged.insert(key.clone(), value.clone());
        }
        let Some(next) = make_token(Value::Map(merged), timestamp_ms) else {
            return;
        };
        if next == previous {
            return;
        }
        let mut next_payload = payload(&next).cloned().unwrap_or_default();
        next_payload.insert(kw("modified-at"), Value::Instant(timestamp_ms));
        let next = retag(&next, next_payload);

        let old_name = name_of(&previous).unwrap_or_default().to_owned();
        let new_name = name_of(&next).unwrap_or_default().to_owned();
        let mut tokens = tokens_of(&set)
            .and_then(|tokens| tokens.as_map())
            .cloned()
            .unwrap_or_default();
        if old_name == new_name {
            tokens.insert(Value::str(new_name), next);
        } else {
            tokens = assoc_before(&tokens, &old_name, Value::str(new_name.clone()), next);
            tokens.remove(&Value::str(old_name));
        }
        let mut payload = payload(&set).cloned().unwrap_or_default();
        payload.insert(kw("tokens"), wrap_like(&tokens_value(&set), tokens));
        payload.insert(kw("modified-at"), Value::Instant(timestamp_ms));
        let set = retag(&set, payload);
        self.update_set(set_id, set, timestamp_ms);
    }

    fn delete_token(&mut self, set_id: Uuid, token_id: Uuid, timestamp_ms: i64) {
        let Some(set) = self.set(set_id).cloned() else {
            return;
        };
        let name = find_token(&set, token_id)
            .and_then(name_of)
            .map(str::to_owned);
        let mut tokens = tokens_of(&set)
            .and_then(|tokens| tokens.as_map())
            .cloned()
            .unwrap_or_default();
        if let Some(name) = name {
            tokens.remove(&Value::str(name));
        }
        let mut payload = payload(&set).cloned().unwrap_or_default();
        payload.insert(kw("tokens"), wrap_like(&tokens_value(&set), tokens));
        payload.insert(kw("modified-at"), Value::Instant(timestamp_ms));
        let set = retag(&set, payload);
        self.update_set(set_id, set, timestamp_ms);
    }

    fn delete_set(&mut self, id: Uuid, timestamp_ms: i64) {
        let Some(set) = self.set(id).cloned() else {
            return;
        };
        let name = name_of(&set).unwrap_or_default().to_owned();
        self.sets = dissoc_in(&self.sets, &prefixed_path(&name));
        self.themes = map_themes(&self.themes, &|theme| {
            disable_theme_set(theme, &name, timestamp_ms)
        });
    }

    fn themes_iter(&self) -> Vec<(String, String, Value)> {
        let mut out = Vec::new();
        collect_themes(&self.themes, None, &mut out);
        out
    }

    fn theme(&self, id: Uuid) -> Option<(String, String, Value)> {
        self.themes_iter()
            .into_iter()
            .find(|(_, _, theme)| id_of(theme) == Some(id))
    }
}

fn hidden_theme_path() -> String {
    format!("{HIDDEN_THEME_GROUP}/{HIDDEN_THEME_NAME}")
}

fn empty_set() -> Value {
    Value::Set(Set::new())
}

fn hidden_theme(timestamp_ms: i64) -> Value {
    let mut attrs = Map::new();
    attrs.insert(kw("id"), Value::Uuid(Uuid::nil()));
    attrs.insert(kw("external-id"), Value::str(""));
    attrs.insert(kw("group"), Value::str(HIDDEN_THEME_GROUP));
    attrs.insert(kw("name"), Value::str(HIDDEN_THEME_NAME));
    attrs.insert(kw("description"), Value::str(""));
    attrs.insert(kw("is-source"), Value::Bool(false));
    attrs.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    attrs.insert(kw("sets"), empty_set());
    Value::tagged(THEME_TAG, Value::List(vec![Value::Map(attrs)]))
}

fn make_status(theme_ids: Value, set_ids: Value) -> Value {
    let mut map = Map::new();
    map.insert(kw("active-theme-ids"), theme_ids);
    map.insert(kw("active-set-ids"), set_ids);
    Value::tagged(STATUS_TAG, Value::Map(map))
}

fn empty_status() -> Value {
    make_status(empty_set(), empty_set())
}

fn root_map_mut(data: &mut Value) -> Option<&mut Map> {
    match data {
        Value::Map(map) | Value::OrderedMap(map) => Some(map),
        _ => None,
    }
}

/// `cfo/ensure-tokens-lib`: create the library when the file has no external
/// source, and always make sure the status exists.
fn ensure_tokens(data: &mut Value, timestamp_ms: i64) -> Result<(), Cause> {
    let Some(root) = root_map_mut(data) else {
        return Err(invalid_change("file data must be a map"));
    };
    let has_source = root
        .get_kw("tokens-source")
        .is_some_and(|value| !value.is_nil());
    if !has_source {
        let missing = root.get_kw("tokens-lib").is_none_or(Value::is_nil);
        if missing {
            root.insert(kw("tokens-lib"), Lib::make(timestamp_ms).into_value());
        }
    }
    let missing = root.get_kw("tokens-status").is_none_or(Value::is_nil);
    if missing {
        root.insert(kw("tokens-status"), empty_status());
    }
    Ok(())
}

/// `cfo/update-tokens-lib`: a no-op when the file carries no library.
fn with_lib(
    data: &mut Value,
    apply: impl FnOnce(&mut Lib) -> Result<(), Cause>,
) -> Result<(), Cause> {
    let Some(root) = root_map_mut(data) else {
        return Err(invalid_change("file data must be a map"));
    };
    let Some(current) = root.get(&kw("tokens-lib")) else {
        return Ok(());
    };
    if current.is_nil() {
        return Ok(());
    }
    let Some(mut lib) = Lib::parse(current) else {
        return Ok(());
    };
    apply(&mut lib)?;
    root.insert(kw("tokens-lib"), lib.into_value());
    Ok(())
}

/// `:set-tokens-lib`: the change carries the whole library.
pub(crate) fn set_tokens_lib(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let lib = required(change, "tokens-lib")?.clone();
    let Some(root) = root_map_mut(data) else {
        return Err(invalid_change("file data must be a map"));
    };
    root.insert(kw("tokens-lib"), lib);
    Ok(())
}

/// `:set-token`: add, update or delete one token inside a set.
pub(crate) fn set_token(data: &mut Value, change: &Value, timestamp_ms: i64) -> Result<(), Cause> {
    let set_id = required_uuid(change, "set-id")?;
    let token_id = required_uuid(change, "token-id")?;
    let attrs = present(change, "attrs").cloned();
    ensure_tokens(data, timestamp_ms)?;
    with_lib(data, |lib| {
        if lib.set(set_id).is_none() {
            return Ok(());
        }
        let Some(attrs) = attrs else {
            lib.delete_token(set_id, token_id, timestamp_ms);
            return Ok(());
        };
        let exists = lib
            .set(set_id)
            .is_some_and(|set| find_token(set, token_id).is_some());
        if exists {
            lib.update_token(set_id, token_id, &attrs, timestamp_ms);
            return Ok(());
        }
        let token = make_token(attrs, timestamp_ms)
            .ok_or_else(|| invalid_change(":attrs must be a token map"))?;
        lib.add_token(set_id, token, timestamp_ms);
        Ok(())
    })
}

/// `:set-token-set`: add, update or delete one set.
pub(crate) fn set_token_set(
    data: &mut Value,
    change: &Value,
    timestamp_ms: i64,
) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    let attrs = present(change, "attrs").cloned();
    ensure_tokens(data, timestamp_ms)?;
    with_lib(data, |lib| {
        let Some(attrs) = attrs else {
            lib.delete_set(id, timestamp_ms);
            return Ok(());
        };
        let set = make_token_set(attrs, timestamp_ms)
            .ok_or_else(|| invalid_change(":attrs must be a token set map"))?;
        if lib.set(id).is_some() {
            lib.update_set(id, set, timestamp_ms);
        } else {
            let path = prefixed_path(name_of(&set).unwrap_or_default());
            lib.sets = assoc_in(&lib.sets, &path, set);
        }
        Ok(())
    })
}

/// `:set-token-theme`: add, update or delete one theme.
pub(crate) fn set_token_theme(
    data: &mut Value,
    change: &Value,
    timestamp_ms: i64,
) -> Result<(), Cause> {
    let id = required_uuid(change, "id")?;
    let attrs = present(change, "attrs").cloned();
    ensure_tokens(data, timestamp_ms)?;
    with_lib(data, |lib| {
        let Some(attrs) = attrs else {
            lib.delete_theme(id);
            return Ok(());
        };
        if let Some((group, name, previous)) = lib.theme(id) {
            let mut merged = payload(&previous).cloned().unwrap_or_default();
            if let Some(attrs) = attrs.as_map() {
                for (key, value) in attrs.iter() {
                    merged.insert(key.clone(), value.clone());
                }
            }
            let Some(next) = make_theme(Value::Map(merged), timestamp_ms) else {
                return Err(invalid_change(":attrs must be a token theme map"));
            };
            if next == previous {
                return Ok(());
            }
            let mut next_payload = payload(&next).cloned().unwrap_or_default();
            next_payload.insert(kw("modified-at"), Value::Instant(timestamp_ms));
            let next = retag(&next, next_payload);
            let group_next = field_str(&next, "group").unwrap_or_default().to_owned();
            let name_next = field_str(&next, "name").unwrap_or_default().to_owned();
            if group == group_next && name == name_next {
                lib.themes = assoc_in(&lib.themes, &[group_next, name_next], next);
            } else {
                lib.themes = assoc_in_before(
                    &lib.themes,
                    &[group.clone(), name.clone()],
                    &[group_next, name_next],
                    next,
                );
                lib.themes = dissoc_in(&lib.themes, &[group.clone(), name.clone()]);
                lib.active = set_remove(&lib.active, &theme_path(&group, &name));
            }
            return Ok(());
        }
        let theme = make_theme(attrs, timestamp_ms)
            .ok_or_else(|| invalid_change(":attrs must be a token theme map"))?;
        let group = field_str(&theme, "group").unwrap_or_default().to_owned();
        let name = field_str(&theme, "name").unwrap_or_default().to_owned();
        lib.themes = assoc_in(&lib.themes, &[group, name], theme);
        Ok(())
    })
}

impl Lib {
    fn delete_theme(&mut self, id: Uuid) {
        let Some((group, name, _)) = self.theme(id) else {
            return;
        };
        self.themes = dissoc_in(&self.themes, &[group.clone(), name.clone()]);
        self.active = set_remove(&self.active, &theme_path(&group, &name));
    }
}

/// `:set-tokens-status`: replace the active theme and set ids.
pub(crate) fn set_tokens_status(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let theme_ids = change.get_kw("theme-ids").map_or_else(empty_set, as_set);
    let set_ids = change.get_kw("set-ids").map_or_else(empty_set, as_set);
    let Some(root) = root_map_mut(data) else {
        return Err(invalid_change("file data must be a map"));
    };
    root.insert(kw("tokens-status"), make_status(theme_ids, set_ids));
    Ok(())
}

/// `ctf/set-base-font-size`: `(assoc-in data [:options :base-font-size] v)`.
pub(crate) fn set_base_font_size(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let value = required(change, "base-font-size")?.clone();
    let Some(root) = root_map_mut(data) else {
        return Err(invalid_change("file data must be a map"));
    };
    let options = root
        .get(&kw("options"))
        .cloned()
        .unwrap_or_else(|| Value::Map(Map::new()));
    let mut map = options.as_map().cloned().unwrap_or_default();
    map.insert(kw("base-font-size"), value);
    let options = wrap_like(&options, map);
    root.insert(kw("options"), options);
    Ok(())
}

/// `cfo/set-tokens-source`: an absent `:library-id` clears the source.
pub(crate) fn set_tokens_source(data: &mut Value, change: &Value) -> Result<(), Cause> {
    let library_id = present(change, "library-id").cloned();
    let Some(root) = root_map_mut(data) else {
        return Err(invalid_change("file data must be a map"));
    };
    match library_id {
        Some(value) => {
            root.insert(kw("tokens-source"), value);
        }
        None => {
            root.remove(&kw("tokens-source"));
        }
    }
    Ok(())
}

/// `:rename-token-set-group`: rename a group and every set below it.
pub(crate) fn rename_token_set_group(
    data: &mut Value,
    change: &Value,
    timestamp_ms: i64,
) -> Result<(), Cause> {
    let path = string_list(required(change, "set-group-path")?)?;
    let fname = required(change, "set-group-fname")?
        .as_str()
        .ok_or_else(|| invalid_change(":set-group-fname must be a string"))?
        .to_owned();
    ensure_tokens(data, timestamp_ms)?;
    with_lib(data, |lib| {
        let from = join_path(&path);
        let mut next_path = path.clone();
        next_path.pop();
        next_path.push(fname);
        let to = join_path(&next_path);
        for set in sets_at(&lib.sets, &path) {
            let Some(id) = id_of(&set) else {
                continue;
            };
            let name = name_of(&set).unwrap_or_default();
            let next = format!("{to}{}", strip_prefix(name, &from));
            lib.update_set(id, rename_set(&set, &next, timestamp_ms), timestamp_ms);
        }
        Ok(())
    })
}

/// `:move-token-set`: move a set, optionally before another one.
pub(crate) fn move_token_set(
    data: &mut Value,
    change: &Value,
    timestamp_ms: i64,
) -> Result<(), Cause> {
    let from = string_list(required(change, "from-path")?)?;
    let to = string_list(required(change, "to-path")?)?;
    let before = optional_string_list(change, "before-path")?;
    let before_group = is_true(present(change, "before-group"));
    ensure_tokens(data, timestamp_ms)?;
    with_lib(data, |lib| {
        let from_key = prefixed_path(&join_path(&from));
        let Some(previous) = get_in(&lib.sets, &from_key).cloned() else {
            return Ok(());
        };
        if !is_set(&previous) {
            return Ok(());
        }
        let to_key = prefixed_path(&join_path(&to));
        let before_key = before.as_ref().map(|path| {
            if before_group {
                group_prefixed(path)
            } else {
                prefixed_path(&join_path(path))
            }
        });
        let previous_name = name_of(&previous).unwrap_or_default().to_owned();
        let next = rename_set(&previous, &join_path(&to), timestamp_ms);
        if from_key == to_key {
            let parent = &from_key[..from_key.len().saturating_sub(1)];
            let key = from_key.last().cloned().unwrap_or_default();
            let target = before_key
                .as_ref()
                .and_then(|path| path.last())
                .map(String::as_str);
            lib.sets = reorder_before(&lib.sets, parent, &key, next, target);
        } else {
            lib.sets = match &before_key {
                Some(before_key) => assoc_in_before(&lib.sets, before_key, &to_key, next),
                None => assoc_in(&lib.sets, &to_key, next),
            };
            lib.sets = dissoc_in(&lib.sets, &from_key);
            lib.themes =
                rename_set_in_themes(&lib.themes, &previous_name, &join_path(&to), timestamp_ms);
        }
        Ok(())
    })
}

/// `:move-token-set-group`: move a whole group and rename its sets.
pub(crate) fn move_token_set_group(
    data: &mut Value,
    change: &Value,
    timestamp_ms: i64,
) -> Result<(), Cause> {
    let from = string_list(required(change, "from-path")?)?;
    let to = string_list(required(change, "to-path")?)?;
    let before = optional_string_list(change, "before-path")?;
    let before_group = is_true(present(change, "before-group"));
    ensure_tokens(data, timestamp_ms)?;
    with_lib(data, |lib| {
        let from_key = group_prefixed(&from);
        let Some(previous) = get_in(&lib.sets, &from_key).cloned() else {
            return Ok(());
        };
        let to_key = group_prefixed(&to);
        let before_key = before.as_ref().map(|path| {
            if before_group {
                group_prefixed(path)
            } else {
                prefixed_path(&join_path(path))
            }
        });
        if from_key == to_key {
            let parent = &from_key[..from_key.len().saturating_sub(1)];
            let key = from_key.last().cloned().unwrap_or_default();
            let target = before_key
                .as_ref()
                .and_then(|path| path.last())
                .map(String::as_str);
            lib.sets = reorder_before(&lib.sets, parent, &key, previous, target);
            return Ok(());
        }
        let from_str = join_path(&from);
        let to_str = join_path(&to);
        let mut rename = Map::new();
        let mut subtree = Vec::new();
        collect_sets(&previous, &mut subtree);
        for set in &subtree {
            let Some(name) = name_of(set) else {
                continue;
            };
            let next = format!("{to_str}{}", strip_prefix(name, &from_str));
            rename.insert(Value::str(name), Value::str(next));
        }
        lib.sets = match &before_key {
            Some(before_key) => assoc_in_before(&lib.sets, before_key, &to_key, previous),
            None => assoc_in(&lib.sets, &to_key, previous),
        };
        lib.sets = dissoc_in(&lib.sets, &from_key);
        lib.sets = update_at(&lib.sets, &to_key, |subtree| {
            map_sets(subtree, &|set| {
                let name = name_of(set).unwrap_or_default();
                let next = format!("{to_str}{}", strip_prefix(name, &from_str));
                rename_set(set, &next, timestamp_ms)
            })
        });
        lib.themes = map_themes(&lib.themes, &|theme| {
            theme_with_sets_replaced(theme, &rename)
        });
        Ok(())
    })
}

// -- constructors -----------------------------------------------------------

fn make_token(attrs: Value, timestamp_ms: i64) -> Option<Value> {
    let mut attrs = attrs.into_map()?;
    if attrs.get_kw("id").is_none_or(Value::is_nil) {
        attrs.insert(kw("id"), Value::Uuid(Uuid::new_v4()));
    }
    if attrs.get_kw("modified-at").is_none_or(Value::is_nil) {
        attrs.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    }
    if attrs.get_kw("description").is_none_or(Value::is_nil) {
        attrs.insert(kw("description"), Value::str(""));
    }
    Some(Value::tagged(
        TOKEN_TAG,
        Value::List(vec![Value::Map(attrs)]),
    ))
}

fn make_token_set(attrs: Value, timestamp_ms: i64) -> Option<Value> {
    let mut attrs = attrs.into_map()?;
    if attrs.get_kw("id").is_none_or(Value::is_nil) {
        attrs.insert(kw("id"), Value::Uuid(Uuid::new_v4()));
    }
    if attrs.get_kw("modified-at").is_none_or(Value::is_nil) {
        attrs.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    }
    if attrs.get_kw("tokens").is_none_or(Value::is_nil) {
        attrs.insert(kw("tokens"), Value::OrderedMap(Map::new()));
    } else if let Some(tokens) = attrs.get_kw("tokens").and_then(Value::as_map).cloned() {
        attrs.insert(
            kw("tokens"),
            wrap_like(&Value::OrderedMap(Map::new()), tokens),
        );
    }
    if attrs.get_kw("description").is_none_or(Value::is_nil) {
        attrs.insert(kw("description"), Value::str(""));
    }
    if let Some(name) = attrs
        .get_kw("name")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
    {
        attrs.insert(kw("name"), Value::str(normalize_name(&name)));
    }
    Some(Value::tagged(SET_TAG, Value::List(vec![Value::Map(attrs)])))
}

fn make_theme(attrs: Value, timestamp_ms: i64) -> Option<Value> {
    let mut attrs = attrs.into_map()?;
    let fresh = Uuid::new_v4();
    match attrs.get_kw("id") {
        None | Some(Value::Nil) => {
            attrs.insert(kw("id"), Value::Uuid(fresh));
        }
        Some(Value::Str(raw)) => {
            let parsed = Uuid::parse_str(raw.as_str()).ok()?;
            attrs.insert(kw("id"), Value::Uuid(parsed));
        }
        Some(_) => {}
    }
    if attrs.get_kw("group").is_none_or(Value::is_nil) {
        attrs.insert(kw("group"), Value::str(""));
    }
    if attrs.get_kw("description").is_none_or(Value::is_nil) {
        attrs.insert(kw("description"), Value::str(""));
    }
    if attrs.get_kw("is-source").is_none_or(Value::is_nil) {
        attrs.insert(kw("is-source"), Value::Bool(false));
    }
    if attrs.get_kw("external-id").is_none_or(Value::is_nil) {
        attrs.insert(kw("external-id"), Value::str(fresh.to_string()));
    }
    if attrs.get_kw("modified-at").is_none_or(Value::is_nil) {
        attrs.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    }
    let sets = attrs
        .get_kw("sets")
        .map_or_else(empty_set, normalize_set_names);
    attrs.insert(kw("sets"), sets);
    Some(Value::tagged(
        THEME_TAG,
        Value::List(vec![Value::Map(attrs)]),
    ))
}

fn normalize_set_names(value: &Value) -> Value {
    let mut out = Set::new();
    for item in value.items().unwrap_or_default() {
        if let Some(name) = item.as_str() {
            out.insert(Value::str(normalize_name(name)));
        }
    }
    Value::Set(out)
}

// -- tagged payload access --------------------------------------------------

fn is_tagged(value: &Value, prefix: &str) -> bool {
    matches!(value.tag(), Some(tag) if tag.starts_with(prefix))
}

fn payload(value: &Value) -> Option<&Map> {
    match value {
        Value::Tagged { rep, .. } => match &**rep {
            Value::Map(map) | Value::OrderedMap(map) => Some(map),
            Value::List(items) | Value::Array(items) => match items.first() {
                Some(Value::Map(map) | Value::OrderedMap(map)) => Some(map),
                _ => None,
            },
            _ => None,
        },
        Value::Map(map) | Value::OrderedMap(map) => Some(map),
        _ => None,
    }
}

fn retag(template: &Value, map: Map) -> Value {
    match template {
        Value::Tagged { tag, rep } => match &**rep {
            Value::Map(_) | Value::OrderedMap(_) => Value::tagged(tag.clone(), Value::Map(map)),
            _ => Value::tagged(tag.clone(), Value::List(vec![Value::Map(map)])),
        },
        _ => Value::Map(map),
    }
}

fn id_of(value: &Value) -> Option<Uuid> {
    payload(value)?.get_kw("id")?.as_uuid()
}

fn name_of(value: &Value) -> Option<&str> {
    field_str(value, "name")
}

fn field_str<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    payload(value)?.get_kw(field)?.as_str()
}

fn tokens_of(set: &Value) -> Option<&Value> {
    payload(set)?.get_kw("tokens")
}

fn tokens_value(set: &Value) -> Value {
    tokens_of(set)
        .cloned()
        .unwrap_or_else(|| Value::OrderedMap(Map::new()))
}

fn find_token(set: &Value, id: Uuid) -> Option<&Value> {
    let tokens = tokens_of(set)?.as_map()?;
    tokens.values().find(|token| id_of(token) == Some(id))
}

fn is_set(value: &Value) -> bool {
    is_tagged(value, "penpot/token-set")
}

fn is_theme(value: &Value) -> bool {
    is_tagged(value, "penpot/token-theme")
}

fn collect_sets<'a>(node: &'a Value, out: &mut Vec<&'a Value>) {
    if is_set(node) {
        out.push(node);
        return;
    }
    if let Some(map) = node.as_map() {
        for value in map.values() {
            collect_sets(value, out);
        }
    }
}

fn collect_themes(node: &Value, group: Option<&str>, out: &mut Vec<(String, String, Value)>) {
    if is_theme(node) {
        let name = name_of(node).unwrap_or_default().to_owned();
        out.push((group.unwrap_or_default().to_owned(), name, node.clone()));
        return;
    }
    let Some(map) = node.as_map() else {
        return;
    };
    for (key, value) in map.iter() {
        let name = key.as_str().unwrap_or_default();
        let next = group.or(Some(name));
        collect_themes(value, next, out);
    }
}

fn map_themes(node: &Value, apply: &dyn Fn(&Value) -> Value) -> Value {
    if is_theme(node) {
        return apply(node);
    }
    let Some(map) = node.as_map() else {
        return node.clone();
    };
    let mut out = Map::new();
    for (key, value) in map.iter() {
        out.insert(key.clone(), map_themes(value, apply));
    }
    wrap_like(node, out)
}

fn map_sets(node: &Value, apply: &dyn Fn(&Value) -> Value) -> Value {
    if is_set(node) {
        return apply(node);
    }
    let Some(map) = node.as_map() else {
        return node.clone();
    };
    let mut out = Map::new();
    for (key, value) in map.iter() {
        out.insert(key.clone(), map_sets(value, apply));
    }
    wrap_like(node, out)
}

fn sets_at(node: &Value, group: &[String]) -> Vec<Value> {
    let Some(subtree) = get_in(node, &group_prefixed(group)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    collect_sets(subtree, &mut out);
    out.into_iter().cloned().collect()
}

fn rename_set(set: &Value, name: &str, timestamp_ms: i64) -> Value {
    let mut map = payload(set).cloned().unwrap_or_default();
    map.insert(kw("name"), Value::str(name));
    map.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    retag(set, map)
}

fn rename_set_in_themes(themes: &Value, old: &str, next: &str, timestamp_ms: i64) -> Value {
    map_themes(themes, &|theme| {
        rename_theme_set(theme, old, next, timestamp_ms)
    })
}

fn theme_with_sets_replaced(theme: &Value, rename: &Map) -> Value {
    let Some(sets) = payload(theme).and_then(|map| map.get_kw("sets")) else {
        return theme.clone();
    };
    let Some(sets) = set_of(sets) else {
        return theme.clone();
    };
    let mut replaced = Set::new();
    for item in sets.iter() {
        let next = item
            .as_str()
            .and_then(|name| rename.get(&Value::str(name)))
            .cloned()
            .unwrap_or_else(|| item.clone());
        replaced.insert(next);
    }
    let mut map = payload(theme).cloned().unwrap_or_default();
    map.insert(kw("sets"), Value::Set(replaced));
    retag(theme, map)
}

fn rename_theme_set(theme: &Value, old: &str, next: &str, timestamp_ms: i64) -> Value {
    let Some(sets) = payload(theme).and_then(|map| map.get_kw("sets")) else {
        return theme.clone();
    };
    let Some(sets) = set_of(sets) else {
        return theme.clone();
    };
    if !sets.contains(&Value::str(old)) {
        return theme.clone();
    }
    let mut replaced = Set::new();
    for item in sets.iter() {
        if item.as_str() == Some(old) {
            replaced.insert(Value::str(next));
        } else {
            replaced.insert(item.clone());
        }
    }
    let mut map = payload(theme).cloned().unwrap_or_default();
    map.insert(kw("sets"), Value::Set(replaced));
    map.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    retag(theme, map)
}

fn disable_theme_set(theme: &Value, name: &str, timestamp_ms: i64) -> Value {
    let mut map = payload(theme).cloned().unwrap_or_default();
    let sets = map
        .get_kw("sets")
        .and_then(set_of)
        .cloned()
        .unwrap_or_default();
    let mut replaced = Set::new();
    for item in sets.iter() {
        if item.as_str() == Some(name) {
            continue;
        }
        replaced.insert(item.clone());
    }
    map.insert(kw("sets"), Value::Set(replaced));
    map.insert(kw("modified-at"), Value::Instant(timestamp_ms));
    retag(theme, map)
}

fn theme_path(group: &str, name: &str) -> String {
    format!("{group}/{name}")
}

// -- ordered map helpers ----------------------------------------------------

fn wrap_like(template: &Value, map: Map) -> Value {
    if matches!(template, Value::OrderedMap(_)) {
        Value::OrderedMap(map)
    } else {
        Value::Map(map)
    }
}

fn get_in<'a>(node: &'a Value, path: &[String]) -> Option<&'a Value> {
    let mut current = node;
    for segment in path {
        current = current.as_map()?.get(&Value::str(segment.clone()))?;
    }
    Some(current)
}

fn update_at(node: &Value, path: &[String], apply: impl FnOnce(&Value) -> Value) -> Value {
    match get_in(node, path) {
        Some(current) => assoc_in(node, path, apply(current)),
        None => node.clone(),
    }
}

/// `d/oassoc-in`: create missing levels, keep an existing key's position.
fn assoc_in(node: &Value, path: &[String], value: Value) -> Value {
    let Some((head, rest)) = path.split_first() else {
        return value;
    };
    let key = Value::str(head.clone());
    let mut map = node.as_map().cloned().unwrap_or_default();
    let child = map
        .get(&key)
        .cloned()
        .unwrap_or_else(|| Value::OrderedMap(Map::new()));
    let child = assoc_in(&child, rest, value);
    map.insert(key, child);
    wrap_like(node, map)
}

/// `d/dissoc-in`: prune levels that become empty.
fn dissoc_in(node: &Value, path: &[String]) -> Value {
    let Some((head, rest)) = path.split_first() else {
        return node.clone();
    };
    let Some(map) = node.as_map() else {
        return node.clone();
    };
    let key = Value::str(head.clone());
    let mut out = map.clone();
    if rest.is_empty() {
        out.remove(&key);
    } else if let Some(child) = map.get(&key) {
        let child = dissoc_in(child, rest);
        let empty = child.as_map().is_some_and(Map::is_empty);
        if empty || child.is_nil() {
            out.remove(&key);
        } else {
            out.insert(key, child);
        }
    }
    wrap_like(node, out)
}

/// `d/oassoc-in-before`: insert before the key of `before` when both paths
/// share that level, otherwise fall back to a plain assoc.
fn assoc_in_before(root: &Value, before: &[String], path: &[String], value: Value) -> Value {
    if path.is_empty() {
        return value;
    }
    let Some(head) = path.first() else {
        return root.clone();
    };
    let key = Value::str(head.clone());
    let rest = &path[1..];
    let Some(map) = root.as_map() else {
        return assoc_in(root, path, value);
    };
    let Some(index) = before
        .first()
        .and_then(|target| map.keys().position(|k| k.as_str() == Some(target.as_str())))
    else {
        return assoc_in(root, path, value);
    };
    let entries = map.clone().into_entries();
    let current = entries.iter().position(|(k, _)| k == &key);
    let new_index = match current {
        Some(ci) if ci < index => index - 1,
        _ => index,
    };
    let new_value = if rest.is_empty() {
        value
    } else {
        let child = map
            .get(&key)
            .cloned()
            .unwrap_or_else(|| Value::OrderedMap(Map::new()));
        let before_rest = &before[1..];
        assoc_in_before(&child, before_rest, rest, value)
    };
    let mut entries: Vec<(Value, Value)> = entries
        .into_iter()
        .filter(|(entry_key, _)| entry_key != &key)
        .collect();
    let position = new_index.min(entries.len());
    entries.insert(position, (key, new_value));
    wrap_like(root, entries.into_iter().collect())
}

/// `d/oreorder-before` on the map at `parent`: move `key` before `before`
/// (or to the end when `before` is absent), carrying `value`.
fn reorder_before(
    node: &Value,
    parent: &[String],
    key: &str,
    value: Value,
    before: Option<&str>,
) -> Value {
    let Some(section) = get_in(node, parent) else {
        return node.clone();
    };
    let Some(map) = section.as_map() else {
        return node.clone();
    };
    let entry = Value::str(key);
    if map.get(&entry).is_none() {
        return node.clone();
    }
    let mut out: Vec<(Value, Value)> = Vec::with_capacity(map.len() + 1);
    let mut placed = false;
    for (entry_key, entry_value) in map.iter() {
        let hit = before.is_some_and(|target| entry_key.as_str() == Some(target));
        if hit && !placed {
            out.push((entry.clone(), value.clone()));
            placed = true;
        }
        if entry_key == &entry {
            continue;
        }
        out.push((entry_key.clone(), entry_value.clone()));
    }
    if !placed {
        out.push((entry, value));
    }
    assoc_in(node, parent, wrap_like(section, out.into_iter().collect()))
}

/// `d/oassoc-before`: insert `key` right before `before`, at the end when
/// `before` is absent.
fn assoc_before(map: &Map, before: &str, key: Value, value: Value) -> Map {
    let mut out: Vec<(Value, Value)> = Vec::with_capacity(map.len() + 1);
    let mut placed = false;
    for (entry_key, entry_value) in map.iter() {
        if !placed && entry_key.as_str() == Some(before) {
            out.push((key.clone(), value.clone()));
            placed = true;
        }
        if entry_key == &key {
            continue;
        }
        out.push((entry_key.clone(), entry_value.clone()));
    }
    if !placed {
        out.push((key, value));
    }
    out.into_iter().collect()
}

fn set_remove(value: &Value, item: &str) -> Value {
    let Some(set) = set_of(value) else {
        return value.clone();
    };
    let mut out = Set::new();
    for entry in set.iter() {
        if entry.as_str() == Some(item) {
            continue;
        }
        out.insert(entry.clone());
    }
    match value {
        Value::OrderedSet(_) => Value::OrderedSet(out),
        _ => Value::Set(out),
    }
}

fn set_of(value: &Value) -> Option<&Set> {
    match value {
        Value::Set(set) | Value::OrderedSet(set) => Some(set),
        _ => None,
    }
}

fn string_list(value: &Value) -> Result<Vec<String>, Cause> {
    let Some(items) = value.items() else {
        return Err(invalid_change("expected a path vector"));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(
            item.as_str()
                .ok_or_else(|| invalid_change("path items must be strings"))?
                .to_owned(),
        );
    }
    Ok(out)
}

fn optional_string_list(change: &Value, field: &str) -> Result<Option<Vec<String>>, Cause> {
    match present(change, field) {
        None => Ok(None),
        Some(value) => string_list(value).map(Some),
    }
}

fn as_set(value: &Value) -> Value {
    match value {
        Value::Set(_) | Value::OrderedSet(_) => value.clone(),
        _ => {
            let mut out = Set::new();
            for item in value.items().unwrap_or_default() {
                out.insert(item.clone());
            }
            Value::Set(out)
        }
    }
}

// -- name helpers -----------------------------------------------------------

fn normalize_name(name: &str) -> String {
    name.split('/')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

fn split_name(name: &str) -> Vec<String> {
    name.split('/')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `set-full-path->set-prefixed-full-path`: groups get `G-`, the leaf `S-`.
fn prefixed_path(name: &str) -> Vec<String> {
    let parts = split_name(name);
    let last = parts.len().saturating_sub(1);
    parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            if index == last {
                format!("S-{part}")
            } else {
                format!("G-{part}")
            }
        })
        .collect()
}

fn group_prefixed(path: &[String]) -> Vec<String> {
    path.iter().map(|part| format!("G-{part}")).collect()
}

fn join_path(path: &[String]) -> String {
    path.join("/")
}

fn strip_prefix<'a>(value: &'a str, prefix: &str) -> &'a str {
    value.strip_prefix(prefix).unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process_changes_at;

    const FILE: Uuid = Uuid::from_u128(0xf11e);
    const SET: Uuid = Uuid::from_u128(0x5e77);
    const TOKEN: Uuid = Uuid::from_u128(0x7093);
    const THEME: Uuid = Uuid::from_u128(0x7e3e);
    const AT: i64 = 1_700_000_000_000;

    fn empty() -> Value {
        Value::map([(kw("id"), Value::Uuid(FILE))])
    }

    fn change(kind: &str, entries: impl IntoIterator<Item = (Value, Value)>) -> Value {
        let mut map = Map::new();
        map.insert(kw("type"), kw(kind));
        for (key, value) in entries {
            map.insert(key, value);
        }
        Value::Map(map)
    }

    fn apply(data: &mut Value, changes: &[Value]) {
        process_changes_at(data, changes, AT).expect("changes");
    }

    fn lib(data: &Value) -> &Value {
        data.get_kw("tokens-lib").expect("tokens-lib")
    }

    fn lib_fields(data: &Value) -> Vec<&Value> {
        match lib(data) {
            Value::Tagged { rep, .. } => match &**rep {
                Value::List(items) | Value::Array(items) => items.iter().collect(),
                _ => panic!("unexpected lib rep"),
            },
            _ => panic!("unexpected lib value"),
        }
    }

    fn sets(data: &Value) -> &Value {
        lib_fields(data)[0]
    }

    fn themes_of(data: &Value) -> &Value {
        lib_fields(data)[1]
    }

    fn leaf<'a>(node: &'a Value, path: &[String]) -> &'a Value {
        try_leaf(node, path).expect("leaf")
    }

    fn try_leaf<'a>(node: &'a Value, path: &[String]) -> Option<&'a Value> {
        let mut current = node;
        for segment in path {
            current = current
                .as_map()
                .and_then(|map| map.get(&Value::str(segment.clone())))?;
        }
        Some(current)
    }

    fn add_set(data: &mut Value) {
        apply(
            data,
            &[change(
                "set-token-set",
                [
                    (kw("id"), Value::Uuid(SET)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(SET)),
                            (kw("name"), Value::str("Colors")),
                            (kw("tokens"), Value::OrderedMap(Map::new())),
                        ]),
                    ),
                ],
            )],
        );
    }

    #[test]
    fn set_token_set_creates_library_and_status() {
        let mut data = empty();
        add_set(&mut data);

        let lib = lib(&data);
        assert_eq!(lib.tag(), Some(LIB_TAG));
        let leaf = leaf(sets(&data), &prefixed_path("Colors"));
        assert_eq!(name_of(leaf), Some("Colors"));
        assert_eq!(field_str(leaf, "description"), Some(""));
        assert_eq!(
            payload(leaf)
                .and_then(|map| map.get_kw("modified-at"))
                .and_then(Value::as_i64),
            Some(AT)
        );
        assert!(tokens_of(leaf).is_some_and(|tokens| tokens.as_map().is_some_and(Map::is_empty)));

        let status = data.get_kw("tokens-status").expect("status");
        assert_eq!(status.tag(), Some(STATUS_TAG));
        assert_eq!(
            payload(status)
                .and_then(|map| map.get_kw("active-theme-ids"))
                .and_then(set_of)
                .map(Set::len),
            Some(0)
        );

        // The hidden theme and its active entry come from `make-tokens-lib`.
        let themes = themes_of(&data);
        assert!(themes
            .as_map()
            .expect("theme groups")
            .get(&Value::str(HIDDEN_THEME_GROUP))
            .is_some());
        assert!(set_of(lib_active(&data))
            .is_some_and(|set| set.contains(&Value::str(hidden_theme_path()))));
    }

    fn lib_active(data: &Value) -> &Value {
        lib_fields(data)[2]
    }

    #[test]
    fn set_token_adds_updates_and_deletes() {
        let mut data = empty();
        add_set(&mut data);
        apply(
            &mut data,
            &[change(
                "set-token",
                [
                    (kw("set-id"), Value::Uuid(SET)),
                    (kw("token-id"), Value::Uuid(TOKEN)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(TOKEN)),
                            (kw("name"), Value::str("brand/primary")),
                            (kw("type"), kw("color")),
                            (kw("value"), Value::str("#ff0000")),
                        ]),
                    ),
                ],
            )],
        );
        let set = leaf(sets(&data), &prefixed_path("Colors")).clone();
        let tokens = tokens_of(&set)
            .and_then(|tokens| tokens.as_map())
            .expect("tokens");
        assert_eq!(tokens.len(), 1);
        let token = tokens.get(&Value::str("brand/primary")).expect("token");
        assert_eq!(id_of(token), Some(TOKEN));
        assert_eq!(field_str(token, "description"), Some(""));
        assert_eq!(
            payload(token)
                .and_then(|map| map.get_kw("modified-at"))
                .and_then(Value::as_i64),
            Some(AT)
        );

        // A rename keeps the merged value and moves the entry.
        apply(
            &mut data,
            &[change(
                "set-token",
                [
                    (kw("set-id"), Value::Uuid(SET)),
                    (kw("token-id"), Value::Uuid(TOKEN)),
                    (
                        kw("attrs"),
                        Value::map([(kw("name"), Value::str("brand/main"))]),
                    ),
                ],
            )],
        );
        let set = leaf(sets(&data), &prefixed_path("Colors")).clone();
        let tokens = tokens_of(&set)
            .and_then(|tokens| tokens.as_map())
            .expect("tokens");
        assert!(tokens.get(&Value::str("brand/primary")).is_none());
        let token = tokens
            .get(&Value::str("brand/main"))
            .expect("renamed token");
        assert_eq!(field_str(token, "value"), Some("#ff0000"));

        // A nil `:attrs` deletes the token.
        apply(
            &mut data,
            &[change(
                "set-token",
                [
                    (kw("set-id"), Value::Uuid(SET)),
                    (kw("token-id"), Value::Uuid(TOKEN)),
                    (kw("attrs"), Value::Nil),
                ],
            )],
        );
        let set = leaf(sets(&data), &prefixed_path("Colors")).clone();
        assert!(tokens_of(&set)
            .and_then(|tokens| tokens.as_map())
            .is_some_and(Map::is_empty));
    }

    #[test]
    fn set_token_set_renames_inside_the_tree() {
        let mut data = empty();
        add_set(&mut data);
        apply(
            &mut data,
            &[change(
                "set-token-set",
                [
                    (kw("id"), Value::Uuid(SET)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(SET)),
                            (kw("name"), Value::str("Palette/Core")),
                        ]),
                    ),
                ],
            )],
        );
        assert!(try_leaf(sets(&data), &prefixed_path("Colors")).is_none());
        let renamed = leaf(sets(&data), &prefixed_path("Palette/Core"));
        assert_eq!(id_of(renamed), Some(SET));
    }

    #[test]
    fn set_token_set_delete_prunes_the_group() {
        let mut data = empty();
        add_set(&mut data);
        apply(
            &mut data,
            &[change(
                "set-token-set",
                [(kw("id"), Value::Uuid(SET)), (kw("attrs"), Value::Nil)],
            )],
        );
        assert!(sets(&data).as_map().is_some_and(Map::is_empty));
    }

    #[test]
    fn set_token_theme_merges_moves_and_deletes() {
        let mut data = empty();
        apply(
            &mut data,
            &[change(
                "set-token-theme",
                [
                    (kw("id"), Value::Uuid(THEME)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(THEME)),
                            (kw("group"), Value::str("Modes")),
                            (kw("name"), Value::str("Dark")),
                            (
                                kw("sets"),
                                Value::Set(Set::from_iter([Value::str("Colors")])),
                            ),
                        ]),
                    ),
                ],
            )],
        );
        let themes = themes_of(&data);
        let theme = leaf(themes, &["Modes".to_owned(), "Dark".to_owned()]);
        assert_eq!(id_of(theme), Some(THEME));
        assert_eq!(
            payload(theme).and_then(|map| map.get_kw("is-source")),
            Some(&Value::Bool(false))
        );
        assert!(payload(theme)
            .and_then(|map| map.get_kw("external-id"))
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty()));
        assert!(payload(theme)
            .and_then(|map| map.get_kw("sets"))
            .and_then(set_of)
            .is_some_and(|set| set.contains(&Value::str("Colors"))));

        apply(
            &mut data,
            &[change(
                "set-token-theme",
                [
                    (kw("id"), Value::Uuid(THEME)),
                    (kw("attrs"), Value::map([(kw("name"), Value::str("Night"))])),
                ],
            )],
        );
        let themes = themes_of(&data);
        assert!(try_leaf(themes, &["Modes".to_owned(), "Dark".to_owned()]).is_none());
        let moved = leaf(themes, &["Modes".to_owned(), "Night".to_owned()]);
        assert_eq!(id_of(moved), Some(THEME));
        assert!(payload(moved)
            .and_then(|map| map.get_kw("sets"))
            .and_then(set_of)
            .is_some_and(|set| set.contains(&Value::str("Colors"))));

        apply(
            &mut data,
            &[change(
                "set-token-theme",
                [(kw("id"), Value::Uuid(THEME)), (kw("attrs"), Value::Nil)],
            )],
        );
        let themes = themes_of(&data);
        assert!(themes
            .as_map()
            .expect("groups")
            .get(&Value::str("Modes"))
            .is_none());
    }

    #[test]
    fn set_tokens_status_replaces_ids() {
        let mut data = empty();
        apply(
            &mut data,
            &[change(
                "set-tokens-status",
                [
                    (
                        kw("theme-ids"),
                        Value::Set(Set::from_iter([Value::Uuid(THEME)])),
                    ),
                    (
                        kw("set-ids"),
                        Value::Set(Set::from_iter([Value::Uuid(SET)])),
                    ),
                ],
            )],
        );
        let status = data.get_kw("tokens-status").expect("status");
        assert!(payload(status)
            .and_then(|map| map.get_kw("active-theme-ids"))
            .and_then(set_of)
            .is_some_and(|set| set.contains(&Value::Uuid(THEME))));
        assert!(payload(status)
            .and_then(|map| map.get_kw("active-set-ids"))
            .and_then(set_of)
            .is_some_and(|set| set.contains(&Value::Uuid(SET))));
    }

    #[test]
    fn set_base_font_size_writes_options() {
        let mut data = empty();
        apply(
            &mut data,
            &[change(
                "set-base-font-size",
                [(kw("base-font-size"), Value::str("18px"))],
            )],
        );
        assert_eq!(
            data.get_kw("options")
                .and_then(|options| options.get_kw("base-font-size"))
                .and_then(Value::as_str),
            Some("18px")
        );
    }

    #[test]
    fn set_tokens_source_sets_and_clears() {
        let mut data = empty();
        apply(
            &mut data,
            &[change(
                "set-tokens-source",
                [(kw("library-id"), Value::Uuid(FILE))],
            )],
        );
        assert_eq!(
            data.get_kw("tokens-source").and_then(Value::as_uuid),
            Some(FILE)
        );
        apply(
            &mut data,
            &[change(
                "set-tokens-source",
                [(kw("library-id"), Value::Nil)],
            )],
        );
        assert!(data.get_kw("tokens-source").is_none());
    }

    #[test]
    fn external_source_does_not_create_a_library() {
        let mut data = Value::map([
            (kw("id"), Value::Uuid(FILE)),
            (kw("tokens-source"), Value::Uuid(SET)),
        ]);
        apply(
            &mut data,
            &[change(
                "set-token",
                [
                    (kw("set-id"), Value::Uuid(SET)),
                    (kw("token-id"), Value::Uuid(TOKEN)),
                    (kw("attrs"), Value::map([(kw("name"), Value::str("a"))])),
                ],
            )],
        );
        assert!(data.get_kw("tokens-lib").is_none());
        assert!(data.get_kw("tokens-status").is_some());
    }

    #[test]
    fn set_tokens_lib_replaces_the_value() {
        let replacement = Value::tagged(
            LIB_TAG,
            Value::List(vec![
                Value::OrderedMap(Map::new()),
                Value::OrderedMap(Map::new()),
                empty_set(),
            ]),
        );
        let mut data = empty();
        apply(
            &mut data,
            &[change(
                "set-tokens-lib",
                [(kw("tokens-lib"), replacement.clone())],
            )],
        );
        assert_eq!(lib(&data), &replacement);
    }

    const S1: Uuid = Uuid::from_u128(0x5101);
    const S2: Uuid = Uuid::from_u128(0x5102);
    const S3: Uuid = Uuid::from_u128(0x5103);

    fn add_named_set(data: &mut Value, id: Uuid, name: &str) {
        apply(
            data,
            &[change(
                "set-token-set",
                [
                    (kw("id"), Value::Uuid(id)),
                    (
                        kw("attrs"),
                        Value::map([(kw("id"), Value::Uuid(id)), (kw("name"), Value::str(name))]),
                    ),
                ],
            )],
        );
    }

    fn set_names(data: &Value) -> Vec<String> {
        let mut out = Vec::new();
        collect_sets(sets(data), &mut out);
        out.into_iter()
            .map(|set| name_of(set).unwrap_or_default().to_owned())
            .collect()
    }

    #[test]
    fn rename_group_rewrites_every_set() {
        let mut data = empty();
        add_named_set(&mut data, S1, "a/x");
        add_named_set(&mut data, S2, "a/y");
        add_named_set(&mut data, S3, "b/z");
        apply(
            &mut data,
            &[change(
                "rename-token-set-group",
                [
                    (kw("set-group-path"), Value::List(vec![Value::str("a")])),
                    (kw("set-group-fname"), Value::str("c")),
                ],
            )],
        );
        assert_eq!(set_names(&data), vec!["c/x", "c/y", "b/z"]);
        let root = sets(&data).as_map().expect("sets map");
        assert!(root.get(&Value::str("G-a")).is_none());
        assert!(root.get(&Value::str("G-c")).is_some());
        assert_eq!(
            payload(leaf(sets(&data), &prefixed_path("c/x")))
                .and_then(|map| map.get_kw("modified-at"))
                .and_then(Value::as_i64),
            Some(AT)
        );
    }

    #[test]
    fn move_set_inserts_before_the_target() {
        let mut data = empty();
        add_named_set(&mut data, S1, "a/x");
        add_named_set(&mut data, S2, "a/y");
        add_named_set(&mut data, S3, "b/z");
        apply(
            &mut data,
            &[change(
                "move-token-set",
                [
                    (
                        kw("from-path"),
                        Value::List(vec![Value::str("a"), Value::str("y")]),
                    ),
                    (
                        kw("to-path"),
                        Value::List(vec![Value::str("b"), Value::str("y")]),
                    ),
                    (
                        kw("before-path"),
                        Value::List(vec![Value::str("b"), Value::str("z")]),
                    ),
                ],
            )],
        );
        assert_eq!(set_names(&data), vec!["a/x", "b/y", "b/z"]);
        assert_eq!(id_of(leaf(sets(&data), &prefixed_path("b/y"))), Some(S2));
    }

    #[test]
    fn move_set_same_path_reorders() {
        let mut data = empty();
        add_named_set(&mut data, S1, "a/x");
        add_named_set(&mut data, S2, "a/y");
        apply(
            &mut data,
            &[change(
                "move-token-set",
                [
                    (
                        kw("from-path"),
                        Value::List(vec![Value::str("a"), Value::str("y")]),
                    ),
                    (
                        kw("to-path"),
                        Value::List(vec![Value::str("a"), Value::str("y")]),
                    ),
                    (
                        kw("before-path"),
                        Value::List(vec![Value::str("a"), Value::str("x")]),
                    ),
                ],
            )],
        );
        assert_eq!(set_names(&data), vec!["a/y", "a/x"]);
    }

    #[test]
    fn move_group_renames_descendants_and_themes() {
        let mut data = empty();
        add_named_set(&mut data, S1, "a/x");
        add_named_set(&mut data, S2, "a/deep/y");
        add_named_set(&mut data, S3, "b/z");
        apply(
            &mut data,
            &[change(
                "set-token-theme",
                [
                    (kw("id"), Value::Uuid(THEME)),
                    (
                        kw("attrs"),
                        Value::map([
                            (kw("id"), Value::Uuid(THEME)),
                            (kw("name"), Value::str("Dark")),
                            (kw("sets"), Value::Set(Set::from_iter([Value::str("a/x")]))),
                        ]),
                    ),
                ],
            )],
        );
        apply(
            &mut data,
            &[change(
                "move-token-set-group",
                [
                    (kw("from-path"), Value::List(vec![Value::str("a")])),
                    (
                        kw("to-path"),
                        Value::List(vec![Value::str("b"), Value::str("nested")]),
                    ),
                ],
            )],
        );
        assert_eq!(
            set_names(&data),
            vec!["b/z", "b/nested/x", "b/nested/deep/y"]
        );
        let themes = themes_of(&data);
        let theme = leaf(themes, &[String::new(), "Dark".to_owned()]);
        assert!(payload(theme)
            .and_then(|map| map.get_kw("sets"))
            .and_then(set_of)
            .is_some_and(|set| set.contains(&Value::str("b/nested/x"))));
    }
}
