//! Registration and email verification (M31).
//!
//! Ports the registration half of `app.rpc.commands.auth`:
//!
//! * `prepare-register-profile` validates the attempt, checks the optional
//!   team invitation and mints a `prepared-register` JWE that carries the
//!   email, name, password and props for seven days;
//! * `register-profile` exchanges that token for the profile. One store
//!   transaction locks a live invitation, inserts the profile, creates the
//!   default team with its `Drafts` project and enqueues the verification
//!   mail;
//! * an active profile opens the session directly, an inactive one only gets
//!   the verification mail, and an existing profile never opens a session.
//!
//! The verification mail is `send-email-verification!`: a 72-hour
//! `verify-email` JWE plus a 30-day `profile-identity` token in `extra-data`.
//! When the registration came from a team invitation, that token travels
//! inside the `verify-email` claims so the accept flow can resume after the
//! click.
//!
//! Not ported, on purpose:
//!
//! * the file-based email blacklist and whitelist (the
//!   `registration-domain-whitelist` set is enforced; the two file paths are
//!   still pending config keys);
//! * the per-profile bounce/complaint thresholds; only the global
//!   `global_complaint_report` rows are checked, like M29;
//! * the `audit/extract-utm-params` metadata; the UTM props themselves are
//!   kept.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use session::{CookiePolicy, SessionClaims, SessionIdentity, Token};
use transit::{Map, Value};
use uuid::Uuid;

use crate::auth::Clock;
use crate::climit::command_limits;
use crate::commands::auth::{
    clean_email, profile_audit_props, profile_map, AuthProfile, SessionCreator,
};
use crate::commands::invitations::EmailReports;
use crate::commands::profile::validate_new_password;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::{
    cause, invalid_token, params_validation, read_one_shot_claims, require_issuer,
    MAX_ONE_SHOT_TOKEN_LENGTH,
};

/// `:iss` of the token `prepare-register-profile` returns.
pub const PREPARED_ISSUER: &str = "prepared-register";
/// `:iss` of the token the registration mail carries.
pub const VERIFY_EMAIL_ISSUER: &str = "verify-email";
/// `:iss` of the token used for complaint identification.
pub const PROFILE_IDENTITY_ISSUER: &str = "profile-identity";
/// `ct/in-future {:days 7}`.
pub const PREPARED_LIFETIME_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// `ct/in-future "72h"`.
pub const VERIFY_EMAIL_LIFETIME_MS: i64 = 72 * 60 * 60 * 1000;
/// `ct/in-future {:days 30}`.
pub const PROFILE_IDENTITY_LIFETIME_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// `schema:password` caps the password at 500 characters.
pub const PASSWORD_MAX: usize = 500;
/// `schema:token`.
pub const TOKEN_MAX: usize = MAX_ONE_SHOT_TOKEN_LENGTH;

/// The claims of a decoded `prepared-register` token.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedProfile {
    pub email: String,
    pub fullname: String,
    pub password: String,
    pub invitation_token: Option<String>,
    pub props: Value,
    /// `true` when the claims carry `is-active` or `email-verified`.
    pub claim_active: bool,
}

/// The team and address a prepared token's invitation points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitationTarget {
    pub team_id: Uuid,
    pub member_email: String,
}

/// One new `profile` row plus its default team.
#[derive(Debug, Clone, PartialEq)]
pub struct NewProfile {
    pub id: Uuid,
    pub email: String,
    pub fullname: String,
    pub password_hash: String,
    pub props: Value,
    pub is_active: bool,
    /// `profile.auth_backend`: `penpot` or `ldap`.
    pub backend: String,
}

/// The profile reads and the registration transaction.
#[async_trait]
pub trait RegistrationStore: Send + Sync {
    /// The live profile with this email, active or not.
    async fn profile_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause>;

    /// `global_complaint_report` counts for the address.
    async fn email_reports(&self, email: &str) -> Result<EmailReports, Cause>;

    /// Whether the invitation row is still live.
    async fn live_invitation(&self, team_id: Uuid, email: &str, now_ms: i64)
        -> Result<bool, Cause>;

    /// One transaction: lock the invitation (when present), insert the
    /// profile, create the default team and `Drafts` project, point the
    /// profile at them and enqueue `mail` when it is set.
    async fn create_profile(
        &self,
        profile: NewProfile,
        invitation: Option<InvitationTarget>,
        mail: Option<Value>,
        queue: &str,
        now_ms: i64,
    ) -> Result<AuthProfile, Cause>;

    /// Bump `modified_at` and enqueue the verification mail in one
    /// transaction.
    async fn resend_verification(
        &self,
        profile_id: Uuid,
        mail: Value,
        queue: &str,
        now_ms: i64,
    ) -> Result<(), Cause>;
}

/// Feature flags and settings the registration flow reads.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the three flags are independent Penpot settings"
)]
pub struct RegistrationOptions {
    pub login_with_password: bool,
    pub registration: bool,
    pub email_verification: bool,
    /// `email-verify-threshold` in milliseconds (15 minutes by default).
    pub email_verify_threshold_ms: i64,
    /// `registration-domain-whitelist`, lower-case domains.
    pub whitelist: Option<BTreeSet<String>>,
    /// The optional file-backed `email-domain-blacklist`; matches
    /// subdomains like `app.email.blacklist/contains?`.
    pub blacklist: BTreeSet<String>,
    /// `cf/version`'s `:main`, stored as `release-notes-viewed`.
    pub version: String,
}

impl Default for RegistrationOptions {
    fn default() -> Self {
        Self {
            login_with_password: true,
            registration: true,
            email_verification: true,
            email_verify_threshold_ms: 15 * 60 * 1000,
            whitelist: None,
            blacklist: BTreeSet::new(),
            version: "0.0".to_owned(),
        }
    }
}

/// Registers `prepare-register-profile` and `register-profile`.
pub struct RegistrationCommands {
    pub store: Arc<dyn RegistrationStore>,
    pub sessions: Arc<dyn SessionCreator>,
    /// Codes session cookies (`kid`/`ver` present).
    token: Token,
    /// Codes the one-shot tokens `app.tokens/generate` mints without a
    /// header.
    one_shot: Token,
    cookie: CookiePolicy,
    public_uri: String,
    /// Task queue of `sendmail`, already carrying the tenant prefix.
    queue: String,
    options: RegistrationOptions,
    clock: Clock,
}

impl RegistrationCommands {
    #[must_use]
    pub fn new(
        store: Arc<dyn RegistrationStore>,
        sessions: Arc<dyn SessionCreator>,
        token: Token,
        cookie: CookiePolicy,
        public_uri: &str,
        tenant: &str,
        options: RegistrationOptions,
    ) -> Self {
        Self {
            store,
            sessions,
            one_shot: token.without_header(),
            token,
            cookie,
            public_uri: public_uri.trim_end_matches('/').to_owned(),
            queue: format!("{tenant}:default"),
            options,
            clock: Arc::new(system_now_ms),
        }
    }

    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let prepare = self.clone();
        registry.register(
            Command::new("prepare-register-profile", move |ctx| prepare.prepare(ctx))
                .public()
                .params(
                    ParamSchema::new([
                        ParamSpec::required("fullname", ParamKind::Str),
                        ParamSpec::required("email", ParamKind::Email),
                        ParamSpec::required("password", ParamKind::Str),
                        ParamSpec::optional("accept-newsletter-updates", ParamKind::Bool),
                        ParamSpec::optional("invitation-token", ParamKind::Str),
                    ])
                    // `audit/extract-utm-params` reads `utm_*`/`mtm_*` keys
                    // that the client sends beside the declared fields.
                    .open(),
                ),
        );

        let register = self.clone();
        registry.register(
            Command::new("register-profile", move |ctx| {
                register.register_profile(ctx)
            })
            .public()
            .params(ParamSchema::new([
                ParamSpec::required("token", ParamKind::Str),
                ParamSpec::optional("accept-newsletter-updates", ParamKind::Bool),
            ]))
            .climits(command_limits("register-profile")),
        );
    }

    fn prepare(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        let one_shot = self.one_shot.clone();
        let options = self.options.clone();
        let clock = Arc::clone(&self.clock);

        Box::pin(async move {
            let fullname = required_text(&ctx, "fullname")?;
            let email = clean_email(&required_string(&ctx, "email")?);
            let password = required_word(&ctx, PASSWORD_MAX)?;
            let newsletter = bool_param(&ctx, "accept-newsletter-updates");
            let invitation_token = optional_token(&ctx, "invitation-token")?;
            let now_ms = (clock)();

            if !options.login_with_password {
                return Err(registration_disabled());
            }

            let invitation = match &invitation_token {
                Some(raw) => Some(read_invitation(&one_shot, raw, now_ms)?),
                None => None,
            };
            if invitation.is_none() && !options.registration {
                return Err(registration_disabled());
            }
            if let Some(target) = &invitation {
                if target.member_email != email {
                    return Err(email_does_not_match_invitation());
                }
                if !options.registration
                    && !store
                        .live_invitation(target.team_id, &target.member_email, now_ms)
                        .await?
                {
                    return Err(invalid_token());
                }
            }

            check_blacklist(&options, &email)?;
            check_whitelist(&options, &email)?;
            if email.to_lowercase() == password.to_lowercase() {
                return Err(email_as_password());
            }
            validate_new_password(&email, &password)?;
            let reports = store.email_reports(&email).await?;
            if reports.bounce {
                return Err(cause(
                    "restriction",
                    "email-has-permanent-bounces",
                    Some("email has bounce reports"),
                ));
            }
            if reports.complaint {
                return Err(cause(
                    "restriction",
                    "email-has-complaints",
                    Some("email has complaint reports"),
                ));
            }

            // SECURITY: an active profile must sign in instead. The prepared
            // token never carries `profile-id`, so it cannot be replayed to
            // take over an existing account in `register-profile`.
            if let Some(profile) = store.profile_by_email(&email).await? {
                if profile.is_active {
                    return Err(email_already_exists());
                }
            }

            let mut props = utm_props(&ctx);
            if newsletter {
                props.insert(Value::kw("newsletter-updates"), Value::Bool(true));
            }
            let mut claims = vec![
                (Value::kw("email"), Value::str(email)),
                (Value::kw("fullname"), Value::str(fullname)),
                (Value::kw("password"), Value::str(password)),
                (Value::kw("backend"), Value::str("penpot")),
                (Value::kw("iss"), Value::kw(PREPARED_ISSUER)),
                (
                    Value::kw("exp"),
                    Value::Instant(now_ms.saturating_add(PREPARED_LIFETIME_MS)),
                ),
                (Value::kw("props"), Value::Map(props)),
            ];
            if let Some(raw) = invitation_token {
                claims.push((Value::kw("invitation-token"), Value::str(raw)));
            }
            let value = one_shot
                .encode_claims(&Value::map(claims), now_ms)
                .map_err(|error| Cause::other(format!("could not encode the token: {error}")))?;
            Ok(CommandResult::ok(Value::map([(
                Value::kw("token"),
                Value::str(value),
            )])))
        })
    }

    fn register_profile(&self, ctx: CommandContext) -> HandlerFuture {
        let commands = self.clone();

        Box::pin(async move {
            let raw = required_string(&ctx, "token")?;
            let now_ms = (commands.clock)();
            let claims = read_one_shot_claims(&commands.one_shot, &raw, now_ms)?;
            require_issuer(&claims, PREPARED_ISSUER)?;
            let prepared = parse_prepared(&claims)?;
            let newsletter = bool_param(&ctx, "accept-newsletter-updates");

            commands
                .register_validated(prepared, newsletter, now_ms, &ctx)
                .await
        })
    }

    async fn register_validated(
        &self,
        mut prepared: PreparedProfile,
        newsletter: bool,
        now_ms: i64,
        ctx: &CommandContext,
    ) -> Result<CommandResult, Cause> {
        if !self.options.login_with_password {
            return Err(registration_disabled());
        }
        if newsletter {
            prepared.props = with_newsletter(&prepared.props);
        }

        let invitation = match &prepared.invitation_token {
            Some(raw) => Some(read_invitation(&self.one_shot, raw, now_ms)?),
            None => None,
        };
        if invitation.is_none() && !self.options.registration {
            return Err(registration_disabled());
        }
        if let Some(target) = &invitation {
            if target.member_email != prepared.email {
                return Err(email_does_not_match_invitation());
            }
            // Revalidate after `prepare`: the row can be canceled or expire
            // between the two calls. `create_profile` locks it again.
            if !self
                .store
                .live_invitation(target.team_id, &target.member_email, now_ms)
                .await?
            {
                return Err(invalid_token());
            }
        }

        let has_invitation = invitation.is_some();
        match self.store.profile_by_email(&prepared.email).await? {
            Some(profile) => self.repeated(profile, has_invitation, now_ms).await,
            None => self.create(prepared, invitation, now_ms, ctx).await,
        }
    }

    async fn create(
        &self,
        prepared: PreparedProfile,
        invitation: Option<InvitationTarget>,
        now_ms: i64,
        ctx: &CommandContext,
    ) -> Result<CommandResult, Cause> {
        let has_invitation = invitation.is_some();
        let is_active = prepared.claim_active || !self.options.email_verification;
        let id = Uuid::new_v4();
        let hash = password::derive(&prepared.password).map_err(|error| {
            Cause::other(format!("could not derive the password hash: {error}"))
        })?;
        let props = profile_props(&prepared.props, &self.options.version);

        let mail = if is_active {
            None
        } else {
            let reports = self.store.email_reports(&prepared.email).await?;
            if reports.bounce || reports.complaint {
                None
            } else {
                let verify = self.verify_email_token(
                    id,
                    &prepared.email,
                    prepared.invitation_token.as_deref(),
                    now_ms,
                )?;
                Some(self.mail_value(id, &prepared.email, &prepared.fullname, &verify, now_ms)?)
            }
        };

        let profile = self
            .store
            .create_profile(
                NewProfile {
                    id,
                    email: prepared.email.clone(),
                    fullname: prepared.fullname.clone(),
                    password_hash: hash,
                    props,
                    is_active,
                    backend: "penpot".to_owned(),
                },
                invitation.clone(),
                mail,
                &self.queue,
                now_ms,
            )
            .await?;
        let replace_props = register_audit_props(&profile, has_invitation);

        if !is_active {
            return Ok(CommandResult::ok(Value::map([
                (Value::kw("id"), Value::Uuid(profile.id)),
                (Value::kw("email"), Value::str(profile.email)),
            ]))
            .with_replace_props(replace_props)
            .with_audit_context(audit_action_context("email-verification"))
            .with_actor(profile.id));
        }

        let set_cookie = self.open_session(profile.id, ctx).await?;
        if let Some(target) = invitation {
            let raw = prepared.invitation_token.unwrap_or_default();
            let invitation_token =
                self.member_invitation_token(&raw, target, profile.id, now_ms)?;
            return Ok(CommandResult::ok(Value::map([
                (Value::kw("id"), Value::Uuid(profile.id)),
                (Value::kw("email"), Value::str(profile.email)),
                (Value::kw("invitation-token"), Value::str(invitation_token)),
            ]))
            .with_header("set-cookie", set_cookie)
            .with_replace_props(replace_props)
            .with_audit_context(audit_action_context("accept-invitation"))
            .with_actor(profile.id));
        }

        Ok(CommandResult::ok(Value::Map(profile_map(&profile)))
            .with_header("set-cookie", set_cookie)
            .with_replace_props(replace_props)
            .with_audit_context(audit_action_context("login"))
            .with_actor(profile.id))
    }

    /// A live profile already exists for the address. This path never opens a
    /// session: an anonymous caller must not take over an account.
    async fn repeated(
        &self,
        profile: AuthProfile,
        has_invitation: bool,
        now_ms: i64,
    ) -> Result<CommandResult, Cause> {
        if profile.is_blocked {
            return Ok(plain_identity(&profile)
                .with_replace_props(register_audit_props(&profile, has_invitation))
                .with_audit_context(audit_action_context("ignore-because-blocked"))
                .with_actor(profile.id)
                .with_audit_name("register-profile-retry"));
        }
        if !self.options.email_verification {
            return Err(email_already_exists());
        }

        let reports = self.store.email_reports(&profile.email).await?;
        let reported = reports.bounce || reports.complaint;
        let elapsed =
            now_ms.saturating_sub(profile.modified_at_ms) > self.options.email_verify_threshold_ms;
        let action = if reported {
            "ignore-because-complaints"
        } else if elapsed {
            "resend-email-verification"
        } else {
            "ignore"
        };
        if action == "resend-email-verification" {
            let verify = self.verify_email_token(profile.id, &profile.email, None, now_ms)?;
            let mail = self.mail_value(
                profile.id,
                &profile.email,
                &profile.fullname,
                &verify,
                now_ms,
            )?;
            self.store
                .resend_verification(profile.id, mail, &self.queue, now_ms)
                .await?;
        }
        Ok(plain_identity(&profile)
            .with_replace_props(profile_audit_props(&profile))
            .with_audit_context(audit_action_context(action))
            .with_actor(profile.id)
            .with_audit_name("register-profile-retry"))
    }

    fn verify_email_token(
        &self,
        profile_id: Uuid,
        email: &str,
        invitation_token: Option<&str>,
        now_ms: i64,
    ) -> Result<String, Cause> {
        let mut claims = vec![
            (Value::kw("iss"), Value::kw(VERIFY_EMAIL_ISSUER)),
            (
                Value::kw("exp"),
                Value::Instant(now_ms.saturating_add(VERIFY_EMAIL_LIFETIME_MS)),
            ),
            (Value::kw("profile-id"), Value::Uuid(profile_id)),
            (Value::kw("email"), Value::str(email)),
        ];
        if let Some(raw) = invitation_token {
            claims.push((Value::kw("invitation-token"), Value::str(raw)));
        }
        self.one_shot
            .encode_claims(&Value::map(claims), now_ms)
            .map_err(|error| Cause::other(format!("could not encode the token: {error}")))
    }

    fn identity_token(&self, profile_id: Uuid, now_ms: i64) -> Result<String, Cause> {
        let claims = Value::map([
            (Value::kw("iss"), Value::kw(PROFILE_IDENTITY_ISSUER)),
            (
                Value::kw("exp"),
                Value::Instant(now_ms.saturating_add(PROFILE_IDENTITY_LIFETIME_MS)),
            ),
            (Value::kw("profile-id"), Value::Uuid(profile_id)),
        ]);
        self.one_shot
            .encode_claims(&claims, now_ms)
            .map_err(|error| Cause::other(format!("could not encode the token: {error}")))
    }

    fn mail_value(
        &self,
        profile_id: Uuid,
        email: &str,
        name: &str,
        verify_token: &str,
        now_ms: i64,
    ) -> Result<Value, Cause> {
        let rendered = mailer::render_register(&mailer::RegisterEmail {
            public_uri: &self.public_uri,
            name,
            token: verify_token,
        });
        // `extra-data` is the identity token the complaint webhook uses to
        // attribute a report to this profile.
        let identity = self.identity_token(profile_id, now_ms)?;
        Ok(Value::map([
            (Value::kw("id"), Value::str("register")),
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
        ]))
    }

    async fn open_session(&self, profile_id: Uuid, ctx: &CommandContext) -> Result<String, Cause> {
        let user_agent = ctx
            .headers
            .get(axum::http::header::USER_AGENT)
            .and_then(|value| value.to_str().ok());
        let created = self.sessions.create_session(profile_id, user_agent).await?;
        let identity = SessionIdentity {
            id: created.id,
            profile_id,
            created_at_ms: Some(created.created_at_ms),
            modified_at_ms: created.modified_at_ms,
            sso_provider_id: None,
            sso_session_id: None,
        };
        let claims = SessionClaims::for_session(&identity, self.cookie.absolute_max_age);
        let encoded = self
            .token
            .encode_at(&claims, created.modified_at_ms)
            .map_err(|_| cause("internal", "token-encoding", None))?;
        self.cookie
            .assign(&encoded, created.modified_at_ms)
            .to_header_value()
            .map_err(|_| cause("internal", "cookie-rendering", None))
    }

    fn member_invitation_token(
        &self,
        raw: &str,
        target: InvitationTarget,
        member_id: Uuid,
        now_ms: i64,
    ) -> Result<String, Cause> {
        let mut claims = read_one_shot_claims(&self.one_shot, raw, now_ms)?;
        // The row that was locked and the claims must describe the same team
        // and address; `read_invitation` already checked the token shape, and
        // `create_profile` locked the row.
        claims.insert(Value::kw("team-id"), Value::Uuid(target.team_id));
        claims.insert(
            Value::kw("member-email"),
            Value::str(target.member_email.clone()),
        );
        claims.insert(Value::kw("member-id"), Value::Uuid(member_id));
        self.one_shot
            .encode_claims(&Value::Map(claims), now_ms)
            .map_err(|error| Cause::other(format!("could not encode the token: {error}")))
    }
}

impl Clone for RegistrationCommands {
    fn clone(&self) -> Self {
        Self {
            store: Arc::clone(&self.store),
            sessions: Arc::clone(&self.sessions),
            token: self.token.clone(),
            one_shot: self.one_shot.clone(),
            cookie: self.cookie.clone(),
            public_uri: self.public_uri.clone(),
            queue: self.queue.clone(),
            options: self.options.clone(),
            clock: Arc::clone(&self.clock),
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

fn parse_prepared(claims: &transit::Map) -> Result<PreparedProfile, Cause> {
    let email = claims
        .get_kw("email")
        .and_then(Value::as_str)
        .map(clean_email)
        .filter(|email| !email.is_empty())
        .ok_or_else(invalid_token)?;
    let fullname = claims
        .get_kw("fullname")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .ok_or_else(invalid_token)?;
    let password = claims
        .get_kw("password")
        .and_then(Value::as_str)
        .filter(|password| !password.trim().is_empty())
        .filter(|password| password.encode_utf16().count() <= PASSWORD_MAX)
        .map(str::to_owned)
        .ok_or_else(invalid_token)?;
    let invitation_token = match claims.get_kw("invitation-token") {
        Some(Value::Str(raw)) => Some(raw.clone()),
        None => None,
        Some(_) => return Err(invalid_token()),
    };
    let props = match claims.get_kw("props") {
        Some(Value::Map(map)) => Value::Map(map.clone()),
        None => Value::map(Vec::<(Value, Value)>::new()),
        Some(_) => return Err(invalid_token()),
    };
    let claim_active = claims
        .get_kw("is-active")
        .is_some_and(|value| matches!(value, Value::Bool(true)))
        || claims
            .get_kw("email-verified")
            .is_some_and(|value| matches!(value, Value::Bool(true)));
    Ok(PreparedProfile {
        email,
        fullname,
        password,
        invitation_token,
        props,
        claim_active,
    })
}

fn read_invitation(token: &Token, raw: &str, now_ms: i64) -> Result<InvitationTarget, Cause> {
    let claims = read_one_shot_claims(token, raw, now_ms)?;
    require_issuer(
        &claims,
        crate::commands::verify_token::TEAM_INVITATION_ISSUER,
    )?;
    let team_id = claims
        .get_kw("team-id")
        .and_then(Value::as_uuid)
        .ok_or_else(invalid_token)?;
    let member_email = claims
        .get_kw("member-email")
        .and_then(Value::as_str)
        .map(clean_email)
        .filter(|email| !email.is_empty())
        .ok_or_else(invalid_token)?;
    Ok(InvitationTarget {
        team_id,
        member_email,
    })
}

fn required_string(ctx: &CommandContext, name: &str) -> Result<String, Cause> {
    ctx.param(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(params_validation)
}

fn required_text(ctx: &CommandContext, name: &str) -> Result<String, Cause> {
    let value = required_string(ctx, name)?;
    let value = value.trim().to_owned();
    if value.is_empty() {
        return Err(params_validation());
    }
    Ok(value)
}

fn required_word(ctx: &CommandContext, max: usize) -> Result<String, Cause> {
    let value = required_string(ctx, "password")?;
    if value.trim().is_empty() || value.encode_utf16().count() > max {
        return Err(params_validation());
    }
    Ok(value)
}

fn bool_param(ctx: &CommandContext, name: &str) -> bool {
    matches!(ctx.param(name), Some(Value::Bool(true)))
}

fn optional_token(ctx: &CommandContext, name: &str) -> Result<Option<String>, Cause> {
    let Some(value) = ctx.param(name) else {
        return Ok(None);
    };
    let Some(raw) = value.as_str() else {
        return Err(params_validation());
    };
    if raw.chars().count() > TOKEN_MAX {
        return Err(params_validation());
    }
    Ok(Some(raw.to_owned()))
}

/// `audit/extract-utm-params`: `utm_*`/`mtm_*` keys become
/// `:penpot/utm-*`/`:penpot/mtm-*` props.
fn utm_props(ctx: &CommandContext) -> Map {
    let Some(params) = ctx.params.as_map() else {
        return Map::new();
    };
    let mut props = Map::new();
    for (key, value) in params.iter() {
        let Some(name) = key.as_keyword().or_else(|| key.as_str()) else {
            continue;
        };
        // `str/kebab` keeps the prefix: `utm_campaign` becomes
        // `:penpot/utm-campaign`, not `:penpot/campaign`.
        let name = name.replace('_', "-").to_lowercase();
        if !(name.starts_with("utm-") || name.starts_with("mtm-")) {
            continue;
        }
        props.insert(Value::kw(format!("penpot/{name}")), value.clone());
    }
    props
}

fn with_newsletter(props: &Value) -> Value {
    let mut map = match props {
        Value::Map(map) => map.clone(),
        _ => Map::new(),
    };
    map.insert(Value::kw("newsletter-updates"), Value::Bool(true));
    Value::Map(map)
}

/// `create-profile` defaults merged over the prepared props.
pub(crate) fn profile_props(props: &Value, version: &str) -> Value {
    let mut map = match props {
        Value::Map(map) => map.clone(),
        _ => Map::new(),
    };
    map.insert(Value::kw("viewed-tutorial?"), Value::Bool(false));
    map.insert(Value::kw("viewed-walkthrough?"), Value::Bool(false));
    map.insert(
        Value::kw("nudge"),
        Value::map([
            (Value::kw("big"), Value::Integer(10)),
            (Value::kw("small"), Value::Integer(1)),
        ]),
    );
    map.insert(Value::kw("v2-info-shown"), Value::Bool(true));
    map.insert(Value::kw("release-notes-viewed"), Value::str(version));
    Value::Map(map)
}

fn check_whitelist(options: &RegistrationOptions, email: &str) -> Result<(), Cause> {
    let Some(whitelist) = &options.whitelist else {
        return Ok(());
    };
    let domain = email.rsplit_once('@').map_or("", |(_, domain)| domain);
    if whitelist.contains(&domain.to_lowercase()) {
        Ok(())
    } else {
        Err(cause(
            "restriction",
            "email-domain-is-not-allowed",
            Some("email domain not in whitelist"),
        ))
    }
}

/// `app.email.blacklist/contains?`: a listed domain also blocks its
/// subdomains.
fn check_blacklist(options: &RegistrationOptions, email: &str) -> Result<(), Cause> {
    if options.blacklist.is_empty() {
        return Ok(());
    }
    let domain = email
        .rsplit_once('@')
        .map_or("", |(_, domain)| domain)
        .to_lowercase();
    let parts: Vec<&str> = domain.split('.').collect();
    for start in 0..parts.len() {
        if options.blacklist.contains(&parts[start..].join(".")) {
            return Err(cause(
                "restriction",
                "email-domain-is-not-allowed",
                Some("email domain in blacklist"),
            ));
        }
    }
    Ok(())
}

fn plain_identity(profile: &AuthProfile) -> CommandResult {
    CommandResult::ok(Value::map([
        (Value::kw("id"), Value::Uuid(profile.id)),
        (Value::kw("email"), Value::str(profile.email.clone())),
    ]))
}

/// `::audit/replace-props` for a created profile or a blocked retry: the
/// profile props plus `from-invitation`, which Clojure always keeps.
fn register_audit_props(profile: &AuthProfile, has_invitation: bool) -> Value {
    let mut props = profile_audit_props(profile)
        .as_map()
        .cloned()
        .unwrap_or_default();
    props.insert(Value::kw("from-invitation"), Value::Bool(has_invitation));
    Value::Map(props)
}

fn audit_action_context(action: &str) -> Value {
    Value::map([(Value::kw("action"), Value::str(action))])
}

fn registration_disabled() -> Cause {
    cause(
        "restriction",
        "registration-disabled",
        Some("registration disabled"),
    )
}

fn email_does_not_match_invitation() -> Cause {
    cause(
        "restriction",
        "email-does-not-match-invitation",
        Some("email should match the invitation"),
    )
}

fn email_already_exists() -> Cause {
    cause(
        "validation",
        "email-already-exists",
        Some("email already exists"),
    )
}

fn email_as_password() -> Cause {
    cause(
        "validation",
        "email-as-password",
        Some("you can't use your email as password"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utm_props_keep_the_namespace_and_dash_the_name() {
        let params = Value::map([
            (Value::str("utm_campaign"), Value::str("spring")),
            (Value::kw("mtm_source"), Value::str("news")),
            (Value::kw("email"), Value::str("user@example.com")),
        ]);
        let props = utm_props(&CommandContext {
            name: "prepare-register-profile".to_owned(),
            module: crate::context::Module::Main,
            method: axum::http::Method::POST,
            path: "/".to_owned(),
            request_id: Uuid::nil(),
            session_id: None,
            client_ip: None,
            params,
            identity: crate::context::Identity::default(),
            headers: axum::http::HeaderMap::new(),
        });
        assert_eq!(
            props.get_kw("penpot/utm-campaign"),
            Some(&Value::str("spring"))
        );
        assert_eq!(props.get_kw("penpot/mtm-source"), Some(&Value::str("news")));
        assert_eq!(props.get_kw("email"), None);
    }

    #[test]
    fn profile_props_apply_the_clojure_defaults() {
        let props = profile_props(
            &Value::map([(Value::kw("nudge"), Value::str("ignored"))]),
            "2.18",
        );
        let map = props.as_map().expect("map");
        assert_eq!(
            map.get_kw("release-notes-viewed"),
            Some(&Value::str("2.18"))
        );
        assert_eq!(map.get_kw("v2-info-shown"), Some(&Value::Bool(true)));
        assert_eq!(
            map.get_kw("nudge")
                .and_then(Value::as_map)
                .and_then(|nudge| { nudge.get_kw("big") }),
            Some(&Value::Integer(10))
        );
    }
}
