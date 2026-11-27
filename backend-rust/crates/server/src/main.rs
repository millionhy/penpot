//! Runnable Rust backend for the M18 login slice, the M19/M20 dashboard
//! reads, M21/M22 project and file writes, M23 team trash, the M24 file
//! search and the M25 settings profile writes.
//!
//! It wires the generic RPC router to PostgreSQL, reads the same token secret
//! and cookie settings as the Clojure backend, and serves on port 6061 by
//! default.

use std::collections::BTreeSet;
use std::error::Error;
use std::io::{Error as IoError, ErrorKind};
use std::net::SocketAddr;
use std::sync::Arc;

use config::Config;
use db::{Database, DbOptions};
use pg::{
    PgDashboardStore, PgFileStore, PgProfileSettingsStore, PgProfileStore, PgProjectStore,
    PgSessionCreator, PgSessionStore,
};
use rpc::commands::auth::AuthCommands;
use rpc::commands::dashboard::DashboardCommands;
use rpc::commands::files::FileCommands;
use rpc::commands::profile::{ProfileCommands, DEFAULT_PROPS_MAX_SIZE};
use rpc::commands::projects::ProjectCommands;
use rpc::commands::templates::TemplatesCommands;
use rpc::{
    build_router, context_snapshot, AppState, AuthOptions, Command, CommandResult, Options,
    Registry, TokenResolver,
};
use session::{CookiePolicy, Token};
use transit::Value;

const DEFAULT_ADDR: &str = "127.0.0.1:6061";

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("backend-rust: {error}");
        std::process::exit(1);
    }
}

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

    AuthCommands {
        profiles: Arc::new(PgProfileStore::new(database.clone())),
        sessions: Arc::new(PgSessionCreator::new(database.clone())),
        token: token.clone(),
        cookie: cookie.clone(),
        admins,
        login_enabled: flags.contains("login") || flags.contains("login-with-password"),
    }
    .register(&mut registry);

    DashboardCommands {
        store: Arc::new(PgDashboardStore::new(database.clone())),
    }
    .register(&mut registry);

    let projects = project_store(&database);
    let deletion_delay = deletion_delay(&config);
    ProjectCommands::new(Arc::clone(&projects), config.tenant(), deletion_delay)
        .register(&mut registry);
    register_file_commands(
        &mut registry,
        &database,
        config.tenant(),
        projects,
        deletion_delay,
    );

    register_templates(&mut registry)?;

    register_profile_commands(&mut registry, &database, &config);

    let resolver = TokenResolver::new(token, Arc::new(PgSessionStore::new(database.clone())))
        .with_options(AuthOptions {
            cookie_name: cookie.name.clone(),
            idle_max_age: cookie.max_age,
        });
    let options = Options {
        client_header_check: flags.contains("client-header-check-middleware"),
        transit_readable: flags.contains("transit-readable-response"),
        ..Options::default()
    };

    let state = AppState::new(registry)
        .with_resolver(Arc::new(resolver))
        .with_public_uri(config.public_uri())
        .with_options(options);
    let app = build_router(state);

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
        _ = tokio::signal::ctrl_c() => {}
    }

    database.close().await;
    Ok(())
}

fn register_templates(registry: &mut Registry) -> Result<(), IoError> {
    TemplatesCommands::from_embedded()
        .map_err(|error| {
            IoError::new(
                ErrorKind::InvalidData,
                format!("cannot read onboarding templates: {error}"),
            )
        })?
        .register(registry);
    Ok(())
}

fn register_profile_commands(registry: &mut Registry, database: &Database, config: &Config) {
    let max_size = config
        .i64("profile-props-max-size")
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(DEFAULT_PROPS_MAX_SIZE);
    ProfileCommands::new(
        Arc::new(PgProfileSettingsStore::new(database.clone())),
        max_size,
    )
    .register(registry);
}

fn project_store(database: &Database) -> Arc<dyn rpc::commands::projects::ProjectStore> {
    Arc::new(PgProjectStore::new(database.clone()))
}

fn deletion_delay(config: &Config) -> std::time::Duration {
    config
        .duration("deletion-delay")
        .unwrap_or_else(|| std::time::Duration::from_hours(24 * 7))
}

fn register_file_commands(
    registry: &mut Registry,
    database: &Database,
    tenant: &str,
    projects: Arc<dyn rpc::commands::projects::ProjectStore>,
    deletion_delay: std::time::Duration,
) {
    FileCommands::new(
        Arc::new(PgFileStore::new(database.clone())),
        projects,
        tenant,
        deletion_delay,
    )
    .register(registry);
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
    println!("  POST /api/main/methods/create-project");
    println!("  POST /api/main/methods/update-project-pin");
    println!("  POST /api/main/methods/rename-project");
    println!("  POST /api/main/methods/delete-project");
    println!("  POST /api/main/methods/update-profile");
    println!("  POST /api/main/methods/update-profile-password");
    println!("  POST /api/main/methods/update-profile-notifications");
    println!("  POST /api/main/methods/update-profile-props");
    println!("  POST /api/main/methods/rename-file");
    println!("  POST /api/main/methods/delete-file");
    println!("  POST /api/main/methods/move-files");
    println!("  GET  /api/main/methods/get-file-info");
    println!("  POST /api/main/methods/get-team-deleted-files");
    println!("  POST /api/main/methods/restore-deleted-team-files");
    println!("  POST /api/main/methods/permanently-delete-team-files");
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
