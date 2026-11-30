//! Password recovery reads and writes (M32).
//!
//! `candidate` joins the profile with the two report tables
//! `app.email/allow-send-emails?` reads. `queue_recovery` bumps
//! `modified_at` and inserts the `sendmail` task in one transaction, and
//! `reset_password` changes the hash, activates the profile and queues the
//! confirmation mail in one transaction.

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::invitations::EmailReports;
use rpc::commands::recovery::{RecoveryCandidate, RecoveryIdentity, RecoveryStore};
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

use crate::profile::{row_to_profile, SQL_SELECT_PROFILE};
use crate::task;

/// Report counters used by `app.email/allow-send-emails?` plus the global
/// bounce/complaint rows.
const SQL_REPORT_COUNTS: &str = "SELECT \
        (SELECT count(*) FROM global_complaint_report \
          WHERE email = $2 AND type = 'bounce') AS global_bounces, \
        (SELECT count(*) FROM global_complaint_report \
          WHERE email = $2 AND type = 'complaint') AS global_complaints, \
        (SELECT count(*) FROM profile_complaint_report \
          WHERE profile_id = $1 AND type = 'bounce' \
            AND created_at > now() \
                - ($3::double precision / 1000.0) * interval '1 second') \
          AS profile_bounces, \
        (SELECT count(*) FROM profile_complaint_report \
          WHERE profile_id = $1 AND type = 'complaint' \
            AND created_at > now() \
                - ($4::double precision / 1000.0) * interval '1 second') \
          AS profile_complaints";

/// PostgreSQL recovery store.
#[derive(Debug, Clone)]
pub struct PgRecoveryStore {
    database: Database,
}

impl PgRecoveryStore {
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
impl RecoveryStore for PgRecoveryStore {
    async fn candidate(
        &self,
        email: &str,
        complaint_max_age_ms: i64,
        bounce_max_age_ms: i64,
    ) -> Result<Option<RecoveryCandidate>, Cause> {
        let sql = format!(
            "{SQL_SELECT_PROFILE} WHERE email = $1 \
              AND (deleted_at IS NULL OR deleted_at > now())"
        );
        let Some(row) = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(email)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?
        else {
            return Ok(None);
        };
        let profile = row_to_profile(row)?;

        let reports = sqlx::query(SQL_REPORT_COUNTS)
            .bind(profile.id)
            .bind(email)
            .bind(bounce_max_age_ms)
            .bind(complaint_max_age_ms)
            .fetch_one(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let global_bounces: i64 = reports.try_get("global_bounces").map_err(db::map_sqlx)?;
        let global_complaints: i64 = reports.try_get("global_complaints").map_err(db::map_sqlx)?;
        let profile_bounces: i64 = reports.try_get("profile_bounces").map_err(db::map_sqlx)?;
        let profile_complaints: i64 = reports
            .try_get("profile_complaints")
            .map_err(db::map_sqlx)?;

        Ok(Some(RecoveryCandidate {
            profile,
            global_reports: EmailReports {
                bounce: global_bounces > 0,
                complaint: global_complaints > 0,
            },
            profile_bounces,
            profile_complaints,
        }))
    }

    async fn identity(&self, profile_id: Uuid) -> Result<Option<RecoveryIdentity>, Cause> {
        let row = sqlx::query("SELECT email, fullname FROM profile WHERE id = $1")
            .bind(profile_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(|row| {
            Ok(RecoveryIdentity {
                email: row.try_get("email").map_err(db::map_sqlx)?,
                fullname: row.try_get("fullname").map_err(db::map_sqlx)?,
            })
        })
        .transpose()
    }

    async fn queue_recovery(
        &self,
        profile_id: Uuid,
        mail: Value,
        queue: &str,
        now_ms: i64,
    ) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        let updated = sqlx::query(
            "UPDATE profile \
                SET modified_at = to_timestamp($2::bigint::double precision / 1000.0) \
              WHERE id = $1",
        )
        .bind(profile_id)
        .bind(now_ms)
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?
        .rows_affected();
        if updated > 0 {
            task::enqueue_sendmail(&mut tx, &mail, queue, now_ms)
                .await
                .map_err(db::map_sqlx)?;
        }
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn reset_password(
        &self,
        profile_id: Uuid,
        password_hash: &str,
        mail: Value,
        queue: &str,
        now_ms: i64,
    ) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        let updated =
            sqlx::query("UPDATE profile SET password = $2, is_active = true WHERE id = $1")
                .bind(profile_id)
                .bind(password_hash)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?
                .rows_affected();
        if updated > 0 {
            task::enqueue_sendmail(&mut tx, &mail, queue, now_ms)
                .await
                .map_err(db::map_sqlx)?;
        }
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}
