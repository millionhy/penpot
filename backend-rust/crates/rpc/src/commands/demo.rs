//! `create-demo-profile` (M108).
//!
//! Ports `app.rpc.commands.demo`. The profile, its default team and `Drafts`
//! project, and the queued `demo-purge` task are written in one transaction.
//!
//! Clojure hashes the throwaway password with the weak `pbkdf2+sha256`
//! scheme; this port uses the default argon2id hasher so the same row also
//! verifies through the Rust login path. The `demo-users` flag still gates
//! the whole command.

use std::sync::Arc;

use async_trait::async_trait;
use base64::{engine::general_purpose::URL_SAFE, Engine as _};
use errors::Cause;
use transit::Value;
use uuid::Uuid;

use crate::auth::Clock;
use crate::params::{ParamKind, ParamSchema, ParamSpec};
use crate::registry::{Command, HandlerFuture, Registry};
use crate::response::CommandResult;

use super::{cause, params_validation};

/// `min-expires-in` of `app.rpc.commands.demo`: five minutes.
pub const MIN_EXPIRES_IN_MS: i64 = 5 * 60 * 1000;

/// One new demo `profile` row plus the default relations.
#[derive(Debug, Clone, PartialEq)]
pub struct NewDemoProfile {
    pub id: Uuid,
    pub email: String,
    pub fullname: String,
    pub password_hash: String,
    pub props: Value,
    pub is_active: bool,
    pub is_demo: bool,
}

/// The writes of `create-demo-profile`.
#[async_trait]
pub trait DemoStore: Send + Sync {
    /// One transaction: insert the profile, create its default team and
    /// `Drafts` project, point the profile at them, and queue `demo-purge`.
    async fn create_demo_profile(
        &self,
        profile: NewDemoProfile,
        purge_delay_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause>;
}

/// The runtime knobs of `create-demo-profile`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DemoOptions {
    /// `demo-users` flag.
    pub enabled: bool,
    /// `cf/get-deletion-delay`, the cap of `expires-in`.
    pub deletion_delay_ms: i64,
    /// `cf/version`'s `:main`, stored as `release-notes-viewed`.
    pub version: String,
}

/// Renders the argon2id row for a throwaway password.
pub type DemoPasswordHasher = dyn Fn(&str) -> Result<String, String> + Send + Sync;

/// Registers `create-demo-profile`.
pub struct DemoCommands {
    store: Arc<dyn DemoStore>,
    options: DemoOptions,
    queue: String,
    clock: Clock,
    hasher: Arc<DemoPasswordHasher>,
}

impl DemoCommands {
    #[must_use]
    pub fn new(store: Arc<dyn DemoStore>, options: DemoOptions, queue: &str) -> Self {
        Self {
            store,
            options,
            queue: queue.to_owned(),
            clock: Arc::new(system_now_ms),
            hasher: Arc::new(|password| {
                password::derive(password).map_err(|error| error.to_string())
            }),
        }
    }

    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Replace the password hasher; the rpc tests use this to stay fast.
    #[must_use]
    pub fn with_hasher(mut self, hasher: Arc<DemoPasswordHasher>) -> Self {
        self.hasher = hasher;
        self
    }

    pub fn register(&self, registry: &mut Registry) {
        let store = Arc::clone(&self.store);
        let options = self.options.clone();
        let queue = self.queue.clone();
        let clock = Arc::clone(&self.clock);
        let hasher = Arc::clone(&self.hasher);
        registry.register(
            Command::new("create-demo-profile", move |ctx| {
                create_demo_profile(
                    Arc::clone(&store),
                    options.clone(),
                    queue.clone(),
                    Arc::clone(&clock),
                    Arc::clone(&hasher),
                    ctx,
                )
            })
            .public()
            .params(ParamSchema::new([
                ParamSpec::optional("skip-onboarding", ParamKind::Bool),
                ParamSpec::optional("expires-in", ParamKind::Any),
                ParamSpec::optional("renderer", ParamKind::Keyword),
            ])),
        );
    }
}

fn create_demo_profile(
    store: Arc<dyn DemoStore>,
    options: DemoOptions,
    queue: String,
    clock: Clock,
    hasher: Arc<DemoPasswordHasher>,
    ctx: crate::context::CommandContext,
) -> HandlerFuture {
    Box::pin(async move {
        if !options.enabled {
            return Err(cause(
                "validation",
                "demo-users-not-allowed",
                Some("Demo users are disabled by config."),
            ));
        }
        let delay = match expires_in(&ctx)? {
            None => options.deletion_delay_ms,
            Some(expires) if expires < MIN_EXPIRES_IN_MS => {
                return Err(cause(
                    "validation",
                    "invalid-expires-in",
                    Some("expires-in is below the 5 minutes minimum."),
                ));
            }
            Some(expires) if expires > options.deletion_delay_ms => {
                return Err(cause(
                    "validation",
                    "invalid-expires-in",
                    Some("expires-in exceeds the configured deletion delay."),
                ));
            }
            Some(expires) => expires,
        };
        let renderer = match ctx.param("renderer").and_then(Value::as_keyword) {
            None => None,
            Some(name @ ("svg" | "wasm")) => Some(name.to_owned()),
            Some(_) => return Err(params_validation()),
        };
        let skip_onboarding = matches!(ctx.param("skip-onboarding"), Some(Value::Bool(true)));

        let sem = Uuid::new_v4();
        let email = format!("demo-{sem}@demo.example.com");
        let fullname = format!("Demo User {sem}");
        let password = random_password();
        let password_hash =
            hasher(&password).map_err(|_| cause("internal", "password-hash-failed", None))?;
        let props = demo_props(&options.version, skip_onboarding, renderer.as_deref());

        store
            .create_demo_profile(
                NewDemoProfile {
                    id: Uuid::new_v4(),
                    email: email.clone(),
                    fullname,
                    password_hash,
                    props,
                    is_active: true,
                    is_demo: true,
                },
                delay,
                clock(),
                &queue,
            )
            .await?;

        Ok(CommandResult::ok(Value::map([
            (Value::kw("email"), Value::str(email)),
            (Value::kw("password"), Value::str(password)),
        ])))
    })
}

/// `(resolve-deletion-delay expires-in)`: `None` means the stored value was
/// omitted or nil.
fn expires_in(ctx: &crate::context::CommandContext) -> Result<Option<i64>, Cause> {
    match ctx.param("expires-in") {
        None | Some(Value::Nil) => Ok(None),
        Some(Value::Duration(milliseconds) | Value::Integer(milliseconds)) => {
            Ok(Some(*milliseconds))
        }
        Some(Value::Str(text)) => parse_duration_ms(text)
            .map(Some)
            .ok_or_else(params_validation),
        Some(_) => Err(params_validation()),
    }
}

/// `ct/duration`'s string form: `d`, `h`, `m`, `s` and `ms` segments, with
/// an optional leading minus.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "duration values stay far inside f64's exact integer range"
)]
pub fn parse_duration_ms(text: &str) -> Option<i64> {
    let text = text.trim();
    let (negative, mut rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    if rest.is_empty() {
        return None;
    }
    let mut total: i64 = 0;
    while !rest.is_empty() {
        let number_len = rest
            .find(|character: char| !(character.is_ascii_digit() || character == '.'))
            .unwrap_or(rest.len());
        if number_len == 0 {
            return None;
        }
        let number: f64 = rest[..number_len].parse().ok()?;
        rest = &rest[number_len..];
        let unit_len = rest
            .find(|character: char| character.is_ascii_digit() || character == '.')
            .unwrap_or(rest.len());
        if unit_len == 0 {
            return None;
        }
        let factor = match rest[..unit_len].to_ascii_lowercase().as_str() {
            "ms" => 1.0,
            "s" => 1_000.0,
            "m" => 60_000.0,
            "h" => 3_600_000.0,
            "d" => 86_400_000.0,
            _ => return None,
        };
        rest = &rest[unit_len..];
        let milliseconds = number * factor;
        if !milliseconds.is_finite() || milliseconds.abs() > i64::MAX as f64 {
            return None;
        }
        total = total.checked_add(milliseconds.round() as i64)?;
    }
    Some(if negative { -total } else { total })
}

/// `create-profile` defaults, then the two optional overrides.
fn demo_props(version: &str, skip_onboarding: bool, renderer: Option<&str>) -> Value {
    let mut map = transit::Map::new();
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
    if skip_onboarding {
        map.insert(Value::kw("onboarding-viewed"), Value::Bool(true));
    }
    if let Some(renderer) = renderer {
        map.insert(Value::kw("renderer"), Value::kw(renderer));
    }
    Value::Map(map)
}

/// `bn/random-bytes 16` through buddy's URL-safe base64 encoder.
fn random_password() -> String {
    URL_SAFE.encode(rand::random::<[u8; 16]>())
}

fn system_now_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::{demo_props, parse_duration_ms};
    use transit::Value;

    #[test]
    fn durations_parse_like_ct_duration() {
        assert_eq!(parse_duration_ms("5m"), Some(300_000));
        assert_eq!(parse_duration_ms("1h30m"), Some(5_400_000));
        assert_eq!(parse_duration_ms("30s"), Some(30_000));
        assert_eq!(parse_duration_ms("7d"), Some(604_800_000));
        assert_eq!(parse_duration_ms("500ms"), Some(500));
        assert_eq!(parse_duration_ms("-5m"), Some(-300_000));
        assert_eq!(parse_duration_ms("nope"), None);
        assert_eq!(parse_duration_ms("5"), None);
    }

    #[test]
    fn props_start_from_the_create_profile_defaults() {
        let props = demo_props("2.9.0", true, Some("wasm"));
        assert_eq!(
            props.get_kw("release-notes-viewed").and_then(Value::as_str),
            Some("2.9.0")
        );
        assert_eq!(props.get_kw("onboarding-viewed"), Some(&Value::Bool(true)));
        assert_eq!(
            props.get_kw("renderer").and_then(Value::as_keyword),
            Some("wasm")
        );
        assert_eq!(
            props.get_kw("nudge").and_then(|value| value.get_kw("big")),
            Some(&Value::Integer(10))
        );
    }
}
