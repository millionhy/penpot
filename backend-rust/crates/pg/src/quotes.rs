//! `usage_quote` adapter for `rpc::quotes`.
//!
//! The four `sql:get-quotes-N` statements of `app.rpc.quotes` become one
//! query per scope: profile, team, project and file. Each returns the
//! largest matching `quote`, and `MAX(NULL)` folds an empty result to
//! `NULL`, which the caller reads as "use the configured fallback".

use async_trait::async_trait;
use rpc::quotes::{QuoteNotifier, QuoteReport, QuoteRequest, QuoteScope, QuoteStore, QuoteTarget};

const SQL_LIMIT_PROFILE: &str = "\
SELECT MAX(quote) AS quote
  FROM usage_quote
 WHERE target = $1
   AND profile_id = $2
   AND team_id IS NULL
   AND project_id IS NULL
   AND file_id IS NULL";

const SQL_LIMIT_TEAM: &str = "\
SELECT MAX(quote) AS quote
  FROM usage_quote
 WHERE target = $1
   AND ((team_id = $2 AND (profile_id = $3 OR profile_id IS NULL)) OR
        (profile_id = $3 AND team_id IS NULL
         AND project_id IS NULL AND file_id IS NULL))";

const SQL_LIMIT_PROJECT: &str = "\
SELECT MAX(quote) AS quote
  FROM usage_quote
 WHERE target = $1
   AND ((project_id = $2 AND (profile_id = $3 OR profile_id IS NULL)) OR
        (team_id = $4 AND (profile_id = $3 OR profile_id IS NULL)) OR
        (profile_id = $3 AND team_id IS NULL
         AND project_id IS NULL AND file_id IS NULL))";

const SQL_LIMIT_FILE: &str = "\
SELECT MAX(quote) AS quote
  FROM usage_quote
 WHERE target = $1
   AND ((file_id = $2 AND (profile_id = $3 OR profile_id IS NULL)) OR
        (project_id = $4 AND (profile_id = $3 OR profile_id IS NULL)) OR
        (team_id = $5 AND (profile_id = $3 OR profile_id IS NULL)) OR
        (profile_id = $3 AND team_id IS NULL
         AND project_id IS NULL AND file_id IS NULL))";

const SQL_TEAMS_PER_PROFILE: &str =
    "SELECT count(*) AS total FROM team_profile_rel WHERE profile_id = $1";

const SQL_ACCESS_TOKENS_PER_PROFILE: &str =
    "SELECT count(*) AS total FROM access_token WHERE profile_id = $1";

const SQL_PROJECTS_PER_TEAM: &str = "\
SELECT count(*) AS total
  FROM project AS p
 WHERE p.team_id = $1
   AND p.deleted_at IS NULL";

const SQL_FONT_VARIANTS_PER_TEAM: &str =
    "SELECT count(*) AS total FROM team_font_variant AS v WHERE v.team_id = $1";

const SQL_INVITATIONS_PER_TEAM: &str =
    "SELECT count(*) AS total FROM team_invitation WHERE team_id = $1";

const SQL_PROFILES_PER_TEAM: &str = "\
SELECT (SELECT count(*) FROM team_profile_rel WHERE team_id = $1) +
       (SELECT count(*) FROM team_invitation
         WHERE team_id = $2 AND valid_until > now()) AS total";

const SQL_FILES_PER_PROJECT: &str = "\
SELECT count(*) AS total
  FROM file AS f
 WHERE f.project_id = $1
   AND f.deleted_at IS NULL";

const SQL_COMMENT_THREADS_PER_FILE: &str =
    "SELECT count(*) AS total FROM comment_thread AS ct WHERE ct.file_id = $1";

const SQL_COMMENTS_PER_FILE: &str = "\
SELECT count(*) AS total
  FROM comment AS c
  JOIN comment_thread AS ct ON (ct.id = c.thread_id)
 WHERE ct.file_id = $1";

const SQL_SNAPSHOTS_PER_FILE: &str = "\
SELECT count(*) AS total
  FROM file_change AS fc
 WHERE fc.file_id = $1
   AND fc.created_by = 'user'
   AND fc.deleted_at IS NULL
   AND fc.data IS NOT NULL";

const SQL_SNAPSHOTS_PER_TEAM: &str = "\
SELECT count(*) AS total
  FROM file_change AS fc
  JOIN file AS f ON (f.id = fc.file_id)
  JOIN project AS p ON (p.id = f.project_id)
 WHERE p.team_id = $1
   AND fc.created_by = 'user'
   AND fc.deleted_at IS NULL
   AND fc.data IS NOT NULL";

const SQL_TEAM_ACCESS_REQUESTS_PER_TEAM: &str =
    "SELECT count(*) AS total FROM team_access_request AS tar WHERE tar.team_id = $1";

const SQL_TEAM_ACCESS_REQUESTS_PER_REQUESTER: &str =
    "SELECT count(*) AS total FROM team_access_request AS tar WHERE tar.requester_id = $1";

const SQL_UPLOAD_SESSIONS_PER_PROFILE: &str = "\
SELECT count(*) AS total
  FROM upload_session
 WHERE profile_id = $1
   AND deleted_at IS NULL";

const SQL_MEDIA_STORAGE_BYTES_PER_TEAM: &str = "\
SELECT COALESCE(SUM(so.size), 0) AS total
  FROM (
    SELECT fmo.media_id AS so_id
      FROM file_media_object AS fmo
      JOIN file AS f ON (f.id = fmo.file_id)
      JOIN project AS p ON (p.id = f.project_id)
     WHERE p.team_id = $1
       AND fmo.deleted_at IS NULL
       AND f.deleted_at IS NULL
    UNION
    SELECT fmo.thumbnail_id AS so_id
      FROM file_media_object AS fmo
      JOIN file AS f ON (f.id = fmo.file_id)
      JOIN project AS p ON (p.id = f.project_id)
     WHERE p.team_id = $2
       AND fmo.thumbnail_id IS NOT NULL
       AND fmo.deleted_at IS NULL
       AND f.deleted_at IS NULL
    UNION
    SELECT v.otf_file_id AS so_id
      FROM team_font_variant AS v
     WHERE v.team_id = $3
       AND v.otf_file_id IS NOT NULL
       AND v.deleted_at IS NULL
    UNION
    SELECT v.ttf_file_id AS so_id
      FROM team_font_variant AS v
     WHERE v.team_id = $4
       AND v.ttf_file_id IS NOT NULL
       AND v.deleted_at IS NULL
    UNION
    SELECT v.woff1_file_id AS so_id
      FROM team_font_variant AS v
     WHERE v.team_id = $5
       AND v.woff1_file_id IS NOT NULL
       AND v.deleted_at IS NULL
    UNION
    SELECT v.woff2_file_id AS so_id
      FROM team_font_variant AS v
     WHERE v.team_id = $6
       AND v.woff2_file_id IS NOT NULL
       AND v.deleted_at IS NULL
  ) AS refs
  JOIN storage_object AS so ON (so.id = refs.so_id)
 WHERE so.deleted_at IS NULL";

/// PostgreSQL-backed [`QuoteStore`].
#[derive(Debug, Clone)]
pub struct PgQuoteStore {
    database: db::Database,
}

impl PgQuoteStore {
    #[must_use]
    pub fn new(database: db::Database) -> Self {
        Self { database }
    }

    #[must_use]
    pub fn database(&self) -> &db::Database {
        &self.database
    }
}

fn usage_sql(target: QuoteTarget) -> &'static str {
    match target {
        QuoteTarget::TeamsPerProfile => SQL_TEAMS_PER_PROFILE,
        QuoteTarget::AccessTokensPerProfile => SQL_ACCESS_TOKENS_PER_PROFILE,
        QuoteTarget::ProjectsPerTeam => SQL_PROJECTS_PER_TEAM,
        QuoteTarget::FontVariantsPerTeam => SQL_FONT_VARIANTS_PER_TEAM,
        QuoteTarget::InvitationsPerTeam => SQL_INVITATIONS_PER_TEAM,
        QuoteTarget::ProfilesPerTeam => SQL_PROFILES_PER_TEAM,
        QuoteTarget::FilesPerProject => SQL_FILES_PER_PROJECT,
        QuoteTarget::CommentThreadsPerFile => SQL_COMMENT_THREADS_PER_FILE,
        QuoteTarget::CommentsPerFile => SQL_COMMENTS_PER_FILE,
        QuoteTarget::SnapshotsPerFile => SQL_SNAPSHOTS_PER_FILE,
        QuoteTarget::SnapshotsPerTeam => SQL_SNAPSHOTS_PER_TEAM,
        QuoteTarget::TeamAccessRequestsPerTeam => SQL_TEAM_ACCESS_REQUESTS_PER_TEAM,
        QuoteTarget::TeamAccessRequestsPerRequester => SQL_TEAM_ACCESS_REQUESTS_PER_REQUESTER,
        QuoteTarget::UploadSessionsPerProfile => SQL_UPLOAD_SESSIONS_PER_PROFILE,
        QuoteTarget::MediaStorageBytesPerTeam => SQL_MEDIA_STORAGE_BYTES_PER_TEAM,
    }
}

#[async_trait]
impl QuoteStore for PgQuoteStore {
    async fn limit(
        &self,
        target: QuoteTarget,
        request: &QuoteRequest,
    ) -> Result<Option<i64>, errors::Cause> {
        let profile = request.profile_id;
        let quote: Option<i64> = match target.scope() {
            QuoteScope::Profile => sqlx::query_scalar(SQL_LIMIT_PROFILE)
                .bind(target.as_str())
                .bind(profile)
                .fetch_one(self.database.pool())
                .await
                .map_err(db::map_sqlx)?,
            QuoteScope::Team => {
                let team = request
                    .team_id
                    .ok_or_else(|| missing_scope(target, "team-id"))?;
                sqlx::query_scalar(SQL_LIMIT_TEAM)
                    .bind(target.as_str())
                    .bind(team)
                    .bind(profile)
                    .fetch_one(self.database.pool())
                    .await
                    .map_err(db::map_sqlx)?
            }
            QuoteScope::Project => {
                let team = request
                    .team_id
                    .ok_or_else(|| missing_scope(target, "team-id"))?;
                let project = request
                    .project_id
                    .ok_or_else(|| missing_scope(target, "project-id"))?;
                sqlx::query_scalar(SQL_LIMIT_PROJECT)
                    .bind(target.as_str())
                    .bind(project)
                    .bind(profile)
                    .bind(team)
                    .fetch_one(self.database.pool())
                    .await
                    .map_err(db::map_sqlx)?
            }
            QuoteScope::File => {
                let team = request
                    .team_id
                    .ok_or_else(|| missing_scope(target, "team-id"))?;
                let project = request
                    .project_id
                    .ok_or_else(|| missing_scope(target, "project-id"))?;
                let file = request
                    .file_id
                    .ok_or_else(|| missing_scope(target, "file-id"))?;
                sqlx::query_scalar(SQL_LIMIT_FILE)
                    .bind(target.as_str())
                    .bind(file)
                    .bind(profile)
                    .bind(project)
                    .bind(team)
                    .fetch_one(self.database.pool())
                    .await
                    .map_err(db::map_sqlx)?
            }
        };
        Ok(quote.filter(|value| *value > 0))
    }

    async fn usage(
        &self,
        target: QuoteTarget,
        request: &QuoteRequest,
    ) -> Result<i64, errors::Cause> {
        let sql = usage_sql(target);
        let mut query = sqlx::query_scalar::<_, i64>(sql);
        match target {
            QuoteTarget::TeamsPerProfile
            | QuoteTarget::AccessTokensPerProfile
            | QuoteTarget::TeamAccessRequestsPerRequester
            | QuoteTarget::UploadSessionsPerProfile => {
                query = query.bind(request.profile_id);
            }
            QuoteTarget::ProjectsPerTeam
            | QuoteTarget::FontVariantsPerTeam
            | QuoteTarget::InvitationsPerTeam
            | QuoteTarget::FilesPerProject
            | QuoteTarget::CommentThreadsPerFile
            | QuoteTarget::CommentsPerFile
            | QuoteTarget::SnapshotsPerFile
            | QuoteTarget::SnapshotsPerTeam
            | QuoteTarget::TeamAccessRequestsPerTeam => {
                query = query.bind(scope_id(target, request)?);
            }
            QuoteTarget::ProfilesPerTeam => {
                let team = request
                    .team_id
                    .ok_or_else(|| missing_scope(target, "team-id"))?;
                query = query.bind(team).bind(team);
            }
            QuoteTarget::MediaStorageBytesPerTeam => {
                let team = request
                    .team_id
                    .ok_or_else(|| missing_scope(target, "team-id"))?;
                for _ in 0..6 {
                    query = query.bind(team);
                }
            }
        }
        query
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)
    }
}

fn scope_id(target: QuoteTarget, request: &QuoteRequest) -> Result<uuid::Uuid, errors::Cause> {
    let (value, name) = match target.scope() {
        QuoteScope::Profile => (Some(request.profile_id), "profile-id"),
        QuoteScope::Team => (request.team_id, "team-id"),
        QuoteScope::Project => (request.project_id, "project-id"),
        QuoteScope::File => (request.file_id, "file-id"),
    };
    value.ok_or_else(|| missing_scope(target, name))
}

fn missing_scope(target: QuoteTarget, name: &str) -> errors::Cause {
    errors::Cause::error(transit::Value::map([
        (transit::Value::kw("type"), transit::Value::kw("internal")),
        (
            transit::Value::kw("code"),
            transit::Value::kw("invalid-quote-definition"),
        ),
        (
            transit::Value::kw("hint"),
            transit::Value::str(format!("quote {} requires :{name}", target.as_str())),
        ),
    ]))
}

/// PostgreSQL-backed admin mail of `soft-quotes`.
#[derive(Debug, Clone)]
pub struct PgQuoteNotifier {
    database: db::Database,
    admins: Vec<String>,
    queue: String,
}

impl PgQuoteNotifier {
    #[must_use]
    pub fn new(database: db::Database, admins: Vec<String>, queue: String) -> Self {
        Self {
            database,
            admins,
            queue,
        }
    }
}

#[async_trait]
impl QuoteNotifier for PgQuoteNotifier {
    async fn notify(&self, report: &QuoteReport) -> Result<(), errors::Cause> {
        let Some(props) = notification_mail(report, &self.admins) else {
            return Ok(());
        };
        let now_ms = system_now_ms();
        let mut tx = self.database.begin().await?;
        crate::task::enqueue_quotes_notification(&mut tx, &props, &self.queue, now_ms)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// The subject and body of `send-notification!`. Upstream keeps a stray
/// `}` after the profile id; reproduce it for byte parity.
fn notification_mail(report: &QuoteReport, admins: &[String]) -> Option<transit::Value> {
    if admins.is_empty() {
        return None;
    }
    let id = |value: Option<uuid::Uuid>| value.map(|id| id.to_string()).unwrap_or_default();
    let subject = format!(
        "[quotes:notification]: max quote reached {}",
        report.target.as_str()
    );
    let body = format!(
        "- Param: profile-id '{}}}'\n\
         - Param: team-id '{}'\n\
         - Param: project-id '{}'\n\
         - Param: file-id '{}'\n\
         - Quote ID: '{}'\n\
         - Max: {}\n\
         - Total: {} (INCR {})\n",
        report.profile_id,
        id(report.team_id),
        id(report.project_id),
        id(report.file_id),
        report.target.as_str(),
        report.quote,
        report.total,
        report.incr
    );
    Some(transit::Value::map([
        (
            transit::Value::kw("to"),
            transit::Value::List(
                admins
                    .iter()
                    .map(|admin| transit::Value::str(admin.clone()))
                    .collect(),
            ),
        ),
        (transit::Value::kw("subject"), transit::Value::str(subject)),
        (transit::Value::kw("body"), transit::Value::str(body)),
    ]))
}

#[cfg(test)]
mod tests {
    use rpc::quotes::{QuoteReport, QuoteScope, QuoteTarget};
    use uuid::Uuid;

    use super::{notification_mail, usage_sql};

    #[test]
    fn every_target_has_a_usage_statement() {
        for target in QuoteTarget::ALL {
            let sql = usage_sql(target);
            assert!(sql.contains("$1"), "{} has no bind", target.as_str());
        }
    }

    #[test]
    fn scopes_match_the_reference_queries() {
        assert_eq!(QuoteTarget::TeamsPerProfile.scope(), QuoteScope::Profile);
        assert_eq!(QuoteTarget::ProjectsPerTeam.scope(), QuoteScope::Team);
        assert_eq!(QuoteTarget::FilesPerProject.scope(), QuoteScope::Project);
        assert_eq!(QuoteTarget::CommentsPerFile.scope(), QuoteScope::File);
    }

    #[test]
    fn notification_mail_matches_the_clojure_text() {
        let report = QuoteReport {
            target: QuoteTarget::CommentsPerFile,
            profile_id: Uuid::from_u128(1),
            team_id: Some(Uuid::from_u128(2)),
            project_id: None,
            file_id: Some(Uuid::from_u128(3)),
            quote: 10,
            total: 12,
            incr: 1,
        };
        let mail = notification_mail(&report, &["admin@example.com".to_owned()]).expect("mail");
        assert_eq!(
            mail.get_kw("subject").and_then(transit::Value::as_str),
            Some("[quotes:notification]: max quote reached comments-per-file")
        );
        let body = mail
            .get_kw("body")
            .and_then(transit::Value::as_str)
            .expect("body");
        assert!(body.contains("- Quote ID: 'comments-per-file'"));
        assert!(body.contains("- Max: 10"));
        assert!(body.contains("- Total: 12 (INCR 1)"));
        assert!(mail.get_kw("to").and_then(transit::Value::items).is_some());
        assert!(notification_mail(&report, &[]).is_none());
    }
}
