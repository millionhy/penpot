//! Password recovery (M32).
//!
//! Ports `request-profile-recovery` and `recover-profile` from
//! `app.rpc.commands.auth`. The first mints a 15-minute `password-recovery`
//! JWE and queues the reset mail; the second exchanges that token for a new
//! password, activates the profile and queues the `password-changed` notice.
//!
//! Both commands answer 204 whether or not a profile matched. The request
//! path deliberately stays silent for unknown, muted, bounced, complained
//! and recently mailed addresses so the endpoint does not reveal accounts.
//!
//! Not ported, on purpose:
//!
//! * the Redis-backed login lockout (`app.auth.login-lockout`); this crate has
//!   no lockout component yet, so `clear-attempts!` has nothing to clear;
//! * the audit event that wraps the Clojure command.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use session::Token;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::climit::command_limits;
use crate::commands::auth::{clean_email, AuthProfile};
use crate::commands::invitations::EmailReports;
use crate::commands::profile::validate_password_strength;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::{
    invalid_token, params_validation, password_changed_mail, read_one_shot_claims, require_issuer,
};

/// `:iss` of the token the reset mail carries.
pub const RECOVERY_ISSUER: &str = "password-recovery";
/// `:iss` of the complaint attribution token in `extra-data`.
pub const PROFILE_IDENTITY_ISSUER: &str = "profile-identity";
/// `ct/in-future "15m"`.
pub const RECOVERY_LIFETIME_MS: i64 = 15 * 60 * 1000;
/// `ct/in-future {:days 30}`.
pub const PROFILE_IDENTITY_LIFETIME_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// `schema:password` caps the password at 500 characters.
pub const PASSWORD_MAX: usize = 500;

/// The profile and report counters `request-profile-recovery` reads before it
/// decides to send mail.
#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryCandidate {
    pub profile: AuthProfile,
    /// `global_complaint_report` rows for the address.
    pub global_reports: EmailReports,
    /// `profile_complaint_report` rows inside the bounce window.
    pub profile_bounces: i64,
    /// `profile_complaint_report` rows inside the complaint window.
    pub profile_complaints: i64,
}

/// The two profile fields the `password-changed` template needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryIdentity {
    pub email: String,
    pub fullname: String,
}

/// Reads and writes behind password recovery.
#[async_trait]
pub trait RecoveryStore: Send + Sync {
    /// The profile with this email plus the report counters used by
    /// `app.email/allow-send-emails?` and the global bounce/complaint checks.
    async fn candidate(
        &self,
        email: &str,
        complaint_max_age_ms: i64,
        bounce_max_age_ms: i64,
    ) -> Result<Option<RecoveryCandidate>, Cause>;

    /// The profile identity for a valid reset token, or `None` when the row
    /// no longer exists.
    async fn identity(&self, profile_id: Uuid) -> Result<Option<RecoveryIdentity>, Cause>;

    /// Bump `modified_at` and enqueue the reset mail in one transaction.
    async fn queue_recovery(
        &self,
        profile_id: Uuid,
        mail: Value,
        queue: &str,
        now_ms: i64,
    ) -> Result<(), Cause>;

    /// Set the new password, activate the profile and enqueue the
    /// `password-changed` mail in one transaction.
    async fn reset_password(
        &self,
        profile_id: Uuid,
        password_hash: &str,
        mail: Value,
        queue: &str,
        now_ms: i64,
    ) -> Result<(), Cause>;
}

/// Limits and report thresholds from `app.config`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryOptions {
    /// `email-verify-threshold`.
    pub email_verify_threshold_ms: i64,
    /// `profile-complaint-threshold`.
    pub complaint_threshold: i64,
    /// `profile-complaint-max-age`.
    pub complaint_max_age_ms: i64,
    /// `profile-bounce-threshold`.
    pub bounce_threshold: i64,
    /// `profile-bounce-max-age`.
    pub bounce_max_age_ms: i64,
}

impl Default for RecoveryOptions {
    fn default() -> Self {
        let week_ms = 7 * 24 * 60 * 60 * 1000;
        Self {
            email_verify_threshold_ms: 15 * 60 * 1000,
            complaint_threshold: 2,
            complaint_max_age_ms: week_ms,
            bounce_threshold: 10,
            bounce_max_age_ms: week_ms,
        }
    }
}

/// Registers `request-profile-recovery` and `recover-profile`.
pub struct RecoveryCommands {
    pub store: Arc<dyn RecoveryStore>,
    /// Codes the one-shot tokens `app.tokens/generate` mints without a
    /// header.
    one_shot: Token,
    public_uri: String,
    /// Task queue of `sendmail`, already carrying the tenant prefix.
    queue: String,
    options: RecoveryOptions,
    clock: Clock,
}

impl RecoveryCommands {
    #[must_use]
    pub fn new(
        store: Arc<dyn RecoveryStore>,
        token: Token,
        public_uri: &str,
        tenant: &str,
        options: RecoveryOptions,
    ) -> Self {
        Self {
            store,
            one_shot: token.without_header(),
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
        let request = self.clone();
        registry.register(
            Command::new("request-profile-recovery", move |ctx| request.request(ctx))
                .public()
                .params(ParamSchema::new([ParamSpec::required(
                    "email",
                    ParamKind::Email,
                )])),
        );

        let recover = self.clone();
        registry.register(
            Command::new("recover-profile", move |ctx| recover.recover(ctx))
                .public()
                .params(ParamSchema::new([
                    ParamSpec::required("token", ParamKind::Str),
                    ParamSpec::required("password", ParamKind::Str),
                ]))
                .climits(command_limits("recover-profile")),
        );
    }

    fn request(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        let options = self.options;
        let clock = Arc::clone(&self.clock);
        let commands = self.clone();

        Box::pin(async move {
            let email = clean_email(&required_string(&ctx, "email")?);
            let now_ms = (clock)();

            let Some(candidate) = store
                .candidate(
                    &email,
                    options.complaint_max_age_ms,
                    options.bounce_max_age_ms,
                )
                .await?
            else {
                return Ok(CommandResult::empty());
            };
            if !commands.may_send(&candidate, now_ms) {
                return Ok(CommandResult::empty());
            }

            let token = commands.recovery_token(candidate.profile.id, now_ms)?;
            let mail = commands.recovery_mail(&candidate.profile, &token, now_ms)?;
            store
                .queue_recovery(candidate.profile.id, mail, &commands.queue, now_ms)
                .await?;
            Ok(CommandResult::empty())
        })
    }

    fn recover(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        let one_shot = self.one_shot.clone();
        let public_uri = self.public_uri.clone();
        let queue = self.queue.clone();
        let clock = Arc::clone(&self.clock);

        Box::pin(async move {
            let raw = required_string(&ctx, "token")?;
            let password = required_password(&ctx, PASSWORD_MAX)?;
            // Clojure validates the strength before it looks at the token.
            validate_password_strength(&password)?;
            let now_ms = (clock)();
            let claims = read_one_shot_claims(&one_shot, &raw, now_ms)?;
            require_issuer(&claims, RECOVERY_ISSUER)?;
            let profile_id = claims
                .get_kw("profile-id")
                .and_then(Value::as_uuid)
                .ok_or_else(invalid_token)?;

            let Some(identity) = store.identity(profile_id).await? else {
                return Ok(CommandResult::empty());
            };

            let hash = password::derive(&password).map_err(|error| {
                Cause::other(format!("could not derive the new password hash: {error}"))
            })?;
            let mail = password_changed_mail(&public_uri, &identity.email, &identity.fullname);
            store
                .reset_password(profile_id, &hash, mail, &queue, now_ms)
                .await?;
            Ok(CommandResult::empty())
        })
    }

    fn may_send(&self, candidate: &RecoveryCandidate, now_ms: i64) -> bool {
        let profile = &candidate.profile;
        if profile.is_muted {
            return false;
        }
        if candidate.global_reports.bounce || candidate.global_reports.complaint {
            return false;
        }
        if candidate.profile_bounces >= self.options.bounce_threshold {
            return false;
        }
        if candidate.profile_complaints >= self.options.complaint_threshold {
            return false;
        }
        now_ms.saturating_sub(profile.modified_at_ms) > self.options.email_verify_threshold_ms
    }

    fn recovery_token(&self, profile_id: Uuid, now_ms: i64) -> Result<String, Cause> {
        let claims = Value::map([
            (Value::kw("iss"), Value::kw(RECOVERY_ISSUER)),
            (
                Value::kw("exp"),
                Value::Instant(now_ms.saturating_add(RECOVERY_LIFETIME_MS)),
            ),
            (Value::kw("profile-id"), Value::Uuid(profile_id)),
        ]);
        self.one_shot
            .encode_claims(&claims, now_ms)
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

    fn recovery_mail(
        &self,
        profile: &AuthProfile,
        token: &str,
        now_ms: i64,
    ) -> Result<Value, Cause> {
        let rendered = mailer::render_password_recovery(&mailer::PasswordRecoveryEmail {
            public_uri: &self.public_uri,
            name: &profile.fullname,
            token,
        });
        let identity = self.identity_token(profile.id, now_ms)?;
        Ok(Value::map([
            (Value::kw("id"), Value::str("password-recovery")),
            (Value::kw("to"), Value::str(&profile.email)),
            (Value::kw("subject"), Value::str(rendered.subject.trim())),
            (
                Value::kw("body"),
                Value::map([
                    (Value::str("text/plain"), Value::str(rendered.text)),
                    (Value::str("text/html"), Value::str(rendered.html)),
                ]),
            ),
            (Value::kw("extra-data"), Value::str(identity)),
        ]))
    }
}

impl Clone for RecoveryCommands {
    fn clone(&self) -> Self {
        Self {
            store: Arc::clone(&self.store),
            one_shot: self.one_shot.clone(),
            public_uri: self.public_uri.clone(),
            queue: self.queue.clone(),
            options: self.options,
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

fn required_string(ctx: &CommandContext, name: &str) -> Result<String, Cause> {
    ctx.param(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(params_validation)
}

fn required_password(ctx: &CommandContext, max: usize) -> Result<String, Cause> {
    let value = required_string(ctx, "password")?;
    if value.trim().is_empty() || value.encode_utf16().count() > max {
        return Err(params_validation());
    }
    Ok(value)
}
