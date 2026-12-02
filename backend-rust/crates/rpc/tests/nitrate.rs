//! `get-subscription-warning` through the real router (M109).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{header, HeaderMap, Method, Request, Response, StatusCode};
use axum::Router;
use base64::Engine as _;
use errors::Cause;
use http_body_util::BodyExt;
use rpc::commands::auth::AuthProfile;
use rpc::commands::email_change::EmailChangeOptions;
use rpc::commands::invitations::{EmailReports, InviteeProfile, InviterProfile};
use rpc::commands::nitrate::{
    NewOrganizationInvitation, NitrateBulkCreateStore, NitrateClient, NitrateCommands,
    NitrateConnectivity, NitrateIdentity, NitrateInvitationStore, NitrateOrganizationInviteStore,
    NitrateOrganizationStore, NitrateProfileStore, NitrateReassignStore, NitrateRenewalStore,
    NitrateSsoChangeStore, NitrateTeamDetailStore, NitrateTeamMemberRow, NitrateTeamRow,
    NitrateTeamStore, OidcDiscovery, OrganizationInvitation, OrganizationMembership,
    OrganizationPermissions, OrganizationSso, OrganizationSummary, OrganizationTeam,
    OwnedOrganizationSummary, SsoMailProfile, SsoSessionStore, StoredOrganizationInvitation,
    SubscriptionWarning, TeamDetailRow, TeamOrganization,
};
use rpc::commands::projects::RoleFlags;
use rpc::commands::registration::NewProfile;
use rpc::quotes::{QuoteChecker, QuoteRequest, QuoteStore, QuoteTarget};
use rpc::{build_router, AppState, AuthType, Identity, Registry, SessionResolver};
use session::Token;
use tower::ServiceExt;
use transit::Value;
use uuid::Uuid;

const PROFILE: Uuid = Uuid::from_u128(7);
const STATE_SECRET: &str = "state-secret";

type RemovedProfile = (Uuid, Uuid, Option<Uuid>, Option<String>);

struct Resolver;

#[async_trait::async_trait]
impl SessionResolver for Resolver {
    async fn resolve(
        &self,
        headers: &HeaderMap,
        _session_id: Option<Uuid>,
    ) -> Result<Identity, Cause> {
        let profile = headers
            .get("x-test-profile")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| Uuid::parse_str(value).ok());
        let auth_session_id = headers
            .get("x-test-auth-session")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| Uuid::parse_str(value).ok());
        Ok(Identity {
            profile_id: profile,
            auth_type: profile.map(|_| AuthType::Session),
            auth_session_id,
            ..Identity::default()
        })
    }
}

#[derive(Default)]
struct Client {
    calls: Mutex<Vec<Uuid>>,
    removed_teams: Mutex<Vec<(Uuid, Uuid)>>,
    removed_profiles: Mutex<Vec<RemovedProfile>>,
    deleted_teams: Mutex<Vec<Uuid>>,
    warning: Option<SubscriptionWarning>,
    connectivity: Option<NitrateConnectivity>,
    organizations: Option<Vec<OwnedOrganizationSummary>>,
    owned: Vec<OrganizationSummary>,
    identity: Option<NitrateIdentity>,
    #[allow(
        clippy::option_option,
        reason = "mirrors the wire schema's three states"
    )]
    redeem: Option<Option<i64>>,
    membership: Option<OrganizationMembership>,
    memberships_by_org: Vec<(Uuid, OrganizationMembership)>,
    members: Option<Vec<Uuid>>,
    members_by_org: Vec<(Uuid, Option<Vec<Uuid>>)>,
    permissions: Option<OrganizationPermissions>,
    summary: Option<OrganizationSummary>,
    sso: Option<OrganizationSso>,
    sso_by_team: Option<OrganizationSso>,
    sso_org_calls: Mutex<Vec<Uuid>>,
    sso_team_calls: Mutex<Vec<Uuid>>,
    team_org: Option<TeamOrganization>,
    set_team_calls: Mutex<Vec<(Uuid, Uuid)>>,
    add_profile_calls: Mutex<Vec<(Uuid, Uuid, Uuid)>>,
    added_membership: Option<OrganizationMembership>,
    memberships_by_profile: Vec<(Uuid, OrganizationMembership)>,
    permissions_by_org: Vec<(Uuid, Option<OrganizationPermissions>)>,
    error: Option<Cause>,
}

impl Client {
    fn answering(warning: SubscriptionWarning) -> Arc<Self> {
        Arc::new(Self {
            warning: Some(warning),
            ..Self::default()
        })
    }

    fn failing(error: Cause) -> Arc<Self> {
        Arc::new(Self {
            error: Some(error),
            ..Self::default()
        })
    }

    fn calls(&self) -> Vec<Uuid> {
        self.calls.lock().expect("calls").clone()
    }
}

#[async_trait::async_trait]
impl NitrateClient for Client {
    async fn subscription_warning(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<SubscriptionWarning>, Cause> {
        self.calls.lock().expect("calls").push(profile_id);
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.warning.clone())
    }

    async fn connectivity(&self) -> Result<Option<NitrateConnectivity>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.connectivity)
    }

    async fn owned_organizations_summary(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<Vec<OwnedOrganizationSummary>>, Cause> {
        self.calls.lock().expect("calls").push(profile_id);
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.organizations.clone())
    }

    async fn owned_organizations(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<Vec<OrganizationSummary>>, Cause> {
        self.calls.lock().expect("calls").push(profile_id);
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(Some(self.owned.clone()))
    }

    async fn identity(&self) -> Result<Option<NitrateIdentity>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.identity.clone())
    }

    async fn redeem_activation_code(
        &self,
        _code: &str,
        _profile_id: Uuid,
        _email: Option<&str>,
    ) -> Result<Option<Option<i64>>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.redeem)
    }

    async fn organization_membership(
        &self,
        profile_id: Uuid,
        organization_id: Uuid,
    ) -> Result<Option<OrganizationMembership>, Cause> {
        self.calls.lock().expect("calls").push(profile_id);
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if let Some((_, membership)) = self
            .memberships_by_profile
            .iter()
            .find(|(id, _)| *id == profile_id)
        {
            return Ok(Some(membership.clone()));
        }
        if let Some((_, membership)) = self
            .memberships_by_org
            .iter()
            .find(|(id, _)| *id == organization_id)
        {
            return Ok(Some(membership.clone()));
        }
        Ok(self.membership.clone())
    }

    async fn organization_members(
        &self,
        organization_id: Uuid,
    ) -> Result<Option<Vec<Uuid>>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if let Some((_, members)) = self
            .members_by_org
            .iter()
            .find(|(id, _)| *id == organization_id)
        {
            return Ok(members.clone());
        }
        Ok(self.members.clone())
    }

    async fn organization_permissions(
        &self,
        organization_id: Uuid,
    ) -> Result<Option<OrganizationPermissions>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if let Some((_, permissions)) = self
            .permissions_by_org
            .iter()
            .find(|(id, _)| *id == organization_id)
        {
            return Ok(permissions.clone());
        }
        Ok(self.permissions.clone())
    }

    async fn organization_summary(
        &self,
        _organization_id: Uuid,
    ) -> Result<Option<OrganizationSummary>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.summary.clone())
    }

    async fn remove_team_from_organization(
        &self,
        organization_id: Uuid,
        team_id: Uuid,
    ) -> Result<(), Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        self.removed_teams
            .lock()
            .expect("removed teams")
            .push((organization_id, team_id));
        Ok(())
    }

    async fn remove_profile_from_organization(
        &self,
        profile_id: Uuid,
        organization_id: Uuid,
        user_who_delete_member: Option<Uuid>,
        deleted_by_role: Option<&str>,
    ) -> Result<(), Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        self.removed_profiles
            .lock()
            .expect("removed profiles")
            .push((
                profile_id,
                organization_id,
                user_who_delete_member,
                deleted_by_role.map(str::to_owned),
            ));
        Ok(())
    }

    async fn delete_team(&self, team_id: Uuid) -> Result<(), Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        self.deleted_teams
            .lock()
            .expect("deleted teams")
            .push(team_id);
        Ok(())
    }

    async fn organization_sso(
        &self,
        organization_id: Uuid,
    ) -> Result<Option<OrganizationSso>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        self.sso_org_calls
            .lock()
            .expect("sso org calls")
            .push(organization_id);
        Ok(self.sso.clone())
    }

    async fn organization_sso_by_team(
        &self,
        team_id: Uuid,
    ) -> Result<Option<OrganizationSso>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        self.sso_team_calls
            .lock()
            .expect("sso team calls")
            .push(team_id);
        Ok(self.sso_by_team.clone())
    }

    async fn team_organization(&self, _team_id: Uuid) -> Result<Option<TeamOrganization>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        Ok(self.team_org)
    }

    async fn set_team_organization(
        &self,
        organization_id: Uuid,
        team_id: Uuid,
    ) -> Result<(), Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        self.set_team_calls
            .lock()
            .expect("set team calls")
            .push((organization_id, team_id));
        Ok(())
    }

    async fn add_profile_to_organization(
        &self,
        profile_id: Uuid,
        organization_id: Uuid,
        team_id: Uuid,
        _email: Option<&str>,
    ) -> Result<Option<OrganizationMembership>, Cause> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        self.add_profile_calls
            .lock()
            .expect("add profile calls")
            .push((profile_id, organization_id, team_id));
        Ok(Some(self.added_membership.clone().unwrap_or(
            OrganizationMembership {
                is_member: true,
                organization_id: Some(organization_id),
                created_at: None,
            },
        )))
    }
}

#[derive(Default)]
struct Profiles {
    email: Option<String>,
    ids: Vec<(String, Uuid)>,
}

#[async_trait::async_trait]
impl NitrateProfileStore for Profiles {
    async fn profile_email(&self, _profile_id: Uuid) -> Result<Option<String>, Cause> {
        Ok(self.email.clone())
    }

    async fn profile_ids_by_emails(&self, emails: &[String]) -> Result<Vec<(String, Uuid)>, Cause> {
        Ok(self
            .ids
            .iter()
            .filter(|(email, _)| emails.contains(email))
            .cloned()
            .collect())
    }
}

#[derive(Default)]
struct Teams {
    flags: Option<RoleFlags>,
    member_ids: Vec<Uuid>,
}

#[async_trait::async_trait]
impl NitrateTeamStore for Teams {
    async fn team_permissions(
        &self,
        _profile_id: Uuid,
        _team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        Ok(self.flags)
    }

    async fn team_member_ids(&self, _team_id: Uuid) -> Result<Vec<Uuid>, Cause> {
        Ok(self.member_ids.clone())
    }

    async fn team_invitation_emails(&self, _team_id: Uuid) -> Result<Vec<String>, Cause> {
        Ok(Vec::new())
    }

    async fn organization_teams_for_profile(
        &self,
        _profile_id: Uuid,
        _team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamRow>, Cause> {
        Ok(Vec::new())
    }

    async fn team_file_counts(&self, _team_ids: &[Uuid]) -> Result<HashMap<Uuid, i64>, Cause> {
        Ok(HashMap::new())
    }

    async fn team_member_rows(
        &self,
        _team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamMemberRow>, Cause> {
        Ok(Vec::new())
    }

    async fn team_is_default(&self, _team_id: Uuid) -> Result<Option<bool>, Cause> {
        Ok(None)
    }

    async fn leave_team(
        &self,
        _team_id: Uuid,
        _profile_id: Uuid,
        _reassign_to: Option<Uuid>,
    ) -> Result<(), Cause> {
        Ok(())
    }

    async fn delete_team(
        &self,
        _team_id: Uuid,
        _allow_default: bool,
        _deleted_at_ms: i64,
        _now_ms: i64,
        _queue: &str,
    ) -> Result<(), Cause> {
        Ok(())
    }

    async fn prefix_team_name_and_unset_default(
        &self,
        _team_id: Uuid,
        _prefix: &str,
    ) -> Result<(), Cause> {
        Ok(())
    }
}

/// Wraps [`Teams`] with the pending invitation emails of one team.
struct InvitingTeams {
    inner: Teams,
    emails: Vec<String>,
}

#[async_trait::async_trait]
impl NitrateTeamStore for InvitingTeams {
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        self.inner.team_permissions(profile_id, team_id).await
    }

    async fn team_member_ids(&self, team_id: Uuid) -> Result<Vec<Uuid>, Cause> {
        self.inner.team_member_ids(team_id).await
    }

    async fn team_invitation_emails(&self, _team_id: Uuid) -> Result<Vec<String>, Cause> {
        Ok(self.emails.clone())
    }

    async fn organization_teams_for_profile(
        &self,
        profile_id: Uuid,
        team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamRow>, Cause> {
        self.inner
            .organization_teams_for_profile(profile_id, team_ids)
            .await
    }

    async fn team_file_counts(&self, team_ids: &[Uuid]) -> Result<HashMap<Uuid, i64>, Cause> {
        self.inner.team_file_counts(team_ids).await
    }

    async fn team_member_rows(
        &self,
        team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamMemberRow>, Cause> {
        self.inner.team_member_rows(team_ids).await
    }

    async fn team_is_default(&self, team_id: Uuid) -> Result<Option<bool>, Cause> {
        self.inner.team_is_default(team_id).await
    }

    async fn leave_team(
        &self,
        team_id: Uuid,
        profile_id: Uuid,
        reassign_to: Option<Uuid>,
    ) -> Result<(), Cause> {
        self.inner
            .leave_team(team_id, profile_id, reassign_to)
            .await
    }

    async fn delete_team(
        &self,
        team_id: Uuid,
        allow_default: bool,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause> {
        self.inner
            .delete_team(team_id, allow_default, deleted_at_ms, now_ms, queue)
            .await
    }

    async fn prefix_team_name_and_unset_default(
        &self,
        team_id: Uuid,
        prefix: &str,
    ) -> Result<(), Cause> {
        self.inner
            .prefix_team_name_and_unset_default(team_id, prefix)
            .await
    }
}

fn app(enabled: bool, client: Option<Arc<Client>>) -> Router {
    app_with_profiles(
        enabled,
        client,
        Arc::new(Profiles {
            email: Some("user@example.com".to_owned()),
            ids: Vec::new(),
        }),
    )
}

fn app_with_profiles(
    enabled: bool,
    client: Option<Arc<Client>>,
    profiles: Arc<Profiles>,
) -> Router {
    app_full(enabled, client, profiles, Arc::new(Teams::default()))
}

fn app_full(
    enabled: bool,
    client: Option<Arc<Client>>,
    profiles: Arc<Profiles>,
    teams: Arc<dyn NitrateTeamStore>,
) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        enabled,
        client.map(|client| client as Arc<dyn NitrateClient>),
        profiles,
        teams,
        "http://penpot.test/",
        "test:default",
        std::time::Duration::ZERO,
    )
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn post(profile: Option<Uuid>) -> Request<Body> {
    post_to("get-subscription-warning", profile)
}

fn post_to(command: &str, profile: Option<Uuid>) -> Request<Body> {
    post_params(command, profile, Value::map([]))
}

fn post_params(command: &str, profile: Option<Uuid>, params: Value) -> Request<Body> {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/main/methods/{command}"))
        .header(header::CONTENT_TYPE, "application/transit+json");
    if let Some(profile) = profile {
        request = request.header("x-test-profile", profile.to_string());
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
    let text = std::str::from_utf8(&bytes).expect("utf-8");
    transit::decode(text).unwrap_or_else(|error| panic!("bad transit `{text}`: {error}"))
}

async fn text_body(response: Response<Body>) -> String {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    String::from_utf8(bytes.to_vec()).expect("utf-8")
}

fn kind(value: &Value) -> Option<&str> {
    value.get_kw("type").and_then(Value::as_keyword)
}

#[tokio::test]
async fn requires_a_session() {
    let router = app(
        true,
        Some(Client::answering(SubscriptionWarning::default())),
    );
    let response = send(&router, post(None)).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn flag_off_answers_null_without_calling_nitrate() {
    let router = app(false, None);
    let response = send(&router, post(Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Nil);
}

#[tokio::test]
async fn configured_without_a_client_is_not_configured() {
    let router = app(true, None);
    let response = send(&router, post(Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(kind(&body(response).await), Some("nitrate-not-configured"));
}

#[tokio::test]
async fn wraps_the_warning_for_transit() {
    let client = Client::answering(SubscriptionWarning {
        kind: Some("expiring".to_owned()),
        days_from_expiry: Some(-1),
        days_until_expiry: Some(6),
        expiration_date: Some(1_796_558_400_000),
    });
    let router = app(true, Some(Arc::clone(&client)));
    let response = send(&router, post(Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(
        data.get_kw("type").and_then(Value::as_str),
        Some("expiring")
    );
    assert_eq!(data.get_kw("days-from-expiry"), Some(&Value::Integer(-1)));
    assert_eq!(data.get_kw("days-until-expiry"), Some(&Value::Integer(6)));
    assert_eq!(
        data.get_kw("expiration-date"),
        Some(&Value::Instant(1_796_558_400_000))
    );
    assert_eq!(client.calls(), vec![PROFILE]);
}

#[tokio::test]
async fn an_empty_warning_answers_an_empty_map() {
    let router = app(
        true,
        Some(Client::answering(SubscriptionWarning::default())),
    );
    let response = send(&router, post(Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::map([]));
}

#[tokio::test]
async fn client_failures_keep_their_type() {
    let router = app(
        true,
        Some(Client::failing(Cause::error(Value::map([
            (Value::kw("type"), Value::kw("nitrate-unavailable")),
            (Value::kw("hint"), Value::str("down")),
        ])))),
    );
    let response = send(&router, post(Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(kind(&body(response).await), Some("nitrate-unavailable"));
}

#[tokio::test]
async fn connectivity_is_null_when_the_flag_is_off() {
    let router = app(false, None);
    let response = send(&router, post_to("get-nitrate-connectivity", Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Nil);
}

#[tokio::test]
async fn connectivity_returns_the_licence_probe() {
    let client = Arc::new(Client {
        connectivity: Some(NitrateConnectivity { licenses: true }),
        ..Client::default()
    });
    let router = app(true, Some(client));
    let response = send(&router, post_to("get-nitrate-connectivity", Some(PROFILE))).await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(data.get_kw("licenses"), Some(&Value::Bool(true)));
}

#[tokio::test]
async fn owned_organizations_are_empty_when_the_flag_is_off() {
    let router = app(false, None);
    let response = send(
        &router,
        post_to("get-owned-organizations-summary", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Array(Vec::new()));
}

#[tokio::test]
async fn owned_organizations_add_the_custom_photo() {
    let client = Arc::new(Client {
        organizations: Some(vec![OwnedOrganizationSummary {
            id: Uuid::from_u128(3),
            name: "Acme".to_owned(),
            slug: "acme".to_owned(),
            team_count: 2,
            member_count: 5,
            avatar_bg_url: Some("https://a.example/bg".to_owned()),
            logo_id: Some(Uuid::from_u128(4)),
        }]),
        ..Client::default()
    });
    let router = app(true, Some(Arc::clone(&client)));
    let response = send(
        &router,
        post_to("get-owned-organizations-summary", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    let items = data.items().expect("array");
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].get_kw("custom-photo").and_then(Value::as_str),
        Some("http://penpot.test/assets/by-id/00000000-0000-0000-0000-000000000004")
    );
    assert_eq!(
        items[0].get_kw("avatar-bg-url").and_then(Value::as_str),
        Some("https://a.example/bg")
    );
    assert_eq!(client.calls(), vec![PROFILE]);
}

#[tokio::test]
async fn unusable_owned_organizations_answer_an_empty_vector() {
    let client = Arc::new(Client::default());
    let router = app(true, Some(client));
    let response = send(
        &router,
        post_to("get-owned-organizations-summary", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Array(Vec::new()));
}

#[tokio::test]
async fn activation_code_request_encodes_the_identity_document() {
    let client = Arc::new(Client {
        identity: Some(NitrateIdentity {
            nitrate_id: "nitrate-1".to_owned(),
            public_key: "public-key".to_owned(),
        }),
        ..Client::default()
    });
    let router = app(true, Some(client));
    let response = send(
        &router,
        post_to("get-nitrate-activation-code-request", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get(header::CONTENT_TYPE).unwrap(),
        "text/plain"
    );
    assert!(response
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap()
        .contains("penpot-activation-code-request.txt"));

    let encoded = text_body(response).await;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .expect("base64");
    let document: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(document["nitrateId"], "nitrate-1");
    assert_eq!(document["publicKey"], "public-key");
    assert_eq!(document["email"], "user@example.com");
    assert!(document["iat"].is_i64());
}

#[tokio::test]
async fn activation_code_request_needs_an_identity() {
    let router = app(true, Some(Arc::new(Client::default())));
    let response = send(
        &router,
        post_to("get-nitrate-activation-code-request", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        kind(&body(response).await),
        Some("validation"),
        "identity error is a validation error"
    );

    let router = app(false, None);
    let response = send(
        &router,
        post_to("get-nitrate-activation-code-request", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

fn http_error(status: u16) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("nitrate-http-error")),
        (Value::kw("status"), Value::Integer(i64::from(status))),
    ]))
}

#[tokio::test]
async fn redeem_maps_the_activation_errors() {
    for (status, expected) in [
        (410, "expired-activation-code"),
        (409, "used-activation-code"),
        (400, "invalid-activation-code"),
    ] {
        let client = Arc::new(Client {
            error: Some(http_error(status)),
            ..Client::default()
        });
        let router = app(true, Some(client));
        let response = send(
            &router,
            post_params(
                "redeem-nitrate-activation-code",
                Some(PROFILE),
                Value::map([(Value::kw("activation-code"), Value::str("code"))]),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let data = body(response).await;
        assert_eq!(
            data.get_kw("code").and_then(Value::as_keyword),
            Some(expected)
        );
    }
}

#[tokio::test]
async fn redeem_answers_the_cancel_date() {
    let client = Arc::new(Client {
        redeem: Some(Some(1_796_558_400_000)),
        ..Client::default()
    });
    let router = app(true, Some(client));
    let response = send(
        &router,
        post_params(
            "redeem-nitrate-activation-code",
            Some(PROFILE),
            Value::map([(Value::kw("activation-code"), Value::str("code"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("cancel-at"),
        Some(&Value::Instant(1_796_558_400_000))
    );

    let client = Arc::new(Client {
        redeem: Some(None),
        ..Client::default()
    });
    let router = app(true, Some(client));
    let response = send(
        &router,
        post_params(
            "redeem-nitrate-activation-code",
            Some(PROFILE),
            Value::map([(Value::kw("activation-code"), Value::str("code"))]),
        ),
    )
    .await;
    assert_eq!(body(response).await.get_kw("cancel-at"), Some(&Value::Nil));
}

#[tokio::test]
async fn redeem_without_a_body_is_invalid() {
    let router = app(true, Some(Arc::new(Client::default())));
    let response = send(
        &router,
        post_params(
            "redeem-nitrate-activation-code",
            Some(PROFILE),
            Value::map([(Value::kw("activation-code"), Value::str("code"))]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("invalid-activation-code")
    );
}

#[tokio::test]
async fn redeem_requires_the_activation_code() {
    let router = app(true, Some(Arc::new(Client::default())));
    let response = send(
        &router,
        post_to("redeem-nitrate-activation-code", Some(PROFILE)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("params-validation")
    );
}

const ORGANIZATION: Uuid = Uuid::from_u128(0x0a);

fn member_params(emails: &[&str]) -> Value {
    Value::map([
        (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
        (
            Value::kw("emails"),
            Value::List(emails.iter().map(|email| Value::str(*email)).collect()),
        ),
    ])
}

fn membership(is_member: bool) -> OrganizationMembership {
    OrganizationMembership {
        is_member,
        organization_id: Some(ORGANIZATION),
        created_at: None,
    }
}

#[tokio::test]
async fn check_organization_members_is_empty_when_the_flag_is_off() {
    let router = app(false, None);
    let response = send(
        &router,
        post_params(
            "check-organization-members",
            Some(PROFILE),
            member_params(&["a@example.com"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::map([]));
}

#[tokio::test]
async fn check_organization_members_maps_each_email() {
    let alice = Uuid::from_u128(0x11);
    let bob = Uuid::from_u128(0x12);
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        members: Some(vec![alice]),
        ..Client::default()
    });
    let profiles = Arc::new(Profiles {
        email: None,
        ids: vec![
            ("alice@example.com".to_owned(), alice),
            ("bob@example.com".to_owned(), bob),
        ],
    });
    let router = app_with_profiles(true, Some(Arc::clone(&client)), profiles);
    let response = send(
        &router,
        post_params(
            "check-organization-members",
            Some(PROFILE),
            member_params(&["alice@example.com", "bob@example.com", "carol@example.com"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(
        data.get(&Value::str("alice@example.com".to_owned())),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        data.get(&Value::str("bob@example.com".to_owned())),
        Some(&Value::Bool(false)),
        "a known profile outside the organization is false"
    );
    assert_eq!(
        data.get(&Value::str("carol@example.com".to_owned())),
        Some(&Value::Bool(false)),
        "an unknown address is false"
    );
    assert_eq!(client.calls(), vec![PROFILE]);
}

#[tokio::test]
async fn check_organization_members_without_a_member_list_answers_false() {
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        members: None,
        ..Client::default()
    });
    let profiles = Arc::new(Profiles {
        email: None,
        ids: vec![("alice@example.com".to_owned(), Uuid::from_u128(0x11))],
    });
    let router = app_with_profiles(true, Some(client), profiles);
    let response = send(
        &router,
        post_params(
            "check-organization-members",
            Some(PROFILE),
            member_params(&["alice@example.com"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await,
        Value::map([(
            Value::str("alice@example.com".to_owned()),
            Value::Bool(false)
        )])
    );
}

#[tokio::test]
async fn check_organization_members_requires_membership() {
    let router = app(
        true,
        Some(Arc::new(Client {
            membership: Some(membership(false)),
            ..Client::default()
        })),
    );
    let response = send(
        &router,
        post_params(
            "check-organization-members",
            Some(PROFILE),
            member_params(&["alice@example.com"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("user-doesnt-belong-organization")
    );
}

#[tokio::test]
async fn check_organization_members_requires_an_existing_organization() {
    let router = app(true, Some(Arc::new(Client::default())));
    let response = send(
        &router,
        post_params(
            "check-organization-members",
            Some(PROFILE),
            member_params(&["alice@example.com"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("organization-does-not-exist")
    );
}

#[tokio::test]
async fn check_organization_members_rejects_bad_addresses() {
    let router = app(true, Some(Arc::new(Client::default())));
    let response = send(
        &router,
        post_params(
            "check-organization-members",
            Some(PROFILE),
            member_params(&["not-an-email"]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("params-validation")
    );
}

const TEAM: Uuid = Uuid::from_u128(0x0b);

fn team_params() -> Value {
    Value::map([
        (Value::kw("team-id"), Value::Uuid(TEAM)),
        (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
    ])
}

fn admin_flags() -> RoleFlags {
    RoleFlags {
        is_owner: false,
        is_admin: true,
        can_edit: true,
    }
}

#[tokio::test]
async fn all_organization_members_in_team_is_false_when_the_flag_is_off() {
    let router = app(false, None);
    let response = send(
        &router,
        post_params(
            "all-organization-members-in-team",
            Some(PROFILE),
            team_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Bool(false));
}

#[tokio::test]
async fn all_organization_members_in_team_checks_the_subset() {
    let alice = Uuid::from_u128(0x11);
    let bob = Uuid::from_u128(0x12);
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        members: Some(vec![alice, bob]),
        ..Client::default()
    });
    let teams = Arc::new(Teams {
        flags: Some(admin_flags()),
        member_ids: vec![alice, bob, Uuid::from_u128(0x13)],
    });
    let router = app_full(
        true,
        Some(Arc::clone(&client)),
        Arc::new(Profiles::default()),
        teams,
    );
    let response = send(
        &router,
        post_params(
            "all-organization-members-in-team",
            Some(PROFILE),
            team_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Bool(true));
    assert_eq!(client.calls(), vec![PROFILE]);
}

#[tokio::test]
async fn all_organization_members_in_team_answers_false_for_missing_teammates() {
    let alice = Uuid::from_u128(0x11);
    let bob = Uuid::from_u128(0x12);
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        members: Some(vec![alice, bob]),
        ..Client::default()
    });
    let teams = Arc::new(Teams {
        flags: Some(admin_flags()),
        member_ids: vec![alice],
    });
    let router = app_full(true, Some(client), Arc::new(Profiles::default()), teams);
    let response = send(
        &router,
        post_params(
            "all-organization-members-in-team",
            Some(PROFILE),
            team_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::Bool(false));
}

#[tokio::test]
async fn all_organization_members_in_team_is_true_without_a_member_list() {
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        members: None,
        ..Client::default()
    });
    let teams = Arc::new(Teams {
        flags: Some(admin_flags()),
        member_ids: Vec::new(),
    });
    let router = app_full(true, Some(client), Arc::new(Profiles::default()), teams);
    let response = send(
        &router,
        post_params(
            "all-organization-members-in-team",
            Some(PROFILE),
            team_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await,
        Value::Bool(true),
        "an unusable member list folds to the empty set"
    );
}

#[tokio::test]
async fn all_organization_members_in_team_requires_team_admin() {
    for flags in [
        Some(RoleFlags {
            is_owner: false,
            is_admin: false,
            can_edit: true,
        }),
        None,
    ] {
        let teams = Arc::new(Teams {
            flags,
            member_ids: Vec::new(),
        });
        let router = app_full(
            true,
            Some(Arc::new(Client::default())),
            Arc::new(Profiles::default()),
            teams,
        );
        let response = send(
            &router,
            post_params(
                "all-organization-members-in-team",
                Some(PROFILE),
                team_params(),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            body(response)
                .await
                .get_kw("code")
                .and_then(Value::as_keyword),
            Some("insufficient-permissions")
        );
    }
}

#[tokio::test]
async fn all_organization_members_in_team_requires_organization_membership() {
    let teams = Arc::new(Teams {
        flags: Some(admin_flags()),
        member_ids: Vec::new(),
    });
    let router = app_full(
        true,
        Some(Arc::new(Client {
            membership: Some(membership(false)),
            ..Client::default()
        })),
        Arc::new(Profiles::default()),
        teams,
    );
    let response = send(
        &router,
        post_params(
            "all-organization-members-in-team",
            Some(PROFILE),
            team_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("user-doesnt-belong-organization")
    );
}

const ORGANIZATION_TWO: Uuid = Uuid::from_u128(0x0c);

fn organizations_params() -> Value {
    Value::map([
        (Value::kw("team-id"), Value::Uuid(TEAM)),
        (
            Value::kw("organization-ids"),
            Value::List(vec![
                Value::Uuid(ORGANIZATION),
                Value::Uuid(ORGANIZATION_TWO),
            ]),
        ),
    ])
}

fn member_of(organization_id: Uuid) -> (Uuid, OrganizationMembership) {
    (
        organization_id,
        OrganizationMembership {
            is_member: true,
            organization_id: Some(organization_id),
            created_at: None,
        },
    )
}

fn answered(result: &Value, organization_id: Uuid) -> Option<bool> {
    result
        .get(&Value::Uuid(organization_id))
        .and_then(|value| match value {
            Value::Bool(flag) => Some(*flag),
            _ => None,
        })
}

#[tokio::test]
async fn all_team_members_in_organizations_is_empty_when_the_flag_is_off() {
    let router = app(false, None);
    let response = send(
        &router,
        post_params(
            "all-team-members-in-organizations",
            Some(PROFILE),
            organizations_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, Value::map([]));
}

#[tokio::test]
async fn all_team_members_in_organizations_answers_each_organization() {
    let alice = Uuid::from_u128(0x11);
    let bob = Uuid::from_u128(0x12);
    let client = Arc::new(Client {
        memberships_by_org: vec![member_of(ORGANIZATION), member_of(ORGANIZATION_TWO)],
        members_by_org: vec![
            (ORGANIZATION, Some(vec![alice, bob])),
            (ORGANIZATION_TWO, Some(vec![alice])),
        ],
        ..Client::default()
    });
    let teams = Arc::new(Teams {
        flags: Some(admin_flags()),
        member_ids: vec![alice, bob],
    });
    let router = app_full(true, Some(client), Arc::new(Profiles::default()), teams);
    let response = send(
        &router,
        post_params(
            "all-team-members-in-organizations",
            Some(PROFILE),
            organizations_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(answered(&data, ORGANIZATION), Some(true));
    assert_eq!(
        answered(&data, ORGANIZATION_TWO),
        Some(false),
        "bob is missing from the second organization"
    );
}

#[tokio::test]
async fn all_team_members_in_organizations_without_a_member_list_answers_false() {
    let alice = Uuid::from_u128(0x11);
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        members: None,
        ..Client::default()
    });
    let teams = Arc::new(Teams {
        flags: Some(admin_flags()),
        member_ids: vec![alice],
    });
    let router = app_full(true, Some(client), Arc::new(Profiles::default()), teams);
    let response = send(
        &router,
        post_params(
            "all-team-members-in-organizations",
            Some(PROFILE),
            Value::map([
                (Value::kw("team-id"), Value::Uuid(TEAM)),
                (
                    Value::kw("organization-ids"),
                    Value::List(vec![Value::Uuid(ORGANIZATION)]),
                ),
            ]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(answered(&body(response).await, ORGANIZATION), Some(false));
}

#[tokio::test]
async fn all_team_members_in_organizations_requires_team_admin() {
    let teams = Arc::new(Teams {
        flags: Some(RoleFlags {
            is_owner: false,
            is_admin: false,
            can_edit: true,
        }),
        member_ids: Vec::new(),
    });
    let router = app_full(
        true,
        Some(Arc::new(Client::default())),
        Arc::new(Profiles::default()),
        teams,
    );
    let response = send(
        &router,
        post_params(
            "all-team-members-in-organizations",
            Some(PROFILE),
            organizations_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("insufficient-permissions")
    );
}

#[tokio::test]
async fn all_team_members_in_organizations_checks_every_membership_first() {
    let client = Arc::new(Client {
        memberships_by_org: vec![
            member_of(ORGANIZATION),
            (
                ORGANIZATION_TWO,
                OrganizationMembership {
                    is_member: false,
                    organization_id: Some(ORGANIZATION_TWO),
                    created_at: None,
                },
            ),
        ],
        members_by_org: vec![
            (ORGANIZATION, Some(vec![Uuid::from_u128(0x11)])),
            (ORGANIZATION_TWO, Some(vec![Uuid::from_u128(0x11)])),
        ],
        ..Client::default()
    });
    let teams = Arc::new(Teams {
        flags: Some(admin_flags()),
        member_ids: vec![Uuid::from_u128(0x11)],
    });
    let router = app_full(true, Some(client), Arc::new(Profiles::default()), teams);
    let response = send(
        &router,
        post_params(
            "all-team-members-in-organizations",
            Some(PROFILE),
            organizations_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("user-doesnt-belong-organization")
    );
}

fn permissions_with(new_team_members: Option<&str>) -> OrganizationPermissions {
    let mut permissions = HashMap::new();
    if let Some(value) = new_team_members {
        permissions.insert("new-team-members".to_owned(), value.to_owned());
    }
    OrganizationPermissions {
        organization_id: ORGANIZATION,
        owner_id: Uuid::from_u128(1),
        permissions,
    }
}

fn external_app(client: Arc<Client>, profiles: Arc<Profiles>, emails: &[&str]) -> Router {
    let teams = Arc::new(InvitingTeams {
        inner: Teams {
            flags: Some(admin_flags()),
            member_ids: Vec::new(),
        },
        emails: emails.iter().map(|email| (*email).to_owned()).collect(),
    });
    app_full(true, Some(client), profiles, teams)
}

fn external_params() -> Value {
    Value::map([
        (Value::kw("team-id"), Value::Uuid(TEAM)),
        (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
    ])
}

#[tokio::test]
async fn check_team_external_invitations_is_false_when_the_flag_is_off() {
    let router = app(false, None);
    let response = send(
        &router,
        post_params(
            "check-team-external-invitations",
            Some(PROFILE),
            external_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(
        data.get_kw("has-external-invitations"),
        Some(&Value::Bool(false))
    );
    assert_eq!(data.get_kw("allows-anybody"), Some(&Value::Bool(false)));
}

#[tokio::test]
async fn check_team_external_invitations_allows_anybody_by_default() {
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        permissions: None,
        ..Client::default()
    });
    let router = external_app(
        client,
        Arc::new(Profiles::default()),
        &["outsider@example.com"],
    );
    let response = send(
        &router,
        post_params(
            "check-team-external-invitations",
            Some(PROFILE),
            external_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(data.get_kw("allows-anybody"), Some(&Value::Bool(true)));
    assert_eq!(
        data.get_kw("has-external-invitations"),
        Some(&Value::Bool(false))
    );
}

#[tokio::test]
async fn check_team_external_invitations_sees_an_outsider() {
    let alice = Uuid::from_u128(0x11);
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        permissions: Some(permissions_with(Some("members"))),
        members: Some(vec![alice]),
        ..Client::default()
    });
    let profiles = Arc::new(Profiles {
        email: None,
        ids: vec![("member@example.com".to_owned(), alice)],
    });
    let router = external_app(client, profiles, &["outsider@example.com"]);
    let response = send(
        &router,
        post_params(
            "check-team-external-invitations",
            Some(PROFILE),
            external_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(
        data.get_kw("has-external-invitations"),
        Some(&Value::Bool(true))
    );
    assert_eq!(data.get_kw("allows-anybody"), Some(&Value::Bool(false)));
}

#[tokio::test]
async fn check_team_external_invitations_ignores_members() {
    let alice = Uuid::from_u128(0x11);
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        permissions: Some(permissions_with(Some("members"))),
        members: Some(vec![alice]),
        ..Client::default()
    });
    let profiles = Arc::new(Profiles {
        email: None,
        ids: vec![("member@example.com".to_owned(), alice)],
    });
    let router = external_app(client, profiles, &["member@example.com"]);
    let response = send(
        &router,
        post_params(
            "check-team-external-invitations",
            Some(PROFILE),
            external_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(
        data.get_kw("has-external-invitations"),
        Some(&Value::Bool(false))
    );
    assert_eq!(data.get_kw("allows-anybody"), Some(&Value::Bool(false)));
}

#[tokio::test]
async fn check_team_external_invitations_requires_team_admin() {
    let teams = Arc::new(Teams {
        flags: Some(RoleFlags {
            is_owner: false,
            is_admin: false,
            can_edit: true,
        }),
        member_ids: Vec::new(),
    });
    let router = app_full(
        true,
        Some(Arc::new(Client::default())),
        Arc::new(Profiles::default()),
        teams,
    );
    let response = send(
        &router,
        post_params(
            "check-team-external-invitations",
            Some(PROFILE),
            external_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("insufficient-permissions")
    );
}

#[tokio::test]
async fn check_team_external_invitations_requires_organization_membership() {
    let client = Arc::new(Client {
        membership: Some(membership(false)),
        permissions: Some(permissions_with(Some("members"))),
        ..Client::default()
    });
    let router = external_app(
        client,
        Arc::new(Profiles::default()),
        &["outsider@example.com"],
    );
    let response = send(
        &router,
        post_params(
            "check-team-external-invitations",
            Some(PROFILE),
            external_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("user-doesnt-belong-organization")
    );
}

const DEFAULT_TEAM: Uuid = Uuid::from_u128(0x20);
const SOLO_TEAM: Uuid = Uuid::from_u128(0x21);
const SHARED_TEAM: Uuid = Uuid::from_u128(0x22);
const EXIT_TEAM: Uuid = Uuid::from_u128(0x23);
const IGNORED_TEAM: Uuid = Uuid::from_u128(0x24);

fn leave_row(id: Uuid, name: &str, is_owner: bool, member_count: i64) -> NitrateTeamRow {
    NitrateTeamRow {
        id,
        name: name.to_owned(),
        is_owner,
        member_count,
        member_ids: Vec::new(),
    }
}

fn leave_summary() -> OrganizationSummary {
    OrganizationSummary {
        id: ORGANIZATION,
        name: "Acme".to_owned(),
        owner_id: Uuid::from_u128(1),
        logo_id: None,
        avatar_bg_url: None,
        sso_active: false,
        teams: [
            DEFAULT_TEAM,
            SOLO_TEAM,
            SHARED_TEAM,
            EXIT_TEAM,
            IGNORED_TEAM,
        ]
        .into_iter()
        .map(|id| OrganizationTeam {
            id,
            is_your_penpot: false,
        })
        .collect(),
    }
}

#[derive(Default)]
struct LeaveTeams {
    rows: Vec<NitrateTeamRow>,
    file_counts: HashMap<Uuid, i64>,
    members: Vec<NitrateTeamMemberRow>,
    deleted: Mutex<Vec<(Uuid, bool)>>,
    left: Mutex<Vec<(Uuid, Option<Uuid>)>>,
    prefixed: Mutex<Vec<(Uuid, String)>>,
}

#[async_trait::async_trait]
impl NitrateTeamStore for LeaveTeams {
    async fn team_permissions(
        &self,
        _profile_id: Uuid,
        _team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        Ok(None)
    }

    async fn team_member_ids(&self, _team_id: Uuid) -> Result<Vec<Uuid>, Cause> {
        Ok(Vec::new())
    }

    async fn team_invitation_emails(&self, _team_id: Uuid) -> Result<Vec<String>, Cause> {
        Ok(Vec::new())
    }

    async fn organization_teams_for_profile(
        &self,
        _profile_id: Uuid,
        _team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamRow>, Cause> {
        Ok(self.rows.clone())
    }

    async fn team_file_counts(&self, _team_ids: &[Uuid]) -> Result<HashMap<Uuid, i64>, Cause> {
        Ok(self.file_counts.clone())
    }

    async fn team_member_rows(
        &self,
        _team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamMemberRow>, Cause> {
        Ok(self.members.clone())
    }

    async fn team_is_default(&self, _team_id: Uuid) -> Result<Option<bool>, Cause> {
        Ok(None)
    }

    async fn leave_team(
        &self,
        team_id: Uuid,
        _profile_id: Uuid,
        reassign_to: Option<Uuid>,
    ) -> Result<(), Cause> {
        self.left
            .lock()
            .expect("left teams")
            .push((team_id, reassign_to));
        Ok(())
    }

    async fn delete_team(
        &self,
        team_id: Uuid,
        allow_default: bool,
        _deleted_at_ms: i64,
        _now_ms: i64,
        _queue: &str,
    ) -> Result<(), Cause> {
        self.deleted
            .lock()
            .expect("deleted teams")
            .push((team_id, allow_default));
        Ok(())
    }

    async fn prefix_team_name_and_unset_default(
        &self,
        team_id: Uuid,
        prefix: &str,
    ) -> Result<(), Cause> {
        self.prefixed
            .lock()
            .expect("prefixed teams")
            .push((team_id, prefix.to_owned()));
        Ok(())
    }
}

fn leave_params() -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(ORGANIZATION)),
        (Value::kw("default-team-id"), Value::Uuid(DEFAULT_TEAM)),
    ])
}

fn leave_client(created_at: Option<i64>) -> Arc<Client> {
    Arc::new(Client {
        membership: Some(OrganizationMembership {
            is_member: true,
            organization_id: Some(ORGANIZATION),
            created_at,
        }),
        members: Some(vec![
            PROFILE,
            Uuid::from_u128(0x11),
            Uuid::from_u128(0x12),
            Uuid::from_u128(0x13),
        ]),
        summary: Some(leave_summary()),
        ..Client::default()
    })
}

fn leave_router(
    client: Arc<Client>,
    rows: Vec<NitrateTeamRow>,
    file_counts: HashMap<Uuid, i64>,
) -> Router {
    let teams = Arc::new(LeaveTeams {
        rows,
        file_counts,
        members: vec![
            NitrateTeamMemberRow {
                team_id: SHARED_TEAM,
                id: PROFILE,
                name: "Me".to_owned(),
                email: "me@example.com".to_owned(),
                is_admin: true,
            },
            NitrateTeamMemberRow {
                team_id: SHARED_TEAM,
                id: Uuid::from_u128(0x11),
                name: "Alice".to_owned(),
                email: "alice@example.com".to_owned(),
                is_admin: false,
            },
            NitrateTeamMemberRow {
                team_id: EXIT_TEAM,
                id: Uuid::from_u128(0x12),
                name: "Bob".to_owned(),
                email: "bob@example.com".to_owned(),
                is_admin: false,
            },
        ],
        ..LeaveTeams::default()
    });
    app_full(true, Some(client), Arc::new(Profiles::default()), teams)
}

fn leave_rows() -> Vec<NitrateTeamRow> {
    vec![
        leave_row(DEFAULT_TEAM, "Default", true, 3),
        leave_row(SOLO_TEAM, "Solo", true, 1),
        leave_row(SHARED_TEAM, "Shared", true, 2),
        leave_row(EXIT_TEAM, "Exit", false, 2),
        leave_row(IGNORED_TEAM, "Ignored", false, 1),
    ]
}

#[tokio::test]
async fn leave_summary_builds_the_plan() {
    let router = leave_router(
        leave_client(Some(1_796_083_200_000)),
        leave_rows(),
        HashMap::from([(SHARED_TEAM, 2)]),
    );
    let response = send(
        &router,
        post_params(
            "get-leave-organization-summary",
            Some(PROFILE),
            leave_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(data.get_kw("teams-to-delete"), Some(&Value::Integer(1)));
    assert_eq!(data.get_kw("teams-to-transfer"), Some(&Value::Integer(1)));
    assert_eq!(data.get_kw("teams-to-exit"), Some(&Value::Integer(1)));
    assert_eq!(data.get_kw("teams-to-detach"), Some(&Value::Integer(0)));
    assert_eq!(
        data.get_kw("team-ids-to-delete").and_then(Value::items),
        Some(vec![&Value::Uuid(SOLO_TEAM)])
    );
    assert_eq!(
        data.get_kw("member-added-at"),
        Some(&Value::Instant(1_796_083_200_000))
    );
    assert_eq!(
        data.get_kw("organization-member-count-before"),
        Some(&Value::Integer(4))
    );

    let teams = data
        .get_kw("transferable-teams")
        .and_then(Value::items)
        .expect("transferable teams");
    assert_eq!(teams.len(), 1);
    assert_eq!(teams[0].get_kw("id"), Some(&Value::Uuid(SHARED_TEAM)));
    assert_eq!(
        teams[0].get_kw("name").and_then(Value::as_str),
        Some("Shared")
    );
    let members = teams[0]
        .get_kw("members")
        .and_then(Value::items)
        .expect("members");
    assert_eq!(members.len(), 1, "the caller is not a reassignment target");
    assert_eq!(
        members[0].get_kw("id"),
        Some(&Value::Uuid(Uuid::from_u128(0x11)))
    );
    assert_eq!(
        members[0].get_kw("email").and_then(Value::as_str),
        Some("alice@example.com")
    );
    assert_eq!(members[0].get_kw("is-admin"), Some(&Value::Bool(false)));
}

#[tokio::test]
async fn leave_summary_keeps_a_default_team_with_files() {
    let router = leave_router(
        leave_client(None),
        leave_rows(),
        HashMap::from([(DEFAULT_TEAM, 1)]),
    );
    let response = send(
        &router,
        post_params(
            "get-leave-organization-summary",
            Some(PROFILE),
            leave_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(data.get_kw("teams-to-detach"), Some(&Value::Integer(1)));
    assert_eq!(data.get_kw("member-added-at"), Some(&Value::Nil));
}

#[tokio::test]
async fn leave_summary_detaches_a_protected_team() {
    let router = leave_router(
        leave_client(None),
        leave_rows(),
        HashMap::from([(SOLO_TEAM, 2)]),
    );
    let response = send(
        &router,
        post_params(
            "get-leave-organization-summary",
            Some(PROFILE),
            leave_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(data.get_kw("teams-to-delete"), Some(&Value::Integer(0)));
    assert_eq!(data.get_kw("teams-to-detach"), Some(&Value::Integer(1)));
    assert_eq!(
        data.get_kw("team-ids-to-delete").and_then(Value::items),
        Some(Vec::new())
    );
}

#[tokio::test]
async fn leave_summary_requires_a_valid_default_team() {
    let router = leave_router(
        leave_client(None),
        vec![leave_row(SOLO_TEAM, "Solo", true, 1)],
        HashMap::new(),
    );
    let response = send(
        &router,
        post_params(
            "get-leave-organization-summary",
            Some(PROFILE),
            leave_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("not-valid-teams")
    );
}

#[tokio::test]
async fn leave_summary_is_not_valid_when_the_flag_is_off() {
    let router = app(false, None);
    let response = send(
        &router,
        post_params(
            "get-leave-organization-summary",
            Some(PROFILE),
            leave_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("not-valid-teams")
    );
}

fn remove_params() -> Value {
    Value::map([
        (Value::kw("profile-id"), Value::Uuid(PROFILE)),
        (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
        (Value::kw("default-team-id"), Value::Uuid(DEFAULT_TEAM)),
    ])
}

#[tokio::test]
async fn remove_from_organization_summary_returns_the_four_counts() {
    let router = leave_router(leave_client(None), leave_rows(), HashMap::new());
    let response = send(
        &router,
        post_params(
            "get-remove-from-organization-summary",
            Some(PROFILE),
            remove_params(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(data.get_kw("teams-to-delete"), Some(&Value::Integer(1)));
    assert_eq!(data.get_kw("teams-to-transfer"), Some(&Value::Integer(1)));
    assert_eq!(data.get_kw("teams-to-exit"), Some(&Value::Integer(1)));
    assert_eq!(data.get_kw("teams-to-detach"), Some(&Value::Integer(0)));
}

#[tokio::test]
async fn remove_from_organization_summary_detaches_teams_with_files() {
    let router = leave_router(
        leave_client(None),
        leave_rows(),
        HashMap::from([(SOLO_TEAM, 1)]),
    );
    let response = send(
        &router,
        post_params(
            "get-remove-from-organization-summary",
            Some(PROFILE),
            remove_params(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(data.get_kw("teams-to-delete"), Some(&Value::Integer(0)));
    assert_eq!(data.get_kw("teams-to-detach"), Some(&Value::Integer(1)));
}

#[tokio::test]
async fn remove_from_organization_summary_rejects_an_unknown_default_team() {
    let router = leave_router(leave_client(None), leave_rows(), HashMap::new());
    let response = send(
        &router,
        post_params(
            "get-remove-from-organization-summary",
            Some(PROFILE),
            Value::map([
                (Value::kw("profile-id"), Value::Uuid(PROFILE)),
                (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
                (
                    Value::kw("default-team-id"),
                    Value::Uuid(Uuid::from_u128(999)),
                ),
            ]),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("not-valid-teams")
    );
}

#[tokio::test]
async fn remove_from_organization_summary_requires_a_session_and_the_flag() {
    let router = leave_router(leave_client(None), leave_rows(), HashMap::new());
    let anonymous = send(
        &router,
        post_params(
            "get-remove-from-organization-summary",
            None,
            remove_params(),
        ),
    )
    .await;
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);

    let disabled = send(
        &app(false, None),
        post_params(
            "get-remove-from-organization-summary",
            Some(PROFILE),
            remove_params(),
        ),
    )
    .await;
    assert_eq!(disabled.status(), StatusCode::NOT_FOUND);
}

#[derive(Default)]
struct InvitationStore {
    rows: Vec<OrganizationInvitation>,
    deleted: Mutex<Vec<(Uuid, String, Vec<Uuid>)>>,
    deleted_all: Mutex<Vec<(Uuid, Vec<Uuid>)>>,
    member_ids: Mutex<Vec<Vec<Uuid>>>,
    member_emails: Vec<String>,
    exists: bool,
    exists_queries: Mutex<Vec<(Vec<Uuid>, Vec<String>)>>,
    deleted_non_member: Mutex<Vec<(Vec<Uuid>, Vec<Uuid>)>>,
}

#[async_trait::async_trait]
impl NitrateInvitationStore for InvitationStore {
    async fn organization_invitations(
        &self,
        _organization_id: Uuid,
        _team_ids: &[Uuid],
    ) -> Result<Vec<OrganizationInvitation>, Cause> {
        Ok(self.rows.clone())
    }

    async fn delete_organization_invitations(
        &self,
        organization_id: Uuid,
        email: &str,
        team_ids: &[Uuid],
    ) -> Result<(), Cause> {
        self.deleted.lock().expect("deleted").push((
            organization_id,
            email.to_owned(),
            team_ids.to_vec(),
        ));
        Ok(())
    }

    async fn delete_all_organization_invitations(
        &self,
        organization_id: Uuid,
        team_ids: &[Uuid],
    ) -> Result<(), Cause> {
        self.deleted_all
            .lock()
            .expect("deleted all")
            .push((organization_id, team_ids.to_vec()));
        Ok(())
    }

    async fn profile_emails(&self, member_ids: &[Uuid]) -> Result<Vec<String>, Cause> {
        self.member_ids
            .lock()
            .expect("member ids")
            .push(member_ids.to_vec());
        Ok(self.member_emails.clone())
    }

    async fn exists_non_member_team_invitations(
        &self,
        team_ids: &[Uuid],
        member_emails: &[String],
    ) -> Result<bool, Cause> {
        self.exists_queries
            .lock()
            .expect("exists queries")
            .push((team_ids.to_vec(), member_emails.to_vec()));
        Ok(self.exists)
    }

    async fn delete_non_member_team_invitations(
        &self,
        team_ids: &[Uuid],
        member_ids: &[Uuid],
    ) -> Result<(), Cause> {
        self.deleted_non_member
            .lock()
            .expect("deleted non member")
            .push((team_ids.to_vec(), member_ids.to_vec()));
        Ok(())
    }
}

fn invitation_router(client: Arc<Client>, store: Arc<InvitationStore>) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        true,
        Some(client as Arc<dyn NitrateClient>),
        Arc::new(Profiles::default()),
        Arc::new(LeaveTeams::default()),
        "http://penpot.example",
        "test:default",
        std::time::Duration::ZERO,
    )
    .with_invitations(store)
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn summary_client() -> Arc<Client> {
    Arc::new(Client {
        summary: Some(leave_summary()),
        ..Client::default()
    })
}

fn organization_params() -> Value {
    Value::map([(Value::kw("organization-id"), Value::Uuid(ORGANIZATION))])
}

#[tokio::test]
async fn organization_invitations_return_the_profile_and_photo() {
    let profile_id = Uuid::from_u128(0x22);
    let photo_id = Uuid::from_u128(0x23);
    let store = Arc::new(InvitationStore {
        rows: vec![OrganizationInvitation {
            id: Uuid::from_u128(0x21),
            organization_id: Some(ORGANIZATION),
            email: "invitee@example.com".to_owned(),
            sent_at_ms: 1_796_083_200_000,
            name: Some("Invitee".to_owned()),
            profile_id: Some(profile_id),
            photo_id: Some(photo_id),
        }],
        ..InvitationStore::default()
    });
    let router = invitation_router(summary_client(), store);
    let response = send(
        &router,
        post_params(
            "get-organization-invitations",
            Some(PROFILE),
            organization_params(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    let rows = data.items().expect("invitation rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].get_kw("email").and_then(Value::as_str),
        Some("invitee@example.com")
    );
    assert_eq!(
        rows[0].get_kw("sent-at"),
        Some(&Value::Instant(1_796_083_200_000))
    );
    assert_eq!(rows[0].get_kw("profile-id"), Some(&Value::Uuid(profile_id)));
    assert_eq!(
        rows[0].get_kw("photo-url").and_then(Value::as_str),
        Some(format!("http://penpot.example/assets/by-id/{photo_id}").as_str())
    );
}

#[tokio::test]
async fn organization_invitations_omit_the_photo_url_without_a_photo() {
    let store = Arc::new(InvitationStore {
        rows: vec![OrganizationInvitation {
            id: Uuid::from_u128(0x21),
            organization_id: None,
            email: "invitee@example.com".to_owned(),
            sent_at_ms: 1_796_083_200_000,
            name: None,
            profile_id: None,
            photo_id: None,
        }],
        ..InvitationStore::default()
    });
    let router = invitation_router(summary_client(), store);
    let response = send(
        &router,
        post_params(
            "get-organization-invitations",
            Some(PROFILE),
            organization_params(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    let rows = data.items().expect("invitation rows");
    assert!(rows[0].get_kw("photo-url").is_none());
    assert_eq!(rows[0].get_kw("name"), Some(&Value::Nil));
}

#[tokio::test]
async fn delete_organization_invitations_cleans_the_email() {
    let store = Arc::new(InvitationStore::default());
    let router = invitation_router(summary_client(), Arc::clone(&store));
    let response = send(
        &router,
        post_params(
            "delete-organization-invitations",
            Some(PROFILE),
            Value::map([
                (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
                (
                    Value::kw("email"),
                    Value::str("MAILTO:<Invitee@Example.com>"),
                ),
            ]),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let deleted = store.deleted.lock().expect("deleted");
    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0].0, ORGANIZATION);
    assert_eq!(deleted[0].1, "invitee@example.com");
    assert_eq!(deleted[0].2.len(), 5, "the organization summary team ids");
}

#[tokio::test]
async fn delete_all_organization_invitations_is_public() {
    let store = Arc::new(InvitationStore::default());
    let router = invitation_router(summary_client(), Arc::clone(&store));
    let response = send(
        &router,
        post_params(
            "delete-all-organization-invitations",
            None,
            organization_params(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let deleted_all = store.deleted_all.lock().expect("deleted all");
    assert_eq!(deleted_all.len(), 1);
    assert_eq!(deleted_all[0].0, ORGANIZATION);
    assert_eq!(deleted_all[0].1.len(), 5);
}

fn non_member_invitation_params() -> Value {
    Value::map([
        (
            Value::kw("team-ids"),
            Value::Array(vec![
                Value::Uuid(Uuid::from_u128(0x31)),
                Value::Uuid(Uuid::from_u128(0x32)),
            ]),
        ),
        (
            Value::kw("member-ids"),
            Value::Array(vec![
                Value::Uuid(Uuid::from_u128(0x33)),
                Value::Uuid(Uuid::from_u128(0x34)),
            ]),
        ),
    ])
}

#[tokio::test]
async fn exists_non_member_team_invitations_resolves_member_emails() {
    let store = Arc::new(InvitationStore {
        member_emails: vec!["member@example.com".to_owned()],
        exists: true,
        ..InvitationStore::default()
    });
    let router = invitation_router(summary_client(), Arc::clone(&store));
    let response = send(
        &router,
        post_params(
            "exists-organization-team-invitations-for-non-members",
            Some(PROFILE),
            non_member_invitation_params(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("exists"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        store.member_ids.lock().expect("member ids").as_slice(),
        &[vec![Uuid::from_u128(0x33), Uuid::from_u128(0x34)]]
    );
    let queries = store.exists_queries.lock().expect("exists queries");
    assert_eq!(queries.len(), 1);
    assert_eq!(
        queries[0].0,
        vec![Uuid::from_u128(0x31), Uuid::from_u128(0x32)]
    );
    assert_eq!(queries[0].1, vec!["member@example.com".to_owned()]);
}

#[tokio::test]
async fn exists_non_member_team_invitations_reports_false() {
    let store = Arc::new(InvitationStore::default());
    let router = invitation_router(summary_client(), Arc::clone(&store));
    let response = send(
        &router,
        post_params(
            "exists-organization-team-invitations-for-non-members",
            Some(PROFILE),
            non_member_invitation_params(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("exists"),
        Some(&Value::Bool(false))
    );
}

#[tokio::test]
async fn delete_non_member_team_invitations_passes_the_ids() {
    let store = Arc::new(InvitationStore::default());
    let router = invitation_router(summary_client(), Arc::clone(&store));
    let response = send(
        &router,
        post_params(
            "delete-organization-team-invitations-for-non-members",
            Some(PROFILE),
            non_member_invitation_params(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let deleted = store.deleted_non_member.lock().expect("deleted non member");
    assert_eq!(deleted.len(), 1);
    assert_eq!(
        deleted[0].0,
        vec![Uuid::from_u128(0x31), Uuid::from_u128(0x32)]
    );
    assert_eq!(
        deleted[0].1,
        vec![Uuid::from_u128(0x33), Uuid::from_u128(0x34)]
    );
}

#[tokio::test]
async fn organization_invitation_commands_require_a_session() {
    let router = invitation_router(summary_client(), Arc::new(InvitationStore::default()));
    let list = send(
        &router,
        post_params("get-organization-invitations", None, organization_params()),
    )
    .await;
    assert_eq!(list.status(), StatusCode::UNAUTHORIZED);

    let delete = send(
        &router,
        post_params(
            "delete-organization-invitations",
            None,
            Value::map([
                (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
                (Value::kw("email"), Value::str("invitee@example.com")),
            ]),
        ),
    )
    .await;
    assert_eq!(delete.status(), StatusCode::UNAUTHORIZED);
}

#[derive(Default)]
struct RecordingNotifier {
    published: Mutex<Vec<(Uuid, transit::Map)>>,
}

#[async_trait::async_trait]
impl rpc::notify::Notifier for RecordingNotifier {
    async fn publish(&self, topic: Uuid, message: transit::Map) {
        self.published
            .lock()
            .expect("published")
            .push((topic, message));
    }
}

fn deletion_router(
    client: Arc<Client>,
    teams: Arc<LeaveTeams>,
    notifier: Arc<RecordingNotifier>,
) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        true,
        Some(client as Arc<dyn NitrateClient>),
        Arc::new(Profiles::default()),
        teams,
        "http://penpot.example",
        "test:default",
        std::time::Duration::from_secs(60),
    )
    .with_notifier(notifier)
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn summary_with(teams: Vec<OrganizationTeam>, name: &str) -> Arc<Client> {
    Arc::new(Client {
        summary: Some(OrganizationSummary {
            id: ORGANIZATION,
            name: name.to_owned(),
            owner_id: PROFILE,
            logo_id: None,
            avatar_bg_url: None,
            sso_active: false,
            teams,
        }),
        ..Client::default()
    })
}

fn organization_team(id: Uuid, is_your_penpot: bool) -> OrganizationTeam {
    OrganizationTeam { id, is_your_penpot }
}

fn notify_router(notifier: Arc<RecordingNotifier>) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        true,
        None,
        Arc::new(Profiles::default()),
        Arc::new(LeaveTeams::default()),
        "http://penpot.example",
        "test:default",
        std::time::Duration::ZERO,
    )
    .with_notifier(notifier)
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn notify_team_params(organization: Value, is_your_penpot: Option<bool>) -> Value {
    let team = Uuid::from_u128(0x51);
    let mut fields = vec![
        (Value::kw("id"), Value::Uuid(team)),
        (Value::kw("organization"), organization),
    ];
    if let Some(value) = is_your_penpot {
        fields.push((Value::kw("is-your-penpot"), Value::Bool(value)));
    }
    Value::map(fields)
}

#[tokio::test]
async fn notify_team_change_publishes_the_selected_team() {
    let notifier = Arc::new(RecordingNotifier::default());
    let router = notify_router(Arc::clone(&notifier));
    let response = send(
        &router,
        post_params(
            "notify-team-change",
            None,
            notify_team_params(
                Value::map([
                    (Value::kw("id"), Value::Uuid(ORGANIZATION)),
                    (Value::kw("name"), Value::str("Acme")),
                ]),
                Some(true),
            ),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let published = notifier.published.lock().expect("published");
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].0, Uuid::from_u128(0x51));
    let message = &published[0].1;
    assert_eq!(
        message.get_kw("type"),
        Some(&Value::kw("team-organization-change"))
    );
    assert_eq!(message.get_kw("notification"), Some(&Value::Nil));
    let team = message
        .get_kw("team")
        .and_then(Value::as_map)
        .expect("team");
    assert_eq!(team.get_kw("is-your-penpot"), Some(&Value::Bool(true)));
    assert!(team.get_kw("organization").is_some());
}

#[tokio::test]
async fn notify_team_change_flags_a_detached_organization() {
    let notifier = Arc::new(RecordingNotifier::default());
    let router = notify_router(Arc::clone(&notifier));
    let response = send(
        &router,
        post_params(
            "notify-team-change",
            None,
            notify_team_params(
                Value::map([(Value::kw("name"), Value::str("Old org"))]),
                None,
            ),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let published = notifier.published.lock().expect("published");
    assert_eq!(published.len(), 1);
    assert_eq!(
        published[0]
            .1
            .get_kw("notification")
            .and_then(Value::as_str),
        Some("dashboard.team-no-longer-belong-organization")
    );
    let team = published[0]
        .1
        .get_kw("team")
        .and_then(Value::as_map)
        .expect("team");
    assert!(team.get_kw("is-your-penpot").is_none());
}

#[tokio::test]
async fn notify_team_change_rejects_a_nameless_organization() {
    let notifier = Arc::new(RecordingNotifier::default());
    let router = notify_router(Arc::clone(&notifier));
    let response = send(
        &router,
        post_params(
            "notify-team-change",
            None,
            notify_team_params(Value::map([(Value::kw("name"), Value::str("   "))]), None),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(notifier.published.lock().expect("published").is_empty());
}

#[tokio::test]
async fn organization_deletion_prefixes_imported_teams_with_files() {
    let imported = Uuid::from_u128(0x61);
    let organization_owned = Uuid::from_u128(0x62);
    let notifier = Arc::new(RecordingNotifier::default());
    let teams = Arc::new(LeaveTeams {
        file_counts: HashMap::from([(imported, 3)]),
        ..LeaveTeams::default()
    });
    let router = deletion_router(
        summary_with(
            vec![
                organization_team(imported, true),
                organization_team(organization_owned, false),
            ],
            "Acme (EU)!!",
        ),
        Arc::clone(&teams),
        Arc::clone(&notifier),
    );
    let response = send(
        &router,
        post_params("notify-organization-deletion", None, organization_params()),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        teams.prefixed.lock().expect("prefixed").as_slice(),
        &[(imported, "[Acme (EU)] ".to_owned())]
    );
    assert!(teams.deleted.lock().expect("deleted").is_empty());
    let published = notifier.published.lock().expect("published");
    assert_eq!(published.len(), 1);
    let message = &published[0].1;
    assert_eq!(
        message.get_kw("teams"),
        Some(&Value::List(vec![
            Value::Uuid(imported),
            Value::Uuid(organization_owned),
        ]))
    );
    assert_eq!(
        message.get_kw("deleted-teams"),
        Some(&Value::List(Vec::new()))
    );
}

#[tokio::test]
async fn organization_deletion_removes_empty_imported_teams() {
    let imported = Uuid::from_u128(0x61);
    let notifier = Arc::new(RecordingNotifier::default());
    let teams = Arc::new(LeaveTeams {
        file_counts: HashMap::from([(imported, 0)]),
        ..LeaveTeams::default()
    });
    let router = deletion_router(
        summary_with(vec![organization_team(imported, true)], "Acme"),
        Arc::clone(&teams),
        Arc::clone(&notifier),
    );
    let response = send(
        &router,
        post_params("notify-organization-deletion", None, organization_params()),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(teams.prefixed.lock().expect("prefixed").is_empty());
    assert_eq!(
        teams.deleted.lock().expect("deleted").as_slice(),
        &[(imported, true)]
    );
    let published = notifier.published.lock().expect("published");
    assert_eq!(
        published[0].1.get_kw("deleted-teams"),
        Some(&Value::List(vec![Value::Uuid(imported)]))
    );
}

#[tokio::test]
async fn organization_deletion_skips_an_empty_summary() {
    let notifier = Arc::new(RecordingNotifier::default());
    let teams = Arc::new(LeaveTeams::default());
    let router = deletion_router(
        summary_with(Vec::new(), "Acme"),
        Arc::clone(&teams),
        Arc::clone(&notifier),
    );
    let response = send(
        &router,
        post_params("notify-organization-deletion", None, organization_params()),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(teams.prefixed.lock().expect("prefixed").is_empty());
    assert!(teams.deleted.lock().expect("deleted").is_empty());
    assert!(notifier.published.lock().expect("published").is_empty());
}

fn owned_summary(id: Uuid, name: &str, teams: Vec<OrganizationTeam>) -> OrganizationSummary {
    OrganizationSummary {
        id,
        name: name.to_owned(),
        owner_id: PROFILE,
        logo_id: None,
        avatar_bg_url: None,
        sso_active: false,
        teams,
    }
}

#[tokio::test]
async fn user_organization_deletion_runs_the_plan_for_every_owned_organization() {
    let keep = Uuid::from_u128(0x71);
    let drop = Uuid::from_u128(0x72);
    let first = Uuid::from_u128(0x73);
    let second = Uuid::from_u128(0x74);
    let notifier = Arc::new(RecordingNotifier::default());
    let teams = Arc::new(LeaveTeams {
        file_counts: HashMap::from([(keep, 1), (drop, 0)]),
        ..LeaveTeams::default()
    });
    let router = deletion_router(
        Arc::new(Client {
            owned: vec![
                owned_summary(first, "Acme", vec![organization_team(keep, true)]),
                owned_summary(second, "Beta", vec![organization_team(drop, true)]),
            ],
            ..Client::default()
        }),
        Arc::clone(&teams),
        Arc::clone(&notifier),
    );
    let response = send(
        &router,
        post_params(
            "notify-user-organizations-deletion",
            Some(PROFILE),
            Value::map([(Value::kw("profile-id"), Value::Uuid(PROFILE))]),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        teams.prefixed.lock().expect("prefixed").as_slice(),
        &[(keep, "[Acme] ".to_owned())]
    );
    assert_eq!(
        teams.deleted.lock().expect("deleted").as_slice(),
        &[(drop, true)]
    );
    let published = notifier.published.lock().expect("published");
    assert_eq!(published.len(), 2);
    assert_eq!(published[0].0, first);
    assert_eq!(published[1].0, second);
}

#[tokio::test]
async fn user_organization_deletion_requires_a_session() {
    let notifier = Arc::new(RecordingNotifier::default());
    let router = deletion_router(
        Arc::new(Client::default()),
        Arc::new(LeaveTeams::default()),
        Arc::clone(&notifier),
    );
    let response = send(
        &router,
        post_params(
            "notify-user-organizations-deletion",
            None,
            Value::map([(Value::kw("profile-id"), Value::Uuid(PROFILE))]),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(notifier.published.lock().expect("published").is_empty());
}

#[tokio::test]
async fn user_organization_deletion_accepts_an_empty_owned_list() {
    let notifier = Arc::new(RecordingNotifier::default());
    let router = deletion_router(
        Arc::new(Client::default()),
        Arc::new(LeaveTeams::default()),
        Arc::clone(&notifier),
    );
    let response = send(
        &router,
        post_params(
            "notify-user-organizations-deletion",
            Some(PROFILE),
            Value::map([(Value::kw("profile-id"), Value::Uuid(PROFILE))]),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(notifier.published.lock().expect("published").is_empty());
}

#[derive(Default)]
struct DetailStore {
    rows: Vec<TeamDetailRow>,
    asked: Mutex<Vec<Uuid>>,
}

#[async_trait::async_trait]
impl NitrateTeamDetailStore for DetailStore {
    async fn teams_detail(&self, team_ids: &[Uuid]) -> Result<Vec<TeamDetailRow>, Cause> {
        self.asked
            .lock()
            .expect("asked")
            .extend_from_slice(team_ids);
        Ok(self.rows.clone())
    }
}

fn detail_router(client: Arc<Client>, store: Arc<DetailStore>) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        true,
        Some(client as Arc<dyn NitrateClient>),
        Arc::new(Profiles::default()),
        Arc::new(LeaveTeams::default()),
        "http://penpot.example",
        "test:default",
        std::time::Duration::ZERO,
    )
    .with_team_details(store)
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn detail_row(id: Uuid, photo_id: Option<Uuid>) -> TeamDetailRow {
    TeamDetailRow {
        id,
        name: "Design".to_owned(),
        photo_id,
        created_at_ms: 1_796_083_200_000,
        last_activity_at_ms: Some(1_796_169_600_000),
        owner_profile_id: Some(Uuid::from_u128(0x41)),
        owner_name: Some("Owner".to_owned()),
        owner_photo_id: Some(Uuid::from_u128(0x42)),
        num_projects: 3,
        num_files: 9,
        num_members: 4,
    }
}

#[tokio::test]
async fn teams_detail_returns_owner_counts_and_photo_urls() {
    let team = Uuid::from_u128(0x43);
    let photo = Uuid::from_u128(0x44);
    let store = Arc::new(DetailStore {
        rows: vec![
            detail_row(team, Some(photo)),
            detail_row(Uuid::from_u128(0x45), None),
        ],
        ..DetailStore::default()
    });
    let router = detail_router(summary_client(), Arc::clone(&store));
    let response = send(
        &router,
        post_params("get-teams-detail", Some(PROFILE), organization_params()),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    let rows = data.items().expect("team rows");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get_kw("id"), Some(&Value::Uuid(team)));
    assert_eq!(
        rows[0].get_kw("created-at"),
        Some(&Value::Instant(1_796_083_200_000))
    );
    assert_eq!(
        rows[0].get_kw("last-activity-at"),
        Some(&Value::Instant(1_796_169_600_000))
    );
    assert_eq!(rows[0].get_kw("num-files"), Some(&Value::Integer(9)));
    assert_eq!(
        rows[0].get_kw("owner-photo-url").and_then(Value::as_str),
        Some("http://penpot.example/assets/by-id/00000000-0000-0000-0000-000000000042")
    );
    assert_eq!(
        rows[0].get_kw("photo-url").and_then(Value::as_str),
        Some(format!("http://penpot.example/assets/by-id/{photo}").as_str())
    );
    assert!(rows[1].get_kw("photo-url").is_none());
    assert_eq!(store.asked.lock().expect("asked").len(), 5);
}

#[tokio::test]
async fn teams_detail_answers_empty_without_nitrate_teams() {
    let store = Arc::new(DetailStore::default());
    let router = detail_router(
        Arc::new(Client {
            summary: None,
            ..Client::default()
        }),
        Arc::clone(&store),
    );
    let response = send(
        &router,
        post_params("get-teams-detail", Some(PROFILE), organization_params()),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    assert!(body(response).await.items().expect("team rows").is_empty());
    assert!(store.asked.lock().expect("asked").is_empty());
}

#[tokio::test]
async fn teams_detail_requires_a_session() {
    let router = detail_router(summary_client(), Arc::new(DetailStore::default()));
    let response = send(
        &router,
        post_params("get-teams-detail", None, organization_params()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

struct MovingTeams {
    flags: Option<RoleFlags>,
    is_default: Option<bool>,
}

#[async_trait::async_trait]
impl NitrateTeamStore for MovingTeams {
    async fn team_permissions(
        &self,
        _profile_id: Uuid,
        _team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        Ok(self.flags)
    }

    async fn team_member_ids(&self, _team_id: Uuid) -> Result<Vec<Uuid>, Cause> {
        Ok(Vec::new())
    }

    async fn team_invitation_emails(&self, _team_id: Uuid) -> Result<Vec<String>, Cause> {
        Ok(Vec::new())
    }

    async fn organization_teams_for_profile(
        &self,
        _profile_id: Uuid,
        _team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamRow>, Cause> {
        Ok(Vec::new())
    }

    async fn team_file_counts(&self, _team_ids: &[Uuid]) -> Result<HashMap<Uuid, i64>, Cause> {
        Ok(HashMap::new())
    }

    async fn team_member_rows(
        &self,
        _team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamMemberRow>, Cause> {
        Ok(Vec::new())
    }

    async fn team_is_default(&self, _team_id: Uuid) -> Result<Option<bool>, Cause> {
        Ok(self.is_default)
    }

    async fn leave_team(
        &self,
        _team_id: Uuid,
        _profile_id: Uuid,
        _reassign_to: Option<Uuid>,
    ) -> Result<(), Cause> {
        Ok(())
    }

    async fn delete_team(
        &self,
        _team_id: Uuid,
        _allow_default: bool,
        _deleted_at_ms: i64,
        _now_ms: i64,
        _queue: &str,
    ) -> Result<(), Cause> {
        Ok(())
    }

    async fn prefix_team_name_and_unset_default(
        &self,
        _team_id: Uuid,
        _prefix: &str,
    ) -> Result<(), Cause> {
        Ok(())
    }
}

fn owner_flags() -> RoleFlags {
    RoleFlags {
        is_owner: true,
        is_admin: true,
        can_edit: true,
    }
}

fn move_params() -> Value {
    Value::map([
        (Value::kw("team-id"), Value::Uuid(TEAM)),
        (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
        (Value::kw("organization-name"), Value::str("Acme")),
    ])
}

fn move_permissions(value: Option<&str>) -> OrganizationPermissions {
    let mut permissions = HashMap::new();
    if let Some(value) = value {
        permissions.insert("move-teams".to_owned(), value.to_owned());
    }
    OrganizationPermissions {
        organization_id: ORGANIZATION,
        owner_id: Uuid::from_u128(1),
        permissions,
    }
}

fn moving_app(flags: Option<RoleFlags>, is_default: Option<bool>, client: Arc<Client>) -> Router {
    app_full(
        true,
        Some(client),
        Arc::new(Profiles::default()),
        Arc::new(MovingTeams { flags, is_default }),
    )
}

#[tokio::test]
async fn remove_team_from_organization_calls_nitrate() {
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        permissions: Some(move_permissions(None)),
        ..Client::default()
    });
    let router = moving_app(Some(owner_flags()), Some(false), Arc::clone(&client));
    let response = send(
        &router,
        post_params(
            "remove-team-from-organization",
            Some(PROFILE),
            move_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        client.removed_teams.lock().expect("removed").as_slice(),
        &[(ORGANIZATION, TEAM)]
    );
}

#[tokio::test]
async fn remove_team_from_organization_requires_the_owner() {
    let client = Arc::new(Client::default());
    let router = moving_app(Some(admin_flags()), Some(false), client);
    let response = send(
        &router,
        post_params(
            "remove-team-from-organization",
            Some(PROFILE),
            move_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("insufficient-permissions")
    );
}

#[tokio::test]
async fn remove_team_from_organization_rejects_the_default_team() {
    let client = Arc::new(Client::default());
    let router = moving_app(Some(owner_flags()), Some(true), client);
    let response = send(
        &router,
        post_params(
            "remove-team-from-organization",
            Some(PROFILE),
            move_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("cant-move-default-team")
    );
}

#[tokio::test]
async fn remove_team_from_organization_requires_membership() {
    let client = Arc::new(Client {
        membership: Some(membership(false)),
        permissions: Some(move_permissions(None)),
        ..Client::default()
    });
    let router = moving_app(Some(owner_flags()), Some(false), client);
    let response = send(
        &router,
        post_params(
            "remove-team-from-organization",
            Some(PROFILE),
            move_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("user-doesnt-belong-organization")
    );
}

#[tokio::test]
async fn remove_team_from_organization_needs_readable_permissions() {
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        permissions: None,
        ..Client::default()
    });
    let router = moving_app(Some(owner_flags()), Some(false), client);
    let response = send(
        &router,
        post_params(
            "remove-team-from-organization",
            Some(PROFILE),
            move_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("not-allowed")
    );
}

#[tokio::test]
async fn remove_team_from_organization_honors_the_move_policy() {
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        permissions: Some(move_permissions(Some("never"))),
        ..Client::default()
    });
    let router = moving_app(Some(owner_flags()), Some(false), Arc::clone(&client));
    let response = send(
        &router,
        post_params(
            "remove-team-from-organization",
            Some(PROFILE),
            move_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("not-allowed")
    );
    assert!(client.removed_teams.lock().expect("removed").is_empty());
}

#[tokio::test]
async fn remove_team_from_organization_is_unavailable_when_the_flag_is_off() {
    let router = app_full(
        false,
        None,
        Arc::new(Profiles::default()),
        Arc::new(MovingTeams {
            flags: Some(owner_flags()),
            is_default: Some(false),
        }),
    );
    let response = send(
        &router,
        post_params(
            "remove-team-from-organization",
            Some(PROFILE),
            move_params(),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("organization-does-not-exist")
    );
}

fn leave_action_params(
    teams_to_delete: Vec<Uuid>,
    teams_to_leave: Vec<(Uuid, Option<Uuid>)>,
) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(ORGANIZATION)),
        (Value::kw("name"), Value::str("Acme Org!")),
        (Value::kw("default-team-id"), Value::Uuid(DEFAULT_TEAM)),
        (
            Value::kw("teams-to-delete"),
            Value::Array(teams_to_delete.into_iter().map(Value::Uuid).collect()),
        ),
        (
            Value::kw("teams-to-leave"),
            Value::Array(
                teams_to_leave
                    .into_iter()
                    .map(|(id, reassign_to)| {
                        let mut entries = vec![(Value::kw("id"), Value::Uuid(id))];
                        if let Some(target) = reassign_to {
                            entries.push((Value::kw("reassign-to"), Value::Uuid(target)));
                        }
                        Value::map(entries)
                    })
                    .collect(),
            ),
        ),
    ])
}

fn leave_action_store(
    rows: Vec<NitrateTeamRow>,
    file_counts: HashMap<Uuid, i64>,
) -> Arc<LeaveTeams> {
    Arc::new(LeaveTeams {
        rows,
        file_counts,
        ..LeaveTeams::default()
    })
}

fn leave_action_router(client: Arc<Client>, teams: Arc<LeaveTeams>) -> Router {
    app_full(true, Some(client), Arc::new(Profiles::default()), teams)
}

#[tokio::test]
async fn leave_organization_deletes_leaves_and_removes_the_profile() {
    let client = leave_client(None);
    let mut rows = leave_rows();
    rows[2].member_ids = vec![Uuid::from_u128(0x11)];
    let teams = leave_action_store(rows, HashMap::new());
    let router = leave_action_router(Arc::clone(&client), Arc::clone(&teams));
    let response = send(
        &router,
        post_params(
            "leave-organization",
            Some(PROFILE),
            leave_action_params(
                vec![SOLO_TEAM],
                vec![
                    (SHARED_TEAM, Some(Uuid::from_u128(0x11))),
                    (EXIT_TEAM, None),
                ],
            ),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        teams.deleted.lock().expect("deleted").clone(),
        vec![(SOLO_TEAM, false), (DEFAULT_TEAM, true)]
    );
    assert!(teams.prefixed.lock().expect("prefixed").is_empty());
    assert_eq!(
        teams.left.lock().expect("left").clone(),
        vec![
            (SHARED_TEAM, Some(Uuid::from_u128(0x11))),
            (EXIT_TEAM, None),
        ]
    );
    assert_eq!(
        client
            .deleted_teams
            .lock()
            .expect("nitrate deleted")
            .clone(),
        vec![SOLO_TEAM, DEFAULT_TEAM]
    );
    assert!(client
        .removed_teams
        .lock()
        .expect("nitrate removed")
        .is_empty());
    assert_eq!(
        client
            .removed_profiles
            .lock()
            .expect("nitrate profiles")
            .clone(),
        vec![(
            PROFILE,
            ORGANIZATION,
            Some(PROFILE),
            Some("organization-member".to_owned()),
        )]
    );
}

#[tokio::test]
async fn leave_organization_keeps_a_default_team_with_files() {
    let client = leave_client(None);
    let mut rows = leave_rows();
    rows.retain(|row| row.id != SOLO_TEAM);
    if let Some(row) = rows.iter_mut().find(|row| row.id == SHARED_TEAM) {
        row.member_ids = vec![Uuid::from_u128(0x11)];
    }
    let teams = leave_action_store(rows, HashMap::from([(DEFAULT_TEAM, 1)]));
    let router = leave_action_router(Arc::clone(&client), Arc::clone(&teams));
    let response = send(
        &router,
        post_params(
            "leave-organization",
            Some(PROFILE),
            leave_action_params(
                Vec::new(),
                vec![
                    (SHARED_TEAM, Some(Uuid::from_u128(0x11))),
                    (EXIT_TEAM, None),
                ],
            ),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        teams.prefixed.lock().expect("prefixed").clone(),
        vec![(DEFAULT_TEAM, "[Acme Org] ".to_owned())]
    );
    assert!(teams.deleted.lock().expect("deleted").is_empty());
    assert!(client
        .deleted_teams
        .lock()
        .expect("nitrate deleted")
        .is_empty());
}

#[tokio::test]
async fn leave_organization_detaches_a_kept_team() {
    let client = leave_client(None);
    let mut rows = leave_rows();
    rows[2].member_ids = vec![Uuid::from_u128(0x11)];
    let teams = leave_action_store(rows, HashMap::from([(SOLO_TEAM, 2)]));
    let router = leave_action_router(Arc::clone(&client), Arc::clone(&teams));
    let response = send(
        &router,
        post_params(
            "leave-organization",
            Some(PROFILE),
            leave_action_params(
                vec![SOLO_TEAM],
                vec![
                    (SHARED_TEAM, Some(Uuid::from_u128(0x11))),
                    (EXIT_TEAM, None),
                ],
            ),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        client
            .removed_teams
            .lock()
            .expect("nitrate removed")
            .clone(),
        vec![(ORGANIZATION, SOLO_TEAM)]
    );
    assert_eq!(
        teams.deleted.lock().expect("deleted").clone(),
        vec![(DEFAULT_TEAM, true)]
    );
}

#[tokio::test]
async fn leave_organization_rejects_the_organization_owner() {
    let mut summary = leave_summary();
    summary.owner_id = PROFILE;
    let client = Arc::new(Client {
        membership: Some(membership(true)),
        summary: Some(summary),
        ..Client::default()
    });
    let mut rows = leave_rows();
    rows[2].member_ids = vec![Uuid::from_u128(0x11)];
    let teams = leave_action_store(rows, HashMap::new());
    let router = leave_action_router(Arc::clone(&client), Arc::clone(&teams));
    let response = send(
        &router,
        post_params(
            "leave-organization",
            Some(PROFILE),
            leave_action_params(
                vec![SOLO_TEAM],
                vec![
                    (SHARED_TEAM, Some(Uuid::from_u128(0x11))),
                    (EXIT_TEAM, None),
                ],
            ),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("organization-owner-cannot-leave")
    );
    assert!(teams.deleted.lock().expect("deleted").is_empty());
}

#[tokio::test]
async fn leave_organization_rejects_a_mismatched_delete_set() {
    let client = leave_client(None);
    let mut rows = leave_rows();
    rows[2].member_ids = vec![Uuid::from_u128(0x11)];
    let teams = leave_action_store(rows, HashMap::new());
    let router = leave_action_router(Arc::clone(&client), Arc::clone(&teams));
    let response = send(
        &router,
        post_params(
            "leave-organization",
            Some(PROFILE),
            leave_action_params(
                Vec::new(),
                vec![
                    (SHARED_TEAM, Some(Uuid::from_u128(0x11))),
                    (EXIT_TEAM, None),
                ],
            ),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("not-valid-teams")
    );
    assert!(teams.left.lock().expect("left").is_empty());
}

#[tokio::test]
async fn leave_organization_rejects_a_bad_reassignment() {
    let client = leave_client(None);
    let mut rows = leave_rows();
    rows[2].member_ids = vec![Uuid::from_u128(0x11)];
    let teams = leave_action_store(rows, HashMap::new());
    let router = leave_action_router(Arc::clone(&client), Arc::clone(&teams));
    let response = send(
        &router,
        post_params(
            "leave-organization",
            Some(PROFILE),
            leave_action_params(
                vec![SOLO_TEAM],
                vec![(SHARED_TEAM, Some(PROFILE)), (EXIT_TEAM, None)],
            ),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("not-valid-teams")
    );
}

#[tokio::test]
async fn leave_organization_is_not_valid_when_the_flag_is_off() {
    let router = app(false, None);
    let response = send(
        &router,
        post_params(
            "leave-organization",
            Some(PROFILE),
            leave_action_params(vec![SOLO_TEAM], vec![(EXIT_TEAM, None)]),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("not-valid-teams")
    );
}

const SSO_ORG: Uuid = Uuid::from_u128(0x50);
const SSO_TEAM: Uuid = Uuid::from_u128(0x51);
const AUTH_SESSION: Uuid = Uuid::from_u128(0x52);
const SSO_URL: &str = "https://penpot.example/#/workspace";

fn active_sso() -> OrganizationSso {
    OrganizationSso {
        organization_id: SSO_ORG,
        active: true,
        provider: Some("okta".to_owned()),
        client_id: Some("client-123".to_owned()),
        client_secret: Some("secret".to_owned()),
        issuer: Some("https://idp.example".to_owned()),
    }
}

fn satisfied() -> Value {
    Value::map([
        (Value::kw("authorized"), Value::Bool(true)),
        (Value::kw("reason"), Value::kw("sso-satisfied")),
    ])
}

fn no_team_access() -> Value {
    Value::map([
        (Value::kw("authorized"), Value::Bool(true)),
        (Value::kw("reason"), Value::kw("no-team-access")),
    ])
}

#[derive(Default)]
struct SsoSessions {
    expiries: HashMap<Uuid, i64>,
    calls: Mutex<Vec<Uuid>>,
    cleared: Mutex<Vec<Uuid>>,
}

#[async_trait::async_trait]
impl SsoSessionStore for SsoSessions {
    async fn sso_expiries(&self, session_id: Uuid) -> Result<HashMap<Uuid, i64>, Cause> {
        self.calls.lock().expect("sso calls").push(session_id);
        Ok(self.expiries.clone())
    }

    async fn clear_organization_sso_sessions(&self, organization_id: Uuid) -> Result<(), Cause> {
        self.cleared
            .lock()
            .expect("cleared sessions")
            .push(organization_id);
        Ok(())
    }
}

struct Discovery {
    answer: Result<String, Cause>,
    calls: Mutex<Vec<String>>,
    sso_valid: bool,
}

impl Discovery {
    fn answering(endpoint: &str) -> Arc<Self> {
        Arc::new(Self {
            answer: Ok(endpoint.to_owned()),
            calls: Mutex::new(Vec::new()),
            sso_valid: false,
        })
    }

    fn failing(error: Cause) -> Arc<Self> {
        Arc::new(Self {
            answer: Err(error),
            calls: Mutex::new(Vec::new()),
            sso_valid: false,
        })
    }

    fn validating() -> Arc<Self> {
        Arc::new(Self {
            answer: Ok("https://idp.example/auth".to_owned()),
            calls: Mutex::new(Vec::new()),
            sso_valid: true,
        })
    }
}

#[async_trait::async_trait]
impl OidcDiscovery for Discovery {
    async fn authorization_endpoint(&self, issuer: &str) -> Result<String, Cause> {
        self.calls
            .lock()
            .expect("discovery calls")
            .push(issuer.to_owned());
        self.answer.clone()
    }

    async fn validate_organization_sso(
        &self,
        sso: &OrganizationSso,
        _public_uri: &str,
    ) -> Result<bool, Cause> {
        self.calls
            .lock()
            .expect("discovery calls")
            .push(sso.issuer.clone().unwrap_or_default());
        Ok(self.sso_valid)
    }
}

fn sso_router(
    enabled: bool,
    client: Arc<Client>,
    teams: Arc<dyn NitrateTeamStore>,
    sessions: Arc<SsoSessions>,
    oidc: Arc<Discovery>,
) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        enabled,
        Some(client as Arc<dyn NitrateClient>),
        Arc::new(Profiles {
            email: Some("user@example.com".to_owned()),
            ids: Vec::new(),
        }),
        teams,
        "http://penpot.test/",
        "test:default",
        std::time::Duration::ZERO,
    )
    .with_sso(
        sessions,
        oidc,
        Token::new(STATE_SECRET).expect("state token"),
    )
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn sso_params(team: Option<Uuid>, organization: Option<Uuid>, url: &str) -> Value {
    let mut entries = vec![(Value::kw("url"), Value::str(url.to_owned()))];
    if let Some(team) = team {
        entries.push((Value::kw("team-id"), Value::Uuid(team)));
    }
    if let Some(organization) = organization {
        entries.push((Value::kw("organization-id"), Value::Uuid(organization)));
    }
    Value::map(entries)
}

fn post_sso(profile: Option<Uuid>, session: Option<Uuid>, params: Value) -> Request<Body> {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri("/api/main/methods/check-nitrate-sso")
        .header(header::CONTENT_TYPE, "application/transit+json");
    if let Some(profile) = profile {
        request = request.header("x-test-profile", profile.to_string());
    }
    if let Some(session) = session {
        request = request.header("x-test-auth-session", session.to_string());
    }
    request
        .body(Body::from(transit::encode(&params)))
        .expect("request")
}

#[tokio::test]
async fn check_sso_is_satisfied_when_the_flag_is_off() {
    let client = Arc::new(Client::default());
    let router = sso_router(
        false,
        Arc::clone(&client),
        Arc::new(Teams::default()),
        Arc::new(SsoSessions::default()),
        Discovery::answering("https://idp.example/authorize"),
    );
    let response = send(
        &router,
        post_sso(
            Some(PROFILE),
            None,
            sso_params(None, Some(SSO_ORG), SSO_URL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, satisfied());
    assert!(client.sso_org_calls.lock().expect("calls").is_empty());
}

#[tokio::test]
async fn check_sso_requires_a_session() {
    let router = sso_router(
        true,
        Arc::new(Client::default()),
        Arc::new(Teams::default()),
        Arc::new(SsoSessions::default()),
        Discovery::answering("https://idp.example/authorize"),
    );
    let response = send(
        &router,
        post_sso(None, None, sso_params(None, Some(SSO_ORG), SSO_URL)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn check_sso_needs_a_team_or_an_organization() {
    let router = sso_router(
        true,
        Arc::new(Client::default()),
        Arc::new(Teams::default()),
        Arc::new(SsoSessions::default()),
        Discovery::answering("https://idp.example/authorize"),
    );
    let response = send(
        &router,
        post_sso(Some(PROFILE), None, sso_params(None, None, SSO_URL)),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("params-validation")
    );
}

#[tokio::test]
async fn check_sso_skips_the_gate_without_team_access() {
    let client = Arc::new(Client {
        sso_by_team: Some(active_sso()),
        ..Client::default()
    });
    let router = sso_router(
        true,
        Arc::clone(&client),
        Arc::new(Teams::default()),
        Arc::new(SsoSessions::default()),
        Discovery::answering("https://idp.example/authorize"),
    );
    let response = send(
        &router,
        post_sso(
            Some(PROFILE),
            None,
            sso_params(Some(SSO_TEAM), None, SSO_URL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, no_team_access());
    assert!(client.sso_team_calls.lock().expect("calls").is_empty());
}

#[tokio::test]
async fn check_sso_is_satisfied_when_the_organization_has_no_active_sso() {
    for sso in [
        None,
        Some(OrganizationSso {
            active: false,
            ..active_sso()
        }),
    ] {
        let client = Arc::new(Client {
            sso: sso.clone(),
            ..Client::default()
        });
        let router = sso_router(
            true,
            Arc::clone(&client),
            Arc::new(Teams::default()),
            Arc::new(SsoSessions::default()),
            Discovery::answering("https://idp.example/authorize"),
        );
        let response = send(
            &router,
            post_sso(
                Some(PROFILE),
                None,
                sso_params(None, Some(SSO_ORG), SSO_URL),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body(response).await, satisfied());
        assert_eq!(
            client.sso_org_calls.lock().expect("calls").as_slice(),
            &[SSO_ORG]
        );
    }
}

#[tokio::test]
async fn check_sso_is_satisfied_by_a_live_session() {
    let sessions = Arc::new(SsoSessions {
        expiries: HashMap::from([(SSO_ORG, 4_000_000_000_000)]),
        ..SsoSessions::default()
    });
    let client = Arc::new(Client {
        sso: Some(active_sso()),
        ..Client::default()
    });
    let router = sso_router(
        true,
        Arc::clone(&client),
        Arc::new(Teams::default()),
        Arc::clone(&sessions),
        Discovery::answering("https://idp.example/authorize"),
    );
    let response = send(
        &router,
        post_sso(
            Some(PROFILE),
            Some(AUTH_SESSION),
            sso_params(None, Some(SSO_ORG), SSO_URL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, satisfied());
    assert_eq!(
        sessions.calls.lock().expect("calls").as_slice(),
        &[AUTH_SESSION]
    );
}

#[tokio::test]
async fn check_sso_without_an_issuer_returns_no_redirect() {
    let client = Arc::new(Client {
        sso: Some(OrganizationSso {
            issuer: None,
            ..active_sso()
        }),
        ..Client::default()
    });
    let router = sso_router(
        true,
        Arc::clone(&client),
        Arc::new(Teams::default()),
        Arc::new(SsoSessions::default()),
        Discovery::answering("https://idp.example/authorize"),
    );
    let response = send(
        &router,
        post_sso(
            Some(PROFILE),
            Some(AUTH_SESSION),
            sso_params(None, Some(SSO_ORG), SSO_URL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await,
        Value::map([
            (Value::kw("authorized"), Value::Bool(false)),
            (Value::kw("redirect-uri"), Value::Nil),
        ])
    );
}

#[tokio::test]
async fn check_sso_redirects_to_the_discovered_provider() {
    let discovery = Discovery::answering("https://idp.example/authorize");
    let client = Arc::new(Client {
        sso_by_team: Some(active_sso()),
        ..Client::default()
    });
    let router = sso_router(
        true,
        Arc::clone(&client),
        Arc::new(Teams {
            flags: Some(owner_flags()),
            ..Teams::default()
        }),
        Arc::new(SsoSessions::default()),
        Arc::clone(&discovery),
    );
    let response = send(
        &router,
        post_sso(
            Some(PROFILE),
            None,
            sso_params(Some(SSO_TEAM), None, SSO_URL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let data = body(response).await;
    assert_eq!(data.get_kw("authorized"), Some(&Value::Bool(false)));
    let redirect = data
        .get_kw("redirect-uri")
        .and_then(Value::as_str)
        .expect("redirect");
    let url = url::Url::parse(redirect).expect("redirect url");
    assert_eq!(url.origin().ascii_serialization(), "https://idp.example");
    assert_eq!(url.path(), "/authorize");
    let query = url.query_pairs().into_owned().collect::<HashMap<_, _>>();
    assert_eq!(
        query.get("client_id").map(String::as_str),
        Some("client-123")
    );
    assert_eq!(
        query.get("redirect_uri").map(String::as_str),
        Some("http://penpot.test/api/auth/oidc/callback")
    );
    assert_eq!(query.get("response_type").map(String::as_str), Some("code"));
    assert_eq!(
        discovery.calls.lock().expect("calls").as_slice(),
        &["https://idp.example".to_owned()]
    );

    let token = Token::new(STATE_SECRET)
        .expect("state token")
        .without_header();
    let state = token
        .decode_claims(query.get("state").expect("state"))
        .expect("claims");
    assert_eq!(state.get_kw("iss").and_then(Value::as_str), Some("oidc"));
    assert_eq!(
        state.get_kw("dest-url").and_then(Value::as_str),
        Some(SSO_URL)
    );
    assert_eq!(
        state.get_kw("organization-id").and_then(Value::as_uuid),
        Some(SSO_ORG)
    );
    assert_eq!(
        state.get_kw("issuer").and_then(Value::as_str),
        Some("https://idp.example")
    );
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_millis(),
    )
    .expect("clock fits i64");
    let exp = match state.get_kw("exp") {
        Some(Value::Instant(exp)) => *exp,
        other => panic!("unexpected exp {other:?}"),
    };
    assert!(
        (now + 4 * 60 * 60 * 1000 - 120_000..=now + 4 * 60 * 60 * 1000 + 120_000).contains(&exp),
        "exp {exp} is not four hours from {now}"
    );
}

#[tokio::test]
async fn check_sso_surfaces_a_broken_provider_config() {
    let router = sso_router(
        true,
        Arc::new(Client {
            sso: Some(active_sso()),
            ..Client::default()
        }),
        Arc::new(Teams::default()),
        Arc::new(SsoSessions::default()),
        Discovery::failing(Cause::error(Value::map([
            (Value::kw("type"), Value::kw("validation")),
            (Value::kw("code"), Value::kw("invalid-sso-config")),
            (
                Value::kw("discover-uri"),
                Value::str("https://idp.example/.well-known/openid-configuration"),
            ),
        ]))),
    );
    let response = send(
        &router,
        post_sso(
            Some(PROFILE),
            None,
            sso_params(None, Some(SSO_ORG), SSO_URL),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("invalid-sso-config")
    );
}

const ORG_TARGET: Uuid = Uuid::from_u128(0x60);
const ORG_SOURCE: Uuid = Uuid::from_u128(0x61);
const MOVED_TEAM: Uuid = Uuid::from_u128(0x62);
const JOINING_MEMBER: Uuid = Uuid::from_u128(0x63);
const NEW_DEFAULT_TEAM: Uuid = Uuid::from_u128(0x64);

/// [`Teams`] with a fixed `is-default` answer.
struct DefaultTeams {
    inner: Teams,
}

#[async_trait::async_trait]
impl NitrateTeamStore for DefaultTeams {
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause> {
        self.inner.team_permissions(profile_id, team_id).await
    }

    async fn team_member_ids(&self, team_id: Uuid) -> Result<Vec<Uuid>, Cause> {
        self.inner.team_member_ids(team_id).await
    }

    async fn team_invitation_emails(&self, team_id: Uuid) -> Result<Vec<String>, Cause> {
        self.inner.team_invitation_emails(team_id).await
    }

    async fn organization_teams_for_profile(
        &self,
        profile_id: Uuid,
        team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamRow>, Cause> {
        self.inner
            .organization_teams_for_profile(profile_id, team_ids)
            .await
    }

    async fn team_file_counts(&self, team_ids: &[Uuid]) -> Result<HashMap<Uuid, i64>, Cause> {
        self.inner.team_file_counts(team_ids).await
    }

    async fn team_member_rows(
        &self,
        team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamMemberRow>, Cause> {
        self.inner.team_member_rows(team_ids).await
    }

    async fn team_is_default(&self, _team_id: Uuid) -> Result<Option<bool>, Cause> {
        Ok(Some(true))
    }

    async fn leave_team(
        &self,
        team_id: Uuid,
        profile_id: Uuid,
        reassign_to: Option<Uuid>,
    ) -> Result<(), Cause> {
        self.inner
            .leave_team(team_id, profile_id, reassign_to)
            .await
    }

    async fn delete_team(
        &self,
        team_id: Uuid,
        allow_default: bool,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause> {
        self.inner
            .delete_team(team_id, allow_default, deleted_at_ms, now_ms, queue)
            .await
    }

    async fn prefix_team_name_and_unset_default(
        &self,
        team_id: Uuid,
        prefix: &str,
    ) -> Result<(), Cause> {
        self.inner
            .prefix_team_name_and_unset_default(team_id, prefix)
            .await
    }
}

#[derive(Default)]
struct OrganizationWrites {
    created: Mutex<Vec<(Uuid, Vec<String>)>>,
    deleted_invitations: Mutex<Vec<(Uuid, Vec<String>)>>,
}

#[async_trait::async_trait]
impl NitrateOrganizationStore for OrganizationWrites {
    async fn create_default_team(
        &self,
        profile_id: Uuid,
        features: &[String],
        _now_ms: i64,
    ) -> Result<Uuid, Cause> {
        self.created
            .lock()
            .expect("created teams")
            .push((profile_id, features.to_vec()));
        Ok(NEW_DEFAULT_TEAM)
    }

    async fn delete_team_external_invitations(
        &self,
        team_id: Uuid,
        emails: &[String],
    ) -> Result<(), Cause> {
        self.deleted_invitations
            .lock()
            .expect("deleted invitations")
            .push((team_id, emails.to_vec()));
        Ok(())
    }
}

fn organization_membership(is_member: bool) -> OrganizationMembership {
    OrganizationMembership {
        is_member,
        organization_id: Some(ORG_TARGET),
        created_at: None,
    }
}

fn organization_permissions(
    owner_id: Uuid,
    permissions: &[(&str, &str)],
) -> OrganizationPermissions {
    OrganizationPermissions {
        organization_id: ORG_TARGET,
        owner_id,
        permissions: permissions
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    }
}

fn add_team_params() -> Value {
    Value::map([
        (Value::kw("team-id"), Value::Uuid(MOVED_TEAM)),
        (Value::kw("organization-id"), Value::Uuid(ORG_TARGET)),
    ])
}

fn add_team_router(
    enabled: bool,
    client: Arc<Client>,
    teams: Arc<dyn NitrateTeamStore>,
    profiles: Arc<Profiles>,
    writes: Arc<OrganizationWrites>,
) -> Router {
    add_team_router_quoted(enabled, client, teams, profiles, writes, None)
}

fn add_team_router_quoted(
    enabled: bool,
    client: Arc<Client>,
    teams: Arc<dyn NitrateTeamStore>,
    profiles: Arc<Profiles>,
    writes: Arc<OrganizationWrites>,
    quotes: Option<Arc<QuoteChecker>>,
) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        enabled,
        Some(client as Arc<dyn NitrateClient>),
        profiles,
        teams,
        "http://penpot.test/",
        "test:default",
        std::time::Duration::ZERO,
    )
    .with_organizations(writes, vec!["components/v2".to_owned()])
    .with_quotes(quotes)
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn joining_client(permissions: OrganizationPermissions) -> Arc<Client> {
    joining_client_with_members(permissions, Vec::new())
}

fn joining_client_with_members(
    permissions: OrganizationPermissions,
    memberships_by_profile: Vec<(Uuid, OrganizationMembership)>,
) -> Arc<Client> {
    Arc::new(Client {
        membership: Some(organization_membership(true)),
        members: Some(vec![PROFILE]),
        permissions: Some(permissions),
        memberships_by_profile,
        ..Client::default()
    })
}

fn owner_team_store() -> Arc<dyn NitrateTeamStore> {
    Arc::new(Teams {
        flags: Some(owner_flags()),
        member_ids: vec![PROFILE, JOINING_MEMBER],
    })
}

#[tokio::test]
async fn add_team_attaches_it_and_prepares_new_members() {
    let client = joining_client_with_members(
        organization_permissions(
            PROFILE,
            &[
                ("create-teams", "any"),
                ("move-teams", "always"),
                ("new-team-members", "members"),
            ],
        ),
        vec![(JOINING_MEMBER, organization_membership(false))],
    );
    let writes = Arc::new(OrganizationWrites::default());
    let router = add_team_router(
        true,
        Arc::clone(&client),
        owner_team_store(),
        Arc::new(Profiles::default()),
        Arc::clone(&writes),
    );
    let response = send(
        &router,
        post_params("add-team-to-organization", Some(PROFILE), add_team_params()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    assert_eq!(
        writes.created.lock().expect("created").as_slice(),
        &[(JOINING_MEMBER, vec!["components/v2".to_owned()])]
    );
    assert_eq!(
        client.add_profile_calls.lock().expect("added").as_slice(),
        &[(JOINING_MEMBER, ORG_TARGET, NEW_DEFAULT_TEAM)]
    );
    assert_eq!(
        client.set_team_calls.lock().expect("moved").as_slice(),
        &[(ORG_TARGET, MOVED_TEAM)]
    );
    assert!(writes
        .deleted_invitations
        .lock()
        .expect("deleted")
        .is_empty());
}

#[derive(Default)]
struct QuotaRows {
    limits: BTreeMap<QuoteTarget, i64>,
    usage: BTreeMap<QuoteTarget, i64>,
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
        Ok(self.usage.get(&target).copied().unwrap_or(0))
    }
}

#[tokio::test]
async fn add_team_checks_the_default_team_quote() {
    let client = joining_client_with_members(
        organization_permissions(
            PROFILE,
            &[
                ("create-teams", "any"),
                ("move-teams", "always"),
                ("new-team-members", "members"),
            ],
        ),
        vec![(JOINING_MEMBER, organization_membership(false))],
    );
    let writes = Arc::new(OrganizationWrites::default());
    let quotes = Arc::new(QuoteChecker::new(Arc::new(QuotaRows {
        limits: BTreeMap::from([(QuoteTarget::TeamsPerProfile, 1)]),
        usage: BTreeMap::from([(QuoteTarget::TeamsPerProfile, 1)]),
    })));
    let router = add_team_router_quoted(
        true,
        Arc::clone(&client),
        owner_team_store(),
        Arc::new(Profiles::default()),
        Arc::clone(&writes),
        Some(quotes),
    );
    let response = send(
        &router,
        post_params("add-team-to-organization", Some(PROFILE), add_team_params()),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let error = body(response).await;
    assert_eq!(
        error.get_kw("code").and_then(Value::as_keyword),
        Some("max-quote-reached")
    );
    assert_eq!(
        error.get_kw("target").and_then(Value::as_str),
        Some("teams-per-profile")
    );
    assert!(writes.created.lock().expect("created").is_empty());
    assert!(client.add_profile_calls.lock().expect("added").is_empty());
}

#[tokio::test]
async fn add_team_deletes_pending_external_invitations() {
    let client = joining_client(organization_permissions(
        PROFILE,
        &[("create-teams", "any"), ("new-team-members", "members")],
    ));
    let teams = Arc::new(InvitingTeams {
        inner: Teams {
            flags: Some(owner_flags()),
            member_ids: vec![PROFILE],
        },
        emails: vec!["external@example.com".to_owned()],
    });
    let writes = Arc::new(OrganizationWrites::default());
    let router = add_team_router(
        true,
        Arc::clone(&client),
        teams,
        Arc::new(Profiles::default()),
        Arc::clone(&writes),
    );
    let response = send(
        &router,
        post_params("add-team-to-organization", Some(PROFILE), add_team_params()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        writes
            .deleted_invitations
            .lock()
            .expect("deleted")
            .as_slice(),
        &[(MOVED_TEAM, vec!["external@example.com".to_owned()])]
    );
}

#[tokio::test]
async fn add_team_keeps_invitations_when_anybody_can_join() {
    let client = joining_client(organization_permissions(
        PROFILE,
        &[("create-teams", "any"), ("new-team-members", "anyone")],
    ));
    let teams = Arc::new(InvitingTeams {
        inner: Teams {
            flags: Some(owner_flags()),
            member_ids: vec![PROFILE],
        },
        emails: vec!["external@example.com".to_owned()],
    });
    let writes = Arc::new(OrganizationWrites::default());
    let router = add_team_router(
        true,
        Arc::clone(&client),
        teams,
        Arc::new(Profiles::default()),
        Arc::clone(&writes),
    );
    let response = send(
        &router,
        post_params("add-team-to-organization", Some(PROFILE), add_team_params()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(writes
        .deleted_invitations
        .lock()
        .expect("deleted")
        .is_empty());
}

#[tokio::test]
async fn add_team_requires_the_owner() {
    let client = Arc::new(Client::default());
    let writes = Arc::new(OrganizationWrites::default());
    let router = add_team_router(
        true,
        Arc::clone(&client),
        Arc::new(Teams::default()),
        Arc::new(Profiles::default()),
        Arc::clone(&writes),
    );
    let response = send(
        &router,
        post_params("add-team-to-organization", Some(PROFILE), add_team_params()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("insufficient-permissions")
    );
    assert!(client.set_team_calls.lock().expect("moved").is_empty());
}

#[derive(Default)]
struct OrgInviteStore {
    inviter: Option<InviterProfile>,
    invitee: Option<InviteeProfile>,
    reports: Option<EmailReports>,
    creator: Option<Uuid>,
    stored: Mutex<Vec<NewOrganizationInvitation>>,
    queues: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl NitrateOrganizationInviteStore for OrgInviteStore {
    async fn inviter(&self, _profile_id: Uuid) -> Result<Option<InviterProfile>, Cause> {
        Ok(self.inviter.clone())
    }

    async fn profile_by_email(&self, _email: &str) -> Result<Option<InviteeProfile>, Cause> {
        Ok(self.invitee.clone())
    }

    async fn email_reports(&self, _email: &str) -> Result<EmailReports, Cause> {
        Ok(self.reports.unwrap_or(EmailReports {
            bounce: false,
            complaint: false,
        }))
    }

    async fn invitation_creator(
        &self,
        _organization_id: Uuid,
        _email: &str,
    ) -> Result<Option<Uuid>, Cause> {
        Ok(self.creator)
    }

    async fn upsert_organization_invitation(
        &self,
        invitation: NewOrganizationInvitation,
        queue: &str,
    ) -> Result<StoredOrganizationInvitation, Cause> {
        self.stored.lock().expect("stored").push(invitation);
        self.queues.lock().expect("queue").push(queue.to_owned());
        Ok(StoredOrganizationInvitation { recent: false })
    }
}

fn organization_invite_router(client: Arc<Client>, store: Arc<OrgInviteStore>) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        true,
        Some(client as Arc<dyn NitrateClient>),
        Arc::new(Profiles::default()),
        Arc::new(LeaveTeams::default()),
        "http://penpot.example",
        "test:default",
        std::time::Duration::ZERO,
    )
    .with_organization_invites(store, Token::new(STATE_SECRET).expect("token"))
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn inviting_store() -> Arc<OrgInviteStore> {
    Arc::new(OrgInviteStore {
        inviter: Some(InviterProfile {
            id: PROFILE,
            fullname: "Ana Perez".to_owned(),
            is_muted: false,
        }),
        ..OrgInviteStore::default()
    })
}

fn invite_params(organization_name: &str) -> Value {
    Value::map([
        (Value::kw("email"), Value::str("Invitee@Example.com")),
        (
            Value::kw("organization"),
            Value::map([
                (Value::kw("id"), Value::Uuid(ORGANIZATION)),
                (Value::kw("name"), Value::str(organization_name)),
                (Value::kw("initials"), Value::str("FB")),
                (
                    Value::kw("logo"),
                    Value::str("https://evil.example/logo.png"),
                ),
                (
                    Value::kw("avatar-bg-url"),
                    Value::str("https://evil.example/avatar.svg"),
                ),
                (Value::kw("sso-active"), Value::Bool(false)),
            ]),
        ),
    ])
}

#[tokio::test]
async fn invite_to_organization_stores_the_authoritative_branding() {
    let logo_id = Uuid::from_u128(0x0e);
    let client = Arc::new(Client {
        summary: Some(OrganizationSummary {
            id: ORGANIZATION,
            name: "Trusted Organization".to_owned(),
            owner_id: PROFILE,
            logo_id: Some(logo_id),
            avatar_bg_url: Some("https://trusted.example/avatar.svg".to_owned()),
            sso_active: true,
            teams: Vec::new(),
        }),
        ..Client::default()
    });
    let store = inviting_store();
    let router = organization_invite_router(client, Arc::clone(&store));
    let response = send(
        &router,
        post_params(
            "invite-to-organization",
            Some(PROFILE),
            invite_params("Fabricated Bank"),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let stored = store.stored.lock().expect("stored");
    assert_eq!(stored.len(), 1);
    let invitation = &stored[0];
    assert_eq!(invitation.organization_id, ORGANIZATION);
    assert_eq!(invitation.email, "invitee@example.com");
    assert_eq!(invitation.created_by, PROFILE);
    assert_eq!(invitation.role, "editor");
    let mail = invitation.mail.as_ref().expect("mail");
    assert_eq!(
        mail.get_kw("id").and_then(Value::as_str),
        Some("invite-to-organization")
    );
    assert_eq!(
        mail.get_kw("to").and_then(Value::as_str),
        Some("invitee@example.com")
    );
    assert!(mail.get_kw("extra-data").and_then(Value::as_str).is_some());
    let text = mail
        .get_kw("body")
        .and_then(|body| body.get(&Value::str("text/plain")))
        .and_then(Value::as_str)
        .expect("text body");
    assert!(text.contains("Trusted Organization"));
    assert!(text.contains("single sign-on (SSO)"));
    assert!(!text.contains("Fabricated Bank"));
    let html = mail
        .get_kw("body")
        .and_then(|body| body.get(&Value::str("text/html")))
        .and_then(Value::as_str)
        .expect("html body");
    assert!(html.contains(&format!("http://penpot.example/assets/by-id/{logo_id}")));
    assert!(!html.contains("evil.example"));
    assert_eq!(
        store.queues.lock().expect("queue").as_slice(),
        ["test:default"]
    );
}

#[tokio::test]
async fn invite_to_organization_rejects_a_non_owner() {
    let client = Arc::new(Client {
        summary: Some(OrganizationSummary {
            id: ORGANIZATION,
            name: "Trusted Organization".to_owned(),
            owner_id: Uuid::from_u128(0x66),
            logo_id: None,
            avatar_bg_url: None,
            sso_active: false,
            teams: Vec::new(),
        }),
        ..Client::default()
    });
    let store = inviting_store();
    let router = organization_invite_router(client, Arc::clone(&store));
    let response = send(
        &router,
        post_params(
            "invite-to-organization",
            Some(PROFILE),
            invite_params("Trusted"),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(store.stored.lock().expect("stored").is_empty());
}

#[tokio::test]
async fn invite_to_organization_rejects_an_unknown_organization() {
    let client = Arc::new(Client::default());
    let store = inviting_store();
    let router = organization_invite_router(client, Arc::clone(&store));
    let response = send(
        &router,
        post_params(
            "invite-to-organization",
            Some(PROFILE),
            invite_params("Acme"),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(store.stored.lock().expect("stored").is_empty());
}

#[tokio::test]
async fn invite_to_organization_requires_a_session() {
    let client = Arc::new(Client::default());
    let store = inviting_store();
    let router = organization_invite_router(client, Arc::clone(&store));
    let response = send(
        &router,
        post_params("invite-to-organization", None, invite_params("Acme")),
    )
    .await;

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(store.stored.lock().expect("stored").is_empty());
}

#[derive(Default)]
struct ReassignStore {
    targets: HashMap<Uuid, Uuid>,
    calls: Mutex<Vec<(Uuid, Uuid)>>,
}

#[async_trait::async_trait]
impl NitrateReassignStore for ReassignStore {
    async fn reassign_target(
        &self,
        team_id: Uuid,
        profile_id: Uuid,
    ) -> Result<Option<Uuid>, Cause> {
        self.calls
            .lock()
            .expect("calls")
            .push((team_id, profile_id));
        Ok(self.targets.get(&team_id).copied())
    }
}

fn remove_router(
    client: Arc<Client>,
    teams: Arc<LeaveTeams>,
    reassign: Arc<ReassignStore>,
    notifier: Arc<RecordingNotifier>,
) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        true,
        Some(client as Arc<dyn NitrateClient>),
        Arc::new(Profiles::default()),
        teams,
        "http://penpot.example",
        "test:default",
        std::time::Duration::ZERO,
    )
    .with_reassign(reassign)
    .with_notifier(notifier)
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn removal_params() -> Value {
    Value::map([
        (Value::kw("profile-id"), Value::Uuid(PROFILE)),
        (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
        (Value::kw("organization-name"), Value::str("Acme")),
        (Value::kw("default-team-id"), Value::Uuid(DEFAULT_TEAM)),
    ])
}

fn remove_teams() -> Arc<LeaveTeams> {
    Arc::new(LeaveTeams {
        rows: leave_rows(),
        file_counts: HashMap::from([(SHARED_TEAM, 2)]),
        ..LeaveTeams::default()
    })
}

#[tokio::test]
async fn remove_from_organization_runs_the_leave_plan_and_notifies() {
    let target = Uuid::from_u128(0x11);
    let reassign = Arc::new(ReassignStore {
        targets: HashMap::from([(SHARED_TEAM, target)]),
        ..ReassignStore::default()
    });
    let teams = remove_teams();
    let notifier = Arc::new(RecordingNotifier::default());
    let client = leave_client(None);
    let router = remove_router(
        Arc::clone(&client),
        Arc::clone(&teams),
        Arc::clone(&reassign),
        Arc::clone(&notifier),
    );
    let response = send(
        &router,
        post_params("remove-from-organization", Some(PROFILE), removal_params()),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        reassign.calls.lock().expect("calls").as_slice(),
        [(SHARED_TEAM, PROFILE)]
    );
    assert_eq!(
        teams.left.lock().expect("left").as_slice(),
        [(EXIT_TEAM, None), (SHARED_TEAM, Some(target))]
    );
    assert_eq!(
        teams.deleted.lock().expect("deleted").as_slice(),
        [(SOLO_TEAM, false), (DEFAULT_TEAM, true)]
    );
    assert_eq!(
        client.removed_profiles.lock().expect("removed").as_slice(),
        [(
            PROFILE,
            ORGANIZATION,
            Some(PROFILE),
            Some("organization-owner".to_owned())
        )]
    );
    let published = notifier.published.lock().expect("published");
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].0, PROFILE);
    assert_eq!(
        published[0].1.get_kw("type").and_then(Value::as_keyword),
        Some("user-organization-change")
    );
    assert_eq!(published[0].1.get_kw("topic"), Some(&Value::Uuid(PROFILE)));
    assert_eq!(
        published[0]
            .1
            .get_kw("notification")
            .and_then(Value::as_str),
        Some("dashboard.user-no-longer-belong-organization")
    );
}

#[tokio::test]
async fn remove_from_organization_reports_a_missing_reassignment_target() {
    let reassign = Arc::new(ReassignStore::default());
    let teams = remove_teams();
    let notifier = Arc::new(RecordingNotifier::default());
    let client = leave_client(None);
    let router = remove_router(
        Arc::clone(&client),
        Arc::clone(&teams),
        reassign,
        Arc::clone(&notifier),
    );
    let response = send(
        &router,
        post_params("remove-from-organization", Some(PROFILE), removal_params()),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("nobody-to-reassign-team")
    );
    assert!(teams.left.lock().expect("left").is_empty());
    assert!(client.removed_profiles.lock().expect("removed").is_empty());
    assert!(notifier.published.lock().expect("published").is_empty());
}

#[tokio::test]
async fn remove_from_organization_treats_a_zero_actor_as_the_system() {
    let target = Uuid::from_u128(0x11);
    let reassign = Arc::new(ReassignStore {
        targets: HashMap::from([(SHARED_TEAM, target)]),
        ..ReassignStore::default()
    });
    let teams = remove_teams();
    let notifier = Arc::new(RecordingNotifier::default());
    let client = leave_client(None);
    let router = remove_router(Arc::clone(&client), Arc::clone(&teams), reassign, notifier);
    let response = send(
        &router,
        post_params(
            "remove-from-organization",
            Some(Uuid::nil()),
            removal_params(),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        client.removed_profiles.lock().expect("removed").as_slice(),
        [(
            PROFILE,
            ORGANIZATION,
            None,
            Some("organization-owner".to_owned())
        )]
    );
}

#[tokio::test]
async fn add_team_rejects_the_default_team() {
    let client = Arc::new(Client::default());
    let router = add_team_router(
        true,
        Arc::clone(&client),
        Arc::new(DefaultTeams {
            inner: Teams {
                flags: Some(owner_flags()),
                member_ids: Vec::new(),
            },
        }),
        Arc::new(Profiles::default()),
        Arc::new(OrganizationWrites::default()),
    );
    let response = send(
        &router,
        post_params("add-team-to-organization", Some(PROFILE), add_team_params()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("cant-move-default-team")
    );
}

#[tokio::test]
async fn add_team_is_not_valid_when_the_flag_is_off() {
    let client = Arc::new(Client::default());
    let router = add_team_router(
        false,
        Arc::clone(&client),
        owner_team_store(),
        Arc::new(Profiles::default()),
        Arc::new(OrganizationWrites::default()),
    );
    let response = send(
        &router,
        post_params("add-team-to-organization", Some(PROFILE), add_team_params()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("organization-does-not-exist")
    );
    assert!(client.set_team_calls.lock().expect("moved").is_empty());
}

#[tokio::test]
async fn add_team_requires_organization_membership() {
    let client = Arc::new(Client {
        membership: Some(organization_membership(false)),
        ..Client::default()
    });
    let router = add_team_router(
        true,
        Arc::clone(&client),
        owner_team_store(),
        Arc::new(Profiles::default()),
        Arc::new(OrganizationWrites::default()),
    );
    let response = send(
        &router,
        post_params("add-team-to-organization", Some(PROFILE), add_team_params()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("user-doesnt-belong-organization")
    );
}

#[tokio::test]
async fn add_team_honors_the_source_move_policy() {
    for (policy, source_owner, expected) in [
        ("never", PROFILE, StatusCode::BAD_REQUEST),
        ("myOrganizations", PROFILE, StatusCode::NO_CONTENT),
        (
            "myOrganizations",
            Uuid::from_u128(0x99),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let client = Arc::new(Client {
            membership: Some(organization_membership(true)),
            members: Some(vec![PROFILE]),
            team_org: Some(TeamOrganization {
                organization_id: Some(ORG_SOURCE),
            }),
            permissions_by_org: vec![
                (
                    ORG_SOURCE,
                    Some(OrganizationPermissions {
                        organization_id: ORG_SOURCE,
                        owner_id: source_owner,
                        permissions: HashMap::from([("move-teams".to_owned(), policy.to_owned())]),
                    }),
                ),
                (
                    ORG_TARGET,
                    Some(organization_permissions(
                        PROFILE,
                        &[
                            ("create-teams", "any"),
                            ("move-teams", "always"),
                            ("new-team-members", "members"),
                        ],
                    )),
                ),
            ],
            ..Client::default()
        });
        let router = add_team_router(
            true,
            Arc::clone(&client),
            Arc::new(Teams {
                flags: Some(owner_flags()),
                member_ids: vec![PROFILE],
            }),
            Arc::new(Profiles::default()),
            Arc::new(OrganizationWrites::default()),
        );
        let response = send(
            &router,
            post_params("add-team-to-organization", Some(PROFILE), add_team_params()),
        )
        .await;
        assert_eq!(response.status(), expected, "policy {policy}");
        if expected == StatusCode::BAD_REQUEST {
            assert_eq!(
                body(response)
                    .await
                    .get_kw("code")
                    .and_then(Value::as_keyword),
                Some("not-allowed")
            );
            assert!(client.set_team_calls.lock().expect("moved").is_empty());
        }
    }
}

#[tokio::test]
async fn add_team_honors_the_target_create_team_policy() {
    let client = joining_client(organization_permissions(
        Uuid::from_u128(0x99),
        &[("create-teams", "onlyMe")],
    ));
    let router = add_team_router(
        true,
        Arc::clone(&client),
        owner_team_store(),
        Arc::new(Profiles::default()),
        Arc::new(OrganizationWrites::default()),
    );
    let response = send(
        &router,
        post_params("add-team-to-organization", Some(PROFILE), add_team_params()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let data = body(response).await;
    assert_eq!(
        data.get_kw("code").and_then(Value::as_keyword),
        Some("not-allowed")
    );
    assert_eq!(
        data.get_kw("hint").and_then(Value::as_str),
        Some("You are not allowed to add teams in this organization")
    );
}

#[tokio::test]
async fn add_team_reports_a_rejected_member() {
    let client = Arc::new(Client {
        membership: Some(organization_membership(true)),
        members: Some(vec![PROFILE]),
        permissions: Some(organization_permissions(
            PROFILE,
            &[
                ("create-teams", "any"),
                ("move-teams", "always"),
                ("new-team-members", "members"),
            ],
        )),
        added_membership: Some(OrganizationMembership {
            is_member: false,
            organization_id: Some(ORG_TARGET),
            created_at: None,
        }),
        memberships_by_profile: vec![(JOINING_MEMBER, organization_membership(false))],
        ..Client::default()
    });
    let router = add_team_router(
        true,
        Arc::clone(&client),
        owner_team_store(),
        Arc::new(Profiles::default()),
        Arc::new(OrganizationWrites::default()),
    );
    let response = send(
        &router,
        post_params("add-team-to-organization", Some(PROFILE), add_team_params()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("failed-add-profile-organization-nitrate")
    );
    assert!(client.set_team_calls.lock().expect("moved").is_empty());
}

#[derive(Default)]
struct RenewalStore {
    fullname: Option<String>,
    mails: Mutex<Vec<(Value, String, i64)>>,
}

#[async_trait::async_trait]
impl NitrateRenewalStore for RenewalStore {
    async fn profile_fullname(&self, _profile_id: Uuid) -> Result<Option<String>, Cause> {
        Ok(self.fullname.clone())
    }

    async fn enqueue_mail(&self, mail: Value, queue: &str, now_ms: i64) -> Result<(), Cause> {
        self.mails
            .lock()
            .expect("mails")
            .push((mail, queue.to_owned(), now_ms));
        Ok(())
    }
}

fn renewal_router(store: Arc<RenewalStore>) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        true,
        None,
        Arc::new(Profiles::default()),
        Arc::new(LeaveTeams::default()),
        "http://penpot.example/",
        "test:default",
        std::time::Duration::ZERO,
    )
    .with_renewal(store)
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn renewal_params(user_name: Option<&str>) -> Value {
    Value::map([
        (Value::kw("profile-id"), Value::Uuid(PROFILE)),
        (Value::kw("user-email"), Value::str("billing@example.com")),
        (
            Value::kw("user-name"),
            user_name.map_or(Value::Nil, Value::str),
        ),
        (Value::kw("renewal-date"), Value::str("2026-12-31")),
        (Value::kw("estimated-amount"), Value::Double(120.5)),
        (
            Value::kw("organizations"),
            Value::List(vec![
                Value::map([(Value::kw("name"), Value::str("Acme"))]),
                Value::map([(Value::kw("name"), Value::str("Globex"))]),
            ]),
        ),
    ])
}

fn renewal_text(mail: &Value) -> String {
    mail.get_kw("body")
        .and_then(|body| body.get(&Value::str("text/plain")))
        .and_then(Value::as_str)
        .expect("text body")
        .to_owned()
}

fn check_sso_params(issuer: Option<&str>) -> Value {
    let mut entries = vec![
        (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
        (Value::kw("active"), Value::Bool(true)),
        (Value::kw("provider"), Value::str("oidc")),
        (Value::kw("client-id"), Value::str("client")),
        (Value::kw("client-secret"), Value::str("secret")),
    ];
    if let Some(issuer) = issuer {
        entries.push((Value::kw("issuer"), Value::str(issuer)));
    }
    Value::map(entries)
}

fn check_sso_router(oidc: Arc<Discovery>) -> Router {
    sso_router(
        true,
        Arc::new(Client::default()),
        Arc::new(LeaveTeams::default()),
        Arc::new(SsoSessions::default()),
        oidc,
    )
}

#[tokio::test]
async fn check_organization_sso_reports_a_valid_config() {
    let oidc = Discovery::validating();
    let router = check_sso_router(Arc::clone(&oidc));
    let response = send(
        &router,
        post_params(
            "check-organization-sso",
            None,
            check_sso_params(Some("https://idp.example")),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("valid"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        oidc.calls.lock().expect("calls").as_slice(),
        ["https://idp.example"]
    );
}

#[tokio::test]
async fn check_organization_sso_rejects_a_blocked_issuer_before_discovery() {
    let oidc = Discovery::validating();
    let router = check_sso_router(Arc::clone(&oidc));
    let response = send(
        &router,
        post_params(
            "check-organization-sso",
            None,
            check_sso_params(Some("http://127.0.0.1/issuer")),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("valid"),
        Some(&Value::Bool(false))
    );
    assert!(oidc.calls.lock().expect("calls").is_empty());
}

#[tokio::test]
async fn check_organization_sso_needs_an_issuer() {
    let oidc = Discovery::validating();
    let router = check_sso_router(Arc::clone(&oidc));
    let response = send(
        &router,
        post_params("check-organization-sso", None, check_sso_params(None)),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        body(response).await.get_kw("valid"),
        Some(&Value::Bool(false))
    );
    assert!(oidc.calls.lock().expect("calls").is_empty());
}

#[derive(Default)]
struct SsoMailStore {
    member_emails: Vec<String>,
    profiles: Vec<SsoMailProfile>,
    mails: Mutex<Vec<Value>>,
    queues: Mutex<Vec<(String, i64)>>,
    member_id_calls: Mutex<Vec<Vec<Uuid>>>,
    email_calls: Mutex<Vec<Vec<String>>>,
}

#[async_trait::async_trait]
impl NitrateSsoChangeStore for SsoMailStore {
    async fn profile_emails_by_ids(&self, profile_ids: &[Uuid]) -> Result<Vec<String>, Cause> {
        self.member_id_calls
            .lock()
            .expect("member id calls")
            .push(profile_ids.to_vec());
        Ok(self.member_emails.clone())
    }

    async fn profiles_by_emails(
        &self,
        emails: &[String],
        _complaint_max_age_ms: i64,
        _bounce_max_age_ms: i64,
    ) -> Result<Vec<SsoMailProfile>, Cause> {
        self.email_calls
            .lock()
            .expect("email calls")
            .push(emails.to_vec());
        Ok(self.profiles.clone())
    }

    async fn enqueue_mail(&self, mail: Value, queue: &str, now_ms: i64) -> Result<(), Cause> {
        self.mails.lock().expect("mails").push(mail);
        self.queues
            .lock()
            .expect("queues")
            .push((queue.to_owned(), now_ms));
        Ok(())
    }
}

fn sso_change_router(
    client: Arc<Client>,
    sessions: Arc<SsoSessions>,
    invitations: Arc<InvitationStore>,
    mail: Arc<SsoMailStore>,
    notifier: Arc<RecordingNotifier>,
) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        true,
        Some(client as Arc<dyn NitrateClient>),
        Arc::new(Profiles::default()),
        Arc::new(LeaveTeams::default()),
        "http://penpot.example",
        "test:default",
        std::time::Duration::ZERO,
    )
    .with_sso(
        sessions,
        Discovery::validating(),
        Token::new(STATE_SECRET).expect("state token"),
    )
    .with_invitations(invitations)
    .with_sso_mail(mail, EmailChangeOptions::default())
    .with_notifier(notifier)
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn sso_change_params(updated_props: bool, announce_activation: bool) -> Value {
    Value::map([
        (Value::kw("organization-id"), Value::Uuid(ORGANIZATION)),
        (Value::kw("updated-props"), Value::Bool(updated_props)),
        (
            Value::kw("announce-activation"),
            Value::Bool(announce_activation),
        ),
    ])
}

#[tokio::test]
async fn organization_sso_change_clears_sessions_and_publishes() {
    let sessions = Arc::new(SsoSessions::default());
    let notifier = Arc::new(RecordingNotifier::default());
    let router = sso_change_router(
        Arc::new(Client::default()),
        Arc::clone(&sessions),
        Arc::new(InvitationStore::default()),
        Arc::new(SsoMailStore::default()),
        Arc::clone(&notifier),
    );
    let response = send(
        &router,
        post_params(
            "notify-organization-sso-change",
            None,
            sso_change_params(true, false),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        sessions.cleared.lock().expect("cleared").as_slice(),
        &[ORGANIZATION]
    );
    let published = notifier.published.lock().expect("published");
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].0, ORGANIZATION);
    assert_eq!(
        published[0].1.get_kw("type"),
        Some(&Value::kw("organization-change-sso"))
    );
    assert_eq!(
        published[0].1.get_kw("organization-id"),
        Some(&Value::Uuid(ORGANIZATION))
    );
}

#[tokio::test]
async fn organization_sso_change_keeps_sessions_for_unrelated_updates() {
    let sessions = Arc::new(SsoSessions::default());
    let notifier = Arc::new(RecordingNotifier::default());
    let router = sso_change_router(
        Arc::new(Client::default()),
        Arc::clone(&sessions),
        Arc::new(InvitationStore::default()),
        Arc::new(SsoMailStore::default()),
        Arc::clone(&notifier),
    );
    let response = send(
        &router,
        post_params(
            "notify-organization-sso-change",
            None,
            sso_change_params(false, false),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(sessions.cleared.lock().expect("cleared").is_empty());
    assert_eq!(notifier.published.lock().expect("published").len(), 1);
}

fn sso_change_announcement_fixture() -> (
    Arc<Client>,
    Arc<SsoSessions>,
    Arc<InvitationStore>,
    Arc<SsoMailStore>,
) {
    let member_allowed = Uuid::from_u128(0x81);
    let member_muted = Uuid::from_u128(0x82);
    let team = Uuid::from_u128(0x83);
    let sessions = Arc::new(SsoSessions::default());
    let invitations = Arc::new(InvitationStore {
        rows: vec![
            OrganizationInvitation {
                id: Uuid::from_u128(0x84),
                organization_id: Some(ORGANIZATION),
                email: "new@example.com".to_owned(),
                sent_at_ms: 1,
                name: None,
                profile_id: None,
                photo_id: None,
            },
            OrganizationInvitation {
                id: Uuid::from_u128(0x85),
                organization_id: Some(ORGANIZATION),
                email: "spam@example.com".to_owned(),
                sent_at_ms: 2,
                name: None,
                profile_id: None,
                photo_id: None,
            },
        ],
        ..InvitationStore::default()
    });
    let mail = Arc::new(SsoMailStore {
        member_emails: vec![
            "allowed@example.com".to_owned(),
            "muted@example.com".to_owned(),
        ],
        profiles: vec![
            SsoMailProfile {
                email: "allowed@example.com".to_owned(),
                is_muted: false,
                bounces: 0,
                complaints: 0,
            },
            SsoMailProfile {
                email: "muted@example.com".to_owned(),
                is_muted: true,
                bounces: 0,
                complaints: 0,
            },
            SsoMailProfile {
                email: "spam@example.com".to_owned(),
                is_muted: false,
                bounces: 0,
                complaints: 2,
            },
        ],
        ..SsoMailStore::default()
    });
    let client = Arc::new(Client {
        summary: Some(owned_summary(
            ORGANIZATION,
            "Acme",
            vec![organization_team(team, false)],
        )),
        members: Some(vec![member_allowed, member_muted]),
        ..Client::default()
    });
    (client, sessions, invitations, mail)
}

#[tokio::test]
async fn organization_sso_change_announces_to_members_and_invitees() {
    let (client, sessions, invitations, mail) = sso_change_announcement_fixture();
    let notifier = Arc::new(RecordingNotifier::default());
    let router = sso_change_router(client, sessions, invitations, Arc::clone(&mail), notifier);
    let response = send(
        &router,
        post_params(
            "notify-organization-sso-change",
            None,
            sso_change_params(false, true),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let member_allowed = Uuid::from_u128(0x81);
    let member_muted = Uuid::from_u128(0x82);
    assert_eq!(
        mail.member_id_calls.lock().expect("member ids").as_slice(),
        &[vec![member_allowed, member_muted]]
    );
    assert_eq!(
        mail.email_calls.lock().expect("emails").as_slice(),
        &[vec![
            "allowed@example.com".to_owned(),
            "muted@example.com".to_owned(),
            "new@example.com".to_owned(),
            "spam@example.com".to_owned(),
        ]]
    );
    let mails = mail.mails.lock().expect("mails");
    assert_eq!(mails.len(), 2);
    assert_eq!(
        mails[0].get_kw("id").and_then(Value::as_str),
        Some("organization-setup-sso")
    );
    assert_eq!(
        mails[0].get_kw("to").and_then(Value::as_str),
        Some("allowed@example.com")
    );
    assert_eq!(
        mails[1].get_kw("to").and_then(Value::as_str),
        Some("new@example.com")
    );
    assert_eq!(
        mail.queues.lock().expect("queues").len(),
        2,
        "one sendmail task per allowed recipient"
    );
}

#[tokio::test]
async fn send_renewal_email_renders_the_override_and_organizations() {
    let store = Arc::new(RenewalStore {
        fullname: Some("Owner Name".to_owned()),
        ..RenewalStore::default()
    });
    let router = renewal_router(Arc::clone(&store));
    let response = send(
        &router,
        post_params("send-renewal-email", None, renewal_params(Some("  Bea  "))),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let mails = store.mails.lock().expect("mails");
    assert_eq!(mails.len(), 1);
    let mail = &mails[0].0;
    assert_eq!(mails[0].1, "test:default");
    assert_eq!(
        mail.get_kw("id").and_then(Value::as_str),
        Some("renewal-notice")
    );
    assert_eq!(
        mail.get_kw("to").and_then(Value::as_str),
        Some("billing@example.com")
    );
    assert_eq!(
        mail.get_kw("subject").and_then(Value::as_str),
        Some("Your Enterprise subscription renews on 2026-12-31")
    );
    assert!(mail.get_kw("extra-data").is_none());
    let text = renewal_text(mail);
    assert!(text.contains("Hi Bea,"));
    assert!(text.contains("Estimated amount: $120.50"));
    assert!(text.contains("- Acme"));
    assert!(text.contains("- Globex"));
}

#[tokio::test]
async fn send_renewal_email_falls_back_to_the_profile_name() {
    let store = Arc::new(RenewalStore {
        fullname: Some("Owner Name".to_owned()),
        ..RenewalStore::default()
    });
    let router = renewal_router(Arc::clone(&store));
    let response = send(
        &router,
        post_params("send-renewal-email", None, renewal_params(None)),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let text = renewal_text(&store.mails.lock().expect("mails")[0].0);
    assert!(text.contains("Hi Owner Name,"));
}

#[tokio::test]
async fn send_renewal_email_skips_a_missing_name() {
    let store = Arc::new(RenewalStore::default());
    let router = renewal_router(Arc::clone(&store));
    let response = send(
        &router,
        post_params("send-renewal-email", None, renewal_params(Some(""))),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let text = renewal_text(&store.mails.lock().expect("mails")[0].0);
    assert!(text.contains("Hi,"));
    assert!(!text.contains("Hi ,"));
}

#[derive(Default)]
struct BulkCreateStore {
    known: Mutex<Vec<String>>,
    created: Mutex<Vec<NewProfile>>,
}

#[async_trait::async_trait]
impl NitrateBulkCreateStore for BulkCreateStore {
    async fn profile_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause> {
        let known = self.known.lock().expect("known");
        if !known.iter().any(|value| value == email) {
            return Ok(None);
        }
        Ok(Some(AuthProfile {
            id: Uuid::from_u128(0x51),
            email: email.to_owned(),
            fullname: email.to_owned(),
            password_hash: String::new(),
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
            created_at_ms: 0,
            modified_at_ms: 0,
            props: Value::map([]),
        }))
    }

    async fn create_active_profile(&self, profile: NewProfile, _now_ms: i64) -> Result<(), Cause> {
        self.known
            .lock()
            .expect("known")
            .push(profile.email.clone());
        self.created.lock().expect("created").push(profile);
        Ok(())
    }
}

fn bulk_create_router(store: Arc<BulkCreateStore>, allowed: bool) -> Router {
    let mut registry = Registry::new();
    NitrateCommands::new(
        true,
        None,
        Arc::new(Profiles::default()),
        Arc::new(Teams::default()),
        "http://penpot.example",
        "test:default",
        std::time::Duration::ZERO,
    )
    .with_bulk_create(store, allowed, "0.0")
    .register(&mut registry);
    build_router(AppState::new(registry).with_resolver(Arc::new(Resolver)))
}

fn bulk_create_params(password: &str, emails: &[&str]) -> Value {
    Value::map([
        (Value::kw("password"), Value::str(password)),
        (
            Value::kw("emails"),
            Value::List(emails.iter().map(|email| Value::str(*email)).collect()),
        ),
    ])
}

#[tokio::test]
async fn bulk_create_profiles_creates_clean_and_skips() {
    let store = Arc::new(BulkCreateStore {
        known: Mutex::new(vec!["taken@example.com".to_owned()]),
        ..BulkCreateStore::default()
    });
    let router = bulk_create_router(Arc::clone(&store), true);
    let response = send(
        &router,
        post_params(
            "bulk-create-profiles",
            None,
            bulk_create_params(
                "shared-secret",
                &[" New@Example.com ", "taken@example.com", "new@example.com"],
            ),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let body = body(response).await;
    assert_eq!(
        body.get_kw("created"),
        Some(&Value::List(vec![Value::str("new@example.com")]))
    );
    assert_eq!(
        body.get_kw("skipped"),
        Some(&Value::List(vec![
            Value::str("taken@example.com"),
            Value::str("new@example.com"),
        ]))
    );
    let created = store.created.lock().expect("created");
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].email, "new@example.com");
    assert_eq!(created[0].fullname, "new");
    assert!(created[0].is_active);
    assert_eq!(
        created[0].props.get_kw("onboarding-viewed"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        created[0].props.get_kw("viewed-tutorial?"),
        Some(&Value::Bool(false))
    );
    assert_eq!(
        created[0].props.get_kw("release-notes-viewed"),
        Some(&Value::str("0.0"))
    );
    assert!(password::verify("shared-secret", &created[0].password_hash).expect("verify"));
}

#[tokio::test]
async fn bulk_create_profiles_requires_the_feature_flag() {
    let store = Arc::new(BulkCreateStore::default());
    let router = bulk_create_router(Arc::clone(&store), false);
    let response = send(
        &router,
        post_params(
            "bulk-create-profiles",
            None,
            bulk_create_params("shared-secret", &["new@example.com"]),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("bulk-create-profiles-not-allowed")
    );
    assert!(store.created.lock().expect("created").is_empty());
}

#[tokio::test]
async fn bulk_create_profiles_rejects_a_blank_password() {
    let store = Arc::new(BulkCreateStore::default());
    let router = bulk_create_router(Arc::clone(&store), true);
    let response = send(
        &router,
        post_params(
            "bulk-create-profiles",
            None,
            bulk_create_params("   ", &["new@example.com"]),
        ),
    )
    .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(response)
            .await
            .get_kw("code")
            .and_then(Value::as_keyword),
        Some("params-validation")
    );
    assert!(store.created.lock().expect("created").is_empty());
}
