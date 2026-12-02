//! `app.features.logical-deletion`: how long a deleted resource stays.
//!
//! Paid plans keep deleted files and snapshots longer than the global
//! `deletion-delay`: unlimited 30 days, enterprise/nitrate 90 days, unless the
//! plan is canceled or unpaid.

/// Milliseconds in one day.
pub const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// The team subscription `teams/get-team` derives from the owner's props.
///
/// The SQL fills `professional`/`active` defaults, so both fields are always
/// present in a parsed value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamSubscription {
    pub kind: String,
    pub status: String,
}

impl TeamSubscription {
    /// Parse the `jsonb_build_object(type, status)` text the SQL returns.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let value = serde_json::from_str::<serde_json::Value>(raw).ok()?;
        Some(Self {
            kind: value.get("type")?.as_str()?.to_owned(),
            status: value.get("status")?.as_str()?.to_owned(),
        })
    }

    /// `canceled` and `unpaid` fall back to the global delay.
    #[must_use]
    pub fn is_canceled(&self) -> bool {
        matches!(self.status.as_str(), "canceled" | "unpaid")
    }
}

/// `ldel/get-deletion-delay`.
#[must_use]
pub fn deletion_delay_ms(global_ms: i64, subscription: Option<&TeamSubscription>) -> i64 {
    let Some(subscription) = subscription else {
        return global_ms;
    };
    if subscription.is_canceled() {
        return global_ms;
    }
    match subscription.kind.as_str() {
        "unlimited" => 30 * DAY_MS,
        "enterprise" | "nitrate" => 90 * DAY_MS,
        _ => global_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(kind: &str, status: &str) -> TeamSubscription {
        TeamSubscription {
            kind: kind.to_owned(),
            status: status.to_owned(),
        }
    }

    #[test]
    fn paid_plans_keep_deleted_things_longer() {
        let global = 7 * DAY_MS;
        assert_eq!(deletion_delay_ms(global, None), global);
        assert_eq!(
            deletion_delay_ms(global, Some(&sub("unlimited", "active"))),
            30 * DAY_MS
        );
        assert_eq!(
            deletion_delay_ms(global, Some(&sub("enterprise", "active"))),
            90 * DAY_MS
        );
        assert_eq!(
            deletion_delay_ms(global, Some(&sub("nitrate", "active"))),
            90 * DAY_MS
        );
        assert_eq!(
            deletion_delay_ms(global, Some(&sub("unlimited", "canceled"))),
            global
        );
        assert_eq!(
            deletion_delay_ms(global, Some(&sub("enterprise", "unpaid"))),
            global
        );
        assert_eq!(
            deletion_delay_ms(global, Some(&sub("professional", "active"))),
            global
        );
    }

    #[test]
    fn subscription_json_requires_both_fields() {
        let raw = r#"{"type":"unlimited","status":"active"}"#;
        assert_eq!(
            TeamSubscription::parse(raw),
            Some(TeamSubscription {
                kind: "unlimited".to_owned(),
                status: "active".to_owned(),
            })
        );
        assert!(TeamSubscription::parse(r#"{"type":"unlimited"}"#).is_none());
        assert!(TeamSubscription::parse(r#"{"status":"active"}"#).is_none());
        assert!(TeamSubscription::parse("not json").is_none());
    }
}
