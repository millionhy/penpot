//! `/ws/notifications` wiring for the runnable server.
//!
//! `app.http.websocket` authenticates the upgrade with the same `auth-token`
//! cookie as RPC, then checks team and file read permissions before a socket
//! subscribes. The protocol and transport already live in the `ws` crate; this
//! module supplies the two boundaries it leaves open.

use std::sync::Arc;

use axum::http::HeaderMap;
use axum::Router;
use config::Config;
use db::Database;
use pg::{PgFileStore, PgSessionStore, PgTeamStore};
use rpc::commands::files::FileStore;
use rpc::commands::teams::TeamStore;
use rpc::{AuthOptions, SessionResolver, TokenResolver};
use session::{CookiePolicy, Token};
use uuid::Uuid;
use ws::{AccessControl, InMemoryBus, RedisBus, RedisBusClient, WebSocketAuth, WsError, WsState};

/// Session-cookie identity for one upgrade request.
pub struct SocketAuth {
    resolver: Arc<TokenResolver>,
}

#[async_trait::async_trait]
impl WebSocketAuth for SocketAuth {
    async fn profile(&self, headers: &HeaderMap, session_id: Uuid) -> ws::Result<Option<Uuid>> {
        let identity = self
            .resolver
            .resolve(headers, Some(session_id))
            .await
            .map_err(|cause| WsError::Bus(format!("session lookup failed: {cause:?}")))?;
        Ok(identity.profile_id)
    }
}

/// Team and file read checks backed by the RPC stores.
pub struct SocketAccess {
    files: Arc<dyn FileStore>,
    teams: Arc<dyn TeamStore>,
}

#[async_trait::async_trait]
impl AccessControl for SocketAccess {
    async fn can_subscribe_team(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> ws::Result<Option<Uuid>> {
        match self.teams.team_permissions(profile_id, team_id).await {
            Ok(Some(_)) => Ok(None),
            Ok(None) => Err(WsError::AccessDenied(format!("team {team_id}"))),
            Err(cause) => Err(WsError::Bus(format!("team lookup failed: {cause:?}"))),
        }
    }

    async fn can_subscribe_file(&self, profile_id: Uuid, file_id: Uuid) -> ws::Result<()> {
        match self.files.file_permissions(profile_id, file_id).await {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(WsError::AccessDenied(format!("file {file_id}"))),
            Err(cause) => Err(WsError::Bus(format!("file lookup failed: {cause:?}"))),
        }
    }
}

/// Build the notification router.
///
/// Redis carries the msgbus topics in a multi-node deployment. When it is
/// unreachable the server keeps the endpoint usable on a single node with the
/// in-memory bus and prints a warning.
pub async fn build_notifications_router(
    config: &Config,
    database: &Database,
    token: Token,
    cookie: &CookiePolicy,
) -> Router {
    let bus: Arc<dyn RedisBus> =
        match RedisBusClient::connect(config.redis_uri(), config.tenant()).await {
            Ok(client) => Arc::new(client),
            Err(error) => {
                eprintln!("backend-rust: /ws/notifications uses the in-memory bus: {error}");
                Arc::new(InMemoryBus::new(config.tenant()))
            }
        };
    let resolver = TokenResolver::new(token, Arc::new(PgSessionStore::new(database.clone())))
        .with_options(AuthOptions {
            cookie_name: cookie.name.clone(),
            idle_max_age: cookie.max_age,
        });
    let access = SocketAccess {
        files: Arc::new(PgFileStore::new(database.clone())),
        teams: Arc::new(PgTeamStore::new(database.clone())),
    };
    let state = WsState::new(
        bus,
        Arc::new(access),
        Arc::new(SocketAuth {
            resolver: Arc::new(resolver),
        }),
    );
    ws::build_router(state)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt as _;

    use super::*;

    fn database() -> Database {
        Database::connect(db::DbOptions::new(
            "postgres://penpot:penpot@127.0.0.1:9/penpot",
        ))
        .expect("lazy pool")
    }

    async fn router() -> Router {
        // Port 9 refuses immediately, so the endpoint falls back to the
        // in-memory bus without waiting on DNS.
        let config =
            Config::from_env([("PENPOT_REDIS_URI", "redis://127.0.0.1:9/0")]).expect("config");
        let database = database();
        let token = Token::new("test-secret").expect("token");
        build_notifications_router(&config, &database, token, &CookiePolicy::default()).await
    }

    #[tokio::test]
    async fn missing_session_id_is_a_bad_request() {
        let response = router()
            .await
            .oneshot(
                Request::builder()
                    .uri("/ws/notifications")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn missing_cookie_is_unauthorized() {
        let response = router()
            .await
            .oneshot(
                Request::builder()
                    .uri(format!("/ws/notifications?session-id={}", Uuid::new_v4()))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
