//! Persist rejected RPC rate limits as `server_error_report` rows.
//!
//! `app.loggers.database/handle-rlimit-event` writes source 5 with a Transit
//! JSON report. The content keeps the keys the error-report list reads
//! (`~:hint`, `~:tenant`, `~:version`); the `context` and `value` strings
//! differ from Clojure's pprint layout.

use db::Database;
use rpc::rlimit::{LimitSample, RateLimitEvent, RateLimitReporter, Strategy};

/// `source`/`version` column value for rate-limit rejections.
const SOURCE: i32 = 5;

/// Writes `server_error_report` rows behind the rate limiter.
pub struct PgRateLimitReporter {
    database: Database,
    tenant: String,
    public_uri: String,
    version: String,
}

impl PgRateLimitReporter {
    #[must_use]
    pub fn new(
        database: Database,
        tenant: impl Into<String>,
        public_uri: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        Self {
            database,
            tenant: tenant.into(),
            public_uri: public_uri.into(),
            version: version.into(),
        }
    }
}

impl RateLimitReporter for PgRateLimitReporter {
    fn report(&self, event: RateLimitEvent) {
        let database = self.database.clone();
        let tenant = self.tenant.clone();
        let public_uri = self.public_uri.clone();
        let version = self.version.clone();
        tokio::spawn(async move {
            let content = report_json(&event, &tenant, &public_uri, &version);
            let result = db::sqlx::query(
                "INSERT INTO server_error_report (id, source, version, content) \
                 VALUES ($1, $2, $3, $4::jsonb)",
            )
            .bind(event.id)
            .bind(SOURCE)
            .bind(SOURCE)
            .bind(content)
            .execute(database.pool())
            .await;
            if let Err(error) = result {
                tracing::warn!(%error, "rpc rlimit rejection was not persisted");
            }
        });
    }
}

fn report_json(event: &RateLimitEvent, tenant: &str, public_uri: &str, version: &str) -> String {
    let hint = format!("Rate Limit Rejection: {} for {}", event.method, event.uid);
    let context = format!(
        "{{:backend/public-uri \"{public_uri}\", :backend/tenant \"{tenant}\", \
         :backend/version \"{version}\", :rlimit/method \"{}\", :rlimit/uid \"{}\"}}",
        event.method, event.uid
    );
    serde_json::json!({
        "~:hint": hint,
        "~:context": context,
        "~:value": samples_string(&event.results),
        "~:tenant": tenant,
        "~:version": version,
        "~:href": public_uri,
    })
    .to_string()
}

fn samples_string(samples: &[LimitSample]) -> String {
    let rows = samples
        .iter()
        .map(|sample| {
            format!(
                "{{:rlimit/allowed {}, :rlimit/name :{}, :rlimit/remaining {}, \
                 :rlimit/reset {}, :rlimit/strategy :{}}}",
                sample.allowed,
                sample.name,
                sample.remaining,
                sample.reset_epoch_secs,
                strategy_name(sample.strategy),
            )
        })
        .collect::<Vec<_>>();
    format!("[{}]", rows.join(" "))
}

fn strategy_name(strategy: Strategy) -> &'static str {
    match strategy {
        Strategy::Window => "window",
        Strategy::Bucket => "bucket",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn report_keeps_the_keys_the_error_list_reads() {
        let event = RateLimitEvent {
            id: Uuid::new_v4(),
            method: "main.get-file".to_owned(),
            uid: "10.0.0.1".to_owned(),
            tenant: "team".to_owned(),
            results: vec![LimitSample {
                name: "get-file".to_owned(),
                strategy: Strategy::Window,
                allowed: false,
                remaining: 0,
                reset_epoch_secs: 1_700_000_000,
            }],
        };
        let parsed: serde_json::Value =
            serde_json::from_str(&report_json(&event, "team", "https://penpot.test", "1.2.3"))
                .expect("json");
        assert_eq!(
            parsed["~:hint"],
            "Rate Limit Rejection: main.get-file for 10.0.0.1"
        );
        assert_eq!(parsed["~:tenant"], "team");
        assert_eq!(parsed["~:version"], "1.2.3");
        assert_eq!(parsed["~:href"], "https://penpot.test");
        assert!(parsed["~:context"]
            .as_str()
            .expect("context")
            .contains(":rlimit/uid \"10.0.0.1\""));
        assert!(parsed["~:value"]
            .as_str()
            .expect("value")
            .contains(":rlimit/strategy :window"));
    }
}
