//! `app.rpc.quotes`: per-target usage checks against `usage_quote`.
//!
//! A `usage_quote` row narrows one target limit to a profile, team,
//! project or file. Clojure loads every matching row and keeps the
//! largest `quote`; when no row has a positive value the configured
//! `PENPOT_QUOTES_<TARGET>` fallback applies, which is unlimited unless
//! set. The check runs only when the `quotes` flag is on, and
//! `soft-quotes` downgrades a failure to a warning plus the admin mail
//! of `send-notification!`, when a notifier is wired.

use std::sync::Arc;

use async_trait::async_trait;
use errors::Cause;
use transit::Value;
use uuid::Uuid;

/// `Integer/MAX_VALUE` of the Clojure fallbacks: no limit.
pub const UNLIMITED: i64 = i64::MAX;

/// `quotes-media-storage-bytes-per-team` default: 20 GiB.
pub const DEFAULT_MEDIA_STORAGE_BYTES: i64 = 20 * 1024 * 1024 * 1024;

/// Every `check-quote` method of `app.rpc.quotes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum QuoteTarget {
    TeamsPerProfile,
    AccessTokensPerProfile,
    ProjectsPerTeam,
    FontVariantsPerTeam,
    InvitationsPerTeam,
    ProfilesPerTeam,
    FilesPerProject,
    CommentThreadsPerFile,
    CommentsPerFile,
    SnapshotsPerFile,
    SnapshotsPerTeam,
    TeamAccessRequestsPerTeam,
    TeamAccessRequestsPerRequester,
    UploadSessionsPerProfile,
    MediaStorageBytesPerTeam,
}

/// Which `usage_quote` columns the target looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteScope {
    Profile,
    Team,
    Project,
    File,
}

impl QuoteTarget {
    /// All targets, in the order `quotes.clj` defines them.
    pub const ALL: [QuoteTarget; 15] = [
        QuoteTarget::TeamsPerProfile,
        QuoteTarget::AccessTokensPerProfile,
        QuoteTarget::ProjectsPerTeam,
        QuoteTarget::FontVariantsPerTeam,
        QuoteTarget::InvitationsPerTeam,
        QuoteTarget::ProfilesPerTeam,
        QuoteTarget::FilesPerProject,
        QuoteTarget::CommentThreadsPerFile,
        QuoteTarget::CommentsPerFile,
        QuoteTarget::SnapshotsPerFile,
        QuoteTarget::SnapshotsPerTeam,
        QuoteTarget::TeamAccessRequestsPerTeam,
        QuoteTarget::TeamAccessRequestsPerRequester,
        QuoteTarget::UploadSessionsPerProfile,
        QuoteTarget::MediaStorageBytesPerTeam,
    ];

    /// The `usage_quote.target` value and the config key suffix.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            QuoteTarget::TeamsPerProfile => "teams-per-profile",
            QuoteTarget::AccessTokensPerProfile => "access-tokens-per-profile",
            QuoteTarget::ProjectsPerTeam => "projects-per-team",
            QuoteTarget::FontVariantsPerTeam => "font-variants-per-team",
            QuoteTarget::InvitationsPerTeam => "invitations-per-team",
            QuoteTarget::ProfilesPerTeam => "profiles-per-team",
            QuoteTarget::FilesPerProject => "files-per-project",
            QuoteTarget::CommentThreadsPerFile => "comment-threads-per-file",
            QuoteTarget::CommentsPerFile => "comments-per-file",
            QuoteTarget::SnapshotsPerFile => "snapshots-per-file",
            QuoteTarget::SnapshotsPerTeam => "snapshots-per-team",
            QuoteTarget::TeamAccessRequestsPerTeam => "team-access-requests-per-team",
            QuoteTarget::TeamAccessRequestsPerRequester => "team-access-requests-per-requester",
            QuoteTarget::UploadSessionsPerProfile => "upload-sessions-per-profile",
            QuoteTarget::MediaStorageBytesPerTeam => "media-storage-bytes-per-team",
        }
    }

    /// The columns `sql:get-quotes-N` reads for this target.
    #[must_use]
    pub const fn scope(self) -> QuoteScope {
        match self {
            QuoteTarget::TeamsPerProfile
            | QuoteTarget::AccessTokensPerProfile
            | QuoteTarget::TeamAccessRequestsPerRequester
            | QuoteTarget::UploadSessionsPerProfile => QuoteScope::Profile,
            QuoteTarget::ProjectsPerTeam
            | QuoteTarget::FontVariantsPerTeam
            | QuoteTarget::InvitationsPerTeam
            | QuoteTarget::ProfilesPerTeam
            | QuoteTarget::SnapshotsPerTeam
            | QuoteTarget::TeamAccessRequestsPerTeam
            | QuoteTarget::MediaStorageBytesPerTeam => QuoteScope::Team,
            QuoteTarget::FilesPerProject => QuoteScope::Project,
            QuoteTarget::CommentThreadsPerFile
            | QuoteTarget::CommentsPerFile
            | QuoteTarget::SnapshotsPerFile => QuoteScope::File,
        }
    }

    /// `(cf/get :quotes-<target> ...)` fallback.
    #[must_use]
    pub const fn default_limit(self) -> i64 {
        match self {
            QuoteTarget::MediaStorageBytesPerTeam => DEFAULT_MEDIA_STORAGE_BYTES,
            _ => UNLIMITED,
        }
    }
}

/// The identifiers one check needs. Unused fields stay `None` so the
/// store can bind them as `NULL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuoteRequest {
    pub profile_id: Uuid,
    pub team_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
    pub file_id: Option<Uuid>,
    pub incr: i64,
}

impl QuoteRequest {
    /// One unit for a profile-scoped check.
    #[must_use]
    pub const fn new(profile_id: Uuid) -> Self {
        Self {
            profile_id,
            team_id: None,
            project_id: None,
            file_id: None,
            incr: 1,
        }
    }

    #[must_use]
    pub const fn with_team(mut self, team_id: Uuid) -> Self {
        self.team_id = Some(team_id);
        self
    }

    #[must_use]
    pub const fn with_project(mut self, project_id: Uuid) -> Self {
        self.project_id = Some(project_id);
        self
    }

    #[must_use]
    pub const fn with_file(mut self, file_id: Uuid) -> Self {
        self.file_id = Some(file_id);
        self
    }

    #[must_use]
    pub const fn with_incr(mut self, incr: i64) -> Self {
        self.incr = incr;
        self
    }
}

/// The two reads of `generic-check!`.
#[async_trait]
pub trait QuoteStore: Send + Sync {
    /// Largest positive `usage_quote.quote` for the target and scope.
    async fn limit(
        &self,
        target: QuoteTarget,
        request: &QuoteRequest,
    ) -> Result<Option<i64>, Cause>;

    /// The current usage count (`sql:get-<target>`), or the summed
    /// storage bytes for the media target.
    async fn usage(&self, target: QuoteTarget, request: &QuoteRequest) -> Result<i64, Cause>;
}

/// What `check` decided, so callers can log the soft case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteCheck {
    /// `total + incr <= quote`.
    Passed,
    /// Over the limit under `soft-quotes`; the command continues.
    SoftLimit { quote: i64, total: i64 },
}

/// The fields `send-notification!` logs and mails to admins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuoteReport {
    pub target: QuoteTarget,
    pub profile_id: Uuid,
    pub team_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
    pub file_id: Option<Uuid>,
    pub quote: i64,
    pub total: i64,
    pub incr: i64,
}

/// `send-notification!`: queued only under `soft-quotes`.
#[async_trait]
pub trait QuoteNotifier: Send + Sync {
    /// Queue the admin mail. A failure is logged by the checker and does
    /// not turn a soft limit into a failed command.
    async fn notify(&self, report: &QuoteReport) -> Result<(), Cause>;
}

/// Runs `generic-check!` against a [`QuoteStore`].
pub struct QuoteChecker {
    store: Arc<dyn QuoteStore>,
    soft: bool,
    limits: Vec<(QuoteTarget, i64)>,
    notifier: Option<Arc<dyn QuoteNotifier>>,
}

impl QuoteChecker {
    #[must_use]
    pub fn new(store: Arc<dyn QuoteStore>) -> Self {
        Self {
            store,
            soft: false,
            limits: Vec::new(),
            notifier: None,
        }
    }

    /// `soft-quotes`: log the failure instead of raising.
    #[must_use]
    pub fn with_soft(mut self, soft: bool) -> Self {
        self.soft = soft;
        self
    }

    /// Override the fallback of one target with the config value.
    #[must_use]
    pub fn with_limit(mut self, target: QuoteTarget, limit: i64) -> Self {
        self.limits.push((target, limit));
        self
    }

    /// Wire the admin mail of `send-notification!`.
    #[must_use]
    pub fn with_notifier(mut self, notifier: Arc<dyn QuoteNotifier>) -> Self {
        self.notifier = Some(notifier);
        self
    }

    fn fallback(&self, target: QuoteTarget) -> i64 {
        self.limits
            .iter()
            .rev()
            .find(|(candidate, _)| *candidate == target)
            .map_or_else(|| target.default_limit(), |(_, limit)| *limit)
    }

    /// `check-quote` → `generic-check!` for one target.
    ///
    /// # Errors
    ///
    /// `:internal/:invalid-quote-definition` when a scope id is missing,
    /// or `:restriction/:max-quote-reached` when the count exceeds the
    /// limit and `soft-quotes` is off.
    pub async fn check(
        &self,
        target: QuoteTarget,
        request: &QuoteRequest,
    ) -> Result<QuoteCheck, Cause> {
        if !scope_complete(target, request) {
            return Err(invalid_definition(target));
        }
        let limit = self
            .store
            .limit(target, request)
            .await?
            .unwrap_or_else(|| self.fallback(target));
        let total = self.store.usage(target, request).await?;
        if total.saturating_add(request.incr) > limit {
            if self.soft {
                tracing::warn!(
                    target = target.as_str(),
                    profile_id = %request.profile_id,
                    team_id = ?request.team_id,
                    project_id = ?request.project_id,
                    file_id = ?request.file_id,
                    quote = limit,
                    total,
                    incr = request.incr,
                    "max quote reached"
                );
                let report = QuoteReport {
                    target,
                    profile_id: request.profile_id,
                    team_id: request.team_id,
                    project_id: request.project_id,
                    file_id: request.file_id,
                    quote: limit,
                    total,
                    incr: request.incr,
                };
                if let Some(notifier) = &self.notifier {
                    if let Err(error) = notifier.notify(&report).await {
                        tracing::warn!(
                            target = target.as_str(),
                            error = ?error,
                            "quote notification failed"
                        );
                    }
                }
                return Ok(QuoteCheck::SoftLimit {
                    quote: limit,
                    total,
                });
            }
            return Err(max_quote_reached(target, limit, total));
        }
        Ok(QuoteCheck::Passed)
    }
}

fn scope_complete(target: QuoteTarget, request: &QuoteRequest) -> bool {
    match target.scope() {
        QuoteScope::Profile => true,
        QuoteScope::Team => request.team_id.is_some(),
        QuoteScope::Project => request.project_id.is_some() && request.team_id.is_some(),
        QuoteScope::File => {
            request.file_id.is_some() && request.project_id.is_some() && request.team_id.is_some()
        }
    }
}

fn invalid_definition(target: QuoteTarget) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("internal")),
        (Value::kw("code"), Value::kw("invalid-quote-definition")),
        (
            Value::kw("hint"),
            Value::str("found invalid data for quote schema"),
        ),
        (Value::kw("quote"), Value::str(target.as_str())),
    ]))
}

fn max_quote_reached(target: QuoteTarget, quote: i64, count: i64) -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("restriction")),
        (Value::kw("code"), Value::kw("max-quote-reached")),
        (Value::kw("target"), Value::str(target.as_str())),
        (Value::kw("quote"), Value::Integer(quote)),
        (Value::kw("count"), Value::Integer(count)),
    ]))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct FakeStore {
        limit: Mutex<Option<i64>>,
        usage: Mutex<i64>,
        seen: Mutex<Vec<(QuoteTarget, QuoteRequest)>>,
    }

    #[async_trait]
    impl QuoteStore for FakeStore {
        async fn limit(
            &self,
            target: QuoteTarget,
            request: &QuoteRequest,
        ) -> Result<Option<i64>, Cause> {
            self.seen.lock().unwrap().push((target, *request));
            Ok(*self.limit.lock().unwrap())
        }

        async fn usage(&self, _target: QuoteTarget, _request: &QuoteRequest) -> Result<i64, Cause> {
            Ok(*self.usage.lock().unwrap())
        }
    }

    fn profile() -> Uuid {
        Uuid::from_u128(7)
    }

    #[derive(Default)]
    struct FakeNotifier {
        reports: Mutex<Vec<QuoteReport>>,
    }

    #[async_trait]
    impl QuoteNotifier for FakeNotifier {
        async fn notify(&self, report: &QuoteReport) -> Result<(), Cause> {
            self.reports.lock().unwrap().push(*report);
            Ok(())
        }
    }

    #[tokio::test]
    async fn row_limit_allows_the_last_unit_and_rejects_the_next() {
        let store = Arc::new(FakeStore::default());
        *store.limit.lock().unwrap() = Some(3);
        *store.usage.lock().unwrap() = 2;
        let checker = QuoteChecker::new(store.clone());
        let request = QuoteRequest::new(profile());

        assert_eq!(
            checker
                .check(QuoteTarget::TeamsPerProfile, &request)
                .await
                .unwrap(),
            QuoteCheck::Passed
        );

        *store.usage.lock().unwrap() = 3;
        let cause = checker
            .check(QuoteTarget::TeamsPerProfile, &request)
            .await
            .unwrap_err();
        let data = cause.data().expect("ex-data");
        assert_eq!(
            data.get_kw("code").and_then(Value::as_keyword),
            Some("max-quote-reached")
        );
        assert_eq!(
            data.get_kw("target").and_then(Value::as_str),
            Some("teams-per-profile")
        );
        assert_eq!(data.get_kw("quote").and_then(Value::as_i64), Some(3));
        assert_eq!(data.get_kw("count").and_then(Value::as_i64), Some(3));
    }

    #[tokio::test]
    async fn missing_row_falls_back_to_the_configured_limit() {
        let store = Arc::new(FakeStore::default());
        *store.usage.lock().unwrap() = 1_000_000;
        let unlimited = QuoteChecker::new(store.clone());
        assert_eq!(
            unlimited
                .check(
                    QuoteTarget::ProjectsPerTeam,
                    &QuoteRequest::new(profile()).with_team(Uuid::from_u128(1)),
                )
                .await
                .unwrap(),
            QuoteCheck::Passed
        );

        let capped = QuoteChecker::new(store.clone()).with_limit(QuoteTarget::ProjectsPerTeam, 10);
        let cause = capped
            .check(
                QuoteTarget::ProjectsPerTeam,
                &QuoteRequest::new(profile()).with_team(Uuid::from_u128(1)),
            )
            .await
            .unwrap_err();
        assert_eq!(
            cause
                .data()
                .and_then(|data| data.get_kw("quote"))
                .and_then(Value::as_i64),
            Some(10)
        );
    }

    #[tokio::test]
    async fn soft_quotes_report_instead_of_raising() {
        let store = Arc::new(FakeStore::default());
        *store.limit.lock().unwrap() = Some(1);
        *store.usage.lock().unwrap() = 5;
        let checker = QuoteChecker::new(store).with_soft(true);
        assert_eq!(
            checker
                .check(
                    QuoteTarget::AccessTokensPerProfile,
                    &QuoteRequest::new(profile()),
                )
                .await
                .unwrap(),
            QuoteCheck::SoftLimit { quote: 1, total: 5 }
        );
    }

    #[tokio::test]
    async fn soft_quotes_queue_one_admin_notification() {
        let store = Arc::new(FakeStore::default());
        *store.limit.lock().unwrap() = Some(1);
        *store.usage.lock().unwrap() = 5;
        let notifier = Arc::new(FakeNotifier::default());
        let checker = QuoteChecker::new(store)
            .with_soft(true)
            .with_notifier(notifier.clone());
        let request = QuoteRequest::new(profile()).with_team(Uuid::from_u128(3));

        assert_eq!(
            checker
                .check(QuoteTarget::ProjectsPerTeam, &request)
                .await
                .unwrap(),
            QuoteCheck::SoftLimit { quote: 1, total: 5 }
        );

        let reports = notifier.reports.lock().unwrap();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].target, QuoteTarget::ProjectsPerTeam);
        assert_eq!(reports[0].profile_id, profile());
        assert_eq!(reports[0].team_id, Some(Uuid::from_u128(3)));
        assert_eq!(reports[0].quote, 1);
        assert_eq!(reports[0].total, 5);
        assert_eq!(reports[0].incr, 1);
    }

    #[tokio::test]
    async fn hard_quotes_do_not_queue_a_notification() {
        let store = Arc::new(FakeStore::default());
        *store.limit.lock().unwrap() = Some(1);
        *store.usage.lock().unwrap() = 5;
        let notifier = Arc::new(FakeNotifier::default());
        let checker = QuoteChecker::new(store).with_notifier(notifier.clone());

        assert!(checker
            .check(
                QuoteTarget::AccessTokensPerProfile,
                &QuoteRequest::new(profile()),
            )
            .await
            .is_err());
        assert!(notifier.reports.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn missing_scope_ids_fail_as_invalid_definition() {
        let store = Arc::new(FakeStore::default());
        let checker = QuoteChecker::new(store.clone());
        for (target, request) in [
            (QuoteTarget::ProjectsPerTeam, QuoteRequest::new(profile())),
            (
                QuoteTarget::FilesPerProject,
                QuoteRequest::new(profile()).with_team(Uuid::from_u128(1)),
            ),
            (
                QuoteTarget::CommentsPerFile,
                QuoteRequest::new(profile())
                    .with_team(Uuid::from_u128(1))
                    .with_project(Uuid::from_u128(2)),
            ),
        ] {
            let cause = checker.check(target, &request).await.unwrap_err();
            assert_eq!(
                cause
                    .data()
                    .and_then(|data| data.get_kw("code"))
                    .and_then(Value::as_keyword),
                Some("invalid-quote-definition")
            );
        }
        assert!(store.seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn media_default_is_twenty_gibibytes() {
        assert_eq!(
            QuoteTarget::MediaStorageBytesPerTeam.default_limit(),
            21_474_836_480
        );
        assert_eq!(QuoteTarget::TeamsPerProfile.default_limit(), i64::MAX);
    }
}
