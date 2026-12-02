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
use std::sync::Mutex;
use std::time::{Duration, Instant};

use errors::Cause;
use transit::Value;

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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LimitTable {
    default: Vec<LimitSpec>,
    by_command: BTreeMap<String, Vec<LimitSpec>>,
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
                        table
                            .by_command
                            .insert(normalize_command(&name), limits.clone());
                    }
                }
            }
        }
        parser.skip_trivia();
        if parser.pos != parser.text.len() {
            return Err("trailing data after the limit map".to_owned());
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

    /// The limits of `command`, or the `:default` entry.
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

    /// Number of commands with their own entry.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_command.len()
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

/// One counter per `(limit name, subject)` pair.
enum Counter {
    Window { start: Instant, count: u64 },
    Bucket { tokens: u64, last: Instant },
}

/// In-process rate limiter.
///
/// The Clojure reference keeps the counters in Redis so several servers share
/// them. This version keeps them in one process; the Lua backend is still
/// missing, so a multi-server deployment would count each server apart.
pub struct RateLimiter {
    table: LimitTable,
    states: Mutex<BTreeMap<String, Counter>>,
}

impl RateLimiter {
    /// Wrap a parsed table.
    #[must_use]
    pub fn new(table: LimitTable) -> Self {
        Self {
            table,
            states: Mutex::new(BTreeMap::new()),
        }
    }

    /// Read the table from `path`.
    ///
    /// # Errors
    ///
    /// Returns the I/O or parse error.
    pub fn from_file(path: &str) -> Result<Self, String> {
        Ok(Self::new(LimitTable::from_file(path)?))
    }

    /// The parsed table.
    #[must_use]
    pub fn table(&self) -> &LimitTable {
        &self.table
    }

    /// Charge one request of `command` to `subject`.
    #[must_use]
    pub fn check(&self, command: &str, subject: &str) -> RateCheck {
        self.check_at(command, subject, Instant::now())
    }

    /// `check` with an explicit clock, for tests.
    #[must_use]
    pub fn check_at(&self, command: &str, subject: &str, now: Instant) -> RateCheck {
        let limits = self.table.limits_for(command);
        if limits.is_empty() {
            return RateCheck::Allowed;
        }
        let mut states = self
            .states
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for limit in limits {
            let key = format!("{}:{subject}", limit.name());
            let blocked = match limit {
                LimitSpec::Window {
                    permits, window, ..
                } => {
                    let state = states.entry(key).or_insert(Counter::Window {
                        start: now,
                        count: 0,
                    });
                    if !matches!(state, Counter::Window { .. }) {
                        *state = Counter::Window {
                            start: now,
                            count: 0,
                        };
                    }
                    let Counter::Window { start, count } = state else {
                        unreachable!("just replaced")
                    };
                    let elapsed = now.saturating_duration_since(*start);
                    if elapsed >= *window {
                        *start = now;
                        *count = 0;
                    }
                    if *count >= *permits {
                        Some(window.saturating_sub(elapsed))
                    } else {
                        *count += 1;
                        None
                    }
                }
                LimitSpec::Bucket {
                    capacity,
                    rate,
                    interval,
                    ..
                } => {
                    let state = states.entry(key).or_insert(Counter::Bucket {
                        tokens: *capacity,
                        last: now,
                    });
                    if !matches!(state, Counter::Bucket { .. }) {
                        *state = Counter::Bucket {
                            tokens: *capacity,
                            last: now,
                        };
                    }
                    let Counter::Bucket { tokens, last } = state else {
                        unreachable!("just replaced")
                    };
                    let interval_ms = u64::try_from(interval.as_millis())
                        .unwrap_or(u64::MAX)
                        .max(1);
                    let elapsed_ms =
                        u64::try_from(now.saturating_duration_since(*last).as_millis())
                            .unwrap_or(u64::MAX);
                    let gained = elapsed_ms.saturating_mul(*rate) / interval_ms;
                    if gained > 0 {
                        *tokens = tokens.saturating_add(gained).min(*capacity);
                        *last = now;
                    }
                    if *tokens == 0 {
                        let wait_ms = interval_ms.div_ceil(*rate);
                        Some(Duration::from_millis(wait_ms))
                    } else {
                        *tokens -= 1;
                        None
                    }
                }
            };
            if let Some(retry_after) = blocked {
                return RateCheck::Blocked { retry_after };
            }
        }
        RateCheck::Allowed
    }
}

fn normalize_command(name: &str) -> String {
    name.strip_prefix("main/").unwrap_or(name).to_owned()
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

        assert_eq!(
            table.limits_for("login-with-password"),
            &[LimitSpec::Bucket {
                name: "auth-password".to_owned(),
                capacity: 100,
                rate: 50,
                interval: Duration::from_mins(1),
            }]
        );
        assert_eq!(
            table.limits_for("get-file"),
            &[LimitSpec::Bucket {
                name: "get-file".to_owned(),
                capacity: 180,
                rate: 90,
                interval: Duration::from_mins(1),
            }]
        );
        assert_eq!(
            table.limits_for("get-teams"),
            &[LimitSpec::Bucket {
                name: "get-teams".to_owned(),
                capacity: 5000,
                rate: 2500,
                interval: Duration::from_secs(30),
            }]
        );
        assert_eq!(
            table.default_limits(),
            &[LimitSpec::Window {
                name: "default".to_owned(),
                permits: 200_000,
                window: Duration::from_hours(1),
            }]
        );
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
        assert_eq!(
            table.limits_for("slow"),
            &[LimitSpec::Window {
                name: "slow".to_owned(),
                permits: 7,
                window: Duration::from_hours(168),
            }]
        );
        assert_eq!(
            table.limits_for("fast"),
            &[LimitSpec::Window {
                name: "fast".to_owned(),
                permits: 5,
                window: Duration::from_secs(1),
            }]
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

    #[test]
    fn a_window_allows_its_permits_then_blocks() {
        let limiter = limiter("{:default [[:w :window \"2/m\"]]}");
        let now = Instant::now();
        assert!(limiter.check_at("x", "a", now).is_allowed());
        assert!(limiter.check_at("x", "a", now).is_allowed());
        assert_eq!(
            limiter.check_at("x", "a", now),
            RateCheck::Blocked {
                retry_after: Duration::from_mins(1)
            }
        );
        assert!(limiter.check_at("x", "b", now).is_allowed());
        assert!(limiter
            .check_at("x", "a", now + Duration::from_mins(1))
            .is_allowed());
    }

    #[test]
    fn a_bucket_refills_over_time() {
        let limiter = limiter("{:default [[:b :bucket \"2/2/10s\"]]}");
        let now = Instant::now();
        assert!(limiter.check_at("x", "a", now).is_allowed());
        assert!(limiter.check_at("x", "a", now).is_allowed());
        assert!(!limiter.check_at("x", "a", now).is_allowed());

        let later = now + Duration::from_secs(5);
        assert!(limiter.check_at("x", "a", later).is_allowed());
        assert!(!limiter.check_at("x", "a", later).is_allowed());
    }

    #[test]
    fn a_command_entry_wins_over_the_default() {
        let limiter = limiter(
            "{:default [[:wide :window \"100/m\"]]\n \
              #{:main/tight} [[:tight :window \"1/m\"]]}",
        );
        let now = Instant::now();
        assert!(limiter.check_at("tight", "a", now).is_allowed());
        assert!(!limiter.check_at("tight", "a", now).is_allowed());
        for _ in 0..100 {
            assert!(limiter.check_at("other", "a", now).is_allowed());
        }
        assert!(!limiter.check_at("other", "a", now).is_allowed());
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
