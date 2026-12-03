//! `verify-token` for team invitations (M30) and email verification (M31).
//!
//! Ports the `:team-invitation` methods of `app.rpc.commands.verify-token`:
//! an anonymous visitor gets a `:pending` answer that points at login or
//! register, and a matching logged-in profile consumes the invitation, joins
//! the team and gets a `:created` answer.
//!
//! M31 adds the `:verify-email` issuer: the link sent by `register-profile`
//! activates the profile, creates the session cookie and echoes the claims
//! back, including an `:invitation-token` when the registration came from a
//! team invitation.
//!
//! The command takes one-shot tokens, not sessions: the payload is decrypted
//! with the header-less codec, the issuer is dispatched by keyword, and the
//! claims map is returned as-is with `state`/`profile-id`/`member-id` added.
//!
//! M33 adds the `:change-email` issuer: the token mailed by
//! `request-email-change` reserves the new address and updates the profile.
//!
//! Not ported, on purpose:
//!
//! * the `:auth` issuer;
//! * organization (Nitrate) invitations: a token with `organization-id` is
//!   rejected as invalid instead of creating an organization membership;
//! * the `quotes` profile-per-team check and the admin-console membership
//!   probes.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use session::{CookiePolicy, SessionClaims, SessionIdentity};
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::commands::auth::{
    clean_email, profile_audit_props, profile_map, AuthProfile, SessionCreator,
};
use crate::commands::teams::TeamRole;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::{
    cause, invalid_token, invalid_token_with_reason, not_found, params_validation,
    read_one_shot_claims,
};

/// `schema:verify-token` caps the token at 5000 characters.
pub const MAX_TOKEN_LENGTH: usize = 5000;

/// The `:iss` this command handles.
pub const TEAM_INVITATION_ISSUER: &str = "team-invitation";

/// The `:iss` of the registration mail token.
pub const VERIFY_EMAIL_ISSUER: &str = "verify-email";
/// The `:iss` of the address-change mail token.
pub const CHANGE_EMAIL_ISSUER: &str = "change-email";

/// The profile that tries to accept an invitation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptingProfile {
    pub id: Uuid,
    pub email: String,
    pub is_active: bool,
    pub is_blocked: bool,
}

/// The live invitation row read before any write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveInvitation {
    pub role: TeamRole,
    pub created_by: Option<Uuid>,
}

/// The invitation row after the accepting transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedInvitation {
    /// The row role, which wins over the token role.
    pub role: TeamRole,
    pub created_by: Option<Uuid>,
}

/// Reads and writes of the team-invitation acceptance.
#[async_trait]
pub trait VerifyTokenStore: Send + Sync {
    async fn profile(&self, profile_id: Uuid) -> Result<Option<AcceptingProfile>, Cause>;

    /// Load the profile, activate it when the claims email matches, and
    /// return the row as it stands after the transaction. `None` means the
    /// profile no longer exists.
    async fn verify_email_profile(
        &self,
        profile_id: Uuid,
        email: &str,
    ) -> Result<Option<AuthProfile>, Cause>;

    /// Reserve the new address and update the profile.
    ///
    /// `false` means the profile no longer exists.
    async fn change_email(&self, profile_id: Uuid, email: &str) -> Result<bool, Cause>;

    /// The invitation row when it is still live, without locking it.
    async fn live_invitation(
        &self,
        team_id: Uuid,
        email: &str,
        now_ms: i64,
    ) -> Result<Option<LiveInvitation>, Cause>;

    /// Lock the live row, join the member, activate the profile, delete the
    /// invitation and any access request, all in one transaction. `None`
    /// means the row is gone or expired.
    async fn accept(
        &self,
        team_id: Uuid,
        email: &str,
        member_id: Uuid,
        now_ms: i64,
    ) -> Result<Option<AcceptedInvitation>, Cause>;
}

/// Registers the M30 `verify-token` command.
pub struct VerifyTokenCommands {
    pub store: Arc<dyn VerifyTokenStore>,
    pub sessions: Arc<dyn SessionCreator>,
    /// Codes the session cookie (`kid`/`ver` present).
    token: session::Token,
    /// Decodes one-shot tokens, which `app.tokens/generate` mints without a
    /// header.
    one_shot: session::Token,
    cookie: CookiePolicy,
    clock: Clock,
}

impl VerifyTokenCommands {
    #[must_use]
    pub fn new(
        store: Arc<dyn VerifyTokenStore>,
        sessions: Arc<dyn SessionCreator>,
        token: session::Token,
        cookie: CookiePolicy,
    ) -> Self {
        Self {
            store,
            sessions,
            // Invitation and verification tokens carry no `kid`/`ver`, like
            // `app.tokens/generate`.
            one_shot: token.without_header(),
            token,
            cookie,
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
        let sessions = Arc::clone(&self.sessions);
        let token = self.token.clone();
        let one_shot = self.one_shot.clone();
        let cookie = self.cookie.clone();
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("verify-token", move |ctx| {
                verify_token(
                    Arc::clone(&store),
                    Arc::clone(&sessions),
                    token.clone(),
                    one_shot.clone(),
                    cookie.clone(),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([ParamSpec::required(
                "token",
                ParamKind::Str,
            )]))
            .public(),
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

fn verify_token(
    store: Arc<dyn VerifyTokenStore>,
    sessions: Arc<dyn SessionCreator>,
    token: session::Token,
    one_shot: session::Token,
    cookie: CookiePolicy,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let raw = ctx
            .param("token")
            .and_then(Value::as_str)
            .ok_or_else(params_validation)?;
        if raw.chars().count() > MAX_TOKEN_LENGTH {
            return Err(params_validation());
        }

        let now_ms = (clock)();
        let claims = read_one_shot_claims(&one_shot, raw, now_ms)?;
        let issuer = claims
            .get_kw("iss")
            .and_then(Value::as_keyword)
            .ok_or_else(invalid_token)?;
        match issuer {
            TEAM_INVITATION_ISSUER => {
                let invitation = InvitationClaims::parse(&claims)?;
                match ctx.profile_id() {
                    Some(profile_id) => {
                        accept(store.as_ref(), profile_id, &invitation, claims, now_ms).await
                    }
                    None => pending(store.as_ref(), raw, &invitation, now_ms).await,
                }
            }
            VERIFY_EMAIL_ISSUER => {
                let user_agent = ctx
                    .headers
                    .get(axum::http::header::USER_AGENT)
                    .and_then(|value| value.to_str().ok());
                verify_email(
                    store.as_ref(),
                    sessions.as_ref(),
                    &token,
                    &cookie,
                    claims,
                    user_agent,
                )
                .await
            }
            CHANGE_EMAIL_ISSUER => change_email(store.as_ref(), claims).await,
            _ => Err(invalid_token()),
        }
    })
}

/// Address change: reject an address another profile already reserves, then
/// write it to the token's profile.
async fn change_email(
    store: &dyn VerifyTokenStore,
    claims: transit::Map,
) -> Result<CommandResult, Cause> {
    let profile_id = claims
        .get_kw("profile-id")
        .and_then(Value::as_uuid)
        .ok_or_else(invalid_token)?;
    let email = claims
        .get_kw("email")
        .and_then(Value::as_str)
        .map(clean_email)
        .ok_or_else(invalid_token)?;
    if !crate::params::is_email(&email) {
        return Err(invalid_token());
    }
    if !store.change_email(profile_id, &email).await? {
        return Err(invalid_token());
    }
    Ok(CommandResult::ok(Value::Map(claims))
        .with_props(Value::map([(Value::kw("email"), Value::str(email))]))
        .with_actor(profile_id)
        .with_audit_name("update-profile-email"))
}

/// The team-invitation claims, checked like `valid-team-invitation-claims?`.
struct InvitationClaims {
    inviter_id: Uuid,
    team_id: Uuid,
    member_email: String,
    member_id: Option<Uuid>,
}

impl InvitationClaims {
    fn parse(claims: &transit::Map) -> Result<Self, Cause> {
        // A token minted by this backend never carries an organization id, and
        // the organization path needs the Nitrate calls this port does not have.
        if claims.get_kw("organization-id").is_some() {
            return Err(invalid_claims());
        }
        let inviter_id = claims
            .get_kw("profile-id")
            .and_then(Value::as_uuid)
            .ok_or_else(invalid_claims)?;
        let team_id = claims
            .get_kw("team-id")
            .and_then(Value::as_uuid)
            .ok_or_else(invalid_claims)?;
        claims
            .get_kw("role")
            .and_then(Value::as_keyword)
            .and_then(TeamRole::from_name)
            .ok_or_else(invalid_claims)?;
        let member_email = claims
            .get_kw("member-email")
            .and_then(Value::as_str)
            .map(clean_email)
            .filter(|email| crate::params::is_email(email))
            .ok_or_else(invalid_claims)?;
        let member_id = match claims.get_kw("member-id") {
            Some(value) => Some(value.as_uuid().ok_or_else(invalid_claims)?),
            None => None,
        };
        Ok(Self {
            inviter_id,
            team_id,
            member_email,
            member_id,
        })
    }
}

/// Email verification: activate the profile, open a session and hand the
/// claims back so the shell can resume an invitation.
async fn verify_email(
    store: &dyn VerifyTokenStore,
    sessions: &dyn SessionCreator,
    token: &session::Token,
    cookie: &CookiePolicy,
    mut claims: transit::Map,
    user_agent: Option<&str>,
) -> Result<CommandResult, Cause> {
    let profile_id = claims
        .get_kw("profile-id")
        .and_then(Value::as_uuid)
        .ok_or_else(invalid_token)?;
    let email = claims
        .get_kw("email")
        .and_then(Value::as_str)
        .map(clean_email)
        .ok_or_else(invalid_token)?;

    let Some(profile) = store.verify_email_profile(profile_id, &email).await? else {
        return Err(not_found());
    };

    let created = sessions.create_session(profile.id, user_agent).await?;
    let identity = SessionIdentity {
        id: created.id,
        profile_id: profile.id,
        created_at_ms: Some(created.created_at_ms),
        modified_at_ms: created.modified_at_ms,
        sso_provider_id: None,
        sso_session_id: None,
    };
    let session_claims = SessionClaims::for_session(&identity, cookie.absolute_max_age);
    let encoded = token
        .encode_at(&session_claims, created.modified_at_ms)
        .map_err(|_| cause("internal", "token-encoding", None))?;
    let set_cookie = cookie
        .assign(&encoded, created.modified_at_ms)
        .to_header_value()
        .map_err(|_| cause("internal", "cookie-rendering", None))?;

    claims.insert(Value::kw("profile"), Value::Map(profile_map(&profile)));
    Ok(CommandResult::ok(Value::Map(claims))
        .with_header("set-cookie", set_cookie)
        .with_props(profile_audit_props(&profile))
        .with_actor(profile.id)
        .with_audit_name("verify-profile-email"))
}

/// Anonymous visitor: answer with the redirect the shell needs.
async fn pending(
    store: &dyn VerifyTokenStore,
    raw: &str,
    invitation: &InvitationClaims,
    now_ms: i64,
) -> Result<CommandResult, Cause> {
    let live = store
        .live_invitation(invitation.team_id, &invitation.member_email, now_ms)
        .await?;
    if live.is_none() {
        return Err(invalid_token());
    }
    let redirect = if invitation.member_id.is_some() {
        "auth-login"
    } else {
        "auth-register"
    };
    Ok(CommandResult::ok(Value::map([
        (Value::kw("invitation-token"), Value::str(raw)),
        (Value::kw("iss"), Value::kw(TEAM_INVITATION_ISSUER)),
        (Value::kw("redirect-to"), Value::kw(redirect)),
        (Value::kw("state"), Value::kw("pending")),
    ])))
}

/// Logged-in profile that matches the invitation: join the team.
async fn accept(
    store: &dyn VerifyTokenStore,
    profile_id: Uuid,
    invitation: &InvitationClaims,
    mut claims: transit::Map,
    now_ms: i64,
) -> Result<CommandResult, Cause> {
    let member = store.profile(profile_id).await?.ok_or_else(invalid_token)?;
    let matches_id = invitation.member_id == Some(profile_id);
    let matches_email = invitation.member_email == clean_email(&member.email);
    if !(matches_id || matches_email) {
        return Err(invalid_token_with_reason("email-mismatch"));
    }

    let live = store
        .live_invitation(invitation.team_id, &invitation.member_email, now_ms)
        .await?;
    if live.is_none() {
        return Err(invalid_token());
    }
    if member.is_blocked {
        return Err(cause("restriction", "profile-blocked", None));
    }

    let Some(accepted) = store
        .accept(
            invitation.team_id,
            &invitation.member_email,
            member.id,
            now_ms,
        )
        .await?
    else {
        return Err(invalid_token());
    };

    // The invitation row is authoritative for both sides: the inviter is its
    // `created_by` and the accepting profile is the freshly loaded member.
    claims.insert(
        Value::kw("profile-id"),
        Value::Uuid(accepted.created_by.unwrap_or(invitation.inviter_id)),
    );
    claims.insert(Value::kw("member-id"), Value::Uuid(member.id));
    claims.insert(Value::kw("state"), Value::kw("created"));
    Ok(CommandResult::ok(Value::Map(claims)))
}

fn invalid_claims() -> Cause {
    cause(
        "validation",
        "invalid-invitation-token",
        Some("invitation token contains unexpected data"),
    )
}
