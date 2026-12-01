//! The transactional email templates, rendered without Selmer.
//!
//! `app.util.template` renders `backend/resources/app/email/` with Selmer.
//! Porting Selmer is out of scope, so this module covers the subset the
//! invitation mail uses and nothing more:
//!
//! * `{{ path }}` and `{{ path|abbreviate:N }}`;
//! * `{% if path %} ... {% else %} ... {% endif %}`, without nesting limits;
//! * `{% include "path" %}`, resolved against the files embedded below.
//! * `{{ path|empty? }}` in a condition;
//! * one `{% for org in organizations %}` block, expanded by the renewal
//!   renderer before the usual pass.
//!
//! The templates are embedded at compile time, so a template edit without a
//! rebuild is not possible, and a construct outside the subset stays visible
//! in the output and fails the golden tests instead of disappearing.
//!
//! HTML values are escaped; text and subject values are not. Selmer escapes
//! variables in HTML templates by default, and this module keeps that rule.

use std::collections::BTreeMap;

const INVITE_SUBJECT: &str =
    include_str!("../../../../backend/resources/app/email/invite-to-team/en.subj");
const INVITE_TEXT: &str =
    include_str!("../../../../backend/resources/app/email/invite-to-team/en.txt");
const INVITE_HTML: &str =
    include_str!("../../../../backend/resources/app/email/invite-to-team/en.html");
const INVITE_ORGANIZATION_SUBJECT: &str =
    include_str!("../../../../backend/resources/app/email/invite-to-organization/en.subj");
const INVITE_ORGANIZATION_TEXT: &str =
    include_str!("../../../../backend/resources/app/email/invite-to-organization/en.txt");
const INVITE_ORGANIZATION_HTML: &str =
    include_str!("../../../../backend/resources/app/email/invite-to-organization/en.html");
const ORGANIZATION_SETUP_SSO_SUBJECT: &str =
    include_str!("../../../../backend/resources/app/email/organization-setup-sso/en.subj");
const ORGANIZATION_SETUP_SSO_TEXT: &str =
    include_str!("../../../../backend/resources/app/email/organization-setup-sso/en.txt");
const ORGANIZATION_SETUP_SSO_HTML: &str =
    include_str!("../../../../backend/resources/app/email/organization-setup-sso/en.html");
const RENEWAL_SUBJECT: &str =
    include_str!("../../../../backend/resources/app/email/renewal-notice/en.subj");
const RENEWAL_TEXT: &str =
    include_str!("../../../../backend/resources/app/email/renewal-notice/en.txt");
const RENEWAL_HTML: &str =
    include_str!("../../../../backend/resources/app/email/renewal-notice/en.html");
const REGISTER_SUBJECT: &str =
    include_str!("../../../../backend/resources/app/email/register/en.subj");
const REGISTER_TEXT: &str = include_str!("../../../../backend/resources/app/email/register/en.txt");
const REGISTER_HTML: &str =
    include_str!("../../../../backend/resources/app/email/register/en.html");
const PASSWORD_RECOVERY_SUBJECT: &str =
    include_str!("../../../../backend/resources/app/email/password-recovery/en.subj");
const PASSWORD_RECOVERY_TEXT: &str =
    include_str!("../../../../backend/resources/app/email/password-recovery/en.txt");
const PASSWORD_RECOVERY_HTML: &str =
    include_str!("../../../../backend/resources/app/email/password-recovery/en.html");
const PASSWORD_CHANGED_SUBJECT: &str =
    include_str!("../../../../backend/resources/app/email/password-changed/en.subj");
const PASSWORD_CHANGED_TEXT: &str =
    include_str!("../../../../backend/resources/app/email/password-changed/en.txt");
const PASSWORD_CHANGED_HTML: &str =
    include_str!("../../../../backend/resources/app/email/password-changed/en.html");
const CHANGE_EMAIL_SUBJECT: &str =
    include_str!("../../../../backend/resources/app/email/change-email/en.subj");
const CHANGE_EMAIL_TEXT: &str =
    include_str!("../../../../backend/resources/app/email/change-email/en.txt");
const CHANGE_EMAIL_HTML: &str =
    include_str!("../../../../backend/resources/app/email/change-email/en.html");
const FEEDBACK_SUBJECT: &str =
    include_str!("../../../../backend/resources/app/email/feedback/en.subj");
const FEEDBACK_TEXT: &str = include_str!("../../../../backend/resources/app/email/feedback/en.txt");
const FEEDBACK_HTML: &str =
    include_str!("../../../../backend/resources/app/email/feedback/en.html");
const FOOTER_HTML: &str =
    include_str!("../../../../backend/resources/app/email/includes/footer.html");
const REQUEST_TEAM_SUBJECT: &str =
    include_str!("../../../../backend/resources/app/email/request-team-access/en.subj");
const REQUEST_TEAM_TEXT: &str =
    include_str!("../../../../backend/resources/app/email/request-team-access/en.txt");
const REQUEST_TEAM_HTML: &str =
    include_str!("../../../../backend/resources/app/email/request-team-access/en.html");
const REQUEST_FILE_SUBJECT: &str =
    include_str!("../../../../backend/resources/app/email/request-file-access/en.subj");
const REQUEST_FILE_TEXT: &str =
    include_str!("../../../../backend/resources/app/email/request-file-access/en.txt");
const REQUEST_FILE_HTML: &str =
    include_str!("../../../../backend/resources/app/email/request-file-access/en.html");
const REQUEST_FILE_YP_SUBJECT: &str =
    include_str!("../../../../backend/resources/app/email/request-file-access-yourpenpot/en.subj");
const REQUEST_FILE_YP_TEXT: &str =
    include_str!("../../../../backend/resources/app/email/request-file-access-yourpenpot/en.txt");
const REQUEST_FILE_YP_HTML: &str =
    include_str!("../../../../backend/resources/app/email/request-file-access-yourpenpot/en.html");
const REQUEST_FILE_YP_VIEW_SUBJECT: &str = include_str!(
    "../../../../backend/resources/app/email/request-file-access-yourpenpot-view/en.subj"
);
const REQUEST_FILE_YP_VIEW_TEXT: &str = include_str!(
    "../../../../backend/resources/app/email/request-file-access-yourpenpot-view/en.txt"
);
const REQUEST_FILE_YP_VIEW_HTML: &str = include_str!(
    "../../../../backend/resources/app/email/request-file-access-yourpenpot-view/en.html"
);

/// One rendered email: the three template files of `app.email`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedEmail {
    pub subject: String,
    pub text: String,
    pub html: String,
}

/// Values of the `invite-to-team` factory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InviteTeamEmail<'a> {
    pub public_uri: &'a str,
    pub invited_by: &'a str,
    pub team: &'a str,
    pub token: &'a str,
}

/// Values of the `invite-to-organization` factory. The template reads the
/// organization through `organization.*`, so the fields arrive flattened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InviteOrganizationEmail<'a> {
    pub public_uri: &'a str,
    pub invited_by: &'a str,
    pub user_name: Option<&'a str>,
    pub organization_name: &'a str,
    pub organization_initials: &'a str,
    pub organization_logo: Option<&'a str>,
    pub organization_avatar_bg_url: Option<&'a str>,
    pub organization_sso_active: bool,
    pub token: &'a str,
}

/// Values of the `renewal-notice` factory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenewalNoticeEmail<'a> {
    pub public_uri: &'a str,
    pub user_name: &'a str,
    pub renewal_date: &'a str,
    pub estimated_amount: &'a str,
    pub organizations: &'a [String],
}

/// Values of the `organization-setup-sso` factory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrganizationSetupSsoEmail<'a> {
    pub public_uri: &'a str,
    pub organization_name: &'a str,
}

/// Values of the `register` factory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisterEmail<'a> {
    pub public_uri: &'a str,
    pub name: &'a str,
    pub token: &'a str,
}

/// Values of the `password-recovery` factory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasswordRecoveryEmail<'a> {
    pub public_uri: &'a str,
    pub name: &'a str,
    pub token: &'a str,
}

/// Values of the `password-changed` factory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasswordChangedEmail<'a> {
    pub public_uri: &'a str,
    pub name: &'a str,
}

/// Values of the `change-email` factory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeEmailEmail<'a> {
    pub public_uri: &'a str,
    pub name: &'a str,
    pub pending_email: &'a str,
    pub token: &'a str,
}

/// Values of the `user-feedback` factory. The template reads the profile
/// through `profile.*`, so the renderer gets the fields already flattened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedbackEmail<'a> {
    pub profile_id: &'a str,
    pub profile_fullname: &'a str,
    pub profile_email: &'a str,
    pub subject: &'a str,
    pub feedback_type: &'a str,
    pub content: &'a str,
    pub error_href: Option<&'a str>,
}

/// Render `app/email/invite-to-team` for a plain team invitation.
#[must_use]
pub fn render_invite_to_team(email: &InviteTeamEmail<'_>) -> RenderedEmail {
    let values = BTreeMap::from([
        ("public-uri", email.public_uri),
        ("invited-by", email.invited_by),
        ("team", email.team),
        ("token", email.token),
    ]);
    RenderedEmail {
        subject: render_template(INVITE_SUBJECT, &values, false),
        text: render_template(INVITE_TEXT, &values, false),
        html: render_template(&expand_includes(INVITE_HTML), &values, true),
    }
}

/// Render `app/email/invite-to-organization` for an organization invitation.
#[must_use]
pub fn render_invite_to_organization(email: &InviteOrganizationEmail<'_>) -> RenderedEmail {
    let sso = if email.organization_sso_active {
        "true"
    } else {
        ""
    };
    let values = BTreeMap::from([
        ("public-uri", email.public_uri),
        ("invited-by", email.invited_by),
        ("user-name", email.user_name.unwrap_or_default()),
        ("organization.name", email.organization_name),
        ("organization.initials", email.organization_initials),
        (
            "organization.logo",
            email.organization_logo.unwrap_or_default(),
        ),
        (
            "organization.avatar-bg-url",
            email.organization_avatar_bg_url.unwrap_or_default(),
        ),
        ("organization.sso-active", sso),
        ("token", email.token),
    ]);
    RenderedEmail {
        subject: render_template(INVITE_ORGANIZATION_SUBJECT, &values, false),
        text: render_template(INVITE_ORGANIZATION_TEXT, &values, false),
        html: render_template(&expand_includes(INVITE_ORGANIZATION_HTML), &values, true),
    }
}

/// Render `app/email/organization-setup-sso` for organization members and
/// pending invitees when an administrator enables SSO.
#[must_use]
pub fn render_organization_setup_sso(email: &OrganizationSetupSsoEmail<'_>) -> RenderedEmail {
    let values = BTreeMap::from([
        ("public-uri", email.public_uri),
        ("organization-name", email.organization_name),
    ]);
    RenderedEmail {
        subject: render_template(ORGANIZATION_SETUP_SSO_SUBJECT, &values, false),
        text: render_template(ORGANIZATION_SETUP_SSO_TEXT, &values, false),
        html: render_template(&expand_includes(ORGANIZATION_SETUP_SSO_HTML), &values, true),
    }
}

/// Render `app/email/renewal-notice`, the Enterprise subscription renewal
/// notice. The template's `{% for org in organizations %}` block is expanded
/// before the usual pass, and the `organizations` value only feeds the
/// `|empty?` check.
#[must_use]
pub fn render_renewal_notice(email: &RenewalNoticeEmail<'_>) -> RenderedEmail {
    // The template only feeds this value to `|empty?`, so any non-empty
    // marker works.
    let organizations = if email.organizations.is_empty() {
        ""
    } else {
        "filled"
    };
    let values = BTreeMap::from([
        ("public-uri", email.public_uri),
        ("user-name", email.user_name),
        ("renewal-date", email.renewal_date),
        ("estimated-amount", email.estimated_amount),
        ("organizations", organizations),
    ]);
    RenderedEmail {
        subject: render_template(RENEWAL_SUBJECT, &values, false),
        text: render_template(
            &expand_organization_rows(RENEWAL_TEXT, email.organizations, false),
            &values,
            false,
        ),
        html: render_template(
            &expand_organization_rows(&expand_includes(RENEWAL_HTML), email.organizations, true),
            &values,
            true,
        ),
    }
}

/// Which `app.email` factory `create-team-access-request` picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestAccessKind {
    Team,
    File,
    FileYourPenpot,
    FileYourPenpotView,
}

/// Values of the four access-request factories. The team-only template
/// ignores the file fields, which stay empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestAccessEmail<'a> {
    pub public_uri: &'a str,
    pub requested_by: &'a str,
    pub requested_by_email: &'a str,
    pub team_name: &'a str,
    pub team_id: &'a str,
    pub file_name: &'a str,
    pub file_id: &'a str,
    pub page_id: &'a str,
}

/// Render one of the `request-team-access` / `request-file-access`
/// templates.
#[must_use]
pub fn render_request_access(
    kind: RequestAccessKind,
    email: &RequestAccessEmail<'_>,
) -> RenderedEmail {
    let values = BTreeMap::from([
        ("public-uri", email.public_uri),
        ("requested-by", email.requested_by),
        ("requested-by-email", email.requested_by_email),
        ("team-name", email.team_name),
        ("team-id", email.team_id),
        ("file-name", email.file_name),
        ("file-id", email.file_id),
        ("page-id", email.page_id),
    ]);
    let (subject, text, html) = match kind {
        RequestAccessKind::Team => (REQUEST_TEAM_SUBJECT, REQUEST_TEAM_TEXT, REQUEST_TEAM_HTML),
        RequestAccessKind::File => (REQUEST_FILE_SUBJECT, REQUEST_FILE_TEXT, REQUEST_FILE_HTML),
        RequestAccessKind::FileYourPenpot => (
            REQUEST_FILE_YP_SUBJECT,
            REQUEST_FILE_YP_TEXT,
            REQUEST_FILE_YP_HTML,
        ),
        RequestAccessKind::FileYourPenpotView => (
            REQUEST_FILE_YP_VIEW_SUBJECT,
            REQUEST_FILE_YP_VIEW_TEXT,
            REQUEST_FILE_YP_VIEW_HTML,
        ),
    };
    RenderedEmail {
        subject: render_template(subject, &values, false),
        text: render_template(text, &values, false),
        html: render_template(&expand_includes(html), &values, true),
    }
}

/// Expand the one `{% for org in organizations %}` block of the renewal
/// template. A missing block stays untouched for the golden tests to catch.
fn expand_organization_rows(template: &str, organizations: &[String], escape: bool) -> String {
    const OPEN: &str = "{% for org in organizations %}";
    const CLOSE: &str = "{% endfor %}";
    let Some(start) = template.find(OPEN) else {
        return template.to_owned();
    };
    let body_start = start + OPEN.len();
    let Some(offset) = template[body_start..].find(CLOSE) else {
        return template.to_owned();
    };
    let body = &template[body_start..body_start + offset];
    let mut rows = String::new();
    for organization in organizations {
        let value = if escape {
            escape_html(organization)
        } else {
            organization.clone()
        };
        rows.push_str(&body.replace("{{ org.name }}", &value));
    }
    format!(
        "{}{}{}",
        &template[..start],
        rows,
        &template[body_start + offset + CLOSE.len()..]
    )
}

/// Render `app/email/register`, the address verification mail.
#[must_use]
pub fn render_register(email: &RegisterEmail<'_>) -> RenderedEmail {
    let values = BTreeMap::from([
        ("public-uri", email.public_uri),
        ("name", email.name),
        ("token", email.token),
    ]);
    RenderedEmail {
        subject: render_template(REGISTER_SUBJECT, &values, false),
        text: render_template(REGISTER_TEXT, &values, false),
        html: render_template(&expand_includes(REGISTER_HTML), &values, true),
    }
}

/// Render `app/email/password-recovery`, the reset-link mail.
#[must_use]
pub fn render_password_recovery(email: &PasswordRecoveryEmail<'_>) -> RenderedEmail {
    let values = BTreeMap::from([
        ("public-uri", email.public_uri),
        ("name", email.name),
        ("token", email.token),
    ]);
    RenderedEmail {
        subject: render_template(PASSWORD_RECOVERY_SUBJECT, &values, false),
        text: render_template(PASSWORD_RECOVERY_TEXT, &values, false),
        html: render_template(&expand_includes(PASSWORD_RECOVERY_HTML), &values, true),
    }
}

/// Render `app/email/password-changed`, the confirmation after a reset or a
/// settings change.
#[must_use]
pub fn render_password_changed(email: &PasswordChangedEmail<'_>) -> RenderedEmail {
    let values = BTreeMap::from([("public-uri", email.public_uri), ("name", email.name)]);
    RenderedEmail {
        subject: render_template(PASSWORD_CHANGED_SUBJECT, &values, false),
        text: render_template(PASSWORD_CHANGED_TEXT, &values, false),
        html: render_template(&expand_includes(PASSWORD_CHANGED_HTML), &values, true),
    }
}

/// Render `app/email/change-email`, the address-confirmation mail.
#[must_use]
pub fn render_change_email(email: &ChangeEmailEmail<'_>) -> RenderedEmail {
    let values = BTreeMap::from([
        ("public-uri", email.public_uri),
        ("name", email.name),
        ("pending-email", email.pending_email),
        ("token", email.token),
    ]);
    RenderedEmail {
        subject: render_template(CHANGE_EMAIL_SUBJECT, &values, false),
        text: render_template(CHANGE_EMAIL_TEXT, &values, false),
        html: render_template(&expand_includes(CHANGE_EMAIL_HTML), &values, true),
    }
}

/// Render `app/email/feedback`, the message the feedback form mails to the
/// operators. `linebreaks-br` has no filter here, so the HTML body keeps the
/// raw newlines of the message.
#[must_use]
pub fn render_feedback(email: &FeedbackEmail<'_>) -> RenderedEmail {
    let values = BTreeMap::from([
        ("profile.fullname", email.profile_fullname),
        ("profile.email", email.profile_email),
        ("profile.id", email.profile_id),
        ("feedback-subject", email.subject),
        ("feedback-type", email.feedback_type),
        ("feedback-content", email.content),
        ("feedback-error-href", email.error_href.unwrap_or("")),
    ]);
    RenderedEmail {
        subject: render_template(FEEDBACK_SUBJECT, &values, false),
        text: render_template(FEEDBACK_TEXT, &values, false),
        html: render_template(&expand_includes(FEEDBACK_HTML), &values, true),
    }
}

/// Replace the `include` tags with the embedded template they name.
fn expand_includes(template: &str) -> String {
    template.replace(
        "{% include \"app/email/includes/footer.html\" %}",
        FOOTER_HTML,
    )
}

fn render_template(template: &str, values: &BTreeMap<&str, &str>, escape: bool) -> String {
    let mut out = String::with_capacity(template.len());
    let mut emitting = Vec::new();
    let mut rest = template;

    while let Some(index) = rest.find('{') {
        let (text, tail) = rest.split_at(index);
        if emitting.iter().all(|value| *value) {
            out.push_str(text);
        }
        if tail.starts_with("{{") {
            let Some(end) = tail.find("}}") else {
                out.push_str(tail);
                return out;
            };
            if emitting.iter().all(|value| *value) {
                let expression = &tail[2..end];
                let value = evaluate(expression, values);
                if escape {
                    out.push_str(&escape_html(&value));
                } else {
                    out.push_str(&value);
                }
            }
            rest = &tail[end + 2..];
        } else if tail.starts_with("{%") {
            let Some(end) = tail.find("%}") else {
                out.push_str(tail);
                return out;
            };
            let tag = tail[2..end].trim();
            if let Some(path) = tag.strip_prefix("if") {
                // The template wraps one `if` tag across two lines.
                let path = path.trim_start();
                let condition = !evaluate(path, values).is_empty();
                emitting.push(condition);
            } else if tag == "else" {
                if let Some(last) = emitting.last_mut() {
                    *last = !*last;
                }
            } else if tag.starts_with("endif") {
                emitting.pop();
            } else if tag.starts_with("include") {
                // Unresolved includes stay visible instead of being dropped.
                if emitting.iter().all(|value| *value) {
                    out.push_str(&tail[..end + 2]);
                }
            }
            rest = &tail[end + 2..];
        } else {
            out.push('{');
            rest = &tail[1..];
        }
    }
    if emitting.iter().all(|value| *value) {
        out.push_str(rest);
    }
    out
}

/// `{{ path }}` or `{{ path|abbreviate:N }}`.
fn evaluate(expression: &str, values: &BTreeMap<&str, &str>) -> String {
    let mut parts = expression.split('|');
    let path = parts.next().unwrap_or_default().trim();
    let mut value = values.get(path).copied().unwrap_or_default().to_owned();
    for filter in parts {
        let filter = filter.trim();
        if let Some(limit) = filter.strip_prefix("abbreviate:") {
            if let Ok(limit) = limit.trim().parse::<usize>() {
                value = abbreviate(&value, limit);
            }
        } else if filter == "empty?" {
            value = if value.is_empty() {
                "true".to_owned()
            } else {
                String::new()
            };
        } else if filter == "urlescape" {
            value = urlescape(&value);
        }
    }
    value
}

/// Selmer's `urlescape`: percent-encode everything but the RFC 3986
/// unreserved characters.
fn urlescape(value: &str) -> String {
    use std::fmt::Write;

    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(*byte));
        } else {
            write!(out, "%{byte:02X}").expect("write to string");
        }
    }
    out
}

/// `cuerdas.core/abbreviate`: keep at most `limit` characters and use a
/// three-dot ellipsis when the value does not fit.
fn abbreviate(value: &str, limit: usize) -> String {
    let length = value.chars().count();
    if length <= limit {
        return value.to_owned();
    }
    if limit <= 3 {
        return value.chars().take(limit).collect();
    }
    let mut out: String = value.chars().take(limit - 3).collect();
    out.push_str("...");
    out
}

fn escape_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invite() -> InviteTeamEmail<'static> {
        InviteTeamEmail {
            public_uri: "https://penpot.example",
            invited_by: "Ana Perez",
            team: "Design",
            token: "jwe-token",
        }
    }

    #[test]
    fn subject_names_the_inviter_and_the_team() {
        let email = render_invite_to_team(&invite());
        assert_eq!(
            email.subject.trim(),
            "Ana Perez has invited you to join the team \u{201c}Design\u{201d}"
        );
    }

    #[test]
    fn text_carries_the_accept_link() {
        let email = render_invite_to_team(&invite());
        assert!(email
            .text
            .contains("https://penpot.example/?screen=auth-verify-token&token=jwe-token"));
        assert!(email
            .text
            .contains("Ana Perez has invited you to join the team"));
        assert!(!email.text.contains("{{"));
        assert!(!email.text.contains("organization"));
    }

    #[test]
    fn html_keeps_the_footer_and_drops_the_organization_blocks() {
        let email = render_invite_to_team(&invite());
        assert!(email.html.contains("logo-penpot.svg"));
        assert!(email.html.contains("Penpot | Made with"));
        assert!(email
            .html
            .contains("href=\"https://penpot.example/?screen=auth-verify-token&token=jwe-token\""));
        assert!(!email.html.contains("organization"));
        assert!(!email.html.contains("{%"));
        assert!(!email.html.contains("{{"));
    }

    #[test]
    fn variables_in_html_are_escaped() {
        let email = render_invite_to_team(&InviteTeamEmail {
            invited_by: "<b>Ana</b>",
            ..invite()
        });
        assert!(email.html.contains("&lt;b&gt;Ana&lt;/b&gt;"));
        assert!(!email.html.contains("<b>Ana</b>"));
        assert!(email.subject.contains("<b>Ana</b>"));
    }

    #[test]
    fn abbreviate_keeps_short_values() {
        assert_eq!(abbreviate("Design", 25), "Design");
        assert_eq!(abbreviate("abcdefgh", 5), "ab...");
        assert_eq!(abbreviate("abcdefgh", 3), "abc");
    }

    #[test]
    fn urlescape_escapes_the_email_at_sign() {
        assert_eq!(
            urlescape("user.name+a@example.com"),
            "user.name%2Ba%40example.com"
        );
    }

    #[test]
    fn request_team_access_escapes_the_invite_email() {
        let email = render_request_access(
            RequestAccessKind::Team,
            &RequestAccessEmail {
                public_uri: "http://penpot.example",
                requested_by: "Ana",
                requested_by_email: "ana@example.com",
                team_name: "Design",
                team_id: "team-id",
                file_name: "",
                file_id: "",
                page_id: "",
            },
        );
        assert_eq!(email.subject.trim(), "Request Access to “Design”");
        assert!(email.text.contains("&invite-email=ana%40example.com"));
        assert!(email.text.contains("&team-id=team-id"));
        assert!(!email.text.contains("file-id"));
    }

    #[test]
    fn request_file_access_yourpenpot_lists_the_file_link() {
        let email = render_request_access(
            RequestAccessKind::FileYourPenpot,
            &RequestAccessEmail {
                public_uri: "http://penpot.example",
                requested_by: "Ana",
                requested_by_email: "ana@example.com",
                team_name: "Personal",
                team_id: "team-id",
                file_name: "Landing",
                file_id: "file-id",
                page_id: "page-id",
            },
        );
        assert_eq!(email.subject.trim(), "Request Access to “Landing”");
        assert!(email.text.contains("Personal Projects"));
        assert!(email
            .text
            .contains("&file-id=file-id&page-id=page-id&section=interactions"));
    }

    fn organization_invite() -> InviteOrganizationEmail<'static> {
        InviteOrganizationEmail {
            public_uri: "https://penpot.example",
            invited_by: "Ana Perez",
            user_name: Some("Bea"),
            organization_name: "Acme",
            organization_initials: "A",
            organization_logo: None,
            organization_avatar_bg_url: Some("https://acme.example/avatar.svg"),
            organization_sso_active: false,
            token: "jwe-token",
        }
    }

    #[test]
    fn organization_subject_names_the_inviter_and_the_organization() {
        let email = render_invite_to_organization(&organization_invite());
        assert_eq!(
            email.subject.trim(),
            "Ana Perez has invited you to join the organization \u{201c}Acme\u{201d}"
        );
    }

    #[test]
    fn organization_text_carries_the_accept_link_and_greeting() {
        let email = render_invite_to_organization(&organization_invite());
        assert!(email
            .text
            .contains("https://penpot.example/?screen=auth-verify-token&token=jwe-token"));
        assert!(email
            .text
            .contains("Ana Perez has invited you to join the organization"));
        assert!(!email.text.contains("single sign-on"));
        assert!(!email.text.contains("{{"));
        assert!(!email.text.contains("{%"));
    }

    #[test]
    fn organization_html_uses_the_avatar_and_keeps_the_footer() {
        let email = render_invite_to_organization(&organization_invite());
        assert!(email.html.contains("Hi Bea,"));
        assert!(email.html.contains("https://acme.example/avatar.svg"));
        assert!(email.html.lines().any(|line| line.trim() == "A"));
        assert!(email.html.contains("Penpot | Made with"));
        assert!(!email.html.contains("single sign-on"));
        assert!(!email.html.contains("{%"));
        assert!(!email.html.contains("{{"));
    }

    #[test]
    fn organization_sso_adds_the_notice() {
        let email = render_invite_to_organization(&InviteOrganizationEmail {
            organization_logo: Some("https://acme.example/logo.png"),
            organization_sso_active: true,
            user_name: None,
            ..organization_invite()
        });
        assert!(email.text.contains("single sign-on (SSO)"));
        assert!(email.html.contains("single sign-on (SSO)"));
        assert!(email.html.contains("https://acme.example/logo.png"));
        assert!(email.html.contains("Hi,"));
        assert!(!email.html.contains("Hi ,"));
    }

    fn renewal() -> RenewalNoticeEmail<'static> {
        RenewalNoticeEmail {
            public_uri: "https://penpot.example",
            user_name: "Bea",
            renewal_date: "2026-12-31",
            estimated_amount: "$120.00",
            organizations: &[],
        }
    }

    #[test]
    fn renewal_subject_names_the_date() {
        let email = render_renewal_notice(&renewal());
        assert_eq!(
            email.subject.trim(),
            "Your Enterprise subscription renews on 2026-12-31"
        );
    }

    #[test]
    fn renewal_text_lists_the_organizations() {
        let names = vec!["Acme".to_owned(), "Globex".to_owned()];
        let email = render_renewal_notice(&RenewalNoticeEmail {
            organizations: &names,
            ..renewal()
        });
        assert!(email.text.contains("Hi Bea,"));
        assert!(email.text.contains("Estimated amount: $120.00"));
        assert!(email.text.contains("- Acme"));
        assert!(email.text.contains("- Globex"));
        assert!(!email.text.contains("No organizations yet."));
        assert!(!email.text.contains("{%"));
        assert!(!email.text.contains("{{"));
        assert!(email.html.contains("Penpot | Made with"));
        assert!(email.html.contains("https://penpot.example/admin-console/"));
        assert!(!email.html.contains("{%"));
        assert!(!email.html.contains("{{"));
    }

    #[test]
    fn renewal_without_organizations_says_so() {
        let email = render_renewal_notice(&renewal());
        assert!(email.text.contains("No organizations yet."));
        assert!(email.html.contains("No organizations yet."));
    }

    #[test]
    fn renewal_without_a_name_skips_the_greeting() {
        let email = render_renewal_notice(&RenewalNoticeEmail {
            user_name: "",
            ..renewal()
        });
        assert!(email.text.contains("Hi,"));
        assert!(email.html.contains("Hi,"));
        assert!(!email.text.contains("Hi ,"));
    }

    #[test]
    fn organization_setup_sso_names_the_organization() {
        let email = render_organization_setup_sso(&OrganizationSetupSsoEmail {
            public_uri: "https://penpot.example",
            organization_name: "Acme",
        });
        assert_eq!(
            email.subject.trim(),
            "\u{201c}Acme\u{201d} uses single sign-on"
        );
        assert!(email
            .text
            .contains("\"Acme\" has set up single sign-on (SSO)"));
        assert!(email.html.contains("Acme"));
        assert!(email.html.contains("Penpot | Made with"));
        assert!(!email.text.contains("{%"));
        assert!(!email.text.contains("{{"));
        assert!(!email.html.contains("{%"));
        assert!(!email.html.contains("{{"));
    }

    #[test]
    fn organization_setup_sso_escapes_html_and_abbreviates_the_subject() {
        let email = render_organization_setup_sso(&OrganizationSetupSsoEmail {
            public_uri: "https://penpot.example",
            organization_name: "<Acme>",
        });
        assert!(email
            .text
            .contains("\"<Acme>\" has set up single sign-on (SSO)"));
        assert!(email.html.contains("&lt;Acme&gt;"));
        assert!(!email.html.contains("<Acme>"));

        let long = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let email = render_organization_setup_sso(&OrganizationSetupSsoEmail {
            public_uri: "https://penpot.example",
            organization_name: long,
        });
        assert_eq!(
            email.subject.trim(),
            "\u{201c}ABCDEFGHIJKLMNOPQRSTUV...\u{201d} uses single sign-on"
        );
    }

    #[test]
    fn register_mail_carries_the_verification_link() {
        let email = render_register(&RegisterEmail {
            public_uri: "https://penpot.example",
            name: "Ana Perez",
            token: "jwe-token",
        });
        assert_eq!(email.subject.trim(), "Verify your Penpot account");
        assert!(email
            .text
            .contains("https://penpot.example/?screen=auth-verify-token&token=jwe-token"));
        assert!(email.text.contains("Hi Ana Perez,"));
        assert!(email
            .html
            .contains("href=\"https://penpot.example/?screen=auth-verify-token&token=jwe-token\""));
        assert!(email.html.contains("Penpot | Made with"));
        assert!(!email.html.contains("{%"));
        assert!(!email.html.contains("{{"));
    }

    #[test]
    fn register_values_are_escaped_in_html() {
        let email = render_register(&RegisterEmail {
            public_uri: "https://penpot.example",
            name: "<b>Ana</b>",
            token: "t",
        });
        assert_eq!(email.subject.trim(), "Verify your Penpot account");
        assert!(email.html.contains("&lt;b&gt;Ana&lt;/b&gt;"));
        assert!(!email.html.contains("<b>Ana</b>"));
    }

    #[test]
    fn recovery_mail_carries_the_reset_link() {
        let email = render_password_recovery(&PasswordRecoveryEmail {
            public_uri: "https://penpot.example",
            name: "Ana Perez",
            token: "jwe-token",
        });
        assert_eq!(email.subject.trim(), "Password reset");
        assert!(email
            .text
            .contains("https://penpot.example/?screen=auth-recovery&token=jwe-token"));
        assert!(email.text.contains("Hello Ana Perez!"));
        assert!(email
            .html
            .contains("href=\"https://penpot.example/?screen=auth-recovery&token=jwe-token\""));
        assert!(email.html.contains("Penpot | Made with"));
        assert!(!email.html.contains("{%"));
        assert!(!email.html.contains("{{"));
    }

    #[test]
    fn changed_mail_names_the_profile() {
        let email = render_password_changed(&PasswordChangedEmail {
            public_uri: "https://penpot.example",
            name: "Ana Perez",
        });
        assert_eq!(email.subject.trim(), "Password changed");
        assert!(email.text.contains("Hello Ana Perez!"));
        assert!(email.text.contains("Your password has been changed."));
        assert!(email.html.contains("Your password has been changed."));
        assert!(!email.html.contains("{%"));
        assert!(!email.html.contains("{{"));
    }

    #[test]
    fn change_email_mail_names_the_pending_address() {
        let email = render_change_email(&ChangeEmailEmail {
            public_uri: "https://penpot.example",
            name: "Ana Perez",
            pending_email: "new@example.com",
            token: "jwe-token",
        });
        assert_eq!(email.subject.trim(), "Email change");
        assert!(email.text.contains("Hello Ana Perez!"));
        assert!(email.text.contains("new@example.com"));
        assert!(email
            .text
            .contains("https://penpot.example/?screen=auth-verify-token&token=jwe-token"));
        assert!(email
            .html
            .contains("href=\"https://penpot.example/?screen=auth-verify-token&token=jwe-token\""));
        assert!(email.html.contains("new@example.com"));
        assert!(email.html.contains("Penpot | Made with"));
        assert!(!email.html.contains("{%"));
        assert!(!email.html.contains("{{"));
    }

    #[test]
    fn change_email_values_are_escaped_in_html() {
        let email = render_change_email(&ChangeEmailEmail {
            public_uri: "https://penpot.example",
            name: "<b>Ana</b>",
            pending_email: "<new@example.com>",
            token: "t",
        });
        assert!(email.html.contains("&lt;b&gt;Ana&lt;/b&gt;"));
        assert!(email.html.contains("&lt;new@example.com&gt;"));
        assert!(!email.html.contains("<b>Ana</b>"));
    }

    fn feedback() -> FeedbackEmail<'static> {
        FeedbackEmail {
            profile_id: "11111111-2222-3333-4444-555555555555",
            profile_fullname: "Ana Perez",
            profile_email: "ana@example.com",
            subject: "The canvas is blank",
            feedback_type: "bug",
            content: "Every page renders empty.",
            error_href: None,
        }
    }

    #[test]
    fn feedback_mail_carries_the_profile_and_the_message() {
        let email = render_feedback(&feedback());
        assert_eq!(
            email.subject.trim(),
            "[PENPOT FEEDBACK]: The canvas is blank"
        );
        assert!(email
            .text
            .contains("From: Ana Perez <ana@example.com> / 11111111"));
        assert!(email.text.contains("Type: bug"));
        assert!(email.text.contains("Every page renders empty."));
        assert!(
            !email.text.contains("HREF:"),
            "a missing error href drops the block"
        );
        assert!(email.html.contains("Ana Perez"));
        assert!(!email.html.contains("{%"));
        assert!(!email.html.contains("{{"));
    }

    #[test]
    fn feedback_mail_keeps_the_error_href_and_escapes_html() {
        let mut values = feedback();
        values.error_href = Some("https://penpot.example/#/dashboard?<x>");
        values.content = "<script>alert(1)</script>";
        let email = render_feedback(&values);
        assert!(email
            .text
            .contains("HREF: https://penpot.example/#/dashboard?<x>"));
        assert!(email.html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!email.html.contains("<script>"));
    }
}
