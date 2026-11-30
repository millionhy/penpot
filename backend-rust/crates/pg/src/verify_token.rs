//! Invitation acceptance for `verify-token` (M30).
//!
//! Restates the reads and writes of `accept-invitation` in
//! `app.rpc.commands.verify-token`:
//!
//! * the invitation row is locked and re-checked for expiry inside the
//!   accepting transaction;
//! * the member row goes in with the invitation's role flags and
//!   `ON CONFLICT DO NOTHING`, so a repeated call cannot change a role;
//! * an inactive profile becomes active, because following the link proves
//!   the address;
//! * the invitation and any pending access request are deleted.

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::teams::TeamRole;
use rpc::commands::verify_token::{
    AcceptedInvitation, AcceptingProfile, LiveInvitation, VerifyTokenStore,
};
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

use crate::profile::{row_to_profile, SQL_SELECT_PROFILE};

/// `db/get*` of the accepting profile.
const SQL_PROFILE: &str = "SELECT id, email, is_active, is_blocked FROM profile \
  WHERE id = $1 AND deleted_at IS NULL";

/// The live invitation row.
const SQL_LIVE_INVITATION: &str = "SELECT role, created_by FROM team_invitation \
  WHERE team_id = $1 AND email_to = $2 \
    AND valid_until > to_timestamp($3::bigint::double precision / 1000.0)";

/// The same row, locked for the accepting transaction.
const SQL_LOCK_INVITATION: &str = "SELECT role, created_by FROM team_invitation \
  WHERE team_id = $1 AND email_to = $2 \
    AND valid_until > to_timestamp($3::bigint::double precision / 1000.0) \
    FOR UPDATE";

/// `teams/add-profile-to-team!` with `on-conflict-do-nothing`.
const SQL_ADD_MEMBER: &str = "INSERT INTO team_profile_rel \
        (id, team_id, profile_id, is_owner, is_admin, can_edit) \
   VALUES ($1, $2, $3, $4, $5, $6) \
   ON CONFLICT (team_id, profile_id) DO NOTHING";

/// `accept-invitation` marks the profile active.
const SQL_ACTIVATE_PROFILE: &str =
    "UPDATE profile SET is_active = true WHERE id = $1 AND is_active = false";

/// `profile/get-profile-by-email`: live and not-yet-purged rows reserve an
/// address. This intentionally finds the same profile too, matching a repeated
/// `change-email` link.
const SQL_EMAIL_TAKEN: &str = "SELECT exists ( \
        SELECT 1 FROM profile \
         WHERE email = $1 \
           AND (deleted_at IS NULL OR deleted_at > now()) \
    ) AS taken";

/// `accept-invitation` deletes the consumed invitation.
const SQL_DELETE_INVITATION: &str =
    "DELETE FROM team_invitation WHERE team_id = $1 AND email_to = $2";

/// `accept-invitation` deletes any request from the same member.
const SQL_DELETE_ACCESS_REQUEST: &str =
    "DELETE FROM team_access_request WHERE team_id = $1 AND requester_id = $2";

/// PostgreSQL invitation acceptance.
#[derive(Debug, Clone)]
pub struct PgVerifyTokenStore {
    database: Database,
}

impl PgVerifyTokenStore {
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
impl VerifyTokenStore for PgVerifyTokenStore {
    async fn profile(&self, profile_id: Uuid) -> Result<Option<AcceptingProfile>, Cause> {
        let row = sqlx::query(SQL_PROFILE)
            .bind(profile_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(AcceptingProfile {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            email: row.try_get("email").map_err(db::map_sqlx)?,
            is_active: row.try_get("is_active").map_err(db::map_sqlx)?,
            is_blocked: row.try_get("is_blocked").map_err(db::map_sqlx)?,
        }))
    }

    async fn verify_email_profile(
        &self,
        profile_id: Uuid,
        email: &str,
    ) -> Result<Option<rpc::commands::auth::AuthProfile>, Cause> {
        let mut tx = self.database.begin().await?;
        let sql = format!("{SQL_SELECT_PROFILE} WHERE id = $1 AND deleted_at IS NULL FOR UPDATE");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(profile_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };

        let mut profile = row_to_profile(row)?;
        if !profile.is_active {
            // `process-token :verify-email` only compares the address while
            // the profile is inactive; a verified account keeps its session
            // even when the link was minted before an address change.
            if profile.email != email {
                return Err(invalid_token());
            }
            sqlx::query(SQL_ACTIVATE_PROFILE)
                .bind(profile_id)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
            profile.is_active = true;
        }

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(Some(profile))
    }

    async fn change_email(&self, profile_id: Uuid, email: &str) -> Result<bool, Cause> {
        let mut tx = self.database.begin().await?;
        let row = sqlx::query(
            "SELECT id FROM profile \
              WHERE id = $1 AND deleted_at IS NULL \
              FOR UPDATE",
        )
        .bind(profile_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;
        if row.is_none() {
            return Ok(false);
        }

        let taken: bool = sqlx::query_scalar(SQL_EMAIL_TAKEN)
            .bind(email)
            .fetch_one(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        if taken {
            return Err(email_already_exists());
        }

        sqlx::query("UPDATE profile SET email = $2 WHERE id = $1")
            .bind(profile_id)
            .bind(email)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(true)
    }

    async fn live_invitation(
        &self,
        team_id: Uuid,
        email: &str,
        now_ms: i64,
    ) -> Result<Option<LiveInvitation>, Cause> {
        let row = sqlx::query(SQL_LIVE_INVITATION)
            .bind(team_id)
            .bind(email)
            .bind(now_ms)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        match row {
            Some(row) => map_live(row).map(Some),
            None => Ok(None),
        }
    }

    async fn accept(
        &self,
        team_id: Uuid,
        email: &str,
        member_id: Uuid,
        now_ms: i64,
    ) -> Result<Option<AcceptedInvitation>, Cause> {
        let mut tx = self.database.begin().await?;

        let row = sqlx::query(SQL_LOCK_INVITATION)
            .bind(team_id)
            .bind(email)
            .bind(now_ms)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let role_name: String = row.try_get("role").map_err(db::map_sqlx)?;
        let created_by: Option<Uuid> = row.try_get("created_by").map_err(db::map_sqlx)?;
        let Some(role) = TeamRole::from_name(&role_name) else {
            return Err(Cause::other("the invitation carries an unknown role"));
        };
        let flags = role.flags();

        sqlx::query(SQL_ADD_MEMBER)
            .bind(Uuid::new_v4())
            .bind(team_id)
            .bind(member_id)
            .bind(flags.is_owner)
            .bind(flags.is_admin)
            .bind(flags.can_edit)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_ACTIVATE_PROFILE)
            .bind(member_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_DELETE_INVITATION)
            .bind(team_id)
            .bind(email)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_DELETE_ACCESS_REQUEST)
            .bind(team_id)
            .bind(member_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(Some(AcceptedInvitation { role, created_by }))
    }
}

fn map_live(row: sqlx::postgres::PgRow) -> Result<LiveInvitation, Cause> {
    let role_name: String = row.try_get("role").map_err(db::map_sqlx)?;
    let Some(role) = TeamRole::from_name(&role_name) else {
        return Err(Cause::other("the invitation carries an unknown role"));
    };
    Ok(LiveInvitation {
        role,
        created_by: row.try_get("created_by").map_err(db::map_sqlx)?,
    })
}

fn invalid_token() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("invalid-token")),
    ]))
}

fn email_already_exists() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("validation")),
        (Value::kw("code"), Value::kw("email-already-exists")),
        (Value::kw("hint"), Value::str("email already exists")),
    ]))
}
