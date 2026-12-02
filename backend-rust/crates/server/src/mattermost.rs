//! Shared pieces of the mattermost error notices.
//!
//! `app.loggers.mattermost` escapes Markdown in the values a report
//! carries and posts `{"text": ...}` to `PENPOT_ERROR_REPORT_WEBHOOK`.

use std::sync::Arc;
use std::time::Duration;

use httpclient::{HttpRequest, ReqwestTransport, Transport};

/// `d/escape-markdown`: prefix Markdown special characters with a
/// backslash.
#[must_use]
pub fn escape_markdown(value: &str) -> String {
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

/// POST one notice in the background; a failure only logs.
pub fn spawn_notice(transport: Arc<ReqwestTransport>, webhook: String, text: String) {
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
                    "mattermost rejected the error notice"
                );
            }
            Err(error) => {
                tracing::warn!(?error, "error notice was not sent to mattermost");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_markdown_covers_the_clojure_regex() {
        assert_eq!(
            escape_markdown("get-file for 10.0.0.1"),
            "get\\-file for 10\\.0\\.0\\.1"
        );
        assert_eq!(escape_markdown("a_b*c`d"), "a\\_b\\*c\\`d");
        assert_eq!(escape_markdown(""), "");
    }
}
