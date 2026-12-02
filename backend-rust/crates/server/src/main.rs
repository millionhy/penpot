//! Runnable Rust backend for the M18 login slice, the M19/M20 dashboard
//! reads, M21/M22 project and file writes, M23 team trash, the M24 file
//! search, the M25 settings profile writes, M26 access tokens and M27 team
//! webhooks, M28 team, member and invitation management, and M29 team
//! invitation creation with the invite mail task, plus the M30 invitation
//! acceptance (`verify-token`), the M31 registration and email verification
//! loop, the M32 password recovery flow, the M33 email-change flow, the M34
//! comment slice, the M35 file opening reads, the M36 storage-backed file
//! data reader, the M37 conditional file read, the M39 viewer bundle and the
//! M41 main environment and session probes.
//!
//! It wires the generic RPC router to PostgreSQL, reads the same token secret
//! and cookie settings as the Clojure backend, and serves on port 6061 by
//! default.

mod audit_archive;
mod audit_reporter;
mod builtin_templates;
mod login_lockout;
mod mattermost;
mod rlimit_redis;
mod rlimit_reporter;
mod summary_cache;
mod telemetry;
mod transit_json;
mod worker_runtime;
mod ws_runtime;

use std::collections::BTreeSet;
use std::error::Error;
use std::io::{Error as IoError, ErrorKind};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use config::Config;
use db::{Database, DbOptions};
use httpclient::{ReqwestTransport, SsrfPolicy};
use pg::{
    AutoSnapshotSettings, PgAccessTokenSettingsStore, PgAccessTokenStore, PgAuditStore,
    PgBinfileImportStore, PgCommentStore, PgDashboardStore, PgDemoProfiles, PgEmailChangeStore,
    PgErrorReportStore, PgFeedbackMailQueue, PgFileCreateStore, PgFileStore, PgFileUpdateStore,
    PgFontStore, PgInvitationStore, PgNitrateProfiles, PgPluginRegistryStore,
    PgProfileSettingsStore, PgProfileStore, PgProjectStore, PgQuoteNotifier, PgQuoteStore,
    PgRecoveryStore, PgRegistrationStore, PgSessionCreator, PgSessionRevoker, PgSessionStore,
    PgStorageRepository, PgTeamStore, PgVerifyTokenStore, PgWebhookEvents, PgWebhookSettingsStore,
};
use rpc::commands::access_token::AccessTokenCommands;
use rpc::commands::audit::{AuditCommands, ExceptionReporter};
use rpc::commands::auth::{AuthCommands, LoginLockout, LogoutCommands};
use rpc::commands::binfile::{
    BinfileCommands, BinfileImportCommands, BinfileImportSessions, BinfileImportStorage,
    BinfileStorage, StoredObject,
};
use rpc::commands::clone_template::{CloneTemplateCommands, TemplateSource};
use rpc::commands::comments::CommentCommands;
use rpc::commands::dashboard::DashboardCommands;
use rpc::commands::demo::{DemoCommands, DemoOptions};
use rpc::commands::email_change::{EmailChangeCommands, EmailChangeOptions};
use rpc::commands::environment::EnvironmentCommands;
use rpc::commands::error_reports::ErrorReportCommands;
use rpc::commands::feedback::FeedbackCommands;
use rpc::commands::file_create::CreateFileCommands;
use rpc::commands::files::{
    FileBlobStore, FileCommands, FileDataBackend, FileMediaStore, DEFAULT_MAX_CHUNKS_PER_SESSION,
    DEFAULT_MAX_UPLOAD_SESSIONS_PER_PROFILE, DEFAULT_UPLOAD_MAX_CHUNK_SIZE,
};
use rpc::commands::fonts::{FontAssetStore, FontCommands, FontStore};
use rpc::commands::invitations::InvitationCommands;
use rpc::commands::ldap_login::LdapProvider;
use rpc::commands::ldap_login::{LdapClientProvider, LdapLoginCommands};
use rpc::commands::libraries::{LibraryCommands, LibraryStore};
use rpc::commands::management::{ManagementCommands, OrganizationLogoStore, TempfileStore};
use rpc::commands::nitrate::{
    HttpOidcDiscovery, NitrateClient, NitrateCommands, NitrateHttpClient,
};
use rpc::commands::plugins::PluginCommands;
use rpc::commands::profile::{ProfileCommands, ProfileMediaStore, DEFAULT_PROPS_MAX_SIZE};
use rpc::commands::projects::{ProjectCommands, ProjectStore};
use rpc::commands::recovery::{RecoveryCommands, RecoveryOptions};
use rpc::commands::registration::{RegistrationCommands, RegistrationOptions};
use rpc::commands::shares::ShareCommands;
use rpc::commands::snapshots::{SnapshotCommands, SnapshotStore};
use rpc::commands::teams::TeamCommands;
use rpc::commands::templates::{Template, TemplatesCommands};
use rpc::commands::update_file::UpdateFileCommands;
use rpc::commands::verify_token::VerifyTokenCommands;
use rpc::commands::viewer::{ViewerCommands, ViewerStore};
use rpc::commands::webhooks::{HttpWebhookValidator, ProjectWebhookPermissions, WebhookCommands};
use rpc::file_update::{AutoSnapshotPolicy, FileDataWriter};
use rpc::quotes::{QuoteChecker, QuoteStore, QuoteTarget};
use rpc::rlimit::{RateLimitReporter, RateLimiter};
use rpc::{
    build_router, context_snapshot, AppState, AuthOptions, Command, CommandResult,
    ConcurrencyLimiter, Options, Registry, TokenResolver,
};
use session::{CookiePolicy, Token};
use storage::{
    Bucket, Content, FsStore, PutParams, S3Config, S3Store, Storage, StorageBackend,
    StorageMetadata,
};
use tokio::sync::watch;
use transit::Value;
use uuid::Uuid;

use crate::builtin_templates::BuiltinTemplateSource;
use crate::login_lockout::RedisLoginLockout;
use crate::rlimit_redis::RedisRateLimit;
use crate::rlimit_reporter::{FanoutReporter, MattermostRateLimitReporter, PgRateLimitReporter};
use crate::summary_cache::RedisSummaryCache;
use crate::worker_runtime::WorkerRuntime;

const DEFAULT_ADDR: &str = "127.0.0.1:6061";

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("backend-rust: {error}");
        std::process::exit(1);
    }
}

#[allow(clippy::too_many_lines, reason = "explicit command wiring")]
async fn run() -> Result<(), Box<dyn Error>> {
    let config = Config::from_process_env()?;
    let secret = config
        .secret_key()
        .filter(|secret| !secret.is_empty())
        .ok_or_else(|| missing("PENPOT_SECRET_KEY"))?;
    let database_uri = config
        .database_uri()
        .ok_or_else(|| missing("PENPOT_DATABASE_URI"))?;

    let database = Database::connect(DbOptions::new(database_uri))?;
    db::sqlx::query("SELECT 1").execute(database.pool()).await?;
    let storage_blobs = file_blob_store(&config, &database).await?;
    let blob_store: Arc<dyn FileBlobStore> = storage_blobs.clone();
    let file_data_writer: Arc<dyn FileDataWriter> = storage_blobs.clone();
    let profile_media: Arc<dyn ProfileMediaStore> = storage_blobs.clone();
    let font_assets: Arc<dyn FontAssetStore> = storage_blobs.clone();
    let logo_store: Arc<dyn OrganizationLogoStore> = storage_blobs.clone();
    let tempfile_store: Arc<dyn TempfileStore> = storage_blobs.clone();
    let binfile_storage: Arc<dyn BinfileStorage> = storage_blobs.clone();
    let binfile_import_storage: Arc<dyn BinfileImportStorage> = storage_blobs.clone();
    let media_store: Arc<dyn FileMediaStore> = storage_blobs.clone();

    let token = Token::new(secret)?;
    let cookie = cookie_policy(&config);
    let flags = config.flags();
    let admins: BTreeSet<String> = config
        .admins()
        .into_iter()
        .flatten()
        .map(|email| email.trim().to_lowercase())
        .filter(|email| !email.is_empty())
        .collect();

    let mut registry = Registry::new();
    registry.register(
        Command::new("get-health", |_| {
            Box::pin(async {
                Ok(CommandResult::ok(Value::map([
                    (Value::kw("status"), Value::kw("ok")),
                    (Value::kw("service"), Value::str("penpot-rpc")),
                ])))
            })
        })
        .public(),
    );
    registry.register(
        Command::new("get-echo", |ctx| {
            Box::pin(async move { Ok(context_snapshot(&ctx)) })
        })
        .public(),
    );

    let profiles = Arc::new(PgProfileStore::new(database.clone()));
    let account_lockout = login_lockout(&config, flags).await?;
    AuthCommands {
        profiles: profiles.clone(),
        sessions: Arc::new(PgSessionCreator::new(database.clone())),
        token: token.clone(),
        cookie: cookie.clone(),
        admins: admins.clone(),
        login_enabled: flags.contains("login") || flags.contains("login-with-password"),
        lockout: account_lockout.clone(),
    }
    .register(&mut registry);

    LdapLoginCommands {
        profiles: profiles.clone(),
        sessions: Arc::new(PgSessionCreator::new(database.clone())),
        token: token.clone(),
        cookie: cookie.clone(),
        admins: admins.clone(),
        lockout: account_lockout.clone(),
        registration: Arc::new(PgRegistrationStore::new(
            database.clone(),
            team_features(&config),
        )),
        provider: ldap_provider(&config, flags),
        queue: format!("{}:default", config.tenant()),
        version: registration_options(&config).version,
    }
    .register(&mut registry);

    FeedbackCommands::new(
        profiles.clone(),
        Arc::new(PgFeedbackMailQueue::new(database.clone())),
        config.tenant(),
    )
    .with_enabled(flags.contains("user-feedback"))
    .with_destination(config.str("user-feedback-destination").map(str::to_owned))
    .register(&mut registry);

    rpc::commands::sso::SsoCommands::new(profiles.clone()).register(&mut registry);

    register_environment_commands(&mut registry, &config, &database, cookie.clone());

    DashboardCommands {
        store: Arc::new(PgDashboardStore::new(database.clone())),
    }
    .register(&mut registry);

    let projects = project_store(
        &database,
        Arc::clone(&file_data_writer),
        file_data_backend(&config),
    );
    let deletion_delay = deletion_delay(&config);
    let bus = ws_runtime::notifications_bus(&config).await;
    let quotes = quote_checker(&config, &database);
    ProjectCommands::new(Arc::clone(&projects), config.tenant(), deletion_delay)
        .with_enabled_features(config::enabled_features(flags))
        .with_quotes(quotes.clone())
        .with_subscriptions(flags.contains("subscriptions"))
        .with_file_store(
            Arc::new(PgFileStore::new(database.clone())),
            Some(Arc::clone(&blob_store)),
        )
        .register(&mut registry);
    CreateFileCommands::new(
        Arc::new(PgFileCreateStore::new(database.clone())),
        Arc::clone(&projects),
        config::enabled_features(flags),
    )
    .with_quotes(quotes.clone())
    .register(&mut registry);
    register_team_commands(
        &mut registry,
        &database,
        &config,
        deletion_delay,
        Arc::clone(&bus),
        Arc::clone(&profile_media),
        quotes.clone(),
        flags.contains("subscriptions"),
    );
    register_invitation_commands(
        &mut registry,
        &database,
        &config,
        token.clone(),
        quotes.clone(),
    );
    register_registration_commands(
        &mut registry,
        &database,
        &config,
        token.clone(),
        cookie.clone(),
    );
    register_recovery_commands(&mut registry, &database, &config, token.clone());
    register_verify_token_commands(&mut registry, &database, token.clone(), cookie.clone());
    let onboarding_templates = register_templates(&mut registry)?;
    let import_limits = import_limits(&config);
    let template_source: Arc<dyn TemplateSource> = Arc::new(BuiltinTemplateSource::new(
        onboarding_templates,
        usize::try_from(import_limits.max_binary_entry_size).unwrap_or(usize::MAX),
    ));
    register_file_commands(
        &mut registry,
        &database,
        &config,
        Arc::clone(&projects),
        deletion_delay,
        Arc::clone(&blob_store),
        Arc::clone(&file_data_writer),
        binfile_storage,
        binfile_import_storage,
        media_store,
        font_assets,
        Arc::clone(&bus),
        template_source,
        import_limits,
        quotes.clone(),
        flags.contains("subscriptions"),
    )
    .await;
    register_webhook_commands(&mut registry, &database, &config, Arc::clone(&projects));

    register_profile_commands(&mut registry, &database, &config, profile_media, &cookie);
    register_email_change_commands(&mut registry, &database, &config, token.clone());
    register_access_token_commands(&mut registry, &database, token.clone(), quotes.clone());
    register_comment_commands(
        &mut registry,
        &database,
        &config,
        blob_store,
        file_data_writer,
        quotes.clone(),
    );
    register_audit_commands(&mut registry, &database, &config);
    register_error_report_commands(&mut registry, &database);
    register_demo_commands(&mut registry, &database, &config);
    let nitrate_notifier: Arc<dyn rpc::notify::Notifier> =
        Arc::new(ws_runtime::BusNotifier::new(Arc::clone(&bus)));
    register_nitrate_commands(
        &mut registry,
        &database,
        &config,
        token.clone(),
        nitrate_notifier,
        quotes.clone(),
    );
    register_management_commands(
        &mut registry,
        &database,
        &config,
        flags,
        profiles,
        logo_store,
        tempfile_store,
        quotes.clone(),
    );

    let ws_router = ws_runtime::build_notifications_router(bus, &database, token.clone(), &cookie);
    let resolver = token_resolver(token, &database, &cookie, flags.contains("access-tokens"));
    let options = Options {
        client_header_check: flags.contains("client-header-check-middleware"),
        transit_readable: flags.contains("transit-readable-response"),
        ..Options::default()
    };

    let mut state = AppState::new(registry)
        .with_resolver(Arc::new(resolver))
        .with_public_uri(config.public_uri())
        .with_options(options);
    if flags.contains("rpc-climit") {
        if let Some(limiter) = load_climiter(&config) {
            state = state.with_climiter(Arc::new(limiter));
        }
    }
    if flags.contains("rlimit") {
        if let Some(limiter) = load_rate_limiter(&config, flags, &database).await {
            state = state.with_rate_limiter(limiter);
        }
    }
    let audit_log = flags.contains("audit-log");
    let telemetry = flags.contains("telemetry");
    if audit_log || telemetry {
        state = state.with_audit(Arc::new(
            rpc::AuditRecorder::new(Arc::new(PgAuditStore::new(database.clone())))
                .with_audit(audit_log)
                .with_telemetry(telemetry),
        ));
    }
    if flags.contains("webhooks") {
        state = state.with_webhooks(Arc::new(PgWebhookEvents::new(
            database.clone(),
            format!("{}:webhooks", config.tenant()),
        )));
    }
    if let Some(key) = admin_console_shared_key(&config, secret) {
        state = state.with_shared_key("admin-console", key);
    }
    let app = build_router(state).merge(ws_router);

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let signal_tx = shutdown_tx.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            let _ = signal_tx.send(true);
        }
    });

    let worker = if flags.contains("backend-worker") {
        match WorkerRuntime::spawn(
            &config,
            &database,
            &cookie,
            deletion_delay,
            shutdown_rx.clone(),
        )
        .await
        {
            Ok(runtime) => Some(runtime),
            // Redis is not part of the HTTP path, so keep serving reads and
            // writes and leave queued work for a deployment that has it.
            Err(error) => {
                eprintln!("backend-rust: backend-worker did not start: {error}");
                tracing::error!(%error, "backend-worker did not start; queued tasks will not run");
                None
            }
        }
    } else {
        None
    };

    serve(app, shutdown_rx).await?;
    let _ = shutdown_tx.send(true);
    if let Some(worker) = worker {
        worker.join().await;
    }
    database.close().await;
    Ok(())
}

async fn serve(app: axum::Router, shutdown: watch::Receiver<bool>) -> Result<(), Box<dyn Error>> {
    let addr: SocketAddr = std::env::var("PENPOT_RUST_HTTP_ADDR")
        .unwrap_or_else(|_| DEFAULT_ADDR.to_owned())
        .parse()
        .map_err(|error| {
            IoError::new(
                ErrorKind::InvalidInput,
                format!("invalid PENPOT_RUST_HTTP_ADDR: {error}"),
            )
        })?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("backend-rust listening on http://{addr}");
    print_routes();

    let service = app.into_make_service_with_connect_info::<SocketAddr>();
    tokio::select! {
        result = axum::serve(listener, service) => result?,
        () = wait_for_shutdown(shutdown) => {}
    }
    Ok(())
}

/// Resolve when the shared shutdown flag is set, or when the sender is gone.
async fn wait_for_shutdown(mut shutdown: watch::Receiver<bool>) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        if shutdown.changed().await.is_err() {
            return;
        }
    }
}

/// `app.rpc.climit`: load `rpc-climit-config` when `rpc-climit` is on.
///
/// The Clojure component returns `nil` when the file cannot be read, and
/// `climit/wrap` then passes every handler through. Log and do the same.
fn load_climiter(config: &Config) -> Option<ConcurrencyLimiter> {
    let path = config
        .str("rpc-climit-config")
        .unwrap_or("resources/climit.edn");
    let path = resolve_climit_path(path);
    match ConcurrencyLimiter::from_file(&path.to_string_lossy()) {
        Ok(limiter) => {
            println!("backend-rust: rpc climit enabled ({})", path.display());
            Some(limiter)
        }
        Err(error) => {
            eprintln!("backend-rust: rpc climit disabled: {error}");
            tracing::warn!(%error, "rpc climit disabled");
            None
        }
    }
}

/// The Clojure default is relative to `backend/`; also try the same file one
/// level down so a run from the repository root finds it.
fn resolve_climit_path(path: &str) -> PathBuf {
    let direct = PathBuf::from(path);
    if direct.exists() {
        return direct;
    }
    let nested = Path::new("backend").join(path);
    if nested.exists() {
        return nested;
    }
    direct
}

/// `app.rpc.rlimit`: load `rpc-rlimit-config` when `rlimit` is on.
///
/// A missing file leaves the stage off, like `get-config-path` returning nil.
/// When Redis is reachable the counters are shared; otherwise the
/// process-local backend keeps the stage working on one server.
async fn load_rate_limiter(
    config: &Config,
    flags: &config::FlagSet,
    database: &Database,
) -> Option<Arc<RateLimiter>> {
    let path = config
        .str("rpc-rlimit-config")
        .unwrap_or("resources/rlimit.edn");
    let path = resolve_climit_path(path);
    let table = initial_limit_table(&path)?;
    let limiter = match RedisRateLimit::connect(config.redis_uri()).await {
        Ok(backend) => {
            println!(
                "backend-rust: rpc rlimit enabled with redis ({})",
                path.display()
            );
            RateLimiter::with_backend(table, Arc::new(backend), config.tenant())
        }
        Err(error) => {
            tracing::warn!(%error, "redis unavailable, rlimit stays process-local");
            println!(
                "backend-rust: rpc rlimit enabled in-process ({})",
                path.display()
            );
            RateLimiter::new(table)
        }
    };
    let version = config::release_version().full.unwrap_or_default();
    let mut reporters: Vec<Arc<dyn RateLimitReporter>> = vec![Arc::new(PgRateLimitReporter::new(
        database.clone(),
        config.host().to_owned(),
        config.tenant().to_owned(),
        config.public_uri().to_owned(),
        version.clone(),
    ))];
    if let Some(webhook) = config.str("error-report-webhook") {
        reporters.push(Arc::new(MattermostRateLimitReporter::new(
            webhook.to_owned(),
            config.tenant().to_owned(),
            config.host().to_owned(),
            config.public_uri().to_owned(),
            version.clone(),
        )));
    }
    let limiter = Arc::new(
        limiter
            .with_soft(flags.contains("soft-rpc-rlimit"))
            .with_reporter(Arc::new(FanoutReporter::new(reporters))),
    );
    spawn_rlimit_watcher(Arc::clone(&limiter), path);
    Some(limiter)
}

/// The table the watcher starts with.
///
/// `rlimit/init-key` only watches a file that exists and is a regular file.
/// A file that exists but fails to parse starts with an empty table so a
/// later fix is loaded without a restart; a missing path leaves the stage
/// off.
fn initial_limit_table(path: &Path) -> Option<rpc::rlimit::LimitTable> {
    match rpc::rlimit::LimitTable::from_file(&path.to_string_lossy()) {
        Ok(table) => Some(table),
        Err(error) if path.is_file() => {
            tracing::warn!(
                %error,
                path = %path.display(),
                "rpc rlimit config invalid; retrying"
            );
            Some(rpc::rlimit::LimitTable::default())
        }
        Err(error) => {
            tracing::warn!(
                %error,
                path = %path.display(),
                "rpc rlimit disabled"
            );
            None
        }
    }
}

/// `app.rpc.rlimit/refresh-config`: reread the file on the interval declared
/// by `^{:refresh "5s"}`. Parse errors keep the previous table.
fn refresh_interval(refresh: Duration) -> Duration {
    refresh.max(Duration::from_millis(100))
}

fn spawn_rlimit_watcher(limiter: Arc<RateLimiter>, path: PathBuf) {
    tokio::spawn(async move {
        loop {
            // Re-read the interval every round: the new file may change its
            // own `^{:refresh ...}` metadata, and Clojure re-arms from the
            // freshly loaded state.
            tokio::time::sleep(refresh_interval(limiter.table().refresh())).await;
            match limiter.reload_if_modified(&path.to_string_lossy()) {
                Ok(true) => {
                    tracing::info!(
                        limits = limiter.table().len(),
                        path = %path.display(),
                        "rlimit config refreshed"
                    );
                }
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(
                        %error,
                        path = %path.display(),
                        "rlimit config reload failed"
                    );
                }
            }
        }
    });
}

fn register_invitation_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    token: Token,
    quotes: Option<Arc<QuoteChecker>>,
) {
    InvitationCommands::new(
        Arc::new(PgInvitationStore::new(database.clone())),
        Arc::new(PgTeamStore::new(database.clone())),
        token,
        config.public_uri(),
        config.tenant(),
    )
    .with_quotes(quotes)
    .with_team_access(Arc::new(PgInvitationStore::new(database.clone())))
    .register(registry);
}

fn register_registration_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    token: Token,
    cookie: CookiePolicy,
) {
    RegistrationCommands::new(
        Arc::new(PgRegistrationStore::new(
            database.clone(),
            team_features(config),
        )),
        Arc::new(PgSessionCreator::new(database.clone())),
        token,
        cookie,
        config.public_uri(),
        config.tenant(),
        registration_options(config),
    )
    .register(registry);
}

fn register_verify_token_commands(
    registry: &mut Registry,
    database: &Database,
    token: Token,
    cookie: CookiePolicy,
) {
    VerifyTokenCommands::new(
        Arc::new(PgVerifyTokenStore::new(database.clone())),
        Arc::new(PgSessionCreator::new(database.clone())),
        token,
        cookie,
    )
    .register(registry);
}

fn register_recovery_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    token: Token,
) {
    RecoveryCommands::new(
        Arc::new(PgRecoveryStore::new(database.clone())),
        token,
        config.public_uri(),
        config.tenant(),
        recovery_options(config),
    )
    .register(registry);
}

/// Report thresholds and the resend window read by password recovery.
fn recovery_options(config: &Config) -> RecoveryOptions {
    let defaults = RecoveryOptions::default();
    RecoveryOptions {
        email_verify_threshold_ms: config
            .duration("email-verify-threshold")
            .map_or(defaults.email_verify_threshold_ms, |duration| {
                i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
            }),
        complaint_threshold: config
            .i64("profile-complaint-threshold")
            .unwrap_or(defaults.complaint_threshold),
        complaint_max_age_ms: config
            .duration("profile-complaint-max-age")
            .map_or(defaults.complaint_max_age_ms, |duration| {
                i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
            }),
        bounce_threshold: config
            .i64("profile-bounce-threshold")
            .unwrap_or(defaults.bounce_threshold),
        bounce_max_age_ms: config
            .duration("profile-bounce-max-age")
            .map_or(defaults.bounce_max_age_ms, |duration| {
                i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
            }),
    }
}

fn register_templates(registry: &mut Registry) -> Result<Vec<Template>, IoError> {
    let templates = rpc::commands::templates::embedded_templates().map_err(|error| {
        IoError::new(
            ErrorKind::InvalidData,
            format!("cannot read onboarding templates: {error}"),
        )
    })?;
    TemplatesCommands::new(templates.clone()).register(registry);
    Ok(templates)
}

/// `cfeat/get-enabled-features`, stored on the default team.
fn team_features(config: &Config) -> Vec<String> {
    config::enabled_features(config.flags())
        .into_iter()
        .collect()
}

/// Flags plus the two optional domain lists, mirroring the whitelist and
/// blacklist components of `app.email`.
fn registration_options(config: &Config) -> RegistrationOptions {
    let flags = config.flags();
    let mut whitelist: BTreeSet<String> = config
        .set("registration-domain-whitelist")
        .map(|domains| {
            domains
                .iter()
                .map(|domain| domain.trim().to_lowercase())
                .filter(|domain| !domain.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if flags.contains("email-whitelist") {
        whitelist.extend(read_domain_file(config.str("email-domain-whitelist")));
    }
    let blacklist = if flags.contains("email-blacklist") {
        read_domain_file(config.str("email-domain-blacklist"))
    } else {
        BTreeSet::new()
    };

    RegistrationOptions {
        login_with_password: flags.contains("login-with-password"),
        registration: flags.contains("registration"),
        email_verification: flags.contains("email-verification"),
        email_verify_threshold_ms: config
            .duration("email-verify-threshold")
            .map_or(15 * 60 * 1000, |duration| {
                i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
            }),
        whitelist: (!whitelist.is_empty()).then_some(whitelist),
        blacklist,
        version: "0.0".to_owned(),
    }
}

/// `read-whitelist` / the blacklist reader: one domain per line, `#` starts a
/// comment. A missing or unreadable file yields no domains, like the try/catch
/// around the Clojure readers.
fn read_domain_file(path: Option<&str>) -> BTreeSet<String> {
    let Some(path) = path.filter(|path| !path.is_empty()) else {
        return BTreeSet::new();
    };
    match std::fs::read_to_string(path) {
        Ok(contents) => contents
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| line.trim().to_lowercase())
            .filter(|line| !line.is_empty())
            .collect(),
        Err(error) => {
            tracing::warn!(path, %error, "cannot read the email domain list");
            BTreeSet::new()
        }
    }
}

/// `resolve-management-methods`: the Nitrate management namespace is scanned
/// only when `admin-console` is on.
fn register_management_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    flags: &config::FlagSet,
    profiles: Arc<PgProfileStore>,
    logos: Arc<dyn OrganizationLogoStore>,
    tempfiles: Arc<dyn TempfileStore>,
    quotes: Option<Arc<QuoteChecker>>,
) {
    if !flags.contains("admin-console") {
        return;
    }
    let profile_store: Arc<dyn rpc::commands::auth::ProfileStore> = profiles.clone();
    let management_store: Arc<dyn rpc::commands::management::ManagementStore> = profiles;
    let props_max_size = config
        .i64("profile-props-max-size")
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(DEFAULT_PROPS_MAX_SIZE);
    ManagementCommands::new(
        profile_store,
        management_store,
        config.public_uri(),
        flags.clone(),
    )
    .with_profile_settings(
        Arc::new(PgProfileSettingsStore::new(database.clone())),
        props_max_size,
    )
    .with_organization(
        Arc::new(PgTeamStore::new(database.clone())),
        default_organization_team_features(config),
    )
    .with_quotes(quotes)
    .with_logo_store(logos)
    .with_tempfile(tempfiles)
    .register(registry);
}

/// `app.setup/shared-keys`: the configured key wins; otherwise derive it
/// from the secret key with the service name as HKDF salt and base64 the
/// 32 bytes. A configured blank key disables that id, like the Clojure
/// reducer does.
fn admin_console_shared_key(config: &Config, secret: &str) -> Option<String> {
    use base64::Engine as _;

    if let Some(key) = config.admin_console_shared_key() {
        return (!key.trim().is_empty()).then(|| key.to_owned());
    }
    let bytes = session::derive_bytes(secret, b"admin-console").ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(bytes))
}

fn register_profile_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    media: Arc<dyn ProfileMediaStore>,
    cookie: &CookiePolicy,
) {
    let max_size = config
        .i64("profile-props-max-size")
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(DEFAULT_PROPS_MAX_SIZE);
    ProfileCommands::new(
        Arc::new(PgProfileSettingsStore::new(database.clone())),
        max_size,
        config.public_uri(),
        config.tenant(),
    )
    .with_media(media, rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE)
    .with_cookie(cookie.clone())
    .register(registry);
    PluginCommands::new(
        Arc::new(PgPluginRegistryStore::new(database.clone())),
        max_size,
    )
    .register(registry);
}

fn register_email_change_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    token: Token,
) {
    EmailChangeCommands::new(
        Arc::new(PgEmailChangeStore::new(database.clone())),
        token,
        config.public_uri(),
        config.tenant(),
        email_change_options(config),
    )
    .register(registry);
}

fn register_comment_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    blob_store: Arc<dyn FileBlobStore>,
    file_data_writer: Arc<dyn FileDataWriter>,
    quotes: Option<Arc<QuoteChecker>>,
) {
    // The cached thread `page-name` needs the same read path as `get-file`,
    // so build a configured file store next to the comment store.
    let file_store: Arc<dyn rpc::commands::files::FileStore> =
        Arc::new(PgFileStore::new(database.clone()).with_file_data(
            Arc::clone(&blob_store),
            file_data_writer,
            file_data_backend(config),
        ));
    let page_names: Arc<dyn rpc::commands::comments::CommentFileData> = Arc::new(
        rpc::commands::comments::FilePageNames::new(file_store, Some(blob_store)),
    );
    CommentCommands::new(Arc::new(PgCommentStore::new(database.clone())), page_names)
        .with_quotes(quotes)
        .register(registry);
}

fn register_audit_commands(registry: &mut Registry, database: &Database, config: &Config) {
    let flags = config.flags();
    let mut reporters: Vec<Arc<dyn ExceptionReporter>> =
        vec![Arc::new(audit_reporter::PgExceptionReporter::new(
            database.clone(),
            config.host().to_owned(),
            config.tenant().to_owned(),
            config.public_uri().to_owned(),
            config::release_version().full.unwrap_or_default(),
        ))];
    if let Some(webhook) = config.str("error-report-webhook") {
        reporters.push(Arc::new(audit_reporter::MattermostExceptionReporter::new(
            webhook.to_owned(),
            config.host().to_owned(),
            config.tenant().to_owned(),
            config.public_uri().to_owned(),
            config::release_version().full.unwrap_or_default(),
        )));
    }
    AuditCommands::new(
        Arc::new(PgAuditStore::new(database.clone())),
        flags.contains("audit-log"),
        flags.contains("telemetry"),
    )
    .with_exception_reporter(Arc::new(audit_reporter::ExceptionFanout::new(reporters)))
    .register(registry);
}

fn register_error_report_commands(registry: &mut Registry, database: &Database) {
    ErrorReportCommands::new(Arc::new(PgErrorReportStore::new(database.clone())))
        .register(registry);
}

fn register_demo_commands(registry: &mut Registry, database: &Database, config: &Config) {
    let flags = config.flags();
    let options = DemoOptions {
        enabled: flags.contains("demo-users"),
        deletion_delay_ms: i64::try_from(deletion_delay(config).as_millis()).unwrap_or(i64::MAX),
        version: registration_options(config).version,
    };
    DemoCommands::new(
        Arc::new(PgDemoProfiles::new(database.clone(), team_features(config))),
        options,
        &format!("{}:default", config.tenant()),
    )
    .register(registry);
}

fn register_nitrate_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    token: Token,
    notifier: Arc<dyn rpc::notify::Notifier>,
    quotes: Option<Arc<QuoteChecker>>,
) {
    let enabled = config.flags().contains("admin-console");
    let client = match (
        config.admin_console_uri(),
        config.admin_console_shared_key(),
    ) {
        (Some(uri), Some(shared_key)) if enabled => Some(Arc::new(NitrateHttpClient::new(
            Arc::new(ReqwestTransport::new(SsrfPolicy::unrestricted())),
            uri,
            shared_key,
        )) as Arc<dyn NitrateClient>),
        _ => None,
    };
    NitrateCommands::new(
        enabled,
        client,
        Arc::new(PgNitrateProfiles::new(database.clone())),
        Arc::new(PgTeamStore::new(database.clone())),
        config.public_uri(),
        format!("{}:default", config.tenant()),
        deletion_delay(config),
    )
    .with_quotes(quotes)
    .with_sso(
        Arc::new(PgSessionStore::new(database.clone())),
        Arc::new(HttpOidcDiscovery::new(Arc::new(ReqwestTransport::new(
            SsrfPolicy::from_config(config),
        )))),
        token.clone(),
    )
    .with_organizations(
        Arc::new(PgTeamStore::new(database.clone())),
        default_organization_team_features(config),
    )
    .with_invitations(Arc::new(PgTeamStore::new(database.clone())))
    .with_organization_invites(Arc::new(PgTeamStore::new(database.clone())), token)
    .with_reassign(Arc::new(PgTeamStore::new(database.clone())))
    .with_renewal(Arc::new(PgTeamStore::new(database.clone())))
    .with_sso_mail(
        Arc::new(PgTeamStore::new(database.clone())),
        email_change_options(config),
    )
    .with_team_details(Arc::new(PgTeamStore::new(database.clone())))
    .with_bulk_create(
        Arc::new(PgRegistrationStore::new(
            database.clone(),
            team_features(config),
        )),
        config
            .flags()
            .contains("admin-console-bulk-create-profiles"),
        registration_options(config).version,
    )
    .with_notifier(notifier)
    .register(registry);
}

/// `teams/create-default-organization-team`: the global feature set minus the
/// frontend-only and no-team-inheritable features.
fn default_organization_team_features(config: &Config) -> Vec<String> {
    const NO_TEAM_INHERITABLE: &[&str] = &["fdata/path-data", "fdata/shape-data-type"];
    config::enabled_features(config.flags())
        .into_iter()
        .filter(|feature| {
            !config::FRONTEND_ONLY_FEATURES.contains(&feature.as_str())
                && !NO_TEAM_INHERITABLE.contains(&feature.as_str())
        })
        .collect()
}

fn email_change_options(config: &Config) -> EmailChangeOptions {
    let report = recovery_options(config);
    EmailChangeOptions {
        smtp: config.flags().contains("smtp"),
        complaint_threshold: report.complaint_threshold,
        complaint_max_age_ms: report.complaint_max_age_ms,
        bounce_threshold: report.bounce_threshold,
        bounce_max_age_ms: report.bounce_max_age_ms,
    }
}

/// Build the checkpoint used by the three wired commands when the
/// `quotes` flag is on. Limits come from `PENPOT_QUOTES_*`; the store
/// reads `usage_quote` rows per scope.
fn quote_checker(config: &Config, database: &Database) -> Option<Arc<QuoteChecker>> {
    if !config.flags().contains("quotes") {
        return None;
    }
    let store: Arc<dyn QuoteStore> = Arc::new(PgQuoteStore::new(database.clone()));
    let mut checker = QuoteChecker::new(store).with_soft(config.flags().contains("soft-quotes"));
    if let Some(admins) = config.admins() {
        if !admins.is_empty() {
            checker = checker.with_notifier(Arc::new(PgQuoteNotifier::new(
                database.clone(),
                admins.iter().cloned().collect(),
                format!("{}:default", config.tenant()),
            )));
        }
    }
    for target in QuoteTarget::ALL {
        if let Some(limit) = config.i64(&format!("quotes-{}", target.as_str())) {
            checker = checker.with_limit(target, limit);
        }
    }
    Some(Arc::new(checker))
}

fn register_access_token_commands(
    registry: &mut Registry,
    database: &Database,
    token: Token,
    quotes: Option<Arc<QuoteChecker>>,
) {
    AccessTokenCommands::new(
        Arc::new(PgAccessTokenSettingsStore::new(database.clone())),
        token,
    )
    .with_quotes(quotes)
    .register(registry);
}

fn register_webhook_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    projects: Arc<dyn ProjectStore>,
) {
    let transport = Arc::new(ReqwestTransport::new(SsrfPolicy::from_config(config)));
    WebhookCommands::new(
        Arc::new(PgWebhookSettingsStore::new(database.clone())),
        Arc::new(ProjectWebhookPermissions::new(projects)),
        Arc::new(HttpWebhookValidator::new(transport)),
    )
    .register(registry);
}

fn token_resolver(
    token: Token,
    database: &Database,
    cookie: &CookiePolicy,
    access_tokens: bool,
) -> TokenResolver {
    let resolver = TokenResolver::new(token, Arc::new(PgSessionStore::new(database.clone())))
        .with_options(AuthOptions {
            cookie_name: cookie.name.clone(),
            idle_max_age: cookie.max_age,
        });
    if access_tokens {
        resolver.with_access_tokens(Arc::new(PgAccessTokenStore::new(database.clone())))
    } else {
        resolver
    }
}

fn project_store(
    database: &Database,
    writer: Arc<dyn FileDataWriter>,
    backend: FileDataBackend,
) -> Arc<dyn rpc::commands::projects::ProjectStore> {
    Arc::new(PgProjectStore::new(database.clone()).with_file_data(writer, backend))
}

fn register_environment_commands(
    registry: &mut Registry,
    config: &Config,
    database: &Database,
    cookie: CookiePolicy,
) {
    EnvironmentCommands::new(config.is_saas(), config.flags().clone()).register(registry);
    LogoutCommands {
        sessions: Arc::new(PgSessionRevoker::new(database.clone())),
        cookie,
    }
    .register(registry);
}

fn register_team_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    deletion_delay: std::time::Duration,
    bus: Arc<dyn ws::RedisBus>,
    media: Arc<dyn ProfileMediaStore>,
    quotes: Option<Arc<QuoteChecker>>,
    subscriptions: bool,
) {
    TeamCommands::new(
        Arc::new(PgTeamStore::new(database.clone())),
        config.tenant(),
        deletion_delay,
    )
    .with_media(media, rpc::commands::files::DEFAULT_MEDIA_MAX_FILE_SIZE)
    .with_notifier(Arc::new(ws_runtime::BusNotifier::new(bus)))
    .with_quotes(quotes)
    .with_subscriptions(subscriptions)
    .register(registry);
}

fn deletion_delay(config: &Config) -> std::time::Duration {
    config
        .duration("deletion-delay")
        .unwrap_or_else(|| std::time::Duration::from_hours(24 * 7))
}

/// `:auto-file-snapshot` flag plus the two `auto-file-snapshot-*` keys.
fn auto_snapshot_settings(
    config: &Config,
    deletion_delay: std::time::Duration,
) -> AutoSnapshotSettings {
    let timeout = config
        .duration("auto-file-snapshot-timeout")
        .unwrap_or_else(|| std::time::Duration::from_hours(1));
    AutoSnapshotSettings {
        policy: AutoSnapshotPolicy {
            enabled: config.flags().contains("auto-file-snapshot"),
            every: config.i64("auto-file-snapshot-every").unwrap_or(20),
            timeout_ms: i64::try_from(timeout.as_millis()).unwrap_or(i64::MAX),
        },
        deletion_delay_ms: i64::try_from(deletion_delay.as_millis()).unwrap_or(i64::MAX),
    }
}

/// `ldap-*` keys. The provider connects per login, so a broken directory
/// only fails that login, not server startup.
fn ldap_provider(config: &Config, flags: &config::FlagSet) -> Option<Arc<dyn LdapProvider>> {
    // `app.auth.ldap/provider` is nil unless the flag is on, and the
    // command then answers `ldap-not-initialized`.
    if !flags.contains("login-with-ldap") {
        return None;
    }
    let host = config.str("ldap-host")?.to_owned();
    let bind_dn = config.str("ldap-bind-dn").unwrap_or_default().to_owned();
    let bind_password = config
        .str("ldap-bind-password")
        .unwrap_or_default()
        .to_owned();
    if bind_dn.is_empty() || bind_password.is_empty() {
        tracing::warn!("ldap host is set without bind credentials; provider disabled");
        return None;
    }
    // `app.auth.ldap/try-connectivity` also requires an explicit port.
    let Some(port) = config
        .i64("ldap-port")
        .and_then(|port| u16::try_from(port).ok())
    else {
        tracing::warn!("ldap provider needs a valid port; provider disabled");
        return None;
    };
    let defaults = ldap::LdapConfig::default();
    Some(Arc::new(LdapClientProvider::new(ldap::LdapClient::new(
        ldap::LdapConfig {
            host,
            port,
            bind_dn,
            bind_password,
            base_dn: config.str("ldap-base-dn").unwrap_or_default().to_owned(),
            query: config
                .str("ldap-user-query")
                .unwrap_or(&defaults.query)
                .to_owned(),
            attrs_username: config
                .str("ldap-attrs-username")
                .unwrap_or(&defaults.attrs_username)
                .to_owned(),
            attrs_email: config
                .str("ldap-attrs-email")
                .unwrap_or(&defaults.attrs_email)
                .to_owned(),
            attrs_fullname: config
                .str("ldap-attrs-fullname")
                .unwrap_or(&defaults.attrs_fullname)
                .to_owned(),
            ssl: config.bool("ldap-ssl").unwrap_or(false),
            starttls: config.bool("ldap-starttls").unwrap_or(false),
        },
    ))))
}

async fn login_lockout(
    config: &Config,
    flags: &config::FlagSet,
) -> Result<Option<Arc<dyn LoginLockout>>, Box<dyn Error>> {
    if !flags.contains("account-lockout") {
        return Ok(None);
    }
    let threshold = config.i64("login-lockout-max-attempts").unwrap_or(5);
    let window = config
        .duration("login-lockout-window")
        .unwrap_or_else(|| std::time::Duration::from_mins(15));
    if threshold < 1 {
        return Err(IoError::new(
            ErrorKind::InvalidInput,
            "login-lockout-max-attempts must be >= 1",
        )
        .into());
    }
    if window < std::time::Duration::from_secs(60) {
        return Err(IoError::new(
            ErrorKind::InvalidInput,
            "login-lockout-window must be >= 60s",
        )
        .into());
    }
    let lockout = RedisLoginLockout::connect(config.redis_uri(), threshold, window).await?;
    Ok(Some(Arc::new(lockout)))
}

fn register_file_list_commands(
    registry: &mut Registry,
    config: &Config,
    store: Arc<PgFileStore>,
    projects: Arc<dyn rpc::commands::projects::ProjectStore>,
    deletion_delay: std::time::Duration,
    blob_store: Arc<dyn FileBlobStore>,
    media_store: Arc<dyn FileMediaStore>,
    notifier: Arc<dyn rpc::notify::Notifier>,
    quotes: Option<Arc<QuoteChecker>>,
    subscriptions: bool,
) {
    FileCommands::new(store, projects, config.tenant(), deletion_delay)
        .with_subscriptions(subscriptions)
        .with_blob_store(blob_store)
        .with_media_store(media_store)
        .with_image_transport(Arc::new(ReqwestTransport::new(SsrfPolicy::from_config(
            config,
        ))))
        .with_upload_limits(
            config
                .i64("quotes-upload-chunks-per-session")
                .and_then(|value| i32::try_from(value).ok())
                .unwrap_or(DEFAULT_MAX_CHUNKS_PER_SESSION),
            config
                .i64("upload-max-chunk-size")
                .and_then(|value| usize::try_from(value).ok())
                .unwrap_or(DEFAULT_UPLOAD_MAX_CHUNK_SIZE),
        )
        .with_upload_session_quota(
            config
                .i64("quotes-upload-sessions-per-profile")
                .and_then(|value| i32::try_from(value).ok())
                .unwrap_or(DEFAULT_MAX_UPLOAD_SESSIONS_PER_PROFILE),
        )
        .with_public_uri(config.public_uri())
        .with_enabled_features(config::enabled_features(config.flags()))
        .with_quotes(quotes)
        .with_notifier(notifier)
        .register(registry);
}

fn register_update_file_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    store: Arc<PgFileStore>,
    update_store: Arc<PgFileUpdateStore>,
    notifier: Arc<dyn rpc::notify::Notifier>,
) {
    let mut commands = UpdateFileCommands::new(store, update_store)
        .with_enabled_features(config::enabled_features(config.flags()))
        .with_file_validation(
            config.flags().contains("file-validation"),
            config.flags().contains("soft-file-validation"),
        )
        .with_file_schema_validation(
            config.flags().contains("file-schema-validation"),
            config.flags().contains("soft-file-schema-validation"),
        )
        .with_notifier(notifier);
    if config.flags().contains("audit-log") {
        commands = commands.with_audit(Arc::new(PgAuditStore::new(database.clone())));
    }
    if config.flags().contains("webhooks") {
        commands = commands.with_webhooks(Arc::new(PgWebhookEvents::new(
            database.clone(),
            format!("{}:webhooks", config.tenant()),
        )));
    }
    commands.register(registry);
}

fn update_file_store(
    database: &Database,
    config: &Config,
    blob_store: Arc<dyn FileBlobStore>,
    file_data_writer: Arc<dyn FileDataWriter>,
    deletion_delay: std::time::Duration,
) -> Arc<PgFileUpdateStore> {
    let file_data_backend = file_data_backend(config);
    Arc::new(
        PgFileUpdateStore::new(database.clone())
            .with_blob_store(blob_store)
            .with_auto_snapshot(auto_snapshot_settings(config, deletion_delay))
            .with_file_data_backend(file_data_backend, Some(file_data_writer)),
    )
}

fn file_data_backend(config: &Config) -> FileDataBackend {
    match config.str("file-data-backend").unwrap_or("db") {
        "storage" => FileDataBackend::Storage,
        _ => FileDataBackend::Db,
    }
}

/// `redis-cache` flag: share `get-team-shared-files` summaries through Redis.
async fn library_summary_cache(
    config: &Config,
) -> Option<Arc<dyn rpc::commands::libraries::SummaryCache>> {
    if !config.flags().contains("redis-cache") {
        return None;
    }
    match RedisSummaryCache::connect(config.redis_uri()).await {
        Ok(cache) => Some(Arc::new(cache)),
        Err(error) => {
            tracing::warn!(?error, "backend-rust: library summary cache unavailable");
            None
        }
    }
}

async fn register_file_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    projects: Arc<dyn rpc::commands::projects::ProjectStore>,
    deletion_delay: std::time::Duration,
    blob_store: Arc<dyn FileBlobStore>,
    file_data_writer: Arc<dyn FileDataWriter>,
    binfile_storage: Arc<dyn BinfileStorage>,
    binfile_import_storage: Arc<dyn BinfileImportStorage>,
    media_store: Arc<dyn FileMediaStore>,
    font_assets: Arc<dyn FontAssetStore>,
    bus: Arc<dyn ws::RedisBus>,
    templates: Arc<dyn TemplateSource>,
    import_limits: binfile::ArchiveLimits,
    quotes: Option<Arc<QuoteChecker>>,
    subscriptions: bool,
) {
    let store = Arc::new(PgFileStore::new(database.clone()).with_file_data(
        Arc::clone(&blob_store),
        Arc::clone(&file_data_writer),
        file_data_backend(config),
    ));
    let notifier: Arc<dyn rpc::notify::Notifier> = Arc::new(ws_runtime::BusNotifier::new(bus));
    register_file_list_commands(
        registry,
        config,
        store.clone(),
        Arc::clone(&projects),
        deletion_delay,
        Arc::clone(&blob_store),
        media_store,
        Arc::clone(&notifier),
        quotes.clone(),
        subscriptions,
    );
    let update_store = update_file_store(
        database,
        config,
        Arc::clone(&blob_store),
        file_data_writer,
        deletion_delay,
    );
    register_update_file_commands(
        registry,
        database,
        config,
        store.clone(),
        update_store,
        Arc::clone(&notifier),
    );
    let viewer_store: Arc<dyn ViewerStore> = store.clone();
    ViewerCommands::new(viewer_store)
        .with_blob_store(Arc::clone(&blob_store))
        .with_enabled_features(config::enabled_features(config.flags()))
        .register(registry);
    let library_store: Arc<dyn LibraryStore> = store.clone();
    let summary_cache = library_summary_cache(config).await;
    let mut library = LibraryCommands::new(Arc::clone(&library_store), Arc::clone(&projects))
        .with_blob_store(Arc::clone(&blob_store));
    if let Some(cache) = summary_cache {
        library = library.with_summary_cache(cache, config.tenant());
    }
    library.register(registry);
    let binfile_source: Arc<dyn rpc::commands::binfile::BinfileSource> =
        Arc::new(rpc::commands::binfile::FileBinfileSource::new(
            store.clone(),
            library_store,
            Some(Arc::clone(&blob_store)),
        ));
    BinfileCommands {
        source: binfile_source,
        storage: Arc::clone(&binfile_storage),
        public_uri: config.public_uri().to_owned(),
        version: registration_options(config).version,
    }
    .register(registry);
    let binfile_sessions: Arc<dyn BinfileImportSessions> = store.clone();
    register_binfile_import_commands(
        registry,
        database,
        config,
        Arc::clone(&projects),
        binfile_sessions,
        binfile_import_storage,
        Arc::clone(&blob_store),
        templates,
        import_limits,
    );
    register_snapshot_commands(
        registry,
        store.clone(),
        blob_store,
        notifier,
        config,
        deletion_delay,
        quotes.clone(),
        subscriptions,
    );
    let font_store: Arc<dyn FontStore> = Arc::new(PgFontStore::new(database.clone()));
    FontCommands::new(font_store, deletion_delay)
        .with_assets(font_assets)
        .with_public_uri(config.public_uri())
        .with_quotes(quotes)
        .with_subscriptions(subscriptions)
        .with_font_max_file_size(
            config
                .i64("font-max-file-size")
                .and_then(|size| usize::try_from(size).ok())
                .unwrap_or(30 * 1024 * 1024),
        )
        .register(registry);
    let share_store: Arc<dyn rpc::commands::shares::ShareStore> = store;
    ShareCommands::new(share_store).register(registry);
}

fn register_snapshot_commands(
    registry: &mut Registry,
    store: Arc<PgFileStore>,
    blob_store: Arc<dyn FileBlobStore>,
    notifier: Arc<dyn rpc::notify::Notifier>,
    config: &Config,
    deletion_delay: std::time::Duration,
    quotes: Option<Arc<QuoteChecker>>,
    subscriptions: bool,
) {
    let snapshot_store: Arc<dyn SnapshotStore> = store;
    SnapshotCommands::new(snapshot_store, config.tenant(), deletion_delay)
        .with_blob_store(blob_store)
        .with_notifier(notifier)
        .with_snapshot_quota(
            config
                .i64("quotes-snapshots-per-file")
                .unwrap_or(i64::from(i32::MAX)),
            config
                .i64("quotes-snapshots-per-team")
                .unwrap_or(i64::from(i32::MAX)),
        )
        .with_quotes(quotes)
        .with_subscriptions(subscriptions)
        .register(registry);
}

#[allow(clippy::too_many_arguments, reason = "binfile import wiring")]
fn register_binfile_import_commands(
    registry: &mut Registry,
    database: &Database,
    config: &Config,
    projects: Arc<dyn ProjectStore>,
    sessions: Arc<dyn BinfileImportSessions>,
    storage: Arc<dyn BinfileImportStorage>,
    blob_store: Arc<dyn FileBlobStore>,
    templates: Arc<dyn TemplateSource>,
    limits: binfile::ArchiveLimits,
) {
    let import_store: Arc<dyn rpc::commands::binfile::BinfileImportStore> =
        Arc::new(PgBinfileImportStore::new(database.clone()));
    BinfileImportCommands::new(
        Arc::clone(&import_store),
        Arc::clone(&projects),
        sessions,
        Arc::clone(&storage),
        limits,
    )
    .with_blob_store(blob_store)
    .with_enabled_features(config::enabled_features(config.flags()))
    .with_file_schema_validation(
        config.flags().contains("file-schema-validation"),
        config.flags().contains("soft-file-schema-validation"),
    )
    .register(registry);

    let mut clone_template =
        CloneTemplateCommands::new(import_store, projects, templates, storage, limits)
            .with_enabled_features(config::enabled_features(config.flags()))
            .with_file_schema_validation(
                config.flags().contains("file-schema-validation"),
                config.flags().contains("soft-file-schema-validation"),
            );
    if config.flags().contains("audit-log") {
        clone_template = clone_template.with_audit(Arc::new(PgAuditStore::new(database.clone())));
    }
    clone_template.register(registry);
}

/// `setup-limits` of `app.binfile.v3`, with the namespace defaults.
fn import_limits(config: &Config) -> binfile::ArchiveLimits {
    let defaults = binfile::ArchiveLimits::default();
    binfile::ArchiveLimits {
        max_binary_entry_size: config
            .i64("binfile-import-max-binary-entry-size")
            .and_then(|value| u64::try_from(value).ok())
            .unwrap_or(defaults.max_binary_entry_size),
        max_text_entry_size: config
            .i64("binfile-import-max-text-entry-size")
            .and_then(|value| u64::try_from(value).ok())
            .unwrap_or(defaults.max_text_entry_size),
        max_text_total_size: config
            .i64("binfile-import-max-text-total-size")
            .and_then(|value| u64::try_from(value).ok())
            .unwrap_or(defaults.max_text_total_size),
        max_zip_entries: config
            .i64("binfile-import-max-zip-entries")
            .and_then(|value| usize::try_from(value).ok())
            .unwrap_or(defaults.max_zip_entries),
    }
}

struct StorageFileBlobs {
    storage: Arc<Storage<PgStorageRepository>>,
}

impl StorageFileBlobs {
    async fn put_media(
        &self,
        bucket: Bucket,
        content: Vec<u8>,
        content_type: &str,
    ) -> Result<Uuid, String> {
        let content = Content::bytes(content);
        let hash = content.hash().map_err(|error| error.to_string())?;
        let content = content.with_hash(hash.clone());
        let metadata = StorageMetadata::new(bucket, content_type).with_hash(hash);
        let params = PutParams::new(content, metadata)
            .touch(true)
            .deduplicate(true);
        let result = self
            .storage
            .put(params)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result.object.id)
    }
}

#[async_trait::async_trait]
impl FileBlobStore for StorageFileBlobs {
    async fn read(&self, id: Uuid) -> Result<Vec<u8>, String> {
        let object = self
            .storage
            .get_object(id)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("storage object {id} was not found"))?;
        self.storage
            .get_data(&object)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("storage object {id} is not readable"))
    }
}

#[async_trait::async_trait]
impl FileDataWriter for StorageFileBlobs {
    async fn put_file_data(&self, file_id: Uuid, data: Vec<u8>) -> Result<Uuid, String> {
        let content = Content::bytes(data);
        let hash = content.hash().map_err(|error| error.to_string())?;
        let content = content.with_hash(hash.clone());
        let metadata = StorageMetadata::new(Bucket::FileData, "application/octet-stream")
            .with_hash(hash)
            .with_file_id(file_id);
        let params = PutParams::new(content, metadata)
            .touch(true)
            .deduplicate(true);
        let result = self
            .storage
            .put(params)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result.object.id)
    }
}

#[async_trait::async_trait]
impl TempfileStore for StorageFileBlobs {
    async fn put_tempfile(
        &self,
        data: Vec<u8>,
        content_type: &str,
        profile_id: Uuid,
        touched_at_ms: i64,
    ) -> Result<Uuid, String> {
        let touched_at = DateTime::<Utc>::from_timestamp_millis(touched_at_ms)
            .ok_or_else(|| format!("invalid tempfile touched-at {touched_at_ms}"))?;
        let content = Content::bytes(data);
        let hash = content.hash().map_err(|error| error.to_string())?;
        let content = content.with_hash(hash.clone());
        let metadata = StorageMetadata::new(Bucket::Tempfile, content_type)
            .with_hash(hash)
            .with_profile_id(profile_id);
        let params = PutParams::new(content, metadata)
            .touched_at(Some(touched_at))
            .deduplicate(false);
        let result = self
            .storage
            .put(params)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result.object.id)
    }
}

#[async_trait::async_trait]
impl BinfileStorage for StorageFileBlobs {
    async fn put_export(&self, content: Vec<u8>, touched_at_ms: i64) -> Result<Uuid, String> {
        let touched_at = DateTime::<Utc>::from_timestamp_millis(touched_at_ms)
            .ok_or_else(|| format!("invalid export touched-at {touched_at_ms}"))?;
        let content = Content::bytes(content);
        let hash = content.hash().map_err(|error| error.to_string())?;
        let content = content.with_hash(hash.clone());
        let metadata = StorageMetadata::new(Bucket::Tempfile, "application/zip").with_hash(hash);
        let params = PutParams::new(content, metadata)
            .touched_at(Some(touched_at))
            .deduplicate(false);
        let result = self
            .storage
            .put(params)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result.object.id)
    }

    async fn read_object(&self, id: Uuid) -> Result<Option<StoredObject>, String> {
        let Some(object) = self
            .storage
            .get_object(id)
            .await
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        let data = self
            .storage
            .get_data(&object)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("storage object {id} is not readable"))?;
        Ok(Some(StoredObject {
            content_type: object.metadata.content_type.clone(),
            size: object.size,
            bucket: object.metadata.bucket.as_str().to_owned(),
            hash: object.metadata.hash.clone(),
            data,
        }))
    }
}

#[async_trait::async_trait]
impl BinfileImportStorage for StorageFileBlobs {
    async fn put_import_object(
        &self,
        content: Vec<u8>,
        content_type: &str,
        bucket: &str,
        touched_at_ms: i64,
    ) -> Result<Uuid, String> {
        let touched_at = DateTime::<Utc>::from_timestamp_millis(touched_at_ms)
            .ok_or_else(|| format!("invalid import touched-at {touched_at_ms}"))?;
        let bucket =
            Bucket::from_name(bucket).ok_or_else(|| format!("unknown storage bucket {bucket}"))?;
        let content = Content::bytes(content);
        let hash = content.hash().map_err(|error| error.to_string())?;
        let content = content.with_hash(hash.clone());
        let metadata = StorageMetadata::new(bucket, content_type).with_hash(hash);
        let params = PutParams::new(content, metadata)
            .touch(true)
            .touched_at(Some(touched_at))
            .deduplicate(true);
        let result = self
            .storage
            .put(params)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result.object.id)
    }
}

#[async_trait::async_trait]
impl FontAssetStore for StorageFileBlobs {
    async fn font_content_type(&self, id: Uuid) -> Result<Option<String>, String> {
        let object = self
            .storage
            .get_object(id)
            .await
            .map_err(|error| error.to_string())?;
        Ok(object.map(|object| object.metadata.content_type))
    }

    async fn font_data(&self, id: Uuid) -> Result<Option<Vec<u8>>, String> {
        let object = self
            .storage
            .get_object(id)
            .await
            .map_err(|error| error.to_string())?;
        let Some(object) = object else {
            return Ok(None);
        };
        self.storage
            .get_data(&object)
            .await
            .map_err(|error| error.to_string())
    }

    async fn put_temp_zip(
        &self,
        data: Vec<u8>,
        touched_at_ms: i64,
        profile_id: Uuid,
    ) -> Result<Uuid, String> {
        let touched_at = DateTime::<Utc>::from_timestamp_millis(touched_at_ms)
            .ok_or_else(|| format!("invalid archive touched-at {touched_at_ms}"))?;
        let content = Content::bytes(data);
        let hash = content.hash().map_err(|error| error.to_string())?;
        let content = content.with_hash(hash.clone());
        let metadata = StorageMetadata::new(Bucket::Tempfile, "application/zip")
            .with_hash(hash)
            .with_profile_id(profile_id);
        let params = PutParams::new(content, metadata)
            .touched_at(Some(touched_at))
            .deduplicate(true);
        let result = self
            .storage
            .put(params)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result.object.id)
    }

    async fn put_font_asset(
        &self,
        data: Vec<u8>,
        content_type: &str,
        profile_id: Uuid,
    ) -> Result<Uuid, String> {
        let content = Content::bytes(data);
        let hash = content.hash().map_err(|error| error.to_string())?;
        let content = content.with_hash(hash.clone());
        let metadata = StorageMetadata::new(Bucket::TeamFontVariant, content_type)
            .with_hash(hash)
            .with_profile_id(profile_id);
        let params = PutParams::new(content, metadata)
            .touch(true)
            .deduplicate(true);
        let result = self
            .storage
            .put(params)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result.object.id)
    }

    async fn read_upload_chunk(&self, id: Uuid) -> Result<Option<Vec<u8>>, String> {
        self.font_data(id).await
    }
}

#[async_trait::async_trait]
impl ProfileMediaStore for StorageFileBlobs {
    async fn put_profile_photo(&self, content: Vec<u8>) -> Result<Uuid, String> {
        let content = Content::bytes(content);
        let hash = content.hash().map_err(|error| error.to_string())?;
        let content = content.with_hash(hash.clone());
        let metadata = StorageMetadata::new(Bucket::Profile, "image/jpeg").with_hash(hash);
        let params = PutParams::new(content, metadata)
            .touch(true)
            .deduplicate(true);
        let result = self
            .storage
            .put(params)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result.object.id)
    }
}

#[async_trait::async_trait]
impl OrganizationLogoStore for StorageFileBlobs {
    async fn touch_object(&self, id: Uuid) -> Result<bool, String> {
        self.storage
            .touch(id)
            .await
            .map_err(|error| error.to_string())
    }

    async fn put_organization_logo(
        &self,
        content: Vec<u8>,
        content_type: &str,
        organization_id: Uuid,
    ) -> Result<Uuid, String> {
        let content = Content::bytes(content);
        let hash = content.hash().map_err(|error| error.to_string())?;
        let content = content.with_hash(hash.clone());
        let metadata = StorageMetadata::new(Bucket::Organization, content_type)
            .with_hash(hash)
            .with_organization_id(organization_id);
        let params = PutParams::new(content, metadata).deduplicate(true);
        let result = self
            .storage
            .put(params)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result.object.id)
    }
}

#[async_trait::async_trait]
impl FileMediaStore for StorageFileBlobs {
    async fn put_file_thumbnail(
        &self,
        content: Vec<u8>,
        content_type: &str,
    ) -> Result<Uuid, String> {
        self.put_media(Bucket::FileThumbnail, content, content_type)
            .await
    }

    async fn put_object_thumbnail(
        &self,
        content: Vec<u8>,
        content_type: &str,
    ) -> Result<Uuid, String> {
        self.put_media(Bucket::FileObjectThumbnail, content, content_type)
            .await
    }

    async fn put_file_media_object(
        &self,
        content: Vec<u8>,
        content_type: &str,
    ) -> Result<Uuid, String> {
        self.put_media(Bucket::FileMediaObject, content, content_type)
            .await
    }

    async fn put_upload_chunk(
        &self,
        content: Vec<u8>,
        content_type: &str,
        touched_at_ms: i64,
    ) -> Result<Uuid, String> {
        let touched_at = DateTime::<Utc>::from_timestamp_millis(touched_at_ms)
            .ok_or_else(|| format!("invalid chunk touched-at {touched_at_ms}"))?;
        let content = Content::bytes(content);
        let hash = content.hash().map_err(|error| error.to_string())?;
        let content = content.with_hash(hash.clone());
        let metadata = StorageMetadata::new(Bucket::UploadSession, content_type).with_hash(hash);
        let params = PutParams::new(content, metadata)
            .touched_at(Some(touched_at))
            .deduplicate(false);
        let result = self
            .storage
            .put(params)
            .await
            .map_err(|error| error.to_string())?;
        Ok(result.object.id)
    }
}

async fn file_blob_store(
    config: &Config,
    database: &Database,
) -> Result<Arc<StorageFileBlobs>, Box<dyn Error>> {
    let backend_name = config.objects_storage_backend();
    let default_backend = StorageBackend::from_name(backend_name).ok_or_else(|| {
        IoError::new(
            ErrorKind::InvalidInput,
            format!("unknown objects storage backend: {backend_name}"),
        )
    })?;
    let fs = FsStore::new(config.objects_storage_fs_directory());
    let mut storage = Storage::new(
        PgStorageRepository::new(database.clone()),
        default_backend,
        Arc::new(fs),
    );
    if let Some(s3) = S3Config::from_environment()? {
        storage = storage.with_store(Arc::new(S3Store::new(s3).await?));
    }
    Ok(Arc::new(StorageFileBlobs {
        storage: Arc::new(storage),
    }))
}

fn print_routes() {
    println!("  GET  /api/rpc/command/get-health");
    println!("  GET  /api/main/methods/get-profile");
    println!("  GET  /api/main/methods/get-teams");
    println!("  GET  /api/main/methods/get-projects");
    println!("  GET  /api/main/methods/get-team-recent-files");
    println!("  POST /api/main/methods/search-files");
    println!("  GET  /api/main/methods/get-font-variants");
    println!("  GET  /api/main/methods/get-team-members");
    println!("  GET  /api/main/methods/get-unread-comment-threads");
    println!("  GET  /api/main/methods/get-builtin-templates");
    println!("  GET  /api/main/methods/get-project-files");
    println!("  GET  /api/main/methods/get-all-projects");
    println!("  POST /api/main/methods/login-with-password");
    println!("  POST /api/main/methods/request-profile-recovery");
    println!("  POST /api/main/methods/recover-profile");
    println!("  POST /api/main/methods/prepare-register-profile");
    println!("  POST /api/main/methods/register-profile");
    println!("  POST /api/main/methods/verify-token");
    println!("  POST /api/main/methods/create-project");
    println!("  POST /api/main/methods/update-project-pin");
    println!("  POST /api/main/methods/rename-project");
    println!("  POST /api/main/methods/delete-project");
    println!("  POST /api/main/methods/update-profile");
    println!("  POST /api/main/methods/update-profile-password");
    println!("  POST /api/main/methods/update-profile-notifications");
    println!("  POST /api/main/methods/update-profile-props");
    println!("  POST /api/main/methods/update-profile-photo");
    println!("  POST /api/main/methods/delete-profile-photo");
    println!("  POST /api/main/methods/delete-profile");
    println!("  GET  /api/main/methods/get-subscription-usage");
    println!("  POST /api/main/methods/create-demo-profile");
    println!("  GET  /api/main/methods/get-subscription-warning");
    println!("  GET  /api/main/methods/get-nitrate-connectivity");
    println!("  GET  /api/main/methods/get-owned-organizations-summary");
    println!("  GET  /api/main/methods/get-nitrate-activation-code-request");
    println!("  POST /api/main/methods/redeem-nitrate-activation-code");
    println!("  POST /api/main/methods/add-profile-plugin");
    println!("  POST /api/main/methods/remove-profile-plugin");
    println!("  POST /api/main/methods/update-font");
    println!("  POST /api/main/methods/delete-font");
    println!("  POST /api/main/methods/delete-font-variant");
    println!("  POST /api/main/methods/download-font");
    println!("  POST /api/main/methods/download-font-family");
    println!("  POST /api/main/methods/send-user-feedback");
    println!("  POST /api/main/methods/request-email-change");
    println!("  GET  /api/main/methods/get-access-tokens");
    println!("  GET  /api/main/methods/get-current-mcp-token");
    println!("  POST /api/main/methods/create-access-token");
    println!("  POST /api/main/methods/delete-access-token");
    println!("  GET  /api/main/methods/get-error-reports");
    println!("  GET  /api/main/methods/get-error-report");
    println!("  GET  /api/main/methods/get-webhooks");
    println!("  POST /api/main/methods/create-webhook");
    println!("  POST /api/main/methods/update-webhook");
    println!("  POST /api/main/methods/delete-webhook");
    println!("  GET  /api/main/methods/get-team-info");
    println!("  GET  /api/main/methods/get-team-users");
    println!("  GET  /api/main/methods/get-team-invitations");
    println!("  POST /api/main/methods/create-team");
    println!("  POST /api/main/methods/update-team");
    println!("  POST /api/main/methods/update-team-photo");
    println!("  POST /api/main/methods/delete-team");
    println!("  POST /api/main/methods/update-team-member-role");
    println!("  POST /api/main/methods/delete-team-member");
    println!("  POST /api/main/methods/leave-team");
    println!("  POST /api/main/methods/update-team-invitation-role");
    println!("  POST /api/main/methods/delete-team-invitation");
    println!("  POST /api/main/methods/create-team-invitations");
    println!("  GET  /api/main/methods/get-team-invitation-token");
    println!("  POST /api/main/methods/rename-file");
    println!("  POST /api/main/methods/delete-file");
    println!("  POST /api/main/methods/duplicate-file");
    println!("  POST /api/main/methods/duplicate-project");
    println!("  POST /api/main/methods/move-files");
    println!("  GET  /api/main/methods/get-file-info");
    println!("  POST /api/main/methods/get-team-deleted-files");
    println!("  POST /api/main/methods/restore-deleted-team-files");
    println!("  POST /api/main/methods/permanently-delete-team-files");
    println!("  POST /api/main/methods/get-file");
    println!("  POST /api/main/methods/get-file-fragment");
}

fn cookie_policy(config: &Config) -> CookiePolicy {
    let mut cookie = CookiePolicy {
        name: config.auth_token_cookie_name().to_owned(),
        ..CookiePolicy::default()
    };
    if let Some(max_age) = config.auth_token_cookie_max_age() {
        cookie.max_age = max_age;
    }
    if let Some(max_age) = config.auth_token_cookie_max_age_absolute() {
        cookie.absolute_max_age = max_age;
    }
    cookie.secure = config.flags().contains("secure-session-cookies");
    cookie.strict = config.flags().contains("strict-session-cookies");
    cookie.cors = config.flags().contains("cors");
    cookie
}

fn missing(name: &'static str) -> IoError {
    IoError::new(ErrorKind::InvalidInput, format!("{name} is required"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_interval_never_busy_loops() {
        assert_eq!(refresh_interval(Duration::ZERO), Duration::from_millis(100));
        assert_eq!(
            refresh_interval(Duration::from_secs(30)),
            Duration::from_secs(30)
        );
    }

    fn temp_rlimit_path(tag: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "penpot-rlimit-{tag}-{}-{stamp}.edn",
            std::process::id()
        ))
    }

    #[test]
    fn an_invalid_rlimit_file_starts_empty_and_recovers() {
        let path = temp_rlimit_path("m305");
        std::fs::write(&path, "{:default [").expect("write");
        let table = initial_limit_table(&path).expect("an existing file keeps the watcher");
        assert!(table.is_empty());
        assert_eq!(table.refresh(), Duration::from_secs(5));

        std::fs::write(&path, "{:default [[:w :window \"1/m\"]]}").expect("rewrite");
        let file = std::fs::File::options()
            .write(true)
            .open(&path)
            .expect("open");
        file.set_modified(std::time::SystemTime::now() + Duration::from_secs(1))
            .expect("set mtime");
        let limiter = RateLimiter::new(table);
        assert!(limiter
            .reload_if_modified(&path.to_string_lossy())
            .expect("reload"));
        assert!(!limiter.table().limits_for("x").is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_missing_rlimit_file_keeps_the_stage_off() {
        let path = temp_rlimit_path("missing");
        assert!(initial_limit_table(&path).is_none());
    }
}
