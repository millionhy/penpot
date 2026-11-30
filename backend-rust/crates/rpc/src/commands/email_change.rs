//! Profile email changes (M33).
//!
//! Ports `request-email-change` from `app.rpc.commands.profile`. Without
//! SMTP the address changes immediately. With SMTP the command mails a
//! 15-minute `change-email` token to the current address and lets
//! `verify-token` apply the change.
//!
//! The SMTP path keeps the same order as Clojure: address conflict, muted
//! profile, global bounce/complaint reports for the new address, then the
//! same checks for the current address. The mail carries a 30-day
//! `profile-identity` token in `extra-data`.
//!
//! Not ported, on purpose:
//!
//! * the audit event that wraps the Clojure command.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use session::Token;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::commands::auth::clean_email;
use crate::commands::invitations::EmailReports;
use crate::context::CommandContext;
use crate::params::ParamKind;
use crate::params::ParamSchema;
use crate::params::ParamSpec;
use crate::registry::Command;
use crate::registry::HandlerFuture;
use crate::registry::Registry;
use crate::response::CommandResult;

use super::{authentication_required, not_found, params_validation};

/// `:iss` of the token mailed by `request-email-change`.
pub const CHANGE_EMAIL_ISSUER: &str = "change-email";
/// `:iss` of the complaint attribution token in `extra-data`.
pub const PROFILE_IDENTITY_ISSUER: &str = "profile-identity";
/// `ct/in-future "15m"`.
pub const CHANGE_EMAIL_LIFETIME_MS: i64 = 15 * 60 * 1000;
/// `ct/in-future {:days 30}`.
pub const PROFILE_IDENTITY_LIFETIME_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// The profile fields and report counters the SMTP request path reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailChangeCandidate {
    pub id: Uuid,
    pub email: String,
    pub fullname: String,
    pub is_muted: bool,
    /// `global_complaint_report` rows for the current address.
    pub current_email_reports: EmailReports,
    /// `profile_complaint_report` rows inside the bounce window.
    pub profile_bounces: i64,
    /// `profile_complaint_report` rows inside the complaint window.
    pub profile_complaints: i64,
}

/// Reads and writes behind email changes.
#[async_trait]
pub trait EmailChangeStore: Send + Sync {
    /// The profile plus report counters, or `None` when it is gone.
    async fn candidate(
        &self,
        profile_id: Uuid,
        complaint_max_age_ms: i64,
        bounce_max_age_ms: i64,
    ) -> Result<Option<EmailChangeCandidate>, Cause>;

    /// `profile/get-profile-by-email`: live rows and rows awaiting physical
    /// deletion both reserve an address.
    async fn email_taken(&self, email: &str) -> Result<bool, Cause>;

    /// Global bounce/complaint rows for one address.
    async fn email_reports(&self, email: &str) -> Result<EmailReports, Cause>;

    /// Queue the rendered mail task.
    async fn queue_mail(&self, mail: Value, queue: &str, now_ms: i64) -> Result<(), Cause>;

    /// Apply the no-SMTP shortcut under a row lock.
    async fn change_immediately(&self, profile_id: Uuid, email: &str) -> Result<(), Cause>;
}

/// Flags and report thresholds from `app.config`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmailChangeOptions {
    /// `smtp` flag.
    pub smtp: bool,
    /// `profile-complaint-threshold`.
    pub complaint_threshold: i64,
    /// `profile-complaint-max-age`.
    pub complaint_max_age_ms: i64,
    /// `profile-bounce-threshold`.
    pub bounce_threshold: i64,
    /// `profile-bounce-max-age`.
    pub bounce_max_age_ms: i64,
}

impl Default for EmailChangeOptions {
    fn default() -> Self {
        let week_ms = 7 * 24 * 60 * 60 * 1000;
        Self {
            smtp: false,
            complaint_threshold: 2,
            complaint_max_age_ms: week_ms,
            bounce_threshold: 10,
            bounce_max_age_ms: week_ms,
        }
    }
}

/// Registers `request-email-change`.
#[derive(Clone)]
pub struct EmailChangeCommands {
    pub store: Arc<dyn EmailChangeStore>,
    one_shot: Token,
    public_uri: String,
    queue: String,
    options: EmailChangeOptions,
    clock: Clock,
}

impl EmailChangeCommands {
    #[must_use]
    pub fn new(
        store: Arc<dyn EmailChangeStore>,
        token: Token,
        public_uri: &str,
        tenant: &str,
        options: EmailChangeOptions,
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
        let command = self.clone();
        registry.register(
            Command::new("request-email-change", move |ctx| command.request(ctx)).params(
                ParamSchema::new([ParamSpec::required("email", ParamKind::Email)]),
            ),
        );
    }

    fn request(&self, ctx: CommandContext) -> HandlerFuture {
        let store = Arc::clone(&self.store);
        let commands = self.clone();
        let clock = Arc::clone(&self.clock);

        Box::pin(async move {
            let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
            let email = clean_email(&required_string(&ctx, "email")?);
            let candidate = store
                .candidate(
                    profile_id,
                    commands.options.complaint_max_age_ms,
                    commands.options.bounce_max_age_ms,
                )
                .await?
                .ok_or_else(not_found)?;

            if !commands.options.smtp {
                store.change_immediately(profile_id, &email).await?;
                return Ok(CommandResult::ok(Value::map([(
                    Value::kw("changed"),
                    Value::Bool(true),
                )])));
            }

            commands
                .request_mail(store.as_ref(), candidate, email, clock())
                .await
        })
    }

    async fn request_mail(
        &self,
        store: &dyn EmailChangeStore,
        candidate: EmailChangeCandidate,
        email: String,
        now_ms: i64,
    ) -> Result<CommandResult, Cause> {
        if email != candidate.email && store.email_taken(&email).await? {
            return Err(email_already_exists());
        }
        self.check_profile_reports(&candidate)?;

        let new_reports = store.email_reports(&email).await?;
        if new_reports.bounce {
            return Err(email_has_permanent_bounces(&email));
        }
        if new_reports.complaint {
            return Err(email_has_complaints(&email));
        }
        if candidate.current_email_reports.bounce {
            return Err(email_has_permanent_bounces(&candidate.email));
        }
        if candidate.current_email_reports.complaint {
            return Err(email_has_complaints(&candidate.email));
        }

        let token = self.change_email_token(candidate.id, &email, now_ms)?;
        let identity = self.identity_token(candidate.id, now_ms)?;
        let rendered = mailer::render_change_email(&mailer::ChangeEmailEmail {
            public_uri: &self.public_uri,
            name: &candidate.fullname,
            pending_email: &email,
            token: &token,
        });
        let mail = Value::map([
            (Value::kw("id"), Value::str("change-email")),
            (Value::kw("to"), Value::str(candidate.email)),
            (Value::kw("subject"), Value::str(rendered.subject.trim())),
            (
                Value::kw("body"),
                Value::map([
                    (Value::str("text/plain"), Value::str(rendered.text)),
                    (Value::str("text/html"), Value::str(rendered.html)),
                ]),
            ),
            (Value::kw("extra-data"), Value::str(identity)),
        ]);
        store.queue_mail(mail, &self.queue, now_ms).await?;
        Ok(CommandResult::empty())
    }

    fn check_profile_reports(&self, candidate: &EmailChangeCandidate) -> Result<(), Cause> {
        if candidate.is_muted
            || candidate.profile_bounces >= self.options.bounce_threshold
            || candidate.profile_complaints >= self.options.complaint_threshold
        {
            return Err(profile_is_muted());
        }
        Ok(())
    }

    fn change_email_token(
        &self,
        profile_id: Uuid,
        email: &str,
        now_ms: i64,
    ) -> Result<String, Cause> {
        let claims = Value::map([
            (Value::kw("iss"), Value::kw(CHANGE_EMAIL_ISSUER)),
            (
                Value::kw("exp"),
                Value::Instant(now_ms.saturating_add(CHANGE_EMAIL_LIFETIME_MS)),
            ),
            (Value::kw("profile-id"), Value::Uuid(profile_id)),
            (Value::kw("email"), Value::str(email.to_owned())),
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

fn email_already_exists() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("email-already-exists")),
        (Value::kw("hint"), Value::str("email already exists")),
    ]))
}

fn profile_is_muted() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("profile-is-muted")),
        (
            Value::kw("hint"),
            Value::str(
                "looks like the profile has reported repeatedly as spam or has permanent bounces.",
            ),
        ),
    ]))
}

fn email_has_permanent_bounces(email: &str) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("restriction")),
        (Value::kw("code"), Value::kw("email-has-permanent-bounces")),
        (Value::kw("email"), Value::str(email.to_owned())),
        (
            Value::kw("hint"),
            Value::str("looks like the email has bounce reports"),
        ),
    ]))
}

fn email_has_complaints(email: &str) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("restriction")),
        (Value::kw("code"), Value::kw("email-has-complaints")),
        (Value::kw("email"), Value::str(email.to_owned())),
        (
            Value::kw("hint"),
            Value::str("looks like the email has spam complaint reports"),
        ),
    ]))
}
