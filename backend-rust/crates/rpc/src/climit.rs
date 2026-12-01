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
use std::time::Duration;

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
    states: Mutex<BTreeMap<String, Arc<LimitState>>>,
}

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
        let mut states = self
            .states
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(states.entry(cache_key).or_insert_with(|| {
            Arc::new(LimitState {
                permits: spec.permits,
                queue: spec.queue,
                timeout: spec.timeout,
                semaphore: Arc::new(Semaphore::new(spec.permits)),
                waiting: AtomicUsize::new(0),
            })
        }))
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
}
