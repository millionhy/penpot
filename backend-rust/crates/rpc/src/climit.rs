//! Concurrency limiter for RPC commands (`app.rpc.climit`).
//!
//! The limits come from the EDN file named by `PENPOT_RPC_CLIMIT_CONFIG`,
//! which is a flat map of `:id` to `{:permits N :queue N :timeout MS}`. Each
//! `(id, key)` pair owns one semaphore: `permits` slots run at once, `queue`
//! slots may wait, and `timeout` bounds the wait. A rejection raises
//! `:concurrency-limit` with `:queue-full` or `:timeout`, the two codes the
//! `promesa.exec.bulkhead` limiter produces.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use errors::Cause;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use transit::Value;
use uuid::Uuid;

use crate::response::CommandResult;

/// Key function of one limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClimitKey {
    /// `:root/global`: one bucket for the whole process.
    Global,
    /// `:root/by-profile`: one bucket per authenticated profile.
    Profile,
}

/// One limit of a command, in acquisition order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClimitLimit {
    pub id: String,
    pub key: ClimitKey,
}

impl ClimitLimit {
    /// `[:root/global noop-fn]`.
    #[must_use]
    pub fn global(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            key: ClimitKey::Global,
        }
    }

    /// `[:root/by-profile ::rpc/profile-id]`.
    #[must_use]
    pub fn profile(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            key: ClimitKey::Profile,
        }
    }
}

/// `::climit/id` metadata of every command this crate registers, already in
/// wrapping order.
///
/// The Clojure side writes a keyed limit as
/// `[[:x/by-profile ::rpc/profile-id] [:x/global]]` and `get-limits` reverses
/// that vector, so the global bucket always wraps the profile bucket here. A
/// bare keyword id is a single global bucket; `::climit/key-fn` is ignored by
/// `wrap` and does not change that.
pub const COMMAND_LIMITS: &[(&str, &[(&str, ClimitKey)])] = &[
    ("add-profile-plugin", PROFILE_PLUGIN_OPS),
    ("assemble-file-media-object", PROCESS_IMAGE),
    ("create-file-media-object-from-url", PROCESS_IMAGE),
    ("create-file-object-thumbnail", FILE_THUMBNAIL_OPS),
    ("create-file-snapshot", CREATE_FILE_SNAPSHOT),
    ("create-file-thumbnail", FILE_THUMBNAIL_OPS),
    ("create-font-variant", PROCESS_FONT),
    ("delete-file-object-thumbnails", FILE_THUMBNAIL_OPS),
    ("import-binfile", IMPORT_BINFILE),
    ("login-with-password", AUTH),
    ("push-audit-events", SUBMIT_AUDIT_EVENTS),
    ("recover-profile", AUTH),
    ("register-profile", AUTH),
    ("remove-profile-plugin", PROFILE_PLUGIN_OPS),
    ("restore-file-snapshot", RESTORE_FILE_SNAPSHOT),
    ("send-user-feedback", SEND_USER_FEEDBACK),
    ("update-file", UPDATE_FILE),
    ("update-profile-notifications", AUTH),
    ("update-profile-password", AUTH),
    ("update-profile-photo", PROCESS_IMAGE),
    ("upload-file-media-object", PROCESS_IMAGE),
];

const AUTH: &[(&str, ClimitKey)] = &[("auth/global", ClimitKey::Global)];
const CREATE_FILE_SNAPSHOT: &[(&str, ClimitKey)] = &[
    ("create-file-snapshot/global", ClimitKey::Global),
    ("create-file-snapshot/by-profile", ClimitKey::Profile),
];
const FILE_THUMBNAIL_OPS: &[(&str, ClimitKey)] = &[
    ("file-thumbnail-ops/global", ClimitKey::Global),
    ("file-thumbnail-ops/by-profile", ClimitKey::Profile),
];
const IMPORT_BINFILE: &[(&str, ClimitKey)] = &[
    ("import-binfile/global", ClimitKey::Global),
    ("import-binfile/by-profile", ClimitKey::Profile),
];
const PROCESS_FONT: &[(&str, ClimitKey)] = &[
    ("process-font/global", ClimitKey::Global),
    ("process-font/by-profile", ClimitKey::Profile),
];
const PROCESS_IMAGE: &[(&str, ClimitKey)] = &[
    ("process-image/global", ClimitKey::Global),
    ("process-image/by-profile", ClimitKey::Profile),
];
const PROFILE_PLUGIN_OPS: &[(&str, ClimitKey)] = &[
    ("profile-plugin-ops/global", ClimitKey::Global),
    ("profile-plugin-ops/by-profile", ClimitKey::Profile),
];
const RESTORE_FILE_SNAPSHOT: &[(&str, ClimitKey)] = &[
    ("restore-file-snapshot/global", ClimitKey::Global),
    ("restore-file-snapshot/by-profile", ClimitKey::Profile),
];
const SEND_USER_FEEDBACK: &[(&str, ClimitKey)] = &[
    ("send-user-feedback/global", ClimitKey::Global),
    ("send-user-feedback/by-profile", ClimitKey::Profile),
];
const SUBMIT_AUDIT_EVENTS: &[(&str, ClimitKey)] =
    &[("submit-audit-events/by-profile", ClimitKey::Global)];
const UPDATE_FILE: &[(&str, ClimitKey)] = &[
    ("update-file/global", ClimitKey::Global),
    ("update-file/by-profile", ClimitKey::Profile),
];

/// The metadata of `command`, or an empty list when it has none.
#[must_use]
pub fn command_limits(command: &str) -> Vec<ClimitLimit> {
    COMMAND_LIMITS
        .iter()
        .find(|(name, _)| *name == command)
        .map(|(_, limits)| {
            limits
                .iter()
                .map(|(id, key)| ClimitLimit {
                    id: (*id).to_owned(),
                    key: *key,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One parsed limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitSpec {
    pub permits: usize,
    pub queue: usize,
    pub timeout: Option<Duration>,
}

/// Parsed `climit.edn`: id -> spec, in file order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LimitTable {
    limits: BTreeMap<String, LimitSpec>,
}

impl LimitTable {
    /// Parse the EDN subset used by `resources/climit.edn`.
    ///
    /// # Errors
    ///
    /// Returns a message when the map, a keyword or an integer is malformed,
    /// or when an entry has no `:permits`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parser = Parser::new(text);
        parser.skip_trivia();
        parser.expect(b'{')?;
        let mut limits = BTreeMap::new();
        loop {
            parser.skip_trivia();
            if parser.consume(b'}') {
                break;
            }
            let id = parser.keyword()?;
            parser.skip_trivia();
            parser.expect(b'{')?;
            let mut fields = BTreeMap::new();
            loop {
                parser.skip_trivia();
                if parser.consume(b'}') {
                    break;
                }
                let key = parser.keyword()?;
                parser.skip_trivia();
                fields.insert(key, parser.integer()?);
            }
            limits.insert(id, spec_from_fields(&fields)?);
        }
        parser.skip_trivia();
        if parser.pos != parser.text.len() {
            return Err("trailing data after the limit map".to_owned());
        }
        Ok(Self { limits })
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

    /// The spec of one limit id.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&LimitSpec> {
        self.limits.get(id)
    }

    /// Number of configured limits.
    #[must_use]
    pub fn len(&self) -> usize {
        self.limits.len()
    }

    /// Whether the table is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.limits.is_empty()
    }
}

fn spec_from_fields(fields: &BTreeMap<String, i64>) -> Result<LimitSpec, String> {
    let permits = fields
        .get("permits")
        .copied()
        .ok_or_else(|| "limit without :permits".to_owned())?;
    let permits = usize::try_from(permits).map_err(|_| ":permits must be positive".to_owned())?;
    if permits == 0 {
        return Err(":permits must be positive".to_owned());
    }
    let queue = fields.get("queue").copied().unwrap_or(i64::MAX);
    let queue = usize::try_from(queue).unwrap_or(usize::MAX);
    let timeout = fields
        .get("timeout")
        .copied()
        .filter(|value| *value >= 0)
        .map(|value| Duration::from_millis(u64::try_from(value).unwrap_or(u64::MAX)));
    Ok(LimitSpec {
        permits,
        queue,
        timeout,
    })
}

/// One semaphore plus its waiting-slot accounting.
struct LimitState {
    permits: usize,
    queue: usize,
    timeout: Option<Duration>,
    semaphore: Arc<Semaphore>,
    waiting: AtomicUsize,
}

/// RAII permit plus the waiting counter it decrements.
struct LimitGuard {
    _permit: OwnedSemaphorePermit,
    state: Arc<LimitState>,
}

impl Drop for LimitGuard {
    fn drop(&mut self) {
        self.state.waiting.fetch_sub(1, Ordering::SeqCst);
    }
}

/// `(id, key)` -> semaphore cache.
pub struct ConcurrencyLimiter {
    table: LimitTable,
    registry: Mutex<Registry>,
    keepalive: Duration,
}

/// One cached semaphore plus the last time a request touched it.
struct Cached {
    state: Arc<LimitState>,
    last_used: Instant,
}

struct Registry {
    states: BTreeMap<String, Cached>,
    last_sweep: Instant,
}

impl Registry {
    fn sweep(&mut self, now: Instant, keepalive: Duration) {
        self.states.retain(|_, cached| {
            Arc::strong_count(&cached.state) > 1
                || now.saturating_duration_since(cached.last_used) < keepalive
        });
    }
}

/// `climit.edn` keeps each `(limit, key)` limiter for five idle minutes.
const DEFAULT_KEEPALIVE: Duration = Duration::from_secs(300);
/// How often unused buckets are reaped; capped so tests can use short values.
const MAX_SWEEP_INTERVAL: Duration = Duration::from_secs(60);

/// `app.rpc.climit/global-limits`, applied before the command's own ids.
const ROOT_LIMITS: [(&str, ClimitKey); 2] = [
    ("root/global", ClimitKey::Global),
    ("root/by-profile", ClimitKey::Profile),
];

impl ConcurrencyLimiter {
    /// Wrap a parsed table.
    #[must_use]
    pub fn new(table: LimitTable) -> Self {
        Self {
            table,
            registry: Mutex::new(Registry {
                states: BTreeMap::new(),
                last_sweep: Instant::now(),
            }),
            keepalive: DEFAULT_KEEPALIVE,
        }
    }

    /// Change how long an idle bucket stays cached.
    #[must_use]
    pub fn with_keepalive(mut self, keepalive: Duration) -> Self {
        self.keepalive = keepalive;
        self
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

    /// Acquire every limit in order, then run `body`.
    ///
    /// `root/global` and `root/by-profile` come first, mirroring
    /// `climit/wrap`'s `global-limits`; `limits` then holds the command's own
    /// ids in wrapping order. A `Profile` limit without an authenticated
    /// profile is skipped, which is the branch `climit/wrap` takes for
    /// `::auth false` commands.
    ///
    /// # Errors
    ///
    /// Returns a `:concurrency-limit` cause when a bucket is full or the wait
    /// times out, and whatever `body` returns otherwise.
    pub async fn scope<F>(
        &self,
        limits: &[ClimitLimit],
        profile_id: Option<Uuid>,
        body: F,
    ) -> Result<CommandResult, Cause>
    where
        F: Future<Output = Result<CommandResult, Cause>>,
    {
        let mut effective: Vec<(&str, ClimitKey)> = Vec::with_capacity(limits.len() + 2);
        effective.extend(ROOT_LIMITS.iter().map(|(id, key)| (*id, *key)));
        effective.extend(limits.iter().map(|limit| (limit.id.as_str(), limit.key)));

        let mut guards = Vec::with_capacity(effective.len());
        for (id, key) in effective {
            let Some(spec) = self.table.get(id) else {
                continue;
            };
            let key = match key {
                ClimitKey::Global => String::new(),
                ClimitKey::Profile => match profile_id {
                    Some(profile) => profile.to_string(),
                    None => continue,
                },
            };
            guards.push(self.acquire(id, &key, spec).await?);
        }
        let result = body.await;
        drop(guards);
        result
    }

    async fn acquire(&self, id: &str, key: &str, spec: &LimitSpec) -> Result<LimitGuard, Cause> {
        let state = self.state(id, key, spec);
        let waiting = state.waiting.fetch_add(1, Ordering::SeqCst) + 1;
        if waiting > state.permits.saturating_add(state.queue) {
            state.waiting.fetch_sub(1, Ordering::SeqCst);
            return Err(rejection("queue-full"));
        }
        let semaphore = Arc::clone(&state.semaphore);
        let acquired = match state.timeout {
            Some(timeout) => match tokio::time::timeout(timeout, semaphore.acquire_owned()).await {
                Ok(Ok(permit)) => Ok(permit),
                Ok(Err(_)) => Err("closed"),
                Err(_) => Err("timeout"),
            },
            None => semaphore.acquire_owned().await.map_err(|_| "closed"),
        };
        match acquired {
            Ok(permit) => Ok(LimitGuard {
                _permit: permit,
                state,
            }),
            Err(code) => {
                state.waiting.fetch_sub(1, Ordering::SeqCst);
                Err(rejection(code))
            }
        }
    }

    fn state(&self, id: &str, key: &str, spec: &LimitSpec) -> Arc<LimitState> {
        let cache_key = if key.is_empty() {
            id.to_owned()
        } else {
            format!("{id}/{key}")
        };
        let now = Instant::now();
        let mut registry = self
            .registry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let sweep_every = self.keepalive.min(MAX_SWEEP_INTERVAL);
        if now.saturating_duration_since(registry.last_sweep) >= sweep_every {
            registry.sweep(now, self.keepalive);
            registry.last_sweep = now;
        }
        if let Some(cached) = registry.states.get_mut(&cache_key) {
            cached.last_used = now;
            return Arc::clone(&cached.state);
        }
        let state = Arc::new(LimitState {
            permits: spec.permits,
            queue: spec.queue,
            timeout: spec.timeout,
            semaphore: Arc::new(Semaphore::new(spec.permits)),
            waiting: AtomicUsize::new(0),
        });
        registry.states.insert(
            cache_key,
            Cached {
                state: Arc::clone(&state),
                last_used: now,
            },
        );
        state
    }

    /// Number of cached buckets, for tests.
    #[cfg(test)]
    fn cached(&self) -> usize {
        self.registry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .states
            .len()
    }
}

fn rejection(code: &str) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("concurrency-limit")),
        (Value::kw("code"), Value::kw(code)),
        (
            Value::kw("hint"),
            Value::str("concurrency limit reached".to_owned()),
        ),
    ]))
}

/// Minimal EDN reader for the climit file: maps, keywords and integers.
struct Parser<'a> {
    text: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            text: source.as_bytes(),
            pos: 0,
        }
    }

    fn skip_trivia(&mut self) {
        while let Some(byte) = self.text.get(self.pos) {
            match byte {
                b' ' | b'\t' | b'\r' | b'\n' | b',' => self.pos += 1,
                b';' => {
                    while let Some(byte) = self.text.get(self.pos) {
                        self.pos += 1;
                        if *byte == b'\n' {
                            break;
                        }
                    }
                }
                _ => break,
            }
        }
    }

    fn consume(&mut self, expected: u8) -> bool {
        if self.text.get(self.pos) == Some(&expected) {
            self.pos += 1;
            return true;
        }
        false
    }

    fn expect(&mut self, expected: u8) -> Result<(), String> {
        if self.consume(expected) {
            Ok(())
        } else {
            Err(format!(
                "expected `{}` at byte {}",
                char::from(expected),
                self.pos
            ))
        }
    }

    fn keyword(&mut self) -> Result<String, String> {
        self.expect(b':')?;
        let start = self.pos;
        while let Some(byte) = self.text.get(self.pos) {
            if matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b',' | b'{' | b'}') {
                break;
            }
            self.pos += 1;
        }
        if self.pos == start {
            return Err(format!("empty keyword at byte {start}"));
        }
        String::from_utf8(self.text[start..self.pos].to_vec())
            .map_err(|_| "keyword is not UTF-8".to_owned())
    }

    fn integer(&mut self) -> Result<i64, String> {
        let start = self.pos;
        if self.text.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        while matches!(self.text.get(self.pos), Some(byte) if byte.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(format!("expected an integer at byte {start}"));
        }
        std::str::from_utf8(&self.text[start..self.pos])
            .map_err(|_| "integer is not UTF-8".to_owned())?
            .parse::<i64>()
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use super::*;

    fn table(text: &str) -> LimitTable {
        LimitTable::parse(text).expect("limit table parses")
    }

    fn ok_body() -> impl Future<Output = Result<CommandResult, Cause>> {
        std::future::ready(Ok(CommandResult::empty()))
    }

    fn code(cause: &Cause) -> Option<&str> {
        cause
            .data()
            .and_then(Value::as_map)
            .and_then(|data| data.get_kw("code"))
            .and_then(Value::as_keyword)
    }

    /// Hold one permit for `profile` until the returned sender fires.
    fn hold_permit(
        limiter: Arc<ConcurrencyLimiter>,
        limits: Vec<ClimitLimit>,
        profile: Option<Uuid>,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
        tokio::task::JoinHandle<Result<CommandResult, Cause>>,
    ) {
        let (started, wait_started) = tokio::sync::oneshot::channel();
        let (release, wait_release) = tokio::sync::oneshot::channel::<()>();
        let handle = tokio::spawn(async move {
            limiter
                .scope(&limits, profile, async move {
                    let _ = started.send(());
                    let _ = wait_release.await;
                    Ok(CommandResult::empty())
                })
                .await
        });
        (wait_started, release, handle)
    }

    #[test]
    fn parses_the_shipped_config() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("backend")
            .join("resources")
            .join("climit.edn");
        let table = LimitTable::from_file(&path.to_string_lossy())
            .expect("backend/resources/climit.edn parses");
        assert!(table.len() > 20, "shipped table has {}", table.len());

        let by_profile = table.get("update-file/by-profile").expect("update-file");
        assert_eq!(by_profile.permits, 1);
        assert_eq!(by_profile.queue, 5);
        assert_eq!(by_profile.timeout, None);

        let root = table.get("root/by-profile").expect("root");
        assert_eq!(root.permits, 10);
        assert_eq!(root.queue, 30);
        assert_eq!(root.timeout, Some(Duration::from_secs(30)));

        let snapshot = table
            .get("restore-file-snapshot/by-profile")
            .expect("snapshot");
        assert_eq!(snapshot.timeout, Some(Duration::from_secs(60)));
    }

    #[test]
    fn a_limit_without_permits_is_rejected() {
        let error = LimitTable::parse("{:root/global {:queue 1}}").unwrap_err();
        assert!(error.contains(":permits"), "{error}");

        let error = LimitTable::parse("{:root/global {:permits 0}}").unwrap_err();
        assert!(error.contains(":permits"), "{error}");
    }

    #[test]
    fn malformed_tails_are_rejected() {
        assert!(LimitTable::parse("{:root/global {:permits 1}} extra").is_err());
        assert!(LimitTable::parse("{:root/global {:permits }}").is_err());
    }

    #[test]
    fn command_limits_keep_the_wrapping_order() {
        assert_eq!(
            command_limits("update-file"),
            vec![
                ClimitLimit::global("update-file/global"),
                ClimitLimit::profile("update-file/by-profile"),
            ]
        );
        assert!(command_limits("get-file").is_empty());
    }

    fn collect_clj(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read_dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                collect_clj(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "clj") {
                out.push(path);
            }
        }
    }

    /// One `::climit/id` value: a keyword means one global bucket, and a
    /// vector is reversed like `get-limits` does.
    fn parse_limit_block(block: &str) -> Vec<(String, ClimitKey)> {
        if let Some(keyword) = block.strip_prefix(':') {
            let id: String = keyword
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '/'))
                .collect();
            return vec![(id, ClimitKey::Global)];
        }
        let mut limits = Vec::new();
        for part in block.split("[:").skip(1) {
            let id: String = part
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '/'))
                .collect();
            if id.is_empty() {
                continue;
            }
            let key = if part.contains("::rpc/profile-id") || part.contains("(:profile-id") {
                ClimitKey::Profile
            } else {
                ClimitKey::Global
            };
            limits.push((id, key));
        }
        if limits.len() > 1 {
            limits.reverse();
        }
        limits
    }

    fn clojure_limits() -> BTreeMap<String, Vec<(String, ClimitKey)>> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("backend")
            .join("src")
            .join("app")
            .join("rpc");
        let mut files = Vec::new();
        collect_clj(&root, &mut files);
        assert!(files.len() > 20, "found only {} clj files", files.len());

        let mut out = BTreeMap::new();
        for path in files {
            let text = std::fs::read_to_string(&path).expect("read clj");
            let lines: Vec<&str> = text.lines().collect();
            let mut command = None::<String>;
            let mut index = 0;
            while index < lines.len() {
                let line = lines[index];
                if let Some(pos) = line.find("(sv/defmethod ::") {
                    let rest = &line[pos + "(sv/defmethod ::".len()..];
                    command = Some(
                        rest.chars()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                            .collect(),
                    );
                }
                if let Some(pos) = line.find("::climit/id") {
                    let mut block = line[pos + "::climit/id".len()..].trim().to_owned();
                    while block.starts_with('[') && !block.contains("]]") && index + 1 < lines.len()
                    {
                        index += 1;
                        block.push(' ');
                        block.push_str(lines[index].trim());
                    }
                    let name = command
                        .clone()
                        .expect("climit/id without a preceding defmethod");
                    out.insert(name, parse_limit_block(&block));
                }
                index += 1;
            }
        }
        out
    }

    #[test]
    fn command_limits_match_the_clojure_metadata() {
        let expected = clojure_limits();
        let actual: BTreeMap<String, Vec<(String, ClimitKey)>> = COMMAND_LIMITS
            .iter()
            .map(|(name, limits)| {
                (
                    (*name).to_owned(),
                    limits
                        .iter()
                        .map(|(id, key)| ((*id).to_owned(), *key))
                        .collect(),
                )
            })
            .collect();
        assert_eq!(
            actual, expected,
            "COMMAND_LIMITS drifted from the Clojure ::climit/id metadata"
        );
    }

    #[tokio::test]
    async fn a_full_queue_is_rejected() {
        let limiter = Arc::new(ConcurrencyLimiter::new(table(
            "{:root/global {:permits 1 :queue 0}}",
        )));
        let (started, release, holder) = hold_permit(Arc::clone(&limiter), Vec::new(), None);
        started.await.expect("holder started");

        let cause = limiter
            .scope(&[], None, ok_body())
            .await
            .expect_err("the only permit is taken");
        assert_eq!(code(&cause), Some("queue-full"));

        release.send(()).expect("release");
        holder.await.expect("join").expect("holder completes");
    }

    #[tokio::test]
    async fn a_wait_that_times_out_is_rejected() {
        let limiter = Arc::new(ConcurrencyLimiter::new(table(
            "{:root/global {:permits 1 :queue 4 :timeout 5}}",
        )));
        let (started, release, holder) = hold_permit(Arc::clone(&limiter), Vec::new(), None);
        started.await.expect("holder started");

        let cause = limiter
            .scope(&[], None, ok_body())
            .await
            .expect_err("the wait exceeds the 5ms timeout");
        assert_eq!(code(&cause), Some("timeout"));

        release.send(()).expect("release");
        holder.await.expect("join").expect("holder completes");
    }

    #[tokio::test]
    async fn profile_limits_use_one_bucket_per_profile() {
        let limiter = Arc::new(ConcurrencyLimiter::new(table(
            "{:root/by-profile {:permits 1 :queue 0}}",
        )));
        let alice = Uuid::new_v4();
        let bob = Uuid::new_v4();
        let (started, release, holder) = hold_permit(Arc::clone(&limiter), Vec::new(), Some(alice));
        started.await.expect("alice started");

        let cause = limiter
            .scope(&[], Some(alice), ok_body())
            .await
            .expect_err("alice is already using her permit");
        assert_eq!(code(&cause), Some("queue-full"));

        limiter
            .scope(&[], Some(bob), ok_body())
            .await
            .expect("bob has his own permit");

        release.send(()).expect("release");
        holder.await.expect("join").expect("alice completes");
    }

    #[tokio::test]
    async fn command_limits_are_skipped_when_the_table_lacks_them() {
        let limiter = ConcurrencyLimiter::new(table("{:root/global {:permits 1}}"));
        limiter
            .scope(&[ClimitLimit::global("missing/global")], None, ok_body())
            .await
            .expect("a missing id is a no-op, like `get-config` returning nil");
    }

    #[tokio::test]
    async fn command_limits_apply_after_the_root_limits() {
        let limiter = Arc::new(ConcurrencyLimiter::new(table(
            "{:root/global {:permits 4}
              :update-file/global {:permits 1 :queue 0}}",
        )));
        let limits = vec![ClimitLimit::global("update-file/global")];
        let (started, release, holder) = hold_permit(Arc::clone(&limiter), limits.clone(), None);
        started.await.expect("holder started");

        let cause = limiter
            .scope(&limits, None, ok_body())
            .await
            .expect_err("the command bucket holds one permit");
        assert_eq!(code(&cause), Some("queue-full"));

        release.send(()).expect("release");
        holder.await.expect("join").expect("holder completes");
    }

    #[tokio::test]
    async fn idle_buckets_are_evicted_after_the_keepalive() {
        let limiter = ConcurrencyLimiter::new(table("{:root/by-profile {:permits 1 :queue 0}}"))
            .with_keepalive(Duration::from_millis(10));
        let alice = Uuid::new_v4();
        let bob = Uuid::new_v4();

        limiter
            .scope(&[], Some(alice), ok_body())
            .await
            .expect("alice");
        assert_eq!(limiter.cached(), 1);

        tokio::time::sleep(Duration::from_millis(30)).await;
        limiter.scope(&[], Some(bob), ok_body()).await.expect("bob");
        assert_eq!(limiter.cached(), 1, "alice's idle bucket should be gone");
    }

    #[tokio::test]
    async fn a_bucket_in_use_is_not_evicted() {
        let limiter = Arc::new(
            ConcurrencyLimiter::new(table("{:root/by-profile {:permits 1 :queue 0}}"))
                .with_keepalive(Duration::from_millis(10)),
        );
        let alice = Uuid::new_v4();
        let bob = Uuid::new_v4();
        let (started, release, holder) = hold_permit(Arc::clone(&limiter), Vec::new(), Some(alice));
        started.await.expect("alice started");

        tokio::time::sleep(Duration::from_millis(30)).await;
        limiter.scope(&[], Some(bob), ok_body()).await.expect("bob");
        assert_eq!(limiter.cached(), 2, "alice is still holding her permit");

        let cause = limiter
            .scope(&[], Some(alice), ok_body())
            .await
            .expect_err("alice's bucket survived the sweep");
        assert_eq!(code(&cause), Some("queue-full"));

        release.send(()).expect("release");
        holder.await.expect("join").expect("holder completes");
    }
}
