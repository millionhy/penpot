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
//! * quotes, audit events and broadcasts;
//! * the `email-verification`-disabled shortcut that adds an existing
//!   profile to the team without the mail round trip (the flag is on by
//!   default, and the server has no team-add path to reuse here);
//! * the email-domain blacklist;
//! * the per-profile bounce/complaint thresholds of `allow-send-emails?`
//!   (the `is_muted` column of both the inviter and the invitee, and the
//!   global bounce/complaint report checks, are ported).
//!
//! Each invitation row and its mail task commit together. A batch is not one
//! transaction, unlike Clojure's `db/tx-run!`, so a failure halfway through
//! leaves the earlier rows in place. Duplicate addresses in the `invitations`
//! vector collapse into one row and one token here; Clojure writes the row
//! twice and returns two tokens.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use mailer::{render_invite_to_team, InviteTeamEmail};
use transit::{Set, Value};
use uuid::Uuid;

use crate::auth::Clock;
use crate::commands::projects::RoleFlags;
use crate::commands::teams::{created_team_map, team_name, CreatedTeam, TeamRole};
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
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

    /// Upsert the row and, when `mail` is set, enqueue `sendmail` in the same
    /// transaction.
    async fn upsert_invitation(
        &self,
        invitation: NewInvitation,
        queue: &str,
    ) -> Result<StoredInvitation, Cause>;
}

/// The team creation `create-team-with-invitations` needs. Kept apart from
/// [`crate::commands::teams::TeamStore`] so this module depends on one write.
#[async_trait]
pub trait TeamCreationStore: Send + Sync {
    async fn create_team(
        &self,
        profile_id: Uuid,
        name: &str,
        features: &[String],
        is_default: bool,
        now_ms: i64,
    ) -> Result<CreatedTeam, Cause>;
}

/// Registers the M29 invitation commands.
pub struct InvitationCommands {
    pub store: Arc<dyn InvitationStore>,
    teams: Arc<dyn TeamCreationStore>,
    token: session::Token,
    public_uri: String,
    /// Task queue of `sendmail`, already carrying the tenant prefix.
    queue: String,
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
            // `app.tokens/generate` passes no header, so invitation tokens
            // carry only `alg`/`enc`; the auth resolver never sees them.
            token: token.without_header(),
            public_uri: public_uri.trim_end_matches('/').to_owned(),
            queue: format!("{tenant}:default"),
            clock: Arc::new(system_now_ms),
        }
    }

    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let token = self.token.clone();
        let public_uri = self.public_uri.clone();
        let queue = self.queue.clone();
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("create-team-invitations", move |ctx| {
                create_team_invitations(
                    Arc::clone(&store),
                    token.clone(),
                    public_uri.clone(),
                    queue.clone(),
                    Arc::clone(&clock),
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
        registry.register(
            Command::new("create-team-with-invitations", move |ctx| {
                create_team_with_invitations(
                    Arc::clone(&teams),
                    Arc::clone(&store),
                    token.clone(),
                    public_uri.clone(),
                    queue.clone(),
                    Arc::clone(&clock),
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
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        let team_id = required_uuid(&ctx, "team-id")?;
        let pairs = invitation_pairs(&ctx)?;
        authorize(store.as_ref(), profile_id, team_id, &pairs).await?;
        let inviter = load_inviter(store.as_ref(), profile_id).await?;
        let team = store
            .team(team_id)
            .await?
            .ok_or_else(insufficient_permissions)?;
        let pending = pending_invitations(store.as_ref(), team_id, pairs).await?;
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
        Ok(CommandResult::ok(invitation_tokens_value(&tokens)))
    })
}

/// `create-team-with-invitations`: create the team, then run the same
/// invitation pipeline as `create-team-invitations`. The team transaction in
/// Clojure also covers the invitations; here the team is created first and a
/// later failure leaves it in place.
fn create_team_with_invitations(
    teams: Arc<dyn TeamCreationStore>,
    invitations: Arc<dyn InvitationStore>,
    token: session::Token,
    public_uri: String,
    queue: String,
    clock: Clock,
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
        // Clojure's command transaction would roll the team back; checking the
        // inviter first avoids leaving an orphan team here.
        let inviter = load_inviter(invitations.as_ref(), profile_id).await?;
        let now_ms = (clock)();
        let created = teams
            .create_team(profile_id, &name, &features, false, now_ms)
            .await?;
        let invite_team = InviteTeam {
            id: created.id,
            name: created.name.clone(),
        };
        let pairs: Vec<InvitationPair> = emails
            .into_iter()
            .map(|email| InvitationPair { email, role })
            .collect();
        let pending = pending_invitations(invitations.as_ref(), created.id, pairs).await?;
        let batch = Batch::new(
            &token,
            &inviter,
            &invite_team,
            &public_uri,
            &queue,
            created.id,
            profile_id,
            now_ms,
        )?;
        store_batch(invitations.as_ref(), &batch, pending).await?;
        Ok(CommandResult::ok(created_team_map(&created)))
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
    team_id: Uuid,
    pairs: Vec<InvitationPair>,
) -> Result<Vec<PendingInvitation>, Cause> {
    let existing_members = store.member_emails(team_id).await?;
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

/// Encode one invitation token per row and store the row with its mail task.
async fn store_batch(
    store: &dyn InvitationStore,
    batch: &Batch<'_>,
    pending: Vec<PendingInvitation>,
) -> Result<BTreeSet<String>, Cause> {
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

        store
            .upsert_invitation(
                NewInvitation {
                    id: Uuid::new_v4(),
                    team_id: batch.team_id,
                    email: pair.email,
                    role: pair.role,
                    created_by,
                    valid_until_ms: batch.valid_until_ms,
                    now_ms: batch.now_ms,
                    mail,
                },
                batch.queue,
            )
            .await?;
        tokens.insert(invitation_token);
    }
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
