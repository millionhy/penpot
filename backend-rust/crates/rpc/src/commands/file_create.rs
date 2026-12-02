//! `create-file` (M90).
//!
//! Ports `app.rpc.commands.files-create`. The command validates project
//! edition rights, merges the team and client features, builds the default
//! page data and lets the store insert the file, its main `file_data` blob
//! and the owner relation in one transaction.
//!
//! The PG store merges the new features into the team row under a lock.
//! The generic audit and webhook stages record the command; this module only
//! adds the `{:team-id ...}` result props the reference attaches with
//! `vary-meta`. The `files-per-project` quote runs when
//! [`CreateFileCommands`] is given a checker.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use config::{FRONTEND_ONLY_FEATURES, NO_MIGRATION_FEATURES};
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::commands::files::check_client_features;
use crate::commands::projects::ProjectStore;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::quotes::{QuoteChecker, QuoteRequest, QuoteTarget};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::{authentication_required, not_found, params_validation};

/// `schema:create-file` name bound.
pub const FILE_NAME_MAX: usize = 250;

/// `app.common.files.defaults/version`.
pub const FILE_VERSION: i64 = 67;

/// `app.common.files.migrations/available-migrations`.
pub const AVAILABLE_MIGRATIONS: &[&str] = &[
    "legacy-2",
    "legacy-3",
    "legacy-5",
    "legacy-6",
    "legacy-7",
    "legacy-8",
    "legacy-9",
    "legacy-10",
    "legacy-11",
    "legacy-12",
    "legacy-13",
    "legacy-14",
    "legacy-16",
    "legacy-17",
    "legacy-18",
    "legacy-19",
    "legacy-25",
    "legacy-26",
    "legacy-27",
    "legacy-28",
    "legacy-29",
    "legacy-31",
    "legacy-32",
    "legacy-33",
    "legacy-34",
    "legacy-36",
    "legacy-37",
    "legacy-38",
    "legacy-39",
    "legacy-40",
    "legacy-41",
    "legacy-42",
    "legacy-43",
    "legacy-44",
    "legacy-45",
    "legacy-46",
    "legacy-47",
    "legacy-48",
    "legacy-49",
    "legacy-50",
    "legacy-51",
    "legacy-52",
    "legacy-53",
    "legacy-54",
    "legacy-55",
    "legacy-56",
    "legacy-57",
    "legacy-59",
    "legacy-62",
    "legacy-65",
    "legacy-66",
    "legacy-67",
    "0001-remove-tokens-from-groups",
    "0002-normalize-bool-content-v2",
    "0002-clean-shape-interactions",
    "0003-fix-root-shape",
    "0003-convert-path-content-v2",
    "0005-deprecate-image-type",
    "0006-fix-old-texts-fills",
    "0008-fix-library-colors-v4",
    "0009-clean-library-colors",
    "0009-add-partial-text-touched-flags",
    "0010-fix-swap-slots-pointing-non-existent-shapes",
    "0011-fix-invalid-text-touched-flags",
    "0012-fix-position-data",
    "0013-fix-component-path",
    "0013-clear-invalid-strokes-and-fills",
    "0014-fix-tokens-lib-duplicate-ids",
    "0014-clear-components-nil-objects",
    "0015-fix-text-attrs-blank-strings",
    "0015-clean-shadow-color",
    "0016-copy-fills-from-position-data-to-text-node",
    "0017-fix-layout-flex-dir",
    "0018-remove-unneeded-objects-from-components",
    "0019-fix-missing-swap-slots",
    "0020-sync-component-id-with-near-main",
    "0021-fix-shape-svg-attrs",
    "0022-normalize-component-root-and-resync",
    "0023-repair-token-themes-with-inexistent-sets",
    "0024b-fix-stroke-cap-placement",
    "0025-repair-empty-text-content",
    "0026-fix-svg-raw-shapes-uuids",
    "0027-separate-tokens-status",
    "0028-normalize-constrained-values",
    "0029-move-background-blur-out-of-blur",
    "0030-remove-stroke-per-side-attr",
];

/// `app.common.types.file/BASE-FONT-SIZE`.
const BASE_FONT_SIZE: &str = "16px";

/// One file ready for the store.
#[derive(Debug, Clone, PartialEq)]
pub struct NewFile {
    pub id: Uuid,
    pub page_id: Uuid,
    pub team_id: Uuid,
    pub project_id: Uuid,
    pub profile_id: Uuid,
    pub name: String,
    pub is_shared: bool,
    pub features: Vec<String>,
    pub migrations: Vec<String>,
    pub created_at_ms: i64,
    /// The encoded v4 `file_data` main blob.
    pub data: Vec<u8>,
}

/// Writes needed by `create-file`.
#[async_trait]
pub trait FileCreateStore: Send + Sync {
    /// The live team's `features` column; a missing team is a not-found.
    async fn team_features(&self, team_id: Uuid) -> Result<Vec<String>, Cause>;

    /// Lock the project, then insert the file, its main `file_data` row and
    /// the owner relation and touch the project, all in one transaction.
    async fn create_file(&self, file: &NewFile) -> Result<(), Cause>;
}

/// Registers `create-file`.
pub struct CreateFileCommands {
    pub store: Arc<dyn FileCreateStore>,
    pub projects: Arc<dyn ProjectStore>,
    enabled_features: BTreeSet<String>,
    quotes: Option<Arc<QuoteChecker>>,
    clock: Clock,
}

impl CreateFileCommands {
    #[must_use]
    pub fn new(
        store: Arc<dyn FileCreateStore>,
        projects: Arc<dyn ProjectStore>,
        enabled_features: BTreeSet<String>,
    ) -> Self {
        Self {
            store,
            projects,
            enabled_features,
            quotes: None,
            clock: Arc::new(system_now_ms),
        }
    }

    /// Wire the `files-per-project` quote check.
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

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let projects = Arc::clone(&self.projects);
        let enabled = self.enabled_features.clone();
        let clock = Arc::clone(&self.clock);
        let quotes = self.quotes.clone();
        registry.register(
            Command::new("create-file", move |ctx| {
                create_file(
                    Arc::clone(&store),
                    Arc::clone(&projects),
                    enabled.clone(),
                    Arc::clone(&clock),
                    quotes.clone(),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("name", ParamKind::Str),
                ParamSpec::required("project-id", ParamKind::Uuid),
                ParamSpec::optional("is-shared", ParamKind::Bool),
                ParamSpec::optional("features", ParamKind::Any),
            ])),
        );
    }
}

fn create_file(
    store: Arc<dyn FileCreateStore>,
    projects: Arc<dyn ProjectStore>,
    enabled_features: BTreeSet<String>,
    clock: Clock,
    quotes: Option<Arc<QuoteChecker>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let project_id = ctx
            .param("project-id")
            .and_then(Value::as_uuid)
            .ok_or_else(params_validation)?;
        let name = file_name(&ctx)?;
        let is_shared = match ctx.param("is-shared") {
            None | Some(Value::Nil) => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => return Err(params_validation()),
        };
        match projects.project_permissions(profile_id, project_id).await? {
            Some(flags) if flags.edits() => {}
            Some(_) | None => return Err(not_found()),
        }
        let Some(team_id) = projects.project_team(project_id).await? else {
            return Err(not_found());
        };
        if let Some(quotes) = quotes {
            quotes
                .check(
                    QuoteTarget::FilesPerProject,
                    &QuoteRequest::new(profile_id)
                        .with_team(team_id)
                        .with_project(project_id),
                )
                .await?;
        }
        let team_features = store.team_features(team_id).await?;
        let mut features = config::team_enabled_from(&enabled_features, &team_features);
        check_client_features(&features, ctx.param("features"))?;
        if let Some(items) = ctx.param("features").and_then(Value::items) {
            for item in items.into_iter().filter_map(Value::as_str) {
                if NO_MIGRATION_FEATURES.contains(&item) && !FRONTEND_ONLY_FEATURES.contains(&item)
                {
                    features.insert(item.to_owned());
                }
            }
        }

        let file_id = Uuid::new_v4();
        let page_id = Uuid::new_v4();
        let data = default_file_data(file_id, page_id);
        let blob = fdata::encode(&data, &fdata::Limits::default()).map_err(|error| {
            super::cause(
                "internal",
                "file-data-encode-failed",
                Some(&error.to_string()),
            )
        })?;
        let now_ms = (clock)();
        let features: Vec<String> = features.into_iter().collect();
        let migrations: Vec<String> = AVAILABLE_MIGRATIONS
            .iter()
            .map(|name| (*name).to_owned())
            .collect();
        let file = NewFile {
            id: file_id,
            page_id,
            team_id,
            project_id,
            profile_id,
            name: name.clone(),
            is_shared,
            features: features.clone(),
            migrations: migrations.clone(),
            created_at_ms: now_ms,
            data: blob,
        };
        store.create_file(&file).await?;

        Ok(CommandResult::ok(Value::map([
            (Value::kw("id"), Value::Uuid(file_id)),
            (
                Value::kw("features"),
                Value::Set(features.into_iter().map(Value::str).collect()),
            ),
            (Value::kw("has-media-trimmed"), Value::Bool(false)),
            (Value::kw("comment-thread-seqn"), Value::Integer(0)),
            (Value::kw("name"), Value::str(name)),
            (Value::kw("revn"), Value::Integer(0)),
            (Value::kw("vern"), Value::Integer(0)),
            (Value::kw("version"), Value::Integer(FILE_VERSION)),
            (
                Value::kw("migrations"),
                Value::Set(migrations.into_iter().map(Value::str).collect()),
            ),
            (Value::kw("modified-at"), Value::Instant(now_ms)),
            (Value::kw("is-shared"), Value::Bool(is_shared)),
            (Value::kw("project-id"), Value::Uuid(project_id)),
            (Value::kw("created-at"), Value::Instant(now_ms)),
            (Value::kw("data"), data),
        ]))
        .with_props(audit_props(team_id)))
    })
}

/// `vary-meta ... ::audit/props {:team-id team-id}`.
fn audit_props(team_id: Uuid) -> Value {
    Value::map([(Value::kw("team-id"), Value::Uuid(team_id))])
}

/// `[:name [:string {:max 250}]]`; the stored value keeps its whitespace.
fn file_name(ctx: &CommandContext) -> Result<String, Cause> {
    let Some(raw) = ctx.param("name").and_then(Value::as_str) else {
        return Err(params_validation());
    };
    if raw.chars().count() > FILE_NAME_MAX {
        return Err(params_validation());
    }
    Ok(raw.to_owned())
}

/// `ctf/make-file-data` with the default empty page.
fn default_file_data(file_id: Uuid, page_id: Uuid) -> Value {
    let page = changes::make_empty_page(page_id, "Page 1");
    Value::map([
        (Value::kw("id"), Value::Uuid(file_id)),
        (Value::kw("pages"), Value::Array(vec![Value::Uuid(page_id)])),
        (
            Value::kw("pages-index"),
            Value::map([(Value::Uuid(page_id), page)]),
        ),
        (
            Value::kw("options"),
            Value::map([
                (Value::kw("components-v2"), Value::Bool(true)),
                (Value::kw("base-font-size"), Value::str(BASE_FONT_SIZE)),
            ]),
        ),
    ])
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
    use std::path::PathBuf;

    use super::{audit_props, AVAILABLE_MIGRATIONS};
    use transit::Value;
    use uuid::Uuid;

    #[test]
    fn audit_props_carry_the_team_id() {
        let team_id = Uuid::from_u128(5);
        let props = audit_props(team_id);
        assert_eq!(
            props.get_kw("team-id").and_then(Value::as_uuid),
            Some(team_id)
        );
    }

    #[test]
    fn available_migrations_match_the_clojure_source() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("common/src/app/common/files/migrations.cljc");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let mut lines = text.lines();
        lines
            .find(|line| line.starts_with("(def available-migrations"))
            .expect("available-migrations");

        let mut names = Vec::new();
        for line in lines {
            if line.trim_start().starts_with("})") {
                break;
            }
            names.extend(line.split('"').skip(1).step_by(2).map(str::to_owned));
        }
        let expected: Vec<String> = AVAILABLE_MIGRATIONS
            .iter()
            .map(|name| (*name).to_owned())
            .collect();
        assert_eq!(names, expected);
    }
}
