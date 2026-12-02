//! Team font metadata writes and the single-variant download (M100, M101).
//!
//! Ports `update-font`, `delete-font` and `delete-font-variant` from
//! `app.rpc.commands.fonts`. Every command requires team edition rights and
//! answers `not-found/object-not-found` when the profile is not a member of
//! the team or lacks edition.
//!
//! `update-font` renames every `team_font_variant` row of
//! `(font-id, team-id)` and answers `nil`, even when no row matched. The
//! Clojure `db/update!` helper does not filter `deleted_at`, so soft-deleted
//! variants of the family are renamed too.
//!
//! Both delete commands stamp `deleted_at = now + deletion-delay`. Like
//! `delete-project`, the subscription-based tiers are not ported; the
//! configured delay is the fallback branch of
//! `app.features.logical-deletion/get-deletion-delay`.
//!
//! `download-font` picks the best stored format of one live variant (TTF,
//! OTF, WOFF2, then WOFF), reads its content type and answers the
//! `{id, uri, name}` map the fonts page downloads from.
//!
//! `download-font-family` packs every live variant of one font id into a
//! stored-method ZIP, saves it in the `tempfile` bucket for 30 minutes and
//! answers the same `{id, uri, name}` shape.
//!
//! `create-font-variant` assembles the chunked-upload sessions named in
//! `uploads`, checks each media type and size, stores the assets in the
//! `team-font-variant` bucket and inserts one row. The Clojure media
//! worker that converts missing formats is not ported, so only the formats
//! the client uploaded are stored; an upload without any font format is
//! rejected with `invalid-font-upload`.
//!
//! Out of scope: the audit/webhook events and the font-variant quota.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::climit::command_limits;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::quotes::{QuoteChecker, QuoteRequest, QuoteTarget};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::dashboard::{font_variant_map, FontVariantRow};
use super::files::UploadSessionChunks;
use super::projects::RoleFlags;
use super::zipfile::store_zip;
use super::{authentication_required, cause, not_found, params_validation};

/// `ct/in-future {:minutes 30}` of the temporary family archive.
pub const FONT_ZIP_TTL_MS: i64 = 30 * 60 * 1000;

/// `types.font/schema:font-family`: `::sm/text {:max 250}` plus the
/// `[\p{L}\d _.-]+` full match.
pub const FONT_FAMILY_MAX: usize = 250;

/// `app.common.media/font-types`.
pub const FONT_TYPES: [&str; 4] = ["font/otf", "font/ttf", "font/woff", "font/woff2"];

/// `valid-weight` of `app.rpc.commands.fonts`.
pub const FONT_WEIGHTS: [i16; 10] = [100, 200, 300, 400, 500, 600, 700, 800, 900, 950];

/// One `team_font_variant` row to insert.
#[derive(Debug, Clone)]
pub struct NewFontVariant {
    pub id: Uuid,
    pub team_id: Uuid,
    pub font_id: Uuid,
    pub font_family: String,
    pub font_weight: i16,
    pub font_style: String,
    pub variant_name: Option<String>,
    pub otf_file_id: Option<Uuid>,
    pub ttf_file_id: Option<Uuid>,
    pub woff1_file_id: Option<Uuid>,
    pub woff2_file_id: Option<Uuid>,
    pub created_at_ms: i64,
}

/// Persistence of the three font metadata writes. Each method owns its
/// transaction.
#[async_trait]
pub trait FontStore: Send + Sync {
    /// `sql:team-permissions`: flags of one live team, `None` when the
    /// profile is not a member.
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause>;

    /// `teams/get-team`'s owner-derived `:subscription`, used by
    /// `ldel/get-deletion-delay`. The default keeps fakes simple: no plan
    /// information means the global `deletion-delay`.
    async fn team_subscription(
        &self,
        _team_id: Uuid,
    ) -> Result<Option<crate::logical_deletion::TeamSubscription>, Cause> {
        Ok(None)
    }

    /// Rename every variant row of `(team_id, font_id)`. Returns the number
    /// of rows the update touched.
    async fn rename_font_family(
        &self,
        team_id: Uuid,
        font_id: Uuid,
        name: &str,
    ) -> Result<u64, Cause>;

    /// Lock the live variants of `(team_id, font_id)` and soft delete them.
    /// Returns `false` when the font has no live variant.
    async fn delete_font(
        &self,
        team_id: Uuid,
        font_id: Uuid,
        deleted_at_ms: i64,
    ) -> Result<bool, Cause>;

    /// Lock one live variant of the team and soft delete it. Returns `false`
    /// when the row is missing or already deleted.
    async fn delete_font_variant(
        &self,
        team_id: Uuid,
        variant_id: Uuid,
        deleted_at_ms: i64,
    ) -> Result<bool, Cause>;

    /// `db/get :team-font-variant {:id id}`: one live variant, `None` when
    /// the row is missing or soft deleted.
    async fn font_variant(&self, id: Uuid) -> Result<Option<FontVariantRow>, Cause>;

    /// Live variants of one font id across teams, like the Clojure
    /// `db/query :team-font-variant {:font-id font-id :deleted-at nil}`.
    async fn font_family(&self, font_id: Uuid) -> Result<Vec<FontVariantRow>, Cause>;

    /// Chunk list of one upload session owned by the profile.
    async fn upload_session_chunks(
        &self,
        session_id: Uuid,
        profile_id: Uuid,
    ) -> Result<UploadSessionChunks, Cause>;

    /// `db/get* :team-font-variant {:font-id font-id}`: the team of any row
    /// of the font, soft-deleted rows included.
    async fn font_variant_team(&self, font_id: Uuid) -> Result<Option<Uuid>, Cause>;

    /// Insert one variant row and answer it.
    async fn insert_font_variant(&self, variant: NewFontVariant) -> Result<FontVariantRow, Cause>;
}

/// Content-type lookups for stored font files. The server implements this
/// over the storage service; errors stay strings like the other media ports.
#[async_trait]
pub trait FontAssetStore: Send + Sync {
    async fn font_content_type(&self, id: Uuid) -> Result<Option<String>, String>;

    async fn font_data(&self, id: Uuid) -> Result<Option<Vec<u8>>, String>;

    /// Store a temporary archive and return its object id.
    async fn put_temp_zip(
        &self,
        data: Vec<u8>,
        touched_at_ms: i64,
        profile_id: Uuid,
    ) -> Result<Uuid, String>;

    /// Store one font asset in the `team-font-variant` bucket.
    async fn put_font_asset(
        &self,
        data: Vec<u8>,
        content_type: &str,
        profile_id: Uuid,
    ) -> Result<Uuid, String>;

    /// Read one chunked-upload chunk object.
    async fn read_upload_chunk(&self, id: Uuid) -> Result<Option<Vec<u8>>, String>;
}

/// Registers the M100 writes and the M101 download.
pub struct FontCommands {
    store: Arc<dyn FontStore>,
    assets: Option<Arc<dyn FontAssetStore>>,
    public_uri: String,
    /// `deletion-delay` in milliseconds.
    pub deletion_delay_ms: i64,
    /// `font-max-file-size` in bytes.
    pub font_max_file_size: usize,
    clock: Clock,
    quotes: Option<Arc<QuoteChecker>>,
    /// Use the team's plan for `delete-font` and `delete-font-variant`
    /// retention when the `subscriptions` flag is on.
    subscriptions: bool,
}

impl FontCommands {
    #[must_use]
    pub fn new(store: Arc<dyn FontStore>, deletion_delay: Duration) -> Self {
        Self {
            store,
            assets: None,
            public_uri: String::new(),
            deletion_delay_ms: i64::try_from(deletion_delay.as_millis()).unwrap_or(i64::MAX),
            font_max_file_size: 30 * 1024 * 1024,
            clock: Arc::new(system_now_ms),
            quotes: None,
            subscriptions: false,
        }
    }

    /// Wire the `font-variants-per-team` check into `create-font-variant`.
    #[must_use]
    pub fn with_quotes(mut self, quotes: Option<Arc<QuoteChecker>>) -> Self {
        self.quotes = quotes;
        self
    }

    /// Query the team's plan for font retention when the `subscriptions`
    /// flag is on.
    #[must_use]
    pub fn with_subscriptions(mut self, subscriptions: bool) -> Self {
        self.subscriptions = subscriptions;
        self
    }

    /// Override `font-max-file-size`.
    #[must_use]
    pub fn with_font_max_file_size(mut self, size: usize) -> Self {
        self.font_max_file_size = size;
        self
    }

    /// Wire the storage reader `download-font` needs.
    #[must_use]
    pub fn with_assets(mut self, assets: Arc<dyn FontAssetStore>) -> Self {
        self.assets = Some(assets);
        self
    }

    /// Base URL used to build `{public-uri}/assets/by-id/{id}`.
    #[must_use]
    pub fn with_public_uri(mut self, public_uri: &str) -> Self {
        public_uri
            .trim_end_matches('/')
            .clone_into(&mut self.public_uri);
        self
    }

    /// Freeze the handler clock. Tests use it; production keeps the wall
    /// clock.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one flat list keeps the command names and params together"
    )]
    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("update-font", move |ctx| {
                update_font(Arc::clone(&store), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::required("name", ParamKind::Str),
            ])),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        let deletion_delay_ms = self.deletion_delay_ms;
        let subscriptions = self.subscriptions;
        registry.register(
            Command::new("delete-font", move |ctx| {
                delete_font(
                    Arc::clone(&store),
                    Arc::clone(&clock),
                    deletion_delay_ms,
                    subscriptions,
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("id", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        let deletion_delay_ms = self.deletion_delay_ms;
        let subscriptions = self.subscriptions;
        registry.register(
            Command::new("delete-font-variant", move |ctx| {
                delete_font_variant(
                    Arc::clone(&store),
                    Arc::clone(&clock),
                    deletion_delay_ms,
                    subscriptions,
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("id", ParamKind::Uuid),
            ])),
        );

        let store = Arc::clone(&self.store);
        let assets = self.assets.clone();
        let public_uri = self.public_uri.clone();
        registry.register(
            Command::new("download-font", move |ctx| {
                download_font(Arc::clone(&store), assets.clone(), public_uri.clone(), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let assets = self.assets.clone();
        let public_uri = self.public_uri.clone();
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("download-font-family", move |ctx| {
                download_font_family(
                    Arc::clone(&store),
                    assets.clone(),
                    public_uri.clone(),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([ParamSpec::required(
                "font-id",
                ParamKind::Uuid,
            )])),
        );

        let store = Arc::clone(&self.store);
        let assets = self.assets.clone();
        let clock = Arc::clone(&self.clock);
        let font_max_file_size = self.font_max_file_size;
        let quotes = self.quotes.clone();
        registry.register(
            Command::new("create-font-variant", move |ctx| {
                create_font_variant(
                    Arc::clone(&store),
                    assets.clone(),
                    Arc::clone(&clock),
                    font_max_file_size,
                    quotes.clone(),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("font-id", ParamKind::Uuid),
                ParamSpec::required("font-family", ParamKind::Str),
                ParamSpec::required("font-weight", ParamKind::Int),
                ParamSpec::required("font-style", ParamKind::Str),
                ParamSpec::required("uploads", ParamKind::Any),
                ParamSpec::optional("variant-name", ParamKind::Str),
            ]))
            .climits(command_limits("create-font-variant")),
        );
    }
}

/// `types.font/schema:font-family`, measured in UTF-16 code units like the
/// Clojure `count` on a JVM string.
#[must_use]
pub fn valid_font_family(name: &str) -> bool {
    let size: usize = name.chars().map(char::len_utf16).sum();
    if size == 0 || size > FONT_FAMILY_MAX || name.chars().all(char::is_whitespace) {
        return false;
    }
    name.chars()
        .all(|c| c.is_alphabetic() || c.is_ascii_digit() || matches!(c, ' ' | '_' | '.' | '-'))
}

fn update_font(store: Arc<dyn FontStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let font_id = required_uuid(&ctx, "id")?;
        let name = ctx
            .param("name")
            .and_then(Value::as_str)
            .ok_or_else(params_validation)?;
        if !valid_font_family(name) {
            return Err(params_validation());
        }
        check_edition(store.as_ref(), profile_id, team_id).await?;
        store.rename_font_family(team_id, font_id, name).await?;
        Ok(CommandResult::empty())
    })
}

fn delete_font(
    store: Arc<dyn FontStore>,
    clock: Clock,
    deletion_delay_ms: i64,
    subscriptions: bool,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let font_id = required_uuid(&ctx, "id")?;
        check_edition(store.as_ref(), profile_id, team_id).await?;
        let family = store.font_family(font_id).await?;
        let delay_ms =
            font_delay(store.as_ref(), team_id, deletion_delay_ms, subscriptions).await?;
        let deleted_at_ms = clock().saturating_add(delay_ms);
        if !store.delete_font(team_id, font_id, deleted_at_ms).await? {
            return Err(not_found());
        }
        Ok(CommandResult::empty().with_props(Value::map([
            (Value::kw("id"), Value::Uuid(font_id)),
            (Value::kw("team-id"), Value::Uuid(team_id)),
            (
                Value::kw("name"),
                family
                    .last()
                    .map_or(Value::Nil, |row| Value::str(row.font_family.clone())),
            ),
            (Value::kw("profile-id"), Value::Uuid(profile_id)),
        ])))
    })
}

fn delete_font_variant(
    store: Arc<dyn FontStore>,
    clock: Clock,
    deletion_delay_ms: i64,
    subscriptions: bool,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let variant_id = required_uuid(&ctx, "id")?;
        check_edition(store.as_ref(), profile_id, team_id).await?;
        let Some(variant) = store.font_variant(variant_id).await? else {
            return Err(not_found());
        };
        let delay_ms =
            font_delay(store.as_ref(), team_id, deletion_delay_ms, subscriptions).await?;
        let deleted_at_ms = clock().saturating_add(delay_ms);
        if !store
            .delete_font_variant(team_id, variant_id, deleted_at_ms)
            .await?
        {
            return Err(not_found());
        }
        Ok(CommandResult::empty().with_props(Value::map([
            (Value::kw("font-family"), Value::str(variant.font_family)),
            (Value::kw("font-id"), Value::Uuid(variant.font_id)),
        ])))
    })
}

async fn font_delay(
    store: &dyn FontStore,
    team_id: Uuid,
    deletion_delay_ms: i64,
    subscriptions: bool,
) -> Result<i64, Cause> {
    if !subscriptions {
        return Ok(deletion_delay_ms);
    }
    match store.team_subscription(team_id).await? {
        Some(subscription) => Ok(crate::logical_deletion::deletion_delay_ms(
            deletion_delay_ms,
            Some(&subscription),
        )),
        None => Ok(deletion_delay_ms),
    }
}

fn download_font(
    store: Arc<dyn FontStore>,
    assets: Option<Arc<dyn FontAssetStore>>,
    public_uri: String,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let id = required_uuid(&ctx, "id")?;
        let Some(variant) = store.font_variant(id).await? else {
            return Err(not_found());
        };
        if store
            .team_permissions(profile_id, variant.team_id)
            .await?
            .is_none()
        {
            return Err(not_found());
        }
        let Some(media_id) = variant
            .ttf_file_id
            .or(variant.otf_file_id)
            .or(variant.woff2_file_id)
            .or(variant.woff1_file_id)
        else {
            return Err(not_found());
        };
        let Some(assets) = assets else {
            return Err(cause(
                "restriction",
                "media-storage-unsupported",
                Some("font storage is not configured"),
            ));
        };
        let Some(content_type) = assets.font_content_type(media_id).await.map_err(|error| {
            cause(
                "internal",
                "media-storage-read-failed",
                Some(&format!("unable to read the stored font: {error}")),
            )
        })?
        else {
            return Err(not_found());
        };
        let name = variant_filename(&variant, &content_type);
        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(media_id)),
            (
                Value::kw("uri"),
                Value::str(format!("{public_uri}/assets/by-id/{media_id}")),
            ),
            (Value::kw("name"), Value::str(name)),
        ])))
    })
}

/// `make-variant-filename`: family, weight, an optional style suffix and the
/// extension of the stored media type.
#[must_use]
pub fn variant_filename(variant: &FontVariantRow, content_type: &str) -> String {
    let style = if variant.font_style == "normal" {
        ""
    } else {
        variant.font_style.as_str()
    };
    format!(
        "{}-{}{}{}",
        variant.font_family,
        variant.font_weight,
        if style.is_empty() {
            String::new()
        } else {
            format!("-{style}")
        },
        extension_for_mtype(content_type)
    )
}

fn download_font_family(
    store: Arc<dyn FontStore>,
    assets: Option<Arc<dyn FontAssetStore>>,
    public_uri: String,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let font_id = required_uuid(&ctx, "font-id")?;
        let variants = store.font_family(font_id).await?;
        let Some(first) = variants.first() else {
            return Err(not_found());
        };
        if store
            .team_permissions(profile_id, first.team_id)
            .await?
            .is_none()
        {
            return Err(not_found());
        }
        let Some(assets) = assets else {
            return Err(cause(
                "restriction",
                "media-storage-unsupported",
                Some("font storage is not configured"),
            ));
        };

        let mut entries = Vec::with_capacity(variants.len());
        for variant in &variants {
            let Some(media_id) = variant
                .ttf_file_id
                .or(variant.otf_file_id)
                .or(variant.woff2_file_id)
                .or(variant.woff1_file_id)
            else {
                return Err(not_found());
            };
            let Some(content_type) = assets
                .font_content_type(media_id)
                .await
                .map_err(|error| asset_error("unable to read the stored font", &error))?
            else {
                return Err(not_found());
            };
            let Some(data) = assets
                .font_data(media_id)
                .await
                .map_err(|error| asset_error("unable to read the stored font", &error))?
            else {
                return Err(not_found());
            };
            entries.push((variant_filename(variant, &content_type), data));
        }

        let archive = store_zip(&entries).map_err(|error| {
            cause(
                "internal",
                "font-archive-failed",
                Some(&format!("unable to build the font archive: {error}")),
            )
        })?;
        let touched_at_ms = clock().saturating_add(FONT_ZIP_TTL_MS);
        let id = assets
            .put_temp_zip(archive, touched_at_ms, profile_id)
            .await
            .map_err(|error| asset_error("unable to store the font archive", &error))?;
        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(id)),
            (
                Value::kw("uri"),
                Value::str(format!("{public_uri}/assets/by-id/{id}")),
            ),
            (
                Value::kw("name"),
                Value::str(format!("{}.zip", first.font_family)),
            ),
        ])))
    })
}

fn asset_error(hint: &str, error: &str) -> Cause {
    cause(
        "internal",
        "media-storage-read-failed",
        Some(&format!("{hint}: {error}")),
    )
}

/// `::create-font-variant`: assemble the upload sessions, store the font
/// assets and insert the variant row.
fn create_font_variant(
    store: Arc<dyn FontStore>,
    assets: Option<Arc<dyn FontAssetStore>>,
    clock: Clock,
    font_max_file_size: usize,
    quotes: Option<Arc<QuoteChecker>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let params = FontVariantParams::parse(&ctx)?;

        check_edition(store.as_ref(), profile_id, params.team_id).await?;
        if let Some(owner) = store.font_variant_team(params.font_id).await? {
            if owner != params.team_id {
                return Err(not_found());
            }
        }
        if let Some(quotes) = quotes {
            quotes
                .check(
                    QuoteTarget::FontVariantsPerTeam,
                    &QuoteRequest::new(profile_id).with_team(params.team_id),
                )
                .await?;
        }
        let Some(assets) = assets else {
            return Err(cause(
                "restriction",
                "media-storage-unsupported",
                Some("font storage is not configured"),
            ));
        };

        let mut font_files = FontFiles::default();
        for (mtype, session_id) in &params.uploads {
            let mtype = mtype.as_str();
            if !FONT_TYPES.contains(&mtype) {
                return Err(cause(
                    "validation",
                    "media-type-not-allowed",
                    Some("Seems like you are uploading an invalid media object"),
                ));
            }
            let chunks = font_session_chunks(store.as_ref(), *session_id, profile_id).await?;
            let bytes = read_font_chunks(assets.as_ref(), chunks).await?;
            if bytes.len() > font_max_file_size {
                return Err(cause(
                    "restriction",
                    "font-max-file-size-reached",
                    Some(&format!(
                        "the uploaded font size {} is greater than the maximum {}",
                        bytes.len(),
                        font_max_file_size
                    )),
                ));
            }
            let object_id = assets
                .put_font_asset(bytes, mtype, profile_id)
                .await
                .map_err(|error| asset_error("the font asset could not be stored", &error))?;
            font_files.set(mtype, object_id);
        }
        if font_files.is_empty() {
            return Err(cause(
                "validation",
                "invalid-font-upload",
                Some("invalid font upload, unable to generate missing font assets"),
            ));
        }

        let row = store
            .insert_font_variant(NewFontVariant {
                id: Uuid::new_v4(),
                team_id: params.team_id,
                font_id: params.font_id,
                font_family: params.font_family.clone(),
                font_weight: params.font_weight,
                font_style: params.font_style.clone(),
                variant_name: params.variant_name.clone(),
                otf_file_id: font_files.otf,
                ttf_file_id: font_files.ttf,
                woff1_file_id: font_files.woff1,
                woff2_file_id: font_files.woff2,
                created_at_ms: clock(),
            })
            .await?;
        Ok(CommandResult::ok(font_variant_map(&row)))
    })
}

/// Decoded and validated `create-font-variant` parameters.
struct FontVariantParams {
    team_id: Uuid,
    font_id: Uuid,
    font_family: String,
    font_weight: i16,
    font_style: String,
    variant_name: Option<String>,
    uploads: Vec<(String, Uuid)>,
}

impl FontVariantParams {
    fn parse(ctx: &CommandContext) -> Result<Self, Cause> {
        let team_id = required_uuid(ctx, "team-id")?;
        let font_id = required_uuid(ctx, "font-id")?;
        let Some(Value::Str(font_family)) = ctx.param("font-family") else {
            return Err(params_validation());
        };
        if !valid_font_family(font_family) {
            return Err(params_validation());
        }
        let Some(Value::Integer(weight)) = ctx.param("font-weight") else {
            return Err(params_validation());
        };
        let Ok(font_weight) = i16::try_from(*weight) else {
            return Err(params_validation());
        };
        if !FONT_WEIGHTS.contains(&font_weight) {
            return Err(params_validation());
        }
        let Some(Value::Str(font_style)) = ctx.param("font-style") else {
            return Err(params_validation());
        };
        if !matches!(font_style.as_str(), "normal" | "italic") {
            return Err(params_validation());
        }
        let Some(Value::Map(map)) = ctx.param("uploads") else {
            return Err(params_validation());
        };
        let mut uploads = Vec::with_capacity(map.len());
        for (mtype, session) in map.iter() {
            let mtype = mtype.as_str().ok_or_else(params_validation)?;
            let session = session.as_uuid().ok_or_else(params_validation)?;
            uploads.push((mtype.to_owned(), session));
        }
        uploads.sort_by(|(a, _), (b, _)| a.cmp(b));
        let variant_name = match ctx.param("variant-name") {
            None => None,
            Some(Value::Str(name)) => Some(name.clone()),
            Some(_) => return Err(params_validation()),
        };
        Ok(Self {
            team_id,
            font_id,
            font_family: font_family.clone(),
            font_weight,
            font_style: font_style.clone(),
            variant_name,
            uploads,
        })
    }
}

#[derive(Default)]
struct FontFiles {
    otf: Option<Uuid>,
    ttf: Option<Uuid>,
    woff1: Option<Uuid>,
    woff2: Option<Uuid>,
}

impl FontFiles {
    fn set(&mut self, mtype: &str, id: Uuid) {
        match mtype {
            "font/otf" => self.otf = Some(id),
            "font/ttf" => self.ttf = Some(id),
            "font/woff" => self.woff1 = Some(id),
            "font/woff2" => self.woff2 = Some(id),
            _ => {}
        }
    }

    fn is_empty(&self) -> bool {
        self.otf.is_none() && self.ttf.is_none() && self.woff1.is_none() && self.woff2.is_none()
    }
}

async fn read_font_chunks(
    assets: &dyn FontAssetStore,
    chunks: Vec<(Uuid, i64)>,
) -> Result<Vec<u8>, Cause> {
    let mut bytes = Vec::new();
    for (object_id, _size) in chunks {
        let chunk = assets
            .read_upload_chunk(object_id)
            .await
            .map_err(|error| asset_error("the chunk could not be read", &error))?;
        let Some(chunk) = chunk else {
            return Err(cause(
                "internal",
                "media-read-failed",
                Some("the chunk could not be read"),
            ));
        };
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Same mapping as `assemble-file-media-object`: missing sessions are
/// `not-found` and an incomplete chunk set is `validation/missing-chunks`.
async fn font_session_chunks(
    store: &dyn FontStore,
    session_id: Uuid,
    profile_id: Uuid,
) -> Result<Vec<(Uuid, i64)>, Cause> {
    match store.upload_session_chunks(session_id, profile_id).await? {
        UploadSessionChunks::Ready { chunks, .. } => Ok(chunks),
        UploadSessionChunks::NotFound => Err(cause(
            "not-found",
            "object-not-found",
            Some("upload session not found"),
        )),
        UploadSessionChunks::Consumed => Err(cause(
            "not-found",
            "object-not-found",
            Some("upload session already consumed"),
        )),
        UploadSessionChunks::MissingChunks { expected, found } => Err(cause(
            "validation",
            "missing-chunks",
            Some(&format!(
                "number of stored chunks does not match expected total: expected {expected}, found {found}"
            )),
        )),
    }
}

/// `cm/mtype->extension`; unknown media types add nothing, like the `nil`
/// branch of the Clojure `case`.
#[must_use]
pub fn extension_for_mtype(mtype: &str) -> &'static str {
    match mtype {
        "image/apng" => ".apng",
        "image/avif" => ".avif",
        "image/gif" => ".gif",
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/svg+xml" => ".svg",
        "image/webp" => ".webp",
        "application/zip" => ".zip",
        "application/penpot" => ".penpot",
        "application/pdf" => ".pdf",
        "text/plain" => ".txt",
        "font/woff" => ".woff",
        "font/woff2" => ".woff2",
        "font/ttf" => ".ttf",
        "font/otf" => ".otf",
        "application/octet-stream" => ".bin",
        _ => "",
    }
}

async fn check_edition(
    store: &dyn FontStore,
    profile_id: Uuid,
    team_id: Uuid,
) -> Result<(), Cause> {
    match store.team_permissions(profile_id, team_id).await? {
        Some(flags) if flags.edits() => Ok(()),
        Some(_) | None => Err(not_found()),
    }
}

fn required_uuid(ctx: &CommandContext, name: &str) -> Result<Uuid, Cause> {
    ctx.param(name)
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)
}

fn system_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::{valid_font_family, FONT_FAMILY_MAX};

    #[test]
    fn font_family_accepts_letters_digits_and_the_private_set() {
        assert!(valid_font_family("Source Sans 3"));
        assert!(valid_font_family("Noto_Sans.2-beta"));
    }

    #[test]
    fn font_family_rejects_empty_blank_and_foreign_characters() {
        assert!(!valid_font_family(""));
        assert!(!valid_font_family("   "));
        assert!(!valid_font_family("Bad/Name"));
        assert!(!valid_font_family("Comic\u{0}"));
    }

    #[test]
    fn font_family_limit_counts_utf16_units() {
        let ok: String = "a".repeat(FONT_FAMILY_MAX);
        assert!(valid_font_family(&ok));
        let over: String = "a".repeat(FONT_FAMILY_MAX + 1);
        assert!(!valid_font_family(&over));
        // Each astral letter is two UTF-16 units, so 125 of them are 250.
        let astral: String = "\u{10400}".repeat(125);
        assert!(valid_font_family(&astral));
        assert!(!valid_font_family(&"\u{10400}".repeat(126)));
    }

    #[test]
    fn font_extensions_follow_the_shared_media_table() {
        assert_eq!(super::extension_for_mtype("font/ttf"), ".ttf");
        assert_eq!(super::extension_for_mtype("font/woff2"), ".woff2");
        assert_eq!(
            super::extension_for_mtype("application/octet-stream"),
            ".bin"
        );
        assert_eq!(super::extension_for_mtype("font/unknown"), "");
    }
}
