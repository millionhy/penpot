//! Team invitation creation, invitation tokens and the invite email (M29).
//!
//! Ports `create-team-invitations` and `get-team-invitation-token` from
//! `app.rpc.commands.teams-invitations`. The command stores one row per
//! `(team, email)` pair and enqueues the Clojure `sendmail` task with the
//! rendered `invite-to-team` template, in the same transaction as the row.
//!
//! Not ported, on purpose:
//!
//! * the organization / Nitrate branch and its long-lived tokens;
//! * team access requests (the auto-join path of `create-team-invitations`);
//! * audit events and broadcasts (the `invitations-per-team` and
//!   `profiles-per-team` quotes run when a checker is given);
//! * the `email-verification`-disabled shortcut that adds an existing
//!   profile to the team without the mail round trip (the flag is on by
//!   default, and the server has no team-add path to reuse here);
//! * the email-domain blacklist;
//! * the per-profile bounce/complaint thresholds of `allow-send-emails?`
//!   (the `is_muted` column of both the inviter and the invitee, and the
//!   global bounce/complaint report checks, are ported).
//!
//! Each batch of invitation rows and their mail tasks commit in one
//! transaction, like Clojure's `db/tx-run!`, and
//! `create-team-with-invitations` creates the team in that same transaction.
//! Duplicate addresses in the `invitations` vector collapse into one row and
//! one token here; Clojure writes the row twice and returns two tokens.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use mailer::{
    render_invite_to_team, render_request_access, InviteTeamEmail, RequestAccessEmail,
    RequestAccessKind,
};
use transit::{Set, Value};
use uuid::Uuid;

use crate::auth::Clock;
use crate::commands::projects::RoleFlags;
use crate::commands::teams::{created_team_map, team_name, CreatedTeam, TeamRole};
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::quotes::{QuoteChecker, QuoteRequest, QuoteTarget};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::{authentication_required, cause, not_found, params_validation};

/// `max-invitations-by-request-threshold`.
pub const MAX_INVITATIONS: usize = 25;

/// Seven days, the `ct/in-future "168h"` of a team invitation.
pub const INVITATION_LIFETIME_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// Thirty days, the `ct/in-future {:days 30}` of the profile identity token.
pub const IDENTITY_LIFETIME_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// The team fields an invitation needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteTeam {
    pub id: Uuid,
    pub name: String,
}

/// The inviting profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviterProfile {
    pub id: Uuid,
    pub fullname: String,
    pub is_muted: bool,
}

/// The invited profile, when the email already belongs to one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteeProfile {
    pub id: Uuid,
    pub email: String,
    /// `profile.is_muted`, checked like `teams/check-profile-muted`.
    pub is_muted: bool,
    /// `props.notifications.email-invites` is not `:none`.
    pub allow_email_invites: bool,
}

/// The stored row of one invitation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitationDetails {
    pub role: String,
    pub created_by: Option<Uuid>,
    pub email_to: String,
    pub valid_until_ms: i64,
}

/// A bounce or complaint report for the invited email.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmailReports {
    pub bounce: bool,
    pub complaint: bool,
}

/// One invitation to insert or refresh.
#[derive(Debug, Clone, PartialEq)]
pub struct NewInvitation {
    pub id: Uuid,
    pub team_id: Uuid,
    pub email: String,
    pub role: TeamRole,
    pub created_by: Uuid,
    pub valid_until_ms: i64,
    pub now_ms: i64,
    /// The `sendmail` props, ready for `task.props`.
    pub mail: Option<Value>,
}

/// What the upsert did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredInvitation {
    /// The row was refreshed in the last five minutes, so no mail went out.
    pub recent: bool,
}

/// Team, profile and invitation reads plus the invitation upsert.
#[async_trait]
pub trait InvitationStore: Send + Sync {
    async fn team_permissions(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
    ) -> Result<Option<RoleFlags>, Cause>;

    async fn team(&self, team_id: Uuid) -> Result<Option<InviteTeam>, Cause>;

    async fn profile(&self, profile_id: Uuid) -> Result<Option<InviterProfile>, Cause>;

    async fn profile_by_email(&self, email: &str) -> Result<Option<InviteeProfile>, Cause>;

    /// The invitation row, live or expired; expiry is checked by the caller.
    async fn invitation(
        &self,
        team_id: Uuid,
        email: &str,
    ) -> Result<Option<InvitationDetails>, Cause>;

    /// `profile/clean-email` normalized emails of `team_profile_rel`.
    async fn member_emails(&self, team_id: Uuid) -> Result<BTreeSet<String>, Cause>;

    /// `global_complaint_report` counts for the address.
    async fn email_reports(&self, email: &str) -> Result<EmailReports, Cause>;

    /// Upsert every row and, when `mail` is set, enqueue its `sendmail` in one
    /// transaction.
    async fn upsert_invitations(
        &self,
        invitations: Vec<NewInvitation>,
        queue: &str,
    ) -> Result<Vec<StoredInvitation>, Cause>;
}

/// The team creation `create-team-with-invitations` needs. Kept apart from
/// [`crate::commands::teams::TeamStore`] so this module depends on one write.
#[async_trait]
pub trait TeamCreationStore: Send + Sync {
    /// Insert the team, its owner relation, the `Drafts` project and every
    /// invitation row in one transaction. The caller chooses `team_id` so the
    /// invitation tokens can name the team before the insert.
    async fn create_team_with_invitations(
        &self,
        profile_id: Uuid,
        team_id: Uuid,
        name: &str,
        features: &[String],
        now_ms: i64,
        invitations: Vec<NewInvitation>,
        queue: &str,
    ) -> Result<CreatedTeam, Cause>;
}

/// One team resolved for `create-team-access-request`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessTeam {
    pub id: Uuid,
    pub name: String,
    pub is_default: bool,
}

/// The profile that asks for access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessRequester {
    pub fullname: String,
    pub email: String,
    pub is_muted: bool,
}

/// The team owner the request mail goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessOwner {
    pub email: String,
}

/// The file named by a file access request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessFile {
    pub name: String,
    pub page_id: Uuid,
}

/// The row `upsert-team-access-request` inserts or refreshes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewAccessRequest {
    pub id: Uuid,
    pub team_id: Uuid,
    pub requester_id: Uuid,
    pub valid_until_ms: i64,
    pub auto_join_until_ms: i64,
}

/// Reads and writes of `create-team-access-request`.
#[async_trait]
pub trait TeamAccessStore: Send + Sync {
    async fn profile(&self, profile_id: Uuid) -> Result<Option<AccessRequester>, Cause>;

    async fn team(&self, team_id: Uuid) -> Result<Option<AccessTeam>, Cause>;

    /// `sql:get-team-by-file`.
    async fn team_for_file(&self, file_id: Uuid) -> Result<Option<AccessTeam>, Cause>;

    /// `sql:get-team-owner`, live profiles only.
    async fn team_owner(&self, team_id: Uuid) -> Result<Option<AccessOwner>, Cause>;

    /// `bfc/get-file` with the first page id.
    async fn file(&self, file_id: Uuid) -> Result<Option<AccessFile>, Cause>;

    /// `global_complaint_report` counts for the owner address.
    async fn email_reports(&self, email: &str) -> Result<EmailReports, Cause>;

    /// `valid_until` of an existing request, if any.
    async fn access_request(&self, team_id: Uuid, requester_id: Uuid)
        -> Result<Option<i64>, Cause>;

    /// One transaction: upsert the request row and enqueue `mail`.
    async fn upsert_access_request(
        &self,
        request: NewAccessRequest,
        mail: Value,
        queue: &str,
        now_ms: i64,
    ) -> Result<(), Cause>;
}

/// Registers the M29 invitation commands.
pub struct InvitationCommands {
    pub store: Arc<dyn InvitationStore>,
    teams: Arc<dyn TeamCreationStore>,
    team_access: Option<Arc<dyn TeamAccessStore>>,
    token: session::Token,
    public_uri: String,
    /// Task queue of `sendmail`, already carrying the tenant prefix.
    queue: String,
    quotes: Option<Arc<QuoteChecker>>,
    clock: Clock,
}

impl InvitationCommands {
    #[must_use]
    pub fn new(
        store: Arc<dyn InvitationStore>,
        teams: Arc<dyn TeamCreationStore>,
        token: session::Token,
        public_uri: &str,
        tenant: &str,
    ) -> Self {
        Self {
            store,
            teams,
            team_access: None,
            // `app.tokens/generate` passes no header, so invitation tokens
            // carry only `alg`/`enc`; the auth resolver never sees them.
            token: token.without_header(),
            public_uri: public_uri.trim_end_matches('/').to_owned(),
            queue: format!("{tenant}:default"),
            quotes: None,
            clock: Arc::new(system_now_ms),
        }
    }

    /// Wire the `invitations-per-team` and `profiles-per-team` checks.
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

    /// Wire `create-team-access-request`.
    #[must_use]
    pub fn with_team_access(mut self, store: Arc<dyn TeamAccessStore>) -> Self {
        self.team_access = Some(store);
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let token = self.token.clone();
        let public_uri = self.public_uri.clone();
        let queue = self.queue.clone();
        let clock = Arc::clone(&self.clock);
        let quotes = self.quotes.clone();
        registry.register(
            Command::new("create-team-invitations", move |ctx| {
                create_team_invitations(
                    Arc::clone(&store),
                    token.clone(),
                    public_uri.clone(),
                    queue.clone(),
                    Arc::clone(&clock),
                    quotes.clone(),
                    ctx,
                )
            })
            .params(
                ParamSchema::new([
                    ParamSpec::required("team-id", ParamKind::Uuid),
                    ParamSpec::optional("emails", ParamKind::Set(Box::new(ParamKind::Email))),
                    ParamSpec::optional("role", ParamKind::Keyword),
                    ParamSpec::optional("invitations", ParamKind::Vec(Box::new(ParamKind::Any))),
                ])
                .open(),
            ),
        );

        let store = Arc::clone(&self.store);
        let token = self.token.clone();
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("get-team-invitation-token", move |ctx| {
                get_team_invitation_token(
                    Arc::clone(&store),
                    token.clone(),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("team-id", ParamKind::Uuid),
                ParamSpec::required("email", ParamKind::Email),
            ])),
        );

        let store = Arc::clone(&self.store);
        let teams = Arc::clone(&self.teams);
        let token = self.token.clone();
        let public_uri = self.public_uri.clone();
        let queue = self.queue.clone();
        let clock = Arc::clone(&self.clock);
        let quotes = self.quotes.clone();
        registry.register(
            Command::new("create-team-with-invitations", move |ctx| {
                create_team_with_invitations(
                    Arc::clone(&teams),
                    Arc::clone(&store),
                    token.clone(),
                    public_uri.clone(),
                    queue.clone(),
                    Arc::clone(&clock),
                    quotes.clone(),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("name", ParamKind::Str),
                ParamSpec::optional("features", ParamKind::Set(Box::new(ParamKind::Str))),
                ParamSpec::required("emails", ParamKind::Set(Box::new(ParamKind::Email))),
                ParamSpec::required("role", ParamKind::Keyword),
            ])),
        );

        if let Some(access) = self.team_access.clone() {
            let public_uri = self.public_uri.clone();
            let queue = self.queue.clone();
            let clock = Arc::clone(&self.clock);
            let quotes = self.quotes.clone();
            registry.register(
                Command::new("create-team-access-request", move |ctx| {
                    create_team_access_request(
                        Arc::clone(&access),
                        public_uri.clone(),
                        queue.clone(),
                        Arc::clone(&clock),
                        quotes.clone(),
                        ctx,
                    )
                })
                .params(
                    ParamSchema::new([
                        ParamSpec::optional("file-id", ParamKind::Uuid),
                        ParamSpec::optional("team-id", ParamKind::Uuid),
                        ParamSpec::optional("is-viewer", ParamKind::Bool),
                    ])
                    .open(),
                ),
            );
        }
    }
}

fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// One requested `(email, role)` pair.
#[derive(Debug, Clone, PartialEq, Eq)]
struct InvitationPair {
    email: String,
    role: TeamRole,
}

fn create_team_invitations(
    store: Arc<dyn InvitationStore>,
    token: session::Token,
    public_uri: String,
    queue: String,
    clock: Clock,
    quotes: Option<Arc<QuoteChecker>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let pairs = invitation_pairs(&ctx)?;
        authorize(store.as_ref(), profile_id, team_id, &pairs).await?;
        if let Some(quotes) = quotes {
            let incr = i64::try_from(pairs.len()).unwrap_or(i64::MAX);
            let request = QuoteRequest::new(profile_id)
                .with_team(team_id)
                .with_incr(incr);
            quotes
                .check(QuoteTarget::InvitationsPerTeam, &request)
                .await?;
            quotes.check(QuoteTarget::ProfilesPerTeam, &request).await?;
        }
        let inviter = load_inviter(store.as_ref(), profile_id).await?;
        let team = store
            .team(team_id)
            .await?
            .ok_or_else(insufficient_permissions)?;
        let pending = pending_invitations(store.as_ref(), Some(team_id), pairs).await?;
        let now_ms = (clock)();
        let batch = Batch::new(
            &token,
            &inviter,
            &team,
            &public_uri,
            &queue,
            team_id,
            profile_id,
            now_ms,
        )?;
        let tokens = store_batch(store.as_ref(), &batch, pending).await?;
        let created = i64::try_from(tokens.len()).unwrap_or(i64::MAX);
        Ok(
            CommandResult::ok(invitation_tokens_value(&tokens)).with_props(Value::map([(
                Value::kw("invitations"),
                Value::Integer(created),
            )])),
        )
    })
}

/// `create-team-with-invitations`: run the invitation checks for a team with
/// no members yet, then create the team and its rows in one transaction.
fn create_team_with_invitations(
    teams: Arc<dyn TeamCreationStore>,
    invitations: Arc<dyn InvitationStore>,
    token: session::Token,
    public_uri: String,
    queue: String,
    clock: Clock,
    quotes: Option<Arc<QuoteChecker>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let name = team_name(&ctx, "name")?;
        let features = string_values(&ctx, "features").unwrap_or_default();
        let Some(raw_emails) = string_values(&ctx, "emails") else {
            return Err(params_validation());
        };
        let role = TeamRole::from_value(ctx.param("role")).ok_or_else(params_validation)?;
        let emails: BTreeSet<String> = raw_emails.iter().map(|email| clean_email(email)).collect();
        if emails.len() > MAX_INVITATIONS {
            return Err(max_invitations());
        }
        if let Some(quotes) = quotes.as_ref() {
            quotes
                .check(QuoteTarget::TeamsPerProfile, &QuoteRequest::new(profile_id))
                .await?;
        }
        let inviter = load_inviter(invitations.as_ref(), profile_id).await?;
        let now_ms = (clock)();
        let pairs: Vec<InvitationPair> = emails
            .into_iter()
            .map(|email| InvitationPair { email, role })
            .collect();
        // Clojure's command transaction would roll the team back. A new team
        // has no usage rows, so checking with a fresh id gives the same limits
        // and counts, and a rejected batch cannot leave an orphan team.
        if let Some(quotes) = quotes.as_ref() {
            let incr = i64::try_from(pairs.len()).unwrap_or(i64::MAX);
            let request = QuoteRequest::new(profile_id)
                .with_team(Uuid::new_v4())
                .with_incr(incr);
            quotes
                .check(QuoteTarget::InvitationsPerTeam, &request)
                .await?;
            quotes.check(QuoteTarget::ProfilesPerTeam, &request).await?;
        }
        // A brand new team has no members, so the invitee checks can run
        // before the insert and a rejected batch cannot leave an orphan.
        let pending = pending_invitations(invitations.as_ref(), None, pairs).await?;
        // Choose the id here: the invitation claims and mail tokens name the
        // team, and the adapter inserts it under the same id.
        let team_id = Uuid::new_v4();
        let invite_team = InviteTeam {
            id: team_id,
            name: name.clone(),
        };
        let batch = Batch::new(
            &token,
            &inviter,
            &invite_team,
            &public_uri,
            &queue,
            team_id,
            profile_id,
            now_ms,
        )?;
        let (rows, _tokens) = prepare_batch(invitations.as_ref(), &batch, pending).await?;
        let invitation_count = i64::try_from(rows.len()).unwrap_or(i64::MAX);
        let created = teams
            .create_team_with_invitations(
                profile_id, team_id, &name, &features, now_ms, rows, &queue,
            )
            .await?;
        Ok(
            CommandResult::ok(created_team_map(&created)).with_props(Value::map([(
                Value::kw("invitations"),
                Value::Integer(invitation_count),
            )])),
        )
    })
}

fn max_invitations() -> Cause {
    cause(
        "validation",
        "max-invitations-by-request",
        Some("the maximum of invitation on single request is reached"),
    )
}

/// The caller's permission checks of `create-team-invitations`.
async fn authorize(
    store: &dyn InvitationStore,
    profile_id: Uuid,
    team_id: Uuid,
    pairs: &[InvitationPair],
) -> Result<(), Cause> {
    let Some(flags) = store.team_permissions(profile_id, team_id).await? else {
        return Err(insufficient_permissions());
    };
    if !(flags.is_owner || flags.is_admin) {
        return Err(insufficient_permissions());
    }
    if !flags.is_owner && pairs.iter().any(|pair| pair.role == TeamRole::Owner) {
        return Err(validation("cant-promote-to-owner"));
    }
    if pairs.len() > MAX_INVITATIONS {
        return Err(max_invitations());
    }
    Ok(())
}

/// The inviting profile, which must not be muted.
async fn load_inviter(
    store: &dyn InvitationStore,
    profile_id: Uuid,
) -> Result<InviterProfile, Cause> {
    let Some(inviter) = store.profile(profile_id).await? else {
        return Err(authentication_required());
    };
    if inviter.is_muted {
        return Err(member_is_muted());
    }
    Ok(inviter)
}

/// One requested invitation ready to be stored.
struct PendingInvitation {
    pair: InvitationPair,
    /// The existing profile of the invited address, when there is one.
    invitee: Option<InviteeProfile>,
}

/// Drop existing members and duplicate addresses, then check every remaining
/// address before the first row is written, so a rejected address does not
/// leave a partial batch.
async fn pending_invitations(
    store: &dyn InvitationStore,
    team_id: Option<Uuid>,
    pairs: Vec<InvitationPair>,
) -> Result<Vec<PendingInvitation>, Cause> {
    let existing_members = match team_id {
        Some(team_id) => store.member_emails(team_id).await?,
        None => BTreeSet::new(),
    };
    let mut pending = Vec::with_capacity(pairs.len());
    let mut seen = BTreeSet::new();
    for pair in pairs {
        if existing_members.contains(&pair.email) || !seen.insert(pair.email.clone()) {
            continue;
        }
        let invitee = store.profile_by_email(&pair.email).await?;
        if invitee.as_ref().is_some_and(|invitee| invitee.is_muted) {
            return Err(member_is_muted());
        }
        let reports = store.email_reports(&pair.email).await?;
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
        pending.push(PendingInvitation { pair, invitee });
    }
    Ok(pending)
}

/// The fixed data shared by every row of one batch.
struct Batch<'a> {
    token: &'a session::Token,
    inviter: &'a InviterProfile,
    team: &'a InviteTeam,
    public_uri: &'a str,
    queue: &'a str,
    team_id: Uuid,
    inviter_id: Uuid,
    valid_until_ms: i64,
    now_ms: i64,
    identity_token: String,
}

impl<'a> Batch<'a> {
    fn new(
        token: &'a session::Token,
        inviter: &'a InviterProfile,
        team: &'a InviteTeam,
        public_uri: &'a str,
        queue: &'a str,
        team_id: Uuid,
        inviter_id: Uuid,
        now_ms: i64,
    ) -> Result<Self, Cause> {
        let identity = identity_claims(inviter_id, now_ms);
        let identity_token = token.encode_claims(&identity, now_ms).map_err(|error| {
            Cause::other(format!("could not encode the identity token: {error}"))
        })?;
        Ok(Self {
            token,
            inviter,
            team,
            public_uri,
            queue,
            team_id,
            inviter_id,
            valid_until_ms: now_ms.saturating_add(INVITATION_LIFETIME_MS),
            now_ms,
            identity_token,
        })
    }
}

/// Encode one invitation token per row and build the rows the store writes.
async fn prepare_batch(
    store: &dyn InvitationStore,
    batch: &Batch<'_>,
    pending: Vec<PendingInvitation>,
) -> Result<(Vec<NewInvitation>, BTreeSet<String>), Cause> {
    let mut rows = Vec::with_capacity(pending.len());
    let mut tokens = BTreeSet::new();
    for PendingInvitation { pair, invitee } in pending {
        let existing = store.invitation(batch.team_id, &pair.email).await?;
        let created_by = existing
            .as_ref()
            .and_then(|row| row.created_by)
            .unwrap_or(batch.inviter_id);

        let claims = invitation_claims(
            created_by,
            &pair,
            batch.team_id,
            invitee.as_ref().map(|profile| profile.id),
            batch.valid_until_ms,
            batch.now_ms,
        );
        let invitation_token =
            batch
                .token
                .encode_claims(&claims, batch.now_ms)
                .map_err(|error| {
                    Cause::other(format!("could not encode the invitation token: {error}"))
                })?;

        let mail = if invitee
            .as_ref()
            .is_none_or(|profile| profile.allow_email_invites)
        {
            let rendered = render_invite_to_team(&InviteTeamEmail {
                public_uri: batch.public_uri,
                invited_by: &batch.inviter.fullname,
                team: &batch.team.name,
                token: &invitation_token,
            });
            Some(mail_value(
                "invite-to-team",
                &pair.email,
                &rendered,
                &batch.identity_token,
            ))
        } else {
            None
        };

        rows.push(NewInvitation {
            id: Uuid::new_v4(),
            team_id: batch.team_id,
            email: pair.email,
            role: pair.role,
            created_by,
            valid_until_ms: batch.valid_until_ms,
            now_ms: batch.now_ms,
            mail,
        });
        tokens.insert(invitation_token);
    }
    Ok((rows, tokens))
}

/// Encode one invitation token per row and store the rows in one transaction.
async fn store_batch(
    store: &dyn InvitationStore,
    batch: &Batch<'_>,
    pending: Vec<PendingInvitation>,
) -> Result<BTreeSet<String>, Cause> {
    let (rows, tokens) = prepare_batch(store, batch, pending).await?;
    store.upsert_invitations(rows, batch.queue).await?;
    Ok(tokens)
}

fn invitation_tokens_value(tokens: &BTreeSet<String>) -> Value {
    Value::map([
        (
            Value::kw("total"),
            Value::Integer(i64::try_from(tokens.len()).unwrap_or(i64::MAX)),
        ),
        (
            Value::kw("invitations"),
            Value::Set(
                tokens
                    .iter()
                    .map(|token| Value::str(token.as_str()))
                    .collect::<Set>(),
            ),
        ),
    ])
}

fn get_team_invitation_token(
    store: Arc<dyn InvitationStore>,
    token: session::Token,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let email = required_email(&ctx)?;

        let Some(flags) = store.team_permissions(profile_id, team_id).await? else {
            return Err(not_found());
        };
        if !flags.can_edit {
            return Err(not_found());
        }

        let Some(invitation) = store.invitation(team_id, &email).await? else {
            return Err(not_found());
        };
        let Some(role) = TeamRole::from_name(&invitation.role) else {
            return Err(Cause::other("the invitation carries an unknown role"));
        };
        let member = store.profile_by_email(&email).await?;
        let now_ms = (clock)();
        let pair = InvitationPair {
            email: invitation.email_to.clone(),
            role,
        };
        let claims = invitation_claims(
            invitation.created_by.unwrap_or(profile_id),
            &pair,
            team_id,
            member.as_ref().map(|profile| profile.id),
            invitation.valid_until_ms,
            now_ms,
        );
        let value = token
            .encode_claims(&claims, now_ms)
            .map_err(|error| Cause::other(format!("could not encode the token: {error}")))?;
        Ok(CommandResult::ok(Value::map([(
            Value::kw("token"),
            Value::str(value),
        )])))
    })
}

fn invitation_claims(
    created_by: Uuid,
    pair: &InvitationPair,
    team_id: Uuid,
    member_id: Option<Uuid>,
    valid_until_ms: i64,
    now_ms: i64,
) -> Value {
    let mut entries = vec![
        (Value::kw("iss"), Value::kw("team-invitation")),
        (Value::kw("exp"), Value::Instant(valid_until_ms)),
        (Value::kw("profile-id"), Value::Uuid(created_by)),
        (Value::kw("role"), Value::kw(pair.role.name())),
        (Value::kw("team-id"), Value::Uuid(team_id)),
        (Value::kw("member-email"), Value::str(pair.email.clone())),
    ];
    if let Some(member_id) = member_id {
        entries.push((Value::kw("member-id"), Value::Uuid(member_id)));
    }
    entries.push((Value::kw("iat"), Value::Instant(now_ms)));
    Value::map(entries)
}

pub(crate) fn identity_claims(profile_id: Uuid, now_ms: i64) -> Value {
    Value::map([
        (Value::kw("iss"), Value::kw("profile-identity")),
        (Value::kw("profile-id"), Value::Uuid(profile_id)),
        (
            Value::kw("exp"),
            Value::Instant(now_ms.saturating_add(IDENTITY_LIFETIME_MS)),
        ),
        (Value::kw("iat"), Value::Instant(now_ms)),
    ])
}

pub(crate) fn mail_value(
    id: &str,
    email: &str,
    rendered: &mailer::RenderedEmail,
    identity: &str,
) -> Value {
    Value::map([
        (Value::kw("id"), Value::str(id)),
        (Value::kw("to"), Value::str(email)),
        (Value::kw("subject"), Value::str(rendered.subject.trim())),
        (
            Value::kw("body"),
            Value::map([
                (Value::str("text/plain"), Value::str(rendered.text.clone())),
                (Value::str("text/html"), Value::str(rendered.html.clone())),
            ]),
        ),
        (Value::kw("extra-data"), Value::str(identity)),
    ])
}

fn invitation_pairs(ctx: &CommandContext) -> Result<Vec<InvitationPair>, Cause> {
    let emails = string_values(ctx, "emails");
    let role = TeamRole::from_value(ctx.param("role"));
    let invitations = ctx.param("invitations");

    let email_format = emails.is_some() && role.is_some();
    if email_format && invitations.is_none() {
        let mut pairs = Vec::new();
        // Clojure cleans the set of emails, so duplicates never reach the
        // `max-invitations-by-request` count. The `invitations` vector keeps
        // its duplicates, so only this branch dedupes.
        let mut seen = std::collections::BTreeSet::new();
        for email in emails.unwrap_or_default() {
            let email = clean_email(&email);
            if seen.insert(email.clone()) {
                pairs.push(InvitationPair {
                    email,
                    role: role.ok_or_else(params_validation)?,
                });
            }
        }
        return Ok(pairs);
    }
    if let Some(Value::List(items) | Value::Array(items)) = invitations {
        if !email_format {
            let mut pairs = Vec::with_capacity(items.len());
            for item in items {
                let Some(map) = item.as_map() else {
                    return Err(params_validation());
                };
                let email = map
                    .get_kw("email")
                    .and_then(Value::as_str)
                    .ok_or_else(params_validation)?;
                // `emails` goes through `ParamKind::Email`; the per-email
                // maps are open values, so check the shape here too.
                let email = clean_email(email);
                if !crate::params::is_email(&email) {
                    return Err(params_validation());
                }
                let role =
                    TeamRole::from_value(map.get_kw("role")).ok_or_else(params_validation)?;
                pairs.push(InvitationPair { email, role });
            }
            return Ok(pairs);
        }
    }
    Err(params_validation())
}

fn string_values(ctx: &CommandContext, name: &str) -> Option<Vec<String>> {
    let values = match ctx.param(name)? {
        Value::Set(values) => values.iter().collect::<Vec<_>>(),
        Value::List(values) | Value::Array(values) => values.iter().collect::<Vec<_>>(),
        _ => return None,
    };
    let mut out = Vec::with_capacity(values.len());
    for value in values {
        out.push(value.as_str()?.to_owned());
    }
    Some(out)
}

fn required_uuid(ctx: &CommandContext, name: &str) -> Result<Uuid, Cause> {
    ctx.param(name)
        .and_then(Value::as_uuid)
        .ok_or_else(params_validation)
}

fn required_email(ctx: &CommandContext) -> Result<String, Cause> {
    ctx.param("email")
        .and_then(Value::as_str)
        .map(clean_email)
        .ok_or_else(params_validation)
}

/// `profile/clean-email`: trim, then lower-case.
fn clean_email(value: &str) -> String {
    value.trim().to_lowercase()
}

fn validation(code: &str) -> Cause {
    cause("validation", code, None)
}

fn insufficient_permissions() -> Cause {
    validation("insufficient-permissions")
}

pub(crate) fn member_is_muted() -> Cause {
    cause(
        "validation",
        "member-is-muted",
        Some("the profile has reported repeatedly as spam or has bounces"),
    )
}

/// The two access-request quotas, team first like `teams-invitations.clj`.
async fn check_access_request_quotes(
    quotes: Option<&QuoteChecker>,
    profile_id: Uuid,
    team_id: Uuid,
) -> Result<(), Cause> {
    let Some(quotes) = quotes else {
        return Ok(());
    };
    let request = QuoteRequest::new(profile_id).with_team(team_id);
    quotes
        .check(QuoteTarget::TeamAccessRequestsPerTeam, &request)
        .await?;
    quotes
        .check(QuoteTarget::TeamAccessRequestsPerRequester, &request)
        .await?;
    Ok(())
}

/// `create-team-access-request`: store the request row and mail the team
/// owner.
fn create_team_access_request(
    store: Arc<dyn TeamAccessStore>,
    public_uri: String,
    queue: String,
    clock: Clock,
    quotes: Option<Arc<QuoteChecker>>,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let file_id = optional_uuid(&ctx, "file-id")?;
        let team_id = optional_uuid(&ctx, "team-id")?;
        if file_id.is_none() && team_id.is_none() {
            return Err(params_validation());
        }
        let is_viewer = matches!(ctx.param("is-viewer"), Some(Value::Bool(true)));

        let requester = store
            .profile(profile_id)
            .await?
            .ok_or_else(authentication_required)?;
        let team = match team_id {
            Some(id) => store.team(id).await?,
            None => store.team_for_file(file_id.unwrap_or_default()).await?,
        }
        .ok_or_else(not_found)?;
        let file = match file_id {
            Some(id) => Some(store.file(id).await?.ok_or_else(not_found)?),
            None => None,
        };
        let owner = store.team_owner(team.id).await?.ok_or_else(not_found)?;

        check_access_request_quotes(quotes.as_deref(), profile_id, team.id).await?;

        if requester.is_muted {
            return Err(member_is_muted());
        }
        let reports = store.email_reports(&owner.email).await?;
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

        let now_ms = (clock)();
        if let Some(valid_until) = store.access_request(team.id, profile_id).await? {
            if valid_until > now_ms {
                return Err(cause(
                    "validation",
                    "request-already-sent",
                    Some(
                        "you have already made a request to join this team less than 24 hours ago",
                    ),
                ));
            }
        }

        let kind = match (&file, team.is_default, is_viewer) {
            (Some(_), true, true) => RequestAccessKind::FileYourPenpotView,
            (Some(_), true, false) => RequestAccessKind::FileYourPenpot,
            (Some(_), false, _) => RequestAccessKind::File,
            (None, _, _) => RequestAccessKind::Team,
        };
        let mail = access_request_mail(
            kind,
            &owner.email,
            &public_uri,
            &requester,
            &team,
            file.as_ref(),
            file_id,
        );

        let request = NewAccessRequest {
            id: Uuid::new_v4(),
            team_id: team.id,
            requester_id: profile_id,
            valid_until_ms: now_ms.saturating_add(24 * 60 * 60 * 1000),
            auto_join_until_ms: now_ms.saturating_add(7 * 24 * 60 * 60 * 1000),
        };
        store
            .upsert_access_request(request, mail, &queue, now_ms)
            .await?;

        Ok(CommandResult::ok(Value::map([(
            Value::kw("request"),
            Value::map([
                (Value::kw("id"), Value::Uuid(request.id)),
                (Value::kw("team-id"), Value::Uuid(request.team_id)),
                (Value::kw("requester-id"), Value::Uuid(request.requester_id)),
                (
                    Value::kw("valid-until"),
                    Value::Instant(request.valid_until_ms),
                ),
                (
                    Value::kw("auto-join-until"),
                    Value::Instant(request.auto_join_until_ms),
                ),
            ]),
        )]))
        .with_props(Value::map([(Value::kw("request"), Value::Integer(1))])))
    })
}

/// `app.email`'s factory id for the chosen template.
fn request_access_id(kind: RequestAccessKind) -> &'static str {
    match kind {
        RequestAccessKind::Team => "request-team-access",
        RequestAccessKind::File => "request-file-access",
        RequestAccessKind::FileYourPenpot => "request-file-access-yourpenpot",
        RequestAccessKind::FileYourPenpotView => "request-file-access-yourpenpot-view",
    }
}

/// Build the mail row for `create-team-access-request` from the resolved
/// requester, team and optional file.
#[allow(clippy::too_many_arguments)]
fn access_request_mail(
    kind: RequestAccessKind,
    owner_email: &str,
    public_uri: &str,
    requester: &AccessRequester,
    team: &AccessTeam,
    file: Option<&AccessFile>,
    file_id: Option<Uuid>,
) -> Value {
    let file_name = file.map(|file| file.name.clone()).unwrap_or_default();
    let file_id_text = file_id.map(|id| id.to_string()).unwrap_or_default();
    let page_id_text = file
        .map(|file| file.page_id.to_string())
        .unwrap_or_default();
    let rendered = render_request_access(
        kind,
        &RequestAccessEmail {
            public_uri,
            requested_by: &requester.fullname,
            requested_by_email: &requester.email,
            team_name: &team.name,
            team_id: &team.id.to_string(),
            file_name: &file_name,
            file_id: &file_id_text,
            page_id: &page_id_text,
        },
    );
    Value::map([
        (Value::kw("id"), Value::str(request_access_id(kind))),
        (Value::kw("to"), Value::str(owner_email)),
        (Value::kw("subject"), Value::str(rendered.subject.trim())),
        (
            Value::kw("body"),
            Value::map([
                (Value::str("text/plain"), Value::str(rendered.text)),
                (Value::str("text/html"), Value::str(rendered.html)),
            ]),
        ),
    ])
}

fn optional_uuid(ctx: &CommandContext, name: &str) -> Result<Option<Uuid>, Cause> {
    match ctx.param(name) {
        None => Ok(None),
        Some(Value::Uuid(id)) => Ok(Some(*id)),
        Some(_) => Err(params_validation()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invitation_claims_skip_a_missing_member() {
        let pair = InvitationPair {
            email: "invitee@example.com".to_owned(),
            role: TeamRole::Viewer,
        };
        let claims = invitation_claims(
            Uuid::from_u128(1),
            &pair,
            Uuid::from_u128(2),
            None,
            1_000,
            500,
        );
        let Value::Map(map) = claims else {
            panic!("map");
        };
        assert_eq!(map.get_kw("iss"), Some(&Value::kw("team-invitation")));
        assert_eq!(map.get_kw("role"), Some(&Value::kw("viewer")));
        assert_eq!(
            map.get_kw("member-email"),
            Some(&Value::str("invitee@example.com"))
        );
        assert!(map.get_kw("member-id").is_none());
        assert_eq!(map.get_kw("iat"), Some(&Value::Instant(500)));
    }

    #[test]
    fn abbreviate_is_not_applied_to_the_token() {
        let long = "a".repeat(120);
        let rendered = render_invite_to_team(&InviteTeamEmail {
            public_uri: "https://p.example",
            invited_by: "Ana",
            team: "Team",
            token: &long,
        });
        assert!(rendered.text.contains(&long));
    }
}
