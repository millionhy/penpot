//! `get-subscription-warning` (M109).
//!
//! Ports the command of `app.rpc.commands.nitrate` and the
//! `api/subscription-warning/<profile-id>` call of `app.nitrate`.
//!
//! The command only answers when the `admin-console` flag is on; otherwise it
//! returns `null`, like `nitrate/call`. The HTTP adapter mirrors
//! `request-to-nitrate`: three attempts on transport failures, no retry on an
//! HTTP status, `null` for 4xx and 204, and `null` again when the JSON body
//! does not fit the warning schema.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use chrono::DateTime;
use errors::Cause;
use httpclient::{HttpRequest, HttpResponse, Transport, TransportError};
use mailer::{
    render_invite_to_organization, render_organization_setup_sso, render_renewal_notice,
    InviteOrganizationEmail, OrganizationSetupSsoEmail, RenewalNoticeEmail,
};
use serde_json::Value as Json;
use session::Token;
use transit::Value;
use uuid::Uuid;

use crate::notify::{self, Notifier};
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::quotes::{QuoteChecker, QuoteRequest, QuoteTarget};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::projects::RoleFlags;
use super::{authentication_required, cause, not_found, params_validation};
use crate::auth::Clock;
use crate::commands::auth::{clean_email, AuthProfile};
use crate::commands::email_change::EmailChangeOptions;
use crate::commands::invitations::{
    identity_claims, mail_value, member_is_muted, EmailReports, InviteeProfile, InviterProfile,
};
use crate::commands::registration::{profile_props, NewProfile, PASSWORD_MAX};

/// `(with-retries 3)` counts three total attempts.
const ATTEMPTS: usize = 3;
/// `http/req`'s timeout; the audit mirror uses the same bound.
const TIMEOUT: Duration = Duration::from_secs(12);

/// `schema:subscription-warning`: every field is optional.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubscriptionWarning {
    pub kind: Option<String>,
    pub days_from_expiry: Option<i64>,
    pub days_until_expiry: Option<i64>,
    /// Epoch milliseconds of `expiration-date`.
    pub expiration_date: Option<i64>,
}

/// `schema:connectivity`: the air-gap probe of `get-nitrate-connectivity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NitrateConnectivity {
    pub licenses: bool,
}

/// One row of `schema:organization-summary-counts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedOrganizationSummary {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub team_count: i64,
    pub member_count: i64,
    pub avatar_bg_url: Option<String>,
    pub logo_id: Option<Uuid>,
}

/// `schema:identity` of `api/identity`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NitrateIdentity {
    pub nitrate_id: String,
    pub public_key: String,
}

/// `schema:profile-organization` narrowed to the fields `assert-membership`
/// reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrganizationMembership {
    pub is_member: bool,
    pub organization_id: Option<Uuid>,
    /// Epoch milliseconds of the optional `created-at`.
    pub created_at: Option<i64>,
}

/// `schema:organization-permissions` of `api/organizations/<org>/permissions`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OrganizationPermissions {
    pub organization_id: Uuid,
    pub owner_id: Uuid,
    /// `:permissions` with camelCase keys folded to kebab-case.
    pub permissions: HashMap<String, String>,
}

impl OrganizationPermissions {
    /// `(cto/allowed? :add-anybody-to-team ...)`: a missing value defaults to
    /// `"anyone"`; every present value must be exactly `"anyone"`.
    #[must_use]
    pub fn allows_anybody(&self) -> bool {
        self.permissions
            .get("new-team-members")
            .is_none_or(|value| value == "anyone")
    }

    /// `(cto/allowed? :move-team ...)` for taking a team out of an
    /// organization: the missing value defaults to `"always"`, and any other
    /// value except `"always"` denies the move.
    #[must_use]
    pub fn allows_move_team(&self) -> bool {
        self.allows_move_team_to(false)
    }

    /// `(cto/allowed? :move-team ...)` with a target organization: the
    /// missing value defaults to `"always"`, `"myOrganizations"` follows the
    /// owner comparison, and `"never"` denies every caller.
    #[must_use]
    pub fn allows_move_team_to(&self, target_organization_same_owner: bool) -> bool {
        match self.permissions.get("move-teams").map(String::as_str) {
            None | Some("always") => true,
            Some("myOrganizations") => target_organization_same_owner,
            _ => false,
        }
    }

    /// `(cto/allowed? :create-team ...)`: the organization owner always
    /// passes, and the missing policy defaults to `"any"`.
    #[must_use]
    pub fn allows_create_team(&self, profile_id: Uuid) -> bool {
        self.owner_id == profile_id
            || self
                .permissions
                .get("create-teams")
                .is_none_or(|value| value == "any")
    }
}

/// `schema:organization-summary` narrowed to the fields the leave plan reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrganizationSummary {
    pub id: Uuid,
    pub name: String,
    pub owner_id: Uuid,
    /// `logo-id` of the branded organization, when it has one.
    pub logo_id: Option<Uuid>,
    /// `avatar-bg-url` of the branded organization, when it has one.
    pub avatar_bg_url: Option<String>,
    /// `sso-active`; any value but `true` reads as false.
    pub sso_active: bool,
    pub teams: Vec<OrganizationTeam>,
}

/// One entry of `schema:organization-summary`'s `teams`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrganizationTeam {
    pub id: Uuid,
    pub is_your_penpot: bool,
}

/// `schema:nitrate-sso`: the organization SSO configuration Nitrate keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrganizationSso {
    pub organization_id: Uuid,
    pub active: bool,
    pub provider: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub issuer: Option<String>,
}

/// `cto/schema:team-with-organization` narrowed to the organization id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TeamOrganization {
    pub organization_id: Option<Uuid>,
}

/// `sql:get-member-teams-info`: one organization team joined with the
/// caller's role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NitrateTeamRow {
    pub id: Uuid,
    pub name: String,
    pub is_owner: bool,
    pub member_count: i64,
    pub member_ids: Vec<Uuid>,
}

/// `sql:team-members` narrowed to the fields `transferable-teams` copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NitrateTeamMemberRow {
    pub team_id: Uuid,
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub is_admin: bool,
}

/// The one profile field the activation-code commands read.
#[async_trait]
pub trait NitrateProfileStore: Send + Sync {
    /// `(db/get cfg :profile {:id profile-id})`'s email; `None` when the row
    /// is missing or soft-deleted.
    async fn profile_email(&self, profile_id: Uuid) -> Result<Option<String>, Cause>;

    /// `sql:get-profiles-by-emails`: the live profiles whose email is in
    /// `emails`, returned as `(email, profile-id)` pairs.
    async fn profile_ids_by_emails(&self, emails: &[String]) -> Result<Vec<(String, Uuid)>, Cause>;
}

/// One call to the admin console.
#[async_trait]
pub trait NitrateClient: Send + Sync {
    async fn subscription_warning(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<SubscriptionWarning>, Cause>;

    /// `api/connectivity`; `None` when the payload breaks the schema.
    async fn connectivity(&self) -> Result<Option<NitrateConnectivity>, Cause>;

    /// `api/users/<id>/owned-organizations-summary`; `None` when the payload
    /// is unusable, which the command turns into an empty vector.
    async fn owned_organizations_summary(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<Vec<OwnedOrganizationSummary>>, Cause>;

    /// `api/users/<id>/owned-organizations`; `None` when the payload breaks
    /// the `schema:organization-summary` vector.
    async fn owned_organizations(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<Vec<OrganizationSummary>>, Cause>;

    /// `api/identity`; `None` when the payload breaks the schema.
    async fn identity(&self) -> Result<Option<NitrateIdentity>, Cause>;

    /// POST `api/activation-codes/redeem`. `Ok(None)` when the answer has no
    /// usable body; `Ok(Some(cancel_at))` carries the optional cancel instant.
    async fn redeem_activation_code(
        &self,
        code: &str,
        profile_id: Uuid,
        email: Option<&str>,
    ) -> Result<Option<Option<i64>>, Cause>;

    /// `api/organizations/<org>/members/<profile>`; `None` when the payload
    /// breaks the schema.
    async fn organization_membership(
        &self,
        profile_id: Uuid,
        organization_id: Uuid,
    ) -> Result<Option<OrganizationMembership>, Cause>;

    /// `api/organizations/<org>/members-list`; `None` when the payload breaks
    /// the schema.
    async fn organization_members(&self, organization_id: Uuid)
        -> Result<Option<Vec<Uuid>>, Cause>;

    /// `api/organizations/<org>/permissions`; `None` when the payload breaks
    /// the schema.
    async fn organization_permissions(
        &self,
        organization_id: Uuid,
    ) -> Result<Option<OrganizationPermissions>, Cause>;

    /// `api/organizations/<org>/summary`; `None` when the payload breaks the
    /// schema.
    async fn organization_summary(
        &self,
        organization_id: Uuid,
    ) -> Result<Option<OrganizationSummary>, Cause>;

    /// POST `api/organizations/<org>/remove-team`.
    async fn remove_team_from_organization(
        &self,
        organization_id: Uuid,
        team_id: Uuid,
    ) -> Result<(), Cause>;

    /// POST `api/organizations/<org>/remove-user`.
    async fn remove_profile_from_organization(
        &self,
        profile_id: Uuid,
        organization_id: Uuid,
        user_who_delete_member: Option<Uuid>,
        deleted_by_role: Option<&str>,
    ) -> Result<(), Cause>;

    /// DELETE `api/teams/<id>`, the Nitrate mirror of `teams/delete-team`.
    async fn delete_team(&self, team_id: Uuid) -> Result<(), Cause>;

    /// GET `api/organizations/<org>/sso`.
    async fn organization_sso(
        &self,
        organization_id: Uuid,
    ) -> Result<Option<OrganizationSso>, Cause>;

    /// GET `api/teams/<team>/sso`.
    async fn organization_sso_by_team(
        &self,
        team_id: Uuid,
    ) -> Result<Option<OrganizationSso>, Cause>;

    /// GET `api/teams/<team>`, the team's current organization.
    async fn team_organization(&self, team_id: Uuid) -> Result<Option<TeamOrganization>, Cause>;

    /// POST `api/organizations/<org>/add-team`.
    async fn set_team_organization(
        &self,
        organization_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<Value>, Cause>;

    /// POST `api/organizations/<org>/add-user`.
    async fn add_profile_to_organization(
        &self,
        profile_id: Uuid,
        organization_id: Uuid,
        team_id: Uuid,
        email: Option<&str>,
    ) -> Result<Option<OrganizationMembership>, Cause>;
}

/// `teams/initialize-user-in-organization` writes
/// `add-team-to-organization` needs.
#[async_trait]
pub trait NitrateOrganizationStore: Send + Sync {
    /// `teams/create-default-organization-team`: a `Personal Projects` team
    /// with its owner relation and `Drafts` project.
    async fn create_default_team(
        &self,
        profile_id: Uuid,
        features: &[String],
        now_ms: i64,
    ) -> Result<Uuid, Cause>;

    /// `sql:delete-team-external-invitations`.
    async fn delete_team_external_invitations(
        &self,
        team_id: Uuid,
        emails: &[String],
    ) -> Result<(), Cause>;
}

/// `http_session_v2.props` reads `check-nitrate-sso` needs.
#[async_trait]
pub trait SsoSessionStore: Send + Sync {
    /// `(:sso props)` keyed by organization id, with epoch-millisecond
    /// expiries.
    async fn sso_expiries(&self, session_id: Uuid) -> Result<HashMap<Uuid, i64>, Cause>;

    /// `sql:clear-organization-sso-sessions`: remove one organization's
    /// authorization entry from every session that carries it.
    async fn clear_organization_sso_sessions(&self, organization_id: Uuid) -> Result<(), Cause>;
}

/// OIDC discovery for the issuer of an organization SSO configuration.
#[async_trait]
pub trait OidcDiscovery: Send + Sync {
    /// The provider's `authorization_endpoint`.
    async fn authorization_endpoint(&self, issuer: &str) -> Result<String, Cause>;

    /// `is-organization-sso-config-valid?`: discovery, redirect build and a
    /// token-endpoint probe with a dummy authorization code. Every failure
    /// reads as `false`.
    async fn validate_organization_sso(
        &self,
        sso: &OrganizationSso,
        public_uri: &str,
    ) -> Result<bool, Cause>;
}

/// The team reads `all-organization-members-in-team` needs. Kept apart from
/// [`crate::commands::teams::TeamStore`] so the Nitrate command does not pull
/// the whole team surface.
#[async_trait]
pub trait NitrateTeamStore: Send + Sync {
    /// `teams/get-permissions`: `None` when the profile is not a member.
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause>;

    /// `(db/query cfg :team-profile-rel {:team-id team-id})` folded to ids.
    async fn team_member_ids(&self, team_id: Uuid) -> Result<Vec<Uuid>, Cause>;

    /// `sql:get-team-invitation-emails`: distinct valid recipient emails.
    async fn team_invitation_emails(&self, team_id: Uuid) -> Result<Vec<String>, Cause>;

    /// `sql:get-member-teams-info`: the caller's role and member ids for the
    /// organization teams it belongs to.
    async fn organization_teams_for_profile(
        &self,
        profile_id: Uuid,
        team_ids: &[Uuid],
    ) -> Result<Vec<NitrateTeamRow>, Cause>;

    /// `sql:get-teams-files-counts`: live file totals keyed by team.
    async fn team_file_counts(&self, team_ids: &[Uuid]) -> Result<HashMap<Uuid, i64>, Cause>;

    /// `teams/get-team-members` for a batch of teams.
    async fn team_member_rows(&self, team_ids: &[Uuid])
        -> Result<Vec<NitrateTeamMemberRow>, Cause>;

    /// `teams/get-team-info`'s `is-default`; `None` when the team is gone.
    async fn team_is_default(&self, team_id: Uuid) -> Result<Option<bool>, Cause>;

    /// `teams/leave-team` for teams this flow already vetted.
    async fn leave_team(
        &self,
        team_id: Uuid,
        profile_id: Uuid,
        reassign_to: Option<Uuid>,
    ) -> Result<(), Cause>;

    /// `teams/delete-team`: soft delete and enqueue `delete-object`.
    /// `allow_default` admits an organization-scoped default team.
    async fn delete_team(
        &self,
        team_id: Uuid,
        allow_default: bool,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause>;

    /// `sql:prefix-team-name-and-unset-default`.
    async fn prefix_team_name_and_unset_default(
        &self,
        team_id: Uuid,
        prefix: &str,
    ) -> Result<(), Cause>;
}

/// `sql:get-reassign-to` of `remove-from-organization`: the team member who
/// takes over an owned team, preferring admins and then the oldest member.
#[async_trait]
pub trait NitrateReassignStore: Send + Sync {
    async fn reassign_target(&self, team_id: Uuid, profile_id: Uuid)
        -> Result<Option<Uuid>, Cause>;
}

/// Reads and writes of `send-renewal-email`.
#[async_trait]
pub trait NitrateRenewalStore: Send + Sync {
    /// The account owner's name, used when the request passes no override.
    async fn profile_fullname(&self, profile_id: Uuid) -> Result<Option<String>, Cause>;

    /// Queue the rendered `renewal-notice` mail as a `sendmail` task.
    async fn enqueue_mail(&self, mail: Value, queue: &str, now_ms: i64) -> Result<(), Cause>;
}

/// One existing profile considered for the organization SSO activation mail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsoMailProfile {
    pub email: String,
    pub is_muted: bool,
    pub bounces: i64,
    pub complaints: i64,
}

/// Reads and writes of `notify-organization-sso-change`'s activation mail.
#[async_trait]
pub trait NitrateSsoChangeStore: Send + Sync {
    /// Emails of live profiles in `sql:get-profile-emails-by-ids`.
    async fn profile_emails_by_ids(&self, profile_ids: &[Uuid]) -> Result<Vec<String>, Cause>;

    /// Profiles keyed by address, with the report counts
    /// `app.email/allow-send-emails?` reads.
    async fn profiles_by_emails(
        &self,
        emails: &[String],
        complaint_max_age_ms: i64,
        bounce_max_age_ms: i64,
    ) -> Result<Vec<SsoMailProfile>, Cause>;

    /// Queue one rendered `organization-setup-sso` mail.
    async fn enqueue_mail(&self, mail: Value, queue: &str, now_ms: i64) -> Result<(), Cause>;
}

/// Reads and writes of `bulk-create-profiles`.
#[async_trait]
pub trait NitrateBulkCreateStore: Send + Sync {
    /// The live profile with this email, active or not.
    async fn profile_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause>;

    /// One transaction: insert the already-active profile, its default team
    /// and its `Drafts` project.
    async fn create_active_profile(&self, profile: NewProfile, now_ms: i64) -> Result<(), Cause>;
}

/// One `sql:get-organization-invitations` row, `photo-id` resolved by the
/// command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrganizationInvitation {
    pub id: Uuid,
    pub organization_id: Option<Uuid>,
    pub email: String,
    pub sent_at_ms: i64,
    pub name: Option<String>,
    pub profile_id: Option<Uuid>,
    pub photo_id: Option<Uuid>,
}

/// Organization invitation reads and deletes of
/// `app.rpc.management.nitrate`.
#[async_trait]
pub trait NitrateInvitationStore: Send + Sync {
    /// `sql:get-organization-invitations`: at most one valid invitation per
    /// email across the organization row and its teams.
    async fn organization_invitations(
        &self,
        organization_id: Uuid,
        team_ids: &[Uuid],
    ) -> Result<Vec<OrganizationInvitation>, Cause>;

    /// `sql:delete-organization-invitations`.
    async fn delete_organization_invitations(
        &self,
        organization_id: Uuid,
        email: &str,
        team_ids: &[Uuid],
    ) -> Result<(), Cause>;

    /// `sql:delete-all-organization-invitations`.
    async fn delete_all_organization_invitations(
        &self,
        organization_id: Uuid,
        team_ids: &[Uuid],
    ) -> Result<(), Cause>;
}

/// One organization invitation ready to be stored.
#[derive(Debug, Clone, PartialEq)]
pub struct NewOrganizationInvitation {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub email: String,
    pub created_by: Uuid,
    /// `name role` of `types.team/permissions-for-role`.
    pub role: String,
    pub valid_until_ms: i64,
    pub now_ms: i64,
    /// The `sendmail` props, ready for `task.props`.
    pub mail: Option<Value>,
}

/// What the organization invitation upsert did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredOrganizationInvitation {
    /// The row was refreshed in the last five minutes, so no mail went out.
    pub recent: bool,
}

/// Writes of `invite-to-organization` (`create-organization-invitation`).
#[async_trait]
pub trait NitrateOrganizationInviteStore: Send + Sync {
    /// The inviting profile, read before the token is signed.
    async fn inviter(&self, profile_id: Uuid) -> Result<Option<InviterProfile>, Cause>;

    /// The invited profile, when the address already belongs to one.
    async fn profile_by_email(&self, email: &str) -> Result<Option<InviteeProfile>, Cause>;

    /// `global_complaint_report` counts for the address.
    async fn email_reports(&self, email: &str) -> Result<EmailReports, Cause>;

    /// `created-by` of the live organization invitation row, which keeps
    /// signing the token when the row is refreshed.
    async fn invitation_creator(
        &self,
        organization_id: Uuid,
        email: &str,
    ) -> Result<Option<Uuid>, Cause>;

    /// `sql:upsert-organization-invitation`, with the mail task enqueued in
    /// the same transaction unless the row was refreshed within five minutes.
    async fn upsert_organization_invitation(
        &self,
        invitation: NewOrganizationInvitation,
        queue: &str,
    ) -> Result<StoredOrganizationInvitation, Cause>;
}

/// One `sql:get-teams-detail` row, with `photo-id` resolved by the command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamDetailRow {
    pub id: Uuid,
    pub name: String,
    pub photo_id: Option<Uuid>,
    pub created_at_ms: i64,
    pub last_activity_at_ms: Option<i64>,
    pub owner_profile_id: Option<Uuid>,
    pub owner_name: Option<String>,
    pub owner_photo_id: Option<Uuid>,
    pub num_projects: i64,
    pub num_files: i64,
    pub num_members: i64,
}

/// `sql:get-teams-detail` of `app.rpc.management.nitrate`.
#[async_trait]
pub trait NitrateTeamDetailStore: Send + Sync {
    /// Counts, owner and last activity of the requested live, non-default
    /// teams, ordered by `last_activity_at DESC NULLS LAST`.
    async fn teams_detail(&self, team_ids: &[Uuid]) -> Result<Vec<TeamDetailRow>, Cause>;
}

/// Registers `get-subscription-warning`.
pub struct NitrateCommands {
    /// `admin-console` flag.
    enabled: bool,
    /// `None` while configured but without a URI or shared key.
    client: Option<Arc<dyn NitrateClient>>,
    profiles: Arc<dyn NitrateProfileStore>,
    teams: Arc<dyn NitrateTeamStore>,
    /// `public-uri`, prepended to the `custom-photo` of an owned
    /// organization.
    public_uri: String,
    /// `delete-object` queue of each soft-deleted team.
    queue: String,
    /// `deletion-delay` in milliseconds.
    deletion_delay_ms: i64,
    clock: Clock,
    /// `http_session_v2.props` reader used by `check-nitrate-sso`.
    sso_sessions: Arc<dyn SsoSessionStore>,
    /// OIDC discovery used to build the organization SSO redirect.
    oidc: Arc<dyn OidcDiscovery>,
    /// One-shot token issuer for the OIDC state.
    token: Option<Token>,
    /// Organization writes of `add-team-to-organization`; absent in the
    /// read-only test routers.
    organizations: Option<Arc<dyn NitrateOrganizationStore>>,
    /// `teams/create-default-organization-team`'s feature set.
    default_team_features: Vec<String>,
    /// Organization invitation reads and deletes; absent in the read-only
    /// test routers.
    invitations: Option<Arc<dyn NitrateInvitationStore>>,
    /// Writes of `invite-to-organization`; absent in the read-only test
    /// routers.
    organization_invites: Option<Arc<dyn NitrateOrganizationInviteStore>>,
    /// Token issuer of the organization invitation, without a header when
    /// wired by the server.
    invite_token: Option<Token>,
    /// `sql:get-reassign-to`; absent in the read-only test routers.
    reassign: Option<Arc<dyn NitrateReassignStore>>,
    /// `send-renewal-email`; absent in the read-only test routers.
    renewal: Option<Arc<dyn NitrateRenewalStore>>,
    /// `notify-organization-sso-change` activation mail.
    sso_mail: Option<Arc<dyn NitrateSsoChangeStore>>,
    sso_mail_options: EmailChangeOptions,
    /// `sql:get-teams-detail`; absent in the read-only test routers.
    team_details: Option<Arc<dyn NitrateTeamDetailStore>>,
    /// `bulk-create-profiles`; absent in the read-only test routers.
    bulk_create: Option<Arc<dyn NitrateBulkCreateStore>>,
    /// `admin-console-bulk-create-profiles` flag.
    bulk_create_allowed: bool,
    /// `cf/version`'s `:main`, stored as `release-notes-viewed`.
    bulk_create_version: String,
    /// Realtime publisher of `notify-team-change`; absent in the read-only
    /// test routers.
    notifier: Option<Arc<dyn Notifier>>,
    /// `teams-per-profile` check of the default organization team.
    quotes: Option<Arc<QuoteChecker>>,
}

impl NitrateCommands {
    #[must_use]
    pub fn new(
        enabled: bool,
        client: Option<Arc<dyn NitrateClient>>,
        profiles: Arc<dyn NitrateProfileStore>,
        teams: Arc<dyn NitrateTeamStore>,
        public_uri: impl Into<String>,
        queue: impl Into<String>,
        deletion_delay: Duration,
    ) -> Self {
        Self {
            enabled,
            client,
            profiles,
            teams,
            public_uri: public_uri.into(),
            queue: queue.into(),
            deletion_delay_ms: i64::try_from(deletion_delay.as_millis()).unwrap_or(i64::MAX),
            clock: Arc::new(system_now_ms),
            sso_sessions: Arc::new(NoopSsoSessions),
            oidc: Arc::new(UnavailableOidc),
            token: None,
            organizations: None,
            default_team_features: Vec::new(),
            invitations: None,
            organization_invites: None,
            invite_token: None,
            reassign: None,
            renewal: None,
            sso_mail: None,
            sso_mail_options: EmailChangeOptions::default(),
            team_details: None,
            bulk_create: None,
            bulk_create_allowed: false,
            bulk_create_version: "0.0".to_owned(),
            notifier: None,
            quotes: None,
        }
    }

    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Wire the session props reader, OIDC discovery and state-token issuer.
    #[must_use]
    pub fn with_sso(
        mut self,
        sso_sessions: Arc<dyn SsoSessionStore>,
        oidc: Arc<dyn OidcDiscovery>,
        token: Token,
    ) -> Self {
        self.sso_sessions = sso_sessions;
        self.oidc = oidc;
        self.token = Some(token);
        self
    }

    /// Wire the organization writes of `add-team-to-organization`.
    #[must_use]
    pub fn with_organizations(
        mut self,
        organizations: Arc<dyn NitrateOrganizationStore>,
        default_team_features: Vec<String>,
    ) -> Self {
        self.organizations = Some(organizations);
        self.default_team_features = default_team_features;
        self
    }

    /// Wire the organization invitation reads and deletes of
    /// `get-organization-invitations` and the two delete commands.
    #[must_use]
    pub fn with_invitations(mut self, invitations: Arc<dyn NitrateInvitationStore>) -> Self {
        self.invitations = Some(invitations);
        self
    }

    /// Wire the writes of `invite-to-organization` and its token issuer.
    #[must_use]
    pub fn with_organization_invites(
        mut self,
        invites: Arc<dyn NitrateOrganizationInviteStore>,
        token: Token,
    ) -> Self {
        self.organization_invites = Some(invites);
        self.invite_token = Some(token.without_header());
        self
    }

    /// Wire `remove-from-organization`'s reassignment lookup.
    #[must_use]
    pub fn with_reassign(mut self, reassign: Arc<dyn NitrateReassignStore>) -> Self {
        self.reassign = Some(reassign);
        self
    }

    /// Wire `send-renewal-email`.
    #[must_use]
    pub fn with_renewal(mut self, renewal: Arc<dyn NitrateRenewalStore>) -> Self {
        self.renewal = Some(renewal);
        self
    }

    /// Wire the activation mail and report thresholds of
    /// `notify-organization-sso-change`.
    #[must_use]
    pub fn with_sso_mail(
        mut self,
        store: Arc<dyn NitrateSsoChangeStore>,
        options: EmailChangeOptions,
    ) -> Self {
        self.sso_mail = Some(store);
        self.sso_mail_options = options;
        self
    }

    /// Wire `get-teams-detail`.
    #[must_use]
    pub fn with_team_details(mut self, details: Arc<dyn NitrateTeamDetailStore>) -> Self {
        self.team_details = Some(details);
        self
    }

    /// Wire `bulk-create-profiles` and its
    /// `admin-console-bulk-create-profiles` flag.
    #[must_use]
    pub fn with_bulk_create(
        mut self,
        store: Arc<dyn NitrateBulkCreateStore>,
        allowed: bool,
        version: impl Into<String>,
    ) -> Self {
        self.bulk_create = Some(store);
        self.bulk_create_allowed = allowed;
        self.bulk_create_version = version.into();
        self
    }

    /// Wire the realtime publisher of `notify-team-change`.
    #[must_use]
    pub fn with_notifier(mut self, notifier: Arc<dyn Notifier>) -> Self {
        self.notifier = Some(notifier);
        self
    }

    /// Wire the `teams-per-profile` check of the default organization team.
    #[must_use]
    pub fn with_quotes(mut self, quotes: Option<Arc<QuoteChecker>>) -> Self {
        self.quotes = quotes;
        self
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one registration table per Nitrate command"
    )]
    pub fn register(&self, registry: &mut Registry) {
        let enabled = self.enabled;
        let client = self.client.clone();
        registry.register(
            Command::new("get-subscription-warning", move |ctx| {
                subscription_warning(enabled, client.clone(), ctx)
            })
            .params(ParamSchema::new([])),
        );

        let client = self.client.clone();
        registry.register(
            Command::new("get-nitrate-connectivity", move |_ctx| {
                connectivity(enabled, client.clone())
            })
            .params(ParamSchema::new([])),
        );

        let client = self.client.clone();
        let public_uri = self.public_uri.clone();
        registry.register(
            Command::new("get-owned-organizations-summary", move |ctx| {
                owned_organizations_summary(enabled, client.clone(), public_uri.clone(), ctx)
            })
            .params(ParamSchema::new([])),
        );

        let client = self.client.clone();
        let profiles = Arc::clone(&self.profiles);
        registry.register(
            Command::new("get-nitrate-activation-code-request", move |ctx| {
                activation_code_request(enabled, client.clone(), Arc::clone(&profiles), ctx)
            })
            .params(ParamSchema::new([])),
        );

        let client = self.client.clone();
        let profiles = Arc::clone(&self.profiles);
        registry.register(
            Command::new("redeem-nitrate-activation-code", move |ctx| {
                redeem_activation_code(enabled, client.clone(), Arc::clone(&profiles), ctx)
            })
            .params(ParamSchema::new([ParamSpec::required(
                "activation-code",
                ParamKind::Str,
            )])),
        );

        let client = self.client.clone();
        let profiles = Arc::clone(&self.profiles);
        registry.register(
            Command::new("check-organization-members", move |ctx| {
                check_organization_members(enabled, client.clone(), Arc::clone(&profiles), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("organization-id", ParamKind::Uuid),
                ParamSpec::required("emails", ParamKind::Vec(Box::new(ParamKind::Email))),
            ])),
        );

        let client = self.client.clone();
        let teams = Arc::clone(&self.teams);
        registry.register(
            Command::new("all-organization-members-in-team", move |ctx| {
                all_organization_members_in_team(enabled, client.clone(), Arc::clone(&teams), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("organization-id", ParamKind::Uuid),
            ])),
        );

        let client = self.client.clone();
        let teams = Arc::clone(&self.teams);
        registry.register(
            Command::new("all-team-members-in-organizations", move |ctx| {
                all_team_members_in_organizations(enabled, client.clone(), Arc::clone(&teams), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required(
                    "organization-ids",
                    ParamKind::Vec(Box::new(ParamKind::Uuid)),
                ),
            ])),
        );

        let client = self.client.clone();
        let teams = Arc::clone(&self.teams);
        let profiles = Arc::clone(&self.profiles);
        registry.register(
            Command::new("check-team-external-invitations", move |ctx| {
                check_team_external_invitations(
                    enabled,
                    client.clone(),
                    Arc::clone(&teams),
                    Arc::clone(&profiles),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("organization-id", ParamKind::Uuid),
            ])),
        );

        let client = self.client.clone();
        let teams = Arc::clone(&self.teams);
        registry.register(
            Command::new("get-leave-organization-summary", move |ctx| {
                get_leave_organization_summary(enabled, client.clone(), Arc::clone(&teams), ctx)
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::required("default-team-id", ParamKind::Uuid),
            ])),
        );

        if enabled {
            let client = self.client.clone();
            let teams = Arc::clone(&self.teams);
            registry.register(
                Command::new("get-remove-from-organization-summary", move |ctx| {
                    get_remove_from_organization_summary(
                        enabled,
                        client.clone(),
                        Arc::clone(&teams),
                        ctx,
                    )
                })
                .params(ParamSchema::new([
                    ParamSpec::required("profile-id", ParamKind::Uuid),
                    ParamSpec::required("organization-id", ParamKind::Uuid),
                    ParamSpec::required("default-team-id", ParamKind::Uuid),
                ])),
            );
        }

        if enabled {
            if let Some(invitations) = self.invitations.clone() {
                let client = self.client.clone();
                let public_uri = self.public_uri.clone();
                let store = Arc::clone(&invitations);
                registry.register(
                    Command::new("get-organization-invitations", move |ctx| {
                        get_organization_invitations(
                            client.clone(),
                            Arc::clone(&store),
                            public_uri.clone(),
                            ctx,
                        )
                    })
                    .params(ParamSchema::new([ParamSpec::required(
                        "organization-id",
                        ParamKind::Uuid,
                    )])),
                );

                let client = self.client.clone();
                let store = Arc::clone(&invitations);
                registry.register(
                    Command::new("delete-organization-invitations", move |ctx| {
                        delete_organization_invitations(client.clone(), Arc::clone(&store), ctx)
                    })
                    .params(ParamSchema::new([
                        ParamSpec::required("organization-id", ParamKind::Uuid),
                        ParamSpec::required("email", ParamKind::Email),
                    ])),
                );

                let client = self.client.clone();
                registry.register(
                    Command::new("delete-all-organization-invitations", move |ctx| {
                        delete_all_organization_invitations(
                            client.clone(),
                            Arc::clone(&invitations),
                            ctx,
                        )
                    })
                    .public()
                    .params(ParamSchema::new([ParamSpec::required(
                        "organization-id",
                        ParamKind::Uuid,
                    )])),
                );
            }

            if let (Some(invites), Some(token)) =
                (self.organization_invites.clone(), self.invite_token.clone())
            {
                let client = self.client.clone();
                let public_uri = self.public_uri.clone();
                let queue = self.queue.clone();
                let clock = Arc::clone(&self.clock);
                registry.register(
                    Command::new("invite-to-organization", move |ctx| {
                        invite_to_organization(
                            client.clone(),
                            Arc::clone(&invites),
                            token.clone(),
                            public_uri.clone(),
                            queue.clone(),
                            Arc::clone(&clock),
                            ctx,
                        )
                    })
                    .params(ParamSchema::new([
                        ParamSpec::required("email", ParamKind::Email),
                        ParamSpec::required("organization", ParamKind::Any),
                    ])),
                );
            }

            if let Some(reassign) = self.reassign.clone() {
                let client = self.client.clone();
                let teams = Arc::clone(&self.teams);
                let notifier = self.notifier.clone();
                let queue = self.queue.clone();
                let clock = Arc::clone(&self.clock);
                let deletion_delay_ms = self.deletion_delay_ms;
                registry.register(
                    Command::new("remove-from-organization", move |ctx| {
                        remove_from_organization(
                            enabled,
                            client.clone(),
                            Arc::clone(&teams),
                            Arc::clone(&reassign),
                            notifier.clone(),
                            queue.clone(),
                            deletion_delay_ms,
                            Arc::clone(&clock),
                            ctx,
                        )
                    })
                    .params(ParamSchema::new([
                        ParamSpec::required("profile-id", ParamKind::Uuid),
                        ParamSpec::required("organization-id", ParamKind::Uuid),
                        ParamSpec::required("organization-name", ParamKind::Str),
                        ParamSpec::required("default-team-id", ParamKind::Uuid),
                    ])),
                );
            }

            if let Some(renewal) = self.renewal.clone() {
                let public_uri = self.public_uri.clone();
                let queue = self.queue.clone();
                let clock = Arc::clone(&self.clock);
                registry.register(
                    Command::new("send-renewal-email", move |ctx| {
                        send_renewal_email(
                            Arc::clone(&renewal),
                            public_uri.clone(),
                            queue.clone(),
                            Arc::clone(&clock),
                            ctx,
                        )
                    })
                    .public()
                    .params(ParamSchema::new([
                        ParamSpec::required("profile-id", ParamKind::Uuid),
                        ParamSpec::required("user-email", ParamKind::Email),
                        ParamSpec::optional("user-name", ParamKind::Any),
                        ParamSpec::required("renewal-date", ParamKind::Str),
                        ParamSpec::required("estimated-amount", ParamKind::Any),
                        ParamSpec::required(
                            "organizations",
                            ParamKind::Vec(Box::new(ParamKind::Any)),
                        ),
                    ])),
                );
            }

            let oidc = Arc::clone(&self.oidc);
            let public_uri = self.public_uri.clone();
            registry.register(
                Command::new("check-organization-sso", move |ctx| {
                    check_organization_sso(Arc::clone(&oidc), public_uri.clone(), ctx)
                })
                .public()
                .params(ParamSchema::new([
                    ParamSpec::required("organization-id", ParamKind::Uuid),
                    ParamSpec::optional("active", ParamKind::Bool),
                    ParamSpec::optional("provider", ParamKind::Str),
                    ParamSpec::optional("client-id", ParamKind::Str),
                    ParamSpec::optional("client-secret", ParamKind::Str),
                    ParamSpec::optional("issuer", ParamKind::Str),
                ])),
            );

            if let Some(notifier) = self.notifier.clone() {
                let client = self.client.clone();
                let invitations = self.invitations.clone();
                let sso_mail = self.sso_mail.clone();
                let sso_sessions = Arc::clone(&self.sso_sessions);
                let public_uri = self.public_uri.clone();
                let queue = self.queue.clone();
                let options = self.sso_mail_options;
                let clock = Arc::clone(&self.clock);
                registry.register(
                    Command::new("notify-organization-sso-change", move |ctx| {
                        notify_organization_sso_change(
                            client.clone(),
                            invitations.clone(),
                            sso_mail.clone(),
                            Arc::clone(&sso_sessions),
                            notifier.clone(),
                            public_uri.clone(),
                            queue.clone(),
                            options,
                            Arc::clone(&clock),
                            ctx,
                        )
                    })
                    .public()
                    .params(ParamSchema::new([
                        ParamSpec::required("organization-id", ParamKind::Uuid),
                        ParamSpec::required("updated-props", ParamKind::Bool),
                        ParamSpec::required("announce-activation", ParamKind::Bool),
                    ])),
                );
            }
        }

        if let Some(bulk_create) = self.bulk_create.clone() {
            let allowed = self.bulk_create_allowed;
            let version = self.bulk_create_version.clone();
            let clock = Arc::clone(&self.clock);
            registry.register(
                Command::new("bulk-create-profiles", move |ctx| {
                    bulk_create_profiles(
                        allowed,
                        Arc::clone(&bulk_create),
                        version.clone(),
                        Arc::clone(&clock),
                        ctx,
                    )
                })
                .public()
                .params(ParamSchema::new([
                    ParamSpec::required("password", ParamKind::Str),
                    ParamSpec::required("emails", ParamKind::Vec(Box::new(ParamKind::Email))),
                ])),
            );
        }

        if enabled {
            if let Some(details) = self.team_details.clone() {
                let client = self.client.clone();
                let public_uri = self.public_uri.clone();
                registry.register(
                    Command::new("get-teams-detail", move |ctx| {
                        get_teams_detail(
                            client.clone(),
                            Arc::clone(&details),
                            public_uri.clone(),
                            ctx,
                        )
                    })
                    .params(ParamSchema::new([ParamSpec::required(
                        "organization-id",
                        ParamKind::Uuid,
                    )])),
                );
            }
        }

        if enabled {
            if let Some(notifier) = self.notifier.clone() {
                let team_notifier = Arc::clone(&notifier);
                registry.register(
                    Command::new("notify-team-change", move |ctx| {
                        notify_team_change(Arc::clone(&team_notifier), ctx)
                    })
                    .public()
                    .params(ParamSchema::new([
                        ParamSpec::required("id", ParamKind::Uuid),
                        ParamSpec::required("organization", ParamKind::Any),
                        ParamSpec::optional("is-your-penpot", ParamKind::Bool),
                    ])),
                );

                let client = self.client.clone();
                let teams = Arc::clone(&self.teams);
                let deletion_notifier = Arc::clone(&notifier);
                let clock = Arc::clone(&self.clock);
                let queue = self.queue.clone();
                let deletion_delay_ms = self.deletion_delay_ms;
                registry.register(
                    Command::new("notify-organization-deletion", move |ctx| {
                        notify_organization_deletion(
                            client.clone(),
                            Arc::clone(&teams),
                            Arc::clone(&deletion_notifier),
                            queue.clone(),
                            deletion_delay_ms,
                            clock(),
                            ctx,
                        )
                    })
                    .public()
                    .params(ParamSchema::new([ParamSpec::required(
                        "organization-id",
                        ParamKind::Uuid,
                    )])),
                );

                let client = self.client.clone();
                let teams = Arc::clone(&self.teams);
                let user_notifier = Arc::clone(&notifier);
                let clock = Arc::clone(&self.clock);
                let queue = self.queue.clone();
                let deletion_delay_ms = self.deletion_delay_ms;
                registry.register(
                    Command::new("notify-user-organizations-deletion", move |ctx| {
                        notify_user_organizations_deletion(
                            client.clone(),
                            Arc::clone(&teams),
                            Arc::clone(&user_notifier),
                            queue.clone(),
                            deletion_delay_ms,
                            clock(),
                            ctx,
                        )
                    })
                    .params(ParamSchema::new([ParamSpec::required(
                        "profile-id",
                        ParamKind::Uuid,
                    )])),
                );
            }
        }

        let client = self.client.clone();
        let teams = Arc::clone(&self.teams);
        let notifier = self.notifier.clone();
        registry.register(
            Command::new("remove-team-from-organization", move |ctx| {
                remove_team_from_organization(
                    enabled,
                    client.clone(),
                    Arc::clone(&teams),
                    notifier.clone(),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("organization-id", ParamKind::Uuid),
                ParamSpec::required("organization-name", ParamKind::Str),
            ])),
        );

        let client = self.client.clone();
        let teams = Arc::clone(&self.teams);
        let profiles = Arc::clone(&self.profiles);
        let organizations = self.organizations.clone();
        let features = self.default_team_features.clone();
        let clock = Arc::clone(&self.clock);
        let quotes = self.quotes.clone();
        let notifier = self.notifier.clone();
        let public_uri = self.public_uri.clone();
        registry.register(
            Command::new("add-team-to-organization", move |ctx| {
                add_team_to_organization(
                    enabled,
                    client.clone(),
                    Arc::clone(&teams),
                    Arc::clone(&profiles),
                    organizations.clone(),
                    notifier.clone(),
                    &features,
                    Arc::clone(&clock),
                    quotes.clone(),
                    &public_uri,
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("organization-id", ParamKind::Uuid),
            ])),
        );

        let client = self.client.clone();
        let teams = Arc::clone(&self.teams);
        let queue = self.queue.clone();
        let deletion_delay_ms = self.deletion_delay_ms;
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("leave-organization", move |ctx| {
                leave_organization(
                    enabled,
                    client.clone(),
                    Arc::clone(&teams),
                    &queue,
                    deletion_delay_ms,
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("id", ParamKind::Uuid),
                ParamSpec::required("name", ParamKind::Str),
                ParamSpec::required("default-team-id", ParamKind::Uuid),
                ParamSpec::required("teams-to-delete", ParamKind::Vec(Box::new(ParamKind::Uuid))),
                ParamSpec::required("teams-to-leave", ParamKind::Vec(Box::new(ParamKind::Any))),
            ])),
        );

        let client = self.client.clone();
        let teams = Arc::clone(&self.teams);
        let sso_sessions = Arc::clone(&self.sso_sessions);
        let oidc = Arc::clone(&self.oidc);
        let token = self.token.clone();
        let public_uri = self.public_uri.clone();
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("check-nitrate-sso", move |ctx| {
                check_nitrate_sso(
                    enabled,
                    client.clone(),
                    Arc::clone(&teams),
                    Arc::clone(&sso_sessions),
                    Arc::clone(&oidc),
                    token.clone(),
                    &public_uri,
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::optional("team-id", ParamKind::Uuid),
                ParamSpec::optional("organization-id", ParamKind::Uuid),
                ParamSpec::required("url", ParamKind::Uri),
            ])),
        );
    }
}

fn subscription_warning(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        if !enabled {
            return Ok(CommandResult::ok(Value::Nil));
        }
        let Some(client) = client else {
            return Err(not_configured());
        };
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let warning = client.subscription_warning(profile_id).await?;
        Ok(CommandResult::ok(match warning {
            None => Value::Nil,
            Some(warning) => warning_value(&warning),
        }))
    })
}

fn connectivity(enabled: bool, client: Option<Arc<dyn NitrateClient>>) -> HandlerFuture {
    Box::pin(async move {
        if !enabled {
            return Ok(CommandResult::ok(Value::Nil));
        }
        let Some(client) = client else {
            return Err(not_configured());
        };
        Ok(CommandResult::ok(match client.connectivity().await? {
            None => Value::Nil,
            Some(connectivity) => {
                Value::map([(Value::kw("licenses"), Value::Bool(connectivity.licenses))])
            }
        }))
    })
}

fn owned_organizations_summary(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    public_uri: String,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        if !enabled {
            return Ok(CommandResult::ok(Value::Array(Vec::new())));
        }
        let Some(client) = client else {
            return Err(not_configured());
        };
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let organizations = client
            .owned_organizations_summary(profile_id)
            .await?
            .unwrap_or_default();
        Ok(CommandResult::ok(Value::Array(
            organizations
                .iter()
                .map(|organization| organization_value(organization, &public_uri))
                .collect(),
        )))
    })
}

fn not_configured() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("nitrate-not-configured")),
        (
            Value::kw("hint"),
            Value::str(
                "admin console is not configured; refer to the documentation to complete \
                 the setup",
            ),
        ),
    ]))
}

fn organization_value(organization: &OwnedOrganizationSummary, public_uri: &str) -> Value {
    let mut entries = vec![
        (Value::kw("id"), Value::Uuid(organization.id)),
        (Value::kw("name"), Value::str(organization.name.clone())),
        (Value::kw("slug"), Value::str(organization.slug.clone())),
        (
            Value::kw("team-count"),
            Value::Integer(organization.team_count),
        ),
        (
            Value::kw("member-count"),
            Value::Integer(organization.member_count),
        ),
    ];
    if let Some(avatar) = &organization.avatar_bg_url {
        entries.push((Value::kw("avatar-bg-url"), Value::str(avatar.clone())));
    }
    if let Some(logo) = organization.logo_id {
        entries.push((Value::kw("logo-id"), Value::Uuid(logo)));
        entries.push((
            Value::kw("custom-photo"),
            Value::str(public_asset_uri(public_uri, &logo.to_string())),
        ));
    }
    Value::map(entries)
}

/// `generate-public-uri "assets/by-id/" <logo-id>`.
fn public_asset_uri(public_uri: &str, id: &str) -> String {
    let base = public_uri.trim_end_matches('/');
    format!("{base}/assets/by-id/{id}")
}

/// File name of `get-nitrate-activation-code-request`.
const ACTIVATION_CODE_REQUEST_FILENAME: &str = "penpot-activation-code-request.txt";

fn activation_code_request(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    profiles: Arc<dyn NitrateProfileStore>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let email = profiles.profile_email(profile_id).await?;
        // `nitrate/call` answers nil while the flag is off, and the command
        // turns that into the identity error.
        if !enabled {
            return Err(identity_unavailable());
        }
        let Some(client) = client else {
            return Err(not_configured());
        };
        let Some(identity) = client.identity().await? else {
            return Err(identity_unavailable());
        };
        let document = serde_json::json!({
            "nitrateId": identity.nitrate_id,
            "publicKey": identity.public_key,
            "email": email,
            "iat": now_seconds(),
        });
        let encoded =
            base64::engine::general_purpose::STANDARD.encode(document.to_string().as_bytes());
        Ok(CommandResult::text(encoded)
            .with_header("content-type", "text/plain")
            .with_header(
                "content-disposition",
                format!("attachment; filename=\"{ACTIVATION_CODE_REQUEST_FILENAME}\""),
            ))
    })
}

fn redeem_activation_code(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    profiles: Arc<dyn NitrateProfileStore>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let Some(code) = ctx.param("activation-code").and_then(Value::as_str) else {
            return Err(params_validation());
        };
        let code = code.to_owned();
        let email = profiles.profile_email(profile_id).await?;
        if !enabled {
            return Err(invalid_activation_code());
        }
        let Some(client) = client else {
            return Err(not_configured());
        };
        let result = client
            .redeem_activation_code(&code, profile_id, email.as_deref())
            .await
            .map_err(map_redeem_error)?;
        let Some(cancel_at) = result else {
            return Err(invalid_activation_code());
        };
        Ok(CommandResult::ok(Value::map([(
            Value::kw("cancel-at"),
            cancel_at.map_or(Value::Nil, Value::Instant),
        )])))
    })
}

fn identity_unavailable() -> Cause {
    cause(
        "validation",
        "nitrate-identity-unavailable",
        Some("Unable to retrieve nitrate identity"),
    )
}

/// `app.nitrate/assert-membership`: a missing organization answers
/// `organization-does-not-exist`, and a known organization the profile does
/// not belong to answers `user-doesnt-belong-organization`.
async fn assert_membership(
    client: &dyn NitrateClient,
    profile_id: Uuid,
    organization_id: Uuid,
) -> Result<(), Cause> {
    let membership = client
        .organization_membership(profile_id, organization_id)
        .await?;
    match membership {
        None => Err(organization_does_not_exist()),
        Some(membership) if membership.organization_id.is_none() => {
            Err(organization_does_not_exist())
        }
        Some(membership) if !membership.is_member => {
            Err(cause("validation", "user-doesnt-belong-organization", None))
        }
        Some(_) => Ok(()),
    }
}

fn organization_does_not_exist() -> Cause {
    cause("validation", "organization-does-not-exist", None)
}

fn check_organization_members(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    profiles: Arc<dyn NitrateProfileStore>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        if !enabled {
            return Ok(CommandResult::ok(Value::map([])));
        }
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let Some(client) = client else {
            return Err(not_configured());
        };
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let emails: Vec<String> = ctx
            .param("emails")
            .and_then(Value::items)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect();

        assert_membership(client.as_ref(), profile_id, organization_id).await?;

        let by_email: HashMap<String, Uuid> = profiles
            .profile_ids_by_emails(&emails)
            .await?
            .into_iter()
            .collect();
        // A missing or unusable member list behaves like Clojure's
        // `(into #{} nil)`: every address answers false.
        let member_ids: HashSet<Uuid> = client
            .organization_members(organization_id)
            .await?
            .unwrap_or_default()
            .into_iter()
            .collect();

        Ok(CommandResult::ok(Value::map(emails.iter().map(|email| {
            let is_member = by_email
                .get(email)
                .is_some_and(|profile_id| member_ids.contains(profile_id));
            (Value::str(email.clone()), Value::Bool(is_member))
        }))))
    })
}

fn insufficient_permissions() -> Cause {
    cause("validation", "insufficient-permissions", None)
}

fn all_organization_members_in_team(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    teams: Arc<dyn NitrateTeamStore>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        if !enabled {
            return Ok(CommandResult::ok(Value::Bool(false)));
        }
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let Some(team_id) = ctx.param("team-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };

        let flags = teams.team_permissions(profile_id, team_id).await?;
        let allowed = flags.is_some_and(|flags| flags.is_owner || flags.is_admin);
        if !allowed {
            return Err(insufficient_permissions());
        }

        let Some(client) = client else {
            return Err(not_configured());
        };
        assert_membership(client.as_ref(), profile_id, organization_id).await?;

        let organization_member_ids: HashSet<Uuid> = client
            .organization_members(organization_id)
            .await?
            .unwrap_or_default()
            .into_iter()
            .collect();
        let team_member_ids: HashSet<Uuid> =
            teams.team_member_ids(team_id).await?.into_iter().collect();
        Ok(CommandResult::ok(Value::Bool(
            organization_member_ids
                .iter()
                .all(|profile_id| team_member_ids.contains(profile_id)),
        )))
    })
}

fn all_team_members_in_organizations(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    teams: Arc<dyn NitrateTeamStore>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        if !enabled {
            return Ok(CommandResult::ok(Value::map([])));
        }
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let Some(team_id) = ctx.param("team-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let organization_ids: Vec<Uuid> = ctx
            .param("organization-ids")
            .and_then(Value::items)
            .unwrap_or_default()
            .into_iter()
            .filter_map(Value::as_uuid)
            .collect();

        let flags = teams.team_permissions(profile_id, team_id).await?;
        let allowed = flags.is_some_and(|flags| flags.is_owner || flags.is_admin);
        if !allowed {
            return Err(insufficient_permissions());
        }

        let Some(client) = client else {
            return Err(not_configured());
        };
        let team_member_ids: HashSet<Uuid> =
            teams.team_member_ids(team_id).await?.into_iter().collect();

        // Clojure validates every membership before it fetches any member
        // list, so one bad organization fails the whole call.
        for organization_id in &organization_ids {
            assert_membership(client.as_ref(), profile_id, *organization_id).await?;
        }

        let mut entries = Vec::with_capacity(organization_ids.len());
        for organization_id in organization_ids {
            let organization_member_ids: HashSet<Uuid> = client
                .organization_members(organization_id)
                .await?
                .unwrap_or_default()
                .into_iter()
                .collect();
            entries.push((
                Value::Uuid(organization_id),
                Value::Bool(
                    team_member_ids
                        .iter()
                        .all(|profile_id| organization_member_ids.contains(profile_id)),
                ),
            ));
        }
        Ok(CommandResult::ok(Value::map(entries)))
    })
}

/// `get-external-invitation-info`: pending team invitations whose recipient is
/// not an organization member. When the organization allows anybody to join a
/// team, the check answers `allows-anybody` without looking at invitations.
fn check_team_external_invitations(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    teams: Arc<dyn NitrateTeamStore>,
    profiles: Arc<dyn NitrateProfileStore>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        if !enabled {
            return Ok(CommandResult::ok(external_invitations_value(false, false)));
        }
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let Some(team_id) = ctx.param("team-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };

        let flags = teams.team_permissions(profile_id, team_id).await?;
        let allowed = flags.is_some_and(|flags| flags.is_owner || flags.is_admin);
        if !allowed {
            return Err(insufficient_permissions());
        }

        let Some(client) = client else {
            return Err(not_configured());
        };
        assert_membership(client.as_ref(), profile_id, organization_id).await?;

        // A missing permissions payload folds to the defaults, where
        // `new-team-members` is `"anyone"`.
        let permissions = client.organization_permissions(organization_id).await?;
        let allows_anybody = permissions
            .as_ref()
            .is_none_or(OrganizationPermissions::allows_anybody);
        if allows_anybody {
            return Ok(CommandResult::ok(external_invitations_value(false, true)));
        }

        let emails = teams.team_invitation_emails(team_id).await?;
        if emails.is_empty() {
            return Ok(CommandResult::ok(external_invitations_value(false, false)));
        }
        let by_email: HashMap<String, Uuid> = profiles
            .profile_ids_by_emails(&emails)
            .await?
            .into_iter()
            .collect();
        let organization_member_ids: HashSet<Uuid> = client
            .organization_members(organization_id)
            .await?
            .unwrap_or_default()
            .into_iter()
            .collect();
        let member_emails: HashSet<&str> = by_email
            .iter()
            .filter(|(_, profile_id)| organization_member_ids.contains(profile_id))
            .map(|(email, _)| email.as_str())
            .collect();
        let has_external = emails
            .iter()
            .any(|email| !member_emails.contains(email.as_str()));
        Ok(CommandResult::ok(external_invitations_value(
            has_external,
            false,
        )))
    })
}

fn external_invitations_value(has_external: bool, allows_anybody: bool) -> Value {
    Value::map([
        (
            Value::kw("has-external-invitations"),
            Value::Bool(has_external),
        ),
        (Value::kw("allows-anybody"), Value::Bool(allows_anybody)),
    ])
}

fn not_valid_teams() -> Cause {
    cause("validation", "not-valid-teams", None)
}

struct ValidTeams {
    to_delete_ids: Vec<Uuid>,
    to_transfer: Vec<NitrateTeamRow>,
    to_exit: Vec<NitrateTeamRow>,
    default_team: Option<NitrateTeamRow>,
}

/// `calculate-valid-teams`: the default team must be one of the caller's
/// organization teams. Owned teams with one member are deletable, owned teams
/// with more are transferable, and other teams with more than one member are
/// exit-only.
fn calculate_valid_teams(teams: &[NitrateTeamRow], default_team_id: Uuid) -> ValidTeams {
    let default_team = teams
        .iter()
        .find(|team| team.id == default_team_id)
        .cloned();
    let mut to_delete_ids = Vec::new();
    let mut to_transfer = Vec::new();
    let mut to_exit = Vec::new();
    for team in teams.iter().filter(|team| team.id != default_team_id) {
        if team.is_owner && team.member_count == 1 {
            to_delete_ids.push(team.id);
        } else if team.is_owner && team.member_count > 1 {
            to_transfer.push(team.clone());
        } else if !team.is_owner && team.member_count > 1 {
            to_exit.push(team.clone());
        }
    }
    ValidTeams {
        to_delete_ids,
        to_transfer,
        to_exit,
        default_team,
    }
}

struct LeavePlan {
    deletable_team_ids: Vec<Uuid>,
    detach_team_ids: Vec<Uuid>,
    keep_default_team: bool,
}

/// `build-leave-organization-plan`: only teams without live files can be
/// deleted; the rest are detached. A default team with files is always kept
/// and detached.
fn build_leave_plan(
    file_counts: &HashMap<Uuid, i64>,
    default_team_id: Uuid,
    teams_to_delete: &[Uuid],
) -> LeavePlan {
    let has_files = |id: Uuid| file_counts.get(&id).is_some_and(|count| *count > 0);
    let deletable_team_ids = teams_to_delete
        .iter()
        .copied()
        .filter(|id| !has_files(*id))
        .collect();
    let mut detach_team_ids: Vec<Uuid> = teams_to_delete
        .iter()
        .copied()
        .filter(|id| has_files(*id))
        .collect();
    if has_files(default_team_id) {
        detach_team_ids.push(default_team_id);
    }
    LeavePlan {
        deletable_team_ids,
        detach_team_ids,
        keep_default_team: has_files(default_team_id),
    }
}

fn team_member_value(row: &NitrateTeamMemberRow) -> Value {
    Value::map([
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("name"), Value::str(row.name.clone())),
        (Value::kw("email"), Value::str(row.email.clone())),
        (Value::kw("is-admin"), Value::Bool(row.is_admin)),
    ])
}

fn count_value(count: usize) -> Value {
    Value::Integer(i64::try_from(count).unwrap_or(i64::MAX))
}

/// `get-leave-organization-summary`: the leave plan shown before a member
/// leaves an organization.
fn get_leave_organization_summary(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    teams: Arc<dyn NitrateTeamStore>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let Some(organization_id) = ctx.param("id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(default_team_id) = ctx.param("default-team-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let (valid, plan) = leave_state(
            enabled,
            client.as_ref(),
            teams.as_ref(),
            profile_id,
            organization_id,
            default_team_id,
        )
        .await?;
        let Some(client) = client else {
            return Err(not_configured());
        };

        let membership = client
            .organization_membership(profile_id, organization_id)
            .await?;
        let organization_members = client
            .organization_members(organization_id)
            .await?
            .unwrap_or_default();

        let transfer_ids: Vec<Uuid> = valid.to_transfer.iter().map(|team| team.id).collect();
        let member_rows = teams.team_member_rows(&transfer_ids).await?;
        Ok(CommandResult::ok(leave_summary_value(
            &valid,
            &plan,
            &member_rows,
            profile_id,
            membership.and_then(|membership| membership.created_at),
            organization_members.len(),
        )))
    })
}

/// The organization read, valid-team split and file-aware plan that
/// `get-leave-organization-summary` and
/// `get-remove-from-organization-summary` share.
async fn leave_state(
    enabled: bool,
    client: Option<&Arc<dyn NitrateClient>>,
    teams: &dyn NitrateTeamStore,
    profile_id: Uuid,
    organization_id: Uuid,
    default_team_id: Uuid,
) -> Result<(ValidTeams, LeavePlan), Cause> {
    if !enabled {
        // `nitrate/call` returns nil with the flag off, so `get-valid-teams`
        // never finds a valid default team.
        return Err(not_valid_teams());
    }
    let Some(client) = client else {
        return Err(not_configured());
    };
    let organization_team_ids: Vec<Uuid> = client
        .organization_summary(organization_id)
        .await?
        .map(|summary| summary.teams.into_iter().map(|team| team.id).collect())
        .unwrap_or_default();
    let organization_teams = teams
        .organization_teams_for_profile(profile_id, &organization_team_ids)
        .await?;
    let valid = calculate_valid_teams(&organization_teams, default_team_id);
    if valid.default_team.is_none() {
        return Err(not_valid_teams());
    }
    let mut plan_input = valid.to_delete_ids.clone();
    plan_input.push(default_team_id);
    let file_counts = teams.team_file_counts(&plan_input).await?;
    let plan = build_leave_plan(&file_counts, default_team_id, &valid.to_delete_ids);
    Ok((valid, plan))
}

/// `get-remove-from-organization-summary`: the four counts Nitrate shows
/// before removing a user, computed for the target `profile-id` rather
/// than the caller.
fn get_remove_from_organization_summary(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    teams: Arc<dyn NitrateTeamStore>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(profile_id) = ctx.param("profile-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(default_team_id) = ctx.param("default-team-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let (valid, plan) = leave_state(
            enabled,
            client.as_ref(),
            teams.as_ref(),
            profile_id,
            organization_id,
            default_team_id,
        )
        .await?;
        Ok(CommandResult::ok(Value::map([
            (
                Value::kw("teams-to-delete"),
                count_value(plan.deletable_team_ids.len()),
            ),
            (
                Value::kw("teams-to-transfer"),
                count_value(valid.to_transfer.len()),
            ),
            (Value::kw("teams-to-exit"), count_value(valid.to_exit.len())),
            (
                Value::kw("teams-to-detach"),
                count_value(plan.detach_team_ids.len()),
            ),
        ])))
    })
}

/// `noh/get-organization-team-ids`: team ids from the Nitrate summary;
/// an unconfigured client reads as an empty set, like `nitrate/call`
/// returning nil.
async fn organization_team_ids(
    client: Option<&Arc<dyn NitrateClient>>,
    organization_id: Uuid,
) -> Result<Vec<Uuid>, Cause> {
    let Some(client) = client else {
        return Ok(Vec::new());
    };
    Ok(client
        .organization_summary(organization_id)
        .await?
        .map(|summary| summary.teams.into_iter().map(|team| team.id).collect())
        .unwrap_or_default())
}

/// `get-organization-invitations`: valid invitations of the organization
/// and its teams, at most one per email.
fn get_organization_invitations(
    client: Option<Arc<dyn NitrateClient>>,
    invitations: Arc<dyn NitrateInvitationStore>,
    public_uri: String,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let team_ids = organization_team_ids(client.as_ref(), organization_id).await?;
        let rows = invitations
            .organization_invitations(organization_id, &team_ids)
            .await?;
        let entries: Vec<Value> = rows
            .into_iter()
            .map(|row| {
                let mut fields = vec![
                    (Value::kw("id"), Value::Uuid(row.id)),
                    (
                        Value::kw("organization-id"),
                        row.organization_id.map_or(Value::Nil, Value::Uuid),
                    ),
                    (Value::kw("email"), Value::str(row.email)),
                    (Value::kw("sent-at"), Value::Instant(row.sent_at_ms)),
                    (Value::kw("name"), row.name.map_or(Value::Nil, Value::str)),
                    (
                        Value::kw("profile-id"),
                        row.profile_id.map_or(Value::Nil, Value::Uuid),
                    ),
                ];
                if let Some(photo_id) = row.photo_id {
                    fields.push((
                        Value::kw("photo-url"),
                        Value::str(public_asset_uri(&public_uri, &photo_id.to_string())),
                    ));
                }
                Value::map(fields)
            })
            .collect();
        Ok(CommandResult::ok(Value::List(entries)))
    })
}

/// `delete-organization-invitations`: drop one email's organization and
/// team invitations.
fn delete_organization_invitations(
    client: Option<Arc<dyn NitrateClient>>,
    invitations: Arc<dyn NitrateInvitationStore>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(email) = ctx.param("email").and_then(Value::as_str) else {
            return Err(params_validation());
        };
        let email = crate::commands::auth::clean_email(email);
        let team_ids = organization_team_ids(client.as_ref(), organization_id).await?;
        invitations
            .delete_organization_invitations(organization_id, &email, &team_ids)
            .await?;
        Ok(CommandResult::empty())
    })
}

/// `send-renewal-email`: render the Enterprise renewal notice and queue it.
/// The command is public like its Clojure counterpart, which relies on the
/// management router for access control.
fn send_renewal_email(
    store: Arc<dyn NitrateRenewalStore>,
    public_uri: String,
    queue: String,
    clock: Clock,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(profile_id) = ctx.param("profile-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(user_email) = ctx.param("user-email").and_then(Value::as_str) else {
            return Err(params_validation());
        };
        let Some(renewal_date) = ctx.param("renewal-date").and_then(Value::as_str) else {
            return Err(params_validation());
        };
        let Some(amount) = ctx.param("estimated-amount").and_then(Value::as_f64) else {
            return Err(params_validation());
        };
        let Some(organizations) = ctx.param("organizations").and_then(Value::items) else {
            return Err(params_validation());
        };
        let mut names = Vec::with_capacity(organizations.len());
        for organization in organizations {
            let Some(name) = organization
                .get_kw("name")
                .or_else(|| organization.get(&Value::str("name")))
                .and_then(Value::as_str)
            else {
                return Err(params_validation());
            };
            names.push(name.to_owned());
        }
        // `nil` asks for the account owner's name; an explicit string,
        // including "", is used as given after a trim.
        let user_name = match ctx.param("user-name") {
            None | Some(Value::Nil) => store
                .profile_fullname(profile_id)
                .await?
                .unwrap_or_default(),
            Some(Value::Str(name)) => name.trim().to_owned(),
            Some(_) => return Err(params_validation()),
        };

        let amount = format!("${amount:.2}");
        let rendered = render_renewal_notice(&RenewalNoticeEmail {
            public_uri: public_uri.trim_end_matches('/'),
            user_name: &user_name,
            renewal_date,
            estimated_amount: &amount,
            organizations: &names,
        });
        let mail = Value::map([
            (Value::kw("id"), Value::str("renewal-notice")),
            (Value::kw("to"), Value::str(user_email)),
            (Value::kw("subject"), Value::str(rendered.subject.trim())),
            (
                Value::kw("body"),
                Value::map([
                    (Value::str("text/plain"), Value::str(rendered.text)),
                    (Value::str("text/html"), Value::str(rendered.html)),
                ]),
            ),
        ]);
        store.enqueue_mail(mail, &queue, (clock)()).await?;
        Ok(CommandResult::empty())
    })
}

/// `check-organization-sso`: report whether the Nitrate-supplied SSO config
/// discovers and its client credentials are accepted. Every failure is a
/// `false`, like the Clojure `catch Throwable`.
fn check_organization_sso(
    oidc: Arc<dyn OidcDiscovery>,
    public_uri: String,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let active = match ctx.param("active") {
            None | Some(Value::Nil) => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => return Err(params_validation()),
        };
        let optional = |name: &str| -> Result<Option<String>, Cause> {
            match ctx.param(name) {
                None | Some(Value::Nil) => Ok(None),
                Some(Value::Str(value)) => Ok(Some(value.clone())),
                Some(_) => Err(params_validation()),
            }
        };
        let sso = OrganizationSso {
            organization_id,
            active,
            provider: optional("provider")?,
            client_id: optional("client-id")?,
            client_secret: optional("client-secret")?,
            issuer: optional("issuer")?,
        };
        let issuer_ok = sso
            .issuer
            .as_deref()
            .map(str::trim)
            .is_some_and(|issuer| !issuer.is_empty() && safe_sso_url(issuer));
        let valid = issuer_ok
            && oidc
                .validate_organization_sso(&sso, &public_uri)
                .await
                .unwrap_or(false);
        Ok(CommandResult::ok(Value::map([(
            Value::kw("valid"),
            Value::Bool(valid),
        )])))
    })
}

/// `notify-organization-sso-change`: drop stale organization sessions, tell
/// the organization topic, and optionally announce the new SSO gate to
/// members and pending invitees.
#[allow(
    clippy::too_many_arguments,
    reason = "the command needs the Nitrate, session, mail and bus boundaries"
)]
fn notify_organization_sso_change(
    client: Option<Arc<dyn NitrateClient>>,
    invitations: Option<Arc<dyn NitrateInvitationStore>>,
    sso_mail: Option<Arc<dyn NitrateSsoChangeStore>>,
    sso_sessions: Arc<dyn SsoSessionStore>,
    notifier: Arc<dyn Notifier>,
    public_uri: String,
    queue: String,
    options: EmailChangeOptions,
    clock: Clock,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let updated_props = match ctx.param("updated-props") {
            Some(Value::Bool(value)) => *value,
            _ => return Err(params_validation()),
        };
        let announce_activation = match ctx.param("announce-activation") {
            Some(Value::Bool(value)) => *value,
            _ => return Err(params_validation()),
        };

        if updated_props {
            sso_sessions
                .clear_organization_sso_sessions(organization_id)
                .await?;
        }

        notifier
            .publish(
                organization_id,
                notify::message([
                    (Value::kw("type"), Value::kw("organization-change-sso")),
                    (Value::kw("organization-id"), Value::Uuid(organization_id)),
                ]),
            )
            .await;

        if announce_activation {
            if let (Some(client), Some(invitations), Some(sso_mail)) =
                (client, invitations, sso_mail)
            {
                send_organization_setup_sso_emails(
                    client.as_ref(),
                    invitations.as_ref(),
                    sso_mail.as_ref(),
                    organization_id,
                    &public_uri,
                    &queue,
                    options,
                    (clock)(),
                )
                .await?;
            }
        }

        Ok(CommandResult::empty())
    })
}

/// `send-organization-setup-sso-emails!`: organization members plus pending
/// organization and team invitees, filtered through `allow-send-emails?`.
#[allow(
    clippy::too_many_arguments,
    reason = "the helper mirrors the Clojure recipient pipeline"
)]
async fn send_organization_setup_sso_emails(
    client: &dyn NitrateClient,
    invitations: &dyn NitrateInvitationStore,
    mail_store: &dyn NitrateSsoChangeStore,
    organization_id: Uuid,
    public_uri: &str,
    queue: &str,
    options: EmailChangeOptions,
    now_ms: i64,
) -> Result<(), Cause> {
    let Some(summary) = client.organization_summary(organization_id).await? else {
        return Ok(());
    };
    let member_ids = client
        .organization_members(organization_id)
        .await?
        .unwrap_or_default();
    let team_ids: Vec<Uuid> = summary.teams.iter().map(|team| team.id).collect();

    let member_emails = mail_store.profile_emails_by_ids(&member_ids).await?;
    let invitation_emails = invitations
        .organization_invitations(organization_id, &team_ids)
        .await?
        .into_iter()
        .map(|invitation| invitation.email);

    let mut recipients = BTreeMap::new();
    for email in member_emails.into_iter().chain(invitation_emails) {
        recipients.entry(email.to_lowercase()).or_insert(email);
    }
    let emails: Vec<String> = recipients.into_values().collect();
    let profiles = mail_store
        .profiles_by_emails(
            &emails,
            options.complaint_max_age_ms,
            options.bounce_max_age_ms,
        )
        .await?;
    let profiles: HashMap<String, SsoMailProfile> = profiles
        .into_iter()
        .map(|profile| (profile.email.to_lowercase(), profile))
        .collect();

    let rendered = render_organization_setup_sso(&OrganizationSetupSsoEmail {
        public_uri: public_uri.trim_end_matches('/'),
        organization_name: &summary.name,
    });
    for email in emails {
        let should_send = profiles.get(&email.to_lowercase()).is_none_or(|profile| {
            !profile.is_muted
                && profile.complaints < options.complaint_threshold
                && profile.bounces < options.bounce_threshold
        });
        if !should_send {
            continue;
        }
        let mail = Value::map([
            (Value::kw("id"), Value::str("organization-setup-sso")),
            (Value::kw("to"), Value::str(email)),
            (Value::kw("subject"), Value::str(rendered.subject.trim())),
            (
                Value::kw("body"),
                Value::map([
                    (Value::str("text/plain"), Value::str(rendered.text.clone())),
                    (Value::str("text/html"), Value::str(rendered.html.clone())),
                ]),
            ),
        ]);
        mail_store.enqueue_mail(mail, queue, now_ms).await?;
    }
    Ok(())
}

/// `bulk-create-profiles`: create already-active accounts that share one
/// password, skipping addresses that already have a profile.
fn bulk_create_profiles(
    allowed: bool,
    store: Arc<dyn NitrateBulkCreateStore>,
    version: String,
    clock: Clock,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        if !allowed {
            return Err(cause(
                "restriction",
                "bulk-create-profiles-not-allowed",
                Some("Bulk profile creation is disabled by config."),
            ));
        }
        let Some(password) = ctx.param("password").and_then(Value::as_str) else {
            return Err(params_validation());
        };
        if password.trim().is_empty() || password.encode_utf16().count() > PASSWORD_MAX {
            return Err(params_validation());
        }
        let Some(Value::List(values)) = ctx.param("emails") else {
            return Err(params_validation());
        };
        let mut emails = Vec::with_capacity(values.len());
        for value in values {
            let Some(text) = value.as_str() else {
                return Err(params_validation());
            };
            emails.push(clean_email(text));
        }

        let hash = password::derive(password).map_err(|error| {
            Cause::other(format!("could not derive the password hash: {error}"))
        })?;
        let now_ms = (clock)();
        let mut created = Vec::new();
        let mut skipped = Vec::new();
        for email in emails {
            if store.profile_by_email(&email).await?.is_some() {
                skipped.push(email);
                continue;
            }
            let fullname = email.split('@').next().unwrap_or_default().to_owned();
            store
                .create_active_profile(
                    NewProfile {
                        id: Uuid::new_v4(),
                        email: email.clone(),
                        fullname,
                        password_hash: hash.clone(),
                        props: profile_props(
                            &Value::map([(Value::kw("onboarding-viewed"), Value::Bool(true))]),
                            &version,
                        ),
                        is_active: true,
                        backend: "penpot".to_owned(),
                    },
                    now_ms,
                )
                .await?;
            created.push(email);
        }

        let vector =
            |values: Vec<String>| Value::List(values.into_iter().map(Value::str).collect());
        Ok(CommandResult::ok(Value::map([
            (Value::kw("created"), vector(created)),
            (Value::kw("skipped"), vector(skipped)),
        ])))
    })
}

/// The command-level half of `ssrf/safe-url?`: a http(s) URL with a host,
/// and an IP literal must be outside the blocklist. The discovery transport
/// repeats the full check before it connects.
fn safe_sso_url(value: &str) -> bool {
    let Ok(url) = url::Url::parse(value) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    match url.host() {
        None => false,
        Some(url::Host::Ipv4(ip)) => !httpclient::blocks(std::net::IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => !httpclient::blocks(std::net::IpAddr::V6(ip)),
        Some(url::Host::Domain(domain)) => !domain.is_empty(),
    }
}

/// `delete-all-organization-invitations`: drop every pending invitation of
/// the organization before it is deleted.
fn delete_all_organization_invitations(
    client: Option<Arc<dyn NitrateClient>>,
    invitations: Arc<dyn NitrateInvitationStore>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let team_ids = organization_team_ids(client.as_ref(), organization_id).await?;
        invitations
            .delete_all_organization_invitations(organization_id, &team_ids)
            .await?;
        Ok(CommandResult::empty())
    })
}

/// `ct/in-future "876000h"`: organization invitations do not expire.
pub const ORGANIZATION_INVITATION_LIFETIME_MS: i64 = 100 * 365 * 24 * 60 * 60 * 1000;

/// `invite-to-organization`: owner check against Nitrate, then the
/// organization-scope invitation row and its email.
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one command needs the client, store, token and config"
)]
fn invite_to_organization(
    client: Option<Arc<dyn NitrateClient>>,
    store: Arc<dyn NitrateOrganizationInviteStore>,
    token: session::Token,
    public_uri: String,
    queue: String,
    clock: Clock,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let Some(email) = ctx.param("email").and_then(Value::as_str) else {
            return Err(params_validation());
        };
        let email = crate::commands::auth::clean_email(email);
        let Some(organization_id) = organization_param_id(ctx.param("organization")) else {
            return Err(params_validation());
        };
        // Clojure calls `nitrate/call` and destructures the nil answer, so a
        // missing client ends in the same not-found as a missing summary.
        let Some(client) = client else {
            return Err(not_found());
        };
        let Some(summary) = client.organization_summary(organization_id).await? else {
            return Err(not_found());
        };
        if summary.owner_id != profile_id {
            return Err(not_found());
        }

        let Some(sender) = store.inviter(profile_id).await? else {
            return Err(authentication_required());
        };
        let invited = store.profile_by_email(&email).await?;
        if invited.as_ref().is_some_and(|profile| profile.is_muted) {
            return Err(member_is_muted());
        }
        let reports = store.email_reports(&email).await?;
        if reports.bounce {
            return Err(cause(
                "restriction",
                "email-has-permanent-bounces",
                Some("this email has been repeatedly reported as bounce"),
            ));
        }
        if reports.complaint {
            return Err(cause(
                "restriction",
                "email-has-complaints",
                Some("this email has been repeatedly reported as spam"),
            ));
        }

        let created_by = store
            .invitation_creator(organization_id, &email)
            .await?
            .unwrap_or(profile_id);
        let now_ms = (clock)();
        let valid_until_ms = now_ms.saturating_add(ORGANIZATION_INVITATION_LIFETIME_MS);
        let claims = organization_invitation_claims(
            created_by,
            organization_id,
            &summary.name,
            &email,
            invited.as_ref().map(|profile| profile.id),
            valid_until_ms,
            now_ms,
        );
        let invitation_token = token.encode_claims(&claims, now_ms).map_err(|error| {
            Cause::other(format!("could not encode the invitation token: {error}"))
        })?;
        let identity = identity_claims(profile_id, now_ms);
        let identity_token = token.encode_claims(&identity, now_ms).map_err(|error| {
            Cause::other(format!("could not encode the identity token: {error}"))
        })?;

        let mail = if invited
            .as_ref()
            .is_none_or(|profile| profile.allow_email_invites)
        {
            let logo = summary
                .logo_id
                .map(|id| public_asset_uri(&public_uri, &id.to_string()));
            let organization_initials = initials(&summary.name);
            let rendered = render_invite_to_organization(&InviteOrganizationEmail {
                public_uri: public_uri.trim_end_matches('/'),
                invited_by: &sender.fullname,
                user_name: None,
                organization_name: &summary.name,
                organization_initials: if logo.is_some() {
                    ""
                } else {
                    &organization_initials
                },
                organization_logo: logo.as_deref(),
                organization_avatar_bg_url: if logo.is_some() {
                    None
                } else {
                    summary.avatar_bg_url.as_deref()
                },
                organization_sso_active: summary.sso_active,
                token: &invitation_token,
            });
            Some(mail_value(
                "invite-to-organization",
                &email,
                &rendered,
                &identity_token,
            ))
        } else {
            None
        };

        store
            .upsert_organization_invitation(
                NewOrganizationInvitation {
                    id: Uuid::new_v4(),
                    organization_id,
                    email,
                    created_by,
                    role: "editor".to_owned(),
                    valid_until_ms,
                    now_ms,
                    mail,
                },
                &queue,
            )
            .await?;
        Ok(CommandResult::empty())
    })
}

/// The `:organization` parameter's `:id`, which the command trusts only for
/// the Nitrate lookup; branding always comes from the summary.
fn organization_param_id(value: Option<&Value>) -> Option<Uuid> {
    let Value::Map(map) = value? else {
        return None;
    };
    map.get_kw("id")
        .or_else(|| {
            map.iter().find_map(|(key, value)| {
                matches!(key, Value::Str(field) if field == "id").then_some(value)
            })
        })
        .and_then(|value| {
            value
                .as_uuid()
                .or_else(|| value.as_str().and_then(|text| Uuid::parse_str(text).ok()))
        })
}

fn organization_invitation_claims(
    created_by: Uuid,
    organization_id: Uuid,
    organization_name: &str,
    email: &str,
    member_id: Option<Uuid>,
    valid_until_ms: i64,
    now_ms: i64,
) -> Value {
    let mut entries = vec![
        (Value::kw("iss"), Value::kw("team-invitation")),
        (Value::kw("exp"), Value::Instant(valid_until_ms)),
        (Value::kw("profile-id"), Value::Uuid(created_by)),
        (Value::kw("role"), Value::kw("editor")),
        (Value::kw("team-id"), Value::Nil),
        (Value::kw("organization-id"), Value::Uuid(organization_id)),
        (
            Value::kw("organization-name"),
            Value::str(organization_name),
        ),
        (Value::kw("member-email"), Value::str(email)),
        (Value::kw("iat"), Value::Instant(now_ms)),
    ];
    if let Some(member_id) = member_id {
        entries.push((Value::kw("member-id"), Value::Uuid(member_id)));
    }
    Value::map(entries)
}

/// `d/get-initials`: up to two uppercase letters, the first of each
/// whitespace-separated token that starts with a letter.
fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|token| token.chars().find(char::is_ascii_alphabetic))
        .take(2)
        .map(|character| character.to_ascii_uppercase())
        .collect()
}

/// `notify-organization-deletion`: take the organization summary and hand
/// its team list to the shared deletion plan.
#[allow(
    clippy::too_many_arguments,
    reason = "one command needs the client, team store, bus and timing"
)]
fn notify_organization_deletion(
    client: Option<Arc<dyn NitrateClient>>,
    teams: Arc<dyn NitrateTeamStore>,
    notifier: Arc<dyn Notifier>,
    queue: String,
    deletion_delay_ms: i64,
    now_ms: i64,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(client) = client else {
            return Ok(CommandResult::empty());
        };
        let Some(summary) = client.organization_summary(organization_id).await? else {
            return Ok(CommandResult::empty());
        };
        manage_deleted_organization_teams(
            &teams,
            &notifier,
            &queue,
            deletion_delay_ms,
            now_ms,
            summary.id,
            &summary.name,
            &summary.teams,
        )
        .await?;
        Ok(CommandResult::empty())
    })
}

/// `notify-user-organizations-deletion`: run the deletion plan over every
/// organization the requested profile owns.
#[allow(
    clippy::too_many_arguments,
    reason = "one command needs the client, team store, bus and timing"
)]
fn notify_user_organizations_deletion(
    client: Option<Arc<dyn NitrateClient>>,
    teams: Arc<dyn NitrateTeamStore>,
    notifier: Arc<dyn Notifier>,
    queue: String,
    deletion_delay_ms: i64,
    now_ms: i64,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        if ctx.profile_id().is_none() {
            return Err(authentication_required());
        }
        let Some(profile_id) = ctx.param("profile-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(client) = client else {
            return Ok(CommandResult::empty());
        };
        let organizations = client
            .owned_organizations(profile_id)
            .await?
            .unwrap_or_default();
        for organization in &organizations {
            manage_deleted_organization_teams(
                &teams,
                &notifier,
                &queue,
                deletion_delay_ms,
                now_ms,
                organization.id,
                &organization.name,
                &organization.teams,
            )
            .await?;
        }
        Ok(CommandResult::empty())
    })
}

/// `manage-deleted-organization-teams`: prefix the imported Personal
/// Projects teams that still hold files, soft delete the empty ones and
/// publish the deletion with both id lists.
#[allow(
    clippy::too_many_arguments,
    reason = "the Clojure helper takes the same organization context"
)]
async fn manage_deleted_organization_teams(
    teams: &Arc<dyn NitrateTeamStore>,
    notifier: &Arc<dyn Notifier>,
    queue: &str,
    deletion_delay_ms: i64,
    now_ms: i64,
    organization_id: Uuid,
    organization_name: &str,
    summary_teams: &[OrganizationTeam],
) -> Result<(), Cause> {
    let mut all_ids: Vec<Uuid> = Vec::new();
    let mut your_penpot: Vec<Uuid> = Vec::new();
    for team in summary_teams {
        if !all_ids.contains(&team.id) {
            all_ids.push(team.id);
        }
        if team.is_your_penpot && !your_penpot.contains(&team.id) {
            your_penpot.push(team.id);
        }
    }
    if all_ids.is_empty() {
        return Ok(());
    }
    let counts = if your_penpot.is_empty() {
        HashMap::new()
    } else {
        teams.team_file_counts(&your_penpot).await?
    };
    let prefix = format!("[{}] ", sanitize_string(organization_name));
    let mut deleted: Vec<Uuid> = Vec::new();
    for team_id in &your_penpot {
        if counts.get(team_id).is_some_and(|total| *total > 0) {
            teams
                .prefix_team_name_and_unset_default(*team_id, &prefix)
                .await?;
        } else {
            deleted.push(*team_id);
        }
    }
    let deleted_at_ms = now_ms.saturating_add(deletion_delay_ms);
    for team_id in &deleted {
        teams
            .delete_team(*team_id, true, deleted_at_ms, now_ms, queue)
            .await?;
    }
    notifier
        .publish(
            organization_id,
            notify::message([
                (Value::kw("type"), Value::kw("organization-deleted")),
                (Value::kw("organization-id"), Value::Uuid(organization_id)),
                (
                    Value::kw("organization-name"),
                    Value::str(organization_name),
                ),
                (
                    Value::kw("teams"),
                    Value::List(all_ids.into_iter().map(Value::Uuid).collect()),
                ),
                (
                    Value::kw("deleted-teams"),
                    Value::List(deleted.iter().copied().map(Value::Uuid).collect()),
                ),
            ]),
        )
        .await;
    Ok(())
}

/// `notify-team-change`: publish the selected team keys and a notice when
/// the organization is gone to the team's own topic.
fn notify_team_change(
    notifier: Arc<dyn Notifier>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(id) = ctx.param("id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(organization) = ctx.param("organization") else {
            return Err(params_validation());
        };
        let Some(organization_map) = organization.as_map() else {
            return Err(params_validation());
        };
        match organization_map.get_kw("name").and_then(Value::as_str) {
            Some(name) if !name.trim().is_empty() => {}
            _ => return Err(params_validation()),
        }
        let organization_id = match organization_map.get_kw("id") {
            None | Some(Value::Nil) => None,
            Some(Value::Uuid(organization_id)) => Some(*organization_id),
            Some(_) => return Err(params_validation()),
        };
        let mut team = vec![(Value::kw("id"), Value::Uuid(id))];
        match ctx.param("is-your-penpot") {
            None | Some(Value::Nil) => {}
            Some(Value::Bool(value)) => {
                team.push((Value::kw("is-your-penpot"), Value::Bool(*value)));
            }
            Some(_) => return Err(params_validation()),
        }
        team.push((Value::kw("organization"), organization.clone()));
        let notification = match organization_id {
            Some(_) => Value::Nil,
            None => Value::str("dashboard.team-no-longer-belong-organization"),
        };
        notifier
            .publish(
                id,
                notify::message([
                    (Value::kw("type"), Value::kw("team-organization-change")),
                    (Value::kw("team"), Value::map(team)),
                    (Value::kw("notification"), notification),
                ]),
            )
            .await;
        Ok(CommandResult::empty())
    })
}

/// `get-teams-detail`: counts, owner and last activity of the Nitrate
/// organization's teams.
fn get_teams_detail(
    client: Option<Arc<dyn NitrateClient>>,
    details: Arc<dyn NitrateTeamDetailStore>,
    public_uri: String,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let team_ids = organization_team_ids(client.as_ref(), organization_id).await?;
        if team_ids.is_empty() {
            return Ok(CommandResult::ok(Value::List(Vec::new())));
        }
        let rows = details.teams_detail(&team_ids).await?;
        let entries = rows
            .into_iter()
            .map(|row| team_detail_value(row, &public_uri))
            .collect();
        Ok(CommandResult::ok(Value::List(entries)))
    })
}

/// One `get-teams-detail` entry: `photo-url` and `owner-photo-url` only
/// appear when the row has the id.
fn team_detail_value(row: TeamDetailRow, public_uri: &str) -> Value {
    let mut fields = vec![
        (Value::kw("id"), Value::Uuid(row.id)),
        (Value::kw("name"), Value::str(row.name)),
        (Value::kw("created-at"), Value::Instant(row.created_at_ms)),
        (
            Value::kw("last-activity-at"),
            row.last_activity_at_ms.map_or(Value::Nil, Value::Instant),
        ),
        (
            Value::kw("owner-profile-id"),
            row.owner_profile_id.map_or(Value::Nil, Value::Uuid),
        ),
        (
            Value::kw("owner-name"),
            row.owner_name.map_or(Value::Nil, Value::str),
        ),
        (Value::kw("num-projects"), Value::Integer(row.num_projects)),
        (Value::kw("num-files"), Value::Integer(row.num_files)),
        (Value::kw("num-members"), Value::Integer(row.num_members)),
    ];
    if let Some(photo_id) = row.photo_id {
        fields.push((
            Value::kw("photo-url"),
            Value::str(public_asset_uri(public_uri, &photo_id.to_string())),
        ));
    }
    if let Some(photo_id) = row.owner_photo_id {
        fields.push((
            Value::kw("owner-photo-url"),
            Value::str(public_asset_uri(public_uri, &photo_id.to_string())),
        ));
    }
    Value::map(fields)
}

fn leave_summary_value(
    valid: &ValidTeams,
    plan: &LeavePlan,
    member_rows: &[NitrateTeamMemberRow],
    profile_id: Uuid,
    member_added_at: Option<i64>,
    organization_member_count: usize,
) -> Value {
    let transferable_teams: Vec<Value> = valid
        .to_transfer
        .iter()
        .map(|team| {
            let members = member_rows
                .iter()
                .filter(|row| row.team_id == team.id && row.id != profile_id)
                .map(team_member_value)
                .collect();
            Value::map([
                (Value::kw("id"), Value::Uuid(team.id)),
                (Value::kw("name"), Value::str(team.name.clone())),
                (Value::kw("members"), Value::Array(members)),
            ])
        })
        .collect();
    Value::map([
        (
            Value::kw("teams-to-delete"),
            count_value(plan.deletable_team_ids.len()),
        ),
        (
            Value::kw("teams-to-transfer"),
            count_value(valid.to_transfer.len()),
        ),
        (Value::kw("teams-to-exit"), count_value(valid.to_exit.len())),
        (
            Value::kw("teams-to-detach"),
            count_value(plan.detach_team_ids.len()),
        ),
        (
            Value::kw("team-ids-to-delete"),
            Value::Array(
                plan.deletable_team_ids
                    .iter()
                    .copied()
                    .map(Value::Uuid)
                    .collect(),
            ),
        ),
        (
            Value::kw("transferable-teams"),
            Value::Array(transferable_teams),
        ),
        (
            Value::kw("member-added-at"),
            member_added_at.map_or(Value::Nil, Value::Instant),
        ),
        (
            Value::kw("organization-member-count-before"),
            count_value(organization_member_count),
        ),
    ])
}

fn not_allowed(hint: &str) -> Cause {
    cause("validation", "not-allowed", Some(hint))
}

fn cant_move_default_team() -> Cause {
    cause("validation", "cant-move-default-team", None)
}

/// `remove-team-from-organization`: take one owned, non-default team out of
/// its organization after checking the organization's `move-teams` policy.
fn remove_team_from_organization(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    teams: Arc<dyn NitrateTeamStore>,
    notifier: Option<Arc<dyn Notifier>>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let Some(team_id) = ctx.param("team-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let organization_name = match ctx.param("organization-name").and_then(Value::as_str) {
            Some(name) => name.to_owned(),
            None => return Err(params_validation()),
        };

        let flags = teams.team_permissions(profile_id, team_id).await?;
        if !flags.is_some_and(|flags| flags.is_owner) {
            return Err(insufficient_permissions());
        }
        if teams.team_is_default(team_id).await? == Some(true) {
            return Err(cant_move_default_team());
        }
        if !enabled {
            // `nitrate/call` returns nil with the flag off, so the membership
            // check answers that the organization does not exist.
            return Err(organization_does_not_exist());
        }
        let Some(client) = client else {
            return Err(not_configured());
        };
        assert_membership(client.as_ref(), profile_id, organization_id).await?;
        let Some(permissions) = client.organization_permissions(organization_id).await? else {
            return Err(not_allowed("Unable to verify organization permissions"));
        };
        if !permissions.allows_move_team() {
            return Err(not_allowed(
                "You are not allowed to move teams that are part of this organization. \
                 If you need more information, contact the owner.",
            ));
        }
        client
            .remove_team_from_organization(organization_id, team_id)
            .await?;
        if let Some(notifier) = notifier {
            notifier
                .publish(
                    team_id,
                    notify::message([
                        (Value::kw("type"), Value::kw("team-organization-change")),
                        (
                            Value::kw("team"),
                            Value::map([
                                (Value::kw("id"), Value::Uuid(team_id)),
                                (
                                    Value::kw("organization"),
                                    Value::map([(
                                        Value::kw("name"),
                                        Value::str(organization_name),
                                    )]),
                                ),
                            ]),
                        ),
                        (
                            Value::kw("notification"),
                            Value::str("dashboard.team-no-longer-belong-organization"),
                        ),
                    ]),
                )
                .await;
        }
        Ok(CommandResult::empty())
    })
}

fn failed_add_profile_organization(
    profile_id: Uuid,
    organization_id: Uuid,
    default_team_id: Uuid,
) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("internal")),
        (
            Value::kw("code"),
            Value::kw("failed-add-profile-organization-nitrate"),
        ),
        (
            Value::kw("context"),
            Value::map([
                (Value::kw("profile-id"), Value::Uuid(profile_id)),
                (Value::kw("organization-id"), Value::Uuid(organization_id)),
                (Value::kw("default-team-id"), Value::Uuid(default_team_id)),
            ]),
        ),
    ]))
}

/// `teams/initialize-user-in-organization`: give a new member a default
/// team and register them with Nitrate.
async fn initialize_user_in_organization(
    client: &dyn NitrateClient,
    store: &dyn NitrateOrganizationStore,
    features: &[String],
    profile_id: Uuid,
    organization_id: Uuid,
    now_ms: i64,
    quotes: Option<&QuoteChecker>,
) -> Result<(), Cause> {
    let membership = client
        .organization_membership(profile_id, organization_id)
        .await?;
    let Some(membership) = membership else {
        return Ok(());
    };
    if membership.organization_id.is_none() || membership.is_member {
        return Ok(());
    }
    if let Some(quotes) = quotes {
        quotes
            .check(QuoteTarget::TeamsPerProfile, &QuoteRequest::new(profile_id))
            .await?;
    }
    let default_team_id = store
        .create_default_team(profile_id, features, now_ms)
        .await?;
    let added = client
        .add_profile_to_organization(profile_id, organization_id, default_team_id, None)
        .await?;
    if !added.is_some_and(|membership| membership.is_member) {
        return Err(failed_add_profile_organization(
            profile_id,
            organization_id,
            default_team_id,
        ));
    }
    Ok(())
}

/// `get-external-invitation-info`: pending invitations whose recipient is
/// not an organization member, unless the organization admits anybody.
async fn external_invitation_emails(
    client: &dyn NitrateClient,
    profiles: &dyn NitrateProfileStore,
    teams: &dyn NitrateTeamStore,
    team_id: Uuid,
    organization_id: Uuid,
) -> Result<Vec<String>, Cause> {
    let allows_anybody = client
        .organization_permissions(organization_id)
        .await?
        .is_none_or(|permissions| permissions.allows_anybody());
    if allows_anybody {
        return Ok(Vec::new());
    }
    let emails = teams.team_invitation_emails(team_id).await?;
    if emails.is_empty() {
        return Ok(Vec::new());
    }
    let member_ids: HashSet<Uuid> = client
        .organization_members(organization_id)
        .await?
        .unwrap_or_default()
        .into_iter()
        .collect();
    let member_emails: HashSet<String> = profiles
        .profile_ids_by_emails(&emails)
        .await?
        .into_iter()
        .filter(|(_, profile_id)| member_ids.contains(profile_id))
        .map(|(email, _)| email)
        .collect();
    Ok(emails
        .into_iter()
        .filter(|email| !member_emails.contains(email))
        .collect())
}

/// `add-team-to-organization`'s gate: read both organizations' policies and
/// apply the source `move-teams` and target `create-teams` rules.
async fn check_organization_policies(
    client: &dyn NitrateClient,
    profile_id: Uuid,
    team_id: Uuid,
    organization_id: Uuid,
) -> Result<(), Cause> {
    let source_organization_id = client
        .team_organization(team_id)
        .await?
        .and_then(|team| team.organization_id);
    let source_permissions = match source_organization_id {
        Some(source_organization_id) => {
            client
                .organization_permissions(source_organization_id)
                .await?
        }
        None => None,
    };
    let target_permissions = client.organization_permissions(organization_id).await?;
    let same_owner = matches!(
        (&source_permissions, &target_permissions),
        (Some(source), Some(target)) if source.owner_id == target.owner_id
    );
    let Some(target_permissions) = target_permissions else {
        return Err(not_allowed("Unable to verify organization permissions"));
    };
    if source_organization_id.is_some() {
        let Some(source_permissions) = source_permissions else {
            return Err(not_allowed("Unable to verify organization permissions"));
        };
        if !source_permissions.allows_move_team_to(same_owner) {
            return Err(not_allowed(
                "You are not allowed to move teams that are part of this organization. \
                 If you need more information, contact the owner.",
            ));
        }
    }
    if !target_permissions.allows_create_team(profile_id) {
        return Err(not_allowed(
            "You are not allowed to add teams in this organization",
        ));
    }
    Ok(())
}

/// `add-team-to-organization`: attach one owned, non-default team to an
/// organization after checking both organizations' policies.
#[allow(
    clippy::too_many_arguments,
    reason = "one registration table per Nitrate command"
)]
fn add_team_to_organization(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    teams: Arc<dyn NitrateTeamStore>,
    profiles: Arc<dyn NitrateProfileStore>,
    organizations: Option<Arc<dyn NitrateOrganizationStore>>,
    notifier: Option<Arc<dyn Notifier>>,
    features: &[String],
    clock: Clock,
    quotes: Option<Arc<QuoteChecker>>,
    public_uri: &str,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    let features = features.to_vec();
    let public_uri = public_uri.to_owned();
    Box::pin(async move {
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let Some(team_id) = ctx.param("team-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };

        let flags = teams.team_permissions(profile_id, team_id).await?;
        if !flags.is_some_and(|flags| flags.is_owner) {
            return Err(insufficient_permissions());
        }
        if teams.team_is_default(team_id).await? == Some(true) {
            return Err(cant_move_default_team());
        }
        if !enabled {
            // `nitrate/call` returns nil with the flag off, so the membership
            // check answers that the organization does not exist.
            return Err(organization_does_not_exist());
        }
        let Some(client) = client else {
            return Err(not_configured());
        };
        assert_membership(client.as_ref(), profile_id, organization_id).await?;

        let members_before: HashSet<Uuid> = client
            .organization_members(organization_id)
            .await?
            .unwrap_or_default()
            .into_iter()
            .collect();
        check_organization_policies(client.as_ref(), profile_id, team_id, organization_id).await?;

        let member_ids = teams.team_member_ids(team_id).await?;
        let new_member_ids: Vec<Uuid> = member_ids
            .into_iter()
            .filter(|member_id| *member_id != profile_id && !members_before.contains(member_id))
            .collect();
        if !new_member_ids.is_empty() {
            let Some(organizations) = organizations.as_ref() else {
                return Err(not_configured());
            };
            let now_ms = clock();
            for member_id in new_member_ids {
                initialize_user_in_organization(
                    client.as_ref(),
                    organizations.as_ref(),
                    &features,
                    member_id,
                    organization_id,
                    now_ms,
                    quotes.as_deref(),
                )
                .await?;
            }
        }

        let team = client
            .set_team_organization(organization_id, team_id)
            .await?;

        if let Some(notifier) = notifier {
            let team = team.map_or_else(
                || Value::map([(Value::kw("id"), Value::Uuid(team_id))]),
                |team| add_organization_photo(team, &public_uri),
            );
            notifier
                .publish(
                    team_id,
                    notify::message([
                        (Value::kw("type"), Value::kw("team-organization-change")),
                        (Value::kw("team"), team),
                        (
                            Value::kw("notification"),
                            Value::str("dashboard.team-belong-organization"),
                        ),
                    ]),
                )
                .await;
        }

        let external_emails = external_invitation_emails(
            client.as_ref(),
            profiles.as_ref(),
            teams.as_ref(),
            team_id,
            organization_id,
        )
        .await?;
        if !external_emails.is_empty() {
            let Some(organizations) = organizations.as_ref() else {
                return Err(not_configured());
            };
            organizations
                .delete_team_external_invitations(team_id, &external_emails)
                .await?;
        }
        Ok(CommandResult::empty())
    })
}

/// One item of `leave-organization`'s `teams-to-leave`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LeaveTeam {
    id: Uuid,
    reassign_to: Option<Uuid>,
}

fn parse_leave_teams(value: &Value) -> Option<Vec<LeaveTeam>> {
    value
        .items()?
        .iter()
        .map(|item| {
            let id = item.get_kw("id").and_then(Value::as_uuid)?;
            let reassign_to = match item.get_kw("reassign-to") {
                None | Some(Value::Nil) => None,
                Some(value) => Some(value.as_uuid()?),
            };
            Some(LeaveTeam { id, reassign_to })
        })
        .collect()
}

fn organization_owner_cannot_leave() -> Cause {
    cause("validation", "organization-owner-cannot-leave", None)
}

/// `assert-valid-teams`: the requested delete set and leave set must match
/// the computed ones, and a reassignment must target another team member.
fn valid_leave_request(
    valid: &ValidTeams,
    teams: &[NitrateTeamRow],
    profile_id: Uuid,
    teams_to_delete: &[Uuid],
    teams_to_leave: &[LeaveTeam],
) -> bool {
    if valid.default_team.is_none() {
        return false;
    }
    let valid_delete: HashSet<Uuid> = valid.to_delete_ids.iter().copied().collect();
    let requested_delete: HashSet<Uuid> = teams_to_delete.iter().copied().collect();
    if valid_delete != requested_delete {
        return false;
    }
    let transfer: HashSet<Uuid> = valid.to_transfer.iter().map(|team| team.id).collect();
    let exit: HashSet<Uuid> = valid.to_exit.iter().map(|team| team.id).collect();
    let valid_leave: HashSet<Uuid> = transfer.union(&exit).copied().collect();
    let requested_leave: HashSet<Uuid> = teams_to_leave.iter().map(|team| team.id).collect();
    if valid_leave != requested_leave {
        return false;
    }
    teams_to_leave.iter().all(|team| match team.reassign_to {
        Some(target) => {
            transfer.contains(&team.id)
                && target != profile_id
                && teams
                    .iter()
                    .find(|row| row.id == team.id)
                    .is_some_and(|row| row.member_ids.contains(&target))
        }
        None => exit.contains(&team.id),
    })
}

/// `d/sanitize-string`: trim, keep ASCII word characters, whitespace, `-`,
/// `_` and parentheses, collapse whitespace, then trim again.
fn sanitize_string(value: &str) -> String {
    let kept: String = value
        .trim()
        .chars()
        .filter(|ch| {
            ch.is_ascii_alphanumeric()
                || *ch == '_'
                || ch.is_whitespace()
                || *ch == '-'
                || *ch == '('
                || *ch == ')'
        })
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `leave-organization`: delete empty owned teams, leave the shared ones,
/// keep a default team with files under an organization prefix, then remove
/// the profile from the organization in Nitrate.
struct LeaveParams {
    organization_id: Uuid,
    organization_name: String,
    default_team_id: Uuid,
    teams_to_delete: Vec<Uuid>,
    teams_to_leave: Vec<LeaveTeam>,
}

fn parse_leave_params(ctx: &crate::context::CommandContext) -> Result<LeaveParams, Cause> {
    let organization_id = ctx
        .param("id")
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)?;
    let organization_name = ctx
        .param("name")
        .and_then(Value::as_str)
        .ok_or_else(params_validation)?
        .to_owned();
    let default_team_id = ctx
        .param("default-team-id")
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)?;
    let teams_to_delete = ctx
        .param("teams-to-delete")
        .and_then(Value::items)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_uuid())
                .collect::<Vec<Uuid>>()
        })
        .ok_or_else(params_validation)?;
    let teams_to_leave = ctx
        .param("teams-to-leave")
        .and_then(parse_leave_teams)
        .ok_or_else(params_validation)?;
    Ok(LeaveParams {
        organization_id,
        organization_name,
        default_team_id,
        teams_to_delete,
        teams_to_leave,
    })
}

fn leave_organization(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    teams: Arc<dyn NitrateTeamStore>,
    queue: &str,
    deletion_delay_ms: i64,
    clock: Clock,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    let queue = queue.to_owned();
    Box::pin(async move {
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let LeaveParams {
            organization_id,
            organization_name,
            default_team_id,
            teams_to_delete,
            teams_to_leave,
        } = parse_leave_params(&ctx)?;
        if !enabled {
            // `nitrate/call` returns nil with the flag off, so the summary
            // never yields a valid default team.
            return Err(not_valid_teams());
        }
        let Some(client) = client else {
            return Err(not_configured());
        };

        let summary = client.organization_summary(organization_id).await?;
        let organization_team_ids: Vec<Uuid> = summary
            .as_ref()
            .map(|summary| summary.teams.iter().map(|team| team.id).collect())
            .unwrap_or_default();
        let organization_teams = teams
            .organization_teams_for_profile(profile_id, &organization_team_ids)
            .await?;
        let valid = calculate_valid_teams(&organization_teams, default_team_id);
        if summary
            .as_ref()
            .is_some_and(|summary| summary.owner_id == profile_id)
        {
            return Err(organization_owner_cannot_leave());
        }
        if !valid_leave_request(
            &valid,
            &organization_teams,
            profile_id,
            &teams_to_delete,
            &teams_to_leave,
        ) {
            return Err(not_valid_teams());
        }

        assert_membership(client.as_ref(), profile_id, organization_id).await?;

        run_leave_plan(
            teams.as_ref(),
            client.as_ref(),
            &LeaveRun {
                profile_id,
                organization_id,
                organization_name: &organization_name,
                default_team_id,
                teams_to_delete: &teams_to_delete,
                teams_to_leave: &teams_to_leave,
                actor: Some(profile_id),
                role: "organization-member",
                queue: &queue,
                deletion_delay_ms,
                now_ms: clock(),
            },
        )
        .await?;
        Ok(CommandResult::empty())
    })
}

/// The shared half of `leave-organization` and `remove-from-organization`:
/// `cnit/leave-organization` after its validation step.
struct LeaveRun<'a> {
    profile_id: Uuid,
    organization_id: Uuid,
    organization_name: &'a str,
    default_team_id: Uuid,
    teams_to_delete: &'a [Uuid],
    teams_to_leave: &'a [LeaveTeam],
    /// `user-who-delete-member`; `uuid/zero` arrives as `None`.
    actor: Option<Uuid>,
    /// `deleted-by-role`.
    role: &'a str,
    queue: &'a str,
    deletion_delay_ms: i64,
    now_ms: i64,
}

async fn run_leave_plan(
    teams: &dyn NitrateTeamStore,
    client: &dyn NitrateClient,
    run: &LeaveRun<'_>,
) -> Result<(), Cause> {
    let mut plan_input = run.teams_to_delete.to_vec();
    plan_input.push(run.default_team_id);
    let file_counts = teams.team_file_counts(&plan_input).await?;
    let plan = build_leave_plan(&file_counts, run.default_team_id, run.teams_to_delete);

    let deleted_at_ms = run.now_ms.saturating_add(run.deletion_delay_ms);
    for team_id in &plan.deletable_team_ids {
        teams
            .delete_team(*team_id, false, deleted_at_ms, run.now_ms, run.queue)
            .await?;
        client.delete_team(*team_id).await?;
    }
    for team in run.teams_to_leave {
        teams
            .leave_team(team.id, run.profile_id, team.reassign_to)
            .await?;
    }
    if plan.keep_default_team {
        let prefix = format!("[{}] ", sanitize_string(run.organization_name));
        teams
            .prefix_team_name_and_unset_default(run.default_team_id, &prefix)
            .await?;
    } else {
        teams
            .delete_team(
                run.default_team_id,
                true,
                deleted_at_ms,
                run.now_ms,
                run.queue,
            )
            .await?;
        client.delete_team(run.default_team_id).await?;
    }
    for team_id in &plan.detach_team_ids {
        client
            .remove_team_from_organization(run.organization_id, *team_id)
            .await?;
    }
    client
        .remove_profile_from_organization(
            run.profile_id,
            run.organization_id,
            run.actor,
            Some(run.role),
        )
        .await?;
    Ok(())
}

/// `remove-from-organization`: an organization owner takes another profile
/// out. The leave plan starts from the same computed teams as
/// `leave-organization`, without the member-side validation, and the file
/// and team stores act on the removed profile.
#[allow(
    clippy::too_many_arguments,
    reason = "one command needs the client, two stores, the bus and timing"
)]
fn remove_from_organization(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    teams: Arc<dyn NitrateTeamStore>,
    reassign: Arc<dyn NitrateReassignStore>,
    notifier: Option<Arc<dyn Notifier>>,
    queue: String,
    deletion_delay_ms: i64,
    clock: Clock,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let Some(actor_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        // `(when-not (= actor-profile-id uuid/zero) ...)`: a zero actor means
        // the system removed the member, so the audit fields stay empty.
        let actor = (actor_id != Uuid::nil()).then_some(actor_id);
        let Some(profile_id) = ctx.param("profile-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(organization_id) = ctx.param("organization-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(organization_name) = ctx.param("organization-name").and_then(Value::as_str) else {
            return Err(params_validation());
        };
        let Some(default_team_id) = ctx.param("default-team-id").and_then(Value::as_uuid) else {
            return Err(params_validation());
        };
        let Some(client) = client.filter(|_| enabled) else {
            return Err(organization_does_not_exist());
        };

        let summary = client.organization_summary(organization_id).await?;
        let organization_team_ids: Vec<Uuid> = summary
            .as_ref()
            .map(|summary| summary.teams.iter().map(|team| team.id).collect())
            .unwrap_or_default();
        let organization_teams = teams
            .organization_teams_for_profile(profile_id, &organization_team_ids)
            .await?;
        let valid = calculate_valid_teams(&organization_teams, default_team_id);

        let mut teams_to_leave: Vec<LeaveTeam> = valid
            .to_exit
            .iter()
            .map(|team| LeaveTeam {
                id: team.id,
                reassign_to: None,
            })
            .collect();
        for team in &valid.to_transfer {
            let Some(target) = reassign.reassign_target(team.id, profile_id).await? else {
                return Err(cause("validation", "nobody-to-reassign-team", None));
            };
            teams_to_leave.push(LeaveTeam {
                id: team.id,
                reassign_to: Some(target),
            });
        }

        assert_membership(client.as_ref(), profile_id, organization_id).await?;
        let now_ms = clock();
        run_leave_plan(
            teams.as_ref(),
            client.as_ref(),
            &LeaveRun {
                profile_id,
                organization_id,
                organization_name,
                default_team_id,
                teams_to_delete: &valid.to_delete_ids,
                teams_to_leave: &teams_to_leave,
                actor,
                role: "organization-owner",
                queue: &queue,
                deletion_delay_ms,
                now_ms,
            },
        )
        .await?;

        if let Some(notifier) = notifier {
            notifier
                .publish(
                    profile_id,
                    notify::message([
                        (Value::kw("type"), Value::kw("user-organization-change")),
                        (Value::kw("topic"), Value::Uuid(profile_id)),
                        (Value::kw("organization-id"), Value::Uuid(organization_id)),
                        (
                            Value::kw("organization-name"),
                            Value::str(organization_name),
                        ),
                        (
                            Value::kw("notification"),
                            Value::str("dashboard.user-no-longer-belong-organization"),
                        ),
                    ]),
                )
                .await;
        }
        Ok(CommandResult::empty())
    })
}

/// `ct/in-future "4h"` of the OIDC state token.
const SSO_STATE_LIFETIME_MS: i64 = 4 * 60 * 60 * 1000;
/// `default-oidc-scopes`, joined the way `build-auth-redirect-uri` does.
const OIDC_SCOPES: &str = "email openid profile";

fn sso_satisfied() -> Value {
    Value::map([
        (Value::kw("authorized"), Value::Bool(true)),
        (Value::kw("reason"), Value::kw("sso-satisfied")),
    ])
}

fn sso_no_team_access() -> Value {
    Value::map([
        (Value::kw("authorized"), Value::Bool(true)),
        (Value::kw("reason"), Value::kw("no-team-access")),
    ])
}

fn sso_redirect_value(redirect_uri: Option<&str>) -> Value {
    Value::map([
        (Value::kw("authorized"), Value::Bool(false)),
        (
            Value::kw("redirect-uri"),
            redirect_uri.map_or(Value::Nil, |uri| Value::str(uri.to_owned())),
        ),
    ])
}

/// `build-redirect-uri`: replace the public URI's path with the OIDC
/// callback and drop any query or fragment.
fn oidc_callback_uri(public_uri: &str) -> Result<String, Cause> {
    let mut url = url::Url::parse(public_uri)
        .map_err(|error| Cause::other(format!("invalid public-uri: {error}")))?;
    url.set_path("/api/auth/oidc/callback");
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.to_string())
}

/// `build-organization-sso-auth-redirect-uri`: sign a four-hour state token
/// and append the authorization parameters to the provider's auth endpoint.
#[allow(
    clippy::too_many_arguments,
    reason = "the OIDC state mirrors the Clojure call shape"
)]
fn build_sso_redirect(
    token: &Token,
    public_uri: &str,
    sso: &OrganizationSso,
    issuer: &str,
    auth_uri: &str,
    dest_url: &str,
    organization_id: Uuid,
    now_ms: i64,
) -> Result<String, Cause> {
    let claims = Value::map([
        (Value::kw("iss"), Value::str("oidc")),
        (Value::kw("dest-url"), Value::str(dest_url.to_owned())),
        (Value::kw("organization-id"), Value::Uuid(organization_id)),
        (Value::kw("issuer"), Value::str(issuer.to_owned())),
        (
            Value::kw("exp"),
            Value::Instant(now_ms.saturating_add(SSO_STATE_LIFETIME_MS)),
        ),
    ]);
    let state = token
        .without_header()
        .encode_claims(&claims, now_ms)
        .map_err(|error| Cause::other(format!("could not encode the oidc state: {error}")))?;
    let redirect_uri = oidc_callback_uri(public_uri)?;
    let client_id = sso.client_id.as_deref().unwrap_or_default();
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("state", &state)
        .append_pair("scope", OIDC_SCOPES)
        .finish();
    let mut url = url::Url::parse(auth_uri)
        .map_err(|error| Cause::other(format!("invalid authorization endpoint: {error}")))?;
    url.set_query(Some(&query));
    Ok(url.to_string())
}

/// `check-nitrate-sso`: tell the client whether the organization SSO gate is
/// satisfied or where to send the user.
#[allow(
    clippy::too_many_arguments,
    reason = "one registration table per Nitrate command"
)]
fn check_nitrate_sso(
    enabled: bool,
    client: Option<Arc<dyn NitrateClient>>,
    teams: Arc<dyn NitrateTeamStore>,
    sso_sessions: Arc<dyn SsoSessionStore>,
    oidc: Arc<dyn OidcDiscovery>,
    token: Option<Token>,
    public_uri: &str,
    clock: Clock,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    let public_uri = public_uri.to_owned();
    Box::pin(async move {
        let Some(profile_id) = ctx.profile_id() else {
            return Err(authentication_required());
        };
        let Some(url) = ctx.param("url").and_then(|value| match value {
            Value::Uri(url) | Value::Str(url) => Some(url.clone()),
            _ => None,
        }) else {
            return Err(params_validation());
        };
        let team_id = ctx.param("team-id").and_then(Value::as_uuid);
        let organization_id = ctx.param("organization-id").and_then(Value::as_uuid);
        if team_id.is_none() && organization_id.is_none() {
            return Err(params_validation());
        }
        if !enabled {
            return Ok(CommandResult::ok(sso_satisfied()));
        }
        let Some(client) = client else {
            return Err(not_configured());
        };

        if let Some(team_id) = team_id {
            if teams.team_permissions(profile_id, team_id).await?.is_none() {
                return Ok(CommandResult::ok(sso_no_team_access()));
            }
        }
        let sso = match organization_id {
            Some(organization_id) => client.organization_sso(organization_id).await?,
            None => {
                client
                    .organization_sso_by_team(team_id.expect("checked above"))
                    .await?
            }
        };
        let Some(sso) = sso else {
            return Ok(CommandResult::ok(sso_satisfied()));
        };
        if !sso.active {
            return Ok(CommandResult::ok(sso_satisfied()));
        }
        let issuer = sso
            .issuer
            .as_deref()
            .map(str::trim)
            .filter(|issuer| !issuer.is_empty());
        let Some(issuer) = issuer else {
            return Ok(CommandResult::ok(sso_redirect_value(None)));
        };

        let now_ms = clock();
        let authorized = match ctx.identity.auth_session_id {
            Some(session_id) => sso_sessions
                .sso_expiries(session_id)
                .await?
                .get(&sso.organization_id)
                .is_some_and(|expiry| *expiry > now_ms),
            None => false,
        };
        if authorized {
            return Ok(CommandResult::ok(sso_satisfied()));
        }

        let Some(token) = token else {
            return Err(not_configured());
        };
        let auth_uri = oidc.authorization_endpoint(issuer).await?;
        let organization_id = organization_id.unwrap_or(sso.organization_id);
        let redirect = build_sso_redirect(
            &token,
            &public_uri,
            &sso,
            issuer,
            &auth_uri,
            &url,
            organization_id,
            now_ms,
        )?;
        Ok(CommandResult::ok(sso_redirect_value(Some(&redirect))))
    })
}

struct NoopSsoSessions;

#[async_trait]
impl SsoSessionStore for NoopSsoSessions {
    async fn sso_expiries(&self, _session_id: Uuid) -> Result<HashMap<Uuid, i64>, Cause> {
        Ok(HashMap::new())
    }

    async fn clear_organization_sso_sessions(&self, _organization_id: Uuid) -> Result<(), Cause> {
        Ok(())
    }
}

struct UnavailableOidc;

#[async_trait]
impl OidcDiscovery for UnavailableOidc {
    async fn authorization_endpoint(&self, issuer: &str) -> Result<String, Cause> {
        let discover_uri = format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        );
        Err(invalid_sso_config(
            "unable to discover OIDC configuration",
            &discover_uri,
            None,
        ))
    }

    async fn validate_organization_sso(
        &self,
        _sso: &OrganizationSso,
        _public_uri: &str,
    ) -> Result<bool, Cause> {
        Ok(false)
    }
}

fn invalid_activation_code() -> Cause {
    cause(
        "validation",
        "invalid-activation-code",
        Some("The activation code is invalid, expired or fully redeemed"),
    )
}

/// `redeem-nitrate-activation-code`'s catch block: a 410 is expired, a 409
/// used, and every other 4xx invalid.
fn map_redeem_error(error: Cause) -> Cause {
    let Some(data) = error.data() else {
        return error;
    };
    if data.get_kw("type").and_then(Value::as_keyword) != Some("nitrate-http-error") {
        return error;
    }
    let code = match data.get_kw("status") {
        Some(Value::Integer(410)) => "expired-activation-code",
        Some(Value::Integer(409)) => "used-activation-code",
        _ => "invalid-activation-code",
    };
    cause("validation", code, None)
}

fn now_seconds() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            i64::try_from(duration.as_secs()).unwrap_or(i64::MAX)
        })
}

fn system_now_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
        })
}

fn warning_value(warning: &SubscriptionWarning) -> Value {
    let mut entries = Vec::new();
    if let Some(kind) = &warning.kind {
        entries.push((Value::kw("type"), Value::str(kind.clone())));
    }
    if let Some(days) = warning.days_from_expiry {
        entries.push((Value::kw("days-from-expiry"), Value::Integer(days)));
    }
    if let Some(days) = warning.days_until_expiry {
        entries.push((Value::kw("days-until-expiry"), Value::Integer(days)));
    }
    if let Some(instant) = warning.expiration_date {
        entries.push((Value::kw("expiration-date"), Value::Instant(instant)));
    }
    Value::map(entries)
}

/// `nitrate/call :get-subscription-warning`: GET to the admin console with
/// the shared key and profile headers.
pub struct NitrateHttpClient {
    transport: Arc<dyn Transport>,
    base_uri: String,
    shared_key: String,
}

impl NitrateHttpClient {
    #[must_use]
    pub fn new(
        transport: Arc<dyn Transport>,
        base_uri: impl Into<String>,
        shared_key: impl Into<String>,
    ) -> Self {
        Self {
            transport,
            base_uri: base_uri.into(),
            shared_key: shared_key.into(),
        }
    }
}

#[async_trait]
impl NitrateClient for NitrateHttpClient {
    async fn subscription_warning(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<SubscriptionWarning>, Cause> {
        let body = self
            .fetch(
                &format!("api/subscription-warning/{profile_id}"),
                Some(profile_id),
            )
            .await?;
        Ok(body.and_then(|body| parse_warning(&body)))
    }

    async fn connectivity(&self) -> Result<Option<NitrateConnectivity>, Cause> {
        let body = self.fetch("api/connectivity", None).await?;
        Ok(body.and_then(|body| parse_connectivity(&body)))
    }

    async fn owned_organizations_summary(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<Vec<OwnedOrganizationSummary>>, Cause> {
        let body = self
            .fetch(
                &format!("api/users/{profile_id}/owned-organizations-summary"),
                Some(profile_id),
            )
            .await?;
        Ok(body.and_then(|body| parse_owned_organizations(&body)))
    }

    async fn owned_organizations(
        &self,
        profile_id: Uuid,
    ) -> Result<Option<Vec<OrganizationSummary>>, Cause> {
        let body = self
            .fetch(
                &format!("api/users/{profile_id}/owned-organizations"),
                Some(profile_id),
            )
            .await?;
        Ok(body.and_then(|body| parse_organization_summaries(&body)))
    }

    async fn identity(&self) -> Result<Option<NitrateIdentity>, Cause> {
        let body = self.fetch("api/identity", None).await?;
        Ok(body.and_then(|body| parse_identity(&body)))
    }

    async fn redeem_activation_code(
        &self,
        code: &str,
        profile_id: Uuid,
        email: Option<&str>,
    ) -> Result<Option<Option<i64>>, Cause> {
        let document = serde_json::json!({
            "code": code,
            "penpotId": profile_id.to_string(),
            "email": email,
        });
        let uri = join_uri(&self.base_uri, "api/activation-codes/redeem");
        let response = self
            .request("POST", &uri, Some(profile_id), document.to_string())
            .await?;
        let status = response.status;
        if status >= 500 {
            tracing::error!(%uri, status, body = %response.body, "nitrate server error");
            return Err(unavailable(&uri, Some(status)));
        }
        if status >= 400 {
            if status != 404 {
                tracing::error!(%uri, status, body = %response.body, "nitrate request error");
            }
            return Err(nitrate_http_error(&uri, status));
        }
        if status == 204 {
            return Ok(None);
        }
        Ok(parse_redeem(&response.body).map(|cancel| match cancel {
            RedeemCancel::Null => None,
            RedeemCancel::At(milliseconds) => Some(milliseconds),
        }))
    }

    async fn organization_membership(
        &self,
        profile_id: Uuid,
        organization_id: Uuid,
    ) -> Result<Option<OrganizationMembership>, Cause> {
        let body = self
            .fetch(
                &format!("api/organizations/{organization_id}/members/{profile_id}"),
                Some(profile_id),
            )
            .await?;
        Ok(body.and_then(|body| parse_membership(&body)))
    }

    async fn organization_members(
        &self,
        organization_id: Uuid,
    ) -> Result<Option<Vec<Uuid>>, Cause> {
        let body = self
            .fetch(
                &format!("api/organizations/{organization_id}/members-list"),
                None,
            )
            .await?;
        Ok(body.and_then(|body| parse_organization_members(&body)))
    }

    async fn organization_permissions(
        &self,
        organization_id: Uuid,
    ) -> Result<Option<OrganizationPermissions>, Cause> {
        let body = self
            .fetch(
                &format!("api/organizations/{organization_id}/permissions"),
                None,
            )
            .await?;
        Ok(body.and_then(|body| parse_organization_permissions(&body)))
    }

    async fn organization_summary(
        &self,
        organization_id: Uuid,
    ) -> Result<Option<OrganizationSummary>, Cause> {
        let body = self
            .fetch(
                &format!("api/organizations/{organization_id}/summary"),
                None,
            )
            .await?;
        Ok(body.and_then(|body| parse_organization_summary(&body)))
    }

    async fn remove_team_from_organization(
        &self,
        organization_id: Uuid,
        team_id: Uuid,
    ) -> Result<(), Cause> {
        let document = serde_json::json!({"teamId": team_id.to_string()});
        self.post(
            &format!("api/organizations/{organization_id}/remove-team"),
            None,
            document.to_string(),
        )
        .await
    }

    async fn remove_profile_from_organization(
        &self,
        profile_id: Uuid,
        organization_id: Uuid,
        user_who_delete_member: Option<Uuid>,
        deleted_by_role: Option<&str>,
    ) -> Result<(), Cause> {
        let mut document = serde_json::Map::new();
        document.insert("userId".to_owned(), Json::String(profile_id.to_string()));
        if let Some(actor) = user_who_delete_member {
            document.insert(
                "userWhoDeleteMember".to_owned(),
                Json::String(actor.to_string()),
            );
        }
        if let Some(role) = deleted_by_role {
            document.insert("deletedByRole".to_owned(), Json::String(role.to_owned()));
        }
        self.post(
            &format!("api/organizations/{organization_id}/remove-user"),
            None,
            Json::Object(document).to_string(),
        )
        .await
    }

    async fn delete_team(&self, team_id: Uuid) -> Result<(), Cause> {
        self.delete(&format!("api/teams/{team_id}")).await
    }

    async fn organization_sso(
        &self,
        organization_id: Uuid,
    ) -> Result<Option<OrganizationSso>, Cause> {
        let body = self
            .fetch(&format!("api/organizations/{organization_id}/sso"), None)
            .await?;
        Ok(body.and_then(|body| parse_organization_sso(&body)))
    }

    async fn organization_sso_by_team(
        &self,
        team_id: Uuid,
    ) -> Result<Option<OrganizationSso>, Cause> {
        let body = self
            .fetch(&format!("api/teams/{team_id}/sso"), None)
            .await?;
        Ok(body.and_then(|body| parse_organization_sso(&body)))
    }

    async fn team_organization(&self, team_id: Uuid) -> Result<Option<TeamOrganization>, Cause> {
        let body = self.fetch(&format!("api/teams/{team_id}"), None).await?;
        Ok(body.and_then(|body| parse_team_organization(&body)))
    }

    async fn set_team_organization(
        &self,
        organization_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<Value>, Cause> {
        let document = serde_json::json!({
            "teamId": team_id.to_string(),
            "isYourPenpot": false,
        });
        let body = self
            .post_fetch(
                &format!("api/organizations/{organization_id}/add-team"),
                None,
                document.to_string(),
            )
            .await?;
        Ok(body
            .and_then(|body| decode_json(&body))
            .map(|body| json_to_value(&body)))
    }

    async fn add_profile_to_organization(
        &self,
        profile_id: Uuid,
        organization_id: Uuid,
        team_id: Uuid,
        email: Option<&str>,
    ) -> Result<Option<OrganizationMembership>, Cause> {
        let mut document = serde_json::Map::new();
        document.insert("userId".to_owned(), Json::String(profile_id.to_string()));
        document.insert("teamId".to_owned(), Json::String(team_id.to_string()));
        if let Some(email) = email {
            document.insert("email".to_owned(), Json::String(email.to_owned()));
        }
        let body = self
            .post_fetch(
                &format!("api/organizations/{organization_id}/add-user"),
                None,
                Json::Object(document).to_string(),
            )
            .await?;
        Ok(body.and_then(|body| parse_membership(&body)))
    }
}

impl NitrateHttpClient {
    /// `request-to-nitrate` up to the schema step: three attempts on transport
    /// failures, `None` for 4xx and 204, and the body of a 2xx answer.
    async fn fetch(&self, path: &str, profile_id: Option<Uuid>) -> Result<Option<String>, Cause> {
        let uri = join_uri(&self.base_uri, path);
        let response = self.request("GET", &uri, profile_id, String::new()).await?;
        interpret(&uri, response)
    }

    /// POST with the mutable calls' schema of `nil`: any 2xx, 4xx or 204 is
    /// accepted, and only a 5xx or transport failure becomes an error.
    async fn post(&self, path: &str, profile_id: Option<Uuid>, body: String) -> Result<(), Cause> {
        self.post_fetch(path, profile_id, body).await?;
        Ok(())
    }

    /// `post` for the calls whose 2xx body the command still reads.
    async fn post_fetch(
        &self,
        path: &str,
        profile_id: Option<Uuid>,
        body: String,
    ) -> Result<Option<String>, Cause> {
        let uri = join_uri(&self.base_uri, path);
        let response = self.request("POST", &uri, profile_id, body).await?;
        interpret(&uri, response)
    }

    /// DELETE with the mutable calls' schema of `nil`.
    async fn delete(&self, path: &str) -> Result<(), Cause> {
        let uri = join_uri(&self.base_uri, path);
        let response = self.request("DELETE", &uri, None, String::new()).await?;
        interpret(&uri, response)?;
        Ok(())
    }

    /// One request with `(with-retries 3)`; any received answer is returned,
    /// and only transport exhaustion becomes `nitrate-unavailable`.
    async fn request(
        &self,
        method: &str,
        uri: &str,
        profile_id: Option<Uuid>,
        body: String,
    ) -> Result<HttpResponse, Cause> {
        let request = HttpRequest {
            method: method.to_owned(),
            uri: uri.to_owned(),
            headers: vec![
                ("content-type".to_owned(), "application/json".to_owned()),
                ("accept".to_owned(), "application/json".to_owned()),
                ("x-shared-key".to_owned(), self.shared_key.clone()),
                (
                    "x-profile-id".to_owned(),
                    profile_id.map_or_else(String::new, |id| id.to_string()),
                ),
            ],
            body,
            timeout: TIMEOUT,
        };
        let mut last: Option<TransportError> = None;
        for attempt in 1..=ATTEMPTS {
            match self.transport.send(request.clone()).await {
                Ok(response) => return Ok(response),
                Err(error) if attempt < ATTEMPTS => {
                    tracing::warn!(%error, attempt, "nitrate request failed, retrying");
                    last = Some(error);
                }
                Err(error) => {
                    tracing::error!(%error, "nitrate request failed after retries");
                    last = Some(error);
                }
            }
        }
        tracing::error!(
            %uri,
            cause = last.map_or_else(String::new, |error| error.to_string()),
            "nitrate is unreachable"
        );
        Err(unavailable(uri, None))
    }
}

/// OIDC discovery over the shared HTTP transport, mirroring
/// `app.auth.oidc/discover-oidc-config`.
pub struct HttpOidcDiscovery {
    transport: Arc<dyn Transport>,
}

impl HttpOidcDiscovery {
    #[must_use]
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self { transport }
    }

    /// `discover-oidc-config`: the two endpoints the organization SSO check
    /// reads out of `<issuer>/.well-known/openid-configuration`.
    async fn discover(&self, issuer: &str) -> Result<DiscoveryDocument, Cause> {
        let uri = format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        );
        let request = HttpRequest {
            method: "GET".to_owned(),
            uri: uri.clone(),
            headers: vec![("accept".to_owned(), "application/json".to_owned())],
            body: String::new(),
            timeout: TIMEOUT,
        };
        let response = match self.transport.send(request).await {
            Ok(response) => response,
            Err(error) => {
                tracing::error!(%error, %uri, "oidc discovery failed");
                return Err(invalid_sso_config(
                    "unable to discover OIDC configuration",
                    &uri,
                    None,
                ));
            }
        };
        if response.status != 200 {
            tracing::error!(
                status = response.status,
                %uri,
                "oidc discovery answered a non-200 status"
            );
            return Err(invalid_sso_config(
                "unable to discover OIDC configuration",
                &uri,
                Some(response.status),
            ));
        }
        let Some(Json::Object(map)) = decode_json(&response.body) else {
            return Err(invalid_sso_config(
                "unable to discover OIDC configuration",
                &uri,
                Some(response.status),
            ));
        };
        let Some(Json::String(authorization_endpoint)) = map.get("authorization_endpoint") else {
            return Err(invalid_sso_config(
                "unable to discover OIDC configuration",
                &uri,
                Some(response.status),
            ));
        };
        if authorization_endpoint.trim().is_empty() {
            return Err(invalid_sso_config(
                "unable to discover OIDC configuration",
                &uri,
                Some(response.status),
            ));
        }
        let token_endpoint = match map.get("token_endpoint") {
            Some(Json::String(endpoint)) if !endpoint.trim().is_empty() => Some(endpoint.clone()),
            _ => None,
        };
        Ok(DiscoveryDocument {
            authorization_endpoint: authorization_endpoint.clone(),
            token_endpoint,
        })
    }
}

struct DiscoveryDocument {
    authorization_endpoint: String,
    token_endpoint: Option<String>,
}

#[async_trait]
impl OidcDiscovery for HttpOidcDiscovery {
    async fn authorization_endpoint(&self, issuer: &str) -> Result<String, Cause> {
        Ok(self.discover(issuer).await?.authorization_endpoint)
    }

    async fn validate_organization_sso(
        &self,
        sso: &OrganizationSso,
        public_uri: &str,
    ) -> Result<bool, Cause> {
        let non_blank = |value: Option<&str>| {
            value
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        let (Some(issuer), Some(client_id), Some(client_secret)) = (
            non_blank(sso.issuer.as_deref()),
            non_blank(sso.client_id.as_deref()),
            non_blank(sso.client_secret.as_deref()),
        ) else {
            return Ok(false);
        };
        let Ok(document) = self.discover(&issuer).await else {
            return Ok(false);
        };
        let Some(token_endpoint) = document.token_endpoint else {
            return Ok(false);
        };
        let Ok(redirect_uri) = oidc_callback_uri(public_uri) else {
            return Ok(false);
        };
        // `probe-organization-sso-client-credentials`: valid client
        // credentials answer the dummy code with `invalid_grant`.
        let body = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("client_id", &client_id)
            .append_pair("client_secret", &client_secret)
            .append_pair("code", "penpot-sso-config-probe")
            .append_pair("grant_type", "authorization_code")
            .append_pair("redirect_uri", &redirect_uri)
            .finish();
        let request = HttpRequest {
            method: "POST".to_owned(),
            uri: token_endpoint,
            headers: vec![
                (
                    "content-type".to_owned(),
                    "application/x-www-form-urlencoded".to_owned(),
                ),
                ("accept".to_owned(), "application/json".to_owned()),
            ],
            body,
            timeout: TIMEOUT,
        };
        let Ok(response) = self.transport.send(request).await else {
            return Ok(false);
        };
        let error = decode_json(&response.body)
            .and_then(|json| json.get("error").and_then(Json::as_str).map(str::to_owned));
        Ok(error.as_deref() == Some("invalid_grant"))
    }
}

fn invalid_sso_config(hint: &str, discover_uri: &str, status: Option<u16>) -> Cause {
    let mut entries = vec![
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("invalid-sso-config")),
        (Value::kw("hint"), Value::str(hint)),
        (Value::kw("discover-uri"), Value::str(discover_uri)),
    ];
    if let Some(status) = status {
        entries.push((
            Value::kw("response-status-code"),
            Value::Integer(i64::from(status)),
        ));
    }
    Cause::error(Value::map(entries))
}

/// `:nitrate-http-error` with its status, which the redeem command maps.
fn nitrate_http_error(uri: &str, status: u16) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("nitrate-http-error")),
        (Value::kw("status"), Value::Integer(i64::from(status))),
        (
            Value::kw("hint"),
            Value::str(format!("nitrate HTTP {status} at {uri}")),
        ),
    ]))
}

fn join_uri(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), path)
}

/// `with-validate` minus the schema coercer's exception path.
fn interpret(uri: &str, response: HttpResponse) -> Result<Option<String>, Cause> {
    let status = response.status;
    if status >= 500 {
        tracing::error!(%uri, status, body = %response.body, "nitrate server error");
        return Err(unavailable(uri, Some(status)));
    }
    if status >= 400 {
        if status != 404 {
            tracing::error!(%uri, status, body = %response.body, "nitrate request error");
        }
        return Ok(None);
    }
    if status == 204 {
        return Ok(None);
    }
    Ok(Some(response.body))
}

fn unavailable(uri: &str, status: Option<u16>) -> Cause {
    let mut entries = vec![(Value::kw("type"), Value::kw("nitrate-unavailable"))];
    if let Some(status) = status {
        entries.push((Value::kw("status"), Value::Integer(i64::from(status))));
    }
    entries.push((
        Value::kw("hint"),
        Value::str(match status {
            Some(status) => format!("nitrate is unavailable, HTTP {status} at {uri}"),
            None => format!("nitrate is unreachable at {uri}"),
        }),
    ));
    Cause::error(Value::map(entries))
}

/// Read a warning body; any schema mismatch answers `None`, matching
/// `with-validate`'s coercer failure.
fn parse_warning(body: &str) -> Option<SubscriptionWarning> {
    let json = decode_json(body)?;
    match json {
        Json::Object(map) => {
            let kind = match map.get("type").or_else(|| map.get(":type")) {
                None | Some(Json::Null) => None,
                Some(Json::String(kind)) => Some(kind.clone()),
                Some(_) => return None,
            };
            let days_from_expiry = optional_integer(&map, "days-from-expiry").ok()?;
            let days_until_expiry = optional_integer(&map, "days-until-expiry").ok()?;
            let expiration_date = match map.get("expiration-date") {
                None | Some(Json::Null) => None,
                Some(value) => Some(parse_instant(value)?),
            };
            Some(SubscriptionWarning {
                kind,
                days_from_expiry,
                days_until_expiry,
                expiration_date,
            })
        }
        _ => None,
    }
}

fn decode_json(body: &str) -> Option<Json> {
    match serde_json::from_str(body) {
        Ok(json) => Some(json),
        Err(error) => {
            tracing::error!(%error, "nitrate answered invalid JSON");
            None
        }
    }
}

fn parse_connectivity(body: &str) -> Option<NitrateConnectivity> {
    let Json::Object(map) = decode_json(body)? else {
        return None;
    };
    match map.get("licenses") {
        Some(Json::Bool(licenses)) => Some(NitrateConnectivity {
            licenses: *licenses,
        }),
        _ => None,
    }
}

fn parse_owned_organizations(body: &str) -> Option<Vec<OwnedOrganizationSummary>> {
    let Json::Array(items) = decode_json(body)? else {
        return None;
    };
    items.iter().map(parse_organization).collect()
}

fn parse_organization(value: &Json) -> Option<OwnedOrganizationSummary> {
    let Json::Object(map) = value else {
        return None;
    };
    let id = map
        .get("id")
        .and_then(Json::as_str)
        .and_then(|text| Uuid::parse_str(text).ok())?;
    let name = map.get("name").and_then(Json::as_str)?.to_owned();
    let slug = map.get("slug").and_then(Json::as_str)?.to_owned();
    let team_count = map.get("team-count").and_then(Json::as_i64)?;
    let member_count = map.get("member-count").and_then(Json::as_i64)?;
    let avatar_bg_url = match map.get("avatar-bg-url") {
        None | Some(Json::Null) => None,
        Some(Json::String(url)) => Some(url.clone()),
        Some(_) => return None,
    };
    let logo_id = match map.get("logo-id") {
        None | Some(Json::Null) => None,
        Some(Json::String(text)) => Some(Uuid::parse_str(text).ok()?),
        Some(_) => return None,
    };
    Some(OwnedOrganizationSummary {
        id,
        name,
        slug,
        team_count,
        member_count,
        avatar_bg_url,
        logo_id,
    })
}

fn parse_identity(body: &str) -> Option<NitrateIdentity> {
    let Json::Object(map) = decode_json(body)? else {
        return None;
    };
    let nitrate_id = map
        .get("nitrate-id")
        .or_else(|| map.get("nitrateId"))
        .and_then(Json::as_str)?
        .to_owned();
    let public_key = map
        .get("public-key")
        .or_else(|| map.get("publicKey"))
        .and_then(Json::as_str)?
        .to_owned();
    Some(NitrateIdentity {
        nitrate_id,
        public_key,
    })
}

/// The three states `[:map [:cancel-at [:maybe timestamp]]]` distinguishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RedeemCancel {
    /// The key is present and null.
    Null,
    /// The key is present with an instant in epoch milliseconds.
    At(i64),
}

/// `[:map [:cancel-at [:maybe timestamp]]]`: the key is required, `null` is
/// allowed.
fn parse_redeem(body: &str) -> Option<RedeemCancel> {
    let Json::Object(map) = decode_json(body)? else {
        return None;
    };
    match map.get("cancel-at").or_else(|| map.get("cancelAt")) {
        None => None,
        Some(Json::Null) => Some(RedeemCancel::Null),
        Some(value) => Some(RedeemCancel::At(parse_instant(value)?)),
    }
}

/// `schema:profile-organization`; only `is-member` is required, and
/// `organization-id` may be absent or null.
fn parse_membership(body: &str) -> Option<OrganizationMembership> {
    let Json::Object(map) = decode_json(body)? else {
        return None;
    };
    let is_member = match map.get("is-member").or_else(|| map.get("isMember"))? {
        Json::Bool(flag) => *flag,
        _ => return None,
    };
    let organization_id = match map
        .get("organization-id")
        .or_else(|| map.get("organizationId"))
    {
        None | Some(Json::Null) => None,
        Some(Json::String(text)) => Some(Uuid::parse_str(text).ok()?),
        Some(_) => return None,
    };
    let created_at = match map.get("created-at").or_else(|| map.get("createdAt")) {
        None | Some(Json::Null) => None,
        Some(value) => Some(parse_instant(value)?),
    };
    Some(OrganizationMembership {
        is_member,
        organization_id,
        created_at,
    })
}

/// `[:vector ::sm/uuid]` of `api/organizations/<org>/members-list`.
fn parse_organization_members(body: &str) -> Option<Vec<Uuid>> {
    let Json::Array(items) = decode_json(body)? else {
        return None;
    };
    items
        .iter()
        .map(|item| item.as_str().and_then(|text| Uuid::parse_str(text).ok()))
        .collect()
}

/// `schema:organization-permissions`: `organization-id`, `owner-id` and a
/// keyword-to-string `permissions` map. A null value breaks the schema, just
/// like `[:map-of :keyword :string]` does.
fn parse_organization_permissions(body: &str) -> Option<OrganizationPermissions> {
    let Json::Object(map) = decode_json(body)? else {
        return None;
    };
    let organization_id = map
        .get("organization-id")
        .or_else(|| map.get("organizationId"))
        .and_then(Json::as_str)
        .and_then(|text| Uuid::parse_str(text).ok())?;
    let owner_id = map
        .get("owner-id")
        .or_else(|| map.get("ownerId"))
        .and_then(Json::as_str)
        .and_then(|text| Uuid::parse_str(text).ok())?;
    let Json::Object(raw_permissions) = map.get("permissions")? else {
        return None;
    };
    let mut permissions = HashMap::with_capacity(raw_permissions.len());
    for (key, value) in raw_permissions {
        let Json::String(value) = value else {
            return None;
        };
        permissions.insert(kebab_case(key), value.clone());
    }
    Some(OrganizationPermissions {
        organization_id,
        owner_id,
        permissions,
    })
}

fn string_field(map: &serde_json::Map<String, Json>, key: &str) -> Option<String> {
    map.get(key).and_then(Json::as_str).map(str::to_owned)
}

fn uuid_field(map: &serde_json::Map<String, Json>, keys: &[&str]) -> Option<Uuid> {
    keys.iter().find_map(|key| {
        map.get(*key)
            .and_then(Json::as_str)
            .and_then(|text| Uuid::parse_str(text).ok())
    })
}

/// `schema:organization-summary`: `id`, `name`, `owner-id` and the team ids
/// with their `is-your-penpot` flag.
fn parse_organization_summary(body: &str) -> Option<OrganizationSummary> {
    parse_organization_summary_value(&decode_json(body)?)
}

/// `[:vector schema:organization-summary]` of `api/users/<id>/owned-organizations`.
fn parse_organization_summaries(body: &str) -> Option<Vec<OrganizationSummary>> {
    let Json::Array(items) = decode_json(body)? else {
        return None;
    };
    items.iter().map(parse_organization_summary_value).collect()
}

fn parse_organization_summary_value(value: &Json) -> Option<OrganizationSummary> {
    let Json::Object(map) = value else {
        return None;
    };
    let id = uuid_field(map, &["id"])?;
    let name = string_field(map, "name")?;
    let owner_id = uuid_field(map, &["owner-id", "ownerId"])?;
    let optional_uuid = |keys: &[&str]| match keys.iter().find_map(|key| map.get(*key)) {
        None | Some(Json::Null) => Some(None),
        Some(Json::String(text)) => match Uuid::parse_str(text) {
            Ok(id) => Some(Some(id)),
            Err(_) => None,
        },
        Some(_) => None,
    };
    let logo_id = optional_uuid(&["logo-id", "logoId"])?;
    let avatar_bg_url = match map.get("avatar-bg-url").or_else(|| map.get("avatarBgUrl")) {
        None | Some(Json::Null) => None,
        Some(Json::String(text)) => Some(text.clone()),
        Some(_) => return None,
    };
    let sso_active = match map.get("sso-active").or_else(|| map.get("ssoActive")) {
        None | Some(Json::Null) => false,
        Some(Json::Bool(flag)) => *flag,
        Some(_) => return None,
    };
    let Json::Array(raw_teams) = map.get("teams")? else {
        return None;
    };
    let mut teams = Vec::with_capacity(raw_teams.len());
    for item in raw_teams {
        let Json::Object(team) = item else {
            return None;
        };
        let id = uuid_field(team, &["id"])?;
        let is_your_penpot = match team
            .get("is-your-penpot")
            .or_else(|| team.get("isYourPenpot"))?
        {
            Json::Bool(flag) => *flag,
            _ => return None,
        };
        teams.push(OrganizationTeam { id, is_your_penpot });
    }
    Some(OrganizationSummary {
        id,
        name,
        owner_id,
        logo_id,
        avatar_bg_url,
        sso_active,
        teams,
    })
}

/// `schema:nitrate-sso`: only `organization-id` is required, and every
/// other field may be absent or null.
fn parse_organization_sso(body: &str) -> Option<OrganizationSso> {
    let Json::Object(map) = decode_json(body)? else {
        return None;
    };
    let organization_id = uuid_field(&map, &["organization-id", "organizationId"])?;
    let active = match map.get("active") {
        None | Some(Json::Null) => false,
        Some(Json::Bool(flag)) => *flag,
        Some(_) => return None,
    };
    let optional = |keys: &[&str]| match keys.iter().find_map(|key| map.get(*key)) {
        None | Some(Json::Null) => Some(None),
        Some(Json::String(text)) => Some(Some(text.clone())),
        Some(_) => None,
    };
    let provider = optional(&["provider"])?;
    let client_id = optional(&["client-id", "clientId"])?;
    let client_secret = optional(&["client-secret", "clientSecret"])?;
    let issuer = optional(&["issuer"])?;
    Some(OrganizationSso {
        organization_id,
        active,
        provider,
        client_id,
        client_secret,
        issuer,
    })
}

/// `cto/schema:team-with-organization` narrowed to `[:organization :id]`.
fn parse_team_organization(body: &str) -> Option<TeamOrganization> {
    let Json::Object(map) = decode_json(body)? else {
        return None;
    };
    let organization_id = match map.get("organization") {
        None | Some(Json::Null) => None,
        Some(Json::Object(organization)) => {
            let id = uuid_field(organization, &["id"])?;
            Some(id)
        }
        Some(_) => return None,
    };
    Some(TeamOrganization { organization_id })
}

/// `json/read-kebab-key`'s effect on the permission names.
fn kebab_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for character in name.chars() {
        if character.is_ascii_uppercase() {
            out.push('-');
            out.push(character.to_ascii_lowercase());
        } else {
            out.push(character);
        }
    }
    out
}

/// Nitrate answers with JSON camelCase keys; notifications use the same
/// kebab-case keyword shape as the Clojure handlers.
fn json_to_value(value: &Json) -> Value {
    match value {
        Json::Null => Value::Nil,
        Json::Bool(value) => Value::Bool(*value),
        Json::Number(number) => match number.as_i64() {
            Some(value) => Value::Integer(value),
            None => Value::Double(number.as_f64().unwrap_or_default()),
        },
        Json::String(value) => {
            Uuid::parse_str(value).map_or_else(|_| Value::str(value.clone()), Value::Uuid)
        }
        Json::Array(items) => Value::List(items.iter().map(json_to_value).collect()),
        Json::Object(map) => Value::map(
            map.iter()
                .map(|(key, value)| (Value::kw(kebab_case(key)), json_to_value(value))),
        ),
    }
}

/// `set-team-organization-api` turns the organization logo id into the
/// public asset URL before the notification is published.
fn add_organization_photo(team: Value, public_uri: &str) -> Value {
    let Value::Map(mut map) = team else {
        return team;
    };
    let Some(organization) = map.get_kw("organization").and_then(Value::as_map).cloned() else {
        return Value::Map(map);
    };
    let Some(logo_id) = organization.get_kw("logo-id").and_then(Value::as_uuid) else {
        return Value::Map(map);
    };
    let mut organization = organization;
    organization.insert(
        Value::kw("custom-photo"),
        Value::str(format!(
            "{}/assets/by-id/{logo_id}",
            public_uri.trim_end_matches('/')
        )),
    );
    map.insert(Value::kw("organization"), Value::Map(organization));
    Value::Map(map)
}

/// `Ok(None)` when the key is absent or null, `Ok(Some(days))` for an
/// integer, and `Err(())` when the value breaks the schema.
fn optional_integer(map: &serde_json::Map<String, Json>, key: &str) -> Result<Option<i64>, ()> {
    match map.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Number(number)) => number.as_i64().map(Some).ok_or(()),
        Some(_) => Err(()),
    }
}

/// `ct/inst`: an integer is epoch milliseconds, a string is ISO date-time.
fn parse_instant(value: &Json) -> Option<i64> {
    match value {
        Json::Number(number) => number.as_i64(),
        Json::String(text) => DateTime::parse_from_rfc3339(text)
            .ok()
            .map(|instant| instant.timestamp_millis()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn warning_json(body: &str) -> Option<SubscriptionWarning> {
        parse_warning(body)
    }

    #[test]
    fn parses_the_full_warning() {
        let warning = warning_json(
            r#"{"type":"expiring","days-from-expiry":-2,"days-until-expiry":5,
                "expiration-date":"2026-12-06T12:00:00Z","extra":true}"#,
        )
        .expect("warning");
        assert_eq!(warning.kind.as_deref(), Some("expiring"));
        assert_eq!(warning.days_from_expiry, Some(-2));
        assert_eq!(warning.days_until_expiry, Some(5));
        assert_eq!(
            warning.expiration_date,
            Some(1_796_558_400_000),
            "2026-12-06T12:00:00Z"
        );
    }

    #[test]
    fn parses_epoch_millis_and_nulls() {
        let warning =
            warning_json(r#"{"expiration-date":1796558400000,"type":null}"#).expect("warning");
        assert_eq!(warning.kind, None);
        assert_eq!(warning.expiration_date, Some(1_796_558_400_000));
        assert_eq!(warning_json("null"), None);
        assert_eq!(warning_json("{}"), Some(SubscriptionWarning::default()));
    }

    #[test]
    fn rejects_schema_mismatches() {
        for body in [
            r"[]",
            r#""warning""#,
            r#"{"type":7}"#,
            r#"{"days-from-expiry":"5"}"#,
            r#"{"days-until-expiry":1.5}"#,
            r#"{"expiration-date":"tomorrow"}"#,
            "not json",
        ] {
            assert_eq!(warning_json(body), None, "{body}");
        }
    }

    struct FakeTransport {
        responses: Mutex<Vec<Result<HttpResponse, TransportError>>>,
        requests: Mutex<Vec<HttpRequest>>,
    }

    impl FakeTransport {
        fn new(responses: Vec<Result<HttpResponse, TransportError>>) -> Arc<Self> {
            Arc::new(Self {
                responses: Mutex::new(responses),
                requests: Mutex::new(Vec::new()),
            })
        }

        fn requests(&self) -> Vec<HttpRequest> {
            self.requests.lock().expect("requests").clone()
        }
    }

    #[async_trait]
    impl Transport for FakeTransport {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
            self.requests.lock().expect("requests").push(request);
            self.responses.lock().expect("responses").remove(0)
        }
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "one shape for every scripted transport answer"
    )]
    fn response(status: u16, body: &str) -> Result<HttpResponse, TransportError> {
        Ok(HttpResponse {
            status,
            headers: Vec::new(),
            body: body.to_owned(),
        })
    }

    fn client(transport: Arc<FakeTransport>) -> NitrateHttpClient {
        NitrateHttpClient::new(transport, "http://nitrate.test/", "shared-key")
    }

    #[tokio::test]
    async fn sends_the_clojure_request_shape() {
        let transport = FakeTransport::new(vec![response(
            200,
            r#"{"type":"expiring","days-until-expiry":3}"#,
        )]);
        let profile_id = Uuid::from_u128(9);
        let warning = client(Arc::clone(&transport))
            .subscription_warning(profile_id)
            .await
            .expect("warning");
        assert_eq!(warning.expect("some").days_until_expiry, Some(3));

        let requests = transport.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(
            requests[0].uri,
            format!("http://nitrate.test/api/subscription-warning/{profile_id}")
        );
        assert_eq!(requests[0].body, "");
        assert!(requests[0]
            .headers
            .contains(&("x-shared-key".to_owned(), "shared-key".to_owned())));
        assert!(requests[0]
            .headers
            .contains(&("x-profile-id".to_owned(), profile_id.to_string())));
        assert!(requests[0]
            .headers
            .contains(&("accept".to_owned(), "application/json".to_owned())));
    }

    #[tokio::test]
    async fn retries_transport_failures_three_times() {
        let transport = FakeTransport::new(vec![
            Err(TransportError::Connect),
            Err(TransportError::Timeout),
            Err(TransportError::Connect),
        ]);
        let error = client(Arc::clone(&transport))
            .subscription_warning(Uuid::from_u128(1))
            .await
            .expect_err("unavailable");
        assert_eq!(transport.requests().len(), 3);
        let data = error.data().expect("data");
        assert_eq!(
            data.get_kw("type").and_then(Value::as_keyword),
            Some("nitrate-unavailable")
        );
        assert!(data
            .get_kw("hint")
            .and_then(Value::as_str)
            .expect("hint")
            .contains("nitrate is unreachable at"));
    }

    #[tokio::test]
    async fn server_errors_are_unavailable_without_a_retry() {
        let transport = FakeTransport::new(vec![response(503, "down")]);
        let error = client(Arc::clone(&transport))
            .subscription_warning(Uuid::from_u128(1))
            .await
            .expect_err("unavailable");
        assert_eq!(transport.requests().len(), 1);
        let data = error.data().expect("data");
        assert_eq!(data.get_kw("status"), Some(&Value::Integer(503)));
        assert_eq!(
            data.get_kw("hint").and_then(Value::as_str),
            Some("nitrate is unavailable, HTTP 503 at http://nitrate.test/api/subscription-warning/00000000-0000-0000-0000-000000000001")
        );
    }

    #[tokio::test]
    async fn client_errors_and_empty_bodies_answer_none() {
        for response in [response(404, ""), response(400, "nope"), response(204, "")] {
            let transport = FakeTransport::new(vec![response]);
            let warning = client(Arc::clone(&transport))
                .subscription_warning(Uuid::from_u128(1))
                .await
                .expect("warning");
            assert_eq!(warning, None);
            assert_eq!(transport.requests().len(), 1);
        }
    }

    #[test]
    fn parses_connectivity() {
        assert_eq!(
            parse_connectivity(r#"{"licenses":true}"#),
            Some(NitrateConnectivity { licenses: true })
        );
        assert_eq!(
            parse_connectivity(r#"{"licenses":false,"extra":1}"#),
            Some(NitrateConnectivity { licenses: false })
        );
        for body in ["null", "{}", r#"{"licenses":"yes"}"#, "[]", "nope"] {
            assert_eq!(parse_connectivity(body), None, "{body}");
        }
    }

    #[test]
    fn parses_owned_organizations() {
        let rows = parse_owned_organizations(
            r#"[{"id":"00000000-0000-0000-0000-00000000000a",
                 "name":"Acme","slug":"acme","team-count":3,
                 "member-count":9,"avatar-bg-url":"https://a.example/bg",
                 "logo-id":"00000000-0000-0000-0000-00000000000b"}]"#,
        )
        .expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].team_count, 3);
        assert_eq!(rows[0].member_count, 9);
        assert_eq!(rows[0].logo_id, Some(Uuid::from_u128(0x0b)));
        assert_eq!(
            rows[0].avatar_bg_url.as_deref(),
            Some("https://a.example/bg")
        );
    }

    #[test]
    fn rejects_bad_organization_rows() {
        for body in [
            r"{}",
            r#"[{"id":"nope","name":"a","slug":"a","team-count":1,"member-count":1}]"#,
            r#"[{"id":"00000000-0000-0000-0000-00000000000a","slug":"a","team-count":1,"member-count":1}]"#,
            r#"[{"id":"00000000-0000-0000-0000-00000000000a","name":"a","slug":"a","team-count":1.5,"member-count":1}]"#,
            r#"[{"id":"00000000-0000-0000-0000-00000000000a","name":"a","slug":"a","team-count":1,"member-count":1,"logo-id":7}]"#,
        ] {
            assert_eq!(parse_owned_organizations(body), None, "{body}");
        }
    }

    #[test]
    fn organization_values_add_the_custom_photo() {
        let organization = OwnedOrganizationSummary {
            id: Uuid::from_u128(1),
            name: "Acme".to_owned(),
            slug: "acme".to_owned(),
            team_count: 2,
            member_count: 4,
            avatar_bg_url: None,
            logo_id: Some(Uuid::from_u128(2)),
        };
        let value = organization_value(&organization, "http://penpot.example/");
        assert_eq!(
            value.get_kw("custom-photo").and_then(Value::as_str),
            Some("http://penpot.example/assets/by-id/00000000-0000-0000-0000-000000000002")
        );
        let value = organization_value(&organization, "http://penpot.example");
        assert_eq!(
            value.get_kw("custom-photo").and_then(Value::as_str),
            Some("http://penpot.example/assets/by-id/00000000-0000-0000-0000-000000000002")
        );
        let without_logo = OwnedOrganizationSummary {
            logo_id: None,
            ..organization
        };
        assert_eq!(
            organization_value(&without_logo, "http://penpot.example/").get_kw("custom-photo"),
            None
        );
    }

    #[tokio::test]
    async fn connectivity_uses_the_clojure_path() {
        let transport = FakeTransport::new(vec![response(200, r#"{"licenses":true}"#)]);
        let connectivity = client(Arc::clone(&transport))
            .connectivity()
            .await
            .expect("connectivity");
        assert_eq!(connectivity, Some(NitrateConnectivity { licenses: true }));
        let requests = transport.requests();
        assert_eq!(requests[0].uri, "http://nitrate.test/api/connectivity");
        assert!(requests[0]
            .headers
            .contains(&("x-profile-id".to_owned(), String::new())));
    }

    #[tokio::test]
    async fn owned_organizations_use_the_clojure_path() {
        let transport = FakeTransport::new(vec![response(
            200,
            r#"[{"id":"00000000-0000-0000-0000-00000000000a",
                 "name":"Acme","slug":"acme","team-count":1,"member-count":2}]"#,
        )]);
        let profile_id = Uuid::from_u128(5);
        let rows = client(Arc::clone(&transport))
            .owned_organizations_summary(profile_id)
            .await
            .expect("rows")
            .expect("some");
        assert_eq!(rows.len(), 1);
        assert_eq!(
            transport.requests()[0].uri,
            format!("http://nitrate.test/api/users/{profile_id}/owned-organizations-summary")
        );
    }

    #[test]
    fn parses_identity_and_redeem() {
        let identity =
            parse_identity(r#"{"nitrate-id":"n","public-key":"k","extra":1}"#).expect("identity");
        assert_eq!(identity.nitrate_id, "n");
        assert_eq!(identity.public_key, "k");
        assert_eq!(parse_identity(r#"{"nitrate-id":"n"}"#), None);
        assert_eq!(parse_identity("[]"), None);

        assert_eq!(
            parse_redeem(r#"{"cancel-at":null}"#),
            Some(RedeemCancel::Null)
        );
        assert_eq!(
            parse_redeem(r#"{"cancel-at":"2026-12-06T12:00:00Z"}"#),
            Some(RedeemCancel::At(1_796_558_400_000))
        );
        assert_eq!(parse_redeem("{}"), None);
        assert_eq!(parse_redeem(r#"{"cancel-at":"soon"}"#), None);
    }

    #[test]
    fn parses_owned_organization_summaries() {
        let body = r#"[{"id":"00000000-0000-0000-0000-00000000000a",
                       "name":"Acme",
                       "owner-id":"00000000-0000-0000-0000-00000000000b",
                       "teams":[{"id":"00000000-0000-0000-0000-00000000000c",
                                 "is-your-penpot":true}]}]"#;
        let rows = parse_organization_summaries(body).expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, Uuid::from_u128(0x0a));
        assert!(rows[0].teams[0].is_your_penpot);
        assert!(parse_organization_summaries(r#"{"id":"x"}"#).is_none());
    }

    #[test]
    fn parses_membership() {
        assert_eq!(
            parse_membership(
                r#"{"isMember":true,"organizationId":"00000000-0000-0000-0000-00000000000a",
                    "defaultTeamId":null,"createdAt":"2026-12-01T00:00:00Z"}"#
            ),
            Some(OrganizationMembership {
                is_member: true,
                organization_id: Some(Uuid::from_u128(0x0a)),
                created_at: Some(1_796_083_200_000),
            })
        );
        assert_eq!(
            parse_membership(r#"{"is-member":false}"#),
            Some(OrganizationMembership {
                is_member: false,
                organization_id: None,
                created_at: None,
            })
        );
        assert_eq!(
            parse_membership(r#"{"isMember":false,"organizationId":null}"#),
            Some(OrganizationMembership {
                is_member: false,
                organization_id: None,
                created_at: None,
            })
        );
        for body in [
            r"{}",
            r#"{"isMember":"yes"}"#,
            r#"{"isMember":true,"organizationId":"nope"}"#,
            r#"{"isMember":true,"organizationId":7}"#,
            "[]",
            "nope",
        ] {
            assert_eq!(parse_membership(body), None, "{body}");
        }
    }

    #[test]
    fn parses_organization_members() {
        assert_eq!(
            parse_organization_members(
                r#"["00000000-0000-0000-0000-00000000000a",
                    "00000000-0000-0000-0000-00000000000b"]"#
            ),
            Some(vec![Uuid::from_u128(0x0a), Uuid::from_u128(0x0b)])
        );
        assert_eq!(parse_organization_members("[]"), Some(Vec::new()));
        for body in [r"{}", r#"["nope"]"#, r"[7]", "null"] {
            assert_eq!(parse_organization_members(body), None, "{body}");
        }
    }

    #[tokio::test]
    async fn membership_and_member_list_use_the_clojure_paths() {
        let organization_id = Uuid::from_u128(0x0a);
        let profile_id = Uuid::from_u128(7);
        let transport = FakeTransport::new(vec![
            response(
                200,
                r#"{"isMember":true,"organizationId":"00000000-0000-0000-0000-00000000000a"}"#,
            ),
            response(200, r#"["00000000-0000-0000-0000-000000000007"]"#),
        ]);
        let client = client(Arc::clone(&transport));
        let membership = client
            .organization_membership(profile_id, organization_id)
            .await
            .expect("membership")
            .expect("some");
        assert!(membership.is_member);
        let members = client
            .organization_members(organization_id)
            .await
            .expect("members")
            .expect("some");
        assert_eq!(members, vec![profile_id]);

        let requests = transport.requests();
        assert_eq!(
            requests[0].uri,
            format!("http://nitrate.test/api/organizations/{organization_id}/members/{profile_id}")
        );
        assert!(requests[0]
            .headers
            .contains(&("x-profile-id".to_owned(), profile_id.to_string())));
        assert_eq!(
            requests[1].uri,
            format!("http://nitrate.test/api/organizations/{organization_id}/members-list")
        );
        assert!(requests[1]
            .headers
            .contains(&("x-profile-id".to_owned(), String::new())));
    }

    #[test]
    fn parses_organization_permissions() {
        let permissions = parse_organization_permissions(
            r#"{"organizationId":"00000000-0000-0000-0000-00000000000a",
                "ownerId":"00000000-0000-0000-0000-00000000000b",
                "permissions":{"newTeamMembers":"members","moveTeams":"always"}}"#,
        )
        .expect("permissions");
        assert_eq!(permissions.organization_id, Uuid::from_u128(0x0a));
        assert_eq!(permissions.owner_id, Uuid::from_u128(0x0b));
        assert_eq!(
            permissions
                .permissions
                .get("new-team-members")
                .map(String::as_str),
            Some("members")
        );
        assert_eq!(
            permissions
                .permissions
                .get("move-teams")
                .map(String::as_str),
            Some("always")
        );
        assert!(!permissions.allows_anybody());

        let defaults = parse_organization_permissions(
            r#"{"organization-id":"00000000-0000-0000-0000-00000000000a",
                "owner-id":"00000000-0000-0000-0000-00000000000b",
                "permissions":{}}"#,
        )
        .expect("defaults");
        assert!(
            defaults.allows_anybody(),
            "the missing value defaults to anyone"
        );

        let anyone = parse_organization_permissions(
            r#"{"organization-id":"00000000-0000-0000-0000-00000000000a",
                "owner-id":"00000000-0000-0000-0000-00000000000b",
                "permissions":{"new-team-members":"anyone"}}"#,
        )
        .expect("anyone");
        assert!(anyone.allows_anybody());
    }

    #[test]
    fn rejects_bad_permission_payloads() {
        for body in [
            r"{}",
            r#"{"organization-id":"00000000-0000-0000-0000-00000000000a"}"#,
            r#"{"organization-id":"nope","owner-id":"00000000-0000-0000-0000-00000000000b","permissions":{}}"#,
            r#"{"organization-id":"00000000-0000-0000-0000-00000000000a","owner-id":"00000000-0000-0000-0000-00000000000b","permissions":{"new-team-members":null}}"#,
            r#"{"organization-id":"00000000-0000-0000-0000-00000000000a","owner-id":"00000000-0000-0000-0000-00000000000b","permissions":{"new-team-members":7}}"#,
            r#"{"organization-id":"00000000-0000-0000-0000-00000000000a","owner-id":"00000000-0000-0000-0000-00000000000b","permissions":[]}"#,
            "[]",
            "nope",
        ] {
            assert_eq!(parse_organization_permissions(body), None, "{body}");
        }
    }

    #[tokio::test]
    async fn organization_permissions_use_the_clojure_path() {
        let organization_id = Uuid::from_u128(0x0a);
        let transport = FakeTransport::new(vec![response(
            200,
            r#"{"organizationId":"00000000-0000-0000-0000-00000000000a",
                "ownerId":"00000000-0000-0000-0000-00000000000b",
                "permissions":{"newTeamMembers":"members"}}"#,
        )]);
        let permissions = client(Arc::clone(&transport))
            .organization_permissions(organization_id)
            .await
            .expect("permissions")
            .expect("some");
        assert!(!permissions.allows_anybody());
        let requests = transport.requests();
        assert_eq!(
            requests[0].uri,
            format!("http://nitrate.test/api/organizations/{organization_id}/permissions")
        );
        assert!(requests[0]
            .headers
            .contains(&("x-profile-id".to_owned(), String::new())));
    }

    #[test]
    fn parses_organization_summary() {
        let summary = parse_organization_summary(
            r#"{"id":"00000000-0000-0000-0000-00000000000a",
                "name":"Acme",
                "owner-id":"00000000-0000-0000-0000-00000000000b",
                "teams":[
                  {"id":"00000000-0000-0000-0000-00000000000c","is-your-penpot":true},
                  {"id":"00000000-0000-0000-0000-00000000000d","isYourPenpot":false}]}"#,
        )
        .expect("summary");
        assert_eq!(summary.id, Uuid::from_u128(0x0a));
        assert_eq!(summary.name, "Acme");
        assert_eq!(summary.owner_id, Uuid::from_u128(0x0b));
        assert_eq!(
            summary.teams,
            vec![
                OrganizationTeam {
                    id: Uuid::from_u128(0x0c),
                    is_your_penpot: true,
                },
                OrganizationTeam {
                    id: Uuid::from_u128(0x0d),
                    is_your_penpot: false,
                },
            ]
        );

        for body in [
            r"{}",
            r#"{"id":"00000000-0000-0000-0000-00000000000a","name":"A","owner-id":"00000000-0000-0000-0000-00000000000b"}"#,
            r#"{"id":"nope","name":"A","owner-id":"00000000-0000-0000-0000-00000000000b","teams":[]}"#,
            r#"{"id":"00000000-0000-0000-0000-00000000000a","name":"A","owner-id":"00000000-0000-0000-0000-00000000000b","teams":[{"id":"00000000-0000-0000-0000-00000000000c"}]}"#,
            r#"{"id":"00000000-0000-0000-0000-00000000000a","name":"A","owner-id":"00000000-0000-0000-0000-00000000000b","teams":[{"id":"00000000-0000-0000-0000-00000000000c","is-your-penpot":"yes"}]}"#,
            r#"{"id":"00000000-0000-0000-0000-00000000000a","name":"A","owner-id":"00000000-0000-0000-0000-00000000000b","teams":{}}"#,
            "[]",
            "nope",
        ] {
            assert_eq!(parse_organization_summary(body), None, "{body}");
        }
    }

    #[test]
    fn parses_the_organization_branding() {
        let summary = parse_organization_summary(
            r#"{"id":"00000000-0000-0000-0000-00000000000a",
                "name":"Acme",
                "owner-id":"00000000-0000-0000-0000-00000000000b",
                "logo-id":"00000000-0000-0000-0000-00000000000e",
                "avatar-bg-url":"https://acme.example/avatar.svg",
                "sso-active":true,
                "teams":[]}"#,
        )
        .expect("summary");
        assert_eq!(summary.logo_id, Some(Uuid::from_u128(0x0e)));
        assert_eq!(
            summary.avatar_bg_url.as_deref(),
            Some("https://acme.example/avatar.svg")
        );
        assert!(summary.sso_active);

        let plain = parse_organization_summary(
            r#"{"id":"00000000-0000-0000-0000-00000000000a",
                "name":"Acme",
                "owner-id":"00000000-0000-0000-0000-00000000000b",
                "logo-id":null,
                "avatar-bg-url":null,
                "sso-active":null,
                "teams":[]}"#,
        )
        .expect("summary");
        assert_eq!(plain.logo_id, None);
        assert_eq!(plain.avatar_bg_url, None);
        assert!(!plain.sso_active);

        assert_eq!(
            parse_organization_summary(
                r#"{"id":"00000000-0000-0000-0000-00000000000a",
                    "name":"Acme",
                    "owner-id":"00000000-0000-0000-0000-00000000000b",
                    "logo-id":"nope",
                    "teams":[]}"#,
            ),
            None
        );
        assert_eq!(
            parse_organization_summary(
                r#"{"id":"00000000-0000-0000-0000-00000000000a",
                    "name":"Acme",
                    "owner-id":"00000000-0000-0000-0000-00000000000b",
                    "sso-active":"yes",
                    "teams":[]}"#,
            ),
            None
        );
    }

    #[test]
    fn initials_take_the_first_letter_of_each_word() {
        assert_eq!(initials("John Doe"), "JD");
        assert_eq!(initials("acme"), "A");
        assert_eq!(initials("123 Alpha ## beta"), "AB");
        assert_eq!(initials("  penpot   design  tool "), "PD");
        assert_eq!(initials(""), "");
        assert_eq!(initials("!!! ???"), "");
    }

    #[tokio::test]
    async fn organization_summary_uses_the_clojure_path() {
        let organization_id = Uuid::from_u128(0x0a);
        let transport = FakeTransport::new(vec![response(
            200,
            r#"{"id":"00000000-0000-0000-0000-00000000000a",
                "name":"Acme",
                "owner-id":"00000000-0000-0000-0000-00000000000b",
                "teams":[{"id":"00000000-0000-0000-0000-00000000000c",
                          "is-your-penpot":false}]}"#,
        )]);
        let summary = client(Arc::clone(&transport))
            .organization_summary(organization_id)
            .await
            .expect("summary")
            .expect("some");
        assert_eq!(summary.teams.len(), 1);
        let requests = transport.requests();
        assert_eq!(
            requests[0].uri,
            format!("http://nitrate.test/api/organizations/{organization_id}/summary")
        );
        assert!(requests[0]
            .headers
            .contains(&("x-profile-id".to_owned(), String::new())));
    }

    #[tokio::test]
    async fn remove_team_uses_the_clojure_path() {
        let organization_id = Uuid::from_u128(0x0a);
        let team_id = Uuid::from_u128(0x0b);
        let transport = FakeTransport::new(vec![response(204, "")]);
        client(Arc::clone(&transport))
            .remove_team_from_organization(organization_id, team_id)
            .await
            .expect("remove team");
        let requests = transport.requests();
        assert_eq!(requests[0].method, "POST");
        assert_eq!(
            requests[0].uri,
            format!("http://nitrate.test/api/organizations/{organization_id}/remove-team")
        );
        assert_eq!(requests[0].body, format!(r#"{{"teamId":"{team_id}"}}"#));
        assert!(requests[0]
            .headers
            .contains(&("x-profile-id".to_owned(), String::new())));
    }

    #[tokio::test]
    async fn remove_profile_uses_the_clojure_path() {
        let profile_id = Uuid::from_u128(0x0a);
        let organization_id = Uuid::from_u128(0x0b);
        let transport = FakeTransport::new(vec![response(204, "")]);
        client(Arc::clone(&transport))
            .remove_profile_from_organization(
                profile_id,
                organization_id,
                Some(profile_id),
                Some("organization-member"),
            )
            .await
            .expect("remove profile");
        let requests = transport.requests();
        assert_eq!(requests[0].method, "POST");
        assert_eq!(
            requests[0].uri,
            format!("http://nitrate.test/api/organizations/{organization_id}/remove-user")
        );
        let body: Json = serde_json::from_str(&requests[0].body).expect("json");
        assert_eq!(body["userId"], Json::String(profile_id.to_string()));
        assert_eq!(
            body["userWhoDeleteMember"],
            Json::String(profile_id.to_string())
        );
        assert_eq!(
            body["deletedByRole"],
            Json::String("organization-member".to_owned())
        );
        assert!(requests[0]
            .headers
            .contains(&("x-profile-id".to_owned(), String::new())));
    }

    #[tokio::test]
    async fn delete_team_uses_the_clojure_path() {
        let team_id = Uuid::from_u128(0x0b);
        let transport = FakeTransport::new(vec![response(204, "")]);
        client(Arc::clone(&transport))
            .delete_team(team_id)
            .await
            .expect("delete team");
        let requests = transport.requests();
        assert_eq!(requests[0].method, "DELETE");
        assert_eq!(
            requests[0].uri,
            format!("http://nitrate.test/api/teams/{team_id}")
        );
        assert!(requests[0]
            .headers
            .contains(&("x-profile-id".to_owned(), String::new())));
    }

    #[test]
    fn sanitizes_the_organization_prefix() {
        assert_eq!(sanitize_string("  Acme   Org!  "), "Acme Org");
        assert_eq!(sanitize_string("A&B (C) _x-y_"), "AB (C) _x-y_");
        assert_eq!(sanitize_string(""), "");
    }

    #[test]
    fn validates_the_requested_leave_sets() {
        let teams = vec![
            NitrateTeamRow {
                id: Uuid::from_u128(1),
                name: "Default".to_owned(),
                is_owner: true,
                member_count: 3,
                member_ids: vec![Uuid::from_u128(9)],
            },
            NitrateTeamRow {
                id: Uuid::from_u128(2),
                name: "Solo".to_owned(),
                is_owner: true,
                member_count: 1,
                member_ids: vec![Uuid::from_u128(9)],
            },
            NitrateTeamRow {
                id: Uuid::from_u128(3),
                name: "Shared".to_owned(),
                is_owner: true,
                member_count: 2,
                member_ids: vec![Uuid::from_u128(9), Uuid::from_u128(10)],
            },
            NitrateTeamRow {
                id: Uuid::from_u128(4),
                name: "Exit".to_owned(),
                is_owner: false,
                member_count: 2,
                member_ids: vec![Uuid::from_u128(9), Uuid::from_u128(11)],
            },
        ];
        let valid = calculate_valid_teams(&teams, Uuid::from_u128(1));
        let caller = Uuid::from_u128(9);
        let ok = vec![
            LeaveTeam {
                id: Uuid::from_u128(3),
                reassign_to: Some(Uuid::from_u128(10)),
            },
            LeaveTeam {
                id: Uuid::from_u128(4),
                reassign_to: None,
            },
        ];
        assert!(valid_leave_request(
            &valid,
            &teams,
            caller,
            &[Uuid::from_u128(2)],
            &ok,
        ));
        let self_reassign = vec![
            LeaveTeam {
                id: Uuid::from_u128(3),
                reassign_to: Some(caller),
            },
            LeaveTeam {
                id: Uuid::from_u128(4),
                reassign_to: None,
            },
        ];
        assert!(!valid_leave_request(
            &valid,
            &teams,
            caller,
            &[Uuid::from_u128(2)],
            &self_reassign,
        ));
        let stranger_reassign = vec![
            LeaveTeam {
                id: Uuid::from_u128(3),
                reassign_to: Some(Uuid::from_u128(12)),
            },
            LeaveTeam {
                id: Uuid::from_u128(4),
                reassign_to: None,
            },
        ];
        assert!(!valid_leave_request(
            &valid,
            &teams,
            caller,
            &[Uuid::from_u128(2)],
            &stranger_reassign,
        ));
        assert!(!valid_leave_request(&valid, &teams, caller, &[], &ok,));
        assert!(!valid_leave_request(
            &valid,
            &teams,
            caller,
            &[Uuid::from_u128(2)],
            &ok[..1],
        ));
    }

    fn team_row(id: u128, is_owner: bool, member_count: i64) -> NitrateTeamRow {
        NitrateTeamRow {
            id: Uuid::from_u128(id),
            name: format!("team-{id}"),
            is_owner,
            member_count,
            member_ids: Vec::new(),
        }
    }

    #[test]
    fn calculates_the_valid_leave_teams() {
        let teams = vec![
            team_row(1, true, 3),
            team_row(2, true, 1),
            team_row(3, true, 2),
            team_row(4, false, 2),
            team_row(5, false, 1),
        ];
        let valid = calculate_valid_teams(&teams, Uuid::from_u128(1));
        assert_eq!(
            valid.default_team.as_ref().map(|team| team.id),
            Some(Uuid::from_u128(1))
        );
        assert_eq!(valid.to_delete_ids, vec![Uuid::from_u128(2)]);
        assert_eq!(
            valid
                .to_transfer
                .iter()
                .map(|team| team.id)
                .collect::<Vec<_>>(),
            vec![Uuid::from_u128(3)]
        );
        assert_eq!(
            valid.to_exit.iter().map(|team| team.id).collect::<Vec<_>>(),
            vec![Uuid::from_u128(4)]
        );
        assert!(
            valid.default_team.is_some(),
            "the caller must own or join the default team"
        );
        assert!(calculate_valid_teams(&teams, Uuid::from_u128(9))
            .default_team
            .is_none());
    }

    #[test]
    fn builds_the_leave_plan_from_file_counts() {
        let teams_to_delete = [2, 3, 4].map(Uuid::from_u128);
        let file_counts = HashMap::from([(Uuid::from_u128(2), 2)]);
        let plan = build_leave_plan(&file_counts, Uuid::from_u128(1), &teams_to_delete);
        assert_eq!(
            plan.deletable_team_ids,
            vec![Uuid::from_u128(3), Uuid::from_u128(4)]
        );
        assert_eq!(plan.detach_team_ids, vec![Uuid::from_u128(2)]);

        let file_counts = HashMap::from([(Uuid::from_u128(1), 1), (Uuid::from_u128(2), 2)]);
        let plan = build_leave_plan(&file_counts, Uuid::from_u128(1), &teams_to_delete);
        assert_eq!(
            plan.deletable_team_ids,
            vec![Uuid::from_u128(3), Uuid::from_u128(4)]
        );
        assert_eq!(
            plan.detach_team_ids,
            vec![Uuid::from_u128(2), Uuid::from_u128(1)]
        );
    }

    #[test]
    fn parses_organization_sso() {
        let organization_id = Uuid::from_u128(0x11);
        let full = parse_organization_sso(&format!(
            r#"{{"organization-id":"{organization_id}","active":true,
                 "provider":"okta","client-id":"cid","client-secret":"secret",
                 "issuer":"https://idp.example"}}"#
        ))
        .expect("sso");
        assert_eq!(
            full,
            OrganizationSso {
                organization_id,
                active: true,
                provider: Some("okta".to_owned()),
                client_id: Some("cid".to_owned()),
                client_secret: Some("secret".to_owned()),
                issuer: Some("https://idp.example".to_owned()),
            }
        );

        let minimal =
            parse_organization_sso(&format!(r#"{{"organizationId":"{organization_id}"}}"#))
                .expect("minimal");
        assert!(!minimal.active);
        assert_eq!(minimal.issuer, None);

        for body in [
            "null",
            "[]",
            "{}",
            r#"{"organization-id":"nope"}"#,
            r#"{"organization-id":"00000000-0000-0000-0000-000000000011",
                "active":"yes"}"#,
            r#"{"organization-id":"00000000-0000-0000-0000-000000000011",
                "issuer":7}"#,
            "nope",
        ] {
            assert_eq!(parse_organization_sso(body), None, "{body}");
        }
    }

    #[tokio::test]
    async fn organization_sso_reads_the_admin_console_endpoint() {
        let organization_id = Uuid::from_u128(0x21);
        let transport = FakeTransport::new(vec![response(
            200,
            r#"{"organization-id":"00000000-0000-0000-0000-000000000021",
                "active":true,"issuer":"https://idp.example"}"#,
        )]);
        let sso = client(Arc::clone(&transport))
            .organization_sso(organization_id)
            .await
            .expect("sso")
            .expect("some");
        assert!(sso.active);

        let requests = transport.requests();
        assert_eq!(requests[0].method, "GET");
        assert_eq!(
            requests[0].uri,
            format!("http://nitrate.test/api/organizations/{organization_id}/sso")
        );
        assert!(requests[0]
            .headers
            .contains(&("x-shared-key".to_owned(), "shared-key".to_owned())));
    }

    #[tokio::test]
    async fn organization_sso_by_team_reads_the_team_endpoint() {
        let team_id = Uuid::from_u128(0x22);
        let transport = FakeTransport::new(vec![response(
            200,
            r#"{"organization-id":"00000000-0000-0000-0000-000000000021",
                "active":false}"#,
        )]);
        let sso = client(Arc::clone(&transport))
            .organization_sso_by_team(team_id)
            .await
            .expect("sso")
            .expect("some");
        assert!(!sso.active);
        assert_eq!(
            transport.requests()[0].uri,
            format!("http://nitrate.test/api/teams/{team_id}/sso")
        );
    }

    #[tokio::test]
    async fn discovers_the_authorization_endpoint() {
        let transport = FakeTransport::new(vec![response(
            200,
            r#"{"authorization_endpoint":"https://idp.example/authorize",
                "token_endpoint":"https://idp.example/token"}"#,
        )]);
        let endpoint = HttpOidcDiscovery::new(Arc::clone(&transport) as Arc<dyn Transport>)
            .authorization_endpoint("https://idp.example/")
            .await
            .expect("endpoint");
        assert_eq!(endpoint, "https://idp.example/authorize");

        let requests = transport.requests();
        assert_eq!(
            requests[0].uri,
            "https://idp.example/.well-known/openid-configuration"
        );
        assert_eq!(requests[0].method, "GET");
        assert!(requests[0]
            .headers
            .contains(&("accept".to_owned(), "application/json".to_owned())));
    }

    fn organization_sso() -> OrganizationSso {
        OrganizationSso {
            organization_id: Uuid::from_u128(0x44),
            active: true,
            provider: Some("oidc".to_owned()),
            client_id: Some("client".to_owned()),
            client_secret: Some("secret".to_owned()),
            issuer: Some("https://idp.example".to_owned()),
        }
    }

    #[tokio::test]
    async fn validates_the_sso_client_with_an_invalid_grant_probe() {
        let transport = FakeTransport::new(vec![
            response(
                200,
                r#"{"authorization_endpoint":"https://idp.example/authorize",
                    "token_endpoint":"https://idp.example/token"}"#,
            ),
            response(400, r#"{"error":"invalid_grant"}"#),
        ]);
        let valid = HttpOidcDiscovery::new(Arc::clone(&transport) as Arc<dyn Transport>)
            .validate_organization_sso(&organization_sso(), "https://penpot.example")
            .await
            .expect("validation");
        assert!(valid);

        let requests = transport.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1].method, "POST");
        assert_eq!(requests[1].uri, "https://idp.example/token");
        assert!(requests[1].body.contains("client_id=client"));
        assert!(requests[1].body.contains("client_secret=secret"));
        assert!(requests[1].body.contains("code=penpot-sso-config-probe"));
        assert!(requests[1]
            .body
            .contains("redirect_uri=https%3A%2F%2Fpenpot.example%2Fapi%2Fauth%2Foidc%2Fcallback"));
    }

    #[tokio::test]
    async fn rejects_sso_client_credentials_the_token_endpoint_refuses() {
        let transport = FakeTransport::new(vec![
            response(
                200,
                r#"{"authorization_endpoint":"https://idp.example/authorize",
                    "token_endpoint":"https://idp.example/token"}"#,
            ),
            response(401, r#"{"error":"invalid_client"}"#),
        ]);
        let valid = HttpOidcDiscovery::new(Arc::clone(&transport) as Arc<dyn Transport>)
            .validate_organization_sso(&organization_sso(), "https://penpot.example")
            .await
            .expect("validation");
        assert!(!valid);
    }

    #[tokio::test]
    async fn rejects_an_incomplete_sso_without_a_request() {
        let transport = FakeTransport::new(vec![]);
        let mut sso = organization_sso();
        sso.client_secret = Some(" ".to_owned());
        let valid = HttpOidcDiscovery::new(Arc::clone(&transport) as Arc<dyn Transport>)
            .validate_organization_sso(&sso, "https://penpot.example")
            .await
            .expect("validation");
        assert!(!valid);
        assert!(transport.requests().is_empty());
    }

    #[tokio::test]
    async fn discovery_failures_become_invalid_sso_config() {
        for (answer, status_code) in [
            (Err(TransportError::Connect), None),
            (response(503, "down"), Some(503)),
            (
                response(200, r#"{"token_endpoint":"https://idp.example/token"}"#),
                Some(200),
            ),
            (response(200, "nope"), Some(200)),
        ] {
            let transport = FakeTransport::new(vec![answer]);
            let error = HttpOidcDiscovery::new(Arc::clone(&transport) as Arc<dyn Transport>)
                .authorization_endpoint("https://idp.example")
                .await
                .expect_err("invalid config");
            let data = error.data().expect("data");
            assert_eq!(
                data.get_kw("type").and_then(Value::as_keyword),
                Some("validation")
            );
            assert_eq!(
                data.get_kw("code").and_then(Value::as_keyword),
                Some("invalid-sso-config")
            );
            assert_eq!(
                data.get_kw("discover-uri").and_then(Value::as_str),
                Some("https://idp.example/.well-known/openid-configuration")
            );
            assert_eq!(
                data.get_kw("response-status-code"),
                status_code.map(Value::Integer).as_ref()
            );
        }
    }

    #[test]
    fn builds_the_organization_sso_redirect() {
        let token = Token::new("state-secret").expect("token");
        let now_ms = 1_700_000_000_000;
        let organization_id = Uuid::from_u128(0x31);
        let sso = OrganizationSso {
            organization_id,
            active: true,
            provider: None,
            client_id: Some("client-123".to_owned()),
            client_secret: None,
            issuer: Some("https://idp.example".to_owned()),
        };
        let redirect = build_sso_redirect(
            &token,
            "http://penpot.test/?ignored=1#/workspace",
            &sso,
            "https://idp.example",
            "https://idp.example/authorize",
            "https://penpot.example/#/workspace",
            organization_id,
            now_ms,
        )
        .expect("redirect");

        let url = url::Url::parse(&redirect).expect("url");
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
        assert_eq!(query.get("scope").map(String::as_str), Some(OIDC_SCOPES));

        let state = token
            .without_header()
            .decode_claims(query.get("state").expect("state"))
            .expect("claims");
        assert_eq!(state.get_kw("iss").and_then(Value::as_str), Some("oidc"));
        assert_eq!(
            state.get_kw("dest-url").and_then(Value::as_str),
            Some("https://penpot.example/#/workspace")
        );
        assert_eq!(
            state.get_kw("organization-id").and_then(Value::as_uuid),
            Some(organization_id)
        );
        assert_eq!(
            state.get_kw("issuer").and_then(Value::as_str),
            Some("https://idp.example")
        );
        assert_eq!(
            state.get_kw("exp"),
            Some(&Value::Instant(now_ms + SSO_STATE_LIFETIME_MS))
        );
        assert!(state.get_kw("iat").is_some());
    }

    #[test]
    fn sso_callback_replaces_the_public_path() {
        assert_eq!(
            oidc_callback_uri("http://penpot.test/?a=1#frag").expect("callback"),
            "http://penpot.test/api/auth/oidc/callback"
        );
        assert_eq!(
            oidc_callback_uri("https://penpot.test/base/path").expect("callback"),
            "https://penpot.test/api/auth/oidc/callback"
        );
        assert!(oidc_callback_uri("not a uri").is_err());
    }

    #[test]
    fn parses_team_organization() {
        let organization_id = Uuid::from_u128(0x41);
        assert_eq!(
            parse_team_organization(&format!(
                r#"{{"id":"00000000-0000-0000-0000-000000000042",
                     "organization":{{"id":"{organization_id}"}}}}"#
            )),
            Some(TeamOrganization {
                organization_id: Some(organization_id)
            })
        );
        assert_eq!(
            parse_team_organization(r#"{"organization":null}"#),
            Some(TeamOrganization {
                organization_id: None
            })
        );
        assert_eq!(
            parse_team_organization(r#"{"id":"00000000-0000-0000-0000-000000000042"}"#),
            Some(TeamOrganization {
                organization_id: None
            })
        );
        for body in [
            "null",
            "[]",
            r#"{"organization":7}"#,
            r#"{"organization":{}}"#,
            r#"{"organization":{"id":"nope"}}"#,
            "nope",
        ] {
            assert_eq!(parse_team_organization(body), None, "{body}");
        }
    }

    #[test]
    fn reads_the_organization_policies() {
        let owner = Uuid::from_u128(1);
        let stranger = Uuid::from_u128(2);
        let with = |key: &str, value: &str| OrganizationPermissions {
            organization_id: Uuid::from_u128(9),
            owner_id: owner,
            permissions: HashMap::from([(key.to_owned(), value.to_owned())]),
        };

        assert!(with("create-teams", "any").allows_create_team(stranger));
        assert!(!with("create-teams", "onlyMe").allows_create_team(stranger));
        assert!(with("create-teams", "onlyMe").allows_create_team(owner));
        assert!(OrganizationPermissions {
            organization_id: Uuid::from_u128(9),
            owner_id: owner,
            permissions: HashMap::new(),
        }
        .allows_create_team(stranger));

        assert!(with("move-teams", "always").allows_move_team_to(false));
        assert!(with("move-teams", "myOrganizations").allows_move_team_to(true));
        assert!(!with("move-teams", "myOrganizations").allows_move_team_to(false));
        assert!(!with("move-teams", "never").allows_move_team_to(true));
        assert!(OrganizationPermissions {
            organization_id: Uuid::from_u128(9),
            owner_id: owner,
            permissions: HashMap::new(),
        }
        .allows_move_team_to(false));
    }

    #[tokio::test]
    async fn team_organization_reads_the_admin_console_team() {
        let team_id = Uuid::from_u128(0x43);
        let transport = FakeTransport::new(vec![response(
            200,
            r#"{"id":"00000000-0000-0000-0000-000000000043",
                "is-your-penpot":false,
                "organization":{"id":"00000000-0000-0000-0000-000000000044"}}"#,
        )]);
        let team = client(Arc::clone(&transport))
            .team_organization(team_id)
            .await
            .expect("team")
            .expect("some");
        assert_eq!(team.organization_id, Some(Uuid::from_u128(0x44)));
        assert_eq!(
            transport.requests()[0].uri,
            format!("http://nitrate.test/api/teams/{team_id}")
        );
    }

    #[tokio::test]
    async fn set_team_organization_posts_the_team() {
        let organization_id = Uuid::from_u128(0x45);
        let team_id = Uuid::from_u128(0x46);
        let logo_id = Uuid::from_u128(0x47);
        let transport = FakeTransport::new(vec![response(
            200,
            r#"{"id":"00000000-0000-0000-0000-000000000046",
                "organization":{"name":"Acme",
                                "logoId":"00000000-0000-0000-0000-000000000047"}}"#,
        )]);
        let team = client(Arc::clone(&transport))
            .set_team_organization(organization_id, team_id)
            .await
            .expect("added")
            .expect("team");
        let team = team.as_map().expect("team map");
        assert_eq!(team.get_kw("id"), Some(&Value::Uuid(Uuid::from_u128(0x46))));
        let organization = team
            .get_kw("organization")
            .and_then(Value::as_map)
            .expect("organization");
        assert_eq!(organization.get_kw("name"), Some(&Value::str("Acme")));
        assert_eq!(organization.get_kw("logo-id"), Some(&Value::Uuid(logo_id)));

        let requests = transport.requests();
        assert_eq!(requests[0].method, "POST");
        assert_eq!(
            requests[0].uri,
            format!("http://nitrate.test/api/organizations/{organization_id}/add-team")
        );
        let body: Json = serde_json::from_str(&requests[0].body).expect("json");
        assert_eq!(body["teamId"], team_id.to_string());
        assert_eq!(body["isYourPenpot"], false);
    }

    #[tokio::test]
    async fn add_profile_to_organization_posts_the_member() {
        let organization_id = Uuid::from_u128(0x47);
        let team_id = Uuid::from_u128(0x48);
        let profile_id = Uuid::from_u128(0x49);
        let transport = FakeTransport::new(vec![response(
            200,
            r#"{"is-member":true,"organization-id":"00000000-0000-0000-0000-000000000047"}"#,
        )]);
        let membership = client(Arc::clone(&transport))
            .add_profile_to_organization(profile_id, organization_id, team_id, Some("a@b.c"))
            .await
            .expect("membership")
            .expect("some");
        assert!(membership.is_member);

        let requests = transport.requests();
        assert_eq!(requests[0].method, "POST");
        assert_eq!(
            requests[0].uri,
            format!("http://nitrate.test/api/organizations/{organization_id}/add-user")
        );
        let body: Json = serde_json::from_str(&requests[0].body).expect("json");
        assert_eq!(body["userId"], profile_id.to_string());
        assert_eq!(body["teamId"], team_id.to_string());
        assert_eq!(body["email"], "a@b.c");
    }
}
