//! Registration writes for M31.
//!
//! `create_profile` restates the transaction behind `register-profile`:
//!
//! * the invitation row is locked and checked for expiry before any write;
//! * the profile, its `Default` team, the owner relation, the `Drafts`
//!   project and the project owner relation go in together;
//! * the profile's `default-team-id`/`default-project-id` point at the new
//!   rows;
//! * the `sendmail` task is inserted in the same transaction.
//!
//! `resend_verification` bumps `modified_at` and enqueues the mail in one
//! transaction, so two requests cannot both observe an old timestamp and
//! send twice.

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::auth::AuthProfile;
use rpc::commands::invitations::EmailReports;
use rpc::commands::nitrate::NitrateBulkCreateStore;
use rpc::commands::registration::{InvitationTarget, NewProfile, RegistrationStore};
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

use crate::profile::{row_to_profile, SQL_SELECT_PROFILE};
use crate::task;

/// The live invitation row used for registration.
const SQL_LIVE_INVITATION: &str = "SELECT 1 FROM team_invitation \
  WHERE team_id = $1 AND email_to = $2 \
    AND valid_until > to_timestamp($3::bigint::double precision / 1000.0) \
  LIMIT 1";

/// The same row, locked for the registration transaction.
const SQL_LOCK_INVITATION: &str = "SELECT 1 FROM team_invitation \
  WHERE team_id = $1 AND email_to = $2 \
    AND valid_until > to_timestamp($3::bigint::double precision / 1000.0) \
  FOR UPDATE";

/// `create-profile` insert. Columns outside this list keep their defaults.
const SQL_INSERT_PROFILE: &str = "INSERT INTO profile \
        (id, email, fullname, password, auth_backend, props, is_active) \
   VALUES ($1, $2, $3, $4, $5, $6::text::jsonb, $7)";

/// `teams/create-team` with `is-default` set.
const SQL_INSERT_TEAM: &str = "INSERT INTO team \
        (id, name, features, is_default, created_at, modified_at) \
   VALUES ($1, 'Default', $2, true, \
           to_timestamp($3::bigint::double precision / 1000.0), \
           to_timestamp($4::bigint::double precision / 1000.0))";

/// `create-team-role` with `:owner`.
const SQL_INSERT_TEAM_OWNER: &str = "INSERT INTO team_profile_rel \
        (id, team_id, profile_id, is_owner, is_admin, can_edit) \
   VALUES ($1, $2, $3, true, true, true)";

/// `create-team-default-project`: the `Drafts` project.
const SQL_INSERT_DEFAULT_PROJECT: &str = "INSERT INTO project \
        (id, team_id, name, is_default, created_at, modified_at) \
   VALUES ($1, $2, 'Drafts', true, \
           to_timestamp($3::bigint::double precision / 1000.0), \
           to_timestamp($4::bigint::double precision / 1000.0))";

/// `create-project-role` with `:owner`.
const SQL_INSERT_PROJECT_OWNER: &str = "INSERT INTO project_profile_rel \
        (id, project_id, profile_id, is_owner, is_admin, can_edit) \
   VALUES ($1, $2, $3, true, true, true)";

/// `create-profile-rels` updates the profile with the new ids.
const SQL_SET_DEFAULT_REFS: &str =
    "UPDATE profile SET default_team_id = $2, default_project_id = $3 WHERE id = $1";

/// `has-bounce-reports?` / `has-complaint-reports?` with threshold 1.
const SQL_EMAIL_REPORTS: &str = "SELECT \
        count(*) FILTER (WHERE type = 'bounce') AS bounces, \
        count(*) FILTER (WHERE type = 'complaint') AS complaints \
   FROM global_complaint_report \
  WHERE email = $1";

/// PostgreSQL registration store.
#[derive(Debug, Clone)]
pub struct PgRegistrationStore {
    database: Database,
    /// Features stored on the default team, derived from the build flags by
    /// the server.
    features: Vec<String>,
}

impl PgRegistrationStore {
    #[must_use]
    pub fn new(database: Database, features: Vec<String>) -> Self {
        Self { database, features }
    }

    #[must_use]
    pub fn database(&self) -> &Database {
        &self.database
    }
}

#[async_trait]
impl RegistrationStore for PgRegistrationStore {
    async fn profile_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause> {
        let sql = format!("{SQL_SELECT_PROFILE} WHERE email = $1 AND deleted_at IS NULL");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(email)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(row_to_profile).transpose()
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
            bounce: bounces >= 1,
            complaint: complaints >= 1,
        })
    }

    async fn live_invitation(
        &self,
        team_id: Uuid,
        email: &str,
        now_ms: i64,
    ) -> Result<bool, Cause> {
        let row = sqlx::query(SQL_LIVE_INVITATION)
            .bind(team_id)
            .bind(email)
            .bind(now_ms)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(row.is_some())
    }

    async fn create_profile(
        &self,
        profile: NewProfile,
        invitation: Option<InvitationTarget>,
        mail: Option<Value>,
        queue: &str,
        now_ms: i64,
    ) -> Result<AuthProfile, Cause> {
        let mut tx = self.database.begin().await?;

        if let Some(target) = &invitation {
            let row = sqlx::query(SQL_LOCK_INVITATION)
                .bind(target.team_id)
                .bind(&target.member_email)
                .bind(now_ms)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
            if row.is_none() {
                return Err(invalid_token());
            }
        }

        sqlx::query(SQL_INSERT_PROFILE)
            .bind(profile.id)
            .bind(&profile.email)
            .bind(&profile.fullname)
            .bind(&profile.password_hash)
            .bind(&profile.backend)
            .bind(transit::encode_verbose(&profile.props))
            .bind(profile.is_active)
            .execute(&mut *tx)
            .await
            .map_err(map_insert_error)?;

        let team_id = Uuid::new_v4();
        sqlx::query(SQL_INSERT_TEAM)
            .bind(team_id)
            .bind(&self.features)
            .bind(now_ms)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query(SQL_INSERT_TEAM_OWNER)
            .bind(Uuid::new_v4())
            .bind(team_id)
            .bind(profile.id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        let project_id = Uuid::new_v4();
        sqlx::query(SQL_INSERT_DEFAULT_PROJECT)
            .bind(project_id)
            .bind(team_id)
            .bind(now_ms)
            .bind(now_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query(SQL_INSERT_PROJECT_OWNER)
            .bind(Uuid::new_v4())
            .bind(project_id)
            .bind(profile.id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query(SQL_SET_DEFAULT_REFS)
            .bind(profile.id)
            .bind(team_id)
            .bind(project_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        if let Some(mail) = &mail {
            task::enqueue_sendmail(&mut tx, mail, queue, now_ms)
                .await
                .map_err(db::map_sqlx)?;
        }

        let sql = format!("{SQL_SELECT_PROFILE} WHERE id = $1");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(profile.id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let stored = row_to_profile(row)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(stored)
    }

    async fn resend_verification(
        &self,
        profile_id: Uuid,
        mail: Value,
        queue: &str,
        now_ms: i64,
    ) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        sqlx::query(
            "UPDATE profile \
                SET modified_at = to_timestamp($2::bigint::double precision / 1000.0) \
              WHERE id = $1 AND deleted_at IS NULL",
        )
        .bind(profile_id)
        .bind(now_ms)
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;
        task::enqueue_sendmail(&mut tx, &mail, queue, now_ms)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

/// `create-profile` turns a duplicate email into `email-already-exists`
/// instead of a 500.
fn map_insert_error(error: sqlx::Error) -> Cause {
    if let sqlx::Error::Database(database) = &error {
        if database.code().as_deref() == Some("23505") {
            return Cause::error(Value::map([
                (Value::kw("type"), Value::kw("validation")),
                (Value::kw("code"), Value::kw("email-already-exists")),
                (Value::kw("hint"), Value::str("email already exists")),
            ]));
        }
    }
    db::map_sqlx(error)
}

fn invalid_token() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("invalid-token")),
    ]))
}

/// `bulk-create-profiles` reuses the registration transaction without an
/// invitation or a verification mail.
#[async_trait]
impl NitrateBulkCreateStore for PgRegistrationStore {
    async fn profile_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause> {
        RegistrationStore::profile_by_email(self, email).await
    }

    async fn create_active_profile(&self, profile: NewProfile, now_ms: i64) -> Result<(), Cause> {
        RegistrationStore::create_profile(self, profile, None, None, "", now_ms)
            .await
            .map(|_| ())
    }
}
