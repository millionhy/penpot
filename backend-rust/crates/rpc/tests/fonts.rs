//! Team font metadata writes through the real router (M100).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator, NO_PASSWORD,
};
use rpc::commands::fonts::{FontCommands, FontStore};
use rpc::commands::projects::RoleFlags;
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const DELAY: i64 = 7 * 24 * 60 * 60 * 1000;
const SECRET: &str = "fonts-test-secret";
const EMAIL: &str = "user@example.com";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const TEAM: Uuid = Uuid::from_u128(3);
const FONT: Uuid = Uuid::from_u128(4);
const VARIANT: Uuid = Uuid::from_u128(5);

const EDITOR: RoleFlags = RoleFlags {
    is_owner: false,
    is_admin: false,
    can_edit: true,
};
const VIEWER: RoleFlags = RoleFlags {
    is_owner: false,
    is_admin: false,
    can_edit: false,
};

struct Profiles;

#[async_trait::async_trait]
impl ProfileStore for Profiles {
    async fn find_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause> {
        Ok((email == EMAIL).then(profile))
    }

    async fn read(&self, id: Uuid) -> Result<Option<AuthProfile>, Cause> {
        Ok((id == PROFILE).then(profile))
    }
}

struct NewSessions;

#[async_trait::async_trait]
impl SessionCreator for NewSessions {
    async fn create_session(
        &self,
        _profile_id: Uuid,
        _user_agent: Option<&str>,
    ) -> Result<CreatedSession, Cause> {
        Ok(CreatedSession {
            id: SESSION,
            created_at_ms: NOW,
            modified_at_ms: NOW,
        })
    }
}

struct SessionRows;

#[async_trait::async_trait]
impl SessionStore for SessionRows {
    async fn read_session(&self, id: Uuid) -> Result<Option<SessionRecord>, Cause> {
        Ok((id == SESSION).then_some(SessionRecord {
            id: SESSION,
            profile_id: PROFILE,
            modified_at_ms: NOW,
        }))
    }
}

fn profile() -> AuthProfile {
    AuthProfile {
        id: PROFILE,
        email: EMAIL.to_owned(),
        fullname: "Test User".to_owned(),
        password_hash: NO_PASSWORD.to_owned(),
        is_active: true,
        is_blocked: false,
        is_demo: false,
        is_muted: false,
        photo_id: None,
        lang: None,
        theme: None,
        auth_backend: Some("penpot".to_owned()),
        default_project_id: None,
        default_team_id: None,
        created_at_ms: NOW,
        modified_at_ms: NOW,
        props: Value::map([]),
    }
}

#[derive(Default)]
struct Calls {
    renames: Vec<(Uuid, Uuid, String)>,
    font_deletes: Vec<(Uuid, Uuid, i64)>,
    variant_deletes: Vec<(Uuid, Uuid, i64)>,
}

struct Fonts {
    flags: Option<RoleFlags>,
    live_font: bool,
    live_variant: bool,
    calls: Mutex<Calls>,
}

impl Fonts {
    fn editor() -> Self {
        Self {
            flags: Some(EDITOR),
            live_font: true,
            live_variant: true,
            calls: Mutex::new(Calls::default()),
        }
    }

    fn calls(&self) -> std::sync::MutexGuard<'_, Calls> {
        self.calls.lock().expect("calls")
    }
}

#[async_trait::async_trait]
impl FontStore for Fonts {
    async fn team_permissions(
        &self,
        _profile_id: Uuid,
        _team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        Ok(self.flags)
    }

    async fn rename_font_family(
        &self,
        team_id: Uuid,
        font_id: Uuid,
        name: &str,
    ) -> Result<u64, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .renames
            .push((team_id, font_id, name.to_owned()));
        Ok(1)
    }

    async fn delete_font(
        &self,
        team_id: Uuid,
        font_id: Uuid,
        deleted_at_ms: i64,
    ) -> Result<bool, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .font_deletes
            .push((team_id, font_id, deleted_at_ms));
        Ok(self.live_font)
    }

    async fn delete_font_variant(
        &self,
        team_id: Uuid,
        variant_id: Uuid,
        deleted_at_ms: i64,
    ) -> Result<bool, Cause> {
        self.calls.lock().expect("calls").variant_deletes.push((
            team_id,
            variant_id,
            deleted_at_ms,
        ));
        Ok(self.live_variant)
    }
}

fn app(fonts: Fonts) -> (Router, Arc<Fonts>) {
    let mut registry = Registry::new();
    let token = session::Token::new(SECRET).expect("token");
    AuthCommands {
        profiles: Arc::new(Profiles),
        sessions: Arc::new(NewSessions),
        token: token.clone(),
        cookie: session::CookiePolicy::default(),
        admins: BTreeSet::new(),
        login_enabled: true,
        lockout: None,
    }
    .register(&mut registry);
    let fonts = Arc::new(fonts);
    FontCommands::new(
        fonts.clone(),
        std::time::Duration::from_millis(DELAY as u64),
    )
    .with_clock(Arc::new(|| NOW))
    .register(&mut registry);
    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    (
        build_router(AppState::new(registry).with_resolver(Arc::new(resolver))),
        fonts,
    )
}

fn cookie() -> String {
    let token = session::Token::new(SECRET).expect("token");
    let claims = session::SessionClaims {
        iss: Some(session::AUTHENTICATION_ISSUER.to_owned()),
        aud: Some(session::PENPOT_AUDIENCE.to_owned()),
        sid: Some(SESSION),
        iat_ms: Some(NOW),
        uid: Some(PROFILE),
        ..session::SessionClaims::default()
    };
    format!(
        "auth-token={}",
        token.encode_at(&claims, NOW).expect("session token")
    )
}

fn post(uri: &str, cookie: Option<&str>, params: Value) -> Request<Body> {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/transit+json");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request
        .body(Body::from(transit::encode(&params)))
        .expect("request")
}

async fn send(router: &Router, request: Request<Body>) -> Response<Body> {
    router.clone().oneshot(request).await.expect("response")
}

async fn body(response: Response<Body>) -> Value {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    if bytes.is_empty() {
        return Value::Nil;
    }
    let text = std::str::from_utf8(&bytes).expect("utf-8");
    transit::decode(text).unwrap_or_else(|error| panic!("bad transit `{text}`: {error}"))
}

fn code(value: &Value) -> Option<&str> {
    value.get_kw("code").and_then(Value::as_keyword)
}

#[tokio::test]
async fn update_font_renames_the_family_of_the_team() {
    let (router, fonts) = app(Fonts::editor());
    let response = send(
        &router,
        post(
            "/api/main/methods/update-font",
            Some(&cookie()),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("id"), Value::Uuid(FONT)),
                (Value::kw("name"), Value::str("Source Sans 3")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        fonts.calls().renames,
        vec![(TEAM, FONT, "Source Sans 3".to_owned())]
    );
}

#[tokio::test]
async fn update_font_rejects_a_foreign_character_before_writing() {
    let (router, fonts) = app(Fonts::editor());
    let response = send(
        &router,
        post(
            "/api/main/methods/update-font",
            Some(&cookie()),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("id"), Value::Uuid(FONT)),
                (Value::kw("name"), Value::str("Bad/Name")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
    assert!(fonts.calls().renames.is_empty());
}

#[tokio::test]
async fn delete_font_stamps_the_configured_delay() {
    let (router, fonts) = app(Fonts::editor());
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-font",
            Some(&cookie()),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("id"), Value::Uuid(FONT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(fonts.calls().font_deletes, vec![(TEAM, FONT, NOW + DELAY)]);
}

#[tokio::test]
async fn delete_font_answers_not_found_when_no_variant_is_live() {
    let mut fonts = Fonts::editor();
    fonts.live_font = false;
    let (router, _) = app(fonts);
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-font",
            Some(&cookie()),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("id"), Value::Uuid(FONT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn delete_font_variant_soft_deletes_the_row() {
    let (router, fonts) = app(Fonts::editor());
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-font-variant",
            Some(&cookie()),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("id"), Value::Uuid(VARIANT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        fonts.calls().variant_deletes,
        vec![(TEAM, VARIANT, NOW + DELAY)]
    );
}

#[tokio::test]
async fn delete_font_variant_answers_not_found_for_a_missing_row() {
    let mut fonts = Fonts::editor();
    fonts.live_variant = false;
    let (router, _) = app(fonts);
    let response = send(
        &router,
        post(
            "/api/main/methods/delete-font-variant",
            Some(&cookie()),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("id"), Value::Uuid(VARIANT)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn font_writes_need_edition_rights() {
    for flags in [Some(VIEWER), None] {
        let mut fonts = Fonts::editor();
        fonts.flags = flags;
        let (router, fonts) = app(fonts);
        for (uri, params) in [
            (
                "/api/main/methods/update-font",
                Value::map([
                    (Value::kw("team-id"), Value::Uuid(TEAM)),
                    (Value::kw("id"), Value::Uuid(FONT)),
                    (Value::kw("name"), Value::str("Inter")),
                ]),
            ),
            (
                "/api/main/methods/delete-font",
                Value::map([
                    (Value::kw("team-id"), Value::Uuid(TEAM)),
                    (Value::kw("id"), Value::Uuid(FONT)),
                ]),
            ),
            (
                "/api/main/methods/delete-font-variant",
                Value::map([
                    (Value::kw("team-id"), Value::Uuid(TEAM)),
                    (Value::kw("id"), Value::Uuid(VARIANT)),
                ]),
            ),
        ] {
            let response = send(&router, post(uri, Some(&cookie()), params)).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
        }
        assert!(fonts.calls().renames.is_empty());
        assert!(fonts.calls().font_deletes.is_empty());
        assert!(fonts.calls().variant_deletes.is_empty());
    }
}

#[tokio::test]
async fn unauthenticated_font_writes_need_a_session() {
    let (router, fonts) = app(Fonts::editor());
    for (uri, params) in [
        (
            "/api/main/methods/update-font",
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("id"), Value::Uuid(FONT)),
                (Value::kw("name"), Value::str("Inter")),
            ]),
        ),
        (
            "/api/main/methods/delete-font",
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("id"), Value::Uuid(FONT)),
            ]),
        ),
        (
            "/api/main/methods/delete-font-variant",
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (Value::kw("id"), Value::Uuid(VARIANT)),
            ]),
        ),
    ] {
        let response = send(&router, post(uri, None, params)).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(
            code(&body(response).await),
            Some("authentication-required"),
            "{uri}"
        );
    }
    assert!(fonts.calls().renames.is_empty());
}
