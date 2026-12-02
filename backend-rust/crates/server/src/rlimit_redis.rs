//! Redis-backed RPC rate-limit counters.
//!
//! Mirrors `app.rpc.rlimit`: one INCR key per fixed window and one hash per
//! token bucket. Keys keep the Clojure shape so both backends share counters
//! while a deployment runs both servers.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use rpc::rlimit::{
    bucket_key, truncated_epoch_millis, window_key, LimitSpec, RateCheck, RateLimitBackend,
    RateLimitKey,
};

const WINDOW_SCRIPT: &str = r"
local windowKey = KEYS[1]
local nreq = tonumber(ARGV[1])
local ttl = tonumber(ARGV[2])
local total = tonumber(redis.call('incr', windowKey))
redis.call('expire', windowKey, ttl)
local allowed = total <= nreq
local remaining = nreq - total
if remaining < 0 then
   remaining = 0
end
return {allowed and 1 or 0, remaining}
";

const BUCKET_SCRIPT: &str = r"
local tokensKey = KEYS[1]
local interval = tonumber(ARGV[1])
local rate = tonumber(ARGV[2])
local capacity = tonumber(ARGV[3])
local timestamp = tonumber(ARGV[4])
local requested = tonumber(ARGV[5] or 1)
local fillTime = capacity / (rate / interval)
local ttl = math.floor(fillTime * 2)
local lastTokens = tonumber(redis.call('hget', tokensKey, 'tokens'))
if lastTokens == nil then
  lastTokens = capacity
end
local lastRefreshed = tonumber(redis.call('hget', tokensKey, 'timestamp'))
if lastRefreshed == nil then
  lastRefreshed = 0
end
local delta = math.max(0, (timestamp - lastRefreshed) / interval)
local filled = math.min(capacity, lastTokens + math.floor(delta * rate))
local allowed = filled >= requested
local newTokens = filled
if allowed then
  newTokens = filled - requested
  redis.call('hset', tokensKey, 'tokens', newTokens, 'timestamp', timestamp)
end
redis.call('expire', tokensKey, ttl)
return {allowed and 1 or 0, newTokens}
";

/// Redis implementation of [`RateLimitBackend`].
pub struct RedisRateLimit {
    connection: redis::aio::MultiplexedConnection,
}

impl RedisRateLimit {
    /// Open a connection.
    ///
    /// # Errors
    ///
    /// Returns a Redis error when the URI is invalid or unreachable.
    pub async fn connect(uri: &str) -> Result<Self, redis::RedisError> {
        let client = redis::Client::open(uri)?;
        let connection = client.get_multiplexed_tokio_connection().await?;
        Ok(Self { connection })
    }
}

#[async_trait]
impl RateLimitBackend for RedisRateLimit {
    async fn check(
        &self,
        limits: &[LimitSpec],
        key: &RateLimitKey<'_>,
        now: SystemTime,
    ) -> Option<RateCheck> {
        let now_ms = system_millis(now);
        let mut retry_after: Option<Duration> = None;
        for limit in limits {
            let blocked = match limit {
                LimitSpec::Window {
                    name,
                    permits,
                    window,
                } => {
                    let redis_key = window_key(key, name, *window, now);
                    let reset = truncated_epoch_millis(now, *window)
                        + i64::try_from(window.as_millis()).unwrap_or(i64::MAX);
                    let ttl = (reset - now_ms).div_euclid(1000).max(0);
                    let mut connection = self.connection.clone();
                    let result = redis::Script::new(WINDOW_SCRIPT)
                        .key(redis_key)
                        .arg(*permits)
                        .arg(ttl)
                        .invoke_async::<(i64, i64)>(&mut connection)
                        .await;
                    match result {
                        Ok((0, _remaining)) => Some(Duration::from_millis(
                            u64::try_from(reset - now_ms).unwrap_or(0),
                        )),
                        Ok(_) => None,
                        Err(error) => {
                            tracing::warn!(
                                %error,
                                "redis unavailable, failing open on rlimit window"
                            );
                            return None;
                        }
                    }
                }
                LimitSpec::Bucket {
                    name,
                    capacity,
                    rate,
                    interval,
                } => {
                    let redis_key = bucket_key(key, name);
                    let interval_secs = interval.as_secs().max(1);
                    let now_secs = now_ms.div_euclid(1000);
                    let mut connection = self.connection.clone();
                    let result = redis::Script::new(BUCKET_SCRIPT)
                        .key(redis_key)
                        .arg(interval_secs)
                        .arg(*rate)
                        .arg(*capacity)
                        .arg(now_secs)
                        .arg(1)
                        .invoke_async::<(i64, i64)>(&mut connection)
                        .await;
                    match result {
                        Ok((0, remaining)) => {
                            let missing =
                                capacity.saturating_sub(u64::try_from(remaining).unwrap_or(0));
                            let wait_ms = interval
                                .as_millis()
                                .saturating_mul(u128::from(missing))
                                .div_ceil(u128::from(*rate).max(1));
                            Some(Duration::from_millis(
                                u64::try_from(wait_ms).unwrap_or(u64::MAX),
                            ))
                        }
                        Ok(_) => None,
                        Err(error) => {
                            tracing::warn!(
                                %error,
                                "redis unavailable, failing open on rlimit bucket"
                            );
                            return None;
                        }
                    }
                }
            };
            if let Some(wait) = blocked {
                retry_after = Some(retry_after.map_or(wait, |current| current.max(wait)));
            }
        }
        Some(
            retry_after.map_or(RateCheck::Allowed, |retry_after| RateCheck::Blocked {
                retry_after,
            }),
        )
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

#[cfg(test)]
mod tests {
    use super::*;
    use rpc::rlimit::{LimitTable, RateLimiter};
    use std::sync::Arc;

    fn redis_url() -> String {
        std::env::var("PENPOT_TEST_REDIS_URL")
            .unwrap_or_else(|_| "redis://127.0.0.1:6379/15".to_owned())
    }

    #[tokio::test]
    #[ignore = "requires PENPOT_TEST_REDIS_URL"]
    async fn two_limiters_share_one_redis_window() {
        let tenant = format!("test-{}", uuid::Uuid::new_v4());
        let table = LimitTable::parse("{:default [[:w :window \"1/m\"]]}").expect("table");
        let first = RateLimiter::with_backend(
            table.clone(),
            Arc::new(RedisRateLimit::connect(&redis_url()).await.expect("redis")),
            tenant.clone(),
        );
        let second = RateLimiter::with_backend(
            table,
            Arc::new(RedisRateLimit::connect(&redis_url()).await.expect("redis")),
            tenant,
        );
        assert!(first.check("main", "x", "subject").await.is_allowed());
        assert!(!second.check("main", "x", "subject").await.is_allowed());
    }

    #[tokio::test]
    #[ignore = "requires PENPOT_TEST_REDIS_URL"]
    async fn two_limiters_share_one_redis_bucket() {
        let tenant = format!("test-{}", uuid::Uuid::new_v4());
        let table = LimitTable::parse("{:default [[:b :bucket \"2/2/60s\"]]}").expect("table");
        let first = RateLimiter::with_backend(
            table.clone(),
            Arc::new(RedisRateLimit::connect(&redis_url()).await.expect("redis")),
            tenant.clone(),
        );
        let second = RateLimiter::with_backend(
            table,
            Arc::new(RedisRateLimit::connect(&redis_url()).await.expect("redis")),
            tenant,
        );
        assert!(first.check("main", "x", "subject").await.is_allowed());
        assert!(second.check("main", "x", "subject").await.is_allowed());
        assert!(!first.check("main", "x", "subject").await.is_allowed());
    }
}
