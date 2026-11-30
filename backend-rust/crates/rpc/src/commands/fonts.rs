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
//! Out of scope: `create-font-variant` (chunked upload plus media
//! processing), `download-font-family` (a zip of every variant) and the
//! audit/webhook events.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::dashboard::FontVariantRow;
use super::projects::RoleFlags;
use super::{authentication_required, cause, not_found, params_validation};

/// `types.font/schema:font-family`: `::sm/text {:max 250}` plus the
/// `[\p{L}\d _.-]+` full match.
pub const FONT_FAMILY_MAX: usize = 250;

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
}

/// Content-type lookups for stored font files. The server implements this
/// over the storage service; errors stay strings like the other media ports.
#[async_trait]
pub trait FontAssetStore: Send + Sync {
    async fn font_content_type(&self, id: Uuid) -> Result<Option<String>, String>;
}

/// Registers the M100 writes and the M101 download.
pub struct FontCommands {
    store: Arc<dyn FontStore>,
    assets: Option<Arc<dyn FontAssetStore>>,
    public_uri: String,
    /// `deletion-delay` in milliseconds.
    pub deletion_delay_ms: i64,
    clock: Clock,
}

impl FontCommands {
    #[must_use]
    pub fn new(store: Arc<dyn FontStore>, deletion_delay: Duration) -> Self {
        Self {
            store,
            assets: None,
            public_uri: String::new(),
            deletion_delay_ms: i64::try_from(deletion_delay.as_millis()).unwrap_or(i64::MAX),
            clock: Arc::new(system_now_ms),
        }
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
        registry.register(
            Command::new("delete-font", move |ctx| {
                delete_font(
                    Arc::clone(&store),
                    Arc::clone(&clock),
                    deletion_delay_ms,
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
        registry.register(
            Command::new("delete-font-variant", move |ctx| {
                delete_font_variant(
                    Arc::clone(&store),
                    Arc::clone(&clock),
                    deletion_delay_ms,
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
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let font_id = required_uuid(&ctx, "id")?;
        check_edition(store.as_ref(), profile_id, team_id).await?;
        let deleted_at_ms = clock().saturating_add(deletion_delay_ms);
        if !store.delete_font(team_id, font_id, deleted_at_ms).await? {
            return Err(not_found());
        }
        Ok(CommandResult::empty())
    })
}

fn delete_font_variant(
    store: Arc<dyn FontStore>,
    clock: Clock,
    deletion_delay_ms: i64,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let variant_id = required_uuid(&ctx, "id")?;
        check_edition(store.as_ref(), profile_id, team_id).await?;
        let deleted_at_ms = clock().saturating_add(deletion_delay_ms);
        if !store
            .delete_font_variant(team_id, variant_id, deleted_at_ms)
            .await?
        {
            return Err(not_found());
        }
        Ok(CommandResult::empty())
    })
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
