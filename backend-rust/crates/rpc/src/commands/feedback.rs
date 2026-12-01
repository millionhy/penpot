//! `send-user-feedback` (M97).
//!
//! Ports `app.rpc.commands.feedback`. The command is gated by the
//! `user-feedback` flag, reads the caller's profile, renders the
//! `app/email/feedback` template and queues one `sendmail` task addressed to
//! `user-feedback-destination`. The error report travels as the
//! `error-report.txt` attachment. Clojure falls back to the legacy
//! `feedback-destination` key; that key is not in `schema:config`, so this
//! port ignores it.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::Value;

use crate::auth::Clock;
use crate::climit::command_limits;
use crate::commands::auth::{AuthProfile, ProfileStore};
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::{authentication_required, cause, not_found, params_validation};

/// `schema:send-user-feedback` bounds.
pub const SUBJECT_MAX: usize = 500;
pub const CONTENT_MAX: usize = 2500;
pub const ERROR_HREF_MAX: usize = 2500;
pub const ERROR_REPORT_MAX: usize = 1_048_576;

/// `:feedback-type` when the client omits one.
pub const DEFAULT_FEEDBACK_TYPE: &str = "not-specified";

/// Inserts the rendered `sendmail` task.
#[async_trait]
pub trait FeedbackMailQueue: Send + Sync {
    /// Queue one mail in a transaction of its own.
    async fn enqueue(&self, mail: Value, queue: &str, now_ms: i64) -> Result<(), Cause>;
}

/// The parsed `schema:send-user-feedback` map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedbackParams {
    pub subject: String,
    pub content: String,
    pub feedback_type: String,
    pub error_href: Option<String>,
    pub error_report: Option<String>,
}

/// Registers `send-user-feedback`.
pub struct FeedbackCommands {
    profiles: Arc<dyn ProfileStore>,
    mail: Arc<dyn FeedbackMailQueue>,
    queue: String,
    enabled: bool,
    destination: Option<String>,
    clock: Clock,
}

impl FeedbackCommands {
    #[must_use]
    pub fn new(
        profiles: Arc<dyn ProfileStore>,
        mail: Arc<dyn FeedbackMailQueue>,
        tenant: &str,
    ) -> Self {
        Self {
            profiles,
            mail,
            queue: format!("{tenant}:default"),
            enabled: false,
            destination: None,
            clock: Arc::new(system_now_ms),
        }
    }

    /// Mirror the `user-feedback` flag.
    #[must_use]
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// `user-feedback-destination`; feedback is refused when it is unset.
    #[must_use]
    pub fn with_destination(mut self, destination: Option<String>) -> Self {
        self.destination = destination;
        self
    }

    /// Freeze the handler clock. Tests use it; production keeps the wall
    /// clock.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let profiles = Arc::clone(&self.profiles);
        let mail = Arc::clone(&self.mail);
        let queue = self.queue.clone();
        let enabled = self.enabled;
        let destination = self.destination.clone();
        let clock = Arc::clone(&self.clock);
        registry.register(
            Command::new("send-user-feedback", move |ctx| {
                send_user_feedback(
                    Arc::clone(&profiles),
                    Arc::clone(&mail),
                    queue.clone(),
                    enabled,
                    destination.clone(),
                    Arc::clone(&clock),
                    ctx,
                )
            })
            .params(ParamSchema::new([
                ParamSpec::required("subject", ParamKind::Str),
                ParamSpec::required("content", ParamKind::Str),
                ParamSpec::optional("type", ParamKind::Str),
                ParamSpec::optional("error-href", ParamKind::Str),
                ParamSpec::optional("error-report", ParamKind::Str),
            ]))
            .climits(command_limits("send-user-feedback")),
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

#[allow(clippy::too_many_arguments, reason = "one command, one wiring point")]
fn send_user_feedback(
    profiles: Arc<dyn ProfileStore>,
    mail: Arc<dyn FeedbackMailQueue>,
    queue: String,
    enabled: bool,
    destination: Option<String>,
    clock: Clock,
    ctx: CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        let profile_id = ctx.profile_id().ok_or_else(authentication_required)?;
        if !enabled {
            return Err(cause(
                "restriction",
                "feedback-disabled",
                Some("feedback not enabled"),
            ));
        }
        let params = FeedbackParams::parse(&ctx)?;
        let Some(profile) = profiles.read(profile_id).await? else {
            return Err(not_found());
        };
        let Some(destination) = destination else {
            return Err(cause(
                "internal",
                "feedback-destination-missing",
                Some("user-feedback-destination is not configured"),
            ));
        };
        let value = feedback_mail(&profile, &params, &destination);
        mail.enqueue(value, &queue, (clock)()).await?;
        Ok(CommandResult::empty())
    })
}

impl FeedbackParams {
    fn parse(ctx: &CommandContext) -> Result<Self, Cause> {
        let subject = optional_text(ctx, "subject", SUBJECT_MAX)?.ok_or_else(params_validation)?;
        let content = optional_text(ctx, "content", CONTENT_MAX)?.ok_or_else(params_validation)?;
        Ok(Self {
            subject,
            content,
            feedback_type: optional_text(ctx, "type", usize::MAX)?
                .unwrap_or_else(|| DEFAULT_FEEDBACK_TYPE.to_owned()),
            error_href: optional_text(ctx, "error-href", ERROR_HREF_MAX)?,
            error_report: optional_text(ctx, "error-report", ERROR_REPORT_MAX)?,
        })
    }
}

/// `[:string {:max N}]`: malli counts UTF-16 code units.
fn optional_text(ctx: &CommandContext, name: &str, max: usize) -> Result<Option<String>, Cause> {
    match ctx.param(name) {
        None | Some(Value::Nil) => Ok(None),
        Some(value) => {
            let Some(raw) = value.as_str() else {
                return Err(params_validation());
            };
            if raw.encode_utf16().count() > max {
                return Err(params_validation());
            }
            Ok(Some(raw.to_owned()))
        }
    }
}

/// `app.email/user-feedback` with the keys the `sendmail` handler reads.
fn feedback_mail(profile: &AuthProfile, params: &FeedbackParams, destination: &str) -> Value {
    let profile_id = profile.id.to_string();
    let rendered = mailer::render_feedback(&mailer::FeedbackEmail {
        profile_id: &profile_id,
        profile_fullname: &profile.fullname,
        profile_email: &profile.email,
        subject: &params.subject,
        feedback_type: &params.feedback_type,
        content: &params.content,
        error_href: params.error_href.as_deref(),
    });
    let mut entries = vec![
        (Value::kw("id"), Value::str("feedback")),
        (Value::kw("to"), Value::str(destination.to_owned())),
        (Value::kw("reply-to"), Value::str(profile.email.clone())),
        (
            Value::kw("subject"),
            Value::str(rendered.subject.trim().to_owned()),
        ),
        (
            Value::kw("body"),
            Value::map([
                (Value::str("text/plain"), Value::str(rendered.text)),
                (Value::str("text/html"), Value::str(rendered.html)),
            ]),
        ),
    ];
    if let Some(report) = &params.error_report {
        entries.push((
            Value::kw("attachments"),
            Value::map([(Value::str("error-report.txt"), Value::str(report.clone()))]),
        ));
    }
    Value::map(entries)
}
