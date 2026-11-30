//! PostgreSQL adapter for the `telemetry` event buffer.

use async_trait::async_trait;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;
use worker::{
    LegacyStats, ServiceError, TelemetryEvent, TelemetryLegacyTasks, TelemetryTasks,
    TELEMETRY_BATCH_SIZE,
};

const SQL_GC: &str = "DELETE FROM audit_log \
     WHERE source LIKE 'telemetry:%' \
       AND created_at < now() - interval '7 days'";

const SQL_FETCH: &str = "SELECT id, name, type, source, \
        (extract(epoch FROM COALESCE(tracked_at, created_at)) * 1000)::bigint AS tracked_at_ms, \
        profile_id, \
        COALESCE(props, '{}'::jsonb) AS props, \
        COALESCE(context, '{}'::jsonb) AS context \
   FROM audit_log \
  WHERE source LIKE 'telemetry:%' \
  ORDER BY created_at ASC \
  LIMIT $1";

const SQL_DELETE: &str = "DELETE FROM audit_log WHERE id = ANY($1)";

const SQL_INSTANCE_ID: &str = "SELECT content FROM server_prop WHERE id = 'instance-id'";

const SQL_LEGACY_COUNTS: &str = "\
WITH projects_by_team AS ( \
    SELECT t.id, count(p.id) AS num_projects \
      FROM team AS t \
      LEFT JOIN project AS p ON (p.team_id = t.id) \
     GROUP BY 1 \
), files_by_project AS ( \
    SELECT p.id, count(f.id) AS num_files \
      FROM project AS p \
      LEFT JOIN file AS f ON (f.project_id = p.id) \
     GROUP BY 1 \
), comment_threads_by_file AS ( \
    SELECT f.id, count(ct.id) AS num_comment_threads \
      FROM file AS f \
      LEFT JOIN comment_thread AS ct ON (ct.file_id = f.id) \
     GROUP BY 1 \
), users_by_team AS ( \
    SELECT t.id, count(tp.profile_id) AS num_users \
      FROM team AS t \
      LEFT JOIN team_profile_rel AS tp ON (tp.team_id = t.id) \
     GROUP BY 1 \
) \
SELECT (SELECT count(*) FROM team)::bigint AS total_teams, \
       (SELECT count(*) FROM project)::bigint AS total_projects, \
       (SELECT count(*) FROM file)::bigint AS total_files, \
       (SELECT count(*) FROM profile)::bigint AS total_users, \
       (SELECT count(*) FROM team_font_variant)::bigint AS total_fonts, \
       (SELECT count(*) FROM comment)::bigint AS total_comments, \
       (SELECT count(*) FROM file_change \
         WHERE created_at < date_trunc('day', now()) + '24 hours'::interval \
           AND created_at > date_trunc('day', now()))::bigint AS total_file_changes, \
       (SELECT count(DISTINCT file_id) FROM file_change \
         WHERE created_at < date_trunc('day', now()) + '24 hours'::interval \
           AND created_at > date_trunc('day', now()))::bigint AS total_touched_files, \
       (SELECT avg(num_projects)::integer FROM projects_by_team) AS avg_projects_on_team, \
       (SELECT max(num_projects)::integer FROM projects_by_team) AS max_projects_on_team, \
       (SELECT avg(num_files)::integer FROM files_by_project) AS avg_files_on_project, \
       (SELECT max(num_files)::integer FROM files_by_project) AS max_files_on_project, \
       (SELECT avg(num_comment_threads)::integer FROM comment_threads_by_file) \
         AS avg_comment_threads_on_file, \
       (SELECT max(num_comment_threads)::integer FROM comment_threads_by_file) \
         AS max_comment_threads_on_file, \
       (SELECT avg(num_users)::integer FROM users_by_team) AS avg_users_on_team, \
       (SELECT max(num_users)::integer FROM users_by_team) AS max_users_on_team, \
       (SELECT array_agg(domain ORDER BY domain) \
          FROM (SELECT DISTINCT split_part(email, '@', 2) AS domain FROM profile) AS domains) \
         AS email_domains";

const SQL_LEGACY_AUTH: &str = "\
SELECT COALESCE(auth_backend, 'penpot') AS backend, count(*)::bigint AS total \
  FROM profile GROUP BY 1 ORDER BY 1";

const SQL_LEGACY_COUNTERS: &str = "\
SELECT name, count(*)::bigint AS total \
  FROM audit_log \
 WHERE source LIKE 'telemetry:%' \
   AND created_at >= date_trunc('day', now()) \
   AND created_at < date_trunc('day', now()) + interval '1 day' \
 GROUP BY 1 ORDER BY 2 DESC";

const SQL_SUBSCRIPTIONS: &str =
    "SELECT email FROM profile WHERE props->>'~:newsletter-updates' = 'true'";

/// Audit-log rows in telemetry mode.
#[derive(Debug, Clone)]
pub struct PgTelemetryTasks {
    database: db::Database,
}

impl PgTelemetryTasks {
    /// Build the adapter.
    #[must_use]
    pub fn new(database: db::Database) -> Self {
        Self { database }
    }

    /// Read the persisted instance id used in every telemetry payload.
    ///
    /// # Errors
    ///
    /// Returns a service error when the query fails or the stored value is
    /// not a Transit UUID.
    pub async fn instance_id(&self) -> Result<Option<Uuid>, ServiceError> {
        let content: Option<String> = sqlx::query_scalar(SQL_INSTANCE_ID)
            .fetch_optional(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let Some(content) = content else {
            return Ok(None);
        };
        match transit::decode(&content) {
            Ok(Value::Uuid(id)) => Ok(Some(id)),
            Ok(_) => Err(ServiceError::new("instance-id is not a UUID")),
            Err(error) => Err(ServiceError::new(format!("invalid instance-id: {error}"))),
        }
    }
}

#[async_trait]
impl TelemetryTasks for PgTelemetryTasks {
    async fn gc(&self) -> Result<u64, ServiceError> {
        let deleted = sqlx::query(SQL_GC)
            .execute(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(deleted.rows_affected())
    }

    async fn fetch_batch(&self) -> Result<Vec<TelemetryEvent>, ServiceError> {
        let rows = sqlx::query(SQL_FETCH)
            .bind(TELEMETRY_BATCH_SIZE)
            .fetch_all(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        rows.iter().map(decode_event).collect()
    }

    async fn delete_batch(&self, ids: &[Uuid]) -> Result<u64, ServiceError> {
        if ids.is_empty() {
            return Ok(0);
        }
        let deleted = sqlx::query(SQL_DELETE)
            .bind(ids)
            .execute(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        Ok(deleted.rows_affected())
    }
}

#[async_trait]
impl TelemetryLegacyTasks for PgTelemetryTasks {
    async fn legacy_stats(&self) -> Result<LegacyStats, ServiceError> {
        let row = sqlx::query(SQL_LEGACY_COUNTS)
            .fetch_one(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        let mut stats = decode_legacy_counts(&row)?;

        let auth_rows = sqlx::query(SQL_LEGACY_AUTH)
            .fetch_all(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        stats.auth_backends = auth_rows
            .iter()
            .map(|row| {
                Ok((
                    row.try_get("backend")
                        .map_err(|error| ServiceError::new(error.to_string()))?,
                    row.try_get("total")
                        .map_err(|error| ServiceError::new(error.to_string()))?,
                ))
            })
            .collect::<Result<Vec<_>, ServiceError>>()?;

        let counter_rows = sqlx::query(SQL_LEGACY_COUNTERS)
            .fetch_all(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))?;
        stats.event_counters = counter_rows
            .iter()
            .map(|row| {
                Ok((
                    row.try_get("name")
                        .map_err(|error| ServiceError::new(error.to_string()))?,
                    row.try_get("total")
                        .map_err(|error| ServiceError::new(error.to_string()))?,
                ))
            })
            .collect::<Result<Vec<_>, ServiceError>>()?;
        stats.total_events = stats.event_counters.iter().map(|(_, count)| count).sum();
        Ok(stats)
    }

    async fn subscriptions(&self) -> Result<Vec<String>, ServiceError> {
        sqlx::query_scalar(SQL_SUBSCRIPTIONS)
            .fetch_all(self.database.pool())
            .await
            .map_err(|error| ServiceError::new(error.to_string()))
    }
}

fn decode_legacy_counts(row: &sqlx::postgres::PgRow) -> Result<LegacyStats, ServiceError> {
    let get = |name: &str| {
        row.try_get::<i64, _>(name)
            .map_err(|error| ServiceError::new(error.to_string()))
    };
    let get_opt = |name: &str| {
        row.try_get::<Option<i64>, _>(name)
            .map_err(|error| ServiceError::new(error.to_string()))
    };
    Ok(LegacyStats {
        total_teams: get("total_teams")?,
        total_projects: get("total_projects")?,
        total_files: get("total_files")?,
        total_users: get("total_users")?,
        total_fonts: get("total_fonts")?,
        total_comments: get("total_comments")?,
        total_file_changes: get("total_file_changes")?,
        total_touched_files: get("total_touched_files")?,
        avg_projects_on_team: get_opt("avg_projects_on_team")?,
        max_projects_on_team: get_opt("max_projects_on_team")?,
        avg_files_on_project: get_opt("avg_files_on_project")?,
        max_files_on_project: get_opt("max_files_on_project")?,
        avg_comment_threads_on_file: get_opt("avg_comment_threads_on_file")?,
        max_comment_threads_on_file: get_opt("max_comment_threads_on_file")?,
        avg_users_on_team: get_opt("avg_users_on_team")?,
        max_users_on_team: get_opt("max_users_on_team")?,
        email_domains: row
            .try_get::<Option<Vec<String>>, _>("email_domains")
            .map_err(|error| ServiceError::new(error.to_string()))?
            .unwrap_or_default(),
        ..LegacyStats::default()
    })
}

fn decode_event(row: &sqlx::postgres::PgRow) -> Result<TelemetryEvent, ServiceError> {
    let props: String = row
        .try_get("props")
        .map_err(|error| ServiceError::new(error.to_string()))?;
    let context: String = row
        .try_get("context")
        .map_err(|error| ServiceError::new(error.to_string()))?;
    Ok(TelemetryEvent {
        id: row
            .try_get("id")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        name: row
            .try_get("name")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        kind: row
            .try_get("type")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        source: row
            .try_get("source")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        tracked_at_ms: row
            .try_get("tracked_at_ms")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        profile_id: row
            .try_get("profile_id")
            .map_err(|error| ServiceError::new(error.to_string()))?,
        props: transit::decode(&props)
            .map_err(|error| ServiceError::new(format!("invalid props: {error}")))?,
        context: transit::decode(&context)
            .map_err(|error| ServiceError::new(format!("invalid context: {error}")))?,
    })
}
