//! Route tests for the public `get-view-only-bundle` command.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use rpc::commands::dashboard::{FontVariantRow, TeamMemberRow};
use rpc::commands::files::{FileBundleRow, FileDataBackend, FileFragmentRow};
use rpc::commands::projects::RoleFlags;
use rpc::commands::viewer::{
    LibraryRow, ShareLinkRow, ViewerCommands, ViewerGrant, ViewerPermissions, ViewerProjectRow,
    ViewerStore, ViewerTeamRow,
};
use rpc::errors::Cause;
use rpc::{
    build_router, AppState, AuthOptions, Registry, SessionRecord, SessionStore, TokenResolver,
};
use tower::ServiceExt;
use transit::{Map, Value};
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;
const SECRET: &str = "viewer-test-secret";
const PROFILE: Uuid = Uuid::from_u128(1);
const OTHER_PROFILE: Uuid = Uuid::from_u128(2);
const SESSION: Uuid = Uuid::from_u128(3);
const TEAM: Uuid = Uuid::from_u128(4);
const PROJECT: Uuid = Uuid::from_u128(5);
const FILE: Uuid = Uuid::from_u128(6);
const OTHER_FILE: Uuid = Uuid::from_u128(7);
const LIBRARY: Uuid = Uuid::from_u128(8);
const SHARE_OWN: Uuid = Uuid::from_u128(9);
const SHARE_OTHER: Uuid = Uuid::from_u128(10);
const PAGE_ONE: Uuid = Uuid::from_u128(11);
const PAGE_TWO: Uuid = Uuid::from_u128(12);
const LIBRARY_PAGE: Uuid = Uuid::from_u128(13);
const COMPONENT: Uuid = Uuid::from_u128(14);
const UNUSED_COMPONENT: Uuid = Uuid::from_u128(15);
const MAIN_INSTANCE: Uuid = Uuid::from_u128(16);
const PRIMARY_FRAGMENT: Uuid = Uuid::from_u128(17);
const LIBRARY_FRAGMENT: Uuid = Uuid::from_u128(18);
const FONT: Uuid = Uuid::from_u128(19);

struct Sessions;

#[async_trait::async_trait]
impl SessionStore for Sessions {
    async fn read_session(&self, id: Uuid) -> Result<Option<SessionRecord>, Cause> {
        Ok((id == SESSION).then_some(SessionRecord {
            id: SESSION,
            profile_id: PROFILE,
            modified_at_ms: NOW,
        }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PermissionCall {
    profile: Option<Uuid>,
    file: Uuid,
    share: Option<Uuid>,
}

#[derive(Clone)]
struct Viewer {
    membership: Option<RoleFlags>,
    shares: BTreeMap<(Uuid, Uuid), ShareLinkRow>,
    file: FileBundleRow,
    project: ViewerProjectRow,
    team: ViewerTeamRow,
    members: Vec<TeamMemberRow>,
    fonts: Vec<FontVariantRow>,
    links: Vec<ShareLinkRow>,
    libraries: Vec<LibraryRow>,
    library_files: BTreeMap<Uuid, FileBundleRow>,
    fragments: BTreeMap<(Uuid, Uuid), FileFragmentRow>,
    calls: Arc<Mutex<Vec<PermissionCall>>>,
}

impl Viewer {
    fn new(file_data: Value, library_data: Value) -> Self {
        let mut file = bundle_row(FILE, "Landing", Some(2), &file_data);
        file.created_at_ms = NOW - 2_000;
        file.modified_at_ms = NOW - 1_000;
        file.revn = 7;
        file.vern = 3;
        file.comment_thread_seqn = 4;
        let library_file = bundle_row(LIBRARY, "Library", Some(1), &library_data);
        let own = share_row(SHARE_OWN, PAGE_ONE);
        let other = share_row(SHARE_OTHER, PAGE_TWO);
        Self {
            membership: Some(RoleFlags {
                is_owner: true,
                ..RoleFlags::default()
            }),
            shares: BTreeMap::from([((SHARE_OWN, FILE), own.clone())]),
            file,
            project: ViewerProjectRow {
                id: PROJECT,
                name: "Drafts".to_owned(),
                team_id: TEAM,
            },
            team: ViewerTeamRow {
                id: TEAM,
                name: "Acme".to_owned(),
                photo_id: None,
                is_default: true,
                features: vec!["components/v2".to_owned()],
                created_at_ms: NOW - 10_000,
                modified_at_ms: NOW - 5_000,
                deleted_at_ms: None,
            },
            members: vec![
                member(PROFILE, "alice@example.com", "Alice"),
                member(OTHER_PROFILE, "bob@example.com", "Bob"),
            ],
            fonts: vec![FontVariantRow {
                id: FONT,
                team_id: TEAM,
                profile_id: None,
                font_id: Uuid::from_u128(20),
                font_family: "Inter".to_owned(),
                font_weight: 400,
                font_style: "normal".to_owned(),
                variant_name: None,
                otf_file_id: None,
                ttf_file_id: None,
                woff1_file_id: None,
                woff2_file_id: None,
                created_at_ms: NOW - 9_000,
                modified_at_ms: NOW - 8_000,
            }],
            links: vec![own, other],
            libraries: vec![LibraryRow {
                id: LIBRARY,
                features: vec!["components/v2".to_owned()],
                project_id: PROJECT,
                team_id: TEAM,
                created_at_ms: NOW - 4_000,
                modified_at_ms: NOW - 3_000,
                deleted_at_ms: None,
                name: "Library".to_owned(),
                revn: 3,
                vern: 1,
                is_shared: false,
                version: Some(1),
                synced_at_ms: Some(NOW - 2_500),
                is_indirect: false,
            }],
            library_files: BTreeMap::from([(LIBRARY, library_file)]),
            fragments: BTreeMap::from([
                (
                    (FILE, PRIMARY_FRAGMENT),
                    fragment_row(FILE, PRIMARY_FRAGMENT, page_one()),
                ),
                (
                    (LIBRARY, LIBRARY_FRAGMENT),
                    fragment_row(LIBRARY, LIBRARY_FRAGMENT, library_page()),
                ),
            ]),
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn anonymous(mut self) -> Self {
        self.membership = None;
        self
    }
}

fn bundle_row(id: Uuid, name: &str, version: Option<i32>, data: &Value) -> FileBundleRow {
    FileBundleRow {
        id,
        project_id: PROJECT,
        team_id: TEAM,
        created_at_ms: NOW - 4_000,
        modified_at_ms: NOW - 3_000,
        deleted_at_ms: None,
        name: name.to_owned(),
        is_shared: id == FILE,
        has_media_trimmed: false,
        revn: 3,
        vern: 1,
        version,
        ignore_sync_until_ms: None,
        comment_thread_seqn: 0,
        features: vec!["components/v2".to_owned()],
        migrations: Vec::new(),
        team_features: vec!["components/v2".to_owned()],
        backend: FileDataBackend::Db,
        metadata: "{}".to_owned(),
        data: Some(blob_v1(data)),
        storage_ref_id: None,
    }
}

#[async_trait::async_trait]
impl ViewerStore for Viewer {
    async fn read_permissions(
        &self,
        profile_id: Option<Uuid>,
        file_id: Uuid,
        share_id: Option<Uuid>,
    ) -> Result<Option<ViewerPermissions>, Cause> {
        self.calls.lock().expect("calls").push(PermissionCall {
            profile: profile_id,
            file: file_id,
            share: share_id,
        });
        if let (Some(profile_id), Some(flags)) = (profile_id, self.membership) {
            let _ = profile_id;
            return Ok(Some(ViewerPermissions {
                grant: ViewerGrant::Membership(flags),
                is_logged: true,
            }));
        }
        let Some(share_id) = share_id else {
            return Ok(None);
        };
        let Some(row) = self.shares.get(&(share_id, file_id)) else {
            return Ok(None);
        };
        Ok(Some(ViewerPermissions {
            grant: ViewerGrant::ShareLink {
                pages: row.pages.clone(),
                who_comment: row.who_comment.clone(),
                who_inspect: row.who_inspect.clone(),
            },
            is_logged: profile_id.is_some(),
        }))
    }

    async fn viewer_file(&self, file_id: Uuid) -> Result<Option<FileBundleRow>, Cause> {
        if file_id == self.file.id {
            return Ok(Some(self.file.clone()));
        }
        Ok(self.library_files.get(&file_id).cloned())
    }

    async fn project(&self, project_id: Uuid) -> Result<Option<ViewerProjectRow>, Cause> {
        Ok((project_id == self.project.id).then_some(self.project.clone()))
    }

    async fn team(&self, team_id: Uuid) -> Result<Option<ViewerTeamRow>, Cause> {
        Ok((team_id == self.team.id).then_some(self.team.clone()))
    }

    async fn team_members(&self, team_id: Uuid) -> Result<Vec<TeamMemberRow>, Cause> {
        Ok(if team_id == TEAM {
            self.members.clone()
        } else {
            Vec::new()
        })
    }

    async fn team_fonts(&self, team_id: Uuid) -> Result<Vec<FontVariantRow>, Cause> {
        Ok(if team_id == TEAM {
            self.fonts.clone()
        } else {
            Vec::new()
        })
    }

    async fn share_links(
        &self,
        file_id: Uuid,
        only: Option<Uuid>,
    ) -> Result<Vec<ShareLinkRow>, Cause> {
        Ok(self
            .links
            .iter()
            .filter(|row| row.file_id == file_id)
            .filter(|row| only.is_none_or(|id| row.id == id))
            .cloned()
            .collect())
    }

    async fn file_libraries(&self, file_id: Uuid) -> Result<Vec<LibraryRow>, Cause> {
        Ok(if file_id == FILE {
            self.libraries.clone()
        } else {
            Vec::new()
        })
    }

    async fn fragment(
        &self,
        file_id: Uuid,
        fragment_id: Uuid,
    ) -> Result<Option<FileFragmentRow>, Cause> {
        Ok(self.fragments.get(&(file_id, fragment_id)).cloned())
    }
}

fn share_row(id: Uuid, page: Uuid) -> ShareLinkRow {
    ShareLinkRow {
        id,
        file_id: FILE,
        owner_id: Some(PROFILE),
        created_at_ms: NOW - 1_000,
        pages: vec![page],
        who_comment: "team".to_owned(),
        who_inspect: "all".to_owned(),
    }
}

fn member(id: Uuid, email: &str, name: &str) -> TeamMemberRow {
    TeamMemberRow {
        id,
        team_id: TEAM,
        profile_id: id,
        email: email.to_owned(),
        fullname: name.to_owned(),
        photo_id: None,
        is_active: true,
        is_owner: id == PROFILE,
        is_admin: false,
        can_edit: true,
        created_at_ms: NOW - 8_000,
        modified_at_ms: NOW - 7_000,
    }
}

fn fragment_row(file_id: Uuid, id: Uuid, data: Value) -> FileFragmentRow {
    FileFragmentRow {
        id,
        file_id,
        created_at_ms: NOW - 6_000,
        backend: FileDataBackend::Db,
        data: Some(blob_v1(&data)),
        storage_ref_id: None,
    }
}

fn page_one() -> Value {
    let shape = Value::map([
        (Value::kw("id"), Value::Uuid(Uuid::from_u128(30))),
        (Value::kw("component-file"), Value::Uuid(LIBRARY)),
        (Value::kw("component-id"), Value::Uuid(COMPONENT)),
    ]);
    Value::map([
        (Value::kw("id"), Value::Uuid(PAGE_ONE)),
        (
            Value::kw("objects"),
            Value::map([(Value::Uuid(Uuid::from_u128(30)), shape)]),
        ),
    ])
}

fn page_two() -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(PAGE_TWO)),
        (Value::kw("objects"), Value::map([])),
    ])
}

fn library_page() -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(LIBRARY_PAGE)),
        (
            Value::kw("objects"),
            Value::map([(
                Value::Uuid(MAIN_INSTANCE),
                Value::map([
                    (Value::kw("id"), Value::Uuid(MAIN_INSTANCE)),
                    (Value::kw("shapes"), Value::vector([])),
                ]),
            )]),
        ),
    ])
}

fn primary_data() -> Value {
    let mut index = Map::new();
    index.insert(
        Value::Uuid(PAGE_ONE),
        Value::Pointer {
            id: Box::new(Value::Uuid(PRIMARY_FRAGMENT)),
            meta: None,
        },
    );
    index.insert(Value::Uuid(PAGE_TWO), page_two());
    Value::map([
        (Value::kw("id"), Value::Uuid(FILE)),
        (
            Value::kw("pages"),
            Value::vector([Value::Uuid(PAGE_ONE), Value::Uuid(PAGE_TWO)]),
        ),
        (Value::kw("pages-index"), Value::Map(index)),
        (Value::kw("components"), Value::map([])),
        (Value::kw("options"), Value::map([])),
        (Value::kw("unrelated"), Value::str("drop me")),
    ])
}

fn library_data() -> Value {
    let mut index = Map::new();
    index.insert(
        Value::Uuid(LIBRARY_PAGE),
        Value::Pointer {
            id: Box::new(Value::Uuid(LIBRARY_FRAGMENT)),
            meta: None,
        },
    );
    let component = |id: Uuid| {
        Value::map([
            (Value::kw("id"), Value::Uuid(id)),
            (Value::kw("main-instance-id"), Value::Uuid(MAIN_INSTANCE)),
            (Value::kw("main-instance-page"), Value::Uuid(LIBRARY_PAGE)),
        ])
    };
    Value::map([
        (Value::kw("id"), Value::Uuid(LIBRARY)),
        (
            Value::kw("pages"),
            Value::vector([Value::Uuid(LIBRARY_PAGE)]),
        ),
        (Value::kw("pages-index"), Value::Map(index)),
        (
            Value::kw("components"),
            Value::map([
                (Value::Uuid(COMPONENT), component(COMPONENT)),
                (Value::Uuid(UNUSED_COMPONENT), component(UNUSED_COMPONENT)),
            ]),
        ),
        (Value::kw("options"), Value::map([])),
    ])
}

fn blob_v1(value: &Value) -> Vec<u8> {
    let text = transit::encode(value);
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    out.extend_from_slice(&1i16.to_be_bytes());
    out.extend_from_slice(&i32::try_from(bytes.len()).expect("len").to_be_bytes());
    if bytes.len() < 15 {
        out.push(u8::try_from(bytes.len()).expect("small") << 4);
    } else {
        out.push(0xF0);
        let mut rest = bytes.len() - 15;
        while rest >= 255 {
            out.push(255);
            rest -= 255;
        }
        out.push(u8::try_from(rest).expect("small"));
    }
    out.extend_from_slice(bytes);
    out
}

fn app(viewer: Viewer, enabled_features: BTreeSet<String>) -> Router {
    let mut registry = Registry::new();
    ViewerCommands::new(Arc::new(viewer))
        .with_enabled_features(enabled_features)
        .register(&mut registry);
    let token = session::Token::new(SECRET).expect("token");
    let resolver = TokenResolver::new(token, Arc::new(Sessions))
        .with_options(AuthOptions::default())
        .with_clock(Arc::new(|| NOW));
    build_router(AppState::new(registry).with_resolver(Arc::new(resolver)))
}

fn session_cookie() -> String {
    let token = session::Token::new(SECRET).expect("token");
    let claims = session::SessionClaims {
        iss: Some("authentication".to_owned()),
        aud: Some("penpot".to_owned()),
        sid: Some(SESSION),
        iat_ms: Some(NOW),
        uid: Some(PROFILE),
        sso_provider_id: None,
        sso_session_id: None,
        exp_ms: Some(NOW + 60_000),
        tid: None,
    };
    format!(
        "auth-token={}",
        token.encode_at(&claims, NOW).expect("encode")
    )
}

fn params(share_id: Option<Uuid>) -> Value {
    let mut entries = vec![
        (Value::kw("file-id"), Value::Uuid(FILE)),
        (
            Value::kw("features"),
            Value::Set([Value::str("components/v2")].into_iter().collect()),
        ),
    ];
    if let Some(share_id) = share_id {
        entries.push((Value::kw("share-id"), Value::Uuid(share_id)));
    }
    Value::map(entries)
}

fn post(params: Value, cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/get-view-only-bundle")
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
    transit::decode(std::str::from_utf8(&bytes).expect("utf8")).expect("transit")
}

fn code(value: &Value) -> Option<&str> {
    value
        .as_map()
        .and_then(|map| map.get_kw("code"))
        .and_then(Value::as_keyword)
}

fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_map().and_then(|map| map.get_kw(key))
}

fn keys(value: &Value) -> BTreeSet<String> {
    value
        .as_map()
        .expect("map")
        .keys()
        .filter_map(Value::as_keyword)
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn anonymous_without_a_grant_is_not_found() {
    let viewer = Viewer::new(primary_data(), library_data()).anonymous();
    let router = app(viewer, BTreeSet::new());
    let response = send(&router, post(params(None), None)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn membership_gets_the_full_bundle() {
    let viewer = Viewer::new(primary_data(), library_data());
    let calls = Arc::clone(&viewer.calls);
    let router = app(viewer, BTreeSet::new());
    let response = send(&router, post(params(None), Some(&session_cookie()))).await;
    assert_eq!(response.status(), StatusCode::OK);
    let bundle = body(response).await;
    assert_eq!(
        keys(&bundle),
        BTreeSet::from([
            "users".to_owned(),
            "profiles".to_owned(),
            "fonts".to_owned(),
            "project".to_owned(),
            "share-links".to_owned(),
            "libraries".to_owned(),
            "file".to_owned(),
            "team".to_owned(),
            "permissions".to_owned(),
        ])
    );
    assert_eq!(
        field(&bundle, "users")
            .and_then(Value::items)
            .map(|items| items.len()),
        Some(2)
    );
    assert_eq!(
        field(&bundle, "share-links")
            .and_then(Value::items)
            .map(|items| items.len()),
        Some(2)
    );
    let permissions = field(&bundle, "permissions").expect("permissions");
    assert_eq!(
        permissions.as_map().and_then(|map| map.get_kw("type")),
        Some(&Value::kw("membership"))
    );
    assert_eq!(
        permissions.as_map().and_then(|map| map.get_kw("in-team")),
        Some(&Value::Bool(true))
    );
    let file_data = field(&bundle, "file")
        .and_then(|file| field(file, "data"))
        .expect("file data");
    assert_eq!(
        keys(file_data),
        BTreeSet::from([
            "id".to_owned(),
            "options".to_owned(),
            "pages".to_owned(),
            "pages-index".to_owned(),
            "components".to_owned(),
        ])
    );
    let libraries = field(&bundle, "libraries")
        .and_then(Value::items)
        .expect("libraries");
    assert_eq!(libraries.len(), 1);
    assert_eq!(
        field(libraries[0], "synced-at"),
        Some(&Value::Instant(NOW - 2_500))
    );
    assert_eq!(
        calls.lock().expect("calls").as_slice(),
        &[PermissionCall {
            profile: Some(PROFILE),
            file: FILE,
            share: None,
        }]
    );
}

#[tokio::test]
async fn share_link_filters_pages_masks_members_and_returns_one_link() {
    let viewer = Viewer::new(primary_data(), library_data()).anonymous();
    let router = app(viewer, BTreeSet::new());
    let response = send(&router, post(params(Some(SHARE_OWN)), None)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let bundle = body(response).await;

    let permissions = field(&bundle, "permissions").expect("permissions");
    assert_eq!(
        permissions.as_map().and_then(|map| map.get_kw("type")),
        Some(&Value::kw("share-link"))
    );
    assert_eq!(
        permissions.as_map().and_then(|map| map.get_kw("in-team")),
        Some(&Value::Bool(false))
    );
    let users = field(&bundle, "users")
        .and_then(Value::items)
        .expect("users");
    assert_eq!(
        keys(users[0]),
        BTreeSet::from([
            "id".to_owned(),
            "email".to_owned(),
            "name".to_owned(),
            "fullname".to_owned(),
            "photo-id".to_owned(),
            "can-read".to_owned(),
        ])
    );
    assert_eq!(
        field(users[0], "email"),
        Some(&Value::str("a****@****.com"))
    );
    assert_eq!(field(users[1], "email"), Some(&Value::str("****@****.com")));

    let links = field(&bundle, "share-links")
        .and_then(Value::items)
        .expect("links");
    assert_eq!(links.len(), 1);
    assert_eq!(field(links[0], "id"), Some(&Value::Uuid(SHARE_OWN)));

    let file_data = field(&bundle, "file")
        .and_then(|file| field(file, "data"))
        .expect("file data");
    assert_eq!(
        field(file_data, "pages"),
        Some(&Value::vector([Value::Uuid(PAGE_ONE)]))
    );
    let index = field(file_data, "pages-index")
        .and_then(Value::as_map)
        .expect("index");
    assert_eq!(index.len(), 1);
    assert!(index.get(&Value::Uuid(PAGE_TWO)).is_none());

    let libraries = field(&bundle, "libraries")
        .and_then(Value::items)
        .expect("libraries");
    let library_data = field(libraries[0], "data").expect("library data");
    assert_eq!(field(library_data, "pages"), Some(&Value::vector([])));
    assert_eq!(field(library_data, "pages-index"), Some(&Value::map([])));
    let components = field(library_data, "components")
        .and_then(Value::as_map)
        .expect("components");
    assert_eq!(components.len(), 1);
    assert!(components.get(&Value::Uuid(COMPONENT)).is_some());
    assert!(components.get(&Value::Uuid(UNUSED_COMPONENT)).is_none());
}

#[tokio::test]
async fn a_share_id_from_another_file_is_not_found() {
    let mut viewer = Viewer::new(primary_data(), library_data()).anonymous();
    viewer.file.id = OTHER_FILE;
    let router = app(viewer, BTreeSet::new());
    let response = send(&router, post(params(Some(SHARE_OWN)), None)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(code(&body(response).await), Some("object-not-found"));
}

#[tokio::test]
async fn file_feature_mismatch_is_rejected_before_decoding() {
    let mut viewer = Viewer::new(primary_data(), library_data());
    viewer.file.features.clear();
    let router = app(viewer, BTreeSet::new());
    let response = send(&router, post(params(None), Some(&session_cookie()))).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body(response).await;
    assert_eq!(code(&body), Some("file-feature-mismatch"));
    assert_eq!(field(&body, "feature"), Some(&Value::str("components/v2")));
}
