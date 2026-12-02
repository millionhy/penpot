//! Persist rejected RPC rate limits as `server_error_report` rows.
//!
//! `app.loggers.database/handle-rlimit-event` writes source 5 with a Transit
//! JSON report. The content keeps the keys the error-report list reads
//! (`~:hint`, `~:tenant`, `~:version`); the `context` and `value` strings
//! differ from Clojure's pprint layout.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use db::Database;
use httpclient::{HttpRequest, ReqwestTransport, SsrfPolicy, Transport};
use rpc::rlimit::{LimitSample, RateLimitEvent, RateLimitReporter, Strategy};

/// `source`/`version` column value for rate-limit rejections.
const SOURCE: i32 = 5;

/// Writes `server_error_report` rows behind the rate limiter.
pub struct PgRateLimitReporter {
    database: Database,
    host: String,
    tenant: String,
    public_uri: String,
    version: String,
}

impl PgRateLimitReporter {
    #[must_use]
    pub fn new(
        database: Database,
        host: impl Into<String>,
        tenant: impl Into<String>,
        public_uri: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        Self {
            database,
            host: host.into(),
            tenant: tenant.into(),
            public_uri: public_uri.into(),
            version: version.into(),
        }
    }
}

impl RateLimitReporter for PgRateLimitReporter {
    fn report(&self, event: RateLimitEvent) {
        let database = self.database.clone();
        let host = self.host.clone();
        let tenant = self.tenant.clone();
        let public_uri = self.public_uri.clone();
        let version = self.version.clone();
        tokio::spawn(async move {
            let content = report_json(&event, &host, &tenant, &public_uri, &version);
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

/// Fan-out used when both the database and mattermost are configured.
pub struct FanoutReporter {
    reporters: Vec<Arc<dyn RateLimitReporter>>,
}

impl FanoutReporter {
    #[must_use]
    pub fn new(reporters: Vec<Arc<dyn RateLimitReporter>>) -> Self {
        Self { reporters }
    }
}

impl RateLimitReporter for FanoutReporter {
    fn report(&self, event: RateLimitEvent) {
        for reporter in &self.reporters {
            reporter.report(event.clone());
        }
    }
}

/// `app.loggers.mattermost` for the `:error-report-webhook`.
///
/// Unlike the JVM logger this only runs when the webhook is configured.
pub struct MattermostRateLimitReporter {
    transport: Arc<ReqwestTransport>,
    webhook: String,
    tenant: String,
    host: String,
    public_uri: String,
    version: String,
}

impl MattermostRateLimitReporter {
    #[must_use]
    pub fn new(
        webhook: impl Into<String>,
        tenant: impl Into<String>,
        host: impl Into<String>,
        public_uri: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        Self {
            transport: Arc::new(ReqwestTransport::new(SsrfPolicy::unrestricted())),
            webhook: webhook.into(),
            tenant: tenant.into(),
            host: host.into(),
            public_uri: public_uri.into(),
            version: version.into(),
        }
    }
}

impl RateLimitReporter for MattermostRateLimitReporter {
    fn report(&self, event: RateLimitEvent) {
        let transport = Arc::clone(&self.transport);
        let webhook = self.webhook.clone();
        let text = mattermost_text(
            &event,
            &self.host,
            &self.tenant,
            &self.public_uri,
            &self.version,
        );
        tokio::spawn(async move {
            let request = HttpRequest {
                method: "POST".to_owned(),
                uri: webhook,
                headers: vec![("content-type".to_owned(), "application/json".to_owned())],
                body: serde_json::json!({ "text": text }).to_string(),
                timeout: Duration::from_secs(10),
            };
            match transport.send(request).await {
                Ok(response) if response.status == 200 => {}
                Ok(response) => {
                    tracing::warn!(
                        status = response.status,
                        "mattermost rejected the rlimit notice"
                    );
                }
                Err(error) => {
                    tracing::warn!(?error, "rlimit notice was not sent to mattermost");
                }
            }
        });
    }
}

fn report_json(
    event: &RateLimitEvent,
    host: &str,
    tenant: &str,
    public_uri: &str,
    version: &str,
) -> String {
    let hint = format!("Rate Limit Rejection: {} for {}", event.method, event.uid);
    let context = format!(
        "{{:backend/host \"{host}\", :backend/public-uri \"{public_uri}\", \
         :backend/tenant \"{tenant}\", :backend/version \"{version}\", \
         :rlimit/method \"{}\", :rlimit/uid \"{}\"}}",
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
        .map(|sample| sample_map(sample, None, false))
        .collect::<Vec<_>>();
    format!("[{}]", rows.join(" "))
}

/// The sample rows the mattermost `info` block prints.
///
/// `rlimit-event->report` keeps `::rlimit/method` in the rows it pprints
/// to mattermost, while the stored report drops it. The rows also carry
/// the internal limit config in Clojure; Rust keeps only the fields the
/// limiter tracks.
fn mattermost_samples(event: &RateLimitEvent) -> String {
    event
        .results
        .iter()
        .map(|sample| sample_map(sample, Some(&event.method), true))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One `(into (sorted-map) result)` map, with keys in sorted order.
fn sample_map(sample: &LimitSample, method: Option<&str>, pretty: bool) -> String {
    let mut fields = vec![format!(":rlimit/allowed {}", sample.allowed)];
    if let Some(method) = method {
        fields.push(format!(":rlimit/method :{method}"));
    }
    fields.push(format!(":rlimit/name :{}", sample.name));
    fields.push(format!(":rlimit/remaining {}", sample.remaining));
    fields.push(format!(":rlimit/reset {}", sample.reset_epoch_secs));
    fields.push(format!(
        ":rlimit/strategy :{}",
        strategy_name(sample.strategy)
    ));
    if pretty {
        format!("{{\n {}}}", fields.join(",\n "))
    } else {
        format!("{{{}}}", fields.join(", "))
    }
}

fn strategy_name(strategy: Strategy) -> &'static str {
    match strategy {
        Strategy::Window => "window",
        Strategy::Bucket => "bucket",
    }
}

/// `d/escape-markdown`: prefix Markdown special characters with a
/// backslash.
fn escape_markdown(value: &str) -> String {
    const SPECIAL: &str = "*_~`[]()>#+=-|{}.!@\\";
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        if SPECIAL.contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// `app.loggers.mattermost/send-mattermost-notification!` for an rlimit
/// report.
///
/// The rlimit report has no `:href` or `:frontend-version`, so neither
/// line appears; the `info` block is fenced like the Clojure template.
fn mattermost_text(
    event: &RateLimitEvent,
    host: &str,
    tenant: &str,
    public_uri: &str,
    version: &str,
) -> String {
    let base = public_uri.trim_end_matches('/');
    let mut text = format!(
        "#notification | {}\n{base}/dbg/error/{} \n\
         - host: #{host}\n- tenant: #{tenant}\n- origin: #rlimit\n",
        escape_markdown(&format!(
            "rlimit reject of {} for {}",
            event.method, event.uid
        )),
        event.id
    );
    if !version.is_empty() {
        let _ = writeln!(text, "- backend-version: `{version}`");
    }
    text.push_str("\n```\nRejected by:\n------------");
    if let Some(sample) = event.results.iter().find(|sample| !sample.allowed) {
        let _ = write!(
            text,
            "\nMethod:         {}\nLimit Name:     {}\nLimit Strategy: {}",
            event.method,
            sample.name,
            strategy_name(sample.strategy)
        );
    }
    let _ = write!(
        text,
        "\n\nResults & Config:\n-----------------\n{}\n```",
        mattermost_samples(event)
    );
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn report_keeps_the_keys_the_error_list_reads() {
        let event = RateLimitEvent {
            id: Uuid::new_v4(),
            method: "get-file".to_owned(),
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
        let parsed: serde_json::Value = serde_json::from_str(&report_json(
            &event,
            "penpot.local",
            "team",
            "https://penpot.test",
            "1.2.3",
        ))
        .expect("json");
        assert_eq!(
            parsed["~:hint"],
            "Rate Limit Rejection: get-file for 10.0.0.1"
        );
        assert_eq!(parsed["~:tenant"], "team");
        assert_eq!(parsed["~:version"], "1.2.3");
        assert_eq!(parsed["~:href"], "https://penpot.test");
        let context = parsed["~:context"].as_str().expect("context");
        assert!(context.starts_with("{:backend/host \"penpot.local\""));
        assert!(context.contains(":rlimit/uid \"10.0.0.1\""));
        assert!(parsed["~:value"]
            .as_str()
            .expect("value")
            .contains(":rlimit/strategy :window"));
    }

    #[test]
    fn mattermost_text_names_the_rejected_limit() {
        let event = RateLimitEvent {
            id: Uuid::nil(),
            method: "get-file".to_owned(),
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
        let text = mattermost_text(
            &event,
            "penpot.local",
            "team",
            "https://penpot.test/",
            "1.2.3",
        );
        assert!(
            text.starts_with("#notification | rlimit reject of get\\-file for 10\\.0\\.0\\.1\n")
        );
        assert!(text.contains("/dbg/error/00000000-0000-0000-0000-000000000000 \n"));
        assert!(text.contains("- host: #penpot.local"));
        assert!(text.contains("- tenant: #team"));
        assert!(text.contains("- origin: #rlimit"));
        assert!(text.contains("- backend-version: `1.2.3`"));
        assert!(!text.contains("- href:"));
        assert!(text.contains("```\nRejected by:\n------------"));
        assert!(text.contains("Method:         get-file"));
        assert!(text.contains("Limit Name:     get-file"));
        assert!(text.contains(":rlimit/method :get-file"));
        assert!(text.contains(":rlimit/strategy :window"));
        assert!(text.ends_with("```"));
    }

    #[test]
    fn mattermost_text_skips_a_blank_backend_version() {
        let event = RateLimitEvent {
            id: Uuid::nil(),
            method: "get-file".to_owned(),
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
        let text = mattermost_text(&event, "penpot.local", "team", "https://penpot.test", "");
        assert!(!text.contains("- backend-version:"));
    }
}
