//! File comments (M34).
//!
//! Ports the `app.rpc.commands.comments` command group: thread reads, the
//! comment list, comment users, and the writes that resolve, move, edit and
//! delete threads and comments.
//!
//! Not ported, on purpose:
//!
//! * the mention/thread notification emails (`send-comment-emails!`);
//! * the audit and webhook events;
//! * share-link access. Every command here needs team membership, so a
//!   `share-id` is accepted but does not grant access. Anonymous share links
//!   are a separate slice of `verify-token` and the share-link cookie.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::quotes::{QuoteChecker, QuoteRequest, QuoteTarget};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::projects::RoleFlags;
use super::{authentication_required, cause, not_found, params_validation};
use super::{files, files::FileBlobStore, files::FileStore};

/// `comment-max-length` of the Clojure schemas.
pub const COMMENT_MAX_LENGTH: usize = 750;

/// A `get-comment-threads` / `get-comment-thread` row.
#[derive(Debug, Clone, PartialEq)]
pub struct CommentThreadRow {
    pub id: Uuid,
    pub file_id: Uuid,
    pub owner_id: Uuid,
    pub page_id: Uuid,
    pub page_name: Option<String>,
    pub frame_id: Option<Uuid>,
    pub seqn: i32,
    pub is_resolved: bool,
    /// The `participants` JSONB column, decoded from Transit.
    pub participants: Value,
    pub mentions: Vec<Uuid>,
    pub position_x: f64,
    pub position_y: f64,
    pub owner_fullname: Option<String>,
    pub owner_email: Option<String>,
    pub owner_photo_id: Option<Uuid>,
    pub team_id: Uuid,
    pub file_name: String,
    pub project_id: Uuid,
    /// First comment of the thread, `first_value(c.content)`.
    pub content: String,
    pub count_comments: i64,
    pub count_unread_comments: i64,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
    /// The first comment id. Only `create-comment-thread` fills it; the read
    /// queries leave it `None` because Clojure adds `comment-id` only on
    /// insert.
    pub comment_id: Option<Uuid>,
}

/// A `get-comments` row plus what `create-comment` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentRow {
    pub id: Uuid,
    pub thread_id: Uuid,
    /// Present for reads (join) and for `create-comment` (Clojure adds it).
    pub file_id: Option<Uuid>,
    pub owner_id: Uuid,
    pub owner_fullname: Option<String>,
    pub owner_email: Option<String>,
    pub owner_photo_id: Option<Uuid>,
    pub content: String,
    pub mentions: Vec<Uuid>,
    pub created_at_ms: i64,
    pub modified_at_ms: i64,
}

/// The identity and file of one thread, before a permission check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreadRef {
    pub id: Uuid,
    pub file_id: Uuid,
    pub owner_id: Uuid,
    pub page_id: Uuid,
}

/// The team and project a file belongs to, used by file-scoped quotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileScope {
    pub team_id: Uuid,
    pub project_id: Uuid,
}

/// The identity and file of one comment, before a permission check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommentRef {
    pub id: Uuid,
    pub thread_id: Uuid,
    pub owner_id: Uuid,
    pub file_id: Uuid,
}

/// One row of `sql:file-comment-users`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentUserRow {
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub fullname: String,
    pub photo_id: Option<Uuid>,
    pub is_active: bool,
}

/// The fields `create-comment-thread` inserts.
#[derive(Debug, Clone, Copy)]
pub struct NewThread<'a> {
    pub id: Uuid,
    pub comment_id: Uuid,
    pub file_id: Uuid,
    pub owner_id: Uuid,
    pub page_id: Uuid,
    /// Cached `pages-index[page-id].name`, read before the insert.
    pub page_name: Option<&'a str>,
    pub frame_id: Uuid,
    pub position: (f64, f64),
    pub content: &'a str,
    pub mentions: &'a [Uuid],
    pub now_ms: i64,
}

/// The fields `create-comment` inserts.
#[derive(Debug, Clone, Copy)]
pub struct NewComment<'a> {
    pub id: Uuid,
    pub thread_id: Uuid,
    pub owner_id: Uuid,
    /// Cached page name; the thread row is refreshed with it.
    pub page_name: Option<&'a str>,
    pub content: &'a str,
    pub mentions: &'a [Uuid],
    pub now_ms: i64,
}

/// Reads and writes behind the comment commands.
///
/// Ownership checks that Clojure runs inside its transaction are done here
/// too: [`CommentStore::update_comment`], [`CommentStore::delete_comment`] and
/// [`CommentStore::delete_thread`] only touch rows whose `owner_id` matches.
#[async_trait]
pub trait CommentStore: Send + Sync {
    /// The folded file relation. `Some` means the profile may read and
    /// comment; `None` means no relation exists.
    async fn file_permissions(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause>;

    async fn threads(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
    ) -> Result<Vec<CommentThreadRow>, Cause>;

    async fn thread(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
        thread_id: Uuid,
    ) -> Result<Option<CommentThreadRow>, Cause>;

    async fn thread_ref(&self, thread_id: Uuid) -> Result<Option<ThreadRef>, Cause>;

    async fn comments(&self, thread_id: Uuid) -> Result<Vec<CommentRow>, Cause>;

    async fn comment_ref(&self, comment_id: Uuid) -> Result<Option<CommentRef>, Cause>;

    /// The live file's team and project, or `None` when either is gone.
    async fn file_scope(&self, file_id: Uuid) -> Result<Option<FileScope>, Cause>;

    async fn comment_users(
        &self,
        file_id: Uuid,
        profile_id: Uuid,
    ) -> Result<Vec<CommentUserRow>, Cause>;

    /// Insert the thread, its first comment and the owner's read status,
    /// bump `file.comment_thread_seqn` and return the inserted thread.
    async fn create_thread(&self, input: NewThread<'_>) -> Result<CommentThreadRow, Cause>;

    /// Insert one comment, bump the thread's timestamp/participants/mentions
    /// and mark it read for the author.
    async fn create_comment(&self, input: NewComment<'_>) -> Result<CommentRow, Cause>;

    /// Upsert `comment_thread_status` with `modified_at = now_ms`.
    async fn touch_thread_status(
        &self,
        profile_id: Uuid,
        thread_id: Uuid,
        now_ms: i64,
    ) -> Result<(), Cause>;

    async fn set_thread_resolved(&self, thread_id: Uuid, resolved: bool) -> Result<(), Cause>;

    async fn update_thread_position(
        &self,
        thread_id: Uuid,
        position: (f64, f64),
        frame_id: Uuid,
        now_ms: i64,
    ) -> Result<(), Cause>;

    async fn update_thread_frame(
        &self,
        thread_id: Uuid,
        frame_id: Uuid,
        now_ms: i64,
    ) -> Result<(), Cause>;

    /// Update the author's comment and merge the new mentions into the
    /// thread, refreshing its cached page name. `false` means the row is not
    /// owned by `profile_id`.
    async fn update_comment(
        &self,
        comment_id: Uuid,
        profile_id: Uuid,
        content: &str,
        mentions: &[Uuid],
        page_name: Option<&str>,
        now_ms: i64,
    ) -> Result<bool, Cause>;

    /// `false` means the row is not owned by `profile_id`.
    async fn delete_comment(&self, comment_id: Uuid, profile_id: Uuid) -> Result<bool, Cause>;

    /// `false` means the row is not owned by `profile_id`.
    async fn delete_thread(&self, thread_id: Uuid, profile_id: Uuid) -> Result<bool, Cause>;

    /// Upsert the read status of every thread in one transaction.
    async fn mark_threads_read(
        &self,
        profile_id: Uuid,
        thread_ids: &[Uuid],
        now_ms: i64,
    ) -> Result<(), Cause>;
}

/// The file read path behind the cached `comment_thread.page_name`.
///
/// The reference comments commands call `bfc/get-file` (which migrates and
/// persists outdated files, then resolves pointers) and read
/// `[:pages-index page-id :name]` from the result.
#[async_trait]
pub trait CommentFileData: Send + Sync {
    /// `None` when the file or page is gone, or the page carries no name.
    async fn page_name(&self, file_id: Uuid, page_id: Uuid) -> Result<Option<String>, Cause>;
}

/// [`CommentFileData`] over the file commands' read path.
pub struct FilePageNames {
    store: Arc<dyn FileStore>,
    blob_store: Option<Arc<dyn FileBlobStore>>,
}

impl FilePageNames {
    #[must_use]
    pub fn new(store: Arc<dyn FileStore>, blob_store: Option<Arc<dyn FileBlobStore>>) -> Self {
        Self { store, blob_store }
    }
}

#[async_trait]
impl CommentFileData for FilePageNames {
    async fn page_name(&self, file_id: Uuid, page_id: Uuid) -> Result<Option<String>, Cause> {
        let Some(row) = self.store.file_bundle(file_id).await? else {
            return Ok(None);
        };
        let data = files::read_file_data_for_analytics(
            self.store.as_ref(),
            self.blob_store.as_deref(),
            &row,
            file_id,
        )
        .await?;
        Ok(page_name(&data, page_id))
    }
}

/// `(get-in data [:pages-index page-id :name])`.
fn page_name(data: &Value, page_id: Uuid) -> Option<String> {
    let index = data.as_map()?.get_kw("pages-index")?.as_map()?;
    let page = index.get(&Value::Uuid(page_id))?.as_map()?;
    page.get_kw("name")?.as_str().map(str::to_owned)
}

/// Registers the M34 comment commands.
#[derive(Clone)]
pub struct CommentCommands {
    pub store: Arc<dyn CommentStore>,
    files: Arc<dyn CommentFileData>,
    clock: Clock,
    quotes: Option<Arc<QuoteChecker>>,
}

impl CommentCommands {
    #[must_use]
    pub fn new(store: Arc<dyn CommentStore>, files: Arc<dyn CommentFileData>) -> Self {
        Self {
            store,
            files,
            clock: Arc::new(system_now_ms),
            quotes: None,
        }
    }

    /// Wire `comment-threads-per-file` and `comments-per-file` checks.
    #[must_use]
    pub fn with_quotes(mut self, quotes: Option<Arc<QuoteChecker>>) -> Self {
        self.quotes = quotes;
        self
    }

    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    #[allow(clippy::too_many_lines, reason = "one registration per command")]
    pub fn register(&self, registry: &mut Registry) {
        let share = || ParamSpec::optional("share-id", ParamKind::Uuid);

        let commands = self.clone();
        registry.register(
            Command::new("get-comment-threads", move |ctx| commands.get_threads(ctx)).params(
                ParamSchema::new([
                    ParamSpec::optional("file-id", ParamKind::Uuid),
                    ParamSpec::optional("team-id", ParamKind::Uuid),
                    share(),
                ]),
            ),
        );

        let commands = self.clone();
        registry.register(
            Command::new("get-comment-thread", move |ctx| commands.get_thread(ctx)).params(
                ParamSchema::new([
                    ParamSpec::required("file-id", ParamKind::Uuid),
                    ParamSpec::required("id", ParamKind::Uuid),
                    share(),
                ]),
            ),
        );

        let commands = self.clone();
        registry.register(
            Command::new("get-comments", move |ctx| commands.get_comments(ctx)).params(
                ParamSchema::new([ParamSpec::required("thread-id", ParamKind::Uuid), share()]),
            ),
        );

        let commands = self.clone();
        registry.register(
            Command::new("get-profiles-for-file-comments", move |ctx| {
                commands.get_comment_users(ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                share(),
            ])),
        );

        let commands = self.clone();
        registry.register(
            Command::new("create-comment-thread", move |ctx| {
                commands.create_thread(ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("file-id", ParamKind::Uuid),
                ParamSpec::required("position", ParamKind::Any),
                ParamSpec::required("content", ParamKind::Str),
                ParamSpec::required("page-id", ParamKind::Uuid),
                ParamSpec::required("frame-id", ParamKind::Uuid),
                share(),
                ParamSpec::optional("mentions", ParamKind::Set(Box::new(ParamKind::Uuid))),
            ])),
        );

        let commands = self.clone();
        registry.register(
            Command::new("update-comment-thread-status", move |ctx| {
                commands.touch_thread_status(ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                share(),
            ])),
        );

        let commands = self.clone();
        registry.register(
            Command::new("update-comment-thread", move |ctx| {
                commands.set_thread_resolved(ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::required("is-resolved", ParamKind::Bool),
                share(),
            ])),
        );

        let commands = self.clone();
        registry.register(
            Command::new("create-comment", move |ctx| commands.create_comment(ctx)).params(
                ParamSchema::new([
                    ParamSpec::required("thread-id", ParamKind::Uuid),
                    ParamSpec::required("content", ParamKind::Str),
                    share(),
                    ParamSpec::optional("mentions", ParamKind::Set(Box::new(ParamKind::Uuid))),
                ]),
            ),
        );

        let commands = self.clone();
        registry.register(
            Command::new("update-comment", move |ctx| commands.update_comment(ctx)).params(
                ParamSchema::new([
                    ParamSpec::required("id", ParamKind::Uuid),
                    ParamSpec::required("content", ParamKind::Str),
                    share(),
                    ParamSpec::optional("mentions", ParamKind::Set(Box::new(ParamKind::Uuid))),
                ]),
            ),
        );

        let commands = self.clone();
        registry.register(
            Command::new("delete-comment-thread", move |ctx| {
                commands.delete_thread(ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                share(),
            ])),
        );

        let commands = self.clone();
        registry.register(
            Command::new("delete-comment", move |ctx| commands.delete_comment(ctx)).params(
                ParamSchema::new([ParamSpec::required("id", ParamKind::Uuid), share()]),
            ),
        );

        let commands = self.clone();
        registry.register(
            Command::new("update-comment-thread-position", move |ctx| {
                commands.update_thread_position(ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::required("position", ParamKind::Any),
                ParamSpec::required("frame-id", ParamKind::Uuid),
                share(),
            ])),
        );

        let commands = self.clone();
        registry.register(
            Command::new("update-comment-thread-frame", move |ctx| {
                commands.update_thread_frame(ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::required("frame-id", ParamKind::Uuid),
                share(),
            ])),
        );

        registry.register(
            Command::new("mark-all-threads-as-read", {
                let commands = self.clone();
                move |ctx| commands.mark_threads_read(ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "threads",
                ParamKind::Vec(Box::new(ParamKind::Uuid)),
            )])),
        );
    }

    fn get_threads(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let file_id = ctx
                .param("file-id")
                .and_then(Value::as_uuid)
                .ok_or_else(params_validation)?;
            check_comment_permissions(store.as_ref(), profile_id, file_id).await?;
            let rows = store.threads(profile_id, file_id).await?;
            Ok(CommandResult::ok(Value::vector(
                rows.iter().map(thread_map),
            )))
        })
    }

    fn get_thread(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let file_id = required_uuid(&ctx, "file-id")?;
            let thread_id = required_uuid(&ctx, "id")?;
            check_comment_permissions(store.as_ref(), profile_id, file_id).await?;
            let Some(row) = store.thread(profile_id, file_id, thread_id).await? else {
                return Err(not_found());
            };
            Ok(CommandResult::ok(thread_map(&row)))
        })
    }

    fn get_comments(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let thread_id = required_uuid(&ctx, "thread-id")?;
            let thread = store.thread_ref(thread_id).await?.ok_or_else(not_found)?;
            check_comment_permissions(store.as_ref(), profile_id, thread.file_id).await?;
            let rows = store.comments(thread_id).await?;
            Ok(CommandResult::ok(Value::vector(
                rows.iter().map(comment_map),
            )))
        })
    }

    fn get_comment_users(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let file_id = required_uuid(&ctx, "file-id")?;
            check_comment_permissions(store.as_ref(), profile_id, file_id).await?;
            let rows = store.comment_users(file_id, profile_id).await?;
            Ok(CommandResult::ok(Value::vector(
                rows.iter().map(comment_user_map),
            )))
        })
    }

    fn create_thread(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        let files = Arc::clone(&self.files);
        let now = Arc::clone(&self.clock);
        let quotes = self.quotes.clone();
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let file_id = required_uuid(&ctx, "file-id")?;
            let page_id = required_uuid(&ctx, "page-id")?;
            let frame_id = required_uuid(&ctx, "frame-id")?;
            let position = required_position(&ctx, "position")?;
            let content = required_content(&ctx)?;
            let mentions = mentions(&ctx);
            check_comment_permissions(store.as_ref(), profile_id, file_id).await?;
            check_file_quotes(
                store.as_ref(),
                quotes.as_ref(),
                profile_id,
                file_id,
                &[
                    QuoteTarget::CommentThreadsPerFile,
                    QuoteTarget::CommentsPerFile,
                ],
            )
            .await?;

            // `bfc/get-file` runs before the insert, so an outdated file is
            // migrated before its page name is cached.
            let page_name = files.page_name(file_id, page_id).await?;
            let thread = store
                .create_thread(NewThread {
                    id: Uuid::new_v4(),
                    comment_id: Uuid::new_v4(),
                    file_id,
                    owner_id: profile_id,
                    page_id,
                    page_name: page_name.as_deref(),
                    frame_id,
                    position,
                    content: &content,
                    mentions: &mentions,
                    now_ms: now(),
                })
                .await?;
            // `(vary-meta thread assoc ::audit/props thread)`.
            let result = created_thread_map(&thread);
            Ok(CommandResult::ok(result.clone()).with_props(result))
        })
    }

    fn touch_thread_status(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        let now = Arc::clone(&self.clock);
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let thread_id = required_uuid(&ctx, "id")?;
            let thread = store.thread_ref(thread_id).await?.ok_or_else(not_found)?;
            check_comment_permissions(store.as_ref(), profile_id, thread.file_id).await?;
            // `upsert-comment-thread-status!` defaults to `ct/in-future "1s"`
            // so comments created in the same second still count as read.
            store
                .touch_thread_status(profile_id, thread_id, now() + 1_000)
                .await?;
            Ok(CommandResult::empty())
        })
    }

    fn set_thread_resolved(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let thread_id = required_uuid(&ctx, "id")?;
            let resolved = match ctx.param("is-resolved") {
                Some(Value::Bool(resolved)) => *resolved,
                _ => return Err(params_validation()),
            };
            let thread = store.thread_ref(thread_id).await?.ok_or_else(not_found)?;
            check_comment_permissions(store.as_ref(), profile_id, thread.file_id).await?;
            store.set_thread_resolved(thread_id, resolved).await?;
            Ok(CommandResult::empty())
        })
    }

    fn create_comment(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        let files = Arc::clone(&self.files);
        let now = Arc::clone(&self.clock);
        let quotes = self.quotes.clone();
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let thread_id = required_uuid(&ctx, "thread-id")?;
            let content = required_content(&ctx)?;
            let mentions = mentions(&ctx);
            let thread = store.thread_ref(thread_id).await?.ok_or_else(not_found)?;
            check_comment_permissions(store.as_ref(), profile_id, thread.file_id).await?;
            check_file_quotes(
                store.as_ref(),
                quotes.as_ref(),
                profile_id,
                thread.file_id,
                &[QuoteTarget::CommentsPerFile],
            )
            .await?;

            let page_name = files.page_name(thread.file_id, thread.page_id).await?;
            let comment = store
                .create_comment(NewComment {
                    id: Uuid::new_v4(),
                    thread_id,
                    owner_id: profile_id,
                    page_name: page_name.as_deref(),
                    content: &content,
                    mentions: &mentions,
                    now_ms: now(),
                })
                .await?;
            // `(vary-meta comment assoc ::audit/props comment)`.
            let result = comment_map(&comment);
            Ok(CommandResult::ok(result.clone()).with_props(result))
        })
    }

    fn update_comment(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        let files = Arc::clone(&self.files);
        let now = Arc::clone(&self.clock);
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let comment_id = required_uuid(&ctx, "id")?;
            let content = required_content(&ctx)?;
            let mentions = mentions(&ctx);
            let comment = store.comment_ref(comment_id).await?.ok_or_else(not_found)?;
            check_comment_permissions(store.as_ref(), profile_id, comment.file_id).await?;
            let thread = store
                .thread_ref(comment.thread_id)
                .await?
                .ok_or_else(not_found)?;
            let page_name = files.page_name(comment.file_id, thread.page_id).await?;
            if !store
                .update_comment(
                    comment_id,
                    profile_id,
                    &content,
                    &mentions,
                    page_name.as_deref(),
                    now(),
                )
                .await?
            {
                return Err(not_allowed());
            }
            Ok(CommandResult::empty())
        })
    }

    fn delete_comment(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let comment_id = required_uuid(&ctx, "id")?;
            let comment = store.comment_ref(comment_id).await?.ok_or_else(not_found)?;
            check_comment_permissions(store.as_ref(), profile_id, comment.file_id).await?;
            if !store.delete_comment(comment_id, profile_id).await? {
                return Err(not_allowed());
            }
            Ok(CommandResult::empty())
        })
    }

    fn delete_thread(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let thread_id = required_uuid(&ctx, "id")?;
            let thread = store.thread_ref(thread_id).await?.ok_or_else(not_found)?;
            check_comment_permissions(store.as_ref(), profile_id, thread.file_id).await?;
            if !store.delete_thread(thread_id, profile_id).await? {
                return Err(not_allowed());
            }
            Ok(CommandResult::empty())
        })
    }

    fn update_thread_position(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        let now = Arc::clone(&self.clock);
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let thread_id = required_uuid(&ctx, "id")?;
            let frame_id = required_uuid(&ctx, "frame-id")?;
            let position = required_position(&ctx, "position")?;
            let thread = store.thread_ref(thread_id).await?.ok_or_else(not_found)?;
            check_comment_permissions(store.as_ref(), profile_id, thread.file_id).await?;
            store
                .update_thread_position(thread_id, position, frame_id, now())
                .await?;
            Ok(CommandResult::empty())
        })
    }

    fn update_thread_frame(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        let now = Arc::clone(&self.clock);
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let thread_id = required_uuid(&ctx, "id")?;
            let frame_id = required_uuid(&ctx, "frame-id")?;
            let thread = store.thread_ref(thread_id).await?.ok_or_else(not_found)?;
            check_comment_permissions(store.as_ref(), profile_id, thread.file_id).await?;
            store
                .update_thread_frame(thread_id, frame_id, now())
                .await?;
            Ok(CommandResult::empty())
        })
    }

    fn mark_threads_read(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        let now = Arc::clone(&self.clock);
        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let threads = ctx
                .param("threads")
                .map(uuid_vector)
                .ok_or_else(params_validation)?;
            store
                .mark_threads_read(profile_id, &threads, now() + 1_000)
                .await?;
            Ok(CommandResult::empty())
        })
    }
}

async fn check_comment_permissions(
    store: &dyn CommentStore,
    profile_id: Uuid,
    file_id: Uuid,
) -> Result<(), Cause> {
    match store.file_permissions(profile_id, file_id).await? {
        // Every relation row can read, and read implies comment.
        Some(_) => Ok(()),
        None => Err(not_found()),
    }
}

/// Run the file-scoped quotas `create-comment-thread` and `create-comment`
/// check, in the order the Clojure commands list them.
async fn check_file_quotes(
    store: &dyn CommentStore,
    quotes: Option<&Arc<QuoteChecker>>,
    profile_id: Uuid,
    file_id: Uuid,
    targets: &[QuoteTarget],
) -> Result<(), Cause> {
    let Some(quotes) = quotes else {
        return Ok(());
    };
    let scope = store.file_scope(file_id).await?.ok_or_else(not_found)?;
    let request = QuoteRequest::new(profile_id)
        .with_team(scope.team_id)
        .with_project(scope.project_id)
        .with_file(file_id);
    for target in targets {
        quotes.check(*target, &request).await?;
    }
    Ok(())
}

fn required_uuid(ctx: &CommandContext, name: &str) -> Result<Uuid, Cause> {
    ctx.param(name)
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)
}

fn required_position(ctx: &CommandContext, name: &str) -> Result<(f64, f64), Cause> {
    ctx.param(name)
        .and_then(point)
        .ok_or_else(params_validation)
}

fn point(value: &Value) -> Option<(f64, f64)> {
    let map = value.as_map()?;
    let x = number(map.get_kw("x")?)?;
    let y = number(map.get_kw("y")?)?;
    Some((x, y))
}

#[allow(
    clippy::cast_precision_loss,
    reason = "coordinates are small magnitudes"
)]
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(number) => Some(*number as f64),
        Value::Double(number) if number.is_finite() => Some(*number),
        _ => None,
    }
}

fn required_content(ctx: &CommandContext) -> Result<String, Cause> {
    let content = ctx
        .param("content")
        .and_then(Value::as_str)
        .ok_or_else(params_validation)?;
    if content.encode_utf16().count() > COMMENT_MAX_LENGTH {
        return Err(params_validation());
    }
    Ok(content.to_owned())
}

fn mentions(ctx: &CommandContext) -> Vec<Uuid> {
    match ctx.param("mentions") {
        Some(Value::Set(items)) => items
            .iter()
            .filter_map(Value::as_uuid)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

fn uuid_vector(value: &Value) -> Vec<Uuid> {
    match value {
        Value::List(items) | Value::Array(items) => {
            items.iter().filter_map(Value::as_uuid).collect()
        }
        Value::Set(items) => items.iter().filter_map(Value::as_uuid).collect(),
        _ => Vec::new(),
    }
}

fn not_allowed() -> Cause {
    cause("validation", "not-allowed", None)
}

fn thread_map(row: &CommentThreadRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("file-id"), Value::Uuid(row.file_id)),
        (Value::kw("owner-id"), Value::Uuid(row.owner_id)),
        (Value::kw("page-id"), Value::Uuid(row.page_id)),
        (
            Value::kw("page-name"),
            row.page_name.clone().map_or(Value::Nil, Value::str),
        ),
        (
            Value::kw("frame-id"),
            row.frame_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("seqn"), Value::Integer(i64::from(row.seqn))),
        (
            Value::kw("position"),
            Value::tagged(
                "point",
                Value::map([
                    (Value::kw("x"), Value::Double(row.position_x)),
                    (Value::kw("y"), Value::Double(row.position_y)),
                ]),
            ),
        ),
        (Value::kw("is-resolved"), Value::Bool(row.is_resolved)),
        (Value::kw("participants"), row.participants.clone()),
        (Value::kw("mentions"), uuid_set(&row.mentions)),
        (
            Value::kw("owner-fullname"),
            row.owner_fullname.clone().map_or(Value::Nil, Value::str),
        ),
        (
            Value::kw("owner-email"),
            row.owner_email.clone().map_or(Value::Nil, Value::str),
        ),
        (
            Value::kw("owner-photo-id"),
            row.owner_photo_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("team-id"), Value::Uuid(row.team_id)),
        (Value::kw("file-name"), Value::str(row.file_name.clone())),
        (Value::kw("project-id"), Value::Uuid(row.project_id)),
        (Value::kw("content"), Value::str(row.content.clone())),
        (
            Value::kw("count-comments"),
            Value::Integer(row.count_comments),
        ),
        (
            Value::kw("count-unread-comments"),
            Value::Integer(row.count_unread_comments),
        ),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
    ])
}

/// `create-comment-thread` returns the inserted row plus `comment-id`, not
/// the joined counts of the read queries.
fn created_thread_map(row: &CommentThreadRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("file-id"), Value::Uuid(row.file_id)),
        (Value::kw("owner-id"), Value::Uuid(row.owner_id)),
        (Value::kw("page-id"), Value::Uuid(row.page_id)),
        (
            Value::kw("page-name"),
            row.page_name.clone().map_or(Value::Nil, Value::str),
        ),
        (
            Value::kw("frame-id"),
            row.frame_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("seqn"), Value::Integer(i64::from(row.seqn))),
        (
            Value::kw("position"),
            Value::tagged(
                "point",
                Value::map([
                    (Value::kw("x"), Value::Double(row.position_x)),
                    (Value::kw("y"), Value::Double(row.position_y)),
                ]),
            ),
        ),
        (Value::kw("is-resolved"), Value::Bool(row.is_resolved)),
        (Value::kw("participants"), row.participants.clone()),
        (Value::kw("mentions"), uuid_set(&row.mentions)),
        (
            Value::kw("owner-fullname"),
            row.owner_fullname.clone().map_or(Value::Nil, Value::str),
        ),
        (
            Value::kw("owner-email"),
            row.owner_email.clone().map_or(Value::Nil, Value::str),
        ),
        (
            Value::kw("owner-photo-id"),
            row.owner_photo_id.map_or(Value::Nil, Value::Uuid),
        ),
        (
            Value::kw("comment-id"),
            row.comment_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
    ])
}

fn comment_map(row: &CommentRow) -> Value {
    let mut entries = vec![
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("thread-id"), Value::Uuid(row.thread_id)),
        (Value::kw("owner-id"), Value::Uuid(row.owner_id)),
        (
            Value::kw("owner-fullname"),
            row.owner_fullname.clone().map_or(Value::Nil, Value::str),
        ),
        (
            Value::kw("owner-email"),
            row.owner_email.clone().map_or(Value::Nil, Value::str),
        ),
        (
            Value::kw("owner-photo-id"),
            row.owner_photo_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("content"), Value::str(row.content.clone())),
        (Value::kw("mentions"), uuid_set(&row.mentions)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (Value::kw("modified-at"), Value::Instant(row.modified_at_ms)),
    ];
    if let Some(file_id) = row.file_id {
        entries.push((Value::kw("file-id"), Value::Uuid(file_id)));
    }
    Value::map(entries)
}

fn comment_user_map(row: &CommentUserRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("email"), Value::str(row.email.clone())),
        (Value::kw("name"), Value::str(row.name.clone())),
        (Value::kw("fullname"), Value::str(row.fullname.clone())),
        (
            Value::kw("photo-id"),
            row.photo_id.map_or(Value::Nil, Value::Uuid),
        ),
        (Value::kw("is-active"), Value::Bool(row.is_active)),
    ])
}

fn uuid_set(ids: &[Uuid]) -> Value {
    Value::Set(ids.iter().copied().map(Value::Uuid).collect())
}

fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_accept_integers_and_finite_doubles() {
        let value = Value::map([
            (Value::kw("x"), Value::Integer(10)),
            (Value::kw("y"), Value::Double(2.5)),
        ]);
        assert_eq!(point(&value), Some((10.0, 2.5)));
    }

    #[test]
    fn points_reject_missing_or_non_finite_axes() {
        assert_eq!(
            point(&Value::map([(Value::kw("x"), Value::Integer(1))])),
            None
        );
        assert_eq!(
            point(&Value::map([
                (Value::kw("x"), Value::Double(f64::NAN)),
                (Value::kw("y"), Value::Double(0.0)),
            ])),
            None
        );
    }

    #[test]
    fn mention_sets_keep_every_uuid() {
        let a = Uuid::from_u128(2);
        let b = Uuid::from_u128(1);
        let value = Value::Set([Value::Uuid(a), Value::Uuid(b)].into_iter().collect());
        let ids = uuid_vector(&value);
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&a));
        assert!(ids.contains(&b));
    }

    #[test]
    fn page_name_reads_the_pages_index_by_uuid() {
        let page = Uuid::from_u128(7);
        let data = Value::map([(
            Value::kw("pages-index"),
            Value::map([(
                Value::Uuid(page),
                Value::map([(Value::kw("name"), Value::str("Page 1"))]),
            )]),
        )]);
        assert_eq!(page_name(&data, page), Some("Page 1".to_owned()));
        assert_eq!(page_name(&data, Uuid::from_u128(8)), None);
        assert_eq!(page_name(&Value::Nil, page), None);
    }
}
