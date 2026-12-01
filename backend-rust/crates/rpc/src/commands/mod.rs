//! Command ports that need a store, as opposed to the M3 skeleton samples.

use errors::Cause;
use transit::Value;

pub mod access_token;
pub mod audit;
pub mod auth;
pub mod binfile;
pub mod binfile_import;
pub mod clone_template;
pub mod comments;
pub mod dashboard;
pub mod demo;
pub mod email_change;
pub mod environment;
pub mod error_reports;
pub mod feedback;
pub mod file_create;
pub mod files;
pub mod fonts;
pub mod invitations;
pub mod ldap_login;
pub mod libraries;
pub mod management;
pub mod media_refs;
pub mod nitrate;
pub mod plugins;
pub mod profile;
pub mod projects;
pub mod realize;
pub mod recovery;
pub mod registration;
pub mod shares;
pub mod snapshots;
pub mod sso;
mod stats;
mod summary;
pub mod teams;
pub mod templates;
pub mod update_file;
pub mod verify_token;
pub mod viewer;
pub mod webhooks;
pub mod zipfile;

/// Longest one-shot token accepted by the commands that mint their own
/// tokens (`schema:token` caps them at 6000).
pub(crate) const MAX_ONE_SHOT_TOKEN_LENGTH: usize = 6000;

/// Build the `ex-data` map [`Cause::error`] carries.
pub(crate) fn cause(kind: &str, code: &str, hint: Option<&str>) -> Cause {
    let mut entries = vec![
        (Value::kw("type"), Value::kw(kind)),
        (Value::kw("code"), Value::kw(code)),
    ];
    if let Some(hint) = hint {
        entries.push((Value::kw("hint"), Value::str(hint)));
    }
    Cause::error(Value::map(entries))
}

pub(crate) fn authentication_required() -> Cause {
    cause("authentication", "authentication-required", None)
}

pub(crate) fn params_validation() -> Cause {
    cause("validation", "params-validation", None)
}

pub(crate) fn not_found() -> Cause {
    cause("not-found", "object-not-found", Some("not found"))
}

/// `validation/invalid-token`, the catch-all of the one-shot token flows.
pub(crate) fn invalid_token() -> Cause {
    cause("validation", "invalid-token", None)
}

/// `validation/invalid-token` with the `reason` the shell maps to a screen.
pub(crate) fn invalid_token_with_reason(reason: &str) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("invalid-token")),
        (Value::kw("reason"), Value::kw(reason)),
    ]))
}

/// Decrypt a one-shot token and apply `app.tokens/verify`'s expiry rule.
///
/// The issuer is not checked here; the caller knows which flow it expects and
/// calls [`require_issuer`] next.
///
/// # Errors
///
/// [`params_validation`] for an overlong token, [`invalid_token`] for a
/// token that does not decrypt to a claims map, and
/// [`invalid_token_with_reason`] once `exp` is in the past.
pub(crate) fn read_one_shot_claims(
    token: &session::Token,
    raw: &str,
    now_ms: i64,
) -> Result<transit::Map, Cause> {
    if raw.chars().count() > MAX_ONE_SHOT_TOKEN_LENGTH {
        return Err(params_validation());
    }
    let value = token.decode_claims(raw).map_err(|_| invalid_token())?;
    let Value::Map(claims) = value else {
        return Err(invalid_token());
    };
    match claims.get_kw("exp") {
        Some(Value::Instant(exp)) if *exp < now_ms => {
            Err(invalid_token_with_reason("token-expired"))
        }
        Some(Value::Instant(_)) | None => Ok(claims),
        // A present but mistyped instant is a shape error; fail closed.
        Some(_) => Err(invalid_token()),
    }
}

/// Check the keyword `:iss` of a decoded one-shot token.
///
/// # Errors
///
/// [`invalid_token_with_reason`] with `invalid-issuer`.
pub(crate) fn require_issuer(claims: &transit::Map, expected: &str) -> Result<(), Cause> {
    match claims.get_kw("iss").and_then(Value::as_keyword) {
        Some(name) if name == expected => Ok(()),
        _ => Err(invalid_token_with_reason("invalid-issuer")),
    }
}

/// The `password-changed` mail both the reset flow and the settings page
/// queue.
pub(crate) fn password_changed_mail(public_uri: &str, email: &str, name: &str) -> Value {
    let rendered =
        mailer::render_password_changed(&mailer::PasswordChangedEmail { public_uri, name });
    Value::map([
        (Value::kw("id"), Value::str("password-changed")),
        (Value::kw("to"), Value::str(email)),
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
