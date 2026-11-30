//! Share-link writes: `create-share-link` and `delete-share-link` (M42).
//!
//! Ports `app.rpc.commands.files-share`. Creation needs edition permission
//! on the file. Deletion additionally requires the caller to own the link or
//! hold admin rights in the folded file permissions.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use crate::commands::projects::RoleFlags;
use crate::commands::viewer::{share_link_map, ShareLinkRow};
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::{authentication_required, cause, not_found, params_validation};

/// `[:string {:max 250}]` of `who-comment` and `who-inspect`.
pub const WHO_MAX: usize = 250;

/// Share-link reads and writes.
#[async_trait]
pub trait ShareStore: Send + Sync {
    /// The folded file permission row; `None` when the profile has none.
    async fn file_permissions(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause>;

    async fn share_link(&self, id: Uuid) -> Result<Option<ShareLinkRow>, Cause>;

    async fn create_share_link(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
        who_comment: &str,
        who_inspect: &str,
        pages: &[Uuid],
    ) -> Result<ShareLinkRow, Cause>;

    async fn delete_share_link(&self, id: Uuid) -> Result<(), Cause>;
}

/// Registers the M42 share-link mutations.
pub struct ShareCommands {
    pub store: Arc<dyn ShareStore>,
}

impl ShareCommands {
    #[must_use]
    pub fn new(store: Arc<dyn ShareStore>) -> Self {
        Self { store }
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("create-share-link", move |ctx| {
                create_share_link(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("who-comment", ParamKind::Str),
                ParamSpec::required("who-inspect", ParamKind::Str),
                ParamSpec::required("pages", ParamKind::Set(Box::new(ParamKind::Uuid))),
            ])),
        );

        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("delete-share-link", move |ctx| {
                delete_share_link(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );
    }
}

fn create_share_link(store: Arc<dyn ShareStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = required_uuid(&ctx, "file-id")?;
        let who_comment = who_string(&ctx, "who-comment")?;
        let who_inspect = who_string(&ctx, "who-inspect")?;
        let pages = required_pages(&ctx)?;
        match store.file_permissions(profile_id, file_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let row = store
            .create_share_link(profile_id, file_id, &who_comment, &who_inspect, &pages)
            .await?;
        Ok(CommandResult::ok(share_link_map(&row)))
    })
}

fn delete_share_link(store: Arc<dyn ShareStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let id = required_uuid(&ctx, "id")?;
        let Some(link) = store.share_link(id).await? else {
            return Err(not_found());
        };
        let flags = match store.file_permissions(profile_id, link.file_id).await? {
            Some(flags) if flags.edits() => flags,
            Some(_) | None => return Err(not_found()),
        };
        if link.owner_id != Some(profile_id) && !(flags.is_owner || flags.is_admin) {
            return Err(not_share_link_owner());
        }
        store.delete_share_link(id).await?;
        Ok(CommandResult::empty())
    })
}

fn required_uuid(ctx: &CommandContext, name: &str) -> Result<Uuid, Cause> {
    ctx.param(name)
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)
}

/// `[:string {:max 250}]`; malli counts UTF-16 code units.
fn who_string(ctx: &CommandContext, name: &str) -> Result<String, Cause> {
    let Some(raw) = ctx.param(name).and_then(Value::as_str) else {
        return Err(params_validation());
    };
    if raw.encode_utf16().count() > WHO_MAX {
        return Err(params_validation());
    }
    Ok(raw.to_owned())
}

fn required_pages(ctx: &CommandContext) -> Result<Vec<Uuid>, Cause> {
    let Some(Value::Set(values)) = ctx.param("pages") else {
        return Err(params_validation());
    };
    values
        .iter()
        .map(|value| value.as_uuid().ok_or_else(params_validation))
        .collect()
}

/// `authorization/not-share-link-owner` of `delete-share-link`.
#[must_use]
pub fn not_share_link_owner() -> Cause {
    cause(
        "authorization",
        "not-share-link-owner",
        Some("You can only delete share-links you created"),
    )
}
