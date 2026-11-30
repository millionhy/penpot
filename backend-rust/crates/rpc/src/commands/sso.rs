//! Public SSO lookup used by the login page (M55).
//!
//! Ports `app.rpc.commands.auth/get-sso-provider`: the domain after the
//! last `@` selects one `sso_provider` row and the reply carries only its id.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use super::params_validation;
use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

/// The `sso_provider` lookup of `app.rpc.commands.auth`.
#[async_trait]
pub trait SsoStore: Send + Sync {
    /// Provider id configured for one email domain.
    async fn provider_for_domain(&self, domain: &str) -> Result<Option<Uuid>, Cause>;
}

/// Registers the public `get-sso-provider` probe.
pub struct SsoCommands {
    pub store: Arc<dyn SsoStore>,
}

impl SsoCommands {
    #[must_use]
    pub fn new(store: Arc<dyn SsoStore>) -> Self {
        Self { store }
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        registry.register(
            Command::new("get-sso-provider", move |ctx| {
                get_sso_provider(Arc::clone(&store), ctx)
            })
            .public()
            .params(ParamSchema::new([ParamSpec::required(
                "email",
                ParamKind::Email,
            )])),
        );
    }
}

fn get_sso_provider(store: Arc<dyn SsoStore>, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let email = ctx
            .param("email")
            .and_then(Value::as_str)
            .ok_or_else(params_validation)?;
        let Some(domain) = email_domain(email) else {
            return Ok(CommandResult::empty());
        };
        let Some(id) = store.provider_for_domain(&domain).await? else {
            return Ok(CommandResult::empty());
        };
        Ok(CommandResult::ok(Value::map([(
            Value::kw("id"),
            Value::Uuid(id),
        )])))
    })
}

/// `extract-domain`: text after the last `@`, trimmed and lowercased.
fn email_domain(email: &str) -> Option<String> {
    let at = email.rfind('@')?;
    let domain = email.get(at + 1..)?.trim().to_lowercase();
    (!domain.is_empty()).then_some(domain)
}

#[cfg(test)]
mod tests {
    use super::email_domain;

    #[test]
    fn extracts_the_last_at_domain() {
        assert_eq!(
            email_domain("first@second@Example.COM"),
            Some("example.com".to_owned())
        );
    }

    #[test]
    fn rejects_a_missing_or_empty_domain() {
        assert_eq!(email_domain("no-at"), None);
        assert_eq!(email_domain("user@  "), None);
    }
}
