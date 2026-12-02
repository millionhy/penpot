//! Redis-backed library summary cache (`redis-cache` flag).
//!
//! Mirrors `file-summary-cache-key` in `app.rpc.commands.files`: keys are
//! tenant scoped and every entry lives for 30 days.

use async_trait::async_trait;
use rpc::commands::libraries::SummaryCache;

/// Redis implementation of [`SummaryCache`].
pub struct RedisSummaryCache {
    connection: redis::aio::MultiplexedConnection,
}

impl RedisSummaryCache {
    pub async fn connect(uri: &str) -> Result<Self, redis::RedisError> {
        let client = redis::Client::open(uri)?;
        let connection = client.get_multiplexed_tokio_connection().await?;
        Ok(Self { connection })
    }
}

#[async_trait]
impl SummaryCache for RedisSummaryCache {
    async fn get(&self, key: &str) -> Result<Option<String>, String> {
        let mut connection = self.connection.clone();
        redis::cmd("GET")
            .arg(key)
            .query_async(&mut connection)
            .await
            .map_err(|error| error.to_string())
    }

    async fn set(&self, key: &str, value: &str, ttl_secs: u64) -> Result<(), String> {
        let mut connection = self.connection.clone();
        redis::cmd("SET")
            .arg(key)
            .arg(value)
            .arg("EX")
            .arg(ttl_secs)
            .query_async::<()>(&mut connection)
            .await
            .map_err(|error| error.to_string())
    }
}
