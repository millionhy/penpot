//! The public viewer bundle (`get-view-only-bundle`).
//!
//! Ports `app.rpc.commands.viewer`. Membership callers receive the team,
//! members, fonts, every share link of the file and full linked libraries.
//! Share-link callers receive one page-filtered file, masked member emails,
//! only their own link row and libraries trimmed to the components those
//! pages use. The file permission is checked before any blob is decoded.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::{Map, Value};
use uuid::Uuid;

use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::dashboard::{font_variant_map, team_member_map, FontVariantRow, TeamMemberRow};
use super::files::{
    check_client_features, check_file_features, decode_file_blob, FileBlobStore, FileBundleRow,
    FileFragmentRow,
};
use super::projects::RoleFlags;
use super::{cause, not_found, params_validation};

const VIEW_DATA_KEYS: [&str; 5] = ["id", "options", "pages", "pages-index", "components"];

/// The effective read grant of `get-file-read-permissions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewerGrant {
    Membership(RoleFlags),
    ShareLink {
        pages: Vec<Uuid>,
        who_comment: String,
        who_inspect: String,
    },
}

/// A read grant plus whether the caller had a logged-in profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewerPermissions {
    pub grant: ViewerGrant,
    pub is_logged: bool,
}

impl ViewerPermissions {
    #[must_use]
    pub fn is_share_link(&self) -> bool {
        matches!(self.grant, ViewerGrant::ShareLink { .. })
    }

    #[must_use]
    pub fn pages(&self) -> Option<&[Uuid]> {
        match &self.grant {
            ViewerGrant::Membership(_) => None,
            ViewerGrant::ShareLink { pages, .. } => Some(pages),
        }
    }

    /// Render the map the viewer reads from both `team.permissions` and the
    /// top-level `permissions` key.
    #[must_use]
    pub fn to_value(&self, in_team: bool) -> Value {
        match &self.grant {
            ViewerGrant::Membership(flags) => {
                let mut map = match super::files::permission_map(*flags) {
                    Value::Map(map) => map,
                    _ => Map::new(),
                };
                map.insert(Value::kw("in-team"), Value::Bool(in_team));
                Value::Map(map)
            }
            ViewerGrant::ShareLink {
                pages,
                who_comment,
                who_inspect,
            } => Value::map([
                (Value::kw("type"), Value::kw("share-link")),
                (Value::kw("can-read"), Value::Bool(true)),
                (Value::kw("is-logged"), Value::Bool(self.is_logged)),
                (
                    Value::kw("pages"),
                    Value::Set(pages.iter().copied().map(Value::Uuid).collect()),
                ),
                (Value::kw("who-comment"), Value::str(who_comment.clone())),
                (Value::kw("who-inspect"), Value::str(who_inspect.clone())),
                (Value::kw("in-team"), Value::Bool(in_team)),
            ]),
        }
    }
}

/// One live `project` row in the viewer envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewerProjectRow {
    pub id: Uuid,
    pub name: String,
    pub team_id: Uuid,
}

/// One live `team` row in the viewer envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewerTeamRow {
    pub id: Uuid,
    pub name: String,
    pub photo_id: Option<Uuid>,
    pub is_default: bool,
    pub features: Vec<String>,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub deleted_at_ms: Option<i64>,
}

/// One `share_link` row with the deprecated `flags` column removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareLinkRow {
    pub id: Uuid,
    pub file_id: Uuid,
    pub owner_id: Option<Uuid>,
    pub created_at_ms: i64,
    pub pages: Vec<Uuid>,
    pub who_comment: String,
    pub who_inspect: String,
}

/// One row of `sql:get-file-libraries`; the file body is loaded separately.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryRow {
    pub id: Uuid,
    pub features: Vec<String>,
    pub project_id: Uuid,
    pub team_id: Uuid,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    pub deleted_at_ms: Option<i64>,
    pub name: String,
    pub revn: i64,
    pub vern: i32,
    pub is_shared: bool,
    pub version: Option<i32>,
    pub synced_at_ms: Option<i64>,
    pub is_indirect: bool,
}

/// Viewer reads. The permission method owns the membership-then-share-link
/// precedence of `app.binfile.common/get-file-permissions`.
#[async_trait]
pub trait ViewerStore: Send + Sync {
    async fn read_permissions(
        &self,
        profile_id: Option<Uuid>,
        file_id: Uuid,
        share_id: Option<Uuid>,
    ) -> Result<Option<ViewerPermissions>, Cause>;

    async fn viewer_file(&self, file_id: Uuid) -> Result<Option<FileBundleRow>, Cause>;

    async fn project(&self, project_id: Uuid) -> Result<Option<ViewerProjectRow>, Cause>;

    async fn team(&self, team_id: Uuid) -> Result<Option<ViewerTeamRow>, Cause>;

    async fn team_members(&self, team_id: Uuid) -> Result<Vec<TeamMemberRow>, Cause>;

    async fn team_fonts(&self, team_id: Uuid) -> Result<Vec<FontVariantRow>, Cause>;

    /// `only` selects the caller's composite `(id, file-id)` row; otherwise
    /// the method returns every link of the file.
    async fn share_links(
        &self,
        file_id: Uuid,
        only: Option<Uuid>,
    ) -> Result<Vec<ShareLinkRow>, Cause>;

    async fn file_libraries(&self, file_id: Uuid) -> Result<Vec<LibraryRow>, Cause>;

    async fn fragment(
        &self,
        file_id: Uuid,
        fragment_id: Uuid,
    ) -> Result<Option<FileFragmentRow>, Cause>;
}

/// Registers the public viewer command.
pub struct ViewerCommands {
    store: Arc<dyn ViewerStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    enabled_features: BTreeSet<String>,
}

impl ViewerCommands {
    #[must_use]
    pub fn new(store: Arc<dyn ViewerStore>) -> Self {
        Self {
            store,
            blob_store: None,
            enabled_features: config::enabled_features(&config::FlagSet::default()),
        }
    }

    #[must_use]
    pub fn with_blob_store(mut self, blob_store: Arc<dyn FileBlobStore>) -> Self {
        self.blob_store = Some(blob_store);
        self
    }

    #[must_use]
    pub fn with_enabled_features(mut self, features: BTreeSet<String>) -> Self {
        self.enabled_features = features;
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let blob_store = self.blob_store.clone();
        let enabled_features = self.enabled_features.clone();
        registry.register(
            Command::new("get-view-only-bundle", move |ctx| {
                get_view_only_bundle(
                    Arc::clone(&store),
                    blob_store.clone(),
                    enabled_features.clone(),
                    ctx,
                )
            })
            .public()
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::optional("share-id", ParamKind::Uuid),
                ParamSpec::optional("features", ParamKind::Set(Box::new(ParamKind::Str))),
            ])),
        );
    }
}

fn get_view_only_bundle(
    store: Arc<dyn ViewerStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
    enabled_features: BTreeSet<String>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id();
        let file_id = required_uuid(&ctx, "file-id")?;
        let share_id = ctx.param("share-id").and_then(Value::as_uuid);
        let Some(permissions) = store
            .read_permissions(profile_id, file_id, share_id)
            .await?
        else {
            return Err(not_found());
        };

        let Some(file) = store.viewer_file(file_id).await? else {
            return Err(not_found());
        };
        let Some(project) = store.project(file.project_id).await? else {
            return Err(not_found());
        };
        let Some(team) = store.team(project.team_id).await? else {
            return Err(not_found());
        };
        let members = store.team_members(team.id).await?;
        let in_team = profile_id.is_some_and(|id| members.iter().any(|member| member.id == id));

        let team_features = config::team_enabled_from(&enabled_features, &file.team_features);
        check_client_features(&team_features, ctx.param("features"))?;
        check_file_features(&team_features, &file.features)?;

        let mut file_data = decode_file_blob(
            file.backend,
            file.data.as_deref(),
            file.storage_ref_id.as_deref(),
            blob_store.as_deref(),
        )
        .await?;
        if let Some(pages) = permissions.pages() {
            file_data = remove_not_allowed_pages(file_data, pages);
        }
        file_data = select_view_data(&file_data);

        let mut libraries = load_libraries(store.as_ref(), blob_store.as_deref(), file_id).await?;
        if permissions.is_share_link() {
            file_data = restrict_share_link_view(
                store.as_ref(),
                blob_store.as_deref(),
                file_id,
                file_data,
                &mut libraries,
            )
            .await?;
        }

        let links = store
            .share_links(
                file_id,
                permissions.is_share_link().then_some(share_id).flatten(),
            )
            .await?;
        let fonts = store.team_fonts(team.id).await?;
        let permissions = permissions.to_value(in_team);

        let users: Vec<Value> = if team_is_share_link(&permissions) {
            members.iter().map(anonymized_member).collect()
        } else {
            members.iter().map(team_member_map).collect()
        };

        Ok(CommandResult::ok(Value::map([
            (Value::kw("users"), Value::vector(users.clone())),
            (Value::kw("profiles"), Value::vector(users)),
            (
                Value::kw("fonts"),
                Value::vector(fonts.iter().map(font_variant_map)),
            ),
            (Value::kw("project"), project_map(&project)),
            (
                Value::kw("share-links"),
                Value::vector(links.iter().map(share_link_map)),
            ),
            (Value::kw("libraries"), Value::vector(libraries)),
            (Value::kw("file"), file_value(&file, file_data)),
            (Value::kw("team"), team_value(&team, permissions.clone())),
            (Value::kw("permissions"), permissions),
        ])))
    })
}

fn required_uuid(ctx: &CommandContext, name: &str) -> Result<Uuid, Cause> {
    ctx.param(name)
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)
}

async fn load_libraries(
    store: &dyn ViewerStore,
    blob_store: Option<&dyn FileBlobStore>,
    file_id: Uuid,
) -> Result<Vec<Value>, Cause> {
    let rows = store.file_libraries(file_id).await?;
    let mut libraries = Vec::with_capacity(rows.len());
    for library in rows {
        let Some(row) = store.viewer_file(library.id).await? else {
            return Err(not_found());
        };
        let data = decode_file_blob(
            row.backend,
            row.data.as_deref(),
            row.storage_ref_id.as_deref(),
            blob_store,
        )
        .await?;
        libraries.push(library_value(&row, &library, data));
    }
    Ok(libraries)
}

/// Share links get pointer-realized pages and libraries cut down to the
/// components the main file actually instantiates.
async fn restrict_share_link_view(
    store: &dyn ViewerStore,
    blob_store: Option<&dyn FileBlobStore>,
    file_id: Uuid,
    file_data: Value,
    libraries: &mut [Value],
) -> Result<Value, Cause> {
    let file_data = realize_viewer_data(store, blob_store, file_id, file_data).await?;
    for library in libraries.iter_mut() {
        let id = value_uuid(library, "id").ok_or_else(internal_bundle)?;
        let data = value_field(library, "data").ok_or_else(internal_bundle)?;
        let realized = realize_viewer_data(store, blob_store, id, data.clone()).await?;
        set_value_field(library, "data", realized);
    }
    let mut libraries_by_id = BTreeMap::new();
    for library in libraries.iter() {
        let id = value_uuid(library, "id").ok_or_else(internal_bundle)?;
        libraries_by_id.insert(id, library.clone());
    }
    let used = collect_used_library_components(&file_data, &libraries_by_id);
    for library in libraries.iter_mut() {
        let id = value_uuid(library, "id").ok_or_else(internal_bundle)?;
        trim_library_data(library, used.get(&id));
    }
    Ok(file_data)
}

fn team_is_share_link(permissions: &Value) -> bool {
    permissions
        .as_map()
        .and_then(|map| map.get_kw("type"))
        .and_then(Value::as_keyword)
        == Some("share-link")
}

fn project_map(row: &ViewerProjectRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("name"), Value::str(row.name.clone())),
        (Value::kw("team-id"), Value::Uuid(row.team_id)),
    ])
}

fn team_value(row: &ViewerTeamRow, permissions: Value) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("name"), Value::str(row.name.clone())),
        (
            Value::kw("photo-id"),
            row.photo_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("is-default"), Value::Bool(row.is_default)),
        (
            Value::kw("features"),
            Value::Set(row.features.iter().cloned().map(Value::str).collect()),
        ),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
        (
            Value::kw("deleted-at"),
            row.deleted_at_ms.map_or(Value::Nil, Value::Instant),
        ),
        (Value::kw("permissions"), permissions),
    ])
}

fn file_value(row: &FileBundleRow, data: Value) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("project-id"), Value::Uuid(row.project_id)),
        (Value::kw("team-id"), Value::Uuid(row.team_id)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
        (
            Value::kw("deleted-at"),
            row.deleted_at_ms.map_or(Value::Nil, Value::Instant),
        ),
        (Value::kw("name"), Value::str(row.name.clone())),
        (Value::kw("is-shared"), Value::Bool(row.is_shared)),
        (
            Value::kw("has-media-trimmed"),
            Value::Bool(row.has_media_trimmed),
        ),
        (Value::kw("revn"), Value::Integer(row.revn)),
        (Value::kw("vern"), Value::Integer(i64::from(row.vern))),
        (
            Value::kw("version"),
            row.version
                .map_or(Value::Nil, |value| Value::Integer(i64::from(value))),
        ),
        (
            Value::kw("ignore-sync-until"),
            row.ignore_sync_until_ms.map_or(Value::Nil, Value::Instant),
        ),
        (
            Value::kw("comment-thread-seqn"),
            Value::Integer(row.comment_thread_seqn),
        ),
        (
            Value::kw("features"),
            Value::Set(row.features.iter().cloned().map(Value::str).collect()),
        ),
        (Value::kw("data"), data),
    ])
}

fn library_value(row: &FileBundleRow, library: &LibraryRow, data: Value) -> Value {
    let Value::Map(mut map) = file_value(row, data) else {
        return Value::map([]);
    };
    map.insert(
        Value::kw("synced-at"),
        library.synced_at_ms.map_or(Value::Nil, Value::Instant),
    );
    map.insert(Value::kw("is-indirect"), Value::Bool(library.is_indirect));
    Value::Map(map)
}

fn share_link_map(row: &ShareLinkRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("file-id"), Value::Uuid(row.file_id)),
        (
            Value::kw("owner-id"),
            row.owner_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (
            Value::kw("pages"),
            Value::Set(row.pages.iter().copied().map(Value::Uuid).collect()),
        ),
        (
            Value::kw("who-comment"),
            Value::str(row.who_comment.clone()),
        ),
        (
            Value::kw("who-inspect"),
            Value::str(row.who_inspect.clone()),
        ),
    ])
}

fn anonymized_member(row: &TeamMemberRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("email"), Value::str(obfuscate_email(&row.email))),
        (Value::kw("name"), Value::str(row.fullname.clone())),
        (Value::kw("fullname"), Value::str(row.fullname.clone())),
        (
            Value::kw("photo-id"),
            row.photo_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("can-read"), Value::Bool(true)),
    ])
}

/// `obfuscate-email` in `app.rpc.commands.viewer`.
#[must_use]
pub fn obfuscate_email(email: &str) -> String {
    let (name, domain) = email.split_once('@').unwrap_or((email, ""));
    let rest = domain.split_once('.').map(|(_, rest)| rest);
    let count = name.chars().count();
    let masked = if count > 3 {
        let first = name.chars().next().unwrap_or('*');
        format!("{first}{}", "*".repeat(count - 1))
    } else {
        "****".to_owned()
    };
    match rest {
        Some(rest) => format!("{masked}@****.{rest}"),
        None => format!("{masked}@****"),
    }
}

fn select_view_data(data: &Value) -> Value {
    let Some(map) = data.as_map() else {
        return data.clone();
    };
    let mut out = Map::new();
    for key in VIEW_DATA_KEYS {
        if let Some(value) = map.get_kw(key) {
            out.insert(Value::kw(key), value.clone());
        }
    }
    Value::Map(out)
}

fn remove_not_allowed_pages(data: Value, allowed_pages: &[Uuid]) -> Value {
    let Value::Map(mut map) = data else {
        return data;
    };
    let allowed: BTreeSet<Uuid> = allowed_pages.iter().copied().collect();
    if let Some(Value::List(pages) | Value::Array(pages)) = map.get_kw("pages") {
        let pages: Vec<Value> = pages
            .iter()
            .filter(|page| {
                page.as_uuid()
                    .is_some_and(|page_id| allowed.contains(&page_id))
            })
            .cloned()
            .collect();
        map.insert(Value::kw("pages"), Value::List(pages));
    }
    if let Some(pages_index) = map.get_kw("pages-index").and_then(Value::as_map) {
        let mut filtered = Map::new();
        for (key, value) in pages_index.iter() {
            if key
                .as_uuid()
                .is_some_and(|page_id| allowed.contains(&page_id))
            {
                filtered.insert(key.clone(), value.clone());
            }
        }
        map.insert(Value::kw("pages-index"), Value::Map(filtered));
    }
    Value::Map(map)
}

fn value_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_map().and_then(|map| map.get_kw(key))
}

fn value_uuid(value: &Value, key: &str) -> Option<Uuid> {
    value_field(value, key).and_then(Value::as_uuid)
}

fn set_value_field(value: &mut Value, key: &str, new_value: Value) {
    if let Value::Map(map) = value {
        map.insert(Value::kw(key), new_value);
    }
}

async fn realize_viewer_data(
    store: &dyn ViewerStore,
    blobs: Option<&dyn FileBlobStore>,
    file_id: Uuid,
    data: Value,
) -> Result<Value, Cause> {
    let Value::Map(mut map) = data else {
        return Ok(data);
    };

    let pages_index = match map.get_kw("pages-index").cloned() {
        Some(value) => resolve_pointer(store, blobs, file_id, value).await?,
        None => return Ok(Value::Map(map)),
    };
    let pages_index = match pages_index {
        Value::Map(entries) => {
            let mut resolved = Map::new();
            for (key, value) in entries.iter() {
                let value = resolve_pointer(store, blobs, file_id, value.clone()).await?;
                resolved.insert(key.clone(), value);
            }
            Value::Map(resolved)
        }
        other => other,
    };
    map.insert(Value::kw("pages-index"), pages_index);

    if let Some(components) = map.get_kw("components").cloned() {
        let components = resolve_pointer(store, blobs, file_id, components).await?;
        map.insert(Value::kw("components"), components);
    }
    Ok(Value::Map(map))
}

async fn resolve_pointer(
    store: &dyn ViewerStore,
    blobs: Option<&dyn FileBlobStore>,
    file_id: Uuid,
    value: Value,
) -> Result<Value, Cause> {
    let Value::Pointer { id, .. } = value else {
        return Ok(value);
    };
    let Some(fragment_id) = id.as_uuid() else {
        return Err(internal_bundle());
    };
    let Some(fragment) = store.fragment(file_id, fragment_id).await? else {
        return Err(cause(
            "internal",
            "fragment-not-found",
            Some("fragment not found"),
        ));
    };
    decode_file_blob(
        fragment.backend,
        fragment.data.as_deref(),
        fragment.storage_ref_id.as_deref(),
        blobs,
    )
    .await
}

fn collect_used_library_components(
    primary: &Value,
    libraries: &BTreeMap<Uuid, Value>,
) -> BTreeMap<Uuid, BTreeSet<Uuid>> {
    let roots = root_shapes(primary);
    let mut seen: BTreeMap<Uuid, BTreeSet<Uuid>> = BTreeMap::new();
    loop {
        let mut current = find_library_refs(roots.iter().cloned());
        for (lib_id, component_ids) in &seen {
            for component_id in component_ids {
                if let Some(shapes) = component_shapes(libraries, *lib_id, *component_id) {
                    merge_refs(&mut current, find_library_refs(shapes));
                }
            }
        }
        let mut merged = seen.clone();
        for (lib_id, component_ids) in current {
            merged.entry(lib_id).or_default().extend(component_ids);
        }
        if merged == seen {
            return seen;
        }
        seen = merged;
    }
}

fn merge_refs(
    target: &mut BTreeMap<Uuid, BTreeSet<Uuid>>,
    additions: BTreeMap<Uuid, BTreeSet<Uuid>>,
) {
    for (lib_id, component_ids) in additions {
        target.entry(lib_id).or_default().extend(component_ids);
    }
}

fn root_shapes(data: &Value) -> Vec<Value> {
    let mut shapes = Vec::new();
    let Some(map) = data.as_map() else {
        return shapes;
    };
    if let Some(pages_index) = map.get_kw("pages-index").and_then(Value::as_map) {
        for page in pages_index.values() {
            if let Some(objects) = page.as_map().and_then(|page| page.get_kw("objects")) {
                if let Some(objects) = objects.as_map() {
                    shapes.extend(objects.values().cloned());
                }
            }
        }
    }
    if let Some(components) = map.get_kw("components").and_then(Value::as_map) {
        for component in components.values() {
            if let Some(objects) = component
                .as_map()
                .and_then(|component| component.get_kw("objects"))
            {
                if let Some(objects) = objects.as_map() {
                    shapes.extend(objects.values().cloned());
                }
            }
        }
    }
    shapes
}

fn find_library_refs(shapes: impl IntoIterator<Item = Value>) -> BTreeMap<Uuid, BTreeSet<Uuid>> {
    let mut refs: BTreeMap<Uuid, BTreeSet<Uuid>> = BTreeMap::new();
    for shape in shapes {
        let Some(shape) = shape.as_map() else {
            continue;
        };
        let Some(lib_id) = shape.get_kw("component-file").and_then(Value::as_uuid) else {
            continue;
        };
        let Some(component_id) = shape.get_kw("component-id").and_then(Value::as_uuid) else {
            continue;
        };
        refs.entry(lib_id).or_default().insert(component_id);
    }
    refs
}

fn component_shapes(
    libraries: &BTreeMap<Uuid, Value>,
    lib_id: Uuid,
    component_id: Uuid,
) -> Option<Vec<Value>> {
    let library = libraries.get(&lib_id)?;
    let data = value_field(library, "data")?.as_map()?;
    let component = data
        .get_kw("components")?
        .as_map()?
        .get(&Value::Uuid(component_id))?
        .as_map()?;
    let main_instance_id = component
        .get_kw("main-instance-id")
        .and_then(Value::as_uuid)?;
    let main_instance_page = component
        .get_kw("main-instance-page")
        .and_then(Value::as_uuid)?;

    let objects = page_objects(library, main_instance_page).or_else(|| {
        libraries
            .iter()
            .filter(|(id, _)| **id != lib_id)
            .find_map(|(_, other)| page_objects(other, main_instance_page))
    })?;
    objects.get(&Value::Uuid(main_instance_id))?;

    let mut ids = Vec::new();
    let mut stack = vec![main_instance_id];
    let mut visited = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !visited.insert(id) {
            continue;
        }
        let Some(shape) = objects.get(&Value::Uuid(id)) else {
            continue;
        };
        ids.push(id);
        if let Some(children) = shape.as_map().and_then(|shape| shape.get_kw("shapes")) {
            if let Some(children) = children.items() {
                for child in children.into_iter().rev() {
                    if let Some(child) = child.as_uuid() {
                        stack.push(child);
                    }
                }
            }
        }
    }
    Some(
        ids.into_iter()
            .filter_map(|id| objects.get(&Value::Uuid(id)).cloned())
            .collect(),
    )
}

fn page_objects(library: &Value, page_id: Uuid) -> Option<&Map> {
    let data = value_field(library, "data")?.as_map()?;
    data.get_kw("pages-index")?
        .as_map()?
        .get(&Value::Uuid(page_id))?
        .as_map()?
        .get_kw("objects")?
        .as_map()
}

fn trim_library_data(library: &mut Value, used: Option<&BTreeSet<Uuid>>) {
    let Some(data) = value_field(library, "data").cloned() else {
        return;
    };
    let mut trimmed = select_view_data(&data);
    if let Value::Map(map) = &mut trimmed {
        map.insert(Value::kw("pages"), Value::vector([]));
        map.insert(Value::kw("pages-index"), Value::map([]));
        let mut components = Map::new();
        if let Some(components_map) = data
            .as_map()
            .and_then(|data| data.get_kw("components"))
            .and_then(Value::as_map)
        {
            for (key, value) in components_map.iter() {
                if key
                    .as_uuid()
                    .is_some_and(|id| used.is_some_and(|used| used.contains(&id)))
                {
                    components.insert(key.clone(), value.clone());
                }
            }
        }
        map.insert(Value::kw("components"), Value::Map(components));
    }
    set_value_field(library, "data", trimmed);
}

fn internal_bundle() -> Cause {
    cause(
        "internal",
        "viewer-bundle-corrupt",
        Some("viewer bundle has an unexpected shape"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_masking_follows_the_clojure_shapes() {
        assert_eq!(obfuscate_email("alice@example.com"), "a****@****.com");
        assert_eq!(obfuscate_email("bob@example.com"), "****@****.com");
        assert_eq!(obfuscate_email("bob@localhost"), "****@****");
        assert_eq!(
            obfuscate_email("a@mail.example.co.uk"),
            "****@****.example.co.uk"
        );
        assert_eq!(obfuscate_email("bob"), "****@****");
        assert_eq!(obfuscate_email(""), "****@****");
        assert_eq!(obfuscate_email("josé@example.com"), "j***@****.com");
    }

    #[test]
    fn page_filter_keeps_only_allowed_pages() {
        let first = Uuid::from_u128(1);
        let second = Uuid::from_u128(2);
        let data = Value::map([
            (
                Value::kw("pages"),
                Value::vector([Value::Uuid(first), Value::Uuid(second)]),
            ),
            (
                Value::kw("pages-index"),
                Value::map([
                    (Value::Uuid(first), Value::str("first")),
                    (Value::Uuid(second), Value::str("second")),
                ]),
            ),
        ]);
        let filtered = remove_not_allowed_pages(data, &[second]);
        assert_eq!(
            filtered.as_map().and_then(|map| map.get_kw("pages")),
            Some(&Value::vector([Value::Uuid(second)]))
        );
        let index = filtered
            .as_map()
            .and_then(|map| map.get_kw("pages-index"))
            .and_then(Value::as_map)
            .expect("index");
        assert_eq!(index.len(), 1);
        assert_eq!(index.get(&Value::Uuid(second)), Some(&Value::str("second")));
    }

    #[test]
    fn library_trim_keeps_only_referenced_components() {
        let used = Uuid::from_u128(1);
        let unused = Uuid::from_u128(2);
        let mut library = Value::map([(
            Value::kw("data"),
            Value::map([
                (Value::kw("pages"), Value::vector([Value::str("page")])),
                (
                    Value::kw("components"),
                    Value::map([
                        (Value::Uuid(used), Value::str("used")),
                        (Value::Uuid(unused), Value::str("unused")),
                    ]),
                ),
            ]),
        )]);
        trim_library_data(&mut library, Some(&BTreeSet::from([used])));
        let data = value_field(&library, "data")
            .and_then(Value::as_map)
            .expect("data");
        assert_eq!(data.get_kw("pages"), Some(&Value::vector([])));
        let components = data
            .get_kw("components")
            .and_then(Value::as_map)
            .expect("components");
        assert_eq!(components.len(), 1);
        assert_eq!(
            components.get(&Value::Uuid(used)),
            Some(&Value::str("used"))
        );
    }
}
