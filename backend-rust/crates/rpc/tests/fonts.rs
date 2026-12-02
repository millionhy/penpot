//! Team font metadata writes through the real router (M100).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator, NO_PASSWORD,
};
use rpc::commands::dashboard::FontVariantRow;
use rpc::commands::files::UploadSessionChunks;
use rpc::commands::fonts::{FontAssetStore, FontCommands, FontStore, NewFontVariant};
use rpc::commands::projects::RoleFlags;
use rpc::errors::Cause;
use rpc::quotes::{QuoteChecker, QuoteRequest, QuoteStore, QuoteTarget};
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
const TTF: Uuid = Uuid::from_u128(6);
const OTF: Uuid = Uuid::from_u128(7);
const ARCHIVE: Uuid = Uuid::from_u128(8);
const UPLOAD: Uuid = Uuid::from_u128(9);
const CHUNK1: Uuid = Uuid::from_u128(10);
const CHUNK2: Uuid = Uuid::from_u128(11);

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
    inserted: Vec<NewFontVariant>,
}

struct Fonts {
    flags: Option<RoleFlags>,
    live_font: bool,
    live_variant: bool,
    variant: Option<FontVariantRow>,
    family: Vec<FontVariantRow>,
    font_team: Option<Uuid>,
    upload_ready: bool,
    subscription: Option<rpc::logical_deletion::TeamSubscription>,
    calls: Mutex<Calls>,
}

impl Fonts {
    fn editor() -> Self {
        Self {
            flags: Some(EDITOR),
            live_font: true,
            live_variant: true,
            variant: Some(font_variant()),
            family: vec![font_variant()],
            font_team: None,
            upload_ready: true,
            subscription: None,
            calls: Mutex::new(Calls::default()),
        }
    }

    fn calls(&self) -> std::sync::MutexGuard<'_, Calls> {
        self.calls.lock().expect("calls")
    }
}

fn font_variant() -> FontVariantRow {
    FontVariantRow {
        id: VARIANT,
        team_id: TEAM,
        profile_id: None,
        font_id: FONT,
        font_family: "Source Sans 3".to_owned(),
        font_weight: 400,
        font_style: "normal".to_owned(),
        variant_name: None,
        otf_file_id: Some(OTF),
        ttf_file_id: Some(TTF),
        woff1_file_id: None,
        woff2_file_id: None,
        created_at_ms: NOW,
        modified_at_ms: NOW,
    }
}

struct Assets {
    types: Mutex<Vec<(Uuid, String)>>,
    data: Mutex<Vec<(Uuid, Vec<u8>)>>,
    archives: Mutex<Vec<(Vec<u8>, i64, Uuid)>>,
    chunks: Mutex<Vec<(Uuid, Vec<u8>)>>,
    readings: Mutex<Vec<FontAssetWrite>>,
}

struct FontAssetWrite {
    id: Uuid,
    data: Vec<u8>,
    content_type: String,
    profile_id: Uuid,
}

impl Assets {
    fn new() -> Self {
        Self {
            types: Mutex::new(vec![
                (TTF, "font/ttf".to_owned()),
                (OTF, "font/otf".to_owned()),
            ]),
            data: Mutex::new(vec![
                (TTF, b"ttf-bytes".to_vec()),
                (OTF, b"otf-bytes".to_vec()),
            ]),
            archives: Mutex::new(Vec::new()),
            chunks: Mutex::new(vec![(CHUNK1, b"abc".to_vec()), (CHUNK2, b"defg".to_vec())]),
            readings: Mutex::new(Vec::new()),
        }
    }

    fn archives(&self) -> std::sync::MutexGuard<'_, Vec<(Vec<u8>, i64, Uuid)>> {
        self.archives.lock().expect("archives")
    }

    fn readings(&self) -> std::sync::MutexGuard<'_, Vec<FontAssetWrite>> {
        self.readings.lock().expect("readings")
    }
}

#[async_trait::async_trait]
impl FontAssetStore for Assets {
    async fn font_content_type(&self, id: Uuid) -> Result<Option<String>, String> {
        Ok(self
            .types
            .lock()
            .expect("types")
            .iter()
            .find(|(candidate, _)| *candidate == id)
            .map(|(_, content_type)| content_type.clone()))
    }

    async fn font_data(&self, id: Uuid) -> Result<Option<Vec<u8>>, String> {
        Ok(self
            .data
            .lock()
            .expect("data")
            .iter()
            .find(|(candidate, _)| *candidate == id)
            .map(|(_, bytes)| bytes.clone()))
    }

    async fn put_temp_zip(
        &self,
        data: Vec<u8>,
        touched_at_ms: i64,
        profile_id: Uuid,
    ) -> Result<Uuid, String> {
        self.archives
            .lock()
            .expect("archives")
            .push((data, touched_at_ms, profile_id));
        Ok(ARCHIVE)
    }

    async fn put_font_asset(
        &self,
        data: Vec<u8>,
        content_type: &str,
        profile_id: Uuid,
    ) -> Result<Uuid, String> {
        let id = match content_type {
            "font/otf" => OTF,
            "font/ttf" => TTF,
            _ => Uuid::from_u128(100 + data.len() as u128),
        };
        self.readings
            .lock()
            .expect("readings")
            .push(FontAssetWrite {
                id,
                data,
                content_type: content_type.to_owned(),
                profile_id,
            });
        Ok(id)
    }

    async fn read_upload_chunk(&self, id: Uuid) -> Result<Option<Vec<u8>>, String> {
        Ok(self
            .chunks
            .lock()
            .expect("chunks")
            .iter()
            .find(|(candidate, _)| *candidate == id)
            .map(|(_, bytes)| bytes.clone()))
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

    async fn team_subscription(
        &self,
        team_id: Uuid,
    ) -> Result<Option<rpc::logical_deletion::TeamSubscription>, Cause> {
        Ok((team_id == TEAM)
            .then(|| self.subscription.clone())
            .flatten())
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

    async fn font_variant(&self, id: Uuid) -> Result<Option<FontVariantRow>, Cause> {
        Ok(self.variant.clone().filter(|variant| variant.id == id))
    }

    async fn font_family(&self, _font_id: Uuid) -> Result<Vec<FontVariantRow>, Cause> {
        Ok(self.family.clone())
    }

    async fn upload_session_chunks(
        &self,
        session_id: Uuid,
        _profile_id: Uuid,
    ) -> Result<UploadSessionChunks, Cause> {
        if session_id != UPLOAD {
            return Ok(UploadSessionChunks::NotFound);
        }
        if !self.upload_ready {
            return Ok(UploadSessionChunks::MissingChunks {
                expected: 2,
                found: 1,
            });
        }
        Ok(UploadSessionChunks::Ready {
            total_chunks: 2,
            chunks: vec![(CHUNK1, 3), (CHUNK2, 4)],
        })
    }

    async fn font_variant_team(&self, _font_id: Uuid) -> Result<Option<Uuid>, Cause> {
        Ok(self.font_team)
    }

    async fn insert_font_variant(&self, variant: NewFontVariant) -> Result<FontVariantRow, Cause> {
        let row = FontVariantRow {
            id: variant.id,
            team_id: variant.team_id,
            profile_id: None,
            font_id: variant.font_id,
            font_family: variant.font_family.clone(),
            font_weight: variant.font_weight,
            font_style: variant.font_style.clone(),
            variant_name: variant.variant_name.clone(),
            otf_file_id: variant.otf_file_id,
            ttf_file_id: variant.ttf_file_id,
            woff1_file_id: variant.woff1_file_id,
            woff2_file_id: variant.woff2_file_id,
            created_at_ms: variant.created_at_ms,
            modified_at_ms: variant.created_at_ms,
        };
        self.calls.lock().expect("calls").inserted.push(variant);
        Ok(row)
    }
}

fn app(fonts: Fonts) -> (Router, Arc<Fonts>) {
    app_with_assets(fonts, None)
}

fn app_with_assets(fonts: Fonts, assets: Option<Arc<Assets>>) -> (Router, Arc<Fonts>) {
    app_with_limit(fonts, assets, 30 * 1024 * 1024)
}

fn app_with_limit(
    fonts: Fonts,
    assets: Option<Arc<Assets>>,
    font_max_file_size: usize,
) -> (Router, Arc<Fonts>) {
    app_with_quotes(fonts, assets, font_max_file_size, None)
}

fn app_with_quotes(
    fonts: Fonts,
    assets: Option<Arc<Assets>>,
    font_max_file_size: usize,
    quotes: Option<Arc<QuoteChecker>>,
) -> (Router, Arc<Fonts>) {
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
    let subscriptions = fonts.subscription.is_some();
    let fonts = Arc::new(fonts);
    let mut commands = FontCommands::new(
        fonts.clone(),
        std::time::Duration::from_millis(DELAY as u64),
    )
    .with_clock(Arc::new(|| NOW))
    .with_public_uri("http://localhost:3449/")
    .with_font_max_file_size(font_max_file_size)
    .with_quotes(quotes)
    .with_subscriptions(subscriptions);
    if let Some(assets) = assets {
        commands = commands.with_assets(assets);
    }
    commands.register(&mut registry);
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
async fn delete_font_uses_the_team_plan_retention() {
    let mut fonts = Fonts::editor();
    fonts.subscription = Some(rpc::logical_deletion::TeamSubscription {
        kind: "unlimited".to_owned(),
        status: "active".to_owned(),
    });
    let (router, fonts) = app(fonts);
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
    assert_eq!(
        fonts.calls().font_deletes,
        vec![(TEAM, FONT, NOW + 30 * 24 * 60 * 60 * 1000)]
    );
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
async fn delete_font_variant_keeps_the_global_delay_for_a_canceled_plan() {
    let mut fonts = Fonts::editor();
    fonts.subscription = Some(rpc::logical_deletion::TeamSubscription {
        kind: "enterprise".to_owned(),
        status: "canceled".to_owned(),
    });
    let (router, fonts) = app(fonts);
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

#[tokio::test]
async fn download_font_prefers_ttf_and_builds_the_name() {
    let (router, _) = app_with_assets(Fonts::editor(), Some(Arc::new(Assets::new())));
    let response = send(
        &router,
        post(
            "/api/main/methods/download-font",
            Some(&cookie()),
            Value::map([(Value::kw("id"), Value::Uuid(VARIANT))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(body.get_kw("id"), Some(&Value::Uuid(TTF)));
    let expected_uri = format!("http://localhost:3449/assets/by-id/{TTF}");
    assert_eq!(
        body.get_kw("uri").and_then(Value::as_str),
        Some(expected_uri.as_str())
    );
    assert_eq!(
        body.get_kw("name").and_then(Value::as_str),
        Some("Source Sans 3-400.ttf")
    );
}

#[tokio::test]
async fn download_font_falls_back_to_otf_and_adds_the_style_suffix() {
    let mut fonts = Fonts::editor();
    let mut variant = font_variant();
    variant.ttf_file_id = None;
    variant.font_style = "italic".to_owned();
    fonts.variant = Some(variant);
    let (router, _) = app_with_assets(fonts, Some(Arc::new(Assets::new())));
    let response = send(
        &router,
        post(
            "/api/main/methods/download-font",
            Some(&cookie()),
            Value::map([(Value::kw("id"), Value::Uuid(VARIANT))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(body.get_kw("id"), Some(&Value::Uuid(OTF)));
    assert_eq!(
        body.get_kw("name").and_then(Value::as_str),
        Some("Source Sans 3-400-italic.otf")
    );
}

#[tokio::test]
async fn download_font_is_not_found_for_a_missing_or_foreign_variant() {
    let mut fonts = Fonts::editor();
    fonts.variant = None;
    let (router, _) = app_with_assets(fonts, Some(Arc::new(Assets::new())));
    let response = send(
        &router,
        post(
            "/api/main/methods/download-font",
            Some(&cookie()),
            Value::map([(Value::kw("id"), Value::Uuid(VARIANT))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let mut fonts = Fonts::editor();
    fonts.flags = None;
    let (router, _) = app_with_assets(fonts, Some(Arc::new(Assets::new())));
    let response = send(
        &router,
        post(
            "/api/main/methods/download-font",
            Some(&cookie()),
            Value::map([(Value::kw("id"), Value::Uuid(VARIANT))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn download_font_is_not_found_without_a_stored_file() {
    let mut fonts = Fonts::editor();
    let mut variant = font_variant();
    variant.ttf_file_id = None;
    variant.otf_file_id = None;
    fonts.variant = Some(variant);
    let (router, _) = app_with_assets(fonts, Some(Arc::new(Assets::new())));
    let response = send(
        &router,
        post(
            "/api/main/methods/download-font",
            Some(&cookie()),
            Value::map([(Value::kw("id"), Value::Uuid(VARIANT))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn download_font_is_not_found_when_the_object_is_gone() {
    let assets = Assets {
        types: Mutex::new(Vec::new()),
        data: Mutex::new(Vec::new()),
        archives: Mutex::new(Vec::new()),
        chunks: Mutex::new(Vec::new()),
        readings: Mutex::new(Vec::new()),
    };
    let (router, _) = app_with_assets(Fonts::editor(), Some(Arc::new(assets)));
    let response = send(
        &router,
        post(
            "/api/main/methods/download-font",
            Some(&cookie()),
            Value::map([(Value::kw("id"), Value::Uuid(VARIANT))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn download_font_reports_missing_storage_wiring() {
    let (router, _) = app(Fonts::editor());
    let response = send(
        &router,
        post(
            "/api/main/methods/download-font",
            Some(&cookie()),
            Value::map([(Value::kw("id"), Value::Uuid(VARIANT))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("media-storage-unsupported")
    );
}

#[tokio::test]
async fn download_font_family_zips_every_variant() {
    let mut fonts = Fonts::editor();
    let mut second = font_variant();
    second.id = Uuid::from_u128(9);
    second.font_weight = 700;
    second.font_style = "italic".to_owned();
    second.ttf_file_id = None;
    fonts.family = vec![font_variant(), second];
    let assets = Arc::new(Assets::new());
    let (router, _) = app_with_assets(fonts, Some(Arc::clone(&assets)));

    let response = send(
        &router,
        post(
            "/api/main/methods/download-font-family",
            Some(&cookie()),
            Value::map([(Value::kw("font-id"), Value::Uuid(FONT))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(body.get_kw("id"), Some(&Value::Uuid(ARCHIVE)));
    assert_eq!(
        body.get_kw("name").and_then(Value::as_str),
        Some("Source Sans 3.zip")
    );

    let archives = assets.archives();
    assert_eq!(archives.len(), 1);
    let (archive, touched_at, profile_id) = &archives[0];
    assert_eq!(*touched_at, NOW + rpc::commands::fonts::FONT_ZIP_TTL_MS);
    assert_eq!(*profile_id, PROFILE);
    assert!(archive.starts_with(b"PK\x03\x04"));
    let text = String::from_utf8_lossy(archive);
    assert!(text.contains("Source Sans 3-400.ttf"), "{text}");
    assert!(text.contains("Source Sans 3-700-italic.otf"), "{text}");
}

#[tokio::test]
async fn download_font_family_is_not_found_for_an_empty_family() {
    let mut fonts = Fonts::editor();
    fonts.family = Vec::new();
    let (router, _) = app_with_assets(fonts, Some(Arc::new(Assets::new())));
    let response = send(
        &router,
        post(
            "/api/main/methods/download-font-family",
            Some(&cookie()),
            Value::map([(Value::kw("font-id"), Value::Uuid(FONT))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn download_font_family_needs_a_team_member() {
    let mut fonts = Fonts::editor();
    fonts.flags = None;
    let (router, _) = app_with_assets(fonts, Some(Arc::new(Assets::new())));
    let response = send(
        &router,
        post(
            "/api/main/methods/download-font-family",
            Some(&cookie()),
            Value::map([(Value::kw("font-id"), Value::Uuid(FONT))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn download_font_family_is_not_found_when_a_variant_has_no_file() {
    let mut fonts = Fonts::editor();
    let mut variant = font_variant();
    variant.ttf_file_id = None;
    variant.otf_file_id = None;
    fonts.family = vec![variant];
    let (router, _) = app_with_assets(fonts, Some(Arc::new(Assets::new())));
    let response = send(
        &router,
        post(
            "/api/main/methods/download-font-family",
            Some(&cookie()),
            Value::map([(Value::kw("font-id"), Value::Uuid(FONT))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

fn create_font_params() -> Value {
    Value::map([
        (Value::kw("team-id"), Value::Uuid(TEAM)),
        (Value::kw("font-id"), Value::Uuid(FONT)),
        (Value::kw("font-family"), Value::str("Source Sans 3")),
        (Value::kw("font-weight"), Value::Integer(400)),
        (Value::kw("font-style"), Value::str("normal")),
        (
            Value::kw("uploads"),
            Value::map([(Value::str("font/ttf"), Value::Uuid(UPLOAD))]),
        ),
    ])
}

#[tokio::test]
async fn create_font_variant_assembles_chunks_and_inserts_the_row() {
    let assets = Arc::new(Assets::new());
    let (router, fonts) = app_with_assets(Fonts::editor(), Some(Arc::clone(&assets)));
    let response = send(
        &router,
        post(
            "/api/main/methods/create-font-variant",
            Some(&cookie()),
            create_font_params(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("font-family").and_then(Value::as_str),
        Some("Source Sans 3")
    );
    assert_eq!(
        body.get_kw("ttf-file-id").and_then(Value::as_uuid),
        Some(TTF)
    );
    let calls = fonts.calls();
    assert_eq!(calls.inserted.len(), 1);
    assert_eq!(calls.inserted[0].created_at_ms, NOW);
    assert_eq!(calls.inserted[0].font_weight, 400);
    assert_eq!(calls.inserted[0].ttf_file_id, Some(TTF));
    let readings = assets.readings();
    assert_eq!(readings.len(), 1);
    assert_eq!(readings[0].id, TTF);
    assert_eq!(readings[0].profile_id, PROFILE);
    assert_eq!(readings[0].data, b"abcdefg".to_vec());
    assert_eq!(readings[0].content_type, "font/ttf");
}

#[derive(Default)]
struct QuotaRows {
    limits: BTreeMap<QuoteTarget, i64>,
    usage: BTreeMap<QuoteTarget, i64>,
    seen: Mutex<Vec<QuoteTarget>>,
}

#[async_trait::async_trait]
impl QuoteStore for QuotaRows {
    async fn limit(
        &self,
        target: QuoteTarget,
        _request: &QuoteRequest,
    ) -> Result<Option<i64>, Cause> {
        Ok(self.limits.get(&target).copied())
    }

    async fn usage(&self, target: QuoteTarget, _request: &QuoteRequest) -> Result<i64, Cause> {
        self.seen.lock().expect("seen").push(target);
        Ok(self.usage.get(&target).copied().unwrap_or(0))
    }
}

#[tokio::test]
async fn create_font_variant_rejects_when_the_font_quote_is_reached() {
    let assets = Arc::new(Assets::new());
    let quotes = Arc::new(QuotaRows {
        limits: BTreeMap::from([(QuoteTarget::FontVariantsPerTeam, 1)]),
        usage: BTreeMap::from([(QuoteTarget::FontVariantsPerTeam, 1)]),
        seen: Mutex::new(Vec::new()),
    });
    let (router, fonts) = app_with_quotes(
        Fonts::editor(),
        Some(Arc::clone(&assets)),
        30 * 1024 * 1024,
        Some(Arc::new(QuoteChecker::new(quotes))),
    );
    let response = send(
        &router,
        post(
            "/api/main/methods/create-font-variant",
            Some(&cookie()),
            create_font_params(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(code(&body), Some("max-quote-reached"));
    assert_eq!(
        body.get_kw("target").and_then(Value::as_str),
        Some("font-variants-per-team")
    );
    assert!(fonts.calls().inserted.is_empty());
    assert!(assets.readings().is_empty());
}

#[tokio::test]
async fn create_font_variant_passes_when_the_font_quote_has_room() {
    let assets = Arc::new(Assets::new());
    let quotes = Arc::new(QuotaRows {
        limits: BTreeMap::from([(QuoteTarget::FontVariantsPerTeam, 2)]),
        usage: BTreeMap::from([(QuoteTarget::FontVariantsPerTeam, 1)]),
        seen: Mutex::new(Vec::new()),
    });
    let (router, fonts) = app_with_quotes(
        Fonts::editor(),
        Some(Arc::clone(&assets)),
        30 * 1024 * 1024,
        Some(Arc::new(QuoteChecker::new(quotes))),
    );
    let response = send(
        &router,
        post(
            "/api/main/methods/create-font-variant",
            Some(&cookie()),
            create_font_params(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(fonts.calls().inserted.len(), 1);
}

#[tokio::test]
async fn create_font_variant_rejects_bad_params_and_foreign_fonts() {
    let mut fonts = Fonts::editor();
    fonts.font_team = Some(Uuid::from_u128(99));
    let (router, _) = app_with_assets(fonts, Some(Arc::new(Assets::new())));

    let response = send(
        &router,
        post(
            "/api/main/methods/create-font-variant",
            Some(&cookie()),
            create_font_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // A weight outside the allowed set fails schema validation first.
    let (router, fonts) = app_with_assets(Fonts::editor(), Some(Arc::new(Assets::new())));
    let mut params = create_font_params();
    let Value::Map(map) = &mut params else {
        panic!("map");
    };
    map.insert(Value::kw("font-weight"), Value::Integer(450));
    let response = send(
        &router,
        post(
            "/api/main/methods/create-font-variant",
            Some(&cookie()),
            params,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));

    // A non-font media type is rejected after the permission check.
    let mut params = create_font_params();
    let Value::Map(map) = &mut params else {
        panic!("map");
    };
    map.insert(
        Value::kw("uploads"),
        Value::map([(Value::str("image/png"), Value::Uuid(UPLOAD))]),
    );
    let response = send(
        &router,
        post(
            "/api/main/methods/create-font-variant",
            Some(&cookie()),
            params,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("media-type-not-allowed"));
    assert!(fonts.calls().inserted.is_empty());
}

#[tokio::test]
async fn create_font_variant_rejects_oversized_fonts_and_missing_chunks() {
    let (router, _) = app_with_limit(Fonts::editor(), Some(Arc::new(Assets::new())), 1);
    let response = send(
        &router,
        post(
            "/api/main/methods/create-font-variant",
            Some(&cookie()),
            create_font_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        code(&body(response).await),
        Some("font-max-file-size-reached")
    );

    let mut fonts = Fonts::editor();
    fonts.upload_ready = false;
    let (router, _) = app_with_assets(fonts, Some(Arc::new(Assets::new())));
    let response = send(
        &router,
        post(
            "/api/main/methods/create-font-variant",
            Some(&cookie()),
            create_font_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("missing-chunks"));
}
