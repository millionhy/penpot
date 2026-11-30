//! `profile` reads and `http_session_v2` writes for M18.
//!
//! The row shape follows `backend/src/app/rpc/commands/profile.clj` (columns
//! `get-profile` returns after `strip-private-attrs`) plus the `password`
//! column only login reads. Timestamps leave as Unix milliseconds, the way
//! `::ct/inst` values reach transit.

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::auth::{
    AuthProfile, CreatedSession, ProfileStore, SessionCreator, SessionRevoker, NO_PASSWORD,
};
use rpc::commands::plugins::clamp_profile_plugins;
use rpc::commands::profile::{
    merge_profile_props as merge_props, old_password_not_match, owner_teams_with_people,
    validate_new_password, OwnedTeamParticipants, PasswordChange, PasswordChangedMail,
    ProfileSettingsStore, SubscriptionEditor,
};
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

use crate::task;

pub(crate) const SQL_SELECT_PROFILE: &str = "SELECT id, email, fullname, password, \
        is_active, is_blocked, is_demo, is_muted, photo_id, lang, theme, auth_backend, \
        default_project_id, default_team_id, props::text AS props, \
        (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
        (extract(epoch FROM modified_at) * 1000)::bigint AS modified_at_ms \
   FROM profile";

const SQL_OWNED_TEAM_PARTICIPANTS: &str = "WITH owner_teams AS ( \
         SELECT tpr.team_id AS id \
           FROM team_profile_rel AS tpr \
           JOIN team AS t ON (t.id = tpr.team_id) \
          WHERE tpr.is_owner IS TRUE \
            AND tpr.profile_id = $1 \
            AND t.deleted_at IS NULL \
     ) \
     SELECT tpr.team_id AS id, \
            (count(tpr.profile_id) - 1)::bigint AS participants \
       FROM team_profile_rel AS tpr \
      WHERE tpr.team_id IN (SELECT id FROM owner_teams) \
      GROUP BY tpr.team_id";

const SQL_SUBSCRIPTION_EDITORS: &str = "SELECT DISTINCT p.id, \
        p.fullname AS name, \
        p.email AS email \
   FROM team_profile_rel AS tpr1 \
   JOIN team AS t ON (tpr1.team_id = t.id) \
   JOIN team_profile_rel AS tpr2 ON (tpr1.team_id = tpr2.team_id) \
   JOIN profile AS p ON (tpr2.profile_id = p.id) \
  WHERE tpr1.profile_id = $1 \
    AND tpr1.is_owner IS TRUE \
    AND tpr2.can_edit IS TRUE \
    AND t.deleted_at IS NULL";

/// `profile` reader for login and `get-profile`.
#[derive(Debug, Clone)]
pub struct PgProfileStore {
    database: Database,
}

impl PgProfileStore {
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
impl ProfileStore for PgProfileStore {
    async fn find_by_email(&self, email: &str) -> Result<Option<AuthProfile>, Cause> {
        let sql = format!("{SQL_SELECT_PROFILE} WHERE email = $1 AND deleted_at IS NULL");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(email)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(row_to_profile).transpose()
    }

    async fn read(&self, id: Uuid) -> Result<Option<AuthProfile>, Cause> {
        let sql = format!("{SQL_SELECT_PROFILE} WHERE id = $1 AND deleted_at IS NULL");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        row.map(row_to_profile).transpose()
    }
}

/// `http_session_v2` writer. The id is generated here because the column has
/// no default (`database-manager/create-session` uses `uuid/next`).
#[derive(Debug, Clone)]
pub struct PgSessionCreator {
    database: Database,
}

impl PgSessionCreator {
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
impl SessionCreator for PgSessionCreator {
    async fn create_session(
        &self,
        profile_id: Uuid,
        user_agent: Option<&str>,
    ) -> Result<CreatedSession, Cause> {
        let row = sqlx::query(
            "INSERT INTO http_session_v2 (id, profile_id, user_agent) \
             VALUES ($1, $2, $3) \
             RETURNING id, \
                (extract(epoch FROM created_at) * 1000)::bigint AS created_at_ms, \
                (extract(epoch FROM modified_at) * 1000)::bigint AS modified_at_ms",
        )
        .bind(Uuid::new_v4())
        .bind(profile_id)
        .bind(user_agent)
        .fetch_one(self.database.pool())
        .await
        .map_err(db::map_sqlx)?;

        Ok(CreatedSession {
            id: row.try_get("id").map_err(db::map_sqlx)?,
            created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
            modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
        })
    }
}

/// `http_session_v2` deleter used by `logout`.
#[derive(Debug, Clone)]
pub struct PgSessionRevoker {
    database: Database,
}

impl PgSessionRevoker {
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
impl SessionRevoker for PgSessionRevoker {
    async fn delete_session(&self, session_id: Uuid) -> Result<(), Cause> {
        sqlx::query("DELETE FROM http_session_v2 WHERE id = $1")
            .bind(session_id)
            .execute(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        Ok(())
    }
}

pub(crate) fn row_to_profile(row: sqlx::postgres::PgRow) -> Result<AuthProfile, Cause> {
    let props: Option<String> = row.try_get("props").map_err(db::map_sqlx)?;
    Ok(AuthProfile {
        id: row.try_get("id").map_err(db::map_sqlx)?,
        email: row.try_get("email").map_err(db::map_sqlx)?,
        fullname: row.try_get("fullname").map_err(db::map_sqlx)?,
        password_hash: row.try_get("password").map_err(db::map_sqlx)?,
        is_active: row.try_get("is_active").map_err(db::map_sqlx)?,
        is_blocked: row.try_get("is_blocked").map_err(db::map_sqlx)?,
        is_demo: row.try_get("is_demo").map_err(db::map_sqlx)?,
        is_muted: row.try_get("is_muted").map_err(db::map_sqlx)?,
        photo_id: row.try_get("photo_id").map_err(db::map_sqlx)?,
        lang: row.try_get("lang").map_err(db::map_sqlx)?,
        theme: row.try_get("theme").map_err(db::map_sqlx)?,
        auth_backend: row.try_get("auth_backend").map_err(db::map_sqlx)?,
        default_project_id: row.try_get("default_project_id").map_err(db::map_sqlx)?,
        default_team_id: row.try_get("default_team_id").map_err(db::map_sqlx)?,
        created_at_ms: row.try_get("created_at_ms").map_err(db::map_sqlx)?,
        modified_at_ms: row.try_get("modified_at_ms").map_err(db::map_sqlx)?,
        props: decode_props(props),
    })
}

/// `props` is a Transit JSON document in JSONB; an unreadable value becomes an
/// empty map so a malformed preference cannot block login.
pub(crate) fn decode_props(text: Option<String>) -> Value {
    let Some(text) = text else {
        return Value::map(Vec::<(Value, Value)>::new());
    };
    match transit::decode(&text) {
        Ok(Value::Map(map)) => clamp_profile_plugins(&Value::Map(map)),
        Ok(_) => Value::map(Vec::<(Value, Value)>::new()),
        Err(error) => {
            tracing::warn!(error = %error, "profile props are not readable transit");
            Value::map(Vec::<(Value, Value)>::new())
        }
    }
}

/// `profile` writer for the settings commands in M25.
///
/// Each method owns one transaction because the matching Clojure command
/// declares `::db/transaction true` (or wraps itself in `db/tx-run!`), and the
/// row lock has to cover the read-decide-write sequence.
#[derive(Debug, Clone)]
pub struct PgProfileSettingsStore {
    database: Database,
}

impl PgProfileSettingsStore {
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
impl ProfileSettingsStore for PgProfileSettingsStore {
    async fn owned_teams(&self, profile_id: Uuid) -> Result<Vec<OwnedTeamParticipants>, Cause> {
        owned_team_participants(self.database.pool(), profile_id)
            .await
            .map_err(db::map_sqlx)
    }

    async fn subscription_editors(
        &self,
        profile_id: Uuid,
    ) -> Result<Vec<SubscriptionEditor>, Cause> {
        let rows = sqlx::query(SQL_SUBSCRIPTION_EDITORS)
            .bind(profile_id)
            .fetch_all(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                Ok(SubscriptionEditor {
                    id: row.try_get("id").map_err(db::map_sqlx)?,
                    name: row.try_get("name").map_err(db::map_sqlx)?,
                    email: row.try_get("email").map_err(db::map_sqlx)?,
                })
            })
            .collect()
    }

    async fn delete_profile(
        &self,
        profile_id: Uuid,
        deleted_at_ms: i64,
        now_ms: i64,
        queue: &str,
    ) -> Result<(), Cause> {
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
            return Err(profile_not_found());
        }

        let teams = owned_team_participants(&mut *tx, profile_id)
            .await
            .map_err(db::map_sqlx)?;
        if teams.iter().any(|team| team.participants > 0) {
            return Err(owner_teams_with_people(&teams));
        }

        sqlx::query(
            "UPDATE profile \
                SET deleted_at = to_timestamp($2::bigint::double precision / 1000.0) \
              WHERE id = $1",
        )
        .bind(profile_id)
        .bind(deleted_at_ms)
        .execute(&mut *tx)
        .await
        .map_err(db::map_sqlx)?;

        task::enqueue_delete_object(&mut tx, "profile", profile_id, deleted_at_ms, now_ms, queue)
            .await
            .map_err(db::map_sqlx)?;

        sqlx::query("DELETE FROM http_session_v2 WHERE profile_id = $1")
            .bind(profile_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn set_profile_photo(
        &self,
        profile_id: Uuid,
        photo_id: Option<Uuid>,
    ) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        let row = sqlx::query(
            "SELECT photo_id FROM profile \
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
        let previous: Option<Uuid> = row.try_get("photo_id").map_err(db::map_sqlx)?;
        if let Some(previous) = previous {
            sqlx::query("UPDATE storage_object SET touched_at = now() WHERE id = $1")
                .bind(previous)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }
        sqlx::query("UPDATE profile SET photo_id = $2 WHERE id = $1")
            .bind(profile_id)
            .bind(photo_id)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }

    async fn update_profile(
        &self,
        profile_id: Uuid,
        fullname: &str,
        lang: Option<String>,
        theme: Option<String>,
    ) -> Result<AuthProfile, Cause> {
        let mut tx = self.database.begin().await?;
        let sql = format!("{SQL_SELECT_PROFILE} WHERE id = $1 AND deleted_at IS NULL FOR UPDATE");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(profile_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Err(profile_not_found());
        };

        let mut profile = row_to_profile(row)?;
        profile.fullname = fullname.to_owned();
        if lang.is_some() {
            profile.lang = lang;
        }
        if theme.is_some() {
            profile.theme = theme;
        }

        sqlx::query("UPDATE profile SET fullname = $2, lang = $3, theme = $4 WHERE id = $1")
            .bind(profile_id)
            .bind(&profile.fullname)
            .bind(profile.lang.as_deref())
            .bind(profile.theme.as_deref())
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(profile)
    }

    async fn merge_profile_props(
        &self,
        profile_id: Uuid,
        patch: Value,
        max_size: usize,
    ) -> Result<Value, Cause> {
        let mut tx = self.database.begin().await?;
        let row = sqlx::query(
            "SELECT props::text AS props FROM profile \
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

        let existing = decode_props(row.try_get("props").map_err(db::map_sqlx)?);
        let merged = merge_props(&existing, &patch, max_size)?;

        sqlx::query("UPDATE profile SET props = $2::text::jsonb WHERE id = $1")
            .bind(profile_id)
            .bind(transit::encode_verbose(&merged))
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(merged)
    }

    async fn change_password(
        &self,
        profile_id: Uuid,
        old_password: Option<&str>,
        new_password: &str,
        current_auth_session: Option<Uuid>,
        mail: PasswordChangedMail<'_>,
        queue: &str,
        now_ms: i64,
    ) -> Result<PasswordChange, Cause> {
        let mut tx = self.database.begin().await?;
        let row = sqlx::query(
            "SELECT email, fullname, password FROM profile \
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

        let email: String = row.try_get("email").map_err(db::map_sqlx)?;
        let fullname: String = row.try_get("fullname").map_err(db::map_sqlx)?;
        let stored: String = row.try_get("password").map_err(db::map_sqlx)?;

        if stored != NO_PASSWORD {
            let valid = match old_password {
                Some(attempt) => match password::verify(attempt, &stored) {
                    Ok(valid) => valid,
                    Err(error) => {
                        tracing::warn!(
                            profile_id = %profile_id,
                            error = %error,
                            "stored password hash could not be checked"
                        );
                        false
                    }
                },
                None => false,
            };
            if !valid {
                return Err(old_password_not_match());
            }
        }

        validate_new_password(&email, new_password)?;
        let hash = password::derive(new_password).map_err(|error| {
            Cause::other(format!("could not derive the new password hash: {error}"))
        })?;

        sqlx::query("UPDATE profile SET password = $2 WHERE id = $1")
            .bind(profile_id)
            .bind(hash)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;

        // `invalidate-others`: the caller's own session survives. Access-token
        // requests carry no authenticated session and leave sessions alone.
        if let Some(session_id) = current_auth_session {
            sqlx::query("DELETE FROM http_session_v2 WHERE profile_id = $1 AND id <> $2")
                .bind(profile_id)
                .bind(session_id)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }

        let props = mail(&email, &fullname);
        task::enqueue_sendmail(&mut tx, &props, queue, now_ms)
            .await
            .map_err(db::map_sqlx)?;

        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(PasswordChange { email, fullname })
    }
}

async fn owned_team_participants<'e, E>(
    executor: E,
    profile_id: Uuid,
) -> std::result::Result<Vec<OwnedTeamParticipants>, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let rows = sqlx::query(SQL_OWNED_TEAM_PARTICIPANTS)
        .bind(profile_id)
        .fetch_all(executor)
        .await?;

    rows.into_iter()
        .map(|row| {
            Ok(OwnedTeamParticipants {
                id: row.try_get("id")?,
                participants: row.try_get("participants")?,
            })
        })
        .collect()
}

fn profile_not_found() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("not-found")),
        (Value::kw("code"), Value::kw("object-not-found")),
        (Value::kw("hint"), Value::str("not found")),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded_profile_props_clamp_the_plugin_registry() {
        let stored = Value::map([(
            Value::kw("plugins"),
            Value::map([
                (
                    Value::kw("ids"),
                    Value::vector([Value::str("one"), Value::str("dangling")]),
                ),
                (
                    Value::kw("data"),
                    Value::map([(
                        Value::str("one"),
                        Value::map([
                            (Value::kw("plugin-id"), Value::str("one")),
                            (Value::kw("name"), Value::str("n".repeat(600))),
                        ]),
                    )]),
                ),
            ]),
        )]);
        let decoded = decode_props(Some(transit::encode_verbose(&stored)));
        let plugins = decoded
            .get_kw("plugins")
            .and_then(Value::as_map)
            .expect("plugins");
        let ids = plugins.get_kw("ids").and_then(Value::items).expect("ids");
        assert_eq!(ids, vec![&Value::str("one")]);
        let name = plugins
            .get_kw("data")
            .and_then(Value::as_map)
            .and_then(|data| data.get(&Value::str("one")))
            .and_then(|entry| entry.get_kw("name"))
            .and_then(Value::as_str)
            .expect("name");
        assert_eq!(name.len(), 500);

        let merged = merge_props(
            &decoded,
            &Value::map([(Value::kw("workspace-visited"), Value::Bool(true))]),
            1024,
        )
        .expect("the clamped props fit the write limit");
        assert_eq!(merged.get_kw("workspace-visited"), Some(&Value::Bool(true)));
    }
}
