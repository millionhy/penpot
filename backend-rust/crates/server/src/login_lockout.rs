//! Redis-backed failed-login counter.
//!
//! Mirrors `app.auth.login-lockout`: one `count:window_start` value per
//! profile, updated through the same Lua script. Redis errors fail open.

use std::time::Duration;

use async_trait::async_trait;
use rpc::commands::auth::{LockoutState, LoginLockout};
use uuid::Uuid;

const KEY_PREFIX: &str = "penpot.login-lockout.";

const SCRIPT: &str = r"
local key = KEYS[1]
local threshold = tonumber(ARGV[1])
local window_ms = tonumber(ARGV[2])
local now_ms = tonumber(ARGV[3])
local window_sec = math.ceil(window_ms / 1000)

local val = redis.call('GET', key)
local count
local window_start

if val then
  local colon = string.find(val, ':')
  if colon then
    count = tonumber(string.sub(val, 1, colon - 1))
    window_start = tonumber(string.sub(val, colon + 1))
  else
    count = 0
    window_start = now_ms
  end
else
  count = 0
  window_start = now_ms
end

if (now_ms - window_start) > window_ms then
  count = 0
  window_start = now_ms
end

count = count + 1
redis.call('SET', key, count .. ':' .. window_start, 'EX', window_sec)

local locked = 0
local ttl = 0
if count >= threshold then
  locked = 1
  ttl = math.ceil((window_ms - (now_ms - window_start)) / 1000)
end

return {count, locked, ttl}
";

/// Redis implementation of [`LoginLockout`].
pub struct RedisLoginLockout {
    connection: redis::aio::MultiplexedConnection,
    threshold: i64,
    window_ms: i64,
}

impl RedisLoginLockout {
    /// Connect to Redis with a validated threshold and window.
    ///
    /// # Errors
    ///
    /// Returns a Redis error when the URI cannot be opened or the connection
    /// cannot be established.
    pub async fn connect(
        uri: &str,
        threshold: i64,
        window: Duration,
    ) -> Result<Self, redis::RedisError> {
        let client = redis::Client::open(uri)?;
        let connection = client.get_multiplexed_tokio_connection().await?;
        Ok(Self {
            connection,
            threshold,
            window_ms: i64::try_from(window.as_millis()).unwrap_or(i64::MAX),
        })
    }

    fn key(profile_id: Uuid) -> String {
        format!("{KEY_PREFIX}{profile_id}")
    }
}

#[async_trait]
impl LoginLockout for RedisLoginLockout {
    async fn locked(&self, profile_id: Uuid) -> LockoutState {
        let mut connection = self.connection.clone();
        let value = redis::cmd("GET")
            .arg(Self::key(profile_id))
            .query_async::<Option<String>>(&mut connection)
            .await;
        match value {
            Ok(value) => parse_state(value.as_deref(), self.window_ms, now_ms(), self.threshold),
            Err(error) => {
                tracing::warn!(%error, "redis unavailable, failing open on lockout check");
                LockoutState::default()
            }
        }
    }

    async fn record_failure(&self, profile_id: Uuid) -> Option<LockoutState> {
        let mut connection = self.connection.clone();
        let result = redis::Script::new(SCRIPT)
            .key(Self::key(profile_id))
            .arg(self.threshold)
            .arg(self.window_ms)
            .arg(now_ms())
            .invoke_async::<(i64, i64, i64)>(&mut connection)
            .await;
        match result {
            Ok((_count, locked, ttl)) => Some(LockoutState {
                locked: locked == 1,
                ttl: (locked == 1).then_some(ttl.max(0)),
            }),
            Err(error) => {
                tracing::warn!(%error, "redis unavailable, failing open on login lockout");
                None
            }
        }
    }

    async fn clear(&self, profile_id: Uuid) {
        let mut connection = self.connection.clone();
        let result = redis::cmd("DEL")
            .arg(Self::key(profile_id))
            .query_async::<i64>(&mut connection)
            .await;
        if let Err(error) = result {
            tracing::warn!(%error, "redis unavailable, failed to clear login lockout");
        }
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn parse_state(value: Option<&str>, window_ms: i64, now_ms: i64, threshold: i64) -> LockoutState {
    let Some(value) = value else {
        return LockoutState::default();
    };
    let Some((count, start)) = value.split_once(':') else {
        return LockoutState::default();
    };
    let (Ok(count), Ok(start)) = (count.parse::<i64>(), start.parse::<i64>()) else {
        return LockoutState::default();
    };
    if start + window_ms <= now_ms || count < threshold {
        return LockoutState::default();
    }
    let ttl_ms = (window_ms - (now_ms - start)).max(0);
    LockoutState {
        locked: true,
        ttl: Some((ttl_ms + 999) / 1000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locked_window_reports_the_remaining_seconds() {
        assert_eq!(
            parse_state(Some("5:0"), 60_000, 1_500, 5),
            LockoutState {
                locked: true,
                ttl: Some(59)
            }
        );
    }

    #[test]
    fn an_expired_or_malformed_window_is_not_locked() {
        assert_eq!(
            parse_state(Some("5:0"), 1_000, 1_000, 5),
            LockoutState::default()
        );
        assert_eq!(
            parse_state(Some("garbage"), 1_000, 0, 5),
            LockoutState::default()
        );
        assert_eq!(
            parse_state(Some("4:0"), 60_000, 0, 5),
            LockoutState::default()
        );
    }
}
