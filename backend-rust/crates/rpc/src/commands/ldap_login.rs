//! `login-with-ldap`.
//!
//! The directory decides the credentials; the profile resolved from the
//! typed address only feeds the lockout counter. A first login creates the
//! profile through [`RegistrationStore::create_profile`] with
//! `auth_backend = "ldap"`, so the default team and `Drafts` project match
//! the regular registration flow.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use session::Token;
use transit::Value;
use uuid::Uuid;

use crate::context::CommandContext;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};

use super::auth::{
    cause_with_hint, clean_email, complete_login, lockout_failure, lockout_gate, string_param,
    wrong_credentials, LoginLockout, ProfileStore, SessionCreator,
};
use super::registration::{profile_props, NewProfile, RegistrationStore};
use session::CookiePolicy;

/// Directory verdict for one login attempt.
#[async_trait]
pub trait LdapProvider: Send + Sync {
    /// `Ok(None)` means the directory rejected the credentials.
    async fn authenticate(
        &self,
        email: &str,
        password: &str,
    ) -> Result<Option<LdapIdentity>, Cause>;
}

/// The identity the directory vouched for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LdapIdentity {
    pub fullname: String,
    pub email: String,
}

/// Adapter for the `ldap` crate client.
pub struct LdapClientProvider {
    client: ldap::LdapClient,
}

impl LdapClientProvider {
    #[must_use]
    pub fn new(client: ldap::LdapClient) -> Self {
        Self { client }
    }
}

#[async_trait]
impl LdapProvider for LdapClientProvider {
    async fn authenticate(
        &self,
        email: &str,
        password: &str,
    ) -> Result<Option<LdapIdentity>, Cause> {
        match self.client.authenticate(email, password).await {
            Ok(Some(user)) => Ok(Some(LdapIdentity {
                fullname: user.fullname,
                email: user.email,
            })),
            Ok(None) => Ok(None),
            // The directory answered, but without the attributes the login
            // needs. Clojure reports this as `wrong-ldap-response`.
            Err(ldap::LdapError::Protocol(hint)) => Err(crate::commands::cause(
                "restriction",
                "wrong-ldap-response",
                Some(&hint),
            )),
            Err(error) => Err(crate::commands::cause(
                "restriction",
                "unable-to-connect-to-ldap",
                Some(&error.to_string()),
            )),
        }
    }
}

/// Registers `login-with-ldap`.
pub struct LdapLoginCommands {
    pub profiles: Arc<dyn ProfileStore>,
    pub sessions: Arc<dyn SessionCreator>,
    pub token: Token,
    pub cookie: CookiePolicy,
    pub admins: BTreeSet<String>,
    pub lockout: Option<Arc<dyn LoginLockout>>,
    pub registration: Arc<dyn RegistrationStore>,
    pub provider: Option<Arc<dyn LdapProvider>>,
    pub queue: String,
    /// `release-notes-viewed` comes from `cf/version`'s `:main`.
    pub version: String,
}

impl LdapLoginCommands {
    pub fn register(&self, registry: &mut Registry) {
        let profiles = Arc::clone(&self.profiles);
        let sessions = Arc::clone(&self.sessions);
        let registration = Arc::clone(&self.registration);
        let provider = self.provider.clone();
        let token = self.token.clone();
        let cookie = self.cookie.clone();
        let admins = self.admins.clone();
        let lockout = self.lockout.clone();
        let queue = self.queue.clone();
        let version = self.version.clone();

        registry.register(
            Command::new("login-with-ldap", move |ctx| {
                login(
                    LoginState {
                        profiles: Arc::clone(&profiles),
                        sessions: Arc::clone(&sessions),
                        registration: Arc::clone(&registration),
                        provider: provider.clone(),
                        token: token.clone(),
                        cookie: cookie.clone(),
                        admins: admins.clone(),
                        lockout: lockout.clone(),
                        queue: queue.clone(),
                        version: version.clone(),
                    },
                    ctx,
                )
            })
            .public()
            .params(ParamSchema::new([
                ParamSpec::required("email", ParamKind::Email),
                ParamSpec::required("password", ParamKind::Str),
                ParamSpec::optional("invitation-token", ParamKind::Str),
            ])),
        );
    }
}

struct LoginState {
    profiles: Arc<dyn ProfileStore>,
    sessions: Arc<dyn SessionCreator>,
    registration: Arc<dyn RegistrationStore>,
    provider: Option<Arc<dyn LdapProvider>>,
    token: Token,
    cookie: CookiePolicy,
    admins: BTreeSet<String>,
    lockout: Option<Arc<dyn LoginLockout>>,
    queue: String,
    version: String,
}

fn login(state: LoginState, ctx: CommandContext) -> HandlerFuture {
    Box::pin(async move {
        let Some(provider) = &state.provider else {
            return Err(cause_with_hint(
                "restriction",
                "ldap-not-initialized",
                "ldap auth provider is not initialized",
            ));
        };
        let typed_email = clean_email(&string_param(&ctx, "email")?);
        let password = string_param(&ctx, "password")?;

        let account = state.profiles.find_by_email(&typed_email).await?;
        if let Some(account) = &account {
            lockout_gate(state.lockout.as_ref(), account.id).await?;
        }

        let Some(identity) = provider.authenticate(&typed_email, &password).await? else {
            if let Some(account) = &account {
                lockout_failure(state.lockout.as_ref(), account.id).await?;
            }
            return Err(wrong_credentials());
        };

        let email = clean_email(&identity.email);
        let profile = if let Some(profile) = state.registration.profile_by_email(&email).await? {
            profile
        } else {
            let fullname = if identity.fullname.trim().is_empty() {
                email.split('@').next().unwrap_or_default().to_owned()
            } else {
                identity.fullname.clone()
            };
            state
                .registration
                .create_profile(
                    NewProfile {
                        id: Uuid::new_v4(),
                        email,
                        fullname,
                        password_hash: super::auth::NO_PASSWORD.to_owned(),
                        props: profile_props(&Value::map([]), &state.version),
                        is_active: true,
                        backend: "ldap".to_owned(),
                    },
                    None,
                    None,
                    &state.queue,
                    session::now_ms(),
                )
                .await?
        };

        if profile.is_blocked {
            return Err(cause_with_hint(
                "restriction",
                "profile-blocked",
                "profile is marked as blocked",
            ));
        }
        if let Some(lockout) = &state.lockout {
            lockout.clear(profile.id).await;
        }
        complete_login(
            &state.token,
            &state.cookie,
            state.sessions.as_ref(),
            &state.admins,
            &profile,
            &ctx,
        )
        .await
    })
}

/// Test helper: the profile fields a fake provider answers.
#[must_use]
pub fn identity(fullname: &str, email: &str) -> LdapIdentity {
    LdapIdentity {
        fullname: fullname.to_owned(),
        email: email.to_owned(),
    }
}
