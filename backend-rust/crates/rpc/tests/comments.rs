//! Comment commands through the real router (M34).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::auth::{
    AuthCommands, AuthProfile, CreatedSession, ProfileStore, SessionCreator,
};
use rpc::commands::comments::{
    CommentCommands, CommentFileData, CommentRef, CommentRow, CommentStore, CommentThreadRow,
    CommentUserRow, FileScope, NewComment, NewThread, ThreadRef,
};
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
const SECRET: &str = "comment-test-secret";
const EMAIL: &str = "user@example.com";
const PASSWORD: &str = "Penpot-test-123!";
const PROFILE: Uuid = Uuid::from_u128(1);
const SESSION: Uuid = Uuid::from_u128(2);
const FILE: Uuid = Uuid::from_u128(3);
const PAGE: Uuid = Uuid::from_u128(4);
const FRAME: Uuid = Uuid::from_u128(5);
const THREAD: Uuid = Uuid::from_u128(6);
const COMMENT: Uuid = Uuid::from_u128(7);
const MENTION: Uuid = Uuid::from_u128(8);
const OTHER_THREAD: Uuid = Uuid::from_u128(9);
const TEAM: Uuid = Uuid::from_u128(10);
const PROJECT: Uuid = Uuid::from_u128(11);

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

#[derive(Debug, Clone, PartialEq)]
enum Call {
    CreateThread {
        file_id: Uuid,
        page_id: Uuid,
        page_name: Option<String>,
        frame_id: Uuid,
        position: (f64, f64),
        content: String,
        mentions: Vec<Uuid>,
        now_ms: i64,
    },
    CreateComment {
        thread_id: Uuid,
        page_name: Option<String>,
        content: String,
        mentions: Vec<Uuid>,
        now_ms: i64,
    },
    TouchStatus {
        thread_id: Uuid,
        now_ms: i64,
    },
    Resolved {
        thread_id: Uuid,
        resolved: bool,
    },
    Position {
        thread_id: Uuid,
        position: (f64, f64),
        frame_id: Uuid,
        now_ms: i64,
    },
    Frame {
        thread_id: Uuid,
        frame_id: Uuid,
        now_ms: i64,
    },
    UpdateComment {
        comment_id: Uuid,
        page_name: Option<String>,
        content: String,
        mentions: Vec<Uuid>,
        now_ms: i64,
    },
    DeleteComment(Uuid),
    DeleteThread(Uuid),
    MarkRead(Vec<Uuid>, i64),
}

struct Store {
    member: bool,
    owner: bool,
    calls: Mutex<Vec<Call>>,
}

impl Store {
    fn member() -> Self {
        Self {
            member: true,
            owner: true,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn stranger() -> Self {
        Self {
            member: false,
            owner: false,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().expect("calls").clone()
    }
}

#[async_trait::async_trait]
impl CommentStore for Store {
    async fn file_permissions(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        assert_eq!(profile_id, PROFILE);
        assert_eq!(file_id, FILE);
        Ok(self.member.then_some(RoleFlags {
            is_owner: false,
            is_admin: false,
            can_edit: true,
        }))
    }

    async fn threads(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
    ) -> Result<Vec<CommentThreadRow>, Cause> {
        assert_eq!(profile_id, PROFILE);
        assert_eq!(file_id, FILE);
        Ok(vec![thread_row()])
    }

    async fn thread(
        &self,
        profile_id: Uuid,
        file_id: Uuid,
        thread_id: Uuid,
    ) -> Result<Option<CommentThreadRow>, Cause> {
        assert_eq!(profile_id, PROFILE);
        assert_eq!(file_id, FILE);
        Ok((thread_id == THREAD).then(thread_row))
    }

    async fn thread_ref(&self, thread_id: Uuid) -> Result<Option<ThreadRef>, Cause> {
        Ok((thread_id == THREAD).then_some(ThreadRef {
            id: THREAD,
            file_id: FILE,
            owner_id: PROFILE,
            page_id: PAGE,
        }))
    }

    async fn comments(&self, thread_id: Uuid) -> Result<Vec<CommentRow>, Cause> {
        assert_eq!(thread_id, THREAD);
        Ok(vec![comment_row()])
    }

    async fn comment_ref(&self, comment_id: Uuid) -> Result<Option<CommentRef>, Cause> {
        Ok((comment_id == COMMENT).then_some(CommentRef {
            id: COMMENT,
            thread_id: THREAD,
            owner_id: PROFILE,
            file_id: FILE,
        }))
    }

    async fn file_scope(&self, file_id: Uuid) -> Result<Option<FileScope>, Cause> {
        Ok((file_id == FILE).then_some(FileScope {
            team_id: TEAM,
            project_id: PROJECT,
        }))
    }

    async fn comment_users(
        &self,
        file_id: Uuid,
        profile_id: Uuid,
    ) -> Result<Vec<CommentUserRow>, Cause> {
        assert_eq!(file_id, FILE);
        assert_eq!(profile_id, PROFILE);
        Ok(vec![CommentUserRow {
            id: PROFILE,
            email: EMAIL.to_owned(),
            name: "Test User".to_owned(),
            fullname: "Test User".to_owned(),
            photo_id: None,
            is_active: true,
        }])
    }

    async fn create_thread(&self, input: NewThread<'_>) -> Result<CommentThreadRow, Cause> {
        self.calls.lock().expect("calls").push(Call::CreateThread {
            file_id: input.file_id,
            page_id: input.page_id,
            page_name: input.page_name.map(str::to_owned),
            frame_id: input.frame_id,
            position: input.position,
            content: input.content.to_owned(),
            mentions: input.mentions.to_vec(),
            now_ms: input.now_ms,
        });
        Ok(CommentThreadRow {
            id: input.id,
            file_id: input.file_id,
            owner_id: input.owner_id,
            page_id: input.page_id,
            page_name: input.page_name.map(str::to_owned),
            frame_id: Some(input.frame_id),
            seqn: 4,
            is_resolved: false,
            participants: Value::Set([Value::Uuid(input.owner_id)].into_iter().collect()),
            mentions: input.mentions.to_vec(),
            position_x: input.position.0,
            position_y: input.position.1,
            owner_fullname: Some("Test User".to_owned()),
            owner_email: Some(EMAIL.to_owned()),
            owner_photo_id: None,
            team_id: Uuid::from_u128(20),
            file_name: "File".to_owned(),
            project_id: Uuid::from_u128(21),
            content: input.content.to_owned(),
            count_comments: 1,
            count_unread_comments: 1,
            created_at_ms: input.now_ms,
            modified_at_ms: input.now_ms,
            comment_id: Some(input.comment_id),
        })
    }

    async fn create_comment(&self, input: NewComment<'_>) -> Result<CommentRow, Cause> {
        self.calls.lock().expect("calls").push(Call::CreateComment {
            thread_id: input.thread_id,
            page_name: input.page_name.map(str::to_owned),
            content: input.content.to_owned(),
            mentions: input.mentions.to_vec(),
            now_ms: input.now_ms,
        });
        Ok(CommentRow {
            id: input.id,
            thread_id: input.thread_id,
            file_id: Some(FILE),
            owner_id: input.owner_id,
            owner_fullname: Some("Test User".to_owned()),
            owner_email: Some(EMAIL.to_owned()),
            owner_photo_id: None,
            content: input.content.to_owned(),
            mentions: input.mentions.to_vec(),
            created_at_ms: input.now_ms,
            modified_at_ms: input.now_ms,
        })
    }

    async fn touch_thread_status(
        &self,
        profile_id: Uuid,
        thread_id: Uuid,
        now_ms: i64,
    ) -> Result<(), Cause> {
        assert_eq!(profile_id, PROFILE);
        self.calls
            .lock()
            .expect("calls")
            .push(Call::TouchStatus { thread_id, now_ms });
        Ok(())
    }

    async fn set_thread_resolved(&self, thread_id: Uuid, resolved: bool) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::Resolved {
            thread_id,
            resolved,
        });
        Ok(())
    }

    async fn update_thread_position(
        &self,
        thread_id: Uuid,
        position: (f64, f64),
        frame_id: Uuid,
        now_ms: i64,
    ) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::Position {
            thread_id,
            position,
            frame_id,
            now_ms,
        });
        Ok(())
    }

    async fn update_thread_frame(
        &self,
        thread_id: Uuid,
        frame_id: Uuid,
        now_ms: i64,
    ) -> Result<(), Cause> {
        self.calls.lock().expect("calls").push(Call::Frame {
            thread_id,
            frame_id,
            now_ms,
        });
        Ok(())
    }

    async fn update_comment(
        &self,
        comment_id: Uuid,
        profile_id: Uuid,
        content: &str,
        mentions: &[Uuid],
        page_name: Option<&str>,
        now_ms: i64,
    ) -> Result<bool, Cause> {
        assert_eq!(profile_id, PROFILE);
        self.calls.lock().expect("calls").push(Call::UpdateComment {
            comment_id,
            page_name: page_name.map(str::to_owned),
            content: content.to_owned(),
            mentions: mentions.to_vec(),
            now_ms,
        });
        Ok(self.owner)
    }

    async fn delete_comment(&self, comment_id: Uuid, profile_id: Uuid) -> Result<bool, Cause> {
        assert_eq!(profile_id, PROFILE);
        self.calls
            .lock()
            .expect("calls")
            .push(Call::DeleteComment(comment_id));
        Ok(self.owner)
    }

    async fn delete_thread(&self, thread_id: Uuid, profile_id: Uuid) -> Result<bool, Cause> {
        assert_eq!(profile_id, PROFILE);
        self.calls
            .lock()
            .expect("calls")
            .push(Call::DeleteThread(thread_id));
        Ok(self.owner)
    }

    async fn mark_threads_read(
        &self,
        profile_id: Uuid,
        thread_ids: &[Uuid],
        now_ms: i64,
    ) -> Result<(), Cause> {
        assert_eq!(profile_id, PROFILE);
        self.calls
            .lock()
            .expect("calls")
            .push(Call::MarkRead(thread_ids.to_vec(), now_ms));
        Ok(())
    }
}

fn profile() -> AuthProfile {
    AuthProfile {
        id: PROFILE,
        email: EMAIL.to_owned(),
        fullname: "Test User".to_owned(),
        password_hash: password::derive(PASSWORD).expect("derive"),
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

fn thread_row() -> CommentThreadRow {
    CommentThreadRow {
        id: THREAD,
        file_id: FILE,
        owner_id: PROFILE,
        page_id: PAGE,
        page_name: Some("Page 1".to_owned()),
        frame_id: Some(FRAME),
        seqn: 3,
        is_resolved: false,
        participants: Value::Set([Value::Uuid(PROFILE)].into_iter().collect()),
        mentions: vec![MENTION],
        position_x: 1.5,
        position_y: 2.5,
        owner_fullname: Some("Test User".to_owned()),
        owner_email: Some(EMAIL.to_owned()),
        owner_photo_id: None,
        team_id: Uuid::from_u128(20),
        file_name: "File".to_owned(),
        project_id: Uuid::from_u128(21),
        content: "Hello".to_owned(),
        count_comments: 2,
        count_unread_comments: 1,
        created_at_ms: NOW,
        modified_at_ms: NOW,
        comment_id: None,
    }
}

fn comment_row() -> CommentRow {
    CommentRow {
        id: COMMENT,
        thread_id: THREAD,
        file_id: Some(FILE),
        owner_id: PROFILE,
        owner_fullname: Some("Test User".to_owned()),
        owner_email: Some(EMAIL.to_owned()),
        owner_photo_id: None,
        content: "Hello".to_owned(),
        mentions: vec![MENTION],
        created_at_ms: NOW,
        modified_at_ms: NOW,
    }
}

fn app(store: Arc<Store>) -> Router {
    app_with_quotes(store, None)
}

/// Stand-in for the `get-file` read path: the requests use one page.
struct PageNames;

#[async_trait::async_trait]
impl CommentFileData for PageNames {
    async fn page_name(&self, file_id: Uuid, page_id: Uuid) -> Result<Option<String>, Cause> {
        assert_eq!(file_id, FILE);
        Ok((page_id == PAGE).then(|| "Page 1".to_owned()))
    }
}

fn app_with_quotes(store: Arc<Store>, quotes: Option<Arc<QuoteChecker>>) -> Router {
    let mut registry = Registry::new();
    let token = session::Token::new(SECRET).expect("token");
    AuthCommands {
        profiles: Arc::new(Profiles),
        sessions: Arc::new(NewSessions),
        token: token.clone(),
        cookie: session::CookiePolicy::default(),
        admins: std::collections::BTreeSet::new(),
        login_enabled: true,
        lockout: None,
    }
    .register(&mut registry);
    CommentCommands::new(store, Arc::new(PageNames))
        .with_clock(Arc::new(|| NOW))
        .with_quotes(quotes)
        .register(&mut registry);

    let resolver = TokenResolver::new(token, Arc::new(SessionRows))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    build_router(AppState::new(registry).with_resolver(Arc::new(resolver)))
}

fn login_request() -> Request<Body> {
    let body = transit::encode(&Value::map([
        (Value::kw("email"), Value::str(EMAIL)),
        (Value::kw("password"), Value::str(PASSWORD)),
    ]));
    Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/login-with-password")
        .header(header::CONTENT_TYPE, "application/transit+json")
        .body(Body::from(body))
        .expect("request")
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

fn get(uri: &str, cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::builder().method(Method::GET).uri(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::empty()).expect("request")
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
    let text = std::str::from_utf8(&bytes).expect("utf-8");
    transit::decode(text).unwrap_or_else(|error| panic!("bad transit `{text}`: {error}"))
}

async fn login_cookie(router: &Router) -> String {
    let response = send(router, login_request()).await;
    assert_eq!(response.status(), StatusCode::OK);
    response
        .headers()
        .get(header::SET_COOKIE)
        .expect("set-cookie")
        .to_str()
        .expect("ascii")
        .split(';')
        .next()
        .expect("cookie pair")
        .to_owned()
}

fn code(value: &Value) -> Option<&str> {
    value.get_kw("code").and_then(Value::as_keyword)
}

#[tokio::test]
async fn comment_reads_require_membership() {
    let router = app(Arc::new(Store::stranger()));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        get(
            &format!("/api/main/methods/get-comment-threads?file-id={FILE}"),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn get_comment_threads_returns_the_joined_row() {
    let store = Arc::new(Store::member());
    let router = app(Arc::clone(&store));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        get(
            &format!("/api/main/methods/get-comment-threads?file-id={FILE}"),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let rows = body(response).await;
    let threads = rows.items().expect("vector");
    let thread = threads.first().expect("thread");
    assert_eq!(thread.get_kw("id").and_then(Value::as_uuid), Some(THREAD));
    assert_eq!(
        thread.get_kw("page-name").and_then(Value::as_str),
        Some("Page 1")
    );
    assert_eq!(
        thread.get_kw("frame-id").and_then(Value::as_uuid),
        Some(FRAME)
    );
    assert_eq!(
        thread.get_kw("count-unread-comments"),
        Some(&Value::Integer(1))
    );
    let position = thread.get_kw("position").expect("position");
    assert_eq!(position.tag(), Some("point"));
    assert_eq!(position.get_kw("x"), Some(&Value::Double(1.5)));
    assert_eq!(position.get_kw("y"), Some(&Value::Double(2.5)));
}

#[tokio::test]
async fn get_comment_thread_answers_not_found_for_another_id() {
    let router = app(Arc::new(Store::member()));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        get(
            &format!("/api/main/methods/get-comment-thread?file-id={FILE}&id={OTHER_THREAD}"),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn get_comments_uses_the_thread_file_for_permissions() {
    let router = app(Arc::new(Store::member()));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        get(
            &format!("/api/main/methods/get-comments?thread-id={THREAD}"),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let rows = body(response).await;
    let items = rows.items().expect("vector");
    let comment = items.first().expect("comment");
    assert_eq!(comment.get_kw("id").and_then(Value::as_uuid), Some(COMMENT));
    assert_eq!(
        comment.get_kw("file-id").and_then(Value::as_uuid),
        Some(FILE)
    );
}

#[tokio::test]
async fn get_profiles_for_file_comments_lists_participants() {
    let router = app(Arc::new(Store::member()));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        get(
            &format!("/api/main/methods/get-profiles-for-file-comments?file-id={FILE}"),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let rows = body(response).await;
    let items = rows.items().expect("vector");
    let user = items.first().expect("user");
    assert_eq!(user.get_kw("email").and_then(Value::as_str), Some(EMAIL));
    assert_eq!(
        user.get_kw("name").and_then(Value::as_str),
        Some("Test User")
    );
}

#[tokio::test]
async fn create_comment_thread_forwards_the_position_and_mentions() {
    let store = Arc::new(Store::member());
    let router = app(Arc::clone(&store));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-comment-thread",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE)),
                (
                    Value::kw("position"),
                    Value::map([
                        (Value::kw("x"), Value::Double(10.0)),
                        (Value::kw("y"), Value::Integer(20)),
                    ]),
                ),
                (Value::kw("content"), Value::str("Hello")),
                (Value::kw("page-id"), Value::Uuid(PAGE)),
                (Value::kw("frame-id"), Value::Uuid(FRAME)),
                (
                    Value::kw("mentions"),
                    Value::Set([Value::Uuid(MENTION)].into_iter().collect()),
                ),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let thread = body(response).await;
    assert!(thread.get_kw("id").and_then(Value::as_uuid).is_some());
    assert!(thread
        .get_kw("comment-id")
        .and_then(Value::as_uuid)
        .is_some());

    let calls = store.calls();
    assert_eq!(
        calls,
        vec![Call::CreateThread {
            file_id: FILE,
            page_id: PAGE,
            page_name: Some("Page 1".to_owned()),
            frame_id: FRAME,
            position: (10.0, 20.0),
            content: "Hello".to_owned(),
            mentions: vec![MENTION],
            now_ms: NOW,
        }]
    );
}

#[derive(Default)]
struct QuotaRows {
    limits: BTreeMap<QuoteTarget, i64>,
    usage: BTreeMap<QuoteTarget, i64>,
    seen: Mutex<Vec<(QuoteTarget, QuoteRequest)>>,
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

    async fn usage(&self, target: QuoteTarget, request: &QuoteRequest) -> Result<i64, Cause> {
        self.seen.lock().expect("seen").push((target, *request));
        Ok(self.usage.get(&target).copied().unwrap_or(0))
    }
}

fn thread_request() -> Value {
    Value::map([
        (Value::kw("file-id"), Value::Uuid(FILE)),
        (
            Value::kw("position"),
            Value::map([
                (Value::kw("x"), Value::Double(10.0)),
                (Value::kw("y"), Value::Integer(20)),
            ]),
        ),
        (Value::kw("content"), Value::str("Hello")),
        (Value::kw("page-id"), Value::Uuid(PAGE)),
        (Value::kw("frame-id"), Value::Uuid(FRAME)),
    ])
}

#[tokio::test]
async fn create_comment_thread_checks_both_file_quotes() {
    let store = Arc::new(Store::member());
    let quotes = Arc::new(QuotaRows {
        limits: BTreeMap::from([
            (QuoteTarget::CommentThreadsPerFile, 10),
            (QuoteTarget::CommentsPerFile, 5),
        ]),
        usage: BTreeMap::from([(QuoteTarget::CommentsPerFile, 5)]),
        seen: Mutex::new(Vec::new()),
    });
    let router = app_with_quotes(
        Arc::clone(&store),
        Some(Arc::new(QuoteChecker::new(quotes))),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-comment-thread",
            Some(&cookie),
            thread_request(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(code(&body), Some("max-quote-reached"));
    assert_eq!(
        body.get_kw("target").and_then(Value::as_str),
        Some("comments-per-file")
    );
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn create_comment_rejects_when_the_comment_quote_is_reached() {
    let store = Arc::new(Store::member());
    let quotes = Arc::new(QuotaRows {
        limits: BTreeMap::from([(QuoteTarget::CommentsPerFile, 3)]),
        usage: BTreeMap::from([(QuoteTarget::CommentsPerFile, 3)]),
        seen: Mutex::new(Vec::new()),
    });
    let router = app_with_quotes(
        Arc::clone(&store),
        Some(Arc::new(QuoteChecker::new(quotes))),
    );
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-comment",
            Some(&cookie),
            Value::map([
                (Value::kw("thread-id"), Value::Uuid(THREAD)),
                (Value::kw("content"), Value::str("Reply")),
            ]),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(code(&body), Some("max-quote-reached"));
    assert_eq!(
        body.get_kw("target").and_then(Value::as_str),
        Some("comments-per-file")
    );
    assert!(store.calls().is_empty());
}

#[tokio::test]
async fn create_comment_thread_rejects_bad_positions_and_long_content() {
    let router = app(Arc::new(Store::member()));
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/create-comment-thread",
            Some(&cookie),
            Value::map([
                (Value::kw("file-id"), Value::Uuid(FILE)),
                (
                    Value::kw("position"),
                    Value::map([(Value::kw("x"), Value::str("left"))]),
                ),
                (Value::kw("content"), Value::str("Hello")),
                (Value::kw("page-id"), Value::Uuid(PAGE)),
                (Value::kw("frame-id"), Value::Uuid(FRAME)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));

    let response = send(
        &router,
        post(
            "/api/main/methods/create-comment",
            Some(&cookie),
            Value::map([
                (Value::kw("thread-id"), Value::Uuid(THREAD)),
                (Value::kw("content"), Value::str("a".repeat(751))),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("params-validation"));
}

#[tokio::test]
async fn update_and_delete_use_the_stored_ownership() {
    let store = Arc::new(Store {
        member: true,
        owner: false,
        calls: Mutex::new(Vec::new()),
    });
    let router = app(Arc::clone(&store));
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/update-comment",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(COMMENT)),
                (Value::kw("content"), Value::str("Edited")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("not-allowed"));

    let response = send(
        &router,
        post(
            "/api/main/methods/delete-comment-thread",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(THREAD))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&body(response).await), Some("not-allowed"));
}

#[tokio::test]
async fn update_comment_refreshes_the_cached_page_name() {
    let store = Arc::new(Store::member());
    let router = app(Arc::clone(&store));
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/update-comment",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(COMMENT)),
                (Value::kw("content"), Value::str("Edited")),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        store.calls(),
        vec![Call::UpdateComment {
            comment_id: COMMENT,
            page_name: Some("Page 1".to_owned()),
            content: "Edited".to_owned(),
            mentions: Vec::new(),
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn status_and_position_writes_use_the_request_clock() {
    let store = Arc::new(Store::member());
    let router = app(Arc::clone(&store));
    let cookie = login_cookie(&router).await;

    let response = send(
        &router,
        post(
            "/api/main/methods/update-comment-thread-status",
            Some(&cookie),
            Value::map([(Value::kw("id"), Value::Uuid(THREAD))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = send(
        &router,
        post(
            "/api/main/methods/update-comment-thread-position",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(THREAD)),
                (
                    Value::kw("position"),
                    Value::map([
                        (Value::kw("x"), Value::Double(3.0)),
                        (Value::kw("y"), Value::Double(4.0)),
                    ]),
                ),
                (Value::kw("frame-id"), Value::Uuid(FRAME)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = send(
        &router,
        post(
            "/api/main/methods/update-comment-thread",
            Some(&cookie),
            Value::map([
                (Value::kw("id"), Value::Uuid(THREAD)),
                (Value::kw("is-resolved"), Value::Bool(true)),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    assert_eq!(
        store.calls(),
        vec![
            Call::TouchStatus {
                thread_id: THREAD,
                now_ms: NOW + 1_000,
            },
            Call::Position {
                thread_id: THREAD,
                position: (3.0, 4.0),
                frame_id: FRAME,
                now_ms: NOW,
            },
            Call::Resolved {
                thread_id: THREAD,
                resolved: true,
            },
        ]
    );
}

#[tokio::test]
async fn create_comment_returns_the_author_fields() {
    let store = Arc::new(Store::member());
    let router = app(Arc::clone(&store));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/create-comment",
            Some(&cookie),
            Value::map([
                (Value::kw("thread-id"), Value::Uuid(THREAD)),
                (Value::kw("content"), Value::str("Second")),
                (
                    Value::kw("mentions"),
                    Value::Set([Value::Uuid(MENTION)].into_iter().collect()),
                ),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let comment = body(response).await;
    assert_eq!(
        comment.get_kw("content").and_then(Value::as_str),
        Some("Second")
    );
    assert_eq!(
        comment.get_kw("file-id").and_then(Value::as_uuid),
        Some(FILE)
    );
    assert_eq!(
        store.calls(),
        vec![Call::CreateComment {
            thread_id: THREAD,
            page_name: Some("Page 1".to_owned()),
            content: "Second".to_owned(),
            mentions: vec![MENTION],
            now_ms: NOW,
        }]
    );
}

#[tokio::test]
async fn mark_all_threads_as_read_passes_every_id() {
    let store = Arc::new(Store::member());
    let router = app(Arc::clone(&store));
    let cookie = login_cookie(&router).await;
    let response = send(
        &router,
        post(
            "/api/main/methods/mark-all-threads-as-read",
            Some(&cookie),
            Value::map([(
                Value::kw("threads"),
                Value::vector([Value::Uuid(THREAD), Value::Uuid(OTHER_THREAD)]),
            )]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        store.calls(),
        vec![Call::MarkRead(vec![THREAD, OTHER_THREAD], NOW + 1_000)]
    );
}
