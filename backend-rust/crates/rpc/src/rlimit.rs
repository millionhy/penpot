//! `app.rpc.rlimit`: rate limits per RPC command.
//!
//! `backend/resources/rlimit.edn` maps one set of command names to a vector of
//! limits, plus a `:default` entry that catches everything else. Each limit is
//! `[:name :strategy "opts"]`:
//!
//! * `:window` uses `"<permits>/<unit>"`, with unit `w`, `d`, `h`, `m` or `s`;
//! * `:bucket` uses `"<capacity>/<rate>/<n><unit>"`, with unit `h`, `m` or `s`.
//!
//! This module ports the file format and the lookup. The counters live beside
//! [`LimitTable`] and run in the router stage.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

/// One rate-limit strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    /// A fixed window: `permits` requests per `window`.
    Window,
    /// A token bucket: `capacity` burst, `rate` tokens per `interval`.
    Bucket,
}

/// One parsed limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LimitSpec {
    Window {
        name: String,
        permits: u64,
        window: Duration,
    },
    Bucket {
        name: String,
        capacity: u64,
        rate: u64,
        interval: Duration,
    },
}

impl LimitSpec {
    /// The `:name` keyword without the colon.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Window { name, .. } | Self::Bucket { name, .. } => name,
        }
    }

    /// The strategy of this limit.
    #[must_use]
    pub fn strategy(&self) -> Strategy {
        match self {
            Self::Window { .. } => Strategy::Window,
            Self::Bucket { .. } => Strategy::Bucket,
        }
    }
}

/// Parsed `rlimit.edn`.
///
/// Command names drop the `main/` namespace, so `:main/get-file` is looked up
/// as `get-file`, the name the registry uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitTable {
    default: Vec<LimitSpec>,
    /// Command limits with the `:default` entry already merged in.
    by_command: BTreeMap<String, Vec<LimitSpec>>,
    /// Commands that have their own entry, before the default merge.
    own_count: usize,
    refresh: Duration,
}

impl Default for LimitTable {
    fn default() -> Self {
        Self {
            default: Vec::new(),
            by_command: BTreeMap::new(),
            own_count: 0,
            refresh: Duration::from_secs(5),
        }
    }
}

impl LimitTable {
    /// Parse the EDN subset used by `resources/rlimit.edn`.
    ///
    /// # Errors
    ///
    /// Returns a message when the map, a keyword, a string or a limit tuple is
    /// malformed, or when an entry has no limits.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parser = Parser::new(text);
        parser.skip_trivia();
        parser.skip_metadata();
        parser.skip_trivia();
        parser.expect(b'{')?;
        let mut table = Self::default();
        let mut own: BTreeMap<String, Vec<LimitSpec>> = BTreeMap::new();
        if let Some(refresh) = metadata_refresh(text) {
            table.refresh = refresh;
        }
        loop {
            parser.skip_trivia();
            if parser.consume(b'}') {
                break;
            }
            let key = if parser.consume(b'#') {
                parser.expect(b'{')?;
                let mut names = Vec::new();
                loop {
                    parser.skip_trivia();
                    if parser.consume(b'}') {
                        break;
                    }
                    names.push(parser.keyword()?);
                }
                if names.is_empty() {
                    return Err("an empty command set has no meaning".to_owned());
                }
                Key::Set(names)
            } else {
                Key::Default(parser.keyword()?)
            };
            parser.skip_trivia();
            let limits = parser.limit_vector()?;
            if limits.is_empty() {
                return Err("an entry without limits has no meaning".to_owned());
            }
            match key {
                Key::Default(name) if name == "default" => table.default = limits,
                Key::Default(name) => return Err(format!("unknown entry :{name}")),
                Key::Set(names) => {
                    for name in names {
                        own.insert(normalize_command(&name), limits.clone());
                    }
                }
            }
        }
        parser.skip_trivia();
        if parser.pos != parser.text.len() {
            return Err("trailing data after the limit map".to_owned());
        }
        table.own_count = own.len();
        for (command, limits) in own {
            table
                .by_command
                .insert(command, merge_limits(&limits, &table.default));
        }
        Ok(table)
    }

    /// Parse a file on disk.
    ///
    /// # Errors
    ///
    /// Returns the I/O or parse error.
    pub fn from_file(path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
        Self::parse(&text)
    }

    /// The limits of `command`.
    ///
    /// A command entry is merged with `:default` and deduplicated by limit
    /// name; the command's own limit wins on a clash. Commands without an
    /// entry use `:default` alone.
    #[must_use]
    pub fn limits_for(&self, command: &str) -> &[LimitSpec] {
        self.by_command
            .get(command)
            .map_or(self.default.as_slice(), Vec::as_slice)
    }

    /// The `:default` limits.
    #[must_use]
    pub fn default_limits(&self) -> &[LimitSpec] {
        &self.default
    }

    /// `^{:refresh "5s"}`: how often the server rereads the file.
    #[must_use]
    pub fn refresh(&self) -> Duration {
        self.refresh
    }

    /// Number of commands with their own entry, before the default merge.
    #[must_use]
    pub fn len(&self) -> usize {
        self.own_count
    }

    /// Whether no command has its own entry.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_command.is_empty()
    }
}

enum Key {
    Default(String),
    Set(Vec<String>),
}

/// Outcome of one request against every limit of a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateCheck {
    /// The request may run.
    Allowed,
    /// The request must wait `retry_after` before it may run.
    Blocked { retry_after: Duration },
}

impl RateCheck {
    /// Whether the request may run.
    #[must_use]
    pub fn is_allowed(self) -> bool {
        matches!(self, Self::Allowed)
    }
}

/// One limit's state after a request, for the response headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitSample {
    pub name: String,
    pub strategy: Strategy,
    pub allowed: bool,
    pub remaining: u64,
    pub reset_epoch_secs: i64,
}

/// One rejected request, shaped like the `::rlimit/*` event Clojure sends to
/// the mattermost and database loggers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitEvent {
    pub id: Uuid,
    /// Command name, e.g. `get-file`.
    ///
    /// Clojure builds `::rlimit/method` from the rejected limit's `:name`
    /// command, which carries no module prefix.
    pub method: String,
    /// Profile id, client address, or the zero UUID.
    pub uid: String,
    pub tenant: String,
    /// Every limit that ran for the request, in config order.
    pub results: Vec<LimitSample>,
}

/// Sink for rejected requests.
///
/// The server persists them as `server_error_report` rows; tests use an
/// in-memory sink.
pub trait RateLimitReporter: Send + Sync {
    fn report(&self, event: RateLimitEvent);
}

/// What one backend evaluation produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendOutcome {
    pub check: RateCheck,
    pub samples: Vec<LimitSample>,
}

/// The limiter's answer, with the header values the router attaches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitOutcome {
    pub check: RateCheck,
    /// `x-rate-limit-remaining`, e.g. `get-file=42`.
    pub remaining: String,
    /// `x-rate-limit-reset`, epoch seconds per limit.
    pub reset: String,
}

impl RateLimitOutcome {
    /// `::http/headers` pairs, matching the Clojure query-string form.
    #[must_use]
    pub fn headers(&self) -> [(&'static str, &str); 2] {
        [
            ("x-rate-limit-remaining", &self.remaining),
            ("x-rate-limit-reset", &self.reset),
        ]
    }
}

/// `:rate-limit/:request-blocked`, hint `rate limit reached`.
///
/// The HTTP layer turns this into a 429 and copies `ttl` into `retry-after`.
#[must_use]
pub fn blocked_cause(retry_after: Duration) -> Cause {
    let ttl = retry_after.as_secs() + u64::from(retry_after.subsec_nanos() > 0);
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("rate-limit")),
        (Value::kw("code"), Value::kw("request-blocked")),
        (Value::kw("hint"), Value::str("rate limit reached")),
        (
            Value::kw("ttl"),
            Value::Integer(i64::try_from(ttl).unwrap_or(i64::MAX)),
        ),
    ]))
}

/// The parts of a request that make up a rate-limit key.
///
/// The Clojure reference uses
/// `penpot.rlimit.<tenant>.<strategy>.<name>.<module>.<command>.<subject>`.
pub struct RateLimitKey<'a> {
    pub tenant: &'a str,
    /// `main` or `management`.
    pub module: &'a str,
    /// Command name without the route prefix.
    pub command: &'a str,
    /// Profile id, client address, or the zero UUID.
    pub subject: &'a str,
}

/// A shared counter store.
///
/// `None` means the backend could not answer; the guard then fails open, as
/// the Clojure `process-request'` catch block does.
#[async_trait]
pub trait RateLimitBackend: Send + Sync {
    async fn check(
        &self,
        limits: &[LimitSpec],
        key: &RateLimitKey<'_>,
        now: SystemTime,
    ) -> Option<BackendOutcome>;
}

/// The bucket key shared with the Clojure backend.
#[must_use]
pub fn bucket_key(key: &RateLimitKey<'_>, name: &str) -> String {
    format!(
        "penpot.rlimit.{}.bucket.{}.{}.{}.{}",
        key.tenant, name, key.module, key.command, key.subject
    )
}

/// The window key shared with the Clojure backend.
///
/// The truncated instant uses `DateTimeFormatter/ISO_INSTANT` style output.
#[must_use]
pub fn window_key(key: &RateLimitKey<'_>, name: &str, window: Duration, now: SystemTime) -> String {
    let instant = truncated_epoch_millis(now, window) / 1000;
    let stamp = chrono::DateTime::<chrono::Utc>::from_timestamp(instant, 0)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ");
    format!(
        "penpot.rlimit.{}.window.{}.{}.{}.{}.{}",
        key.tenant, name, key.module, key.command, key.subject, stamp
    )
}

/// Truncate `now` to a calendar boundary of `window`.
///
/// Days and smaller units align to the epoch; weeks align to Monday, like
/// `Instant/truncatedTo ChronoUnit/WEEKS`.
#[must_use]
pub fn truncated_epoch_millis(now: SystemTime, window: Duration) -> i64 {
    let now_ms = system_millis(now);
    let window_ms = i64::try_from(window.as_millis()).unwrap_or(i64::MAX).max(1);
    if window_ms == 604_800_000 {
        // 1970-01-01 was a Thursday, three days after Monday.
        let days = now_ms.div_euclid(86_400_000);
        let monday_offset = (days + 3).rem_euclid(7);
        (days - monday_offset) * 86_400_000
    } else {
        now_ms.div_euclid(window_ms) * window_ms
    }
}

fn system_millis(now: SystemTime) -> i64 {
    i64::try_from(
        now.duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
    )
    .unwrap_or(i64::MAX)
}

/// One in-process counter.
enum Counter {
    Window { start: i64, count: u64 },
    Bucket { tokens: u64, last: SystemTime },
}

/// One counter plus the millisecond timestamp after which dropping it is
/// equivalent to keeping it: the fixed window has rolled over, or the bucket
/// has refilled to `capacity`.
struct Entry {
    counter: Counter,
    expires_at_ms: i64,
}

/// Process-local counters, used when no Redis is configured.
#[derive(Default)]
pub struct MemoryRateLimitBackend {
    states: Mutex<States>,
}

#[derive(Default)]
struct States {
    entries: BTreeMap<String, Entry>,
    last_sweep_ms: Option<i64>,
}

impl MemoryRateLimitBackend {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    fn cached(&self) -> usize {
        self.states
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entries
            .len()
    }
}

/// How often dead counters are reaped.
const SWEEP_INTERVAL_MS: i64 = 60_000;

#[async_trait]
impl RateLimitBackend for MemoryRateLimitBackend {
    async fn check(
        &self,
        limits: &[LimitSpec],
        key: &RateLimitKey<'_>,
        now: SystemTime,
    ) -> Option<BackendOutcome> {
        let now_ms = system_millis(now);
        let mut states = self
            .states
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if states
            .last_sweep_ms
            .is_none_or(|last| now_ms.saturating_sub(last) >= SWEEP_INTERVAL_MS)
        {
            states
                .entries
                .retain(|_, entry| entry.expires_at_ms > now_ms);
            states.last_sweep_ms = Some(now_ms);
        }
        let mut retry_after: Option<Duration> = None;
        let mut samples = Vec::with_capacity(limits.len());
        for limit in limits {
            let state_key = format!(
                "{}.{}.{}.{}.{}",
                key.tenant,
                key.module,
                key.command,
                limit.name(),
                key.subject
            );
            let (blocked, sample) = match limit {
                LimitSpec::Window {
                    name,
                    permits,
                    window,
                } => window_step(
                    &mut states.entries,
                    state_key,
                    name,
                    *permits,
                    *window,
                    now,
                    now_ms,
                ),
                LimitSpec::Bucket {
                    name,
                    capacity,
                    rate,
                    interval,
                } => bucket_step(
                    &mut states.entries,
                    state_key,
                    name,
                    *capacity,
                    *rate,
                    *interval,
                    now,
                    now_ms,
                ),
            };
            if let Some(wait) = blocked {
                retry_after = Some(retry_after.map_or(wait, |current| current.max(wait)));
            }
            samples.push(sample);
        }
        Some(BackendOutcome {
            check: retry_after.map_or(RateCheck::Allowed, |retry_after| RateCheck::Blocked {
                retry_after,
            }),
            samples,
        })
    }
}

fn window_step(
    states: &mut BTreeMap<String, Entry>,
    state_key: String,
    name: &str,
    permits: u64,
    window: Duration,
    now: SystemTime,
    now_ms: i64,
) -> (Option<Duration>, LimitSample) {
    let start = truncated_epoch_millis(now, window);
    let window_ms = i64::try_from(window.as_millis()).unwrap_or(i64::MAX);
    let reset_ms = start + window_ms;
    let entry = states.entry(state_key).or_insert(Entry {
        counter: Counter::Window { start, count: 0 },
        expires_at_ms: reset_ms,
    });
    if !matches!(entry.counter, Counter::Window { start: s, .. } if s == start) {
        entry.counter = Counter::Window { start, count: 0 };
    }
    entry.expires_at_ms = reset_ms;
    let Counter::Window { count, .. } = &mut entry.counter else {
        unreachable!("just replaced")
    };
    *count += 1;
    let total = *count;
    let blocked = (total > permits)
        .then(|| Duration::from_millis(u64::try_from(reset_ms - now_ms).unwrap_or(0)));
    let sample = LimitSample {
        name: name.to_owned(),
        strategy: Strategy::Window,
        allowed: blocked.is_none(),
        remaining: permits.saturating_sub(total),
        reset_epoch_secs: reset_ms.div_euclid(1000),
    };
    (blocked, sample)
}

fn bucket_step(
    states: &mut BTreeMap<String, Entry>,
    state_key: String,
    name: &str,
    capacity: u64,
    rate: u64,
    interval: Duration,
    now: SystemTime,
    now_ms: i64,
) -> (Option<Duration>, LimitSample) {
    let entry = states.entry(state_key).or_insert(Entry {
        counter: Counter::Bucket {
            tokens: capacity,
            last: now,
        },
        expires_at_ms: now_ms,
    });
    if !matches!(entry.counter, Counter::Bucket { .. }) {
        entry.counter = Counter::Bucket {
            tokens: capacity,
            last: now,
        };
    }
    let Counter::Bucket { tokens, last } = &mut entry.counter else {
        unreachable!("just replaced")
    };
    let interval_ms = interval.as_millis().max(1);
    let elapsed_ms = now.duration_since(*last).unwrap_or_default().as_millis();
    let gained = elapsed_ms.saturating_mul(u128::from(rate)) / interval_ms;
    let gained = u64::try_from(gained).unwrap_or(u64::MAX);
    if gained > 0 {
        *tokens = tokens.saturating_add(gained).min(capacity);
    }
    let allowed = *tokens > 0;
    if allowed {
        *tokens -= 1;
        // `bucket.lua` refreshes the timestamp on every allowed request, even
        // when no whole token was gained, so the fractional remainder is
        // dropped. Keeping the old timestamp would refill too early.
        *last = now;
    }
    let remaining = *tokens;
    let refill_ms = interval_ms
        .saturating_mul(u128::from(capacity.saturating_sub(remaining)))
        .div_ceil(u128::from(rate).max(1));
    entry.expires_at_ms = now_ms.saturating_add(i64::try_from(refill_ms).unwrap_or(i64::MAX));
    let blocked =
        (!allowed).then(|| Duration::from_millis(u64::try_from(refill_ms).unwrap_or(u64::MAX)));
    let reset_ms = now_ms.saturating_add(i64::try_from(refill_ms).unwrap_or(i64::MAX));
    let sample = LimitSample {
        name: name.to_owned(),
        strategy: Strategy::Bucket,
        allowed: blocked.is_none(),
        remaining,
        reset_epoch_secs: reset_ms.div_euclid(1000),
    };
    (blocked, sample)
}

/// RPC rate limiter.
///
/// The counters live in a [`RateLimitBackend`]; `server` injects the Redis
/// implementation when it can connect, and keeps the in-process one
/// otherwise. `soft` mirrors the `soft-rpc-rlimit` flag: counters still
/// advance, but a rejection does not reach the client.
pub struct RateLimiter {
    table: RwLock<Arc<LimitTable>>,
    backend: Arc<dyn RateLimitBackend>,
    tenant: String,
    soft: bool,
    /// Mtime of the last successful load, used by [`Self::reload_if_modified`].
    modified: Mutex<Option<SystemTime>>,
    reporter: Option<Arc<dyn RateLimitReporter>>,
}

impl RateLimiter {
    /// Wrap a parsed table with process-local counters.
    #[must_use]
    pub fn new(table: LimitTable) -> Self {
        Self {
            table: RwLock::new(Arc::new(table)),
            backend: Arc::new(MemoryRateLimitBackend::new()),
            tenant: "default".to_owned(),
            soft: false,
            modified: Mutex::new(None),
            reporter: None,
        }
    }

    /// Wrap a parsed table with a shared backend.
    #[must_use]
    pub fn with_backend(
        table: LimitTable,
        backend: Arc<dyn RateLimitBackend>,
        tenant: impl Into<String>,
    ) -> Self {
        Self {
            table: RwLock::new(Arc::new(table)),
            backend,
            tenant: tenant.into(),
            soft: false,
            modified: Mutex::new(None),
            reporter: None,
        }
    }

    /// `:soft-rpc-rlimit`: count but never block.
    #[must_use]
    pub fn with_soft(mut self, soft: bool) -> Self {
        self.soft = soft;
        self
    }

    /// Persist or forward rejected requests.
    #[must_use]
    pub fn with_reporter(mut self, reporter: Arc<dyn RateLimitReporter>) -> Self {
        self.reporter = Some(reporter);
        self
    }

    /// Read the table from `path`.
    ///
    /// # Errors
    ///
    /// Returns the I/O or parse error.
    pub fn from_file(path: &str) -> Result<Self, String> {
        let table = LimitTable::from_file(path)?;
        let limiter = Self::new(table);
        *limiter
            .modified
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = file_modified(path);
        Ok(limiter)
    }

    /// The parsed table.
    #[must_use]
    pub fn table(&self) -> Arc<LimitTable> {
        Arc::clone(
            &self
                .table
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    /// Reread `path` and swap the table when its contents changed.
    ///
    /// # Errors
    ///
    /// Returns the I/O or parse error; the old table stays active.
    pub fn reload(&self, path: &str) -> Result<(), String> {
        let table = LimitTable::from_file(path)?;
        let mut current = self
            .table
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if **current != table {
            *current = Arc::new(table);
        }
        Ok(())
    }

    /// Reread `path` only when its mtime changed since the last load.
    ///
    /// `app.rpc.rlimit/refresh-config` compares `last-modified-time` before
    /// it parses the file, so an unchanged file costs one stat per tick. A
    /// parse error keeps the old table and does not record the new mtime, so
    /// the next tick retries.
    ///
    /// # Errors
    ///
    /// Returns the stat, I/O or parse error; the old table stays active.
    pub fn reload_if_modified(&self, path: &str) -> Result<bool, String> {
        let modified = std::fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .map_err(|error| error.to_string())?;
        {
            let seen = self
                .modified
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if *seen == Some(modified) {
                return Ok(false);
            }
        }
        let table = LimitTable::from_file(path)?;
        {
            let mut current = self
                .table
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if **current != table {
                *current = Arc::new(table);
            }
        }
        *self
            .modified
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(modified);
        Ok(true)
    }

    /// Charge one request of `command` to `subject`.
    pub async fn check(
        &self,
        module: &str,
        command: &str,
        subject: &str,
    ) -> Option<RateLimitOutcome> {
        self.check_at(module, command, subject, SystemTime::now())
            .await
    }

    /// `check` with an explicit clock, for tests.
    pub async fn check_at(
        &self,
        module: &str,
        command: &str,
        subject: &str,
        now: SystemTime,
    ) -> Option<RateLimitOutcome> {
        let table = self.table();
        let limits = table.limits_for(command);
        if limits.is_empty() {
            return None;
        }
        let key = RateLimitKey {
            tenant: &self.tenant,
            module,
            command,
            subject,
        };
        let outcome = self.backend.check(limits, &key, now).await?;
        if let RateCheck::Blocked { .. } = outcome.check {
            if let Some(reporter) = &self.reporter {
                reporter.report(RateLimitEvent {
                    id: Uuid::new_v4(),
                    method: command.to_owned(),
                    uid: subject.to_owned(),
                    tenant: self.tenant.clone(),
                    results: outcome.samples.clone(),
                });
            }
        }
        if self.soft {
            if let RateCheck::Blocked { retry_after } = outcome.check {
                tracing::warn!(
                    command,
                    ?retry_after,
                    "soft rpc-rlimit would block this request"
                );
            }
            return None;
        }
        let remaining = outcome
            .samples
            .iter()
            .map(|sample| format!("{}={}", sample.name, sample.remaining))
            .collect::<Vec<_>>()
            .join("&");
        let reset = outcome
            .samples
            .iter()
            .map(|sample| format!("{}={}", sample.name, sample.reset_epoch_secs))
            .collect::<Vec<_>>()
            .join("&");
        Some(RateLimitOutcome {
            check: outcome.check,
            remaining,
            reset,
        })
    }
}

fn normalize_command(name: &str) -> String {
    name.strip_prefix("main/").unwrap_or(name).to_owned()
}

fn file_modified(path: &str) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// `concat own default` then keep the first limit for each name, matching
/// `distinct-xf ::name`.
fn merge_limits(own: &[LimitSpec], default: &[LimitSpec]) -> Vec<LimitSpec> {
    let mut merged = Vec::with_capacity(own.len() + default.len());
    for limit in own.iter().chain(default) {
        if merged
            .iter()
            .any(|existing: &LimitSpec| existing.name() == limit.name())
        {
            continue;
        }
        merged.push(limit.clone());
    }
    merged
}

fn unit_duration(unit: u8) -> Option<Duration> {
    match unit {
        b'w' => Some(Duration::from_hours(7 * 24)),
        b'd' => Some(Duration::from_hours(24)),
        b'h' => Some(Duration::from_hours(1)),
        b'm' => Some(Duration::from_mins(1)),
        b's' => Some(Duration::from_secs(1)),
        _ => None,
    }
}

fn bucket_unit(unit: u8) -> Option<Duration> {
    match unit {
        b'h' => Some(Duration::from_hours(1)),
        b'm' => Some(Duration::from_mins(1)),
        b's' => Some(Duration::from_secs(1)),
        _ => None,
    }
}

/// `"1000/m"` -> 1000 permits per minute.
fn parse_window(name: &str, opts: &str) -> Result<LimitSpec, String> {
    let (count, unit) = opts
        .split_once('/')
        .ok_or_else(|| format!("window limit {name} is not <count>/<unit>"))?;
    let permits = count
        .parse::<u64>()
        .map_err(|_| format!("window limit {name} has a bad count"))?;
    if permits == 0 {
        return Err(format!("window limit {name} allows nothing"));
    }
    let window = unit
        .as_bytes()
        .first()
        .and_then(|unit| unit_duration(*unit))
        .filter(|_| unit.len() == 1)
        .ok_or_else(|| format!("window limit {name} has a bad unit"))?;
    Ok(LimitSpec::Window {
        name: name.to_owned(),
        permits,
        window,
    })
}

/// `"100/10/15s"` -> burst 100, 10 tokens per 15 seconds.
fn parse_bucket(name: &str, opts: &str) -> Result<LimitSpec, String> {
    let parts: Vec<&str> = opts.split('/').collect();
    let [capacity, rate, interval] = parts.as_slice() else {
        return Err(format!(
            "bucket limit {name} is not <capacity>/<rate>/<unit>"
        ));
    };
    let capacity = capacity
        .parse::<u64>()
        .map_err(|_| format!("bucket limit {name} has a bad capacity"))?;
    let rate = rate
        .parse::<u64>()
        .map_err(|_| format!("bucket limit {name} has a bad rate"))?;
    if capacity == 0 || rate == 0 {
        return Err(format!("bucket limit {name} allows nothing"));
    }
    let bytes = interval.as_bytes();
    let (unit, scale) = bytes
        .split_last()
        .ok_or_else(|| format!("bucket limit {name} has a bad interval"))?;
    let amount = std::str::from_utf8(scale)
        .ok()
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|amount| *amount > 0)
        .ok_or_else(|| format!("bucket limit {name} has a bad interval"))?;
    let base =
        bucket_unit(*unit).ok_or_else(|| format!("bucket limit {name} has a bad interval unit"))?;
    Ok(LimitSpec::Bucket {
        name: name.to_owned(),
        capacity,
        rate,
        interval: base * u32::try_from(amount).unwrap_or(u32::MAX),
    })
}

fn metadata_refresh(text: &str) -> Option<Duration> {
    let start = text.find('^')?;
    let rest = &text[start + 1..];
    let open = rest.find('{')?;
    let body = &rest[open + 1..];
    let close = body.find('}')?;
    let meta = &body[..close];
    let index = meta.find(":refresh")?;
    let rest = meta[index + ":refresh".len()..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    parse_refresh_duration(&rest[..end])
}

fn parse_refresh_duration(text: &str) -> Option<Duration> {
    let (amount, unit) = text.split_at(text.len().checked_sub(1)?);
    let amount = amount.parse::<u64>().ok()?;
    match unit.as_bytes().first()? {
        b's' => Some(Duration::from_secs(amount)),
        b'm' => Some(Duration::from_mins(amount)),
        b'h' => Some(Duration::from_hours(amount)),
        _ => None,
    }
}

struct Parser<'a> {
    text: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text: text.as_bytes(),
            pos: 0,
        }
    }

    fn skip_trivia(&mut self) {
        loop {
            while matches!(
                self.text.get(self.pos),
                Some(b' ' | b'\n' | b'\r' | b'\t' | b',')
            ) {
                self.pos += 1;
            }
            if self.text.get(self.pos) == Some(&b';') && self.text.get(self.pos + 1) == Some(&b';')
            {
                while self.text.get(self.pos).is_some_and(|byte| *byte != b'\n') {
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
    }

    fn consume(&mut self, byte: u8) -> bool {
        if self.text.get(self.pos) == Some(&byte) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.consume(byte) {
            Ok(())
        } else {
            Err(format!("expected '{}' at byte {}", byte as char, self.pos))
        }
    }

    /// Drop a `^{...}` metadata map in front of the value.
    fn skip_metadata(&mut self) {
        if self.text.get(self.pos) == Some(&b'^') {
            self.pos += 1;
            self.skip_trivia();
            self.skip_form();
        }
    }

    /// Skip one bracketed or atomic form.
    fn skip_form(&mut self) {
        self.skip_trivia();
        match self.text.get(self.pos) {
            Some(b'{') => {
                self.pos += 1;
                let mut depth = 1usize;
                while depth > 0 && self.pos < self.text.len() {
                    match self.text[self.pos] {
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        b'"' => {
                            self.pos += 1;
                            self.skip_string_body();
                            continue;
                        }
                        _ => {}
                    }
                    self.pos += 1;
                }
            }
            Some(b'[') => {
                self.pos += 1;
                let mut depth = 1usize;
                while depth > 0 && self.pos < self.text.len() {
                    match self.text[self.pos] {
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        b'"' => {
                            self.pos += 1;
                            self.skip_string_body();
                            continue;
                        }
                        _ => {}
                    }
                    self.pos += 1;
                }
            }
            _ => {
                while self
                    .text
                    .get(self.pos)
                    .is_some_and(|byte| !matches!(byte, b' ' | b'\n' | b'\r' | b'\t' | b','))
                {
                    self.pos += 1;
                }
            }
        }
    }

    fn skip_string_body(&mut self) {
        while let Some(byte) = self.text.get(self.pos) {
            self.pos += 1;
            match byte {
                b'\\' => self.pos += 1,
                b'"' => break,
                _ => {}
            }
        }
    }

    fn keyword(&mut self) -> Result<String, String> {
        self.expect(b':')?;
        let start = self.pos;
        while self.text.get(self.pos).is_some_and(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'/' | b'_' | b'*' | b'?' | b'!')
        }) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(format!("expected a keyword at byte {start}"));
        }
        std::str::from_utf8(&self.text[start..self.pos])
            .map(str::to_owned)
            .map_err(|_| "keyword is not UTF-8".to_owned())
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let start = self.pos;
        while let Some(byte) = self.text.get(self.pos) {
            match byte {
                b'"' => {
                    let value = std::str::from_utf8(&self.text[start..self.pos])
                        .map_err(|_| "string is not UTF-8".to_owned())?
                        .to_owned();
                    self.pos += 1;
                    return Ok(value);
                }
                b'\\' => return Err("escapes are not used by rlimit.edn".to_owned()),
                _ => self.pos += 1,
            }
        }
        Err("unterminated string".to_owned())
    }

    fn limit_vector(&mut self) -> Result<Vec<LimitSpec>, String> {
        self.expect(b'[')?;
        let mut limits = Vec::new();
        loop {
            self.skip_trivia();
            if self.consume(b']') {
                break;
            }
            limits.push(self.limit_tuple()?);
        }
        Ok(limits)
    }

    fn limit_tuple(&mut self) -> Result<LimitSpec, String> {
        self.expect(b'[')?;
        self.skip_trivia();
        let name = self.keyword()?;
        self.skip_trivia();
        let strategy = self.keyword()?;
        self.skip_trivia();
        let opts = self.string()?;
        self.skip_trivia();
        self.expect(b']')?;
        match strategy.as_str() {
            "window" => parse_window(&name, &opts),
            "bucket" => parse_bucket(&name, &opts),
            other => Err(format!("limit {name} has unknown strategy :{other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> LimitTable {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("backend")
            .join("resources")
            .join("rlimit.edn");
        LimitTable::from_file(&path.to_string_lossy()).expect("rlimit.edn parses")
    }

    #[test]
    fn parses_the_shipped_config() {
        let table = shipped();
        assert!(table.len() > 60, "only {} commands", table.len());
        let default = LimitSpec::Window {
            name: "default".to_owned(),
            permits: 200_000,
            window: Duration::from_hours(1),
        };

        assert_eq!(
            table.limits_for("login-with-password"),
            &[
                LimitSpec::Bucket {
                    name: "auth-password".to_owned(),
                    capacity: 100,
                    rate: 50,
                    interval: Duration::from_mins(1),
                },
                default.clone(),
            ]
        );
        assert_eq!(
            table.limits_for("get-file"),
            &[
                LimitSpec::Bucket {
                    name: "get-file".to_owned(),
                    capacity: 180,
                    rate: 90,
                    interval: Duration::from_mins(1),
                },
                default.clone(),
            ]
        );
        assert_eq!(
            table.limits_for("get-teams"),
            &[
                LimitSpec::Bucket {
                    name: "get-teams".to_owned(),
                    capacity: 5000,
                    rate: 2500,
                    interval: Duration::from_secs(30),
                },
                default.clone(),
            ]
        );
        assert_eq!(table.default_limits(), &[default]);
        assert_eq!(
            table.limits_for("a-command-without-an-entry"),
            table.default_limits()
        );
    }

    #[test]
    fn window_units_cover_weeks_and_seconds() {
        let table = LimitTable::parse(
            "{:default [[:default :window \"200000/h\"]]\n \
              #{:main/slow} [[:slow :window \"7/w\"]]\n \
              #{:main/fast} [[:fast :window \"5/s\"]]}",
        )
        .expect("table parses");
        let default = LimitSpec::Window {
            name: "default".to_owned(),
            permits: 200_000,
            window: Duration::from_hours(1),
        };
        assert_eq!(
            table.limits_for("slow"),
            &[
                LimitSpec::Window {
                    name: "slow".to_owned(),
                    permits: 7,
                    window: Duration::from_hours(168),
                },
                default.clone(),
            ]
        );
        assert_eq!(
            table.limits_for("fast"),
            &[
                LimitSpec::Window {
                    name: "fast".to_owned(),
                    permits: 5,
                    window: Duration::from_secs(1),
                },
                default,
            ]
        );
    }

    #[test]
    fn comments_and_metadata_are_ignored() {
        let table = LimitTable::parse(
            "^{:refresh \"30s\"}\n\
             {;; a comment\n\
              :default [[:default :window \"10/m\"]]}",
        )
        .expect("table parses");
        assert_eq!(table.len(), 0);
        assert_eq!(table.default_limits().len(), 1);
    }

    #[test]
    fn refresh_metadata_is_read() {
        let table = LimitTable::parse("^{:refresh \"30s\"} {:default [[:d :window \"1/m\"]]}")
            .expect("table parses");
        assert_eq!(table.refresh(), Duration::from_secs(30));
        let plain = LimitTable::parse("{:default [[:d :window \"1/m\"]]}").expect("table parses");
        assert_eq!(plain.refresh(), Duration::from_secs(5));
        assert_eq!(shipped().refresh(), Duration::from_secs(30));
    }

    #[test]
    fn malformed_limits_are_rejected() {
        assert!(LimitTable::parse("[:default]").is_err());
        assert!(LimitTable::parse("{:default [[:x :window \"0/m\"]]}").is_err());
        assert!(LimitTable::parse("{:default [[:x :window \"10/y\"]]}").is_err());
        assert!(LimitTable::parse("{:default [[:x :bucket \"10/5/1w\"]]}").is_err());
        assert!(LimitTable::parse("{:default [[:x :spiral \"10/5/1m\"]]}").is_err());
        assert!(LimitTable::parse("{:default []}").is_err());
        assert!(LimitTable::parse("{#{} [[:x :window \"10/m\"]]}").is_err());
        assert!(LimitTable::parse("{:default [[:x :window \"10/m\"]]} extra").is_err());
    }

    fn limiter(text: &str) -> RateLimiter {
        RateLimiter::new(LimitTable::parse(text).expect("table"))
    }

    fn epoch(ms: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(ms)
    }

    fn allowed(outcome: Option<RateLimitOutcome>) -> bool {
        outcome.expect("rate outcome").check.is_allowed()
    }

    #[tokio::test]
    async fn a_window_allows_its_permits_then_blocks() {
        let limiter = limiter("{:default [[:w :window \"2/m\"]]}");
        let now = epoch(0);
        assert!(allowed(limiter.check_at("main", "x", "a", now).await));
        assert!(allowed(limiter.check_at("main", "x", "a", now).await));
        assert_eq!(
            limiter
                .check_at("main", "x", "a", now)
                .await
                .expect("outcome")
                .check,
            RateCheck::Blocked {
                retry_after: Duration::from_mins(1)
            }
        );
        assert!(allowed(limiter.check_at("main", "x", "b", now).await));
        assert!(allowed(
            limiter
                .check_at("main", "x", "a", now + Duration::from_mins(1))
                .await
        ));
    }

    #[tokio::test]
    async fn a_bucket_refills_over_time() {
        let limiter = limiter("{:default [[:b :bucket \"2/2/10s\"]]}");
        let now = epoch(0);
        assert!(allowed(limiter.check_at("main", "x", "a", now).await));
        assert!(allowed(limiter.check_at("main", "x", "a", now).await));
        assert!(!allowed(limiter.check_at("main", "x", "a", now).await));

        let later = now + Duration::from_secs(5);
        assert!(allowed(limiter.check_at("main", "x", "a", later).await));
        assert!(!allowed(limiter.check_at("main", "x", "a", later).await));
    }

    #[tokio::test]
    async fn a_bucket_refreshes_its_refill_clock_on_each_allowed_request() {
        // Capacity 2, one token per 10s.
        let limiter = limiter("{:default [[:b :bucket \"2/1/10s\"]]}");
        assert!(allowed(limiter.check_at("main", "x", "a", epoch(0)).await));
        assert!(allowed(
            limiter.check_at("main", "x", "a", epoch(1_000)).await
        ));
        // The second request moved the clock to t=1s, so t=10s is only 9s of
        // refill; `bucket.lua` keeps that timestamp and still blocks.
        assert!(!allowed(
            limiter.check_at("main", "x", "a", epoch(10_000)).await
        ));
        assert!(allowed(
            limiter.check_at("main", "x", "a", epoch(11_000)).await
        ));
    }

    #[tokio::test]
    async fn a_command_keeps_its_own_limit_alongside_the_default() {
        let limiter = limiter(
            "{:default [[:wide :window \"100/m\"]]\n\
              #{:main/tight} [[:tight :window \"5/m\"]]}",
        );
        let now = epoch(0);
        for _ in 0..5 {
            assert!(allowed(limiter.check_at("main", "tight", "a", now).await));
        }
        assert!(!allowed(limiter.check_at("main", "tight", "a", now).await));
    }

    #[tokio::test]
    async fn the_default_still_caps_a_command_with_its_own_entry() {
        let limiter = limiter(
            "{:default [[:wide :window \"3/m\"]]\n\
              #{:main/fast} [[:fast :bucket \"1000/1000/1s\"]]}",
        );
        let now = epoch(0);
        for _ in 0..3 {
            assert!(allowed(limiter.check_at("main", "fast", "a", now).await));
        }
        assert!(!allowed(limiter.check_at("main", "fast", "a", now).await));
    }

    #[test]
    fn a_same_named_limit_in_the_command_wins() {
        let table = LimitTable::parse(
            "{:default [[:wide :window \"100/m\"]]\n\
              #{:main/tight} [[:wide :window \"1/m\"]]}",
        )
        .expect("table parses");
        assert_eq!(
            table.limits_for("tight"),
            &[LimitSpec::Window {
                name: "wide".to_owned(),
                permits: 1,
                window: Duration::from_mins(1),
            }]
        );
    }

    #[tokio::test]
    async fn headers_carry_remaining_and_reset() {
        let window_limiter = limiter("{:default [[:w :window \"2/m\"]]}");
        let outcome = window_limiter
            .check_at("main", "x", "a", epoch(0))
            .await
            .expect("outcome");
        assert_eq!(outcome.remaining, "w=1");
        assert_eq!(outcome.reset, "w=60");

        let bucket_limiter = limiter("{:default [[:b :bucket \"2/2/10s\"]]}");
        let outcome = bucket_limiter
            .check_at("main", "x", "a", epoch(0))
            .await
            .expect("outcome");
        assert_eq!(outcome.remaining, "b=1");
        assert_eq!(outcome.reset, "b=5");
    }

    #[test]
    fn keys_match_the_clojure_shape() {
        let key = RateLimitKey {
            tenant: "default",
            module: "main",
            command: "get-file",
            subject: "1a2b",
        };
        assert_eq!(
            bucket_key(&key, "get-file"),
            "penpot.rlimit.default.bucket.get-file.main.get-file.1a2b"
        );
        assert_eq!(
            window_key(&key, "default", Duration::from_mins(1), epoch(65_000)),
            "penpot.rlimit.default.window.default.main.get-file.1a2b.1970-01-01T00:01:00Z"
        );
        assert_eq!(
            window_key(&key, "default", Duration::from_hours(168), epoch(0)),
            "penpot.rlimit.default.window.default.main.get-file.1a2b.1969-12-29T00:00:00Z"
        );
    }

    struct FailingBackend;

    #[async_trait]
    impl RateLimitBackend for FailingBackend {
        async fn check(
            &self,
            _limits: &[LimitSpec],
            _key: &RateLimitKey<'_>,
            _now: SystemTime,
        ) -> Option<BackendOutcome> {
            None
        }
    }

    #[tokio::test]
    async fn a_backend_error_fails_open() {
        let table = LimitTable::parse("{:default [[:w :window \"1/m\"]]}").expect("table");
        let limiter = RateLimiter::with_backend(table, Arc::new(FailingBackend), "default");
        assert!(limiter.check_at("main", "x", "a", epoch(0)).await.is_none());
        assert!(limiter.check_at("main", "x", "a", epoch(0)).await.is_none());
    }

    fn memory_key(subject: &'static str) -> RateLimitKey<'static> {
        RateLimitKey {
            tenant: "t",
            module: "main",
            command: "x",
            subject,
        }
    }

    #[tokio::test]
    async fn rolled_over_windows_are_reaped() {
        let backend = MemoryRateLimitBackend::new();
        let limits = [LimitSpec::Window {
            name: "w".to_owned(),
            permits: 1,
            window: Duration::from_mins(1),
        }];
        backend
            .check(&limits, &memory_key("a"), epoch(0))
            .await
            .expect("first");
        assert_eq!(backend.cached(), 1);

        backend
            .check(&limits, &memory_key("b"), epoch(61_000))
            .await
            .expect("second");
        assert_eq!(backend.cached(), 1, "the rolled-over window was dropped");
    }

    #[tokio::test]
    async fn refilled_buckets_are_reaped() {
        let backend = MemoryRateLimitBackend::new();
        let limits = [LimitSpec::Bucket {
            name: "b".to_owned(),
            capacity: 1,
            rate: 1,
            interval: Duration::from_secs(60),
        }];
        backend
            .check(&limits, &memory_key("a"), epoch(0))
            .await
            .expect("first");
        assert_eq!(backend.cached(), 1);

        backend
            .check(&limits, &memory_key("b"), epoch(61_000))
            .await
            .expect("second");
        assert_eq!(backend.cached(), 1, "the full bucket was dropped");
    }

    #[tokio::test]
    async fn live_counters_survive_the_sweep() {
        let backend = MemoryRateLimitBackend::new();
        let limits = [LimitSpec::Bucket {
            name: "b".to_owned(),
            capacity: 2,
            rate: 1,
            interval: Duration::from_mins(5),
        }];
        backend
            .check(&limits, &memory_key("a"), epoch(0))
            .await
            .expect("first");

        backend
            .check(&limits, &memory_key("b"), epoch(61_000))
            .await
            .expect("second");
        assert_eq!(backend.cached(), 2, "a's bucket is still refilling");
    }

    struct CollectingReporter {
        events: Mutex<Vec<RateLimitEvent>>,
    }

    impl RateLimitReporter for CollectingReporter {
        fn report(&self, event: RateLimitEvent) {
            self.events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(event);
        }
    }

    #[tokio::test]
    async fn soft_mode_counts_but_never_blocks() {
        let sink = Arc::new(CollectingReporter {
            events: Mutex::new(Vec::new()),
        });
        let reporter: Arc<dyn RateLimitReporter> = sink.clone();
        let limiter = limiter("{:default [[:w :window \"1/m\"]]}")
            .with_soft(true)
            .with_reporter(reporter);
        assert!(limiter.check_at("main", "x", "a", epoch(0)).await.is_none());
        assert!(limiter.check_at("main", "x", "a", epoch(0)).await.is_none());
        assert_eq!(
            sink.events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len(),
            1,
            "the blocked call is still reported in soft mode"
        );
    }

    #[tokio::test]
    async fn a_blocked_request_reports_the_rejection() {
        let sink = Arc::new(CollectingReporter {
            events: Mutex::new(Vec::new()),
        });
        let reporter: Arc<dyn RateLimitReporter> = sink.clone();
        let limiter = limiter("{:default [[:w :window \"1/m\"]]}").with_reporter(reporter);
        let now = epoch(0);
        assert!(allowed(limiter.check_at("main", "x", "a", now).await));
        assert!(!allowed(limiter.check_at("main", "x", "a", now).await));

        let events = sink
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].method, "x");
        assert_eq!(events[0].uid, "a");
        assert_eq!(events[0].tenant, "default");
        assert_eq!(events[0].results.len(), 1);
        assert!(!events[0].results[0].allowed);
        assert_eq!(events[0].results[0].strategy, Strategy::Window);
    }

    #[tokio::test]
    async fn reload_swaps_the_active_table() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("penpot-rlimit-{}-{stamp}.edn", std::process::id()));
        std::fs::write(&path, "{:default [[:w :window \"10/m\"]]}").expect("write");
        let limiter = RateLimiter::from_file(&path.to_string_lossy()).expect("limiter");
        let now = epoch(0);
        assert!(allowed(limiter.check_at("main", "x", "a", now).await));

        std::fs::write(&path, "{:default [[:w :window \"1/m\"]]}").expect("rewrite");
        limiter.reload(&path.to_string_lossy()).expect("reload");
        assert!(!allowed(limiter.check_at("main", "x", "a", now).await));
        let _ = std::fs::remove_file(&path);
    }

    /// Push `path`'s mtime forward so a rewrite is visible even on a coarse
    /// file clock.
    fn bump_mtime(path: &std::path::Path) {
        let file = std::fs::File::options()
            .write(true)
            .open(path)
            .expect("open for mtime");
        file.set_modified(SystemTime::now() + Duration::from_secs(1))
            .expect("set mtime");
    }

    #[test]
    fn reload_if_modified_skips_an_unchanged_file() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "penpot-rlimit-modified-{}-{stamp}.edn",
            std::process::id()
        ));
        std::fs::write(&path, "{:default [[:w :window \"10/m\"]]}").expect("write");
        let limiter = RateLimiter::from_file(&path.to_string_lossy()).expect("limiter");
        let path_str = path.to_string_lossy().into_owned();

        assert!(
            !limiter.reload_if_modified(&path_str).expect("stat"),
            "the file did not change since `from_file`"
        );

        std::fs::write(&path, "{:default [[:w :window \"1/m\"]]}").expect("rewrite");
        bump_mtime(&path);
        assert!(limiter.reload_if_modified(&path_str).expect("reload"));
        assert!(
            !limiter.reload_if_modified(&path_str).expect("second stat"),
            "the new mtime was recorded"
        );
        let loaded = limiter.table();

        // A broken rewrite keeps the last good table and retries next tick.
        std::fs::write(&path, "{:default [").expect("break");
        bump_mtime(&path);
        assert!(limiter.reload_if_modified(&path_str).is_err());
        assert_eq!(*limiter.table(), *loaded);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_blocked_cause_carries_a_retry_after() {
        let cause = blocked_cause(Duration::from_millis(1500));
        let data = cause.data().and_then(Value::as_map).expect("map");
        assert_eq!(
            data.get_kw("type").and_then(Value::as_keyword),
            Some("rate-limit")
        );
        assert_eq!(
            data.get_kw("code").and_then(Value::as_keyword),
            Some("request-blocked")
        );
        assert_eq!(data.get_kw("ttl").and_then(Value::as_i64), Some(2));
    }
}
