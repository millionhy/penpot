//! PostgreSQL adapter for `create-file` (M90).
//!
//! `bfc/insert-file!` writes the file row, the main `file_data` blob and the
//! owner relation before touching the project; this adapter keeps those
//! statements in one transaction and locks the project row first.

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::file_create::{FileCreateStore, NewFile, FILE_VERSION};
use sqlx::Row;
use transit::Value;
use uuid::Uuid;

/// `sql:get-team-features`.
const SQL_TEAM_FEATURES: &str = "SELECT features \
   FROM team \
  WHERE id = $1 \
    AND deleted_at IS NULL";

const SQL_LOCK_PROJECT: &str = "SELECT id \
   FROM project \
  WHERE id = $1 \
    AND deleted_at IS NULL \
    FOR UPDATE";

/// `teams/get-team` followed by the read-modify-write lock in
/// `create-file`.
const SQL_LOCK_TEAM: &str = "SELECT features \
   FROM team \
  WHERE id = $1 \
    AND deleted_at IS NULL \
    FOR UPDATE";

const SQL_UPDATE_TEAM_FEATURES: &str = "UPDATE team SET features = $2 WHERE id = $1";

const SQL_INSERT_FILE: &str = "INSERT INTO file \
        (id, project_id, name, revn, vern, version, is_shared, features, \
         created_at, modified_at) \
 VALUES ($1, $2, $3, 0, 0, $4, $5, $6, \
         to_timestamp($7::bigint::double precision / 1000.0), \
         to_timestamp($7::bigint::double precision / 1000.0))";

const SQL_INSERT_FILE_DATA: &str = "INSERT INTO file_data \
        (id, file_id, type, backend, data, created_at, modified_at) \
 VALUES ($1, $1, 'main', 'db', $2, \
         to_timestamp($3::bigint::double precision / 1000.0), \
         to_timestamp($3::bigint::double precision / 1000.0))";

/// `fmigr/upsert-migrations!` for a freshly created file.
const SQL_INSERT_MIGRATIONS: &str = "INSERT INTO file_migration (file_id, name) \
 SELECT $1, unnest($2::text[]) \
 ON CONFLICT DO NOTHING";

/// `create-file-role!` with the `:owner` flags.
const SQL_INSERT_OWNER: &str = "INSERT INTO file_profile_rel \
        (file_id, profile_id, is_owner, is_admin, can_edit, \
         created_at, modified_at) \
 VALUES ($1, $2, true, true, true, \
         to_timestamp($3::bigint::double precision / 1000.0), \
         to_timestamp($3::bigint::double precision / 1000.0))";

const SQL_TOUCH_PROJECT: &str = "UPDATE project \
   SET modified_at = to_timestamp($2::bigint::double precision / 1000.0) \
 WHERE id = $1";

/// `team.features` and the `create-file` insert path.
#[derive(Debug, Clone)]
pub struct PgFileCreateStore {
    database: Database,
}

impl PgFileCreateStore {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self { database }
    }
}

#[async_trait]
impl FileCreateStore for PgFileCreateStore {
    async fn team_features(&self, team_id: Uuid) -> Result<Vec<String>, Cause> {
        let row = sqlx::query(SQL_TEAM_FEATURES)
            .bind(team_id)
            .fetch_optional(self.database.pool())
            .await
            .map_err(db::map_sqlx)?;
        let Some(row) = row else {
            return Err(not_found());
        };
        let features: Option<Vec<String>> = row.try_get("features").map_err(db::map_sqlx)?;
        Ok(features.unwrap_or_default())
    }

    async fn create_file(&self, file: &NewFile) -> Result<(), Cause> {
        let mut tx = self.database.begin().await?;
        let project = sqlx::query(SQL_LOCK_PROJECT)
            .bind(file.project_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        if project.is_none() {
            return Err(not_found());
        }
        let team = sqlx::query(SQL_LOCK_TEAM)
            .bind(file.team_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        let Some(team) = team else {
            return Err(not_found());
        };
        let team_features: Option<Vec<String>> = team.try_get("features").map_err(db::map_sqlx)?;
        if let Some(merged) = rpc::commands::update_file::team_feature_update(
            &file.features,
            &team_features.unwrap_or_default(),
        ) {
            sqlx::query(SQL_UPDATE_TEAM_FEATURES)
                .bind(file.team_id)
                .bind(&merged)
                .execute(&mut *tx)
                .await
                .map_err(db::map_sqlx)?;
        }
        let version = i32::try_from(FILE_VERSION).unwrap_or(0);
        sqlx::query(SQL_INSERT_FILE)
            .bind(file.id)
            .bind(file.project_id)
            .bind(&file.name)
            .bind(version)
            .bind(file.is_shared)
            .bind(&file.features)
            .bind(file.created_at_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_INSERT_MIGRATIONS)
            .bind(file.id)
            .bind(&file.migrations)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_INSERT_FILE_DATA)
            .bind(file.id)
            .bind(&file.data)
            .bind(file.created_at_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_INSERT_OWNER)
            .bind(file.id)
            .bind(file.profile_id)
            .bind(file.created_at_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        sqlx::query(SQL_TOUCH_PROJECT)
            .bind(file.project_id)
            .bind(file.created_at_ms)
            .execute(&mut *tx)
            .await
            .map_err(db::map_sqlx)?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(())
    }
}

fn not_found() -> Cause {
    Cause::error(Value::map([
        (Value::kw("type"), Value::kw("not-found")),
        (Value::kw("code"), Value::kw("object-not-found")),
        (Value::kw("hint"), Value::str("not found")),
    ]))
}
