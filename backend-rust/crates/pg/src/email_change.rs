//! PostgreSQL reads and writes for profile email changes (M33).
//!
//! `candidate` combines the profile with the global and per-profile report
//! counters used by `app.email/allow-send-emails?`. The no-SMTP shortcut and
//! the token-confirmed write both lock the profile row before changing the
//! address.

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::email_change::{EmailChangeCandidate, EmailChangeStore};
use rpc::commands::invitations::EmailReports;
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

use crate::task;

/// Profile identity plus every report counter the request path reads.
const SQL_CANDIDATE: &str = "SELECT p.id, p.email, p.fullname, p.is_muted, \
        (SELECT count(*) FROM global_complaint_report AS gcr \
          WHERE gcr.email = p.email AND gcr.type = 'bounce') AS current_bounces, \
        (SELECT count(*) FROM global_complaint_report AS gcr \
          WHERE gcr.email = p.email AND gcr.type = 'complaint') AS current_complaints, \
        (SELECT count(*) FROM profile_complaint_report AS pcr \
          WHERE pcr.profile_id = p.id AND pcr.type = 'bounce' \
            AND pcr.created_at > now() \
                - ($2::double precision / 1000.0) * interval '1 second') \
          AS profile_bounces, \
        (SELECT count(*) FROM profile_complaint_report AS pcr \
          WHERE pcr.profile_id = p.id AND pcr.type = 'complaint' \
            AND pcr.created_at > now() \
                - ($3::double precision / 1000.0) * interval '1 second') \
          AS profile_complaints \
   FROM profile AS p \
  WHERE p.id = $1 AND p.deleted_at IS NULL";

/// `profile/get-profile-by-email`.
const SQL_EMAIL_TAKEN: &str = "SELECT exists ( \
        SELECT 1 FROM profile \
         WHERE email = $1 \
           AND (deleted_at IS NULL OR deleted_at > now()) \
    ) AS taken";

/// Same lookup, excluding one profile. The immediate path only checks this
/// when the address actually changes.
const SQL_EMAIL_TAKEN_BY_OTHER: &str = "SELECT exists ( \
        SELECT 1 FROM profile \
         WHERE email = $1 \
           AND id <> $2 \
           AND (deleted_at IS NULL OR deleted_at > now()) \
    ) AS taken";

/// Global bounce/complaint rows for one address.
const SQL_EMAIL_REPORTS: &str = "SELECT \
        count(*) FILTER (WHERE type = 'bounce') AS bounces, \
        count(*) FILTER (WHERE type = 'complaint') AS complaints \
   FROM global_complaint_report \
  WHERE email = $1";

/// PostgreSQL email-change store.
#[derive(Debug, Clone)]
pub struct PgEmailChangeStore {
    database: Database,
}

impl PgEmailChangeStore {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    #[must_use]
    pub fn database(&self) -> &Database {
        &self.database
    }
}

#[async_trait]
impl EmailChangeStore for PgEmailChangeStore {
    async fn candidate(
        &self,
        profile_id: Uuid,
        complaint_max_age_ms: i64,
        bounce_max_age_ms: i64,
    ) -> Result<Option<EmailChangeCandidate>, Cause> {
        let row = sqlx::query(SQL_CANDIDATE)
            .bind(profile_id)
            .bind(bounce_max_age_ms)
            .bind(complaint_max_age_ms)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };

        let current_bounces: i64 = row.try_get("current_bounces").map_err(db::map_sqlx)?;
        let current_complaints: i64 = row.try_get("current_complaints").map_err(db::map_sqlx)?;
        Ok(Some(EmailChangeCandidate {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            email: row.try_get("email").map_err(db::map_sqlx)?,
            fullname: row.try_get("fullname").map_err(db::map_sqlx)?,
            is_muted: row.try_get("is_muted").map_err(db::map_sqlx)?,
            current_email_reports: EmailReports {
                bounce: current_bounces > 0,
                complaint: current_complaints > 0,
            },
            profile_bounces: row.try_get("profile_bounces").map_err(db::map_sqlx)?,
            profile_complaints: row.try_get("profile_complaints").map_err(db::map_sqlx)?,
        }))
    }

    async fn email_taken(&self, email: &str) -> Result<bool, Cause> {
        let taken: bool = sqlx::query_scalar(SQL_EMAIL_TAKEN)
            .bind(email)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(taken)
    }

    async fn email_reports(&self, email: &str) -> Result<EmailReports, Cause> {
        let row = sqlx::query(SQL_EMAIL_REPORTS)
            .bind(email)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let bounces: i64 = row.try_get("bounces").map_err(db::map_sqlx)?;
        let complaints: i64 = row.try_get("complaints").map_err(db::map_sqlx)?;
        Ok(EmailReports {
            bounce: bounces > 0,
            complaint: complaints > 0,
        })
    }

    async fn queue_mail(&self, mail: Value, queue: &str, now_ms: i64) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        task::enqueue_sendmail(&mut tx, &mail, queue, now_ms)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn change_immediately(&self, profile_id: Uuid, email: &str) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        let row = sqlx::query(
            "SELECT email FROM profile \
              WHERE id = $1 AND deleted_at IS NULL \
              FOR UPDATE",
        )
        .bind(profile_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Err(profile_not_found());
        };

        let current: String = row.try_get("email").map_err(db::map_sqlx)?;
        if current != email {
            let taken: bool = sqlx::query_scalar(SQL_EMAIL_TAKEN_BY_OTHER)
                .bind(email)
                .bind(profile_id)
                .fetch_one(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
            if taken {
                return Err(email_already_exists());
            }
        }

        sqlx::query("UPDATE profile SET email = $2 WHERE id = $1")
            .bind(profile_id)
            .bind(email)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

fn email_already_exists() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("email-already-exists")),
        (Value::kw("hint"), Value::str("email already exists")),
    ]))
}

fn profile_not_found() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("not-found")),
        (Value::kw("code"), Value::kw("object-not-found")),
        (Value::kw("hint"), Value::str("not found")),
    ]))
}
